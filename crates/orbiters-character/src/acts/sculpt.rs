//! Shapes made in code: skins pulled over a grid of points, tubes along a line, things turned on a lathe, and pictures of wood
//! and cloth. Smooth where a skin goes on, sharp where two meet.
use crate::thing::{Material, Mesh, Picture};
use super::kit::*;
use std::f32::consts::TAU;
use std::sync::Arc;

/// The same number for the same three, 0 to 1.
pub fn chance(a: u32, b: u32, c: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77) ^ c.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    ((h ^ (h >> 15)) & 0xFF_FFFF) as f32 / 16_777_215.0
}
/// -1 to 1.
pub fn either(a: u32, b: u32, c: u32) -> f32 {
    chance(a, b, c) * 2.0 - 1.0
}

/// One point of a skin.
#[derive(Clone, Copy)]
pub struct Point {
    pub at: Vec3,
    pub color: Vec3,
    pub uv: [f32; 2],
}
impl Point {
    pub fn new(at: Vec3, color: Vec3) -> Self {
        Self { at, color, uv: [0.0; 2] }
    }
    pub fn uv(self, u: f32, v: f32) -> Self {
        Self { uv: [u, v], ..self }
    }
}

/// A mesh being made.
#[derive(Default)]
pub struct Clay {
    m: Mesh,
}
impl Clay {
    /// What follows is of this stuff.
    pub fn of(&mut self, stuff: Material) -> &mut Self {
        self.m.materials.push(stuff);
        let from = self.m.indices.len() as u32;
        self.m.parts.push((from..from, self.m.materials.len() - 1));
        self
    }
    /// A skin over `n` by `m` points, `f(i, j)`; `round`: the last row in j is followed by the first.
    pub fn skin(&mut self, n: usize, m: usize, round: bool, f: impl Fn(usize, usize) -> Point) -> &mut Self {
        let base = self.m.positions.len() as u32;
        let p: Vec<Point> = (0..n).flat_map(|i| (0..m).map(move |j| (i, j))).map(|(i, j)| f(i, j)).collect();
        let at = |i: usize, j: usize| p[i * m + j].at;
        for i in 0..n {
            for j in 0..m {
                let (before, after) = if round { ((j + m - 1) % m, (j + 1) % m) } else { (j.saturating_sub(1), (j + 1).min(m - 1)) };
                let side = at(i, after) - at(i, before);
                let mut along = at((i + 1).min(n - 1), j) - at(i.saturating_sub(1), j);
                let mut side = side;
                // Where a ring closes to a point, the next one tells.
                if side.length_squared() < 1e-12 {
                    let k = if i == 0 { 1.min(n - 1) } else { i.saturating_sub(1) };
                    side = at(k, after) - at(k, before);
                }
                if along.length_squared() < 1e-14 {
                    along = Vec3::Y;
                }
                let x = p[i * m + j];
                self.m.positions.push(x.at);
                self.m.normals.push(side.cross(along).normalize_or(Vec3::Y));
                self.m.colors.push(x.color.extend(1.0));
                self.m.uvs.push(x.uv.into());
            }
        }
        for i in 0..n - 1 {
            for j in 0..if round { m } else { m - 1 } {
                let k = (j + 1) % m;
                let [a, b, c, d] = [(i, j), (i, k), (i + 1, j), (i + 1, k)].map(|(i, j)| base + (i * m + j) as u32);
                self.m.indices.extend([a, b, c, b, d, c]);
            }
        }
        if let Some(p) = self.m.parts.last_mut() {
            p.0.end = self.m.indices.len() as u32;
        }
        self
    }
    /// A tube along a line; `ring(i, turn)` is how far its skin is from the line there and its color. Closed at both ends.
    pub fn tube(&mut self, line: &[Vec3], sides: usize, ring: impl Fn(usize, f32) -> (f32, Vec3)) -> &mut Self {
        let n = line.len();
        // A frame that is carried along and never twists.
        let way = |i: usize| (line[(i + 1).min(n - 1)] - line[i.saturating_sub(1)]).normalize_or(Vec3::X);
        let mut up = way(0).any_orthonormal_vector();
        let frames: Vec<[Vec3; 2]> = (0..n)
            .map(|i| {
                let d = way(i);
                up = (up - d * up.dot(d)).normalize_or(d.any_orthonormal_vector());
                [up, d.cross(up)]
            })
            .collect();
        // Doubled at the ends, so that they close.
        self.skin(n + 2, sides, true, |i, j| {
            let k = i.clamp(1, n) - 1;
            let a = j as f32 / sides as f32 * TAU;
            let (r, c) = ring(k, a);
            let r = if i == 0 || i == n + 1 { 0.0 } else { r };
            Point::new(line[k] + (frames[k][0] * a.cos() + frames[k][1] * a.sin()) * r, c).uv(k as f32 / (n - 1).max(1) as f32, j as f32 / sides as f32)
        })
    }
    /// Turned round `y`: `(radius, height)` from one end to the other.
    pub fn lathe(&mut self, side: &[(f32, f32)], sides: usize, f: impl Fn(usize, f32, Vec3) -> (Vec3, Vec3)) -> &mut Self {
        self.skin(side.len(), sides, true, |i, j| {
            let a = j as f32 / sides as f32 * TAU;
            let (at, color) = f(i, a, vec3(a.cos() * side[i].0, side[i].1, a.sin() * side[i].0));
            Point::new(at, color).uv(j as f32 / sides as f32, i as f32 / (side.len() - 1) as f32)
        })
    }
    /// A thin rod: as [`Clay::tube`], open where it begins and pointed where it ends.
    pub fn rod(&mut self, line: &[Vec3], sides: usize, ring: impl Fn(usize, f32) -> (f32, Vec3)) -> &mut Self {
        let n = line.len();
        let way = (line[n - 1] - line[0]).normalize_or(Vec3::X);
        let up = way.any_orthonormal_vector();
        let side = way.cross(up);
        self.skin(n, sides, true, |i, j| {
            let a = j as f32 / sides as f32 * TAU;
            let (r, c) = ring(i, a);
            Point::new(line[i] + (up * a.cos() + side * a.sin()) * if i == n - 1 { r * 0.25 } else { r }, c)
        })
    }
    /// How many points there are, for [`Clay::moved_since`].
    pub fn mark(&self) -> usize {
        self.m.positions.len()
    }
    pub fn moved_since(&mut self, mark: usize, at: Vec3, turn: Quat) -> &mut Self {
        self.m.positions[mark..].iter_mut().for_each(|p| *p = at + turn * *p);
        self.m.normals[mark..].iter_mut().for_each(|n| *n = turn * *n);
        self
    }
    pub fn done(&mut self) -> Arc<Mesh> {
        std::mem::take(&mut self.m).new()
    }
}

/// A line through points, round between them.
pub fn line(p: &[Vec3], n: usize) -> Vec<Vec3> {
    let at = |i: isize| p[i.clamp(0, p.len() as isize - 1) as usize];
    (0..n)
        .map(|k| {
            let x = k as f32 / (n - 1) as f32 * (p.len() - 1) as f32;
            let i = (x.floor() as isize).min(p.len() as isize - 2);
            let t = x - i as f32;
            let [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
            (b * 2.0 + (c - a) * t + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t * t + (b * 3.0 - a - c * 3.0 + d) * t * t * t) * 0.5
        })
        .collect()
}

/// Smooth noise that goes on round both edges after `w` by `h` cells.
fn cells(x: f32, y: f32, w: u32, h: u32, seed: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (smooth(x - i), smooth(y - j));
    let at = |a: f32, b: f32| chance((a as i64).rem_euclid(i64::from(w)) as u32, (b as i64).rem_euclid(i64::from(h)) as u32, seed);
    (at(i, j) * (1.0 - u) + at(i + 1.0, j) * u) * (1.0 - v) + (at(i, j + 1.0) * (1.0 - u) + at(i + 1.0, j + 1.0) * u) * v
}

/// Old oiled wood, its grain along u, with a few knots. To be multiplied with a color.
pub fn wood() -> Arc<Picture> {
    const W: u32 = 512;
    const H: u32 = 128;
    let knots = [(0.17, 0.32), (0.46, 0.74), (0.71, 0.22), (0.88, 0.62)];
    let mut px = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        for x in 0..W {
            let (u, v) = (x as f32 / W as f32, y as f32 / H as f32);
            // The grain goes round the knots.
            let (mut lift, mut dark) = (0.0, 0.0f32);
            for (a, b) in knots {
                let (dx, dy) = ((u - a) * 9.0, (v - b + 1.5).rem_euclid(1.0) - 0.5);
                let near = (-(dx * dx + dy * dy * 30.0) * 3.0).exp();
                lift += near * dy.signum() * 0.10;
                dark = dark.max((-(dx * dx * 6.0 + dy * dy * 260.0) * 2.0).exp());
            }
            let along = cells(u * 7.0, v * 3.0, 7, 3, 5) * 0.16 + lift;
            let ring = ((v + along) * TAU * 7.0).sin() * 0.5 + 0.5;
            let fine = cells(u * 26.0, (v + along) * 64.0, 26, 64, 9);
            let pore = (cells(u * 60.0, (v + along) * 90.0, 60, 90, 11) - 0.72).max(0.0) * 2.4;
            let k = (0.62 + 0.26 * ring + 0.22 * fine - 0.55 * pore - 0.55 * dark).clamp(0.12, 1.0);
            let c = [1.0, 0.93 - 0.10 * (1.0 - k), 0.84 - 0.22 * (1.0 - k)];
            px.extend(c.map(|c| (k * c * 255.0) as u8));
            px.push(255);
        }
    }
    Picture::new(W, H, px).expect("as many as it says")
}

pub fn metal(color: Vec3, rough: f32) -> Material {
    Material { color: color.extend(1.0), metal: 0.9, rough, ..Material::default() }
}
pub fn matte(color: Vec3, rough: f32) -> Material {
    Material { color: color.extend(1.0), rough, ..Material::default() }
}
