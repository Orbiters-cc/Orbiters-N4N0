//! Hand/head/camera planes, panel placement, jelly springs, flights, and laser hit-testing.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::backend::Ctl;
#[allow(unused_imports)]
use crate::overlay::actions::Actions;
#[allow(unused_imports)]
use crate::overlay::floating::laser::{self, Lasers};
#[allow(unused_imports)]
use crate::overlay::floating::space::{self, Quad, V3};
#[allow(unused_imports)]
use crate::overlay::orbit::block::{Block, HandNow, Stuck};
#[allow(unused_imports)]
use crate::overlay::orbit::camera_frames::{CameraWatch, Source};
#[allow(unused_imports)]
use crate::overlay::orbit::camera_track;
#[allow(unused_imports)]
use crate::overlay::orbit::zones::{self, Around, Placed, Zone};
#[allow(unused_imports)]
use crate::overlay::orbit::Panels;
#[allow(unused_imports)]
use crate::overlay::Presenter;
#[allow(unused_imports)]
use crate::state::{OrbitStatus, Snapshot};
#[allow(unused_imports)]
use egui::Pos2;
#[allow(unused_imports)]
use orbiters_core::settings::VrMotion;
#[allow(unused_imports)]
use orbiters_i18n::mark;
#[allow(unused_imports)]
use orbiters_openvr::{self as vr, ControllerRole, Matrix34, Pose, Universe, MAX_DEVICES};
#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use std::sync::Arc;
#[allow(unused_imports)]
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Noted {
    pub(super) down: Option<[bool; 2]>,
    pub(super) triggers: Option<[bool; 2]>,
    pub(super) stick: Option<(usize, i32, bool)>,
    pub(super) menu_axes: [Option<[f32; 2]>; 2],
    pub(super) camera: Option<Option<bool>>,
    pub(super) open: Option<(Open, &'static str)>,
}

/// A pose on a hand, as saved: three rows of a matrix.
pub type Saved = [f32; 12];

/// `at` against `now` in seconds (negative: before now), as SteamVR's pose query takes them: it answers for past moments from its history.
pub(super) fn signed_s(at: Instant, now: Instant) -> f32 {
    if at >= now { at.duration_since(now).as_secs_f32() } else { -now.duration_since(at).as_secs_f32() }
}

pub(super) fn to_saved(m: &Matrix34) -> Saved {
    std::array::from_fn(|i| m.m[i / 4][i % 4])
}

pub(super) fn from_saved(saved: &Saved) -> Matrix34 {
    let mut m = Matrix34::IDENTITY;
    for (i, v) in saved.iter().enumerate() {
        m.m[i / 4][i % 4] = *v;
    }
    m
}

/// A pose on one hand as it lies on the other: the two hands mirror each other across the controller's own middle.
pub(super) fn mirrored(on_hand: &Matrix34) -> Matrix34 {
    let flip = |v: [f32; 3]| [-v[0], v[1], v[2]];
    let (y, z) = (flip(space::axis(on_hand, 1)), flip(space::axis(on_hand, 2)));
    space::from_axes(space::cross(y, z), y, z, flip(space::position(on_hand)))
}

/// The wheel on the right hand and the Quick Menu on each, as Enzo laid the parts on VRChat's own in his headset on 2026-11-07. The wheel lies flat on the controller's top, its first slice
/// toward where it points, and the left hand's is its mirror image. Measured to the plane's middle, so the right hand's Quick Menu is taken back by the 886 units (0.797 m) he had moved it so that
/// the wing lies on its left, which [`quick_menu_places`] does: it then comes within 1 cm of the left hand's mirror image.
pub(super) const WHEEL_RIGHT: Saved = [1.000_019, -0.001_379, -0.004_553, 0.000_158, 0.004_526, -0.011_102, 0.999_986, -0.017_823, -0.001_471, -0.999_988, -0.011_089, -0.062_023];
pub(super) const QM_LEFT: Saved = [0.971_491, -0.236_440, -0.017_445, 0.158_526, -0.023_072, -0.167_546, 0.985_601, -0.027_001, -0.235_958, -0.957_100, -0.168_225, -0.126_699];
pub(super) const QM_RIGHT: Saved = [0.969_537, 0.244_993, 0.003_284, -0.157_4, 0.034_260, -0.148_824, 0.988_287, -0.034_1, 0.242_606, -0.958_053, -0.152_679, -0.128_4];

/// Where VRChat's menus are on the hand, and how large: VRChat says nowhere, and only a headset can show it. `orbit-vr-tune.json` in the app's data folder can change any of it, read live. With
/// `align` on in it, the hand not holding the menu grabs the parts by its grip and lays them on VRChat's menu: letting go saves that, for that hand and, mirrored, for the other until it has its
/// own. Holding the other grip too, the distance between the hands scales them. It is how the values below were measured, and how to measure them again if VRChat moves its menus.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Tune {
    /// The parts can be grabbed and laid on VRChat's menu.
    pub align: bool,
    /// As laid there, on the left hand and on the right.
    pub wheel_on: [Option<Saved>; 2],
    pub qm_on: [Option<Saved>; 2],
    /// The estimates, until then. How far the plane leans back from the top of the controller toward the wrist, in degrees: 0 lies flat on it, 90 stands across it.
    pub wheel_tilt: f32,
    /// How far from the grip, along where the controller points and along its top, in metres.
    pub wheel_ahead: f32,
    pub wheel_up: f32,
    pub wheel_radius: f32,
    pub qm_tilt: f32,
    pub qm_ahead: f32,
    pub qm_up: f32,
    /// What one of the Quick Menu's units is, in metres (its main panel is 376 wide).
    pub qm_unit: f32,
    /// VRChat's camera panel: how wide it is in metres, which only moves how far away the tiles seem.
    pub camera_panel_m: f32,
    /// How old what is read of the eye, and of VRChat's window, is by the time it is read, in milliseconds. Tiles that swim as the head turns and settle when it stops: this is too little or too much.
    pub camera_eye_age_ms: f32,
    pub camera_window_age_ms: f32,
    /// Reads VRChat's window and not what the compositor has of the eye.
    pub camera_use_window: bool,
    /// How much of the eye's width VRChat's window shows, and how far its middle lies from the eye's, right and down, of the eye's width. Only for reading the window.
    pub camera_window_share: f32,
    pub camera_window_moved: [f32; 2],
    /// Keeps a frame a second in the logs' folder (`camera-frames`), for measuring.
    pub camera_keep_frames: bool,
}

impl Default for Tune {
    fn default() -> Self {
        Self { align: false, wheel_on: [None, Some(WHEEL_RIGHT)], qm_on: [Some(QM_LEFT), Some(QM_RIGHT)], wheel_tilt: 0.0, wheel_ahead: 0.062, wheel_up: -0.018, wheel_radius: 0.101_8, qm_tilt: 10.0, qm_ahead: 0.127, qm_up: -0.03, qm_unit: 0.0009 , camera_panel_m: camera_track::PANEL_M, camera_eye_age_ms: 15.0, camera_window_age_ms: 45.0, camera_use_window: false, camera_window_share: WINDOW_SHARE, camera_window_moved: WINDOW_MOVED, camera_keep_frames: false}
    }
}

impl Tune {
    pub(super) fn file() -> std::path::PathBuf {
        orbiters_core::paths::local_data_root().join("orbit-vr-tune.json")
    }

    pub(super) fn read() -> Option<Self> {
        match serde_json::from_str(&std::fs::read_to_string(Self::file()).ok()?) {
            Ok(tune) => Some(tune),
            Err(e) => {
                log_warn!("{}: {e}", Self::file().display(), e = e);
                None
            }
        }
    }

    pub(super) fn write(&self) {
        let written = serde_json::to_string_pretty(self).map_err(|e| e.to_string()).and_then(|text| std::fs::write(Self::file(), text).map_err(|e| e.to_string()));
        if let Err(e) = written {
            log_warn!("{}: {e}", Self::file().display(), e = e);
        }
    }

    /// The wheel's plane on this hand, from its grip.
    pub fn wheel(&self, hand: usize) -> Matrix34 {
        on_this_hand(&self.wheel_on, hand).unwrap_or_else(|| on_hand(self.wheel_tilt, self.wheel_ahead, self.wheel_up))
    }

    /// The Quick Menu's plane on this hand, from its grip.
    pub fn quick_menu(&self, hand: usize) -> Matrix34 {
        on_this_hand(&self.qm_on, hand).unwrap_or_else(|| on_hand(self.qm_tilt, self.qm_ahead, self.qm_up))
    }
}

/// What was laid on this hand, else on the other, mirrored.
pub(super) fn on_this_hand(saved: &[Option<Saved>; 2], hand: usize) -> Option<Matrix34> {
    saved[hand].as_ref().map(from_saved).or_else(|| saved[1 - hand].as_ref().map(|other| mirrored(&from_saved(other))))
}

/// A plane on a controller's own axes, leaning `tilt` degrees from its top toward its wrist, `ahead` along where it points and `up` along its top. Its +Z faces who holds it.
pub(super) fn on_hand(tilt: f32, ahead: f32, up: f32) -> Matrix34 {
    let (sin, cos) = tilt.to_radians().sin_cos();
    space::from_axes([1.0, 0.0, 0.0], [0.0, sin, -cos], [0.0, cos, sin], [0.0, up, -ahead])
}

/// How far a wing's tile stands off VRChat's panels, in menu units, at least a tile's gap; and off a sheet up beside it, which is nearer the eyes and would seem to run into it.
pub(super) const WING_OFF_ITS_PANEL: f32 = 12.0;
pub(super) const WING_OFF_A_SHEET: f32 = 22.0 + (VR_SHEET_SCALE - 1.0) * 352.0;
/// How much larger a sheet is in a headset than on a screen, about its foot's middle (its foot stays over VRChat's tab row). Enzo, 2026-11-11: at 1.25 (and 1.16 before
/// it, both from judges' renders) the pages were "in the face", larger than VRChat's own Quick Menu; they are its size again, as until Nov 10, and their words are made to
/// read at that size rather than the surfaces larger.
pub const VR_SHEET_SCALE: f32 = 1.0;
/// The wing's tiles against a screen's, about its inner edge's middle: at VRChat's own scale, a tile about 1.1 times a Launch Pad button and its name at most 1.3
/// times VRChat's labels (round 19's judges, with Fable's figures: a quarter larger, the wing read as 1.5 times VRChat's buttons and louder than the menu it stands
/// beside; round 18's had asked for readable names, not for larger tiles). Settled here: it is not to swing again.
pub const VR_WING_SCALE: f32 = 1.08;
/// How far up the wing lies in a headset against a screen, in the menu's units: turned towards the eyes it is nearer them than the menu, and its top and its foot
/// then lie on VRChat's main panel's (round 19's judges).
pub(super) const VR_WING_RAISED: f32 = 30.0;
/// What is read over the wheel's ring, its one head, against a screen's.
pub(super) const VR_WHEEL_HEAD_SCALE: f32 = 1.25;
/// Where that head's caption ends and its Hide begins, in the wheel's units.
pub(super) const WHEEL_HEAD_SPLIT: f32 = 106.0;
/// How far each side of the ring's axis that head reaches: wide enough for what a pointed cell says, whole.
pub(super) const WHEEL_HEAD_HALF: f32 = 190.0;

/// `placed` scaled about `anchor`, what is drawn on it as large with it.
pub(super) fn scaled(mut placed: Placed, anchor: egui::Pos2, by: f32) -> Placed {
    let at = |p: egui::Pos2| anchor + (p - anchor) * by;
    placed.rect = egui::Rect::from_min_max(at(placed.rect.min), at(placed.rect.max));
    placed.unit *= by;
    placed
}

/// A part of the wheel where a headset has it: what is read over the ring, its caption and Hide ring, a quarter larger than on a screen about the ring's top (their
/// words read at about 11 px in a headset's picture, the round 19 pre-check); the ring's cells as they are.
pub fn wheel_place(zone: Zone) -> Placed {
    let mut placed = zones::in_units(zone);
    // One head over the ring (round 19's judges: two stacked pills rode on the hand): the caption, and Hide at its right end, side by side with nothing between.
    let head = zones::in_units(Zone::WheelCaption).rect;
    let head = egui::Rect::from_min_max(egui::pos2(-WHEEL_HEAD_HALF, head.min.y), egui::pos2(WHEEL_HEAD_HALF, head.max.y));
    match zone {
        Zone::WheelCaption => placed.rect = egui::Rect::from_min_max(head.min, egui::pos2(WHEEL_HEAD_SPLIT, head.max.y)),
        Zone::WheelHide => placed.rect = egui::Rect::from_min_max(egui::pos2(WHEEL_HEAD_SPLIT, head.min.y), head.max),
        _ => return placed,
    }
    scaled(placed, egui::pos2(0.0, -196.0), VR_WHEEL_HEAD_SCALE)
}

/// A sheet's page or head (`Zone::Takeover`, `Zone::SheetBack`) where a headset has it.
pub fn sheet_place(zone: Zone) -> Placed {
    sheet_place_at(zone, 1.0)
}

/// The same at the page's size chosen in Settings ([`orbiters_core::settings::OrbitSettings::page_size`]): about its foot's middle, so that
/// it grows up and to the sides and never further over VRChat's tab row; its head goes with it.
pub fn sheet_place_at(zone: Zone, page: f32) -> Placed {
    scaled(zones::in_units(zone), egui::pos2(0.0, 200.0), VR_SHEET_SCALE * page)
}
/// How far a sheet lies over where it does on a screen: nearer the eyes, its foot would seem to reach VRChat's tab row.
pub(super) const SHEET_OVER_THE_TABS: f32 = 9.0;

/// Where a part lies in a headset, from where it does on a screen. OWNER DECISION, DO NOT REMOVE: with a page up the Quick Menu's side tiles stay and are moved off it
/// here, never hidden (Enzo asked repeatedly, latest 2026-11-13; AGENTS.md, "Owner decisions"; test `side_tiles_stay_beside_a_page`).
pub fn clear_of_sheet(placed: Placed, sheet_up: bool) -> Placed {
    clear_of_sheet_at(placed, sheet_up, 1.0)
}

/// `placed` at `size` times its own, about a point of its plane: what a sheet growing out of the tile pressed is on its way ([`crate::overlay::orbit::Morph`]).
pub fn grown_about(mut placed: Placed, about: egui::Pos2, size: f32) -> Placed {
    placed.rect = egui::Rect::from_min_max(about + (placed.rect.min - about) * size, about + (placed.rect.max - about) * size);
    placed
}

/// Where a part lies in its plane this turn, and how far back toward the plane's centre its spring has it (`outward`, [`crate::overlay::orbit::Panel::outward`]). A sheet a
/// press opened grows out of what was pressed instead, every part of it about that one point and none of it on the old spring. This one rectangle is what
/// is told to SteamVR and what a laser reaches, in the room and on a hand: made twice, the hand's had the sheet at its full size about its own middle
/// while its width shrank, and the page's target and the picture holding its rows scaled about different points (review of 2b8b3f69).
/// `own_plane`: the sheet lies in a plane of its own (beside the wheel, by the camera), which knows only its own middle.
pub fn lies_now(at_rest: Placed, appear: &crate::overlay::orbit::Appear, outward: f32, sheet_up: bool, page: f32, own_plane: bool) -> (Placed, f32) {
    let placed = clear_of_sheet_at(at_rest, sheet_up, page);
    let sheet = matches!(at_rest.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner);
    match appear.morph().filter(|_| sheet) {
        Some((morph, size)) => {
            let about = if own_plane { morph.to + (placed.rect.min - at_rest.rect.min) } else { morph.from };
            (grown_about(placed, about, size), 0.0)
        }
        None => (placed, -outward),
    }
}

/// [`clear_of_sheet`] with the page at its size chosen: a larger page pushes the side tiles out as far as it grows, so they stay beside it.
pub fn clear_of_sheet_at(mut placed: Placed, sheet_up: bool, page: f32) -> Placed {
    if Zone::WING.contains(&placed.zone) || matches!(placed.zone, Zone::QmCaption | Zone::QmStop | Zone::QmShare | Zone::QmQuit) {
        let side = if placed.rect.center().x < 0.0 { -1.0 } else { 1.0 };
        let grown = if sheet_up { (page - 1.0).max(0.0) * 352.0 * VR_SHEET_SCALE } else { 0.0 };
        placed.rect = placed.rect.translate(egui::vec2(side * (if sheet_up { WING_OFF_A_SHEET } else { WING_OFF_ITS_PANEL } + grown), 0.0));
    } else if matches!(placed.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner) {
        placed.rect = placed.rect.translate(egui::vec2(0.0, -SHEET_OVER_THE_TABS));
    }
    placed
}

/// The grip that would hold a plane lying `on_hand` as it is, for the pictures of a hand held where a person looks at its menu.
pub fn grip_holding(frame: &Matrix34, on_hand: &Matrix34) -> Matrix34 {
    space::compose(frame, &space::inverse(on_hand))
}

/// One grip's hold on the parts while they are laid on VRChat's menu.
#[derive(Clone, Copy, Debug)]
pub(super) struct Aligning {
    /// The plane as held by the grabbing hand.
    pub(super) held: Matrix34,
    /// With the other grip too: how far apart the hands were, and the size then.
    pub(super) scaling: Option<(f32, f32)>,
}

/// A tile on its spring: where it is and how fast it goes, and how it is turned. Enzo: "a bit of a spring effect as it moves".
#[derive(Clone, Copy, Debug)]
pub struct Jelly {
    pub(super) at: V3,
    pub(super) speed: V3,
    pub(super) axes: [V3; 3],
}

/// How far a tile can trail, in metres: a hand flung about does not leave the menu behind.
pub(super) const JELLY_REACH_M: f32 = 0.05;

impl Jelly {
    pub fn at(target: &Matrix34) -> Self {
        Self { at: space::position(target), speed: [0.0; 3], axes: [space::axis(target, 0), space::axis(target, 1), space::axis(target, 2)] }
    }

    /// `dt` further toward `target`, `soft` from 0 (near the hand, firm) to 1 (far out on it, looser), `own` from -1 to 1 being this tile's own character: no two alike, so that they seem
    /// independent (Enzo). Where it is now.
    pub fn step(&mut self, target: &Matrix34, soft: f32, own: f32, dt: f32) -> Matrix34 {
        // A little bounce, as the Quick Menu's own parts have when they appear: past the mark once, and settled in a fraction of a second.
        let stiff = (520.0 - 240.0 * soft.clamp(0.0, 1.0)) * (1.0 + 0.4 * own);
        let damp = 2.0 * (0.5 - 0.1 * own) * stiff.sqrt();
        let goal = space::position(target);
        let mut left = dt.min(0.05);
        while left > 0.0 {
            let h = left.min(0.004);
            let off = space::sub(goal, self.at);
            self.speed = space::add(self.speed, space::scale(space::sub(space::scale(off, stiff), space::scale(self.speed, damp)), h));
            self.at = space::add(self.at, space::scale(self.speed, h));
            left -= h;
        }
        let off = space::sub(self.at, goal);
        let far = space::length(off);
        if far > JELLY_REACH_M {
            self.at = space::add(goal, space::scale(off, JELLY_REACH_M / far));
        }
        // It turns toward the hand's turn the same way, without the bounce.
        let turn = 1.0 - (-(30.0 - 12.0 * soft) * dt).exp();
        for (i, axis) in self.axes.iter_mut().enumerate() {
            *axis = space::add(*axis, space::scale(space::sub(space::axis(target, i), *axis), turn));
        }
        let frame = space::from_axes(self.axes[0], self.axes[1], self.axes[2], self.at);
        space::orthonormal(&frame).unwrap_or(*target)
    }
}

impl Jelly {
    /// Carried by `by` all at once, its speed with it: what it follows is asked for at another moment from now on ([`super::riding::OnController`]).
    pub(super) fn carry(&mut self, by: &Matrix34) {
        let turned = |v: V3| std::array::from_fn(|i| space::dot([by.m[i][0], by.m[i][1], by.m[i][2]], v));
        self.at = space::apply(by, self.at);
        self.speed = turned(self.speed);
        self.axes = self.axes.map(turned);
    }

    /// Where it is, kept `firm` (0 to 1) of the way to `target` this frame, its speed losing as much: at 1 it is on its place, rigid; easing
    /// in and out of it never jumps, and the spring goes on from where it was held.
    pub fn hold(&mut self, target: &Matrix34, firm: f32) -> Matrix34 {
        let firm = firm.clamp(0.0, 1.0);
        if firm > 0.0 {
            self.at = space::add(self.at, space::scale(space::sub(space::position(target), self.at), firm));
            self.speed = space::scale(self.speed, 1.0 - firm);
            for (i, axis) in self.axes.iter_mut().enumerate() {
                *axis = space::add(*axis, space::scale(space::sub(space::axis(target, i), *axis), firm));
            }
        }
        let frame = space::from_axes(self.axes[0], self.axes[1], self.axes[2], self.at);
        space::orthonormal(&frame).unwrap_or(*target)
    }
}

/// A tile's character now, from -1 to 1. It keeps changing, slowly, each tile on its own course, so that its springiness is never something to recognise (Enzo).
pub(super) fn character(zone: Zone, seconds: f32) -> f32 {
    let order = Zone::WHEEL.iter().position(|z| *z == zone).or_else(|| Zone::QUICK_MENU.iter().position(|z| *z == zone)).or_else(|| Zone::CAMERA.iter().position(|z| *z == zone)).unwrap_or(0) as f32;
    let slow = (seconds * (0.23 + 0.09 * (order * 1.7).sin().abs()) + order * 2.4).sin();
    let quick = (seconds * (0.71 + 0.23 * (order * 0.9).cos().abs()) + order * 4.1).sin();
    slow * 0.65 + quick * 0.35
}

/// How a rigid part follows the hand: smoothly, as VRChat's menu seems to. A delay did not match it (Enzo: 1.5 frames was still ahead, and it jerked), as a delay has every jitter of the hand in it.
#[derive(Clone, Copy, Debug)]
pub struct Smooth {
    pub(super) at: V3,
    pub(super) axes: [V3; 3],
}

impl Smooth {
    pub fn at(pose: &Matrix34) -> Self {
        Self { at: space::position(pose), axes: [space::axis(pose, 0), space::axis(pose, 1), space::axis(pose, 2)] }
    }

    /// As [`Jelly::carry`].
    pub(super) fn carry(&mut self, by: &Matrix34) {
        self.at = space::apply(by, self.at);
        self.axes = self.axes.map(|v| std::array::from_fn(|i| space::dot([by.m[i][0], by.m[i][1], by.m[i][2]], v)));
    }

    /// `dt` further toward `pose`, with this time constant in seconds. Where it is now.
    pub fn step(&mut self, pose: &Matrix34, constant: f32, dt: f32) -> Matrix34 {
        let k = if constant <= 0.0 { 1.0 } else { 1.0 - (-dt / constant).exp() };
        self.at = space::add(self.at, space::scale(space::sub(space::position(pose), self.at), k));
        for (i, axis) in self.axes.iter_mut().enumerate() {
            *axis = space::add(*axis, space::scale(space::sub(space::axis(pose, i), *axis), k));
        }
        space::orthonormal(&space::from_axes(self.axes[0], self.axes[1], self.axes[2], self.at)).unwrap_or(*pose)
    }
}

/// How a part is told where it is.
#[derive(Clone, Copy)]
pub(super) enum Placing {
    /// In the room, where the quad says.
    Room,
    /// In the room, somewhere else than the quad: smoothed, or on its spring.
    At(Matrix34),
}

/// The Quick Menu's parts as a row under its tabs, its words under that: wherever the hand, it is on neither side.
pub fn strip_places() -> Vec<Placed> {
    let mut words = zones::in_units(Zone::QmCaption);
    words.rect = egui::Rect::from_min_max(egui::pos2(-262.0, 326.0), egui::pos2(262.0, 364.0));
    vec![zones::in_units(Zone::QmStrip), words]
}

/// How much further out than on a screen the wing lies in a headset, in the menu's units: a clear gap from My Profile, which reaches past the main panel.
// VRChat's own gap between its panels, with what the tiles stand off them (round 19's judges: it was four times that).
pub(super) const VR_WING_CLEAR: f32 = -10.0;
/// Where the wing turns, in the menu's units from its middle (just inside its inner edge), and by how much, in radians: about as much as VRChat's side panels.
pub(super) const WING_HINGE: f32 = 400.0;
pub(super) const WING_YAW: f32 = 0.3;

/// The Quick Menu's parts on this hand. The wing lies on the side of the menu away from the hand that holds it: on the right hand it is on the left (as Enzo laid it there). The sheet is not one of
/// these: it stays on the menu.
pub fn quick_menu_places(hand: usize) -> Vec<Placed> {
    Zone::around(Around::QuickMenu)
        .iter()
        .map(|zone| {
            let mut placed = zones::in_units(*zone);
            // In a headset VRChat's My Profile reaches past the menu's main panel, and the tiles move on their springs: a clear gap from it (a judge saw them overlap).
            placed.rect = placed.rect.translate(egui::vec2(VR_WING_CLEAR, 0.0));
            // Its caption over the name pill, which holds Hide tiles here.
            if *zone == Zone::QmCaption {
                placed.rect = placed.rect.translate(egui::vec2(0.0, -zones::QM_CAPTION_OVER_THE_NAME));
                // And a row for the beta's chip at its foot, over the pill: the words keep the room they had.
                placed.rect.min.y -= crate::overlay::orbit::panels::BETA_ROW;
            }
            // Quit everything in the beta chip's row, which goes up with the caption (batch 1214).
            if *zone == Zone::QmQuit {
                placed.rect = placed.rect.translate(egui::vec2(0.0, -zones::QM_CAPTION_OVER_THE_NAME));
            }
            if hand == 1 {
                let rect = placed.rect;
                // The wing as a whole, its tiles in the same order; the caption over it, and Quit everything at its outer end.
                placed.rect = if matches!(*zone, Zone::QmCaption | Zone::QmQuit) {
                    egui::Rect::from_min_max(egui::pos2(-rect.right(), rect.top()), egui::pos2(-rect.left(), rect.bottom()))
                } else {
                    rect.translate(egui::vec2(-(362.0 + 524.0 + VR_WING_CLEAR * 2.0), 0.0))
                };
            }
            // Larger than on a screen, away from the menu: about the middle of the edge it has towards it.
            let inner = if hand == 1 { -(362.0 + VR_WING_CLEAR) } else { 362.0 + VR_WING_CLEAR };
            let mut placed = scaled(placed, egui::pos2(inner, 27.0), VR_WING_SCALE);
            placed.rect = placed.rect.translate(egui::vec2(0.0, -VR_WING_RAISED));
            placed
        })
        .collect()
}

/// The sheet opened from the wheel: it stays where it opened, before the eyes, with no menu of VRChat's under it to ride with. At 0.0015 a unit its page was 1.06 m wide at
/// 0.75 m (70 degrees, 82 with the 1.25 of Nov 10): 0.001 makes it 0.70 m, about 50 degrees, the width the Quick Menu's own page takes held at a forearm's length.
pub const SHEET_DISTANCE_M: f32 = 0.75;
pub const SHEET_BELOW_M: f32 = 0.1;
pub const SHEET_UNIT_M: f32 = 0.001;
/// Panels hang this little in front of the plane of what they are around; a sheet (its head and its page, one picture) further, clear of VRChat's own menu.
pub(super) const NEAR_M: f32 = 0.004;
pub(super) const TAKEOVER_NEAR_M: f32 = 0.02;

/// How far in front of its plane a part hangs. The sheet's page and its back with its head lie in one plane, as one picture ([`compose_sheet`]): Enzo saw the page float over
/// its frame, 4 mm apart (IMG6). With a sheet up the rest is in that plane too: nearer than it, it would seem to run into it.
pub(super) fn near(zone: Zone, sheet_up: bool) -> f32 {
    match zone {
        Zone::Takeover | Zone::SheetBack => TAKEOVER_NEAR_M,
        _ if sheet_up => TAKEOVER_NEAR_M,
        _ => NEAR_M,
    }
}
/// Overlays' order: over N4N0's menu, under the lasers.
pub(super) const SORT_ORDER: u32 = 15;

/// VRChat's camera panel as last laid here (its middle, +Z facing the eyes, standing space), its size in metres, and when: the Translate
/// control by VRChat's camera reads what its viewfinder shows and lays the translations on it (`overlay::translate`, batch 1130 M round 10).
pub static CAMERA_PANEL: std::sync::Mutex<Option<(Instant, [[f32; 4]; 3], [f32; 2])>> = std::sync::Mutex::new(None);

/// The size of VRChat's camera's picture on its panel of `unit` metres per panel unit: 410 units wide (its viewfinder's border,
/// [`camera_track::PANEL_SIZE`]), 16:9 like its picture (the 220 units tall of the glyph grid squeezed the translations by 4 %).
pub(crate) fn camera_picture_size(unit: f32) -> [f32; 2] {
    let width = unit * camera_track::PANEL_SIZE[0];
    [width, width * 9.0 / 16.0]
}

/// Where the camera's tools were laid this frame, for its translations ([`CAMERA_PANEL`]): from either placement (the reckoning, the
/// default, or the eye pictures').
pub(super) fn publish_camera_panel(frame: &Matrix34, unit: f32) {
    *orbiters_core::locks::Locked::locked(&CAMERA_PANEL) = Some((Instant::now(), frame.m, camera_picture_size(unit)));
}

/// A plane the panels sit on, its +Z facing the eyes, and what one unit is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub frame: Matrix34,
    pub unit: f32,
}

impl Plane {
    /// Camera tools share the detected panel plane. No shell depth offset or radial spring
    /// may move their hull back over the panel at a grazing angle.
    pub fn camera_quad(&self, placed: &Placed) -> Quad { self.quad(placed,0.0,0.0) }

    /// SteamVR culls the back of an overlay, whereas VRChat's camera remains
    /// visible from either side. Reverse the tile's face about its own centre;
    /// its measured position, footprint and camera plane do not change.
    pub fn camera_quad_facing(&self, placed: &Placed, head: &Matrix34) -> Quad {
        let mut quad = self.camera_quad(placed);
        let toward = std::array::from_fn(|i| head.m[i][3] - quad.transform.m[i][3]);
        if space::dot(space::axis(&quad.transform, 2), toward) < 0.0 {
            for row in &mut quad.transform.m {
                row[0] = -row[0];
                row[2] = -row[2];
            }
        }
        quad
    }

    /// Where a panel's quad is, at `back` units toward the plane's centre (its spring).
    pub fn quad(&self, placed: &Placed, back: f32, near: f32) -> Quad {
        let c = placed.rect.center();
        let way = placed.zone.ring().map_or_else(
            || {
                let length = (c.x * c.x + c.y * c.y).sqrt().max(1.0);
                egui::vec2(c.x / length, c.y / length)
            },
            |ring| zones::polar(1.0, ring.middle()),
        );
        let (x, y) = (c.x - way.x * back, c.y - way.y * back);
        // The wing turns towards who looks about its inner edge, as VRChat's own side panels do (round 10's judges: flat beside an angled My Profile, it read as
        // pasted in front rather than a neighbour).
        if Zone::WING.contains(&placed.zone) || matches!(placed.zone, Zone::QmCaption | Zone::QmStop | Zone::QmShare | Zone::QmQuit) {
            let side = if x < 0.0 { -1.0 } else { 1.0 };
            let hinge = side * WING_HINGE;
            let out = x - hinge;
            let (sin, cos) = WING_YAW.sin_cos();
            let at = space::offset(&self.frame, [(hinge + out * cos) * self.unit, -y * self.unit, near + out.abs() * sin * self.unit]);
            let (s, c) = (-side * WING_YAW).sin_cos();
            let turn = Matrix34 { m: [[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0]] };
            return Quad { transform: space::compose(&at, &turn), width: placed.rect.width() * self.unit, height: placed.rect.height() * self.unit };
        }
        Quad { transform: space::offset(&self.frame, [x * self.unit, -y * self.unit, near]), width: placed.rect.width() * self.unit, height: placed.rect.height() * self.unit }
    }
}

/// The plane of the page a code opened, over VRChat's camera: hinged on the camera's top edge and stood up as far as it can be towards upright, so that it reads as
/// a page however the camera is held, and lies over the camera and never in front of it (Enzo, F17). Upright already, the camera's own plane. Its units go from that
/// edge: a zone's place there is from the camera's middle, moved by [`zones::CAMERA_HALF`] (`on_camera_top`).
pub fn camera_top_plane(camera: &Plane) -> Plane {
    let (y, z) = (space::axis(&camera.frame, 1), space::axis(&camera.frame, 2));
    let up = [0.0, 1.0, 0.0];
    // A camera upside down keeps its own plane: a page flipped over it would read upside down.
    let turn = space::dot(z, up).atan2(space::dot(y, up)).clamp(-CAMERA_PAGE_STANDS, CAMERA_PAGE_STANDS);
    let (s, c) = turn.sin_cos();
    let edge = space::offset(&camera.frame, [0.0, zones::CAMERA_HALF[1] * camera.unit, 0.0]);
    let hinge = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, 0.0], [0.0, s, c, 0.0]] };
    Plane { frame: space::compose(&edge, &hinge), unit: camera.unit }
}

/// How far the page over the camera turns up from the camera's plane: about upright from a camera lying flat, short of folding over one held upside down.
pub(super) const CAMERA_PAGE_STANDS: f32 = 1.4;

/// The camera's column, and what it says under the camera, moved out by what the fit is unsure of beyond the 10 units its gap already allowed for it
/// (camera-core's clearance is measured from that older gap). The scanning corners and the page stay on the camera.
pub fn camera_column_out(places: &mut [Placed], clearance: f32, right: bool, on_hand: bool) {
    // On the right, VRChat's arrow beyond its row of buttons reaches past its picture (Request 18): the column stands clear of it too.
    let arrow = if right { (zones::VRCHAT_CAMERA_ROW[1] - zones::CAMERA_HALF[0] - zones::CAMERA_GAP + 8.0).max(0.0) } else { 0.0 };
    let out = ((clearance + 10.0 - zones::CAMERA_GAP).max(0.0) + arrow) * if right { 1.0 } else { -1.0 };
    // The cluster over the camera (batch 1206) stands up by the same, and its count with it; above a hand it is not on the camera at all.
    let up = (clearance + 10.0 - zones::CAMERA_CLUSTER_GAP).max(0.0);
    for placed in places.iter_mut() {
        if on_hand && on_the_hand(placed.zone) {
            continue;
        }
        if placed.zone.in_camera_cluster() || (placed.zone == Zone::CameraCount && !on_hand) {
            placed.rect = placed.rect.translate(egui::vec2(0.0, -up));
        } else if matches!(placed.zone, Zone::CameraRecord | Zone::CameraCaption | Zone::CameraAct | Zone::CameraShare) {
            placed.rect = placed.rect.translate(egui::vec2(out, 0.0));
        }
    }
}

/// The camera's parts in a headset (batch 1206), in the panel's units: the cluster over the camera, unmirrored (it is the same on either side),
/// what is under VRChat's row of buttons on the side with room (`right`: mirrored); or the cluster above a hand, with its own row and words, the
/// count then over the camera's top edge.
pub fn camera_places(right: bool, on: orbiters_core::settings::CameraToolsOn) -> Vec<Placed> {
    let hand = on.hand();
    let mut out: Vec<Placed> = Zone::CAMERA
        .iter()
        // Not what is for a screen alone: in a headset it is never up, and takes none of SteamVR's slots.
        .filter(|z| **z != Zone::CameraShareDesk && (hand.is_none() || !(on_the_hand(**z) || **z == Zone::CameraCount)))
        .map(|z| {
            let placed = zones::in_units(*z);
            if right && !z.in_camera_cluster() { placed.mirrored() } else { placed }
        })
        .collect();
    if let Some(hand) = hand {
        out.extend(zones::camera_cluster_on_hand(hand));
        out.push(zones::camera_count_alone());
    }
    out
}

/// What floats above a hand with the cluster: its parts and what they say.
pub(super) fn on_the_hand(zone: Zone) -> bool {
    zone.in_camera_cluster() || zone == Zone::CameraCaption
}

/// What lies on VRChat's picture itself, and is never dragged with the tools: its corners, the framing guide, the markers.
pub(super) fn on_the_picture(zone: Zone) -> bool {
    matches!(zone, Zone::CameraScan | Zone::CameraGuide | Zone::CameraLineUp | Zone::CameraPattern)
}

/// Which plane one of the camera's parts lies on (batch 1235): the markers and the corners lined up by hand where the panel is `believed`; what
/// marks the picture where the `picture` is best known; everything else with the `tools`, wherever the person dragged them.
pub(super) fn camera_plane_for(zone: Zone, believed: Option<Plane>, picture: Option<Plane>, tools: Option<Plane>) -> Option<Plane> {
    match zone {
        Zone::CameraLineUp | Zone::CameraPattern => believed,
        _ if on_the_picture(zone) => picture,
        _ => tools,
    }
}

/// How high over the controller the cluster's foot floats when it rides a hand (batch 1206): clear of the hand and of what it holds.
pub const CAMERA_OVER_HAND_M: f32 = 0.07;

/// A code's page and its bar standing by themselves (`OrbitVr::web_stands`): as over the camera, about their own middle.
pub fn page_places() -> [Placed; 2] {
    let (bar, page) = (zones::in_units(Zone::CameraWebBar), zones::in_units(Zone::CameraWeb));
    let middle = bar.rect.union(page.rect).center().to_vec2();
    [bar, page].map(|p| Placed { rect: p.rect.translate(-middle), ..p })
}

/// The cluster's plane above a hand: its foot [`CAMERA_OVER_HAND_M`] over the controller, facing the eyes, upright; in the camera's units, so
/// that the buttons are as large as over the camera.
pub fn camera_hand_plane(grip: &Matrix34, head: &Matrix34, unit: f32) -> Option<Plane> {
    let foot = space::add(space::position(grip), [0.0, CAMERA_OVER_HAND_M, 0.0]);
    let frame = space::facing(foot, space::position(head), [0.0, 1.0, 0.0])?;
    Some(Plane { frame: space::offset(&frame, [0.0, zones::CAMERA_CLUSTER_FOOT * unit, 0.0]), unit })
}

/// Where one of the camera's parts lies: on VRChat's camera's plane, facing the eyes; the page a code opened stood up on its top edge; above a
/// hand on that hand's plane.
pub fn camera_part_quad(placed: &Placed, camera: &Plane, hand: Option<&Plane>, head: &Matrix34, eyes: Option<[V3; 2]>) -> Quad {
    camera_part_quad_rolled(placed, camera, 0.0, hand, head, eyes)
}

/// Whether a part over the camera turns with [`CameraRoll`]'s quarter turns (batch 1218, the owner: the tools "always look upright"). What
/// lies on the picture (its corners, the markers) is the camera's own geometry and never turns; the page a code opened stands up on its own.
pub(super) fn turns_upright(zone: Zone) -> bool {
    zone.in_camera_cluster() || matches!(zone, Zone::CameraCount | Zone::CameraCaption | Zone::CameraAct | Zone::CameraShare | Zone::CameraClose)
}

/// The camera's plane turned by `roll` about its normal, and `placed` moved out of the picture as it lies in that turned plane: held in
/// portrait, the picture reaches [`zones::CAMERA_HALF`]'s width up and down, so what lies over or under it moves out by the difference.
pub fn camera_rolled(placed: &Placed, camera: &Plane, roll: f32) -> (Plane, Placed) {
    if roll == 0.0 || !turns_upright(placed.zone) {
        return (*camera, *placed);
    }
    let (s, c) = roll.sin_cos();
    let turn = Matrix34 { m: [[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
    let [w, h] = zones::CAMERA_HALF;
    let reach = w * s.abs() + h * c.abs() - h;
    let way = if placed.rect.center().y < 0.0 { -1.0 } else { 1.0 };
    let moved = Placed { rect: placed.rect.translate(egui::vec2(0.0, way * reach)), ..*placed };
    (Plane { frame: space::compose(&camera.frame, &turn), unit: camera.unit }, moved)
}

/// [`camera_part_quad`] with the parts over the camera turned upright by `roll` ([`camera_rolled`]).
pub fn camera_part_quad_rolled(placed: &Placed, camera: &Plane, roll: f32, hand: Option<&Plane>, head: &Matrix34, eyes: Option<[V3; 2]>) -> Quad {
    if matches!(placed.zone, Zone::CameraWeb | Zone::CameraWebBar | Zone::CameraChooser | Zone::CameraFramingPicker | Zone::CameraLinkList) {
        return camera_top_plane(camera).camera_quad_facing(&on_camera_top(*placed), head);
    }
    let _ = eyes;
    match hand.filter(|_| on_the_hand(placed.zone)) {
        // Rigid on the hand's plane, as laid for that hand (batch 1213): never moved one by one out of the picture's view.
        Some(hand) => hand.camera_quad(placed),
        None => {
            let (camera, placed) = camera_rolled(placed, camera, roll);
            if placed.zone == Zone::CameraCaption { level_caption(&placed, &camera, head) } else { camera.camera_quad_facing(&placed, head) }
        }
    }
}

/// How much larger the words under VRChat's camera are drawn than the camera's own units make them (batch 1207: at the camera's size they
/// read small from arm's length).
pub(super) const CAPTION_SCALE: f32 = 1.25;
/// Where the words under the camera may begin, in the panel's units (y down). Batch 1207 film 1207h (`caption-before-1207h.jpg`): VRChat's
/// lowest row (Take Photo, Timed…) ends about 190 under the picture's middle, and a guessed fit put our words about 60 higher than meant,
/// across its toggles. From 270 they clear both, and the Line up button (to 200).
pub(super) const CAPTION_CLEAR_Y: f32 = 270.0;
/// How far the words may go from their line to stay clear as seen (in the panel's units, about 21 cm at its usual size), and how far a corner's
/// projection onto the camera's plane may stretch (as a multiple of the eyes' way to the corner) before the view counts as along the plane.
/// Past them the words keep the nearest place within reach: a projection nearly along the plane moved them tens of metres (Astra,
/// camera-layout-8 verify B).
pub(super) const CAPTION_MOST_OFF: f32 = 300.0;
pub(super) const CAPTION_MOST_STRETCH: f32 = 8.0;
/// Up to this stretch a corner's projection moves the words fully; from it to [`CAPTION_MOST_STRETCH`] the move fades to none, so the words
/// never snap back as the eyes come near the camera's plane (Astra, camera-layout-9 verify 3).
pub(super) const CAPTION_FULL_STRETCH: f32 = 2.0;

/// The words of VRChat's camera in a headset (batch 1207): level for the reader (facing the eyes, upright as the head is) whatever the
/// camera's roll, a little larger than the camera's units, centred. Under the picture, seen from the eyes none of their corners comes above
/// [`CAPTION_CLEAR_Y`] (or the line `placed` begins at, if lower: under the share row) on the camera's plane: a rolled camera puts them
/// farther down, never on its buttons or its picture. Placed over the picture (lining up, [`zones::caption_over_cluster`]), none comes under
/// the line `placed` ends at: they rise off the cluster instead.
pub(super) fn level_caption(placed: &Placed, camera: &Plane, head: &Matrix34) -> Quad {
    let (w, h) = (placed.rect.width(), placed.rect.height());
    // Which way away from the tools is: down (1) from the line under them, or up (-1) from the line over them.
    let (line, away) = if placed.rect.max.y < 0.0 { (placed.rect.max.y, -1.0) } else { (CAPTION_CLEAR_Y.max(placed.rect.min.y), 1.0) };
    let eye = space::position(head);
    let up = space::axis(head, 1);
    let pose = |off: f32| {
        let top = if away > 0.0 { line + off } else { line - off - h };
        let at = Placed { rect: egui::Rect::from_min_size(egui::pos2(-w / 2.0, top), egui::vec2(w, h)), ..*placed };
        let on_plane = camera.camera_quad(&at);
        let mut quad = Quad { transform: on_plane.transform, width: on_plane.width * CAPTION_SCALE, height: on_plane.height * CAPTION_SCALE };
        // Its edge by the tools stays where the camera's units put it: the larger words grow away from them.
        let centre = space::sub(space::position(&on_plane.transform), space::scale(space::axis(&on_plane.transform, 1), away * (quad.height - on_plane.height) / 2.0));
        if let Some(level) = space::facing(centre, eye, up) {
            quad.transform = level;
        }
        quad
    };
    // How far over the line toward the tools the nearest corner is seen on the camera's plane, in its units. Either face of the plane:
    // VRChat's camera reads from both sides, and its frame's +Z can face away from the eyes (sandbox 1207h).
    let local = space::inverse(&camera.frame);
    let eye_on = space::apply(&local, eye);
    let over = |quad: &Quad| {
        let mut nearest = f32::INFINITY;
        let mut trust = 1.0_f32;
        for (sx, sy) in [(-1.0, 1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
            let corner = space::add(space::add(space::position(&quad.transform), space::scale(space::axis(&quad.transform, 0), sx * quad.width / 2.0)), space::scale(space::axis(&quad.transform, 1), sy * quad.height / 2.0));
            let way = space::sub(space::apply(&local, corner), eye_on);
            let t = -eye_on[2] / way[2];
            // Seen nearly along the camera's plane, a corner's projection runs away (Astra, camera-layout-8 verify B: an eye 2 cm off the plane
            // stretched one 200 times, 40 m): no correction from such a view, and less of it the nearer to that (no snap, verify 3).
            if way[2].abs() < 1e-6 || !(t > 0.0 && t < CAPTION_MOST_STRETCH) {
                return 0.0;
            }
            trust = trust.min(((CAPTION_MOST_STRETCH - t) / (CAPTION_MOST_STRETCH - CAPTION_FULL_STRETCH)).clamp(0.0, 1.0));
            let seen_y = -(eye_on[1] + way[1] * t) / camera.unit;
            nearest = nearest.min(away * seen_y);
        }
        (away * line - nearest).max(0.0) * trust
    };
    let mut off = 0.0;
    let mut quad = pose(off);
    for _ in 0..3 {
        let more = over(&quad);
        if more <= 0.5 {
            break;
        }
        off = (off + more).min(CAPTION_MOST_OFF);
        quad = pose(off);
        if off >= CAPTION_MOST_OFF {
            break;
        }
    }
    quad
}

/// How each of the camera's parts follows where it goes (batch 1206, Enzo: "the buttons all have independent spring effects like the quick menu
/// tiles by default, so it feels less attached to the vrchat camera UI"): the cluster's buttons on the Quick Menu's tiles' own spring ([`Jelly`]),
/// each with its own character, looser the farther from the cluster's foot; what marks VRChat's picture (its corners, the page on its edge, the
/// count, the words under its buttons) stays rigid on it. A laser finds each where it is seen ([`seen_at`]), so it presses what it sees.
///
/// While the tools fly to where they now float ([`Flight`]), a button goes there on its flight, and its spring takes it on from there.
#[allow(clippy::too_many_arguments)]
pub(super) fn camera_placing(zone: Zone, placed: &Placed, quad: &Quad, springy: bool, unit: f32, jelly: &mut HashMap<Zone, Jelly>, flights: &mut HashMap<Zone, Flight>, seconds: f32, dt: f32, aim: Aimed, over_panel: bool, picture: Option<(&Plane, [V3; 2])>) -> Placing {
    if let Some(flight) = flights.get(&zone) {
        // A flight from or to a place in the picture's view (the hand's layout held in front of it: batch 1213 lays it as the hand puts it)
        // goes straight: kept clear on the way, the button would jump off its start or into its place at the end.
        let path = picture
            .map(|(p, eyes)| PicturePath::new(p, eyes, quad))
            .filter(|path| path.beyond(&flight.from) && (over_panel || path.beyond(&quad.transform)));
        match flight.pose_around(&quad.transform, seconds, path.as_ref().map(|p| (p, placed))) {
            Some(pose) => return Placing::At(path.as_ref().map_or(pose, |p| p.clear_pose(pose))),
            None => {
                flights.remove(&zone);
            }
        }
    }
    if !(springy && zone.in_camera_cluster()) {
        // Rigid on the panel (held, or springs off): the button pointed at still comes up to meet the laser.
        if zone.in_camera_cluster() && aim.lifted == Some(zone) {
            return Placing::At(space::offset(&quad.transform, [0.0, 0.0, LIFT_M]));
        }
        return Placing::Room;
    }
    // The round button pointed at comes up to meet the laser (its side facing the eyes is +Z).
    let target = if aim.lifted == Some(zone) { space::offset(&quad.transform, [0.0, 0.0, LIFT_M]) } else { quad.transform };
    if !over_panel {
        // Above a hand: rigid with it, every button on no spring of its own (batch 1213: the layout never deforms as the hand moves).
        jelly.remove(&zone);
        return if aim.lifted == Some(zone) { Placing::At(target) } else { Placing::Room };
    }
    let c = placed.rect.center();
    let soft = (c.x.hypot(c.y - zones::CAMERA_CLUSTER_FOOT) * unit / 0.25).min(1.0);
    let state = jelly.entry(zone).or_insert_with(|| Jelly::at(&target));
    // Turned round to face the eyes from the other side of the camera: there at once, never through edge-on.
    if space::dot(state.axes[2], space::axis(&target, 2)) < 0.0 {
        *state = Jelly::at(&target);
    }
    state.step(&target, soft, character(zone, seconds), dt);
    let held = state.hold(&target, aim.firm);
    let pose = if over_panel { above_the_panel(&held, &quad.transform, placed, unit) } else { held };
    // Over the camera, kept out of its picture as seen; above a hand, where the hand puts them (batch 1213: no button of the hand's layout
    // moves on its own).
    if let Some((panel, eyes)) = picture.filter(|_| over_panel) {
        let path = PicturePath::new(panel, eyes, quad);
        return Placing::At(path.clear_pose(pose));
    }
    Placing::At(pose)
}

/// `held` (a part of the cluster over VRChat's panel, on its spring) never lower than its place by more than what lies between it and the
/// panel's top edge (batch 1207: the cluster never covers the panel or its row of buttons as believed; the second row is
/// [`zones::CAMERA_CLUSTER_GAP`] over it). Up is the part's own +Y, as the panel's.
pub(super) fn above_the_panel(held: &Matrix34, place: &Matrix34, placed: &Placed, unit: f32) -> Matrix34 {
    let clear = ((-zones::CAMERA_HALF[1] - placed.rect.bottom()) * unit).max(0.0);
    let up = space::axis(place, 1);
    let down = -space::dot(space::sub(space::position(held), space::position(place)), up);
    if down <= clear {
        return *held;
    }
    let mut out = *held;
    let lift = space::scale(up, down - clear);
    for (i, v) in lift.iter().enumerate() {
        out.m[i][3] += v;
    }
    out
}

/// While a laser is on the cluster (batch 1207): how firmly its buttons keep to their places, from 0 (on their springs) to 1 (rigid on the camera,
/// as VRChat's own buttons are), and which round button is pointed at. A button that swims under the laser is a bad button: aimed at, the
/// springs let go of their trail within [`FIRM_IN_S`]; [`FIRM_OUT_S`] after the laser left they are springs again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aimed {
    pub firm: f32,
    pub lifted: Option<Zone>,
}

pub const FIRM_IN_S: f32 = 0.12;
pub const FIRM_OUT_S: f32 = 0.4;
/// How far the pointed round button comes toward the eyes.
pub const LIFT_M: f32 = 0.008;

impl Aimed {
    /// `dt` on: firmer while `aimed`, looser after.
    pub fn step(&mut self, aimed: bool, lifted: Option<Zone>, dt: f32) {
        self.firm = if aimed { (self.firm + dt / FIRM_IN_S).min(1.0) } else { (self.firm - dt / FIRM_OUT_S).max(0.0) };
        self.lifted = lifted;
    }
}

/// A button of the camera's tools on its way from where it was to where the tools now float (batch 1206 round 2, Enzo: "when switching from
/// right / left hand to center (above the camera), I would like all the buttons to actually move from their old placement to the new one
/// individually, rather than disappearing and re-appearing on the new place"). Each leaves a little after the one before it and arrives on a
/// slight overshoot, the whole cluster within [`FLIGHTS_WITHIN_S`]; its target is where it goes *now* (the hand or the camera keeps moving).
/// In flight it takes no press; on arrival its spring takes it on from there, with no jump.
#[derive(Clone, Copy, Debug)]
pub struct Flight {
    pub(super) from: Matrix34,
    pub(super) start: f32,
}

/// One button's flight, and the maximum gap between two buttons leaving.
pub const FLIGHT_S: f32 = 0.26;
pub const FLIGHT_STAGGER_S: f32 = 0.012;
/// The cluster's flights all end within this.
pub const FLIGHTS_WITHIN_S: f32 = 0.4;

/// How often `camera tools: parts` is written while VRChat's camera is open (and at each landing). About 1.8 KB a line: once a second
/// it was 82 % of `vr-test.log`, which then rotated every ~9 minutes and took the session's start with it (sandbox 2026-12-06).
pub const PARTS_LINE_EVERY: Duration = Duration::from_secs(60);
/// Once a second in a build the VR sandbox started (`steamvr_start::sandbox_test_app`): its press script learns where each part is from it.
pub const PARTS_LINE_EVERY_SANDBOX: Duration = Duration::from_secs(1);

/// Where a build the VR sandbox started sends each frame's `parts` (batch 1207): the sandbox's press script listens on it. Nothing is sent by any
/// other build; a datagram nobody listens for is dropped.
pub const PARTS_FEED_PORT: u16 = 47631;

/// At 72 Hz this covers one missed frame. Only reuse a tip with the same tracked
/// controller, within 3 mm and half a degree of its observed pose. Apply even
/// that small motion to the tip before hit-testing the current part poses.
pub const LASER_HOLD: Duration = Duration::from_millis(15);

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct LaserHold {
    pub(super) last: [Option<(Matrix34, Option<(u32, Matrix34)>, Instant)>; 2],
}

impl LaserHold {
    pub(super) fn step(&mut self, read: Option<[Option<Matrix34>; 2]>, hands: [Option<(u32, Matrix34)>; 2], now: Instant) -> [Option<(Matrix34, Duration)>; 2] {
        std::array::from_fn(|hand| {
            if let Some(tip) = read.and_then(|r| r[hand]) {
                self.last[hand] = Some((tip, hands[hand], now));
                return Some((tip, Duration::ZERO));
            }
            let (tip, previous, at) = self.last[hand].take()?;
            let age = now.saturating_duration_since(at);
            let (id, then) = previous?;
            let (current_id, current) = hands[hand]?;
            let delta = space::compose(&space::inverse(&then), &current);
            let trace = delta.m[0][0] + delta.m[1][1] + delta.m[2][2];
            if !(id == current_id && age <= LASER_HOLD && space::length(space::position(&delta)) <= 0.003
                && trace >= 1. + 2. * 0.5f32.to_radians().cos()) { return None; }
            self.last[hand] = Some((tip, previous, at));
            Some((space::compose(&current, &space::compose(&space::inverse(&then), &tip)), age))
        })
    }
}

pub(super) fn parts_feed() -> Option<&'static std::net::UdpSocket> {
    static FEED: std::sync::OnceLock<Option<std::net::UdpSocket>> = std::sync::OnceLock::new();
    FEED.get_or_init(|| {
        crate::steamvr_start::sandbox_test_app().then(|| std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).ok()).flatten().inspect(|s| {
            let _ = s.set_nonblocking(true);
        })
    })
    .as_ref()
}

/// Where a build the VR sandbox started listens for presses (batch 1213): the sandbox's emulated laser cannot press our own parts
/// (b1212 ui-verify, about 30 aims), so a test names one instead. A datagram is an item's action as `{:?}` writes it (`Hide`,
/// `VideoDrop(0)`); a name not shown writes every shown part to `vr-test.log`. No other build binds it.
pub const SANDBOX_PRESS_PORT: u16 = 47632;

pub(super) fn sandbox_press_asked() -> Option<String> {
    for_the_panels(inlet()?.trim())
}

#[cfg(test)]
thread_local! {
    /// What a test's datagrams would have said: the test's turns read these and never the port, which a sandbox may be using.
    pub(super) static SAID: std::cell::RefCell<std::collections::VecDeque<String>> = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

#[cfg(test)]
fn inlet() -> Option<String> {
    SAID.with_borrow_mut(|said| said.pop_front())
}

#[cfg(not(test))]
fn inlet() -> Option<String> {
    static INLET: std::sync::OnceLock<Option<std::net::UdpSocket>> = std::sync::OnceLock::new();
    let socket = INLET
        .get_or_init(|| {
            crate::steamvr_start::sandbox_test_app()
                .then(|| std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, SANDBOX_PRESS_PORT)).ok())
                .flatten()
                .inspect(|s| {
                    let _ = s.set_nonblocking(true);
                })
        })
        .as_ref()?;
    let mut buf = [0u8; 256];
    let (n, _) = socket.recv_from(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf[..n]).into_owned())
}

/// What the inlet leaves for the panels to press, whichever of their turns reads it (menus up or down): the computer screen's words are its own.
pub(super) fn for_the_panels(name: &str) -> Option<String> {
    (!crate::overlay::floating::screen::stand_in::ask(name)).then(|| name.to_owned())
}

/// The VR sandbox's `notice <part>` (batch 1215): what a press on that part of the world notice up now asks, sent as the band sends it.
pub(super) fn sandbox_notice(part: &str, snap: &Snapshot, backend: &crate::backend::Ctl) {
    use crate::world_notice::Part;
    let part = match part {
        "take" => Part::Take,
        "off" => Part::Off,
        "close" => Part::Close,
        _ => return crate::overlay::vr_log::line(&format!("sandbox press: notice {part} not understood (take, off, close)")), // i18n: not shown (a log's line)
    };
    let now = crate::controller::explorer::now_ms();
    let command = snap.explorer.notice.as_ref().filter(|n| n.up(now)).and_then(|n| crate::world_notice::command(n, Some(part)));
    crate::overlay::vr_log::line(&format!("sandbox press: notice {part:?} {command:?}")); // i18n: not shown (a log's line)
    if let Some(command) = command {
        backend.explorer(command);
    }
}

pub(super) fn parts_line_every() -> Duration {
    static SANDBOX: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *SANDBOX.get_or_init(crate::steamvr_start::sandbox_test_app) { PARTS_LINE_EVERY_SANDBOX } else { PARTS_LINE_EVERY }
}

/// Where a flight goes when its straight way would cross VRChat's picture (batch 1207, Astra's review of 9671e28c). Returning from a hand
/// held low and to the side, a straight flight passed 5.6 cm in front of the picture, inside its outline, 100 ms after leaving.
/// - The way is a corner path. Beside the picture the part goes up or down; above it, at the higher end's height, it goes across.
/// - A low end under the picture first steps sideways out of its column.
/// - The test uses the part's footprint (`placed`, in the picture's units), the picture's outline, and [`zones::CAMERA_CLUSTER_GAP`] over
///   its top edge, all in the picture's own frame, which moves with the camera.
///
/// Returns the corners between `from` and `to`, or `None` when the straight way is clear or no end is above the picture.
pub(super) fn around_the_picture(from: V3, to: V3, picture: &Plane, placed: &Placed) -> Option<Vec<V3>> {
    let unit = picture.unit.max(1e-6);
    let (centre, right, up) = (space::position(&picture.frame), space::axis(&picture.frame, 0), space::axis(&picture.frame, 1));
    // In the picture's units, y up.
    let at = |p: V3| {
        let rel = space::sub(p, centre);
        (space::dot(rel, right) / unit, space::dot(rel, up) / unit)
    };
    let (hw, hh) = (placed.rect.width() / 2.0, placed.rect.height() / 2.0);
    let [half_x, half_y] = zones::CAMERA_HALF;
    let side = half_x + hw;
    let over = |p: V3| {
        let (x, y) = at(p);
        x.abs() < side && y - hh < half_y + zones::CAMERA_CLUSTER_GAP && y + hh > -half_y
    };
    if !(0..=16).any(|k| over(space::add(from, space::scale(space::sub(to, from), k as f32 / 16.0)))) {
        return None;
    }
    let (from_high, (high, low)) = if at(from).1 >= at(to).1 { (true, (from, to)) } else { (false, (to, from)) };
    if at(high).1 < half_y + zones::CAMERA_CLUSTER_GAP + hh - 1e-3 {
        return None;
    }
    let rise = (at(high).1 - at(low).1) * unit;
    let (x_low, _) = at(low);
    let mut corners = Vec::new();
    let mut base = low;
    if x_low.abs() < side {
        let out = (if x_low < 0.0 { -1.0 } else { 1.0 }) * (side + 1.0) - x_low;
        base = space::add(low, space::scale(right, out * unit));
        corners.push(base);
    }
    corners.push(space::add(base, space::scale(up, rise)));
    if from_high {
        corners.reverse();
    }
    Some(corners)
}

/// The point `e` of the way along `points` (by length), past its end on its last leg's line when `e` is over 1.
pub(super) fn along(points: &[V3], e: f32) -> V3 {
    let legs: Vec<f32> = points.windows(2).map(|w| space::length(space::sub(w[1], w[0]))).collect();
    let mut left = e * legs.iter().sum::<f32>();
    for (k, leg) in legs.iter().enumerate() {
        if left <= *leg || k == legs.len() - 1 {
            let dir = space::sub(points[k + 1], points[k]);
            return space::add(points[k], space::scale(dir, if *leg > 0.0 { left / leg } else { 1.0 }));
        }
        left -= leg;
    }
    points[0]
}

// Round a change of heading over the outer side of a corner. Endpoint
// tangents follow the two straight legs, so a moving button never turns on
// the spot. Sampling by travelled distance preserves the flight clock.
pub(super) fn rounded_route(points: &[V3]) -> Vec<V3> {
    let mut out = vec![points[0]];
    for leg in points.windows(3) {
        let [before, corner, after] = [leg[0], leg[1], leg[2]];
        let incoming = space::sub(corner, before);
        let outgoing = space::sub(after, corner);
        let trim = (0.18 * space::length(incoming).min(space::length(outgoing))).min(0.035);
        let (Some(a), Some(b)) = (space::unit(incoming), space::unit(outgoing)) else { continue };
        let start = space::sub(corner, space::scale(a, trim));
        let p = space::add(corner, space::scale(a, trim * 0.5));
        let q = space::sub(corner, space::scale(b, trim * 0.5));
        let end = space::add(corner, space::scale(b, trim));
        for step in 0..=8 {
            let t = step as f32 / 8.;
            let u = 1. - t;
            let at = space::add(space::scale(start, u*u*u), space::scale(end, t*t*t));
            out.push(space::add(at, space::add(space::scale(p, 3.*u*u*t), space::scale(q, 3.*u*t*t))));
        }
    }
    out.push(*points.last().unwrap());
    out
}

pub(super) fn flight_corners(flight: &Flight, target: &Matrix34, path: &PicturePath, placed: &Placed) -> Vec<V3> {
    let a = space::position(&flight.from);
    let b = space::position(target);
    path.route(&flight.from, target).unwrap_or_else(|| around_the_picture(a, b, path.picture, placed).unwrap_or_default())
}

impl Flight {
    /// Where it is at `seconds` on its way to `target`, or `None` once there.
    pub fn pose(&self, target: &Matrix34, seconds: f32) -> Option<Matrix34> {
        self.pose_around(target, seconds, None)
    }

    /// [`Flight::pose`], going round VRChat's picture when there is one ([`around_the_picture`]).
    pub(super) fn pose_around(&self, target: &Matrix34, seconds: f32, picture: Option<(&PicturePath, &Placed)>) -> Option<Matrix34> {
        let t = (seconds - self.start) / FLIGHT_S;
        if t >= 1.0 {
            return None;
        }
        let t = t.max(0.0);
        // Eased in and out (never a jump: at most 1.8 times its mean speed), a slight overshoot near the end (under 1 % of the way), settled
        // with no speed left when it lands: the springs' character, on a fixed clock.
        let e = 6.0 * t * t - 8.0 * t * t * t + 3.0 * t * t * t * t + 1.5 * t * t * t * (1.0 - t) * (1.0 - t);
        let turn = 3.0 * t * t - 2.0 * t * t * t;
        let (a, b) = (space::position(&self.from), space::position(target));
        let corners = picture.map(|(path, placed)| flight_corners(self, target, path, placed)).unwrap_or_default();
        // The last waypoint certifies clearance up to the destination. Extending
        // its tangent past the target can take the part back over the picture.
        let points = [vec![a], corners, vec![b]].concat();
        let at = along(&rounded_route(&points), if picture.is_some() { e.min(1.0) } else { e });
        let axes: [V3; 3] = std::array::from_fn(|i| space::add(space::axis(&self.from, i), space::scale(space::sub(space::axis(target, i), space::axis(&self.from, i)), turn)));
        Some(space::orthonormal(&space::from_axes(axes[0], axes[1], axes[2], at)).unwrap_or_else(||
            space::from_axes(space::axis(target, 0), space::axis(target, 1), space::axis(target, 2), at)))
    }
}

/// The flights a change of where the tools float starts at `seconds`: each part that floats with the cluster from where it was seen last turn
/// (`seen`), one after the other in the cluster's order; a button that was not up (the hand's own, back over the camera) leaves from
/// Reposition's place, where Center was pressed.
pub fn flights_for(seen: &HashMap<Zone, Matrix34>, seconds: f32) -> HashMap<Zone, Flight> {
    let from_center = seen.get(&Zone::CameraReposition).copied();
    // The kit's two buttons (batch 1209) show only where the length cannot (no capture kit): they leave in its turn, and the cluster's
    // flights keep their time.
    let slot = |zone: Zone| if matches!(zone, Zone::CameraKitDemo | Zone::CameraKitAdd) { Zone::CameraLength } else { zone };
    let order: Vec<Zone> = Zone::CAMERA.iter().copied().filter(|z| on_the_hand(*z) && slot(*z) == *z).collect();
    // Keep every button's full flight, including Close. Fit the staggered
    // departures in the time left before the last button must take off.
    let gaps = order.len().saturating_sub(1).max(1);
    let stagger = FLIGHT_STAGGER_S.min((FLIGHTS_WITHIN_S - FLIGHT_S) / gaps as f32);
    Zone::CAMERA
        .iter()
        .filter(|z| on_the_hand(**z))
        .filter_map(|zone| {
            let k = order.iter().position(|z| *z == slot(*zone))?;
            let from = seen.get(zone).copied().or(from_center.filter(|_| zone.in_camera_cluster()))?;
            Some((*zone, Flight { from, start: seconds + k as f32 * stagger }))
        })
        .collect()
}

/// Whether a part of the camera's, as laid, lies over VRChat's Quick Menu or our parts beside it (`menu`: its plane, the side tiles' wings
/// included): within 10 cm of its plane and over its area.
pub fn over_the_quick_menu(quad: &Quad, menu: &Plane) -> bool {
    let back = space::inverse(&menu.frame);
    let corners = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)].map(|(u, v)| space::apply(&back, space::apply(&quad.transform, [u * quad.width, v * quad.height, 0.0])));
    let near = corners.iter().map(|c| c[2].abs()).fold(f32::MAX, f32::min) < 0.10;
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for c in &corners {
        let at = [c[0] / menu.unit, -c[1] / menu.unit];
        for i in 0..2 {
            lo[i] = lo[i].min(at[i]);
            hi[i] = hi[i].max(at[i]);
        }
    }
    let [x0, y0, x1, y1] = quick_menu_area();
    near && hi[0] > x0 && lo[0] < x1 && hi[1] > y0 && lo[1] < y1
}

/// VRChat's Quick Menu's panel in its plane's units (y down: left, top, right, foot), as Orbiters lays its parts round it: where a click is taken
/// as one on it ([`laser_on_quick_menu`]). Its buttons are not told apart (batch 1208 re-check asked for the Respawn button's own rectangle): the
/// plane was matched to VRChat's menu by eye, which leaves its depth free, and in the sandbox VRChat's laser pressed a button or two away from
/// where this plane put it (aimed at Avatars it pressed Shop: `qm_buttons`); Respawn's own spot is not in these numbers at all.
pub const QM_PANEL: [f32; 4] = [-352.0, -262.0, 352.0, 262.0];
/// Around [`QM_PANEL`] a click still counts as on it: about two of its buttons (the miss measured in the sandbox).
pub const QM_PANEL_MARGIN: f32 = 120.0;
/// A click farther than this along the laser is not on the Quick Menu (held at arm's length).
pub(super) const QM_LASER_REACH_M: f32 = 2.0;

/// Whether `laser` (VRChat's, [`space::vrchat_touch_laser`]: its origin and its −Z) meets the Quick Menu's panel on `menu`, margin included.
pub fn laser_on_quick_menu(menu: &Plane, laser: &Matrix34) -> bool {
    let Some(at) = laser_at(menu, laser) else { return false };
    let [x0, y0, x1, y1] = QM_PANEL;
    (x0 - QM_PANEL_MARGIN..=x1 + QM_PANEL_MARGIN).contains(&at[0]) && (y0 - QM_PANEL_MARGIN..=y1 + QM_PANEL_MARGIN).contains(&at[1])
}

/// Where `laser` meets the plane of a menu, in its units (y down), at most [`QM_LASER_REACH_M`] away.
pub(super) fn laser_at(menu: &Plane, laser: &Matrix34) -> Option<[f32; 2]> {
    let (origin, direction) = space::ray(laser);
    let back = space::inverse(&menu.frame);
    let (o, d) = (space::apply(&back, origin), space::rotate(&back, direction));
    if d[2].abs() < 1e-4 {
        return None;
    }
    let t = -o[2] / d[2];
    if !(0.0..=QM_LASER_REACH_M).contains(&t) {
        return None;
    }
    let hit = space::add(o, space::scale(d, t));
    Some([hit[0] / menu.unit, -hit[1] / menu.unit])
}

/// Whether the click VRChat just got from the hand that is not `hand` had its laser on its Quick Menu's panel, as that menu lies on `hand` now.
pub(super) fn click_on_quick_menu(cx: &Cx<'_, '_>, hand: usize, tune: &Tune) -> bool {
    let mut poses = [Pose::default(); MAX_DEVICES];
    cx.steamvr.predicted_poses(Universe::Standing, 0.0, &mut poses);
    let pose = |h: usize| {
        let role = if h == 0 { ControllerRole::LeftHand } else { ControllerRole::RightHand };
        cx.steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid).map(|d| poses[d as usize].device_to_absolute)
    };
    let (Some(grip), Some(pointer)) = (pose(hand), pose(1 - hand)) else { return false };
    let plane = quick_menu_plane(&grip, hand, tune, cx.snap.settings.orbit.vr_size);
    laser_on_quick_menu(&plane, &space::vrchat_touch_laser(&pointer))
}

/// Where VRChat's laser from the hand that is not `hand` meets its Quick Menu, as that stands on `hand` now ([`ghost::plane`]). `None` too for a controller
/// whose laser in VRChat is not known.
pub(super) fn vrchat_laser_on_menu(cx: &Cx<'_, '_>, hand: usize) -> Option<[f32; 2]> {
    let mut poses = [Pose::default(); MAX_DEVICES];
    cx.steamvr.predicted_poses(Universe::Standing, 0.0, &mut poses);
    let device = |h: usize| {
        let role = if h == 0 { ControllerRole::LeftHand } else { ControllerRole::RightHand };
        cx.steamvr.controller_index(role).filter(|&d| (d as usize) < MAX_DEVICES && poses[d as usize].pose_is_valid)
    };
    let (holds, points) = (device(hand)?, device(1 - hand)?);
    if !cx.actions.follows_vrchat(cx.steamvr, 1 - hand, points) || !cx.actions.follows_vrchat(cx.steamvr, hand, holds) {
        return None;
    }
    laser_at(&ghost::plane(&poses[holds as usize].device_to_absolute, hand), &space::vrchat_touch_laser(&poses[points as usize].device_to_absolute))
}

/// The Quick Menu and every part of ours round it, either hand's wing or the strip, in its units (y down): left, top, right, foot.
pub(super) fn quick_menu_area() -> [f32; 4] {
    static AREA: std::sync::OnceLock<[f32; 4]> = std::sync::OnceLock::new();
    *AREA.get_or_init(|| {
        let [x0, y0, x1, y1] = QM_PANEL;
        let menu = egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
        let all = quick_menu_places(0)
            .into_iter()
            .chain(quick_menu_places(1))
            .chain(strip_places())
            .filter(|p| !matches!(p.zone, Zone::Takeover | Zone::SheetBack | Zone::SheetPeek | Zone::SheetCorner))
            .fold(menu, |area, p| area.union(p.rect));
        [all.min.x, all.min.y, all.max.x, all.max.y]
    })
}

/// The camera's parts with a SteamVR slot that are not up: they give it back.
pub(super) fn camera_parts_to_give_back(handles: &HashMap<Zone, vr::OverlayHandle>, up: &[Zone]) -> Vec<Zone> {
    handles.keys().filter(|z| Zone::CAMERA.contains(z) && !up.contains(z)).copied().collect()
}

/// [`camera_parts_to_give_back`], and the wheel's parts not up as well when no hand's ring may show (Settings' Left/Right hand ring, batch 1210).
pub(super) fn parts_to_give_back(handles: &HashMap<Zone, vr::OverlayHandle>, up: &[Zone], rings_off: bool) -> Vec<Zone> {
    let mut back = camera_parts_to_give_back(handles, up);
    if rings_off {
        back.extend(handles.keys().filter(|z| z.menu() == Around::Wheel && !up.contains(z)).copied());
    }
    back
}

/// "Menu should be off" and "Wrong menu showing" with N4N0's own menu up mean that one: it goes (batch 1235: in nine reports of 2026-12-23 it was what
/// showed unasked, and stayed after the press; "Wrong menu showing" turned the Quick Menu's parts into a ring over nothing instead). True when it went.
pub(super) fn own_menu_said_off(kind: crate::mismatch::Kind, own: &mut crate::overlay::orbit::standalone::Standalone) -> bool {
    let off = matches!(kind, crate::mismatch::Kind::MenuShouldBeOff | crate::mismatch::Kind::WrongMenu) && own.is_open();
    if off {
        own.close();
    }
    off
}

/// Which of our menus shows this turn, from what VRChat is taken to show (`open`). Settings' Left/Right hand ring (batch 1210) only
/// hide our ring on that hand: VRChat's Action Menu, and how its menu button is read and followed ([`MenuButtons`]), stay exactly as they were,
/// so the other hand's ring and the Quick Menu's parts are decided as before.
pub(crate) fn menu_to_show(open: Open, standalone: bool, settings: &orbiters_core::settings::OrbitSettings, camera_available: bool) -> Option<Around> {
    match open {
        _ if standalone => Some(Around::QuickMenu),
        Open::QuickMenu(_) if settings.around_quick_menu() => Some(Around::QuickMenu),
        Open::Wheel(hand) if settings.wheel_on_hand(hand) => Some(Around::Wheel),
        Open::Closed if camera_available => Some(Around::Camera),
        _ => None,
    }
}

/// A zone over the camera's top edge, in that edge's units ([`camera_top_plane`]).
pub fn on_camera_top(mut placed: Placed) -> Placed {
    placed.rect = placed.rect.translate(egui::vec2(0.0, zones::CAMERA_HALF[1]));
    placed
}

/// The wheel on the hand that opened it, turning with it as VRChat's does.
pub fn wheel_plane(grip: &Matrix34, hand: usize, tune: &Tune, size: f32) -> Plane {
    Plane { frame: space::compose(grip, &tune.wheel(hand)), unit: tune.wheel_radius * size / 100.0 }
}

/// The Quick Menu on the hand that opened it, the same way.
pub fn quick_menu_plane(grip: &Matrix34, hand: usize, tune: &Tune, size: f32) -> Plane {
    Plane { frame: space::compose(grip, &tune.quick_menu(hand)), unit: tune.qm_unit * size }
}

/// A sheet with no menu of VRChat's under it: before the eyes, where it opened.
pub fn sheet_plane(head: &Matrix34, size: f32) -> Plane {
    Plane { frame: space::before_eyes(head, SHEET_DISTANCE_M, SHEET_BELOW_M), unit: SHEET_UNIT_M * size }
}

/// One hand's laser on the panels: which, where in its units and its hit. The nearest wins, the wheel's bite is not on them.
/// A part as a pointer finds it.
pub(super) fn seen_at(quad: Quad, place: &Placing, shown: bool) -> Quad {
    let transform = match place {
        Placing::Room => quad.transform,
        Placing::At(at) => *at,
    };
    if shown {
        Quad { transform, ..quad }
    } else {
        Quad { transform, width: 0.0, height: 0.0 }
    }
}

/// The cluster's button that came up to meet the laser, as a laser finds it: where it lies unraised (batch 1235, the sandbox). A laser that
/// comes flat over the camera (VRChat's Touch laser from a hand no higher than it) meets a button 8 mm higher up to 8 cm further back: a small one
/// lost the laser as soon as it rose, and a large one, once raised, took it from the small one behind it. So a button is hit where it was aimed at.
pub(super) fn unraised(seen: Quad, laid: &Quad) -> Quad {
    let Some(out) = space::unit(space::axis(&laid.transform, 2)) else { return seen };
    let raised = space::dot(space::sub(space::position(&seen.transform), space::position(&laid.transform)), out).clamp(0.0, LIFT_M);
    let mut quad = seen;
    for (row, v) in quad.transform.m.iter_mut().zip(space::scale(out, raised)) {
        row[3] -= v;
    }
    quad
}

/// Hits nearer than this to each other are on one plane.
pub(super) const SAME_PLANE_M: f32 = 0.0005;

pub(super) fn laser_on(quads: &[(Quad, Placed)], origin: V3, direction: V3, include: impl Fn(usize, Zone, [f32; 2]) -> bool) -> Option<(usize, [f32; 2], space::Hit)> {
    let mut best: Option<(usize, [f32; 2], space::Hit)> = None;
    for (i, (quad, placed)) in quads.iter().enumerate() {
        if quad.width <= 0. || quad.height <= 0. { continue; }
        let Some(hit) = quad.hit(origin, direction, 0.0) else { continue };
        if !include(i, placed.zone, hit.uv) { continue; }
        let at = placed.rect.min + egui::vec2(hit.uv[0], hit.uv[1]) * placed.rect.size();
        // In one plane the later is in front (the page is the last part, over its back): a tie is not decided by rounding.
        if placed.contains(at) && best.is_none_or(|(_, _, b)| hit.distance < b.distance + SAME_PLANE_M) {
            best = Some((i, hit.uv, hit));
        }
    }
    best
}

/// Use this frame's painted faces for both highlighting and dispatch. Choose the front
/// fill on overlapping faces. For a ray grazing a band, compare angles at its origin
/// (squared sine avoids the loss of precision of acos close to zero).
pub(super) fn cluster_pick(quads: &[(Quad, Placed)], panels: &[&crate::overlay::orbit::Panel], origin: V3, direction: V3, held: Option<(Zone, crate::overlay::orbit::Action)>) -> Option<((usize, [f32; 2], space::Hit), (Zone, crate::overlay::orbit::Action))> {
    use crate::overlay::orbit::panels::camera_cluster::{face_pick, target};
    let mut best = None;
    for (i, ((q, placed), p)) in quads.iter().zip(panels).enumerate() {
        if !placed.zone.in_camera_cluster() || q.width <= 0.0 || q.height <= 0.0 { continue; }
        let Some(hit) = q.plane_hit(origin, direction) else { continue };
        let at = egui::pos2(hit.uv[0] * p.logical.x, hit.uv[1] * p.logical.y);
        let lit = held.filter(|(zone, _)| *zone == placed.zone).map(|(_, action)| action);
        let score = |c: Pos2| {
            let delta = space::rotate(&q.transform, [(c.x-at.x)*q.width/p.logical.x, (at.y-c.y)*q.height/p.logical.y, 0.]);
            let from_eye = space::add(space::sub(hit.point, origin), delta);
            let across = space::cross(delta, direction);
            space::dot(across, across) / space::dot(from_eye, from_eye).max(1e-12)
        };
        let painted_name = || {
            // The name beneath a round button is pressable wherever its submitted
            // texture has ink. Transparent corners of the label row pass through.
            let [item] = p.items.as_slice() else { return None };
            if !matches!(item.look, crate::overlay::orbit::panels::Look::CameraOrb(_)) || !p.painted || !item.rect.contains(at) { return None; }
            let (c, radius) = target(item)?;
            if at.y < c.y + radius { return None; }
            let [w, h] = p.px;
            let (x, y) = ((hit.uv[0] * w as f32) as usize, (hit.uv[1] * h as f32) as usize);
            if x >= w as usize || y >= h as usize { return None; }
            p.pixels().get((y * w as usize + x) * 4 + 3).filter(|&&alpha| alpha > 0).map(|_| (0, 0))
        };
        let Some((k, tier)) = face_pick(placed.zone, &p.items, p.logical, at, lit, score).or_else(painted_name) else { continue };
        let key = (tier, hit.distance, lit != Some(p.items[k].action));
        if best.as_ref().is_none_or(|(prior, _)| key < *prior) {
            let (c, _) = target(&p.items[k])?;
            best = Some((key, ((i, [c.x/p.logical.x, c.y/p.logical.y], hit), (placed.zone, p.items[k].action))));
        }
    }
    best.map(|(_, hit)| hit)
}

/// Shared-plane reference for the grazing-angle regression.
#[cfg(test)]
pub(super) fn cluster_flat(parts: impl Iterator<Item = Matrix34>) -> Option<(V3, f32)> {
    let mut facing: Option<V3> = None;
    let (mut sum, mut n) = (0.0f32, 0usize);
    for at in parts {
        let f = *facing.get_or_insert_with(|| space::axis(&at, 2));
        sum += space::dot(space::position(&at), f);
        n += 1;
    }
    let facing = space::unit(facing?)?;
    Some((facing, sum / n as f32))
}

/// Where a laser meets a cluster part read on the cluster's one plane ([`cluster_flat`]): the point on that plane, taken square onto the part (its
/// spring's depth left out), and the beam's end back on the part's own face. A part turned away from the plane (over 18 degrees) is read on its own.
#[cfg(test)]
pub(super) fn flat_hit(quad: &Quad, flat: Option<(V3, f32)>, origin: V3, direction: V3) -> Option<space::Hit> {
    let Some((facing, depth)) = flat.filter(|(facing, _)| space::dot(space::unit(space::axis(&quad.transform, 2)).unwrap_or(*facing), *facing) > 0.95) else {
        return quad.plane_hit(origin, direction);
    };
    let shift = depth - space::dot(space::position(&quad.transform), facing);
    let mut laid = *quad;
    for (row, v) in space::scale(facing, shift).iter().enumerate() {
        laid.transform.m[row][3] += v;
    }
    let hit = laid.plane_hit(origin, direction)?;
    Some(space::Hit { point: space::sub(hit.point, space::scale(facing, shift)), ..hit })
}

/// How long the picture reader looked at VRChat's camera panel after it opened before the tools showed (Request 18; since batch 1227 they show
/// at once and a measure glides them on). The tools showed once it was measured,
/// at once where an earlier opening measured it, and after this at the latest (the reckoning's own guess): never at a place known wrong for long.
pub const MEASURE_FOR: Duration = Duration::from_millis(2500);
/// How long it is read at most: a measure that comes after the tools showed at the guess still lays them right, lying or held (batch 1129 J:
/// Enzo takes the camera about a second after it opens).
pub const LOOK_FOR: Duration = Duration::from_secs(8);
/// Since batch 1227 the tools no longer wait (they show from the first frame and a reading glides them on): how long an opening reads
/// N4N0's marks for its first placing. Before, with N4N0's camera marks on the avatar worn, how long the tools waited at an opening for the marks to place them on VRChat's panel before they
/// show where the opening's fit lays them (batch 1213, the owner: "when spawning the camera the overlay position is a bit off right out of the
/// gate"): his nightly.48 openings laid them 17 to 35 mm and about 5° off, which only a reading of the marks put right. A reading takes about
/// 0.15 to 0.6 s from the marks being asked for (his presses: 146 to 563 ms).
pub const SPAWN_MARKS_FOR: Duration = Duration::from_millis(1200);

/// A handheld photo uses the same camera mode as the preview. Stop requesting marks
/// on the free trigger's initial travel, before the click. The camera's timer may be
/// running, so releasing it must not relight the marks: they may show again once VRChat's log says the picture was
/// taken ([`AFTER_PICTURE`]), or once no timer can still be running ([`NO_PICTURE`]: the click took none). Before batch 1233 they stayed
/// off until the camera was opened again or Reposition pressed ("After taking a pic, the calibration dots disappears").
#[derive(Default)]
pub(super) struct Shutter {
    pub(super) latched: bool,
    /// A trigger is clicked in now, and was at the last look at VRChat's pictures.
    clicking: bool,
    clicked_before: bool,
    /// When a trigger was last clicked in, and VRChat's count of pictures as that click began; when a picture came since, and the count then.
    clicked: Option<(Instant, u64)>,
    taken: Option<(Instant, u64)>,
    pub(super) pulling: [bool; 2],
    pub(super) armed: [bool; 2],
}

/// After a picture, how long the marks stay off: another press soon after, and pictures taken in a row, find them off.
pub(super) const AFTER_PICTURE: Duration = Duration::from_millis(1500);
/// After a click that took no picture: past the camera's longest timer (10 s), and its line in the log read.
pub(super) const NO_PICTURE: Duration = Duration::from_secs(13);

impl Shutter {
    /// VRChat's count of pictures taken (`WorldState::pictures_taken`), once a turn after [`Self::observe`].
    pub(super) fn pictures(&mut self, count: u64, now: Instant) {
        if !self.latched {
            (self.clicked, self.taken, self.clicked_before) = (None, None, false);
            return;
        }
        if self.clicked.is_none() || (self.clicking && !self.clicked_before) {
            self.clicked = Some((now, count));
            self.taken = None;
        }
        self.clicked_before = self.clicking;
        let Some((clicked, before)) = self.clicked.as_mut().map(|(at, before)| {
            // The timer starts with the press; held in, it may still be about to.
            if self.clicking {
                *at = now;
            }
            (*at, *before)
        }) else { return };
        if count != self.taken.map_or(before, |(_, n)| n) {
            self.taken = Some((now, count));
        }
        let over = match self.taken {
            Some((at, _)) => now.saturating_duration_since(at) >= AFTER_PICTURE,
            None => now.saturating_duration_since(clicked) >= NO_PICTURE,
        };
        if over && !self.clicking {
            self.latched = false;
            (self.clicked, self.taken) = (None, None);
        }
    }

    pub(super) fn observe(&mut self, pulls: [Option<f32>; 2], down: [Option<bool>; 2]) {
        let mut clicks = [None; 2];
        for h in 0..2 {
            if down[h].is_some() || pulls[h].is_some() {
                // The click that opened the camera can still be down. Keep
                // the marks dark while held, then allow the initial alignment.
                let click = down[h].unwrap_or_else(|| pulls[h].is_some_and(|p| p >= 0.8));
                clicks[h] = Some(click);
                self.pulling[h] = click || pulls[h].is_some_and(|p| p >= 0.1);
                self.latched |= self.armed[h] && click;
                self.armed[h] |= !click;
            }
        }
        if clicks != [None; 2] {
            self.clicking = clicks.contains(&Some(true));
        }
    }

    pub(super) fn quiet(&self) -> bool { self.latched || self.pulling.contains(&true) }
}

/// Rotation about the panel normal, in radians. Keep the chosen quarter turn
/// across the diagonal and when a panel lying flat has no stable vertical.
#[derive(Default)]
pub(super) struct CameraRoll {
    pub(super) target: f32,
    pub(super) angle: f32,
    /// The panel is in a hand (batch 1227 B, D1): a wrist rolling it to and fro does not turn the tools; only a panel held past
    /// [`ROLL_HELD_DEG`] (turned to portrait on purpose) does.
    pub(super) held: bool,
}

/// How far the panel must turn from the tools' upright before they turn a quarter: lying, and held.
pub(super) const ROLL_LYING_DEG: f32 = 52.0;
pub(super) const ROLL_HELD_DEG: f32 = 70.0;

impl CameraRoll {
    pub(super) fn step(&mut self, frame: &Matrix34, dt: f32, instant: bool) -> f32 {
        let [x, y, _, _] = frame.m[1];
        let quarter = std::f32::consts::FRAC_PI_2;
        if x.hypot(y) > 0.2 {
            let error = -x.atan2(y) - self.target;
            let delta = error.sin().atan2(error.cos());
            if delta.abs() > if self.held { ROLL_HELD_DEG } else { ROLL_LYING_DEG }.to_radians() {
                self.target += (delta / quarter).round() * quarter;
            }
        }
        let step = quarter * dt.max(0.0) / 0.14;
        self.angle += if instant { self.target - self.angle } else { (self.target - self.angle).clamp(-step, step) };
        self.angle
    }
}

#[cfg(test)]
mod camera_motion_tests {
    use super::*;
    #[test]
    fn camera_opening_press_allows_alignment_on_release_then_a_new_pull_can_shoot() {
        let mut s = Shutter::default();
        for _ in 0..3 {
            s.observe([Some(1.0), None], [Some(true), None]);
            assert!(s.quiet());
        }
        s.observe([Some(0.0), None], [Some(false), None]);
        assert!(!s.quiet());
        s.observe([Some(0.9), None], [None; 2]);
        s.observe([Some(0.0), None], [None; 2]);
        assert!(s.quiet());
    }

    #[test]
    fn camera_shutter_release_does_not_relight_during_a_timer_or_burst() {
        for h in 0..2 {
            let mut s = Shutter::default();
            let mut pulls = [Some(0.0); 2];
            pulls[h] = Some(0.13);
            s.observe(pulls, [Some(false); 2]);
            assert!(s.quiet());
            s.observe([None; 2], [None; 2]);
            assert!(s.quiet());
            let mut pressed = [Some(false); 2];
            pressed[h] = Some(true);
            s.observe([None; 2], pressed);
            s.observe([Some(0.0); 2], [Some(false); 2]);
            assert!(s.quiet());
            assert!(!Shutter::default().quiet());
        }
    }

    /// Batch 1233, the owner: "After taking a pic, the calibration dots disappears". They stayed off until the camera was opened again. Now they
    /// may show 1.5 s after the last picture; a running timer, a row of pictures and another press keep them off; a click that takes none
    /// lets them back once no timer can be running.
    #[test]
    fn the_marks_may_show_again_once_the_picture_is_taken() {
        for h in 0..2 {
            // (press at, held for, the pictures' times, when the marks may show again), in ms.
            for (what, held, pictures, back) in [
                ("a picture", 120u64, &[40u64][..], 1540u64),
                ("a picture whose line comes a second late", 120, &[1040], 2540),
                ("a picture on the 10 s timer", 120, &[10_400], 11_900),
                ("three in a row", 120, &[40, 900, 1800], 3300),
                ("a click that takes none", 120, &[], 13_110),
                ("held in for two seconds", 2000, &[40], 2000),
            ] {
                let t = Instant::now();
                let mut s = Shutter::default();
                s.observe([Some(0.0); 2], [Some(false); 2]);
                let mut returned = None;
                for ms in (0..15_000).step_by(10) {
                    let mut pulls = [Some(0.0); 2];
                    let mut down = [Some(false); 2];
                    (pulls[h], down[h]) = if ms < held { (Some(1.0), Some(true)) } else { (Some(0.0), Some(false)) };
                    s.observe(pulls, down);
                    s.pictures(7 + pictures.iter().filter(|p| **p <= ms).count() as u64, t + Duration::from_millis(ms));
                    if !s.quiet() {
                        returned = Some(ms);
                        break;
                    }
                }
                let at = returned.unwrap_or_else(|| panic!("{what}: the marks never came back"));
                assert!(at.abs_diff(back) <= 20, "{what}: back at {at} ms, not {back}");
            }
        }
        // Another press before the first is over starts anew: its own picture ends it.
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let mut s = Shutter::default();
        let mut turn = |down: bool, count: u64, at: u64| {
            s.observe([Some(if down { 1.0 } else { 0.0 }), None], [Some(down), None]);
            s.pictures(count, ms(at));
            s.quiet()
        };
        turn(false, 0, 0);
        assert!(turn(true, 0, 10) && turn(false, 1, 100) && turn(true, 1, 1000) && turn(false, 1, 1100));
        assert!(turn(false, 1, 2700), "the second one's timer still runs");
        assert!(turn(false, 2, 6000) && turn(false, 2, 7400) && !turn(false, 2, 7510));
    }

    /// Batch 1218: turned a quarter (portrait, either way, either face), the tools over the camera are laid in a plane whose +Y is the
    /// world's up, and none of them lies on the picture, which is then as tall as it was wide; held level nothing moves. What lies on the
    /// picture (its corners, the markers) keeps the camera's own plane.
    #[test]
    fn camera_tools_turn_upright_and_clear_of_a_portrait_picture() {
        use orbiters_core::settings::CameraToolsOn;
        let [w, h] = zones::CAMERA_HALF;
        let portrait = egui::Rect::from_min_max(egui::pos2(-h, -w), egui::pos2(h, w));
        for roll_deg in [90.0_f32, -90.0] {
            for flipped in [false, true] {
                let (s, c) = roll_deg.to_radians().sin_cos();
                // Rolled by `roll_deg` about its normal, facing +Z or (flipped, VRChat's camera seen from its back) -Z.
                let frame = if flipped {
                    Matrix34 { m: [[-c, -s, 0.0, 0.0], [-s, c, 0.0, 1.2], [0.0, 0.0, -1.0, -0.5]] }
                } else {
                    Matrix34 { m: [[c, -s, 0.0, 0.0], [s, c, 0.0, 1.2], [0.0, 0.0, 1.0, -0.5]] }
                };
                let camera = Plane { frame, unit: 0.0007 };
                let mut roll = CameraRoll::default();
                let correction = roll.step(&camera.frame, 0.0, true);
                let places = camera_places(false, CameraToolsOn::Camera);
                // What lies apart held level lies apart turned: words and buttons move together, over the picture or under it.
                for a in &places {
                    for b in &places {
                        if a.zone != b.zone && turns_upright(a.zone) && turns_upright(b.zone) && !a.rect.intersects(b.rect) {
                            assert!(!camera_rolled(a, &camera, correction).1.rect.intersects(camera_rolled(b, &camera, correction).1.rect), "{:?} meets {:?}", a.zone, b.zone);
                        }
                    }
                }
                for placed in places {
                    let (plane, moved) = camera_rolled(&placed, &camera, correction);
                    if !turns_upright(placed.zone) {
                        assert_eq!((plane, moved), (camera, placed), "{:?} keeps the camera's own plane", placed.zone);
                        continue;
                    }
                    let up = space::axis(&plane.frame, 1);
                    assert!((up[1] - 1.0).abs() < 1e-4, "{:?} {roll_deg} {flipped}: up {up:?}", placed.zone);
                    assert!(!moved.rect.intersects(portrait), "{:?} {roll_deg} {flipped}: {:?} on the portrait picture", placed.zone, moved.rect);
                }
            }
        }
        let level = Plane { frame: Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.2], [0.0, 0.0, 1.0, -0.5]] }, unit: 0.0007 };
        assert_eq!(CameraRoll::default().step(&level.frame, 0.0, true), 0.0);
        for placed in camera_places(true, CameraToolsOn::Camera) {
            assert_eq!(camera_rolled(&placed, &level, 0.0), (level, placed));
        }
    }

    /// Batch 1218's review pictures: the cluster over the camera held level and turned a quarter (portrait), with the "3D" on both 3D
    /// pictures and the Close button, in English and French; the portrait one without the capture kit. Written in `pages::cache_root`, or
    /// in `ORBITERS_CAMERA_SHOTS` when it is set (a work folder, never a real one of the person's).
    #[test]
    fn camera_cluster_upright_review_pictures() {
        use crate::overlay::orbit::panels::{needed, paint, CameraNow, Facts};
        use orbiters_core::settings::CameraToolsOn;
        use orbiters_i18n::{in_language, Language};
        let [w, h] = zones::CAMERA_HALF;
        let out = std::env::var_os("ORBITERS_CAMERA_SHOTS").map(std::path::PathBuf::from).unwrap_or_else(crate::pages::cache_root);
        std::fs::create_dir_all(&out).unwrap();
        let level = Plane { frame: Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] }, unit: 1.0 };
        let kit = Facts { desktop: false, vr_close: true, camera: CameraNow { kit: Some(true), ..Default::default() }, ..Facts::default() };
        let no_kit = Facts { no_kit: true, camera: CameraNow { kit: Some(false), demo: Some(crate::overlay::orbit::panels::DemoSwitch::Offered), ..Default::default() }, ..kit.clone() };
        for (language, tag) in [(Language::En, "en"), (Language::Fr, "fr")] {
            in_language(language, || {
                let (cw, ch) = (1700u32, 1250u32);
                let mut picture = image::RgbaImage::from_pixel(cw, ch, image::Rgba([46, 40, 38, 255]));
                for (left, roll, facts) in [(425.0_f32, 0.0_f32, &kit), (1275.0, -std::f32::consts::FRAC_PI_2, &no_kit)] {
                    let origin = egui::pos2(left, 640.0);
                    let photo = if roll == 0.0 { egui::Rect::from_min_max(egui::pos2(-w, -h), egui::pos2(w, h)) } else { egui::Rect::from_min_max(egui::pos2(-h, -w), egui::pos2(h, w)) };
                    let photo = photo.translate(origin.to_vec2());
                    for y in photo.top() as u32..photo.bottom() as u32 {
                        for x in photo.left() as u32..photo.right() as u32 {
                            picture.put_pixel(x, y, image::Rgba([92, 104, 120, 255]));
                        }
                    }
                    for placed in camera_places(false, CameraToolsOn::Camera).into_iter().filter(|p| p.zone.in_camera_cluster() && needed(p.zone, facts)) {
                        let moved = camera_rolled(&placed, &level, roll).1;
                        let rect = moved.rect.translate(origin.to_vec2());
                        let (pw, ph) = (rect.width().ceil() as u32, rect.height().ceil() as u32);
                        let mut canvas = crate::overlay::Canvas::zoomed(pw, ph, 1.0);
                        let rgba = canvas.paint(0., |painter| paint(painter, placed.zone, rect.size(), facts, None, None)).to_vec();
                        let tile = image::RgbaImage::from_raw(pw, ph, rgba).unwrap();
                        image::imageops::overlay(&mut picture, &tile, rect.left().round() as i64, rect.top().round() as i64);
                    }
                }
                let path = out.join(format!("camera-upright-{tag}.png"));
                picture.save(&path).unwrap();
                println!("{}", path.display());
            });
        }
    }

    #[test]
    fn camera_quarter_turns_keep_upright_across_the_diagonal_and_wrap() {
        let mut roll = CameraRoll::default();
        let mut turn = |deg: f32, dt| {
            let (s, c) = deg.to_radians().sin_cos();
            let frame = Matrix34 { m: [[c, -s, 0., 0.], [s, c, 0., 0.], [0., 0., 1., 0.]] };
            roll.step(&frame, dt, false).to_degrees().round() as i32
        };
        assert_eq!(turn(49., 0.2), 0);
        assert_eq!(turn(55., 0.07), -45);
        assert_eq!(turn(42., 0.1), -90);
        assert_eq!(turn(37., 0.2), 0);
        for (pose, correction) in [(90., -90), (179., -180), (-179., -180), (-90., -270), (0., -360)] {
            assert_eq!(turn(pose, 0.2), correction);
        }
    }
}
