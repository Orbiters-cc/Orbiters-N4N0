//! Live translation in VR (the orbit menu's Translation, `Settings::translate`): the text the headset shows read a few
//! times a second and its translation laid over it in the room, as a phone's camera translator does.
//!
//! Two threads of the overlay process and this turn's share:
//! - "translate": reads both eyes' pictures (one persistent pair of SteamVR mirror streams, buffers kept), finds the head
//!   at that moment in the poses this turn records, and runs `orbiters_translate::core::Core` (the text reader, the
//!   placing, the following of lines, the translator's batches on a thread of its own, the painting). Below normal
//!   priority, its pace set by what a look costs; it waits while a menu or SteamVR's dashboard covers the view and while
//!   the head turns fast. Nothing of it exists while the setting is off.
//! - the overlay's turn ([`TranslateHost::update`]): records the head, takes the latest scene, and shows each translation
//!   on one of at most [`orbiters_translate::core::MOST_SHOWN`] pooled overlays, anchored in the room; never waits.
//!
//! Our own overlays are in the eyes' pictures: the translations are masked out of what is read (a translation must not be
//! read again), and reading pauses while a menu is up.
//!
//! Where translations show ([`TranslateShow`], batch 1130 M round 10): over every text in view, or only through a pane
//! ([`orbiters_translate::pane`]): the frame held in the hand that does not walk, or VRChat's camera panel while its Translate
//! tile is on. Through a pane only what is inside its outline is read, only while it is held steadily, and only the
//! translations seen through it show.
//!
//! Places live in the anchor space of [`orbiters_translate::motion`], which follows VRChat's world as the person walks
//! and turns with the sticks (VRChat's speed from OSC, forwarded by the service: [`crate::ipc::ToClient::Locomotion`]):
//! the heads recorded for the reading thread are in it, the translations are kept in it, and each turn shows them where
//! the world is in tracking space now.

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
#[cfg(windows)]
#[cfg(feature = "sandbox-eye-recording")]
mod check_record;
// The default test build reserves this name. Compiling in the writer would redefine the module.
#[cfg(all(windows, test, not(feature = "sandbox-eye-recording")))]
mod check_record {}
mod peek;
mod quiet;

use super::Presenter;
use crate::backend::Ctl;
use crate::state::{Snapshot, TranslateState, TranslateStatus, WorldFollow};
use orbiters_core::settings::{TranslateProvider, TranslateSettings, TranslateShow};
use orbiters_openvr::{self as vr, overlay_flag, Matrix34};
use orbiters_translate::core::{Activity, Core, Reader, Scene, MOST_WORLD_SHOWN};
use orbiters_translate::geometry::M34;
use orbiters_translate::motion::{self, Locomotion};
use orbiters_translate::paint::Painted;
use orbiters_translate::pane::{Pane, Steady};
use orbiters_translate::pipeline::Shown;
use orbiters_translate::provider::{self, Failure, Translator};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Below the menus (orbit's 15, N4N0's 10), above the 3D world's cubes (2).
const SORT_ORDER: u32 = 6;
/// How long a translation takes to appear and to go.
const FADE: Duration = Duration::from_millis(180);
/// Maximum time spent waiting for proof of a hide before restoring the overlay and trying another look.
// near17k: 154/155 proved copies took 2–4 indices after acknowledgement, one took 5.
const PEEK_BUDGET: Duration = Duration::from_millis(85);
/// How old the compositor's mirror picture is when read, against the head poses recorded (the camera tiles' measure).
const EYE_AGE: Duration = Duration::from_millis(15);
/// A look's area wider than this (pixels) is read again, in part, at its own scale.
const ZOOM_FROM: u32 = 1500;
const ZOOM_SIDE: u32 = 960;
/// The built-in translator's threads (below normal priority, busy only while lines wait): 2 threads halve ONNX
/// Runtime thread-pool and arena overhead compared to 4 while keeping 8-line batches near 2.0 s (`tests/still.rs`,
/// `the_built_in_translator_translates_lines_together`, 1.6 s at 4 vs 2.0 s at 2).
const TRANSLATOR_THREADS: usize = 2;
/// This process's role, as the service names it ([`crate::children::start`]): its footprint row holds the model (batch 1203).
pub(crate) const ROLE: &str = "overlay"; // i18n: not shown (a process's role)
/// The head turning faster than this (degrees a second) smears text and the head's pose at capture: no look then.
const FAST_TURN: f32 = 70.0;
/// Held this long with no reading of N4N0's world anchor: the avatar has none ([`WorldFollow::NoAnchor`]).
const NO_ANCHOR_AFTER: Duration = Duration::from_secs(4);
// The file asking for a recording of how translations follow the world: the next `RECORD_FOR` of translating in VR go to
// `translation-record-<time>.jsonl` there (`orbiters_translate::replay::Record`, as the world motion's recordings), and the file goes.
use crate::translate_words::RECORD_FLAG;
const RECORD_FOR: Duration = Duration::from_secs(120);
mod record_marker;

/// A recording of a real session (batch 1130 M round 11): every turn's head and sticks, every value VRChat said, the world's
/// mapping to the play space as worked out, and where each translation was placed.
struct SessionRecord {
    #[cfg(feature = "sandbox-eye-recording")]
    eye_window: Arc<Instant>,
    file: std::io::BufWriter<std::fs::File>,
    began: Instant,
    flag: std::path::PathBuf,
    marker: record_marker::Generation,
    placed: std::collections::HashMap<u64, (M34, f32)>,
}

impl SessionRecord {
    fn write(&mut self, record: &orbiters_translate::replay::Record) {
        use std::io::Write as _;
        if let Ok(line) = serde_json::to_string(record) {
            let _ = writeln!(self.file, "{line}");
        }
    }

    fn t(&self, at: Instant) -> f64 {
        at.saturating_duration_since(self.began).as_secs_f64()
    }
}

/// How the turn's estimate follows the world: by N4N0's anchor on the avatar (which one), not yet known, or without one.
fn world_follow(held_for: Option<Duration>, heard: bool, frame: motion::AnchorFrame) -> WorldFollow {
    match (held_for, heard, frame) {
        (None, ..) => WorldFollow::Waiting,
        (Some(_), true, motion::AnchorFrame::Eyes) => WorldFollow::Eyes,
        (Some(_), true, motion::AnchorFrame::Body) => WorldFollow::Head,
        (Some(held), false, _) if held >= NO_ANCHOR_AFTER => WorldFollow::NoAnchor,
        (Some(_), false, _) => WorldFollow::Waiting,
    }
}

/// Turned away from, a line is kept this long while N4N0's eyes anchor holds the world (seconds), as on the desktop: looking back
/// finds it where it was, translated, on the first frame its words are in view again.
const ANCHORED_AWAY_S: f64 = 60.0;

/// How long the reader keeps a line out of view (`None`: [`orbiters_translate::track::OUT_OF_VIEW_S`]). Batch 1206, the near sign:
/// looking away 9 s and back (a person's most common gesture) lost every label, and each came back only when read anew, 4.5 to 7 s
/// later, at the same place within 3 to 8 cm; the eyes anchor had kept their places. Without it (no anchor, the first one at the
/// head, nothing read yet) the sticks alone may have slid the world, and a line kept long would be off its words: 6 s, as before.
fn away_for(follow: WorldFollow) -> Option<f64> {
    (follow == WorldFollow::Eyes).then_some(ANCHORED_AWAY_S)
}

fn follow_name(f: WorldFollow) -> &'static str {
    match f {
        WorldFollow::Unknown => "unknown",
        WorldFollow::Waiting => "waiting",
        WorldFollow::Eyes => "eyes",
        WorldFollow::Head => "head",
        WorldFollow::NoAnchor => "none",
    }
}

/// VRChat's camera panel as our tools last laid it counts this long ([`super::orbit::vr::CAMERA_PANEL`]).
const CAMERA_FRESH: Duration = Duration::from_millis(300);
/// A translation shows through a pane when the line to it crosses the pane this close to its outline (metres).
const PANE_MARGIN: f32 = 0.02;
/// VRChat's camera's picture, as VRChat sends it to other programs (Spout, its "Stream" mode with Spout Stream on: `crate::qr`), and how
/// long without one is "no picture".
const VRCHAT_SENDER: &str = "VRCSender1";
/// Long enough for the service to switch VRChat's camera to Stream and Spout Stream on after the tile's press (batch 1206).
const NO_PICTURE_AFTER: Duration = Duration::from_millis(4000);
/// What the camera's translations are drawn at over its screen (its picture is 1920 x 1080).
const CAMERA_OUT: [u32; 2] = [1280, 720];
/// The camera's translations stand this far before its screen (metres), towards the eyes.
const CAMERA_LIFT_M: f32 = 0.003;

/// What translation looks through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Through {
    /// Everything in view (`TranslateShow::World`).
    #[default]
    World,
    /// The translation screen held in a hand (`TranslateShow::Hand`, [`super::translate_screen`], batch 1205; four corner brackets before).
    Screen,
    /// VRChat's camera, its Translate tile on: its own picture is read (batch 1205; through the eyes before, which never read).
    Camera,
}

/// What translation looks through this turn: VRChat's camera while its Translate tile is on ([`camera_reads`]), else the setting's
/// choice while Translation is on. With neither nothing is read (the caller turns it off): never another placement (batch 1206).
fn through(camera: bool, everywhere: bool, show: TranslateShow) -> Through {
    match (camera, everywhere, show) {
        (true, _, _) => Through::Camera,
        (false, true, TranslateShow::Hand) => Through::Screen,
        (false, true, TranslateShow::World) => Through::World,
        (false, false, _) => Through::Camera,
    }
}

/// Whether the camera's Translate tile reads now (batch 1206, Enzo: "if the translation was off, it doesn't turn it on"): from the tile's
/// press, whatever Translation's own switch says and whether or not our tools found the camera's panel yet (its picture comes through
/// Spout; the panel only says where its translations are drawn), until VRChat says its camera closed or VRChat itself is gone (the service
/// then turns the tile off: `controller::camera_translate`).
pub(crate) fn camera_reads(tile: bool, camera_open: Option<bool>, vrchat_running: bool) -> bool {
    tile && camera_open != Some(false) && vrchat_running
}

/// Why the camera's translations show or not (batch 1207, the flight recorder's words).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CameraWhy {
    Shown,
    NotCamera,
    NoPanel,
    NoPicture,
    NoLabels,
    Moving,
    Covered,
}

impl CameraWhy {
    pub(crate) fn word(self) -> &'static str {
        match self {
            CameraWhy::Shown => "shown",
            CameraWhy::NotCamera => "not reading the camera", // i18n: not shown (the flight recorder's line)
            CameraWhy::NoPanel => "hidden: no fresh camera panel pose", // i18n: not shown (the flight recorder's line)
            CameraWhy::NoPicture => "hidden: no picture read yet", // i18n: not shown (the flight recorder's line)
            CameraWhy::NoLabels => "hidden: no translation on the picture", // i18n: not shown (the flight recorder's line)
            CameraWhy::Moving => "hidden: the camera's picture was lost (it moved too far or changed)", // i18n: not shown (the flight recorder's line)
            CameraWhy::Covered => "hidden: a menu covers the view", // i18n: not shown (the flight recorder's line)
        }
    }
}

/// Whether the camera's translations show: reading the camera, a panel pose, a picture with translations on it, still, nothing over it.
pub(crate) fn camera_why(reading: bool, panel: bool, labels: Option<usize>, moving: bool, covered: bool) -> CameraWhy {
    match () {
        _ if !reading => CameraWhy::NotCamera,
        _ if covered => CameraWhy::Covered,
        _ if !panel => CameraWhy::NoPanel,
        _ if labels.is_none() => CameraWhy::NoPicture,
        _ if moving => CameraWhy::Moving,
        _ if labels == Some(0) => CameraWhy::NoLabels,
        _ => CameraWhy::Shown,
    }
}

/// VRChat's camera panel as measured on the panel itself (standing space: its middle, x right, y up, z towards the viewer; its picture's
/// width and height in metres), when something measures it: the avatar-drawn anchor patterns (branch b1206/camera-patterns) register each
/// measure here with [`register_camera_panel`]. While fresh it is preferred to where our tools laid the panel.
static CAMERA_PANEL_MEASURED: std::sync::Mutex<Option<(Instant, M34, [f32; 2])>> = std::sync::Mutex::new(None);

/// Registers a measure of VRChat's camera panel's picture (see [`CAMERA_PANEL_MEASURED`]): `at` when the eye picture it came from was shown,
/// `pose` its middle and axes in standing space, `size` its picture's width and height in metres. The translations over the camera follow
/// it from the next frame.
#[allow(dead_code)] // the camera patterns' hook (b1206/camera-patterns)
pub(crate) fn register_camera_panel(at: Instant, pose: M34, size: [f32; 2]) {
    *CAMERA_PANEL_MEASURED.locked() = Some((at, pose, size));
}

/// VRChat's camera panel: as measured on it while that is fresh ([`register_camera_panel`]), else where our tools last laid it (the best
/// current pose: VRChat's panel found in the eye's picture and followed with the hand), while that is fresh.
fn camera_panel(now: Instant) -> Option<Pane> {
    let fresh = |p: Option<(Instant, M34, [f32; 2])>| p.filter(|(at, _, _)| now.saturating_duration_since(*at) <= CAMERA_FRESH).map(|(_, pose, size)| Pane { pose, size });
    fresh(*CAMERA_PANEL_MEASURED.locked()).or_else(|| fresh(*super::orbit::vr::CAMERA_PANEL.locked()))
}

/// What the overlay's turn and the reading thread share.
#[derive(Default)]
struct Shared {
    #[cfg(feature = "sandbox-eye-recording")]
    eye_window: std::sync::Weak<Instant>,
    /// Head poses (anchor space: [`Locomotion::anchor`]) by time, the last two seconds.
    heads: VecDeque<(Instant, M34)>,
    /// The same in standing space, for the held screen (batch 1206): it and the eyes reading through it are where SteamVR has them, and
    /// no estimate of the world's motion moves the one against the other.
    heads_standing: VecDeque<(Instant, M34)>,
    /// What the sticks moved the player so far (metres walked, radians turned), for re-anchoring's reach, and when
    /// they last moved it.
    moved: [f32; 2],
    moved_at: Option<Instant>,
    anchor_error: [f32; 2],
    /// Physical registration time on the same clock as the mirror copy.
    eyes_anchor_at: Option<Instant>,
    /// Lines found again elsewhere than the anchors had them: by how much (anchor space), for the walking speed to learn.
    corrections: Vec<(orbiters_translate::geometry::V3, Option<f32>)>,
    /// SteamVR's eye-to-head transforms and projection tangents (left, right).
    eyes: Option<([M34; 2], [[f32; 4]; 2])>,
    /// A menu or the dashboard covers the view.
    paused: bool,
    /// What translation looks through, the pane's places then (anchor space, the last two seconds; none while it is not in
    /// hand or in view; the held screen's in standing space), and whether it is held steadily now.
    through: Through,
    panes: VecDeque<(Instant, Pane)>,
    steady: bool,
    /// The translations shown now, to mask them out of what is read.
    shown: Vec<Shown>,
    /// How the turn follows VRChat's world now: how long the reader keeps a line turned away from ([`away_for`]).
    world: WorldFollow,
    settings: Option<(TranslateSettings, String)>,
    /// VRChat's frames over the last two seconds.
    load: FrameLoad,
    /// What the thread found: the latest scene, and what it is doing.
    scene: Option<Scene>,
    /// The world's registration as the overlay's estimate has it ([`motion::Locomotion::registration`]), and the last one the
    /// thread has cleared its lines for: until it has, its scenes are of the lines placed before, and none is shown.
    registration: u32,
    registration_cleared: u32,
    /// Lines back on screen, drawn at once but not yet confirmed ([`orbiters_translate::track::Track::returned`]): their
    /// frame and overlay state for the due labels in one reading crop.
    peek: peek::Peek,
    quiet_checks: quiet::QuietChecks,
    status: TranslateStatus,
    /// The built-in translator's model, when it is the one translating (batch 1203).
    model: ModelTrack,
    /// A flat picture translated (VRChat's camera's, the held screen's), ready to show; and VRChat's camera's picture lost (moved too far or
    /// changed: its translations no longer lie on their lines, hidden until it is steady and read again).
    flat: Option<Arc<Flat>>,
    flat_stale: bool,
    /// How far VRChat's camera's picture slid since it was read (parts of its width and height, right and down): its translations follow
    /// ([`super::camera_shift`], batch 1207).
    flat_shift: [f32; 2],
    /// The held screen shows a picture read through it (not read again until it moves: what the reader said stays said).
    screen_shows: bool,
}

/// A flat picture translated, composed for its overlay by a reading thread ([`super::translate_flat`]): straight RGBA of `size`, which look
/// it is of (and `no`, anew whenever its pixels change: a translation arrived), how many translations are on it, and for the held screen
/// where the screen was (standing space) when it was read and where its text is ([`super::translate_glass`], batch 1206).
#[derive(Clone, Debug)]
pub(crate) struct Flat {
    pub(crate) through: Through,
    pub(crate) no: u64,
    pub(crate) look: u64,
    pub(crate) rgba: Arc<Vec<u8>>,
    pub(crate) size: [u32; 2],
    pub(crate) labels: usize,
    pub(crate) pane: Option<Pane>,
    pub(crate) glass: Option<super::translate_glass::Glass>,
}

/// What a flat picture's translations are composed over, kept by the reading thread for those that arrive after its look.
#[derive(Clone)]
struct FlatBase {
    through: Through,
    /// The picture itself (the held screen's); none: its translations alone, over clear (VRChat's camera shows its own picture).
    base: Option<Arc<Vec<u8>>>,
    size: [u32; 2],
    out: [u32; 2],
    look: u64,
    pane: Option<Pane>,
    glass: Option<super::translate_glass::Glass>,
}

/// The scene's translations over `base`, ready to show.
fn compose_flat(scene: &Scene, base: &FlatBase) -> Flat {
    static NO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let labels = super::translate_flat::labels(scene, base.size);
    let rgba = super::translate_flat::compose(base.base.as_deref().map(Vec::as_slice), base.size, &labels, base.out);
    Flat { through: base.through, no: NO.fetch_add(1, Ordering::Relaxed), look: base.look, rgba: Arc::new(rgba), size: base.out, labels: labels.len(), pane: base.pane, glass: base.glass }
}

fn m34(m: &Matrix34) -> M34 {
    m.m
}
fn matrix(m: &M34) -> Matrix34 {
    Matrix34 { m: *m }
}

struct Slot {
    world_source: bool,
    handle: vr::OverlayHandle,
    track: Option<u64>,
    picture: Option<Arc<Painted>>,
    /// Anchor space; shown at `Locomotion::tracking` of it.
    pose: M34,
    width: f32,
    alpha: f32,
    /// Fading towards: 1 shown, 0 gone.
    to: f32,
    visible: bool,
    /// Not seen through the pane translation looks through: faded out, kept for when it is again.
    outside: bool,
    /// Hidden for the reading thread's look at the words under it ([`Shared::peek`]).
    peeked: Option<peek::Opening>,
    /// A small correction of `pose` under way (batch 1227: a line found a little elsewhere moves there at a bounded rate rather
    /// than jumping): where it was shown from, since when, for how long.
    glide: Option<(M34, Instant, f32)>,
}

impl Slot {
    /// Where it is shown now (anchor space): `pose`, or on its way there.
    fn shown_pose(&self, now: Instant) -> M34 {
        match self.glide {
            Some((from, at, seconds)) => {
                let k = (now.saturating_duration_since(at).as_secs_f32() / seconds.max(1e-3)).clamp(0.0, 1.0);
                // Eased in and out: no jump of speed at either end either.
                orbiters_translate::fuse::between(&from, &self.pose, k * k * (3.0 - 2.0 * k))
            }
            None => self.pose,
        }
    }
}

/// How long a correction of a shown line takes, or `None` for one to make at once (another place, not a correction): at most
/// [`GLIDE_M_S`] and [`GLIDE_RAD_S`], a few frames at least.
fn glide_seconds(from: &M34, to: &M34) -> Option<f32> {
    use orbiters_translate::geometry::{dot, norm, origin, sub};
    let moved = norm(sub(origin(to), origin(from)));
    let normal = |m: &M34| [m[0][2], m[1][2], m[2][2]];
    let turned = dot(normal(from), normal(to)).clamp(-1.0, 1.0).acos();
    if moved > GLIDE_MOST_M || turned > GLIDE_MOST_RAD {
        return None;
    }
    let seconds = (moved / GLIDE_M_S).max(turned / GLIDE_RAD_S);
    (seconds > 0.0).then(|| seconds.clamp(0.05, 0.4))
}

/// A correction's speeds (batch 1227's "no snaps"): 40 cm and about 57 degrees a second.
const GLIDE_M_S: f32 = 0.4;
const GLIDE_RAD_S: f32 = 1.0;
/// Beyond these a line found again is somewhere else: it is placed there at once.
const GLIDE_MOST_M: f32 = 0.25;
const GLIDE_MOST_RAD: f32 = 0.35;

/// The translations over VRChat's camera's screen: one overlay, its picture the camera's translations alone (clear elsewhere).
struct CameraOverlay {
    handle: vr::OverlayHandle,
    /// The picture shown ([`Flat::no`]) and whether it shows.
    drawn: Option<u64>,
    visible: bool,
}

/// The translations' overlays and the reading thread, while Translation is on.
pub struct TranslateHost {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Reading threads turned off that may still be in a look or releasing a mirror: joined at teardown, before SteamVR's
    /// client goes (OVERLAY-13: they were detached).
    retired: Retired,
    slots: Vec<Slot>,
    last_turn: Option<Instant>,
    status_sent: Option<(Instant, TranslateStatus)>,
    /// How long the state reported has lasted.
    stage: StageClock,
    /// VRChat's frames gathered for [`FrameLoad`], since when, and since the last line in translate.log.
    frames: Vec<orbiters_booster::frames::Frame>,
    frames_since: Option<Instant>,
    frames_logged: Vec<orbiters_booster::frames::Frame>,
    frames_logged_since: Option<Instant>,
    /// Where VRChat's world is in tracking space now, as the sticks move the player.
    motion: Locomotion,
    /// Since when [`Locomotion`] counts time.
    clock: Instant,
    /// VRChat turns in steps (its comfort turning), read when translation starts.
    turn_in_steps: bool,
    /// The anchor-to-tracking transform the overlays were last placed with.
    placed_with: M34,
    /// The world's registration the shown lines were placed in ([`motion::Locomotion::registration`]).
    registration_seen: u32,
    /// OSC speeds taken since the last line in translate.log.
    osc_count: u32,
    /// VRChat's tracking scale as last said (batch 1206), for a fresh estimate.
    tracking_scale: Option<f32>,
    /// The fused anchor's references and movers, and its last correction, as last written to translate.log (batch 1206: each
    /// decision of the anchor is a line, so a failed try can be told from the log).
    fused_logged: (u64, u64, (f32, f32)),
    /// The scale check's verdicts already logged ([`orbiters_translate::fuse::ScaleCheck::changes`]).
    scale_logged: u32,
    motion_logged: Option<Instant>,
    /// Development builds: `ORBITERS_TRANSLATE_NO_MOTION` leaves translations in tracking space as before 0.3.5-dev.49
    /// (sticks not followed, lines found again elsewhere measured and logged but not moved), to measure the difference.
    no_motion: bool,
    /// Development builds with `ORBITERS_TRANSLATE_LOG_TEXT`: VRChat's moving values in translate.log, as they come.
    log_osc: bool,
    /// Since when the service says N4N0's world anchor is held, how the estimate follows the world (as last logged), a recording
    /// under way, and when its flag was last looked for.
    held_since: Option<Instant>,
    /// The anchor's last avatar change as this turn saw it ([`orbiters_translate::motion::AnchorFix::avatar_at`]).
    avatar_seen: Option<f64>,
    follow: WorldFollow,
    record: Option<SessionRecord>,
    record_checked: Option<Instant>,
    /// What translation looked through last turn, how steadily the pane is held, when VRChat's camera was last seen with its
    /// Translate tile on, the translations over its screen, and the held translation screen.
    through: Through,
    steady: Steady,
    camera_overlay: Option<CameraOverlay>,
    /// Why the camera's translations show or not, as last written to translate.log (batch 1207: in Enzo's headset they never showed and no
    /// line said why).
    camera_why: Option<&'static str>,
    screen: super::translate_screen::ScreenHost,
    /// The last flat picture taken from the reading thread, and whether VRChat's camera moves now.
    flat: Option<Arc<Flat>>,
    flat_stale: bool,
    flat_shift: [f32; 2],
    /// What the turn last took from the reading thread, kept here so that a turn never waits on it (batch 1205: Off pressed
    /// while a starved reading thread held [`Shared`] left the loop silent with the trigger taken, and the watch ended the
    /// overlay, `orbit::block::Stuck`): its status, its built-in model and what that last said, VRChat's frame load.
    status: TranslateStatus,
    model: ModelTrack,
    model_seen: Option<crate::state::TranslateModel>,
    load: FrameLoad,
    /// Since when On has waited for the last reader to finish ([`Self::last_still_ending`]).
    ending_since: Option<Instant>,
    /// True once off, retired, faded out, and reported so idle frames short-circuit in < 50 ns.
    idle_clean: bool,
    /// The avatar what the estimate learnt is kept for ([`orbiters_translate::learnt::avatar_key`]), and when it was last kept.
    learnt_key: Option<String>,
    learnt_kept: Option<Instant>,
    /// What VRChat's frames said last turn, logged when it changes much (batch 1227).
    lag_logged: Option<(f32, Instant)>,
    /// What is shown moved with the world or a correction last turn: the overlay turns just after each vsync meanwhile.
    moving: bool,
}

impl Default for TranslateHost {
    fn default() -> Self {
        Self {
            shared: Arc::default(),
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
            retired: Retired::default(),
            slots: Vec::new(),
            last_turn: None,
            status_sent: None,
            stage: StageClock::default(),
            frames: Vec::new(),
            frames_since: None,
            frames_logged: Vec::new(),
            frames_logged_since: None,
            motion: Locomotion::default(),
            clock: Instant::now(),
            learnt_key: None,
            learnt_kept: None,
            lag_logged: None,
            moving: false,
            turn_in_steps: false,
            placed_with: orbiters_translate::geometry::IDENTITY,
            registration_seen: 0,
            osc_count: 0,
            tracking_scale: None,
            fused_logged: (0, 0, (0.0, 0.0)),
            scale_logged: 0,
            motion_logged: None,
            no_motion: cfg!(debug_assertions) && std::env::var_os("ORBITERS_TRANSLATE_NO_MOTION").is_some(),
            log_osc: cfg!(debug_assertions) && std::env::var_os("ORBITERS_TRANSLATE_LOG_TEXT").is_some(),
            held_since: None,
            avatar_seen: None,
            follow: WorldFollow::Unknown,
            record: None,
            record_checked: None,
            through: Through::World,
            steady: Steady::default(),
            camera_overlay: None,
            camera_why: None,
            screen: super::translate_screen::ScreenHost::new(),
            flat: None,
            flat_stale: false,
            flat_shift: [0.0; 2],
            status: TranslateStatus::default(),
            model: ModelTrack::default(),
            model_seen: None,
            load: FrameLoad::default(),
            ending_since: None,
            idle_clean: false,
        }
    }
}

/// What a turn gives the host.
pub struct Cx<'a, 'b> {
    pub overlay: &'a vr::Overlay<'b>,
    pub steamvr: &'a vr::Client,
    pub presenter: &'a mut Presenter,
    pub snap: &'a Arc<Snapshot>,
    pub backend: &'a Ctl,
    /// A menu of ours or SteamVR's dashboard is up.
    pub covered: bool,
    /// The same, VRChat's camera and our tools round it left out (what the camera shows is read with them up).
    pub covered_but_camera: bool,
    /// VRChat's frames since the last turn, as SteamVR's compositor timed them.
    pub frames: &'a [orbiters_booster::frames::Frame],
    /// The two hands' sticks (x right, y forward) when read this turn, and which hand walks in VRChat.
    pub sticks: Option<[[f32; 2]; 2]>,
    pub walk_hand: usize,
    /// SteamVR's dashboard is up: VRChat gets no input then.
    pub dashboard: bool,
    /// What VRChat said over OSC of how the player moves since the last turn (`Backend::take_locomotion`, taken once a
    /// turn for everything that follows the world).
    pub locomotion: &'a [(Instant, String, f32)],
    /// The controllers, for the held translation screen (taken, moved, its strip pressed), and whether this turn's were read.
    pub actions: &'a mut super::actions::Actions,
    pub input_read: bool,
}

/// How VRChat's frames went lately: what slows the reading down when the game is short of processor time.
///
/// Only SteamVR's own reasons count ([`orbiters_booster::frames`]): the frame late for the processor or the graphics
/// card (`0x01`, `0x02`), or dropped. Before 0.3.5-dev.54 a frame presented more than once counted as late, and the
/// time from poses to frame ready as the processor's: with Enzo's Virtual Desktop SteamVR throttles every frame (flags
/// `0x300`, two presents, one "mis-presented": all 1899 of 1901 frames of his 2026-11-11 log), and that time includes
/// the wait for the next refresh, so every frame was "late" and "processor-bound" (his 2026-11-14 log: 100 % late,
/// 75-94 % processor-bound at 15 ms a frame), the reading always went three times slower, and it looked as if
/// translating cost him frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameLoad {
    pub frames: usize,
    pub interval_ms: f32,
    pub app_cpu_ms: f32,
    /// Frames SteamVR says were late for the processor, and frames late for either or dropped.
    pub cpu_bound: f32,
    pub late: f32,
    /// Frames SteamVR throttled (presented more than once on purpose: a state, not lateness).
    pub throttled: f32,
}

impl FrameLoad {
    pub fn of(frames: &[orbiters_booster::frames::Frame]) -> Self {
        let n = frames.len();
        if n == 0 {
            return Self::default();
        }
        use orbiters_booster::frames::{LATE_CPU, LATE_GPU, THROTTLE_MASK};
        let share = |keep: &dyn Fn(&orbiters_booster::frames::Frame) -> bool| frames.iter().filter(|f| keep(f)).count() as f32 / n as f32;
        Self {
            frames: n,
            interval_ms: frames.iter().map(|f| f.interval_ms).sum::<f32>() / n as f32,
            app_cpu_ms: frames.iter().map(|f| f.app_cpu_ms()).sum::<f32>() / n as f32,
            cpu_bound: share(&|f| f.flags & LATE_CPU != 0),
            late: share(&|f| f.flags & (LATE_CPU | LATE_GPU) != 0 || f.dropped > 0),
            throttled: share(&|f| f.flags & THROTTLE_MASK != 0),
        }
    }

    /// The game is short of processor time: reading slows down.
    pub fn busy(&self) -> bool {
        self.frames >= 30 && (self.cpu_bound > 0.1 || self.late > 0.05)
    }
}

/// The language translations are made into: the one chosen, else the app's.
pub fn target(settings: &orbiters_core::settings::Settings) -> String {
    settings.translate.target.clone().unwrap_or_else(|| orbiters_i18n::language().tag().to_string())
}

fn translate_sandbox_env() -> (bool, Option<std::path::PathBuf>, bool) {
    static ENV: std::sync::OnceLock<(bool, Option<std::path::PathBuf>, bool)> = std::sync::OnceLock::new();
    ENV.get_or_init(|| {
        let sandboxed = cfg!(debug_assertions) || std::env::var_os("ORBITERS_VR_SANDBOX_ROOT").is_some();
        let on_file = sandboxed.then(|| std::env::var_os("ORBITERS_TRANSLATE_ON_FILE").map(std::path::PathBuf::from)).flatten();
        let on_flag = sandboxed && std::env::var_os("ORBITERS_TRANSLATE_ON").is_some();
        (sandboxed, on_file, on_flag)
    })
    .clone()
}

impl TranslateHost {
    pub fn update(&mut self, cx: Cx) {
        let settings = &cx.snap.settings.translate;
        // A development build in the VR sandbox may be told to translate by the environment (`ORBITERS_TRANSLATE_ON=1`),
        // its settings untouched (the sandbox restores the person's own settings afterwards).
        // (A release build too, when the VR sandbox started it: batch 1206's release-profile proofs.)
        let (sandboxed, on_file, on_flag) = translate_sandbox_env();
        let measuring = sandboxed && on_file.is_some();
        let forced = sandboxed && (on_flag || on_file.as_deref().is_some_and(std::path::Path::exists));
        // VRChat's camera with its Translate tile on: read from the press, the reader stopping with the tile (batch 1206).
        let by_camera = camera_reads(settings.camera, cx.snap.camera_open_said, cx.snap.vrchat.running);
        // While the tile is set, Translation's own placement never opens (the tile turns Translation on with it): not in the moment the
        // camera is said closed before the service turns the tile off, nor while VRChat is gone (batch 1207's adversarial pass, finding 1).
        let everywhere = (settings.enabled && !settings.camera) || forced;
        let on = (everywhere || by_camera) && orbiters_core::here::HERE.eye_picture;
        if !on && !measuring && self.idle_clean {
            return;
        }
        let now = Instant::now();
        let camera = if by_camera { camera_panel(now) } else { None };
        self.watch_frames(cx.frames, on, on || measuring);
        if !on {
            let status = self.turn_off();
            self.screen.close(cx.overlay, cx.presenter, cx.actions);
            self.hide_camera(cx.overlay);
            self.fade_all(cx.overlay, cx.presenter, 0.0);
            self.report(cx.backend, status);
            if self.thread.is_none()
                && !self.last_still_ending(now)
                && self.slots.iter().all(|s| !s.visible)
                && self.status_sent.as_ref().is_some_and(|(_, s)| s.state == TranslateState::Off && !s.ending)
            {
                for s in &mut self.slots {
                    s.picture = None;
                    cx.presenter.forget(s.handle);
                }
                if let Some(cam) = self.camera_overlay.as_ref() {
                    cx.presenter.forget(cam.handle);
                }
                self.shared.locked().flat = None;
                self.idle_clean = true;
            }
            return;
        }
        self.idle_clean = false;
        if self.thread.is_none() && self.last_still_ending(now) {
            // Turned on again while the last reader finishes: it goes first (one model in memory at a time).
            let status = TranslateStatus { state: TranslateState::Starting, ending: true, model: self.model_seen.clone(), ..Default::default() };
            self.report(cx.backend, status);
            return;
        }
        if self.thread.is_none() {
            self.ending_since = None;
            self.start(cx.steamvr);
            self.motion = Locomotion::default();
            self.fused_logged = (0, 0, (0.0, 0.0));
            self.scale_logged = 0;
            if let Some(tuning) = super::world_motion::sandbox_tuning() {
                note("world following: the VR sandbox asked for batch 1205's anchor estimate (anchor-batch-1205.on)"); // i18n: not shown (a log's line)
                self.motion.tuning = tuning;
            }
            self.motion.read_player_height(vrchat_player_height());
            if let Some(s) = self.tracking_scale {
                self.motion.osc_value(0.0, motion::TRACKING_SCALE, s);
            }
            self.turn_in_steps = super::worlds::view::vrchat_turns_in_steps().unwrap_or(false);
            self.learnt_key = None;
            self.placed_with = self.motion.display;
        }
        let dt = self.last_turn.map_or(0.0, |t| (now - t).as_secs_f32());
        self.last_turn = Some(now);
        // The head now, for the thread to find it at the moment of a look.
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        cx.steamvr.poses(vr::Universe::Standing, &mut poses);
        crate::flight::tracking(&poses, cx.sticks);
        // What VRChat said of the player's speed, then how far the sticks moved the world this turn.
        for (at, name, value) in cx.locomotion.iter() {
            let (at, value) = (at.saturating_duration_since(self.clock).as_secs_f64(), *value);
            self.motion.osc_value(at, name, value);
            if name == motion::TRACKING_SCALE {
                self.tracking_scale = Some(value);
            }
            if self.log_osc && value != 0.0 {
                note(&format!("osc {name} {value:.3} at {at:.3}")); // i18n: not shown (a log's line)
            }
            self.osc_count += 1;
        }
        let before = turns_as_before();
        if before {
            // The sandbox's comparison: the movement model as it was before batch 1227 (about the eyes, applied at once).
            self.motion.pivot = orbiters_translate::fuse::TurnPivot::default();
        } else {
            self.keep_learnt(now);
        }
        // Batch 1227: while translations are shown, VRChat's frames say how late its picture shows the sticks (one question to
        // the compositor a turn; none while nothing is shown).
        let showing = self.slots.iter().any(|s| s.handle != 0 && (s.visible || s.to > 0.0));
        let inputs = if showing && !self.no_motion && !before { vrchat_inputs(cx.steamvr, now) } else { None };
        self.motion.set_vrchat_inputs(inputs);
        self.log_lag(now, inputs);
        if poses[0].pose_is_valid && !self.no_motion {
            let sticks = cx.sticks.unwrap_or_default();
            self.motion.step(&motion::Input {
                now: now.saturating_duration_since(self.clock).as_secs_f64(),
                head: m34(&poses[0].device_to_absolute),
                walk: sticks[cx.walk_hand.min(1)],
                turn: sticks[1 - cx.walk_hand.min(1)][0],
                turn_in_steps: self.turn_in_steps,
                menu_up: cx.dashboard,
                grip: false,
            });
        }
        self.log_motion();
        // The world's registration lost (a teleport, a respawn, another scale: batch 1207 review): what is shown was placed in a
        // frame nothing carries over. It goes at once, and the lines are placed again from what is seen (their translations kept).
        if self.motion.registration != self.registration_seen {
            self.registration_seen = self.motion.registration;
            for slot in &mut self.slots {
                slot.to = 0.0;
                slot.alpha = slot.alpha.min(f32::MIN_POSITIVE);
            }
            note("the world's registration was lost (a let-go of the anchor within its reach, or another scale): the lines shown are hidden and read again"); // i18n: not shown (a log's line)
        }
        // How the world is followed: N4N0's anchor asked for (held, as the service says as it tells the avatar, or another avatar
        // worn since it was), readings come or not. A drop anew (a moment let go) changes nothing of it; another avatar starts it
        // again from nothing read (batch 1205: the last avatar's anchor was still said after an avatar without one was put on).
        let anchor = &self.motion.anchor;
        let held = anchor.held;
        let asked = held || anchor.heard || anchor.avatar_at.is_some();
        if anchor.avatar_at != self.avatar_seen {
            self.avatar_seen = anchor.avatar_at;
            self.held_since = None;
        }
        if !asked {
            self.held_since = None;
        } else if self.held_since.is_none() {
            self.held_since = Some(now);
        }
        let follow = world_follow(self.held_since.map(|t| now.duration_since(t)), anchor.heard, anchor.frame);
        if follow != self.follow {
            note(&format!("world followed: {} (anchor held {held}, readings {}, used {}, scale {:?} learnt {}, readings' head {:.0} ms after they came)", follow_name(follow), anchor.heard, anchor.used, anchor.scale, anchor.learnt, 1000.0 * anchor.lead)); // i18n: not shown (a log's line)
            self.follow = follow;
        }
        self.record_turn(now, &poses, &cx, follow);
        // What translation looks through, and that pane now (standing space).
        let through = through(by_camera, everywhere, settings.show);
        // The held screen: placed, held, pressed; what it shows is the last picture read through it.
        let covered_now = if through == Through::Camera { cx.covered_but_camera } else { cx.covered };
        let screen = {
            let target = target(&cx.snap.settings);
            let flat = self.flat.as_deref().filter(|f| f.through == Through::Screen);
            self.screen.update(super::translate_screen::ScreenCx {
                overlay: cx.overlay,
                steamvr: cx.steamvr,
                presenter: &mut *cx.presenter,
                actions: &mut *cx.actions,
                input_read: cx.input_read,
                poses: &poses,
                open: through == Through::Screen && !covered_now,
                walked: self.motion.total,
                flat,
                status: &self.status,
                target: &target,
            })
        };
        if let Some(patch) = screen.patch.clone() {
            cx.backend.patch_settings(patch);
        }
        let pane = match through {
            Through::World => None,
            Through::Screen => screen.pane,
            Through::Camera => camera,
        };
        if through != self.through {
            self.steady.clear();
            self.through = through;
        }
        let since = now.saturating_duration_since(self.clock).as_secs_f64();
        // The held screen is still or not where it is in the room (batch 1206: the world's estimated motion moved it, and its picture went
        // as the head moved); VRChat's camera panel, in the world.
        let pane_kept = pane.map(|p| if through == Through::Screen { p } else { Pane { pose: self.motion.anchor(&p.pose), size: p.size } });
        match &pane_kept {
            Some(p) => self.steady.push(since, p.pose),
            None => self.steady.clear(),
        }
        // The screen is read only while it is glass (a picture on it would be read back).
        let steady = self.steady.steady() && (through != Through::Screen || screen.ready);
        let covered = covered_now;
        // Never waits on the reading thread (batch 1205): busy, this turn's exchange is skipped and the next one makes it.
        let exchanged = self.shared.clone();
        let exchanged = exchanged.try_locked().map(|mut s| {
            s.through = through;
            s.steady = steady;
            s.screen_shows = screen.shown.is_some();
            match pane_kept {
                Some(p) => s.panes.push_back((now, p)),
                None => s.panes.clear(),
            }
            while s.panes.front().is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(2)) {
                s.panes.pop_front();
            }
            if poses[0].pose_is_valid {
                // The eyes' pictures are of the world VRChat shows (batch 1227: its picture is a frame or more behind the sticks).
                s.heads.push_back((now, self.motion.anchor_shown(&m34(&poses[0].device_to_absolute))));
                while s.heads.front().is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(2)) {
                    s.heads.pop_front();
                }
                s.heads_standing.push_back((now, m34(&poses[0].device_to_absolute)));
                while s.heads_standing.front().is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(2)) {
                    s.heads_standing.pop_front();
                }
            }
            if s.moved != self.motion.total {
                s.moved_at = Some(now);
            }
            s.moved = self.motion.total;
            let position = self.motion.fused.pos.iter().map(|p| p.xx).fold(0.0f64, f64::max);
            s.eyes_anchor_at = if follow == WorldFollow::Eyes && held && self.motion.fused.reference.is_some() {
                self.motion.fused.last_at.map(|t| self.clock + Duration::from_secs_f64(t.max(0.0)))
            } else { None };
            s.anchor_error = [position.sqrt() as f32, self.motion.fused.yaw.xx.sqrt() as f32];
            // Lines found again elsewhere: how far the walk was misjudged, in tracking space, to learn the speed from.
            for (by, turned) in std::mem::take(&mut s.corrections) {
                let by = orbiters_translate::geometry::rotate(&self.motion.to_tracking, by);
                if crate::calcheck::on() {
                    let mm = orbiters_translate::geometry::norm(by) as f32 * 1000.0;
                    crate::calcheck::push(crate::calcheck::Rec::Correction { t: crate::calcheck::now(), element: crate::calcheck::Element::Translation, mm, deg: turned.unwrap_or(0.0).to_degrees() as f32 });
                }
                note(&format!(
                    "found lines again {:.0} cm from their anchors (turned back {:.1} degrees about the head first) after walking {:.2} m and turning {:.0} degrees with the sticks; walking speed x{:.2}, turning speed x{:.2}", // i18n: not shown (a log's line)
                    orbiters_translate::geometry::norm(by) * 100.0,
                    turned.unwrap_or(0.0).to_degrees(),
                    self.motion.walked,
                    self.motion.turned.to_degrees(),
                    self.motion.gain,
                    self.motion.turn_gain
                ));
                if let Some(a) = turned {
                    self.motion.learn_turn(a);
                }
                self.motion.learn(by);
            }
            if s.eyes.is_none() {
                let eyes = [vr::compositor::Eye::Left, vr::compositor::Eye::Right];
                s.eyes = Some((eyes.map(|e| m34(&cx.steamvr.eye_to_head(e))), eyes.map(|e| cx.steamvr.projection_raw(e))));
            }
            s.paused = covered;
            s.settings = Some((settings.clone(), target(&cx.snap.settings)));
            s.load = self.load;
            s.registration = self.motion.registration;
            let cleared = s.registration_cleared == self.motion.registration;
            (s.scene.take().filter(|_| cleared), s.status.clone(), s.model.clone(), s.flat.clone(), s.flat_stale, s.flat_shift)
        });
        let scene = match exchanged {
            Some((scene, status, model, flat, stale, shift)) => {
                self.status = status;
                self.model = model;
                self.flat = flat;
                self.flat_stale = stale;
                self.flat_shift = shift;
                scene
            }
            None => None,
        };
        if let Some(seen) = self.model.try_now(ROLE) {
            self.model_seen = seen;
        }
        let status = TranslateStatus { model: self.model_seen.clone(), ..self.status.clone() };
        let read_now = scene.is_some();
        if let Some(scene) = scene {
            self.place(cx.overlay, cx.presenter, &scene);
        }
        // The world moved through tracking space as VRChat's picture shows it: every translation with it; a correction under
        // way, that line.
        let world_moved = self.motion.display != self.placed_with;
        self.placed_with = self.motion.display;
        self.moving = (world_moved || self.slots.iter().any(|s| s.glide.is_some())) && self.slots.iter().any(|s| s.handle != 0 && s.visible);
        for slot in self.slots.iter_mut().filter(|s| s.handle != 0 && (s.visible || s.to > 0.0) && (world_moved || s.glide.is_some())) {
            let _ = cx.overlay.set_transform_absolute(slot.handle, &matrix(&self.motion.shown(&slot.shown_pose(now))));
            if slot.glide.is_some_and(|(_, at, seconds)| now.saturating_duration_since(at).as_secs_f32() >= seconds) {
                slot.glide = None;
            }
        }
        // The calibration check: each translation shown, when a reading placed it or the world's motion moved it (not every turn).
        if crate::calcheck::on() && (read_now || world_moved) {
            let path = if read_now { crate::calcheck::CodePath::MarksSolve } else { crate::calcheck::CodePath::BehaviourCopy };
            for (index, slot) in self.slots.iter().enumerate().filter(|(_, s)| s.handle != 0 && s.visible) {
                let pose = matrix(&self.motion.shown(&slot.shown_pose(now)));
                crate::calcheck::placed(crate::calcheck::Element::Translation, index as u16, path, crate::calcheck::Hidden::No, Some(pose), 0.0);
            }
        }
        if crate::flight::on() {
            use std::sync::atomic::{AtomicU64, Ordering};
            static LAST_NS: AtomicU64 = AtomicU64::new(0);
            let t = crate::flight::now();
            let last = LAST_NS.load(Ordering::Relaxed);
            if t.saturating_sub(last) >= 100_000_000 && LAST_NS.compare_exchange(last, t, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
                for (index, slot) in self.slots.iter().enumerate().filter(|(_, s)| s.handle != 0 && s.visible) {
                    let pose = matrix(&self.motion.shown(&slot.pose));
                    crate::flight::push(crate::flight::Rec::Label { t, index, pose });
                }
            }
        }
        // Through a pane: only what is seen through it shows.
        let eye = poses[0].pose_is_valid.then(|| orbiters_translate::geometry::origin(&m34(&poses[0].device_to_absolute)));
        // VRChat's camera and the held screen show their own pictures: the room's translations wait, faded out.
        let _ = (eye, PANE_MARGIN);
        for slot in &mut self.slots {
            slot.outside = through != Through::World;
        }
        // The camera's translations over its screen, while it is still and nothing covers it.
        let flat_camera = self.flat.clone().filter(|f| f.through == Through::Camera);
        let why = camera_why(through == Through::Camera, camera.is_some(), flat_camera.as_ref().map(|f| f.labels), self.flat_stale, covered);
        let camera_shown = match (why, camera, flat_camera) {
            (CameraWhy::Shown, Some(panel), Some(flat)) => self.show_camera(cx.overlay, cx.presenter, &panel, &flat, self.flat_shift).then_some(flat.labels as u32),
            _ => {
                self.hide_camera(cx.overlay);
                None
            }
        };
        // The flight recorder's line: every change of why, with what decided it.
        if through == Through::Camera && self.camera_why != Some(why.word()) {
            self.camera_why = Some(why.word());
            let panel = super::orbit::vr::CAMERA_PANEL.locked().map(|(at, _, size)| (now.saturating_duration_since(at).as_millis(), size));
            note(&format!(
                "camera labels: {} (panel {panel:?}, picture {:?}, lost {}, slid {:?}, covered {covered}, shown {camera_shown:?})", // i18n: not shown (a log's line)
                why.word(),
                self.flat.as_ref().map(|f| (f.through, f.labels, f.no)),
                self.flat_stale,
                self.flat_shift
            ));
        } else if through != Through::Camera {
            self.camera_why = None;
        }
        self.animate(cx.overlay, cx.presenter, dt);
        let shown: Vec<Shown> =
            self.slots.iter().filter(|s| s.visible && s.track.is_some()).map(|s| Shown { pose: s.pose, width: s.width, height: s.picture.as_ref().map_or(0.0, |p| s.width * p.height as f32 / p.width as f32), track: s.track }).collect();
        let shown_now = match through {
            Through::World => self.slots.iter().filter(|s| s.visible && s.to > 0.5).count() as u32,
            Through::Screen => screen.shown.unwrap_or(0),
            Through::Camera => camera_shown.unwrap_or(0),
        };
        // What the turn shows, masked out of what is read, and for the reading thread's log line too (never waited for either).
        let mut restored = Vec::new();
        if let Some(mut s) = self.shared.try_locked() {
            if through != Through::World || covered || s.registration != self.motion.registration || turn_speed(&s.heads) > FAST_TURN {
                s.peek.restore();
            }
            let head = self.motion.anchor_shown(&m34(&poses[0].device_to_absolute));
            let views = s.eyes.filter(|_| through == Through::World && !covered && poses[0].pose_is_valid).map(|(eyes,raw)| [0,1].map(|k|
                orbiters_translate::geometry::EyeView {eye:orbiters_translate::geometry::compose(&head,&eyes[k]),
                    mirror:orbiters_translate::geometry::Mirror::whole_eye(raw[k]),size:[1000.;2]}));
            let speed = turn_speed(&s.heads).max(orbiters_translate::geometry::norm(poses[0].angular_velocity).to_degrees());
            let Shared {peek,quiet_checks,..} = &mut *s;
            quiet_checks.observe(now,self.motion.registration,views,&shown,speed);
            peek.apply(cx.overlay, cx.steamvr, &mut self.slots, &self.motion, &shown, quiet_checks, &mut restored);
            s.shown = shown;
            // Our "Stop translating" at the top of the view is masked out of what is read too: its words are ours, not the world's.
            if let Some(q) = *orbiters_core::locks::Locked::locked(&super::floating::stop::PLACED) {
                s.shown.push(Shown { pose: self.motion.anchor_shown(&m34(&q.transform)), width: q.width, height: q.height, track: None });
            }
            s.status.shown = shown_now;
            s.world = follow;
        } else {
            // The render turn owns the handles. It can restore an expired hide even if
            // the reading thread is stalled inside a driver call or owns the shared lock.
            peek::restore_overdue(cx.overlay, &mut self.slots, &mut restored);
        }
        if !restored.is_empty() {
            note(&format!("source-check {} OpenVR hide request to show request (check, track, ms) {restored:?}",std::process::id())); // i18n: not shown
        }
        self.record_placed(now);
        let recording_s = self.record.as_ref().map(|r| RECORD_FOR.saturating_sub(now.saturating_duration_since(r.began)).as_secs() as u32);
        let mut status = TranslateStatus { shown: shown_now, world: follow, recording_s, ..status };
        crate::translate_words::camera_problem_said(&mut status, cx.snap.camera_open_said);
        self.report(cx.backend, status);
    }

    /// VRChat's frames: their load over two seconds for the reading thread, and a line every ten in translate.log while
    /// translating (or measuring, with translation off).
    fn watch_frames(&mut self, fresh: &[orbiters_booster::frames::Frame], on: bool, log: bool) {
        let now = Instant::now();
        self.frames.extend_from_slice(fresh);
        if self.frames_since.is_none_or(|t| now - t >= Duration::from_secs(2)) {
            // Handed to the reading thread at the turn's exchange (never waited for here).
            self.load = FrameLoad::of(&self.frames);
            self.frames.clear();
            self.frames_since = Some(now);
        }
        if !log {
            self.frames_logged.clear();
            return;
        }
        self.frames_logged.extend_from_slice(fresh);
        if self.frames_logged_since.is_none_or(|t| now - t >= Duration::from_secs(10)) {
            if !self.frames_logged.is_empty() {
                let l = FrameLoad::of(&self.frames_logged);
                let mut ms: Vec<f32> = self.frames_logged.iter().map(|f| f.interval_ms).collect();
                ms.sort_by(|a, b| a.total_cmp(b));
                let p95 = ms[(ms.len() * 95 / 100).min(ms.len() - 1)];
                note(&format!(
                    "VRChat frames (translation {}): {} frames, interval mean {:.2} ms, p95 {p95:.2} ms, poses to ready {:.2} ms, late for the processor {:.1} %, late or dropped {:.1} %, throttled {:.0} %", // i18n: not shown (a log's line)
                    if on { "on" } else { "off" }, // i18n: not shown (a log's line)
                    l.frames,
                    l.interval_ms,
                    l.app_cpu_ms,
                    l.cpu_bound * 100.0,
                    l.late * 100.0,
                    l.throttled * 100.0
                ));
            }
            self.frames_logged.clear();
            self.frames_logged_since = Some(now);
        }
    }

    fn start(&mut self, steamvr: &vr::Client) {
        self.stop = Arc::new(AtomicBool::new(false));
        // Each reading thread its own shared state: one turned off a moment ago, still in a look, publishes where nobody
        // reads (OVERLAY-28), and SteamVR's eyes are read again for this activation (OVERLAY-15).
        self.shared = Arc::new(Mutex::new(fresh_shared(self.load)));
        let (shared, stop) = (self.shared.clone(), self.stop.clone());
        #[cfg(windows)]
        let from = (steamvr.compositor().ok().map(|c| c.mirror_source()), steamvr.dxgi_adapter_index());
        #[cfg(not(windows))]
        let from = {
            let _ = steamvr;
        };
        self.thread = std::thread::Builder::new().name("translate".into()).spawn(move || run(&shared, &stop, from)).ok(); // i18n: not shown (a thread's name)
    }

    fn stop_thread(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        stop_downloads();
        // Never waits on the turn: a thread in the middle of a look ends by itself, and is joined at teardown.
        if let Some(t) = self.thread.take() {
            self.retired.push(t);
        }
        self.retired.reap();
        // Its shared state goes with it, untouched: a thread still in a look may hold it (and below normal priority, with every
        // processor busy, hold it for seconds). It publishes where nobody reads; the next thread gets its own ([`Self::start`]).
        self.shared = Arc::new(Mutex::new(fresh_shared(self.load)));
        self.status = TranslateStatus::default();
    }

    /// Translation off, what needs no SteamVR (`update` hides the overlays then): the reading thread told to stop and left to end
    /// by itself, the recording ended, and the status the page shows. Never waits on the reading thread, nor on the
    /// translator's (batch 1205): the built-in model, let go once the thread ends, is said as last seen until its watch is free.
    fn turn_off(&mut self) -> TranslateStatus {
        self.end_record("translation turned off"); // i18n: not shown (a recording's mark)
        self.follow = WorldFollow::Unknown;
        self.held_since = None;
        if self.thread.is_some() {
            self.stop_thread();
        }
        self.retired.reap();
        // The model is let go once the thread ends (within a look and a decoder step): the page sees it go (batch 1203).
        if let Some(seen) = self.model.try_now(ROLE) {
            self.model_seen = seen;
        }
        TranslateStatus { model: self.model_seen.clone(), ending: !self.retired.0.is_empty(), ..Default::default() }
    }

    /// Whether the reader turned off last is still finishing: its thread in a look, or its model not let go yet (batch 1208:
    /// Off then On at once started a second reader, and a second model of about 1 GB, beside the first). See [`last_reader_waits`].
    fn last_still_ending(&mut self, now: Instant) -> bool {
        self.retired.reap();
        if let Some(seen) = self.model.try_now(ROLE) {
            self.model_seen = seen;
        }
        let holds = self.model_seen.as_ref().is_some_and(|m| m.held != crate::state::ModelHeld::Released);
        last_reader_waits(!self.retired.0.is_empty(), holds, &mut self.ending_since, now)
    }

    /// The scene's quads onto the pooled overlays: a line keeps its overlay while it shows.
    fn place(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, scene: &Scene) {
        let wanted: Vec<_> = scene.quads.iter().take(MOST_WORLD_SHOWN).collect();
        // Lines no longer wanted fade out.
        for slot in &mut self.slots {
            if slot.track.is_some_and(|t| !wanted.iter().any(|q| q.track == t)) {
                slot.to = 0.0;
                if slot.world_source {
                    slot.alpha = slot.alpha.min(f32::MIN_POSITIVE);
                }
            }
        }
        for q in wanted {
            let at = self.slots.iter().position(|s| s.track == Some(q.track)).or_else(|| self.slots.iter().position(|s| s.to == 0.0 && s.alpha <= 0.0)).or_else(|| {
                (self.slots.len() < MOST_WORLD_SHOWN).then_some(()).and_then(|()| {
                    let i = self.slots.len();
                    // SteamVR's slots all taken (`overlay::slots`): no line for now, asked again on the next one (a 0 kept here was a line lost for good).
                    let handle = super::slots::create(overlay, &format!("{}.translate.{i}", super::KEY), "Orbiters translation").ok()?; // i18n: not shown (a name for SteamVR)
                    // Straight alpha (paint.rs says why): the flag stays off.
                    let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, false);
                    let _ = overlay.set_sort_order(handle, SORT_ORDER);
                    self.slots.push(Slot { handle, world_source: false, track: None, picture: None, pose: q.pose, width: q.width, alpha: 0.0, to: 0.0, visible: false, outside: false, peeked: None, glide: None });
                    Some(i)
                })
            });
            let Some(i) = at else { continue };
            let slot = &mut self.slots[i];
            if slot.handle == 0 {
                // Given back when its last line went: made again under its key, or no line here for now (asked again next time).
                let Ok(handle) = super::slots::create(overlay, &format!("{}.translate.{i}", super::KEY), "Orbiters translation") else { continue }; // i18n: not shown (a name for SteamVR)
                let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, false);
                let _ = overlay.set_sort_order(handle, SORT_ORDER);
                *slot = Slot { handle, world_source: false, track: None, picture: None, pose: q.pose, width: q.width, alpha: 0.0, to: 0.0, visible: false, outside: false, peeked: None, glide: None };
            }
            let new_line = slot.track != Some(q.track);
            if new_line || !slot.picture.as_ref().is_some_and(|p| Arc::ptr_eq(p, &q.picture)) {
                let p = &q.picture;
                presenter.show_part(overlay, slot.handle, &p.rgba, p.width, p.height, [0, 0, p.width, p.height]);
                slot.picture = Some(p.clone());
            }
            if new_line {
                slot.alpha = 0.0;
            }
            slot.world_source = q.world_source;
            slot.track = Some(q.track);
            slot.to = 1.0;
            if new_line || slot.pose != q.pose || slot.width != q.width {
                // A line already shown, found a little elsewhere, goes there at a bounded rate (from where it is shown now).
                let now = Instant::now();
                let from = slot.shown_pose(now);
                slot.glide = if new_line || !slot.visible { None } else { glide_seconds(&from, &q.pose).map(|s| (from, now, s)) };
                slot.pose = q.pose;
                slot.width = q.width;
                let _ = overlay.set_width_in_meters(slot.handle, q.width);
                let _ = overlay.set_transform_absolute(slot.handle, &matrix(&self.motion.shown(&slot.shown_pose(now))));
            }
        }
    }

    /// A recording asked for (its flag, looked for every second) begins; one under way records this turn, and ends after
    /// [`RECORD_FOR`].
    fn record_turn(&mut self, now: Instant, poses: &[vr::Pose], cx: &Cx, follow: WorldFollow) {
        use orbiters_translate::replay::Record;
        if self.record.is_none() && self.record_checked.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1)) {
            self.record_checked = Some(now);
            let flag = orbiters_core::paths::logs_dir().join(RECORD_FLAG);
            if let Some(marker) = record_marker::claim(&flag) {
                let name = format!("translation-record-{}.jsonl", orbiters_core::now_utc_iso().replace([':', '.'], "-"));
                let path = orbiters_core::paths::logs_dir().join(&name);
                match std::fs::File::create(&path) {
                    Ok(file) => {
                        note(&format!("recording how translations follow the world for {} s to {name}", RECORD_FOR.as_secs())); // i18n: not shown (a log's line)
                        let mut r = SessionRecord {
                            #[cfg(feature = "sandbox-eye-recording")]
                            eye_window: Arc::new(now + RECORD_FOR),
                            file: std::io::BufWriter::new(file), began: now, flag, marker, placed: Default::default() };
                        r.write(&Record::Start { t: 0.0, player_height: self.motion.player_height, steps: self.turn_in_steps, desktop: false });
                        #[cfg(feature = "sandbox-eye-recording")]
                        { self.shared.locked().eye_window = Arc::downgrade(&r.eye_window); }
                        self.record = Some(r);
                    }
                    Err(e) => {
                        note(&format!("the recording could not be made: {e}")); // i18n: not shown (a log's line)
                        marker.finish(&flag);
                    }
                }
            }
        }
        let Some(r) = self.record.as_mut() else { return };
        for (at, name, value) in cx.locomotion.iter() {
            let t = r.t(*at);
            r.write(&Record::Osc { t, n: name.clone(), v: *value });
        }
        let t = r.t(now);
        if poses[0].pose_is_valid {
            let sticks = cx.sticks.unwrap_or_default();
            let walk = sticks[cx.walk_hand.min(1)];
            let turn = sticks[1 - cx.walk_hand.min(1)][0];
            r.write(&Record::Turn { t, head: m34(&poses[0].device_to_absolute), walk, turn, menu: cx.dashboard, grip: false });
        }
        r.write(&Record::Mapped { t, to_tracking: self.motion.to_tracking, follow: follow_name(follow).into() });
        r.write(&Record::Shown { t, display: self.motion.display, lag: self.motion.display_lag() });
        if now.duration_since(r.began) >= RECORD_FOR {
            self.end_record("end"); // i18n: not shown (a recording's mark)
        }
    }

    /// Each translation placed or moved since the last turn, into the recording.
    fn record_placed(&mut self, now: Instant) {
        let Some(r) = self.record.as_mut() else { return };
        let t = r.t(now);
        for slot in self.slots.iter().filter(|s| s.visible) {
            let Some(track) = slot.track else { continue };
            if r.placed.get(&track) != Some(&(slot.pose, slot.width)) {
                r.placed.insert(track, (slot.pose, slot.width));
                r.write(&orbiters_translate::replay::Record::Placed { t, track, pose: slot.pose, width: slot.width });
            }
        }
    }

    fn end_record(&mut self, why: &str) {
        use std::io::Write as _;
        if let Some(mut r) = self.record.take() {
            let t = r.t(Instant::now());
            r.write(&orbiters_translate::replay::Record::Mark { t, text: why.into() });
            let _ = r.file.flush();
            r.marker.finish(&r.flag);
            note(&format!("the recording ended ({why})")); // i18n: not shown (a log's line)
        }
    }

    /// Each decision of the fused anchor as it is taken: a new reference (the anchor dropped anew), a world that moved by itself,
    /// a correction too large to ease (shown at once), with what it was decided on.
    fn log_anchor_decisions(&mut self) {
        let check = &self.motion.scale_check;
        if check.changes != self.scale_logged {
            self.scale_logged = check.changes;
            let (vrchat, theirs) = check.last.unzip();
            let verdict = if check.doubted {
                "the anchor's distances keep disagreeing with VRChat's log: following the distances" // i18n: not shown (a log's line)
            } else {
                "VRChat's logged scale followed again" // i18n: not shown (a log's line)
            };
            note(&format!("world scale: {verdict}; VRChat's log {vrchat:?}, the distances' {theirs:?}, now {:.3}", self.motion.world_scale())); // i18n: not shown (a log's line)
        }
        let f = &self.motion.fused;
        let (references, movers, fix) = self.fused_logged;
        let snapped = f.last_fix != fix && (f.last_fix.0.abs() > orbiters_translate::fuse::SNAP_RAD || f.last_fix.1 > orbiters_translate::fuse::SNAP_M);
        if f.references == references && f.movers == movers && !snapped {
            self.fused_logged.2 = f.last_fix;
            return;
        }
        let what = if f.movers != movers {
            "the world moved by itself (readings far beyond their noise three times running), the estimate follows the anchor" // i18n: not shown (a log's line)
        } else if f.references != references {
            "the anchor was dropped anew, its first reading is its own reference" // i18n: not shown (a log's line)
        } else {
            "a correction too large to ease is shown at once" // i18n: not shown (a log's line)
        };
        note(&format!(
            "world following: {what}; correction {:.2} deg {:.0} mm, references {}, movers {}, readings used {}, scale {:.3} (VRChat's {:?}, from distances {:?}), readings' head {:.0} ms after they came, head turned {:.1} rad", // i18n: not shown (a log's line)
            f.last_fix.0.to_degrees(),
            1000.0 * f.last_fix.1,
            f.references,
            f.movers,
            self.motion.anchor.used,
            self.motion.world_scale(),
            self.motion.vrchat_scale,
            f.range.k.map(|k| 1.0 / k),
            1000.0 * self.motion.anchor.lead,
            self.motion.anchor.lead_turned,
        ));
        self.fused_logged = (f.references, f.movers, f.last_fix);
    }

    /// Every ten seconds while the sticks moved the player: how, for translate.log.
    fn log_motion(&mut self) {
        self.log_anchor_decisions();
        let due = self.motion_logged.is_none_or(|t| t.elapsed() >= Duration::from_secs(10));
        if !due {
            return;
        }
        let moved = self.motion.total;
        if self.motion_logged.is_some() && (moved[0] > 0.0 || moved[1] > 0.0 || self.osc_count > 0) {
            note(&format!(
                "sticks moved the player {:.1} m and {:.0} degrees in all; {} OSC speeds in 10 s, last {:?}; world scale {:.2} (VRChat's {:?}, from distances {:?}), walking speed x{:.2}, turning speed x{:.2}, turning in steps {}; anchor scale {:?} learnt {}, readings' head {:.0} ms after they came (head turned {:.1} rad to learn it), {} readings used; fused {} on {} references, {} movers, largest correction {:.2} deg {:.0} mm", // i18n: not shown (a log's line)
                moved[0],
                moved[1].to_degrees(),
                self.osc_count,
                self.motion.osc.velocity.map(|(v, _)| v),
                self.motion.world_scale(),
                self.motion.vrchat_scale,
                self.motion.fused.range.k.map(|k| 1.0 / k),
                self.motion.gain,
                self.motion.turn_gain,
                self.turn_in_steps,
                self.motion.anchor.scale,
                self.motion.anchor.learnt,
                1000.0 * self.motion.anchor.lead,
                self.motion.anchor.lead_turned,
                self.motion.anchor.used,
                self.motion.fused.updates,
                self.motion.fused.references,
                self.motion.fused.movers,
                self.motion.fused.most_fix.0.to_degrees(),
                1000.0 * self.motion.fused.most_fix.1
            ));
            self.motion.fused.most_fix = (0.0, 0.0);
        }
        self.osc_count = 0;
        self.motion_logged = Some(Instant::now());
    }

    /// A line faded out and not wanted any more gives its overlay back to SteamVR (its 128 slots are shared by every overlay app,
    /// main's camera round 5): made again under the same key when a line needs it. One faded out by the pane keeps it.
    fn animate(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, dt: f32) {
        let step = dt / FADE.as_secs_f32();
        for slot in &mut self.slots {
            // Outside the pane: faded out, its line kept.
            let to = if slot.outside { 0.0 } else { slot.to };
            if slot.peeked.is_some() || slot.alpha == to && slot.visible == (to > 0.0) {
                continue;
            }
            slot.alpha = if to > slot.alpha { (slot.alpha + step).min(to) } else { (slot.alpha - step).max(to) };
            let _ = overlay.set_alpha(slot.handle, slot.alpha);
            if slot.alpha > 0.0 && !slot.visible {
                let _ = overlay.show(slot.handle);
                slot.visible = true;
            } else if slot.alpha <= 0.0 && slot.visible {
                let _ = overlay.hide(slot.handle);
                slot.visible = false;
                if slot.to <= 0.0 {
                    slot.track = None;
                    let _ = overlay.destroy(slot.handle);
                    presenter.forget(slot.handle);
                    slot.handle = 0;
                    slot.picture = None;
                }
            }
        }
    }

    /// The camera's translations over its screen (`panel`: its outline, standing space): one overlay a few millimetres before it, its picture
    /// shown when it changed, slid as the camera's picture slid since it was read (`shift`, [`super::camera_shift::crop`]: only the part
    /// still over the screen shows). Returns whether it shows.
    fn show_camera(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, panel: &Pane, flat: &Flat, shift: [f32; 2]) -> bool {
        if self.camera_overlay.is_none() {
            let Ok(handle) = super::slots::create(overlay, &format!("{}.translate.camera", super::KEY), "Orbiters translation on VRChat's camera") else { return false }; // i18n: not shown (a name for SteamVR)
            let _ = overlay.set_flag(handle, overlay_flag::IS_PREMULTIPLIED, false);
            let _ = overlay.set_sort_order(handle, SORT_ORDER);
            self.camera_overlay = Some(CameraOverlay { handle, drawn: None, visible: false });
        }
        let Some(c) = self.camera_overlay.as_mut() else { return false };
        let mut pose = panel.pose;
        let (bounds, mid) = super::camera_shift::crop(shift);
        let lift = orbiters_translate::geometry::scale(orbiters_translate::geometry::axis(&pose, 2), CAMERA_LIFT_M);
        let right = orbiters_translate::geometry::scale(orbiters_translate::geometry::axis(&pose, 0), mid[0] * panel.size[0]);
        let up = orbiters_translate::geometry::scale(orbiters_translate::geometry::axis(&pose, 1), mid[1] * panel.size[1]);
        for (k, row) in pose.iter_mut().enumerate() {
            row[3] += lift[k] + right[k] + up[k];
        }
        let _ = overlay.set_texture_bounds(c.handle, bounds[0], bounds[1], bounds[2], bounds[3]);
        let _ = overlay.set_width_in_meters(c.handle, panel.size[0] * (bounds[2] - bounds[0]));
        let _ = overlay.set_transform_absolute(c.handle, &matrix(&pose));
        if c.drawn != Some(flat.no) {
            presenter.show(overlay, c.handle, &flat.rgba, flat.size[0], flat.size[1]);
            c.drawn = Some(flat.no);
        }
        if !c.visible {
            let _ = overlay.show(c.handle);
            c.visible = true;
        }
        true
    }

    fn hide_camera(&mut self, overlay: &vr::Overlay) {
        if let Some(c) = self.camera_overlay.as_mut().filter(|c| c.visible) {
            let _ = overlay.hide(c.handle);
            c.visible = false;
        }
    }

    fn fade_all(&mut self, overlay: &vr::Overlay, presenter: &mut Presenter, dt: f32) {
        for slot in &mut self.slots {
            slot.peeked = None;
            slot.to = 0.0;
        }
        self.animate(overlay, presenter, dt.max(FADE.as_secs_f32()));
    }

    fn report(&mut self, backend: &Ctl, mut status: TranslateStatus) {
        self.stage.stamp(&mut status);
        let due = self.status_sent.as_ref().is_none_or(|(at, last)| *last != status && at.elapsed() >= Duration::from_millis(500));
        if due {
            backend.translate_status(status.clone());
            self.status_sent = Some((Instant::now(), status));
        }
    }

    /// At teardown, before SteamVR's client goes: the thread ends (its mirror streams released) and the overlays go.
    pub fn destroy(&mut self, overlay: &vr::Overlay) {
        self.stop.store(true, Ordering::Relaxed);
        stop_downloads();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.retired.join_all();
        for slot in self.slots.drain(..).filter(|s| s.handle != 0) {
            let _ = overlay.destroy(slot.handle);
        }
        if let Some(c) = self.camera_overlay.take() {
            let _ = overlay.destroy(c.handle);
        }
        self.screen.destroy(overlay);
    }

    /// The reading thread runs (translation is on).
    /// Translations shown move with the world (the sticks) or a correction: the overlay's turns keep to the display's vsyncs
    /// meanwhile (batch 1227: a turn's transform shown a vsync late, or not, at random, was a frame's turn of wobble).
    pub fn world_moving(&self) -> bool {
        self.moving
    }

    /// What this estimate learnt of the avatar (its turning centre and speed) and of the headset (its lead) is kept, and taken up
    /// again when another avatar is worn (batch 1227: it was learnt again from nothing at every start, its centre never kept).
    fn keep_learnt(&mut self, now: Instant) {
        use orbiters_translate::learnt;
        #[cfg(not(test))]
        {
            static KEPT_AT: std::sync::Once = std::sync::Once::new();
            KEPT_AT.call_once(|| learnt::shared_at(orbiters_core::paths::config_dir().join("translate-learnt.json")));
        }
        let key = learnt::avatar_key(self.motion.osc.eye_height);
        if self.learnt_key.as_deref() != Some(key.as_str()) {
            if let Some(old) = self.learnt_key.take() {
                learnt::shared_put(&old, self.motion.learnt());
            }
            let kept = learnt::shared_get(&key);
            self.motion.adopt(&kept);
            note(&format!("world following: avatar {key}, kept centre {:?} ({} pairs), turn x{:?}, lead {:?} ms", kept.pivot, kept.pivot_pairs, kept.turn_gain, kept.lead_s.map(|l| 1000.0 * l))); // i18n: not shown (a log's line)
            self.learnt_key = Some(key);
            self.learnt_kept = Some(now);
        } else if self.learnt_kept.is_none_or(|t| now.duration_since(t) > Duration::from_secs(10)) {
            learnt::shared_put(&key, self.motion.learnt());
            self.learnt_kept = Some(now);
        }
    }

    /// VRChat's picture's age in translate.log when it changes by more than a vsync (not each turn).
    fn log_lag(&mut self, now: Instant, inputs: Option<orbiters_translate::vrchat_frames::Inputs>) {
        let Some(i) = inputs else { return };
        let changed = self.lag_logged.is_none_or(|(lag, at)| (lag - i.shown_next).abs() > 0.012 && now.duration_since(at) > Duration::from_secs(5));
        if changed {
            note(&format!("VRChat's picture shows the sticks {:.0} ms late (its newest input {:.0} ms ago); turn centre {:?}", 1000.0 * i.shown_next, 1000.0 * i.newest, self.motion.pivot.learnt())); // i18n: not shown (a log's line)
            self.lag_logged = Some((i.shown_next, now));
        }
    }

    pub fn running(&self) -> bool {
        self.thread.is_some()
    }

    /// What the stall log says it was doing.
    pub fn doing(&self) -> String {
        format!("translate: {} overlays", self.slots.iter().filter(|s| s.visible).count()) // i18n: not shown (a log's line)
    }
}

/// A line in `translate.log` beside the app's other logs: how reading goes (never what was read).
pub(crate) fn note(line: &str) {
    super::vr_log::append("translate.log", Some(super::vr_log::ROTATE_AT), format!("{} {line}\n", orbiters_core::now_utc_iso()));
}

/// The shared state a new reading thread starts with: nothing of the last one's but VRChat's frame load (the turn
/// measures it every two seconds and the thread paces itself by it).
fn fresh_shared(load: FrameLoad) -> Shared {
    Shared { load, status: TranslateStatus { state: TranslateState::Starting, ..Default::default() }, ..Default::default() }
}

/// The longest On waits for the reader turned off last to finish ([`TranslateHost::last_still_ending`]): a look and a decoder
/// step take well under a second, a model still loading 2-4 s.
pub(crate) const ENDING_WAIT_MOST: Duration = Duration::from_secs(20);

/// Whether On waits for the reader turned off last (the VR overlay's and the desktop's alike, batch 1208): always while its
/// thread runs, as that thread may own a model of about 1 GB and a second reader would load another beside it (the page says
/// "Stopping" meanwhile). Once it has ended, its model's watch may still say held: waited for [`ENDING_WAIT_MOST`] at most from
/// then (a watch that never says let go does not keep translation off for good), `since` keeping when that wait began.
pub(crate) fn last_reader_waits(alive: bool, holds: bool, since: &mut Option<Instant>, now: Instant) -> bool {
    if alive {
        *since = None;
        return true;
    }
    if !holds {
        *since = None;
        return false;
    }
    now.duration_since(*since.get_or_insert(now)) < ENDING_WAIT_MOST
}

/// Reading threads turned off and not yet joined.
#[derive(Default)]
struct Retired(Vec<std::thread::JoinHandle<()>>);

impl Retired {
    fn push(&mut self, thread: std::thread::JoinHandle<()>) {
        self.0.push(thread);
    }

    /// Joins those that ended (never waits).
    fn reap(&mut self) {
        let (done, running): (Vec<_>, Vec<_>) = std::mem::take(&mut self.0).into_iter().partition(|t| t.is_finished());
        for t in done {
            let _ = t.join();
        }
        self.0 = running;
    }

    /// Waits for every one of them (teardown).
    fn join_all(&mut self) {
        for t in self.0.drain(..) {
            let _ = t.join();
        }
    }
}

fn set_status(shared: &Mutex<Shared>, state: TranslateState) {
    let mut s = shared.locked();
    // Each change of kind goes to translate.log (a download's progress only once): batch 1207's near17d run never said
    // "reading started" and left no trace of why (a download, a reader that could not start, no headset view).
    if std::mem::discriminant(&s.status.state) != std::mem::discriminant(&state) {
        note(&format!("state: {state:?}")); // i18n: not shown (a log's line)
    }
    s.status.state = state;
}

/// Lowers this thread's priority: reading text must never take time from VRChat.
pub(crate) fn lower_priority() {
    #[cfg(windows)]
    // SAFETY: the calling thread's own pseudo handle.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// The translator the settings ask for, with what Settings says of it.
/// `window`: for the desktop's translation, which reads VRChat's window and has an agreement of its own for Orbiters (verify-r15 B7).
pub(crate) fn translator(settings: &TranslateSettings, backend_lan: &mut LanFound, window: bool) -> Result<Box<dyn Translator>, TranslateState> {
    backend_lan.builtin = None;
    match settings.provider {
        TranslateProvider::Orbiters => {
            if !(if window { settings.orbiters_agreed_window } else { settings.orbiters_agreed }) {
                return Err(TranslateState::NeedsAgreement);
            }
            let remote = REMOTE.locked().clone().ok_or(TranslateState::Problem { key: orbiters_i18n::mark("Orbiters - N4N0's service is not reachable.").into(), detail: None })?;
            Ok(Box::new(provider::Remote(move |batch: &provider::Batch| remote(batch))))
        }
        TranslateProvider::Address => {
            if settings.server.trim().is_empty() {
                return Err(TranslateState::NeedsAddress);
            }
            let base = provider::normalise_base(&settings.server);
            let models = provider::list_models(&base).map_err(|f| failure_state(&f))?;
            backend_lan.found = Some((base.clone(), models.clone()));
            let model = if settings.model.is_empty() || !models.contains(&settings.model) { provider::pick_model(&models) } else { Some(settings.model.clone()) };
            let model = model.ok_or(TranslateState::Problem { key: orbiters_i18n::mark("The AI server has no model loaded.").into(), detail: None })?;
            backend_lan.model = Some(model.clone());
            Ok(Box::new(provider::LanModel::new(&base, &model)))
        }
        TranslateProvider::ThisComputer => match provider::find_server() {
            Some((base, models)) => {
                backend_lan.found = Some((base.clone(), models.clone()));
                let model = if settings.model.is_empty() || !models.contains(&settings.model) { provider::pick_model(&models) } else { Some(settings.model.clone()) };
                backend_lan.model = model.clone();
                Ok(Box::new(provider::LanModel::new(&base, &model.unwrap_or_default())))
            }
            None => {
                backend_lan.found = None;
                backend_lan.model = None;
                // No AI app here: the translator built in, once downloaded (`run` downloads it meanwhile).
                if !orbiters_translate::builtin::Builtin::installed() {
                    return Err(TranslateState::NoLocalTranslator);
                }
                // Its model and a batch's scratch need about 1.5 GB: with less free it would push VRChat out of memory.
                if let Some(free_mb) = crate::perf::memory_mb().map(|m| m.1 as u32).filter(|free| *free < BUILTIN_NEEDS_MB) {
                    return Err(TranslateState::NoMemory { free_mb, needs_mb: BUILTIN_NEEDS_MB });
                }
                // Loaded on the translator's own thread (2-4 s): the screen is read meanwhile (batch 1203).
                let watch = orbiters_translate::builtin::ModelWatch::default();
                backend_lan.builtin = Some(watch.clone());
                Ok(Box::new(orbiters_translate::builtin::Lazy::new(TRANSLATOR_THREADS, watch)))
            }
        },
    }
}

#[derive(Default)]
pub(crate) struct LanFound {
    pub(crate) found: Option<(String, Vec<String>)>,
    /// The model asked.
    pub(crate) model: Option<String>,
    /// The built-in translator's model, when it is the one chosen ([`translator`]).
    pub(crate) builtin: Option<orbiters_translate::builtin::ModelWatch>,
}

/// The memory the built-in translator needs free to load and to translate, MB: its model (about 960 MB in memory) and a
/// batch's scratch (520 MB to 1 GB, given back two seconds after the last line; batch 1202 footprint).
pub(crate) const BUILTIN_NEEDS_MB: u32 = 1500;

/// What a reading thread knows of the built-in translator's model (batch 1203): where it is (its translator's watch) and
/// the process's own memory before translation was turned on, MB.
#[derive(Clone, Debug, Default)]
pub(crate) struct ModelTrack {
    pub(crate) watch: Option<orbiters_translate::builtin::ModelWatch>,
    pub(crate) before_mb: Option<f32>,
}

impl ModelTrack {
    /// What the status says of it, `role` the process's ("overlay", "orbit-desktop"); none when no built-in model was asked
    /// for, or it failed (the state says why).
    pub(crate) fn now(&self, role: &str) -> Option<crate::state::TranslateModel> {
        use crate::state::ModelHeld;
        use orbiters_translate::builtin::Held;
        let held = match self.watch.as_ref()?.now() {
            Held::None | Held::Released => ModelHeld::Released,
            Held::Loading => ModelHeld::Loading,
            Held::InMemory => ModelHeld::InMemory,
            Held::Failed(_) => return None,
        };
        Some(crate::state::TranslateModel { role: role.to_string(), before_mb: self.before_mb, held })
    }

    /// As [`Self::now`] without waiting on the translator's threads: `None` while one of them has the watch (the overlay's turn
    /// then says what it last saw, batch 1205).
    pub(crate) fn try_now(&self, role: &str) -> Option<Option<crate::state::TranslateModel>> {
        use crate::state::ModelHeld;
        use orbiters_translate::builtin::Held;
        let Some(watch) = self.watch.as_ref() else { return Some(None) };
        let held = match watch.try_now()? {
            Held::None | Held::Released => ModelHeld::Released,
            Held::Loading => ModelHeld::Loading,
            Held::InMemory => ModelHeld::InMemory,
            Held::Failed(_) => return Some(None),
        };
        Some(Some(crate::state::TranslateModel { role: role.to_string(), before_mb: self.before_mb, held }))
    }

    /// The model is actively being read into memory (the reading goes on meanwhile).
    pub(crate) fn loading(&self) -> bool {
        self.watch.as_ref().is_some_and(|w| matches!(w.now(), orbiters_translate::builtin::Held::Loading))
    }

    /// Why it could not be loaded, as the state says it.
    pub(crate) fn failed(&self) -> Option<TranslateState> {
        match self.watch.as_ref()?.now() {
            orbiters_translate::builtin::Held::Failed(why) => Some(TranslateState::Problem { key: orbiters_i18n::mark("The built-in translator could not start.").into(), detail: Some(why) }),
            _ => None,
        }
    }
}

/// This process's own memory now (Task Manager's "Memory"), MB, from the scan the footprint uses ([`crate::perf::scan`]):
/// read once when translation is turned on, to tell the model's share of what the process holds afterwards.
pub(crate) fn own_memory_mb() -> Option<f32> {
    let me = std::process::id();
    crate::perf::scan().into_iter().find(|p| p.pid == me).map(|p| p.private_working as f32 / 1048576.0)
}

/// The first line a look found, a few words of it, for the On button (shown on this computer only, never logged).
pub(crate) fn first_line(core: &Core) -> Option<String> {
    let text = core.tracker.tracks.iter().min_by_key(|t| t.id)?.text.trim().to_string();
    if text.is_empty() {
        return None;
    }
    Some(if text.chars().count() > 40 { format!("{}…", text.chars().take(39).collect::<String>()) } else { text })
}

/// How long the state shown has lasted, for [`TranslateStatus::state_s`]: the kind of state, and when it began.
#[derive(Default)]
pub(crate) struct StageClock(Option<(std::mem::Discriminant<TranslateState>, Instant)>);

impl StageClock {
    pub(crate) fn stamp(&mut self, status: &mut TranslateStatus) {
        let kind = std::mem::discriminant(&status.state);
        if status.state == TranslateState::Off {
            self.0 = None;
            status.state_s = 0;
            return;
        }
        let since = match self.0 {
            Some((k, at)) if k == kind => at,
            _ => {
                self.0 = Some((kind, Instant::now()));
                Instant::now()
            }
        };
        status.state_s = since.elapsed().as_secs() as u32;
    }
}

/// The state a look leaves, from the translator's state (`None`: ready), the built-in model's, and what the core does.
pub(crate) fn look_state(translator_state: &Option<TranslateState>, model: &ModelTrack, _warm: bool, activity: &Activity) -> TranslateState {
    if let Some(state) = model.failed() {
        return state;
    }
    match (translator_state, activity) {
        (Some(state), _) => state.clone(),
        (None, Activity::Failed(f)) => failure_state(f),
        (None, _) if model.loading() => TranslateState::LoadingTranslator,
        (None, Activity::Translating(n)) => TranslateState::Translating(*n as u32),
        (None, Activity::Waking) => TranslateState::Waking,
        (None, Activity::Looking) => TranslateState::Looking,
    }
}

/// How the overlay reaches Orbiters' translation service (through the desktop service, which holds the account's
/// credential): set once the overlay connected.
pub type RemoteFn = Arc<dyn Fn(&provider::Batch) -> Result<Vec<String>, Failure> + Send + Sync>;
pub static REMOTE: Mutex<Option<RemoteFn>> = Mutex::new(None);

pub(crate) fn failure_state(f: &Failure) -> TranslateState {
    use orbiters_i18n::mark;
    let (key, detail) = match f {
        Failure::Unreachable(d) => (mark("The AI server does not answer."), Some(d.clone())),
        Failure::BadAnswer(d) => (mark("The translator gave an answer that could not be used."), Some(d.clone())),
        Failure::Quota => (mark("Today's Orbiters translations are used up. They come back tomorrow."), None),
        Failure::Busy => (mark("Orbiters is busy: translations wait a moment."), None),
        Failure::SignedOut => (mark("Sign in to Orbiters to translate with Orbiters."), None),
        Failure::NotInstalled => (mark("The built-in translator is not downloaded yet."), None),
    };
    TranslateState::Problem { key: key.into(), detail }
}

/// The reading thread.
#[cfg(windows)]
fn run(shared: &Mutex<Shared>, stop: &AtomicBool, from: (Option<vr::compositor::MirrorSource>, Option<u32>)) {
    use orbiters_openvr::mirror::EyeReader;
    lower_priority();
    note(&format!("reading thread: starting (headset view {}, models missing {})", if from.0.is_some() { "found" } else { "none" }, orbiters_translate::models::missing().len())); // i18n: not shown (a log's line)
    // The process's memory before anything of translation is in it: the model's share is told from it (batch 1203).
    shared.locked().model.before_mb = own_memory_mb();
    // The models first (a download the first time).
    if !orbiters_translate::models::missing().is_empty() {
        set_status(shared, TranslateState::Downloading { done: 0, total: orbiters_translate::models::missing_bytes() });
        let result = orbiters_translate::models::install(stop, &mut |done, total| set_status(shared, TranslateState::Downloading { done, total }));
        if let Err(e) = result {
            if !stop.load(Ordering::Relaxed) {
                set_status(shared, TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not be downloaded.").into(), detail: Some(e.to_string()) });
            }
            return;
        }
    }
    set_status(shared, TranslateState::Starting);
    let engine = match orbiters_translate::pipeline::Engine::load(2) {
        Ok(e) => e,
        Err(e) => {
            set_status(shared, TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not start.").into(), detail: Some(e.to_string()) });
            return;
        }
    };
    let Some(source) = from.0 else {
        set_status(shared, TranslateState::Problem { key: orbiters_i18n::mark("SteamVR does not show the headset's view.").into(), detail: None });
        return;
    };
    let reader = match EyeReader::new(from.1) {
        Ok(r) => r,
        Err(e) => {
            set_status(shared, TranslateState::Problem { key: orbiters_i18n::mark("SteamVR does not show the headset's view.").into(), detail: Some(e) });
            return;
        }
    };
    let (settings, target) = loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if let Some(s) = shared.locked().settings.clone() {
            break s;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let reader_of = |s: &TranslateSettings, target: &str| Reader { target: target.to_string(), reads: if s.keep_english { vec!["en".to_string()] } else { vec![] } };
    let mut lan = LanFound::default();
    let (mut core, mut translator_state) = match translator(&settings, &mut lan, false) {
        Ok(t) => (Core::new(Some(engine), t, reader_of(&settings, &target)), None),
        Err(state) => (Core::new(Some(engine), Box::new(Nobody), reader_of(&settings, &target)), Some(state)),
    };
    {
        let mut s = shared.locked();
        s.model.watch = lan.builtin.clone();
        // Reading starts now, the built-in model loading meanwhile on the translator's thread.
        s.status.state = look_state(&translator_state, &s.model, false, &Activity::Looking);
    }
    let started = Instant::now();
    core.clock = started;
    core.log_text = cfg!(debug_assertions) && std::env::var_os("ORBITERS_TRANSLATE_LOG_TEXT").is_some();
    // The VR sandbox's test turns (it sets both, and its logs folder is never the person's own: sandbox.py's app
    // action) name what each shown line read, so films can be checked against the log. A person's run sets neither.
    core.log_shown_text = ["ORBITERS_VR_SANDBOX_ROOT", "ORBITERS_SANDBOX_LOGS"].iter().all(|v| std::env::var_os(v).is_some_and(|s| !s.is_empty()));
    core.tracker.hold_anchors = cfg!(debug_assertions) && std::env::var_os("ORBITERS_TRANSLATE_NO_MOTION").is_some();
    // Development builds measuring the translator itself on texts seen before: `ORBITERS_TRANSLATE_NO_CACHE`.
    core.no_cache = cfg!(debug_assertions) && std::env::var_os("ORBITERS_TRANSLATE_NO_CACHE").is_some();
    if !core.no_cache {
        core.keep_cache(kept_translations());
    }
    // The translations arriving while a look is read show at once: the reading thread takes the text reader out of the
    // core for the read, and this thread shows what the translator gave meanwhile, every 30 ms.
    let core = Mutex::new(core);
    let done = AtomicBool::new(false);
    // What a flat picture's translations are composed over, while one is read (VRChat's camera's, the held screen's).
    let flat_base: Mutex<Option<FlatBase>> = Mutex::new(None);
    std::thread::scope(|scope| {
        std::thread::Builder::new().name("translate show".into()).spawn_scoped(scope, || { // i18n: not shown (a thread's name)
            lower_priority();
            while !done.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed) {
                let (head, paused) = {
                    let s = shared.locked();
                    (s.heads.back().map(|(_, h)| *h), s.paused)
                };
                if paused || head.is_none() {
                    std::thread::sleep(Duration::from_millis(120));
                    continue;
                }
                let in_flight = {
                    let mut c = core.locked();
                    let active = c.has_in_flight();
                    if active || !c.warm() {
                        let head = head.unwrap();
                        let gaze = (orbiters_translate::geometry::origin(&head), orbiters_translate::geometry::scale(orbiters_translate::geometry::axis(&head, 2), -1.0));
                        // The base read under the core's lock: the reader publishes a picture and its base before it lets the core go, so an
                        // answer is never composed over the picture before (batch 1207 review).
                        let base = flat_base.locked().clone();
                        // A flat picture is read looking along -Z from its middle.
                        let gaze = if base.is_some() { ([0.0; 3], [0.0, 0.0, -1.0]) } else { gaze };
                        if let Some(scene) = c.poll(started.elapsed().as_secs_f64(), gaze) {
                            match base {
                                Some(base) => {
                                    let flat = Arc::new(compose_flat(&scene, &base));
                                    let warm = c.warm();
                                    let mut s = shared.locked();
                                    s.flat = Some(flat);
                                    if matches!(s.status.state, TranslateState::LoadingTranslator | TranslateState::Translating(_) | TranslateState::Waking | TranslateState::Looking) {
                                        let state = look_state(&None, &s.model, warm, &scene.activity);
                                        s.status.state = state;
                                    }
                                }
                                None => shared.locked().scene = Some(scene),
                            }
                        }
                        take_logs(&mut c);
                    }
                    active
                };
                std::thread::sleep(Duration::from_millis(if in_flight { 30 } else { 120 }));
            }
        }).or_log("a thread could not be started");
        reading(shared, stop, &core, &flat_base, source, &reader, &settings, translator_state.take(), &mut lan, started);
        done.store(true, Ordering::Relaxed);
    });
    core.locked().save_cache(true);
}

/// Where translations are kept between sessions (a build the VR sandbox started keeps them in its logs folder:
/// a test build never writes the person's own files).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn kept_translations() -> std::path::PathBuf {
    if cfg!(debug_assertions) || std::env::var_os("ORBITERS_VR_SANDBOX_ROOT").is_some() {
        if let Some(dir) = std::env::var_os("ORBITERS_SANDBOX_LOGS").filter(|d| !d.is_empty()) {
            return std::path::PathBuf::from(dir).join("translations.jsonl");
        }
    }
    orbiters_core::paths::cache_dir().join("translations.jsonl")
}

/// The core's lines for translate.log, and the times of the lines shown for the first time.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn take_logs(core: &mut Core) {
    for line in core.log.drain(..) {
        note(&line);
    }
    let chains: Vec<_> = core.chains.drain(..).collect();
    if chains.is_empty() {
        return;
    }
    if core.log_text {
        // Development builds: each line, with the time it showed, for the sandbox's measures.
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        for c in &chains {
            note(&format!("first shown at {unix:.3}: picture at {:.3}, read +{:.0} ms, translated +{:.0} ms, shown +{:.0} ms, {:.0} degrees off the gaze{}", unix - c.shown as f64, c.read * 1000.0, c.translated * 1000.0, c.shown * 1000.0, c.off_deg, if c.known { " (known)" } else { "" })); // i18n: not shown (a log's line)
        }
    }
    CHAINS.locked().extend(chains);
}

/// The lines shown for the first time since translate.log last said how long they took.
#[cfg_attr(not(windows), allow(dead_code))]
static CHAINS: Mutex<Vec<orbiters_translate::core::Chain>> = Mutex::new(Vec::new());

/// What the lines shown for the first time took, for translate.log: from the picture they were first read in.
#[cfg_attr(not(windows), allow(dead_code))]
fn chains_line(chains: &[orbiters_translate::core::Chain]) -> Option<String> {
    if chains.is_empty() {
        return None;
    }
    let spread = |f: &dyn Fn(&orbiters_translate::core::Chain) -> f32| {
        let mut v: Vec<f32> = chains.iter().map(f).collect();
        v.sort_by(f32::total_cmp);
        (v[v.len() / 2], v[(v.len() * 9 / 10).min(v.len() - 1)], v[v.len() - 1])
    };
    let (shown, shown90, longest) = spread(&|c| c.shown);
    let (read, _, _) = spread(&|c| c.read);
    let (translated, _, _) = spread(&|c| c.translated.max(0.0));
    Some(format!(
        "{} lines shown for the first time ({} known before): picture to shown median {shown:.1} s, p90 {shown90:.1} s, longest {longest:.1} s; read {read:.1} s, translated {translated:.1} s (medians)", // i18n: not shown (a log's line)
        chains.len(),
        chains.iter().filter(|c| c.known).count()
    ))
}

/// How often to look: about as often as a look takes and a half (two threads of the text reader at below normal
/// priority, idle half the time at most), from 0.3 s to 1.5 s. Twice rarer while VRChat is really short of time (its
/// frames late for the processor or dropped, [`FrameLoad::busy`]) and while nothing changes (the last look found no
/// new line and the head kept still).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pace_for(cost: Duration, busy: bool, idle: bool) -> Duration {
    let pace = (cost * 3 / 2).clamp(Duration::from_millis(300), Duration::from_millis(1500));
    let pace = if busy { (pace * 2).clamp(Duration::from_secs(1), Duration::from_secs(3)) } else { pace };
    if idle {
        (pace * 2).min(Duration::from_millis(1500))
    } else {
        pace
    }
}

/// Adaptive pacing on top of [`pace_for`]: after consecutive unchanged static looks (`still_looks >= 1`),
/// stretches the interval up to 2.0 s (3.0 s while VRChat is short of CPU) and snaps back immediately
/// whenever the head turns or scene pixels change.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pace_for_adaptive(cost: Duration, busy: bool, idle: bool, still_looks: u32) -> Duration {
    let base = pace_for(cost, busy, idle);
    if !idle || still_looks == 0 {
        return base;
    }
    let cap = if busy { Duration::from_secs(3) } else { Duration::from_secs(2) };
    let extra = Duration::from_millis(250 * still_looks.min(6) as u64);
    (base + extra).min(cap)
}

/// Periodic safety OCR refresh even when the head and scene fingerprint stay completely static.
#[cfg(any(windows, test))]
const STATIC_SAFETY_REFRESH: Duration = Duration::from_secs(5);

#[cfg(any(windows, test))]
#[derive(Default)]
struct WorldLooks {
    retry_area: Option<[u32; 4]>,
    quiet: Option<M34>,
    zoom_next: bool,
    last_fp: Option<orbiters_translate::pipeline::SceneFingerprint>,
    last_head: Option<M34>,
    last_ocr: Option<Instant>,
    still_looks: u32,
}

#[cfg(any(windows, test))]
impl WorldLooks {
    fn zoom(&mut self, wide_peek: bool, width: u32) -> bool {
        if self.retry_area.is_some() || wide_peek || width <= ZOOM_FROM { return false; }
        let due = self.zoom_next;
        self.zoom_next = !due;
        due
    }

    fn finished(&mut self, head: M34, new_lines: bool, retry: Option<[u32; 4]>) {
        self.retry_area = retry;
        self.quiet = (!new_lines && retry.is_none()).then_some(head);
        if new_lines || retry.is_some() {
            self.still_looks = 0;
        }
    }

    /// True when the head barely moved and the coarse scene fingerprint matches the previous OCR look,
    /// allowing PaddleOCR to be skipped completely until the view changes or the periodic safety refresh fires.
    #[allow(clippy::too_many_arguments)]
    fn should_skip_ocr(
        &mut self,
        head: M34,
        fp: Option<&orbiters_translate::pipeline::SceneFingerprint>,
        has_targets: bool,
        has_focus: bool,
        zoom: bool,
        all_settled: bool,
        now: Instant,
    ) -> bool {
        if has_targets || has_focus || self.retry_area.is_some() || zoom || !all_settled {
            self.still_looks = 0;
            return false;
        }
        let (Some(fp), Some(prev_fp), Some(prev_head), Some(last_ocr)) = (fp, self.last_fp.as_ref(), self.last_head, self.last_ocr) else {
            self.still_looks = 0;
            return false;
        };
        if now.duration_since(last_ocr) >= STATIC_SAFETY_REFRESH {
            self.still_looks = 0;
            return false;
        }
        let turned = orbiters_translate::geometry::dot(orbiters_translate::geometry::axis(&prev_head, 2), orbiters_translate::geometry::axis(&head, 2))
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        let walked = orbiters_translate::geometry::norm(orbiters_translate::geometry::sub(
            orbiters_translate::geometry::origin(&prev_head),
            orbiters_translate::geometry::origin(&head),
        ));
        if turned < 1.5 && walked < 0.03 && prev_fp.similar(fp) {
            self.still_looks = self.still_looks.saturating_add(1);
            true
        } else {
            self.still_looks = 0;
            false
        }
    }

    fn record_ocr(&mut self, head: M34, fp: Option<orbiters_translate::pipeline::SceneFingerprint>, now: Instant) {
        self.last_head = Some(head);
        self.last_fp = fp;
        self.last_ocr = Some(now);
    }
}

/// The reading loop of [`run`].
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn reading(
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
    core: &Mutex<Core>,
    flat_base: &Mutex<Option<FlatBase>>,
    source: vr::compositor::MirrorSource,
    reader: &orbiters_openvr::mirror::EyeReader,
    settings: &TranslateSettings,
    translator_state: Option<TranslateState>,
    lan: &mut LanFound,
    started: Instant,
) {
    use orbiters_openvr::mirror::EyePicture;
    use orbiters_translate::geometry::{compose, EyeView, Mirror};
    use orbiters_translate::pipeline::Look;
    use orbiters_translate::place::Pair;
    let lock = || core.locked();
    let reader_of = |s: &TranslateSettings, target: &str| Reader { target: target.to_string(), reads: if s.keep_english { vec!["en".to_string()] } else { vec![] } };
    let mut translator_state = translator_state;
    let mut in_use = settings.clone();
    let mut translator_checked = Instant::now();
    // The built-in translator's download, on a thread of its own while reading goes on: bytes so far, in all, and
    // whether it ended (and how).
    let fetching: Arc<Mutex<Option<(u64, u64, Option<Result<(), String>>)>>> = Arc::default();
    let mut pictures: [EyePicture; 2] = Default::default();
    let mut cost = Duration::from_millis(250);
    let mut last_look: Option<Instant> = None;
    let mut costs: VecDeque<f32> = VecDeque::new();
    // What the last ten seconds were spent on, for translate.log: looks, and their parts (eye pictures, finding lines,
    // reading them, placing them; milliseconds).
    let (mut looks, mut skipped_looks, mut paused_turns, mut turning_turns, mut reported) = (0u32, 0u32, 0u32, 0u32, Instant::now());
    let mut parts = [0f32; 4];
    note(&format!("reading started; translator: {}", if translator_state.is_none() { "ready" } else { "none yet" })); // i18n: not shown (a log's line)
    // The eyes' size, known after a first look (Quest Pro through Virtual Desktop: 3168 x 3456); until then, whole.
    let mut whole_size = [u32::MAX / 2; 2];
    let mut world_looks = WorldLooks::default();
    let mut game_busy = false;
    // The head stopped turning (or a menu went): text just came into view, and is looked at at once.
    let mut held_back = false;
    // The world's registration the thread's lines were placed in ([`Shared::registration`]).
    let mut registration_done = 0u32;
    let mut peek_retry_logged = None;
    // VRChat's camera's picture and the held screen's, read flat (batch 1205).
    let mut flat = FlatRead::default();
    while !stop.load(Ordering::Relaxed) {
        let (paused, eyes, moved, moved_at, world, registration, anchor_error, through_peek) = {
            let s = shared.locked();
            (s.paused, s.eyes, s.moved, s.moved_at, s.world, s.registration, s.anchor_error, s.through)
        };
        if paused && registration == registration_done && through_peek == Through::World {
            paused_turns += 1;
            held_back = true;
            world_looks.still_looks = 0;
            {
                let mut c = lock();
                c.save_cache(false);
                if let Some(scene) = c.expire(started.elapsed().as_secs_f64()) {
                    take_logs(&mut c);
                    let mut s = shared.locked();
                    if s.registration == registration && s.through == Through::World {
                        s.scene = Some(scene);
                    }
                }
            }
            {
                let mut s = shared.locked();
                if !matches!(s.status.state, TranslateState::Problem { .. }) {
                    s.status.state = TranslateState::Paused;
                }
            }
            std::thread::sleep(Duration::from_millis(120));
            continue;
        }
        let (heads, shown, now_settings) = {
            let s = shared.locked();
            (s.heads.clone(), s.shown.clone(), s.settings.clone())
        };
        // The world's registration lost: no line placed before is kept (its translation is, in the cache).
        if registration != registration_done {
            world_looks = WorldLooks::default();
            registration_done = registration;
            {
                let mut c = lock();
                let snap = c.tracker.snap;
                c.forget_lines(snap);
            }
            let mut s = shared.locked();
            s.scene = None;
            s.registration_cleared = registration;
        }
        {
            let mut c = lock();
            c.tracker.away_s = away_for(world);
            c.tracker.moved = moved;
            c.tracker.anchor_error = anchor_error;
            // VRChat shows the sticks' motion a little later than they are read: a look up to 0.4 s after they moved
            // the player does not re-anchor.
            c.tracker.moving = moved_at.is_some_and(|t| t.elapsed() < Duration::from_millis(400));
            c.save_cache(false);
        }
        // Settings changed: another translator, another language.
        if let Some((s, target)) = now_settings {
            let translator_changed = s.provider != in_use.provider || s.server != in_use.server || s.model != in_use.model || s.orbiters_agreed != in_use.orbiters_agreed;
            // No AI app on this computer: the built-in translator is downloaded, once.
            if translator_state == Some(TranslateState::NoLocalTranslator) && s.provider == TranslateProvider::ThisComputer {
                let mut f = fetching.locked();
                if f.is_none() {
                    *f = Some((0, 0, None));
                    let (fetching, stop) = (fetching.clone(), stop_flag(stop));
                    std::thread::Builder::new().name("translate download".into()).spawn(move || { // i18n: not shown (a thread's name)
                        lower_priority();
                        let result = orbiters_translate::models::install_files(&orbiters_translate::builtin::FILES, &stop, &mut |done, total| {
                            if let Some(f) = fetching.locked().as_mut() {
                                (f.0, f.1) = (done, total);
                            }
                        });
                        if let Some(f) = fetching.locked().as_mut() {
                            f.2 = Some(result.map_err(|e| e.to_string()));
                        }
                    }).or_log("a thread could not be started");
                }
            }
            let downloaded = matches!(*fetching.locked(), Some((_, _, Some(Ok(())))));
            // A translator not found is looked for again now and then (LM Studio started later), and at once when the
            // built-in one arrived.
            let retry = translator_state.is_some() && (translator_checked.elapsed() > Duration::from_secs(15) || (downloaded && translator_state == Some(TranslateState::NoLocalTranslator)));
            if translator_changed || retry {
                translator_checked = Instant::now();
                match translator(&s, lan, false) {
                    Ok(t) => {
                        lock().set_translator(t);
                        translator_state = None;
                    }
                    Err(state) => {
                        lock().set_translator(Box::new(Nobody));
                        translator_state = Some(state);
                    }
                }
                shared.locked().model.watch = lan.builtin.clone();
            }
            lock().set_reader(reader_of(&s, &target));
            in_use = s;
        }
        let turning = turn_speed(&heads) > FAST_TURN;
        if reported.elapsed() >= Duration::from_secs(10) {
            let s = shared.locked().status.clone();
            let mean = if costs.is_empty() { 0.0 } else { costs.iter().sum::<f32>() / costs.len() as f32 };
            let each = parts.map(|p| p / looks.max(1) as f32);
            note(&format!(
                "{looks} looks ({skipped_looks} static-skipped) in {:.0} s (mean {mean:.0} ms: pictures {:.0}, finding {:.0}, reading {:.0}, placing {:.0}; pace {} ms), paused {paused_turns}, turning {turning_turns}; {} lines, {} shown; {:?}", // i18n: not shown (a log's line)
                reported.elapsed().as_secs_f32(),
                each[0],
                each[1],
                each[2],
                each[3],
                pace_for_adaptive(cost, game_busy, false, world_looks.still_looks).as_millis(),
                s.lines,
                s.shown,
                s.state
            ));
            if let Some(line) = chains_line(&std::mem::take(&mut *CHAINS.locked())) {
                note(&line);
            }
            (looks, skipped_looks, paused_turns, turning_turns, reported, parts) = (0, 0, 0, 0, Instant::now(), [0.0; 4]);
        }
        paused_turns += paused as u32;
        turning_turns += (turning && !paused) as u32;
        let load = shared.locked().load;
        if load.busy() != game_busy {
            game_busy = load.busy();
            note(&format!("VRChat {}: looks every {} ms", if game_busy { "short of processor time" } else { "at ease again" }, pace_for(cost, game_busy, false).as_millis())); // i18n: not shown (a log's line)
        }
        // VRChat's camera's own picture, or the held screen's: flat pictures, read their own way (batch 1205). The lines followed in the room
        // and in a flat picture have nothing to do with each other: forgotten when what is read changes kind.
        let (through_now, steady_now, pane_now, heads_standing) = {
            let s = shared.locked();
            (s.through, s.steady, s.panes.back().map(|(_, p)| *p), if s.through == Through::Screen { s.heads_standing.clone() } else { VecDeque::new() })
        };
        if through_now != Through::World {
            world_looks = WorldLooks::default();
            if flat.kind != Some(through_now) {
                lock().forget_lines(true);
                *flat_base.locked() = None;
                {
                    let mut s = shared.locked();
                    s.flat = None;
                    s.flat_stale = false;
                }
                flat = FlatRead { kind: Some(through_now), receiver: flat.receiver.take(), ..FlatRead::default() };
                note(&format!("reading {}", if through_now == Through::Camera { "VRChat's camera's picture" } else { "the held screen" })); // i18n: not shown (a log's line)
            }
            if paused {
                let mut s = shared.locked();
                if !matches!(s.status.state, TranslateState::Problem { .. }) {
                    s.status.state = TranslateState::Paused;
                }
                drop(s);
                std::thread::sleep(Duration::from_millis(120));
                continue;
            }
            let cx = FlatCx { shared, core, base: flat_base, stop, started, translator_state: &translator_state, lan, busy: game_busy };
            match through_now {
                Through::Camera => flat.camera(&cx),
                Through::Screen => flat.screen(&cx, reader, source, eyes, &heads_standing, pane_now.filter(|_| steady_now), &mut whole_size),
                Through::World => {}
            }
            continue;
        }
        if flat.kind.take().is_some() {
            lock().forget_lines(false);
            *flat_base.locked() = None;
            shared.locked().flat = None;
            flat = FlatRead::default();
        }
        // Between looks too (none while a menu is over the view, or the head turns fast): a line whose words went unread too
        // long goes now, not at the next look (batch 1213: a notice's line outlived its notice by minutes).
        let expired = {
            let mut c = lock();
            let scene = c.expire(started.elapsed().as_secs_f64());
            if scene.is_some() {
                take_logs(&mut c);
            }
            scene
        };
        if let Some(scene) = expired {
            let mut s = shared.locked();
            if s.registration == registration && s.through == Through::World {
                s.scene = Some(scene);
            }
        }
        // Nothing new last time and the head still since: a slower pace until something changes.
        let idle = match (world_looks.quiet, heads.back()) {
            (Some(then), Some((_, now))) => {
                let turned = orbiters_translate::geometry::dot(orbiters_translate::geometry::axis(&then, 2), orbiters_translate::geometry::axis(now, 2)).clamp(-1.0, 1.0).acos().to_degrees();
                let walked = orbiters_translate::geometry::norm(orbiters_translate::geometry::sub(orbiters_translate::geometry::origin(&then), orbiters_translate::geometry::origin(now)));
                turned < 4.0 && walked < 0.1
            }
            _ => false,
        };
        let pace_now = pace_for_adaptive(cost, game_busy, idle, world_looks.still_looks);
        if paused || turning {
            held_back = true;
            world_looks.still_looks = 0;
        }
        let due = held_back || last_look.is_none_or(|t| t.elapsed() >= pace_now);
        if paused || turning || !due {
            if paused {
                let mut s = shared.locked();
                if !matches!(s.status.state, TranslateState::Problem { .. }) {
                    s.status.state = TranslateState::Paused;
                }
            }
            std::thread::sleep(Duration::from_millis(if paused { 120 } else { 40 }));
            continue;
        }
        let Some((eye_to_head, raw)) = eyes else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        let through = shared.locked().through;
        let sizes = [whole_size, if pictures[1].whole.contains(&0) { whole_size } else { pictures[1].whole }];
        let areas = match through {
            Through::World => Some(orbiters_translate::pipeline::world_read_areas(sizes, world_looks.retry_area)),
            // Read flat above (the held screen, VRChat's camera).
            Through::Screen | Through::Camera => None,
        };
        let Some(areas) = areas else {
            let mut s = shared.locked();
            if !matches!(s.status.state, TranslateState::Problem { .. } | TranslateState::NeedsAgreement | TranslateState::NeedsAddress | TranslateState::NoLocalTranslator) {
                s.status.state = TranslateState::Aim { camera: through == Through::Camera };
            }
            drop(s);
            held_back = true;
            std::thread::sleep(Duration::from_millis(30));
            continue;
        };
        held_back = false;
        last_look = Some(Instant::now());
        looks += 1;
        // The middle of each eye, where things are looked at: 70 % of it each way, in the left eye that is read; the
        // right eye's part is wider, as what is near shows further to the left there.
        let now = started.elapsed().as_secs_f64();
        let (targets, focus) = heads.back().map(|(_, head)| {
            let views = [0, 1].map(|k| EyeView { eye: compose(head, &eye_to_head[k]), mirror: Mirror::whole_eye(raw[k]), size: sizes[k].map(|v| v as f32) });
            let c = lock();
            let (ids, focus) = orbiters_translate::pipeline::source_checks(&c.tracker.tracks, &shown, &views, areas, now);
            let candidates: Vec<_> = shown.iter().filter_map(|s| {
                let id = s.track?;
                if !ids.contains(&id) { return None; }
                let t = c.tracker.get(id)?;
                Some((*s,id,t.placed,t.mirror_delay_step,c.source_paint(id)?))
            }).collect();
            drop(c);
            let targets = candidates.into_iter().filter_map(|(face,id,source,delay_step,paint)| {
                let footprints = peek::footprints(&face,&paint,&views)?;
                peek::can_prove(&paint,footprints).then(|| peek::Target { id, source, delay_step, paint, footprints,
                    did_hide: Arc::default(), bounds: peek::bounds(&face,&views[0]), right_bounds: peek::bounds(&face,&views[1]) })
            }).collect::<Vec<_>>();
            let selected = shared.locked().quiet_checks.select(Instant::now(),targets.iter().map(|t|t.id));
            let targets = selected.into_iter().filter_map(|id|targets.iter().find(|t|t.id==id).cloned()).collect::<Vec<_>>();
            (targets, focus)
        }).unwrap_or_default();
        let began = Instant::now();
        let crops = [Some(areas[0]), Some(areas[1])];
        #[cfg(feature = "sandbox-eye-recording")]
        let recording_window = shared.locked().eye_window.clone();
        #[cfg(feature = "sandbox-eye-recording")]
        let evidence_dir = (!targets.is_empty() && check_record::active(&recording_window)).then(check_record::directory).flatten();
        #[cfg(feature = "sandbox-eye-recording")]
        let record = evidence_dir.as_deref().map(|dir|
            check_record::Record { dir, window: recording_window, number: started.elapsed().as_micros() as u64 });
        #[cfg(feature = "sandbox-eye-recording")]
        if let Some(log) = &record {
            let c = lock();
            for target in &targets {
                if let Some(t) = c.tracker.get(target.id) {
                    log.note(format_args!("request track {} source {:?} translated {:?} source pose {:?} crop {areas:?} interval {} last confirmed {:.3} first shown {:?} returned {} needs still {} next retry {:.3} focus and cover {:?}", // i18n: not shown (recording diagnostics)
                        t.id,t.text,c.cached(&t.text),t.placed,t.check_interval,t.last_seen,t.first_shown_at,t.returned,t.needs_still,t.retry_after,focus.map(|p|(p.track,p.cover))));
                }
            }
        }
        let mut attempted_rows = Vec::new();
        let verified = if targets.is_empty() { None } else {
            peek::capture(&targets, &mut attempted_rows, #[cfg(feature = "sandbox-eye-recording")] record.as_ref(), registration, shared, stop, source, reader, crops, &mut pictures, eye_to_head, raw)
        };
        let opened = verified.as_ref().map(|f| f.verified.clone()).unwrap_or_default();
        #[cfg(feature = "sandbox-eye-recording")]
        if let Some(log) = &record {
            log.note(format_args!("rows with eligible GPU copy attempts {attempted_rows:?}, sealed frame {:?}, independently proved {opened:?}, ordinary fallback {}", // i18n: not shown (recording diagnostics)
                verified.as_ref().map(|f| f.index), verified.is_none()));
        }
        if targets.iter().any(|t| !opened.contains(&t.id)) {
            let mut c = lock();
            let s = shared.locked();
            if s.registration != registration || s.through != Through::World || s.paused || turn_speed(&s.heads) > FAST_TURN { continue; }
            let head = s.heads.back().map(|(_, h)| *h);
            let current = s.shown.clone();
            drop(s);
            let Some(head) = head else { continue };
            let views = [0,1].map(|k| EyeView { eye: compose(&head, &eye_to_head[k]), mirror: Mirror::whole_eye(raw[k]), size: sizes[k].map(|v| v as f32) });
            for t in targets.iter().filter(|t| t.did_hide.load(Ordering::Relaxed) && !opened.contains(&t.id) && current.iter().any(|face|
                face.track == Some(t.id) && orbiters_translate::pipeline::source_checkable(&t.source, face, &views, areas))) {
                let now = started.elapsed().as_secs_f64();
                if let Some(row) = c.tracker.tracks.iter_mut().find(|row| row.id == t.id) {
                    // A hide that never reached an eligible GPU copy consumes a blink, but
                    // supplies no evidence that the mirror needs a longer delay.
                    row.failed_world_opening(now,orbiters_translate::geometry::origin(&views[0].eye),attempted_rows.contains(&t.id));
                }
            }
            if peek_retry_logged.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(5)) {
                note(&format!("proved {} of {} requested source openings; keeping the others masked", opened.len(), targets.len())); // i18n: not shown
                peek_retry_logged = Some(Instant::now());
            }
        }
        let (head, taken, mut capture_masks) = if let Some(f) = verified {
            (f.head, f.at, f.shown)
        } else {
            // An ordinary look can still read other signs. Include every label in the mask even if
            // the compositor has yet to put it back after an inconclusive peek.
            let at = Instant::now();
            let timing = source.frame_timing();
            let frame = match reader.read_pair_into(source, crops, &mut pictures) {
                Ok(frame) => frame,
                Err(e) => {
                    set_status(shared, TranslateState::Problem { key: orbiters_i18n::mark("SteamVR does not show the headset's view.").into(), detail: Some(e) });
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
            };
            let taken = at.checked_sub(EYE_AGE).unwrap_or(at);
            let s = shared.locked();
            let Some(head) = head_at(&s.heads, taken) else { continue };
            // Use the compositor's render pose whenever the copy has that frame's
            // index. Keep the standing-to-world registration at capture time.
            let head = frame.and_then(|id| timing.filter(|t| t.frame_index == id && t.hmd_pose.pose_is_valid))
                .and_then(|t| head_at(&s.heads_standing, taken).map(|p| render_head(head, p, m34(&t.hmd_pose.device_to_absolute))))
                .unwrap_or(head);
            (head, taken, s.shown.clone())
        };
        // A slot can retire or move while the mirror is copied. Protect both
        // sampled outlines, excluding only the specific, independently proved hides.
        for face in &shown {
            if face.track.is_some_and(|id| opened.contains(&id)) { continue; }
            if !capture_masks.contains(face) { capture_masks.push(*face); }
        }
        let (eyes_registered, capture_motion) = {
            let s = shared.locked();
            if s.registration != registration || s.through != Through::World || s.paused { continue; }
            let registered = s.eyes_anchor_at.is_some_and(|at| at.max(taken) - at.min(taken) <= Duration::from_secs_f64(motion::ANCHOR_TIMELINE_S));
            // near17i H10: the board in the eye was about 40 ms behind the submitted overlays.
            // Compare history with history: the verified render pose can have a prediction lead of its own.
            let previous = taken.checked_sub(Duration::from_millis(45)).and_then(|t| head_at(&s.heads, t));
            let motion = previous.zip(head_at(&s.heads, taken)).map(|(old, new)| compose(&new, &orbiters_translate::geometry::inverse(&old)));
            (registered, motion)
        };
        let pictures_ms = began.elapsed().as_secs_f32() * 1000.0;
        let views = [0, 1].map(|k| EyeView { eye: compose(&head, &eye_to_head[k]), mirror: Mirror::whole_eye(raw[k]), size: pictures[k].whole.map(|v| v as f32) });
        whole_size = pictures[0].whole;
        let sizes = [whole_size, pictures[1].whole];
        let area = orbiters_translate::pipeline::world_read_areas(sizes, world_looks.retry_area)[0];
        let pair = Pair {
            pictures: [0, 1].map(|k| orbiters_translate::ocr::Rgba { width: pictures[k].width, height: pictures[k].height, pixels: &pictures[k].rgba }),
            from: [pictures[0].from, pictures[1].from],
            views,
        };
        let gaze = (orbiters_translate::geometry::origin(&head), orbiters_translate::geometry::scale(orbiters_translate::geometry::axis(&head, 2), -1.0));
        // A large eye's area is scaled down for the detector (a Quest Pro's middle 2218 px to 960): every other look also
        // reads 960 px about where the head looks at their own scale, for small text there (tests/bench.rs,
        // smallest_readable_letters). A crop retry replaces the scheduled pass, including
        // its optional zoom. The detector keeps its usual maximum input size.
        let zoom = world_looks.zoom(!opened.is_empty(), area[2])
            .then(|| views[0].project(orbiters_translate::geometry::add(gaze.0, orbiters_translate::geometry::scale(gaze.1, 2.0))))
            .flatten()
            .map(|c| {
                let side = ZOOM_SIDE.min(area[2]).min(area[3]);
                let x = (c[0] as i64 - side as i64 / 2).clamp(area[0] as i64, (area[0] + area[2] - side) as i64) as u32;
                let y = (c[1] as i64 - side as i64 / 2).clamp(area[1] as i64, (area[1] + area[3] - side) as i64) as u32;
                [x, y, side, side]
            });
        let look = Look { pair, area, shown: &capture_masks, zoom };
        // Coarse pixel-change + head-pose gate: skip full PaddleOCR (~80-250 ms) when the head is still,
        // all tracked lines are settled, no source peek/focus/retry/zoom is requested, and the left-eye
        // scene outside our own overlays has not changed.
        let hidden_local: Vec<orbiters_translate::ocr::Polygon> = capture_masks
            .iter()
            .filter_map(|s| s.outline(&views[0]))
            .map(|p| orbiters_translate::ocr::Polygon(p.0.iter().map(|q| [q[0] - pictures[0].from[0] as f32, q[1] - pictures[0].from[1] as f32]).collect()))
            .collect();
        let fp = orbiters_translate::pipeline::SceneFingerprint::compute(look.pair.pictures[0], pictures[0].from, area, &hidden_local);
        let all_settled = lock().tracker.tracks.iter().all(|t| t.settled());
        if world_looks.should_skip_ocr(head, fp.as_ref(), !targets.is_empty(), focus.is_some(), zoom.is_some(), all_settled, Instant::now()) {
            skipped_looks += 1;
            continue;
        }
        world_looks.record_ocr(head, fp, Instant::now());
        // Read with the text reader out of the core: what the translator gives meanwhile shows.
        let engine = lock().engine.take();
        let step = match engine {
            Some(mut engine) => {
                let (settled,exposed) = {
                    let c = lock();
                    (opened.iter().filter_map(|id| c.tracker.get(*id).map(|t| (t.placed,t.key.clone()))).collect::<Vec<_>>(),
                     orbiters_translate::pipeline::exposed_spellings(&c.tracker,&look,&opened))
                };
                let focus = focus.filter(|p| p.cover.is_none_or(|id| opened.contains(&id))).map(|p| p.placed);
                #[cfg(feature = "sandbox-eye-recording")]
                { engine.record_stereo = record.as_ref().map(|_| Vec::new()); }
                let read = engine.read_known_rows(&look,&settled,focus,&exposed);
                #[cfg(feature = "sandbox-eye-recording")]
                if let Some((log, pairs)) = record.as_ref().zip(engine.record_stereo.take()) {
                    log.note(format_args!("stereo candidates (left bounds, word, confidence, right word, confidence, decision) {pairs:?}")); // i18n: not shown (recording diagnostics)
                }
                lock().engine = Some(engine);
                read
            }
            None => Err(anyhow::anyhow!("the text reader is not loaded")), // i18n: not shown (log detail)
        };
        // Turned off during the read: what it found is never asked for (verify-r15 B7).
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let now = taken.saturating_duration_since(started).as_secs_f64();
        let step = step.map(|(lines, mut timings)| {
            // A returned label has its own verified read. An ordinary crop retry
            // can admit only the original cut sources, even when it opens a whole eye.
            timings.crop_retry = world_looks.retry_area.is_some();
            timings.focused_row = focus.filter(|p| p.cover.is_none_or(|id| opened.contains(&id))).map(|p| p.track);
            timings.verified_rows = opened;
            let mut c = lock();
            if let Some(t) = timings.focused_row.and_then(|id| c.tracker.tracks.iter_mut().find(|t| t.id == id)) {
                t.attempted_focus(now);
            }
            let before = c.tracker.tracks.iter().map(|t| t.id).max().unwrap_or(0);
            c.tracker.eyes_registered = eyes_registered;
            c.tracker.capture_motion = capture_motion;
            #[cfg(feature = "sandbox-eye-recording")]
            if let Some(log) = &record {
                let left: Vec<_> = lines.complete.iter().map(|l| (&l.text,l.confidence,l.boxed.bounds())).collect();
                let stereo: Vec<_> = lines.world.iter().flatten().map(|s| (&s.text,s.confidence,s.placed.centre())).collect();
                log.note(format_args!("capture {:.3} raw left {left:?} accepted stereo {stereo:?} independently uncovered {:?}",now,timings.verified_rows)); // i18n: not shown (recording diagnostics)
            }
            let scene = c.follow(now, &look, lines, timings, gaze);
            #[cfg(feature = "sandbox-eye-recording")]
            if let Some(log) = &record {
                for target in &targets {
                    let state = c.tracker.get(target.id).map(|t| (&t.text,t.last_seen,t.first_failed_check,t.misses,t.retry_after));
                    log.note(format_args!("track {} after OCR (word, last confirmed, first blank, misses, retry) {state:?}, submitted {}",target.id,scene.quads.iter().any(|q| q.track == target.id))); // i18n: not shown (recording diagnostics)
                }
            }
            let new_lines = c.tracker.tracks.iter().any(|t| t.id > before);
            take_logs(&mut c);
            let result = (scene.timings.clone(), scene.lines, scene.activity.clone(), scene.waiting_s, new_lines, first_line(&c), c.warm());
            let mut s = shared.locked();
            if s.registration == registration && !s.paused && s.through == Through::World {
                if let Some(by) = scene.moved { s.corrections.push((by, scene.turned)); }
                s.scene = Some(scene);
            }
            result
        });
        cost = began.elapsed();
        costs.push_back(cost.as_secs_f32() * 1000.0);
        if costs.len() > 20 {
            costs.pop_front();
        }
        let mut s = shared.locked();
        match step {
            Ok((timings, lines, activity, waiting_s, new_lines, first, warm)) => {
                world_looks.finished(head, new_lines, timings.retry_area);
                s.status.looks += 1;
                if s.status.first_line.is_none() {
                    s.status.first_line = first;
                }
                let t = &timings;
                for (p, v) in parts.iter_mut().zip([pictures_ms, t.detect, t.read, t.place]) {
                    *p += v;
                }
                let fetch = fetching.locked().clone();
                s.status.state = match (&translator_state, &activity) {
                    (Some(TranslateState::NoLocalTranslator), _) if matches!(fetch, Some((_, _, None))) => {
                        let (done, total, _) = fetch.unwrap_or_default();
                        TranslateState::DownloadingTranslator { done, total }
                    }
                    (Some(TranslateState::NoLocalTranslator), _) if matches!(fetch, Some((_, _, Some(Err(_))))) => TranslateState::Problem {
                        key: orbiters_i18n::mark("The built-in translator could not be downloaded.").into(),
                        detail: fetch.and_then(|f| f.2).and_then(|r| r.err()),
                    },
                    _ => look_state(&translator_state, &s.model, warm, &activity),
                };
                s.status.lines = lines as u32;
                s.status.look_ms = Some((costs.iter().sum::<f32>() / costs.len() as f32).round() as u32);
                s.status.server = lan.found.as_ref().map(|f| f.0.clone());
                s.status.models = lan.found.as_ref().map(|f| f.1.clone()).unwrap_or_default();
                s.status.waited_s = waiting_s.map(|w| w as u32);
                s.status.small_model = lan.model.clone().filter(|m| provider::too_small(m));
            }
            Err(e) => s.status.state = TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not start.").into(), detail: Some(e.to_string()) },
        }
    }
}

/// What a reading thread reads flat with (batch 1205): VRChat's camera's picture through Spout, or the part of the eye behind the held
/// screen; whether its view moves (the camera's), and its looks.
#[cfg(windows)]
#[derive(Default)]
struct FlatRead {
    kind: Option<Through>,
    receiver: Option<orbiters_spout::Receiver>,
    connected: bool,
    since: Option<Instant>,
    last_frame: Option<Instant>,
    motion: super::orbit::desk_translate::Motion,
    /// VRChat's camera's picture followed from the one read (batch 1207: held in a hand it is never still, and its translations hid).
    follow: super::camera_shift::Tracker,
    /// When a lost picture was last looked for widely.
    searched: Option<Instant>,
    last_look: Option<Instant>,
    looks: u64,
    cost: Duration,
    /// The held screen's last text found by both eyes: how far behind the screen ([`super::translate_glass::Glass::scale`]).
    depth: Option<f32>,
    /// VRChat's camera's picture was steady at its last frame ([`super::camera_shift::Followed::steady`]).
    steady: bool,
    /// How many of the worn avatar's camera marks the last read picture showed (they are in VRChat's Spout stream while the tools are kept
    /// on the panel): logged when it changes, the proof of what a stream's viewers see (batch 1207).
    marks_in_stream: usize,
}

/// What a flat look needs of its reading thread.
#[cfg(windows)]
struct FlatCx<'a> {
    shared: &'a Mutex<Shared>,
    core: &'a Mutex<Core>,
    base: &'a Mutex<Option<FlatBase>>,
    stop: &'a AtomicBool,
    started: Instant,
    translator_state: &'a Option<TranslateState>,
    lan: &'a LanFound,
    busy: bool,
}

/// The state said while a flat picture waits (aimed, moving), unless something more important is said.
#[cfg(windows)]
fn waiting(shared: &Mutex<Shared>, state: TranslateState) {
    let mut s = shared.locked();
    if !matches!(s.status.state, TranslateState::Problem { .. } | TranslateState::NeedsAgreement | TranslateState::NeedsAddress | TranslateState::NoLocalTranslator | TranslateState::NoMemory { .. } | TranslateState::Downloading { .. } | TranslateState::Starting) {
        s.status.state = state;
    }
}

#[cfg(windows)]
impl FlatRead {
    /// VRChat's camera: its picture as it sends it, read once it is steady; its translations follow its picture as it slides (held in a hand,
    /// batch 1207), hidden only when it is lost ([`super::camera_shift`]).
    fn camera(&mut self, cx: &FlatCx) {
        use orbiters_spout::{ChannelOrder, Receiver, SpoutError};
        let since = *self.since.get_or_insert_with(Instant::now);
        let no_picture = |shared: &Mutex<Shared>| {
            let mut s = shared.locked();
            s.flat_stale = true;
            s.status.state = TranslateState::Problem { key: crate::translate_words::NO_CAMERA_PICTURE.into(), detail: Some(orbiters_n4n0_core::qr::no_camera_note(Some(true))) };
        };
        if self.receiver.is_none() {
            match Receiver::new() {
                Ok(r) => self.receiver = Some(r),
                Err(e) => {
                    set_status(cx.shared, TranslateState::Problem { key: crate::translate_words::NO_CAMERA_PICTURE.into(), detail: Some(e.to_string()) });
                    std::thread::sleep(Duration::from_secs(1));
                    return;
                }
            }
        }
        let Some(rx) = self.receiver.as_mut() else { return };
        if !self.connected && orbiters_spout::list_senders().iter().any(|n| n == VRCHAT_SENDER) {
            match rx.connect(VRCHAT_SENDER) {
                Ok(info) => {
                    self.connected = true;
                    let (w, h) = (info.width, info.height);
                    // A few one-pixel rows tell a new frame from the last (VRChat's sender counts none).
                    rx.set_probe((1..=4).map(|k| h * k / 5).filter(|&y| y < h).map(|y| [0, y, w, y + 1]).collect());
                    note(&format!("camera: reading \"{VRCHAT_SENDER}\", {w} x {h}")); // i18n: not shown (a log's line)
                }
                Err(e) => note(&format!("camera: \"{VRCHAT_SENDER}\" could not be opened: {e}")), // i18n: not shown (a log's line)
            }
        }
        if !self.connected {
            if since.elapsed() >= NO_PICTURE_AFTER {
                no_picture(cx.shared);
            }
            std::thread::sleep(Duration::from_millis(250));
            return;
        }
        let pace = pace_for(self.cost, cx.busy, false);
        // A read is due at the reader's pace, at once when nothing was read yet or the picture was lost; and only while it is steady.
        // Lost and steady again: read at once, but a read that fails is not retried at every frame (the adversarial pass's finding 4).
        let again = if self.follow.lost() { pace.min(Duration::from_millis(250)) } else { pace };
        let due = self.steady && self.last_look.is_none_or(|t| t.elapsed() >= again);
        let marked = std::cell::Cell::new(None);
        let read = rx.receive(Duration::from_millis(100), |f| {
            let size = [f.width, f.height];
            let bgra = f.order == ChannelOrder::Bgra;
            // The worn avatar's camera marks (contracts' `marks`, on while the tools are kept on the panel): left out of what is read.
            (super::camera_shift::Thumb::of(f.data, f.stride, size, bgra), size, due.then(|| {
                let mut rgba = super::translate_flat::rgba_of(f.data, f.stride, size, bgra);
                marked.set(Some(orbiters_core::contracts::marks::mask_shown(&mut rgba, size[0], size[1])));
                rgba
            }))
        });
        if let Some(n) = marked.get().filter(|&n| n != self.marks_in_stream) {
            note(&format!("camera: {n} of the avatar's camera marks in VRChat's stream picture (left out of the read)")); // i18n: not shown (a log's line)
            self.marks_in_stream = n;
        }
        let (thumb, size, picture) = match read {
            Ok(Some(r)) => r,
            Ok(None) => {
                if self.last_frame.unwrap_or(since).elapsed() >= NO_PICTURE_AFTER {
                    no_picture(cx.shared);
                }
                std::thread::sleep(Duration::from_millis(30));
                return;
            }
            Err(e) => {
                if !matches!(e, SpoutError::NotFound(_)) {
                    note(&format!("camera: reading its picture failed: {e}")); // i18n: not shown (a log's line)
                }
                rx.disconnect();
                self.connected = false;
                std::thread::sleep(Duration::from_millis(250));
                return;
            }
        };
        let now = Instant::now();
        self.last_frame = Some(now);
        let Some(thumb) = thumb else { return };
        let followed = self.follow.frame(now, thumb);
        let mut shift = followed.shift;
        if self.follow.lost() && self.searched.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(250)) {
            // A fast turn away and back: the picture read may be found again further off (and shown there in this frame).
            self.searched = Some(now);
            shift = self.follow.search_again();
        }
        let lost = self.follow.lost();
        self.steady = followed.steady;
        {
            let mut s = cx.shared.locked();
            s.flat_stale = lost;
            s.flat_shift = if lost { [0.0; 2] } else { shift.unwrap_or([0.0; 2]) };
        }
        if lost && !followed.steady {
            waiting(cx.shared, TranslateState::Aim { camera: true });
        } else if !lost {
            // Found again: what the reader says is no longer "aim".
            let mut s = cx.shared.locked();
            if matches!(s.status.state, TranslateState::Aim { camera: true }) {
                s.status.state = TranslateState::Looking;
            }
        }
        let Some(rgba) = picture.filter(|_| followed.steady) else {
            // At most about 30 pictures a second are followed: the matching is cheap, not free.
            std::thread::sleep(Duration::from_millis(25));
            return;
        };
        // Slides are measured from this frame once its read is the one shown (a read that failed leaves the last one shown, and its slide).
        if self.look(cx, Through::Camera, rgba, size, None, CAMERA_OUT, None, None) {
            self.follow.read_now();
        }
    }

    /// The held screen: what each eye sees through it, while it is glass and still (`pane`, standing space, as `heads`), laid flat. The left
    /// eye's is read; the shift between the two says where its text is ([`super::translate_glass::depth`]), and the picture is shown there.
    /// Each read starts from no line followed (batch 1206: lines kept from the last picture, read where the screen was before, were drawn on
    /// this one at their old places: "Ambition" over "Colliders" in Enzo's video).
    #[allow(clippy::too_many_arguments)]
    fn screen(
        &mut self,
        cx: &FlatCx,
        reader: &orbiters_openvr::mirror::EyeReader,
        source: vr::compositor::MirrorSource,
        eyes: Option<([M34; 2], [[f32; 4]; 2])>,
        heads: &VecDeque<(Instant, M34)>,
        pane: Option<Pane>,
        whole: &mut [u32; 2],
    ) {
        use super::translate_glass::{depth, glass_at, grey_of, Grey};
        use super::translate_screen::{SCREEN_M, SCREEN_PX, SCREEN_TINT};
        use orbiters_translate::geometry::{compose, norm, origin, sub, EyeView, Mirror};
        let (Some(pane), Some((eye_to_head, raw)), Some((_, head))) = (pane, eyes, heads.back()) else {
            // Showing what it read: its translations stand, and what was said of them too.
            if !cx.shared.locked().screen_shows {
                waiting(cx.shared, TranslateState::Aim { camera: false });
            }
            std::thread::sleep(Duration::from_millis(30));
            return;
        };
        if self.last_look.is_some_and(|t| t.elapsed() < pace_for(self.cost, cx.busy, false).max(Duration::from_millis(400))) {
            std::thread::sleep(Duration::from_millis(30));
            return;
        }
        // The eye's size, once (a few pixels read).
        if whole[0] >= u32::MAX / 4 {
            match reader.read_part(source, vr::compositor::Eye::Left, Some([0, 0, 8, 8])) {
                Ok(p) => *whole = p.whole,
                Err(e) => {
                    set_status(cx.shared, TranslateState::Problem { key: orbiters_i18n::mark("SteamVR does not show the headset's view.").into(), detail: Some(e) });
                    std::thread::sleep(Duration::from_secs(1));
                    return;
                }
            }
        }
        let size = [whole[0] as f32, whole[1] as f32];
        let view = |head: &M34, eye: usize| EyeView { eye: compose(head, &eye_to_head[eye]), mirror: Mirror::whole_eye(raw[eye]), size };
        let corners = |head: &M34, eye: usize| -> Option<[[f32; 2]; 4]> {
            let v = view(head, eye);
            let c = pane.corners();
            Some([v.project(c[0])?, v.project(c[1])?, v.project(c[2])?, v.project(c[3])?])
        };
        // Its outline in an eye and a little round it (the head moves a little while it is read).
        let area = |quad: &[[f32; 2]; 4]| -> Option<[u32; 4]> {
            let more = size[0] * 0.03;
            let (x0, y0) = (quad.iter().map(|p| p[0]).fold(f32::MAX, f32::min) - more, quad.iter().map(|p| p[1]).fold(f32::MAX, f32::min) - more);
            let (x1, y1) = (quad.iter().map(|p| p[0]).fold(f32::MIN, f32::max) + more, quad.iter().map(|p| p[1]).fold(f32::MIN, f32::max) + more);
            let (x0, y0) = (x0.clamp(0.0, size[0] - 1.0) as u32, y0.clamp(0.0, size[1] - 1.0) as u32);
            let (x1, y1) = (x1.clamp(0.0, size[0]) as u32, y1.clamp(0.0, size[1]) as u32);
            (x1 >= x0 + 48 && y1 >= y0 + 32).then_some([x0, y0, x1 - x0, y1 - y0])
        };
        let Some(left_area) = corners(head, 0).as_ref().and_then(area) else {
            waiting(cx.shared, TranslateState::Aim { camera: false });
            std::thread::sleep(Duration::from_millis(30));
            return;
        };
        let began = Instant::now();
        let read = |eye: vr::compositor::Eye, part: [u32; 4]| reader.read_part(source, eye, Some(part));
        let picture = match read(vr::compositor::Eye::Left, left_area) {
            Ok(p) => p,
            Err(e) => {
                set_status(cx.shared, TranslateState::Problem { key: orbiters_i18n::mark("SteamVR does not show the headset's view.").into(), detail: Some(e) });
                std::thread::sleep(Duration::from_secs(1));
                return;
            }
        };
        // The right eye's view through it, for where its text is (none: the picture lies where the last text was, or on the screen).
        let right_picture = corners(head, 1).as_ref().and_then(area).and_then(|part| read(vr::compositor::Eye::Right, part).ok());
        // Where the screen was in each eye when the pictures were taken.
        let taken = began.checked_sub(EYE_AGE).unwrap_or(began);
        let head_then = head_at(heads, taken).unwrap_or(*head);
        let Some(quad) = corners(&head_then, 0) else { return };
        let Some(rgba) = super::translate_flat::warp(&picture.rgba, picture.width, picture.height, picture.from, quad, SCREEN_PX, SCREEN_TINT) else { return };
        let eye_at = |eye: usize| origin(&compose(&head_then, &eye_to_head[eye]));
        let small = [SCREEN_PX[0] / 4, SCREEN_PX[1] / 4];
        let found = right_picture.zip(corners(&head_then, 1)).and_then(|(right, quad)| {
            let right = super::translate_flat::warp(&right.rgba, right.width, right.height, right.from, quad, small, SCREEN_TINT)?;
            let (l, r) = (grey_of(&rgba, SCREEN_PX, small), grey_of(&right, small, small));
            depth(&Grey { pixels: &l, size: small }, &Grey { pixels: &r, size: small }, [eye_at(0), eye_at(1)], &pane.pose, SCREEN_M)
        });
        // Text found at no depth (too plain to tell): where the last text was, else on the screen itself.
        if found.is_some() {
            self.depth = found;
        }
        let k = found.or(self.depth).unwrap_or(1.0);
        let glass = glass_at(eye_at(0), &pane.pose, SCREEN_M, k);
        let metres = k * norm(sub(origin(&pane.pose), eye_at(0)));
        note(&format!("held screen: read through it, its text {} ({metres:.2} m from the eye, {:.0} ms)", if found.is_some() { "placed by both eyes" } else { "at no depth found" }, began.elapsed().as_secs_f32() * 1000.0)); // i18n: not shown (a log's line)
        // A new picture: no line of the last one is followed into it.
        cx.core.locked().forget_lines(true);
        self.look(cx, Through::Screen, rgba, SCREEN_PX, Some(pane), SCREEN_PX, None, Some(glass));
    }

    /// One look at a flat picture: read, followed, its translations composed over it (the screen's) or alone (the camera's), and the status.
    #[allow(clippy::too_many_arguments)]
    /// Whether a read was made and is shown now.
    fn look(&mut self, cx: &FlatCx, through: Through, rgba: Vec<u8>, size: [u32; 2], pane: Option<Pane>, out: [u32; 2], signature: Option<super::orbit::desk_translate::Signature>, glass: Option<super::translate_glass::Glass>) -> bool {
        let began = Instant::now();
        self.looks += 1;
        self.last_look = Some(began);
        let look = super::translate_flat::look(&rgba, size, self.looks % 2 == 0);
        let engine = cx.core.locked().engine.take();
        let read = match engine {
            Some(mut engine) => {
                let read = engine.read(&look);
                cx.core.locked().engine = Some(engine);
                read
            }
            None => Err(anyhow::anyhow!("the text reader is not loaded")), // i18n: not shown (log detail)
        };
        // Turned off during the read: what it found is never asked for (verify-r15 B7).
        if cx.stop.load(Ordering::Relaxed) {
            return false;
        }
        self.motion.looked(signature);
        let now = cx.started.elapsed().as_secs_f64() - began.elapsed().as_secs_f64();
        let (lines, timings) = match read {
            Ok(r) => r,
            Err(e) => {
                set_status(cx.shared, TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not start.").into(), detail: Some(e.to_string()) });
                return false;
            }
        };
        // The core stays locked until this picture and its base are published: an answer the show thread polled meanwhile was composed
        // over the previous picture's base (or shown as the world's), then overwritten by this one without it, and no answer was left to
        // bring it (batch 1207 review: the held screen could stay on its untranslated picture). Same order as the show thread: core, then
        // the base, then the shared state.
        let (scene, first, warm, _core) = {
            let mut c = cx.core.locked();
            // The held screen is read once where it is let go, and a line shows once seen twice (or placed by both eyes, which a flat
            // picture cannot): its still picture counts as the second sighting, or a line whose translation was already known never
            // showed on it (batch 1207, sandbox: "Pens", "Colliders"... read and translated, nothing shown after each let-go). VRChat's
            // camera reads again on its own and keeps the rule.
            if through == Through::Screen {
                let _ = c.follow(now, &look, lines.clone(), timings.clone(), ([0.0; 3], [0.0, 0.0, -1.0]));
            }
            let scene = c.follow(now + 0.001, &look, lines, timings, ([0.0; 3], [0.0, 0.0, -1.0]));
            take_logs(&mut c);
            let (first, warm) = (first_line(&c), c.warm());
            (scene, first, warm, c)
        };
        drop(look);
        self.cost = began.elapsed();
        // The screen shows a picture only when there is text on it to translate: else it stays glass, and is read again.
        let keep = through == Through::Camera || scene.lines > 0;
        let base = FlatBase { through, base: (through == Through::Screen).then(|| Arc::new(rgba)), size, out, look: self.looks, pane, glass };
        let flat = keep.then(|| Arc::new(compose_flat(&scene, &base)));
        *cx.base.locked() = keep.then_some(base);
        let mut s = cx.shared.locked();
        s.flat = flat;
        s.flat_stale = false;
        // The translations shown are this picture's: not slid yet (in the same change, never a turn with one and not the other).
        s.flat_shift = [0.0; 2];
        s.status.looks += 1;
        if s.status.first_line.is_none() {
            s.status.first_line = first;
        }
        s.status.state = look_state(cx.translator_state, &s.model, warm, &scene.activity);
        s.status.lines = scene.lines as u32;
        s.status.look_ms = Some(self.cost.as_millis() as u32);
        s.status.server = cx.lan.found.as_ref().map(|f| f.0.clone());
        s.status.models = cx.lan.found.as_ref().map(|f| f.1.clone()).unwrap_or_default();
        s.status.waited_s = scene.waiting_s.map(|w| w as u32);
        s.status.small_model = cx.lan.model.clone().filter(|m| provider::too_small(m));
        true
    }
}

#[cfg(not(windows))]
fn run(shared: &Mutex<Shared>, _stop: &AtomicBool, _from: ()) {
    lower_priority();
    set_status(shared, TranslateState::Problem { key: orbiters_i18n::mark("Translation needs SteamVR on this computer.").into(), detail: None });
}

/// A flag that follows `stop` for a thread that outlives this borrow: set when `stop` is, checked by the download.
pub(crate) fn stop_flag(stop: &AtomicBool) -> Arc<AtomicBool> {
    // The reading thread's own flag is borrowed; the download keeps its own, set once the reading thread ends.
    let flag = Arc::new(AtomicBool::new(stop.load(Ordering::Relaxed)));
    STOPS.locked().push(Arc::downgrade(&flag));
    flag
}

/// Downloads to stop when translation stops.
static STOPS: Mutex<Vec<std::sync::Weak<AtomicBool>>> = Mutex::new(Vec::new());

pub(crate) fn stop_downloads() {
    for flag in STOPS.locked().drain(..) {
        if let Some(f) = flag.upgrade() {
            f.store(true, Ordering::Relaxed);
        }
    }
}

/// No translator yet: every batch waits.
pub(crate) struct Nobody;
impl Translator for Nobody {
    fn translate(&mut self, _batch: &provider::Batch) -> Result<Vec<String>, Failure> {
        std::thread::sleep(Duration::from_millis(200));
        Err(Failure::Unreachable(String::new()))
    }
}

/// The person's real height as VRChat has it (Settings, Tracking & IK, Player Height, metres): with the avatar's eye
/// height, how much larger than the room the world is.
#[cfg(windows)]
pub(crate) fn vrchat_player_height() -> Option<f32> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_QWORD};
    let (mut value, mut size) = (0u64, 8u32);
    // SAFETY: the buffer and its size are valid for the call, and the type asked for is that size.
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from("Software\\VRChat\\VRChat"), &HSTRING::from("PlayerHeight_h2758831273"), RRF_RT_REG_QWORD, None, Some(&mut value as *mut u64 as *mut _), Some(&mut size))
    };
    // Unity keeps a float preference as a double's bits.
    status.is_ok().then(|| f64::from_bits(value) as f32)
}

#[cfg(target_os = "linux")]
pub(crate) fn vrchat_player_height() -> Option<f32> {
    orbiters_core::proton::vrchat()?.prefix.vrchat_registry().f64("PlayerHeight_h2758831273").map(|v| v as f32)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn vrchat_player_height() -> Option<f32> {
    None
}

/// How old VRChat's inputs are in the picture on the headset at the next vsync and in the frame it makes now, from the
/// process's one clock of VRChat's frames ([`super::vrchat_frame`], shared with the held camera's tools).
/// A sandbox turn's comparison only (batch 1227): `translate-model.txt` saying `before` in the sandbox's logs folder
/// (`ORBITERS_SANDBOX_LOGS`, set only by the VR sandbox) turns the world about the eyes and applies the sticks at once, as before
/// batch 1227. Read once a process.
fn turns_as_before() -> bool {
    static BEFORE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *BEFORE.get_or_init(|| {
        let said = std::env::var_os("ORBITERS_SANDBOX_LOGS").and_then(|logs| std::fs::read_to_string(std::path::Path::new(&logs).join("translate-model.txt")).ok());
        let before = said.is_some_and(|s| s.trim() == "before");
        if before {
            note("world following: the model before batch 1227 (sandbox comparison)"); // i18n: not shown (a log's line)
        }
        before
    })
}

fn vrchat_inputs(steamvr: &vr::Client, polled: Instant) -> Option<orbiters_translate::vrchat_frames::Inputs> {
    super::vrchat_frame::observe(steamvr, polled);
    let landing_in = super::vrchat_frame::to_next_vsync(steamvr)?;
    super::vrchat_frame::with(|clock| clock.inputs(Instant::now(), landing_in))
}

/// The head at `at`: the recorded pose nearest in time.
fn head_at(heads: &VecDeque<(Instant, M34)>, at: Instant) -> Option<M34> {
    heads.iter().min_by_key(|(t, _)| if *t > at { *t - at } else { at - *t }).map(|(_, m)| *m)
}

fn render_head(anchor_sample: M34, standing_sample: M34, render_standing: M34) -> M34 {
    use orbiters_translate::geometry::{compose, inverse};
    compose(&compose(&anchor_sample, &inverse(&standing_sample)), &render_standing)
}

/// How fast the head turned over the last tenth of a second, degrees a second.
fn turn_speed(heads: &VecDeque<(Instant, M34)>) -> f32 {
    let Some((last_t, last)) = heads.back() else { return 0.0 };
    let Some((t, before)) = heads.iter().rev().find(|(t, _)| last_t.duration_since(*t) >= Duration::from_millis(100)) else { return 0.0 };
    let (a, b) = (orbiters_translate::geometry::axis(last, 2), orbiters_translate::geometry::axis(before, 2));
    let angle = orbiters_translate::geometry::dot(a, b).clamp(-1.0, 1.0).acos().to_degrees();
    angle / last_t.duration_since(*t).as_secs_f32().max(1e-3)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_stamped_ordinary_look_uses_its_render_head_in_the_captured_world() {
        use orbiters_translate::geometry::{compose, rotation};
        let world = rotation([0.,1.,0.], 0.6, [1.3,-0.1,0.2]);
        let sample = rotation([0.,1.,0.], 0.2, [0.1,1.65,0.]);
        let rendered = rotation([0.,1.,0.], 0.26, [0.13,1.65,0.]);
        let got = super::render_head(compose(&world,&sample), sample, rendered);
        assert!(got.iter().flatten().zip(compose(&world,&rendered).iter().flatten()).all(|(a,b)| (a-b).abs()<1e-5));
    }
    /// Batch 1206, Enzo: "if the translation was off, it doesn't turn it on" and "after closing the camera it opened the handed translation,
    /// which I never asked for". The tile reads from its press with Translation off and with no panel found yet; once VRChat says its camera
    /// closed (or VRChat is gone) it reads no more, and with Translation off nothing else is read: no held screen opens.
    #[test]
    fn the_camera_tile_reads_by_itself_and_its_close_opens_nothing_else() {
        use super::{camera_reads, through, Through};
        use orbiters_core::settings::TranslateShow;
        assert!(camera_reads(true, Some(true), true), "pressed with the camera open");
        assert!(camera_reads(true, None, true), "VRChat's OSC silent: its Spout picture is read all the same");
        assert!(!camera_reads(true, Some(false), true), "the camera closed");
        assert!(!camera_reads(true, Some(true), false), "VRChat gone");
        assert!(!camera_reads(false, Some(true), true));
        // Translation off, the hand's placement chosen: the tile reads the camera; closed, nothing is read (the caller turns it off).
        assert_eq!(through(true, false, TranslateShow::Hand), Through::Camera);
        let on = |tile: bool, everywhere: bool| tile || everywhere;
        assert!(!on(camera_reads(true, Some(false), true), false), "closing the camera turns the reader off");
        // Translation on with the hand's placement: the camera wins while it reads, the screen comes back after (as before the tile).
        assert_eq!(through(true, true, TranslateShow::Hand), Through::Camera);
        assert_eq!(through(false, true, TranslateShow::Hand), Through::Screen);
    }

    /// OVERLAY-13: a reading thread turned off while still in a look is kept, not detached, and teardown waits for it.
    #[test]
    fn retired_readers_are_joined_at_teardown() {
        use std::sync::atomic::AtomicBool;
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let ended = Arc::new(AtomicBool::new(false));
        let flag = ended.clone();
        let mut retired = super::Retired::default();
        retired.push(std::thread::spawn(move || {
            let _ = wait.recv();
            flag.store(true, Ordering::SeqCst);
        }));
        retired.reap();
        assert_eq!(retired.0.len(), 1, "one in a look is kept");
        release.send(()).unwrap();
        retired.join_all();
        assert!(ended.load(Ordering::SeqCst), "teardown returned only once it ended");
        assert!(retired.0.is_empty());
    }

    /// OVERLAY-28 and OVERLAY-15: a new reading thread gets state of its own (a retired one's scene and eyes are not in it);
    /// VRChat's frame load is carried over.
    #[test]
    fn a_new_reader_starts_from_its_own_state() {
        let old = Mutex::new(super::Shared::default());
        {
            let mut s = old.lock().unwrap();
            s.load = super::FrameLoad { throttled: 0.5, ..Default::default() };
            s.eyes = Some(([[[0.0; 4]; 3]; 2], [[0.0; 4]; 2]));
            s.corrections.push(([1.0, 0.0, 0.0], None));
        }
        let fresh = super::fresh_shared(old.lock().unwrap().load);
        assert_eq!(fresh.load, old.lock().unwrap().load);
        assert!(fresh.eyes.is_none() && fresh.scene.is_none() && fresh.corrections.is_empty());
        assert!(matches!(fresh.status.state, super::TranslateState::Starting));
    }

    use super::*;
    use orbiters_translate::geometry::{rotation, IDENTITY};

    /// A reading thread "in a look" that holds the shared state for `hold` (below normal priority with every processor busy, as
    /// on Enzo's computer at 12:15 on 2026-12-04: 99-100 % from agents' builds), then ends.
    fn starved_reader(host: &mut TranslateHost, hold: Duration) -> std::sync::mpsc::Receiver<()> {
        let shared = host.shared.clone();
        let (held, is_held) = std::sync::mpsc::channel();
        host.thread = Some(std::thread::spawn(move || {
            let s = shared.lock().unwrap();
            held.send(()).unwrap();
            std::thread::sleep(hold);
            drop(s);
        }));
        is_held
    }

    /// Batch 1205, Enzo: "turning off the translation made Orbiters N4N0 crash and restart". Off was pressed on the Translate page,
    /// the laser on it, so that hand's trigger was taken from VRChat and `orbit::block::Stuck` watched the loop; Off's turn waited
    /// on the shared state a starved reading thread held, the loop was silent past [`super::super::orbit::block::STUCK_AFTER`], and
    /// the watch ended the overlay (exit code 1, `vr-test.log` 12:15:37Z). Off never waits on it now, pressed once or twice, while
    /// the reader is still starting or in a look.
    #[test]
    fn turning_off_never_waits_on_a_reading_thread_that_holds_the_state() {
        let mut host = TranslateHost::default();
        let held = starved_reader(&mut host, Duration::from_secs(3));
        held.recv().unwrap();
        let old = host.shared.clone();
        let began = Instant::now();
        let status = host.turn_off();
        assert!(began.elapsed() < Duration::from_millis(100), "Off waited {:?} on the reading thread", began.elapsed());
        assert_eq!(status.state, TranslateState::Off);
        assert!(host.thread.is_none() && host.retired.0.len() == 1, "the thread is left to end by itself, joined later");
        assert!(!Arc::ptr_eq(&old, &host.shared), "the next reader gets state of its own");
        assert!(host.shared.try_lock().is_ok(), "and nothing holds it: turning on again does not wait either");
        // Pressed again at once (a second press, or the camera tile's Stop): nothing to wait on either.
        let began = Instant::now();
        let status = host.turn_off();
        assert!(began.elapsed() < Duration::from_millis(100));
        assert_eq!(status.state, TranslateState::Off);
        assert!(old.try_lock().is_err(), "the old reader still holds its own state: Off never needed it");
        host.retired.join_all();
    }

    /// The frame load the turn measures goes to the next reader without the last one's state (which a reader still in a look
    /// may hold).
    #[test]
    fn a_new_reader_gets_the_frame_load_without_asking_the_last_one() {
        let mut host = TranslateHost::default();
        host.load = FrameLoad { frames: 60, cpu_bound: 0.5, ..Default::default() };
        let held = starved_reader(&mut host, Duration::from_secs(2));
        held.recv().unwrap();
        let began = Instant::now();
        host.turn_off();
        let fresh = fresh_shared(host.load);
        assert!(began.elapsed() < Duration::from_millis(100));
        assert_eq!(fresh.load.frames, 60);
        host.retired.join_all();
    }

    /// Off while the built-in model is still loading (the camera tile's Stop a moment after it was pressed): the page is told what
    /// the model's watch last said, never waited for.
    /// Batch 1208: On again at once after Off started a second reader, and a second model of about 1 GB, while the first was still
    /// in its look. The next reader now waits until the last has ended and its model said let go (never past the bound), and Off
    /// says the last one is still ending meanwhile.
    #[test]
    fn on_again_waits_for_the_last_reader_and_its_model() {
        use orbiters_translate::builtin::{Lazy, ModelWatch};
        let mut host = TranslateHost::default();
        let watch = ModelWatch::default();
        host.model = ModelTrack { watch: Some(watch.clone()), before_mb: Some(120.0) };
        // A reader in its look, its translator (the model's holder) dropped when it ends.
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let lazy = Lazy::new(1, watch.clone());
        host.retired.push(std::thread::spawn(move || {
            let _lazy = lazy;
            let _ = wait.recv();
        }));
        assert!(host.turn_off().ending, "Off says the last reader is still ending");
        let t0 = Instant::now();
        assert!(host.last_still_ending(t0), "On waits for it");
        go.send(()).unwrap();
        let began = Instant::now();
        while !host.retired.0.iter().all(|t| t.is_finished()) && began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        // Ended, its translator gone: its watch says let go (it never loaded), and the next reader may start.
        assert_eq!(watch.now(), orbiters_translate::builtin::Held::Released);
        assert!(!host.last_still_ending(t0 + Duration::from_millis(10)));
        assert!(!host.turn_off().ending);
        // A model said loading with no reader left (its watch never let go): waited for, but not for good.
        let stuck = ModelWatch::default();
        stuck.mark_loading_for_test();
        host.model = ModelTrack { watch: Some(stuck), before_mb: None };
        let t1 = Instant::now();
        assert!(host.last_still_ending(t1));
        assert!(!host.last_still_ending(t1 + ENDING_WAIT_MOST + Duration::from_millis(1)), "a watch that never lets go does not keep translation off");
    }

    /// Batch 1227: a line found a few centimetres elsewhere goes there at a bounded rate, eased, from where it is shown; one found
    /// somewhere else entirely is placed there at once.
    #[test]
    fn a_small_correction_glides_and_a_new_place_does_not() {
        use orbiters_translate::geometry::{origin, IDENTITY};
        let mut to = IDENTITY;
        to[0][3] = 0.04;
        let seconds = glide_seconds(&IDENTITY, &to).expect("4 cm glides");
        assert!((seconds - 0.1).abs() < 1e-4, "{seconds}");
        let mut far = IDENTITY;
        far[0][3] = 0.6;
        assert_eq!(glide_seconds(&IDENTITY, &far), None);
        assert_eq!(glide_seconds(&IDENTITY, &IDENTITY), None);
        let at = Instant::now();
        let slot = Slot { handle: 1, world_source: false, track: Some(1), picture: None, pose: to, width: 0.3, alpha: 1.0, to: 1.0, visible: true, outside: false, peeked: None, glide: Some((IDENTITY, at, seconds)) };
        assert_eq!(origin(&slot.shown_pose(at))[0], 0.0);
        let half = origin(&slot.shown_pose(at + Duration::from_millis(50)))[0];
        assert!((half - 0.02).abs() < 1e-3, "{half}");
        assert!((origin(&slot.shown_pose(at + Duration::from_millis(200)))[0] - 0.04).abs() < 1e-6);
    }

    /// Re-check of batch 1208: a reader still running (its model owned) 20 s after On let a second reader start beside it. It is
    /// now waited for as long as it runs; the bound counts only from its end.
    #[test]
    fn a_reader_still_running_is_waited_for_past_the_bound() {
        let mut since = None;
        let t0 = Instant::now();
        assert!(last_reader_waits(true, true, &mut since, t0));
        assert!(last_reader_waits(true, true, &mut since, t0 + ENDING_WAIT_MOST * 3), "never two readers");
        // Ended at last, its watch not yet let go: the bound starts now, not at On.
        let ended = t0 + ENDING_WAIT_MOST * 3 + Duration::from_millis(1);
        assert!(last_reader_waits(false, true, &mut since, ended));
        assert!(last_reader_waits(false, true, &mut since, ended + ENDING_WAIT_MOST - Duration::from_millis(1)));
        assert!(!last_reader_waits(false, true, &mut since, ended + ENDING_WAIT_MOST));
        assert!(!last_reader_waits(false, false, &mut since, ended));
        assert_eq!(since, None);
        // The VR host: a reader that outlives the bound still holds On back.
        let mut host = TranslateHost::default();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        host.retired.push(std::thread::spawn(move || {
            let _ = wait.recv();
        }));
        let t1 = Instant::now();
        assert!(host.last_still_ending(t1));
        assert!(host.last_still_ending(t1 + ENDING_WAIT_MOST * 2));
        go.send(()).unwrap();
        host.retired.join_all();
        assert!(!host.last_still_ending(t1 + ENDING_WAIT_MOST * 2));
    }

    #[test]
    fn off_while_the_model_loads_says_it_as_last_seen() {
        let mut host = TranslateHost::default();
        let watch = orbiters_translate::builtin::ModelWatch::default();
        watch.mark_loading_for_test();
        host.model = ModelTrack { watch: Some(watch), before_mb: Some(120.0) };
        let status = host.turn_off();
        assert_eq!(status.model.map(|m| m.held), Some(crate::state::ModelHeld::Loading));
        let status = host.turn_off();
        assert_eq!(status.state, TranslateState::Off);
    }

    #[test]
    fn the_head_at_a_look_is_the_nearest_recorded() {
        let t0 = Instant::now();
        let mut heads = VecDeque::new();
        for k in 0..10 {
            let mut m = IDENTITY;
            m[0][3] = k as f32;
            heads.push_back((t0 + Duration::from_millis(11 * k), m));
        }
        let head = head_at(&heads, t0 + Duration::from_millis(34)).unwrap();
        assert_eq!(head[0][3], 3.0);
    }

    #[test]
    fn a_fast_turn_is_seen() {
        let t0 = Instant::now();
        let mut heads = VecDeque::new();
        for k in 0..20u64 {
            // 90 degrees a second about Y.
            heads.push_back((t0 + Duration::from_millis(10 * k), rotation([0.0, 1.0, 0.0], (0.9 * k as f32).to_radians(), [0.0; 3])));
        }
        let speed = turn_speed(&heads);
        assert!((speed - 90.0).abs() < 5.0, "{speed}");
        let still: VecDeque<_> = (0..20u64).map(|k| (t0 + Duration::from_millis(10 * k), IDENTITY)).collect();
        assert!(turn_speed(&still) < 1.0);
    }

    /// Enzo's frames through Virtual Desktop (his 2026-11-11 log, 1899 of 1901 frames): throttled, two presents, one
    /// "mis-presented", at 72 Hz. That is SteamVR's state, not VRChat short of time: the reading keeps its pace.
    #[test]
    fn throttled_frames_are_not_a_busy_game() {
        use orbiters_booster::frames::{Frame, LATE_CPU};
        let throttled = |i: u32| Frame { index: i, presents: 2, mis_presented: 1, flags: 0x300, interval_ms: 13.9, poses_ready_ms: 0.4, frame_ready_ms: 14.3, ..Frame::default() };
        let frames: Vec<Frame> = (0..144).map(throttled).collect();
        let load = FrameLoad::of(&frames);
        assert!(!load.busy(), "{load:?}");
        assert_eq!((load.late, load.cpu_bound, load.throttled), (0.0, 0.0, 1.0));
        // A game really late for the processor on one frame in five slows the reading down.
        let late: Vec<Frame> = (0..144).map(|i| Frame { flags: if i % 5 == 0 { 0x300 | LATE_CPU } else { 0x300 }, ..throttled(i) }).collect();
        assert!(FrameLoad::of(&late).busy());
        let dropped: Vec<Frame> = (0..144).map(|i| Frame { dropped: (i % 8 == 0) as u32, ..throttled(i) }).collect();
        assert!(FrameLoad::of(&dropped).busy());
    }

    /// Enzo's 2026-11-14 log: looks of 1.2 s at a pace of 1.3 to 3 s, three times slower again as VRChat seemed busy:
    /// a sign came into view and waited up to 4 s for a look. Now a look follows the last by half its own time.
    #[test]
    fn looks_follow_each_other_closely() {
        let ms = Duration::from_millis;
        assert_eq!(pace_for(ms(100), false, false), ms(300), "never more than about three a second");
        assert_eq!(pace_for(ms(400), false, false), ms(600));
        assert_eq!(pace_for(ms(1200), false, false), ms(1500), "a slow look: 1.5 s at most");
        assert_eq!(pace_for(ms(400), true, false), ms(1200), "VRChat really short of time: twice rarer");
        assert_eq!(pace_for(ms(400), false, true), ms(1200), "nothing changing: twice rarer");
        assert!(pace_for(ms(1200), true, true) <= ms(3000));
    }

    #[test]
    fn a_known_wide_sign_leaves_ordinary_looks_quiet_and_zoom_keeps_its_turn() {
        use orbiters_translate::geometry::{EyeView, Mirror, IDENTITY};
        use orbiters_translate::ocr::{Line, TextBox};
        use orbiters_translate::pipeline::{rgba, world_read_areas, Look, ReadLines};
        use orbiters_translate::place::Pair;

        let size = [2300, 100];
        let view = EyeView { eye: IDENTITY, mirror: Mirror::whole_eye([-1.0, 1.0, -1.0, 1.0]), size: size.map(|v| v as f32) };
        let pixels = vec![48; (size[0] * size[1] * 4) as usize];
        let eye = rgba(size[0], size[1], &pixels);
        let mut core = Core::new(None, Box::new(Nobody), Reader { target: "fr".into(), reads: vec![] });
        let mut looks = WorldLooks::default();
        let mut zoomed = Vec::new();
        for n in 1..=12 {
            let area = world_read_areas([size; 2], looks.retry_area)[0];
            let ordinary = looks.retry_area.is_none();
            if looks.zoom(false, area[2]) { zoomed.push(n); }
            if n > 4 {
                assert!(ordinary && looks.quiet == Some(IDENTITY), "the ordinary crop and idle pace must resume on look {n}");
            }
            // The true word spans x=200..2100. The regular crop always cuts both ends.
            let x = 200.0_f32.max(area[0] as f32);
            let end = 2100.0_f32.min((area[0] + area[2]) as f32);
            let boxed = TextBox { corners: [[x, 43.0], [end, 43.0], [end, 56.0], [x, 56.0]], score: 1.0, vertical: false };
            let line = Line { boxed, text: "Welcome".into(), confidence: 1.0, reader: orbiters_translate::ocr::Reader::Main, glyphs: vec![] };
            let look = Look { pair: Pair { pictures: [eye; 2], from: [[0; 2]; 2], views: [view; 2] }, area, shown: &[], zoom: None };
            let before = core.tracker.tracks.len();
            let scene = core.follow(n as f64, &look, ReadLines { complete: vec![line], ..Default::default() }, Default::default(), ([0.0; 3], [0.0, 0.0, -1.0]));
            looks.finished(IDENTITY, core.tracker.tracks.len() > before, scene.timings.retry_area);
            if n == 2 { assert_eq!(core.tracker.tracks.len(), 1, "the whole source is first read on look two"); }
        }
        assert_eq!(zoomed, [3, 6, 8, 10, 12], "two wider looks do not take a turn away from zoom");
    }

    #[test]
    fn the_chains_are_summed_up_for_the_log() {
        use orbiters_translate::core::Chain;
        assert_eq!(chains_line(&[]), None);
        let c = |shown: f32, known: bool| Chain { read: 0.4, translated: if known { -3.0 } else { shown - 0.1 }, shown, known, off_deg: 3.0 };
        let line = chains_line(&[c(1.0, false), c(2.0, false), c(0.5, true), c(1.5, false)]).unwrap();
        assert!(line.starts_with("4 lines shown for the first time (1 known before): picture to shown median 1.5 s, p90 2.0 s, longest 2.0 s"), "{line}");
    }

    /// Batch 1130 M round 11: which way translations follow the world is said, from what the anchor gives: held and read (which
    /// anchor), held and silent (none on this avatar, after a moment), not held yet.
    #[test]
    fn how_the_world_is_followed_is_known() {
        use orbiters_translate::motion::AnchorFrame;
        let s = Duration::from_secs;
        assert_eq!(world_follow(None, false, AnchorFrame::Body), WorldFollow::Waiting, "not held yet");
        assert_eq!(world_follow(Some(s(1)), false, AnchorFrame::Body), WorldFollow::Waiting, "held a moment, nothing read yet");
        assert_eq!(world_follow(Some(s(5)), false, AnchorFrame::Body), WorldFollow::NoAnchor, "held, nothing ever read");
        assert_eq!(world_follow(Some(s(5)), true, AnchorFrame::Eyes), WorldFollow::Eyes);
        assert_eq!(world_follow(Some(s(0)), true, AnchorFrame::Body), WorldFollow::Head);
    }

    /// Batch 1206, the near sign: a line turned away from is kept a minute while the eyes anchor holds the world (looking back finds
    /// it on its words at once), and only the old 6 s otherwise (the sticks alone may have slid the world meanwhile). What the
    /// tracker does with it: `orbiters_translate::track`'s `a_line_out_of_view_is_kept_as_long_as_asked`.
    #[test]
    fn a_line_turned_away_from_is_kept_a_minute_only_while_the_eyes_anchor_holds() {
        assert_eq!(away_for(WorldFollow::Eyes), Some(ANCHORED_AWAY_S));
        for other in [WorldFollow::Unknown, WorldFollow::Waiting, WorldFollow::Head, WorldFollow::NoAnchor] {
            assert_eq!(away_for(other), None, "{other:?}");
        }
    }

    /// Batch 1205: after an avatar change the path said is the new avatar's, from nothing: waiting, then "no anchor" when it reads
    /// nothing (an avatar without N4N0), or the eyes anchor as soon as its readings come; the last avatar's readings say nothing.
    #[test]
    fn after_another_avatar_the_path_said_is_the_new_one_s() {
        use orbiters_translate::motion::{anchor_name, AnchorFrame, Locomotion, ANCHOR_AVATAR, ANCHOR_HOLD};
        let s = Duration::from_secs;
        let mut l = Locomotion::default();
        l.osc_value(0.0, ANCHOR_HOLD, 1.0);
        for i in 0..8 {
            l.osc_value(0.1, &anchor_name(AnchorFrame::Eyes, i), 0.9);
        }
        assert_eq!(world_follow(Some(s(1)), l.anchor.heard, l.anchor.frame), WorldFollow::Eyes);
        // The service: another avatar, not held until it reads.
        l.osc_value(1.0, ANCHOR_AVATAR, 1.0);
        l.osc_value(1.0, ANCHOR_HOLD, 0.0);
        let a = &l.anchor;
        assert!(!a.held && !a.heard && a.values.iter().all(Option::is_none) && a.scale.is_none(), "nothing of the last avatar's anchor is kept");
        assert!(a.held || a.heard || a.avatar_at.is_some(), "still asked for: its path is said");
        assert_eq!(world_follow(Some(s(1)), a.heard, a.frame), WorldFollow::Waiting);
        assert_eq!(world_follow(Some(s(5)), a.heard, a.frame), WorldFollow::NoAnchor, "an avatar without N4N0: said so");
        // Back to one with it: its first readings say it at once.
        l.osc_value(9.0, ANCHOR_AVATAR, 1.0);
        l.osc_value(9.2, &anchor_name(AnchorFrame::Eyes, 0), 1.0);
        assert_eq!(world_follow(Some(s(0)), l.anchor.heard, l.anchor.frame), WorldFollow::Eyes);
    }

    #[test]
    fn the_target_follows_the_app_language_unless_chosen() {
        let mut s = orbiters_core::settings::Settings::default();
        s.translate.target = Some("ja".into());
        assert_eq!(target(&s), "ja");
    }

    /// Batch 1203 + lazy load: before the first uncached line needs translating, the built-in model holds 0 MB
    /// (`ModelHeld::Released`) and the state is Looking; once an uncached batch begins loading the model,
    /// `look_state` reports `LoadingTranslator` until ready.
    #[test]
    fn a_look_says_the_model_is_loading_until_it_is_ready() {
        use super::*;
        use orbiters_translate::builtin::ModelWatch;
        let none = ModelTrack::default();
        assert_eq!(look_state(&None, &none, false, &Activity::Looking), TranslateState::Looking, "no built-in model: looking");
        assert_eq!(look_state(&None, &none, false, &Activity::Translating(2)), TranslateState::Translating(2));
        let watch = ModelWatch::default();
        let track = ModelTrack { watch: Some(watch.clone()), before_mb: Some(200.0) };
        assert_eq!(look_state(&None, &track, true, &Activity::Looking), TranslateState::Looking, "lazy model idle at 0 MB: looking");
        assert_eq!(track.now("overlay").map(|m| (m.held, m.before_mb)), Some((crate::state::ModelHeld::Released, Some(200.0))));
        watch.mark_loading_for_test();
        assert_eq!(look_state(&None, &track, true, &Activity::Translating(1)), TranslateState::LoadingTranslator, "first uncached line loading the model");
        assert_eq!(look_state(&None, &track, false, &Activity::Waking), TranslateState::LoadingTranslator, "lines found wait for it");
        assert_eq!(track.now("overlay").map(|m| (m.held, m.before_mb)), Some((crate::state::ModelHeld::Loading, Some(200.0))));
        assert_eq!(look_state(&Some(TranslateState::NoLocalTranslator), &none, false, &Activity::Looking), TranslateState::NoLocalTranslator);
        assert!(matches!(look_state(&None, &none, true, &Activity::Failed(Failure::Busy)), TranslateState::Problem { .. }));
    }

    #[test]
    fn static_frame_ocr_skip_and_adaptive_backoff() {
        use orbiters_translate::geometry::IDENTITY;
        use orbiters_translate::pipeline::{rgba, SceneFingerprint};

        let ms = Duration::from_millis;
        assert_eq!(pace_for_adaptive(ms(400), false, false, 3), pace_for(ms(400), false, false), "moving/new lines snap back");
        assert_eq!(pace_for_adaptive(ms(400), false, true, 0), ms(1200));
        assert_eq!(pace_for_adaptive(ms(400), false, true, 1), ms(1450));
        assert_eq!(pace_for_adaptive(ms(400), false, true, 4), ms(2000), "caps at 2 s when still");
        assert_eq!(pace_for_adaptive(ms(800), true, true, 6), ms(3000), "caps at 3 s when VRChat is busy");

        let (w, h) = (320u32, 240u32);
        let mut pixels = vec![80u8; (w * h * 4) as usize];
        let fp1 = SceneFingerprint::compute(rgba(w, h, &pixels), [0, 0], [0, 0, w, h], &[]).unwrap();
        let mut looks = WorldLooks::default();
        let t0 = Instant::now();
        assert!(!looks.should_skip_ocr(IDENTITY, Some(&fp1), false, false, false, true, t0), "first look never skips");
        looks.record_ocr(IDENTITY, Some(fp1.clone()), t0);
        assert!(looks.should_skip_ocr(IDENTITY, Some(&fp1), false, false, false, true, t0 + ms(500)), "unchanged still scene skips OCR");
        assert_eq!(looks.still_looks, 1);
        assert!(!looks.should_skip_ocr(IDENTITY, Some(&fp1), true, false, false, true, t0 + ms(600)), "source peek target forces OCR");
        assert!(!looks.should_skip_ocr(IDENTITY, Some(&fp1), false, false, false, true, t0 + STATIC_SAFETY_REFRESH), "periodic safety refresh runs OCR");

        // Head turn > 1.5 deg breaks skip immediately.
        let turned = rotation([0.0, 1.0, 0.0], 3.0_f32.to_radians(), [0.0; 3]);
        assert!(!looks.should_skip_ocr(turned, Some(&fp1), false, false, false, true, t0 + ms(500)), "head turn breaks skip");

        // Pixel change breaks skip immediately.
        for y in 90..130 {
            for x in 100..220 {
                let o = ((y * w + x) * 4) as usize;
                pixels[o..o + 4].copy_from_slice(&[240, 240, 240, 255]);
            }
        }
        let fp2 = SceneFingerprint::compute(rgba(w, h, &pixels), [0, 0], [0, 0, w, h], &[]).unwrap();
        assert!(!looks.should_skip_ocr(IDENTITY, Some(&fp2), false, false, false, true, t0 + ms(500)), "new pixels break skip");
    }

    /// Batch 1203: the clock beside a stage starts again when the stage changes, and says nothing while off.
    #[test]
    fn a_stage_s_seconds_count_from_its_start() {
        use super::*;
        let mut clock = StageClock::default();
        let mut s = TranslateStatus { state: TranslateState::LoadingTranslator, ..Default::default() };
        clock.stamp(&mut s);
        assert_eq!(s.state_s, 0);
        clock.0 = Some((std::mem::discriminant(&s.state), Instant::now() - Duration::from_secs(3)));
        clock.stamp(&mut s);
        assert_eq!(s.state_s, 3);
        s.state = TranslateState::Looking;
        clock.stamp(&mut s);
        assert_eq!(s.state_s, 0, "a new stage");
        s.state = TranslateState::Off;
        s.state_s = 9;
        clock.stamp(&mut s);
        assert_eq!(s.state_s, 0);
    }
}
