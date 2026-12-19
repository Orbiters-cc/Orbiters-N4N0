//! The eyes anchor fused with the sticks (batch 1206, the owner on 0.3.14-nightly.5: "it feels like it's attached to something
//! different than the eyes or that there is a massive delay ... something anchored to the map space + things anchored to the avatar
//! and then measuring the change in distance between each other, like some kind of triangulation ... as a corrective on movement").
//!
//! N4N0's world anchor is that triangulation already: two points dropped in the world (A at the eyes, B 0.6 units to their right),
//! eight receivers at the eyes turned with the head that read their distances ([`crate::motion::AnchorFrame::Eyes`]). Measured in
//! the VR sandbox with real VRChat (2026-12-05): a head move shows in the readings 30 to 34 ms after the overlay sees it (p10 25,
//! p90 44 ms), each value comes about every 21 ms, the receivers sit 2.8 cm before the headset's origin, and a room metre is VRChat's
//! "tracking scale" of world metres (its log says it at each avatar load: 1.063 for the test avatar, 0.94 for the owner's).
//!
//! What batch 1205 did with the readings: each one corrected the world by how it differed from the reading before it, and a drop's
//! first reading stood for the whole drop, so the head-timing error of single readings went straight into the world, and the scale
//! was learnt from rotated vectors that carry the same error (the owner's session: 0.48 to 0.91 for 0.94). Here instead:
//!
//! - **The estimate** (anchor space to the room) is moved by the sticks at every turn and kept, turn by turn, for the last half
//!   second ([`Fused::line`]): a reading is compared with the estimate of its own moment.
//! - **Each reading** measures where the world is: the two points placed in the room with the head of the reading's moment and the
//!   scale, against where the estimate has the drop's reference points. The difference is a yaw (of the line A to B) and a move (of
//!   A), four numbers.
//! - **A filter** per number ([`Dof`]) keeps two errors: the estimate's (grows as the sticks move it, removed at each correction)
//!   and the drop's reference's (read once with the estimate's error and that reading's noise, then constant). At rest the estimate
//!   is certain and a new drop's readings only teach its reference: nothing moves. Moving, the sticks' uncertainty grows and the
//!   readings take over in proportion. A reading's noise grows with how fast the head turned then times how unsure its moment is
//!   (the lead, [`crate::motion::AnchorFix::lead`]), and with its distance from A times the scale's uncertainty.
//! - **A correction** is applied to the estimate of the reading's moment and to every turn after it (in anchor space, so that what
//!   the sticks did since is kept), never twice.
//! - **What is shown** eases into the corrected estimate ([`ease`]): fast while the sticks move or the head turns, slower at rest,
//!   at once for a large jump.

use crate::geometry::{self, add, apply, axis, compose, inverse, norm, origin, scale, sub, V3, IDENTITY, M34};
use std::collections::VecDeque;

/// One of the four numbers (yaw, x, y, z): the estimate's error `x` (its mean is 0: it is removed at each correction) and the
/// drop's reference's error `b` (its mean kept), their variances and covariance. A reading says `y = -x - b + noise`.
///
/// In f64 (batch 1206, the replay's 4.85 m jump once the process noise applied): `x` and `b` are nearly opposite (`xb` near
/// `-xx`), and a reading's variance `xx + bb + 2 xb + r` is what is left of large numbers cancelling. In f32 a walk's few
/// metres of uncertainty already left nothing of `r`: the gains came out of rounding, readings looked 25 sigmas off, each was
/// taken as a mover and grew `xx` further, up to 1.5e5 m², and single readings threw the world 30 m.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dof {
    pub xx: f64,
    pub bb: f64,
    pub xb: f64,
    pub b: f64,
    /// Readings in a row this far off ([`NIS_MOVED`]).
    pub strikes: u8,
}

/// A reading this many standard deviations off is either a bad one or the world moving by itself (a mover, a lift)...
const NIS_MOVED: f32 = 25.0;
/// ...told apart by this many in a row (about 60 ms of readings): one alone is left out; then the estimate's uncertainty is raised
/// to take the move. (Batch 1206: taking every single one as a move flagged 51 "movers" in the sandbox's head-only phases, and each
/// let one noisy reading through whole.)
pub const MOVER_STRIKES: u8 = 3;

/// The most a move taken ([`MOVER_STRIKES`]) may raise the estimate's variance to (square metres or radians): a move of
/// metres is a new drop's matter (the service drops anew on a respawn), not a correction's.
const VARIANCE_MAX: f64 = 4.0;

impl Dof {
    /// A new drop: its reference is read with the estimate's error and the reading's own noise `r`.
    pub fn new_drop(&mut self, r: f32) {
        self.bb = self.xx + r as f64;
        self.xb = -self.xx;
        self.b = 0.0;
        // (Batch 1206 review: a count left from the last drop let one bad reading of the new one through whole.)
        self.strikes = 0;
    }

    pub fn grow(&mut self, q: f32) {
        self.xx += q.max(0.0) as f64;
    }

    /// A reading said `y` with noise of variance `r`: the estimate's error to remove now, and the reading's normalised square.
    pub fn update(&mut self, y: f32, r: f32, max_gain: f32) -> (f32, f32) {
        let (y, r) = (y as f64, r as f64);
        // A move taken at the last reading ([`MOVER_STRIKES`] in a row): the next ones are counted afresh. (Batch 1206: the
        // count stayed past it, and every far reading after a move was taken as another, each growing `xx` by its square.)
        if self.strikes >= MOVER_STRIKES {
            self.strikes = 0;
        }
        let res = y + self.b;
        let s = self.xx + self.bb + 2.0 * self.xb + r;
        if !(s > 0.0) || !res.is_finite() {
            return (0.0, 0.0);
        }
        let nis = res * res / s;
        if nis > NIS_MOVED as f64 {
            self.strikes += 1;
            if self.strikes < MOVER_STRIKES {
                return (0.0, nis as f32);
            }
            self.xx = (self.xx + res * res).min(self.xx.max(VARIANCE_MAX));
        } else {
            self.strikes = 0;
        }
        let s = self.xx + self.bb + 2.0 * self.xb + r;
        // Increasing measurement noise caps the state gain even just after a mover or long gap.
        // Use the same innovation variance for the reference and the covariance update.
        let s = s.max((self.xx + self.xb).abs() / f64::from(max_gain));
        let kx = -(self.xx + self.xb) / s;
        let kb = -(self.xb + self.bb) / s;
        let x = kx * res;
        self.b += kb * res;
        // P <- (I - K H) P with H = [-1, -1]: I - K H = [[1 + kx, kx], [kb, 1 + kb]].
        let (xx, xb, bb) = (self.xx, self.xb, self.bb);
        self.xx = ((1.0 + kx) * xx + kx * xb).max(1e-12);
        self.xb = (1.0 + kx) * xb + kx * bb;
        self.bb = (kb * xb + (1.0 + kb) * bb).max(1e-12);
        let most = (self.xx * self.bb).sqrt();
        self.xb = self.xb.clamp(-most, most);
        (x as f32, nis as f32)
    }
}

/// The scale from distances alone (rotation-free: a reading's head turned at the wrong moment does not change how far the points
/// are from the eyes): the drop's points stand still in the room while nothing moves the world, so `|A - head| = k |a|` and
/// `|B - head| = k |b|` at each still moment, `k` room metres a world metre. Solved for `k` and each drop's two points (Gauss-Newton
/// over the last few drops). Used when VRChat's log does not say the tracking scale.
#[derive(Clone, Debug, Default)]
pub struct RangeScale {
    /// (drop, head, |a|, |b|, the points as first placed: the solve's start).
    samples: VecDeque<(u32, V3, f32, f32, V3, V3)>,
    pub k: Option<f32>,
    pub rms: f32,
    /// How many solves were taken (each one a new `k`).
    pub solves: u32,
    /// How many samples were ever added (a strike of [`ScaleCheck`] needs the window mostly renewed).
    pub added_total: u64,
    /// The last solve tried: its `k`, its fit (room metres, root mean square), `k`'s standard error against `k`, the head's
    /// spread (room metres) and the samples.
    pub last: Option<(f32, f32, f32, f32, usize)>,
    solved_at: f64,
    added: usize,
}

const RANGE_SAMPLES: usize = 900;
const RANGE_DROPS: usize = 3;
/// The head's spread about its middle within one drop that a solve needs (square metres), and how many still moments. Each
/// drop has its own A and B, so only the head's moves within one drop pin `k`. The prototype pinned `k` with 8 to 17 cm.
/// Batch 1206's live sandbox run (2026-12-06): a gate of 3 cm summed over drops let a head that only turned (at most
/// 6.5 cm in any drop) through. Its solves agreed with each other at 0.759 against VRChat's right 0.898, the right figure
/// was doubted, and the world slid 100 to 340 mm with each walk.
const RANGE_SPREAD: f32 = 0.08 * 0.08;
const RANGE_LEAST: usize = 60;
/// A solve whose distances miss by more than this (room metres, root mean square) is not taken.
const RANGE_RMS: f32 = 0.006;
/// A solve whose `k` is less sure than this (standard error against `k`) is not taken. Batch 1206's prototype on the sandbox's
/// recording (`anchor/tools/range_proto.py`): with the head moved 8 to 17 cm, `k` came within 0.1 to 0.6 % of VRChat's, its
/// standard error 0.1 to 0.2 %; with the head only turning (under 3 cm) nothing was pinned, and a fit could be small and wrong.
const RANGE_SE: f64 = 0.01;
const RANGE_ITERATIONS: usize = 20;

impl RangeScale {
    pub fn add(&mut self, now: f64, drop: u32, head: V3, da: f32, db: f32, pa: V3, pb: V3) {
        self.samples.push_back((drop, head, da, db, pa, pb));
        while self.samples.len() > RANGE_SAMPLES {
            self.samples.pop_front();
        }
        let drops: Vec<u32> = {
            let mut d: Vec<u32> = self.samples.iter().map(|s| s.0).collect();
            d.dedup();
            d
        };
        if drops.len() > RANGE_DROPS {
            let keep = drops[drops.len() - RANGE_DROPS];
            self.samples.retain(|s| s.0 >= keep);
        }
        self.added += 1;
        self.added_total += 1;
        if now - self.solved_at >= 0.5 && self.added >= 20 {
            self.solved_at = now;
            self.added = 0;
            self.solve();
        }
    }

    pub fn forget(&mut self) {
        *self = Self::default();
    }

    fn solve(&mut self) {
        let n = self.samples.len();
        if n < RANGE_LEAST {
            return;
        }
        let mut drops: Vec<u32> = self.samples.iter().map(|s| s.0).collect();
        drops.dedup();
        // The head's spread within each drop: the largest one counts (never a sum: drops that each only turned do not add up).
        let mut spread = 0.0f32;
        for d in &drops {
            let heads: Vec<V3> = self.samples.iter().filter(|s| s.0 == *d).map(|s| s.1).collect();
            let m = scale(heads.iter().fold([0.0; 3], |acc, h| add(acc, *h)), 1.0 / heads.len() as f32);
            spread = spread.max(heads.iter().map(|h| geometry::dot(sub(*h, m), sub(*h, m))).sum::<f32>() / heads.len() as f32);
        }
        if spread < RANGE_SPREAD {
            return;
        }
        // Unknowns: k, then each drop's A and B.
        let m = 1 + 6 * drops.len();
        let mut x = vec![0.0f64; m];
        // From the last solve, else from the scale the first sample was placed with (its point's distance in the room against
        // the world's): a start consistent with the points' starts.
        x[0] = self.k.map_or_else(
            || {
                let s = &self.samples[0];
                (geometry::norm(sub(s.4, s.1)) / s.2.max(1e-3)) as f64
            },
            |k| k as f64,
        );
        for (j, d) in drops.iter().enumerate() {
            let first = self.samples.iter().find(|s| s.0 == *d).expect("a sample of it");
            for c in 0..3 {
                x[1 + 6 * j + c] = first.4[c] as f64;
                x[4 + 6 * j + c] = first.5[c] as f64;
            }
        }
        let mut rms = f64::MAX;
        let mut sigma = f64::MAX;
        let mut normal = Vec::new();
        for _ in 0..RANGE_ITERATIONS {
            let mut ata = vec![vec![0.0f64; m]; m];
            let mut atb = vec![0.0f64; m];
            let mut sum = 0.0;
            for s in &self.samples {
                let j = drops.iter().position(|d| *d == s.0).expect("listed");
                for (off, dist) in [(1 + 6 * j, s.2), (4 + 6 * j, s.3)] {
                    let p = [x[off], x[off + 1], x[off + 2]];
                    let d = [p[0] - s.1[0] as f64, p[1] - s.1[1] as f64, p[2] - s.1[2] as f64];
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-6);
                    let r = len - x[0] * dist as f64;
                    sum += r * r;
                    let mut g = vec![(0usize, -(dist as f64))];
                    for c in 0..3 {
                        g.push((off + c, d[c] / len));
                    }
                    for (a, ga) in &g {
                        atb[*a] -= ga * r;
                        for (b, gb) in &g {
                            ata[*a][*b] += ga * gb;
                        }
                    }
                }
            }
            rms = (sum / (2 * n) as f64).sqrt();
            sigma = (sum / (2 * n).saturating_sub(m).max(1) as f64).sqrt();
            // k's error is read from the normal matrix before its damping (batch 1206 review: with it, an unpinned k's error
            // came out about 0.3 %).
            normal = ata.clone();
            for (i, row) in ata.iter_mut().enumerate() {
                row[i] += 1e-6 + 1e-3 * row[i];
            }
            let Some(step) = solve_linear(ata, atb) else { return };
            for i in 0..m {
                x[i] += step[i];
            }
            if step.iter().fold(0.0f64, |a, s| a.max(s.abs())) < 1e-7 {
                break;
            }
        }
        let k = x[0] as f32;
        self.rms = rms as f32;
        // How well the head's moves pinned k: its standard error, from the normal matrix.
        let mut unit = vec![0.0f64; m];
        unit[0] = 1.0;
        let se = solve_linear(normal, unit).map_or(f64::INFINITY, |z| z[0].max(0.0).sqrt() * sigma) / x[0].abs().max(1e-6);
        self.last = Some((k, self.rms, se as f32, spread.sqrt(), n));
        if k.is_finite() && (0.05..20.0).contains(&k) && self.rms < RANGE_RMS && se < RANGE_SE {
            self.k = Some(k);
            self.solves += 1;
        }
    }
}

/// How far VRChat's logged scale and the distances' may differ before it counts as a disagreement (batch 1206's prototype
/// on the sandbox's recording: the distances' k within -0.4 to +0.6 % of VRChat's once the head had moved 8 cm or more)...
pub const SCALE_DOUBT: f32 = 0.04;
/// ... and how close they must come again before VRChat's figure is trusted again (apart from the first: no flapping on a
/// steady bias near the first).
pub const SCALE_AGREE: f32 = 0.02;
/// Disagreeing (or, once doubted, agreeing) solves in a row that change the verdict...
const SCALE_STRIKES: u8 = 3;
/// ... each on a window mostly renewed since the last one counted (half of [`RANGE_SAMPLES`]: about ten seconds of still
/// readings), so three are three measures, not one window solved three times (batch 1206 review).
const SCALE_RENEWED: u64 = RANGE_SAMPLES as u64 / 2;

/// VRChat's logged tracking scale checked against the eyes anchor's distances ([`RangeScale`]), not trusted blindly (batch 1206:
/// a log line can be stale, from another avatar, or not his VRChat's). Each new solve of the distances is compared; three in a
/// row more than [`SCALE_DOUBT`] off and the distances are followed, three in a row within it and VRChat's figure is again.
#[derive(Clone, Debug, Default)]
pub struct ScaleCheck {
    /// The distances' solve last compared ([`RangeScale::solves`]).
    pub seen: u32,
    strikes: u8,
    agreed: u8,
    /// The distances are followed instead of VRChat's figure.
    pub doubted: bool,
    /// How often the verdict changed (for the log).
    pub changes: u32,
    /// The last comparison: VRChat's scale, the distances' (world metres a room metre).
    pub last: Option<(f32, f32)>,
    /// [`RangeScale::added_total`] at the last comparison counted.
    counted_at: Option<u64>,
}

impl ScaleCheck {
    /// One new solve of the distances (`range_k`: room metres a world metre; `se`: its standard error against it; `added`:
    /// [`RangeScale::added_total`]) against VRChat's figure (world metres a room metre). Counted only on a window mostly
    /// renewed since the last counted. Returns whether the verdict changed.
    pub fn check(&mut self, vrchat: f32, range_k: f32, se: f32, added: u64) -> bool {
        let theirs = 1.0 / range_k;
        self.last = Some((vrchat, theirs));
        if self.counted_at.is_some_and(|c| added.saturating_sub(c) < SCALE_RENEWED) {
            return false;
        }
        self.counted_at = Some(added);
        let off = (theirs / vrchat - 1.0).abs();
        if off > SCALE_DOUBT.max(4.0 * se) {
            self.strikes = (self.strikes + 1).min(SCALE_STRIKES);
            self.agreed = 0;
        } else if off < if self.doubted { SCALE_AGREE } else { SCALE_DOUBT } {
            self.agreed = (self.agreed + 1).min(SCALE_STRIKES);
            self.strikes = 0;
        } else {
            // Between the two (or not beyond its own error): neither.
            self.strikes = 0;
            self.agreed = 0;
        }
        let was = self.doubted;
        if !self.doubted && self.strikes >= SCALE_STRIKES {
            self.doubted = true;
        } else if self.doubted && self.agreed >= SCALE_STRIKES {
            self.doubted = false;
        }
        if was != self.doubted {
            self.changes += 1;
        }
        was != self.doubted
    }

    /// VRChat said a new figure, or another avatar is worn: judged afresh (VRChat's figure first).
    pub fn restart(&mut self) {
        if self.doubted {
            self.changes += 1;
        }
        *self = Self { seen: self.seen, changes: self.changes, last: self.last, ..Self::default() };
    }
}

/// Gaussian elimination with partial pivoting.
fn solve_linear(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|i, j| a[*i][c].abs().total_cmp(&a[*j][c].abs()))?;
        if a[p][c].abs() < 1e-12 {
            return None;
        }
        a.swap(c, p);
        b.swap(c, p);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            if f != 0.0 {
                for k in c..n {
                    a[r][k] -= f * a[c][k];
                }
                b[r] -= f * b[c];
            }
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        let s: f64 = (r + 1..n).map(|k| a[r][k] * x[k]).sum();
        x[r] = (b[r] - s) / a[r][r];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// A pose's heading about up (radians, where +Z points, levelled; `geometry::rotation` about +Y by `t` adds `t`).
pub fn heading_of(m: &M34) -> f32 {
    let z = axis(m, 2);
    z[0].atan2(z[2])
}

/// A turn of `radians` about the vertical through `at`, then a move by `by` (room space).
pub fn turn_and_move(at: V3, radians: f32, by: V3) -> M34 {
    let mut m = crate::motion::turn_about(at, radians);
    for i in 0..3 {
        m[i][3] += by[i];
    }
    m
}

/// What is left to show of the corrections (shown = ease ∘ estimate), a step of `dt` seconds towards none, about the head: its
/// yaw and its move each shrink by `exp(-dt / tau)`; a jump larger than [`SNAP_RAD`] or [`SNAP_M`] is shown at once.
pub fn ease(ease: &M34, head: V3, dt: f32, tau: f32) -> M34 {
    let yaw = heading_of(ease);
    let moved = sub(apply(ease, head), head);
    if yaw.abs() > SNAP_RAD || norm(moved) > SNAP_M {
        return IDENTITY;
    }
    let f = (-dt.max(0.0) / tau.max(1e-3)).exp();
    if yaw.abs() * f < 1e-5 && norm(moved) * f < 1e-5 {
        return IDENTITY;
    }
    turn_and_move(head, yaw * f, scale(moved, f))
}

/// [`ease`], its yaw shown no faster than `cap` radians a second, or than [`EASE_REST_S`] would at rest when that is faster
/// (batch 1227 round 6: a correction never seen as a jump or a wobble, and never dragged out). What the cap holds back may take a correction up to [`CORRECTION_HELD_RAD`] past [`SNAP_RAD`] without it being
/// shown at once. The move is shrunk by the same part as the yaw when the cap holds.
pub fn ease_capped(e: &M34, head: V3, dt: f32, tau: f32, cap: f32) -> M34 {
    let yaw = heading_of(e);
    let moved = sub(apply(e, head), head);
    // What the cap held back (CORRECTION_HELD_RAD) never tips a correction over the jump threshold.
    let next = if yaw.abs() > SNAP_RAD && yaw.abs() <= SNAP_RAD + CORRECTION_HELD_RAD && norm(moved) <= SNAP_M {
        let f = (-dt.max(0.0) / tau.max(1e-3)).exp();
        turn_and_move(head, yaw * f, scale(moved, f))
    } else {
        ease(e, head, dt, tau)
    };
    let to = heading_of(&next);
    let step = (yaw - to).abs();
    // Never slower than the rest's own easing would show it (a large correction is not dragged out for a second).
    // And never more than CORRECTION_STEP_MAX_RAD in one frame, a frame after an overlay pause too.
    let most = (cap.max(yaw.abs() / EASE_REST_S) * dt.max(0.0)).min(CORRECTION_STEP_MAX_RAD);
    if yaw.abs() > SNAP_RAD + CORRECTION_HELD_RAD || step <= most || step < 1e-6 {
        return next;
    }
    let part = most / step;
    let left = sub(apply(&next, head), head);
    turn_and_move(head, yaw + (to - yaw) * part, add(moved, scale(sub(left, moved), part)))
}

/// The most a paced correction moves in one frame (radians): below the stick turn's own step at full speed (200 deg/s, 2.8 deg
/// a 14 ms frame).
pub const CORRECTION_STEP_MAX_RAD: f32 = 1.5 * std::f32::consts::PI / 180.0;

/// How far past [`SNAP_RAD`] a correction the cap held back is still eased (radians).
pub const CORRECTION_HELD_RAD: f32 = 3.0 * std::f32::consts::PI / 180.0;

/// How fast a correction is shown at rest (radians a second), and the part of the last stick turn's own speed it may add to
/// that while the turn is shown and settles ([`crate::motion::TURN_SETTLE_S`] after it, while the eye still takes the world as
/// moving): past that a correction is never seen as a jump or a wobble.
pub const CORRECTION_REST_RAD_S: f32 = 10.0 * std::f32::consts::PI / 180.0;
pub const CORRECTION_OF_TURN: f32 = 0.5;

pub const SNAP_RAD: f32 = 10.0 * std::f32::consts::PI / 180.0;
pub const SNAP_M: f32 = 0.4;
/// How fast what is left of a correction is shown (seconds): with the sticks moving or the head turning faster than
/// [`EASE_TURNING`] (radians a second) a correction is not seen; at rest it would be.
pub const EASE_MOVING_S: f32 = 0.06;
pub const EASE_REST_S: f32 = 0.25;
pub const EASE_TURNING: f32 = 0.5;

/// The fused estimate's state ([`crate::motion::Locomotion`] keeps one).
#[derive(Clone, Debug)]
pub struct Fused {
    /// Anchor space to the room: the estimate, what is shown last turn, and what is left of corrections to show.
    pub est: M34,
    pub shown: M34,
    pub eased: M34,
    /// The estimate after each turn (newest last, the last [`crate::motion::ANCHOR_TIMELINE_S`]) and that turn's process noise
    /// (position, yaw variances).
    pub line: VecDeque<(f64, M34, [f32; 2])>,
    pub yaw: Dof,
    pub pos: [Dof; 3],
    /// The drop's reference points in anchor space, the drop, the scale it was read with, and A's place in the room then.
    pub reference: Option<([V3; 2], u32, f32)>,
    /// The last drop's A in anchor space: the yaw's pivot, in the room where the estimate puts it ([`Fused::pivot_room`]).
    /// (Batch 1206: kept in the room and moved by each correction, it drifted from the head by 2 % a second at rest, 292 km
    /// after twelve minutes of the sandbox's recording, and the next drop's lever made the position's variance 2.5e4 m².)
    pub pivot_anchor: Option<V3>,
    /// The moment of the last reading taken (its process noise counted to it).
    pub last_at: Option<f64>,
    pub range: RangeScale,
    /// Readings taken, references set, readings that moved the world by themselves (a mover), the last correction (radians,
    /// metres), the largest one since the last log.
    pub updates: u64,
    pub references: u64,
    pub movers: u64,
    pub last_fix: (f32, f32),
    pub most_fix: (f32, f32),
    /// The estimate's uncertainty growth with nothing moving it (position, yaw variances a second): [`Q_REST_M`],
    /// [`Q_REST_RAD`] (a field for the simulation's sweep).
    pub rest: [f32; 2],
    /// The process noise of turns no longer in `line` and newer than the last reading.
    carried: [f32; 2],
}

impl Default for Fused {
    fn default() -> Self {
        Self { est: IDENTITY, shown: IDENTITY, eased: IDENTITY, line: VecDeque::new(), yaw: Dof::default(), pos: [Dof::default(); 3], reference: None, pivot_anchor: None, last_at: None, range: RangeScale::default(), updates: 0, references: 0, movers: 0, last_fix: (0.0, 0.0), most_fix: (0.0, 0.0), rest: [Q_REST_M, Q_REST_RAD], carried: [0.0; 2] }
    }
}

/// Base growth of the estimate's uncertainty with nothing moving it (variance a second): what drifts slowly is still corrected
/// (and a world that moves by itself is caught by its readings' disagreement, `NIS_MOVED`). 0.1 mm and 0.1 mrad a root
/// second. (Batch 1206: once it really applied, 1 mm let his simulated looks about move the still world 34 to 41 mm a second,
/// past the limits; 0.05 to 0.2 kept all five leads and sizes at 21 to 28 mm a second. A stick turn's heading error is taken
/// out by the turn's own noise, [`motion_noise`], whatever this is: `stick_turn_heading_by_rest_noise`.)
pub const Q_REST_M: f32 = 0.0001 * 0.0001;
pub const Q_REST_RAD: f32 = 0.0001 * 0.0001;
/// What the sticks' estimate may be off by (a part of what it moved): VRChat's speeds against the stick model, a turn's speed.
const Q_STICKS: f32 = 0.15 * 0.15;

/// The process noise of one turn's motion `m` (room space) about the head, with the drop's point `pivot` that far: (position,
/// yaw) variances.
pub fn motion_noise(m: &M34, head: V3, pivot: Option<V3>) -> [f32; 2] {
    if *m == IDENTITY {
        return [0.0, 0.0];
    }
    let turned = heading_of(m).abs();
    let moved = norm(sub(apply(m, head), head));
    let lever = pivot.map_or(0.0, |p| {
        let d = sub(p, head);
        d[0].hypot(d[2])
    });
    [Q_STICKS * (moved + turned * lever * lever), Q_STICKS * turned]
}

impl Fused {
    /// The reference's two points where the estimate puts them in the room now.
    pub fn reference_room(&self) -> Option<[V3; 2]> {
        self.reference.map(|([a, b], _, _)| [apply(&self.est, a), apply(&self.est, b)])
    }

    /// The yaw's pivot (the last drop's A) where the estimate puts it in the room.
    pub fn pivot_room(&self) -> Option<V3> {
        self.pivot_anchor.map(|p| apply(&self.est, p))
    }

    /// The estimate at `t`: between the turns around it.
    pub fn at(&self, t: f64) -> Option<M34> {
        pose_between(&self.line, t)
    }

    /// One turn: the estimate moved by `motion` (room space) now, with its process noise.
    pub fn turn(&mut self, now: f64, motion: &M34, head: V3, keep_s: f64) {
        // (Made rigid again each time: batch 1206's recording had the estimate's level axes 1.00014 long after fifteen minutes
        // of f32 compositions, and `inverse` takes it as rigid.)
        self.est = between(&compose(motion, &self.est), &IDENTITY, 0.0);
        let q = motion_noise(motion, head, self.pivot_room());
        self.line.push_back((now, self.est, q));
        while self.line.front().is_some_and(|(t, _, _)| now - t > keep_s) {
            // Its noise is still owed when no reading has come since (batch 1207 review: a gap longer than the line kept only
            // its last half second of motion).
            if let Some((at, _, n)) = self.line.pop_front() {
                if self.last_at.is_some_and(|from| at > from) {
                    self.carried[0] += n[0];
                    self.carried[1] += n[1];
                }
            }
        }
    }

    /// The process noise from the last reading's moment to `t`.
    fn grow_to(&mut self, t: f64) {
        // (Batch 1206, the heading a stick turn left for good in the live run: the first reading returned here before setting
        // `last_at`, so it stayed unset and no process noise was ever added, a turn's included. A heading 0.5 degree off, 3 of
        // a reading's sigmas, then went into the drop's reference and was never corrected; only "the world moved by itself"
        // (25 sigmas) moved the estimate.)
        let Some(from) = self.last_at else {
            self.last_at = Some(t);
            return;
        };
        if t <= from {
            return;
        }
        let mut q = std::mem::take(&mut self.carried);
        for (at, _, n) in self.line.iter() {
            if *at > from && *at <= t {
                q[0] += n[0];
                q[1] += n[1];
            }
        }
        let dt = (t - from) as f32;
        q[0] += self.rest[0] * dt;
        q[1] += self.rest[1] * dt;
        self.yaw.grow(q[1]);
        for d in self.pos.iter_mut() {
            d.grow(q[0]);
        }
        self.last_at = Some(t);
    }

    /// Whether a reading of `drop` read with scale `k` would be a new reference (the drop's first, or the scale changed).
    pub fn needs_reference(&self, drop: u32, k: f32) -> bool {
        match self.reference {
            Some((_, d, k0)) => d != drop || (k - k0).abs() > 0.01 * k0,
            None => true,
        }
    }

    /// A reading of the moment `t`: the drop's two points placed in the room (`pa`, `pb`), read with scale `k` (room metres a
    /// world metre), and the variances of its yaw and of A's place. Returns the correction taken (radians, metres).
    ///
    /// A new drop's first reading is its reference at once, whatever moved then (batch 1206: waiting for a quiet one, as the
    /// review proposed, let the sticks' error of the whole walk into the reference, which no later reading can take out: the
    /// simulation's median at 2 m went from 6 to 165 mm). The walk's speed times the timing error (about 4 cm in the sandbox)
    /// stays in it instead.
    pub fn reading(&mut self, t: f64, drop: u32, k: f32, pa: V3, pb: V3, variances: [f32; 2], max_gain: f32) -> Option<(f32, f32)> {
        let [r_yaw, r_pos] = variances;
        let est_t = self.at(t)?;
        let fresh = self.needs_reference(drop, k);
        self.grow_to(t);
        if fresh {
            let back = inverse(&est_t);
            // The pivot moved from the last drop's A to this one's: the estimate's yaw error is a move there.
            if let Some(old) = self.pivot_anchor.map(|p| apply(&est_t, p)) {
                let d = sub(pa, old);
                let lever2 = d[0] * d[0] + d[2] * d[2];
                self.pos[0].xx += lever2 as f64 * self.yaw.xx;
                self.pos[2].xx += lever2 as f64 * self.yaw.xx;
            }
            self.reference = Some(([apply(&back, pa), apply(&back, pb)], drop, k));
            self.pivot_anchor = Some(apply(&back, pa));
            self.yaw.new_drop(r_yaw);
            for d in self.pos.iter_mut() {
                d.new_drop(r_pos);
            }
            self.references += 1;
            return Some((0.0, 0.0));
        }
        let ([ra, rb], _, _) = self.reference.expect("set");
        let (ea, eb) = (apply(&est_t, ra), apply(&est_t, rb));
        let (seen, shown) = (sub(pb, pa), sub(eb, ea));
        if seen[0].hypot(seen[2]) < 1e-3 || shown[0].hypot(shown[2]) < 1e-3 {
            return None;
        }
        let y_yaw = wrap(seen[0].atan2(seen[2]) - shown[0].atan2(shown[2]));
        let y_pos = sub(pa, ea);
        let (x_yaw, _) = self.yaw.update(y_yaw, r_yaw, max_gain);
        let mut x_pos = [0.0f32; 3];
        for i in 0..3 {
            x_pos[i] = self.pos[i].update(y_pos[i], r_pos, max_gain).0;
        }
        let moved = self.yaw.strikes == MOVER_STRIKES || self.pos.iter().any(|d| d.strikes == MOVER_STRIKES);
        self.movers += moved as u64;
        self.updates += 1;
        // The estimate's error removed at the reading's moment: turned back about A, moved back.
        let fix = turn_and_move(ea, -x_yaw, scale(x_pos, -1.0));
        // In anchor space, for every turn from that moment on (what the sticks did since is kept).
        let a_c = compose(&inverse(&est_t), &compose(&fix, &est_t));
        let before = self.est;
        for (at, e, _) in self.line.iter_mut() {
            if *at >= t {
                *e = compose(e, &a_c);
            }
        }
        self.est = between(&compose(&self.est, &a_c), &IDENTITY, 0.0);
        // Shown as it was this turn; eased in from here.
        self.eased = compose(&self.eased, &compose(&before, &inverse(&self.est)));
        let size = (x_yaw.abs(), norm(x_pos));
        self.last_fix = size;
        self.most_fix = (self.most_fix.0.max(size.0), self.most_fix.1.max(size.1));
        Some(size)
    }

    /// How far a reading's yaw (its two points placed in the room) is from the estimate of the moment `t` (radians; none before
    /// a reference or between drops): what [`ShowDelay`] scores its candidates on.
    pub fn yaw_off(&self, t: f64, drop: u32, k: f32, pa: V3, pb: V3) -> Option<f32> {
        if self.needs_reference(drop, k) {
            return None;
        }
        let est_t = self.at(t)?;
        let ([ra, rb], _, _) = self.reference?;
        let (seen, shown) = (sub(pb, pa), sub(apply(&est_t, rb), apply(&est_t, ra)));
        if seen[0].hypot(seen[2]) < 1e-3 || shown[0].hypot(shown[2]) < 1e-3 {
            return None;
        }
        Some(wrap(seen[0].atan2(seen[2]) - shown[0].atan2(shown[2])))
    }

    /// The shown estimate after this turn: what is left of corrections eased towards none.
    pub fn show(&mut self, head: V3, dt: f32, moving: bool) -> M34 {
        self.show_capped(head, dt, moving, f32::INFINITY)
    }

    /// [`Fused::show`], what is left of corrections shown no faster than `cap` radians a second ([`ease_capped`]).
    pub fn show_capped(&mut self, head: V3, dt: f32, moving: bool, cap: f32) -> M34 {
        let tau = if moving { EASE_MOVING_S } else { EASE_REST_S };
        self.eased = if cap.is_finite() { ease_capped(&self.eased, head, dt, tau, cap) } else { ease(&self.eased, head, dt, tau) };
        self.shown = compose(&self.eased, &self.est);
        self.shown
    }

    /// Something outside set what is shown (VRChat's camera, a look's correction): the estimate follows it.
    pub fn follow_outside(&mut self, shown: &M34) {
        if *shown != self.shown {
            self.est = compose(&inverse(&self.eased), shown);
            self.shown = *shown;
        }
    }

    /// Another avatar or a new drop: nothing of the last drop's reference is compared with.
    pub fn new_drop(&mut self) {
        self.reference = None;
    }
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// The head's level axes in the room: right, back (SteamVR's z), without its pitch and roll.
pub fn level_axes(head: &M34) -> (V3, V3) {
    let (x, z) = (axis(head, 0), axis(head, 2));
    (geometry::normalized([x[0], 0.0, x[2]]), geometry::normalized([z[0], 0.0, z[2]]))
}

/// Where VRChat turns the world with the smooth-turning stick, learnt from the eyes anchor (batch 1206). It is not the eyes: in
/// the VR sandbox (real VRChat, avatar "M8c a", 2026-12-05) the anchor's two points went round a centre 13 cm (world metres) behind
/// the eyes' receivers, both points (radii 0.33 and 0.91 m, circles to 10 and 27 mm rms) and both directions: the player's root,
/// where the avatar stands, not its view. Turning the estimate about the eyes put the world 2 x 13 cm x sin(turn / 2) off by the
/// end of each turn (16 cm after 85 degrees), which the anchor then had to take back. Learnt per avatar (its view's offset from its
/// root is the avatar's): from pairs of readings 0.06 to 0.4 s apart while only the stick turned the world, the head nearly
/// still, the centre that turns the first pair of points into the second, in the head's level frame.
#[derive(Clone, Debug, Default)]
pub struct TurnPivot {
    ata: [[f64; 2]; 2],
    atb: [f64; 2],
    pub pairs: u32,
    last: Option<(f64, u32, M34, V3, V3)>,
    /// The centre from the eyes in the head's level frame (room metres: to the right, to the back), once learnt.
    pub offset: Option<[f32; 2]>,
}

/// Pairs before the learnt centre is used.
pub const PIVOT_PAIRS: u32 = 6;
/// Where a learnt centre may be (room metres from the eyes, in the head's level frame): to the side at most, behind at least
/// and at most. VRChat turns about the avatar's root under the view: 13 cm behind the eyes in the VR sandbox. Past these a
/// pair was misread, and nothing is learnt (until then, and when nothing is learnt, the turn is about the eyes).
const PIVOT_SIDE_M: f32 = 0.08;
const PIVOT_BACK_M: [f32; 2] = [-0.03, 0.25];
/// The oldest first reading of a pair (seconds): a slow turn (40 degrees a second) takes a quarter of a second to turn
/// [`PIVOT_TURN_RAD`]; the first reading is kept until the turn is that far (batch 1207 review: replaced every 60 ms, a turn
/// that slow never made a pair).
const PIVOT_PAIR_S: f64 = 1.0;
/// The least turn of a pair (radians).
const PIVOT_TURN_RAD: f32 = 0.1;

impl TurnPivot {
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// A reading's two points in the room, placed with `head` of its moment, while the stick turned the world (the caller
    /// says); `walked_at`: when the player last went through the world otherwise. A pair is two readings of one drop at most
    /// [`PIVOT_PAIR_S`] apart and at least [`PIVOT_TURN_RAD`] turned, with no walk between them (from 0.15 s before the first:
    /// VRChat's frames come late) and the head nearly still; the first is kept while the turn is too small.
    pub fn add(&mut self, t: f64, drop: u32, head: &M34, pa: V3, pb: V3, walked_at: Option<f64>) {
        let now = Some((t, drop, *head, pa, pb));
        let Some((t1, d1, h1, a1, b1)) = self.last else {
            self.last = now;
            return;
        };
        if d1 != drop || t - t1 > PIVOT_PAIR_S || t < t1 || walked_at.is_some_and(|w| w >= t1 - 0.15) {
            self.last = now;
            return;
        }
        if t - t1 < 0.06 {
            return;
        }
        let (o1, o2) = (origin(&h1), origin(head));
        let moved = sub(o2, o1);
        let (r1, k1) = level_axes(&h1);
        let (r2, k2) = level_axes(head);
        let head_turn = wrap(k2[0].atan2(k2[2]) - k1[0].atan2(k1[2]));
        if moved[0].hypot(moved[2]) > 0.03 || head_turn.abs() > 0.09 {
            self.last = now;
            return;
        }
        let (s1, s2) = (sub(b1, a1), sub(pb, pa));
        let phi = wrap(s2[0].atan2(s2[2]) - s1[0].atan2(s1[2]));
        if phi.abs() < PIVOT_TURN_RAD {
            return;
        }
        self.last = now;
        // The turn by phi about +y (headings, atan2(x, z), add phi): P2 - C = R (P1 - C), so (I - R) C = P2 - R P1, with
        // C = h + o_right r + o_back b: two equations a point, in x and z.
        let (c, s) = (phi.cos(), phi.sin());
        let rot = |p: V3| [p[0] * c + p[2] * s, -p[0] * s + p[2] * c];
        let less = |p: V3| {
            let q = rot(p);
            [p[0] - q[0], p[2] - q[1]]
        };
        let h = scale(add(o1, o2), 0.5);
        let (r, b) = (geometry::normalized(add(r1, r2)), geometry::normalized(add(k1, k2)));
        let (cr, cb, ch) = (less(r), less(b), less(h));
        for (p1, p2) in [(a1, pa), (b1, pb)] {
            let q = rot(p1);
            let rhs = [p2[0] - q[0] - ch[0], p2[2] - q[1] - ch[1]];
            for row in 0..2 {
                let g = [cr[row] as f64, cb[row] as f64];
                for i in 0..2 {
                    for j in 0..2 {
                        self.ata[i][j] += g[i] * g[j];
                    }
                    self.atb[i] += g[i] * rhs[row] as f64;
                }
            }
        }
        self.pairs += 1;
        let det = self.ata[0][0] * self.ata[1][1] - self.ata[0][1] * self.ata[1][0];
        if self.pairs >= PIVOT_PAIRS && det.abs() > 1e-9 {
            let o = [
                ((self.atb[0] * self.ata[1][1] - self.atb[1] * self.ata[0][1]) / det) as f32,
                ((self.ata[0][0] * self.atb[1] - self.ata[1][0] * self.atb[0]) / det) as f32,
            ];
            self.offset = (o[0].abs() <= PIVOT_SIDE_M && (PIVOT_BACK_M[0]..=PIVOT_BACK_M[1]).contains(&o[1])).then_some(o);
        }
    }

    /// Where the stick turns the world about, for this head (room): the learnt centre, else the eyes.
    pub fn centre(&self, head: &M34) -> V3 {
        let eyes = origin(head);
        let Some(o) = self.offset else { return eyes };
        let (r, b) = level_axes(head);
        add(eyes, add(scale(r, o[0]), scale(b, o[1])))
    }
}

/// A pose between the two entries around `t` (the oldest or newest beyond them): its move in proportion, its turn about the
/// axis between (they are a turn apart: a degree or two at most).
pub fn pose_between(line: &VecDeque<(f64, M34, [f32; 2])>, t: f64) -> Option<M34> {
    let i = line.partition_point(|(at, _, _)| *at <= t);
    if i == 0 {
        return line.front().map(|e| e.1);
    }
    if i >= line.len() {
        return line.back().map(|e| e.1);
    }
    let ((t0, a, _), (t1, b, _)) = (&line[i - 1], &line[i]);
    let f = if t1 > t0 { ((t - t0) / (t1 - t0)) as f32 } else { 0.0 };
    Some(between(a, b, f))
}

/// Two poses mixed: `f` of the way from `a` to `b`, made orthonormal again.
pub fn between(a: &M34, b: &M34, f: f32) -> M34 {
    let mut m: M34 = std::array::from_fn(|r| std::array::from_fn(|c| a[r][c] + (b[r][c] - a[r][c]) * f));
    let x = geometry::normalized(axis(&m, 0));
    let y = geometry::normalized(sub(axis(&m, 1), scale(x, geometry::dot(x, axis(&m, 1)))));
    let z = geometry::cross(x, y);
    for r in 0..3 {
        m[r][0] = x[r];
        m[r][1] = y[r];
        m[r][2] = z[r];
    }
    let _ = origin(&m);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At rest with a certain estimate, a new drop's readings teach only its reference: the estimate does not move, however noisy
    /// the first reading was.
    #[test]
    fn at_rest_a_new_drop_s_noisy_first_reading_moves_nothing() {
        let mut d = Dof { xx: 1e-8, ..Dof::default() };
        d.new_drop(1e-4);
        // The first reading was 2 cm off (its noise): every later one says the reference is 2 cm off.
        let mut moved = 0.0;
        for _ in 0..50 {
            let (x, _) = d.update(-0.02, 1e-4, 1.0);
            moved += x;
        }
        assert!(moved.abs() < 1e-4, "{moved}");
        assert!((d.b - 0.02).abs() < 2e-3, "{:?}", d);
    }

    /// Moving, the sticks' error grows and the readings correct it, the reference's error staying what it was.
    #[test]
    fn moving_the_readings_take_the_sticks_error_out() {
        let mut d = Dof { xx: 1e-8, ..Dof::default() };
        d.new_drop(1e-6);
        let mut err = 0.0f32;
        for _ in 0..100 {
            // The sticks walk the estimate off by 3 mm a turn; their variance grows to match.
            err += 0.003;
            d.grow(0.003 * 0.003 * 4.0);
            let (x, _) = d.update(-err, 1e-6, 1.0);
            err -= x;
        }
        assert!(err.abs() < 0.003, "left {err}");
    }

    /// A reading far off (the world moved by itself) is taken, not ignored.
    #[test]
    fn a_world_that_moves_by_itself_is_followed() {
        let mut d = Dof { xx: 1e-8, ..Dof::default() };
        d.new_drop(1e-6);
        let mut err = 0.5f32;
        for _ in 0..20 {
            let (x, _) = d.update(-err, 1e-6, 1.0);
            err -= x;
        }
        assert!(err.abs() < 0.05, "left {err}");
    }

    /// Batch 1206's live run: after each stick turn the heading stayed 0.4 to 0.7 degree off until the next turn (no process
    /// noise was ever added: `grow_to` never set its start). Through `Fused` itself: a turn the sticks make 0.5 degree short,
    /// readings left out while it turns, then a second at rest: the heading is pulled back, and nothing moves at rest before it.
    #[test]
    fn a_stick_turn_s_heading_error_is_taken_out_at_rest_within_a_second() {
        let (right_after, settled) = stick_turn_heading(Fused::default().rest, &[90]);
        assert!((right_after + 0.5).abs() < 0.05, "the sticks left it 0.5 short: {right_after}");
        assert!(settled[0].abs() < 0.05, "a second at rest later the heading is still {} degree off", settled[0]);
    }

    /// Batch 1206's sweep of the rest noise: the heading left after the turn, then after 0.1 to 2 seconds at rest.
    #[test]
    #[ignore = "a sweep, printed"]
    fn stick_turn_heading_by_rest_noise() {
        for sd in [1.0f32, 0.5, 0.3, 0.2, 0.1, 0.05, 0.0] {
            let q = (sd * 0.001).powi(2);
            let (after, settled) = stick_turn_heading([q, q], &[9, 23, 45, 90, 180]);
            println!("rest {sd:.2}: after the turn {after:+.3} deg; at rest 0.1 s {:+.3}, 0.25 s {:+.3}, 0.5 s {:+.3}, 1 s {:+.3}, 2 s {:+.3}", settled[0], settled[1], settled[2], settled[3], settled[4]);
        }
    }

    /// A 30 degree stick turn the sticks make 29.5 after a second at rest, then readings at rest: the heading's error (degrees)
    /// right after the turn and after each count of readings in `at` (90 a second).
    fn stick_turn_heading(rest: [f32; 2], at: &[usize]) -> (f32, Vec<f32>) {
        let head = [0.0, 1.6, 0.0];
        let (a0, b0) = ([0.05, 1.6, -0.35], [0.59, 1.6, -0.35]);
        let centre = [0.0, 1.6, 0.13];
        let mut f = Fused { rest, ..Fused::default() };
        let dt = 1.0 / 90.0;
        let mut t = 0.0f64;
        let mut world = IDENTITY; // the true world: anchor space to the room
        let read = |f: &mut Fused, t: f64, world: &M34| f.reading(t, 1, 1.0, apply(world, a0), apply(world, b0), [0.003 * 0.003, 0.002 * 0.002], 1.0);
        // At rest: the drop's reference, then its readings (with a little noise of its own).
        for i in 0..90 {
            t += dt;
            f.turn(t, &IDENTITY, head, 0.5);
            let wobble = turn_and_move(head, 0.0005 * (i as f32 * 1.3).sin(), [0.0; 3]);
            read(&mut f, t, &compose(&wobble, &world));
        }
        let still = heading_of(&f.est);
        assert!(still.abs() < 0.002, "nothing turned at rest: {still}");
        // A 30 degree turn over a second, which the sticks make 29.5: no reading taken while it turns.
        let (true_step, model_step) = (30f32.to_radians() / 90.0, 29.5f32.to_radians() / 90.0);
        for _ in 0..90 {
            t += dt;
            world = compose(&turn_about_y(centre, true_step), &world);
            f.turn(t, &turn_about_y(centre, model_step), head, 0.5);
        }
        let off = |f: &Fused, world: &M34| wrap(heading_of(&f.est) - heading_of(world)).to_degrees();
        let right_after = off(&f, &world);
        let mut settled = Vec::new();
        for i in 1..=at.iter().copied().max().unwrap_or(0) {
            t += dt;
            f.turn(t, &IDENTITY, head, 0.5);
            read(&mut f, t, &world);
            if at.contains(&i) {
                settled.push(off(&f, &world));
            }
        }
        (right_after, settled)
    }

    /// Batch 1206: the yaw's pivot stays on the drop's A through thousands of corrections and stick moves (it drifted to
    /// 292 km in the sandbox's recording when it was kept in the room and moved by each correction).
    #[test]
    fn the_pivot_stays_on_the_drop_s_point() {
        let head = [0.0, 1.6, 0.0];
        let (a0, b0) = ([0.05, 1.6, -0.35], [0.59, 1.6, -0.35]);
        let mut f = Fused::default();
        let dt = 1.0 / 90.0;
        let mut world = IDENTITY;
        // (Ending with half a second at rest: the readings have taken out the sticks' error of the last turn.)
        for i in 0..9450 {
            let t = i as f64 * dt;
            // A stick walk and turn now and then, the sticks 2 % off; readings with a few millimetres of noise otherwise.
            let phase = (i / 450) % 4;
            let (truth, model) = match phase {
                1 => (turn_and_move(head, 0.0, [0.0, 0.0, 0.01]), turn_and_move(head, 0.0, [0.0, 0.0, 0.0098])),
                3 => (turn_about_y([0.0, 1.6, 0.13], 0.006), turn_about_y([0.0, 1.6, 0.13], 0.00588)),
                _ => (IDENTITY, IDENTITY),
            };
            world = compose(&truth, &world);
            f.turn(t, &model, head, 0.5);
            if model == IDENTITY {
                let n = 0.003 * (i as f32 * 0.7).sin();
                f.reading(t, 1, 1.0, add(apply(&world, a0), [n, 0.0, -n]), add(apply(&world, b0), [-n, 0.0, n]), [0.003 * 0.003, 0.002 * 0.002], 1.0);
            }
        }
        let pivot = f.pivot_room().expect("a drop");
        let off = norm(sub(pivot, apply(&world, a0)));
        assert!(off < 0.05, "the pivot is {off} m from the drop's A");
        assert!(f.pos.iter().all(|d| d.xx < 1.0), "{:?}", f.pos);
        assert!((0..3).all(|c| (norm(axis(&f.est, c)) - 1.0).abs() < 1e-5), "the estimate is no longer rigid: {:?}", f.est);
    }

    fn turn_about_y(at: V3, radians: f32) -> M34 {
        crate::motion::turn_about(at, radians)
    }

    /// Batch 1206, the replay's 4.85 m jump: a walk's metres of uncertainty leave a reading weighed by its own noise (no
    /// rounding of large numbers cancelling), and after a move is taken the next far reading is a first strike again.
    #[test]
    fn a_walk_s_large_uncertainty_and_a_move_taken_do_not_run_away() {
        let mut d = Dof::default();
        d.grow(9.0);
        d.new_drop(4e-6);
        d.grow(1e-6);
        // 1 cm off against a reading of 2 mm and 1 mm of growth: about 11 of its squared sigmas, not a mover.
        let (_, nis) = d.update(0.01, 4e-6, 1.0);
        assert!((nis - 100.0 / 9.0).abs() < 0.5, "{nis}");
        assert_eq!(d.strikes, 0);
        let mut d = Dof { xx: 1e-6, ..Dof::default() };
        d.new_drop(4e-6);
        for _ in 0..10 {
            d.update(0.0, 4e-6, 1.0);
        }
        for _ in 0..MOVER_STRIKES {
            d.update(0.5, 4e-6, 1.0);
        }
        assert_eq!(d.strikes, MOVER_STRIKES, "the third took the move");
        let xx = d.xx;
        let (x, _) = d.update(1.5, 4e-6, 1.0);
        assert_eq!((x, d.strikes), (0.0, 1), "one far reading after a move is left out");
        assert_eq!(d.xx, xx);
    }

    /// One reading far off between good ones (a head of the wrong moment, a contact's glitch) moves nothing and is not a mover.
    #[test]
    fn one_wild_reading_is_left_out() {
        let mut d = Dof { xx: 1e-6, ..Dof::default() };
        d.new_drop(4e-6);
        for _ in 0..10 {
            d.update(0.0, 4e-6, 1.0);
        }
        let (x, nis) = d.update(0.3, 4e-6, 1.0);
        assert!(nis > NIS_MOVED);
        assert_eq!(x, 0.0);
        assert_eq!(d.strikes, 1);
        d.update(0.0, 4e-6, 1.0);
        assert_eq!(d.strikes, 0);
    }

    /// The stick turns the world about a centre 12 cm behind the eyes; the head looks a little aside and sways: the pairs of
    /// readings find the centre, in the head's level frame, to a centimetre.
    #[test]
    fn vrchat_s_turn_centre_is_found_behind_the_eyes() {
        let head_yaw = 0.4f32;
        let head = geometry::rotation([0.0, 1.0, 0.0], head_yaw, [0.1, 1.6, 0.2]);
        let (r, b) = level_axes(&head);
        let centre = add(origin(&head), add(scale(r, 0.01), scale(b, 0.12)));
        let (a0, b0) = ([0.3f32, 1.5, -0.6], [0.8f32, 1.5, -1.2]);
        let mut p = TurnPivot::default();
        for i in 0..40 {
            let t = i as f64 * 0.021;
            let turned = turn_and_move(centre, -3.3 * t as f32, [0.0; 3]);
            // Each reading's points off by up to 4 mm.
            let n = [0.004 * (i as f32 * 1.7).sin(), 0.0, 0.004 * (i as f32 * 2.3).cos()];
            p.add(t, 1, &head, add(apply(&turned, a0), n), add(apply(&turned, b0), scale(n, -1.0)), None);
        }
        let o = p.offset.expect("learnt");
        assert!((o[0] - 0.01).abs() < 0.015 && (o[1] - 0.12).abs() < 0.015, "{o:?} from {} pairs", p.pairs);
        let c = p.centre(&head);
        assert!(norm(sub(c, centre)) < 0.02);
        // The head moving between two readings: nothing is learnt from them.
        let mut q = TurnPivot::default();
        for i in 0..40 {
            let t = i as f64 * 0.021;
            let h = geometry::rotation([0.0, 1.0, 0.0], head_yaw + 0.5 * i as f32, [0.1, 1.6, 0.2]);
            let turned = turn_and_move(centre, -3.3 * t as f32, [0.0; 3]);
            q.add(t, 1, &h, apply(&turned, a0), apply(&turned, b0), None);
        }
        assert_eq!(q.pairs, 0);
    }

    /// Batch 1207 review: a slow turn (40 degrees a second, 48 readings a second) makes pairs (the first reading is kept until
    /// the turn is far enough); the same turn with a walk in it makes none; a centre past where VRChat's can be is not used.
    #[test]
    fn a_slow_turn_teaches_the_centre_and_a_walk_in_it_nothing() {
        let (a0, b0) = ([0.2f32, 0.0, -0.5], [0.8f32, 0.0, -0.5]);
        let run = |centre: V3, walked: bool| {
            let mut p = TurnPivot::default();
            for n in 0..240 {
                let t = n as f64 / 48.0;
                let w = turn_and_move(centre, 40f32.to_radians() * t as f32, [0.0; 3]);
                p.add(t, 5, &IDENTITY, apply(&w, a0), apply(&w, b0), walked.then_some(t));
            }
            p
        };
        let p = run([0.0, 0.0, 0.13], false);
        let o = p.offset.expect("learnt from a slow turn");
        assert!(p.pairs >= PIVOT_PAIRS && o[0].abs() < 0.01 && (o[1] - 0.13).abs() < 0.01, "{o:?} {}", p.pairs);
        let q = run([0.0, 0.0, 0.13], true);
        assert_eq!((q.pairs, q.offset), (0, None), "a walk in the turn");
        let far = run([0.0, 0.0, 0.32], false);
        assert!(far.pairs >= PIVOT_PAIRS && far.offset.is_none(), "32 cm behind the eyes is no avatar's root: {:?}", far.offset);
    }

    #[test]
    fn vrchat_s_scale_is_doubted_only_when_the_distances_keep_disagreeing() {
        // Each solve on a renewed window.
        fn step(c: &mut ScaleCheck, added: &mut u64, theirs: f32, se: f32) -> bool {
            *added += SCALE_RENEWED;
            c.check(1.063, 1.0 / theirs, se, *added)
        }
        let mut c = ScaleCheck::default();
        let mut added = 0u64;
        // Agreeing, then one wild solve: still VRChat's.
        assert!(!step(&mut c, &mut added, 1.060, 0.002));
        assert!(!step(&mut c, &mut added, 1.20, 0.002));
        assert!(!step(&mut c, &mut added, 1.065, 0.002));
        assert!(!c.doubted);
        // Off, but not beyond four of its own errors: not a strike.
        for _ in 0..4 {
            assert!(!step(&mut c, &mut added, 0.95, 0.03));
        }
        assert!(!c.doubted);
        // Three off in a row on renewed windows: the distances are followed, once.
        assert!(!step(&mut c, &mut added, 0.95, 0.002));
        assert!(!c.check(1.063, 1.0 / 0.95, 0.002, added + 1), "the same window again is not a second strike");
        assert!(!c.check(1.063, 1.0 / 0.95, 0.002, added + 2));
        assert!(!c.doubted);
        assert!(!step(&mut c, &mut added, 0.95, 0.002));
        assert!(step(&mut c, &mut added, 0.95, 0.002));
        assert!(c.doubted && c.changes == 1);
        // 3 % off is not agreeing once doubted (2 %): no flapping on a bias near 4 %.
        for _ in 0..4 {
            assert!(!step(&mut c, &mut added, 1.031, 0.002));
        }
        assert!(c.doubted);
        // Three agreeing within 2 %: VRChat's again.
        assert!(!step(&mut c, &mut added, 1.06, 0.002));
        assert!(!step(&mut c, &mut added, 1.06, 0.002));
        assert!(step(&mut c, &mut added, 1.06, 0.002));
        assert!(!c.doubted && c.changes == 2);
        // A new figure said while doubted: judged afresh, the change counted, the last comparison kept for the log.
        for _ in 0..3 {
            step(&mut c, &mut added, 0.9, 0.002);
        }
        assert!(c.doubted);
        c.restart();
        assert!(!c.doubted && c.changes == 4 && c.last.is_some());
    }

    #[test]
    fn the_range_scale_finds_k_without_any_turn() {
        let k = 0.94f32;
        let mut r = RangeScale::default();
        let a = [0.1f32, 1.6, -0.2];
        let b = [0.65f32, 1.62, -0.25];
        for i in 0..400 {
            let t = i as f32 * 0.02;
            // A lean of about 11 cm (root mean square about its middle): enough to pin k.
            let head = [0.1 + 0.12 * (1.3 * t).sin(), 1.6 + 0.04 * (0.7 * t).cos(), -0.2 + 0.08 * (0.9 * t).cos()];
            let (da, db) = (norm(sub(a, head)) / k, norm(sub(b, head)) / k);
            // The first places off by a few cm (read with a head of the wrong moment).
            r.add(t as f64, 1, head, da, db, add(a, [0.02, 0.0, 0.01]), add(b, [-0.03, 0.01, 0.02]));
        }
        let got = r.k.expect("solved");
        assert!((got - k).abs() < 0.01, "{got}");
    }

    #[test]
    fn a_head_that_moved_less_than_8_cm_in_every_drop_gives_no_scale() {
        // Batch 1206's live sandbox run: drops each with the head only turning (at most 6.5 cm) solved to a consistent wrong
        // scale, and VRChat's right figure was doubted. Several such drops do not add up to one that pins k.
        let k = 0.94f32;
        let mut r = RangeScale::default();
        for drop in 1..=3u32 {
            let (a, b) = ([0.1f32, 1.6, -0.55], [0.65f32, 1.62, -1.1]);
            for i in 0..300 {
                let t = i as f32 * 0.02;
                let head = [0.06 * (1.3 * t).sin(), 1.6 + 0.02 * (0.7 * t).cos(), 0.04 * (0.9 * t).cos()];
                let (da, db) = (norm(sub(a, head)) / k, norm(sub(b, head)) / k);
                r.add((drop as f32 * 10.0 + t) as f64, drop, head, da, db, a, b);
            }
        }
        assert_eq!(r.k, None);
        assert!(r.last.is_none(), "{:?}", r.last);
    }

    /// Batch 1227 round 6: a correction is shown no faster than its pace (what the eye would see as a jump), and what the pace
    /// held back never tips it over the jump threshold into being shown at once.
    #[test]
    fn a_capped_correction_keeps_its_pace_and_never_jumps() {
        let head = [0.3, 1.6, -0.2];
        let cap = CORRECTION_REST_RAD_S;
        let small = crate::motion::turn_about(head, 2f32.to_radians());
        let (free, paced) = (ease(&small, head, 0.011, EASE_MOVING_S), ease_capped(&small, head, 0.011, EASE_MOVING_S, cap));
        let step = |m: &M34| (heading_of(&small) - heading_of(m)).abs();
        assert!(step(&free) > 3.0 * cap * 0.011, "the free ease is faster than the pace");
        assert!((step(&paced) - cap * 0.011).abs() < 1e-5, "{} against {}", step(&paced), cap * 0.011);
        let over = crate::motion::turn_about(head, SNAP_RAD + 0.5 * CORRECTION_HELD_RAD);
        assert_eq!(ease(&over, head, 0.011, EASE_REST_S), IDENTITY, "the old ease shows it at once");
        let kept = ease_capped(&over, head, 0.011, EASE_REST_S, cap);
        assert!(kept != IDENTITY, "eased, not shown at once");
        assert!((heading_of(&over) - heading_of(&kept)).abs() <= heading_of(&over).abs() / EASE_REST_S * 0.011 + 1e-6, "at the rest's own pace");
        let far = crate::motion::turn_about(head, SNAP_RAD + 2.0 * CORRECTION_HELD_RAD);
        assert_eq!(ease_capped(&far, head, 0.011, EASE_REST_S, cap), IDENTITY, "a real jump is still shown at once");
    }

    /// Batch 1227 round 6: readings in a burst or after a gap (a stalled VRChat's) teach no delay; regular ones do.
    #[test]
    fn a_stall_s_readings_teach_no_delay() {
        let miss = |d: f32| Some(d - 0.02);
        let mut stalled = ShowDelay::default();
        for i in 0..400 {
            // Eight at once every 120 ms.
            stalled.add(0.12 * f64::from(i / 8) + 0.0001 * f64::from(i % 8), 3.0, miss);
        }
        assert_eq!((stalled.turned, stalled.learnt), (0.0, 0.0));
        let mut steady = ShowDelay::default();
        for i in 0..400 {
            steady.add(0.025 * f64::from(i), 3.0, miss);
        }
        assert!((steady.learnt - 0.02).abs() < 0.003, "{}", steady.learnt);
    }

    #[test]
    fn a_correction_eases_in_and_a_jump_is_shown_at_once() {
        let head = [0.0, 1.6, 0.0];
        let small = turn_and_move(head, 0.05, [0.02, 0.0, 0.0]);
        let mut e = small;
        for _ in 0..100 {
            e = ease(&e, head, 0.011, EASE_REST_S);
        }
        assert!(heading_of(&e).abs() < 0.01 && norm(sub(apply(&e, head), head)) < 0.004);
        let big = turn_and_move(head, 0.3, [0.0; 3]);
        assert_eq!(ease(&big, head, 0.011, EASE_REST_S), IDENTITY);
    }
}


/// Batch 1227 round 6 (the sandbox's film of turn 1219-1201): VRChat's picture shows a stick's turn some 50 to 70 ms after the
/// overlay applies it (10 to 15 degrees ahead at the start of every fast push, 2.5 on slow ones), and how long depends on its frame
/// rate. Learnt from the eyes anchor's readings taken while the world turns: each one scored against the estimate of its moment
/// less each candidate delay; the best (between candidates, the parabola through its neighbours) is how long the sticks' turns
/// are held back from what is shown ([`crate::motion::Locomotion::display`]) and the moment readings are compared at.
#[derive(Clone, Debug)]
pub struct ShowDelay {
    /// Each candidate's forgetting sum of squared yaw misses (radians², each clamped: one misread is one bounded vote).
    pub scores: [f64; SHOW_DELAYS],
    /// The world's turn seen in the readings scored (radians, forgetting the same).
    pub turned: f64,
    /// The delay learnt (seconds) and the one applied (changed only while nothing is held back: never a visible jump).
    pub learnt: f32,
    pub applied: f32,
    /// When the last reading came (the overlay's clock): one in a burst or after a gap is a stall's, its moment unknown.
    pub last_at: f64,
}

/// Readings closer than this (seconds) came in a burst, and farther apart than [`SHOW_DELAY_GAP_S`] after a stall: neither
/// is scored (VRChat at 11 frames a second or fewer is then never scored, and the old model is shown).
pub const SHOW_DELAY_BURST_S: f64 = 0.008;
pub const SHOW_DELAY_GAP_S: f64 = 0.09;

/// Candidates 0 to 40 ms: both filmed sandbox recordings learnt 14-15 ms; more is a stall's or a misread's, not VRChat's own.
pub const SHOW_DELAYS: usize = 5;
pub const SHOW_DELAY_STEP: f32 = 0.010;
/// A reading counts while the world turns at least this fast (radians a second): at rest every candidate is the same.
pub const SHOW_DELAY_RATE: f32 = 0.5;
/// Forgetting a reading (about 40 a second: ~2 s of turning readings weigh).
const SHOW_DELAY_KEEP: f64 = 0.985;
/// The most one reading's miss counts ((radians)²): another sign, a wrong anchor value, a stall's reading.
const SHOW_DELAY_MISS_MAX: f64 = 0.05 * 0.05;
/// Turning seen in readings before the delay is trusted (radians, forgetting included).
pub const SHOW_DELAY_TRUST: f64 = 1.0;

impl Default for ShowDelay {
    fn default() -> Self {
        Self { scores: [0.0; SHOW_DELAYS], turned: 0.0, learnt: 0.0, applied: 0.0, last_at: f64::NEG_INFINITY }
    }
}

impl ShowDelay {
    /// One reading's misses at each candidate delay (`miss(d)`: the yaw against the estimate at the reading's moment less `d`),
    /// taken while the world turned `rate` radians a second; `at`: when it came.
    pub fn add(&mut self, at: f64, rate: f32, miss: impl Fn(f32) -> Option<f32>) {
        let gap = at - std::mem::replace(&mut self.last_at, at);
        if rate < SHOW_DELAY_RATE || !(SHOW_DELAY_BURST_S..=SHOW_DELAY_GAP_S).contains(&gap) {
            return;
        }
        let mut m = [0.0f64; SHOW_DELAYS];
        for (j, v) in m.iter_mut().enumerate() {
            let Some(x) = miss(SHOW_DELAY_STEP * j as f32) else { return };
            *v = (f64::from(x) * f64::from(x)).min(SHOW_DELAY_MISS_MAX);
        }
        for (s, v) in self.scores.iter_mut().zip(m) {
            *s = SHOW_DELAY_KEEP * *s + v;
        }
        self.turned = SHOW_DELAY_KEEP * self.turned + f64::from(rate) * 0.025;
        if self.turned >= SHOW_DELAY_TRUST {
            let best = (0..SHOW_DELAYS).min_by(|a, b| self.scores[*a].total_cmp(&self.scores[*b])).unwrap_or(0);
            let shift = if best > 0 && best + 1 < SHOW_DELAYS {
                let (l, c, r) = (self.scores[best - 1], self.scores[best], self.scores[best + 1]);
                let den = l - 2.0 * c + r;
                if den > 1e-15 { (0.5 * (l - r) / den).clamp(-0.5, 0.5) } else { 0.0 }
            } else {
                0.0
            };
            self.learnt = SHOW_DELAY_STEP * (best as f32 + shift as f32);
        }
    }
}
