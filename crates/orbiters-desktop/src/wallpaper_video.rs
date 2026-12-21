//! A video of the person's own playing behind the window's pages (batch 1232 B2): looped, without its sound, decoded by the
//! app's own video path (`orbiters_video::player`: Media Foundation on Windows, with the graphics card's decoder when the
//! video is large, AVFoundation on a Mac). Its pictures are taken on a thread of its own, blurred there when a blur is
//! asked (at a small working size: `wallpaper_picture::treated`), and handed to the window, which asks for a frame for each,
//! at most [`MOST_FPS`] a second.
//!
//! It plays only while the window may move ([`crate::appearance::Motion::moves`]): the window says so at each frame it draws;
//! when it stops drawing (hidden, minimised, at rest) the thread pauses the video within [`HEARTBEAT`], and the window keeps
//! the last picture it had.

use crate::wallpaper_picture;
use egui::{Color32, ColorImage};
use orbiters_core::appearance::CustomLook;
use orbiters_video::player::VideoPlayer;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most pictures a second the background shows: a video at more is shown at this rate (the window draws itself whole for
/// each).
pub const MOST_FPS: f64 = 30.0;
/// The longest the long side of an unblurred picture handed to the window: a 1440p screen's.
pub const LONGEST: u32 = 2560;
/// How long without a frame of the window before the video pauses.
pub const HEARTBEAT: Duration = Duration::from_millis(400);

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
}

/// A video playing behind the pages, while it lives.
pub struct LiveVideo {
    pub name: String,
    pub look: CustomLook,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn now_ms() -> u64 {
    static FROM: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    FROM.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

impl LiveVideo {
    /// Starts it for the kept video `name`, blurred as `look` asks; `peak` the poster's; `woken` for each picture.
    pub fn start(name: &str, look: CustomLook, peak: Color32, woken: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let path = wallpaper_picture::path_of(name)?;
        let shared = Arc::new(Shared { moving_at: AtomicU64::new(0), next: Mutex::new(None), peak: Mutex::new(peak), stop: AtomicBool::new(false), taken: AtomicU64::new(0) });
        let (to, l) = (shared.clone(), look);
        let thread = std::thread::Builder::new().name("background video".into()).spawn(move || run(path, l, to, woken)).ok()?; // i18n: not shown (a thread's name)
        Some(Self { name: name.to_string(), look, shared, thread: Some(thread) })
    }

    /// The window drew a frame in which it may move (or not): it plays, or pauses within [`HEARTBEAT`].
    pub fn beat(&self, moves: bool) {
        self.shared.moving_at.store(if moves { now_ms() } else { 0 }, Ordering::Relaxed);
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

    pub fn peak(&self) -> Color32 {
        self.shared.peak.lock().map_or(Color32::WHITE, |p| *p)
    }
}

impl Drop for LiveVideo {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // Its thread closes the decoder within a few hundred milliseconds; nothing waits for it here.
        drop(self.thread.take());
    }
}

fn run(path: PathBuf, look: CustomLook, shared: Arc<Shared>, woken: impl Fn()) {
    let Ok(mut player) = VideoPlayer::open(path, false, None, Arc::new(|| {})) else { return };
    player.set_loop(true);
    player.set_muted(true);
    let mut playing = false;
    let mut last_serial = 0;
    let mut last_peak = Instant::now();
    let period = Duration::from_secs_f64(1.0 / MOST_FPS);
    while !shared.stop.load(Ordering::Relaxed) {
        let at = shared.moving_at.load(Ordering::Relaxed);
        let moves = at != 0 && now_ms().saturating_sub(at) <= HEARTBEAT.as_millis() as u64;
        if moves != playing {
            if moves {
                player.play();
            } else {
                player.pause();
            }
            playing = moves;
        }
        if !playing {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let started = Instant::now();
        if let Some(frame) = player.take_latest_frame(last_serial) {
            last_serial = frame.serial;
            if let Some(picture) = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone()) {
                let picture = if look.blurs() {
                    wallpaper_picture::treated(picture, &look, 720)
                } else if picture.width().max(picture.height()) > LONGEST {
                    let k = LONGEST as f64 / picture.width().max(picture.height()) as f64;
                    let (w, h) = (((picture.width() as f64 * k).round() as u32).max(1), ((picture.height() as f64 * k).round() as u32).max(1));
                    image::imageops::resize(&picture, w, h, image::imageops::FilterType::Triangle)
                } else {
                    picture
                };
                // The brightest, once a second: it only ever goes up.
                if last_peak.elapsed() >= Duration::from_secs(1) {
                    last_peak = Instant::now();
                    let p = wallpaper_picture::peak_of(&picture);
                    if let Ok(mut peak) = shared.peak.lock() {
                        if orbiters_ui::look::luminance(p) > orbiters_ui::look::luminance(*peak) {
                            *peak = p;
                        }
                    }
                }
                let size = [picture.width() as usize, picture.height() as usize];
                if let Ok(mut next) = shared.next.lock() {
                    *next = Some(ColorImage::from_rgba_unmultiplied(size, picture.as_raw()));
                }
                woken();
            }
        }
        std::thread::sleep(period.saturating_sub(started.elapsed()).max(Duration::from_millis(2)));
    }
    player.close_with_timeout(Duration::from_secs(2));
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Batch 1232: the video plays only while the window says it may move, and pauses within the heartbeat once it stops
    /// saying so (hidden, at rest): no picture comes then.
    #[test]
    fn a_video_plays_only_while_the_window_moves_and_pauses_when_it_rests() {
        let dusk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/controller/testdata/dusk-320x180-2s.mp4");
        let name = wallpaper_picture::keep_any(&dusk).unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let c = count.clone();
        let live = LiveVideo::start(&name, CustomLook::default(), Color32::BLACK, move || {
            c.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(count.load(Ordering::Relaxed), 0, "nothing before the window moves");
        let until = Instant::now() + Duration::from_millis(2500);
        while Instant::now() < until {
            live.beat(true);
            std::thread::sleep(Duration::from_millis(40));
        }
        let played = count.load(Ordering::Relaxed);
        assert!(played >= 10, "it played: {played} pictures");
        assert!(live.take().is_some_and(|p| p.size == [320, 180]));
        assert!(played <= (2.5 * MOST_FPS) as usize + 3, "at most {MOST_FPS} a second: {played}");
        // Resting: paused within the heartbeat, then nothing more.
        std::thread::sleep(HEARTBEAT + Duration::from_millis(300));
        let rested = count.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(count.load(Ordering::Relaxed), rested, "no picture while the window rests");
        drop(live);
    }
}
