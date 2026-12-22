//! A capture in 3D inside a sheet, on the desktop, where nothing can stand around the person (Enzo's request: a press on a capture shows it in 3D).
//! Seen from inside, from where it was taken, as the Orbiters window's viewer shows it (Enzo, 2026-11-09: not the small cut-out round of it): the
//! same renderer as VR's ([`FaceRenderer`]), drawn from its own thread into a picture the sheet paints, live, looked around with the mouse.
//!
//! What it may cost, beside a running game: the budget the 3D view holds in VR ([`DUTY`]), and no more frames a second than a slow turn needs.
//! Nothing is drawn while nothing moves. The picture gets smaller, and later larger again, by what the last ones took. Everything of it,
//! on the GPU and in memory, goes with its thread when the view closes.
//!
//! On a Mac it is drawn straight to the screen, in a layer of the page's own window ([`super::live_layer`], batch 1222): at the display's own pace while a hand
//! has it, as sharp as the screen where it rests, and with no picture through memory nor the page painted again for one. Without its layer (the page
//! painted for a file, a layer macOS did not give) it is the picture the sheet paints, as on Windows.

use orbiters_core::locks::*;
use super::super::worlds::catalog::{self, Capture};
use super::super::worlds::pacing::DUTY;
use super::super::worlds::render::{self, FaceRenderer};
use super::super::worlds::stereo;
use orbiters_openvr::Matrix34;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Sizes of the picture, largest first (16:9, as a sheet's page).
const SIZES: [[u32; 2]; 3] = [[960, 540], [720, 405], [540, 304]];
/// Where it starts.
const START_SIZE: usize = 1;
/// No more often than this: enough for a slow turn, and for a drag to feel held.
const FRAME: Duration = Duration::from_millis(50);
/// The slow turn sways around where it is, this far each way (radians) and this fast (radians of its sine a second): a capture is mostly taken from one side, and its back is
/// no sight to turn to by itself. A hand may take it anywhere.
const SWAY: f32 = 0.6;
const SWAY_RATE: f32 = 0.4;
/// A drag leaves the view where it was put for this long before the slow turn goes on.
const STAYS_AFTER_A_DRAG: Duration = Duration::from_secs(4);
/// A frame's cost over this makes the picture smaller; under the second, larger.
const TOO_LONG_MS: f32 = 22.0;
const ROOM_MS: f32 = 7.0;
/// How far down and up it may be looked, in radians from level.
const PITCH: (f32, f32) = (-0.55, 0.75);
/// Half the frame's height, as a tangent at zoom 1: about the Orbiters window's viewer's view.
const TANGENT: f32 = 0.58;
/// What is left of what it shows, zoomed all the way out and in.
const ZOOM: (f32, f32) = (0.35, 1.6);
/// How soon a view drawn straight to the screen is where the hand put it, in seconds (the time for two thirds of the way): a turn, and coming closer.
const TURN_FOLLOWS: f32 = 0.028;
const ZOOM_FOLLOWS: f32 = 0.07;

/// A picture of it, and the plate it stands on as a line in the picture (0 to 1 from its top left).
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
    pub plate: Vec<[f32; 2]>,
}

/// How it is getting on.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewState {
    Loading,
    Shown,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    yaw: f32,
    pitch: f32,
    zoom: f32,
}

impl Default for Pose {
    fn default() -> Self {
        // A little down at rest: more of the place and less of its sky, which a capture knows least (the round 19 pre-check saw a smeared sky fill a whole page).
        Self { yaw: 0.0, pitch: -0.14, zoom: 1.0 }
    }
}

impl Pose {
    /// On its way to `goal`, `dt` seconds later, and there once what is left cannot be seen: a mouse says where it is in steps, and a wheel's notch is a jump.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn toward(self, goal: Self, dt: f32) -> Self {
        let (turn, near) = (1.0 - (-dt / TURN_FOLLOWS).exp(), 1.0 - (-dt / ZOOM_FOLLOWS).exp());
        // The short way round.
        let yaw = (goal.yaw - self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        let (pitch, zoom) = (goal.pitch - self.pitch, goal.zoom - self.zoom);
        if yaw.abs() < 3e-4 && pitch.abs() < 3e-4 && zoom.abs() < 5e-4 {
            return goal;
        }
        Self { yaw: (self.yaw + yaw * turn).rem_euclid(std::f32::consts::TAU), pitch: self.pitch + pitch * turn, zoom: self.zoom + zoom * near }
    }

    /// Two fingers opened or closed on a trackpad: `by` times nearer.
    fn pinched(mut self, by: f32) -> Self {
        self.zoom = (self.zoom / by.clamp(0.2, 5.0)).clamp(ZOOM.0, ZOOM.1);
        self
    }

    fn turned(mut self, yaw: f32, pitch: f32) -> Self {
        self.yaw = (self.yaw + yaw).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + pitch).clamp(PITCH.0, PITCH.1);
        self
    }

    fn zoomed(mut self, notches: f32) -> Self {
        self.zoom = (self.zoom * 0.88f32.powf(notches)).clamp(ZOOM.0, ZOOM.1);
        self
    }
}

/// How far the slow turn has it turned, `seconds` of it along.
fn sway(seconds: f32) -> f32 {
    SWAY * (seconds * SWAY_RATE).sin()
}

/// Where on the screen a view drawn straight to it shows.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Its size there, in the screen's pixels.
    pub px: [u32; 2],
    /// How long one of the display's frames lasts.
    pub frame: Duration,
}

#[derive(Default)]
struct Asked {
    pose: Pose,
    /// A hand is on it, or was lately: when it was let go.
    held: bool,
    let_go: Option<Instant>,
    /// Where it shows on the screen, once its layer is there.
    place: Option<Place>,
    /// Counts what was asked: a view at rest waits for more ([`Shared::news`]).
    count: u64,
}

struct Shared {
    asked: Mutex<Asked>,
    /// Something was asked of it, or it is to stop.
    news: Condvar,
    /// The layer it is drawn straight to, and whether it is by now.
    #[cfg(target_os = "macos")]
    layer: Option<Arc<super::live_layer::LiveLayer>>,
    straight: AtomicBool,
    stop: AtomicBool,
    /// The largest of [`SIZES`] worth drawing where it shows now (a side panel's frame, or the whole page).
    largest: AtomicUsize,
    frame: Mutex<Option<Frame>>,
    state: Mutex<ViewState>,
    costs: Mutex<Costs>,
    /// It shows a first picture whose final one is still on its way.
    sharpening: AtomicBool,
}

/// What it cost so far, for the report and for whoever looks at the log.
#[derive(Clone, Copy, Debug, Default)]
pub struct Costs {
    pub frames: u32,
    pub total_ms: f32,
    pub longest_ms: f32,
    pub load_ms: f32,
    pub splats: usize,
    pub width: u32,
}

impl Shared {
    fn cost(&self, ms: f32, width: u32) {
        let mut costs = self.costs.locked();
        costs.frames += 1;
        costs.total_ms += ms;
        costs.longest_ms = costs.longest_ms.max(ms);
        costs.width = width;
    }

    /// Until something more than the `count`th thing is asked, or for `most`.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn wait(&self, count: u64, most: Duration) {
        let asked = self.asked.locked();
        if asked.count == count {
            drop(self.news.wait_timeout_locked(asked, most));
        }
    }

    fn ask(&self, change: impl FnOnce(&mut Asked)) {
        let mut asked = self.asked.locked();
        change(&mut asked);
        asked.count = asked.count.wrapping_add(1);
        drop(asked);
        self.news.notify_all();
    }
}

/// The view while a capture is open on a sheet. Dropped, its thread ends, and all it holds goes with it.
pub struct SheetView {
    shared: Arc<Shared>,
}

impl SheetView {
    /// Starts showing the capture in `dir`; `turning` says whether it turns by itself (Reduce motion: not).
    /// A first picture still sharpening (orbiters_core::reconstruction::read_first) changes to the final one by itself, in place.
    pub fn open(dir: PathBuf, turning: bool) -> Self {
        let read = dir.clone();
        Self::open_following(move || catalog::read_local(&read, &Default::default()), turning, 0, Some(dir))
    }

    /// [`SheetView::open`], drawn straight to the screen when `straight` and the system has a layer for it (a Mac): its owner lays the layer
    /// ([`SheetView::layer`]) in the page's window and says how large it is there ([`SheetView::placed`]).
    pub fn open_on(dir: PathBuf, turning: bool, straight: bool) -> Self {
        let read = dir.clone();
        Self::start(move || catalog::read_local(&read, &Default::default()), turning, 0, Some(dir), straight)
    }

    /// The same, of what `load` gets, wherever that is: `largest` is the largest of [`SIZES`] it is worth drawing, for where it is shown.
    pub fn open_with(load: impl FnOnce() -> anyhow::Result<Capture> + Send + 'static, turning: bool, largest: usize) -> Self {
        Self::open_following(load, turning, largest, None)
    }

    /// [`SheetView::open_with`], following the session `follow` from a first picture to its final one.
    pub fn open_following(load: impl FnOnce() -> anyhow::Result<Capture> + Send + 'static, turning: bool, largest: usize, follow: Option<PathBuf>) -> Self {
        Self::start(load, turning, largest, follow, false)
    }

    fn start(load: impl FnOnce() -> anyhow::Result<Capture> + Send + 'static, turning: bool, largest: usize, follow: Option<PathBuf>, straight: bool) -> Self {
        #[cfg(not(target_os = "macos"))]
        let _ = straight;
        let shared = Arc::new(Shared {
            asked: Mutex::new(Asked::default()),
            news: Condvar::new(),
            #[cfg(target_os = "macos")]
            layer: if straight { super::live_layer::LiveLayer::new().map(Arc::new) } else { None },
            straight: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            largest: AtomicUsize::new(largest.min(SIZES.len() - 1)),
            frame: Mutex::new(None),
            state: Mutex::new(ViewState::Loading),
            costs: Mutex::new(Costs::default()),
            sharpening: AtomicBool::new(false),
        });
        let for_thread = shared.clone();
        let spawned = std::thread::Builder::new().name("orbit-sheet-view".into()).spawn(move || {
            let mut step = Step("reading the capture"); // i18n: not shown (the log)
            if let Err(e) = run(&for_thread, load, turning, &mut step, follow) {
                if stopped(&for_thread, &e) {
                    // The person left the page as it loaded: no failure (batch 1214, production 550).
                    log_info!("the sheet's 3D view: stopped while {step}", step = orbiters_core::app_log::Word(step.0));
                } else {
                    // The step it failed at, and the kinds of what failed (batch 1209: "an error of words alone" told nothing).
                    log_warn!("the sheet's 3D view: {step}: {e:#}", step = orbiters_core::app_log::Word(step.0), e = e);
                }
                for_thread.straight.store(false, Ordering::Release);
                *for_thread.state.locked() = ViewState::Failed(format!("{e:#}"));
            }
        });
        if let Err(e) = spawned {
            *shared.state.locked() = ViewState::Failed(e.to_string());
        }
        Self { shared }
    }

    /// Where it shows grew or shrank: `largest` is the largest of [`SIZES`] worth drawing now.
    pub fn set_largest(&self, largest: usize) {
        self.shared.largest.store(largest.min(SIZES.len() - 1), Ordering::Relaxed);
    }

    /// The layer it is drawn straight to: to lie in the page's window where the view shows, while it lives.
    #[cfg(target_os = "macos")]
    pub fn layer(&self) -> Option<&Arc<super::live_layer::LiveLayer>> {
        self.shared.layer.as_ref()
    }

    /// Where its layer lies now; none, and it draws nothing until it lies somewhere again.
    #[cfg(target_os = "macos")]
    pub fn placed(&self, place: Option<Place>) {
        if self.shared.asked.locked().place != place {
            self.shared.ask(|asked| asked.place = place);
        }
    }

    /// What it shows is on its layer, not in a picture for the page to paint: the page leaves its place clear.
    pub fn straight(&self) -> bool {
        self.shared.straight.load(Ordering::Acquire)
    }

    /// The newest picture, once.
    pub fn take_frame(&self) -> Option<Frame> {
        self.shared.frame.locked().take()
    }

    pub fn state(&self) -> ViewState {
        self.shared.state.locked().clone()
    }

    pub fn costs(&self) -> Costs {
        *self.shared.costs.locked()
    }

    /// It shows a first picture, and changes to the final one by itself once that is there.
    pub fn sharpening(&self) -> bool {
        self.shared.sharpening.load(Ordering::Relaxed)
    }

    /// A hand took it, or let it go.
    pub fn hold(&self, held: bool) {
        self.shared.ask(|asked| {
            if asked.held && !held {
                asked.let_go = Some(Instant::now());
            }
            asked.held = held;
        });
    }

    /// The pointer moved this far over it, in the sheet's page's units.
    pub fn turn(&self, dx: f32, dy: f32) {
        self.shared.ask(|asked| asked.pose = asked.pose.turned(dx * 0.008, dy * 0.005));
    }

    /// The mouse's wheel, in notches: up comes closer.
    pub fn zoom(&self, notches: f32) {
        self.shared.ask(|asked| {
            asked.pose = asked.pose.zoomed(notches);
            asked.let_go = Some(Instant::now());
        });
    }

    /// A trackpad's pinch: `by` times nearer (over 1 as the fingers open).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn pinch(&self, by: f32) {
        self.shared.ask(|asked| {
            asked.pose = asked.pose.pinched(by);
            asked.let_go = Some(Instant::now());
        });
    }
}

impl Drop for SheetView {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.ask(|_| {});
    }
}

/// How bright what shows is brought to, at most, on average: a night capture stood dim on a flat stage (round 16's judges).
const LIFT_TO: f32 = 0.4;

/// The gamma that lifts a dark picture's middle tones toward [`LIFT_TO`], from what its first picture shows; none for one bright enough.
fn lift_gamma(rgba: &[u8]) -> Option<f32> {
    let (mut sum, mut n) = (0.0f64, 0u64);
    for px in rgba.chunks_exact(4).filter(|px| px[3] > 200) {
        sum += (0.2126 * px[0] as f64 + 0.7152 * px[1] as f64 + 0.0722 * px[2] as f64) / 255.0;
        n += 1;
    }
    let mean = (sum / n.max(1) as f64) as f32;
    if n == 0 || mean >= LIFT_TO || mean <= 0.01 {
        return None;
    }
    Some((LIFT_TO.ln() / mean.ln()).clamp(0.5, 1.0))
}

/// [`lift_gamma`] for each value a colour has.
fn lift_table(rgba: &[u8]) -> Option<[u8; 256]> {
    let gamma = lift_gamma(rgba)?;
    Some(std::array::from_fn(|v| ((v as f32 / 255.0).powf(gamma) * 255.0).round() as u8))
}

/// Lifts a premultiplied picture by `table`.
fn lift(rgba: &mut [u8], table: &[u8; 256]) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a == 0 {
            continue;
        }
        for c in &mut px[..3] {
            let straight = ((*c as u32 * 255 + a / 2) / a).min(255) as usize;
            *c = ((table[straight] as u32 * a + 127) / 255) as u8;
        }
    }
}

/// The step [`run`] is at, said with what failed there (words of the source alone).
struct Step(&'static str);

/// Whether the view's work ended because it is no longer wanted (the view closed, or its load told to stop), not failed.
fn stopped(shared: &Shared, e: &anyhow::Error) -> bool {
    shared.stop.load(Ordering::Relaxed) || catalog::no_longer_wanted(e)
}

/// How often a first picture looks whether its final one is there.
const FOLLOW_EVERY: Duration = Duration::from_millis(500);

/// A first picture (batch 1231): its final one is read beside the drawing once it is there, then drawn from the same eye, placement and brightness, in
/// place: nothing moves and nothing flashes.
struct Follow {
    dir: Option<PathBuf>,
    looked: Instant,
    coming: Option<std::sync::mpsc::Receiver<anyhow::Result<Capture>>>,
}

impl Follow {
    fn new(dir: Option<PathBuf>, shared: &Shared) -> Self {
        shared.sharpening.store(dir.is_some(), Ordering::Relaxed);
        Self { dir, looked: Instant::now(), coming: None }
    }

    /// The final one, once, when it was read.
    fn came(&mut self) -> anyhow::Result<Option<Capture>> {
        if let Some(rx) = &self.coming {
            match rx.try_recv() {
                Ok(Ok(sharp)) => {
                    self.dir = None;
                    self.coming = None;
                    return Ok(Some(sharp));
                }
                Ok(Err(e)) => {
                    // The first picture stays; it is looked for again.
                    log_warn!("the sheet's 3D view: the final picture could not be read: {e:#}", e = e); // i18n: not shown (the log)
                    self.coming = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.coming = None,
            }
        } else if let Some(dir) = self.dir.as_ref().filter(|_| self.looked.elapsed() >= FOLLOW_EVERY) {
            self.looked = Instant::now();
            if orbiters_core::reconstruction::read_report(dir).is_some() {
                let (tx, rx) = std::sync::mpsc::channel();
                let dir = dir.clone();
                std::thread::Builder::new().name("orbit-sheet-final".into()).spawn(move || {
                    let _ = tx.send(catalog::read_local(&dir, &Default::default()).and_then(|c| if c.first { anyhow::bail!("not final yet") /* i18n: not shown (the log) */ } else { Ok(c) }));
                })?;
                self.coming = Some(rx);
            }
        }
        Ok(None)
    }
}

/// The capture on the GPU, seen from where it was taken.
struct Drawing {
    renderer: FaceRenderer,
    placement: stereo::Placement,
    eye_height: f32,
    all: usize,
    turning: bool,
    /// How long the slow turn has gone on, in seconds of its own.
    swaying: f32,
}

impl Drawing {
    /// Puts `capture` in place of what is drawn, seen from the same eye.
    fn take(&mut self, capture: &Capture, shared: &Shared) -> anyhow::Result<()> {
        self.renderer.load(capture)?;
        self.renderer.make_transparent()?;
        self.all = capture.gaussians.len();
        shared.costs.locked().splats = self.all;
        Ok(())
    }

    /// Where it is to look `dt` seconds after the last time, and whether it goes by itself: it looks slowly around, unless a hand has it or just had it.
    fn goal(&mut self, asked: &Asked, dt: f32) -> (Pose, bool) {
        let free = !asked.held && asked.let_go.is_none_or(|t| t.elapsed() >= STAYS_AFTER_A_DRAG);
        if self.turning && free {
            self.swaying += dt;
        }
        (asked.pose.turned(sway(self.swaying), 0.0), self.turning && free)
    }

    fn camera(&self, pose: Pose, [w, h]: [u32; 2], aspect: f32) -> orbiters_reconstruct::camera::Camera {
        let head = looking(self.eye_height, pose);
        // The wheel narrows the view: nearer what is in its middle.
        let tangent = TANGENT * pose.zoom;
        stereo::eye_camera(&head, [-tangent * aspect, tangent * aspect, -tangent, tangent], w, h, &self.placement)
    }
}

fn run(shared: &Shared, load: impl FnOnce() -> anyhow::Result<Capture>, turning: bool, step: &mut Step, follow: Option<PathBuf>) -> anyhow::Result<()> {
    let started = Instant::now();
    // All of it, as the Orbiters window shows it: nothing cut round its middle.
    *step = Step("reading the capture"); // i18n: not shown (the log)
    let capture = load()?;
    if shared.stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    *step = Step("opening the GPU"); // i18n: not shown (the log)
    let instance = render::instance();
    let (adapter, device, queue) = render::device_of(&instance, None, false)?;
    crate::gpu::report_errors(&device);
    *step = Step("loading the splats on the GPU"); // i18n: not shown (the log)
    let mut renderer = FaceRenderer::new(device, queue);
    renderer.load(&capture)?;
    renderer.make_transparent()?;
    *step = Step("drawing"); // i18n: not shown (the log)
    {
        let mut costs = shared.costs.locked();
        costs.load_ms = started.elapsed().as_secs_f32() * 1000.0;
        costs.splats = capture.gaussians.len();
    }
    // The eye where it was taken from, at its height over its ground, looking the way it looked.
    let eye_height = capture.view.eye()[1] - capture.view.ground();
    let level = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, eye_height], [0.0, 0.0, 1.0, 0.0]] };
    let placement = stereo::Placement::at(&capture.view, &level);
    let drawing = Drawing { renderer, placement, eye_height, all: capture.gaussians.len(), turning, swaying: 0.0 };
    let follow = Follow::new(follow.filter(|_| capture.first), shared);
    drop(capture);
    #[cfg(target_os = "macos")]
    if let Some(layer) = &shared.layer {
        match super::live_layer::Screen::new(&instance, &adapter, &drawing.renderer.device, &drawing.renderer.queue, layer.clone()) {
            Ok(screen) => return run_straight(shared, screen, drawing, follow, step),
            // The picture the page paints, then.
            Err(e) => log_warn!("the sheet's 3D view: its layer: {e:#}", e = e), // i18n: not shown (the log)
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = adapter;
    run_in_pictures(shared, drawing, follow, step)
}

/// Draws pictures for the sheet to paint.
fn run_in_pictures(shared: &Shared, mut drawing: Drawing, mut follow: Follow, step: &mut Step) -> anyhow::Result<()> {
    let (mut size, mut drawn, mut last, mut smooth_ms) = (START_SIZE.max(shared.largest.load(Ordering::Relaxed)), None::<(Pose, usize)>, Instant::now(), 0.0f32);
    let mut lifted: Option<Option<[u8; 256]>> = None;
    while !shared.stop.load(Ordering::Relaxed) {
        if let Some(sharp) = follow.came()? {
            *step = Step("loading the final splats on the GPU"); // i18n: not shown (the log)
            drawing.take(&sharp, shared)?;
            *step = Step("drawing"); // i18n: not shown (the log)
            drawn = None;
            shared.sharpening.store(false, Ordering::Relaxed);
        }
        let (pose, _) = drawing.goal(&shared.asked.locked(), last.elapsed().as_secs_f32());
        last = Instant::now();
        if drawn == Some((pose, size)) {
            std::thread::sleep(FRAME);
            continue;
        }
        // Shown smaller now: no larger than it is worth.
        let largest = shared.largest.load(Ordering::Relaxed);
        if size < largest {
            size = largest;
        }
        let [w, h] = SIZES[size];
        let camera = drawing.camera(pose, [w, h], w as f32 / h as f32);
        let began = Instant::now();
        let mut rgba = drawing.renderer.render_view(&camera, drawing.all)?;
        // A dark capture is lifted, by what its first picture shows (round 16's judges).
        if lifted.is_none() {
            lifted = Some(lift_table(&rgba));
        }
        if let Some(Some(table)) = &lifted {
            lift(&mut rgba, table);
        }
        let ms = began.elapsed().as_secs_f32() * 1000.0;
        smooth_ms = if smooth_ms == 0.0 { ms } else { smooth_ms * 0.8 + ms * 0.2 };
        shared.cost(ms, w);
        *shared.frame.locked() = Some(Frame { size: [w as usize, h as usize], rgba, plate: Vec::new() });
        *shared.state.locked() = ViewState::Shown;
        drawn = Some((pose, size));
        // The budget: at most this share of the time on the GPU's side of it, as in VR.
        if smooth_ms > TOO_LONG_MS && size + 1 < SIZES.len() {
            size += 1;
            smooth_ms = 0.0;
        } else if smooth_ms > 0.0 && smooth_ms < ROOM_MS && size > largest {
            size -= 1;
            smooth_ms = 0.0;
        }
        std::thread::sleep(pause_after(ms));
    }
    Ok(())
}

/// How finely a view drawn straight to the screen is drawn while it moves, as a share of the screen's own pixels across: the finest whose picture leaves a running
/// game its time. At rest it is drawn once, whole.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const FINENESS: [f32; 6] = [1.0, 0.84, 0.7, 0.58, 0.48, 0.4];
/// The last of [`FINENESS`] that still looks sharp enough on its own.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SOFT_FROM: usize = 3;
/// What share of the time it may draw while a hand has it, and while it only turns by itself ([`DUTY`], what the 3D view has in VR).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const HELD_DUTY: f32 = 0.55;
/// The slow turn has no use for more pictures a second than this.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SWAY_FRAME: Duration = Duration::from_micros(16_600);

/// What the pictures took lately, and how finely the next is drawn.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug)]
struct Pace {
    at: usize,
    smooth_ms: f32,
    since: u32,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Pace {
    fn new() -> Self {
        // The middle: the first pictures say which way.
        Self { at: 2, smooth_ms: 0.0, since: 0 }
    }

    fn fineness(&self) -> f32 {
        FINENESS[self.at]
    }

    /// The longest a picture may take for it to come at every one of the display's frames, or at sixty a second where the display shows more.
    fn room(frame: Duration) -> f32 {
        frame.max(Duration::from_micros(16_600)).as_secs_f32() * 1000.0 * HELD_DUTY
    }

    /// A picture drawn at this fineness took `ms`.
    fn took(&mut self, ms: f32, frame: Duration) {
        self.smooth_ms = if self.since == 0 { ms } else { self.smooth_ms * 0.75 + ms * 0.25 };
        self.since += 1;
        // Half of what a capture costs is its splats, however few the pixels (7 ms and 7 more at 0.7, on an M3): below this it is soft for little, so only where
        // it is far over its room.
        let roomier = |at: usize| if at > SOFT_FROM { 1.6 } else { 1.0 };
        let room = Self::room(frame) * roomier(self.at + 1);
        // One long picture is a hiccup; three are what it costs.
        if self.smooth_ms > room && self.since >= 3 && self.at + 1 < FINENESS.len() {
            self.to(self.at + 1);
        } else if self.at > 0 && self.since >= 12 {
            // What a finer one would take grows with its pixels, at most.
            let finer = (FINENESS[self.at - 1] / FINENESS[self.at]).powi(2);
            if self.smooth_ms * finer < Self::room(frame) * roomier(self.at) * 0.8 {
                self.to(self.at - 1);
            }
        }
    }

    fn to(&mut self, at: usize) {
        *self = Self { at, smooth_ms: self.smooth_ms, since: 0 };
    }

    /// From one picture's start to the next's.
    fn interval(&self, ms: f32, frame: Duration, held: bool) -> Duration {
        let (least, duty) = if held { (frame, HELD_DUTY) } else { (frame.max(SWAY_FRAME), DUTY as f32) };
        least.max(Duration::from_secs_f32((ms / 1000.0 / duty).min(0.25)))
    }
}

/// The size of a picture `share` as fine as the screen's `px`: whole pixels, and never none.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn drawn_size(px: [u32; 2], share: f32) -> [u32; 2] {
    px.map(|v| ((v as f32 * share).round() as u32).clamp(16.min(v), v))
}

/// Draws it straight to the screen: at rest once, as fine as the screen is, then not at all until something is asked of it.
#[cfg(target_os = "macos")]
fn run_straight(shared: &Shared, mut screen: super::live_layer::Screen, mut drawing: Drawing, mut follow: Follow, step: &mut Step) -> anyhow::Result<()> {
    use super::live_layer::Given;
    let mut pace = Pace::new();
    let mut shown: Option<Pose> = None;
    let mut drawn: Option<(Pose, [u32; 2], [u32; 2])> = None;
    let mut last = Instant::now();
    let mut gamma: Option<f32> = None;
    let mut hidden = false;
    loop {
        // (what Metal makes for a picture goes with it: a thread of ours has no pool of its own)
        let rest = objc2::rc::autoreleasepool(|_| -> anyhow::Result<Option<Duration>> {
            if shared.stop.load(Ordering::Relaxed) {
                return Ok(None);
            }
            if let Some(sharp) = follow.came()? {
                *step = Step("loading the final splats on the GPU"); // i18n: not shown (the log)
                drawing.take(&sharp, shared)?;
                *step = Step("drawing"); // i18n: not shown (the log)
                drawn = None;
                shared.sharpening.store(false, Ordering::Relaxed);
            }
            let began = Instant::now();
            // (after a rest, the first step is one of the display's frames and no leap)
            let dt = began.duration_since(last).as_secs_f32().min(0.05);
            last = began;
            let (place, goal, sways, held, count) = {
                let asked = shared.asked.locked();
                let (goal, sways) = drawing.goal(&asked, dt);
                (asked.place, goal, sways, asked.held, asked.count)
            };
            // Not in a window yet, or put aside.
            let laid = shared.layer.as_ref().is_some_and(|layer| layer.laid());
            let Some(place) = place.filter(|p| laid && p.px[0] > 0 && p.px[1] > 0) else {
                drawn = None;
                shared.wait(count, FOLLOW_EVERY);
                return Ok(Some(Duration::ZERO));
            };
            let pose = shown.map_or(goal, |was| was.toward(goal, dt));
            shown = Some(pose);
            let moves = sways || held || pose != goal;
            let part = drawn_size(place.px, if moves { pace.fineness() } else { 1.0 });
            if drawn == Some((pose, place.px, part)) {
                // At rest, or held still.
                shared.wait(count, FOLLOW_EVERY);
                return Ok(Some(Duration::ZERO));
            }
            if hidden && !screen.takes() {
                shared.wait(count, FRAME * 2);
                return Ok(Some(Duration::ZERO));
            }
            let aspect = place.px[0] as f32 / place.px[1] as f32;
            // A dark capture is lifted, by what its first picture shows (round 16's judges).
            let gamma = match gamma {
                Some(gamma) => gamma,
                None => {
                    let small = SIZES[SIZES.len() - 1];
                    let first = drawing.camera(pose, small, aspect);
                    *gamma.insert(lift_gamma(&drawing.renderer.render_view(&first, drawing.all)?).unwrap_or(1.0))
                }
            };
            drawing.renderer.keep_room(place.px[0], place.px[1]);
            let target = screen.target(place.px).clone();
            let camera = drawing.camera(pose, part, aspect);
            let draws = Instant::now();
            let again = drawing.renderer.draw_into(&camera, drawing.all, &target)?;
            let ms = draws.elapsed().as_secs_f32() * 1000.0;
            let given = screen.give(part, gamma)?;
            hidden = given == Given::Hidden;
            shared.cost(ms, part[0]);
            if moves {
                pace.took(ms, place.frame);
            }
            if hidden {
                drawn = None;
                return Ok(Some(FRAME));
            }
            drawn = Some((pose, place.px, part)).filter(|_| !again);
            if !shared.straight.swap(true, Ordering::AcqRel) {
                *shared.state.locked() = ViewState::Shown;
            }
            // (a little less: the screen itself says when the next is due)
            Ok(Some(pace.interval(ms, place.frame, held || !sways).saturating_sub(began.elapsed() + Duration::from_millis(1))))
        })?;
        match rest {
            None => break,
            Some(rest) => std::thread::sleep(rest),
        }
    }
    let costs = *shared.costs.locked();
    log_info!("the sheet's 3D view: {frames} pictures of {splats} splats, {mean} ms each and {longest} ms at most, {width} pixels across last", frames = costs.frames, splats = costs.splats, mean = (costs.total_ms / costs.frames.max(1) as f32 * 10.0).round() / 10.0, longest = costs.longest_ms.round(), width = costs.width); // i18n: not shown (the log)
    Ok(())
}

/// The eye at `height` over the ground, turned by `pose`: its yaw about the up, then its pitch, up positive.
fn looking(height: f32, pose: Pose) -> Matrix34 {
    let (ys, yc) = pose.yaw.sin_cos();
    let (ps, pc) = pose.pitch.sin_cos();
    // Ry(yaw) * Rx(pitch), its columns the eye's right, up and back.
    let r = [[yc, ys * ps, ys * pc], [0.0, pc, -ps], [-ys, yc * ps, yc * pc]];
    Matrix34 { m: [[r[0][0], r[0][1], r[0][2], 0.0], [r[1][0], r[1][1], r[1][2], height], [r[2][0], r[2][1], r[2][2], 0.0]] }
}

/// How long to rest after a frame that took `ms`: at most [`DUTY`] of the time goes on drawing, and no more often than [`FRAME`].
fn pause_after(ms: f32) -> Duration {
    let wall = Duration::from_secs_f32(ms.max(0.0) / 1000.0);
    let by_duty = Duration::from_secs_f64(ms.max(0.0) as f64 / 1000.0 * (1.0 / DUTY - 1.0));
    FRAME.saturating_sub(wall).max(by_duty)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Production 550: "the sheet's 3D view: reading the capture: no longer wanted" was a warning; the person had left.
    #[test]
    fn a_load_no_longer_wanted_is_a_stop_not_a_failure() {
        let view = SheetView::open_with(
            || {
                let progress = catalog::Progress::default();
                progress.stop.store(true, Ordering::Relaxed);
                Err(progress.check().unwrap_err())
            },
            false,
            0,
        );
        let until = Instant::now() + Duration::from_secs(10);
        while matches!(*view.shared.state.locked(), ViewState::Loading) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(*view.shared.state.locked(), ViewState::Failed(_)));
        let left = catalog::Progress::default();
        left.stop.store(true, Ordering::Relaxed);
        assert!(stopped(&view.shared, &left.check().unwrap_err()));
        assert!(!stopped(&view.shared, &anyhow::anyhow!("the GPU could not be opened")));
        drop(view);
    }

    /// Round 16's judges: a night capture stood dim. A dark one is lifted toward a middle brightness; a bright one is left as it is.
    #[test]
    fn a_dark_capture_is_lifted_and_a_bright_one_left() {
        let dark: Vec<u8> = (0..400).flat_map(|_| [40u8, 40, 40, 255]).collect();
        let table = lift_table(&dark).expect("lifted");
        let mut picture = dark.clone();
        lift(&mut picture, &table);
        assert!(picture[0] > 60 && picture[3] == 255, "{}", picture[0]);
        let bright: Vec<u8> = (0..400).flat_map(|_| [200u8, 200, 200, 255]).collect();
        assert!(lift_table(&bright).is_none());
        // Half see-through stays as see-through, its colour lifted alike.
        let mut half = vec![20u8, 20, 20, 128];
        lift(&mut half, &table);
        assert_eq!(half[3], 128);
        assert!(half[0] > 20);
    }

    #[test]
    fn it_holds_the_budget_of_the_3d_view_in_vr() {
        // A cheap frame waits out the slow turn's rate.
        assert_eq!(pause_after(10.0), FRAME.saturating_sub(Duration::from_millis(10)));
        // An expensive one gives the GPU back more than it took.
        let long = pause_after(60.0);
        assert!(long.as_secs_f32() >= 0.060 * (1.0 / DUTY as f32 - 1.0) - 0.001, "{long:?}");
    }

    #[test]
    fn by_itself_it_sways_and_never_shows_its_back() {
        for i in 0..2000 {
            assert!(sway(i as f32 * 0.05).abs() <= SWAY);
        }
        assert!(SWAY < std::f32::consts::FRAC_PI_4);
        assert_eq!(sway(0.0), 0.0, "it starts from the view it was taken from");
    }

    /// Enzo: seen from inside, as the Orbiters window shows it. Level at rest, at the eye's height; looking up looks up, turning turns to its left.
    #[test]
    fn it_is_seen_from_inside_at_eye_height() {
        let level = Pose { pitch: 0.0, ..Pose::default() };
        let head = looking(1.6, level);
        assert_eq!(stereo::position(&head), [0.0, 1.6, 0.0]);
        let forward = |m: &Matrix34| stereo::scale(stereo::axis(m, 2), -1.0);
        assert!((forward(&head)[2] + 1.0).abs() < 1e-5, "it looks ahead");
        assert!(forward(&looking(1.6, Pose { pitch: 0.4, ..level }))[1] > 0.3, "up is up");
        assert!(forward(&looking(1.6, Pose { yaw: 0.4, ..level }))[0] < -0.3, "a yaw turns it");
    }

    /// A view on the screen follows the hand smoothly, the short way round, and comes to rest exactly where it was put: only then is it drawn no more.
    #[test]
    fn it_follows_the_hand_and_comes_to_rest() {
        let goal = Pose { yaw: 0.1, pitch: 0.2, zoom: 0.5 };
        let mut at = Pose { yaw: std::f32::consts::TAU - 0.1, pitch: 0.0, zoom: 1.0 };
        let first = at.toward(goal, 1.0 / 120.0);
        assert!(first.yaw > at.yaw && first != goal, "on past the turn's end, not back through all of it");
        let mut frames = 0;
        while at != goal {
            at = at.toward(goal, 1.0 / 120.0);
            frames += 1;
            assert!(frames < 120, "within a second: {at:?}");
        }
        // Most of the way of a turn within three of a display's frames at sixty a second.
        let near = Pose::default().toward(Pose { yaw: 1.0, ..Pose::default() }, 0.05);
        assert!(near.yaw > 0.8, "{near:?}");
    }

    #[test]
    fn a_pinch_comes_closer_and_stops_where_the_wheel_does() {
        assert!(Pose::default().pinched(1.2).zoom < Pose::default().zoom, "the fingers open: nearer");
        assert!(Pose::default().pinched(0.8).zoom > Pose::default().zoom);
        assert_eq!((0..40).fold(Pose::default(), |p, _| p.pinched(1.3)).zoom, ZOOM.0);
        assert_eq!((0..40).fold(Pose::default(), |p, _| p.pinched(0.7)).zoom, ZOOM.1);
    }

    /// Beside a game the pictures get coarser until one takes no more than its share of a frame, and finer again when there is room.
    #[test]
    fn a_view_on_the_screen_is_as_fine_as_there_is_room_for() {
        let frame = Duration::from_micros(8_333);
        let settle_with = |splats_ms: f32, full_ms: f32| {
            let mut pace = Pace::new();
            for _ in 0..400 {
                pace.took(splats_ms + full_ms * pace.fineness().powi(2), frame);
            }
            pace
        };
        let settle = |full_ms: f32| settle_with(0.0, full_ms);
        // The owner's capture on an M3: a coarser picture would hardly come sooner.
        assert_eq!(settle_with(7.0, 13.0).fineness(), FINENESS[SOFT_FROM]);
        assert_eq!(settle(4.0).fineness(), 1.0, "a small capture: every pixel");
        let heavy = settle(20.0);
        assert!(heavy.fineness() < 1.0 && 20.0 * heavy.fineness().powi(2) <= Pace::room(frame), "{heavy:?}");
        assert_eq!(settle(500.0).fineness(), FINENESS[FINENESS.len() - 1], "and no coarser than this");
        // One long picture changes nothing.
        let mut pace = settle(4.0);
        pace.took(14.0, frame);
        assert_eq!(pace.fineness(), 1.0);
        // As often as the display shows while a hand has it, less often by itself, and never more than its share.
        assert_eq!(pace.interval(3.0, frame, true), frame);
        assert_eq!(pace.interval(3.0, frame, false), SWAY_FRAME);
        assert!(pace.interval(30.0, frame, true) >= Duration::from_millis(54));
    }

    #[test]
    fn a_coarser_picture_keeps_whole_pixels() {
        assert_eq!(drawn_size([1600, 900], 1.0), [1600, 900]);
        assert_eq!(drawn_size([1601, 901], 0.5), [801, 451]);
        assert_eq!(drawn_size([8, 1], 0.4), [8, 1]);
    }

    #[test]
    fn it_can_be_turned_all_the_way_but_not_past_the_top() {
        let pose = Pose::default().turned(100.0, 100.0);
        assert!(pose.yaw >= 0.0 && pose.yaw < std::f32::consts::TAU);
        assert_eq!(pose.pitch, PITCH.1);
        assert_eq!(Pose::default().turned(0.0, -100.0).pitch, PITCH.0);
        assert_eq!(Pose::default().zoomed(100.0).zoom, ZOOM.0);
        assert_eq!(Pose::default().zoomed(-100.0).zoom, ZOOM.1);
    }

    /// `ORBIT_SESSION`: a real capture. Draws it as a sheet does, a few turns' worth, and says what it cost. Writes `ORBIT_OUT` as a picture over a checkerboard.
    #[test]
    #[ignore = "needs a GPU and a real session"]
    fn a_capture_turns_in_a_sheet() {
        let dir = PathBuf::from(std::env::var("ORBIT_SESSION").unwrap());
        let view = SheetView::open(dir, true);
        let began = Instant::now();
        let mut shown = Vec::new();
        while began.elapsed() < Duration::from_secs(40) {
            if let Some(frame) = view.take_frame() {
                shown.push(frame);
            }
            if let ViewState::Failed(e) = view.state() {
                panic!("{e}");
            }
            if shown.len() >= 60 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let costs = view.costs();
        println!("{costs:?}, mean {:.1} ms, in {:?}", costs.total_ms / costs.frames.max(1) as f32, began.elapsed());
        assert!(shown.len() >= 10, "it turned: {}", shown.len());
        // The size settles by what it costs: compared at the last one.
        let last = shown.last().unwrap();
        let first = shown.iter().find(|f| f.size == last.size).unwrap();
        let covered = |f: &Frame| f.rgba.chunks_exact(4).filter(|p| p[3] > 200).count() as f32 / (f.size[0] * f.size[1]) as f32;
        println!("{:.1}% solid, plate {} points", covered(first) * 100.0, first.plate.len());
        assert!(covered(first) > 0.02, "it shows");
        assert!(first.rgba != last.rgba, "and it moves");
        if let Ok(out) = std::env::var("ORBIT_OUT") {
            for (name, frame) in [("first", first), ("last", last)] {
                let (w, h) = (frame.size[0] as u32, frame.size[1] as u32);
                let mut over = frame.rgba.clone();
                for (i, p) in over.chunks_exact_mut(4).enumerate() {
                    let (x, y) = (i as u32 % w, i as u32 / w);
                    let back: u32 = if (x / 32 + y / 32) % 2 == 0 { 40 } else { 60 };
                    let a = p[3] as u32;
                    for c in p.iter_mut().take(3) {
                        *c = (*c as u32 + back * (255 - a) / 255).min(255) as u8;
                    }
                    p[3] = 255;
                }
                let path = format!("{out}-{name}.png");
                image::save_buffer(&path, &over, w, h, image::ColorType::Rgba8).unwrap();
            }
        }
    }
    /// `ORBIT_SESSION`: a real capture, drawn straight to a layer in no window as the Mac's overlay does to its page's: turned by a hand for four seconds, left at
    /// rest, let go of. Says how often and how long it drew, and this process's memory (its graphics memory is in it) before, open and after.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "needs a real session"]
    fn a_capture_turns_straight_to_a_layer() {
        let held = || orbiters_core::mac_memory::own_memory().map_or(0, |m| m.phys_footprint >> 20);
        let dir = PathBuf::from(std::env::var("ORBIT_SESSION").unwrap());
        let show = || {
            let view = SheetView::open_on(dir.clone(), false, true);
            view.layer().expect("a layer").set_laid(true);
            view.placed(Some(Place { px: [1600, 900], frame: Duration::from_micros(8_333) }));
            let began = Instant::now();
            while view.costs().frames == 0 {
                assert!(began.elapsed() < Duration::from_secs(60) && !matches!(view.state(), ViewState::Failed(_)), "{:?}", view.state());
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(view.straight());
            println!("first picture {:.2} s after it was opened, {} MB", began.elapsed().as_secs_f32(), held());
            view
        };
        // What a first use leaves for good (the system's own, once a process) is no view's.
        drop(show());
        std::thread::sleep(Duration::from_secs(3));
        let before = held();
        let view = show();
        std::thread::sleep(Duration::from_millis(1500));
        let (was, began) = (view.costs(), Instant::now());
        view.hold(true);
        while began.elapsed() < Duration::from_secs(4) {
            view.turn(2.0, 0.3);
            std::thread::sleep(Duration::from_millis(8));
        }
        view.hold(false);
        let (now, seconds) = (view.costs(), began.elapsed().as_secs_f32());
        let drawn = now.frames - was.frames;
        println!("turned: {:.1} pictures a second, {:.2} ms each, longest {:.1} ms, {} px wide, {} splats", drawn as f32 / seconds, (now.total_ms - was.total_ms) / drawn.max(1) as f32, now.longest_ms, now.width, now.splats);
        let open = held();
        std::thread::sleep(Duration::from_secs(2));
        let rest = view.costs().frames;
        std::thread::sleep(Duration::from_secs(2));
        println!("at rest: {} pictures in 2 s", view.costs().frames - rest);
        assert_eq!(view.costs().frames, rest, "at rest it draws nothing");
        drop(view);
        std::thread::sleep(Duration::from_secs(3));
        let after = held();
        println!("memory: {before} MB before, {open} open, {after} after");
        assert!(drawn as f32 / seconds > 40.0);
        assert!(after < before + (open.saturating_sub(before)) / 3 + 10, "what it held goes with it");
    }
}
