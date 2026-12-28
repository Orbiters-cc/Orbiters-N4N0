//! A video of the person's own playing behind the window's pages (batch 1232 B2): looped, without its sound, decoded by the
//! app's own video path (`orbiters_video::player`: Media Foundation on Windows, with the graphics card's decoder when the
//! video is large, AVFoundation on a Mac). Its pictures are taken on a thread of its own, blurred there when a blur is
//! asked (at a small working size: `wallpaper_picture::treated`), and handed to the window, which asks for a frame for each,
//! at most [`MOST_FPS`] a second.
//!
//! It plays only while the window may move ([`crate::appearance::Motion::moves`]): the window says so at each frame it draws;
//! when it stops drawing (hidden, minimised, at rest) the thread pauses the video within [`HEARTBEAT`], and the window keeps
//! the last picture it had. That picture is kept on the disk too ([`wallpaper_picture::keep_last`]), for a window or a menu
//! opened while nothing plays; and a video paused for [`CLOSED_AFTER`] gives its decoder back (some 100 MB for a 720p one),
//! to go on from the same picture when it plays again.
//!
//! It plays at the speed asked ([`CustomLook::speed`]), changed as it plays. Slowed down to fewer than [`SMOOTH_FPS`] pictures a second, each
//! turns into the next instead of standing until it.

use crate::wallpaper_picture;
use egui::{Color32, ColorImage};
use orbiters_core::appearance::CustomLook;
use orbiters_video::player::{DecodedFrame, VideoPlayer};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most pictures a second the background shows: a video at more is shown at this rate (the window draws itself whole for
/// each).
pub const MOST_FPS: f64 = 30.0;
/// Slowed down to fewer pictures a second than this, the video's pictures turn into each other.
pub const SMOOTH_FPS: f64 = 20.0;
/// The longest the long side of an unblurred picture handed to the window: a 1440p screen's.
pub const LONGEST: u32 = 2560;
/// How long without a frame of the window before the video pauses.
pub const HEARTBEAT: Duration = Duration::from_millis(400);
/// How long it stays paused before its decoder is given back.
pub const CLOSED_AFTER: Duration = Duration::from_secs(5);
/// How long after a failure (a busy decoder, a computer that slept, a file that is gone) the video is opened again: twice as long after each
/// more, [`LAST_RETRY`] at most.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(30);

/// What the thread and the window share.
struct Shared {
    /// The window's last frame that let it move (milliseconds of this process's clock), or 0.
    moving_at: AtomicU64,
    /// The newest picture, not taken yet.
    next: Mutex<Option<ColorImage>>,
    /// The brightest its words lie on so far (a picture's peak never goes down: words stay readable over any of them).
    peak: Mutex<Color32>,
    stop: AtomicBool,
    /// Pictures the window took.
    taken: AtomicU64,
    /// How fast it plays (an `f32`'s bits).
    speed: AtomicU32,
    /// Where in the video its newest picture is, in seconds (an `f64`'s bits).
    at: AtomicU64,
    /// Whether a decoder is open.
    open: AtomicBool,
    /// How long it stays paused before its decoder is given back, in milliseconds ([`CLOSED_AFTER`]).
    closes_after: AtomicU64,
}

/// A video playing behind the pages, while it lives.
pub struct LiveVideo {
    pub name: String,
    pub look: CustomLook,
    /// The longest side of its pictures, when what is laid over them needs no more than that.
    pub most: Option<u32>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn now_ms() -> u64 {
    static FROM: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    FROM.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Whether a frame at `now` that lets it move, after one at `before` (0: none that did), may find the video's thread asleep. The clock starts with
/// the first frame: by the time passed alone, one that slept already then was woken by none of the frames after it.
fn wakes(before: u64, now: u64) -> bool {
    before == 0 || now.saturating_sub(before) > HEARTBEAT.as_millis() as u64 / 2
}

impl LiveVideo {
    /// Starts it for the kept video `name` from `at` seconds in, blurred as `look` asks, no longer than `most`; `peak` that of the picture shown until then;
    /// `woken` for each picture.
    pub fn start(name: &str, look: CustomLook, most: Option<u32>, peak: Color32, at: f64, woken: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        Self::start_with(name, look, most, peak, at, woken, |path| VideoPlayer::open(path.to_path_buf(), false, None, Arc::new(|| {})), FIRST_RETRY)
    }

    /// [`Self::start`] by what opens the video, and how long after a first failure it does again.
    #[allow(clippy::too_many_arguments)]
    fn start_with(
        name: &str,
        look: CustomLook,
        most: Option<u32>,
        peak: Color32,
        at: f64,
        woken: impl Fn() + Send + Sync + 'static,
        opens: impl FnMut(&Path) -> anyhow::Result<VideoPlayer> + Send + 'static,
        first_retry: Duration,
    ) -> Option<Self> {
        let path = wallpaper_picture::path_of(name)?;
        let shared = Arc::new(Shared {
            moving_at: AtomicU64::new(0),
            next: Mutex::new(None),
            peak: Mutex::new(peak),
            stop: AtomicBool::new(false),
            taken: AtomicU64::new(0),
            speed: AtomicU32::new(look.speed.to_bits()),
            at: AtomicU64::new(at.to_bits()),
            open: AtomicBool::new(false),
            closes_after: AtomicU64::new(CLOSED_AFTER.as_millis() as u64),
        });
        let (to, l) = (shared.clone(), look);
        let kept = name.to_string();
        let thread = std::thread::Builder::new().name("background video".into()).spawn(move || run(path, l, most.unwrap_or(LONGEST), kept, to, woken, opens, Failures::new(first_retry))).ok()?; // i18n: not shown (a thread's name)
        Some(Self { name: name.to_string(), look, most, shared, thread: Some(thread) })
    }

    /// The window drew a frame in which it may move (or not): it plays, or pauses within [`HEARTBEAT`].
    pub fn beat(&self, moves: bool) {
        let now = now_ms();
        let before = self.shared.moving_at.swap(if moves { now } else { 0 }, Ordering::Relaxed);
        // Its thread sleeps for good before the first one, and once the decoder is closed.
        if moves && wakes(before, now) {
            if let Some(t) = &self.thread {
                t.thread().unpark();
            }
        }
    }

    /// How fast it plays from now on.
    pub fn set_speed(&self, speed: f32) {
        self.shared.speed.store(speed.to_bits(), Ordering::Relaxed);
    }

    /// The newest picture since the last call.
    pub fn take(&self) -> Option<ColorImage> {
        let image = self.shared.next.lock().ok()?.take();
        if image.is_some() {
            self.shared.taken.fetch_add(1, Ordering::Relaxed);
        }
        image
    }

    /// How many pictures the window took so far.
    pub fn taken(&self) -> u64 {
        self.shared.taken.load(Ordering::Relaxed)
    }

    /// Where in the video its newest picture is, in seconds.
    pub fn at(&self) -> f64 {
        f64::from_bits(self.shared.at.load(Ordering::Relaxed))
    }

    /// Whether it holds a decoder now.
    pub fn is_open(&self) -> bool {
        self.shared.open.load(Ordering::Relaxed)
    }

    pub fn peak(&self) -> Color32 {
        self.shared.peak.lock().map_or(Color32::WHITE, |p| *p)
    }

    /// Tests: another time than [`CLOSED_AFTER`].
    #[cfg(all(test, any(windows, target_os = "macos")))]
    pub fn close_after(&self, paused: Duration) {
        self.shared.closes_after.store(paused.as_millis() as u64, Ordering::Relaxed);
    }
}

impl Drop for LiveVideo {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // Its thread closes the decoder within a few hundred milliseconds; nothing waits for it here.
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
        }
    }
}

/// A picture of the video, ready for the window.
struct Ready {
    picture: Picture,
    pts_s: f64,
}

/// As decoded (the decoder's own picture, not another copy of it: 8 MB of a 1080p video), or made from it.
enum Picture {
    Decoded(Arc<DecodedFrame>),
    Made(image::RgbaImage),
}

impl Picture {
    fn seen(&self) -> Seen<'_> {
        let (w, h, bytes) = match self {
            Self::Decoded(f) => (f.width, f.height, f.rgba.as_slice()),
            Self::Made(p) => (p.width(), p.height(), p.as_raw().as_slice()),
        };
        image::ImageBuffer::from_raw(w, h, bytes).unwrap_or_else(|| image::ImageBuffer::from_raw(0, 0, &[][..]).expect("an empty picture"))
    }
}

type Seen<'a> = image::ImageBuffer<image::Rgba<u8>, &'a [u8]>;

fn ready(frame: &Arc<DecodedFrame>, look: &CustomLook, most: u32) -> Option<Ready> {
    let picture = if look.blurs() {
        let soft = wallpaper_picture::treated(image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone())?, look, 720);
        let (w, h) = wallpaper_picture::within(soft.width(), soft.height(), most);
        Picture::Made(if (w, h) == soft.dimensions() { soft } else { image::imageops::thumbnail(&soft, w, h) })
    } else if frame.width.max(frame.height) > most {
        let (w, h) = wallpaper_picture::within(frame.width, frame.height, most);
        let seen = Seen::from_raw(frame.width, frame.height, &frame.rgba)?;
        // (Much smaller, thirty times a second: the mean of what each pixel covers, which costs a fraction of the filter.)
        Picture::Made(if most < LONGEST { image::imageops::thumbnail(&seen, w, h) } else { image::imageops::resize(&seen, w, h, image::imageops::FilterType::Triangle) })
    } else {
        Seen::from_raw(frame.width, frame.height, &frame.rgba)?;
        Picture::Decoded(frame.clone())
    };
    Some(Ready { picture, pts_s: frame.pts_s })
}

/// `a` turned into `b` by `k` (0 to 1), two pictures of one size.
fn between(a: &Seen<'_>, b: &Seen<'_>, k: f32) -> image::RgbaImage {
    if a.dimensions() != b.dimensions() {
        return image::RgbaImage::from_raw(b.width(), b.height(), b.as_raw().to_vec()).unwrap_or_default();
    }
    let k = (k.clamp(0.0, 1.0) * 256.0) as i32;
    let bytes = a.as_raw().iter().zip(b.as_raw().iter()).map(|(a, b)| (i32::from(*a) + (((i32::from(*b) - i32::from(*a)) * k) >> 8)) as u8).collect();
    image::RgbaImage::from_raw(a.width(), a.height(), bytes).unwrap_or_default()
}

/// The failures of a video to open, or to go on playing, one after the other.
struct Failures {
    first: Duration,
    /// How long the next one waits.
    wait: Duration,
    /// When the last one was; the video is not opened before `wait` has passed.
    last: Option<Instant>,
    count: u32,
}

impl Failures {
    fn new(first: Duration) -> Self {
        Self { first, wait: Duration::ZERO, last: None, count: 0 }
    }

    /// Another one, for `why`: said once for them all.
    fn another(&mut self, why: &str) {
        if self.count == 0 {
            orbiters_core::log_warn!("the background video does not play, and is tried again: {}", why);
        }
        self.count += 1;
        self.wait = if self.wait.is_zero() { self.first } else { (self.wait * 2).min(LAST_RETRY) };
        self.last = Some(Instant::now());
    }

    /// How long until it may be opened.
    fn left(&self) -> Duration {
        self.last.map_or(Duration::ZERO, |t| self.wait.saturating_sub(t.elapsed()))
    }

    /// The window moves again after a rest: no more than the first wait is left, whatever they were.
    fn came_back(&mut self) {
        self.wait = self.wait.min(self.first);
    }

    /// It shows pictures: over once it has for as long as the longest wait, so that one that breaks at once each time is not tried each second.
    fn plays(&mut self) {
        if self.count > 0 && self.last.is_some_and(|t| t.elapsed() >= self.wait + LAST_RETRY) {
            orbiters_core::log_info!("the background video plays again after {} failures", self.count);
            *self = Self::new(self.first);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    path: PathBuf,
    look: CustomLook,
    most: u32,
    kept: String,
    shared: Arc<Shared>,
    woken: impl Fn(),
    mut opens: impl FnMut(&Path) -> anyhow::Result<VideoPlayer>,
    mut failures: Failures,
) {
    let mut player: Option<VideoPlayer> = None;
    let mut playing = false;
    let mut paused_at = Instant::now();
    // What the player opened last was asked to go to: pictures of before are of the start, not of where it was.
    let mut sought = 0;
    let mut last_serial = 0;
    let mut last: Option<Arc<DecodedFrame>> = None;
    let mut unkept = false;
    let mut speed = f32::NAN;
    // The two pictures it is between while slowed down, and since when.
    let mut pair: (Option<Ready>, Option<Ready>) = (None, None);
    let mut turned = Instant::now();
    let mut turning = false;
    let mut last_peak: Option<Instant> = None;
    let period = Duration::from_secs_f64(1.0 / MOST_FPS);
    let keep = |last: &Option<Arc<DecodedFrame>>, unkept: &mut bool| {
        if let (Some(frame), true) = (last, std::mem::take(unkept)) {
            wallpaper_picture::keep_last(&kept, frame.width, frame.height, &frame.rgba, frame.pts_s);
        }
    };
    let show = |size: (u32, u32), rgba: &[u8]| {
        if let Ok(mut next) = shared.next.lock() {
            // The one the window did not take goes first: never two of them.
            *next = None;
            *next = Some(ColorImage::from_rgba_unmultiplied([size.0 as usize, size.1 as usize], rgba));
        }
        woken();
    };
    while !shared.stop.load(Ordering::Relaxed) {
        let at = shared.moving_at.load(Ordering::Relaxed);
        let moves = at != 0 && now_ms().saturating_sub(at) <= HEARTBEAT.as_millis() as u64;
        if !moves {
            let Some(open) = player.as_mut() else {
                // Nothing held: until the window moves again.
                std::thread::park_timeout(Duration::from_secs(60));
                failures.came_back();
                continue;
            };
            if playing {
                open.pause();
                playing = false;
                paused_at = Instant::now();
                keep(&last, &mut unkept);
            } else if paused_at.elapsed().as_millis() as u64 >= shared.closes_after.load(Ordering::Relaxed) {
                open.close_with_timeout(Duration::from_secs(2));
                player = None;
                last = None;
                pair = (None, None);
                // Nor the picture a window that no longer draws never took (8 MB of a 1080p video): it shows the one it has.
                drop(shared.next.lock().map(|mut next| next.take()));
                shared.open.store(false, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        if player.is_none() {
            let left = failures.left();
            if !left.is_zero() {
                // (No longer than a heartbeat: whether the window still moves is asked again.)
                std::thread::park_timeout(left.min(HEARTBEAT));
                continue;
            }
            let opened = match opens(&path) {
                Ok(opened) => opened,
                Err(e) => {
                    failures.another(&format!("{e:#}"));
                    continue;
                }
            };
            crate::cleared_memory::after_a_new_device();
            opened.set_loop(true);
            opened.set_muted(true);
            let from = f64::from_bits(shared.at.load(Ordering::Relaxed));
            sought = if from > 0.0 { opened.seek_tagged(from) } else { 0 };
            (last_serial, speed) = (0, f32::NAN);
            player = Some(opened);
            shared.open.store(true, Ordering::Relaxed);
        }
        let Some(open) = player.as_mut() else { continue };
        // (It opens on a thread of the player's own: a file it cannot read, or a decoder it does not get or loses, is said there.)
        if let Some(why) = open.state().error {
            failures.another(&why);
            keep(&last, &mut unkept);
            open.close_with_timeout(Duration::from_secs(2));
            (player, playing, last, pair, turning) = (None, false, None, (None, None), false);
            shared.open.store(false, Ordering::Relaxed);
            continue;
        }
        let asked = f32::from_bits(shared.speed.load(Ordering::Relaxed));
        if asked.to_bits() != speed.to_bits() {
            speed = asked;
            open.set_rate(f64::from(speed));
        }
        if !playing {
            open.play();
            playing = true;
        }
        let started = Instant::now();
        if let Some(frame) = open.take_latest_frame(last_serial).filter(|f| f.seek >= sought) {
            last_serial = frame.serial;
            failures.plays();
            shared.at.store(frame.pts_s.to_bits(), Ordering::Relaxed);
            if let Some(ready) = ready(&frame, &look, most) {
                // The brightest, once a second: it only ever goes up.
                if last_peak.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                    last_peak = Some(Instant::now());
                    let p = wallpaper_picture::peak_of(&ready.picture.seen());
                    if let Ok(mut peak) = shared.peak.lock() {
                        if orbiters_ui::look::luminance(p) > orbiters_ui::look::luminance(*peak) {
                            *peak = p;
                        }
                    }
                }
                // How long this picture is after the one before, at the speed asked: past what looks smooth, one turns into the other.
                let gap = pair.1.as_ref().map(|before| (ready.pts_s - before.pts_s) / f64::from(speed.max(0.1)));
                turning = gap.is_some_and(|g| g > 1.0 / SMOOTH_FPS && g < 2.0);
                if !turning {
                    let seen = ready.picture.seen();
                    show(seen.dimensions(), seen.as_raw());
                }
                turned = Instant::now();
                // The one before is held only to be turned from.
                pair = (pair.1.take().filter(|_| turning), Some(ready));
            }
            (last, unkept) = (Some(frame), true);
        }
        if turning {
            if let (Some(from), Some(to)) = &pair {
                let gap = (to.pts_s - from.pts_s) / f64::from(speed.max(0.1));
                let k = (turned.elapsed().as_secs_f64() / gap.max(0.001)) as f32;
                let made = between(&from.picture.seen(), &to.picture.seen(), k);
                show(made.dimensions(), made.as_raw());
                turning = k < 1.0;
            }
        }
        std::thread::sleep(period.saturating_sub(started.elapsed()).max(Duration::from_millis(2)));
    }
    keep(&last, &mut unkept);
    if let Some(mut open) = player {
        open.close_with_timeout(Duration::from_secs(2));
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// The test video under a name of its own, with stills of its own: a few bytes more at the end, which a player passes over. (Kept at the same
    /// moment by two tests, one file would be moved from under the other.)
    fn own(test: &str) -> String {
        let dusk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/controller/testdata/dusk-320x180-2s.mp4");
        let dir = orbiters_core::paths::stand_ins().join(test);
        std::fs::create_dir_all(&dir).unwrap();
        let mut bytes = std::fs::read(&dusk).unwrap();
        bytes.extend_from_slice(&(8 + test.len() as u32).to_be_bytes());
        bytes.extend_from_slice(b"free");
        bytes.extend_from_slice(test.as_bytes());
        let own = dir.join("own.mp4");
        std::fs::write(&own, bytes).unwrap();
        wallpaper_picture::keep_any(&own).unwrap()
    }

    /// Batch 1232: the video plays only while the window says it may move, and pauses within the heartbeat once it stops
    /// saying so (hidden, at rest): no picture comes then.
    #[test]
    fn a_video_plays_only_while_the_window_moves_and_pauses_when_it_rests() {
        let name = own("wallpaper-moves");
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let live = LiveVideo::start(&name, CustomLook::default(), None, Color32::BLACK, 0.0, move || {
            c.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(count.load(Ordering::Relaxed), 0, "nothing before the window moves");
        // Its rate from the first picture seen on: opening the video is the computer's time.
        moving_until(&live, "it played", |_| count.load(Ordering::Relaxed) > 0);
        let (first, since) = (count.load(Ordering::Relaxed), Instant::now());
        moving_until(&live, "it goes on", |_| count.load(Ordering::Relaxed) >= first + 12);
        let played = count.load(Ordering::Relaxed) - first;
        let took = since.elapsed().as_secs_f64();
        assert!(live.take().is_some_and(|p| p.size == [320, 180]));
        assert!(played <= (took * MOST_FPS) as usize + 3, "at most {MOST_FPS} a second: {played} in {took:.2} s");
        // Resting: paused within the heartbeat, then nothing more.
        std::thread::sleep(HEARTBEAT + Duration::from_millis(300));
        let rested = count.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(count.load(Ordering::Relaxed), rested, "no picture while the window rests");
        drop(live);
    }

    /// Runs it for `ms`, the window drawing.
    fn moving(live: &LiveVideo, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            live.beat(true);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Runs it, the window drawing, until `done`.
    fn moving_until(live: &LiveVideo, what: &str, done: impl Fn(&LiveVideo) -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !done(live) {
            assert!(Instant::now() < until, "{what}");
            moving(live, 20);
        }
    }

    /// Batch 1235, row 8: whatever pauses it, the last picture shown is the one kept for the next window, and it goes on from there, its decoder
    /// given back meanwhile.
    #[test]
    fn a_paused_video_keeps_its_last_picture_gives_its_decoder_back_and_goes_on_from_there() {
        let name = own("wallpaper-paused");
        let live = LiveVideo::start(&name, CustomLook::default(), None, Color32::BLACK, 0.0, || {}).unwrap();
        // Shorter than the app's, so that nobody waits for it here.
        let closes_after = Duration::from_millis(500);
        live.close_after(closes_after);
        moving_until(&live, "it plays", |l| l.is_open() && l.at() > 0.3);
        let paused = Instant::now();
        live.beat(false);
        let until = paused + Duration::from_secs(20);
        while live.is_open() {
            assert!(Instant::now() < until, "a paused video's decoder is given back");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(paused.elapsed() >= closes_after, "a short pause goes on at once");
        let at = live.at();
        let last = wallpaper_picture::last(&name).expect("its last picture is kept");
        assert!((last.at - at).abs() < 0.001, "{} for {at}", last.at);
        let _ = live.take();
        moving_until(&live, "it plays again", |l| l.is_open() && l.take().is_some());
        wallpaper_picture::forget(&name, "");
        assert!(wallpaper_picture::last(&name).is_none(), "its stills go with it");
    }

    /// Batch 1260: a video that could not be opened (the player refused, then its thread did) plays once it can; its thread once ended with the first.
    #[test]
    fn a_video_that_fails_to_open_is_opened_again_and_plays() {
        let name = own("wallpaper-fails");
        let tried = Arc::new(AtomicUsize::new(0));
        let t = tried.clone();
        let opens = move |path: &Path| match t.fetch_add(1, Ordering::Relaxed) {
            0 => anyhow::bail!("no thread for it"),
            1 => VideoPlayer::open(path.with_file_name("gone.mp4"), false, None, Arc::new(|| {})),
            _ => VideoPlayer::open(path.to_path_buf(), false, None, Arc::new(|| {})),
        };
        let live = LiveVideo::start_with(&name, CustomLook::default(), None, Color32::BLACK, 0.0, || {}, opens, Duration::from_millis(40)).unwrap();
        moving_until(&live, "it plays", |l| l.take().is_some());
        assert_eq!(tried.load(Ordering::Relaxed), 3);
    }

    /// The first frame of a process wakes the video's thread like any after a rest: it slept a minute through, its background still.
    #[test]
    fn the_first_frame_wakes_the_video() {
        assert!(wakes(0, 1) && wakes(5, 1000) && !wakes(1, 20));
    }

    /// One that never opens is tried ever more seldom, whatever wakes its thread, and at once enough when the window comes back.
    #[test]
    fn a_video_that_never_opens_is_not_tried_without_end() {
        let mut f = Failures::new(FIRST_RETRY);
        let waits: Vec<u64> = (0..7)
            .map(|_| {
                f.another("gone");
                assert!(f.left() > f.wait / 2);
                f.wait.as_secs()
            })
            .collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30]);
        f.came_back();
        assert!(f.left() > FIRST_RETRY / 2 && f.left() <= FIRST_RETRY);
    }

    /// Row 9: slowed down to a quarter, its pictures turn into each other rather than stepping six times a second.
    #[test]
    fn slowed_down_its_pictures_turn_into_each_other() {
        let (a, b) = (image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 100, 200, 255])), image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 100, 0, 255])));
        let (from, to) = (Seen::from_raw(4, 4, a.as_raw()).unwrap(), Seen::from_raw(4, 4, b.as_raw()).unwrap());
        assert_eq!(between(&from, &to, 0.5).get_pixel(1, 1).0, [100, 100, 100, 255]);
        assert_eq!((between(&from, &to, 0.0), between(&from, &to, 1.0)), (a.clone(), b.clone()));
        let name = own("wallpaper-slow");
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let live = LiveVideo::start(&name, CustomLook { speed: 0.25, ..Default::default() }, None, Color32::BLACK, 0.0, move || {
            c.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
        moving_until(&live, "it plays", |l| l.at() > 0.0);
        let (since, from, before) = (Instant::now(), live.at(), count.load(Ordering::Relaxed));
        moving(&live, 1000);
        let (shown, went) = (count.load(Ordering::Relaxed) - before, (live.at() - from) / since.elapsed().as_secs_f64());
        assert!((0.15..0.35).contains(&went), "a quarter of the time: {went}");
        assert!(shown >= 15, "{shown} pictures in a second");
        live.set_speed(2.0);
        moving(&live, 200);
        let from = live.at();
        moving(&live, 200);
        assert!(live.at() != from, "changed as it plays");
    }
}
