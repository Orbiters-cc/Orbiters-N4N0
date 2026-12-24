//! Lights a person puts into a 3D capture (batch 1237): lamps with a colour, a strength and a reach that light what is
//! around them, with soft shadows, and how much of the capture's own light stays.
//!
//! A splat has one colour, so a light is one pass over the colours each time a light changes, and a frame costs nothing
//! more. What a relit splat needs and a trained one does not say is found once ([`Surface::of`]): which way its surface
//! faces (its shortest axis, averaged with its neighbours', towards the cameras that recorded it), how sure that is, and
//! about how bright the place around it was, which tells a dark thing from a thing in the dark.
//!
//! The lights live in the session's folder ([`FILE`]), not in its result's: they are places in the world, and stay when it
//! is reconstructed again. Everything made from a capture has them ([`apply`], called by crate::edit::read_edited); a view
//! that edits them does the same on the GPU (crate::lights_gpu), which the tests hold to this one.

use crate::gaussians::{logit, rotation_matrix, sigmoid, Gaussians};
use crate::sky::SkyMap;
use anyhow::Context as _;
use bytemuck::{Pod, Zeroable};
use orbiters_core::contracts::frame_record::record_flags;
use orbiters_core::reconstruction as rec;
use orbiters_i18n::tr;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// The lights' file, in the session's folder.
pub const FILE: &str = "capture-lights.json";
/// The most lamps a capture has.
pub const MAX: usize = 8;

/// One lamp, as saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lamp {
    pub id: u32,
    pub on: bool,
    /// Where it is (Unity world, metres).
    pub at: [f32; 3],
    /// Encoded sRGB.
    pub color: [u8; 3],
    /// 0 to 1.
    pub strength: f32,
    /// How far it lights, metres.
    pub reach: f32,
    /// 0 to 1: how soft its shadows' edges are (how large the lamp is).
    pub softness: f32,
    pub shadows: bool,
    /// Its lens flare, 0 (none) to 1.
    pub flare: f32,
}

impl Default for Lamp {
    fn default() -> Self {
        Self { id: 0, on: true, at: [0.0; 3], color: [255, 184, 120], strength: 0.5, reach: 8.0, softness: 0.4, shadows: true, flare: 0.0 }
    }
}

/// A capture's lights, as saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lights {
    /// How much of the light the capture was recorded in stays, 0 to 1.
    pub own: f32,
    pub lamps: Vec<Lamp>,
}

impl Default for Lights {
    fn default() -> Self {
        Self { own: 1.0, lamps: Vec::new() }
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    format: String,
    version: u32,
    lights: Lights,
}

const FORMAT: &str = "orbiters-capture-lights";
const VERSION: u32 = 1;

/// A lamp as the maths takes it (linear light).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
    pub at: [f32; 3],
    pub reach: f32,
    pub power: f32,
    /// Its colour, linear and encoded.
    pub linear: [f32; 3],
    pub encoded: [f32; 3],
    /// Its size, metres.
    pub size: f32,
    pub shadows: bool,
    pub flare: f32,
}

impl Lamp {
    pub(crate) fn spot(&self) -> Option<Spot> {
        let sound = self.at.iter().chain([&self.strength, &self.reach, &self.softness, &self.flare]).all(|v| v.is_finite());
        if !self.on || !sound || self.strength <= 0.0 {
            return None;
        }
        let encoded = self.color.map(|c| f32::from(c) / 255.0);
        let (strength, softness) = (self.strength.min(1.0), self.softness.clamp(0.0, 1.0));
        Some(Spot {
            at: self.at,
            reach: self.reach.clamp(0.5, 100.0),
            // The slider's middle is a strong bulb, its end a floodlight.
            power: 8.0 * strength * strength,
            linear: encoded.map(linear),
            encoded,
            size: 0.02 + 0.4 * softness * softness,
            shadows: self.shadows,
            flare: self.flare.clamp(0.0, 1.0),
        })
    }
}

impl Lights {
    pub(crate) fn spots(&self) -> Vec<Spot> {
        self.lamps.iter().filter_map(Lamp::spot).take(MAX).collect()
    }

    /// How much of the capture's own light stays.
    pub fn own_light(&self) -> f32 {
        if self.own.is_finite() { self.own.clamp(0.0, 1.0) } else { 1.0 }
    }

    /// Whether the capture shows as it was recorded.
    pub fn changes_nothing(&self) -> bool {
        self.own_light() >= 1.0 && self.spots().is_empty()
    }

    /// What they come to, as a word for a generation (crate::edit::generation): nothing when they change nothing.
    pub fn tag(&self) -> String {
        if self.changes_nothing() {
            return String::new();
        }
        let shown = Lights { own: self.own_light(), lamps: self.lamps.iter().filter(|l| l.spot().is_some()).take(MAX).map(|l| Lamp { id: 0, ..l.clone() }).collect() };
        format!("-l{:016x}", crate::edit::content_hash(&serde_json::to_vec(&shown).unwrap_or_default()))
    }

    /// The lights of the capture in `session` (none without their file, or with one that cannot be read).
    pub fn load(session: &Path) -> Self {
        std::fs::read(session.join(FILE)).ok().and_then(|b| serde_json::from_slice::<Saved>(&b).ok()).filter(|s| s.format == FORMAT && s.version <= VERSION).map(|s| s.lights).unwrap_or_default()
    }

    /// Writes them into `session`'s folder, or takes their file away when there is nothing in them.
    pub fn save(&self, session: &Path) -> anyhow::Result<()> {
        let path = session.join(FILE);
        if self.lamps.is_empty() && self.own_light() >= 1.0 {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| tr!("removing {path}", path = path.display())),
                _ => Ok(()),
            };
        }
        let saved = Saved { format: FORMAT.into(), version: VERSION, lights: self.clone() };
        orbiters_core::write_atomic(&path, &serde_json::to_vec_pretty(&saved)?).with_context(|| tr!("writing {path}", path = path.display()))
    }

    /// A colour (encoded sRGB) in what stays of the capture's own light.
    pub fn dimmed(&self, color: [f32; 3]) -> [f32; 3] {
        let own = self.own_light();
        if own >= 1.0 { color } else { color.map(|v| encoded(linear(v) * own)) }
    }

    /// `map` in what stays of the capture's own light.
    pub fn sky(&self, map: &SkyMap) -> SkyMap {
        SkyMap { width: map.width, rgb: map.rgb.par_iter().map(|c| self.dimmed(*c)).collect() }
    }
}

/// The session a result's folder is in.
fn session_of(result: &Path) -> Option<&Path> {
    result.parent()
}

/// The lights of the capture whose result is in `result`.
pub fn of_result(result: &Path) -> Lights {
    session_of(result).map(Lights::load).unwrap_or_default()
}

/// Puts the lights of the capture whose result is in `result` onto its splats `g`: their colours, and the lamps themselves
/// as a few splats more. Returns the lights' [`Lights::tag`].
pub fn apply(result: &Path, g: &mut Gaussians) -> String {
    let lights = of_result(result);
    if !lights.changes_nothing() && !g.is_empty() {
        let surface = Surface::of(g, &session_of(result).map(cameras).unwrap_or_default());
        light(g, &surface, &lights);
    }
    lights.tag()
}

/// The sky map every output of the result in `result` has: the trained one, or a copy of it in what stays of the
/// capture's own light, made when it is not there.
pub fn sky_file(result: &Path) -> Option<PathBuf> {
    let trained = result.join(rec::SKY_FILE);
    if !trained.is_file() {
        return None;
    }
    let lights = of_result(result);
    let percent = (lights.own_light() * 100.0).round() as u32;
    if percent >= 100 {
        return Some(trained);
    }
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let dir = result.join(format!("lit-{percent}"));
    let lit = dir.join(rec::SKY_FILE);
    if modified(&lit).is_some_and(|l| modified(&trained).is_some_and(|t| l >= t)) {
        return Some(lit);
    }
    let made = (|| -> anyhow::Result<()> {
        for e in std::fs::read_dir(result)?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("lit-")) {
            // Only what this function made: the one file, then its folder once empty.
            let _ = std::fs::remove_file(e.path().join(rec::SKY_FILE));
            let _ = std::fs::remove_dir(e.path());
        }
        std::fs::create_dir_all(&dir)?;
        let part = dir.join("sky.part");
        lights.sky(&SkyMap::read(&trained)?).write(&part)?;
        std::fs::rename(&part, &lit)?;
        Ok(())
    })();
    match made {
        Ok(()) => Some(lit),
        Err(e) => {
            eprintln!("the sky in the capture's lights: {e:#}"); // i18n: not shown (the log)
            Some(trained)
        }
    }
}

/// Where the cameras that recorded `session` were: at most 24 of them, spread over the recording.
pub fn cameras(session: &Path) -> Vec<[f32; 3]> {
    let Ok(records) = orbiters_core::bundle::read_records(session) else { return Vec::new() };
    let all: Vec<[f32; 3]> = records
        .iter()
        .filter(|r| r.has(record_flags::KEYFRAME) && r.has(record_flags::STRIP_OK) && r.keyframe_index >= 0)
        .map(|r| crate::camera::Camera::from_strip(&r.camera_to_world, &r.projection, r.width.max(1), r.height.max(1), 1.0).position())
        .filter(|p| p.iter().all(|v| v.is_finite()))
        .collect();
    let step = all.len().div_ceil(24).max(1);
    all.into_iter().step_by(step).collect()
}

/// Encoded sRGB to linear light, carried on in both directions past 0 and 1 (trained colours go there: a bright bulb).
pub(crate) fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Linear light to encoded sRGB, the inverse of [`linear`].
pub(crate) fn encoded(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-12);
    a.map(|v| v / l)
}

fn smooth_step(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A direction on the unfolded octahedron, each coordinate 0 to 1.
fn octahedron(d: [f32; 3]) -> [f32; 2] {
    let s = (d[0].abs() + d[1].abs() + d[2].abs()).max(1e-12);
    let (mut u, mut v) = (d[0] / s, d[1] / s);
    if d[2] < 0.0 {
        (u, v) = ((1.0 - v.abs()).copysign(u), (1.0 - u.abs()).copysign(v));
    }
    [u * 0.5 + 0.5, v * 0.5 + 0.5]
}

/// The direction at a place of the unfolded octahedron.
fn direction(p: [f32; 2]) -> [f32; 3] {
    let (mut x, mut y) = (p[0] * 2.0 - 1.0, p[1] * 2.0 - 1.0);
    let z = 1.0 - x.abs() - y.abs();
    if z < 0.0 {
        (x, y) = ((1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y));
    }
    unit([x, y, z])
}

fn pack_direction(d: [f32; 3]) -> u32 {
    let c = octahedron(d).map(|v| (((v * 2.0 - 1.0).clamp(-1.0, 1.0) * 32767.0).round() as i16) as u16);
    u32::from(c[0]) | u32::from(c[1]) << 16
}

fn unpack_direction(d: u32) -> [f32; 3] {
    direction([d as u16, (d >> 16) as u16].map(|c| f32::from(c as i16).max(-32767.0) / 32767.0 * 0.5 + 0.5))
}

fn pack_shares(a: f32, b: f32) -> u32 {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u32;
    c(a) | c(b) << 16
}

fn unpack_shares(p: u32) -> [f32; 2] {
    [p & 0xFFFF, p >> 16].map(|c| c as f32 / 65535.0)
}

/// Not lit: the sky, and what is no splat.
pub(crate) const FAR: u32 = 1;
/// Which side it faces is not known (no recorded camera): lit from both.
pub(crate) const BOTH: u32 = 2;

/// What a lamp's light needs of one splat (32 bytes, as lights.wgsl reads them).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Skin {
    /// Its colour as trained (encoded sRGB).
    base: [f32; 3],
    /// About how bright the place around it is (linear).
    around: f32,
    /// Which way its surface faces ([`pack_direction`]).
    normal: u32,
    /// How sure that is, and how much of a light it takes ([`pack_shares`]): badly recorded splats, thick and turned every way, hang as fog before a
    /// surface, and lit as one they show as a coloured haze.
    sure: u32,
    flags: u32,
    pad: u32,
}

/// The surfaces of a set of splats, in their order.
pub struct Surface {
    pub skins: Vec<Skin>,
}

/// A splat's axes, the shortest first, and their lengths.
struct Axes {
    axes: [[f32; 3]; 3],
    lengths: [f32; 3],
}

fn axes(g: &Gaussians, i: usize) -> Axes {
    let r = rotation_matrix(g.rotations[i]);
    let s = g.log_scales[i].map(f32::exp);
    let mut order = [0usize, 1, 2];
    order.sort_by(|a, b| s[*a].total_cmp(&s[*b]));
    Axes { axes: order.map(|k| [r[0][k], r[1][k], r[2][k]]), lengths: order.map(|k| s[k]) }
}

/// Points put into cells of one size, to average over a cell and the 26 around it.
struct Cells {
    /// Each filled cell's key, in order, and where its points start in `points`.
    keys: Vec<u64>,
    starts: Vec<u32>,
    points: Vec<u32>,
    /// Each point's cell.
    of: Vec<u32>,
}

impl Cells {
    fn new(points: &[[f32; 3]], size: f32) -> Self {
        const HALF: f32 = (1 << 20) as f32;
        let place = |v: f32| ((v / size).floor() + HALF).clamp(1.0, HALF * 2.0 - 2.0) as u64;
        let mut sorted: Vec<(u64, u32)> = points.par_iter().enumerate().map(|(i, p)| (place(p[0]) << 42 | place(p[1]) << 21 | place(p[2]), i as u32)).collect();
        sorted.par_sort_unstable();
        let (mut keys, mut starts, mut of) = (Vec::new(), Vec::new(), vec![0u32; points.len()]);
        for (at, (key, i)) in sorted.iter().enumerate() {
            if keys.last() != Some(key) {
                keys.push(*key);
                starts.push(at as u32);
            }
            of[*i as usize] = keys.len() as u32 - 1;
        }
        starts.push(points.len() as u32);
        Self { keys, starts, points: sorted.into_iter().map(|(_, i)| i).collect(), of }
    }

    /// The mean of `value` (its weight last) in each cell, its neighbours counting half for each step away.
    fn mean<const K: usize>(&self, value: impl Fn(usize) -> [f64; K] + Sync) -> Vec<[f64; K]> {
        let own: Vec<[f64; K]> = (0..self.keys.len())
            .into_par_iter()
            .map(|c| {
                let mut sum = [0.0; K];
                for i in &self.points[self.starts[c] as usize..self.starts[c + 1] as usize] {
                    let v = value(*i as usize);
                    for k in 0..K - 1 {
                        sum[k] += v[k] * v[K - 1];
                    }
                    sum[K - 1] += v[K - 1];
                }
                sum
            })
            .collect();
        self.keys
            .par_iter()
            .map(|key| {
                let mut sum = [0.0; K];
                for (a, b) in [(-1i64, -1i64), (-1, 0), (-1, 1), (0, -1), (0, 0), (0, 1), (1, -1), (1, 0), (1, 1)] {
                    let row = key.wrapping_add_signed(a << 42).wrapping_add_signed(b << 21);
                    let mut at = self.keys.partition_point(|k| *k < row - 1);
                    while at < self.keys.len() && self.keys[at] <= row + 1 {
                        let w = 0.5f64.powi((a.abs() + b.abs()) as i32 + i32::from(self.keys[at] != row));
                        for k in 0..K {
                            sum[k] += own[at][k] * w;
                        }
                        at += 1;
                    }
                }
                let w = sum[K - 1].max(1e-30);
                for v in &mut sum[..K - 1] {
                    *v /= w;
                }
                sum
            })
            .collect()
    }
}

/// The main direction of a symmetric tensor (xx, yy, zz, xy, xz, yz), and how far it stands out from the next (0 to 1).
fn main_direction(t: &[f64]) -> ([f32; 3], f32) {
    let mut m = [[t[0], t[3], t[4]], [t[3], t[1], t[5]], [t[4], t[5], t[2]]];
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0f64]];
    // Jacobi's rotations: a 3 × 3 is still after a few rounds.
    for _ in 0..8 {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if m[p][q].abs() < 1e-15 {
                continue;
            }
            let theta = (m[q][q] - m[p][p]) / (2.0 * m[p][q]);
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for k in 0..3 {
                let (a, b) = (m[k][p], m[k][q]);
                (m[k][p], m[k][q]) = (c * a - s * b, s * a + c * b);
            }
            for k in 0..3 {
                let (a, b) = (m[p][k], m[q][k]);
                (m[p][k], m[q][k]) = (c * a - s * b, s * a + c * b);
            }
            for row in &mut v {
                let (a, b) = (row[p], row[q]);
                (row[p], row[q]) = (c * a - s * b, s * a + c * b);
            }
        }
    }
    let mut order = [0usize, 1, 2];
    order.sort_by(|a, b| m[*b][*b].total_cmp(&m[*a][*a]));
    let (first, second) = (m[order[0]][order[0]], m[order[1]][order[1]]);
    ([v[0][order[0]], v[1][order[0]], v[2][order[0]]].map(|x| x as f32), ((first - second) / first.max(1e-9)).clamp(0.0, 1.0) as f32)
}

/// The cells the surfaces' directions are averaged in, and those the light around is (metres).
const FACING_CELL: f32 = 0.12;
const AROUND_CELL: f32 = 1.0;

impl Surface {
    /// The surfaces of `g`, recorded from `cameras`.
    pub fn of(g: &Gaussians, cameras: &[[f32; 3]]) -> Self {
        let n = g.len();
        let far: Vec<bool> = (0..n).into_par_iter().map(|i| g.sky.get(i).copied().unwrap_or(false) || !g.is_finite(i)).collect();
        let places: Vec<[f32; 3]> = (0..n).into_par_iter().map(|i| if far[i] && !g.is_finite(i) { [0.0; 3] } else { g.means[i] }).collect();
        // How much each says about its cell: how much of a surface it covers, flat ones above all.
        let mut weights: Vec<f32> = (0..n)
            .into_par_iter()
            .map(|i| {
                if far[i] {
                    return 0.0;
                }
                let [s0, s1, s2] = axes(g, i).lengths;
                let flat = 1.0 - s0 / s1.max(1e-9);
                sigmoid(g.opacity_logits[i]) * s1 * s2 * flat * flat
            })
            .collect();
        let most = {
            let mut w: Vec<f32> = weights.iter().zip(&far).filter(|(_, f)| !**f).map(|(w, _)| *w).collect();
            let at = w.len() * 99 / 100;
            if w.is_empty() { 0.0 } else { *w.select_nth_unstable_by(at, f32::total_cmp).1 }
        };
        weights.par_iter_mut().for_each(|w| *w = w.min(most));
        let cells = Cells::new(&places, FACING_CELL);
        let facing: Vec<([f32; 3], f32)> = cells
            .mean(|i| {
                if far[i] {
                    return [0.0; 7];
                }
                let [x, y, z] = axes(g, i).axes[0].map(f64::from);
                [x * x, y * y, z * z, x * y, x * z, y * z, f64::from(weights[i]) + 1e-12]
            })
            .par_iter()
            .map(|t| main_direction(t))
            .collect();
        let room = Cells::new(&places, AROUND_CELL);
        let around = room.mean(|i| {
            let c = g.colors[i].map(|v| linear(v).clamp(0.0, 1.0));
            let [_, s1, s2] = axes(g, i).lengths;
            let w = if far[i] { 0.0 } else { f64::from(sigmoid(g.opacity_logits[i]) * s1 * s2) + 1e-12 };
            // The mean of the roots: one lamp in a dark room does not make the room bright.
            [if far[i] { 0.0 } else { f64::from(dot(c, [0.2126, 0.7152, 0.0722])).sqrt() }, w]
        });
        let skins = (0..n)
            .into_par_iter()
            .map(|i| {
                let base = g.colors[i];
                if far[i] {
                    return Skin { base, around: 0.0, normal: 0, sure: 0, flags: FAR, pad: 0 };
                }
                let a = axes(g, i);
                let [s0, s1, _] = a.lengths;
                let flat = 1.0 - s0 / s1.max(1e-9);
                let (mean, sure) = facing[cells.of[i] as usize];
                let own = if dot(a.axes[0], mean) < 0.0 { a.axes[0].map(|v| -v) } else { a.axes[0] };
                let k = flat * 0.6;
                let mut normal = unit(std::array::from_fn(|c| own[c] * k + mean[c] * (1.0 - k)));
                let mut seen_from = [0.0f32; 3];
                for c in cameras {
                    let v = sub(*c, g.means[i]);
                    let w = dot(v, v).max(0.05).powf(-1.5);
                    for k in 0..3 {
                        seen_from[k] += v[k] * w;
                    }
                }
                if dot(normal, seen_from) < 0.0 {
                    normal = normal.map(|v| -v);
                }
                let recorded = match g.seen.get(i).map(|s| s.weight) {
                    Some(w) if w >= 0.0 => 0.3 + 0.7 * smooth_step(0.0, 0.03, w),
                    _ => 1.0,
                };
                let takes = (0.15 + 0.85 * smooth_step(0.25, 0.7, sure)) / (1.0 + (s0 / 0.05).powi(2)) * recorded;
                let around = around[room.of[i] as usize][0] as f32;
                Skin { base, around: around * around, normal: pack_direction(normal), sure: pack_shares(sure, takes), flags: if cameras.is_empty() { BOTH } else { 0 }, pad: 0 }
            })
            .collect();
        Self { skins }
    }
}

/// A shadow map's width: how near what stands in each direction from the lamp is.
pub(crate) const SHADOW: usize = 512;
/// The faintest splat that stands in the light's way.
const OPAQUE: f32 = 0.06;

/// The nearest splat in each direction from `lamp`: each stands there with a chance of its opacity, which over a few
/// texels is a shadow as faint as it is.
fn shadow_map(g: &Gaussians, surface: &Surface, lamp: &Spot) -> Vec<f32> {
    let map: Vec<AtomicU32> = (0..SHADOW * SHADOW).map(|_| AtomicU32::new(f32::MAX.to_bits())).collect();
    let res = SHADOW as f32;
    (0..g.len()).into_par_iter().for_each(|i| {
        let alpha = sigmoid(g.opacity_logits[i]);
        if surface.skins[i].flags & FAR != 0 || alpha < OPAQUE {
            return;
        }
        let to = sub(g.means[i], lamp.at);
        let d = dot(to, to).sqrt();
        if !(0.05..=lamp.reach).contains(&d) {
            return;
        }
        let a = axes(g, i);
        let [_, s1, s2] = a.lengths;
        let p = octahedron(to).map(|v| v * res);
        let r = (2.2 * s2 / d * res * 0.36 + 1.0).min(40.0);
        let across = dot(a.axes[0], to);
        let (w1, w2) = (1.0 / (s1 * s1 + 1e-8), 1.0 / (s2 * s2 + 1e-8));
        let span = |c: f32| (c - r).floor().max(0.0) as usize..((c + r).floor() as isize + 1).clamp(0, SHADOW as isize) as usize;
        for y in span(p[1]) {
            for x in span(p[0]) {
                let e = direction([(x as f32 + 0.5) / res, (y as f32 + 0.5) / res]);
                // Where the ray meets the splat's plane; seen from its side, its middle's distance.
                let slope = dot(a.axes[0], e);
                let q = if slope.abs() > 0.08 && across / slope > 0.0 { across / slope } else { dot(e, to) };
                if q <= 0.0 {
                    continue;
                }
                let h: [f32; 3] = std::array::from_fn(|k| e[k] * q - to[k]);
                let (u, v) = (dot(a.axes[1], h), dot(a.axes[2], h));
                let m = u * u * w1 + v * v * w2;
                if m > 9.0 {
                    continue;
                }
                let chance = ((i as u32).wrapping_mul(73_856_093) ^ (x as u32).wrapping_mul(19_349_663) ^ (y as u32).wrapping_mul(83_492_791)) & 1023;
                if alpha * (-0.5 * m).exp() * 1024.0 > chance as f32 {
                    map[y * SHADOW + x].fetch_min(q.to_bits(), Ordering::Relaxed);
                }
            }
        }
    });
    map.into_iter().map(|v| f32::from_bits(v.into_inner())).collect()
}

/// The taps that look for what stands in the way, and those that weigh it.
const BLOCKERS: usize = 8;
const TAPS: usize = 24;

/// How much of `lamp` splat `i` sees, `away` from the lamp at distance `d`: a disc of the lamp's size looked at through
/// the map, so that a shadow is sharp where a thing stands and soft further off.
fn seen_share(map: &[f32], lamp: &Spot, away: [f32; 3], d: f32, longest: f32, i: usize) -> f32 {
    let a = away;
    let t = unit(if a[1].abs() < 0.9 { [a[2], 0.0, -a[0]] } else { [0.0, -a[2], a[1]] });
    let b = [a[1] * t[2] - a[2] * t[1], a[2] * t[0] - a[0] * t[2], a[0] * t[1] - a[1] * t[0]];
    let turn = (i as u32).wrapping_mul(2_654_435_769) as f32 / 4_294_967_296.0 * std::f32::consts::TAU;
    let near = |k: usize, of: usize, r: f32| {
        let r = r * ((k as f32 + 0.5) / of as f32).sqrt();
        let (s, c) = (turn + k as f32 * 2.399_963).sin_cos();
        let p = octahedron(std::array::from_fn(|j| a[j] + (t[j] * c + b[j] * s) * r));
        let [x, y] = p.map(|v| ((v * SHADOW as f32) as usize).min(SHADOW - 1));
        map[y * SHADOW + x]
    };
    let front = d - (0.03 + 0.012 * d + 0.6 * longest.min(0.15));
    let (mut sum, mut found) = (0.0, 0.0);
    for k in 0..BLOCKERS {
        let z = near(k, BLOCKERS, (lamp.size / d.max(0.3) * 1.2 + 0.006).min(0.12));
        if z < front {
            sum += z;
            found += 1.0;
        }
    }
    if found == 0.0 {
        return 1.0;
    }
    let z = sum / found;
    let r = (lamp.size * (d - z) / z.max(0.05) / d).clamp(0.006, 0.12);
    let edge = 0.03 + 0.01 * d;
    (0..TAPS).map(|k| (1.0 + (near(k, TAPS, r) - front) / edge).clamp(0.0, 1.0)).sum::<f32>() / TAPS as f32
}

/// What `lamp` adds to splat `i` (linear, before the splat's own brightness limits it).
fn added(g: &Gaussians, skin: &Skin, lamp: &Spot, map: Option<&[f32]>, i: usize) -> [f32; 3] {
    let to = sub(lamp.at, g.means[i]);
    let d = dot(to, to).sqrt();
    if d >= lamp.reach {
        return [0.0; 3];
    }
    let [sure, takes] = unpack_shares(skin.sure);
    let facing = dot(unpack_direction(skin.normal), to) / d.max(1e-4);
    let facing = if skin.flags & BOTH != 0 { facing.abs() } else { facing };
    // Where a surface's direction is unsure (leaves, hair), light goes round it.
    let wrap = 0.12 + 0.38 * (1.0 - sure);
    let lambert = ((facing + wrap) / (1.0 + wrap)).max(0.0);
    let end = 1.0 - (d / lamp.reach).powi(4);
    let mut e = lamp.power * end * end / (d * d + 0.04 + lamp.size * lamp.size) * lambert * takes;
    if e < 1e-4 {
        return [0.0; 3];
    }
    if let Some(map) = map {
        let longest = g.log_scales[i].iter().fold(f32::MIN, |a, b| a.max(*b)).exp();
        e *= seen_share(map, lamp, to.map(|v| -v / d), d, longest, i);
    }
    std::array::from_fn(|c| e * lamp.linear[c] * (linear(skin.base[c]).max(0.0) / skin.around.max(0.004) * 0.32).min(0.9))
}

/// A splat's colour with `add` over what stays of its own light: the more there is already, the less a light adds.
fn lit(base: [f32; 3], own: f32, add: [f32; 3]) -> [f32; 3] {
    if own >= 1.0 && add == [0.0; 3] {
        return base;
    }
    std::array::from_fn(|c| {
        let b = linear(base[c]) * own;
        encoded(b + (1.0 - b).max(0.0) * (1.0 - (-add[c]).exp()))
    })
}

/// The colours of `g` in `lights`.
pub fn colors(g: &Gaussians, surface: &Surface, lights: &Lights) -> Vec<[f32; 3]> {
    let spots = lights.spots();
    let maps: Vec<Option<Vec<f32>>> = spots.iter().map(|s| s.shadows.then(|| shadow_map(g, surface, s))).collect();
    let own = lights.own_light();
    surface
        .skins
        .par_iter()
        .enumerate()
        .map(|(i, skin)| {
            let mut add = [0.0f32; 3];
            if skin.flags & FAR == 0 {
                for (s, m) in spots.iter().zip(&maps) {
                    let a = added(g, skin, s, m.as_deref(), i);
                    for c in 0..3 {
                        add[c] += a[c];
                    }
                }
            }
            lit(skin.base, own, add)
        })
        .collect()
}

/// A lamp's body and glow: how wide (metres), how opaque, and how white each of its layers is.
pub(crate) const GLOW: [[f32; 3]; 4] = [[0.028, 0.98, 0.85], [0.07, 0.35, 0.45], [0.2, 0.10, 0.2], [0.5, 0.035, 0.1]];

/// Lights `g`: its colours, and each lamp as a few round splats, so that it hides behind things as they do. A lens flare
/// belongs to a flat picture; here it makes the glow wider.
pub fn light(g: &mut Gaussians, surface: &Surface, lights: &Lights) {
    g.colors = colors(g, surface, lights);
    for s in lights.spots() {
        let wide = (s.flare > 0.0).then_some([0.95, 0.07 * s.flare, 0.15]);
        for [size, alpha, white] in GLOW.into_iter().chain(wide) {
            g.push(s.at, [size.ln(); 3], [1.0, 0.0, 0.0, 0.0], logit(alpha), s.encoded.map(|c| c * (1.0 - white) + white));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A floor of flat splats 4 m across at y 0, seen from above, and a plate 0.8 m across a metre over its middle.
    pub(crate) fn floor_and_plate() -> Gaussians {
        let mut g = Gaussians::default();
        let up = crate::gaussians::quat_from_z([0.0, 1.0, 0.0]);
        for x in -40..=40 {
            for z in -40..=40 {
                g.push([x as f32 * 0.05, 0.0, z as f32 * 0.05], [0.04f32.ln(), 0.04f32.ln(), 0.002f32.ln()], up, 4.0, [0.3; 3]);
            }
        }
        for x in -8..=8 {
            for z in -8..=8 {
                g.push([x as f32 * 0.05, 1.0, z as f32 * 0.05], [0.04f32.ln(), 0.04f32.ln(), 0.002f32.ln()], up, 6.0, [0.3; 3]);
            }
        }
        g
    }

    fn at(g: &Gaussians, p: [f32; 3]) -> usize {
        (0..g.len()).min_by(|a, b| dot(sub(g.means[*a], p), sub(g.means[*a], p)).total_cmp(&dot(sub(g.means[*b], p), sub(g.means[*b], p)))).unwrap()
    }

    fn bright(c: [f32; 3]) -> f32 {
        c.iter().sum()
    }

    #[test]
    fn a_light_brightens_what_faces_it_by_its_distance_and_a_thing_between_casts_a_shadow() {
        let g = floor_and_plate();
        let surface = Surface::of(&g, &[[0.0, 3.0, 0.0], [1.0, 2.5, 1.0]]);
        let normal = unpack_direction(surface.skins[at(&g, [1.0, 0.0, 1.0])].normal);
        assert!(normal[1] > 0.99, "the floor faces the cameras: {normal:?}");
        let lamp = Lamp { at: [0.0, 2.0, 0.0], reach: 6.0, color: [255, 128, 64], softness: 0.2, ..Default::default() };
        let lights = Lights { own: 1.0, lamps: vec![lamp.clone()] };
        let c = colors(&g, &surface, &lights);
        let (near, far, under) = (at(&g, [1.1, 0.0, 0.0]), at(&g, [2.0, 0.0, 2.0]), at(&g, [0.0, 0.0, 0.0]));
        assert!(bright(c[near]) > bright(g.colors[near]) + 0.1, "{:?}", c[near]);
        assert!(bright(c[near]) > bright(c[far]) && bright(c[far]) > bright(g.colors[far]));
        assert!(c[near][0] > c[near][1] && c[near][1] > c[near][2], "in its colour");
        assert!(bright(c[under]) < bright(g.colors[under]) + 0.02, "the plate's shadow: {:?}", c[under]);
        // Without shadows the middle is the brightest.
        let open = colors(&g, &surface, &Lights { lamps: vec![Lamp { shadows: false, ..lamp.clone() }], ..Default::default() });
        assert!(bright(open[under]) > bright(open[near]));
        // From below, the floor keeps its colour (it faces away), out of reach too, and turned off or at no strength exactly.
        for dark in [Lamp { at: [1.1, -1.0, 0.0], ..lamp.clone() }, Lamp { at: [0.0, 20.0, 0.0], ..lamp.clone() }] {
            let c = colors(&g, &surface, &Lights { lamps: vec![dark], ..Default::default() });
            assert!((bright(c[near]) - bright(g.colors[near])).abs() < 0.02);
        }
        for off in [Lamp { on: false, ..lamp.clone() }, Lamp { strength: 0.0, ..lamp.clone() }, Lamp { at: [f32::NAN; 3], ..lamp }] {
            let lights = Lights { lamps: vec![off], ..Default::default() };
            assert!(lights.changes_nothing() && lights.tag().is_empty());
            assert_eq!(colors(&g, &surface, &lights), g.colors);
        }
    }

    #[test]
    fn fog_takes_less_of_a_light_than_a_surface() {
        let mut g = floor_and_plate();
        let first = g.len();
        for i in 0..60 {
            let a = i as f32 * 2.4;
            // Round, thick, turned every way.
            g.push([1.2 + 0.2 * a.sin(), 0.6 + 0.004 * i as f32, 1.2 + 0.2 * a.cos()], [0.12f32.ln(), 0.1f32.ln(), 0.09f32.ln()], [1.0, a.sin(), a.cos(), 0.3], -1.0, [0.3; 3]);
        }
        let surface = Surface::of(&g, &[[0.0, 3.0, 0.0]]);
        let takes = |i: usize| unpack_shares(surface.skins[i].sure)[1];
        let fog = (first..g.len()).map(takes).fold(0.0, f32::max);
        assert!(fog < 0.35 && takes(at(&g, [-1.0, 0.0, -1.0])) > 0.9, "{fog}");
    }

    #[test]
    fn the_captures_own_light_dims_everything_and_the_sky_with_it() {
        let mut g = floor_and_plate();
        g.push([0.0, 300.0, 0.0], [2.0; 3], [1.0, 0.0, 0.0, 0.0], 4.0, [0.8; 3]);
        *g.sky.last_mut().unwrap() = true;
        // A bulb brighter than white keeps its colour while nothing changes.
        g.colors[0] = [1.4, 1.1, -0.02];
        let surface = Surface::of(&g, &[]);
        let half = Lights { own: 0.5, lamps: Vec::new() };
        let c = colors(&g, &surface, &half);
        for i in [0, 5, g.len() - 1] {
            for k in 0..3 {
                assert!((linear(c[i][k]) - 0.5 * linear(g.colors[i][k])).abs() < 1e-5);
            }
        }
        let sky = SkyMap { width: 4, rgb: vec![[0.8, 0.5, 0.2]; 8] };
        assert!((linear(half.sky(&sky).rgb[3][0]) - 0.5 * linear(0.8)).abs() < 1e-5);
        assert_eq!(Lights::default().tag(), "");
        assert_ne!(half.tag(), Lights { own: 0.6, ..Default::default() }.tag());
    }

    #[test]
    fn lights_are_saved_with_the_capture_and_everything_made_from_it_has_them() {
        let session = std::env::temp_dir().join(format!("orbiters-lights-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&session);
        let result = session.join(rec::DIR);
        std::fs::create_dir_all(&result).unwrap();
        let g = floor_and_plate();
        let ply = result.join(rec::PLY_FILE);
        crate::ply::write(&ply, &g).unwrap();
        SkyMap { width: 4, rgb: vec![[0.8, 0.5, 0.2]; 8] }.write(&result.join(rec::SKY_FILE)).unwrap();
        let plain = crate::edit::read_edited(&ply).unwrap();
        assert_eq!((plain.0.len(), plain.2.as_str()), (g.len(), crate::edit::UNEDITED));
        assert_eq!(sky_file(&result), Some(result.join(rec::SKY_FILE)));
        let lights = Lights { own: 0.7, lamps: vec![Lamp { id: 3, at: [1.0, 1.5, 0.0], flare: 0.5, ..Default::default() }] };
        lights.save(&session).unwrap();
        assert_eq!(Lights::load(&session), lights);
        let (lit, removed, generation) = crate::edit::read_edited(&ply).unwrap();
        assert_eq!((lit.len(), removed), (g.len() + 5, 0), "the lamp and its wider glow");
        assert_ne!(lit.colors[..g.len()], plain.0.colors[..]);
        assert_eq!(generation, format!("{}{}", crate::edit::UNEDITED, lights.tag()));
        assert_eq!(crate::edit::generation(&result).unwrap(), generation, "what a share checks again");
        // The view itself reads the splats as trained: it draws the lights over them.
        assert_eq!(crate::edit::read_for_view(&ply).unwrap().0.len(), g.len());
        let lit_sky = sky_file(&result).unwrap();
        assert_eq!(lit_sky.file_name().unwrap(), rec::SKY_FILE);
        assert!(SkyMap::read(&lit_sky).unwrap().rgb[0][0] < 0.72);
        // Another share of the own light makes another map, and the first one goes.
        Lights { own: 0.4, ..Default::default() }.save(&session).unwrap();
        assert!(SkyMap::read(&sky_file(&result).unwrap()).unwrap().rgb[0][0] < 0.6 && !lit_sky.exists());
        // Taken away again: nothing is left of them.
        Lights::default().save(&session).unwrap();
        assert!(!session.join(FILE).exists());
        assert_eq!(crate::edit::read_edited(&ply).unwrap().2, crate::edit::UNEDITED);
        // A file that is none changes nothing.
        std::fs::write(session.join(FILE), b"{\"format\":\"other\"}").unwrap();
        assert_eq!(Lights::load(&session), Lights::default());
        std::fs::remove_dir_all(&session).unwrap();
    }

    #[test]
    fn directions_and_shares_come_back_as_they_were_packed() {
        for i in 0..200 {
            let a = i as f32 * 2.4;
            let y = i as f32 / 100.0 - 1.0;
            let r = (1.0 - y * y).max(0.0).sqrt();
            let d = [r * a.cos(), y, r * a.sin()];
            assert!(dot(unpack_direction(pack_direction(d)), d) > 0.99999, "{d:?}");
        }
        let [a, b] = unpack_shares(pack_shares(0.25, 1.0));
        assert!((a - 0.25).abs() < 1e-4 && b == 1.0);
        for c in [-0.3, 0.0, 0.02, 0.5, 1.0, 1.6] {
            assert!((encoded(linear(c)) - c).abs() < 1e-4);
        }
    }
}
