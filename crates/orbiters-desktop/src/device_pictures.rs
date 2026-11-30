//! Pictures and 3D pictures across the member's own devices (stream P, crate `orbiters-pictures`), run by the account's
//! direct link (`device_link.rs`) behind `experimental.device_pictures` (off, not in Settings) and the link's own switch.
//!
//! The owner's rule: no personal picture, thumbnail included, ever goes through Orbiters' servers. The index pages and the
//! bytes travel on the direct link only (kinds and blobs the link sends on a direct path only); what rides the mailbox is a
//! pointer of two numbers ("my index is at generation g, change n"), encrypted like every item.
//!
//! One thread ("pictures") per account link: it scans this computer's pictures (what Photos & captures lists) into the
//! index the link serves, reads the other devices' indexes when their pointer moved (only those reached directly now),
//! fetches thumbnails the window asks for, and writes what the window shows into a file of its own (`tiles.bin`), whose
//! revision rides the devices' view. Originals and the "keep a copy of everything" run on threads of their own, at most two
//! at once and one. Everything lives under the account's link folder (`<local data>/link/<device id>/pictures`), and copies
//! in `Documents/Orbiters/From my devices/<device>`. The link's end (account switch, sign-out, removal, the switch off)
//! stops and joins all of it before the link itself goes: nothing is placed or written for an account no longer current.

use crate::devices::{FetchFail, Fetching, MirrorState, PictureDevice, PicturesView, Reach};
use orbiters_core::locks::*;
use orbiters_link::{Background, FetchReason, PeerPath};
use orbiters_pictures::client::{self, ClientError};
use orbiters_pictures::hashes::{Found, Hashes};
use orbiters_pictures::holder::{Holder, Slot, Thumbnailer};
use orbiters_pictures::place::{Copies, Thumbs};
use orbiters_pictures::remote::{DeviceKey, RemoteStore, Tile};
use orbiters_pictures::{hex, mirror, Id, Kind, LocalIndex, Pointer};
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
/// Originals opened and not kept ("Keep on this device"), at most: beyond it, the least recently seen go (never one changed).
pub const COPIES_CAP: u64 = 4 << 30;
/// "Keep a copy of everything" takes at most this much of the network, bytes a second.
pub const MIRROR_BYTES_PER_SEC: u64 = 20 << 20;
/// Originals fetched at once (a third waits).
const FETCHERS: usize = 2;
/// The pointer's life in the mailbox (refreshed at every scan that changed something, and daily).
pub const POINTER_TTL_MS: u64 = 7 * 24 * 3600 * 1000;

/// What the platform's scan gives: this computer's pictures and captures.
pub type Scan = Arc<dyn Fn() -> Vec<Found> + Send + Sync>;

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

/// Reads the window's list (on the window's side, off the UI thread).
pub fn read_tiles(file: &Path) -> Vec<TileOut> {
    orbiters_pictures::tiles::read(file)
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
    copies_root: PathBuf,
}

impl Dirs {
    fn thumbs(&self) -> PathBuf {
        self.base.join("thumbs")
    }
    fn tiles(&self) -> PathBuf {
        self.base.join("tiles.bin")
    }
}

struct Shared {
    stop: AtomicBool,
    cancels: Mutex<HashSet<Id>>,
    view: Mutex<PicturesView>,
    store: Mutex<RemoteStore>,
    copies: Mutex<Copies>,
    thumbs: Mutex<Thumbs>,
    holder: Arc<Holder>,
    names: Mutex<HashMap<DeviceKey, String>>,
    link: Arc<Background>,
    dirs: Dirs,
    /// Tells the actor the view changed (a view-only turn).
    show: Arc<dyn Fn() + Send + Sync>,
    /// Another number each time the tiles file must be written again (copies changed).
    copies_rev: AtomicU64,
    paused: AtomicBool,
    mirror_on: AtomicBool,
    last_shown: Mutex<Option<Instant>>,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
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
}

/// The account link's pictures: its thread, and what the link serves.
pub struct Pictures {
    shared: Arc<Shared>,
    tx: mpsc::Sender<Cmd>,
    thread: Option<std::thread::JoinHandle<()>>,
    holder_thread: Option<std::thread::JoinHandle<()>>,
    slot: Slot,
}

impl Pictures {
    /// Starts them for the link `link` of device `device` (its folder under `data`), serving through `slot` (the link's
    /// handlers and blob source answer from it). `pointer` asks the actor to write this device's pointer; `show` to show.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        link: Arc<Background>,
        slot: Slot,
        device: &str,
        data: &Path,
        documents: &Path,
        scan: Scan,
        thumbnailer: Arc<dyn Thumbnailer>,
        pointer: Arc<dyn Fn(Pointer) + Send + Sync>,
        show: Arc<dyn Fn() + Send + Sync>,
        roster: &[DeviceKey],
    ) -> Pictures {
        let base = data.join("link").join(device).join("pictures");
        let dirs = Dirs { base: base.clone(), blobs: data.join("link").join(device).join("blobs"), copies_root: documents.join(FROM_MY_DEVICES) };
        let _ = std::fs::create_dir_all(dirs.thumbs());
        let index = LocalIndex::load(&base.join("index.bin"));
        let (holder, holder_thread) = Holder::start(index, &base.join("holder"), thumbnailer);
        slot.set(Some(holder.clone()));
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            cancels: Mutex::default(),
            view: Mutex::new(PicturesView { tiles_file: dirs.tiles().to_string_lossy().into(), thumbs_dir: dirs.thumbs().to_string_lossy().into(), revision: 1, ..Default::default() }),
            store: Mutex::new(RemoteStore::open(&base.join("remote"), roster)),
            copies: Mutex::new(Copies::load(&base.join("copies.bin"))),
            thumbs: Mutex::new(Thumbs::load(&dirs.thumbs(), &base.join("thumbs.bin"), THUMBS_CAP)),
            holder,
            names: Mutex::default(),
            link,
            dirs,
            show,
            copies_rev: AtomicU64::new(1),
            paused: AtomicBool::new(false),
            mirror_on: AtomicBool::new(false),
            last_shown: Mutex::new(None),
        });
        let (tx, rx) = mpsc::channel();
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("pictures".into()).spawn(move || work(s, rx, scan, pointer)).ok();
        Pictures { shared, tx, thread, holder_thread: Some(holder_thread), slot }
    }

    pub fn send(&self, cmd: Cmd) {
        if let Cmd::Cancel(id) = &cmd {
            // Seen by a transfer under way at once (its thread does not read commands).
            self.shared.cancels.locked().insert(*id);
        }
        if let Cmd::Pause(p) = &cmd {
            self.shared.paused.store(*p, Ordering::SeqCst);
        }
        let _ = self.tx.send(cmd);
    }

    pub fn view(&self) -> PicturesView {
        self.shared.view.locked().clone()
    }

    #[cfg(test)]
    pub(crate) fn holder(&self) -> Arc<Holder> {
        self.shared.holder.clone()
    }
}

impl Drop for Pictures {
    /// Stops everything and waits for it (bounded by each transfer's next look at the stop, every 100 ms), before the link
    /// it uses can go: nothing is placed or written after the account's actor ended.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.slot.set(None);
        let _ = self.tx.send(Cmd::Pause(true));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.shared.holder.stop();
        if let Some(t) = self.holder_thread.take() {
            let _ = t.join();
        }
    }
}

/// The folder in Documents/Orbiters where copies from the other devices go, one folder a device.
pub const FROM_MY_DEVICES: &str = "From my devices"; // i18n: not shown here (a folder's name; the gallery says it translated)

struct Worker {
    s: Arc<Shared>,
    hashes: Hashes,
    people: HashMap<String, Vec<String>>,
    scan: Scan,
    pointer: Arc<dyn Fn(Pointer) + Send + Sync>,
    sent: Option<(Pointer, Instant)>,
    read_at: HashMap<DeviceKey, Instant>,
    want: HashSet<DeviceKey>,
    retry_at: HashMap<DeviceKey, Instant>,
    peers: Vec<(DeviceKey, String, Option<Pointer>)>,
    seen: Vec<Id>,
    fetchers: Vec<(Id, std::thread::JoinHandle<()>)>,
    queued: Vec<(Id, bool)>,
    mirror: Option<std::thread::JoinHandle<()>>,
    written: (u64, u64),
    rescan: bool,
}

fn work(s: Arc<Shared>, rx: mpsc::Receiver<Cmd>, scan: Scan, pointer: Arc<dyn Fn(Pointer) + Send + Sync>) {
    let hashes = Hashes::load(&s.dirs.base.join("hashes.bin"));
    let mut w = Worker { s, hashes, people: HashMap::new(), scan, pointer, sent: None, read_at: HashMap::new(), want: HashSet::new(), retry_at: HashMap::new(), peers: Vec::new(), seen: Vec::new(), fetchers: Vec::new(), queued: Vec::new(), mirror: None, written: (0, 0), rescan: false };
    let mut next_scan = Instant::now();
    loop {
        if w.s.stopped() {
            break;
        }
        let busy = !w.want.is_empty() || !w.seen.is_empty();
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
    for (_, t) in w.fetchers.drain(..) {
        let _ = t.join();
    }
    if let Some(t) = w.mirror.take() {
        let _ = t.join();
    }
    let _ = w.hashes.save(&w.s.dirs.base.join("hashes.bin"));
    w.s.store.locked().save();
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
            Cmd::Open(id) => self.queue(id, false),
            Cmd::Keep(id) => {
                let had = {
                    let mut copies = self.s.copies.locked();
                    let had = copies.here(&id).is_some() && copies.keep(&id);
                    let _ = copies.save();
                    had
                };
                if had {
                    self.s.copies_rev.fetch_add(1, Ordering::SeqCst);
                } else {
                    self.queue(id, true);
                }
            }
            Cmd::Cancel(id) => {
                self.queued.retain(|q| q.0 != id);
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
        // "Who was there", as this computer recorded it (VRCX's joins), once per instance (bounded a scan).
        let mut asked = 0;
        for f in &mut found {
            let Some(instance) = f.instance.clone() else { continue };
            let location = format!("{}:{instance}", f.world_id);
            if !self.people.contains_key(&location) && asked < 300 {
                asked += 1;
                let people = if cfg!(test) { Vec::new() } else { orbiters_core::vrchat_accounts::instance_people(&location, f.taken) };
                self.people.insert(location.clone(), people);
            }
            if f.people.is_empty() {
                f.people = self.people.get(&location).cloned().unwrap_or_default();
            }
        }
        let entries = self.hashes.entries(&found);
        let changed = self.s.holder.update(entries);
        if changed {
            let _ = self.s.holder.index().save(&self.s.dirs.base.join("index.bin"));
            let _ = self.hashes.save(&self.s.dirs.base.join("hashes.bin"));
            self.s.copies_rev.fetch_add(1, Ordering::SeqCst); // what is here changed: the tiles too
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
            let path = thumb_path(&self.s.dirs.thumbs(), &id);
            if self.s.thumbs.locked().get(&id).is_some() {
                self.s.copies.locked().touch(&id);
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
                    let _ = std::fs::remove_file(&path);
                    if std::fs::rename(&blob, &path).is_ok() {
                        let mut thumbs = self.s.thumbs.locked();
                        thumbs.add(id);
                        let _ = thumbs.save();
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

    fn queue(&mut self, id: Id, keep: bool) {
        self.s.cancels.locked().remove(&id);
        if self.fetchers.iter().any(|f| f.0 == id) || self.queued.iter().any(|q| q.0 == id) {
            if keep {
                for q in &mut self.queued {
                    if q.0 == id {
                        q.1 = true;
                    }
                }
            }
            return;
        }
        let total = self.s.store.locked().entry(&id).map_or(0, |e| e.0.bytes);
        let mut view = self.s.view.locked();
        view.fetching.retain(|f| f.id != hex(&id));
        view.fetching.push(Fetching { id: hex(&id), done: 0, total, failed: None, keep });
        drop(view);
        self.queued.push((id, keep));
        self.s.shown(true);
    }

    fn fetch_queued(&mut self) {
        self.fetchers.retain(|f| !f.1.is_finished());
        while self.fetchers.len() < FETCHERS && !self.queued.is_empty() {
            let (id, keep) = self.queued.remove(0);
            let s = self.s.clone();
            if let Ok(t) = std::thread::Builder::new().name("pictures-fetch".into()).spawn(move || {
                let _ = fetch_one(&s, id, keep, FetchReason::Asked);
            }) {
                self.fetchers.push((id, t));
            }
        }
    }

    /// The window's list, written again when the others' indexes or the copies here changed.
    fn write_tiles(&mut self) {
        let now = (self.s.store.locked().revision, self.s.copies_rev.load(Ordering::SeqCst));
        if now == self.written {
            return;
        }
        let tiles = {
            let index = self.s.holder.index();
            self.s.store.locked().tiles(&|id| index.contains(id))
        };
        let mut copies = self.s.copies.locked();
        let mut out: Vec<TileOut> = tiles
            .into_iter()
            .map(|t| {
                let copy = copies.here(&t.entry.id).cloned();
                TileOut { here: copy.as_ref().map(|c| c.path.clone()), kept: copy.is_some_and(|c| c.kept), entry: t.entry, holders: t.holders }
            })
            .collect();
        // Copies here that no device holds any more (deleted there): they stay, and show (deleting on one device never
        // deletes on another).
        let listed: HashSet<Id> = out.iter().map(|t| t.entry.id).collect();
        let index = self.s.holder.index();
        let orphans: Vec<Id> = copies.all().filter(|(id, _)| !listed.contains(*id) && !index.contains(id)).map(|(id, _)| *id).collect();
        drop(index);
        for id in orphans {
            if let Some(c) = copies.here(&id).cloned() {
                if let Some(entry) = c.entry.clone() {
                    out.push(TileOut { entry, holders: Vec::new(), here: Some(c.path), kept: c.kept });
                }
            }
        }
        drop(copies);
        if orbiters_pictures::tiles::write(&self.s.dirs.tiles(), out).is_ok() {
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

/// Runs `fut` until it ends, the link's pictures stop, or (`id`) that transfer is cancelled: `None` then (what arrived of a
/// blob stays in its partial file for the next try).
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

/// One original (or a whole capture) into From my devices: fetched, then placed, unless stopped or cancelled first. The
/// copy is registered only once in its place, whole.
fn fetch_one(s: &Arc<Shared>, id: Id, keep: bool, why: FetchReason) -> Result<(), ClientError> {
    let Some((entry, holders)) = s.store.locked().entry(&id) else {
        s.view.locked().fetching.retain(|f| f.id != hex(&id));
        return Err(ClientError::Gone);
    };
    let blobs = s.dirs.blobs.clone();
    let progress = |done: u64, total: u64| {
        if let Some(f) = s.view.locked().fetching.iter_mut().find(|f| f.id == hex(&id)) {
            f.done = done;
            f.total = total;
        }
        s.shown(false);
    };
    let free = |p: &Path| orbiters_core::disk::free_space(p);
    let s2 = s.clone();
    let (e2, h2) = (entry.clone(), holders.clone());
    let got = s.link.block_on(|l| async move { stoppable(&s2, Some(id), client::original(l, &h2, &e2, why, &blobs, &free, &progress)).await });
    let result = match got {
        None => {
            s.view.locked().fetching.retain(|f| f.id != hex(&id));
            s.shown(true);
            return Err(ClientError::Offline);
        }
        Some(r) => r,
    };
    let placed = result.and_then(|arrived| {
        // The last look before anything appears in Documents: an account switched meanwhile places nothing.
        if s.cancelled(&id) {
            return Err(ClientError::Offline);
        }
        let device = s.name_of(&holders[0]);
        client::put_in_place(&arrived, &entry, &s.dirs.blobs, &s.dirs.copies_root, &device).map_err(|e| ClientError::Io(e.to_string()))
    });
    match placed {
        Ok(path) => {
            let mut copies = s.copies.locked();
            copies.add(&entry, path, keep);
            copies.trim(COPIES_CAP);
            let _ = copies.save();
            drop(copies);
            s.copies_rev.fetch_add(1, Ordering::SeqCst);
            s.view.locked().fetching.retain(|f| f.id != hex(&id));
            s.shown(true);
            Ok(())
        }
        Err(e) => {
            if let Some(f) = s.view.locked().fetching.iter_mut().find(|f| f.id == hex(&id)) {
                f.failed = Some(fail_of(&e));
            }
            s.shown(true);
            Err(e)
        }
    }
}

/// "Keep a copy of everything from my other devices here": the plan's whole size checked against the free space before
/// anything, and again right before each item; paused, metered and stopped respected; never deletes anything.
fn run_mirror(s: Arc<Shared>) {
    let set = |state: MirrorState| {
        let mut view = s.view.locked();
        if view.mirror.state != state {
            view.mirror.state = state;
            drop(view);
            s.shown(false);
        }
    };
    let (mut copied, mut copied_bytes) = (0u32, 0u64);
    let mut failed: HashSet<Id> = HashSet::new();
    while !s.stopped() && s.mirror_on.load(Ordering::SeqCst) {
        if s.paused.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        let tiles: Vec<Tile> = {
            let index = s.holder.index();
            s.store.locked().tiles(&|id| index.contains(id))
        };
        let plan = {
            let mut copies = s.copies.locked();
            let ids: Vec<Id> = copies.all().filter(|(_, c)| c.kept).map(|(id, _)| *id).collect();
            let kept: HashSet<Id> = ids.into_iter().filter(|id| copies.here(id).is_some()).collect();
            mirror::plan(&tiles, &|id| kept.contains(id) || failed.contains(id))
        };
        let Some(next) = plan.items.first().cloned() else {
            set(MirrorState::Done { items: copied, bytes: copied_bytes });
            wait(&s, Duration::from_secs(30));
            failed.clear();
            continue;
        };
        let root = &s.dirs.copies_root;
        let _ = std::fs::create_dir_all(root);
        match mirror::preflight(plan.bytes, orbiters_core::disk::free_space(root), orbiters_link::DISK_MARGIN) {
            mirror::Preflight::Fits => {}
            mirror::Preflight::Unknown => {
                set(MirrorState::SizeUnknown);
                wait(&s, Duration::from_secs(60));
                continue;
            }
            mirror::Preflight::NoRoom { needed, free } => {
                set(MirrorState::NoRoom { needed, free });
                wait(&s, Duration::from_secs(60));
                continue;
            }
        }
        if orbiters_link::NetworkCost::metered(&crate::device_link::SystemCost) {
            set(MirrorState::Metered);
            wait(&s, Duration::from_secs(60));
            continue;
        }
        set(MirrorState::Copying { items: copied, of: copied + plan.items.len() as u32, bytes: copied_bytes, of_bytes: copied_bytes + plan.bytes });
        let started = Instant::now();
        let id = next.entry.id;
        match fetch_one(&s, id, true, FetchReason::Background) {
            Ok(()) => {
                copied += 1;
                copied_bytes += next.entry.bytes;
                std::thread::sleep(mirror::pace(next.entry.bytes, started.elapsed(), Some(MIRROR_BYTES_PER_SEC)));
            }
            Err(ClientError::Metered) => set(MirrorState::Metered),
            Err(_) => {
                failed.insert(id);
            }
        }
    }
}

fn wait(s: &Shared, d: Duration) {
    let until = Instant::now() + d;
    while Instant::now() < until && !s.stopped() && s.mirror_on.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The thumbnails this computer makes for its other devices: a JPEG of at most 560 × 1120 of the picture, or of a 3D
/// capture's own picture.
pub struct AppThumbs;

impl Thumbnailer for AppThumbs {
    fn thumbnail(&self, path: &Path, kind: Kind) -> Option<Vec<u8>> {
        let image = match kind {
            Kind::Picture => image::open(path).ok()?.thumbnail(560, 1120).to_rgb8(),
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

/// What the app scans: the pictures and captures Photos & captures lists on this computer.
pub fn app_scan() -> Scan {
    Arc::new(|| {
        let settings = orbiters_core::settings::Settings::load();
        let server = if settings.development { orbiters_core::account::Server::Development } else { orbiters_core::account::Server::Production };
        found_of(crate::controller::shares::local_entries(&settings.sessions_dir, server))
    })
}

/// The gallery's entries of this computer as the index's scan wants them (pictures and captures; nothing from Orbiters).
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
