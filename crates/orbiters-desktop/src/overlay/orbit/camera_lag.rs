//! How far behind the holding controller VRChat shows its camera panel, learnt live, and the tools held back by as much (batch 1207,
//! round 3).
//!
//! Round 2's frames: every frame judged with our tools 0.2-0.4 of the panel's width off VRChat's panel came with the hand turning at
//! 190-270°/s, while N4N0's marks put the panel within millimetres of our copy whenever the hand was still. The tools ride SteamVR's
//! newest pose of the controller (`SetOverlayTransformTrackedDeviceRelative`); VRChat's panel is drawn where the controller was some tens
//! of milliseconds earlier. The place was right, the time was not.
//!
//! The lag is measured, never assumed, and kept as it changes with VRChat's frame rate and load:
//! - **By N4N0's marks (first).** A burst's pictures, each dated by SteamVR's frame clock, give VRChat's panel in the room at their
//!   moments. With the hand moving over them, the lag is the time shift at which the controller as it was that much earlier, times one
//!   grip, explains them all ([`solve`]); grip and lag come out together.
//! - **By rotation agreement (without the marks, and as a running cross-check).** How far VRChat's OSC pose stream turns behind the
//!   controller ([`turn_shift`]: the angle turned between two of VRChat's poses is the same in any world, so its world is not needed).
//!   That shift is VRChat's lag *plus* OSC's own delivery (VRChat sends after its frame, we read it later): the two are told apart by
//!   measuring both whenever the marks are there and keeping their difference ([`Lag::offset_ms`]), which is then taken off the
//!   rotation's shift when they are not. Without a delivery measurement the shift remains diagnostic.
//!
//! A fit carries both its residual uncertainty and the picture clock's error.
//! A frame-uncertain fit supports only its lower delay bound. Disagreeing
//! bursts cannot lend one another confidence. OSC shifts require an independent
//! delivery calibration at the observed rate.
//!
//! The filter operates on timestamped predicted poses. Its final rigid correction
//! is checked against the history at each possible lag, including intermediate
//! turns. Grip calibration uses the same interval plus the picture's own dating
//! error and the actual panel dimensions.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use orbiters_openvr::Matrix34;

use super::camera_reckon::{then, undone};

/// How long the controllers' poses are kept (the rotation agreement looks back over its window).
pub const KEEP: Duration = Duration::from_secs(10);
/// Two kept poses further apart than this are not blended between (a stall, a lost controller).
pub const GAP: Duration = Duration::from_millis(60);
/// The lags looked at (ms): VRChat could predict past us (a little under 0), or lag up to several of its frames.
pub const LAG_FROM_MS: f32 = 0.0;
pub const LAG_TO_MS: f32 = 200.0;
/// A turn of the grip counts as this far off at the panel's corners (m a radian).
pub const LEVER_M: f32 = 0.2;
/// The marks' pictures must agree on one grip within this (mm, root mean square) at their lag.
pub const SOLVE_RESIDUAL_MM: f32 = 12.0;
/// And the hand must have turned this much over them (or moved [`SOLVE_MOVED_M`]), else no lag can be seen in them.
pub const SOLVE_TURNED_DEG: f32 = 6.0;
pub const SOLVE_MOVED_M: f32 = 0.04;
/// A lag found must fit clearly better than lags this far either side (×[`SHARP`] the cost).
pub const SHARP_MS: f32 = 15.0;
pub const SHARP: f32 = 2.0;
/// The pictures' own noise at the panel (mm): lags whose grip explains them within the best fit plus this are as good as the best.
pub const NOISE_MM: f32 = 2.0;
/// An independent ceiling even if the driver or game leaves the timing model.
/// Sixty mm allows a full 50 ms correction on a straight 1.2 m/s carry.
const MAX_TOOL_TRAVEL_M: f32 = 0.060;
/// A lag is applied only when known within this (ms, half the range it may be in): 12 ms is 8 mm at 0.7 m/s, 3.6° at 300°/s.
pub const TIGHT_MS: f32 = 12.0;
/// How far the panel's corners may move over the lag's uncertainty for a measure's grip to be taken from it (m).
pub const STILL_CORNERS_M: f32 = 0.004;
/// Half of the full search range when no timing evidence is available.
pub const UNKNOWN_LAG_MS: f32 = 100.0;
/// The panel's corners in its own frame (m): 280 x 158 mm.
const CORNERS: [[f32; 3]; 4] = [[-0.14, -0.079, 0.0], [0.14, -0.079, 0.0], [0.14, 0.079, 0.0], [-0.14, 0.079, 0.0]];
/// VRChat's poses that count for the rotation agreement: two this far apart at most and least, turned at least this much.
pub const PAIR_MOST: Duration = Duration::from_millis(150);
pub const PAIR_LEAST: Duration = Duration::from_millis(40);
pub const PAIR_TURNED_DEG: f32 = 3.0;
/// Pairs the rotation agreement needs, over at most the last [`SHIFT_WINDOW`], tried once every [`SHIFT_EVERY`].
pub const PAIRS_LEAST: usize = 6;
pub const SHIFT_WINDOW: Duration = Duration::from_secs(8);
pub const SHIFT_EVERY: Duration = Duration::from_secs(1);
/// A marks measure counts while VRChat runs within this share of the frame rate it was made at, for this long.
pub const SAME_RATE: f32 = 0.15;
pub const MARKS_FOR: Duration = Duration::from_secs(600);
/// A rotation shift counts for this long.
pub const SHIFT_FOR: Duration = Duration::from_secs(30);
/// Said again when it moves this much (ms), or its source or VRChat's frame rate (share) changes.
pub const SAY_MS: f32 = 3.0;
pub const SAY_RATE: f32 = 0.1;
/// The turn back is eased towards each new one by this share a turn (light: a frame's jitter of SteamVR's poses is not carried).
pub const BACK_EASE: f32 = 0.5;
/// The poses the lag ago missing (a gap in the controller's poses): the last turn back is kept this long, then eased out, never dropped
/// at once (Astra, round 4: a 60 ms gap made the whole correction vanish in one turn, a 35 mm step at 0.7 m/s).
pub const BACK_HOLD: Duration = Duration::from_millis(100);

fn angle_deg(a: &Matrix34, b: &Matrix34) -> f32 {
    let tr: f32 = (0..3).map(|c| (0..3).map(|i| a.m[i][c] * b.m[i][c]).sum::<f32>()).sum();
    ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
}

/// How far a turn back is from none (m at the panel's edge, as [`LEVER_M`] counts a turn).
fn off_identity(m: &Matrix34) -> f32 {
    let id = identity();
    apart_m(m, &id) + LEVER_M * angle_deg(m, &id).to_radians()
}

fn apart_m(a: &Matrix34, b: &Matrix34) -> f32 {
    (0..3).map(|i| (a.m[i][3] - b.m[i][3]).powi(2)).sum::<f32>().sqrt()
}

fn corner(frame: &Matrix34, c: [f32; 3], width: f32) -> [f32; 3] {
    std::array::from_fn(|i| frame.m[i][3] + (frame.m[i][0] * c[0] + frame.m[i][1] * c[1]) * width / 0.28)
}

pub(super) fn corner_distance(a: &Matrix34, b: &Matrix34, width: f32) -> f32 {
    CORNERS
        .iter()
        .map(|&c| {
            let (x, y) = (corner(a, c, width), corner(b, c, width));
            (0..3).map(|i| (x[i] - y[i]).powi(2)).sum::<f32>().sqrt()
        })
        .fold(0.0, f32::max)
}

/// The difference between two rigid placements. The rotation columns are
/// scaled by the maximum distance of a tool from the panel centre.
#[derive(Clone, Copy)]
struct PanelTravel([[f32; 3]; 4]);

/// Check the displacement of the complete tool set before using a controller
/// from another pose stream (including after a SteamVR tracking-space reset).
pub(super) fn scene_plane(from: Matrix34, to: Matrix34, reach: f32) -> Option<(Matrix34, bool)> {
    let travel = |p: &Matrix34| PanelTravel::between(&from, p, reach).bound(std::f32::consts::FRAC_1_SQRT_2);
    let distance = travel(&to);
    if !distance.is_finite() {
        return None;
    }
    if distance <= MAX_TOOL_TRAVEL_M {
        return Some((to, false));
    }
    // A fast roll moves a distant corner much farther than the panel centre.
    // Approach the measured render plane up to the ceiling without snapping
    // back to the live hand at the instant a corner crosses it.
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..10 {
        let mid = (lo + hi) * 0.5;
        if travel(&blend(&from, &to, mid)) <= MAX_TOOL_TRAVEL_M {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some((blend(&from, &to, lo), true))
}

impl PanelTravel {
    fn between(from: &Matrix34, to: &Matrix34, reach: f32) -> Self {
        Self(std::array::from_fn(|j| std::array::from_fn(|i|
            (to.m[i][j] - from.m[i][j]) * if j == 3 { 1.0 } else { reach }
        )))
    }

    /// The centre translation plus a bound on the rotation of any tool in
    /// the sphere. The Frobenius norm works for any matrix. For the difference
    /// of two rotations its two nonzero singular values are equal.
    fn bound(&self, rotation_factor: f32) -> f32 {
        use super::super::floating::space::{dot, length};
        let rotation = self.0[..3].iter().map(|&v| dot(v, v)).sum::<f32>().sqrt();
        length(self.0[3]) + rotation * rotation_factor
    }

    /// An upper bound on overshoot along each tool's applied displacement d.
    /// Write d = share * native + axis x d + residual. The cross product is
    /// perpendicular to d at EVERY point (also between the tested corners).
    /// Since share is in [0,1], only residual can add overshoot. This matters
    /// on a turn: two displacements along an arc need not be parallel.
    fn ahead_of(&self, native: &Self) -> f32 {
        use super::super::floating::space::{add, cross, dot, scale, sub, unit};
        let along: f32 = self.0.iter().zip(native.0).map(|(&d, n)| dot(d, n)).sum();
        if along <= 0.0 { return self.bound(1.0) }
        let travel: f32 = self.0.iter().map(|&d| dot(d, d)).sum();
        let share = (travel / along).min(1.0);
        let mut residual = Self(std::array::from_fn(|j| sub(self.0[j], scale(native.0[j], share))));
        let turn = self.0.iter().zip(residual.0).fold([0.; 3], |sum, (&d, e)| add(sum, cross(d, e)));
        if let Some(axis) = unit(turn) {
            let sideways = self.0.map(|d| cross(axis, d));
            let amount: f32 = sideways.iter().zip(residual.0).map(|(&v, e)| dot(v, e)).sum();
            let squared: f32 = sideways.iter().map(|&v| dot(v, v)).sum();
            if squared > 0.0 {
                for (e, v) in residual.0.iter_mut().zip(sideways) {
                    *e = sub(*e, scale(v, amount / squared));
                }
            }
        }
        residual.bound(1.0)
    }
}

fn shifted(t: Instant, ms: f32) -> Option<Instant> {
    let d = Duration::from_secs_f32(ms.abs() / 1000.0);
    if ms >= 0.0 { t.checked_sub(d) } else { t.checked_add(d) }
}

/// A frame's turn as a unit quaternion `[x, y, z, w]`.
fn quat(m: &Matrix34) -> [f32; 4] {
    let r = &m.m;
    let trace = r[0][0] + r[1][1] + r[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(r[2][1] - r[1][2]) / s, (r[0][2] - r[2][0]) / s, (r[1][0] - r[0][1]) / s, 0.25 * s]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        [0.25 * s, (r[0][1] + r[1][0]) / s, (r[0][2] + r[2][0]) / s, (r[2][1] - r[1][2]) / s]
    } else if r[1][1] > r[2][2] {
        let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        [(r[0][1] + r[1][0]) / s, 0.25 * s, (r[1][2] + r[2][1]) / s, (r[0][2] - r[2][0]) / s]
    } else {
        let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        [(r[0][2] + r[2][0]) / s, (r[1][2] + r[2][1]) / s, 0.25 * s, (r[1][0] - r[0][1]) / s]
    };
    normal(q)
}

fn normal(q: [f32; 4]) -> [f32; 4] {
    let n = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    q.map(|v| v / n)
}

fn frame_of(q: [f32; 4], at: [f32; 3]) -> Matrix34 {
    let [x, y, z, w] = normal(q);
    Matrix34 {
        m: [
            [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w), at[0]],
            [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w), at[1]],
            [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y), at[2]],
        ],
    }
}

/// `a` and `b` mixed by `f` (0: `a`, 1: `b`): places along the line, turns along the shorter way (normalised: the poses are close).
pub fn blend(a: &Matrix34, b: &Matrix34, f: f32) -> Matrix34 {
    let (qa, mut qb) = (quat(a), quat(b));
    if (0..4).map(|i| qa[i] * qb[i]).sum::<f32>() < 0.0 {
        qb = qb.map(|v| -v);
    }
    let q = std::array::from_fn(|i| qa[i] + (qb[i] - qa[i]) * f);
    let at = std::array::from_fn(|i| a.m[i][3] + (b.m[i][3] - a.m[i][3]) * f);
    frame_of(q, at)
}

/// Frames averaged (they are close: a grip measured several times).
fn mean(frames: &[Matrix34]) -> Matrix34 {
    let first = quat(&frames[0]);
    let mut q = [0.0f32; 4];
    let mut at = [0.0f32; 3];
    for f in frames {
        let mut p = quat(f);
        if (0..4).map(|i| first[i] * p[i]).sum::<f32>() < 0.0 {
            p = p.map(|v| -v);
        }
        for i in 0..4 {
            q[i] += p[i];
        }
        for (i, a) in at.iter_mut().enumerate() {
            *a += f.m[i][3] / frames.len() as f32;
        }
    }
    frame_of(q, at)
}

fn identity() -> Matrix34 {
    Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] }
}

fn median(mut v: Vec<f32>) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

/// Both controllers' poses, dated at the moment SteamVR shows them (the poses each turn is placed by are predicted to that moment).
#[derive(Clone, Debug, Default)]
pub struct Poses {
    q: VecDeque<(Instant, [Option<Matrix34>; 2])>,
}

impl Poses {
    pub fn push(&mut self, at: Instant, hands: [Option<Matrix34>; 2]) {
        if self.q.back().is_some_and(|(t, _)| *t >= at) {
            return;
        }
        self.q.push_back((at, hands));
        while self.q.front().is_some_and(|(t, _)| at.saturating_duration_since(*t) > KEEP) {
            self.q.pop_front();
        }
    }

    /// The hand's pose at `t`, blended between the two kept around it; none past either end, across a gap or an untracked pose.
    pub fn at(&self, hand: usize, t: Instant) -> Option<Matrix34> {
        let i = self.q.partition_point(|(a, _)| *a <= t);
        if i == 0 {
            return None;
        }
        let (a, pa) = self.q[i - 1];
        if a == t {
            return pa[hand];
        }
        let (b, pb) = *self.q.get(i)?;
        if b.saturating_duration_since(a) > GAP {
            return None;
        }
        let f = t.saturating_duration_since(a).as_secs_f32() / b.saturating_duration_since(a).as_secs_f32().max(1e-6);
        Some(blend(&pa[hand]?, &pb[hand]?, f))
    }

    /// How fast the hand turns around `t` (°/s over 40 ms either side).
    pub fn turning(&self, hand: usize, t: Instant) -> Option<f32> {
        let span = Duration::from_millis(40);
        let (a, b) = (self.at(hand, t.checked_sub(span)?)?, self.at(hand, t).or_else(|| self.q.back().and_then(|(_, h)| h[hand]))?);
        Some(angle_deg(&a, &b) / span.as_secs_f32())
    }

    pub fn newest(&self) -> Option<Instant> {
        self.q.back().map(|(t, _)| *t)
    }

    /// Visit both interpolated ends and every tracked pose between them. An interior
    /// reversal or tracking hole matters even when the two endpoints coincide.
    fn interval(&self, hand: usize, from: Instant, to: Instant, mut visit: impl FnMut(Matrix34)) -> Option<()> {
        visit(self.at(hand, from)?);
        let mut last = from;
        let start = self.q.partition_point(|(at, _)| *at <= from);
        for (at, hands) in self.q.range(start..).take_while(|(at, _)| *at < to) {
            if at.duration_since(last) > GAP {
                return None;
            }
            visit(hands[hand]?);
            last = *at;
        }
        if to.duration_since(last) > GAP {
            return None;
        }
        visit(self.at(hand, to)?);
        Some(())
    }

    /// How fast the hand moves around `t` (m/s over 40 ms).
    pub fn moving(&self, hand: usize, t: Instant) -> Option<f32> {
        let span = Duration::from_millis(40);
        let (a, b) = (self.at(hand, t.checked_sub(span)?)?, self.at(hand, t).or_else(|| self.q.back().and_then(|(_, h)| h[hand]))?);
        Some(apart_m(&a, &b) / span.as_secs_f32())
    }
}

/// One picture of VRChat's panel by N4N0's marks: its moment (SteamVR's frame clock) and the panel in the room then.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    pub at: Instant,
    pub room: Matrix34,
    /// How well its moment is known (ms, half the range): Reposition's picture clock.
    pub time_ms: f32,
}

/// What a burst's pictures say: the lag (ms), the grip it implies (the panel in the holding hand's frame `lag` earlier), how well one
/// grip explains them at that lag and at none (mm), how far the hand turned over them (°), and how many there were.
#[derive(Clone, Copy, Debug)]
pub struct Solved {
    pub lag_ms: f32,
    pub grip: Matrix34,
    pub residual_mm: f32,
    pub at_zero_mm: f32,
    pub turned_deg: f32,
    pub pictures: usize,
    /// Half the range of lags that explain the pictures as well, within their noise (ms).
    pub fit_ms: f32,
    /// The lag's uncertainty with the pictures' moments' own (ms): what decides whether it is applied ([`TIGHT_MS`]).
    pub within_ms: f32,
}

/// How far apart the grips the pictures imply at `lag_ms` are (m², mean square at the panel), and their mean.
fn spread(pictures: &[Picture], poses: &Poses, hand: usize, lag_ms: f32) -> Option<(f32, Matrix34)> {
    let grips: Vec<Matrix34> = pictures.iter().map(|p| Some(then(&undone(&poses.at(hand, shifted(p.at, lag_ms)?)?), &p.room))).collect::<Option<_>>()?;
    let m = mean(&grips);
    let cost = grips.iter().map(|g| apart_m(g, &m).powi(2) + (LEVER_M * angle_deg(g, &m).to_radians()).powi(2)).sum::<f32>() / grips.len() as f32;
    Some((cost, m))
}

/// The lag and grip that explain a burst's pictures of the panel held in `hand`.
pub fn solve(pictures: &[Picture], poses: &Poses, hand: usize) -> Result<Solved, &'static str> {
    if pictures.len() < 3 {
        return Err("fewer than three pictures"); // i18n: not shown (diagnostics)
    }
    let hands: Vec<Matrix34> = pictures.iter().map(|p| poses.at(hand, p.at)).collect::<Option<_>>().ok_or("the hand's poses at the pictures are not kept")?; // i18n: not shown (diagnostics)
    let turned = hands.iter().flat_map(|a| hands.iter().map(move |b| angle_deg(a, b))).fold(0.0f32, f32::max);
    let moved = hands.iter().flat_map(|a| hands.iter().map(move |b| apart_m(a, b))).fold(0.0f32, f32::max);
    if turned < SOLVE_TURNED_DEG && moved < SOLVE_MOVED_M {
        return Err("the hand barely moved over the pictures: no lag to see"); // i18n: not shown (diagnostics)
    }
    let cost = |ms: f32| spread(pictures, poses, hand, ms).map(|(c, _)| c);
    let mut best: Option<(f32, f32)> = None;
    let mut ms = LAG_FROM_MS;
    while ms <= LAG_TO_MS {
        if let Some(c) = cost(ms) {
            if best.is_none_or(|(_, b)| c < b) {
                best = Some((ms, c));
            }
        }
        ms += 2.0;
    }
    let (coarse, _) = best.ok_or("no lag has the hand's poses for every picture")?; // i18n: not shown (diagnostics)
    let mut fine = best.unwrap();
    let mut ms = (coarse - 2.0).max(LAG_FROM_MS);
    while ms <= (coarse + 2.0).min(LAG_TO_MS) {
        if let Some(c) = cost(ms).filter(|c| *c < fine.1) {
            fine = (ms, c);
        }
        ms += 0.25;
    }
    let (lag_ms, c) = fine;
    let residual_mm = c.sqrt() * 1000.0;
    if residual_mm > SOLVE_RESIDUAL_MM {
        return Err("no one lag makes the pictures agree on a grip"); // i18n: not shown (diagnostics)
    }
    let sides = [cost(lag_ms - SHARP_MS), cost(lag_ms + SHARP_MS)];
    if sides.iter().flatten().any(|s| *s < c.max(1e-8) * SHARP) {
        return Err("the pictures fit lags far apart alike"); // i18n: not shown (diagnostics)
    }
    let (_, grip) = spread(pictures, poses, hand, lag_ms).ok_or("no grip at the lag")?; // i18n: not shown (diagnostics)
    let at_zero_mm = cost(0.0).map_or(f32::NAN, |c| c.sqrt() * 1000.0);
    // The lags as good as the best within the pictures' noise: walked out in 0.5 ms steps either side.
    let good = |ms: f32| cost(ms).is_some_and(|c| c.sqrt() * 1000.0 <= residual_mm + NOISE_MM);
    let mut lo = lag_ms;
    while lo > LAG_FROM_MS - 50.0 && good(lo - 0.5) {
        lo -= 0.5;
    }
    let mut hi = lag_ms;
    while hi < LAG_TO_MS + 50.0 && good(hi + 0.5) {
        hi += 0.5;
    }
    // A second equally good minimum after a reversal belongs to the same
    // uncertainty interval. Missing history cannot rule out that hypothesis.
    for ms in (0..=LAG_TO_MS as u32).step_by(2) {
        let ms = ms as f32;
        if cost(ms).is_none() || good(ms) {
            lo = lo.min(ms);
            hi = hi.max(ms);
        }
    }
    let fit_ms = (hi - lag_ms).max(lag_ms - lo) + 0.25;
    let time_ms = pictures.iter().map(|p| p.time_ms).fold(0.0f32, f32::max);
    let within_ms = fit_ms + time_ms;
    Ok(Solved { lag_ms, grip, residual_mm, at_zero_mm, turned_deg: turned, pictures: pictures.len(), fit_ms, within_ms })
}

/// How far VRChat's poses of its panel (`heard`: received, the pose's turn) turn behind the controller in `hand`: the shift (ms) at which
/// the angle the controller turned between two of VRChat's poses' moments best matches the angle VRChat's panel turned between them; with
/// the RMS of the match (°) and the pairs used. A pose of none breaks the pairs (a walk, a let-go, the other hand).
pub fn turn_shift(heard: &[(Instant, Option<Matrix34>)], poses: &Poses, hand: usize) -> Result<(f32, f32, usize), &'static str> {
    // Pairs across 40-150 ms of unbroken poses, one after another (none sharing a pose): VRChat sends a pose every frame it moves at a
    // steady 72 Hz, so pairs of neighbours (14 ms) would turn too little to say anything (Astra, round 4).
    let mut pairs: Vec<(Instant, Instant, f32)> = Vec::new();
    let mut i = 0;
    while i < heard.len() {
        let Some(ra) = heard[i].1 else {
            i += 1;
            continue;
        };
        let a = heard[i].0;
        let mut j = i + 1;
        let mut found = None;
        while j < heard.len() {
            let Some(rb) = heard[j].1 else { break };
            let span = heard[j].0.saturating_duration_since(a);
            if span > PAIR_MOST {
                break;
            }
            if span >= PAIR_LEAST {
                found = Some((j, heard[j].0, angle_deg(&ra, &rb)));
                break;
            }
            j += 1;
        }
        match found {
            Some((j, b, turned)) => {
                if turned >= PAIR_TURNED_DEG {
                    pairs.push((a, b, turned));
                }
                i = j;
            }
            None => i += 1,
        }
    }
    if pairs.len() < PAIRS_LEAST {
        return Err("too few of VRChat's poses with its panel turning"); // i18n: not shown (diagnostics)
    }
    let cost = |ms: f32| -> Option<f32> {
        let mut sum = 0.0;
        for (a, b, turned) in &pairs {
            let (ha, hb) = (poses.at(hand, shifted(*a, ms)?)?, poses.at(hand, shifted(*b, ms)?)?);
            sum += (turned - angle_deg(&ha, &hb)).powi(2);
        }
        Some(sum / pairs.len() as f32)
    };
    let mut best: Option<(f32, f32)> = None;
    let mut ms = 0.0;
    while ms <= LAG_TO_MS + 100.0 {
        if let Some(c) = cost(ms) {
            if best.is_none_or(|(_, b)| c < b) {
                best = Some((ms, c));
            }
        }
        ms += 2.0;
    }
    let (coarse, c0) = best.ok_or("the controller's poses do not reach back to VRChat's")?; // i18n: not shown (diagnostics)
    let mut fine = (coarse, c0);
    let mut ms = coarse - 2.0;
    while ms <= coarse + 2.0 {
        if let Some(c) = cost(ms).filter(|c| *c < fine.1) {
            fine = (ms, c);
        }
        ms += 0.5;
    }
    let sides = [cost(fine.0 - 2.0 * SHARP_MS), cost(fine.0 + 2.0 * SHARP_MS)];
    if sides.iter().flatten().any(|s| *s < fine.1.max(0.01) * 1.5) {
        return Err("VRChat's turns fit shifts far apart alike"); // i18n: not shown (diagnostics)
    }
    Ok((fine.0, fine.1.sqrt(), pairs.len()))
}

/// Where the lag now comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// N4N0's marks, at about this frame rate of VRChat's.
    Marks,
    /// VRChat's OSC poses turning behind the controller, less the delivery learnt from the marks (or none yet).
    Rotation,
}

/// The lag, learnt as it goes (see the module's notes).
#[derive(Clone, Debug, Default)]
pub struct Lag {
    pub poses: Poses,
    /// The pictures of the measure under way (and the hand holding the panel then).
    pictures: Vec<Picture>,
    pictures_hand: Option<usize>,
    /// Lags by the marks: when, how much (ms), at what frame rate of VRChat's, within how much (ms).
    marks: VecDeque<(Instant, f32, Option<f32>, f32)>,
    /// The completed pictures retained by the measurement fixtures.
    #[cfg(test)]
    measured: Option<(usize, Vec<Picture>)>,
    /// VRChat's poses heard: received, turn, the hand holding it (none: unheld or walking, which breaks the pairs).
    heard: VecDeque<(Instant, Option<Matrix34>, Option<usize>)>,
    /// Rotation shifts: when, how much (ms), at what frame rate.
    shifts: VecDeque<(Instant, f32, Option<f32>)>,
    shift_tried: Option<Instant>,
    shift_observed: Option<Instant>,
    heard_fps: Option<f32>,
    /// Shift less marks lag, each time both were fresh (when, ms, at what frame rate): OSC's own delivery.
    offsets: VecDeque<(Instant, f32, Option<f32>)>,
    offset_for: Option<Instant>,
    /// VRChat's frame intervals (ms), the newest last.
    intervals: VecDeque<f32>,
    current: Option<(f32, Source)>,
    /// What the turn last knew, applied or not: marks (ms, within ms), rotation's shift, delivery.
    known: (Option<(f32, f32)>, Option<f32>, Option<f32>),
    said: Option<(Option<(f32, Source)>, Option<f32>, &'static str)>,
    /// The turn back last shown: its hand, itself, when it last had the poses it needs.
    back_was: Option<(usize, Matrix34, Instant)>,
    transfer: Option<(usize, Instant, Matrix34)>,
}

impl Lag {
    /// The controllers' poses of a turn, dated at the moment SteamVR shows them.
    pub fn pose(&mut self, at: Instant, hands: [Option<Matrix34>; 2]) {
        self.poses.push(at, hands);
    }

    /// The time between VRChat's last two frames (SteamVR's frame timing), when it says.
    pub fn frame_interval(&mut self, ms: f32) {
        if !(1.0..=500.0).contains(&ms) {
            return;
        }
        self.intervals.push_back(ms);
        while self.intervals.len() > 90 {
            self.intervals.pop_front();
        }
    }

    /// VRChat's frame rate (median of its last frames' intervals).
    pub fn fps(&self) -> Option<f32> {
        median(self.intervals.iter().copied().collect()).map(|ms| 1000.0 / ms)
    }

    /// A picture by the marks of the panel held in `hand` (a press's or a burst's).
    pub fn picture(&mut self, at: Instant, room: Matrix34, hand: usize, time_ms: f32) {
        if self.pictures_hand != Some(hand) {
            self.pictures.clear();
            self.pictures_hand = Some(hand);
        }
        self.pictures.push(Picture { at, room, time_ms });
    }

    pub fn clear_pictures(&mut self) {
        self.pictures.clear();
        self.pictures_hand = None;
    }

    pub fn ready_to_fit(&self) -> bool {
        self.pictures.len() >= 3 && self.pictures.last().zip(self.pictures.first())
            .is_some_and(|(b, a)| b.at.saturating_duration_since(a.at) >= Duration::from_millis(100))
    }

    /// Finish the segment and retain its fit, with the time and uncertainty of its evidence. What its pictures say of the lag (none when it had no pictures of a held panel).
    pub fn measure_done(&mut self, now: Instant) -> Option<(usize, Result<Solved, &'static str>)> {
        let hand = self.pictures_hand.take()?;
        let pictures = std::mem::take(&mut self.pictures);
        if pictures.is_empty() {
            return None;
        }
        let solved = solve(&pictures, &self.poses, hand);
        if let Some(s) = solved.as_ref().ok().filter(|s| s.fit_ms <= TIGHT_MS) {
            self.marks.push_back((now, s.lag_ms, self.fps(), s.within_ms));
            while self.marks.len() > 9 {
                self.marks.pop_front();
            }
        }
        #[cfg(test)]
        { self.measured = Some((hand, pictures)); }
        Some((hand, solved))
    }

    /// One of VRChat's poses of its panel (OSC), received then, while `held` held it and the avatar was `walking` or not (a walk turns
    /// VRChat's world: its panel turns without the controller).
    pub fn heard(&mut self, received: Instant, pose: Matrix34, held: Option<usize>, walking: bool, plain: bool) {
        let fps = self.fps();
        if !self.same_rate(self.heard_fps) {
            self.heard.clear();
        }
        self.heard_fps = fps;
        match held {
            // Smooth Movement eases VRChat's poses after the panel and Auto Level turns them: only plain poses say how it turned.
            Some(hand) if !walking && plain => self.heard.push_back((received, Some(pose), Some(hand))),
            // A gap: two poses either side of a walk or a let-go are no pair.
            _ if self.heard.back().is_some_and(|h| h.2.is_some()) => self.heard.push_back((received, None, None)),
            _ => {}
        }
        while self.heard.front().is_some_and(|(t, ..)| received.saturating_duration_since(*t) > SHIFT_WINDOW) {
            self.heard.pop_front();
        }
    }

    /// The delivery learnt (shift less marks lag, ms) at VRChat's present frame rate, when learnt.
    pub fn offset_ms(&self) -> Option<f32> {
        median(self.offsets.iter().filter(|o| self.same_rate(o.2)).map(|o| o.1).collect())
    }

    fn same_rate(&self, at: Option<f32>) -> bool {
        match (at, self.fps()) {
            (Some(a), Some(now)) => (a - now).abs() <= now * SAME_RATE,
            _ => true,
        }
    }

    /// Each turn: tries the rotation agreement once a second, keeps the lag in use, and says when it changed (the line to log).
    pub fn turn(&mut self, now: Instant) -> Option<String> {
        if self.shift_tried.is_none_or(|t| now.saturating_duration_since(t) >= SHIFT_EVERY) {
            self.shift_tried = Some(now);
            if let Some((end, _, Some(hand))) = self.heard.back().copied().filter(|h|
                Some(h.0) != self.shift_observed && now.saturating_duration_since(h.0) <= SHIFT_FOR && self.same_rate(self.heard_fps)) {
                self.shift_observed = Some(end);
                let heard: Vec<(Instant, Option<Matrix34>)> = self.heard.iter().map(|h| (h.0, h.1.filter(|_| h.2 == Some(hand)))).collect();
                if let Ok((ms, _, _)) = turn_shift(&heard, &self.poses, hand) {
                    self.shifts.push_back((end, ms, self.heard_fps));
                    while self.shifts.len() > 5 {
                        self.shifts.pop_front();
                    }
                }
            }
        }
        self.shifts.retain(|(t, ..)| now.saturating_duration_since(*t) <= SHIFT_FOR);
        self.marks.retain(|(t, ..)| now.saturating_duration_since(*t) <= MARKS_FOR);
        self.offsets.retain(|(t, ..)| now.saturating_duration_since(*t) <= MARKS_FOR);
        let shift = median(self.shifts.iter().filter(|s| self.same_rate(s.2)).map(|s| s.1).collect());
        let marks: Vec<(f32, f32)> = self.marks.iter().filter(|m| self.same_rate(m.2)).map(|m| (m.1, m.3)).collect();
        // Combine intervals, never separate medians for delay and precision.
        // Overlapping fits may all share a clock error. Keep their full envelope.
        let usable: Vec<_> = marks.iter().copied().filter(|(_, width)| *width < super::camera_reposition::PICTURE_TIME_UNLEARNT_MS).collect();
        let lower = usable.iter().map(|(m,w)| m-w).fold(f32::INFINITY, f32::min);
        let upper = usable.iter().map(|(m,w)| m+w).fold(f32::NEG_INFINITY, f32::max);
        let overlap = usable.iter().all(|(m,w)| usable.iter().all(|(n,v)| (m-n).abs() <= w+v));
        let by_marks = if usable.is_empty() { marks.last().copied() } else { Some(((lower+upper)*0.5, (upper-lower)*0.5)) };
        // Both fresh, at the same rate, the marks' lag known tightly: their difference is OSC's own delivery (once per marks measure).
        if let (Some(s), Some(&(at, m, fps, within))) = (shift, self.marks.back()) {
            if overlap && self.offset_for != Some(at) && now.saturating_duration_since(at) <= SHIFT_FOR && within <= TIGHT_MS && self.same_rate(fps) {
                self.offset_for = Some(at);
                self.offsets.push_back((now, s - m, self.fps()));
                while self.offsets.len() > 9 {
                    self.offsets.pop_front();
                }
            }
        }
        let offset = self.offset_ms();
        self.known = (by_marks, shift, offset);
        // Applied: the marks' when known tightly; else the rotation's less the delivery learnt at this rate; else none (Astra, round 4:
        // a stale lag was copied forward after its evidence expired, and the whole shift applied as VRChat's lag).
        self.current = match (by_marks, shift, offset) {
            (Some((_, _)), ..) if !overlap => None,
            (Some((m, within)), ..) if within <= TIGHT_MS => Some((m, Source::Marks)),
            // A well-resolved fit with a frame-uncertain clock supports only the
            // common lower bound on delay. Its midpoint is diagnostic.
            (Some(_), ..) if !usable.is_empty() && lower > 0.0 => Some((lower, Source::Marks)),
            (_, Some(s), Some(o)) => Some(((s - o).max(0.0), Source::Rotation)),
            _ => None,
        };
        let fps = self.fps();
        let reason = match self.current {
            Some((_, Source::Rotation)) => "rotation minus calibrated OSC delivery", // i18n: not shown (lag diagnostic)
            Some((_, Source::Marks)) if by_marks.is_some_and(|(_, w)| w <= TIGHT_MS) => "tight picture timing", // i18n: not shown (lag diagnostic)
            Some(_) => "positive common lower bound", // i18n: not shown (lag diagnostic)
            None if !overlap => "conflicting picture intervals", // i18n: not shown (lag diagnostic)
            None if shift.is_some() && self.offsets.is_empty() => "no tight marks paired with rotation at any rate", // i18n: not shown (lag diagnostic)
            None if shift.is_some() => "no OSC delivery calibration at this rate", // i18n: not shown (lag diagnostic)
            None if !usable.is_empty() && lower <= 0.0 => "picture interval includes zero", // i18n: not shown (lag diagnostic)
            None => "no resolved picture or calibrated rotation", // i18n: not shown (lag diagnostic)
        };
        let changed = match self.said {
            None => true,
            Some((was, was_fps, why)) => {
                let moved = match (was, self.current) {
                    (Some((a, af)), Some((b, bf))) => (a - b).abs() >= SAY_MS || af != bf,
                    (None, None) => false,
                    _ => true,
                };
                moved || why != reason || matches!((was_fps, fps), (Some(a), Some(b)) if (a - b).abs() > b * SAY_RATE)
            }
        };
        if !changed {
            return None;
        }
        self.said = Some((self.current, fps, reason));
        Some(format!(
            "camera lag: {} applied, VRChat {} fps; marks {} ({} measures at this rate), rotation {} ms, OSC delivery {}; {reason}", // i18n: not shown (diagnostics)
            match self.current { Some((ms, Source::Marks)) => format!("{ms:.0} ms from marks"), Some((ms, Source::Rotation)) => format!("{ms:.0} ms from rotation (delivery unverified this picture; corner correction bounded)"), None => "none".to_string() }, // i18n: not shown (diagnostics)
            fps.map_or("?".to_string(), |f| format!("{f:.0}")),
            by_marks.map_or("-".to_string(), |(m, w)| format!("{m:.0} ± {w:.0} ms{}", if !overlap { " (inconsistent fits)" } else if usable.is_empty() { " (too wide to apply)" } else if w > TIGHT_MS && lower > 0.0 { " (using lower bound)" } else { "" })), // i18n: not shown (diagnostics)
            marks.len(),
            shift.map_or("-".to_string(), |s| format!("{s:.0}")),
            offset.map_or("not learnt at this rate (the rotation is not applied)".to_string(), |o| format!("{o:.0} ms")), // i18n: not shown (diagnostics)
        ))
    }

    /// The lag in use (ms) and where it comes from.
    pub fn current(&self) -> Option<(f32, Source)> {
        self.current
    }

    /// The lag in use as everything applies it (ms): never ahead of the controller, at most [`LAG_TO_MS`] (the solve's range). The same number Reposition dates a
    /// picture's hand by ([`Lag::panel_lag_s`]), so the two never disagree.
    fn lag_ms(&self) -> f32 {
        self.current.map_or(0.0, |(ms, _)| ms).clamp(LAG_FROM_MS, LAG_TO_MS)
    }

    /// VRChat's panel lag for Reposition (`set_panel_lag`): the hand a picture is put in is the hand that long before its moment. One
    /// measure of VRChat's lag, this one.
    pub fn panel_lag_s(&self) -> f32 {
        self.lag_ms() / 1000.0
    }

    /// A lag known from the marks, for tests elsewhere.
    #[cfg(test)]
    pub fn with_marks_ms(ms: f32) -> Self {
        Self { current: Some((ms, Source::Marks)), ..Self::default() }
    }

    /// Whether the marks should be asked for to learn the lag: none applied from them at VRChat's present frame rate.
    pub fn wants_marks(&self) -> bool {
        !matches!(self.current, Some((_, Source::Marks)))
    }

    /// How well the lag applied is known (ms, half its range): none applied, the whole range a lag may have.
    pub fn within_ms(&self) -> f32 {
        match (self.current, self.known.0) {
            (Some((_, Source::Marks)), Some((_, within))) => within,
            (Some(_), _) => TIGHT_MS,
            (None, _) => UNKNOWN_LAG_MS,
        }
    }

    /// The grip implied by each picture, with a bound on the excursion of every
    /// corner throughout the possible times of the pose. Use the actual panel width.
    pub fn picture_grip(&self, hand: usize, picture: Picture, width: f32) -> Result<Matrix34, &'static str> {
        let (grip, most) = self.grip_region(hand, picture, width)?;
        if most > STILL_CORNERS_M {
            return Err("waiting for the hand to settle: lag and grip are indistinguishable"); // i18n: not shown (diagnostics)
        }
        Ok(grip)
    }

    /// A ball enclosing all possible hand-relative corner positions in this picture.
    pub(super) fn grip_region(&self, hand: usize, picture: Picture, width: f32) -> Result<(Matrix34, f32), &'static str> {
        let missing = "waiting for tracked poses spanning the picture and its timing uncertainty"; // i18n: not shown (diagnostics)
        let ms = self.lag_ms();
        let at = shifted(picture.at, ms).ok_or(missing)?;
        let pose = self.poses.at(hand, at).ok_or(missing)?;
        let grip = then(&undone(&pose), &picture.room);
        let (lo, hi) = self.range_ms();
        let from = shifted(picture.at, hi + picture.time_ms).ok_or(missing)?;
        let to = shifted(picture.at, lo - picture.time_ms).ok_or(missing)?;
        let mut most = 0.0f32;
        let mut previous: Option<(Matrix34, f32)> = None;
        self.poses
            .interval(hand, from, to, |other| {
                let alternative = then(&undone(&other), &picture.room);
                let distance = corner_distance(&grip, &alternative, width);
                most = most.max(distance);
                if let Some((before, previous_distance)) = previous {
                    // In the hand frame the stationary corners rotate AND the
                    // origin translates. Bound the bend between the kept poses.
                    let half = 0.5 * angle_deg(&before, &other).to_radians();
                    let lever = apart_m(&picture.room, &before).max(apart_m(&picture.room, &other)) + width * 0.58;
                    let bend = lever * (1.0 - half.cos()) + apart_m(&before, &other) * half.sin();
                    most = most.max(distance.max(previous_distance) + bend);
                }
                previous = Some((other, distance));
            })
            .ok_or(missing)?;
        Ok((grip, most))
    }

    fn range_ms(&self) -> (f32, f32) {
        match (self.current, self.known.0) {
            (Some((_, Source::Marks)), Some((center, width))) => {
                ((center - width).clamp(0.0, LAG_TO_MS), (center + width).clamp(0.0, LAG_TO_MS))
            }
            // OSC delivery can change independently of frame rate. A rotation
            // shift alone cannot exclude a zero visual lag, even with a past
            // calibration. Keep the corner guard in force for that whole range.
            (Some((_, Source::Rotation)), _) => (0.0, LAG_TO_MS),
            (Some((ms, Source::Marks)), _) => ((ms - self.within_ms()).max(0.0), (ms + self.within_ms()).min(LAG_TO_MS)),
            _ => (0.0, LAG_TO_MS),
        }
    }

    #[cfg(test)]
    pub fn grip_of_measure(&self, hand: usize) -> Result<Matrix34, &'static str> {
        let (h, pictures) = self.measured.as_ref().unwrap();
        assert_eq!(*h, hand);
        let grips: Result<Vec<_>, _> = pictures.iter().map(|p| self.picture_grip(hand, *p, 0.28)).collect();
        Ok(mean(&grips?))
    }

    #[cfg(test)]
    pub fn grip_of_picture(&self, hand: usize, at: Instant, room: Matrix34, time_ms: f32) -> Result<Matrix34, &'static str> {
        self.picture_grip(hand, Picture { at, room, time_ms }, 0.28)
    }

    #[cfg(test)]
    pub fn grip_at(&self, hand: usize, at: Instant, room: &Matrix34) -> Option<Matrix34> {
        Some(then(&undone(&self.poses.at(hand, shifted(at, self.lag_ms())?)?), room))
    }

    /// The controller in `hand` as it was the lag before its newest pose (VRChat draws the panel there); none while no lag is known.
    pub fn was(&self, hand: usize) -> Option<Matrix34> {
        let ms = self.lag_ms();
        (ms.abs() >= 0.5).then_some(())?;
        self.poses.at(hand, shifted(self.poses.newest()?, ms)?)
    }

    /// What the tools' place on the controller in `hand` is turned by, this turn: the controller's pose the lag ago seen from its pose
    /// now (`now`, shown at `at`), eased lightly; none while no lag is known or its poses do not reach back.
    pub fn back(&mut self, hand: usize, at: Instant, now: &Matrix34) -> Matrix34 {
        let ms = self.lag_ms();
        if ms < 0.5 {
            // An unsupported delay must leave exactly the stored device grip,
            // even if an earlier supported delay had populated the filter.
            self.back_was = None;
            return identity();
        }
        let target = shifted(at, ms).and_then(|t| self.poses.at(hand, t)).map(|was| then(&undone(now), &was));
        let prev = self.back_was.filter(|(h, ..)| *h == hand).map(|(_, m, t)| (m, t));
        // Eased in from none at a take (or a lag just learnt), kept over a short gap of poses, eased out when
        // the poses stay missing. A withdrawn delay has no supported correction.
        let (eased, had) = match (target, prev) {
            (Some(back), Some((prev, _))) => (blend(&prev, &back, BACK_EASE), at),
            (Some(back), None) => (blend(&identity(), &back, BACK_EASE), at),
            (None, Some((prev, had))) if at.saturating_duration_since(had) <= BACK_HOLD => (prev, had),
            (None, Some((prev, had))) => (blend(&prev, &identity(), BACK_EASE), had),
            (None, None) => {
                self.back_was = None;
                return identity();
            }
        };
        self.back_was = if target.is_none() && off_identity(&eased) < 1e-4 { None } else { Some((hand, eased, had)) };
        eased
    }

    /// Correction carried by the receiving controller on the first frame. Seed
    /// its own filter at its historical pose before deriving the provisional grip.
    pub fn take_at(&mut self, hand: usize, now: Matrix34, drawn: Matrix34, reach: f32) -> Matrix34 {
        let Some(at) = self.poses.newest() else { return then(&undone(&now), &drawn) };
        let mut back = self.was(hand).map_or_else(identity, |old| then(&undone(&now), &old));
        // Limiting a rotation also changes the receiver's provisional lever
        // arm. Verify the pair actually sent, including at a reversing pass.
        for _ in 0..4 {
            let grip = then(&undone(&then(&now, &back)), &drawn);
            let safe = self.limit_back(hand, at, now, grip, reach, back);
            if safe.m == back.m {
                self.back_was = Some((hand, back, at));
                self.transfer = Some((hand, at, back));
                return grip;
            }
            back = safe;
        }
        let back = identity();
        self.back_was = Some((hand, back, at));
        self.transfer = Some((hand, at, back));
        then(&undone(&then(&now, &back)), &drawn)
    }

    /// The filter can retain the previous direction across a brake or reversal.
    /// At each corner limit its travel past ANY plausible panel along the applied
    /// direction to two mm, including the arc between adjacent tracked poses.
    fn limit_back(&self, hand: usize, at: Instant, now: Matrix34, grip: Matrix34, reach: f32, back: Matrix34) -> Matrix34 {
        if back.m == identity().m {
            return back;
        }
        let raw = then(&now, &grip);
        let tolerance = NOISE_MM / 1000.0;
        let change = |pose: &Matrix34| PanelTravel::between(&raw, &then(pose, &grip), reach);
        let requested = change(&then(&now, &back));
        if requested.bound(1.0) <= tolerance {
            return back;
        }
        let (lo, hi) = self.range_ms();
        let mut alternatives: Vec<(PanelTravel, f32)> = Vec::new();
        let mut previous = None;
        let radius = apart_m(&identity(), &grip) + reach;
        let covered = shifted(at, hi).zip(shifted(at, lo)).and_then(|(from, to)| {
            self.poses.interval(hand, from, to, |pose| {
                // Translating the controller interpolates linearly. A tool on its
                // rotating arm can leave the endpoint chord by this much at most.
                let arc = previous.map_or(0.0, |p| radius * (1.0 - (0.5 * angle_deg(&p, &pose).to_radians()).cos()));
                if let Some((_, margin)) = alternatives.last_mut() {
                    *margin = margin.max(arc);
                }
                alternatives.push((change(&pose), arc));
                previous = Some(pose);
            })
        });
        let safe = |b: &Matrix34| {
            let applied = change(&then(&now, b));
            applied.bound(1.0) <= tolerance
                || (applied.bound(std::f32::consts::FRAC_1_SQRT_2) <= MAX_TOOL_TRAVEL_M
                    && covered.is_some()
                    && alternatives.iter().all(|(possible, arc)| applied.ahead_of(possible) + arc <= tolerance))
        };
        if safe(&back) {
            return back;
        }
        let mut low = 0.0;
        let mut high = 1.0;
        for _ in 0..8 {
            let fraction = (low + high) * 0.5;
            if safe(&blend(&identity(), &back, fraction)) {
                low = fraction;
            } else {
                high = fraction;
            }
        }
        blend(&identity(), &back, low)
    }

    pub fn panel_back(&mut self, hand: usize, at: Instant, now: Matrix34, room: Matrix34, reach: f32) -> Matrix34 {
        if let Some((h, t, back)) = self.transfer.take() {
            if (h, t) == (hand, at) {
                return self.limit_back(hand, at, now, then(&undone(&now), &room), reach, back);
            }
        }
        let eased = self.back(hand, at, &now);
        let back = self.limit_back(hand, at, now, then(&undone(&now), &room), reach, eased);
        if let Some((_, stored, _)) = self.back_was.as_mut() {
            *stored = back;
        }
        back
    }

    /// End the device ride. A frozen measurement can still collect pictures.
    pub fn let_go(&mut self) {
        self.back_was = None;
        self.transfer = None;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn camera_recorded_fits_cannot_calibrate_osc_even_with_all_rates_pooled() {
        let fits: Vec<(u64, f32, f32)> = serde_json::from_str(include_str!("../../../tests/fixtures/camera-follow/fits.json")).unwrap();
        assert_eq!(fits.len(), 49);
        let start = std::time::Instant::now();
        let mut lag = Lag::default();
        lag.frame_interval(1000.0 / 72.0);
        for (elapsed, centre, width) in fits {
            let now = start + Duration::from_millis(elapsed);
            // Give every fit a simultaneous shift in the very same bucket,
            // strictly more evidence than the 56–88 fps turn actually had.
            lag.shifts.clear();
            lag.shifts.push_back((now, 7.0, lag.fps()));
            lag.marks.push_back((now, centre, lag.fps(), width));
            if lag.marks.len() > 9 { lag.marks.pop_front(); }
            lag.turn(now);
            assert_eq!(lag.offset_ms(), None);
            assert_eq!(lag.current(), None);
        }
    }

    use super::*;

    fn turned(deg: [f32; 3], at: [f32; 3]) -> Matrix34 {
        let (a, b, c) = (deg[0].to_radians(), deg[1].to_radians(), deg[2].to_radians());
        let x = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, a.cos(), -a.sin(), 0.0], [0.0, a.sin(), a.cos(), 0.0]] };
        let y = Matrix34 { m: [[b.cos(), 0.0, b.sin(), 0.0], [0.0, 1.0, 0.0, 0.0], [-b.sin(), 0.0, b.cos(), 0.0]] };
        let z = Matrix34 { m: [[c.cos(), -c.sin(), 0.0, 0.0], [c.sin(), c.cos(), 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
        let mut m = then(&then(&x, &y), &z);
        for (row, v) in m.m.iter_mut().zip(at) {
            row[3] = v;
        }
        m
    }

    /// A hand swung at a person's pace: 1.2 m/s, up to 250°/s, about a moving centre, at time `s` (seconds).
    fn hand_at(s: f32) -> Matrix34 {
        let w = 2.0 * std::f32::consts::PI * 0.7;
        turned(
            [55.0 * (w * s).sin(), 40.0 * (w * s * 1.3 + 0.4).sin(), 20.0 * (w * s * 0.8).cos()],
            [-0.2 + 0.25 * (w * s).sin(), 1.2 + 0.1 * (w * s * 1.3).cos(), -0.35 + 0.1 * (w * s).cos()],
        )
    }

    fn grip() -> Matrix34 {
        turned([-60.0, 10.0, 5.0], [0.15, -0.01, 0.10])
    }

    /// The poses of 4 s of turns every 11 ms, from `t0`.
    fn kept(t0: Instant) -> Poses {
        let mut poses = Poses::default();
        for k in 0..364 {
            let s = k as f32 * 0.011;
            poses.push(t0 + Duration::from_secs_f32(s), [Some(hand_at(s)), None]);
        }
        poses
    }

    /// The turn back once eased in (a dozen turns at the same moment).
    fn settled(lag: &mut Lag, at: Instant, now: &Matrix34) -> Matrix34 {
        for _ in 0..12 {
            lag.back(0, at, now);
        }
        lag.back(0, at, now)
    }

    fn off_m(a: &Matrix34, b: &Matrix34) -> f32 {
        apart_m(a, b) + LEVER_M * angle_deg(a, b).to_radians()
    }

    #[test]
    fn a_pose_between_two_kept_is_blended_and_none_past_the_ends() {
        let t0 = Instant::now();
        let poses = kept(t0);
        let mid = poses.at(0, t0 + Duration::from_secs_f32(1.0055)).unwrap();
        assert!(off_m(&mid, &hand_at(1.0055)) < 0.002, "{}", off_m(&mid, &hand_at(1.0055)));
        assert!(poses.at(0, t0 + Duration::from_secs(5)).is_none());
        assert!(poses.at(1, t0 + Duration::from_secs(1)).is_none(), "the other hand was not tracked");
    }

    /// The marks' pictures of a panel drawn 45 ms behind a hand turning at a person's pace: the lag and the grip both come back, and
    /// at no lag one grip would not explain them.
    #[test]
    fn a_burst_s_pictures_give_the_lag_and_the_grip_together() {
        let t0 = Instant::now();
        let poses = kept(t0);
        let lag = 0.045;
        let pictures: Vec<Picture> = [1.50, 1.53, 1.56, 1.60, 1.64]
            .iter()
            .map(|&s| Picture { time_ms: 0.0, at: t0 + Duration::from_secs_f32(s), room: then(&hand_at(s - lag), &grip()) })
            .collect();
        let solved = solve(&pictures, &poses, 0).unwrap();
        assert!((solved.lag_ms - 45.0).abs() < 1.5, "{solved:?}");
        assert!(off_m(&solved.grip, &grip()) < 0.003, "{solved:?}");
        assert!(solved.at_zero_mm > 3.0 * solved.residual_mm.max(1.0), "{solved:?}");
        assert!(solved.fit_ms < 8.0 && solved.within_ms < TIGHT_MS, "{solved:?}");
    }

    /// A panel lying in the room while the gripping hand swings: no lag makes one grip of it, so it rides no controller (what keeps a
    /// truly lying copy from being taken as held by a hand gripping elsewhere).
    #[test]
    fn a_lying_panel_s_pictures_ride_no_controller() {
        let t0 = Instant::now();
        let poses = kept(t0);
        let lying = then(&hand_at(1.5), &grip());
        let pictures: Vec<Picture> = [1.50, 1.53, 1.56, 1.60, 1.64].iter().map(|&s| Picture { time_ms: 0.0, at: t0 + Duration::from_secs_f32(s), room: lying }).collect();
        assert!(solve(&pictures, &poses, 0).is_err());
    }

    #[test]
    fn a_still_hand_s_pictures_say_no_lag() {
        let t0 = Instant::now();
        let mut poses = Poses::default();
        for k in 0..200 {
            poses.push(t0 + Duration::from_millis(11 * k), [Some(hand_at(0.0)), None]);
        }
        let pictures: Vec<Picture> = (0..4).map(|k| Picture { time_ms: 0.0, at: t0 + Duration::from_millis(1000 + 30 * k), room: then(&hand_at(0.0), &grip()) }).collect();
        assert!(solve(&pictures, &poses, 0).is_err());
    }

    /// VRChat's poses heard 70 ms after the hand's (its lag and OSC's delivery together), once every 100 ms, a little noisy: the shift
    /// comes back.
    #[test]
    fn the_rotation_agreement_finds_how_far_vrchat_s_poses_turn_behind() {
        let t0 = Instant::now();
        let poses = kept(t0);
        let world = turned([0.0, 70.0, 0.0], [3.0, 0.0, -2.0]);
        let heard: Vec<(Instant, Option<Matrix34>)> = (0..30)
            .map(|k| {
                let s = 0.8 + k as f32 * 0.1;
                let noise = turned([0.3 * ((k * 7) % 5) as f32 - 0.6, 0.0, 0.0], [0.0; 3]);
                (t0 + Duration::from_secs_f32(s), Some(then(&world, &then(&then(&hand_at(s - 0.070), &grip()), &noise))))
            })
            .collect();
        let (ms, rms, pairs) = turn_shift(&heard, &poses, 0).unwrap();
        assert!((ms - 70.0).abs() < 4.0, "{ms} ms, {rms} deg over {pairs}");
    }

    /// Sign and frames: a part placed on the controller as G × part and turned back by `back` is shown, at the compositor's pose of the
    /// controller now, where VRChat shows its panel: on the controller as it was the lag ago.
    #[test]
    fn the_turn_back_shows_the_tools_where_the_controller_was_the_lag_ago() {
        let t0 = Instant::now();
        let mut lag = Lag { poses: kept(t0), ..Default::default() };
        lag.current = Some((45.0, Source::Marks));
        let s = 2.0;
        let now = hand_at(s);
        let back = settled(&mut lag, t0 + Duration::from_secs_f32(s), &now);
        // What SteamVR is told on the controller (back × G), shown at the controller's pose now.
        let shown = then(&now, &then(&back, &grip()));
        let vrchat = then(&hand_at(s - 0.045), &grip());
        assert!(off_m(&shown, &vrchat) < 0.002, "{}", off_m(&shown, &vrchat));
        let unheld = then(&now, &grip());
        assert!(off_m(&unheld, &vrchat) > 0.03, "the hand moves enough for the test to mean something: {}", off_m(&unheld, &vrchat));
    }

    /// Astra, round 4 (4): one placement for every part of the camera. The plane shown (`vr::camera_shown`, turned back) is where VRChat
    /// draws its panel; a part laid on it and submitted on the controller as hand⁻¹ × part shows there at the controller's pose, so what is
    /// drawn is what the laser hits and what the translation covers (the ride before turned back only what was drawn: the laser's targets
    /// and the translation stayed on the plane as laid, as far off VRChat's panel as the lag carries the hand).
    #[test]
    fn every_part_of_the_camera_is_drawn_hit_and_translated_on_one_plane() {
        let t0 = Instant::now();
        let mut lag = Lag { poses: kept(t0), ..Default::default() };
        lag.current = Some((45.0, Source::Marks));
        let s = 2.0;
        let now = hand_at(s);
        let back = settled(&mut lag, t0 + Duration::from_secs_f32(s), &now);
        let laid = then(&now, &grip());
        let shown = super::super::vr::camera_shown(&laid, &now, &back);
        let vrchat = then(&hand_at(s - 0.045), &grip());
        assert!(off_m(&shown, &vrchat) < 0.002, "{}", off_m(&shown, &vrchat));
        let button = turned([0.0; 3], [0.10, 0.02, 0.0]);
        let part = then(&shown, &button);
        let drawn = then(&now, &then(&undone(&now), &part));
        assert!(off_m(&drawn, &part) < 1e-4, "{}", off_m(&drawn, &part));
        assert!(off_m(&drawn, &then(&vrchat, &button)) < 0.002);
        assert!(off_m(&laid, &vrchat) > 0.03, "the hand moves enough for the test to mean something: {}", off_m(&laid, &vrchat));
    }

    /// Astra, round 4 (7): the turn back starts eased in from none (a take), is kept over a short gap in the controller's poses, and eases
    /// out when they stay missing or the lag is no longer known: no turn ever jumps by the whole correction (35 mm at 0.7 m/s and 50 ms).
    #[test]
    fn the_turn_back_never_jumps_by_the_whole_correction() {
        let t0 = Instant::now();
        let carry = |s: f32| turned([0.0, 20.0, 0.0], [-0.5 + 0.7 * s, 1.2, -0.4]);
        let mut lag = Lag::with_marks_ms(50.0);
        for k in 0..=20 {
            let s = k as f32 * 0.010;
            lag.pose(t0 + Duration::from_secs_f32(s), [Some(carry(s)), None]);
        }
        let full = then(&undone(&carry(0.2)), &carry(0.15));
        let first = lag.back(0, t0 + Duration::from_secs_f32(0.2), &carry(0.2));
        assert!((off_identity(&first) - off_identity(&full) / 2.0).abs() < 0.002, "eased in: {} of {}", off_identity(&first), off_identity(&full));
        let settled_back = settled(&mut lag, t0 + Duration::from_secs_f32(0.2), &carry(0.2));
        assert!(off_m(&settled_back, &full) < 0.001);
        // 80 ms without poses (the gap Astra used): the turn back the lag ago is not known; the last one is kept.
        lag.pose(t0 + Duration::from_secs_f32(0.28), [Some(carry(0.28)), None]);
        let kept_back = lag.back(0, t0 + Duration::from_secs_f32(0.28), &carry(0.28));
        assert!(off_m(&kept_back, &settled_back) < 1e-6, "kept over the gap");
        // Still missing past BACK_HOLD: eased out by halves, not dropped.
        let later = t0 + Duration::from_secs_f32(0.2) + BACK_HOLD + Duration::from_millis(20);
        let out = lag.back(0, later, &carry(0.28));
        assert!((off_identity(&out) - off_identity(&settled_back) / 2.0).abs() < 0.002, "eased out: {}", off_identity(&out));
    }

    /// Let go: the controller the lag before its newest pose, where VRChat lays its panel.
    #[test]
    fn the_controller_the_lag_ago_is_where_vrchat_lays_its_panel() {
        let t0 = Instant::now();
        let mut lag = Lag { poses: kept(t0), ..Default::default() };
        assert!(lag.was(0).is_none(), "no lag known, nothing moved");
        lag.current = Some((45.0, Source::Marks));
        let newest = 363.0 * 0.011;
        assert!(off_m(&lag.was(0).unwrap(), &hand_at(newest - 0.045)) < 0.002);
    }

    /// A late turn of ours (the compositor's pose of the controller 11 ms newer than the one `back` was made with) costs only a
    /// second-order error, far below the lag's own.
    #[test]
    fn a_late_turn_back_costs_little() {
        let t0 = Instant::now();
        let mut lag = Lag { poses: kept(t0), ..Default::default() };
        lag.current = Some((45.0, Source::Marks));
        let s = 2.0;
        let back = settled(&mut lag, t0 + Duration::from_secs_f32(s), &hand_at(s));
        let later = s + 0.011;
        let shown = then(&hand_at(later), &then(&back, &grip()));
        let vrchat = then(&hand_at(later - 0.045), &grip());
        let none = then(&hand_at(later), &grip());
        assert!(off_m(&shown, &vrchat) < 0.25 * off_m(&none, &vrchat), "{} against {}", off_m(&shown, &vrchat), off_m(&none, &vrchat));
    }

    /// The marks win over the rotation; the rotation alone is taken less the delivery learnt at the same frame rate; VRChat's frame rate
    /// changing makes what was learnt at another rate not count (Astra, round 4: then nothing is applied, not the whole shift, not the
    /// old lag); evidence past its time leaves nothing applied.
    #[test]
    fn the_lag_in_use_follows_the_marks_then_the_rotation_less_its_delivery() {
        let t0 = Instant::now();
        let mut lag = Lag::default();
        for _ in 0..30 {
            lag.frame_interval(11.1);
        }
        lag.shifts.push_back((t0, 70.0, lag.fps()));
        lag.marks.push_back((t0, 45.0, lag.fps(), 3.0));
        let said = lag.turn(t0 + Duration::from_millis(10)).unwrap();
        assert_eq!(lag.current(), Some((45.0, Source::Marks)), "{said}");
        assert_eq!(lag.offset_ms(), Some(25.0));
        // The marks gone (10 minutes on), a fresh shift at the same rate: less the delivery learnt.
        let later = t0 + MARKS_FOR + Duration::from_secs(1);
        lag.marks.clear();
        lag.offsets[0].0 = later;
        lag.shifts.push_back((later, 72.0, lag.fps()));
        lag.shift_tried = Some(later);
        let said = lag.turn(later).unwrap();
        assert_eq!(lag.current(), Some((47.0, Source::Rotation)), "{said}");
        assert!(lag.wants_marks(), "the rotation is the fallback: the marks are still asked for");
        // VRChat now at 45 fps: neither the marks nor the delivery learnt at 90 count, and the shift alone is not VRChat's lag.
        for _ in 0..90 {
            lag.frame_interval(22.2);
        }
        lag.shifts.clear();
        lag.shifts.push_back((later, 95.0, lag.fps()));
        let said = lag.turn(later + Duration::from_millis(10)).unwrap();
        assert_eq!(lag.current(), None, "{said}");
        assert!(said.contains("none applied"), "{said}");
        assert_eq!(lag.panel_lag_s(), 0.0);
        // Everything expired: nothing applied, never the last value copied forward.
        lag.marks.push_back((later, 55.0, lag.fps(), 3.0));
        lag.turn(later + Duration::from_millis(20));
        assert_eq!(lag.current(), Some((55.0, Source::Marks)));
        lag.turn(later + MARKS_FOR + Duration::from_secs(1));
        assert_eq!(lag.current(), None);
    }

    /// A panel carried straight at 0.7 m/s without turning, drawn 50 ms behind: any lag fits its pictures with another grip, so none is
    /// learnt, and no grip is taken from them while the lag is not known (Astra, round 4: the burst's fallback looked at the wrist's turn
    /// only and set a 65 mm grip for a true 100 mm one, 35 mm left after the hand stopped). The same pictures of a still hand give it.
    #[test]
    fn a_straight_carry_gives_no_grip_while_the_lag_is_not_known() {
        let t0 = Instant::now();
        let carry = |s: f32| turned([0.0, 20.0, 0.0], [-0.5 + 0.7 * s, 1.2, -0.4]);
        let grip = turned([-60.0, 10.0, 5.0], [0.0, -0.01, 0.10]);
        let pictures = [1.50f32, 1.53, 1.56, 1.60, 1.64];
        for (moving, wanted) in [(true, false), (false, true)] {
            let at = |s: f32| if moving { carry(s) } else { carry(1.0) };
            let mut lag = Lag::default();
            for k in 0..300 {
                let s = k as f32 * 0.011;
                lag.pose(t0 + Duration::from_secs_f32(s), [Some(at(s)), None]);
            }
            for &s in &pictures {
                lag.picture(t0 + Duration::from_secs_f32(s), then(&at(s - 0.050), &grip), 0, 3.0);
            }
            let (_, solved) = lag.measure_done(t0 + Duration::from_secs(2)).unwrap();
            assert!(solved.is_err(), "no lag from a straight carry or a still hand: {solved:?}");
            lag.turn(t0 + Duration::from_secs(2));
            assert_eq!(lag.current(), None);
            let got = lag.grip_of_measure(0);
            assert_eq!(got.is_ok(), wanted, "moving {moving}: {got:?}");
            if let Ok(g) = got {
                assert!(off_m(&g, &grip) < 0.001, "{}", off_m(&g, &grip));
            }
            let one = lag.grip_of_picture(0, t0 + Duration::from_secs_f32(1.64), then(&at(1.59), &grip), 3.0);
            assert_eq!(one.is_ok(), wanted, "one picture, moving {moving}: {one:?}");
            if moving {
                // What the old rule took: the hand at the picture's moment, 35 mm ahead of where VRChat drew the panel.
                let old = lag.grip_at(0, t0 + Duration::from_secs_f32(1.64), &then(&at(1.59), &grip)).unwrap();
                assert!(apart_m(&old, &grip) > 0.03, "{}", apart_m(&old, &grip));
            }
        }
    }

    /// VRChat's panel drawn with no lag at all, its OSC poses heard 40 ms late at 72 Hz: the rotation finds the 40 ms (pairs across 40 ms
    /// of poses, not neighbours 14 ms apart), but with no delivery learnt it is not applied as VRChat's lag (Astra, round 4: a 40 ms
    /// correction of a panel that has none). Once the marks say 0 ms tightly at this rate, the 40 ms is OSC's delivery and nothing is.
    #[test]
    fn osc_delivery_alone_is_never_taken_for_vrchat_s_lag() {
        let t0 = Instant::now();
        let mut lag = Lag { poses: kept(t0), ..Default::default() };
        for _ in 0..30 {
            lag.frame_interval(13.9);
        }
        let world = turned([0.0, 70.0, 0.0], [3.0, 0.0, -2.0]);
        let mut s = 0.8f32;
        while s < 3.5 {
            lag.heard(t0 + Duration::from_secs_f32(s), then(&world, &then(&hand_at(s - 0.040), &grip())), Some(0), false, true);
            s += 1.0 / 72.0;
        }
        let now = t0 + Duration::from_secs_f32(3.5);
        let said = lag.turn(now).unwrap();
        let shift = lag.shifts.back().map(|s| s.1).expect("the shift from 72 Hz poses");
        assert!((shift - 40.0).abs() < 4.0, "{shift}: {said}");
        assert_eq!(lag.current(), None, "{said}");
        assert!(said.contains("not learnt at this rate"), "{said}");
        lag.marks.push_back((now, 0.0, lag.fps(), 3.0));
        let said = lag.turn(now + Duration::from_millis(10)).unwrap();
        assert_eq!(lag.current(), Some((0.0, Source::Marks)), "{said}");
        assert!((lag.offset_ms().unwrap() - 40.0).abs() < 4.0);
        // Smooth Movement or Auto Level on (or not said): those poses are not timed at all.
        let mut eased = Lag { poses: kept(t0), ..Default::default() };
        let mut s = 0.8f32;
        while s < 3.5 {
            eased.heard(t0 + Duration::from_secs_f32(s), then(&world, &then(&hand_at(s - 0.040), &grip())), Some(0), false, false);
            s += 1.0 / 72.0;
        }
        eased.turn(now);
        assert!(eased.shifts.is_empty());
    }

    /// Pictures dated 20 ms late fit a 65 ms lag as sharply as truly dated ones fit 45 ms: the fit cannot tell. Their moments' own
    /// uncertainty (before the head taught Reposition's picture clock, half of its 100 ms range) keeps it from being applied; truly
    /// dated pictures with the clock learnt are (Astra, round 4).
    #[test]
    fn a_lag_timed_by_pictures_whose_moments_are_not_known_is_not_applied() {
        let t0 = Instant::now();
        for (late_ms, time_ms, applied) in [(20.0f32, super::super::camera_reposition::PICTURE_TIME_UNLEARNT_MS, None), (0.0, 3.0, Some(45.0f32))] {
            let mut lag = Lag { poses: kept(t0), ..Default::default() };
            for &s in &[1.50f32, 1.53, 1.56, 1.60, 1.64] {
                lag.picture(t0 + Duration::from_secs_f32(s + late_ms / 1000.0), then(&hand_at(s - 0.045), &grip()), 0, time_ms);
            }
            let (_, solved) = lag.measure_done(t0 + Duration::from_secs(2)).unwrap();
            let solved = solved.unwrap();
            assert!((solved.lag_ms - 45.0 - late_ms).abs() < 2.0, "{solved:?}");
            assert!(solved.fit_ms < TIGHT_MS, "the fit alone is confident: {solved:?}");
            let said = lag.turn(t0 + Duration::from_secs(2)).unwrap();
            match applied {
                None => {
                    assert_eq!(lag.current(), None, "{said}");
                    assert!(said.contains("too wide to apply") && lag.wants_marks(), "{said}");
                }
                Some(ms) => assert!(lag.current().is_some_and(|(m, from)| (m - ms).abs() < 2.0 && from == Source::Marks), "{said}"),
            }
        }
    }

    #[test]
    fn camera_follow_grip_checks_the_whole_uncertain_interval_at_measured_width() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        for missing in [false, true] {
            let mut lag = Lag::with_marks_ms(40.);
            lag.known.0 = Some((40., 10.));
            // The excursion is AFTER the best hand time. On a 56 cm panel,
            // 1.2 degrees at the edge exceeds the grip budget.
            for ms in 0..=250 {
                let angle = if (165..170).contains(&ms) { 1.2 } else { 0. };
                let pose = turned([0., angle, 0.], [0.; 3]);
                lag.pose(at(ms), [(!(missing && ms == 166)).then_some(pose), None]);
            }
            let p = Picture { at: at(200), room: identity(), time_ms: 2. };
            assert!(lag.picture_grip(0, p, 0.56).is_err());
            assert_eq!(lag.picture_grip(0, p, 0.28).is_ok(), !missing);
        }
    }

    #[test]
    fn camera_follow_conflicting_bursts_cannot_borrow_each_others_precision() {
        let t = Instant::now();
        let mut lag = Lag::default();
        for (ms, width) in [(20., 3.), (90., 50.), (95., 3.)] {
            lag.marks.push_back((t, ms, None, width));
        }
        let line = lag.turn(t).unwrap();
        assert_eq!(lag.current(), None, "{line}");
        assert!(line.contains("inconsistent fits"), "{line}");
    }

    #[test]
    fn camera_follow_pass_receiver_ease() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let tx = |x| turned([0.; 3], [x, 0., 0.]);
        let mut lag = Lag::with_marks_ms(50.);
        lag.known.0 = Some((50., 1.));
        for n in 0..=200 {
            lag.pose(at(n), [Some(tx(0.)), Some(tx(0.0007 * (n as f32 - 200.)))]);
        }
        let drawn = tx(0.10);
        let hand = tx(0.);
        let receiver_grip = lag.take_at(1, hand, drawn, 0.28);
        let room = then(&hand, &receiver_grip);
        let back = lag.panel_back(1, at(200), hand, room, 0.28);
        let shown = super::super::vr::camera_shown(&room, &hand, &back);
        assert!(apart_m(&drawn, &shown) <= NOISE_MM / 1000.);
        for n in (214..=620).step_by(14) {
            let hand = tx(0.0007 * (n.min(270) as f32 - 200.));
            lag.pose(at(n), [Some(tx(0.)), Some(hand)]);
            let room = then(&hand, &receiver_grip);
            let back = lag.panel_back(1, at(n), hand, room, 0.28);
            if n > 400 {
                let shown = super::super::vr::camera_shown(&room, &hand, &back);
                assert!(apart_m(&shown, &then(&hand, &tx(0.135))) < 0.002);
            }
        }
    }

    #[test]
    fn camera_follow_predicted_turn_and_brake_bound_every_corner() {
        let start = Instant::now();
        let mut lag = Lag::default();
        lag.marks.push_back((start, 65., Some(72.), 23.));
        lag.frame_interval(1000. / 72.);
        lag.turn(start);
        assert!((lag.panel_lag_s() - 0.042).abs() < 0.001);
        let trajectory = |ms: f32| {
            let elapsed = (ms - 180.).clamp(0., 160.) - (ms - 360.).clamp(0., 110.);
            turned([0., elapsed * 0.3, 0.], [elapsed * 0.0007, 1.2, 0.])
        };
        let mut peak_correction = 0.0f32;
        for poll in (0..700).step_by(14) {
            // A velocity-reporting driver's 24 ms prediction moves this sample.
            let shown_ms = poll + 24;
            let at = start + Duration::from_millis(shown_ms);
            let hand = trajectory(shown_ms as f32);
            lag.pose(at, [Some(hand), None]);
            let raw = then(&hand, &grip());
            let reach = super::super::vr::camera_tool_radius(0.28 / 410., 10.);
            let back = lag.panel_back(0, at, hand, raw, reach);
            let shown = super::super::vr::camera_shown(&raw, &hand, &back);
            peak_correction = peak_correction.max(corner_distance(&raw, &shown, 0.28));
            for true_lag in [42., 45., 65., 88.] {
                // Interpolate the actual predicted poses used by the compositor model.
                let Some(native) = shifted(at, true_lag).and_then(|t| lag.poses.at(0, t)) else { continue };
                let panel = then(&native, &grip());
                for c in CORNERS.into_iter().chain([[reach, 0., 0.], [-reach, 0., 0.], [0., reach, 0.], [0., -reach, 0.]]) {
                    let p = corner(&raw, c, 0.28);
                    let q = corner(&shown, c, 0.28);
                    let n = corner(&panel, c, 0.28);
                    let length = (0..3).map(|i| (q[i] - p[i]).powi(2)).sum::<f32>().sqrt();
                    assert!(length <= MAX_TOOL_TRAVEL_M + 0.000001, "travel {length} at {poll} ms");
                    if length > 0. {
                        let needed = (0..3).map(|i| (n[i] - p[i]) * (q[i] - p[i])).sum::<f32>() / length;
                        assert!(length - needed.max(0.) <= 0.002001, "poll {poll}, lag {true_lag}, travel {length}, needed {needed}");
                    }
                }
            }
        }
        assert!(peak_correction > 0.025, "normal carry must receive meaningful compensation, peak {peak_correction} m");
    }
    #[test]
    fn camera_follow_even_a_false_precise_lag_cannot_move_a_tool_past_the_travel_ceiling() {
        let start = Instant::now();
        let mut lag = Lag::with_marks_ms(150.);
        lag.known.0 = Some((150., 1.));
        let reach = super::super::vr::camera_tool_radius(0.28 / 410., 0.);
        let mut largest = 0.0f32;
        for ms in (0..700).step_by(14) {
            let at = start + Duration::from_millis(ms);
            let hand = turned([0.; 3], [0.002 * ms as f32, 1.2, 0.]);
            lag.pose(at, [Some(hand), None]);
            let raw = then(&hand, &grip());
            let back = lag.panel_back(0, at, hand, raw, reach);
            let shown = super::super::vr::camera_shown(&raw, &hand, &back);
            // The true panel could already be at raw. The fit falsely asks
            // for a 300 mm correction. Compare the actual submitted points.
            let error = corner_distance(&raw, &shown, 0.28);
            assert!(error <= MAX_TOOL_TRAVEL_M + 0.000001, "{error} m");
            largest = largest.max(error);
        }
        assert!(largest > 0.05, "a supported carry still gets a real correction");
    }

    #[test]
    fn camera_follow_losing_the_lag_restores_the_rigid_mount_on_the_same_poll() {
        let start = Instant::now();
        let mut lag = Lag::with_marks_ms(45.);
        for ms in (0..=280).step_by(14) {
            let at = start + Duration::from_millis(ms);
            let hand = turned([0.; 3], [0.0007 * ms as f32, 1.2, 0.]);
            lag.pose(at, [Some(hand), None]);
            let raw = then(&hand, &grip());
            if ms == 210 { lag.turn(at); } // No compatible marks or rotation remain.
            let back = lag.panel_back(0, at, hand, raw, 0.28);
            if ms == 196 {
                assert!(apart_m(&identity(), &back) > 0.02);
            }
            if ms >= 210 {
                assert!(lag.current().is_none());
                assert_eq!(back.m, identity().m);
            }
        }
    }

}
