//! Photos, captures and videos across the member's own devices (stream P, crate `orbiters-pictures`), run by the account's
//! direct link while device sync is on.
//!
//! The owner's rule: no personal picture, thumbnail included, ever goes through Orbiters' servers. The index pages and the
//! bytes travel on the direct link only (kinds and blobs the link sends on a direct path only); what rides the mailbox is a
//! pointer of two numbers ("my index is at generation g, change n"), encrypted like every item.
//!
//! A low-priority thread scans and hashes. The pictures worker publishes each completed batch into the index
//! the link serves, reads the other devices' indexes when their pointer moved (only those reached directly now), fetches
//! thumbnails the window asks for, and writes what the window shows into a sealed file (a file per run, under a key of this run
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
use orbiters_pictures::hashes::{Found, Hashes, Scanned};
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
/// "Who was there" kept in memory for this many photos (each photo's own time: review S04); past it, the answers the
/// index keeps go first (it gives them back).
const PEOPLE_KEPT: usize = 2000;
/// Photos whose "who was there" is asked of the recorders in one scan, at most (the others: the next scans).
const PEOPLE_ASKED: usize = 300;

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
    /// An interrupted explicit request keeps its original intent and partial.
    Retry(Id, u32),
    /// "Keep a copy of everything from my other devices here" switched on or off.
    Mirror(bool),
    /// Pause or resume it.
    Pause(bool),
    Rescan,
    /// Only the scanner sends this. Acknowledge publication before reading the next video.
    Scanned { batch: Scanned, append: bool, published: mpsc::Sender<()> },
    /// The link's status changed (a device reached or lost): what waited for it is looked at (batch 1215).
    Link,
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
    run: u64,
    blobs: PathBuf,
    documents: PathBuf,
}

impl Dirs {
    fn thumbs(&self) -> PathBuf {
        self.base.join("thumbs")
    }
    fn tiles(&self) -> PathBuf {
        self.base.join(format!("tiles-{}.bin", self.run))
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
    #[cfg(test)]
    waiting_for_game: AtomicBool,
    /// What happens between a download's end and its publication (a removal, an account switch): this device's own, never
    /// another test's.
    #[cfg(test)]
    before_place: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    cancels: Mutex<HashSet<Id>>,
    /// What a transfer has in the link's folder, by its tile's id: of a capture its file list and each of its files begun so
    /// far, the last one perhaps in part. Kept while it can go on (another try), taken away when it is given up.
    partials: Mutex<HashMap<Id, Vec<Id>>>,
    view: Mutex<PicturesView>,
    db: Arc<Db>,
    store: Mutex<RemoteStore>,
    copies: Copies,
    trim: mpsc::Sender<Id>,
    opened: Mutex<HashSet<Id>>,
    thumbs: Thumbs,
    holder: Arc<Holder>,
    names: Mutex<HashMap<DeviceKey, String>>,
    link: Arc<Background>,
    dirs: Dirs,
    tiles_key: [u8; 32],
    current: Current,
    free: Free,
    /// Whether a device is a member now: the link's roster, which loses a removed device the moment the actor's engine learns
    /// the removal, before its next request (`AccountLink::narrower`, B07).
    member: Member,
    /// Bytes reserved by the transfers under way, all of them in one ledger (B05).
    reserved: Mutex<u64>,
    /// Tells the actor the view changed (a view-only turn).
    show: Arc<dyn Fn() + Send + Sync>,
    /// Another number each time the tiles file must be written again (copies changed).
    copies_rev: AtomicU64,
    paused: AtomicBool,
    mirror_on: AtomicBool,
    /// One operation a picture, whoever asked it, with its intent (review S02).
    in_flight: Mutex<HashMap<Id, Intent>>,
    last_shown: Mutex<Option<Instant>>,
    /// How many turns the worker took (each wake-up), for the tests that hold an idle one to its budget.
    turns: AtomicU64,
    /// A [`Cmd::Link`] waits in the worker's queue: the link's changes are not queued one by one.
    link_news: Arc<AtomicBool>,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst) || !(self.current)()
    }

    fn abandon(&self, id: &Id) {
        let begun = self.partials.locked().remove(id).unwrap_or_else(|| vec![*id]);
        self.discard(&begun);
    }

    /// What a transfer given up had fetched goes: its part under way and the files that were whole. One that another
    /// transfer of now has too (two captures with a file in common) is left to that one.
    fn discard(&self, begun: &[Id]) {
        let others: HashSet<Id> = self.partials.locked().values().flatten().copied().collect();
        for hash in begun.iter().filter(|h| !others.contains(*h)) {
            self.link.discard_partial(hash, Duration::ZERO);
            let _ = std::fs::remove_file(self.dirs.blobs.join(hex(hash)));
        }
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

    /// Reserves `n` bytes on the disks of `dirs` for one transfer, in the one ledger of all transfers under way (B05):
    /// refused when a disk's free space is not known, or does not hold every reservation with the margin left. Released when
    /// dropped (done, failed, cancelled; a crash leaves only files the next start removes).
    fn reserve(&self, n: u64, dirs: &[&Path]) -> Result<Reservation<'_>, ClientError> {
        let mut r = self.reserved.locked();
        for d in dirs {
            let free = (self.free)(d).ok_or(ClientError::NoSpace { needed: n })?;
            if free < r.saturating_add(n).saturating_add(orbiters_link::DISK_MARGIN) {
                return Err(ClientError::NoSpace { needed: n });
            }
        }
        *r = r.saturating_add(n);
        Ok(Reservation { s: self, n })
    }

    /// Waits `d`, or less when `until()` says so (looked at every 100 ms): never a sleep the account's end must wait for.
    fn wait(&self, d: Duration, until: &dyn Fn() -> bool) {
        let end = Instant::now() + d;
        while Instant::now() < end && !self.stopped() && !until() {
            std::thread::sleep(Duration::from_millis(100).min(end.saturating_duration_since(Instant::now())));
        }
    }
}

struct Reservation<'a> {
    s: &'a Shared,
    n: u64,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut r = self.s.reserved.locked();
        *r = r.saturating_sub(self.n);
    }
}

pub type Member = Arc<dyn Fn(&DeviceKey) -> bool + Send + Sync>;

/// The account link's pictures: its thread, and what the link serves.
pub struct Pictures {
    shared: Arc<Shared>,
    tx: mpsc::Sender<Cmd>,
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
    pub playing: Current,
    pub thumbnailer: Arc<dyn Thumbnailer>,
    /// The store's key (derived from the account's device key).
    pub key: [u8; 32],
    pub pointer: Arc<dyn Fn(Pointer) + Send + Sync>,
    pub show: Arc<dyn Fn() + Send + Sync>,
    pub current: Current,
    pub member: Member,
    pub roster: Vec<DeviceKey>,
    /// The free space of a folder's disk (`orbiters_core::disk::free_space`; tests make a disk "full").
    pub free: Free,
}

pub type Free = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

impl Pictures {
    pub fn start(setup: Setup) -> std::io::Result<Pictures> {
        let base = setup.data.join("link").join(&setup.device).join("pictures");
        let dirs = Dirs { run: orbiters_pictures::index::new_generation(), base: base.clone(), blobs: setup.data.join("link").join(&setup.device).join("blobs"), documents: setup.documents };
        let _ = std::fs::create_dir_all(dirs.thumbs());
        let _ = std::fs::create_dir_all(dirs.opened());
        let db = Arc::new(Db::open(&orbiters_pictures::index::store_file(&base), &setup.key)?);
        // What a crash left: staging folders the store recorded, and old blobs and partials in the link's folder (B05).
        Staging::clean_abandoned(&db);
        clean_leftovers(&dirs.blobs, &setup.link, true);
        let _ = std::fs::remove_file(base.join("tiles.bin"));
        let (holder, _holder_thread) = Holder::start(db.clone(), &base.join("holder"), setup.thumbnailer);
        setup.slot.set(Some(holder.clone()));
        let tiles_key = orbiters_pictures::tiles::new_key();
        let (trim, cleanup) = mpsc::channel();
        let shared = Arc::new(Shared {
            trim,
            opened: Mutex::default(),
            stop: AtomicBool::new(false),
            #[cfg(test)]
            waiting_for_game: AtomicBool::new(false),
            #[cfg(test)]
            before_place: Mutex::default(),
            cancels: Mutex::default(),
            partials: Mutex::default(),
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
            member: setup.member,
            reserved: Mutex::new(0),
            show: setup.show,
            copies_rev: AtomicU64::new(1),
            paused: AtomicBool::new(false),
            mirror_on: AtomicBool::new(false),
            in_flight: Mutex::default(),
            last_shown: Mutex::new(None),
            turns: AtomicU64::new(0),
            link_news: Arc::new(AtomicBool::new(false)),
        });
        let (tx, rx) = mpsc::channel();
        let retry = tx.clone();
        // A device reached or lost wakes the worker: a peer offline, relayed or waiting for its retry is never polled (batch 1215:
        // one such peer turned the worker every 50 ms for ever). Ends with the link, or with the worker.
        {
            let (wake, news) = (tx.clone(), shared.link_news.clone());
            let mut status = shared.link.status();
            shared.link.spawn(async move {
                while status.changed().await.is_ok() {
                    if !news.swap(true, Ordering::SeqCst) && wake.send(Cmd::Link).is_err() {
                        break;
                    }
                }
            });
        }
        let pictures = Pictures { shared: shared.clone(), tx: tx.clone(), slot: setup.slot };
        let (request, requested) = mpsc::sync_channel(1);
        let weak = Arc::downgrade(&shared);
        let db = shared.db.clone();
        let scan = setup.scan;
        let cache = Arc::downgrade(&shared);
        let game = setup.playing.clone();
        let wake = tx.clone();
        std::thread::Builder::new().name("pictures-cache".into()).spawn(move || {
            background_priority();
            // The most recent file and every video opened this session may exceed the cap.
            let mut except = [0; 32];
            let mut swept = Instant::now();
            loop {
                while let Ok(id) = cleanup.try_recv() {
                    except = id;
                }
                let Some(s) = cache.upgrade() else { return };
                if s.stopped() { return; }
                if swept.elapsed() >= Duration::from_secs(3600) {
                    clean_leftovers(&s.dirs.blobs, &s.link, false);
                    swept = Instant::now();
                }
                let interrupted = std::cell::Cell::new(false);
                let pause = || {
                    let pause = s.stopped() || game();
                    interrupted.set(pause);
                    pause
                };
                let protected = |id: &Id, kind| *id == except || (kind == Kind::Video && s.opened.locked().contains(id));
                if !pause() && !s.copies.trim_except(COPIES_CAP, &protected, &pause).is_empty() {
                    s.copies_rev.fetch_add(1, Ordering::SeqCst);
                    let _ = wake.send(Cmd::Link);
                }
                drop(s);
                if interrupted.get() {
                    std::thread::sleep(Duration::from_secs(2));
                } else {
                    match cleanup.recv_timeout(Duration::from_secs(3600)) {
                        Ok(id) => except = id,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
            }
        })?;
        let playing = setup.playing;
        let pointer = setup.pointer;
        std::thread::Builder::new().name("pictures-scan".into()).spawn(move || {
            scan_files(weak, db, scan, playing, requested, tx);
        })?;
        std::thread::Builder::new().name("pictures".into()).spawn(move || work(shared, rx, request, pointer, retry))?;
        Ok(pictures)
    }

    pub fn send(&self, cmd: Cmd) {
        if let Cmd::Open(id) = &cmd {
            self.shared.opened.locked().insert(*id);
        }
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

    /// Only a hint. The reconstruction receiver checks each candidate by
    /// size and BLAKE3, and never trains inside a gallery or cache folder.
    pub fn capture_lookup(&self) -> orbiters_device_reconstruct::FindCopy {
        let shared = Arc::downgrade(&self.shared);
        let slot = self.slot.clone();
        let index = Mutex::new(orbiters_device_reconstruct::FrameIndex::default());
        Arc::new(move |hash, stop| {
            let s = shared.upgrade()?;
            index.locked().find(&s.copies, hash, stop).or_else(|| {
                let frames = orbiters_link::BlobSource::path_of(&slot, hash)?;
                (frames.file_name()? == "frames.bin").then(|| frames.parent().map(Path::to_owned)).flatten()
            })
        })
    }

    pub fn view(&self) -> PicturesView {
        self.shared.view.locked().clone()
    }

    /// How many turns the worker took so far.
    #[cfg(test)]
    pub(crate) fn turns(&self) -> u64 {
        self.shared.turns.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn waiting_for_game(&self) -> bool {
        self.shared.waiting_for_game.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    pub(crate) fn transferring(&self, id: &Id) -> bool {
        self.shared.in_flight.locked().contains_key(id)
    }

    #[cfg(test)]
    pub(crate) fn transferring_to_keep(&self, id: &Id) -> bool {
        self.shared.in_flight.locked().get(id).is_some_and(|i| i.keeps())
    }

    #[cfg(test)]
    pub(crate) fn before_place(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.shared.before_place.locked() = Some(Arc::new(hook));
    }

    #[cfg(test)]
    pub(crate) fn indexed_path(&self, id: &Id) -> Option<PathBuf> {
        self.shared.holder.index().path_of(id)
    }
}

impl Drop for Pictures {
    /// Revoke serving and fence placement synchronously. An open file, a slow
    /// enumeration or the current hash must never hold up the account actor.
    fn drop(&mut self) {
        self.slot.revoke();
        self.shared.stop.store(true, Ordering::SeqCst);
        self.slot.set(None);
        self.shared.holder.stop();
        let _ = self.tx.send(Cmd::Rescan);
    }
}

fn background_priority() {
    crate::controller::social::lower_priority();
    #[cfg(target_os = "macos")]
    // SAFETY: this changes only the calling thread, using the system background class.
    let _ = unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_BACKGROUND, 0) };
}

fn scan_files(s: std::sync::Weak<Shared>, db: Arc<Db>, scan: Scan, playing: Current, requested: mpsc::Receiver<()>, tx: mpsc::Sender<Cmd>) {
    background_priority();
    let stopped = || s.upgrade().is_none_or(|s| s.stop.load(Ordering::SeqCst));
    let publish = |batch, append| {
        let (published, done) = mpsc::channel();
        !stopped() && tx.send(Cmd::Scanned { batch, append, published }).is_ok() && done.recv().is_ok()
    };
    let mut hashes = Hashes::new(db);
    let mut restart = false;
    'scan: while (restart || requested.recv().is_ok()) && !stopped() {
        restart = false;
        let (mut first, pending) = hashes.first(&scan(), &stopped);
        // The metadata index is small. A path lookup gives previously
        // indexed videos their length without sampling any recording.
        #[cfg(not(test))]
        let lengths: HashMap<_, _> = crate::controller::video_rec::load_index().into_iter()
            .map(|m| (m.path, m.duration_s.round() as u32)).collect();
        // Cached videos already have checked metadata. Reuse it without
        // fingerprinting every recording just to publish a new photo.
        if let Some(shared) = s.upgrade() {
            let index = shared.holder.index();
            for (entry, _path) in &mut first.entries {
                if entry.kind == Kind::Video {
                    if let Some(old) = index.get(&entry.id).filter(|old| old.kind == Kind::Video) {
                        entry.world_id = old.world_id;
                        entry.world_name = old.world_name;
                        entry.instance = old.instance;
                        entry.taken = old.taken;
                        entry.dims = old.dims;
                        entry.people = old.people;
                        entry.duration_s = old.duration_s;
                    }
                    #[cfg(not(test))]
                    if let Some(len) = lengths.get(_path.as_path()) {
                        entry.duration_s = *len;
                    }
                }
            }
        }
        if !publish(first, false) {
            break;
        }
        // Each published id is the hash of the whole file. Check for an explicit
        // rescan between videos and during game pauses, without restarting a
        // long running hash every ten minutes.
        #[cfg(not(test))]
        let mut history = None;
        let mut pending = pending.as_slice();
        while !pending.is_empty() {
            // Publish up to 16 photos at a time. A large capture or recording
            // gets its own batch so earlier photos never wait behind it.
            let count = pending.iter().take(16).take_while(|f| f.kind == Kind::Picture).count().max(1);
            let (items, rest) = pending.split_at(count);
            pending = rest;
            let again = std::cell::Cell::new(false);
            let stop = || {
                while !stopped() && playing() {
                    #[cfg(test)]
                    if let Some(shared) = s.upgrade() {
                        shared.waiting_for_game.store(true, Ordering::SeqCst);
                    }
                    match requested.recv_timeout(Duration::from_millis(100)) {
                        Ok(()) => {
                            again.set(true);
                            return true;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => return true,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
                #[cfg(test)]
                if let Some(shared) = s.upgrade() {
                    shared.waiting_for_game.store(false, Ordering::SeqCst);
                }
                stopped()
            };
            if stop() {
                if again.get() {
                    restart = true;
                    continue 'scan;
                }
                return;
            }
            #[cfg(not(test))]
            let mut enriched;
            #[cfg(not(test))]
            let mut duration_s = 0;
            #[cfg(not(test))]
            let items = if items[0].kind == Kind::Video && !orbiters_pictures::fsx::is_link(&items[0].path) {
                enriched = items[0].clone();
                let video = &mut enriched;
                if let Some(meta) = crate::controller::video_rec::meta_for(&video.path) {
                    if !meta.world_name.is_empty() {
                        video.world_name = meta.world_name;
                    }
                    video.taken = meta.taken;
                    duration_s = meta.duration_s.round() as u32;
                    video.world_id = meta.world_id;
                    video.instance = meta.instance.or_else(|| {
                        if video.world_id.is_empty() {
                            return None;
                        }
                        let visits = history.get_or_insert_with(|| orbiters_core::visited::History::load(&orbiters_core::visited::history_file()));
                        crate::controller::shares::instance_at(visits, &video.world_id, video.taken)
                    });
                    video.people = meta.people;
                    video.dims = (meta.width > 0 && meta.height > 0).then_some([meta.width, meta.height]);
                }
                std::slice::from_ref(&enriched)
            } else { items };
            let batch = hashes.batch(items, &stop);
            #[cfg(not(test))]
            let batch = {
                let mut batch = batch;
                if duration_s > 0 {
                    for (entry, _) in &mut batch.entries {
                        entry.duration_s = duration_s;
                    }
                }
                batch
            };
            if stopped() {
                return;
            }
            if !batch.entries.is_empty() && !publish(batch, true) {
                return;
            }
            if again.get() || requested.try_recv().is_ok() {
                // A new scan also picks up every completed hash from the cache.
                restart = true;
                continue 'scan;
            }
        }
    }
}

/// The folder in Documents/Orbiters where kept copies from the other devices go, one folder a device.
pub const FROM_MY_DEVICES: &str = "From my devices"; // i18n: not shown here (a folder's name; the gallery says it translated)

/// Blobs and partial files of the link's folder older than a day: what a crash or an abandoned transfer left (the app's own
/// folder, named by hashes; nothing else is there).
fn clean_leftovers(blobs: &Path, link: &Background, startup: bool) {
    if orbiters_pictures::fsx::is_link(blobs) { return; }
    let partial = blobs.join("partial");
    if !orbiters_pictures::fsx::is_link(&partial) {
        if let Ok(files) = std::fs::read_dir(partial) {
            for e in files.flatten() {
                if let Some(id) = e.file_name().to_str().and_then(|n| n.strip_suffix(".part")).and_then(orbiters_pictures::from_hex) {
                    link.discard_partial(&id, LEFTOVER_AGE);
                }
            }
        }
    }
    if startup {
        let Ok(rd) = std::fs::read_dir(blobs) else { return };
        for e in rd.flatten() {
            if e.file_name().to_str().and_then(orbiters_pictures::from_hex).is_none() { continue; }
            let old = e.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > LEFTOVER_AGE);
            if old {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

struct Worker {
    s: Arc<Shared>,
    /// "Who was there" by (instance, the photo's own time): bounded, emptied when full (review S04).
    people: HashMap<(String, u64), Vec<String>>,
    people_asked: usize,
    pointer: Arc<dyn Fn(Pointer) + Send + Sync>,
    sent: Option<(Pointer, Instant)>,
    pending: Option<(Pointer, Instant)>,
    read_at: HashMap<DeviceKey, Instant>,
    want: HashSet<DeviceKey>,
    /// When a device's index is read again after a failed read, and how many failed in a row: 5 s after the first, doubling
    /// to a minute (one slow answer on a busy computer cost a whole minute before, batch 1214). A new pointer from the device
    /// lifts it: it says the index is there now.
    retry_at: HashMap<DeviceKey, (Instant, u32)>,
    /// The pointer each device said last, to tell a new one from the same one repeated with every roster update.
    pointers: HashMap<DeviceKey, Pointer>,
    peers: Vec<(DeviceKey, String, Option<Pointer>)>,
    seen: Vec<Id>,
    fetchers: Vec<std::thread::JoinHandle<()>>,
    queued: Vec<(Id, u32)>,
    retry: mpsc::Sender<Cmd>,
    deferred: HashMap<Id, (Instant, u32)>,
    mirror: Option<std::thread::JoinHandle<()>>,
    written: (u64, u64),
    rescan: bool,
    /// Thumbnails the holders could not give yet (`NotYet`): asked again then, not at every turn.
    seen_retry: Option<Instant>,
}

/// Seconds before a device's index is read again after `failed` failed reads in a row, the last ending in `e`.
fn read_again_in(e: &ClientError, failed: u32) -> u64 {
    if *e == ClientError::NotYet {
        5
    } else {
        (5u64 << failed.saturating_sub(1).min(4)).min(60)
    }
}

/// Whether a picture or video came, changed or went since it was last asked, given by the program where nobody else follows their folders (Linux: the menus do
/// not run there). Without it one just saved is known to the other devices at the next scan, up to [`SCAN_EVERY`] later.
static CHANGED: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();
const ASKED_EVERY: Duration = Duration::from_secs(5);

pub fn ask_changes_of(changed: fn() -> bool) {
    let _ = CHANGED.set(changed);
}

fn work(s: Arc<Shared>, rx: mpsc::Receiver<Cmd>, request: mpsc::SyncSender<()>, pointer: Arc<dyn Fn(Pointer) + Send + Sync>, retry: mpsc::Sender<Cmd>) {
    let mut w = Worker { s, people: HashMap::new(), people_asked: 0, pointer, sent: None, pending: None, read_at: HashMap::new(), want: HashSet::new(), retry_at: HashMap::new(), peers: Vec::new(), seen: Vec::new(), fetchers: Vec::new(), queued: Vec::new(), retry, deferred: HashMap::new(), mirror: None, written: (0, 0), rescan: false, seen_retry: None, pointers: HashMap::new() };
    let mut next_scan = Instant::now();
    loop {
        if w.s.stopped() {
            break;
        }
        let wait = if CHANGED.get().is_some() { w.rest(next_scan).min(ASKED_EVERY) } else { w.rest(next_scan) };
        w.s.turns.fetch_add(1, Ordering::Relaxed);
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
        w.rescan |= CHANGED.get().is_some_and(|changed| changed());
        if Instant::now() >= next_scan || std::mem::take(&mut w.rescan) {
            let _ = request.try_send(());
            next_scan = Instant::now() + SCAN_EVERY;
        }
        if let Some((head, at)) = w.pending {
            if Instant::now() >= at {
                (w.pointer)(head);
                w.sent = Some((head, Instant::now()));
                w.pending = None;
            }
        }
        w.read_others();
        w.thumbnails();
        w.fetch_queued();
        w.write_tiles();
    }
    // A previous run cannot remove the new run's list.
    drop(rx);
    drop(request);
    let _ = std::fs::remove_file(w.s.dirs.tiles());
    for t in w.fetchers.drain(..) {
        let _ = t.join();
    }
    if let Some(t) = w.mirror.take() {
        let _ = t.join();
    }
    let begun: Vec<Id> = w.s.partials.locked().drain().flat_map(|(_, begun)| begun).collect();
    w.s.discard(&begun);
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
                        if let Some(p) = pointer {
                            if self.pointers.insert(*key, *p) != Some(*p) {
                                self.retry_at.remove(key);
                            }
                        }
                        let behind = pointer.is_none_or(|p| store.behind(key, p.g, p.n));
                        let stale = self.read_at.get(key).is_none_or(|t| t.elapsed() >= READ_EVERY);
                        if behind && (stale || pointer.is_some()) {
                            self.want.insert(*key);
                        }
                    }
                }
                self.want.retain(|k| keys.contains(k));
                self.pointers.retain(|k, _| keys.contains(k));
                self.retry_at.retain(|k, _| keys.contains(k));
                self.peers = peers;
                self.update_devices();
            }
            Cmd::Seen(ids) => {
                self.seen_retry = None;
                for id in ids.into_iter().take(256) {
                    if !self.seen.contains(&id) {
                        self.seen.push(id);
                    }
                }
                self.seen.truncate(256);
            }
            Cmd::Open(id) => {
                if self.s.copies.here(&id).is_some() {
                    self.s.copies.touch(&id);
                } else {
                    self.queue(id, Intent::Open);
                }
            }
            Cmd::Keep(id) => self.queue(id, Intent::Keep),
            Cmd::Retry(id, attempts) => {
                if self.s.cancelled(&id) {
                    self.s.in_flight.locked().remove(&id);
                    self.s.abandon(&id);
                } else {
                    self.deferred.insert(id, (Instant::now() + Duration::from_secs((2 << attempts.min(4)).min(30)), attempts + 1));
                }
            }
            Cmd::Cancel(id) => {
                // Queued, not started: its record goes with it, so that a later request is never swallowed (S02). One under
                // way sees the cancel within 100 ms and its thread removes its record.
                if self.queued.iter().any(|q| q.0 == id) || self.deferred.contains_key(&id) {
                    self.queued.retain(|q| q.0 != id);
                    self.s.in_flight.locked().remove(&id);
                }
                self.deferred.remove(&id);
                if !self.s.in_flight.locked().contains_key(&id) {
                    self.s.abandon(&id);
                }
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
            Cmd::Scanned { batch, append, published } => {
                if !self.s.stopped() {
                    self.publish(batch, append);
                    let _ = published.send(());
                }
            }
            Cmd::Link => {
                self.s.link_news.store(false, Ordering::SeqCst);
                self.update_devices();
            }
        }
    }

    /// How long the worker may sleep: a short turn only while something can run now (a fetch waiting for a free slot, a
    /// thumbnail or an index of a device reached directly); else until the next retry or scan. A device offline or relayed is
    /// waited for through the link ([`Cmd::Link`]), never by the clock.
    fn rest(&self, next_scan: Instant) -> Duration {
        const SHORT: Duration = Duration::from_millis(50);
        let now = Instant::now();
        if !self.queued.is_empty() {
            return SHORT;
        }
        let mut until = self.pending.map_or(next_scan, |(_, at)| at.min(next_scan));
        for (id, (at, _)) in &self.deferred {
            if self.can_resume(id) {
                until = until.min(*at);
            }
        }
        if !self.seen.is_empty() {
            until = until.min(self.seen_retry.unwrap_or(now));
        }
        if !self.want.is_empty() {
            let status = self.s.link.status();
            let status = status.borrow();
            for key in &self.want {
                let direct = client::device_id(key).is_some_and(|id| matches!(status.peers.get(&id), Some(PeerPath::Direct { .. })));
                if direct {
                    until = until.min(self.retry_at.get(key).map_or(now, |r| r.0));
                }
            }
        }
        match until.saturating_duration_since(now) {
            d if d.is_zero() => SHORT,
            d => d.min(Duration::from_secs(30)),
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
    fn publish(&mut self, mut scanned: Scanned, append: bool) {
        if !append { self.people_asked = 0; }
        if !append || scanned.entries.iter().any(|(e,_)| e.kind != Kind::Video) {
            // "Who was there", as this computer recorded it (VRCX's joins) at each photo's own time: each recorder's database
            // opened once for the whole scan, at its first question (batch 1215).
            let mut recorders = orbiters_core::vrchat_accounts::RosterReader::new();
            let mut ask = |location: &str, taken: u64| -> Option<Vec<String>> {
                if cfg!(test) || self.people_asked >= PEOPLE_ASKED || !recorders.any() {
                    return None;
                }
                self.people_asked += 1;
                Some(recorders.people(location, taken))
            };
            let s = self.s.clone();
            let before = |id: &Id| s.holder.index().get(id);
            who_was_there(&mut scanned.entries, &mut self.people, &before, &mut ask, &|| s.stopped());
            drop(recorders);
        }
        if self.s.stopped() {
            return;
        }
        let result = if append { self.s.holder.append(scanned) } else { self.s.holder.update(scanned) };
        match result {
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
        if !self.s.stopped() && self.sent.as_ref().is_none_or(|(sent, at)| *sent != p || at.elapsed() >= Duration::from_secs(24 * 3600)) {
            // The local index is readable immediately. Only its server hint
            // is paced, with a trailing publication even if scanning stops.
            let now = Instant::now();
            let at = match self.sent {
                Some((_, sent)) => sent + Duration::from_secs(10),
                None if p.n == 0 => now + Duration::from_secs(2),
                None => now,
            };
            self.pending = Some((p, at));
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
            if !matches!(status.peers.get(&id), Some(PeerPath::Direct { .. })) || self.retry_at.get(&key).is_some_and(|(t, _)| Instant::now() < *t) {
                continue;
            }
            let s = self.s.clone();
            let read = self.s.link.try_block_on(|l| async move { stoppable(&s, None, client::read_index_detailed(l, id, &s.store, 20)).await }).ok().flatten();
            match read {
                Some(Ok(true)) => {
                    self.want.remove(&key);
                    self.read_at.insert(key, Instant::now());
                    self.retry_at.remove(&key);
                }
                Some(Ok(false)) => {} // more pages: at the next round, after the commands waiting
                Some(Err((e, cause))) => {
                    let failed = self.retry_at.get(&key).map_or(0, |r| r.1).saturating_add(1);
                    let again = read_again_in(&e, failed);
                    let why = orbiters_core::app_log::Word(cause);
                    // A device that is away or has no direct path now is no fault: only a broken answer is a report.
                    if matches!(e, ClientError::Malformed(_) | ClientError::Io(_)) {
                        orbiters_core::log_warn!("pictures: a device's index could not be read ({why}, attempt {failed}), again in {again} s", why = why, failed = failed, again = again); // i18n: not shown (the log)
                    } else {
                        orbiters_core::log_info!("pictures: a device's index not read now ({why}, attempt {failed}), again in {again} s", why = why, failed = failed, again = again); // i18n: not shown (the log)
                    }
                    self.retry_at.insert(key, (Instant::now() + Duration::from_secs(again), failed));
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
        // More than a round's worth: the rest at the next turn; only `NotYet`s left: asked again in a second.
        let mut capped = false;
        if self.seen_retry.is_some_and(|t| Instant::now() < t) {
            self.seen = seen;
            return;
        }
        for id in seen {
            if self.s.stopped() {
                return;
            }
            if self.s.thumbs.get(&id).is_some() {
                self.s.copies.touch(&id);
                continue;
            }
            if done >= 16 {
                capped = true;
                later.push(id);
                continue;
            }
            let Some((entry, holders)) = self.s.store.locked().entry(&id) else { continue };
            done += 1;
            let s = self.s.clone();
            let fetched = self.s.link.try_block_on(|l| async move { stoppable(&s, None, client::thumbnail(l, &holders, &entry)).await }).ok().flatten();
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
        self.seen_retry = (!capped && !later.is_empty()).then(|| Instant::now() + Duration::from_secs(1));
        self.seen.extend(later);
        self.s.thumbs.flush(); // the thumbnails seen this round marked in one write
        if got {
            self.s.view.locked().thumbs_revision += 1;
            self.s.shown(false);
        }
    }

    fn queue(&mut self, id: Id, intent: Intent) {
        self.s.cancels.locked().remove(&id);
        {
            // One operation a picture, one record whoever asked, its intent merged (a Keep during an Open keeps), held until
            // the operation ends (S02).
            let mut ops = self.s.in_flight.locked();
            if let Some(i) = ops.get_mut(&id) {
                if intent.keeps() && *i == Intent::Open {
                    *i = Intent::Keep;
                }
                return;
            }
            ops.insert(id, intent);
        }
        let total = self.s.store.locked().entry(&id).map_or(0, |e| e.0.bytes);
        let mut view = self.s.view.locked();
        view.fetching.retain(|f| f.id != hex(&id));
        view.fetching.push(Fetching { id: hex(&id), done: 0, total, failed: None, keep: intent.keeps() });
        drop(view);
        self.queued.push((id, 0));
        self.s.shown(true);
    }

    fn can_resume(&self, id: &Id) -> bool {
        let Some((_, holders)) = self.s.store.locked().entry(id) else { return true };
        let status = self.s.link.status();
        let status = status.borrow();
        holders.iter().filter_map(client::device_id).any(|p| matches!(status.peers.get(&p), Some(PeerPath::Direct { .. })))
    }

    fn fetch_queued(&mut self) {
        let ready: Vec<_> = self.deferred.iter().filter_map(|(id, (at, _))| {
            (Instant::now() >= *at && self.can_resume(id)).then_some(*id)
        }).collect();
        for id in ready {
            let Some((_, attempts)) = self.deferred.remove(&id) else { continue };
            if let Some(f) = self.s.view.locked().fetching.iter_mut().find(|f| f.id == hex(&id)) {
                f.failed = None;
            }
            self.queued.push((id, attempts));
        }
        self.fetchers.retain(|f| !f.is_finished());
        while self.fetchers.len() < FETCHERS && !self.queued.is_empty() {
            let (id, attempts) = self.queued.remove(0);
            let s = self.s.clone();
            let retry = self.retry.clone();
            let spawned = std::thread::Builder::new().name("pictures-fetch".into()).spawn(move || {
                // A Keep that arrived after the operation last looked at its intent is never lost (review S02): the record goes
                // only once what it asks for is done; else the operation runs again, from the copy now here (a promotion).
                for _ in 0..3 {
                    let result = fetch_one(&s, id);
                    if matches!(result, Err(ClientError::Busy | ClientError::Offline | ClientError::NotYet | ClientError::NotDirect))
                        && !s.cancelled(&id) && retry.send(Cmd::Retry(id, attempts)).is_ok() {
                        return;
                    }
                    let done = result.is_ok();
                    let kept = s.copies.here(&id).is_some_and(|c| c.place == Place::Kept);
                    let mut ops = s.in_flight.locked();
                    if done && !kept && ops.get(&id) == Some(&Intent::Keep) && !s.cancelled(&id) {
                        continue;
                    }
                    ops.remove(&id);
                    return;
                }
                s.in_flight.locked().remove(&id);
            });
            match spawned {
                Ok(t) => self.fetchers.push(t),
                Err(_) => {
                    self.s.in_flight.locked().remove(&id);
                }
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
        if self.s.stopped() {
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

/// A file of at most `max` bytes (asked before reading anything of it).
fn small(p: &Path, max: u64) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && m.len() <= max)
}

/// A QOI picture's header within `max_pixels` (read: its 14 bytes only).
fn qoi_fits(p: &Path, max_pixels: u64) -> bool {
    use std::io::Read;
    let mut head = [0u8; 14];
    let read = std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut head));
    read.is_ok() && &head[..4] == b"qoif" && {
        let w = u32::from_be_bytes([head[4], head[5], head[6], head[7]]) as u64;
        let h = u32::from_be_bytes([head[8], head[9], head[10], head[11]]) as u64;
        w * h <= max_pixels
    }
}

/// A capture this app can open, as its loaders need it (review B06), and nothing in it its readers would read whole beyond
/// their bounds (B04): its description (`manifest.json`, at most 1 MB, of the session format), its reconstruction's report
/// (at most 4 MB) and its pictures (at most 16 MB, their headers within 4 096 × 4 096) when there; then the recording's
/// required parts: `frames.bin` holding every frame it says it recorded, and each keyframe and depth frame it says it has —
/// or, for a capture kept as its 3D view only (no keyframes folder: `cleanup::trimmed`), its reconstruction.
pub(crate) fn valid_capture(dir: &Path) -> bool {
    use orbiters_core::contracts::manifest as m;
    let mf = dir.join(m::MANIFEST_FILE);
    if !small(&mf, 1 << 20) {
        return false;
    }
    let text = {
        use std::io::Read;
        let mut out = Vec::new();
        if std::fs::File::open(&mf).and_then(|f| f.take((1 << 20) + 1).read_to_end(&mut out)).is_err() || out.len() > 1 << 20 {
            return false;
        }
        out
    };
    let Ok(man) = serde_json::from_slice::<m::SessionManifest>(&text) else { return false };
    if man.format != m::MANIFEST_FORMAT {
        return false;
    }
    let report = orbiters_core::reconstruction::result_dir(dir).join(orbiters_core::reconstruction::REPORT_FILE);
    if report.exists() && !small(&report, 4 << 20) {
        return false;
    }
    for t in [m::THUMBNAIL_FILE, orbiters_core::bundle::PICTURE_THUMBNAIL_FILE] {
        let p = dir.join(t);
        if p.exists() && !(small(&p, 16 << 20) && qoi_fits(&p, 4096 * 4096)) {
            return false;
        }
    }
    if !dir.join(m::KEYFRAMES_DIR).is_dir() {
        return report.is_file();
    }
    let records = man.stats.frames.saturating_mul(orbiters_core::contracts::frame_record::RECORD_SIZE as u64);
    if !std::fs::symlink_metadata(dir.join(m::FRAMES_FILE)).is_ok_and(|f| f.is_file() && f.len() >= records) {
        return false;
    }
    let all = |sub: &str, n: u64, name: fn(i32) -> String| (0..n.min(1 << 20)).all(|i| dir.join(sub).join(name(i as i32)).is_file());
    all(m::KEYFRAMES_DIR, man.stats.keyframes, orbiters_core::bundle::keyframe_file) && all(m::DEPTH_DIR, man.stats.depth_frames, orbiters_core::bundle::depth_file)
}

/// One picture or capture brought here for what its record asks (Open, Keep, keep everything: read at placement, so a Keep
/// arriving meanwhile keeps), then placed: opened pictures in the app's cache, kept ones (and every capture) in From my
/// devices, each complete and checked before ONE publication under a new name, at which moment the account must still be
/// current and every device its bytes came from still a member (B02, B07). Space for it is reserved before its first byte
/// (B05); what a failure fetched is removed.
fn fetch_one(s: &Arc<Shared>, id: Id) -> Result<(), ClientError> {
    let r = fetch_inner(s, id);
    // Stopped on purpose (a cancel, the account's end, the mirror paused or off): no failure to show.
    let mirror = s.in_flight.locked().get(&id) == Some(&Intent::Mirror);
    let stopped = s.cancelled(&id) || (mirror && (!s.mirror_on.load(Ordering::SeqCst) || s.paused.load(Ordering::SeqCst)));
    let mut view = s.view.locked();
    match &r {
        Ok(()) => view.fetching.retain(|f| f.id != hex(&id)),
        Err(_) if stopped => view.fetching.retain(|f| f.id != hex(&id)),
        Err(e) => {
            if let Some(f) = view.fetching.iter_mut().find(|f| f.id == hex(&id)) {
                f.failed = Some(fail_of(e));
            }
        }
    }
    drop(view);
    s.shown(true);
    r
}

fn keep_on_open(kind: Kind, bytes: u64) -> bool {
    kind == Kind::Capture || (kind == Kind::Picture && bytes > COPIES_CAP)
}

fn fetch_inner(s: &Arc<Shared>, id: Id) -> Result<(), ClientError> {
    let io = |e: std::io::Error| ClientError::Io(e.to_string());
    let intent = || s.in_flight.locked().get(&id).copied().unwrap_or(Intent::Open);
    let (entry, holders) = match s.store.locked().entry(&id) {
        Some(e) => e,
        None => match s.copies.here(&id) {
            Some(c) => (c.entry, Vec::new()),
            None => return Err(ClientError::Gone),
        },
    };
    let keeps = || intent().keeps() || keep_on_open(entry.kind, entry.bytes);
    // A mirror transfer also stops for Pause and the switch going off (B09).
    let stop = || s.cancelled(&id) || (intent() == Intent::Mirror && (!s.mirror_on.load(Ordering::SeqCst) || s.paused.load(Ordering::SeqCst)));
    let device = holders.first().map(|h| s.name_of(h)).unwrap_or_else(|| "Device".into()); // i18n: not shown (a folder name's fallback)
    let root = || place::safe_dir(&s.dirs.documents, &[FROM_MY_DEVICES]).map_err(io);
    let kept_dir = || place::safe_dir(&s.dirs.documents, &[FROM_MY_DEVICES, &place::device_folder(&device)]).map_err(io);
    let name = place::file_name(&entry.name, &id, entry.kind);
    // Already here: kept now from the cache, as a complete checked copy published once (never a byte on the network).
    if let Some(c) = s.copies.here(&id) {
        if c.place == Place::Kept || !keeps() {
            s.copies.touch(&id);
            return Ok(());
        }
        let (root, dir) = (root()?, kept_dir()?);
        let _space = s.reserve(entry.bytes, &[&dir])?;
        let commit = || !stop() && (s.current)();
        let to = place::publish_file(&s.db, &c.path, &root, &dir, &name, &id, &stop, &commit).map_err(io)?;
        s.copies.add(&entry, to, Place::Kept).map_err(io)?;
        let _ = orbiters_pictures::fsx::delete_if_hash(&c.path, &id);
        s.copies_rev.fetch_add(1, Ordering::SeqCst);
        return Ok(());
    }
    if holders.is_empty() {
        return Err(ClientError::Gone);
    }
    // Where the copy goes is decided ONCE, and the ledger says what was actually done there (review S02): a Keep pressed after
    // this point is a promotion afterwards (`fetch_queued` runs the operation again from the copy here).
    let keeping = keeps();
    let dest = if keeping { kept_dir()? } else { place::safe_dir(&s.dirs.opened(), &[]).map_err(io)? };
    // Videos move directly from the verified blob to the cache. An explicit Keep
    // can use a separate volume, in which case each disk needs one file's space.
    let _space = if entry.kind == Kind::Video {
        let partial = std::fs::symlink_metadata(client::partial_of(&s.dirs.blobs, &id)).ok()
            .filter(|m| m.is_file() && m.len() <= entry.bytes).map_or(0, |m| m.len());
        if keeping {
            s.reserve(entry.bytes, &[dest.as_path(), s.dirs.blobs.as_path()])?
        } else {
            s.reserve(entry.bytes - partial, &[s.dirs.blobs.as_path()])?
        }
    } else {
        s.reserve(entry.bytes.saturating_mul(2), &[dest.as_path(), s.dirs.blobs.as_path()])?
    };
    let why = if intent() == Intent::Mirror { FetchReason::Background } else { FetchReason::Asked };
    let blobs = s.dirs.blobs.clone();
    let progress = |done: u64, total: u64| {
        if let Some(f) = s.view.locked().fetching.iter_mut().find(|f| f.id == hex(&id)) {
            f.done = done;
            f.total = total;
        }
        s.shown(false);
    };
    // The space was reserved above, in the one ledger: the transfer's own check is that reservation.
    let reserved = |_: &Path| Some(u64::MAX);
    let s2 = s.clone();
    let (e2, h2, d2) = (entry.clone(), holders.clone(), dest.to_path_buf());
    let stop2 = move || s2.cancelled(&id) || (s2.in_flight.locked().get(&id) == Some(&Intent::Mirror) && (!s2.mirror_on.load(Ordering::SeqCst) || s2.paused.load(Ordering::SeqCst)));
    s.partials.locked().entry(id).or_insert_with(|| vec![id]);
    let started = |hash| {
        let mut partials = s.partials.locked();
        let begun = partials.entry(id).or_default();
        if !begun.contains(&hash) {
            begun.push(hash);
        }
    };
    let got = s.link.try_block_on(|l| async move {
        orbiters_pictures::tiles::until(&stop2, client::original_tracking(l, &h2, &e2, why, &blobs, &d2, &reserved, &progress, &started)).await
    }).ok().flatten();
    // Pausing or losing the connection is resumable. An explicit cancel,
    // a retired account or turning the mirror off abandons this transfer.
    let given_up = || s.cancelled(&id) || (intent() == Intent::Mirror && !s.mirror_on.load(Ordering::SeqCst));
    if given_up() {
        s.abandon(&id);
        return Err(ClientError::Offline);
    }
    if !matches!(&got, Some(Err(ClientError::Busy | ClientError::Offline | ClientError::NotYet | ClientError::NotDirect)) | Some(Ok(_))) {
        s.partials.locked().remove(&id);
    }
    let arrived = got.ok_or(ClientError::Offline)?;
    let reclaim = |hashes: Vec<Id>| {
        for h in hashes {
            let _ = std::fs::remove_file(s.dirs.blobs.join(hex(&h)));
        }
    };
    let arrived = match arrived {
        Ok(a) => a,
        Err(e) => {
            // A network failure keeps the partial for the next attempt.
            reclaim(vec![id]);
            return Err(e);
        }
    };
    #[cfg(test)]
    if let Some(hook) = s.before_place.locked().clone() {
        hook();
    }
    // The commit's fence, asked right before the one publication: still this account, not stopped, and every device the
    // bytes came from still a member (the link's roster, now).
    let fenced = |from: &[DeviceKey]| !stop() && (s.current)() && from.iter().all(|k| (s.member)(k));
    let placed = match &arrived {
        Arrived::Picture(blob, from) if entry.kind == Kind::Video => {
            let leaf = if keeping { name.clone() } else { format!("{}.mp4", hex(&id)) };
            match place::move_video(blob, &dest, &leaf, &id, &stop, &|| fenced(from)) {
                Err(e) if keeping && e.kind() == std::io::ErrorKind::CrossesDevices => {
                    client::place_picture(&s.db, blob, &id, &root()?, &dest, &leaf, &stop, &|| fenced(from))
                }
                result => result,
            }
        }
        Arrived::Picture(blob, from) => {
            let (staging_parent, name) = if keeping { (root()?.to_path_buf(), name.clone()) } else { (dest.to_path_buf(), format!("{}.{}", hex(&id), ext_of(&entry.name))) };
            client::place_picture(&s.db, blob, &id, &staging_parent, &dest, &name, &stop, &|| fenced(from))
        }
        Arrived::Capture(manifest, from) => client::place_capture(&s.db, manifest, &s.dirs.blobs, &root()?, &dest, &name, &valid_capture, &stop, &|| fenced(from)),
    };
    // Stopped in its last moment: what had arrived whole goes too, unless the copy was already in its place.
    if placed.is_err() && given_up() {
        s.abandon(&id);
    } else {
        s.partials.locked().remove(&id);
    }
    let path = match placed {
        Ok(p) => p,
        Err(e) => {
            if !stop() {
                match &arrived {
                    Arrived::Picture(..) => reclaim(vec![id]),
                    Arrived::Capture(m, _) => reclaim(m.files.iter().map(|f| f.hash).collect()),
                }
            }
            return Err(io(e));
        }
    };
    if let Err(e) = s.copies.add(&entry, path.clone(), if keeping { Place::Kept } else { Place::Cache }) {
        if !keeping {
            let _ = orbiters_pictures::fsx::delete_if_hash(&path, &id);
        }
        return Err(io(e));
    }
    let _ = s.trim.send(id);
    s.copies_rev.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

/// "Keep a copy of everything from my other devices here": planned once from the store in one pass (what is missing, oldest
/// first, and its whole size), planned again only when the others' indexes or the copies here changed (S03); the whole size
/// checked against the free space of where copies go before anything, and again before each item; paused, metered, off and
/// stopped respected (each within 100 ms, a transfer under way too); the pace held with cancellable waits; never deletes.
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
    // The plan: what is missing, oldest first, its whole size; made again when what it was made from changed.
    let mut plan: std::collections::VecDeque<(Id, u64)> = Default::default();
    let mut plan_bytes = 0u64;
    let mut planned_at: Option<(u64, u64)> = None;
    while !s.stopped() && on(&s) {
        if s.paused.load(Ordering::SeqCst) {
            s.wait(Duration::from_secs(1), &|| !s.paused.load(Ordering::SeqCst) || !on(&s));
            continue;
        }
        if failed_at.elapsed() >= Duration::from_secs(300) {
            failed.clear();
            failed_at = Instant::now();
            planned_at = None;
        }
        let revision = (s.store.locked().revision, s.copies_rev.load(Ordering::SeqCst));
        if planned_at != Some(revision) {
            let here = s.holder.index().ids();
            let kept = s.copies.kept_ids();
            let missing = s.store.locked().missing(&|id| here.contains(id) || kept.contains(id));
            plan_bytes = missing.iter().fold(0u64, |t, m| t.saturating_add(m.1));
            plan = missing.into_iter().collect();
            planned_at = Some(revision);
        }
        // The next not failed and not under way (taken in the same lock that registers it: S02).
        let mut next = None;
        while let Some((id, bytes)) = plan.pop_front() {
            if failed.contains(&id) {
                continue;
            }
            let mut ops = s.in_flight.locked();
            if ops.contains_key(&id) {
                continue;
            }
            ops.insert(id, Intent::Mirror);
            next = Some((id, bytes));
            break;
        }
        let Some((id, bytes)) = next else {
            let left = (plan.len() + failed.len()) as u32;
            set(if failed.is_empty() && plan.is_empty() { MirrorState::Done { items: copied, bytes: copied_bytes } } else { MirrorState::Waiting { left } });
            s.wait(Duration::from_secs(30), &|| !on(&s) || (s.store.locked().revision, s.copies_rev.load(Ordering::SeqCst)) != revision);
            continue;
        };
        let release = |s: &Shared| {
            s.in_flight.locked().remove(&id);
        };
        let root = match place::safe_dir(&s.dirs.documents, &[FROM_MY_DEVICES]) {
            Ok(r) => r,
            Err(_) => {
                release(&s);
                set(MirrorState::SizeUnknown);
                s.wait(Duration::from_secs(60), &|| !on(&s));
                continue;
            }
        };
        let busy = *s.reserved.locked();
        match mirror::preflight(plan_bytes.saturating_add(busy), (s.free)(&root), orbiters_link::DISK_MARGIN) {
            mirror::Preflight::Fits => {}
            mirror::Preflight::Unknown => {
                release(&s);
                set(MirrorState::SizeUnknown);
                s.wait(Duration::from_secs(60), &|| !on(&s));
                continue;
            }
            mirror::Preflight::NoRoom { needed, free } => {
                release(&s);
                set(MirrorState::NoRoom { needed, free });
                s.wait(Duration::from_secs(60), &|| !on(&s));
                continue;
            }
        }
        if orbiters_link::NetworkCost::metered(&crate::device_link::SystemCost) {
            release(&s);
            set(MirrorState::Metered);
            s.wait(Duration::from_secs(60), &|| !on(&s));
            continue;
        }
        set(MirrorState::Copying { items: copied, of: copied + 1 + plan.len() as u32, bytes: copied_bytes, of_bytes: copied_bytes.saturating_add(plan_bytes) });
        {
            let mut view = s.view.locked();
            view.fetching.retain(|f| f.id != hex(&id));
            view.fetching.push(Fetching { id: hex(&id), done: 0, total: bytes, failed: None, keep: true });
        }
        let started = Instant::now();
        let r = fetch_one(&s, id);
        release(&s);
        plan_bytes = plan_bytes.saturating_sub(bytes);
        match r {
            Ok(()) => {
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

pub use orbiters_pictures::thumbnails::AppThumbs;

/// Fills in "who was there" for the scan's `entries` that have an instance and no one yet: from `known` (this worker's
/// answers, by instance and the photo's own time), else from what the index said of the same picture at the same place and
/// time (`before`), else asked of the recorders (`ask`; `None`: none can be read, nothing kept), at most
/// [`PEOPLE_ASKED`] a scan. Batch 1215: the answers were all dropped past [`PEOPLE_KEPT`], so with more photos than that
/// the scans went round from the first again and the last ones were never asked, and answers the index had were lost at
/// a restart; now `known` keeps only this scan's photos and, past the cap, gives up first what the index keeps.
fn who_was_there(
    entries: &mut [(orbiters_pictures::Entry, PathBuf)],
    known: &mut HashMap<(String, u64), Vec<String>>,
    before: &dyn Fn(&Id) -> Option<orbiters_pictures::Entry>,
    ask: &mut dyn FnMut(&str, u64) -> Option<Vec<String>>,
    stopped: &dyn Fn() -> bool,
) {
    let mut asked = 0;
    let mut readable = true;
    let mut here: HashSet<(String, u64)> = HashSet::new();
    for (e, _) in entries.iter_mut() {
        if stopped() {
            return;
        }
        if !e.people.is_empty() {
            continue;
        }
        let Some(instance) = e.instance.as_ref() else { continue };
        let key = (format!("{}:{instance}", e.world_id), e.taken);
        if let Some(people) = known.get(&key) {
            e.people = people.clone();
            here.insert(key);
            continue;
        }
        if let Some(had) = before(&e.id).filter(|b| b.world_id == e.world_id && b.instance == e.instance && b.taken == e.taken && !b.people.is_empty()) {
            e.people = had.people.clone();
            known.insert(key.clone(), had.people);
            here.insert(key);
            continue;
        }
        if !readable || asked >= PEOPLE_ASKED {
            continue;
        }
        asked += 1;
        match ask(&key.0, key.1) {
            Some(people) => {
                e.people = people.clone();
                known.insert(key.clone(), people);
                here.insert(key);
            }
            None => readable = false,
        }
    }
    known.retain(|k, _| here.contains(k));
    let mut excess = known.len().saturating_sub(PEOPLE_KEPT);
    if excess > 0 {
        known.retain(|_, people| {
            let gone = excess > 0 && !people.is_empty();
            excess -= usize::from(gone);
            !gone
        });
        known.retain(|_, _| {
            let gone = excess > 0;
            excess -= usize::from(gone);
            !gone
        });
    }
}

/// What the app scans: the pictures and captures Photos & captures lists on this computer (tests give their own).
#[cfg_attr(test, allow(dead_code))]
pub fn app_scan() -> Scan {
    Arc::new(|| {
        let settings = orbiters_core::settings::Settings::load();
        let server = if settings.development { orbiters_core::account::Server::Development } else { orbiters_core::account::Server::Production };
        // A recording the app or the computer stopped mid-way is still published here as the gallery's listing does
        // (REC-06), before the list of complete videos is read.
        crate::controller::video_rec::recover_interrupted(&settings.video.dir);
        let mut files = found_of(crate::controller::shares::picture_entries(&settings.sessions_dir, server, &settings.picture_folders));
        // Listing the gallery normally samples the head, middle and tail of each
        // video and can decode posters. Only stat files on the first pass.
        if let Ok(dir) = std::fs::read_dir(&settings.video.dir) {
            for file in dir.flatten() {
                let path = file.path();
                if !orbiters_video::is_finished_video(&path) { continue; }
                let Ok(meta) = file.metadata() else { continue };
                if !meta.is_file() { continue; }
                let taken = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                let world_name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                files.push(Found { path, kind: Kind::Video, taken, world_name, world_id: String::new(), instance: None, people: Vec::new(), dims: None });
            }
        }
        files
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
                Local::Video { path, .. } => (path.clone(), Kind::Video),
            };
            // The words of a picture whose world is not known are not a name: each device says them in its own language.
            let unnamed = [orbiters_i18n::tr("Pictures without a world"), orbiters_i18n::tr("Unnamed world")].contains(&e.world_name.as_str());
            let world_name = if unnamed { String::new() } else { e.world_name };
            Some(Found { path, kind, taken: e.taken, world_id: e.world_id, world_name, instance: e.instance, people: e.people, dims: e.size })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_video_larger_than_the_cache_is_still_temporary() {
        use super::{keep_on_open, Kind, COPIES_CAP};
        assert!(!keep_on_open(Kind::Video, COPIES_CAP + 1));
        assert!(keep_on_open(Kind::Picture, COPIES_CAP + 1));
        assert!(keep_on_open(Kind::Capture, 1));
    }

    #[test]
    fn videos_wait_for_vrchat_even_for_fingerprints_and_gallery_posters() {
        let code = include_str!("device_pictures.rs").split("pub fn app_scan()").nth(1).unwrap().split("pub fn found_of").next().unwrap();
        assert!(!code.contains("local_entries_with_folders_and_videos"));
        assert!(!code.contains("scan_videos("));
    }

    /// Batch 1214: one failed read of a device's index (a slow answer on a busy computer) waited a minute before the next;
    /// now 5 s, doubling to the minute for a device that keeps failing.
    #[test]
    fn a_failed_index_read_is_tried_again_soon_then_less_often() {
        use orbiters_pictures::client::ClientError;
        let again: Vec<u64> = (1..=7).map(|n| super::read_again_in(&ClientError::Offline, n)).collect();
        assert_eq!(again, [5, 10, 20, 40, 60, 60, 60]);
        assert_eq!(super::read_again_in(&ClientError::NotYet, 9), 5);
    }

    use super::*;

    /// Batch 1215: the synchronization's scan lists this computer's pictures and captures as the gallery does, in the same
    /// order, and includes the video in the full scan.
    #[test]
    fn the_synchronization_s_scan_lists_the_gallery_s_pictures_and_videos() {
        use crate::controller::shares;
        // Its scans' news are this test's own: from a thread that never listened they were everyone's, and woke the page of a
        // gallery test beside it that checks "no frame" (batch 1214, `gallery_folders`' revision test, twice in a day).
        crate::worlds::news::listener();
        let dir = std::env::temp_dir().join(format!("orbiters-sync-scan-{}", uuid::Uuid::new_v4().simple()));
        let (pics, videos, sessions) = (dir.join("pics"), dir.join("videos"), dir.join("sessions"));
        for d in [&pics, &videos, &sessions] {
            std::fs::create_dir_all(d).unwrap();
        }
        for n in 1..=3u8 {
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, 4, 4);
            encoder.set_color(png::ColorType::Rgba);
            encoder.write_header().unwrap().write_image_data(&[n; 64]).unwrap();
            std::fs::write(pics.join(format!("VRChat_2026-12-0{n}_19-00-00.000_1920x1080.png")), bytes).unwrap();
        }
        std::fs::write(videos.join("VRChat 2026-12-02 20-00-00.mp4"), vec![0u8; 4096]).unwrap();
        let server = orbiters_core::account::Server::Production;
        let folders = std::slice::from_ref(&pics);
        // The pictures' index is filled by a walk on a thread (the gallery's own): its three are waited for. Only this
        // test's folder is compared (the index is the process's, other tests' pictures may be in it).
        let listed = |f: Vec<Found>| f.into_iter().filter(|f| f.path.starts_with(&pics)).map(|f| (f.path, f.taken, f.world_id, f.instance)).collect::<Vec<_>>();
        let started = Instant::now();
        // (A test beside this one that lists its own folders takes these out of the index for a moment: both are read again then.)
        let (pictures, all) = loop {
            crate::worlds::rescan_pictures(folders);
            let pictures = shares::picture_entries(&sessions, server, folders);
            let all = shares::local_entries_with_folders_and_videos(&sessions, server, folders, &videos);
            if [&pictures, &all].iter().all(|l| listed(found_of((*l).clone())).len() == 3) || started.elapsed() > Duration::from_secs(30) {
                break (pictures, all);
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(listed(found_of(pictures.clone())).len(), 3);
        assert!(found_of(all.clone()).iter().any(|e| e.path.starts_with(&videos)), "the device index includes the video");
        assert!(all.iter().any(|e| matches!(e.local, Some(shares::Local::Video { .. }))), "the gallery lists the video");
        assert!(pictures.iter().all(|e| !matches!(e.local, Some(shares::Local::Video { .. }))), "the pictures-only helper still excludes videos");
        assert_eq!(listed(found_of(pictures)), listed(found_of(all)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Batch 1215 (round 2, N1): with 2,400 photos of distinct instants, "who was there" reaches every one of them within
    /// eight scans of 300 questions and then stays put: no photo asked twice, none losing its answer, none changing again
    /// (all the answers were dropped past 2,000 before: the scans went round from the first and the last 300 never got
    /// one). After a restart (nothing in memory) the index's answers are kept and nothing is asked again.
    #[test]
    fn who_was_there_reaches_the_last_photos_of_a_large_library_and_stays_put() {
        let entry = |n: u64| orbiters_pictures::Entry {
            id: { let mut id = [0u8; 32]; id[..8].copy_from_slice(&n.to_le_bytes()); id },
            kind: Kind::Picture,
            name: format!("VRChat_{n}.png"),
            taken: 1_790_000_000 + n,
            world_id: "wrld_00000000-0000-4000-8000-000000000001".into(),
            world_name: "Made-up".into(),
            instance: Some(format!("{}~region(eu)", n % 9)),
            people: Vec::new(),
            bytes: 1000,
            dims: None,
            duration_s: 0, thumb: None,
        };
        let scan = || (0..2400u64).map(|n| (entry(n), PathBuf::from(format!("C:/p/{n}.png")))).collect::<Vec<_>>();
        // A third of the instants had no one recorded (confirmed empty).
        let answer = |location: &str, taken: u64| if taken % 3 == 0 { Vec::new() } else { vec![format!("Kite {location} {taken}")] };
        let mut index: HashMap<Id, orbiters_pictures::Entry> = HashMap::new();
        let mut known = HashMap::new();
        let mut asked: HashMap<(String, u64), usize> = HashMap::new();
        let mut revisions = Vec::new();
        for pass in 0..16 {
            let mut entries = scan();
            let before = |id: &Id| index.get(id).cloned();
            let mut ask = |location: &str, taken: u64| {
                *asked.entry((location.to_string(), taken)).or_default() += 1;
                Some(answer(location, taken))
            };
            who_was_there(&mut entries, &mut known, &before, &mut ask, &|| false);
            let changed = entries.iter().filter(|(e, _)| index.get(&e.id) != Some(e)).count();
            revisions.push(changed);
            index = entries.into_iter().map(|(e, _)| (e.id, e)).collect();
            assert!(known.len() <= PEOPLE_KEPT, "pass {pass}: {} kept in memory", known.len());
        }
        assert_eq!(asked.len(), 2400, "every photo's instant asked");
        assert!(asked.values().all(|n| *n == 1), "none asked twice: {:?}", asked.values().max());
        assert!(revisions[8..].iter().all(|c| *c == 0), "stable after eight scans: {revisions:?}");
        for (id, e) in &index {
            let n = u64::from_le_bytes(id[..8].try_into().unwrap());
            assert_eq!(e.people, answer(&format!("{}:{}", e.world_id, e.instance.as_deref().unwrap()), e.taken), "photo {n}");
        }
        // A restart: nothing in memory, the index as it was. Every photo keeps its answer; only the confirmed-empty
        // instants (which the index cannot tell from never asked) are asked again, within the scan's 300.
        let mut known = HashMap::new();
        let mut again = 0;
        let mut entries = scan();
        let before = |id: &Id| index.get(id).cloned();
        who_was_there(&mut entries, &mut known, &before, &mut |l, t| { again += 1; Some(answer(l, t)) }, &|| false);
        assert!(entries.iter().all(|(e, _)| index.get(&e.id) == Some(e)), "nothing lost at a restart");
        assert_eq!(again, PEOPLE_ASKED);
        // No recorder readable: nothing is kept as an answer, and it stops asking at once.
        let mut known = HashMap::new();
        let mut tries = 0;
        let mut entries = scan();
        who_was_there(&mut entries, &mut known, &|_| None, &mut |_, _| { tries += 1; None }, &|| false);
        assert_eq!((tries, known.len()), (1, 0));
    }

    fn capture(dir: &Path, frames: u64, keyframes: u64, depth: u64) {
        use orbiters_core::contracts::manifest as m;
        std::fs::create_dir_all(dir.join(m::KEYFRAMES_DIR)).unwrap();
        std::fs::create_dir_all(dir.join(m::DEPTH_DIR)).unwrap();
        let manifest = serde_json::json!({ "format": m::MANIFEST_FORMAT, "version": 1, "stats": { "frames": frames, "keyframes": keyframes, "depth_frames": depth } });
        std::fs::write(dir.join(m::MANIFEST_FILE), manifest.to_string()).unwrap();
        std::fs::write(dir.join(m::FRAMES_FILE), vec![0u8; frames as usize * orbiters_core::contracts::frame_record::RECORD_SIZE]).unwrap();
        for i in 0..keyframes {
            std::fs::write(dir.join(m::KEYFRAMES_DIR).join(orbiters_core::bundle::keyframe_file(i as i32)), b"k").unwrap();
        }
        for i in 0..depth {
            std::fs::write(dir.join(m::DEPTH_DIR).join(orbiters_core::bundle::depth_file(i as i32)), b"d").unwrap();
        }
    }

    /// B06/B04: a capture is valid only with the parts its loaders need, and with nothing its readers would read whole
    /// beyond their bounds.
    #[test]
    fn a_capture_is_valid_only_whole_and_within_its_readers_bounds() {
        use orbiters_core::contracts::manifest as m;
        let root = orbiters_core::paths::local_data_root().join(format!("valid-capture-{}", std::process::id()));
        let dir = root.join("whole");
        capture(&dir, 3, 2, 1);
        assert!(valid_capture(&dir));
        // A keyframe it says it has is missing; frames.bin shorter than its frames; a depth frame missing.
        let missing = root.join("missing");
        capture(&missing, 3, 2, 1);
        std::fs::remove_file(missing.join(m::KEYFRAMES_DIR).join(orbiters_core::bundle::keyframe_file(1))).unwrap();
        assert!(!valid_capture(&missing));
        let short = root.join("short");
        capture(&short, 3, 2, 1);
        std::fs::write(short.join(m::FRAMES_FILE), b"x").unwrap();
        assert!(!valid_capture(&short));
        // Another format; a description over 1 MB; a picture whose header says more pixels than its reader takes.
        let other = root.join("other");
        capture(&other, 1, 0, 0);
        std::fs::write(other.join(m::MANIFEST_FILE), r#"{"format":"something else"}"#).unwrap();
        assert!(!valid_capture(&other));
        let big = root.join("big");
        capture(&big, 1, 0, 0);
        let mut text = std::fs::read_to_string(big.join(m::MANIFEST_FILE)).unwrap();
        text.insert_str(text.len() - 1, &format!(",\"notes\":\"{}\"", "n".repeat(2 << 20)));
        std::fs::write(big.join(m::MANIFEST_FILE), text).unwrap();
        assert!(!valid_capture(&big));
        let thumb = root.join("thumb");
        capture(&thumb, 1, 0, 0);
        let mut head = b"qoif".to_vec();
        head.extend_from_slice(&60_000u32.to_be_bytes());
        head.extend_from_slice(&60_000u32.to_be_bytes());
        head.extend_from_slice(&[4, 0]);
        std::fs::write(thumb.join(m::THUMBNAIL_FILE), head).unwrap();
        assert!(!valid_capture(&thumb));
        // Kept as its 3D view only: valid with its reconstruction, not without.
        let view = root.join("view");
        capture(&view, 1, 0, 0);
        std::fs::remove_dir_all(view.join(m::KEYFRAMES_DIR)).unwrap();
        assert!(!valid_capture(&view));
        let report = orbiters_core::reconstruction::result_dir(&view);
        std::fs::create_dir_all(&report).unwrap();
        std::fs::write(report.join(orbiters_core::reconstruction::REPORT_FILE), b"{}").unwrap();
        assert!(valid_capture(&view));
        let _ = std::fs::remove_dir_all(&root);
    }
}
