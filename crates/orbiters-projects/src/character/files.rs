//! The picture files of an avatar: each is read once, however many of its materials use it and for whatever, and made as large as each
//! of them asks. What came out of a file that is as it was comes from the character kept before ([`super::cache::Parts`]).
use super::*;
use orbiters_core::locks::*;
use paint::Decoded;
use scene::texture;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

/// What the avatar wants of one file.
struct One {
    guid: String,
    frame: u32,
    /// As a picture of its own: its place among those, linear, and how large.
    plain: Vec<(usize, bool, u32)>,
    /// As a layer to paint with, and how large.
    layer: Option<u32>,
    /// As a map of a surface.
    map: bool,
}

#[derive(Default)]
pub(super) struct Files(Vec<One>);

/// What came of the files.
#[derive(Default)]
pub(super) struct Read {
    pub plain: HashMap<usize, Result<Picture, String>>,
    pub layers: paint::Pictures,
    pub maps: HashMap<String, Result<image::RgbaImage, String>>,
    /// The layers that could not be read.
    pub lost: std::collections::HashSet<String>,
}

/// How many bytes of whole pictures are there at a time: a few very large ones wait for each other.
const ROOM: u64 = 512 << 20;
struct Room(Mutex<u64>, Condvar);
struct Taken(Arc<Room>, u64);
impl Room {
    fn take(self: &Arc<Self>, bytes: u64) -> Taken {
        let bytes = bytes.min(ROOM);
        let mut free = self.0.locked();
        while *free < bytes {
            free = self.1.wait_locked(free);
        }
        *free -= bytes;
        Taken(self.clone(), bytes)
    }

    /// The same without waiting.
    fn take_now(self: &Arc<Self>, bytes: u64) -> Option<Taken> {
        let bytes = bytes.min(ROOM);
        let mut free = self.0.locked();
        *free = free.checked_sub(bytes)?;
        Some(Taken(self.clone(), bytes))
    }
}
impl Drop for Taken {
    fn drop(&mut self) {
        *self.0 .0.locked() += self.1;
        self.0 .1.notify_all();
    }
}

type Whole = Result<(image::RgbaImage, Taken), String>;

/// Whole pictures decoded while the meshes are still being read: what the materials ask for is known before. As many as there is
/// room for; the others are decoded when it is their turn.
pub(super) struct Ahead(Arc<Coming>);
struct Coming {
    todo: Mutex<Vec<PathBuf>>,
    /// None: one of the threads is at it.
    here: Mutex<HashMap<PathBuf, Option<Whole>>>,
    came: Condvar,
    room: Arc<Room>,
    stop: AtomicBool,
}

impl Ahead {
    pub(super) fn new(mut files: Vec<PathBuf>, limits: &Limits) -> Self {
        files.retain(|p| !is_native(p));
        files.sort_by_cached_key(|p| p.metadata().map_or(0, |m| m.len()));
        files.dedup();
        let threads = limits.threads.min(files.len());
        let coming = Arc::new(Coming { todo: Mutex::new(files), here: Mutex::default(), came: Condvar::new(), room: Arc::new(Room(Mutex::new(ROOM), Condvar::new())), stop: AtomicBool::new(false) });
        let language = orbiters_i18n::language();
        for _ in 0..threads {
            let (c, limits) = (coming.clone(), limits.clone());
            let work = move || {
                limits.lower_priority();
                orbiters_i18n::in_language(language, || c.work(&limits));
            };
            if std::thread::Builder::new().name("home-character-ahead".into()).spawn(work).is_err() {
                break;
            }
        }
        Self(coming)
    }

    /// Nothing more is begun.
    fn stop(&self) {
        self.0.todo.locked().clear();
        self.0.stop.store(true, Ordering::Relaxed);
    }

    /// It is there, or will be in a moment.
    fn has(&self, path: &Path) -> bool {
        self.0.here.locked().contains_key(path)
    }

    fn take(&self, path: &Path) -> Option<Whole> {
        let mut here = self.0.here.locked();
        while matches!(here.get(path), Some(None)) {
            here = self.0.came.wait_locked(here);
        }
        here.remove(path).flatten()
    }
}
impl Drop for Ahead {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Coming {
    fn work(&self, limits: &Limits) {
        /// Whatever becomes of it, nobody waits for it for ever.
        struct Promise<'a>(&'a Coming, PathBuf, Option<Whole>);
        impl Drop for Promise<'_> {
            fn drop(&mut self) {
                let path = std::mem::take(&mut self.1);
                let mut here = self.0.here.locked();
                match self.2.take() {
                    Some(made) => _ = here.insert(path, Some(made)),
                    None if std::thread::panicking() => _ = here.insert(path, Some(Err("could not be read".into()))),
                    // Stopped before it was begun: it is no picture that cannot be read, and whoever wants it reads it.
                    None => _ = here.remove(&path),
                }
                drop(here);
                self.0.came.notify_all();
            }
        }
        loop {
            let (mut promise, room) = {
                let mut todo = self.todo.locked();
                let Some(path) = todo.last().cloned() else { return };
                let Some(room) = self.room.take_now(weighs(&path)) else { return };
                todo.pop();
                self.here.locked().insert(path.clone(), None);
                (Promise(self, path, None), room)
            };
            if self.stop.load(Ordering::Relaxed) || limits.check("reading avatar pictures").is_err() {
                return;
            }
            promise.2 = Some(whole(&promise.1, limits, room));
        }
    }
}

fn is_native(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("asset"))
}

fn whole(path: &Path, limits: &Limits, room: Taken) -> Whole {
    let _t = takes("      a file decoded");
    texture::decode(path, limits.max_texture_bytes).map(|img| (img, room)).map_err(|e| e.to_string())
}

/// Of the size its head says; a Photoshop file's is not looked for.
fn weighs(path: &Path) -> u64 {
    image::image_dimensions(path).map_or(64 << 20, |(w, h)| u64::from(w) * u64::from(h) * 4)
}

impl Files {
    fn of(&mut self, guid: &str, frame: u32) -> &mut One {
        let at = self.0.iter().position(|o| o.guid == guid && o.frame == frame).unwrap_or_else(|| {
            self.0.push(One { guid: guid.into(), frame, plain: vec![], layer: None, map: false });
            self.0.len() - 1
        });
        &mut self.0[at]
    }

    pub(super) fn plain(&mut self, at: usize, guid: &str, linear: bool, side: u32) {
        self.of(guid, 0).plain.push((at, linear, side));
    }

    /// As large as the most demanding material asks: a mask or a layer is seldom seen closer.
    pub(super) fn layer(&mut self, guid: &str, frame: u32, side: u32) {
        let one = self.of(guid, frame);
        one.layer = Some(one.layer.map_or(side, |s| s.max(side)));
    }

    pub(super) fn map(&mut self, guid: &str) {
        self.of(guid, 0).map = true;
    }

    pub(super) fn read(self, loader: &mut Loader, ahead: &Ahead) -> Result<Read> {
        let limits = loader.limits;
        let mut jobs: Vec<(One, Option<PathBuf>)> = self.0.into_iter().map(|o| (loader.assets.path(&o.guid), o)).map(|(p, o)| (o, p)).collect();
        ahead.stop();
        // Those that are there first: they hold the room the others need. Then the largest, so that none is waited for at the end.
        jobs.sort_by_cached_key(|(_, p)| {
            let there = p.as_ref().is_some_and(|p| ahead.has(p));
            std::cmp::Reverse((there, p.as_ref().and_then(|p| p.metadata().ok()).map_or(0, |m| m.len())))
        });
        let done = build::in_parallel(&jobs, limits, |(one, path)| one.read(path.as_deref(), limits, ahead));
        loader.files.extend(jobs.iter().filter_map(|j| j.1.clone()));
        let mut all = Read::default();
        for ((one, _), (plain, layer, map)) in jobs.into_iter().zip(done) {
            all.plain.extend(plain);
            loader.missing.extend(all.layers_of(&one, layer));
            if let Some(map) = map {
                all.maps.insert(one.guid, map);
            }
        }
        limits.check("reading avatar pictures")?;
        Ok(all)
    }
}

/// A file as small as [`quick`] needs it, when it is there at once.
enum Soon {
    Imported(PathBuf),
    /// Not imported as its file is, or not at all, and quickly read.
    Itself(PathBuf),
    /// One of Unity's own, or no file.
    Own(Option<PathBuf>),
}
/// A file of so many bytes is quickly read.
const LITTLE: u64 = 512 << 10;

impl Files {
    /// The same of Unity's small copies; none when one of the files is not there soon.
    pub(super) fn read_small(self, loader: &mut Loader) -> Result<Option<Read>> {
        let limits = loader.limits;
        let mut jobs = vec![];
        for one in self.0 {
            let soon = match loader.assets.path(&one.guid) {
                Some(p) if !is_native(&p) => match loader.is_imported_as_it_is(&p).then(|| loader.imported(&one.guid)).flatten().filter(|_| imported::is_as_its_file(&p)) {
                    Some(f) => Soon::Imported(f),
                    None if p.metadata().is_ok_and(|m| m.len() <= LITTLE) => Soon::Itself(p),
                    None => return Ok(None),
                },
                p => Soon::Own(p),
            };
            jobs.push((one, soon));
        }
        let room = Arc::new(Room(Mutex::new(ROOM), Condvar::new()));
        let done = build::in_parallel(&jobs, limits, |(one, soon)| {
            let _t = takes("      a small picture");
            let side = |s: u32| s.min(quick::SIDE);
            let little = One { guid: one.guid.clone(), frame: one.frame, plain: one.plain.iter().map(|&(i, l, s)| (i, l, side(s))).collect(), layer: one.layer.map(side), map: one.map };
            let (path, whole): (_, Whole) = match soon {
                Soon::Imported(f) => (loader.assets.path(&one.guid), imported::small(f, quick::SIDE).map(|img| (img, room.take(0))).map_err(|e| e.to_string())),
                Soon::Itself(p) => (Some(p.clone()), whole(p, limits, room.take(0))),
                Soon::Own(p) => (p.clone(), Err("not a picture".into())),
            };
            (whole.is_err() && !matches!(soon, Soon::Own(_)), little.made(path.as_deref(), limits, move || whole))
        });
        // (A format that is not read here.)
        if done.iter().any(|d| d.0) {
            return Ok(None);
        }
        let mut all = Read::default();
        for ((one, _), (_, (plain, layer, map))) in jobs.into_iter().zip(done) {
            all.plain.extend(plain);
            all.layers_of(&one, layer);
            all.maps.extend(map.map(|m| (one.guid, m)));
        }
        limits.check("reading avatar pictures")?;
        Ok(Some(all))
    }
}

impl Read {
    fn layers_of(&mut self, one: &One, layer: Option<Made<Decoded>>) -> Option<String> {
        match layer? {
            Ok(d) => {
                self.layers.add(&one.guid, one.frame, d);
                None
            }
            Err(e) => {
                self.lost.insert(one.guid.clone());
                Some(format!("Picture {}: {e}", one.guid))
            }
        }
    }
}

type Made<T> = Result<T, String>;

/// What came of one file: the pictures of their own, the layer, the map of a surface.
type Uses = (Vec<(usize, Made<Picture>)>, Option<Made<Decoded>>, Option<Made<image::RgbaImage>>);

impl One {
    fn read(&self, path: Option<&Path>, limits: &Limits, ahead: &Ahead) -> Uses {
        self.made(path, limits, || {
            let path = path.unwrap_or(Path::new(""));
            if let Some(whole) = ahead.take(path) {
                return whole;
            }
            let room = ahead.0.room.take(weighs(path));
            limits.check("reading avatar pictures").map_err(|e| e.to_string())?;
            whole(path, limits, room)
        })
    }

    /// `whole`: the picture itself.
    fn made(&self, path: Option<&Path>, limits: &Limits, whole: impl FnOnce() -> Whole) -> Uses {
        let Some(path) = path else {
            let e = "missing picture".to_string();
            return (self.plain.iter().map(|p| (p.0, Err(e.clone()))).collect(), self.layer.map(|_| Err(e)), self.map.then(|| Err("missing surface map".into())));
        };
        // Unity's own files hold layers only; any other is one picture for all.
        let native = is_native(path);
        let whole = (!native || self.map || !self.plain.is_empty()).then(whole);
        let of_whole = || match &whole {
            Some(Ok((img, _))) => Ok(img),
            Some(Err(e)) => Err(e.clone()),
            None => Err(String::new()),
        };
        let _t = takes("      a picture written");
        let plain = self.plain.iter().map(|&(at, linear, side)| {
            let made = of_whole().and_then(|img| {
                limits.check("resizing avatar pictures").map_err(|e| e.to_string())?;
                let enc = texture::encode(img, side, true).map_err(|e| e.to_string())?;
                Ok(Picture { width: enc.width, height: enc.height, linear, data: enc.bytes })
            });
            (at, made)
        });
        let plain = plain.collect();
        let map = self.map.then(|| of_whole().map(surface::small));
        let layer = self.layer.map(|side| {
            if native {
                limits.check("reading avatar pictures").and_then(|()| Decoded::native(path, self.frame, side)).map_err(|e| e.to_string())
            } else {
                of_whole().map(|img| Decoded::of(img, true, path, side))
            }
        });
        (plain, layer, map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread that was told to stop just as it had taken a file up left it as one that could not be read: the avatar was then without
    /// that picture, and was kept so.
    #[test]
    fn a_picture_taken_up_as_the_reading_ahead_stops_is_still_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255])).save(&file).unwrap();
        for (stopped, there) in [(false, true), (true, false)] {
            let coming = Coming {
                todo: Mutex::new(vec![file.clone()]),
                here: Mutex::default(),
                came: Condvar::new(),
                room: Arc::new(Room(Mutex::new(ROOM), Condvar::new())),
                stop: AtomicBool::new(stopped),
            };
            coming.work(&Limits::default());
            let ahead = Ahead(Arc::new(coming));
            let taken = ahead.take(&file);
            assert_eq!(taken.is_some(), there, "stopped {stopped}");
            assert!(taken.is_none_or(|t| t.is_ok()));
        }
    }
}
