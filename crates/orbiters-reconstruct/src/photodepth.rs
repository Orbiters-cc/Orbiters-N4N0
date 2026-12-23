//! The recorded depth checked against the photos. The capture kit reads Unity's camera depth texture, which holds only what
//! is drawn into it: a poster, a sign or a screen whose shader has no shadow pass leaves it out, and the samples over it say
//! how far the wall behind it is. Every depth frame says the same wrong thing, so frames cannot correct each other
//! (crate::depthfix); photos can: at the recorded depth, what they show does not match from one to the next, and at the
//! surface's own depth it does. (A museum of posters, 2026-12-23: over half of its textured points had the recorded depth 20 to 37 %
//! behind them; in four other captures 2 to 19 %.)
//!
//! For every sample, a small patch is looked up in the keyframes nearest to its frame's camera, through a
//! plane at the recorded depth ("nothing there" is a depth too, [`FAR`]: a screen before the sky, a world drawn without depth):
//! - it matches: the sample is right;
//! - it has too little texture, or matches at no depth (moving things, screens): nothing is said, the sample stays;
//! - it matches clearly better NEARER than recorded, and its neighbours say the same depth: the sample takes that depth.
//!
//! Only nearer: a mirror, glass or a shine shows what it reflects farther than its surface, where the recorded depth is right.
//! - it says nothing itself but lies between moved ones, a plain part of the same poster: it takes the depth between theirs
//!   when wide patches there match better than at the recorded depth, and becomes unknown when they do not say.
//!
//! Then the frames are held against each other: a moved sample another frame looks through, at something the photos say is
//! right, was moved by chance and becomes unknown.
//! Held-out keyframes are never looked at: they score the result.
//!
//! A session without a single depth frame gets its depth from the photos alone ([`make`]): the same search from every place, with
//! nothing recorded to start from. What no photo can place stays unknown.

use crate::camera::{dot, Camera};
use crate::dataset::{Dataset, DepthView, View};
use rayon::prelude::*;

#[derive(Clone, Debug)]
pub struct Params {
    /// The photos are compared at about this height, pixels.
    pub height: u32,
    /// Keyframes a depth frame is compared in.
    pub sources: usize,
    /// Least contrast of a patch, grey levels (standard deviation).
    pub contrast: f32,
    /// A sample whose patches correlate at least this well at its recorded depth is right.
    pub right: f32,
    /// A nearer depth counts from this correlation on, this much above the recorded depth's.
    pub better: f32,
    pub gain: f32,
    /// The places tried: from this many times nearer than recorded, each this many times nearer than the last, to `most`
    /// times, or `nearest`, metres.
    pub from: f32,
    pub step: f32,
    pub most: f32,
    pub nearest: f32,
    /// Where nothing was recorded: from this far, metres, in steps of this.
    pub farthest: f32,
    pub open_step: f32,
    /// Moved neighbours (of the 24 around it) at about the same place that a moved sample needs.
    pub neighbours: usize,
    /// How far, in samples, a plain one looks for moved ones on both sides, and how many times wider its patches are.
    pub reach: usize,
    pub wide: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self { height: 270, sources: 5, contrast: 4.0, right: 0.75, better: 0.8, gain: 0.25, from: 1.045, step: 1.02, most: 6.0, nearest: 0.4, farthest: 60.0, open_step: 1.03, neighbours: 4, reach: 40, wide: 4.0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Depth frames made from the photos alone ([`make`]).
    pub made: usize,
    /// Samples that say something, and of them those the photos could judge.
    pub samples: usize,
    pub judged: usize,
    pub right: usize,
    /// Took the photos' nearer depth.
    pub moved: usize,
    /// Of them, plain ones between others.
    pub between: usize,
    /// Became unknown: among moved ones, but not placed themselves.
    pub dropped: usize,
    /// Of them, those that matched where they were recorded.
    pub right_dropped: usize,
    /// Became unknown: moved to a place another frame looks through.
    pub seen_through: usize,
    pub seconds: f32,
}

/// A keyframe's grey picture at the size patches are compared at; NaN where it is not scene.
struct Small {
    camera: Camera,
    grey: Vec<f32>,
}

impl Small {
    fn new(v: &View, mask: &[f32], factor: usize) -> Self {
        let camera = v.camera.scaled(factor as u32);
        let (w, h, full) = (camera.width as usize, camera.height as usize, v.camera.width as usize);
        let mut grey = vec![0.0f32; w * h];
        for (y, row) in grey.chunks_exact_mut(w).enumerate() {
            for j in 0..factor {
                let at = (y * factor + j) * full;
                for (x, out) in row.iter_mut().enumerate() {
                    for i in at + x * factor..at + (x + 1) * factor {
                        let p = v.image[i];
                        let scene = mask[i] > 0.5 && !crate::wearer::is_out(p);
                        *out += if scene { 0.299 * (p & 255) as f32 + 0.587 * (p >> 8 & 255) as f32 + 0.114 * (p >> 16 & 255) as f32 } else { f32::NAN };
                    }
                }
            }
        }
        let n = 1.0 / (factor * factor) as f32;
        grey.iter_mut().for_each(|g| *g *= n);
        Self { camera, grey }
    }

    /// Bilinear; NaN outside or beside what is not scene.
    #[inline]
    fn at(&self, x: f32, y: f32) -> f32 {
        let (w, h) = (self.camera.width as usize, self.camera.height as usize);
        if !(x >= 0.0 && y >= 0.0 && x < (w - 1) as f32 && y < (h - 1) as f32) {
            return f32::NAN;
        }
        let (ix, iy) = (x as usize, y as usize);
        let (fx, fy) = (x - ix as f32, y - iy as f32);
        let i = iy * w + ix;
        let g = &self.grey;
        (g[i] * (1.0 - fx) + g[i + 1] * fx) * (1.0 - fy) + (g[i + w] * (1.0 - fx) + g[i + w + 1] * fx) * fy
    }
}

/// Where "nothing there" is, metres: what depth frames hold is nearer.
const FAR: f32 = 1000.0;

/// Half a patch's side; its points across.
const R: i32 = 2;
const SIDE: usize = (2 * R + 1) as usize;
const PATCH: usize = SIDE * SIDE;

/// A keyframe as a depth frame's camera sees into it: a ray `d` of that camera at inverse depth `w` lands on
/// `m · d + t · w` in the keyframe's camera.
struct Source<'a> {
    small: &'a Small,
    m: [[f32; 3]; 3],
    t: [f32; 3],
}

impl<'a> Source<'a> {
    fn new(small: &'a Small, from: &Camera) -> Self {
        let c = &small.camera;
        let m: [[f32; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| dot(c.r[i], from.r[j])));
        Self { small, m, t: std::array::from_fn(|i| c.t[i] - dot(m[i], from.t)) }
    }

    /// The patch around ray `d`, less its mean and over its norm, and its contrast; `None` where part of it is not to be seen.
    /// `step`: the patch's spacing in ray units; `slope`: how the inverse depth changes over one spacing, of itself.
    #[inline]
    fn patch(&self, d: [f32; 2], w: f32, step: [f32; 2], slope: [f32; 2]) -> Option<([f32; PATCH], f32)> {
        let c = &self.small.camera;
        let mut out = [0.0f32; PATCH];
        let mut sum = 0.0;
        for (k, o) in out.iter_mut().enumerate() {
            let (i, j) = ((k % SIDE) as i32 - R, (k / SIDE) as i32 - R);
            let (x, y) = (d[0] + i as f32 * step[0], d[1] + j as f32 * step[1]);
            let w = w * (1.0 + i as f32 * slope[0] + j as f32 * slope[1]);
            let p: [f32; 3] = std::array::from_fn(|a| self.m[a][0] * x + self.m[a][1] * y + self.m[a][2] + self.t[a] * w);
            if p[2] < 1e-3 {
                return None;
            }
            *o = self.small.at(c.fx * p[0] / p[2] + c.cx, c.fy * p[1] / p[2] + c.cy);
            sum += *o;
        }
        if !sum.is_finite() {
            return None;
        }
        let mean = sum / PATCH as f32;
        let mut square = 0.0;
        for o in &mut out {
            *o -= mean;
            square += *o * *o;
        }
        let over = 1.0 / square.sqrt().max(1e-6);
        out.iter_mut().for_each(|o| *o *= over);
        Some((out, (square / PATCH as f32).sqrt()))
    }
}

/// How well the photos match at one place.
#[derive(Clone, Copy)]
struct Match {
    /// The mean correlation of the two that match the first best (of at least two that show it: the place may be hidden in
    /// the others).
    best: f32,
    /// The share of those that show it which match at all.
    share: f32,
    /// The first one's contrast there.
    contrast: f32,
}

/// The photos' match at inverse depth `w`; no further than the first one when it has less contrast than `least`.
fn agreement(sources: &[Source], d: [f32; 2], w: f32, step: [f32; 2], slope: [f32; 2], least: f32) -> Option<Match> {
    let (first, others) = sources.split_first()?;
    let (a, contrast) = first.patch(d, w, step, slope)?;
    if contrast < least {
        return Some(Match { best: -1.0, share: 0.0, contrast });
    }
    let (mut best, mut second, mut shown, mut matching) = (f32::NEG_INFINITY, f32::NEG_INFINITY, 0, 0);
    for s in others {
        let Some((b, _)) = s.patch(d, w, step, slope) else { continue };
        let c: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
        shown += 1;
        matching += usize::from(c >= 0.6);
        if c > best {
            (best, second) = (c, best);
        } else if c > second {
            second = c;
        }
    }
    second.is_finite().then(|| Match { best: (best + second) / 2.0, share: matching as f32 / shown as f32, contrast })
}

/// The keyframes a depth frame is compared in: the one nearest to its camera, then those that look the same way from about
/// a few hundredths to a few tenths of `depth` (its middle depth) away from that one.
fn choose(camera: &Camera, time: f32, depth: f32, views: &[(usize, Camera, f32)], n: usize) -> Vec<usize> {
    let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
    let turned = |c: &Camera| dot(c.r[2], camera.r[2]).clamp(-1.0, 1.0).acos().to_degrees();
    let here = camera.position();
    let mut near: Vec<(f32, usize)> = views.iter().enumerate().map(|(k, (_, c, t))| (far(c.position(), here) / depth + turned(c) / 60.0 + (t - time).abs() / 20.0, k)).filter(|(_, k)| turned(&views[*k].1) < 40.0).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(&(_, first)) = near.first() else { return Vec::new() };
    let origin = views[first].1.position();
    let mut out = vec![first];
    for wanted in [0.12f32, 0.25, 0.06, 0.4, 0.18].into_iter().cycle().take(n.saturating_sub(1)) {
        let cost = |k: usize| {
            let (_, c, t) = &views[k];
            (far(c.position(), origin).max(1e-4) / (wanted * depth)).ln().abs() + turned(c) / 25.0 + (t - time).abs() / 10.0
        };
        // Too short a baseline says nothing about depth.
        let next = near.iter().map(|&(_, k)| k).filter(|k| !out.contains(k) && far(views[*k].1.position(), origin) > 0.03 * depth).min_by(|&a, &b| cost(a).total_cmp(&cost(b)));
        let Some(k) = next else { break };
        out.push(k);
    }
    out.into_iter().map(|k| views[k].0).collect()
}

/// What the photos say of a sample.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Verdict {
    /// Nothing recorded, or not to be seen in enough photos.
    None,
    /// Seen, but it says nothing: plain, or matching at no depth.
    Silent,
    Right,
    /// Nearer: at this depth.
    Nearer(f32),
}

/// Checks every depth frame's samples against the keyframes that are not `held_out`.
pub fn check(data: &mut Dataset, held_out: &[usize], p: &Params) -> Stats {
    check_all(data, held_out, p).0
}

fn check_all(data: &mut Dataset, held_out: &[usize], p: &Params) -> (Stats, Vec<Vec<Mark>>) {
    let start = std::time::Instant::now();
    let factor = ((data.height as f32 / p.height as f32).round() as usize).max(1);
    let mask = &data.mask;
    let smalls: Vec<Option<Small>> = data.views.par_iter().enumerate().map(|(i, v)| held_out.binary_search(&i).is_err().then(|| Small::new(v, mask, factor))).collect();
    let views: Vec<(usize, Camera, f32)> = data.views.iter().enumerate().filter(|(i, _)| smalls[*i].is_some()).map(|(i, v)| (i, v.camera, v.game_time)).collect();
    let checked: Vec<Checked> = data.depth_views.par_iter_mut().map(|d| check_frame(d, &views, &smalls, factor as f32, p)).collect();
    let mut stats = Stats::default();
    let mut marks = Vec::with_capacity(checked.len());
    for c in checked {
        let s = c.stats;
        stats.samples += s.samples;
        stats.judged += s.judged;
        stats.right += s.right;
        stats.moved += s.moved;
        stats.between += s.between;
        stats.dropped += s.dropped;
        stats.right_dropped += s.right_dropped;
        marks.push(c.marks);
    }
    if stats.moved > 0 {
        let through: Vec<Vec<usize>> = (0..data.depth_views.len()).into_par_iter().map(|k| seen_through(&data.depth_views, &marks, k)).collect();
        for (d, list) in data.depth_views.iter_mut().zip(through) {
            stats.seen_through += list.len();
            list.into_iter().for_each(|i| d.unknown.insert(i));
        }
        stats.moved -= stats.seen_through;
    }
    stats.seconds = start.elapsed().as_secs_f32();
    (stats, marks)
}

/// Depth frames for a session that has none, from its photos alone: one from each of up to `most` keyframes that are not
/// `held_out`, spread over the session, a sample every `spacing` pixels. Samples the photos do not place are unknown.
pub fn make(data: &mut Dataset, held_out: &[usize], most: usize, spacing: u32, p: &Params) -> Stats {
    let from: Vec<usize> = (0..data.views.len()).filter(|i| held_out.binary_search(i).is_err()).collect();
    let poses: Vec<_> = from.iter().map(|&i| (data.views[i].camera.position(), data.views[i].camera.r[2])).collect();
    let (width, height) = (data.width / spacing.max(1), data.height / spacing.max(1));
    if from.len() < 3 || width < 8 || height < 8 {
        return Stats::default();
    }
    let middle = (spacing - 1) as f32 / 2.0;
    let pixels = (0..width * height).map(|i| [((i % width) * spacing) as f32 + middle, ((i / width) * spacing) as f32 + middle]).collect();
    let grid = std::sync::Arc::new(crate::dataset::DepthGrid { width, height, pixels, spacing: spacing as f32, ..Default::default() });
    let made = crate::dataset::spread(&poses, most)
        .into_iter()
        .map(|k| {
            let v = &data.views[from[k]];
            DepthView { camera: v.camera, grid: grid.clone(), depth: vec![0.0; grid.len()], game_time: v.game_time, unknown: Default::default(), decoder_unknown: 0, zero_may_be_unread: false }
        })
        .collect();
    let recorded = std::mem::replace(&mut data.depth_views, made);
    let (mut stats, marks) = check_all(data, held_out, p);
    for (d, marks) in data.depth_views.iter_mut().zip(marks) {
        // (No marks: too few photos show what this one does.)
        for i in 0..d.depth.len() {
            if marks.get(i).is_none_or(|m| *m == Mark::Silent) {
                d.unknown.insert(i);
            }
        }
    }
    if stats.moved == 0 {
        // Nothing placed: the session stays as it came.
        data.depth_views = recorded;
        return Stats { seconds: stats.seconds, ..Default::default() };
    }
    stats.made = data.depth_views.len();
    stats
}

fn check_frame(d: &mut DepthView, views: &[(usize, Camera, f32)], smalls: &[Option<Small>], spacing: f32, p: &Params) -> Checked {
    let (gw, gh) = (d.grid.width as usize, d.grid.height as usize);
    let n = d.depth.len();
    let mut stats = Stats::default();
    if n != d.grid.len() || n != gw * gh {
        return Checked { stats, marks: Vec::new() };
    }
    // In a file whose zeros may be samples nobody read, they are no statement to check.
    let known = |d: &DepthView, i: usize| !d.is_unknown(i) && (d.depth[i] > 0.0 || !d.zero_may_be_unread);
    let at_depth = |d: &DepthView, i: usize| if d.depth[i] > 0.0 { d.depth[i] } else { FAR };
    stats.samples = (0..n).filter(|&i| known(d, i)).count();
    if stats.samples == 0 {
        return Checked { stats, marks: Vec::new() };
    }
    // The middle depth of what was hit; a room's when nothing was.
    let mut depths: Vec<f32> = d.depth.iter().copied().filter(|z| *z > 0.0).collect();
    let middle = if depths.len() * 20 < n {
        3.0
    } else {
        let half = depths.len() / 2;
        *depths.select_nth_unstable_by(half, f32::total_cmp).1
    };
    let sources: Vec<Source> = choose(&d.camera, d.game_time, middle, views, p.sources).into_iter().filter_map(|i| smalls[i].as_ref()).map(|s| Source::new(s, &d.camera)).collect();
    if sources.len() < 3 {
        return Checked { stats, marks: Vec::new() };
    }
    let c = d.camera;
    let step = [spacing / c.fx, spacing / c.fy];
    let ray = |i: usize| [(d.grid.pixels[i][0] - c.cx) / c.fx, (d.grid.pixels[i][1] - c.cy) / c.fy];
    // How the recorded inverse depth changes over one patch spacing, of itself: the surface's slant, from the neighbours on it.
    let slope = |i: usize| -> [f32; 2] {
        let (x, y, s, z) = (i % gw, i / gw, d.grid.step(i) as usize, d.depth[i]);
        if z <= 0.0 {
            return [0.0; 2];
        }
        let along = |low: Option<usize>, high: Option<usize>, axis: usize| {
            let on = |j: Option<usize>| j.filter(|&j| known(d, j) && d.depth[j] > 0.0 && (d.depth[j] - z).abs() < 0.15 * z);
            let (a, b) = (on(low).unwrap_or(i), on(high).unwrap_or(i));
            let pixels = d.grid.pixels[b][axis] - d.grid.pixels[a][axis];
            if pixels > 0.0 { (z / d.depth[b] - z / d.depth[a]) / pixels * spacing } else { 0.0 }
        };
        [along(x.checked_sub(s).map(|_| i - s), (x + s < gw).then(|| i + s), 0), along(y.checked_sub(s).map(|_| i - s * gw), (y + s < gh).then(|| i + s * gw), 1)]
    };
    let judge = |i: usize| -> Verdict {
        if !known(d, i) {
            return Verdict::None;
        }
        let (r, w, slope) = (ray(i), 1.0 / at_depth(d, i), slope(i));
        let at = |over: f32| agreement(&sources, r, w * over, step, slope, p.contrast);
        let Some(Match { best: mut recorded, contrast, .. }) = at(1.0) else { return Verdict::None };
        if contrast < p.contrast {
            return Verdict::Silent;
        }
        if recorded < p.right {
            for over in [0.98, 1.02] {
                recorded = recorded.max(at(over).map_or(-1.0, |m| m.best));
            }
        }
        if recorded >= p.right {
            return Verdict::Right;
        }
        let (from, to, by) = if d.depth[i] > 0.0 { (p.from, p.most.min(d.depth[i] / p.nearest), p.step) } else { (FAR / p.farthest, FAR / p.nearest, p.open_step) };
        let (mut best, mut place, mut over) = (recorded, 0.0, from);
        while over <= to {
            // Most of the photos that show it, not two of many: nothing hides a surface this near from them.
            if let Some(m) = at(over).filter(|m| m.contrast >= p.contrast && m.share > 0.6 && m.best > best) {
                (best, place) = (m.best, over);
            }
            over *= by;
        }
        if place > 0.0 {
            // Between the steps: the top of the parabola through the three around the best.
            let (a, b) = (at(place / by).map_or(-1.0, |m| m.best), at(place * by).map_or(-1.0, |m| m.best));
            let bend = a - 2.0 * best + b;
            if bend < -1e-6 {
                place *= by.powf((0.5 * (a - b) / bend).clamp(-0.5, 0.5));
            }
        }
        if place > 0.0 && best >= p.better && best >= recorded + p.gain { Verdict::Nearer(at_depth(d, i) / place) } else { Verdict::Silent }
    };
    let verdicts: Vec<Verdict> = (0..n).map(judge).collect();
    let around = |i: usize, reach: i64| {
        let (x, y, s) = ((i % gw) as i64, (i / gw) as i64, d.grid.step(i) as i64);
        (-reach..=reach).flat_map(move |v| (-reach..=reach).map(move |u| (u, v))).filter(|o| *o != (0, 0)).filter_map(move |(u, v)| {
            let (a, b) = (x + u * s, y + v * s);
            (a >= 0 && b >= 0 && a < gw as i64 && b < gh as i64).then(|| b as usize * gw + a as usize)
        })
    };
    // A moved sample's own neighbours say so too, at one place: of the 24 around a corner of a poster, eight are on it.
    let moved: Vec<Option<f32>> = (0..n)
        .map(|i| {
            let Verdict::Nearer(z) = verdicts[i] else { return None };
            let (mut same, mut right) = (0, 0);
            for j in around(i, 2) {
                match verdicts[j] {
                    Verdict::Nearer(o) => same += usize::from((o - z).abs() < 0.08 * z),
                    Verdict::Right => right += 1,
                    _ => {}
                }
            }
            (same >= p.neighbours && 3 * same > right).then_some(z)
        })
        .collect();
    // Plain samples between moved ones: along the row or the column, the nearest moved ones on both sides with nothing in
    // between that says the record is right. On a plane the inverse depth runs straight between them.
    let between = |i: usize| -> Option<f32> {
        let (x, y, s) = (i % gw, i / gw, d.grid.step(i) as usize);
        let walk = |axis: usize, forward: bool| -> Option<(f32, f32)> {
            let (at, end) = if axis == 0 { (x, gw) } else { (y, gh) };
            let mut last = i;
            for k in 1..=p.reach {
                let to = if forward { at + k * s } else { at.checked_sub(k * s)? };
                if to >= end {
                    return None;
                }
                let j = if axis == 0 { y * gw + to } else { to * gw + x };
                if let Some(z) = moved[j] {
                    return Some(((d.grid.pixels[j][axis] - d.grid.pixels[i][axis]).abs(), 1.0 / z));
                }
                // One surface all the way in what was recorded, and none of it right.
                if verdicts[j] == Verdict::Right || !known(d, j) || (at_depth(d, j) - at_depth(d, last)).abs() > 0.15 * at_depth(d, last) {
                    return None;
                }
                last = j;
            }
            None
        };
        let mut found = (0.0f32, 0.0f32);
        for axis in 0..2 {
            let (Some((a, wa)), Some((b, wb))) = (walk(axis, false), walk(axis, true)) else { continue };
            // Two ends of one surface, not two posters at different depths.
            if (wa - wb).abs() > 0.25 * wa.max(wb) {
                continue;
            }
            let weight = 1.0 / (a + b);
            found = (found.0 + weight * (wa * b + wb * a) / (a + b), found.1 + weight);
        }
        (found.1 > 0.0).then(|| found.1 / found.0)
    };
    let mut drop = Vec::new();
    let mut placed: Vec<Option<f32>> = moved.clone();
    let wide = step.map(|s| s * p.wide);
    for i in 0..n {
        match verdicts[i] {
            Verdict::Right => {
                stats.judged += 1;
                stats.right += 1;
            }
            Verdict::Nearer(_) => stats.judged += 1,
            _ => {}
        }
        if moved[i].is_some() || verdicts[i] == Verdict::None {
            continue;
        }
        let plain = verdicts[i] != Verdict::Right;
        if let Some(z) = plain.then(|| between(i)).flatten() {
            let (r, slope) = (ray(i), slope(i).map(|s| s * p.wide));
            let at = |z: f32| agreement(&sources, r, 1.0 / z, wide, slope, p.contrast).filter(|m| m.contrast >= p.contrast).map(|m| m.best);
            match (at(z), at(at_depth(d, i))) {
                (Some(there), here) if there >= p.better && there > here.unwrap_or(-1.0) + 0.05 => {
                    placed[i] = Some(z);
                    stats.between += 1;
                }
                // The wide patch knows the record as right.
                (there, Some(here)) if here >= p.better && here > there.unwrap_or(-1.0) + 0.05 => {}
                _ => drop.push(i),
            }
            continue;
        }
        // Right ones too: a patch of few details matches by chance at some wrong places, never a whole neighbourhood of them.
        let (mut near, mut right) = (0, 0);
        for j in around(i, 3) {
            near += usize::from(moved[j].is_some());
            right += usize::from(verdicts[j] == Verdict::Right);
        }
        if near >= p.neighbours && near > 2 * right {
            stats.right_dropped += usize::from(!plain);
            drop.push(i);
        }
    }
    let mut frame = Checked { stats, marks: vec![Mark::Silent; n] };
    for i in 0..n {
        if let Some(z) = placed[i] {
            d.depth[i] = z;
            frame.stats.moved += 1;
            frame.marks[i] = Mark::Moved;
        } else if verdicts[i] == Verdict::Right {
            frame.marks[i] = Mark::Right;
        }
    }
    frame.stats.dropped = drop.len();
    for i in drop {
        d.unknown.insert(i);
        frame.marks[i] = Mark::Silent;
    }
    frame
}

/// What became of a sample, for the other frames.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Silent,
    Right,
    Moved,
}

struct Checked {
    stats: Stats,
    marks: Vec<Mark>,
}

/// The grid cell of `d` whose sample lies nearest to pixel (`x`, `y`), when one does. (Grid rows and columns are regular up to a
/// pixel's rounding.)
fn cell(d: &DepthView, x: f32, y: f32) -> Option<usize> {
    let (gw, gh, px) = (d.grid.width as usize, d.grid.height as usize, &d.grid.pixels);
    let (x0, y0, x1, y1) = (px[0][0], px[0][1], px[gw - 1][0], px[(gh - 1) * gw][1]);
    let (a, b) = ((x - x0) / (x1 - x0) * (gw - 1) as f32, (y - y0) / (y1 - y0) * (gh - 1) as f32);
    (a > -0.5 && b > -0.5 && a < gw as f32 - 0.5 && b < gh as f32 - 0.5).then(|| b.round() as usize * gw + a.round() as usize)
}

/// Moved samples that more frames look through, at a sample known right or itself moved, than have something there.
fn seen_through(views: &[DepthView], marks: &[Vec<Mark>], frame: usize) -> Vec<usize> {
    let d = &views[frame];
    let others: Vec<usize> = (0..views.len()).filter(|&k| k != frame && marks[k].len() == views[k].depth.len() && views[k].grid.width > 1 && views[k].grid.height > 1).collect();
    // Thirty frames spread over the session say enough.
    let every = others.len().div_ceil(30).max(1);
    let others: Vec<usize> = others.into_iter().step_by(every).collect();
    (0..marks[frame].len())
        .filter(|&i| marks[frame][i] == Mark::Moved)
        .filter(|&i| {
            let p = d.camera.unproject(d.grid.pixels[i][0], d.grid.pixels[i][1], d.depth[i]);
            let (mut there, mut through) = (0, 0);
            for &k in &others {
                let o = &views[k];
                let c = &o.camera;
                let q: [f32; 3] = std::array::from_fn(|a| dot(c.r[a], p) + c.t[a]);
                if q[2] < 0.1 {
                    continue;
                }
                let Some(j) = cell(o, c.fx * q[0] / q[2] + c.cx, c.fy * q[1] / q[2] + c.cy) else { continue };
                if marks[k][j] == Mark::Silent || o.is_unknown(j) {
                    continue;
                }
                let z = if o.depth[j] > 0.0 { o.depth[j] } else { FAR };
                there += usize::from((z - q[2]).abs() < 0.05 * q[2]);
                through += usize::from(z > 1.1 * q[2]);
            }
            through > there
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Geometry;
    use crate::dataset::DepthGrid;
    use std::sync::Arc;

    const W: u32 = 480;
    const H: u32 = 270;
    const WALL: f32 = 4.0;
    const POSTER: f32 = 3.0;

    /// A texture with a detail every three centimetres, another one for each `kind`.
    fn grey(x: f32, y: f32, kind: u32) -> f32 {
        let cell = |ix: i32, iy: i32| (((ix as u32).wrapping_mul(73_856_093) ^ (iy as u32).wrapping_mul(19_349_663) ^ kind.wrapping_mul(83_492_791)).wrapping_mul(2_654_435_761) >> 24) as f32;
        let (u, v) = (x / 0.03, y / 0.03);
        let (ix, iy) = (u.floor(), v.floor());
        let (fx, fy) = (u - ix, v - iy);
        let (ix, iy) = (ix as i32, iy as i32);
        (cell(ix, iy) * (1.0 - fx) + cell(ix + 1, iy) * fx) * (1.0 - fy) + (cell(ix, iy + 1) * (1.0 - fx) + cell(ix + 1, iy + 1) * fx) * fy
    }

    fn on_poster(p: [f32; 3]) -> bool {
        p[0].abs() < 0.7 && (p[1] - 1.5).abs() < 0.5
    }

    fn camera(k: usize) -> Camera {
        Camera::look([k as f32 * 0.2 - 0.6, 1.5 + 0.05 * (k % 3) as f32, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 0.9, W, H)
    }

    /// What pixel (x, y) shows: the surface's depth, and its grey. `mirror`: the poster is a mirror (what it shows lies behind).
    fn seen(c: &Camera, x: f32, y: f32, mirror: bool, moment: u32) -> (f32, f32) {
        let p = c.unproject(x, y, POSTER);
        if on_poster(p) {
            let q = c.unproject(x, y, 6.0);
            return (POSTER, if mirror { grey(q[0], q[1], 2) } else { grey(p[0], p[1], 1 + moment * 7) });
        }
        let p = c.unproject(x, y, WALL);
        (WALL, grey(p[0], p[1], 0))
    }

    /// Seven photos and a depth frame that recorded `recorded` where the poster hangs. `screen`: it shows something else in
    /// every photo.
    fn scene(recorded: f32, mirror: bool, screen: bool) -> Dataset {
        let views = (0..7)
            .map(|k| {
                let c = camera(k);
                let image = (0..W * H).map(|i| (seen(&c, (i % W) as f32, (i / W) as f32, mirror, if screen { k as u32 } else { 0 }).1 as u32) * 0x01_0101 | 0xFF00_0000).collect();
                View { camera: c, image, game_time: k as f32, keyframe: k as i32 }
            })
            .collect();
        let (gw, gh) = (60u32, 30u32);
        let mut grid = DepthGrid { width: gw, height: gh, spacing: 8.0, ..Default::default() };
        grid.pixels = (0..gw * gh).map(|i| [((i % gw) as f32 + 0.5) * 8.0 - 0.5, ((i / gw) as f32 + 0.5) * 9.0 - 0.5]).collect();
        let c = camera(3);
        let depth = grid.pixels.iter().map(|p| if on_poster(c.unproject(p[0], p[1], POSTER)) { recorded } else { WALL }).collect();
        let d = DepthView { camera: c, grid: Arc::new(grid), depth, game_time: 3.0, unknown: Default::default(), decoder_unknown: 0, zero_may_be_unread: false };
        Dataset { dir: Default::default(), views, depth_views: vec![d], faces: None, width: W, height: H, geometry: Geometry::new(W, H, 1), mask: vec![1.0; (W * H) as usize], loaded: Default::default() }
    }

    /// Samples well inside the poster, and well outside.
    fn inside(d: &DepthView) -> (Vec<usize>, Vec<usize>) {
        let at = |i: usize, m: f32| {
            let p = d.camera.unproject(d.grid.pixels[i][0], d.grid.pixels[i][1], POSTER);
            p[0].abs() < 0.7 + m && (p[1] - 1.5).abs() < 0.5 + m
        };
        ((0..d.depth.len()).filter(|&i| at(i, -0.08)).collect(), (0..d.depth.len()).filter(|&i| !at(i, 0.25)).collect())
    }

    #[test]
    fn a_poster_the_depth_texture_leaves_out_gets_the_photos_depth() {
        let mut data = scene(WALL, false, false);
        let s = check(&mut data, &[], &Params::default());
        let d = &data.depth_views[0];
        let (poster, wall) = inside(d);
        let fixed = poster.iter().filter(|&&i| !d.is_unknown(i) && (d.depth[i] - POSTER).abs() < 0.06).count();
        let wrong = poster.iter().filter(|&&i| !d.is_unknown(i) && (d.depth[i] - POSTER).abs() >= 0.2).count();
        assert!(fixed * 100 >= poster.len() * 90 && wrong * 100 <= poster.len() * 3, "{fixed} fixed, {wrong} wrong of {} ({s:?})", poster.len());
        assert!(wall.iter().all(|&i| d.depth[i] == WALL && !d.is_unknown(i)), "the wall beside it stays ({s:?})");
    }

    #[test]
    fn right_depth_stays_on_a_surface_a_mirror_and_a_screen() {
        for (mirror, screen) in [(false, false), (true, false), (false, true)] {
            let mut data = scene(POSTER, mirror, screen);
            let before = data.depth_views[0].depth.clone();
            let s = check(&mut data, &[], &Params::default());
            assert_eq!((s.moved, s.dropped), (0, 0), "mirror {mirror}, screen {screen}: {s:?}");
            assert!(data.depth_views[0].depth == before && s.right > 800, "{s:?}");
        }
        // Even a screen whose recorded depth is the wall's: photos that never match say nothing.
        let mut data = scene(WALL, false, true);
        let s = check(&mut data, &[], &Params::default());
        assert!(s.moved == 0, "{s:?}");
    }

    /// A screen that hangs before the sky, or in a world drawn without depth: recorded as "nothing there".
    #[test]
    fn what_was_recorded_as_nothing_there_is_placed_by_the_photos() {
        let mut data = scene(0.0, false, false);
        data.depth_views[0].depth.fill(0.0);
        let s = check(&mut data, &[], &Params::default());
        let d = &data.depth_views[0];
        let (poster, wall) = inside(d);
        let near = |i: &usize, z: f32| !d.is_unknown(*i) && (d.depth[*i] - z).abs() < 0.12;
        let (a, b) = (poster.iter().filter(|i| near(i, POSTER)).count(), wall.iter().filter(|i| near(i, WALL)).count());
        assert!(a * 10 >= poster.len() * 9 && b * 10 >= wall.len() * 8, "{a} of {}, {b} of {} ({s:?})", poster.len(), wall.len());
        // Zeros nobody may have read are left alone.
        let mut data = scene(0.0, false, false);
        data.depth_views[0].depth.fill(0.0);
        data.depth_views[0].zero_may_be_unread = true;
        assert_eq!(check(&mut data, &[], &Params::default()).samples, 0);
    }

    #[test]
    fn a_session_without_depth_gets_it_from_its_photos() {
        let mut data = scene(WALL, false, false);
        data.depth_views.clear();
        let s = make(&mut data, &[2], 4, 8, &Params::default());
        assert_eq!((s.made, data.depth_views.len()), (4, 4));
        let (mut placed, mut wrong) = (0, 0);
        for d in &data.depth_views {
            for i in 0..d.depth.len() {
                if !d.is_unknown(i) && d.depth[i] > 0.0 {
                    let c = &d.camera;
                    placed += 1;
                    wrong += usize::from((d.depth[i] - seen(c, d.grid.pixels[i][0], d.grid.pixels[i][1], false, 0).0).abs() > 0.15);
                }
            }
        }
        assert!(placed > 4 * 1000 && wrong * 50 < placed, "{wrong} wrong of {placed} ({s:?})");
    }

    #[test]
    fn held_out_keyframes_are_not_looked_at() {
        // Of the seven, two are left: too few to say anything.
        let mut data = scene(WALL, false, false);
        let s = check(&mut data, &[0, 1, 2, 4, 5], &Params::default());
        assert_eq!((s.judged, s.moved), (0, 0));
    }
}
