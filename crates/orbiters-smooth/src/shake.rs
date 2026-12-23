//! Two tracking systems lined up from shakes (batch 1235): a tracker and a controller in one hand, shaken for a second or two.
//!
//! The same equation as [`crate::calibrate`]'s, `A = T·B·X`, with less to go on, so everything known is used at once: where the
//! two are and how they are turned at every moment, that both systems know which way is down, that a tracker in the hand is a
//! hand's width from the controller, and, after a jump, about where the other space was. Every tracker shaken has its own `X` and
//! the same `T`, so each more makes `T` better. Least squares by Gauss and Newton, moments that do not fit weighing less;
//! textbook, nothing from another calibrator's code.
//!
//! How good it is comes out of the same sums: how far off places in the room may still be ([`Shook::room`]) says when to stop.

use crate::calibrate::{angle, between_within, conj, cross, exp, length, quantile, quat_mul, rotate, sub, turn, Pair, Rigid, Seen};

/// How well a moment is expected to fit: metres, radians.
const PLACE: f64 = 0.004;
const TURN: f64 = 0.015;
/// Both systems' idea of down, apart by about this.
const DOWN: f64 = 0.012;
/// A tracker sits this far from the controller in the same hand, about.
const REACH: f64 = 0.12;
/// Moments closer than this in time miss the same way, until it is measured: they count as one.
const ALONE: f64 = 0.08;
/// However quiet the readings are, they are never taken for better than this part of what is expected: what is the same in every
/// moment (a tracker that measures a little small, a system that leans) does not show in them.
const QUIET: f64 = 0.6;
/// A moment missing by more than this many times its noise weighs less.
const SOFT: f64 = 3.0;
/// A reading is laid between two of the other device no further apart: a shake goes its own way in a longer gap.
const GAP: f64 = 0.032;

/// About where the other space was, and how sure that is: radians about the vertical, metres where the hand is.
#[derive(Clone, Copy, Debug)]
pub struct Prior {
    pub space: Rigid,
    pub yaw: f64,
    pub place: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shook {
    pub space: Rigid,
    /// Where the first device sits on the second, for each tracker shaken.
    pub mounts: Vec<Rigid>,
    /// Nine moments in ten fit within this (metres).
    pub within: f64,
    /// Places in the room are off by about this at most (metres).
    pub room: f64,
}

/// The two devices at the same moments, `b` read as late as it is.
pub fn pairs(a: &[Seen], b: &[Seen], late: f64) -> Vec<Pair> {
    a.iter().filter_map(|s| Some(Pair { at: s.at, a: s.pose, b: between_within(b, s.at + late, GAP)? })).collect()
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

#[derive(Clone)]
struct State {
    space: Rigid,
    mounts: Vec<Rigid>,
}

/// How rough the readings of one shake are: metres and radians along each axis, how long they miss alike (seconds), and from how
/// many times that a moment weighs less.
#[derive(Clone, Copy, Debug)]
struct Noise {
    place: f64,
    turn: f64,
    alone: f64,
    soft: f64,
}

/// Before anything is known of them.
const EXPECTED: Noise = Noise { place: PLACE, turn: TURN, alone: ALONE, soft: f64::INFINITY };

impl Noise {
    /// Measured from what each moment misses at `space`. Rough readings that each miss their own way say as much together as few
    /// good ones; a tracker that gives in the hand misses alike for long, and says little however long it is shaken.
    fn of(pairs: &[Pair], space: &Rigid, mount: &Rigid) -> Self {
        let (off, turned): (Vec<_>, Vec<_>) = pairs.iter().map(|p| missed(p, space, mount)).unzip();
        // Two in three of the lengths of three equal noises are within 1.87 times one of them.
        let typical = |v: &[[f64; 3]], least: f64| (quantile(v.iter().map(|x| length(*x)).collect(), 0.68) / 1.87).max(least * QUIET);
        let (place, turn) = (typical(&off, PLACE), typical(&turned, TURN));
        let gap = seconds(pairs) / pairs.len().max(2) as f64;
        let quiet = (PLACE / place).max(TURN / turn) * QUIET;
        let alone = gap * alike(&off, gap).max(alike(&turned, gap)) + ALONE * quiet * quiet;
        Self { place, turn, alone, soft: SOFT }
    }
}

/// How many neighbouring misses say the same: one, where each is its own.
fn alike(v: &[[f64; 3]], gap: f64) -> f64 {
    let dot = |a: &[f64; 3], b: &[f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let all = v.iter().map(|x| dot(x, x)).sum::<f64>().max(1e-18);
    let most = ((0.25 / gap.max(1e-3)) as usize).min(v.len() / 3);
    1.0 + 2.0 * (1..=most).map(|k| v.iter().zip(&v[k..]).map(|(a, b)| dot(a, b)).sum::<f64>() / all).take_while(|r| *r > 0.05).sum::<f64>()
}

/// What a moment misses: metres, radians.
fn missed(p: &Pair, space: &Rigid, mount: &Rigid) -> ([f64; 3], [f64; 3]) {
    (sub(space.apply(p.b.apply(mount.t)), p.a.t), turn(p.a.q, quat_mul(quat_mul(space.q, p.b.q), mount.q)))
}

fn noises(groups: &[&[Pair]], s: &State) -> Vec<Noise> {
    groups.iter().zip(&s.mounts).map(|(g, m)| Noise::of(g, &s.space, m)).collect()
}

struct Sums {
    m: Vec<Vec<f64>>,
    y: Vec<f64>,
    cost: f64,
}

impl Sums {
    /// One line of the least squares: what it misses, by which unknowns, and how sure it is.
    fn add(&mut self, miss: f64, by: &[(usize, f64)], weight: f64) {
        for (r, a) in by {
            self.y[*r] -= weight * a * miss;
            for (c, b) in by {
                self.m[*r][*c] += weight * a * b;
            }
        }
    }
}

const AXES: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The sums at `s`. Unknowns: the space's turn and step (about where the hand is, `there`, so that the two hardly mix), then
/// each tracker's place and turn on the controller. `noise`: of each group; expected, where there is none.
fn sums(groups: &[&[Pair]], s: &State, prior: Option<&Prior>, there: [f64; 3], noise: &[Noise]) -> Sums {
    let n = 6 + 6 * groups.len();
    let mut out = Sums { m: vec![vec![0.0; n]; n], y: vec![0.0; n], cost: 0.0 };
    let here = s.space.apply(there);
    for (g, pairs) in groups.iter().enumerate() {
        let mount = &s.mounts[g];
        let at = 6 + 6 * g;
        let noise = noise.get(g).unwrap_or(&EXPECTED);
        let alone = effective(pairs, noise);
        for p in *pairs {
            let q = quat_mul(s.space.q, p.b.q);
            let is = s.space.apply(p.b.apply(mount.t));
            let (off, turned) = missed(p, &s.space, mount);
            let far = ((length(off) / noise.place).powi(2) + (length(turned) / noise.turn).powi(2)).sqrt();
            let weight = alone * if far > noise.soft { (noise.soft / far).powi(2) } else { 1.0 };
            out.cost += alone * if far > noise.soft { noise.soft.powi(2) * (1.0 + (far / noise.soft).powi(2).ln()) } else { far * far };
            let arm = sub(is, here);
            let whole = quat_mul(q, mount.q);
            for k in 0..3 {
                // A small turn w moves a place by w × arm.
                let spin = cross(arm, AXES[k]);
                let mut by = [(0, 0.0); 9];
                for j in 0..3 {
                    by[j] = (j, spin[j]);
                    by[3 + j] = (3 + j, f64::from(u8::from(j == k)));
                    by[6 + j] = (at + j, rotate(q, AXES[j])[k]);
                }
                out.add(off[k], &by, weight / (noise.place * noise.place));
                for j in 0..3 {
                    by[j] = (j, f64::from(u8::from(j == k)));
                    by[3 + j] = (at + 3 + j, rotate(whole, AXES[j])[k]);
                }
                out.add(turned[k], &by[..6], weight / (noise.turn * noise.turn));
            }
        }
        for k in 0..3 {
            out.add(mount.t[k], &[(at + k, 1.0)], 1.0 / (REACH * REACH));
        }
    }
    let up = rotate(s.space.q, AXES[1]);
    let was = prior.map_or(AXES[1], |p| rotate(p.space.q, AXES[1]));
    for k in [0, 2] {
        let spin = cross(up, AXES[k]);
        out.add(up[k] - was[k], &[(0, spin[0]), (1, spin[1]), (2, spin[2])], 1.0 / (DOWN * DOWN));
        out.cost += ((up[k] - was[k]) / DOWN).powi(2);
    }
    if let Some(p) = prior {
        let turned = turn(p.space.q, s.space.q)[1];
        out.add(turned, &[(1, 1.0)], 1.0 / (p.yaw * p.yaw));
        let step = sub(here, p.space.apply(there));
        out.cost += (turned / p.yaw).powi(2) + (length(step) / p.place).powi(2);
        for k in 0..3 {
            out.add(step[k], &[(3 + k, 1.0)], 1.0 / (p.place * p.place));
        }
    }
    out
}

/// How much one moment of `pairs` counts, as neighbours miss alike.
fn effective(pairs: &[Pair], noise: &Noise) -> f64 {
    if pairs.len() < 2 { 1.0 } else { (seconds(pairs) / noise.alone / pairs.len() as f64).min(1.0) }
}

fn seconds(pairs: &[Pair]) -> f64 {
    pairs.last().zip(pairs.first()).map_or(0.0, |(l, f)| l.at - f.at)
}

fn step(s: &State, there: [f64; 3], d: &[f64]) -> State {
    let three = |i: usize| [d[i], d[i + 1], d[i + 2]];
    let here = s.space.apply(there);
    let q = quat_mul(exp(three(0)), s.space.q);
    let to = rotate(q, there);
    let space = Rigid { q, t: std::array::from_fn(|k| here[k] + d[3 + k] - to[k]) };
    let mounts = s
        .mounts
        .iter()
        .enumerate()
        .map(|(g, m)| Rigid { q: quat_mul(m.q, exp(three(9 + 6 * g))), t: std::array::from_fn(|k| m.t[k] + d[6 + 6 * g + k]) })
        .collect();
    State { space, mounts }
}

fn improve(groups: &[&[Pair]], mut s: State, prior: Option<&Prior>, there: [f64; 3], turns: usize, noise: &[Noise]) -> Option<(State, f64)> {
    let mut now = sums(groups, &s, prior, there, noise);
    for _ in 0..turns {
        let mut d = [now.y.clone()];
        solve(&now.m, &mut d)?;
        let turned = length([d[0][0], d[0][1], d[0][2]]);
        // Far from it, the sums are of another place: part of the way.
        let part = (0.6 / turned.max(1e-9)).min(1.0);
        let next = step(&s, there, &d[0].iter().map(|x| x * part).collect::<Vec<_>>());
        let then = sums(groups, &next, prior, there, noise);
        let done = (now.cost - then.cost).abs() < 1e-7 * now.cost.max(1e-9);
        (s, now) = (next, then);
        if done {
            break;
        }
    }
    (s.space.finite() && s.mounts.iter().all(Rigid::finite) && now.cost.is_finite()).then_some((s, now.cost))
}

/// How the two sit on each other as orientations, for a space turned like this: any one moment says it, the sums do the rest.
fn begin(groups: &[&[Pair]], q: [f64; 4]) -> State {
    let mounts = groups
        .iter()
        .map(|g| {
            let p = &g[g.len() / 2];
            Rigid { q: quat_mul(conj(quat_mul(q, p.b.q)), p.a.q), t: [0.0; 3] }
        })
        .collect();
    let p = &groups[0][groups[0].len() / 2];
    let there = rotate(q, p.b.t);
    State { space: Rigid { q, t: sub(p.a.t, there) }, mounts }
}

fn middle(groups: &[&[Pair]]) -> [f64; 3] {
    let n = groups.iter().map(|g| g.len()).sum::<usize>() as f64;
    std::array::from_fn(|k| groups.iter().flat_map(|g| g.iter()).map(|p| p.b.t[k]).sum::<f64>() / n)
}

fn best(groups: &[&[Pair]], prior: Option<&Prior>) -> Option<(State, Vec<Noise>)> {
    if groups.is_empty() || groups.iter().any(|g| g.len() < 12) {
        return None;
    }
    let there = middle(groups);
    let start = match prior {
        Some(p) => begin(groups, p.space.q),
        // Which way the other space faces is not known: from eight ways, the one that fits.
        None => (0..8)
            .filter_map(|i| improve(groups, begin(groups, exp([0.0, f64::from(i) * std::f64::consts::FRAC_PI_4, 0.0])), None, there, 8, &[]))
            .min_by(|a, b| a.1.total_cmp(&b.1))?
            .0,
    };
    let (rough, _) = improve(groups, start, prior, there, 8, &[])?;
    let (near, _) = improve(groups, rough.clone(), prior, there, 8, &noises(groups, &rough))?;
    let noise = noises(groups, &near);
    Some((improve(groups, near, prior, there, 12, &noise)?.0, noise))
}

fn misses(groups: &[&[Pair]], s: &State) -> Vec<f64> {
    groups.iter().zip(&s.mounts).flat_map(|(g, m)| g.iter().map(move |p| length(sub(s.space.apply(p.b.apply(m.t)), p.a.t)))).collect()
}

/// The space from the shakes of one or more trackers; `None` where there is too little to say anything.
pub fn fit(groups: &[&[Pair]], prior: Option<&Prior>) -> Option<Shook> {
    let (s, noise) = best(groups, prior)?;
    let there = middle(groups);
    let within = quantile(misses(groups, &s), 0.9);
    // What the sums leave open, seen in the room around the hand: from the feet to over the head, a step away.
    let sums = sums(groups, &s, prior, there, &noise);
    let mut open: Vec<Vec<f64>> = (0..6).map(|i| (0..sums.y.len()).map(|k| f64::from(u8::from(i == k))).collect()).collect();
    solve(&sums.m, &mut open)?;
    let room = [[0.9, -1.1, 0.0], [-0.9, -1.1, 0.0], [0.0, -1.1, 0.9], [0.0, -1.1, -0.9], [0.0, 0.7, 0.0]]
        .into_iter()
        .map(|arm: [f64; 3]| {
            let mut all = 0.0;
            for k in 0..3 {
                let spin = cross(arm, AXES[k]);
                let by: [f64; 6] = std::array::from_fn(|i| if i < 3 { spin[i] } else { f64::from(u8::from(i - 3 == k)) });
                all += (0..6).map(|i| (0..6).map(|j| by[i] * open[i][j] * by[j]).sum::<f64>()).sum::<f64>();
            }
            all.max(0.0).sqrt()
        })
        .fold(0.0, f64::max);
    (room.is_finite() && within.is_finite()).then_some(Shook { space: s.space, mounts: s.mounts, within, room })
}

/// One shake with how late `b` is told to a part of a millisecond: at two metres a second, three milliseconds are six millimetres.
pub fn fit_late(a: &[Seen], b: &[Seen], late: f64, prior: Option<&Prior>) -> Option<(f64, Vec<Pair>, Shook)> {
    let first = pairs(a, b, late);
    let (s, noise) = best(&[&first], prior)?;
    // The misses of the same number of moments: a pairing that loses some is no better for it.
    let miss = |late: f64| -> f64 {
        let pairs = pairs(a, b, late);
        if pairs.len() * 10 < first.len() * 9 {
            return f64::INFINITY;
        }
        improve(&[&pairs], s.clone(), prior, middle(&[&pairs]), 4, &noise).map_or(f64::INFINITY, |(_, cost)| cost / (effective(&pairs, &noise[0]) * pairs.len() as f64))
    };
    let mut best = (late, miss(late));
    for step in [0.016, 0.008, 0.004, 0.002, 0.001, 0.0005] {
        for to in [best.0 - step, best.0 + step] {
            let m = miss(to);
            if m < best.1 {
                best = (to, m);
            }
        }
    }
    let pairs = pairs(a, b, best.0);
    let shook = fit(&[&pairs], prior)?;
    Some((best.0, pairs, shook))
}

/// Whether `new` lines the shakes up better than `old` does, by moments neither was made from: every other quarter of a second
/// says how the devices sit on each other, the rest is measured. Also how far off (metres) each is.
pub fn better(groups: &[&[Pair]], old: &Rigid, new: &Rigid) -> Option<(bool, f64, f64)> {
    let part = |odd: bool| -> Vec<Vec<Pair>> { groups.iter().map(|g| g.iter().filter(|p| ((p.at * 4.0).floor() as i64).rem_euclid(2) == i64::from(odd)).copied().collect()).collect() };
    let parts = [part(false), part(true)];
    let held = |space: &Rigid| -> Option<f64> {
        let prior = Prior { space: *space, yaw: 1e-6, place: 1e-6 };
        let mut missed = Vec::new();
        for i in 0..2 {
            let from: Vec<&[Pair]> = parts[i].iter().map(Vec::as_slice).collect();
            let to: Vec<&[Pair]> = parts[1 - i].iter().map(Vec::as_slice).collect();
            let (mut s, _) = best(&from, Some(&prior))?;
            s.space = *space;
            missed.extend(misses(&to, &s));
        }
        Some(quantile(missed, 0.68))
    };
    let (was, is) = (held(old)?, held(new)?);
    Some((is < was * 0.92, was, is))
}

/// How far two placements part in the room around `there`, a place of the other space.
pub fn apart(a: &Rigid, b: &Rigid, there: [f64; 3]) -> f64 {
    length(sub(a.apply(there), b.apply(there))) + angle(a.q, b.q)
}

#[cfg(test)]
#[path = "shake_tests.rs"]
pub(crate) mod tests;
