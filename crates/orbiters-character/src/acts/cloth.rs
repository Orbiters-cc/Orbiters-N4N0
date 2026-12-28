//! A piece of cloth: threads that keep their length, gravity, air, and a body it cannot go through. Worked out once,
//! kept as a film, and drawn as a mesh with some thickness.
use crate::thing::{Material, Mesh};
use glam::{Vec3, vec2, vec3};
use std::sync::Arc;

/// Rows along it, points across.
#[derive(Clone, Copy, Debug)]
pub struct Threads {
    pub rows: usize,
    pub across: usize,
    pub long: f32,
    pub wide: f32,
}
impl Threads {
    pub fn at(&self, row: usize, k: usize) -> usize {
        row * self.across + k
    }
    pub fn row(&self, p: &[Vec3], row: usize) -> Vec3 {
        let p = &p[self.at(row, 0)..self.at(row, 0) + self.across];
        p.iter().sum::<Vec3>() / p.len() as f32
    }
}

/// From `a` to `b`, that thick.
#[derive(Clone, Copy, Debug)]
pub struct Limb(pub Vec3, pub Vec3, pub f32);

pub struct Cloth {
    pub cut: Threads,
    pub now: Vec<Vec3>,
    before: Vec<Vec3>,
    threads: Vec<(usize, usize, f32, f32)>,
    /// Rows held: where their middle is, and across.
    pub held: Vec<(usize, Vec3, Vec3)>,
}
impl Cloth {
    /// `way`: how it moves, for each point, in lengths a second.
    pub fn new(cut: Threads, now: Vec<Vec3>, way: impl Fn(Vec3) -> Vec3) -> Self {
        let (along, side) = (cut.long / (cut.rows - 1) as f32, cut.wide / (cut.across - 1) as f32);
        let mut threads = vec![];
        for r in 0..cut.rows {
            for k in 0..cut.across {
                let mut tie = |dr: usize, dk: isize, firm: f32| {
                    let k2 = k as isize + dk;
                    if r + dr < cut.rows && k2 >= 0 && k2 < cut.across as isize {
                        threads.push((cut.at(r, k), cut.at(r + dr, k2 as usize), vec2(dr as f32 * along, dk as f32 * side).length(), firm));
                    }
                };
                tie(1, 0, 1.0);
                tie(0, 1, 1.0);
                tie(1, 1, 0.35);
                tie(1, -1, 0.35);
                // Thick cloth does not like to be creased.
                tie(2, 0, 0.012);
                tie(0, 2, 0.02);
            }
        }
        let before = now.iter().map(|p| *p - way(*p) * Self::STEP).collect();
        Self { cut, now, before, threads, held: vec![] }
    }
    pub const STEP: f32 = 1.0 / 120.0;
    /// One step on. `pull`: what else moves a point (row, place) a second, each second.
    pub fn step(&mut self, body: &[Limb], drag: f32, pull: impl Fn(usize, Vec3) -> Vec3) {
        let h = Self::STEP;
        let across = self.cut.across;
        for i in 0..self.now.len() {
            let p = self.now[i];
            let v = (p - self.before[i]) * (1.0 - drag * h);
            self.before[i] = p;
            self.now[i] = p + v.clamp_length_max(0.06) + (vec3(0.0, -7.5, 0.0) + pull(i / across, p)) * h * h;
        }
        for _ in 0..26 {
            for &(a, b, long, firm) in &self.threads {
                let d = self.now[b] - self.now[a];
                let l = d.length().max(1e-6);
                let by = d * ((l - long) / l * 0.5 * firm);
                self.now[a] += by;
                self.now[b] -= by;
            }
            for (r, at, side) in &self.held {
                for k in 0..across {
                    self.now[r * across + k] = *at + *side * (k as f32 / (across - 1) as f32 - 0.5);
                }
            }
        }
        for i in 0..self.now.len() {
            for Limb(a, b, thick) in body {
                let ab = *b - *a;
                let u = ((self.now[i] - *a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
                let c = *a + ab * u;
                let d = self.now[i] - c;
                let l = d.length();
                if l < *thick {
                    let on = c + d / l.max(1e-5) * *thick;
                    self.now[i] = on;
                    // It rubs: most of what goes along the skin is lost.
                    self.before[i] = self.before[i].lerp(on, 0.25);
                }
            }
        }
    }
}

fn through(p: [Vec3; 4], t: f32) -> Vec3 {
    let (t2, t3) = (t * t, t * t * t);
    (p[1] * 2.0 + (p[2] - p[0]) * t + (p[0] * 2.0 - p[1] * 5.0 + p[2] * 4.0 - p[3]) * t2 + (p[1] * 3.0 - p[0] - p[2] * 3.0 + p[3]) * t3) * 0.5
}
/// The cloth to look at: round between its points, `thick`, closed all around. uv: across, along.
pub fn sheet(w: &Threads, p: &[Vec3], thick: f32, stuff: &Material) -> Arc<Mesh> {
    const F: usize = 3;
    let (n, m) = ((w.rows - 1) * 2 + 1, (w.across - 1) * F + 1);
    let at = |r: isize, k: isize| p[w.at(r.clamp(0, w.rows as isize - 1) as usize, k.clamp(0, w.across as isize - 1) as usize)];
    let mut fine = vec![Vec3::ZERO; n * m];
    for i in 0..n {
        let (r, u) = ((i / 2) as isize, (i % 2) as f32 * 0.5);
        for j in 0..m {
            let (k, v) = ((j / F) as isize, (j % F) as f32 / F as f32);
            let row = |r: isize| through([at(r, k - 1), at(r, k), at(r, k + 1), at(r, k + 2)], v);
            fine[i * m + j] = through([row(r - 1), row(r), row(r + 1), row(r + 2)], u);
        }
    }
    let f = |i: usize, j: usize| fine[i * m + j];
    let normal = |i: usize, j: usize| {
        let along = f((i + 1).min(n - 1), j) - f(i.saturating_sub(1), j);
        let side = f(i, (j + 1).min(m - 1)) - f(i, j.saturating_sub(1));
        side.cross(along).normalize_or(Vec3::Z)
    };
    let mut mesh = Mesh::default();
    mesh.materials.push(stuff.clone());
    // Its two sides, a little thinner toward the hem.
    let hem = |x: usize, n: usize| (0.25 + x.min(n - 1 - x) as f32 / 2.0).min(1.0);
    for s in [0.5, -0.5] {
        for i in 0..n {
            for j in 0..m {
                let o = normal(i, j);
                mesh.positions.push(f(i, j) + o * thick * s * hem(j, m).min(hem(i, n)));
                mesh.normals.push(o * s * 2.0);
                mesh.uvs.push(vec2(j as f32 / (m - 1) as f32, i as f32 / (n - 1) as f32));
            }
        }
    }
    let all = (n * m) as u32;
    let q = |i: usize, j: usize| (i * m + j) as u32;
    for i in 0..n - 1 {
        for j in 0..m - 1 {
            let (a, b, c, d) = (q(i, j), q(i, j + 1), q(i + 1, j), q(i + 1, j + 1));
            mesh.indices.extend([a, b, c, b, d, c, a + all, c + all, b + all, b + all, c + all, d + all]);
        }
    }
    let mut side = |a: u32, b: u32| mesh.indices.extend([a, b, a + all, b, b + all, a + all]);
    for i in 0..n - 1 {
        side(q(i, 0), q(i + 1, 0));
        side(q(i, m - 1), q(i + 1, m - 1));
    }
    for j in 0..m - 1 {
        side(q(0, j), q(0, j + 1));
        side(q(n - 1, j), q(n - 1, j + 1));
    }
    mesh.new()
}
