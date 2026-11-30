//! The short-term bridge between one member's own devices (SPEC.md, "The short-term bridge"; the decisions and their
//! reasons are in `LINK.md` beside this crate): an iroh endpoint whose identity is the device key, that talks only with
//! the member's other approved devices, over two protocols: small RPC ([`wire::ALPN_RPC`]) and content-addressed blobs
//! ([`wire::ALPN_BLOBS`]) that travel only on a direct path, never through a relay.
//!
//! Nothing here knows Windows, a window, the app's folders or the Orbiters server: the device list is [`Peers`], the
//! mailbox's `link/<device_id>` items are [`Signalling`], the files a device serves are [`BlobSource`], and whether the
//! network costs money is [`NetworkCost`]. The desktop app implements them over `orbiters-sync`; a phone will too. No
//! global state: two [`Link`]s run side by side in one process (the tests do).

mod admission;
mod background;
mod blobs;
mod lan;
pub mod memory;
mod rpc;
pub mod wire;

pub use background::{device_id_of, new_secret_key, Background};
pub use blobs::{BlobError, FetchReason, DISK_MARGIN};
pub use iroh::EndpointId as DeviceId;
pub use rpc::{EventHandler, Handlers, RequestHandler};
pub use wire::{Kind, KINDS};

use bytes::Bytes;
use iroh::address_lookup::memory::MemoryLookup;
use iroh::endpoint::{Connection, QuicTransportConfig};
use iroh::protocol::Router;
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey, TransportAddr, Watcher};
use n0_future::StreamExt;
use std::collections::{BTreeMap, HashMap};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{watch, Semaphore};
use tokio::task::JoinHandle;
use zeroize::Zeroizing;

/// The member's approved devices, as the device list knows them now (`orbiters_sync::Peers`, F-api.md §7). Asked at
/// every handshake and every incoming request, so that a device removed is refused at once even before
/// [`Link::peers_changed`] closes its connections. It must answer from memory: it is called on the network's path.
pub trait Peers: Send + Sync + 'static {
    fn approved(&self) -> Vec<DeviceId>;
    /// The key that LAN announcements are tagged with (derived from the account sync key, LINK.md "Finding peers"):
    /// `None` (a pending device, no sync key yet) and no LAN discovery runs.
    fn lan_key(&self) -> Option<[u8; 32]> {
        None
    }
}

/// The mailbox's `link` items (F-api.md §4 and §7: `orbiters_sync::link::publish` and `read_all`): this device's
/// addressing record out, every approved device's in. Blocking calls (HTTPS); they run on the blocking pool.
pub trait Signalling: Send + Sync + 'static {
    fn publish(&self, payload: &[u8]) -> Result<(), String>;
    /// (device, payload, published at in Unix ms) for every approved device that published one.
    fn read_all(&self) -> Result<Vec<(DeviceId, Vec<u8>, u64)>, String>;
}

/// The files this device serves, by BLAKE3 hash (the picture index, stream P). The bytes served are hashed again by
/// whoever receives them: a file changed since it was indexed fails there and is not kept.
pub trait BlobSource: Send + Sync + 'static {
    fn path_of(&self, hash: &[u8; 32]) -> Option<PathBuf>;
}

/// Whether the network this device is on now is metered (the platform says so: Windows' connection cost, a phone's
/// cellular data). Background fetches wait for an unmetered one; what the person asked for goes anyway.
pub trait NetworkCost: Send + Sync + 'static {
    fn metered(&self) -> bool;
}

/// Where the endpoint listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bind {
    /// Every interface, on a port the system picks (the app).
    Network,
    /// Loopback only: tests, and a process told not to listen on the network (`ORBITERS_NO_NETWORK_LISTENING`): no
    /// firewall prompt, nothing found beyond this computer.
    Loopback,
    /// No IP socket at all, only relays: a test's way to have a connection that can never be direct.
    #[doc(hidden)]
    RelayOnlyForTests,
}

/// Which relays the endpoint may use (LINK.md, "Relays"): none by default.
#[derive(Clone, Debug)]
pub enum RelayPolicy {
    /// No relay: direct paths only (the LAN, an address the router mapped, a reachable public address). Nothing of a
    /// connection passes through anyone else's server.
    Off,
    /// Relays Orbiters runs itself (iroh-relay), for hole punching and small RPC only: blobs never use them.
    Own(Vec<String>),
    /// A relay in the test process, with its self-signed certificate accepted.
    #[doc(hidden)]
    Test(iroh::RelayMap),
}

#[derive(Clone, Debug)]
pub struct Limits {
    /// Blobs served at once; a request over it is answered Busy.
    pub uploads: usize,
    /// Blobs fetched at once; more wait their turn.
    pub downloads: usize,
    /// The bandwidth all uploads together may take, bytes a second (`None`: what the path gives).
    pub upload_bytes_per_sec: Option<u64>,
    /// The largest blob accepted.
    pub max_blob: u64,
    /// Requests a peer may have open at once on one connection.
    pub streams_per_connection: u32,
    pub connect_timeout: Duration,
    pub call_timeout: Duration,
    /// How long a blob transfer waits, with no direct path, for one to come back before it stops (and can resume).
    pub direct_path_grace: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            uploads: 2,
            downloads: 2,
            upload_bytes_per_sec: None,
            max_blob: 8 << 30,
            streams_per_connection: 32,
            connect_timeout: Duration::from_secs(10),
            call_timeout: Duration::from_secs(20),
            direct_path_grace: Duration::from_secs(20),
        }
    }
}

pub struct Config {
    /// The device key's secret (Ed25519): the endpoint's identity, so a device and a peer are one thing.
    pub secret_key: Zeroizing<[u8; 32]>,
    pub bind: Bind,
    pub relay: RelayPolicy,
    /// Announce and look for this member's devices on the local network (mDNS, tagged so only they recognise it).
    pub lan_discovery: bool,
    /// Ask the router for a port mapping (UPnP/PCP/NAT-PMP), for direct paths across the internet.
    pub port_mapping: bool,
    /// Where fetched blobs are kept: `<dir>/<hash>` and, while they arrive, `<dir>/partial/<hash>.part`. Nothing is
    /// ever written anywhere else, and nothing there is ever overwritten.
    pub blob_dir: PathBuf,
    pub limits: Limits,
    pub app_version: String,
    /// The space left on the disk of a folder (`None`: not known): a blob that would leave less than
    /// [`blobs::DISK_MARGIN`] free is not fetched (AGENTS.md's disk-space preflight).
    pub free_space: FreeSpace,
    /// Publishing this device's address again waits at least this long after the last time (the mailbox's writes).
    pub publish_interval: Duration,
    #[doc(hidden)]
    pub insecure_relay_tls_for_tests: bool,
}

impl Config {
    pub fn new(secret_key: [u8; 32], blob_dir: PathBuf) -> Config {
        Config {
            secret_key: Zeroizing::new(secret_key),
            bind: Bind::Network,
            relay: RelayPolicy::Off,
            lan_discovery: true,
            port_mapping: true,
            blob_dir,
            limits: Limits::default(),
            app_version: String::new(),
            free_space: Arc::new(|_| None),
            publish_interval: Duration::from_secs(30),
            insecure_relay_tls_for_tests: false,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error("that device is not one of this member's approved devices")]
    NotApproved,
    #[error("the device could not be reached")]
    Unreachable,
    #[error("the request took too long")]
    Timeout,
    #[error("the request is larger than its kind allows")]
    TooLarge,
    #[error("the other device did not answer as expected: {0}")]
    Protocol(String),
    #[error("the connection ended: {0}")]
    Closed(String),
    #[error("the link is stopped")]
    Stopped,
    #[error("could not start the endpoint: {0}")]
    Start(String),
}

/// What a request came back with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Ok(Bytes),
    /// The other device does not know or handle that kind (an older or newer app).
    Ignored,
    Busy,
    Failed(String),
    /// The other device speaks another version of the protocol.
    Version(u8),
    NotApproved,
}

/// How a device is reached right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeerPath {
    /// On the LAN or hole-punched: blobs can go.
    Direct { rtt_ms: u32 },
    /// Only through a relay: small RPC only; the gallery says "direct connection not possible right now".
    Relayed { rtt_ms: u32 },
    /// No connection now.
    Offline,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkStatus {
    pub peers: BTreeMap<DeviceId, PeerPath>,
    /// Whether LAN discovery runs (it needs the LAN key and the network).
    pub lan_discovery: bool,
}

/// Counters for tests, diagnostics and the soak.
#[derive(Debug, Default)]
pub struct Counters {
    /// Blob bytes this device wrote to a blob stream (whatever the path).
    pub blob_bytes_sent: AtomicU64,
    pub blob_bytes_received: AtomicU64,
    pub requests_served: AtomicU64,
    pub requests_refused: AtomicU64,
    pub handshakes_refused: AtomicU64,
}

pub type FreeSpace = Arc<dyn Fn(&std::path::Path) -> Option<u64> + Send + Sync>;

pub(crate) type ConnKey = (DeviceId, &'static [u8]);

pub(crate) struct Inner {
    pub(crate) endpoint: Endpoint,
    pub(crate) peers: Arc<dyn Peers>,
    pub(crate) signalling: Arc<dyn Signalling>,
    pub(crate) source: Arc<dyn BlobSource>,
    pub(crate) cost: Arc<dyn NetworkCost>,
    pub(crate) handlers: Handlers,
    pub(crate) lookup: MemoryLookup,
    pub(crate) conns: Mutex<HashMap<ConnKey, Connection>>,
    pub(crate) dialing: Mutex<HashMap<ConnKey, Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) status: watch::Sender<LinkStatus>,
    pub(crate) limits: Limits,
    pub(crate) uploads: Semaphore,
    pub(crate) downloads: Semaphore,
    pub(crate) bucket: Option<Mutex<blobs::Bucket>>,
    pub(crate) blob_dir: PathBuf,
    pub(crate) fetching: Mutex<HashMap<[u8; 32], Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) counters: Arc<Counters>,
    pub(crate) app_version: String,
    pub(crate) free_space: FreeSpace,
    pub(crate) relays: bool,
    last_signalling_read: Mutex<Option<Instant>>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    lan: Mutex<Option<lan::Lan>>,
    lan_allowed: bool,
}

pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// One running link. Dropping it without [`Link::shutdown`] stops it too (its tasks are aborted), less politely.
pub struct Link {
    inner: Arc<Inner>,
    router: Router,
}

impl Link {
    /// Binds the endpoint and starts serving. Must be called inside a tokio runtime (multi-threaded, one worker is
    /// enough: LINK.md, "Cost").
    pub async fn start(
        config: Config,
        peers: Arc<dyn Peers>,
        signalling: Arc<dyn Signalling>,
        source: Arc<dyn BlobSource>,
        cost: Arc<dyn NetworkCost>,
        handlers: Handlers,
    ) -> Result<Link, LinkError> {
        let secret = SecretKey::from_bytes(&config.secret_key);
        let lookup = MemoryLookup::with_provenance("orbiters-link");
        let mut transport = QuicTransportConfig::builder();
        transport = transport
            .max_concurrent_bidi_streams(config.limits.streams_per_connection.into())
            .max_concurrent_uni_streams(config.limits.streams_per_connection.into());
        let counters = Arc::new(Counters::default());
        let mut builder = Endpoint::builder(iroh::endpoint::presets::Minimal)
            .secret_key(secret)
            .alpns(vec![wire::ALPN_RPC.to_vec(), wire::ALPN_BLOBS.to_vec()])
            .address_lookup(lookup.clone())
            .transport_config(transport.build())
            .hooks(admission::Admission { peers: peers.clone(), counters: counters.clone() });
        if !config.port_mapping || config.bind != Bind::Network {
            builder = builder.portmapper_config(iroh::endpoint::PortmapperConfig::Disabled);
        }
        if config.bind == Bind::RelayOnlyForTests {
            builder = builder.clear_ip_transports();
        }
        if config.bind == Bind::Loopback {
            builder = builder
                .clear_ip_transports()
                .bind_addr((Ipv4Addr::LOCALHOST, 0))
                .map_err(|e| LinkError::Start(e.to_string()))?
                .bind_addr((Ipv6Addr::LOCALHOST, 0))
                .map_err(|e| LinkError::Start(e.to_string()))?;
        }
        let relays = !matches!(config.relay, RelayPolicy::Off);
        builder = match &config.relay {
            RelayPolicy::Off => builder.relay_mode(RelayMode::Disabled),
            RelayPolicy::Own(urls) => {
                let urls: Vec<iroh::RelayUrl> = urls.iter().filter_map(|u| u.parse().ok()).collect();
                if urls.is_empty() {
                    builder.relay_mode(RelayMode::Disabled)
                } else {
                    builder.relay_mode(RelayMode::custom(urls))
                }
            }
            RelayPolicy::Test(map) => builder.relay_mode(RelayMode::Custom(map.clone())),
        };
        #[cfg(feature = "test-utils")]
        if config.insecure_relay_tls_for_tests {
            builder = builder.ca_tls_config(iroh::tls::CaTlsConfig::insecure_skip_verify());
        }
        let endpoint = builder.bind().await.map_err(|e| LinkError::Start(e.to_string()))?;
        std::fs::create_dir_all(config.blob_dir.join("partial")).map_err(|e| LinkError::Start(e.to_string()))?;
        let inner = Arc::new(Inner {
            endpoint: endpoint.clone(),
            peers,
            signalling,
            source,
            cost,
            handlers,
            lookup,
            conns: Mutex::default(),
            dialing: Mutex::default(),
            status: watch::Sender::new(LinkStatus::default()),
            uploads: Semaphore::new(config.limits.uploads.max(1)),
            downloads: Semaphore::new(config.limits.downloads.max(1)),
            bucket: config.limits.upload_bytes_per_sec.map(|r| Mutex::new(blobs::Bucket::new(r))),
            limits: config.limits,
            blob_dir: config.blob_dir,
            fetching: Mutex::default(),
            counters,
            app_version: config.app_version,
            free_space: config.free_space,
            relays,
            last_signalling_read: Mutex::new(None),
            tasks: Mutex::default(),
            lan: Mutex::new(None),
            lan_allowed: config.lan_discovery && config.bind == Bind::Network,
        });
        let router = Router::builder(endpoint)
            .accept(wire::ALPN_RPC, Accept { inner: Arc::downgrade(&inner), alpn: wire::ALPN_RPC })
            .accept(wire::ALPN_BLOBS, Accept { inner: Arc::downgrade(&inner), alpn: wire::ALPN_BLOBS })
            .spawn();
        let publisher = tokio::spawn(publish_addresses(Arc::downgrade(&inner), config.publish_interval));
        locked(&inner.tasks).push(publisher);
        inner.start_lan();
        Ok(Link { inner, router })
    }

    /// This device's id (its public key).
    pub fn id(&self) -> DeviceId {
        self.inner.endpoint.id()
    }

    /// The endpoint's addresses now (for a test or diagnostics; peers learn them through [`Signalling`] and the LAN).
    pub fn addr(&self) -> EndpointAddr {
        self.inner.endpoint.addr()
    }

    pub fn status(&self) -> watch::Receiver<LinkStatus> {
        self.inner.status.subscribe()
    }

    pub fn counters(&self) -> Arc<Counters> {
        self.inner.counters.clone()
    }

    /// Tells the link a device's address directly (a test, or one learnt another way).
    pub fn add_address(&self, addr: EndpointAddr) {
        self.inner.lookup.add_endpoint_info(addr);
    }

    /// The device list changed (F's `devices_changed`, `key_changed`, `removed`): connections of devices no longer
    /// approved are closed now, and LAN discovery follows the LAN key.
    pub fn peers_changed(&self) {
        self.inner.peers_changed();
    }

    /// A `link` item changed in the mailbox (F's `mailbox_changed` of kind `link`): the records are read again.
    pub async fn signalling_changed(&self) {
        self.inner.read_signalling(true).await;
    }

    /// Asks `to` and waits for its answer.
    pub async fn call(&self, to: DeviceId, kind: Kind, body: &[u8]) -> Result<Reply, LinkError> {
        rpc::call(&self.inner, to, kind, body).await
    }

    /// Tells `to` something, without an answer (an event).
    pub async fn notify(&self, to: DeviceId, kind: Kind, body: &[u8]) -> Result<(), LinkError> {
        rpc::notify(&self.inner, to, kind, body).await
    }

    /// Fetches the blob `hash` from `from` into the blob folder, resuming what an earlier attempt left, and verifies it;
    /// gives its path. Only over a direct path: [`BlobError::NotDirect`] otherwise.
    pub async fn fetch_blob(&self, from: DeviceId, hash: [u8; 32], why: FetchReason) -> Result<PathBuf, BlobError> {
        blobs::fetch(&self.inner, from, hash, why).await
    }

    /// Closes the connections to `peer` (they are made again at the next request; a blob transfer resumes).
    pub fn disconnect(&self, peer: DeviceId) {
        let gone: Vec<Connection> = {
            let mut conns = locked(&self.inner.conns);
            let keys: Vec<ConnKey> = conns.keys().filter(|(id, _)| *id == peer).copied().collect();
            keys.iter().filter_map(|k| conns.remove(k)).collect()
        };
        for c in gone {
            c.close(iroh::endpoint::VarInt::from_u32(0), b"disconnected");
        }
    }

    /// Closes every connection and the endpoint.
    pub async fn shutdown(self) {
        self.inner.stop_lan();
        for t in locked(&self.inner.tasks).drain(..) {
            t.abort();
        }
        locked(&self.inner.conns).clear();
        let _ = self.router.shutdown().await;
        self.inner.endpoint.close().await;
    }

    #[doc(hidden)]
    pub fn endpoint_for_tests(&self) -> &Endpoint {
        &self.inner.endpoint
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.inner.stop_lan();
        for t in locked(&self.inner.tasks).drain(..) {
            t.abort();
        }
    }
}

impl Inner {
    pub(crate) fn approved(&self, id: &DeviceId) -> bool {
        *id != self.endpoint.id() && self.peers.approved().contains(id)
    }

    fn peers_changed(self: &Arc<Self>) {
        let approved = self.peers.approved();
        let gone: Vec<(ConnKey, Connection)> = {
            let mut conns = locked(&self.conns);
            let keys: Vec<ConnKey> = conns.keys().filter(|(id, _)| !approved.contains(id)).copied().collect();
            keys.into_iter().filter_map(|k| conns.remove(&k).map(|c| (k, c))).collect()
        };
        for ((id, _), conn) in gone {
            conn.close(admission::NOT_APPROVED, b"not approved");
            self.lookup.remove_endpoint_info(id);
            self.set_path(id, PeerPath::Offline);
        }
        self.status.send_modify(|s| s.peers.retain(|id, _| approved.contains(id)));
        self.start_lan();
    }

    fn start_lan(self: &Arc<Self>) {
        let mut lan = locked(&self.lan);
        let key = self.peers.lan_key().filter(|_| self.lan_allowed);
        match (key, lan.as_ref()) {
            (None, _) => {
                *lan = None;
            }
            (Some(k), Some(running)) if running.key() == k => {}
            (Some(k), _) => {
                *lan = lan::Lan::start(Arc::downgrade(self), k);
            }
        }
        let on = lan.is_some();
        drop(lan);
        self.status.send_if_modified(|s| std::mem::replace(&mut s.lan_discovery, on) != on);
    }

    fn stop_lan(&self) {
        locked(&self.lan).take();
    }

    pub(crate) fn set_path(&self, id: DeviceId, path: PeerPath) {
        self.status.send_if_modified(|s| s.peers.insert(id, path) != Some(path));
    }

    /// Reads every device's record from the mailbox (at most every 10 s unless `force`) into the address lookup.
    pub(crate) async fn read_signalling(self: &Arc<Self>, force: bool) {
        {
            let mut last = locked(&self.last_signalling_read);
            if !force && last.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
                return;
            }
            *last = Some(Instant::now());
        }
        let signalling = self.signalling.clone();
        let Ok(Ok(records)) = tokio::task::spawn_blocking(move || signalling.read_all()).await else { return };
        let approved = self.peers.approved();
        for (device, payload, _at) in records {
            if device == self.endpoint.id() || !approved.contains(&device) {
                continue;
            }
            let Some(record) = wire::LinkRecord::from_bytes(&payload) else { continue };
            if record.device != *device.as_bytes() {
                continue; // a record about another key under this id: ignored
            }
            let mut addrs: Vec<TransportAddr> = record.direct.iter().map(|a| TransportAddr::Ip(*a)).collect();
            if self.relays {
                addrs.extend(record.relay.as_deref().and_then(|u| u.parse().ok()).map(TransportAddr::Relay));
            }
            if !addrs.is_empty() {
                self.lookup.add_endpoint_info(EndpointAddr::from_parts(device, addrs));
            }
        }
    }

    /// The connection to `peer` for `alpn`: the one open, or a new one (at most one dial at a time per peer and
    /// protocol). Addresses come from the LAN and the mailbox; a dial that fails reads the mailbox again once.
    pub(crate) async fn connection(self: &Arc<Self>, peer: DeviceId, alpn: &'static [u8]) -> Result<Connection, LinkError> {
        if !self.approved(&peer) {
            return Err(LinkError::NotApproved);
        }
        let key = (peer, alpn);
        if let Some(c) = self.open_connection(&key) {
            return Ok(c);
        }
        let lock = locked(&self.dialing).entry(key).or_default().clone();
        let _dialing = lock.lock().await;
        if let Some(c) = self.open_connection(&key) {
            return Ok(c);
        }
        if self.lookup.get_endpoint_info(peer).is_none() {
            self.read_signalling(false).await;
        }
        let mut tried_mailbox = false;
        loop {
            let dial = tokio::time::timeout(self.limits.connect_timeout, self.endpoint.connect(peer, alpn)).await;
            match dial {
                Ok(Ok(conn)) => {
                    self.adopt(conn.clone(), alpn);
                    return Ok(conn);
                }
                Ok(Err(_)) | Err(_) if !tried_mailbox => {
                    tried_mailbox = true;
                    self.read_signalling(true).await;
                }
                Ok(Err(_)) => return Err(LinkError::Unreachable),
                Err(_) => return Err(LinkError::Timeout),
            }
        }
    }

    fn open_connection(&self, key: &ConnKey) -> Option<Connection> {
        let mut conns = locked(&self.conns);
        match conns.get(key) {
            Some(c) if c.close_reason().is_none() => Some(c.clone()),
            Some(_) => {
                conns.remove(key);
                None
            }
            None => None,
        }
    }

    /// Keeps `conn` (dialled or accepted) for later requests, serves what the peer asks on it, and follows its paths.
    pub(crate) fn adopt(self: &Arc<Self>, conn: Connection, alpn: &'static [u8]) {
        let peer = conn.remote_id();
        locked(&self.conns).insert((peer, alpn), conn.clone());
        let weak = Arc::downgrade(self);
        let serve = tokio::spawn(rpc::serve(weak.clone(), conn.clone(), alpn));
        let paths = tokio::spawn(follow_paths(weak, conn));
        let mut tasks = locked(&self.tasks);
        tasks.retain(|t| !t.is_finished());
        tasks.push(serve);
        tasks.push(paths);
    }
}

/// The router's side: an accepted connection (already admitted by [`admission::Admission`]) is adopted and served
/// until it closes.
#[derive(Debug, Clone)]
struct Accept {
    inner: std::sync::Weak<Inner>,
    alpn: &'static [u8],
}

impl iroh::protocol::ProtocolHandler for Accept {
    async fn accept(&self, conn: Connection) -> Result<(), iroh::protocol::AcceptError> {
        let Some(inner) = self.inner.upgrade() else { return Ok(()) };
        // Admission refused anyone else at the handshake; this second look covers a removal in between.
        if !inner.approved(&conn.remote_id()) {
            conn.close(admission::NOT_APPROVED, b"not approved");
            return Ok(());
        }
        inner.adopt(conn.clone(), self.alpn);
        drop(inner);
        conn.closed().await;
        Ok(())
    }
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner").field("id", &self.endpoint.id()).finish()
    }
}

/// Publishes this device's addresses through the mailbox whenever they change, at most every `interval`.
async fn publish_addresses(inner: std::sync::Weak<Inner>, interval: Duration) {
    let Some(mut watcher) = inner.upgrade().map(|i| i.endpoint.watch_addr()) else { return };
    let mut last: Option<(Vec<SocketAddr>, Option<String>)> = None;
    let mut last_at: Option<Instant> = None;
    loop {
        let addr = watcher.get();
        let mut direct: Vec<SocketAddr> = addr.ip_addrs().copied().collect();
        direct.sort();
        let relay = addr.relay_urls().next().map(|u| u.to_string());
        let now = (direct.clone(), relay.clone());
        if !direct.is_empty() && last.as_ref() != Some(&now) {
            if let Some(at) = last_at {
                let wait = interval.saturating_sub(at.elapsed());
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                    continue; // look at the newest addresses after the wait
                }
            }
            let Some(i) = inner.upgrade() else { return };
            let record = wire::LinkRecord { v: 1, device: *i.endpoint.id().as_bytes(), direct, relay, at_ms: now_ms() };
            let signalling = i.signalling.clone();
            drop(i);
            let bytes = record.to_bytes();
            last_at = Some(Instant::now());
            match tokio::task::spawn_blocking(move || signalling.publish(&bytes)).await {
                Ok(Ok(())) => last = Some(now),
                _ => {
                    tracing::debug!("link: the address could not be published; again in {interval:?}");
                    tokio::time::sleep(interval).await;
                    continue;
                }
            }
        }
        if watcher.updated().await.is_err() {
            return;
        }
    }
}

/// Follows a connection's paths into [`LinkStatus`]: direct when the selected path is an IP one.
async fn follow_paths(inner: std::sync::Weak<Inner>, conn: Connection) {
    let peer = conn.remote_id();
    let mut paths = conn.paths_stream();
    while let Some(list) = paths.next().await {
        let path = list.iter().find(|p| p.is_selected()).map_or(PeerPath::Offline, |p| {
            let rtt_ms = p.rtt().as_millis().min(u32::MAX as u128) as u32;
            if p.is_ip() {
                PeerPath::Direct { rtt_ms }
            } else {
                PeerPath::Relayed { rtt_ms }
            }
        });
        let Some(i) = inner.upgrade() else { return };
        i.set_path(peer, path);
    }
    if let Some(i) = inner.upgrade() {
        // Another connection to that peer may still be up; it reports its own paths.
        let other = locked(&i.conns).iter().any(|((id, _), c)| *id == peer && c.close_reason().is_none());
        if !other {
            i.set_path(peer, PeerPath::Offline);
        }
    }
}
