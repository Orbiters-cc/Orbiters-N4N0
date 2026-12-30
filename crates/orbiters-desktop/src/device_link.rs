//! The direct link between the member's own devices (`orbiters-link`, its `LINK.md`), run by the account's devices actor
//! (`controller/devices.rs`, protocol v2) while device sync is on.
//!
//! It runs only while this device is a member of its account's verified device log, and with that account's device key as
//! its identity: the actor's end (another account, another environment, signed out, removed) ends it, and a new key (Start
//! again) starts another. Who it admits is the roster of this device's verified log and nothing else; a roster change
//! reaches it at the actor's next turn (a removed device loses every connection). Its addresses travel as the account's
//! encrypted `link` items (`orbiters_sync::link`), and a device that can only call out is asked to call back through a
//! `dial` item addressed to it.

#[cfg(target_os = "macos")]
mod local_network;

use crate::device_link_view::LinkLine;
use orbiters_core::locks::*;
use orbiters_link::{Background, Bind, BlobSource, Config, Handlers, Inbound, LinkStatus, NetworkCost, PeerPath, Peers, RelayPolicy, Signalling};
use orbiters_sync::engine::Engine;
use orbiters_sync::server::Fail;
use orbiters_sync::DeviceId;
use serde_json::json;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};

/// How long the pictures may be served after the last time the actor verified the member's devices (it does every minute,
/// longer after failures, at most every five): past it, nothing is served until it verifies again.
pub const SERVE_GRACE: Duration = Duration::from_secs(360);

/// A request to call back lives this long in the mailbox (and is acted on only while this fresh).
const DIAL_TTL_MS: u64 = 10 * 60 * 1000;

/// What the link asks of the actor (which alone owns the engine).
pub enum ToActor {
    /// Publish this device's addressing info (the item `link` about itself).
    Publish(Vec<u8>),
    /// Ask that device (which can only call out) to dial this one on this protocol.
    AskDial([u8; 32], u8),
    /// The link's status changed: the view only.
    Show,
    /// Publish this device's picture index pointer (stream P): two numbers, the item `pictures` about itself.
    PicturesPointer(orbiters_pictures::Pointer),
    /// The link's worker is gone ([`AccountLink::died`]): made again at once.
    Died,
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

/// Pictures sent with an action another of the member's computers does for this one (batch 1239): served by their hash, and there
/// as files, only until it is done.
pub struct Lent {
    dir: std::path::PathBuf,
    /// Each with how many actions under way it goes with.
    files: Mutex<HashMap<[u8; 32], usize>>,
}

impl Lent {
    /// In `dir`, emptied: what the last run left there (it stopped in the middle) goes, and what it had fetched.
    fn new(dir: std::path::PathBuf) -> Arc<Lent> {
        let _ = std::fs::remove_dir_all(&dir);
        let lent = Lent { dir, files: Mutex::default() };
        let _ = std::fs::remove_dir_all(lent.fetched());
        Arc::new(lent)
    }

    /// Where the pictures the other computers lend this one come, each into a folder of its own for as long as it is read.
    fn fetched(&self) -> std::path::PathBuf {
        self.dir.with_extension("in") // i18n: not shown (a folder's name)
    }

    /// A folder for one of them.
    pub fn place(&self) -> Place {
        static ONE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Place(self.fetched().join(ONE.fetch_add(1, std::sync::atomic::Ordering::Relaxed).to_string()))
    }

    /// Tests: nothing another computer lent is here any more.
    #[cfg(test)]
    pub fn none_fetched(&self) -> bool {
        std::fs::read_dir(self.fetched()).map_or(true, |mut left| left.next().is_none())
    }

    fn file(&self, hash: &[u8; 32]) -> std::path::PathBuf {
        self.dir.join(hex(hash))
    }

    /// `bytes` can be fetched, until [`Lent::done_with`].
    pub fn lend(&self, bytes: &[u8]) -> Option<[u8; 32]> {
        let hash = orbiters_link::hash_of(bytes);
        let mut files = self.files.locked();
        if !files.contains_key(&hash) {
            std::fs::create_dir_all(&self.dir).ok()?;
            orbiters_core::write_atomic_private(&self.file(&hash), bytes).ok()?;
        }
        *files.entry(hash).or_default() += 1;
        Some(hash)
    }

    pub fn done_with(&self, hash: &[u8; 32]) {
        let mut files = self.files.locked();
        let Some(uses) = files.get_mut(hash) else { return };
        *uses -= 1;
        if *uses == 0 {
            files.remove(hash);
            let _ = std::fs::remove_file(self.file(hash));
        }
    }
}

/// A folder for one picture another computer lends, gone with everything in it once it is read.
pub struct Place(pub std::path::PathBuf);
impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl BlobSource for Lent {
    fn path_of(&self, hash: &[u8; 32]) -> Option<std::path::PathBuf> {
        self.files.locked().contains_key(hash).then(|| self.file(hash))
    }
}

/// A blob's hash in letters, and back.
pub fn hex(hash: &[u8; 32]) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut hash = [0; 32];
    for (byte, two) in hash.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()?;
    }
    Some(hash)
}

/// The files this device serves, by hash: the picture index's (stream P, `pictures`), one a test sets, and what it lends; and
/// whether copies hold back (`Controller::copies_wait`), when it sends them gently.
pub struct Served(RwLock<Option<Arc<dyn BlobSource>>>, orbiters_pictures::holder::Slot, Arc<Lent>, RwLock<Option<crate::device_pictures::Current>>);

impl BlobSource for Served {
    fn path_of(&self, hash: &[u8; 32]) -> Option<std::path::PathBuf> {
        let set = self.0.read_locked().clone();
        set.and_then(|s| s.path_of(hash)).or_else(|| self.2.path_of(hash)).or_else(|| self.1.path_of(hash))
    }

    fn still(&self, hash: &[u8; 32]) -> bool {
        self.0.read_locked().is_some() || self.2.path_of(hash).is_some() || self.1.still(hash)
    }

    fn gently(&self) -> bool {
        let playing = self.3.read_locked().clone();
        playing.is_some_and(|p| p())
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
    pub history: orbiters_records::Exchange,
    pub projects: orbiters_project_sync::Exchange,
    pub reconstruction: orbiters_device_reconstruct::Exchange,
    /// The avatar worn, from the computer that has its project.
    pub avatars: orbiters_avatar_link::Exchange,
    /// The friends in common of the VRChat account in use.
    pub friends: orbiters_records::friends::Exchange,
    /// The computers whose avatars are kept.
    avatars_of: Option<Vec<orbiters_link::DeviceId>>,
    /// The computers whose projects' pictures are kept.
    covers_of: Option<Vec<orbiters_link::DeviceId>>,
    /// The other devices' picture and video indexes.
    pictures: Option<crate::device_pictures::Pictures>,
    wake: Wake,
    data: std::path::PathBuf,
    /// The "keep a copy of everything" setting as last told to the pictures.
    mirror_sent: Option<bool>,
    /// Its endpoint has no relay at all: every connection is a direct path, for as long as it lives (sync 1130 S, S15).
    relays_off: bool,
    #[cfg(target_os = "macos")]
    local_denied: Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for AccountLink {
    /// The pictures first (their threads use the link): stopped and joined before the endpoint closes.
    fn drop(&mut self) {
        self.friends.stop();
        self.avatars.stop();
        self.reconstruction.stop();
        self.projects.stop();
        self.history.stop();
        self.pictures = None;
    }
}

/// Tests: what each device's pictures scan finds (by device id), so that two devices in one process have their own.
/// Tests: the free space each device's disks report (by device id): a test makes one "full".
#[cfg(test)]
pub(crate) static TEST_FREE: std::sync::LazyLock<Mutex<HashMap<String, crate::device_pictures::Free>>> = std::sync::LazyLock::new(Mutex::default);

/// Tests: the packed avatars of each device (by device id).
#[cfg(test)]
pub(crate) static TEST_SHELVES: std::sync::LazyLock<Mutex<HashMap<String, Arc<dyn orbiters_avatar_link::Shelf>>>> = std::sync::LazyLock::new(Mutex::default);

#[cfg(test)]
pub(crate) static TEST_SCANS: std::sync::LazyLock<Mutex<HashMap<String, crate::device_pictures::Scan>>> = std::sync::LazyLock::new(Mutex::default);

/// How long a look at the link's worker waits: a busy one answers late, a dead one never.
const WORKER_ANSWERS: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
/// A worker that is gone without a panic heard is found at the next look.
const WORKER_LOOK: Duration = Duration::from_secs(60);

/// Looks whether the link's one worker still runs, whenever a thread of its name panicked and once a minute: without it the
/// link is silent for good, and so was everything that waited on it (batch 1239: the actor among them, until a restart).
fn watch_worker(link: &Arc<Background>, wake: Wake) {
    let (weak, bell) = (Arc::downgrade(link), orbiters_core::panic_log::bell(orbiters_link::RUNTIME_THREAD));
    orbiters_core::threads::start("device-link-watch", move || {
        let mut looked = (Instant::now(), std::time::SystemTime::now());
        loop {
            bell.heard(WORKER_LOOK);
            // Asleep in between: a Mac's steady clock stands still, the wall clock goes on.
            let (steady, wall) = (looked.0.elapsed(), looked.1.elapsed().unwrap_or_default());
            looked = (Instant::now(), std::time::SystemTime::now());
            if wall > steady.min(WORKER_LOOK) + Duration::from_secs(20) {
                orbiters_core::recent::note("the computer woke from sleep, at most a minute"); // i18n: not shown (the log)
            }
            let Some(link) = weak.upgrade() else { return };
            if !link.alive(WORKER_ANSWERS) {
                drop(link);
                wake(ToActor::Died);
                return;
            }
        }
    });
}

/// What a test's computer has of projects, by its device.
#[cfg(test)]
pub(crate) static TEST_PROJECTS: std::sync::LazyLock<Mutex<HashMap<String, Arc<dyn Fn() -> Vec<orbiters_project_sync::Local> + Send + Sync>>>> = std::sync::LazyLock::new(Mutex::default);

/// Where the pictures of the other computers' projects are kept. (Several computers share a test's process: each its own.)
pub(crate) fn covers(id: orbiters_sync::DeviceId) -> std::path::PathBuf {
    if cfg!(test) {
        return orbiters_core::paths::local_data_root().join("link").join(id.to_string()).join("covers");
    }
    orbiters_project_sync::pictures::folder()
}

impl AccountLink {
    /// Its worker is gone: it answers nothing more and is to be made again.
    pub fn died(&self) -> bool {
        self.running.died()
    }

    /// Tests: its worker held for good, as after its panic (tokio ends a debug build at a real one).
    #[cfg(test)]
    pub fn lose_worker(&self) {
        self.running.spawn(async {
            loop {
                std::thread::park();
            }
        });
        orbiters_core::panic_log::ring_for_tests(orbiters_link::RUNTIME_THREAD);
    }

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
        let served = Arc::new(Served(RwLock::default(), Default::default(), Lent::new(data.join("link").join(id.to_string()).join("lent")), RwLock::default()));
        // Stream P's kinds are answered from the pictures' holder once they run ("not ready" until then), beside the others'.
        let show_history = wake.clone();
        let history = orbiters_records::Exchange::with_wake(Arc::new(move || show_history(ToActor::Show)));
        let projects = orbiters_project_sync::Exchange::default();
        let reconstruction = orbiters_device_reconstruct::Exchange::default();
        let avatars = orbiters_avatar_link::Exchange::default();
        let friends = orbiters_records::friends::Exchange::default();
        let handlers = friends.handlers(avatars.handlers(reconstruction.handlers(projects.handlers(history.handlers(served.1.handlers(handlers))))));
        let running = match Background::start(config, roster.clone(), mailbox, served.clone(), Arc::new(SystemCost), handlers) {
            Ok(running) => running,
            Err(orbiters_link::LinkError::Start(_)) => {
                orbiters_core::log_warn!("the device link could not bind its endpoint"); // i18n: not shown (the log)
                return None;
            }
            Err(_) => {
                orbiters_core::log_warn!("the device link could not start"); // i18n: not shown (the log)
                return None;
            }
        };
        let running = Arc::new(running);
        // Every change of how the devices are reached: the view again (no turn, no request to Orbiters).
        let mut status = running.status();
        let shown = wake.clone();
        running.spawn(async move {
            while status.changed().await.is_ok() {
                shown(ToActor::Show);
            }
        });
        orbiters_core::log_info!("the device link runs"); // i18n: not shown (the log)
        orbiters_core::recent::note("the device link started"); // i18n: not shown (the log)
        // Beside a fault of the link in the log: the network it was on may have gone just before.
        running.on_addresses(|| orbiters_core::recent::note("this computer's network addresses changed")); // i18n: not shown (the log)
        watch_worker(&running, wake.clone());
        #[cfg(target_os = "macos")]
        let local_denied = Arc::new(std::sync::atomic::AtomicBool::new(false));
        #[cfg(target_os = "macos")]
        if bind == Bind::Network {
            local_network::watch(&running, records.clone(), local_denied.clone(), wake.clone());
        }
        let mut link = AccountLink {
            #[cfg(target_os = "macos")]
            local_denied,
            running, history, projects, reconstruction, avatars, friends, avatars_of: None, covers_of: None, served, id, roster, records, epoch: None, dials_done: HashMap::new(), pictures: None, wake, data, mirror_sent: None, relays_off };
        link.turn(engine, 0);
        Some(link)
    }

    pub fn reconstruction_turn(&self, engine: &Engine, verified: Option<Instant>, current: crate::device_pictures::Current, ctl: crate::controller::Shared, generation: u64) {
        if !ctl.view().settings.devices.sync {
            self.reconstruction.stop();
            return;
        }
        let (peers, data) = (self.roster.approved(), self.data.join("link").join(self.id.to_string()).join("3d"));
        // With a single computer there is nobody to make one for: no thread, but for what a restart cut off, which goes home.
        if peers.is_empty() && !self.reconstruction.running() && !orbiters_device_reconstruct::Exchange::unfinished(&data) {
            return;
        }
        self.reconstruction.turn(&self.running, peers, verified.map(|at| at + SERVE_GRACE), || {
            // Straight into the view: the actor may be waiting for Orbiters. `stop` empties the exchange, and with it what this holds.
            let (shown, link, active) = (ctl.clone(), self.reconstruction.clone(), current.clone());
            let wake = move || {
                if active() {
                    shown.devices_reconstruction_shown(generation, &link)
                }
            };
            let copy = self.pictures.as_ref().map(crate::device_pictures::Pictures::capture_lookup).unwrap_or_else(|| Arc::new(|_, _| None));
            crate::controller::device_reconstruct::host(ctl, data,
                orbiters_pictures::at_rest_key(&engine.key().to_bytes()), current, copy, Arc::new(wake))
        });
    }

    pub fn projects_turn(&mut self, engine: &Engine, on: bool, verified: Option<Instant>, current: crate::device_pictures::Current, playing: crate::device_pictures::Current, came: Arc<dyn Fn() + Send + Sync>) {
        let peers = self.roster.approved();
        if on && verified.is_some() && self.covers_of.as_ref() != Some(&peers) {
            orbiters_project_sync::pictures::keep_only_from(&covers(self.id), &peers.iter().map(|d| orbiters_avatar_link::peer(*d)).collect::<Vec<_>>());
            self.covers_of = Some(peers.clone());
        }
        if !on {
            self.projects.stop();
            return;
        }
        let wake = self.wake.clone();
        let link = Arc::downgrade(&self.running);
        self.projects.turn(&self.running, peers, verified.map(|at| at + SERVE_GRACE), || {
            #[cfg_attr(not(test), allow(unused_mut))]
            let mut host = crate::device_projects::host(
                self.data.join("link").join(self.id.to_string()).join("projects"),
                orbiters_pictures::at_rest_key(&engine.key().to_bytes()), covers(self.id), current, playing, Arc::new(move || link.upgrade().is_some_and(|l| l.sends_besides(orbiters_link::wire::PROJECT_PICTURE))), Arc::new(move || wake(ToActor::Show)), came,
            );
            #[cfg(test)]
            if let Some(list) = TEST_PROJECTS.locked().get(&self.id.to_string()) {
                host.list = list.clone();
            }
            host
        });
    }

    /// The avatar worn, both ways: another computer's Home asks for one of this computer's projects, this one's for one of theirs. `shown`: what
    /// there is to say of the one asked for changed.
    /// `worn`: the avatar worn now, `wearer`: by which account.
    pub fn avatars_turn(&mut self, on: bool, verified: Option<Instant>, current: crate::device_pictures::Current, playing: crate::device_pictures::Current, worn: Arc<dyn Fn() -> Option<String> + Send + Sync>, wearer: Arc<dyn Fn() -> Option<String> + Send + Sync>, shown: Arc<dyn Fn() + Send + Sync>) {
        let peers = self.roster.approved();
        if on && verified.is_some() && self.avatars_of.as_ref() != Some(&peers) {
            // What a computer gave that is no longer the person's goes.
            orbiters_projects::character::packed::Folders::default().keep_only_from(&peers.iter().map(|d| orbiters_avatar_link::peer(*d)).collect::<Vec<_>>());
            self.avatars_of = Some(peers.clone());
        }
        // (With a single computer there is nobody to ask, and nobody asks.)
        if !on || (peers.is_empty() && !self.avatars.running()) {
            self.avatars.stop();
            return;
        }
        #[cfg(test)]
        if !TEST_SHELVES.locked().contains_key(&self.id.to_string()) {
            return;
        }
        self.avatars.turn(&self.running, peers, verified.map(|at| at + SERVE_GRACE), || {
            let link = Arc::downgrade(&self.running);
            #[cfg(not(test))]
            let (shelf, coming) = {
                let playing = playing.clone();
                (Arc::new(crate::avatar_pack::Packs::new(move || playing(), wearer)), orbiters_projects::character::packed::Folders::default().coming())
            };
            #[cfg(test)]
            drop(wearer);
            #[cfg(test)]
            let (shelf, coming) = (TEST_SHELVES.locked().get(&self.id.to_string()).cloned().expect("a shelf of its own"), self.data.join("link").join(self.id.to_string()).join("avatar"));
            orbiters_avatar_link::Host {
                coming,
                current,
                playing,
                busy: Arc::new(move || link.upgrade().is_some_and(|l| l.sends_besides(orbiters_link::wire::AVATAR))),
                shelf,
                worn,
                wake: shown,
                free: Arc::new(orbiters_core::disk::free_space),
            }
        });
    }

    pub fn history_state(&self, device: &DeviceId) -> Option<orbiters_records::HistoryState> {
        Some(self.history.state(&link_id(device)?.to_string()))
    }

    pub fn history_turn(&self, user: String, at: Instant, current: crate::device_pictures::Current, playing: crate::device_pictures::Current) {
        // The controller tests run several model computers under one process.
        // Each has its own cursor, backup and watermark even for the same user.
        #[cfg(test)]
        let path = orbiters_core::history_store::file_in(&self.data.join("link").join(self.id.to_string()), &user);
        #[cfg(not(test))]
        let path = orbiters_core::history_store::file(&user);
        self.history.turn_with_game(&self.running, user, path, at + SERVE_GRACE, current, playing);
    }

    pub fn friends_turn(&self, at: Instant, host: Arc<dyn orbiters_records::friends::Host>) {
        self.friends.turn(&self.running, host, at + SERVE_GRACE);
    }

    #[cfg(test)]
    pub fn sends_gently(&self) -> bool {
        self.served.gently()
    }

    /// What this device serves to the others (the picture index, stream P).
    pub fn serve(&self, source: Arc<dyn BlobSource>) {
        *self.served.0.write_locked() = Some(source);
    }

    /// The other devices' pictures (stream P), after each turn: running while `on` (the setting), fed with the members, their
    /// names and the pointers each published about itself (a pointer about another device is not believed).
    pub fn pictures_turn(&mut self, engine: &Engine, on: bool, keep_copies: bool, current: crate::device_pictures::Current, playing: crate::device_pictures::Current) {
        if !on {
            self.pictures = None;
            self.mirror_sent = None;
            return;
        }
        *self.served.3.write_locked() = Some(playing.clone());
        let me = engine.id();
        let self_said = |kind: &str| -> HashMap<String, serde_json::Value> {
            let prefix = format!("{kind}/");
            engine
                .st
                .slots
                .iter()
                .filter(|(k, _)| k.starts_with(&prefix))
                .filter_map(|(_, s)| {
                    let r = s.record.as_ref().filter(|r| !r.deleted)?;
                    (s.writer.map(|w| w.to_string()).as_deref() == Some(r.source.as_str())).then(|| (r.source.clone(), r.body.clone()))
                })
                .collect()
        };
        let names = self_said("device");
        let pointers = self_said(orbiters_pictures::wire::POINTER_KIND);
        let peers: Vec<(orbiters_pictures::remote::DeviceKey, String, Option<orbiters_pictures::Pointer>)> = engine
            .roster()
            .into_iter()
            .filter(|d| *d != me)
            .map(|d| {
                let id = d.to_string();
                let name = names.get(&id).and_then(|b| b["name"].as_str()).filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| id[..6].to_string());
                let pointer = pointers.get(&id).and_then(|b| Some(orbiters_pictures::Pointer { g: b["g"].as_u64()?, n: b["n"].as_u64()? }));
                (*d.as_bytes(), name, pointer)
            })
            .collect();
        if self.pictures.is_none() {
            self.mirror_sent = None;
            let keys: Vec<_> = peers.iter().map(|p| p.0).collect();
            let wake = self.wake.clone();
            let pointer: Arc<dyn Fn(orbiters_pictures::Pointer) + Send + Sync> = Arc::new(move |p| wake(ToActor::PicturesPointer(p)));
            let wake = self.wake.clone();
            let show: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake(ToActor::Show));
            #[cfg(test)]
            let scan = TEST_SCANS.locked().get(&me.to_string()).cloned().unwrap_or_else(|| Arc::new(Vec::new));
            #[cfg(not(test))]
            let scan = crate::device_pictures::app_scan();
            let started = crate::device_pictures::Pictures::start(crate::device_pictures::Setup {
                link: self.running.clone(),
                slot: self.served.1.clone(),
                device: me.to_string(),
                data: self.data.clone(),
                documents: orbiters_core::paths::documents_root(),
                scan,
                playing,
                thumbnailer: Arc::new(crate::device_pictures::AppThumbs),
                key: orbiters_pictures::at_rest_key(&engine.key().to_bytes()),
                pointer,
                show,
                current,
                member: {
                    let roster = self.roster.clone();
                    Arc::new(move |k: &orbiters_pictures::remote::DeviceKey| roster.ids.read_locked().iter().any(|d| d.as_bytes() == k))
                },
                roster: keys,
                #[cfg(test)]
                free: TEST_FREE.locked().get(&me.to_string()).cloned().unwrap_or_else(|| Arc::new(orbiters_core::disk::free_space)),
                #[cfg(not(test))]
                free: Arc::new(orbiters_core::disk::free_space),
            });
            match started {
                Ok(p) => self.pictures = Some(p),
                Err(e) => {
                    orbiters_core::log_warn!("pictures: the store could not be opened ({e})", e = e); // i18n: not shown (the log)
                    return;
                }
            }
        }
        if let Some(p) = &self.pictures {
            p.send(crate::device_pictures::Cmd::Peers(peers));
            if self.mirror_sent != Some(keep_copies) {
                self.mirror_sent = Some(keep_copies);
                p.send(crate::device_pictures::Cmd::Mirror(keep_copies));
            }
        }
    }

    /// The actor has just verified who the member's devices are (a sync of the log): the pictures may be served for
    /// [`SERVE_GRACE`] from now. Without another verification within it, nothing is served (fail closed, review B10).
    pub fn roster_verified(&self, obtained: Instant) {
        self.served.1.authorize_from(obtained, SERVE_GRACE);
    }

    /// What the window shows of the other devices' pictures.
    pub fn pictures_view(&self) -> Option<crate::devices::PicturesView> {
        self.pictures.as_ref().map(|p| p.view())
    }

    /// A press of the gallery about the other devices' pictures.
    pub fn pictures_act(&self, action: crate::devices::PictureAction) {
        use crate::device_pictures::Cmd;
        use crate::devices::PictureAction as A;
        let Some(p) = &self.pictures else { return };
        let id = |h: &str| orbiters_pictures::from_hex(h);
        let cmd = match action {
            A::Seen(ids) => Some(Cmd::Seen(ids.iter().take(256).filter_map(|h| id(h)).collect())),
            A::Open(h) => id(&h).map(Cmd::Open),
            A::Keep(h) => id(&h).map(Cmd::Keep),
            A::Cancel(h) => id(&h).map(Cmd::Cancel),
            A::Mirror(on) => Some(Cmd::Mirror(on)),
            A::Pause(on) => Some(Cmd::Pause(on)),
        };
        if let Some(cmd) = cmd {
            p.send(cmd);
        }
    }

    /// Takes out of the link's roster, at once, every device no longer in the verified one (`Engine::on_roster`): its connections
    /// close and nothing that came from it is published any more, while the actor's turn still has requests to make. It never
    /// adds one: that is [`Self::turn`]'s.
    pub fn narrower(&self) -> impl Fn(&BTreeSet<DeviceId>) + Send + 'static {
        let (roster, running) = (self.roster.clone(), self.background());
        move |now| {
            let narrowed = {
                let mut ids = roster.ids.write_locked();
                let before = ids.len();
                ids.retain(|d| now.iter().any(|n| n.as_bytes() == d.as_bytes()));
                ids.len() != before
            };
            if let Some(running) = running.upgrade().filter(|_| narrowed) {
                running.peers_changed();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn pictures(&self) -> Option<&crate::device_pictures::Pictures> {
        self.pictures.as_ref()
    }

    /// The device this link is (a new key means a new link).
    pub fn id(&self) -> DeviceId {
        self.id
    }

    /// The running link, for a thread that calls the other devices (it ends when the actor drops this link).
    pub fn lent(&self) -> Arc<Lent> {
        self.served.2.clone()
    }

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

        if *self.roster.ids.read_locked() != ids || self.epoch != epoch {
            *self.roster.ids.write_locked() = ids;
            let key = epoch.and_then(|e| engine.ring().get(e)).map(|k| orbiters_link::lan_key_from(k.bytes()));
            *self.roster.lan_key.write_locked() = key;
            self.epoch = epoch;
            // A device removed loses every connection now; the LAN tags follow the key.
            self.running.peers_changed();
        }
        let records: Vec<_> = orbiters_sync::link::read_all(engine).into_iter().filter_map(|(d, p, at)| Some((link_id(&d)?, p, at))).collect();
        let old = std::mem::replace(&mut *self.records.locked(), records.clone());
        if old != records {
            self.running.signalling_changed();
        }
        self.calls_back(engine, now);
        self.running.maintain_peers(&old, &records);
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
                    orbiters_core::log_warn!("devices: the link's address could not be queued ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
                }
            }
            ToActor::AskDial(to, code) => {
                let me = engine.id();
                // Who asks whom is inside the encrypted item (its id is a keyed hash); the operation id is random (B6).
                let source = format!("{me}>{}", DeviceId::from_bytes(to));
                if let Err(f) = engine.write(&Engine::op_id(), "dial", &source, json!({ "alpn": code, "n": Engine::op_id() }), false, DIAL_TTL_MS, now) {
                    orbiters_core::log_warn!("devices: a call back could not be asked ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
                }
            }
            // The actor's own (it makes the link again).
            ToActor::Show | ToActor::Died => {}
            ToActor::PicturesPointer(p) => {
                let me = engine.id().to_string();
                let body = json!({ "g": p.g, "n": p.n });
                if engine.effective(orbiters_pictures::wire::POINTER_KIND, &me).is_some_and(|r| !r.deleted && r.body == body) {
                    return;
                }
                if let Err(f) = engine.write(&Engine::op_id(), orbiters_pictures::wire::POINTER_KIND, &me, body, false, crate::device_pictures::POINTER_TTL_MS, now) {
                    orbiters_core::log_warn!("devices: the pictures' pointer could not be queued ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
                }
            }
        }
    }

    fn status(&self) -> LinkStatus {
        self.running.status().borrow().clone()
    }

    /// Platform restrictions on this computer.
    pub fn this_line(&self) -> Option<LinkLine> {
        #[cfg(target_os = "macos")]
        if self.local_denied.load(std::sync::atomic::Ordering::Relaxed) {
            return Some(LinkLine::LocalDenied);
        }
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

/// What stopped a step, for the log: a [`Fail`] and the server's code (2026-12-23: the lines said "server::Fail" alone, which
/// told nothing). A code is a word of the contract's; anything else is not repeated.
pub(crate) struct Cause(String);

impl Cause {
    pub(crate) fn of(f: &Fail) -> Self {
        Self(match f {
            Fail::Refused(code) if !code.is_empty() && code.len() <= 40 && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') => {
                format!("refused: {}", code.replace('_', " ")) // i18n: not shown (the log)
            }
            Fail::Refused(_) => "refused".into(), // i18n: not shown (the log)
            other => other.to_string(),
        })
    }
}

impl std::fmt::Display for Cause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl orbiters_core::app_log::Plain for Cause {
    fn plain(&self) -> String {
        self.0.clone()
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
pub fn metered() -> bool {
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
pub fn metered() -> bool {
    false
}


#[cfg(test)]
mod tests {
    use super::*;

    /// Read-only: whatever the answer, the question is asked without a prompt or a change to the firewall.
    #[test]
    fn the_firewall_can_be_asked_about_a_port() {
        let answer = inbound(9);
        #[cfg(windows)]
        assert_ne!(answer, Inbound::Unknown, "Windows' firewall manager answers");
        let _ = answer;
    }
}
