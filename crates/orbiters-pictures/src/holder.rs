//! What this device serves to its other devices: its index ([`Holder::page`]), thumbnails made on request on its own thread
//! (never on the network's), 3D captures' file lists, and the files themselves by hash ([`orbiters_link::BlobSource`]).
//! Only what the index lists now, the thumbnails made from it and the files of its captures' current lists can be asked for:
//! a hash names nothing else on this device, and a scan that drops a picture or changes a capture drops what it served
//! (review B08).
//!
//! Serving needs a current authorization ([`Slot::authorize_until`], review B10): the account's devices actor refreshes it
//! each time it has verified who the member's devices are (a sync of the log); when it could not for longer than the grace
//! it gave, every request is refused ("not ready") and no byte is served, even to a device still connected.

use crate::capture::Manifest;
use crate::db::{err, Db};
use crate::hashes::Scanned;
use crate::wire::{IndexAsk, IndexPage, PrepareAsk, PrepareReply, Ready, MAX_PREPARE, VERSION};
use crate::{fsx, hex, Id, Kind, LocalIndex};
use rusqlite::{params, OptionalExtension};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

/// Makes a thumbnail: a small picture file (JPEG or PNG, at most [`MAX_THUMB`] bytes) of the picture, or of the 3D
/// capture's own picture, at `path`. The desktop decodes with the app's image code; tests write made-up bytes.
pub trait Thumbnailer: Send + Sync + 'static {
    fn thumbnail(&self, path: &Path, kind: Kind) -> Option<Vec<u8>>;
}

pub const MAX_THUMB: usize = 512 * 1024;
/// Jobs waiting to be made at most; more are answered "not yet" and asked again.
const MAX_QUEUE: usize = 512;
/// Thumbnails made for the other devices, kept on disk up to this many bytes.
const THUMBS_CAP: u64 = 512 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Job {
    Thumb(Id),
    Capture(Id),
}

#[derive(Default)]
struct Queue {
    queued: HashSet<Job>,
    queue: VecDeque<Job>,
    /// Thumbnails that could not be made (an unreadable file), until the next scan.
    failed: HashSet<Id>,
    /// Capture lists written as files for the others, by the list's blob hash.
    lists: HashMap<Id, PathBuf>,
    made: u64,
}

pub struct Holder {
    index: RwLock<LocalIndex>,
    db: Arc<Db>,
    dir: PathBuf,
    queue: Mutex<Queue>,
    wake: Condvar,
    stop: AtomicBool,
    thumbnailer: Arc<dyn Thumbnailer>,
}

impl Holder {
    /// A holder of the index in `db`, with its cache folder `dir` (`thumbs/`, `lists/`), and its thread that makes what is
    /// asked.
    pub fn start(db: Arc<Db>, dir: &Path, thumbnailer: Arc<dyn Thumbnailer>) -> (Arc<Holder>, std::thread::JoinHandle<()>) {
        let _ = std::fs::create_dir_all(dir.join("thumbs"));
        let _ = std::fs::create_dir_all(dir.join("lists"));
        let index = LocalIndex::open(db.clone());
        let holder = Arc::new(Holder { index: RwLock::new(index), db, dir: dir.to_path_buf(), queue: Mutex::default(), wake: Condvar::new(), stop: AtomicBool::new(false), thumbnailer });
        let h = holder.clone();
        let thread = std::thread::Builder::new().name("pictures-holder".into()).spawn(move || h.work()).expect("a thread");
        (holder, thread)
    }

    /// Ends the thread (it finishes the job in hand).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.wake.notify_all();
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn index(&self) -> std::sync::RwLockReadGuard<'_, LocalIndex> {
        self.index.read().unwrap_or_else(|p| p.into_inner())
    }

    /// Publish later batches without retiring the previous ones. Install the
    /// capture file lists before advertising their ids.
    pub fn append(&self, scanned: Scanned) -> std::io::Result<bool> {
        if !scanned.captures.is_empty() {
            let conn = self.db.lock();
            let tx = conn.unchecked_transaction().map_err(err)?;
            self.store_captures(&tx,&scanned.captures)?;
            tx.commit().map_err(err)?;
        }
        self.index.write().unwrap_or_else(|p| p.into_inner()).append(scanned.entries)
    }

    fn store_captures(&self, tx: &rusqlite::Connection, captures: &[(Id, Manifest, PathBuf)]) -> std::io::Result<()> {
        for (id, manifest, dir) in captures {
            let there = tx.query_row("SELECT 1 FROM manifests WHERE cap=?1", [id.as_slice()], |_| Ok(())).optional().map_err(err)?.is_some();
            if there {
                continue;
            }
            let data = self.db.seal("manifests", id, &manifest.to_bytes());
            tx.execute("INSERT INTO manifests(cap, data) VALUES(?1, ?2)", params![id.as_slice(), data]).map_err(err)?;
            for f in &manifest.files {
                let path = dir.join(Path::new(&f.rel));
                let key = [f.hash.as_slice(), id.as_slice()].concat();
                let data = self.db.seal("capfiles", &key, path.to_string_lossy().as_bytes());
                tx.execute("INSERT OR REPLACE INTO capfiles(hash, cap, data) VALUES(?1, ?2, ?3)", params![f.hash.as_slice(), id.as_slice(), data]).map_err(err)?;
            }
        }
        Ok(())
    }

    /// Makes the index what a scan found, and reconciles what is served with it: the file lists of captures no longer here
    /// (or changed) go, with their files' hashes and list files; thumbnails of pictures gone go. Whether the index changed.
    pub fn update(&self, scanned: Scanned) -> std::io::Result<bool> {
        let changed = self.index.write().unwrap_or_else(|p| p.into_inner()).update(scanned.entries)?;
        let current: HashSet<Id> = scanned.captures.iter().map(|c| c.0).collect();
        let live = self.index().ids();
        {
            let conn = self.db.lock();
            let tx = conn.unchecked_transaction().map_err(err)?;
            let caps: Vec<Vec<u8>> = tx.prepare("SELECT cap FROM manifests").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).map_err(err)?;
            for cap in caps {
                if <Id>::try_from(cap.as_slice()).is_ok_and(|c| !current.contains(&c)) {
                    tx.execute("DELETE FROM manifests WHERE cap=?1", [cap.as_slice()]).map_err(err)?;
                    tx.execute("DELETE FROM capfiles WHERE cap=?1", [cap.as_slice()]).map_err(err)?;
                }
            }
            self.store_captures(&tx, &scanned.captures)?;
            // Thumbnails of pictures no longer in the index.
            let made: Vec<Vec<u8>> = tx.prepare("SELECT id FROM made").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).map_err(err)?;
            for id in made {
                let Ok(i) = <Id>::try_from(id.as_slice()) else { continue };
                if !live.contains(&i) {
                    tx.execute("DELETE FROM made WHERE id=?1", [id.as_slice()]).map_err(err)?;
                    let _ = std::fs::remove_file(self.dir.join("thumbs").join(hex(&i)));
                }
            }
            tx.commit().map_err(err)?;
        }
        // List files written for others: only the current captures'.
        let mut q = self.queue();
        q.failed.clear();
        q.lists.retain(|_, p| p.file_name().and_then(|n| crate::from_hex(&n.to_string_lossy())).is_some_and(|c| current.contains(&c)));
        drop(q);
        if let Ok(rd) = std::fs::read_dir(self.dir.join("lists")) {
            for e in rd.flatten() {
                if crate::from_hex(&e.file_name().to_string_lossy()).is_none_or(|c| !current.contains(&c)) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        Ok(changed)
    }

    /// The answer to an index page request.
    pub fn page(&self, ask: &IndexAsk) -> IndexPage {
        self.index().page(ask)
    }

    fn made(&self, id: &Id) -> Option<(Id, u64)> {
        let (hash, size): (Vec<u8>, i64) = self.db.lock().query_row("SELECT hash, size FROM made WHERE id=?1", [id.as_slice()], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
        self.dir.join("thumbs").join(hex(id)).is_file().then_some((<Id>::try_from(hash.as_slice()).ok()?, size.max(0) as u64))
    }

    /// The answer to "have these ready": what is ready, what is being made (queued now), what this device does not hold.
    pub fn prepare(&self, ask: &PrepareAsk) -> PrepareReply {
        let index = self.index();
        let mut reply = PrepareReply { v: VERSION, ..Default::default() };
        let mut q = self.queue();
        for id in ask.thumbs.iter().take(MAX_PREPARE) {
            let state = if !index.contains(id) {
                Ready::Unknown
            } else if q.failed.contains(id) {
                Ready::Failed
            } else {
                match self.made(id) {
                    Some((h, s)) => Ready::Blob(h, s),
                    None => {
                        Self::enqueue(&mut q, Job::Thumb(*id));
                        Ready::Pending
                    }
                }
            };
            reply.thumbs.push((*id, state));
        }
        for id in ask.captures.iter().take(MAX_PREPARE - reply.thumbs.len()) {
            let state = if index.kind_of(id) != Some(Kind::Capture) {
                Ready::Unknown
            } else {
                let file = self.dir.join("lists").join(hex(id));
                match q.lists.iter().find(|(_, p)| **p == file).map(|(h, _)| *h) {
                    Some(h) if file.is_file() => Ready::Blob(h, std::fs::metadata(&file).map_or(0, |m| m.len())),
                    _ => {
                        Self::enqueue(&mut q, Job::Capture(*id));
                        Ready::Pending
                    }
                }
            };
            reply.captures.push((*id, state));
        }
        drop(q);
        self.wake.notify_all();
        reply
    }

    fn enqueue(q: &mut Queue, job: Job) {
        if q.queue.len() < MAX_QUEUE && q.queued.insert(job) {
            q.queue.push_back(job);
        }
    }

    fn work(&self) {
        loop {
            let job = {
                let mut q = self.queue();
                loop {
                    if self.stop.load(Ordering::SeqCst) {
                        return;
                    }
                    if let Some(j) = q.queue.pop_front() {
                        break j;
                    }
                    q = self.wake.wait_timeout(q, Duration::from_secs(60)).map(|r| r.0).unwrap_or_else(|e| e.into_inner().0);
                }
            };
            match job {
                Job::Thumb(id) => self.make_thumb(id),
                Job::Capture(id) => self.write_list(id),
            }
            self.queue().queued.remove(&job);
        }
    }

    fn make_thumb(&self, id: Id) {
        let found = {
            let index = self.index();
            index.kind_of(&id).zip(index.path_of(&id))
        };
        let Some((kind, path)) = found else { return };
        let file = self.dir.join("thumbs").join(hex(&id));
        let made = self.thumbnailer.thumbnail(&path, kind).filter(|b| !b.is_empty() && b.len() <= MAX_THUMB).and_then(|bytes| {
            fsx::write_atomic(&file, &bytes).ok()?;
            Some((*blake3::hash(&bytes).as_bytes(), bytes.len() as u64))
        });
        match made {
            Some((hash, size)) => {
                let _ = self.db.lock().execute("INSERT OR REPLACE INTO made(id, hash, size) VALUES(?1, ?2, ?3)", params![id.as_slice(), hash.as_slice(), size as i64]);
                let mut q = self.queue();
                q.made += 1;
                let trim = q.made % 64 == 0;
                drop(q);
                if trim {
                    self.trim_thumbs();
                }
            }
            None => {
                let mut q = self.queue();
                if q.failed.len() < 10_000 {
                    q.failed.insert(id);
                }
            }
        }
    }

    /// A capture's list as a file the others fetch (by its hash), from the store.
    fn write_list(&self, id: Id) {
        let data: Option<Vec<u8>> = self.db.lock().query_row("SELECT data FROM manifests WHERE cap=?1", [id.as_slice()], |r| r.get(0)).optional().ok().flatten();
        let Some(bytes) = data.and_then(|d| self.db.unseal("manifests", &id, &d)) else { return };
        let file = self.dir.join("lists").join(hex(&id));
        if fsx::write_atomic(&file, &bytes).is_ok() {
            self.queue().lists.insert(*blake3::hash(&bytes).as_bytes(), file);
        }
    }

    /// Thumbnails made for the others past their cap: the oldest files go (they are made again when asked).
    fn trim_thumbs(&self) {
        let Ok(rd) = std::fs::read_dir(self.dir.join("thumbs")) else { return };
        let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> =
            rd.flatten().filter_map(|e| e.metadata().ok().map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()))).collect();
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort_by_key(|f| f.0);
        for (_, len, path) in files {
            if total <= THUMBS_CAP {
                break;
            }
            total -= len;
            let _ = std::fs::remove_file(&path);
            if let Some(id) = path.file_name().and_then(|n| crate::from_hex(&n.to_string_lossy())) {
                let _ = self.db.lock().execute("DELETE FROM made WHERE id=?1", [id.as_slice()]);
            }
        }
    }

    /// A capture's list as this device holds it (tests and diagnostics).
    pub fn manifest(&self, id: &Id) -> Option<Manifest> {
        let data: Vec<u8> = self.db.lock().query_row("SELECT data FROM manifests WHERE cap=?1", [id.as_slice()], |r| r.get(0)).ok()?;
        Manifest::from_bytes(&self.db.unseal("manifests", id, &data)?)
    }

    fn serve(&self, hash: &[u8; 32]) -> Option<PathBuf> {
        // A picture of the index (its id is its file's hash); a capture's id names a folder, never served as a file.
        let index = self.index();
        if matches!(index.kind_of(hash), Some(Kind::Picture | Kind::Video)) {
            return index.path_of(hash);
        }
        drop(index);
        if let Some(p) = self.queue().lists.get(hash).cloned() {
            return Some(p);
        }
        let made: Option<Vec<u8>> = self.db.lock().query_row("SELECT id FROM made WHERE hash=?1", [hash.as_slice()], |r| r.get(0)).optional().ok().flatten();
        if let Some(id) = made.and_then(|v| <Id>::try_from(v.as_slice()).ok()) {
            return Some(self.dir.join("thumbs").join(hex(&id)));
        }
        // A file of a current capture's list.
        let row: Option<(Vec<u8>, Vec<u8>)> = self.db.lock().query_row("SELECT cap, data FROM capfiles WHERE hash=?1 AND cap IN (SELECT id FROM local) LIMIT 1", [hash.as_slice()], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten();
        let (cap, data) = row?;
        let path = self.db.unseal("capfiles", &[hash.as_slice(), cap.as_slice()].concat(), &data)?;
        Some(PathBuf::from(String::from_utf8(path).ok()?))
    }
}

/// The holder the link answers from, and whether it may answer now: none, or an authorization that ran out, answers every
/// request "not ready" and serves no byte (fail closed, review B10).
#[derive(Clone)]
pub struct Slot {
    holder: Arc<RwLock<Option<Arc<Holder>>>>,
    base: Instant,
    /// Until when (ms since `base`) serving is authorized.
    until: Arc<AtomicU64>,
}

impl Default for Slot {
    fn default() -> Self {
        Slot { holder: Arc::default(), base: Instant::now(), until: Arc::new(AtomicU64::new(0)) }
    }
}

impl Slot {
    pub fn set(&self, holder: Option<Arc<Holder>>) {
        *self.holder.write().unwrap_or_else(|p| p.into_inner()) = holder;
    }

    pub fn get(&self) -> Option<Arc<Holder>> {
        self.holder.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Serving is authorized for `grace` from now (tests).
    pub fn authorize_for(&self, grace: Duration) {
        self.authorize_from(Instant::now(), grace);
    }

    /// Serving is authorized until `grace` after `obtained`, the moment the verified roster was obtained (this device's
    /// monotonic clock, review B10): work done after it (a slow turn) never extends the lease, and a renewal that has
    /// already run out changes nothing.
    pub fn authorize_from(&self, obtained: Instant, grace: Duration) {
        // The first roster read starts before the actor creates this slot.
        let Some(left) = obtained.checked_add(grace).and_then(|end| end.checked_duration_since(self.base)) else { return };
        let until = left.as_millis() as u64;
        if until > self.base.elapsed().as_millis() as u64 {
            self.until.fetch_max(until, Ordering::SeqCst);
        }
    }

    /// No serving from now (a removal learned, an account ended).
    pub fn revoke(&self) {
        self.until.store(0, Ordering::SeqCst);
    }

    pub fn authorized(&self) -> bool {
        (self.base.elapsed().as_millis() as u64) < self.until.load(Ordering::SeqCst)
    }

    fn serving(&self) -> Option<Arc<Holder>> {
        self.authorized().then(|| self.get()).flatten()
    }

    pub fn handlers(&self, handlers: orbiters_link::Handlers) -> orbiters_link::Handlers {
        let (a, b, ga, gb) = (self.clone(), self.clone(), self.clone(), self.clone());
        handlers
            // Asked again at the moment each reply is written (B10).
            .guard(orbiters_link::wire::PICTURE_INDEX, move || ga.authorized())
            .guard(orbiters_link::wire::PICTURE_PREPARE, move || gb.authorized())
            .on_request(orbiters_link::wire::PICTURE_INDEX, move |_from, body| {
                let h = a.serving();
                async move {
                    let h = h.ok_or("not ready")?;
                    let ask = crate::wire::decode_ask(&body).ok_or("bad request")?;
                    Ok(bytes::Bytes::from(crate::wire::encode_page(&h.page(&ask))))
                }
            })
            .on_request(orbiters_link::wire::PICTURE_PREPARE, move |_from, body| {
                let h = b.serving();
                async move {
                    let h = h.ok_or("not ready")?;
                    let ask = crate::wire::decode_prepare(&body).ok_or("bad request")?;
                    Ok(bytes::Bytes::from(crate::wire::encode(&h.prepare(&ask))))
                }
            })
    }
}

impl orbiters_link::BlobSource for Slot {
    fn path_of(&self, hash: &[u8; 32]) -> Option<PathBuf> {
        self.serving()?.serve(hash)
    }

    fn still(&self, _hash: &[u8; 32]) -> bool {
        self.serving().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_roster_verified_before_the_holder_started_authorizes_only_the_remainder() {
        let obtained = Instant::now() - Duration::from_secs(2);
        let slot = Slot::default();
        slot.authorize_from(obtained, Duration::from_secs(1));
        assert!(!slot.authorized());
        slot.authorize_from(obtained, Duration::from_secs(5));
        assert!(slot.authorized());
        assert!(slot.until.load(Ordering::SeqCst) <= 3000);
    }

    /// B10: the lease runs from when the roster was obtained, not from when it was recorded: a slow turn cannot extend it,
    /// and one obtained longer ago than the grace authorizes nothing.
    #[test]
    fn the_lease_runs_from_when_the_roster_was_obtained() {
        // A slot made 100 s ago, and a roster obtained 50 s ago.
        let now = Instant::now();
        let ago = |seconds| now - Duration::from_secs(seconds);
        let mut slot = Slot { base: ago(100), ..Slot::default() };
        slot.authorize_from(ago(50), Duration::from_secs(60));
        assert!(slot.authorized());
        assert_eq!(slot.until.load(Ordering::SeqCst), 110_000, "60 s after it was obtained, not after it was recorded");
        // 20 s later.
        slot.base = ago(120);
        assert!(!slot.authorized());
        let slot = Slot { base: ago(100), ..Slot::default() };
        slot.authorize_from(ago(20), Duration::from_secs(10));
        assert!(!slot.authorized(), "a renewal already run out authorizes nothing");
    }
}
