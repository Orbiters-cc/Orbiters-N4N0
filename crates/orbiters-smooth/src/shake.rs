//! Two tracking systems lined up from shakes (batches 1235 and 1237): a tracker and a controller in one hand, shaken for a few
//! seconds.
//!
//! The same equation as [`crate::calibrate`]'s, `A = T·B·X`, but a streamed headset tells `A` badly just when a hand is fast: each
//! reading comes some milliseconds early or late, the delay wanders, poses are predicted ahead past where the hand turns round,
//! and smoothed. At three metres a second ten milliseconds are three centimetres, and none of it says anything against `T`. So
//! that is what is fitted:
//!
//! - the delay as a line that bends slowly, and by how much more or less the headset's system swings out than the hand does;
//! - what is left of each reading's own lateness, unknown but the same for its place and its turn: such a reading weighs little
//!   along its own way and all across it, and all of it where the hand is slow;
//! - how rough the readings are, measured from this very shake, and moments that fit none of it weighing less.
//!
//! Beside it goes what is known: that both systems know which way is down, that a tracker in the hand is a hand's width from the
//! controller, and, after a jump, about where the other space was. Every tracker shaken has its own `X` and the same `T`, so each
//! more makes `T` better. Least squares by Gauss and Newton, variances by expectation and maximisation; textbook, nothing from
//! another calibrator's code.
//!
//! How good it is comes out of the same sums, and out of the shake's two halves, each asked alone ([`Shook::room`]).

use crate::calibrate::{add, angle, between_within, conj, cross, exp, length, quantile, quat_mul, rotate, scale, sub, turn, Rigid, Seen};

/// Both systems' idea of down, apart by about this (radians).
const DOWN: f64 = 0.008;
/// A tracker sits this far from the controller in the same hand, about.
const REACH: f64 = 0.12;
/// The tracker's readings are laid between two no further apart than this: a shake goes its own way in a longer gap.
const GAP: f64 = 0.045;
/// The speed of a moment is measured over this much to either side.
const STEP: f64 = 0.016;
/// The delay bends no more often than this (seconds), and by about this much from one bend to the next.
const BEND: f64 = 0.6;
const WANDERS: f64 = 0.003;
/// The delay is this far from where the turning speeds put it, at most about.
const LATE: f64 = 0.03;
/// How much further or less far a predicted or smoothed pose swings: seconds squared, times how hard the hand turns round.
const SWINGS: f64 = 4e-4;
/// Place and turn are told by filters of their own: apart by about this (seconds).
const APART: f64 = 0.004;
/// Moments one shake is measured from, at most.
const MOMENTS: usize = 420;
/// Degrees of freedom of what does not fit: a few moments far off weigh little.
const TAILS: f64 = 5.0;

/// About where the other space was, and how sure that is: radians about the vertical, metres where the hand is.
#[derive(Clone, Copy, Debug)]
pub struct Prior {
    pub space: Rigid,
    pub yaw: f64,
    pub place: f64,
}

/// What the two devices of one shake said, each in its own system.
#[derive(Clone, Debug, Default)]
pub struct Shake {
    a: Vec<Seen>,
    b: Vec<Seen>,
    /// About how late `b` is on `a`.
    late: f64,
}

impl Shake {
    /// A pose told again while the hand moved on is no reading: it is left out. Of the rest no more than are needed.
    pub fn new(a: &[Seen], b: &[Seen], late: f64) -> Self {
        let mut fresh: Vec<Seen> = Vec::with_capacity(a.len());
        for s in a {
            if fresh.last().is_none_or(|l| l.pose != s.pose && s.at - l.at > 1e-4) {
                fresh.push(*s);
            }
        }
        let every = fresh.len() as f64 / MOMENTS as f64;
        if every > 1.0 {
            fresh = (0..MOMENTS).map(|i| fresh[(i as f64 * every) as usize]).collect();
        }
        Self { a: fresh, b: b.to_vec(), late }
    }

    pub fn readings(&self) -> usize {
        self.a.len()
    }

    pub fn seconds(&self) -> f64 {
        self.a.last().zip(self.a.first()).map_or(0.0, |(l, f)| l.at - f.at)
    }

    /// How long both were seen: what the controller did while the tracker was silent is no part of the shake.
    pub fn seen(&self) -> f64 {
        let Some((first, last)) = self.a.first().zip(self.a.last()) else { return 0.0 };
        let (from, to) = (first.at + self.late, last.at + self.late);
        self.b.windows(2).filter(|w| w[1].at - w[0].at < GAP).map(|w| (w[1].at.min(to) - w[0].at.max(from)).max(0.0)).sum()
    }

    /// Its first or its second half.
    fn half(&self, second: bool) -> Self {
        let middle = self.a.len() / 2;
        Self { a: if second { self.a[middle..].to_vec() } else { self.a[..middle].to_vec() }, ..self.clone() }
    }

    fn thinned(&self, to: usize) -> Self {
        let every = self.a.len().div_ceil(to).max(1);
        Self { a: self.a.iter().step_by(every).copied().collect(), ..self.clone() }
    }
}

/// How rough one shake's readings are: metres and radians along each axis, seconds, seconds squared.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    pub place: f64,
    pub turn: f64,
    /// How far each reading's own lateness goes.
    pub late: f64,
    pub swing: f64,
    /// Neighbours this close in time miss alike and count as one.
    alone: f64,
}

/// Before anything is known of them: a streamed headset, shaken hard.
const EXPECTED: Noise = Noise { place: 0.006, turn: 0.03, late: 0.006, swing: 1.5e-4, alone: 0.05 };

/// How one shake went, as far as it is known: where the first device sits on the second, and how its readings came.
#[derive(Clone, Debug, PartialEq)]
struct Hold {
    mount: Rigid,
    /// How much further the headset's system swings, in place and turn.
    swing: [f64; 2],
    /// Its turns are later than its places by this.
    apart: f64,
    /// The delay at every [`BEND`] from the first reading on.
    late: Vec<f64>,
    noise: Noise,
}

/// Unknowns of a hold beside its delay's bends.
const OWN: usize = 9;

impl Hold {
    fn new(mount: Rigid, shake: &Shake) -> Self {
        Self { mount, swing: [0.0; 2], apart: 0.0, late: vec![shake.late; (shake.seconds() / BEND).ceil() as usize + 1], noise: EXPECTED }
    }
    /// Between which two bends of the delay `since` the first reading is, and how far on.
    fn bend(&self, since: f64) -> (usize, f64) {
        let x = (since / BEND).clamp(0.0, (self.late.len() - 1) as f64);
        let i = (x as usize).min(self.late.len().saturating_sub(2));
        (i, x - i as f64)
    }
    fn late(&self, since: f64) -> f64 {
        let (i, part) = self.bend(since);
        self.late[i] + part * (self.late.get(i + 1).unwrap_or(&self.late[i]) - self.late[i])
    }
}

type Six = [f64; 6];

fn six(a: [f64; 3], b: [f64; 3]) -> Six {
    [a[0], a[1], a[2], b[0], b[1], b[2]]
}
fn times(a: &Six, b: &Six) -> f64 {
    (0..6).map(|i| a[i] * b[i]).sum()
}

/// One reading against the tracker's at the same moment, as the state has them.
struct Moment {
    /// What it misses: place, then turn.
    miss: Six,
    /// How place and turn go there, and how hard they turn round.
    speed: Six,
    pull: Six,
    /// The controller where the state has it, and how the tracker and it are turned.
    is: [f64; 3],
    q: [f64; 4],
    whole: [f64; 4],
    bend: (usize, f64),
}

#[derive(Clone)]
struct State {
    space: Rigid,
    holds: Vec<Hold>,
}

fn moments(shake: &Shake, space: &Rigid, hold: &Hold) -> Vec<Moment> {
    let Some(first) = shake.a.first() else { return Vec::new() };
    shake
        .a
        .iter()
        .filter_map(|s| {
            let since = s.at - first.at;
            let at = s.at + hold.late(since);
            let [before, b, after] = [at - STEP, at, at + STEP].map(|t| between_within(&shake.b, t, GAP));
            let [before, b, after] = [before?, b?, after?].map(|p| space.then(&p));
            let [p, is, n] = [&before, &b, &after].map(|x| x.apply(hold.mount.t));
            let (to, on) = (turn(before.q, b.q), turn(b.q, after.q));
            let speed = six(scale(sub(n, p), 0.5 / STEP), scale(add(to, on), 0.5 / STEP));
            let pull = six(scale(sub(add(p, n), scale(is, 2.0)), 1.0 / (STEP * STEP)), scale(sub(on, to), 1.0 / (STEP * STEP)));
            let whole = quat_mul(b.q, hold.mount.q);
            let mut miss = six(sub(is, s.pose.t), turn(s.pose.q, whole));
            for k in 0..6 {
                miss[k] += hold.swing[k / 3] * pull[k] + if k > 2 { hold.apart * speed[k] } else { 0.0 };
            }
            Some(Moment { miss, speed, pull, is, q: b.q, whole, bend: hold.bend(since) })
        })
        .collect()
}

/// `m·x = y` for a symmetric positive matrix, for several `y`: Cholesky's square root. `None` where it says too little.
fn solve(m: &[Vec<f64>], ys: &mut [Vec<f64>]) -> Option<()> {
    let n = m.len();
    let mut l = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let s = m[i][j] - (0..j).map(|k| l[i][k] * l[j][k]).sum::<f64>();
            l[i][j] = if i != j {
                s / l[j][j]
            } else if s > 1e-9 {
                s.sqrt()
            } else {
                return None;
            };
        }
    }
    for y in ys {
        for i in 0..n {
            y[i] = (y[i] - (0..i).map(|k| l[i][k] * y[k]).sum::<f64>()) / l[i][i];
        }
        for i in (0..n).rev() {
            y[i] = (y[i] - (i + 1..n).map(|k| l[k][i] * y[k]).sum::<f64>()) / l[i][i];
        }
    }
    Some(())
}

impl Noise {
    /// How sure a moment is, each way: its own lateness and swing are taken out of what it says along them.
    fn sure(&self, m: &Moment) -> Sure {
        let by: Six = std::array::from_fn(|k| 1.0 / if k < 3 { self.place * self.place } else { self.turn * self.turn });
        let weigh = |v: &Six| -> Six { std::array::from_fn(|k| v[k] * by[k]) };
        let (u, w) = (weigh(&m.speed), weigh(&m.pull));
        let (uu, uw, ww) = (times(&m.speed, &u) + 1.0 / (self.late * self.late), times(&m.speed, &w), times(&m.pull, &w) + 1.0 / (self.swing * self.swing));
        let whole = 1.0 / (uu * ww - uw * uw);
        Sure { by, u, w, left: [ww * whole, -uw * whole, uu * whole] }
    }
}

/// The inverse of a moment's spread: `by` along each axis, less what its speed and pull leave open.
struct Sure {
    by: Six,
    u: Six,
    w: Six,
    /// How sure its own lateness and swing are then.
    left: [f64; 3],
}

impl Sure {
    /// The lateness and the swing a miss is best told by.
    fn own(&self, miss: &Six) -> [f64; 2] {
        let (u, w) = (times(&self.u, miss), times(&self.w, miss));
        [self.left[0] * u + self.left[1] * w, self.left[1] * u + self.left[2] * w]
    }
    fn weigh(&self, v: &Six) -> Six {
        let [late, swing] = self.own(v);
        std::array::from_fn(|k| self.by[k] * v[k] - late * self.u[k] - swing * self.w[k])
    }
}

impl Hold {
    /// How rough the readings are, from what they miss: the variances that make them likeliest, a few turns nearer.
    fn listen(&mut self, all: &[Moment], seconds: f64) {
        if all.len() < 12 {
            return;
        }
        for _ in 0..4 {
            let n = &self.noise;
            let (mut place, mut turned, mut late, mut swing) = (0.0, 0.0, 0.0, 0.0);
            for m in all {
                let sure = n.sure(m);
                let weight = (TAILS + 6.0) / (TAILS + times(&m.miss, &sure.weigh(&m.miss)));
                let [l, s] = sure.own(&m.miss);
                let left = sure.left;
                late += weight * l * l + left[0];
                swing += weight * s * s + left[2];
                for k in 0..6 {
                    let rest = m.miss[k] - l * m.speed[k] - s * m.pull[k];
                    let open = left[0] * m.speed[k].powi(2) + 2.0 * left[1] * m.speed[k] * m.pull[k] + left[2] * m.pull[k].powi(2);
                    *(if k < 3 { &mut place } else { &mut turned }) += weight * rest * rest + open;
                }
            }
            let count = all.len() as f64;
            let root = |sum: f64, of: f64, least: f64, most: f64| (sum / of).sqrt().clamp(least, most);
            self.noise = Noise {
                place: root(place, 3.0 * count, 0.001, 0.1),
                turn: root(turned, 3.0 * count, 0.003, 0.6),
                late: root(late, count, 0.0005, 0.04),
                swing: root(swing, count, 1e-5, 1e-3),
                alone: n.alone,
            };
        }
        // How long neighbours miss alike: a tracker that gives in the hand says little however often it is asked.
        let n = self.noise;
        let rest: Vec<Six> = all
            .iter()
            .map(|m| {
                let [l, s] = n.sure(m).own(&m.miss);
                let far: Six = std::array::from_fn(|k| (m.miss[k] - l * m.speed[k] - s * m.pull[k]) / if k < 3 { n.place } else { n.turn });
                let long = times(&far, &far).sqrt().max(1e-9);
                far.map(|x| x * (4.0 / long).min(1.0))
            })
            .collect();
        let gap = seconds / count_of(all);
        let most = ((0.25 / gap.max(1e-3)) as usize).min(rest.len() / 3);
        let alike = [0, 3].map(|i| {
            let of = |a: &Six, b: &Six| (i..i + 3).map(|k| a[k] * b[k]).sum::<f64>();
            let whole = rest.iter().map(|x| of(x, x)).sum::<f64>().max(1e-18);
            1.0 + 2.0 * (1..=most).map(|k| rest.iter().zip(&rest[k..]).map(|(a, b)| of(a, b)).sum::<f64>() / whole).take_while(|r| *r > 0.05).sum::<f64>()
        });
        let alike = alike[0].max(alike[1]);
        // What is the same in every moment (a tracker that measures a little small, a system that leans) does not show in them:
        // however quiet they are, they are not taken for better than a few millimetres.
        let quiet = (0.0024 / n.place).max(0.009 / n.turn).min(3.0);
        self.noise.alone = 1.3 * gap * alike + 0.08 * quiet * quiet;
    }
}

fn count_of(all: &[Moment]) -> f64 {
    all.len().max(2) as f64
}

struct Sums {
    m: Vec<Vec<f64>>,
    y: Vec<f64>,
    cost: f64,
}

impl Sums {
    /// One line of the least squares: what it misses, by which unknowns, and how sure it is.
    fn add(&mut self, miss: f64, by: &[(usize, f64)], weight: f64) {
        self.cost += weight * miss * miss;
        for (r, a) in by {
            self.y[*r] -= weight * a * miss;
            for (c, b) in by {
                self.m[*r][*c] += weight * a * b;
            }
        }
    }
}

const AXES: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The sums at `s`. Unknowns: the space's turn and step (about where the hand is, `there`, so that the two hardly mix), then those
/// of each hold.
fn sums(shakes: &[Shake], s: &State, prior: Option<&Prior>, there: [f64; 3]) -> Sums {
    let n = 6 + s.holds.iter().map(|h| OWN + h.late.len()).sum::<usize>();
    let mut out = Sums { m: vec![vec![0.0; n]; n], y: vec![0.0; n], cost: 0.0 };
    let here = s.space.apply(there);
    let mut own = 6;
    for (shake, hold) in shakes.iter().zip(&s.holds) {
        let all = moments(shake, &s.space, hold);
        let alone = (shake.seconds() / hold.noise.alone / count_of(&all)).min(1.0);
        for m in &all {
            let sure = hold.noise.sure(m);
            let miss = sure.weigh(&m.miss);
            let far = times(&m.miss, &miss);
            let weight = alone * (TAILS + 6.0) / (TAILS + far);
            out.cost += alone * (TAILS + 6.0) * (far / TAILS).ln_1p();
            let arm = sub(m.is, here);
            let mut by = [(0usize, [0.0; 6]); 17];
            let still = [0.0; 3];
            for j in 0..3 {
                by[j] = (j, six(cross(AXES[j], arm), AXES[j]));
                by[3 + j] = (3 + j, six(AXES[j], still));
                by[6 + j] = (own + j, six(rotate(m.q, AXES[j]), still));
                by[9 + j] = (own + 3 + j, six(still, rotate(m.whole, AXES[j])));
            }
            let halves = |v: &Six| ([v[0], v[1], v[2]], [v[3], v[4], v[5]]);
            by[12] = (own + 6, six(halves(&m.pull).0, still));
            by[13] = (own + 7, six(still, halves(&m.pull).1));
            by[14] = (own + 8, six(still, halves(&m.speed).1));
            let (i, part) = m.bend;
            by[15] = (own + OWN + i, m.speed.map(|x| x * (1.0 - part)));
            by[16] = (own + OWN + (i + 1).min(hold.late.len() - 1), m.speed.map(|x| x * part));
            for (r, a) in &by {
                out.y[*r] -= weight * times(a, &miss);
                let a = sure.weigh(a);
                for (c, b) in &by {
                    out.m[*r][*c] += weight * times(&a, b);
                }
            }
        }
        let tight = |x: f64| 1.0 / (x * x);
        for k in 0..3 {
            out.add(hold.mount.t[k], &[(own + k, 1.0)], tight(REACH));
        }
        out.add(hold.swing[0], &[(own + 6, 1.0)], tight(SWINGS));
        out.add(hold.swing[1], &[(own + 7, 1.0)], tight(SWINGS));
        out.add(hold.apart, &[(own + 8, 1.0)], tight(APART));
        for (i, late) in hold.late.iter().enumerate() {
            out.add(late - shake.late, &[(own + OWN + i, 1.0)], tight(LATE));
            if i > 0 {
                out.add(late - hold.late[i - 1], &[(own + OWN + i, 1.0), (own + OWN + i - 1, -1.0)], tight(WANDERS));
            }
        }
        own += OWN + hold.late.len();
    }
    let up = rotate(s.space.q, AXES[1]);
    let was = prior.map_or(AXES[1], |p| rotate(p.space.q, AXES[1]));
    for k in [0, 2] {
        let spin = cross(up, AXES[k]);
        out.add(up[k] - was[k], &[(0, spin[0]), (1, spin[1]), (2, spin[2])], 1.0 / (DOWN * DOWN));
    }
    if let Some(p) = prior {
        out.add(turn(p.space.q, s.space.q)[1], &[(1, 1.0)], 1.0 / (p.yaw * p.yaw));
        let step = sub(here, p.space.apply(there));
        for k in 0..3 {
            out.add(step[k], &[(3 + k, 1.0)], 1.0 / (p.place * p.place));
        }
    }
    out
}

fn step(s: &State, there: [f64; 3], d: &[f64], part: f64) -> State {
    let three = |i: usize| [d[i] * part, d[i + 1] * part, d[i + 2] * part];
    let here = s.space.apply(there);
    let q = quat_mul(exp(three(0)), s.space.q);
    let to = rotate(q, there);
    let space = Rigid { q, t: sub(add(here, three(3)), to) };
    let mut own = 6;
    let holds = s
        .holds
        .iter()
        .map(|h| {
            let i = own;
            own += OWN + h.late.len();
            Hold {
                mount: Rigid { q: quat_mul(h.mount.q, exp(three(i + 3))), t: add(h.mount.t, three(i)) },
                swing: [h.swing[0] + d[i + 6] * part, h.swing[1] + d[i + 7] * part],
                apart: h.apart + d[i + 8] * part,
                // The speeds hold for some milliseconds around: no further at once.
                late: h.late.iter().enumerate().map(|(k, l)| l + (d[i + OWN + k] * part).clamp(-0.015, 0.015)).collect(),
                noise: h.noise,
            }
        })
        .collect();
    State { space, holds }
}

fn improve(shakes: &[Shake], mut s: State, prior: Option<&Prior>, there: [f64; 3], turns: usize) -> Option<(State, Sums)> {
    let mut now = sums(shakes, &s, prior, there);
    for _ in 0..turns {
        let mut d = [now.y.clone()];
        solve(&now.m, &mut d)?;
        // Far from it, the sums are of another place: part of the way.
        let mut part = (0.6 / length([d[0][0], d[0][1], d[0][2]]).max(1e-9)).min(1.0);
        let mut done = true;
        for _ in 0..4 {
            let next = step(&s, there, &d[0], part);
            let then = sums(shakes, &next, prior, there);
            if then.cost < now.cost {
                done = now.cost - then.cost < 1e-4 * now.cost.max(1.0);
                (s, now) = (next, then);
                break;
            }
            part *= 0.35;
        }
        if done {
            break;
        }
    }
    (s.space.finite() && s.holds.iter().all(|h| h.mount.finite()) && now.cost.is_finite()).then_some((s, now))
}

/// How the two sit on each other as orientations, for a space turned like this: any one moment says it, the sums do the rest.
fn begin(shakes: &[Shake], q: [f64; 4]) -> Option<State> {
    let middle = |s: &Shake| {
        let i = s.a.len() / 2;
        (i..s.a.len()).chain(0..i).find_map(|i| Some((s.a[i].pose, between_within(&s.b, s.a[i].at + s.late, GAP)?)))
    };
    let holds = shakes.iter().map(|s| middle(s).map(|(a, b)| Hold::new(Rigid { q: quat_mul(conj(quat_mul(q, b.q)), a.q), t: [0.0; 3] }, s))).collect::<Option<Vec<_>>>()?;
    let (a, b) = middle(&shakes[0])?;
    Some(State { space: Rigid { q, t: sub(a.t, rotate(q, b.t)) }, holds })
}

/// Where the hand was, in the other space.
fn hand(shakes: &[Shake]) -> [f64; 3] {
    let all: Vec<[f64; 3]> = shakes.iter().flat_map(|s| s.b.iter().filter(|b| s.a.first().is_some_and(|f| b.at >= f.at)).map(|b| b.pose.t)).collect();
    std::array::from_fn(|k| all.iter().map(|t| t[k]).sum::<f64>() / all.len().max(1) as f64)
}

fn settle(shakes: &[Shake], start: Option<&State>, prior: Option<&Prior>, there: [f64; 3]) -> Option<(State, Sums)> {
    if shakes.is_empty() || shakes.iter().any(|s| s.a.len() < 20 || s.b.len() < 20 || s.seconds() < 0.3) {
        return None;
    }
    let mut s = match (start, prior) {
        (Some(s), _) => s.clone(),
        (None, Some(p)) => begin(shakes, p.space.q)?,
        (None, None) => {
            // Which way the other space faces is not known: from eight ways, the one that fits.
            let few: Vec<Shake> = shakes.iter().map(|s| s.thinned(80)).collect();
            (0..8)
                .filter_map(|i| improve(&few, begin(shakes, exp([0.0, f64::from(i) * std::f64::consts::FRAC_PI_4, 0.0]))?, None, there, 6))
                .min_by(|a, b| a.1.cost.total_cmp(&b.1.cost))?
                .0
        }
    };
    let mut out = None;
    for turns in [6, 4, 4] {
        let (next, _) = improve(shakes, s, prior, there, turns)?;
        s = next;
        for (shake, hold) in shakes.iter().zip(&mut s.holds) {
            let all = moments(shake, &s.space, hold);
            if all.len() < 20 {
                return None;
            }
            hold.listen(&all, shake.seconds());
        }
        let sums = sums(shakes, &s, prior, there);
        out = Some((s.clone(), sums));
    }
    out
}

/// Places around the hand, from the feet to over the head, a step away: how far off a space is is said there.
const AROUND: [[f64; 3]; 5] = [[0.9, -1.1, 0.0], [-0.9, -1.1, 0.0], [0.0, -1.1, 0.9], [0.0, -1.1, -0.9], [0.0, 0.7, 0.0]];

/// What the sums leave open around the hand (metres).
fn open(sums: &Sums) -> Option<f64> {
    let mut open: Vec<Vec<f64>> = (0..6).map(|i| (0..sums.y.len()).map(|k| f64::from(u8::from(i == k))).collect()).collect();
    solve(&sums.m, &mut open)?;
    let at = |arm: [f64; 3]| -> f64 {
        (0..3)
            .map(|k| {
                let spin = cross(arm, AXES[k]);
                let by: Six = std::array::from_fn(|i| if i < 3 { spin[i] } else { f64::from(u8::from(i - 3 == k)) });
                (0..6).map(|i| (0..6).map(|j| by[i] * open[i][j] * by[j]).sum::<f64>()).sum::<f64>()
            })
            .sum::<f64>()
            .max(0.0)
            .sqrt()
    };
    Some(AROUND.into_iter().map(at).fold(0.0, f64::max)).filter(|x| x.is_finite())
}

/// How far two spaces part around the hand (metres).
pub(crate) fn part(a: &Rigid, b: &Rigid, there: [f64; 3]) -> f64 {
    let here = a.apply(there);
    AROUND.into_iter().map(|arm| length(sub(b.apply(a.inverse().apply(add(here, arm))), add(here, arm)))).fold(0.0, f64::max)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shook {
    pub space: Rigid,
    /// Where the first device sits on the second, for each tracker shaken.
    pub mounts: Vec<Rigid>,
    /// Places in the room are off by about this (metres).
    pub room: f64,
    /// How far the spaces that each half of the shake says part (metres), of one shake.
    pub halves: Option<f64>,
    /// How far, and by how much of a turn, the tracker sits elsewhere in the second half.
    pub slid: (f64, f64),
    /// How rough each shake's readings are.
    pub noise: Vec<Noise>,
    /// What the raw poses miss where the hand is slow and where it is fast (metres), of the last shake.
    pub slow: f64,
    pub fast: f64,
    /// The delay, and how far it wandered (seconds), of the last shake.
    pub late: f64,
    pub wandered: f64,
    state: Vec<Hold>,
}

/// The space from the shakes of one or more trackers; `None` where there is too little to say anything. `near`: what was made of
/// them before, to go on from.
pub fn fit(shakes: &[Shake], prior: Option<&Prior>, near: Option<&Shook>) -> Option<Shook> {
    let there = hand(shakes);
    let near = near.filter(|n| n.state.len() == shakes.len()).map(|n| {
        let holds = shakes.iter().zip(&n.state).map(|(s, h)| {
            let mut late = h.late.clone();
            // It went on since: the delay goes on as it last was.
            late.resize((s.seconds() / BEND).ceil() as usize + 1, *h.late.last().unwrap_or(&s.late));
            Hold { late, ..h.clone() }
        });
        State { space: n.space, holds: holds.collect() }
    });
    let (s, now) = settle(shakes, near.as_ref(), prior, there)?;
    let mut room = open(&now)?;
    let (mut halves, mut slid) = (None, (0.0, 0.0));
    if let [shake] = shakes {
        // Each half alone, from the same start.
        let ask = |second: bool| {
            let half = [shake.half(second)];
            let mut hold = s.holds[0].clone();
            let (n, bends) = (hold.late.len(), (half[0].seconds() / BEND).ceil() as usize + 1);
            hold.late = if second { hold.late[n.saturating_sub(bends)..].to_vec() } else { hold.late[..bends.min(n)].to_vec() };
            improve(&half, State { space: s.space, holds: vec![hold] }, prior, there, 5)
        };
        if let (Some((x, _)), Some((y, _))) = (ask(false), ask(true)) {
            let apart = part(&x.space, &y.space, there);
            let (m, n) = (&x.holds[0].mount, &y.holds[0].mount);
            slid = (length(sub(m.t, n.t)), angle(m.q, n.q));
            halves = Some(apart);
            // Two that each know half as much part by twice what both know together.
            room = room.max(apart * 0.5);
        }
    }
    let (shake, hold) = shakes.last().zip(s.holds.last())?;
    let mut raw: Vec<(f64, f64)> = moments(shake, &s.space, hold).iter().map(|m| (length([m.speed[0], m.speed[1], m.speed[2]]), length([m.miss[0], m.miss[1], m.miss[2]]))).collect();
    raw.sort_by(|a, b| a.0.total_cmp(&b.0));
    let third = raw.len() / 3;
    let typical = |r: &[(f64, f64)]| quantile(r.iter().map(|x| x.1).collect(), 0.68);
    let (least, most) = hold.late.iter().fold((f64::MAX, f64::MIN), |(l, m), x| (l.min(*x), m.max(*x)));
    Some(Shook {
        space: s.space,
        mounts: s.holds.iter().map(|h| h.mount).collect(),
        room,
        halves,
        slid,
        noise: s.holds.iter().map(|h| h.noise).collect(),
        slow: typical(&raw[..third]),
        fast: typical(&raw[raw.len() - third..]),
        late: hold.late.iter().sum::<f64>() / hold.late.len() as f64,
        wandered: most - least,
        state: s.holds,
    })
}

impl Shook {
    /// What a person is told: nine rooms in ten are right within about this (metres).
    pub fn within(&self) -> f64 {
        self.room * 1.6
    }

    /// How far the two spaces part in the room (metres).
    pub fn parts(&self, other: &Self) -> f64 {
        // The hand's place there is not known any more: where a hand usually is.
        part(&self.space, &other.space, self.space.inverse().apply([0.0, 1.2, 0.0]))
    }

    /// This and what one more tracker said, to go on from.
    pub fn with(&self, other: &Self) -> Self {
        let mut both = self.clone();
        both.mounts.extend(&other.mounts);
        both.noise.extend(&other.noise);
        both.state.extend(other.state.iter().cloned());
        both
    }
}

/// Whether what the shakes say speaks against `old`, by more than chance and what every shake misses: else `old` was right.
pub fn better(shakes: &[Shake], old: &Rigid, new: &Shook) -> Option<bool> {
    let there = hand(shakes);
    let cost = |space: &Rigid| {
        let prior = Prior { space: *space, yaw: 1e-5, place: 1e-5 };
        // How the tracker sits is asked anew for it.
        improve(shakes, State { space: *space, holds: new.state.clone() }, Some(&prior), there, 8).map(|(s, _)| sums(shakes, &State { space: *space, ..s }, None, there).cost)
    };
    let (was, is) = (cost(old)?, cost(&new.space)?);
    Some(was - is > 14.0)
}

/// How far two placements part in the room around `there`, a place of the other space.
pub fn apart(a: &Rigid, b: &Rigid, there: [f64; 3]) -> f64 {
    length(sub(a.apply(there), b.apply(there))) + angle(a.q, b.q)
}

#[cfg(test)]
#[path = "shake_tests.rs"]
pub(crate) mod tests;
