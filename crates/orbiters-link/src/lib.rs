//! The short-term bridge between one member's own devices (SPEC.md, "The short-term bridge"; the decisions and their
//! reasons are in `LINK.md` beside this crate): an iroh endpoint whose identity is the device key, that talks only with
//! the member's other approved devices, over two protocols: small RPC ([`wire::ALPN_RPC`]) and content-addressed blobs
//! ([`wire::ALPN_BLOBS`]) that travel only on a direct path, never through a relay.
//!
//! Nothing here knows a window, the app's folders or the Orbiters server: the device list is [`Peers`], the
//! mailbox's `link/<device_id>` items are [`Signalling`], the files a device serves are [`BlobSource`], and whether the
//! network costs money is [`NetworkCost`]. The desktop app implements them over `orbiters-sync`; a phone will too.
//! Links run side by side independently, sharing only download locks when given the same blob folder. On Windows,
//! COM's multithreaded apartment is held from the first link's start ([`hold_the_apartment`]).

mod admission;
mod background;
mod blobs;
mod lan;
mod mdns;
pub mod memory;
mod rpc;
mod store;
pub mod wire;

pub use background::{device_id_of, lan_key_from, new_secret_key, Background, THREAD as RUNTIME_THREAD};
pub use blobs::{hash_of, BlobError, FetchReason, Size, DISK_MARGIN};
pub use iroh::EndpointId as DeviceId;
pub use rpc::{EventHandler, Handlers, RequestHandler};
pub use wire::{Kind, KINDS};

use bytes::Bytes;
use iroh::address_lookup::memory::MemoryLookup;
use iroh::endpoint::{Connection, QuicTransportConfig};
use iroh::protocol::Router;
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey, TransportAddr, Watcher};
use n0_future::StreamExt;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{watch, Semaphore};
use tokio::task::JoinHandle;
use zeroize::Zeroizing;

/// The member's approved devices, as the device list knows them now (`orbiters_sync::Peers`, F-api.md §7). Asked at
/// every handshake and every incoming request, so that a device removed is refused at once even before
/// [`Link::peers_changed`] closes its connections. It must answer from memory: it is called on the network's path.
///
/// It decides who is let in, so it must be the roster `orbiters-sync` has verified (additions and removals signed by an
/// approved device), never the server's list as it comes (review 1130, B03).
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
    /// Asks `to`, which can only call out, to dial this device on `alpn` (an item in the mailbox addressed to it; direct
    /// messages through the server were cut, DESIGN-V2 §0). The answer is its connection, waited for by the link.
    fn ask_to_dial(&self, _to: DeviceId, _alpn: &'static [u8]) -> Result<(), String> {
        Err("no way to ask".into())
    }
}

/// The files this device serves, by BLAKE3 hash (the picture index, stream P). The bytes served are hashed again by
/// whoever receives them: a file changed since it was indexed fails there and is not kept.
pub trait BlobSource: Send + Sync + 'static {
    fn path_of(&self, hash: &[u8; 32]) -> Option<PathBuf>;
    /// Asked again before every 256 KB of a blob being sent: `false` ends the transfer there (an authorization that ran
    /// out, a picture removed from the index meanwhile).
    fn still(&self, _hash: &[u8; 32]) -> bool {
        true
    }
    /// Asked before every 256 KB too, from memory: somebody plays on this computer, so what all devices fetch from it
    /// together keeps to [`GENTLE_BYTES_PER_SEC`].
    fn gently(&self) -> bool {
        false
    }
}

/// What a computer sends beside a game: a photo asked for still comes at once, a long recording leaves the game its disk
/// and its line. The same as for a 3D view made for another computer (docs/devices-sync.md).
pub const GENTLE_BYTES_PER_SEC: u64 = 10 << 20;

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
    /// The two-process harness can exclude IPv6 on both ends.
    #[doc(hidden)]
    LoopbackV4ForTests,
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
    /// The bandwidth all uploads together may take, bytes a second (`None`: what the path gives). Finite by default, so
    /// that a device asking for everything cannot take a computer's whole network while VRChat runs.
    pub upload_bytes_per_sec: Option<u64>,
    /// The largest blob accepted.
    pub max_blob: u64,
    /// Requests a peer may have open at once on one connection.
    pub streams_per_connection: u32,
    pub connect_timeout: Duration,
    pub call_timeout: Duration,
    /// How long a blob transfer waits, with no direct path, for one to come back before it stops (and can resume).
    pub direct_path_grace: Duration,
    /// Requests (RPC, events and blob requests together) one device may make a second, and in a burst: over it, `Busy`.
    pub requests_per_sec: u32,
    pub request_burst: u32,
    /// Requests of one device handled at once, over all its connections.
    pub inflight_per_device: u32,
    /// Requests handled at once, all devices together.
    pub handlers: usize,
    /// Connections kept at once, all devices together (one per device and protocol is the rule; this is the bound).
    pub max_connections: usize,
    /// A write (a reply, a piece of a blob) that makes no progress for this long ends its stream: a device that stops
    /// reading frees what it held.
    pub stall_timeout: Duration,
    /// How long a request waits for a device that can only call out to call back once asked.
    pub reverse_wait: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            uploads: 2,
            downloads: 2,
            upload_bytes_per_sec: Some(40 << 20),
            max_blob: 1_u64 << 40, // 1 TiB, still bounded by advertised size and available disk space.
            streams_per_connection: 32,
            connect_timeout: Duration::from_secs(10),
            call_timeout: Duration::from_secs(20),
            direct_path_grace: Duration::from_secs(20),
            requests_per_sec: 200,
            request_burst: 400,
            inflight_per_device: 16,
            handlers: 64,
            max_connections: 64,
            stall_timeout: Duration::from_secs(30),
            reverse_wait: Duration::from_secs(30),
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
    /// The address is published again after this long even when it did not change (less up to an eighth, at random),
    /// well before the mailbox's `link` item expires (7 days, F-api.md §4).
    pub refresh_interval: Duration,
    /// How long a device whose dial failed is left alone before the next one ([`Background::maintain_peers`]); twice as long
    /// after each further miss, up to five minutes.
    pub redial_after: Duration,
    /// Whether this computer lets other devices connect to the endpoint's UDP port (the platform's firewall), asked with
    /// the port once bound and at each [`Link::peers_changed`]. `Blocked`: the link runs outbound-only.
    pub inbound: InboundCheck,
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
            refresh_interval: Duration::from_secs(24 * 3600),
            redial_after: Duration::from_secs(2),
            inbound: Arc::new(|_| Inbound::Unknown),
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
    /// That device cannot be called (its firewall): it reaches this one when it needs to.
    #[error("that device only calls out")]
    OutboundOnly,
    /// Both devices can only call out (their firewalls): no direct connection between them is possible.
    #[error("both devices only call out")]
    BothOutboundOnly,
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
    /// A kind that travels on direct paths only ([`wire::Kind::direct_only`]) and the connection has none: "direct
    /// connection not possible right now". Nothing of the request was sent.
    #[error("direct connection not possible right now")]
    NotDirect,
    /// Whoever asked wants it no more ([`Link::call_while`]). Nothing of the request was sent.
    #[error("called off before it was sent")]
    CalledOff,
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
    /// On the LAN (`lan`: the other end's address is a private one) or hole-punched across the internet: blobs can go.
    Direct { rtt_ms: u32, lan: bool },
    /// Only through a relay: small RPC only; the gallery says "direct connection not possible right now".
    Relayed { rtt_ms: u32 },
    /// No connection now (none was needed, or it ended).
    Offline,
    /// The last attempt to connect failed: "not possible right now".
    Unreachable,
}

/// Whether other devices can connect to this one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Inbound {
    Allowed,
    /// The firewall blocks incoming connections: this device only calls out (no LAN announcement, its record says so).
    Blocked,
    /// Not known (no check on this platform, or it failed): treated as allowed.
    #[default]
    Unknown,
}

/// What [`Config::inbound`] is: given the bound UDP port, says whether incoming connections reach it. Blocking (it may
/// ask the system); never prompts or asks for elevation.
pub type InboundCheck = Arc<dyn Fn(u16) -> Inbound + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkStatus {
    pub peers: BTreeMap<DeviceId, PeerPath>,
    /// Whether LAN discovery runs (it needs the LAN key and the network).
    pub lan_discovery: bool,
    /// Whether this device can be called; `Blocked` is "outbound only", for the UI to say.
    pub inbound: Inbound,
    /// The other devices that said they can only call out.
    pub outbound_only_peers: BTreeSet<DeviceId>,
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
    /// Requests answered Busy (or events dropped) by the per-device and global budgets.
    pub requests_limited: AtomicU64,
    /// Connections closed because another one to the same device and protocol won (both dialled at once).
    pub connections_superseded: AtomicU64,
    /// Blob streams ended because the receiver stopped reading.
    pub uploads_stalled: AtomicU64,
}

pub type FreeSpace = Arc<dyn Fn(&std::path::Path) -> Option<u64> + Send + Sync>;

pub(crate) type ConnKey = (DeviceId, &'static [u8]);

/// A connection the link knows: every one, to be closed all together when its device is removed (review 1130, B13).
pub(crate) struct Live {
    pub(crate) conn: Connection,
    pub(crate) alpn: &'static [u8],
    since: Instant,
}

/// What one device is using now: its request tokens and its requests being handled.
struct PeerUse {
    tokens: f64,
    last: Instant,
    inflight: u32,
}

pub(crate) struct Inner {
    pub(crate) endpoint: Endpoint,
    pub(crate) peers: Arc<dyn Peers>,
    pub(crate) signalling: Arc<dyn Signalling>,
    pub(crate) source: Arc<dyn BlobSource>,
    pub(crate) cost: Arc<dyn NetworkCost>,
    pub(crate) handlers: Handlers,
    pub(crate) lookup: MemoryLookup,
    /// The devices this one's LAN discovery found (their tag verified), and when: announcements stay inside the local network,
    /// so such a device is "on your network" whichever address the path took (a router can hairpin a public one).
    pub(crate) on_lan: Mutex<HashMap<DeviceId, Instant>>,
    pub(crate) conns: Mutex<HashMap<DeviceId, Vec<Live>>>,
    usage: Mutex<HashMap<DeviceId, PeerUse>>,
    /// When `reach_all` last tried a device it could not reach.
    tried: Mutex<HashMap<DeviceId, Instant>>,
    handler_budget: Arc<Semaphore>,
    /// Bytes promised to downloads under way, so that two of them do not count the same free space.
    pub(crate) reserved: Mutex<u64>,
    relay_urls: Vec<iroh::RelayUrl>,
    outbound_only: std::sync::atomic::AtomicBool,
    inbound_check: InboundCheck,
    republish: Arc<tokio::sync::Notify>,
    /// Woken at every connection adopted: a request waiting for a device to call back.
    adopted: tokio::sync::Notify,
    pub(crate) dialing: Mutex<HashMap<ConnKey, Arc<tokio::sync::Mutex<()>>>>,
    pub(crate) status: watch::Sender<LinkStatus>,
    pub(crate) limits: Limits,
    pub(crate) uploads: Semaphore,
    pub(crate) downloads: Semaphore,
    pub(crate) bucket: Option<Mutex<blobs::Bucket>>,
    pub(crate) gentle: Mutex<blobs::Bucket>,
    pub(crate) blob_dir: PathBuf,
    pub(crate) fetching: Arc<FetchLocks>,
    pub(crate) counters: Arc<Counters>,
    pub(crate) app_version: String,
    pub(crate) free_space: FreeSpace,
    last_signalling_read: Mutex<Option<Instant>>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    lan: Mutex<Option<lan::Lan>>,
    lan_allowed: bool,
    /// When a large reply of each kind last left.
    pub(crate) large: Mutex<HashMap<u16, Instant>>,
    /// Tests: the direct path a request came by is gone by the time its reply is ready.
    pub(crate) no_way_back: std::sync::atomic::AtomicBool,
}

/// The close code of a connection that lost to another one to the same device and protocol.
pub(crate) const SUPERSEDED: iroh::endpoint::VarInt = iroh::endpoint::VarInt::from_u32(409);

pub(crate) enum Refusal {
    NotApproved,
    Busy,
}

/// One request let in by [`Inner::admit`]; its device's share and the global budget come back when it is dropped.
pub(crate) struct Admitted {
    inner: std::sync::Weak<Inner>,
    peer: DeviceId,
    _permit: tokio::sync::OwnedSemaphorePermit,
}

impl Drop for Admitted {
    fn drop(&mut self) {
        if let Some(i) = self.inner.upgrade() {
            if let Some(u) = locked(&i.usage).get_mut(&self.peer) {
                u.inflight = u.inflight.saturating_sub(1);
            }
        }
    }
}

type FetchLocks = Mutex<HashMap<[u8; 32], Arc<tokio::sync::Mutex<()>>>>;

/// Turning sync back on can open the same folder before the previous worker finishes cancelling.
/// Its final discard must see the new fetch, and two receivers must never append to the same partial.
fn fetch_locks(dir: &std::path::Path) -> Arc<FetchLocks> {
    use std::sync::{LazyLock, Weak};
    static FOLDERS: LazyLock<Mutex<HashMap<PathBuf, Weak<FetchLocks>>>> = LazyLock::new(Mutex::default);
    let mut folders = locked(&FOLDERS);
    folders.retain(|_, locks| locks.strong_count() > 0);
    if let Some(locks) = folders.get(dir).and_then(Weak::upgrade) {
        return locks;
    }
    let locks = Arc::new(FetchLocks::default());
    folders.insert(dir.to_owned(), Arc::downgrade(&locks));
    locks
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

/// Keeps COM's multithreaded apartment (MTA) in this process from the first link on, for good.
///
/// iroh asks Windows for the default route through WMI at its start and at every network change (`netwatch`, on threads of
/// the runtime's blocking pool). Those threads join no apartment: they use the MTA that another thread of the program
/// happens to be in, and make sure of one of their own only when there is none. When that other thread left the MTA in the
/// middle of a question and was the last one in it, COM ended the apartment and unloaded WMI's DLLs under the call: an
/// access violation on a link's thread (the desktop tests, 2026-12-21; `tests/com_apartment.rs`). The cookie is never
/// handed back: a question may outlive its link.
#[cfg(windows)]
fn hold_the_apartment() -> Result<(), LinkError> {
    use windows::Win32::System::Com::CoIncrementMTAUsage;
    static HELD: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    // SAFETY: a plain call, from any thread; it needs no apartment of the caller's.
    HELD.get_or_init(|| unsafe { CoIncrementMTAUsage() }.map(drop).map_err(|e| format!("COM's multithreaded apartment: {e}"))).clone().map_err(LinkError::Start)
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
        // Before the endpoint: iroh asks for the default route as soon as it is bound.
        #[cfg(windows)]
        hold_the_apartment()?;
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
        if matches!(config.bind, Bind::Loopback | Bind::LoopbackV4ForTests) {
            builder = builder
                .clear_ip_transports()
                .bind_addr((Ipv4Addr::LOCALHOST, 0))
                .map_err(|e| LinkError::Start(e.to_string()))?;
        }
        if config.bind == Bind::Loopback {
            builder = builder.bind_addr((Ipv6Addr::LOCALHOST, 0))
                .map_err(|e| LinkError::Start(e.to_string()))?;
        }
        // The relays this device uses, and the only ones it accepts in another device's record.
        let relay_urls: Vec<iroh::RelayUrl> = match &config.relay {
            RelayPolicy::Off => Vec::new(),
            RelayPolicy::Own(urls) => urls.iter().filter_map(|u| u.parse().ok()).collect(),
            RelayPolicy::Test(map) => map.urls(),
        };
        let relays = !relay_urls.is_empty();
        builder = match &config.relay {
            RelayPolicy::Test(map) => builder.relay_mode(RelayMode::Custom(map.clone())),
            _ if relays => builder.relay_mode(RelayMode::custom(relay_urls.clone())),
            _ => builder.relay_mode(RelayMode::Disabled),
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
            on_lan: Mutex::default(),
            conns: Mutex::default(),
            usage: Mutex::default(),
            tried: Mutex::default(),
            handler_budget: Arc::new(Semaphore::new(config.limits.handlers.max(1))),
            reserved: Mutex::new(0),
            relay_urls,
            outbound_only: std::sync::atomic::AtomicBool::new(false),
            inbound_check: config.inbound,
            republish: Arc::new(tokio::sync::Notify::new()),
            adopted: tokio::sync::Notify::new(),
            dialing: Mutex::default(),
            status: watch::Sender::new(LinkStatus::default()),
            uploads: Semaphore::new(config.limits.uploads.max(1)),
            downloads: Semaphore::new(config.limits.downloads.max(1)),
            bucket: config.limits.upload_bytes_per_sec.map(|r| Mutex::new(blobs::Bucket::new(r))),
            gentle: Mutex::new(blobs::Bucket::new(GENTLE_BYTES_PER_SEC)),
            limits: config.limits,
            fetching: fetch_locks(&config.blob_dir),
            blob_dir: config.blob_dir,
            counters,
            app_version: config.app_version,
            free_space: config.free_space,
            last_signalling_read: Mutex::new(None),
            tasks: Mutex::default(),
            lan: Mutex::new(None),
            lan_allowed: config.lan_discovery && config.bind == Bind::Network,
            large: Mutex::default(),
            no_way_back: std::sync::atomic::AtomicBool::new(false),
        });
        let router = Router::builder(endpoint)
            .accept(wire::ALPN_RPC, Accept { inner: Arc::downgrade(&inner), alpn: wire::ALPN_RPC })
            .accept(wire::ALPN_BLOBS, Accept { inner: Arc::downgrade(&inner), alpn: wire::ALPN_BLOBS })
            .spawn();
        inner.check_inbound().await;
        let publisher = tokio::spawn(publish_addresses(Arc::downgrade(&inner), config.publish_interval, config.refresh_interval));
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

    /// Calls `noted` each time this computer's own addresses, as the link sees them, become others: a network joined, left or
    /// changed. Never with what they are. It ends with the link.
    pub fn on_addresses(&self, noted: impl Fn() + Send + 'static) {
        let mut watcher = self.inner.endpoint.watch_addr();
        let own = |addr: EndpointAddr| addr.ip_addrs().map(|a| a.ip()).collect::<BTreeSet<_>>();
        let task = tokio::spawn(async move {
            let mut before = own(watcher.get());
            while let Ok(now) = watcher.updated().await.map(own) {
                if now != before {
                    before = now;
                    noted();
                }
            }
        });
        locked(&self.inner.tasks).push(task);
    }

    /// Whether something else than answers of `kind` is on its way to another device: a file, or large answers one after another.
    pub fn sends_besides(&self, kind: wire::Kind) -> bool {
        let i = &self.inner;
        i.uploads.available_permits() < i.limits.uploads.max(1) || locked(&i.large).iter().any(|(k, at)| *k != kind.id && at.elapsed() < rpc::ONE_AFTER_ANOTHER)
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
        self.call_while(to, kind, body, &|| true).await
    }

    /// [`Link::call`], if `still` says so once there is a way to `to`, however long that took: otherwise nothing of it is sent
    /// ([`LinkError::CalledOff`]).
    pub async fn call_while<S: Fn() -> bool + ?Sized>(&self, to: DeviceId, kind: Kind, body: &[u8], still: &S) -> Result<Reply, LinkError> {
        rpc::call(&self.inner, to, kind, body, still).await
    }

    /// Tells `to` something, without an answer (an event).
    pub async fn notify(&self, to: DeviceId, kind: Kind, body: &[u8]) -> Result<(), LinkError> {
        rpc::notify(&self.inner, to, kind, body).await
    }

    /// Fetches the blob `hash` from `from` into the blob folder, resuming what an earlier attempt left, and verifies it;
    /// gives its path. Only over a direct path: [`BlobError::NotDirect`] otherwise.
    pub async fn fetch_blob(&self, from: DeviceId, hash: [u8; 32], why: FetchReason) -> Result<PathBuf, BlobError> {
        blobs::fetch(&self.inner, from, hash, why, Size::AtMost(self.inner.limits.max_blob), &self.inner.blob_dir).await
    }

    /// [`Link::fetch_blob`] of a blob whose size is known (`Size::Exactly`) or bounded (`Size::AtMost`): a blob of another
    /// size is refused before its first byte is written ([`BlobError::TooLarge`]), a cached one too (and removed).
    pub async fn fetch_blob_sized(&self, from: DeviceId, hash: [u8; 32], why: FetchReason, size: Size) -> Result<PathBuf, BlobError> {
        blobs::fetch(&self.inner, from, hash, why, size, &self.inner.blob_dir).await
    }

    /// [`Link::fetch_blob_sized`] into a folder of the caller's own, for what is read once and thrown away: nothing of the blob
    /// folder is looked at, given or removed.
    pub async fn fetch_blob_into(&self, dir: &std::path::Path, from: DeviceId, hash: [u8; 32], why: FetchReason, size: Size) -> Result<PathBuf, BlobError> {
        blobs::fetch(&self.inner, from, hash, why, size, dir).await
    }

    /// Closes the connections to `peer` (they are made again at the next request; a blob transfer resumes).
    pub fn disconnect(&self, peer: DeviceId) {
        self.inner.close_all(peer, iroh::endpoint::VarInt::from_u32(0), b"disconnected");
    }

    /// Dials `peer` on `alpn` in the background (asked by `peer` through the mailbox: it can only be reached that way).
    pub fn dial_back(&self, peer: DeviceId, alpn: &'static [u8]) {
        let inner = self.inner.clone();
        locked(&self.inner.tasks).push(tokio::spawn(async move {
            let _ = inner.connection(peer, alpn).await;
        }));
    }

    /// Makes sure there is a connection to every approved device that can be reached, so that the status says how each
    /// is reached (and events can flow). Devices already connected cost nothing; one whose last try failed is tried
    /// again at most every `again`.
    pub fn reach_all(&self, again: Duration) {
        let inner = self.inner.clone();
        locked(&self.inner.tasks).push(tokio::spawn(async move {
            let peers: Vec<DeviceId> = inner.peers.approved().into_iter().filter(|p| *p != inner.endpoint.id()).collect();
            for peer in peers {
                if inner.open_connection(&(peer, wire::ALPN_RPC)).is_some() {
                    continue;
                }
                let tried = locked(&inner.tried).get(&peer).copied();
                if tried.is_some_and(|t| t.elapsed() < again) {
                    continue;
                }
                locked(&inner.tried).insert(peer, Instant::now());
                let i = inner.clone();
                tokio::spawn(async move {
                    if i.connection(peer, wire::ALPN_RPC).await.is_ok() {
                        locked(&i.tried).remove(&peer);
                    }
                });
            }
        }));
    }

    /// The open connections to `peer` the link holds (one per protocol is the rule).
    pub fn connections(&self, peer: DeviceId) -> usize {
        locked(&self.inner.conns).get(&peer).map_or(0, |l| l.iter().filter(|c| c.conn.close_reason().is_none()).count())
    }

    /// Asks the platform again whether incoming connections reach this device (after a firewall change).
    pub async fn recheck_inbound(&self) {
        self.inner.check_inbound().await;
        self.inner.start_lan();
    }

    #[doc(hidden)]
    /// Dials `peer` even when a connection is open, as a device that has not seen it yet would (two dialling at once).
    pub async fn dial_again_for_tests(&self, peer: DeviceId, alpn: &'static [u8]) -> Result<(), LinkError> {
        let conn = self.inner.endpoint.connect(peer, alpn).await.map_err(|e| LinkError::Closed(e.to_string()))?;
        self.inner.adopt(conn, alpn).map(|_| ()).ok_or(LinkError::NotApproved)
    }

    /// Closes every connection and the endpoint.
    pub async fn shutdown(self) {
        self.inner.stop_lan();
        for t in locked(&self.inner.tasks).drain(..) {
            t.abort();
        }
        let all: Vec<Live> = locked(&self.inner.conns).drain().flat_map(|(_, l)| l).collect();
        for live in all {
            live.conn.close(iroh::endpoint::VarInt::from_u32(0), b"stopping");
        }
        let _ = self.router.shutdown().await;
        self.inner.endpoint.close().await;
    }

    #[doc(hidden)]
    /// What the link knows of `peer`'s addresses (a test's look; `None`: nothing).
    pub fn addresses_for_tests(&self, peer: DeviceId) -> Option<String> {
        self.inner.lookup.get_endpoint_info(peer).map(|i| format!("{i:?}"))
    }

    #[doc(hidden)]
    pub fn no_way_back_for_tests(&self) {
        self.inner.no_way_back.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    #[doc(hidden)]
    /// The direct path a question to `peer` takes now, and every one of the connection.
    pub fn direct_paths_for_tests(&self, peer: DeviceId) -> Option<(noq::PathId, Vec<noq::PathId>)> {
        let conn = self.inner.open_connection(&(peer, wire::ALPN_RPC))?;
        let all = conn.paths().iter().filter(|p| p.is_ip()).map(|p| p.id()).collect();
        Some((blobs::direct_path(&conn)?, all))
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
        let gone: Vec<DeviceId> = locked(&self.conns).keys().filter(|id| !approved.contains(id)).copied().collect();
        for id in gone {
            // Every connection of a removed device, tracked or superseded: its transfers end with them.
            self.close_all(id, admission::NOT_APPROVED, b"not approved");
            self.lookup.remove_endpoint_info(id);
        }
        locked(&self.usage).retain(|id, _| approved.contains(id));
        locked(&self.tried).clear();
        self.status.send_modify(|s| {
            s.peers.retain(|id, _| approved.contains(id));
            s.outbound_only_peers.retain(|id| approved.contains(id));
        });
        self.start_lan();
        // The firewall may have changed too: asked again off this thread.
        let me = Arc::downgrade(self);
        locked(&self.tasks).push(tokio::spawn(async move {
            if let Some(i) = me.upgrade() {
                i.check_inbound().await;
                i.start_lan();
            }
        }));
    }

    /// Closes every connection to `peer` and forgets them.
    pub(crate) fn close_all(&self, peer: DeviceId, code: iroh::endpoint::VarInt, reason: &[u8]) {
        let gone = locked(&self.conns).remove(&peer).unwrap_or_default();
        for live in gone {
            live.conn.close(code, reason);
        }
        self.set_path(peer, PeerPath::Offline);
    }

    /// Asks the platform whether incoming connections reach the bound port; `Blocked` makes this device outbound-only.
    async fn check_inbound(self: &Arc<Self>) {
        let port = self.endpoint.bound_sockets().into_iter().find(|a| a.is_ipv4()).map(|a| a.port()).unwrap_or(0);
        let check = self.inbound_check.clone();
        let inbound = tokio::task::spawn_blocking(move || check(port)).await.unwrap_or(Inbound::Unknown);
        let outbound_only = inbound == Inbound::Blocked;
        let was = self.outbound_only.swap(outbound_only, Ordering::Relaxed);
        self.status.send_if_modified(|s| std::mem::replace(&mut s.inbound, inbound) != inbound);
        if was != outbound_only {
            self.republish.notify_one();
        }
    }

    /// Lets one request of `peer` in: approved, within its rate, its share and the global budget.
    pub(crate) fn admit(self: &Arc<Self>, peer: DeviceId) -> Result<Admitted, Refusal> {
        if !self.approved(&peer) {
            self.counters.requests_refused.fetch_add(1, Ordering::Relaxed);
            return Err(Refusal::NotApproved);
        }
        let busy = || {
            self.counters.requests_limited.fetch_add(1, Ordering::Relaxed);
            Err(Refusal::Busy)
        };
        let Ok(permit) = self.handler_budget.clone().try_acquire_owned() else { return busy() };
        let mut usage = locked(&self.usage);
        let burst = self.limits.request_burst.max(1) as f64;
        let u = usage.entry(peer).or_insert_with(|| PeerUse { tokens: burst, last: Instant::now(), inflight: 0 });
        let now = Instant::now();
        u.tokens = (u.tokens + now.duration_since(u.last).as_secs_f64() * self.limits.requests_per_sec as f64).min(burst);
        u.last = now;
        if u.tokens < 1.0 || u.inflight >= self.limits.inflight_per_device.max(1) {
            drop(usage);
            return busy();
        }
        u.tokens -= 1.0;
        u.inflight += 1;
        Ok(Admitted { inner: Arc::downgrade(self), peer, _permit: permit })
    }

    fn start_lan(self: &Arc<Self>) {
        let mut lan = locked(&self.lan);
        let key = self.peers.lan_key().filter(|_| self.lan_allowed);
        // Outbound-only: looks for the others, does not announce itself (nobody could call it).
        let announce = !self.outbound_only.load(Ordering::Relaxed);
        match (key, lan.as_ref()) {
            (None, _) => {
                *lan = None;
            }
            (Some(k), Some(running)) if running.key() == k && running.announces() == announce => {}
            (Some(k), _) => {
                *lan = None;
                *lan = lan::Lan::start(Arc::downgrade(self), k, announce);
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
        // New addresses: a device that could not be reached is worth trying again at once.
        locked(&self.tried).clear();
        let approved = self.peers.approved();
        for (device, payload, _at) in records {
            if device == self.endpoint.id() || !approved.contains(&device) {
                continue;
            }
            let Some(record) = wire::LinkRecord::from_bytes(&payload) else { continue };
            if record.device != *device.as_bytes() {
                continue; // a record about another key under this id: ignored
            }
            let outbound_only = record.outbound_only;
            self.status.send_if_modified(|s| {
                if outbound_only {
                    s.outbound_only_peers.insert(device)
                } else {
                    s.outbound_only_peers.remove(&device)
                }
            });
            let mut addrs: Vec<TransportAddr> = record.direct.iter().map(|a| TransportAddr::Ip(*a)).collect();
            // Only a relay this device uses itself: a record cannot send it to someone else's server.
            let relay = record.relay.as_deref().and_then(|u| u.parse::<iroh::RelayUrl>().ok()).filter(|u| self.relay_urls.contains(u));
            addrs.extend(relay.map(TransportAddr::Relay));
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
        if self.status.borrow().outbound_only_peers.contains(&peer) {
            return self.reverse(peer, alpn).await;
        }
        let mut tried_mailbox = false;
        loop {
            let dial = tokio::time::timeout(self.limits.connect_timeout, self.endpoint.connect(peer, alpn)).await;
            match dial {
                Ok(Ok(conn)) => return self.adopt(conn, alpn).ok_or(LinkError::NotApproved),
                Ok(Err(_)) | Err(_) if !tried_mailbox => {
                    tried_mailbox = true;
                    self.read_signalling(true).await;
                }
                Ok(Err(_)) => {
                    self.unreachable(peer);
                    return Err(LinkError::Unreachable);
                }
                Err(_) => {
                    self.unreachable(peer);
                    return Err(LinkError::Timeout);
                }
            }
        }
    }

    /// A dial that failed: "not possible right now", unless a connection to that device is up anyway.
    fn unreachable(&self, peer: DeviceId) {
        let up = locked(&self.conns).get(&peer).is_some_and(|l| l.iter().any(|c| c.conn.close_reason().is_none()));
        if !up {
            self.set_path(peer, PeerPath::Unreachable);
        }
    }

    /// `peer` can only call out: it is asked to call this device on `alpn` — over its RPC connection when there is one
    /// (a working RPC connection serves blobs this way too), else through the mailbox — and its call is waited for.
    async fn reverse(self: &Arc<Self>, peer: DeviceId, alpn: &'static [u8]) -> Result<Connection, LinkError> {
        if self.outbound_only.load(Ordering::Relaxed) {
            // Neither can be called: no direct connection without a relay (LINK.md, "Outbound-only").
            self.set_path(peer, PeerPath::Unreachable);
            return Err(LinkError::BothOutboundOnly);
        }
        let key = (peer, alpn);
        let rpc = (alpn != wire::ALPN_RPC).then(|| self.open_connection(&(peer, wire::ALPN_RPC))).flatten();
        let asked = match rpc {
            Some(conn) => rpc::ask_on(self, &conn, wire::DIAL, &[wire::alpn_code(alpn)]).await.is_ok(),
            None => {
                let signalling = self.signalling.clone();
                tokio::task::spawn_blocking(move || signalling.ask_to_dial(peer, alpn)).await.is_ok_and(|r| r.is_ok())
            }
        };
        if !asked {
            return Err(LinkError::OutboundOnly);
        }
        let deadline = tokio::time::Instant::now() + self.limits.reverse_wait;
        loop {
            let woken = self.adopted.notified();
            if let Some(c) = self.open_connection(&key) {
                return Ok(c);
            }
            if tokio::time::timeout_at(deadline, woken).await.is_err() {
                return self.open_connection(&key).ok_or(LinkError::OutboundOnly);
            }
        }
    }

    pub(crate) fn open_connection(&self, key: &ConnKey) -> Option<Connection> {
        let mut conns = locked(&self.conns);
        let list = conns.get_mut(&key.0)?;
        list.retain(|l| l.conn.close_reason().is_none());
        list.iter().find(|l| l.alpn == key.1).map(|l| l.conn.clone())
    }

    /// Keeps `conn` (dialled or accepted) for later requests, serves what the peer asks on it, and follows its paths;
    /// gives the connection to use for that device and protocol, `None` when it is refused.
    ///
    /// One connection per device and protocol: when both devices dialled at once, both keep the connection dialled by
    /// the device whose id is lower (the same choice on both sides), and a device that dials again (it lost the old
    /// one) replaces its own older connection. The other is closed at once. A device that dials when the one held here is older
    /// than two crossing dials can be lost it without a word (its app or its link died, batch 1239): its new one is kept,
    /// whoever dialled the old, and what else is held of that lost link (its blobs' connection) is closed with it: a fetch
    /// would wait on it, and every new dial go to the address it had, until it is found idle.
    pub(crate) fn adopt(self: &Arc<Self>, conn: Connection, alpn: &'static [u8]) -> Option<Connection> {
        let peer = conn.remote_id();
        let me = self.endpoint.id();
        let dialer = |c: &Connection| if c.side() == iroh::endpoint::Side::Client { me } else { peer };
        let (kept, closed, lost) = {
            let mut lost = Vec::new();
            let mut conns = locked(&self.conns);
            // Checked under the lock that `peers_changed` takes: a removal cannot slip between the check and the insert.
            if !self.approved(&peer) {
                (None, Some(conn.clone()), lost)
            } else {
                for list in conns.values_mut() {
                    list.retain(|l| l.conn.close_reason().is_none());
                }
                let total: usize = conns.values().map(Vec::len).sum();
                let list = conns.entry(peer).or_default();
                let (kept, closed) = match list.iter().position(|l| l.alpn == alpn) {
                    Some(i) => {
                        let (d_old, d_new) = (dialer(&list[i].conn), dialer(&conn));
                        // Not at once with the old one: that device has none open any more (it would have used it), and only
                        // this one still holds it, until it is found idle.
                        let lost_there = d_new == peer && list[i].since.elapsed() > CROSSED;
                        let new_wins = d_old == d_new || lost_there || d_new.as_bytes() < d_old.as_bytes();
                        if new_wins {
                            let old = std::mem::replace(&mut list[i], Live { conn: conn.clone(), alpn, since: Instant::now() });
                            if lost_there {
                                lost = list.extract_if(.., |l| l.since.elapsed() > CROSSED).map(|l| l.conn).collect();
                            }
                            (Some(conn.clone()), Some(old.conn))
                        } else {
                            (Some(list[i].conn.clone()), Some(conn.clone()))
                        }
                    }
                    None if total >= self.limits.max_connections => (None, Some(conn.clone())),
                    None => {
                        list.push(Live { conn: conn.clone(), alpn, since: Instant::now() });
                        (Some(conn.clone()), None)
                    }
                };
                (kept, closed, lost)
            }
        };
        for c in lost {
            c.close(SUPERSEDED, b"its link is gone");
        }
        if let Some(c) = closed {
            if kept.is_some() {
                self.counters.connections_superseded.fetch_add(1, Ordering::Relaxed);
                c.close(SUPERSEDED, b"another connection is used");
            } else {
                c.close(admission::NOT_APPROVED, b"refused");
            }
        }
        let kept = kept?;
        self.adopted.notify_waiters();
        if kept.stable_id() == conn.stable_id() {
            let weak = Arc::downgrade(self);
            let serve = tokio::spawn(rpc::serve(weak.clone(), conn.clone(), alpn));
            let paths = tokio::spawn(follow_paths(weak, conn));
            let mut tasks = locked(&self.tasks);
            tasks.retain(|t| !t.is_finished());
            tasks.push(serve);
            tasks.push(paths);
        }
        Some(kept)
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
        let kept = inner.adopt(conn.clone(), self.alpn);
        drop(inner);
        if kept.is_some_and(|k| k.stable_id() == conn.stable_id()) {
            conn.closed().await;
        }
        Ok(())
    }
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner").field("id", &self.endpoint.id()).finish()
    }
}

/// Publishes this device's addresses through the mailbox whenever they change (at most every `interval`), and again
/// before the mailbox item expires (every `refresh`, less up to an eighth so that devices do not all write at once). A
/// relay-only address is published too when relays are allowed. Wakes on address changes, on an inbound change and on
/// the refresh: never polls.
async fn publish_addresses(inner: std::sync::Weak<Inner>, interval: Duration, refresh: Duration) {
    let Some((mut watcher, republish, id)) = inner.upgrade().map(|i| (i.endpoint.watch_addr(), i.republish.clone(), i.endpoint.id())) else { return };
    let refresh = refresh.saturating_sub(jitter(refresh / 8, id.as_bytes())).max(interval);
    type Shape = (Vec<SocketAddr>, Option<String>, bool);
    let mut last: Option<Shape> = None;
    let mut last_at: Option<Instant> = None;
    loop {
        let addr = watcher.get();
        let mut direct: Vec<SocketAddr> = addr.ip_addrs().copied().collect();
        direct.sort();
        let relay = addr.relay_urls().next().map(|u| u.to_string());
        let Some(i) = inner.upgrade() else { return };
        let outbound_only = i.outbound_only.load(Ordering::Relaxed);
        drop(i);
        let now: Shape = (direct.clone(), relay.clone(), outbound_only);
        let publishable = !direct.is_empty() || relay.is_some();
        let due = last_at.is_none_or(|t| t.elapsed() >= refresh);
        if publishable && (last.as_ref() != Some(&now) || due) {
            if let Some(at) = last_at {
                let wait = interval.saturating_sub(at.elapsed());
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                    continue; // look at the newest addresses after the wait
                }
            }
            let Some(i) = inner.upgrade() else { return };
            let record = wire::LinkRecord { v: 1, device: *i.endpoint.id().as_bytes(), direct, relay, at_ms: now_ms(), outbound_only };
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
        let until_refresh = last_at.map_or(refresh, |t| refresh.saturating_sub(t.elapsed()));
        tokio::select! {
            changed = watcher.updated() => if changed.is_err() { return },
            () = republish.notified() => {}
            () = tokio::time::sleep(until_refresh) => {}
        }
    }
}

/// An address of the local network (or this computer): the other device is "on your network".
fn private(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// Whether the other device at `ip` is on this computer's network: a private address, or a global IPv6 address in the same
/// /64 as one of this computer's own (a home network's IPv6 is global: before, two machines on the same Wi-Fi showed
/// "over the internet", batch 1201 H).
fn same_network(ip: std::net::IpAddr, own: &[std::net::IpAddr]) -> bool {
    // A dual-stack socket gives an IPv4 peer as `::ffff:a.b.c.d` (seen on the Mac, batch 1201 H round 2): judged as the IPv4 it is.
    let ip = ip.to_canonical();
    // A private address; or this computer's own public address as the others see it: the peer is behind the same router (a
    // path "hairpinned" through it: seen between the Mac and the Pi, batch 1201 H round 2).
    if private(ip) || own.contains(&ip) {
        return true;
    }
    let std::net::IpAddr::V6(v6) = ip else { return false };
    let prefix = |a: &std::net::Ipv6Addr| u128::from(*a) >> 64;
    own.iter().any(|o| matches!(o, std::net::IpAddr::V6(m) if !m.is_loopback() && !m.is_unicast_link_local() && prefix(m) == prefix(&v6)))
}

/// Two devices that dial each other at once have both connections within this long; made later, they are no crossing.
const CROSSED: Duration = Duration::from_secs(3);
/// A device found by LAN discovery counts as on this network this long after.
const LAN_SEEN_FOR: Duration = Duration::from_secs(15 * 60);

/// Whether a direct path to a device is "on your network": its address says so, or LAN discovery found the device.
fn path_is_lan(ip: std::net::IpAddr, own: &[std::net::IpAddr], found_on_lan: bool) -> bool {
    found_on_lan || same_network(ip, own)
}

/// This computer's own addresses (asked when a path changes; none when the system does not say), and those the endpoint knows
/// itself by (its public address as the others see it among them).
fn own_addresses(inner: Option<&Inner>) -> Vec<std::net::IpAddr> {
    let mut own: Vec<std::net::IpAddr> = if_addrs::get_if_addrs().map(|l| l.into_iter().map(|i| i.ip()).collect()).unwrap_or_default();
    if let Some(i) = inner {
        own.extend(i.endpoint.addr().ip_addrs().map(|a| a.ip().to_canonical()));
    }
    own
}

/// Up to `max`, from `seed` and the time: spreads the devices' refreshes.
fn jitter(max: Duration, seed: &[u8]) -> Duration {
    let mut h = blake3::Hasher::new();
    h.update(seed);
    h.update(&now_ms().to_le_bytes());
    let n = u64::from_le_bytes(h.finalize().as_bytes()[..8].try_into().unwrap_or([0; 8]));
    let max_ms = max.as_millis().max(1) as u64;
    Duration::from_millis(n % max_ms)
}

/// Follows a connection's paths into [`LinkStatus`]: direct when the selected path is an IP one.
async fn follow_paths(inner: std::sync::Weak<Inner>, conn: Connection) {
    let peer = conn.remote_id();
    let mut paths = conn.paths_stream();
    while let Some(list) = paths.next().await {
        // The endpoint selects one path for all connections to a device: one that has another path is up all the same.
        let path = list.iter().find(|p| p.is_selected()).or_else(|| list.iter().find(|p| p.is_ip())).map_or(PeerPath::Offline, |p| {
            let rtt_ms = p.rtt().as_millis().min(u32::MAX as u128) as u32;
            if p.is_ip() {
                let lan = match p.remote_addr() {
                    TransportAddr::Ip(a) => {
                        let i = inner.upgrade();
                        let found = i.as_ref().is_some_and(|i| i.on_lan.lock().unwrap_or_else(|e| e.into_inner()).get(&peer).is_some_and(|t| t.elapsed() < LAN_SEEN_FOR));
                        path_is_lan(a.ip(), &own_addresses(i.as_deref()), found)
                    }
                    _ => false,
                };
                PeerPath::Direct { rtt_ms, lan }
            } else {
                PeerPath::Relayed { rtt_ms }
            }
        });
        let Some(i) = inner.upgrade() else { return };
        i.set_path(peer, path);
    }
    if let Some(i) = inner.upgrade() {
        // Another connection to that peer may still be up; it reports its own paths.
        let other = locked(&i.conns).get(&peer).is_some_and(|l| l.iter().any(|c| c.conn.close_reason().is_none()));
        if !other {
            i.set_path(peer, PeerPath::Offline);
        }
    }
}

#[cfg(test)]
mod network_tests {
    use super::same_network;
    use std::net::IpAddr;

    /// A home's IPv6 is global: a device in this computer's own /64 is on the same network (batch 1201 H saw a Mac and a Pi on
    /// one Wi-Fi labelled "over the internet"); another /64 is not, and private addresses still are.
    #[test]
    fn a_global_ipv6_peer_in_this_computer_s_own_prefix_is_on_the_same_network() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let own = [ip("192.168.1.10"), ip("2001:db8:916:3da0:1c2b:3d4e:5f60:7182"), ip("fe80::1"), ip("::1")];
        assert!(same_network(ip("2001:db8:916:3da0:aaaa:bbbb:cccc:dddd"), &own), "same /64");
        assert!(!same_network(ip("2001:db8:916:3da1::5"), &own), "a neighbouring /64");
        assert!(!same_network(ip("2001:db8:ffff::5"), &own));
        assert!(same_network(ip("192.168.1.180"), &own) && same_network(ip("fd00::5"), &own));
        assert!(!same_network(ip("203.0.113.9"), &own));
        assert!(same_network(ip("::ffff:192.168.1.180"), &own), "an IPv4 peer seen through a dual-stack socket");
        assert!(!same_network(ip("::ffff:203.0.113.9"), &own));
        // The other device at this computer's own public address: both behind the same router.
        let behind = [own.as_slice(), &[ip("198.51.100.7")]].concat();
        assert!(same_network(ip("198.51.100.7"), &behind) && same_network(ip("::ffff:198.51.100.7"), &behind));
        assert!(!same_network(ip("198.51.100.8"), &behind));
        // Found on this network by LAN discovery: on it, whatever address the path took (a hairpinned public one).
        assert!(super::path_is_lan(ip("198.51.100.8"), &own, true) && !super::path_is_lan(ip("198.51.100.8"), &own, false));
        assert!(!same_network(ip("2001:db8:916:3da0::9"), &[ip("fe80::1"), ip("::1")]), "only global own addresses count");
    }
}
