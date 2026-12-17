//! Aero Shards 2 (`aero-shards-2`): Aero Shards as react-bits draws it today (`AeroShards.jsx`, batch 1129 E round 2), with the look Enzo chose on
//! reactbits.dev: parallax 0.44, spread 2, count 450, speed 0.69, glow 1.5, vignette 0 (the rest react-bits' defaults: full
//! placement, glass, plus markers, shard size, twist, billow and scale 1, depth of field 0.75, grain 0.06, intro on). Its
//! shaders are react-bits' WGSL (`aero_*.wgsl`; Aero Shards 1's are `aero1_*.wgsl`, [`super::aero1`]); what its component does on the processor is here, line for line where it
//! draws: the five ribbons' paths, the 450 shards (react-bits' own random numbers, seed 1337: the same shards), where each
//! is and how it turns at a time, their order, the markers' lattice, then its passes. Left out, as on orbiters.cc's pages:
//! the pointer's push on shards and markers, clicks and press-and-hold. The pointer's lean of the camera (parallax) is
//! kept. Glass casts no contact shadow (react-bits' strength 0 for it), so its shadow pass, which then gives its input
//! back, is not drawn. React Bits, Copyright (c) 2026 David Haz, MIT + Commons Clause (`assets/licenses/react-bits.txt`).

use super::{bind, four, rgb, target, uniforms, view, Bound, Made, HALO, ONCE, OUT};
use crate::background::{Backdrop, Time};
use egui_wgpu::wgpu;
use std::f64::consts::{PI, TAU};

const SHARD_FLOATS: usize = 24;
const MARKER_FLOATS: usize = 8;
const SAMPLES: usize = 160;
const CAMERA: f64 = 4.0;
const FOCUS: f64 = 3.1;
const SHARD_FOCUS: f64 = 2.75;
const MAX_BANK: f64 = 1.0;
const DEPTHS: [f64; 5] = [2.7, 3.9, 5.6, 8.1, 11.6];
const SHARE: [f64; 5] = [0.26, 0.23, 0.2, 0.17, 0.14];
const GROWTH: [f64; 5] = [1.0, 1.3, 1.8, 2.6, 3.6];
const FADE: [f32; 5] = [1.0, 0.8, 0.52, 0.32, 0.2];
const LEVELS: usize = 5;
const INTRO_SECONDS: f64 = 3.4;
const MARKER_PHASES: [[f64; 2]; 5] = [[0.37, 0.61], [0.83, 0.12], [0.21, 0.88], [0.66, 0.44], [0.05, 0.27]];
const BLOOM_LEVELS: usize = 3;
const FULL_SLOPES: [[f64; 2]; 5] = [[0.2, -0.78], [-0.72, 0.02], [0.58, -0.06], [-0.24, 0.62], [0.8, 0.3]];
const LAYER_SCALES: [f32; 3] = [1.0, 0.5, 0.25];
/// Room for the markers (a 1080p window has some 400; a very wide one more).
const MARKERS_MAX: usize = 4096;

/// The fixed look (react-bits' props as reactbits.dev's link sets them, the others its defaults).
mod look {
    pub const COUNT: usize = 450;
    pub const SPREAD: f64 = 2.0;
    pub const SPEED: f64 = 0.69;
    pub const GLOW: f32 = 1.5;
    pub const VIGNETTE: f32 = 0.0;
    pub const PARALLAX: f64 = 0.44;
    pub const SHARD_SIZE: f64 = 1.0;
    pub const TWIST: f64 = 1.0;
    pub const BILLOW: f64 = 1.0;
    pub const SCALE: f64 = 1.0;
    pub const DEPTH_OF_FIELD: f64 = 0.75;
    pub const GRAIN: f32 = 0.06;
}

fn smoother(x: f64) -> f64 {
    let t = x.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// react-bits' `random` (mulberry32).
struct Random(u32);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b79f5);
        let s = self.0;
        let mut t = (s ^ (s >> 15)).wrapping_mul(1 | s);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ (t >> 14)) / 4294967296.0
    }
}

/// react-bits' `latticeHash`.
fn lattice_hash(a: i64, b: i64, c: i64, d: i64) -> f64 {
    let w = |x: i64| x as i32 as u32;
    let mut h = w(a).wrapping_add(0x9e3779b9).wrapping_mul(0x85ebca6b) ^ w(b).wrapping_add(0x632be5ab).wrapping_mul(0xc2b2ae35);
    h ^= w(c).wrapping_add(0x27d4eb2f).wrapping_mul(0x165667b1) ^ w(d).wrapping_add(0x7f4a7c15).wrapping_mul(0x9e3779b1);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a2d39);
    f64::from(h ^ (h >> 15)) / 4294967296.0
}

/// One shard as react-bits makes it (`createShards`), what does not move of it.
#[derive(Clone, Debug, PartialEq)]
struct Shard {
    level: usize,
    phase: f64,
    lane: f64,
    layer: f64,
    size: f64,
    shape: [f32; 10],
    sides: usize,
    thickness: f64,
    yaw: f64,
    bank: f64,
    pitch: f64,
    tint: f64,
    drift: [f64; 3],
    rate: [f64; 3],
    flutter: [f64; 2],
    arrive: f64,
    sign: f64,
}

/// react-bits' `createShards(count, seed)`: the same numbers drawn in the same order (also those of what is left out here,
/// so that every shard is react-bits' own).
fn shards(count: usize, seed: u32) -> Vec<Shard> {
    let mut r = Random(seed);
    let mut out = Vec::with_capacity(count);
    let mut made = 0usize;
    for level in 0..LEVELS {
        let amount = if level == LEVELS - 1 { count - made } else { (count as f64 * SHARE[level]).round() as usize };
        made += amount;
        for index in 0..amount {
            let flat = r.next() * 2.0 - 1.0;
            let family = r.next();
            let mut outline: Vec<[f64; 2]> = Vec::new();
            if family < 0.55 {
                let spread = 0.17 + r.next() * 0.15;
                outline.push([1.0, (r.next() - 0.5) * 0.08]);
                let (a, b) = (-0.5 - r.next() * 0.25, spread * (0.8 + r.next() * 0.4));
                outline.push([a, b]);
                let (a, b) = (-0.5 - r.next() * 0.25, -spread * (0.8 + r.next() * 0.4));
                outline.push([a, b]);
            } else if family < 0.8 {
                let spread = 0.2 + r.next() * 0.14;
                outline.push([1.0, 0.0]);
                outline.push([(r.next() - 0.3) * 0.5, spread]);
                let (a, b) = (-0.55 - r.next() * 0.2, (r.next() - 0.5) * 0.1);
                outline.push([a, b]);
                let (a, b) = ((r.next() - 0.3) * 0.5, -spread * (0.8 + r.next() * 0.4));
                outline.push([a, b]);
            } else {
                let sides = if r.next() < 0.5 { 4 } else { 5 };
                let stretch = 0.4 + r.next() * 0.3;
                let turn = r.next() * TAU;
                for corner in 0..sides {
                    let angle = turn + ((corner as f64 + (r.next() - 0.5) * 0.6) * TAU) / sides as f64;
                    outline.push([angle.cos(), angle.sin() * stretch]);
                }
            }
            let sides = outline.len();
            let mx = outline.iter().map(|p| p[0] / sides as f64).sum::<f64>();
            let my = outline.iter().map(|p| p[1] / sides as f64).sum::<f64>();
            let mut shape = [0.0f32; 10];
            for corner in 0..5 {
                let p = outline[corner.min(sides - 1)];
                shape[corner * 2] = (p[0] - mx) as f32;
                shape[corner * 2 + 1] = (p[1] - my) as f32;
            }
            let phase = (index as f64 + r.next()) / amount.max(1) as f64;
            let lane = flat.signum() * flat.abs().powf(0.85);
            let layer = (-2.0 * r.next().max(1e-6).ln()).sqrt() * (TAU * r.next()).cos();
            let size = 0.6 + r.next() * r.next() * 1.25;
            let thickness = 0.06 + r.next() * 0.04;
            let yaw = (r.next() - 0.5) * 0.36;
            let bank = (r.next() - 0.5) * 0.5;
            let pitch = (r.next() - 0.5) * 0.24;
            let tint = r.next();
            let drift = [r.next() * TAU, r.next() * TAU, r.next() * TAU];
            let rate = [0.3 + r.next() * 0.35, 0.25 + r.next() * 0.35, 0.3 + r.next() * 0.3];
            let flutter = [r.next() * TAU, 0.5 + r.next() * 0.5];
            let arrive = r.next();
            let sign = if r.next() < 0.5 { -1.0 } else { 1.0 };
            // The slot of press-and-hold (left out): drawn all the same.
            let _slot = [r.next(), r.next(), r.next(), r.next()];
            out.push(Shard { level, phase, lane, layer, size, shape, sides, thickness, yaw, bank, pitch, tint, drift, rate, flutter, arrive, sign });
        }
    }
    out
}

/// A ribbon's path, resampled at even steps along its length (`buildPaths`).
#[derive(Clone)]
struct Path {
    position: Vec<[f64; 3]>,
    tangent: Vec<[f64; 3]>,
    across: Vec<[f64; 3]>,
    lift: Vec<[f64; 3]>,
    length: f64,
}

/// A point of ribbon `level` at `s` (0 to 1), in the full placement (`ribbonPoint`).
fn ribbon_point(level: usize, s: f64, aspect: f64) -> [f64; 3] {
    let u = -1.32 + 2.64 * s;
    let slope = FULL_SLOPES[level];
    let lf = level as f64;
    let v = slope[0] + (slope[1] - slope[0]) * s + 0.1 * (s * TAU * 0.7 + lf * 2.3).sin() + 0.045 * (s * TAU * 1.9 + lf).sin();
    let d = DEPTHS[level] + 0.35 * (s * PI * 1.4 + lf * 1.9).sin();
    [(u * aspect * d) / CAMERA, (v * d) / CAMERA, CAMERA - d]
}

fn paths(aspect: f64) -> Vec<Path> {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let len = |a: [f64; 3]| a[0].hypot(a[1]).hypot(a[2]);
    (0..LEVELS)
        .map(|level| {
            let raw: Vec<[f64; 3]> = (0..=SAMPLES).map(|i| ribbon_point(level, i as f64 / SAMPLES as f64, aspect)).collect();
            let mut lengths = vec![0.0; SAMPLES + 1];
            let mut total = 0.0;
            for i in 1..=SAMPLES {
                total += len(sub(raw[i], raw[i - 1]));
                lengths[i] = total;
            }
            let mut position = vec![[0.0; 3]; SAMPLES];
            let mut cursor = 0;
            for (i, p) in position.iter_mut().enumerate() {
                let want = (i as f64 / (SAMPLES - 1) as f64) * total;
                while cursor < SAMPLES - 1 && lengths[cursor + 1] < want {
                    cursor += 1;
                }
                let span = (lengths[cursor + 1] - lengths[cursor]).max(1e-6);
                let f = ((want - lengths[cursor]) / span).clamp(0.0, 1.0);
                *p = std::array::from_fn(|c| raw[cursor][c] + (raw[cursor + 1][c] - raw[cursor][c]) * f);
            }
            let (mut tangent, mut across, mut lift) = (vec![[0.0; 3]; SAMPLES], vec![[0.0; 3]; SAMPLES], vec![[0.0; 3]; SAMPLES]);
            let mut p = [0.0, 1.0, 0.0];
            for i in 0..SAMPLES {
                let (a, b) = (i.saturating_sub(1), (i + 1).min(SAMPLES - 1));
                let mut t = sub(position[b], position[a]);
                let tl = len(t);
                let tl = if tl == 0.0 { 1.0 } else { tl };
                t = t.map(|x| x / tl);
                if i == 0 {
                    p = [-t[1], t[0], 0.0];
                }
                let along = p[0] * t[0] + p[1] * t[1] + p[2] * t[2];
                p = [p[0] - t[0] * along, p[1] - t[1] * along, p[2] - t[2] * along];
                let pl = len(p);
                let pl = if pl == 0.0 { 1.0 } else { pl };
                p = p.map(|x| x / pl);
                tangent[i] = t;
                across[i] = p;
                lift[i] = [t[1] * p[2] - t[2] * p[1], t[2] * p[0] - t[0] * p[2], t[0] * p[1] - t[1] * p[0]];
            }
            Path { position, tangent, across, lift, length: total.max(1e-3) }
        })
        .collect()
}

/// The camera, leaning by the pointer (`updateCamera`).
struct Camera {
    eye: [f64; 3],
    forward: [f64; 3],
    right: [f64; 3],
    up: [f64; 3],
    focal: f64,
}

fn camera(yaw: f64, pitch: f64, height: f64) -> Camera {
    let (cy, sy, cp, sp) = (yaw.cos(), yaw.sin(), pitch.cos(), pitch.sin());
    let eye = [sy * cp * CAMERA, sp * CAMERA, cy * cp * CAMERA];
    let forward = [-sy * cp, -sp, -cy * cp];
    let rl = forward[2].hypot(forward[0]);
    let rl = if rl == 0.0 { 1.0 } else { rl };
    let right = [-forward[2] / rl, 0.0, forward[0] / rl];
    let up = [right[1] * forward[2] - right[2] * forward[1], right[2] * forward[0] - right[0] * forward[2], right[0] * forward[1] - right[1] * forward[0]];
    Camera { eye, forward, right, up, focal: height * 0.5 * CAMERA * look::SCALE }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Where everything is at a time: react-bits' clocks from the time moved (deterministic: a picture of a moment is always the
/// same), whether the arrival plays, and the camera's lean.
#[derive(Clone, Copy, Debug)]
struct Moment {
    pub clock: f64,
    /// Seconds into the arrival; none: everything is there.
    pub intro: Option<f64>,
    pub yaw: f64,
    pub pitch: f64,
}

/// The instances of a moment, ordered far to near ribbon by ribbon (react-bits' upload), and how many of each ribbon there
/// are; the markers, ribbon by ribbon from the farthest, and how many of each.
struct Placed {
    pub shards: Vec<f32>,
    pub counts: [u32; LEVELS],
    pub starts: [u32; LEVELS],
    pub markers: Vec<f32>,
    pub marker_counts: [u32; LEVELS],
    pub marker_starts: [u32; LEVELS],
}

/// react-bits' `simulate` and the ordering of `render`, without the pointer's push, clicks and holding (all their forces are
/// then nothing: no shard is ever offset, turned or lit by them).
fn place(all: &[Shard], paths: &[Path], m: Moment, size: [f64; 2], ratio: f64) -> Placed {
    let aspect = size[0] / size[1].max(1.0);
    let cam = camera(m.yaw, m.pitch, size[1]);
    let speed = look::SPEED;
    let (roll, twist, drift) = (m.clock * speed, m.clock * speed * 0.08, m.clock * speed);
    let travel: Vec<f64> = paths.iter().map(|p| ((m.clock * speed * 0.09) / p.length) % 1.0).collect();
    let mut staging = vec![0.0f32; all.len() * SHARD_FLOATS];
    let mut depths = vec![0.0f64; all.len()];
    for (index, shard) in all.iter().enumerate() {
        let level = shard.level;
        let lf = level as f64;
        let path = &paths[level];
        let mut s0 = (shard.phase + travel[level]) % 1.0;
        let mut appear = 1.0;
        let mut intro_bank = 0.0;
        if let Some(age) = m.intro {
            let begin = lf * 0.22 + (s0 - 0.1).max(0.0) * (INTRO_SECONDS - 1.0 - (LEVELS - 1) as f64 * 0.22) + shard.arrive * 0.15;
            let local = ((age - begin) / 0.9).clamp(0.0, 1.0);
            appear = smoother(local);
            let glide = (1.0 - local) * (1.0 - local);
            s0 = (s0 - glide * 0.06).max(0.0);
            intro_bank = glide * 0.9 * shard.sign;
        }
        let f = (((s0 % 1.0) + 1.0) % 1.0) * (SAMPLES - 1) as f64;
        let i0 = f.floor() as usize;
        let i1 = (i0 + 1).min(SAMPLES - 1);
        let t = f - i0 as f64;
        let at = |a: &[[f64; 3]]| -> [f64; 3] { std::array::from_fn(|c| a[i0][c] + (a[i1][c] - a[i0][c]) * t) };
        let (c, tv, a0, l0) = (at(&path.position), at(&path.tangent), at(&path.across), at(&path.lift));
        let angle = look::TWIST * (s0 * TAU * 0.6 + twist + lf * 1.7);
        let (ca, sa) = (angle.cos(), angle.sin());
        let a: [f64; 3] = std::array::from_fn(|k| a0[k] * ca + l0[k] * sa);
        let b: [f64; 3] = std::array::from_fn(|k| l0[k] * ca - a0[k] * sa);
        let depth_scale = DEPTHS[level] / CAMERA;
        let width = look::SPREAD * (0.15 + 0.035 * DEPTHS[level]) * (0.8 + 0.3 * (s0 * TAU * 1.3 + lf * 0.8).sin());
        let lane = shard.lane * width;
        let layer = shard.layer * 0.012 * depth_scale;
        let taper = smoother(s0 / 0.12) * smoother((1.0 - s0) / 0.12);
        let billow = look::BILLOW * 0.16 * depth_scale * (s0 * TAU * 1.3 - drift * 0.5 + lf * 1.1).sin() * (0.4 + 0.6 * taper);
        let sway = look::BILLOW * 0.06 * depth_scale * (s0 * TAU * 0.8 - drift * 0.35 + lf * 2.4).sin();
        let wobble = 0.009 * depth_scale;
        let o: [f64; 3] = std::array::from_fn(|k| c[k] + l0[k] * billow + a0[k] * sway + a[k] * lane + b[k] * layer + (drift * shard.rate[k] + shard.drift[k]).sin() * wobble);
        let mut v: [f64; 3] = std::array::from_fn(|k| cam.eye[k] - o[k]);
        let vl = dot(v, v).sqrt();
        let vl = if vl == 0.0 { 1.0 } else { vl };
        v = v.map(|x| x / vl);
        let facing = dot(tv, v);
        let mut d: [f64; 3] = std::array::from_fn(|k| tv[k] - v[k] * facing);
        let mut dl = dot(d, d).sqrt();
        if dl < 1e-4 {
            d = cam.right;
            dl = 1.0;
        }
        d = d.map(|x| x / dl);
        let w = [v[1] * d[2] - v[2] * d[1], v[2] * d[0] - v[0] * d[2], v[0] * d[1] - v[1] * d[0]];
        let yaw = shard.yaw + 0.05 * (m.clock * shard.flutter[1] * 0.7 + shard.flutter[0]).sin();
        let (cyaw, syaw) = (yaw.cos(), yaw.sin());
        let kk: [f64; 3] = std::array::from_fn(|i| d[i] * cyaw + w[i] * syaw);
        let jj: [f64; 3] = std::array::from_fn(|i| w[i] * cyaw - d[i] * syaw);
        let wave = 0.8 * look::TWIST.min(1.0) * angle.sin() + 0.3 * (s0 * TAU * 1.6 - roll * 0.55 + lf * 0.9 + shard.lane * 0.7).sin();
        let flutter = 0.06 * (m.clock * shard.flutter[1] + shard.flutter[0]).sin();
        let bank = MAX_BANK * ((wave + shard.bank + flutter + intro_bank) / MAX_BANK).tanh();
        let (cb, sb) = (bank.cos(), bank.sin());
        let mm: [f64; 3] = std::array::from_fn(|i| v[i] * cb + jj[i] * sb);
        let pitch = shard.pitch + 0.2 * (s0 * TAU * 1.1 - roll * 0.4 + lf * 2.1).sin();
        let (cp, sp) = (pitch.cos(), pitch.sin());
        let axis: [f64; 3] = std::array::from_fn(|i| kk[i] * cp + mm[i] * sp);
        let n: [f64; 3] = std::array::from_fn(|i| mm[i] * cp - kk[i] * sp);
        depths[index] = dot(std::array::from_fn(|k| o[k] - cam.eye[k]), cam.forward);
        let core = 1.0 - 0.45 * shard.lane * shard.lane;
        let size_now = 0.062 * look::SHARD_SIZE * shard.size * GROWTH[level] * appear * taper.sqrt() * core;
        let s = &mut staging[index * SHARD_FLOATS..(index + 1) * SHARD_FLOATS];
        s[..3].copy_from_slice(&o.map(|x| x as f32));
        s[3] = if size_now > 1e-5 { size_now as f32 } else { 0.0 };
        s[4..7].copy_from_slice(&axis.map(|x| x as f32));
        s[7] = shard.thickness as f32;
        s[8..11].copy_from_slice(&n.map(|x| x as f32));
        s[11] = shard.tint as f32;
        s[12..22].copy_from_slice(&shard.shape);
        s[22] = shard.sides as f32;
        s[23] = 0.0;
    }
    // Far to near: the farthest ribbon first, and in each, its farthest shard first (react-bits' sort).
    let mut order: Vec<usize> = (0..all.len()).collect();
    let key = |i: usize| depths[i] + all[i].level as f64 * 100.0;
    order.sort_by(|a, b| key(*b).total_cmp(&key(*a)));
    let mut counts = [0u32; LEVELS];
    let mut shards = Vec::with_capacity(staging.len());
    for i in order {
        counts[all[i].level] += 1;
        shards.extend_from_slice(&staging[i * SHARD_FLOATS..(i + 1) * SHARD_FLOATS]);
    }
    let mut starts = [0u32; LEVELS];
    let mut running = 0;
    for level in (0..LEVELS).rev() {
        starts[level] = running;
        running += counts[level];
    }
    let (markers, marker_counts, marker_starts) = markers(paths, &cam, m, size, aspect, ratio);
    Placed { shards, counts, starts, markers, marker_counts, marker_starts }
}

/// The markers' lattice, ribbon by ribbon from the farthest (react-bits' `simulate`, its markers), without the pointer's
/// brackets and clicks' rings.
fn markers(paths: &[Path], cam: &Camera, m: Moment, size: [f64; 2], aspect: f64, ratio: f64) -> (Vec<f32>, [u32; LEVELS], [u32; LEVELS]) {
    let half_height = size[1] * 0.5;
    let drift = m.clock * look::SPEED * 0.045;
    let mut out = Vec::new();
    let (mut counts, mut starts) = ([0u32; LEVELS], [0u32; LEVELS]);
    let mut total = 0u32;
    let _ = ratio;
    for level in (0..LEVELS).rev() {
        starts[level] = total;
        let depth = DEPTHS[level];
        let depth_scale = depth / CAMERA;
        let spacing = 0.42 * depth_scale.powf(0.55);
        let half_w = ((aspect * depth) / (CAMERA * look::SCALE)) * 1.12 + spacing;
        let half_h = (depth / (CAMERA * look::SCALE)) * 1.12 + spacing;
        let phase = MARKER_PHASES[level];
        let i0 = ((drift - half_w) / spacing - phase[0]).floor() as i64;
        let i1 = ((drift + half_w) / spacing - phase[0]).ceil() as i64;
        let j0 = (-half_h / spacing - phase[1]).floor() as i64;
        let j1 = (half_h / spacing - phase[1]).ceil() as i64;
        let band = look::SPREAD * (0.15 + 0.035 * depth) * 1.4;
        let position = &paths[level].position;
        for i in i0..=i1 {
            for j in j0..=j1 {
                if lattice_hash(level as i64, i, j, 11) > 0.5 {
                    continue;
                }
                let x = (i as f64 + phase[0]) * spacing - drift;
                let y = (j as f64 + phase[1]) * spacing;
                let z = CAMERA - depth;
                let e = [x - cam.eye[0], y - cam.eye[1], z - cam.eye[2]];
                let marker_depth = dot(e, cam.forward).max(0.05);
                let flat = [(dot(e, cam.right) * cam.focal) / marker_depth / half_height, (dot(e, cam.up) * cam.focal) / marker_depth / half_height];
                if flat[0].abs() > aspect * 1.05 || flat[1].abs() > 1.05 {
                    continue;
                }
                let best = (0..SAMPLES).step_by(2).map(|k| {
                    let (dx, dy, dz) = (x - position[k][0], y - position[k][1], z - position[k][2]);
                    dx * dx + dy * dy + dz * dz
                });
                let best = best.fold(f64::INFINITY, f64::min);
                let near = (-best / (band * band)).exp();
                let blink_seed = lattice_hash(level as i64, i, j, 23);
                let blink_rate = lattice_hash(level as i64, i, j, 37);
                let blink = if blink_seed < 0.07 { 0.5 + 0.5 * (m.clock * (1.4 + blink_rate * 2.2) + blink_rate * 40.0).sin() } else { 0.0 };
                let bracket = smoother((blink - 0.55) / 0.4);
                let mut reveal = 1.0;
                if let Some(age) = m.intro {
                    let across = ((flat[0] / aspect + 1.0) * 0.5).clamp(0.0, 1.0);
                    let begin = level as f64 * 0.22 + 0.35 + across * (INTRO_SECONDS - 1.3 - (LEVELS - 1) as f64 * 0.22);
                    reveal = smoother((age - begin) / 0.5);
                }
                let fade = f64::from(FADE[level]) * (1.0 - smoother((marker_depth - 3.0) / 10.0) * 0.45) * reveal;
                if fade < 0.002 || total as usize >= MARKERS_MAX {
                    continue;
                }
                out.extend_from_slice(&[x as f32, y as f32, z as f32, fade as f32, (0.42 + 0.5 * near + blink * 0.9) as f32, bracket as f32, (1.0 + 0.15 * near + 0.3 * blink) as f32, 0.0]);
                total += 1;
                counts[level] += 1;
            }
        }
    }
    (out, counts, starts)
}

/// The camera's lean (yaw, pitch and their speeds) after `dt` seconds toward the pointer at `toward` (from the window's middle):
/// react-bits' spring (k 38, damping 11) in steps of at most 1/120 s; back to rest without a pointer.
fn lean(state: &mut [f64; 4], toward: [f32; 2], dt: f64) {
    let target = [f64::from(toward[0]) * look::PARALLAX * 0.14, f64::from(toward[1]) * look::PARALLAX * 0.08];
    let steps = (dt / (1.0 / 120.0)).ceil().max(1.0) as usize;
    let h = dt / steps as f64;
    let [yaw, pitch, yaw_v, pitch_v] = state;
    for _ in 0..steps {
        *yaw_v += (38.0 * (target[0] - *yaw) - 11.0 * *yaw_v) * h;
        *pitch_v += (38.0 * (target[1] - *pitch) - 11.0 * *pitch_v) * h;
        *yaw += *yaw_v * h;
        *pitch += *pitch_v * h;
    }
}

/// The pipelines of its passes, added to the scene's.
pub(super) fn make(device: &wgpu::Device, made: &mut std::collections::HashMap<&'static str, wgpu::RenderPipeline>) {
    let screen = include_str!("aero_screen.wgsl");
    let halo = |blend: Option<wgpu::BlendState>| [Some(wgpu::ColorTargetState { format: HALO, blend, write_mask: wgpu::ColorWrites::ALL })];
    let premultiplied = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
    let attributes = |n: u32| -> Vec<wgpu::VertexAttribute> { (0..n).map(|i| wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: u64::from(i) * 16, shader_location: i }).collect() };
    let glass = include_str!("aero_glass.wgsl");
    let shard_attributes = attributes(6);
    let marker_attributes = attributes(2);
    let build = |source: &str, vertex: &str, fragment: &str, buffers: &[Option<wgpu::VertexBufferLayout>], targets: &[Option<wgpu::ColorTargetState>], depth: Option<wgpu::DepthStencilState>| {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some(vertex), buffers, compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(fragment), targets, compilation_options: Default::default() }),
            multiview_mask: None,
            cache: None,
        })
    };
    let shard_buffers = [Some(wgpu::VertexBufferLayout { array_stride: (SHARD_FLOATS * 4) as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &shard_attributes })];
    let marker_buffers = [Some(wgpu::VertexBufferLayout { array_stride: (MARKER_FLOATS * 4) as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &marker_attributes })];
    made.insert("aero-glass", build(glass, "vs_main", "fs_main", &shard_buffers, &halo(premultiplied), None));
    made.insert("aero-marker", build(include_str!("aero_marker.wgsl"), "vs_main", "fs_main", &marker_buffers, &halo(premultiplied), None));
    let screen_pass = |body: &str, blend, format| {
        let targets = [Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })];
        build(&[screen, body].concat(), "vs_screen", "fs_main", &[], &targets, None)
    };
    made.insert("aero-layer-blur", screen_pass(include_str!("aero_layer_blur.wgsl"), None, HALO));
    made.insert("aero-composite", screen_pass(include_str!("aero_composite.wgsl"), premultiplied, HALO));
    made.insert("aero-prefilter", screen_pass(include_str!("aero_prefilter.wgsl"), None, HALO));
    made.insert("aero-down", screen_pass(include_str!("aero_down.wgsl"), None, HALO));
    made.insert("aero-bloom-blur", screen_pass(include_str!("aero_bloom_blur.wgsl"), None, HALO));
    made.insert("aero-finish", screen_pass(include_str!("aero_finish.wgsl"), None, OUT));
}

/// Its shaders, whole as they are compiled (the test that every one parses and validates).
#[cfg(test)]
pub(super) fn sources() -> Vec<(&'static str, String)> {
    let screen = include_str!("aero_screen.wgsl");
    vec![
        ("aero-glass", include_str!("aero_glass.wgsl").into()),
        ("aero-marker", include_str!("aero_marker.wgsl").into()),
        ("aero-layer-blur", [screen, include_str!("aero_layer_blur.wgsl")].concat()),
        ("aero-composite", [screen, include_str!("aero_composite.wgsl")].concat()),
        ("aero-prefilter", [screen, include_str!("aero_prefilter.wgsl")].concat()),
        ("aero-down", [screen, include_str!("aero_down.wgsl")].concat()),
        ("aero-bloom-blur", [screen, include_str!("aero_bloom_blur.wgsl")].concat()),
        ("aero-finish", [screen, include_str!("aero_finish.wgsl")].concat()),
    ]
}

/// Half-res offscreen group for blurred background ribbons: its layer and two blur targets.
struct BlurGroup {
    layer_view: wgpu::TextureView,
    temp_view: wgpu::TextureView,
    blurred_view: wgpu::TextureView,
    glass: wgpu::BindGroup,
}

/// Per blurred ribbon: its blur's two passes and its composite onto the scene.
struct Steps {
    blur_x: wgpu::BindGroup,
    blur_y: wgpu::BindGroup,
    sharp: wgpu::BindGroup,
    soft: wgpu::BindGroup,
}

struct Level {
    main_view: wgpu::TextureView,
    spare_view: wgpu::TextureView,
    down_h: wgpu::BindGroup,
    vertical: wgpu::BindGroup,
}

/// Quarter-res offscreen group shared by the two farthest blurred ribbons (levels 3 & 4): both draw into
/// `layer_view` with their own fade baked into `aero-glass`, blur once, and composite once onto `scene_view`.
struct FarGroup {
    layer_view: wgpu::TextureView,
    temp_view: wgpu::TextureView,
    blurred_view: wgpu::TextureView,
    glass_far: wgpu::BindGroup,
    glass_mid: wgpu::BindGroup,
    blur_x: wgpu::BindGroup,
    blur_y: wgpu::BindGroup,
    composite: wgpu::BindGroup,
}

/// Aero Shards at a size.
pub(super) struct Aero {
    size: [u32; 2],
    css: [f32; 2],
    shards: Vec<Shard>,
    paths: Vec<Path>,
    frame: wgpu::Buffer,
    shard_buffer: wgpu::Buffer,
    marker_buffer: wgpu::Buffer,
    marker_group: wgpu::BindGroup,
    scene_view: wgpu::TextureView,
    /// Full-res glass bind group for drawing sharp ribbons (level 0) directly onto `scene_view`.
    direct_glass: wgpu::BindGroup,
    /// Half-res offscreen blur group shared by mid blurred ribbons (levels 1 & 2).
    half_group: BlurGroup,
    /// Quarter-res merged blur group for the two deepest blurred ribbons (levels 3 & 4).
    far_group: FarGroup,
    steps: Vec<Steps>,
    /// Per ribbon: `(direct_to_scene, soft_blur)`.
    plan: [(bool, bool); LEVELS],
    levels: Vec<Level>,
    finish_params: wgpu::Buffer,
    finish: wgpu::BindGroup,
    /// Whether its arrival plays: only when it was first drawn as it began to move.
    intro: Option<bool>,
    /// The camera's lean and its speed, and when it was last drawn.
    lean: [f64; 4],
    at: Option<f64>,
}

impl Aero {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue, pipelines: &Made, sampler: &wgpu::Sampler, css: [f32; 2], size: [u32; 2]) -> Self {
        let buffer = |bytes: usize, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
                size: bytes as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let (w, h) = (f64::from(size[0]), f64::from(size[1]));
        let focal = h * 0.5 * CAMERA * look::SCALE;
        let frame = uniforms(device, 4 * 9);
        let shard_buffer = buffer(look::COUNT * SHARD_FLOATS * 4, wgpu::BufferUsages::VERTEX);
        let marker_buffer = buffer(MARKERS_MAX * MARKER_FLOATS * 4, wgpu::BufferUsages::VERTEX);
        let marker_group = bind(device, pipelines.get("aero-marker"), &[(0, Bound::Uniforms(&frame))]);
        let scene = target(device, size, HALO);
        let scene_view = view(&scene);

        let full_params = uniforms(device, 8);
        queue.write_buffer(&full_params, 0, bytemuck::cast_slice(&[size[0] as f32, size[1] as f32, focal as f32, 0.0, 0.7, 0.0, 1.0, 0.0]));
        let direct_glass = bind(device, pipelines.get("aero-glass"), &[(0, Bound::Uniforms(&frame)), (1, Bound::Uniforms(&full_params))]);

        let half_size = size.map(|v| ((v as f32 * LAYER_SCALES[1]).round() as u32).max(1));
        let (h_layer, h_temp, h_blurred) = (target(device, half_size, HALO), target(device, half_size, HALO), target(device, half_size, HALO));
        let half_params = uniforms(device, 8);
        // `look.y = 1.0` marks blurred offscreen ribbons so `aero_glass.wgsl` caps internal bounces to 1.
        queue.write_buffer(&half_params, 0, bytemuck::cast_slice(&[half_size[0] as f32, half_size[1] as f32, (focal * f64::from(half_size[0]) / w) as f32, 0.0, 0.7, 1.0, 1.0, 0.0]));
        let half_group = BlurGroup {
            layer_view: view(&h_layer),
            temp_view: view(&h_temp),
            blurred_view: view(&h_blurred),
            glass: bind(device, pipelines.get("aero-glass"), &[(0, Bound::Uniforms(&frame)), (1, Bound::Uniforms(&half_params))]),
        };

        let coc = look::DEPTH_OF_FIELD * h * 0.012;
        let cap = h * 0.02;
        let q_size = size.map(|v| ((v as f32 * LAYER_SCALES[2]).round() as u32).max(1));
        let (q_layer, q_temp, q_blurred) = (target(device, q_size, HALO), target(device, q_size, HALO), target(device, q_size, HALO));
        let q_focal = (focal * f64::from(q_size[0]) / w) as f32;
        let (q_params_4, q_params_3) = (uniforms(device, 8), uniforms(device, 8));
        queue.write_buffer(&q_params_4, 0, bytemuck::cast_slice(&[q_size[0] as f32, q_size[1] as f32, q_focal, 0.0, 0.7, 1.0, FADE[4], 0.0]));
        queue.write_buffer(&q_params_3, 0, bytemuck::cast_slice(&[q_size[0] as f32, q_size[1] as f32, q_focal, 0.0, 0.7, 1.0, FADE[3], 0.0]));
        let far_sigma = (coc * (1.0 - SHARD_FOCUS / ((DEPTHS[3] + DEPTHS[4]) * 0.5)).abs()).min(cap);
        let far_local = (far_sigma * f64::from(LAYER_SCALES[2])) as f32;
        let (qsx, qsy, qmix) = (uniforms(device, 4), uniforms(device, 4), uniforms(device, 4));
        queue.write_buffer(&qsx, 0, bytemuck::cast_slice(&[1.0 / q_size[0] as f32, 0.0, far_local, 0.0]));
        queue.write_buffer(&qsy, 0, bytemuck::cast_slice(&[0.0, 1.0 / q_size[1] as f32, far_local, 0.0]));
        queue.write_buffer(&qmix, 0, bytemuck::cast_slice(&[1.0f32, 0.0, 0.0, 0.0]));
        let far_group = FarGroup {
            layer_view: view(&q_layer),
            temp_view: view(&q_temp),
            blurred_view: view(&q_blurred),
            glass_far: bind(device, pipelines.get("aero-glass"), &[(0, Bound::Uniforms(&frame)), (1, Bound::Uniforms(&q_params_4))]),
            glass_mid: bind(device, pipelines.get("aero-glass"), &[(0, Bound::Uniforms(&frame)), (1, Bound::Uniforms(&q_params_3))]),
            blur_x: bind(device, pipelines.get("aero-layer-blur"), &[(0, Bound::Texture(&q_layer)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&qsx))]),
            blur_y: bind(device, pipelines.get("aero-layer-blur"), &[(0, Bound::Texture(&q_temp)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&qsy))]),
            composite: bind(device, pipelines.get("aero-composite"), &[(0, Bound::Texture(&q_blurred)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&qmix))]),
        };
        let mut spread: Vec<[wgpu::Buffer; 2]> = Vec::with_capacity(LEVELS);
        let mut mixes: Vec<wgpu::Buffer> = Vec::with_capacity(LEVELS);
        let plan: [(bool, bool); LEVELS] = std::array::from_fn(|level| {
            let sigma = (coc * (1.0 - SHARD_FOCUS / DEPTHS[level]).abs()).min(cap);
            let soft = sigma >= 0.45;
            // Level 0 (sharp, fade == 1.0) draws directly onto `scene_view`, skipping offscreen target + composite pass.
            let direct = !soft && (FADE[level] - 1.0).abs() < 1e-4;
            let gs = half_size.map(f64::from);
            let local = (sigma * f64::from(LAYER_SCALES[1])) as f32;
            let (sx, sy, mix_buf) = (uniforms(device, 4), uniforms(device, 4), uniforms(device, 4));
            queue.write_buffer(&sx, 0, bytemuck::cast_slice(&[1.0 / gs[0] as f32, 0.0, local, 0.0]));
            queue.write_buffer(&sy, 0, bytemuck::cast_slice(&[0.0, 1.0 / gs[1] as f32, local, 0.0]));
            queue.write_buffer(&mix_buf, 0, bytemuck::cast_slice(&[FADE[level], 0.0, 0.0, 0.0]));
            spread.push([sx, sy]);
            mixes.push(mix_buf);
            (direct, soft)
        });
        let steps: Vec<Steps> = (0..LEVELS)
            .map(|level| {
                let blur = |from: &wgpu::Texture, spread: &wgpu::Buffer| bind(device, pipelines.get("aero-layer-blur"), &[(0, Bound::Texture(from)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(spread))]);
                let onto = |from: &wgpu::Texture| bind(device, pipelines.get("aero-composite"), &[(0, Bound::Texture(from)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&mixes[level]))]);
                Steps { blur_x: blur(&h_layer, &spread[level][0]), blur_y: blur(&h_temp, &spread[level][1]), sharp: onto(&h_layer), soft: onto(&h_blurred) }
            })
            .collect();
        let mut level_textures: Vec<(wgpu::Texture, wgpu::Texture)> = Vec::with_capacity(BLOOM_LEVELS);
        let mut levels: Vec<Level> = Vec::with_capacity(BLOOM_LEVELS);
        for index in 0..BLOOM_LEVELS {
            let ls = size.map(|v| ((f64::from(v) / f64::from(2u32.pow(index as u32 + 1))).round() as u32).max(1));
            let (main, spare) = (target(device, ls, HALO), target(device, ls, HALO));
            let (p0, p1) = (uniforms(device, 4), uniforms(device, 4));
            let source = match level_textures.last() {
                Some((prev, _)) => prev,
                None => &scene,
            };
            // Fused downsample/prefilter + horizontal bloom blur writes into `spare`, then vertical blur writes into `main`.
            queue.write_buffer(&p0, 0, bytemuck::cast_slice(&[1.0 / ls[0] as f32, 0.0, 0.75, 0.5]));
            queue.write_buffer(&p1, 0, bytemuck::cast_slice(&[0.0, 1.0 / ls[1] as f32, 0.0, 0.0]));
            let down_h = bind(device, pipelines.get(if index == 0 { "aero-prefilter" } else { "aero-down" }), &[(0, Bound::Texture(source)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&p0))]);
            let vertical = bind(device, pipelines.get("aero-bloom-blur"), &[(0, Bound::Texture(&spare)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&p1))]);
            levels.push(Level { main_view: view(&main), spare_view: view(&spare), down_h, vertical });
            level_textures.push((main, spare));
        }
        let finish_params = uniforms(device, 12);
        let finish = bind(
            device,
            pipelines.get("aero-finish"),
            &[
                (0, Bound::Texture(&scene)),
                (1, Bound::Sampler(sampler)),
                (2, Bound::Texture(&level_textures[0].0)),
                (3, Bound::Texture(&level_textures[1].0)),
                (4, Bound::Texture(&level_textures[2].0)),
                (5, Bound::Uniforms(&finish_params)),
            ],
        );
        let aspect = w / h.max(1.0);
        Aero {
            size,
            css,
            shards: shards(look::COUNT, 1337),
            paths: paths(aspect),
            frame,
            shard_buffer,
            marker_buffer,
            marker_group,
            scene_view,
            direct_glass,
            half_group,
            far_group,
            steps,
            plan,
            levels,
            finish_params,
            finish,
            intro: None,
            lean: [0.0; 4],
            at: None,
        }
    }

    /// Where its moment is now: its clocks from the time moved; the arrival when it was first shown as it began to move; the
    /// camera eased toward the pointer's lean (react-bits' spring, k 38, damping 11), at rest without one.
    fn moment(&mut self, time: Time) -> Moment {
        if time.still {
            return Moment { clock: 0.0, intro: None, yaw: 0.0, pitch: 0.0 };
        }
        let intro = *self.intro.get_or_insert(time.moved < 1.0);
        let dt = self.at.map_or(0.0, |at| (time.moved - at).clamp(0.0, 0.1));
        self.at = Some(time.moved);
        lean(&mut self.lean, time.lean, dt);
        Moment { clock: time.moved, intro: (intro && time.moved < INTRO_SECONDS + 0.5).then_some(time.moved), yaw: self.lean[0], pitch: self.lean[1] }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, pipelines: &Made, out: &wgpu::TextureView, backdrop: &Backdrop, time: Time) {
        let m = self.moment(time);
        let (w, h) = (f64::from(self.size[0]), f64::from(self.size[1]));
        let ratio = h / f64::from(self.css[1]).max(1.0);
        let placed = place(&self.shards, &self.paths, m, [w, h], ratio);
        queue.write_buffer(&self.shard_buffer, 0, bytemuck::cast_slice(&placed.shards));
        if !placed.markers.is_empty() {
            queue.write_buffer(&self.marker_buffer, 0, bytemuck::cast_slice(&placed.markers));
        }
        let cam = camera(m.yaw, m.pitch, h);
        let [paper, shard, accent] = backdrop.colors.map(rgb);
        let v3 = |a: [f64; 3], w: f64| [a[0] as f32, a[1] as f32, a[2] as f32, w as f32];
        let frame: [[f32; 4]; 9] = [
            [w as f32, h as f32, cam.focal as f32, m.clock as f32],
            v3(cam.eye, FOCUS),
            v3(cam.forward, look::DEPTH_OF_FIELD * h * 0.03),
            v3(cam.right, h * 0.05),
            v3(cam.up, 0.0),
            [shard[0], shard[1], shard[2], 0.0],
            [accent[0], accent[1], accent[2], 0.0],
            // Plus markers, the pixels of a point, their size of 4 points, at the focus.
            [0.0, ratio as f32, (4.0 * ratio) as f32, FOCUS as f32],
            // Glass.
            [0.0; 4],
        ];
        queue.write_buffer(&self.frame, 0, bytemuck::cast_slice(&frame));
        let grain_seed = if time.still { 0.0 } else { (m.clock * 24.0).floor() as f32 };
        let finish: [[f32; 4]; 3] = [[look::GRAIN, grain_seed, look::GLOW, 1.3], four(paper), [0.0, look::VIGNETTE, 0.0, 0.0]];
        queue.write_buffer(&self.finish_params, 0, bytemuck::cast_slice(&finish));

        let clear = wgpu::Color::TRANSPARENT;
        // Levels 4 & 3 (deepest blurred background ribbons): render both into one quarter-res target with per-ribbon
        // fade baked in `aero-glass`, blur once, and composite once onto `scene_view` (4 passes instead of 8, 4x fewer px).
        let (c4, s4) = (placed.counts[4], placed.starts[4]);
        let (c3, s3) = (placed.counts[3], placed.starts[3]);
        if c4 + c3 > 0 {
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.far_group.layer_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            p.set_vertex_buffer(0, self.shard_buffer.slice(..));
            p.set_pipeline(pipelines.get("aero-glass"));
            if c4 > 0 {
                p.set_bind_group(0, &self.far_group.glass_far, &[]);
                p.draw(0..6, s4..s4 + c4);
            }
            if c3 > 0 {
                p.set_bind_group(0, &self.far_group.glass_mid, &[]);
                p.draw(0..6, s3..s3 + c3);
            }
            drop(p);
            super::pass(encoder, &[&self.far_group.temp_view], clear, pipelines.get("aero-layer-blur"), &self.far_group.blur_x, ONCE);
            super::pass(encoder, &[&self.far_group.blurred_view], clear, pipelines.get("aero-layer-blur"), &self.far_group.blur_y, ONCE);
        }
        {
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.scene_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let far_markers = placed.marker_counts[4] + placed.marker_counts[3];
            if far_markers > 0 {
                let first = placed.marker_starts[4];
                p.set_vertex_buffer(0, self.marker_buffer.slice(..));
                p.set_pipeline(pipelines.get("aero-marker"));
                p.set_bind_group(0, &self.marker_group, &[]);
                p.draw(0..6, first..first + far_markers);
            }
            if c4 + c3 > 0 {
                p.set_pipeline(pipelines.get("aero-composite"));
                p.set_bind_group(0, &self.far_group.composite, &[]);
                p.draw(0..3, 0..1);
            }
        }
        for level in (0..3).rev() {
            let (direct, soft) = self.plan[level];
            let steps = &self.steps[level];
            let (count, start) = (placed.counts[level], placed.starts[level]);
            if !direct && count > 0 {
                let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.half_group.layer_view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                p.set_vertex_buffer(0, self.shard_buffer.slice(..));
                p.set_pipeline(pipelines.get("aero-glass"));
                p.set_bind_group(0, &self.half_group.glass, &[]);
                p.draw(0..6, start..start + count);
                drop(p);
                if soft {
                    super::pass(encoder, &[&self.half_group.temp_view], clear, pipelines.get("aero-layer-blur"), &steps.blur_x, ONCE);
                    super::pass(encoder, &[&self.half_group.blurred_view], clear, pipelines.get("aero-layer-blur"), &steps.blur_y, ONCE);
                }
            }
            let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.scene_view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let markers = placed.marker_counts[level];
            if markers > 0 {
                let first = placed.marker_starts[level];
                p.set_vertex_buffer(0, self.marker_buffer.slice(..));
                p.set_pipeline(pipelines.get("aero-marker"));
                p.set_bind_group(0, &self.marker_group, &[]);
                p.draw(0..6, first..first + markers);
            }
            if count > 0 {
                if direct {
                    p.set_vertex_buffer(0, self.shard_buffer.slice(..));
                    p.set_pipeline(pipelines.get("aero-glass"));
                    p.set_bind_group(0, &self.direct_glass, &[]);
                    p.draw(0..6, start..start + count);
                } else {
                    p.set_pipeline(pipelines.get("aero-composite"));
                    p.set_bind_group(0, if soft { &steps.soft } else { &steps.sharp }, &[]);
                    p.draw(0..3, 0..1);
                }
            }
        }
        for (idx, level) in self.levels.iter().enumerate() {
            super::pass(encoder, &[&level.spare_view], clear, pipelines.get(if idx == 0 { "aero-prefilter" } else { "aero-down" }), &level.down_h, ONCE);
            super::pass(encoder, &[&level.main_view], clear, pipelines.get("aero-bloom-blur"), &level.vertical, ONCE);
        }
        super::pass(encoder, &[out], clear, pipelines.get("aero-finish"), &self.finish, ONCE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// react-bits' own random numbers and lattice hash (`random(1337)`, `latticeHash`, run in Node 22): the same shards and
    /// markers as on reactbits.dev.
    #[test]
    fn the_random_numbers_are_react_bits_own() {
        let mut r = Random(1337);
        let first: Vec<f64> = (0..3).map(|_| r.next()).collect();
        assert!((first[0] - FIRST_1337[0]).abs() < 1e-12 && (first[1] - FIRST_1337[1]).abs() < 1e-12 && (first[2] - FIRST_1337[2]).abs() < 1e-12, "{first:?}");
        assert!((lattice_hash(0, -3, 5, 11) - LATTICE_0_M3_5_11).abs() < 1e-12, "{}", lattice_hash(0, -3, 5, 11));
        assert!((lattice_hash(4, 17, -2, 37) - LATTICE_4_17_M2_37).abs() < 1e-12, "{}", lattice_hash(4, 17, -2, 37));
        let all = shards(look::COUNT, 1337);
        assert_eq!(all.len(), 450);
        let per: Vec<usize> = (0..LEVELS).map(|l| all.iter().filter(|s| s.level == l).count()).collect();
        assert_eq!(per, [117, 104, 90, 77, 62]);
    }

    /// A moment of it: every shard placed (inside its ribbon's reach), ordered far to near, and markers on screen.
    #[test]
    fn a_moment_places_every_shard_far_to_near() {
        let all = shards(look::COUNT, 1337);
        let p = paths(1280.0 / 820.0);
        let m = Moment { clock: 8.0, intro: None, yaw: 0.0, pitch: 0.0 };
        let placed = place(&all, &p, m, [1280.0, 820.0], 1.0);
        assert_eq!(placed.shards.len(), 450 * SHARD_FLOATS);
        assert_eq!(placed.counts.iter().sum::<u32>(), 450);
        assert_eq!(placed.starts, [333, 229, 139, 62, 0]);
        let total_markers: u32 = placed.marker_counts.iter().sum();
        assert!((100..MARKERS_MAX as u32).contains(&total_markers), "{total_markers}");
        // Sizes are positive where the ribbon is not tapered away, and every z is in front of the camera.
        let visible = placed.shards.chunks(SHARD_FLOATS).filter(|s| s[3] > 0.0).count();
        assert!(visible > 400, "{visible}");
        assert!(placed.shards.chunks(SHARD_FLOATS).all(|s| s[2] < CAMERA as f32));
        // The arrival: at its start, nothing is there yet.
        let early = place(&all, &p, Moment { intro: Some(0.0), ..m }, [1280.0, 820.0], 1.0);
        assert!(early.shards.chunks(SHARD_FLOATS).all(|s| s[3] == 0.0));
        assert_eq!(early.marker_counts.iter().sum::<u32>(), 0);
    }

    /// The pointer leans the camera as on reactbits.dev (parallax 0.44: at the window's right edge 0.44 × 0.14 × 0.5 rad of yaw),
    /// eased; it comes back to rest when the pointer goes (the window not in front, reduced motion: no lean given).
    #[test]
    fn the_camera_leans_toward_the_pointer_and_back() {
        let mut state = [0.0; 4];
        lean(&mut state, [0.5, -0.5], 0.05);
        assert!(state[0] > 0.0 && state[0] < 0.44 * 0.14 * 0.5, "eased, not at once: {state:?}");
        for _ in 0..60 {
            lean(&mut state, [0.5, -0.5], 1.0 / 20.0);
        }
        assert!((state[0] - 0.44 * 0.14 * 0.5).abs() < 1e-4 && (state[1] + 0.44 * 0.08 * 0.5).abs() < 1e-4, "{state:?}");
        for _ in 0..60 {
            lean(&mut state, [0.0; 2], 1.0 / 20.0);
        }
        assert!(state[0].abs() < 1e-4 && state[1].abs() < 1e-4, "{state:?}");
        // Leaning moves what is seen: the same moment from another angle places the shards elsewhere on screen.
        let all = shards(look::COUNT, 1337);
        let p = paths(1280.0 / 820.0);
        let m = Moment { clock: 8.0, intro: None, yaw: 0.0, pitch: 0.0 };
        let level = place(&all, &p, m, [1280.0, 820.0], 1.0);
        let leaning = place(&all, &p, Moment { yaw: 0.03, ..m }, [1280.0, 820.0], 1.0);
        let sum = |p: &Placed, from: usize| -> f64 { p.shards.chunks(SHARD_FLOATS).map(|s| (from..from + 3).map(|k| f64::from(s[k])).sum::<f64>()).sum() };
        assert!((sum(&level, 0) - sum(&leaning, 0)).abs() < 1e-3, "the shards stay where they are in the world");
        assert!((sum(&level, 4) - sum(&leaning, 4)).abs() > 1e-2, "they face the camera that moved");
    }

    /// The same moment as react-bits' own code gives it, number for number (float32 there, f64 here).
    #[test]
    fn a_moment_is_react_bits_own() {
        let all = shards(look::COUNT, 1337);
        let p = paths(1280.0 / 820.0);
        let placed = place(&all, &p, Moment { clock: 8.0, intro: None, yaw: 0.0, pitch: 0.0 }, [1280.0, 820.0], 1.0);
        for (k, i) in UPSTREAM_PICKS.iter().enumerate() {
            let ours = &placed.shards[i * SHARD_FLOATS..(i + 1) * SHARD_FLOATS];
            for (c, (a, b)) in ours.iter().zip(UPSTREAM_ROWS[k]).enumerate() {
                assert!((a - b).abs() < 1e-3, "shard {i}, float {c}: {a} here, {b} in react-bits");
            }
        }
        let sum: f64 = placed.shards.iter().map(|x| f64::from(x.abs())).sum();
        assert!((sum - UPSTREAM_SUM).abs() / UPSTREAM_SUM < 1e-5, "{sum} {UPSTREAM_SUM}");
        assert_eq!(placed.marker_counts, UPSTREAM_MARKERS);
        let sum: f64 = placed.markers.iter().map(|x| f64::from(x.abs())).sum();
        assert!((sum - UPSTREAM_MARKER_SUM).abs() / UPSTREAM_MARKER_SUM < 1e-5, "{sum} {UPSTREAM_MARKER_SUM}");
    }

    /// react-bits' own `createShards`, `buildPaths` and `simulate` (sliced from `AeroShards.jsx`, run in Node 22 on 2026-11-29 by
    /// `upstream_moment.js` of batch 1129 E round 2) for a 1280 × 820 page 8 s in, the look of this port: some shards as uploaded, in
    /// its order, and sums of all that was uploaded.
    const UPSTREAM_PICKS: [usize; 10] = [0, 61, 62, 138, 139, 228, 229, 332, 333, 449];
    const UPSTREAM_ROWS: [[f32; 24]; 10] = [
        [-2.1863577365875244, 2.056450605392456, -8.589244842529297, 0.10745443403720856, 0.9973154664039612, -0.02205682173371315, 0.06982333213090897, 0.06762515753507614, -0.054735347628593445, 0.40884679555892944, 0.9109601378440857, 0.32307979464530945, 1.1018006801605225, -0.02031262405216694, -0.6210958361625671, 0.21080583333969116, -0.48070478439331055, -0.19049319624900818, -0.48070478439331055, -0.19049319624900818, -0.48070478439331055, -0.19049319624900818, 3.0, 0.0],
        [2.9999756813049316, 1.3792017698287964, -6.599887371063232, 0.20561140775680542, 0.9518615007400513, 0.2795339524745941, 0.12577925622463226, 0.09603323042392731, -0.009619010612368584, -0.38289329409599304, 0.9237424731254578, 0.7465468049049377, 1.077476978302002, -0.012483248487114906, -0.49192798137664795, 0.24278607964515686, -0.585548996925354, -0.2303028255701065, -0.585548996925354, -0.2303028255701065, -0.585548996925354, -0.2303028255701065, 3.0, 0.0],
        [0.7632254362106323, 0.5740064978599548, -5.4705376625061035, 0.06493713706731796, 0.9695574641227722, -0.1254136711359024, 0.2103087157011032, 0.08183764666318893, -0.11463809758424759, 0.5264525413513184, 0.8424404263496399, 0.7656504511833191, 0.7625135183334351, -0.0017912890762090683, -0.009928809478878975, 0.2695738673210144, -0.8241471648216248, 0.021953299641609192, 0.07156246900558472, -0.28973588347435, 0.07156246900558472, -0.28973588347435, 4.0, 0.0],
        [1.9904791116714478, 0.2484389692544937, -3.377589225769043, 0.05536844581365585, 0.8920615315437317, 0.32668018341064453, 0.3122600018978119, 0.06984052807092667, -0.45170921087265015, 0.6237630844116211, 0.637870192527771, 0.5896627306938171, 0.8284162878990173, 0.0032942313700914383, -0.1680833399295807, 0.3158177137374878, -0.7565335035324097, 0.026590783149003983, 0.09620057791471481, -0.34570273756980896, 0.09620057791471481, -0.34570273756980896, 4.0, 0.0],
        [2.21230149269104, -0.2111731320619583, -2.3660199642181396, 0.06146983802318573, 0.8466203808784485, 0.11793121695518494, 0.5189663767814636, 0.09727165102958679, -0.501795768737793, 0.5017511248588562, 0.7045897841453552, 0.024328935891389847, -0.4248735308647156, 0.42007333040237427, -0.8434922695159912, 0.03476709499955177, -0.46583670377731323, -0.35689401626586914, 0.7251060605049133, -0.37612104415893555, 1.009096384048462, 0.27817463874816895, 5.0, 0.0],
        [-2.001119375228882, 0.6912610530853271, -0.5782561302185059, 0.0795431062579155, 0.919051468372345, -0.20191147923469543, -0.33849096298217773, 0.0902925580739975, 0.09839502722024918, -0.714083731174469, 0.693111002445221, 0.7856224179267883, 1.0282901525497437, 0.023532966151833534, -0.509140133857727, 0.21475748717784882, -0.5191500186920166, -0.2382904589176178, -0.5191500186920166, -0.2382904589176178, -0.5191500186920166, -0.2382904589176178, 3.0, 0.0],
        [-2.1404290199279785, -0.33095821738243103, -0.6914610862731934, 0.003967249765992165, 0.8759039044380188, 0.2366083413362503, -0.4204864501953125, 0.09502752125263214, 0.3315460681915283, 0.33798545598983765, 0.8808194994926453, 0.18823491036891937, 0.9491621255874634, 0.12117086350917816, 0.0073889209888875484, 0.5427343249320984, -0.9633024334907532, 0.06179817393422127, 0.0067513776011765, -0.7257033586502075, 0.0067513776011765, -0.7257033586502075, 4.0, 0.0],
        [0.7183775901794434, -0.27542364597320557, 0.7783781886100769, 0.029286077246069908, 0.9384027719497681, 0.34531155228614807, -0.012657671235501766, 0.07361793518066406, 0.19949990510940552, -0.5115150809288025, 0.8357943296432495, 0.10268654674291611, -0.11568012833595276, 0.4792315661907196, -0.8854472637176514, -0.19538094103336334, 0.05466196686029434, -0.47104206681251526, 0.9464654326438904, 0.187191441655159, 0.9464654326438904, 0.187191441655159, 4.0, 0.0],
        [-0.9734506011009216, -0.14172492921352386, 0.4559771418571472, 0.022542711347341537, 0.8606827259063721, -0.3719318211078644, -0.3476952016353607, 0.07759401202201843, 0.5059397220611572, 0.5483132600784302, 0.6658660173416138, 0.9963629841804504, 0.8900092840194702, 0.008950169198215008, -0.0449867770075798, 0.29475370049476624, -0.7185872197151184, -0.012931320816278458, -0.1264352649450302, -0.29077255725860596, -0.1264352649450302, -0.29077255725860596, 4.0, 0.0],
        [1.1746582984924316, -0.25831863284111023, 1.91227126121521, 0.001893602660857141, 0.9486918449401855, 0.1338808238506317, 0.2864607572555542, 0.0665748119354248, -0.17925846576690674, -0.51857990026474, 0.8360270857810974, 0.12880881130695343, 0.9322335720062256, -0.004707837011665106, -0.16572733223438263, 0.2839207053184509, -0.7710326910018921, -0.04016432538628578, 0.004526435863226652, -0.2390485256910324, 0.004526435863226652, -0.2390485256910324, 4.0, 0.0],
    ];
    const UPSTREAM_SUM: f64 = 7002.395189726902;
    const UPSTREAM_MARKERS: [u32; 5] = [13, 20, 30, 31, 52];
    const UPSTREAM_MARKER_SUM: f64 = 1293.4904429540038;

    /// Run in Node 22 on react-bits' functions, 2026-11-29.
    const FIRST_1337: [f64; 3] = [0.1844118325971067, 0.18998925131745636, 0.8104719922412187];
    const LATTICE_0_M3_5_11: f64 = 0.8711052339058369;
    const LATTICE_4_17_M2_37: f64 = 0.4372932184487581;
}
