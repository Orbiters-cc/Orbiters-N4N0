//! Lining two tracking systems up (batch 1233): where one system's space lies in the other's, from two devices held or fixed
//! together, one of each.
//!
//! With `A` the pose of the device of the headset's system, `B` the other's, both at the same moment, there is one placement `T`
//! of the other space and one placement `X` of the first device on the second with `A = T·B·X` at every moment: the classic
//! hand-eye problem. Its rotation comes first: how the pair turned between two moments has the same angle in both spaces, about
//! axes that `T`'s rotation maps onto each other, so the rotation is the one that best maps many such axes (Horn's quaternion
//! form of the absolute orientation problem). The translations are then linear: `R·R_B·x + t = p_A − R·p_B` in the least-squares
//! sense, moments that do not fit weighing less (Huber). Written from those textbook results; nothing here comes from another
//! calibrator's code.
//!
//! No clock is shared between the systems: the delay between them is found first, by laying the two devices' turning speeds over
//! each other, which is also how the pair in the hand is told from every other pair ([`held_together`]).

/// A placement: a unit quaternion (w, x, y, z), then a translation in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rigid {
    pub q: [f64; 4],
    pub t: [f64; 3],
}

impl Default for Rigid {
    fn default() -> Self {
        Self::IDENTITY
    }
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub(crate) fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub(crate) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

pub fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}
pub(crate) fn conj(q: [f64; 4]) -> [f64; 4] {
    [q[0], -q[1], -q[2], -q[3]]
}
pub(crate) fn unit(q: [f64; 4]) -> [f64; 4] {
    let n = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    if n > 1e-12 { q.map(|x| x / n) } else { [1.0, 0.0, 0.0, 0.0] }
}
pub fn rotate(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let u = [q[1], q[2], q[3]];
    let t = scale(cross(u, v), 2.0);
    add(add(v, scale(t, q[0])), cross(u, t))
}
/// The turn as an axis times its angle (0 to π).
pub(crate) fn log(q: [f64; 4]) -> [f64; 3] {
    let q = if q[0] < 0.0 { q.map(|x| -x) } else { q };
    let v = [q[1], q[2], q[3]];
    let s = length(v);
    if s < 1e-12 { scale(v, 2.0) } else { scale(v, 2.0 * s.atan2(q[0]) / s) }
}
pub fn exp(v: [f64; 3]) -> [f64; 4] {
    let a = length(v);
    if a < 1e-12 {
        return [1.0, 0.0, 0.0, 0.0];
    }
    let s = (a * 0.5).sin() / a;
    [(a * 0.5).cos(), v[0] * s, v[1] * s, v[2] * s]
}
/// The turn that takes `from` to `to`, about the room's axes.
pub fn turn(from: [f64; 4], to: [f64; 4]) -> [f64; 3] {
    log(quat_mul(to, conj(from)))
}
/// The angle between two orientations, in radians.
pub fn angle(a: [f64; 4], b: [f64; 4]) -> f64 {
    length(log(quat_mul(conj(a), b)))
}

impl Rigid {
    pub const IDENTITY: Self = Self { q: [1.0, 0.0, 0.0, 0.0], t: [0.0; 3] };

    pub fn then(&self, other: &Self) -> Self {
        Self { q: unit(quat_mul(self.q, other.q)), t: add(self.t, rotate(self.q, other.t)) }
    }
    pub fn inverse(&self) -> Self {
        let q = conj(self.q);
        Self { q, t: scale(rotate(q, self.t), -1.0) }
    }
    pub fn apply(&self, p: [f64; 3]) -> [f64; 3] {
        add(self.t, rotate(self.q, p))
    }
    pub fn finite(&self) -> bool {
        self.q.iter().chain(&self.t).all(|x| x.is_finite()) && (self.q.iter().map(|x| x * x).sum::<f64>() - 1.0).abs() < 1e-3
    }
    /// Part of the way to `other`, what is at `about` going there straight: between two spaces far apart everything else swings around it.
    pub fn toward_about(&self, other: &Self, about: [f64; 3], part: f64) -> Self {
        let (from, to, q) = (self.apply(about), other.apply(about), self.toward(other, part).q);
        Self { q, t: sub(add(from, scale(sub(to, from), part)), rotate(q, about)) }
    }
    /// Part of the way to `other`.
    pub fn toward(&self, other: &Self, part: f64) -> Self {
        let turn = log(quat_mul(other.q, conj(self.q)));
        Self { q: unit(quat_mul(exp(scale(turn, part)), self.q)), t: add(self.t, scale(sub(other.t, self.t), part)) }
    }
}

/// The largest eigenvalue's vector and all eigenvalues (largest first) of a symmetric matrix: Jacobi's turns.
fn eigen<const N: usize>(mut m: [[f64; N]; N]) -> ([f64; N], [f64; N]) {
    let mut v = [[0.0; N]; N];
    (0..N).for_each(|i| v[i][i] = 1.0);
    for _ in 0..60 {
        let off: f64 = (0..N).flat_map(|i| (0..N).filter(move |j| *j != i).map(move |j| (i, j))).map(|(i, j)| m[i][j] * m[i][j]).sum();
        if off < 1e-24 {
            break;
        }
        for p in 0..N {
            for q in p + 1..N {
                if m[p][q].abs() < 1e-300 {
                    continue;
                }
                let theta = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let t = if theta == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..N {
                    let (a, b) = (m[k][p], m[k][q]);
                    m[k][p] = c * a - s * b;
                    m[k][q] = s * a + c * b;
                }
                for k in 0..N {
                    let (a, b) = (m[p][k], m[q][k]);
                    m[p][k] = c * a - s * b;
                    m[q][k] = s * a + c * b;
                }
                for row in v.iter_mut() {
                    let (a, b) = (row[p], row[q]);
                    row[p] = c * a - s * b;
                    row[q] = s * a + c * b;
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..N).collect();
    order.sort_by(|a, b| m[*b][*b].total_cmp(&m[*a][*a]));
    (std::array::from_fn(|i| v[i][order[0]]), std::array::from_fn(|i| m[order[i]][order[i]]))
}

/// `m·x = y`, by elimination; `None` where `m` says too little.
fn solve6(mut m: [[f64; 6]; 6], mut y: [f64; 6]) -> Option<[f64; 6]> {
    for i in 0..6 {
        let best = (i..6).max_by(|a, b| m[*a][i].abs().total_cmp(&m[*b][i].abs()))?;
        if m[best][i].abs() < 1e-9 {
            return None;
        }
        m.swap(i, best);
        y.swap(i, best);
        for r in i + 1..6 {
            let f = m[r][i] / m[i][i];
            for c in i..6 {
                m[r][c] -= f * m[i][c];
            }
            y[r] -= f * y[i];
        }
    }
    for i in (0..6).rev() {
        y[i] = (y[i] - (i + 1..6).map(|c| m[i][c] * y[c]).sum::<f64>()) / m[i][i];
    }
    Some(y)
}

/// A device's pose at a moment (seconds, on this computer's clock).
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub at: f64,
    pub pose: Rigid,
}

/// Both devices of the pair at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Pair {
    pub at: f64,
    pub a: Rigid,
    pub b: Rigid,
}

/// The pose at `at` between two readings, `None` outside them or across a gap.
fn between(track: &[Seen], at: f64) -> Option<Rigid> {
    between_within(track, at, 0.1)
}

/// [`between`], across no gap of `most` seconds or longer.
pub(crate) fn between_within(track: &[Seen], at: f64, most: f64) -> Option<Rigid> {
    let i = track.partition_point(|s| s.at < at);
    let (before, after) = (track.get(i.checked_sub(1)?)?, track.get(i)?);
    let gap = after.at - before.at;
    (gap < most).then(|| before.pose.toward(&after.pose, if gap > 1e-9 { (at - before.at) / gap } else { 0.0 }))
}

/// Turning speeds, a hundred a second from `from` on, 0 where they are not known.
fn speeds(track: &[Seen], from: f64, count: usize) -> Vec<Option<f64>> {
    // Wide enough that a stream that comes in steps still turns evenly.
    const HALF: f64 = 0.08;
    (0..count)
        .map(|i| {
            let at = from + i as f64 * 0.01;
            Some(angle(between(track, at - HALF)?.q, between(track, at + HALF)?.q) / (2.0 * HALF))
        })
        .collect()
}

/// How alike two devices turn over their common time (1: together), and how late `b` is on `a` (seconds); `None` where they
/// hardly turned, or were not both seen for long enough.
pub fn held_together(a: &[Seen], b: &[Seen]) -> Option<(f64, f64)> {
    alike(a, b, 150)
}

/// [`held_together`] from `least` hundredths of a second in common on.
pub fn alike(a: &[Seen], b: &[Seen], least: usize) -> Option<(f64, f64)> {
    const LATE: usize = 12; // hundredths of a second, either way
    let from = a.first()?.at.max(b.first()?.at) + 0.15;
    let to = a.last()?.at.min(b.last()?.at) - 0.15;
    let count = ((to - from) / 0.01) as usize;
    if to <= from || count < least {
        return None;
    }
    let (fa, fb) = (speeds(a, from, count), speeds(b, from, count));
    let at = |shift: isize| -> Option<f64> {
        let pairs: Vec<(f64, f64)> = (0..count as isize).filter_map(|i| Some((fa[i as usize]?, (*fb.get(usize::try_from(i + shift).ok()?)?)?))).collect();
        if pairs.len() < least * 4 / 5 {
            return None;
        }
        let n = pairs.len() as f64;
        let (ma, mb) = pairs.iter().fold((0.0, 0.0), |m, p| (m.0 + p.0 / n, m.1 + p.1 / n));
        let (mut ab, mut aa, mut bb, mut apart) = (0.0, 0.0, 0.0, 0.0);
        for (x, y) in &pairs {
            ab += (x - ma) * (y - mb);
            aa += (x - ma).powi(2);
            bb += (y - mb).powi(2);
            apart += (x - y).powi(2);
        }
        // Too little of a turn to tell anything: a hand at rest, a device on a table.
        if (aa / n).sqrt() < 0.12 || (bb / n).sqrt() < 0.12 {
            return None;
        }
        // The same shape and the same size: two hands of one gesture have the first only.
        Some((ab / (aa * bb).sqrt()) * (1.0 - (apart / (aa + bb + n * (ma * ma + mb * mb))).min(1.0)))
    };
    let scores: Vec<Option<f64>> = (-(LATE as isize)..=LATE as isize).map(at).collect();
    let best = (0..scores.len()).filter(|i| scores[*i].is_some()).max_by(|i, j| scores[*i].unwrap().total_cmp(&scores[*j].unwrap()))?;
    let score = scores[best]?;
    // Between two steps: the top of the parabola through the three around the best.
    let part = match (best.checked_sub(1).and_then(|i| scores[i]), scores.get(best + 1).copied().flatten()) {
        (Some(l), Some(r)) if l + r - 2.0 * score < -1e-12 => 0.5 * (l - r) / (l + r - 2.0 * score),
        _ => 0.0,
    };
    Some((score, (best as f64 - LATE as f64 + part) * 0.01))
}

/// The two devices at the same moments, `b` read as late as it is, at most `rate` a second.
pub fn pairs(a: &[Seen], b: &[Seen], late: f64, rate: f64) -> Vec<Pair> {
    let mut last = f64::MIN;
    a.iter()
        .filter_map(|s| {
            if s.at - last < 1.0 / rate {
                return None;
            }
            let b = between(b, s.at + late)?;
            last = s.at;
            Some(Pair { at: s.at, a: s.pose, b })
        })
        .collect()
}

/// A line-up: where the other space lies, where the first device sits on the second, and how well they fit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub space: Rigid,
    pub mount: Rigid,
    /// Nine moments in ten fit within this (metres), measured on moments the fit did not use.
    pub within: f64,
}

/// The turns between moments of `pairs` that say something of the rotation.
fn turns(pairs: &[Pair]) -> Vec<([f64; 3], [f64; 3])> {
    let mut out = Vec::new();
    for step in [15usize, 40, 90] {
        for i in (0..pairs.len().saturating_sub(step)).step_by(3) {
            let (p, q) = (&pairs[i], &pairs[i + step]);
            let (a, b) = (log(quat_mul(q.a.q, conj(p.a.q))), log(quat_mul(q.b.q, conj(p.b.q))));
            let (la, lb) = (length(a), length(b));
            // Small turns are noise, near half a turn the axis flips, and unequal ones are not the same turn.
            if la > 0.25 && lb > 0.25 && la < 2.8 && lb < 2.8 && (la - lb).abs() < 0.15 {
                out.push((a, b));
            }
        }
    }
    out
}

fn rotation(turns: &[([f64; 3], [f64; 3])], weights: &[f64]) -> [f64; 4] {
    // Horn 1987: the quaternion that best turns every `b` onto its `a` is the largest eigenvector of this matrix.
    let mut s = [[0.0; 3]; 3];
    for ((a, b), w) in turns.iter().zip(weights) {
        for (r, row) in s.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell += w * b[r] * a[c];
            }
        }
    }
    let n = [
        [s[0][0] + s[1][1] + s[2][2], s[1][2] - s[2][1], s[2][0] - s[0][2], s[0][1] - s[1][0]],
        [s[1][2] - s[2][1], s[0][0] - s[1][1] - s[2][2], s[0][1] + s[1][0], s[2][0] + s[0][2]],
        [s[2][0] - s[0][2], s[0][1] + s[1][0], s[1][1] - s[0][0] - s[2][2], s[1][2] + s[2][1]],
        [s[0][1] - s[1][0], s[2][0] + s[0][2], s[1][2] + s[2][1], s[2][2] - s[0][0] - s[1][1]],
    ];
    unit(eigen(n).0)
}

fn misses(pairs: &[Pair], space: &Rigid, x: [f64; 3]) -> Vec<f64> {
    pairs.iter().map(|p| length(sub(space.apply(p.b.apply(x)), p.a.t))).collect()
}

pub(crate) fn quantile(mut v: Vec<f64>, part: f64) -> f64 {
    if v.is_empty() {
        return f64::INFINITY;
    }
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * part).round() as usize]
}

fn fit_once(pairs: &[Pair]) -> Option<(Rigid, [f64; 3])> {
    let turns = turns(pairs);
    if turns.len() < 12 {
        return None;
    }
    // About one axis only, the rotation about it is free.
    let mut spread = [[0.0; 3]; 3];
    for (a, _) in &turns {
        for r in 0..3 {
            for c in 0..3 {
                spread[r][c] += a[r] * a[c] / turns.len() as f64;
            }
        }
    }
    let (_, along) = eigen(spread);
    if along[1] < 0.015 || along[1] < along[0] * 0.02 {
        return None;
    }
    let mut weights = vec![1.0; turns.len()];
    let mut q = rotation(&turns, &weights);
    for _ in 0..6 {
        for (w, (a, b)) in weights.iter_mut().zip(&turns) {
            let miss = length(sub(rotate(q, *b), *a));
            *w = if miss < 0.02 { 1.0 } else { 0.02 / miss };
        }
        q = rotation(&turns, &weights);
    }
    let mut weights = vec![1.0; pairs.len()];
    let mut found = None;
    for _ in 0..8 {
        let (mut m, mut y) = ([[0.0; 6]; 6], [0.0; 6]);
        for (p, w) in pairs.iter().zip(&weights) {
            let r = quat_mul(q, p.b.q);
            let columns = [rotate(r, [1.0, 0.0, 0.0]), rotate(r, [0.0, 1.0, 0.0]), rotate(r, [0.0, 0.0, 1.0])];
            let want = sub(p.a.t, rotate(q, p.b.t));
            for k in 0..3 {
                let row: [f64; 6] = std::array::from_fn(|c| if c < 3 { columns[c][k] } else { f64::from(u8::from(c - 3 == k)) });
                for r in 0..6 {
                    y[r] += w * row[r] * want[k];
                    for c in 0..6 {
                        m[r][c] += w * row[r] * row[c];
                    }
                }
            }
        }
        let s = solve6(m, y)?;
        let (x, space) = ([s[0], s[1], s[2]], Rigid { q, t: [s[3], s[4], s[5]] });
        for (w, miss) in weights.iter_mut().zip(misses(pairs, &space, x)) {
            *w = if miss < 0.004 { 1.0 } else { 0.004 / miss };
        }
        found = Some((space, x));
    }
    found
}

/// Lines the two spaces up from what the pair did; `None` where it did not turn enough, or about one axis only.
pub fn fit(pairs: &[Pair]) -> Option<Fit> {
    let (space, x) = fit_once(pairs)?;
    // How good it is, honestly: each half second in turn is measured with a fit made from the others.
    let half = |odd: bool| -> Vec<Pair> { pairs.iter().filter(|p| ((p.at * 2.0).floor() as i64).rem_euclid(2) == i64::from(odd)).copied().collect() };
    let (even, odd) = (half(false), half(true));
    let mut missed = Vec::new();
    for (from, to) in [(&even, &odd), (&odd, &even)] {
        let (space, x) = fit_once(from)?;
        missed.extend(misses(to, &space, x));
    }
    // How the first sits on the second, as an orientation: every moment's, averaged.
    let mut n = [[0.0; 4]; 4];
    for p in pairs {
        let r = quat_mul(conj(quat_mul(space.q, p.b.q)), p.a.q);
        for i in 0..4 {
            for j in 0..4 {
                n[i][j] += r[i] * r[j];
            }
        }
    }
    let fit = Fit { space, mount: Rigid { q: unit(eigen(n).0), t: x }, within: quantile(missed, 0.9) };
    fit.space.finite().then_some(fit)
}

/// The pairs of two tracks and their fit, with how late `b` is told to the millisecond: turning speeds only say it roughly, the
/// fit itself is best at the true one.
pub fn fit_late(a: &[Seen], b: &[Seen], late: f64, rate: f64) -> Option<(f64, Fit)> {
    fit_later(a, b, late, rate, &[0.012, 0.006, 0.003, 0.0015])
}

/// [`fit_late`], by these steps to either side: where the delay is known already, small ones are enough.
pub fn fit_later(a: &[Seen], b: &[Seen], late: f64, rate: f64, steps: &[f64]) -> Option<(f64, Fit)> {
    let miss = |late: f64| -> f64 {
        let pairs = pairs(a, b, late, rate);
        fit_once(&pairs).map_or(f64::INFINITY, |(space, x)| misses(&pairs, &space, x).iter().map(|m| m.min(0.03)).sum::<f64>() / pairs.len() as f64)
    };
    let mut best = (late, miss(late));
    for step in steps {
        for to in [best.0 - step, best.0 + step] {
            let m = miss(to);
            if m < best.1 {
                best = (to, m);
            }
        }
    }
    Some((best.0, fit(&pairs(a, b, best.0, rate))?))
}

/// How much of what a fit needs the pair has done (0 to 1), and whether it mostly turned about one axis.
pub fn done(pairs: &[Pair]) -> (f64, bool) {
    let (covered, seconds, one_axis) = covered(pairs);
    (covered.min(seconds / 10.0).clamp(0.0, 1.0), one_axis)
}

/// How far the pair turned about the axis it turned second most about, against what a fit needs (1: enough), for how long it was seen, and
/// whether it mostly turned about one axis.
pub fn covered(pairs: &[Pair]) -> (f64, f64, bool) {
    let mut turned = [[0.0; 3]; 3];
    let mut total = 0.0;
    for w in pairs.windows(2) {
        let v = log(quat_mul(w[1].b.q, conj(w[0].b.q)));
        let l = length(v);
        // A step this small is noise more than motion.
        if l < 0.004 || w[1].at - w[0].at > 0.2 {
            continue;
        }
        total += l;
        for r in 0..3 {
            for c in 0..3 {
                turned[r][c] += v[r] * v[c] / l;
            }
        }
    }
    let (_, along) = eigen(turned);
    const ENOUGH: f64 = 5.0; // radians about the second axis
    let seconds = pairs.last().zip(pairs.first()).map_or(0.0, |(l, f)| l.at - f.at);
    (along[1] / ENOUGH, seconds, total > 4.0 && along[1] < along[0] * 0.12)
}

/// The other space from one moment, with how the devices sit on each other known.
pub fn space_at(pair: &Pair, mount: &Rigid) -> Rigid {
    pair.a.then(&pair.b.then(mount).inverse())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Numbers that look like chance and are the same every time.
    pub(crate) struct Dice(pub u64);
    impl Dice {
        pub(crate) fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }
        /// About a bell curve.
        pub(crate) fn bell(&mut self) -> f64 {
            (0..12).map(|_| self.next()).sum::<f64>() - 6.0
        }
    }

    pub(crate) fn truth() -> (Rigid, Rigid) {
        (Rigid { q: exp([0.01, 1.9, -0.015]), t: [1.3, -0.12, 0.7] }, Rigid { q: exp([0.4, -1.0, 0.3]), t: [0.03, -0.05, 0.08] })
    }

    /// A pair drawing figure eights: `a` in the headset's space, `b` in its own, `late` behind, each with its noise.
    pub(crate) fn drawn(seconds: f64, late: f64, turn: [f64; 3], noise: (f64, f64), dice: &mut Dice) -> (Vec<Seen>, Vec<Seen>) {
        let (space, mount) = truth();
        let place = |t: f64| Rigid {
            q: quat_mul(exp([0.0, turn[1] * (1.3 * t).sin(), 0.0]), quat_mul(exp([turn[0] * (2.1 * t).sin(), 0.0, 0.0]), exp([0.0, 0.0, turn[2] * (1.7 * t + 0.4).sin()]))),
            t: [0.25 * (1.5 * t).sin(), 1.2 + 0.12 * (3.0 * t).sin(), -0.4 + 0.05 * (0.9 * t).cos()],
        };
        let mut shaken = |p: Rigid| Rigid { q: unit(quat_mul(p.q, exp([0; 3].map(|_: i32| dice.bell() * noise.1)))), t: p.t.map(|x| x + dice.bell() * noise.0) };
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for i in 0..(seconds * 90.0) as usize {
            let t = i as f64 / 90.0;
            a.push(Seen { at: t, pose: shaken(place(t)) });
            let t = t + 0.003;
            b.push(Seen { at: t, pose: shaken(space.inverse().then(&place(t - late)).then(&mount.inverse())) });
        }
        (a, b)
    }

    #[test]
    fn a_figure_eight_lines_the_spaces_up_through_noise_and_delay() {
        for seed in 1..6u64 {
            let mut dice = Dice(seed * 7919);
            let late = 0.021 * (seed as f64 - 3.0) / 2.0;
            let (a, b) = drawn(12.0, late, [0.6, 0.8, 0.5], (0.001, 0.002), &mut dice);
            let (alike, found) = held_together(&a, &b).unwrap();
            assert!(alike > 0.95, "{alike}");
            assert!((found - late).abs() < 0.015, "{found} for {late}");
            let (found, fit) = fit_late(&a, &b, found, 60.0).unwrap();
            assert!((found - late).abs() < 0.003, "{found} for {late}");
            let pairs = pairs(&a, &b, found, 60.0);
            let (space, mount) = truth();
            // At arm's length and at the feet, not only where it was measured.
            for p in [[0.0, 1.2, 0.0], [1.0, 0.0, 1.0], [-1.0, 0.1, -1.0]] {
                let there = space.inverse().apply(p);
                assert!(length(sub(fit.space.apply(there), p)) < 0.006, "{:?}", length(sub(fit.space.apply(there), p)));
            }
            assert!(angle(fit.space.q, space.q).to_degrees() < 0.15);
            assert!(length(sub(fit.mount.t, mount.t)) < 0.004 && angle(fit.mount.q, mount.q).to_degrees() < 0.3);
            assert!(fit.within > 0.001 && fit.within < 0.008, "{}", fit.within);
            assert_eq!(done(&pairs).0, 1.0);
        }
    }

    #[test]
    fn a_hand_that_only_turns_one_way_is_asked_for_more_and_never_gives_a_line_up() {
        let (a, b) = drawn(12.0, 0.0, [0.0, 0.8, 0.0], (0.0005, 0.001), &mut Dice(5));
        let pairs = pairs(&a, &b, 0.0, 60.0);
        assert!(fit(&pairs).is_none());
        let (part, one_axis) = done(&pairs);
        assert!(part < 0.6 && one_axis, "{part}");
    }

    #[test]
    fn the_pair_in_the_hand_is_told_from_the_others() {
        let mut dice = Dice(11);
        let (a, b) = drawn(4.0, 0.01, [0.6, 0.8, 0.5], (0.001, 0.002), &mut dice);
        // Another tracker, on a foot that swings to its own time, and one on a table.
        let foot: Vec<Seen> = b.iter().map(|s| Seen { at: s.at, pose: Rigid { q: exp([0.7 * (2.6 * s.at + 1.0).sin(), 0.1 * (s.at * 3.3).cos(), 0.0]), t: [0.0; 3] } }).collect();
        let still: Vec<Seen> = b.iter().map(|s| Seen { at: s.at, pose: Rigid { q: exp([0.001 * dice.bell(), 0.0, 0.0]), t: [0.0; 3] } }).collect();
        let (own, _) = held_together(&a, &b).unwrap();
        assert!(own > 0.95);
        assert!(held_together(&a, &foot).is_none_or(|(s, _)| s < 0.6), "{:?}", held_together(&a, &foot));
        assert!(held_together(&a, &still).is_none());
    }

    #[test]
    fn a_moment_of_nonsense_does_not_pull_it() {
        let mut dice = Dice(3);
        let (a, mut b) = drawn(12.0, 0.0, [0.6, 0.8, 0.5], (0.001, 0.002), &mut dice);
        for s in b.iter_mut().skip(400).take(60) {
            s.pose.t[0] += 0.4;
        }
        let fit = fit(&pairs(&a, &b, 0.0, 60.0)).unwrap();
        let (space, _) = truth();
        assert!(length(sub(fit.space.apply([0.0, 1.0, 0.0]), space.apply([0.0, 1.0, 0.0]))) < 0.008);
    }

    #[test]
    fn devices_that_part_say_so() {
        let mut dice = Dice(8);
        let (a, mut b) = drawn(12.0, 0.0, [0.6, 0.8, 0.5], (0.001, 0.002), &mut dice);
        // The tracker works loose halfway.
        for s in b.iter_mut().skip(540) {
            s.pose = s.pose.then(&Rigid { q: exp([0.2, 0.0, 0.1]), t: [0.04, 0.0, 0.02] });
        }
        assert!(fit(&pairs(&a, &b, 0.0, 60.0)).is_none_or(|f| f.within > 0.015));
    }
}
