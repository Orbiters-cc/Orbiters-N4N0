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
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dof {
    pub xx: f32,
    pub bb: f32,
    pub xb: f32,
    pub b: f32,
    /// Readings in a row this far off ([`NIS_MOVED`]).
    pub strikes: u8,
}

/// A reading this many standard deviations off is either a bad one or the world moving by itself (a mover, a lift)...
const NIS_MOVED: f32 = 25.0;
/// ...told apart by this many in a row (about 60 ms of readings): one alone is left out; then the estimate's uncertainty is raised
/// to take the move. (Batch 1206: taking every single one as a move flagged 51 "movers" in the sandbox's head-only phases, and each
/// let one noisy reading through whole.)
pub const MOVER_STRIKES: u8 = 3;

impl Dof {
    /// A new drop: its reference is read with the estimate's error and the reading's own noise `r`.
    pub fn new_drop(&mut self, r: f32) {
        self.bb = self.xx + r;
        self.xb = -self.xx;
        self.b = 0.0;
    }

    pub fn grow(&mut self, q: f32) {
        self.xx += q.max(0.0);
    }

    /// A reading said `y` with noise of variance `r`: the estimate's error to remove now, and the reading's normalised square.
    pub fn update(&mut self, y: f32, r: f32) -> (f32, f32) {
        let res = y + self.b;
        let s = self.xx + self.bb + 2.0 * self.xb + r;
        if !(s > 0.0) || !res.is_finite() {
            return (0.0, 0.0);
        }
        let nis = res * res / s;
        if nis > NIS_MOVED {
            self.strikes = self.strikes.saturating_add(1);
            if self.strikes < MOVER_STRIKES {
                return (0.0, nis);
            }
            self.xx += res * res;
        } else {
            self.strikes = 0;
        }
        let s = self.xx + self.bb + 2.0 * self.xb + r;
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
        (x, nis)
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
    solved_at: f64,
    added: usize,
}

const RANGE_SAMPLES: usize = 900;
const RANGE_DROPS: usize = 3;
/// The head's spread about its middle that a solve needs (square metres), and how many still moments.
const RANGE_SPREAD: f32 = 0.03 * 0.03;
const RANGE_LEAST: usize = 60;
/// A solve whose distances miss by more than this (room metres, root mean square) is not taken.
const RANGE_RMS: f32 = 0.006;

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
        // The head's spread within each drop.
        let mut spread = 0.0;
        for d in &drops {
            let heads: Vec<V3> = self.samples.iter().filter(|s| s.0 == *d).map(|s| s.1).collect();
            let m = scale(heads.iter().fold([0.0; 3], |acc, h| add(acc, *h)), 1.0 / heads.len() as f32);
            spread += heads.iter().map(|h| geometry::dot(sub(*h, m), sub(*h, m))).sum::<f32>() / heads.len() as f32;
        }
        if spread < RANGE_SPREAD {
            return;
        }
        // Unknowns: k, then each drop's A and B.
        let m = 1 + 6 * drops.len();
        let mut x = vec![0.0f64; m];
        x[0] = self.k.unwrap_or(1.0) as f64;
        for (j, d) in drops.iter().enumerate() {
            let first = self.samples.iter().find(|s| s.0 == *d).expect("a sample of it");
            for c in 0..3 {
                x[1 + 6 * j + c] = first.4[c] as f64;
                x[4 + 6 * j + c] = first.5[c] as f64;
            }
        }
        let mut rms = f64::MAX;
        for _ in 0..8 {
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
            for (i, row) in ata.iter_mut().enumerate() {
                row[i] += 1e-6 + 1e-3 * row[i];
            }
            let Some(step) = solve_linear(ata, atb) else { return };
            for i in 0..m {
                x[i] += step[i];
            }
        }
        let k = x[0] as f32;
        self.rms = rms as f32;
        if k.is_finite() && (0.05..20.0).contains(&k) && self.rms < RANGE_RMS {
            self.k = Some(k);
        }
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
    pivot_room: Option<V3>,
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
}

impl Default for Fused {
    fn default() -> Self {
        Self { est: IDENTITY, shown: IDENTITY, eased: IDENTITY, line: VecDeque::new(), yaw: Dof::default(), pos: [Dof::default(); 3], reference: None, pivot_room: None, last_at: None, range: RangeScale::default(), updates: 0, references: 0, movers: 0, last_fix: (0.0, 0.0), most_fix: (0.0, 0.0) }
    }
}

/// Base growth of the estimate's uncertainty with nothing moving it (variance a second): what drifts slowly is still corrected
/// (and a world that moves by itself is caught by its readings' disagreement, `NIS_MOVED`). 1 mm and 1 mrad a root second:
/// at 2 mm his simulated looks about passed each reading's noise on at 32 mm a second.
const Q_REST_M: f32 = 0.001 * 0.001;
const Q_REST_RAD: f32 = 0.001 * 0.001;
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
    /// The estimate at `t`: between the turns around it.
    pub fn at(&self, t: f64) -> Option<M34> {
        pose_between(&self.line, t)
    }

    /// One turn: the estimate moved by `motion` (room space) now, with its process noise.
    pub fn turn(&mut self, now: f64, motion: &M34, head: V3, keep_s: f64) {
        self.est = compose(motion, &self.est);
        let pivot = self.pivot_room.map(|p| apply(motion, p));
        self.pivot_room = pivot;
        let q = motion_noise(motion, head, pivot);
        self.line.push_back((now, self.est, q));
        while self.line.front().is_some_and(|(t, _, _)| now - t > keep_s) {
            self.line.pop_front();
        }
    }

    /// The process noise from the last reading's moment to `t`.
    fn grow_to(&mut self, t: f64) {
        let from = self.last_at.unwrap_or(t);
        if t <= from {
            return;
        }
        let mut q = [0.0f32; 2];
        for (at, _, n) in self.line.iter() {
            if *at > from && *at <= t {
                q[0] += n[0];
                q[1] += n[1];
            }
        }
        let dt = (t - from) as f32;
        q[0] += Q_REST_M * dt;
        q[1] += Q_REST_RAD * dt;
        self.yaw.grow(q[1]);
        for d in self.pos.iter_mut() {
            d.grow(q[0]);
        }
        self.last_at = Some(t);
    }

    /// A reading of the moment `t`: the drop's two points placed in the room (`pa`, `pb`), read with scale `k` (room metres a
    /// world metre), and the variances of its yaw and of A's place. Returns the correction taken (radians, metres).
    pub fn reading(&mut self, t: f64, drop: u32, k: f32, pa: V3, pb: V3, r_yaw: f32, r_pos: f32) -> Option<(f32, f32)> {
        let est_t = self.at(t)?;
        self.grow_to(t);
        let fresh = match self.reference {
            Some((_, d, k0)) => d != drop || (k - k0).abs() > 0.01 * k0,
            None => true,
        };
        if fresh {
            let back = inverse(&est_t);
            // The pivot moved from the last drop's A to this one's: the estimate's yaw error is a move there.
            if let Some(old) = self.pivot_room {
                let d = sub(pa, old);
                let lever2 = d[0] * d[0] + d[2] * d[2];
                self.pos[0].xx += lever2 * self.yaw.xx;
                self.pos[2].xx += lever2 * self.yaw.xx;
            }
            self.reference = Some(([apply(&back, pa), apply(&back, pb)], drop, k));
            self.pivot_room = Some(pa);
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
        let (x_yaw, _) = self.yaw.update(y_yaw, r_yaw);
        let mut x_pos = [0.0f32; 3];
        for i in 0..3 {
            x_pos[i] = self.pos[i].update(y_pos[i], r_pos).0;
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
        self.est = compose(&self.est, &a_c);
        // Shown as it was this turn; eased in from here.
        self.eased = compose(&self.eased, &compose(&before, &inverse(&self.est)));
        self.pivot_room = self.pivot_room.map(|p| apply(&compose(&self.est, &inverse(&before)), p));
        let size = (x_yaw.abs(), norm(x_pos));
        self.last_fix = size;
        self.most_fix = (self.most_fix.0.max(size.0), self.most_fix.1.max(size.1));
        Some(size)
    }

    /// The shown estimate after this turn: what is left of corrections eased towards none.
    pub fn show(&mut self, head: V3, dt: f32, moving: bool) -> M34 {
        self.eased = ease(&self.eased, head, dt, if moving { EASE_MOVING_S } else { EASE_REST_S });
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
            let (x, _) = d.update(-0.02, 1e-4);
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
            let (x, _) = d.update(-err, 1e-6);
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
            let (x, _) = d.update(-err, 1e-6);
            err -= x;
        }
        assert!(err.abs() < 0.05, "left {err}");
    }

    /// One reading far off between good ones (a head of the wrong moment, a contact's glitch) moves nothing and is not a mover.
    #[test]
    fn one_wild_reading_is_left_out() {
        let mut d = Dof { xx: 1e-6, ..Dof::default() };
        d.new_drop(4e-6);
        for _ in 0..10 {
            d.update(0.0, 4e-6);
        }
        let (x, nis) = d.update(0.3, 4e-6);
        assert!(nis > NIS_MOVED);
        assert_eq!(x, 0.0);
        assert_eq!(d.strikes, 1);
        d.update(0.0, 4e-6);
        assert_eq!(d.strikes, 0);
    }

    #[test]
    fn the_range_scale_finds_k_without_any_turn() {
        let k = 0.94f32;
        let mut r = RangeScale::default();
        let a = [0.1f32, 1.6, -0.2];
        let b = [0.65f32, 1.62, -0.25];
        for i in 0..400 {
            let t = i as f32 * 0.02;
            let head = [0.1 + 0.08 * (1.3 * t).sin(), 1.6 + 0.03 * (0.7 * t).cos(), -0.2 + 0.06 * (0.9 * t).cos()];
            let (da, db) = (norm(sub(a, head)) / k, norm(sub(b, head)) / k);
            // The first places off by a few cm (read with a head of the wrong moment).
            r.add(t as f64, 1, head, da, db, add(a, [0.02, 0.0, 0.01]), add(b, [-0.03, 0.01, 0.02]));
        }
        let got = r.k.expect("solved");
        assert!((got - k).abs() < 0.01, "{got}");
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
