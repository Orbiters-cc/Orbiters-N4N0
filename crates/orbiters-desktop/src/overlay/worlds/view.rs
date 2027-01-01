//! The capture shown around the person: the cube's twelve SteamVR overlays (two cubes of six faces, the second taking
//! over when the head wanders off the first's centre), the render thread that draws their pictures, and what decides,
//! each turn of the overlay's loop, what to draw (stereo.rs explains why the faces stay right as the head turns).
//!
//! Cost: a new cube draws its six faces for both eyes once. After that a batch draws one wide view per eye (its field of
//! view and [`WIDE_MARGIN`] around it, at [`WIDE_DENSITY`] of the faces' density) and resamples it into the faces it
//! covers: two views of the splats a batch, whatever the faces seen. Motion admits work up to [`Quality::rate`],
//! with one batch in flight. The overlay-specific pacer slows after late scene frames overlapping its own work,
//! while keeping progress possible under persistent scene lateness. A wall-cost duty ceiling also bounds expensive
//! batches. Small movement is more responsive during motion; quiet tracking does not continuously redraw. Only
//! while still and without overload, a stale face out of view is drawn again whole for a later turn.

use orbiters_core::app_log::OrLog as _;
use super::catalog::Capture;
use super::opening::Opening;
use crate::overlay::slots;
use super::budget::Budget;
use super::pacing::{Kind, Pacer};
use orbiters_reconstruct::change_gpu::{Pace, Wave};
use super::render::FaceRenderer;
use super::stereo::{self, Cube, Placement, PlayCamera, V3};
use orbiters_openvr::{self as vr, compositor::Eye, overlay_flag, Pose, Universe, MAX_DEVICES};
use orbiters_i18n::{tr, tr_ctx};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Metres from the cube's centre to its faces.
pub const HALF_M: f32 = 1.5;
/// How far (each axis) an eye may go from the cube's centre before a new cube takes over.
pub const REACH_M: f32 = 0.45;
/// Texels past each side of a face (the overlap that hides seams).
pub const MARGIN: u32 = 4;
/// A batch goes once an eye moved this far, or the head turned this far (radians) since the last one.
pub const MOVED_M: f32 = 0.0025;
pub const TURNED: f32 = 0.07;
/// How much wider than the eye's field of view (radians, every side) a wide view is: the head may turn that far before
/// the next batch without reaching pictures drawn from an older place.
pub const WIDE_MARGIN: f32 = 0.105;
/// A wide view's pixels per unit of tangent, against the faces' at their centres (its edges are far denser: a
/// pinhole view's density grows towards its sides).
pub const WIDE_DENSITY: f32 = 0.8;
/// A wide view's pixels across at most.
const WIDE_MAX: u32 = 3072;
/// The faces' margin for being counted in view (radians), for the faces drawn again whole.
pub const TURN_MARGIN: f32 = 0.45;
/// A face out of view is drawn again whole at most this often, once an eye moved [`STALE_M`] since it was.
const UNSEEN_EVERY: Duration = Duration::from_millis(300);
const STALE_M: f32 = 0.03;
/// The capture appears from its start view outward over this long (the world viewer's revealSeconds), fading in over
/// [`FADE_IN`]; it fades out over [`FADE_OUT`] when hidden.
pub const REVEAL: Duration = Duration::from_millis(900);
pub(super) const FADE_IN: Duration = Duration::from_millis(450);
pub(super) const FADE_OUT: Duration = Duration::from_millis(350);
/// The overlays' alpha with "See VRChat" on.
pub const SEE_THROUGH_ALPHA: f32 = 0.55;

/// How sharp the faces are: pixels per eye across a face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Quality {
    Performance,
    #[default]
    Balanced,
    High,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::Performance, Quality::Balanced, Quality::High];

    pub fn pixels(self) -> u32 {
        match self {
            Quality::Performance => 768,
            Quality::Balanced => 1024,
            Quality::High => 1440,
        }
    }

    /// Its name as saved in pictures' names and files: English in every language, read back by tools.
    pub fn label(self) -> &'static str {
        match self {
            Quality::Performance => "Light", // i18n: not shown
            Quality::Balanced => "Balanced", // i18n: not shown (see label(): the name kept in files, shown_label() has the shown one)
            Quality::High => "Sharp", // i18n: not shown (see label(): the name kept in files, shown_label() has the shown one)
        }
    }

    /// Its name for a person, in the language now. "Light" here is how little it asks of the computer, not a lamp.
    pub fn shown_label(self) -> &'static str {
        match self {
            Quality::Performance => tr_ctx("quality", "Light"),
            Quality::Balanced => tr_ctx("quality", "Balanced"),
            Quality::High => tr_ctx("quality", "Sharp"),
        }
    }

    /// Batches a second at most: how often parallax follows the eyes.
    pub fn rate(self) -> f32 {
        match self {
            Quality::Performance => 20.0,
            Quality::Balanced => 30.0,
            Quality::High => 45.0,
        }
    }

    /// The wide views' pixels per unit of tangent.
    pub fn wide_per_tan(self) -> f32 {
        self.pixels() as f32 / 2.0 * WIDE_DENSITY
    }
}

/// What a batch draws.
#[derive(Clone, Debug)]
pub enum Work {
    /// Faces drawn whole, for both eyes: a new cube's six, or one out of view now and then. (face, texture slot)
    Faces(Vec<(usize, usize)>),
    /// Each eye's wide view, resampled into the faces it covers. (face, texture slot)
    Wide { cameras: [PlayCamera; 2], faces: Vec<(usize, usize)> },
    /// A new cube taking over from one that shows (batch 1229, stereo + cull): its six faces drawn once from its centre at half their resolution
    /// (both eyes alike), then each eye's wide view resampled over them, as a [`Work::Wide`] batch does. What the eyes see is the wide views', as
    /// with every batch; only what lies out of view is softer and flat until a wide view or a face drawn whole replaces it. Half the GPU of the
    /// twelve faces drawn whole: the hitch a step across the cube's edge made.
    Switch { cameras: [PlayCamera; 2], faces: Vec<(usize, usize)> },
}

impl Work {
    pub fn kind(&self) -> Kind {
        match self {
            Work::Wide { .. } => Kind::Wide,
            Work::Faces(faces) if faces.len() == 6 => Kind::Cube,
            Work::Switch { .. } => Kind::Cube,
            _ => Kind::Face,
        }
    }

    pub fn faces(&self) -> &[(usize, usize)] {
        match self {
            Work::Faces(f) | Work::Wide { faces: f, .. } | Work::Switch { faces: f, .. } => f,
        }
    }
}

/// A batch of pictures to draw.
pub struct Job {
    pub id: u64,
    pub cube: Cube,
    /// Which of the two cubes it is for.
    pub cube_index: usize,
    pub placement: Placement,
    pub eyes: [V3; 2],
    pub work: Work,
    /// Small: what of it is drawn (a round in the room, all behind a near edge in a panel's hole), with the capture to read that from.
    pub clip: Option<(stereo::Cut, Arc<Capture>)>,
    /// Small in a panel's hole: our backdrop under what the splats leave, where the rays go through the hole (opening.rs).
    pub opening: Option<Opening>,
    /// Splats drawn (the first ones: the reveal).
    pub count: usize,
}

/// How a capture opens until the person picks the other way on its page: small before them (Enzo, batch 2026-11-30: "Small
/// here" is the default, no longer "Around me"). What they pick holds while that capture shows, as before.
pub const SMALL_FIRST: bool = true;

/// A move of VRChat's world in one turn larger than this is a step or a jump (a turn in steps, a teleport): every face anew.
const JUMPED_RAD: f32 = 0.15;
const JUMPED_M: f32 = 0.3;
/// The faces' quads are turned again once what they should be turned by differs by this much (radians: 0.02 degrees).
const QUAD_TURN_FROM_RAD: f32 = 0.000_35;

type R3 = [[f32; 3]; 3];
const R3_IDENTITY: R3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn rotation3(m: &vr::Matrix34) -> R3 {
    std::array::from_fn(|i| [m.m[i][0], m.m[i][1], m.m[i][2]])
}

fn transposed3(r: &R3) -> R3 {
    std::array::from_fn(|i| [r[0][i], r[1][i], r[2][i]])
}

/// Turning by `r` about `at`.
fn about(r: &R3, at: V3) -> vr::Matrix34 {
    let moved = stereo::sub(at, [r[0][0] * at[0] + r[0][1] * at[1] + r[0][2] * at[2], r[1][0] * at[0] + r[1][1] * at[1] + r[1][2] * at[2], r[2][0] * at[0] + r[2][1] * at[1] + r[2][2] * at[2]]);
    vr::Matrix34 { m: std::array::from_fn(|i| [r[i][0], r[i][1], r[i][2], moved[i]]) }
}

/// How long the device and shaders stay with nothing shown, for the next capture to need no getting ready.
const IDLE_KEEPS_GPU: Duration = Duration::from_secs(30);

/// VRChat's setting for how it turns: `VRC_INPUT_COMFORT_TURNING`, on for steps. It is read when a capture shows; if it cannot be read, smoothly, VRChat's default.
#[cfg(windows)]
pub(crate) fn vrchat_turns_in_steps() -> Option<bool> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: the buffer and its size are valid for the call, and the type asked for is that size.
    let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from("Software\\VRChat\\VRChat"), &HSTRING::from("VRC_INPUT_COMFORT_TURNING_h2182102264"), RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut size)) };
    status.is_ok().then_some(value != 0)
}

#[cfg(target_os = "linux")]
pub(crate) fn vrchat_turns_in_steps() -> Option<bool> {
    orbiters_core::proton::vrchat()?.prefix.vrchat_registry().u32("VRC_INPUT_COMFORT_TURNING_h2182102264").map(|v| v != 0)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn vrchat_turns_in_steps() -> Option<bool> {
    None
}

/// Draws a batch on `renderer`: into the faces' pictures, then copied to `targets` (face × 2 + slot), for the benches and films.
pub fn draw(renderer: &mut FaceRenderer, job: &Job, targets: &[&eframe::wgpu::Texture]) -> anyhow::Result<bool> {
    let publish: Vec<(usize, &eframe::wgpu::Texture)> = job.work.faces().iter().map(|&(f, slot)| (f, targets[f * 2 + slot])).collect();
    draw_into(renderer, job, &publish)
}

/// Draws a batch on `renderer`, then copied to `publish`: each of its faces with its texture.
pub fn draw_into(renderer: &mut FaceRenderer, job: &Job, publish: &[(usize, &eframe::wgpu::Texture)]) -> anyhow::Result<bool> {
    renderer.clip(job.clip.as_ref());
    match &job.work {
        Work::Faces(faces) => {
            for &(face, _) in faces {
                for eye in 0..2 {
                    renderer.render_master(&job.cube, &job.placement, job.eyes[eye], eye, face, job.count, job.opening.as_ref())?;
                }
            }
            renderer.resample(&job.cube, &[], publish, job.opening.as_ref());
        }
        Work::Switch { cameras, faces } => {
            for &(face, _) in faces {
                renderer.render_backdrop(&job.cube, &job.placement, face, job.count, job.opening.as_ref())?;
            }
            for (eye, camera) in cameras.iter().enumerate() {
                renderer.render_wide(eye, camera, &job.placement, job.count)?;
            }
            let jobs: Vec<(usize, usize, PlayCamera)> =
                faces.iter().flat_map(|&(f, _)| (0..2).filter(move |&e| job.cube.face_in(f, &cameras[e])).map(move |e| (f, e, cameras[e]))).collect();
            renderer.resample(&job.cube, &jobs, publish, job.opening.as_ref());
        }
        Work::Wide { cameras, faces } => {
            for (eye, camera) in cameras.iter().enumerate() {
                renderer.render_wide(eye, camera, &job.placement, job.count)?;
            }
            let jobs: Vec<(usize, usize, PlayCamera)> =
                faces.iter().flat_map(|&(f, _)| (0..2).filter(move |&e| job.cube.face_in(f, &cameras[e])).map(move |e| (f, e, cameras[e]))).collect();
            renderer.resample(&job.cube, &jobs, publish, job.opening.as_ref());
        }
    }
    renderer.finish()
}

enum Ask {
    /// A capture, and whether nothing shows around it.
    Load(Arc<Capture>, bool),
    Width(u32),
    /// The wide views' largest size (the chosen quality's density) with the faces' width, and the edge lift of the next batches (batch 1229
    /// budget: [`FaceRenderer::wide_room`], [`FaceRenderer::sharpen`]).
    Density { room: (u32, u32), face_width: u32, sharpen: f32 },
    /// A batch, with how the change of what is loaded is now ([`View::change_to`]).
    Render(Job, Option<Wave>),
}

/// How long one picture takes to give way to the next, from the wave's start at the feet to its end.
pub const CHANGE: Duration = Duration::from_millis(3000);
/// The first picture after a press comes faster: it is what the person waits for.
pub const FIRST_CHANGE: Duration = Duration::from_millis(1100);
/// The most a change goes on by between two drawings of it: after a slow one it goes on from where it was seen, and never jumps.
const CHANGE_STEP: Duration = Duration::from_millis(50);

/// One picture giving way to another: how far it is (0 to 1), once the pictures are loaded, and when that was.
#[derive(Clone, Copy, Debug)]
struct Change {
    at: f32,
    since: Option<Instant>,
    takes: Duration,
    pace: Pace,
    light: [f32; 3],
}

impl Change {
    fn of(both: &Capture, takes: Duration, light: [f32; 3]) -> Option<Self> {
        both.change.as_ref().map(|c| Self { at: 0.0, since: None, takes, pace: c.pace, light })
    }

    /// Time goes on for it: asked each time it is about to be drawn.
    fn goes_on(&mut self, now: Instant) {
        if let Some(since) = self.since.as_mut() {
            let gone = now.saturating_duration_since(*since).min(CHANGE_STEP);
            *since = now;
            self.at = (self.at + gone.as_secs_f32() / self.takes.as_secs_f32()).min(1.0);
        }
    }

    fn wave(&self) -> Wave {
        Wave::at(self.at, &self.pace, self.light)
    }
}

/// Structured failure reason for the 3D worlds render path (N21): carries closed-set stage/kind words for the log
/// (implementing [`orbiters_core::app_log::Plain`] so it is never redacted to `3D worlds: …`) alongside the user-facing
/// message shown in the headset panel.
#[derive(Clone, Debug)]
struct StopReason {
    stage: &'static str,
    kind: &'static str,
    /// Already sanitized via `Plain` (error kinds/HRESULTs/codes only, never free text).
    code: Option<String>,
    user: String,
    out_of_memory: bool,
}

impl StopReason {
    fn out_of_memory(stage: &'static str) -> Self {
        Self {
            stage,
            kind: "out of memory", // i18n: not shown (the log)
            code: None,
            user: tr("The 3D view stopped. Show it again.").to_string(),
            out_of_memory: true,
        }
    }

    fn disconnected(stage: &'static str) -> Self {
        Self {
            stage,
            kind: "disconnected", // i18n: not shown (the log)
            code: None,
            user: tr("The 3D view stopped. Show it again.").to_string(),
            out_of_memory: false,
        }
    }

    /// The driver took the graphics card away.
    fn card_reset() -> Self {
        Self {
            stage: "gpu",
            kind: "the graphics card was reset", // i18n: not shown (the log)
            code: None,
            user: tr("The 3D view stopped. Show it again.").to_string(),
            out_of_memory: false,
        }
    }

    fn from_error(stage: &'static str, err: &anyhow::Error) -> Self {
        use orbiters_core::app_log::Plain as _;
        let shown = format!("{err:#}");
        let plain = err.plain();
        #[cfg(windows)]
        let hr_oom = err
            .chain()
            .filter_map(|c| c.downcast_ref::<windows::core::Error>())
            .any(|w| w.code().0 == 0x8007_000E_u32 as i32);
        #[cfg(not(windows))]
        let hr_oom = false;
        let out_of_memory = hr_oom || orbiters_core::diagnostics::reconstruction_reason(&shown) == "gpu out of memory"; // i18n: not shown (the log)
        if out_of_memory {
            let code = (plain != "an error of words alone" && plain != "out of memory").then_some(plain); // i18n: not shown (the log)
            return Self {
                stage,
                kind: "out of memory", // i18n: not shown (the log)
                code,
                user: shown,
                out_of_memory: true,
            };
        }
        if let Some(fault) = orbiters_core::app_log::fault_of(err) {
            return Self {
                stage,
                kind: fault.what,
                code: fault.code.map(|c| c.to_string()),
                user: shown,
                out_of_memory: false,
            };
        }
        let (kind, code) = if plain == "an error of words alone" { // i18n: not shown (the log)
            ("failed", None) // i18n: not shown (the log)
        } else {
            ("error", Some(plain)) // i18n: not shown (the log)
        };
        Self { stage, kind, code, user: shown, out_of_memory: false }
    }
}

impl std::fmt::Display for StopReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.stage, self.kind)?;
        if let Some(code) = &self.code {
            write!(f, " ({code})")?;
        }
        Ok(())
    }
}

impl orbiters_core::app_log::Plain for StopReason {
    fn plain(&self) -> String {
        self.to_string()
    }
}

enum Answer {
    /// The faces are drawn this wide from now on.
    #[cfg(windows)]
    Width(u32),
    Loaded,
    Rendered {
        id: u64,
        cube_index: usize,
        work: Work,
        /// Its faces' pictures, in their order.
        #[cfg(windows)]
        faces: Vec<super::interop::Face>,
        eyes: [V3; 2],
        count: usize,
        ms: f64,
        ready: Instant,
        redraw: bool,
        /// Its passes' GPU time, on a timed device only (Settings' "3D picture timings", batch 1229 M).
        gpu: Option<orbiters_reconstruct::gpu::PassTimes>,
    },
    /// Not drawn (asked for textures of another size).
    Skipped {
        id: u64,
        cube_index: usize,
    },
    Failed(StopReason),
}

/// The render thread: a device on the headset's GPU, the capture's splats, the shared face textures.
struct Thread {
    tx: mpsc::Sender<Ask>,
    rx: mpsc::Receiver<Answer>,
    /// Flipped by [`crate::gpu::report_errors_into`] on `wgpu::Error::OutOfMemory` so both threads drop VRAM immediately.
    oom: Arc<AtomicBool>,
}

impl Thread {
    /// The device is timed whenever the GPU has timestamps: the budget holds a batch's GPU time with them (batch 1229 budget). `timed`:
    /// Settings' "3D picture timings" also read every pass.
    fn start(luid: u64, timed: bool) -> Self {
        let (tx, asks) = mpsc::channel::<Ask>();
        let (answers, rx) = mpsc::channel::<Answer>();
        let oom = Arc::new(AtomicBool::new(false));
        let oom_thread = oom.clone();
        std::thread::Builder::new().name("3d-worlds-render".into()).spawn(move || {
            if let Err(reason) = Self::run(luid, timed, asks, &answers, oom_thread) {
                let _ = answers.send(Answer::Failed(reason));
            }
        }).or_log("a thread could not be started");
        Self { tx, rx, oom }
    }

    fn run(luid: u64, timed: bool, asks: mpsc::Receiver<Ask>, answers: &mpsc::Sender<Answer>, oom: Arc<AtomicBool>) -> Result<(), StopReason> {
        // Timed whenever the adapter can (the budget reads each batch's GPU time); without timestamps the budget keeps the chosen density.
        let _ = timed;
        let (_adapter, device, queue) = super::render::device_again(Some(luid), true).map_err(|e| StopReason::from_error("device", &e))?;
        crate::gpu::report_errors_into("3D worlds", &device, oom.clone()); // i18n: not shown (the log)
        let ended = Self::draws(&device, queue, asks, answers, oom);
        if ended.is_err() && crate::gpu::taken_away(&device) {
            crate::gpu::saw_one_taken_away();
            return Err(StopReason::card_reset());
        }
        ended
    }

    fn draws(device: &eframe::wgpu::Device, queue: eframe::wgpu::Queue, asks: mpsc::Receiver<Ask>, answers: &mpsc::Sender<Answer>, oom: Arc<AtomicBool>) -> Result<(), StopReason> {
        let mut renderer = FaceRenderer::new(device.clone(), queue.clone());
        let timed = renderer.time_batches();
        if oom.load(Ordering::SeqCst) {
            return Err(StopReason::out_of_memory("renderer"));
        }
        #[cfg(windows)]
        let mut side: Option<(super::interop::RenderSide, u32)> = None;
        loop {
            let ask = match asks.recv_timeout(Duration::from_secs(1)) {
                Ok(ask) => ask,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                // (One the driver took while nothing is drawn: kept, no other device of the card could be made, not for the avatar either.)
                Err(mpsc::RecvTimeoutError::Timeout) if crate::gpu::taken_away(device) => return Err(StopReason::card_reset()),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
            };
            if oom.load(Ordering::SeqCst) {
                return Err(StopReason::out_of_memory("gpu"));
            }
            match ask {
                Ask::Load(capture, transparent) => {
                    renderer.load(&capture).map_err(|e| StopReason::from_error("load", &e))?;
                    if transparent {
                        renderer.make_transparent().map_err(|e| StopReason::from_error("load", &e))?;
                    }
                    if oom.load(Ordering::SeqCst) {
                        return Err(StopReason::out_of_memory("load"));
                    }
                    let _ = answers.send(Answer::Loaded);
                }
                Ask::Density { room, face_width, sharpen } => {
                    renderer.wide_room(room, face_width);
                    renderer.sharpen = sharpen;
                }
                Ask::Width(width) => {
                    #[cfg(windows)]
                    {
                        let made = super::interop::RenderSide::new(device).map_err(|e| StopReason::from_error("textures", &e))?;
                        side = Some((made, width));
                        let _ = answers.send(Answer::Width(width));
                    }
                    #[cfg(not(windows))]
                    let _ = width;
                }
                Ask::Render(job, wave) => {
                    renderer.change(wave.as_ref());
                    #[cfg(windows)]
                    {
                        let Some((side, width)) = side.as_ref().filter(|(_, width)| *width == job.cube.width()) else {
                            // Asked before the width of a new quality: the next batch draws it.
                            let _ = answers.send(Answer::Skipped { id: job.id, cube_index: job.cube_index });
                            continue;
                        };
                        let mut faces = Vec::new();
                        let (drawn, ms) = super::render::timed(|| -> anyhow::Result<bool> {
                            let mut textures = Vec::new();
                            for &(f, _) in job.work.faces() {
                                let (texture, face) = side.fresh(device, *width)?;
                                textures.push((f, texture));
                                faces.push(face);
                            }
                            let publish: Vec<_> = textures.iter().map(|(f, t)| (*f, t)).collect();
                            draw_into(&mut renderer, &job, &publish)
                        });
                        let redraw = drawn.map_err(|e| StopReason::from_error("render", &e))?;
                        if oom.load(Ordering::SeqCst) {
                            return Err(StopReason::out_of_memory("render"));
                        }
                        // After the batch's own wait, outside its wall time: one small read-back of its timestamps.
                        let gpu = if timed { renderer.take_times() } else { None };
                        let _ = answers.send(Answer::Rendered {
                            id: job.id,
                            cube_index: job.cube_index,
                            work: job.work,
                            faces,
                            eyes: job.eyes,
                            count: job.count,
                            ms,
                            ready: Instant::now(),
                            redraw,
                            gpu,
                        });
                    }
                    #[cfg(not(windows))]
                    let _ = answers.send(Answer::Skipped { id: job.id, cube_index: job.cube_index });
                }
            }
        }
        Ok(())
    }
}

/// What the cube is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// Nothing shows.
    Off,
    /// A capture is on its way to the GPU.
    Loading,
    /// Shown since `since`, appearing first.
    Shown { since: Instant },
    /// Fading out since `since`; off after.
    Leaving { since: Instant },
}

/// Where each face of a cube was last drawn from (between the eyes), and how many splats it drew.
#[derive(Clone, Copy, Debug, Default)]
struct Drawn {
    from: Option<V3>,
    count: usize,
}

/// The capture around the person, in SteamVR.
pub struct View {
    key: String,
    handles: Option<[[vr::OverlayHandle; 6]; 2]>,
    /// A capture asked to show while SteamVR had no overlay slot for its faces: room is made ([`View::room_made`]) and it is shown then.
    room: Option<Arc<Capture>>,
    /// The next showing comes after room was made: no slot then is said.
    room_tried: bool,
    thread: Option<Thread>,
    #[cfg(windows)]
    d3d11: Option<super::interop::OverlaySide>,
    capture: Option<Arc<Capture>>,
    placement: Option<Placement>,
    /// The capture as asked to show, and whether small: then `capture` is it in order around its subject, on its way
    /// here while it is sorted, and what holds it.
    full: Option<Arc<Capture>>,
    small_on: bool,
    /// The Worlds detail page owns a small capture until a hand takes it.
    /// The gallery and shared views can still start directly in the room.
    pub(super) on_world_page: bool,
    small: Option<stereo::Small>,
    small_coming: Option<mpsc::Receiver<Arc<Capture>>>,
    /// A final picture taking a first one's place (batch 1231, [`View::replace`]): sorted around its subject on its way here when it shows
    /// small; and once asked to load, that what was drawn of the first one is drawn again from it once it is loaded.
    replacing: Option<mpsc::Receiver<Arc<Capture>>>,
    replaced: bool,
    /// Where a panel has a place for it, and how large that is: the panel's turn to say, each frame.
    small_place: Option<(vr::Matrix34, f32)>,
    /// The hole of that place, as the backdrop behind what shows small in it needs it: the panel's turn to say, each frame.
    small_opening: Option<Opening>,
    /// The opening the last wide views were drawn with, and whether a face's pictures may still hold a backdrop.
    wide_opening: Option<Opening>,
    opening_drawn: bool,
    /// When the hands last moved it; where it stood for the wide views last drawn.
    small_read: Option<Instant>,
    wide_placement: Option<Placement>,
    quality: Quality,
    /// The width the faces are drawn at (0: none yet).
    width: u32,
    phase: Phase,
    loaded: bool,
    cubes: [Option<Cube>; 2],
    active: usize,
    /// The cube that takes over once its six faces are drawn.
    switching: Option<usize>,
    /// The cube a [`Work::Switch`] is drawing: once it shows, its faces are due to be drawn whole where out of view.
    soft_switch: Option<usize>,
    /// Cube switches in a row that SteamVR refused a face of (a picture or a show): the cube showing stays ([`commit_switch`]).
    #[cfg_attr(not(windows), allow(dead_code))]
    switch_refusals: u32,
    drawn: [Drawn; 6],
    /// The last wide batch: its eyes, the way the head looked, its splat count (None: a batch is due).
    last_wide: Option<([V3; 2], V3, usize)>,
    in_flight: Option<u64>,
    next_id: u64,
    asked_at: Option<Instant>,
    pacer: Pacer,
    trace: super::diagnostics::Trace,
    timing_read: Option<Instant>,
    refresh_hz: f32,
    photons: f32,
    /// Current-pose velocities, not derivatives of predicted positions (tracking jitter must not trigger work).
    motion: Option<(Instant, V3, V3)>,
    steady_since: Option<Instant>,
    moving: bool,
    still: bool,
    settling: bool,
    alpha: f32,
    /// A capture has shown on this device, and since when nothing has.
    gpu_ready: bool,
    idle_since: Option<Instant>,
    /// The device went after [`IDLE_KEEPS_GPU`] with nothing shown ([`View::take_rested`]).
    rested: bool,
    /// VRChat's world moved it smoothly since every face was last drawn whole (`View::world_moved`).
    moved_smoothly: bool,
    /// How far VRChat's world turned what shows since it began showing; as it had turned when the pictures showing now were planned;
    /// what the faces' quads are turned by now about the head (`None`: as their cube placed them); the turn of the batch in flight.
    world_turn: R3,
    drawn_turn: R3,
    quads_turned: Option<R3>,
    planned_turn: Option<(u64, R3)>,
    /// Where the head was at the last update: what the quads turn about.
    pivot: V3,
    /// It lies across a menu, and how far it has gone for that.
    /// Faces handed to the compositor: `vr-test.log`.
    published: u64,
    pub see_through: bool,
    unseen_turn: usize,
    last_unseen: Option<Instant>,
    eyes_read: Option<Instant>,
    eye_to_head: [vr::Matrix34; 2],
    tangents: [[f32; 4]; 2],
    /// Back-offs so far (the panel's numbers).
    pub backoffs: u32,
    /// What went wrong last, for the panel.
    pub error: Option<String>,
    /// Batches drawn and render wall time per batch (smoothed), for the panel's numbers.
    pub batches: u64,
    pub batch_ms: f32,
    /// Settings' "3D picture timings" (batch 1229 M): the next render thread's device is timed.
    pub timed: bool,
    /// Whether the running render thread's is.
    thread_timed: bool,
    /// The timed batches not yet read by [`super::live_timings`] (at most [`GPU_BATCHES_KEPT`]).
    gpu_batches: Vec<GpuBatch>,
    /// The wide views' density and the batch rate under a GPU budget (batch 1229 budget).
    budget: Budget,
    /// The density settings the render thread was last sent (room, face width, edge lift).
    density_sent: Option<((u32, u32), u32, f32)>,
    /// This process's GPU scheduling class is below normal while a picture shows (batch 1229 budget).
    gpu_class_low: bool,
    /// How far its faces are, and their sort order: [`HALF_M`] for a picture somebody looks at, further for the show while VRChat starts,
    /// which everything else stands in front of ([`View::far`]).
    half: f32,
    order: u32,
    /// What is loaded is two pictures, the first giving way to the second.
    change: Option<Change>,
    /// Its end was drawn.
    change_seen: bool,
    /// Nothing is drawn before then: the last batch was dear ([`Budget::rest`]).
    rests_until: Option<Instant>,
}

/// A batch's kind, its wall time and its passes' GPU time.
pub struct GpuBatch {
    pub kind: Kind,
    pub wall_ms: f64,
    pub times: orbiters_reconstruct::gpu::PassTimes,
}

/// Timed batches kept between two readings (ten seconds at the highest rate is 450).
const GPU_BATCHES_KEPT: usize = 1024;

/// What a picture does now, for the numbers SteamVR gives of the game beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureState {
    Hidden,
    Still,
    Moving,
}

impl View {
    pub fn new(key: &str) -> Self {
        Self {
            key: format!("{key}.world"),
            handles: None,
            room: None,
            room_tried: false,
            thread: None,
            #[cfg(windows)]
            d3d11: None,
            capture: None,
            placement: None,
            full: None,
            small_on: SMALL_FIRST,
            on_world_page: false,
            small: None,
            small_coming: None,
            replacing: None,
            replaced: false,
            small_place: None,
            small_opening: None,
            wide_opening: None,
            opening_drawn: false,
            small_read: None,
            wide_placement: None,
            quality: Quality::default(),
            width: 0,
            phase: Phase::Off,
            loaded: false,
            cubes: [None; 2],
            active: 0,
            switching: None,
            soft_switch: None,
            switch_refusals: 0,
            drawn: [Drawn::default(); 6],
            last_wide: None,
            in_flight: None,
            next_id: 1,
            asked_at: None,
            pacer: Pacer::default(),
            trace: super::diagnostics::Trace::default(),
            timing_read: None,
            refresh_hz: 90.0,
            photons: 0.011,
            motion: None,
            steady_since: None,
            moving: false,
            still: true,
            settling: false,
            alpha: 0.0,
            gpu_ready: false,
            idle_since: None,
            rested: false,
            moved_smoothly: false,
            world_turn: R3_IDENTITY,
            drawn_turn: R3_IDENTITY,
            quads_turned: None,
            planned_turn: None,
            pivot: [0.0, 1.6, 0.0],
            published: 0,
            see_through: false,
            unseen_turn: 0,
            last_unseen: None,
            eyes_read: None,
            eye_to_head: [vr::Matrix34::IDENTITY; 2],
            tangents: [[-1.2, 1.2, -1.2, 1.2]; 2],
            backoffs: 0,
            error: None,
            batches: 0,
            batch_ms: 0.0,
            timed: false,
            thread_timed: false,
            gpu_batches: Vec::new(),
            budget: Budget::shipped(),
            density_sent: None,
            gpu_class_low: false,
            half: HALF_M,
            order: 2,
            change: None,
            change_seen: false,
            rests_until: None,
        }
    }

    /// One far around the person, behind everything of ours: SteamVR draws overlays by their distance, whatever their sort order says.
    pub fn far(key: &str, half: f32) -> Self {
        Self { half, order: 1, small_on: false, quality: Quality::Performance, budget: Budget::beside_a_start(), ..Self::new(key) }
    }

    /// Shows two pictures in one ([`super::light::both`]): the first as it is, until [`View::change_starts`].
    pub fn show_changing(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client, both: Arc<Capture>, light: [f32; 3]) {
        self.small_on = false;
        self.change_seen = false;
        self.change = Change::of(&both, FIRST_CHANGE, light);
        self.show(overlay, steamvr, both);
    }

    /// Whether [`View::change_to`] can put another in the place of what shows.
    pub fn takes_next(&self) -> bool {
        matches!(self.phase, Phase::Shown { .. }) && self.thread.is_some() && self.loaded
    }

    /// The next two take the place of what shows, once they are loaded: what shows now is the first of them, so nothing is seen of it.
    pub fn change_to(&mut self, both: Arc<Capture>, light: [f32; 3]) -> bool {
        if !self.takes_next() {
            return false;
        }
        self.change_seen = false;
        self.change = Change::of(&both, CHANGE, light);
        self.load_in_place(both, false);
        true
    }

    /// The change runs from now, if what it needs is there and shows. Whether it does.
    pub fn change_starts(&mut self) -> bool {
        let ready = self.loaded && matches!(self.phase, Phase::Shown { .. });
        if let Some(change) = self.change.as_mut().filter(|c| ready && c.since.is_none()) {
            change.since = Some(Instant::now());
        }
        ready
    }

    /// How far off its wave is now (metres from where it began), while one picture gives way to another.
    pub fn change_reach(&self) -> Option<f32> {
        self.change.filter(|c| c.since.is_some()).map(|c| c.wave().bright_at())
    }

    /// The change is over, and what is seen is the second picture alone.
    pub fn changed(&self) -> bool {
        self.change.is_some_and(|c| c.at >= 1.0) && self.change_seen
    }

    /// What was asked to show shows, faded in.
    pub fn shows_whole(&self) -> bool {
        self.loaded && matches!(self.phase, Phase::Shown { since } if since.elapsed() >= FADE_IN)
    }

    /// Nothing shows and nothing fades: it may be let go of whole.
    pub fn off(&self) -> bool {
        matches!(self.phase, Phase::Off) && self.room.is_none()
    }

    /// Hidden, shown with the head still, or shown with the head moving.
    pub fn picture_state(&self) -> PictureState {
        match self.phase {
            Phase::Shown { .. } if self.still => PictureState::Still,
            Phase::Shown { .. } => PictureState::Moving,
            _ => PictureState::Hidden,
        }
    }

    /// Whether the render thread that draws now times its batches.
    pub fn gpu_timed(&self) -> bool {
        self.thread.is_some() && self.thread_timed
    }

    /// The timed batches since the last call.
    pub fn take_gpu_batches(&mut self) -> Vec<GpuBatch> {
        std::mem::take(&mut self.gpu_batches)
    }

    /// Whether a capture shows (or appears, or is on its way).
    pub fn active(&self) -> bool {
        !matches!(self.phase, Phase::Off | Phase::Leaving { .. }) || self.room.is_some()
    }

    /// A capture waits for SteamVR to have overlay slots for its faces.
    pub fn wants_room(&self) -> bool {
        self.room.is_some()
    }

    /// Room was made for what waits: it shows now, or says why it cannot.
    pub fn room_made(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client) {
        if let Some(capture) = self.room.take() {
            self.room_tried = true;
            self.show(overlay, steamvr, capture);
            self.room_tried = false;
        }
    }

    /// Whether the capture is still on its way to the GPU.
    pub fn preparing(&self) -> bool {
        matches!(self.phase, Phase::Loading)
    }

    /// It is getting ready with no capture having shown on this device yet: its shaders are being made.
    pub fn first_time(&self) -> bool {
        !self.gpu_ready
    }

    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// Starts the render thread early (its device and shaders take a moment), while the capture downloads.
    pub fn warm_up(&mut self, steamvr: &vr::Client) {
        if self.thread.is_some() {
            return;
        }
        self.trace.start();
        #[cfg(windows)]
        let found = steamvr.dxgi_adapter_index().and_then(super::interop::luid_of_index);
        // SteamVR runs on Windows only here: the overlay's textures are shared through Direct3D.
        #[cfg(not(windows))]
        let found: Option<u64> = {
            let _ = steamvr;
            None
        };
        let Some(luid) = found else {
            self.error = Some(if cfg!(target_os = "macos") { tr("3D captures do not show in the headset on a Mac yet.") } else { tr("SteamVR did not say which graphics card the headset uses.") }.into());
            return;
        };
        #[cfg(windows)]
        match super::interop::OverlaySide::new(luid) {
            Ok(side) => self.d3d11 = Some(side),
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                return;
            }
        }
        self.thread = Some(Thread::start(luid, self.timed));
        self.thread_timed = self.timed;
        self.density_sent = None;
        self.width = 0;
    }

    /// Shows `capture`, its start view over where the head stands now (play space).
    pub fn show(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client, capture: Arc<Capture>) {
        self.idle_since = None;
        self.moved_smoothly = false;
        (self.world_turn, self.drawn_turn, self.quads_turned, self.planned_turn) = (R3_IDENTITY, R3_IDENTITY, None, None);
        // A thread that ended since the last turn is let go of first: this capture is for the one that takes over.
        self.answers(overlay);
        self.error = None;
        self.pacer = Pacer::default();
        self.budget.reset();
        self.motion = None;
        self.steady_since = None;
        self.moving = false;
        self.still = true;
        self.settling = false;
        self.timing_read = None;
        self.trace.begin();
        self.warm_up(steamvr);
        if self.thread.is_none() {
            return;
        }
        self.room = None;
        if self.handles.is_none() {
            match self.create(overlay) {
                Ok(h) => self.handles = Some(h),
                // SteamVR's slots are all taken: the parts not up give theirs back, then this is tried again (`overlay::run`'s loop).
                Err(slots::LIMIT_EXCEEDED) if !self.room_tried => {
                    self.room = Some(capture);
                    return;
                }
                Err(code) => {
                    self.error = Some(create_error(code));
                    return;
                }
            }
        }
        self.hide_all(overlay);
        self.full = Some(capture.clone());
        self.small = None;
        self.small_coming = None;
        if self.small_on {
            // Sorted anew around its subject, on the way to the GPU.
            let (tx, rx) = mpsc::channel();
            let full = capture;
            std::thread::Builder::new().name("3d-worlds-small".into()).spawn(move || {
                let _ = tx.send(Arc::new(full.around_subject()));
            }).or_log("a thread could not be started");
            self.small_coming = Some(rx);
            self.capture = None;
            self.loaded = false;
            self.cubes = [None; 2];
            self.switching = None;
            self.forget_drawn();
            self.phase = Phase::Loading;
            self.alpha = 0.0;
            return;
        }
        self.placement = Some(Placement::at(&capture.view, &head_pose(steamvr, 0.0)));
        self.begin(capture, false);
    }

    /// `capture` on its way to the GPU, to show as it is placed.
    fn begin(&mut self, capture: Arc<Capture>, transparent: bool) {
        let Some(thread) = &self.thread else { return };
        thread.tx.send(Ask::Load(capture.clone(), transparent)).or_log("what a worker was asked did not reach it");
        if self.width != self.quality.pixels() + 2 * MARGIN {
            thread.tx.send(Ask::Width(self.quality.pixels() + 2 * MARGIN)).or_log("what a worker was asked did not reach it");
        }
        self.capture = Some(capture);
        self.loaded = false;
        self.cubes = [None; 2];
        self.switching = None;
        self.forget_drawn();
        self.phase = Phase::Loading;
        self.alpha = 0.0;
        self.replacing = None;
        self.replaced = false;
    }

    /// Whether what shows is a first picture still sharpening (orbiters_core::reconstruction::read_first).
    pub fn shows_first(&self) -> bool {
        self.active() && self.full.as_ref().is_some_and(|c| c.first)
    }

    /// A first picture changes to its final one (`full`) where it shows (batch 1231): the same place, turn and brightness, no fade. What shows
    /// stays until the final one is loaded, then each face is drawn again from it, so nothing goes dark. Only while it shows and nothing else
    /// is on its way; returns whether it took it (else the final one shows the next time the capture is opened).
    pub fn replace(&mut self, full: Arc<Capture>) -> bool {
        if !matches!(self.phase, Phase::Shown { .. }) || self.thread.is_none() || self.small_coming.is_some() || self.replacing.is_some() {
            return false;
        }
        self.full = Some(full.clone());
        if self.small.is_some() {
            // Shown small: sorted around its subject first, beside what shows; where it stands stays.
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new().name("3d-worlds-small".into()).spawn(move || {
                let _ = tx.send(Arc::new(full.around_subject()));
            }).or_log("a thread could not be started");
            self.replacing = Some(rx);
            return true;
        }
        self.load_in_place(full, false);
        true
    }

    /// `capture` to the GPU in place of what shows: drawing waits for it, and what was drawn is drawn again once it is there.
    fn load_in_place(&mut self, capture: Arc<Capture>, transparent: bool) {
        let Some(thread) = &self.thread else { return };
        thread.tx.send(Ask::Load(capture.clone(), transparent)).or_log("what a worker was asked did not reach it");
        self.capture = Some(capture);
        self.loaded = false;
        self.replaced = true;
    }

    /// The sorted copy of a final picture taking a first one's place, once it is sorted.
    fn replace_sorted(&mut self) {
        let Some(coming) = &self.replacing else { return };
        match coming.try_recv() {
            Ok(sorted) => {
                self.replacing = None;
                if matches!(self.phase, Phase::Shown { .. }) {
                    self.load_in_place(sorted, true);
                }
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.replacing = None,
        }
    }

    /// The bytes of the copy of a capture that shows small, in order around its subject: beside the one kept in memory.
    pub fn small_bytes(&self) -> u64 {
        match (&self.capture, &self.full) {
            (Some(shown), Some(full)) if !Arc::ptr_eq(shown, full) => super::cache::capture_bytes(shown),
            _ => 0,
        }
    }

    /// Whether captures show small before the person and not around them.
    pub fn small_on(&self) -> bool {
        self.small_on
    }

    /// Whether what shows now can be taken in a hand.
    pub fn small(&self) -> bool {
        self.small.is_some() && !self.waiting_for_frame()
    }

    /// The same world's comments, labels and instances have no opening.
    /// Keep the capture ready behind those pages without turning it into a room object.
    pub(super) fn waiting_for_frame(&self) -> bool {
        self.on_world_page && self.small_on && self.small_place.is_none() && !self.small.as_ref().is_some_and(|s| s.taken())
    }

    /// Captures show small, or around the person: what shows now too.
    pub fn set_small(&mut self, on: bool, overlay: &vr::Overlay, steamvr: &vr::Client) {
        if self.small_on == on {
            return;
        }
        self.small_on = on;
        if self.active() {
            if let Some(full) = self.full.clone() {
                self.show(overlay, steamvr, full);
            }
        }
    }

    /// The hands, for what shows small: their poses, grips and sticks' up and down; and the laser of a hand pointing at it, with that hand's stick.
    pub fn small_input(&mut self, hands: [Option<vr::Matrix34>; 2], grips: [bool; 2], sticks: [f32; 2], pads: [[f32; 2]; 2], pointed: Option<(vr::Matrix34, [f32; 2])>) {
        let now = Instant::now();
        let seconds = self.small_read.map_or(0.0, |t| now.duration_since(t).as_secs_f32()).min(0.1);
        self.small_read = Some(now);
        let (Some(small), Some(capture)) = (self.small.as_mut(), self.capture.as_ref()) else { return };
        let reach = small.reach();
        let dock = self.small_place.map(|(at, radius)| stereo::SmallDock::behind(&capture.view, &at, radius, reach));
        small.step(hands, grips, sticks, seconds, dock);
        small.move_middle(hands, pads, seconds, capture.farthest());
        if let Some((laser, stick)) = pointed {
            small.move_pointed(&laser, stick, seconds, capture.farthest());
        }
        self.placement = Some(small.placement(capture.view.eye()));
    }

    /// What this submits now, for `vr-test.log`: what a render cannot say of a headset.
    pub fn report(&self, overlay: &vr::Overlay) -> String {
        let (mut visible, mut total) = (0, 0);
        if let Some(handles) = &self.handles {
            for h in handles.iter().flatten() {
                total += 1;
                visible += overlay.is_visible(*h) as u32;
            }
        }
        let small = self.small.as_ref().map(|s| format!("docked {} taken {} held {:?} reach {:.2} radius {:.3} anchor {:?} middle moved {:?}", s.docked, s.taken(), s.held_by(), s.reach(), s.radius(), s.anchor, s.moved_by())); // i18n: not shown (a note in the log)
        let place = self.small_place.map(|(at, radius)| (stereo::position(&at), radius));
        format!(
            "view: phase {} alpha {:.2} faces visible {visible}/{total} faces submitted {} loaded {} in flight {} cube {:?} small [{}] hole's place {place:?} error {:?} density {:.2} rate {:.1}/s", // i18n: not shown (a log's line)
            match self.phase { Phase::Off => "off", Phase::Loading => "loading", Phase::Shown { .. } => "shown", Phase::Leaving { .. } => "leaving" },
            self.alpha,
            self.published,
            self.loaded,
            self.in_flight.is_some(),
            self.cubes[self.active].map(|c| c.center),
            small.unwrap_or_default(),
            self.error,
            if self.small.is_none() { self.budget.scale() } else { 1.0 },
            self.budget.rate(self.quality.rate(), self.refresh_hz),
        )
    }

    /// Where a panel has a place for what shows small, and how large it is, or that it has none.
    pub fn small_place(&mut self, place: Option<(vr::Matrix34, f32)>) {
        self.small_place = place;
    }

    /// The hole a panel has for what shows small, for the backdrop behind it there, or that it has none.
    pub fn small_opening(&mut self, opening: Option<Opening>) {
        self.small_opening = opening;
    }

    /// What shows small shows what a friend's view shows: its zoom and pan (`controller/shared_view.rs`).
    pub fn follow_shared(&mut self, reach: f32, moved: [f32; 2]) {
        let (Some(small), Some(capture)) = (self.small.as_mut(), self.capture.as_ref()) else { return };
        small.follow(reach, moved, capture.farthest());
        self.placement = Some(small.placement(capture.view.eye()));
    }

    /// What shows small, once it shows.
    pub fn small_now(&self) -> Option<&stereo::Small> {
        self.small.as_ref().filter(|_| matches!(self.phase, Phase::Shown { .. }))
    }

    /// VRChat's world moved through the play space by `motion` this turn (`overlay::world_motion`), or did not (`None`): what shows
    /// around the person moves with it, and what shows small too while it stands in the room (not in a hand, not in a panel's place),
    /// so that it stays where it is in VRChat's world. Enzo, batch 2026-11-30: "when he walks, turns with the stick, jumps, is moved
    /// by the world or teleports, the capture stays where it is in the world". A turn in a step (or a teleport) moves all of it at
    /// once: every face is drawn anew. A smooth move draws what is looked at as it goes, and all of it once it stops.
    pub fn world_moved(&mut self, motion: Option<&vr::Matrix34>) {
        let Some(motion) = motion.filter(|_| matches!(self.phase, Phase::Shown { .. })) else {
            if std::mem::take(&mut self.moved_smoothly) {
                self.renew();
            }
            return;
        };
        let carried = match (self.small.as_mut(), &self.capture) {
            (Some(small), Some(capture)) => small.carry(motion).then(|| small.placement(capture.view.eye())),
            (None, _) => self.placement.map(|p| stereo::carried(&p, motion)),
            _ => None,
        };
        let Some(placement) = carried else { return };
        self.placement = Some(placement);
        self.world_turn = stereo::mat_mul(&rotation3(motion), &self.world_turn);
        if stereo::turned_by(motion) > JUMPED_RAD || stereo::length(stereo::position(motion)) > JUMPED_M {
            self.renew();
        } else {
            self.moved_smoothly = true;
        }
    }

    /// What shows small goes back to its place in the panel.
    pub fn small_back(&mut self) {
        if let Some(small) = self.small.as_mut() {
            small.bring_back();
        }
    }

    /// The faces' quads turned by what VRChat's world turned since the pictures showing were planned, about the head: SteamVR then shows a turn
    /// with the stick at the headset's rate, exact as the pictures are projections from the eyes (a turn about the eye changes none of what they
    /// show), where a new picture comes only with the next batch, 20 to 45 a second at most. A walk is left to the batches (its parallax
    /// differs with each thing's distance). The whole cube turns as one, so that no seam opens between faces drawn at other moments.
    fn keep_turned(&mut self, overlay: &vr::Overlay) {
        let (Some(handles), Some(cube)) = (self.handles, self.cubes[self.active]) else { return };
        let q = stereo::mat_mul(&self.world_turn, &transposed3(&self.drawn_turn));
        if self.quads_turned.is_some_and(|was| stereo::turned_by(&about(&stereo::mat_mul(&q, &transposed3(&was)), [0.0; 3])) < QUAD_TURN_FROM_RAD) {
            return;
        }
        let turn = about(&q, self.pivot);
        for f in 0..6 {
            let _ = overlay.set_transform_absolute(handles[self.active][f], &stereo::compose(&turn, &cube.transform(f)));
        }
        self.quads_turned = Some(q);
    }

    fn forget_drawn(&mut self) {
        self.drawn = [Drawn::default(); 6];
        self.last_wide = None;
    }

    /// Its fade out is over: nothing shows, and the next capture starts afresh.
    fn gone(&mut self) {
        self.phase = Phase::Off;
        self.change = None;
        self.replacing = None;
        self.replaced = false;
        self.capture = None;
        self.full = None;
        self.small = None;
        self.small_coming = None;
        // The next one opens the default way (small before the person, `SMALL_FIRST`), whatever this one was; Around me asks for itself.
        self.small_on = SMALL_FIRST;
        // The device and its shaders stay for the next capture, which then needs no getting ready (Enzo). They go after a while with nothing shown: see `IDLE_KEEPS_GPU`.
        self.idle_since = Some(Instant::now());
        self.cubes = [None; 2];
        self.switching = None;
        self.in_flight = None;
        self.wide_opening = None;
        self.opening_drawn = false;
    }

    /// Fades the capture out, then lets go of it (and of the GPU's memory).
    /// Tests: as if a capture showed around the person (no SteamVR to show one with).
    #[cfg(test)]
    pub(crate) fn showing_for_test(&mut self) {
        self.phase = Phase::Shown { since: Instant::now() };
    }

    /// Gone at the next update, without fading: what shows may no longer be the person's to see (verify2-r15 blocker 1).
    pub fn hide_now(&mut self) {
        self.cancel_pending();
        if self.active() || matches!(self.phase, Phase::Leaving { .. }) {
            self.trace.flush(Instant::now(), &self.pacer, true);
            let long_ago = Instant::now().checked_sub(FADE_OUT * 2).unwrap_or_else(Instant::now);
            self.phase = Phase::Leaving { since: long_ago };
        }
    }

    // A sort or slot retry completing during fade-out would start the view again.
    fn cancel_pending(&mut self) {
        self.small_coming = None;
        self.room = None;
        self.on_world_page = false;
    }

    pub fn hide(&mut self) {
        self.cancel_pending();
        if self.active() {
            self.trace.flush(Instant::now(), &self.pacer, true);
            self.phase = Phase::Leaving { since: Instant::now() };
        }
    }

    /// The start view over where the head stands now, facing its way: a new cube draws it whole.
    pub fn recenter(&mut self, steamvr: &vr::Client) {
        if let Some(c) = &self.capture {
            if let Some(small) = self.small.as_mut() {
                let reach = small.reach();
                *small = stereo::Small::new(&c.view, &head_pose(steamvr, 0.0), reach);
                self.placement = Some(small.placement(c.view.eye()));
            } else {
                self.placement = Some(Placement::at(&c.view, &head_pose(steamvr, 0.0)));
            }
            self.renew();
        }
    }

    /// Every face again, on a new cube (after a new placement or size).
    fn renew(&mut self) {
        if self.switching.is_none() {
            let other = 1 - self.active;
            self.cubes[other] = None;
        }
        self.forget_drawn();
        // The active cube no longer holds: the next batch makes a new one.
        if let Some(c) = self.cubes[self.active].as_mut() {
            c.pixels = 0;
        }
    }

    /// The person's choice on the panel's bar: nothing else changes the quality (the FPS booster set Light until 0.3.17-nightly.33).
    pub fn set_quality(&mut self, quality: Quality) {
        if quality == self.quality {
            return;
        }
        self.quality = quality;
        if let Some(thread) = &self.thread {
            thread.tx.send(Ask::Width(quality.pixels() + 2 * MARGIN)).or_log("what a worker was asked did not reach it");
            self.renew();
        }
    }

    /// The twelve faces' overlays (two cubes of six), all or none ([`face_handles`]).
    fn create(&self, overlay: &vr::Overlay) -> Result<[[vr::OverlayHandle; 6]; 2], i32> {
        let out = face_handles(overlay, &self.key)?;
        for h in out.iter().flatten().copied() {
            let _ = overlay.set_flag(h, overlay_flag::SIDE_BY_SIDE_PARALLEL, true);
            // A capture all around is opaque and this changes nothing; small, what is around it shows the room.
            let _ = overlay.set_flag(h, overlay_flag::IS_PREMULTIPLIED, true);
            // Under N4N0's menu (10) and the pill, and over what lies under it: a panel's pane, its plate.
            let _ = overlay.set_sort_order(h, self.order);
        }
        Ok(out)
    }

    /// Its faces' overlays go back to SteamVR while nothing shows: they hold 12 of the 128 slots every overlay app shares.
    fn let_go_of_faces(&mut self, overlay: &vr::Overlay) {
        if let Some(handles) = self.handles.take() {
            for h in handles.iter().flatten() {
                let _ = overlay.destroy(*h);
            }
            self.textures_go(overlay, handles.as_flattened());
        }
    }

    /// What showed on `handles`, no overlay's any more, goes from graphics memory within a few of SteamVR's frames ([`View::update`]).
    fn textures_go(&mut self, overlay: &vr::Overlay, handles: &[vr::OverlayHandle]) {
        #[cfg(windows)]
        if let Some(side) = self.d3d11.as_mut() {
            side.forget(overlay, handles);
        }
        #[cfg(not(windows))]
        let _ = (overlay, handles);
    }

    fn hide_all(&self, overlay: &vr::Overlay) {
        if let Some(handles) = &self.handles {
            for h in handles.iter().flatten() {
                let _ = overlay.hide(*h);
            }
        }
    }

    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        self.trace.flush(Instant::now(), &self.pacer, true);
        if let Some(handles) = self.handles.take() {
            for h in handles.iter().flatten() {
                let _ = overlay.destroy(*h);
            }
            self.textures_go(overlay, handles.as_flattened());
        }
        self.thread = None;
    }

    /// One turn of the overlay's loop.
    pub fn update(&mut self, overlay: &vr::Overlay, steamvr: &vr::Client) {
        #[cfg(windows)]
        if let Some(side) = self.d3d11.as_mut() {
            side.let_go(overlay);
        }
        if self.active() {
            self.observe(steamvr, Instant::now());
        }
        // Below the game on the GPU while a picture shows (the probe of batch 1229 M: fewer of a GPU-bound game's frames late), as before when not.
        let low = matches!(self.phase, Phase::Shown { .. } | Phase::Loading);
        if low != self.gpu_class_low {
            self.gpu_class_low = low;
            super::render::set_gpu_class(if low { super::render::GpuClass::BelowNormal } else { super::render::GpuClass::Normal })
                .or_log("the GPU scheduling class was not changed");
        }
        self.answers(overlay);
        if matches!(self.phase, Phase::Shown { .. }) {
            let head = tracked_head(steamvr, 0.0);
            if head.pose_is_valid {
                self.pivot = stereo::position(&head.device_to_absolute);
            }
            self.keep_turned(overlay);
        }
        if self.waiting_for_frame() && matches!(self.phase, Phase::Shown { .. } | Phase::Loading) {
            self.set_alpha(overlay, 0.0);
            return;
        }
        self.replace_sorted();
        if let Some(sorted) = self.sorted() {
            let mut small = stereo::Small::new(&sorted.view, &head_pose(steamvr, 0.0), sorted.small_reach());
            if let Some((at, radius)) = self.small_place {
                // In a panel's hole it shows what stands in it, nearer than it does in the room.
                let frame = sorted.hole_frame();
                small = small.at_dock(&stereo::SmallDock::behind(&sorted.view, &at, radius, frame.1)).framed(frame);
            }
            self.placement = Some(small.placement(sorted.view.eye()));
            self.small = Some(small);
            self.begin(sorted, true);
        }
        let now = Instant::now();
        if matches!(self.phase, Phase::Off) {
            self.rest_if_idle(now);
            return;
        }
        match self.phase {
            Phase::Off => return,
            Phase::Leaving { since } => {
                let t = since.elapsed().as_secs_f32() / FADE_OUT.as_secs_f32();
                if t >= 1.0 {
                    self.let_go_of_faces(overlay);
                    self.gone();
                    return;
                }
                let from = self.alpha;
                self.set_alpha(overlay, from.min((1.0 - t) * self.alpha_scale()));
                return;
            }
            Phase::Loading => {}
            Phase::Shown { since } => {
                let t = (since.elapsed().as_secs_f32() / FADE_IN.as_secs_f32()).min(1.0);
                let eased = 1.0 - (1.0 - t).powi(3);
                self.set_alpha(overlay, eased * self.alpha_scale());
            }
        }
        if !self.loaded || self.width == 0 {
            return;
        }
        self.pacer.configure(now, self.budget.rate(self.quality.rate(), self.refresh_hz));
        if self.in_flight.is_some() || !self.pacer.due(now) || self.rests_until.is_some_and(|t| now < t) {
            return;
        }
        if self.eyes_read.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.eyes_read = Some(now);
            for (i, eye) in [Eye::Left, Eye::Right].into_iter().enumerate() {
                self.eye_to_head[i] = steamvr.eye_to_head(eye);
                self.tangents[i] = steamvr.projection_raw(eye);
            }
            self.refresh_hz = steamvr.float_property(0, vr::prop::DISPLAY_FREQUENCY).filter(|hz| hz.is_finite() && *hz > 1.0).unwrap_or(90.0);
            self.photons = steamvr.float_property(0, vr::prop::SECONDS_FROM_VSYNC_TO_PHOTONS).unwrap_or(0.011);
            self.trace.headset = serde_json::json!({
                "model": steamvr.string_property(0, vr::prop::MODEL_NUMBER),
                "driver": steamvr.string_property(0, vr::prop::TRACKING_SYSTEM_NAME),
                "refresh_hz": self.refresh_hz, "vsync_to_photons_s": self.photons,
                "tangents": self.tangents, "quality": self.quality.label()
            });
        }
        let current = tracked_head(steamvr, 0.0);
        if !current.pose_is_valid {
            // Keep the last good world. A transient tracking loss must not construct a cube at a fictitious origin.
            return;
        }
        self.read_motion(now, &current);
        let current_eyes = self.eye_to_head.map(|eye| stereo::position(&stereo::compose(&current.device_to_absolute, &eye)));
        let kind = if self.cubes[self.active].is_none_or(|c| c.width() != self.width || current_eyes.iter().any(|e| !c.holds(*e, REACH_M))) {
            Kind::Cube
        } else {
            Kind::Wide
        };
        let steady = self.moving && self.steady_since.is_some_and(|t| now.saturating_duration_since(t) >= Duration::from_millis(100));
        let mut horizon = self.pacer.horizon(kind, self.refresh_hz, steamvr.time_since_vsync().unwrap_or(0.0), self.photons, steady);
        let mut predicted = tracked_head(steamvr, horizon);
        if !predicted.pose_is_valid {
            return;
        }
        // Prediction can cross the cube's boundary before the unpredicted head does. Select the full-cube
        // horizon before planning mutates transforms/slots; that job takes much longer than a wide refresh.
        let predicted_eyes = self.eye_to_head.map(|eye| stereo::position(&stereo::compose(&predicted.device_to_absolute, &eye)));
        if kind == Kind::Wide && self.cubes[self.active].is_some_and(|c| predicted_eyes.iter().any(|e| !c.holds(*e, REACH_M))) {
            horizon = self.pacer.horizon(Kind::Cube, self.refresh_hz, steamvr.time_since_vsync().unwrap_or(0.0), self.photons, steady);
            predicted = tracked_head(steamvr, horizon);
            if !predicted.pose_is_valid {
                return;
            }
        }
        let head = predicted.device_to_absolute;
        let views = [stereo::compose(&head, &self.eye_to_head[0]), stereo::compose(&head, &self.eye_to_head[1])];
        if let Some(change) = self.change.as_mut() {
            change.goes_on(now);
        }
        if let Some(mut job) = self.plan(overlay, &head, &views, now) {
            let horizon = if job.work.kind() == Kind::Face {
                let h = self.pacer.horizon(Kind::Face, self.refresh_hz, steamvr.time_since_vsync().unwrap_or(0.0), self.photons, false);
                let pose = tracked_head(steamvr, h);
                if pose.pose_is_valid {
                    job.eyes = self.eye_to_head.map(|eye| stereo::position(&stereo::compose(&pose.device_to_absolute, &eye)));
                }
                h
            } else {
                horizon
            };
            self.in_flight = Some(job.id);
            let wave = self.change.map(|c| c.wave());
            if self.change.is_some_and(|c| c.at >= 1.0) && job.work.kind() != Kind::Face && !std::mem::replace(&mut self.change_seen, true) {
                // Drawn while it ran, from the side or behind: each face is due once more.
                self.drawn.iter_mut().for_each(|d| d.count = 0);
            }
            if job.work.kind() != Kind::Face {
                self.planned_turn = Some((job.id, self.world_turn));
            }
            self.pacer.admitted(now, job.id);
            self.trace.admitted(now, horizon);
            self.asked_at = Some(now);
            if let Some(thread) = &self.thread {
                thread.tx.send(Ask::Render(job, wave)).or_log("what a worker was asked did not reach it");
            }
        }
    }

    /// Service slices publish ready textures on the existing overlay thread, without waiting for input/UI painting.
    pub fn publish(&mut self, overlay: &vr::Overlay) {
        self.answers(overlay);
    }

    pub fn input_turn(&mut self, now: Instant) {
        if self.active() {
            self.trace.turn(now);
        }
    }

    pub fn wake_after(&self, now: Instant) -> Option<Duration> {
        if !self.active() || !self.loaded {
            return None;
        }
        if self.in_flight.is_some() {
            Some(Duration::from_millis(1))
        } else {
            let rests = self.rests_until.map_or(Duration::ZERO, |t| t.saturating_duration_since(now));
            self.pacer.wake_after(now).map(|wake| wake.max(rests))
        }
    }

    fn observe(&mut self, steamvr: &vr::Client, now: Instant) {
        if self.timing_read.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(5)) {
            return;
        }
        self.timing_read = Some(now);
        let mut timings = [vr::compositor::FrameTiming::default(); 16];
        let (n, protect) = match steamvr.compositor() {
            Ok(c) => (c.frame_timings(&mut timings), c.scene_focus_process() != 0 && !c.is_scene_loading()),
            Err(_) => (0, false),
        };
        self.pacer.observe(now, &timings[..n], protect);
        if protect {
            self.budget.headroom.observe(&timings[..n]);
        } else {
            self.budget.headroom.forget();
        }
        self.backoffs = self.pacer.attributed.min(u32::MAX as u64) as u32;
        self.trace.flush(now, &self.pacer, false);
    }

    fn read_motion(&mut self, now: Instant, pose: &Pose) {
        let speed = stereo::length(pose.velocity);
        let angular = stereo::length(pose.angular_velocity);
        let stable = self.motion.is_some_and(|(at, linear, turn)| {
            let dt = now.saturating_duration_since(at).as_secs_f32().max(0.001);
            stereo::length(stereo::sub(linear, pose.velocity)) / dt < 1.0 && stereo::length(stereo::sub(turn, pose.angular_velocity)) / dt < 3.0
        });
        let still = speed < 0.001 && angular < 0.5f32.to_radians();
        self.settling |= !self.still && still;
        self.still = still;
        self.moving = speed > 0.02 || angular > 10f32.to_radians();
        if stable && self.moving {
            self.steady_since.get_or_insert(now);
        } else {
            self.steady_since = None;
        }
        self.motion = Some((now, pose.velocity, pose.angular_velocity));
        self.budget.motion(now, angular.to_degrees());
    }

    fn alpha_scale(&self) -> f32 {
        if self.see_through {
            SEE_THROUGH_ALPHA
        } else {
            1.0
        }
    }

    fn set_alpha(&mut self, overlay: &vr::Overlay, alpha: f32) {
        if (alpha - self.alpha).abs() < 1e-3 {
            return;
        }
        self.alpha = alpha;
        if let Some(handles) = &self.handles {
            for h in handles.iter().flatten() {
                let _ = overlay.set_alpha(*h, alpha);
            }
        }
    }

    /// The wide views' pixels per unit of tangent for the next batch: the chosen quality's ([`Budget::shipped`]; a controller that lowers it
    /// around the person, `step`: one step of the controller, a wide batch's, a cube switch drawn at the density reached). The render thread is told
    /// the largest size and the edge lift when they change.
    fn density(&mut self, views: &[vr::Matrix34; 2], step: bool, now: Instant) -> f32 {
        let preset = self.quality.wide_per_tan();
        self.budget.preset(preset);
        let around = self.small.is_none();
        let scale = match (around, step) {
            (true, true) => {
                // While it appears (grows outward and fades in), the budget settles in larger steps under cover of that.
                let appearing = match self.phase {
                    Phase::Shown { since } => since.elapsed() < REVEAL,
                    _ => true,
                };
                self.budget.next_scale(now, 1000.0 / self.refresh_hz.max(1.0) as f64, appearing)
            }
            (true, false) => self.budget.scale(),
            (false, _) => 1.0,
        };
        let ceiling = PlayCamera::wide_pair(views, self.tangents, WIDE_MARGIN, preset, WIDE_MAX);
        let room = (ceiling[0].width.max(ceiling[1].width), ceiling[0].height.max(ceiling[1].height));
        let sent = (room, self.width, Budget::sharpen(scale));
        if self.density_sent != Some(sent) {
            if let Some(thread) = &self.thread {
                thread.tx.send(Ask::Density { room: sent.0, face_width: sent.1, sharpen: sent.2 }).or_log("what a worker was asked did not reach it");
            }
            self.density_sent = Some(sent);
        }
        preset * scale
    }

    /// The next batch: a new cube's six faces when the eyes left the active one; else, once the eyes moved or the head
    /// turned, the wide views; else now and then a face out of view drawn whole.
    fn plan(&mut self, overlay: &vr::Overlay, head: &vr::Matrix34, views: &[vr::Matrix34; 2], now: Instant) -> Option<Job> {
        let capture = self.capture.clone()?;
        let placement = self.placement?;
        let eyes = [stereo::position(&views[0]), stereo::position(&views[1])];
        // (Two pictures in one are whole from the first: the wave does the showing.)
        // (Until its end was drawn: with a still head nothing else asks for that.)
        let running = self.change.is_some_and(|c| c.since.is_some()) && !self.change_seen;
        let count = match self.phase {
            _ if self.change.is_some() => capture.gaussians.len(),
            Phase::Shown { since } if since.elapsed() < REVEAL => {
                capture.within(stereo::reveal_radius(since.elapsed().as_secs_f32(), REVEAL.as_secs_f32(), capture.farthest()))
            }
            Phase::Loading => capture.within(0.0),
            _ => capture.gaussians.len(),
        };
        // Always while it stands small, moved or not: its edge fades, which the marks say. In the room only what its round reaches is drawn; in a
        // panel's hole all that lies behind its near edge, to the capture's far end (Enzo, 2026-11-13: more of it forward).
        let clip = self.small.as_ref().map(|small| (stereo::Cut::of(small, &capture.view), capture.clone()));
        let count = match (&self.small, &clip) {
            (Some(small), Some((cut, _))) if !cut.reaches_the_far_end() => count.min(capture.within(small.reach() + small.moved_by())),
            _ => count,
        };
        // In a panel's hole, our backdrop behind it (opening.rs): the one last drawn while the panel only trembles in the hand.
        let opening = opening_for(self.small_opening, self.small.as_ref().is_some_and(|s| s.docked), self.wide_opening);
        let pixels = self.width - 2 * MARGIN;
        let id = self.next_id;
        let active_holds = self.cubes[self.active].is_some_and(|c| c.pixels == pixels && eyes.iter().all(|e| c.holds(*e, REACH_M)));
        if self.switching.is_some() {
            // Its six faces are on their way.
            return None;
        }
        if !active_holds {
            // A new cube around the head, its six faces drawn before it shows: whole for the first, else as a switch (Work::Switch) when one of
            // the same size shows.
            let soft = self.cubes[self.active].is_some_and(|c| c.pixels == pixels);
            let next = if self.cubes[self.active].is_none() { self.active } else { 1 - self.active };
            let cube = Cube { center: stereo::scale(stereo::add(eyes[0], eyes[1]), 0.5), half: self.half, pixels, margin: MARGIN };
            self.cubes[next] = Some(cube);
            self.switching = Some(next);
            if let Some(handles) = &self.handles {
                for f in 0..6 {
                    let h = handles[next][f];
                    let _ = overlay.set_width_in_meters(h, cube.quad_width());
                    let _ = overlay.set_transform_absolute(h, &cube.transform(f));
                }
            }
            self.next_id += 1;
            self.opening_drawn |= opening.is_some();
            self.wide_opening = opening;
            let faces = (0..6).map(|f| (f, 0)).collect();
            let work = if soft {
                // What lies out of view stays soft until drawn whole: every face is due for it ([`Drawn::count`]).
                self.soft_switch = Some(next);
                let looking = stereo::scale(stereo::axis(head, 2), -1.0);
                self.last_wide = Some((eyes, looking, count));
                self.wide_placement = Some(placement);
                self.settling = false;
                let per_tan = self.density(views, false, now);
                Work::Switch { cameras: PlayCamera::wide_pair(views, self.tangents, WIDE_MARGIN, per_tan, WIDE_MAX), faces }
            } else {
                Work::Faces(faces)
            };
            return Some(Job { id, cube, cube_index: next, placement, eyes, work, count, clip: clip.clone(), opening });
        }
        let cube = self.cubes[self.active]?;
        if opening.is_none() && std::mem::take(&mut self.opening_drawn) {
            // Out of its hole (taken in a hand, or the menu closed): every face drawn again whole, so no texel out of view keeps a piece of
            // the backdrop, which would float where the hole was.
            self.wide_opening = None;
            self.last_wide = None;
            self.next_id += 1;
            let faces = (0..6).map(|f| (f, 0)).collect();
            return Some(Job { id, cube, cube_index: self.active, placement, eyes, work: Work::Faces(faces), count, clip: clip.clone(), opening: None });
        }
        let looking = stereo::scale(stereo::axis(head, 2), -1.0);
        let due = match self.last_wide {
            None => true,
            Some((from, look, drawn)) => {
                drawn != count
                    || running
                    || self.wide_placement != Some(placement)
                    || self.wide_opening != opening
                    || (0..2).any(|e| super::pacing::translation_due(stereo::length(stereo::sub(eyes[e], from[e])), self.moving, self.still, self.settling))
                    || stereo::dot(look, looking).clamp(-1.0, 1.0).acos() > TURNED
                    || (self.small.is_none() && self.budget.rises(now, 1000.0 / self.refresh_hz.max(1.0) as f64))
            }
        };
        if due {
            let per_tan = self.density(views, true, now);
            let cameras = PlayCamera::wide_pair(views, self.tangents, WIDE_MARGIN, per_tan, WIDE_MAX);
            let faces: Vec<(usize, usize)> = (0..6).filter(|&f| cameras.iter().any(|c| cube.face_in(f, c))).map(|f| (f, 0)).collect();
            if faces.is_empty() {
                return None;
            }
            self.last_wide = Some((eyes, looking, count));
            self.wide_placement = Some(placement);
            self.wide_opening = opening;
            self.opening_drawn |= opening.is_some();
            self.settling = false;
            self.next_id += 1;
            return Some(Job { id, cube, cube_index: self.active, placement, eyes, work: Work::Wide { cameras, faces }, count, clip: clip.clone(), opening });
        }
        // Now and then a face out of view, drawn whole from where the eyes are now.
        if !self.still || self.pacer.level != 0 || self.last_unseen.is_some_and(|t| now.duration_since(t) < UNSEEN_EVERY) {
            return None;
        }
        let mut seen = [false; 6];
        for (view, tangents) in views.iter().zip(self.tangents) {
            for (s, v) in seen.iter_mut().zip(cube.faces_seen(view, tangents, TURN_MARGIN)) {
                *s |= v;
            }
        }
        let mid = stereo::scale(stereo::add(eyes[0], eyes[1]), 0.5);
        for k in 0..6 {
            let f = (self.unseen_turn + k) % 6;
            // Drawn from too far, or while the capture was appearing.
            let stale = self.drawn[f].from.is_none_or(|from| stereo::length(stereo::sub(mid, from)) > STALE_M) || self.drawn[f].count < count;
            if !seen[f] && stale {
                self.unseen_turn = f + 1;
                self.last_unseen = Some(now);
                self.next_id += 1;
                self.opening_drawn |= opening.is_some();
                return Some(Job {
                    clip: clip.clone(),
                    opening,
                    id,
                    cube,
                    cube_index: self.active,
                    placement,
                    eyes,
                    work: Work::Faces(vec![(f, 0)]),
                    count,
                });
            }
        }
        self.last_unseen = Some(now);
        None
    }

    /// Nothing shown for [`IDLE_KEEPS_GPU`]: the device, the splats and the textures go with the thread.
    fn rest_if_idle(&mut self, now: Instant) {
        if self.idle_since.is_some_and(|t| now.saturating_duration_since(t) >= IDLE_KEEPS_GPU) {
            self.idle_since = None;
            self.rested = true;
            self.let_go_of_thread();
            #[cfg(windows)]
            {
                self.d3d11 = None;
            }
            self.width = 0;
        }
    }

    /// Whether the 3D render thread / wgpu device is currently alive.
    pub fn has_gpu_thread(&self) -> bool {
        self.thread.is_some()
    }

    /// Whether the device went since the last call, after [`IDLE_KEEPS_GPU`] with nothing shown: what was kept for showing
    /// captures again soon may go with it (batch 1130 O round 2).
    pub fn take_rested(&mut self) -> bool {
        std::mem::take(&mut self.rested)
    }

    /// The render thread goes: [`View::warm_up`] starts another for the next capture, with a device, shaders and textures of its own.
    fn let_go_of_thread(&mut self) {
        self.thread = None;
        self.gpu_ready = false;
    }

    /// Drops the render thread and, when VRAM must be reclaimed immediately (OOM), also releases the overlay-side
    /// D3D11 shared textures so the next capture starts fresh.
    fn let_go_of_gpu(&mut self, release_textures: bool) {
        self.let_go_of_thread();
        if release_textures {
            #[cfg(windows)]
            {
                self.d3d11 = None;
            }
            self.width = 0;
        }
    }

    /// What the render thread answered since the last turn. A thread that ended (an error, a panic, one that could not start) is let go of
    /// here, so that the next capture starts over: kept, it took every later capture into a channel nobody reads, and each stayed loading
    /// until the view had been off for [`IDLE_KEEPS_GPU`].
    fn heard(&mut self) -> Vec<Answer> {
        let mut answers = Vec::new();
        let mut ended: Option<StopReason> = None;
        if let Some(thread) = &self.thread {
            loop {
                match thread.rx.try_recv() {
                    Ok(Answer::Failed(reason)) => ended = Some(reason),
                    Ok(a) => answers.push(a),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        ended.get_or_insert_with(|| {
                            if thread.oom.load(Ordering::SeqCst) {
                                StopReason::out_of_memory("render thread") // i18n: not shown (the log)
                            } else {
                                StopReason::disconnected("render thread") // i18n: not shown (the log)
                            }
                        });
                        break;
                    }
                }
            }
            if ended.is_none() && thread.oom.load(Ordering::SeqCst) {
                ended = Some(StopReason::out_of_memory("gpu"));
            }
        }
        if let Some(reason) = ended {
            self.let_go_of_gpu(reason.out_of_memory);
            self.stopped(reason);
        }
        answers
    }

    /// What shows, or was getting ready to, cannot: it goes, saying why. With nothing showing there is nothing to say.
    fn stopped(&mut self, reason: StopReason) {
        log_warn!("3D worlds: {why}", why = reason);
        self.in_flight = None;
        self.small_coming = None;
        if self.active() {
            self.error = Some(reason.user);
            self.phase = Phase::Leaving { since: Instant::now() };
        }
    }

    /// The capture sorted around its subject, to show small, once it is. A sort that ended without it (a panic, a thread that could not
    /// start) stops the view: it stayed loading.
    fn sorted(&mut self) -> Option<Arc<Capture>> {
        match self.small_coming.as_ref()?.try_recv() {
            Ok(sorted) => {
                self.small_coming = None;
                Some(sorted)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.stopped(StopReason::disconnected("sort thread")); // i18n: not shown (the log)
                None
            }
        }
    }

    fn answers(&mut self, overlay: &vr::Overlay) {
        for answer in self.heard() {
            match answer {
                #[cfg(windows)]
                Answer::Width(width) => {
                    self.width = width;
                    self.forget_drawn();
                }
                Answer::Loaded => {
                    self.loaded = true;
                    self.gpu_ready = true;
                    // A final picture in a first one's place: every face is drawn again from it.
                    if std::mem::take(&mut self.replaced) {
                        self.forget_drawn();
                    }
                }
                Answer::Rendered { id, cube_index, work, #[cfg(windows)] faces, eyes, count, ms, ready, redraw, gpu } => {
                    match &gpu {
                        Some(times) => self.budget.batch(times.busy_ms, matches!(work, Work::Wide { .. }) && self.small.is_none()),
                        // No GPU timestamps on this device: the chosen density, always.
                        None => self.budget.on = false,
                    }
                    self.rests_until = gpu.as_ref().and_then(|times| self.budget.rest(times.busy_ms)).map(|rest| Instant::now() + rest);
                    if let Some(times) = gpu.filter(|_| self.thread_timed && self.gpu_batches.len() < GPU_BATCHES_KEPT) {
                        self.gpu_batches.push(GpuBatch { kind: work.kind(), wall_ms: ms, times });
                    }
                    if self.in_flight == Some(id) {
                        self.in_flight = None;
                    }
                    if let Some(asked) = self.asked_at.take() {
                        self.pacer.completed(id, work.kind(), ready.saturating_duration_since(asked));
                    }
                    if matches!(work, Work::Wide { .. } | Work::Switch { .. }) {
                        self.batches += 1;
                        self.batch_ms = if self.batch_ms == 0.0 { ms as f32 } else { 0.8 * self.batch_ms + 0.2 * ms as f32 };
                    }
                    let submit = Instant::now();
                    if let Some((_, turn)) = self.planned_turn.filter(|(planned, _)| *planned == id) {
                        self.planned_turn = None;
                        (self.drawn_turn, self.quads_turned) = (turn, None);
                    }
                    #[cfg(windows)]
                    self.handed(overlay, cube_index, work.faces().iter().map(|(f, _)| *f).zip(faces).collect(), eyes, count);
                    #[cfg(not(windows))]
                    let _ = (cube_index, eyes, count);
                    self.keep_turned(overlay);
                    self.trace.rendered(work.kind(), ms, submit.saturating_duration_since(ready), submit.elapsed());
                    if redraw {
                        // A picture left splats out: drawn again whole by the next batch.
                        self.last_wide = None;
                    }
                }
                Answer::Skipped { id, cube_index } => {
                    if self.in_flight == Some(id) {
                        self.in_flight = None;
                    }
                    self.abandon(cube_index);
                }
                // Taken by `heard`.
                Answer::Failed(_) => {}
            }
        }
    }

    /// A cube whose faces were not drawn is planned again.
    fn abandon(&mut self, cube_index: usize) {
        if self.switching == Some(cube_index) {
            self.switching = None;
            self.soft_switch = None;
            self.cubes[cube_index] = None;
        }
    }

    /// A batch is drawn: its textures go to the faces of `cube_index`; a cube taking over shows, the other hides.
    #[cfg(windows)]
    fn handed(&mut self, overlay: &vr::Overlay, cube_index: usize, faces: Vec<(usize, super::interop::Face)>, eyes: [V3; 2], count: usize) {
        let (Some(handles), Some(side)) = (self.handles, self.d3d11.as_mut()) else { return };
        if self.cubes[cube_index].is_none_or(|c| faces.iter().any(|(_, face)| c.width() != face.width)) {
            // Drawn for a size since replaced.
            self.abandon(cube_index);
            return;
        }
        let mid = stereo::scale(stereo::add(eyes[0], eyes[1]), 0.5);
        let before = self.drawn;
        let mut refused = false;
        for (f, face) in faces {
            if let Err(code) = side.show(overlay, handles[cube_index][f], face) {
                self.error = Some(tr!("SteamVR refused a 3D world picture (overlay error {code})", code = code));
                refused = true;
            }
            self.drawn[f] = Drawn { from: Some(mid), count };
        }
        side.flush();
        if self.switching == Some(cube_index) {
            // A cube taking over with a face SteamVR did not take would show a stale or blank sector where the cube
            // showing now is whole: it stays, and the new one is planned again, three times in a row at most. One decision
            // per attempt (verify-vr: a refused show reset the count first, so a refusing SteamVR redrew the cube for ever).
            // With nothing showing yet there is nothing to keep: the first cube shows as it can.
            let nothing_shown = self.phase == Phase::Loading;
            if refused {
                if !switch_goes(true, nothing_shown, &mut self.switch_refusals) {
                    self.drawn = before;
                    self.abandon(cube_index);
                    return;
                }
                for f in 0..6 {
                    self.published += 1;
                    let _ = overlay.set_alpha(handles[cube_index][f], self.alpha);
                    let _ = overlay.show(handles[cube_index][f]);
                }
            } else {
                let mut shown = 0;
                for f in 0..6 {
                    self.published += 1;
                    let _ = overlay.set_alpha(handles[cube_index][f], self.alpha);
                    shown += usize::from(overlay.show(handles[cube_index][f]).is_ok());
                }
                if !switch_goes(shown < 6, nothing_shown, &mut self.switch_refusals) {
                    // Shown in part: that part goes again, the cube showing stays.
                    for f in 0..6 {
                        let _ = overlay.hide(handles[cube_index][f]);
                    }
                    self.drawn = before;
                    self.abandon(cube_index);
                    return;
                }
            }
            if cube_index != self.active {
                for f in 0..6 {
                    let _ = overlay.hide(handles[self.active][f]);
                }
                side.forget(overlay, &handles[self.active]);
            }
            self.active = cube_index;
            self.switching = None;
            if self.soft_switch.take() == Some(cube_index) {
                for f in 0..6 {
                    self.drawn[f].count = 0;
                }
            }
            if self.phase == Phase::Loading {
                self.phase = Phase::Shown { since: Instant::now() };
            }
        }
    }
}

/// Cube switches in a row a refused face may hold back before one goes ahead as before (whole or not): a SteamVR that keeps
/// refusing would otherwise have the whole cube drawn again every turn.
#[cfg_attr(not(windows), allow(dead_code))]
const SWITCH_REFUSALS_AT_MOST: u32 = 3;

/// The one decision of a cube switch attempt ([`commit_switch`]), or at once when no cube shows yet.
#[cfg_attr(not(windows), allow(dead_code))]
fn switch_goes(refused: bool, nothing_shown: bool, refusals: &mut u32) -> bool {
    if nothing_shown {
        *refusals = 0;
        return true;
    }
    commit_switch(refused, refusals)
}

/// Whether a cube switch goes ahead: always when nothing was refused (the count starts again), else only once
/// [`SWITCH_REFUSALS_AT_MOST`] switches in a row were held back.
#[cfg_attr(not(windows), allow(dead_code))]
fn commit_switch(refused: bool, refusals: &mut u32) -> bool {
    if !refused {
        *refusals = 0;
        return true;
    }
    if *refusals >= SWITCH_REFUSALS_AT_MOST {
        *refusals = 0;
        return true;
    }
    *refusals += 1;
    false
}

/// The overlays of the faces of a view keyed `key`: two cubes of six, made whole or not at all (a set left half made held SteamVR's slots and
/// keys, and every showing after it failed with "SteamVR overlay error 17": `overlay::slots`).
pub(crate) fn face_handles(slots: &dyn slots::Slots, key: &str) -> Result<[[vr::OverlayHandle; 6]; 2], i32> {
    let keys: Vec<String> = (0..2).flat_map(|c| (0..6).map(move |f| format!("{key}.{c}.{f}"))).collect();
    let made = slots::create_all(slots, &keys, "3D world")?; // i18n: not shown (the overlay's name in SteamVR)
    let mut out = [[0; 6]; 2];
    for (i, h) in made.into_iter().enumerate() {
        out[i / 6][i % 6] = h;
    }
    Ok(out)
}

/// What the panel says when the faces could not be made.
fn create_error(code: i32) -> String {
    if code == slots::LIMIT_EXCEEDED {
        tr("SteamVR is full: close an overlay app, then try again.").into()
    } else {
        tr!("a 3D world overlay: SteamVR overlay error {code}", code = code)
    }
}

/// The opening the next batch draws the backdrop of: the panel's (`asked`), while what shows small lies in its hole (`docked`); the one
/// `drawn` last while the panel only trembles in a hand, which then draws nothing again.
pub fn opening_for(asked: Option<Opening>, docked: bool, drawn: Option<Opening>) -> Option<Opening> {
    let asked = asked.filter(|_| docked)?;
    Some(match drawn {
        Some(d) if !asked.moved_from(&d) => d,
        _ => asked,
    })
}

/// The headset's pose `seconds` ahead (standing play space), or a standing head at the origin when it is not tracked.
pub fn head_pose(steamvr: &vr::Client, seconds: f32) -> vr::Matrix34 {
    let pose = tracked_head(steamvr, seconds);
    if pose.pose_is_valid {
        pose.device_to_absolute
    } else {
        vr::Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] }
    }
}

fn tracked_head(steamvr: &vr::Client, seconds: f32) -> Pose {
    let mut poses = [Pose::default(); MAX_DEVICES];
    steamvr.predicted_poses(Universe::Standing, seconds, &mut poses);
    poses[0]
}

#[cfg(test)]
mod tests {
    /// A change takes its three seconds drawn at any usual rate, and after a slow frame goes on from where it was seen: no jump of more than a sixtieth of it.
    #[test]
    fn a_change_never_jumps_after_a_slow_frame() {
        let g = orbiters_reconstruct::gaussians::Gaussians::default();
        let pace = super::Pace::of([0.0; 3], 1.6, [(&g, 0..0), (&g, 0..0)]);
        let begin = std::time::Instant::now();
        let of = |gaps: &[u64]| {
            let (mut change, mut now, mut largest) = (super::Change { at: 0.0, since: Some(begin), takes: super::CHANGE, pace, light: [1.0; 3] }, begin, 0.0f32);
            for gap in gaps {
                now += std::time::Duration::from_millis(*gap);
                let before = change.at;
                change.goes_on(now);
                largest = largest.max(change.at - before);
            }
            (change.at, largest)
        };
        assert!((of(&[40; 75]).0 - 1.0).abs() < 1e-3);
        let (at, largest) = of(&[33, 33, 700, 33]);
        assert!(largest <= 0.0168 && at < 0.06, "{at} {largest}");
        let mut waits = super::Change { at: 0.0, since: None, takes: super::CHANGE, pace, light: [1.0; 3] };
        waits.goes_on(begin + std::time::Duration::from_secs(9));
        assert_eq!(waits.at, 0.0, "not before the pictures are there");
    }

    /// verify2-r15 blocker 1: a capture around the person no longer the person's to see goes at the next update, not after a fade that still draws it.
    #[test]
    fn a_view_hidden_now_is_gone_at_the_next_update() {
        let mut view = super::View::new("test");
        view.phase = super::Phase::Shown { since: std::time::Instant::now() };
        assert!(view.active());
        view.hide_now();
        assert!(!view.active(), "nothing new drawn");
        match view.phase {
            super::Phase::Leaving { since } => assert!(since.elapsed() >= super::FADE_OUT, "its fade already over: let go at the next update"),
            _ => panic!("not leaving"),
        }
        // A plain hide still fades, as it did.
        let mut faded = super::View::new("test2");
        faded.phase = super::Phase::Shown { since: std::time::Instant::now() };
        faded.hide();
        assert!(matches!(faded.phase, super::Phase::Leaving { since } if since.elapsed() < super::FADE_OUT));
    }

    #[test]
    fn small_here_waits_for_a_frame_even_when_sorting_finishes_before_the_page() {
        let mut view = super::View::new("test");
        assert!(!view.waiting_for_frame(), "gallery captures do not use a world page");
        view.on_world_page = true;
        assert!(view.waiting_for_frame());
        view.small_place(Some((Default::default(), 0.2)));
        assert!(!view.waiting_for_frame());
        view.small_place(None);
        assert!(view.waiting_for_frame(), "comments have no frame");
        view.small_on = false;
        assert!(!view.waiting_for_frame(), "Around me stays available");
    }

    #[test]
    fn small_here_left_during_sort_cannot_appear_in_the_room() {
        for immediate in [false, true] {
            let mut view = super::View::new("test");
            let (send, receive) = std::sync::mpsc::channel();
            view.phase = super::Phase::Loading;
            view.small_coming = Some(receive);
            if immediate { view.hide_now(); } else { view.hide(); }
            assert!(view.small_coming.is_none(), "late sorted data must not start a new view after leaving the page");
            drop(send);
        }
    }

    /// Batch 2026-11-30, M1 (Enzo): a capture opens small before the person ("Small here") until they pick Around me on its page; what
    /// they picked holds while it shows, and the next capture opens small again, as the one before Around me did.
    #[test]
    fn a_capture_opens_small_here_until_the_person_picks_around_me() {
        let mut view = super::View::new("test");
        assert!(view.small_on(), "the default is Small here");
        // The person picked Around me on its page (`Action::Small(false)`): kept while it shows.
        view.small_on = false;
        view.phase = super::Phase::Shown { since: std::time::Instant::now() };
        assert!(!view.small_on());
        view.hide();
        assert!(!view.small_on(), "still their choice while it fades");
        view.gone();
        assert!(view.small_on(), "the next one opens small again");
    }

    /// Batch 2026-11-30, M2: VRChat's world moving through the play space carries what shows around the person with it; a smooth move
    /// draws what is looked at as it goes and every face once it stops; a step (or a teleport) every face at once. The quads turn by what
    /// the world turned since the pictures showing were planned, about the head, which leaves a face's picture exact for an eye there.
    #[test]
    fn the_world_moving_carries_the_capture_and_its_quads_turn_at_once() {
        use orbiters_translate::motion::{moved_by, turn_about};
        let mut view = super::View::new("test");
        view.phase = super::Phase::Shown { since: std::time::Instant::now() };
        let start = stereo::Placement { rotation: R3_IDENTITY, offset: [0.0; 3], size: 1.0 };
        view.placement = Some(start);
        let head = [0.2, 1.6, -0.1];
        view.world_moved(Some(&vr::Matrix34 { m: turn_about(head, 0.05) }));
        let carried = view.placement.expect("placed");
        assert!(stereo::length(stereo::sub(carried.apply(head), head)) < 1e-5, "where one stands stays");
        assert!(view.moved_smoothly, "smooth: drawn as it goes");
        assert!((stereo::turned_by(&about(&view.world_turn, [0.0; 3])) - 0.05).abs() < 1e-4);
        // Stopped: every face anew, once.
        view.cubes[0] = Some(stereo::Cube { center: head, half: 1.5, pixels: 64, margin: 4 });
        view.world_moved(None);
        assert!(!view.moved_smoothly);
        assert_eq!(view.cubes[0].map(|c| c.pixels), Some(0), "the cube no longer holds: a new one is drawn whole");
        // A step: at once.
        view.cubes[0] = Some(stereo::Cube { center: head, half: 1.5, pixels: 64, margin: 4 });
        view.world_moved(Some(&vr::Matrix34 { m: turn_about(head, std::f32::consts::FRAC_PI_6) }));
        assert_eq!(view.cubes[0].map(|c| c.pixels), Some(0));
        // A teleport too; a walk of a few centimetres not.
        view.cubes[0] = Some(stereo::Cube { center: head, half: 1.5, pixels: 64, margin: 4 });
        view.world_moved(Some(&vr::Matrix34 { m: moved_by([0.0, 0.0, 0.04]) }));
        assert_eq!(view.cubes[0].map(|c| c.pixels), Some(64));
        view.world_moved(Some(&vr::Matrix34 { m: moved_by([5.0, 0.0, 0.0]) }));
        assert_eq!(view.cubes[0].map(|c| c.pixels), Some(0));
        // A face's picture drawn for an eye at the head, its quad turned about the head by the world's turn, shows each point where the
        // capture carried by that turn has it.
        let q = stereo::mat_mul(&rotation3(&vr::Matrix34 { m: turn_about(head, 0.4) }), &R3_IDENTITY);
        let turned = about(&q, head);
        let point = [1.0, 1.2, -3.0];
        let seen_before = stereo::sub(start.apply(point), head);
        let after = stereo::carried(&start, &vr::Matrix34 { m: turn_about(head, 0.4) });
        let seen_after = stereo::sub(after.apply(point), head);
        let ap = |m: &vr::Matrix34, p: V3| -> V3 { std::array::from_fn(|i| m.m[i][0] * p[0] + m.m[i][1] * p[1] + m.m[i][2] * p[2] + m.m[i][3]) };
        let quad_turned = stereo::sub(ap(&turned, stereo::add(head, seen_before)), head);
        assert!(stereo::length(stereo::sub(quad_turned, seen_after)) < 1e-4, "{quad_turned:?} {seen_after:?}");
    }

    /// light-vr A: a cube switch with a refused face keeps the cube showing, three times in a row at most; a whole one goes at once.
    #[test]
    fn a_refused_face_holds_a_cube_switch_back_a_few_times_at_most() {
        let mut refusals = 0;
        assert!(super::commit_switch(false, &mut refusals), "nothing refused: as before");
        let held: Vec<bool> = (0..5).map(|_| super::commit_switch(true, &mut refusals)).collect();
        assert_eq!(held, [false, false, false, true, false], "held back three times, then as before, and the count starts again");
        assert!(super::commit_switch(false, &mut refusals));
        assert_eq!(refusals, 0);
    }

    /// verify-vr: attempts whose shows keep failing are held three times, then go; each attempt decides once. The first cube is
    /// never held (nothing would show).
    #[test]
    fn refused_shows_hold_a_switch_three_times_at_most_and_never_the_first() {
        let mut refusals = 0;
        let attempts: Vec<bool> = (0..4).map(|_| super::switch_goes(true, false, &mut refusals)).collect();
        assert_eq!(attempts, [false, false, false, true]);
        assert!(super::switch_goes(true, true, &mut refusals), "the first cube shows as it can");
        assert_eq!(refusals, 0);
    }

    use super::*;

    /// Batch 1130 O round 2: after [`IDLE_KEEPS_GPU`] with nothing shown the device goes, and says so once, so that the captures
    /// kept in memory for showing again soon go with it (`Worlds`' update); not before.
    #[test]
    fn an_idle_view_lets_go_of_its_device_and_says_so_once() {
        let mut view = View::new("test");
        let (tx, _asks) = mpsc::channel();
        let (_answers, rx) = mpsc::channel();
        view.thread = Some(Thread { tx, rx, oom: Arc::new(AtomicBool::new(false)) });
        let off = Instant::now();
        view.idle_since = Some(off);
        view.rest_if_idle(off + IDLE_KEEPS_GPU - Duration::from_secs(1));
        assert!(view.thread.is_some() && !view.take_rested(), "a little longer");
        view.rest_if_idle(off + IDLE_KEEPS_GPU);
        assert!(view.thread.is_none(), "the device goes with its thread");
        assert!(view.take_rested() && !view.take_rested(), "said once");
    }

    /// DOV-20: a render thread that failed, or ended without a word, is let go of at the next turn, so that the next capture starts another
    /// ([`View::warm_up`] starts one when there is none): it stayed, and every capture shown after it stayed loading.
    #[test]
    fn a_failed_render_thread_is_let_go_of_so_that_the_next_capture_starts_another() {
        let fake = || {
            let (tx, asks) = mpsc::channel();
            let (answers, rx) = mpsc::channel();
            let oom = Arc::new(AtomicBool::new(false));
            (Thread { tx, rx, oom }, asks, answers)
        };
        for panicked in [false, true] {
            let mut view = View::new("test");
            let (thread, asks, answers) = fake();
            view.thread = Some(thread);
            view.gpu_ready = true;
            view.phase = Phase::Loading;
            view.in_flight = Some(7);
            answers.send(Answer::Loaded).unwrap();
            if !panicked {
                answers.send(Answer::Failed(StopReason::from_error("render", &anyhow::anyhow!("the graphics card was reset")))).unwrap();
            }
            drop((asks, answers));
            let heard = view.heard();
            assert!(matches!(heard[..], [Answer::Loaded]), "what it answered before");
            assert!(view.thread.is_none(), "the next capture starts another");
            assert!(!view.gpu_ready && view.in_flight.is_none());
            assert!(!view.active() && view.error.is_some(), "said, and gone");
        }
        // A thread that works stays; one that failed with nothing showing goes without a word.
        let mut view = View::new("test");
        let (thread, _asks, answers) = fake();
        view.thread = Some(thread);
        assert!(view.heard().is_empty() && view.thread.is_some());
        answers.send(Answer::Failed(StopReason::disconnected("render thread"))).unwrap();
        assert!(view.heard().is_empty());
        assert!(view.thread.is_none() && view.error.is_none() && view.phase == Phase::Off);
        // The same of the sort a capture shown small waits for.
        let mut view = View::new("test");
        view.phase = Phase::Loading;
        let (sort, coming) = mpsc::channel();
        view.small_coming = Some(coming);
        assert!(view.sorted().is_none() && view.active(), "still sorting");
        drop(sort);
        assert!(view.sorted().is_none());
        assert!(!view.active() && view.error.is_some() && view.small_coming.is_none());
    }

    /// The driver takes the card while the thread has nothing to draw: nobody tells it, and while it holds the lost device neither the avatar nor the next
    /// capture gets another. It looks for itself, and goes.
    #[cfg(windows)]
    #[test]
    fn a_resting_thread_lets_go_of_a_card_the_driver_took() {
        use crate::gpu::testing;
        use orbiters_core::locks::Locked as _;
        let _alone = crate::overlay::floating::screen::stand_in::ONE_TEST.locked();
        let _gpu = testing::lock();
        let Some((adapter, device, _queue)) = testing::software() else { return };
        let luid = super::super::render::adapter_luid(&adapter).unwrap();
        let thread = Thread::start(luid, false);
        thread.tx.send(Ask::Width(64)).unwrap();
        assert!(matches!(thread.rx.recv_timeout(Duration::from_secs(40)), Ok(Answer::Width(64))), "it has its device");
        // (One card, one device: this one and the thread's.)
        crate::gpu::take_away(&device);
        drop((adapter, device, _queue));
        let Ok(Answer::Failed(why)) = thread.rx.recv_timeout(Duration::from_secs(10)) else { panic!("it goes") };
        assert_eq!(why.to_string(), "gpu: the graphics card was reset");
        assert!(super::super::render::device_again(Some(luid), false).is_ok(), "and there is another");
    }

    /// Batch 1231: a first picture showing around the person changes to its final one in place: no fade (the phase and brightness stay), no
    /// new placement, the GPU asked to load it, and once loaded every face drawn again. Not while nothing shows, nor while it loads.
    #[test]
    fn a_final_picture_takes_the_first_ones_place_without_a_fade() {
        let capture = |first: bool| {
            let g = orbiters_reconstruct::gaussians::Gaussians::default();
            let mut c = Capture::new(g, None, stereo::StartView { position: [0.0, 1.6, 0.0], target: [0.0, 1.6, -1.0], floor: None, eye_height: None });
            c.first = first;
            Arc::new(c)
        };
        let mut view = View::new("test");
        let (tx, asks) = mpsc::channel();
        let (answers, rx) = mpsc::channel();
        view.thread = Some(Thread { tx, rx, oom: Arc::new(AtomicBool::new(false)) });
        assert!(!view.replace(capture(false)), "nothing shows");
        let since = Instant::now();
        view.phase = Phase::Shown { since };
        view.full = Some(capture(true));
        view.capture = view.full.clone();
        view.loaded = true;
        view.alpha = 0.8;
        view.drawn[2] = Drawn { from: Some([0.0, 1.6, 0.0]), count: 5 };
        assert!(view.shows_first());
        let final_one = capture(false);
        assert!(view.replace(final_one.clone()));
        assert!(matches!(asks.try_recv(), Ok(Ask::Load(c, false)) if Arc::ptr_eq(&c, &final_one)), "asked to load it");
        assert!(view.phase == Phase::Shown { since } && view.alpha == 0.8, "no fade");
        assert!(!view.loaded && !view.shows_first(), "drawing waits for it");
        assert!(view.drawn[2].count == 5, "what shows stays until it is loaded");
        answers.send(Answer::Loaded).unwrap();
        for answer in view.heard() {
            if let Answer::Loaded = answer {
                view.loaded = true;
                if std::mem::take(&mut view.replaced) {
                    view.forget_drawn();
                }
            }
        }
        assert!(view.loaded && view.drawn[2].count == 0 && view.drawn[2].from.is_none(), "every face drawn again from it");
        // While another capture is on its way, the next showing has it.
        view.phase = Phase::Loading;
        assert!(!view.replace(capture(false)));
    }

    /// N21 (G71, G72): `StopReason` implements `Plain` with closed-set stage and kind words so `3D worlds: {why}`
    /// never redacts to `3D worlds: …`, and an OOM flag from `gpu::report_errors_into` immediately drops the render
    /// thread and resets texture state to free VRAM.
    #[test]
    fn stop_reason_logs_without_redaction_and_oom_drops_gpu_resources() {
        use orbiters_core::app_log::{Arg, ByPlain as _};

        let oom_reason = StopReason::out_of_memory("render");
        let shown = (&&&Arg(&oom_reason)).shown();
        assert_eq!(shown, "render: out of memory");
        assert!(!shown.contains('…'));

        let err_reason = StopReason::from_error(
            "device",
            &orbiters_core::app_log::fault("GPU device refused", None, "could not open device"),
        );
        let shown = (&&&Arg(&err_reason)).shown();
        assert_eq!(shown, "device: GPU device refused");
        assert!(!shown.contains('…'));

        let text_oom = StopReason::from_error("render", &anyhow::anyhow!("DX12 GraphicsCommandList::close: E_OUTOFMEMORY (0x8007000E)"));
        assert!(text_oom.out_of_memory);
        let shown = (&&&Arg(&text_oom)).shown();
        assert_eq!(shown, "render: out of memory");
        assert!(!shown.contains('…'));

        let mut view = View::new("test");
        let (tx, _asks) = mpsc::channel();
        let (_answers, rx) = mpsc::channel();
        let oom = Arc::new(AtomicBool::new(false));
        view.thread = Some(Thread { tx, rx, oom: oom.clone() });
        view.gpu_ready = true;
        view.width = 1024;
        view.phase = Phase::Loading;
        view.in_flight = Some(3);

        // Before OOM, thread and textures stay live.
        assert!(view.heard().is_empty());
        assert!(view.thread.is_some() && view.width == 1024);

        // OOM reported by wgpu uncaptured error handler -> immediately drop thread & reset textures.
        oom.store(true, Ordering::SeqCst);
        assert!(view.heard().is_empty());
        assert!(view.thread.is_none(), "render thread must be dropped immediately on OOM");
        assert!(!view.gpu_ready);
        assert_eq!(view.width, 0, "texture width must reset so VRAM is released");
        assert!(!view.active() && view.error.is_some() && view.in_flight.is_none());
    }
    use crate::overlay::slots::fake::{Process, World, ALL};
    use crate::overlay::slots::Slots as _;
    use std::cell::RefCell;

    /// Enzo, 2026-11-14 (0.3.5-dev.52): his overlay apps left 8 of SteamVR's 128 slots, the view's twelve faces got eight, those eight stayed in
    /// SteamVR, and every showing after that said "a 3D world overlay: SteamVR overlay error 17" (vrcompositor.txt). Now: nothing is kept of
    /// a set with no room, a second try says the same and not 17, and with room it comes whole, even from what he was left with.
    #[test]
    fn the_view_s_faces_are_made_whole_or_not_at_all_and_a_second_try_works() {
        let world = RefCell::new(World::default());
        let (others, us) = (Process { world: &world, id: 1 }, Process { world: &world, id: 2 });
        let key = "cc.orbiters.desktop.world";
        others.take(ALL - 8);
        for _ in 0..3 {
            assert_eq!(face_handles(&us, key), Err(slots::LIMIT_EXCEEDED));
            assert!(us.keys().is_empty(), "faces left behind: {:?}", us.keys());
        }
        // The parts not up give back their slots (`OrbitVr::give_back_hidden`); the view is made.
        for i in 0..19 {
            others.destroy(others.find(&format!("other.1.{i}")).unwrap()).unwrap();
        }
        let faces = face_handles(&us, key).expect("room was made");
        assert_eq!(us.keys().len(), 12);
        let mut all: Vec<_> = faces.iter().flatten().copied().collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 12);
        // Let go while nothing shows, made again for the next capture.
        for h in faces.iter().flatten() {
            us.destroy(*h).unwrap();
        }
        assert!(face_handles(&us, key).is_ok());
        // Enzo's state on dev.52: world.0.0 to world.1.1 held by this process with nobody keeping them. Taken back, made whole.
        let world2 = RefCell::new(World::default());
        let him = Process { world: &world2, id: 3 };
        for c in 0..2 {
            for f in 0..6 {
                if c * 6 + f < 8 {
                    let _ = him.create(&format!("{key}.{c}.{f}"), "3D world");
                }
            }
        }
        assert!(face_handles(&him, key).is_ok());
        assert_eq!(him.keys().len(), 12);
    }
}
