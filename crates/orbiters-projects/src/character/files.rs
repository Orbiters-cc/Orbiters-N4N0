//! The picture files of an avatar: each is read once, however many of its materials use it and for whatever, and made as large as each
//! of them asks. What came out of a file that is as it was comes from the character kept before ([`super::cache::Parts`]).
use super::*;
use orbiters_core::locks::*;
use paint::Decoded;
use scene::texture;
use std::cell::Cell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

/// What the avatar wants of one file.
pub(super) struct One {
    guid: String,
    frame: u32,
    /// As a picture of its own: its place among those, linear, and how large.
    plain: Vec<(usize, bool, u32)>,
    /// As a layer to paint with, and how large.
    layer: Option<u32>,
    /// As a map of a surface.
    map: bool,
}

impl One {
    pub(super) fn is(&self, guid: &str, frame: u32) -> bool {
        self.guid == guid && self.frame == frame
    }
    pub(super) fn guid(&self) -> &str {
        &self.guid
    }
    pub(super) fn frame(&self) -> u32 {
        self.frame
    }
}

#[derive(Default)]
pub(super) struct Files(Vec<One>);

/// How many bytes there may be at a time of whole pictures and of what reading them takes ([`texture::needs`]), at the most: a few very
/// large ones wait for each other.
const ROOM: u64 = 512 << 20;
/// The same of a computer that has so many left: a quarter of them. What is larger than all of it is read by itself.
fn room_of(left: Option<u64>) -> u64 {
    left.map_or(ROOM, |left| (left / 4).clamp(32 << 20, ROOM))
}

/// The memory no program uses; in Windows also no more than programs may still ask for.
fn memory_left() -> Option<u64> {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: the structure with its length set, as the call asks.
        unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
        Some(m.ullAvailPhys.min(m.ullAvailPageFile))
    }
    #[cfg(target_os = "macos")]
    return orbiters_core::mac_memory::available_memory();
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        Some(system.available_memory()).filter(|m| *m > 0)
    }
}

/// What of it is free, and all of it.
pub(super) struct Room(Mutex<u64>, Condvar, u64);
struct Taken(Arc<Room>, u64);
impl Room {
    fn new(all: u64) -> Arc<Self> {
        Arc::new(Self(Mutex::new(all), Condvar::new(), all))
    }

    fn take(self: &Arc<Self>, bytes: u64) -> Taken {
        let bytes = bytes.min(self.2);
        let mut free = self.0.locked();
        while *free < bytes {
            free = self.1.wait_locked(free);
        }
        *free -= bytes;
        Taken(self.clone(), bytes)
    }

    /// The same without waiting.
    fn take_now(self: &Arc<Self>, bytes: u64) -> Option<Taken> {
        let bytes = bytes.min(self.2);
        let mut free = self.0.locked();
        *free = free.checked_sub(bytes)?;
        Some(Taken(self.clone(), bytes))
    }
}
impl Taken {
    /// It holds no more than so many any longer.
    fn shrink(&mut self, bytes: u64) {
        let more = self.1.saturating_sub(bytes);
        self.1 -= more;
        *self.0 .0.locked() += more;
        self.0 .1.notify_all();
    }
}
impl Drop for Taken {
    fn drop(&mut self) {
        *self.0 .0.locked() += self.1;
        self.0 .1.notify_all();
    }
}

/// A picture as it is in its file, or of a very large one the two smaller sizes that are asked for ([`texture::halves`]).
struct Sizes(image::RgbaImage, Option<image::RgbaImage>);

impl Sizes {
    fn bytes(&self) -> u64 {
        (self.0.as_raw().len() + self.1.as_ref().map_or(0, |i| i.as_raw().len())) as u64
    }

    /// The one to make a picture of at most `side` of.
    fn to_make(&self, side: u32) -> &image::RgbaImage {
        self.1.as_ref().filter(|i| i.width().max(i.height()) >= side).unwrap_or(&self.0)
    }
}

type Whole = Result<(Sizes, Taken), String>;

/// Whole pictures decoded while the meshes are still being read: what the materials ask for is known before. As many as there is
/// room for; the others are decoded when it is their turn. The largest first, each by several threads.
pub(super) struct Ahead(Arc<Coming>);
struct Coming {
    now: Mutex<Now>,
    came: Condvar,
    room: Arc<Room>,
    stop: AtomicBool,
}
struct Now {
    todo: Vec<PathBuf>,
    /// None: one of the threads is at it.
    here: HashMap<PathBuf, Option<Whole>>,
    /// Threads that have nothing to do.
    free: usize,
}

impl Ahead {
    pub(super) fn new(mut files: Vec<PathBuf>, limits: &Limits) -> Self {
        files.retain(|p| !is_native(p));
        files.sort_by_cached_key(|p| p.metadata().map_or(0, |m| m.len()));
        files.dedup();
        let threads = limits.threads.max(1);
        let now = Now { todo: files, here: HashMap::new(), free: threads };
        let waiting = threads.min(now.todo.len());
        let coming = Arc::new(Coming { now: Mutex::new(now), came: Condvar::new(), room: Room::new(room_of(memory_left())), stop: AtomicBool::new(false) });
        let language = orbiters_i18n::language();
        for _ in 0..waiting {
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
        self.0.stop.store(true, Ordering::Relaxed);
        self.0.now.locked().todo.clear();
        self.0.came.notify_all();
    }

    /// It is there, or will be in a moment.
    fn has(&self, path: &Path) -> bool {
        self.0.now.locked().here.contains_key(path)
    }

    fn take(&self, path: &Path) -> Option<Whole> {
        let mut now = self.0.now.locked();
        while matches!(now.here.get(path), Some(None)) {
            now = self.0.came.wait_locked(now);
        }
        now.here.remove(path).flatten()
    }
}
impl Drop for Ahead {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Coming {
    fn work(&self, limits: &Limits) {
        /// Whatever becomes of it, nobody waits for it for ever, and its threads are free again.
        struct Promise<'a>(&'a Coming, PathBuf, Option<Whole>, Cell<usize>);
        impl Drop for Promise<'_> {
            fn drop(&mut self) {
                let path = std::mem::take(&mut self.1);
                let mut now = self.0.now.locked();
                now.free += self.3.get();
                match self.2.take() {
                    Some(made) => _ = now.here.insert(path, Some(made)),
                    None if std::thread::panicking() => _ = now.here.insert(path, Some(Err("could not be read".into()))),
                    // Stopped before it was begun: it is no picture that cannot be read, and whoever wants it reads it.
                    None => _ = now.here.remove(&path),
                }
                drop(now);
                self.0.came.notify_all();
            }
        }
        loop {
            let mut now = self.now.locked();
            let (mut promise, room) = loop {
                let Some(path) = now.todo.last().cloned() else { return };
                if now.free > 0 {
                    let (weight, pixels) = texture::needs(&path);
                    if let Some(room) = self.room.take_now(weight) {
                        now.todo.pop();
                        now.here.insert(path.clone(), None);
                        let threads = scene::png::threads_for(path.metadata().map_or(0, |m| m.len()), pixels).min(now.free);
                        now.free -= threads;
                        break (Promise(self, path, None, Cell::new(threads)), room);
                    }
                }
                now = self.came.wait_locked(now);
            };
            drop(now);
            if self.stop.load(Ordering::Relaxed) || limits.check("reading avatar pictures").is_err() {
                return;
            }
            let made = whole(&promise.1, limits, room, promise.3.get(), &|| {
                self.now.locked().free += promise.3.replace(1) - 1;
                self.came.notify_all();
            });
            promise.2 = Some(made);
        }
    }
}

fn is_native(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("asset"))
}

fn whole(path: &Path, limits: &Limits, mut room: Taken, threads: usize, alone: &dyn Fn()) -> Whole {
    let _t = takes("      a file decoded");
    let (large, small) = texture::decode_in_parts(path, limits, threads, alone).map_err(|e| e.to_string())?;
    let sizes = Sizes(large, small);
    room.shrink(sizes.bytes());
    Ok((sizes, room))
}

/// Where a file is read from.
pub(super) enum From<'a> {
    /// Its path, whether it is there already, and how large it is.
    Whole(Option<PathBuf>, &'a Ahead, bool, u64),
    Soon(Option<PathBuf>, Soon, Arc<Room>),
}

impl From<'_> {
    pub(super) fn holds_room(&self) -> bool {
        matches!(self, Self::Whole(_, _, true, _))
    }

    pub(super) fn bytes(&self) -> u64 {
        if let Self::Whole(.., bytes) = self { *bytes } else { 0 }
    }

    fn path(&self) -> Option<&Path> {
        let (Self::Whole(path, ..) | Self::Soon(path, ..)) = self;
        path.as_deref()
    }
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

    /// Each with its path; from now on `ahead` begins nothing more.
    pub(super) fn whole<'a>(self, loader: &mut Loader, ahead: &'a Ahead) -> Vec<(One, From<'a>)> {
        ahead.stop();
        let mut jobs: Vec<_> = self.0.into_iter().map(|one| {
            let path = loader.assets.path(&one.guid);
            let bytes = path.as_ref().and_then(|p| p.metadata().ok()).map_or(0, |m| m.len());
            let there = path.as_ref().is_some_and(|p| ahead.has(p));
            (one, From::Whole(path, ahead, there, bytes))
        }).collect();
        jobs.sort_by_key(|(_, from)| std::cmp::Reverse((from.holds_room(), from.bytes())));
        loader.files.extend(jobs.iter().filter_map(|j| Some(j.1.path()?.to_path_buf())));
        jobs
    }
}

/// A file as small as [`quick`] needs it, when it is there at once.
pub(super) enum Soon {
    Imported(PathBuf),
    /// Not imported as its file is, or not at all, and quickly read.
    Itself,
    /// One of Unity's own, or no file.
    Own,
}
/// A file of so many bytes is quickly read.
const LITTLE: u64 = 512 << 10;

impl Files {
    /// The same of Unity's small copies; none when one of the files is not there soon.
    pub(super) fn small<'a>(self, loader: &mut Loader) -> Option<Vec<(One, From<'a>)>> {
        let room = Room::new(ROOM);
        let side = |s: u32| s.min(quick::SIDE);
        self.0.into_iter().map(|one| {
            let path = loader.assets.path(&one.guid);
            let soon = match path.clone() {
                Some(p) if !is_native(&p) => match loader.is_imported_as_it_is(&p).then(|| loader.imported(&one.guid)).flatten().filter(|_| imported::is_as_its_file(&p)) {
                    Some(f) => Soon::Imported(f),
                    None if p.metadata().is_ok_and(|m| m.len() <= LITTLE) => Soon::Itself,
                    None => return None,
                },
                _ => Soon::Own,
            };
            let one = One { plain: one.plain.into_iter().map(|(i, l, s)| (i, l, side(s))).collect(), layer: one.layer.map(side), ..one };
            Some((one, From::Soon(path, soon, room.clone())))
        }).collect()
    }
}

pub(super) type Made<T> = Result<T, String>;

/// What comes of one file: a picture of its own, a layer, the map of a surface.
pub(super) enum Came {
    Plain(usize, Made<Picture>),
    Layer(Made<Decoded>),
    Map(Made<image::RgbaImage>),
}

impl One {
    /// Reads it, and gives all that comes of it as soon as it is there: first what others wait for. False when it was to be there soon,
    /// and is not of a kind that is read here.
    pub(super) fn made(&self, from: &From, limits: &Limits, mut give: impl FnMut(Came)) -> bool {
        let path = from.path();
        // Unity's own files hold layers only; any other is one picture for all.
        let native = path.is_some_and(is_native);
        let whole: Whole = match (from, path) {
            (_, None) => Err("missing picture".into()),
            (From::Soon(_, Soon::Imported(file), room), _) => {
                let _t = takes("      a small picture");
                imported::small(file, quick::SIDE).map(|img| (Sizes(img, None), room.take(0))).map_err(|e| e.to_string())
            }
            (From::Soon(_, Soon::Itself, room), Some(path)) => {
                let _t = takes("      a small picture");
                texture::decode(path, limits.max_texture_bytes).map(|img| (Sizes(img, None), room.take(0))).map_err(|e| e.to_string())
            }
            (From::Soon(_, Soon::Own, _), _) => Err("not a picture".into()),
            (From::Whole(..), _) if native && !self.map && self.plain.is_empty() => Err(String::new()),
            (From::Whole(_, ahead, ..), Some(path)) => ahead.take(path).unwrap_or_else(|| {
                let room = ahead.0.room.take(texture::needs(path).0);
                limits.check("reading avatar pictures").map_err(|e| e.to_string())?;
                self::whole(path, limits, room, limits.threads.min(4), &|| ())
            }),
        };
        if whole.is_err() && matches!(from, From::Soon(_, Soon::Imported(_) | Soon::Itself, _)) {
            return false;
        }
        let of_whole = |side: u32| whole.as_ref().map(|w| w.0.to_make(side)).map_err(Clone::clone);
        if let Some(side) = self.layer {
            let _t = takes("      a layer made");
            give(Came::Layer(match path {
                Some(path) if native => limits.check("reading avatar pictures").and_then(|()| Decoded::native(path, self.frame, side)).map_err(|e| e.to_string()),
                Some(path) => of_whole(side).map(|img| Decoded::of(img, true, path, side)),
                None => Err("missing picture".into()),
            }));
        }
        if self.map {
            give(Came::Map(if path.is_some() { of_whole(1024).map(surface::small) } else { Err("missing surface map".into()) }));
        }
        for &(at, linear, side) in &self.plain {
            let _t = takes("      a picture written");
            give(Came::Plain(at, of_whole(side).and_then(|img| {
                limits.check("resizing avatar pictures").map_err(|e| e.to_string())?;
                let enc = texture::encode(img, side, true).map_err(|e| e.to_string())?;
                Ok(Picture { width: enc.width, height: enc.height, linear, data: enc.bytes })
            })));
        }
        true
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
                now: Mutex::new(Now { todo: vec![file.clone()], here: HashMap::new(), free: 1 }),
                came: Condvar::new(),
                room: Room::new(ROOM),
                stop: AtomicBool::new(stopped),
            };
            coming.work(&Limits::default());
            assert_eq!(coming.now.locked().free, 1);
            let ahead = Ahead(Arc::new(coming));
            let taken = ahead.take(&file);
            assert_eq!(taken.is_some(), there, "stopped {stopped}");
            assert!(taken.is_none_or(|t| t.is_ok()));
        }
    }

    /// However many ask at once, no more is given than there is; what is larger than all of it gets all of it, when nobody else has any.
    #[test]
    fn no_more_room_is_taken_than_there_is() {
        let room = Room::new(1000);
        let held = Mutex::new((0, 0));
        std::thread::scope(|s| {
            for t in 0..8u64 {
                let (room, held) = (&room, &held);
                s.spawn(move || {
                    for i in 0..200u64 {
                        let bytes = (t * 131 + i * 77) % 900 + if (t + i) % 9 == 0 { 5000 } else { 1 };
                        let mut taken = if i % 3 == 0 {
                            let Some(taken) = room.take_now(bytes) else { continue };
                            taken
                        } else {
                            room.take(bytes)
                        };
                        assert_eq!(taken.1, bytes.min(1000));
                        let mut now = held.locked();
                        *now = (now.0 + taken.1, now.1.max(now.0 + taken.1));
                        assert!(now.0 <= 1000);
                        now.0 -= taken.1 - taken.1.min(300);
                        drop(now);
                        taken.shrink(300);
                        held.locked().0 -= taken.1;
                        drop(taken);
                    }
                });
            }
        });
        assert_eq!((*room.0.locked(), held.locked().1), (1000, 1000));
    }

    #[test]
    fn a_file_larger_than_all_the_room_is_read_all_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = ["a.png", "b.png", "c.png"].map(|n| dir.path().join(n));
        let img = image::RgbaImage::from_fn(300, 200, |x, y| image::Rgba([x as u8, y as u8, (x * y) as u8, 255]));
        files.iter().for_each(|f| img.save(f).unwrap());
        let room = Room::new(1000);
        assert!(texture::needs(&files[0]).0 > 300 * 200 * 4);
        let now = Now { todo: files.to_vec(), here: HashMap::new(), free: 4 };
        let ahead = Ahead(Arc::new(Coming { now: Mutex::new(now), came: Condvar::new(), room: room.clone(), stop: AtomicBool::new(false) }));
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| ahead.0.work(&Limits::default()));
            }
            while !ahead.0.now.locked().here.values().any(Option::is_some) {
                std::thread::yield_now();
            }
            ahead.stop();
        });
        // Those that hold room come first, as in the shop.
        files.sort_by_key(|f| !ahead.has(f));
        assert_eq!(files.iter().filter(|f| ahead.has(f)).count(), 1);
        for f in &files {
            let whole = ahead.take(f).unwrap_or_else(|| self::whole(f, &Limits::default(), room.take(texture::needs(f).0), 1, &|| ()));
            assert!(whole.is_ok_and(|w| w.0 .0 == img && w.1 .1 == 1000));
        }
        assert_eq!(*room.0.locked(), 1000);
    }

    #[test]
    fn the_room_follows_the_memory_that_is_left() {
        assert_eq!([None, Some(30 << 30), Some(1 << 30), Some(64 << 20), Some(0)].map(room_of), [512 << 20, 512 << 20, 256 << 20, 32 << 20, 32 << 20]);
        assert!(memory_left().is_some_and(|m| m > 0));
    }

    #[test]
    fn a_very_large_picture_is_kept_in_the_sizes_it_is_asked_for_in() {
        let mut n = 7u32;
        let img = image::RgbaImage::from_fn(4096, 8, |_, _| {
            n = n.wrapping_mul(1664525).wrapping_add(1013904223);
            image::Rgba(n.to_be_bytes())
        });
        let (two, one) = texture::two_smaller(&img, texture::halves(4096, 8).unwrap()).unwrap();
        let sizes = Sizes(two, Some(one));
        for side in [2048, 1024] {
            assert_eq!(sizes.to_make(side).width(), side);
            assert_eq!(texture::encode(sizes.to_make(side), side, true).unwrap().bytes, texture::encode(&img, side, true).unwrap().bytes);
        }
        assert!(surface::small(sizes.to_make(1024)) == surface::small(&img));
        assert!(sizes.bytes() < 4096 * 8 * 4 / 2);
        // One that is not halved to the last bit stays as it is.
        assert_eq!((texture::halves(4096, 6), texture::halves(3000, 8)), (None, None));
    }
}
