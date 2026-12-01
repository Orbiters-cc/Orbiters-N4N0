//! The direct link between the member's own devices (`orbiters-link`, its `LINK.md`), run by the account's devices actor
//! (`controller/devices.rs`, protocol v2) behind `experimental.device_link` (off, not in Settings).
//!
//! It runs only while this device is a member of its account's verified device log, and with that account's device key as
//! its identity: the actor's end (another account, another environment, signed out, removed) ends it, and a new key (Start
//! again) starts another. Who it admits is the roster of this device's verified log and nothing else; a roster change
//! reaches it at the actor's next turn (a removed device loses every connection). Its addresses travel as the account's
//! encrypted `link` items (`orbiters_sync::link`), and a device that can only call out is asked to call back through a
//! `dial` item addressed to it.

use crate::device_link_view::LinkLine;
use orbiters_core::locks::*;
use orbiters_link::{Background, Bind, BlobSource, Config, Handlers, Inbound, LinkStatus, NetworkCost, PeerPath, Peers, RelayPolicy, Signalling};
use orbiters_sync::engine::Engine;
use orbiters_sync::DeviceId;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};

/// A request to call back lives this long in the mailbox (and is acted on only while this fresh).
const DIAL_TTL_MS: u64 = 10 * 60 * 1000;
/// A device that could not be reached is tried again at most this often (besides every change of the roster or addresses).
const REACH_AGAIN: Duration = Duration::from_secs(300);

/// What the link asks of the actor (which alone owns the engine).
pub enum ToActor {
    /// Publish this device's addressing info (the item `link` about itself).
    Publish(Vec<u8>),
    /// Ask that device (which can only call out) to dial this one on this protocol.
    AskDial([u8; 32], u8),
    /// The link's status changed: the view only.
    Show,
}

pub type Wake = Arc<dyn Fn(ToActor) + Send + Sync>;

fn link_id(d: &DeviceId) -> Option<orbiters_link::DeviceId> {
    orbiters_link::DeviceId::from_bytes(d.as_bytes()).ok()
}

/// The roster of the verified log, as the actor last saw it (minus this device), and the LAN key of the current epoch.
struct Roster {
    ids: RwLock<Vec<orbiters_link::DeviceId>>,
    lan_key: RwLock<Option<[u8; 32]>>,
}

impl Peers for Roster {
    fn approved(&self) -> Vec<orbiters_link::DeviceId> {
        self.ids.read_locked().clone()
    }

    fn lan_key(&self) -> Option<[u8; 32]> {
        *self.lan_key.read_locked()
    }
}

/// The account's mailbox, through the actor: what it last read, and messages to it.
struct Mailbox {
    wake: Wake,
    records: Arc<Mutex<Vec<(orbiters_link::DeviceId, Vec<u8>, u64)>>>,
}

impl Signalling for Mailbox {
    fn publish(&self, payload: &[u8]) -> Result<(), String> {
        (self.wake)(ToActor::Publish(payload.to_vec()));
        Ok(())
    }

    fn read_all(&self) -> Result<Vec<(orbiters_link::DeviceId, Vec<u8>, u64)>, String> {
        Ok(self.records.locked().clone())
    }

    fn ask_to_dial(&self, to: orbiters_link::DeviceId, alpn: &'static [u8]) -> Result<(), String> {
        (self.wake)(ToActor::AskDial(*to.as_bytes(), orbiters_link::wire::alpn_code(alpn)));
        Ok(())
    }
}

/// The files this device serves, by hash: none until the picture index (stream P) gives its own.
#[derive(Default)]
pub struct Served(RwLock<Option<Arc<dyn BlobSource>>>);

impl BlobSource for Served {
    fn path_of(&self, hash: &[u8; 32]) -> Option<std::path::PathBuf> {
        self.0.read_locked().as_ref()?.path_of(hash)
    }
}

/// The link of one account's actor.
pub struct AccountLink {
    /// Held here alone: other threads (the VRChat hand-over and event host, sync 1130 S) keep a `Weak` and never outlive it.
    running: Arc<Background>,
    served: Arc<Served>,
    id: DeviceId,
    roster: Arc<Roster>,
    records: Arc<Mutex<Vec<(orbiters_link::DeviceId, Vec<u8>, u64)>>>,
    epoch: Option<u32>,
    /// `dial` items acted on (source → the server's change counter of the version acted on: a new request is a new version).
    dials_done: HashMap<String, u64>,
    reached_at: Option<Instant>,
    /// Its endpoint has no relay at all: every connection is a direct path, for as long as it lives (sync 1130 S, S15).
    relays_off: bool,
}

impl AccountLink {
    /// Starts the link of `engine`'s device (a member); `wake` reaches the actor. Loopback only in tests and in a process
    /// told not to listen on the network.
    pub fn start(engine: &Engine, wake: Wake, handlers: Handlers) -> Option<AccountLink> {
        let loopback = cfg!(test) || orbiters_core::osc::no_network_listening();
        Self::start_on(engine, wake, if loopback { Bind::Loopback } else { Bind::Network }, orbiters_core::paths::local_data_root(), handlers)
    }

    fn start_on(engine: &Engine, wake: Wake, bind: Bind, data: std::path::PathBuf, handlers: Handlers) -> Option<AccountLink> {
        let id = engine.id();
        let mut config = Config::new(*engine.key().to_bytes(), data.join("link").join(id.to_string()).join("blobs"));
        config.app_version = orbiters_version::get().to_string();
        config.bind = bind;
        config.free_space = Arc::new(orbiters_core::disk::free_space);
        // The firewall does not filter loopback: an endpoint on loopback only is always reachable from this computer.
        config.inbound = if bind == Bind::Loopback { Arc::new(|_| Inbound::Allowed) } else { Arc::new(inbound) };
        let relays_off = matches!(config.relay, RelayPolicy::Off);
        let roster = Arc::new(Roster { ids: RwLock::new(Vec::new()), lan_key: RwLock::new(None) });
        let records = Arc::new(Mutex::new(Vec::new()));
        let mailbox = Arc::new(Mailbox { wake: wake.clone(), records: records.clone() });
        let served = Arc::new(Served::default());
        let running = match Background::start(config, roster.clone(), mailbox, served.clone(), Arc::new(SystemCost), handlers) {
            Ok(running) => Arc::new(running),
            Err(orbiters_link::LinkError::Start(_)) => {
                orbiters_core::log_warn!("the device link could not bind its endpoint"); // i18n: not shown (the log)
                return None;
            }
            Err(_) => {
                orbiters_core::log_warn!("the device link could not start"); // i18n: not shown (the log)
                return None;
            }
        };
        // Every change of how the devices are reached: the view again (no turn, no request to Orbiters).
        let mut status = running.status();
        running.spawn(async move {
            while status.changed().await.is_ok() {
                wake(ToActor::Show);
            }
        });
        orbiters_core::log_info!("the device link runs"); // i18n: not shown (the log)
        let mut link = AccountLink { running, served, id, roster, records, epoch: None, dials_done: HashMap::new(), reached_at: None, relays_off };
        link.turn(engine, 0);
        Some(link)
    }

    /// What this device serves to the others (the picture index, stream P).
    pub fn serve(&self, source: Arc<dyn BlobSource>) {
        *self.served.0.write_locked() = Some(source);
    }

    /// The device this link is (a new key means a new link).
    pub fn id(&self) -> DeviceId {
        self.id
    }

    /// The running link, for a thread that calls the other devices (it ends when the actor drops this link).
    pub fn background(&self) -> Weak<Background> {
        Arc::downgrade(&self.running)
    }

    /// Whether this endpoint can use no relay at all (what a VRChat session may leave by, S15).
    pub fn relays_off(&self) -> bool {
        self.relays_off
    }

    /// How each device is reached, as it changes.
    pub fn watch(&self) -> tokio::sync::watch::Receiver<LinkStatus> {
        self.running.status()
    }

    #[cfg(test)]
    pub(crate) fn running(&self) -> &Background {
        &self.running
    }

    /// Tests: how many calls back this device acted on.
    #[cfg(test)]
    pub(crate) fn dialed(&self) -> usize {
        self.dials_done.len()
    }

    /// After each of the actor's turns: the roster and the LAN key, the others' addresses, the calls back asked of this
    /// device, and a connection to every reachable device.
    pub fn turn(&mut self, engine: &Engine, now: u64) {
        let me = engine.id();
        let ids: Vec<orbiters_link::DeviceId> = engine.roster().iter().filter(|d| **d != me).filter_map(link_id).collect();
        let epoch = engine.ring().epoch();
        let mut changed = false;
        if *self.roster.ids.read_locked() != ids || self.epoch != epoch {
            *self.roster.ids.write_locked() = ids;
            let key = epoch.and_then(|e| engine.ring().get(e)).map(|k| orbiters_link::lan_key_from(k.bytes()));
            *self.roster.lan_key.write_locked() = key;
            self.epoch = epoch;
            // A device removed loses every connection now; the LAN tags follow the key.
            self.running.peers_changed();
            changed = true;
        }
        let records: Vec<_> = orbiters_sync::link::read_all(engine).into_iter().filter_map(|(d, p, at)| Some((link_id(&d)?, p, at))).collect();
        if *self.records.locked() != records {
            *self.records.locked() = records;
            self.running.signalling_changed();
            changed = true;
        }
        self.calls_back(engine, now);
        if changed || self.reached_at.is_none_or(|t| t.elapsed() >= REACH_AGAIN) {
            self.reached_at = Some(Instant::now());
            self.running.reach_all(REACH_AGAIN);
        }
    }

    /// The `dial` items addressed to this device by a member (its writer, verified by the log) and still alive. Freshness is the
    /// item's life by the server's clock (its writer gave it from the server's time, A16) against this device's estimate of that
    /// clock, never the writer's clock against this one's (B6); a request is acted on once per version (the server's counter).
    fn calls_back(&mut self, engine: &Engine, now: u64) {
        let me = engine.id().to_string();
        let roster = engine.roster();
        let t = engine.time(now);
        for (key, slot) in &engine.st.slots {
            let Some(record) = slot.record.as_ref().filter(|r| key.starts_with("dial/") && !r.deleted) else { continue };
            let Some((from, to)) = record.source.split_once('>') else { continue };
            let Ok(from) = from.parse::<DeviceId>() else { continue };
            let alive = slot.expires_at > t;
            let alpn = record.body["alpn"].as_u64().and_then(|c| orbiters_link::wire::alpn_of(c as u8));
            if to != me || slot.writer != Some(from) || !roster.contains(&from) || !alive || self.dials_done.get(&record.source) == Some(&slot.counter) {
                continue;
            }
            if let (Some(alpn), Some(peer)) = (alpn, link_id(&from)) {
                self.dials_done.insert(record.source.clone(), slot.counter);
                self.running.dial_back(peer, alpn);
            }
        }
    }

    /// A message of the link, carried out by the actor on its engine (sent at the turn that follows).
    pub fn message(&mut self, message: ToActor, engine: &mut Engine, now: u64) {
        match message {
            ToActor::Publish(payload) => {
                if let Err(f) = orbiters_sync::link::publish(engine, &payload, now) {
                    orbiters_core::log_warn!("devices: the link's address could not be queued ({f})", f = f); // i18n: not shown (the log)
                }
            }
            ToActor::AskDial(to, code) => {
                let me = engine.id();
                // Who asks whom is inside the encrypted item (its id is a keyed hash); the operation id is random (B6).
                let source = format!("{me}>{}", DeviceId::from_bytes(to));
                if let Err(f) = engine.write(&Engine::op_id(), "dial", &source, json!({ "alpn": code, "n": Engine::op_id() }), false, DIAL_TTL_MS, now) {
                    orbiters_core::log_warn!("devices: a call back could not be asked ({f})", f = f); // i18n: not shown (the log)
                }
            }
            ToActor::Show => {}
        }
    }

    fn status(&self) -> LinkStatus {
        self.running.status().borrow().clone()
    }

    /// This device's own line: only when it can only call out.
    pub fn this_line(&self) -> Option<LinkLine> {
        (self.status().inbound == Inbound::Blocked).then_some(LinkLine::CallsOutOnly)
    }

    /// How `peer` is reached, once that is known.
    pub fn line(&self, peer: &DeviceId) -> Option<LinkLine> {
        let peer = link_id(peer)?;
        let status = self.status();
        let calls_out = status.outbound_only_peers.contains(&peer);
        match status.peers.get(&peer) {
            Some(PeerPath::Direct { lan: true, .. }) => Some(LinkLine::Lan),
            Some(PeerPath::Direct { lan: false, .. }) => Some(LinkLine::Internet),
            Some(PeerPath::Relayed { .. }) => Some(LinkLine::NotPossible),
            Some(PeerPath::Unreachable) if calls_out && status.inbound != Inbound::Blocked => Some(LinkLine::CallsOutOnly),
            Some(PeerPath::Unreachable) => Some(LinkLine::NotPossible),
            Some(PeerPath::Offline) | None if calls_out => Some(LinkLine::CallsOutOnly),
            Some(PeerPath::Offline) | None => None,
        }
    }
}

/// Whether this computer's network costs by the byte, as the system says.
pub struct SystemCost;

impl NetworkCost for SystemCost {
    fn metered(&self) -> bool {
        metered()
    }
}

#[cfg(windows)]
fn metered() -> bool {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    let Ok(cost) = NetworkInformation::GetInternetConnectionProfile().and_then(|p| p.GetConnectionCost()) else { return false };
    let kind = cost.NetworkCostType().unwrap_or(NetworkCostType::Unknown);
    kind == NetworkCostType::Fixed || kind == NetworkCostType::Variable || cost.Roaming().unwrap_or(false) || cost.OverDataLimit().unwrap_or(false)
}

/// Whether Windows' firewall lets incoming UDP reach this program on `port`: asked of the firewall's own manager
/// (`INetFwMgr::IsPortAllowed`, read-only: no rule is added, nothing is shown, no elevation). A program the person never
/// allowed (or blocked at Windows' prompt) is `Blocked`, and the link runs outbound-only.
#[cfg(windows)]
fn inbound(port: u16) -> Inbound {
    use windows::core::BSTR;
    use windows::Win32::NetworkManagement::WindowsFirewall::{INetFwMgr, NetFwMgr, NET_FW_IP_PROTOCOL_UDP, NET_FW_IP_VERSION_ANY};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::System::Variant::VARIANT;
    let Ok(exe) = std::env::current_exe() else { return Inbound::Unknown };
    // SAFETY: COM is initialised on this (blocking-pool) thread for the call and released after; the interface and the
    // VARIANTs live only inside it.
    unsafe {
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let asked = (|| -> windows::core::Result<bool> {
            let firewall: INetFwMgr = CoCreateInstance(&NetFwMgr, None, CLSCTX_INPROC_SERVER)?;
            let (mut allowed, mut restricted) = (VARIANT::default(), VARIANT::default());
            let image = BSTR::from(exe.to_string_lossy().as_ref());
            firewall.IsPortAllowed(&image, NET_FW_IP_VERSION_ANY, i32::from(port), &BSTR::new(), NET_FW_IP_PROTOCOL_UDP, &mut allowed, &mut restricted)?;
            bool::try_from(&allowed)
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        match asked {
            Ok(true) => Inbound::Allowed,
            Ok(false) => Inbound::Blocked,
            Err(_) => Inbound::Unknown,
        }
    }
}

/// macOS's application firewall and Linux' are not asked yet: not known (treated as allowed).
#[cfg(not(windows))]
fn inbound(_port: u16) -> Inbound {
    Inbound::Unknown
}

/// macOS and Linux do not tell a program like this one without more of their frameworks: never metered there yet.
#[cfg(not(windows))]
fn metered() -> bool {
    false
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_s_network_cost_can_be_read() {
        let _ = SystemCost.metered();
    }

    /// Read-only: whatever the answer, the question is asked without a prompt or a change to the firewall.
    #[test]
    fn the_firewall_can_be_asked_about_a_port() {
        let answer = inbound(9);
        #[cfg(windows)]
        assert_ne!(answer, Inbound::Unknown, "Windows' firewall manager answers");
        let _ = answer;
    }
}
