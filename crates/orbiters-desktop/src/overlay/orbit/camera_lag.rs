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
//!   rotation's shift when they are not. Without any marks measure yet the shift is used whole (no delivery taken off: said in the log).
//!
//! Applied without anything of ours in between ([`Lag::back`]): the tools still ride the controller, and their place on it is turned back
//! by the rigid motion that takes the controller's pose now to its pose `lag` ago (the difference of two poses of SteamVR's, lightly
//! filtered). The compositor still applies its newest pose of the controller each frame; our part only carries the small, smooth
//! difference, so a turn of ours that comes late costs only a second-order error.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use orbiters_openvr::Matrix34;

use super::camera_reckon::{then, undone};

/// How long the controllers' poses are kept (the rotation agreement looks back over its window).
pub const KEEP: Duration = Duration::from_secs(10);
/// Two kept poses further apart than this are not blended between (a stall, a lost controller).
pub const GAP: Duration = Duration::from_millis(60);
/// The lags looked at (ms): VRChat could predict past us (a little under 0), or lag up to several of its frames.
pub const LAG_FROM_MS: f32 = -30.0;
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
/// VRChat's poses that count for the rotation agreement: two this far apart at most and least, turned at least this much.
pub const PAIR_MOST: Duration = Duration::from_millis(150);
pub const PAIR_LEAST: Duration = Duration::from_millis(20);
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
/// A hand turning this fast (°/s) at a picture moves the panel by the lag: its measure needs the lag known.
pub const MOVING_DEG_S: f32 = 60.0;
/// The turn back is eased towards each new one by this share a turn (light: a frame's jitter of SteamVR's poses is not carried).
pub const BACK_EASE: f32 = 0.5;

fn angle_deg(a: &Matrix34, b: &Matrix34) -> f32 {
    let tr: f32 = (0..3).map(|c| (0..3).map(|i| a.m[i][c] * b.m[i][c]).sum::<f32>()).sum();
    ((tr - 1.0) / 2.0).clamp(-1.0, 1.0).acos().to_degrees()
}

fn apart_m(a: &Matrix34, b: &Matrix34) -> f32 {
    (0..3).map(|i| (a.m[i][3] - b.m[i][3]).powi(2)).sum::<f32>().sqrt()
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
}

/// One picture of VRChat's panel by N4N0's marks: its moment (SteamVR's frame clock) and the panel in the room then.
#[derive(Clone, Copy, Debug)]
pub struct Picture {
    pub at: Instant,
    pub room: Matrix34,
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
    let mut ms = coarse - 2.0;
    while ms <= coarse + 2.0 {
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
    Ok(Solved { lag_ms, grip, residual_mm, at_zero_mm, turned_deg: turned, pictures: pictures.len() })
}

/// How far VRChat's poses of its panel (`heard`: received, the pose's turn) turn behind the controller in `hand`: the shift (ms) at which
/// the angle the controller turned between two of VRChat's poses' moments best matches the angle VRChat's panel turned between them; with
/// the RMS of the match (°) and the pairs used. A pose of none breaks the pairs (a walk, a let-go, the other hand).
pub fn turn_shift(heard: &[(Instant, Option<Matrix34>)], poses: &Poses, hand: usize) -> Result<(f32, f32, usize), &'static str> {
    let pairs: Vec<(Instant, Instant, f32)> = heard
        .windows(2)
        .filter_map(|w| {
            let ((a, ra), (b, rb)) = ((w[0].0, w[0].1?), (w[1].0, w[1].1?));
            let span = b.saturating_duration_since(a);
            let turned = angle_deg(&ra, &rb);
            (span >= PAIR_LEAST && span <= PAIR_MOST && turned >= PAIR_TURNED_DEG).then_some((a, b, turned))
        })
        .collect();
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
    /// Lags by the marks: when, how much (ms), at what frame rate of VRChat's.
    marks: VecDeque<(Instant, f32, Option<f32>)>,
    /// VRChat's poses heard: received, turn, the hand holding it (none: unheld or walking, which breaks the pairs).
    heard: VecDeque<(Instant, Option<Matrix34>, Option<usize>)>,
    /// Rotation shifts: when, how much (ms), at what frame rate.
    shifts: VecDeque<(Instant, f32, Option<f32>)>,
    shift_tried: Option<Instant>,
    /// Shift less marks lag, each time both were fresh (ms): OSC's own delivery.
    offsets: VecDeque<f32>,
    offset_for: Option<Instant>,
    /// VRChat's frame intervals (ms), the newest last.
    intervals: VecDeque<f32>,
    current: Option<(f32, Source)>,
    said: Option<(f32, Source, Option<f32>)>,
    back_was: Option<(usize, Matrix34)>,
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
    pub fn picture(&mut self, at: Instant, room: Matrix34, hand: usize) {
        if self.pictures_hand != Some(hand) {
            self.pictures.clear();
            self.pictures_hand = Some(hand);
        }
        self.pictures.push(Picture { at, room });
    }

    /// The measure under way ended: what its pictures say of the lag (none when it had no pictures of a held panel).
    pub fn measure_done(&mut self, now: Instant) -> Option<(usize, Result<Solved, &'static str>)> {
        let hand = self.pictures_hand.take()?;
        let pictures = std::mem::take(&mut self.pictures);
        if pictures.is_empty() {
            return None;
        }
        let solved = solve(&pictures, &self.poses, hand);
        if let Ok(s) = &solved {
            self.marks.push_back((now, s.lag_ms, self.fps()));
            while self.marks.len() > 9 {
                self.marks.pop_front();
            }
        }
        Some((hand, solved))
    }

    /// One of VRChat's poses of its panel (OSC), received then, while `held` held it and the avatar was `walking` or not (a walk turns
    /// VRChat's world: its panel turns without the controller).
    pub fn heard(&mut self, received: Instant, pose: Matrix34, held: Option<usize>, walking: bool) {
        match held {
            Some(hand) if !walking => self.heard.push_back((received, Some(pose), Some(hand))),
            // A gap: two poses either side of a walk or a let-go are no pair.
            _ if self.heard.back().is_some_and(|h| h.2.is_some()) => self.heard.push_back((received, None, None)),
            _ => {}
        }
        while self.heard.front().is_some_and(|(t, ..)| received.saturating_duration_since(*t) > SHIFT_WINDOW) {
            self.heard.pop_front();
        }
    }

    /// The delivery learnt (shift less marks lag, ms), when learnt.
    pub fn offset_ms(&self) -> Option<f32> {
        median(self.offsets.iter().copied().collect())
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
            if let Some(hand) = self.heard.back().and_then(|h| h.2) {
                let heard: Vec<(Instant, Option<Matrix34>)> = self.heard.iter().map(|h| (h.0, h.1.filter(|_| h.2 == Some(hand)))).collect();
                if let Ok((ms, _, _)) = turn_shift(&heard, &self.poses, hand) {
                    self.shifts.push_back((now, ms, self.fps()));
                    while self.shifts.len() > 5 {
                        self.shifts.pop_front();
                    }
                }
            }
        }
        self.shifts.retain(|(t, ..)| now.saturating_duration_since(*t) <= SHIFT_FOR);
        self.marks.retain(|(t, ..)| now.saturating_duration_since(*t) <= MARKS_FOR);
        let shift = median(self.shifts.iter().map(|s| s.1).collect());
        // Both fresh: their difference is OSC's own delivery (once per marks measure).
        if let (Some(s), Some(&(at, m, _))) = (shift, self.marks.back()) {
            if self.offset_for != Some(at) && now.saturating_duration_since(at) <= SHIFT_FOR {
                self.offset_for = Some(at);
                self.offsets.push_back(s - m);
                while self.offsets.len() > 9 {
                    self.offsets.pop_front();
                }
            }
        }
        let marks: Vec<f32> = self.marks.iter().filter(|(_, _, fps)| self.same_rate(*fps)).map(|m| m.1).collect();
        self.current = match (median(marks), shift) {
            (Some(m), _) => Some((m, Source::Marks)),
            (None, Some(s)) => Some(((s - self.offset_ms().unwrap_or(0.0)).max(0.0), Source::Rotation)),
            (None, None) => self.current.filter(|(_, from)| *from == Source::Marks),
        };
        let (ms, from) = self.current?;
        let fps = self.fps();
        let changed = match self.said {
            None => true,
            Some((was, was_from, was_fps)) => {
                (was - ms).abs() >= SAY_MS || was_from != from || matches!((was_fps, fps), (Some(a), Some(b)) if (a - b).abs() > b * SAY_RATE)
            }
        };
        if !changed {
            return None;
        }
        self.said = Some((ms, from, fps));
        Some(format!(
            "camera lag: {ms:.0} ms from {}, VRChat {} fps; marks {:?} ms ({} measures), rotation {} ms, OSC delivery {}", // i18n: not shown (diagnostics)
            match from { Source::Marks => "marks", Source::Rotation => "rotation" }, // i18n: not shown (diagnostics)
            fps.map_or("?".to_string(), |f| format!("{f:.0}")),
            self.marks.iter().map(|m| m.1.round()).collect::<Vec<_>>(),
            self.marks.len(),
            shift.map_or("-".to_string(), |s| format!("{s:.0}")),
            self.offset_ms().map_or("not learnt (none taken off)".to_string(), |o| format!("{o:.0} ms")), // i18n: not shown (diagnostics)
        ))
    }

    /// The lag in use (ms) and where it comes from.
    pub fn current(&self) -> Option<(f32, Source)> {
        self.current
    }

    /// The lag in use as everything applies it (ms): never ahead of the controller, at most 250 ms. The same number Reposition dates a
    /// picture's hand by ([`Lag::panel_lag_s`]), so the two never disagree.
    fn lag_ms(&self) -> f32 {
        self.current.map_or(0.0, |(ms, _)| ms).clamp(0.0, 250.0)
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

    /// Whether the marks should be asked for to learn the lag: none at VRChat's present frame rate.
    pub fn wants_marks(&self) -> bool {
        !self.marks.iter().any(|(_, _, fps)| self.same_rate(*fps))
    }

    /// The panel in the hand's frame from a picture of it in the room at `at`: the hand as it was the lag before.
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
        let Some(was) = (ms.abs() >= 0.5).then(|| shifted(at, ms).and_then(|t| self.poses.at(hand, t))).flatten() else {
            self.back_was = None;
            return identity();
        };
        let back = then(&undone(now), &was);
        let eased = match self.back_was {
            Some((h, prev)) if h == hand => blend(&prev, &back, BACK_EASE),
            _ => back,
        };
        self.back_was = Some((hand, eased));
        eased
    }

    /// Let go or closed: the pictures and the turn back start afresh (what was learnt stays).
    pub fn let_go(&mut self) {
        self.pictures.clear();
        self.pictures_hand = None;
        self.back_was = None;
    }
}

#[cfg(test)]
mod tests {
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
            .map(|&s| Picture { at: t0 + Duration::from_secs_f32(s), room: then(&hand_at(s - lag), &grip()) })
            .collect();
        let solved = solve(&pictures, &poses, 0).unwrap();
        assert!((solved.lag_ms - 45.0).abs() < 1.5, "{solved:?}");
        assert!(off_m(&solved.grip, &grip()) < 0.003, "{solved:?}");
        assert!(solved.at_zero_mm > 3.0 * solved.residual_mm.max(1.0), "{solved:?}");
    }

    /// A panel lying in the room while the gripping hand swings: no lag makes one grip of it, so it rides no controller (what keeps a
    /// truly lying copy from being taken as held by a hand gripping elsewhere).
    #[test]
    fn a_lying_panel_s_pictures_ride_no_controller() {
        let t0 = Instant::now();
        let poses = kept(t0);
        let lying = then(&hand_at(1.5), &grip());
        let pictures: Vec<Picture> = [1.50, 1.53, 1.56, 1.60, 1.64].iter().map(|&s| Picture { at: t0 + Duration::from_secs_f32(s), room: lying }).collect();
        assert!(solve(&pictures, &poses, 0).is_err());
    }

    #[test]
    fn a_still_hand_s_pictures_say_no_lag() {
        let t0 = Instant::now();
        let mut poses = Poses::default();
        for k in 0..200 {
            poses.push(t0 + Duration::from_millis(11 * k), [Some(hand_at(0.0)), None]);
        }
        let pictures: Vec<Picture> = (0..4).map(|k| Picture { at: t0 + Duration::from_millis(1000 + 30 * k), room: then(&hand_at(0.0), &grip()) }).collect();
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
        let back = lag.back(0, t0 + Duration::from_secs_f32(s), &now);
        // What SteamVR is told on the controller (back × G), shown at the controller's pose now.
        let shown = then(&now, &then(&back, &grip()));
        let vrchat = then(&hand_at(s - 0.045), &grip());
        assert!(off_m(&shown, &vrchat) < 0.002, "{}", off_m(&shown, &vrchat));
        let unheld = then(&now, &grip());
        assert!(off_m(&unheld, &vrchat) > 0.03, "the hand moves enough for the test to mean something: {}", off_m(&unheld, &vrchat));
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
        let back = lag.back(0, t0 + Duration::from_secs_f32(s), &hand_at(s));
        let later = s + 0.011;
        let shown = then(&hand_at(later), &then(&back, &grip()));
        let vrchat = then(&hand_at(later - 0.045), &grip());
        let none = then(&hand_at(later), &grip());
        assert!(off_m(&shown, &vrchat) < 0.25 * off_m(&none, &vrchat), "{} against {}", off_m(&shown, &vrchat), off_m(&none, &vrchat));
    }

    /// The marks win over the rotation; the rotation alone is taken less the delivery learnt while both were there; VRChat's frame rate
    /// changing makes the marks measured at another rate not count.
    #[test]
    fn the_lag_in_use_follows_the_marks_then_the_rotation_less_its_delivery() {
        let t0 = Instant::now();
        let mut lag = Lag::default();
        for _ in 0..30 {
            lag.frame_interval(11.1);
        }
        lag.shifts.push_back((t0, 70.0, lag.fps()));
        lag.marks.push_back((t0, 45.0, lag.fps()));
        let said = lag.turn(t0 + Duration::from_millis(10)).unwrap();
        assert_eq!(lag.current(), Some((45.0, Source::Marks)), "{said}");
        assert_eq!(lag.offset_ms(), Some(25.0));
        // VRChat now at 45 fps: the marks' 45 ms was at 90.
        for _ in 0..90 {
            lag.frame_interval(22.2);
        }
        lag.shifts.push_back((t0 + Duration::from_millis(20), 95.0, lag.fps()));
        lag.shifts.pop_front();
        lag.shift_tried = Some(t0 + Duration::from_millis(20));
        let said = lag.turn(t0 + Duration::from_millis(30)).unwrap();
        assert_eq!(lag.current(), Some((70.0, Source::Rotation)), "{said}");
        assert!(lag.wants_marks());
    }
}
