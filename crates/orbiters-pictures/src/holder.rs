//! What this device serves to its other devices: its index ([`Holder::page`]), thumbnails and 3D captures' file lists
//! made on request ([`Holder::prepare`], on its own thread: never on the network's), and the files themselves by hash
//! ([`orbiters_link::BlobSource`]). Only what the index lists, and what was prepared from it, can be asked for: a hash
//! names nothing else on this device.

use crate::capture::{self, Manifest};
use crate::wire::{IndexAsk, IndexPage, PrepareAsk, PrepareReply, Ready, MAX_PREPARE, VERSION};
use crate::{fsx, hex, Id, Kind, LocalIndex};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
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
/// A capture's file list is made again after this long (a reconstruction adds files to a capture).
const MANIFEST_LIFE: Duration = Duration::from_secs(600);
/// Thumbnails made for the other devices, kept on disk up to this many bytes.
const THUMBS_CAP: u64 = 512 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Job {
    Thumb(Id),
    Capture(Id),
}

#[derive(Default)]
struct Prepared {
    thumbs: HashMap<Id, Ready>,
    captures: HashMap<Id, (Ready, Instant)>,
    /// Files made or listed for the others, by hash: thumbnails, capture manifests, capture files.
    served: HashMap<Id, PathBuf>,
    queued: HashSet<Job>,
    queue: VecDeque<Job>,
    made: u64,
}

pub struct Holder {
    index: RwLock<LocalIndex>,
    dir: PathBuf,
    prepared: Mutex<Prepared>,
    wake: Condvar,
    stop: AtomicBool,
    thumbnailer: Arc<dyn Thumbnailer>,
}

impl Holder {
    /// A holder of `index`, with its cache folder `dir` (`thumbs/`, `manifests/`), and its thread that makes what is asked.
    pub fn start(index: LocalIndex, dir: &Path, thumbnailer: Arc<dyn Thumbnailer>) -> (Arc<Holder>, std::thread::JoinHandle<()>) {
        let _ = std::fs::create_dir_all(dir.join("thumbs"));
        let _ = std::fs::create_dir_all(dir.join("manifests"));
        let holder = Arc::new(Holder { index: RwLock::new(index), dir: dir.to_path_buf(), prepared: Mutex::default(), wake: Condvar::new(), stop: AtomicBool::new(false), thumbnailer });
        let h = holder.clone();
        let thread = std::thread::Builder::new().name("pictures-holder".into()).spawn(move || h.work()).expect("a thread");
        (holder, thread)
    }

    /// Ends the thread (it finishes the job in hand).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.wake.notify_all();
    }

    fn prepared(&self) -> std::sync::MutexGuard<'_, Prepared> {
        self.prepared.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn index(&self) -> std::sync::RwLockReadGuard<'_, LocalIndex> {
        self.index.read().unwrap_or_else(|p| p.into_inner())
    }

    /// Replaces the index with what a scan found (the caller saves it); forgets what was prepared of pictures gone.
    pub fn update(&self, found: Vec<(crate::Entry, PathBuf)>) -> bool {
        let changed = self.index.write().unwrap_or_else(|p| p.into_inner()).update(found);
        if changed {
            let index = self.index();
            let mut p = self.prepared();
            p.thumbs.retain(|id, _| index.contains(id));
            p.captures.retain(|id, _| index.contains(id));
        }
        changed
    }

    /// The answer to an index page request.
    pub fn page(&self, ask: &IndexAsk) -> IndexPage {
        self.index().page(ask)
    }

    /// The answer to "have these ready": what is ready, what is being made (queued now), what this device does not hold.
    pub fn prepare(&self, ask: &PrepareAsk) -> PrepareReply {
        let index = self.index();
        let mut p = self.prepared();
        let mut reply = PrepareReply { v: VERSION, ..Default::default() };
        for id in ask.thumbs.iter().take(MAX_PREPARE) {
            let state = if !index.contains(id) {
                Ready::Unknown
            } else {
                match p.thumbs.get(id).copied() {
                    Some(r @ (Ready::Blob(..) | Ready::Failed)) => r,
                    _ => {
                        Self::enqueue(&mut p, Job::Thumb(*id));
                        Ready::Pending
                    }
                }
            };
            reply.thumbs.push((*id, state));
        }
        for id in ask.captures.iter().take(MAX_PREPARE - reply.thumbs.len()) {
            let capture = index.get(id).is_some_and(|e| e.kind == Kind::Capture);
            let state = if !capture {
                Ready::Unknown
            } else {
                match p.captures.get(id).copied() {
                    Some((r @ Ready::Blob(..), at)) if at.elapsed() < MANIFEST_LIFE => r,
                    Some((Ready::Failed, _)) => Ready::Failed,
                    _ => {
                        Self::enqueue(&mut p, Job::Capture(*id));
                        Ready::Pending
                    }
                }
            };
            reply.captures.push((*id, state));
        }
        drop(p);
        self.wake.notify_all();
        reply
    }

    fn enqueue(p: &mut Prepared, job: Job) {
        if p.queue.len() < MAX_QUEUE && p.queued.insert(job) {
            p.queue.push_back(job);
        }
    }

    fn work(&self) {
        loop {
            let job = {
                let mut p = self.prepared();
                loop {
                    if self.stop.load(Ordering::SeqCst) {
                        return;
                    }
                    if let Some(j) = p.queue.pop_front() {
                        break j;
                    }
                    p = self.wake.wait_timeout(p, Duration::from_secs(60)).map(|r| r.0).unwrap_or_else(|e| e.into_inner().0);
                }
            };
            match job {
                Job::Thumb(id) => self.make_thumb(id),
                Job::Capture(id) => self.make_manifest(id),
            }
            self.prepared().queued.remove(&job);
        }
    }

    fn make_thumb(&self, id: Id) {
        let found = {
            let index = self.index();
            index.get(&id).map(|e| e.kind).zip(index.path_of(&id).map(Path::to_path_buf))
        };
        let Some((kind, path)) = found else { return };
        let file = self.dir.join("thumbs").join(hex(&id));
        // Made before (this run or an earlier one): its bytes are its hash.
        let existing = fsx::hash_file(&file).ok().zip(std::fs::metadata(&file).ok().map(|m| m.len()));
        let made = existing.or_else(|| {
            let bytes = self.thumbnailer.thumbnail(&path, kind).filter(|b| !b.is_empty() && b.len() <= MAX_THUMB)?;
            fsx::write_atomic(&file, &bytes).ok()?;
            Some((*blake3::hash(&bytes).as_bytes(), bytes.len() as u64))
        });
        let mut p = self.prepared();
        match made {
            Some((hash, size)) => {
                p.served.insert(hash, file);
                p.thumbs.insert(id, Ready::Blob(hash, size));
                p.made += 1;
                if p.made % 64 == 0 {
                    drop(p);
                    self.trim_thumbs();
                }
            }
            None => {
                p.thumbs.insert(id, Ready::Failed);
            }
        }
    }

    fn make_manifest(&self, id: Id) {
        let Some(dir) = self.index().path_of(&id).map(Path::to_path_buf) else { return };
        let built = capture::build(&dir).ok().filter(|m| m.id == id);
        let mut p = self.prepared();
        let Some(manifest) = built else {
            p.captures.insert(id, (Ready::Failed, Instant::now()));
            return;
        };
        let bytes = manifest.to_bytes();
        let file = self.dir.join("manifests").join(hex(&id));
        if fsx::write_atomic(&file, &bytes).is_err() {
            p.captures.insert(id, (Ready::Failed, Instant::now()));
            return;
        }
        let hash = *blake3::hash(&bytes).as_bytes();
        for f in &manifest.files {
            p.served.insert(f.hash, dir.join(Path::new(&f.rel)));
        }
        p.served.insert(hash, file);
        p.captures.insert(id, (Ready::Blob(hash, bytes.len() as u64), Instant::now()));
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
            let mut p = self.prepared();
            p.served.retain(|_, v| *v != path);
            if let Some(id) = path.file_name().and_then(|n| crate::from_hex(&n.to_string_lossy())) {
                p.thumbs.remove(&id);
            }
        }
    }

    /// A prepared manifest's content (tests and diagnostics).
    pub fn manifest(&self, id: &Id) -> Option<Manifest> {
        Manifest::from_bytes(&std::fs::read(self.dir.join("manifests").join(hex(id))).ok()?)
    }
}

impl orbiters_link::BlobSource for Holder {
    fn path_of(&self, hash: &[u8; 32]) -> Option<PathBuf> {
        // A picture of the index (its id is its file's hash); a capture's id names a folder, never served as a file.
        let index = self.index();
        if index.get(hash).is_some_and(|e| e.kind == Kind::Picture) {
            return index.path_of(hash).map(Path::to_path_buf);
        }
        drop(index);
        self.prepared().served.get(hash).cloned()
    }
}

/// The link's handlers for stream P's kinds, answering from `holder`.
pub fn handlers(holder: &Arc<Holder>, handlers: orbiters_link::Handlers) -> orbiters_link::Handlers {
    let h = holder.clone();
    let p = holder.clone();
    handlers
        .on_request(orbiters_link::wire::PICTURE_INDEX, move |_from, body| {
            let h = h.clone();
            async move {
                let ask = crate::wire::decode_ask(&body).ok_or("bad request")?;
                Ok(bytes::Bytes::from(crate::wire::encode(&h.page(&ask))))
            }
        })
        .on_request(orbiters_link::wire::PICTURE_PREPARE, move |_from, body| {
            let p = p.clone();
            async move {
                let ask = crate::wire::decode_prepare(&body).ok_or("bad request")?;
                Ok(bytes::Bytes::from(crate::wire::encode(&p.prepare(&ask))))
            }
        })
}

/// Handlers that answer from whatever holder is set at the time (the desktop: none until its first scan, another after
/// a new index); `None` answers every request "failed" (the asker tries later).
#[derive(Clone, Default)]
pub struct Slot(pub Arc<RwLock<Option<Arc<Holder>>>>);

impl Slot {
    pub fn set(&self, holder: Option<Arc<Holder>>) {
        *self.0.write().unwrap_or_else(|p| p.into_inner()) = holder;
    }

    pub fn get(&self) -> Option<Arc<Holder>> {
        self.0.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn handlers(&self, handlers: orbiters_link::Handlers) -> orbiters_link::Handlers {
        let (a, b) = (self.clone(), self.clone());
        handlers
            .on_request(orbiters_link::wire::PICTURE_INDEX, move |_from, body| {
                let h = a.get();
                async move {
                    let h = h.ok_or("not ready")?;
                    let ask = crate::wire::decode_ask(&body).ok_or("bad request")?;
                    Ok(bytes::Bytes::from(crate::wire::encode(&h.page(&ask))))
                }
            })
            .on_request(orbiters_link::wire::PICTURE_PREPARE, move |_from, body| {
                let h = b.get();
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
        self.get()?.path_of(hash)
    }
}
