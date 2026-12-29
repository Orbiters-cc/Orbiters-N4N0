//! The cloth to look at: round between its points, with some thickness, closed all around.
use super::Sheet;
use crate::thing::{Material, Mesh};
use glam::{Vec3, Vec3A, vec2};
use std::sync::Arc;

/// So many times finer along it, and across.
const ALONG: usize = 2;
const ACROSS: usize = 3;

/// Its mesh, made once and moved every frame.
pub struct Weave {
    pub mesh: Arc<Mesh>,
    rows: usize,
    across: usize,
    /// The points made finer across, then along too.
    broad: Vec<Vec3A>,
    fine: Vec<Vec3A>,
    drawn: bool,
}

/// How much of each of four points in a row one between the middle two has, which goes through all of them.
fn between(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [(-t + 2.0 * t2 - t3) * 0.5, (2.0 - 5.0 * t2 + 3.0 * t3) * 0.5, (t + 4.0 * t2 - 3.0 * t3) * 0.5, (t3 - t2) * 0.5]
}
#[inline(always)]
fn through(p: [Vec3A; 4], w: &[f32; 4]) -> Vec3A {
    p[0] * w[0] + p[1] * w[1] + p[2] * w[2] + p[3] * w[3]
}

impl Weave {
    pub fn new(s: &Sheet) -> Self {
        let (rows, across) = ((s.rows - 1) * ALONG + 1, (s.across - 1) * ACROSS + 1);
        let all = rows * across;
        let mut m = Mesh { positions: vec![Vec3::ZERO; all * 2], normals: vec![Vec3::Y; all * 2], ..Mesh::default() };
        for _ in 0..2 {
            for i in 0..rows {
                m.uvs.extend((0..across).map(|j| vec2(j as f32 / (across - 1) as f32, i as f32 / (rows - 1) as f32)));
            }
        }
        let n = all as u32;
        let q = |i: usize, j: usize| (i * across + j) as u32;
        for i in 0..rows - 1 {
            for j in 0..across - 1 {
                let (a, b, c, d) = (q(i, j), q(i, j + 1), q(i + 1, j), q(i + 1, j + 1));
                m.indices.extend([a, b, c, b, d, c, a + n, c + n, b + n, b + n, c + n, d + n]);
            }
        }
        let mut side = |a: u32, b: u32| m.indices.extend([a, b, a + n, b, b + n, a + n]);
        for i in 0..rows - 1 {
            side(q(i, 0), q(i + 1, 0));
            side(q(i, across - 1), q(i + 1, across - 1));
        }
        for j in 0..across - 1 {
            side(q(0, j), q(0, j + 1));
            side(q(rows - 1, j), q(rows - 1, j + 1));
        }
        Self { mesh: m.new(), rows, across, broad: vec![Vec3A::ZERO; s.rows * across], fine: vec![Vec3A::ZERO; all], drawn: false }
    }

    /// `rests`: it is as it was drawn last.
    pub(super) fn draw(&mut self, s: &Sheet, p: &[Vec3A], stuff: &[Material], size: f32, rests: bool) {
        if rests && self.drawn {
            return;
        }
        self.drawn = true;
        let (w, n) = (self.across, s.across);
        let weights: [[f32; 4]; ACROSS] = std::array::from_fn(|k| between(k as f32 / ACROSS as f32));
        for (row, out) in p.chunks_exact(n).zip(self.broad.chunks_exact_mut(w)) {
            for k in 0..n - 1 {
                let four = [row[k.saturating_sub(1)], row[k], row[k + 1], row[(k + 2).min(n - 1)]];
                out[k * ACROSS] = row[k];
                for j in 1..ACROSS {
                    out[k * ACROSS + j] = through(four, &weights[j]);
                }
            }
            out[w - 1] = row[n - 1];
        }
        let rows = s.rows;
        let weights: [[f32; 4]; ALONG] = std::array::from_fn(|k| between(k as f32 / ALONG as f32));
        for i in 0..self.rows {
            let (r, k) = (i / ALONG, i % ALONG);
            let row = |r: usize| &self.broad[r * w..(r + 1) * w];
            let out = &mut self.fine[i * w..(i + 1) * w];
            if k == 0 {
                out.copy_from_slice(row(r));
            } else {
                let (a, b, c, d) = (row(r.saturating_sub(1)), row(r), row(r + 1), row((r + 2).min(rows - 1)));
                for j in 0..w {
                    out[j] = through([a[j], b[j], c[j], d[j]], &weights[k]);
                }
            }
        }
        if Arc::get_mut(&mut self.mesh).is_none() {
            // Somebody has kept the last frame.
            self.mesh = Arc::new((*self.mesh).clone());
        }
        let Some(m) = Arc::get_mut(&mut self.mesh) else { return };
        if m.materials.len() != stuff.len() || m.materials.iter().zip(stuff).any(|(a, b)| a.picture.as_ref().map(|p| p.id) != b.picture.as_ref().map(|p| p.id) || a.color != b.color) {
            m.materials = stuff.to_vec();
        }
        let all = self.fine.len();
        let half = s.thick * size * 0.5;
        let hem = |x: usize, n: usize| (0.25 + x.min(n - 1 - x) as f32 / 2.0).min(1.0);
        let (mut low, mut high) = (Vec3A::MAX, Vec3A::MIN);
        let (top, under) = m.positions.split_at_mut(all);
        let (up, down) = m.normals.split_at_mut(all);
        for i in 0..self.rows {
            let row = |i: usize| &self.fine[i * w..(i + 1) * w];
            let (before, own, after) = (row(i.saturating_sub(1)), row(i), row((i + 1).min(self.rows - 1)));
            let thin = hem(i, self.rows);
            for j in 0..w {
                let along = after[j] - before[j];
                let side = own[(j + 1).min(w - 1)] - own[j.saturating_sub(1)];
                let out = side.cross(along).normalize_or(Vec3A::Z);
                let p = own[j];
                let by = out * (half * hem(j, w).min(thin));
                (low, high) = (low.min(p), high.max(p));
                let k = i * w + j;
                (top[k], under[k]) = ((p + by).into(), (p - by).into());
                (up[k], down[k]) = (out.into(), (-out).into());
            }
        }
        let more = Vec3A::splat(half);
        m.box_ = [(low - more).into(), (high + more).into()];
        m.moved();
    }
}
