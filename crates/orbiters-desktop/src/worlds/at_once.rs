//! VRChat's pictures kept on this computer, in the very frame that asks for them (REQUEST28: "so I never see any loading or
//! unloaded pictures"), and one texture of each for every page of a window.
//!
//! A frame reads them itself within a budget: the first frames of a window all of what they show, later ones a few small
//! copies (a scroll's next rows); what does not fit comes from the loader threads a frame or two later. The textures are kept
//! by name and not by page or session: the sign-in's state changing, another page opened, change nothing of what is shown.

use orbiters_core::locks::*;
use super::profile_pictures::{Kept, Profiles, Size};
use super::Picture;
use crate::overlay::PaintTextures;
use egui::{ColorImage, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// What the first frames that ask may take together (a screen of rows, cards and banners), and how many those are.
const FIRST: Duration = Duration::from_millis(120);
const FIRST_FRAMES: u32 = 4;
/// What each later frame may.
const EACH: Duration = Duration::from_millis(4);
/// The longest a frame waits for one of them. A small file takes a fraction of a millisecond; on a disk that is full or busy it can take
/// seconds, and those are never the frame's (batch 1239: a page took 5.6 s to draw once).
const SLOWEST: Duration = Duration::from_millis(40);
/// Textures kept for every page, at most: the ones asked longest ago go (a page that shows one keeps its own hold of it).
const TEXTURES_MAX: usize = 16 << 20;

#[derive(Default)]
struct Budget {
    frame: f64,
    frames: u32,
    spent: Duration,
}

#[cfg(not(test))]
fn budget<R>(f: impl FnOnce(&mut Budget) -> R) -> R {
    static BUDGET: Mutex<Budget> = Mutex::new(Budget { frame: f64::NEG_INFINITY, frames: 0, spent: Duration::ZERO });
    f(&mut BUDGET.locked())
}
/// Tests draw on many threads at once: each has its own.
#[cfg(test)]
fn budget<R>(f: impl FnOnce(&mut Budget) -> R) -> R {
    thread_local! {
        static BUDGET: std::cell::RefCell<Budget> = const { std::cell::RefCell::new(Budget { frame: f64::NEG_INFINITY, frames: 0, spent: Duration::ZERO }) };
    }
    BUDGET.with(|b| f(&mut b.borrow_mut()))
}

#[cfg(test)]
thread_local! {
    /// What each read costs this test's budget instead of the time it took (a test that counts reads, not the computer's speed).
    static CHARGE: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

/// What each read of this thread costs its budget: counted work, not time (batch 1214: thirty kept pictures read in more than
/// the first frames' 120 ms on a loaded computer, and the test of "in the very frame" failed on the computer's speed).
#[cfg(test)]
pub(crate) fn charge_each(cost: Option<Duration>) {
    CHARGE.with(|c| c.set(cost));
}

fn charged(took: Duration) -> Duration {
    #[cfg(test)]
    if let Some(cost) = CHARGE.with(std::cell::Cell::get) {
        return cost;
    }
    took
}

type Work = Box<dyn FnOnce() + Send>;

/// The thread that reads for the frames, one thing at a time, and whether it is at one that a frame stopped waiting for.
struct Reader {
    to: std::sync::mpsc::Sender<Work>,
    late: Arc<AtomicBool>,
}

impl Reader {
    fn new() -> Option<Reader> {
        let (to, work) = std::sync::mpsc::channel::<Work>();
        std::thread::Builder::new().name("kept-pictures".into()).spawn(move || work.into_iter().for_each(|w| w())).ok()?;
        Some(Reader { to, late: Arc::default() })
    }

    /// What `f` finds, waited for `most` at most. None: later than that, or one before it still is; what it finds then is let go.
    fn within<T: Send + 'static>(&self, most: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        if self.late.load(Ordering::Acquire) {
            return None;
        }
        let (tell, found) = std::sync::mpsc::sync_channel(1);
        let late = self.late.clone();
        self.to.send(Box::new(move || {
            let out = f();
            let _ = tell.send(out);
            late.store(false, Ordering::Release);
        })).ok()?;
        match found.recv_timeout(most) {
            Ok(out) => Some(out),
            Err(_) => {
                self.late.store(true, Ordering::Release);
                // It may have ended between the two: then nothing is late.
                let out = found.try_recv().ok()?;
                self.late.store(false, Ordering::Release);
                Some(out)
            }
        }
    }
}

fn reader() -> Option<&'static Reader> {
    static READER: OnceLock<Option<Reader>> = OnceLock::new();
    READER.get_or_init(Reader::new).as_ref()
}

/// `f`, when the frame of `now` (egui's clock) has time left for it; `first_only`: only in the first frames (what decodes
/// in milliseconds, not in a fraction of one). It is read beside the frame, which waits [`SLOWEST`] for it at most: then the loaders
/// read it, as what a frame has no time for.
pub fn read<T: Send + 'static>(now: f64, first_only: bool, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let left = budget(|b| {
        if b.frame != now {
            b.frame = now;
            b.frames = b.frames.saturating_add(1);
            if b.frames > FIRST_FRAMES {
                b.spent = Duration::ZERO;
            }
        }
        let first = b.frames <= FIRST_FRAMES;
        b.spent < if first { FIRST } else { EACH } && (first || !first_only)
    });
    if !left {
        return None;
    }
    let from = Instant::now();
    // Tests count what is read, whatever the computer's load.
    let out = if cfg!(test) { Some(f()) } else { reader().and_then(|r| r.within(SLOWEST, f)) };
    let took = charged(from.elapsed());
    budget(|b| b.spent += took);
    out
}

/// The next frames are a window's first again (tests, pictures of the page: each stands for a start).
pub fn start_again() {
    budget(|b| *b = Budget { frame: f64::NEG_INFINITY, ..Budget::default() });
    textures().clear();
}

/// The bytes of the textures kept for every page (tests, the lists bench).
#[cfg(test)]
pub fn held_bytes() -> usize {
    textures().values().map(|t| t.texture.byte_size()).sum()
}

struct Texture {
    texture: TextureHandle,
    used: Instant,
}

/// By the interface they are of (a texture is one interface's alone: what holds it keeps that interface's textures, so its
/// address is never another's) and their name.
type Textures = HashMap<(usize, String), Texture>;

#[cfg(not(test))]
fn textures() -> std::sync::MutexGuard<'static, Textures> {
    static TEXTURES: OnceLock<Mutex<Textures>> = OnceLock::new();
    TEXTURES.get_or_init(Mutex::default).locked()
}

/// Tests draw on many threads at once: each has its own (another test's page of another account cleared this one's).
#[cfg(test)]
fn textures() -> std::sync::MutexGuard<'static, Textures> {
    thread_local!(static TEXTURES: &'static Mutex<Textures> = Box::leak(Box::new(Mutex::new(Textures::new()))));
    TEXTURES.with(|t| *t).locked()
}

/// What names a picture of VRChat's, whatever page, sign-in state or address asks; none for other pictures.
pub fn name(picture: &Picture) -> Option<String> {
    Some(match picture {
        Picture::Profile { scope, url, .. } => face_name(scope, url),
        Picture::World { world_id, url, .. } | Picture::Remote { world_id, url, large: false } | Picture::RemoteKept { world_id, url } => format!("r {}", super::remote_file_name(world_id, url, false)),
        Picture::Avatar { avatar_id, url, .. } => format!("a {}", super::remote_file_name(avatar_id, url, false)),
        Picture::Wide { scope, url } => wide_name(&scope.account()?, url),
        // Orbiters' pictures kept at the size shown, by what they are and whose (batch 1230).
        p => format!("o {}", super::kept_shown::of(p)?.0),
    })
}

fn face_name(scope: &crate::controller::vrchat_data::Scope, url: &str) -> String {
    format!("f {:?} {}", scope.account(), super::profile_pictures::picture_key(url))
}

fn wide_name(account: &super::profile_pictures::Account, url: &str) -> String {
    format!("w {account:?} {}", super::profile_pictures::picture_key(url))
}

/// The texture of that name, when it is here.
pub fn texture(of: &PaintTextures, name: &str) -> Option<TextureHandle> {
    let mut all = textures();
    let t = all.get_mut(&(of.id(), name.to_string()))?;
    t.used = Instant::now();
    Some(t.texture.clone())
}

/// Releases all globally cached textures belonging to `ctx` (e.g. when the window is minimized, occluded, or in VR).
pub fn clear_for(ctx: &egui::Context) -> usize {
    let id = PaintTextures::of(ctx).id();
    let mut all = textures();
    let before = all.len();
    all.retain(|(ctx_id, _), _| *ctx_id != id);
    if all.is_empty() {
        all.shrink_to_fit();
    }
    before - all.len()
}

/// The account on show is `account` now: another's pictures leave this process's memory (its files stay its own).
pub fn account_is(account: Option<&super::profile_pictures::Account>) {
    let ours = account.map(|a| format!(" {:?} ", Some(a)));
    let wide = account.map(|a| format!("w {a:?} "));
    textures().retain(|(_, name), _| match name.as_bytes().first() {
        Some(b'f') => name.starts_with("f None ") || ours.as_ref().is_some_and(|o| name.starts_with(&format!("f{o}"))),
        Some(b'w') => wide.as_ref().is_some_and(|w| name.starts_with(w)),
        _ => true,
    });
    super::profile_pictures::only(account);
}

pub fn keep(of: &PaintTextures, name: String, texture: &TextureHandle) {
    let mut all = textures();
    all.insert((of.id(), name), Texture { texture: texture.clone(), used: Instant::now() });
    let mut total: usize = all.values().map(|t| t.texture.byte_size()).sum();
    if total <= TEXTURES_MAX {
        return;
    }
    let mut by_use: Vec<(Instant, (usize, String), usize)> = all.iter().map(|(k, t)| (t.used, k.clone(), t.texture.byte_size())).collect();
    by_use.sort();
    for (used, k, size) in by_use {
        // What was asked a moment ago is on screen.
        if total <= TEXTURES_MAX / 4 * 3 || used.elapsed() < Duration::from_secs(2) {
            break;
        }
        all.remove(&k);
        total -= size;
    }
}

/// The picture as kept on this computer, read now: itself (`true`), or a person's before it.
pub fn kept(picture: &Picture, now: f64) -> Option<(ColorImage, bool)> {
    match picture {
        Picture::Profile { scope, url, user } => {
            let (account, url, user) = (scope.account(), url.clone(), user.clone());
            match read(now, false, move || Profiles::of(account.as_ref()).now(&url, user.as_deref(), Size::Face))? {
                Kept::Exact(image) => Some((image, true)),
                Kept::Older(image) => Some((image, false)),
                Kept::Nothing => None,
            }
        }
        Picture::World { world_id, url, .. } | Picture::RemoteKept { world_id, url } => {
            let (id, url) = (world_id.clone(), url.clone());
            read(now, true, move || super::kept_world(&id, &url))?.map(|i| (i, true))
        }
        Picture::Remote { world_id, url, large: false } => {
            let (id, url) = (world_id.clone(), url.clone());
            read(now, true, move || super::public_api().1.then(|| super::kept_world(&id, &url)).flatten())?.map(|i| (i, true))
        }
        Picture::Avatar { avatar_id, url, .. } => {
            let (id, url) = (avatar_id.clone(), url.clone());
            read(now, true, move || super::kept_avatar(&id, &url))?.map(|i| (i, true))
        }
        Picture::Wide { scope, url } => {
            let (account, url) = (scope.account(), url.clone());
            match read(now, false, move || Profiles::of(account.as_ref()).now(&url, None, Size::Wide))? {
                Kept::Exact(image) => Some((image, true)),
                _ => None,
            }
        }
        // Exact, or shown until it is read again in this run (an event's cover, a shared capture).
        p if super::kept_shown::of(p).is_some() && super::public_api().1 => {
            let p = p.clone();
            read(now, true, move || super::kept_shown::read(&p))?
        }
        _ => None,
    }
}

/// A wide picture (a group's banner, its icon) as it is here.
pub enum Wide {
    Ready(TextureHandle),
    /// Kept, and this frame has no time left: at the next one.
    Later,
    No,
}

/// The wide picture at `url` of the account of `scope`, without the network.
pub fn wide(ctx: &egui::Context, scope: &crate::controller::vrchat_data::Scope, url: &str) -> Wide {
    let Some(account) = scope.account() else { return Wide::No };
    let of = PaintTextures::of(ctx);
    let name = wide_name(&account, url);
    if let Some(t) = texture(&of, &name) {
        return Wide::Ready(t);
    }
    let profiles = Profiles::of(Some(&account));
    if !profiles.has(url, Size::Wide) {
        return Wide::No;
    }
    let asked = url.to_string();
    match read(ctx.input(|i| i.time), false, move || profiles.now(&asked, None, Size::Wide)) {
        Some(Kept::Exact(image)) => {
            let t = of.load_texture(format!("kept {name}"), image, TextureOptions::LINEAR); // i18n: not shown (a texture's name)
            keep(&of, name, &t);
            Wide::Ready(t)
        }
        Some(_) => Wide::No,
        None => {
            ctx.request_repaint();
            Wide::Later
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file that takes seconds is not the frame's: it goes on without it, asks for nothing more meanwhile, and reads again after.
    #[test]
    fn a_read_that_hangs_is_left_behind() {
        let reader = Reader::new().unwrap();
        let slow = Duration::from_secs(20);
        assert_eq!(reader.within(slow, || 7), Some(7));
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let from = Instant::now();
        assert_eq!(reader.within(Duration::from_millis(20), move || wait.recv().is_ok()), None);
        assert_eq!(reader.within(slow, || 8), None, "one is still under way");
        assert!(from.elapsed() < Duration::from_secs(10));
        go.send(()).unwrap();
        let until = Instant::now() + slow;
        while reader.within(slow, || 9) != Some(9) {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn the_first_frames_read_a_screen_and_later_ones_a_little() {
        start_again();
        // What a read takes, made up.
        let took = |ms: u64| budget(|b| b.spent += Duration::from_millis(ms));
        let read = |now: f64, first_only: bool| super::read(now, first_only, || ()).is_some();
        assert!(read(1.0, true), "a first frame reads all it shows");
        took(60);
        assert!(read(1.0, true) && read(2.0, false), "while there is time");
        took(70);
        assert!(!read(2.0, false) && !read(3.0, false), "the first frames' time is over");
        let _ = read(4.0, false);
        assert!(!read(5.0, true), "what takes long is the loaders' from here on");
        assert!(read(5.0, false));
        took(6);
        assert!(!read(5.0, false));
        assert!(read(6.0, false), "each frame has its own");
        start_again();
    }

    /// A picture kept is in the very frame that asks, for every page and whatever the sign-in's state is by then.
    #[test]
    fn a_kept_picture_is_in_the_frame_that_asks() {
        use crate::controller::vrchat_data::Scope;
        use orbiters_core::vrchat_store as store;
        use orbiters_core::launcher::VerifiedFor;
        let member = uuid::Uuid::new_v4().simple().to_string();
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        snap.vrchat_login.restoring = true;
        snap.vrchat_login.verified_for = Some(VerifiedFor { epoch: 1, member, user: Some("usr_test".into()) });
        let connecting = Scope::of(&snap);
        let account = connecting.account().expect("on its way back as that account");
        let url = |n: u32| format!("https://api.vrchat.cloud/api/1/file/file_00000000-0000-4000-8000-00000028{n:04}/1/file");
        let image = image::RgbaImage::from_pixel(64, 64, image::Rgba([9, 200, 90, 255]));
        let picture = |scope: &Scope, n: u32| Picture::Profile { scope: scope.clone(), url: url(n), user: None };
        let of = Profiles::of(Some(&account));
        assert!(!of.keep(&url(1), None, &image), "nothing of an account is kept before VRChat said it is there");
        assert!(store::begin(&store::root(), &account));
        assert!((0..30).all(|n| of.keep(&url(n), None, &image)) && of.keep_sent(&url(40), Size::Wide, &image, b"sent"));
        start_again();
        // A read costs 1 ms here: thirty fit in the first frames' budget whatever the computer's load (what the frame reads is
        // the question, not how fast this computer reads it).
        super::charge_each(Some(Duration::from_millis(1)));
        let ctx = egui::Context::default();
        let textures = PaintTextures::of(&ctx);
        let mut page = super::super::Pictures::new(&ctx);
        for n in 0..30 {
            assert!(page.get_at(&textures, 1.0, &picture(&connecting, n)).is_some(), "{n}");
        }
        assert!(!page.started() && !page.loading(), "no loader was needed");
        // Signed in (another scope), and another page: the same texture.
        snap.vrchat_login.user = Some(orbiters_core::vrchat_api::User { id: "usr_test".into(), ..Default::default() });
        (snap.vrchat_login.allowed, snap.vrchat_login.revision) = (true, 7);
        let signed_in = Scope::of(&snap);
        let first = page.get_at(&textures, 1.0, &picture(&connecting, 3)).unwrap().id();
        let mut other = super::super::Pictures::new(&ctx);
        assert_eq!(page.get_at(&textures, 9.0, &picture(&signed_in, 3)).map(|t| t.id()), Some(first));
        assert_eq!(other.get_at(&textures, 9.0, &picture(&signed_in, 3)).map(|t| t.id()), Some(first));
        // Another account's: not there.
        snap.vrchat_login.verified_for = Some(VerifiedFor { epoch: 1, member: uuid::Uuid::new_v4().simple().to_string(), user: Some("usr_test".into()) });
        let stranger = Scope::of(&snap);
        assert!(other.get_at(&textures, 10.0, &picture(&stranger, 3)).is_none());
        assert!(matches!(wide(&ctx, &connecting, &url(40)), Wide::Ready(_)) && matches!(wide(&ctx, &stranger, &url(40)), Wide::No) && matches!(wide(&ctx, &connecting, &url(41)), Wide::No));
        // Another account on show: nothing of this one stays in memory.
        let here = |scope: &Scope| texture(&textures, &face_name(scope, &url(3))).is_some();
        assert!(here(&connecting));
        account_is(Some(&account));
        assert!(here(&connecting) && matches!(wide(&ctx, &connecting, &url(40)), Wide::Ready(_)));
        account_is(stranger.account().as_ref());
        assert!(!here(&connecting));
        assert!(store::forget(&store::root(), Some("usr_test")) || !store::there(&store::root(), &account));
        start_again();
    }
}
