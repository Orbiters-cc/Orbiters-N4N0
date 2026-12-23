//! A Mac's own part of the desktop's translation ([`super`]), with the names of Windows' (`win.rs`): VRChat's window through ScreenCaptureKit, a translation's window, the
//! screen's clock.
//!
//! - **One picture for both threads.** ScreenCaptureKit's picture of the game's window alone, so nothing of ours is ever in it, runs once ([`Feed`]) and each thread's
//!   [`Grab`] keeps the frame it is at. The frames are in memory the GPU and the processor share: what is read is read where it lies.
//! - **Its size** is the window's own up to [`MOST_ROWS`] of the game's rows. A Retina screen has more, but VRChat draws fewer of its own (Home's render percent), and what the
//!   screen adds between them holds no more text. Places are counted in that picture: [`over`] gives the game with the picture's pixels per point, and a translation's
//!   window is as sharp as the picture.
//! - **The title bar** of a window that has one is cut off by [`Place::title`].
//! - **The view's turn comes from the frames alone** ([`MOUSE_TELLS`]): reading the mouse's movement while another app is in front would need a permission this feature does
//!   not ask for.

use super::Surface;
use crate::overlay::orbit::desktop_mac::capture::{
    dispatch_queue_create, filter_of, trouble, CMTime, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferUnlockBaseAddress, CMSampleBufferGetImageBuffer, SampleBuffer, Trouble, ANSWERS_WITHIN, BGRA, READ_ONLY,
};
use crate::overlay::orbit::desktop_mac::game::{Game, Shot};
use crate::overlay::orbit::desktop_mac::panel;
use block2::RcBlock;
use egui::{Rect, Vec2};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, NSObject};
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker};
use objc2_foundation::NSError;
use orbiters_core::locks::*;
use orbiters_translate::follow::Gray;
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

/// The frames alone tell the view's turn.
pub(super) const MOUSE_TELLS: bool = false;
/// The game's rows a picture has at most.
const MOST_ROWS: f64 = 1080.0;
/// Frames macOS has for this picture: one being drawn, one waiting, and those the two threads keep while they read.
const FRAMES: isize = 5;
/// Frames asked for a second at most. (They come as the game shows them.)
const MOST_FRAMES: i32 = 120;
/// After macOS refused a picture, none is asked for again for this long.
const AGAIN_AFTER: Duration = Duration::from_secs(5);
/// Translations never cover more of the game's window than this: macOS stops showing a window that others cover whole ([`panel`]).
const MOST_COVERED: f32 = 0.8;

/// A window by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowId(pub isize);

/// A place in the picture's pixels, as Windows' `POINT`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::upper_case_acronyms)]
pub(crate) struct POINT {
    pub x: i32,
    pub y: i32,
}

#[link(name = "CoreMedia", kind = "framework")]
extern "C" {
    fn CMSampleBufferGetPresentationTimeStamp(buffer: *mut SampleBuffer) -> CMTime;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRetain(object: *const c_void) -> *const c_void;
    fn CFRelease(object: *const c_void);
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    static kCGColorSpaceSRGB: &'static objc2_core_foundation::CFString;
}

// --------------------------------------------------------------------------------------------- where the game is, from the loop

/// The game's window as the picture has it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    window: u32,
    owner: u32,
    shot: Shot,
}

static PLACE: Mutex<Option<Place>> = Mutex::new(None);
/// Why there is no picture: what the loop says of it ([`take_trouble`]), and until when none is asked for (`None` in it: until translation is turned on again).
static REFUSED: Mutex<(Option<Trouble>, Option<Option<Instant>>)> = Mutex::new((None, None));

static ALLOWED: AtomicBool = AtomicBool::new(true);

thread_local! {
    /// The game translations are laid over, as the picture counts it, and how much of it they may still cover this turn.
    static OVER: Cell<Option<(Game, f32)>> = const { Cell::new(None) };
    /// A translation's window came into view since [`came`] was last asked.
    static CAME: Cell<bool> = const { Cell::new(false) };
}

/// How long the display's frames last where the game is, in seconds (its bits).
static FRAME: AtomicU64 = AtomicU64::new(0);
/// When the game's last frame showed, in seconds (its bits).
static SHOWN: AtomicU64 = AtomicU64::new(0);

/// The game's window this turn (`None`: none to read), with how long a frame of its display lasts and how many of its pixels other pictures of ours cover. Gives the size of
/// the game's picture as it is read, and how many of its pixels one of the game's is.
pub(crate) fn over(game: Option<&Game>, frame: Duration, others: f32) -> Option<(Vec2, f32)> {
    let read = game.map(|game| {
        let shot = Shot::at_most(game, MOST_ROWS);
        let scale = f64::from(shot.height) / game.window.height.max(1.0);
        (Place { window: game.window.id, owner: game.window.owner, shot }, Game { scale, ..*game }, (scale / game.scale) as f32)
    });
    *PLACE.locked() = read.map(|(place, _, _)| place);
    FRAME.store(frame.as_secs_f64().to_bits(), Ordering::Relaxed);
    let area = |size: Vec2| size.x * size.y;
    OVER.set(read.map(|(place, game, k)| (game, (area(place.shot.client()) * MOST_COVERED - others * k * k).max(0.0))));
    read.map(|(place, _, k)| (place.shot.client(), k))
}

/// A translation's window came into view since the last call: what must lie over them is laid again.
pub(crate) fn came() -> bool {
    CAME.replace(false)
}

/// Why there was no picture, since the last call.
pub(crate) fn take_trouble() -> Option<Trouble> {
    REFUSED.locked().0.take()
}

/// Translation is turned on: what the person stopped before may be asked for again.
pub(super) fn begins() {
    *REFUSED.locked() = (None, None);
}

/// Whether macOS lets this app see the game's window at all, as the loop knows it.
pub(crate) fn allowed(yes: bool) {
    ALLOWED.store(yes, Ordering::Relaxed);
}

pub(super) fn readable() -> bool {
    ALLOWED.load(Ordering::Relaxed)
}

/// The window numbered `raw` when it is the game's this turn, and a picture of it may be asked for.
pub(super) fn vrchat_window(raw: isize, _pid: u32) -> Option<WindowId> {
    let refused = REFUSED.locked().1.is_some_and(|until| until.is_none_or(|t| Instant::now() < t));
    let here = PLACE.locked().is_some_and(|p| p.window as isize == raw);
    (here && !refused).then_some(WindowId(raw))
}

/// (Asked for the mouse alone, which is not listened to here.)
pub(super) fn in_front(_window: WindowId) -> bool {
    false
}

/// The follower's thread before those that may wait: what it finds shows at the screen's next frames.
pub(super) fn follower_first() {
    // SAFETY: a plain call for the calling thread.
    unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0) };
}

/// The follower has a new view while translations show: the loop, which waits for macOS's events, turns at once.
pub(super) fn wake() {
    crate::overlay::orbit::desktop_mac::wake();
}

// --------------------------------------------------------------------------------------------- the picture

/// Nothing of a graphics card is held here: ScreenCaptureKit does its own.
pub(super) struct Gpu;

impl Gpu {
    pub(super) fn new() -> Result<Self, String> {
        Ok(Self)
    }

    pub(super) fn trim(&self) {}
}

/// A frame's pixels, kept (retained) until dropped.
struct Image(*mut c_void);
// SAFETY: a CoreVideo pixel buffer may be kept and read from any thread; it is only read here.
unsafe impl Send for Image {}
unsafe impl Sync for Image {}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: retained once when it was made.
        unsafe { CFRelease(self.0) };
    }
}

/// A frame: its pixels, its size and when macOS showed it ([`timing::seconds`]).
#[derive(Clone)]
pub(super) struct Frame {
    image: Arc<Image>,
    size: [u32; 2],
    time: f64,
}

impl Frame {
    /// Its rows, top-down BGRA of so many bytes each, for as long as `read` reads them.
    fn read<T>(&self, read: impl FnOnce(&[u8], usize) -> Option<T>) -> Option<T> {
        // SAFETY: the buffer is alive (retained) and locked for reading while its rows are read, within its own size, and unlocked after.
        unsafe {
            if CVPixelBufferLockBaseAddress(self.image.0, READ_ONLY) != 0 {
                return None;
            }
            let (base, stride) = (CVPixelBufferGetBaseAddress(self.image.0), CVPixelBufferGetBytesPerRow(self.image.0));
            let out = if base.is_null() || stride < self.size[0] as usize * 4 { None } else { read(std::slice::from_raw_parts(base, stride * self.size[1] as usize), stride) };
            CVPixelBufferUnlockBaseAddress(self.image.0, READ_ONLY);
            out
        }
    }
}

/// The newest frame, between ScreenCaptureKit's queue and the two threads.
#[derive(Default)]
struct Board {
    newest: Mutex<(u64, Option<Frame>)>,
    came: Condvar,
    /// macOS ended the picture.
    ended: AtomicBool,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "OrbitersTranslateFrames"]
    #[ivars = Arc<Board>]
    struct Output;

    impl Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn output(&self, _stream: *mut AnyObject, buffer: *mut SampleBuffer, kind: isize) {
            if kind == 0 {
                self.frame(buffer);
            }
        }

        #[unsafe(method(stream:didStopWithError:))]
        fn stopped(&self, _stream: *mut AnyObject, error: *mut NSError) {
            // SAFETY: the error ScreenCaptureKit passes, for the call.
            refused(unsafe { trouble(error) });
            self.ivars().ended.store(true, Ordering::Release);
            self.ivars().came.notify_all();
        }
    }
);

impl Output {
    fn frame(&self, buffer: *mut SampleBuffer) {
        // SAFETY: plain queries of the buffer ScreenCaptureKit passes (a frame with nothing new has no picture); its picture is kept beyond the call.
        let frame = unsafe {
            let image = CMSampleBufferGetImageBuffer(buffer);
            if image.is_null() {
                return;
            }
            let at = CMSampleBufferGetPresentationTimeStamp(buffer);
            let time = if at.timescale > 0 { at.value as f64 / f64::from(at.timescale) } else { timing::seconds() };
            CFRetain(image);
            Frame { image: Arc::new(Image(image)), size: [CVPixelBufferGetWidth(image) as u32, CVPixelBufferGetHeight(image) as u32], time }
        };
        timing::shown(frame.time);
        let board = self.ivars();
        let mut newest = board.newest.locked();
        *newest = (newest.0 + 1, Some(frame));
        drop(newest);
        board.came.notify_all();
    }
}

/// macOS gives no picture: said to the loop, and none is asked for again for a while. One the person stopped (from macOS's own menu) stays stopped until translation is turned
/// on again.
fn refused(why: Trouble) {
    log_warn!("desk translate: no picture of the game's window: {why:?}", why = why); // i18n: not shown (a log's line)
    let until = if why == Trouble::Stopped { None } else { Some(Instant::now() + AGAIN_AFTER) };
    *REFUSED.locked() = (Some(why), Some(until));
}

/// The running picture of the game's window, one for both threads: it ends once neither has it.
struct Feed {
    window: u32,
    stream: Retained<AnyObject>,
    config: Retained<AnyObject>,
    shot: Mutex<Shot>,
    board: Arc<Board>,
    _output: Retained<Output>,
}

// SAFETY: ScreenCaptureKit's objects may be used from any thread; the configuration is changed under `shot`'s lock alone.
unsafe impl Send for Feed {}
unsafe impl Sync for Feed {}

static FEED: Mutex<Weak<Feed>> = Mutex::new(Weak::new());

fn sized(config: &AnyObject, shot: &Shot) {
    // SAFETY: SCStreamConfiguration's own properties.
    unsafe {
        let () = msg_send![config, setWidth: shot.width as usize];
        let () = msg_send![config, setHeight: shot.height as usize];
    }
}

impl Feed {
    /// The picture of the game's window as it runs, or a new one. (The two threads never start two.)
    fn of(place: &Place) -> Result<Arc<Self>, Trouble> {
        let mut feed = FEED.locked();
        if let Some(runs) = feed.upgrade().filter(|f| f.window == place.window && !f.board.ended.load(Ordering::Acquire)) {
            return Ok(runs);
        }
        let new = objc2::rc::autoreleasepool(|_| Self::start(place)).map(Arc::new)?;
        *feed = Arc::downgrade(&new);
        Ok(new)
    }

    fn start(place: &Place) -> Result<Self, Trouble> {
        let filter = filter_of(place.window, place.owner)?;
        let board = Arc::<Board>::default();
        let output = Output::alloc().set_ivars(board.clone());
        // SAFETY: NSObject's init on a freshly allocated object; a queue of Grand Central Dispatch's, which the stream keeps; then ScreenCaptureKit's own classes, methods and
        // argument types.
        let (stream, config, output) = unsafe {
            let output: Retained<Output> = msg_send![super(output), init];
            let config: Retained<AnyObject> = msg_send![class!(SCStreamConfiguration), new];
            sized(&config, &place.shot);
            let () = msg_send![&config, setPixelFormat: BGRA];
            let () = msg_send![&config, setShowsCursor: false];
            let () = msg_send![&config, setQueueDepth: FRAMES];
            let () = msg_send![&config, setMinimumFrameInterval: CMTime { value: 1, timescale: MOST_FRAMES, flags: 1, epoch: 0 }];
            let () = msg_send![&config, setColorSpaceName: kCGColorSpaceSRGB];
            let can: bool = msg_send![&config, respondsToSelector: objc2::sel!(setIgnoreShadowsSingleWindow:)];
            if can {
                let () = msg_send![&config, setIgnoreShadowsSingleWindow: true];
            }
            let can: bool = msg_send![&config, respondsToSelector: objc2::sel!(setScalesToFit:)];
            if can {
                let () = msg_send![&config, setScalesToFit: true];
            }
            let made: Allocated<AnyObject> = msg_send![class!(SCStream), alloc];
            let stream: Retained<AnyObject> = msg_send![made, initWithFilter: &*filter, configuration: &*config, delegate: &*output];
            let mut error: *mut NSError = std::ptr::null_mut();
            let queue = dispatch_queue_create(c"cc.orbiters.translate-frames".as_ptr(), std::ptr::null());
            let added: bool = msg_send![&stream, addStreamOutput: &*output, type: 0isize, sampleHandlerQueue: queue, error: &mut error];
            // (the stream holds its queue)
            let () = msg_send![queue, release];
            if !added {
                return Err(trouble(error));
            }
            (stream, config, output)
        };
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: what ScreenCaptureKit passes lives for the call.
            let _ = tx.send(if error.is_null() { Ok(()) } else { Err(unsafe { trouble(error) }) });
        });
        // SAFETY: ScreenCaptureKit's own method and block.
        unsafe {
            let () = msg_send![&stream, startCaptureWithCompletionHandler: &*done];
        }
        let this = Self { window: place.window, stream, config, shot: Mutex::new(place.shot), board, _output: output };
        match rx.recv_timeout(ANSWERS_WITHIN) {
            Ok(Ok(())) => Ok(this),
            Ok(Err(why)) => Err(why),
            Err(_) => Err(Trouble::Failed("macOS did not start the picture".into())), // i18n: not shown (a log's line)
        }
    }

    /// Its frames at the window's new size from now on.
    fn follow(&self, shot: Shot) {
        let mut now = self.shot.locked();
        if *now == shot {
            return;
        }
        let same = (now.width, now.height) == (shot.width, shot.height);
        *now = shot;
        if same {
            return;
        }
        sized(&self.config, &shot);
        let done = RcBlock::new(move |error: *mut NSError| {
            if !error.is_null() {
                // SAFETY: what ScreenCaptureKit passes lives for the call.
                let why = unsafe { trouble(error) };
                log_warn!("desk translate: the picture kept its size: {why:?}", why = why); // i18n: not shown (a log's line)
            }
        });
        // SAFETY: ScreenCaptureKit's own method and block; a stream that ended only says so.
        unsafe {
            let () = msg_send![&self.stream, updateConfiguration: &*self.config, completionHandler: &*done];
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |_: *mut NSError| {
            let _ = tx.send(());
        });
        // SAFETY: ScreenCaptureKit's own method and block; stopping one macOS ended only says so.
        unsafe {
            let () = msg_send![&self.stream, stopCaptureWithCompletionHandler: &*done];
        }
        let _ = rx.recv_timeout(ANSWERS_WITHIN);
    }
}

/// A thread's place in the picture: the frame it is at, kept until it asks for a newer one.
pub(super) struct Grab {
    feed: Arc<Feed>,
    /// Whose window it is of; 0 once macOS ended the picture, so that another is started.
    pub(super) window: isize,
    shot: Shot,
    frame: Option<Frame>,
    serial: u64,
    /// The last [`Grab::newest`] took a new frame.
    pub(super) fresh: bool,
    /// When the kept frame was shown ([`timing::seconds`]).
    pub(super) time: f64,
    /// Where the part read lies in the game's picture (VRChat's camera panel's picture; its corner otherwise): every part asked for is in that part's pixels.
    pub(super) offset: [u32; 2],
}

impl Grab {
    pub(super) fn new(window: WindowId, _gpu: &Gpu) -> Result<Self, String> {
        let place = PLACE.locked().filter(|p| p.window as isize == window.0).ok_or("the game's window is gone")?; // i18n: not shown (a log's line)
        let feed = Feed::of(&place).map_err(|why| {
            let words = format!("{why:?}");
            refused(why);
            words
        })?;
        Ok(Self { feed, window: window.0, shot: place.shot, frame: None, serial: 0, fresh: false, time: 0.0, offset: [0, 0] })
    }

    /// The newest frame since the last call, kept; `false` when the window changed size (frames of its new size come next), or its picture ended.
    pub(super) fn newest(&mut self) -> bool {
        self.fresh = false;
        if self.feed.board.ended.load(Ordering::Acquire) {
            (self.window, self.frame) = (0, None);
            return false;
        }
        if let Some(place) = PLACE.locked().filter(|p| p.window as isize == self.window) {
            if place.shot != self.shot {
                self.feed.follow(place.shot);
                (self.shot, self.frame) = (place.shot, None);
                return false;
            }
        }
        let newest = self.feed.board.newest.locked();
        if newest.0 == self.serial {
            return true;
        }
        self.serial = newest.0;
        // (one of its older size is not of this window as it is)
        if let Some(frame) = newest.1.as_ref().filter(|f| f.size == [self.shot.width, self.shot.height]) {
            self.time = frame.time;
            self.frame = Some(frame.clone());
            self.fresh = true;
        }
        true
    }

    /// Nothing new, or not due: until the game's next frame when every one is followed (`long` a few milliseconds, Windows' pace of asking), else after `long`.
    pub(super) fn rest(&self, long: Duration) {
        if long > Duration::from_millis(5) {
            return std::thread::sleep(long);
        }
        let newest = self.feed.board.newest.locked();
        if newest.0 == self.serial && !self.feed.board.ended.load(Ordering::Acquire) {
            let _ = self.feed.board.came.wait_timeout_locked(newest, Duration::from_millis(50));
        }
    }

    /// The first byte of `part` (of the part read) in a frame's rows, when all of it is in the frame.
    fn start(&self, part: [u32; 4], stride: usize) -> Option<usize> {
        let (x, y) = (part[0] + self.offset[0], part[1] + self.offset[1] + self.shot.title);
        (part[2] > 0 && part[3] > 0 && x + part[2] <= self.shot.width && y + part[3] <= self.shot.height).then_some(y as usize * stride + x as usize * 4)
    }

    /// The part `[x, y, w, h]` of the kept frame, into `out` as BGRA rows of the returned stride. `None` when there is no frame, or the part is not wholly inside it.
    pub(super) fn read(&mut self, _slot: usize, part: [u32; 4], out: &mut Vec<u8>) -> Option<u32> {
        self.frame.as_ref()?.read(|bgra, stride| {
            let start = self.start(part, stride)?;
            let row = part[2] as usize * 4;
            out.clear();
            for y in 0..part[3] as usize {
                out.extend_from_slice(&bgra[start + y * stride..][..row]);
            }
            Some(row as u32)
        })
    }

    /// Parts of the kept frame (`[x, y, w, h]`), in grey. A part not wholly in the frame is `None`.
    pub(super) fn read_many(&mut self, parts: &[[u32; 4]]) -> Vec<Option<Gray>> {
        let read = self.frame.as_ref().and_then(|frame| {
            frame.read(|bgra, stride| Some(parts.iter().map(|part| self.start(*part, stride).map(|start| Gray::from_bgra(&bgra[start..], stride as u32, part[2], part[3]))).collect()))
        });
        read.unwrap_or_else(|| vec![None; parts.len()])
    }

    /// The part read of the kept frame, [`super::SMALL`] times smaller, in grey: what the view's turn is measured on.
    pub(super) fn small(&mut self, client: [u32; 2]) -> Option<Gray> {
        const { assert!(super::SMALL == 4) };
        if client[0] < 16 * super::SMALL || client[1] < 16 * super::SMALL {
            return None;
        }
        self.frame.as_ref()?.read(|bgra, stride| {
            let start = self.start([0, 0, client[0], client[1]], stride)?;
            Some(Gray::quarter_of_bgra(&bgra[start..], stride, client[0] as usize, client[1] as usize))
        })
    }
}

// --------------------------------------------------------------------------------------------- a translation's window

/// The window of a translation: a panel of AppKit's just above the game, that every click goes through.
pub struct PanelWindow(panel::PanelWindow);

impl PanelWindow {
    /// Its number among macOS's windows.
    pub fn number(&self) -> isize {
        self.0.number()
    }

    pub fn presented(&self) -> bool {
        self.0.shown()
    }

    /// Where it lies in the picture's pixels.
    pub fn rect(&self) -> Option<Rect> {
        self.0.lies()
    }

    fn lay(&mut self, at: POINT, src: [u32; 2], size: [u32; 2], full: [u32; 2], alpha: u8) {
        let area = Vec2::new(size[0] as f32, size[1] as f32);
        let Some((game, left)) = OVER.get().filter(|(_, left)| area.x * area.y <= *left) else { return self.0.hide() };
        OVER.set(Some((game, left - area.x * area.y)));
        if self.0.place_part(&game, [at.x, at.y], src, size, full, alpha) {
            self.0.over_game(&game);
            CAME.set(true);
        }
    }
}

impl Surface for PanelWindow {
    fn made(px: [u32; 2]) -> Option<Self> {
        let (game, _) = OVER.get()?;
        Some(Self(panel::PanelWindow::new(MainThreadMarker::new()?, px, game.scale)))
    }
    fn show(&mut self, premultiplied: &[u8]) {
        let [w, h] = self.0.px();
        self.0.picture(premultiplied, [0, 0, w, h]);
    }
    fn px(&self) -> [u32; 2] {
        self.0.px()
    }
    fn put(&mut self, at: POINT, alpha: u8) {
        self.lay(at, [0, 0], self.0.px(), self.0.px(), alpha);
    }
    fn put_clipped(&mut self, at: POINT, src: [u32; 2], size: [u32; 2], alpha: u8) {
        self.lay(at, src, size, self.0.px(), alpha);
    }
    fn put_grown(&mut self, at: POINT, src: [u32; 2], size: [u32; 2], full: [u32; 2], alpha: u8) {
        self.lay(at, src, size, full, alpha);
    }
    fn take_down(&mut self) {
        self.0.hide();
    }
}

// --------------------------------------------------------------------------------------------- the clock

/// The screen's clock: the time since this Mac started, in seconds (ScreenCaptureKit's frames are stamped on it), and when what is given to macOS now shows.
pub(crate) mod timing {
    use super::{Ordering, FRAME, SHOWN};

    /// `CLOCK_UPTIME_RAW` of `<time.h>`: the host clock CoreMedia counts in.
    const CLOCK_UPTIME_RAW: u32 = 8;
    extern "C" {
        fn clock_gettime_nsec_np(clock: u32) -> u64;
    }

    /// Now, seconds of the clock.
    pub(crate) fn seconds() -> f64 {
        // SAFETY: a plain query.
        unsafe { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) as f64 / 1e9 }
    }

    /// A window moved this many of the display's frames before one still shows in it (measured with tools/mac-overlay/check.py --only translate, on a display of 60).
    const PLACED_BEFORE: f64 = 1.2;

    /// The game's last frame showed at `t`: the display's frames come at whole numbers of them from there.
    pub(super) fn shown(t: f64) {
        SHOWN.store(t.to_bits(), Ordering::Relaxed);
    }

    /// When a window moved now shows, in the time the game's frames are told in ([`Frame::time`]): the first of the display's frames far enough ahead.
    ///
    /// [`Frame::time`]: super::Frame
    pub(crate) fn shows_at() -> f64 {
        let (frame, shown, now) = (f64::from_bits(FRAME.load(Ordering::Relaxed)), f64::from_bits(SHOWN.load(Ordering::Relaxed)), seconds());
        if !(0.002..0.1).contains(&frame) {
            return now + 0.012;
        }
        display_frame(now + PLACED_BEFORE * frame, shown, frame)
    }

    /// The first of the display's frames (each `frame` long, one of them at `shown`) at `t` or after, by a tenth of one.
    pub(super) fn display_frame(t: f64, shown: f64, frame: f64) -> f64 {
        if !(0.0..1.0).contains(&(t - shown)) {
            return t + 0.5 * frame;
        }
        shown + ((t - shown) / frame - 0.1).ceil().max(0.0) * frame
    }

    /// The first refresh (every `period` from the one at `vblank`) after the next 2 ms from `now`.
    #[cfg(test)]
    pub(crate) fn next_refresh(now: f64, vblank: f64, period: f64) -> f64 {
        let k = ((now + 0.002 - vblank) / period).ceil().max(0.0);
        vblank + k * period
    }
}
