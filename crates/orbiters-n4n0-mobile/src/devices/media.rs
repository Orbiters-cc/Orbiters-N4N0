//! The photos and videos of the member's computers on a phone, over the direct link ([`super::direct`]): one list, the newest
//! first, thumbnails for what is on screen, an original fetched to look at it or to keep it.
//!
//! The list may hold thousands: only its order is in memory (an id, a time and who has it); an entry is read from the sealed
//! store when its row shows ([`Media::page`]). A thumbnail is fetched for what is on screen now and for nothing that scrolled
//! past. What was opened is in the app's cache under a cap, the least recently seen going first; what the person keeps is in
//! their own folder and is never removed here.
//!
//! A transfer that is cut waits and goes on from the byte it had, for as long as the person looks at the item or asked to
//! keep it; meanwhile the item says why it waits. Everything is checked against its fingerprint before it shows.

use super::clean_name;
use orbiters_core::locks::{Locked as _, RwLocked as _, Waits as _};
use orbiters_link::{Background, FetchReason, PeerPath};
use orbiters_pictures::client::{self, Arrived, ClientError};
use orbiters_pictures::db::Db;
use orbiters_pictures::place::{self, Copies, Place, Thumbs};
use orbiters_pictures::remote::{Line, RemoteStore};
use orbiters_pictures::tiles::until;
use orbiters_pictures::{Entry, Id, Kind};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

type Key = [u8; 32];

/// Thumbnails fetched at once: a computer serves two files at a time.
const THUMB_WORKERS: usize = 2;
/// A thumbnail that did not come is asked for again after this long, while it is on screen.
const THUMB_AGAIN: Duration = Duration::from_secs(30);
/// Nothing came for this long: the item says who it waits for, no longer how much came.
const STALLED: Duration = Duration::from_secs(4);
/// How often an item under way says how much came.
const PROGRESS_EVERY: Duration = Duration::from_millis(300);
/// The rows one call gives at most.
const PAGE_MOST: usize = 200;
/// What a cut transfer left is kept this long for the next try.
const PARTIAL_AGE: Duration = Duration::from_secs(3 * 24 * 3600);

/// What the phone gives to media, at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Thumbnails.
    pub thumbs: u64,
    /// What was opened and not kept, transfers cut on the way included.
    pub opened: u64,
    /// An original over this is asked about before it is fetched.
    pub ask: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { thumbs: 200 << 20, opened: 1 << 30, ask: 200_000_000 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kinds {
    #[default]
    All,
    Photos,
    Videos,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum From {
    #[default]
    Anywhere,
    /// Kept on this phone.
    Kept,
    /// A computer, by its id.
    Computer(String),
}

/// What the list shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub kinds: Kinds,
    pub from: From,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ItemState {
    /// On a computer.
    #[default]
    There,
    /// Large, or on mobile data: fetched once the person says so.
    Question(String),
    Fetching {
        done: u64,
        total: u64,
    },
    /// Cut, or not begun: it goes on by itself. Why it waits.
    Waiting {
        done: u64,
        total: u64,
        why: String,
    },
    /// Why it did not come. It is tried again when the person says so.
    Failed(String),
    /// Whole on this phone, at this path.
    Here {
        path: String,
        kept: bool,
    },
}

/// A photo or a video, as a row or the viewer shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// Its id (hex).
    pub id: String,
    pub video: bool,
    pub name: String,
    pub world: String,
    /// Unix seconds.
    pub taken: u64,
    pub bytes: u64,
    /// A video's length in seconds; 0: not known.
    pub seconds: u32,
    /// Width and height, when known.
    pub size: Option<(u32, u32)>,
    /// The computers that have it.
    pub computers: Vec<String>,
    /// One of them is connected now.
    pub reachable: bool,
    /// The thumbnail's file, once here.
    pub thumb: Option<String>,
    pub state: ItemState,
}

/// One of the member's other devices and how it is reached.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Computer {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// "Connected", or why not.
    pub line: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Another number when the list's order or length changed: rows are read again.
    pub list: u64,
    /// Another number when a thumbnail came or an item's state changed: rows on screen are read again.
    pub tick: u64,
    pub photos: usize,
    pub videos: usize,
    pub kept: usize,
    pub computers: Vec<Computer>,
    /// A computer's list is being read.
    pub reading: bool,
    /// A computer has more than the phone keeps the list of.
    pub truncated: bool,
}

/// The space media takes on the phone, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Storage {
    pub thumbs: u64,
    pub opened: u64,
    pub kept: u64,
    pub kept_count: usize,
}

/// What the media needs of the phone.
pub struct Phone {
    /// The network costs money now.
    pub metered: Box<dyn Fn() -> bool + Send + Sync>,
    pub free: Box<dyn Fn(&Path) -> Option<u64> + Send + Sync>,
    /// Something shown changed.
    pub changed: Box<dyn Fn() + Send + Sync>,
}

pub struct Dirs {
    /// The system may empty it: the list, thumbnails, what was opened.
    pub cache: PathBuf,
    /// The person's own.
    pub kept: PathBuf,
    /// The app's own, which stays: which files here are which items.
    pub ledger: PathBuf,
}

/// How an original comes, over all its tries: a computer that went away is said to be waited for until bytes come again, not
/// between two tries alone.
struct Flow {
    done: u64,
    grew: Instant,
    waits: bool,
    /// When it was last said, and whether as waiting.
    said: Option<(Instant, bool)>,
}

impl Flow {
    /// `done` bytes are here: whether it is time to say so.
    fn due(&mut self, done: u64, now: Instant) -> bool {
        if done > self.done {
            (self.grew, self.waits) = (now, false);
        } else if now.duration_since(self.grew) >= STALLED {
            self.waits = true;
        }
        self.done = done;
        let due = self.said.is_none_or(|(at, waits)| waits != self.waits || now.duration_since(at) >= PROGRESS_EVERY);
        if due {
            self.said = Some((now, self.waits));
        }
        due
    }
}

struct Job {
    entry: Entry,
    holders: Vec<Key>,
    /// The person asked to keep it: it goes on when they look at something else.
    keep: AtomicBool,
    /// They said yes to its size, and to mobile data.
    sure: bool,
    cancel: AtomicBool,
}

#[derive(Default)]
struct Work {
    /// On screen now.
    visible: Vec<Id>,
    /// Their thumbnails to fetch.
    queue: VecDeque<Id>,
    /// Asked of the computers all at once already.
    prepared: bool,
    busy: HashSet<Id>,
    failed: HashMap<Id, Instant>,
    jobs: HashMap<Id, Arc<Job>>,
    states: HashMap<Id, ItemState>,
    /// The one the person looks at.
    viewing: Option<Id>,
    stop: bool,
}

/// The list as it is in order now.
#[derive(Default)]
struct Order {
    lines: Vec<Line>,
    kept: HashSet<Id>,
}

struct Inner {
    remote: Arc<Mutex<RemoteStore>>,
    ledger: Arc<Db>,
    copies: Copies,
    thumbs: Thumbs,
    dirs: Dirs,
    limits: Limits,
    phone: Phone,
    link: Mutex<Option<Arc<Background>>>,
    /// Counts the links given: a transfer of an earlier one stops.
    linked: AtomicU64,
    computers: RwLock<Vec<Computer>>,
    order: RwLock<Arc<Order>>,
    shown: Mutex<Option<(Filter, u64, Arc<Vec<u32>>)>>,
    list: AtomicU64,
    tick: AtomicU64,
    reading: AtomicBool,
    truncated: AtomicBool,
    work: Mutex<Work>,
    wake: Condvar,
    /// One item is kept at a time.
    keeping: Mutex<()>,
    /// The caches are trimmed by one thread at a time.
    trimming: Mutex<()>,
    gone: AtomicBool,
}

/// The member's media on this phone. It outlives the link: with none, the list and what is here still show.
pub struct Media(Arc<Inner>);

impl Drop for Media {
    fn drop(&mut self) {
        self.0.gone.store(true, Ordering::SeqCst);
        let mut w = self.0.work();
        w.stop = true;
        for j in w.jobs.values() {
            j.cancel.store(true, Ordering::SeqCst);
        }
        drop(w);
        self.0.wake.notify_all();
    }
}

fn hex(id: &Id) -> String {
    orbiters_pictures::hex(id)
}

fn size_words(bytes: u64) -> String {
    match bytes {
        0..=999_999 => format!("{} KB", (bytes / 1000).max(1)),
        1_000_000..=999_999_999 => format!("{} MB", bytes.div_ceil(1_000_000)),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// Why an original did not come, when waiting does not help.
fn failure(e: &ClientError) -> Option<String> {
    Some(match e {
        ClientError::NotDirect | ClientError::Offline | ClientError::NotYet | ClientError::Busy | ClientError::Metered => return None,
        ClientError::Gone => "It was deleted on the computer".into(),
        ClientError::Older => "N4N0 on that computer is too old to send it. Update it there".into(),
        ClientError::NoSpace { .. } => "Not enough free space on this phone".into(),
        ClientError::Malformed(_) => "What came was damaged, so it was thrown away".into(),
        ClientError::Io(_) => "This phone could not write it".into(),
    })
}

fn files_in(dir: &Path) -> Vec<(PathBuf, std::fs::Metadata)> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((e.path(), std::fs::symlink_metadata(e.path()).ok()?))).filter(|(_, m)| m.is_file()).collect()
}

impl Media {
    /// The media of the account whose device key is `key`. `others`: the member's other devices.
    pub fn open(dirs: Dirs, key: &Key, others: &[Key], limits: Limits, phone: Phone) -> std::io::Result<Media> {
        for d in [&dirs.cache, &dirs.kept, &dirs.ledger, &dirs.cache.join("thumbs"), &dirs.cache.join("opened"), &dirs.cache.join("blobs")] {
            std::fs::create_dir_all(d)?;
        }
        let list = Arc::new(Db::open(&dirs.cache.join("list.db"), &blake3::derive_key("orbiters-n4n0-mobile 2026-12-24 media list", key))?);
        let ledger = Arc::new(Db::open(&dirs.ledger.join("media.db"), &blake3::derive_key("orbiters-n4n0-mobile 2026-12-24 media ledger", key))?);
        place::Staging::clean_abandoned(&ledger);
        // A finished blob is moved to its place at once: one still here is from a run that ended in between.
        for (p, _) in files_in(&dirs.cache.join("blobs")) {
            let _ = std::fs::remove_file(p);
        }
        for (p, m) in files_in(&dirs.cache.join("blobs").join("partial")) {
            if m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > PARTIAL_AGE) {
                let _ = std::fs::remove_file(p);
            }
        }
        let copies = Copies::new(ledger.clone());
        // An update moves the app's folders on an iPhone: the same files, under another path.
        copies.relocate(&|c| {
            let tail = |under: &str| {
                let mut parts: Vec<_> = c.path.components().rev().take_while(|p| p.as_os_str() != under).collect();
                parts.reverse();
                parts.into_iter().collect::<PathBuf>()
            };
            Some(match c.place {
                Place::Kept => dirs.kept.join(KEPT).join(tail(KEPT)),
                Place::Cache => dirs.cache.join("opened").join(tail("opened")),
            })
        });
        let thumbs = Thumbs::new(list.clone(), &dirs.cache.join("thumbs"), limits.thumbs);
        let inner = Arc::new(Inner {
            remote: Arc::new(Mutex::new(RemoteStore::open(list, others))),
            ledger,
            copies,
            thumbs,
            dirs,
            limits,
            phone,
            link: Mutex::new(None),
            linked: AtomicU64::new(0),
            computers: RwLock::default(),
            order: RwLock::default(),
            shown: Mutex::new(None),
            list: AtomicU64::new(1),
            tick: AtomicU64::new(1),
            reading: AtomicBool::new(false),
            truncated: AtomicBool::new(false),
            work: Mutex::default(),
            wake: Condvar::new(),
            keeping: Mutex::new(()),
            trimming: Mutex::new(()),
            gone: AtomicBool::new(false),
        });
        inner.arrange();
        for n in 0..THUMB_WORKERS {
            let i = inner.clone();
            std::thread::Builder::new().name(format!("media-thumb-{n}")).spawn(move || i.thumbnails())?;
        }
        Ok(Media(inner))
    }

    /// The link runs, or stopped (the app left the screen): what was being fetched waits for the next one.
    pub fn set_link(&self, link: Option<Arc<Background>>) {
        *self.0.link.locked() = link;
        self.0.linked.fetch_add(1, Ordering::SeqCst);
        self.seed();
    }

    /// The other devices now: one that is no longer the member's is forgotten, and so is its list.
    pub fn set_others(&self, others: &[Key]) {
        let gone = {
            let mut r = self.0.remote.locked();
            let before = r.revision;
            r.forget_others(others);
            r.revision != before
        };
        if gone {
            self.0.arrange();
        }
    }

    pub fn set_computers(&self, computers: Vec<Computer>) {
        let better = {
            let mut c = self.0.computers.write_locked();
            if *c == computers {
                return;
            }
            let better = computers.iter().any(|n| n.connected && !c.iter().any(|o| o.id == n.id && o.connected));
            *c = computers;
            better
        };
        if better {
            self.0.work().failed.clear();
            self.seed();
        }
        self.0.changed();
    }

    /// The other devices' lists, for the reader of them.
    pub fn remote(&self) -> Arc<Mutex<RemoteStore>> {
        self.0.remote.clone()
    }

    pub fn set_reading(&self, on: bool) {
        self.0.reading.store(on, Ordering::SeqCst);
        if !on {
            self.0.arrange();
        }
        self.0.changed();
    }

    pub fn is_reading(&self) -> bool {
        self.0.reading.load(Ordering::SeqCst)
    }

    pub fn summary(&self) -> Summary {
        let o = self.0.order.read_locked().clone();
        let videos = o.lines.iter().filter(|l| l.kind == Kind::Video).count();
        Summary {
            list: self.0.list.load(Ordering::SeqCst),
            tick: self.0.tick.load(Ordering::SeqCst),
            photos: o.lines.len() - videos,
            videos,
            kept: o.kept.len(),
            computers: self.0.computers.read_locked().clone(),
            reading: self.is_reading(),
            truncated: self.0.truncated.load(Ordering::SeqCst),
        }
    }

    /// How many rows `filter` shows.
    pub fn count(&self, filter: &Filter) -> usize {
        self.0.shown(filter).1.len()
    }

    /// The rows from `offset`, `count` at most ([`PAGE_MOST`]).
    pub fn page(&self, filter: &Filter, offset: usize, count: usize) -> Vec<Item> {
        let (order, shown) = self.0.shown(filter);
        shown.iter().skip(offset).take(count.min(PAGE_MOST)).filter_map(|n| self.0.item(order.lines.get(*n as usize)?)).collect()
    }

    /// Where `id` is in `filter`'s rows.
    pub fn index_of(&self, filter: &Filter, id: &str) -> Option<usize> {
        let id = orbiters_pictures::from_hex(id)?;
        let (order, shown) = self.0.shown(filter);
        shown.iter().position(|n| order.lines.get(*n as usize).is_some_and(|l| l.id == id))
    }

    /// These rows are on screen (all of them, each time): their thumbnails are fetched, and no others.
    pub fn visible(&self, ids: &[String]) {
        let ids: Vec<Id> = ids.iter().filter_map(|h| orbiters_pictures::from_hex(h)).take(PAGE_MOST).collect();
        {
            let mut w = self.0.work();
            if w.visible == ids {
                return;
            }
            w.visible = ids;
        }
        self.seed();
    }

    fn seed(&self) {
        self.0.seed();
    }

    /// The person looks at this item: it is fetched if it is not here, before anything else that is only looked at.
    pub fn open_item(&self, id: &str, sure: bool) {
        self.0.start(id, false, sure);
    }

    /// The person looks at nothing now: what was fetched only for that stops (and goes on from there next time).
    pub fn close_item(&self) {
        let mut w = self.0.work();
        w.viewing = None;
        w.stop_looking(None);
    }

    /// Kept in the person's folder: fetched first if it is not here, whatever they look at meanwhile.
    pub fn keep(&self, id: &str, sure: bool) {
        self.0.start(id, true, sure);
    }

    /// Stops fetching `id`.
    pub fn cancel(&self, id: &str) {
        let Some(id) = orbiters_pictures::from_hex(id) else { return };
        if let Some(j) = self.0.work().jobs.get(&id) {
            j.cancel.store(true, Ordering::SeqCst);
        }
        self.0.wake.notify_all();
    }

    pub fn storage(&self) -> Storage {
        let mut kept = (0, 0);
        self.0.copies.for_each(&mut |c| {
            if c.place == Place::Kept {
                kept = (kept.0 + std::fs::symlink_metadata(&c.path).map_or(0, |m| m.len()), kept.1 + 1);
            }
        });
        Storage { thumbs: self.0.thumbs.bytes(), opened: self.0.copies.cache_bytes() + self.0.partial().iter().map(|p| p.1).sum::<u64>(), kept: kept.0, kept_count: kept.1 }
    }

    /// Frees what the phone can fetch again: thumbnails and what was opened. What the person kept stays.
    pub fn clear(&self) {
        let i = self.0.clone();
        let _ = std::thread::Builder::new().name("media-clear".into()).spawn(move || {
            i.thumbs.clear();
            i.trim(0, 0);
            i.arrange();
            i.seed();
        });
    }
}

const KEPT: &str = "From my devices";

impl Work {
    /// What is fetched only to be looked at stops, but `except`.
    fn stop_looking(&mut self, except: Option<&Id>) {
        for (id, j) in &self.jobs {
            if Some(id) != except && !j.keep.load(Ordering::SeqCst) {
                j.cancel.store(true, Ordering::SeqCst);
            }
        }
    }
}

impl Inner {
    fn work(&self) -> MutexGuard<'_, Work> {
        self.work.locked()
    }

    fn changed(&self) {
        self.tick.fetch_add(1, Ordering::SeqCst);
        if !self.gone.load(Ordering::SeqCst) {
            (self.phone.changed)();
        }
    }

    fn computer(&self, k: &Key) -> Option<Computer> {
        let id = orbiters_sync::DeviceId::from_bytes(*k).to_string();
        self.computers.read_locked().iter().find(|c| c.id == id).cloned()
    }

    /// The link and which of `holders` it reaches directly now.
    fn reached(&self, holders: &[Key]) -> Option<(Arc<Background>, u64, Vec<Key>)> {
        let n = self.linked.load(Ordering::SeqCst);
        let bg = self.link.locked().clone()?;
        let status = bg.status().borrow().clone();
        let direct: Vec<Key> = holders.iter().filter(|h| client::device_id(h).is_some_and(|d| matches!(status.peers.get(&d), Some(PeerPath::Direct { .. })))).copied().collect();
        (!direct.is_empty()).then_some((bg, n, direct))
    }

    // ---- The list -----------------------------------------------------------------------------------------------------------

    /// The order made again: the computers' photos and videos, and those here whose computer no longer has them.
    fn arrange(&self) {
        let (mut lines, truncated) = {
            let r = self.remote.locked();
            (r.lines(), r.truncated())
        };
        self.truncated.store(truncated, Ordering::SeqCst);
        // 3D captures are not shown on a phone yet.
        lines.retain(|l| l.kind != Kind::Capture);
        let known: HashSet<Id> = lines.iter().map(|l| l.id).collect();
        let mut kept = HashSet::new();
        let mut more = false;
        self.copies.for_each(&mut |c| {
            if c.place == Place::Kept {
                kept.insert(c.entry.id);
            }
            if !known.contains(&c.entry.id) {
                more = true;
                lines.push(Line { id: c.entry.id, kind: c.entry.kind, taken: c.entry.taken, holders: Vec::new() });
            }
        });
        if more {
            lines.sort_by(|a, b| b.taken.cmp(&a.taken).then_with(|| a.id.cmp(&b.id)));
        }
        let mut o = self.order.write_locked();
        if o.lines == lines && o.kept == kept {
            return;
        }
        *o = Arc::new(Order { lines, kept });
        self.list.fetch_add(1, Ordering::SeqCst);
        drop(o);
        self.changed();
    }

    fn shown(&self, filter: &Filter) -> (Arc<Order>, Arc<Vec<u32>>) {
        let (order, list) = {
            let o = self.order.read_locked();
            (o.clone(), self.list.load(Ordering::SeqCst))
        };
        let mut last = self.shown.locked();
        if let Some((f, l, rows)) = last.as_ref() {
            if f == filter && *l == list {
                return (order, rows.clone());
            }
        }
        let computer = match &filter.from {
            From::Computer(id) => id.parse::<orbiters_sync::DeviceId>().ok().map(|d| *d.as_bytes()),
            _ => None,
        };
        let rows: Arc<Vec<u32>> = Arc::new(
            order
                .lines
                .iter()
                .enumerate()
                .filter(|(_, l)| match filter.kinds {
                    Kinds::All => true,
                    Kinds::Photos => l.kind == Kind::Picture,
                    Kinds::Videos => l.kind == Kind::Video,
                })
                .filter(|(_, l)| match &filter.from {
                    From::Anywhere => true,
                    From::Kept => order.kept.contains(&l.id),
                    From::Computer(_) => computer.is_some_and(|c| l.holders.contains(&c)),
                })
                .map(|(n, _)| n as u32)
                .collect(),
        );
        *last = Some((filter.clone(), list, rows.clone()));
        (order, rows)
    }

    /// An item's entry, as a computer says it, else as its copy here remembers it.
    fn entry(&self, id: &Id) -> Option<(Entry, Vec<Key>)> {
        self.remote.locked().entry(id).or_else(|| Some((self.copies.here(id)?.entry, Vec::new())))
    }

    fn item(&self, line: &Line) -> Option<Item> {
        let (e, holders) = self.entry(&line.id)?;
        let state = self.work().states.get(&line.id).cloned();
        let state = state.unwrap_or_else(|| match self.copies.here(&line.id) {
            Some(c) => ItemState::Here { path: c.path.display().to_string(), kept: c.place == Place::Kept },
            None => ItemState::There,
        });
        let computers: Vec<Computer> = holders.iter().filter_map(|h| self.computer(h)).collect();
        Some(Item {
            id: hex(&e.id),
            video: e.kind == Kind::Video,
            name: clean_name(&e.name),
            world: clean_name(&e.world_name),
            taken: e.taken,
            bytes: e.bytes,
            seconds: e.duration_s,
            size: e.dims.map(|[w, h]| (w, h)),
            reachable: computers.iter().any(|c| c.connected),
            computers: computers.into_iter().map(|c| c.name).collect(),
            thumb: self.thumbs.get(&e.id).map(|p| p.display().to_string()),
            state,
        })
    }

    // ---- Thumbnails ---------------------------------------------------------------------------------------------------------

    /// The thumbnails to fetch: those on screen that are not here.
    fn seed(&self) {
        let visible = self.work().visible.clone();
        let missing: Vec<Id> = visible.iter().filter(|id| self.thumbs.get(id).is_none()).copied().collect();
        let mut w = self.work();
        // Scrolled on meanwhile: the newer call's list stands.
        if w.visible != visible {
            return;
        }
        w.failed.retain(|_, at| at.elapsed() < THUMB_AGAIN);
        w.queue = missing.into_iter().filter(|id| !w.busy.contains(id) && !w.failed.contains_key(id)).collect();
        w.prepared = false;
        drop(w);
        self.wake.notify_all();
    }

    /// A worker: one thumbnail after the other, for as long as some on screen are missing and a computer that has them is
    /// connected.
    fn thumbnails(&self) {
        let mut look = Instant::now();
        loop {
            let (id, all) = {
                let mut w = self.work();
                loop {
                    if w.stop {
                        return;
                    }
                    if let Some(id) = w.queue.pop_front() {
                        w.busy.insert(id);
                        let all: Vec<Id> = if w.prepared { Vec::new() } else { std::iter::once(id).chain(w.queue.iter().copied()).collect() };
                        w.prepared = true;
                        break (id, all);
                    }
                    let (next, _) = self.wake.wait_timeout_locked(w, Duration::from_secs(5));
                    w = next;
                    // What failed a while ago, while it is still on screen.
                    if !w.stop && w.queue.is_empty() && w.busy.is_empty() && !w.visible.is_empty() && look.elapsed() > THUMB_AGAIN {
                        look = Instant::now();
                        drop(w);
                        self.seed();
                        w = self.work();
                    }
                }
            };
            let got = self.thumbnail(&id, &all);
            let mut w = self.work();
            w.busy.remove(&id);
            match got {
                Got::Here => {}
                // Being made there, or its computer is busy: after the others.
                Got::Later => {
                    if w.visible.contains(&id) {
                        w.queue.push_back(id);
                    }
                    drop(w);
                    std::thread::sleep(Duration::from_millis(120));
                    continue;
                }
                Got::No => {
                    w.failed.insert(id, Instant::now());
                    continue;
                }
            }
            drop(w);
            self.changed();
        }
    }

    fn thumbnail(&self, id: &Id, all: &[Id]) -> Got {
        let Some((entry, holders)) = self.remote.locked().entry(id) else { return Got::No };
        let Some((bg, n, direct)) = self.reached(&holders) else { return Got::No };
        let stop = || self.gone.load(Ordering::SeqCst) || self.linked.load(Ordering::SeqCst) != n;
        // Every one on screen is asked for at once, so that a computer makes the next ones while the first ones travel.
        if all.len() > 1 && entry.thumb.is_none() {
            if let Some(first) = client::device_id(&direct[0]) {
                let ids: Vec<Id> = all.iter().take(orbiters_pictures::wire::MAX_PREPARE).copied().collect();
                let _ = bg.block_on(|l| until(&stop, client::prepare(l, first, ids, Vec::new())));
            }
        }
        match bg.block_on(|l| until(&stop, client::thumbnail(l, &direct, &entry))) {
            Some(Ok((_, path))) => {
                let to = self.thumbs.path(id);
                if std::fs::rename(&path, &to).is_err() && !to.is_file() {
                    return Got::Later;
                }
                let gone = self.thumbs.add(*id);
                if !gone.is_empty() {
                    self.tick.fetch_add(1, Ordering::SeqCst);
                }
                Got::Here
            }
            Some(Err(ClientError::NotYet | ClientError::Busy)) => Got::Later,
            _ => Got::No,
        }
    }

    // ---- Originals ----------------------------------------------------------------------------------------------------------

    fn set(&self, id: &Id, state: Option<ItemState>) {
        let mut w = self.work();
        let same = w.states.get(id) == state.as_ref();
        match state {
            Some(s) => w.states.insert(*id, s),
            None => w.states.remove(id),
        };
        drop(w);
        if !same {
            self.changed();
        }
    }

    fn start(self: &Arc<Self>, hex: &str, keep: bool, sure: bool) {
        let Some(id) = orbiters_pictures::from_hex(hex) else { return };
        let here = self.copies.here(&id);
        let mut w = self.work();
        if !keep {
            w.viewing = Some(id);
            w.stop_looking(Some(&id));
        }
        if here.as_ref().is_some_and(|c| c.place == Place::Kept || !keep) {
            let had = w.states.remove(&id).is_some();
            drop(w);
            self.copies.touch(&id);
            if had {
                self.changed();
            }
            return;
        }
        // Under way already: it is kept once it is here.
        if let Some(j) = w.jobs.get(&id).filter(|j| !j.cancel.load(Ordering::SeqCst)) {
            if keep {
                j.keep.store(true, Ordering::SeqCst);
            }
            return;
        }
        drop(w);
        let Some((entry, holders)) = self.entry(&id) else {
            return self.set(&id, Some(ItemState::Failed("It is on none of your devices any more".into())));
        };
        if here.is_none() && !sure {
            let size = size_words(entry.bytes);
            let question = if (self.phone.metered)() {
                Some(format!("This phone is on mobile data. Fetch {size}?"))
            } else {
                (entry.bytes > self.limits.ask).then(|| format!("It is large: {size}. Fetch it?"))
            };
            if let Some(q) = question {
                return self.set(&id, Some(ItemState::Question(q)));
            }
        }
        let job = Arc::new(Job { entry, holders, keep: AtomicBool::new(keep), sure, cancel: AtomicBool::new(false) });
        self.work().jobs.insert(id, job.clone());
        let i = self.clone();
        let ran = std::thread::Builder::new().name("media-original".into()).spawn(move || i.run(job));
        if ran.is_err() {
            self.work().jobs.remove(&id);
            self.set(&id, Some(ItemState::Failed("This phone is too busy. Try again".into())));
        }
    }

    fn run(&self, job: Arc<Job>) {
        let id = job.entry.id;
        let state = loop {
            let end = self.fetch(&job);
            let mut w = self.work();
            // Asked to keep it just as it arrived: once more, from the copy here.
            if end == Ok(Some(false)) && job.keep.load(Ordering::SeqCst) {
                drop(w);
                continue;
            }
            if w.jobs.get(&id).is_some_and(|j| Arc::ptr_eq(j, &job)) {
                w.jobs.remove(&id);
            } else {
                // Asked for again after a cancel: that one says how it stands now.
                return;
            }
            break match end {
                Ok(_) => None,
                Err(why) => Some(ItemState::Failed(why)),
            };
        };
        self.set(&id, state);
        self.arrange();
    }

    /// The bytes of an item that came so far.
    fn done(&self, id: &Id) -> u64 {
        std::fs::symlink_metadata(client::partial_of(&self.dirs.cache.join("blobs"), id)).map_or(0, |m| m.len())
    }

    /// Fetches the job's original and puts it where it goes. `Some(kept)`, or `None`: it was cancelled.
    fn fetch(&self, job: &Job) -> Result<Option<bool>, String> {
        let (e, total) = (&job.entry, job.entry.bytes);
        let cancelled = || self.gone.load(Ordering::SeqCst) || job.cancel.load(Ordering::SeqCst);
        // Kept one after the other, unless the person waits in front of it.
        let _turn = loop {
            if !job.keep.load(Ordering::SeqCst) || self.work().viewing == Some(e.id) {
                break None;
            }
            match self.keeping.try_locked() {
                Some(g) => break Some(g),
                None if cancelled() => return Ok(None),
                None => {
                    self.set(&e.id, Some(ItemState::Waiting { done: self.done(&e.id), total, why: "After the ones before it".into() }));
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        };
        if let Some(c) = self.copies.here(&e.id) {
            if c.place == Place::Kept || !job.keep.load(Ordering::SeqCst) {
                return Ok(Some(c.place == Place::Kept));
            }
            return self.put(job, &c.path).map(Some);
        }
        let blobs = self.dirs.cache.join("blobs");
        self.make_room(total);
        let flow = Mutex::new(Flow { done: self.done(&e.id), grew: Instant::now(), waits: false, said: None });
        loop {
            if cancelled() {
                return Ok(None);
            }
            if let Some(more) = self.short_of(total.saturating_sub(self.done(&e.id))) {
                return Err(format!("Not enough space on this phone. Free up {}", size_words(more)));
            }
            // A computer that left the member's devices gives nothing any more, one that came has it perhaps.
            let holders = self.remote.locked().entry(&e.id).map(|x| x.1).unwrap_or_default();
            if holders.is_empty() {
                return Err(if job.holders.is_empty() { "It is on none of your devices any more" } else { "Its computer is no longer one of your devices, or deleted it" }.into());
            }
            let Some((bg, n, direct)) = self.reached(&holders) else {
                flow.locked().waits = true;
                self.wait_for(job, &holders);
                continue;
            };
            let stop = || cancelled() || self.linked.load(Ordering::SeqCst) != n;
            let progress = |done: u64, total: u64| {
                let mut f = flow.locked();
                if f.due(done, Instant::now()) {
                    let state = if f.waits { ItemState::Waiting { done, total, why: self.why_it_waits(&holders) } } else { ItemState::Fetching { done, total } };
                    self.set(&e.id, Some(state));
                }
            };
            progress(self.done(&e.id), total);
            let free = |d: &Path| (self.phone.free)(d);
            // What the person asked for goes on mobile data once they said so.
            let why = if job.sure || !(self.phone.metered)() { FetchReason::Asked } else { FetchReason::Background };
            match bg.block_on(|l| until(&stop, client::original(l, &direct, e, why, &blobs, &blobs, &free, &progress))) {
                None => continue,
                Some(Ok(Arrived::Picture(blob, _))) => return self.put(job, &blob).map(Some),
                Some(Ok(_)) => return Err("This phone can't show it yet".into()),
                Some(Err(err)) => {
                    eprintln!("devices: an original did not come yet ({err})");
                    if let Some(why) = failure(&err) {
                        return Err(why);
                    }
                    drop(bg);
                    flow.locked().waits = true;
                    self.wait_for(job, &holders);
                }
            }
        }
    }

    fn why_it_waits(&self, holders: &[Key]) -> String {
        let c: Vec<Computer> = holders.iter().filter_map(|h| self.computer(h)).collect();
        match c.iter().find(|c| c.connected).or(c.first()) {
            Some(c) if c.connected => format!("Waiting for {}", c.name),
            Some(c) => format!("{}: {}", c.name, c.line),
            None => "Waiting for its computer".into(),
        }
    }

    /// A moment's wait, saying why.
    fn wait_for(&self, job: &Job, holders: &[Key]) {
        let why = self.why_it_waits(holders);
        self.set(&job.entry.id, Some(ItemState::Waiting { done: self.done(&job.entry.id), total: job.entry.bytes, why }));
        std::thread::sleep(Duration::from_millis(700));
    }

    /// How much is missing for `bytes` more, with the link's own margin left free.
    fn short_of(&self, bytes: u64) -> Option<u64> {
        let need = bytes.saturating_add(orbiters_link::DISK_MARGIN);
        let free = (self.phone.free)(&self.dirs.cache)?;
        need.checked_sub(free).filter(|n| *n > 0)
    }

    /// The original, whole and checked, to its place: the person's folder, or the cache. Whether it is kept.
    fn put(&self, job: &Job, from: &Path) -> Result<bool, String> {
        let e = &job.entry;
        let refused = |err: std::io::Error| {
            eprintln!("devices: an original could not be placed ({err})");
            "This phone could not write it".to_string()
        };
        let keep = job.keep.load(Ordering::SeqCst);
        let name = place::file_name(&e.name, &e.id, e.kind);
        let to = if keep {
            let device = job.holders.first().and_then(|h| self.computer(h)).map(|c| c.name).unwrap_or_else(|| "Device".into());
            let root = place::safe_dir(&self.dirs.kept, &[KEPT]).map_err(refused)?;
            let dir = place::safe_dir(root.as_path(), &[&place::device_folder(&device)]).map_err(refused)?;
            let stop = || self.gone.load(Ordering::SeqCst);
            place::publish_file(&self.ledger, from, root.as_path(), &dir, &name, &e.id, &stop, &|| true).map_err(refused)?
        } else {
            let dir = self.dirs.cache.join("opened").join(&hex(&e.id)[..16]);
            std::fs::create_dir_all(&dir).map_err(refused)?;
            let to = dir.join(&name);
            std::fs::rename(from, &to).map_err(refused)?;
            to
        };
        // The day it was taken, for the phone's own file list.
        if let Ok(f) = std::fs::OpenOptions::new().append(true).open(&to) {
            let _ = f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(e.taken));
        }
        self.copies.add(e, to, if keep { Place::Kept } else { Place::Cache }).map_err(refused)?;
        if keep {
            let _ = std::fs::remove_file(from);
        }
        self.trim(self.limits.opened, self.limits.opened);
        Ok(keep)
    }

    // ---- The phone's space --------------------------------------------------------------------------------------------------

    fn partial(&self) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
        files_in(&self.dirs.cache.join("blobs").join("partial")).into_iter().map(|(p, m)| (p, m.len(), m.modified().unwrap_or(std::time::UNIX_EPOCH))).collect()
    }

    /// Room for `bytes` more in the cache's share.
    fn make_room(&self, bytes: u64) {
        let left = self.limits.opened.saturating_sub(bytes);
        self.trim(left, left);
    }

    /// What was opened under `opened` bytes and what cut transfers left under `partial`, the oldest first; never the item the
    /// person looks at nor one under way.
    fn trim(&self, opened: u64, partial: u64) {
        let _one = self.trimming.locked();
        let used = |id: &Id| {
            let w = self.work();
            w.viewing == Some(*id) || w.jobs.contains_key(id)
        };
        let mut parts = self.partial();
        parts.sort_by_key(|p| p.2);
        let mut total: u64 = parts.iter().map(|p| p.1).sum();
        for (path, len, _) in parts {
            if total <= partial {
                break;
            }
            let id = path.file_stem().and_then(|s| s.to_str()).and_then(orbiters_pictures::from_hex);
            if id.is_some_and(|id| !used(&id)) && std::fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
        let cap = opened.saturating_sub(total);
        for gone in self.copies.trim_except(cap, &|id, _| used(id), &|| self.gone.load(Ordering::SeqCst)) {
            if let Some(dir) = gone.parent() {
                let _ = std::fs::remove_dir(dir);
            }
        }
    }
}

enum Got {
    Here,
    Later,
    No,
}
