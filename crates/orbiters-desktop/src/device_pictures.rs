//! Pictures and 3D pictures across the member's own devices (stream P, crate `orbiters-pictures`), run by the account's
//! direct link (`device_link.rs`) behind `experimental.device_pictures` (off, not in Settings) and the link's own switch.
//!
//! The owner's rule: no personal picture, thumbnail included, ever goes through Orbiters' servers. The index pages and the
//! bytes travel on the direct link only (kinds and blobs the link sends on a direct path only); what rides the mailbox is a
//! pointer of two numbers ("my index is at generation g, change n"), encrypted like every item.
//!
//! One thread ("pictures") per account link: it scans this computer's pictures (what Photos & captures lists) into the index
//! the link serves, reads the other devices' indexes when their pointer moved (only those reached directly now), fetches
//! thumbnails the window asks for, and writes what the window shows into a sealed file (`tiles.bin`, under a key of this run
//! given to the window with its revision). Everything kept lives in the account link's store (`orbiters_pictures::db`,
//! sealed under a key derived from the account's device key), none of it in memory.
//!
//! Review round (REVIEW-P.md): one operation per picture whoever asks (Open, Keep, keep everything), its intent merged;
//! opened pictures in the app's cache (`opened/`), kept ones in `Documents/Orbiters/From my devices/<device>`, where the app
//! never deletes; every placement fenced at its commit by the account still being current and a holder still a member
//! (B07); every wait cancellable, a transfer stopped within 100 ms by the account's end, a cancel, Pause or the switch off
//! (B09); what was left by a crash (staging folders, blobs and partials older than a day) cleaned at start (B05).

use crate::devices::{FetchFail, Fetching, MirrorState, PictureDevice, PicturesView, Reach};
use orbiters_core::locks::*;
use orbiters_link::{Background, FetchReason, PeerPath};
use orbiters_pictures::client::{self, Arrived, ClientError};
use orbiters_pictures::db::Db;
use orbiters_pictures::hashes::{Found, Hashes};
use orbiters_pictures::holder::{Holder, Slot, Thumbnailer};
use orbiters_pictures::place::{self, Copies, Place, Staging, Thumbs};
use orbiters_pictures::remote::{DeviceKey, RemoteStore};
use orbiters_pictures::{hex, mirror, Id, Kind, Pointer};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// This computer's pictures are looked at again this often (a rescan is a `stat` a file; new ones are hashed).
const SCAN_EVERY: Duration = Duration::from_secs(600);
/// Another device's index is read again this often even when its pointer did not move (a lost pointer costs at most this).
const READ_EVERY: Duration = Duration::from_secs(1800);
/// Thumbnails of the other devices kept here, at most.
pub const THUMBS_CAP: u64 = 256 << 20;
/// Pictures opened and not kept (the app's cache), at most: beyond it, the least recently seen go.
pub const COPIES_CAP: u64 = 4 << 30;
/// "Keep a copy of everything" takes at most this much of the network, bytes a second.
pub const MIRROR_BYTES_PER_SEC: u64 = 20 << 20;
/// Originals fetched at once (a third waits).
const FETCHERS: usize = 2;
/// The pointer's life in the mailbox (refreshed at every scan that changed something, and daily).
pub const POINTER_TTL_MS: u64 = 7 * 24 * 3600 * 1000;
/// What a crash left in the link's blob folder is removed after this long.
const LEFTOVER_AGE: Duration = Duration::from_secs(24 * 3600);
/// "Who was there" kept in memory for this many photos (each photo's own time: review S04).
const PEOPLE_KEPT: usize = 2000;

/// What the platform's scan gives: this computer's pictures and captures.
pub type Scan = Arc<dyn Fn() -> Vec<Found> + Send + Sync>;
/// Whether the account the pictures run for is still the current one (its actor's fence, identity and generation).
pub type Current = Arc<dyn Fn() -> bool + Send + Sync>;

/// Commands from the actor (it alone owns the engine) and from the window's presses.
pub enum Cmd {
    /// After each of the actor's turns: the other members with their names and the pointer each published (self-authored).
    Peers(Vec<(DeviceKey, String, Option<Pointer>)>),
    /// Tiles in view in the window: their thumbnails are fetched when missing, and they count as seen.
    Seen(Vec<Id>),
    /// Fetch the original (opened in the window).
    Open(Id),
    /// "Keep on this device": a copy here is kept (fetched first if it is not here).
    Keep(Id),
    Cancel(Id),
    /// "Keep a copy of everything from my other devices here" switched on or off.
    Mirror(bool),
    /// Pause or resume it.
    Pause(bool),
    Rescan,
}

pub use orbiters_pictures::tiles::TileOut;

/// Reads the window's list (on the window's side, off the UI thread) with the run's key the view gave.
pub fn read_tiles(file: &Path, key_hex: &str) -> Vec<TileOut> {
    let Some(key) = orbiters_pictures::from_hex(key_hex) else { return Vec::new() };
    orbiters_pictures::tiles::read(file, &key)
}

/// The thumbnail of a tile, once here (the window looks at this path).
pub fn thumb_path(thumbs_dir: &Path, id: &Id) -> PathBuf {
    thumbs_dir.join(hex(id))
}

/// Where an account link's pictures live.
#[derive(Clone)]
struct Dirs {
    base: PathBuf,
    blobs: PathBuf,
    documents: PathBuf,
}

impl Dirs {
    fn thumbs(&self) -> PathBuf {
        self.base.join("thumbs")
    }
    fn tiles(&self) -> PathBuf {
        self.base.join("tiles.bin")
    }
    fn opened(&self) -> PathBuf {
        self.base.join("opened")
    }
}

/// What a fetch is for: its intent, merged when asked again (Keep during an Open keeps).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Intent {
    Open,
    Keep,
    /// "Keep a copy of everything": kept, in the background (metered networks wait; Pause and off stop it).
    Mirror,
}

impl Intent {
    fn keeps(self) -> bool {
        self != Intent::Open
    }
}

struct Shared {
    stop: AtomicBool,
    cancels: Mutex<HashSet<Id>>,
    view: Mutex<PicturesView>,
    db: Arc<Db>,
    store: Mutex<RemoteStore>,
    copies: Copies,
    thumbs: Thumbs,
    holder: Arc<Holder>,
    names: Mutex<HashMap<DeviceKey, String>>,
    link: Arc<Background>,
    dirs: Dirs,
    tiles_key: [u8; 32],
    current: Current,
    free: Free,
    /// Tells the actor the view changed (a view-only turn).
    show: Arc<dyn Fn() + Send + Sync>,
    /// Another number each time the tiles file must be written again (copies changed).
    copies_rev: AtomicU64,
    paused: AtomicBool,
    mirror_on: AtomicBool,
    /// One operation a picture, whoever asked it, with its intent (review S02).
    in_flight: Mutex<HashMap<Id, Intent>>,
    last_shown: Mutex<Option<Instant>>,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst) || !(self.current)()
    }

    fn cancelled(&self, id: &Id) -> bool {
        self.stopped() || self.cancels.locked().contains(id)
    }

    /// The view changed: the actor shows it (progress at most every 400 ms; `now` for what must show at once).
    fn shown(&self, now: bool) {
        let mut last = self.last_shown.locked();
        if now || last.is_none_or(|t| t.elapsed() >= Duration::from_millis(400)) {
            *last = Some(Instant::now());
            drop(last);
            (self.show)();
        }
    }

    fn name_of(&self, key: &DeviceKey) -> String {
        self.names.locked().get(key).cloned().unwrap_or_else(|| hex(key)[..6].to_string())
    }

    /// Whether one of `holders` is a member now (the roster as the actor last gave it).
    fn member(&self, holders: &[DeviceKey]) -> bool {
        let names = self.names.locked();
        holders.iter().any(|h| names.contains_key(h))
    }

    /// Waits `d`, or less when `until()` says so (looked at every 100 ms): never a sleep the account's end must wait for.
    fn wait(&self, d: Duration, until: &dyn Fn() -> bool) {
        let end = Instant::now() + d;
        while Instant::now() < end && !self.stopped() && !until() {
            std::thread::sleep(Duration::from_millis(100).min(end.saturating_duration_since(Instant::now())));
        }
    }
}

/// The account link's pictures: its thread, and what the link serves.
pub struct Pictures {
    shared: Arc<Shared>,
    tx: mpsc::Sender<Cmd>,
    thread: Option<std::thread::JoinHandle<()>>,
    holder_thread: Option<std::thread::JoinHandle<()>>,
    slot: Slot,
}

/// Everything [`Pictures::start`] needs from its account link.
pub struct Setup {
    pub link: Arc<Background>,
    pub slot: Slot,
    /// This device's id (its folder under `<data>/link`).
    pub device: String,
    pub data: PathBuf,
    pub documents: PathBuf,
    pub scan: Scan,
    pub thumbnailer: Arc<dyn Thumbnailer>,
    /// The store's key (derived from the account's device key).
    pub key: [u8; 32],
    pub pointer: Arc<dyn Fn(Pointer) + Send + Sync>,
    pub show: Arc<dyn Fn() + Send + Sync>,
    pub current: Current,
    pub roster: Vec<DeviceKey>,
    /// The free space of a folder's disk (`orbiters_core::disk::free_space`; tests make a disk "full").
    pub free: Free,
}

pub type Free = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

impl Pictures {
    pub fn start(setup: Setup) -> std::io::Result<Pictures> {
        let base = setup.data.join("link").join(&setup.device).join("pictures");
        let dirs = Dirs { base: base.clone(), blobs: setup.data.join("link").join(&setup.device).join("blobs"), documents: setup.documents };
        let _ = std::fs::create_dir_all(dirs.thumbs());
        let _ = std::fs::create_dir_all(dirs.opened());
        let db = Arc::new(Db::open(&orbiters_pictures::index::store_file(&base), &setup.key)?);
        // What a crash left: staging folders the store recorded, and old blobs and partials in the link's folder (B05).
        Staging::clean_abandoned(&db);
        clean_leftovers(&dirs.blobs);
        let _ = std::fs::remove_file(dirs.tiles());
        let (holder, holder_thread) = Holder::start(db.clone(), &base.join("holder"), setup.thumbnailer);
        setup.slot.set(Some(holder.clone()));
        let tiles_key = orbiters_pictures::tiles::new_key();
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            cancels: Mutex::default(),
            view: Mutex::new(PicturesView {
                tiles_file: dirs.tiles().to_string_lossy().into(),
                tiles_key: hex(&tiles_key),
                thumbs_dir: dirs.thumbs().to_string_lossy().into(),
                revision: 0,
                ..Default::default()
            }),
            store: Mutex::new(RemoteStore::open(db.clone(), &setup.roster)),
            copies: Copies::new(db.clone()),
            thumbs: Thumbs::new(db.clone(), &dirs.thumbs(), THUMBS_CAP),
            db,
            holder,
            names: Mutex::new(setup.roster.iter().map(|k| (*k, hex(k)[..6].to_string())).collect()),
            link: setup.link,
            dirs,
            tiles_key,
            current: setup.current,
            free: setup.free,
            show: setup.show,
            copies_rev: AtomicU64::new(1),
            paused: AtomicBool::new(false),
            mirror_on: AtomicBool::new(false),
            in_flight: Mutex::default(),
            last_shown: Mutex::new(None),
        });
        let (tx, rx) = mpsc::channel();
        let s = shared.clone();
        let (scan, pointer) = (setup.scan, setup.pointer);
        let thread = std::thread::Builder::new().name("pictures".into()).spawn(move || work(s, rx, scan, pointer)).ok();
        Ok(Pictures { shared, tx, thread, holder_thread: Some(holder_thread), slot: setup.slot })
    }

    pub fn send(&self, cmd: Cmd) {
        if let Cmd::Cancel(id) = &cmd {
            // Seen by a transfer under way at once (its thread does not read commands).
            self.shared.cancels.locked().insert(*id);
        }
        if let Cmd::Pause(p) = &cmd {
            self.shared.paused.store(*p, Ordering::SeqCst);
        }
        if let Cmd::Mirror(false) = &cmd {
            self.shared.mirror_on.store(false, Ordering::SeqCst);
        }
        let _ = self.tx.send(cmd);
    }

    pub fn view(&self) -> PicturesView {
        self.shared.view.locked().clone()
    }
}

impl Drop for Pictures {
    /// Serving stops first, then everything is stopped and waited for (every wait looks at the stop every 100 ms), before the
    /// link it uses can go: nothing is placed or written after the account's actor ended. Its list file goes with it.
    fn drop(&mut self) {
        self.slot.revoke();
        self.slot.set(None);
        self.shared.stop.store(true, Ordering::SeqCst);
        let _ = self.tx.send(Cmd::Rescan);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.shared.holder.stop();
        if let Some(t) = self.holder_thread.take() {
            let _ = t.join();
        }
        let _ = std::fs::remove_file(self.shared.dirs.tiles());
    }
}

/// The folder in Documents/Orbiters where kept copies from the other devices go, one folder a device.
pub const FROM_MY_DEVICES: &str = "From my devices"; // i18n: not shown here (a folder's name; the gallery says it translated)

/// Blobs and partial files of the link's folder older than a day: what a crash or an abandoned transfer left (the app's own
/// folder, named by hashes; nothing else is there).
fn clean_leftovers(blobs: &Path) {
    for dir in [blobs.to_path_buf(), blobs.join("partial")] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let old = e.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > LEFTOVER_AGE);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

struct Worker {
    s: Arc<Shared>,
    hashes: Hashes,
    /// "Who was there" by (instance, the photo's own time): bounded, emptied when full (review S04).
    people: HashMap<(String, u64), Vec<String>>,
    scan: Scan,
    pointer: Arc<dyn Fn(Pointer) + Send + Sync>,
    sent: Option<(Pointer, Instant)>,
    read_at: HashMap<DeviceKey, Instant>,
    want: HashSet<DeviceKey>,
    retry_at: HashMap<DeviceKey, Instant>,
    peers: Vec<(DeviceKey, String, Option<Pointer>)>,
    seen: Vec<Id>,
    fetchers: Vec<std::thread::JoinHandle<()>>,
    queued: Vec<Id>,
    mirror: Option<std::thread::JoinHandle<()>>,
    written: (u64, u64),
    rescan: bool,
}

fn work(s: Arc<Shared>, rx: mpsc::Receiver<Cmd>, scan: Scan, pointer: Arc<dyn Fn(Pointer) + Send + Sync>) {
    let hashes = Hashes::new(s.db.clone());
    let mut w = Worker { s, hashes, people: HashMap::new(), scan, pointer, sent: None, read_at: HashMap::new(), want: HashSet::new(), retry_at: HashMap::new(), peers: Vec::new(), seen: Vec::new(), fetchers: Vec::new(), queued: Vec::new(), mirror: None, written: (0, 0), rescan: false };
    let mut next_scan = Instant::now();
    loop {
        if w.s.stopped() {
            break;
        }
        let busy = !w.want.is_empty() || !w.seen.is_empty() || !w.queued.is_empty();
        let wait = if busy { Duration::from_millis(50) } else { next_scan.saturating_duration_since(Instant::now()).min(Duration::from_secs(30)) };
        match rx.recv_timeout(wait) {
            Ok(cmd) => w.command(cmd),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        while let Ok(cmd) = rx.try_recv() {
            w.command(cmd);
        }
        if w.s.stopped() {
            break;
        }
        if Instant::now() >= next_scan || std::mem::take(&mut w.rescan) {
            w.scan_here();
            next_scan = Instant::now() + SCAN_EVERY;
        }
        w.read_others();
        w.thumbnails();
        w.fetch_queued();
        w.write_tiles();
    }
    // Stopped: every transfer sees it within 100 ms; all are waited for before the link can go.
    for t in w.fetchers.drain(..) {
        let _ = t.join();
    }
    if let Some(t) = w.mirror.take() {
        let _ = t.join();
    }
}

impl Worker {
    fn command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Peers(peers) => {
                let keys: Vec<DeviceKey> = peers.iter().map(|p| p.0).collect();
                *self.s.names.locked() = peers.iter().map(|p| (p.0, p.1.clone())).collect();
                {
                    let mut store = self.s.store.locked();
                    store.forget_others(&keys);
                    for (key, _, pointer) in &peers {
                        let behind = pointer.is_none_or(|p| store.behind(key, p.g, p.n));
                        let stale = self.read_at.get(key).is_none_or(|t| t.elapsed() >= READ_EVERY);
                        if behind && (stale || pointer.is_some()) {
                            self.want.insert(*key);
                        }
                    }
                }
                self.want.retain(|k| keys.contains(k));
                self.peers = peers;
                self.update_devices();
            }
            Cmd::Seen(ids) => {
                for id in ids.into_iter().take(256) {
                    if !self.seen.contains(&id) {
                        self.seen.push(id);
                    }
                }
                self.seen.truncate(256);
            }
            Cmd::Open(id) => self.queue(id, Intent::Open),
            Cmd::Keep(id) => self.queue(id, Intent::Keep),
            Cmd::Cancel(id) => {
                self.queued.retain(|q| *q != id);
                self.s.view.locked().fetching.retain(|f| f.id != hex(&id));
                self.s.shown(true);
            }
            Cmd::Mirror(on) => {
                self.s.mirror_on.store(on, Ordering::SeqCst);
                if on && self.mirror.as_ref().is_none_or(|t| t.is_finished()) {
                    let s = self.s.clone();
                    self.mirror = std::thread::Builder::new().name("pictures-copy".into()).spawn(move || run_mirror(s)).ok();
                }
                self.s.view.locked().mirror.on = on;
                self.s.shown(true);
            }
            Cmd::Pause(p) => {
                self.s.view.locked().mirror.paused = p;
                self.s.shown(true);
            }
            Cmd::Rescan => self.rescan = true,
        }
    }

    /// How each device is reached now, for the tiles' captions.
    fn update_devices(&mut self) {
        let status = self.s.link.status().borrow().clone();
        let devices: Vec<PictureDevice> = self
            .peers
            .iter()
            .map(|(key, name, _)| {
                let reach = match client::device_id(key).and_then(|id| status.peers.get(&id).copied()) {
                    Some(PeerPath::Direct { .. }) => Reach::Direct,
                    Some(PeerPath::Relayed { .. }) => Reach::NotDirect,
                    _ => Reach::Offline,
                };
                PictureDevice { key: hex(key), name: name.clone(), reach }
            })
            .collect();
        let mut view = self.s.view.locked();
        if view.devices != devices {
            view.devices = devices;
            drop(view);
            self.s.shown(true);
        }
    }

    /// This computer's pictures into the index (ids from the cache; only new or changed files hashed), and the pointer
    /// when the index moved (or daily).
    fn scan_here(&mut self) {
        let mut found = (self.scan)();
        // "Who was there", as this computer recorded it (VRCX's joins) at each photo's own time, at most 300 asked a scan.
        let mut asked = 0;
        if self.people.len() > PEOPLE_KEPT {
            self.people.clear();
        }
        for f in &mut found {
            if !f.people.is_empty() || self.s.stopped() {
                continue;
            }
            let Some(instance) = f.instance.clone() else { continue };
            let location = format!("{}:{instance}", f.world_id);
            let key = (location.clone(), f.taken);
            if !self.people.contains_key(&key) {
                if asked >= 300 {
                    continue;
                }
                asked += 1;
                let people = if cfg!(test) { Vec::new() } else { orbiters_core::vrchat_accounts::instance_people(&location, f.taken) };
                self.people.insert(key.clone(), people);
            }
            f.people = self.people.get(&key).cloned().unwrap_or_default();
        }
        let scanned = self.hashes.scan(&found);
        drop(found);
        if self.s.stopped() {
            return;
        }
        match self.s.holder.update(scanned) {
            Ok(true) => {
                self.s.copies_rev.fetch_add(1, Ordering::SeqCst); // what is here changed: the tiles too
            }
            Ok(false) => {}
            Err(e) => orbiters_core::log_warn!("pictures: the index could not be kept ({e})", e = e), // i18n: not shown (the log)
        }
        let p = {
            let index = self.s.holder.index();
            Pointer { g: index.generation(), n: index.head() }
        };
        if self.sent.as_ref().is_none_or(|(sent, at)| *sent != p || at.elapsed() >= Duration::from_secs(24 * 3600)) {
            (self.pointer)(p);
            self.sent = Some((p, Instant::now()));
        }
    }

    /// The other devices' indexes that moved, read from those reached directly now (an offline one waits for its link).
    fn read_others(&mut self) {
        let status = self.s.link.status().borrow().clone();
        let wanted: Vec<DeviceKey> = self.want.iter().copied().collect();
        for key in wanted {
            if self.s.stopped() {
                return;
            }
            let Some(id) = client::device_id(&key) else { continue };
            if !matches!(status.peers.get(&id), Some(PeerPath::Direct { .. })) || self.retry_at.get(&key).is_some_and(|t| Instant::now() < *t) {
                continue;
            }
            let s = self.s.clone();
            let read = self.s.link.block_on(|l| async move { stoppable(&s, None, client::read_index(l, id, &s.store, 20)).await });
            match read {
                Some(Ok(true)) => {
                    self.want.remove(&key);
                    self.read_at.insert(key, Instant::now());
                    self.retry_at.remove(&key);
                }
                Some(Ok(false)) => {} // more pages: at the next round, after the commands waiting
                Some(Err(e)) => {
                    let again = if e == ClientError::NotYet { 5 } else { 60 };
                    self.retry_at.insert(key, Instant::now() + Duration::from_secs(again));
                }
                None => return,
            }
        }
    }

    /// Thumbnails of the tiles in view: those here are seen again, the missing ones fetched (at most 16 a round, so that a
    /// command is never kept waiting long).
    fn thumbnails(&mut self) {
        let mut done = 0;
        let mut later = Vec::new();
        let seen = std::mem::take(&mut self.seen);
        let mut got = false;
        for id in seen {
            if self.s.stopped() {
                return;
            }
            if self.s.thumbs.get(&id).is_some() {
                self.s.copies.touch(&id);
                continue;
            }
            if done >= 16 {
                later.push(id);
                continue;
            }
            let Some((entry, holders)) = self.s.store.locked().entry(&id) else { continue };
            done += 1;
            let s = self.s.clone();
            let fetched = self.s.link.block_on(|l| async move { stoppable(&s, None, client::thumbnail(l, &holders, &entry)).await });
            match fetched {
                Some(Ok((_, blob))) => {
                    // Named by the picture's id in the thumbnails' folder (the window finds it there); the cap applies.
                    let path = self.s.thumbs.path(&id);
                    let _ = std::fs::remove_file(&path);
                    if std::fs::rename(&blob, &path).is_ok() {
                        self.s.thumbs.add(id);
                        got = true;
                    }
                }
                Some(Err(ClientError::NotYet)) => later.push(id),
                Some(_) => {}
                None => return,
            }
        }
        self.seen.extend(later);
        if got {
            self.s.view.locked().thumbs_revision += 1;
            self.s.shown(false);
        }
    }

    fn queue(&mut self, id: Id, intent: Intent) {
        self.s.cancels.locked().remove(&id);
        // Already under way: its intent merged (a Keep during an Open keeps it once here).
        if let Some(i) = self.s.in_flight.locked().get_mut(&id) {
            if intent.keeps() {
                *i = Intent::Keep;
            }
            return;
        }
        if self.queued.contains(&id) {
            if intent.keeps() {
                self.s.in_flight.locked().insert(id, Intent::Keep);
            }
            return;
        }
        let total = self.s.store.locked().entry(&id).map_or(0, |e| e.0.bytes);
        let mut view = self.s.view.locked();
        view.fetching.retain(|f| f.id != hex(&id));
        view.fetching.push(Fetching { id: hex(&id), done: 0, total, failed: None, keep: intent.keeps() });
        drop(view);
        self.queued.push(id);
        if intent.keeps() {
            self.s.in_flight.locked().insert(id, Intent::Keep);
        }
        self.s.shown(true);
    }

    fn fetch_queued(&mut self) {
        self.fetchers.retain(|f| !f.is_finished());
        while self.fetchers.len() < FETCHERS && !self.queued.is_empty() {
            let id = self.queued.remove(0);
            let intent = self.s.in_flight.locked().remove(&id).unwrap_or(Intent::Open);
            let s = self.s.clone();
            if let Ok(t) = std::thread::Builder::new().name("pictures-fetch".into()).spawn(move || {
                let _ = fetch_one(&s, id, intent);
            }) {
                self.fetchers.push(t);
            }
        }
    }

    /// The window's list, written again (sealed under the run's key) when the others' indexes or the copies here changed.
    fn write_tiles(&mut self) {
        let now = (self.s.store.locked().revision, self.s.copies_rev.load(Ordering::SeqCst));
        if now == self.written || self.s.stopped() {
            return;
        }
        // The ids here first: the store is not asked from inside one of its own reads.
        let here = self.s.holder.index().ids();
        let mut tiles = Vec::new();
        self.s.store.locked().for_each_tile(&|id| here.contains(id), &mut |t| tiles.push(t));
        let mut out: Vec<TileOut> = tiles
            .into_iter()
            .map(|t| {
                let copy = self.s.copies.here(&t.entry.id);
                TileOut { here: copy.as_ref().map(|c| c.path.clone()), kept: copy.is_some_and(|c| c.place == Place::Kept), entry: t.entry, holders: t.holders }
            })
            .collect();
        // Copies here that no device holds any more (deleted there): they stay, and show (deleting on one device never
        // deletes on another).
        let listed: HashSet<Id> = out.iter().map(|t| t.entry.id).collect();
        self.s.copies.for_each(&mut |c| {
            if !listed.contains(&c.entry.id) {
                out.push(TileOut { kept: c.place == Place::Kept, here: Some(c.path), holders: Vec::new(), entry: c.entry });
            }
        });
        if !(self.s.current)() {
            return;
        }
        if orbiters_pictures::tiles::write(&self.s.dirs.tiles(), &self.s.tiles_key, out).is_ok() {
            self.written = now;
            let truncated = self.s.store.locked().truncated();
            let mut view = self.s.view.locked();
            view.revision += 1;
            view.truncated = truncated;
            drop(view);
            self.s.shown(true);
        }
    }
}

/// Runs `fut` until it ends, the account's pictures stop, or (`id`) that transfer is cancelled: `None` then (what arrived of
/// a blob stays in its partial file for the next try).
async fn stoppable<T>(s: &Shared, id: Option<Id>, fut: impl std::future::Future<Output = T>) -> Option<T> {
    orbiters_pictures::tiles::until(&|| s.stopped() || id.is_some_and(|id| s.cancelled(&id)), fut).await
}

fn fail_of(e: &ClientError) -> FetchFail {
    match e {
        ClientError::NotDirect => FetchFail::NotDirect,
        ClientError::Offline | ClientError::Busy | ClientError::NotYet => FetchFail::Offline,
        ClientError::NoSpace { .. } => FetchFail::NoSpace,
        ClientError::Metered => FetchFail::Metered,
        ClientError::Gone => FetchFail::Gone,
        ClientError::Older | ClientError::Malformed(_) | ClientError::Io(_) => FetchFail::Failed,
    }
}

/// The extension of a picture's name, for its file in the app's cache.
fn ext_of(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() && ext.len() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) => ext,
        _ => "png",
    }
}

/// A capture the app can open: its recording's description reads.
fn valid_capture(dir: &Path) -> bool {
    orbiters_core::bundle::read_manifest(dir).is_ok()
}

/// One picture or capture brought here for `intent`, then placed: opened pictures in the app's cache, kept ones (and every
/// capture) in From my devices. A copy already here is promoted without a byte on the network. The copy is registered only
/// once in its place, whole, and placed only if, at that moment, the account is still current, the transfer not cancelled
/// and one of its holders still a member (B07).
fn fetch_one(s: &Arc<Shared>, id: Id, intent: Intent) -> Result<(), ClientError> {
    let done = |s: &Shared, r: &Result<(), ClientError>| {
        let mut view = s.view.locked();
        match r {
            Ok(()) => view.fetching.retain(|f| f.id != hex(&id)),
            Err(e) => {
                if let Some(f) = view.fetching.iter_mut().find(|f| f.id == hex(&id)) {
                    f.failed = Some(fail_of(e));
                }
            }
        }
        drop(view);
        s.shown(true);
    };
    let r = fetch_inner(s, id, intent);
    if r.is_err() && s.cancelled(&id) {
        s.view.locked().fetching.retain(|f| f.id != hex(&id));
        s.shown(true);
    } else {
        done(s, &r);
    }
    r
}

fn fetch_inner(s: &Arc<Shared>, id: Id, intent: Intent) -> Result<(), ClientError> {
    let io = |e: std::io::Error| ClientError::Io(e.to_string());
    let (entry, holders) = match s.store.locked().entry(&id) {
        Some(e) => e,
        None => match s.copies.here(&id) {
            Some(c) => (c.entry, Vec::new()),
            None => return Err(ClientError::Gone),
        },
    };
    let keeps = intent.keeps() || entry.kind == Kind::Capture;
    let device = holders.first().map(|h| s.name_of(h)).unwrap_or_else(|| "Device".into()); // i18n: not shown (a folder name's fallback)
    let kept_dir = || place::safe_dir(&s.dirs.documents, &[FROM_MY_DEVICES, &place::device_folder(&device)]).map_err(io);
    // Already here: kept now (promoted from the cache by a link or a copy, never a byte on the network).
    if let Some(c) = s.copies.here(&id) {
        if c.place == Place::Kept || !keeps {
            s.copies.touch(&id);
            return Ok(());
        }
        let dir = kept_dir()?;
        let commit = || !s.cancelled(&id) && (s.current)();
        let to = place::publish_file(&c.path, &dir, &place::file_name(&entry.name, &id, entry.kind), &commit).map_err(io)?;
        if orbiters_pictures::fsx::hash_file(&to).map_err(io)? != id {
            return Err(ClientError::Malformed("the copy changed".into())); // i18n: not shown (shown as "Couldn't get it")
        }
        s.copies.add(&entry, to, Place::Kept).map_err(io)?;
        if orbiters_pictures::fsx::hash_file(&c.path).is_ok_and(|h| h == id) {
            let _ = std::fs::remove_file(&c.path);
        }
        s.copies_rev.fetch_add(1, Ordering::SeqCst);
        return Ok(());
    }
    if holders.is_empty() {
        return Err(ClientError::Gone);
    }
    let dest = if keeps { kept_dir()? } else { place::safe_dir(&s.dirs.opened(), &[]).map_err(io)? };
    let why = if intent == Intent::Mirror { FetchReason::Background } else { FetchReason::Asked };
    let blobs = s.dirs.blobs.clone();
    let progress = |done: u64, total: u64| {
        if let Some(f) = s.view.locked().fetching.iter_mut().find(|f| f.id == hex(&id)) {
            f.done = done;
            f.total = total;
        }
        s.shown(false);
    };
    let free = |p: &Path| (s.free)(p);
    let s2 = s.clone();
    let (e2, h2, d2) = (entry.clone(), holders.clone(), dest.clone());
    // A mirror transfer also stops for Pause and the switch going off (B09).
    let stop = move |s: &Shared| s.cancelled(&id) || (intent == Intent::Mirror && (!s.mirror_on.load(Ordering::SeqCst) || s.paused.load(Ordering::SeqCst)));
    let got = s.link.block_on(|l| async move { orbiters_pictures::tiles::until(&|| stop(&s2), client::original(l, &h2, &e2, why, &blobs, &d2, &free, &progress)).await });
    let arrived = got.ok_or(ClientError::Offline)??;
    // The commit's fence: still this account, not cancelled, a holder still a member (looked at again right before the
    // name is claimed).
    let commit = || !stop(s) && (s.current)() && s.member(&holders);
    let path = match arrived {
        Arrived::Picture(blob) => {
            let name = if keeps { place::file_name(&entry.name, &id, entry.kind) } else { format!("{}.{}", hex(&id), ext_of(&entry.name)) };
            client::place_picture(&blob, &dest, &name, &commit).map_err(io)?
        }
        Arrived::Capture(manifest) => {
            let root = place::safe_dir(&s.dirs.documents, &[FROM_MY_DEVICES]).map_err(io)?;
            client::place_capture(&s.db, &manifest, &s.dirs.blobs, &root, &dest, &place::file_name(&entry.name, &id, entry.kind), &valid_capture, &commit).map_err(io)?
        }
    };
    s.copies.add(&entry, path, if keeps { Place::Kept } else { Place::Cache }).map_err(io)?;
    s.copies.trim_cache(COPIES_CAP);
    s.copies_rev.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

/// "Keep a copy of everything from my other devices here": the whole size of what is missing checked against the free space
/// of where copies go before anything, and again before each item; paused, metered, off and stopped respected (each within
/// 100 ms, a transfer under way too); the pace held with verified sizes and cancellable waits; never deletes anything.
fn run_mirror(s: Arc<Shared>) {
    let set = |state: MirrorState| {
        let mut view = s.view.locked();
        if view.mirror.state != state {
            view.mirror.state = state;
            drop(view);
            s.shown(false);
        }
    };
    let on = |s: &Shared| s.mirror_on.load(Ordering::SeqCst);
    let (mut copied, mut copied_bytes) = (0u32, 0u64);
    let mut failed: HashSet<Id> = HashSet::new();
    let mut failed_at = Instant::now();
    while !s.stopped() && on(&s) {
        if s.paused.load(Ordering::SeqCst) {
            s.wait(Duration::from_secs(1), &|| !s.paused.load(Ordering::SeqCst) || !on(&s));
            continue;
        }
        // Items that failed (their device offline) are tried again every 5 minutes.
        if failed_at.elapsed() >= Duration::from_secs(300) {
            failed.clear();
            failed_at = Instant::now();
        }
        let kept = s.copies.kept_ids();
        let busy: HashSet<Id> = s.in_flight.locked().keys().copied().collect();
        let skip = |id: &Id| kept.contains(id) || failed.contains(id) || busy.contains(id);
        let (next, missing) = {
            let store = s.store.locked();
            (store.oldest(1, &skip), store.bytes_missing(&|id| kept.contains(id)))
        };
        let Some(id) = next.first().copied() else {
            // Nothing to fetch now: everything here, or what is missing waits for its device (S02: never "done" then).
            let left = s.store.locked().oldest(usize::MAX, &|id| kept.contains(id)).len() as u32;
            set(if left == 0 { MirrorState::Done { items: copied, bytes: copied_bytes } } else { MirrorState::Waiting { left } });
            s.wait(Duration::from_secs(30), &|| !on(&s));
            continue;
        };
        let Some(missing) = missing else {
            set(MirrorState::SizeUnknown);
            s.wait(Duration::from_secs(60), &|| !on(&s));
            continue;
        };
        let root = match place::safe_dir(&s.dirs.documents, &[FROM_MY_DEVICES]) {
            Ok(r) => r,
            Err(_) => {
                set(MirrorState::SizeUnknown);
                s.wait(Duration::from_secs(60), &|| !on(&s));
                continue;
            }
        };
        match mirror::preflight(missing, (s.free)(&root), orbiters_link::DISK_MARGIN) {
            mirror::Preflight::Fits => {}
            mirror::Preflight::Unknown => {
                set(MirrorState::SizeUnknown);
                s.wait(Duration::from_secs(60), &|| !on(&s));
                continue;
            }
            mirror::Preflight::NoRoom { needed, free } => {
                set(MirrorState::NoRoom { needed, free });
                s.wait(Duration::from_secs(60), &|| !on(&s));
                continue;
            }
        }
        if orbiters_link::NetworkCost::metered(&crate::device_link::SystemCost) {
            set(MirrorState::Metered);
            s.wait(Duration::from_secs(60), &|| !on(&s));
            continue;
        }
        let items_left = s.store.locked().oldest(usize::MAX, &|id| kept.contains(id)).len() as u32;
        set(MirrorState::Copying { items: copied, of: copied + items_left, bytes: copied_bytes, of_bytes: copied_bytes.saturating_add(missing) });
        let started = Instant::now();
        s.in_flight.locked().insert(id, Intent::Mirror);
        let r = fetch_one(&s, id, Intent::Mirror);
        s.in_flight.locked().remove(&id);
        match r {
            Ok(()) => {
                let bytes = s.copies.here(&id).map_or(0, |c| c.entry.bytes);
                copied += 1;
                copied_bytes = copied_bytes.saturating_add(bytes);
                let pace = mirror::pace(bytes, started.elapsed(), Some(MIRROR_BYTES_PER_SEC));
                s.wait(pace, &|| !on(&s) || s.paused.load(Ordering::SeqCst));
            }
            Err(ClientError::Metered) => set(MirrorState::Metered),
            Err(_) => {
                failed.insert(id);
            }
        }
    }
}

/// The thumbnails this computer makes for its other devices: a JPEG of at most 560 × 1120 of the picture, or of a 3D
/// capture's own picture; decoded with limits (a picture over 16 384 a side or 512 MB of pixels is not decoded).
pub struct AppThumbs;

impl Thumbnailer for AppThumbs {
    fn thumbnail(&self, path: &Path, kind: Kind) -> Option<Vec<u8>> {
        let image = match kind {
            Kind::Picture => {
                let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(16_384);
                limits.max_image_height = Some(16_384);
                limits.max_alloc = Some(512 << 20);
                reader.limits(limits);
                reader.decode().ok()?.thumbnail(560, 1120).to_rgb8()
            }
            Kind::Capture => {
                let (w, h, rgba) = orbiters_core::bundle::read_thumbnail(path)?;
                let full = image::RgbaImage::from_raw(w, h, rgba)?;
                image::DynamicImage::ImageRgba8(full).thumbnail(560, 1120).to_rgb8()
            }
        };
        let mut out = std::io::Cursor::new(Vec::new());
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&image).ok()?;
        Some(out.into_inner())
    }
}

/// What the app scans: the pictures and captures Photos & captures lists on this computer (tests give their own).
#[cfg_attr(test, allow(dead_code))]
pub fn app_scan() -> Scan {
    Arc::new(|| {
        let settings = orbiters_core::settings::Settings::load();
        let server = if settings.development { orbiters_core::account::Server::Development } else { orbiters_core::account::Server::Production };
        found_of(crate::controller::shares::local_entries(&settings.sessions_dir, server))
    })
}

/// The gallery's entries of this computer as the index's scan wants them (pictures and captures; nothing from Orbiters).
#[cfg_attr(test, allow(dead_code))]
pub fn found_of(entries: Vec<crate::controller::shares::Entry>) -> Vec<Found> {
    use crate::controller::shares::Local;
    entries
        .into_iter()
        .filter_map(|e| {
            let (path, kind) = match e.local.as_ref()? {
                Local::Picture(p) => (p.clone(), Kind::Picture),
                Local::Session(p) => (p.clone(), Kind::Capture),
            };
            Some(Found { path, kind, taken: e.taken, world_id: e.world_id, world_name: e.world_name, instance: e.instance, people: e.people, dims: e.size })
        })
        .collect()
}
