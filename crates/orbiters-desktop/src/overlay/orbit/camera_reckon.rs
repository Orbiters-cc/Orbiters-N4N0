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
/// A grip on the way to arm's length that may have picked it up (automatic Reposition on grab): it moves nothing until VRChat's own camera
/// poses, or the avatar's marks, show the camera going with that hand. Rel4/rel5's real 275 mm pickups were 238.4–238.9 mm from this box;
/// 0.30 leaves room for tools that drifted a few centimetres (b1209).
pub const OPTICAL_LYING_TAKE: TakeRule = TakeRule { reach: 0.30, ..LYING_TAKE };
/// A pinned grip whose hand moved this long with no evidence that the camera goes with it is let go of (the tools never left their place).
/// Long enough for optical confirmation on 36 FPS reprojected headsets (where the first ~150 ms of eye frames predate the grab or miss a small crop),
/// while false grips stay pinned at their anchor the entire time.
const VERIFY_MOTION: std::time::Duration = std::time::Duration::from_millis(900);

/// The other hand's grip taking it over from the hand that holds it, and any grip in the same VRChat frame as the other hand's let-go
/// ([`REPICK_AFTER_LET_GO`]): nearer than a lying take. Fitted on 294 presses around a held panel: 96.3 % (91.2 % left out), 97.3 % outside ±3 cm.
pub const HELD_TAKE: TakeRule = TakeRule { point: [-0.0321, -0.0322, 0.0857], centre: [0.0, -0.0002, -0.0157], half: [0.1455, 0.0835, 0.0436], reach: 0.0676 };

#[derive(Clone, Copy, Debug)]
struct MissedTake {
    receiver: Matrix34,
    rule: TakeRule,
    origin: TakeOrigin,
}

#[derive(Clone, Copy, Debug)]
enum TakeOrigin {
    Room,
    GiverAtEdge(Matrix34),
    ReleaseToEdge(Matrix34),
}

impl MissedTake {
    fn receiver_still(&self, now: &Matrix34) -> bool {
        let d = sub(column(now, 3), column(&self.receiver, 3));
        let rel = then(&undone(&self.receiver), now);
        let trace = rel.m[0][0] + rel.m[1][1] + rel.m[2][2];
        dot(d, d).sqrt() <= 0.02 && ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees() <= 5.0
    }
}

/// Whether `hand`'s grip (its controller at `pose`) takes the panel by `rule`.
pub fn vrchat_takes(rule: &TakeRule, panel: &Matrix34, pose: &Matrix34, hand: usize, scale: f32) -> bool {
    // A pose SteamVR flags valid can still hold NaN or infinity: `max(0.0)` below would read NaN as "inside", and the panel would be
    // fixed to a pose that is not one.
    if !finite(pose) || !finite(panel) || !scale.is_finite() {
        return false;
    }
    let point = [if hand == 0 { -rule.point[0] } else { rule.point[0] }, rule.point[1], rule.point[2]];
    let at = add(column(pose, 3), turn(pose, point));
    let p = undone(panel);
    let local = add(turn(&p, at), column(&p, 3));
    let out: [f32; 3] = std::array::from_fn(|i| ((local[i] - rule.centre[i] * scale).abs() - rule.half[i] * scale).max(0.0));
    dot(out, out).sqrt() <= rule.reach * scale
}
fn finite(m: &Matrix34) -> bool {
    m.m.iter().flatten().all(|v| v.is_finite())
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

/// VRChat's lens is taken as back on its panel this long after its flight was last said: Flying goes off 250 ms after the flight's last pose
/// (`controller::flying`), and VRChat's own word of it comes a few of its frames later at 17 fps.
pub const LENS_LANDS: std::time::Duration = std::time::Duration::from_millis(700);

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

/// Spot in the picture as the viewer reads it, in units from the centre (y down).
/// Turning the picture to face the eyes flips its horizontal axis only. With no
/// head pose, read the face on the laser origin's side. The ray still has to hit
/// the plane ahead of the hand, even if the eyes and hand are on opposite sides.
pub fn laser_spot(panel: &Matrix34, panel_unit: f32, viewer: Option<[f32; 3]>, origin: [f32; 3], along: [f32; 3]) -> Option<[f32; 2]> {
    let normal = column(panel, 2);
    if dot(along, normal).abs() <= 1e-4 {
        return None;
    }
    let [x, y] = line_up_spot(panel, panel_unit, origin, along)?;
    // A viewer whose pose is not a number is no viewer (Astra, camera-layout-8 10: `NaN < 0` read as the front face).
    let viewer = viewer.filter(|v| v.iter().all(|c| c.is_finite()));
    let back = dot(sub(viewer.unwrap_or(origin), column(panel, 3)), normal) < 0.0;
    Some([if back { -x } else { x }, y])
}

/// Line up can be grabbed from either face. Keep the unflipped camera axes:
/// the mirrored texture seen from behind does not reverse a displacement in the room.
pub fn line_up_spot(panel: &Matrix34, unit: f32, origin: [f32; 3], direction: [f32; 3]) -> Option<[f32; 2]> {
    if !(unit.is_finite() && unit > 0.0) {
        return None;
    }
    let quad = space::Quad { transform: *panel, width: PANEL_SIZE[0] * unit, height: PANEL_SIZE[1] * unit };
    let hit = quad.plane_hit(origin, direction)?;
    let spot = [(hit.uv[0] - 0.5) * PANEL_SIZE[0], (hit.uv[1] - 0.5) * PANEL_SIZE[1]];
    spot.iter().all(|c| c.is_finite()).then_some(spot)
}

/// How near edge-on a laser may come to the panel and still drag it while lining up: about 10 degrees off its plane. Nearer, where it meets
/// the plane runs away (a ray 1/1000 off the plane met it some 50 m off: Astra, camera-layout-8 1), so the drag pauses there.
const LINE_UP_GRAZE: f32 = 0.17;

/// Where a laser drags the panel while lining up: [`line_up_spot`], but never from a laser near edge-on to it, nor past one panel's size from
/// its middle (half a panel past its edges): a spot there is a runaway, not a person's aim. None pauses the drag; the tools stay.
pub fn line_up_drag_spot(panel: &Matrix34, unit: f32, origin: [f32; 3], direction: [f32; 3]) -> Option<[f32; 2]> {
    let (normal, length) = (column(panel, 2), dot(direction, direction).sqrt());
    let normal_length = dot(normal, normal).sqrt();
    if !(length > 0.0 && normal_length > 0.0) || (dot(direction, normal) / (length * normal_length)).abs() < LINE_UP_GRAZE {
        return None;
    }
    line_up_spot(panel, unit, origin, direction).filter(|s| s[0].abs() <= PANEL_SIZE[0] && s[1].abs() <= PANEL_SIZE[1])
}

/// How far lining up may take the tools from where it found them while a drag holds them: past the 10 cm a Done keeps
/// ([`crate::camera_fits::FIT_MOST_NUDGE_M`]), so that "too far" can still be said and undone, but never out of the hand's reach.
pub const LINE_UP_REACH_M: f32 = 0.25;

/// The shift lining up leaves the tools at (`now`), brought back toward where it found them (`entry`) to [`LINE_UP_REACH_M`] at most.
pub fn line_up_within_reach(entry: [f32; 3], now: [f32; 3]) -> [f32; 3] {
    let delta = sub(now, entry);
    let distance = dot(delta, delta).sqrt();
    if !distance.is_finite() {
        return entry;
    }
    if distance <= LINE_UP_REACH_M {
        return now;
    }
    let k = LINE_UP_REACH_M / distance;
    add(entry, [delta[0] * k, delta[1] * k, delta[2] * k])
}

/// How near VRChat's X (its middle, [`CLOSE_AT`]) a laser leaves the click to VRChat alone: our camera tools beside the panel take neither
/// hover nor press from it (Enzo, 2026-11-16, picture D: one pull closed VRChat's camera and pressed our "3D of people" too). 4 cm: the
/// X's own reach (1 cm) and the whole error picture D showed before our laser followed VRChat's, so that even then the click would have been
/// VRChat's alone. Only the corner of the column's top tile nearest the X lies that near (about its inner 16 of 92 units).
pub const BY_THE_X_M: f32 = 0.04;

/// Whether a laser (`origin`, `along`) is within [`BY_THE_X_M`] of VRChat's X on the panel: a click there is VRChat's.
pub fn by_the_close(panel: &Matrix34, panel_unit: f32, viewer: Option<[f32; 3]>, origin: [f32; 3], along: [f32; 3]) -> bool {
    laser_spot(panel, panel_unit, viewer, origin, along).is_some_and(|s| (s[0] - CLOSE_AT[0]).hypot(s[1] - CLOSE_AT[1]) * panel_unit <= BY_THE_X_M)
}

/// Whether a laser from `hand` is on the panel's X.
pub fn on_close(panel: &Matrix34, panel_unit: f32, viewer: Option<[f32; 3]>, hand: &Matrix34) -> bool {
    let (o, d) = laser(hand);
    laser_spot(panel, panel_unit, viewer, o, d).is_some_and(|s| (s[0] - CLOSE_AT[0]).hypot(s[1] - CLOSE_AT[1]) <= CLOSE_RADIUS)
}

impl Fit {
    /// What a sighting of the panel where it opened (`seen`, `width_m` measured with both eyes, or the opening a later sighting implies) says of
    /// this fit, from VRChat's wrist at the opening. None when it is too far from anything VRChat does (a misreading).
    #[cfg(test)]
    pub fn from_sighting(wrist: &Matrix34, seen: &Matrix34, width_m: f32) -> Option<Fit> {
        let w = undone(wrist);
        let from_wrist = add(turn(&w, column(seen, 3)), column(&w, 3));
        let off = sub(from_wrist, FROM_WRIST);
        (dot(off, off).sqrt() <= FIT_MOST_OFF_M && (FIT_WIDTHS_M[0]..=FIT_WIDTHS_M[1]).contains(&width_m)).then_some(Fit { from_wrist, width_m, nudge_m: [0.0; 3], by_person: false, eye_height_m: None, osc_offset_m: None, turn_rad: [0.0; 3] })
    }

    /// Whether two measures are of the same panel.
    #[cfg(test)]
    pub fn agrees(&self, other: &Fit) -> bool {
        let d = sub(self.from_wrist, other.from_wrist);
        dot(d, d).sqrt() <= FIT_AGREE_M && (self.width_m / other.width_m - 1.0).abs() <= FIT_AGREE_WIDTH
    }

    /// Where the panel opens by this fit: from VRChat's wrist, facing the head, its long side level, then moved by [`Fit::nudge_m`] and turned by
    /// [`Fit::turn_rad`] in its own frame.
    pub fn opening(&self, head: &Matrix34, wrist: &Matrix34) -> Matrix34 {
        then(&then(&facing(add(column(wrist, 3), turn(wrist, self.from_wrist)), column(head, 3)), &moved_by(self.nudge_m)), &turned_by(self.turn_rad))
    }

    /// This fit, made to lay its opening at `seen` instead of `laid` (where it laid one): the difference, in the panel's own frame, joins its
    /// nudge and turn. `from_wrist` stays, so the next opening is still from the wrist and facing the head.
    pub fn moved_to(&self, laid: &Matrix34, seen: &Matrix34, width_m: f32) -> Fit {
        let own = then(&then(&moved_by(self.nudge_m), &turned_by(self.turn_rad)), &then(&undone(laid), seen));
        Fit { nudge_m: column(&own, 3), turn_rad: turn_of(&own), width_m, by_person: false, ..*self }
    }

}

/// A turn by the rotation vector `v` (radians), as a frame.
pub fn turned_by(v: [f32; 3]) -> Matrix34 {
    let angle = dot(v, v).sqrt();
    if angle < 1e-9 { return moved_by([0.0; 3]); }
    let k = [v[0] / angle, v[1] / angle, v[2] / angle];
    let (s, c) = angle.sin_cos();
    let r = |i: usize, j: usize| (if i == j { c } else { 0.0 }) + (1.0 - c) * k[i] * k[j] + s * match (i, j) {
        (0, 1) => -k[2], (0, 2) => k[1], (1, 0) => k[2], (1, 2) => -k[0], (2, 0) => -k[1], (2, 1) => k[0], _ => 0.0,
    };
    Matrix34 { m: std::array::from_fn(|i| [r(i, 0), r(i, 1), r(i, 2), 0.0]) }
}

/// The rotation vector of a frame's turn (radians): [`turned_by`] undone, for turns under half a circle.
pub fn turn_of(m: &Matrix34) -> [f32; 3] {
    let cos = ((m.m[0][0] + m.m[1][1] + m.m[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0);
    let angle = cos.acos();
    let axis = [m.m[2][1] - m.m[1][2], m.m[0][2] - m.m[2][0], m.m[1][0] - m.m[0][1]];
    let s = 2.0 * angle.sin();
    if s.abs() < 1e-6 { return [axis[0] / 2.0, axis[1] / 2.0, axis[2] / 2.0]; }
    [axis[0] * angle / s, axis[1] * angle / s, axis[2] * angle / s]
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
    /// How many corrections were made since the opening.
    pub made: u32,
}

impl Correcting {
    /// A sighting: the correction it completes, if it does; or why it says nothing.
    pub fn sighting(&mut self, reckon: &mut Reckon, seen: &Sighting) -> Result<Option<Offset>, &'static str> {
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
    /// Last stationary reference to restore if this candidate carries only the tools.
    pending_room: Option<Matrix34>,
    moved_since: Option<std::time::Instant>,
    /// First pair and last accepted packet displacement. OSC and hand have different coordinate frames.
    witness: Option<(Matrix34, Matrix34, f32, f32)>,
    /// Where the tools were before undoing a provisional carry, for the display easing.
    pub rollback_from: Option<Matrix34>,
    /// Where the tools stood while a pickup awaited its proof, once confirmed: they glide from there onto the carrying hand (no jump).
    pub glide_from: Option<Matrix34>,
    release_aim: Option<(std::time::Instant, Matrix34)>,
    /// A delayed OSC settle or outline must not overwrite an optical pickup.
    pub marks_control: bool,
    /// A grip owned by a different UI stays consumed through its release.
    occupied_grip: [bool; 2],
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
    /// Each hand's grip press judged out of VRChat's reach, while its grip stays held: the hand's pose at the press and whether it was judged
    /// a takeover of a held panel ([`HELD_TAKE`]) or a take of a lying one. Judged against where we believed the panel; a measure may show it
    /// was in reach ([`Reckon::retake`]).
    missed_take: [Option<MissedTake>; 2],
    /// The rules before batch 1201 G (a takeover from [`GRAB_REACH_M`], no same-frame repick), for replays measuring the change.
    #[cfg(test)]
    rules_before: bool,
    /// Tests' own clock ([`Reckon::tick`]).
    #[cfg(test)]
    ticked: Option<std::time::Instant>,
    /// Each hand's pose in the VRChat frame that read its grip's press this step, when known (batch 1227 B): a take is judged and laid
    /// with it rather than with the step's hands (the hand at our poll, predicted). Consumed by the step.
    pub take_hands: [Option<Matrix34>; 2],
    /// A take VRChat's own reach rule gives is carried at once (batch 1227 B): no pin at the anchor while it awaits its proof, and no
    /// timeout rollback; only N4N0's marks seeing the panel stay behind undo it ([`Reckon::put_marks`]). A let-go leaves it where it was
    /// let go. Off: the pin of b1209.
    pub optimistic: bool,
}

fn departed(a: &Matrix34, b: &Matrix34) -> bool {
    super::camera_reposition::apart_m(a, b) > 0.005 || super::camera_reposition::turned_deg(a, b) > 2.0
}

/// How far an unconfirmed hand must carry the predicted panel from `anchor` before the `VERIFY_MOTION`
/// timeout starts counting down: past both OSC (12 mm / 5°) and optical (18 mm / 5°) confirmation
/// thresholds so a gentle initial shift (6-24 mm) never kills the grip before confirmation can fire.
/// Tools stay pinned at `anchor` (0 mm travel) throughout.
fn clearly_carried(a: &Matrix34, b: &Matrix34) -> bool {
    super::camera_reposition::apart_m(a, b) > 0.025 || super::camera_reposition::turned_deg(a, b) > 6.0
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
        self.pending_room = self.pending_room.map(|room| then(&room, &step));
        self.shifted = add(self.shifted, by);
        if let Some(width) = width_m.filter(|w| (FIT_WIDTHS_M[0]..=FIT_WIDTHS_M[1]).contains(w)) {
            self.scale = width / PANEL_WIDTH_M;
        }
    }

    /// Its grip in `hand`'s frame while that hand holds it.
    pub fn held_grip(&self, hand: usize) -> Option<Matrix34> {
        self.at.filter(|_| self.held == Some(hand))
    }

    /// Held by `hand` at `grip` in that hand's frame (VRChat's world fitted again, batch 1227 D); nothing when another hand or none holds it.
    pub fn hold_at(&mut self, hand: usize, grip: Matrix34) {
        if self.held == Some(hand) && self.at.is_some() {
            self.at = Some(grip);
        }
    }

    /// Turned `by` in its own frame (about its middle): VRChat's pose showed the copy's turn off (batch 1227 D).
    pub fn turn_own(&mut self, by: &Matrix34) {
        let Some(at) = self.at else { return };
        self.at = Some(then(&at, by));
        self.last = self.last.map(|last| then(&last, by));
        self.pending_room = self.pending_room.map(|room| then(&room, by));
    }

    /// Where it really opened, as the corrections since say: what a fit is measured from ([`Fit::from_sighting`]).
    pub fn opening_known(&self) -> Option<Matrix34> {
        self.laid.map(|laid| then(&laid, &moved_by(self.shifted)))
    }

    /// The fit that lays the next openings where this one really was: the one it was laid by, moved by the corrections since in the panel's own
    /// frame (Enzo's two pictures, of two openings, had VRChat's panel at the same place in that frame within 6 mm) and as wide as it is now.
    /// None when the controller laid it (VRChat said nothing of its wrist).
    pub fn fit_now(&self) -> Option<Fit> {
        self.laid_by.map(|fit| Fit { nudge_m: add(fit.nudge_m, self.shifted), width_m: self.width_m(), by_person: false, osc_offset_m: None, ..fit })
    }

    pub fn adjustment(&self) -> ([f32; 3], f32) {
        (self.shifted, self.width_m())
    }

    pub fn restore_adjustment(&mut self, (shift, width): ([f32; 3], f32)) {
        self.shift(sub(shift, self.shifted), Some(width));
        self.shifted = shift;
    }

    pub fn line_up_candidate(&self) -> Result<Option<Fit>, super::panels::LineUpResult> {
        use super::panels::LineUpResult;
        let fit = self.fit_now();
        let nudge = fit.map_or(self.shifted, |f| f.nudge_m);
        if dot(nudge, nudge).sqrt() > crate::camera_fits::FIT_MOST_NUDGE_M {
            return Err(LineUpResult::NotSavedOverLimit);
        }
        // The person's own: how far it may be is said above, not by where a picture could have measured it.
        if fit.is_some_and(|f| !Fit { by_person: true, ..f }.sound()) {
            return Err(LineUpResult::NotSavedInvalid);
        }
        Ok(fit)
    }

    /// Finish one manual edit. A rejected edit restores the exact adjustment
    /// that was present at entry. Neither rejection nor a no-op writes a fit.
    pub fn finish_line_up(&mut self, before: Option<([f32; 3], f32)>, keep: impl FnOnce(Option<Fit>) -> super::panels::LineUpResult) -> super::panels::LineUpResult {
        use super::panels::LineUpResult;
        let Some(previous) = before else { return LineUpResult::NotSavedInvalid };
        let (shift, width) = self.adjustment();
        let delta = sub(shift, previous.0);
        let distance = dot(delta, delta).sqrt();
        // One micrometre covers round-off when the grab comes back to its start.
        let result = if distance <= 1e-6 && (width - previous.1).abs() <= 1e-6 {
            LineUpResult::Unchanged
        } else if distance > crate::camera_fits::FIT_MOST_NUDGE_M {
            LineUpResult::NotSavedOverLimit
        } else {
            self.line_up_candidate().map_or_else(|reason| reason, keep)
        };
        if !matches!(result, LineUpResult::Saved | LineUpResult::ThisOpeningOnly) && self.adjustment() != previous {
            self.restore_adjustment(previous);
        }
        result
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

    /// The fit that lays this avatar's next openings where N4N0's marks saw this one (`seen`, `width_m` wide), batch 1227: only while it still
    /// lies where it opened (no hand took it since) and VRChat's wrist laid it. None for a measure no VRChat panel could be (a misreading).
    pub fn fit_seen_where_opened(&self, seen: &Matrix34, width_m: f32) -> Option<Fit> {
        if self.taken_since_open || self.held.is_some() { return None; }
        let (laid, by) = (self.laid?, self.laid_by?);
        let fit = by.moved_to(&laid, seen, width_m);
        (dot(fit.nudge_m, fit.nudge_m).sqrt() <= crate::camera_fits::FIT_MOST_NUDGE_M && fit.sound()).then_some(fit)
    }

    /// The picture showed VRChat's panel at `room` while it still lies where it opened (`panel_spot`, batch 1235): the copy is put there, and the
    /// opening counts as laid there from now on. Where it was, and the fit that lays this avatar's next openings there (none when VRChat's wrist
    /// did not lay it, or for one no VRChat panel could have). None once a hand took it.
    pub fn found_where_opened(&mut self, room: &Matrix34) -> Option<(Matrix34, Option<Fit>)> {
        if self.taken_since_open || self.held.is_some() {
            return None;
        }
        let before = self.at?;
        let fit = self.laid.zip(self.laid_by).map(|(laid, by)| by.moved_to(&laid, room, by.width_m));
        self.put(None, *room, None);
        self.laid = Some(*room);
        self.laid_by = fit.or(self.laid_by);
        self.shifted = [0.0; 3];
        Some((before, fit.filter(Fit::sound)))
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
    pub fn held_hand(&self) -> Option<usize> {
        self.held
    }
    /// Its X was pressed: hidden until the camera opens again.
    #[cfg(test)]
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// One frame: each controller's pose (left, right), its grip and its trigger held. Where the panel is now, in the room.
    pub fn step(&mut self, hands: [Option<Matrix34>; 2], grips: [bool; 2], triggers: [bool; 2]) -> (Option<Matrix34>, Happened) {
        self.step_at(std::time::Instant::now(), hands, grips, triggers)
    }

    /// [`Reckon::step`] at `now` (a replay's own clock).
    pub fn step_at(&mut self, now: std::time::Instant, hands: [Option<Matrix34>; 2], grips: [bool; 2], triggers: [bool; 2]) -> (Option<Matrix34>, Happened) {
        self.step_viewed_at(now, hands, grips, triggers, None)
    }

    /// The head pose and hands sampled for this same frame determine which X is visible.
    pub fn step_viewed_at(&mut self, now: std::time::Instant, hands: [Option<Matrix34>; 2], grips: [bool; 2], triggers: [bool; 2], viewer: Option<[f32; 3]>) -> (Option<Matrix34>, Happened) {
        self.step_grips(now, hands, grips, triggers, viewer, false)
    }

    /// The live camera consumes menu-owned edges even if the menu closes before release.
    pub fn camera_step(&mut self, now: std::time::Instant, hands: [Option<Matrix34>; 2], grips: [bool; 2], triggers: [bool; 2], viewer: Option<[f32; 3]>, occupied: [bool; 2]) -> (Option<Matrix34>, Happened) {
        // A missed edge is also ineligible for a subsequent OSC holder guess.
        if self.at.is_some() && grips.contains(&true) {
            self.marks_control = true;
        }
        for h in 0..2 {
            self.occupied_grip[h] = grips[h] && (occupied[h] || self.occupied_grip[h]);
            if occupied[h] && grips[h] {
                self.grips[h] = true;
                self.missed_take[h] = None;
                if self.held == Some(h) {
                    if let Some(anchor) = self.pending_room.or(self.last) {
                        self.reject_carry(anchor, self.last.unwrap_or(anchor));
                    }
                }
            }
        }
        self.step_grips(now, hands, grips, triggers, viewer, true)
    }

    fn step_grips(&mut self, now: std::time::Instant, hands: [Option<Matrix34>; 2], grips: [bool; 2], triggers: [bool; 2], viewer: Option<[f32; 3]>, verify: bool) -> (Option<Matrix34>, Happened) {
        let mut happened = Happened::default();
        let (was_grips, was_triggers) = (self.grips, self.triggers);
        self.grips = grips;
        self.triggers = triggers;
        for h in 0..2 {
            if !grips[h] || self.missed_take[h].is_some_and(|edge| {
                hands[h].is_none_or(|pose| !edge.receiver_still(&pose))
                    || (matches!(edge.origin, TakeOrigin::GiverAtEdge(_)) && hands[1 - h].is_none())
            }) {
                self.missed_take[h] = None;
            }
        }
        let take_hands = std::mem::take(&mut self.take_hands);
        // The hand a press is judged and laid with: as the VRChat frame that read it had it, when known.
        let taking = |h: usize| take_hands[h].or(hands[h]);
        let Some(at) = self.at else { return (None, happened) };
        let pinned = self.pending_room.filter(|_| self.grips == [true; 2]);
        let mut room = match (pinned, self.held) {
            (Some(anchor), _) => anchor,
            (None, Some(hand)) => match hands[hand] {
                Some(pose) => then(&pose, &at),
                // Out of tracking for a moment: where it last was, still held.
                None if verify && self.pending_room.is_some() => self.last.unwrap_or(at),
                None => return (self.last, happened),
            },
            (None, None) => at,
        };
        // A grip still awaiting its proof holds nothing yet: the other hand's press is judged as on the panel lying where the tools stand
        // (VRChat's takeover reach is shorter than a lying panel's, and the first grip may have been a wrist-menu grip: b1209).
        if verify {
            if let (Some(hand), Some(anchor)) = (self.held, self.pending_room) {
                if grips[1 - hand] && !was_grips[1 - hand] {
                    self.held = None;
                    self.at = Some(anchor);
                    self.pending_room = None;
                    self.moved_since = None;
                    self.witness = None;
                    room = anchor;
                }
            }
        }
        if let Some(hand) = self.held {
            let other = 1 - hand;
            let pressed = grips[other] && !was_grips[other];
            // Before the first measured stop a genuine carry can already have
            // reached the other hand. Either endpoint may start a new search.
            let take_at = |pose: &Matrix34| {
                if vrchat_takes(&HELD_TAKE, &room, pose, other, self.scale()) { Some(room) }
                else { self.search_aim(hands).filter(|crop| vrchat_takes(&HELD_TAKE, crop, pose, other, self.scale())) }
            };
            // The receiver pressed in the release poll. VRChat uses the held panel's reach here, just as on a press one poll after release,
            // and the same re-grip guard: a hand that let go of it less than REGRIP_LOST ago does not get it back by pressing again.
            let regrip = self.let_go_at[other].is_some_and(|at| now.saturating_duration_since(at) < REGRIP_LOST);
            let receiver = if !grips[hand] && pressed && !self.rules_before() && !regrip {
                taking(other).and_then(|pose| Some((pose, take_at(&pose)?)))
            } else {
                None
            };
            if let Some((pose, target)) = receiver {
                self.held = Some(other);
                self.at = Some(then(&undone(&pose), &target));
                // The giver let go in this poll: its own quick re-grip is judged from now, as after any let-go.
                self.let_go_at[hand] = Some(now);
                happened.taken = Some(other);
                happened.passed_from = Some(hand);
            } else if !grips[hand] {
                if let Some(edge) = self.missed_take[other].as_mut() {
                    if let (TakeOrigin::GiverAtEdge(giver), Some(release)) = (edge.origin, hands[hand]) {
                        edge.origin = TakeOrigin::ReleaseToEdge(then(&giver, &undone(&release)));
                    }
                }
                self.held = None;
                self.at = Some(room);
                self.let_go_at[hand] = Some(now);
                happened.let_go = Some(hand);
                if pressed {
                    happened.ignored = Some(other);
                }
            } else if pressed {
                // The other hand takes it over while this one still holds it (Enzo, 2026-11-16, in his headset), from nearer than a lying panel is
                // taken ([`HELD_TAKE`], measured 2026-12-02). This hand's grip, still held, is no new press: it gets it back only by letting go and
                // pressing again. Out of that reach, the press does nothing.
                let target = taking(other).and_then(|pose| {
                    if self.rules_before() { within_grab_scaled(&room, &pose, other, self.scale()).then_some((pose, room)) }
                    else { Some((pose, take_at(&pose)?)) }
                });
                match target {
                    Some((pose, target)) => {
                        self.held = Some(other);
                        self.at = Some(then(&undone(&pose), &target));
                        happened.taken = Some(other);
                        happened.passed_from = Some(hand);
                    }
                    None => {
                        happened.ignored = Some(other);
                        self.missed_take[other] = hands[other].zip(hands[hand]).map(|(receiver, giver)| MissedTake { receiver, rule: HELD_TAKE, origin: TakeOrigin::GiverAtEdge(giver) });
                    }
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
                    let same_frame = self.let_go_at[1 - hand].is_some_and(|at| now.saturating_duration_since(at) < self.repick());
                    if same_frame && self.rules_before() {
                        happened.ignored = Some(hand);
                        continue;
                    }
                    let lying = if verify { OPTICAL_LYING_TAKE } else { LYING_TAKE };
                    let reaches = |pose: &Matrix34| if self.rules_before() { within_grab_scaled(&room, pose, hand, self.scale()) } else { vrchat_takes(if same_frame { &HELD_TAKE } else { &lying }, &room, pose, hand, self.scale()) };
                    if let Some(pose) = taking(hand).filter(|pose| reaches(pose)) {
                        self.taken_since_open = true;
                        self.held = Some(hand);
                        self.at = Some(then(&undone(&pose), &room));
                        happened.taken = Some(hand);
                        break;
                    }
                    if !self.rules_before() {
                        self.missed_take[hand] = hands[hand].map(|receiver| MissedTake { receiver, rule: if same_frame { HELD_TAKE } else { lying }, origin: TakeOrigin::Room });
                    }
                }
            }
        }
        if verify && happened.taken.is_some() && happened.passed_from.is_none() {
            self.pending_room.get_or_insert(room);
            self.witness = None;
            self.marks_control = true;
            self.release_aim = None;
        } else if let Some(h) = happened.let_go {
            if let Some(anchor) = self.pending_room.take() {
                self.release_aim = hands[h].map(|pose| (now, then(&pose, &at)));
                // Carried at once, it lies where it was let go; pinned, back at the anchor.
                if !self.optimistic {
                    self.at = Some(anchor);
                }
                self.moved_since = None;
                self.witness = None;
            }
        }
        let pinned = self.pending_room.filter(|_| self.grips == [true; 2]);
        room = match (pinned, self.held, self.at) {
            (Some(anchor), _, _) => anchor,
            (None, Some(hand), Some(at)) => hands[hand].map_or(room, |pose| then(&pose, &at)),
            (None, _, Some(at)) => at,
            _ => room,
        };
        if let Some(anchor) = self.pending_room {
            // Carried at once (batch 1227 B), the carry is timed (the marks' contradiction reads it) but neither pinned nor timed out.
            let pinning = !self.optimistic || pinned.is_some();
            if clearly_carried(&anchor, &room) {
                let since = *self.moved_since.get_or_insert(now);
                if pinning && now.saturating_duration_since(since) >= VERIFY_MOTION {
                    self.reject_carry(anchor, anchor);
                }
            } else {
                self.moved_since = None;
            }
            // An unconfirmed hand is an optical/OSC prediction only.
            if pinning {
                room = anchor;
            }
        }
        let unit = self.unit();
        for hand in 0..2 {
            if triggers[hand] && !was_triggers[hand] && self.held != Some(hand) {
                if let Some(pose) = hands[hand] {
                    let (o, d) = laser(&pose);
                    happened.pressed = Some((hand, laser_spot(&room, unit, viewer, o, d)));
                    happened.closed |= on_close(&room, unit, viewer, &pose);
                }
            }
        }
        if happened.closed {
            *self = Self { grips, triggers, closed: true, ..Self::default() };
            return (None, happened);
        }
        if happened.taken.is_some() {
            self.missed_take = [None; 2];
        }
        if happened.taken.is_some() || happened.let_go.is_some() {
            self.changed = Some(now);
        }
        self.last = Some(room);
        (Some(room), happened)
    }
}

impl Reckon {
    /// Put where VRChat's own camera says it is ([`Resync`]): held by `held` (whose pose then is `hand`), or lying, with its middle at `panel` in
    /// the room. A correction of who holds it and where, not of where it opens: nothing of it is kept for the avatar.
    /// A measure puts the panel in no hand at `room` (Camera Reposition): whether a grip press we judged out of reach, against where we believed
    /// the panel, reaches it where it is measured, that hand's grip held since and the hand still where it pressed (within 2 cm and 5°). Then
    /// VRChat gave it that hand (turn11's press 44: the tools 37 mm off, the right hand's takeover judged 78 mm from the panel against a
    /// 68 mm reach; from the measured panel, 59 mm). A hand that moved since would have carried it: not judged here.
    pub fn retake(&self, room: &Matrix34, hands: [Option<Matrix34>; 2]) -> Option<usize> {
        if self.held.is_some() || self.at.is_none() {
            return None;
        }
        [1, 0].into_iter().find(|&h| {
            let Some(edge) = self.missed_take[h].filter(|_| self.grips[h]) else { return false };
            if !hands[h].is_some_and(|p| edge.receiver_still(&p)) {
                return false;
            }
            // If the giver carried the panel to release, undo that travel. If the receiver
            // already took it, the still receiver kept the panel where it is measured now.
            let at_edge = match edge.origin {
                TakeOrigin::GiverAtEdge(_) => return false,
                TakeOrigin::Room => *room,
                TakeOrigin::ReleaseToEdge(back) => then(&back, room),
            };
            let reaches = |panel| vrchat_takes(&edge.rule, panel, &edge.receiver, h, self.scale());
            reaches(&at_edge) && reaches(room)
        })
    }

    pub fn search_aim(&self, hands: [Option<Matrix34>; 2]) -> Option<Matrix34> {
        if self.pending_room.is_some() {
            return Some(then(&hands[self.held?]?, &self.at?));
        }
        self.release_aim.filter(|(at, _)| at.elapsed() < super::camera_reposition::AFTER_RELEASE).map(|(_, p)| p)
    }

    fn reject_carry(&mut self, anchor: Matrix34, from: Matrix34) {
        if let Some(h) = self.held { self.occupied_grip[h] = self.grips[h]; }
        self.put(None, anchor, None);
        self.rollback_from = Some(from);
    }

    pub fn confirmed_transport(&mut self) {
        if self.grips != [true; 2] {
            // Carried at once, the tools are on the hand already: nothing to glide.
            if self.pending_room.take().is_some() && !self.optimistic {
                self.glide_from = self.last;
            }
            self.moved_since = None;
            self.witness = None;
        }
    }

    /// Two increasing displacements in the live UDP stream must match the predicted
    /// travel. Only distances/angles are comparable before the world transform is learnt.
    /// This confirms a grip, never places or orients the tools.
    pub fn camera_motion(&mut self, received: std::time::Instant, packet: [f32; 6], predicted: Matrix34, world_scale: f32) {
        self.camera_motion_options(received, packet, predicted, Some(world_scale), PoseOptions::default());
    }

    /// [`Self::camera_motion`], also handling unknown avatar/world scale (when `marks_control` keeps `Resync::world`
    /// unlearnt) and VRChat's Auto Level / Smooth Movement camera options. Returns true when this packet confirmed transport.
    pub fn camera_motion_options(&mut self, received: std::time::Instant, packet: [f32; 6], predicted: Matrix34, world_scale: Option<f32>, options: PoseOptions) -> bool {
        use super::camera_reposition::{apart_m, turned_deg};
        if self.pending_room.is_none() || self.held.is_none() || self.grips == [true; 2]
            || packet == [0.0; 6] || !packet.iter().all(|v| v.is_finite()) { return false; }
        let camera = unity_pose(packet);
        let (first, hand, last_m, last_deg) = self.witness.get_or_insert((camera, predicted, 0.0, 0.0));
        let raw_travel = apart_m(first, &camera);
        let rotation = turned_deg(first, &camera);
        let by_hand = apart_m(hand, &predicted);
        let by_turn = turned_deg(hand, &predicted);
        let smooth = options.smooth == Some(true);
        let level = options.level == Some(true);
        let (matched, progressed, next_m) = if let Some(scale) = world_scale.filter(|s| !smooth && !level && *s > 0.05) {
            let travel = raw_travel / scale;
            let matched = (travel - by_hand).abs() <= 0.015 + travel * 0.30 && (rotation - by_turn).abs() <= 8.0;
            let progressed = (travel > 0.012 && by_hand > 0.008 && travel > *last_m + 0.003)
                || (rotation > 5.0 && by_turn > 3.0 && rotation > *last_deg + 1.0);
            (matched, progressed, travel)
        } else {
            let (min_s, max_s) = match world_scale.filter(|s| *s > 0.05) {
                Some(s) => (s * 0.70, s * 1.30),
                None => (0.35, 2.8),
            };
            let (trans_ok, trans_step) = if smooth {
                (
                    raw_travel <= by_hand * max_s + 0.020,
                    raw_travel > 0.008 && by_hand > 0.012 && raw_travel > *last_m + 0.003,
                )
            } else {
                (
                    (raw_travel >= by_hand * min_s - 0.015 && raw_travel <= by_hand * max_s + 0.020)
                        || (raw_travel <= 0.015 && by_hand <= 0.015),
                    raw_travel > 0.012 && by_hand > 0.008 && raw_travel > *last_m + 0.003,
                )
            };
            let (rot_ok, rot_step) = if level {
                // Auto Level keeps roll and pitch level but still follows yaw turns: it can only reduce
                // rotation relative to the hand, never create rotation on a stationary camera.
                (true, rotation > 6.0 && by_turn > 4.0 && rotation <= by_turn + 12.0 && rotation > *last_deg + 1.5)
            } else if smooth {
                (rotation <= by_turn + 12.0, rotation > 5.0 && by_turn > 5.0 && rotation > *last_deg + 1.0)
            } else {
                ((rotation - by_turn).abs() <= 10.0, rotation > 5.0 && by_turn > 3.0 && rotation > *last_deg + 1.0)
            };
            (trans_ok && rot_ok, trans_step || rot_step, raw_travel)
        };
        if matched && progressed {
            if *last_m > 0.0 || *last_deg > 0.0 {
                self.confirmed_transport();
                return true;
            } else {
                // One short extension only. A slowly carried panel can need
                // another few frames to travel the second independent distance.
                self.moved_since = Some(received);
                *last_m = next_m;
                *last_deg = rotation;
            }
        }
        false
    }

    /// The shutter takes the marks away before a stationary grip can prove
    /// itself by moving. Retain its hand-relative pose just as we do when
    /// tracking without marks from the outset. A release or ambiguous grip
    /// still falls back to the last measured room position.
    pub fn follow_through_shutter(&mut self, grips: [bool; 2]) {
        if self.held.is_some_and(|h| grips[h] && !grips[1 - h] && !self.occupied_grip[h]) {
            self.pending_room = None;
        }
        self.end_verification();
    }

    pub fn end_verification(&mut self) {
        self.moved_since = None;
        self.witness = None;
        if let Some((anchor, from)) = self.pending_room.zip(self.last) {
            self.reject_carry(anchor, from);
        }
        self.marks_control = false;
        self.pending_room = None;
        self.release_aim = None;
        self.occupied_grip = [false; 2];
    }

    pub fn pending_anchor(&self) -> Option<Matrix34> { self.pending_room }

    /// Simulate drift of the tools without changing pickup evidence.
    pub fn move_copy(&mut self, room: Matrix34, hands: [Option<Matrix34>; 2]) {
        let pending = self.pending_room.is_some();
        self.put(self.held, room, self.held.and_then(|h| hands[h]));
        if pending { self.pending_room = Some(room); }
    }

    /// A stationary hand beside a stationary camera cannot establish transport.
    /// Only a measured panel moving rigidly with this hand authorizes following it.
    pub fn put_marks(&mut self, held: Option<usize>, room: Matrix34, hands: [Option<Matrix34>; 2], carrier: Option<usize>) {
        // A consensus at the old stationary position contradicts a hand that
        // has carried our copy away. Retire that grip until its release.
        if self.held.is_some() && self.moved_since.is_some() && carrier != self.held {
            if let Some(anchor) = self.pending_room {
                if !departed(&anchor, &room) && self.last.is_some_and(|p| departed(&p, &room)) {
                    self.reject_carry(room, self.last.unwrap());
                    return;
                }
            }
        }
        let next = held.filter(|&h| self.grips[h] && !self.occupied_grip[h]);
        let ambiguous = self.grips == [true; 2] && hands.iter().any(Option::is_none);
        let follows = next.is_some() && ((next == carrier && !ambiguous) || (next == self.held && self.pending_room.is_none()));
        self.put(next, room, next.and_then(|h| hands[h]));
        self.pending_room = self.held.filter(|_| !follows).map(|_| room);
        self.marks_control = true;
    }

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
        self.missed_take = [None; 2];
        self.pending_room = None;
        self.moved_since = None;
        self.witness = None;
        self.release_aim = None;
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
        if let Some(anchor) = self.pending_room.filter(|_| !self.optimistic || self.grips == [true; 2]) { return Some(anchor); }
        match (self.held, self.at) {
            (Some(h), Some(at)) => hands[h].map(|pose| then(&pose, &at)).or(self.last),
            (Some(_), None) => None,
            (None, at) => at,
        }
    }

    /// [`Self::nudge`], and when `turned` the same share of the way to `panel`'s turn too (VRChat's pose not levelled: its turn is the panel's).
    fn nudge_turned(&mut self, panel: &Matrix34, hand: Option<Matrix34>, share: f32, turned: bool) {
        if !turned {
            return self.nudge(panel, hand, share);
        }
        let Some(at) = self.at else { return };
        let target = match (self.held, hand) {
            (Some(_), Some(pose)) => then(&undone(&pose), panel),
            (Some(_), None) => return,
            (None, _) => *panel,
        };
        self.at = Some(super::camera_reposition::between(&at, &target, share));
    }

    /// `share` of the way to `panel` (its middle; its turn kept): an agreeing measurement, closer than [`RESYNC_M`].
    fn nudge(&mut self, panel: &Matrix34, hand: Option<Matrix34>, share: f32) {
        let Some(at) = self.at else { return };
        let target = match (self.held, hand) {
            (Some(_), Some(pose)) => then(&undone(&pose), panel),
            (Some(_), None) => return,
            (None, _) => *panel,
        };
        let mut moved = at;
        for i in 0..3 {
            moved.m[i][3] += share * (target.m[i][3] - at.m[i][3]);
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
        return fit_world_at(pairs, f32::atan2(s, c));
    }
    // Every 2°, then to a tenth of a degree about the best: each a linear fit of the places.
    let best = |yaws: &mut dyn Iterator<Item = f32>| yaws.filter_map(|yaw| fit_world_at(pairs, yaw)).min_by(|a, b| a.2.total_cmp(&b.2));
    let coarse = best(&mut (0..180).map(|i| (i as f32 * 2.0).to_radians()))?;
    let around = coarse.0.yaw;
    best(&mut (-20..=20).map(|i| around + (i as f32 * 0.1).to_radians())).or(Some(coarse))
}

/// [`fit_world`] with the copy's own `offset` known (in its frame): what the person's lining up kept of VRChat's poses at an earlier opening
/// (batch 1227 D round 2). Four unknowns at each yaw (the scale and the place), so neither the copy's turning nor its places' spread has to
/// tell the offset: the poses of a held camera turned about one axis, which left it 10-15 mm wrong in the free fit, learn the world exactly.
/// The yaw by the places, as [`fit_world`]'s; with the residual (room metres), which says whether the kept offset still holds.
pub fn fit_world_known(pairs: &[(Matrix34, Matrix34)], offset: [f32; 3]) -> Option<(World, f32)> {
    if pairs.len() < 6 || !offset.iter().all(|v| v.is_finite()) {
        return None;
    }
    let q: Vec<[f64; 3]> = pairs.iter().map(|(_, r)| { let p = add(column(r, 3), turn(r, offset)); [p[0] as f64, p[1] as f64, p[2] as f64] }).collect();
    let n = q.len() as f64;
    let qm: [f64; 3] = std::array::from_fn(|k| q.iter().map(|v| v[k]).sum::<f64>() / n);
    let spread: f64 = q.iter().map(|v| (0..3).map(|k| (v[k] - qm[k]).powi(2)).sum::<f64>()).sum();
    // As far apart as [`fit_world`] asks (5 cm from their middle), the copy's turning not asked.
    if q.iter().map(|v| (0..3).map(|k| (v[k] - qm[k]).powi(2)).sum::<f64>().sqrt()).fold(0.0f64, f64::max) < 0.05 {
        return None;
    }
    let at_yaw = |yaw: f32| -> Option<(World, f32)> {
        let world0 = World { yaw, scale: 1.0, at: [0.0; 3] };
        let v: Vec<[f64; 3]> = pairs.iter().map(|(w, _)| { let u = world0.unturned(column(w, 3)); [u[0] as f64, u[1] as f64, u[2] as f64] }).collect();
        let vm: [f64; 3] = std::array::from_fn(|k| v.iter().map(|x| x[k]).sum::<f64>() / n);
        let s = q.iter().zip(&v).map(|(a, b)| (0..3).map(|k| (a[k] - qm[k]) * (b[k] - vm[k])).sum::<f64>()).sum::<f64>() / spread;
        if !(0.05..=20.0).contains(&s) {
            return None;
        }
        let u: [f64; 3] = std::array::from_fn(|k| vm[k] - s * qm[k]);
        let sq: f64 = q.iter().zip(&v).map(|(a, b)| (0..3).map(|k| (b[k] - s * a[k] - u[k]).powi(2)).sum::<f64>()).sum();
        let residual = ((sq / n).sqrt() / s) as f32;
        let at = world0.turned([u[0] as f32, u[1] as f32, u[2] as f32]);
        Some((World { yaw, scale: s as f32, at }, residual))
    };
    let best = |yaws: &mut dyn Iterator<Item = f32>| yaws.filter_map(at_yaw).min_by(|a, b| a.1.total_cmp(&b.1));
    let coarse = best(&mut (0..180).map(|i| (i as f32 * 2.0).to_radians()))?;
    let around = coarse.0.yaw;
    best(&mut (-20..=20).map(|i| around + (i as f32 * 0.1).to_radians())).or(Some(coarse))
}

/// A kept offset still holds when the world it learns fits VRChat's poses this well (room metres): about what a free fit leaves.
pub const KNOWN_OFFSET_HOLDS_M: f32 = 0.003;

/// The copy's own turn off VRChat's panel over `pairs` (VRChat's pose, the copy) in `world`: `panel = copy × turn`, the mean over the pairs,
/// when it is between half a degree and 20° and the pairs agree on it within 2° (else none: levelled poses, or a turn that is not the copy's).
pub fn own_turn(world: &World, pairs: &[(Matrix34, Matrix34)]) -> Option<Matrix34> {
    let each: Vec<Matrix34> = pairs.iter().map(|(w, r)| { let mut g = then(&undone(r), &world.to_room(w)); for row in &mut g.m { row[3] = 0.0; } g }).collect();
    let mut sum = [[0.0f32; 3]; 3];
    for g in &each {
        for (i, row) in sum.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v += g.m[i][j];
            }
        }
    }
    // Orthonormal again: the summed x and y columns, made square.
    let x = unit([sum[0][0], sum[1][0], sum[2][0]])?;
    let z = unit(cross(x, [sum[0][1], sum[1][1], sum[2][1]]))?;
    let mean = frame(x, cross(z, x), z, [0.0; 3]);
    let angle = |a: &Matrix34, b: &Matrix34| { let tr: f32 = (0..3).map(|k| dot(column(a, k), column(b, k))).sum(); ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees() };
    let identity = moved_by([0.0; 3]);
    let off = angle(&mean, &identity);
    (0.5..=20.0).contains(&off).then_some(())?;
    each.iter().all(|g| angle(g, &mean) <= 2.0).then_some(mean)
}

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

/// The copy's own offset from VRChat's panel a fit may find: where we laid it at the opening is off by centimetres, never this (batch 1207,
/// sandbox: a copy turned about one axis only left the offset along that axis unknown, and a near-singular solve "learnt" 337 m with a 0 mm
/// residual, which sent the camera's tools and translations hundreds of metres away for the rest of the session).
pub const OWN_OFFSET_MAX_M: f32 = 0.3;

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
    /// The moment the turn's hands (and so its copy) are for: SteamVR predicts them `ahead` of the turn, to its display (batch 1227 D).
    /// A pose of VRChat's dated by its frame clock is compared with the copy for the same moment.
    for_at: std::time::Instant,
    panel: Option<Matrix34>,
    hands: [Option<Matrix34>; 2],
    grips: [bool; 2],
}

/// A pose of VRChat's dated by its frame clock (batch 1227 D) is matched to the copy this far either side of its render moment (the clock's
/// own spread: one vsync's jitter of where a frame's moment falls).
pub const DATED_SPREAD: std::time::Duration = std::time::Duration::from_millis(4);
/// A dated pose is compared with this much allowance per m/s (and per °/s) of the hands: what is left of the dating's error.
pub const DATED_PER_SPEED_S: f32 = 0.006;
/// Dated poses teach VRChat's world while the hands go up to this fast (m/s, °/s): at 0.6 m/s, 2 ms of dating error is 1.2 mm.
pub const DATED_LEARN_M_S: f32 = 0.6;
/// The share of the way an agreeing dated pose moves the copy.
pub const DATED_SHARE: f32 = 0.1;
pub const DATED_LEARN_DEG_S: f32 = 120.0;
/// A pose off level by more than this (sine of 3°) about an axis says VRChat does not level that axis (Auto Level off there).
pub const OFF_LEVEL_SIN: f32 = 0.052;
/// Smooth Movement inferred: VRChat's poses still moving this long after the hands stopped (s) and this far (m): its ease's tail.
pub const SMOOTH_TAIL_FROM: std::time::Duration = std::time::Duration::from_millis(80);
pub const SMOOTH_TAIL_TO: std::time::Duration = std::time::Duration::from_millis(300);
pub const SMOOTH_TAIL_M: f32 = 0.002;
/// Stops of the hands with no tail after them before Smooth Movement is taken as off.
pub const SMOOTH_OFF_STOPS: u8 = 2;

/// How the copy stands against VRChat's own word of its panel (batch 1227 D): what the divergence alarm shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Drift {
    /// Nothing heard yet, or too little to say.
    #[default]
    Unknown,
    /// VRChat's world learnt and its poses agree (or were put right) lately: the copy is where VRChat says.
    Confirmed,
    /// VRChat's poses come and cannot be matched (its world not learnt after a while of poses, or the copy put back again and again):
    /// the tools may sit off. Said in the log only: they stay as they are, nothing is offered (owner, 2026-12-19).
    Unsure,
}

/// How long poses may come without VRChat's world learnt before the copy is called unsure ([`Drift::Unsure`]), and how many at least.
pub const UNSURE_AFTER: std::time::Duration = std::time::Duration::from_secs(8);
pub const UNSURE_POSES: u32 = 20;
/// Puts within this long, this many: the copy keeps parting from VRChat's panel ([`Drift::Unsure`]).
pub const UNSURE_PUTS_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);
pub const UNSURE_PUTS: usize = 3;
/// A dated pose waits at most this far ahead of its arrival for a turn to cover its moment (VRChat's longest frames, 58 ms, render ~70 ms
/// after the pose is sent).
pub const WAIT_AT_MOST: std::time::Duration = std::time::Duration::from_millis(150);
/// VRChat's world is fitted again ([`Resync::refine_with`]) from this many kept poses, then each time they grow by half, up to the most.
pub const REFINE_FIRST: usize = 24;
pub const REFINE_MOST: usize = 240;
/// A refit is tried only when the copy as held, against VRChat's kept poses through the world as it is, is this far off them (RMS), and
/// kept only when it halves that.
pub const REFINE_CONTRADICTS_M: f32 = 0.0015;
/// Poses kept for a refit come from hands slower than this.
pub const REFINE_M_S: f32 = 0.15;
pub const REFINE_DEG_S: f32 = 45.0;
/// An agreement this recent keeps the copy confirmed.
pub const CONFIRMED_FOR: std::time::Duration = std::time::Duration::from_secs(5);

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
    /// Where VRChat's poses put the copy when the person's lining up restored at this opening was learnt before ([`Resync::know_offset`]).
    known_offset: Option<[f32; 3]>,
    /// The person's lining up no longer held against VRChat's first learnt poses ([`Resync::doubt`]).
    doubted: bool,
    turns: std::collections::VecDeque<Turn>,
    pairs: std::collections::VecDeque<(Matrix34, Matrix34)>,
    pub world: Option<World>,
    recent: Vec<(Matrix34, [Option<Matrix34>; 2], [bool; 2])>,
    bad: u32,
    quiet_from: Option<std::time::Instant>,
    heard_at: Option<std::time::Instant>,
    /// The usual gap between VRChat's poses while they come one a frame (an average, seconds): its silence is judged against it.
    pose_gap_s: f32,
    last_truth: Option<Matrix34>,
    pending: Option<(std::time::Instant, [f32; 6])>,
    /// How many times the copy was put on VRChat's since the camera opened.
    pub puts: u32,
    /// The copy's own offset from VRChat's pose that is kept (the person lined the tools up by hand: theirs wins), in its frame.
    kept_offset: [f32; 3],
    /// Until when VRChat's world may be moving under the room ([`Resync::world_moving`]): its poses then say where the world went.
    moving_until: Option<std::time::Instant>,
    /// Until when VRChat's camera pose is its lens, flying apart from its panel ([`Resync::lens_away`]).
    lens_away_until: Option<std::time::Instant>,
    /// Until when controller-stick locomotion or an eye-height rescale is moving VRChat's playspace origin
    /// in world space ([`Resync::locomotion_moving`]). Room-scale head turns / body leans (`AngularY`, gentle
    /// `VelocityX/Z`) do not move the playspace origin, so they must not blind OSC grab confirmation.
    locomotion_moving_until: Option<std::time::Instant>,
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
    /// The render moment of the VRChat frame that sent the pose waiting ([`Self::pending`], [`Self::still_candidate`]), when its frame clock
    /// dated it (batch 1227 D).
    pending_made: Option<std::time::Instant>,
    candidate_made: Option<std::time::Instant>,
    /// Until when VRChat said its player moves (`Velocity*`, `AngularY`): a pose that jumps while the copy and the hands stay put then moved
    /// the world (a mover, a fall), not the panel. Never a reason to forget what was learnt: room-scale steps and head turns say it too.
    said_moving_until: Option<std::time::Instant>,
    /// Auto Level as VRChat's poses showed it, while VRChat never said it (roll, pitch): an axis seen off level is not levelled.
    off_level: [bool; 2],
    /// Smooth Movement as the poses showed it, while VRChat never said it ([`SMOOTH_TAIL_FROM`]); and the stops seen without a tail.
    pub smooth_seen: Option<bool>,
    stops_without_tail: u8,
    /// When the hands last stopped after moving, and whether VRChat's poses came while they moved.
    stopped_at: Option<std::time::Instant>,
    moving_hands: bool,
    poses_while_moving: bool,
    /// The last pose heard (to tell an ease's tail from a still one).
    /// VRChat's last pose and its moment (its frame's when dated, else the usual lateness before it came).
    last_pose: Option<(std::time::Instant, [f32; 6])>,
    /// The divergence alarm's inputs: poses heard since the opening, the first one's moment, the last agreement, recent puts.
    pub heard_count: u32,
    first_heard: Option<std::time::Instant>,
    agreed_at: Option<std::time::Instant>,
    put_times: std::collections::VecDeque<std::time::Instant>,
    /// What the last dated comparison found: how far the copy was from VRChat's panel (m, degrees), and whether it was dated by the clock.
    pub last_off: Option<(f32, f32, bool)>,
    /// Comparisons since the last summary line: dated, by the fixed lateness, and their offs (mm) for a median.
    pub summary: ResyncSummary,
    /// Dated poses for a moment past the overlay's newest turn (VRChat's frame renders after ours is predicted for): kept until a turn
    /// covers their moment ([`Resync::settle`]), as (received, made, pose). Compared at once, the copy there was the newest turn's, as far
    /// behind as the hand moves in that gap (the simulation: 4 mm held all through a wrist roll).
    waiting: std::collections::VecDeque<(std::time::Instant, std::time::Instant, [f32; 6])>,
    /// Agreeing dated poses while one hand holds the camera, as (VRChat's pose, that hand), and the grip they are taken against
    /// ([`Resync::refine_with`]): VRChat's world fitted again from them as they grow. By the hand, not the copy, so what the copy was moved
    /// by since does not feed back into the fit (round 3's creep).
    refine: std::collections::VecDeque<(Matrix34, Matrix34)>,
    refine_grip: Option<(usize, Matrix34)>,
    refine_next: usize,
    /// How often VRChat's world was fitted again since it was learnt.
    pub refined: u32,
}

/// What the resync did since its last log line ([`Resync::summary`]): the proof, in a real session, of which path ran and what it measured.
#[derive(Clone, Debug, Default)]
pub struct ResyncSummary {
    pub dated: u32,
    pub fixed: u32,
    pub refused_not_quiet: u32,
    pub offs_mm: Vec<f32>,
    pub offs_deg: Vec<f32>,
}

impl ResyncSummary {
    /// The median of `v` (none when empty).
    fn median(v: &[f32]) -> Option<f32> {
        let mut s = v.to_vec();
        s.sort_by(f32::total_cmp);
        s.get(s.len() / 2).copied()
    }

    /// One line for the log, and the summary emptied.
    pub fn take_line(&mut self) -> Option<String> {
        if self.dated + self.fixed + self.refused_not_quiet == 0 {
            return None;
        }
        let p95 = |v: &[f32]| { let mut s = v.to_vec(); s.sort_by(f32::total_cmp); s.get(((s.len() as f32 * 0.95) as usize).min(s.len().saturating_sub(1))).copied() };
        let line = format!(
            "{} poses compared by VRChat's frame clock, {} by the fixed 30 ms, {} refused (a take or let-go too near); off by median {:.1} mm / {:.2}°, p95 {:.1} mm / {:.2}°", // i18n: not shown (diagnostics)
            self.dated, self.fixed, self.refused_not_quiet,
            Self::median(&self.offs_mm).unwrap_or(f32::NAN), Self::median(&self.offs_deg).unwrap_or(f32::NAN),
            p95(&self.offs_mm).unwrap_or(f32::NAN), p95(&self.offs_deg).unwrap_or(f32::NAN),
        );
        *self = Self::default();
        Some(line)
    }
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
        self.world = None;
        self.pairs.clear();
        self.refine_clear();
        self.kept_offset = [0.0; 3];
        self.last_truth = None;
        self.still_candidate = None;
        self.settled_exactly = false;
    }

    /// Once the marks registered this opening, other observations may track the
    /// camera, but its optical origin is already known.
    pub fn on_marks(&self) -> bool { self.measured }

    /// Preserve a registered origin when learning how the OSC camera maps into the
    /// room. The offset is still used to follow its motion, including a handoff.
    pub fn apply_learnt_offset(&mut self, offset: [f32; 3], by_person: bool) -> bool {
        let distance = dot(offset, offset).sqrt();
        if !distance.is_finite() || distance < CORRECTION_DEADBAND_M { return false; }
        if by_person || self.measured {
            self.keep_offset(offset);
            return false;
        }
        self.shifted();
        true
    }

    /// The person lined the tools up by hand: the copy keeps its `offset` from VRChat's pose (in its frame) rather than being put on it.
    pub fn keep_offset(&mut self, offset: [f32; 3]) {
        self.kept_offset = offset;
        self.pairs.clear();
        self.refine_clear();
    }

    /// One overlay turn, after the copy's step: where it is, the hands and VRChat's grips. A take, let-go, takeover or ignored press makes the
    /// next [`RESYNC_QUIET`] learn nothing.
    pub fn turn(&mut self, at: std::time::Instant, panel: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [bool; 2], happened: &Happened) {
        self.turn_for(at, std::time::Duration::ZERO, panel, hands, grips, happened);
    }

    /// [`Self::turn`], the hands (and so the copy) being SteamVR's prediction `ahead` of `at` (batch 1227 D): a pose dated by VRChat's frame
    /// clock is compared with the copy for its own moment.
    pub fn turn_for(&mut self, at: std::time::Instant, ahead: std::time::Duration, panel: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [bool; 2], happened: &Happened) {
        if happened.taken.is_some() || happened.let_go.is_some() || happened.ignored.is_some() || happened.closed {
            self.quiet_from = Some(at + RESYNC_QUIET);
            self.refine_clear();
        }
        // The hands' stops, for Smooth Movement's inference: moving above 0.15 m/s or 60°/s, stopped under 0.02 m/s and 4°/s.
        let (speed, spin) = self.speed_over(at, std::time::Duration::from_millis(40));
        if speed > 0.15 || spin > 60.0 {
            self.moving_hands = true;
            // Moving again before the stop was judged: it says nothing either way.
            self.stopped_at = None;
        } else if self.moving_hands && speed < STILL_M_S && spin < STILL_DEG_S {
            self.moving_hands = false;
            if self.poses_while_moving {
                // In the poses' time: the hands were predicted `ahead`.
                self.stopped_at = Some(at + ahead);
            }
            self.poses_while_moving = false;
        }
        if let Some(stop) = self.stopped_at.filter(|s| (at + ahead).saturating_duration_since(*s) > SMOOTH_TAIL_TO) {
            let _ = stop;
            self.stopped_at = None;
            if self.smooth_seen.is_none() {
                self.stops_without_tail += 1;
                if self.stops_without_tail >= SMOOTH_OFF_STOPS {
                    self.smooth_seen = Some(false);
                    self.smooth_decided();
                }
            }
        }
        self.turns.push_back(Turn { at, for_at: at + ahead, panel, hands, grips });
        while self.turns.front().is_some_and(|t| at.saturating_duration_since(t.at) > std::time::Duration::from_secs(2)) {
            self.turns.pop_front();
        }
    }

    /// Hand-predicted panel at the time VRChat made this camera packet.
    pub fn pickup_prediction(&self, received: std::time::Instant) -> Option<Matrix34> {
        self.pickup_prediction_at(received, std::time::Duration::ZERO)
    }

    /// [`Self::pickup_prediction`] accounting for SteamVR's display prediction `ahead` baked into the stored hand poses.
    pub fn pickup_prediction_at(&self, received: std::time::Instant, ahead: std::time::Duration) -> Option<Matrix34> {
        if self.locomotion_moving_until.is_some_and(|until| received <= until) { return None; }
        let panel_at = |when: std::time::Instant| -> Option<Matrix34> {
            if let Some(i) = self.turns.iter().rposition(|t| t.at <= when) {
                let a = &self.turns[i];
                if let Some(b) = self.turns.get(i + 1) {
                    let span = b.at.saturating_duration_since(a.at);
                    if span <= std::time::Duration::from_millis(80) {
                        let s = span.as_secs_f32();
                        let u = if s > 0.0 { (when.saturating_duration_since(a.at).as_secs_f32() / s).clamp(0.0, 1.0) } else { 0.0 };
                        return match (a.panel, b.panel) {
                            (Some(p), Some(q)) => Some(super::camera_reposition::between(&p, &q, u)),
                            (p, q) => p.or(q),
                        };
                    }
                }
                if when.saturating_duration_since(a.at) <= std::time::Duration::from_millis(45) {
                    return a.panel;
                }
                return None;
            }
            let front = self.turns.front()?;
            (front.at.saturating_duration_since(when) <= MATCH_SPREAD).then_some(front.panel).flatten()
        };
        let when = received.checked_sub(OSC_POSE_LATE + ahead)?;
        if let Some(panel) = panel_at(when) {
            return Some(panel);
        }
        if !ahead.is_zero() {
            let fallback = received.checked_sub(OSC_POSE_LATE)?;
            return panel_at(fallback);
        }
        None
    }

    /// VRChat's world may be moving under the room until `until` (its locomotion: VRChat's own `Velocity*`/`AngularY`, or a stick pushed): its
    /// poses then move the world, not the copy (which walking leaves where it is in the room: lying, or in the hand). The scale is kept.
    pub fn world_moving(&mut self, until: std::time::Instant) {
        self.moving_until = Some(self.moving_until.map_or(until, |u| u.max(until)));
        self.recent.clear();
        self.bad = 0;
        self.pairs.clear();
        self.refine_clear();
    }

    /// VRChat's lens flies on its own until `until` (N4N0's flight for a 3D capture, or VRChat's Flying): its camera pose is the lens, no word of
    /// where the panel is. Nothing is learnt, put or taken as silence from it meanwhile; what was learnt of VRChat's world stays.
    pub fn lens_away(&mut self, until: std::time::Instant) {
        self.lens_away_until = Some(self.lens_away_until.map_or(until, |u| u.max(until)));
        self.waiting.clear();
        self.pending = None;
        self.still_candidate = None;
        self.last_truth = None;
        self.last_pose = None;
        self.heard_at = None;
    }

    /// Whether a pose that came at `at` is the lens in flight ([`Resync::lens_away`]).
    pub fn lens_is_away(&self, at: std::time::Instant) -> bool {
        self.lens_away_until.is_some_and(|u| at < u)
    }

    fn refine_clear(&mut self) {
        self.refine.clear();
        self.refine_grip = None;
    }

    /// An agreeing pose dated by VRChat's frame clock, the hands not too fast (`speed`, `spin`), `turn` the copy and hands for its moment:
    /// kept against the holding hand, and VRChat's world fitted again from all of them each time they grew by half (from
    /// [`REFINE_FIRST`] to [`REFINE_MOST`]: eight fits a session at most). The first fit comes from about a second of handling, often along
    /// one line: a few millimetres off at the hand (the simulation: 4 mm all through a motion, 7 mrad at the eye), which only more
    /// handling tells apart. Nothing while N4N0's marks or the person set the copy.
    fn refine_with(&mut self, seen: &Matrix34, turn: &Turn, reckon: &mut Reckon) {
        if self.measured || self.kept_offset != [0.0; 3] {
            return;
        }
        let (Some(world), Some(h)) = (self.world, reckon.held_hand().filter(|&h| turn.grips[h])) else { return };
        let (Some(hand), Some(copy)) = (turn.hands[h], turn.panel) else { return };
        if self.refine_grip.map(|(held, _)| held) != Some(h) {
            self.refine.clear();
            self.refine_grip = Some((h, then(&undone(&hand), &copy)));
            self.refine_next = REFINE_FIRST;
        }
        // Only poses that add something: the hand 5 mm or 2° from the last one kept.
        if let Some((_, last)) = self.refine.back() {
            let d = sub(column(&hand, 3), column(last, 3));
            let tr: f32 = (0..3).map(|k| dot(column(&hand, k), column(last, k))).sum();
            if dot(d, d).sqrt() < 0.005 && ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees() < 2.0 {
                return;
            }
        }
        if self.refine.len() >= REFINE_MOST {
            return;
        }
        self.refine.push_back((*seen, hand));
        if self.refine.len() < self.refine_next {
            return;
        }
        self.refine_next = (self.refine.len() * 3 / 2).max(self.refine.len() + 1);
        let Some((_, grip)) = self.refine_grip else { return };
        let pairs: Vec<(Matrix34, Matrix34)> = self.refine.iter().map(|(w, hand)| (*w, then(hand, &grip))).collect();
        if places_apart(&pairs) < PLACES_AT_LEAST + 1 {
            return;
        }
        // Only when what it has contradicts them: the copy as held now against VRChat's poses mapped by the world as it is, over all of them.
        // Where they agree within their own spread, a fit has nothing to tell; it would only move a right copy along what the poses cannot
        // tell (the simulation: a lined-up copy moved 8 mm by a refit of 36 poses that each sat within 1 mm).
        let now_grip = reckon.held_grip(h);
        let Some(now_grip) = now_grip else { return };
        let spread = |world: &World, grip: &Matrix34| (self.refine.iter().map(|(w, hand)| { let d = sub(column(&world.to_room(w), 3), column(&then(hand, grip), 3)); dot(d, d) }).sum::<f32>() / self.refine.len() as f32).sqrt();
        let as_is = spread(&world, &now_grip);
        if as_is < REFINE_CONTRADICTS_M {
            return;
        }
        // About the yaw it has: a narrow search (61 linear fits), not the whole circle.
        let Some((fitted, offset, residual)) = (-30..=30).filter_map(|i| fit_world_at(&pairs, world.yaw + (i as f32 * 0.1).to_radians())).min_by(|a, b| a.2.total_cmp(&b.2)) else { return };
        if residual >= 0.003 || residual > as_is * 0.5 || (fitted.scale / world.scale - 1.0).abs() > 0.05 {
            return;
        }
        let turned = if self.level { None } else { own_turn(&fitted, &pairs) };
        let mut held = then(&grip, &moved_by(offset));
        if let Some(by) = turned {
            held = then(&held, &by);
        }
        reckon.hold_at(h, held);
        self.world = Some(fitted);
        self.refined += 1;
        self.note(turn.at, "refined", residual);
    }

    /// VRChat said its player moves (`Velocity*`, `AngularY` over OSC) until `until`. Unlike the sticks ([`Self::world_moving`]) this forgets
    /// nothing: VRChat says it for room-scale steps and head turns too, which leave its world where it was over the room (12-17: every
    /// look about wiped what the copy had to learn from). A pose that jumps a centimetre with the copy and the hands still is then the world
    /// moving (a mover, a fall), not the panel ([`Self::sample`]).
    pub fn vrchat_moving(&mut self, until: std::time::Instant) {
        self.said_moving_until = Some(self.said_moving_until.map_or(until, |u| u.max(until)));
    }

    /// How the copy stands against VRChat's own word of its panel now ([`Drift`]).
    pub fn drift(&self, now: std::time::Instant) -> Drift {
        if self.doubted {
            return Drift::Unsure;
        }
        let puts = self.put_times.iter().filter(|t| now.saturating_duration_since(**t) <= UNSURE_PUTS_WITHIN).count();
        if puts >= UNSURE_PUTS {
            return Drift::Unsure;
        }
        if self.world.is_some() && self.agreed_at.is_some_and(|t| now.saturating_duration_since(t) <= CONFIRMED_FOR) {
            return Drift::Confirmed;
        }
        if self.world.is_none() && self.heard_count >= UNSURE_POSES && self.first_heard.is_some_and(|t| now.saturating_duration_since(t) >= UNSURE_AFTER) {
            return Drift::Unsure;
        }
        if self.world.is_some() && self.agreed_at.is_some() {
            // Learnt and agreed before, nothing said since (VRChat sends nothing while its camera is still): still where it said.
            return Drift::Confirmed;
        }
        Drift::Unknown
    }

    /// The person's lining up no longer holds against VRChat's first learnt poses (batch 1227 D round 2): unsure until lined up again.
    pub fn doubt(&mut self) {
        self.doubted = true;
    }

    /// Smooth Movement read from the poses (batch 1227 D round 2): the pairs gathered while it was not known were taken as its ease might
    /// have them (a pose kept until the hands stopped) and carry a bias of the hands' lag into the world learnt from them (the sim: 10-15 mm
    /// of offset on a 0.2 mm residual, and the copy pulled 5-24 mrad about with the wrist). With an offset kept from the person's lining up,
    /// not learnt yet: they are dropped, and the world is learnt with it from pairs taken as the switch is. Without one they stay: the free fit
    /// on the fewer pairs after was worse still (the sim: 50-200 mrad against 5-110 with them).
    fn smooth_decided(&mut self) {
        if self.world.is_none() && self.known_offset.is_some() {
            self.pairs.clear();
            self.refine_clear();
        }
    }

    /// Lined up again: what made it unsure is gone, and where VRChat's poses put the copy is learnt anew.
    pub fn undoubt(&mut self) {
        self.doubted = false;
        self.known_offset = None;
    }

    /// The person's lining up restored at this opening, with where VRChat's poses put the copy when it was learnt at an earlier one.
    pub fn know_offset(&mut self, offset: Option<[f32; 3]>) {
        self.known_offset = offset.filter(|o| o.iter().all(|v| v.is_finite()) && dot(*o, *o).sqrt() <= OWN_OFFSET_MAX_M);
    }

    /// Whether the last pose was taken as levelled (Auto Level said on, or not said and not seen off).
    pub fn levelled(&self) -> bool {
        self.level
    }

    /// Auto Level as said, else as the poses showed it: levelled until both turns were seen off level.
    fn level_of(&self, said: Option<bool>) -> bool {
        said.unwrap_or(!(self.off_level[0] && self.off_level[1]))
    }

    /// Controller-stick locomotion or an eye-height rescale is moving VRChat's playspace origin in world space:
    /// suppress OSC `/usercamera/Pose` grab confirmation until `until` so walking cannot spoof camera motion.
    pub fn locomotion_moving(&mut self, until: std::time::Instant) {
        self.locomotion_moving_until = Some(self.locomotion_moving_until.map_or(until, |u| u.max(until)));
    }

    /// VRChat said the avatar's eye height (`/avatar/eyeheight`): a change scales its world against the room by as much (sandbox 2026-12-02:
    /// 1.66 → 1.2 m gave ScaleFactor 0.723 = 1.2 / 1.66), about a place the next poses tell ([`Resync::world_moving`]).
    pub fn eye_height(&mut self, height: f32, now: std::time::Instant) {
        if let Some(before) = self.eye.filter(|b| *b > 0.05 && (height / b - 1.0).abs() > 0.01) {
            if let Some(world) = self.world.as_mut() {
                world.scale *= height / before;
            }
            self.world_moving(now + std::time::Duration::from_millis(400));
            self.locomotion_moving(now + std::time::Duration::from_millis(400));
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
        self.refine_clear();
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
        // Turned as well as moved between the two (batch 1227 D: the nearer turn's rotation stepped 3-6° a turn at 200°/s).
        let mix = |p: Matrix34, q: Matrix34| super::camera_reposition::between(&p, &q, u);
        let panel = match (a.panel, b.panel) { (Some(p), Some(q)) => mix(p, q), (p, q) => p.or(q)? };
        let hands = std::array::from_fn(|h| match (a.hands[h], b.hands[h]) { (Some(p), Some(q)) => Some(mix(p, q)), (p, q) => p.or(q) });
        Some((panel, hands, if u < 0.5 { a.grips } else { b.grips }))
    }

    /// The copy and the hands for the moment `made` (what SteamVR predicted them for: [`Turn::for_at`]), and the turn's own instant then.
    fn copy_for(&self, made: std::time::Instant) -> Option<(std::time::Instant, Matrix34, [Option<Matrix34>; 2], [bool; 2])> {
        let i = self.turns.iter().rposition(|t| t.for_at <= made)?;
        let a = &self.turns[i];
        let Some(b) = self.turns.get(i + 1) else {
            // Past the newest turn by more than a turn: not known yet.
            return (made.saturating_duration_since(a.for_at) <= std::time::Duration::from_millis(2)).then_some((a.at, a.panel?, a.hands, a.grips));
        };
        let span = b.for_at.saturating_duration_since(a.for_at).as_secs_f32();
        if span > 0.08 {
            return None;
        }
        let u = if span > 0.0 { (made.saturating_duration_since(a.for_at).as_secs_f32() / span).clamp(0.0, 1.0) } else { 0.0 };
        let mix = |p: Matrix34, q: Matrix34| super::camera_reposition::between(&p, &q, u);
        let panel = match (a.panel, b.panel) { (Some(p), Some(q)) => mix(p, q), (p, q) => p.or(q)? };
        let hands = std::array::from_fn(|h| match (a.hands[h], b.hands[h]) { (Some(p), Some(q)) => Some(mix(p, q)), (p, q) => p.or(q) });
        let at = a.at + b.at.saturating_duration_since(a.at).mul_f32(u);
        Some((at, panel, hands, if u < 0.5 { a.grips } else { b.grips }))
    }

    /// [`Self::matched`] for a pose dated by VRChat's frame clock: within [`DATED_SPREAD`] of its render moment `made`.
    fn matched_dated(&self, made: std::time::Instant, truth: &Matrix34) -> Option<(std::time::Instant, Matrix34, [Option<Matrix34>; 2], [bool; 2], f32)> {
        let mut best: Option<(std::time::Instant, Matrix34, [Option<Matrix34>; 2], [bool; 2], f32)> = None;
        let step = std::time::Duration::from_millis(1);
        let steps = (2 * DATED_SPREAD.as_millis()) as u32;
        for k in 0..=steps {
            let Some(when) = (made + DATED_SPREAD).checked_sub(step * k) else { continue };
            let Some((at, copy, hands, grips)) = self.copy_for(when) else { continue };
            let d = sub(column(truth, 3), column(&copy, 3));
            let by = dot(d, d).sqrt();
            if best.as_ref().is_none_or(|b| by < b.4) {
                best = Some((at, copy, hands, grips, by));
            }
        }
        best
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
        self.heard_dated(received, None, pose, options, reckon)
    }

    /// [`Self::heard`], the pose dated by VRChat's frame clock (batch 1227 D): `made`, the render moment of the VRChat frame that sent it.
    /// A pose that comes ~30 ms late is still exact for its moment: it is compared with the copy for that moment, while the hands turn too,
    /// rather than refused. VRChat's switches it never said (Auto Level, Smooth Movement) are read from its poses.
    pub fn heard_dated(&mut self, received: std::time::Instant, made: Option<std::time::Instant>, pose: [f32; 6], options: PoseOptions, reckon: &mut Reckon) -> Option<Resynced> {
        if self.lens_is_away(received) {
            return None;
        }
        if let Some(gap) = self.heard_at.map(|h| received.saturating_duration_since(h).as_secs_f32()).filter(|g| *g < 0.15) {
            self.pose_gap_s = if self.pose_gap_s > 0.0 { self.pose_gap_s * 0.9 + gap * 0.1 } else { gap };
        }
        self.heard_at = Some(received);
        self.heard_count = self.heard_count.saturating_add(1);
        self.first_heard.get_or_insert(received);
        self.still_candidate = Some((received, pose));
        self.candidate_made = made;
        // Auto Level not said: a pose off level about an axis says VRChat does not level it.
        if options.level.is_none() {
            let seen = unity_pose(pose);
            self.off_level[0] |= column(&seen, 0)[1].abs() > OFF_LEVEL_SIN;
            self.off_level[1] |= column(&seen, 2)[1].abs() > OFF_LEVEL_SIN;
        }
        // Smooth Movement not said: poses still moving after the hands stopped are its ease's tail.
        if self.moving_hands {
            self.poses_while_moving = true;
        }
        // The pose's own moment: its frame's when dated, else the usual lateness.
        let moment = made.or_else(|| received.checked_sub(OSC_POSE_LATE)).unwrap_or(received);
        // Both poses after the stop and in order: one from before it (poses one in three, or one overtaking another) is the move itself.
        if let (Some(stop), Some((before_at, before))) = (self.stopped_at.filter(|_| !self.moving_hands), self.last_pose.filter(|(at, _)| *at < moment)) {
            let before = if before_at >= stop { before } else { pose };
            let after = moment.saturating_duration_since(stop);
            let moved = ((0..3).map(|i| (pose[i] - before[i]).powi(2)).sum::<f32>()).sqrt();
            if after >= SMOOTH_TAIL_FROM && after <= SMOOTH_TAIL_TO && moved > SMOOTH_TAIL_M && self.smooth_seen.is_none() {
                self.smooth_seen = Some(true);
                self.smooth_decided();
            }
        }
        if self.last_pose.is_none_or(|(at, _)| at < moment) {
            self.last_pose = Some((moment, pose));
        }
        self.level = self.level_of(options.level);
        if options.smooth.or(self.smooth_seen) != Some(false) {
            self.pending = Some((received, pose));
            self.pending_made = made;
            return None;
        }
        self.pending = None;
        // For a moment past our newest turn: it waits until a turn covers it.
        if let Some(m) = made.filter(|m| self.turns.back().is_some_and(|t| t.for_at < *m) && m.saturating_duration_since(received) < WAIT_AT_MOST) {
            self.waiting.push_back((received, m, pose));
            if self.waiting.len() > 8 {
                self.waiting.pop_front();
            }
            return None;
        }
        self.sample_made(received, made, pose, false, None, reckon)
    }

    /// Each turn: a pose that waited and settled is used; and VRChat's silence while the copy moved puts the copy down.
    pub fn settle(&mut self, now: std::time::Instant, reckon: &mut Reckon) -> Option<Resynced> {
        if self.lens_is_away(now) {
            return None;
        }
        // Dated poses whose moment a turn now covers, oldest first; what changed the copy most is said.
        let newest = self.turns.back().map(|t| t.for_at);
        let mut said: Option<Resynced> = None;
        while let Some(&(received, made, pose)) = self.waiting.front() {
            if newest.is_none_or(|n| n < made) {
                break;
            }
            self.waiting.pop_front();
            if let Some(done) = self.sample_made(received, Some(made), pose, false, None, reckon) {
                if said.is_none_or(|s| matches!(s, Resynced::Agreed)) {
                    said = Some(done);
                }
            }
        }
        if said.is_some() {
            return said;
        }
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
                    return self.sample_made(received, None, pose, true, Some(now), reckon);
                }
            }
        }
        if let Some((received, pose)) = self.pending.filter(|(at, _)| now.saturating_duration_since(*at) >= SETTLED) {
            self.pending = None;
            let made = self.pending_made.take();
            return self.sample_made(received, made, pose, true, None, reckon);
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
                    return Some(Resynced::Settled { by_m: by });
                }
            }
        }
        let Some(h) = reckon.held_hand() else { return None };
        // Silence is longer than a few of VRChat's own gaps (batch 1227 D: at 17 fps, three poses lost in a row were 200 ms, and a held camera
        // was put down as lying).
        let silence = SILENCE.max(std::time::Duration::from_secs_f32(self.pose_gap_s * 6.0));
        if self.pending.is_some() || now.saturating_duration_since(heard) < silence || now.saturating_duration_since(heard) > std::time::Duration::from_secs(5) {
            return None;
        }
        let when = now.checked_sub(OSC_POSE_LATE)?;
        // How far the holding hand carried the panel, not how far the copy moved: a correction (a settle, a press, the keeper) moves the copy
        // of a camera held still, and VRChat, which sends a pose only when its camera moves, rightly says nothing (the sandbox, 2026-12-07:
        // a 40 mm settle of a still-held copy put it down as lying 200 ms later, and every later grab and press was judged on a camera
        // believed lying).
        let (ta, tb) = (*self.at(when.checked_sub(SILENCE)?)?, *self.at(when)?);
        let (a, ha, hb) = (ta.panel?, ta.hands[h]?, tb.hands[h]?);
        let b = then(&hb, &then(&undone(&ha), &a));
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
        self.sample_made(received, None, pose, settled, still_at, reckon)
    }

    /// [`Self::sample`], `made` the render moment of the VRChat frame that sent the pose when its frame clock dated it (batch 1227 D): then it
    /// is matched to the copy for that moment within [`DATED_SPREAD`], compared with an allowance for what is left of the dating's error
    /// ([`DATED_PER_SPEED_S`]), and the turning hands refuse nothing ([`DATED_LEARN_M_S`]).
    fn sample_made(&mut self, received: std::time::Instant, made: Option<std::time::Instant>, pose: [f32; 6], settled: bool, still_at: Option<std::time::Instant>, reckon: &mut Reckon) -> Option<Resynced> {
        self.settled_exactly = false;
        // Dated by the clock only where the copy for that moment is known.
        let made = made.filter(|m| still_at.is_none() && self.copy_for(*m).is_some());
        let mut when = match made {
            Some(m) => self.copy_for(m)?.0,
            None => received.checked_sub(OSC_POSE_LATE)?,
        };
        if let Some(at) = still_at {
            when = self.at(at)?.at;
        }
        let mut turn = *self.at(when)?;
        let mut copy = turn.panel?;
        if let Some((at, dated, hands, grips)) = made.and_then(|m| self.copy_for(m)) {
            copy = dated;
            turn = Turn { at, for_at: made.unwrap_or(at), panel: Some(dated), hands, grips };
        }
        let seen = unity_pose(pose);
        let (speed, spin) = if still_at.is_some() { self.speed_over(when, std::time::Duration::from_millis(90)) } else { self.speed(when) };
        let quiet = self.quiet_from.is_none_or(|q| when >= q);
        if self.world.is_some() && self.moving_until.is_some_and(|u| when < u) {
            // Walking, turning, falling: VRChat's world moves under the room, the copy does not.
            self.last_copy = Some(copy);
            let done = self.reanchor(&seen, &copy);
            self.last_truth = self.world.map(|w| self.truth_of(&w, &seen, &copy));
            return done;
        }
        if let Some(world) = self.world {
            let mut truth = self.truth_of(&world, &seen, &copy);
            // VRChat's frame time is not ours: the instant whose copy matches best (by its frame clock when dated, else about the fixed lateness).
            let found = match made { Some(m) => self.matched_dated(m, &truth), None => self.matched(received, &truth) };
            if let Some((at, matched, hands, grips, _)) = found {
                when = at;
                copy = matched;
                turn = Turn { at, for_at: made.unwrap_or(at), panel: Some(matched), hands, grips };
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
                // While VRChat says its player moves, a centimetre's jump is the world moving (a mover, a fall): not only a teleport's metres.
                let jump = if self.said_moving_until.is_some_and(|u| when <= u) { 0.01 } else { TELEPORT_M };
                if still && dot(jumped, jumped).sqrt() > jump && dot(copied, copied).sqrt() < 0.01 {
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
            // What the comparison found, for the log and the calibration check (the proof of this path in a real session).
            let deg_seen = if self.level { 0.0 } else { deg };
            self.last_off = Some((by, deg_seen, made.is_some()));
            if made.is_some() { self.summary.dated += 1 } else { self.summary.fixed += 1 }
            self.summary.offs_mm.push(by * 1000.0);
            self.summary.offs_deg.push(deg_seen);
            let per_speed = if made.is_some() { DATED_PER_SPEED_S } else { RESYNC_PER_SPEED_S * 0.5 };
            if by > RESYNC_M + per_speed * speed || deg > RESYNC_DEG + per_speed * spin {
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
            if quiet {
                self.agreed_at = Some(when);
            } else {
                self.summary.refused_not_quiet += 1;
            }
            if made.is_some() {
                // Dated by VRChat's frame clock: exact for its moment, also while the hands turn. The copy takes it whole, its turn too when
                // VRChat does not level it.
                // A share, not the whole: each pose is exact for its moment, but VRChat's world as learnt is a few millimetres off along what
                // its poses cannot tell, and differently at each turn of the hand; taken whole, that came out as a wobble of the copy on the
                // hand while it turned (the simulation: 6-20 mrad at the eye). A share averages it over the turns; a real disagreement is put.
                if by > 0.0005 && quiet {
                    reckon.nudge_turned(&truth, reckon.held_hand().and_then(|h| turn.hands[h]), DATED_SHARE, !self.level);
                }
                // Kept for a refit only from slow moments, the hands taken exactly at the pose's moment (not the best-agreeing instant about
                // it, which leans toward the world as it is): the fit is weak along the axes the hand turns little about, so each millimetre of
                // a pair's error comes out many times larger at the hand (the simulation: 1 mm pairs, 8 mm off).
                if quiet && speed < REFINE_M_S && spin < REFINE_DEG_S {
                    if let Some((at, panel, hands, grips)) = made.and_then(|m| self.copy_for(m)) {
                        self.refine_with(&seen, &Turn { at, for_at: made.unwrap_or(at), panel: Some(panel), hands, grips }, reckon);
                    }
                }
            } else if speed < 0.3 && spin < 40.0 && by > 0.0005 && quiet {
                // Agreeing, matched in time: the copy takes it, whole when the hands are slow (VRChat's frame time then moves nothing), half
                // otherwise (what is left is its frame time between two of ours).
                reckon.nudge(&truth, reckon.held_hand().and_then(|h| turn.hands[h]), if speed < SLOW_M_S && spin < 20.0 { 1.0 } else { 0.5 });
            }
            if !(quiet && speed < 0.1 && spin < 15.0) {
                return Some(Resynced::Agreed);
            }
        } else if made.is_some() {
            if !(quiet && speed < DATED_LEARN_M_S && spin < DATED_LEARN_DEG_S) {
                if !quiet { self.summary.refused_not_quiet += 1; }
                return None;
            }
        } else if !(quiet && speed < 0.1 && spin < 15.0) {
            return None;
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
        // The person's lining up restored with where VRChat's poses put the copy then (batch 1227 D round 2): the world learnt with that
        // offset, when it still fits them; else freely, as below (and the check against the kept offset then says it moved).
        if let Some(known) = self.known_offset {
            // Not enough to tell yet: wait for more, rather than learn freely what the kept offset would learn better.
            let (world, residual) = fit_world_known(&pairs, known)?;
            if residual <= KNOWN_OFFSET_HOLDS_M {
                self.world = Some(world);
                self.agreed_at = Some(when);
                self.note(received, "learnt", residual);
                return Some(Resynced::Learnt { offset: known, residual_m: residual });
            }
        }
        // By the places always (batch 1227 D): the yaw from the turns takes the copy's own turn error (the opening's few degrees) as VRChat's
        // world's, and every put after lands that far off; the places hold whatever the copy's turn. Its turn is learnt next, from the turns.
        let (world, offset, residual) = fit_world(&pairs, true)?;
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
        self.agreed_at = Some(when);
        self.note(received, "learnt", residual);
        // The copy's own turn off VRChat's panel, when VRChat's poses carry the hand's turn (not levelled) and no marks or person set it: turned
        // in its own frame here, and the offset given in the turned frame, so the caller's shift lands it where VRChat's is.
        let offset = match (!self.level && !self.measured).then(|| own_turn(&world, &pairs)).flatten() {
            Some(by) => {
                reckon.turn_own(&by);
                self::turn(&undone(&by), offset)
            }
            None => offset,
        };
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
        self.put_times.push_back(at);
        while self.put_times.len() > 8 {
            self.put_times.pop_front();
        }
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

#[cfg(test)]
mod close_replay;
#[cfg(test)]
mod grip_replay;
#[cfg(test)]
mod line_up_replay;
#[cfg(test)]
mod carried_at_once;
#[cfg(test)]
mod no_marks;

/// Replays what real VRChat did in the SteamVR sandbox (2026-11-13, camera4/m1): the poses SteamVR had, and where the pattern reader then
/// saw the panel with both eyes (its ground truth, 0.3 mm spread when still).
#[cfg(test)]
mod tests {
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
        // The original nightly.10 example at -0.1 m is inside held reach.
        // Keep both verdicts in the replay so the precise change is explicit.
        for old_rules in [true, false] {
            let mut reckon = Reckon { rules_before: old_rules, ..Reckon::lying_at(panel) };
            let hands = [near(-0.1), near(0.0)];
            reckon.tick(hands, [false; 2], [false; 2]);
            reckon.tick(hands, [false, true], [false; 2]);
            let (_, h) = reckon.tick(hands, [true, false], [false; 2]);
            if old_rules {
                assert_eq!((h.taken, h.let_go, h.ignored), (None, Some(1), Some(0)));
                assert_eq!(reckon.held_hand(), None);
            } else {
                assert_eq!((h.taken, h.passed_from, h.ignored), (Some(0), Some(1), None));
                assert_eq!(reckon.held_hand(), Some(0));
            }
        }
        // Pressed in the release poll outside takeover reach: it lies there.
        let mut reckon = Reckon::lying_at(panel);
        reckon.tick([near(-1.0), near(0.0)], [false; 2], [false; 2]);
        reckon.tick([near(-1.0), near(0.0)], [false, true], [false; 2]);
        let (_, h) = reckon.tick([near(-1.0), near(0.0)], [true, false], [false; 2]);
        assert_eq!((h.taken, h.let_go, h.ignored), (None, Some(1), Some(0)));
        assert_eq!(reckon.held_hand(), None);
    }

    /// turn11's press 44 (2026-12-07): the tools 37 mm off VRChat's panel, the right hand pressed to take it over from the left; judged against
    /// the believed panel it was out of reach, so the left's let-go left it "lying" while VRChat had given it the right hand. A measure of
    /// the panel where it is re-judges that press: in reach, the grip held since and the hand still, it is the right hand's. Out of reach
    /// of the measured panel too, the grip let go, or the hand moved since: nothing.
    #[test]
    fn a_takeover_judged_against_a_wrong_panel_is_judged_again_where_it_is_measured() {
        let rot = |m: [[f32; 3]; 3], at: [f32; 3]| Matrix34 { m: [[m[0][0], m[0][1], m[0][2], at[0]], [m[1][0], m[1][1], m[1][2], at[1]], [m[2][0], m[2][1], m[2][2], at[2]]] };
        let believed = rot([[0.70902878, -0.61025387, 0.35337126], [-0.00010740757, 0.50101209, 0.86543727], [-0.7051819, -0.6136589, 0.35516703]], [0.13452163, 1.2992171, -0.35223272]);
        let measured = rot([[0.6844147, -0.63095874, 0.36533648], [0.000121163095, 0.50117946, 0.8653404], [-0.7290954, -0.5922084, 0.34309146]], [0.1597997, 1.3048419, -0.3535696]);
        let hand = |x: f32, z: f32, at: [f32; 3]| rot([[0.9063078, -0.21130913, 0.36599815], [0.0, 0.8660254, 0.5], [-0.42261827, -0.4531539, 0.7848856]], [at[0] + x, at[1], at[2] + z]);
        let (left, right) = (hand(0.0, 0.0, [0.12, 1.28, -0.28]), hand(0.0, 0.0, [0.20, 1.30, -0.30]));
        let run = |grip_after: bool, right_after: Matrix34| {
            let mut reckon = Reckon::lying_at(believed);
            reckon.tick([Some(left), Some(right)], [false; 2], [false; 2]);
            assert_eq!(reckon.tick([Some(left), Some(right)], [true, false], [false; 2]).1.taken, Some(0));
            let (_, h) = reckon.tick([Some(left), Some(right)], [true, true], [false; 2]);
            assert_eq!((h.taken, h.ignored), (None, Some(1)), "out of reach of the believed panel");
            assert_eq!(reckon.tick([Some(left), Some(right)], [false, true], [false; 2]).1.let_go, Some(0));
            reckon.tick([Some(left), Some(right_after)], [false, grip_after], [false; 2]);
            assert_eq!(reckon.held_hand(), None);
            (reckon.retake(&measured, [Some(left), Some(right_after)]), reckon.retake(&believed, [Some(left), Some(right_after)]))
        };
        assert_eq!(run(true, right), (Some(1), None));
        assert_eq!(run(false, right), (None, None), "the grip let go since");
        assert_eq!(run(true, hand(0.05, 0.0, [0.20, 1.30, -0.30])), (None, None), "the hand moved since");
    }

    /// The same-poll pass keeps nightly's re-grip guard (REGRIP_LOST, 40 ms): A lets go, B takes it, then B lets go and A presses again.
    /// A press 20 ms after A's own let-go does not take it back, whether in B's release poll or the poll after (nightly's route); at 45 ms
    /// it does, in both. And the giver's let-go counts: B, having passed it at the same poll, cannot re-grip it 20 ms later.
    #[test]
    fn a_same_poll_pass_keeps_the_quick_re_grip_guard() {
        use std::time::Duration;
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let near = |dx: f32| Some(Matrix34 { m: [[1.0, 0.0, 0.0, dx], [0.0, 1.0, 0.0, 1.32], [0.0, 0.0, 1.0, -0.31]] });
        let hands = [near(-0.1), near(0.0)];
        let ms = |v: u64| Duration::from_millis(v);
        for a in [0usize, 1] {
            let b = 1 - a;
            let g = |a_down: bool, b_down: bool| { let mut g = [false; 2]; g[a] = a_down; g[b] = b_down; g };
            for (after, same_poll, kept) in [(20, true, false), (20, false, false), (45, true, true), (45, false, true)] {
                let t0 = std::time::Instant::now();
                let mut reckon = Reckon::lying_at(panel);
                reckon.step_at(t0, hands, g(false, false), [false; 2]);
                reckon.step_at(t0 + ms(1), hands, g(true, false), [false; 2]);
                assert_eq!(reckon.held_hand(), Some(a));
                // A lets go at t1; B takes it 5 ms later.
                let t1 = t0 + ms(100);
                reckon.step_at(t1, hands, g(false, false), [false; 2]);
                let (_, h) = reckon.step_at(t1 + ms(5), hands, g(false, true), [false; 2]);
                assert_eq!(h.taken, Some(b), "B takes it");
                // B lets go and A presses again `after` ms past its own let-go: in B's release poll, or one poll later.
                let h = if same_poll {
                    reckon.step_at(t1 + ms(after), hands, g(true, false), [false; 2]).1
                } else {
                    reckon.step_at(t1 + ms(after) - ms(4), hands, g(false, false), [false; 2]);
                    reckon.step_at(t1 + ms(after), hands, g(true, false), [false; 2]).1
                };
                let case = format!("A={a} after {after} ms, same poll {same_poll}");
                if kept {
                    assert_eq!((h.taken, reckon.held_hand()), (Some(a), Some(a)), "{case}");
                } else {
                    assert_eq!((h.taken, h.ignored, reckon.held_hand()), (None, Some(a), None), "{case}");
                }
            }
            // The giver of a same-poll pass: its let-go is that poll's, so its own press 20 ms later is a lost re-grip.
            let t0 = std::time::Instant::now();
            let mut reckon = Reckon::lying_at(panel);
            reckon.put(Some(b), panel, hands[b]);
            reckon.step_at(t0, hands, g(false, true), [false; 2]);
            let (_, h) = reckon.step_at(t0 + ms(11), hands, g(true, false), [false; 2]);
            assert_eq!((h.taken, h.passed_from), (Some(a), Some(b)), "A={a}: the same-poll pass");
            let (_, h) = reckon.step_at(t0 + ms(25), hands, g(false, true), [false; 2]);
            assert_eq!((h.taken, h.ignored), (None, Some(b)), "A={a}: B's re-grip 14 ms after passing it");
        }
    }

    /// A receiver whose pose SteamVR flags valid but holds NaN never takes the panel at a same-poll pass: the panel stays finite and lying
    /// where the giver let it go.
    #[test]
    fn a_receiver_with_a_pose_that_is_not_finite_does_not_take_it() {
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let near = |dx: f32| Matrix34 { m: [[1.0, 0.0, 0.0, dx], [0.0, 1.0, 0.0, 1.32], [0.0, 0.0, 1.0, -0.31]] };
        for a in [0usize, 1] {
            let b = 1 - a;
            let mut bad = near(-0.1);
            bad.m[1][3] = f32::NAN;
            let mut hands = [None; 2];
            hands[a] = Some(bad);
            hands[b] = Some(near(0.0));
            let mut reckon = Reckon::lying_at(panel);
            reckon.put(Some(b), panel, hands[b]);
            let mut g = [false; 2];
            g[b] = true;
            reckon.tick(hands, g, [false; 2]);
            let mut g = [false; 2];
            g[a] = true;
            let (at, h) = reckon.tick(hands, g, [false; 2]);
            assert_eq!((h.taken, h.let_go, reckon.held_hand()), (None, Some(b), None), "A={a}");
            let at = at.unwrap();
            assert!(finite(&at) && apart(&at, &panel) < 1e-5, "A={a}: {at:?}");
            assert!(!vrchat_takes(&HELD_TAKE, &panel, &bad, a, 1.0) && !vrchat_takes(&LYING_TAKE, &panel, &bad, a, 1.0));
        }
    }

    #[test]
    fn camera_pair7_same_poll_pass_keeps_the_panel_in_the_receiving_hand() {
        let cases: Value = serde_json::from_str(include_str!("testdata_camera/pair7-same-poll.json")).unwrap();
        for case in cases.as_array().unwrap() {
            let giver = case["passed_from"].as_u64().unwrap() as usize;
            let receiver = 1 - giver;
            let panel = m(&case["panel"]);
            let mut hands = [Some(m(&case["hands"][0])), Some(m(&case["hands"][1]))];
            let mut reckon = Reckon::lying_at(panel);
            reckon.put(Some(giver), panel, hands[giver]);
            reckon.tick(hands, [giver == 0, giver == 1], [false; 2]);
            let grips = [receiver == 0, receiver == 1];
            let (at_pass, h) = reckon.tick(hands, grips, [false; 2]);
            assert_eq!((h.taken, h.passed_from, h.ignored), (Some(receiver), Some(giver), None));
            let original = at_pass.unwrap();
            assert!(apart(&original, &panel) < 1e-6);
            hands[receiver].as_mut().unwrap().m[0][3] += 0.1;
            let carried = reckon.tick(hands, grips, [false; 2]).0.unwrap();
            assert!((carried.m[0][3] - original.m[0][3] - 0.1).abs() < 1e-6);
        }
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
    fn camera_layout4_blocked_x_does_not_close_the_recorded_camera() {
        use super::super::block::{CameraTrigger, TriggerSample};
        let data = recorded();
        let aim = data["aims"].as_array().unwrap().iter().find(|a| a["name"] == "cxc60").unwrap();
        let mut reckon = Reckon::lying_at(m(&aim["panel"]));
        let hands = [None, Some(m(&aim["hand"]))];
        let mut trigger = CameraTrigger::default();
        let since = std::time::Instant::now();
        for (down, blocked, closes) in [(false, true, false), (true, true, false), (true, false, false), (false, false, false), (true, false, true)] {
            let sample = Some(TriggerSample { down, since: blocked.then_some(since), changed_after_block: false });
            let game = trigger.scene_press(sample);
            trigger.read(blocked, sample);
            assert_eq!(reckon.tick(hands, [false; 2], [false, game]).1.closed, closes);
        }
    }

    #[test]
    fn a_trigger_with_vrchats_laser_on_the_x_closes_it_and_nothing_else_does() {
        let data = recorded();
        for aim in data["aims"].as_array().unwrap().iter().chain(data["aims_m4"].as_array().unwrap()) {
            let name = aim["name"].as_str().unwrap();
            let (panel, unit, hand) = (m(&aim["panel"]), aim["unit"].as_f64().unwrap() as f32, m(&aim["hand"]));
            assert_eq!(on_close(&panel, unit, None, &hand), aim["closed_in_vrchat"].as_bool().unwrap(), "{name}");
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
        assert!(by_the_close(&panel, unit, None, o, d));
        // Picture D's spot, as laid since batch 1206: the foot of our QR code button, the one nearest the X, just over it.
        let qr = zones::in_units(Zone::CameraQr).rect;
        let (o, d) = at(CLOSE_AT[0], qr.max.y - 4.0);
        assert!(by_the_close(&panel, unit, None, o, d), "picture D's spot is left to VRChat");
        // The middle of every button over the camera, and of the line under the panel, stays ours.
        for zone in Zone::CAMERA.into_iter().filter(|z| z.in_camera_cluster()).chain([Zone::CameraCaption, Zone::CameraAct]) {
            let c = zones::in_units(zone).rect.center();
            let (o, d) = at(c.x, c.y);
            assert!(!by_the_close(&panel, unit, None, o, d), "{zone:?}");
        }
        // How much of the QR code button is given up: under a fifth of it.
        let (w, h) = (qr.width() as usize, qr.height() as usize);
        let mut given = 0;
        for i in 0..w {
            for j in 0..h {
                let (o, d) = at(qr.min.x + i as f32 + 0.5, qr.min.y + j as f32 + 0.5);
                given += by_the_close(&panel, unit, None, o, d) as usize;
            }
        }
        assert!(given * 5 < w * h, "{given} of {}", w * h);
        // Every recorded press that closed VRChat's camera was by the X.
        let data = recorded();
        for aim in data["aims"].as_array().unwrap().iter().chain(data["aims_m4"].as_array().unwrap()).filter(|a| a["closed_in_vrchat"].as_bool().unwrap()) {
            let (o, d) = laser(&m(&aim["hand"]));
            assert!(by_the_close(&m(&aim["panel"]), aim["unit"].as_f64().unwrap() as f32, None, o, d), "{}", aim["name"]);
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

    #[test]
    fn a_turn_s_rotation_vector_comes_back() {
        for v in [[0.0, 0.0, 0.0], [0.05, -0.02, 0.01], [0.0, 0.0, 0.29], [-0.2, 0.1, -0.15]] {
            let back = turn_of(&turned_by(v));
            assert!((0..3).all(|i| (back[i] - v[i]).abs() < 1e-4), "{v:?} came back {back:?}");
        }
    }

    /// Batch 1227 item 4: the first frame of an opening is laid by the kept fit before anything is read. nightly.48's kept fits came only from
    /// the outline's corrections (which N4N0's marks switch off) and held no turn, so a marks avatar opened at the guess, 17-35 mm and ~5°
    /// off. Where the marks see it while it still lies where it opened now makes the fit, turn included: the next opening, with the head and
    /// the wrist elsewhere, is within a few mrad of VRChat's panel from its first frame.
    #[test]
    fn where_the_marks_saw_it_open_lays_the_next_opening_on_vrchat_s_panel() {
        use super::super::camera_reposition::seen_mrad;
        // VRChat's panel for this avatar, by a truth the guess does not know: 25 mm off and turned ~5° in its own frame.
        let truth = Fit { nudge_m: [0.018, 0.012, -0.012], turn_rad: [0.03, -0.07, 0.04], width_m: 0.27, ..Fit::HEADSET };
        let (head, wrist) = (posed(0.0, -20.0, 0.0, [0.0, 1.65, 0.0]), posed(-10.0, 35.0, 80.0, [-0.22, 1.25, -0.30]));
        let mut reckon = Reckon::default();
        let laid = reckon.open_fitted(&head, &wrist, Some(&wrist), &Fit::HEADSET);
        let seen = truth.opening(&head, &wrist);
        let first = seen_mrad(&laid, &seen, 0.5);
        assert!(first > 40.0, "the guess's first frame was {first:.1} mrad off");
        let kept = reckon.fit_seen_where_opened(&seen, truth.width_m).expect("kept");
        assert!((kept.width_m - truth.width_m).abs() < 1e-6 && !kept.by_person && kept.from_wrist == Fit::HEADSET.from_wrist);
        // Next openings, elsewhere: the head and the wrist turned and moved.
        for (head, wrist) in [
            (posed(40.0, -10.0, 3.0, [0.4, 1.60, 0.2]), posed(30.0, 20.0, 60.0, [0.1, 1.20, -0.1])),
            (posed(-70.0, -35.0, 0.0, [-1.0, 1.70, 1.0]), posed(-80.0, 50.0, 100.0, [-1.3, 1.30, 0.8])),
            (posed(170.0, 0.0, -5.0, [0.0, 1.55, 0.0]), posed(160.0, 10.0, 45.0, [-0.05, 1.10, 0.35])),
        ] {
            let mut next = Reckon::default();
            let laid = next.open_fitted(&head, &wrist, Some(&wrist), &kept);
            let off = seen_mrad(&laid, &truth.opening(&head, &wrist), 0.5);
            assert!(off < 1.0, "the next opening's first frame was {off:.2} mrad off");
            assert!(seen_mrad(&Fit::HEADSET.opening(&head, &wrist), &truth.opening(&head, &wrist), 0.5) > 40.0);
        }
        // Kept from another kept fit, it stays the truth (no drift from opening to opening).
        let mut again = Reckon::default();
        again.open_fitted(&head, &wrist, Some(&wrist), &kept);
        let twice = again.fit_seen_where_opened(&seen, truth.width_m).expect("kept again");
        let off = seen_mrad(&twice.opening(&head, &wrist), &seen, 0.5);
        assert!(off < 0.5, "{off:.2} mrad");
    }

    /// What is not where it opened is never kept: a panel a hand took, one laid by the controller (no wrist), a misreading far off, a turn no
    /// VRChat panel has.
    #[test]
    fn only_a_panel_lying_where_it_opened_is_kept_by_the_marks() {
        let (head, wrist) = (posed(0.0, -20.0, 0.0, [0.0, 1.65, 0.0]), posed(-10.0, 35.0, 80.0, [-0.22, 1.25, -0.30]));
        let mut reckon = Reckon::default();
        let laid = reckon.open_fitted(&head, &wrist, Some(&wrist), &Fit::HEADSET);
        assert!(reckon.fit_seen_where_opened(&then(&laid, &moved_by([0.0, 0.15, 0.0])), 0.288).is_none(), "15 cm off is a misreading");
        assert!(reckon.fit_seen_where_opened(&then(&laid, &turned_by([0.0, 0.4, 0.0])), 0.288).is_none(), "23° is a misreading");
        let mut by_controller = Reckon::default();
        let laid_c = by_controller.open_fitted(&head, &wrist, None, &Fit::HEADSET);
        assert!(by_controller.fit_seen_where_opened(&laid_c, 0.288).is_none());
        // Taken by the left hand and let go: no longer where it opened.
        let grip_at = then(&laid, &posed(0.0, 0.0, 0.0, [0.0, -0.02, 0.06]));
        reckon.tick([Some(grip_at), None], [false; 2], [false; 2]);
        reckon.tick([Some(grip_at), None], [true, false], [false; 2]);
        reckon.tick([Some(grip_at), None], [false; 2], [false; 2]);
        assert!(reckon.taken_since_open());
        assert!(reckon.fit_seen_where_opened(&laid, 0.288).is_none());
    }

    /// A fits file from before batch 1227 (no turn) is read with none.
    #[test]
    fn a_fit_kept_before_the_turn_was_measured_reads_with_none() {
        let fit: Fit = serde_json::from_str(r#"{"from_wrist":[0.0424,-0.1735,-0.0884],"width_m":0.29,"nudge_m":[0.01,0.02,0.0],"by_person":false}"#).expect("read");
        assert_eq!(fit.turn_rad, [0.0; 3]);
        assert!(fit.sound());
    }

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

    /// What the picture or the person measured is kept per avatar. An avatar with none gets nothing, so the built-in guess: never another
    /// avatar's measure (Astra's review of 9671e28c). A file from before is dropped; a broken one is not read.
    #[test]
    fn fits_are_kept_per_avatar() {
        let older = r#"{ "from_wrist": [0.05, -0.15, -0.09], "width_m": 0.29 }"#;
        assert_eq!(Fits::parse_counted(older), (Fits::default(), 1), "a file of one fit is from before the cluster: dropped");
        let mut fits = Fits::default();
        assert_eq!(fits.for_avatar(Some("avtr_a")), None);
        let a = Fit { width_m: 0.27, by_person: true, ..Fit::SANDBOX };
        let b = Fit { width_m: 0.31, ..Fit::SANDBOX };
        fits.keep(Some("avtr_a"), a);
        fits.keep(Some("avtr_b"), b);
        assert_eq!(fits.for_avatar(Some("avtr_a")), Some((a, FitFrom::Person)));
        assert_eq!(fits.for_avatar(Some("avtr_b")), Some((b, FitFrom::Picture)));
        assert_eq!(fits.for_avatar(Some("avtr_c")), None, "another avatar's measure never lays an avatar not measured");
        assert_eq!(fits.for_avatar(None), None);
        assert_eq!(fits.measured_for(Some("avtr_c")), None, "nor is it what a reset goes back to");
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
        let round1 = r#"{ "version": 2, "avatars": { "avtr_a": { "from_wrist": [0.0424, -0.1735, -0.0884], "width_m": 0.28, "nudge_m": [0.0, 0.04, 0.0], "by_person": true } }, "latest": null }"#;
        let read = Fits::parse(round1);
        assert_eq!(read.for_avatar(Some("avtr_a")).map(|(_, from)| from), Some(FitFrom::Person));
        assert!(read.avatars.is_empty());
        // The window's ask for a lining up goes through the file.
        let asked = Fits { line_up_asked: true, ..read };
        assert!(Fits::parse(&serde_json::to_string(&asked).unwrap()).line_up_asked);
    }

    /// Batch 1207: every measure kept before the camera cluster is dropped once (Enzo's file held the sandbox's misreading as its latest), and a
    /// measure that nudges the panel further than VRChat opens it is no fit.
    #[test]
    fn measures_from_before_the_cluster_are_dropped_once_and_misreadings_are_none() {
        let sandbox_misreading = Fit { width_m: 0.281, nudge_m: [0.155, -0.069, 0.043], ..Fit::SANDBOX };
        let lined_up = Fit { width_m: 0.303, nudge_m: [0.029, 0.051, 0.046], by_person: true, ..Fit::SANDBOX };
        assert!(!sandbox_misreading.sound() && lined_up.sound() && Fit::HEADSET.sound());
        let mut before = Fits::default();
        before.keep(Some("avtr_a"), Fit { width_m: 0.29, ..Fit::SANDBOX });
        before.keep(Some("avtr_b"), lined_up);
        let mut text: serde_json::Value = serde_json::to_value(&before).unwrap();
        text.as_object_mut().unwrap().remove("version");
        let (read, dropped) = Fits::parse_counted(&text.to_string());
        assert_eq!((read.for_avatar(Some("avtr_a")), read.for_avatar(Some("avtr_b")), dropped), (None, None, 3), "the picture's, the person's and the latest");
        assert_eq!(read.version, FITS_VERSION);
        // Written back at this version, it is read as it is.
        assert_eq!(Fits::parse_counted(&serde_json::to_string(&before).unwrap()), (before.clone(), 0));
        // The misreading, written at this version, is left out when read.
        let mut now = before.clone();
        now.keep(Some("local:sdk_M3 edge marks"), sandbox_misreading);
        let read = Fits::parse(&serde_json::to_string(&now).unwrap());
        assert_eq!(read.for_avatar(Some("local:sdk_M3 edge marks")), None);
        assert!(read.latest.is_none_or(|fit| fit.sound()) && !read.avatars.contains_key("local:sdk_M3 edge marks"));
        // A person's lining up is theirs, made on purpose: kept past the picture's 10 cm (Astra: an 11 cm one was refused and Done said
        // nothing), read back, and it lays that avatar; past where VRChat ever opens its panel it is still no fit.
        let eleven = Fit { nudge_m: [0.0, 0.11, 0.0], by_person: true, ..Fit::SANDBOX };
        assert!(eleven.sound() && !Fit { by_person: false, ..eleven }.sound());
        let mut mine = Fits::default();
        mine.keep(Some("avtr_a"), eleven);
        let read = Fits::parse(&serde_json::to_string(&mine).unwrap());
        assert_eq!(read.for_avatar(Some("avtr_a")), Some((eleven, FitFrom::Person)), "Done, closed, opened again: still lined up");
        assert!(!Fit { from_wrist: [0.5, 0.0, 0.0], ..eleven }.sound(), "half a metre from the wrist is no panel");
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
    fn a_stationary_camera_grip_follows_the_hand_after_a_shutter_press() {
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let mut hand = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.32], [0.0, 0.0, 1.0, -0.31]] };
        let mut reckon = Reckon::lying_at(panel);
        let now = std::time::Instant::now();
        let grips = [false, true];
        reckon.camera_step(now, [None, Some(hand)], grips, [false; 2], None, [false; 2]);
        assert!(reckon.pending_anchor().is_some());
        reckon.follow_through_shutter(grips);
        reckon.step_viewed_at(now, [None, Some(hand)], grips, [false, true], None);
        hand.m[0][3] += 0.12;
        let (moved, _) = reckon.step_viewed_at(now, [None, Some(hand)], grips, [false; 2], None);
        assert_eq!(reckon.held_hand(), Some(1));
        assert!((moved.unwrap().m[0][3] - panel.m[0][3] - 0.12).abs() < 1e-5);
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
    /// The same hand pressing again 11 to 40 ms after letting go loses it ([`REGRIP_LOST`]).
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

    /// Batch 1235, row 22: while a 3D capture flies VRChat's lens round the person, VRChat sends the lens's pose, and the camera's tools went after
    /// it (the owner's session: 158 puts in 15 s, 8 to 115 cm each). They stay on the panel, lying or carried in the hand, and VRChat's word of
    /// its panel is taken again once the lens landed.
    #[test]
    fn a_flying_lens_takes_the_tools_nowhere() {
        let world = World { yaw: 0.4, scale: 1.0, at: [2.0, 0.0, -1.0] };
        let panel = facing([0.0, 1.34, -0.35], [0.0, 1.65, 0.0]);
        let hand = |x: f32| Some(Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 1.32], [0.0, 0.0, 1.0, -0.31]] });
        // As it was, the flight told to nobody: the tools go after the lens.
        let clock = std::time::Instant::now();
        let (mut reckon, mut resync, mut furthest) = (Reckon::lying_at(panel), Resync::with_world(world), 0f32);
        for i in 0..270u64 {
            let t = clock + std::time::Duration::from_millis(i * 11);
            let (f, h) = reckon.step_at(t, [None, hand(0.0)], [false; 2], [false; 2]);
            resync.turn(t, f, [None, hand(0.0)], [false; 2], &h);
            if i % 3 == 0 {
                let a = i as f32 * 11.0 / 1500.0;
                resync.heard(t, osc_of(&world, &facing([1.5 * a.sin(), 1.6, 1.5 * a.cos() - 0.5], [0.0, 1.2, 0.0])), PLAIN, &mut reckon);
            }
            resync.settle(t, &mut reckon);
            furthest = furthest.max(reckon.where_now([None, hand(0.0)]).map_or(0.0, |p| apart(&p, &panel)));
        }
        println!("without word of the flight: {} puts, the tools up to {:.0} mm from the panel", resync.puts, furthest * 1000.0);
        assert!(resync.puts > 3 && furthest > 0.5, "the case is the owner's: {} puts, {furthest} m", resync.puts);
        for fps in [17u64, 38] {
            for carried in [false, true] {
                let clock = std::time::Instant::now();
                let ms = |v: u64| clock + std::time::Duration::from_millis(v);
                let mut reckon = Reckon::lying_at(panel);
                let mut resync = Resync::with_world(world);
                let (mut t, mut sent) = (0u64, 0u64);
                let mut turn = |t: u64, x: f32, reckon: &mut Reckon, resync: &mut Resync| {
                    let grips = [false, carried && t > 20];
                    let (f, h) = reckon.step_at(ms(t), [None, hand(x)], grips, [false; 2]);
                    resync.turn(ms(t), f, [None, hand(x)], grips, &h);
                };
                while t < 6000 {
                    // The hand moves from the grip on.
                    let x = if carried { 0.1 * (t.saturating_sub(33) as f32 / 900.0).sin() } else { 0.0 };
                    turn(t, x, &mut reckon, &mut resync);
                    resync.lens_away(ms(t) + LENS_LANDS);
                    if t >= sent + 1000 / fps {
                        sent = t;
                        let a = t as f32 / 1500.0;
                        let lens = facing([1.5 * a.sin(), 1.6, 1.5 * a.cos() - 0.5], [0.0, 1.2, 0.0]);
                        assert_eq!(resync.heard(ms(t), osc_of(&world, &lens), PLAIN, &mut reckon), None);
                    }
                    assert_eq!(resync.settle(ms(t), &mut reckon), None, "{fps} fps, carried {carried}, {t} ms");
                    t += 11;
                }
                let x = if carried { 0.1 * ((t - 11).saturating_sub(33) as f32 / 900.0).sin() } else { 0.0 };
                let mut want = panel;
                want.m[0][3] += x;
                let now = reckon.where_now([None, hand(x)]).unwrap();
                assert!(apart(&now, &want) < 0.001, "{fps} fps, carried {carried}: {:.0} mm off the panel", apart(&now, &want) * 1000.0);
                assert_eq!(resync.puts, 0);
                // Landed: VRChat's word of its panel, 3 cm from the copy, is taken again.
                let landed = t + 800;
                let mut moved = want;
                moved.m[1][3] += 0.03;
                let mut put = false;
                while t < landed + 1500 {
                    turn(t, x, &mut reckon, &mut resync);
                    if t >= landed && t >= sent + 1000 / fps {
                        sent = t;
                        moved.m[1][3] += 0.0001;
                        put |= matches!(resync.heard(ms(t), osc_of(&world, &moved), PLAIN, &mut reckon), Some(Resynced::Put { .. }));
                    }
                    put |= matches!(resync.settle(ms(t), &mut reckon), Some(Resynced::Put { .. } | Resynced::Settled { .. }));
                    t += 11;
                }
                assert!(put, "{fps} fps, carried {carried}: back on VRChat's word");
            }
        }
    }

    const PLAIN: PoseOptions = PoseOptions { smooth: Some(false), level: Some(false) };

    /// The sandbox, 2026-12-07: VRChat sends its camera's pose only when the camera moves. A still-held camera whose copy a correction moved
    /// 4 cm is not carried: it stays held. Carried 10 cm while VRChat says nothing, it was never in that hand: put down where VRChat last said.
    #[test]
    fn vrchat_silent_over_a_corrected_copy_of_a_still_held_camera_keeps_it_held() {
        let world = World { yaw: 0.0, scale: 1.0, at: [0.0, 0.0, 0.0] };
        let clock = std::time::Instant::now();
        let ms = |v: u64| clock + std::time::Duration::from_millis(v);
        let grip = moved_by([0.0, 0.03, -0.12]);
        let run = |hand_at: &dyn Fn(u64) -> Matrix34, jump_at: Option<u64>| {
            let hand0 = hand_at(0);
            let mut reckon = Reckon::lying_at(then(&hand0, &grip));
            reckon.put(Some(1), then(&hand0, &grip), Some(hand0));
            let mut resync = Resync::with_world(world);
            resync.turn(ms(0), Some(then(&hand0, &grip)), [None, Some(hand0)], [false, true], &Happened::default());
            resync.heard(ms(0) + OSC_POSE_LATE, osc_of(&world, &then(&hand0, &grip)), PLAIN, &mut reckon);
            let mut said = Vec::new();
            for t in (10..=900u64).step_by(10) {
                let hand = hand_at(t);
                // The copy as the app shows it: in the hand, moved 4 cm by a correction from `jump_at`.
                let copy = then(&hand, &grip);
                let copy = if jump_at.is_some_and(|j| t >= j) { then(&copy, &moved_by([0.04, 0.0, 0.0])) } else { copy };
                resync.turn(ms(t), Some(copy), [None, Some(hand)], [false, true], &Happened::default());
                if let Some(r) = resync.settle(ms(t), &mut reckon) {
                    said.push(r);
                }
            }
            (said, reckon.held_hand())
        };
        let still = |_: u64| moved_by([0.2, 1.3, -0.3]);
        let (said, held) = run(&still, Some(300));
        assert!(!said.contains(&Resynced::Silence) && held == Some(1), "{said:?} {held:?}");
        let carried = |t: u64| moved_by([0.2 + 0.5 * (t as f32 / 1000.0).min(0.4), 1.3, -0.3]);
        let (said, held) = run(&carried, None);
        assert!(said.contains(&Resynced::Silence) && held.is_none(), "{said:?} {held:?}");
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
    #[test]
    fn camera_layout4_rejection_restores_a_previous_adjustment_without_a_wrist() {
        let wrist = moved_by([0., 1.3, -0.25]);
        let mut reckon = Reckon::default();
        reckon.open_fitted(&moved_by([0., 1.65, 0.]), &wrist, None, &Fit::SANDBOX);
        reckon.shift([0.025, 0., 0.], Some(PANEL_WIDTH_M * 1.1));
        assert_eq!(reckon.line_up_candidate(), Ok(None));
        let previous = reckon.adjustment();
        reckon.shift([0.11, 0., 0.], Some(PANEL_WIDTH_M * 1.2));
        assert_eq!(reckon.line_up_candidate(), Err(super::super::panels::LineUpResult::NotSavedOverLimit));
        reckon.restore_adjustment(previous);
        assert_eq!(reckon.adjustment(), previous);
    }

    #[test]
    fn camera_layout4_over_limit_is_distinct_from_no_wrist() {
        let at = moved_by;
        let wrist = at([0., 1.3, -0.25]);
        for mm in [99., 101., 110., 150.] {
            let mut reckon = Reckon::default();
            reckon.open_fitted(&at([0., 1.65, 0.]), &wrist, Some(&wrist), &Fit::SANDBOX);
            let previous = reckon.adjustment();
            reckon.drag_to([0.; 2], [mm / 1000. / reckon.unit(), 0.]);
            assert!(reckon.fit_now().is_some(), "a tracked wrist gives a candidate to validate on Done");
            assert_eq!(reckon.line_up_candidate().is_ok(), mm < 100., "{mm} mm");
            if mm > 100. {
                assert_eq!(reckon.line_up_candidate(), Err(super::super::panels::LineUpResult::NotSavedOverLimit));
                reckon.restore_adjustment(previous);
                assert_eq!(reckon.adjustment(), previous);
            }
        }
    }

}
