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
//! The same solver takes markers of any known room pose: an avatar-borne pattern (the N4N0 accessory, see the batch's report) adds its own.

use super::camera_reckon::{then, undone};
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
pub const MEASURES: bool = false;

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
/// How long the result's line stays.
pub const SAID_FOR: Duration = Duration::from_millis(2600);
/// How long the tools ease onto the panel.
pub const EASE: Duration = Duration::from_millis(160);
/// The markers must fit in the eye's picture with this share of it to spare, or the camera is not in view.
const IN_VIEW_MARGIN: f32 = 0.02;
/// The markers' fit, at the sharpness the gates were set on (1620 px eyes, 731 px per tangent), and the largest turn the eye may be off by.
const MARKER_RMS_PX: f32 = 1.6;
const EYE_OFF_AT_MOST_DEG: f32 = 6.0;
/// The holding hand at the picture's moment: within this of its place around it, else the hand was moving.
const HAND_STILL_M: f32 = 0.005;
const HAND_STILL_DEG: f32 = 2.0;
/// How far the head of a picture may be from the nearest head we kept (its time is found by its head).
const HEAD_MATCH_DEG: f32 = 2.5;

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
    norm(log(mul3(transpose(rot(a)), rot(b)))).to_degrees()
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

/// One marker found: its middle (sub-pixel, in the whole eye's pixels) and its inner disc's radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub at: [f32; 2],
    pub radius_px: f32,
}

/// The marker nearest `predicted` within `search` pixels of it, on a picture part (`rgba`, `width` x `height`, at `from` in the whole eye).
/// `radius_px`: how large its inner disc should be there (it may be from a third to three times that: a turned panel, a guessed distance).
pub fn find_marker(rgba: &[u8], width: usize, height: usize, from: [f32; 2], predicted: [f32; 2], search: f32, radius_px: f32) -> Option<Marker> {
    let (cx, cy) = (predicted[0] - from[0], predicted[1] - from[1]);
    let x0 = (cx - search).floor().max(0.0) as usize;
    let y0 = (cy - search).floor().max(0.0) as usize;
    let x1 = ((cx + search).ceil().max(0.0) as usize).min(width);
    let y1 = ((cy + search).ceil().max(0.0) as usize).min(height);
    if x1 <= x0 + 2 || y1 <= y0 + 2 {
        return None;
    }
    let (w, h) = (x1 - x0, y1 - y0);
    let px = |x: usize, y: usize| &rgba[(y * width + x) * 4..(y * width + x) * 4 + 4];
    let mut weight = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            weight[y * w + x] = inner_weight(px(x0 + x, y0 + y));
        }
    }
    let mut seen = vec![false; w * h];
    let mut best: Option<(f32, Marker)> = None;
    let expected_area = std::f32::consts::PI * radius_px.max(1.5).powi(2);
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || weight[start] == 0.0 {
            continue;
        }
        // One blob of the inner colour.
        let (mut sum, mut sx, mut sy, mut area) = (0f32, 0f32, 0f32, 0usize);
        stack.clear();
        stack.push(start);
        seen[start] = true;
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            let k = weight[i];
            sum += k;
            sx += k * (x as f32 + 0.5);
            sy += k * (y as f32 + 0.5);
            area += 1;
            let mut visit = |j: usize| {
                if !seen[j] && weight[j] > 0.0 {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 { visit(i - 1); }
            if x + 1 < w { visit(i + 1); }
            if y > 0 { visit(i - w); }
            if y + 1 < h { visit(i + w); }
        }
        let a = area as f32;
        if a < (expected_area * 0.08).max(3.0) || a > expected_area * 9.0 {
            continue;
        }
        let middle = [sx / sum, sy / sum];
        let r = (a / std::f32::consts::PI).sqrt();
        // Its ring: walking out of the disc each of 16 ways, the ring's colour must come within about the ring's width.
        let mut ringed = 0;
        for k in 0..16 {
            let (s, c) = (k as f32 * std::f32::consts::PI / 8.0).sin_cos();
            let mut t = 0.0;
            while t < r * 3.0 {
                let (x, y) = (middle[0] + c * t, middle[1] + s * t);
                if x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 || weight[y as usize * w + x as usize] == 0.0 {
                    break;
                }
                t += 0.5;
            }
            let reach = (r * 1.3).max(3.0);
            let mut u = t;
            while u <= t + reach {
                let (x, y) = (x0 as f32 + middle[0] + c * u, y0 as f32 + middle[1] + s * u);
                if x >= 0.0 && y >= 0.0 && (x as usize) < width && (y as usize) < height && ring_like(px(x as usize, y as usize)) {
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
        let off = (at[0] - predicted[0]).hypot(at[1] - predicted[1]);
        if best.as_ref().is_none_or(|(d, _)| off < *d) {
            best = Some((off, Marker { at, radius_px: r }));
        }
    }
    best.map(|(_, m)| m)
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
    pub marker_rms_px: f32,
    pub eye_off_deg: f32,
}

/// VRChat's panel from one picture pair: each eye corrected by our markers, then the panel solved with both eyes (its width too) or with the
/// left alone at `width_m`. `eye_to_head`: SteamVR's for each eye.
pub fn measure(left: &EyeShot, right: Option<&EyeShot>, markers: &[[f32; 3]], eye_to_head: [Matrix34; 2], width_m: f32) -> Result<Measured, &'static str> {
    let gate = |shot: &EyeShot| MARKER_RMS_PX * (sharpness(&shot.mirror, shot.size) / GATES_AT_PX_PER_TANGENT).max(1.0);
    let (left_eye, left_rms, left_off) = corrected_eye(left, markers)?;
    if left_rms > gate(left) {
        return Err("our markers do not fit one turn of the eye (a misread marker)"); // i18n: not shown (diagnostics)
    }
    if left_off > EYE_OFF_AT_MOST_DEG {
        return Err("the eye's picture is from too far from where the head is now"); // i18n: not shown (diagnostics)
    }
    let found = left.panel.ok_or("VRChat's panel is not found on the left eye's picture")?; // i18n: not shown (diagnostics)
    let head = then(&left_eye, &undone(&eye_to_head[0]));
    let right_eye = right.and_then(|r| r.panel.map(|p| (r, p))).and_then(|(r, p)| {
        let (eye, rms, off) = corrected_eye(r, markers).ok()?;
        (rms <= gate(r) && off <= EYE_OFF_AT_MOST_DEG).then_some((eye, r, p))
    });
    if let Some((eye, shot, found_right)) = right_eye {
        let inverse = undone(&left_eye);
        let eyes = [Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] }, then(&inverse, &eye)];
        if let Ok((frame, unit, _)) = camera_track::stereo_fit(&found, &found_right, [left.size, shot.size], [left.mirror, shot.mirror], eyes, &left_eye) {
            return Ok(Measured { frame, unit, head, stereo: true, marker_rms_px: left_rms, eye_off_deg: left_off });
        }
    }
    let (frame, unit) = camera_track::perspective_fit(&found, left.size, &left.mirror, &left_eye, width_m)?;
    Ok(Measured { frame, unit, head, stereo: false, marker_rms_px: left_rms, eye_off_deg: left_off })
}

/// Where the pattern's markers would show on an eye's picture now, and whether all four are well inside it: if not, the camera is not in view.
pub fn pattern_in_view(eye: &Matrix34, mirror: &Mirror, size: [f32; 2], markers: &[[f32; 3]; 4]) -> Option<[[f32; 2]; 4]> {
    let q = [project(eye, mirror, size, markers[0])?, project(eye, mirror, size, markers[1])?, project(eye, mirror, size, markers[2])?, project(eye, mirror, size, markers[3])?];
    let (mx, my) = (size[0] * IN_VIEW_MARGIN, size[1] * IN_VIEW_MARGIN);
    q.iter().all(|p| p[0] >= mx && p[1] >= my && p[0] <= size[0] - mx && p[1] <= size[1] - my).then_some(q)
}

/// The part of an eye's picture to read for the pattern and the panel inside it, with room for the picture's age (`slack` of its size).
pub fn area_for(predicted: &[[f32; 2]; 4], size: [f32; 2], slack: f32) -> [u32; 4] {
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
    /// Found, but the hand holding it moved too much to say where it is in the hand.
    Moving,
}

/// What the button and the line under the camera show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Shown {
    #[default]
    Idle,
    Measuring,
    /// Put right, by so many millimetres and tenths of a degree.
    Done { by_mm: u32, deg_tenths: u32 },
    Missed(Missed),
}

/// One picture's measure as the press keeps it: in the hand that holds the panel (its frame), or in the room when it lies.
#[derive(Clone, Copy, Debug)]
struct Sample {
    panel: Matrix34,
    unit: f32,
}

/// The decision a press ends with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// Put the copy at `panel` (in the holding hand's frame when `held`, else in the room), `unit` metres a unit.
    Put { held: Option<usize>, panel: Matrix34, unit: f32, pictures: usize },
    Missed(Missed),
}

/// A press of Reposition: the pattern frozen where the copy was, pictures' measures gathered until enough agree or the time is up.
#[derive(Clone, Debug, Default)]
pub struct Reposition {
    /// While measuring: when it began, the plane the pattern (and the tools) stand on, and which hand held the copy.
    measuring: Option<(Instant, Matrix34, f32, Option<usize>)>,
    samples: Vec<Sample>,
    /// Measures left aside because the holding hand moved.
    moving: u32,
    /// The heads and hands of the last half second, to find a picture's moment by its head.
    kept: VecDeque<(Instant, Matrix34, [Option<Matrix34>; 2])>,
    said: Option<(Instant, Shown)>,
    /// When the last press was made.
    began: Option<Instant>,
}

impl Reposition {
    /// The button: measuring begins with the copy's plane now (`frame`, `unit`) and its holding hand. `in_view`: whether the pattern there is
    /// in the eye's view at all (else it says so at once, nothing shown).
    pub fn press(&mut self, now: Instant, frame: Matrix34, unit: f32, held: Option<usize>, in_view: bool) {
        self.samples.clear();
        self.moving = 0;
        self.began = Some(now);
        if !in_view {
            self.measuring = None;
            self.said = Some((now, Shown::Missed(Missed::NotInView)));
            return;
        }
        self.measuring = Some((now, frame, unit, held));
        self.said = Some((now, Shown::Measuring));
    }

    /// Measuring now: the plane the pattern and the tools stand on (frozen in the room for the measure).
    pub fn frozen(&self) -> Option<(Matrix34, f32)> {
        self.measuring.map(|(_, f, u, _)| (f, u))
    }

    pub fn is_measuring(&self) -> bool {
        self.measuring.is_some()
    }

    /// The camera closed, or its tools went: nothing goes on.
    pub fn cancel(&mut self) {
        self.measuring = None;
        self.samples.clear();
        self.said = None;
    }

    /// Each overlay turn: the head and the hands now (as SteamVR has them, not predicted), kept to date pictures by.
    pub fn turn(&mut self, now: Instant, head: Option<Matrix34>, hands: [Option<Matrix34>; 2]) {
        if let Some(head) = head {
            self.kept.push_back((now, head, hands));
        }
        while self.kept.front().is_some_and(|(t, ..)| now.saturating_duration_since(*t) > HEADS_KEPT_FOR) {
            self.kept.pop_front();
        }
    }

    /// One picture pair's measure. Held: put in the holding hand as it was when that picture was made (found by the head the picture's markers
    /// say), and only if the hand was still around then.
    pub fn measured(&mut self, m: &Measured) -> Result<(), &'static str> {
        let Some((_, _, _, held)) = self.measuring else { return Err("not measuring") }; // i18n: not shown (diagnostics)
        let Some(held) = held else {
            self.samples.push(Sample { panel: m.frame, unit: m.unit });
            return Ok(());
        };
        let Some(i) = (0..self.kept.len()).min_by(|&a, &b| turned_deg(&self.kept[a].1, &m.head).total_cmp(&turned_deg(&self.kept[b].1, &m.head))) else {
            return Err("no head kept"); // i18n: not shown (diagnostics)
        };
        let (at, head, hands) = self.kept[i];
        if turned_deg(&head, &m.head) > HEAD_MATCH_DEG {
            return Err("the picture's head matches none of the last half second's"); // i18n: not shown (diagnostics)
        }
        let Some(hand) = hands[held] else { return Err("the holding hand was not tracked") }; // i18n: not shown (diagnostics)
        let still = self.kept.iter().filter(|(t, ..)| (if *t > at { *t - at } else { at - *t }) <= Duration::from_millis(60)).all(|(_, _, h)| {
            h[held].is_some_and(|h| apart_m(&h, &hand) <= HAND_STILL_M && turned_deg(&h, &hand) <= HAND_STILL_DEG)
        });
        if !still {
            self.moving += 1;
            return Err("the holding hand moved around the picture's moment"); // i18n: not shown (diagnostics)
        }
        self.samples.push(Sample { panel: then(&undone(&hand), &m.frame), unit: m.unit });
        Ok(())
    }

    /// Whether the press is over, and how. Over as soon as [`AGREEING`] measures agree, or at [`MEASURE_AT_MOST`] with two that do.
    pub fn decide(&mut self, now: Instant) -> Option<Outcome> {
        let (began, _, _, held) = self.measuring?;
        let late = now.saturating_duration_since(began) >= MEASURE_AT_MOST;
        let agreed = agreeing(&self.samples);
        let enough = agreed.as_ref().is_some_and(|(n, ..)| *n >= AGREEING) || (late && agreed.as_ref().is_some_and(|(n, ..)| *n >= 2));
        if enough {
            let (pictures, panel, unit) = agreed?;
            self.measuring = None;
            return Some(Outcome::Put { held, panel, unit, pictures });
        }
        if late {
            self.measuring = None;
            let why = if self.moving > 0 && self.samples.len() < 2 { Missed::Moving } else { Missed::NotFound };
            self.said = Some((now, Shown::Missed(why)));
            return Some(Outcome::Missed(why));
        }
        None
    }

    /// How long since the last press.
    pub fn took(&self, now: Instant) -> Duration {
        self.began.map_or(Duration::ZERO, |at| now.saturating_duration_since(at))
    }

    /// The result, said once applied: by how far the tools moved.
    pub fn done(&mut self, now: Instant, by_m: f32, deg: f32) {
        self.said = Some((now, Shown::Done { by_mm: (by_m * 1000.0).round() as u32, deg_tenths: (deg * 10.0).round() as u32 }));
    }

    /// What shows now.
    pub fn shown(&self, now: Instant) -> Shown {
        match self.said {
            Some((_, Shown::Measuring)) if self.measuring.is_some() => Shown::Measuring,
            Some((at, s)) if !matches!(s, Shown::Measuring) && now.saturating_duration_since(at) < SAID_FOR => s,
            _ => Shown::Idle,
        }
    }
}

/// The largest set of measures within [`AGREE_M`] and [`AGREE_DEG`] of their median: how many, their mean (place, turn) and unit.
fn agreeing(samples: &[Sample]) -> Option<(usize, Matrix34, f32)> {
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
    let close: Vec<&Sample> = samples.iter().filter(|s| norm(sub(col(&s.panel, 3), middle)) <= AGREE_M && turned_deg(&s.panel, &pivot.panel) <= AGREE_DEG).collect();
    if close.is_empty() {
        return None;
    }
    let n = close.len() as f32;
    let at: [f32; 3] = std::array::from_fn(|i| close.iter().map(|s| s.panel.m[i][3]).sum::<f32>() / n);
    // Mean turn: the mean of small turns about the pivot's.
    let base = rot(&pivot.panel);
    let w: [f32; 3] = close.iter().map(|s| log(mul3(transpose(base), rot(&s.panel)))).fold([0.0; 3], |a, b| std::array::from_fn(|i| a[i] + b[i] / n));
    let unit = close.iter().map(|s| s.unit).sum::<f32>() / n;
    Some((close.len(), with_rot(mul3(base, exp(w)), at), unit))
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

/// What the overlay's turn tells the reader for its next pictures: where the markers are in the room, the eyes as SteamVR says them now, how
/// each eye's picture covers its view, and the panel's width as believed (for a one-eyed solve).
#[derive(Clone, Copy, Debug)]
pub struct Aim {
    pub markers: [[f32; 3]; 4],
    pub eyes: [Matrix34; 2],
    pub eye_to_head: [Matrix34; 2],
    pub mirrors: [Mirror; 2],
    pub width_m: f32,
}

/// The part of the picture read around the predicted markers, as a share of the pattern's size: a late picture of a turning head is a few percent
/// off; a quick turn more.
const READ_SLACK: f32 = 0.18;

/// One press's reader: its own thread reads SteamVR's compositor pictures of both eyes (the same frame's, when SteamVR allows), only around the
/// pattern, and measures each pair. Started at the press, stopped at its end; the pictures go no further than the reading of them.
pub struct Looker {
    aim: std::sync::Arc<std::sync::Mutex<Option<Aim>>>,
    out: std::sync::Arc<std::sync::Mutex<Vec<Result<Measured, &'static str>>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Looker {
    /// `keep`: a folder where the first pair read with every marker found is saved (the sandbox's evidence), else nothing is written.
    pub fn start(source: orbiters_openvr::compositor::MirrorSource, adapter: Option<u32>, keep: Option<std::path::PathBuf>) -> Self {
        use std::sync::{atomic::AtomicBool, Arc, Mutex};
        let (aim, out, stop) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let (a, o, st) = (aim.clone(), out.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("camera reposition".into()) // i18n: not shown (thread name)
            .spawn(move || look(source, adapter, &a, &o, &st, keep))
            .ok();
        Self { aim, out, stop, thread }
    }

    pub fn aim(&self, aim: Aim) {
        use orbiters_core::locks::*;
        *self.aim.locked() = Some(aim);
    }

    /// The measures since the last call.
    pub fn take(&self) -> Vec<Result<Measured, &'static str>> {
        use orbiters_core::locks::*;
        std::mem::take(&mut *self.out.locked())
    }

    pub fn stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|t| t.is_finished())
    }

    /// Only at teardown (before the borrowed SteamVR client dies), or after [`Looker::finished`].
    pub fn finish(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Looker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Every marker and VRChat's panel on one eye's picture, read with the eye as SteamVR says it now.
pub fn shot_of(picture: &orbiters_openvr::mirror::EyePicture, mirror: Mirror, eye: Matrix34, markers: &[[f32; 3]; 4]) -> EyeShot {
    let size = [picture.whole[0] as f32, picture.whole[1] as f32];
    let predicted = markers.map(|p| project(&eye, &mirror, size, p));
    let mut found = [None; 4];
    if let [Some(a), Some(b), Some(c), Some(d)] = predicted {
        let all = [a, b, c, d];
        let (radius, search) = marker_sizes(&all, 0.0, &eye, [0.0; 3]);
        let from = [picture.from[0] as f32, picture.from[1] as f32];
        found = all.map(|q| find_marker(&picture.rgba, picture.width as usize, picture.height as usize, from, q, search, radius).map(|m| m.at));
    }
    EyeShot { size, mirror, eye, markers: found, panel: super::camera_frames::found_on(picture) }
}

fn look(
    source: orbiters_openvr::compositor::MirrorSource,
    adapter: Option<u32>,
    aim: &std::sync::Mutex<Option<Aim>>,
    out: &std::sync::Mutex<Vec<Result<Measured, &'static str>>>,
    stop: &std::sync::atomic::AtomicBool,
    mut keep: Option<std::path::PathBuf>,
) {
    use orbiters_core::locks::*;
    use std::sync::atomic::Ordering;
    let reader = match orbiters_openvr::mirror::EyeReader::new(adapter) {
        Ok(reader) => reader,
        Err(error) => {
            super::super::vr_log::line(&format!("camera reposition: no reader for the eyes: {error}")); // i18n: not shown (diagnostics)
            out.locked().push(Err("no reader for the eyes")); // i18n: not shown (diagnostics)
            return;
        }
    };
    let mut whole: Option<[f32; 2]> = None;
    let mut last_index = None;
    let keep_timing = keep.is_some();
    while !stop.load(Ordering::Relaxed) {
        let began = Instant::now();
        let Some(now) = *aim.locked() else {
            std::thread::sleep(Duration::from_millis(4));
            continue;
        };
        // The parts of each eye around the markers as they would show now (the whole eye once, to learn its size).
        let areas = whole.map(|size| {
            std::array::from_fn(|k| {
                let q = now.markers.map(|p| project(&now.eyes[k], &now.mirrors[k], size, p).unwrap_or([size[0] / 2.0, size[1] / 2.0]));
                Some(area_for(&q, size, READ_SLACK))
            })
        });
        // The first read only learns the eyes' size: a whole eye is millions of pixels.
        let tiny = Some([0, 0, 8, 8]);
        match reader.read_pair(source, areas.unwrap_or([tiny, tiny])) {
            Ok(([left, right], index)) => {
                let first = whole.is_none();
                whole = Some([left.whole[0] as f32, left.whole[1] as f32]);
                if first {
                    continue;
                }
                let read_ms = began.elapsed().as_secs_f32() * 1000.0;
                // The same compositor frame as the last pair: nothing new to measure.
                if index.is_some() && index == last_index {
                    std::thread::sleep(Duration::from_millis(3));
                    continue;
                }
                last_index = index;
                let shots = [shot_of(&left, now.mirrors[0], now.eyes[0], &now.markers), shot_of(&right, now.mirrors[1], now.eyes[1], &now.markers)];
                let found_ms = began.elapsed().as_secs_f32() * 1000.0 - read_ms;
                let result = if shots[0].markers.iter().all(Option::is_some) {
                    measure(&shots[0], shots[1].markers.iter().all(Option::is_some).then_some(&shots[1]), &now.markers, now.eye_to_head, now.width_m)
                } else {
                    Err("not every marker found on the left eye")  // i18n: not shown (diagnostics)
                };
                if keep_timing {
                    super::super::vr_log::line(&format!("camera reposition: pair {}x{} + {}x{} px read in {read_ms:.0} ms, found in {found_ms:.0} ms, solved in {:.0} ms; markers {:?} / {:?}, panel {} / {}", left.width, left.height, right.width, right.height, began.elapsed().as_secs_f32() * 1000.0 - read_ms - found_ms, shots[0].markers.map(|m| m.is_some()), shots[1].markers.map(|m| m.is_some()), shots[0].panel.is_some(), shots[1].panel.is_some())); // i18n: not shown (diagnostics)
                }
                if result.is_ok() {
                    if let Some(folder) = keep.take() {
                        for (picture, side) in [(&left, "left"), (&right, "right")] {
                            let mut rgba = picture.rgba.clone();
                            rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
                            if let Some(image) = image::RgbaImage::from_raw(picture.width, picture.height, rgba) {
                                let _ = image.save(folder.join(format!("reposition-read-{side}.png")));
                            }
                        }
                        let info = serde_json::json!({ "from": [left.from, right.from], "whole": left.whole, "markers": [shots[0].markers, shots[1].markers], "panel_found": [shots[0].panel.is_some(), shots[1].panel.is_some()] });
                        let _ = std::fs::write(folder.join("reposition-read.json"), info.to_string());
                    }
                }
                out.locked().push(result);
            }
            Err(error) => {
                super::super::vr_log::line(&format!("camera reposition: the eyes cannot be read: {error}")); // i18n: not shown (diagnostics)
                out.locked().push(Err("the eyes cannot be read")); // i18n: not shown (diagnostics)
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        std::thread::sleep(Duration::from_millis(8).saturating_sub(began.elapsed()));
    }
}

#[cfg(test)]
mod tests;
