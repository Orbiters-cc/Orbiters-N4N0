//! **Reposition** (batch 1206, Enzo: "a 'Reposition' button that will briefly make a positioning pattern appear on the camera so orbiters N4N0
//! can easily determine the exact location and rotation of the vrchat camera UI to reposition it perfectly in under a second").
//!
//! One press measures where VRChat's camera panel is, instead of integrating guesses ([`super::camera_reckon`]): for well under a second our
//! own pattern (four markers, an inner green disc in a magenta ring, just outside the corners of where we believe the panel is) is shown in the
//! panel's plane, frozen in the room. Both eyes' pictures are then read from SteamVR's compositor, and each picture holds **two** things:
//!
//! - our markers, whose place in the room is exactly known (we put them there): they say how the eye stood when *that picture* was made. The
//!   eye pose read from SteamVR is the head's now, not the picture's (the picture is tens of milliseconds old, and a head turning 30°/s is half a
//!   degree off in that time: 4 mm at the panel). That timing is what made every absolute reading of the eye picture drift ([`super::camera_track`]'s
//!   rounds, batch 1201 G); the markers remove it, the picture measuring its own eye.
//! - VRChat's panel, found by its known layout ([`camera_track::find_in`]), whose pose is solved with the corrected eyes (both eyes: metric,
//!   its width measured too; one eye: at the width known).
//!
//! What is measured is therefore the panel against our markers in the same picture: the eye pose's error cancels, only the pixels' error is left.
//! Several pictures (about 30 ms apart) must agree before anything moves; then the tools ease onto the panel. Nothing reads VRChat's memory or
//! touches the game: SteamVR's compositor picture only.
//!
//! **N4N0's marks, the primary way** (batch 1206, Enzo: "the installed N4N0 asset on the avatar that will show those patterns to the camera ... so
//! then they display on the vrchat camera UI screen ... and we can use that as anchors"). An avatar whose N4N0 was uploaded with a Toolkit that
//! builds them has `N4N0/Capture/Marks`: set, its capture kit draws four round marks at known places of the camera's own picture (contracts'
//! `Docs/camera-marks.md`), which VRChat's panel shows on its screen. Found in the eye's picture, they are four points of a known rectangle on the
//! very surface whose pose is wanted: no outline or glyph of VRChat's to recognise ([`Method::Marks`]). Our markers still say how the eye stood
//! during a press; while the camera's Translate or QR code mode is on ([`Keeper`]) the marks stay up alone and the eye is the one SteamVR drew
//! that frame with, read only while the head is nearly still. An avatar without them: our markers and VRChat's outline ([`Method::Outline`]).

use super::camera_reckon::{then, undone};
use orbiters_core::contracts::marks;
use super::camera_track::{self, Found, Mirror, PANEL_SIZE};
use orbiters_openvr::Matrix34;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Whether a press of the Reposition button can measure today. It cannot: on Enzo's headset on 2026-12-05 every one of 14 presses ended
/// "nothing put (NotFound)" (session-1205's vr-test.log, 20:43-20:51Z): VRChat's panel is not found by its layout in the eye's picture while
/// the camera is held (its looks were rejected as "not a rigid plane", "rays miss each other by over 1 cm", "glyphs only 1"). The avatar-drawn
/// pattern (b1206/camera-patterns) is what makes it findable, and it needs the next N4N0 update on the avatar. Until that lands and says so,
/// the button is greyed and says that in one line, and lining up by hand is offered (batch 1206, the owner: no dead or always-failing button).
/// The sandbox's lab ([`lab_ask`]) still measures, to work on it.
/// b1207/camera-patterns-9: it can, from the marks N4N0 1.0.27 draws (Toolkit 0.5.13); this ships only with that update. An avatar whose N4N0
/// draws no marks shows "Update N4N0" ([`Shown::NoMarks`]) instead of a press that cannot work.
pub const MEASURES: bool = true;

/// The markers' middles, in the panel's units (410 across its picture, from its middle, y down): just outside the four corners of VRChat's
/// picture (205 x 115 there), clear of VRChat's row of buttons (which ends at x 150, y 158) and of the line under it. Our column steps aside
/// while they show (`vr.rs`).
pub const MARKERS: [[f32; 2]; 4] = [[-232.0, -142.0], [232.0, -142.0], [232.0, 142.0], [-232.0, 142.0]];
/// A marker's inner disc and its ring, in the panel's units (about 5 and 9 mm at VRChat's usual size).
pub const INNER_UNITS: f32 = 6.5;
pub const RING_UNITS: f32 = 12.0;
/// The pattern's part: the markers and nothing else (the rest is clear), in the panel's units.
pub const PATTERN_HALF: [f32; 2] = [248.0, 158.0];
/// The colours: none is bright or dark in every channel (VRChat's glyphs are found as white, its border as dark: the markers are neither, so they
/// cannot be taken for part of its panel), and the pair, green inside magenta, is found nowhere else.
pub const INNER_RGB: [u8; 3] = [60, 255, 140];
pub const RING_RGB: [u8; 3] = [255, 60, 235];

/// How long a press may measure at most, from the pattern's first frame asked: the person sees it for this long at the worst.
/// A debug build (the sandbox's) reads a pair in seconds rather than tens of milliseconds: it gets longer, as the heads kept to date its pictures.
pub const MEASURE_AT_MOST: Duration = Duration::from_millis(if cfg!(debug_assertions) { 15_000 } else { 900 });
const HEADS_KEPT_FOR: Duration = Duration::from_millis(if cfg!(debug_assertions) { 16_000 } else { 1_200 });
/// Pictures that must agree, and how closely.
pub const AGREEING: usize = 3;
pub const AGREE_M: f32 = 0.004;
pub const AGREE_DEG: f32 = 1.0;
/// How long a missed press's line stays.
pub const SAID_FOR: Duration = Duration::from_millis(2600);
/// How long "Repositioned" stays on the pill, the last part fading ([`FADE_FOR`], in [`FADE_STEPS`] steps).
pub const DONE_FOR: Duration = Duration::from_millis(2000);
pub const FADE_FOR: Duration = Duration::from_millis(400);
pub const FADE_STEPS: u8 = 5;
/// How long the tools ease onto the panel.
pub const EASE: Duration = Duration::from_millis(160);
/// How long the tools glide from where they waited onto the hand once a pickup is proven (Reposition on grab, b1209).
pub const GRAB_GLIDE: Duration = Duration::from_millis(180);
/// The markers must fit in the eye's picture with this share of it to spare, or the camera is not in view.
const IN_VIEW_MARGIN: f32 = 0.02;
/// The markers' fit, at the sharpness the gates were set on (1620 px eyes, 731 px per tangent), and the largest turn the eye may be off by.
const MARKER_RMS_PX: f32 = 1.6;
const EYE_OFF_AT_MOST_DEG: f32 = 6.0;
/// A quarter turn at 720 degrees/s. Beyond this interval identical corners cannot certify continuity.
const ORIENTATION_GAP: Duration = Duration::from_millis(125);
/// A lying camera's four corners take the way up the fifth mark told when they lie this close to where it saw the panel (repeated lying
/// measures agreed within ~0.5 mm and 0.1°, turn8).
const LYING_SAME_M: f32 = 0.005;
const LYING_SAME_DEG: f32 = 2.0;
/// How near the other marks' pose must put a mark left out of the fit for pulling it aside ([`measure_known`]): the marks stand 100-300 px
/// apart on the eyes' pictures, a panel turned over would put it there, and something drawn beside it pulled it 1.3 px (turn9).
/// A mark left out of a refit must still lie this near where the others put it, as a share of the panel's projected width (Astra round 8: a
/// fixed 4 px is 1.3 mm on the panel at arm's length and 8 mm at 1.5 m). turn9's press 2: its fifth 1.3 px off a panel 840 px wide (0.16 %).
const DROPPED_MARK_NEAR_OF_WIDTH: f32 = 0.005;
/// ...and never more than the fixed 4 px it was before round 8 (Astra's verify: 0.5 % is 8 px on a panel 1,600 px wide, wider than anything
/// measured): 1.5 px at 300 px wide, 4 px from 800 px.
const DROPPED_MARK_NEAR_PX: f32 = 4.0;
/// Kept poses a held vote is judged on must be this close together over its moments: a reach and return between two poses farther apart
/// is unseen (Astra's verify: 100 ms apart, a 12 mm excursion between them read nothing). Overlay turns come every 11-14 ms.
const POSES_DENSE: Duration = Duration::from_millis(25);
/// How far apart the moments a stalled turn left unseen are asked of SteamVR's pose history ([`Reposition::missing_moments`]): under
/// [`POSES_DENSE`] with room for a turn's own jitter.
const FILL_STEP: Duration = Duration::from_millis(10);
/// How far back SteamVR's pose history is asked for: Valve said in 2016 that SteamVR keeps about 100 ms of samples (Astra,
/// batch-1207/ASTRA-PICTURE-DATING.md); older moments stay unseen.
pub const HISTORY_REACH: Duration = Duration::from_millis(100);
/// A past pose must differ observably from the present, and match the original poll in both translation and rotation.
const HISTORY_MOVED_M: f32 = 0.008;
const HISTORY_MOVED_DEG: f32 = 2.0;
const HISTORY_NEAR_DEG: f32 = 0.5;
const HISTORY_NEAR_M: f32 = 0.002;
const HISTORY_TRUSTED_AFTER: u32 = 3;

#[derive(Clone, Copy, Debug, Default)]
struct HistoryTrust {
    agreed: u32,
    disagreed: u32,
}

impl HistoryTrust {
    fn trusted(&self) -> bool {
        self.agreed >= HISTORY_TRUSTED_AFTER
    }
}
/// A tracked hand this near the panel could be carrying it: a room placement waits until no such hand moved (Astra's verify, c).
const NEAR_HAND_M: f32 = 0.35;
/// When VRChat drew the panel a picture shows, against the controller poses we keep (turn11, 2026-12-07, six sweeps with the script's own
/// pose writes as truth: 51 to 125 ms before the moment the picture is dated to, about 30 ms apart sweep to sweep, tens of ms per picture;
/// `cp3-tools/lag_fast.py`, batch-1207/LAG-CP9.md). Measured in the sandbox only: the owner's Quest Pro over Virtual Desktop may differ. With
/// margin: from 130 ms before the dating to 10 ms after.
const DRAWN_EARLIEST_S: f32 = 0.130;
const DRAWN_LATEST_S: f32 = 0.010;
const HEAD_MOVED: &str = "the head moved over the picture's drawing window"; // i18n: not shown (diagnostics)
/// The hand a held vote is put in: as it was at the middle of the measured range (88 ms before the dating). The vote counts only while
/// every kept pose of its window keeps the panel within [`AGREE_M`] / [`AGREE_DEG`] of where this one puts it: whatever the true drawing
/// moment in the window, the vote is that near ([`Reposition::steadiness`]). A camera held still passes; a moving one is told to hold still.
const DRAWN_MID_S: f32 = 0.088;
/// Maximum variation in a controller pose matched to an undated picture.
const HAND_STILL_M: f32 = 0.005;
const HAND_STILL_DEG: f32 = 2.0;
/// How far the head of a picture may be from the nearest head we kept (its time is found by its head).
const HEAD_MATCH_DEG: f32 = 2.5;
/// How far back from the newest head kept a picture's head is looked for: a pair is read within a few frames of being drawn, so an older
/// head that happens to point the same way (a head turning back) is not taken for it.
const HEAD_MATCH_WITHIN: Duration = Duration::from_millis(if cfg!(debug_assertions) { 2_000 } else { 250 });
/// How far round each mark's expected place it is looked for, in units of VRChat's panel (the marks stand about 156 apart).
const MARK_SEARCH_UNITS: f32 = 75.0;

/// How VRChat's camera panel shows its picture: as wide as the panel's picture ([`camera_track::PANEL_SIZE`]) and slightly flatter than the 16:9
/// it renders. Triangulated from the marks' centres: turn8's lying presses gave 1.7930, 1.7933 and 1.7923 (Astra), and every one of turn9's
/// 66 looks with all five marks on both eyes, lying, held, passed and carried, fitted best at 1.793-1.795, at 0.08 px rms against 0.47 px at
/// 16:9 (cp3-tools/aspect9.py). The marks' places in the picture (contracts' CENTRES, the Toolkit's shader) are unchanged: this is only how
/// the picture is laid on the panel.
pub const DISPLAY_ASPECT: f32 = 1.793;
/// The camera's picture on VRChat's panel, in the panel's units ([`DISPLAY_ASPECT`]). Where N4N0's marks are on the panel follows.
pub const PICTURE_UNITS: [f32; 2] = [410.0, 410.0 / DISPLAY_ASPECT];

/// How many of N4N0's marks there are ([`marks::CENTRES`]): the four corners and a fifth on the left edge halfway down.
pub const MARKS: usize = marks::COUNT;
/// The mark on one side only: the panel turned upside down lays the corners on one another and puts none where this one is, so it alone tells
/// which way up the panel is (contracts' Docs/camera-marks.md, round 4).
pub const ODD_MARK: usize = 4;

/// N4N0's marks' middles on the panel, in its units (from its middle, y down).
pub fn mark_units() -> [[f32; 2]; MARKS] {
    marks::CENTRES.map(|[u, v]| [(u - 0.5) * PICTURE_UNITS[0], (v - 0.5) * PICTURE_UNITS[1]])
}
/// A mark's disc, in the panel's units.
pub const MARK_INNER_UNITS: f32 = marks::INNER * PICTURE_UNITS[1];
/// Whether a press also shows our markers round the copy when VRChat says the avatar has N4N0's marks: off unless the sandbox's lab says
/// otherwise. The eye is then SteamVR's of the picture's own frame (`FrameTiming`), the copy is not frozen, and nothing of ours shows over the
/// camera (batch 1207: a press or burst must cost nothing to the person handling the camera). Shown always while VRChat has not said.
pub static PRESS_MARKERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Our markers are up now (a press freezing the copy): what the panels draw.
pub static PATTERN_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The marks' fit, at the sharpness the gates were set on: a mark misread by a few pixels is a wrong pose.
const MARKS_RMS_PX: f32 = 2.0;
/// Where N4N0's marks say the panel is may be this far from where we believed it, at most: farther, a mark was taken for another.
const MARKS_OFF_AT_MOST_M: f32 = 0.15;
const MARKS_OFF_AT_MOST_DEG: f32 = 30.0;
/// The same when the fifth mark was not seen: the corners alone fit the panel upside down as well, and which way up it is comes from the way
/// up believed, which is trusted only for a small correction and only when the fifth mark told it since the camera last changed hands
/// ([`Known::way_up`]).
const MARKS_FEW_OFF_AT_MOST_M: f32 = 0.05;
const MARKS_FEW_OFF_AT_MOST_DEG: f32 = 10.0;
/// Which hand a measure's pictures say the panel rides ([`Rides`]): the panel moved this much in the room over them (or the hand this much)…
pub const HANDS_UNRESOLVED: &str = "waiting for persistent motion that distinguishes the holding hand"; // i18n: not shown (diagnostics)
/// Minimum travel before the pictures can contradict a stationary panel.
pub const RIDE_MOVED_M: f32 = 0.015;
pub const RIDE_MOVED_DEG: f32 = 5.0;
/// …and stayed within this of one pose in the hand's frame (or in the room's)…
pub const RIDE_RIGID_M: f32 = 0.008;
pub const RIDE_RIGID_DEG: f32 = 2.0;
/// …while in the other hand's frame it moved at least this much: two hands moving together both explain the panel, and a millimetre of
/// tracking must not hand it to the empty one (Astra 2026-12-06, round 3). Between the two: the pictures cannot tell.
pub const RIDE_LOOSE_M: f32 = 0.025;
pub const RIDE_LOOSE_DEG: f32 = 6.0;

// ---- small geometry --------------------------------------------------------------------------------------------------------------------------

type M3 = [[f32; 3]; 3];

fn col(m: &Matrix34, c: usize) -> [f32; 3] {
    [m.m[0][c], m.m[1][c], m.m[2][c]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn norm(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}
fn point(m: &Matrix34, p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| m.m[i][0] * p[0] + m.m[i][1] * p[1] + m.m[i][2] * p[2] + m.m[i][3])
}
fn rot(m: &Matrix34) -> M3 {
    std::array::from_fn(|i| [m.m[i][0], m.m[i][1], m.m[i][2]])
}
fn with_rot(r: M3, at: [f32; 3]) -> Matrix34 {
    Matrix34 { m: std::array::from_fn(|i| [r[i][0], r[i][1], r[i][2], at[i]]) }
}
fn mul3(a: M3, b: M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}
fn transpose(a: M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| a[j][i]))
}
/// The turn by `w` (axis times angle, radians).
fn exp(w: [f32; 3]) -> M3 {
    let angle = norm(w);
    if angle < 1e-9 {
        return [[1.0, -w[2], w[1]], [w[2], 1.0, -w[0]], [-w[1], w[0], 1.0]];
    }
    let k = w.map(|v| v / angle);
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    [
        [c + k[0] * k[0] * t, k[0] * k[1] * t - k[2] * s, k[0] * k[2] * t + k[1] * s],
        [k[1] * k[0] * t + k[2] * s, c + k[1] * k[1] * t, k[1] * k[2] * t - k[0] * s],
        [k[2] * k[0] * t - k[1] * s, k[2] * k[1] * t + k[0] * s, c + k[2] * k[2] * t],
    ]
}
/// The axis times angle of a turn (radians).
fn log(r: M3) -> [f32; 3] {
    let cos = ((r[0][0] + r[1][1] + r[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0);
    let angle = cos.acos();
    let v = [r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]];
    if angle < 1e-6 {
        return v.map(|x| x / 2.0);
    }
    let s = angle.sin();
    if s.abs() < 1e-5 {
        return [angle, 0.0, 0.0];
    }
    v.map(|x| x * angle / (2.0 * s))
}
/// Degrees between two frames' turns.
pub fn turned_deg(a: &Matrix34, b: &Matrix34) -> f32 {
    let r = mul3(transpose(rot(a)), rot(b));
    // The skew part is also nearly zero at a half turn. Keep the cosine's sign:
    // dividing the skew by sin(angle) to recover an axis is ill-conditioned here.
    let sin = 0.5 * norm([r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]]);
    let cos = 0.5 * (r[0][0] + r[1][1] + r[2][2] - 1.0);
    sin.atan2(cos).to_degrees()
}
/// Metres between two frames' places.
pub fn apart_m(a: &Matrix34, b: &Matrix34) -> f32 {
    norm(sub(col(a, 3), col(b, 3)))
}

/// `share` of the rigid move `delta` (0: none, 1: all of it): its place and its turn alike.
pub fn partial(delta: &Matrix34, share: f32) -> Matrix34 {
    let w = log(rot(delta)).map(|v| v * share);
    with_rot(exp(w), col(delta, 3).map(|v| v * share))
}

/// Where a panel moved from `before` to `after` is shown `left` (1 at the start, 0 at the end) of the way back: the ease after a reposition.
/// Taken in the panel's own frame, so a hand carrying it meanwhile carries the ease with it.
pub fn eased(after: &Matrix34, before_in_after: &Matrix34, left: f32) -> Matrix34 {
    then(after, &partial(before_in_after, left.clamp(0.0, 1.0)))
}

/// A place on a panel (its units, y down) in the room.
pub fn on_panel(frame: &Matrix34, unit: f32, at: [f32; 2]) -> [f32; 3] {
    point(frame, [at[0] * unit, -at[1] * unit, 0.0])
}

/// The markers in the room, for a pattern laid on `frame` at `unit` metres a unit.
pub fn markers_in_room(frame: &Matrix34, unit: f32) -> [[f32; 3]; 4] {
    MARKERS.map(|m| on_panel(frame, unit, m))
}

/// Where a point of the room is on an eye's picture (`size` its whole pixels), the eye at `eye`; None behind it.
pub fn project(eye: &Matrix34, mirror: &Mirror, size: [f32; 2], p: [f32; 3]) -> Option<[f32; 2]> {
    let v = point(&undone(eye), p);
    in_eye(v, mirror, size)
}

fn in_eye(v: [f32; 3], mirror: &Mirror, size: [f32; 2]) -> Option<[f32; 2]> {
    if v[2] > -1e-4 {
        return None;
    }
    let t = [v[0] / -v[2], -v[1] / -v[2]];
    Some([(t[0] - mirror.from[0]) / mirror.spans[0] * size[0], (t[1] - mirror.from[1]) / mirror.spans[1] * size[1]])
}

/// Pixels a tangent on this picture: what the gates scale by.
fn sharpness(mirror: &Mirror, size: [f32; 2]) -> f32 {
    size[0] / mirror.spans[0].abs().max(1e-6)
}
const GATES_AT_PX_PER_TANGENT: f32 = 1620.0 / 2.215;

// ---- the markers on a picture ----------------------------------------------------------------------------------------------------------------

fn inner_weight(p: &[u8]) -> f32 {
    let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
    if g >= 130 && g - r >= 80 && g - b >= 45 {
        ((g - r.max(b) - 30) as f32 / 90.0).clamp(0.25, 1.0)
    } else {
        0.0
    }
}

fn ring_like(p: &[u8]) -> bool {
    let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
    r >= 130 && b >= 100 && r - g >= 80 && b - g >= 55
}

/// How much of a pixel the darkest thing we lay over VRChat's camera leaves: the framing guide's matte, black at 132 of 255 (batch 1213). Blended
/// in the picture's own sRGB that is 48 %; blended in linear light it leaves more. The marks reader reads N4N0's colours at up to the gain that
/// undoes it ([`lit`]), so a mark under the matte, wholly or in part, is read as one in the clear: where the copy lies, and so the matte, is
/// what the reading is there to find out, so where the matte falls is never known to it.
pub const UNDER_MATTE_LEFT: f32 = (255.0 - 132.0) / 255.0;

/// `p` at the gain that undoes our matte ([`UNDER_MATTE_LEFT`]); the colour tests below hold on it when they hold on `p`, since each asks
/// a channel, or a channel's lead over another, to reach a floor.
fn lit(p: &[u8]) -> (i32, i32, i32) {
    let g = 1.0 / UNDER_MATTE_LEFT;
    ((p[0] as f32 * g) as i32, (p[1] as f32 * g) as i32, (p[2] as f32 * g) as i32)
}

/// N4N0's marks: a magenta disc in a green ring (contracts' `marks`), seen through VRChat's camera, its screen and the world's post-processing
/// twice: looser than for our own markers, which the compositor lays as they are. Read as it is, or else as it would be without our matte over it.
fn magenta_weight(p: &[u8]) -> f32 {
    let plain = magenta_at((p[0] as i32, p[1] as i32, p[2] as i32));
    if plain > 0.0 { plain } else { magenta_at(lit(p)) }
}

fn magenta_at((r, g, b): (i32, i32, i32)) -> f32 {
    if r >= 100 && b >= 80 && r - g >= 55 && b - g >= 35 {
        ((r.min(b) - g - 20) as f32 / 90.0).clamp(0.25, 1.0)
    } else {
        0.0
    }
}

/// N4N0's disc colour only at the gain that undoes our matte ([`lit`]), not as it is.
fn magenta_only_lit(p: &[u8]) -> bool {
    magenta_at((p[0] as i32, p[1] as i32, p[2] as i32)) == 0.0 && magenta_at(lit(p)) > 0.0
}

fn green_like(p: &[u8]) -> bool {
    green_at((p[0] as i32, p[1] as i32, p[2] as i32))
}

fn green_at((r, g, b): (i32, i32, i32)) -> bool {
    g >= 100 && g - r >= 55 && g - b >= 25
}

/// A pixel of our framing guide's that may lie across one of N4N0's marks ([`markers_within`]): its line's and corners' white (bright, no
/// colour), or its halo's black over the matte (dark). Never the marks' colours, never VRChat's picture round a mark, which is the green ring.
fn guide_like(p: &[u8]) -> bool {
    let (hi, lo) = (p[0].max(p[1]).max(p[2]) as i32, p[0].min(p[1]).min(p[2]) as i32);
    (lo >= 150 && hi - lo <= 70) || hi <= 60
}

/// Which marks a search is for: ours (a green disc in a magenta ring, laid by the compositor beside the panel) or N4N0's (the inverse, in the
/// camera's picture on the panel's screen).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ours,
    N4n0,
    /// N4N0's marks with our framing guide shown on the copy (batch 1213): its matte and lines may lie over them wherever the copy is.
    N4n0UnderGuide,
}

impl Kind {
    fn inner(self, p: &[u8]) -> f32 {
        match self {
            Kind::Ours => inner_weight(p),
            Kind::N4n0 => magenta_at((p[0] as i32, p[1] as i32, p[2] as i32)),
            // Every pixel of the disc alike: a weight by its colour would favour the part brightened back from under our matte.
            Kind::N4n0UnderGuide => if magenta_weight(p) > 0.0 { 1.0 } else { 0.0 },
        }
    }
    fn ring(self, p: &[u8]) -> bool {
        match self {
            Kind::Ours => ring_like(p),
            Kind::N4n0 => green_like(p),
            Kind::N4n0UnderGuide => green_like(p) || green_at(lit(p)),
        }
    }
}

/// One marker found: its middle (sub-pixel, in the whole eye's pixels) and its inner disc's radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub at: [f32; 2],
    pub radius_px: f32,
    /// Seen only at the gain that undoes our framing guide's matte (N4N0's marks wholly under it), never as it is.
    pub dim: bool,
}

/// The marker nearest `predicted` within `search` pixels of it, on a picture part (`rgba`, `width` x `height`, at `from` in the whole eye).
/// `radius_px`: how large its inner disc should be there (it may be from a third to three times that: a turned panel, a guessed distance).
pub fn find_marker(rgba: &[u8], width: usize, height: usize, from: [f32; 2], predicted: [f32; 2], search: f32, radius_px: f32) -> Option<Marker> {
    find_marker_of(Kind::Ours, rgba, width, height, from, predicted, search, radius_px)
}

/// [`find_marker`] for either kind of mark. A blob whose middle is not in it (a ring of the disc's colour round something else: the other kind's
/// ring) is none.
#[allow(clippy::too_many_arguments)]
pub fn find_marker_of(kind: Kind, rgba: &[u8], width: usize, height: usize, from: [f32; 2], predicted: [f32; 2], search: f32, radius_px: f32) -> Option<Marker> {
    let off = |m: &Marker| (m.at[0] - predicted[0]).hypot(m.at[1] - predicted[1]);
    // A mark seen as it is before one seen only at our matte's gain undone.
    markers_within(kind, rgba, width, height, from, predicted, search, radius_px).into_iter().min_by(|a, b| a.dim.cmp(&b.dim).then(off(a).total_cmp(&off(b))))
}

/// Every whole marker of `kind` within `search` pixels (each way) of `predicted`, on a picture part, its disc about `radius_px` across (from a
/// third to three times as large).
#[allow(clippy::too_many_arguments)]
fn markers_within(kind: Kind, rgba: &[u8], width: usize, height: usize, from: [f32; 2], predicted: [f32; 2], search: f32, radius_px: f32) -> Vec<Marker> {
    let (cx, cy) = (predicted[0] - from[0], predicted[1] - from[1]);
    let x0 = (cx - search).floor().max(0.0) as usize;
    let y0 = (cy - search).floor().max(0.0) as usize;
    let x1 = ((cx + search).ceil().max(0.0) as usize).min(width);
    let y1 = ((cy + search).ceil().max(0.0) as usize).min(height);
    if x1 <= x0 + 2 || y1 <= y0 + 2 {
        return Vec::new();
    }
    let (w, h) = (x1 - x0, y1 - y0);
    let px = |x: usize, y: usize| &rgba[(y * width + x) * 4..(y * width + x) * 4 + 4];
    // One byte per pixel even on a whole Quest eye. We need the fractional
    // colour weight only when summing a candidate disc, never for the background.
    // 1: the inner colour. For N4N0's marks: 5, their disc's colour only at the gain that undoes our matte ([`lit`]); 3, a pixel of our framing
    // guide's (`guide_like`) that a disc may be crossed by. Visited: 2, 6 and 4.
    let mut mask = vec![0u8; w * h];
    for (y, row) in mask.chunks_exact_mut(w).enumerate() {
        let start = ((y0 + y) * width + x0) * 4;
        for (cell, pixel) in row.iter_mut().zip(rgba[start..start + w * 4].chunks_exact(4)) {
            *cell = if kind.inner(pixel) > 0.0 {
                if kind == Kind::N4n0UnderGuide && magenta_only_lit(pixel) { 5 } else { 1 }
            } else if kind == Kind::N4n0UnderGuide && guide_like(pixel) {
                3
            } else {
                0
            };
        }
    }
    let mut found = Vec::new();
    let expected_area = std::f32::consts::PI * radius_px.max(1.5).powi(2);
    // N4N0's marks may have a line of ours across them (the framing guide's edge or corner, batch 1213: a pixel or three of white and its
    // dark halo, where the copy happens to lie). The disc goes on across at most this many of the guide's pixels, never across anything else.
    let gap = (radius_px * 0.6).round().clamp(2.0, 4.0) as u8;
    let mut stack: Vec<(usize, u8)> = Vec::new();
    let mut blob = Vec::new();
    for start in 0..w * h {
        if mask[start] != 1 && mask[start] != 5 {
            continue;
        }
        // One blob of the inner colour: what is seen as it is, and apart, what only our matte's gain undone shows.
        let (mut sum, mut sx, mut sy, mut area, mut cut, mut crossed) = (0f32, 0f32, 0f32, 0usize, false, false);
        let (mut dim_sum, mut dim_sx, mut dim_sy, mut dim_area, mut dim_cut) = (0f32, 0f32, 0f32, 0usize, false);
        let mut dim_blob = Vec::new();
        stack.clear();
        stack.push((start, 0));
        mask[start] += 1;
        blob.clear();
        while let Some((i, across)) = stack.pop() {
            let (x, y) = (i % w, i / w);
            if mask[i] == 2 || mask[i] == 6 {
                let k = kind.inner(px(x0 + x, y0 + y));
                let edge = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
                if mask[i] == 2 {
                    (sum, sx, sy, area, cut) = (sum + k, sx + k * (x as f32 + 0.5), sy + k * (y as f32 + 0.5), area + 1, cut || edge);
                    blob.push(i);
                } else {
                    (dim_sum, dim_sx, dim_sy, dim_area, dim_cut) =
                        (dim_sum + k, dim_sx + k * (x as f32 + 0.5), dim_sy + k * (y as f32 + 0.5), dim_area + 1, dim_cut || edge);
                    dim_blob.push(i);
                }
            }
            let mut visit = |j: usize| match mask[j] {
                1 | 5 => {
                    mask[j] += 1;
                    stack.push((j, 0));
                }
                3 if across < gap => {
                    mask[j] = 4;
                    crossed = true;
                    stack.push((j, across + 1));
                }
                _ => {}
            };
            if x > 0 { visit(i - 1); }
            if x + 1 < w { visit(i + 1); }
            if y > 0 { visit(i - w); }
            if y + 1 < h { visit(i + w); }
        }
        // The part seen only with the matte's gain undone is the disc's (the matte's edge across it). A blob seen only so is `dim`: the
        // picture's own dark colours may make one, so a mark seen as it is goes before it.
        let dim = area == 0;
        (sum, sx, sy, area, cut) = (sum + dim_sum, sx + dim_sx, sy + dim_sy, area + dim_area, cut || dim_cut);
        blob.append(&mut dim_blob);
        if crossed && !blob.is_empty() {
            // A line of ours across the disc took a strip out of it: its middle would be off by the strip. The guide's pixels between two of
            // the disc's along a row or a column, at most `gap` apart, are the disc's own inside.
            let (bx0, bx1) = blob.iter().fold((w, 0), |(a, b), i| (a.min(i % w), b.max(i % w)));
            let (by0, by1) = blob.iter().fold((h, 0), |(a, b), i| (a.min(i / w), b.max(i / w)));
            let (bw, bh) = (bx1 - bx0 + 1, by1 - by0 + 1);
            let mut own = vec![false; bw * bh];
            for i in &blob {
                own[(i / w - by0) * bw + (i % w - bx0)] = true;
            }
            let guide_at = |j: usize| matches!(mask[(by0 + j / bw) * w + bx0 + j % bw], 3 | 4);
            let mut filled = vec![false; bw * bh];
            for (along, across, step) in [(bw, bh, (1usize, bw)), (bh, bw, (bw, 1usize))] {
                for line in 0..across {
                    let mut last: Option<usize> = None;
                    for t in 0..along {
                        let j = line * step.1 + t * step.0;
                        if own[j] {
                            if let Some(l) = last.filter(|l| t - l > 1 && t - l <= gap as usize + 1) {
                                if (l + 1..t).all(|u| guide_at(line * step.1 + u * step.0)) {
                                    for u in l + 1..t {
                                        filled[line * step.1 + u * step.0] = true;
                                    }
                                }
                            }
                            last = Some(t);
                        }
                    }
                }
            }
            for (j, _) in filled.iter().enumerate().filter(|(_, f)| **f) {
                let (x, y) = (bx0 + j % bw, by0 + j / bw);
                sum += 1.0;
                sx += x as f32 + 0.5;
                sy += y as f32 + 0.5;
                area += 1;
            }
        }
        let a = area as f32;
        if a < (expected_area * 0.08).max(3.0) || a > expected_area * 9.0 {
            continue;
        }
        // Cut by the search's edge (or the picture's): its middle is off the mark's by the part cut away, and a panel measured by it is
        // turned by degrees (the sandbox, 2026-12-06: drifts of 4 to 5 cm put the tools 1 to 2.5 degrees off). None here: the others found
        // say where it is, and it is looked for again round there.
        if cut {
            continue;
        }
        let middle = [sx / sum, sy / sum];
        // Its middle in it (or on a line of ours across it).
        if matches!(mask[(middle[1] as usize).min(h - 1) * w + (middle[0] as usize).min(w - 1)], 0 | 3) || sum <= 0.0 {
            continue;
        }
        let r = (a / std::f32::consts::PI).sqrt();
        // Its ring: walking out of the disc each of 16 ways, the ring's colour must come within about the ring's width.
        let mut ringed = 0;
        for k in 0..16 {
            let (s, c) = (k as f32 * std::f32::consts::PI / 8.0).sin_cos();
            let mut t = 0.0;
            // Through the disc, and a line of ours across it (the guide's pixels this blob went across).
            while t < r * 3.0 {
                let (x, y) = (middle[0] + c * t, middle[1] + s * t);
                if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 || !matches!(mask[y as usize * w + x as usize], 1 | 2 | 4 | 5 | 6) {
                    break;
                }
                t += 0.5;
            }
            let reach = (r * 1.3).max(3.0);
            let mut u = t;
            while u <= t + reach {
                let (x, y) = (x0 as f32 + middle[0] + c * u, y0 as f32 + middle[1] + s * u);
                if x >= 0.0 && y >= 0.0 && (x as usize) < width && (y as usize) < height && kind.ring(px(x as usize, y as usize)) {
                    ringed += 1;
                    break;
                }
                u += 0.5;
            }
        }
        if ringed < 11 {
            continue;
        }
        let at = [x0 as f32 + middle[0] + from[0], y0 as f32 + middle[1] + from[1]];
        found.push(Marker { at, radius_px: r, dim });
    }
    found
}

/// Where the panel roughly is when N4N0's marks are nowhere near where it was believed (the copy far off: an opening's error, a take VRChat
/// decided otherwise): every mark on the picture part, the four that make a parallelogram lying as the believed panel's marks do (top and side
/// within 60° on the picture, never mirrored, a fifth to five times as large, foreshortened up to threefold), and the panel at their middle, as
/// far as their spread says, turned on the picture as they are. The marks are then looked for round there and measured as usual.
pub fn coarse_by_marks(part: Part, mirror: &Mirror, eye: &Matrix34, believed: (Matrix34, f32)) -> Option<Matrix34> {
    coarse_search(part, mirror, eye, believed).frame
}

/// What [`coarse_by_marks`] found: the panel roughly, how many mark-like discs the picture part showed, and whether one of the four marks was
/// missing (put where the other three close the parallelogram).
#[derive(Clone, Copy, Debug, Default)]
pub struct Coarse {
    pub frame: Option<Matrix34>,
    pub candidates: usize,
    pub three: bool,
    /// Three corners plus a fourth, asymmetric disc identify exactly one search seed.
    pub edge_seed: bool,
}

/// A grab can rotate the actual panel far from the copy. The asymmetric
/// convex pattern has five cyclic assignments when complete. With four
/// discs also try each missing mark, including the fifth: four corners alone
/// can never certify an orientation. The result only seeds a stereo reread.
fn grab_pattern(discs: &[Marker], mirror: &Mirror, eye: &Matrix34, size: [f32; 2], unit: f32) -> Option<Matrix34> {
    let n = discs.len();
    if !(4..=MARKS).contains(&n) { return None; }
    let middle: [f32; 2] = std::array::from_fn(|j| discs.iter().map(|d| d.at[j]).sum::<f32>() / n as f32);
    let angle = |d: &Marker| (d.at[1] - middle[1]).atan2(d.at[0] - middle[0]);
    let mut ordered = discs.to_vec();
    ordered.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
    let layout = mark_units();
    let mut found = None;
    for missing in 0..=MARKS {
        if (n == MARKS) != (missing == MARKS) { continue; }
        let labels: Vec<_> = (0..MARKS).filter(|i| *i != missing).collect();
        for start in 0..n {
            let pairs: Vec<_> = labels.iter().enumerate().map(|(i, label)| {
                let at = ordered[(start + i) % n].at;
                (layout[*label], mirror.tangent(at[0] / size[0], at[1] / size[1]))
            }).collect();
            let Some(h) = camera_track::fit(&pairs) else { continue };
            let Ok((local, _)) = camera_track::rigid_plane(h, width_m(unit)) else { continue };
            let pose = then(eye, &local);
            let fits = labels.iter().enumerate().all(|(i, label)| {
                let disc = ordered[(start + i) % n];
                project(eye, mirror, size, on_panel(&pose, unit, layout[*label])).is_some_and(|q|
                    (q[0] - disc.at[0]).hypot(q[1] - disc.at[1]) <= (disc.radius_px * 0.5).max(1.0))
            });
            if fits {
                if missing == ODD_MARK || found.is_some() { return None; }
                found = Some(pose);
            }
        }
    }
    found
}

/// Mark-like discs kept for the whole-picture search at most: the likeliest by their size against the believed marks' (a busy world shows more).
const COARSE_CANDIDATES_AT_MOST: usize = 24;

/// [`coarse_by_marks`], with what it saw. Four marks closing a parallelogram first; else three of them (a hand holding the camera covers one in
/// the nominal case, round 3), the fourth where they say it is: `three` then, and only roughly (12-14 cm off on the sandbox's pictures, the
/// corners they are ambiguous), so the reader does not measure from it.
pub fn coarse_search(part: Part, mirror: &Mirror, eye: &Matrix34, believed: (Matrix34, f32)) -> Coarse {
    search_discs(part, mirror, eye, believed, false)
}

fn search_discs(part: Part, mirror: &Mirror, eye: &Matrix34, believed: (Matrix34, f32), grabbing: bool) -> Coarse {
    let (frame, unit) = believed;
    let kind = part.marks_kind();
    let Part { rgba, width, height, from, size, .. } = part;
    let Some((all_q, radius, _)) = marks_predicted(eye, mirror, size, &frame, unit) else { return Coarse::default() };
    // The four corners (the fifth mark is found round where they put the panel, then measured with them).
    let q = corners(&all_q);
    let centre = [from[0] + width as f32 / 2.0, from[1] + height as f32 / 2.0];
    let mut all = markers_within(kind, rgba, width, height, from, centre, width.max(height) as f32, radius);
    // Four marks seen as they are leave out what only our matte's gain undone shows (the picture's own dark colours among it).
    if all.iter().filter(|m| !m.dim).count() >= 4 {
        all.retain(|m| !m.dim);
    }
    let candidates = all.len();
    if grabbing {
        if let Some(frame) = grab_pattern(&all, mirror, eye, size, unit) {
            let missing = candidates == MARKS - 1;
            return Coarse { frame: Some(frame), candidates, three: missing, edge_seed: missing };
        }
    }
    if all.len() < 3 {
        return Coarse { candidates, ..Default::default() };
    }
    if all.len() > COARSE_CANDIDATES_AT_MOST {
        all.sort_by(|a, b| (a.radius_px / radius).ln().abs().total_cmp(&(b.radius_px / radius).ln().abs()));
        all.truncate(COARSE_CANDIDATES_AT_MOST);
    }
    // The believed top (mark 0 to 1) and side (mark 0 to 3) on the picture.
    let (top, side) = ([q[1][0] - q[0][0], q[1][1] - q[0][1]], [q[3][0] - q[0][0], q[3][1] - q[0][1]]);
    let (top_len, side_len) = (top[0].hypot(top[1]), side[0].hypot(side[1]));
    if top_len < 1.0 || side_len < 1.0 {
        return Coarse { candidates, ..Default::default() };
    }
    let cross = |u: [f32; 2], v: [f32; 2]| u[0] * v[1] - u[1] * v[0];
    let cos = |u: [f32; 2], v: [f32; 2]| (u[0] * v[0] + u[1] * v[1]) / (u[0].hypot(u[1]) * v[0].hypot(v[1])).max(1e-6);
    // A quadrilateral missing a mark is taken only when no four close one, the likeliest of them first (as shaped as the believed one).
    const MISSING: f32 = 0.3;
    let mut best: Option<(f32, [[f32; 2]; 4], bool)> = None;
    let mut edge_quad = None;
    let mut edge_matches = 0;
    let layout = marks::CENTRES;
    let u = (layout[ODD_MARK][0] - layout[0][0]) / (layout[1][0] - layout[0][0]);
    let v = (layout[ODD_MARK][1] - layout[0][1]) / (layout[3][1] - layout[0][1]);
    let n = all.len();
    for i in 0..n {
        for j in 0..n {
            for k in 0..n {
                if i == j || j == k || i == k {
                    continue;
                }
                // Three marks in turn round the panel (corners 0 to 3: top left, top right, bottom right, bottom left), the one before them
                // missing: it closes the parallelogram (corners opposite each other add up to the same).
                for missing in 0..4 {
                    let p = [(missing + 1) % 4, (missing + 2) % 4, (missing + 3) % 4];
                    let mut c = [[0f32; 2]; 4];
                    (c[p[0]], c[p[1]], c[p[2]]) = (all[i].at, all[j].at, all[k].at);
                    c[missing] = [c[p[0]][0] + c[p[2]][0] - c[p[1]][0], c[p[0]][1] + c[p[2]][1] - c[p[1]][1]];
                    // A top within 60 degrees of the believed one, a fifth to five times as long.
                    let ab = [c[1][0] - c[0][0], c[1][1] - c[0][1]];
                    let ab_len = ab[0].hypot(ab[1]);
                    if cos(ab, top) < 0.5 || ab_len < 0.2 * top_len || ab_len > 5.0 * top_len {
                        continue;
                    }
                    // A side within 60 degrees of the believed one, as long against the top as believed up to threefold either way (a panel
                    // seen from aside is foreshortened), never mirrored.
                    let ad = [c[3][0] - c[0][0], c[3][1] - c[0][1]];
                    let ad_len = ad[0].hypot(ad[1]);
                    let ratio = (ad_len / ab_len) / (side_len / top_len);
                    if cos(ad, side) < 0.5 || !(0.33..=3.0).contains(&ratio) || cross(ab, ad) * cross(top, side) <= 0.0 {
                        continue;
                    }
                    // The fourth found where they close the parallelogram (a panel at arm's length is nearly one on the picture), or missing.
                    let want = c[missing];
                    let near = (0..n).filter(|m| ![i, j, k].contains(m)).map(|m| (all[m].at, (all[m].at[0] - want[0]).hypot(all[m].at[1] - want[1]))).min_by(|x, y| x.1.total_cmp(&y.1));
                    let short = ab_len.min(ad_len);
                    let (error, three) = match near {
                        Some((at, off)) if off <= 0.25 * short => {
                            c[missing] = at;
                            (off / short, false)
                        }
                        _ => (MISSING + 0.1 * ratio.ln().abs() + 0.1 * (2.0 - cos(ab, top) - cos(ad, side)), true),
                    };
                    // With a corner covered there are still four real discs. Check the
                    // remaining disc at the asymmetric edge, without inventing a vote for
                    // the missing corner. Two plausible labelings are never a seed.
                    if let Some((edge, _)) = near.filter(|_| three && n == 4) {
                        let predicted: [f32; 2] = std::array::from_fn(|axis| c[0][axis] + u * ab[axis] + v * ad[axis]);
                        if (edge[0] - predicted[0]).hypot(edge[1] - predicted[1]) <= 0.18 * short {
                            edge_matches += 1;
                            edge_quad = Some(c);
                        }
                    }
                    if best.as_ref().is_none_or(|(e, ..)| error < *e) {
                        best = Some((error, c, three));
                    }
                }
            }
        }
    }
    let Some((_, quad, three)) = best else { return Coarse { candidates, ..Default::default() } };
    let edge_seed = three && edge_matches == 1;
    let quad = if edge_seed { edge_quad.unwrap_or(quad) } else { quad };
    Coarse { frame: coarse_from_quad(quad, q, size, mirror, eye, frame, unit), candidates, three, edge_seed }
}

/// The four corner marks of a prediction (marks 0 to 3).
fn corners(q: &[[f32; 2]; MARKS]) -> [[f32; 2]; 4] {
    [q[0], q[1], q[2], q[3]]
}

/// The panel where the marks' quadrilateral `quad` (corners in the marks' order) says it is, from the believed panel `frame` whose corner marks
/// would show at `q`.
fn coarse_from_quad(quad: [[f32; 2]; 4], q: [[f32; 2]; 4], size: [f32; 2], mirror: &Mirror, eye: &Matrix34, frame: Matrix34, unit: f32) -> Option<Matrix34> {
    // At the marks' middle, as far as makes the believed panel's marks spread there as much as these.
    let middle = [quad.iter().map(|p| p[0]).sum::<f32>() / 4.0, quad.iter().map(|p| p[1]).sum::<f32>() / 4.0];
    let spread = |p: &[[f32; 2]; 4]| (0..4).map(|k| (p[(k + 1) % 4][0] - p[k][0]).hypot(p[(k + 1) % 4][1] - p[k][1])).sum::<f32>();
    let t = mirror.tangent(middle[0] / size[0], middle[1] / size[1]);
    let ray = [t[0], -t[1], -1.0].map(|v| v / norm([t[0], -t[1], -1.0]));
    let eye_at = col(eye, 3);
    let dir: [f32; 3] = std::array::from_fn(|i| dot(rot(eye)[i], ray));
    let far = norm(sub(col(&frame, 3), eye_at)).max(0.1);
    // Turned on the picture as the marks are against the believed panel's (top and bottom edges): about the ray through their middle (a
    // turn on the picture, its y down, is a turn about the eye's forward).
    let edge_turn = |a: [[f32; 2]; 2], b: [[f32; 2]; 2]| {
        let (u, v) = ([a[1][0] - a[0][0], a[1][1] - a[0][1]], [b[1][0] - b[0][0], b[1][1] - b[0][1]]);
        [u[0] * v[0] + u[1] * v[1], u[0] * v[1] - u[1] * v[0]]
    };
    let (top, bottom) = (edge_turn([q[0], q[1]], [quad[0], quad[1]]), edge_turn([q[3], q[2]], [quad[3], quad[2]]));
    let turn = (top[1] + bottom[1]).atan2(top[0] + bottom[0]);
    let frame = with_rot(mul3(exp(dir.map(|v| v * turn)), rot(&frame)), col(&frame, 3));
    let at_far = |d: f32| {
        let mut f = frame;
        for i in 0..3 {
            f.m[i][3] = eye_at[i] + dir[i] * d;
        }
        f
    };
    let seen = spread(&corners(&marks_predicted(eye, mirror, size, &at_far(far), unit)?.0));
    let found = spread(&quad);
    if found < 1.0 {
        return None;
    }
    Some(at_far(far * seen / found))
}

// ---- one picture's eye, measured by the markers ----------------------------------------------------------------------------------------------

/// One eye's picture as read: what it covers, the eye's pose as SteamVR said it when it was read (the head's now), the markers found on it (in
/// [`MARKERS`]' order) and VRChat's panel if found.
#[derive(Clone, Copy, Debug)]
pub struct EyeShot {
    pub size: [f32; 2],
    pub mirror: Mirror,
    pub eye: Matrix34,
    pub markers: [Option<[f32; 2]>; 4],
    pub panel: Option<Found>,
    /// N4N0's marks on the panel's screen, in [`marks::CENTRES`]' order, when they were looked for.
    pub marks: [Option<[f32; 2]>; MARKS],
    /// The compositor frame the picture is of, when its pair was read within that one frame (`EyeReader::read_pair`): the two eyes measure
    /// together only when both are of the same frame.
    pub frame: Option<u32>,
}

/// What a reader knows besides the pictures (round 4, Astra's review of round 3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Known {
    /// An actual metric width is available from a joint fit since the camera opened: one eye may then measure its place at that width (at a width 5 %
    /// off, one eye puts the panel 22 mm too far at arm's length).
    pub width: bool,
    /// The fifth mark oriented this continuously tracked grip or recently oriented this lying panel. The dated corner pose must agree.
    pub way_up: bool,
}

/// How a measure found VRChat's panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Method {
    /// N4N0's marks on its screen (the avatar's).
    Marks,
    /// Its outline and glyphs (`camera_track`), with no help from the avatar.
    #[default]
    Outline,
}

/// The eye as it stood when its picture was made: the turn of `eye` that lays the known markers (room) where the picture has them. A turn
/// only: in the tens of milliseconds a picture is old the head turns by degrees but moves by millimetres, and with the markers in the panel's
/// plane a small move of the eye is the same as a small turn for everything there. With the markers' fit (pixels) and the turn (degrees).
pub fn corrected_eye(shot: &EyeShot, markers: &[[f32; 3]]) -> Result<(Matrix34, f32, f32), &'static str> {
    let back = undone(&shot.eye);
    let pairs: Vec<([f32; 3], [f32; 2])> = markers.iter().zip(&shot.markers).filter_map(|(p, seen)| seen.map(|s| (point(&back, *p), s))).collect();
    if pairs.len() < 3 {
        return Err("fewer than three of our markers on this eye's picture"); // i18n: not shown (diagnostics)
    }
    let residual = |w: [f32; 3]| -> Option<Vec<f32>> {
        let r = exp(w);
        let mut out = Vec::with_capacity(pairs.len() * 2);
        for (v, seen) in &pairs {
            let v: [f32; 3] = std::array::from_fn(|i| dot(r[i], *v));
            let q = in_eye(v, &shot.mirror, shot.size)?;
            out.push(q[0] - seen[0]);
            out.push(q[1] - seen[1]);
        }
        Some(out)
    };
    let mut w = [0f32; 3];
    for _ in 0..8 {
        let r0 = residual(w).ok_or("a marker falls behind the eye")?; // i18n: not shown (diagnostics)
        let mut jt = [[0f32; 3]; 3];
        let mut jr = [0f32; 3];
        let mut columns: [Vec<f32>; 3] = Default::default();
        for (k, column) in columns.iter_mut().enumerate() {
            let mut d = w;
            d[k] += 1e-4;
            *column = residual(d).ok_or("a marker falls behind the eye")?.iter().zip(&r0).map(|(a, b)| (a - b) / 1e-4).collect(); // i18n: not shown (diagnostics)
        }
        for i in 0..3 {
            for j in 0..3 {
                jt[i][j] = columns[i].iter().zip(&columns[j]).map(|(a, b)| a * b).sum();
            }
            jr[i] = -columns[i].iter().zip(&r0).map(|(a, b)| a * b).sum::<f32>();
        }
        let step = solve3(jt, jr).ok_or("the markers do not fix the eye's turn")?; // i18n: not shown (diagnostics)
        w = std::array::from_fn(|i| w[i] + step[i]);
        if norm(step) < 1e-7 {
            break;
        }
    }
    let r = residual(w).ok_or("a marker falls behind the eye")?; // i18n: not shown (diagnostics)
    let rms = (r.iter().map(|v| v * v).sum::<f32>() / pairs.len() as f32).sqrt();
    // v_seen = R v: the eye as it stood is the eye read turned by R's inverse.
    let corrected = with_rot(mul3(rot(&shot.eye), transpose(exp(w))), col(&shot.eye, 3));
    Ok((corrected, rms, norm(w).to_degrees()))
}

fn solve3(a: M3, b: [f32; 3]) -> Option<[f32; 3]> {
    let det = |m: M3| m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let d = det(a);
    if d.abs() < 1e-12 {
        return None;
    }
    Some(std::array::from_fn(|k| {
        let mut m = a;
        for i in 0..3 {
            m[i][k] = b[i];
        }
        det(m) / d
    }))
}

/// One picture pair's measure of VRChat's panel, in the room.
#[derive(Clone, Copy, Debug)]
pub struct Measured {
    pub frame: Matrix34,
    pub unit: f32,
    /// The head as it stood when the picture was made (its time is found from it).
    pub head: Matrix34,
    pub stereo: bool,
    /// Radial pixel RMS of the fitted avatar marks, or of the overlay eye correction for an outline.
    pub marker_rms_px: f32,
    pub eye_off_deg: f32,
    pub method: Method,
    /// SteamVR's clock time of the compositor frame the pictures are of (`FrameTiming::system_time_s`), and its index, when SteamVR said: the
    /// picture's moment, by which the holding hand is found as it was then ([`Reposition::turn`] keeps the two clocks' offset).
    pub frame_time_s: Option<f64>,
    /// Where the optical solve got its eyes, and the interval in which the pictures were read.
    exposure: Option<(Eyes, Instant, Instant)>,
    pub frame_index: Option<u32>,
    /// The camera's holding as it was when the look was asked for ([`Reposition::generation`]): a picture asked for before the camera changed
    /// hands is never taken after (Astra 2026-12-06, round 3: three such, queued, put the panel back where the hand had carried it from).
    pub generation: u32,
    /// N4N0's fifth mark was among those it was measured by: its way up was told by the pictures, not believed.
    pub odd: bool,
}

/// VRChat's panel from one picture pair: each eye corrected by our markers, then the panel solved with both eyes (its width too) or with the
/// left alone at `width_m`. `eye_to_head`: SteamVR's for each eye.
pub fn measure(left: &EyeShot, right: Option<&EyeShot>, markers: &[[f32; 3]], eye_to_head: [Matrix34; 2], width_m: f32) -> Result<Measured, &'static str> {
    measure_with(left, right, Some(markers), eye_to_head, width_m, None)
}

/// [`measure_known`] knowing nothing besides the pictures: no width measured, no way up told.
pub fn measure_with(
    left: &EyeShot,
    right: Option<&EyeShot>,
    markers: Option<&[[f32; 3]]>,
    eye_to_head: [Matrix34; 2],
    width_m: f32,
    believed: Option<(Matrix34, f32)>,
) -> Result<Measured, &'static str> {
    measure_known(left, right, markers, eye_to_head, width_m, believed, Known::default())
}

/// [`measure`], with N4N0's marks first where they were looked for (`believed`: where we believe the panel is and its unit), and our markers
/// optional: without them (the marks kept up alone) each eye is taken as the shot has it, the one SteamVR drew that frame with. `known`: what
/// is known besides the pictures ([`Known`]).
pub fn measure_known(
    left: &EyeShot,
    right: Option<&EyeShot>,
    markers: Option<&[[f32; 3]]>,
    eye_to_head: [Matrix34; 2],
    width_m: f32,
    believed: Option<(Matrix34, f32)>,
    known: Known,
) -> Result<Measured, &'static str> {
    let gate = |shot: &EyeShot| MARKER_RMS_PX * (sharpness(&shot.mirror, shot.size) / GATES_AT_PX_PER_TANGENT).max(1.0);
    let corrected = |shot: &EyeShot| -> Result<(Matrix34, f32, f32), &'static str> {
        let Some(markers) = markers else { return Ok((shot.eye, 0.0, 0.0)) };
        let (eye, rms, off) = corrected_eye(shot, markers)?;
        if rms > gate(shot) {
            return Err("our markers do not fit one turn of the eye (a misread marker)"); // i18n: not shown (diagnostics)
        }
        if off > EYE_OFF_AT_MOST_DEG {
            return Err("the eye's picture is from too far from where the head is now"); // i18n: not shown (diagnostics)
        }
        Ok((eye, rms, off))
    };
    // Correcting the headset pose cannot undo the panel's travel between exposures.
    if let Some(other) = right.filter(|r| r.frame.is_none() || r.frame != left.frame) {
        let mut eyes = [(left, eye_to_head), (other, [eye_to_head[1], eye_to_head[0]])];
        eyes.sort_by_key(|(s, _)| std::cmp::Reverse((s.marks.iter().flatten().count(), s.marks[ODD_MARK].is_some())));
        let mut reason = "the eyes have no common exposure for a stereo width"; // i18n: not shown (diagnostics)
        let mut outline = None;
        for (shot, transforms) in eyes {
            match measure_known(shot, None, markers, transforms, width_m, believed, known) {
                Ok(m) if m.method == Method::Marks => return Ok(m),
                Ok(m) => outline = Some(m),
                Err(why) if known.width && shot.marks.iter().flatten().count() >= 4 => reason = why,
                Err(_) => {}
            }
        }
        return outline.ok_or(reason);
    }
    let (left_eye, left_rms, left_off) = corrected(left)?;
    let head = then(&left_eye, &undone(&eye_to_head[0]));
    // The right eye from the left one: both are fixed on the head, so the right picture is used whenever it shows the marks, whether or not
    // our markers were all found on it (Astra 2026-12-06: one of our markers hidden dropped the right eye, and the depth with it, in six of ten
    // presses).
    let right_eye = then(&head, &eye_to_head[1]);
    let count = |s: &EyeShot| s.marks.iter().filter(|m| m.is_some()).count();
    let right_seen = right.map(|r| (right_eye, r));
    // N4N0's marks, whichever each eye shows: a hand holding the camera, and a hand or a laser crossing its screen, hide one or two of them in
    // the nominal case (round 3).
    let seen: Vec<fit::View> =
        [Some((left_eye, left)), right_seen].into_iter().flatten().filter(|(_, s)| count(s) > 0).map(|(eye, s)| (eye, s.mirror, s.size, s.marks)).collect();
    let distinct = (0..MARKS).filter(|&k| seen.iter().any(|s| s.3[k].is_some())).count();
    if let (Some((guess, unit)), true) = (believed, distinct >= 3) {
        // One pose only (round 4): four different marks on one eye (no three of the five lie on a line), or three each seen by both eyes of one
        // frame (each one's place in the room then measured). Three on one eye fit two poses, turned about the line through two of them (21 mm
        // and 17.5° apart at arm's length, Astra 2026-12-06), and one more on the other eye need not tell them apart: nothing is taken then.
        let on_one_eye = seen.iter().map(|s| s.3.iter().flatten().count()).max().unwrap_or(0);
        let on_both = if seen.len() == 2 { (0..MARKS).filter(|&k| seen.iter().all(|s| s.3[k].is_some())).count() } else { 0 };
        if on_one_eye < 4 && on_both < 3 {
            return Err("N4N0's marks seen fit more than one pose of the panel (fewer than four on an eye, or than three on both)"); // i18n: not shown (diagnostics)
        }
        // Its width is measured when both eyes show three or more; one eye alone measures it only at a width measured so before.
        let stereo = on_both >= 3;
        if !stereo && !known.width {
            return Err("one eye measures the panel only at a width both eyes measured, and they have not yet"); // i18n: not shown (diagnostics)
        }
        // Which way up: the fifth mark tells. Without it the corners fit the panel upside down as well (Astra: turned over while its pose was not
        // followed, it was taken for the right way up); the way up believed is then trusted only when the fifth told it since the camera last
        // changed hands, and only for a small correction.
        let odd = seen.iter().any(|s| s.3[ODD_MARK].is_some());
        if !odd && !known.way_up {
            return Err("N4N0's corner marks fit the panel upside down as well and the fifth mark was not seen: which way up it is is not told"); // i18n: not shown (diagnostics)
        }
        let solve = |seen: &[fit::View], stereo: bool| -> Result<((Matrix34, f32, f32), bool), &'static str> {
            let unit_at = if stereo { unit } else { width_m / camera_track::PANEL_SIZE[0] };
            let fitted = fit_marks(seen, &guess, unit_at, stereo)?;
            let coherent_at_free_scale = fitted.consistent();
            match fitted.qualified() {
                Ok(pose) => Ok((pose, stereo)),
                // Weak disparity can leave the size and depth uncertain together. An established
                // metric width removes that degree of freedom. Keep all synchronized observations
                // and require their residuals to be consistent with that previously measured width.
                Err(_) if stereo && known.width => {
                    let fixed = fit_marks(seen, &guess, width_m / camera_track::PANEL_SIZE[0], false)?;
                    let pose = if fixed.consistent() {
                        fixed.qualified()?
                    } else if !coherent_at_free_scale {
                        // Incompatible pixels even with free scale, e.g. differing rendered eye
                        // contents. A coherent stereo pair may instead contradict our old width.
                        fit::corroborated_eyes(seen, &guess, width_m / camera_track::PANEL_SIZE[0])?
                    } else {
                        return Err("the marks disagree with the measured width: waiting for better stereo"); // i18n: not shown (diagnostics)
                    };
                    Ok((pose, false))
                }
                Err(why) => Err(why),
            }
        };
        let mut rescued = false;
        let ((frame, unit, rms), stereo) = match solve(&seen, stereo) {
            Ok(solved) => solved,
            // One mark's centre pulled aside by what is drawn beside it (round 8, turn9's press 2: our own tools, frozen 4 cm off, lay along the
            // camera's left edge by the fifth mark, whose centre came out 1.3 px off in both eyes alike; the other four fit at 0.11 px and every
            // press of five went unmeasured). Without that one mark the others must pass every gate on their own, with four on an eye and three
            // each seen by both eyes (never a width not measured: Astra round 8, left 5 and right {0, 1, 4} left two shared), and it must still
            // lie near where they put it. Such a refit never tells the way up (a blob by an occluded fifth would certify the panel upside
            // down): the way up must be known already. Leaving out different marks must give one pose.
            Err(why) if distinct == MARKS => {
                let refits: Vec<((Matrix34, f32, f32), bool)> = (0..MARKS)
                    .filter_map(|k| {
                        let without: Vec<fit::View> = seen.iter().map(|v| { let mut v = *v; v.3[k] = None; v }).collect();
                        let shared = (0..MARKS).filter(|&i| without.iter().all(|v| v.3[i].is_some())).count();
                        if without.len() != 2 || shared < 3 || without.iter().map(|v| v.3.iter().flatten().count()).max().unwrap_or(0) < 4 {
                            return None;
                        }
                        let solved = solve(&without, true).ok()?;
                        let ((frame, unit, _), _) = solved;
                        let near = seen.iter().all(|(eye, mirror, size, marks)| {
                            marks[k].is_none_or(|p| marks_predicted(eye, mirror, *size, &frame, unit).is_some_and(|(q, ..)| {
                                let wide = (q[1][0] - q[0][0]).hypot(q[1][1] - q[0][1]).max((q[2][0] - q[3][0]).hypot(q[2][1] - q[3][1])) / (marks::CENTRES[1][0] - marks::CENTRES[0][0]);
                                (q[k][0] - p[0]).hypot(q[k][1] - p[1]) <= (DROPPED_MARK_NEAR_OF_WIDTH * wide).min(DROPPED_MARK_NEAR_PX)
                            }))
                        });
                        near.then_some(solved)
                    })
                    .collect();
                if refits.iter().any(|a| refits.iter().any(|b| apart_m(&a.0 .0, &b.0 .0) > AGREE_M || turned_deg(&a.0 .0, &b.0 .0) > AGREE_DEG)) {
                    return Err("leaving out different marks gives different poses of the panel"); // i18n: not shown (diagnostics)
                }
                let best = refits.into_iter().min_by(|a, b| a.0 .2.total_cmp(&b.0 .2)).ok_or(why)?;
                if !known.way_up {
                    return Err("one of N4N0's marks is off and no way up is known yet: waiting for all five to fit"); // i18n: not shown (diagnostics)
                }
                rescued = true;
                best
            }
            Err(why) => return Err(why),
        };
        let odd = odd && !rescued;
        let k = (sharpness(&left.mirror, left.size) / GATES_AT_PX_PER_TANGENT).max(1.0);
        if rms > MARKS_RMS_PX * k {
            // Only the five-mark layout exists (contracts' Docs/camera-marks.md): an avatar built before it shows marks that fit no
            // rectangle of this layout, like a misread one.
            return Err("N4N0's marks do not fit the current layout: a misread mark, or an avatar built with an older kit (rebuild it with the current Toolkit)"); // i18n: not shown (diagnostics)
        }
        let (far_m, far_deg) = if odd { (MARKS_OFF_AT_MOST_M, MARKS_OFF_AT_MOST_DEG) } else { (MARKS_FEW_OFF_AT_MOST_M, MARKS_FEW_OFF_AT_MOST_DEG) };
        if apart_m(&frame, &guess) > far_m || turned_deg(&frame, &guess) > far_deg {
            return Err(if odd {
                "N4N0's marks say the panel is too far from where it was" // i18n: not shown (diagnostics)
            } else {
                "N4N0's corner marks say the panel is farther from where it was than the way up believed can be trusted for" // i18n: not shown (diagnostics)
            });
        }
        return Ok(Measured { frame, unit, head, stereo, marker_rms_px: rms, eye_off_deg: left_off, method: Method::Marks, exposure: None, frame_time_s: None, frame_index: None, generation: 0, odd });
    }
    // Without the avatar's help: VRChat's outline, which only our markers' correction makes exact.
    if markers.is_none() {
        return Err(if distinct > 0 {
            "fewer than three of N4N0's marks on the eyes' pictures" // i18n: not shown (diagnostics)
        } else {
            "none of N4N0's marks on either eye's picture" // i18n: not shown (diagnostics)
        });
    }
    let found = left.panel.ok_or("VRChat's panel is not found on the left eye's picture")?; // i18n: not shown (diagnostics)
    // The outline's stereo fit takes the right eye as its own markers correct it when they can (its outline is less exact than the marks, the
    // eye's own correction keeps it within millimetres), the one from the head otherwise.
    let right_eye = right.and_then(|r| {
        let p = r.panel?;
        // The eye from the left one only when both pictures are of one frame (else the head may have moved between them).
        let eye = match corrected(r) {
            Ok((eye, ..)) => eye,
            Err(_) => right_eye,
        };
        Some((eye, r, p))
    });
    if let Some((eye, shot, found_right)) = right_eye {
        let inverse = undone(&left_eye);
        let eyes = [Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] }, then(&inverse, &eye)];
        if let Ok((frame, unit, _)) = camera_track::stereo_fit(&found, &found_right, [left.size, shot.size], [left.mirror, shot.mirror], eyes, &left_eye) {
            return Ok(Measured { frame, unit, head, stereo: true, marker_rms_px: left_rms, eye_off_deg: left_off, method: Method::Outline, exposure: None, frame_time_s: None, frame_index: None, generation: 0, odd: false });
        }
    }
    let (frame, unit) = camera_track::perspective_fit(&found, left.size, &left.mirror, &left_eye, width_m)?;
    Ok(Measured { frame, unit, head, stereo: false, marker_rms_px: left_rms, eye_off_deg: left_off, method: Method::Outline, exposure: None, frame_time_s: None, frame_index: None, generation: 0, odd: false })
}

mod fit;
use fit::fit_marks;
#[cfg(test)]
use fit::solve_marks;

/// Where the pattern's markers would show on an eye's picture now, and whether all four are well inside it: if not, the camera is not in view.
pub fn pattern_in_view(eye: &Matrix34, mirror: &Mirror, size: [f32; 2], markers: &[[f32; 3]; 4]) -> Option<[[f32; 2]; 4]> {
    let q = [project(eye, mirror, size, markers[0])?, project(eye, mirror, size, markers[1])?, project(eye, mirror, size, markers[2])?, project(eye, mirror, size, markers[3])?];
    let (mx, my) = (size[0] * IN_VIEW_MARGIN, size[1] * IN_VIEW_MARGIN);
    q.iter().all(|p| p[0] >= mx && p[1] >= my && p[0] <= size[0] - mx && p[1] <= size[1] - my).then_some(q)
}

/// Whether four or more of N4N0's marks on the panel believed at `frame` (`unit`) would lie well inside an eye's picture now: the camera in
/// view for a press by the marks alone (our markers' corners, outside the panel, need not be: Astra 2026-12-06; four on an eye fix one pose,
/// round 4).
pub fn marks_in_view(eye: &Matrix34, mirror: &Mirror, size: [f32; 2], frame: &Matrix34, unit: f32) -> bool {
    let (mx, my) = (size[0] * IN_VIEW_MARGIN, size[1] * IN_VIEW_MARGIN);
    marks_predicted(eye, mirror, size, frame, unit).is_some_and(|(q, ..)| q.iter().filter(|p| p[0] >= mx && p[1] >= my && p[0] <= size[0] - mx && p[1] <= size[1] - my).count() >= 4)
}

/// The part of an eye's picture to read for the pattern and the panel inside it, with room for the picture's age (`slack` of its size).
pub fn area_for(predicted: &[[f32; 2]], size: [f32; 2], slack: f32) -> [u32; 4] {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in predicted {
        (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
    }
    let pad = (x1 - x0).max(y1 - y0) * slack;
    let (x0, y0) = ((x0 - pad).max(0.0), (y0 - pad).max(0.0));
    let (x1, y1) = ((x1 + pad).min(size[0]), (y1 + pad).min(size[1]));
    [x0 as u32, y0 as u32, (x1 - x0).max(1.0) as u32, (y1 - y0).max(1.0) as u32]
}

/// How large a marker's inner disc should look, in pixels, and how far from its predicted place to look for it: the panel's own size on the
/// picture says both (a picture tens of milliseconds old with the head turning is off by a few percent of it).
pub fn marker_sizes(predicted: &[[f32; 2]; 4], unit: f32, eye: &Matrix34, at: [f32; 3]) -> (f32, f32) {
    let across = (predicted[1][0] - predicted[0][0]).hypot(predicted[1][1] - predicted[0][1]);
    let per_unit = across / (MARKERS[1][0] - MARKERS[0][0]);
    let _ = (unit, eye, at);
    (INNER_UNITS * per_unit, (across * 0.12).max(24.0))
}

// ---- a press, from the button to the tools put right -----------------------------------------------------------------------------------------

/// Why a press measured nothing: what the line under the camera says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missed {
    /// The camera (with room round it) was not in the eye's view.
    NotInView,
    /// Looked for the whole time and not found well enough on enough pictures.
    NotFound,
    /// Found, but the pictures had no moment from SteamVR and the hand holding it moved too much to say where it is in the hand.
    Moving,
    /// The avatar worn has no N4N0 that draws the camera marks (older than Toolkit 0.5.13 at its upload): nothing is measured.
    NoMarks,
    /// VRChat's camera mask "Local User" is off: the camera leaves the wearer's avatar out, and N4N0's marks with it.
    LocalHidden,
    /// A 3D picture or a recording is running or counting down: the kit draws no marks into what it records, so a press waits for its end.
    Recording,
    /// VRChat says the avatar has the marks and Local User is on, our markers show the camera was in view, yet no mark was ever found: the
    /// avatar's N4N0 draws nothing (a kit built before Toolkit 0.5.13's fix). Rebuilding it with Toolkit 0.5.13 and uploading it again fixes it.
    NotDrawn,
    /// No marks were visible and the avatar has not reported its capability.
    NoMarksSeen,
}

/// What a press that missed says, from what its looks saw and what VRChat says now (its Local User echo may have come during the press).
pub fn missed_said(why: Missed, local_user: Option<bool>, marks_said: Option<bool>, seen: &Looks) -> Missed {
    match why {
        Missed::NotFound | Missed::Moving if local_user == Some(false) => Missed::LocalHidden,
        // "Not drawn" (update the avatar) only when the pictures show VRChat's panel itself, uncovered where our markers say, with Local User
        // known on and the avatar said to have the marks: else it is a camera out of view or covered (Astra 2026-12-06).
        Missed::NotFound if marks_said == Some(true) && local_user == Some(true) && seen.markers_all > 0 && seen.panel_seen > 0 && seen.marks_any == 0 => {
            Missed::NotDrawn
        }
        // With capability unknown, report only what the pictures showed.
        Missed::NotFound if marks_said.is_none() && seen.n > 0 && seen.marks_any == 0 => Missed::NoMarksSeen,
        other => other,
    }
}

//// What the button and the line under the camera show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shown {
    #[default]
    Idle,
    Measuring,
    /// Put right, by so many millimetres and tenths of a degree (for the log; the line says only that it was), and how VRChat's panel was found;
    /// `fade`: how far "Repositioned" has faded back into the quiet pill, of [`FADE_STEPS`].
    Done { by_mm: u32, deg_tenths: u32, by: Method, fade: u8 },
    Missed(Missed),
    /// The avatar worn has no N4N0 camera marks: the button says to update it instead of offering a press that cannot work.
    NoMarks,
}

/// What a press of the button does before anything is looked at (`vr.rs`), from what VRChat's tree says of the avatar worn's marks
/// (`Snapshot::worn_marks`: `Some(false)` when it lists N4N0's parameters without `N4N0/Capture/Marks`, as every N4N0 before 1.0.27 does).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressGate {
    /// A 3D picture or a recording runs (or counts down): the kit draws no marks into what it records; told to wait for its end.
    Recording,
    /// VRChat says the avatar has no marks: told to update N4N0 at once; nothing measured, no markers shown, nothing asked of the avatar.
    NoMarks,
    /// A burst measures already: it becomes the press.
    Promote,
    /// Measured: by the avatar's marks, or (VRChat not having said yet, just after an avatar change) by what the press finds.
    Measure,
    /// A press measures already: nothing new.
    Nothing,
}

pub fn press_gate(capture_busy: bool, marks_said: Option<bool>, idle: bool, burst: bool) -> PressGate {
    if capture_busy {
        PressGate::Recording
    } else if marks_said == Some(false) && idle {
        PressGate::NoMarks
    } else if burst {
        PressGate::Promote
    } else if idle {
        PressGate::Measure
    } else {
        PressGate::Nothing
    }
}

/// The button's state with what VRChat says of the marks: on an avatar without them, "Update N4N0" (VRChat's outline alone failed every
/// press on the owner's computer, 2026-12-05), never an offer that cannot work; what a press said stays shown for its moment.
pub fn shown_with_marks(shown: Shown, marks_said: Option<bool>) -> Shown {
    if marks_said == Some(false) && shown == Shown::Idle { Shown::NoMarks } else { shown }
}

/// One picture's measure as the press keeps it: in the hand that held the panel at the picture's moment (its frame), or in the room when it
/// lies; that moment, and the hand's pose then.
#[derive(Clone, Copy, Debug)]
struct Sample {
    panel: Matrix34,
    unit: f32,
    method: Method,
    stereo: bool,
    at: Instant,
    hand: Option<Matrix34>,
    /// The panel in the room at that moment, and both hands then: which one (if any) the panel rides is told by the pictures themselves
    /// ([`Rides`]), not by who we believe holds it.
    room: Matrix34,
    hands: [Option<Matrix34>; 2],
    /// The compositor frame it is of, when known: one frame is one vote, however often it is read.
    frame_index: Option<u32>,
    /// Its way up told by the fifth mark.
    odd: bool,
    /// Which rule gave its way up ([`Reposition::oriented_sample`]), for the press's flight record.
    way_up: &'static str,
    /// The span of moments the panel may have been drawn at: a dated picture's [`DRAWN_EARLIEST_S`] before to [`DRAWN_LATEST_S`] after; an undated one's
    /// every kept moment its head matched (Astra's verify: undated, 250 ms of plausible moments were judged at one).
    moments: (Instant, Instant),
}

impl Sample {
    /// The same measure in the frame of hand `held` (none: the room's), when that hand was tracked at its moment.
    fn in_frame(&self, held: Option<usize>) -> Option<Sample> {
        match held {
            Some(h) => self.hands[h].map(|hand| Sample { panel: then(&undone(&hand), &self.room), hand: Some(hand), ..*self }),
            None => Some(Sample { panel: self.room, hand: None, ..*self }),
        }
    }
}

/// What a measure's pictures say about the panel's holder, whoever we believe holds it (round 3: VRChat may stop saying the camera is held while
/// it still is, and the copy then lies where it was last said while the panel moves on).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rides {
    /// The pictures cannot tell: nothing moved enough over them, or what moved fits neither a hand nor the room.
    #[default]
    Unknown,
    /// The panel moved with a controller but overlapping samples cannot distinguish the hands.
    Unresolved,
    /// The panel moved in the room over the pictures and stayed put in this hand's frame: that hand carries it.
    Hand(usize),
    /// The panel stayed put in the room while the hands marked moved: it rides neither of them (lying, unless held by a hand that kept still).
    Still { moved: [bool; 2] },
}

/// The farthest apart two of `poses` are: metres and degrees.
fn spread(poses: &[Matrix34]) -> (f32, f32) {
    let mut most = (0f32, 0f32);
    for (i, a) in poses.iter().enumerate() {
        for b in &poses[i + 1..] {
            most = (most.0.max(apart_m(a, b)), most.1.max(turned_deg(a, b)));
        }
    }
    most
}

/// [`Rides`] from a measure's samples (by N4N0's marks).
fn rides(samples: &[Sample]) -> Rides {
    if samples.len() < 2 {
        return Rides::Unknown;
    }
    let room: Vec<Matrix34> = samples.iter().map(|s| s.room).collect();
    let (m, deg) = spread(&room);
    let tracked = |h: usize| samples.iter().all(|s| s.hands[h].is_some());
    if m > RIDE_MOVED_M || deg > RIDE_MOVED_DEG {
        // Moved: the hand in whose frame it stood still, when the other hand (if tracked) clearly did not carry it. Both hands moving together
        // both explain it, and the stiller of the two by a millimetre of tracking is no evidence (Astra 2026-12-06: the tools went to the empty
        // hand): the pictures then cannot tell, and the holder believed stands.
        let mut may_be_carried = false;
        for h in 0..2 {
            let tracked: Vec<_> = samples.iter().filter_map(|s| s.in_frame(Some(h))).collect();
            let (d, a) = spread(&tracked.iter().map(|s| s.panel).collect::<Vec<_>>());
            let (travel, turn) = spread(&tracked.iter().map(|s| s.room).collect::<Vec<_>>());
            may_be_carried |= d <= RIDE_RIGID_M && a <= RIDE_RIGID_DEG && (travel > RIDE_MOVED_M || turn > RIDE_MOVED_DEG);
            let other = 1 - h;
            let other_seen = samples.iter().any(|s| s.hands[other].is_some());
            let mut paired: Vec<_> = samples.iter().filter(|s| s.hands[h].is_some() && (!other_seen || s.hands[other].is_some())).collect();
            // Require three separate pose moments. When both controllers are present compare
            // exactly the same observations. A hole in either stream casts no vote.
            paired.sort_unstable_by_key(|s| s.at);
            paired.dedup_by_key(|s| s.at);
            let Some(first) = paired.first().filter(|_| paired.len() >= 3) else { continue };
            let relative: Vec<_> = paired.iter().filter_map(|s| s.in_frame(Some(h)).map(|s| s.panel)).collect();
            let (drift, turn) = spread(&relative);
            if drift > RIDE_RIGID_M || turn > RIDE_RIGID_DEG { continue; }
            let reference = |s: &Sample| if other_seen { s.in_frame(Some(other)).map(|v| v.panel) } else { Some(s.room) };
            let Some(start) = reference(first) else { continue };
            let mut departed = 0;
            let mut clear = false;
            for pose in paired.iter().skip(1).filter_map(|s| reference(s)) {
                let (d, a) = (apart_m(&start, &pose), turned_deg(&start, &pose));
                if d > RIDE_RIGID_M || a > RIDE_RIGID_DEG { departed += 1; }
                clear |= d >= RIDE_LOOSE_M || a >= RIDE_LOOSE_DEG;
            }
            if clear && departed >= 2 { return Rides::Hand(h); }
        }
        return if may_be_carried { Rides::Unresolved } else { Rides::Unknown };
    }
    if m <= RIDE_RIGID_M && deg <= RIDE_RIGID_DEG {
        let moved: [bool; 2] = std::array::from_fn(|h| {
            tracked(h) && {
                let (m, deg) = spread(&samples.iter().filter_map(|s| s.hands[h]).collect::<Vec<_>>());
                m > RIDE_MOVED_M || deg > RIDE_MOVED_DEG
            }
        });
        if moved.iter().any(|&b| b) {
            return Rides::Still { moved };
        }
    }
    Rides::Unknown
}

/// The frame a measure is to be taken in when its pictures contradict the holder believed (`held`): the hand that carries the panel, or the
/// room when the believed holder moved and the panel did not. None: the believed one stands.
fn corrected_holder(rides: Rides, held: Option<usize>) -> Option<Option<usize>> {
    match rides {
        Rides::Hand(h) if held != Some(h) => Some(Some(h)),
        Rides::Still { moved } if held.is_some_and(|h| moved[h]) => Some(None),
        _ => None,
    }
}

struct GripSpan {
    grip: Matrix34,
    radius: f32,
    turn: f32,
}

impl GripSpan {
    fn disjoint(&self, other: &Self) -> bool {
        apart_m(&self.grip, &other.grip) > self.radius + other.radius + 2.0 * AGREE_M
            || turned_deg(&self.grip, &other.grip) > self.turn + other.turn + 2.0 * AGREE_DEG
    }
}

/// The decision a press (or a burst) ends with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// Put the copy at `panel` (in the holding hand's frame when `held`, else in the room), `unit` metres a unit; `pictures` agreed, `stereo` of
    /// them by both eyes; the newest one's moment and the holding hand's pose then. `burst`: asked by [`Reposition::burst`], not the button.
    /// `rides`: what the pictures said of the holder; when it contradicted the one believed at the press, `held` is the one they said.
    Put { held: Option<usize>, panel: Matrix34, unit: f32, pictures: usize, by: Method, stereo: usize, at: Instant, hand: Option<Matrix34>, burst: bool, rides: Rides },
    Missed(Missed),
}

/// A press (or burst) under way.
#[derive(Clone, Copy, Debug)]
struct Measuring {
    /// When its window began: the press, or the camera changing hands since (what was measured before is in the other hand).
    since: Instant,
    /// The copy's plane and unit at the press (where our markers stand, when shown).
    frame: Matrix34,
    unit: f32,
    /// The hand holding the camera now (none: lying), followed as it changes.
    held: Option<usize>,
    /// Our markers are shown round the copy, frozen in the room: an avatar not known to have the marks, or the second half of a press that
    /// found none (to tell a camera out of view from an avatar that draws nothing).
    markers: bool,
    /// Asked by [`Reposition::burst`]: nothing said under the camera, nothing frozen, the result given to whoever asked.
    burst: bool,
    /// The way up known before the press: a press that places nothing leaves it so (what its looks told was never confirmed).
    way_up_before: WayUpBefore,
    /// The person's deadline: the press and [`MEASURE_AT_MOST`]. A holder change starts the evidence again (`since`), never the deadline
    /// (Astra's verify: holders alternating every 800 ms kept "Measuring" for ever).
    deadline: Instant,
}

/// The way up before a press, and how many times it had been set and cleared then.
type WayUpBefore = (Option<(Instant, Matrix34)>, u32, u32);

/// The head and hands as SteamVR had them at one overlay turn (not predicted), and which hand held the camera by our reckoning.
#[derive(Clone, Copy, Debug)]
struct Kept {
    at: Instant,
    head: Matrix34,
    hands: [Option<Matrix34>; 2],
    holder: Option<usize>,
    generation: u32,
}

/// What a press's looks saw (for what the line says when nothing agreed, and the flight record).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Looks {
    pub n: u32,
    /// Looks with every one of our markers on the left eye's picture (the camera was in view).
    pub markers_all: u32,
    /// Looks with any of N4N0's marks on either eye.
    pub marks_any: u32,
    /// The most marks one eye showed.
    pub marks_most: usize,
    /// Looks that found VRChat's panel itself by its outline on the left eye (it was in view, not covered).
    pub panel_seen: u32,
}

/// How fast the head must turn (degrees a second) for a picture's head alone to date it, which teaches the pictures' lag behind their frame's
/// clock time.
const LAG_LEARN_DEG_S: f32 = 25.0;

/// A press of Reposition: pictures' measures gathered until enough agree or the time is up.
///
/// Each picture is dated by SteamVR's own clock time of the compositor frame it is of ([`Measured::frame_time_s`], against ours through the
/// offset [`Reposition::turn`] keeps, and the lag a turning head teaches), and the holding hand is taken **as it was at that moment**
/// (interpolated between the overlay's turns): the panel is measured in the hand while the hand carries it and the head turns (Astra
/// 2026-12-06: the old rule wanted the hand within 5 mm over 120 ms, which no carrying hand is). Pictures SteamVR gave no time for keep the old
/// rule.
#[derive(Clone, Debug, Default)]
pub struct Reposition {
    /// During an unverified pickup a carried orientation alone cannot resolve four corners.
    pub pending_anchor: Option<Matrix34>,
    measuring: Option<Measuring>,
    samples: Vec<Sample>,
    /// Measures left aside because the holding hand moved (undated pictures only).
    moving: u32,
    head_moved: bool,
    /// Direct headset polls taken by the reader while the overlay thread can be stalled.
    read_heads: VecDeque<(Instant, Option<Matrix34>)>,
    /// Actual, device-verified historical HMD readings. A missing reading is a tracking loss.
    historical_heads: VecDeque<(Instant, Option<Matrix34>)>,
    /// The heads and hands of the last second, to find the hand at a picture's moment.
    kept: VecDeque<Kept>,
    said: Option<(Instant, Shown)>,
    /// When the last press was made.
    began: Option<Instant>,
    /// SteamVR's frame clock against ours: our clock's origin for it, and the last seconds' differences (ours since the origin less SteamVR's
    /// time of the newest frame), whose least is the offset.
    clock: Option<(Instant, VecDeque<f64>)>,
    /// The pictures' lag behind their frame's clock time (seconds), learnt while the head turns.
    lag: VecDeque<f32>,
    /// What this press's looks saw.
    pub looks: Looks,
    /// Presses and bursts so far: each one's lines and records carry its number.
    pub number: u32,
    /// Pose-history generation: changes with the holder or a tracking discontinuity. A look carries the one it was asked in
    /// ([`Measured::generation`]); an undated picture from before a change is never taken after it.
    generation: u32,
    holder_now: Option<Option<usize>>,
    /// Last compositor frame already present when the current hand took the panel.
    pass_frame: Option<u32>,
    continuity_since: Option<Instant>,
    tracking_lost: bool,
    /// Poses SteamVR's history gave for moments a stalled turn left unseen ([`Reposition::fill`]), since the start.
    filled: u32,
    history: [HistoryTrust; 3],
    pub(super) history_delta: [Option<[f32; 4]>; 3],
    /// Historical controller poses can certify a window, never supply a cached grip, head date or orientation.
    /// Both decision paths consult these again for every vote. Revocation restores the live-only decision.
    inserts: [VecDeque<(Instant, Matrix34, u32)>; 2],
    /// How far behind the controller VRChat draws its panel (seconds; `camera_lag`'s measure, given by whoever follows the camera): the hand
    /// at a picture is the hand that much before it. Zero until given.
    panel_lag_s: f32,
    /// Tests of the dating itself (a carried camera's pictures dated exactly): no speed limit on the votes. The app never sets it; the real
    /// cure for carried presses is dating pictures against the controller to a few milliseconds at speed (round 8).
    #[cfg(test)]
    dated_exactly: bool,
    /// What the pictures told since the camera opened ([`Reposition::known`]): its width by both eyes, and its way up by the fifth mark (in which
    /// holding).
    measured_width: Option<f32>,
    // Most recent optically oriented pose in its holder's coordinates and its exposure moment.
    direction: Option<(Instant, Matrix34)>,
    /// How many times the way up was set and cleared ([`Reposition::roll_back_way_up`]).
    direction_sets: u32,
    direction_clears: u32,
    /// A placement given but not yet applied: the way up before its press ([`Reposition::placement_applied`]).
    pending_way_up: Option<WayUpBefore>,
    /// How the last press's votes were judged, for its record ([`Reposition::tally_record`]).
    tally: Option<Tally>,
}

/// How a press's votes were judged when it ended: how many agreed of the [`AGREEING`] needed, and why the others were left out (round 9: a
/// press shortly after a grab ended one still vote short, and nothing in its record said so).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub agreeing: usize,
    pub counted: usize,
    pub moved: usize,
    pub not_yet: usize,
    pub unknown: Vec<(&'static str, usize)>,
}

impl Tally {
    /// "One still vote short" and why the others did not count, when the press ended so; else nothing.
    pub fn short(&self) -> Option<String> {
        (self.agreeing + 1 == AGREEING).then(|| {
            let unknown: Vec<String> = self.unknown.iter().map(|(why, n)| format!("{n} {why}")).collect();
            format!(
                "one still vote short ({} of {AGREEING} agree, {} counted); left out: {} moved, {} not yet judged{}{}", // i18n: not shown (diagnostics)
                self.agreeing,
                self.counted,
                self.moved,
                self.not_yet,
                if unknown.is_empty() { "" } else { ", " },
                unknown.join(", ")
            )
        })
    }
}

/// Between two poses: `s` of the way from `a` to `b` (place straight, turn along the shortest arc).
pub fn between(a: &Matrix34, b: &Matrix34, s: f32) -> Matrix34 {
    let ra = rot(a);
    let w = log(mul3(transpose(ra), rot(b)));
    let (pa, pb) = (col(a, 3), col(b, 3));
    with_rot(mul3(ra, exp(w.map(|v| v * s))), std::array::from_fn(|i| pa[i] + (pb[i] - pa[i]) * s))
}

fn shifted(t: Instant, by_s: f32) -> Instant {
    if by_s >= 0.0 {
        t + Duration::from_secs_f32(by_s)
    } else {
        t.checked_sub(Duration::from_secs_f32(-by_s)).unwrap_or(t)
    }
}

impl Reposition {
    /// The button: measuring begins with the copy's plane now (`frame`, `unit`) and its holding hand, by N4N0's marks on the panel's screen.
    /// A marker-assisted press needs the overlay pattern in view. An avatar-only press looks directly in the eyes.
    /// a carried copy outside the predicted view can still be located during that press.
    pub fn press(&mut self, now: Instant, frame: Matrix34, unit: f32, held: Option<usize>, in_view: bool, markers: bool) {
        // The carried copy can leave the view before the real panel comes into it.
        self.start(now, frame, unit, held, in_view || (held.is_some() && !markers), markers, false);
    }

    /// A burst (`camera-follow`'s, at a take, a pass or a re-take): a press without the button, our markers or anything said, its result given
    /// to the caller ([`Outcome::Put`] with `burst`). A press or burst already under way is the one asked for.
    pub fn burst(&mut self, now: Instant, frame: Matrix34, unit: f32, held: Option<usize>, in_view: bool) -> Result<(), Missed> {
        if self.measuring.is_some() {
            return Ok(());
        }
        if !in_view {
            return Err(Missed::NotInView);
        }
        self.start(now, frame, unit, held, true, false, true);
        Ok(())
    }

    /// The person pressed while a burst measures: it is their press now (said under the camera, its result applied).
    pub fn promote(&mut self, now: Instant) {
        if let Some(m) = self.measuring.as_mut().filter(|m| m.burst) {
            m.burst = false;
            // The whole time from the press (Astra 2026-12-06: a press 850 ms into a burst had 50 ms left); what the burst measured still counts.
            m.since = now;
            m.deadline = now + MEASURE_AT_MOST;
            self.began = Some(now);
            self.said = Some((now, Shown::Measuring));
        }
    }

    /// The number of the press or burst under way (or the last one).
    pub fn number(&self) -> u32 {
        self.number
    }

    /// A burst refused before it began: its own number, never one a later press takes again (Astra 2026-12-06).
    pub fn refused_number(&mut self) -> u32 {
        self.number += 1;
        self.number
    }

    /// The last sample kept, for the log: its moment against now, the hand then and the panel in it.
    /// The vote just taken, for the press's record ([`PressTrace`]): its moment on our clock (`now_ns` being `now`), the hand it was dated to, the
    /// panel in that hand and in the room.
    /// How the press that just ended judged its votes ([`Tally`]), for its record's outcome line.
    pub fn tally(&self) -> Option<&Tally> {
        self.tally.as_ref()
    }

    /// The same as JSON for the press's record.
    pub fn tally_record(&self) -> Option<serde_json::Value> {
        let t = self.tally.as_ref()?;
        Some(serde_json::json!({
            "needed": AGREEING, "agreeing": t.agreeing, "counted": t.counted, "moved": t.moved, "not_yet": t.not_yet,
            "unknown": t.unknown.iter().map(|(why, n)| serde_json::json!({ "why": why, "n": n })).collect::<Vec<_>>(),
            "short": t.short(),
        }))
    }

    pub fn last_sample_record(&self, now: Instant, now_ns: u64) -> Option<serde_json::Value> {
        let s = self.samples.last()?;
        let at_ns = if s.at >= now { now_ns.saturating_add(s.at.duration_since(now).as_nanos() as u64) } else { now_ns.saturating_sub(now.duration_since(s.at).as_nanos() as u64) };
        Some(serde_json::json!({
            "at_ns": at_ns, "frame_index": s.frame_index, "method": format!("{:?}", s.method), "stereo": s.stereo, "odd": s.odd, "way_up": s.way_up, "unit": s.unit,
            "hand": s.hand.map(|h| h.m), "panel": s.panel.m, "room": s.room.m, "hands": s.hands.map(|h| h.map(|p| p.m)), "generation": self.generation,
        }))
    }

    /// The head and hands kept from before a press (as dated, on the flight record's clock `now_ns` at `now`): its first pictures are of
    /// moments before its first turn (round 8: turn9's replay could not date them).
    pub fn kept_record(&self, now: Instant, now_ns: u64) -> Vec<serde_json::Value> {
        self.kept
            .iter()
            .map(|k| {
                let ns = if k.at >= now { now_ns.saturating_add(k.at.duration_since(now).as_nanos() as u64) } else { now_ns.saturating_sub(now.duration_since(k.at).as_nanos() as u64) };
                serde_json::json!({ "ns": ns, "head": k.head.m, "hands": k.hands.map(|h| h.map(|p| p.m)), "holder": k.holder, "generation": k.generation })
            })
            .collect()
    }

    pub fn last_sample(&self, now: Instant) -> Option<String> {
        let s = self.samples.last()?;
        let ago = now.saturating_duration_since(s.at).as_secs_f32() * 1000.0;
        let waiting = if self.holder().is_none() && rides(&self.samples) == Rides::Unresolved { HANDS_UNRESOLVED } else { "" };
        Some(format!("{:?} {}, the picture's moment {ago:.0} ms ago (lag learnt {:.1} ms), hand then at {:?}, panel at {:?} in it {waiting}", s.method, if s.stereo { "stereo" } else { "fixed width" }, self.lag_s() * 1000.0, s.hand.map(|h| [h.m[0][3], h.m[1][3], h.m[2][3]]), [s.panel.m[0][3], s.panel.m[1][3], s.panel.m[2][3]])) // i18n: not shown (diagnostics)
    }

    #[allow(clippy::too_many_arguments)]
    fn start(&mut self, now: Instant, frame: Matrix34, unit: f32, held: Option<usize>, in_view: bool, markers: bool, burst: bool) {
        self.samples.clear();
        self.moving = 0;
        self.head_moved = false;
        self.tally = None;
        self.looks = Looks::default();
        self.number += 1;
        if !burst {
            self.began = Some(now);
        }
        if !in_view {
            self.measuring = None;
            self.said = Some((now, Shown::Missed(Missed::NotInView)));
            return;
        }
        // A placement given and never confirmed applied (never in the app: it answers at once) is not kept.
        self.placement_dropped();
        let way_up_before = (self.direction, self.direction_sets, self.direction_clears);
        self.measuring = Some(Measuring { since: now, frame, unit, held, markers, burst, way_up_before, deadline: now + MEASURE_AT_MOST });
        if !burst {
            self.said = Some((now, Shown::Measuring));
        }
    }

    /// Our markers shown now: the plane they and the tools stand on, frozen in the room until the press ends.
    pub fn frozen(&self) -> Option<(Matrix34, f32)> {
        self.measuring.filter(|m| m.markers).map(|m| (m.frame, m.unit))
    }

    pub fn is_measuring(&self) -> bool {
        self.measuring.is_some()
    }

    pub fn is_burst(&self) -> bool {
        self.measuring.is_some_and(|m| m.burst)
    }

    /// The hand holding the camera for the measure under way (none: lying).
    pub fn holder(&self) -> Option<usize> {
        self.measuring.and_then(|m| m.held)
    }

    /// A press that has found none of N4N0's marks by half its time, our markers not shown: they are shown now round the copy (`frame`), so that
    /// its end can tell a camera out of view from an avatar that draws no marks ([`Missed::NotDrawn`]).
    pub fn wants_markers(&self, now: Instant) -> bool {
        self.measuring.is_some_and(|m| !m.burst && !m.markers && self.looks.n >= 2 && self.looks.marks_any == 0 && now.saturating_duration_since(m.since) >= MEASURE_AT_MOST / 2)
    }

    pub fn show_markers(&mut self, frame: Matrix34, unit: f32) {
        if let Some(m) = self.measuring.as_mut() {
            (m.markers, m.frame, m.unit) = (true, frame, unit);
        }
    }

    /// Where the latest measure by N4N0's marks put the panel (in the holding hand's frame when held), its unit, and the holding hand: the next
    /// looks search round there, not round where the copy was (a drift as far as the search reaches is then in its middle).
    pub fn latest_marks(&self) -> Option<(Matrix34, f32, Option<usize>)> {
        let m = self.measuring?;
        let marks: Vec<Sample> = self.samples.iter().filter(|s| s.method == Method::Marks).copied().collect();
        // In the hand the pictures say carries it, when they contradict the one believed (else the search is left behind as it moves).
        let held = corrected_holder(rides(&marks), m.held).unwrap_or(m.held);
        marks.last().and_then(|s| s.in_frame(held)).map(|s| (s.panel, s.unit, held))
    }

    /// Measuring: N4N0's marks are asked for.
    pub fn wants_marks(&self) -> bool {
        self.measuring.is_some()
    }

    /// A press on an avatar without the marks: nothing measured, what to do said for a moment ([`press_gate`]).
    pub fn no_marks(&mut self, now: Instant) {
        self.refuse(now, Missed::NoMarks);
    }

    /// VRChat's word on the marks, each turn: a press started before it had said (just after an avatar change) and told now that the avatar
    /// has none ends at once with what to do, inside its own deadline, instead of looking to the end. A burst keeps its course (its caller
    /// reads its result). Whether it ended so.
    pub fn marks_answered(&mut self, now: Instant, marks_said: Option<bool>) -> bool {
        if marks_said == Some(false) && self.measuring.is_some_and(|m| !m.burst) {
            self.no_marks(now);
            return true;
        }
        false
    }

    /// A press that cannot find the marks for a known reason (`why`): nothing measured, what to do said for a moment.
    pub fn refuse(&mut self, now: Instant, why: Missed) {
        self.cancel();
        self.began = Some(now);
        self.said = Some((now, Shown::Missed(why)));
    }

    /// What the line says after a press that missed, once the caller knows better why (`why`).
    pub fn say_missed(&mut self, now: Instant, why: Missed) {
        self.said = Some((now, Shown::Missed(why)));
    }

    /// The camera closed, or its tools went: nothing goes on.
    pub fn cancel(&mut self) {
        self.measuring = None;
        self.samples.clear();
        self.said = None;
        self.forget();
    }

    /// The moments a stalled turn left without a pose (the overlay's frame late: at 72 Hz one frame missed is 27.8 ms, over [`POSES_DENSE`],
    /// and turn13's press 15 lost every vote so): [`FILL_STEP`] apart from the last kept pose to this turn's `pose_time`, within SteamVR's
    /// history ([`HISTORY_REACH`] before `now`). None after a gap the turn takes as an interruption, or with tracking lost.
    pub fn missing_moments(&self, pose_time: Instant, now: Instant) -> Vec<Instant> {
        let Some(last) = self.kept.back() else { return Vec::new() };
        if !(0..2).any(|h| last.hands[h].is_some() && self.history[h + 1].trusted()) {
            return Vec::new();
        }
        let newest = self.inserts.iter().filter_map(|s| s.back().map(|p| p.0)).fold(last.at, Instant::max);
        let gap = pose_time.saturating_duration_since(newest);
        if gap <= POSES_DENSE || gap > ORIENTATION_GAP || self.tracking_lost {
            return Vec::new();
        }
        let pieces = gap.as_nanos().div_ceil(FILL_STEP.as_nanos()) as u32;
        (1..pieces).map(|i| newest + gap * i / pieces).filter(|at| now.saturating_duration_since(*at) <= HISTORY_REACH).collect()
    }

    /// A pose SteamVR's history gave for a moment [`Reposition::missing_moments`] named: kept as a turn's, in the holding of the pose kept before
    /// it (a change of holding is the turn's to see). Whether it was kept.
    pub fn fill(&mut self, at: Instant, hands: [Option<Matrix34>; 2]) -> bool {
        let Some(last) = self.kept.back() else { return false };
        if at <= last.at { return false; }
        let mut inserted = false;
        for (h, pose) in hands.into_iter().enumerate() {
            if let Some(pose) = pose.filter(|_| self.history[h + 1].trusted() && last.hands[h].is_some()) {
                if self.inserts[h].back().is_none_or(|p| at > p.0) {
                    self.inserts[h].push_back((at, pose, last.generation));
                    inserted = true;
                }
            }
        }
        self.filled = self.filled.saturating_add(u32::from(inserted));
        inserted
    }

    pub(super) fn forget_history_device(&mut self, hand: usize) {
        self.history[hand + 1] = HistoryTrust::default();
        self.inserts[hand].clear();
    }

    /// Poses filled from SteamVR's history since the start.
    pub fn filled(&self) -> u32 {
        self.filled
    }

    /// The check that lets [`Reposition::fill`] run: SteamVR's pose query is documented for now and the future only, and a runtime that
    /// answers a past moment with the present would put today's hand into a stalled turn's past. Head and hands as SteamVR said them
    /// (unpredicted) at a moment, as its history gives that moment now, and as it says them now (turn14: history within 1.3 mm p90 of the
    /// sandbox script's own writes, 0-2 ms, back to 200 ms; 4 us an ask). Translation or rotation can establish trust.
    /// Missing history or a mismatch in either coordinate revokes that device, even during a stationary poll.
    pub fn history_checked(&mut self, kept: [Option<Matrix34>; 3], past: [Option<Matrix34>; 3], newest: [Option<Matrix34>; 3],
        around: [[Option<Matrix34>; 3]; 2]) -> Option<bool> {
        let mut verdict = None;
        for k in 0..3 {
            let (Some(then), Some(now)) = (kept[k], newest[k]) else { continue };
            // SteamVR's unpredicted poll can lag its timestamp by 7-10 ms. Measure speed locally
            // on either side of the requested moment; an average over the whole check misses reversals.
            let (mut meters, mut degrees) = (HISTORY_NEAR_M, HISTORY_NEAR_DEG);
            if let Some(p) = past[k] {
                for edge in around.iter().filter_map(|poses| poses[k]) {
                    meters = meters.max(HISTORY_NEAR_M + apart_m(&p, &edge));
                    degrees = degrees.max(HISTORY_NEAR_DEG + turned_deg(&p, &edge));
                }
            }
            let delta = |p: Matrix34| (apart_m(&p, &then), turned_deg(&p, &then));
            let error = past[k].map(delta);
            self.history_delta[k] = error.map(|(m, d)| [m * 1000.0, d, meters * 1000.0, degrees]);
            // An unpredicted poll can report a pose a few ms older than its stamp. If both
            // neighboring queries resolve that it instead lies *ahead* of the answer, a shifted
            // history must not consume the 10 ms allowance in the opposite direction.
            let shifted_back = match (around[0][k].map(delta), error, around[1][k].map(delta)) {
                (Some(a), Some(m), Some(b)) => {
                    let ahead = |early, middle, late, base| early > middle + base && middle > late + base;
                    ahead(a.0, m.0, b.0, HISTORY_NEAR_M) || ahead(a.1, m.1, b.1, HISTORY_NEAR_DEG)
                }
                _ => false,
            };
            let agrees = match error {
                Some((m, d)) if m <= meters && d <= degrees && !shifted_back => {
                    // Only grant a vote if today is distinguishable from the allowed historical answer.
                    let travel = apart_m(&then, &now);
                    let angle = turned_deg(&then, &now);
                    let translated = travel >= HISTORY_MOVED_M && travel > meters;
                    let rotated = angle >= HISTORY_MOVED_DEG && angle > degrees;
                    if !translated && !rotated { continue; }
                    true
                }
                _ => false,
            };
            let device = &mut self.history[k];
            device.agreed = if agrees { device.agreed.saturating_add(1) } else { 0 };
            device.disagreed = device.disagreed.saturating_add(u32::from(!agrees));
            if !agrees && k == 0 { self.historical_heads.clear(); }
            if !agrees && k > 0 {
                self.inserts[k - 1].clear();
            }
            verdict = Some(verdict.unwrap_or(true) && agrees);
        }
        verdict
    }

    /// [`Reposition::history_checked`]'s count: checks agreeing in a row, checks that did not.
    pub fn history_record(&self) -> [(u32, u32); 3] {
        self.history.map(|device| (device.agreed, device.disagreed))
    }

    /// The sandbox's history probe: the kept pose at or just before `at` (its moment, head, hands), and the hands' speeds then (m/s, from the
    /// pose kept before it).
    pub fn kept_before(&self, at: Instant) -> Option<(Instant, Matrix34, [Option<Matrix34>; 2], [Option<f32>; 2])> {
        let i = self.kept.iter().rposition(|k| k.at <= at)?;
        let k = self.kept[i];
        let speed = |h: usize| {
            let before = self.kept.get(i.checked_sub(1)?)?;
            let dt = k.at.saturating_duration_since(before.at).as_secs_f32();
            let (now_hand, then_hand) = (k.hands[h]?, before.hands[h]?);
            (dt > 0.0).then(|| apart_m(&now_hand, &then_hand) / dt)
        };
        Some((k.at, k.head, k.hands, [speed(0), speed(1)]))
    }

    /// Each overlay turn: the head and the hands as SteamVR gave them for this turn, predicted `ahead` of now (zero: as they are now). They are
    /// kept dated at the moment they are for, the clock `camera_lag` keeps the controllers on (Astra 2026-12-06: poses predicted 40 ms ahead but
    /// dated at the polling put a hand carried at 0.7 m/s 28 mm off its grip). With the hand holding the camera by our reckoning, and SteamVR's
    /// clock time of its newest compositor frame (`FrameTiming::system_time_s`, when it says). A measure under way follows the camera into
    /// another hand: it starts again there (Astra 2026-12-06: the hand saved at the press was written back after a pass).
    pub fn turn(&mut self, now: Instant, head: Option<Matrix34>, hands: [Option<Matrix34>; 2], holder: Option<usize>, frame_clock: Option<f64>, ahead: Duration) -> bool {
        let pose_time = now + ahead.min(Duration::from_millis(100));
        let lost = head.is_none() || holder.is_some_and(|h| hands[h].is_none());
        let interrupted = self.tracking_lost != lost || self.holder_now.is_some_and(|old| old != holder)
            || (!lost && self.kept.back().is_some_and(|k| pose_time.saturating_duration_since(k.at) > ORIENTATION_GAP));
        if interrupted {
            self.historical_heads.clear();
            self.inserts.iter_mut().for_each(VecDeque::clear);
            self.clear_direction();
            self.continuity_since = Some(pose_time);
            self.samples.clear();
            self.pass_frame = None;
            if self.holder_now.is_some() {
                self.generation = self.generation.wrapping_add(1);
            }
        }
        self.tracking_lost = lost;
        self.holder_now = Some(holder);
        if let Some(head) = head {
            let at = pose_time;
            // Kept in order of their moments: a shorter prediction than the last turn's never dates a pose before one kept.
            if self.kept.back().is_none_or(|k| at > k.at) {
                self.kept.push_back(Kept { at, head, hands, holder, generation: self.generation });
            }
        }
        while self.historical_heads.front().is_some_and(|p| now.saturating_duration_since(p.0) > HEADS_KEPT_FOR) { self.historical_heads.pop_front(); }
        while self.kept.front().is_some_and(|k| now.saturating_duration_since(k.at) > HEADS_KEPT_FOR) {
            self.kept.pop_front();
        }
        for hand in &mut self.inserts {
            while hand.front().is_some_and(|p| now.saturating_duration_since(p.0) > HEADS_KEPT_FOR) {
                hand.pop_front();
            }
        }
        if let Some(sys) = frame_clock.filter(|s| s.is_finite() && *s > 0.0) {
            let (epoch, seen) = self.clock.get_or_insert_with(|| (now, VecDeque::new()));
            seen.push_back(now.saturating_duration_since(*epoch).as_secs_f64() - sys);
            while seen.len() > 400 {
                seen.pop_front();
            }
        }
        if let Some(m) = self.measuring.as_mut() {
            if m.held != holder {
                m.held = holder;
                m.since = now;
                self.samples.clear();
            }
        }
        interrupted
    }

    /// What is known of the panel besides a picture ([`Known`]): its width, measured by both eyes since the camera opened, and its way up, told by
    /// the fifth mark since the camera last changed hands. A one-eyed measure needs the first, one without the fifth mark the second.
    pub fn known(&self) -> Known {
        // Held: the grip the fifth mark oriented. Lying: the pose it saw, as long as no hand gripped or held the camera since; whether four corners
        // still lie there is checked on each measure ([`Reposition::oriented_sample`]).
        let way_up = self.direction.is_some() && self.kept.back().is_some();
        Known { width: self.measured_width.is_some(), way_up }
    }

    /// A hand gripped (VRChat's grab, `vrchat_grip`) while the camera lay: it may have been turned over in place, so the way up the fifth mark
    /// told is not inherited by four corners any more (a held camera's grip is followed through `turn`'s holder instead).
    pub fn gripped(&mut self, grips: [bool; 2]) {
        if grips.contains(&true) && self.holder_now == Some(None) {
            self.clear_direction();
        }
    }

    /// Reproject the last optically oriented grip with the controller that still holds
    /// it. A pass or interrupted tracking clears direction before the next look.
    pub fn carried_aim(&self, hands: [Option<Matrix34>; 2]) -> Option<(Matrix34, f32)> {
        let holder = self.holder_now.flatten()?;
        let (_, grip) = self.direction?;
        Some((then(&hands[holder]?, &grip), self.measured_width? / camera_track::PANEL_SIZE[0]))
    }

    pub fn width_or(&self, unit: f32) -> f32 {
        self.measured_width.unwrap_or_else(|| width_m(unit))
    }

    pub fn observe_frame(&mut self, frame: Option<u32>) {
        if self.pass_frame.is_none() && self.generation != 0 && !self.tracking_lost {
            self.pass_frame = frame;
        }
    }

    pub fn width_measured(&mut self, unit: f32) {
        self.measured_width = Some(width_m(unit));
    }

    /// A new opening of the camera, or another avatar worn (Astra's verify, b): its width and way up are not known of this one, and no
    /// picture or pose from before counts (a quick close and reopen moved no holding epoch).
    pub fn forget(&mut self) {
        self.measured_width = None;
        self.clear_direction();
        self.samples.clear();
        // Pictures exposed up to the newest pose kept are from before: refused.
        self.continuity_since = self.kept.back().map(|k| k.at).or(self.continuity_since);
        self.kept.clear();
        self.inserts.iter_mut().for_each(VecDeque::clear);
        self.historical_heads.clear();
        self.generation = self.generation.wrapping_add(1);
    }

    fn clear_direction(&mut self) {
        self.direction = None;
        self.direction_clears = self.direction_clears.wrapping_add(1);
    }

    pub(super) fn set_direction(&mut self, at: Instant, pose: Matrix34) {
        self.direction = Some((at, pose));
        self.direction_sets = self.direction_sets.wrapping_add(1);
    }

    /// The way up as it was before a press, when the press placed nothing or its placement was not applied: what its looks told is never
    /// confirmed. Compared by what happened since (sets and clears counted), not by times (Astra's verify: an exposure 10 ms before the press
    /// seeded the next one). Cleared since: stays cleared.
    fn roll_back_way_up(&mut self, (before, sets, clears): WayUpBefore) {
        if self.direction_sets != sets {
            self.direction = if self.direction_clears != clears { None } else { before };
        }
    }

    /// The placement [`Reposition::decide`] gave was applied to the tools: its way up is kept.
    pub fn placement_applied(&mut self) {
        self.pending_way_up = None;
    }

    /// The placement [`Reposition::decide`] gave was not applied (a burst, a hand not tracked): its way up goes too.
    pub fn placement_dropped(&mut self) {
        if let Some(before) = self.pending_way_up.take() {
            self.roll_back_way_up(before);
        }
    }

    /// The current holding and tracking epoch, carried by a new look in
    /// [`Measured::generation`].
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// How far behind the controller VRChat draws its panel, seconds (`camera_lag`'s measure, given by whoever follows the camera): a picture
    /// shows the panel where the hand put it that long before. Zero until given. For `camera-follow` (b1207/camera-follow-3's `camera_lag`)
    /// to give once merged: one clock, one measure of VRChat's lag, not two.
    #[allow(dead_code)]
    pub fn set_panel_lag(&mut self, seconds: f32) {
        self.panel_lag_s = if seconds.is_finite() { seconds.clamp(0.0, 0.25) } else { 0.0 };
    }

    /// How fast the head turned over the last tenth of a second, degrees a second (none: not enough kept).
    pub fn head_turning(&self) -> Option<f32> {
        let k1 = self.kept.back()?;
        let k0 = self.kept.iter().rev().find(|k| k1.at.saturating_duration_since(k.at) >= Duration::from_millis(100))?;
        Some(turned_deg(&k0.head, &k1.head) / k1.at.saturating_duration_since(k0.at).as_secs_f32().max(1e-3))
    }

    pub fn historical_head(&mut self, at: Instant, now: Instant, head: Option<Matrix34>) {
        if self.history[0].trusted() && !self.tracking_lost && at <= now && now.duration_since(at) <= HISTORY_REACH {
            match self.historical_heads.binary_search_by_key(&at, |p| p.0) {
                Ok(_) => {}
                Err(i) => self.historical_heads.insert(i, (at, head)),
            }
        }
    }

    /// During a press the view can have a hole even with a tracked holder (or
    /// with no holder). Ask for the missing HMD samples while SteamVR still has
    /// them. A future pose, extrapolation or an unverified device cannot fill it.
    pub fn cover_head_gaps(&mut self, now: Instant, mut read: impl FnMut(Instant) -> Option<Matrix34>) {
        if !self.history[0].trusted() || self.tracking_lost { return; }
        let Some(mut left) = now.checked_sub(HISTORY_REACH) else { return };
        let mut times: Vec<_> = self.kept.iter().filter(|k| k.generation == self.generation).map(|k| k.at)
            .chain(self.read_heads.iter().map(|p| p.0)).chain(self.historical_heads.iter().map(|p| p.0))
            .filter(|&t| left <= t && t <= now).collect();
        times.sort_unstable();
        for right in times.into_iter().chain(std::iter::once(now)) {
            if right.duration_since(left) > POSES_DENSE {
                let mut at = left + FILL_STEP;
                while at < right {
                    self.historical_head(at, now, read(at));
                    at += FILL_STEP;
                }
            }
            left = right;
        }
    }

    /// Even the compositor frame's head has dating error. Compare the entire drawing window,
    /// including an excursion that returned to its starting pose before the last poll.
    fn check_eye_window(&self, m: &Measured, date: Option<Instant>) -> Result<(), &'static str> {
        let Some((eyes, began, end)) = m.exposure else { return Ok(()) };
        let from = shifted(date.unwrap_or(began), -DRAWN_EARLIEST_S);
        let to = shifted(date.unwrap_or(end), DRAWN_LATEST_S);
        let undated = eyes == Eyes::Now || (eyes == Eyes::Frame && date.is_none());
        let (meters, degrees) = if undated { (0.002, 0.5) } else { (0.010, 1.2) };
        let near = |a: &Matrix34, b: &Matrix34| apart_m(a, b) <= meters && turned_deg(a, b) <= degrees;
        let mut heads: Vec<_> = self.kept.iter().filter(|k| k.generation == self.generation)
            .map(|k| (k.at, Some(k.head))).chain(self.read_heads.iter().copied()).chain(self.historical_heads.iter().copied()).filter(|(at, _)|
                at.saturating_duration_since(to) <= POSES_DENSE && from.saturating_duration_since(*at) <= POSES_DENSE).collect();
        heads.sort_unstable_by_key(|p| p.0);
        let lo = heads.iter().rposition(|p| p.0 <= from);
        let hi = heads.iter().position(|p| p.0 >= to);
        // Judge observed movement even if another part of the window was not covered.
        let window = &heads[lo.unwrap_or(0)..hi.map_or(heads.len(), |i| i + 1)];
        let mut last = None;
        let mut covered = lo.is_some() && hi.is_some();
        for (i, &(at, head)) in window.iter().enumerate() {
            let Some(head) = head else { covered = false; continue };
            if (undated && !near(&head, &m.head)) || window[..i].iter().filter_map(|p| p.1.as_ref()).any(|p| !near(&head, p)) {
                return Err(HEAD_MOVED);
            }
            covered &= last.is_none_or(|t| at.duration_since(t) <= POSES_DENSE);
            last = Some(at);
        }
        if covered { Ok(()) } else { Err(HEAD_UNCOVERED) }
    }

    /// Our clock's moment of SteamVR's clock time `sys`.
    fn instant_of(&self, sys: f64) -> Option<Instant> {
        let (epoch, seen) = self.clock.as_ref()?;
        let offset = seen.iter().copied().fold(f64::INFINITY, f64::min);
        let s = sys + offset;
        (s.is_finite() && s >= 0.0).then(|| *epoch + Duration::from_secs_f64(s))
    }

    /// Hand off a solved picture when the poses needed by its drawing window can exist.
    /// GPU readback can finish long after the dated frame, or before its lag-adjusted end.
    /// A broken frame clock must not hold subsequent pictures behind it indefinitely.
    fn ready_for_poses(&self, m: &Measured, pose_time: Instant) -> bool {
        let Some((_, _, read_end)) = m.exposure else { return true };
        let date = m.frame_time_s.and_then(|s| self.instant_of(s)).map(|t| shifted(t, self.lag_s()));
        let window_end = shifted(date.unwrap_or(read_end), DRAWN_LATEST_S);
        if pose_time.saturating_duration_since(read_end) >= HISTORY_REACH { return true; }
        if pose_time < window_end { return false; }
        // The overlay's predicted pose may already be beyond the end although the
        // real HMD poll that fills the gap up to it has not happened yet.
        if self.read_heads.back().is_some_and(|(t, _)| *t < window_end) {
            return self.check_eye_window(m, date) != Err(HEAD_UNCOVERED);
        }
        true
    }

    /// The pictures' lag learnt so far (the median), seconds.
    pub fn lag_s(&self) -> f32 {
        if self.lag.is_empty() {
            return 0.0;
        }
        let mut v: Vec<f32> = self.lag.iter().copied().collect();
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    }

    /// The head and hands at `t`, between the turns kept around it.
    fn moment(&self, t: Instant) -> Option<Kept> {
        self.moment_inner(t, false)
    }

    /// Like [`Self::moment`], also interpolating across a continuous holder-change generation boundary
    /// (two adjacent poses <= [`ORIENTATION_GAP`] apart, never across a tracking gap).
    fn moment_any_gen(&self, t: Instant) -> Option<Kept> {
        self.moment_inner(t, true)
    }

    fn moment_inner(&self, t: Instant, across_holder_change: bool) -> Option<Kept> {
        let last = *self.kept.back()?;
        if t >= last.at {
            return (t == last.at).then_some(last);
        }
        let i = self.kept.iter().rposition(|k| k.at <= t)?;
        let (a, b) = (self.kept[i], self.kept[i + 1]);
        if t == a.at { return Some(a); }
        if a.generation != b.generation {
            if !across_holder_change || b.at.saturating_duration_since(a.at) > ORIENTATION_GAP {
                return None;
            }
        }
        let span = b.at.saturating_duration_since(a.at).as_secs_f32();
        let s = if span > 0.0 { t.saturating_duration_since(a.at).as_secs_f32() / span } else { 0.0 };
        let hands = std::array::from_fn(|h| match (a.hands[h], b.hands[h]) {
            (Some(x), Some(y)) => Some(between(&x, &y, s)),
            _ => None,
        });
        Some(Kept { at: t, head: between(&a.head, &b.head, s), hands, holder: a.holder, generation: a.generation })
    }

    fn hand_pose_continuous(&self, t: Instant, h: usize) -> Option<Matrix34> {
        self.moment_any_gen(t).and_then(|k| k.hands[h])
    }

    fn grab_start_pose(&self, h: usize) -> Option<(Instant, Matrix34)> {
        self.kept
            .iter()
            .find(|k| k.generation == self.generation && k.hands[h].is_some())
            .and_then(|k| Some((k.at, k.hands[h]?)))
    }

    /// When the head stood as `head` within the last turns, between two of them: that moment, how far from it the nearest is (degrees) and how
    /// fast the head turned there (degrees a second).
    fn head_moment(&self, head: &Matrix34) -> Option<(Instant, f32, f32)> {
        let newest = self.kept.back()?.at;
        let mut best: Option<(Instant, f32, f32)> = None;
        for i in 0..self.kept.len().saturating_sub(1) {
            let (a, b) = (self.kept[i], self.kept[i + 1]);
            if a.generation != self.generation || b.generation != self.generation || newest.saturating_duration_since(a.at) > HEAD_MATCH_WITHIN {
                continue;
            }
            let ra = rot(&a.head);
            let w = log(mul3(transpose(ra), rot(&b.head)));
            let v = log(mul3(transpose(ra), rot(head)));
            let ww = dot(w, w);
            let s = if ww > 1e-12 { (dot(v, w) / ww).clamp(0.0, 1.0) } else { 0.0 };
            let off = norm(sub(v, w.map(|x| x * s))).to_degrees();
            let dt = b.at.saturating_duration_since(a.at).as_secs_f32().max(1e-4);
            let at = a.at + Duration::from_secs_f32(dt * s);
            if best.is_none_or(|(_, o, _)| off < o) {
                best = Some((at, off, norm(w).to_degrees() / dt));
            }
        }
        best
    }

    /// One picture pair's measure, dated: by its frame's clock time when SteamVR gave it (the lag a turning head taught added), the holding hand
    /// taken as it was then. Undated: the old rule, the head's nearest turn and the hand still around it.
    fn dated(&mut self, m: &Measured, held: Option<usize>) -> Result<Sample, &'static str> {
        // Asked before the camera last changed hands (or was let go, or taken): its picture may show the panel where the old holder had it
        // (Astra 2026-12-06: three undated pictures from before a release voted the old place into the room).
        if m.generation != self.generation {
            return Err("the picture was asked for before the camera changed hands"); // i18n: not shown (diagnostics)
        }
        let by_clock = m.frame_time_s.and_then(|s| self.instant_of(s));
        let Some(clock) = by_clock else {
            self.check_eye_window(m, None)?;
            return self.dated_still(m, held);
        };
        if let Some((by_head, off, speed)) = self.head_moment(&m.head) {
            if speed >= LAG_LEARN_DEG_S && off <= 0.3 {
                let lag = if by_head >= clock { by_head.saturating_duration_since(clock).as_secs_f32() } else { -clock.saturating_duration_since(by_head).as_secs_f32() };
                if lag.abs() < 0.1 {
                    self.lag.push_back(lag);
                    while self.lag.len() > 40 {
                        self.lag.pop_front();
                    }
                }
            }
        }
        let at = shifted(clock, self.lag_s());
        self.check_eye_window(m, Some(at))?;
        let Some(k) = self.moment(at) else { return Err("the picture's moment is not among the poses kept") }; // i18n: not shown (diagnostics)
        if turned_deg(&k.head, &m.head) > HEAD_MATCH_DEG {
            return Err("the head at the picture's moment is not the picture's head"); // i18n: not shown (diagnostics)
        }
        // The hands as they were when VRChat placed the panel it drew: the middle of its measured drawing range before the picture's moment
        // ([`DRAWN_MID_S`]), and a lag learnt from the head on top.
        #[cfg(test)]
        let mid = if self.dated_exactly { 0.0 } else { DRAWN_MID_S };
        #[cfg(not(test))]
        let mid = DRAWN_MID_S;
        let drawn = shifted(at, -self.panel_lag_s);
        // Lying, no hand is needed: the poses at its moment (as before) only tell which hands were still.
        let k = match held {
            Some(_) => self.moment(shifted(drawn, -mid))
                .or_else(|| self.pending_anchor.and_then(|_| self.moment_any_gen(shifted(drawn, -mid))))
                .ok_or("no controller pose at the panel's drawing time")?, // i18n: not shown (diagnostics)
            None => self.moment(drawn).unwrap_or(k),
        };
        // During an unconfirmed grab (`pending_anchor.is_some()`), `m.generation == self.generation` already ensures this look
        // was requested after the grip started. Allowing `k` from just before the lying->grab transition avoids discarding the
        // first ~150 ms of post-grab frames (`DRAWN_MID_S`) needed by `marks_ride_hand` while `hand_window` still guards placements.
        let pre_grab_lying = self.pending_anchor.is_some() && held.is_some() && k.holder.is_none();
        if !pre_grab_lying && (k.generation != self.generation || k.holder != held) {
            return Err("the camera was in another hand at the picture's moment"); // i18n: not shown (diagnostics)
        }
        let hand = match held {
            Some(h) => Some(k.hands[h].ok_or("the holding hand was not tracked")?), // i18n: not shown (diagnostics)
            None => None,
        };
        let panel = hand.map_or(m.frame, |hand| then(&undone(&hand), &m.frame));
        Ok(Sample { panel, unit: m.unit, method: m.method, stereo: m.stereo, at, hand, room: m.frame, hands: k.hands, frame_index: m.frame_index, odd: m.odd, way_up: "", moments: (shifted(drawn, -DRAWN_EARLIEST_S), shifted(drawn, DRAWN_LATEST_S)) })
    }

    /// An undated picture (SteamVR said no frame time): put in the holding hand as it was at the kept turn whose head is the picture's, and only
    /// if the hand was still around then.
    fn dated_still(&mut self, m: &Measured, held: Option<usize>) -> Result<Sample, &'static str> {
        let Some(held) = held else {
            let at = self.kept.back().map_or_else(Instant::now, |k| k.at);
            // Without a clock, the room pose is usable. A moving controller has no known
            // pose at this exposure and cannot establish a grip in the ride classifier.
            let hands = std::array::from_fn(|h| {
                let latest = self.kept.back()?.hands[h]?;
                self.kept.iter().rev().take_while(|k| k.generation == self.generation && at.duration_since(k.at) <= HEAD_MATCH_WITHIN)
                    .all(|k| k.hands[h].is_some_and(|p| apart_m(&p, &latest) <= HAND_STILL_M && turned_deg(&p, &latest) <= HAND_STILL_DEG)).then_some(latest)
            });
            // Its plausible moments, as a held one's: every kept moment of this holding within the head's matching time whose head is the
            // picture's, or near the newest; never before tracking last broke.
            let lo = self.kept.iter().filter(|k| k.generation == self.generation && at.saturating_duration_since(k.at) <= HEAD_MATCH_WITHIN
                && (at.saturating_duration_since(k.at) <= Duration::from_millis(60) || turned_deg(&k.head, &m.head) <= HEAD_MATCH_DEG)).map(|k| k.at).min().unwrap_or(at);
            let lo = self.continuity_since.map_or(lo, |c| lo.max(c).min(at));
            return Ok(Sample { panel: m.frame, unit: m.unit, method: m.method, stereo: m.stereo, at, hand: None, room: m.frame, hands, frame_index: m.frame_index, odd: m.odd, way_up: "", moments: (lo, at) });
        };
        if self.generation != 0 && !m.frame_index.zip(self.pass_frame).is_some_and(|(id, fence)| (id.wrapping_sub(fence) as i32) > 0) {
            return Err("waiting for an exposure dated after the hand-off"); // i18n: not shown (diagnostics)
        }
        let newest = self.kept.back().map(|k| k.at);
        let recent = |k: usize| self.kept[k].generation == self.generation && newest.is_some_and(|n| n.saturating_duration_since(self.kept[k].at) <= HEAD_MATCH_WITHIN);
        let Some(i) = (0..self.kept.len()).rev().filter(|&k| recent(k)).min_by(|&a, &b| turned_deg(&self.kept[a].head, &m.head).total_cmp(&turned_deg(&self.kept[b].head, &m.head))) else {
            return Err("no head kept"); // i18n: not shown (diagnostics)
        };
        let Kept { at, head, hands, .. } = self.kept[i];
        if turned_deg(&head, &m.head) > HEAD_MATCH_DEG {
            return Err("the picture's head matches none of the last half second's"); // i18n: not shown (diagnostics)
        }
        if hands[held].is_none() {
            return Err("the holding hand was not tracked"); // i18n: not shown (diagnostics)
        }
        // Every plausible exposure must imply the same grip. Also withhold the other
        // controller from the holder vote if its pose differs between those moments.
        let plausible = self.kept.iter().enumerate().filter(|(i, k)| recent(*i) && (
            (if k.at > at { k.at - at } else { at - k.at }) <= Duration::from_millis(60)
            || turned_deg(&k.head, &m.head) <= HEAD_MATCH_DEG
        ));
        let drawing_pose = |t| self.moment(shifted(t, -self.panel_lag_s)).filter(|k| k.generation == self.generation);
        let hands = std::array::from_fn(|h| {
            let hand = drawing_pose(at)?.hands[h]?;
            plausible.clone().all(|(_, k)| drawing_pose(k.at).and_then(|k| k.hands[h])
                .is_some_and(|p| apart_m(&p, &hand) <= HAND_STILL_M && turned_deg(&p, &hand) <= HAND_STILL_DEG)).then_some(hand)
        });
        let (lo, hi) = plausible.clone().fold((at, at), |(lo, hi), (_, k)| (lo.min(k.at), hi.max(k.at)));
        let Some(hand) = hands[held] else {
            self.moving += 1;
            return Err("the picture has several possible hand poses: waiting for a dated frame or a still hand"); // i18n: not shown (diagnostics)
        };
        Ok(Sample { panel: then(&undone(&hand), &m.frame), unit: m.unit, method: m.method, stereo: m.stereo, at, hand: Some(hand), room: m.frame, hands, frame_index: m.frame_index, odd: m.odd, way_up: "", moments: (shifted(lo, -self.panel_lag_s), shifted(hi, -self.panel_lag_s)) })
    }

    fn oriented_sample(&mut self, m: &Measured, held: Option<usize>) -> Result<Sample, &'static str> {
        let mut s = self.dated(m, held)?;
        if let Some(anchor) = self.pending_anchor {
            if m.method != Method::Marks {
                return Err("waiting for the camera marks to confirm the pickup"); // i18n: not shown (diagnostics)
            }
            if !s.odd && turned_deg(&s.room, &anchor) > LYING_SAME_DEG {
                return Err("the unconfirmed grip cannot orient four corners: waiting for the fifth mark"); // i18n: not shown (diagnostics)
            }
        }
        if m.method == Method::Marks {
            if self.tracking_lost {
                return Err("waiting for headset and holding controller tracking"); // i18n: not shown (diagnostics)
            }
            if self.continuity_since.is_some_and(|t| s.at < t) {
                return Err("the picture predates a tracking gap or hand-off"); // i18n: not shown (diagnostics)
            }
            if s.odd {
                s.way_up = "the fifth mark"; // i18n: not shown (diagnostics)
            } else {
                if let Some((at, pose)) = self.direction {
                    if s.at >= at && (turned_deg(&s.panel, &pose) > 35.0 || apart_m(&s.panel, &pose) > 0.10) {
                        self.clear_direction();
                    }
                }
                // Which way up four corners are: in the grip the fifth mark oriented (followed continuously), within moments of the fifth mark, or,
                // lying, where the fifth mark saw it: the corners in the room within a few mm and degrees of that pose, and no hand gripped or held
                // it since ([`Reposition::gripped`], a holder change: a panel turned half round in place shows the same corners).
                s.way_up = match self.direction {
                    Some((at, pose)) if s.at >= at => {
                        if held.is_some() {
                            "held since the fifth mark" // i18n: not shown (diagnostics)
                        } else if s.at.duration_since(at) <= ORIENTATION_GAP {
                            "the fifth mark moments before" // i18n: not shown (diagnostics)
                        } else if apart_m(&s.panel, &pose) <= LYING_SAME_M && turned_deg(&s.panel, &pose) <= LYING_SAME_DEG {
                            "lying untouched where the fifth mark saw it" // i18n: not shown (diagnostics)
                        } else {
                            ""
                        }
                    }
                    _ => "",
                };
                if s.way_up.is_empty() {
                    return Err("four corners without a recent matching pose: waiting for the fifth mark"); // i18n: not shown (diagnostics)
                }
            }
            if (s.odd || held.is_some()) && self.direction.is_none_or(|(at, _)| s.at >= at) {
                self.set_direction(s.at, s.panel);
            }
        }
        Ok(s)
    }

    /// One look of the press under way: what it saw, whatever it measured.
    pub fn looked(&mut self, marks: [usize; 2], markers_left: usize, panel: bool) {
        if self.measuring.is_none() {
            return;
        }
        let l = &mut self.looks;
        l.n += 1;
        l.markers_all += u32::from(markers_left == 4);
        l.marks_any += u32::from(marks[0] + marks[1] > 0);
        l.marks_most = l.marks_most.max(marks[0]).max(marks[1]);
        l.panel_seen += u32::from(panel);
    }

    /// One picture pair's measure for the press.
    pub fn measured(&mut self, m: &Measured) -> Result<(), &'static str> {
        let Some(measuring) = self.measuring else { return Err("not measuring") }; // i18n: not shown (diagnostics)
        if m.frame_index.is_some() && self.samples.iter().any(|s| s.frame_index == m.frame_index) {
            return Err("a compositor frame already measured: one frame is one vote"); // i18n: not shown (diagnostics)
        }
        let sample = self.oriented_sample(m, measuring.held).inspect_err(|&why| {
            self.head_moved |= why == HEAD_MOVED;
        })?;
        self.samples.push(sample);
        Ok(())
    }

    /// Record a high-confidence stereo 5-mark observation for optical grab confirmation (`marks_ride_hand`),
    /// independent of `check_eye_window`'s 1.2°/140 ms head-stillness placement gate. Placement votes in
    /// `Keeper::decide` continue to require full `oriented_sample` / `check_eye_window` validation.
    pub fn observe_carry_mark(&mut self, keeper: &mut Keeper, m: &Measured, held: Option<usize>) {
        if m.method != Method::Marks || !m.stereo || !m.odd || self.tracking_lost || m.generation != self.generation {
            return;
        }
        let Some(frame_index) = m.frame_index else { return };
        if !keeper.grab_reader.accepts_exposure(m) {
            return;
        }
        let at = match m.frame_time_s.and_then(|s| self.instant_of(s)) {
            Some(clock) => {
                let at = shifted(clock, self.lag_s());
                let Some(k) = self.moment_any_gen(at) else { return };
                if turned_deg(&k.head, &m.head) > HEAD_MATCH_DEG {
                    return;
                }
                at
            }
            None => {
                let Some(k) = self.kept.back() else { return };
                if turned_deg(&k.head, &m.head) > HEAD_MATCH_DEG {
                    return;
                }
                k.at
            }
        };
        match held {
            None => {
                keeper.last_lying_mark = Some((at, m.frame));
            }
            Some(_) if self.pending_anchor.is_some() => {
                if keeper.carry_probes.iter().any(|p| p.frame_index == frame_index) {
                    return;
                }
                if keeper.carry_probes.len() >= 64 {
                    // Always preserve index 0 (earliest post-grab probe) and evict the oldest middle probe.
                    keeper.carry_probes.remove(1);
                }
                keeper.carry_probes.push(CarryProbe { at, room: m.frame, frame_index });
            }
            Some(_) => {}
        }
    }

    /// One picture pair's measure for the [`Keeper`] (the copy held by `held`, or lying), dated as a press's.
    pub fn kept_measure(&mut self, keeper: &mut Keeper, now: Instant, m: &Measured, held: Option<usize>) -> Result<(), &'static str> {
        self.observe_carry_mark(keeper, m, held);
        if !keeper.grab_reader.accepts_exposure(m) {
            return Err("the picture predates the current grab search"); // i18n: not shown (diagnostics)
        }
        if m.frame_index.is_some() && keeper.samples.iter().any(|(.., s)| s.frame_index == m.frame_index) {
            return Err("a compositor frame already measured: one frame is one vote"); // i18n: not shown (diagnostics)
        }
        let before = (self.direction, self.direction_sets, self.direction_clears);
        let sample = self.oriented_sample(m, held)?;
        self.roll_back_way_up(before);
        let since = keeper.grab_reader.since;
        keeper.samples.retain(|(arrival, _, s)| self.continuity_since.is_none_or(|t| s.at >= t)
            && since.is_none_or(|t| *arrival >= t));
        keeper.add(now, held, sample);
        Ok(())
    }

    /// Whether the press is over, and how. Over as soon as [`AGREEING`] measures by N4N0's marks agree, or at [`MEASURE_AT_MOST`] (from the press,
    /// or from the camera changing hands) with two that do. VRChat's outline alone never puts it: on the owner's computer it took 0.36 s an eye
    /// and agreed too rarely (session of 2026-12-05).
    /// Whether a vote may count for where the panel is (round 8, Astra): lying, it is in the room and needs no hand. Held, the panel in the room
    /// as the holding hand carried it must stay within [`AGREE_M`] / [`AGREE_DEG`] of where the vote put it (the hand at [`DRAWN_MID_S`]) over
    /// every kept pose of its plausible moments ([`DRAWN_EARLIEST_S`] before its dating to [`DRAWN_LATEST_S`] after), in this holding, those
    /// poses at most [`POSES_DENSE`] apart: the vote is then that near the panel whenever in its window it was drawn (round 9: the excursion
    /// rule's 2 mm over 40 ms either way passed votes up to 52 mm off on turn11's sweeps). Poses missing at either end or another holding:
    /// unknown, never still; the later end not kept yet: not yet.
    fn steadiness(&self, s: &Sample, held: Option<usize>) -> Steady {
        let Some(h) = held else { return if self.room_dated(s) { Steady::Room } else { Steady::Unknown(UNKNOWN_EARLIER) } };
        #[cfg(test)]
        if self.dated_exactly {
            return Steady::Still;
        }
        let (Some(hand), Some(newest)) = (s.hand, self.kept.back()) else { return Steady::Unknown("no hand at its moment") }; // i18n: not shown (diagnostics)
        let (from, to) = s.moments;
        if newest.at < to {
            return Steady::NotYet;
        }
        let poses = match self.hand_window(h, from, to) {
            Ok(poses) => poses,
            Err(why) => return why,
        };
        let voted = then(&hand, &s.panel);
        let mut worst = (0.0f32, 0.0f32);
        for (_, p) in poses {
            let at = then(&p, &s.panel);
            worst = (worst.0.max(apart_m(&at, &voted)), worst.1.max(turned_deg(&at, &voted)));
        }
        if worst.0 <= AGREE_M && worst.1 <= AGREE_DEG { Steady::Still } else { Steady::Moved }
    }

    /// The live controller poses bracketing this window, with any independently verified history in between.
    fn hand_window(&self, h: usize, from: Instant, to: Instant) -> Result<Vec<(Instant, Matrix34)>, Steady> {
        let first = self.kept.iter().rposition(|k| k.at <= from).ok_or(Steady::Unknown(UNKNOWN_EARLIER))?;
        let last = self.kept.iter().position(|k| k.at >= to).ok_or(Steady::NotYet)?;
        let mut poses: Vec<_> = self.kept.range(first..=last).map(|k| (k.at, k.hands[h], k.generation)).collect();
        poses.extend(self.inserts[h].iter().filter(|p| p.0 > self.kept[first].at && p.0 < self.kept[last].at).map(|&(at, p, g)| (at, Some(p), g)));
        poses.sort_unstable_by_key(|p| p.0);
        let start = poses.partition_point(|p| p.0 <= from).saturating_sub(1);
        let end = poses.partition_point(|p| p.0 < to);
        let poses = &poses[start..=end];
        if poses.iter().any(|p| p.2 != self.generation) {
            return Err(Steady::Unknown("its window reaches before the camera's last change of holding")); // i18n: not shown (diagnostics)
        }
        if poses.windows(2).any(|w| w[1].0.duration_since(w[0].0) > POSES_DENSE) {
            return Err(Steady::Unknown("the hand's poses over 25 ms apart in its window")); // i18n: not shown (diagnostics)
        }
        poses.iter().map(|&(at, hand, _)| hand.map(|p| (at, p)).ok_or(Steady::Unknown("the hand untracked in its window"))).collect() // i18n: not shown (diagnostics)
    }

    /// Possible grips for one picture, spanning each pair of tracked poses across its drawing window.
    /// Include the travel between samples: a common grip can occur between two polls.
    fn possible_grips(&self, vote: &Sample, h: usize) -> Option<Vec<GripSpan>> {
        let (from, to) = vote.moments;
        let poses = self.hand_window(h, from, to).ok()?;
        let mut spans = Vec::new();
        for (i, &(_, a)) in poses.iter().enumerate() {
            let b = poses[(i + 1).min(poses.len() - 1)].1;
            let middle = between(&a, &b, 0.5);
            let grip = then(&undone(&middle), &vote.room);
            let turn = turned_deg(&a, &b) * 0.5;
            let radius = apart_m(&a, &b) * 0.5 + norm(col(&grip, 3)) * turn.to_radians();
            spans.push(GripSpan { grip, radius, turn });
        }
        Some(spans)
    }

    /// Whether a room placement holds (Astra's verify, c: a holder believed wrongly gone or a pickup missed keeps the hand unknown). For each
    /// tracked hand that came within [`NEAR_HAND_M`] of the panel between the votes' earliest plausible moment and `until` (the placement's
    /// application) and would have carried it farther than the votes agree ([`AGREE_M`] / [`AGREE_DEG`]): the votes must disprove it held
    /// the panel, two of them whose moments' hand poses would have carried it apart by more than they agree while the panel stayed. Else it
    /// may have carried it (Astra: pictures dated 100/111/122 ms drawn at 60/71/82 ms while the hand set off at 1 m/s): moved. A hand
    /// farther cannot carry it; no hand tracked, none can. Votes whose moments are not all kept are not judged here ([`Reposition::steadiness`]).
    fn room_holds(&self, votes: &[Sample], until: Instant) -> Steady {
        let Some(from) = votes.iter().map(|s| s.moments.0).min() else { return Steady::Room };
        let Some(newest) = votes.iter().max_by_key(|s| s.at) else { return Steady::Room };
        let panel = newest.room;
        let apart = |a: &Matrix34, b: &Matrix34| apart_m(&then(b, &then(&undone(a), &panel)), &panel) > AGREE_M || turned_deg(a, b) > AGREE_DEG;
        let mut by_time: Vec<&Sample> = votes.iter().collect();
        by_time.sort_unstable_by_key(|s| s.at);
        for h in 0..2 {
            let poses: Vec<(Instant, Matrix34)> = self.kept.iter().filter(|k| k.at >= from && k.at <= until).filter_map(|k| Some((k.at, k.hands[h]?)))
                .chain(self.inserts[h].iter().filter(|p| p.0 >= from && p.0 <= until && p.2 == self.generation).map(|p| (p.0, p.1))).collect();
            let Some(&(_, first)) = poses.first() else { continue };
            if !poses.iter().any(|(_, p)| apart_m(p, &panel) < NEAR_HAND_M) || !poses.iter().any(|(_, p)| apart(&first, p)) {
                continue;
            }
            // Two complete windows disprove this hand only if their possible panel-in-hand
            // poses cannot share any grip. Each picture has its own measured room pose.
            let windows: Vec<_> = votes.iter().filter_map(|s| self.possible_grips(s, h)).collect();
            let disproved = windows.iter().enumerate().any(|(i, a)| {
                windows[i + 1..].iter().any(|b| a.iter().all(|p| b.iter().all(|q| p.disjoint(q))))
            });
            if disproved {
                continue;
            }
            // A resting human hand near a dropped camera often sways 5-12 mm / 1.2-3 deg over a second —
            // past `AGREE_M`/`AGREE_DEG` yet inside `GripSpan::disjoint` (and prediction-jitter gaps can
            // also empty `possible_grips`). When at least 6 `Method::Marks` votes span >= 300 ms (>2x the
            // drawing window) while staying tightly stationary in the room (<= 2.5 mm / 0.5 deg), and hand `h`
            // stays within gentle resting sway across that suffix and after the newest picture, it is not
            // carrying the camera away.
            const RESTING_VOTES: usize = 6;
            let resting_beside_stationary = by_time.len() >= RESTING_VOTES && (0..=by_time.len() - RESTING_VOTES).any(|start_idx| {
                let suffix = &by_time[start_idx..];
                if newest.at.saturating_duration_since(suffix[0].at) < Duration::from_millis(300)
                    || !suffix.iter().all(|s| s.method == Method::Marks)
                {
                    return false;
                }
                let rooms: Vec<Matrix34> = suffix.iter().map(|s| s.room).collect();
                let (room_m, room_deg) = spread(&rooms);
                if room_m > 0.0025 || room_deg > 0.5 {
                    return false;
                }
                let suffix_from = suffix.iter().map(|s| s.moments.0).min().unwrap_or(from);
                let mut sub: Vec<(Instant, Matrix34)> = poses.iter().copied().filter(|(t, _)| *t >= suffix_from).collect();
                sub.sort_unstable_by_key(|p| p.0);
                if sub.len() < 2 || sub.windows(2).any(|w| w[1].0.duration_since(w[0].0) > ORIENTATION_GAP) {
                    return false;
                }
                let grip = then(&undone(&sub[0].1), &panel);
                let carried: Vec<Matrix34> = sub.iter().map(|(_, p)| then(p, &grip)).collect();
                let (travel, turn) = spread(&carried);
                if travel > RIDE_MOVED_M || turn > RIDE_MOVED_DEG {
                    return false;
                }
                let tail: Vec<Matrix34> = sub.iter().filter(|(t, _)| *t >= newest.at).map(|(_, p)| then(p, &grip)).collect();
                let (tail_m, tail_deg) = spread(&tail);
                tail_m <= RIDE_RIGID_M && tail_deg <= RIDE_RIGID_DEG
            });
            if !resting_beside_stationary {
                return Steady::Moved;
            }
        }
        Steady::Room
    }

    /// A hand can move early in a long press, then stop beside a stationary panel.
    /// Test just the newest consecutive pictures once both controllers have complete
    /// coverage through application. Any nearby hand must be unable to carry the
    /// measured panel outside the agreement bounds anywhere in that whole interval.
    fn settled_room(&self, marks: &[Sample], now: Instant) -> Option<Agreed> {
        let recent = marks.get(marks.len().checked_sub(AGREEING)?..)?;
        let a = agreeing(recent).filter(|a| a.votes.len() == AGREEING)?;
        let from = recent.iter().map(|s| s.moments.0).min()?;
        let to = recent.iter().map(|s| s.moments.1).max()?.max(now);
        for h in 0..2 {
            let poses = self.hand_window(h, from, to).ok()?;
            if poses.iter().any(|(_, p)| apart_m(p, &a.panel) < NEAR_HAND_M) {
                let grip = then(&undone(&poses.first()?.1), &a.panel);
                let carried: Vec<_> = poses.iter().map(|(_, p)| then(p, &grip)).collect();
                let (travel, turn) = spread(&carried);
                if travel > AGREE_M || turn > AGREE_DEG { return None; }
            }
        }
        Some(a)
    }

    /// A room vote can be judged by [`Reposition::room_holds`]: no hand tracked in the poses kept, or they reach back over its moments.
    fn room_dated(&self, s: &Sample) -> bool {
        !self.kept.iter().any(|k| k.hands.iter().any(Option::is_some)) || self.kept.front().is_some_and(|k| k.at <= s.moments.0)
    }

    /// Whether hand `h` carried the panel (`grip` in its frame) farther than a vote may be off ([`AGREE_M`] / [`AGREE_DEG`]) within one vote's
    /// window of moments ([`DRAWN_EARLIEST_S`] + [`DRAWN_LATEST_S`]): any two kept poses of it that far apart or nearer, the later in
    /// `since..now`, in this holding: positive evidence that it moved too much to place. Every pair, not one pose against the pose a window
    /// before (a pose missing there left a hand carried at 0.7 m/s unjudged). No kept poses of it: not carried.
    fn carried_fast(&self, h: usize, since: Instant, now: Instant, grip: &Matrix34) -> bool {
        let window = Duration::from_secs_f32(DRAWN_EARLIEST_S + DRAWN_LATEST_S);
        let from = since.checked_sub(window).unwrap_or(since);
        let poses: Vec<(Instant, Matrix34)> = self
            .kept
            .iter()
            .filter(|k| k.generation == self.generation && k.at >= from && k.at <= now)
            .filter_map(|k| Some((k.at, then(&k.hands[h]?, grip))))
            .collect();
        poses.iter().enumerate().any(|(i, (ta, pa))| {
            poses[i + 1..]
                .iter()
                .take_while(|(tb, _)| tb.saturating_duration_since(*ta) <= window)
                .any(|(tb, pb)| *tb >= since && (apart_m(pa, pb) > AGREE_M || turned_deg(pa, pb) > AGREE_DEG))
        })
    }

    pub fn decide(&mut self, now: Instant) -> Option<Outcome> {
        let m = self.measuring?;
        let late = now >= m.deadline;
        let marks: Vec<Sample> = self.samples.iter().filter(|s| s.method == Method::Marks).copied().collect();
        // Taken in the frame the pictures say the panel rides when that is not the holder believed (round 3: a stale "lying" while carried).
        let said = rides(&marks);
        let (held, marks) = match corrected_holder(said, m.held) {
            Some(held) => (held, marks.iter().filter_map(|s| s.in_frame(held)).collect()),
            None => (m.held, marks),
        };
        // Votes that agree place it, never three picked out of a scattered field (round 8): carried at 0.7 m/s, turn9's votes lay along a line
        // 12-20 mm long and the three nearest their median put the panel 11.7 and 21.1 mm off its grip, while every still press's votes stayed
        // within 1.6 mm of their consensus (AGREE_M is 4 mm). Either the newest three or more all agree (a moving hand slowed), or all of them do
        // but one (a misread picture outvoted). Otherwise the press looks to the end of its window, then asks for the camera to be held still.
        // Never fewer than three: two late votes agreed at 18 mm off on turn9's press 25.
        // Only votes of a panel steady enough for its picture's dating vote (round 8): turn9's carried press 23 put three newest votes that
        // agreed within 4 mm 30 mm off its grip, all dated alike at speed. What the dating may be off by, times the speed, must stay under
        // the agreement tolerance.
        let judged: Vec<(Sample, Steady)> = marks.into_iter().map(|s| (s, self.steadiness(&s, held))).collect();
        let fast = judged.iter().filter(|(_, st)| *st == Steady::Moved).count();
        let marks: Vec<Sample> = judged.iter().filter(|(_, st)| matches!(st, Steady::Room | Steady::Still)).map(|(s, _)| *s).collect();
        let full = agreeing(&marks);
        let newest = newest_agreeing(&marks);
        let count = full.as_ref().map_or(0, |a| a.votes.len()).max(newest.as_ref().map_or(0, |a| a.votes.len()));
        let chosen = newest.filter(|a| a.votes.len() >= AGREEING).or_else(|| {
            full.filter(|a| a.votes.len() >= AGREEING && a.votes.len() + 1 >= marks.len())
        });
        let mut unknown: Vec<(&'static str, usize)> = Vec::new();
        for (_, st) in &judged {
            if let Steady::Unknown(why) = st {
                match unknown.iter_mut().find(|(w, _)| w == why) {
                    Some((_, n)) => *n += 1,
                    None => unknown.push((why, 1)),
                }
            }
        }
        let tally = Tally {
            agreeing: count,
            counted: marks.len(),
            moved: fast,
            not_yet: judged.iter().filter(|(_, st)| *st == Steady::NotYet).count(),
            unknown,
        };
        // In the room only while no hand near it moved since its pictures' moments (an unknown holder stays unknown).
        let room = match &chosen {
            Some(a) if held.is_none() || self.pending_anchor.is_some() => self.room_holds(&a.votes, now),
            _ => Steady::Room,
        };
        let chosen = if room == Steady::Room { chosen } else if held.is_none() { self.settled_room(&marks, now) } else { None };
        if let Some(a) = chosen.filter(|_| held.is_some() || said != Rides::Unresolved) {
            self.measuring = None;
            if held != m.held {
                // The holder believed was wrong: the way up it was told in may be too.
                self.clear_direction();
            }
            if a.stereo * 2 > a.votes.len() { self.width_measured(a.unit); }
            if self.direction.is_some() {
                // The way up the votes were told in, at the pose they agreed on (not one vote's); kept once the placement is applied.
                self.set_direction(a.at, a.panel);
            }
            self.pending_way_up = Some(m.way_up_before);
            self.tally = Some(tally);
            return Some(Outcome::Put { held, panel: a.panel, unit: a.unit, pictures: a.votes.len(), by: Method::Marks, stereo: a.stereo, at: a.at, hand: a.hand, burst: m.burst, rides: said });
        }
        if late {
            self.measuring = None;
            // Nothing placed: what its looks told of the way up is unconfirmed (Astra round 8: it seeded later presses).
            self.roll_back_way_up(m.way_up_before);
            // "Hold it still" only on positive evidence that the holding hand moved (Astra's verify: scatter with a still hand is the
            // pictures'): votes that moved, undated pictures between moving hand poses, the holding hand carrying the panel more than a
            // vote's dating may cost, a hand near a panel placed in the room. The grip: the newest vote's, else the copy's.
            let carried = held.is_some_and(|h| {
                let first = self.kept.iter().find(|k| k.generation == self.generation && k.at >= m.since).and_then(|k| k.hands[h]);
                let grip = self.samples.last().filter(|s| s.hand.is_some()).map(|s| s.panel).or_else(|| first.map(|f| then(&undone(&f), &m.frame)));
                grip.is_some_and(|g| self.carried_fast(h, m.since, now, &g))
            });
            let room_moved = held.is_none() && self.room_holds(&marks, now) == Steady::Moved;
            // Votes there were, and not one could be judged (turn13's press 15: the overlay's own turns stalled, every vote Unknown): only the
            // poses that were kept can say "hold still", showing the hand moving beyond the still bound; gaps or a still hand: "try again"
            // (the orchestrator, 2026-12-07: Moving needs positive motion evidence).
            let none_judged = tally.counted == 0 && fast == 0 && !tally.unknown.is_empty();
            let moved = if none_judged { carried || room_moved } else { (self.moving > 0 && self.samples.len() < 2) || fast > 0 || carried || room_moved };
            let why = if moved || self.head_moved { Missed::Moving } else { Missed::NotFound };
            if !m.burst {
                self.said = Some((now, Shown::Missed(why)));
            }
            self.tally = Some(tally);
            return Some(Outcome::Missed(why));
        }
        None
    }

    pub fn is_tracking_lost(&self) -> bool {
        self.tracking_lost
    }

    /// How long since the last press.
    pub fn took(&self, now: Instant) -> Duration {
        self.began.map_or(Duration::ZERO, |at| now.saturating_duration_since(at))
    }

    /// The result, said once applied: by how far the tools moved, and how the panel was found.
    pub fn done(&mut self, now: Instant, by_m: f32, deg: f32, by: Method) {
        self.said = Some((now, Shown::Done { by_mm: (by_m * 1000.0).round() as u32, deg_tenths: (deg * 10.0).round() as u32, by, fade: 0 }));
    }

    /// What shows now.
    pub fn shown(&self, now: Instant) -> Shown {
        match self.said {
            Some((_, Shown::Measuring)) if self.measuring.is_some_and(|m| !m.burst) => Shown::Measuring,
            // "Repositioned" for about 2 s, its last part fading back into the quiet pill.
            Some((at, Shown::Done { by_mm, deg_tenths, by, .. })) => {
                let t = now.saturating_duration_since(at);
                if t >= DONE_FOR {
                    return Shown::Idle;
                }
                let into = t.saturating_sub(DONE_FOR - FADE_FOR).as_secs_f32() / FADE_FOR.as_secs_f32();
                let fade = if into <= 0.0 { 0 } else { (1 + (into * (FADE_STEPS - 1) as f32) as u8).min(FADE_STEPS - 1) };
                Shown::Done { by_mm, deg_tenths, by, fade }
            }
            Some((at, s)) if !matches!(s, Shown::Measuring) && now.saturating_duration_since(at) < SAID_FOR => s,
            _ => Shown::Idle,
        }
    }

    /// How long ago what shows was said (for its fading).
    pub fn said_since(&self, now: Instant) -> Option<Duration> {
        self.said.map(|(at, _)| now.saturating_duration_since(at))
    }
}

/// A measure's result for whoever follows the camera (`camera-follow`'s ride): every press's and burst's, applied or not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Measure {
    /// Where VRChat's panel was: `panel` in the hand `held` held it with at the newest agreeing picture's moment `at` (that hand's pose then:
    /// `hand`), or in the room when lying (`hand` none); `room` is the panel in the room at that moment, `unit` its metres a unit, `pictures`
    /// agreed (`stereo` of them by both eyes), `took` from the ask, `burst` when asked by a burst (a press's is applied by Reposition itself).
    /// `rides`: which hand the pictures themselves say carries the panel (rigid to it while it moved in the room), or that it stayed put while
    /// the hands marked moved; when that contradicted the holder believed at the ask, `held` (and `panel`, `hand`) are the pictures' one, so a
    /// ride that believed "lying" while it was carried can take the camera back into the hand.
    Put { number: u32, at: Instant, held: Option<usize>, hand: Option<Matrix34>, panel: Matrix34, room: Matrix34, unit: f32, pictures: usize, stereo: usize, took: Duration, burst: bool, rides: Rides },
    /// Nothing measured, and why (a burst asked while one runs is that one: no result of its own).
    Missed { number: u32, why: Missed, burst: bool },
}

/// Measures that agree: how many, their mean (place, turn) and unit, how many were by both eyes, and the newest one's moment and hand.
#[derive(Debug)]
struct Agreed {
    votes: Vec<Sample>,
    panel: Matrix34,
    unit: f32,
    stereo: usize,
    at: Instant,
    hand: Option<Matrix34>,
}

/// The largest set of measures within [`AGREE_M`] and [`AGREE_DEG`] of their median.
fn agreeing(samples: &[Sample]) -> Option<Agreed> {
    if samples.is_empty() {
        return None;
    }
    let median = |k: usize| {
        let mut v: Vec<f32> = samples.iter().map(|s| s.panel.m[k][3]).collect();
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let middle = [median(0), median(1), median(2)];
    // The turn: the sample nearest the median place, then all those near both.
    let pivot = samples.iter().min_by(|a, b| norm(sub(col(&a.panel, 3), middle)).total_cmp(&norm(sub(col(&b.panel, 3), middle))))?;
    let close: Vec<Sample> = samples.iter().copied().filter(|s| norm(sub(col(&s.panel, 3), middle)) <= AGREE_M && turned_deg(&s.panel, &pivot.panel) <= AGREE_DEG).collect();
    if close.is_empty() {
        return None;
    }
    let n = close.len() as f32;
    let at: [f32; 3] = std::array::from_fn(|i| close.iter().map(|s| s.panel.m[i][3]).sum::<f32>() / n);
    // Mean turn: the mean of small turns about the pivot's.
    let base = rot(&pivot.panel);
    let w: [f32; 3] = close.iter().map(|s| log(mul3(transpose(base), rot(&s.panel)))).fold([0.0; 3], |a, b| std::array::from_fn(|i| a[i] + b[i] / n));
    let unit = close.iter().map(|s| s.unit).sum::<f32>() / n;
    let newest = close.iter().max_by_key(|s| s.at)?;
    Some(Agreed { panel: with_rot(mul3(base, exp(w)), at), unit, stereo: close.iter().filter(|s| s.stereo).count(), at: newest.at, hand: newest.hand, votes: close })
}

/// The newest votes that all agree: the longest run back from the newest vote (by its picture's moment) in which every vote lies within
/// [`AGREE_M`] and [`AGREE_DEG`] of the run's median. A press's votes are never cherry-picked out of a scattered field.
fn newest_agreeing(samples: &[Sample]) -> Option<Agreed> {
    let mut by_time = samples.to_vec();
    by_time.sort_by_key(|s| s.at);
    // Every run of the newest three or more, longest first: a shorter one failing says nothing of a longer one, its median moves (Astra round
    // 8: -18, +18, 0, -3, +3 mm broke at the newest two and never tried the newest three).
    (0..=by_time.len().saturating_sub(AGREEING)).find_map(|start| agreeing(&by_time[start..]).filter(|a| a.votes.len() == by_time.len() - start))
}

/// A vote whose earliest drawing moment is older than every pose kept ([`Reposition::steadiness`]).
const UNKNOWN_EARLIER: &str = "no poses kept from its earliest drawing moment"; // i18n: not shown (diagnostics)
const HEAD_UNCOVERED: &str = "head tracking did not cover the picture's drawing window"; // i18n: not shown (diagnostics)

/// What a vote's moment says of it ([`Reposition::steadiness`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Steady {
    /// Lying: in the room, no hand to read.
    Room,
    Still,
    Moved,
    /// The holding hand's poses over its plausible moments are not all kept in this holding: it cannot count (why, for the press's record).
    Unknown(&'static str),
    /// The later end of its moments is not kept yet.
    NotYet,
}

// ---- keeping the tools on the panel while Translate or the QR code mode is on --------------------------------------------------------------

/// Whether the copy is kept on the panel: where Reposition is offered, while the camera's Translate is on, a QR code's page is open over it,
/// or its QR code mode looks for a code (from the moment it is turned on, not only once a code opened a page: Astra 2026-12-06).
pub fn keep_wanted(offered: bool, translate: bool, page_up: bool, qr_looking: bool) -> bool {
    offered && (translate || page_up || qr_looking)
}

/// Keep measuring through the movement of setting the camera down, and for a few seconds after (batch 1213, the owner: "for a few seconds
/// after dropping the camera"). Also how long the marks are read after VRChat's camera opened ([`super::vr`]'s spawn reading).
pub const AFTER_RELEASE: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct GrabWindow {
    held: bool,
    released: Option<Instant>,
}

impl GrabWindow {
    pub fn active(&mut self, now: Instant, held: bool) -> bool {
        if held {
            self.released = None;
        } else if self.held {
            self.released = Some(now);
        }
        self.held = held;
        held || self.released.is_some_and(|at| now.duration_since(at) < AFTER_RELEASE)
    }
}

/// How often the [`Keeper`]'s reader looks: ten times a second at most.
pub const KEEP_EVERY: Duration = Duration::from_millis(100);
/// A short burst after a grab, set-down or change, so the first three frames
/// do not have to span two of the background keeper's 100 ms intervals.
pub const GRAB_EVERY: Duration = Duration::from_millis(40);
const GRAB_SEARCH_FOR: Duration = Duration::from_secs(2);
const GRAB_RETRY: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug)]
pub struct GrabView {
    pub held: Option<usize>,
    /// The tools in the holder's frame, or in the room after release.
    pub copy: Matrix34,
    pub unit: f32,
    pub head: Matrix34,
    pub hands: [Option<Matrix34>; 2],
}

impl GrabView {
    fn changed(&self, next: &Self, aligned: bool) -> bool {
        let changed_hand = |h: usize| match (&self.hands[h], &next.hands[h]) {
            (Some(a), Some(b)) => a.m != b.m && (apart_m(a, b) > 0.015 || turned_deg(a, b) > 4.0),
            (a, b) => a.is_some() != b.is_some(),
        };
        self.held != next.held || (self.copy.m != next.copy.m && (apart_m(&self.copy, &next.copy) > KEEP_MOVE_M
            || turned_deg(&self.copy, &next.copy) > KEEP_MOVE_DEG))
            || width_m((self.unit - next.unit).abs()) * 0.5 > KEEP_MOVE_M
            || self.held.is_some_and(changed_hand)
            || (!aligned && (changed_hand(0) || changed_hand(1) || apart_m(&self.head, &next.head) > 0.015
                || turned_deg(&self.head, &next.head) > 4.0))
    }
}

#[derive(Clone, Debug, Default)]
pub struct GrabReader {
    since: Option<Instant>,
    parked: Option<(GrabView, Option<Instant>)>,
}

impl GrabReader {
    /// An aligned grip needs no repeated eye read. An obstructed camera gets
    /// another chance as soon as the view changes, or occasionally while still.
    pub fn looking(&mut self, now: Instant, view: GrabView) -> bool {
        if let Some((old, retry)) = self.parked {
            if !old.changed(&view, retry.is_none()) && retry.is_none_or(|t| now < t) {
                return false;
            }
            self.parked = None;
            self.since = Some(now);
        }
        let since = *self.since.get_or_insert(now);
        let search_for = if view.held.is_some() { GRAB_SEARCH_FOR } else { AFTER_RELEASE };
        if now.duration_since(since) >= search_for {
            self.parked = Some((view, Some(now + GRAB_RETRY)));
            return false;
        }
        true
    }

    pub fn is_aligned(&self) -> bool { matches!(self.parked, Some((_, None))) }

    fn accepts_exposure(&self, m: &Measured) -> bool {
        m.exposure.zip(self.since).is_none_or(|((_, began, _), since)| began >= since)
    }

    pub fn aligned(&mut self, view: GrabView) {
        self.parked = Some((view, None));
    }
}

/// The measures it weighs: those of the last second and a half (a held camera's from the same hand only).
pub const KEEP_WINDOW: Duration = Duration::from_millis(1500);
/// Measures that must agree before the tools move, and how far off the tools must be for it: less is noise, and moving for it is jitter.
pub const KEEP_AGREEING: usize = 3;
pub const KEEP_MOVE_M: f32 = 0.002;
pub const KEEP_MOVE_DEG: f32 = 0.6;
/// How long the tools ease onto a kept measure: slow enough not to be seen as a jump.
pub const KEEP_EASE: Duration = Duration::from_millis(300);
/// A correction of tools already shown (batch 1227: they show from an opening's first frame, and the first reading of the marks or of
/// VRChat's outline corrects them): applied at once when it is under a display pixel at the eye (today's headsets draw about 20 to 25
/// pixels a degree, 0.7 to 0.9 mrad a pixel), else glided at no more than [`CORRECT_RATE_RAD_S`] at the eye: about 3 mrad (3 pixels) a
/// vsync at 90 Hz, which the eye follows as a slide, never as a jump. A glide takes at least [`CORRECT_MIN`] and at most
/// [`CORRECT_MAX`] (past 250 mrad, a correction the size of the panel, it goes faster than the bound rather than trail for seconds).
pub const AT_ONCE_MRAD: f32 = 0.8;
pub const CORRECT_RATE_RAD_S: f32 = 0.25;
pub const CORRECT_MIN: Duration = Duration::from_millis(120);
pub const CORRECT_MAX: Duration = Duration::from_millis(1000);
/// The panel's half width, the lever its turn is seen with.
const CORRECT_LEVER_M: f32 = 0.12;

/// How far a correction from `before` to `after` is seen to move, at the eye `eye_m` metres away: mrad.
pub fn seen_mrad(before: &Matrix34, after: &Matrix34, eye_m: f32) -> f32 {
    let eye_m = eye_m.max(0.2);
    (apart_m(before, after) + turned_deg(before, after).to_radians() * CORRECT_LEVER_M) / eye_m * 1000.0
}

/// The glide of a correction seen to move `mrad` ([`AT_ONCE_MRAD`], [`CORRECT_RATE_RAD_S`]): None at once.
pub fn correction_glide(mrad: f32) -> Option<Duration> {
    (mrad > AT_ONCE_MRAD).then(|| Duration::from_secs_f32(mrad / 1000.0 / CORRECT_RATE_RAD_S).clamp(CORRECT_MIN, CORRECT_MAX))
}
/// While VRChat's camera shows its Translate or QR code mode's page: the panel measured again and again, and the copy put back on it whenever
/// enough measures agree that it is off by more than a hair ([`KEEP_MOVE_M`], [`KEEP_MOVE_DEG`]), eased in. The translations over the camera and
/// the opened page stand on the copy, so they stay registered with the panel for minutes, without jitter.
#[derive(Clone, Copy, Debug)]
struct CarryProbe {
    at: Instant,
    room: Matrix34,
    frame_index: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Keeper {
    /// The measures, when each came, and the holding hand they are in (none: the room's).
    samples: VecDeque<(Instant, Option<usize>, Sample)>,
    /// High-confidence stereo 5-mark observations collected during an unconfirmed grab (`pending_anchor`),
    /// kept even when natural head turning rejects a frame for sub-mm placement (`HEAD_MOVED`).
    carry_probes: Vec<CarryProbe>,
    /// Latest stereo 5-mark room pose observed while no hand held the camera: preserved across holder changes
    /// and keep-window sleep while the camera stays open.
    last_lying_mark: Option<(Instant, Matrix34)>,
    /// When the copy was last found on the panel, and how.
    pub confirmed: Option<(Instant, Method)>,
    /// How many times it moved the copy.
    pub puts: u32,
    /// Scale actually measured by stereo consensus, independent of whether the copy can be moved.
    pub measured_unit: Option<f32>,
    pub grab_reader: GrabReader,
    pub carrier: Option<usize>,
    previous_mark: Option<Sample>,
    pub waiting_for_hand: bool,
    pub oriented: Option<(Instant, Matrix34)>,
    /// The grip's solve over every look of this holding ([`super::camera_solve`], batch 1227 C), on its own thread: the turn hands it looks
    /// and reads its newest answer, never waiting for it.
    pub grip: super::camera_solve::GripWorker,
    /// Its newest answer, read once a turn ([`Keeper::grip_read`]), and the looks solved and used by the turn before.
    pub said: super::camera_solve::GripSaid,
    grip_seen: (u64, u32),
}

/// How often the keeper looks once the grip is known and a look from where the eyes are would add little ([`super::camera_solve::WORTH`]):
/// a check that it still holds (a regrip VRChat did not say, a drift), never more.
pub const CHECK_EVERY: Duration = Duration::from_millis(1000);
/// The grip's solve has a say once its corners' bound across the eyes' line of sight is within this (95 %, mrad,
/// [`super::camera_solve::Grip::bound_across_mrad`]); further, the one-look path goes on alone.
pub const GRIP_SAY_MRAD: f64 = 60.0;
/// Below this at the eye, a move is noise and never put.
pub const GRIP_MOVE_MRAD: f32 = 0.4;

/// Whether the grip's answer is put on the tools: from its second look used, whenever the copy lies outside the answer's 95 % bound
/// (and moves by more than [`GRIP_MOVE_MRAD`]). The answer already weighs the copy believed (its prior) against every look; a copy
/// outside its bound is wrong with that confidence, so the error shrinks look by look, each put glided, instead of in one late glide,
/// while a copy within it (a grip kept from an earlier session) is left alone until the looks know better.
pub fn grip_puts(used: u32, bound_mrad: f64, moved_mrad: f32) -> bool {
    used >= 2 && bound_mrad <= GRIP_SAY_MRAD && f64::from(moved_mrad) > bound_mrad.max(f64::from(GRIP_MOVE_MRAD))
}

/// Whether the grip's solve is used (default). `ORBITERS_CAMERA_SOLVE=old` keeps the one-look measures and their stillness gates alone,
/// to compare the two in the sandbox.
pub fn grip_solve_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("ORBITERS_CAMERA_SOLVE").map_or(true, |v| v.trim() != "old"))
}

impl Keeper {
    /// One look for the grip's solve: the holding `held` (none: lying) of `generation`, the copy believed (in the hand, or the room's)
    /// before any look of this holding. A new holding starts a new grip. Solved on the grip's thread; never waits.
    pub fn grip_look(&mut self, held: Option<usize>, generation: u32, copy: (Matrix34, f32), look: super::camera_solve::GripLook) {
        self.grip.look((held, generation), copy, look);
    }

    /// Reads the grip's newest answer for this turn: whether a look was used since the turn before.
    pub fn grip_read(&mut self) -> bool {
        self.said = self.grip.said();
        let seen = std::mem::replace(&mut self.grip_seen, (self.said.solved, self.said.used));
        self.said.solved != seen.0 && self.said.used != seen.1
    }

    /// The grip's solve answers for this holding.
    pub fn grip_active(&self, held: Option<usize>, generation: u32) -> bool {
        self.said.of == Some((held, generation))
    }

    /// The grip's put, when it has one for this holding: where the copy goes (in the hand, or the room), its unit, and whether both eyes
    /// measured the width. None: not known well enough yet, or the copy is already within what it can tell.
    fn grip_put(&mut self, rp: &Reposition, now: Instant, copy: &Matrix34, copy_unit: f32, held: Option<usize>) -> Option<(Matrix34, f32, bool)> {
        let said = self.said;
        if !self.grip_active(held, rp.generation) || rp.pending_anchor.is_some() || !(said.way_up_seen || rp.known().way_up) {
            return None;
        }
        let seen = said.bound_across_mrad?;
        if seen > GRIP_SAY_MRAD {
            return None;
        }
        let bound = said.bound_m?;
        let (panel, unit) = said.estimate?;
        let unit = if said.width_seen { unit } else { copy_unit };
        self.confirmed = Some((now, Method::Marks));
        if said.way_up_seen {
            self.oriented = Some((now, panel));
        }
        if said.width_seen {
            self.measured_unit = Some(unit);
        }
        // Seen from half a metre: the move against the bound and a hair.
        let moved = seen_mrad(copy, &panel, 0.5);
        let edges_m = (unit - copy_unit).abs() * PICTURE_UNITS[0] / 2.0;
        (grip_puts(said.used, seen, moved) || (said.used >= 2 && edges_m as f64 > bound.max(KEEP_MOVE_M as f64))).then_some((panel, unit, said.width_seen))
    }

    pub fn clear(&mut self) {
        self.grip.clear();
        self.said = super::camera_solve::GripSaid::default();
        self.samples.clear();
        self.carry_probes.clear();
        self.last_lying_mark = None;
        self.oriented = None;
        self.confirmed = None;
        self.waiting_for_hand = false;
        self.grab_reader = GrabReader::default();
        self.carrier = None;
        self.previous_mark = None;
        self.measured_unit = None;
    }

    /// Keeping paused/resumed while the camera stayed open: clear in-flight votes while preserving
    /// `last_lying_mark` so a subsequent grab after the 3 s window still knows where the camera lay.
    pub fn clear_for_keep_toggle(&mut self) {
        let last_lying = self.last_lying_mark;
        self.clear();
        self.last_lying_mark = last_lying;
    }

    /// Holder changed without tracking loss: clear in-flight votes while keeping `previous_mark`
    /// and `last_lying_mark` so post-carry marks can still establish transport.
    pub fn clear_for_holder(&mut self) {
        let prev = self.previous_mark;
        let last_lying = self.last_lying_mark;
        let reader = self.grab_reader.clone();
        self.clear();
        self.previous_mark = prev;
        self.last_lying_mark = last_lying;
        if reader.is_aligned() {
            self.grab_reader = reader;
        }
    }

    pub fn carry_probe_count(&self) -> usize {
        self.carry_probes.len()
    }

    fn add(&mut self, now: Instant, held: Option<usize>, sample: Sample) {
        self.samples.push_back((now, held, sample));
    }

    pub fn marks_ride_hand(&self, rp: &Reposition, held: usize) -> bool {
        let mut probes: Vec<(Instant, Matrix34, u32, Option<Matrix34>)> = Vec::with_capacity(self.carry_probes.len() + self.samples.len());
        for p in &self.carry_probes {
            probes.push((p.at, p.room, p.frame_index, None));
        }
        for (_, h, s) in &self.samples {
            if *h == Some(held) && s.method == Method::Marks && s.odd && s.stereo {
                if let Some(idx) = s.frame_index {
                    if !probes.iter().any(|p| p.2 == idx) {
                        probes.push((s.at, s.room, idx, s.hand));
                    }
                }
            }
        }
        probes.sort_unstable_by_key(|p| p.0);
        let Some(&latest) = probes.last() else { return false };
        let other = 1 - held;
        // Test candidate drawing lags across the plausible drawing window [0..140 ms] so real headsets
        // (Quest Pro / Virtual Desktop / 36 FPS reprojection) confirm transport even when their true
        // render lag differs from the sandbox's fixed `DRAWN_MID_S` (88 ms).
        let hand_at = |at: Instant, fallback: Option<Matrix34>, h: usize, lag_s: f32| -> Option<Matrix34> {
            rp.hand_pose_continuous(shifted(at, -(rp.panel_lag_s + lag_s)), h).or_else(|| {
                if h == held && (lag_s - DRAWN_MID_S).abs() < 0.015 { fallback } else { None }
            })
        };
        let rigid_pair = |room_a: &Matrix34, room_b: &Matrix34, ha: &Matrix34, hb: &Matrix34, oa: Option<Matrix34>, ob: Option<Matrix34>, min_room_m: f32| -> bool {
            let room_d = apart_m(room_b, room_a);
            let room_deg = turned_deg(room_b, room_a);
            if room_d <= min_room_m && room_deg <= 5.0 { return false; }
            let hand_d = apart_m(hb, ha);
            let hand_deg = turned_deg(hb, ha);
            if hand_d <= 0.015 && hand_deg <= 4.0 { return false; }
            let ga = then(&undone(ha), room_a);
            let gb = then(&undone(hb), room_b);
            let panel_d = apart_m(&gb, &ga);
            let panel_deg = turned_deg(&gb, &ga);
            let max_d = RIDE_RIGID_M.max(room_d * 0.25).min(0.022);
            let max_deg = RIDE_RIGID_DEG.max(room_deg * 0.25).min(5.5);
            if panel_d > max_d || panel_deg > max_deg { return false; }
            let tighter_than_room = (room_d > min_room_m && panel_d < room_d * 0.45)
                || (room_deg > 5.0 && panel_deg < room_deg * 0.45);
            if !tighter_than_room { return false; }
            // If the other hand is also tracked at both moments, make sure it does not also move rigidly with the panel.
            if let (Some(oa), Some(ob)) = (oa, ob) {
                let goa = then(&undone(&oa), room_a);
                let gob = then(&undone(&ob), room_b);
                if apart_m(&gob, &goa) <= RIDE_RIGID_M && turned_deg(&gob, &goa) <= RIDE_RIGID_DEG {
                    return false;
                }
            }
            true
        };

        // Check 1: any earlier post-grab stereo mark frame + latest prove rigid transport with `held`.
        for lag_ms in [0u32, 20, 40, 60, 80, 100, 120, 140] {
            let lag_s = lag_ms as f32 / 1000.0;
            let Some(h_latest) = hand_at(latest.0, latest.3, held, lag_s) else { continue };
            let o_latest = hand_at(latest.0, None, other, lag_s);
            let matched = probes.iter().take(probes.len().saturating_sub(1)).any(|&old| {
                if old.0 >= latest.0 || old.2 == latest.2 { return false; }
                let Some(h_old) = hand_at(old.0, old.3, held, lag_s) else { return false };
                let o_old = hand_at(old.0, None, other, lag_s);
                rigid_pair(&old.1, &latest.1, &h_old, &h_latest, o_old, o_latest, 0.018)
            });
            if matched {
                return true;
            }
        }

        // Check 2: mid-swing frames were blurry/missed and the camera already arrived at its new place
        // before two clear frames were captured (Grab 2, 02:00:21Z). Corroborate >= 2 distinct post-grab
        // frames against the last optical lying-camera pose + grab-start hand pose, requiring those frames
        // to also agree rigidly with each other in `held`'s frame.
        let baseline = self.last_lying_mark.map(|(_, r)| r).or_else(|| self.previous_mark.map(|s| s.room));
        if let (Some(start_room), Some((grab_at, h_start))) = (baseline, rp.grab_start_pose(held)) {
            if probes.len() >= 2 {
                let o_start = rp.hand_pose_continuous(grab_at, other);
                for lag_ms in [0u32, 20, 40, 60, 80, 100, 120, 140] {
                    let lag_s = lag_ms as f32 / 1000.0;
                    let mut agreed: Vec<(u32, Matrix34)> = Vec::new();
                    for &(at, room, idx, fallback) in &probes {
                        let Some(hp) = hand_at(at, fallback, held, lag_s) else { continue };
                        let op = hand_at(at, None, other, lag_s);
                        if rigid_pair(&start_room, &room, &h_start, &hp, o_start, op, 0.020) {
                            let grip = then(&undone(&hp), &room);
                            if agreed.iter().any(|(prev_idx, prev_grip)| {
                                *prev_idx != idx
                                    && apart_m(&grip, prev_grip) <= RIDE_RIGID_M
                                    && turned_deg(&grip, prev_grip) <= RIDE_RIGID_DEG
                            }) {
                                return true;
                            }
                            agreed.push((idx, grip));
                        }
                    }
                }
            }
        }
        false
    }

    /// Aim the next small crops at a recent panel seen by both eyes. This only
    /// chooses pixels to read. Every exposure is fitted and validated again.
    pub fn marks_aim(&self, now: Instant, held: Option<usize>, hands: [Option<Matrix34>; 2]) -> Option<(Matrix34, f32)> {
        let (seen, holder, sample) = self.samples.back()?;
        if *holder != held || sample.method != Method::Marks || !sample.stereo || !sample.odd
            || now.saturating_duration_since(*seen) > KEEP_EVERY * 3 {
            return None;
        }
        let frame = match held {
            Some(h) => then(&hands[h]?, &sample.panel),
            None => sample.room,
        };
        Some((frame, sample.unit))
    }

    /// A move [`Keeper::decide`] asked for was put (the holding hand was tracked): counted now, not when asked (Astra 2026-12-06).
    pub fn applied(&mut self) {
        self.puts += 1;
    }

    /// Whether the copy (`copy` at `copy_unit` metres a unit, in the hand `held` or the room) is to move, and where to: the agreeing measures'
    /// mean, by N4N0's marks first; with whether most of them were by both eyes (their unit is then measured, else the copy's is kept), and the
    /// holder it is in: `held`, or the one the marks say carries the panel when they contradict it ([`Rides`]: the copy is then put there
    /// whatever its distance). A copy in the right place but of the wrong size moves too when both eyes measured the size and its side edges
    /// are off by more than a hair (Astra 2026-12-06: a 300 mm copy over a 280 mm panel was confirmed for ever). Count a put with
    /// [`Keeper::applied`].
    /// Only measures a press could count move the copy (Astra's verify, e): in a hand, steady over their moments ([`Reposition::steadiness`]);
    /// in the room, while no near hand moved ([`Reposition::room_holds`]).
    pub fn decide(&mut self, rp: &Reposition, now: Instant, copy: &Matrix34, copy_unit: f32, held: Option<usize>) -> Option<(Matrix34, f32, Method, bool, Option<usize>)> {
        // The grip's solve answers for the marks once it has a say (its bound within the rough put); before that, and whenever it
        // loses it, the one-look measures and their gates go on as they did.
        let by_grip = self.grip_active(held, rp.generation) && self.said.bound_across_mrad.is_some_and(|b| b <= GRIP_SAY_MRAD);
        if by_grip {
            if let Some((panel, unit, stereo)) = self.grip_put(rp, now, copy, copy_unit, held) {
                self.samples.clear();
                return Some((panel, unit, Method::Marks, stereo, held));
            }
        }
        self.samples.retain(|(t, h, _)| now.saturating_duration_since(*t) <= KEEP_WINDOW && *h == held);
        if self.samples.len() < KEEP_AGREEING { return None; }
        let newest = self.samples.back()?.2;
        // A still interval seen earlier cannot authorize a correction while the camera
        // is moving now. Require the latest picture and cover the holding hand through application.
        let current = |of: &[Sample], holder: Option<usize>| {
            let a = newest_agreeing(of)?;
            if a.votes.len() < KEEP_AGREEING || a.at != newest.at { return None; }
            if rp.pending_anchor.is_some() && rp.room_holds(&a.votes, now) != Steady::Room { return None; }
            if let Some(h) = holder {
                let mut last = newest.in_frame(Some(h))?;
                last.moments.1 = last.moments.1.max(now);
                if rp.steadiness(&last, Some(h)) != Steady::Still { return None; }
            } else if rp.room_holds(&a.votes, now) != Steady::Room {
                return None;
            }
            Some(a)
        };
        let eligible: Vec<Sample> = self.samples.iter().map(|(.., s)| *s).filter(|s| matches!(rp.steadiness(s, held), Steady::Room | Steady::Still)).collect();
        let marks: Vec<Sample> = eligible.iter().filter(|s| s.method == Method::Marks).copied().collect();
        let said = rides(&marks);
        // A certified observation survives parking. The next settled pictures
        // can establish transport even when the reader slept during the carry.
        let transport = match self.previous_mark {
            Some(previous) if marks.first().is_some_and(|first| previous.at < first.at) => {
                let mut span = vec![previous];
                span.extend(marks.iter().copied());
                rides(&span)
            }
            _ => said,
        };
        self.carrier = match transport { Rides::Hand(h) => Some(h), _ => None };
        // A release can follow a movement in this batch of pictures. The
        // latest three may prove both nearby hands still through this turn.
        let settled = || {
            (held.is_none() && marks.last().is_some_and(|s| s.at == newest.at))
                .then(|| rp.settled_room(&marks, now)).flatten()
        };
        let latest_room = if said == Rides::Unresolved && held.is_none() { settled() } else { None };
        self.waiting_for_hand = said == Rides::Unresolved && held.is_none() && latest_room.is_none();
        if self.waiting_for_hand { return None; }
        if let Some(to) = corrected_holder(said, held) {
            let of: Vec<Sample> = marks.iter().filter_map(|s| s.in_frame(to)).filter(|s| matches!(rp.steadiness(s, to), Steady::Room | Steady::Still)).collect();
            if let Some(a) = current(&of, to) {
                self.samples.clear();
                self.confirmed = Some((now, Method::Marks));
                self.previous_mark = Some(newest);
                let stereo = a.stereo * 2 > a.votes.len();
                self.measured_unit = stereo.then_some(a.unit);
                return Some((a.panel, if stereo { a.unit } else { copy_unit }, Method::Marks, stereo, to));
            }
            return None;
        }
        for method in [Method::Marks, Method::Outline] {
            if by_grip && method == Method::Marks {
                continue;
            }
            let of: Vec<Sample> = eligible.iter().filter(|s| s.method == method).copied().collect();
            let a = current(&of, held).or_else(|| {
                if method == Method::Marks && held.is_none() { settled() } else { None }
            });
            let Some(a) = a else { continue };
            if a.votes.iter().all(|s| s.odd && s.method == Method::Marks) {
                self.oriented = Some((a.at, a.panel));
            }
            self.confirmed = Some((now, method));
            if method == Method::Marks { self.previous_mark = Some(newest); }
            let stereo = a.stereo * 2 > a.votes.len();
            if method == Method::Marks {
                self.measured_unit = stereo.then_some(a.unit);
            }
            // How far the copy's side edges are off the panel's by its size alone (a size both eyes measured only).
            let edges_m = if stereo { (a.unit - copy_unit).abs() * PICTURE_UNITS[0] / 2.0 } else { 0.0 };
            if apart_m(&a.panel, copy) > KEEP_MOVE_M || turned_deg(&a.panel, copy) > KEEP_MOVE_DEG || edges_m > KEEP_MOVE_M {
                self.samples.clear();
                return Some((a.panel, if stereo { a.unit } else { copy_unit }, method, stereo, held));
            }
            return None;
        }
        None
    }
}

/// The pattern's place: on the panel's plane, the same size as the panel ([`PATTERN_HALF`]); its markers where [`MARKERS`] says, painted by
/// [`paint_marker`]'s rule.
pub fn pattern_rect() -> egui::Rect {
    egui::Rect::from_min_max(egui::pos2(-PATTERN_HALF[0], -PATTERN_HALF[1]), egui::pos2(PATTERN_HALF[0], PATTERN_HALF[1]))
}

/// The colour of a marker's point at `d` units from its middle: its inner disc, its ring, nothing beyond.
pub fn marker_colour(d: f32) -> Option<[u8; 3]> {
    if d <= INNER_UNITS {
        Some(INNER_RGB)
    } else if d <= RING_UNITS {
        Some(RING_RGB)
    } else {
        None
    }
}

/// Paints the four markers on a part laid over `rect` (the pattern's, in the panel's units), `to_screen` taking units to the painter's points.
pub fn paint_markers(p: &egui::Painter, rect: egui::Rect) {
    let [r, g, b] = RING_RGB;
    let [ir, ig, ib] = INNER_RGB;
    let scale = rect.width() / (2.0 * PATTERN_HALF[0]);
    for m in MARKERS {
        let c = egui::pos2(rect.center().x + m[0] * scale, rect.center().y + m[1] * scale);
        p.circle_filled(c, RING_UNITS * scale, egui::Color32::from_rgb(r, g, b));
        p.circle_filled(c, INNER_UNITS * scale, egui::Color32::from_rgb(ir, ig, ib));
    }
}

/// A move of `by_m` metres and a turn of `deg` degrees (about x, y, z), in a frame's own axes: what the sandbox's lab injects as drift.
pub fn offset(by_m: [f32; 3], deg: [f32; 3]) -> Matrix34 {
    with_rot(exp(deg.map(f32::to_radians)), by_m)
}

/// The sandbox's lab (dev builds in the VR sandbox only): a request written to `reposition-lab.json` in the sandbox's folder
/// (`ORBITERS_VR_SANDBOX_ROOT`) moves the copy off by an injected drift and/or presses Reposition, and is removed once read.
#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
pub struct LabAsk {
    #[serde(default)]
    pub by_mm: [f32; 3],
    #[serde(default)]
    pub deg: [f32; 3],
    #[serde(default)]
    pub press: bool,
    /// Keeping on (as if the camera's Translate tile were on) or off, until said again: the sandbox's own settings are the person's.
    #[serde(default)]
    pub keep: Option<bool>,
    /// Whether a press shows our markers ([`PRESS_MARKERS`]), until said again.
    #[serde(default)]
    pub markers: Option<bool>,
    /// The overlay's turn stalled `[ms, every so many turns]` (as a late frame stalls it), until said again; `[0, 0]` ends it.
    #[serde(default)]
    pub stall: Option<[u32; 2]>,
}

pub fn lab_ask(sandbox: bool) -> Option<LabAsk> {
    if !sandbox {
        return None;
    }
    let path = std::path::PathBuf::from(std::env::var_os("ORBITERS_VR_SANDBOX_ROOT")?).join("reposition-lab.json");
    let text = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    serde_json::from_str(&text).ok()
}

/// The sandbox's folder for the reader's evidence (`reposition-shots` there), when it exists.
pub fn lab_shots(sandbox: bool) -> Option<std::path::PathBuf> {
    let folder = std::path::PathBuf::from(std::env::var_os("ORBITERS_VR_SANDBOX_ROOT").filter(|_| sandbox)?).join("reposition-shots");
    folder.is_dir().then_some(folder)
}

/// The panel's width in metres from its unit.
pub fn width_m(unit: f32) -> f32 {
    unit * PANEL_SIZE[0]
}

// ---- the reader: both eyes' pictures while a press measures ----------------------------------------------------------------------------------

/// What the overlay's turn tells the reader for its next pictures: where our markers are in the room (a press; none while N4N0's marks are kept
/// up alone), where the panel is believed to be (N4N0's marks are looked for there; none: not looked for), the eyes as SteamVR says them now,
/// how each eye's picture covers its view, the panel's width as believed (for a one-eyed solve), how often to look, and whether to hold off.
#[derive(Clone, Copy, Debug)]
pub struct Aim {
    /// Capture every optical input for a sandbox press, including successful looks.
    pub trace_press: Option<u32>,
    pub record_grab: bool,
    pub markers: Option<[[f32; 3]; 4]>,
    pub believed: Option<(Matrix34, f32)>,
    /// Our framing guide is shown on the copy: N4N0's marks are read under it too ([`Kind::N4n0UnderGuide`]).
    pub guided: bool,
    pub eyes: [Matrix34; 2],
    pub eye_to_head: [Matrix34; 2],
    pub mirrors: [Mirror; 2],
    pub width_m: f32,
    /// At most one look this often (the keeper's pace); zero: as often as new pictures come.
    pub every: Duration,
    /// Start with the whole eyes when the panel has no measured seed or the seed lies outside the view.
    pub wide: bool,
    /// What is known besides the pictures ([`Reposition::known`]).
    pub known: Known,
    /// The camera's holding when asked ([`Reposition::generation`]): each measure carries it.
    pub generation: u32,
}

/// One look of the reader: what it measured (or why not), how many of N4N0's marks each eye showed, how many of our markers, and the compositor
/// frame it read.
#[derive(Clone, Debug)]
pub struct Look {
    pub result: Result<Measured, &'static str>,
    pub marks: [usize; 2],
    pub markers: [usize; 2],
    pub frame_index: Option<u32>,
    /// VRChat's panel was found by its outline on the left eye (a press with our markers up).
    pub panel: bool,
    /// A press's look in full (`Aim::trace_press`): every optical input and the result, for the press's flight record ([`PressTrace`]).
    pub trace: Option<serde_json::Value>,
    /// Each eye's picture as the grip's solve takes it ([`super::camera_solve`]): the eye of the compositor frame read, and N4N0's marks
    /// found, whatever the one-look measure made of them. None without the frame's eye (an eye "now" is not the picture's).
    pub views: [Option<super::camera_solve::EyeView>; 2],
    /// SteamVR's clock time of the first compositor frame that showed VRChat's frame in the picture (a frame presented again keeps the
    /// head it was drawn with): the frame clock dates the hand by it.
    pub began_s: Option<f64>,
}

/// A look that failed, kept for the flight record: small crops of both eyes round where each mark was looked for, and what the look saw.
struct FailedLook {
    crops: Vec<(String, image::RgbaImage)>,
    info: serde_json::Value,
}

/// The pixels of an eye's picture (`from`, `width` x `height` of a whole eye) within `half` of `centre` (whole-eye pixels).
fn crop_of(rgba: &[u8], width: u32, height: u32, from: [u32; 2], centre: [f32; 2], half: f32) -> Option<image::RgbaImage> {
    let (cx, cy) = (centre[0] - from[0] as f32, centre[1] - from[1] as f32);
    let (x0, y0) = ((cx - half).max(0.0) as u32, (cy - half).max(0.0) as u32);
    let (x1, y1) = (((cx + half).max(0.0) as u32).min(width), ((cy + half).max(0.0) as u32).min(height));
    if x1 <= x0 + 4 || y1 <= y0 + 4 || rgba.len() < (width * height * 4) as usize {
        return None;
    }
    let mut image = image::RgbaImage::new(x1 - x0, y1 - y0);
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * width + x) * 4) as usize;
            image.put_pixel(x - x0, y - y0, image::Rgba([rgba[i], rgba[i + 1], rgba[i + 2], 255]));
        }
    }
    Some(image)
}

/// A press's flight record, so every press can be checked offline (round 7): each look's optics and result, each VR turn's head and hands
/// dated on SteamVR's clock while it measured, each vote with the moment and the hand it was dated to, and the outcome, as JSON lines. Written
/// whole at the press's end, whatever the outcome, as `flight/<ms>-press-<n>.jsonl` off the overlay's thread; the newest [`PRESS_TRACES_KEPT`]
/// are kept. Its own file: `vr-test.log` turns over at 1 MB, about twenty seconds of a press's lines.
pub struct PressTrace {
    pub number: u32,
    lines: Vec<serde_json::Value>,
}

/// Press records kept in the flight folder: a whole session's (round 9: 40 lost turn10's). A press's is 140 KB on average, 254 KB at most
/// (b1207-patterns8, 40 records, 5.7 MB): 400 are about 57 MB. Never more than [`PRESS_TRACES_BYTES`] together, the newest kept first.
pub const PRESS_TRACES_KEPT: usize = 400;
pub const PRESS_TRACES_BYTES: u64 = 64 * 1024 * 1024;

impl PressTrace {
    pub fn new(number: u32) -> Self {
        Self { number, lines: Vec::new() }
    }

    /// One line; a press that never ends (it always does, in about a second) stops growing at 20 000.
    pub fn push(&mut self, line: serde_json::Value) {
        if self.lines.len() < 20_000 {
            self.lines.push(line);
        }
    }

    /// Written on a thread of its own; its line in the log says where, or why not.
    pub fn write(self, folder: std::path::PathBuf) {
        let stem = format!("{}-press-{}", crate::controller::unix_ms(), self.number);
        std::thread::spawn(move || {
            let text: String = self.lines.iter().map(|l| format!("{l}\n")).collect();
            let wrote = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(folder.join(format!("{stem}.jsonl")), text));
            prune_press_traces(&folder, PRESS_TRACES_KEPT, PRESS_TRACES_BYTES);
            super::super::vr_log::line(&match wrote {
                Ok(()) => format!("camera reposition: press {}'s record written as flight/{stem}.jsonl ({} lines)", self.number, self.lines.len()), // i18n: not shown (diagnostics)
                Err(e) => format!("camera reposition: press {}'s record not written: {e}", self.number), // i18n: not shown (diagnostics)
            });
        });
    }
}

/// Keeps the newest `kept` press records (`*-press-<n>.jsonl`) in `folder`, at most `bytes` of them together (the newest always); nothing
/// else is touched.
fn prune_press_traces(folder: &std::path::Path, kept: usize, bytes: u64) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut records: Vec<(String, u64)> = entries
        .flatten()
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.metadata().map_or(0, |m| m.len()))))
        .filter(|(n, _)| n.contains("-press-") && n.ends_with(".jsonl"))
        .collect();
    // Named `<unix ms>-press-<n>`: by name is by age (the same width for centuries).
    records.sort();
    let mut total = 0u64;
    for (i, (name, size)) in records.iter().rev().enumerate() {
        total = total.saturating_add(*size);
        if i >= kept || (i > 0 && total > bytes) {
            let _ = std::fs::remove_file(folder.join(name));
        }
    }
}

/// A failed look's record written: how many of its pictures were.
fn write_record(folder: &std::path::Path, stem: &str, f: &FailedLook) -> std::io::Result<usize> {
    std::fs::create_dir_all(folder)?;
    std::fs::write(folder.join(format!("{stem}.json")), f.info.to_string())?;
    let pictures = f.crops.iter().filter(|(name, image)| image.save(folder.join(format!("{stem}-{name}.png"))).is_ok()).count();
    prune_records(folder, 40);
    Ok(pictures)
}

/// Keeps the newest `presses` presses' records in `folder` (files named `*-reposition-<n>*`), deletes older ones; nothing else is touched.
fn prune_records(folder: &std::path::Path, presses: usize) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut stems: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.contains("-reposition-") && n.ends_with(".json"))
        .map(|n| n.trim_end_matches(".json").to_string())
        .collect();
    stems.sort();
    let old = stems.len().saturating_sub(presses);
    for stem in &stems[..old] {
        if let Ok(entries) = std::fs::read_dir(folder) {
            for e in entries.flatten() {
                if e.file_name().to_str().is_some_and(|n| n == format!("{stem}.json") || (n.starts_with(&format!("{stem}-")) && n.ends_with(".png"))) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

/// The part of the picture read around the predicted markers, as a share of the pattern's size: a late picture of a turning head is a few percent
/// off; a quick turn more.
const READ_SLACK: f32 = 0.18;

/// A reader of both eyes' pictures for a press or the keeper: its own thread reads SteamVR's compositor pictures of both eyes (the same frame's,
/// Where a look's eye pose came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eyes {
    /// Our markers on this very picture (a press).
    Markers,
    /// SteamVR's head of the compositor frame read (`FrameTiming`).
    Frame,
    /// SteamVR's head now (the frame's was not given).
    Now,
}

/// when SteamVR allows), only around what it looks for, and measures each pair. The pictures go no further than the reading of them.
pub struct Looker {
    head_thread: Option<std::thread::JoinHandle<()>>,
    heads: std::sync::Arc<std::sync::Mutex<VecDeque<(Instant, Option<Matrix34>)>>>,
    aim: std::sync::Arc<std::sync::Mutex<Option<Aim>>>,
    out: std::sync::Arc<std::sync::Mutex<Vec<Look>>>,
    /// The last look that did not measure (or found fewer than four marks on an eye): what the flight record keeps of a press that missed.
    failed: std::sync::Arc<std::sync::Mutex<Option<FailedLook>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// What a look costs, the last ones (milliseconds: reading, finding, solving), for the release's measure.
    pub costs: std::sync::Arc<std::sync::Mutex<VecDeque<[f32; 3]>>>,
}

impl Looker {
    /// `keep`: a folder where the first pair read with every marker found is saved (the sandbox's evidence), else nothing is written.
    pub fn start(source: orbiters_openvr::compositor::MirrorSource, headset: orbiters_openvr::HeadPoseSource, adapter: Option<u32>, keep: Option<std::path::PathBuf>) -> Self {
        use std::sync::{atomic::AtomicBool, Arc, Mutex};
        let (aim, out, stop) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let costs = Arc::new(Mutex::new(VecDeque::new()));
        let failed = Arc::new(Mutex::new(None));
        let (a, o, st, c, f) = (aim.clone(), out.clone(), stop.clone(), costs.clone(), failed.clone());
        let heads = Arc::new(Mutex::new(VecDeque::new()));
        let head_polls = heads.clone();
        let stop_heads = stop.clone();
        let head_aim = aim.clone();
        let head_thread = std::thread::Builder::new().name("camera head polls".into()).spawn(move || { // i18n: not shown (thread name)
            use orbiters_core::locks::*;
            // Fresh HMD polls continue during overlay stalls and slow mirror reads.
            while !stop_heads.load(std::sync::atomic::Ordering::Relaxed) {
                let current: Option<Aim> = *head_aim.locked();
                let Some(current) = current else {
                    std::thread::park();
                    continue;
                };
                let head = headset.current();
                if current.record_grab {
                    crate::flight::push(crate::flight::Rec::GrabHead { t: crate::flight::now(), head });
                }
                let mut polls = head_polls.locked();
                polls.push_back((Instant::now(), head));
                while polls.len() > 256 { polls.pop_front(); }
                drop(polls);
                // Slower while the keeper only checks a known grip (its reads come a second apart).
                std::thread::sleep(Duration::from_millis(if current.every >= CHECK_EVERY { 20 } else { 8 }));
            }
        }).ok();
        let thread = std::thread::Builder::new()
            .name("camera reposition".into()) // i18n: not shown (thread name)
            .spawn(move || look(source, adapter, &a, &o, &st, keep, &c, &f))
            .ok();
        Self { aim, out, failed, stop, thread, costs, heads, head_thread }
    }

    pub fn aim(&self, aim: Aim) {
        use orbiters_core::locks::*;
        // Woken when it was resting, or when it is to look sooner than it waits for (it waits for its next look parked, batch 1227 C).
        let waking = self.aim.locked().replace(aim).is_none_or(|before| aim.every < before.every);
        if waking { self.wake_threads(); }
    }

    fn wake_threads(&self) {
        for handle in [&self.head_thread, &self.thread].into_iter().flatten() {
            handle.thread().unpark();
        }
    }

    pub fn rest(&self) {
        use orbiters_core::locks::*;
        if self.aim.locked().take().is_some() {
            self.out.locked().clear();
            self.heads.locked().clear();
        }
    }

    /// The looks since the last call.
    pub fn take(&self, rp: &mut Reposition, pose_time: Instant) -> Vec<Look> {
        use orbiters_core::locks::*;
        rp.read_heads.extend(self.heads.locked().drain(..));
        while rp.read_heads.front().is_some_and(|p| pose_time.saturating_duration_since(p.0) > HEADS_KEPT_FOR) {
            rp.read_heads.pop_front();
        }
        let mut out = self.out.locked();
        let ready = out.iter().take_while(|l| l.result.as_ref().map_or(true, |m| rp.ready_for_poses(m, pose_time))).count();
        out.drain(..ready).collect()
    }

    /// The flight record of a press that missed: the last failed look's eye crops round each mark's expected place (PNG, a few kilobytes each)
    /// and what it saw and assumed (JSON), as `<folder>/<stem>.json` and `<stem>-<eye><k>.png`. Older such records beyond the newest 40 presses
    /// are deleted. Written on a thread of its own (Astra 2026-12-06: encoding eight pictures and pruning a folder held up the overlay's turn),
    /// which logs what it wrote or why not. Whether there was one to write.
    pub fn write_failed(&self, folder: &std::path::Path, stem: &str) -> bool {
        use orbiters_core::locks::*;
        let Some(f) = self.failed.locked().take() else { return false };
        let (folder, stem) = (folder.to_path_buf(), stem.to_string());
        std::thread::Builder::new()
            .name("camera reposition record".into()) // i18n: not shown (thread name)
            .spawn(move || {
                let said = match write_record(&folder, &stem, &f) {
                    Ok(pictures) => format!("camera reposition: the failed look kept as flight/{stem} ({pictures} of {} pictures)", f.crops.len()), // i18n: not shown (diagnostics)
                    Err(error) => format!("camera reposition: the failed look could not be kept as flight/{stem}: {error}"), // i18n: not shown (diagnostics)
                };
                super::super::vr_log::line(&said);
            })
            .is_ok()
    }

    /// The mean cost of the last looks, milliseconds (reading, finding, solving), and how many.
    pub fn cost(&self) -> ([f32; 3], usize) {
        use orbiters_core::locks::*;
        let costs = self.costs.locked();
        let n = costs.len().max(1) as f32;
        (costs.iter().fold([0.0; 3], |a, c| std::array::from_fn(|i| a[i] + c[i] / n)), costs.len())
    }

    pub fn stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.wake_threads();
    }

    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }

    pub fn stopped(&self) -> bool {
        self.finished() && self.head_thread.as_ref().is_none_or(|t| t.is_finished())
    }

    /// Only at teardown (before the borrowed SteamVR client dies), or after both threads stopped.
    pub fn finish(&mut self) {
        self.stop();
        for thread in [self.thread.take(), self.head_thread.take()].into_iter().flatten() {
            let _ = thread.join();
        }
    }
}

impl Drop for Looker {
    fn drop(&mut self) {
        self.finish();
    }
}

/// When the looker's next compositor frame is due: frames seen come by their index; the median of the last spacings past the newest.
#[derive(Default)]
struct FramePace {
    newest: Option<(u32, Instant)>,
    spacings: VecDeque<f32>,
}

impl FramePace {
    fn seen(&mut self, index: Option<u32>, at: Instant) {
        let Some(index) = index else { return };
        match self.newest {
            Some((i, _)) if i == index => {}
            Some((i, then)) => {
                let frames = index.wrapping_sub(i).clamp(1, 8) as f32;
                self.spacings.push_back(at.saturating_duration_since(then).as_secs_f32() / frames);
                while self.spacings.len() > 8 {
                    self.spacings.pop_front();
                }
                self.newest = Some((index, at));
            }
            None => self.newest = Some((index, at)),
        }
    }

    /// How long to sleep before looking for a new frame: to when the next is due (1 to 20 ms; 2 ms before any spacing is known).
    fn until_next(&self, now: Instant) -> Duration {
        let (Some((_, at)), false) = (self.newest, self.spacings.is_empty()) else { return Duration::from_millis(2) };
        let mut v: Vec<f32> = self.spacings.iter().copied().collect();
        v.sort_by(f32::total_cmp);
        let due = at + Duration::from_secs_f32(v[v.len() / 2].clamp(0.004, 0.1));
        due.saturating_duration_since(now).clamp(Duration::from_millis(1), Duration::from_millis(20))
    }
}

/// Where N4N0's marks would show on an eye's picture for the panel believed at `frame` (`unit`): their middles, how large their discs and how far
/// to look round each.
pub fn marks_predicted(eye: &Matrix34, mirror: &Mirror, size: [f32; 2], frame: &Matrix34, unit: f32) -> Option<([[f32; 2]; MARKS], f32, f32)> {
    let on = mark_units();
    let mut q = [[0f32; 2]; MARKS];
    for (k, at) in on.iter().enumerate() {
        q[k] = project(eye, mirror, size, on_panel(frame, unit, *at))?;
    }
    let across = (q[1][0] - q[0][0]).hypot(q[1][1] - q[0][1]);
    let per_unit = across / (on[1][0] - on[0][0]);
    // A drift of a few centimetres (60 units, ~4.4 cm at VRChat's usual size), never as far as the next mark (about 156 units away).
    // Room for a drift of up to about 5.5 cm on a panel at arm's length: half the marks' spacing less a little, so a search never reaches the
    // neighbouring mark.
    Some((q, MARK_INNER_UNITS * per_unit, (MARK_SEARCH_UNITS * per_unit).max(24.0)))
}

/// The similarity (turn, scale, shift) that takes the predicted places of the marks found to where they were found, least squares.
fn similar(predicted: &[[f32; 2]; MARKS], found: &[Option<[f32; 2]>; MARKS]) -> Option<impl Fn([f32; 2]) -> [f32; 2]> {
    let pairs: Vec<([f32; 2], [f32; 2])> = predicted.iter().zip(found).filter_map(|(p, f)| f.map(|f| (*p, f))).collect();
    if pairs.len() < 2 {
        return None;
    }
    let n = pairs.len() as f32;
    let mp = [pairs.iter().map(|(p, _)| p[0]).sum::<f32>() / n, pairs.iter().map(|(p, _)| p[1]).sum::<f32>() / n];
    let mf = [pairs.iter().map(|(_, f)| f[0]).sum::<f32>() / n, pairs.iter().map(|(_, f)| f[1]).sum::<f32>() / n];
    let (mut a, mut b, mut d) = (0f32, 0f32, 0f32);
    for (p, f) in &pairs {
        let (px, py, fx, fy) = (p[0] - mp[0], p[1] - mp[1], f[0] - mf[0], f[1] - mf[1]);
        a += px * fx + py * fy;
        b += px * fy - py * fx;
        d += px * px + py * py;
    }
    if d < 1.0 {
        return None;
    }
    let (a, b) = (a / d, b / d);
    Some(move |q: [f32; 2]| {
        let (x, y) = (q[0] - mp[0], q[1] - mp[1]);
        [mf[0] + a * x - b * y, mf[1] + b * x + a * y]
    })
}

/// Our markers (when `markers`), N4N0's marks (when `believed`) and, when our markers show, VRChat's panel by its outline (unless N4N0's marks
/// were all found: then it is not needed) on one eye's picture, read with the eye `eye`.
pub fn shot_of(picture: &orbiters_openvr::mirror::EyePicture, mirror: Mirror, eye: Matrix34, markers: Option<&[[f32; 3]; 4]>, believed: Option<(Matrix34, f32)>, guided: bool) -> EyeShot {
    let size = [picture.whole[0] as f32, picture.whole[1] as f32];
    let from = [picture.from[0] as f32, picture.from[1] as f32];
    let part = Part { rgba: &picture.rgba, width: picture.width as usize, height: picture.height as usize, from, size, guided };
    shot_in(part, mirror, eye, markers, believed, || None)
}

/// A part of an eye's picture: its pixels, where it lies in the whole eye and how large that is.
#[derive(Clone, Copy)]
pub struct Part<'a> {
    pub rgba: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub from: [f32; 2],
    pub size: [f32; 2],
    /// Our framing guide is shown on the copy ([`Kind::N4n0UnderGuide`]).
    pub guided: bool,
}

impl Part<'_> {
    fn marks_kind(&self) -> Kind {
        if self.guided { Kind::N4n0UnderGuide } else { Kind::N4n0 }
    }
}

/// [`shot_of`] on any part of a picture, VRChat's panel found by `panel_on` when it is wanted.
pub fn shot_in(part: Part, mirror: Mirror, eye: Matrix34, markers: Option<&[[f32; 3]; 4]>, believed: Option<(Matrix34, f32)>, panel_on: impl FnOnce() -> Option<Found>) -> EyeShot {
    let kind = part.marks_kind();
    let Part { rgba, width: w, height: h, from, size, .. } = part;
    let mut found = [None; 4];
    if let Some(markers) = markers {
        if let [Some(a), Some(b), Some(c), Some(d)] = markers.map(|p| project(&eye, &mirror, size, p)) {
            let all = [a, b, c, d];
            let (radius, search) = marker_sizes(&all, 0.0, &eye, [0.0; 3]);
            found = all.map(|q| find_marker(rgba, w, h, from, q, search, radius).map(|m| m.at));
        }
    }
    let mut marks = [None; MARKS];
    if let Some((frame, unit)) = believed {
        // Our markers found: the marks are looked for from the eye as it stood (the picture's age taken out of the prediction).
        let shot = EyeShot { size, mirror, eye, markers: found, panel: None, marks, frame: None };
        let looking = markers.and_then(|m| corrected_eye(&shot, m).ok()).map_or(eye, |(e, ..)| e);
        if let Some((q, radius, search)) = marks_predicted(&looking, &mirror, size, &frame, unit) {
            marks = q.map(|q| find_marker_of(kind, rgba, w, h, from, q, search, radius).map(|m| m.at));
            // Two or three found: where they are says where the others are (the panel drifted farther than the search), looked for again
            // close to there.
            let found_n = marks.iter().filter(|m| m.is_some()).count();
            if (2..MARKS).contains(&found_n) {
                // Four measured marks determine the image of the entire plane. A
                // similarity through the copy's crop is only an approximation on a tilt.
                let on = mark_units();
                let homography = if found_n == 4 {
                    let points: Vec<_> = on.into_iter().zip(marks).filter_map(|(p, q)| q.map(|q| (p, q))).collect();
                    camera_track::fit(&points)
                } else { None };
                let similarity = similar(&q, &marks);
                for k in 0..MARKS {
                    if marks[k].is_none() {
                        let expected = homography.map(|h| camera_track::project(h, on[k])).or_else(|| similarity.as_ref().map(|f| f(q[k])));
                        if let Some(at) = expected {
                            marks[k] = find_marker_of(kind, rgba, w, h, from, at, search * 0.4, radius).map(|m| m.at);
                        }
                    }
                }
            }
        }
    }
    let panel = if markers.is_some() && !marks.iter().all(Option::is_some) { panel_on() } else { None };
    EyeShot { size, mirror, eye, markers: found, panel, marks, frame: None }
}

fn half_turned(frame: &Matrix34) -> Matrix34 {
    then(frame, &with_rot([[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]], [0.0; 3]))
}

// A half turn interchanges the corner labels. Test the other edge for the fifth disc
// before trusting the corner labels or waiting. Reread both eyes in the same assignment.
fn opposite_edge(
    parts: [Part<'_>; 2], shots: &[EyeShot; 2], markers: Option<&[[f32; 3]; 4]>, belief: (Matrix34, f32),
) -> Option<(Matrix34, [EyeShot; 2])> {
    if shots.iter().any(|s| s.marks[ODD_MARK].is_some()) || !shots.iter().any(|s| s.marks[..4].iter().flatten().count() >= 2) {
        return None;
    }
    let flipped = half_turned(&belief.0);
    for (s, part) in shots.iter().zip(parts) {
        let eye = markers.and_then(|m| corrected_eye(s, m).ok()).map_or(s.eye, |c| c.0);
        let Some((q, radius, search)) = marks_predicted(&eye, &s.mirror, s.size, &flipped, belief.1) else { continue };
        if find_marker_of(part.marks_kind(), part.rgba, part.width, part.height, part.from, q[ODD_MARK], search, radius).is_some() {
            let reread = std::array::from_fn(|k| shot_in(parts[k], shots[k].mirror, shots[k].eye, markers, Some((flipped, belief.1)), || shots[k].panel));
            return Some((flipped, reread));
        }
    }
    None
}

/// The optional test-room PNGs share a bounded writer. Never stall capture or
/// create another pair of full-size eye buffers just to encode a diagnostic.
fn save_lab_pictures(folder: std::path::PathBuf, eyes: [orbiters_openvr::mirror::EyePicture; 2], info: serde_json::Value) {
    use std::sync::{mpsc, OnceLock};
    type Pair = (std::path::PathBuf, [orbiters_openvr::mirror::EyePicture; 2], serde_json::Value);
    static WRITER: OnceLock<mpsc::SyncSender<Pair>> = OnceLock::new();
    let writer = WRITER.get_or_init(|| {
        let (send, receive) = mpsc::sync_channel::<Pair>(1);
        let _ = std::thread::Builder::new().name("camera look PNGs".into()).spawn(move || { // i18n: not shown (thread name)
            for (folder, eyes, info) in receive {
                for (mut picture, side) in eyes.into_iter().zip(["left", "right"]) {
                    picture.rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
                    if let Some(image) = image::RgbaImage::from_raw(picture.width, picture.height, picture.rgba) {
                        let _ = image.save(folder.join(format!("reposition-read-{side}.png")));
                    }
                }
                let _ = std::fs::write(folder.join("reposition-read.json"), info.to_string());
            }
        });
        send
    });
    if writer.try_send((folder, eyes, info)).is_err() {
        super::super::vr_log::line("camera reposition: diagnostic picture writer unavailable or busy; skipped this pair"); // i18n: not shown (diagnostics)
    }
}

/// The most looks kept for the overlay to take ([`Looker::take`]): a reader left aimed while nothing takes its looks (the overlay paused, CT1)
/// keeps the newest only. A press takes them every turn; the keeper's three agreeing votes come from far fewer.
pub const LOOKS_KEPT: usize = 64;

/// A look for the overlay to take, the oldest let go past [`LOOKS_KEPT`].
fn push_look(out: &mut Vec<Look>, look: Look) {
    if out.len() >= LOOKS_KEPT {
        out.drain(..=out.len() - LOOKS_KEPT);
    }
    out.push(look);
}

fn look(
    source: orbiters_openvr::compositor::MirrorSource,
    adapter: Option<u32>,
    aim: &std::sync::Mutex<Option<Aim>>,
    out: &std::sync::Mutex<Vec<Look>>,
    stop: &std::sync::atomic::AtomicBool,
    mut keep: Option<std::path::PathBuf>,
    costs: &std::sync::Mutex<VecDeque<[f32; 3]>>,
    failed: &std::sync::Mutex<Option<FailedLook>>,
) {
    let unread = |why: &'static str| Look { result: Err(why), marks: [0; 2], markers: [0; 2], frame_index: None, panel: false, trace: None, views: [None; 2], began_s: None };
    use orbiters_core::locks::*;
    use std::sync::atomic::Ordering;
    let reader = match orbiters_openvr::mirror::EyeReader::new(adapter) {
        Ok(reader) => reader,
        Err(error) => {
            super::super::vr_log::line(&format!("camera reposition: no reader for the eyes: {error}")); // i18n: not shown (diagnostics)
            push_look(&mut out.locked(), unread("no reader for the eyes")); // i18n: not shown (diagnostics)
            return;
        }
    };
    let mut whole: Option<[f32; 2]> = None;
    let mut last_index = None;
    let mut pictures = Default::default();
    let mut searching_since = None;
    let mut last_optical: Option<(Instant, u32, Matrix34, f32)> = None;
    let keep_timing = keep.is_some();
    let mut last_look: Option<Instant> = None;
    let mut looks = 0u32;
    // The last look found fewer than two of N4N0's marks round where the panel was believed: this one reads the whole eyes (the keeper's at
    // most once a second: a whole eye is millions of pixels).
    let mut wide = false;
    let mut last_wide: Option<Instant> = None;
    let mut unsynced = 0u32;
    let mut last_wait = None;
    // VRChat's frames as this thread saw them come: the newest index and when, and the last spacings (seconds). The thread sleeps until
    // the next is due instead of polling every 2 to 5 ms (batch 1227 C: hundreds of wake-ups a second while aimed).
    let mut pace = FramePace::default();
    while !stop.load(Ordering::Relaxed) {
        let began = Instant::now();
        let current = *aim.locked();
        let Some(mut now) = current else {
            std::thread::park();
            continue;
        };
        if let Some(wait) = last_look.and_then(|t| now.every.checked_sub(began.saturating_duration_since(t))).filter(|w| !w.is_zero()) {
            // Woken early by a nearer look asked for ([`Looker::aim`]).
            std::thread::park_timeout(wait);
            continue;
        }
        let started = *searching_since.get_or_insert(began);
        if now.every == GRAB_EVERY {
            if let Some((_, _, frame, unit)) = last_optical.filter(|(at, g, ..)| {
                *g == now.generation && began.saturating_duration_since(*at) <= GRAB_EVERY * 4
            }) {
                now.believed = Some((frame, unit));
            }
        }
        let newest = source.frame_index();
        pace.seen(newest, began);
        if last_index.is_some() && newest == last_index {
            std::thread::sleep(pace.until_next(began));
            continue;
        }
        if looks == 0 && last_look.is_none() && now.wide && now.believed.is_some() {
            wide = true;
        }
        // The parts of each eye around what is looked for, as it would show now (the whole eye once, to learn its size).
        if !now.every.is_zero() && whole.is_some() { last_look = Some(began); }
        let areas = whole.map(|size| -> [Option<[u32; 4]>; 2] {
            if wide {
                return [Some([0, 0, size[0] as u32, size[1] as u32]); 2];
            }
            std::array::from_fn(|k| {
                let mut q: Vec<[f32; 2]> = Vec::with_capacity(8);
                if let Some(markers) = now.markers {
                    q.extend(markers.map(|p| project(&now.eyes[k], &now.mirrors[k], size, p).unwrap_or([size[0] / 2.0, size[1] / 2.0])));
                }
                if let Some((frame, unit)) = now.believed {
                    if let Some((m, _, search)) = marks_predicted(&now.eyes[k], &now.mirrors[k], size, &frame, unit) {
                        // The marks lie inside the panel: room for the search round each.
                        if let Some(other) = project(&now.eyes[k], &now.mirrors[k], size, on_panel(&half_turned(&frame), unit, mark_units()[ODD_MARK])) {
                            q.extend([[other[0] - search, other[1] - search], [other[0] + search, other[1] + search]]);
                        }
                        q.extend(m.iter().flat_map(|p| [[p[0] - search, p[1] - search], [p[0] + search, p[1] + search]]));
                    }
                }
                if q.is_empty() {
                    q.push([size[0] / 2.0, size[1] / 2.0]);
                }
                Some(area_for(&q, size, if now.markers.is_some() { READ_SLACK } else { 0.05 }))
            })
        });
        // The first read only learns the eyes' size: a whole eye is millions of pixels.
        let tiny = Some([0, 0, 8, 8]);
        // A wide recovery can take 88 MB across the two eyes. Only keep the
        // ordinary crop buffers between looks on a long-held camera.
        let mut wide_pictures = Default::default();
        let buffers = if wide { &mut wide_pictures } else { &mut pictures };
        match reader.read_pair_into(source, areas.unwrap_or([tiny, tiny]), buffers) {
            Ok(index) => {
                let [left, right] = &*buffers;
                let read_at = Instant::now();
                let first = whole.is_none();
                whole = Some([left.whole[0] as f32, left.whole[1] as f32]);
                if first {
                    continue;
                }
                let read_ms = began.elapsed().as_secs_f32() * 1000.0;
                // The same compositor frame as the last pair: nothing new to measure.
                if index.is_some() && index == last_index {
                    std::thread::sleep(pace.until_next(Instant::now()));
                    continue;
                }
                // The two eyes not of one compositor frame (a frame came between their reads): read again, twice at most, before the right eye is
                // left out (Astra 2026-12-06: eyes of two moments measured a wrong depth).
                if index.is_none() && unsynced < 2 {
                    unsynced += 1;
                    continue;
                }
                unsynced = 0;
                last_index = index;
                last_look = Some(began);
                // Without our markers, the eyes SteamVR drew this very frame with, when it says (else the eyes now, the head being still).
                let (timed, frame_time_s) = match index.and_then(|i| source.frame_timing_of(i)) {
                    Some(t) if t.hmd_pose.pose_is_valid => {
                        let head = t.hmd_pose.device_to_absolute;
                        (Some([then(&head, &now.eye_to_head[0]), then(&head, &now.eye_to_head[1])]), Some(t.system_time_s))
                    }
                    _ => (None, None),
                };
                // VRChat's frame shown again on later compositor frames keeps its head: its first record is when it began.
                let began_s = frame_time_s.zip(index).zip(timed).map(|((mut began, i), _)| {
                    let head = source.frame_timing_of(i).map(|t| t.hmd_pose.device_to_absolute.m);
                    for back in 1..4u32 {
                        match source.frame_timing_of(i.wrapping_sub(back)) {
                            Some(t) if Some(t.hmd_pose.device_to_absolute.m) == head => began = t.system_time_s,
                            _ => break,
                        }
                    }
                    began
                });
                if wide {
                    last_wide = Some(began);
                }
                // The eye: by our markers when a press shows them and all four are on the left eye; else SteamVR's of this very frame; else now's.
                let (eyes, by) = match timed {
                    Some(eyes) => (eyes, Eyes::Frame),
                    None => (now.eyes, Eyes::Now),
                };
                let mut shots = [
                    shot_of(&left, now.mirrors[0], eyes[0], now.markers.as_ref(), now.believed, now.guided),
                    shot_of(&right, now.mirrors[1], eyes[1], now.markers.as_ref(), now.believed, now.guided),
                ];
                let markers = now.markers.filter(|_| shots[0].markers.iter().all(Option::is_some));
                let by = if markers.is_some() { Eyes::Markers } else { by };
                if now.markers.is_some() && markers.is_none() {
                    // Some of our markers hidden (a hand, VRChat's own buttons): the marks alone, as the keeper reads them.
                    shots = [shot_of(&left, now.mirrors[0], eyes[0], None, now.believed, now.guided), shot_of(&right, now.mirrors[1], eyes[1], None, now.believed, now.guided)];
                }
                // N4N0's marks far from where the panel was believed: found on the whole picture, then looked for round there.
                let mut believed = now.believed;
                let mut known = now.known;
                // Two discs in each crop can still be only two distinct points. Read the
                // whole eyes on inadequate coverage, including during a carry into view.
                let partial = shots.iter().all(|s| s.marks.iter().flatten().count() < 4)
                    && (0..MARKS).filter(|&i| shots.iter().all(|s| s.marks[i].is_some())).count() < 3;
                let mut coarse_seen = None;
                if let (true, Some(b)) = (wide, now.believed) {
                    if partial || now.every == GRAB_EVERY {
                        // Either eye's whole picture (Astra 2026-12-06: the left eye's alone, a hand over it, never found marks the right one showed).
                        for (k, picture) in [(0, &left), (1, &right)] {
                            let part = Part { rgba: &picture.rgba, width: picture.width as usize, height: picture.height as usize, from: [picture.from[0] as f32, picture.from[1] as f32], size: [picture.whole[0] as f32, picture.whole[1] as f32], guided: now.guided };
                            let coarse = search_discs(part, &now.mirrors[k], &eyes[k], b, now.every == GRAB_EVERY);
                            coarse_seen = Some(coarse);
                            // By four marks only: three put it 12-14 cm off on the sandbox's pictures, and the marks then found round there gave a
                            // wrong pose (24 mm, 21°: which three of a near-square's corners they are is ambiguous). Three are logged, not used.
                            if let Some(at) = coarse.frame.filter(|_| !coarse.three || coarse.edge_seed) {
                                let reread = [shot_of(left, now.mirrors[0], eyes[0], markers.as_ref(), Some((at, b.1)), now.guided), shot_of(right, now.mirrors[1], eyes[1], markers.as_ref(), Some((at, b.1)), now.guided)];
                                // A new asymmetric seed must recover four real common discs,
                                // including the fifth, in one stereo exposure before fitting.
                                if coarse.edge_seed && (index.is_none() || !reread.iter().all(|s| s.marks[ODD_MARK].is_some())
                                    || (0..MARKS).filter(|&i| reread.iter().all(|s| s.marks[i].is_some())).count() < 4) {
                                    continue;
                                }
                                believed = Some((at, b.1));
                                // Four corners found anywhere fit the panel upside down as well: the fifth mark must say its way up.
                                known.way_up = false;
                                shots = reread;
                                break;
                            }
                        }
                    }
                }
                if let Some(b) = believed {
                    let parts = [&left, &right].map(|p| Part { rgba: &p.rgba, width: p.width as usize, height: p.height as usize, from: p.from.map(|v| v as f32), size: p.whole.map(|v| v as f32), guided: now.guided });
                    if let Some((flipped, reread)) = opposite_edge(parts, &shots, markers.as_ref(), b) {
                        believed = Some((flipped, b.1));
                        shots = reread;
                        known.way_up = false;
                    }
                }
                // Kept wide while the marks are not where the press believes the panel (each look finds them anew on the whole picture).
                let was_wide = wide;
                // A blank crop immediately after asking for marks is usually a frame drawn before
                // the avatar received the parameter. Keep taking cheap local looks during that first round trip.
                let can_search = shots.iter().any(|s| s.marks.iter().any(Option::is_some))
                    || began.duration_since(started) >= Duration::from_millis(80);
                wide = can_search && now.believed.is_some() && (partial || (!known.way_up && shots.iter().all(|s| s.marks[ODD_MARK].is_none()))) && last_wide.is_none_or(|t| began.saturating_duration_since(t) >= if now.every == KEEP_EVERY { Duration::from_secs(1) } else { Duration::from_millis(120) });
                let found_ms = began.elapsed().as_secs_f32() * 1000.0 - read_ms;
                // Both eyes of one compositor frame, when the reader says so.
                shots[0].frame = index;
                shots[1].frame = index;
                let exposure = Some((by, began, read_at));
                let result = measure_known(&shots[0], Some(&shots[1]), markers.as_ref().map(|m| &m[..]), now.eye_to_head, now.width_m, believed, known)
                    .map(|m| Measured { exposure, frame_time_s, frame_index: index, generation: now.generation, ..m });
                if now.every == GRAB_EVERY {
                    if result.is_err() && can_search && last_wide.is_none_or(|t| began.saturating_duration_since(t) >= Duration::from_millis(120)) {
                        wide = true;
                    }
                    if let Ok(m) = &result {
                        if m.method == Method::Marks && m.stereo && m.odd {
                            // Even while a hand moves this is evidence of where to LOOK next.
                            // The frame thread separately proves motion and dates every vote.
                            last_optical = Some((read_at, now.generation, m.frame, m.unit));
                        }
                    }
                }
                let solved_ms = began.elapsed().as_secs_f32() * 1000.0 - read_ms - found_ms;
                let trace = (now.trace_press.is_some() || now.record_grab).then(|| {
                    serde_json::json!({
                        "kind": "look", "ns": orbiters_core::clock::now_ns(), "read_ms": read_ms, "found_ms": found_ms, "solved_ms": solved_ms, "wide": was_wide,
                        "result": match &result { Ok(m) => serde_json::json!({"method": format!("{:?}", m.method), "stereo": m.stereo, "odd": m.odd, "frame": m.frame.m, "unit": m.unit, "rms_px": m.marker_rms_px, "head": m.head.m}), Err(e) => serde_json::json!(e) },
                        "press": now.trace_press, "frame_index": index, "frame_time_s": frame_time_s, "generation": now.generation,
                        "eye_frames": shots.each_ref().map(|s| s.frame), "eyes": shots.each_ref().map(|s| s.eye.m),
                        "eye_to_head": now.eye_to_head.map(|e| e.m), "whole": shots.each_ref().map(|s| s.size),
                        "projection": now.mirrors.map(|m| serde_json::json!({"from": m.from, "spans": m.spans})),
                        "marks": shots.each_ref().map(|s| s.marks), "markers": shots.each_ref().map(|s| s.markers),
                        "markers_room": markers, "believed": believed.map(|(at, unit)| (at.m, unit)),
                        "known": [known.width, known.way_up], "width_m": now.width_m,
                    })
                });
                {
                    let mut c = costs.locked();
                    c.push_back([read_ms, found_ms, solved_ms]);
                    while c.len() > 50 {
                        c.pop_front();
                    }
                }
                // The flight recorder: every look of a press, always (a release build's too), and one in ten of the keeper's.
                looks += 1;
                let wait = result.as_ref().err().copied();
                let changed = wait != last_wait;
                last_wait = wait;
                if keep_timing || now.every.is_zero() || looks % 10 == 0 || changed {
                    let off = |eye: Option<Matrix34>| eye.zip(timed).map(|(e, t)| format!("{:.2}° {:.1} mm", turned_deg(&e, &t[0]), apart_m(&e, &t[0]) * 1000.0)).unwrap_or_else(|| "-".into()); // i18n: not shown (diagnostics)
                    let ours = now.markers.as_ref().and_then(|m| corrected_eye(&shots[0], m).ok()).map(|(e, ..)| e);
                    // A whole-picture search says how many mark-like discs it saw and whether it found the panel by them (none at all: the marks
                    // were not drawn yet, or not in view; some: they closed no parallelogram like the believed panel's).
                    let coarse_said = coarse_seen.map(|c| format!(" (whole-picture search: {} discs, {})", c.candidates, if c.edge_seed { "three corners and the fifth" } else { match (c.frame.is_some(), c.three) { (false, _) => "no panel", (true, false) => "the panel by four", (true, true) => "the panel by three" } })).unwrap_or_default(); // i18n: not shown (diagnostics)
                    super::super::vr_log::line(&format!("camera reposition: look {looks} ({}{coarse_said}), {}x{} px, read {read_ms:.0} ms, found {found_ms:.1} ms, solved {:.1} ms; eye by {by:?} (the frame's off our markers' by {}); marks {} / {}, markers {} / {}: {}", if now.every.is_zero() { "press" } else { "kept" }, left.width, left.height, began.elapsed().as_secs_f32() * 1000.0 - read_ms - found_ms, off(ours), shots[0].marks.iter().flatten().count(), shots[1].marks.iter().flatten().count(), shots[0].markers.iter().flatten().count(), shots[1].markers.iter().flatten().count(), match &result { Ok(m) => format!("{:?} at {:?} {}, rms {:.2} px", m.method, [m.frame.m[0][3], m.frame.m[1][3], m.frame.m[2][3]], if m.stereo { "stereo" } else { "fixed width" }, m.marker_rms_px), Err(e) => e.to_string() })); // i18n: not shown (diagnostics)
                }
                let marks_n = [shots[0].marks.iter().flatten().count(), shots[1].marks.iter().flatten().count()];
                let markers_n = [shots[0].markers.iter().flatten().count(), shots[1].markers.iter().flatten().count()];
                // The flight record's: this look's eye crops round each mark's expected place, when it did not measure or missed a mark.
                if let (Some((frame, unit)), true) = (believed, now.trace_press.is_some() && (result.is_err() || marks_n.iter().any(|&n| n < MARKS))) {
                    let mut crops = Vec::new();
                    let mut predicted = Vec::new();
                    for (k, (picture, side)) in [(&left, "l"), (&right, "r")].into_iter().enumerate() {
                        let size = [picture.whole[0] as f32, picture.whole[1] as f32];
                        if let Some((q, _, search)) = marks_predicted(&eyes[k], &now.mirrors[k], size, &frame, unit) {
                            for (i, c) in q.iter().enumerate() {
                                if let Some(image) = crop_of(&picture.rgba, picture.width, picture.height, picture.from, *c, search.min(64.0)) {
                                    crops.push((format!("{side}{i}"), image));
                                }
                            }
                            predicted.push(q.to_vec());
                        }
                    }
                    let pose = |m: &Matrix34| m.m;
                    let info = serde_json::json!({
                        "ns": orbiters_core::clock::now_ns(), "look": looks, "frame_index": index, "frame_time_s": frame_time_s, "eye_by": format!("{by:?}"), "wide": was_wide, "generation": now.generation, "known": [known.width, known.way_up],
                        "result": match &result { Ok(m) => format!("{:?} {}", m.method, if m.stereo { "stereo" } else { "fixed width" }), Err(e) => e.to_string() },
                        "from": [left.from, right.from], "size": [[left.width, left.height], [right.width, right.height]], "whole": left.whole,
                        "marks": [shots[0].marks, shots[1].marks], "markers": [shots[0].markers, shots[1].markers], "predicted": predicted,
                        "believed": pose(&frame), "unit": unit, "eyes": [pose(&eyes[0]), pose(&eyes[1])], "eyes_now": [pose(&now.eyes[0]), pose(&now.eyes[1])],
                        "eye_to_head": [pose(&now.eye_to_head[0]), pose(&now.eye_to_head[1])], "markers_room": now.markers,
                        "projection": now.mirrors.map(|m| serde_json::json!({"from": m.from, "spans": m.spans})),
                        "eye_frames": shots.each_ref().map(|s| s.frame),
                    }); // i18n: not shown (a record's fields)
                    *failed.locked() = Some(FailedLook { crops, info });
                }
                // The grip's solve takes the marks with the frame's own eyes only (and never under our markers: a press's eyes are corrected by them).
                let views = std::array::from_fn(|k| (timed.is_some() && markers.is_none() && shots[k].marks.iter().any(Option::is_some)).then(|| super::camera_solve::EyeView {
                    eye: eyes[k], mirror: now.mirrors[k], size: shots[k].size, marks: shots[k].marks,
                }));
                push_look(&mut out.locked(), Look { result, marks: marks_n, markers: markers_n, frame_index: index, panel: shots[0].panel.is_some(), trace, views, began_s });
                if result.is_ok() {
                    if let Some(folder) = keep.take() {
                        let info = serde_json::json!({ "from": [left.from, right.from], "whole": left.whole, "markers": [shots[0].markers, shots[1].markers], "marks": [shots[0].marks, shots[1].marks], "panel_found": [shots[0].panel.is_some(), shots[1].panel.is_some()] });
                        save_lab_pictures(folder, std::mem::take(buffers), info);
                    }
                }
            }
            Err(error) => {
                super::super::vr_log::line(&format!("camera reposition: the eyes cannot be read: {error}")); // i18n: not shown (diagnostics)
                push_look(&mut out.locked(), unread("the eyes cannot be read")); // i18n: not shown (diagnostics)
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        std::thread::sleep(Duration::from_millis(8).saturating_sub(began.elapsed()));
    }
}

#[cfg(test)]
mod tests;
