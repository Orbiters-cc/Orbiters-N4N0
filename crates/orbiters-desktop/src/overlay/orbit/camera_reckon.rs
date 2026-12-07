//! Where VRChat's camera panel is, in a headset, without reading any picture (Enzo, 2026-11-13: tracking it by its looks "seems to work
//! pretty shit"; follow it as the Quick Menu and the wheel are followed). VRChat's camera panel lives in SteamVR's tracking space, not in the
//! world: walking and turning with the sticks leave it where it is in the play space (measured in the sandbox, under a millimetre). So what it
//! does can be replayed from what SteamVR already tells us:
//!
//! - **Opening.** It appears by the **left** controller, whichever hand opened the Action Menu, facing the head, its long side level. Its middle
//!   is the left controller's place moved by [`FROM_LEFT_HAND`] in that controller's frame (about where VRChat's hand is) and by [`BESIDE_HAND`]
//!   in the head's turn about the vertical. Fitted on 13 opens with real VRChat (camera4/m1): 1 to 4 mm and under 2 degrees for hands and head
//!   in reach of each other; 24 mm with the head 30 cm away from where the arms reach.
//! - **Grab.** A grip pressed (as VRChat's own binding clicks it: `vrchat_grip`) with VRChat's grab point ([`GRAB_POINT`], beside the
//!   controller, towards the palm) within [`GRAB_REACH_M`] of the panel's box ([`GRAB_BOX`], VRChat's own pickup box) takes it; it then moves rigidly with that controller (measured 2 mm, 2.5 degrees) until that grip is let go, and stays where it
//!   was let go. A grip pressed by the other hand while one holds it, within reach, takes it over (Enzo, 2026-11-16: "if we grab it with hand A,
//!   and while still grabbed we try to grab it with hand B, it should be transferred to hand B"); the first hand's grip, still held, does not take
//!   it back until it is let go and pressed again. Both grips pressed in the same frame: the right hand takes it. Its camera modes do not move it.
//! - **Measured, for the avatar worn** (Request 18). [`FROM_WRIST`] and [`PANEL_WIDTH_M`] were fitted in the sandbox, with its avatar and its
//!   person's height; in Enzo's headset (2026-11-20, his pictures 4 and 6) the tools stood 4 to 7 cm low and 1 to 3 cm in, about a tenth too large:
//!   where the panel opens from VRChat's wrist, and how large it is in the room, change with the avatar's size against the person's. So at each
//!   opening the picture reader looked at the panel lying where it opened; two sightings with both eyes that agree re-laid it and the offset and
//!   width they gave were kept for the next openings (now [`Correcting`] and [`Fits`], below).
//! - **Close.** Its X closes it; VRChat's laser is the one measured on Touch controllers ([`space::vrchat_touch_laser`]). A trigger pressed while
//!   that laser is on the X is seen here ([`Reckon::step`]), with no overlay over VRChat's button, so VRChat gets its click whole.
//! - **Corrected whenever it is seen, held or not** (batch 1129 J). Enzo's headset, 2026-11-29: the tools stood 43 mm under VRChat's panel and
//!   12 mm to its right, at its tilt and size, with the camera held. His log said why: every opening was laid by the sandbox's fit
//!   ("to be measured by the picture"), a hand took the panel about a second later, and the measuring stopped there (it only read a panel lying
//!   where it opened); `camera-panel-fit.json` had never been written. A grab carries the panel rigidly, so the opening's error went with it
//!   whatever way it was held. That error is constant in the panel's own frame however the panel is moved since ([`Reckon::offset_seen`]): any
//!   two sightings that agree, lying or held, now correct it ([`Correcting`]), and the opening they imply is kept for the next openings, per
//!   avatar ([`Fits`]). Where nothing is measured yet, a headset opens by [`HEADSET_NUDGE_M`], measured on his pictures; and the person can
//!   line the tools up by hand ([`Reckon::drag_to`], [`Reckon::resize_to`]), which is kept for the avatar worn.

use orbiters_core::locks::*;
use orbiters_openvr::Matrix34;

use super::super::floating::space;
/// What lays the panel and what was measured of it live in [`crate::camera_fits`], which the window's Settings reads too.
pub use crate::camera_fits::*;
use super::camera_track::{PANEL_SIZE, PANEL_X};

/// From the left controller's pose to the point the panel is laid from, in that controller's frame (metres).
pub const FROM_LEFT_HAND: [f32; 3] = [-0.0055, -0.0135, 0.0979];
/// From that point to the panel's middle, in the head's frame turned only about the vertical (metres): to the right of the hand.
pub const BESIDE_HAND: [f32; 3] = [0.1554, 0.0012, 0.0033];
/// Where a grip takes it: a box in the panel's plane (left, right, bottom, top, metres from its middle, up positive), and how far from it,
/// measured from [`GRAB_POINT`]. The box is VRChat's own: the camera panel's pickup trigger in its scene data is 0.291 x 0.167 m about the
/// picture's middle (read from VRChat's installed files, camera5/re-report.md; its pickup "proximity" says 0.2, which no grab point fits).
pub const GRAB_BOX: [f32; 4] = [-0.1455, 0.1455, -0.0835, 0.0835];
pub const GRAB_REACH_M: f32 = 0.14;
/// VRChat's take of its camera panel as a rule: a point on the pressing hand (`point`, in its controller's frame for the right hand, x turned over
/// for the left) within `reach` of a box about the panel's middle (`centre`, `half` sizes; panel's frame, metres, scaled with the panel).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TakeRule {
    pub point: [f32; 3],
    pub centre: [f32; 3],
    pub half: [f32; 3],
    pub reach: f32,
}

/// A grip taking the panel while it lies. Fitted (batch 1201 G round 3) on 415 presses around a lying panel at random places within 32 cm and
/// random turns of the hand up to 60°: agrees with VRChat on 94.9 % of them (92.0 % on tries left out of the fit), 97.8 % outside a ±3 cm band
/// about the reach. VRChat's own collider is not seen from outside; the rest is the re-sync's ([`Resync`]).
pub const LYING_TAKE: TakeRule = TakeRule { point: [-0.1058, -0.0036, 0.0826], centre: [0.0, 0.0023, -0.0022], half: [0.1455, 0.0835, 0.0233], reach: 0.147 };
/// The other hand's grip taking it over from the hand that holds it, and any grip in the same VRChat frame as the other hand's let-go
/// ([`REPICK_AFTER_LET_GO`]): nearer than a lying take. Fitted on 294 presses around a held panel: 96.3 % (91.2 % left out), 97.3 % outside ±3 cm.
pub const HELD_TAKE: TakeRule = TakeRule { point: [-0.0321, -0.0322, 0.0857], centre: [0.0, -0.0002, -0.0157], half: [0.1455, 0.0835, 0.0436], reach: 0.0676 };

/// Whether `hand`'s grip (its controller at `pose`) takes the panel by `rule`.
pub fn vrchat_takes(rule: &TakeRule, panel: &Matrix34, pose: &Matrix34, hand: usize, scale: f32) -> bool {
    let point = [if hand == 0 { -rule.point[0] } else { rule.point[0] }, rule.point[1], rule.point[2]];
    let at = add(column(pose, 3), turn(pose, point));
    let p = undone(panel);
    let local = add(turn(&p, at), column(&p, 3));
    let out: [f32; 3] = std::array::from_fn(|i| ((local[i] - rule.centre[i] * scale).abs() - rule.half[i] * scale).max(0.0));
    dot(out, out).sqrt() <= rule.reach * scale
}
/// A press by the other hand this soon after the holding hand let go falls in the same VRChat frame as the let-go: VRChat judges it as a takeover
/// of a held panel ([`HELD_TAKE`]), not as a take of a lying one (sandbox 2026-12-02: 119 handovers from 80 ms before to 200 ms after the
/// let-go, the other hand 2.5 cm behind the panel: taken 117 times, the same VRChat frame included, 11 of 12; round 1's "nothing" at 12 ms had
/// that hand where a takeover fails). Our frame is shorter than VRChat's: one of its frames, about.
pub const REPICK_AFTER_LET_GO: std::time::Duration = std::time::Duration::from_millis(30);
/// The same hand pressing again this soon after letting go loses the panel (VRChat saw the let-go, and not yet a new press it takes): sandbox
/// 2026-12-02, 71 re-grips: within one of our frames VRChat never saw the let-go (kept); 10 to 40 ms after, lost 5 of 6; later, kept 58 of 62.
pub const REGRIP_LOST: std::time::Duration = std::time::Duration::from_millis(40);
/// Where VRChat measures a grab from, in the right controller's frame (metres; the left hand's has its x turned over): not the controller's
/// origin. With the controller 11 cm in front, VRChat took the panel with the hand level, not with it tilted 45 degrees down; it took it
/// from 15 cm tilted 45 degrees up and from 17 cm tilted 70 degrees up; turned 45 degrees about the vertical, one way took and the other
/// did not, mirrored between the hands (sandbox 2026-11-14, 24 grips, `testdata_camera/sandbox-2026-11-14/reach.json`). Fitted on those and
/// the 13 grips of 2026-11-13 with VRChat's box: all 37 agree, 14 mm from the nearest; the controller's origin got 8 of the 24 wrong.
pub const GRAB_POINT: [f32; 3] = [-0.07, -0.03, 0.035];
/// Where VRChat's X takes a laser, in the panel's units from its middle (y down): its picture's place [`PANEL_X`] one unit higher. With
/// VRChat's measured laser ([`space::vrchat_touch_laser`]) the 11 aims of 2026-11-13 (camera4 m1 and m4, from 11-12 cm) land 0.0 units from
/// [`PANEL_X`] for the four that closed it straight on, 15.2 above for the one at 67 degrees that closed it too, 14.7 below for 57 degrees and
/// 20 or more for the rest, which did not: the button reaches further up than down.
pub const CLOSE_AT: [f32; 2] = [PANEL_X[0], PANEL_X[1] - 1.0];
/// How near [`CLOSE_AT`] a laser's spot counts as on the X, in the panel's units (the button is about 30 across).
pub const CLOSE_RADIUS: f32 = 15.0;

/// VRChat's own left wrist, as it says over OSC (`/tracking/vrsystem/leftwrist/pose`, sent to Orbiters' port every frame): where its avatar's
/// hand really is. With an avatar whose arm cannot reach the controller, the panel opens by that hand, not by the controller (sandbox r2: 24 cm).
/// Both wrists (left, right), as VRChat said them lately.
static WRISTS: std::sync::Mutex<[Option<(std::time::Instant, [f32; 6])>; 2]> = std::sync::Mutex::new([None; 2]);

/// The controller heard VRChat say where a wrist is (0 left, 1 right): x, y, z (metres) and Euler x, y, z (degrees), in Unity's axes.
pub fn wrist_said(hand: usize, values: [f32; 6]) {
    WRISTS.locked()[hand.min(1)] = Some((std::time::Instant::now(), values));
}

/// VRChat's latest pose of its camera (OSC `/usercamera/Pose`, Unity's axes, in its world), when it came (the shared clock's ns), and its Smooth
/// Movement (None: not known), as the service's state hands them over ([`Resync`]).
static CAMERA_POSE: std::sync::Mutex<Option<(u64, [f32; 6], PoseOptions)>> = std::sync::Mutex::new(None);

/// What VRChat's camera options do to the pose it sends (None: not said): Smooth Movement eases it after the hand; Auto Level (roll or pitch)
/// keeps its turn level while the hand turns (sandbox 2026-12-02: up to 33° off the hand, its place still exactly on it).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PoseOptions {
    pub smooth: Option<bool>,
    pub level: Option<bool>,
}

/// The overlay heard from the service where VRChat's camera is.
pub fn camera_pose_said(pose: Option<[f32; 6]>, at_ns: u64, options: PoseOptions) {
    if let Some(pose) = pose {
        *CAMERA_POSE.locked() = Some((at_ns, pose, options));
    }
}

/// VRChat's camera pose, if one newer than `seen_ns` came.
pub fn camera_pose_since(seen_ns: u64) -> Option<(u64, [f32; 6], PoseOptions)> {
    CAMERA_POSE.locked().filter(|(at, _, _)| *at > seen_ns)
}

/// VRChat's wrist (0 left, 1 right) in SteamVR's standing space, if it said so lately.
pub fn wrist(hand: usize, within: std::time::Duration) -> Option<Matrix34> {
    let (at, values) = WRISTS.locked()[hand.min(1)]?;
    (at.elapsed() <= within).then(|| unity_pose(values))
}

/// VRChat's left wrist, for where the panel opens.
pub fn left_wrist(within: std::time::Duration) -> Option<Matrix34> {
    wrist(0, within)
}

/// A pose as VRChat's OSC gives it (Unity: Y up, Z forward, left-handed; rotation Y then X then Z, degrees) in SteamVR's axes (Z back).
pub fn unity_pose(v: [f32; 6]) -> Matrix34 {
    let (x, y, z) = (v[3].to_radians(), v[4].to_radians(), v[5].to_radians());
    let rx = [[1.0, 0.0, 0.0], [0.0, x.cos(), -x.sin()], [0.0, x.sin(), x.cos()]];
    let ry = [[y.cos(), 0.0, y.sin()], [0.0, 1.0, 0.0], [-y.sin(), 0.0, y.cos()]];
    let rz = [[z.cos(), -z.sin(), 0.0], [z.sin(), z.cos(), 0.0], [0.0, 0.0, 1.0]];
    let mul = |a: [[f32; 3]; 3], b: [[f32; 3]; 3]| -> [[f32; 3]; 3] { std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum())) };
    let r = mul(mul(ry, rx), rz);
    // Z flipped on both sides: S R S.
    let s = |i: usize| if i == 2 { -1.0 } else { 1.0 };
    Matrix34 { m: std::array::from_fn(|i| [r[i][0] * s(i) * s(0), r[i][1] * s(i) * s(1), r[i][2] * s(i) * s(2), v[i] * s(i)]) }
}

fn column(m: &Matrix34, c: usize) -> [f32; 3] {
    [m.m[0][c], m.m[1][c], m.m[2][c]]
}
fn turn(m: &Matrix34, v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| m.m[i][0] * v[0] + m.m[i][1] * v[1] + m.m[i][2] * v[2])
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l > 1e-6).then(|| [a[0] / l, a[1] / l, a[2] / l])
}
fn frame(x: [f32; 3], y: [f32; 3], z: [f32; 3], at: [f32; 3]) -> Matrix34 {
    Matrix34 { m: std::array::from_fn(|i| [x[i], y[i], z[i], at[i]]) }
}
/// `a` then `b`, as frames.
pub fn then(a: &Matrix34, b: &Matrix34) -> Matrix34 {
    Matrix34 { m: std::array::from_fn(|i| { let r = |c: usize| a.m[i][0] * b.m[0][c] + a.m[i][1] * b.m[1][c] + a.m[i][2] * b.m[2][c]; [r(0), r(1), r(2), r(3) + a.m[i][3]] }) }
}
/// What undoes a frame with no scale in it.
pub fn undone(a: &Matrix34) -> Matrix34 {
    let r = |i: usize, c: usize| a.m[c][i];
    Matrix34 { m: std::array::from_fn(|i| [r(i, 0), r(i, 1), r(i, 2), -(r(i, 0) * a.m[0][3] + r(i, 1) * a.m[1][3] + r(i, 2) * a.m[2][3])]) }
}

/// Where the panel appears when the camera opens: from the left controller and the head at that moment. Its frame as camera_track has it: X to
/// its right, Y up, Z towards who looks, at its middle.
pub fn opening(head: &Matrix34, left: &Matrix34) -> Matrix34 {
    let forward = column(head, 2); // the head looks along −Z
    let yaw = f32::atan2(forward[0], forward[2]);
    let (s, c) = yaw.sin_cos();
    let beside = [c * BESIDE_HAND[0] + s * BESIDE_HAND[2], BESIDE_HAND[1], -s * BESIDE_HAND[0] + c * BESIDE_HAND[2]];
    let at = add(add(column(left, 3), turn(left, FROM_LEFT_HAND)), beside);
    facing(at, column(head, 3))
}

/// A correction smaller than this (metres) is left alone: two sightings that agree on so little are the picture's own noise.
pub const CORRECTION_DEADBAND_M: f32 = 0.004;
/// How far from VRChat's panel a world learnt after N4N0's marks measured the copy may say the copy is: the marks' own error and a little.
pub const MEASURED_OFFSET_AT_MOST_M: f32 = 0.02;
/// VRChat's world is learnt only from poses of the copy at this many places, each [`PLACE_APART_M`] from the others: at two still places
/// the fit has two places for seven unknowns and any offset fits them (the sandbox, 2026-12-06: 1.3 mm residual with the copy 25 cm off).
pub const PLACES_AT_LEAST: usize = 3;
pub const PLACE_APART_M: f32 = 0.04;
/// A sighting this soon after a hand took the panel or let it go says nothing of the offset (VRChat's own grab, and the picture's age, are in it).
pub const SETTLE: std::time::Duration = std::time::Duration::from_millis(200);
/// While held, the hand must have moved less than this over the [`STILL_OVER`] before a sighting (metres, degrees): the picture is older than the
/// pose it is compared with by up to its age.
pub const STILL_M: f32 = 0.008;
pub const STILL_DEG: f32 = 3.0;
pub const STILL_OVER: std::time::Duration = std::time::Duration::from_millis(120);
/// How near a scanning corner a press resizes, rather than moves, while lining up (the panel's units).
pub const LINE_UP_CORNER: f32 = 48.0;

/// Where the panel appears, from VRChat's own left wrist: right even when the avatar's arm cannot reach the controller (sandbox: 24 cm off by the
/// controller rule with the head moved back and the hand tilted, 4.4 mm by the wrist).
pub fn opening_by_wrist(head: &Matrix34, wrist: &Matrix34) -> Matrix34 {
    facing(add(column(wrist, 3), turn(wrist, FROM_WRIST)), column(head, 3))
}

/// A panel at `at` turned to face `eye`, its long side level.
pub fn facing(at: [f32; 3], eye: [f32; 3]) -> Matrix34 {
    let z = unit(sub(eye, at)).unwrap_or([0.0, 0.0, 1.0]);
    let x = unit(cross([0.0, 1.0, 0.0], z)).unwrap_or([1.0, 0.0, 0.0]);
    frame(x, cross(z, x), z, at)
}

/// Whether a grip of `hand` (0 left, 1 right) with its controller at `pose` takes the panel, as VRChat decides it.
pub fn within_grab(panel: &Matrix34, pose: &Matrix34, hand: usize) -> bool {
    within_grab_scaled(panel, pose, hand, 1.0)
}

/// [`within_grab`] for a panel `scale` times the sandbox's: its box scales with it.
pub fn within_grab_scaled(panel: &Matrix34, pose: &Matrix34, hand: usize, scale: f32) -> bool {
    within_grab_reach(panel, pose, hand, scale, GRAB_REACH_M)
}

/// [`within_grab_scaled`] within `reach` of the box.
pub fn within_grab_reach(panel: &Matrix34, pose: &Matrix34, hand: usize, scale: f32, reach: f32) -> bool {
    let point = [if hand == 0 { -GRAB_POINT[0] } else { GRAB_POINT[0] }, GRAB_POINT[1], GRAB_POINT[2]];
    within_reach_scaled(panel, add(column(pose, 3), turn(pose, point)), reach, scale)
}


/// Whether a point is within `reach` of the panel's grab box.
pub fn within_reach(panel: &Matrix34, point: [f32; 3], reach: f32) -> bool {
    within_reach_scaled(panel, point, reach, 1.0)
}

fn within_reach_scaled(panel: &Matrix34, point: [f32; 3], reach: f32, scale: f32) -> bool {
    let p = undone(panel);
    let at = add(turn(&p, point), column(&p, 3));
    let out = |v: f32, lo: f32, hi: f32| (lo - v).max(v - hi).max(0.0);
    let d = [out(at[0], GRAB_BOX[0] * scale, GRAB_BOX[1] * scale), out(at[1], GRAB_BOX[2] * scale, GRAB_BOX[3] * scale), at[2]];
    dot(d, d).sqrt() <= reach
}

/// VRChat's laser from a controller (its own pose): where it starts and the way it goes. Measured on Touch controllers; assumed the same on
/// others (VRChat's laser there was not measured).
pub fn laser(hand: &Matrix34) -> ([f32; 3], [f32; 3]) {
    space::ray(&space::vrchat_touch_laser(hand))
}

/// Where a laser lands on the panel, in its units from its middle (y down, as [`PANEL_X`]), if it lands on its front.
pub fn laser_spot(panel: &Matrix34, panel_unit: f32, origin: [f32; 3], along: [f32; 3]) -> Option<[f32; 2]> {
    let p = undone(panel);
    let o = add(turn(&p, origin), column(&p, 3));
    let d = turn(&p, along);
    if d[2] >= -1e-4 || o[2] <= 0.0 {
        return None;
    }
    let t = -o[2] / d[2];
    Some([(o[0] + d[0] * t) / panel_unit, -(o[1] + d[1] * t) / panel_unit])
}

/// How near VRChat's X (its middle, [`CLOSE_AT`]) a laser leaves the click to VRChat alone: our camera tools beside the panel take neither
/// hover nor press from it (Enzo, 2026-11-16, picture D: one pull closed VRChat's camera and pressed our "3D of people" too). 4 cm: the
/// X's own reach (1 cm) and the whole error picture D showed before our laser followed VRChat's, so that even then the click would have been
/// VRChat's alone. Only the corner of the column's top tile nearest the X lies that near (about its inner 16 of 92 units).
pub const BY_THE_X_M: f32 = 0.04;

/// Whether a laser (`origin`, `along`) is within [`BY_THE_X_M`] of VRChat's X on the panel: a click there is VRChat's.
pub fn by_the_close(panel: &Matrix34, panel_unit: f32, origin: [f32; 3], along: [f32; 3]) -> bool {
    laser_spot(panel, panel_unit, origin, along).is_some_and(|s| (s[0] - CLOSE_AT[0]).hypot(s[1] - CLOSE_AT[1]) * panel_unit <= BY_THE_X_M)
}

/// Whether a laser from `hand` is on the panel's X.
pub fn on_close(panel: &Matrix34, panel_unit: f32, hand: &Matrix34) -> bool {
    let (o, d) = laser(hand);
    laser_spot(panel, panel_unit, o, d).is_some_and(|s| (s[0] - CLOSE_AT[0]).hypot(s[1] - CLOSE_AT[1]) <= CLOSE_RADIUS)
}

impl Fit {
    /// What a sighting of the panel where it opened (`seen`, `width_m` measured with both eyes, or the opening a later sighting implies) says of
    /// this fit, from VRChat's wrist at the opening. None when it is too far from anything VRChat does (a misreading).
    #[cfg(test)]
    pub fn from_sighting(wrist: &Matrix34, seen: &Matrix34, width_m: f32) -> Option<Fit> {
        let w = undone(wrist);
        let from_wrist = add(turn(&w, column(seen, 3)), column(&w, 3));
        let off = sub(from_wrist, FROM_WRIST);
        (dot(off, off).sqrt() <= FIT_MOST_OFF_M && (FIT_WIDTHS_M[0]..=FIT_WIDTHS_M[1]).contains(&width_m)).then_some(Fit { from_wrist, width_m, nudge_m: [0.0; 3], by_person: false })
    }

    /// Whether two measures are of the same panel.
    #[cfg(test)]
    pub fn agrees(&self, other: &Fit) -> bool {
        let d = sub(self.from_wrist, other.from_wrist);
        dot(d, d).sqrt() <= FIT_AGREE_M && (self.width_m / other.width_m - 1.0).abs() <= FIT_AGREE_WIDTH
    }

    /// Where the panel opens by this fit: from VRChat's wrist, facing the head, its long side level, then moved by [`Fit::nudge_m`] in its own frame.
    pub fn opening(&self, head: &Matrix34, wrist: &Matrix34) -> Matrix34 {
        then(&facing(add(column(wrist, 3), turn(wrist, self.from_wrist)), column(head, 3)), &moved_by(self.nudge_m))
    }

}

/// A translation by `by` (metres), as a frame.
pub fn moved_by(by: [f32; 3]) -> Matrix34 {
    Matrix34 { m: std::array::from_fn(|i| { let mut r = [0.0; 4]; r[i] = 1.0; r[3] = by[i]; r }) }
}

/// One look of the picture reader at VRChat's panel with both eyes: when the picture was made, where it saw the panel and how wide, and each
/// controller where it was then; and whether the hand holding it was still then ([`STILL_M`]).
#[derive(Clone, Copy, Debug)]
pub struct Sighting {
    pub at: std::time::Instant,
    pub frame: Matrix34,
    pub width_m: f32,
    pub hands: [Option<Matrix34>; 2],
    pub still: bool,
}

/// What one sighting says of the reckoning: how far VRChat's panel is from where the reckoning had it when the picture was made, in the panel's
/// own frame (metres: right, up, towards the eyes), and how wide it is. Constant under whatever moved the panel since it opened, as each grab
/// carries both rigidly: so one measured while held is the same as one measured where it opened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offset {
    pub by: [f32; 3],
    pub width_m: f32,
}

impl Offset {
    fn agrees(&self, other: &Offset) -> bool {
        let d = sub(self.by, other.by);
        dot(d, d).sqrt() <= FIT_AGREE_M && (self.width_m / other.width_m - 1.0).abs() <= FIT_AGREE_WIDTH
    }
    fn mean(&self, other: &Offset) -> Offset {
        Offset { by: std::array::from_fn(|i| (self.by[i] + other.by[i]) / 2.0), width_m: (self.width_m + other.width_m) / 2.0 }
    }
}

/// Sightings turned into corrections: two that agree move the panel by their mean (the picture misreads now and then; a wrong tool is worse
/// than a late one).
#[derive(Clone, Debug, Default)]
pub struct Correcting {
    pending: Vec<Offset>,
    marks_at: Option<std::time::Instant>,
    /// How many corrections were made since the opening.
    pub made: u32,
}

impl Correcting {
    /// Outline sightings are an opening estimate. Once the marks locate this
    /// grip, stale outlines cannot resize or move it. A new grip has a new epoch.
    pub fn located_by_marks(&mut self, grip: Option<std::time::Instant>) {
        self.pending.clear();
        self.marks_at = grip;
    }

    pub fn marks_on(&self, grip: Option<std::time::Instant>) -> bool {
        self.marks_at.is_some() && self.marks_at == grip
    }

    /// A sighting: the correction it completes, if it does; or why it says nothing.
    pub fn sighting(&mut self, reckon: &mut Reckon, seen: &Sighting) -> Result<Option<Offset>, &'static str> {
        if self.marks_on(reckon.changed_at()) {
            return Err("marks already located this grip"); // i18n: not shown (diagnostics)
        }
        self.look(reckon, seen, true)
    }

    /// A sighting over what the person lined up: what two agreeing ones measure, with nothing moved (the person's lining up wins until reset).
    pub fn observe(&mut self, reckon: &mut Reckon, seen: &Sighting) -> Result<Option<Offset>, &'static str> {
        self.look(reckon, seen, false)
    }

    fn look(&mut self, reckon: &mut Reckon, seen: &Sighting, apply: bool) -> Result<Option<Offset>, &'static str> {
        let offset = reckon.offset_seen(seen)?;
        if dot(offset.by, offset.by).sqrt() > FIT_MOST_OFF_M || !(FIT_WIDTHS_M[0]..=FIT_WIDTHS_M[1]).contains(&offset.width_m) {
            return Err("too far from the panel, or not its size: a misreading"); // i18n: not shown (a log's reason)
        }
        let Some(agreed) = self.pending.iter().find(|o| o.agrees(&offset)).map(|o| o.mean(&offset)) else {
            self.pending.push(offset);
            if self.pending.len() > 4 {
                self.pending.remove(0);
            }
            return Ok(None);
        };
        // Each offset was measured against the reckoning before this: they are all stale once it moves.
        self.pending.clear();
        let small = dot(agreed.by, agreed.by).sqrt() < CORRECTION_DEADBAND_M && (agreed.width_m / (reckon.unit() * PANEL_SIZE[0]) - 1.0).abs() < FIT_AGREE_WIDTH;
        if !small && apply {
            reckon.shift(agreed.by, Some(agreed.width_m));
        }
        self.made += 1;
        Ok(Some(agreed))
    }
}

/// What a step says happened.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Happened {
    pub taken: Option<usize>,
    pub let_go: Option<usize>,
    /// The other hand pressed its grip in the frame the holding hand let go, or out of reach: that press does nothing.
    pub ignored: Option<usize>,
    /// It passed from this hand to the other, which pressed its grip within reach while this one held it (`taken` is the other).
    pub passed_from: Option<usize>,
    /// The giver let go, but the receiving edge still awaits a tracked pose.
    pub pending_from: Option<usize>,
    /// This resolution uses the room plane already frozen at the release edge.
    pub from_rest: bool,
    /// A trigger was pressed on its X: VRChat closes its camera panel (in stream mode its camera may stay on, and OSC then says nothing).
    pub closed: bool,
    /// A trigger pressed (hand), and where the laser this assumes for VRChat landed on the panel then, in its units (the X is at [`PANEL_X`]).
    pub pressed: Option<(usize, Option<[f32; 2]>)>,
}

/// VRChat's camera panel as its own rules move it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reckon {
    /// In the room, or in the holding hand's frame while held.
    at: Option<Matrix34>,
    /// Its width against the sandbox's (1 there): VRChat's grab box and X scale with it.
    scale: f32,
    /// A hand took it since it opened.
    taken_since_open: bool,
    held: Option<usize>,
    /// Where it was last shown, in the room.
    last: Option<Matrix34>,
    grips: [bool; 2],
    triggers: [bool; 2],
    closed: bool,
    /// Where it was laid when it opened, and how far it was corrected since, in its own frame: where it really opened is the one moved by the other.
    laid: Option<Matrix34>,
    shifted: [f32; 3],
    /// When a hand last took it or let it go.
    changed: Option<std::time::Instant>,
    /// The fit it was laid by, from VRChat's wrist (none when the controller laid it).
    laid_by: Option<Fit>,
    /// When each hand last let go of it ([`REPICK_AFTER_LET_GO`]).
    let_go_at: [Option<std::time::Instant>; 2],
    /// Receiving edge retained across a tracking gap. A released camera stays in the room.
    pending_receiver: Option<(usize, std::time::Instant)>,
    /// The rules before batch 1201 G (a takeover from [`GRAB_REACH_M`], no same-frame repick), for replays measuring the change.
    #[cfg(test)]
    rules_before: bool,
    /// Tests' own clock ([`Reckon::tick`]).
    #[cfg(test)]
    ticked: Option<std::time::Instant>,
}

impl Reckon {
    /// The camera opened: lay the panel where VRChat does. Nothing until the head and the left controller are tracked.
    /// `wrist`: VRChat's own left wrist when it said it lately ([`left_wrist`]); the controller's pose otherwise.
    pub fn open(&mut self, head: &Matrix34, left: &Matrix34, wrist: Option<&Matrix34>) -> Matrix34 {
        self.open_fitted(head, left, wrist, &Fit::SANDBOX)
    }

    /// [`Reckon::open`] by `fit` (measured for the avatar worn) where VRChat said its wrist.
    pub fn open_fitted(&mut self, head: &Matrix34, left: &Matrix34, wrist: Option<&Matrix34>, fit: &Fit) -> Matrix34 {
        let (panel, scale) = match wrist {
            Some(wrist) => (fit.opening(head, wrist), fit.width_m / PANEL_WIDTH_M),
            None => (opening(head, left), 1.0),
        };
        let laid_by = wrist.map(|_| *fit);
        *self = Self { at: Some(panel), scale, grips: self.grips, triggers: self.triggers, laid: Some(panel), laid_by, ..Self::default() };
        panel
    }

    /// Where the reckoning had the panel when `seen` was made: lying, or in the hand that held it then (the hand's pose then, not now).
    fn then_at(&self, seen: &Sighting) -> Result<Matrix34, &'static str> {
        let at = self.at.ok_or("the panel is not open")?; // i18n: not shown (a log's reason)
        if self.changed.is_some_and(|changed| seen.at < changed + SETTLE) {
            return Err("a hand took it or let it go just before"); // i18n: not shown (a log's reason)
        }
        match self.held {
            None => Ok(at),
            Some(_) if !seen.still => Err("the hand holding it was moving"), // i18n: not shown (a log's reason)
            Some(hand) => seen.hands[hand].map(|pose| then(&pose, &at)).ok_or("the hand holding it was not tracked"), // i18n: not shown (a log's reason)
        }
    }

    /// How far VRChat's panel, as `seen`, is from where this reckoning had it then, in the panel's own frame ([`Offset`]).
    pub fn offset_seen(&self, seen: &Sighting) -> Result<Offset, &'static str> {
        let was = self.then_at(seen)?;
        let by = add(turn(&undone(&was), column(&seen.frame, 3)), column(&undone(&was), 3));
        Ok(Offset { by, width_m: seen.width_m })
    }

    /// Moved by `by` in its own frame (metres), and `width_m` wide if said: lying or held, the same move ([`Offset`]).
    pub fn shift(&mut self, by: [f32; 3], width_m: Option<f32>) {
        let Some(at) = self.at else { return };
        let step = moved_by(by);
        self.at = Some(then(&at, &step));
        self.last = self.last.map(|last| then(&last, &step));
        self.shifted = add(self.shifted, by);
        if let Some(width) = width_m.filter(|w| (FIT_WIDTHS_M[0]..=FIT_WIDTHS_M[1]).contains(w)) {
            self.scale = width / PANEL_WIDTH_M;
        }
    }

    /// Where it really opened, as the corrections since say: what a fit is measured from ([`Fit::from_sighting`]).
    pub fn opening_known(&self) -> Option<Matrix34> {
        self.laid.map(|laid| then(&laid, &moved_by(self.shifted)))
    }

    /// The fit that lays the next openings where this one really was: the one it was laid by, moved by the corrections since in the panel's own
    /// frame (Enzo's two pictures, of two openings, had VRChat's panel at the same place in that frame within 6 mm) and as wide as it is now.
    /// None when the controller laid it (VRChat said nothing of its wrist).
    pub fn fit_now(&self) -> Option<Fit> {
        self.laid_by.map(|fit| Fit { nudge_m: add(fit.nudge_m, self.shifted), width_m: self.width_m(), by_person: false, ..fit }).filter(Fit::sound)
    }

    /// Laid again as if it had opened at `opening` by `fit` (the person reset their lining up): moved, held or lying, by what separates that
    /// opening from the one it has now, in its own frame; its turn kept.
    pub fn relay(&mut self, opening: Matrix34, fit: Fit) {
        let Some(known) = self.opening_known() else { return };
        let back = undone(&known);
        let by = add(turn(&back, column(&opening, 3)), column(&back, 3));
        self.shift(by, Some(fit.width_m));
        self.laid = Some(then(&known, &moved_by(by)));
        self.shifted = [0.0; 3];
        self.laid_by = Some(fit);
    }

    /// The panel's width in the room now (metres).
    pub fn width_m(&self) -> f32 {
        PANEL_WIDTH_M * self.scale()
    }

    /// Lining up by hand: the point of the panel at `grabbed` (its units from its middle, y down) moved to where `room` says it now is (a laser's
    /// spot on its plane, the same units), the panel's turn kept.
    pub fn drag_to(&mut self, grabbed: [f32; 2], now: [f32; 2]) {
        let unit = self.unit();
        self.shift([(now[0] - grabbed[0]) * unit, -(now[1] - grabbed[1]) * unit, 0.0], None);
    }

    /// Lining up by hand: the panel made larger or smaller about the corner `fixed` (units from its middle, y down) so that the point it had at
    /// `grabbed` comes to `now` along the line between them (its shape kept). By at most a tenth a frame, and never outside VRChat's sizes.
    pub fn resize_to(&mut self, fixed: [f32; 2], grabbed: [f32; 2], now: [f32; 2]) {
        let (g, n) = ([grabbed[0] - fixed[0], grabbed[1] - fixed[1]], [now[0] - fixed[0], now[1] - fixed[1]]);
        let length = g[0] * g[0] + g[1] * g[1];
        if length < 1.0 {
            return;
        }
        let width = self.width_m();
        let factor = ((n[0] * g[0] + n[1] * g[1]) / length).clamp(0.9, 1.1).clamp((FIT_WIDTHS_M[0] / width).min(1.0), (FIT_WIDTHS_M[1] / width).max(1.0));
        let unit = self.unit();
        // The fixed corner stays: the middle goes towards it by (1 - factor) of the way.
        self.shift([fixed[0] * unit * (1.0 - factor), -fixed[1] * unit * (1.0 - factor), 0.0], Some(width * factor));
    }

    /// Where it lies in the room, while no hand has it.
    pub fn lying(&self) -> Option<Matrix34> {
        self.at.filter(|_| self.held.is_none())
    }

    /// When it was last put, taken or let go (the holder's tilt check reads only VRChat's poses after it).
    pub fn changed_at(&self) -> Option<std::time::Instant> {
        self.changed
    }

    /// Whether a hand took it since it opened.
    pub fn taken_since_open(&self) -> bool {
        self.taken_since_open
    }

    /// One of its units in metres (its picture is [`PANEL_SIZE`] units across).
    pub fn unit(&self) -> f32 {
        PANEL_WIDTH_M * self.scale() / PANEL_SIZE[0]
    }

    fn scale(&self) -> f32 {
        if self.scale > 0.0 { self.scale } else { 1.0 }
    }
    pub fn opened(&self) -> bool {
        self.at.is_some() || self.closed
    }
    pub fn clear(&mut self) {
        *self = Self { grips: self.grips, triggers: self.triggers, ..Self::default() };
    }
    pub fn waiting_on_receiver(&self) -> bool {
        self.held.is_none() && self.pending_receiver.is_some()
    }

    pub fn held_hand(&self) -> Option<usize> {
        self.held
    }
    /// Its X was pressed: hidden until the camera opens again.
    #[cfg(test)]
    pub fn closed(&self) -> bool {
        self.closed
    }

    #[cfg(test)]
    pub fn step(&mut self, hands: [Option<Matrix34>; 2], grips: [bool; 2], triggers: [bool; 2]) -> (Option<Matrix34>, Happened) {
        self.step_at(std::time::Instant::now(), hands, grips, triggers)
    }

    /// Replay without a ride correction: its shown plane is the room frame.
    #[cfg(test)]
    pub fn step_at(&mut self, now: std::time::Instant, hands: [Option<Matrix34>; 2], grips: [bool; 2], triggers: [bool; 2]) -> (Option<Matrix34>, Happened) {
        let (room, mut event) = self.step_grips(now, hands, grips);
        self.press_on(room, hands, triggers, &mut event);
        (room.filter(|_| !event.closed), event)
    }

    pub fn step_grips(&mut self, now: std::time::Instant, hands: [Option<Matrix34>; 2], grips: [bool; 2]) -> (Option<Matrix34>, Happened) {
        let mut happened = Happened::default();
        let mut was_grips = self.grips;
        let mut receiving = None;
        if let Some((hand, since)) = self.pending_receiver {
            if !grips[hand] || now.saturating_duration_since(since) > std::time::Duration::from_millis(300) {
                self.pending_receiver = None;
                if self.held.is_none() {
                    happened.let_go = Some(1 - hand);
                    happened.from_rest = true;
                }
                super::super::vr_log::line("camera pass: receiving edge expired or released while tracking was missing"); // i18n: not shown (diagnostics)
            } else if hands[hand].is_some() {
                receiving = Some(hand);
                was_grips[hand] = false;
                self.pending_receiver = None;
            }
        }
        self.grips = grips;
        let Some(at) = self.at else { return (None, happened) };
        let mut room = match self.held {
            Some(hand) => match hands[hand] {
                Some(pose) => then(&pose, &at),
                // Out of tracking for a moment: where it last was, still held. The grips' edges wait until it is seen again (Astra, round 4: the
                // other hand's press of a pass made while the holder was hidden was used up here, and never taken).
                None => {
                    self.grips = was_grips;
                    return (self.last, happened);
                }
            },
            None => at,
        };
        if let Some(hand) = self.held {
            let other = 1 - hand;
            let pressed = grips[other] && !was_grips[other];
            if pressed && hands[other].is_none() && !self.rules_before() {
                self.pending_receiver = Some((other, now));
                super::super::vr_log::line("camera pass: waiting for the receiving controller pose to check reach"); // i18n: not shown (diagnostics)
            }
            // Pressed in the very poll the holder let go: the same VRChat frame, judged as a takeover of the held panel as a press a little later
            // is ([`REPICK_AFTER_LET_GO`]; sandbox 2026-12-02, 11 of 12 in the same frame taken from within its reach). Astra, round 4: the press
            // was dropped as "nothing", and an ordinary handoff left the copy lying. Out of the takeover's reach (or under the rules before),
            // it lies there (sandbox 2026-11-16: VRChat left it lying).
            let receiver = (!grips[hand] && pressed && !self.rules_before()).then(|| hands[other].filter(|pose| vrchat_takes(&HELD_TAKE, &room, pose, other, self.scale()))).flatten();
            if let Some(pose) = receiver {
                self.held = Some(other);
                self.at = Some(then(&undone(&pose), &room));
                happened.taken = Some(other);
                happened.passed_from = Some(hand);
            } else if !grips[hand] {
                self.held = None;
                self.at = Some(room);
                self.let_go_at[hand] = Some(now);
                if self.pending_receiver.is_some() {
                    happened.pending_from = Some(hand);
                } else {
                    happened.let_go = Some(hand);
                }
                if pressed && self.pending_receiver.is_none() {
                    happened.ignored = Some(other);
                }
            } else if pressed && self.pending_receiver.is_none() {
                // The other hand takes it over while this one still holds it (Enzo, 2026-11-16, in his headset), from nearer than a lying panel is
                // taken ([`HELD_TAKE`], measured 2026-12-02). This hand's grip, still held, is no new press: it gets it back only by letting go and
                // pressing again. Out of that reach, the press does nothing.
                match hands[other].filter(|pose| if self.rules_before() { within_grab_scaled(&room, pose, other, self.scale()) } else { vrchat_takes(&HELD_TAKE, &room, pose, other, self.scale()) }) {
                    Some(pose) => {
                        self.held = Some(other);
                        self.at = Some(then(&undone(&pose), &room));
                        happened.taken = Some(other);
                        happened.passed_from = Some(hand);
                    }
                    None => happened.ignored = Some(other),
                }
            }
        } else {
            // Both grips pressed in the same frame: VRChat gives it to the right hand, wherever the hands are (sandbox 2026-11-16, 10 of 11
            // tries, the left 0 to 12 cm nearer its middle). Ours gave it to the left: VRChat's panel then went with one hand and the tools
            // with the other, and stayed so until the camera was reopened (Enzo: "on our camera overlay it does grab the overlay").
            for hand in [1, 0] {
                if grips[hand] && !was_grips[hand] {
                    // The same hand pressing again right after letting go: VRChat lost it (see [`REGRIP_LOST`]).
                    if !self.rules_before() && self.let_go_at[hand].is_some_and(|at| now.saturating_duration_since(at) < REGRIP_LOST) {
                        happened.ignored = Some(hand);
                        continue;
                    }
                    // The other hand let go of it just now, in the same VRChat frame as this press: judged as a takeover of a held panel.
                    let same_frame = receiving == Some(hand) || self.let_go_at[1 - hand].is_some_and(|at| now.saturating_duration_since(at) < self.repick());
                    if same_frame && self.rules_before() {
                        happened.ignored = Some(hand);
                        continue;
                    }
                    let reaches = |pose: &Matrix34| if self.rules_before() { within_grab_scaled(&room, pose, hand, self.scale()) } else { vrchat_takes(if same_frame { &HELD_TAKE } else { &LYING_TAKE }, &room, pose, hand, self.scale()) };
                    if let Some(pose) = hands[hand].filter(|pose| reaches(pose)) {
                        self.taken_since_open = true;
                        self.held = Some(hand);
                        self.at = Some(then(&undone(&pose), &room));
                        happened.taken = Some(hand);
                        if receiving == Some(hand) {
                            happened.passed_from = Some(1 - hand);
                            happened.from_rest = true;
                        }
                        break;
                    } else if receiving == Some(hand) {
                        happened.let_go = Some(1 - hand);
                        happened.ignored = Some(hand);
                        happened.from_rest = true;
                    }
                }
            }
        }
        room = match (self.held, self.at) {
            (Some(hand), Some(at)) => hands[hand].map_or(room, |pose| then(&pose, &at)),
            (_, Some(at)) => at,
            _ => room,
        };
        if happened.taken.is_some() || happened.let_go.is_some() {
            self.changed = Some(now);
        }
        self.last = Some(room);
        (Some(room), happened)
    }

    /// Consume trigger edges only after every correction and ease has produced
    /// the very plane whose quads will be submitted this turn.
    pub fn press_on(&mut self, shown: Option<Matrix34>, hands: [Option<Matrix34>; 2], triggers: [bool; 2], happened: &mut Happened) {
        let was_triggers = std::mem::replace(&mut self.triggers, triggers);
        let Some(room) = shown else { return };
        let unit = self.unit();
        for hand in 0..2 {
            if triggers[hand] && !was_triggers[hand] && self.held != Some(hand) {
                if let Some(pose) = hands[hand] {
                    let (o, d) = laser(&pose);
                    happened.pressed = Some((hand, laser_spot(&room, unit, o, d)));
                    happened.closed |= on_close(&room, unit, &pose);
                }
            }
        }
        if happened.closed {
            *self = Self { grips: self.grips, triggers, closed: true, ..Self::default() };
        }
    }

}

impl Reckon {
    /// Put where VRChat's own camera says it is ([`Resync`]): held by `held` (whose pose then is `hand`), or lying, with its middle at `panel` in
    /// the room. A correction of who holds it and where, not of where it opens: nothing of it is kept for the avatar.
    pub fn put(&mut self, held: Option<usize>, panel: Matrix34, hand: Option<Matrix34>) {
        if self.at.is_none() {
            return;
        }
        match (held, hand) {
            (Some(h), Some(pose)) => {
                self.held = Some(h);
                self.at = Some(then(&undone(&pose), &panel));
                self.taken_since_open = true;
            }
            _ => {
                self.held = None;
                self.at = Some(panel);
            }
        }
        self.last = Some(panel);
        self.changed = Some(std::time::Instant::now());
    }

    fn rules_before(&self) -> bool {
        #[cfg(test)]
        if self.rules_before {
            return true;
        }
        false
    }

    fn repick(&self) -> std::time::Duration {
        #[cfg(test)]
        if self.rules_before {
            return std::time::Duration::ZERO;
        }
        REPICK_AFTER_LET_GO
    }

    /// Where it is now in the room with the hands as they are (after a [`Reckon::put`]).
    pub fn where_now(&self, hands: [Option<Matrix34>; 2]) -> Option<Matrix34> {
        match (self.held, self.at) {
            (Some(h), Some(at)) => hands[h].map(|pose| then(&pose, &at)).or(self.last),
            (Some(_), None) => None,
            (None, at) => at,
        }
    }

    /// `share` of the way to `panel` (its middle; its turn kept): an agreeing measurement, closer than [`RESYNC_M`].
    fn nudge(&mut self, panel: &Matrix34, hand: Option<Matrix34>, share: f32, turn_too: bool) {
        let Some(at) = self.at else { return };
        let target = match (self.held, hand) {
            (Some(_), Some(pose)) => then(&undone(&pose), panel),
            (Some(_), None) => return,
            (None, _) => *panel,
        };
        let mut moved = at;
        for i in 0..3 {
            moved.m[i][3] += share * (target.m[i][3] - at.m[i][3]);
            // Its turn too when VRChat's pose carries it (no Auto Level) and the hand is slow enough for the whole of it (batch 1207: a take a
            // frame apart leaves the copy up to 4° turned on the hand, which the places alone never corrected).
            if turn_too && share >= 1.0 {
                for j in 0..3 {
                    moved.m[i][j] = target.m[i][j];
                }
            }
        }
        self.at = Some(moved);
    }
}

/// VRChat's camera pose (OSC `/usercamera/Pose`) arrives this long after the frame whose hands placed it (sandbox 2026-12-01: the best of
/// 0-80 ms over 6 000 poses, 2.7 mm RMS against the hands; its frame time jitters about that by a frame).
pub const OSC_POSE_LATE: std::time::Duration = std::time::Duration::from_millis(30);
/// Farther than this (and the hands' speed times [`RESYNC_PER_SPEED_S`]) from where VRChat's own pose puts its panel, twice running, the copy
/// is put there ([`Resync`]).
pub const RESYNC_M: f32 = 0.015;
pub const RESYNC_DEG: f32 = 3.0;
pub const RESYNC_PER_SPEED_S: f32 = 0.03;
/// Nothing learnt from VRChat's pose this soon after a take, a let-go or a correction (which of the two frames saw it is not known).
pub const RESYNC_QUIET: std::time::Duration = std::time::Duration::from_millis(200);
/// VRChat sends its camera's pose only when it moves: ours carried this far by a hand with nothing heard for this long, VRChat's lies still.
pub const SILENCE: std::time::Duration = std::time::Duration::from_millis(200);
pub const SILENCE_MOVED_M: f32 = 0.02;
/// With Smooth Movement on, VRChat eases its camera's view (and the pose it sends) after the hand: the panel itself stays on the hand
/// (sandbox 2026-12-01, eye pictures: not a pixel moved while the pose still had 36 to 15 mm to go). A pose is the panel's once no newer one
/// came for this long. The easing, for the record: each frame `Lerp(view, hand, dt × (10 − SmoothingStrength))`, at least about 0.9/s.
pub const SETTLED: std::time::Duration = std::time::Duration::from_millis(100);
/// VRChat said nothing new for this long (two of its frames) and the hands are still (under 1 cm/s, 2°/s over 90 ms): its last pose is exact, and the copy is put on
/// it to the millimetre ([`Resync::settle`]).
pub const SETTLE_EXACT: std::time::Duration = std::time::Duration::from_millis(45);
/// Hands still enough for a pair to learn VRChat's world from (m/s, °/s over 90 ms).
pub const STILL_M_S: f32 = 0.02;
pub const STILL_DEG_S: f32 = 4.0;
/// How far around [`OSC_POSE_LATE`] a pose is matched to the copy (VRChat's frame against ours: one of its frames either way).
pub const MATCH_SPREAD: std::time::Duration = std::time::Duration::from_millis(20);
/// VRChat's pose jumping this far between two poses while the copy and both hands stay put: the world moved (a teleport or respawn), not the
/// panel. Round 3: at 0.1 m, jumps of 0.12-0.34 m between two poses of ordinary handling and walking were taken for teleports and spoilt the
/// world (a 10-minute run: 636 mm median instead of 2 mm); teleports and respawns move metres.
pub const TELEPORT_M: f32 = 0.5;
/// Held, VRChat's world is learnt from poses with the hands under this pace (batch 1207): its frame time against ours (±7 ms) then leaves under
/// 3 mm and 1°, and a person handling the camera passes under it many times a second (each turn of the hand's path).
pub const HOLD_LEARN_M_S: f32 = 0.35;
pub const HOLD_LEARN_DEG_S: f32 = 90.0;
/// Hands slower than this (m/s): an agreeing pose of VRChat's, matched in time, is taken whole (at 0.15 m/s its frame time leaves under 1 mm).
pub const SLOW_M_S: f32 = 0.15;

/// VRChat's world against SteamVR's room: `world = scale × turn(yaw) × room + at` (its play space is level, and scaled by the avatar's size
/// against the person's: 0.925 for the sandbox's avatar).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct World {
    pub yaw: f32,
    pub scale: f32,
    pub at: [f32; 3],
}

impl World {
    fn turned(&self, v: [f32; 3]) -> [f32; 3] {
        let (s, c) = self.yaw.sin_cos();
        [c * v[0] + s * v[2], v[1], -s * v[0] + c * v[2]]
    }
    fn unturned(&self, v: [f32; 3]) -> [f32; 3] {
        let (s, c) = self.yaw.sin_cos();
        [c * v[0] - s * v[2], v[1], s * v[0] + c * v[2]]
    }
    /// A pose in VRChat's world (as [`unity_pose`] turns its OSC) in the room.
    pub fn to_room(&self, w: &Matrix34) -> Matrix34 {
        let x = self.unturned(column(w, 0));
        let y = self.unturned(column(w, 1));
        let z = self.unturned(column(w, 2));
        let p = self.unturned(sub(column(w, 3), self.at)).map(|v| v / self.scale);
        frame(x, y, z, p)
    }
    /// A pose in the room in VRChat's world.
    pub fn to_world(&self, r: &Matrix34) -> Matrix34 {
        let p = add(self.turned(column(r, 3)).map(|v| v * self.scale), self.at);
        frame(self.turned(column(r, 0)), self.turned(column(r, 1)), self.turned(column(r, 2)), p)
    }
}

/// Fits VRChat's world to pairs of (VRChat's pose of its panel, our copy of it in the room), and the copy's own offset in its frame (what
/// separates where we laid it from where VRChat did, carried rigidly since: J's opening error): `world = World(copy moved by offset)`. The
/// pairs must span 5 cm, and the copy have turned 15° among them. With the residual (room metres).
///
/// `places_only`: VRChat's poses may be levelled (Auto Level, or not known: VRChat says its camera's switches only when they change, so a
/// session that never touched them never hears them, batch 1201 G round 5): only their places are used, the yaw found as the one whose
/// fit of the places is closest. Otherwise the yaw comes from the turns.
pub fn fit_world(pairs: &[(Matrix34, Matrix34)], places_only: bool) -> Option<(World, [f32; 3], f32)> {
    if pairs.len() < 6 {
        return None;
    }
    let turned_most = pairs.iter().map(|(_, r)| { let tr: f32 = (0..3).map(|k| dot(column(r, k), column(&pairs[0].1, k))).sum(); ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees() }).fold(0.0f32, f32::max);
    // Not before the copy turned: an offset of its own would hide in where the world lies, and show again at its first turn.
    if turned_most < 15.0 {
        return None;
    }
    let centre = pairs.iter().fold([0.0; 3], |a, (_, r)| add(a, column(r, 3))).map(|v| v / pairs.len() as f32);
    if pairs.iter().map(|(_, r)| dot(sub(column(r, 3), centre), sub(column(r, 3), centre)).sqrt()).fold(0.0f32, f32::max) < 0.05 {
        return None;
    }
    if !places_only {
        // The yaw from the turns alone: VRChat's pose turns as the copy does.
        let (mut s, mut c) = (0.0f32, 0.0f32);
        for (w, r) in pairs {
            // R = W Rᵀ: its first row's x and z give the yaw.
            let row0 = [dot([w.m[0][0], w.m[0][1], w.m[0][2]], [r.m[0][0], r.m[0][1], r.m[0][2]]), 0.0, dot([w.m[0][0], w.m[0][1], w.m[0][2]], [r.m[2][0], r.m[2][1], r.m[2][2]])];
            let yaw = f32::atan2(row0[2], row0[0]);
            s += yaw.sin();
            c += yaw.cos();
        }
        // The copy's turn on the hand may itself be off (a take a frame apart from VRChat's: up to 4°, batch 1207), which tilts the yaw read
        // from the turns by as much; its places are not (one offset in the copy's frame explains them whatever its turn). The places then
        // decide: the turns' yaw is kept only where it fits them as well as the best the places find (sandbox data: exactly).
        let by_turns = fit_world_at(pairs, f32::atan2(s, c));
        if by_turns.is_some_and(|(_, _, residual)| residual < 0.0002) {
            return by_turns;
        }
        let by_places = fit_world_by_places(pairs);
        return match (by_turns, by_places) {
            (Some(t), Some(p)) => Some(if t.2 <= p.2 { t } else { p }),
            (t, p) => t.or(p),
        };
    }
    fit_world_by_places(pairs)
}

/// The yaw whose fit of the places is closest: every 2°, then to a hundredth of a degree about the best (each a linear fit of the places).
fn fit_world_by_places(pairs: &[(Matrix34, Matrix34)]) -> Option<(World, [f32; 3], f32)> {
    let best = |yaws: &mut dyn Iterator<Item = f32>| yaws.filter_map(|yaw| fit_world_at(pairs, yaw)).min_by(|a, b| a.2.total_cmp(&b.2));
    let coarse = best(&mut (0..180).map(|i| (i as f32 * 2.0).to_radians()))?;
    let fine = best(&mut (-20..=20).map(|i| coarse.0.yaw + (i as f32 * 0.1).to_radians())).unwrap_or(coarse);
    best(&mut (-10..=10).map(|i| fine.0.yaw + (i as f32 * 0.01).to_radians())).or(Some(fine))
}

/// [`fit_world`] of a hold's pairs, kept only when the world and offset fitted to their first half place the second half within
/// [`FORETOLD_M`] (RMS), and there are at least [`FORETOLD_PAIRS`].
pub fn fit_world_foretold(pairs: &[(Matrix34, Matrix34)], places_only: bool) -> Option<(World, [f32; 3], f32)> {
    if pairs.len() < FORETOLD_PAIRS {
        return None;
    }
    let half = pairs.len() / 2;
    let (first, first_offset, _) = fit_world(&pairs[..half], places_only)?;
    let later = &pairs[half..];
    let missed = (later.iter().map(|(w, r)| { let d = sub(column(&first.to_room(w), 3), add(column(r, 3), turn(r, first_offset))); dot(d, d) }).sum::<f32>() / later.len() as f32).sqrt();
    if missed >= FORETOLD_M {
        return None;
    }
    fit_world(pairs, places_only)
}

/// [`fit_world_foretold`]'s test: at least this many pairs, and the first half's world placing the second's within this.
pub const FORETOLD_PAIRS: usize = 24;
pub const FORETOLD_M: f32 = 0.004;

/// The copy's own offset from VRChat's panel a fit may find: where we laid it at the opening is off by centimetres, never this (batch 1207,
/// sandbox: a copy turned about one axis only left the offset along that axis unknown, and a near-singular solve "learnt" 337 m with a 0 mm
/// residual, which sent the camera's tools and translations hundreds of metres away for the rest of the session).
pub const OWN_OFFSET_MAX_M: f32 = 0.3;

/// At how many places the copy was in `pairs`, each [`PLACE_APART_M`] from every other one counted.
pub fn places_apart(pairs: &[(Matrix34, Matrix34)]) -> usize {
    let mut kept: Vec<[f32; 3]> = Vec::new();
    for (_, r) in pairs {
        let p = column(r, 3);
        if kept.iter().all(|k| dot(sub(p, *k), sub(p, *k)).sqrt() >= PLACE_APART_M) {
            kept.push(p);
        }
    }
    kept.len()
}

/// [`fit_world`] with the yaw given: linear in the rest.
fn fit_world_at(pairs: &[(Matrix34, Matrix34)], yaw: f32) -> Option<(World, [f32; 3], f32)> {
    // With the yaw known, linear in the scale s, the turned offset f = s·offset and the place t: Rᵀ(w − t) = s·copy + turn(copy, f).
    let world0 = World { yaw, scale: 1.0, at: [0.0; 3] };
    // The copy's places taken from their middle: the scale's column is then not near the place's (a play space far from its origin made
    // them nearly alike and tripped solve7's check on a fit the poses tell well; batch 1207 review). Solved, u' = u + s·middle.
    let count = pairs.len() as f64;
    let middle: [f64; 3] = std::array::from_fn(|k| pairs.iter().map(|(_, r)| r.m[k][3] as f64).sum::<f64>() / count);
    let mut normal = [[0.0f64; 8]; 7];
    for (w, r) in pairs {
        let wr = world0.unturned(column(w, 3));
        let p = column(r, 3);
        for row in 0..3 {
            // Unknowns: s, f (3), u' = Rᵀ t + s·middle (3).
            let mut x = [0.0f64; 7];
            x[0] = p[row] as f64 - middle[row];
            for k in 0..3 {
                x[1 + k] = r.m[row][k] as f64;
            }
            x[4 + row] = 1.0;
            for i in 0..7 {
                for j in 0..7 {
                    normal[i][j] += x[i] * x[j];
                }
                normal[i][7] += x[i] * wr[row] as f64;
            }
        }
    }
    let solved = solve7(normal)?;
    let scale = solved[0] as f32;
    if !(0.2..=5.0).contains(&scale) {
        return None;
    }
    let offset = [solved[1] as f32 / scale, solved[2] as f32 / scale, solved[3] as f32 / scale];
    if dot(offset, offset).sqrt() > OWN_OFFSET_MAX_M {
        return None;
    }
    let u: [f32; 3] = std::array::from_fn(|k| (solved[4 + k] - solved[0] * middle[k]) as f32);
    let world = World { yaw, scale, at: world0.turned(u) };
    let n = pairs.len() as f32;
    let residual = (pairs.iter().map(|(w, r)| { let d = sub(column(&world.to_room(w), 3), add(column(r, 3), turn(r, offset))); dot(d, d) }).sum::<f32>() / n).sqrt();
    Some((world, offset, residual))
}

/// Gauss-Jordan on a 7×7 system (its last column the right side).
/// A direction the pairs cannot tell (a pivot this small against the largest entry) has no solution, rather than an enormous one (batch 1207:
/// the poses are f32, so an unknowable direction leaves a pivot of rounding noise, not of zero).
fn solve7(mut a: [[f64; 8]; 7]) -> Option<[f64; 7]> {
    let big = a.iter().flat_map(|r| r[..7].iter()).fold(0.0f64, |m, v| m.max(v.abs()));
    for c in 0..7 {
        let p = (c..7).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))?;
        if a[p][c].abs() < 1e-12 || a[p][c].abs() < 1e-7 * big {
            return None;
        }
        a.swap(c, p);
        for r in 0..7 {
            if r != c {
                let f = a[r][c] / a[c][c];
                for k in c..8 {
                    a[r][k] -= f * a[c][k];
                }
            }
        }
    }
    Some(std::array::from_fn(|i| a[i][7] / a[i][i]))
}

#[derive(Clone, Copy, Debug)]
struct Turn {
    at: std::time::Instant,
    panel: Option<Matrix34>,
    hands: [Option<Matrix34>; 2],
    grips: [bool; 2],
}

/// What a pose of VRChat's did to the copy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resynced {
    /// It agreed (and, the hands slow, the copy moved half way to it).
    Agreed,
    /// The copy was elsewhere: put where VRChat's is, held by that hand or lying, and how far it was.
    Put { held: Option<usize>, by_m: f32 },
    /// The copy moved, carried by a hand, and VRChat sent nothing: VRChat's lies where it last said.
    Silence,
    /// VRChat's world was learnt (or learnt again), with the copy's offset in its own frame.
    Learnt { offset: [f32; 3], residual_m: f32 },
    /// Still and quiet: the copy put exactly on VRChat's last pose, from this far.
    Settled { by_m: f32 },
    /// VRChat's world moved under the room (locomotion, teleport): learnt again from this pose; the copy stays.
    WorldMoved,
}

/// Keeps the copy on VRChat's camera panel with VRChat's own pose of it (OSC `/usercamera/Pose`), whenever one comes (batch 1201 G, Enzo:
/// "after just a few seconds of moving them around, it completely unsynced"). The copy follows VRChat's rules ([`Reckon`]); what makes it
/// drift is a take, let-go or takeover decided otherwise than VRChat's frame did. VRChat's pose is in its world, not the room: this learns how
/// its world lies over the room from moments where the copy is surely right (no take or let-go near, the hands slow), and from then on puts
/// the copy where each pose says whenever they part. Nothing is learnt or put while VRChat's world may be moving under the room
/// ([`Resync::moving`]: the sticks, a fall, a teleport), and VRChat's world is learnt anew after.
#[derive(Clone, Debug, Default)]
pub struct Resync {
    turns: std::collections::VecDeque<Turn>,
    pairs: std::collections::VecDeque<(Matrix34, Matrix34)>,
    pub world: Option<World>,
    recent: Vec<(Matrix34, [Option<Matrix34>; 2], [bool; 2])>,
    bad: u32,
    quiet_from: Option<std::time::Instant>,
    heard_at: Option<std::time::Instant>,
    last_truth: Option<Matrix34>,
    pending: Option<(std::time::Instant, [f32; 6])>,
    /// How many times the copy was put on VRChat's since the camera opened.
    pub puts: u32,
    /// The copy's own offset from VRChat's pose that is kept (the person lined the tools up by hand: theirs wins), in its frame.
    kept_offset: [f32; 3],
    /// Until when VRChat's world may be moving under the room ([`Resync::world_moving`]): its poses then say where the world went.
    moving_until: Option<std::time::Instant>,
    /// The copy where the last pose of VRChat's was matched (a teleport moves VRChat's pose, not the copy).
    last_copy: Option<Matrix34>,
    /// The last pose was already used to settle the copy exactly ([`Resync::settle`]).
    settled_exactly: bool,
    /// VRChat's Auto Level was on (or not known) for the last pose: only its place is used, never its turn.
    level: bool,
    /// VRChat's last pose, until it is used to learn its world from the hands at rest ([`Resync::settle`]).
    still_candidate: Option<(std::time::Instant, [f32; 6])>,
    /// VRChat's avatar eye height as last said ([`Resync::eye_height`]).
    eye: Option<f32>,
    /// The hands when the last pose was matched (a teleport moves VRChat's pose with them still).
    last_hands: Option<(std::time::Instant, [Option<Matrix34>; 2])>,
    /// N4N0's marks put the copy on VRChat's panel since the camera opened (Reposition, the keeper): the copy is right since, and a world
    /// that says it is off is a wrong one.
    measured: bool,
    /// VRChat confirmed the copy since the last take or let-go (a pose agreed with it, or put it, or N4N0's marks measured it).
    /// Walking with a copy lying where VRChat never said it lies re-anchors nothing: its world is dropped instead (batch 1207, round 1's
    /// review [10]: a wrong lying copy was made self-consistent by `reanchor` and stayed wrong for minutes).
    pub confirmed: bool,
    /// Worlds fitted and not learnt (each a fit of too few places).
    pub unlearnt: u32,
    /// The last of them: why, how far it would have moved the copy (m), and at how many places apart the copy was.
    pub unlearnt_last: Option<(&'static str, f32, usize)>,
    /// Replays: the teleport rule off (to measure what it does).
    #[cfg(test)]
    pub no_jump: bool,
    /// Replays: what was done, when (s from `log_from`), and how far.
    #[cfg(test)]
    pub log: Vec<(f64, &'static str, f32)>,
    #[cfg(test)]
    pub log_from: Option<std::time::Instant>,
}

impl Resync {
    /// Already knowing VRChat's world (a replay, or a test).
    pub fn with_world(world: World) -> Self {
        Self { world: Some(world), ..Self::default() }
    }

    /// The copy was moved by `offset` in its own frame after [`Resynced::Learnt`] (VRChat's world stays: it was learnt against VRChat's panel).
    pub fn shifted(&mut self) {
        self.pairs.clear();
    }

    /// Reposition measured VRChat's panel and put the copy on it (batch 1206): how VRChat's world lies over the room is learnt anew from here
    /// (what was learnt is what let the copy drift), and no offset of the person's is kept against a measure.
    pub fn repositioned(&mut self) {
        self.measured = true;
        self.confirmed = true;
        self.world = None;
        self.pairs.clear();
        self.kept_offset = [0.0; 3];
        self.last_truth = None;
        self.still_candidate = None;
        self.settled_exactly = false;
    }

    /// The person lined the tools up by hand: the copy keeps its `offset` from VRChat's pose (in its frame) rather than being put on it.
    pub fn keep_offset(&mut self, offset: [f32; 3]) {
        self.kept_offset = offset;
        self.pairs.clear();
    }

    /// One overlay turn, after the copy's step: where it is, the hands and VRChat's grips. A take, let-go, takeover or ignored press makes the
    /// next [`RESYNC_QUIET`] learn nothing.
    pub fn turn(&mut self, at: std::time::Instant, panel: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [bool; 2], happened: &Happened) {
        if happened.taken.is_some() || happened.let_go.is_some() || happened.ignored.is_some() || happened.closed {
            self.quiet_from = Some(at + RESYNC_QUIET);
        }
        // An ignored press changes nothing of the hold: what confirmed it still does (Astra, round 4).
        if happened.taken.is_some() || happened.let_go.is_some() || happened.closed {
            self.confirmed = false;
        }
        // What VRChat's world is learnt from is one hold's (or one lying's) pairs: the panel's place on the hand is fixed for a hold, so one
        // offset of the copy's in its own frame explains them all, but each take or pass (decided a frame apart from VRChat's: up to 2 cm and
        // 4° at a normal pace) gives a hold an offset of its own. Pairs of several holds never fitted under 4 mm together, and the world was
        // never learnt (batch 1207: Enzo's session of 2026-12-05 has no "camera resync" line at all).
        if happened.taken.is_some() || happened.let_go.is_some() || happened.closed {
            self.pairs.clear();
        }
        self.turns.push_back(Turn { at, panel, hands, grips });
        while self.turns.front().is_some_and(|t| at.saturating_duration_since(t.at) > std::time::Duration::from_secs(2)) {
            self.turns.pop_front();
        }
    }

    /// VRChat's world may be moving under the room until `until` (its locomotion: VRChat's own `Velocity*`/`AngularY`, or a stick pushed): its
    /// poses then move the world, not the copy (which walking leaves where it is in the room: lying, or in the hand). The scale is kept.
    pub fn world_moving(&mut self, until: std::time::Instant) {
        self.moving_until = Some(self.moving_until.map_or(until, |u| u.max(until)));
        self.recent.clear();
        self.bad = 0;
        self.pairs.clear();
    }

    /// VRChat's world may be moving under the room now (its locomotion, [`Resync::world_moving`]).
    pub fn moving_now(&self, now: std::time::Instant) -> bool {
        self.moving_until.is_some_and(|u| now < u)
    }

    /// The copy was put where something other than VRChat's pose said (the holder check): what was learnt against it no longer holds.
    pub fn corrected(&mut self) {
        self.confirmed = false;
        self.pairs.clear();
        self.recent.clear();
        self.bad = 0;
        self.last_truth = None;
        self.settled_exactly = false;
    }

    /// VRChat said the avatar's eye height (`/avatar/eyeheight`): a change scales its world against the room by as much (sandbox 2026-12-02:
    /// 1.66 → 1.2 m gave ScaleFactor 0.723 = 1.2 / 1.66), about a place the next poses tell ([`Resync::world_moving`]).
    pub fn eye_height(&mut self, height: f32, now: std::time::Instant) {
        if let Some(before) = self.eye.filter(|b| *b > 0.05 && (height / b - 1.0).abs() > 0.01) {
            if let Some(world) = self.world.as_mut() {
                world.scale *= height / before;
            }
            self.world_moving(now + std::time::Duration::from_millis(400));
        }
        self.eye = Some(height).filter(|h| h.is_finite() && *h > 0.05);
    }

    /// Where VRChat's pose `seen` says its panel is in the room, the copy being `copy`. Under Auto Level (or its switch not known) VRChat's
    /// pose is levelled, not (as far as was seen) its panel: its place only, the copy's turn kept.
    fn truth_of(&self, world: &World, seen: &Matrix34, copy: &Matrix34) -> Matrix34 {
        let room = world.to_room(seen);
        if !self.level {
            return then(&room, &moved_by(self.kept_offset.map(|v| -v)));
        }
        let at = sub(column(&room, 3), turn(copy, self.kept_offset));
        Matrix34 { m: std::array::from_fn(|i| [copy.m[i][0], copy.m[i][1], copy.m[i][2], at[i]]) }
    }

    /// VRChat's world where `seen` (VRChat's pose) puts the copy's `copy` (yaw and place from this one pose, the scale kept).
    fn reanchor(&mut self, seen: &Matrix34, copy: &Matrix34) -> Option<Resynced> {
        let level = self.level;
        let world = self.world.as_mut()?;
        let truth_frame = then(copy, &moved_by(self.kept_offset));
        let r = [column(seen, 0), column(seen, 1), column(seen, 2)];
        let c = [column(&truth_frame, 0), column(&truth_frame, 1), column(&truth_frame, 2)];
        // R = W Cᵀ: the yaw from its first row's x and z.
        let row = |i: usize, j: usize| (0..3).map(|k| r[k][i] * c[k][j]).sum::<f32>();
        world.yaw = f32::atan2(row(0, 2), row(0, 0));
        if level {
            // A levelled pose keeps its heading only: the turn that best carries the copy's sideways and forward axes, seen from above, onto VRChat's.
            let (s, c2) = [0usize, 2].iter().fold((0.0f32, 0.0f32), |(s, c2), &k| (s + r[k][0] * c[k][2] - r[k][2] * c[k][0], c2 + r[k][0] * c[k][0] + r[k][2] * c[k][2]));
            world.yaw = f32::atan2(s, c2);
        }
        world.at = sub(column(seen, 3), world.turned(column(&truth_frame, 3)).map(|v| v * world.scale));
        Some(Resynced::WorldMoved)
    }

    /// The copy (and the hands) at `at`, between the overlay's turns.
    fn copy_at(&self, at: std::time::Instant) -> Option<(Matrix34, [Option<Matrix34>; 2], [bool; 2])> {
        let i = self.turns.iter().rposition(|t| t.at <= at)?;
        let a = &self.turns[i];
        let Some(b) = self.turns.get(i + 1) else { return Some((a.panel?, a.hands, a.grips)) };
        let span = b.at.saturating_duration_since(a.at).as_secs_f32();
        let u = if span > 0.0 { (at.saturating_duration_since(a.at).as_secs_f32() / span).clamp(0.0, 1.0) } else { 0.0 };
        let mix = |p: Matrix34, q: Matrix34| { let mut m = if u < 0.5 { p } else { q }; for k in 0..3 { m.m[k][3] = p.m[k][3] + (q.m[k][3] - p.m[k][3]) * u; } m };
        let panel = match (a.panel, b.panel) { (Some(p), Some(q)) => mix(p, q), (p, q) => p.or(q)? };
        let hands = std::array::from_fn(|h| match (a.hands[h], b.hands[h]) { (Some(p), Some(q)) => Some(mix(p, q)), (p, q) => p.or(q) });
        Some((panel, hands, if u < 0.5 { a.grips } else { b.grips }))
    }

    /// Where VRChat's pose (`truth`, received at `received`) is best matched by the copy, [`OSC_POSE_LATE`] give or take [`MATCH_SPREAD`]
    /// (VRChat's frame time is not ours): the instant, the copy and hands then, and how far apart.
    fn matched(&self, received: std::time::Instant, truth: &Matrix34) -> Option<(std::time::Instant, Matrix34, [Option<Matrix34>; 2], [bool; 2], f32)> {
        let mut best: Option<(std::time::Instant, Matrix34, [Option<Matrix34>; 2], [bool; 2], f32)> = None;
        let steps = (2 * MATCH_SPREAD.as_micros() / 2_500) as u32;
        for k in 0..=steps {
            let late = (OSC_POSE_LATE + MATCH_SPREAD).checked_sub(std::time::Duration::from_micros(2_500 * k as u64))?;
            let Some(when) = received.checked_sub(late) else { continue };
            let Some((copy, hands, grips)) = self.copy_at(when) else { continue };
            let d = sub(column(truth, 3), column(&copy, 3));
            let by = dot(d, d).sqrt();
            if best.as_ref().is_none_or(|b| by < b.4) {
                best = Some((when, copy, hands, grips, by));
            }
        }
        best
    }

    fn at(&self, at: std::time::Instant) -> Option<&Turn> {
        self.turns.iter().rev().find(|t| t.at <= at).or(self.turns.front())
    }

    /// How fast the hands went just before `at` (metres and degrees a second, the faster of the two).
    fn speed(&self, at: std::time::Instant) -> (f32, f32) {
        self.speed_over(at, std::time::Duration::from_millis(40))
    }

    fn speed_over(&self, at: std::time::Instant, over: std::time::Duration) -> (f32, f32) {
        let (Some(now), Some(before)) = (self.at(at), at.checked_sub(over).and_then(|b| self.at(b))) else { return (0.0, 0.0) };
        let dt = now.at.saturating_duration_since(before.at).as_secs_f32().max(0.011);
        let mut most = (0.0f32, 0.0f32);
        for h in 0..2 {
            if let (Some(a), Some(b)) = (now.hands[h], before.hands[h]) {
                let d = sub(column(&a, 3), column(&b, 3));
                let tr: f32 = (0..3).map(|k| dot(column(&a, k), column(&b, k))).sum();
                most.0 = most.0.max(dot(d, d).sqrt() / dt);
                most.1 = most.1.max(((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees() / dt);
            }
        }
        most
    }

    /// A pose VRChat sent of its camera (`received` when it came, `smooth`: its Smooth Movement, None when not known). Under Smooth Movement
    /// (or not knowing) a pose waits for [`Resync::settle`] to say it settled.
    pub fn heard(&mut self, received: std::time::Instant, pose: [f32; 6], options: PoseOptions, reckon: &mut Reckon) -> Option<Resynced> {
        self.heard_at = Some(received);
        self.still_candidate = Some((received, pose));
        self.level = options.level != Some(false);
        if options.smooth != Some(false) {
            self.pending = Some((received, pose));
            return None;
        }
        self.pending = None;
        self.sample(received, pose, false, None, reckon)
    }

    /// Each turn: a pose that waited and settled is used; and VRChat's silence while the copy moved puts the copy down.
    pub fn settle(&mut self, now: std::time::Instant, reckon: &mut Reckon) -> Option<Resynced> {
        // VRChat's world not learnt yet: its last pose, once nothing newer came and the hands have stopped since, is where its panel is now, and
        // the copy now is the pair to learn from. VRChat sends a pose only when it changes, so its last one of a move was sent while the hand
        // still moved: compared at that moment it never passed for still, and nothing was ever learnt (round 5's live replays: learnt in 2 of
        // 11 recordings, the copy then 5 to 30 cm off at rest, as Enzo saw).
        if self.world.is_none() {
            if let Some((received, pose)) = self.still_candidate.filter(|(at, _)| now.saturating_duration_since(*at) >= SETTLED) {
                let (speed, spin) = self.speed_over(now, std::time::Duration::from_millis(90));
                if speed < STILL_M_S && spin < STILL_DEG_S {
                    self.still_candidate = None;
                    self.pending = None;
                    return self.sample(received, pose, true, Some(now), reckon);
                }
            }
        }
        if let Some((received, pose)) = self.pending.filter(|(at, _)| now.saturating_duration_since(*at) >= SETTLED) {
            self.pending = None;
            return self.sample(received, pose, true, None, reckon);
        }
        let heard = self.heard_at?;
        let (_, truth) = (self.world?, self.last_truth?);
        // Exact once still: VRChat said nothing new for a while and the hands are still, so its last pose is where its panel is now, and the
        // hand that holds it is where it is now (no frame timing left in it): the copy is put there to the millimetre.
        if !self.settled_exactly && self.pending.is_none() && now.saturating_duration_since(heard) >= SETTLE_EXACT && !self.moving_until.is_some_and(|u| now < u) {
            let (speed, spin) = self.speed_over(now, std::time::Duration::from_millis(90));
            if speed < 0.01 && spin < 2.0 {
                self.settled_exactly = true;
                let last = *self.turns.back()?;
                let copy = last.panel?;
                let d = sub(column(&truth, 3), column(&copy, 3));
                let by = dot(d, d).sqrt();
                if by > 0.0005 && by < RESYNC_M * 4.0 {
                    self.note(now, "settled", by);
                    let held = reckon.held_hand().filter(|&h| last.grips[h]);
                    reckon.put(held, truth, held.and_then(|h| last.hands[h]));
                    self.confirmed = true;
                    return Some(Resynced::Settled { by_m: by });
                }
            }
        }
        // A take VRChat did not follow (it never took its panel): the hand carries the copy and VRChat says nothing. Only until VRChat or
        // N4N0's marks confirmed this hold, and only by the holding controller's own motion: the copy also moves by our puts (a burst's, a
        // press's, the patterns lab's), and a hold already confirmed is not dropped for a silence (round 3, patterns-2's turn 3: a lab move
        // of the copy read as a carry, the camera was taken for lying while held, and later puts moved the tools 242 and 333 mm).
        let held = reckon.held_hand();
        if self.confirmed || self.pending.is_some() || held.is_none() || now.saturating_duration_since(heard) < SILENCE || now.saturating_duration_since(heard) > std::time::Duration::from_secs(5) {
            return None;
        }
        let when = now.checked_sub(OSC_POSE_LATE)?;
        let h = held?;
        let (a, b) = (self.at(when.checked_sub(SILENCE)?)?.hands[h]?, self.at(when)?.hands[h]?);
        let moved = sub(column(&a, 3), column(&b, 3));
        if dot(moved, moved).sqrt() <= SILENCE_MOVED_M || self.quiet_from.is_some_and(|q| when < q) {
            return None;
        }
        self.note(now, "silence", 0.0);
        reckon.put(None, truth, None);
        self.puts += 1;
        self.quiet_from = Some(now + RESYNC_QUIET);
        Some(Resynced::Silence)
    }

    /// `still_at`: VRChat said nothing since and the hands are still at this moment ([`Resync::settle`]): the copy then is the pair.
    fn sample(&mut self, received: std::time::Instant, pose: [f32; 6], settled: bool, still_at: Option<std::time::Instant>, reckon: &mut Reckon) -> Option<Resynced> {
        self.settled_exactly = false;
        let mut when = received.checked_sub(OSC_POSE_LATE)?;
        if let Some(at) = still_at {
            when = self.at(at)?.at;
        }
        let mut turn = *self.at(when)?;
        let mut copy = turn.panel?;
        let seen = unity_pose(pose);
        let (speed, spin) = if still_at.is_some() { self.speed_over(when, std::time::Duration::from_millis(90)) } else { self.speed(when) };
        let quiet = self.quiet_from.is_none_or(|q| when >= q);
        if self.world.is_some() && self.moving_until.is_some_and(|u| when < u) {
            // Walking, turning, falling: VRChat's world moves under the room, the copy does not.
            if !self.confirmed && reckon.held_hand().is_none() {
                // A lying copy VRChat never confirmed: re-anchored to it, a wrong one would become the truth. VRChat's world is learnt anew.
                self.note(when, "unanchored", 0.0);
                self.world = None;
                self.pairs.clear();
                self.last_truth = None;
                self.last_copy = None;
                return Some(Resynced::WorldMoved);
            }
            self.last_copy = Some(copy);
            let done = self.reanchor(&seen, &copy);
            self.last_truth = self.world.map(|w| self.truth_of(&w, &seen, &copy));
            return done;
        }
        if let Some(world) = self.world {
            let mut truth = self.truth_of(&world, &seen, &copy);
            // VRChat's frame time is not ours: the instant whose copy matches best.
            if let Some((at, matched, hands, grips, _)) = self.matched(received, &truth) {
                when = at;
                copy = matched;
                turn = Turn { at, panel: Some(matched), hands, grips };
            }
            // A jump of VRChat's pose with the copy (nearly) still: a teleport, a respawn, a world's mover. The world moved, not the panel.
            if let (Some(before), Some(copy_before), Some((then_at, hands_then))) = (self.last_truth, self.last_copy, self.last_hands) {
                let jumped = sub(column(&truth, 3), column(&before, 3));
                let copied = sub(column(&copy, 3), column(&copy_before, 3));
                // Neither hand moved between the two poses (VRChat sends none while still, so they may be far apart): nothing of the person's moved it.
                let _ = then_at;
                let still = (0..2).all(|h| match (hands_then[h], turn.hands[h]) { (Some(a), Some(b)) => { let d = sub(column(&a, 3), column(&b, 3)); dot(d, d).sqrt() < 0.01 } _ => true });
                #[cfg(test)]
                let still = still && !self.no_jump;
                if still && dot(jumped, jumped).sqrt() > TELEPORT_M && dot(copied, copied).sqrt() < 0.01 {
                    self.note(when, "teleport", dot(jumped, jumped).sqrt());
                    self.last_copy = Some(copy);
                    let done = self.reanchor(&seen, &copy);
                    self.last_truth = self.world.map(|w| self.truth_of(&w, &seen, &copy));
                    return done;
                }
            }
            if self.level {
                // Matched in time to another copy: its turn.
                truth = self.truth_of(&world, &seen, &copy);
            }
            self.last_truth = Some(truth);
            let copy_before = self.last_copy.replace(copy);
            self.last_hands = Some((when, turn.hands));
            let d = sub(column(&truth, 3), column(&copy, 3));
            let by = dot(d, d).sqrt();
            let tr: f32 = (0..3).map(|k| dot(column(&truth, k), column(&copy, k))).sum();
            let deg = ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees();
            if by > RESYNC_M + RESYNC_PER_SPEED_S * speed * 0.5 || deg > RESYNC_DEG + RESYNC_PER_SPEED_S * spin * 0.5 {
                // (Round 3 tried taking a disagreement with both hands and the copy still for VRChat's world moving: it fixed walking at rest
                // but VRChat's last frames after a hand stops look the same, and ordinary handling went from 0 to 49 mm. Not kept.)
                let _ = copy_before;
                self.recent.push((truth, turn.hands, turn.grips));
                if self.recent.len() > 4 {
                    self.recent.remove(0);
                }
                self.bad += 1;
                if settled {
                    // Settled, the hands may be still: a still hand and a lying panel say the same; the holding hand's grip decides.
                    let held = reckon.held_hand().filter(|&h| turn.grips[h]);
                    return Some(self.put(reckon, held, truth, held.and_then(|h| turn.hands[h]), by));
                }
                if self.bad >= 2 {
                    return self.decide(reckon, by);
                }
                return None;
            }
            self.bad = 0;
            self.recent.clear();
            self.confirmed = true;
            if speed < 0.3 && spin < 40.0 && by > 0.0005 && quiet {
                // Agreeing, matched in time: the copy takes it, whole when the hands are slow (VRChat's frame time then moves nothing), half
                // otherwise (what is left is its frame time between two of ours).
                reckon.nudge(&truth, reckon.held_hand().and_then(|h| turn.hands[h]), if speed < SLOW_M_S && spin < 20.0 { 1.0 } else { 0.5 }, !self.level);
            }
            if !(quiet && speed < 0.1 && spin < 15.0) {
                return Some(Resynced::Agreed);
            }
        } else {
            // Held, a person's hands never stop: the pairs are taken while they move at an ordinary pace, the copy matched to VRChat's frame by
            // its measured lateness and interpolated between our turns (what is left is its frame time: ±7 ms, under 3 mm and 1° at this pace).
            let held = reckon.held_hand().filter(|&h| turn.grips[h]);
            let pace = if held.is_some() && still_at.is_none() { speed < HOLD_LEARN_M_S && spin < HOLD_LEARN_DEG_S } else { speed < 0.1 && spin < 15.0 };
            if !(quiet && pace) {
                return None;
            }
            if held.is_some() && still_at.is_none() {
                copy = self.copy_at(when).map_or(copy, |(c, _, _)| c);
            }
        }
        // Learning VRChat's world: from moments the copy is surely right. Levelled poses (Auto Level, or its switch never heard) by their places
        // alone (round 5: a person who never touched the camera's switches never had a world learnt, so nothing was ever put right).
        if self.world.is_some() {
            return Some(Resynced::Agreed);
        }
        self.pairs.push_back((seen, copy));
        if self.pairs.len() > 150 {
            self.pairs.pop_front();
        }
        let pairs: Vec<_> = self.pairs.iter().copied().collect();
        // Learnt once, then only walking, a teleport or a scale change moves it (round 3: refitting it from every agreeing pose let errors under
        // the 15 mm tolerance creep into it over minutes, and each put then landed off).
        if self.world.is_some() {
            return Some(Resynced::Agreed);
        }
        // From a hold, the world is taken only when what its first half says foretells its second half: a hand that has not gone far or turned
        // much fits any of a family of worlds to a fraction of a millimetre and then puts the copy centimetres off as it moves on (batch 1207:
        // learnt at 0.25 mm after 0.9 s of a person's handling, 21 mm off 5 s later).
        let held = reckon.held_hand().is_some();
        let (world, offset, residual) = if held { fit_world_foretold(&pairs, self.level)? } else { fit_world(&pairs, self.level)? };
        if residual >= 0.004 {
            return None;
        }
        // A low residual says nothing at fewer than three places apart (two places, seven unknowns: any offset fits): not learnt, for
        // everyone, marks or not; more places will learn it.
        let places = places_apart(&pairs);
        if places < PLACES_AT_LEAST {
            self.note(received, "unlearnt", dot(offset, offset).sqrt());
            self.unlearnt += 1;
            self.unlearnt_last = Some(("the copy at fewer than three places apart", dot(offset, offset).sqrt(), places)); // i18n: not shown (diagnostics)
            return None;
        }
        // N4N0's marks put the copy on VRChat's panel: it is right, so a world that says it is centimetres off is a fit of too few places
        // (the sandbox, 2026-12-06: a held camera at two still places fit to 1.3 mm with the copy 25 cm off; moved by it, the copy hid the
        // marks from the next press). Not learnt; more places may learn it.
        if self.measured && dot(offset, offset).sqrt() > MEASURED_OFFSET_AT_MOST_M {
            self.note(received, "unlearnt", dot(offset, offset).sqrt());
            self.unlearnt += 1;
            self.unlearnt_last = Some(("N4N0's marks measured the copy", dot(offset, offset).sqrt(), places)); // i18n: not shown (diagnostics)
            return None;
        }
        self.world = Some(world);
        self.note(received, "learnt", residual);
        Some(Resynced::Learnt { offset, residual_m: residual })
    }

    /// Who holds VRChat's panel, from its last poses: the hand whose grip is held and to which it kept the same place, or nobody when it did
    /// not move. Then the copy is put there.
    fn decide(&mut self, reckon: &mut Reckon, by: f32) -> Option<Resynced> {
        let recent = std::mem::take(&mut self.recent);
        let (truth, hands, grips) = *recent.last()?;
        let spread = |points: &[[f32; 3]]| points.iter().map(|p| dot(sub(*p, points[0]), sub(*p, points[0])).sqrt()).fold(0.0f32, f32::max);
        let lying = spread(&recent.iter().map(|r| column(&r.0, 3)).collect::<Vec<_>>()) < 0.004;
        let carried = |h: usize| {
            grips[h] && recent.iter().all(|r| r.1[h].is_some()) && spread(&recent.iter().map(|r| column(&then(&undone(&r.1[h].unwrap()), &r.0), 3)).collect::<Vec<_>>()) < 0.006
        };
        let mut can: Vec<Option<usize>> = Vec::new();
        if lying {
            can.push(None);
        }
        for h in [0, 1] {
            if carried(h) {
                can.push(Some(h));
            }
        }
        let held = if can.len() > 1 && can.contains(&reckon.held_hand()) { reckon.held_hand() } else { *can.first()? };
        Some(self.put(reckon, held, truth, held.and_then(|h| hands[h]), by))
    }

    #[allow(unused_variables)]
    fn note(&mut self, at: std::time::Instant, what: &'static str, by: f32) {
        #[cfg(test)]
        if let Some(from) = self.log_from {
            self.log.push((at.saturating_duration_since(from).as_secs_f64(), what, by));
        }
    }

    fn put(&mut self, reckon: &mut Reckon, held: Option<usize>, truth: Matrix34, hand: Option<Matrix34>, by: f32) -> Resynced {
        let at = self.turns.back().map(|t| t.at).unwrap_or_else(std::time::Instant::now);
        self.note(at, match held { None => "put lying", Some(0) => "put left", _ => "put right" }, by); // i18n: not shown (a replay's log)
        reckon.put(held, truth, hand);
        self.bad = 0;
        self.recent.clear();
        self.puts += 1;
        self.confirmed = true;
        if let Some(last) = self.turns.back() {
            self.quiet_from = Some(last.at + RESYNC_QUIET);
        }
        Resynced::Put { held, by_m: by }
    }
}

#[cfg(test)]
impl Reckon {
    /// [`Reckon::step`] one overlay frame (11 ms) after the previous tick: tests' frames are a headset's, not a few microseconds apart.
    pub fn tick(&mut self, hands: [Option<Matrix34>; 2], grips: [bool; 2], triggers: [bool; 2]) -> (Option<Matrix34>, Happened) {
        let now = self.ticked.unwrap_or_else(std::time::Instant::now) + std::time::Duration::from_millis(11);
        self.ticked = Some(now);
        self.step_at(now, hands, grips, triggers)
    }

    /// A panel already lying at `frame`, for replaying recorded moves from there.
    pub fn lying_at(frame: Matrix34) -> Self {
        Self { at: Some(frame), last: Some(frame), laid: Some(frame), ..Self::default() }
    }
}

/// Replays what real VRChat did in the SteamVR sandbox (2026-11-13, camera4/m1): the poses SteamVR had, and where the pattern reader then
/// saw the panel with both eyes (its ground truth, 0.3 mm spread when still).
#[cfg(test)]
mod tests {
    #[test]
    fn camera_recorded_outline_cannot_resize_a_marks_measured_grip_at_rest() {
        use super::*;
        // carry-07, burst 3, then the outline that replaced its 280.6 mm
        // measured width with 291.1 mm at 22:31:09 UTC on 2026-12-06.
        let decode = |p: [i32; 7]| crate::flight::unpose(&p).unwrap();
        let hand = decode([-2500, 12000, -3500, 0, 0, 0, 10000]);
        let marks = decode([-989, 11902, -2473, -4916, 1704, 912, 8491]);
        let outline = decode([-954, 11887, -2498, -4916, 1704, 912, 8491]);
        let mut reckon = Reckon::default();
        reckon.open(&Matrix34::IDENTITY, &hand, None);
        let measured = 0.00068434 * PANEL_SIZE[0];
        reckon.shift([0.0; 3], Some(measured));
        reckon.put(Some(0), marks, Some(hand));
        let mut correcting = Correcting::default();
        correcting.located_by_marks(reckon.changed_at());
        let at = reckon.changed_at().unwrap() + SETTLE + std::time::Duration::from_secs(3);
        let mut sighting = Sighting { at, frame: outline, width_m: 0.00070994 * PANEL_SIZE[0], hands: [Some(hand), None], still: true };
        for _ in 0..3 {
            assert_eq!(correcting.sighting(&mut reckon, &sighting), Err("marks already located this grip"));
            sighting.at += std::time::Duration::from_millis(45);
        }
        assert!((reckon.width_m() - measured).abs() < 1e-6);
        assert!(super::super::camera_lag::corner_distance(&reckon.where_now(sighting.hands).unwrap(), &marks, measured) < 1e-6);
        // On a different grip outlines can establish placement again.
        reckon.put(None, marks, None);
        assert!(correcting.sighting(&mut reckon, &sighting).unwrap().is_none());
        sighting.at += std::time::Duration::from_millis(45);
        assert!(correcting.sighting(&mut reckon, &sighting).unwrap().is_some());
        assert!((reckon.width_m() - sighting.width_m).abs() < 1e-6);
    }

    use super::*;
    use serde_json::Value;

    fn recorded() -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/sandbox-2026-11-13/reckon.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }
    fn m(v: &Value) -> Matrix34 {
        Matrix34 { m: std::array::from_fn(|i| std::array::from_fn(|j| v[i][j].as_f64().unwrap() as f32)) }
    }
    fn at(p: &Value) -> Matrix34 {
        Matrix34 { m: std::array::from_fn(|i| { let mut r = [0.0; 4]; r[i] = 1.0; r[3] = p[i].as_f64().unwrap() as f32; r }) }
    }
    fn apart(a: &Matrix34, b: &Matrix34) -> f32 {
        dot(sub(column(a, 3), column(b, 3)), sub(column(a, 3), column(b, 3))).sqrt()
    }
    fn turned(a: &Matrix34, b: &Matrix34) -> f32 {
        let tr: f32 = (0..3).map(|c| dot(column(a, c), column(b, c))).sum();
        ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
    }

    #[test]
    fn the_panel_opens_where_vrchat_opened_it() {
        let data = recorded();
        let opens = data["opens"].as_array().unwrap();
        assert!(opens.len() >= 12);
        for open in opens {
            let name = open["name"].as_str().unwrap();
            let predicted = opening(&m(&open["head"]), &m(&open["left"]));
            let truth = m(&open["panel"]);
            let (e, a) = (apart(&predicted, &truth), turned(&predicted, &truth));
            // b3: the head 30 cm from where the arms reach (VRChat's hand stops short); c2: head and hand both turned 30 degrees.
            let (most_m, most_deg) = match name { "spawn2-b3" => (0.03, 2.5), "spawn2-c2" => (0.009, 9.0), _ => (0.005, 2.5) };
            assert!(e <= most_m && a <= most_deg, "{name}: {:.1} mm, {a:.1} degrees", e * 1000.0);
        }
    }

    #[test]
    fn a_grip_takes_it_within_reach_and_it_moves_rigidly_with_that_hand() {
        let data = recorded();
        let (mut checked, mut agreed) = (0, 0);
        for grab in data["grabs"].as_array().unwrap() {
            let name = grab["name"].as_str().unwrap();
            let before = m(&grab["before"]);
            let hand = if grab["hand"] == "left" { 0 } else { 1 };
            let at_grip = at(&grab["at_grip"]);
            let after = grab["after"].as_array().map(|_| m(&grab["after"]));
            let taken_in_vrchat = after.is_some_and(|a| apart(&a, &before) > 0.02);
            assert_eq!(within_grab(&before, &at_grip, hand), taken_in_vrchat, "{name}: reach");
            let mut reckon = Reckon::lying_at(before);
            let mut hands = [None; 2];
            hands[hand] = Some(at_grip);
            reckon.tick(hands, [false; 2], [false; 2]);
            let mut grips = [false; 2];
            grips[hand] = true;
            let (_, happened) = reckon.tick(hands, grips, [false; 2]);
            agreed += (happened.taken == taken_in_vrchat.then_some(hand)) as usize;
            if happened.taken != taken_in_vrchat.then_some(hand) {
                // Round 3's fitted rule decides otherwise here: the rest of this replay only holds for VRChat's verdict.
                continue;
            }
            hands[hand] = Some(m(&grab["moved_hand"]));
            let (moved, _) = reckon.tick(hands, grips, [false; 2]);
            let moved = moved.unwrap();
            // Only a taken panel's sighting while held: z16's was read with the hand over its glyphs and is 1.8 cm off a panel that never moved.
            if let Some(during) = grab["during"].as_array().filter(|_| taken_in_vrchat).map(|_| m(&grab["during"])) {
                assert!(apart(&moved, &during) < 0.012 && turned(&moved, &during) < 4.0, "{name}: held {:.1} mm off", apart(&moved, &during) * 1000.0);
            }
            let (released, happened) = reckon.tick(hands, [false; 2], [false; 2]);
            assert_eq!(happened.let_go, taken_in_vrchat.then_some(hand));
            hands[hand] = None;
            let (stays, _) = reckon.tick(hands, [false; 2], [false; 2]);
            assert!(apart(&stays.unwrap(), &released.unwrap()) < 1e-6, "{name}: let go, it stays");
            if let Some(after) = after {
                assert!(apart(&stays.unwrap(), &after) < 0.012, "{name}: let go at {:.1} mm from VRChat's", apart(&stays.unwrap(), &after) * 1000.0);
            }
            checked += 1;
        }
        let grabs = data["grabs"].as_array().unwrap().len();
        println!("2026-11-13 grabs: ours agree with VRChat on {agreed} of {grabs}");
        assert!(checked >= 8 && agreed * 10 >= grabs * 8, "{agreed} of {grabs}");
    }

    /// Enzo, 2026-11-16 (REQUEST9): "if we grab it with hand A, and while still grabbed we try to grab it with hand B, it should be transferred
    /// to hand B and not stay in hand A". B takes it, A lets go of it although its grip is still held, and A gets it back only with a new press.
    #[test]
    fn a_second_hand_takes_it_over_and_the_first_needs_a_new_press() {
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let near = |dx: f32| Some(Matrix34 { m: [[1.0, 0.0, 0.0, dx], [0.0, 1.0, 0.0, 1.32], [0.0, 0.0, 1.0, -0.31]] });
        for (a, b) in [(1usize, 0usize), (0, 1)] {
            let grips = |a_held: bool, b_held: bool| { let mut g = [false; 2]; g[a] = a_held; g[b] = b_held; g };
            let hands = |a_at: f32, b_at: f32| { let mut h = [None; 2]; h[a] = near(a_at); h[b] = near(b_at); h };
            let mut reckon = Reckon::lying_at(panel);
            reckon.tick(hands(0.0, -0.1), [false; 2], [false; 2]);
            assert_eq!(reckon.tick(hands(0.0, -0.1), grips(true, false), [false; 2]).1.taken, Some(a));
            // B grips while A holds: B takes it over.
            let (taken, h) = reckon.tick(hands(0.0, -0.1), grips(true, true), [false; 2]);
            assert_eq!((h.taken, h.passed_from, h.ignored, h.let_go), (Some(b), Some(a), None, None), "{a} to {b}");
            assert_eq!(reckon.held_hand(), Some(b));
            // B moving moves it; A moving (its grip still held) does not.
            let (moved, _) = reckon.tick(hands(0.0, -0.3), grips(true, true), [false; 2]);
            assert!((apart(&taken.unwrap(), &moved.unwrap()) - 0.2).abs() < 1e-5);
            let (still, _) = reckon.tick(hands(0.25, -0.3), grips(true, true), [false; 2]);
            assert!(apart(&moved.unwrap(), &still.unwrap()) < 1e-6, "the first hand's held grip does not take it back");
            // B lets go: it lies there; A's grip, held all along, is no new press.
            reckon.tick(hands(0.25, -0.3), grips(true, false), [false; 2]);
            let (lying, _) = reckon.tick(hands(0.4, -0.3), grips(true, false), [false; 2]);
            assert!(apart(&still.unwrap(), &lying.unwrap()) < 1e-6);
            assert_eq!(reckon.held_hand(), None);
            // A presses again (near it): A takes it.
            reckon.tick(hands(-0.3, -0.3), grips(false, false), [false; 2]);
            assert_eq!(reckon.tick(hands(-0.3, -0.3), grips(true, false), [false; 2]).1.taken, Some(a));
        }
        // A press out of reach while one holds it does nothing, and is told.
        let mut reckon = Reckon::lying_at(panel);
        reckon.tick([near(-0.1), near(0.0)], [false; 2], [false; 2]);
        reckon.tick([near(-1.0), near(0.0)], [false, true], [false; 2]);
        let (_, h) = reckon.tick([near(-1.0), near(0.0)], [true, true], [false; 2]);
        assert_eq!((h.taken, h.ignored), (None, Some(0)));
        assert_eq!(reckon.held_hand(), Some(1));
        // Pressed in the very poll the holder lets go, within the takeover's reach: passed, as a press one VRChat frame later is (sandbox
        // 2026-12-02, 11 of 12; the 2026-11-16 "nothing" had the hand where a takeover fails: out of reach it lies there,
        // `a_press_right_after_a_let_go_follows_vrchat_s_frame`).
        let mut reckon = Reckon::lying_at(panel);
        reckon.tick([near(-0.1), near(0.0)], [false; 2], [false; 2]);
        reckon.tick([near(-0.1), near(0.0)], [false, true], [false; 2]);
        let (_, h) = reckon.tick([near(-0.1), near(0.0)], [true, false], [false; 2]);
        assert_eq!((h.taken, h.passed_from, h.let_go, h.ignored), (Some(0), Some(1), None, None));
        assert_eq!(reckon.held_hand(), Some(0));
    }

    /// Every two-hand sequence measured on VRChat's real panel in the sandbox (2026-11-16, `testdata_camera/sandbox-2026-11-16/hands.json`):
    /// replayed through VRChat's grip thresholds as Enzo's binding has them and this reckoning, each hand's move must carry the panel
    /// exactly when it carried VRChat's. Before this change the same-frame presses gave it to the left hand, where VRChat gave it to the right.
    /// Where Enzo's correction of 2026-11-16 changes the verdict (a second hand's press while one holds it takes it over; the sandbox's VRChat
    /// had ignored it), the step's `owner` verdict is the one expected: 13 of the 50 moves.
    #[test]
    fn two_hands_take_and_leave_it_as_vrchat_did() {
        use super::super::vrchat_grip::{Grips, STEAMVR_CLICK, VRCHAT_SHIPPED};
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/sandbox-2026-11-16/hands.json");
        let data: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let panel = m(&data["panel"]);
        let (side, up, nz) = (column(&panel, 0), column(&panel, 1), column(&panel, 2));
        let along = |v: &Value| -> [f32; 3] { let c = |i: usize| v[i].as_f64().unwrap() as f32; std::array::from_fn(|i| side[i] * c(0) + up[i] * c(1) + nz[i] * c(2)) };
        let clicks = [Some(VRCHAT_SHIPPED), Some(STEAMVR_CLICK)];
        let sequences = data["sequences"].as_array().unwrap();
        assert!(sequences.len() >= 20);
        let (mut moves, mut owner, mut agree_moves) = (0, 0, 0);
        for sequence in sequences {
            let name = sequence["name"].as_str().unwrap();
            let offsets = [sequence["offsets"][0].as_f64().unwrap() as f32, sequence["offsets"][1].as_f64().unwrap() as f32];
            let front = add(add(column(&panel, 3), nz.map(|v| v * 0.05)), up.map(|v| v * -0.02));
            let mut at = [add(front, side.map(|v| -v * offsets[0])), add(front, side.map(|v| v * offsets[1]))];
            let level = |p: [f32; 3]| Matrix34 { m: std::array::from_fn(|i| { let mut r = [0.0; 4]; r[i] = 1.0; r[3] = p[i]; r }) };
            let (mut grips, mut reckon, mut pulls) = (Grips::default(), Reckon::lying_at(panel), [0.0f32; 2]);
            // Each step was commanded and looked at in turn (about a second apart): far more than VRChat's frame.
            let mut clock = std::time::Instant::now();
            let mut step = |at: &[[f32; 3]; 2], pulls: [f32; 2]| {
                let held = grips.step(pulls.map(Some), clicks, [false; 2]);
                clock += std::time::Duration::from_millis(100);
                reckon.step_at(clock, [Some(level(at[0])), Some(level(at[1]))], held, [false; 2]).0.unwrap()
            };
            let mut now = step(&at, pulls);
            for s in sequence["steps"].as_array().unwrap() {
                if let Some(set) = s["pull"].as_object() {
                    for (hand, value) in set {
                        pulls[if hand == "left" { 0 } else { 1 }] = value.as_f64().unwrap() as f32;
                    }
                    now = step(&at, pulls);
                } else if s.get("frame").is_some() {
                    now = step(&at, pulls);
                } else {
                    let hand = if s["move"] == "left" { 0 } else { 1 };
                    let by = along(&s["by"]);
                    at[hand] = add(at[hand], by);
                    let after = step(&at, pulls);
                    let moved = sub(column(&after, 3), column(&now, 3));
                    let ours = if dot(sub(moved, by), sub(moved, by)).sqrt() < 0.002 { "followed" } else if dot(moved, moved).sqrt() < 0.001 { "stayed" } else { "other" };
                    // Enzo's correction (the `owner` verdict: the second hand takes it over) where he gave one, VRChat's own elsewhere: the second hand
                    // here presses 5 cm in front of the held panel, within the takeover reach measured on 2026-12-02 ([`HELD_TAKE`]).
                    let expected = s.get("owner").unwrap_or(&s["vrchat"]).as_str().unwrap();
                    if ours == expected { agree_moves += 1 } else { println!("{name}: the {} hand moved: ours {ours}, expected {expected}", s["move"]); }
                    owner += s.get("owner").is_some() as usize;
                    now = after;
                    moves += 1;
                }
            }
        }
        assert!(moves >= 50, "{moves}");
        println!("2026-11-16 two-hand moves: {agree_moves} of {moves} as expected");
        assert!(agree_moves * 10 >= moves * 8, "{agree_moves} of {moves}");
        assert_eq!(owner, 13, "the steps where Enzo's headset differed from that day's sandbox");
    }

    #[test]
    fn a_trigger_with_vrchats_laser_on_the_x_closes_it_and_nothing_else_does() {
        let data = recorded();
        for aim in data["aims"].as_array().unwrap().iter().chain(data["aims_m4"].as_array().unwrap()) {
            let name = aim["name"].as_str().unwrap();
            let (panel, unit, hand) = (m(&aim["panel"]), aim["unit"].as_f64().unwrap() as f32, m(&aim["hand"]));
            assert_eq!(on_close(&panel, unit, &hand), aim["closed_in_vrchat"].as_bool().unwrap(), "{name}");
        }
        // Through a step: the press, not the holding of a trigger.
        let aim = data["aims"].as_array().unwrap().iter().find(|a| a["name"] == "cxc60").unwrap().clone();
        let (panel, hand) = (m(&aim["panel"]), m(&aim["hand"]));
        let mut reckon = Reckon::lying_at(panel);
        assert!(!reckon.tick([None, Some(hand)], [false; 2], [false; 2]).1.closed);
        let (shown, happened) = reckon.tick([None, Some(hand)], [false; 2], [false, true]);
        assert!(happened.closed && shown.is_none() && reckon.closed());
        assert!(reckon.tick([None, Some(hand)], [false; 2], [false, true]).0.is_none(), "closed until it opens again");
        // A trigger already held when the laser comes onto the X is not a press.
        let mut reckon = Reckon::lying_at(panel);
        reckon.tick([None, None], [false; 2], [false, true]);
        assert!(!reckon.tick([None, Some(hand)], [false; 2], [false, true]).1.closed);
    }

    /// Enzo's picture D (2026-11-16): with the laser on VRChat's X, our "3D of people" beside it took the click too. A laser within 4 cm of the
    /// X is VRChat's alone; the column's tiles further away keep theirs.
    #[test]
    fn a_laser_by_vrchats_x_is_left_to_vrchat() {
        use super::super::zones::{self, Zone};
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let unit = PANEL_WIDTH_M / PANEL_SIZE[0];
        let (side, up, nz) = (column(&panel, 0), column(&panel, 1), column(&panel, 2));
        // A laser straight at a place of the panel's plane, in its units from its middle (y down), from 30 cm in front.
        let at = |x: f32, y: f32| -> ([f32; 3], [f32; 3]) {
            let p = add(add(column(&panel, 3), side.map(|v| v * x * unit)), up.map(|v| v * -y * unit));
            (add(p, nz.map(|v| v * 0.3)), nz.map(|v| -v))
        };
        let (o, d) = at(CLOSE_AT[0], CLOSE_AT[1]);
        assert!(by_the_close(&panel, unit, o, d));
        // Picture D's spot: the top right corner of our top tile, the one nearest the X.
        let people = zones::in_units(Zone::CameraPeople).rect;
        let (o, d) = at(people.max.x - 4.0, people.min.y + 4.0);
        assert!(by_the_close(&panel, unit, o, d), "picture D's spot is left to VRChat");
        // The middle of every tile of the column, and of the line under the panel, stays ours.
        for zone in [Zone::CameraPeople, Zone::CameraWorld, Zone::CameraRecord, Zone::CameraQr, Zone::CameraTranslate, Zone::CameraCaption, Zone::CameraAct] {
            let c = zones::in_units(zone).rect.center();
            let (o, d) = at(c.x, c.y);
            assert!(!by_the_close(&panel, unit, o, d), "{zone:?}");
        }
        // How much of the top tile is given up: under a fifth of it.
        let mut given = 0;
        for i in 0..92 {
            for j in 0..60 {
                let (o, d) = at(people.min.x + i as f32 + 0.5, people.min.y + j as f32 + 0.5);
                given += by_the_close(&panel, unit, o, d) as usize;
            }
        }
        assert!(given * 5 < 92 * 60, "{given} of {}", 92 * 60);
        // Every recorded press that closed VRChat's camera was by the X.
        let data = recorded();
        for aim in data["aims"].as_array().unwrap().iter().chain(data["aims_m4"].as_array().unwrap()).filter(|a| a["closed_in_vrchat"].as_bool().unwrap()) {
            let (o, d) = laser(&m(&aim["hand"]));
            assert!(by_the_close(&m(&aim["panel"]), aim["unit"].as_f64().unwrap() as f32, o, d), "{}", aim["name"]);
        }
    }

    /// VRChat's own wrist gives where the panel opens (m3, poses in SteamVR's standing space); the controller rule too, within reach.
    #[test]
    fn the_panel_opens_by_vrchats_own_wrist_whatever_the_avatar() {
        let data = recorded();
        let opens = data["wrist_opens"].as_array().unwrap();
        assert!(opens.len() >= 9);
        for open in opens {
            let name = open["name"].as_str().unwrap();
            let wrist: Vec<f32> = open["wrist"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
            let wrist = unity_pose(wrist.try_into().unwrap());
            let (head, truth) = (m(&open["head"]), m(&open["panel"]));
            let e = apart(&opening_by_wrist(&head, &wrist), &truth);
            assert!(e <= if name == "spawn4-w3" { 0.025 } else { 0.011 }, "{name}: {:.1} mm", e * 1000.0);
            let a = turned(&opening_by_wrist(&head, &wrist), &truth);
            assert!(a < 5.5, "{name}: {a:.1} degrees");
            let by_controller = apart(&opening(&head, &m(&open["left"])), &truth);
            assert!(by_controller <= if name == "spawn4-w3" { 0.025 } else { 0.015 }, "{name}: controller rule {:.1} mm", by_controller * 1000.0);
        }
    }

    /// Request 18: what one opening's sighting measures (the offset from VRChat's wrist, the width) lays the panel right at the next openings, from
    /// wherever the wrist is then: the sandbox's real opens (m3), one measured, the others predicted from it within what the sandbox's own fit does.
    /// A panel measured larger than the sandbox's (an avatar small against its person) moves and grows the parts with it; a misreading is refused.
    #[test]
    fn a_measured_fit_lays_the_next_openings() {
        let data = recorded();
        let opens = data["wrist_opens"].as_array().unwrap();
        let wrist_of = |open: &Value| {
            let v: Vec<f32> = open["wrist"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
            unity_pose(v.try_into().unwrap())
        };
        let first = &opens[0];
        let fit = Fit::from_sighting(&wrist_of(first), &m(&first["panel"]), PANEL_WIDTH_M).unwrap();
        assert!(fit.agrees(&Fit::SANDBOX), "the sandbox's own opens give the sandbox's fit: {fit:?}");
        for open in opens.iter().skip(1) {
            let name = open["name"].as_str().unwrap();
            let e = apart(&fit.opening(&m(&open["head"]), &wrist_of(open)), &m(&open["panel"]));
            assert!(e <= if name == "spawn4-w3" { 0.03 } else { 0.015 }, "{name}: {:.1} mm", e * 1000.0);
        }
        // Another avatar: VRChat lays its panel 5 cm lower and 2 cm in, from its wrist, 10 % smaller. Measured once, the next opening is there.
        let truth = Fit { from_wrist: [FROM_WRIST[0] + 0.02, FROM_WRIST[1] - 0.05, FROM_WRIST[2]], width_m: PANEL_WIDTH_M * 0.9, ..Fit::SANDBOX };
        let (head, wrist) = (m(&first["head"]), wrist_of(first));
        let seen = truth.opening(&head, &wrist);
        let measured = Fit::from_sighting(&wrist, &seen, truth.width_m).unwrap();
        assert!(measured.agrees(&truth) && !measured.agrees(&Fit::SANDBOX), "{measured:?}");
        let mut reckon = Reckon::default();
        let other = &opens[3];
        let laid = reckon.open_fitted(&m(&other["head"]), &m(&other["left"]), Some(&wrist_of(other)), &measured);
        assert!(apart(&laid, &truth.opening(&m(&other["head"]), &wrist_of(other))) < 0.001);
        assert!((reckon.unit() - truth.width_m / PANEL_SIZE[0]).abs() < 1e-6, "its unit follows its width");
        // A sighting 40 cm off, or 1 m wide, is no panel of VRChat's.
        let far = Matrix34 { m: std::array::from_fn(|i| { let mut r = seen.m[i]; r[3] += if i == 0 { 0.4 } else { 0.0 }; r }) };
        assert!(Fit::from_sighting(&wrist, &far, PANEL_WIDTH_M).is_none());
        assert!(Fit::from_sighting(&wrist, &seen, 1.0).is_none());
    }

    /// A frame turned `yaw`, then `pitch`, then `roll` (degrees, about Y, X, Z of the room), at `at`.
    pub(crate) fn posed(yaw: f32, pitch: f32, roll: f32, at: [f32; 3]) -> Matrix34 {
        let (y, p, r) = (yaw.to_radians(), pitch.to_radians(), roll.to_radians());
        let ry = Matrix34 { m: [[y.cos(), 0.0, y.sin(), 0.0], [0.0, 1.0, 0.0, 0.0], [-y.sin(), 0.0, y.cos(), 0.0]] };
        let rx = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, p.cos(), -p.sin(), 0.0], [0.0, p.sin(), p.cos(), 0.0]] };
        let rz = Matrix34 { m: [[r.cos(), -r.sin(), 0.0, 0.0], [r.sin(), r.cos(), 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
        then(&moved_by(at), &then(&ry, &then(&rx, &rz)))
    }

    /// Where VRChat's panel was in Enzo's headset against the place the sandbox's fit lays it, on 2026-11-29 (its own frame, metres): the
    /// offset this batch measured on his picture.
    pub(crate) const ENZO_2026_11_29: [f32; 3] = [-0.0122, 0.0435, 0.0];

    fn sighting(at: std::time::Instant, frame: Matrix34, width_m: f32, hands: [Option<Matrix34>; 2], still: bool) -> Sighting {
        Sighting { at, frame, width_m, hands, still }
    }

    /// Batch 1129 J, Enzo's picture of 2026-11-29: the panel was taken about a second after it opened, before anything measured it, and the
    /// opening's error went along with the hand, at the panel's tilt. Sightings while it is held now correct it; before this change only a panel
    /// lying where it opened was ever corrected (`reanchor` refused once a hand had taken it), so it stayed 45 mm off for as long as it was open.
    #[test]
    fn sightings_while_it_is_held_correct_the_opening_s_error() {
        let head = posed(0.0, -20.0, 0.0, [0.0, 1.65, 0.0]);
        let wrist = posed(-10.0, 35.0, 80.0, [-0.22, 1.25, -0.30]);
        // VRChat's panel where it really opened (Enzo's offset), and ours by the sandbox's fit.
        let truth_open = then(&Fit::SANDBOX.opening(&head, &wrist), &moved_by(ENZO_2026_11_29));
        let mut reckon = Reckon::default();
        let laid = reckon.open_fitted(&head, &wrist, Some(&wrist), &Fit::SANDBOX);
        assert!((apart(&laid, &truth_open) - 0.0452).abs() < 0.001, "{:.1} mm", apart(&laid, &truth_open) * 1000.0);
        // The left hand takes it at once (as in his log, 1 s after it opened), and turns it 6 degrees, as in his picture, and more.
        let grip_at = then(&truth_open, &posed(0.0, 0.0, 0.0, [0.0, -0.02, 0.06]));
        let mut hands = [Some(grip_at), None];
        reckon.tick(hands, [false; 2], [false; 2]);
        assert_eq!(reckon.tick(hands, [true, false], [false; 2]).1.taken, Some(0));
        let taken_at = std::time::Instant::now();
        let carried = |hand: &Matrix34, truth_open: &Matrix34| then(hand, &then(&undone(&grip_at), truth_open));
        let held_hand = then(&grip_at, &posed(15.0, -10.0, 6.0, [0.03, 0.05, 0.02]));
        hands[0] = Some(held_hand);
        let (ours, _) = reckon.tick(hands, [true, false], [false; 2]);
        let truth = carried(&held_hand, &truth_open);
        assert!(apart(&ours.unwrap(), &truth) > 0.044, "held, the error goes with it");
        assert!(reckon.taken_since_open(), "what the measuring of Request 18 stopped at");
        let mut correcting = Correcting::default();
        // Right after the take, and with the hand moving: nothing.
        assert!(correcting.sighting(&mut reckon, &sighting(taken_at, truth, PANEL_WIDTH_M, hands, true)).is_err());
        let later = taken_at + SETTLE + std::time::Duration::from_millis(50);
        assert!(correcting.sighting(&mut reckon, &sighting(later, truth, PANEL_WIDTH_M, hands, false)).is_err());
        // Two still looks that agree (the second 3 mm off, the picture's noise): corrected.
        assert_eq!(correcting.sighting(&mut reckon, &sighting(later, truth, PANEL_WIDTH_M, hands, true)), Ok(None));
        let noisy = then(&truth, &moved_by([0.003, 0.0, 0.0]));
        let made = correcting.sighting(&mut reckon, &sighting(later, noisy, PANEL_WIDTH_M, hands, true)).unwrap().unwrap();
        assert!((made.by[1] - ENZO_2026_11_29[1]).abs() < 0.001 && (made.by[0] - ENZO_2026_11_29[0] - 0.0015).abs() < 0.001, "{made:?}");
        let (ours, _) = reckon.tick(hands, [true, false], [false; 2]);
        assert!(apart(&ours.unwrap(), &truth) < 0.002, "{:.1} mm", apart(&ours.unwrap(), &truth) * 1000.0);
        // Wherever the hand goes next, and when it lets go: on VRChat's.
        for hand in [posed(40.0, 30.0, -90.0, [0.1, 1.3, -0.4]), posed(180.0, 0.0, 180.0, [-0.2, 1.0, -0.2])] {
            hands[0] = Some(hand);
            let (ours, _) = reckon.tick(hands, [true, false], [false; 2]);
            assert!(apart(&ours.unwrap(), &carried(&hand, &truth_open)) < 0.002);
        }
        let (dropped, h) = reckon.tick(hands, [false; 2], [false; 2]);
        assert_eq!(h.let_go, Some(0));
        assert!(apart(&dropped.unwrap(), &carried(&hands[0].unwrap(), &truth_open)) < 0.002, "dropped, it stays on VRChat's");
        // The opening it implies is VRChat's: what the next openings are laid by.
        assert!(apart(&reckon.opening_known().unwrap(), &truth_open) < 0.002);
        let fit = reckon.fit_now().unwrap();
        assert!(apart(&fit.opening(&head, &wrist), &truth_open) < 0.002);
        // His two pictures, of two openings, put VRChat's panel at the same place in its own frame within 6 mm: kept as such.
        let (head2, wrist2) = (posed(30.0, -10.0, 0.0, [0.4, 1.7, -0.2]), posed(20.0, 50.0, 85.0, [0.2, 1.3, -0.5]));
        let truth2 = then(&Fit::SANDBOX.opening(&head2, &wrist2), &moved_by(ENZO_2026_11_29));
        assert!(apart(&fit.opening(&head2, &wrist2), &truth2) < 0.002, "{:.1} mm", apart(&fit.opening(&head2, &wrist2), &truth2) * 1000.0);
        // Opened by the controller (VRChat said nothing of its wrist): nothing to keep.
        let mut by_controller = Reckon::default();
        by_controller.open_fitted(&head, &wrist, None, &Fit::SANDBOX);
        assert_eq!(by_controller.fit_now(), None);
    }

    /// A misreading, a sighting while a hand takes it, or one too small to matter changes nothing; a later agreeing pair still does.
    #[test]
    fn a_correction_needs_two_agreeing_looks_and_ignores_the_picture_s_noise() {
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let mut reckon = Reckon::lying_at(panel);
        let now = std::time::Instant::now();
        let mut correcting = Correcting::default();
        let far = then(&panel, &moved_by([0.4, 0.0, 0.0]));
        assert!(correcting.sighting(&mut reckon, &sighting(now, far, PANEL_WIDTH_M, [None; 2], true)).is_err(), "40 cm off is not VRChat's panel");
        assert!(correcting.sighting(&mut reckon, &sighting(now, panel, 1.0, [None; 2], true)).is_err(), "1 m wide is not either");
        let a = then(&panel, &moved_by([0.0, 0.03, 0.0]));
        let b = then(&panel, &moved_by([0.0, -0.03, 0.0]));
        assert_eq!(correcting.sighting(&mut reckon, &sighting(now, a, PANEL_WIDTH_M, [None; 2], true)), Ok(None));
        assert_eq!(correcting.sighting(&mut reckon, &sighting(now, b, PANEL_WIDTH_M, [None; 2], true)), Ok(None), "6 cm apart: they do not agree");
        assert!(apart(&reckon.lying().unwrap(), &panel) < 1e-6);
        let tiny = then(&panel, &moved_by([0.002, 0.0, 0.0]));
        correcting.sighting(&mut reckon, &sighting(now, tiny, PANEL_WIDTH_M, [None; 2], true)).unwrap();
        assert!(correcting.sighting(&mut reckon, &sighting(now, tiny, PANEL_WIDTH_M, [None; 2], true)).unwrap().is_some());
        assert!(apart(&reckon.lying().unwrap(), &panel) < 1e-6, "2 mm is the picture's noise: left alone");
        correcting.sighting(&mut reckon, &sighting(now, a, PANEL_WIDTH_M * 1.03, [None; 2], true)).unwrap();
        correcting.sighting(&mut reckon, &sighting(now, a, PANEL_WIDTH_M * 1.03, [None; 2], true)).unwrap();
        assert!(apart(&reckon.lying().unwrap(), &a) < 1e-5 && (reckon.width_m() / (PANEL_WIDTH_M * 1.03) - 1.0).abs() < 1e-4);
    }

    /// What the picture or the person measured is kept per avatar; an avatar with none gets the latest; a file from before is read; a broken one is not.
    #[test]
    fn fits_are_kept_per_avatar() {
        let older = r#"{ "from_wrist": [0.05, -0.15, -0.09], "width_m": 0.29 }"#;
        let fits = Fits::parse(older);
        assert_eq!(fits.for_avatar(Some("avtr_a")).map(|(f, from)| (f.width_m, from)), Some((0.29, FitFrom::Latest)));
        let mut fits = Fits::default();
        assert_eq!(fits.for_avatar(Some("avtr_a")), None);
        let a = Fit { width_m: 0.27, by_person: true, ..Fit::SANDBOX };
        let b = Fit { width_m: 0.31, ..Fit::SANDBOX };
        fits.keep(Some("avtr_a"), a);
        fits.keep(Some("avtr_b"), b);
        assert_eq!(fits.for_avatar(Some("avtr_a")), Some((a, FitFrom::Person)));
        assert_eq!(fits.for_avatar(Some("avtr_b")), Some((b, FitFrom::Picture)));
        assert_eq!(fits.for_avatar(Some("avtr_c")), Some((b, FitFrom::Latest)), "the latest measure, for an avatar not measured");
        assert_eq!(fits.for_avatar(None), Some((b, FitFrom::Latest)));
        let again = Fits::parse(&serde_json::to_string(&fits).unwrap());
        assert_eq!(again, fits);
        assert_eq!(Fits::parse(r#"{ "from_wrist": [9.0, 0.0, 0.0], "width_m": 0.29 }"#), Fits::default(), "9 m from the wrist is no fit");
        assert_eq!(Fits::parse("not json"), Fits::default());
        for i in 0..100 {
            fits.keep(Some(&format!("avtr_{i:03}")), b);
        }
        assert!(fits.avatars.len() <= FITS_KEPT && fits.avatars.contains_key("avtr_099"));
    }

    /// Round 2: what the person lined up wins over the picture's measure of that avatar until they reset it, which goes back to the picture's
    /// measure (or the latest, or the guess); a file of round 1 (the person's fit among the picture's) is read so.
    #[test]
    fn the_person_s_lining_up_wins_until_reset() {
        let mut fits = Fits::default();
        let picture = Fit { width_m: 0.29, ..Fit::SANDBOX };
        let person = Fit { width_m: 0.28, nudge_m: [0.0, 0.04, 0.0], by_person: true, ..Fit::SANDBOX };
        fits.keep(Some("avtr_a"), picture);
        fits.keep(Some("avtr_a"), person);
        // A later measure of the picture is kept as the picture's, and changes nothing of what lays it.
        let later = Fit { width_m: 0.30, ..Fit::SANDBOX };
        fits.keep(Some("avtr_a"), later);
        assert_eq!(fits.for_avatar(Some("avtr_a")), Some((person, FitFrom::Person)));
        assert_eq!(fits.measured_for(Some("avtr_a")), Some((later, FitFrom::Picture)));
        // Disagreements are counted against the person's, and only there.
        fits.disagreed(Some("avtr_a"), 0.009);
        fits.disagreed(Some("avtr_b"), 0.009);
        assert_eq!(fits.disagreements.get("avtr_a").map(|d| d.openings), Some(1));
        assert!(!fits.disagreements.contains_key("avtr_b"));
        assert!(fits.forget_person(Some("avtr_a")) && !fits.forget_person(Some("avtr_a")));
        assert_eq!(fits.for_avatar(Some("avtr_a")), Some((later, FitFrom::Picture)), "back to the picture's measure");
        assert!(fits.disagreements.is_empty());
        // Round 1 kept the person's fit among the picture's, marked.
        let round1 = r#"{ "avatars": { "avtr_a": { "from_wrist": [0.0424, -0.1735, -0.0884], "width_m": 0.28, "nudge_m": [0.0, 0.04, 0.0], "by_person": true } }, "latest": null }"#;
        let read = Fits::parse(round1);
        assert_eq!(read.for_avatar(Some("avtr_a")).map(|(_, from)| from), Some(FitFrom::Person));
        assert!(read.avatars.is_empty());
        // The window's ask for a lining up goes through the file.
        let asked = Fits { line_up_asked: true, ..read };
        assert!(Fits::parse(&serde_json::to_string(&asked).unwrap()).line_up_asked);
    }

    /// Round 2: over the person's lining up the picture is only observed: however far and however often it disagrees, nothing moves.
    #[test]
    fn the_picture_never_moves_what_the_person_lined_up() {
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let mut reckon = Reckon::lying_at(panel);
        let now = std::time::Instant::now();
        let off = then(&panel, &moved_by([0.0, 0.02, 0.0]));
        for opening in 0..5 {
            let mut correcting = Correcting::default();
            correcting.observe(&mut reckon, &sighting(now, off, PANEL_WIDTH_M, [None; 2], true)).unwrap();
            let seen = correcting.observe(&mut reckon, &sighting(now, off, PANEL_WIDTH_M, [None; 2], true)).unwrap().expect("two agree");
            assert!((seen.by[1] - 0.02).abs() < 1e-5, "{opening}: measured, {seen:?}");
            assert!(apart(&reckon.lying().unwrap(), &panel) < 1e-6, "{opening}: and not moved");
        }
    }

    /// Round 2: reset while held lays it where the measured fit opens it, carried by the hand as the opening was.
    #[test]
    fn a_reset_lays_it_again_by_the_measured_fit() {
        let head = posed(0.0, -20.0, 0.0, [0.0, 1.65, 0.0]);
        let wrist = posed(-10.0, 35.0, 80.0, [-0.22, 1.25, -0.30]);
        let person = Fit { nudge_m: [0.0, 0.05, 0.0], by_person: true, ..Fit::SANDBOX };
        let mut reckon = Reckon::default();
        let laid = reckon.open_fitted(&head, &wrist, Some(&wrist), &person);
        let grip = then(&laid, &posed(0.0, 0.0, 0.0, [0.0, -0.02, 0.06]));
        reckon.tick([None, Some(grip)], [false; 2], [false; 2]);
        reckon.tick([None, Some(grip)], [false, true], [false; 2]);
        let hand = then(&grip, &posed(20.0, 10.0, 30.0, [0.05, 0.0, 0.0]));
        reckon.relay(Fit::SANDBOX.opening(&head, &wrist), Fit::SANDBOX);
        let (now, _) = reckon.tick([None, Some(hand)], [false, true], [false; 2]);
        let expected = then(&hand, &then(&undone(&grip), &Fit::SANDBOX.opening(&head, &wrist)));
        assert!(apart(&now.unwrap(), &expected) < 1e-4, "{:.2} mm", apart(&now.unwrap(), &expected) * 1000.0);
        assert_eq!(reckon.fit_now().map(|f| (f.nudge_m, f.by_person)), Some(([0.0; 3], false)), "what it keeps next is the measured fit's");
    }

    /// Lining up by hand: a drag moves the panel under the laser, a corner's drag makes it larger or smaller about the opposite corner; its turn
    /// is kept, and the opening it implies follows.
    #[test]
    fn lining_up_by_hand_moves_and_resizes_it() {
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let mut reckon = Reckon::lying_at(panel);
        let unit = reckon.unit();
        // Grabbed 20 units right of the middle, the laser now 30 units further right and 50 up (y down).
        reckon.drag_to([20.0, 0.0], [50.0, -50.0]);
        let moved = reckon.lying().unwrap();
        let back = then(&undone(&panel), &moved);
        assert!((back.m[0][3] - 30.0 * unit).abs() < 1e-6 && (back.m[1][3] - 50.0 * unit).abs() < 1e-6 && back.m[2][3].abs() < 1e-6);
        assert!(turned(&moved, &panel) < 0.1, "its turn is kept");
        assert!(apart(&reckon.opening_known().unwrap(), &moved) < 1e-6);
        // The bottom right corner pulled out along the diagonal by 5 %: the top left corner stays where it was in the room.
        let corner = |r: &Reckon, x: f32, y: f32| { let p = r.lying().unwrap(); add(column(&p, 3), turn(&p, [x * r.unit(), -y * r.unit(), 0.0])) };
        let fixed = [-213.0, -118.0];
        let before = corner(&reckon, fixed[0], fixed[1]);
        reckon.resize_to(fixed, [213.0, 118.0], [213.0 + 426.0 * 0.05, 118.0 + 236.0 * 0.05]);
        assert!((reckon.width_m() / PANEL_WIDTH_M - 1.05).abs() < 1e-4, "{}", reckon.width_m());
        let after = corner(&reckon, fixed[0], fixed[1]);
        assert!(dot(sub(after, before), sub(after, before)).sqrt() < 1e-5);
        // At most a tenth a frame.
        reckon.resize_to(fixed, [213.0, 118.0], [2000.0, 2000.0]);
        assert!((reckon.width_m() / (PANEL_WIDTH_M * 1.05) - 1.1).abs() < 1e-4);
    }

    /// m3's grips, with the controller where SteamVR had it (the sandbox commanded it 12 cm off, by the standing offset): the same rule as m1's.
    #[test]
    fn m3s_grips_follow_the_same_reach() {
        let data = recorded();
        for grab in data["grabs_m3"].as_array().unwrap() {
            let name = grab["name"].as_str().unwrap();
            let (before, after) = (m(&grab["before"]), m(&grab["after"]));
            assert_eq!(within_grab(&before, &at(&grab["at_grip"]), 1), apart(&before, &after) > 0.02, "{name}");
        }
    }

    /// 2026-11-14 (camera5/r): 24 grips with the controller 8 to 17 cm in front of the panel, level, tilted and turned, each hand; whether
    /// VRChat took the panel, judged on the eye pictures. The rule agrees on every one (the controller's origin as the grab point did not on 8 to 10).
    #[test]
    fn vrchat_measures_a_grab_from_beside_the_controller() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/sandbox-2026-11-14/reach.json");
        let data: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let probes = data["probes"].as_array().unwrap();
        assert_eq!(probes.len(), 24);
        let mut by_origin_wrong = 0;
        for probe in probes {
            let name = probe["name"].as_str().unwrap();
            let (panel, controller) = (m(&probe["panel"]), m(&probe["controller"]));
            let hand = probe["hand"].as_u64().unwrap() as usize;
            let took = probe["vrchat_took"].as_bool().unwrap();
            assert_eq!(within_grab(&panel, &controller, hand), took, "{name}");
            by_origin_wrong += usize::from(within_reach(&panel, column(&controller, 3), 0.14) != took);
        }
        // The controller's origin took 8 of them wrongly, 10 with the two exactly at its 14 cm.
        assert!(by_origin_wrong >= 8, "what the old rule got wrong: {by_origin_wrong}");
    }

    /// VRChat said its head was at (0, 1.65, 0) turned (20, 0, 0) when SteamVR's head was at (0, 1.65, 0) looking 20 degrees down (sandbox).
    #[test]
    fn vrchats_poses_turn_into_steamvrs_axes() {
        let head = unity_pose([0.0, 1.65, 0.0, 20.0, 0.0, 0.0]);
        let forward = turn(&head, [0.0, 0.0, -1.0]);
        assert!((forward[1] + 20f32.to_radians().sin()).abs() < 1e-4 && forward[2] < -0.9, "{forward:?}");
        assert!((column(&head, 3)[1] - 1.65).abs() < 1e-6);
        let ahead = unity_pose([0.0, 0.0, 0.5, 0.0, 30.0, 0.0]);
        assert!((column(&ahead, 3)[2] + 0.5).abs() < 1e-6, "Unity's forward is SteamVR's -Z");
        // Turned 30 degrees about Y in Unity (to its right) looks to SteamVR's right too.
        assert!(turn(&ahead, [0.0, 0.0, -1.0])[0] > 0.45);
    }

    #[test]
    fn a_hand_out_of_tracking_keeps_it_where_it_was() {
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let hand = Some(Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.32], [0.0, 0.0, 1.0, -0.31]] });
        let mut reckon = Reckon::lying_at(panel);
        reckon.tick([None, hand], [false; 2], [false; 2]);
        let (held, _) = reckon.tick([None, hand], [false, true], [false; 2]);
        let (lost, h) = reckon.tick([None, None], [false, true], [false; 2]);
        assert_eq!(h.let_go, None);
        assert!(apart(&held.unwrap(), &lost.unwrap()) < 1e-6);
    }
    /// VRChat's take and takeover decisions against every try recorded with its own pose as the truth: round 3's 709 random presses (the rules
    /// [`LYING_TAKE`] and [`HELD_TAKE`] were fitted on them) and rounds 1-2's 91 (not used in the fit: held out). Prints a confusion table per
    /// situation and data set.
    #[test]
    fn takes_and_takeovers_follow_vrchat() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/sandbox-2026-12-01");
        let load = |file: &str| -> Vec<Value> { let d: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(file)).unwrap()).unwrap(); d["tries"].as_array().unwrap().clone() };
        // (VRChat took, ours took) counts.
        let judge = |tries: &[Value], before: bool, lying_ones: bool| -> [[usize; 2]; 2] {
            let mut table = [[0usize; 2]; 2];
            for t in tries.iter().filter(|t| t["lying"].as_bool().unwrap() == lying_ones) {
                let panel = m(&t["panel"]);
                let hands = [Some(m(&t["hands"][0])), Some(m(&t["hands"][1]))];
                let holder = t["holder"].as_u64().unwrap() as usize;
                let other = 1 - holder;
                let mut reckon = Reckon { rules_before: before, ..Reckon::lying_at(panel) };
                let clock = std::time::Instant::now();
                let mut grips = [false; 2];
                if !lying_ones {
                    reckon.put(Some(holder), panel, hands[holder]);
                    grips[holder] = true;
                }
                reckon.step_at(clock, hands, grips, [false; 2]);
                grips[other] = true;
                let (_, h) = reckon.step_at(clock + std::time::Duration::from_millis(300), hands, grips, [false; 2]);
                table[t["taken_by_other"].as_bool().unwrap() as usize][(h.taken == Some(other)) as usize] += 1;
            }
            table
        };
        let share = |t: [[usize; 2]; 2]| (t[0][0] + t[1][1]) as f32 / (t[0][0] + t[0][1] + t[1][0] + t[1][1]).max(1) as f32;
        let fitted = load("takeovers-random.json");
        let earlier: Vec<Value> = load("takeovers.json").into_iter().chain(load("takeovers-grid.json")).collect();
        for (name, tries) in [("round 3 (fitted on)", &fitted), ("rounds 1-2 (held out)", &earlier)] {
            for lying in [true, false] {
                let (now, before) = (judge(tries, false, lying), judge(tries, true, lying));
                println!("{name}, {}: agree {:.1} % (before {:.1} %); VRChat took → ours took {} / not {}; VRChat did not → ours took {} / not {}", if lying { "lying" } else { "held" }, share(now) * 100.0, share(before) * 100.0, now[1][1], now[1][0], now[0][1], now[0][0]);
            }
        }
        assert!(share(judge(&fitted, false, true)) > 0.93 && share(judge(&fitted, false, false)) > 0.94);
        assert!(share(judge(&earlier, false, false)) >= share(judge(&earlier, true, false)), "held out: no worse than before");
    }

    /// The other hand's press in the same VRChat frame as the holder's let-go is judged as a takeover (round 3: 117 of 119 handovers from
    /// behind the panel were taken, the same frame included); from where a takeover fails but a lying take succeeds, only a later press takes.
    /// The same hand pressing again 11 to 40 ms after letting go loses it ([`REGRIP_LOST`]). Astra, round 4 (2): the let-go and the press
    /// in one poll of ours are that frame too (a takeover from behind, lying from in front), and a holder out of tracking for the poll of
    /// the pass does not use up the other hand's press: it is passed when the holder is seen again.
    #[test]
    fn a_press_right_after_a_let_go_follows_vrchat_s_frame() {
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let z = column(&panel, 2);
        let level = |p: [f32; 3]| Some(Matrix34 { m: std::array::from_fn(|i| { let mut r = [0.0; 4]; r[i] = 1.0; r[3] = p[i]; r }) });
        // The left hand behind the panel (a takeover's place) and 6 cm in front of it (a lying take's, not a takeover's).
        let behind = level(add(column(&panel, 3), z.map(|v| -0.025 * v)));
        let front = level(add(column(&panel, 3), z.map(|v| 0.06 * v)));
        let right = level([0.0, 1.32, -0.31]);
        for (left, place, after_ms, taken) in [(behind, "behind", 12u64, true), (behind, "behind", 50, true), (front, "in front", 12, false), (front, "in front", 50, true)] {
            let clock = std::time::Instant::now();
            let ms = |v: u64| clock + std::time::Duration::from_millis(v);
            let mut reckon = Reckon::lying_at(panel);
            reckon.step_at(ms(0), [left, right], [false; 2], [false; 2]);
            assert_eq!(reckon.step_at(ms(11), [left, right], [false, true], [false; 2]).1.taken, Some(1));
            assert_eq!(reckon.step_at(ms(100), [left, right], [false, false], [false; 2]).1.let_go, Some(1));
            let (_, h) = reckon.step_at(ms(100 + after_ms), [left, right], [true, false], [false; 2]);
            assert_eq!(h.taken == Some(0), taken, "{after_ms} ms after, {place}");
        }
        for (left, place, taken) in [(behind, "behind", true), (front, "in front", false)] {
            let clock = std::time::Instant::now();
            let ms = |v: u64| clock + std::time::Duration::from_millis(v);
            let mut reckon = Reckon::lying_at(panel);
            reckon.step_at(ms(0), [left, right], [false; 2], [false; 2]);
            assert_eq!(reckon.step_at(ms(11), [left, right], [false, true], [false; 2]).1.taken, Some(1));
            let (_, h) = reckon.step_at(ms(100), [left, right], [true, false], [false; 2]);
            assert_eq!((h.taken, h.passed_from, reckon.held_hand()), if taken { (Some(0), Some(1), Some(0)) } else { (None, None, None) }, "one poll, {place}");
            assert_eq!(reckon.step_at(ms(114), [left, right], [true, false], [false; 2]).1.taken, None, "no second take, {place}");
        }
        let clock = std::time::Instant::now();
        let ms = |v: u64| clock + std::time::Duration::from_millis(v);
        let mut reckon = Reckon::lying_at(panel);
        reckon.step_at(ms(0), [behind, right], [false; 2], [false; 2]);
        assert_eq!(reckon.step_at(ms(11), [behind, right], [false, true], [false; 2]).1.taken, Some(1));
        let (_, h) = reckon.step_at(ms(100), [behind, None], [true, false], [false; 2]);
        assert_eq!((h.taken, h.let_go, reckon.held_hand()), (None, None, Some(1)), "the holder hidden: still held");
        let (_, h) = reckon.step_at(ms(114), [behind, right], [true, false], [false; 2]);
        assert_eq!((h.taken, h.passed_from, reckon.held_hand()), (Some(0), Some(1), Some(0)), "the pass when the holder is seen again");
        // The same hand again: 25 ms after its let-go, lost; 80 ms after, taken again.
        for (after_ms, taken) in [(25u64, false), (80, true)] {
            let clock = std::time::Instant::now();
            let ms = |v: u64| clock + std::time::Duration::from_millis(v);
            let mut reckon = Reckon::lying_at(panel);
            reckon.step_at(ms(0), [None, right], [false; 2], [false; 2]);
            reckon.step_at(ms(11), [None, right], [false, true], [false; 2]);
            reckon.step_at(ms(100), [None, right], [false, false], [false; 2]);
            let (_, h) = reckon.step_at(ms(100 + after_ms), [None, right], [false, true], [false; 2]);
            assert_eq!(h.taken == Some(1), taken, "regrip {after_ms} ms after");
        }
    }

    #[test]
    fn vrchat_s_world_is_learnt_with_the_copy_s_own_offset() {
        let world = World { yaw: 1.2, scale: 0.925, at: [-8.7, -0.22, -6.85] };
        let offset = [0.012, -0.045, 0.004];
        let mut pairs = Vec::new();
        for i in 0..20 {
            let a = i as f32 * 0.3;
            let copy = then(&facing([0.2 * a.sin(), 1.2 + 0.1 * a.cos(), -0.3 + 0.05 * (2.0 * a).sin()], [0.0, 1.65, 0.0]), &rotation_about([0.3, 1.0, 0.2], 0.4 * a.sin()));
            let truth = then(&copy, &moved_by(offset));
            pairs.push((world.to_world(&truth), copy));
        }
        let (fit, found, residual) = fit_world(&pairs, false).unwrap();
        assert!((fit.yaw - world.yaw).abs() < 1e-3 && (fit.scale - world.scale).abs() < 1e-3, "{fit:?}");
        assert!((0..3).all(|i| (found[i] - offset[i]).abs() < 1e-3) && residual < 1e-3, "{found:?} {residual}");
        // Round 5: VRChat's poses levelled (Auto Level, or its switches never heard): their places alone give the same world.
        let levelled: Vec<_> = pairs.iter().map(|(w, c)| ({ let at = column(w, 3); Matrix34 { m: [[1.0, 0.0, 0.0, at[0]], [0.0, 1.0, 0.0, at[1]], [0.0, 0.0, 1.0, at[2]]] } }, *c)).collect();
        let (fit, found, residual) = fit_world(&levelled, true).unwrap();
        let dyaw = (fit.yaw - world.yaw).sin().abs();
        assert!(dyaw < 2e-3 && (fit.scale - world.scale).abs() < 2e-3, "{fit:?}");
        assert!((0..3).all(|i| (found[i] - offset[i]).abs() < 2e-3) && residual < 1e-3, "{found:?} {residual}");
        // Not before the copy turned: no world.
        let still: Vec<_> = pairs.iter().map(|(w, c)| { let mut c = *c; let mut w = *w; for i in 0..3 { for j in 0..3 { c.m[i][j] = pairs[0].1.m[i][j]; w.m[i][j] = pairs[0].0.m[i][j]; } } (w, c) }).collect();
        assert!(fit_world(&still, false).is_none() && fit_world(&still, true).is_none());
    }

    /// Batch 1207: VRChat's world is learnt from a hold at a person's pace (the hand never still: 0.1-0.3 m/s, turning up to 80°/s), and the copy
    /// then sits on VRChat's panel to the millimetre; pairs of another hold (another offset) are not mixed in.
    #[test]
    fn a_hold_at_a_human_pace_learns_vrchat_s_world_and_puts_the_copy_on_its_panel() {
        let world = World { yaw: 2.1, scale: 0.925, at: [5.0, -0.3, 2.0] };
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        // VRChat laid its panel 3 cm and 4° from where the copy did (an opening's error, or a take a frame apart).
        let truth_lying = then(&then(&panel, &moved_by([0.02, -0.018, 0.012])), &rotation_about([0.2, 1.0, 0.1], 4f32.to_radians()));
        let hand = |t: f32| {
            let mut m = then(&rotation_about([0.3, 1.0, 0.2], 0.5 * (1.3 * t).sin()), &rotation_about([1.0, 0.0, 0.3], 0.4 * (1.7 * t).sin()));
            let at = [0.12 * (1.6 * t).sin(), 1.32 + 0.06 * (2.3 * t).sin(), -0.31 + 0.05 * ((1.9 * t).cos() - 1.0)];
            for i in 0..3 {
                m.m[i][3] = at[i];
            }
            m
        };
        let clock = std::time::Instant::now();
        let at = |ms: u64| clock + std::time::Duration::from_millis(ms);
        let mut reckon = Reckon::lying_at(panel);
        let mut resync = Resync::default();
        let on_hand_true = then(&undone(&hand(0.011)), &truth_lying);
        let mut frames = std::collections::VecDeque::new();
        let mut learnt = None;
        let mut fastest = 0.0f32;
        for ms in 0..6000u64 {
            let t = ms as f32 / 1000.0;
            if ms % 14 == 0 && ms >= 11 {
                // VRChat's frame: its panel on the hand, said 30 ms later.
                frames.push_back((ms + 30, osc_of(&world, &then(&hand(t), &on_hand_true))));
            }
            if ms % 11 == 0 {
                let hands = [None, Some(hand(t))];
                let grips = [false, ms >= 11];
                let (f, h) = reckon.step_at(at(ms), hands, grips, [false; 2]);
                resync.turn(at(ms), f, hands, grips, &h);
                if ms > 0 {
                    let d = sub(column(&hand(t), 3), column(&hand(t - 0.011), 3));
                    fastest = fastest.max(dot(d, d).sqrt() / 0.011);
                }
            }
            while frames.front().is_some_and(|(due, _)| *due <= ms) {
                let (_, pose) = frames.pop_front().unwrap();
                if let Some(Resynced::Learnt { offset, residual_m }) = resync.heard(at(ms), pose, PLAIN, &mut reckon) {
                    reckon.shift(offset, None);
                    resync.shifted();
                    learnt.get_or_insert((ms, residual_m));
                }
            }
        }
        assert_eq!(reckon.held_hand(), Some(1));
        let (when, residual) = learnt.expect("VRChat's world learnt from the hold");
        println!("learnt at {when} ms, residual {:.2} mm; the hand's fastest {fastest:.2} m/s", residual * 1000.0);
        assert!(fastest > 0.2, "{fastest} m/s: not a person's pace");
        let now = reckon.where_now([None, Some(hand(6.0))]).unwrap();
        let truth = then(&hand(6.0), &on_hand_true);
        let tr: f32 = (0..3).map(|k| dot(column(&truth, k), column(&now, k))).sum();
        let deg = ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees();
        assert!(apart(&now, &truth) < 0.003, "{:.1} mm from VRChat's panel", apart(&now, &truth) * 1000.0);
        println!("the copy {:.2} mm and {deg:.2}° from VRChat's panel", apart(&now, &truth) * 1000.0);
        // Let go: the hold's pairs are not kept for the next.
        let (f, h) = reckon.step_at(at(6011), [None, Some(hand(6.011))], [false, false], [false; 2]);
        resync.turn(at(6011), f, [None, Some(hand(6.011))], [false, false], &h);
        assert!(resync.pairs.is_empty());
    }

    /// Batch 1207 (sandbox): the camera taken and turned about one axis only (a grab pitching it up) while it moved. The copy's offset along
    /// that axis cannot be told from such poses; the fit learnt 337 m with a 0 mm residual and the tools flew off. Now no world is learnt from
    /// them, or one whose offset stays where the copy can be.
    #[test]
    fn a_turn_about_one_axis_learns_no_wild_offset() {
        let world = World { yaw: 1.2, scale: 1.0, at: [-8.7, -0.22, -6.85] };
        let offset = [0.012, -0.045, 0.004];
        let base = facing([0.0, 1.2, -0.3], [0.0, 1.65, 0.0]);
        let mut pairs = Vec::new();
        for i in 0..20 {
            let t = i as f32 / 19.0;
            let mut copy = then(&base, &rotation_about([1.0, 0.0, 0.0], 0.6 * t));
            for (k, v) in [-0.17 + 0.22 * t, 1.17 + 0.28 * t, -0.18 - 0.2 * t].into_iter().enumerate() {
                copy.m[k][3] = v;
            }
            let truth = then(&copy, &moved_by(offset));
            pairs.push((world.to_world(&truth), copy));
        }
        for places_only in [false, true] {
            if let Some((_, found, _)) = fit_world(&pairs, places_only) {
                assert!(dot(found, found).sqrt() <= OWN_OFFSET_MAX_M, "{found:?}");
            }
        }
    }

    /// Batch 1207 review: the same hand movements fit the same wherever the play space's origin lies (its poses metres, or tens of metres,
    /// from it): the solve's check is not tripped by where the room is.
    #[test]
    fn a_play_space_far_from_its_origin_fits_as_near_it() {
        let world = World { yaw: -0.4, scale: 1.0, at: [12.0, 0.5, -30.0] };
        let offset = [0.01, -0.03, 0.006];
        for room in [[0.0f32, 0.0, 0.0], [3.5, 0.0, -2.5], [50.0, 0.0, 0.0], [-40.0, 0.0, 35.0]] {
            let mut pairs = Vec::new();
            for i in 0..12 {
                let a = i as f32 * 0.55;
                let at = [room[0] + 0.06 * a.sin(), 1.2 + 0.04 * a.cos(), room[2] - 0.3 + 0.03 * (2.0 * a).sin()];
                let axis = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]][i % 3];
                let copy = then(&facing(at, [room[0], 1.65, room[2]]), &rotation_about(axis, if i % 2 == 0 { 0.6 } else { -0.6 }));
                let truth = then(&copy, &moved_by(offset));
                pairs.push((world.to_world(&truth), copy));
            }
            let (fit, found, residual) = fit_world(&pairs, false).unwrap_or_else(|| panic!("no fit with the room at {room:?}"));
            assert!((fit.yaw - world.yaw).abs() < 2e-3 && (fit.scale - world.scale).abs() < 2e-3, "{room:?} {fit:?}");
            assert!((0..3).all(|k| (found[k] - offset[k]).abs() < 3e-3) && residual < 2e-3, "{room:?} {found:?} {residual}");
        }
    }

    fn rotation_about(axis: [f32; 3], angle: f32) -> Matrix34 {
        let a = unit(axis).unwrap();
        let (s, c) = angle.sin_cos();
        let t = 1.0 - c;
        Matrix34 { m: [
            [t * a[0] * a[0] + c, t * a[0] * a[1] - s * a[2], t * a[0] * a[2] + s * a[1], 0.0],
            [t * a[0] * a[1] + s * a[2], t * a[1] * a[1] + c, t * a[1] * a[2] - s * a[0], 0.0],
            [t * a[0] * a[2] - s * a[1], t * a[1] * a[2] + s * a[0], t * a[2] * a[2] + c, 0.0],
        ] }
    }

    /// The copy took the panel where VRChat did not: VRChat's poses (the panel lying still while the hand moves) put it back down where
    /// VRChat's lies, within two poses; and VRChat carried it while ours lay: put in that hand.
    #[test]
    fn vrchat_s_pose_puts_the_copy_back_on_its_panel() {
        let world = World { yaw: 0.7, scale: 0.925, at: [3.0, 0.1, -2.0] };
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let hand = |x: f32| Some(Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 1.32], [0.0, 0.0, 1.0, -0.31]] });
        let clock = std::time::Instant::now();
        let ms = |v: u64| clock + std::time::Duration::from_millis(v);
        let pose_of = |p: &Matrix34| -> [f32; 6] {
            // Back to VRChat's OSC: Unity's axes and Euler angles (Y, X, Z).
            let w = world.to_world(p);
            let r = |i: usize, j: usize| w.m[i][j] * if (i == 2) != (j == 2) { -1.0 } else { 1.0 };
            let x = (-r(1, 2)).asin();
            let y = r(0, 2).atan2(r(2, 2));
            let z = r(1, 0).atan2(r(1, 1));
            [w.m[0][3], w.m[1][3], -w.m[2][3], x.to_degrees(), y.to_degrees(), z.to_degrees()]
        };
        // Ours took it with the right hand; VRChat's stayed lying.
        let mut reckon = Reckon::lying_at(panel);
        let mut resync = Resync::with_world(world);
        let mut t = 0;
        for x in [0.0f32, 0.0] {
            let (f, h) = reckon.step_at(ms(t), [None, hand(x)], [false, t > 0], [false; 2]);
            resync.turn(ms(t), f, [None, hand(x)], [false, t > 0], &h);
            t += 11;
        }
        assert_eq!(reckon.held_hand(), Some(1));
        let mut put = None;
        for i in 0..40u64 {
            t += 11;
            let x = 0.004 * i as f32;
            let (f, h) = reckon.step_at(ms(t), [None, hand(x)], [false, true], [false; 2]);
            resync.turn(ms(t), f, [None, hand(x)], [false, true], &h);
            if i % 2 == 0 && i > 4 {
                // VRChat sends a pose only when it moves; here it moves a hair (its own jitter), lying where it was.
                let mut lying = panel;
                lying.m[1][3] += 0.0001 * (i % 4) as f32;
                if let Some(Resynced::Put { held, .. }) = resync.heard(ms(t) + OSC_POSE_LATE, pose_of(&lying), PoseOptions { smooth: Some(false), level: Some(false) }, &mut reckon) {
                    put = Some(held);
                    break;
                }
            }
        }
        assert_eq!(put, Some(None), "put down where VRChat's lies");
        let now = reckon.where_now([None, hand(0.2)]).unwrap();
        assert!(apart(&now, &panel) < 0.002, "{:.1} mm", apart(&now, &panel) * 1000.0);
    }

    /// VRChat's OSC pose of a panel in `world` (Unity's axes and Euler angles, Y then X then Z): what [`unity_pose`] reads back.
    fn osc_of(world: &World, p: &Matrix34) -> [f32; 6] {
        let w = world.to_world(p);
        let r = |i: usize, j: usize| w.m[i][j] * if (i == 2) != (j == 2) { -1.0 } else { 1.0 };
        let x = (-r(1, 2)).asin();
        let y = r(0, 2).atan2(r(2, 2));
        let z = r(1, 0).atan2(r(1, 1));
        [w.m[0][3], w.m[1][3], -w.m[2][3], x.to_degrees(), y.to_degrees(), z.to_degrees()]
    }

    const PLAIN: PoseOptions = PoseOptions { smooth: Some(false), level: Some(false) };

    /// Round 3 (patterns-2's turn 3, 12:08:11): VRChat's silence puts a take down only while the holding controller carries the copy and
    /// nothing confirmed the hold. Our own move of the copy with the hand still (the lab's, a put's) is no carry, and a hold VRChat or the
    /// marks confirmed is not dropped; an unconfirmed hold the hand carries while VRChat says nothing still is.
    #[test]
    fn a_silence_puts_down_only_an_unconfirmed_hold_the_controller_carried() {
        let world = World { yaw: 1.2, scale: 0.925, at: [-8.7, -0.22, -6.85] };
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let hand_at = |x: f32| moved_by([x, 1.32, -0.31]);
        let clock = std::time::Instant::now();
        let at = |ms: u64| clock + std::time::Duration::from_millis(ms);
        for (ours, carried, confirmed, put_down) in [(true, false, false, false), (false, true, true, false), (false, true, false, true)] {
            let mut reckon = Reckon::lying_at(panel);
            let mut resync = Resync::with_world(world);
            let mut silenced = false;
            for ms in (11..3000u64).step_by(11) {
                // VRChat says where its panel lies at 0.1 s; the right hand takes it at 0.3 s, and carries it at 1 m/s from 1 s on, 30 cm.
                let x = if carried && ms > 1000 { ((ms - 1000) as f32 / 1000.0).min(0.3) } else { 0.0 };
                let hands = [None, Some(hand_at(x))];
                let grips = [false, ms >= 300];
                let (f, h) = reckon.step_at(at(ms), hands, grips, [false; 2]);
                resync.turn(at(ms), f, hands, grips, &h);
                if ms == 110 {
                    resync.heard(at(ms), osc_of(&world, &panel), PLAIN, &mut reckon);
                }
                if h.taken.is_some() {
                    assert_eq!(reckon.held_hand(), Some(1), "taken");
                    resync.confirmed = confirmed;
                }
                if ours && ms == 1001 {
                    reckon.shift([0.04, 0.0, 0.0], None);
                }
                silenced |= matches!(resync.settle(at(ms), &mut reckon), Some(Resynced::Silence));
            }
            let case = (ours, carried, confirmed);
            assert_eq!(silenced, put_down, "{case:?}");
            assert_eq!(reckon.held_hand().is_none(), put_down, "{case:?}");
        }
    }

    /// N4N0's marks put the copy on VRChat's panel: a world saying the copy is centimetres off is a fit of too few places, never learnt
    /// (the sandbox, 2026-12-06: the copy moved 25 cm by one, and the next press found no marks); the same poses with no measure are.
    #[test]
    fn after_the_marks_measured_the_copy_a_world_that_moves_it_is_not_learnt() {
        let world = World { yaw: 1.2, scale: 0.925, at: [-8.7, -0.22, -6.85] };
        let offset = [0.06, 0.04, 0.24];
        let clock = std::time::Instant::now();
        let ms = |v: u64| clock + std::time::Duration::from_millis(v);
        let run = |measured: bool| {
            let mut reckon = Reckon::lying_at(facing([0.0, 1.2, -0.3], [0.0, 1.65, 0.0]));
            let mut resync = Resync::default();
            if measured {
                resync.repositioned();
            }
            let mut learnt = None;
            for i in 0..20u64 {
                let a = i as f32 * 0.3;
                let copy = then(&facing([0.2 * a.sin(), 1.2 + 0.1 * a.cos(), -0.3 + 0.05 * (2.0 * a).sin()], [0.0, 1.65, 0.0]), &rotation_about([0.3, 1.0, 0.2], 0.4 * a.sin()));
                let t = 1000 + 50 * i;
                resync.turn(ms(t), Some(copy), [None, None], [false, false], &Happened::default());
                if let Some(r @ Resynced::Learnt { .. }) = resync.sample(ms(t) + OSC_POSE_LATE, osc_of(&world, &then(&copy, &moved_by(offset))), false, None, &mut reckon) {
                    if learnt.is_none() {
                        learnt = Some(r);
                    }
                }
            }
            (learnt, resync.world.is_some(), resync.unlearnt)
        };
        let (learnt, world_kept, _) = run(false);
        assert!(matches!(learnt, Some(Resynced::Learnt { .. })) && world_kept, "{learnt:?}");
        let (learnt, world_kept, unlearnt) = run(true);
        assert!(learnt.is_none() && !world_kept && unlearnt > 0, "{learnt:?}");
    }

    /// A held camera still at two places (the sandbox, 2026-12-06: stopped twice after carries): VRChat's poses, a millimetre off the copy's
    /// as its frame time makes them, fit a world to a millimetre with any offset, as two places leave the fit one unknown short (it put the
    /// copy 25 cm off at 1.3 mm). Never learnt at fewer than three places apart, marks or not; learnt, and right, at the third.
    #[test]
    fn a_world_is_never_learnt_from_fewer_than_three_places_apart() {
        let world = World { yaw: 1.2, scale: 0.925, at: [-8.7, -0.22, -6.85] };
        let eye = [0.0, 1.65, 0.0];
        let places = [
            facing([0.20, 1.30, -0.30], eye),
            then(&facing([0.05, 1.40, -0.35], eye), &rotation_about([0.3, 1.0, 0.2], 0.45)),
            then(&facing([-0.10, 1.22, -0.28], eye), &rotation_about([1.0, 0.2, 0.0], -0.35)),
        ];
        let clock = std::time::Instant::now();
        let ms = |v: u64| clock + std::time::Duration::from_millis(v);
        let mut reckon = Reckon::lying_at(places[0]);
        let mut resync = Resync { log_from: Some(clock), ..Resync::default() };
        let mut learnt = None;
        for i in 0..60u64 {
            let (place, k) = ((i / 20) as usize, i as f32);
            // The hand's tremor: half a millimetre and a tenth of a degree.
            let copy = then(&places[place], &then(&moved_by([0.0005 * (1.3 * k).sin(), 0.0005 * (0.7 * k).cos(), 0.0]), &rotation_about([0.0, 1.0, 0.0], 0.0017 * (0.9 * k).sin())));
            // VRChat's pose of it: a millimetre and a tenth of a degree off (its frame time against ours).
            let mut osc = osc_of(&world, &copy);
            for (n, by) in [0.001 * (2.1 * k).sin(), 0.001 * (1.7 * k).cos(), 0.0008 * (3.1 * k).sin(), 0.1 * (1.1 * k).sin(), 0.1 * (0.6 * k).cos(), 0.1 * (2.3 * k).sin()].into_iter().enumerate() {
                osc[n] += by;
            }
            let t = 1000 + 50 * i;
            resync.turn(ms(t), Some(copy), [None, None], [false, false], &Happened::default());
            if let Some(Resynced::Learnt { offset, residual_m }) = resync.sample(ms(t) + OSC_POSE_LATE, osc, false, None, &mut reckon) {
                if learnt.is_none() {
                    learnt = Some((i, offset, residual_m));
                }
            }
            assert!(place == 2 || resync.world.is_none(), "learnt at pose {i}, the copy at {} place(s)", place + 1);
        }
        let refused: Vec<f32> = resync.log.iter().filter(|(_, what, _)| *what == "unlearnt").map(|(_, _, by)| *by * 1000.0).collect();
        eprintln!("two places: {} worlds refused, moving the copy {:.0}-{:.0} mm; then learnt {learnt:?}", refused.len(), refused.iter().copied().fold(f32::MAX, f32::min), refused.iter().copied().fold(0.0, f32::max));
        assert!(!refused.is_empty() && resync.unlearnt as usize == refused.len(), "the two places' fits were met, and refused");
        let (at, offset, _) = learnt.expect("learnt at the third place");
        assert!(at >= 40, "learnt at pose {at}");
        assert!(dot(offset, offset).sqrt() < 0.02, "the copy is right: offset {offset:?}");
    }

    /// Held still after a move: VRChat's last pose is exact, and the copy is put on it to the millimetre (it was 6 mm off, VRChat's frame time
    /// against ours); while VRChat's world moves (walking, turning) its poses move the world, not the copy; a teleport's jump too.
    #[test]
    fn still_it_settles_exactly_and_walking_or_a_teleport_moves_the_world_not_the_copy() {
        let world = World { yaw: 0.4, scale: 0.925, at: [2.0, 0.1, -1.0] };
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let hand = |x: f32| Some(Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 1.32], [0.0, 0.0, 1.0, -0.31]] });
        let clock = std::time::Instant::now();
        let ms = |v: u64| clock + std::time::Duration::from_millis(v);
        let mut reckon = Reckon::lying_at(panel);
        let mut resync = Resync::with_world(world);
        let (f, h) = reckon.step_at(ms(0), [None, hand(0.0)], [false, false], [false; 2]);
        resync.turn(ms(0), f, [None, hand(0.0)], [false, false], &h);
        let (f, h) = reckon.step_at(ms(11), [None, hand(0.0)], [false, true], [false; 2]);
        resync.turn(ms(11), f, [None, hand(0.0)], [false, true], &h);
        // VRChat's panel is 6 mm to the side of ours, held: its pose says so once the hand is still.
        let mut vrchat = panel;
        vrchat.m[0][3] += 0.006;
        let mut t = 11;
        for _ in 0..40 {
            t += 11;
            let (f, h) = reckon.step_at(ms(t), [None, hand(0.0)], [false, true], [false; 2]);
            resync.turn(ms(t), f, [None, hand(0.0)], [false, true], &h);
            if t == 33 {
                resync.heard(ms(t), osc_of(&world, &vrchat), PLAIN, &mut reckon);
            }
            resync.settle(ms(t), &mut reckon);
        }
        assert!(apart(&reckon.where_now([None, hand(0.0)]).unwrap(), &vrchat) < 0.0005, "settled on VRChat's");
        assert_eq!(reckon.held_hand(), Some(1));
        // Walking: VRChat's world slides 30 cm under the room; told so, the copy stays where it is in the room.
        resync.world_moving(ms(t + 400));
        let moved = World { at: add(world.at, [0.3, 0.0, 0.1]), yaw: world.yaw + 0.2, ..world };
        let before = reckon.where_now([None, hand(0.0)]).unwrap();
        for _ in 0..3 {
            t += 11;
            let (f, h) = reckon.step_at(ms(t), [None, hand(0.0)], [false, true], [false; 2]);
            resync.turn(ms(t), f, [None, hand(0.0)], [false, true], &h);
            assert!(!matches!(resync.heard(ms(t + 30), osc_of(&moved, &vrchat), PLAIN, &mut reckon), Some(Resynced::Put { .. })));
        }
        assert!(apart(&reckon.where_now([None, hand(0.0)]).unwrap(), &before) < 1e-6, "walking moved the world, not the copy");
        let learnt = resync.world.unwrap();
        assert!((learnt.yaw - moved.yaw).abs() < 1e-3 && apart(&learnt.to_room(&moved.to_world(&vrchat)), &vrchat) < 0.002, "{learnt:?}");
        // A teleport (no word from VRChat's velocity): its pose jumps 2 m with the copy still: the world moved again.
        t += 1000;
        let jumped = World { at: add(moved.at, [2.0, 0.0, 0.0]), ..moved };
        for k in 0..3 {
            t += 11;
            let (f, h) = reckon.step_at(ms(t), [None, hand(0.0)], [false, true], [false; 2]);
            resync.turn(ms(t), f, [None, hand(0.0)], [false, true], &h);
            let r = resync.heard(ms(t + 30), osc_of(&jumped, &vrchat), PLAIN, &mut reckon);
            if k == 0 {
                assert_eq!(r, Some(Resynced::WorldMoved));
            }
        }
        assert!(apart(&reckon.where_now([None, hand(0.0)]).unwrap(), &before) < 0.001, "the teleport moved the world, not the copy");
    }

    /// Round 1's review [10]: let go where VRChat did not let go (or a take it ignored), the copy lies at a place VRChat never said; walking
    /// then re-anchored VRChat's world to it and the wrong place became self-consistent. Now the world is dropped instead, and nothing moves.
    #[test]
    fn walking_never_anchors_vrchat_s_world_to_a_lying_copy_it_never_confirmed() {
        let world = World { yaw: 0.4, scale: 0.925, at: [2.0, 0.1, -1.0] };
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let far = |x: f32| Some(Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.4]] });
        let clock = std::time::Instant::now();
        let ms = |v: u64| clock + std::time::Duration::from_millis(v);
        let mut reckon = Reckon::lying_at(panel);
        let mut resync = Resync::with_world(world);
        // A press out of reach (ignored by our rules) — VRChat may have decided otherwise.
        let (f, h) = reckon.step_at(ms(0), [None, far(0.5)], [false, false], [false; 2]);
        resync.turn(ms(0), f, [None, far(0.5)], [false, false], &h);
        resync.turn(ms(11), f, [None, far(0.5)], [false, false], &Happened { ignored: Some(1), ..Default::default() });
        assert!(!resync.confirmed);
        // Walking: VRChat's pose of a panel 20 cm away from our copy.
        resync.world_moving(ms(500));
        let mut elsewhere = panel;
        elsewhere.m[0][3] += 0.2;
        let r = resync.heard(ms(60), osc_of(&world, &elsewhere), PLAIN, &mut reckon);
        assert_eq!(r, Some(Resynced::WorldMoved));
        assert!(resync.world.is_none(), "not re-anchored to an unconfirmed lying copy");
        assert!(apart(&reckon.where_now([None, far(0.5)]).unwrap(), &panel) < 1e-6);
        // Once VRChat agreed with a lying copy, walking re-anchors as before.
        let mut resync = Resync::with_world(world);
        let mut reckon = Reckon::lying_at(panel);
        let mut t = 0;
        for _ in 0..30 {
            t += 11;
            let (f, h) = reckon.step_at(ms(t), [None, far(0.5)], [false, false], [false; 2]);
            resync.turn(ms(t), f, [None, far(0.5)], [false, false], &h);
            if t == 33 {
                resync.heard(ms(t), osc_of(&world, &panel), PLAIN, &mut reckon);
            }
        }
        assert!(resync.confirmed);
        resync.world_moving(ms(t + 400));
        let moved = World { at: add(world.at, [0.3, 0.0, 0.1]), ..world };
        assert_eq!(resync.heard(ms(t + 30), osc_of(&moved, &panel), PLAIN, &mut reckon), Some(Resynced::WorldMoved));
        assert!(resync.world.is_some());
    }

    /// Auto Level on: VRChat's pose stays level while the hand rolls (its place still on it); the copy keeps the hand's turn.
    #[test]
    fn under_auto_level_only_vrchat_s_place_is_used() {
        let world = World { yaw: 0.0, scale: 1.0, at: [0.0; 3] };
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let rolled = then(&panel, &rotation_about([0.0, 0.0, 1.0], 0.5));
        let clock = std::time::Instant::now();
        let ms = |v: u64| clock + std::time::Duration::from_millis(v);
        let mut reckon = Reckon::lying_at(rolled);
        let mut resync = Resync::with_world(world);
        for t in [0u64, 11, 22, 33, 44] {
            let (f, h) = reckon.step_at(ms(t), [None, None], [false; 2], [false; 2]);
            resync.turn(ms(t), f, [None, None], [false; 2], &h);
            let r = resync.heard(ms(t + 30), osc_of(&world, &panel), PoseOptions { smooth: Some(false), level: Some(true) }, &mut reckon);
            assert!(!matches!(r, Some(Resynced::Put { .. })), "{r:?}");
        }
        assert!(turned(&reckon.where_now([None, None]).unwrap(), &rolled) < 0.01);
    }

    /// One measure of the copy against VRChat's panel: when (s), at its middle and its worst corner (m), its turn (degrees).
    #[derive(Clone, Copy, Debug)]
    struct Off {
        t: f32,
        centre: f32,
        corner: f32,
        deg: f32,
    }

    fn off(t: f32, copy: &Matrix34, truth: &Matrix34) -> Off {
        let corner = [(-1.0f32, -1.0f32), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)].iter().map(|(sx, sy)| {
            let local = [sx * GRAB_BOX[1], sy * GRAB_BOX[3], 0.0];
            let d = sub(add(column(copy, 3), turn(copy, local)), add(column(truth, 3), turn(truth, local)));
            dot(d, d).sqrt()
        }).fold(0.0f32, f32::max);
        Off { t, centre: apart(copy, truth), corner, deg: turned(copy, truth) }
    }

    /// Replays a run recorded in the sandbox (2026-12-01 and 12-02: the hands as SteamVR gave them, VRChat's grips' pulls, VRChat's own pose of
    /// its panel as it came) through the copy, before and after batch 1201 G, and measures it against VRChat's panel: at each rest, and at each
    /// pose VRChat sent while moving (its frame matched to ours within [`MATCH_SPREAD`], as the re-sync does, and at a fixed [`OSC_POSE_LATE`]).
    fn replay(path: &std::path::Path, after: bool) -> (Vec<Off>, Vec<Off>, Vec<Off>) {
        replay_with(path, after, false, false).0
    }

    /// [`replay`], with the teleport rule off when asked; and what the re-sync did. `live`: as in a person's session (round 5), VRChat's world
    /// not given but learnt, and VRChat's Smooth Movement and Auto Level not known (it says them only when they change).
    /// `known`: with `live`, VRChat's switches known as it had them (read from its OSCQuery tree, round 5) rather than not known.
    fn replay_with(path: &std::path::Path, after: bool, no_jump: bool, live: bool) -> ((Vec<Off>, Vec<Off>, Vec<Off>), Vec<(f64, &'static str, f32)>) {
        replay_live(path, after, no_jump, live, false)
    }

    fn replay_live(path: &std::path::Path, after: bool, no_jump: bool, live: bool, known: bool) -> ((Vec<Off>, Vec<Off>, Vec<Off>), Vec<(f64, &'static str, f32)>) {
        use super::super::vrchat_grip::{Click, Grips};
        let data: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let w = &data["world"];
        let world = World { yaw: w["yaw"].as_f64().unwrap() as f32, scale: w["scale"].as_f64().unwrap() as f32, at: std::array::from_fn(|i| w["at"][i].as_f64().unwrap() as f32) };
        let clicks: [Option<Click>; 2] = std::array::from_fn(|h| Some(Click { take: data["clicks"]["take"][h].as_f64().unwrap() as f32, let_go: data["clicks"]["let_go"][h].as_f64().unwrap() as f32 }));
        let start = m(&data["start"]["panel"]);
        let clock = std::time::Instant::now();
        let at = |t: f64| clock + std::time::Duration::from_secs_f64(t);
        let frames = data["frames"].as_array().unwrap();
        let hands_of = |f: &Value| [Some(m(&f["h"][0])), Some(m(&f["h"][1]))];
        let mut reckon = Reckon { rules_before: !after, ..Reckon::lying_at(start) };
        let mut grips = Grips::default();
        let pulls = |f: &Value| [Some(f["p"][0].as_f64().unwrap() as f32), Some(f["p"][1].as_f64().unwrap() as f32)];
        let first = grips.step(pulls(&frames[0]), clicks, [false; 2]);
        if let Some(h) = data["start"]["held"].as_u64() {
            reckon.put(Some(h as usize), start, hands_of(&frames[0])[h as usize]);
        }
        reckon.step_at(at(0.0), hands_of(&frames[0]), first, [false; 2]);
        let mut resync = if live { Resync::default() } else { Resync::with_world(world) };
        resync.no_jump = no_jump;
        resync.log_from = Some(clock);
        let osc = data["osc"].as_array().unwrap();
        let mut next = 0;
        let said_moved: Vec<f64> = data["moved"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
        let eyes: Vec<(f64, f32)> = data["eye"].as_array().map(|a| a.iter().map(|e| (e["t"].as_f64().unwrap(), e["h"].as_f64().unwrap() as f32)).collect()).unwrap_or_default();
        let (mut next_moved, mut next_eye) = (0, 0);
        let mut shown: Vec<(f64, Matrix34)> = Vec::new();
        for f in frames.iter().skip(1) {
            let t = f["t"].as_f64().unwrap();
            let hands = hands_of(f);
            let held = grips.step(pulls(f), clicks, [false; 2]);
            let (mut panel, happened) = reckon.step_at(at(t), hands, held, [false; 2]);
            if after {
                resync.turn(at(t), panel, hands, held, &happened);
                // VRChat's word that its world moves, and its eye height, as the overlay gets them.
                while next_moved < said_moved.len() && said_moved[next_moved] <= t {
                    resync.world_moving(at(said_moved[next_moved] + 0.4));
                    next_moved += 1;
                }
                while next_eye < eyes.len() && eyes[next_eye].0 <= t {
                    resync.eye_height(eyes[next_eye].1, at(eyes[next_eye].0));
                    next_eye += 1;
                }
                let mut moved = false;
                while next < osc.len() && osc[next]["t"].as_f64().unwrap() <= t {
                    let o = &osc[next];
                    let pose: [f32; 6] = std::array::from_fn(|i| o["v"][i].as_f64().unwrap() as f32);
                    let options = if live && !known { PoseOptions { smooth: None, level: None } } else { PoseOptions { smooth: Some(o["s"].as_bool().unwrap()), level: Some(false) } };
                    let r = resync.heard(at(o["t"].as_f64().unwrap()), pose, options, &mut reckon);
                    moved |= matches!(r, Some(Resynced::Put { .. } | Resynced::Settled { .. }));
                    moved |= learnt(&mut reckon, &mut resync, r);
                    next += 1;
                }
                let r = resync.settle(at(t), &mut reckon);
                moved |= matches!(r, Some(Resynced::Put { .. } | Resynced::Silence | Resynced::Settled { .. }));
                moved |= learnt(&mut reckon, &mut resync, r);
                if moved {
                    panel = reckon.where_now(hands);
                }
            }
            if let Some(p) = panel {
                shown.push((t, p));
            }
        }
        let shown_at = |t: f64| -> Option<Matrix34> {
            let i = shown.partition_point(|(s, _)| *s <= t).checked_sub(1)?;
            let (a, pa) = shown[i];
            let Some(&(b, pb)) = shown.get(i + 1) else { return Some(pa) };
            let u = ((t - a) / (b - a)) as f32;
            let mut p = if u < 0.5 { pa } else { pb };
            for k in 0..3 {
                p.m[k][3] = pa.m[k][3] + (pb.m[k][3] - pa.m[k][3]) * u;
            }
            Some(p)
        };
        let rests: Vec<Off> = data["rests"].as_array().unwrap().iter().filter_map(|r| {
            let t = r["t"].as_f64().unwrap();
            Some(off(t as f32, &shown_at(t)?, &m(&r["panel"])))
        }).collect();
        // While moving: every pose VRChat sent while its pose changed by over 2 mm since the last (Smooth Movement off).
        let (mut matched, mut fixed) = (Vec::new(), Vec::new());
        let late = OSC_POSE_LATE.as_secs_f64();
        let mut last: Option<Matrix34> = None;
        for o in osc {
            let pose: [f32; 6] = std::array::from_fn(|i| o["v"][i].as_f64().unwrap() as f32);
            let truth = world.to_room(&unity_pose(pose));
            let moving = last.is_some_and(|l| apart(&l, &truth) > 0.002);
            last = Some(truth);
            if !moving || o["s"].as_bool().unwrap() {
                continue;
            }
            let t = o["t"].as_f64().unwrap();
            if let Some(copy) = shown_at(t - late) {
                fixed.push(off(t as f32, &copy, &truth));
            }
            let spread = MATCH_SPREAD.as_secs_f64();
            if let Some(best) = (0..=16).filter_map(|k| { let tt = t - late - spread + k as f64 * spread / 8.0; shown_at(tt).map(|c| off(t as f32, &c, &truth)) }).min_by(|a, b| a.centre.total_cmp(&b.centre)) {
                matched.push(best);
            }
        }
        ((rests, matched, fixed), resync.log)
    }

    /// What the overlay does when VRChat's world was learnt: the copy moves by its own offset.
    fn learnt(reckon: &mut Reckon, resync: &mut Resync, r: Option<Resynced>) -> bool {
        let Some(Resynced::Learnt { offset, .. }) = r else { return false };
        if dot(offset, offset).sqrt() < CORRECTION_DEADBAND_M {
            return false;
        }
        reckon.shift(offset, None);
        resync.shifted();
        true
    }

    fn quantiles(v: &mut [f32]) -> (f32, f32, f32) {
        v.sort_by(f32::total_cmp);
        let q = |p: f32| v.get(((v.len() as f32 - 1.0) * p).round() as usize).copied().unwrap_or(f32::NAN);
        (q(0.5), q(0.95), q(1.0))
    }

    fn summary(offs: &[Off]) -> String {
        let (c, k, d) = (quantiles(&mut offs.iter().map(|o| o.centre * 1000.0).collect::<Vec<_>>()), quantiles(&mut offs.iter().map(|o| o.corner * 1000.0).collect::<Vec<_>>()), quantiles(&mut offs.iter().map(|o| o.deg).collect::<Vec<_>>()));
        let window = |a: f32, b: f32| { let w: Vec<f32> = offs.iter().filter(|e| e.t >= a && e.t < b).map(|e| e.centre * 1000.0).collect(); if w.is_empty() { "--".to_string() } else { format!("{:.1}", w.iter().sum::<f32>() / w.len() as f32) } };
        format!("centre mm {:.1}/{:.1}/{:.1}, corner mm {:.1}/{:.1}/{:.1}, deg {:.2}/{:.2}/{:.2} (median/p95/worst; n {}); centre at 0-5 s {}, 25-35 s {}, 110-120 s {}", c.0, c.1, c.2, k.0, k.1, k.2, d.0, d.1, d.2, offs.len(), window(0.0, 5.0), window(25.0, 35.0), window(110.0, 120.1))
    }

    fn report(path: &std::path::Path) -> String {
        let (rb, mb, fb) = replay(path, false);
        let ((ra, ma, fa), log) = replay_with(path, true, false, false);
        let ((rj, mj, _), _) = replay_with(path, true, true, false);
        let ((rl, ml, _), live_log) = replay_with(path, true, false, true);
        let learnt_at = live_log.iter().find(|l| l.1 == "learnt").map_or("never".to_string(), |l| format!("{:.1} s ({:.1} mm)", l.0, l.2 * 1000.0));
        let ((rk, mk, _), known_log) = replay_live(path, true, false, true, true);
        let known_at = known_log.iter().find(|l| l.1 == "learnt").map_or("never".to_string(), |l| format!("{:.1} s ({:.1} mm)", l.0, l.2 * 1000.0));
        let mut kinds: std::collections::BTreeMap<&str, (usize, f32)> = Default::default();
        for (_, what, by) in &log {
            let e = kinds.entry(what).or_default();
            e.0 += 1;
            e.1 = e.1.max(*by);
        }
        let first: Vec<String> = log.iter().filter(|l| l.1 != "settled").take(12).map(|l| format!("{:.1}s {} {:.0}mm", l.0, l.1, l.2 * 1000.0)).collect();
        format!("{}
  re-sync did: {kinds:?}; first: {}
  no teleport rule: at rest {}
                    moving {}
  live (world learnt, switches unknown): learnt {learnt_at}; at rest {}
                    moving {}
  live (world learnt, switches known): learnt {known_at}; at rest {}
                    moving {}
", path.display(), first.join(", "), summary(&rj), summary(&mj), summary(&rl), summary(&ml), summary(&rk), summary(&mk)) + &format!("{}\n  at rest   before: {}\n            after:  {}\n  moving    before: {}\n  (matched) after:  {}\n  moving    before: {}\n  (30 ms)   after:  {}", path.display(), summary(&rb), summary(&ra), summary(&mb), summary(&ma), summary(&fb), summary(&fa))
    }

    /// The owner's complaints, replayed (40 s of each run in the repository): fast takes and let-gos while the hand sweeps, and the two hands
    /// pressing in turn and at once. Before: the copy ends tens of centimetres from VRChat's panel and stays there; after: on it, at rest within
    /// 2 mm at its middle for most rests.
    #[test]
    fn fast_grabs_and_two_hands_stay_on_vrchat_s_panel() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/sandbox-2026-12-01");
        for run in ["sweeps-40s.json", "conflicts-40s.json"] {
            println!("{}", report(&dir.join(run)));
            let (before, _, _) = replay(&dir.join(run), false);
            let (after, _, _) = replay(&dir.join(run), true);
            let median = |e: &[Off]| quantiles(&mut e.iter().map(|o| o.centre * 1000.0).collect::<Vec<_>>()).0;
            assert!(median(&before) > 20.0, "{run}: the defect is in the recording");
            assert!(median(&after) < 3.0, "{run}: {}", summary(&after));
        }
    }

    /// The whole recordings (kept outside the repository: `ORBITERS_CAMERA_REPLAY_DIR`, batch-1201 `G-logs/replay`), for the report's table.
    #[test]
    #[ignore]
    fn the_sandbox_s_runs_replayed() {
        let Some(dir) = std::env::var_os("ORBITERS_CAMERA_REPLAY_DIR") else { return };
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            println!("{}", report(&path));
        }
    }

    /// Batch 1207: a flight recording replayed through the copy and its re-sync (`flight.rs`; FLIGHT-RECORDER.md says how):
    /// `ORBITERS_FLIGHT=<a flight folder> cargo test -p orbiters-desktop flight_replay -- --ignored --nocapture`. Reads every `*.jsonl` of
    /// the folder (the overlay's camera turns, the service's OSC), feeds the hands, grips and VRChat's camera poses through [`Reckon`] and
    /// [`Resync`] on the recording's own clock, and writes `<folder>/replay.jsonl`: each camera turn's hands, the copy and where the tools
    /// were shown as recorded, the replayed copy, and VRChat's panel in the room by the world learnt (what `cf-tools/render_replay.py` draws).
    #[test]
    #[ignore]
    fn flight_replay() {
        let Some(dir) = std::env::var_os("ORBITERS_FLIGHT").map(std::path::PathBuf::from) else { return };
        let mut lines: Vec<(u64, serde_json::Value)> = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "jsonl") || path.file_name().is_some_and(|n| n == "replay.jsonl") {
                continue;
            }
            for line in std::fs::read_to_string(&path).unwrap_or_default().lines() {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
                if let Some(t) = v.get("t").and_then(|t| t.as_u64()) {
                    lines.push((t, v));
                }
            }
        }
        lines.sort_by_key(|(t, _)| *t);
        let pose_of = |v: &serde_json::Value, key: &str| -> Option<Matrix34> {
            let a: Vec<i32> = v.get(key)?.as_array()?.iter().filter_map(|x| x.as_i64().map(|x| x as i32)).collect();
            crate::flight::unpose(&a)
        };
        let Some(t0) = lines.first().map(|(t, _)| *t) else { return };
        let clock = std::time::Instant::now();
        let at = |t: u64| clock + std::time::Duration::from_nanos(t.saturating_sub(t0));
        let mut reckon: Option<Reckon> = None;
        let mut resync = Resync::default();
        let mut options = PoseOptions::default();
        let mut out = String::new();
        let mut last_pose: Option<[f32; 6]> = None;
        let (mut turns, mut poses, mut learnt, mut puts) = (0u32, 0u32, 0u32, 0u32);
        // Round 2: the holder check as the overlay runs it (`ORBITERS_FLIGHT_HOLDER=0`: without it, as round 1 ran).
        let with_holder = std::env::var("ORBITERS_FLIGHT_HOLDER").map_or(true, |v| v != "0");
        let mut holder = super::super::camera_holder::Holder::default();
        let mut fixes: Vec<String> = Vec::new();
        let mut tilts = 0u32;
        let mut tilt_said: Option<std::time::Instant> = None;
        let mut gaps = Vec::new();
        for (t, v) in &lines {
            match v.get("k").and_then(|k| k.as_str()) {
                Some("osc") if v.get("o").and_then(|o| o.as_u64()) == Some(0) => {
                    let address = v.get("a").and_then(|a| a.as_str()).unwrap_or("");
                    let values: Vec<f32> = v.get("v").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect()).unwrap_or_default();
                    match address {
                        "/usercamera/SmoothMovement" => options.smooth = values.first().map(|v| *v != 0.0),
                        "/usercamera/AutoLevelRoll" | "/usercamera/AutoLevelPitch" => options.level = Some(options.level.unwrap_or(false) || values.first().is_some_and(|v| *v != 0.0)),
                        "/usercamera/Pose" if values.len() == 6 => {
                            let pose: [f32; 6] = std::array::from_fn(|i| values[i]);
                            last_pose = Some(pose);
                            poses += 1;
                            // The sandbox's VRChat camera at its defaults (Auto Level and Smooth Movement off): the flight records only poses.
                            holder.heard(at(*t), unity_pose(pose), options.level.or(Some(false)), options.smooth.or(Some(false)));
                            if let Some(reckon) = reckon.as_mut() {
                                match resync.heard(at(*t), pose, options, reckon) {
                                    Some(Resynced::Learnt { offset, .. }) => {
                                        reckon.shift(offset, None);
                                        resync.shifted();
                                        learnt += 1;
                                    }
                                    Some(Resynced::Put { .. } | Resynced::Settled { .. } | Resynced::Silence) => puts += 1,
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }
                Some("cam") => {
                    let hands = [pose_of(v, "cl"), pose_of(v, "cr")];
                    let g = v.get("g").and_then(|g| g.as_array()).map(|g| [g[0].as_u64() == Some(1), g.get(1).and_then(|x| x.as_u64()) == Some(1)]).unwrap_or([false; 2]);
                    let (copy, shown) = (pose_of(v, "c"), pose_of(v, "s"));
                    let reckon = match reckon.as_mut() {
                        Some(r) => r,
                        None => {
                            // Opened where the recording's copy was, held as it was held.
                            let Some(copy) = copy else { continue };
                            let mut r = Reckon::lying_at(copy);
                            if let Some(h) = v.get("held").and_then(|h| h.as_u64()).map(|h| h as usize) {
                                r.put(Some(h), copy, hands[h]);
                            }
                            reckon.insert(r)
                        }
                    };
                    let (f, h) = reckon.step_at(at(*t), hands, g, [false; 2]);
                    resync.turn(at(*t), f, hands, g, &h);
                    if with_holder {
                        use super::super::camera_holder::{fixed_room, Fix};
                        holder.turn(at(*t), hands, g, f, reckon.held_hand(), &h);
                        if let Some(fix) = holder.check(at(*t), resync.moving_now(at(*t)), false, resync.confirmed) {
                            if let Some((held, room, hand)) = fixed_room(&fix, hands) {
                                let by = f.map_or(0.0, |f| apart(&f, &room));
                                reckon.put(held, room, hand);
                                resync.corrected();
                                let why = match fix { Fix::Held { why, .. } | Fix::Lying { why, .. } => why };
                                fixes.push(format!("{:.1} s: {held:?} ({why}), moved {:.0} mm", (t - t0) as f64 / 1e9, by * 1000.0));
                            }
                        }
                        if reckon.held_hand().is_some() && tilt_said.is_none_or(|s| at(*t).saturating_duration_since(s) >= std::time::Duration::from_secs(3)) {
                            if holder.tilt_off(at(*t), None).is_some() {
                                tilts += 1;
                                tilt_said = Some(at(*t));
                            }
                        }
                    }
                    if matches!(resync.settle(at(*t), reckon), Some(Resynced::Put { .. } | Resynced::Settled { .. } | Resynced::Silence)) {
                        puts += 1;
                    }
                    let replayed = reckon.where_now(hands);
                    let vrchat = resync.world.zip(last_pose).map(|(w, p)| w.to_room(&unity_pose(p)));
                    if let (Some(a), Some(b)) = (replayed, copy) {
                        gaps.push(apart(&a, &b));
                    }
                    turns += 1;
                    let p = |m: Option<Matrix34>| m.map_or(serde_json::Value::Null, |m| serde_json::json!(m.m));
                    out.push_str(&serde_json::json!({ "t": t, "held": reckon.held_hand(), "rec_held": v.get("held"), "g": g, "l": p(hands[0]), "r": p(hands[1]), "copy": p(copy), "shown": p(shown), "replayed": p(replayed), "vrchat": p(vrchat), "ride": v.get("ride"), "u": v.get("u") }).to_string());
                    out.push('\n');
                }
                _ => {}
            }
        }
        std::fs::write(dir.join("replay.jsonl"), out).unwrap();
        gaps.sort_by(f32::total_cmp);
        let q = |f: f32| gaps.get(((gaps.len() as f32 - 1.0) * f) as usize).map_or(0.0, |g| g * 1000.0);
        println!("flight replay: {turns} camera turns, {poses} VRChat poses, world learnt {learnt}x, {puts} puts; the replayed copy from the recorded: median {:.1} mm, 95% {:.1} mm, worst {:.1} mm", q(0.5), q(0.95), q(1.0));
        println!("holder check {}: {} corrections, {tilts} tilt bursts asked", if with_holder { "on" } else { "off" }, fixes.len());
        for f in &fixes {
            println!("  {f}");
        }
    }

    #[test]
    fn camera_follow_handoff_either_way_and_hidden_receiver() {
        let t = std::time::Instant::now();
        let p = facing([0., 0., 0.], [0., 0., 1.]);
        let dt = std::time::Duration::from_millis(14);
        for h in 0..2 {
            let o = 1 - h;
            let mut r = Reckon::lying_at(p);
            let left = std::array::from_fn(|i| i == h);
            let right = std::array::from_fn(|i| i == o);
            assert_eq!(r.step_at(t, [Some(p); 2], left, [false; 2]).1.taken, Some(h));
            for hide in [None, Some(h), Some(o)] {
                let mut k = r;
                let hands = std::array::from_fn(|i| (hide != Some(i)).then_some(p));
                let (f, ev) = k.step_at(t + dt, hands, right, [false; 2]);
                assert!(f.is_some());
                if hide == Some(o) {
                    assert!(k.waiting_on_receiver());
                    assert_eq!(ev.let_go, None);
                }
                k.step_at(t + dt + dt, [Some(p); 2], right, [false; 2]);
                assert_eq!(k.held_hand(), Some(o));
            }
        }
    }

    #[test]
    fn camera_follow_room_x_can_close_the_wrong_place() {
        let data = recorded();
        let aim = data["aims"].as_array().unwrap().iter().find(|r| r["name"] == "cxc60").unwrap();
        let (panel, laser_hand) = (m(&aim["panel"]), m(&aim["hand"]));
        let mut back = undone(&panel);
        back = then(&panel, &back);
        back.m[0][3] = -0.035;
        let shown = then(&panel, &back);
        let mut r = Reckon::lying_at(panel);
        let now = std::time::Instant::now();
        r.put(Some(0), panel, Some(panel));
        assert!(on_close(&panel, r.unit(), &laser_hand));
        assert!(!on_close(&shown, r.unit(), &laser_hand));
        let mut event = r.step_grips(now, [Some(panel), Some(laser_hand)], [true, false]).1;
        r.press_on(Some(shown), [Some(panel), Some(laser_hand)], [false, true], &mut event);
        assert!(!event.closed && !r.closed());
        let aim_on_shown = then(&then(&shown, &undone(&panel)), &laser_hand);
        r.press_on(Some(shown), [Some(panel), Some(aim_on_shown)], [false, false], &mut event);
        r.press_on(Some(shown), [Some(panel), Some(aim_on_shown)], [false, true], &mut event);
        assert!(event.closed && r.closed());
    }
}
