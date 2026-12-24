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
//! What the depth texture leaves out is often drawn from one side only: from behind, the game shows what lies beyond it. Splats
//! have no back, so the views from behind would tear the poster apart that the views from the front build. Where the photos
//! from behind do not show it, they train on the poster's own look from the front instead of what they show through it
//! ([`one_sided`]): the poster stays, from both sides, and nothing gathers behind it that no view would ever contradict.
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
    /// The held-out keyframes' pixels seen through a one-sided surface leave too (for a score of the rest: examples/eval.rs).
    pub held_out_too: bool,
    /// The least of a surface, square metres within about half a metre, that may be one-sided.
    pub panel: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self { height: 270, sources: 5, contrast: 4.0, right: 0.75, better: 0.8, gain: 0.25, from: 1.045, step: 1.02, most: 6.0, nearest: 0.4, farthest: 60.0, open_step: 1.03, neighbours: 4, reach: 40, wide: 4.0, held_out_too: false, panel: 0.2 }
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
    /// Points of moved surfaces the photos do not show from behind, of those looked at from there; the views (keyframes, rig
    /// faces, depth frames) something was left out of, and how many whole keyframes the pixels left out make.
    pub one_sided: usize,
    pub two_sided: usize,
    /// Points not shown from behind, but not from beside in front either: a curtain or glass, which stays as it is.
    pub veiled: usize,
    pub views_through: usize,
    pub frames_through: f32,
    /// Of those, the ones that show the surface's look from the front instead.
    pub painted: f32,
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
        // Where the patch's middle lands, and how that moves along its two sides: straight over so few pixels.
        let p: [f32; 3] = std::array::from_fn(|a| self.m[a][0] * d[0] + self.m[a][1] * d[1] + self.m[a][2] + self.t[a] * w);
        if p[2] < 1e-3 {
            return None;
        }
        let over = 1.0 / p[2];
        let (u, v) = (p[0] * over, p[1] * over);
        let along = |axis: usize| {
            let q: [f32; 3] = std::array::from_fn(|a| self.m[a][axis] * step[axis] + self.t[a] * w * slope[axis]);
            (c.fx * (q[0] - u * q[2]) * over, c.fy * (q[1] - v * q[2]) * over)
        };
        let ((ax, ay), (bx, by)) = (along(0), along(1));
        let (u, v) = (c.fx * u + c.cx, c.fy * v + c.cy);
        let reach = R as f32;
        let (w1, h1) = ((c.width - 1) as f32, (c.height - 1) as f32);
        let (du, dv) = (reach * (ax.abs() + bx.abs()), reach * (ay.abs() + by.abs()));
        if !(u - du >= 0.0 && v - dv >= 0.0 && u + du < w1 && v + dv < h1) {
            return None;
        }
        let mut out = [0.0f32; PATCH];
        let mut sum = 0.0;
        for (k, o) in out.iter_mut().enumerate() {
            let (i, j) = (((k % SIDE) as i32 - R) as f32, ((k / SIDE) as i32 - R) as f32);
            *o = self.small.at(u + i * ax + j * bx, v + i * ay + j * by);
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

/// The photos' match at inverse depth `w`; no further than the first one when it has less contrast than `least`, nor, when
/// `most` of them must match, than the second that does not (`None` then: of four, a share above 0.6 allows one).
fn agreement(sources: &[Source], d: [f32; 2], w: f32, step: [f32; 2], slope: [f32; 2], least: f32, most: bool) -> Option<Match> {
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
        if most && shown - matching >= 2 {
            return None;
        }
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

/// Depth frames made for a session without any ([`make`]), at most, and the pixels between their samples.
const MADE_FRAMES: usize = 80;
const MADE_SPACING: u32 = 10;

/// [`check`], or [`make`] for a session whose depth says nothing at all.
pub fn apply(data: &mut Dataset, held_out: &[usize], p: &Params) -> Stats {
    let none = data.depth_views.iter().all(|d| (0..d.depth.len()).all(|i| d.is_unknown(i)));
    if none { make(data, held_out, MADE_FRAMES, MADE_SPACING, p) } else { check(data, held_out, p) }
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
    let mut firsts = Vec::with_capacity(checked.len());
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
        firsts.push(c.first);
    }
    if stats.moved > 0 {
        let planes: Vec<Vec<[f32; 3]>> = data.depth_views.par_iter().zip(&marks).map(|(d, m)| (0..m.len()).map(|i| if m[i] == Mark::Moved { plane(d, m, i) } else { [0.0; 3] }).collect()).collect();
        let through: Vec<Vec<usize>> = (0..data.depth_views.len()).into_par_iter().map(|k| seen_through(&data.depth_views, &marks, &planes[k], k)).collect();
        for (d, list) in data.depth_views.iter_mut().zip(through) {
            stats.seen_through += list.len();
            list.into_iter().for_each(|i| d.unknown.insert(i));
        }
        stats.moved -= stats.seen_through;
        one_sided(data, held_out, &marks, &planes, &firsts, &smalls, factor as f32, p, &mut stats);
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
        return Checked { stats, marks: Vec::new(), first: 0 };
    }
    // In a file whose zeros may be samples nobody read, they are no statement to check.
    let known = |d: &DepthView, i: usize| !d.is_unknown(i) && (d.depth[i] > 0.0 || !d.zero_may_be_unread);
    let at_depth = |d: &DepthView, i: usize| if d.depth[i] > 0.0 { d.depth[i] } else { FAR };
    stats.samples = (0..n).filter(|&i| known(d, i)).count();
    if stats.samples == 0 {
        return Checked { stats, marks: Vec::new(), first: 0 };
    }
    // The middle depth of what was hit; a room's when nothing was.
    let mut depths: Vec<f32> = d.depth.iter().copied().filter(|z| *z > 0.0).collect();
    let middle = if depths.len() * 20 < n {
        3.0
    } else {
        let half = depths.len() / 2;
        *depths.select_nth_unstable_by(half, f32::total_cmp).1
    };
    let chosen = choose(&d.camera, d.game_time, middle, views, p.sources);
    let first = chosen.first().copied().unwrap_or(0);
    let sources: Vec<Source> = chosen.into_iter().filter_map(|i| smalls[i].as_ref()).map(|s| Source::new(s, &d.camera)).collect();
    if sources.len() < 3 {
        return Checked { stats, marks: Vec::new(), first: 0 };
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
        let at = |over: f32| agreement(&sources, r, w * over, step, slope, p.contrast, false);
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
            if let Some(m) = agreement(&sources, r, w * over, step, slope, p.contrast, true).filter(|m| m.contrast >= p.contrast && m.share > 0.6 && m.best > best) {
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
            let at = |z: f32| agreement(&sources, r, 1.0 / z, wide, slope, p.contrast, false).filter(|m| m.contrast >= p.contrast).map(|m| m.best);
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
    let mut frame = Checked { stats, marks: vec![Mark::Silent; n], first };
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
    /// The keyframe its samples' patches come from.
    first: usize,
}

/// The grid cell of `d` whose sample lies nearest to pixel (`x`, `y`), when one does. (Grid rows and columns are regular up to a
/// pixel's rounding.)
fn cell(d: &DepthView, x: f32, y: f32) -> Option<usize> {
    let (gw, gh, px) = (d.grid.width as usize, d.grid.height as usize, &d.grid.pixels);
    let (x0, y0, x1, y1) = (px[0][0], px[0][1], px[gw - 1][0], px[(gh - 1) * gw][1]);
    let (a, b) = ((x - x0) / (x1 - x0) * (gw - 1) as f32, (y - y0) / (y1 - y0) * (gh - 1) as f32);
    (a > -0.5 && b > -0.5 && a < gw as f32 - 0.5 && b < gh as f32 - 0.5).then(|| b.round() as usize * gw + a.round() as usize)
}

/// The plane a moved sample lies on, as `n` with `n · P = 1` for its points P in its frame's camera space (`n · P > 1`: behind
/// it), from the moved samples around it; one that faces the camera when too few lie around it.
fn plane(d: &DepthView, marks: &[Mark], i: usize) -> [f32; 3] {
    let (gw, gh, c) = (d.grid.width as usize, d.grid.height as usize, &d.camera);
    let ray = |j: usize| [(d.grid.pixels[j][0] - c.cx) / c.fx, (d.grid.pixels[j][1] - c.cy) / c.fy];
    let (x, y, s, w) = ((i % gw) as i64, (i / gw) as i64, d.grid.step(i) as i64, 1.0 / d.depth[i]);
    let here = ray(i);
    // Least squares of w(x, y) = w0 + a·dx + b·dy.
    let (mut n, mut sx, mut sy, mut sxx, mut sxy, mut syy, mut sw, mut swx, mut swy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for v in -4..=4i64 {
        for u in -4..=4i64 {
            let (a, b) = (x + u * s, y + v * s);
            if a < 0 || b < 0 || a >= gw as i64 || b >= gh as i64 {
                continue;
            }
            let j = b as usize * gw + a as usize;
            if marks[j] != Mark::Moved || (1.0 / d.depth[j] - w).abs() > 0.1 * w {
                continue;
            }
            let q = ray(j);
            let (dx, dy, dw) = (q[0] - here[0], q[1] - here[1], 1.0 / d.depth[j] - w);
            n += 1.0;
            sx += dx;
            sy += dy;
            sxx += dx * dx;
            sxy += dx * dy;
            syy += dy * dy;
            sw += dw;
            swx += dw * dx;
            swy += dw * dy;
        }
    }
    let (cxx, cxy, cyy) = (sxx - sx * sx / n, sxy - sx * sy / n, syy - sy * sy / n);
    let (cwx, cwy) = (swx - sw * sx / n, swy - sw * sy / n);
    let det = cxx * cyy - cxy * cxy;
    if n < 8.0 || det <= 1e-3 * cxx * cyy {
        return [0.0, 0.0, w];
    }
    let (a, b) = ((cwx * cyy - cwy * cxy) / det, (cwy * cxx - cwx * cxy) / det);
    [a, b, w - a * here[0] - b * here[1]]
}

/// Moved samples that more frames look through from the front, at a sample known right or itself moved, than have something
/// there. (From behind, a one-sided surface shows what lies beyond it.)
fn seen_through(views: &[DepthView], marks: &[Vec<Mark>], planes: &[[f32; 3]], frame: usize) -> Vec<usize> {
    let d = &views[frame];
    let others: Vec<usize> = (0..views.len()).filter(|&k| k != frame && marks[k].len() == views[k].depth.len() && views[k].grid.width > 1 && views[k].grid.height > 1).collect();
    // Thirty frames spread over the session say enough.
    let every = others.len().div_ceil(30).max(1);
    let others: Vec<usize> = others.into_iter().step_by(every).collect();
    (0..marks[frame].len())
        .filter(|&i| marks[frame][i] == Mark::Moved)
        .filter(|&i| {
            let p = d.camera.unproject(d.grid.pixels[i][0], d.grid.pixels[i][1], d.depth[i]);
            let n = planes[i];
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
                through += usize::from(z > 1.1 * q[2] && dot(n, seen_from(&d.camera, c)) < 1.0);
            }
            through > there
        })
        .collect()
}

/// Where camera `o` stands, in the space of camera `c`.
fn seen_from(c: &Camera, o: &Camera) -> [f32; 3] {
    let p = o.position();
    std::array::from_fn(|a| dot(c.r[a], p) + c.t[a])
}

/// A point of a moved surface, for the views from behind it.
struct Panel {
    at: [f32; 3],
    /// Towards the side it was seen from, unit length.
    front: [f32; 3],
    /// Half the distance to the next sample, metres.
    radius: f32,
    /// The depth frame and the sample it is, for its patch.
    frame: usize,
    sample: usize,
    plane: [f32; 3],
    /// Which of the flat surfaces it is on.
    flat: usize,
}

/// How far samples may lie off a surface's plane to say where it is, and to be of it all the same, metres: a depth found in
/// photos is off by a few centimetres, at a distance by more.
const OFF: f32 = 0.04;
const NEAR: f32 = 0.25;
/// A flat surface has at least so many points.
const FLAT: usize = 24;

/// How many keyframes are asked how a surface looks at one place.
const PHOTOS: usize = 5;

/// A flat surface found in the moved samples.
struct Flat {
    at: [f32; 3],
    front: [f32; 3],
    /// Where on it samples lie, in cells of 10 cm.
    cells: std::collections::HashSet<[i32; 3]>,
}

impl Flat {
    fn cell(p: [f32; 3]) -> [i32; 3] {
        p.map(|x| (x / 0.1).floor() as i32)
    }

    /// How far before the plane a point lies.
    fn off(&self, p: [f32; 3]) -> f32 {
        (0..3).map(|k| (p[k] - self.at[k]) * self.front[k]).sum()
    }

    /// The point of the surface before or behind which `p` lies, if it is one of its own.
    fn onto(&self, p: [f32; 3]) -> Option<[f32; 3]> {
        let off = self.off(p);
        let q: [f32; 3] = std::array::from_fn(|k| p[k] - off * self.front[k]);
        let c = Self::cell(q);
        (off.abs() < NEAR && (0..27).any(|k| self.cells.contains(&[c[0] + k % 3 - 1, c[1] + k / 3 % 3 - 1, c[2] + k / 9 - 1]))).then_some(q)
    }
}

/// The flat surfaces the points lie on, the largest first. What lies close before or behind one and faces the same way is the
/// same surface, measured less well.
fn flats(points: &[Panel]) -> Vec<Flat> {
    use crate::camera::{cross, normalize};
    let on = |q: &Panel, at: [f32; 3], n: [f32; 3]| {
        let d: [f32; 3] = std::array::from_fn(|k| q.at[k] - at[k]);
        dot(d, n).abs() < OFF && dot(q.front, n) > 0.9 && dot(d, d) < 9.0
    };
    let mut left: Vec<&Panel> = points.iter().collect();
    let mut out: Vec<Flat> = Vec::new();
    while left.len() >= FLAT {
        let seeds: Vec<&Panel> = left.iter().step_by(left.len().div_ceil(64)).copied().collect();
        // (Of as many, the first: the same from run to run.)
        let counts: Vec<usize> = seeds.par_iter().map(|s| left.iter().filter(|q| on(q, s.at, s.front)).count()).collect();
        let Some(best) = (0..seeds.len()).max_by_key(|&k| (counts[k], std::cmp::Reverse(k))).filter(|&k| counts[k] >= FLAT) else { break };
        let (mut n, mut at) = (seeds[best].front, seeds[best].at);
        // Least squares of the height over the plane, from the points on it, and again from those on the better one.
        for _ in 0..4 {
            let of: Vec<[f32; 3]> = left.iter().filter(|q| on(q, at, n)).map(|q| q.at).collect();
            if of.len() < FLAT {
                break;
            }
            let m = of.len() as f32;
            let mean: [f32; 3] = std::array::from_fn(|k| of.iter().map(|p| p[k] - at[k]).sum::<f32>() / m + at[k]);
            let u = normalize(cross(n, if n[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }));
            let v = cross(n, u);
            let (mut uu, mut uv, mut vv, mut ud, mut vd) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for p in &of {
                let d: [f32; 3] = std::array::from_fn(|k| p[k] - mean[k]);
                let (a, b, h) = (dot(d, u), dot(d, v), dot(d, n));
                uu += a * a;
                uv += a * b;
                vv += b * b;
                ud += a * h;
                vd += b * h;
            }
            at = mean;
            let det = uu * vv - uv * uv;
            if det > 1e-3 * uu * vv {
                let (a, b) = ((ud * vv - vd * uv) / det, (vd * uu - ud * uv) / det);
                n = normalize(std::array::from_fn(|k| n[k] - a * u[k] - b * v[k]));
            }
        }
        let mut flat = Flat { at, front: n, cells: Default::default() };
        let cells: Vec<[i32; 3]> = left.iter().filter(|q| on(q, at, n)).map(|q| Flat::cell(std::array::from_fn(|k| q.at[k] - flat.off(q.at) * n[k]))).collect();
        if cells.len() < FLAT {
            break;
        }
        flat.cells.extend(cells);
        left.retain(|q| !(dot(q.front, n) > 0.8 && flat.onto(q.at).is_some()));
        out.push(flat);
    }
    out
}

/// Pixels across a cell of the maps of what lies in front of what.
const CELL: f32 = 8.0;

/// Per cell of a view, the nearest thing the depth frames nearest to it recorded there (infinite where they say nothing).
struct Map {
    width: usize,
    height: usize,
    near: Vec<f32>,
    /// Which point that is.
    who: Vec<u32>,
}

impl Map {
    fn new(c: &Camera) -> Self {
        let (width, height) = ((c.width as f32 / CELL).ceil() as usize, (c.height as f32 / CELL).ceil() as usize);
        Self { width, height, near: vec![f32::INFINITY; width * height], who: vec![u32::MAX; width * height] }
    }

    /// Lowers the cells within `radius` pixels of pixel (`u`, `v`), its own at least, to `z`.
    fn lower(&mut self, u: f32, v: f32, radius: f32, z: f32, who: usize) {
        let span = |at: f32, n: usize| {
            let (a, b) = (((at - radius) / CELL).floor().max(0.0), ((at + radius) / CELL).floor().min(n as f32 - 1.0));
            (a <= b).then_some(a as usize..=b as usize)
        };
        let (Some(xs), Some(ys)) = (span(u, self.width), span(v, self.height)) else { return };
        for y in ys {
            for x in xs.clone() {
                let c = y * self.width + x;
                if z < self.near[c] {
                    (self.near[c], self.who[c]) = (z, who as u32);
                }
            }
        }
    }

    fn at(&self, u: f32, v: f32) -> Option<f32> {
        (u >= 0.0 && v >= 0.0).then(|| ((u / CELL) as usize, (v / CELL) as usize)).filter(|(x, y)| *x < self.width && *y < self.height).map(|(x, y)| self.near[y * self.width + x])
    }

    /// Fills the cells between two others of a row or a column that lie no more than `gap` metres apart, across and in depth: a
    /// surface's plain parts, which have few points.
    fn close(&mut self, fx: f32, gap: f32) {
        let (w, h) = (self.width, self.height);
        let mut fill: Vec<(usize, f32, u32)> = Vec::new();
        for (lines, along, across) in [(h, w, false), (w, h, true)] {
            for line in 0..lines {
                let cell = |k: usize| if across { k * w + line } else { line * w + k };
                let mut last: Option<usize> = None;
                for k in 0..along {
                    let z = self.near[cell(k)];
                    if !z.is_finite() {
                        continue;
                    }
                    if let Some(from) = last.replace(k).filter(|from| k - from > 1) {
                        let (a, n) = (self.near[cell(from)], (k - from) as f32);
                        if (z - a).abs() < gap && n * CELL * z.min(a) / fx < gap {
                            for m in from + 1..k {
                                let t = (m - from) as f32 / n;
                                fill.push((cell(m), 1.0 / ((1.0 - t) / a + t / z), self.who[cell(if t < 0.5 { from } else { k })]));
                            }
                        }
                    }
                }
            }
        }
        for (cell, z, who) in fill {
            if z < self.near[cell] {
                (self.near[cell], self.who[cell]) = (z, who);
            }
        }
    }

    /// What the three depth frames that look most like `c` hit, as `c` sees it; not the backs of moved surfaces, which it may
    /// not see.
    fn recorded(c: &Camera, depth_views: &[DepthView], planes: &[Vec<[f32; 3]>]) -> Self {
        let mut map = Self::new(c);
        let here = c.position();
        let far = |d: &DepthView| {
            let p = d.camera.position();
            (0..3).map(|k| (p[k] - here[k]).powi(2)).sum::<f32>().sqrt() + (1.0 - dot(d.camera.r[2], c.r[2])) * 2.0
        };
        let mut order: Vec<(f32, usize)> = depth_views.iter().enumerate().map(|(k, d)| (far(d), k)).collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(_, k) in order.iter().take(3) {
            let d = &depth_views[k];
            let eye = seen_from(&d.camera, c);
            for i in 0..d.depth.len() {
                if d.depth[i] <= 0.0 || d.is_unknown(i) || planes[k].get(i).is_some_and(|n| dot(*n, eye) > 1.0) {
                    continue;
                }
                let p = d.camera.unproject(d.grid.pixels[i][0], d.grid.pixels[i][1], d.depth[i]);
                if let Some((u, v, z)) = c.project(p).filter(|q| q.2 > 0.1) {
                    let radius = d.grid.spacing * d.grid.step(i) as f32 / 2.0 * d.depth[i] / d.camera.fx * c.fx / z;
                    map.lower(u, v, radius.min(4.0 * CELL), z, i);
                }
            }
        }
        map
    }
}

/// How far a surface may lie before what was recorded and still be the same, of its depth.
const SAME: f32 = 0.05;

/// About how many keyframes are asked what they show of a moved surface from the front.
const FRONT_VIEWS: usize = 60;

/// Leaves out what views from behind see through moved surfaces the photos do not show from there (the module's comment): the
/// pixels of keyframes and rig faces (as crate::wearer leaves out the wearer), and the samples of depth frames.
#[allow(clippy::too_many_arguments)]
fn one_sided(data: &mut Dataset, held_out: &[usize], marks: &[Vec<Mark>], planes: &[Vec<[f32; 3]>], firsts: &[usize], smalls: &[Option<Small>], spacing: f32, p: &Params, stats: &mut Stats) {
    use std::collections::HashMap;
    // One point in each 4 cm: the frames say most of them many times.
    let mut points: HashMap<[i32; 3], Panel> = HashMap::new();
    for (frame, d) in data.depth_views.iter().enumerate() {
        for sample in 0..marks[frame].len() {
            if marks[frame][sample] != Mark::Moved || d.is_unknown(sample) {
                continue;
            }
            let at = d.camera.unproject(d.grid.pixels[sample][0], d.grid.pixels[sample][1], d.depth[sample]);
            let radius = d.grid.spacing * d.grid.step(sample) as f32 / 2.0 * d.depth[sample] / d.camera.fx;
            let key = at.map(|x| (x / 0.04).floor() as i32);
            if points.get(&key).is_none_or(|q| q.radius > radius) {
                points.insert(key, Panel { at, front: [0.0; 3], radius, frame, sample, plane: [0.0; 3], flat: 0 });
            }
        }
    }
    let mut points: Vec<Panel> = points.into_values().collect();
    // (A map's order changes from run to run.)
    points.sort_unstable_by_key(|q| (q.frame, q.sample));
    points.par_iter_mut().for_each(|q| {
        let d = &data.depth_views[q.frame];
        q.plane = planes[q.frame][q.sample];
        let c = &d.camera;
        let n: [f32; 3] = std::array::from_fn(|a| -(0..3).map(|k| c.r[k][a] * q.plane[k]).sum::<f32>());
        q.front = crate::camera::normalize(n);
    });
    // One sample's plane is rough: a surface faces where most of its samples within a hand or two do, and one that agrees
    // with few of them says nothing.
    let near = |q: &Panel| q.at.map(|x| (x / 0.1).floor() as i32);
    let mut faces: HashMap<[i32; 3], Vec<[f32; 3]>> = HashMap::new();
    for q in &points {
        faces.entry(near(q)).or_default().push(q.front);
    }
    let agreed: Vec<Option<[f32; 3]>> = points
        .par_iter()
        .map(|q| {
            let c = near(q);
            let around: Vec<[f32; 3]> = (0..27).filter_map(|k| faces.get(&[c[0] + k % 3 - 1, c[1] + k / 3 % 3 - 1, c[2] + k / 9 - 1])).flatten().copied().collect();
            let with = |n: [f32; 3]| around.iter().filter(move |m| dot(n, **m) > 0.8);
            let best = around.iter().step_by(around.len().div_ceil(24)).max_by_key(|n| with(**n).count())?;
            let sum = with(*best).fold([0.0; 3], |a, m| [a[0] + m[0], a[1] + m[1], a[2] + m[2]]);
            (with(*best).count() * 2 > around.len() && around.len() >= 4).then(|| crate::camera::normalize(sum))
        })
        .collect();
    let mut agreed = agreed.into_iter();
    points.retain_mut(|q| match agreed.next().flatten() {
        Some(front) => {
            q.front = front;
            true
        }
        None => false,
    });
    let behind = |q: &Panel, eye: [f32; 3]| (0..3).map(|k| (eye[k] - q.at[k]) * q.front[k]).sum::<f32>() < -0.05;
    // In front, seen at an angle of 15 degrees or more to where it was found from, and not along it.
    let beside = |q: &Panel, eye: [f32; 3]| {
        let from = data.depth_views[q.frame].camera.position();
        let [a, b] = [from, eye].map(|e| crate::camera::normalize(std::array::from_fn(|k| e[k] - q.at[k])));
        dot(b, q.front) > 0.35 && dot(a, b) < 0.966
    };
    // Does a photo show the point where it is, as the keyframe it was found from does? (None: too plain to tell, or outside.)
    let shows = |q: &Panel, small: &Small| -> Option<bool> {
        let d = &data.depth_views[q.frame];
        let (c, first) = (&d.camera, smalls[firsts[q.frame]].as_ref()?);
        let at = d.grid.pixels[q.sample];
        let (ray, w) = ([(at[0] - c.cx) / c.fx, (at[1] - c.cy) / c.fy], 1.0 / d.depth[q.sample]);
        let step = [spacing / c.fx, spacing / c.fy];
        let slope = [q.plane[0] / w * step[0], q.plane[1] / w * step[1]];
        let (a, contrast) = Source::new(first, c).patch(ray, w, step, slope)?;
        if contrast < p.contrast {
            return None;
        }
        let seen = Source::new(small, c);
        let alike = |k: f32| seen.patch(ray, w * k, step, slope).map(|(b, _)| a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>());
        // (From well beside, the steps the depth was found in are pixels. More tries, more chance matches: a better one is asked.)
        Some(alike(1.0)? >= 0.6 || [0.98, 0.99, 1.01, 1.02].into_iter().filter_map(alike).any(|m| m >= 0.8))
    };
    // From behind, does a keyframe that has nothing before the point show it there? And from the front, from well beside
    // where it was found? A sheer curtain shows what lies beyond it too, which is something else from every side: only what
    // the front views agree on can be missing from behind. (hidden, shown, hidden from the front, shown from the front)
    let every = data.views.len().div_ceil(FRONT_VIEWS).max(1);
    let depth_views = &data.depth_views;
    let votes: Vec<[u32; 4]> = data
        .views
        .par_iter()
        .zip(smalls)
        .enumerate()
        .filter_map(|(k, (v, s))| s.as_ref().map(|s| (k, v, s)))
        .fold(
            || vec![[0u32; 4]; points.len()],
            |mut votes, (k, v, small)| {
                let eye = v.camera.position();
                let mut map = None;
                for (q, vote) in points.iter().zip(&mut votes) {
                    let back = behind(q, eye);
                    if !back && (k % every != 0 || !beside(q, eye)) {
                        continue;
                    }
                    let Some((x, y, z)) = v.camera.project(q.at).filter(|k| k.2 > 0.1 && k.0 >= 0.0 && k.1 >= 0.0 && k.0 < v.camera.width as f32 && k.1 < v.camera.height as f32) else { continue };
                    let map: &Map = map.get_or_insert_with(|| Map::recorded(&v.camera, depth_views, planes));
                    if map.at(x, y).is_some_and(|near| near * (1.0 + SAME) < z) {
                        continue;
                    }
                    if let Some(shown) = shows(q, small) {
                        vote[2 * usize::from(!back) + usize::from(shown)] += 1;
                    }
                }
                votes
            },
        )
        .reduce(|| vec![[0; 4]; points.len()], |mut a, b| {
            a.iter_mut().zip(b).for_each(|(x, y)| (0..4).for_each(|k| x[k] += y[k]));
            a
        });
    // A poster is one thing: its plain parts go by what is said within half a metre, of what faces the same way (a surface
    // that is not there, beside a poster that is, has to be seen itself).
    type Said = ([f32; 3], [u32; 4], f32);
    let place = |q: &Panel| q.at.map(|x| (x / 0.25).floor() as i32);
    let mut said: HashMap<[i32; 3], Vec<Said>> = HashMap::new();
    let mut covers = HashMap::new();
    for (q, v) in points.iter().zip(&votes) {
        let sides = said.entry(place(q)).or_default();
        let side = sides.iter().position(|s| dot(s.0, q.front) > 0.9).unwrap_or(sides.len());
        if side == sides.len() {
            sides.push((q.front, [0; 4], 0.0));
        }
        let s = &mut sides[side];
        (0..4).for_each(|k| s.1[k] += v[k]);
        // (What its sample stands for; frames that overlap say a surface once.)
        let (all, own) = (covers.entry(near(q)).or_insert(0.0f32), (2.0 * q.radius).powi(2));
        s.2 += own.min(0.01 - *all).max(0.0);
        *all += own;
    }
    let around = |q: &Panel| {
        let c = place(q);
        let mut sum = ([0; 4], 0.0);
        for k in 0..125 {
            for s in said.get(&[c[0] + k % 5 - 2, c[1] + k / 5 % 5 - 2, c[2] + k / 25 - 2]).into_iter().flatten().filter(|s| dot(s.0, q.front) > 0.8) {
                (0..4).for_each(|k| sum.0[k] += s.1[k]);
                sum.1 += s.2;
            }
        }
        sum
    };
    let fronts: Vec<([f32; 3], [f32; 3], f32)> = points.iter().map(|q| (q.at, q.front, q.radius)).collect();
    let mut flats = flats(&points);
    // The depths a plane goes through are a centimetre or two off, all the same way at times; the photos say to a few
    // millimetres where it is: there, what one shows of it is what the others show.
    let sharpen = |flat: &mut Flat| {
        let on: Vec<&Panel> = points.iter().filter(|q| dot(q.front, flat.front) > 0.8 && flat.onto(q.at).is_some()).collect();
        let mut count: HashMap<usize, usize> = HashMap::new();
        on.iter().for_each(|q| *count.entry(firsts[q.frame]).or_default() += 1);
        let mut views: Vec<(usize, usize)> = count.into_iter().map(|(view, n)| (n, view)).collect();
        views.sort_unstable_by(|a, b| b.cmp(a));
        let some: Vec<&Panel> = on.iter().step_by(on.len().div_ceil(300).max(1)).copied().collect();
        let score = |at: [f32; 3], n: [f32; 3]| -> (f32, usize) {
            some.par_iter()
                .map(|q| {
                    let mut sum = (0.0f32, 0usize);
                    let d = &depth_views[q.frame];
                    let (c, Some(first)) = (&d.camera, smalls[firsts[q.frame]].as_ref()) else { return sum };
                    let side: [f32; 3] = std::array::from_fn(|a| dot(c.r[a], n));
                    let far = dot(n, at) + dot(side, c.t);
                    let plane = side.map(|x| x / far);
                    let pixel = d.grid.pixels[q.sample];
                    let ray = [(pixel[0] - c.cx) / c.fx, (pixel[1] - c.cy) / c.fy];
                    let w = plane[0] * ray[0] + plane[1] * ray[1] + plane[2];
                    if w <= 0.05 {
                        return sum;
                    }
                    let step = [spacing / c.fx, spacing / c.fy];
                    let slope = [plane[0] / w * step[0], plane[1] / w * step[1]];
                    let Some((a, contrast)) = Source::new(first, c).patch(ray, w, step, slope) else { return sum };
                    if contrast < p.contrast {
                        return sum;
                    }
                    for small in views.iter().take(PHOTOS + 3).filter(|(_, v)| *v != firsts[q.frame]).filter_map(|(_, v)| smalls[*v].as_ref()) {
                        if let Some((b, _)) = Source::new(small, c).patch(ray, w, step, slope) {
                            // (What stands before it in one of the photos says nothing, wherever the plane is.)
                            sum.0 += a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>().max(0.3);
                            sum.1 += 1;
                        }
                    }
                    sum
                })
                .reduce(|| (0.0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
        };
        let mean = |(sum, n): (f32, usize)| if n < 50 { 0.0 } else { sum / n as f32 };
        let (mut at, mut n) = (flat.at, flat.front);
        let u = crate::camera::normalize(crate::camera::cross(n, if n[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }));
        let v = crate::camera::cross(n, u);
        let (mut best, mut by) = (mean(score(at, n)), 0.02f32);
        while by > 0.001 {
            let mut better = false;
            for (off, a, b) in [(by, 0.0, 0.0), (-by, 0.0, 0.0), (0.0, by, 0.0), (0.0, -by, 0.0), (0.0, 0.0, by), (0.0, 0.0, -by)] {
                let to: [f32; 3] = std::array::from_fn(|k| at[k] + off * n[k]);
                let turned = crate::camera::normalize(std::array::from_fn(|k| n[k] + a * u[k] + b * v[k]));
                let s = mean(score(to, turned));
                if s > best + 1e-4 {
                    (at, n, best, better) = (to, turned, s, true);
                }
            }
            if !better {
                by /= 2.0;
            }
        }
        // (Where its samples lie, on the plane as it is now.)
        *flat = Flat { at, front: n, cells: Default::default() };
        flat.cells = on.iter().map(|q| Flat::cell(std::array::from_fn(|k| q.at[k] - flat.off(q.at) * n[k]))).collect();
    };
    flats.iter_mut().for_each(sharpen);
    let one: Vec<Panel> = points
        .into_iter()
        .filter(|q| {
            let ([hidden, shown, veiled, solid], area) = around(q);
            // A surface of some size: a few samples moved by chance show from nowhere else either.
            let only = hidden >= 8 && hidden > 3 * shown && solid >= 8 && solid > veiled && area >= p.panel;
            stats.one_sided += usize::from(only);
            stats.two_sided += usize::from(!only && shown >= 8);
            stats.veiled += usize::from(!only && hidden >= 8 && hidden > 3 * shown && area >= p.panel);
            only
        })
        // (On the surface itself, for what is painted from two samples side by side to meet.)
        .filter_map(|mut q| {
            q.flat = flats.iter().position(|f| dot(q.front, f.front) > 0.8 && f.onto(q.at).is_some())?;
            (q.at, q.front) = (flats[q.flat].onto(q.at)?, flats[q.flat].front);
            Some(q)
        })
        .collect();
    if one.is_empty() {
        return;
    }
    // Per camera, the cells one-sided points seen from behind cover, at the points' depth.
    // (With the camera's photo: what it shows within half a metre is seen from its front, whatever the points' direction
    // says, and covers nothing.)
    let covered = |c: &Camera, photo: Option<&dyn Fn() -> Small>| -> Option<Map> {
        let eye = c.position();
        let place = |q: &Panel| q.at.map(|x| (x / 0.5).floor() as i32);
        let mut said: HashMap<[i32; 3], [u32; 2]> = HashMap::new();
        let mut small = None;
        if let Some(photo) = photo {
            for q in one.iter().filter(|q| behind(q, eye) && c.project(q.at).is_some_and(|k| k.2 > 0.3 && k.0 >= 0.0 && k.1 >= 0.0 && k.0 < c.width as f32 && k.1 < c.height as f32)) {
                if let Some(shown) = shows(q, small.get_or_insert_with(photo)) {
                    said.entry(place(q)).or_default()[usize::from(shown)] += 1;
                }
            }
        }
        let mut map: Option<Map> = None;
        for (k, q) in one.iter().enumerate().filter(|(_, q)| behind(q, eye) && said.get(&place(q)).is_none_or(|[hidden, shown]| 2 * shown < *hidden)) {
            // (Right at the lens, a few points would cover the picture.)
            let Some((u, v, z)) = c.project(q.at).filter(|k| k.2 > 0.3) else { continue };
            // (A cell more than its own, for the points' gaps and the poster's edge.)
            let radius = q.radius.max(0.03) * c.fx / z + CELL / 2.0;
            if u + radius < 0.0 || v + radius < 0.0 || u - radius >= c.width as f32 || v - radius >= c.height as f32 {
                continue;
            }
            map.get_or_insert_with(|| Map::new(c)).lower(u, v, radius, z, k);
        }
        if let Some(map) = &mut map {
            map.close(c.fx, 0.5);
        }
        map
    };
    let (mask, width, factor) = (&data.mask, data.width as usize, spacing as usize);
    // The keyframes most of a surface was found from.
    let photos: Vec<Vec<usize>> = (0..flats.len())
        .map(|k| {
            let mut count: HashMap<usize, usize> = HashMap::new();
            one.iter().filter(|q| q.flat == k).for_each(|q| *count.entry(firsts[q.frame]).or_default() += 1);
            let mut of: Vec<(usize, usize)> = count.into_iter().map(|(view, n)| (n, view)).collect();
            of.sort_unstable_by(|a, b| b.cmp(a));
            of.into_iter().take(PHOTOS).map(|(_, view)| view).collect()
        })
        .collect();
    // What camera `c` would see at pixel (`x`, `y`) if `q`'s surface had a back that looks like its front: the keyframe it was
    // found from says, or the others when it has something else there than they do (somebody stood before it).
    let look = |views: &[View], q: &Panel, c: &Camera, x: f32, y: f32| -> Option<u32> {
        let (eye, ahead) = (c.position(), c.unproject(x, y, 1.0));
        let ray: [f32; 3] = std::array::from_fn(|k| ahead[k] - eye[k]);
        let t = (0..3).map(|k| (q.at[k] - eye[k]) * q.front[k]).sum::<f32>() / dot(ray, q.front);
        let p: [f32; 3] = std::array::from_fn(|k| eye[k] + ray[k] * t);
        if !(t > 0.0 && (0..3).map(|k| (p[k] - q.at[k]).powi(2)).sum::<f32>() < 0.04) {
            return None;
        }
        let of = |view: usize| -> Option<[f32; 3]> {
            let from = &views[view];
            let (u, v, _) = from.camera.project(p)?;
            if !(u >= 0.0 && v >= 0.0 && u < (width - 1) as f32 && v < (from.image.len() / width - 1) as f32) {
                return None;
            }
            let (fu, fv, at) = (u.fract(), v.fract(), v as usize * width + u as usize);
            let corners = [(at, (1.0 - fu) * (1.0 - fv)), (at + 1, fu * (1.0 - fv)), (at + width, (1.0 - fu) * fv), (at + width + 1, fu * fv)];
            if corners.iter().any(|&(i, _)| mask[i] <= 0.5 || crate::wearer::is_out(from.image[i])) {
                return None;
            }
            Some([0, 8, 16].map(|shift| corners.iter().map(|&(i, w)| (from.image[i] >> shift & 0xFF) as f32 * w).sum::<f32>()))
        };
        let own = of(firsts[q.frame]);
        let mut all = [[0.0f32; 3]; PHOTOS];
        let mut n = 0;
        for c in photos[q.flat].iter().filter_map(|&view| of(view)) {
            all[n] = c;
            n += 1;
        }
        let middle: [f32; 3] = std::array::from_fn(|k| {
            let mut of: [f32; PHOTOS] = std::array::from_fn(|i| all[i][k]);
            of[..n].sort_unstable_by(f32::total_cmp);
            of[n / 2]
        });
        let c = match own {
            Some(own) if n < 3 || own.iter().zip(&middle).all(|(a, b)| (a - b).abs() < 40.0) => own,
            _ if n > 0 => middle,
            _ => return None,
        };
        Some(0xFF00_0000 | c[0].round() as u32 | (c[1].round() as u32) << 8 | (c[2].round() as u32) << 16)
    };
    // The pixels of a view that change, and to what (alpha 0: left out).
    let through = |views: &[View], v: &View, mask: Option<&[f32]>| -> Vec<(u32, u32)> {
        let every: Vec<f32>;
        let seen = match mask {
            Some(m) => m,
            None => {
                every = vec![1.0; v.image.len()];
                &every
            }
        };
        let Some(front) = covered(&v.camera, Some(&|| Small::new(v, seen, factor))) else { return Vec::new() };
        let mut recorded = Map::recorded(&v.camera, depth_views, planes);
        // (The frames nearest to this photo may have the wall behind a surface it sees the front of: any frame's word counts.)
        let (c, eye) = (&v.camera, v.camera.position());
        for (at, front, radius) in &fronts {
            if (0..3).map(|k| (eye[k] - at[k]) * front[k]).sum::<f32>() > 0.05 {
                if let Some((x, y, z)) = c.project(*at).filter(|q| q.2 > 0.1) {
                    recorded.lower(x, y, radius.max(0.03) * c.fx / z, z, 0);
                }
            }
        }
        let width = v.camera.width as usize;
        let scene = |i: usize| mask.is_none_or(|m| m[i] > 0.5) && !crate::wearer::is_out(v.image[i]);
        // A view with no pixel left would no longer be one of the session's (crate::train::held_out_views), and every
        // later one would change places between training and the score: its last pixel stays.
        let last = (0..v.image.len()).rev().find(|&i| scene(i));
        let mut out = Vec::new();
        for (i, pixel) in v.image.iter().enumerate() {
            let cell = (i / width) / CELL as usize * front.width + (i % width) / CELL as usize;
            if front.near[cell] < recorded.near[cell] * (1.0 - SAME) && scene(i) {
                // (A score leaves them out: the game shows something else there.)
                let to = if p.held_out_too { None } else { look(views, &one[front.who[cell] as usize], &v.camera, (i % width) as f32, (i / width) as f32) };
                if to.is_some() || Some(i) != last {
                    out.push((i as u32, to.unwrap_or(pixel & 0x00FF_FFFF)));
                }
            }
        }
        out
    };
    let mut shares = Vec::new();
    let mut painted = 0.0;
    let mut note = |list: &[(u32, u32)], pixels: usize| {
        shares.push(list.len() as f32 / pixels as f32);
        painted += list.iter().filter(|(_, to)| !crate::wearer::is_out(*to)).count() as f32 / pixels as f32;
    };
    // A few at a time: a list may be twice a picture.
    let of: Vec<usize> = (0..data.views.len()).filter(|i| p.held_out_too || held_out.binary_search(i).is_err()).collect();
    for some in of.chunks(16) {
        let lists: Vec<Vec<(u32, u32)>> = some.par_iter().map(|&i| through(&data.views, &data.views[i], Some(mask))).collect();
        for (&i, list) in some.iter().zip(&lists) {
            note(list, data.views[i].image.len());
            list.iter().for_each(|&(at, to)| data.views[i].image[at as usize] = to);
        }
    }
    for some in data.faces.iter_mut().flat_map(|f| f.views.chunks_mut(64)) {
        let lists: Vec<Vec<(u32, u32)>> = some.par_iter().map(|v| through(&data.views, v, None)).collect();
        for (v, list) in some.iter_mut().zip(&lists) {
            note(list, v.image.len());
            list.iter().for_each(|&(at, to)| v.image[at as usize] = to);
        }
    }
    let samples: Vec<Vec<usize>> = depth_views
        .par_iter()
        .map(|d| {
            let Some(front) = covered(&d.camera, None) else { return Vec::new() };
            let far = |i: usize| if d.depth[i] > 0.0 { d.depth[i] } else { FAR };
            (0..d.depth.len()).filter(|&i| !d.is_unknown(i) && front.at(d.grid.pixels[i][0], d.grid.pixels[i][1]).is_some_and(|z| z < far(i) * (1.0 - SAME))).collect()
        })
        .collect();
    stats.views_through = shares.iter().filter(|s| **s > 0.0).count() + samples.iter().filter(|s| !s.is_empty()).count();
    stats.frames_through = shares.iter().sum();
    stats.painted = painted;
    for (d, list) in data.depth_views.iter_mut().zip(samples) {
        list.into_iter().for_each(|i| d.unknown.insert(i));
    }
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

    /// The poster seen from beside and from behind: from there the photos show the wall on the other side of the room, or
    /// the poster's back. `veil`: a sheer curtain, which looks otherwise from beside it.
    fn with_views_from_behind(two_sided: bool, veil: bool) -> (Dataset, usize) {
        let mut data = scene(WALL, false, false);
        for (k, x) in [-1.8f32, -1.5, 1.5, 1.8].into_iter().enumerate() {
            let c = Camera::look([x, 1.5, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 0.9, W, H);
            let image = (0..W * H).map(|i| (seen(&c, (i % W) as f32, (i / W) as f32, false, if veil { k as u32 + 1 } else { 0 }).1 as u32) * 0x01_0101 | 0xFF00_0000).collect();
            data.views.push(View { camera: c, image, game_time: 7.0 + k as f32 * 0.5, keyframe: 7 + k as i32 });
        }
        let front = data.views.len();
        for k in 0..6 {
            let c = Camera::look([k as f32 * 0.2 - 0.5, 1.5, 3.9], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], 0.9, W, H);
            let image = (0..W * H)
                .map(|i| {
                    let (x, y) = ((i % W) as f32, (i / W) as f32);
                    let p = c.unproject(x, y, 3.9 - POSTER);
                    let q = c.unproject(x, y, 5.0);
                    (if two_sided && on_poster(p) { grey(p[0], p[1], 1) } else { grey(q[0], q[1], 3) }) as u32 * 0x01_0101 | 0xFF00_0000
                })
                .collect();
            data.views.push(View { camera: c, image, game_time: 20.0 + k as f32, keyframe: 20 + k });
        }
        (data, front)
    }

    #[test]
    fn what_shows_through_a_one_sided_poster_from_behind_is_left_out() {
        let (mut data, front) = with_views_from_behind(false, false);
        let before: Vec<Vec<u32>> = data.views[front..].iter().map(|v| v.image.clone()).collect();
        let s = check(&mut data, &[], &Params::default());
        assert!(s.one_sided > 100 && s.two_sided == 0 && s.painted > 0.8 * s.frames_through, "{s:?}");
        let out = |v: &View, on: bool| {
            let c = v.camera;
            let of: Vec<bool> = (0..W * H)
                .filter(|i| {
                    let (x, y) = ((i % W) as f32, (i / W) as f32);
                    let p = c.unproject(x, y, if c.position()[2] > POSTER { 3.9 - POSTER } else { POSTER });
                    let m = if on { -0.1 } else { 0.15 };
                    (p[0].abs() < 0.7 + m && (p[1] - 1.5).abs() < 0.5 + m) == on
                })
                .map(|i| {
                    // The poster's look from the front, mirrored, or nothing: not the wall beyond it.
                    let pixel = v.image[i as usize];
                    let p = c.unproject((i % W) as f32, (i / W) as f32, 3.9 - POSTER);
                    if on && !crate::wearer::is_out(pixel) { (pixel as u8 as f32 - grey(p[0], p[1], 1)).abs() < 60.0 } else { on || pixel != before[v.keyframe as usize - 20][i as usize] }
                })
                .collect();
            of.iter().filter(|o| **o).count() as f32 / of.len().max(1) as f32
        };
        for v in &data.views[front..] {
            assert!(out(v, true) > 0.9 && out(v, false) < 0.05, "{} of the poster, {} beside it", out(v, true), out(v, false));
        }
        assert!(data.views[..front].iter().all(|v| v.image.iter().all(|p| !crate::wearer::is_out(*p))), "the views from the front stay whole");
        // A view that sees nothing but its back stays one of the session's, and the held-out ones the same.
        let (mut data, _) = with_views_from_behind(false, false);
        let near = Camera::look([0.0, 1.5, POSTER + 0.4], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], 0.9, W, H);
        data.views.push(View { camera: near, image: vec![0xFF80_8080; (W * H) as usize], game_time: 40.0, keyframe: 40 });
        let held = crate::train::held_out_views(&data, 4);
        // (Left out rather than painted, as for a score.)
        check(&mut data, &[], &Params { held_out_too: true, ..Default::default() });
        let left = data.views.last().map(|v| v.image.iter().filter(|p| !crate::wearer::is_out(**p)).count());
        assert!(left.is_some_and(|n| n > 0 && n < (W * H) as usize / 20), "{left:?} pixels left");
        assert_eq!(crate::train::held_out_views(&data, 4), held);
        // One with a back shows it.
        let (mut data, _) = with_views_from_behind(true, false);
        let s = check(&mut data, &[], &Params::default());
        assert!(s.one_sided == 0 && s.two_sided > 100 && s.views_through == 0, "{s:?}");
        // What looks otherwise from every side is no poster: all views keep what they see through it.
        let (mut data, _) = with_views_from_behind(false, true);
        let s = check(&mut data, &[], &Params::default());
        assert!(s.moved > 100 && s.one_sided == 0 && s.veiled > 100 && s.views_through == 0, "{s:?}");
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
