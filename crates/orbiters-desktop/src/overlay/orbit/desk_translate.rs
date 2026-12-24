//! Translation on the desktop (REQUEST15 item 2; the orbit menu's Translation, `Settings::translate`): the text VRChat's window shows, read a few times a
//! second, and its translation laid over it on the screen, as VR's ([`crate::overlay::translate`]) lays it in the room. The same reader, translators, cache and
//! painting; what differs is where the picture comes from and where a translation goes:
//!
//! - the picture is VRChat's own window through Windows Graphics Capture (ScreenCaptureKit on a Mac: each system's own part is in [`system`]): only its pixels, never a window over it (ours included), so nothing of ours is read;
//! - there is one picture, not two eyes: [`orbiters_translate::core::Core`] is given the same picture as both eyes, so every line lies at the fallback distance
//!   on its ray and its quad, seen through the same view, falls back on the line's own pixels ([`screen_rect`]);
//! - a translation is a window of ours ([`super::desktop::PanelWindow`], letting every click through) over the line, right where it is in VRChat's window.
//!
//! On a screen the view moves with the mouse and the keys, not with a head that is tracked, and nothing outside VRChat says where it looks (OSC gives no view;
//! the N4N0 avatar's eyes anchor gives yaw and pitch only, a frame or more late). The frames themselves say it (batch 1206): the follower ([`follow_run`], on
//! a capture of its own, every new frame of VRChat's window up to [`MOST_FRAMES`] a second) measures the view's turn on a quarter-size picture the graphics
//! card makes ([`orbiters_translate::view_track`], its field of view learnt from the turns), and finds each line shown about where the turn puts it
//! ([`orbiters_translate::desk_follow`]: its picture from the look that read it, carried through the turn, corrects for a step or a jump). So:
//!
//! - every line lies in the world, on its text's direction: the reader gets the view each look's picture was taken with, so a look read mid-turn places its
//!   lines right, and a line turned away from is kept a minute ([`AWAY_S`]): turning back finds it where it was, translated;
//! - each translation is put where its line will be when the screen next shows it ([`timing::shows_at`]: the follower's frame is a refresh or two old by
//!   then, the view moved on at its speed), every turn of the desktop's loop, which turns at the screen's pace while one shows;
//! - a translation fades only once its line is not found for a while in view ([`orbiters_translate::desk_follow::MISS_HIDE_S`]: its text went, changed or is
//!   hidden); found again far from where it showed, it fades in there, never leaps across;
//! - reading goes on while the view turns, and once a fast turn slows down a look is read at once.
//!
//! On a Mac the frames alone say how the view turns, as they do for the camera's picture everywhere ([`MOUSE_TELLS`]): the mouse's movement in another app's
//! window needs a permission of its own there. The game's frame that shows is the last one or, once the next is due, that one: translations move a frame of
//! the game's at a time, as its text does ([`frames_ahead`]).
//!
//! Before (batch 1130 M round 9 to batch 1205), the follower looked for each line's picture alone, a full search from where it last was, with the loop moving
//! translations 30 times a second and reading stopped while the view moved: at any speed past a slow turn translations stayed behind, went, and came back
//! where the text had been. Without the follower (its capture cannot start), the patches ([`Signature`]) still tell a view that moved: nothing is read
//! then and translations go, as before. While one of VRChat's menus or ours is up they go too, and reading waits (VR does the same), as the menus cover the
//! view. With VRChat's camera panel open and its Translate tile on, the camera's picture inside the panel is read and translated in the same way, Translation
//! itself on or not (batch 1206, as in a headset).

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::desk_mouse::{
    calibration_path, load_calibration, read_vrchat_input_config, save_calibration, DeskFlight, FlightRec, GateContext, LatencyParts, MouseCounters, RawMouse, FLAG_RECORD_FOR,
};
use crate::backend::Ctl;
pub(crate) use crate::overlay::translate_flat::{screen_rect, view};
use crate::overlay::translate::{self as vr_translate, LanFound, Nobody};
use crate::state::{Snapshot, TranslateState, TranslateStatus};
use egui::{pos2, Pos2, Rect, Vec2};
use orbiters_core::settings::{TranslateProvider, TranslateSettings};
use orbiters_translate::core::{Activity, Core, Quad, Reader, MOST_SHOWN};
use orbiters_translate::desk_follow::{DeskFollower, LookRef, Target, ViewNow};
use orbiters_translate::desk_rest::{same_lines, Rest};
use orbiters_translate::follow::Gray;
use orbiters_translate::geometry::{self, EyeView, V3};
use orbiters_translate::mouse_view::{clip_cover_to_client, MouseViewFusion, VrchatInputConfig};
use orbiters_translate::paint::Painted;
use orbiters_translate::view_track::{self, Lens, Pose, FOV_DEFAULT_DEG};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What each system does its own way: the picture of VRChat's window, a translation's window, the screen's clock.
#[cfg(windows)]
#[path = "desk_translate/win.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "desk_translate/mac.rs"]
mod system;
#[cfg(target_os = "macos")]
pub(super) use system::{allowed, came, over, take_trouble};
pub(crate) use system::timing;
pub use system::WindowId;
use system::{Gpu, Grab, PanelWindow, MOUSE_TELLS, POINT};

/// How long a translation takes to appear, and to go.
const FADE: Duration = Duration::from_millis(160);
/// A translation's line found this much further than where it shows, from one frame to the next (client pixels): not followed there but found again
/// there, after it was lost (a fast turn followed its text at 40 to 80 pixels a frame in Enzo's recordings at 30 frames a second).
const LEAP_PX: f32 = 100.0;
/// This process's role, as the service names it ([`crate::children::start`]): its footprint row holds the model (batch 1203).
pub(crate) const ROLE: &str = "orbit-desktop"; // i18n: not shown (a process's role)
/// What the follower found counts this long; older, it no longer follows (it stopped, or VRChat's frames stopped coming).
const FOLLOW_FRESH: Duration = Duration::from_millis(200);
/// The follower measures the view's turn on frames this many times smaller (the graphics card makes them).
const SMALL: u32 = 4;
/// The follower's frames at most this many a second (VRChat may show more; the screen shows translations at its own pace).
const MOST_FRAMES: f64 = 144.0;
/// A translation is put where the view will be at most this far ahead of the follower's latest frame (seconds): past that the view's speed says too little.
const MOST_AHEAD_S: f64 = 0.06;
/// The capture's staging textures: the reading thread's (its look, its patches) come first, the follower's parts of a frame after.
const FOLLOW_SLOTS: usize = 16;
/// Translating by VRChat's camera alone (Translation itself off): the reader stays loaded this long after its panel closed, so that the camera closed and opened
/// again does not load it again (as in a headset).
const CAMERA_KEEP: Duration = Duration::from_secs(30);
/// Turned away from, a line is kept this long (seconds): turning back finds it, translated.
const AWAY_S: f64 = 60.0;
/// Maximum time a visible cover stays shown without a fresh OCR read or high-confidence optical NCC hit.
const UNCONFIRMED_VISIBLE_S: f32 = 6.0;
/// A line found in the frames this lately tells where its translation goes, and one looked for and not found this long takes it away ([`Labels::by_lines`], seconds).
const LINE_FRESH_S: f64 = 0.15;
/// One the picture's edge cuts shows this long after it was read or found, once whoever plays walked.
const EDGE_S: f64 = 1.0;
const LOST_HIDE_S: f32 = 0.2;
/// Covers are held back (taken down, kept in the world) while the view drawn may be this many pixels or more from VRChat's: the mouse said one turn and the
/// frames showed another. Hidden beats sliding over the wrong part of the view.
const DOUBT_HIDE_PX: f32 = 28.0;
/// ...and come back once it stayed under this for [`DOUBT_CALM_S`].
const DOUBT_SHOW_PX: f32 = 8.0;
const DOUBT_CALM_S: f64 = 0.15;

/// Whether covers are held back because the view drawn may be wrong ([`MouseViewFusion::doubt_rad`]), with a calm time before they come back so that a
/// disagreement going on (a mouse burst VRChat does not turn its view with) does not make them blink.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DoubtHold {
    held: bool,
    calm_since: Option<f64>,
}

impl DoubtHold {
    /// The doubt now, in pixels of the view, at `t` seconds: whether covers are held back.
    pub(crate) fn step(&mut self, px: f32, t: f64) -> bool {
        if !px.is_finite() || px > DOUBT_HIDE_PX {
            self.held = true;
            self.calm_since = None;
        } else if self.held {
            if px <= DOUBT_SHOW_PX {
                let since = *self.calm_since.get_or_insert(t);
                if t - since >= DOUBT_CALM_S {
                    self.held = false;
                    self.calm_since = None;
                }
            } else {
                self.calm_since = None;
            }
        }
        self.held
    }
}
/// The view turning faster than this (radians a second) is a turn; slower than [`STILL`] after one, a look is read at once.
const TURNING: f32 = 0.5;
const STILL: f32 = 0.08;
/// Faster than this (radians a second, ~20 deg/s), OCR skips the frame so motion blur cannot invalidate active covers.
const BLUR_TURN_RAD_S: f32 = 0.35;
/// Per-line NCC budget per optical frame in mouse-primary mode (keeps 40-line boards under 10 ms/frame).
const NCC_BUDGET_PER_FRAME: usize = 6;
/// How often the patches are looked at for a view that moved.
const SIGNATURE_EVERY: Duration = Duration::from_millis(100);
/// The part of the window read (left, top, width, height, percent): VRChat's own figures along its top edge (frames a second, its hints) left out.
const AREA_PCT: [u32; 4] = [2, 7, 96, 89];
/// A part this large or larger is read again about its middle at its own scale, every other look, for small text (as VR does about where the head looks).
const ZOOM_FROM: u32 = 1500;
const ZOOM_SIDE: u32 = 960;

/// Whether VRChat's window is read at all: translation on, and turned on on the desktop itself (`window_on`), whoever translates: nothing is read or sent
/// before (verify2-r15 S3).
pub(crate) fn reads_window(settings: &TranslateSettings) -> bool {
    crate::panels_wanted::desk_translate_reads(settings)
}

/// `p` (whole picture pixels, x, y, width, height) as percents of `size`.
fn pct(size: [u32; 2], p: [u32; 4]) -> [u32; 4] {
    [size[0] * p[0] / 100, size[1] * p[1] / 100, size[0] * p[2] / 100, size[1] * p[3] / 100]
}

/// Straight-alpha RGBA of `w` x `h` scaled to `to` with bilinear samples, then premultiplied: what a window of ours shows.
pub(crate) fn scaled_premultiplied(rgba: &[u8], w: u32, h: u32, to: [u32; 2]) -> Vec<u8> {
    let (tw, th) = (to[0].max(1), to[1].max(1));
    let mut out = vec![0u8; (tw * th * 4) as usize];
    if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
        return out;
    }
    let (sx, sy) = (w as f32 / tw as f32, h as f32 / th as f32);
    let at = |x: u32, y: u32| -> [f32; 4] {
        let i = ((y.min(h - 1) * w + x.min(w - 1)) * 4) as usize;
        // Premultiplied before mixing: a clear neighbour's colour does not bleed into the letters' edges.
        let a = rgba[i + 3] as f32 / 255.0;
        [rgba[i] as f32 * a, rgba[i + 1] as f32 * a, rgba[i + 2] as f32 * a, rgba[i + 3] as f32]
    };
    for y in 0..th {
        let fy = ((y as f32 + 0.5) * sy - 0.5).max(0.0);
        let (y0, ty) = (fy.floor() as u32, fy.fract());
        for x in 0..tw {
            let fx = ((x as f32 + 0.5) * sx - 0.5).max(0.0);
            let (x0, tx) = (fx.floor() as u32, fx.fract());
            let (a, b, c, d) = (at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1));
            let o = ((y * tw + x) * 4) as usize;
            for k in 0..4 {
                let top = a[k] + (b[k] - a[k]) * tx;
                let bottom = c[k] + (d[k] - c[k]) * tx;
                out[o + k] = (top + (bottom - top) * ty).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

// --------------------------------------------------------------------------------------------- whether the view moved

/// Small patches of VRChat's window, as grey means of their cells: what tells a view that turned or walked from one that stays (a sign's text does not move
/// unless the view does). Seven patches over the window, 6 x 6 cells of 8 pixels each.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Signature(Vec<f32>);

/// Where the patches are, in hundredths of the client area (their middles).
const PATCHES: [[u32; 2]; 7] = [[50, 50], [25, 30], [75, 30], [25, 72], [75, 72], [50, 22], [50, 82]];
const PATCH: u32 = 48;
const CELL: u32 = 8;

/// The patches in a client area of `client` pixels (x, y, width, height), in [`PATCHES`] order.
pub(crate) fn patch_rects(client: [u32; 2]) -> Vec<[u32; 4]> {
    PATCHES
        .iter()
        .map(|[px, py]| {
            let x = (client[0] * px / 100).saturating_sub(PATCH / 2).min(client[0].saturating_sub(PATCH));
            let y = (client[1] * py / 100).saturating_sub(PATCH / 2).min(client[1].saturating_sub(PATCH));
            [x, y, PATCH, PATCH]
        })
        .collect()
}

impl Signature {
    /// From each patch's BGRA (rows of `stride` bytes), in [`PATCHES`] order.
    pub(crate) fn of(patches: &[(&[u8], u32)]) -> Self {
        let mut out = Vec::with_capacity(patches.len() * 36);
        for (bgra, stride) in patches {
            for cy in 0..PATCH / CELL {
                for cx in 0..PATCH / CELL {
                    let mut sum = 0.0;
                    for y in cy * CELL..(cy + 1) * CELL {
                        for x in cx * CELL..(cx + 1) * CELL {
                            let i = (y * stride + x * 4) as usize;
                            let Some(p) = bgra.get(i..i + 3) else { continue };
                            sum += 0.114 * p[0] as f32 + 0.587 * p[1] as f32 + 0.299 * p[2] as f32;
                        }
                    }
                    out.push(sum / (CELL * CELL) as f32);
                }
            }
        }
        Self(out)
    }

    /// Whether the view moved between `self` and `now`: most patches changed (a turn or a step changes all of them; a video, a door, a person walking past
    /// changes one or two).
    pub(crate) fn moved(&self, now: &Signature) -> bool {
        if self.0.len() != now.0.len() {
            return true;
        }
        if self.0.is_empty() {
            return false;
        }
        let per = self.0.len() / PATCHES.len();
        let changed = self.0.chunks(per).zip(now.0.chunks(per)).filter(|(a, b)| a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).sum::<f32>() / per as f32 > 6.0).count();
        changed * 2 > PATCHES.len()
    }

    /// Tight static-frame check for skipping full-window GPU->CPU readback and PaddleOCR when nothing
    /// in the window's sample patches changed.
    pub(crate) fn still_as(&self, other: &Self) -> bool {
        if self.0.is_empty() || self.0.len() != other.0.len() {
            return false;
        }
        let mut sum = 0.0f32;
        let mut max_d = 0.0f32;
        for (a, b) in self.0.iter().zip(&other.0) {
            let d = (a - b).abs();
            sum += d;
            if d > max_d {
                max_d = d;
            }
        }
        (sum / self.0.len() as f32) <= 1.2 && max_d <= 6.0
    }
}

/// Adaptive follower cadence `(min_frame_interval_s, sleep_ms)`:
/// - No translated lines on screen (`!has_targets`): 4 Hz when still, 10 Hz while moving (instead of 144 Hz!)
/// - Translated lines visible (`has_targets`): 8 Hz when still (and static frames shortcut in < 5 us), full `MOST_FRAMES` while moving or tracking camera.
pub(crate) fn follow_cadence(quiet: bool, has_targets: bool, camera: bool) -> (f64, u64) {
    if camera {
        (1.0 / MOST_FRAMES, 2)
    } else if !has_targets {
        if quiet { (1.0 / 4.0, 30) } else { (1.0 / 10.0, 15) }
    } else if quiet {
        (1.0 / 8.0, 16)
    } else {
        (1.0 / MOST_FRAMES, 2)
    }
}

/// Whether the view moved since the last look, from the patches sampled between looks. Reset as a whole (a menu came and went, another window, another size):
/// a reset with "moving" left set kept every look from happening, so the translations stayed hidden for good (verify-r15).
#[derive(Clone, Debug, Default)]
pub(crate) struct Motion {
    /// The patches as the last look saw them; `None`: a look is due at once.
    looked: Option<Signature>,
    /// The patches last sampled.
    previous: Option<Signature>,
    moving: bool,
}

impl Motion {
    /// A sample of the patches between looks. Moved from what the last look saw: moving. Moving, and the same twice in a row: still again, and a look is due.
    pub(crate) fn sample(&mut self, now: Option<Signature>) {
        if let (Some(then), Some(n)) = (&self.looked, &now) {
            if then.moved(n) {
                self.moving = true;
            }
        }
        if self.moving && self.previous.as_ref().zip(now.as_ref()).is_some_and(|(p, n)| !p.moved(n)) {
            self.moving = false;
            self.looked = None;
        }
        self.previous = now;
    }

    /// A look was read: what it saw is what moves are measured from.
    pub(crate) fn looked(&mut self, seen: Option<Signature>) {
        self.looked = seen;
    }

    /// Everything known of the view forgotten: not moving, and a look due at once.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn moving(&self) -> bool {
        self.moving
    }

    /// A look is due at once (nothing read since the view last changed).
    pub(crate) fn needs_look(&self) -> bool {
        self.looked.is_none()
    }

    pub(crate) fn last_sample(&self) -> Option<Signature> {
        self.previous.clone()
    }
}

// --------------------------------------------------------------------------------------------- VRChat's window, captured

/// A look's picture or its patches, from what each system's capture reads ([`system`]).
impl Grab {
    /// The patches' signature of the kept frame in a client area of `client` pixels.
    fn signature(&mut self, client: [u32; 2]) -> Option<Signature> {
        if client[0] < PATCH * 3 || client[1] < PATCH * 3 {
            return None;
        }
        let mut buffers: Vec<(Vec<u8>, u32)> = Vec::with_capacity(PATCHES.len());
        for (i, part) in patch_rects(client).into_iter().enumerate() {
            let mut out = Vec::new();
            let stride = self.read(1 + i, part, &mut out)?;
            buffers.push((out, stride));
        }
        let parts: Vec<(&[u8], u32)> = buffers.iter().map(|(b, s)| (b.as_slice(), *s)).collect();
        Some(Signature::of(&parts))
    }

    /// The whole client area of the kept frame, RGBA.
    fn picture(&mut self, client: [u32; 2]) -> Option<Vec<u8>> {
        let mut bgra = Vec::new();
        let stride = self.read(0, [0, 0, client[0], client[1]], &mut bgra)? as usize;
        let mut rgba = Vec::with_capacity((client[0] * client[1] * 4) as usize);
        for row in bgra.chunks(stride).take(client[1] as usize) {
            for px in row[..(client[0] as usize * 4).min(row.len())].chunks_exact(4) {
                rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }
        (rgba.len() == (client[0] * client[1] * 4) as usize).then_some(rgba)
    }
}

/// VRChat's window's client area as its own frame shows it (Windows Graphics Capture: its pixels only, whatever lies over it), RGBA, once a frame comes
/// within `wait`; `None` otherwise. For a report's picture (verify2-r15 blocker 2).
#[cfg(windows)]
pub(super) fn frame_of(window: WindowId, client: [u32; 2], wait: Duration) -> Option<Vec<u8>> {
    if client[0] == 0 || client[1] == 0 {
        return None;
    }
    let gpu = Gpu::new().ok()?;
    let mut grab = Grab::new(window, &gpu).ok()?;
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if grab.newest() && grab.frame.is_some() {
            if let Some(rgba) = grab.picture(client) {
                return Some(rgba);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

// --------------------------------------------------------------------------------------------- the reading thread and the host

/// What the loop and the reading thread share.
struct Shared {
    /// Incremented on world/instance/window/hide transitions so late OCR or optical frames from a former scene are dropped.
    view_generation: u64,
    /// VRChat's window and the part of its client area read (its size, and its corner in the client area), while it is on the screen; `None` otherwise. With
    /// VRChat's process, asked again before a capture starts.
    window: Option<(isize, [u32; 2], [u32; 2])>,
    /// The part read is VRChat's camera panel's picture (its Translate tile on, batch 1206): all of it is read, not the window's part clear of VRChat's figures.
    camera: bool,
    pid: u32,
    /// A menu (VRChat's or ours) covers the view: no reading, nothing shown.
    paused: bool,
    settings: Option<(TranslateSettings, String)>,
    /// The latest scene, the view of the look it was laid out in (its translations' sizes are that look's pixels), and that look's number.
    scene: Option<(orbiters_translate::core::Scene, EyeView, u64)>,
    /// The last look read, as the follower needs it: its number, its picture in grey (from which the follower takes each line's picture), the lines it read
    /// and the view it was taken with.
    look: Option<Arc<LookRef>>,
    /// The lines shown, as the follower follows them, and the look the translations shown come from.
    targets: (u64, Vec<Target>),
    /// The view and each line at the follower's latest frame, and when it was handed over.
    seen: Option<(Arc<ViewNow>, Instant)>,
    /// The view's turns by the frames' time, the last few seconds (the follower's): where it looked when a look's picture was taken.
    poses: VecDeque<(f64, Pose)>,
    /// The view moved since the last look (the patches: [`Motion`]), for when the follower does not follow the view.
    moving: bool,
    status: TranslateStatus,
    /// The built-in translator's model, when it is the one translating (batch 1203).
    model: vr_translate::ModelTrack,
    /// Primary mouse-driven view prediction fused with optical correction and calibration (batch 1210).
    fusion: Arc<Mutex<MouseViewFusion>>,
    /// Live menu/overlay context read on every Raw Input `WM_INPUT` packet.
    gate_ctx: Arc<GateContext>,
    /// Raw mouse packet counters drained each overlay turn for the flight recorder.
    counters: Arc<MouseCounters>,
    /// Optional numeric-only flight recorder (off by default; enabled via Record two minutes or Beta feedback).
    flight: Option<Arc<DeskFlight>>,
    /// Latest measured WGC capture age and optical tracking cost (milliseconds).
    opt_capture_ms: f32,
    opt_track_ms: f32,
    /// Independent optical-only pose from `ViewTracker` (not fused), so flight logs expose mouse drift/error.
    optical_pose: Pose,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            view_generation: 0,
            window: None,
            camera: false,
            pid: 0,
            paused: false,
            settings: None,
            scene: None,
            look: None,
            targets: (0, Vec::new()),
            seen: None,
            poses: VecDeque::new(),
            moving: false,
            status: TranslateStatus::default(),
            model: vr_translate::ModelTrack::default(),
            fusion: Arc::new(Mutex::new(MouseViewFusion::new(VrchatInputConfig::default(), None))),
            gate_ctx: Arc::new(GateContext::default()),
            counters: Arc::new(MouseCounters::default()),
            flight: None,
            opt_capture_ms: 0.0,
            opt_track_ms: 0.0,
            optical_pose: Pose::default(),
        }
    }
}

/// What shows a translation: a window of ours on the screen, or, in the replay of a recording ([`tests::replay_a_recording`]), its picture drawn over a frame.
pub(crate) trait Surface: Sized {
    /// One of `px` pixels, not showing yet.
    fn made(px: [u32; 2]) -> Option<Self>;
    /// Its picture: premultiplied RGBA of its size.
    fn show(&mut self, premultiplied: &[u8]);
    fn px(&self) -> [u32; 2];
    /// Showing with its corner at `at` (screen pixels), at `alpha` of 255.
    fn put(&mut self, at: POINT, alpha: u8);
    /// Showing a clipped sub-rectangle (`src` offset and `size` pixels inside this surface) at screen position `at`.
    fn put_clipped(&mut self, at: POINT, src: [u32; 2], size: [u32; 2], alpha: u8) {
        let _ = (src, size);
        self.put(at, alpha);
    }
    /// The same of its picture drawn `full` pixels large ([`Labels::by_lines`]: `src` and `size` are of those).
    fn put_grown(&mut self, at: POINT, src: [u32; 2], size: [u32; 2], full: [u32; 2], alpha: u8) {
        let _ = full;
        self.put_clipped(at, src, size, alpha);
    }
    fn take_down(&mut self);
}

/// A translation on the screen: its window, the line it shows, where.
struct Shown<W> {
    window: W,
    track: u64,
    picture: Arc<Painted>,
    /// The outline its picture is drawn along (its window's pixels as laid out), a line seen slanted.
    outline: Option<[[f32; 2]; 4]>,
    /// Its middle's direction in the world (rotation needs no depth, so pure rotation reprojects exactly), and its size in pixels.
    dir: V3,
    /// That direction as the newest look that read it had it: where its picture is to be cut from that look ([`Labels::by_lines`]).
    read_dir: V3,
    /// Estimated distance to the text surface (metres; refined by parallax where available).
    depth_m: f32,
    px: [u32; 2],
    /// The direction it last showed at.
    shown_dir: Option<V3>,
    alpha: f32,
    to: f32,
    /// True once this cover has been visible on screen; returning into view after looking away shows immediately at full alpha.
    ever_shown: bool,
    /// True while rotated off the client viewport (kept alive in world space during the grace period).
    away: bool,
    /// Seconds elapsed since this track was last genuinely read by OCR (independent of optical hits).
    since_read: f32,
    /// Seconds elapsed while visible on screen with neither a genuine OCR read nor a fresh high-confidence NCC hit.
    visible_unconfirmed: f32,
    /// Set when walking occurred while this anchor was off-screen or when visible confirmation expired;
    /// requires a fresh OCR read before showing again.
    needs_reconfirm: bool,
    /// Seconds its line was looked for in the frames and not found ([`Labels::by_lines`]); a new one counts as not found.
    lost: f32,
    /// How large it is drawn, of `px`: its line grew since its look, walked up to ([`Labels::by_lines`]).
    grown: f32,
    /// Whoever plays walked since it was last read: where the picture's edge cuts its line, nothing tells where that is now.
    strayed: bool,
}

/// Cover counts produced by [`Labels::animate`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AnimateCounts {
    pub shown: u32,
    pub clipped: u32,
    pub away: u32,
}

/// The translations showing, each on its surface: placed from each scene, put where the follower has their lines in the world and the view will look when
/// the screen next shows them, faded in and out.
pub(crate) struct Labels<W> {
    shown: Vec<Shown<W>>,
    /// The frames alone tell the view ([`MOUSE_TELLS`] is not so), and what they show as its turn may be a step of whoever walks: each translation goes where its own line was
    /// found, and goes away while that is looked for and not found.
    by_lines: bool,
}

impl<W> Default for Labels<W> {
    fn default() -> Self {
        Self { shown: Vec::new(), by_lines: false }
    }
}

/// The desktop's translations: the reading thread and the follower while Translation is on, and a window for each translation shown.
#[derive(Default)]
pub struct Host {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Threads turned off that may still be in a look: joined once they end, never waited for.
    retired: Vec<std::thread::JoinHandle<()>>,
    labels: Labels<PanelWindow>,
    last_turn: Option<Instant>,
    status_sent: Option<(Instant, TranslateStatus)>,
    /// How long the state reported has lasted.
    stage: vr_translate::StageClock,
    remote_set: bool,
    /// Last observed VRChat scene identity `(world_id, instance, in_world, pid, moves_count)`.
    place: Option<(Option<String>, Option<String>, bool, Option<u32>, u64)>,
    /// VRChat's window, and the part read (size, corner), the translations shown were placed in.
    placed_in: Option<(isize, [u32; 2], [u32; 2])>,
    /// When VRChat's camera panel was last read with its Translate tile on: the reader stays loaded a while after it closed, as in a headset.
    camera_seen: Option<Instant>,
    /// The look the translations shown come from, and the view it was taken with.
    placed_look: u64,
    last_hidden: bool,
    placed_view: Option<EyeView>,
    follower: Option<std::thread::JoinHandle<()>>,
    /// Since when On has waited for the last reader to finish.
    ending_since: Option<Instant>,
    /// How far ahead translations were put, and how far behind the follower's frames were, for the log.
    timing: PresentTally,
    /// Passive Windows Raw Input listener (`RIDEV_INPUTSINK`) alive while desktop translation runs.
    raw_mouse: Option<RawMouse>,
    /// Whether [`Self::raw_mouse`] was asked for (Follow mouse turns on, this session): a listener that failed to start is not retried every turn.
    mouse_wanted: bool,
    /// Cached VRChat registry preferences (`VRC_MOUSE_SENSITIVITY`, `VRC_INVERTED_MOUSE`, `FIELD_OF_VIEW`).
    vrc_config: VrchatInputConfig,
    vrc_config_checked: Option<Instant>,
    /// Calibration persistence tracking.
    saved_cal_gen: u64,
    cal_saved_at: Option<Instant>,
    /// Flight recorder state check throttle (1 s).
    flight_checked: Option<Instant>,
    flight: Option<Arc<DeskFlight>>,
    /// The mouse's counts (x, y, packets) of turns the flight recorder did not write yet.
    flight_carry: (i32, i32, u32),
    /// Covers held back while the mouse and the frames disagree on the view.
    doubt: DoubtHold,
    /// When the mouse's ten seconds were last written to the log, and the host's turns held back by [`DoubtHold`] since.
    mouse_noted: Option<Instant>,
    held_turns: u32,
}

/// Overlay/VRChat menu state supplied by the desktop loop for raw-mouse gating.
#[derive(Clone, Copy, Debug, Default)]
pub struct MenuGate {
    /// VRChat's Quick Menu or Action Wheel is open (or menu watcher is still verifying).
    pub vrchat_menu_open: bool,
    /// An N4N0 overlay menu/sheet, focused text field, or Left-Alt pointer hook is active.
    pub n4n0_menu_open: bool,
    /// The desktop menu watcher transitioned from watching/open back to resting.
    pub menu_settled: bool,
    /// The player is walking / translating (WASD/arrows or OSC avatar speed > 0).
    pub walking: bool,
}

/// Where VRChat's window is this turn, for [`Host::update`].
#[derive(Clone, Copy, Debug)]
pub struct OnScreen {
    pub window: WindowId,
    /// Its client area's corner on the screen, and its size.
    pub origin: Pos2,
    pub client: Vec2,
    /// VRChat's process.
    pub pid: u32,
}

impl Host {
    /// A turn of the desktop's loop: on or off as the setting says, VRChat's window where it is (`None`: not on the screen), `covered` while a menu of VRChat's or
    /// ours is up, `camera` VRChat's camera panel while ours show round it (its rim's outside, client pixels). With the camera's Translate tile on, its picture is
    /// read and translated, Translation itself on or not (batch 1206, as in a headset). Never waits.
    pub fn update(&mut self, snap: &Snapshot, backend: &Ctl, on: Option<OnScreen>, covered: bool, camera: Option<Rect>, gate_in: MenuGate) {
        self.retired.retain(|t| !t.is_finished());
        let whole = reads_window(&snap.settings.translate);
        let camera_on = snap.settings.translate.camera && orbiters_core::here::HERE.window_text;
        let picture = camera.filter(|_| camera_on).zip(on).and_then(|(panel, o)| camera_area(panel, o.client));
        if picture.is_some() {
            self.camera_seen = Some(Instant::now());
        }
        let wanted = whole || (camera_on && self.camera_seen.is_some_and(|at| at.elapsed() < CAMERA_KEEP));
        if !wanted {
            if self.thread.is_some() {
                self.stop_thread();
            }
            self.labels.clear();
            // The model is let go once the thread ends (within a look and a decoder step): the page sees it go (batch 1203).
            let model = self.shared.locked().model.now(ROLE);
            self.report(backend, TranslateStatus { model, ending: !self.retired.is_empty(), ..Default::default() });
            return;
        }
        let world = &snap.vrchat.world;
        let place_now = (world.world_id.clone(), world.instance.clone(), world.in_world, snap.vrchat.pid, world.moves.count);
        let place_changed = self.place.as_ref().is_some_and(|prev| *prev != place_now);
        self.place = Some(place_now);
        if !self.remote_set {
            // Orbiters' translation service through the desktop service, which holds the account's credential (as the VR overlay does).
            let backend = backend.clone();
            *vr_translate::REMOTE.locked() = Some(Arc::new(move |batch: &orbiters_translate::provider::Batch| backend.translate(batch.clone()).map_err(Into::into)));
            self.remote_set = true;
        }
        if self.thread.is_none() {
            // Turned on again while the last reader finishes (its look, its model): it goes first, so that two models are never in
            // memory at once (batch 1208): see [`vr_translate::last_reader_waits`].
            let model = self.shared.locked().model.now(ROLE);
            let holds = model.as_ref().is_some_and(|m| m.held != crate::state::ModelHeld::Released);
            if vr_translate::last_reader_waits(!self.retired.is_empty(), holds, &mut self.ending_since, Instant::now()) {
                self.report(backend, TranslateStatus { state: TranslateState::Starting, ending: true, model, ..Default::default() });
                return;
            }
            self.start();
        }
        let now = Instant::now();
        let dt = self.last_turn.map_or(0.0, |t| (now - t).as_secs_f32());
        self.last_turn = Some(now);
        let t_now = timing::seconds();

        // Periodically re-read VRChat's PlayerPrefs (sensitivity, invert-Y, FOV) so live changes take effect.
        if self.vrc_config_checked.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            self.vrc_config_checked = Some(now);
            let cfg = read_vrchat_input_config();
            if cfg != self.vrc_config {
                self.vrc_config = cfg;
                let fusion = self.shared.locked().fusion.clone();
                fusion.locked().set_config(cfg);
            }
        }

        // The part read: the camera's picture, else the whole window; neither (the camera closed a moment ago, Translation itself off): nothing read or shown.
        let area = on.map(|o| match picture {
            Some(a) => a,
            None => [0, 0, o.client.x.max(0.0) as u32, o.client.y.max(0.0) as u32],
        });
        let now_in = on.zip(area).map(|(o, a)| (o.window.0 as isize, [a[2], a[3]], [a[0], a[1]]));

        // Flight recorder (off by default): controlled by existing diagnostics switches (Record two minutes or Beta feedback).
        self.update_flight(snap, now_in.map(|(_, c, _)| c).unwrap_or([0, 0]), t_now);

        let hide = covered || on.is_none() || (picture.is_none() && !whole);
        let (scene, look_ref, moving, mut status, seen, frames, fusion, gate_ctx, counters, opt_cap_ms, opt_trk_ms, optical_pose) = {
            let mut s = self.shared.locked();
            if place_changed || now_in != self.placed_in || hide != self.last_hidden {
                s.view_generation = s.view_generation.wrapping_add(1);
                s.scene = None;
                s.look = None;
                s.seen = None;
                s.poses.clear();
                s.targets.1.clear();
                s.optical_pose = Pose::default();
                self.placed_view = None;
                self.placed_look = 0;
            }
            self.last_hidden = hide;
            s.window = now_in;
            s.camera = picture.is_some();
            s.pid = on.map_or(0, |o| o.pid);
            s.paused = covered || (picture.is_none() && !whole);
            s.settings = Some((snap.settings.translate.clone(), vr_translate::target(&snap.settings)));
            (
                s.scene.take(),
                s.look.clone(),
                s.moving,
                TranslateStatus { model: s.model.now(ROLE), ..s.status.clone() },
                s.seen.clone(),
                if MOUSE_TELLS { Vec::new() } else { s.poses.iter().rev().take(FRAMES_TIMED).copied().collect() },
                s.fusion.clone(),
                s.gate_ctx.clone(),
                s.counters.clone(),
                s.opt_capture_ms,
                s.opt_track_ms,
                s.optical_pose,
            )
        };

        // Update live gate context for the Raw Input thread before projecting.
        if let Some(o) = on {
            gate_ctx.set_window(o.window.0 as isize, [o.origin.x.round() as i32, o.origin.y.round() as i32, o.client.x.round() as i32, o.client.y.round() as i32]);
        } else {
            gate_ctx.set_window(0, [0; 4]);
        }
        // The mouse is listened to only while VRChat's window is in front with its own view translated (not the camera's picture): moving it in
        // another program wakes nothing of ours.
        let front = on.is_some_and(|o| system::in_front(o.window));
        self.follow_mouse(snap.settings.translate.follow_mouse, &fusion, &gate_ctx, &counters);
        gate_ctx.want_input(self.raw_mouse.is_some() && front && whole && picture.is_none());
        if gate_in.walking {
            fusion.locked().walked_at(t_now);
            self.labels.walked();
        }
        if gate_in.menu_settled {
            gate_ctx.confirmed_menu_settled();
        }
        gate_ctx.set_menus(gate_in.vrchat_menu_open || covered, gate_in.n4n0_menu_open, picture.is_some(), self.labels.has_visible_covers());

        // A menu over the view, another window, another size, a world/instance change, the camera's picture or the window:
        // what showed was for a view that may not be there when it comes back (verify-r15).
        if hide || place_changed || now_in != self.placed_in {
            self.labels.clear();
            if place_changed || now_in != self.placed_in {
                fusion.locked().reset_view();
            } else if hide {
                fusion.locked().pause();
            }
            self.placed_in = now_in;
        }
        if let Some((scene, view, look)) = scene.filter(|_| !hide) {
            self.labels.place(&scene.quads, &view);
            if let Some(l) = look_ref.as_ref().filter(|l| l.no == look && look != self.placed_look) {
                self.labels.confirm_read(&l.read);
            }
            self.placed_look = look;
            self.placed_view = Some(view);
        }
        // What the follower follows: the lines showing, where they are in the world.
        let targets = self.labels.targets();
        {
            let mut s = self.shared.locked();
            if s.targets.0 != self.placed_look || s.targets.1 != targets {
                s.targets = (self.placed_look, targets);
            }
        }
        // Advance smooth optical drift blending and predict the view for the exact next DWM refresh
        // (delayed by calibrated game latency when the overlay would otherwise lead VRChat).
        let shows_at = timing::shows_at();
        let client_h = now_in.map_or(0, |(_, c, _)| c[1]);
        let (pred_pose, fov_deg, corr_now, pending_now, dpc_now, lag_ms_now, speed_now, held) = {
            let mut fu = fusion.locked();
            // The mouse and the frames disagree on the view by more than a cover's slip: covers are held back, and the correction (unseen meanwhile)
            // is applied at once, so that they come back on their text. Not for the camera's picture, which the frames alone follow.
            let px_per_rad = if client_h > 0 { Lens::new([1, client_h], fu.fov_v_deg()).f() } else { 0.0 };
            let held = MOUSE_TELLS && !hide && picture.is_none() && self.doubt.step(fu.doubt_rad() * px_per_rad, t_now);
            if held {
                fu.absorb_pending();
            }
            fu.tick_blend(t_now, dt);
            let p = fu.pose_for_present(t_now, shows_at);
            (p, fu.fov_v_deg(), fu.applied_correction(), fu.pending_correction(), fu.deg_per_count_x(), (fu.game_latency_s() * 1000.0) as f32, fu.angular_speed(t_now), held)
        };
        let client_u32 = now_in.map(|(_, c, _)| c);
        let client = client_u32.map(|c| [c[0] as f32, c[1] as f32]);
        let origin = on.zip(now_in).map(|(o, (_, _, at))| pos2(o.origin.x + at[0] as f32, o.origin.y + at[1] as f32));
        let fresh = seen.filter(|(v, at)| at.elapsed() < FOLLOW_FRESH && v.lens.is_some_and(|l| Some(l.size) == client)).map(|(v, _)| v);

        // Primary mouse+optical fused view for main window; optical follower alone for detached camera panel.
        let live_view = match (client_u32, picture.is_some()) {
            (Some(c), false) if MOUSE_TELLS && c[0] > 0 && c[1] > 0 => Some((pred_pose, Lens::new(c, fov_deg), fresh.as_deref())),
            (Some(_), _) => fresh.as_deref().and_then(|v| v.lens.map(|l| (if MOUSE_TELLS { v.pose_at(shows_at, MOST_AHEAD_S) } else { pose_by_frames(&frames, timing::seconds(), shows_at).unwrap_or(v.pose) }, l, Some(v)))),
            _ => None,
        };
        // (a recording says where translations were drawn: without the mouse, where the frames alone put the view)
        let drawn = if MOUSE_TELLS { pred_pose } else { live_view.as_ref().map_or(pred_pose, |v| v.0) };
        let draw_began = Instant::now();
        let counts = self.labels.animate_fused(dt, hide, held, moving, live_view, self.placed_view.as_ref(), origin, client_u32.unwrap_or([0, 0]));
        gate_ctx.has_covers.store(self.labels.has_visible_covers(), Ordering::Relaxed);
        let draw_ms = draw_began.elapsed().as_secs_f32() * 1000.0;
        let present_ms = ((shows_at - timing::seconds()) * 1000.0).max(0.0) as f32;

        // Measure and log all four latency components (capture, tracking, draw, present) + game lag.
        // Drain per-period raw-mouse counters on every turn while recording so counts never bleed across turns.
        // Turns not written (no translation showing) keep their counts for the next one written, so that a recording holds all the mouse moved.
        let drained = self.flight.as_ref().map(|_| {
            let (mx, my, packets, gate_bits) = counters.take();
            let c = &mut self.flight_carry;
            (c.0 + mx, c.1 + my, c.2 + packets, gate_bits)
        });
        self.flight_carry = drained.map_or((0, 0, 0), |(mx, my, packets, _)| (mx, my, packets));
        if !hide && !self.labels.shown.is_empty() {
            let lat = LatencyParts { capture_ms: opt_cap_ms, track_ms: opt_trk_ms, draw_ms, present_ms };
            self.timing.turn_parts(lat, lag_ms_now, speed_now, dpc_now, fov_deg);
            self.timing.note_every(Duration::from_secs(10));
            if let (Some(flight), Some((mx, my, packets, gate_bits))) = (&self.flight, drained) {
                self.flight_carry = (0, 0, 0);
                let gate_open = gate_bits == orbiters_translate::mouse_view::GateState::OPEN.bits();
                let opt_pose = [optical_pose.yaw, optical_pose.pitch];
                flight.push(FlightRec::Frame {
                    t: t_now,
                    t_present: shows_at,
                    gate_bits,
                    gate_open,
                    mx,
                    my,
                    packets,
                    pred: [drawn.yaw, drawn.pitch],
                    opt: opt_pose,
                    corr: corr_now,
                    pending: pending_now,
                    fov: fov_deg,
                    dpc: dpc_now,
                    lag_ms: lag_ms_now,
                    lat,
                    covers: self.labels.shown.len() as u32,
                    shown: counts.shown,
                    clipped: counts.clipped,
                    away: counts.away,
                });
            }
        }

        // Persist updated calibration occasionally (never in tests without an active start).
        self.maybe_save_calibration(&fusion);
        self.held_turns += u32::from(held);
        if self.mouse_noted.is_none_or(|at| at.elapsed() >= Duration::from_secs(10)) {
            self.mouse_noted = Some(Instant::now());
            let (seen, accepted, gate_held) = counters.take_log();
            if seen > 0 || self.held_turns > 0 {
                vr_translate::note(&format!(
                    "desktop mouse: {seen} packets, {accepted} taken as the view's turn, {gate_held} held back by the gate with the cursor locked; covers held back {} turns while the mouse and the frames disagreed", // i18n: not shown (a log's line)
                    self.held_turns
                ));
            }
            self.held_turns = 0;
        }

        status.shown = counts.shown;
        status.recording_s = self.flight.as_ref().and_then(|f| f.recording_left_s());
        self.shared.locked().status.shown = counts.shown;
        self.report(backend, status);
    }

    /// True while visible covers exist AND either the view is actively moving (mouse or optical) or a cover is
    /// fading: the desktop loop then waits for the predicted display refresh. False while still or when
    /// all anchors are off-screen so the overlay idles on its normal timed turn.
    pub fn needs_display_rate(&self) -> bool {
        if self.labels.animating() {
            return true;
        }
        if !self.labels.has_visible_covers() {
            return false;
        }
        let s = self.shared.locked();
        if !MOUSE_TELLS {
            return s.seen.as_ref().is_some_and(|(v, at)| at.elapsed() < FOLLOW_FRESH && (v.rate[0].hypot(v.rate[1]) > TURNS_RAD_S || v.step.moved_px > MOVES_PX));
        }
        let fusion = s.fusion.clone();
        drop(s);
        let active = fusion.locked().is_active(timing::seconds());
        active
    }

    /// Sleeps up to `max_wait` while idle, waking immediately (<1 ms) when Raw Input delivers an
    /// accepted mouse delta while covers exist.
    #[cfg(windows)]
    pub fn wait_idle(&self, max_wait: Duration) {
        if let Some(raw) = &self.raw_mouse {
            raw.wait_idle(max_wait);
        } else {
            std::thread::sleep(max_wait);
        }
    }

    fn update_flight(&mut self, snap: &Snapshot, client: [u32; 2], t_now: f64) {
        let want_beta = snap.settings.mismatch.buttons;
        if let Some(f) = &self.flight {
            if f.flag_expired() && !want_beta {
                self.flight = None;
                self.shared.locked().flight = None;
            } else if f.flag_until.is_none() && !want_beta {
                self.flight = None;
                self.shared.locked().flight = None;
            }
        }
        if self.flight_checked.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.flight_checked = Some(Instant::now());
        let flag = orbiters_core::paths::logs_dir().join(crate::translate_words::RECORD_FLAG);
        let want_flag = flag.is_file();
        if (want_flag || want_beta) && self.flight.is_none() {
            let until = want_flag.then(|| Instant::now() + FLAG_RECORD_FOR);
            if let Some(rec) = DeskFlight::start_in(DeskFlight::flight_dir(), want_flag.then_some(flag), until) {
                let rec = Arc::new(rec);
                let (dpc, lag_ms) = {
                    let fu = self.shared.locked().fusion.clone();
                    let fu = fu.locked();
                    (fu.deg_per_count_x(), (fu.game_latency_s() * 1000.0) as f32)
                };
                rec.push(FlightRec::Start {
                    t: t_now,
                    vrc_sens: self.vrc_config.effective_sensitivity(),
                    vrc_fov: self.vrc_config.effective_fov_deg(),
                    vrc_invert: self.vrc_config.invert_y,
                    dpc,
                    lag_ms,
                    client,
                });
                let mut s = self.shared.locked();
                s.counters.take();
                s.flight = Some(rec.clone());
                self.flight = Some(rec);
            }
        }
    }

    fn maybe_save_calibration(&mut self, fusion: &Arc<Mutex<MouseViewFusion>>) {
        if self.cal_saved_at.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return;
        }
        let (gen, cal) = {
            let fu = fusion.locked();
            (fu.calibration_generation(), fu.confirmed_calibration())
        };
        if let Some(cal) = cal.filter(|_| gen != self.saved_cal_gen) {
            save_calibration(&calibration_path(), &cal);
            self.saved_cal_gen = gen;
            self.cal_saved_at = Some(Instant::now());
        }
    }

    /// Each translation showing laid again, in order: where ours lie changed ([`super::desktop::stack`]).
    #[cfg(windows)]
    pub fn raise(&self) {
        for w in self.windows() {
            w.raise();
        }
    }

    /// The windows of the translations showing: they lie with ours ([`super::desktop::stack`]).
    pub fn windows(&self) -> impl Iterator<Item = &PanelWindow> {
        self.labels.shown.iter().map(|s| &s.window).filter(|w| w.presented())
    }

    fn start(&mut self) {
        system::begins();
        self.labels.by_lines = !MOUSE_TELLS;
        self.stop = Arc::new(AtomicBool::new(false));
        let cfg = read_vrchat_input_config();
        let saved_cal = load_calibration(&calibration_path());
        self.vrc_config = cfg;
        self.vrc_config_checked = Some(Instant::now());
        let fusion = Arc::new(Mutex::new(MouseViewFusion::new(cfg, saved_cal)));
        self.saved_cal_gen = fusion.locked().calibration_generation();
        self.cal_saved_at = Some(Instant::now());
        let gate_ctx = Arc::new(GateContext::default());
        let counters = Arc::new(MouseCounters::default());
        let status = TranslateStatus { state: TranslateState::Starting, ..Default::default() };
        self.shared = Arc::new(Mutex::new(Shared { status, fusion: fusion.clone(), gate_ctx: gate_ctx.clone(), counters: counters.clone(), ..Default::default() }));
        let (shared, stop) = (self.shared.clone(), self.stop.clone());
        self.thread = std::thread::Builder::new().name("desk translate".into()).spawn(move || run(&shared, &stop)).ok(); // i18n: not shown (a thread's name)
        if self.thread.is_none() {
            return;
        }
        let (shared, stop) = (self.shared.clone(), self.stop.clone());
        self.follower = std::thread::Builder::new().name("desk translate follow".into()).spawn(move || follow_run(&shared, &stop)).ok(); // i18n: not shown (a thread's name)
    }

    /// Follow mouse turns on: the mouse listener runs (registered only while [`GateContext::want_input`]). Off: no listener at all, so no registration,
    /// no gate work and nothing learnt from the mouse; what it moved and had not yet been confirmed by the frames is dropped.
    fn follow_mouse(&mut self, on: bool, fusion: &Arc<Mutex<MouseViewFusion>>, gate_ctx: &Arc<GateContext>, counters: &Arc<MouseCounters>) {
        if on == self.mouse_wanted {
            return;
        }
        self.mouse_wanted = on;
        if on {
            self.raw_mouse = RawMouse::start(fusion.clone(), gate_ctx.clone(), counters.clone());
        } else {
            gate_ctx.want_input(false);
            self.raw_mouse = None;
            fusion.locked().pause();
        }
    }

    fn stop_thread(&mut self) {
        self.last_turn = None;
        self.placed_view = None;
        self.placed_look = 0;
        self.placed_in = None;
        self.last_hidden = false;
        let fusion = self.shared.locked().fusion.clone();
        let (gen, cal) = {
            let fu = fusion.locked();
            (fu.calibration_generation(), fu.confirmed_calibration())
        };
        if let Some(cal) = cal.filter(|_| gen != self.saved_cal_gen) {
            save_calibration(&calibration_path(), &cal);
            self.saved_cal_gen = gen;
        }
        self.raw_mouse = None;
        self.mouse_wanted = false;
        self.flight = None;
        self.shared.locked().flight = None;
        self.stop.store(true, Ordering::Relaxed);
        vr_translate::stop_downloads();
        if let Some(t) = self.thread.take() {
            self.retired.push(t);
        }
        if let Some(t) = self.follower.take() {
            self.retired.push(t);
        }
    }

    fn report(&mut self, backend: &Ctl, mut status: TranslateStatus) {
        self.stage.stamp(&mut status);
        let due = self.status_sent.as_ref().is_none_or(|(at, last)| *last != status && at.elapsed() >= Duration::from_millis(500));
        if due {
            backend.translate_status(status.clone());
            self.status_sent = Some((Instant::now(), status));
        }
    }
}

/// The part of the client area of `client` pixels that VRChat's camera panel shows its picture in, its rim's outside at `panel` ([`super::detect::CAMERA_PANEL`]):
/// inside the rim (8 pixels of its 616 wide, as [`super::detect`] measured it) and a pixel more. `None` when it is not wholly in the window, or too small to read.
fn camera_area(panel: Rect, client: Vec2) -> Option<[u32; 4]> {
    let rim = (panel.width() * 8.0 / super::detect::CAMERA_PANEL[0]).round().max(3.0) + 1.0;
    let inner = panel.shrink(rim);
    let (x0, y0) = (inner.min.x.ceil(), inner.min.y.ceil());
    let (x1, y1) = (inner.max.x.floor(), inner.max.y.floor());
    (x0 >= 0.0 && y0 >= 0.0 && x1 <= client.x && y1 <= client.y && x1 - x0 >= 160.0 && y1 - y0 >= 90.0).then(|| [x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32])
}

/// Where a quad shows on the screen: its window's middle direction, estimated depth, its size, and, a line seen slanted (narrower at its far end), its corners in the
/// window's pixels, along which its picture is drawn.
struct LabelAt {
    dir: V3,
    depth_m: f32,
    px: [u32; 2],
    outline: Option<[[f32; 2]; 4]>,
}

/// True when a projected quad lies within (or barely touching) the look's viewport without
/// extreme grazing-frustum perspective blowup.
fn in_viewport(middle: [f32; 2], size: [f32; 2], view: &EyeView) -> bool {
    let [vw, vh] = view.size;
    middle[0].is_finite()
        && middle[1].is_finite()
        && size[0].is_finite()
        && size[1].is_finite()
        && middle[0] >= -0.05 * vw
        && middle[0] <= 1.05 * vw
        && middle[1] >= -0.05 * vh
        && middle[1] <= 1.05 * vh
        && size[0] <= vw
        && size[1] <= vh
}

/// The middle's direction of a quad seen from the eye at the origin, and its size in pixels of a view of `f` pixels a unit tangent.
fn quad_on_screen(q: &Quad, view: &EyeView) -> Option<LabelAt> {
    let c = geometry::origin(&q.pose);
    let d = geometry::norm(c);
    if d <= 1e-4 {
        return None;
    }
    let towards = |middle: [f32; 2]| {
        let ray = view.ray(middle).1;
        geometry::scale(ray, 1.0 / geometry::norm(ray).max(1e-6))
    };
    let f = view.pixels_per_radian();
    let nom = [q.width / d * f, q.height / d * f];
    let max_dim = (nom[0].hypot(nom[1]) * 2.0).max(32.0);
    // Batch 1209 (Enzo's board at an angle): a line seen slanted gets a window as large as its outline's box, its picture drawn along the outline, clear
    // about it; an upright window left one end's letters standing out above it and the other's below.
    // Guard against near-plane grazing blowups when an off-screen track is still barely in front of z = 0.
    if let Some(outline) = q.outline_from(view).and_then(|o| orbiters_translate::paint::slanted_cover(&o)) {
        let (lo, hi) = outline.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
        let (lo, hi) = ([lo[0].floor(), lo[1].floor()], [hi[0].ceil(), hi[1].ceil()]);
        let mid = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        let size = [(hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0)];
        if size[0] <= max_dim && size[1] <= max_dim && in_viewport(mid, size, view) {
            let px = [size[0] as u32, size[1] as u32];
            let outline = outline.map(|p| [p[0] - lo[0], p[1] - lo[1]]);
            return Some(LabelAt { dir: towards(mid), depth_m: d, px, outline: Some(outline) });
        }
    }
    // As large as it is seen in the look's picture, about the middle of its outline there (batch 1209): off the picture's
    // middle a line is larger than its angle times the pixels a radian, and a window that size about its centre's direction
    // left the line's ends standing out, more on one side.
    let (dir, [w, h]) = match q.seen_from(view) {
        Some((middle, size)) if size[0] <= max_dim && size[1] <= max_dim && in_viewport(middle, size, view) => (towards(middle), size),
        _ => (geometry::scale(c, 1.0 / d), [nom[0].min(view.size[0]), nom[1].min(view.size[1])]),
    };
    Some(LabelAt { dir, depth_m: d, px: [w.round().max(1.0) as u32, h.round().max(1.0) as u32], outline: None })
}

/// What a window of `to` pixels shows of `picture`: scaled to it, or drawn along `outline` (its pixels as `px` laid it out, stretched to `to`).
fn window_pixels(picture: &Painted, outline: Option<&[[f32; 2]; 4]>, px: [u32; 2], to: [u32; 2]) -> Vec<u8> {
    let Some(outline) = outline else { return scaled_premultiplied(&picture.rgba, picture.width, picture.height, to) };
    let (sx, sy) = (to[0] as f32 / px[0].max(1) as f32, to[1] as f32 / px[1].max(1) as f32);
    let outline = outline.map(|p| [p[0] * sx, p[1] * sy]);
    let Some((at, size, drawn)) = orbiters_translate::paint::on_outline(&picture.rgba, picture.width, picture.height, &outline) else {
        return scaled_premultiplied(&picture.rgba, picture.width, picture.height, to);
    };
    // Into the window's own pixels (the outline's box may round a pixel off them).
    let mut out = vec![0u8; (to[0] * to[1] * 4) as usize];
    for y in 0..size[1] {
        let ty = at[1] + y as i32;
        if ty < 0 || ty >= to[1] as i32 {
            continue;
        }
        for x in 0..size[0] {
            let tx = at[0] + x as i32;
            if tx < 0 || tx >= to[0] as i32 {
                continue;
            }
            let (s, o) = (((y * size[0] + x) * 4) as usize, ((ty as u32 * to[0] + tx as u32) * 4) as usize);
            out[o..o + 4].copy_from_slice(&drawn[s..s + 4]);
        }
    }
    out
}

/// Whether two outlines are the same within a pixel (both upright, or both slanted with their corners where they were).
fn same_outline(a: Option<&[[f32; 2]; 4]>, b: Option<&[[f32; 2]; 4]>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.iter().zip(b).all(|(p, q)| (p[0] - q[0]).abs() <= 1.0 && (p[1] - q[1]).abs() <= 1.0),
        _ => false,
    }
}

impl<W: Surface> Labels<W> {
    /// The scene's quads onto the windows (`view`: the look they were laid out in): a line keeps its window while it shows; lines no longer wanted fade out.
    fn place(&mut self, quads: &[Quad], view: &EyeView) {
        let wanted: Vec<(&Quad, LabelAt)> = quads.iter().take(MOST_SHOWN).filter_map(|q| quad_on_screen(q, view).map(|o| (q, o))).collect();
        for s in &mut self.shown {
            if !wanted.iter().any(|(q, _)| q.track == s.track) {
                s.to = 0.0;
            }
        }
        for (q, LabelAt { dir, depth_m, px, outline }) in wanted {
            let at = self.shown.iter().position(|s| s.track == q.track);
            // (the frames have it where it is now, which the look, read half a second late, does not)
            let followed = self.by_lines && at.is_some_and(|i| self.shown[i].lost < LOST_HIDE_S);
            if let Some(i) = at {
                self.shown[i].read_dir = dir;
            }
            // If this cover already exists and wasn't cleanly inside the look's viewport (e.g. user
            // looked away or the track grazed the extreme frustum edge while OCR ran elsewhere), keep
            // its existing window/outline/size/direction intact so looking back restores it unchanged.
            if let Some(i) = at {
                if q.seen_from(view).is_none_or(|(mid, sz)| !in_viewport(mid, sz, view)) {
                    let s = &mut self.shown[i];
                    if !Arc::ptr_eq(&s.picture, &q.picture) {
                        let have = s.window.px();
                        s.window.show(&window_pixels(&q.picture, s.outline.as_ref(), s.px, have));
                        s.picture = q.picture.clone();
                    }
                    s.to = 1.0;
                    continue;
                }
            }
            let fresh = |q: &Quad| -> Option<W> {
                let mut window = W::made(px)?;
                window.show(&window_pixels(&q.picture, outline.as_ref(), px, px));
                Some(window)
            };
            match at {
                // About its size (a look reads a line a pixel taller or shorter): the window it has.
                Some(i) if self.shown[i].window.px().iter().zip(px).all(|(a, b)| (*a as f32 - b as f32).abs() <= (0.04 * b as f32).max(2.0)) => {
                    let s = &mut self.shown[i];
                    if !Arc::ptr_eq(&s.picture, &q.picture) || !same_outline(s.outline.as_ref(), outline.as_ref()) {
                        let have = s.window.px();
                        s.window.show(&window_pixels(&q.picture, outline.as_ref(), px, have));
                        s.picture = q.picture.clone();
                        s.outline = outline;
                    }
                    // Blend gently toward fresh OCR re-anchor to avoid 1-2 px jitter; snap only on large relocation (>20 deg).
                    if followed {
                    } else if s.ever_shown && geometry::dot(s.dir, dir) > 0.94 {
                        s.dir = geometry::normalized(geometry::add(geometry::scale(s.dir, 0.7), geometry::scale(dir, 0.3)));
                    } else {
                        s.dir = dir;
                    }
                    s.depth_m = depth_m;
                    s.to = 1.0;
                }
                Some(i) => {
                    // Another size: a window of its size, shown at once where it showed.
                    if let Some(window) = fresh(q) {
                        let was = &mut self.shown[i];
                        was.window.take_down();
                        *was = Shown {
                            window,
                            track: q.track,
                            picture: q.picture.clone(),
                            outline,
                            dir: if followed { was.dir } else { dir },
                            read_dir: dir,
                            depth_m,
                            px,
                            shown_dir: was.shown_dir,
                            alpha: was.alpha,
                            to: 1.0,
                            ever_shown: was.ever_shown,
                            away: was.away,
                            since_read: was.since_read,
                            visible_unconfirmed: was.visible_unconfirmed,
                            needs_reconfirm: was.needs_reconfirm,
                            lost: was.lost,
                            grown: 1.0,
                            strayed: was.strayed,
                        };
                    }
                }
                None => {
                    if let Some(window) = fresh(q) {
                        self.shown.push(Shown {
                            window,
                            track: q.track,
                            picture: q.picture.clone(),
                            outline,
                            dir,
                            read_dir: dir,
                            depth_m,
                            px,
                            shown_dir: None,
                            alpha: 0.0,
                            to: 1.0,
                            ever_shown: false,
                            away: false,
                            since_read: 0.0,
                            visible_unconfirmed: 0.0,
                            needs_reconfirm: false,
                            lost: if self.by_lines { LOST_HIDE_S } else { 0.0 },
                            grown: 1.0,
                            strayed: false,
                        });
                    }
                }
            }
        }
    }

    /// Marks tracks actually read by a fresh OCR pass as confirmed, resetting both independent age timers
    /// and allowing anchors invalidated by walking or visibility timeout to show again.
    fn confirm_read(&mut self, read: &[u64]) {
        for s in &mut self.shown {
            if read.contains(&s.track) {
                s.since_read = 0.0;
                s.visible_unconfirmed = 0.0;
                s.needs_reconfirm = false;
                s.strayed = false;
            }
        }
    }

    /// Invalidates off-screen anchors when the player walked, because a pure direction anchor no longer
    /// matches a translated viewpoint and must be re-checked by OCR before returning at full opacity.
    fn walked(&mut self) {
        for s in self.shown.iter_mut().filter(|s| s.away) {
            s.needs_reconfirm = true;
        }
    }

    /// True while at least one cover is currently visible on screen (not off-screen `away`).
    fn has_visible_covers(&self) -> bool {
        self.shown.iter().any(|s| !s.away && s.shown_dir.is_some())
    }

    /// True while any active visible cover is mid-fade.
    fn animating(&self) -> bool {
        self.shown
            .iter()
            .any(|s| !s.away && !s.needs_reconfirm && s.since_read < AWAY_S as f32 && s.visible_unconfirmed < UNCONFIRMED_VISIBLE_S && (s.alpha - s.to).abs() > 1e-3)
    }

    /// Projects every active cover through the latency-matched fused view `(pose, lens)`, refining each
    /// anchor smoothly from optical per-line parallax when confirmed, clipping at the client edges
    /// instead of dropping, and keeping covers alive across ordinary look-away/look-back within the
    /// grace period.
    ///
    /// Isolated per-line NCC misses during motion do not drop a cover, but both the last genuine OCR
    /// read (`AWAY_S`) and visible confirmation (`UNCONFIRMED_VISIBLE_S`) are timed independently so
    /// stale or walked-past anchors expire cleanly.
    #[allow(clippy::too_many_arguments)]
    fn animate_fused(
        &mut self,
        dt: f32,
        hide: bool,
        held: bool,
        moving: bool,
        live: Option<(Pose, Lens, Option<&ViewNow>)>,
        fallback: Option<&EyeView>,
        origin: Option<Pos2>,
        client: [u32; 2],
    ) -> AnimateCounts {
        let mut counts = AnimateCounts::default();
        let by_lines = self.by_lines;
        for s in &mut self.shown {
            if hide {
                s.alpha = 0.0;
                s.away = false;
                s.shown_dir = None;
                s.window.take_down();
                continue;
            }
            s.since_read += dt;
            if s.since_read >= AWAY_S as f32 {
                s.to = 0.0;
                s.alpha = 0.0;
                s.away = false;
                s.shown_dir = None;
                s.window.take_down();
                continue;
            }
            if held {
                // The view drawn may be wrong (`DoubtHold`): taken down, kept where it is in the world, back at once at full opacity, as from a look away.
                s.window.take_down();
                s.shown_dir = None;
                if s.to > 0.0 {
                    s.away = true;
                    counts.away += 1;
                } else {
                    s.alpha = 0.0;
                    s.away = false;
                }
                continue;
            }
            let projected = match live {
                Some((pose, lens, opt)) => {
                    s.strayed |= opt.is_some_and(|v| v.walked);
                    // Smoothly absorb unambiguous per-line NCC parallax (walking WASD) without ever jumping
                    // or letting low-contrast / clipped matches drag a cover onto an adjacent row.
                    if let Some((v, l)) = opt.filter(|_| by_lines).and_then(|v| v.line(s.track).map(|l| (v, l))) {
                        let age = l.seen_at.map_or(f64::MAX, |at| v.t - at);
                        if age < LINE_FRESH_S && !l.clipped && (s.lost >= LOST_HIDE_S || geometry::dot(s.dir, l.dir) > 0.98) {
                            s.dir = l.dir;
                            (s.visible_unconfirmed, s.lost) = (0.0, 0.0);
                            let grown = l.wide / s.px[0].max(1) as f32;
                            // (a window of another size costs more than one moved: a hundredth is not seen)
                            if (0.4..2.5).contains(&grown) && (grown - s.grown).abs() > 0.012 {
                                s.grown = grown;
                            }
                        } else if l.in_view && !l.clipped && (age <= LINE_FRESH_S || v.ncc_ran > 0 && (l.missed > 0 || s.strayed)) {
                            // Not found, or found far from here: gone in a moment, then where it is found.
                            // (a look alone does not bring it back: whoever walks is elsewhere by the time it is read)
                            s.lost += dt;
                        } else if l.clipped && s.since_read < LOST_HIDE_S {
                            s.lost = 0.0;
                        } else if l.clipped && s.strayed && age > EDGE_S && f64::from(s.since_read) > EDGE_S {
                            // Cut by the picture's edge it is not looked for, and only the view's turn carries it, which is wrong for whoever walked: not for long.
                            s.lost += dt;
                        }
                    } else if let Some(v) = opt {
                        if v.step.moved_px < 12.0 {
                            if let Some(l) = v.line(s.track) {
                                let fresh_hit = !l.clipped
                                    && l.seen_at.is_some_and(|st| (v.t - st).abs() < 0.25)
                                    && l.score >= 0.86;
                                if fresh_hit {
                                    s.visible_unconfirmed = 0.0;
                                    let shift_rad = geometry::dot(s.dir, l.dir).clamp(-1.0, 1.0).acos();
                                    if shift_rad < 0.07 {
                                        let k = (dt / 0.12).clamp(0.05, 0.30);
                                        let blended = geometry::add(geometry::scale(s.dir, 1.0 - k), geometry::scale(l.dir, k));
                                        s.dir = geometry::normalized(blended);
                                    }
                                }
                            }
                        }
                    }
                    lens.project(&pose.rows(), s.dir)
                }
                // (gone as when the view looks away, to be back at once where its line is found)
                .filter(|_| s.lost < LOST_HIDE_S),
                None => {
                    if moving {
                        None
                    } else {
                        fallback.and_then(|view| view.project(s.dir))
                    }
                }
            };
            let full = if by_lines { s.px.map(|v| (v as f32 * s.grown).round().max(1.0) as u32) } else { s.px };
            let clipped = projected.and_then(|c| clip_cover_to_client(c, full, client));
            if clipped.is_some() {
                s.visible_unconfirmed += dt;
                if s.visible_unconfirmed >= UNCONFIRMED_VISIBLE_S {
                    s.needs_reconfirm = true;
                }
                if s.needs_reconfirm {
                    s.alpha = 0.0;
                    s.away = false;
                    s.shown_dir = None;
                    s.window.take_down();
                    continue;
                }
            }
            if let (Some(o), Some(cr)) = (origin, clipped) {
                if s.away && s.ever_shown && s.to > 0.0 {
                    // Returned into view within the grace period: restore immediately at full opacity before OCR.
                    s.alpha = s.to;
                } else {
                    let step = dt / FADE.as_secs_f32();
                    s.alpha = if s.to > s.alpha { (s.alpha + step).min(s.to) } else { (s.alpha - step).max(s.to) };
                }
                s.away = false;
                if s.alpha > 0.0 {
                    let at = POINT { x: o.x.round() as i32 + cr.dst[0], y: o.y.round() as i32 + cr.dst[1] };
                    s.window.put_grown(at, cr.src, cr.size, full, (s.alpha * 255.0).round() as u8);
                    s.shown_dir = Some(s.dir);
                    if s.alpha >= 0.5 {
                        s.ever_shown = true;
                        counts.shown += 1;
                        if cr.clipped {
                            counts.clipped += 1;
                        }
                    }
                } else {
                    s.window.take_down();
                    s.shown_dir = None;
                }
            } else {
                // Anchor rotated off-screen (or behind camera, or no fallback while moving): hide its window
                // cleanly, keeping the anchor alive in world space while `s.to > 0.0`.
                s.window.take_down();
                s.shown_dir = None;
                if live.is_none() && moving {
                    let step = dt / FADE.as_secs_f32();
                    s.alpha = (s.alpha - step).max(0.0);
                    s.away = false;
                } else if s.to > 0.0 {
                    s.away = true;
                    counts.away += 1;
                } else {
                    s.alpha = 0.0;
                    s.away = false;
                }
            }
        }
        self.shown.retain(|s| s.to > 0.0 || s.alpha > 0.0);
        counts
    }

    /// Legacy optical-only animation path kept for A/B comparison in the replay harness and tests.
    #[cfg(test)]
    fn animate(&mut self, dt: f32, hide: bool, moving: bool, seen: Option<(&ViewNow, f64)>, fallback: Option<&EyeView>, origin: Option<Pos2>) -> u32 {
        for s in &mut self.shown {
            let (visible, at) = match seen {
                Some((v, when)) => {
                    let line = v.line(s.track);
                    let dir = line.map_or(s.dir, |l| l.dir);
                    let at = v.lens.and_then(|lens| lens.project(&v.pose_at(when, MOST_AHEAD_S).rows(), dir).map(|c| (c, dir, lens.f())));
                    (line.is_some_and(|l| l.shows(v.t)), at)
                }
                None => (!moving, fallback.and_then(|view| view.project(s.dir).map(|c| (c, s.dir, view.pixels_per_radian())))),
            };
            if let (Some((_, dir, f)), Some(was)) = (at, s.shown_dir) {
                if s.alpha > 0.0 && geometry::dot(dir, was).clamp(-1.0, 1.0).acos() * f > LEAP_PX {
                    s.alpha = 0.0;
                }
            }
            let step = if hide { 1.0 } else { dt / FADE.as_secs_f32() };
            let to = if hide || !visible || at.is_none() { 0.0 } else { s.to };
            s.alpha = if to > s.alpha { (s.alpha + step).min(to) } else { (s.alpha - step).max(to) };
            match (origin, at) {
                (Some(o), Some((c, dir, _))) if s.alpha > 0.0 => {
                    let at = POINT { x: (o.x + c[0] - s.px[0] as f32 / 2.0).round() as i32, y: (o.y + c[1] - s.px[1] as f32 / 2.0).round() as i32 };
                    s.window.put(at, (s.alpha * 255.0).round() as u8);
                    s.shown_dir = Some(dir);
                }
                _ => {
                    s.window.take_down();
                    if s.alpha == 0.0 {
                        s.shown_dir = None;
                    }
                }
            }
        }
        self.shown.retain(|s| s.to > 0.0 || s.alpha > 0.0);
        self.shown.iter().filter(|s| s.alpha > 0.5).count() as u32
    }

    fn clear(&mut self) {
        for s in &mut self.shown {
            s.window.take_down();
        }
        self.shown.clear();
    }

    /// What the follower follows: the lines wanted, their direction as placed and their size.
    fn targets(&self) -> Vec<Target> {
        self.shown.iter().filter(|s| s.to > 0.0).map(|s| Target { track: s.track, dir: if self.by_lines { s.read_dir } else { s.dir }, size: [s.px[0] as f32, s.px[1] as f32] }).collect()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        vr_translate::stop_downloads();
    }
}

/// What a look read, followed (and so asked of the translator) only while translation is still wanted: turned off during the read, nothing is. `None` then.
#[allow(clippy::too_many_arguments)]
fn follow_unless_stopped(
    core: &mut Core,
    stop: &AtomicBool,
    now: f64,
    look: &orbiters_translate::pipeline::Look,
    lines: orbiters_translate::pipeline::ReadLines,
    timings: orbiters_translate::pipeline::Timings,
    gaze: ([f32; 3], [f32; 3]),
) -> Option<orbiters_translate::core::Scene> {
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    Some(core.follow(now, look, lines, timings, gaze))
}

/// Publishes an OCR scene (and optional look reference) into `shared` ONLY if `view_generation`
/// still matches the `epoch` captured before reading began, rejecting late results from a former scene.
fn publish_scene_if_current(
    shared: &Mutex<Shared>,
    epoch: u64,
    scene: orbiters_translate::core::Scene,
    view: EyeView,
    look_no: u64,
    look_ref: Option<Arc<LookRef>>,
) -> bool {
    let mut s = shared.locked();
    if s.view_generation != epoch {
        return false;
    }
    if let Some(l) = look_ref {
        s.look = Some(l);
    }
    s.scene = Some((scene, view, look_no));
    true
}

/// How many of the game's last frames tell how long one lasts ([`frames_ahead`]).
const FRAMES_TIMED: usize = 8;
/// ...and how many of its last steps tell the next.
const STEPS_TIMED: usize = 2;
/// At most this far ahead, in whole frames of the game: the time from the game's frame to a translation moved for it, with a frame of the slowest games.
const MOST_AHEAD_BY_FRAMES_S: f64 = 0.1;
/// A view that turns faster than this, or whose picture moves by more than that from one frame to the next, moves its translations at each of the screen's frames.
const TURNS_RAD_S: f32 = 0.01;
const MOVES_PX: f32 = 0.3;

/// A frame of the game's reaches the follower within this long of its time.
const ARRIVES_S: f64 = 0.006;

/// How many of the game's frames past the last one followed its picture is when the screen shows at `shows_at`: none until its next is due, then that one, and so on. `frames`:
/// when its last ones showed, the newest first. A text is where the game last drew it until it draws it again: at 17 frames a second, a translation moved on evenly would leave
/// it by a whole step before each. One that should have come by `now` and has not is late, and those after it with it. None past the last once frames stop coming.
fn frames_ahead(frames: &[f64], now: f64, shows_at: f64) -> u32 {
    let mut long: Vec<f64> = frames.windows(2).map(|w| w[0] - w[1]).filter(|d| (0.004..0.1).contains(d)).collect();
    let Some(last) = frames.first().filter(|_| long.len() >= 2) else { return 0 };
    long.sort_by(f64::total_cmp);
    let one = long[long.len() / 2];
    if now - last > 2.5 * one + 0.03 {
        return 0;
    }
    let next = (last + one).max(now - ARRIVES_S);
    // (frames come a little early or late: one due within an eighth of its time is there)
    ((shows_at - next) / one + 1.125).floor().clamp(0.0, (MOST_AHEAD_BY_FRAMES_S / one).floor()) as u32
}

/// Where the view is in the picture the screen shows at `shows_at`, from where it was in the game's last frames (the newest first): its last steps, gone on with. A step is told
/// from frame to frame, not by the time between them: what a game turns by from one to the next is even, when they show is not (measured: 17, 33 and 50 ms for the same step).
fn pose_by_frames(poses: &[(f64, Pose)], now: f64, shows_at: f64) -> Option<Pose> {
    let last = poses.first()?.1;
    let times: Vec<f64> = poses.iter().map(|p| p.0).collect();
    let back = (poses.len() - 1).min(STEPS_TIMED);
    let ahead = frames_ahead(&times, now, shows_at);
    if ahead == 0 || back == 0 {
        return Some(last);
    }
    let then = poses[back].1;
    Some(last.ahead([(last.yaw - then.yaw) / back as f32, (last.pitch - then.pitch) / back as f32], ahead as f32))
}

/// Converts a WGC frame's `SystemRelativeTime` and its QPC arrival timestamp into a coherent frame
/// display timestamp on the QPC clock, plus real capture age (milliseconds).
fn frame_show_time(sys_time: f64, arrival_qpc: f64) -> (f64, f32) {
    (sys_time, ((arrival_qpc - sys_time).max(0.0) * 1000.0) as f32)
}

/// With the view still and every line found, frames are followed no more often than this (seconds) while the lines' own pixels stay as they are.
const FOLLOW_STILL_S: f64 = 0.25;

/// The lines of a view that stands still as the frame followed last had them. In a world where something always moves every frame is a new picture: 58 a second to follow, to
/// find each line where it was ([`Rest`] has the same for reading).
struct StillLines {
    followed: f64,
    targets: (u64, Vec<Target>),
    lines: Vec<u64>,
    parts: Vec<[u32; 4]>,
    were: Vec<Option<Gray>>,
}

impl StillLines {
    /// The lines found and where, when that is all there are to find: one not looked for yet, or not long enough, is looked for in the next frames.
    fn of(now: &ViewNow, targets: &(u64, Vec<Target>), client: [u32; 2]) -> Option<(Vec<u64>, Vec<[u32; 4]>)> {
        let (mut lines, mut parts) = (Vec::new(), Vec::new());
        for target in &targets.1 {
            let l = now.line(target.track)?;
            if !l.in_view || l.clipped {
                continue;
            }
            if l.seen_at.is_none_or(|at| now.t - at >= LINE_FRESH_S) {
                if l.missed < 3 {
                    return None;
                }
                continue;
            }
            let [x, y] = now.lens?.project(&now.pose.rows(), l.dir)?;
            // (a tall one's middle rows are enough)
            let [w, h] = [target.size[0], target.size[1].min(STILL_ROWS)];
            let [x0, y0] = [x - w / 2.0, y - h / 2.0].map(|v| v.max(0.0) as u32);
            let part = [x0, y0, (w as u32).min(client[0].saturating_sub(x0)), (h as u32).min(client[1].saturating_sub(y0))];
            if part[2] > 0 && part[3] > 0 {
                lines.push(target.track);
                parts.push(part);
            }
        }
        (!lines.is_empty()).then_some((lines, parts))
    }

    /// The view and its lines at `t`, a frame that shows them where the last one did.
    fn at(&self, last: &ViewNow, t: f64) -> ViewNow {
        let mut now = last.clone();
        (now.t, now.rate, now.opt_delta) = (t, [0.0; 2], [0.0; 2]);
        now.step = view_track::Step { sure: last.step.sure, ..Default::default() };
        for l in now.lines.iter_mut().filter(|l| self.lines.contains(&l.track)) {
            (l.seen_at, l.missed) = (Some(t), 0);
        }
        now
    }
}

/// Rows of a line compared from one frame to the next, at most.
const STILL_ROWS: f32 = 96.0;

/// The follower: optical view tracking and per-line parallax refinement ([`DeskFollower`]) on a capture of its own.
/// Seeded with mouse-predicted rotations from [`MouseViewFusion`], feeds optical deltas back to remove drift and
/// calibrate sensitivity/latency/FOV, and runs round-robin per-line NCC (`NCC_BUDGET_PER_FRAME`) so even 40-line
/// boards stay fast (~6-9 ms/frame) without stalling.
fn follow_run(shared: &Mutex<Shared>, stop: &AtomicBool) {
    system::follower_first();
    let Some(gpu) = Gpu::new().map_err(|e| log_warn!("desk translate follow: {e}", e = e)).ok() else { return }; // i18n: not shown (a log's line)
    let mut grab: Option<Grab> = None;
    let mut follower: Option<DeskFollower> = None;
    let mut tally = FollowTally::default();
    let mut last_t = f64::MIN;
    let mut prev_show_t: Option<f64> = None;
    let mut generation: Option<u64> = None;
    let mut paused_since: Option<Instant> = None;
    let mut moved_before = false;
    // What each line showed in the frame followed last, the view still ([`StillLines`]).
    let mut still: Option<StillLines> = None;
    while !stop.load(Ordering::Relaxed) {
        let (window, paused, pid, camera, targets, look, fusion, flight, epoch) = {
            let s = shared.locked();
            (s.window, s.paused, s.pid, s.camera, s.targets.clone(), s.look.clone(), s.fusion.clone(), s.flight.clone(), s.view_generation)
        };
        if generation != Some(epoch) {
            follower = None;
            prev_show_t = None;
            last_t = f64::MIN;
            generation = Some(epoch);
        }
        let Some((hwnd, client, offset)) = window else {
            follower = None;
            prev_show_t = None;
            grab = None;
            paused_since = None;
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        if paused {
            // A menu covers the view (and the mouse is VRChat's pointer then, not its view): the turn is taken up again from the next frame after it.
            if let Some(f) = follower.as_mut() {
                f.view.pause();
                f.forget_lines();
            }
            prev_show_t = None;
            let since = *paused_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_secs(5) && grab.take().is_some() {
                gpu.trim();
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        paused_since = None;
        if grab.as_ref().is_none_or(|g| g.window != hwnd) {
            grab = system::vrchat_window(hwnd, pid).and_then(|window| Grab::new(window, &gpu).map_err(|e| log_warn!("desk translate follow: {e}", e = e)).ok()); // i18n: not shown (a log's line)
            follower = None;
            prev_show_t = None;
            if grab.is_none() {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
        }
        let Some(g) = grab.as_mut() else { continue };
        if g.offset != offset {
            // The camera's picture and the window are not one view.
            g.offset = offset;
            follower = None;
            prev_show_t = None;
        }
        if !g.newest() {
            // Another size: what was read no longer lies where it was.
            follower = None;
            prev_show_t = None;
            continue;
        }
        // The mouse tells the turn between frames; without it (the camera's picture, a Mac), the frames alone do, and all of them count.
        let alone = camera || !MOUSE_TELLS;
        let quiet = !alone && !fusion.locked().is_active(timing::seconds());
        let (min_interval, sleep_ms) = follow_cadence(quiet, !targets.1.is_empty(), camera);
        if !g.fresh || g.time - last_t < min_interval {
            g.rest(Duration::from_millis(sleep_ms));
            continue;
        }
        last_t = g.time;
        let arrival = timing::seconds();
        let (t_show, capture_ms) = frame_show_time(g.time, arrival);
        let began = Instant::now();
        // The lines where they were, whatever else moves in the picture: this frame is as the last one followed.
        if let Some(s) = still.as_ref().filter(|s| t_show - s.followed < FOLLOW_STILL_S && s.targets == targets) {
            if same_lines(&s.were, &g.read_many(&s.parts)) {
                let mut shown = shared.locked();
                if shown.view_generation == epoch {
                    if let Some((v, _)) = shown.seen.clone() {
                        let v = s.at(&v, t_show);
                        shown.poses.push_back((t_show, v.pose));
                        shown.seen = Some((Arc::new(v), Instant::now()));
                    }
                }
                drop(shown);
                prev_show_t = Some(t_show);
                continue;
            }
        }
        still = None;
        let Some(small) = g.small(client) else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        if follower.as_ref().is_none_or(|f| f.view.size() != client) {
            // A new view: its turns start again from straight ahead, none of the last one's kept.
            let mut new = DeskFollower::new(client, SMALL as f32);
            new.walks = !MOUSE_TELLS;
            follower = Some(new);
            prev_show_t = None;
            let mut s = shared.locked();
            s.poses.clear();
            s.seen = None;
        }
        let Some(f) = follower.as_mut() else { continue };
        // Keep optical FOV pinned to VRChat's registry FOV when known; otherwise let ViewTracker learn it optically.
        // Detached camera panels keep their own independent FOV learning.
        if !camera {
            if let Some(fov) = fusion.locked().authoritative_fov_deg() {
                f.view.set_fov_deg(fov);
            } else {
                f.view.learn_fov_from_view();
            }
        }
        // Seed optical LK with mouse-predicted rotation when tracking the main desktop view.
        let prior = if !alone {
            prev_show_t.and_then(|pt| fusion.locked().prior_delta_for_optical(pt, t_show))
        } else {
            None
        };
        let (step, opt_delta, opt_lens) = f.step_view(&small, t_show, prior);

        // Feed optical delta into MouseViewFusion (calibration + slow drift correction + non-mouse rotation).
        let (opt_update, auth_pose, auth_lens, fast_turn, dpc_now, lag_ms_now, fov_now) = if !alone {
            let t_now = timing::seconds();
            let guard = shared.locked();
            if guard.view_generation != epoch {
                continue;
            }
            let mut fu = fusion.locked();
            drop(guard);
            let u = match prev_show_t {
                Some(pt) if t_show > pt => fu.on_optical(pt, t_show, opt_delta, step.sure, Some(opt_lens.fov_v.to_degrees())),
                _ => Default::default(),
            };
            let pose = fu.pose_at_frame(t_show, t_now);
            let lens = Lens::new(client, fu.fov_v_deg());
            let speed = fu.angular_speed(t_now);
            let fast = speed > 0.45 || step.moved_px > 36.0;
            (u, pose, lens, fast, fu.deg_per_count_x(), (fu.game_latency_s() * 1000.0) as f32, fu.fov_v_deg())
        } else {
            let (_, p) = f.view.now().unwrap_or((t_show, Pose::default()));
            // (a Mac's window: at the speed at which Windows' stops looking for each line; one looked for in a turn costs the frames after it)
            let rate = f.view.rate();
            let fast = step.moved_px > 36.0 || (!camera && rate[0].hypot(rate[1]) > 0.45);
            (Default::default(), p, opt_lens, fast, 0.0, 0.0, opt_lens.fov_v.to_degrees())
        };
        prev_show_t = Some(t_show);

        // The view's turn is what moves the translations, and is known: they go with it now, and each line where it is found once that is known too.
        let shows = !targets.1.is_empty();
        if !MOUSE_TELLS {
            let mut s = shared.locked();
            if s.view_generation != epoch {
                continue;
            }
            let rate = f.view.rate();
            let last = s.seen.as_ref().map(|(v, _)| v.clone());
            let (lines, ncc_ran, walked) = last.map_or((Vec::new(), 0, false), |v| (v.lines.clone(), v.ncc_ran, v.walked));
            s.seen = Some((Arc::new(ViewNow { t: t_show, pose: auth_pose, rate, opt_delta, lens: Some(auth_lens), step, lines, ncc_ran, ncc_hit: 0, walked }), Instant::now()));
            s.poses.push_back((t_show, auth_pose));
            drop(s);
            let moves = step.moved_px > MOVES_PX || rate[0].hypot(rate[1]) > TURNS_RAD_S;
            if (moves || moved_before) && shows {
                system::wake();
            }
            moved_before = moves;
        }

        // A line's picture is taken only from the look its targets were placed from (a newer look's scene comes within a turn of the host's).
        let look = look.filter(|l| l.no == targets.0 && l.gray.w == client[0] && l.gray.h == client[1]);
        let budget = if camera { None } else { Some(if MOUSE_TELLS { NCC_BUDGET_PER_FRAME } else { NCC_BUDGET_PER_FRAME / 2 }) };
        let now = f.track_lines(step, opt_delta, auth_pose, auth_lens, t_show, fast_turn, budget, prior.is_some(), look.as_ref(), &targets.1, &mut |parts| g.read_many(parts));
        let took = began.elapsed();
        let step_ms = took.as_secs_f32() * 1000.0;
        tally.frame(&now, took, timing::seconds() - now.t);
        tally.note_every(Duration::from_secs(10));
        if let Some(fl) = &flight {
            fl.push(FlightRec::Optical {
                t: timing::seconds(),
                t_frame: t_show,
                sure: step.sure,
                opt_delta,
                mouse_delta: opt_update.mouse_delta,
                err: opt_update.error,
                res_px: step.residual_px,
                moved_px: step.moved_px,
                step_ms,
                lines: now.lines.len() as u32,
                ncc_ran: now.ncc_ran,
                ncc_hit: now.ncc_hit,
                dpc: dpc_now,
                lag_ms: lag_ms_now,
                fov: fov_now,
                suppressed: opt_update.suppressed,
            });
        }
        let mut s = shared.locked();
        if s.view_generation != epoch {
            continue;
        }
        if !MOUSE_TELLS && !moved_before {
            still = StillLines::of(&now, &targets, client).map(|(lines, parts)| StillLines { were: g.read_many(&parts), followed: t_show, targets: targets.clone(), lines, parts });
        }
        s.opt_capture_ms = capture_ms;
        s.opt_track_ms = step_ms;
        s.optical_pose = f.view.now().map_or(Pose::default(), |(_, pose)| pose);
        if MOUSE_TELLS {
            s.poses.push_back((now.t, now.pose));
        }
        while s.poses.front().is_some_and(|(t, _)| now.t - t > 4.0) {
            s.poses.pop_front();
        }
        s.seen = Some((Arc::new(now), Instant::now()));
    }
}

/// The lines the follower finds, in the tracker, where it finds them as a look's picture is taken (`held`: each line's middle's direction): read again, a line is
/// then the same line where it is, not a new one where it was (batch 1130 M round 12); and one found in the frames is confirmed, as if read just before, so that a
/// look that misses it (taken mid-turn, the text partly hidden) does not let it go.
fn held_where_followed(core: &mut Core, held: &[(u64, V3)], now: f64) {
    use orbiters_translate::geometry::normalized;
    let shown: Vec<_> = core.tracker.tracks.iter().map(|t| core.middle_shown(t)).collect();
    for (t, shown) in core.tracker.tracks.iter_mut().zip(shown) {
        let Some((_, dir)) = held.iter().find(|(id, _)| *id == t.id) else { continue };
        let centre = t.placed.centre();
        // Turned about the eye from its direction to the one found, as the view turned: it faces the eye as it did, as large as it showed. (What is found is where its
        // translation shows, which may lie further on one side of it.)
        let turn = turn_between(normalized(shown), *dir);
        let to: V3 = std::array::from_fn(|k| (0..3).map(|m| turn[k][m] * centre[m]).sum());
        let mut pose = t.placed.pose;
        for k in 0..3 {
            for c in 0..3 {
                pose[k][c] = (0..3).map(|m| turn[k][m] * t.placed.pose[m][c]).sum();
            }
            pose[k][3] = to[k];
        }
        t.placed.pose = pose;
        // Just before this look: a look's own lines are those it read ([`LookRef::read`], `last_seen == now`).
        t.last_seen = t.last_seen.max(now - 1e-3);
        t.misses = 0;
    }
}

/// The rotation taking unit vector `a` onto unit vector `b` (Rodrigues), rows.
fn turn_between(a: [f32; 3], b: [f32; 3]) -> [[f32; 3]; 3] {
    let v = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let c = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let k = [[0.0, -v[2], v[1]], [v[2], 0.0, -v[0]], [-v[1], v[0], 0.0]];
    let f = if c > -0.999 { 1.0 / (1.0 + c) } else { 0.0 };
    let mut r = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let kk: f32 = (0..3).map(|m| k[i][m] * k[m][j]).sum();
            r[i][j] = if i == j { 1.0 } else { 0.0 } + k[i][j] + kk * f;
        }
    }
    r
}

/// The reading thread's pace, told to the translation log every few seconds while it reads: how many looks and how long each took, how many were read while
/// the view turned (the follower placing them), and how often it waited for the view to be still (no follower) or for a menu to go.
struct LookRate {
    since: Instant,
    looks: u32,
    turning: u32,
    took: Duration,
    moving: u32,
    paused: u32,
}

impl Default for LookRate {
    fn default() -> Self {
        Self { since: Instant::now(), looks: 0, turning: 0, took: Duration::ZERO, moving: 0, paused: 0 }
    }
}

impl LookRate {
    fn look(&mut self, took: Duration, turning: bool) {
        self.looks += 1;
        self.turning += u32::from(turning);
        self.took += took;
    }

    fn note_every(&mut self, every: Duration) {
        let s = self.since.elapsed();
        if s < every {
            return;
        }
        if self.looks > 0 || self.moving > 0 {
            let each = self.took.as_millis() as u32 / self.looks.max(1);
            vr_translate::note(&format!("desktop: {} looks in {:.0} s ({each} ms each, {} while the view turned), {} waits for a still view, {} for a menu", self.looks, s.as_secs_f32(), self.turning, self.moving, self.paused)); // i18n: not shown (a log's line)
        }
        *self = Self::default();
    }
}

/// The follower's work, told to the translation log every few seconds while it follows: frames and their cost, how sure the view's turn was, lines followed and
/// lost, the field of view learnt, and how old the frames were when followed.
struct FollowTally {
    since: Instant,
    frames: u32,
    sure: u32,
    lines: u32,
    lost: u32,
    took: Duration,
    worst: Duration,
    late: f64,
    fov: f32,
}

impl Default for FollowTally {
    fn default() -> Self {
        Self { since: Instant::now(), frames: 0, sure: 0, lines: 0, lost: 0, took: Duration::ZERO, worst: Duration::ZERO, late: 0.0, fov: 0.0 }
    }
}

impl FollowTally {
    fn frame(&mut self, now: &ViewNow, took: Duration, late: f64) {
        self.frames += 1;
        self.sure += u32::from(now.step.sure);
        let in_view = now.lines.iter().filter(|l| l.in_view);
        self.lines += in_view.clone().count() as u32;
        self.lost += in_view.filter(|l| !l.shows(now.t)).count() as u32;
        self.took += took;
        self.worst = self.worst.max(took);
        self.late += late;
        self.fov = now.lens.map_or(0.0, |l| l.fov_v.to_degrees());
    }

    fn note_every(&mut self, every: Duration) {
        let s = self.since.elapsed();
        if s < every {
            return;
        }
        if self.frames > 0 {
            let n = self.frames as f32;
            vr_translate::note(&format!(
                "desktop follower: {} frames in {:.0} s ({:.1} ms each, {:.1} at worst), view's turn sure in {:.0}%, {:.1} lines in view a frame, {:.0}% of them not found, field of view {:.1} degrees, frames {:.0} ms old when followed", // i18n: not shown (a log's line)
                self.frames,
                s.as_secs_f32(),
                self.took.as_secs_f32() * 1000.0 / n,
                self.worst.as_secs_f32() * 1000.0,
                100.0 * self.sure as f32 / n,
                self.lines as f32 / n,
                100.0 * self.lost as f32 / self.lines.max(1) as f32,
                self.fov,
                self.late * 1000.0 / n as f64,
            ));
        }
        *self = Self::default();
    }
}

/// End-to-end latency breakdown (capture, tracking, draw, present) and calibrated mouse/game-lag
/// parameters, written to `translate.log` every 10 s while covers are active.
struct PresentTally {
    since: Instant,
    turns: u32,
    capture_ms: f64,
    track_ms: f64,
    draw_ms: f64,
    present_ms: f64,
    game_lag_ms: f64,
    fastest: f32,
    dpc: f32,
    fov: f32,
}

impl Default for PresentTally {
    fn default() -> Self {
        Self { since: Instant::now(), turns: 0, capture_ms: 0.0, track_ms: 0.0, draw_ms: 0.0, present_ms: 0.0, game_lag_ms: 0.0, fastest: 0.0, dpc: 0.0, fov: 0.0 }
    }
}

impl PresentTally {
    fn turn_parts(&mut self, lat: LatencyParts, game_lag_ms: f32, speed_rad_s: f32, dpc: f32, fov: f32) {
        self.turns += 1;
        self.capture_ms += f64::from(lat.capture_ms);
        self.track_ms += f64::from(lat.track_ms);
        self.draw_ms += f64::from(lat.draw_ms);
        self.present_ms += f64::from(lat.present_ms);
        self.game_lag_ms += f64::from(game_lag_ms);
        self.fastest = self.fastest.max(speed_rad_s);
        self.dpc = dpc;
        self.fov = fov;
    }

    fn note_every(&mut self, every: Duration) {
        if self.since.elapsed() < every {
            return;
        }
        if self.turns > 0 {
            let n = self.turns as f64;
            vr_translate::note(&format!(
                "desktop translations: {} turns (capture {:.1} ms, optical track {:.1} ms, draw {:.2} ms, present {:.1} ms; calibrated game lag {:.1} ms, {:.4} deg/count, FOV {:.1} deg, peak {:.0} deg/s)", // i18n: not shown (a log's line)
                self.turns,
                self.capture_ms / n,
                self.track_ms / n,
                self.draw_ms / n,
                self.present_ms / n,
                self.game_lag_ms / n,
                self.dpc,
                self.fov,
                self.fastest.to_degrees()
            ));
        }
        *self = Self::default();
    }
}

/// The view forgotten ([`Motion::reset`]), and the host told nothing moves (it shows nothing stale meanwhile: it cleared on what caused this).
/// The box round a line in the small picture ([`SMALL`]): left, top, right, bottom.
fn small_part(t: &orbiters_translate::track::Track, view: &EyeView) -> Option<[f32; 4]> {
    let mut part = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for corner in t.placed.corners() {
        let [x, y] = view.project(corner)?.map(|v| v / SMALL as f32);
        part = [part[0].min(x), part[1].min(y), part[2].max(x), part[3].max(y)];
    }
    Some(part)
}

fn reset_motion(motion: &mut Motion, shared: &Mutex<Shared>) {
    motion.reset();
    let mut s = shared.locked();
    s.moving = false;
    s.scene = None;
}

fn set_state(shared: &Mutex<Shared>, state: TranslateState) {
    shared.locked().status.state = state;
}

/// Where the view looked when a look's picture was taken (`t_show`, frame display time on QPC),
/// from the mouse+optical fused tracker (main window) or optical follower (camera panel).
fn view_for_look(shared: &Mutex<Shared>, t_show: f64, client: [u32; 2], camera: bool) -> (Option<Pose>, Option<f32>, Option<f32>) {
    let s = shared.locked();
    if !camera && MOUSE_TELLS {
        let fu = s.fusion.locked();
        let t_now = timing::seconds();
        let pose = fu.pose_at_frame(t_show, t_now);
        let fov = fu.fov_v_deg();
        let speed = fu.angular_speed(t_now);
        return (Some(pose), Some(fov), Some(speed));
    }
    let size = [client[0] as f32, client[1] as f32];
    let fresh = s.seen.as_ref().filter(|(v, at)| at.elapsed() < FOLLOW_FRESH && v.step.sure && v.lens.is_some_and(|l| l.size == size)).map(|(v, _)| v.clone());
    let pose = fresh.as_ref().and_then(|v| view_track::pose_in(&s.poses, v.rate, t_show));
    (pose, fresh.as_ref().and_then(|v| v.lens).map(|l| l.fov_v.to_degrees()), fresh.map(|v| v.rate[0].hypot(v.rate[1])))
}

/// The reading thread: the text reader (downloaded the first time), the translator the settings ask for, then looks at VRChat's window as long as it is on.
fn run(shared: &Mutex<Shared>, stop: &AtomicBool) {
    vr_translate::lower_priority();
    // The process's memory before anything of translation is in it: the model's share is told from it (batch 1203).
    shared.locked().model.before_mb = vr_translate::own_memory_mb();
    if !orbiters_translate::models::missing().is_empty() {
        set_state(shared, TranslateState::Downloading { done: 0, total: orbiters_translate::models::missing_bytes() });
        let result = orbiters_translate::models::install(stop, &mut |done, total| set_state(shared, TranslateState::Downloading { done, total }));
        if let Err(e) = result {
            if !stop.load(Ordering::Relaxed) {
                set_state(shared, TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not be downloaded.").into(), detail: Some(e.to_string()) });
            }
            return;
        }
    }
    set_state(shared, TranslateState::Starting);
    let engine = match orbiters_translate::pipeline::Engine::load(2) {
        Ok(e) => e,
        Err(e) => {
            set_state(shared, TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not start.").into(), detail: Some(e.to_string()) });
            return;
        }
    };
    let (mut settings, mut target) = loop {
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
    let (mut core, mut translator_state) = match vr_translate::translator(&settings, &mut lan, true) {
        Ok(t) => (Core::new(Some(engine), t, reader_of(&settings, &target)), None),
        Err(state) => (Core::new(Some(engine), Box::new(Nobody), reader_of(&settings, &target)), Some(state)),
    };
    // One picture, places exact: a line read again is where it is read, and found by its text after a fast turn.
    core.tracker.snap = true;
    // (the frames alone tell where whoever walks is: a line is read from nearer or further off than when it was first painted)
    core.sized_as_read = !MOUSE_TELLS;
    // Turned away from, a line is kept a minute: turning back finds it where it was, translated, with no new look.
    core.tracker.away_s = Some(AWAY_S);
    {
        let mut s = shared.locked();
        s.model.watch = lan.builtin.clone();
        // Reading starts now, the built-in model loading meanwhile on the translator's thread.
        s.status.state = vr_translate::look_state(&vr_translate::missing_translator(&translator_state, &None), &s.model, false, &Activity::Looking);
    }
    let started = Instant::now();
    core.clock = started;
    core.keep_cache(vr_translate::kept_translations());
    core.know_labels();
    let mut translator_checked = Instant::now();
    // The built-in translator's download, while reading goes on: bytes so far, in all, and how it ended.
    let fetching: Arc<Mutex<vr_translate::Fetch>> = Arc::default();
    let gpu = Gpu::new().map_err(|e| log_warn!("desk translate: {e}", e = e)).ok(); // i18n: not shown (a log's line)
    let mut grab: Option<Grab> = None;
    let mut looks = 0u32;
    // The looks read, numbered for the follower.
    let mut looked = 0u64;
    let mut cost = Duration::from_millis(300);
    let mut last_look: Option<Instant> = None;
    let mut read_frame_time: Option<f64> = None;
    let mut last_signature: Option<Instant> = None;
    // Whether the view moved since the last look ([`Motion`]), for when the follower does not follow it.
    let mut motion = Motion::default();
    // The view turned fast since the last look: once it slows down, a look at once.
    let mut turned = false;
    // The last look's view, and where it looked (scenes between looks are laid out in it).
    let mut last_view: Option<EyeView> = None;
    let mut last_pose = Pose::default();
    // Nothing new last time: a slower pace until something changes.
    let mut quiet = false;
    let mut still_looks = 0u32;
    let mut last_ocr_sig: Option<(Signature, Instant)> = None;
    // The same without a mouse to tell a view that stands still by, in worlds where something always moves: what of it is worth reading again (a Mac).
    let mut rest = Rest::default();
    let mut paused_since: Option<Instant> = None;
    let mut rate = LookRate::default();
    // The size of the part read (the window's client area, or VRChat's camera panel's picture).
    let mut read_part: Option<[u32; 2]> = None;
    let mut generation: Option<u64> = None;
    vr_translate::note("desktop reading started"); // i18n: not shown (a log's line)
    while !stop.load(Ordering::Relaxed) {
        let (window, paused, now_settings, pid, camera, epoch) = {
            let s = shared.locked();
            (s.window, s.paused, s.settings.clone(), s.pid, s.camera, s.view_generation)
        };
        if generation != Some(epoch) {
            core.tracker.tracks.clear();
            last_view = None;
            last_look = None;
            read_frame_time = None;
            last_ocr_sig = None;
            rest.moved();
            still_looks = 0;
            motion.reset();
            turned = false;
            generation = Some(epoch);
        }
        core.save_cache(false);
        // Settings changed: another translator, another language.
        if let Some((s, t)) = now_settings {
            let translator_changed = s.provider != settings.provider || s.server != settings.server || s.model != settings.model || s.orbiters_agreed != settings.orbiters_agreed || s.orbiters_agreed_window != settings.orbiters_agreed_window;
            if translator_state == Some(TranslateState::NoLocalTranslator) && s.provider == TranslateProvider::ThisComputer {
                let mut f = fetching.locked();
                if f.is_none() {
                    *f = Some((0, 0, None));
                    let (fetching, stop) = (fetching.clone(), vr_translate::stop_flag(stop));
                    std::thread::Builder::new().name("translate download".into()).spawn(move || { // i18n: not shown (a thread's name)
                        vr_translate::lower_priority();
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
            let retry = translator_state.is_some() && (translator_checked.elapsed() > Duration::from_secs(15) || (downloaded && translator_state == Some(TranslateState::NoLocalTranslator)));
            if translator_changed || retry {
                translator_checked = Instant::now();
                match vr_translate::translator(&s, &mut lan, true) {
                    Ok(tr) => {
                        core.set_translator(tr);
                        translator_state = None;
                    }
                    Err(state) => {
                        core.set_translator(Box::new(Nobody));
                        translator_state = Some(state);
                    }
                }
                shared.locked().model.watch = lan.builtin.clone();
            }
            if s != settings || t != target {
                core.set_reader(reader_of(&s, &t));
            }
            (settings, target) = (s, t);
        }
        let missing = vr_translate::missing_translator(&translator_state, &fetching.locked());
        {
            // How far a translator on its way is, between looks too.
            let mut s = shared.locked();
            if let (Some(now @ TranslateState::DownloadingTranslator { .. }), TranslateState::DownloadingTranslator { .. } | TranslateState::NoLocalTranslator) = (&missing, &s.status.state) {
                s.status.state = now.clone();
            }
        }
        // Translations that came meanwhile show at once. Their lines lie in the world: wherever the view turned since, they show where their text is. (Without
        // the follower, none from before a look is due again: they would lie where the view no longer has them.)
        let follows = shared.locked().seen.as_ref().is_some_and(|(v, at)| at.elapsed() < FOLLOW_FRESH && v.step.sure);
        if let Some(scene) = core.poll(started.elapsed().as_secs_f64(), ([0.0; 3], last_pose.forward())).filter(|_| follows || !motion.needs_look()) {
            if let Some(view) = last_view {
                let look = shared.locked().look.as_ref().map_or(0, |l| l.no);
                let _ = publish_scene_if_current(shared, epoch, scene, view, look, None);
            }
        }
        vr_translate::take_logs(&mut core);
        let readable = gpu.is_some() && system::readable();
        let Some((hwnd, client, offset)) = window.filter(|_| readable) else {
            set_state(
                shared,
                if !readable { TranslateState::Problem { key: orbiters_i18n::mark("VRChat's window cannot be read here.").into(), detail: None } } else { TranslateState::NoVrchat },
            );
            grab = None;
            std::thread::sleep(Duration::from_millis(60));
            continue;
        };
        {
            // VRChat's window is there again: back to what the translator is doing.
            let mut s = shared.locked();
            if s.status.state == TranslateState::NoVrchat {
                s.status.state = vr_translate::look_state(&missing, &s.model, core.warm(), &Activity::Looking);
            }
        }
        if paused {
            let mut s = shared.locked();
            s.status.state = vr_translate::paused_state(&s.status.state, &missing);
            drop(s);
            rate.paused += 1;
            // Back from a menu, the view may have changed: all of it forgotten, a new look at once.
            reset_motion(&mut motion, shared);
            last_ocr_sig = None;
            rest.moved();
            still_looks = 0;
            let since = *paused_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_secs(10) && grab.take().is_some() {
                if let Some(g) = gpu.as_ref() {
                    g.trim();
                }
            }
            std::thread::sleep(Duration::from_millis(120));
            continue;
        }
        paused_since = None;
        if grab.as_ref().is_none_or(|g| g.window != hwnd) {
            // Still VRChat's: a closed window's handle may be another program's now (verify-r15).
            grab = gpu.as_ref().and_then(|g| Grab::new(system::vrchat_window(hwnd, pid)?, g).map_err(|e| log_warn!("desk translate: {e}", e = e)).ok()); // i18n: not shown (a log's line)
            reset_motion(&mut motion, shared);
            if grab.is_none() {
                set_state(shared, TranslateState::Problem { key: orbiters_i18n::mark("VRChat's window cannot be read here.").into(), detail: None });
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
        }
        let Some(g) = grab.as_mut() else { continue };
        if g.offset != offset || read_part != Some(client) {
            // The camera's picture instead of the window, or back: another view, whose lines are not the last one's.
            g.offset = offset;
            read_part = Some(client);
            rest.moved();
            reset_motion(&mut motion, shared);
            core.tracker.tracks.clear();
            last_view = None;
        }
        if !g.newest() {
            // Its size changed: what was read no longer lies where it was.
            reset_motion(&mut motion, shared);
        }
        // Did the view move? Ten times a second, a few small patches (for when the follower does not follow the view).
        if last_signature.is_none_or(|t| t.elapsed() >= SIGNATURE_EVERY) {
            last_signature = Some(Instant::now());
            motion.sample(g.signature(client));
            shared.locked().moving = motion.moving();
        }
        // Where the view looked for this frame, from the mouse+optical fused tracker (or optical for camera panel).
        // Skip OCR during fast turns (> BLUR_TURN_RAD_S) so motion blur never invalidates active covers; once the
        // turn slows down (`settled`), read immediately.
        let (t_show, _) = frame_show_time(g.time, timing::seconds());
        let (pose, fov, speed) = view_for_look(shared, t_show, client, camera);
        let tracked = pose.is_some() && speed.is_some();
        let speed_val = speed.unwrap_or(0.0);
        if speed_val > TURNING || speed_val > BLUR_TURN_RAD_S {
            turned = true;
        }
        let blurred = speed_val > BLUR_TURN_RAD_S;
        let settled = turned && speed.is_some_and(|v| v < STILL);
        let pace = vr_translate::pace_for_adaptive(cost, false, quiet, still_looks);
        let due = settled || motion.needs_look() || last_look.is_none_or(|t| t.elapsed() >= pace);
        let blocked = read_frame_time == Some(g.time) || blurred || (!tracked && motion.moving());
        if blocked || !due {
            rate.moving += u32::from(blocked);
            if blurred && due {
                if let Some(fl) = shared.locked().flight.clone() {
                    fl.push(FlightRec::Look { t: timing::seconds(), cost_ms: 0, speed: speed_val, quads: 0, tracks: core.tracker.tracks.len() as u32, skipped_blur: true });
                }
            }
            std::thread::sleep(Duration::from_millis(if quiet && still_looks > 0 { 40 } else { 20 }));
            continue;
        }
        if settled {
            turned = false;
            still_looks = 0;
        }
        // A view that stands still: read again for its words, not for what moves beside them.
        let mut small = None;
        if !MOUSE_TELLS {
            if settled || motion.needs_look() || motion.moving() || speed_val >= STILL {
                rest.moved();
            } else if !rest.check_due(timing::seconds()) {
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }
            small = g.small(client);
            if small.as_ref().is_some_and(|small| !rest.worth_a_look(timing::seconds(), small)) {
                continue;
            }
        }
        // Fast static-frame OCR skip: when no turn/motion occurred and the lightweight 7-patch GPU
        // signature is unchanged since the last OCR pass (with a 5 s periodic safety refresh), skip
        // the full-window GPU->CPU staging readback and PaddleOCR completely.
        let all_settled = core.tracker.tracks.iter().all(|t| t.settled());
        if MOUSE_TELLS && quiet && !settled && !motion.needs_look() && !camera && all_settled && speed_val < STILL {
            if let (Some((prev_sig, ocr_at)), Some(cur_sig)) = (last_ocr_sig.as_ref(), motion.last_sample()) {
                if ocr_at.elapsed() < Duration::from_secs(5) && prev_sig.still_as(&cur_sig) {
                    still_looks = still_looks.saturating_add(1);
                    last_look = Some(Instant::now());
                    read_frame_time = Some(g.time);
                    continue;
                }
            }
        }
        still_looks = 0;
        let began = Instant::now();
        let Some(rgba) = g.picture(client) else {
            std::thread::sleep(Duration::from_millis(30));
            continue;
        };
        // Hold only optically-confirmed line positions on looks; never blanket-refresh unconfirmed targets.
        let moving_look = speed_val > STILL;
        let held: Vec<(u64, V3)> = {
            let s = shared.locked();
            s.seen
                .as_ref()
                .filter(|(_, at)| at.elapsed() < FOLLOW_FRESH)
                .map(|(v, _)| v.lines.iter().filter(|l| l.shows(v.t)).map(|l| (l.track, l.dir)).collect())
                .unwrap_or_default()
        };
        let sig_now = motion.last_sample().or_else(|| g.signature(client));
        if let Some(sig) = sig_now.as_ref() {
            last_ocr_sig = Some((sig.clone(), began));
        }
        motion.looked(sig_now);
        last_look = Some(began);
        read_frame_time = Some(g.time);
        looks += 1;
        let pose = pose.unwrap_or_else(|| shared.locked().poses.back().map_or(Pose::default(), |p| p.1));
        let lens = Lens::new(client, fov.unwrap_or(FOV_DEFAULT_DEG));
        let view = lens.view(pose);
        let picture = orbiters_translate::ocr::Rgba { width: client[0], height: client[1], pixels: &rgba };
        let pair = orbiters_translate::place::Pair { pictures: [picture, picture], from: [[0, 0]; 2], views: [view, view] };
        // The camera's picture is all its own; the window's top edge has VRChat's figures.
        let area = if camera { [0, 0, client[0], client[1]] } else { pct(client, AREA_PCT) };
        let zoom = (area[2] > ZOOM_FROM && looks % 2 == 0).then(|| {
            let side = ZOOM_SIDE.min(area[2]).min(area[3]);
            [client[0] / 2 - side / 2, client[1] / 2 - side / 2, side, side]
        });
        let look = orbiters_translate::pipeline::Look { pair, area, shown: &[], zoom };
        let read = match core.engine.as_mut() {
            Some(engine) => engine.read(&look),
            None => Err(anyhow::anyhow!("the text reader is not loaded")), // i18n: not shown (log detail)
        };
        let gaze = ([0.0; 3], pose.forward());
        let now = started.elapsed().as_secs_f64() - began.elapsed().as_secs_f64();
        cost = began.elapsed();
        rate.look(cost, moving_look);
        rate.note_every(Duration::from_secs(10));
        {
            let s = shared.locked();
            if s.view_generation != epoch {
                continue;
            }
        }
        match read {
            Ok((lines, timings)) => {
                held_where_followed(&mut core, &held, now);
                let before = core.tracker.tracks.iter().map(|t| t.id).max().unwrap_or(0);
                // Turned off during the read: what it found is never followed, nor asked for (verify-r15 B7).
                let Some(scene) = follow_unless_stopped(&mut core, stop, now, &look, lines, timings, gaze) else { break };
                quiet = !core.tracker.tracks.iter().any(|t| t.id > before);
                if let Some(small) = small {
                    let read = || core.tracker.tracks.iter().filter(|t| t.last_seen == now);
                    let lines: Vec<[f32; 4]> = read().filter(|t| t.sightings >= 2).filter_map(|t| small_part(t, &view)).collect();
                    rest.looked(timing::seconds(), small, &lines, read().any(|t| t.sightings == 2), read().any(|t| t.sightings == 1));
                }
                looked += 1;
                let quads_len = scene.quads.len() as u32;
                let lines_count = scene.lines as u32;
                let activity = scene.activity.clone();
                let waiting_s = scene.waiting_s;
                let read_ids: Vec<u64> = core.tracker.tracks.iter().filter(|t| t.last_seen == now).map(|t| t.id).collect();
                let look_ref = Arc::new(LookRef { no: looked, gray: Gray::from_rgba(&rgba, client[0] * 4, client[0], client[1]), read: read_ids, pose, lens });
                if !publish_scene_if_current(shared, epoch, scene, view, looked, Some(look_ref)) {
                    continue;
                }
                let mut s = shared.locked();
                if let Some(fl) = &s.flight {
                    fl.push(FlightRec::Look {
                        t: timing::seconds(),
                        cost_ms: cost.as_millis() as u32,
                        speed: speed_val,
                        quads: quads_len,
                        tracks: core.tracker.tracks.len() as u32,
                        skipped_blur: false,
                    });
                }
                s.status.looks += 1;
                if s.status.first_line.is_none() {
                    s.status.first_line = vr_translate::first_line(&core);
                }
                s.status.state = vr_translate::look_state(&vr_translate::missing_translator(&translator_state, &fetching.locked()), &s.model, core.warm(), &activity);
                s.status.lines = lines_count;
                s.status.look_ms = Some(cost.as_millis() as u32);
                s.status.server = lan.found.as_ref().map(|f| f.0.clone());
                s.status.models = lan.found.as_ref().map(|f| f.1.clone()).unwrap_or_default();
                s.status.waited_s = waiting_s.map(|w| w as u32);
                s.status.small_model = lan.model.clone().filter(|m| orbiters_translate::provider::too_small(m));
                last_view = Some(view);
                last_pose = pose;
            }
            Err(e) => {
                let mut s = shared.locked();
                if s.view_generation == epoch {
                    s.status.state = TranslateState::Problem { key: orbiters_i18n::mark("The text reader could not start.").into(), detail: Some(e.to_string()) };
                }
            }
        }
    }
    core.save_cache(true);
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_translate::desk_follow::LineNow;
    use orbiters_translate::ocr::{Line, TextBox};
    use orbiters_translate::picture::{draw_text, Text};
    use orbiters_translate::pipeline::{Look, Timings};
    use orbiters_translate::place::Placed;
    use orbiters_translate::provider::{Batch, Failure, Translator};

    struct Echo;
    impl Translator for Echo {
        fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
            Ok(batch.lines.iter().map(|l| format!("T {}", l.text)).collect())
        }
    }

    /// The box round the dark pixels of an RGBA picture: where a line drawn on a light ground is.
    fn ink(rgba: &[u8], w: u32) -> Rect {
        let (mut min, mut max) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            if (p[0] as u32 + p[1] as u32 + p[2] as u32) < 300 {
                let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
                min = min.min(pos2(x, y));
                max = max.max(pos2(x + 1.0, y + 1.0));
            }
        }
        Rect::from_min_max(min, max)
    }

    /// REQUEST15 item 2: a line read in VRChat's window, given to the same core as VR's with that one picture as both eyes, comes back as a translation whose
    /// window lies right over the line, at its height: the one picture tells no distance, so the line lies on its own ray and falls back onto its own pixels.
    #[test]
    fn a_line_read_in_vrchat_s_window_gets_its_translation_right_over_it() {
        let size = [1280u32, 720];
        for (text, at) in [("出口はこちらです", [300.0, 200.0]), ("Добро пожаловать", [700.0, 520.0])] {
            let picture = draw_text(size[0], size[1], [235, 228, 210], &[Text { text: text.into(), at, size: 44.0, colour: [20, 20, 20] }]);
            let b = ink(&picture.rgba, size[0]);
            let boxed = TextBox { corners: [[b.min.x, b.min.y], [b.max.x, b.min.y], [b.max.x, b.max.y], [b.min.x, b.max.y]], score: 0.9, vertical: false };
            let line = Line { boxed, text: text.into(), confidence: 0.95, reader: orbiters_translate::ocr::Reader::Main, glyphs: Vec::new() };
            let v = view(size);
            let rgba = orbiters_translate::ocr::Rgba { width: size[0], height: size[1], pixels: &picture.rgba };
            let pair = orbiters_translate::place::Pair { pictures: [rgba, rgba], from: [[0, 0]; 2], views: [v, v] };
            let look = Look { pair, area: [0, 0, size[0], size[1]], shown: &[], zoom: None };
            let mut core = Core::new(None, Box::new(Echo), Reader { target: "en".into(), reads: vec![] });
            let gaze = ([0.0; 3], [0.0, 0.0, -1.0]);
            let mut quads = Vec::new();
            for k in 0..400 {
                let scene = core.follow(k as f64 * 0.05, &look, orbiters_translate::pipeline::ReadLines { complete: vec![line.clone()], ..Default::default() }, Timings::default(), gaze);
                if !scene.quads.is_empty() {
                    quads = scene.quads;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(quads.len(), 1, "{text}: translated and shown");
            let r = screen_rect(&quads[0], size).expect("in front");
            assert!(r.contains(b.center()), "{text}: the translation {r:?} lies over the line {b:?}");
            assert!((r.center().y - b.center().y).abs() < b.height() * 0.5, "{text}: at its height ({r:?} for {b:?})");
            assert!(r.height() > b.height() * 0.6 && r.height() < b.height() * 2.5, "{text}: about as tall as its letters ({r:?} for {b:?})");
        }
    }

    /// verify-r15 B7: translation turned off while a look was being read: what it read is not followed, and no line of it reaches the translator.
    #[test]
    fn a_look_read_after_off_asks_for_nothing() {
        struct Counting(Arc<Mutex<usize>>);
        impl Translator for Counting {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
                *self.0.lock().unwrap() += batch.lines.len();
                Ok(batch.lines.iter().map(|l| l.text.clone()).collect())
            }
        }
        let size = [640u32, 360];
        let picture = draw_text(size[0], size[1], [235, 228, 210], &[Text { text: "出口はこちらです".into(), at: [100.0, 100.0], size: 40.0, colour: [20, 20, 20] }]);
        let b = ink(&picture.rgba, size[0]);
        let boxed = TextBox { corners: [[b.min.x, b.min.y], [b.max.x, b.min.y], [b.max.x, b.max.y], [b.min.x, b.max.y]], score: 0.9, vertical: false };
        let line = Line { boxed, text: "出口はこちらです".into(), confidence: 0.95, reader: orbiters_translate::ocr::Reader::Main, glyphs: Vec::new() };
        let v = view(size);
        let rgba = orbiters_translate::ocr::Rgba { width: size[0], height: size[1], pixels: &picture.rgba };
        let look = Look { pair: orbiters_translate::place::Pair { pictures: [rgba, rgba], from: [[0, 0]; 2], views: [v, v] }, area: [0, 0, size[0], size[1]], shown: &[], zoom: None };
        let asked = Arc::new(Mutex::new(0));
        let mut core = Core::new(None, Box::new(Counting(asked.clone())), Reader { target: "en".into(), reads: vec![] });
        let stop = AtomicBool::new(true);
        for k in 0..20 {
            assert!(follow_unless_stopped(&mut core, &stop, k as f64 * 0.05, &look, orbiters_translate::pipeline::ReadLines { complete: vec![line.clone()], ..Default::default() }, Timings::default(), ([0.0; 3], [0.0, 0.0, -1.0])).is_none());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*asked.lock().unwrap(), 0, "nothing asked after Off");
        assert!(core.tracker.tracks.is_empty(), "nothing followed");
        // Still on, the same look is followed and asked for: the test sees what it says it does.
        stop.store(false, Ordering::Relaxed);
        for k in 0..200 {
            let _ = follow_unless_stopped(&mut core, &stop, 2.0 + k as f64 * 0.05, &look, orbiters_translate::pipeline::ReadLines { complete: vec![line.clone()], ..Default::default() }, Timings::default(), ([0.0; 3], [0.0, 0.0, -1.0]));
            if *asked.lock().unwrap() > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(*asked.lock().unwrap() > 0);
    }

    /// verify-r15: the view moving, then a menu up and gone (or another window, another size): everything known of the view is forgotten together, so the next
    /// look happens and the translations come back; moving left set with nothing to compare to kept them hidden for good.
    #[test]
    fn a_view_that_moved_then_a_menu_still_gets_its_look() {
        let client = [1280u32, 720];
        let scene = |dx: i32| move |x: u32, y: u32| -> u8 { let x = x as i32 + dx; (((x / 37 + y as i32 / 23) % 5) * 50 + (x % 7) * 3) as u8 };
        let mut m = Motion::default();
        assert!(m.needs_look());
        m.looked(Some(signature(client, &scene(0))));
        m.sample(Some(signature(client, &scene(0))));
        assert!(!m.moving() && !m.needs_look(), "still");
        m.sample(Some(signature(client, &scene(40))));
        assert!(m.moving(), "turned");
        // A menu opens while it turns: forgotten, and a look due when it goes.
        m.reset();
        assert!(!m.moving() && m.needs_look(), "never stuck moving");
        m.looked(Some(signature(client, &scene(40))));
        m.sample(Some(signature(client, &scene(80))));
        assert!(m.moving());
        m.sample(Some(signature(client, &scene(80))));
        assert!(!m.moving() && m.needs_look(), "still again: a look at once");
    }

    /// A translation moved a frame of the game's at a time is where the game's text is at whichever of the screen's frames shows it: at 17, 30 and 60 frames a second, on
    /// a screen of 60 and one of 120, for a view that turns evenly. Moved on evenly instead (what the camera's picture has on Windows), it leaves it by most of a step.
    #[test]
    fn a_translation_moves_with_the_games_own_frames() {
        for fps in [17.0, 30.0, 60.0_f64] {
            for screen in [60.0, 120.0_f64] {
                let one = 1.0 / fps;
                let (mut wrong, mut even, mut all) = (0, 0.0_f64, 0);
                for turn in 0..400 {
                    // The screen shows this at `shows_at`; asked a little over one of its frames before, the last frame followed is the last that came by then.
                    let shows_at = 1.0 + f64::from(turn) / screen;
                    let now = shows_at - 1.2 / screen;
                    let last = ((now - 0.005) / one).floor();
                    let frames: Vec<f64> = (0..8).map(|k| (last - f64::from(k)) * one).collect();
                    let on_screen = (shows_at / one + 1e-6).floor();
                    let at = last + f64::from(frames_ahead(&frames, now, shows_at));
                    wrong += i32::from((at - on_screen).abs() > 0.01);
                    even = even.max((shows_at / one - on_screen).abs());
                    all += 1;
                }
                // (a frame due within an eighth of its time counts as there)
                assert!(f64::from(wrong) <= 0.13 * f64::from(all), "{fps} on {screen}: {wrong} of {all} elsewhere");
                assert!(even > if fps < 50.0 { 0.4 } else { -1.0 }, "{fps} on {screen}: {even}");
            }
        }
        let frames: Vec<f64> = (0..8).map(|k| 10.0 - f64::from(k) / 30.0).collect();
        // One that is late takes the next with it: the screen shows it at most, not the one after.
        assert_eq!(frames_ahead(&frames, 10.045, 10.067), 1);
        // Frames that stopped coming (the game stands still, or hangs): nothing moves on.
        assert_eq!(frames_ahead(&frames, 10.18, 10.2), 0);
        assert_eq!(frames_ahead(&[10.0], 10.0, 10.02), 0);
        assert_eq!(frames_ahead(&[], 10.0, 10.02), 0);
        // An even turn whose frames show unevenly: the next step is as large as the last ones, whatever the time between them.
        let mut t = 10.0;
        let poses: Vec<(f64, Pose)> = [0.017, 0.050, 0.017, 0.033, 0.050, 0.033]
            .iter()
            .enumerate()
            .map(|(k, dt)| {
                t -= dt;
                (t, Pose { yaw: -0.02 * k as f32, pitch: 0.0 })
            })
            .collect();
        let (now, shows_at) = (poses[0].0 + 0.01, poses[0].0 + 0.035);
        let at = pose_by_frames(&poses, now, shows_at).unwrap();
        assert!((at.yaw - 0.02).abs() < 1e-5, "{at:?}");
    }

    /// The follower at a view that stands still in a world where something always moves: every line found, the next frames are only compared; one still looked for, they are
    /// followed; one that is nowhere does not keep the others from resting.
    #[test]
    fn a_still_view_rests_once_every_line_is_found() {
        let client = [1280u32, 720];
        let lens = Lens::new(client, 60.0);
        let pose = Pose::default();
        let target = |track, x: f32| Target { track, dir: lens.direction(&pose.rows(), [x, 300.0]), size: [200.0, 40.0] };
        let targets = (4, vec![target(1, 300.0), target(2, 700.0)]);
        let line = |track, x: f32, seen: f64, missed| LineNow { track, dir: target(track, x).dir, seen_at: Some(seen), in_view: true, clipped: false, missed, score: 0.9, wide: 200.0 };
        let view = |lines| ViewNow { t: 10.0, pose, lens: Some(lens), lines, ..ViewNow::default() };
        let of = |lines| StillLines::of(&view(lines), &targets, client);
        let (lines, parts) = of(vec![line(1, 300.0, 9.99, 0), line(2, 700.0, 9.95, 0)]).expect("both found");
        assert_eq!((lines, parts), (vec![1, 2], vec![[200, 280, 200, 40], [600, 280, 200, 40]]));
        assert!(of(vec![line(1, 300.0, 9.99, 0), line(2, 700.0, 9.0, 1)]).is_none(), "one still looked for");
        assert!(of(vec![line(1, 300.0, 9.99, 0)]).is_none(), "one not looked for yet");
        assert_eq!(of(vec![line(1, 300.0, 9.99, 0), line(2, 700.0, 5.0, 3)]).map(|l| l.0), Some(vec![1]), "one that is nowhere");
        // What the labels are told meanwhile: each found where it was, now.
        let last = view(vec![line(1, 300.0, 9.99, 0), line(2, 700.0, 5.0, 3)]);
        let still = StillLines { followed: 10.0, targets: targets.clone(), lines: vec![1], parts: Vec::new(), were: Vec::new() };
        let now = still.at(&last, 10.2);
        assert_eq!((now.t, now.pose, now.line(1).unwrap().seen_at, now.line(2).unwrap().seen_at), (10.2, pose, Some(10.2), Some(5.0)));
    }

    /// A translation that lies further on one side of its line than on the other ([`orbiters_translate::paint::Room`]): held where the frames have it, look after look, its line
    /// stays where it is.
    #[test]
    fn a_translation_beside_its_line_does_not_carry_it_away() {
        let size = [1280u32, 720];
        let text = "出口はこちらです";
        // (a dark frame close to its left, above it and below it: its room is on its right)
        let picture = draw_text(size[0], size[1], [235, 228, 210], &[Text { text: text.into(), at: [300.0, 200.0], size: 44.0, colour: [20, 20, 20] }]);
        let b = ink(&picture.rgba, size[0]);
        let mut rgba = picture.rgba.clone();
        for y in 0..size[1] {
            for x in 0..size[0] {
                let (x_f, y_f) = (x as f32, y as f32);
                if (b.min.x - 24.0..b.min.x - 12.0).contains(&x_f) || (b.min.y - 20.0..b.min.y - 8.0).contains(&y_f) || (b.max.y + 8.0..b.max.y + 20.0).contains(&y_f) {
                    rgba[((y * size[0] + x) * 4) as usize..][..3].copy_from_slice(&[20, 20, 20]);
                }
            }
        }
        let boxed = TextBox { corners: [[b.min.x, b.min.y], [b.max.x, b.min.y], [b.max.x, b.max.y], [b.min.x, b.max.y]], score: 0.9, vertical: false };
        let line = Line { boxed, text: text.into(), confidence: 0.95, reader: orbiters_translate::ocr::Reader::Main, glyphs: Vec::new() };
        let v = view(size);
        let shot = orbiters_translate::ocr::Rgba { width: size[0], height: size[1], pixels: &rgba };
        let look = Look { pair: orbiters_translate::place::Pair { pictures: [shot, shot], from: [[0, 0]; 2], views: [v, v] }, area: [0, 0, size[0], size[1]], shown: &[], zoom: None };
        struct Long;
        impl Translator for Long {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
                Ok(batch.lines.iter().map(|_| "The way out of this building is over here on this side".into()).collect())
            }
        }
        let mut core = Core::new(None, Box::new(Long), Reader { target: "en".into(), reads: vec![] });
        (core.tracker.snap, core.sized_as_read) = (true, true);
        let gaze = ([0.0; 3], [0.0, 0.0, -1.0]);
        let mut quad = None;
        for k in 0..400 {
            quad = core.follow(f64::from(k) * 0.05, &look, orbiters_translate::pipeline::ReadLines { complete: vec![line.clone()], ..Default::default() }, Timings::default(), gaze).quads.pop();
            if quad.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let quad = quad.expect("shown");
        let r = screen_rect(&quad, size).unwrap();
        assert!(r.min.x >= b.min.x - 14.0 && r.max.x > b.max.x + 40.0, "it goes on where there is room: {r:?} for {b:?}");
        let was = core.tracker.tracks[0].placed.centre();
        for k in 0..20 {
            held_where_followed(&mut core, &[(quad.track, geometry::normalized(geometry::origin(&quad.pose)))], 30.0 + f64::from(k));
        }
        let now = core.tracker.tracks[0].placed.centre();
        assert!(geometry::norm(geometry::sub(now, was)) < 1e-3, "{was:?} {now:?}");
    }

    /// The patches of an in-memory BGRA picture, as [`Grab::signature`] reads them from the capture.
    fn signature(client: [u32; 2], pixel: &dyn Fn(u32, u32) -> u8) -> Signature {
        let parts: Vec<Vec<u8>> = patch_rects(client)
            .iter()
            .map(|[x0, y0, w, h]| (0..*h).flat_map(|y| (0..*w).flat_map(move |x| { let g = pixel(x0 + x, y0 + y); [g, g, g, 255] })).collect())
            .collect();
        let with_stride: Vec<(&[u8], u32)> = parts.iter().map(|p| (p.as_slice(), PATCH * 4)).collect();
        Signature::of(&with_stride)
    }

    /// A view that turns changes most patches: what was read goes; a video playing in one corner, or nothing at all, is a still view.
    #[test]
    fn a_turned_view_is_told_from_a_still_one() {
        let client = [1280u32, 720];
        let scene = |dx: i32| move |x: u32, y: u32| -> u8 { let x = x as i32 + dx; (((x / 37 + y as i32 / 23) % 5) * 50 + (x % 7) * 3) as u8 };
        let still = signature(client, &scene(0));
        assert!(!still.moved(&signature(client, &scene(0))), "nothing changed");
        assert!(still.moved(&signature(client, &scene(40))), "turned: everything shifted");
        // One patch's place changes (a video, a door): the view did not move.
        let r = patch_rects(client)[1];
        let video = move |x: u32, y: u32| -> u8 { if x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3] { 255 - scene(0)(x, y) } else { scene(0)(x, y) } };
        assert!(!still.moved(&signature(client, &video)), "one part changed: still");
    }

    /// A translation's picture, made as large as the line on the screen: clear stays clear, letters keep their colour, edges are premultiplied.
    #[test]
    fn a_translation_is_scaled_and_premultiplied_for_its_window() {
        // Straight alpha: an opaque red half and a clear half.
        let rgba: Vec<u8> = (0..4 * 2).flat_map(|i| if i % 4 < 2 { [200, 10, 10, 255] } else { [90, 90, 90, 0] }).collect();
        let out = scaled_premultiplied(&rgba, 4, 2, [8, 4]);
        assert_eq!(&out[0..4], &[200, 10, 10, 255], "the letters' colour");
        let last = out.len() - 4;
        assert_eq!(&out[last..], &[0, 0, 0, 0], "clear is clear, its colour gone");
        assert!(out.chunks_exact(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]), "premultiplied");
    }

    /// Batch 1209 (Enzo's board at an angle): a level line keeps its upright window, and so does one turned away (narrower at its far end: only a slant
    /// is followed, a flat read off the middle comes back that shape too); a slanted line gets a window as large as its box, its picture drawn turned to
    /// its baseline (opaque in its middle, clear in the box's corners).
    #[test]
    fn a_slanted_line_is_covered_along_its_slant() {
        let size = [1280u32, 720];
        let v = view(size);
        let straight = quad_seen_over(1, Rect::from_min_size(pos2(400.0, 300.0), egui::vec2(200.0, 40.0)), size);
        let on = quad_on_screen(&straight, &v).unwrap();
        assert!(on.outline.is_none(), "straight on: upright ({:?})", straight.outline_from(&v));
        assert_eq!(on.px, [200, 40]);
        let turn = |q: &Quad, axis: [f32; 3], deg: f32| Quad { pose: orbiters_translate::geometry::compose(&q.pose, &orbiters_translate::geometry::rotation(axis, deg.to_radians(), [0.0; 3])), ..q.clone() };
        // On the picture's middle row a line turned away stays level (narrower at its far end); above or below it, perspective slants it.
        let middle_row = quad_seen_over(2, Rect::from_min_size(pos2(400.0, 340.0), egui::vec2(200.0, 40.0)), size);
        assert!(quad_on_screen(&turn(&middle_row, [0.0, 1.0, 0.0], 35.0), &v).unwrap().outline.is_none(), "turned away, level: upright");
        let turned = turn(&straight, [0.0, 0.0, 1.0], 10.0);
        let on = quad_on_screen(&turned, &v).unwrap();
        let outline = on.outline.expect("slanted: drawn along its slant");
        assert!(on.px[1] > 60 && on.px[1] < 80, "its box, about 204 x 74: {:?}", on.px);
        let pixels = window_pixels(&turned.picture, Some(&outline), on.px, on.px);
        let alpha = |x: u32, y: u32| pixels[((y * on.px[0] + x) * 4 + 3) as usize];
        assert_eq!(alpha(on.px[0] / 2, on.px[1] / 2), 255, "its middle covered");
        let corners = [alpha(0, 0), alpha(on.px[0] - 1, 0), alpha(0, on.px[1] - 1), alpha(on.px[0] - 1, on.px[1] - 1)];
        assert!(corners.iter().all(|a| *a == 0), "the box's corners clear: {corners:?}");
        // The same size a look later: the window it has, drawn again only when its outline moved.
        let mut labels: Labels<Canvas> = Labels::default();
        labels.place(&[turned.clone()], &v);
        assert_eq!(labels.shown[0].px, on.px);
        assert!(labels.shown[0].outline.is_some());
    }

    /// verify2-r15 S3: translation turned on by VR or an older version reads nothing of VRChat's window, whoever translates (an AI server on the network
    /// included), until it is turned on on the desktop.
    #[test]
    fn nothing_is_read_before_it_is_turned_on_on_the_desktop() {
        use orbiters_core::settings::TranslateProvider;
        for provider in [TranslateProvider::ThisComputer, TranslateProvider::Address, TranslateProvider::Orbiters] {
            let upgraded = TranslateSettings { enabled: true, provider, server: "http://192.168.1.20:1234".into(), orbiters_agreed: true, ..Default::default() };
            assert!(!reads_window(&upgraded), "{provider:?}: on for VR only");
            assert_eq!(reads_window(&TranslateSettings { window_on: true, ..upgraded.clone() }), orbiters_core::here::HERE.window_text, "{provider:?}: on on the desktop");
            assert!(!reads_window(&TranslateSettings { enabled: false, window_on: true, ..upgraded }), "{provider:?}: off");
        }
    }

    /// REQUEST15 item 2: the view a picture is read through puts a pixel's ray back on that pixel.
    #[test]
    fn the_view_puts_each_pixel_back_where_it_was() {
        let v = view([1920, 1080]);
        for px in [[0.5, 0.5], [960.0, 540.0], [1800.0, 100.0], [200.0, 1000.0]] {
            let (o, d) = v.ray(px);
            let back = v.project(orbiters_translate::geometry::add(o, orbiters_translate::geometry::scale(d, 2.0))).unwrap();
            assert!((back[0] - px[0]).abs() < 0.01 && (back[1] - px[1]).abs() < 0.01, "{px:?} -> {back:?}");
        }
    }

    /// A quad of `track` that shows over `rect` in a picture of `size` (through [`view`]), placed as a line read there is: facing its ray, as large as
    /// `rect` at its middle's scale (off the middle it is seen a little larger and off `rect` by a pixel or more).
    fn quad_over(track: u64, rect: Rect, size: [u32; 2]) -> Quad {
        let v = view(size);
        let (eye, towards) = v.ray([rect.center().x, rect.center().y]);
        let d = 2.0;
        let c = orbiters_translate::geometry::add(eye, orbiters_translate::geometry::scale(towards, d));
        let per_px = v.mirror.spans[1] * d / size[1] as f32;
        let picture = Arc::new(Painted { font_descent_px: 0., top_extra_px: 0, leading_px: 0, width: rect.width() as u32, height: rect.height() as u32, rgba: vec![255; (rect.width() * rect.height() * 4.0) as usize], quad_width: rect.width() * per_px, quad_height: rect.height() * per_px });
        Quad { track, world_source: false, pose: facing(c, towards), width: picture.quad_width, height: picture.quad_height, picture }
    }

    /// A quad of `track` seen exactly over `rect` (through [`view`]): on the plane square to the view 2 m ahead, where a rectangle is seen as a rectangle
    /// (batch 1209: windows are as large as their lines are seen, about their outline's middle).
    fn quad_seen_over(track: u64, rect: Rect, size: [u32; 2]) -> Quad {
        use orbiters_translate::geometry::{add, cross, dot, from_axes, normalized, scale, sub};
        let v = view(size);
        // On the plane square to the view 2 m ahead, where a rectangle is seen as a rectangle: the quad is seen exactly over
        // `rect` (batch 1209: windows are as large as their lines are seen; a quad facing its own ray off the middle is seen
        // larger than `rect` and off it by pixels).
        let forward = normalized(v.ray([size[0] as f32 / 2.0, size[1] as f32 / 2.0]).1);
        let on = |p: Pos2| {
            let (eye, towards) = v.ray([p.x, p.y]);
            add(eye, scale(towards, 2.0 / dot(towards, forward)))
        };
        let (left, right) = (on(pos2(rect.min.x, rect.center().y)), on(pos2(rect.max.x, rect.center().y)));
        let (top, bottom) = (on(pos2(rect.center().x, rect.min.y)), on(pos2(rect.center().x, rect.max.y)));
        let (x, y) = (sub(right, left), sub(top, bottom));
        let (width, height) = (orbiters_translate::geometry::norm(x), orbiters_translate::geometry::norm(y));
        let (x, y) = (normalized(x), normalized(y));
        let picture = Arc::new(Painted { font_descent_px: 0., top_extra_px: 0, leading_px: 0, width: rect.width() as u32, height: rect.height() as u32, rgba: vec![255; (rect.width() * rect.height() * 4.0) as usize], quad_width: width, quad_height: height });
        Quad { track, world_source: false, pose: from_axes(x, y, cross(x, y), on(rect.center())), width, height, picture }
    }

    /// A pose at `c` facing back along `towards` (the ray from the eye): as a line read there is placed.
    fn facing(c: [f32; 3], towards: [f32; 3]) -> orbiters_translate::geometry::M34 {
        let r = turn_between([0.0, 0.0, -1.0], towards);
        [[r[0][0], r[0][1], r[0][2], c[0]], [r[1][0], r[1][1], r[1][2], c[1]], [r[2][0], r[2][1], r[2][2], c[2]]]
    }

    /// The follower's frame at `t`: the view turned to `pose` at `rate`, each of `lines` (track, its direction, when last found).
    fn seen_at(size: [u32; 2], t: f64, pose: Pose, rate: [f32; 2], lines: &[(u64, V3, Option<f64>)]) -> ViewNow {
        ViewNow {
            t,
            pose,
            rate,
            opt_delta: [0.0; 2],
            lens: Some(Lens::new(size, FOV_DEFAULT_DEG)),
            step: Default::default(),
            ncc_ran: 0,
            ncc_hit: 0,
            walked: false,
            lines: lines.iter().map(|(track, dir, seen_at)| LineNow { track: *track, dir: *dir, seen_at: *seen_at, in_view: true, clipped: false, missed: 1, score: 0.9, wide: 0.0 }).collect(),
        }
    }

    /// Where a translation's window's middle is on the screen (its full unclipped centre, even when clipped at a viewport edge).
    fn middle(l: &Labels<Canvas>, track: u64) -> Option<Pos2> {
        let s = l.shown.iter().find(|s| s.track == track)?;
        s.window.at.map(|(x, y, sx, sy, _, _, _)| pos2((x - sx as i32) as f32 + s.px[0] as f32 / 2.0, (y - sy as i32) as f32 + s.px[1] as f32 / 2.0))
    }

    /// Batch 1206 (Enzo's recording: translations stayed put while the view turned, faded before the view stopped, and came back where the text had been): a
    /// translation lies on its line's direction in the world, where the follower found it, seen through the view as it will be when the screen shows it; a
    /// look read before a turn does not take it back; lost it fades (back in if found again), found far away it fades in there, and a menu takes all at once.
    #[test]
    fn a_translation_shows_where_its_line_is_in_the_world_at_the_next_refresh() {
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let mut labels: Labels<Canvas> = Labels::default();
        let rect = Rect::from_min_size(pos2(400.0, 300.0), egui::vec2(200.0, 40.0));
        let look_view = lens.view(Pose::default());
        labels.place(&[quad_over(5, rect, size)], &look_view);
        let dir = lens.direction(&Pose::default().rows(), [rect.center().x, rect.center().y]);
        let origin = Some(Pos2::ZERO);
        // The follower has not found it yet: nothing shows.
        let none = seen_at(size, 1.0, Pose::default(), [0.0; 2], &[]);
        labels.animate(0.016, false, false, Some((&none, 1.0)), Some(&look_view), origin);
        assert_eq!(labels.shown[0].alpha, 0.0, "not before the follower has it");
        // The view turned 0.2 radians left: the text went right. Found there in each frame.
        let turned = Pose { yaw: 0.2, pitch: 0.0 };
        let expect = |pose: Pose| lens.project(&pose.rows(), dir).map(|c| pos2(c[0], c[1])).unwrap();
        for k in 0..12 {
            let t = 1.0 + k as f64 * 0.016;
            let v = seen_at(size, t, turned, [0.0; 2], &[(5, dir, Some(t))]);
            labels.animate(0.016, false, false, Some((&v, t)), Some(&look_view), origin);
        }
        let at = middle(&labels, 5).unwrap();
        assert!((at - expect(turned)).length() < 1.0, "on its text after the turn: {at:?} for {:?}", expect(turned));
        // 0.2 radians at 624 pixels a radian (60 degrees over 720): about 126 pixels.
        assert!(at.x > rect.center().x + 110.0, "moved with the turn: {at:?}");
        // Turning at 1 radian a second, shown 30 ms after the frame: where the view will be then.
        let t = 1.3;
        let v = seen_at(size, t, turned, [1.0, 0.0], &[(5, dir, Some(t))]);
        labels.animate(0.016, false, false, Some((&v, t + 0.03)), Some(&look_view), origin);
        let ahead = turned.ahead([1.0, 0.0], 0.03);
        assert!((middle(&labels, 5).unwrap() - expect(ahead)).length() < 1.0, "a refresh ahead: {:?} for {:?}", middle(&labels, 5), expect(ahead));
        // A look read before the turn, placed now: it stays where its line is.
        labels.place(&[quad_over(5, rect, size)], &look_view);
        let v = seen_at(size, 1.32, turned, [0.0; 2], &[(5, dir, Some(1.32))]);
        labels.animate(0.016, false, false, Some((&v, 1.32)), Some(&look_view), origin);
        assert!((middle(&labels, 5).unwrap() - expect(turned)).length() < 1.0, "no jump back to where it was read");
        // Lost: it fades, not at once; found again, it comes back.
        let alpha = labels.shown[0].alpha;
        let lost = seen_at(size, 1.8, turned, [0.0; 2], &[(5, dir, Some(1.32))]);
        labels.animate(0.016, false, false, Some((&lost, 1.8)), Some(&look_view), origin);
        assert!(labels.shown[0].alpha < alpha && labels.shown[0].alpha > 0.5, "fading: {}", labels.shown[0].alpha);
        let v = seen_at(size, 1.82, turned, [0.0; 2], &[(5, dir, Some(1.82))]);
        labels.animate(0.016, false, false, Some((&v, 1.82)), Some(&look_view), origin);
        assert!(labels.shown[0].alpha > 0.85, "back");
        // Found again far away (lost in a fast turn and read there): it fades in there, no leap across the screen.
        let far = lens.direction(&turned.rows(), [expect(turned).x - 400.0, expect(turned).y]);
        let v = seen_at(size, 1.84, turned, [0.0; 2], &[(5, far, Some(1.84))]);
        labels.animate(0.016, false, false, Some((&v, 1.84)), Some(&look_view), origin);
        assert!(labels.shown[0].alpha < 0.15, "anew: {}", labels.shown[0].alpha);
        assert!((middle(&labels, 5).unwrap().x - (expect(turned).x - 400.0)).abs() < 1.0, "there");
        // A menu: all at once.
        labels.animate(0.016, true, false, Some((&v, 1.86)), Some(&look_view), origin);
        assert!(labels.shown.iter().all(|s| s.alpha == 0.0 && s.window.at.is_none()), "a menu takes them at once");
    }

    /// Without the follower (no capture of its own, or its frames stopped), a translation shows where its look read it while the view is still, and goes while
    /// it moves, as before batch 1206.
    #[test]
    fn without_the_follower_a_translation_shows_where_it_was_read_while_the_view_is_still() {
        let size = [1280u32, 720];
        let mut labels: Labels<Canvas> = Labels::default();
        let rect = Rect::from_min_size(pos2(400.0, 300.0), egui::vec2(200.0, 40.0));
        let look_view = view(size);
        labels.place(&[quad_seen_over(5, rect, size)], &look_view);
        for _ in 0..12 {
            labels.animate(0.016, false, false, None, Some(&look_view), Some(Pos2::ZERO));
        }
        assert!((middle(&labels, 5).unwrap() - rect.center()).length() < 1.5, "over its line: {:?}", middle(&labels, 5));
        for _ in 0..12 {
            labels.animate(0.016, false, true, None, Some(&look_view), Some(Pos2::ZERO));
        }
        assert!(labels.shown.is_empty() || labels.shown[0].alpha == 0.0, "the view moved: gone");
    }

    /// Batch 1206: VRChat's camera panel on the desktop, its Translate tile on: its picture inside the rim is what is read, and the tile lies beside the QR code's,
    /// outward, whole in the window, at Enzo's screen size and at 720 tall.
    #[test]
    fn the_camera_s_picture_is_read_inside_its_rim_and_its_translate_tile_shows_beside_the_qr_code() {
        let panel = Rect::from_min_max(pos2(332.0, 185.0), pos2(948.0, 535.0));
        assert_eq!(camera_area(panel, egui::vec2(1280.0, 720.0)), Some([341, 194, 598, 332]));
        assert_eq!(camera_area(panel.translate(egui::vec2(400.0, 0.0)), egui::vec2(1280.0, 720.0)), None, "not wholly in the window");
        for client in [egui::vec2(1280.0, 720.0), egui::vec2(2560.0, 1440.0)] {
            let panel = Rect::from_center_size(pos2(client.x / 2.0, client.y / 2.0), egui::vec2(616.0, 350.0) * client.y / 720.0);
            let places = super::super::zones::camera_on_screen(panel, client);
            let at = |zone| places.iter().find(|p| p.zone == zone).map(|p| p.rect);
            let (qr, translate) = (at(super::super::zones::Zone::CameraQr).unwrap(), at(super::super::zones::Zone::CameraTranslate).expect("the Translate tile"));
            assert!(translate.right() < qr.left() && (translate.top() - qr.top()).abs() < 1.0 && (translate.size() - qr.size()).length() < 1.5, "{client:?}: {translate:?} beside {qr:?}");
            assert!(!translate.intersects(panel) && translate.left() >= 0.0, "{client:?}: off the panel, in the window");
        }
    }

    /// The next refresh of the screen is ahead of now, within a refresh.
    #[test]
    fn the_next_refresh_is_just_ahead() {
        // The refresh after the next 2 ms, and never more than a refresh further, from the last one Windows names (long past, just past, now).
        for (now, vblank, period) in [(100.0, 50.0, 1.0 / 60.0), (100.0, 99.999, 1.0 / 144.0), (100.0, 99.95, 0.011), (100.0, 100.0, 0.016)] {
            let at = timing::next_refresh(now, vblank, period);
            assert!(at >= now + 0.002 && at < now + 0.002 + period + 1e-9, "{now} {vblank} {period}: {at}");
            assert!(((at - vblank) / period - ((at - vblank) / period).round()).abs() < 1e-6 || at == vblank, "on a refresh: {at}");
        }
        // The real one, against this clock read on each side of the call (not against a time this thread may not get on a
        // loaded machine: read before the call, the test lost half a second to other work once and failed).
        let before = timing::seconds();
        let at = timing::shows_at();
        let after = timing::seconds();
        assert!(at > before && at < after + 0.002 + 0.1, "{before} {at} {after}");
    }

    /// Batch 1130 M round 12, in the world since batch 1206: a line the follower holds is where the tracker looks for it when read again (else read again after
    /// a turn it was a new line, shown two looks later, while the old one stayed where its text had been).
    #[test]
    fn the_tracker_holds_a_followed_line_where_the_follower_found_it() {
        use orbiters_translate::track::{Colours, Track as Followed};
        let size = [1280u32, 720];
        let v = view(size);
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let quad = quad_over(9, Rect::from_min_size(pos2(400.0, 300.0), egui::vec2(200.0, 40.0)), size);
        let mut core = Core::new(None, Box::new(Echo), Reader { target: "en".into(), reads: vec![] });
        let placed = Placed { pose: quad.pose, width: quad.width, height: quad.height, measured: false, distance: 2.0 };
        core.tracker.tracks.push(Followed {
            spelling: Default::default(),
            vouched: false,
            source_strokes: None,
            mirror_delay_step: 0,
            inconclusive_opening: None,
            id: 9,
            text: "Flight Tool".into(),
            key: "flight tool".into(),
            confidence: 0.9,
            placed,
            colours: Colours { background: [0; 3], text: [255; 3] },
            context: Vec::new(),
            first: 0.0,
            first_view: ([0.0; 3], [0.0; 3]),
            on_world: false,
            away_at: f64::MIN,
            empty_openings: 0,
            first_shown_at: None,
            last_seen: 0.0,
            in_view: 0.0,
            moved_at: [0.0; 2],
            in_eye: [0.0; 3],
            sightings: 2,
            misses: 3,
            first_miss: 0.0,
            born_moving: false,
            returned: false,
            first_failed_check: None,
            check_interval: 10.0,
            retry_after: 0.0,
            retry_open: false,
            pending_source: None,
            unverified_peeks: 0,
            world_source: false,
            ink_bounded: false, leading_room: 0.0, letter_body: None, clear: [None; 2],
            needs_still: false,
        });
        let now = Rect::from_min_size(pos2(150.0, 340.0), egui::vec2(200.0, 40.0));
        // As a line of that size read there would be placed.
        let (eye, towards) = v.ray([now.center().x, now.center().y]);
        let there = Quad { pose: facing(orbiters_translate::geometry::add(eye, orbiters_translate::geometry::scale(towards, 2.0)), towards), ..quad.clone() };
        let was = screen_rect(&there, size).unwrap();
        held_where_followed(&mut core, &[(9, lens.direction(&Pose::default().rows(), [now.center().x, now.center().y]))], 5.0);
        let c = v.project(core.tracker.tracks[0].placed.centre()).unwrap();
        assert!((pos2(c[0], c[1]) - now.center()).length() < 1.0, "{c:?} for {:?}", now.center());
        let r = screen_rect(&Quad { pose: core.tracker.tracks[0].placed.pose, ..quad }, size).unwrap();
        // (Off the middle, a flat picture stretches it: its box is not centred on its middle, here as much for a line read there. Turned with the view it
        // keeps its own slant about its ray, which the shortest turn to a fresh one does not: a pixel or two.)
        assert!((r.center() - was.center()).length() < 3.0, "its translation where a line read there shows: {r:?} for {was:?}");
        assert!((r.width() / was.width() - 1.0).abs() < 0.03 && (r.height() / was.height() - 1.0).abs() < 0.03, "as a line read there: {r:?} for {was:?}");
        let t = &core.tracker.tracks[0];
        assert!(t.misses == 0 && t.last_seen < 5.0 && t.last_seen > 4.99, "confirmed just before the look, not as read in it: {} {}", t.misses, t.last_seen);
    }

    /// A translation drawn over a recorded frame, where the window would be ([`replay_a_recording`]).
    struct Canvas {
        px: [u32; 2],
        picture: Vec<u8>,
        /// `(dst_x, dst_y, src_x, src_y, vis_w, vis_h, alpha)`
        at: Option<(i32, i32, u32, u32, u32, u32, u8)>,
    }

    impl Surface for Canvas {
        fn made(px: [u32; 2]) -> Option<Self> {
            Some(Self { px, picture: Vec::new(), at: None })
        }
        fn show(&mut self, premultiplied: &[u8]) {
            self.picture = premultiplied.to_vec();
        }
        fn px(&self) -> [u32; 2] {
            self.px
        }
        fn put(&mut self, at: POINT, alpha: u8) {
            self.at = Some((at.x, at.y, 0, 0, self.px[0], self.px[1], alpha));
        }
        fn put_clipped(&mut self, at: POINT, src: [u32; 2], size: [u32; 2], alpha: u8) {
            self.at = Some((at.x, at.y, src[0], src[1], size[0], size[1], alpha));
        }
        fn take_down(&mut self) {
            self.at = None;
        }
    }

    /// Follow mouse turns off: no listener and no registration even with VRChat in front, and a mouse packet still queued moves
    /// nothing and teaches nothing. On again, the listener comes back; off again, its registration goes.
    #[cfg(windows)]
    #[test]
    fn follow_mouse_turns_off_registers_nothing_and_no_packet_moves_the_view() {
        use super::super::desk_mouse::{record_relative_packet, registered, RAW_REGISTRATION};
        use orbiters_translate::mouse_view::GateState;
        // One raw-input registration for the process, which any other test's listener takes and removes: its own process
        // (`desk_mouse`'s review test, batch 1214).
        if !super::super::alone_in_a_process("overlay::orbit::desk_translate::tests::follow_mouse_turns_off_registers_nothing_and_no_packet_moves_the_view") {
            return;
        }
        let _one = RAW_REGISTRATION.lock().unwrap_or_else(|e| e.into_inner());
        assert!(!TranslateSettings::default().follow_mouse, "off unless chosen");
        let saved: TranslateSettings = serde_json::from_str(r#"{"enabled":true,"window_on":true}"#).unwrap();
        assert!(!saved.follow_mouse, "settings saved before the switch read as off");
        let mut host = Host::default();
        let fusion = Arc::new(Mutex::new(MouseViewFusion::new(Default::default(), None)));
        let gate = Arc::new(GateContext::default());
        let counters = Arc::new(MouseCounters::default());
        gate.set_menus(false, false, false, true);
        let still = |fu: &Arc<Mutex<MouseViewFusion>>| {
            let f = fu.locked();
            (f.current_pose(), f.calibration(), f.calibration_generation(), f.pending_correction())
        };
        let before = still(&fusion);
        let wait_for = |want: bool| {
            let start = Instant::now();
            // A hang guard, not a measure: the listener's thread acts when a loaded computer runs it (`desk_mouse`'s review test).
            while registered().is_empty() == want && start.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        host.follow_mouse(false, &fusion, &gate, &counters);
        // What `update` asks with VRChat in front, its view translated.
        gate.want_input(host.raw_mouse.is_some());
        assert!(host.raw_mouse.is_none() && !gate.wants_input());
        std::thread::sleep(Duration::from_millis(100));
        assert!(registered().is_empty(), "the mouse is listened to with Follow mouse turns off");
        for i in 0..200 {
            assert!(!record_relative_packet(&fusion, &gate, &counters, i as f64 * 0.002, 9, 3, GateState::OPEN));
        }
        assert_eq!(still(&fusion), before, "a mouse packet moved the view or taught the calibration");
        assert_eq!(counters.take_log(), (0, 0, 0), "a packet reached the gate");

        host.follow_mouse(true, &fusion, &gate, &counters);
        gate.want_input(host.raw_mouse.is_some());
        wait_for(true);
        assert!(!registered().is_empty(), "on: listened to again");
        host.follow_mouse(false, &fusion, &gate, &counters);
        wait_for(false);
        assert!(registered().is_empty() && host.raw_mouse.is_none() && !gate.wants_input(), "off again: the registration stays");
        assert!(!record_relative_packet(&fusion, &gate, &counters, 1.0, 9, 3, GateState::OPEN));
        assert_eq!(still(&fusion).0, before.0);
    }

    /// Mouse-driven view prediction moves covers with zero delay, clips them cleanly at client
    /// edges instead of dropping them, and keeps their world anchor alive once rotated off-screen.
    #[test]
    fn review_offscreen_anchor_does_not_wake_on_high_rate_mouse_stream() {
        use super::super::desk_mouse::record_relative_packet;
        use orbiters_translate::mouse_view::GateState;
        let size = [960, 540];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let front = Pose::default();
        let away = Pose { yaw: 2.2, pitch: 0.0 };
        let v = lens.view(front);
        let mut labels: Labels<Canvas> = Labels::default();
        labels.place(&[quad_over(1, Rect::from_min_size(pos2(400., 250.), egui::vec2(80., 30.)), size)], &v);
        labels.animate_fused(0.25, false, false, false, Some((front, lens, None)), Some(&v), Some(Pos2::ZERO), size);
        assert!(labels.has_visible_covers());

        // Turn away: cover is retained off-screen, so visible flag drops to false.
        let c_away = labels.animate_fused(0.016, false, false, false, Some((away, lens, None)), Some(&v), Some(Pos2::ZERO), size);
        assert_eq!(c_away.away, 1);
        assert!(!labels.has_visible_covers());

        let fusion = Mutex::new(MouseViewFusion::new(Default::default(), None));
        let gate_ctx = GateContext::default();
        let counters = MouseCounters::default();
        gate_ctx.want_input(true);
        gate_ctx.set_menus(false, false, false, labels.has_visible_covers());
        let mut wakeups = 0u32;
        for i in 0..200 {
            if record_relative_packet(&fusion, &gate_ctx, &counters, i as f64 * 0.002, 5, 0, GateState::OPEN) {
                wakeups += 1;
            }
        }
        assert_eq!(wakeups, 0, "off-screen anchor woke the menu loop {wakeups} times");

        // Turning back restores visibility and packets wake again.
        labels.animate_fused(0.016, false, false, false, Some((front, lens, None)), Some(&v), Some(Pos2::ZERO), size);
        assert!(labels.has_visible_covers());
        gate_ctx.set_menus(false, false, false, labels.has_visible_covers());
        assert!(record_relative_packet(&fusion, &gate_ctx, &counters, 1.0, 5, 0, GateState::OPEN));
    }

    #[test]
    fn review_independent_optical_pose_stays_still_under_false_mouse_turn() {
        use orbiters_translate::mouse_view::GateState;
        use orbiters_translate::scene_sim::{Room, Shot};
        let room = Room::panels(7);
        let (w, h) = (240u32, 135u32);
        let mut follower = DeskFollower::new([w * 4, h * 4], 4.0);
        let mut fusion = MouseViewFusion::new(Default::default(), None);
        let shot = Shot { size: [w, h], fov_v_deg: 60.0, pose: Pose::default(), eye: [0.0; 3] };
        let frame0 = room.render(&shot);
        let frame1 = room.render(&shot);
        // Feed a false mouse turn while the rendered room is completely still.
        fusion.push_mouse(0.0, 0, 0, GateState::OPEN);
        fusion.push_mouse(0.016, 40, 0, GateState::OPEN);
        let _ = follower.step_view(&frame0, 0.0, None);
        let prior = fusion.prior_delta_for_optical(0.0, 0.016);
        let (step, _, _) = follower.step_view(&frame1, 0.016, prior);
        assert!(step.sure);
        let pred = fusion.current_pose();
        let opt = follower.view.now().unwrap().1;
        assert!(pred.yaw.abs() > 0.08, "mouse prediction should have moved: {pred:?}");
        assert!(opt.yaw.abs() < 0.005 && opt.pitch.abs() < 0.005, "independent optical pose must stay still: {opt:?}");
    }

    #[test]
    fn review_a_stalled_frame_still_has_its_real_age() {
        let (t, age) = frame_show_time(100.0, 100.25);
        assert_eq!((t, age), (100.0, 250.0));
    }

    #[test]
    fn review_an_anchor_expires_even_if_no_new_read_finishes() {
        let size = [960, 540];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let v = lens.view(Pose::default());
        let mut labels: Labels<Canvas> = Labels::default();
        labels.place(&[quad_over(1, Rect::from_min_size(pos2(400., 250.), egui::vec2(80., 30.)), size)], &v);
        for _ in 0..610 {
            labels.animate_fused(0.1, false, false, false, Some((Pose::default(), lens, None)), Some(&v), Some(Pos2::ZERO), size);
        }
        assert!(labels.shown.iter().all(|l| l.window.at.is_none()), "obsolete board still shown after a minute");
    }

    #[test]
    fn review_visible_board_expires_without_ocr_even_with_optical_hits() {
        let size = [960, 540];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let v = lens.view(Pose::default());
        let mut labels: Labels<Canvas> = Labels::default();
        labels.place(&[quad_over(1, Rect::from_min_size(pos2(400., 250.), egui::vec2(80., 30.)), size)], &v);
        let dir = labels.shown[0].dir;
        // Without OCR or optical evidence, visible board expires promptly (~6 s).
        for _ in 0..70 {
            labels.animate_fused(0.1, false, false, false, Some((Pose::default(), lens, None)), Some(&v), Some(Pos2::ZERO), size);
        }
        assert!(labels.shown.iter().all(|l| l.window.at.is_none()), "unconfirmed visible board did not expire");

        // Even with continuous optical NCC hits, a board without a genuine OCR read expires at AWAY_S (60 s).
        let mut labels2: Labels<Canvas> = Labels::default();
        labels2.place(&[quad_over(2, Rect::from_min_size(pos2(400., 250.), egui::vec2(80., 30.)), size)], &v);
        for k in 1..=610 {
            let t = k as f64 * 0.1;
            let opt = seen_at(size, t, Pose::default(), [0.0; 2], &[(2, dir, Some(t))]);
            labels2.animate_fused(0.1, false, false, false, Some((Pose::default(), lens, Some(&opt))), Some(&v), Some(Pos2::ZERO), size);
        }
        assert!(labels2.shown.is_empty(), "NCC-only board must still expire without genuine OCR");
    }

    #[test]
    fn review_walking_while_offscreen_requires_new_read_before_showing() {
        let size = [960, 540];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let front = Pose::default();
        let away = Pose { yaw: 2.2, pitch: 0.0 };
        let v = lens.view(front);
        let mut labels: Labels<Canvas> = Labels::default();
        labels.place(&[quad_over(1, Rect::from_min_size(pos2(400., 250.), egui::vec2(80., 30.)), size)], &v);
        let draw = |labels: &mut Labels<Canvas>, pose| labels.animate_fused(0.25, false, false, false, Some((pose, lens, None)), Some(&v), Some(Pos2::ZERO), size);
        assert_eq!(draw(&mut labels, front).shown, 1);
        assert_eq!(draw(&mut labels, away).away, 1);
        // Player walked while board was out of sight: looking back must NOT show at old angle before OCR confirms.
        labels.walked();
        assert_eq!(draw(&mut labels, front).shown, 0);
        // Once fresh OCR reads the board again, it displays normally.
        labels.confirm_read(&[1]);
        assert_eq!(draw(&mut labels, front).shown, 1);
    }

    #[test]
    fn review_late_ocr_after_instance_transition_is_rejected() {
        let size = [960, 540];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let v = lens.view(Pose::default());
        let shared = Mutex::new(Shared::default());
        let epoch_before = shared.locked().view_generation;
        // Instance / world transition bumps view_generation.
        shared.locked().view_generation = epoch_before.wrapping_add(1);
        let make_scene = || orbiters_translate::core::Scene {
            quads: vec![quad_over(99, Rect::from_min_size(pos2(400., 250.), egui::vec2(80., 30.)), size)],
            lines: 1,
            activity: Activity::Looking,
            ..Default::default()
        };
        assert!(!publish_scene_if_current(&shared, epoch_before, make_scene(), v, 1, None));
        assert!(shared.locked().scene.is_none(), "stale OCR result leaked into new scene");
        // Current-epoch OCR result is accepted.
        let epoch_now = shared.locked().view_generation;
        assert!(publish_scene_if_current(&shared, epoch_now, make_scene(), v, 2, None));
        assert!(shared.locked().scene.is_some());
    }

    /// The worst visible failure: a mouse burst VRChat does not turn its view with (a menu the gate did not see). A cover may slide only until the frames
    /// show that the view stayed (their delay); from then on it is held back rather than creeping back over the wrong text, and it comes back on its text.
    /// Two bursts: a fast one the optical safety net suppresses, and a slower one it does not (the slow drift blend's case).
    #[test]
    fn a_mouse_burst_the_view_did_not_follow_holds_covers_back_instead_of_sliding_them() {
        use orbiters_translate::mouse_view::{CalibrationState, GateState, VrchatInputConfig};
        let size = [960u32, 540];
        let lens = Lens::new(size, 45.0);
        let look_view = lens.view(Pose::default());
        let rect = Rect::from_min_size(pos2(440.0, 255.0), egui::vec2(80.0, 30.0));
        let truth = rect.center();
        let dt = 1.0 / 60.0;
        // (counts a packet, packets): 1.8 deg a frame for 6 frames, 1.2 deg a frame for 12.
        for (counts, packets) in [(12, 6), (8, 12)] {
            let run = |hold: bool| -> (u32, f32, Option<f64>) {
                let mut labels: Labels<Canvas> = Labels::default();
                labels.place(&[quad_over(3, rect, size)], &look_view);
                let mut fusion = MouseViewFusion::new(
                    VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(45.0) },
                    Some(CalibrationState { base_deg_per_count: 0.15, game_latency_s: 0.016, ..Default::default() }),
                );
                let mut doubt = DoubtHold::default();
                let (mut sliding, mut worst_late, mut back_at) = (0u32, 0.0f32, None);
                let mut prev_frame: Option<f64> = None;
                let burst_end = 0.5 + packets as f64 * dt;
                for i in 0..150 {
                    let t = i as f64 * dt;
                    let burst = (30..30 + packets).contains(&i);
                    fusion.push_mouse(t, if burst { counts } else { 0 }, 0, GateState::OPEN);
                    // VRChat's frames, 60 ms late to the follower, all of a view that never turned.
                    let frame = t - 0.06;
                    if frame > 0.0 {
                        if let Some(p) = prev_frame {
                            fusion.on_optical(p, frame, [0.0, 0.0], true, None);
                        }
                        prev_frame = Some(frame);
                    }
                    let held = hold && doubt.step(fusion.doubt_rad() * lens.f(), t);
                    if held {
                        fusion.absorb_pending();
                    }
                    fusion.tick_blend(t, dt as f32);
                    let p = fusion.pose_for_present(t, t);
                    labels.animate_fused(dt as f32, false, held, false, Some((p, lens, None)), Some(&look_view), Some(Pos2::ZERO), size);
                    let Some(m) = middle(&labels, 3) else { continue };
                    let err = (m - truth).length();
                    // The first frame that can show the burst is the follower's 60 ms and the game's 16 ms after its first packet; two frames more to see it.
                    if t >= 0.5 + 0.06 + 0.016 + 2.0 * dt && err > DOUBT_HIDE_PX + 12.0 {
                        sliding += 1;
                    }
                    if t > burst_end + 0.5 {
                        worst_late = worst_late.max(err);
                    }
                    if t > burst_end && err <= 3.0 && back_at.is_none() {
                        back_at = Some(t - burst_end);
                    }
                }
                (sliding, worst_late, back_at)
            };
            let (old_sliding, _, _) = run(false);
            assert!(old_sliding > 0, "{counts}x{packets}: without the hold the cover slides over the wrong text (the regression this guards)");
            let (sliding, worst_late, back_at) = run(true);
            assert_eq!(sliding, 0, "{counts}x{packets}: a cover was shown off its text after the frames showed the view had not turned");
            assert!(worst_late <= 2.0, "{counts}x{packets}: back {worst_late:.1} px from its text");
            assert!(back_at.is_some_and(|s| s <= 0.4), "{counts}x{packets}: back on its text {back_at:?} s after the burst");
        }
    }

    /// The hold's other side: turns the view does follow (slow pans, reversals, a fast flick), with the frames 60 ms late and a little noisy, never hold
    /// a cover back. A cover hidden on every ordinary turn would be the feature off.
    #[test]
    fn turns_the_view_follows_never_hold_covers_back() {
        use orbiters_translate::mouse_view::{CalibrationState, GateState, VrchatInputConfig};
        let lens = Lens::new([960, 540], 45.0);
        let dpc = 0.15f64;
        let mut fusion = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(45.0) },
            Some(CalibrationState { base_deg_per_count: dpc as f32, game_latency_s: 0.016, ..Default::default() }),
        );
        let mut doubt = DoubtHold::default();
        // Every packet sent (time, counts), to know where VRChat's view is at any time: its packets 16 ms before.
        let mut sent: Vec<(f64, f64, f64)> = Vec::new();
        let view_at = |sent: &[(f64, f64, f64)], t: f64| -> [f32; 2] {
            let (x, y) = sent.iter().filter(|p| p.0 <= t - 0.016).fold((0.0, 0.0), |a, p| (a.0 + p.1, a.1 + p.2));
            [(-x * dpc).to_radians() as f32, (y * dpc).to_radians() as f32]
        };
        let dt = 1.0 / 60.0;
        let (mut rx, mut ry, mut held, mut worst_doubt) = (0.0f64, 0.0f64, 0u32, 0.0f32);
        let mut prev_frame: Option<f64> = None;
        for i in 0..600 {
            let t = i as f64 * dt;
            // Degrees a second: a 40 deg/s pan reversing every 0.8 s, a 150 deg/s flick and back, a slow 10 deg/s pan with some pitch, then still.
            let (yaw_speed, pitch_speed) = match t {
                t if t < 4.0 => (if ((t / 0.8) as i32) % 2 == 0 { 40.0 } else { -40.0 }, 0.0),
                t if t < 4.25 => (150.0, 0.0),
                t if t < 4.5 => (-150.0, 0.0),
                t if t < 8.0 => (10.0, 4.0),
                _ => (0.0, 0.0),
            };
            for k in 0..4 {
                let tp = t + k as f64 * dt / 4.0;
                rx += yaw_speed * dt / 4.0 / dpc;
                ry += pitch_speed * dt / 4.0 / dpc;
                let (dx, dy) = (rx.round(), ry.round());
                rx -= dx;
                ry -= dy;
                sent.push((tp, dx, dy));
                fusion.push_mouse(tp, dx as i32, dy as i32, GateState::OPEN);
            }
            let frame = t - 0.06;
            if frame > 0.0 {
                if let Some(p) = prev_frame {
                    let (a, b) = (view_at(&sent, p), view_at(&sent, frame));
                    let noise = if i % 2 == 0 { 0.0004 } else { -0.0004 };
                    fusion.on_optical(p, frame, [b[0] - a[0] + noise, b[1] - a[1]], true, None);
                }
                prev_frame = Some(frame);
            }
            let px = fusion.doubt_rad() * lens.f();
            worst_doubt = worst_doubt.max(px);
            if doubt.step(px, t) {
                held += 1;
                fusion.absorb_pending();
            }
            fusion.tick_blend(t, dt as f32);
        }
        assert_eq!(held, 0, "covers held back {held} frames on turns the view followed (worst doubt {worst_doubt:.1} px)");
        // Measured 18.7 px, on the 150 deg/s flick (a packet's step and the lag's interpolation): the margin is thinnest on the fastest turns.
        assert!(worst_doubt < DOUBT_HIDE_PX * 0.75, "the doubt came within a quarter of hiding: {worst_doubt:.1} px");
    }

    /// Batch 1211 live run: VRChat's cursor lock was not recognised, so every packet met a closed gate and only the frames turned the view. The
    /// frames' catching up was counted as doubt and covers were held back on 112 turns in 10 s. A turn the mouse took no part in is followed, never
    /// held: fast turns (300 deg/s) seen only in the frames, with packets arriving at a closed gate.
    #[test]
    fn turns_only_the_frames_see_never_hold_covers_back() {
        use orbiters_translate::mouse_view::{CalibrationState, GateState, VrchatInputConfig};
        let lens = Lens::new([960, 540], 45.0);
        let mut fusion = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(45.0) },
            Some(CalibrationState { base_deg_per_count: 0.15, game_latency_s: 0.016, ..Default::default() }),
        );
        let closed = GateState { cursor_clipped: false, ..GateState::OPEN };
        let mut doubt = DoubtHold::default();
        let dt = 1.0 / 60.0;
        let (mut held, mut prev_frame, mut view) = (0u32, None::<(f64, f32)>, 0.0f32);
        for i in 0..300 {
            let t = i as f64 * dt;
            let speed = match t {
                t if t < 1.0 => 300.0f32,
                t if t < 2.0 => -300.0,
                t if t < 3.0 => 40.0,
                _ => 0.0,
            };
            assert!(!fusion.push_mouse(t, (speed / 60.0 / 0.15) as i32, 0, closed), "a closed gate takes nothing");
            view += (-speed * dt as f32).to_radians();
            let frame = t - 0.06;
            if frame > 0.0 {
                if let Some((p, at)) = prev_frame {
                    // The frames show the view 60 ms ago.
                    let then = view - (-speed * 0.06).to_radians();
                    fusion.on_optical(p, frame, [then - at, 0.0], true, None);
                    prev_frame = Some((frame, then));
                } else {
                    prev_frame = Some((frame, view));
                }
            }
            if doubt.step(fusion.doubt_rad() * lens.f(), t) {
                held += 1;
                fusion.absorb_pending();
            }
            fusion.tick_blend(t, dt as f32);
        }
        assert_eq!(held, 0, "covers held back {held} frames on turns only the frames saw");
    }

    #[test]
    fn covers_are_held_back_only_while_the_doubt_lasts_and_come_back_after_a_calm() {
        let mut d = DoubtHold::default();
        assert!(!d.step(20.0, 0.0), "a doubt under the threshold shows");
        assert!(d.step(40.0, 0.01), "over it: held back");
        assert!(d.step(5.0, 0.02), "calm starts");
        assert!(d.step(12.0, 0.10), "not calm enough: the calm starts again");
        assert!(d.step(4.0, 0.11));
        assert!(d.step(4.0, 0.25), "0.14 s of calm");
        assert!(!d.step(4.0, 0.27), "0.16 s of calm: shown again");
        assert!(d.step(f32::NAN, 0.3), "an unknown doubt holds back");
    }

    #[test]
    fn a_translation_tracks_from_mouse_and_clips_at_edges() {
        use orbiters_translate::mouse_view::{CalibrationState, GateState, VrchatInputConfig};
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let mut labels: Labels<Canvas> = Labels::default();
        let rect = Rect::from_min_size(pos2(300.0, 300.0), egui::vec2(200.0, 40.0));
        let look_view = lens.view(Pose::default());
        labels.place(&[quad_over(7, rect, size)], &look_view);
        let dir = labels.shown[0].dir;
        let mut fusion = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(FOV_DEFAULT_DEG) },
            Some(CalibrationState { base_deg_per_count: 0.2, game_latency_s: 0.0, ..Default::default() }),
        );
        // Bring cover to full opacity while looking straight ahead.
        for k in 0..12 {
            let t = k as f64 * 0.016;
            let p = fusion.pose_for_present(t, t);
            labels.animate_fused(0.016, false, false, false, Some((p, lens, None)), Some(&look_view), Some(Pos2::ZERO), size);
        }
        assert!((labels.shown[0].alpha - 1.0).abs() < 1e-3);
        // Turn right via mouse so the cover crosses the left client edge (centre near x = 40, half-width = 100).
        // Rect centre x = 400 is -21.1 deg from centre (640); turning right 22.8 deg (114 counts) puts it near x = +40.
        fusion.push_mouse(0.20, 114, 0, GateState::OPEN);
        let p_edge = fusion.pose_for_present(0.20, 0.20);
        let expected = lens.project(&p_edge.rows(), dir).expect("near left edge");
        assert!(expected[0] > -50.0 && expected[0] < 95.0, "expected near left edge: {expected:?}");
        let counts = labels.animate_fused(0.016, false, false, false, Some((p_edge, lens, None)), Some(&look_view), Some(Pos2::ZERO), size);
        assert_eq!(counts.shown, 1, "still visible while straddling left edge");
        assert_eq!(counts.clipped, 1, "marked clipped");
        let (dx, _, sx, _, vw, _, a) = labels.shown[0].window.at.expect("drawn clipped");
        assert_eq!(dx, 0, "clamped to left edge");
        assert!(sx > 0 && vw < 200 && vw >= 4, "clipped source/width: sx={sx} vw={vw}");
        assert_eq!(a, 255);
        assert!((middle(&labels, 7).unwrap() - pos2(expected[0], expected[1])).length() < 1.5);
        // Turn further right so the cover leaves the viewport completely: window hidden, anchor kept alive.
        fusion.push_mouse(0.22, 200, 0, GateState::OPEN);
        let p_off = fusion.pose_for_present(0.22, 0.22);
        let counts = labels.animate_fused(0.016, false, false, false, Some((p_off, lens, None)), Some(&look_view), Some(Pos2::ZERO), size);
        assert_eq!(counts.shown, 0);
        assert_eq!(counts.away, 1);
        assert!(labels.shown[0].window.at.is_none());
        assert_eq!(labels.shown.len(), 1, "anchor retained while away");
    }

    /// Looking away and looking back restores the same cover at the same place on the very first
    /// frame (full opacity, before any new OCR reading arrives), even if an OCR look happened while
    /// facing away.
    #[test]
    fn looking_away_and_back_shows_the_same_cover_at_once() {
        use orbiters_translate::mouse_view::{CalibrationState, GateState, VrchatInputConfig};
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let mut labels: Labels<Canvas> = Labels::default();
        let rect = Rect::from_min_size(pos2(540.0, 340.0), egui::vec2(200.0, 40.0));
        let quad = quad_seen_over(11, rect, size);
        let look_view = lens.view(Pose::default());
        labels.place(&[quad.clone()], &look_view);
        let mut fusion = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(FOV_DEFAULT_DEG) },
            Some(CalibrationState { base_deg_per_count: 0.2, game_latency_s: 0.0, ..Default::default() }),
        );
        for k in 0..12 {
            let t = k as f64 * 0.016;
            let p = fusion.pose_for_present(t, t);
            labels.animate_fused(0.016, false, false, false, Some((p, lens, None)), Some(&look_view), Some(Pos2::ZERO), size);
        }
        let before_mid = middle(&labels, 11).unwrap();
        let before_px = labels.shown[0].px;
        // Turn 100 deg left (500 counts): cover leaves viewport.
        fusion.push_mouse(0.25, -500, 0, GateState::OPEN);
        let p_away = fusion.pose_for_present(0.25, 0.25);
        let c_away = labels.animate_fused(0.016, false, false, false, Some((p_away, lens, None)), Some(&look_view), Some(Pos2::ZERO), size);
        assert_eq!(c_away.away, 1);
        assert!(labels.shown[0].window.at.is_none());
        // Simulate an OCR look occurring while looking away (the track is still alive in core.tracker within away_s).
        let away_view = lens.view(p_away);
        labels.place(&[quad], &away_view);
        assert_eq!(labels.shown[0].px, before_px, "off-screen cover geometry preserved across off-axis look");
        // Turn back 100 deg right: on the VERY FIRST frame (no new OCR!), cover is immediately visible at full opacity.
        fusion.push_mouse(1.50, 500, 0, GateState::OPEN);
        let p_back = fusion.pose_for_present(1.50, 1.50);
        let c_back = labels.animate_fused(0.008, false, false, false, Some((p_back, lens, None)), Some(&look_view), Some(Pos2::ZERO), size);
        assert_eq!(c_back.shown, 1, "restored on first frame back");
        assert!((labels.shown[0].alpha - 1.0).abs() < 1e-3, "full opacity at once: {}", labels.shown[0].alpha);
        let back_mid = middle(&labels, 11).unwrap();
        assert!((back_mid - before_mid).length() < 1.5, "same place: before={before_mid:?} back={back_mid:?}");
    }

    /// Covers never vanish because per-line NCC misses during camera movement/motion blur; they
    /// only fade out when a fresh reading removes the track.
    #[test]
    fn covers_survive_motion_without_ncc_and_only_fade_when_reading_removes_them() {
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let mut labels: Labels<Canvas> = Labels::default();
        let rect = Rect::from_min_size(pos2(540.0, 340.0), egui::vec2(200.0, 40.0));
        let look_view = lens.view(Pose::default());
        labels.place(&[quad_over(13, rect, size)], &look_view);
        for k in 0..12 {
            labels.animate_fused(0.016, false, false, false, Some((Pose::default(), lens, None)), Some(&look_view), Some(Pos2::ZERO), size);
            let _ = k;
        }
        // Pan continuously for 2 seconds while optical NCC never matches (score 0, seen_at None).
        for k in 1..=120 {
            let t = 0.2 + k as f64 * 0.016;
            let pose = Pose { yaw: 0.12 * (t as f32 * 4.0).sin(), pitch: 0.05 * (t as f32 * 3.0).cos() };
            let missed = ViewNow {
                t,
                pose,
                rate: [0.5, 0.0],
                opt_delta: [0.0; 2],
                lens: Some(lens),
                step: Default::default(),
                ncc_ran: 0,
                ncc_hit: 0,
                walked: false,
                lines: vec![LineNow { track: 13, dir: labels.shown[0].dir, seen_at: None, in_view: true, clipped: false, missed: 1, score: 0.0, wide: 0.0 }],
            };
            let c = labels.animate_fused(0.016, false, false, true, Some((pose, lens, Some(&missed))), Some(&look_view), Some(Pos2::ZERO), size);
            assert_eq!(c.shown, 1, "frame {k}: cover must survive without NCC hits");
            assert!((labels.shown[0].alpha - 1.0).abs() < 1e-3);
        }
        // Now a fresh still reading says the text is gone -> cover fades out cleanly.
        labels.place(&[], &look_view);
        for _ in 0..16 {
            labels.animate_fused(0.016, false, false, false, Some((Pose::default(), lens, None)), Some(&look_view), Some(Pos2::ZERO), size);
        }
        assert!(labels.shown.is_empty(), "removed cleanly after fresh reading dropped it");
    }

    /// By lines (a Mac: the frames alone tell the view): a translation goes where its own line was found, at once; looked for and not found it goes away, and is back
    /// where the line is found again; a new one shows only once the frames have shown its line, except where some of the line is out of the picture and it cannot be looked for.
    #[test]
    fn by_lines_a_translation_is_where_its_line_was_found_or_nowhere() {
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let still = Pose::default();
        let look_view = lens.view(still);
        let frame = |labels: &mut Labels<Canvas>, t: f64, at: Pos2, seen: Option<f64>, clipped: bool| {
            let mut v = seen_at(size, t, still, [0.0; 2], &[(21, lens.direction(&still.rows(), [at.x, at.y]), seen)]);
            (v.ncc_ran, v.lines[0].clipped) = (1, clipped);
            labels.animate_fused(0.033, false, false, false, Some((still, lens, Some(&v))), Some(&look_view), Some(Pos2::ZERO), size).shown
        };
        let rect = Rect::from_min_size(pos2(540.0, 340.0), egui::vec2(200.0, 40.0));
        let new = || {
            let mut labels: Labels<Canvas> = Labels { by_lines: true, ..Labels::default() };
            labels.place(&[quad_over(21, rect, size)], &look_view);
            labels.confirm_read(&[21]);
            labels
        };
        let mut labels = new();
        // Read, but whoever walks is elsewhere by now: nothing is drawn at the old place.
        for k in 0..20 {
            assert_eq!(frame(&mut labels, 1.0 + k as f64 * 0.033, rect.center(), None, false), 0, "not found yet, frame {k}");
        }
        // Found 60 pixels to the right: there from the first frame of its fading in.
        let there = rect.center() + egui::vec2(60.0, 0.0);
        for k in 0..12 {
            let t = 2.0 + k as f64 * 0.033;
            assert_eq!(frame(&mut labels, t, there, Some(t), false), u32::from(k >= 2), "frame {k}");
            assert!((middle(&labels, 21).unwrap() - there).length() < 1.5, "at its line, frame {k}");
        }
        // Not found: gone within a third of a second, and a look that only reads it again does not bring it back at the old place.
        let mut shown = 0;
        for k in 1..=30 {
            shown += frame(&mut labels, 2.363 + k as f64 * 0.033, there, Some(2.363), false);
        }
        assert!(shown <= 11, "gone once it is not found: {shown} frames");
        labels.confirm_read(&[21]);
        assert_eq!(frame(&mut labels, 3.5, there, Some(2.363), false), 0);
        assert_eq!(frame(&mut labels, 3.6, rect.center(), Some(3.6), false), 1, "found again: back");
        assert!((middle(&labels, 21).unwrap() - rect.center()).length() < 1.5);
        // Found much further off, and again and again: it is not left where it was, but there soon.
        let off = rect.center() - egui::vec2(340.0, 0.0);
        for k in 1..=12 {
            let t = 3.6 + k as f64 * 0.033;
            frame(&mut labels, t, off, Some(t), false);
        }
        assert!((middle(&labels, 21).unwrap() - off).length() < 1.5, "at {:?}, its line at {off:?}", middle(&labels, 21));
        // Partly out of the picture it cannot be looked for: shown where the view's turn has it once it is read.
        let mut labels = new();
        let shown: u32 = (0..5).map(|k| frame(&mut labels, 1.0 + k as f64 * 0.033, rect.center(), None, true)).sum();
        assert_eq!(shown, 3, "after its fading in");
        // (a turn alone carries it for as long as it lasts)
        let turned = Pose { yaw: 0.1, pitch: 0.0 };
        for k in 0..60 {
            let mut v = seen_at(size, 1.2 + k as f64 * 0.033, turned, [0.0; 2], &[(21, lens.direction(&still.rows(), [rect.center().x, rect.center().y]), None)]);
            (v.ncc_ran, v.lines[0].clipped) = (1, true);
            assert_eq!(labels.animate_fused(0.033, false, false, false, Some((turned, lens, Some(&v))), Some(&look_view), Some(Pos2::ZERO), size).shown, 1, "turned, frame {k}");
        }
        labels.confirm_read(&[21]);
        // Then whoever plays walked on, so that it is no longer there, and the looks read other words where the picture cuts its line: gone within a second and a half, not left
        // over the edge for as long as the lines of other looks are.
        let walked = Pose { yaw: 0.1, pitch: 0.0 };
        let mut last = 0;
        for k in 0..60 {
            let mut v = seen_at(size, 3.2 + k as f64 * 0.033, walked, [0.0; 2], &[(21, lens.direction(&still.rows(), [rect.center().x, rect.center().y]), None)]);
            (v.ncc_ran, v.lines[0].clipped, v.walked) = (1, true, true);
            if labels.animate_fused(0.033, false, false, false, Some((walked, lens, Some(&v))), Some(&look_view), Some(Pos2::ZERO), size).shown > 0 {
                last = k;
            }
        }
        assert!((20..46).contains(&last), "last shown at frame {last}");
    }

    /// By lines: other lines looked for and this one not (its picture cannot be cut from its look, or it is not its turn) says nothing of it: it stays where the turn has it. Two
    /// signs were without their translation for the two seconds of a turn that had slowed for a moment. Not once whoever plays walked: the turn alone is wrong then.
    #[test]
    fn by_lines_a_line_not_looked_for_is_not_lost() {
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let still = Pose::default();
        let rect = Rect::from_min_size(pos2(540.0, 340.0), egui::vec2(200.0, 40.0));
        let dir = lens.direction(&still.rows(), [rect.center().x, rect.center().y]);
        let mut labels: Labels<Canvas> = Labels { by_lines: true, ..Labels::default() };
        labels.place(&[quad_over(21, rect, size)], &lens.view(still));
        labels.confirm_read(&[21]);
        let frame = |labels: &mut Labels<Canvas>, t: f64, seen: f64, walked: bool| {
            let mut v = seen_at(size, t, still, [0.0; 2], &[(21, dir, Some(seen))]);
            (v.ncc_ran, v.lines[0].missed, v.walked) = (3, 0, walked);
            labels.animate_fused(0.033, false, false, false, Some((still, lens, Some(&v))), None, Some(Pos2::ZERO), size).shown
        };
        for k in 0..10 {
            frame(&mut labels, 1.0 + k as f64 * 0.033, 1.0 + k as f64 * 0.033, false);
        }
        for k in 0..60 {
            assert_eq!(frame(&mut labels, 1.33 + k as f64 * 0.033, 1.3, false), 1, "never looked for, frame {k}");
        }
        let shown: u32 = (0..30).map(|k| frame(&mut labels, 3.4 + k as f64 * 0.033, 1.3, true)).sum();
        assert!(shown <= 8, "walked: gone after {shown} frames");
    }

    /// By lines, a newer look read a line elsewhere than the frames have it by now (whoever plays walked on): its picture is cut from that look where that look read it, and its
    /// translation stays where the frames have it.
    #[test]
    fn by_lines_a_newer_look_tells_where_it_read_a_line_and_moves_no_translation() {
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let still = Pose::default();
        let rect = Rect::from_min_size(pos2(540.0, 340.0), egui::vec2(200.0, 40.0));
        let mut labels: Labels<Canvas> = Labels { by_lines: true, ..Labels::default() };
        labels.place(&[quad_over(21, rect, size)], &lens.view(still));
        labels.confirm_read(&[21]);
        let now = pos2(700.0, 360.0);
        let frame = |labels: &mut Labels<Canvas>, t: f64| {
            let v = seen_at(size, t, still, [0.0; 2], &[(21, lens.direction(&still.rows(), [now.x, now.y]), Some(t))]);
            labels.animate_fused(0.033, false, false, false, Some((still, lens, Some(&v))), None, Some(Pos2::ZERO), size);
            middle(labels, 21).unwrap()
        };
        for k in 0..12 {
            frame(&mut labels, 1.0 + k as f64 * 0.033);
        }
        let read = rect.translate(egui::vec2(30.0, 10.0));
        labels.place(&[quad_over(21, read, size)], &lens.view(still));
        let at = lens.project(&still.rows(), labels.targets()[0].dir).unwrap();
        assert!((pos2(at[0], at[1]) - read.center()).length() < 1.5, "looked for as read at {at:?}, not {:?}", read.center());
        assert!((frame(&mut labels, 1.4) - now).length() < 1.5);
    }

    /// By lines, whoever plays walks up to a sign: its translation grows with it, about its line, and all of the picture shows.
    #[test]
    fn by_lines_a_translation_grows_with_its_line() {
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let still = Pose::default();
        let rect = Rect::from_min_size(pos2(540.0, 340.0), egui::vec2(200.0, 40.0));
        let mut labels: Labels<Canvas> = Labels { by_lines: true, ..Labels::default() };
        labels.place(&[quad_over(21, rect, size)], &lens.view(still));
        labels.confirm_read(&[21]);
        let px = labels.shown[0].px;
        for (k, by) in [1.0f32, 1.0, 1.0, 1.25, 0.9].into_iter().enumerate() {
            let t = 1.0 + k as f64 * 0.033;
            let mut v = seen_at(size, t, still, [0.0; 2], &[(21, lens.direction(&still.rows(), [640.0, 360.0]), Some(t))]);
            v.lines[0].wide = px[0] as f32 * by;
            labels.animate_fused(0.033, false, false, false, Some((still, lens, Some(&v))), None, Some(Pos2::ZERO), size);
            let (x, y, _, _, w, h, _) = labels.shown[0].window.at.unwrap();
            assert!((w as f32 - px[0] as f32 * by).abs() < 2.0 && (h as f32 - px[1] as f32 * by).abs() < 2.0, "{by} times: {w} x {h} of {px:?}");
            assert!((x as f32 + w as f32 / 2.0 - 640.0).abs() < 1.5 && (y as f32 + h as f32 / 2.0 - 360.0).abs() < 1.5, "about its line");
        }
    }

    /// Confirmed per-line NCC shift (e.g. walking WASD parallax) blends the anchor smoothly without jumping.
    #[test]
    fn walking_parallax_blends_smoothly_without_jumping() {
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let mut labels: Labels<Canvas> = Labels::default();
        let rect = Rect::from_min_size(pos2(540.0, 340.0), egui::vec2(200.0, 40.0));
        let look_view = lens.view(Pose::default());
        labels.place(&[quad_over(17, rect, size)], &look_view);
        for _ in 0..12 {
            labels.animate_fused(0.016, false, false, false, Some((Pose::default(), lens, None)), Some(&look_view), Some(Pos2::ZERO), size);
        }
        let start = middle(&labels, 17).unwrap();
        let shifted_dir = lens.direction(&Pose::default().rows(), [start.x + 40.0, start.y]);
        let mut prev_x = start.x;
        let mut max_step = 0.0f32;
        for k in 1..=30 {
            let t = 1.0 + k as f64 * 0.016;
            let opt = seen_at(size, t, Pose::default(), [0.0; 2], &[(17, shifted_dir, Some(t))]);
            labels.animate_fused(0.016, false, false, false, Some((Pose::default(), lens, Some(&opt))), Some(&look_view), Some(Pos2::ZERO), size);
            let now_x = middle(&labels, 17).unwrap().x;
            max_step = max_step.max((now_x - prev_x).abs());
            prev_x = now_x;
        }
        assert!(max_step < 10.0, "parallax jumped {max_step:.1} px in one frame");
        assert!((prev_x - (start.x + 40.0)).abs() < 3.0, "converged to shifted parallax position: {prev_x} vs {}", start.x + 40.0);
    }

    /// Regression test: an OCR look taken while facing ~80 deg away from an existing cover (still barely
    /// in front of z = 0) must never blow its cover window up via near-plane perspective projection.
    #[test]
    fn off_axis_look_never_blows_up_cover_size() {
        let size = [1280u32, 720];
        let lens = Lens::new(size, FOV_DEFAULT_DEG);
        let rect = Rect::from_min_size(pos2(540.0, 340.0), egui::vec2(200.0, 40.0));
        let quad = quad_seen_over(21, rect, size);
        let front = lens.view(Pose::default());
        let mut labels: Labels<Canvas> = Labels::default();
        labels.place(&[quad.clone()], &front);
        let orig_px = labels.shown[0].px;
        // Turn 82 degrees right: quad is still slightly in front of z = 0 (cos(82 deg) ~ 0.14),
        // where raw perspective projection explodes to thousands of pixels wide.
        let grazing = lens.view(Pose { yaw: -82.0_f32.to_radians(), pitch: 0.0 });
        let on_grazing = quad_on_screen(&quad, &grazing).expect("fallback size");
        assert!(on_grazing.px[0] <= 260 && on_grazing.px[1] <= 80, "quad_on_screen blew up: {:?}", on_grazing.px);
        labels.place(&[quad], &grazing);
        assert_eq!(labels.shown[0].px, orig_px, "existing cover size must stay unchanged on grazing off-axis look");
    }

    /// The patches of a frame's RGBA, as the reading thread samples them from VRChat's window ([`Grab::signature`]).
    fn signature_of(rgba: &[u8], client: [u32; 2]) -> Signature {
        let parts: Vec<Vec<u8>> = patch_rects(client)
            .iter()
            .map(|r| {
                let mut v = Vec::with_capacity((r[2] * r[3] * 4) as usize);
                for y in r[1]..r[1] + r[3] {
                    for x in r[0]..r[0] + r[2] {
                        let i = ((y * client[0] + x) * 4) as usize;
                        v.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], 255]);
                    }
                }
                v
            })
            .collect();
        Signature::of(&parts.iter().map(|p| (p.as_slice(), PATCH * 4)).collect::<Vec<_>>())
    }

    /// Batch 1130 M round 12, batch 1206: a recording of VRChat's window replayed through the desktop's translation, frame by frame on a clock of its own: the
    /// follower ([`DeskFollower`]: the view's turn and each line, every frame), the reading thread's pace ([`run`]: reading while the view turns once the
    /// follower follows it, at once when a turn slows down), the text reader, the tracker (lines in the world, kept a minute out of view), and the translations'
    /// places and fades ([`Labels`]), each drawn over its frame where its window would be. Not a test of the suite: run by hand on frames (JPEG or PNG, in name
    /// order): `ORBITERS_REPLAY_FRAMES=<folder> ORBITERS_REPLAY_OUT=<folder> [ORBITERS_REPLAY_FPS=30] [ORBITERS_REPLAY_COVERED=0-54,456-499]
    /// [ORBITERS_REPLAY_LATE_MS=20] [ORBITERS_REPLAY_PREDICT=0] cargo test -p orbiters-desktop --bin orbiters-desktop replay_a_recording -- --ignored --nocapture`.
    /// The covered frames are those a menu is up in (the desktop's watcher assumed right). The translator marks each line ("FR text") instead of translating
    /// it: what is followed is what shows.
    ///
    /// A translation over frame i is put as the screen would show it while frame i is on it: the follower's latest frame is `LATE_MS` older than that (VRChat's
    /// frame reaching the capture, the follower's work, the wait for the screen's refresh), so the view it is seen through is the follower's at that time, moved
    /// on at its speed to frame i's (`PREDICT=0`: not moved on, to measure what the prediction gains). The lines' directions are the follower's at frame i: lines
    /// lie still in the world as the view turns, so the few milliseconds change nothing. Writes each frame (`fNNNN.jpg`), `replay.tsv` (each frame: the view, the
    /// follower, each translation's middle and size) and `core.log`.
    /// Parses a b1206 ground-truth TSV (`synth-gt.tsv` or `his-gt.tsv`) into per-frame ground-truth
    /// camera poses `(yaw, pitch)` in `view_track::Pose` convention (+left, +up) so the replay harness
    /// can synthesize a synchronized raw mouse-delta track.
    ///
    /// Note: any mouse track built from `gt.tsv` is SYNTHETIC (derived from recorded camera motion,
    /// not captured from live hardware during that recording).
    fn load_gt_poses(path: &str, client: [u32; 2], gt_fov_deg: f32) -> Vec<(usize, f64, [f32; 2])> {
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("reading ORBITERS_REPLAY_GT={path}: {e}"));
        let mut raw: Vec<(usize, f64, f32, f32, [f64; 9])> = Vec::new();
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 13 {
                continue;
            }
            let Ok(idx) = cols[0].parse::<usize>() else { continue };
            let Ok(t) = cols[1].parse::<f64>() else { continue };
            let Ok(yaw) = cols[2].parse::<f32>() else { continue };
            let Ok(pitch) = cols[3].parse::<f32>() else { continue };
            let mut m = [0.0f64; 9];
            let mut ok = true;
            for k in 0..9 {
                if let Ok(v) = cols[4 + k].parse::<f64>() {
                    m[k] = v;
                } else {
                    ok = false;
                }
            }
            if ok {
                raw.push((idx, t, yaw, pitch, m));
            }
        }
        let has_explicit_angles = raw.iter().any(|r| r.2.abs() > 1e-6 || r.3.abs() > 1e-6);
        if has_explicit_angles {
            // In synth.py, +yaw is +left (matches Pose::yaw) and +pitch tilts the camera down (-Pose::pitch).
            return raw.into_iter().map(|(i, t, y, p, _)| (i, t, [y, -p])).collect();
        }
        // Homography-only GT (e.g. his-gt.tsv from homog.py): decompose consecutive homographies M[i] * inv(M[i-1])
        // at the image centre into angular steps [dyaw, dpitch] using focal length f(gt_fov_deg).
        let inv3 = |m: [f64; 9]| -> Option<[f64; 9]> {
            let [a, b, c, d, e, f, g, h, k] = m;
            let det = a * (e * k - f * h) - b * (d * k - f * g) + c * (d * h - e * g);
            if det.abs() < 1e-12 {
                return None;
            }
            let s = 1.0 / det;
            Some([
                (e * k - f * h) * s,
                (c * h - b * k) * s,
                (b * f - c * e) * s,
                (f * g - d * k) * s,
                (a * k - c * g) * s,
                (c * d - a * f) * s,
                (d * h - e * g) * s,
                (b * g - a * h) * s,
                (a * e - b * d) * s,
            ])
        };
        let apply = |m: [f64; 9], p: [f64; 2]| -> [f64; 2] {
            let x = m[0] * p[0] + m[1] * p[1] + m[2];
            let y = m[3] * p[0] + m[4] * p[1] + m[5];
            let w = m[6] * p[0] + m[7] * p[1] + m[8];
            [x / w, y / w]
        };
        let f = Lens::new(client, gt_fov_deg).f() as f64;
        let centre = [client[0] as f64 * 0.5, client[1] as f64 * 0.5];
        let mut out = Vec::with_capacity(raw.len());
        let (mut yaw, mut pitch) = (0.0f32, 0.0f32);
        let mut prev_m: Option<[f64; 9]> = None;
        for (i, t, _, _, m) in raw {
            if let Some(pm) = prev_m {
                if let Some(inv_pm) = inv3(pm) {
                    let ref_pt = apply(inv_pm, centre);
                    let cur_pt = apply(m, ref_pt);
                    let dx = cur_pt[0] - centre[0];
                    let dy = cur_pt[1] - centre[1];
                    // Positive dx (world shifted right) = camera turned left (+yaw); positive dy (world shifted down) = camera pitched up (+pitch).
                    let dyaw = (dx / f).atan() as f32;
                    let dpitch = (dy / f).atan() as f32;
                    if dyaw.abs() < 0.8 && dpitch.abs() < 0.8 {
                        yaw += dyaw;
                        pitch += dpitch;
                    }
                }
            }
            prev_m = Some(m);
            out.push((i, t, [yaw, pitch]));
        }
        out
    }

    /// The desktop's translations over a real VRChat window (batch 1211, live): the host as the desktop's loop turns it, at its pace, with the real raw
    /// mouse listener, gate, fusion, follower, reader, built-in translator and cover windows. The person's folders are never reached: run it with
    /// `ORBITERS_SETUP_SANDBOX=<folder>` (every folder of the account stands in there; VRChat's own settings are only read) and
    /// `ORBITERS_TRANSLATE_MODELS=<the models' folder>` (only read). `ORBITERS_LIVE_PID` is VRChat's process, `ORBITERS_LIVE_SECONDS` how long,
    /// `ORBITERS_LIVE_TARGET` the language translated into (`fr`). What the desktop's loop has and this has not: VRChat's menus seen in its frames
    /// (the watcher) and ours. Covers are therefore never hidden here for a menu: one sliding while a menu owns the cursor is seen, not hidden. The
    /// watcher is stood in for as the desktop's loop starts it: Esc and R read as its `Keys` reads them, a menu counted open from its key until 0.8 s
    /// after the key that closed it, and the gate told a menu is up meanwhile (`ORBITERS_LIVE_NO_WATCHER=1`: never told, the listener alone guards).
    #[cfg(windows)]
    #[test]
    #[ignore = "drives the real VRChat window: see its comment"]
    fn live_host_over_vrchat() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, IsWindowVisible};
        assert!(orbiters_home::sandbox().is_some(), "ORBITERS_SETUP_SANDBOX must be set: nothing of the person's is touched");
        let pid: u32 = std::env::var("ORBITERS_LIVE_PID").expect("ORBITERS_LIVE_PID").parse().unwrap();
        let seconds: u64 = std::env::var("ORBITERS_LIVE_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
        let target = std::env::var("ORBITERS_LIVE_TARGET").unwrap_or_else(|_| "fr".into());
        unsafe extern "system" fn each(hwnd: HWND, found: windows::Win32::Foundation::LPARAM) -> windows::core::BOOL {
            // SAFETY: `found` is the `(pid, window)` below, for the duration of `EnumWindows`.
            let found = unsafe { &mut *(found.0 as *mut (u32, HWND)) };
            // SAFETY: a plain query.
            if unsafe { IsWindowVisible(hwnd) }.as_bool() && super::super::desktop::is_vrchat_window(hwnd, found.0) {
                found.1 = hwnd;
                return false.into();
            }
            true.into()
        }
        let mut found = (pid, HWND::default());
        // SAFETY: the callback reads `found` only during the call.
        let _ = unsafe { EnumWindows(Some(each), windows::Win32::Foundation::LPARAM(&mut found as *mut _ as isize)) };
        let window = found.1;
        assert!(!window.is_invalid(), "no window of VRChat's process {pid}");
        let logs = orbiters_core::paths::logs_dir();
        std::fs::create_dir_all(&logs).unwrap();
        // The flight recorder for the whole run (numbers only), in the sandbox's logs.
        std::fs::write(logs.join(crate::translate_words::RECORD_FLAG), b"").unwrap();
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        snap.vrchat.running = true;
        snap.vrchat.pid = Some(pid);
        snap.settings.translate.enabled = true;
        snap.settings.translate.window_on = true;
        snap.settings.translate.provider = TranslateProvider::ThisComputer;
        snap.settings.translate.target = Some(target);
        snap.settings.translate.keep_english = false;
        // Follow mouse turns off: the frames alone.
        snap.settings.translate.follow_mouse = std::env::var_os("ORBITERS_LIVE_NO_MOUSE").is_none();
        let backend: Ctl = Arc::new(LiveStub(Mutex::new(Arc::new(snap.clone()))));
        let mut host = Host::default();
        let began = Instant::now();
        let (mut wheel_open, mut qm_open, mut settle_at): (bool, bool, Option<Instant>) = (false, false, None);
        let mut last_said = Instant::now();
        let watcher = std::env::var_os("ORBITERS_LIVE_NO_WATCHER").is_none();
        let mut keys_down = [false; 2];
        while began.elapsed() < Duration::from_secs(seconds) {
            let mut client = windows::Win32::Foundation::RECT::default();
            let mut corner = POINT::default();
            // SAFETY: plain queries into locals.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(window, &mut client);
                let _ = windows::Win32::Graphics::Gdi::ClientToScreen(window, &mut corner);
            }
            // Esc and R as the desktop loop's `Keys::pressed` reads them; the watcher's settle after the key that closed the menu.
            for (i, vk) in [0x1b_i32, 0x52].into_iter().enumerate() {
                // SAFETY: a plain query.
                let state = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk) } as u16;
                let down = state & 0x8000 != 0;
                let pressed = (down && !keys_down[i]) || state & 1 != 0 || super::super::desk_mouse::take_menu_edge(i);
                keys_down[i] = down;
                if pressed {
                    if i == 0 {
                        qm_open = !qm_open;
                    } else {
                        wheel_open = !wheel_open;
                    }
                    settle_at = (!qm_open && !wheel_open).then(|| Instant::now() + Duration::from_millis(800));
                }
            }
            let watching = watcher && (qm_open || wheel_open || settle_at.is_some());
            let settled = settle_at.is_some_and(|at| Instant::now() >= at);
            if settled {
                settle_at = None;
            }
            let on = OnScreen {
                window,
                origin: pos2(corner.x as f32, corner.y as f32),
                client: egui::vec2((client.right - client.left) as f32, (client.bottom - client.top) as f32),
                pid,
            };
            let gate = MenuGate { vrchat_menu_open: watching, n4n0_menu_open: false, menu_settled: settled, walking: false };
            host.update(&snap, &backend, Some(on), false, None, gate);
            if last_said.elapsed() >= Duration::from_secs(5) {
                last_said = Instant::now();
                let s = host.shared.locked().status.clone();
                eprintln!("live {:.0} s: {:?}, {} lines, {} shown, a look {:?} ms", began.elapsed().as_secs_f32(), s.state, s.lines, s.shown, s.look_ms); // i18n: not shown (a developer's harness)
            }
            // The desktop loop's pacing (desktop.rs, no panels open).
            if host.needs_display_rate() {
                super::super::desk_mouse::wait_display_refresh();
            } else {
                host.wait_idle(Duration::from_millis(33));
            }
        }
        snap.settings.translate.enabled = false;
        host.update(&snap, &backend, None, false, None, MenuGate::default());
        std::thread::sleep(Duration::from_secs(2));
    }

    /// The service, as far as the desktop's translations ask: one state; nothing is sent anywhere.
    struct LiveStub(Mutex<Arc<Snapshot>>);

    impl crate::backend::Backend for LiveStub {
        fn view(&self) -> Arc<Snapshot> {
            self.0.locked().clone()
        }
        fn take_notices(&self) -> Vec<crate::controller::Notice> {
            Vec::new()
        }
        fn library_version(&self) -> u64 {
            0
        }
        fn attach(&self, _ctx: &egui::Context) {}
        fn start_capture(&self) {}
        fn stop_capture(&self) {}
        fn pause_capture(&self, _paused: bool) {}
        fn start_test_capture(&self) {}
        fn import_raw_capture(&self, _dir: std::path::PathBuf) {}
        fn patch_settings(&self, _patch: serde_json::Value) {}
        fn trash_session(&self, _dir: std::path::PathBuf) {}
        fn clean_up(&self, _trim: Vec<std::path::PathBuf>, _delete: Vec<std::path::PathBuf>) {}
        fn reconstruct(&self, _dir: std::path::PathBuf) {}
        fn stop_reconstruction(&self) {}
        fn unqueue_reconstruction(&self, _dir: std::path::PathBuf) {}
        fn send_to_mixer(&self, _dir: std::path::PathBuf, _title: String) {}
        fn sign_in(&self) {}
        fn reopen_sign_in(&self) {}
        fn cancel_sign_in(&self) {}
        fn sign_out(&self) {}
        fn request_worker_log(&self) {}
        fn worker_log(&self) -> Option<Vec<String>> {
            None
        }
        fn upload_pictures(&self, _world_id: String, _world_name: String, _paths: Vec<std::path::PathBuf>) {}
        fn upload_preview(&self, _world_id: String, _world_name: String, _session: std::path::PathBuf) {}
        fn request_maps(&self) {}
        fn maps(&self) -> Option<crate::state::MapsMine> {
            None
        }
        fn n4n0(&self, _command: crate::ipc::N4n0Command) {}
        fn frames(&self, _chunk: crate::state::FrameChunk) {}
        fn headset(&self, _in_use: bool) {}
        fn walk_boost(&self, _strength: f32) {}
        fn osc_reconnect(&self) {}
        fn updates(&self, _action: crate::ipc::UpdateAction) {}
        fn quit(&self) {}
    }

    #[test]
    #[ignore]
    fn replay_a_recording() {
        use orbiters_translate::mouse_view::{CalibrationState, GateState, VrchatInputConfig};
        struct Mark;
        impl Translator for Mark {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
                Ok(batch.lines.iter().map(|l| format!("FR {}", l.text)).collect())
            }
        }
        let (Ok(frames), Ok(out)) = (std::env::var("ORBITERS_REPLAY_FRAMES"), std::env::var("ORBITERS_REPLAY_OUT")) else {
            eprintln!("ORBITERS_REPLAY_FRAMES and ORBITERS_REPLAY_OUT not set: nothing replayed");
            return;
        };
        let number = |name: &str, or: f64| std::env::var(name).ok().and_then(|f| f.parse().ok()).unwrap_or(or);
        let fps = number("ORBITERS_REPLAY_FPS", 30.0);
        let late = number("ORBITERS_REPLAY_LATE_MS", 20.0) / 1000.0;
        let predict = number("ORBITERS_REPLAY_PREDICT", 1.0) != 0.0;
        let mode = std::env::var("ORBITERS_REPLAY_MODE").unwrap_or_else(|_| {
            if std::env::var("ORBITERS_REPLAY_GT").is_ok() { "mouse".into() } else { "optical".into() }
        });
        let mouse_mode = mode == "mouse";
        let conflict_input = std::env::var_os("ORBITERS_REPLAY_CONFLICT_INPUT").is_some();
        let true_dpc = number("ORBITERS_REPLAY_DPC", 0.18) as f32;
        let init_dpc = number("ORBITERS_REPLAY_INIT_DPC", true_dpc as f64) as f32;
        let game_lag_s = number("ORBITERS_REPLAY_GAME_LAG_MS", 16.0) / 1000.0;
        let init_lag_s = number("ORBITERS_REPLAY_INIT_LAG_MS", game_lag_s * 1000.0) / 1000.0;
        let vrc_fov_override = std::env::var("ORBITERS_REPLAY_FOV").ok().and_then(|v| v.parse::<f32>().ok());
        let gt_fov_deg = number("ORBITERS_REPLAY_GT_FOV", FOV_DEFAULT_DEG as f64) as f32;
        let save_frames = number("ORBITERS_REPLAY_SAVE_FRAMES", 1.0) != 0.0;
        let covered: Vec<(usize, usize)> = std::env::var("ORBITERS_REPLAY_COVERED")
            .unwrap_or_default()
            .split(',')
            .filter_map(|r| r.split_once('-').and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?))))
            .collect();
        let out = std::path::PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        let mut paths: Vec<_> = std::fs::read_dir(&frames).unwrap().filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "jpg" || e == "png")).collect();
        paths.sort();
        assert!(!paths.is_empty(), "no frames in {frames}");
        assert!(orbiters_translate::models::missing().is_empty(), "the text reader's models are not on this computer");

        // Pre-synthesize high-rate mouse packets from GT camera motion (if ORBITERS_REPLAY_GT is provided).
        // Each packet at timestamp `t_pkt = t_frame - game_lag_s` represents the raw mouse input that
        // produced the VRChat frame displayed at `t_frame`.
        let first_img = image::open(&paths[0]).unwrap().to_rgba8();
        let first_client = [first_img.width(), first_img.height()];
        let synth_packets: Vec<(f64, i32, i32, bool)> = if mouse_mode {
            if let Ok(gt_path) = std::env::var("ORBITERS_REPLAY_GT") {
                let gt_poses = load_gt_poses(&gt_path, first_client, gt_fov_deg);
                let mut map: std::collections::HashMap<usize, [f32; 2]> = gt_poses.into_iter().map(|(i, _, p)| (i, p)).collect();
                let mut pkts = Vec::new();
                let (mut rx, mut ry) = (0.0f64, 0.0f64);
                let mut prev_pose = [0.0f32; 2];
                let sub_steps = 4usize;
                for i in 0..paths.len() {
                    let up = covered.iter().any(|(a, b)| (*a..=*b).contains(&i));
                    let t_curr = i as f64 / fps;
                    let t_prev = if i == 0 { -1.0 / fps } else { (i - 1) as f64 / fps };
                    let curr_pose = map.remove(&i).unwrap_or(prev_pose);
                    if i == 0 {
                        pkts.push((t_curr - game_lag_s, 0, 0, !up));
                    } else if up {
                        pkts.push((t_curr - game_lag_s, 0, 0, false));
                    } else {
                        let dyaw_deg = (curr_pose[0] - prev_pose[0]).to_degrees() as f64;
                        let dpitch_deg = (curr_pose[1] - prev_pose[1]).to_degrees() as f64;
                        // counts_to_radians: dyaw = -dx * dpc, dpitch = -dy * dpc (non-inverted).
                        let (total_dx, total_dy) = if conflict_input && (5.20..5.40).contains(&t_curr) {
                            // The board stands still; move the mouse anyway (unobserved free cursor).
                            (12.0, 0.0)
                        } else if conflict_input && (6.0..7.5).contains(&t_curr) {
                            // An entire camera turn with no mouse, as on a controller or moving platform.
                            (0.0, 0.0)
                        } else {
                            (-dyaw_deg / true_dpc as f64, -dpitch_deg / true_dpc as f64)
                        };
                        for s in 1..=sub_steps {
                            let frac = s as f64 / sub_steps as f64;
                            let t_pkt = (t_prev + (t_curr - t_prev) * frac) - game_lag_s;
                            rx += total_dx / sub_steps as f64;
                            ry += total_dy / sub_steps as f64;
                            let dx = rx.round() as i32;
                            let dy = ry.round() as i32;
                            rx -= dx as f64;
                            ry -= dy as f64;
                            pkts.push((t_pkt, dx, dy, true));
                        }
                    }
                    prev_pose = curr_pose;
                }
                pkts
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let mut pkt_cursor = 0usize;

        let engine = orbiters_translate::pipeline::Engine::load(2).unwrap();
        let mut core = Core::new(Some(engine), Box::new(Mark), Reader { target: "fr".into(), reads: vec![] });
        core.log_text = true;
        core.tracker.snap = true;
        core.tracker.away_s = Some(AWAY_S);
        let mut told = String::new();
        let mut motion = Motion::default();
        let mut labels: Labels<Canvas> = Labels::default();
        let mut follower: Option<DeskFollower> = None;
        let mut fusion = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: vrc_fov_override },
            Some(CalibrationState { base_deg_per_count: init_dpc, game_latency_s: init_lag_s, ..Default::default() }),
        );
        let mut poses: VecDeque<(f64, Pose)> = VecDeque::new();
        // Queue of delayed optical frames so the mouse mode experiences the EXACT same `late` optical capture/tracking delay.
        let mut optical_queue: VecDeque<(f64, Gray, [u32; 2], bool)> = VecDeque::new();
        let mut prev_opt_t: Option<f64> = None;
        let mut last_seen: Option<ViewNow> = None;
        // The reading thread's: the look published, one being read (ready at, its scene, its view, its look), its scene waiting, the last look's view.
        let mut look: Option<Arc<LookRef>> = None;
        let mut reading: Option<(f64, orbiters_translate::core::Scene, EyeView, Arc<LookRef>)> = None;
        let mut scene: Option<(orbiters_translate::core::Scene, EyeView, u64)> = None;
        let mut last_view: Option<EyeView> = None;
        let (mut looked, mut looks, mut cost, mut quiet, mut turned) = (0u64, 0u32, Duration::from_millis(300), false, false);
        let (mut last_look, mut last_signature): (Option<f64>, Option<f64>) = (None, None);
        // The host's.
        let mut placed_look = 0u64;
        let mut placed_view: Option<EyeView> = None;
        let mut targets: (u64, Vec<Target>) = (0, Vec::new());
        let mut log = String::from("frame\tcovered\tmoving\tlooks\tyaw\tpitch\tfov\tsure\tmoved_px\tlabels (track cx cy w h alpha text)\n");
        let mut follower_steps = Vec::new();
        let (mut total_clipped, mut total_away, mut skipped_blur_looks) = (0u64, 0u64, 0u64);
        let no_hold = std::env::var_os("ORBITERS_REPLAY_NO_HOLD").is_some();
        let mut doubt = DoubtHold::default();
        let mut held_frames = 0u64;

        for (i, path) in paths.iter().enumerate() {
            let t = i as f64 / fps;
            let dt = (1.0 / fps) as f32;
            let picture = image::open(path).unwrap().to_rgba8();
            let client = [picture.width(), picture.height()];
            let mut rgba = picture.into_raw();
            let gray = Gray::from_rgba(&rgba, client[0] * 4, client[0], client[1]);
            let up = covered.iter().any(|(a, b)| (*a..=*b).contains(&i));

            // Feed all synthetic mouse packets whose timestamp <= t (so packets that will render at t + game_lag_s
            // are already in MouseViewFusion, testing latency-matching delay!).
            if mouse_mode {
                while pkt_cursor < synth_packets.len() && synth_packets[pkt_cursor].0 <= t + 1e-9 {
                    let (pt, dx, dy, open) = synth_packets[pkt_cursor];
                    let gate = if open && !up { GateState::OPEN } else { GateState { vrchat_menu_open: true, ..GateState::OPEN } };
                    fusion.push_mouse(pt, dx, dy, gate);
                    pkt_cursor += 1;
                }
                if up {
                    fusion.pause();
                }
            }

            // The follower, on this frame (optical mode runs immediately and queries t - late below; mouse mode
            // delays optical frames by `late` seconds before feeding `on_optical` so optical lag is realistic).
            let f = follower.get_or_insert_with(|| {
                let mut df = DeskFollower::new(client, SMALL as f32);
                if mouse_mode {
                    if let Some(fov) = fusion.authoritative_fov_deg() {
                        df.view.set_fov_deg(fov);
                    }
                }
                df
            });
            let seen: Option<ViewNow> = if mouse_mode {
                optical_queue.push_back((t, gray.clone(), client, up));
                while optical_queue.front().is_some_and(|(ft, _, _, _)| t - ft >= late - 1e-6) {
                    let (ft, fgray, fclient, fup) = optical_queue.pop_front().unwrap();
                    if fup {
                        f.view.pause();
                        f.forget_lines();
                        prev_opt_t = None;
                        last_seen = None;
                    } else {
                        let began = Instant::now();
                        let mut small = fgray.clone();
                        for _ in 0..SMALL.trailing_zeros() {
                            small = small.half();
                        }
                        if let Some(fov) = fusion.authoritative_fov_deg() {
                            f.view.set_fov_deg(fov);
                        }
                        let prior = prev_opt_t.and_then(|pt| fusion.prior_delta_for_optical(pt, ft));
                        let (step, opt_delta, opt_lens) = f.step_view(&small, ft, prior);
                        if let Some(pt) = prev_opt_t.filter(|pt| ft > *pt) {
                            fusion.on_optical(pt, ft, opt_delta, step.sure, Some(opt_lens.fov_v.to_degrees()));
                        }
                        let auth_pose = fusion.pose_at_frame(ft, t);
                        let auth_lens = Lens::new(fclient, fusion.fov_v_deg());
                        let fast = fusion.angular_speed(t) > 0.45 || step.moved_px > 36.0;
                        let for_targets = look.clone().filter(|l| l.no == targets.0);
                        let now = f.track_lines(
                            step,
                            opt_delta,
                            auth_pose,
                            auth_lens,
                            ft,
                            fast,
                            Some(NCC_BUDGET_PER_FRAME),
                            prior.is_some(),
                            for_targets.as_ref(),
                            &targets.1,
                            &mut |parts| parts.iter().map(|p| Some(fgray.cut(*p))).collect(),
                        );
                        follower_steps.push(began.elapsed());
                        prev_opt_t = Some(ft);
                        poses.push_back((now.t, now.pose));
                        while poses.front().is_some_and(|(at, _)| now.t - at > 4.0) {
                            poses.pop_front();
                        }
                        last_seen = Some(now);
                    }
                }
                if up { None } else { last_seen.clone() }
            } else if up {
                f.view.pause();
                f.forget_lines();
                None
            } else {
                let began = Instant::now();
                let mut small = gray.clone();
                for _ in 0..SMALL.trailing_zeros() {
                    small = small.half();
                }
                let for_targets = look.clone().filter(|l| l.no == targets.0);
                let now = f.frame(&small, t, for_targets.as_ref(), &targets.1, &mut |parts| parts.iter().map(|p| Some(gray.cut(*p))).collect());
                follower_steps.push(began.elapsed());
                poses.push_back((now.t, now.pose));
                while poses.front().is_some_and(|(at, _)| now.t - at > 4.0) {
                    poses.pop_front();
                }
                Some(now)
            };

            // As the host does: covers held back while the mouse and the frames disagree (`ORBITERS_REPLAY_NO_HOLD` for the old behaviour).
            let mut held = false;
            if mouse_mode && !up {
                let px_per_rad = Lens::new(client, fusion.fov_v_deg()).f();
                held = !no_hold && doubt.step(fusion.doubt_rad() * px_per_rad, t);
                if held {
                    fusion.absorb_pending();
                    held_frames += 1;
                }
                fusion.tick_blend(t, dt);
            }

            // The reading thread.
            if up {
                motion.reset();
                reading = None;
                scene = None;
            } else {
                let follows = mouse_mode || seen.as_ref().is_some_and(|v| v.step.sure);
                if let Some(s) = core.poll(t, ([0.0; 3], [0.0, 0.0, -1.0])).filter(|_| follows || !motion.needs_look()) {
                    if let Some(v) = last_view {
                        scene = Some((s, v, look.as_ref().map_or(0, |l| l.no)));
                    }
                }
                match reading.take() {
                    Some(r) if t < r.0 => reading = Some(r),
                    Some((_, s, v, l)) => {
                        scene = Some((s, v, l.no));
                        last_view = Some(v);
                        look = Some(l);
                    }
                    None => {
                        if last_signature.is_none_or(|at| t - at >= SIGNATURE_EVERY.as_secs_f64() - 1e-6) {
                            last_signature = Some(t);
                            motion.sample(Some(signature_of(&rgba, client)));
                        }
                        let (pose, speed, fov) = if mouse_mode {
                            (Some(fusion.pose_at_frame(t, t)), Some(fusion.angular_speed(t)), fusion.fov_v_deg())
                        } else {
                            let fresh = seen.as_ref().filter(|v| v.step.sure);
                            (
                                fresh.and_then(|v| view_track::pose_in(&poses, v.rate, t)),
                                fresh.map(|v| v.rate[0].hypot(v.rate[1])),
                                fresh.and_then(|v| v.lens).map_or(FOV_DEFAULT_DEG, |l| l.fov_v.to_degrees()),
                            )
                        };
                        let speed_val = speed.unwrap_or(0.0);
                        if speed_val > TURNING || (mouse_mode && speed_val > BLUR_TURN_RAD_S) {
                            turned = true;
                        }
                        let blurred = mouse_mode && speed_val > BLUR_TURN_RAD_S;
                        let settled = turned && speed.is_some_and(|v| v < STILL);
                        let pace = vr_translate::pace_for(cost, false, quiet).as_secs_f64();
                        let due = settled || motion.needs_look() || last_look.is_none_or(|at| t - at >= pace);
                        let blocked = blurred || (pose.is_none() && motion.moving());
                        if blurred && due {
                            skipped_blur_looks += 1;
                        }
                        if !blocked && due {
                            if settled {
                                turned = false;
                            }
                            let began = Instant::now();
                            motion.looked(motion.last_sample().or_else(|| Some(signature_of(&rgba, client))));
                            last_look = Some(t);
                            looks += 1;
                            let pose = pose.unwrap_or_else(|| poses.back().map_or(Pose::default(), |p| p.1));
                            let lens = Lens::new(client, fov);
                            let v = lens.view(pose);
                            let p = orbiters_translate::ocr::Rgba { width: client[0], height: client[1], pixels: &rgba };
                            let area = pct(client, AREA_PCT);
                            let zoom = (area[2] > ZOOM_FROM && looks % 2 == 0).then(|| {
                                let side = ZOOM_SIDE.min(area[2]).min(area[3]);
                                [client[0] / 2 - side / 2, client[1] / 2 - side / 2, side, side]
                            });
                            let l = Look { pair: orbiters_translate::place::Pair { pictures: [p, p], from: [[0, 0]; 2], views: [v, v] }, area, shown: &[], zoom };
                            let moving_look = mouse_mode && speed_val > STILL;
                            let mut held: Vec<(u64, V3)> = seen
                                .as_ref()
                                .map(|s| s.lines.iter().filter(|l| moving_look || l.shows(s.t)).map(|l| (l.track, l.dir)).collect())
                                .unwrap_or_default();
                            if moving_look {
                                for tg in &targets.1 {
                                    if !held.iter().any(|(id, _)| *id == tg.track) {
                                        held.push((tg.track, tg.dir));
                                    }
                                }
                            }
                            let read = core.engine.as_mut().unwrap().read(&l);
                            cost = began.elapsed();
                            if let Err(e) = &read {
                                told.push_str(&format!("{i}: read failed: {e}\n"));
                            }
                            if let Ok((lines, timings)) = read {
                                held_where_followed(&mut core, &held, t);
                                let before = core.tracker.tracks.iter().map(|t| t.id).max().unwrap_or(0);
                                let s = core.follow(t, &l, lines, timings, ([0.0; 3], pose.forward()));
                                quiet = !core.tracker.tracks.iter().any(|t| t.id > before);
                                looked += 1;
                                let read = core.tracker.tracks.iter().filter(|tr| tr.last_seen == t).map(|tr| tr.id).collect();
                                reading = Some((t + cost.as_secs_f64(), s, v, Arc::new(LookRef { no: looked, gray: gray.clone(), read, pose, lens })));
                            }
                        }
                    }
                }
            }
            for line in core.log.drain(..) {
                told.push_str(&format!("{i}: {line}\n"));
            }
            if let Some((s, _, _)) = &scene {
                told.push_str(&format!("{i}: scene of {} quads, {} lines followed\n", s.quads.len(), core.tracker.tracks.len()));
            }
            // The host.
            if up {
                labels.clear();
            }
            if let Some((s, v, no)) = scene.take().filter(|_| !up) {
                labels.place(&s.quads, &v);
                if let Some(l) = look.as_ref().filter(|l| l.no == no && no != placed_look) {
                    labels.confirm_read(&l.read);
                }
                placed_look = no;
                placed_view = Some(v);
            }
            let now_targets = labels.targets();
            if targets.0 != placed_look || targets.1 != now_targets {
                targets = (placed_look, now_targets);
            }
            let (pose, step, fov) = if mouse_mode {
                let pred = fusion.pose_for_present(t, t);
                let lens = Lens::new(client, fusion.fov_v_deg());
                let c = labels.animate_fused(dt, up, held, motion.moving(), Some((pred, lens, seen.as_ref())), placed_view.as_ref(), Some(pos2(0.0, 0.0)), client);
                total_clipped += c.clipped as u64;
                total_away += c.away as u64;
                (pred, seen.as_ref().map_or(Default::default(), |v| v.step), fusion.fov_v_deg())
            } else {
                // As the screen shows it while frame i is on it: the follower's view `late` before, moved on to now (or not).
                let shown = seen.as_ref().map(|v| {
                    let then = view_track::pose_in(&poses, v.rate, t - late).unwrap_or(v.pose);
                    (ViewNow { t: t - late, pose: then, ..v.clone() }, if predict { t } else { t - late })
                });
                labels.animate(dt, up, motion.moving(), shown.as_ref().map(|(v, at)| (v, *at)), placed_view.as_ref(), Some(pos2(0.0, 0.0)));
                seen.as_ref().map_or((Pose::default(), Default::default(), 0.0), |v| (v.pose, v.step, v.lens.map_or(0.0, |l| l.fov_v.to_degrees())))
            };
            let lost = seen.as_ref().map_or(0, |v| v.lines.iter().filter(|l| l.in_view && !l.shows(v.t)).count());
            told.push_str(&format!("{i}: {} labels placed, follower {} of {} lost, sure {}\n", labels.shown.len(), lost, seen.as_ref().map_or(0, |v| v.lines.len()), step.sure));
            log.push_str(&format!("{i}\t{up}\t{}\t{looks}\t{:.5}\t{:.5}\t{fov:.1}\t{}\t{:.1}\t", motion.moving(), pose.yaw, pose.pitch, step.sure, step.moved_px));
            for s in &labels.shown {
                let Some((x, y, sx, sy, vw, vh, a)) = s.window.at else { continue };
                let text = core.tracker.tracks.iter().find(|t| t.id == s.track).map_or(String::new(), |t| t.text.replace(['\t', '\n'], " "));
                let [w, h] = s.window.px;
                let cx = (x - sx as i32) as f32 + w as f32 / 2.0;
                let cy = (y - sy as i32) as f32 + h as f32 / 2.0;
                log.push_str(&format!("{} {:.1} {:.1} {w} {h} {a} {text}\t", s.track, cx, cy));
                if save_frames {
                    for py in 0..vh {
                        for px in 0..vw {
                            let (dx_px, dy_px) = (x + px as i32, y + py as i32);
                            if dx_px < 0 || dy_px < 0 || dx_px as u32 >= client[0] || dy_px as u32 >= client[1] {
                                continue;
                            }
                            let src_i = (((sy + py) * w + (sx + px)) * 4) as usize;
                            let Some(p) = s.window.picture.get(src_i..src_i + 4) else { continue };
                            let k = a as f32 / 255.0;
                            let cover = p[3] as f32 / 255.0 * k;
                            let dst = ((dy_px as u32 * client[0] + dx_px as u32) * 4) as usize;
                            for c in 0..3 {
                                rgba[dst + c] = (p[c] as f32 * k + rgba[dst + c] as f32 * (1.0 - cover)).round().clamp(0.0, 255.0) as u8;
                            }
                        }
                    }
                }
            }
            log.push('\n');
            if save_frames {
                let frame = image::RgbaImage::from_raw(client[0], client[1], rgba).unwrap();
                image::DynamicImage::ImageRgba8(frame).to_rgb8().save(out.join(format!("f{i:04}.jpg"))).unwrap();
            }
        }
        std::fs::write(out.join("replay.tsv"), log).unwrap();
        std::fs::write(out.join("core.log"), told).unwrap();
        follower_steps.sort();
        assert!(!follower_steps.is_empty());
        let count = follower_steps.len();
        let mean = follower_steps.iter().sum::<Duration>().as_secs_f64() * 1000.0 / count as f64;
        eprintln!("follower samples={count} mean={mean:.3} ms p95={:.3} ms max={:.3} ms debug_assertions={}", follower_steps[count * 95 / 100].as_secs_f64() * 1000.0, follower_steps[count-1].as_secs_f64() * 1000.0, cfg!(debug_assertions));
        let cal = fusion.calibration();
        eprintln!(
            "mode={mode} {} frames replayed, {looks} looks ({skipped_blur_looks} blur-skipped), follower {:.1} ms/frame, clipped={total_clipped} away={total_away} held={held_frames}, cal: dpc={:.4} (true={true_dpc:.4}) lag={:.1}ms (true={:.1}ms) fov={:.1} r2={:.2}",
            paths.len(),
            mean,
            fusion.deg_per_count_x(),
            cal.game_latency_s * 1000.0,
            game_lag_s * 1000.0,
            fusion.fov_v_deg(),
            cal.last_r2,
        );
    }

    #[test]
    fn desktop_follower_throttles_when_no_targets_and_signature_detects_static() {
        assert_eq!(follow_cadence(true, false, false), (0.25, 30), "0 targets + still: 4 Hz");
        assert_eq!(follow_cadence(false, false, false), (0.1, 15), "0 targets + moving: 10 Hz instead of 144 Hz");
        assert_eq!(follow_cadence(true, true, false), (0.125, 16), "visible targets + still: 8 Hz");
        assert_eq!(follow_cadence(false, true, false), (1.0 / MOST_FRAMES, 2), "visible targets + moving: full rate");
        assert_eq!(follow_cadence(true, false, true), (1.0 / MOST_FRAMES, 2), "camera panel stays responsive");

        let a = Signature(vec![100.0; 252]);
        let mut b = Signature(vec![100.5; 252]);
        assert!(a.still_as(&b), "tiny drift still static");
        b.0[42] = 112.0;
        assert!(!a.still_as(&b), "localized change breaks static gate");
    }
}
