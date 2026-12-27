//! VRChat's desktop view followed frame by frame (batch 1206): how far the mouse turned the view between two frames of
//! VRChat's window, measured on the frames themselves.
//!
//! On a screen the view is a camera that the mouse turns about its own place: left and right about the world's up, up and
//! down about its own side axis, never rolled. Between two frames a turn moves every far point of the picture by the same
//! rotation, which a handful of points found again in the next frame pins down exactly ([`ViewTracker::step`]):
//!
//! - points with texture in all directions are picked over the whole (quarter size) picture, a few per cell of a grid,
//!   away from VRChat's own figures along the top and its dot in the middle, which do not move with the view;
//! - each is found again in the next frame (pyramidal Lucas-Kanade, seeded where the last turn's speed puts it, checked
//!   by finding it back); when many are not, they are looked for again from where the whole picture moved (a flick from
//!   still, a stop after a fast turn: farther than Lucas-Kanade reaches alone), then
//! - the turn that best carries them there is solved for (yaw and pitch, Gauss-Newton with weights that let points on
//!   moving things, avatars and videos, count for little), started from the points that moved together with the most
//!   others (what stays on the screen cannot hold a flick back).
//!
//! The view's field (VRChat lets it be set) is learnt from the turns themselves: a wrong one bends where points off the
//! middle go. It is learnt against a key frame the view turned two degrees or more from, so slow turns teach it too. A turn is kept for each frame by the time of its picture ([`ViewTracker::pose_at`]): a translation read in a
//! picture is given the direction of its text in the world, and shows wherever that direction is in later frames. Walking
//! moves near things more than far ones: that part is left to each line's own picture ([`crate::follow`]).

use crate::follow::Gray;
use crate::geometry::{EyeView, Mirror, M34, V3};
use std::collections::VecDeque;

/// Where the view looks: turned `yaw` radians about the world's up (positive: to the left) and `pitch` about its own side
/// axis (positive: up), from the direction it looked in when following began.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub yaw: f32,
    pub pitch: f32,
}

impl Pose {
    /// Its rotation, rows (an eye's axes as [`crate::geometry`] has them: looking down -Z, +Y up).
    pub fn rows(&self) -> [[f32; 3]; 3] {
        let (sa, ca) = self.yaw.sin_cos();
        let (sb, cb) = self.pitch.sin_cos();
        [[ca, sa * sb, sa * cb], [0.0, cb, -sb], [-sa, ca * sb, ca * cb]]
    }

    /// As an eye's pose, at the origin.
    pub fn matrix(&self) -> M34 {
        let r = self.rows();
        [[r[0][0], r[0][1], r[0][2], 0.0], [r[1][0], r[1][1], r[1][2], 0.0], [r[2][0], r[2][1], r[2][2], 0.0]]
    }

    /// Where it looks (unit, world).
    pub fn forward(&self) -> V3 {
        let r = self.rows();
        [-r[0][2], -r[1][2], -r[2][2]]
    }

    /// `self` moved on by `rate` (radians a second) for `dt` seconds.
    pub fn ahead(&self, rate: [f32; 2], dt: f32) -> Pose {
        Pose { yaw: self.yaw + rate[0] * dt, pitch: (self.pitch + rate[1] * dt).clamp(-1.55, 1.55) }
    }
}

/// VRChat's field of view on a screen by default, degrees from top to bottom: what is assumed until the turns tell.
pub const FOV_DEFAULT_DEG: f32 = 60.0;

/// The picture of a view: its size in pixels and its field from top to bottom (radians).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub size: [f32; 2],
    pub fov_v: f32,
}

impl Lens {
    pub fn new(size: [u32; 2], fov_v_deg: f32) -> Self {
        Self { size: [size[0] as f32, size[1] as f32], fov_v: fov_v_deg.to_radians() }
    }

    /// Pixels a unit tangent across.
    pub fn f(&self) -> f32 {
        self.size[1] * 0.5 / (self.fov_v * 0.5).tan()
    }

    /// The view through it of an eye turned to `pose`, for [`crate::geometry`]'s rays and projections.
    pub fn view(&self, pose: Pose) -> EyeView {
        let ty = (self.fov_v * 0.5).tan();
        let tx = ty * self.size[0] / self.size[1].max(1.0);
        EyeView { eye: pose.matrix(), mirror: Mirror { from: [-tx, -ty], spans: [2.0 * tx, 2.0 * ty] }, size: self.size }
    }

    /// The direction (unit, world) of pixel `p` seen with the eye turned to `rows` ([`Pose::rows`]).
    pub fn direction(&self, rows: &[[f32; 3]; 3], p: [f32; 2]) -> V3 {
        let f = self.f();
        let c = [(p[0] - self.size[0] * 0.5) / f, -(p[1] - self.size[1] * 0.5) / f, -1.0];
        let n = (c[0] * c[0] + c[1] * c[1] + 1.0).sqrt();
        let c = [c[0] / n, c[1] / n, c[2] / n];
        std::array::from_fn(|i| rows[i][0] * c[0] + rows[i][1] * c[1] + rows[i][2] * c[2])
    }

    /// Where direction `d` (world) shows with the eye turned to `rows`, pixels; `None` behind.
    pub fn project(&self, rows: &[[f32; 3]; 3], d: V3) -> Option<[f32; 2]> {
        let c: [f32; 3] = std::array::from_fn(|j| rows[0][j] * d[0] + rows[1][j] * d[1] + rows[2][j] * d[2]);
        if c[2] > -1e-3 {
            return None;
        }
        let f = self.f();
        Some([self.size[0] * 0.5 + f * c[0] / -c[2], self.size[1] * 0.5 - f * c[1] / -c[2]])
    }
}

// ------------------------------------------------------------------------------------------------- pictures in floats

/// A grey picture in floats, with its gradients.
#[derive(Clone, Debug, Default)]
struct Level {
    w: usize,
    h: usize,
    px: Vec<f32>,
    gx: Vec<f32>,
    gy: Vec<f32>,
}

impl Level {
    fn of(w: usize, h: usize, px: Vec<f32>) -> Self {
        let (mut gx, mut gy) = (vec![0.0; w * h], vec![0.0; w * h]);
        for y in 1..h.saturating_sub(1) {
            for x in 1..w.saturating_sub(1) {
                let i = y * w + x;
                gx[i] = 0.5 * (px[i + 1] - px[i - 1]);
                gy[i] = 0.5 * (px[i + w] - px[i - w]);
            }
        }
        Self { w, h, px, gx, gy }
    }

    fn half(&self) -> Self {
        let (w, h) = (self.w / 2, self.h / 2);
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let i = 2 * y * self.w + 2 * x;
                px.push(0.25 * (self.px[i] + self.px[i + 1] + self.px[i + self.w] + self.px[i + self.w + 1]));
            }
        }
        Self::of(w, h, px)
    }

    /// Bilinear sample of `v` at `(x, y)` (inside, one pixel from the far edges).
    #[inline]
    fn sample(&self, v: &[f32], x: f32, y: f32) -> f32 {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let i = y0 as usize * self.w + x0 as usize;
        let top = v[i] + (v[i + 1] - v[i]) * fx;
        let bottom = v[i + self.w] + (v[i + self.w + 1] - v[i + self.w]) * fx;
        top + (bottom - top) * fy
    }

    fn inside(&self, x: f32, y: f32, margin: f32) -> bool {
        x >= margin && y >= margin && x < self.w as f32 - 1.0 - margin && y < self.h as f32 - 1.0 - margin
    }
}

/// A picture at several sizes, largest first.
#[derive(Clone, Debug, Default)]
struct Pyramid(Vec<Level>);

impl Pyramid {
    fn of(g: &Gray) -> Self {
        let mut levels = vec![Level::of(g.w as usize, g.h as usize, g.px.iter().map(|&p| p as f32).collect())];
        while levels.len() < 4 && levels.last().is_some_and(|l| l.w >= 64 && l.h >= 40) {
            let next = levels.last().map(Level::half).unwrap_or_default();
            levels.push(next);
        }
        Self(levels)
    }
}

/// Half the window a point is found again with (pixels at each size).
const WINDOW: i32 = 4;

/// Where point `p` (pixels of the largest size) of `from` is in `to`, starting from `p + seed`: pyramidal Lucas-Kanade
/// with each window's mean taken out (a picture brightening as a whole still matches). `None` when it has no texture to
/// follow or leaves the picture.
fn find(from: &Pyramid, to: &Pyramid, p: [f32; 2], seed: [f32; 2]) -> Option<[f32; 2]> {
    let levels = from.0.len().min(to.0.len());
    let mut g = [0.0f32; 2];
    let n = ((2 * WINDOW + 1) * (2 * WINDOW + 1)) as f32;
    for l in (0..levels).rev() {
        let k = (1u32 << l) as f32;
        let (a, b) = (&from.0[l], &to.0[l]);
        let at = [p[0] / k, p[1] / k];
        g = if l + 1 == levels { [seed[0] / k, seed[1] / k] } else { [g[0] * 2.0, g[1] * 2.0] };
        if !a.inside(at[0], at[1], WINDOW as f32 + 1.0) {
            if l == 0 {
                return None;
            }
            continue;
        }
        // The window in the first picture, its gradients and their products.
        let mut t = [0.0f32; 81];
        let mut ix = [0.0f32; 81];
        let mut iy = [0.0f32; 81];
        let (mut gxx, mut gxy, mut gyy, mut tm) = (0.0, 0.0, 0.0, 0.0);
        let mut j = 0;
        for dy in -WINDOW..=WINDOW {
            for dx in -WINDOW..=WINDOW {
                let (x, y) = (at[0] + dx as f32, at[1] + dy as f32);
                t[j] = a.sample(&a.px, x, y);
                ix[j] = a.sample(&a.gx, x, y);
                iy[j] = a.sample(&a.gy, x, y);
                gxx += ix[j] * ix[j];
                gxy += ix[j] * iy[j];
                gyy += iy[j] * iy[j];
                tm += t[j];
                j += 1;
            }
        }
        tm /= n;
        let det = gxx * gyy - gxy * gxy;
        if det < 1e-3 || gxx + gyy < 1e-3 {
            return None;
        }
        for _ in 0..12 {
            let c = [at[0] + g[0], at[1] + g[1]];
            if !b.inside(c[0], c[1], WINDOW as f32 + 1.0) {
                break;
            }
            let mut samples = [0.0f32; 81];
            let mut jm = 0.0;
            let mut j = 0;
            for dy in -WINDOW..=WINDOW {
                for dx in -WINDOW..=WINDOW {
                    samples[j] = b.sample(&b.px, c[0] + dx as f32, c[1] + dy as f32);
                    jm += samples[j];
                    j += 1;
                }
            }
            jm /= n;
            let (mut bx, mut by) = (0.0, 0.0);
            for j in 0..81 {
                let e = (t[j] - tm) - (samples[j] - jm);
                bx += e * ix[j];
                by += e * iy[j];
            }
            let d = [(gyy * bx - gxy * by) / det, (gxx * by - gxy * bx) / det];
            g[0] += d[0];
            g[1] += d[1];
            if d[0] * d[0] + d[1] * d[1] < 0.0004 {
                break;
            }
        }
    }
    let q = [p[0] + g[0], p[1] + g[1]];
    from.0[0].inside(q[0], q[1], WINDOW as f32 + 1.0).then_some(q)
}

/// Cells of the grid points are picked in, across and down: 144 points, plenty for two angles (24 x 14 cost twice as much,
/// batch 1206: 19 ms a frame with the field of view's learning).
const GRID: [usize; 2] = [16, 9];
/// Less texture than this (the smaller eigenvalue of a 7 x 7 window's gradients, grey levels squared) is not followed.
const LEAST_TEXTURE: f32 = 20.0;

/// Whether a place (fractions of the picture) is one VRChat draws over the world on a screen: its figures and icons along
/// the top, its microphone and notices in the top right corner, its dot in the middle. They stay put while the view
/// turns, and must not hold the turn back.
pub fn screen_fixed(x: f32, y: f32) -> bool {
    let (dx, dy) = (x - 0.5, (y - 0.5) * 9.0 / 16.0);
    y < 0.09 || y > 0.97 || x < 0.015 || x > 0.985 || (x > 0.92 && y < 0.32) || (x < 0.08 && y < 0.16) || dx * dx + dy * dy < 0.0004
}

/// Points of `l` worth following: in each cell of [`GRID`], its pixel with the most texture in every direction.
fn corners(l: &Level) -> Vec<[f32; 2]> {
    let (w, h) = (l.w, l.h);
    if w < 32 || h < 32 {
        return Vec::new();
    }
    // Sums of the gradients' products over the whole picture so far (integral pictures), for any window at once.
    let stride = w + 1;
    let mut sxx = vec![0.0f64; stride * (h + 1)];
    let mut sxy = vec![0.0f64; stride * (h + 1)];
    let mut syy = vec![0.0f64; stride * (h + 1)];
    for y in 0..h {
        let (mut rxx, mut rxy, mut ryy) = (0.0f64, 0.0f64, 0.0f64);
        for x in 0..w {
            let i = y * w + x;
            let (gx, gy) = (l.gx[i] as f64, l.gy[i] as f64);
            rxx += gx * gx;
            rxy += gx * gy;
            ryy += gy * gy;
            let o = (y + 1) * stride + x + 1;
            sxx[o] = sxx[o - stride] + rxx;
            sxy[o] = sxy[o - stride] + rxy;
            syy[o] = syy[o - stride] + ryy;
        }
    }
    let r = 3usize;
    let sum = |s: &[f64], x: usize, y: usize| s[(y + r + 1) * stride + x + r + 1] - s[(y - r) * stride + x + r + 1] - s[(y + r + 1) * stride + x - r] + s[(y - r) * stride + x - r];
    let margin = (WINDOW as usize + 2).max(r + 1);
    let mut out = Vec::new();
    for cy in 0..GRID[1] {
        for cx in 0..GRID[0] {
            let (x0, x1) = ((cx * w / GRID[0]).max(margin), ((cx + 1) * w / GRID[0]).min(w - margin));
            let (y0, y1) = ((cy * h / GRID[1]).max(margin), ((cy + 1) * h / GRID[1]).min(h - margin));
            let mut best: Option<(f32, usize, usize)> = None;
            for y in (y0..y1).step_by(2) {
                for x in (x0..x1).step_by(2) {
                    if screen_fixed(x as f32 / w as f32, y as f32 / h as f32) {
                        continue;
                    }
                    let (a, b, c) = (sum(&sxx, x, y), sum(&sxy, x, y), sum(&syy, x, y));
                    let e = (0.5 * (a + c - ((a - c) * (a - c) + 4.0 * b * b).sqrt())) as f32;
                    if e > LEAST_TEXTURE && best.is_none_or(|b| e > b.0) {
                        best = Some((e, x, y));
                    }
                }
            }
            if let Some((_, x, y)) = best {
                out.push([x as f32, y as f32]);
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------------------------- the turn

/// The turn from `from` that carries each direction of `dirs` onto its point of `to` (pixels through `lens`), weighted
/// (Huber, `huber` pixels); the residuals after it.
fn fit(lens: &Lens, from: Pose, dirs: &[V3], to: &[[f32; 2]], weights: &[f32], huber: f32) -> (Pose, Vec<f32>) {
    let mut pose = from;
    let residual = |pose: Pose| -> Vec<Option<[f32; 2]>> {
        let rows = pose.rows();
        dirs.iter().zip(to).map(|(d, q)| lens.project(&rows, *d).map(|p| [p[0] - q[0], p[1] - q[1]])).collect()
    };
    let eps = 1e-4f32;
    for _ in 0..8 {
        let r0 = residual(pose);
        let ry = residual(Pose { yaw: pose.yaw + eps, ..pose });
        let rp = residual(Pose { pitch: pose.pitch + eps, ..pose });
        let (mut a, mut b) = ([[0.0f64; 2]; 2], [0.0f64; 2]);
        for i in 0..dirs.len() {
            let (Some(e), Some(y), Some(p)) = (r0[i], ry[i], rp[i]) else { continue };
            let len = (e[0] * e[0] + e[1] * e[1]).sqrt();
            let w = weights[i] * if len > huber { huber / len } else { 1.0 };
            if w <= 0.0 {
                continue;
            }
            for k in 0..2 {
                let j = [(y[k] - e[k]) / eps, (p[k] - e[k]) / eps];
                a[0][0] += (w * j[0] * j[0]) as f64;
                a[0][1] += (w * j[0] * j[1]) as f64;
                a[1][1] += (w * j[1] * j[1]) as f64;
                b[0] -= (w * j[0] * e[k]) as f64;
                b[1] -= (w * j[1] * e[k]) as f64;
            }
        }
        let det = a[0][0] * a[1][1] - a[0][1] * a[0][1];
        if det.abs() < 1e-12 {
            break;
        }
        let d = [((a[1][1] * b[0] - a[0][1] * b[1]) / det) as f32, ((a[0][0] * b[1] - a[0][1] * b[0]) / det) as f32];
        pose = Pose { yaw: pose.yaw + d[0], pitch: (pose.pitch + d[1]).clamp(-1.55, 1.55) };
        if d[0].abs() + d[1].abs() < 1e-6 {
            break;
        }
    }
    let r = residual(pose).into_iter().map(|e| e.map_or(f32::MAX, |e| (e[0] * e[0] + e[1] * e[1]).sqrt())).collect();
    (pose, r)
}

/// Weights for the fit's start: 1 for the points that one turn carries where they were found, the turn that carries the
/// most of them (each tried through one point: the turn that carries that one exactly), 0 for the rest; within `reach`
/// pixels, and a tenth of how far a point moved from where `guess` puts it (a field of view still wrong bends a large turn).
/// A flick moves the world hundreds of pixels in one frame while VRChat's figures, or a window over the game, stay: a fit
/// weighted from the start (Huber) would then stop between the two, short of the turn (batch 1206: 77 of 241 pixels in
/// Enzo's recording). From the crowd one turn carries it does not. Crowds are judged by turns, not shifts: a turn of a wide
/// view moves its sides several times as far as its middle.
fn together(lens: &Lens, guess: Pose, dirs: &[V3], to: &[[f32; 2]], reach: f32) -> Vec<f32> {
    let n = dirs.len();
    let rows_g = guess.rows();
    let off: Vec<f32> = dirs.iter().zip(to).map(|(d, q)| lens.project(&rows_g, *d).map_or(0.0, |p| (q[0] - p[0]).hypot(q[1] - p[1]))).collect();
    let mut best: Option<(usize, Vec<f32>)> = None;
    for i in (0..n).step_by((n / 48).max(1)) {
        let (pose, _) = fit(lens, guess, &dirs[i..=i], &to[i..=i], &[1.0], f32::MAX);
        let rows = pose.rows();
        let w: Vec<f32> = (0..n)
            .map(|j| lens.project(&rows, dirs[j]).is_some_and(|p| (p[0] - to[j][0]).hypot(p[1] - to[j][1]) < reach + 0.1 * off[j]))
            .map(|ok| if ok { 1.0 } else { 0.0 })
            .collect();
        let count = w.iter().filter(|x| **x > 0.0).count();
        if best.as_ref().is_none_or(|b| count > b.0) {
            best = Some((count, w));
        }
    }
    best.map_or_else(|| vec![1.0; n], |b| b.1)
}

/// The shift (pixels of the smallest pictures) that lays the most of `from`'s texture on `to`, of every shift up to a quarter
/// of the picture across and down: where to start following the points the turn's speed did not carry (a flick from still, a
/// stop after a fast turn), farther than Lucas-Kanade reaches on its own. What stays on the screen (VRChat's figures, a window
/// over the game) cannot hold it while the world is the larger part. `None` on a picture with too little texture.
fn coarse_shift(from: &Pyramid, to: &Pyramid) -> Option<[i32; 2]> {
    let (a, b) = (from.0.last()?, to.0.last()?);
    if a.w != b.w || a.h != b.h || a.w < 16 || a.h < 12 {
        return None;
    }
    let (w, h) = (a.w as i32, a.h as i32);
    // The third of its pixels with the most texture.
    let mut texture: Vec<(f32, i32, i32)> = Vec::new();
    // (Its texture, then where it is.)
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            if !screen_fixed(x as f32 / w as f32, y as f32 / h as f32) {
                let i = (y * w + x) as usize;
                texture.push((a.gx[i].abs() + a.gy[i].abs(), x, y));
            }
        }
    }
    texture.sort_by(|p, q| q.0.total_cmp(&p.0));
    texture.truncate(texture.len() / 3);
    if texture.len() < 20 || texture.last().is_some_and(|t| t.0 < 1.0) {
        return None;
    }
    // Each shift's mean difference over those pixels it keeps in the picture, each in its own pixel's texture and counted up
    // to 1: a few bright figures that stay on the screen (VRChat's, translations burned into a recording) count as one pixel
    // each, as the many dim ones of the world do. A shift keeping fewer than half of them is not tried. Batch 1206: counting
    // the pixels alike tied most shifts on a blurred picture (the tie went to no move), and plain differences let five bright
    // labels outweigh a dim room.
    let (rx, ry) = (w / 4, h / 4);
    let mut best: Option<(f32, [i32; 2])> = None;
    for dy in -ry..=ry {
        for dx in -rx..=rx {
            let (mut sum, mut n) = (0.0f32, 0usize);
            for &(_, x, y) in &texture {
                let (u, v) = (x + dx, y + dy);
                if u >= 0 && v >= 0 && u < w && v < h {
                    let i = (y * w + x) as usize;
                    let own = 2.0 * (a.gx[i].abs() + a.gy[i].abs()) + 2.0;
                    sum += ((b.px[(v * w + u) as usize] - a.px[i]).abs() / own).min(1.0);
                    n += 1;
                }
            }
            if n * 2 < texture.len() {
                continue;
            }
            let cost = sum / n as f32;
            if best.is_none_or(|b| cost < b.0 - 1e-4) {
                best = Some((cost, [dx, dy]));
            }
        }
    }
    best.map(|b| b.1)
}

/// Which of `candidates` is `fov` (`usize::MAX`: none).
fn current_index(candidates: &[f32], fov: f32) -> usize {
    candidates.iter().position(|f| (*f - fov).abs() < 0.01).unwrap_or(usize::MAX)
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// What a frame told of the view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    /// Points followed into this frame, and how many agreed with the turn found.
    pub points: usize,
    pub agreeing: usize,
    /// How far the points moved, median (pixels of the whole picture).
    pub moved_px: f32,
    /// How far from the turn the agreeing points lie, median (pixels).
    pub residual_px: f32,
    /// Enough points agreed for the turn to be trusted.
    pub sure: bool,
    /// Points missed where the turn's speed put them, and found again from where the whole picture moved
    /// ([`coarse_shift`]; `None`: not looked for).
    pub rescued: Option<usize>,
}

/// Fields of view tried while learning it, degrees from top to bottom.
fn fov_candidates() -> Vec<f32> {
    (0..=36).map(|i| 20.0 + 2.5 * i as f32).collect()
}

/// How far the view turns from a key frame before the field of view is learnt against it (radians, yaw plus pitch): a turn
/// this large tells the fields apart even when slow (a frame of a slow turn moves too little, batch 1206). Past the most,
/// the key frame is taken again.
const KEY_TURN: f32 = 0.035;
const KEY_TURN_MOST: f32 = 0.26;

/// Where the view looked at `t` (a frame's time) among `poses` (by time): between the two about it, or a little past the
/// latest at `rate` (radians a second); `None` before the first, or long after the latest.
pub fn pose_in(poses: &VecDeque<(f64, Pose)>, rate: [f32; 2], t: f64) -> Option<Pose> {
    let (first, last) = (poses.front()?, poses.back()?);
    if t < first.0 - 1e-3 {
        return None;
    }
    if t >= last.0 {
        return (t - last.0 < 0.1).then(|| last.1.ahead(rate, (t - last.0) as f32));
    }
    let i = poses.partition_point(|(at, _)| *at <= t).max(1);
    let (a, b) = (poses[i - 1], poses[i.min(poses.len() - 1)]);
    let k = if b.0 > a.0 { ((t - a.0) / (b.0 - a.0)) as f32 } else { 0.0 };
    Some(Pose { yaw: a.1.yaw + (b.1.yaw - a.1.yaw) * k, pitch: a.1.pitch + (b.1.pitch - a.1.pitch) * k })
}

/// VRChat's desktop view followed from frame to frame ([`step`](Self::step)), its turns kept by time.
#[derive(Clone, Debug)]
pub struct ViewTracker {
    /// The whole picture's size, and how many of its pixels a pixel of the pictures followed covers.
    size: [u32; 2],
    scale: f32,
    /// The field of view in use, degrees, and what each tried one cost on the frames that could tell.
    pub fov_deg: f32,
    /// When true, `fov_deg` came from an authoritative setting (VRChat PlayerPrefs) and optical learning is paused.
    fixed_fov: bool,
    fov_cost: Vec<f64>,
    fov_frames: u32,
    /// Samples since the field of view last changed, and key frames taken.
    fov_steady: u32,
    keys: u32,
    last: Option<(f64, Pyramid)>,
    /// The frame the field of view is learnt against, and where the view looked in it ([`KEY_TURN`]).
    key: Option<(Pose, Pyramid)>,
    /// When the field of view last changed, and where the view looked then.
    fov_since: (f64, Pose),
    pose: Pose,
    /// Radians a second, about the world's up and the view's side axis.
    rate: [f32; 2],
    poses: VecDeque<(f64, Pose)>,
    pub last_step: Step,
    /// The `[dyaw, dpitch]` measured by the most recent sure step (radians).
    last_delta: [f32; 2],
}

/// How long turns are kept (seconds): a look is read in a third of a second, more while the game is busy.
const KEPT_S: f64 = 4.0;

impl ViewTracker {
    /// For a window of `size` pixels, followed on pictures `scale` times smaller.
    pub fn new(size: [u32; 2], scale: f32) -> Self {
        Self { size, scale, fov_deg: FOV_DEFAULT_DEG, fixed_fov: false, fov_cost: vec![0.0; fov_candidates().len()], fov_frames: 0, fov_steady: 0, keys: 0, last: None, key: None, fov_since: (f64::MIN, Pose::default()), pose: Pose::default(), rate: [0.0; 2], poses: VecDeque::new(), last_step: Step::default(), last_delta: [0.0; 2] }
    }

    /// Pins a known vertical field of view (e.g. read from VRChat's registry) exactly and disables
    /// competing optical FOV learning until [`Self::learn_fov_from_view`] is called.
    pub fn set_fov_deg(&mut self, fov_deg: f32) {
        if fov_deg.is_finite() && (20.0..=115.0).contains(&fov_deg) {
            self.fixed_fov = true;
            if self.fov_deg == fov_deg {
                return;
            }
            self.fov_deg = fov_deg;
            self.fov_steady = 24;
            self.fov_frames = self.fov_frames.max(24);
            self.key = None;
        }
    }

    /// Re-enables optical field-of-view learning when no authoritative registry FOV is available.
    pub fn learn_fov_from_view(&mut self) {
        if self.fixed_fov {
            self.fixed_fov = false;
            self.fov_frames = 0;
            self.fov_steady = 0;
            self.fov_cost.fill(0.0);
            self.key = None;
        }
    }

    /// The `[dyaw, dpitch]` (radians) measured by the most recent `step` (zeros if unsure).
    pub fn last_delta(&self) -> [f32; 2] {
        self.last_delta
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn lens(&self) -> Lens {
        Lens::new(self.size, self.fov_deg)
    }

    /// The view at the latest frame, and when it was.
    pub fn now(&self) -> Option<(f64, Pose)> {
        self.poses.back().copied()
    }

    /// Radians a second at the latest frame.
    pub fn rate(&self) -> [f32; 2] {
        self.rate
    }

    /// Where the view looked at `t` (a frame's time): between the frames about it, or a little past the latest at its speed;
    /// `None` before the turns kept.
    pub fn pose_at(&self, t: f64) -> Option<Pose> {
        pose_in(&self.poses, self.rate, t)
    }

    /// The view is no longer seen for a while (a menu over it): the next frame starts the turn again from where it was, at no
    /// speed.
    pub fn pause(&mut self) {
        self.last = None;
        self.key = None;
        self.rate = [0.0; 2];
    }

    /// A new frame (`small`: the window's picture `scale` times smaller, grey) taken at `t` seconds.
    pub fn step(&mut self, small: &Gray, t: f64) -> Step {
        self.step_with_prior(small, t, None)
    }

    /// Like [`ViewTracker::step`], seeded with a mouse-predicted rotation `prior_delta` (`[dyaw, dpitch]`, radians)
    /// over this frame interval when available so Lucas-Kanade lands on target even on fast flicks from rest.
    pub fn step_with_prior(&mut self, small: &Gray, t: f64, prior_delta: Option<[f32; 2]>) -> Step {
        self.last_delta = [0.0; 2];
        // Fast static-frame shortcut: when no mouse turn is predicted and the downsampled frame is
        // virtually identical to the previous frame outside screen-fixed HUD margins, skip building a
        // 4-level f32 gradient pyramid + Harris corners + pyramidal Lucas-Kanade (~5 ms -> < 5 us).
        let prior_still = prior_delta.is_none_or(|[dy, dp]| dy.abs() + dp.abs() < 1e-4);
        if prior_still {
            if let Some((_, ref last)) = self.last {
                if is_frame_static(&last.0[0], small) {
                    self.rate = [0.0; 2];
                    let step = Step { points: 16, agreeing: 16, moved_px: 0.0, residual_px: 0.0, sure: true, rescued: None };
                    self.poses.push_back((t, self.pose));
                    while self.poses.front().is_some_and(|(at, _)| t - at > KEPT_S) {
                        self.poses.pop_front();
                    }
                    if let Some((t0, _)) = self.last.as_mut() {
                        *t0 = t;
                    }
                    self.last_step = step;
                    return step;
                }
            }
        }
        let pyramid = Pyramid::of(small);
        let Some((t0, last)) = self.last.take() else {
            self.last = Some((t, pyramid));
            self.poses.push_back((t, self.pose));
            self.last_step = Step::default();
            return self.last_step;
        };
        let dt = ((t - t0) as f32).max(1e-4);
        let lens = self.lens();
        let rows0 = self.pose.rows();
        let guess = match prior_delta {
            Some([dyaw, dpitch]) => Pose { yaw: self.pose.yaw + dyaw, pitch: (self.pose.pitch + dpitch).clamp(-1.55, 1.55) },
            None => self.pose.ahead(self.rate, dt.min(0.1)),
        };
        let rows_g = guess.rows();
        let k = self.scale;
        let full = |p: [f32; 2]| [p[0] * k + 0.5 * (k - 1.0), p[1] * k + 0.5 * (k - 1.0)];
        let small_of = |p: [f32; 2]| [(p[0] - 0.5 * (k - 1.0)) / k, (p[1] - 0.5 * (k - 1.0)) / k];
        let mut dirs = Vec::new();
        let mut to = Vec::new();
        let mut moved = Vec::new();
        // Found from `p + seed`, and back where it was from there: not a place that only looks alike.
        let follow = |p: [f32; 2], seed: [f32; 2]| -> Option<[f32; 2]> {
            let q = find(&last, &pyramid, p, seed)?;
            let back = find(&pyramid, &last, q, [p[0] - q[0], p[1] - q[1]])?;
            ((back[0] - p[0]).hypot(back[1] - p[1]) <= 0.6).then_some(q)
        };
        let mut missed = Vec::new();
        let mut rescued = None;
        let mut found = |p: [f32; 2], q: [f32; 2], d: V3| {
            dirs.push(d);
            let (pf, qf) = (full(p), full(q));
            moved.push((qf[0] - pf[0]).hypot(qf[1] - pf[1]));
            to.push(qf);
        };
        let points = corners(&last.0[0]);
        let tried = points.len();
        for p in points {
            let d = lens.direction(&rows0, full(p));
            // Seeded where the last turn's speed carries it.
            let seed = lens.project(&rows_g, d).map(small_of).map_or([0.0; 2], |s| [s[0] - p[0], s[1] - p[1]]);
            match follow(p, seed) {
                Some(q) => found(p, q, d),
                None => missed.push((p, d)),
            }
        }
        // Many missed: the view moved otherwise than its speed said. Those are looked for again from where the whole picture
        // moved to.
        if missed.len() * 10 > tried * 3 {
            let top = (last.0.len().min(pyramid.0.len()) - 1) as i32;
            if let Some(c) = coarse_shift(&last, &pyramid) {
                // The shift as a turn from the last frame (the world shows farther right turning left), each point seeded
                // through it: a turn of a wide view moves its sides several times as far as its middle.
                let f = lens.f();
                let (sx, sy) = ((c[0] << top) as f32 * k, (c[1] << top) as f32 * k);
                let turned = Pose { yaw: self.pose.yaw + (sx / f).atan(), pitch: (self.pose.pitch + (sy / f).atan()).clamp(-1.55, 1.55) };
                let rows_c = turned.rows();
                let mut n = 0;
                for (p, d) in missed {
                    let Some(seed) = lens.project(&rows_c, d).map(small_of).map(|s| [s[0] - p[0], s[1] - p[1]]) else { continue };
                    if let Some(q) = follow(p, seed) {
                        found(p, q, d);
                        n += 1;
                    }
                }
                rescued = Some(n);
            }
        }
        let points = dirs.len();
        let mut step = Step { points, moved_px: median(moved.clone()), rescued, ..Step::default() };
        let mut sure = false;
        if points >= 8 {
            let start = together(&lens, guess, &dirs, &to, 4.0 * k);
            let (pose, r) = fit(&lens, guess, &dirs, &to, &start, 1.5 * k);
            // The points that agree, then the turn from them alone.
            let spread = 1.4826 * median(r.clone());
            let cut = (3.0 * spread).max(1.5 * k);
            let agree: Vec<f32> = r.iter().map(|e| if *e < cut { 1.0 } else { 0.0 }).collect();
            let agreeing = agree.iter().filter(|w| **w > 0.0).count();
            let (pose, r) = fit(&lens, pose, &dirs, &to, &agree, 1.5 * k);
            step.agreeing = agreeing;
            step.residual_px = median(r.iter().zip(&agree).filter(|(_, w)| **w > 0.0).map(|(e, _)| *e).collect());
            sure = agreeing >= 8 && agreeing * 10 >= points * 4;
            if sure {
                // A field of view learnt rescales the turn measured since the last one was, this frame's too.
                let s = if self.fixed_fov { 1.0 } else { self.learn_from_key(&lens, pose, &pyramid) };
                let pose = self.rescaled(pose, s);
                if s != 1.0 {
                    self.fov_since = (t, pose);
                }
                let delta = [pose.yaw - self.pose.yaw, pose.pitch - self.pose.pitch];
                self.last_delta = delta;
                let new_rate = [delta[0] / dt, delta[1] / dt];
                self.rate = if dt < 0.1 { [0.3 * self.rate[0] + 0.7 * new_rate[0], 0.3 * self.rate[1] + 0.7 * new_rate[1]] } else { new_rate };
                self.pose = pose;
            }
        }
        if !sure {
            self.rate = [0.0; 2];
            self.key = None;
        }
        step.sure = sure;
        self.poses.push_back((t, self.pose));
        while self.poses.front().is_some_and(|(at, _)| t - at > KEPT_S) {
            self.poses.pop_front();
        }
        self.last = Some((t, pyramid));
        self.last_step = step;
        step
    }

    /// The field of view learnt from the points followed from the key frame into this one (`pyramid`, seen turned to `pose`),
    /// once the view turned [`KEY_TURN`] from it; the key frame taken again then. How much the turns kept were rescaled by
    /// (1: not).
    fn learn_from_key(&mut self, lens: &Lens, pose: Pose, pyramid: &Pyramid) -> f32 {
        let Some((key_pose, key)) = self.key.take() else {
            self.key = Some((pose, pyramid.clone()));
            return 1.0;
        };
        let turned = (pose.yaw - key_pose.yaw).abs() + (pose.pitch - key_pose.pitch).abs();
        if turned < KEY_TURN {
            self.key = Some((key_pose, key));
            return 1.0;
        }
        let mut s = 1.0;
        // Once the field has held for a while, it is checked on every fourth key frame only (its cost, batch 1206).
        self.keys += 1;
        let settled = self.fov_frames >= 24 && self.fov_steady >= 24;
        if turned <= KEY_TURN_MOST && (!settled || self.keys % 4 == 0) {
            let k = self.scale;
            let full = |p: [f32; 2]| [p[0] * k + 0.5 * (k - 1.0), p[1] * k + 0.5 * (k - 1.0)];
            let small_of = |p: [f32; 2]| [(p[0] - 0.5 * (k - 1.0)) / k, (p[1] - 0.5 * (k - 1.0)) / k];
            let (rows0, rows1) = (key_pose.rows(), pose.rows());
            let (mut dirs, mut from, mut to) = (Vec::new(), Vec::new(), Vec::new());
            // Every second point: plenty to tell the fields apart.
            for p in corners(&key.0[0]).into_iter().step_by(2) {
                let d = lens.direction(&rows0, full(p));
                let Some(seed) = lens.project(&rows1, d).map(small_of).map(|s| [s[0] - p[0], s[1] - p[1]]) else { continue };
                let Some(q) = find(&key, pyramid, p, seed) else { continue };
                let Some(back) = find(pyramid, &key, q, [p[0] - q[0], p[1] - q[1]]) else { continue };
                if (back[0] - p[0]).hypot(back[1] - p[1]) > 0.6 {
                    continue;
                }
                dirs.push(d);
                from.push(full(p));
                to.push(full(q));
            }
            let n = dirs.len();
            if n >= 16 {
                let start = together(lens, pose, &dirs, &to, 4.0 * k);
                let (_, r) = fit(lens, pose, &dirs, &to, &start, 1.5 * k);
                let cut = (3.0 * 1.4826 * median(r.clone())).max(1.5 * k);
                let chosen: Vec<usize> = (0..n).filter(|i| r[*i] < cut).collect();
                if chosen.len() >= 16 && chosen.len() * 10 >= n * 6 {
                    s = self.learn_fov(&chosen.iter().map(|i| to[*i]).collect::<Vec<_>>(), &chosen.iter().map(|i| from[*i]).collect::<Vec<_>>(), key_pose, pose);
                }
            }
        }
        self.key = Some((self.rescaled(pose, s), pyramid.clone()));
        s
    }

    /// `pose` as the turn since the field of view last changed, measured with a field `s` times as narrow (pixels: the same
    /// pixels are a larger turn in a wider field).
    fn rescaled(&self, pose: Pose, s: f32) -> Pose {
        let a = self.fov_since.1;
        Pose { yaw: a.yaw + (pose.yaw - a.yaw) * s, pitch: a.pitch + (pose.pitch - a.pitch) * s }
    }

    /// Each field of view tried on a frame whose turn could tell them apart (`from` and `to`: the agreeing points in the last
    /// frame and this one, pixels); the cheapest over the recent ones taken once clearly better. How much the turns kept were
    /// rescaled by (1: not).
    fn learn_fov(&mut self, to: &[[f32; 2]], from: &[[f32; 2]], pose0: Pose, pose1: Pose) -> f32 {
        let candidates = fov_candidates();
        let mut costs = Vec::with_capacity(candidates.len());
        let mut turns = Vec::with_capacity(candidates.len());
        for fov in &candidates {
            let lens = Lens::new(self.size, *fov);
            let rows0 = pose0.rows();
            let dirs: Vec<V3> = from.iter().map(|p| lens.direction(&rows0, *p)).collect();
            let ones = vec![1.0; dirs.len()];
            // Started from the turn scaled to this field (the same pixels are a larger turn in a wider field).
            let s = (self.lens().f() / lens.f()).clamp(0.2, 5.0);
            let start = Pose { yaw: pose0.yaw + (pose1.yaw - pose0.yaw) * s, pitch: pose0.pitch + (pose1.pitch - pose0.pitch) * s };
            let (found, r) = fit(&lens, start, &dirs, to, &ones, 2.0 * self.scale);
            let c: f64 = r.iter().map(|e| (e.min(3.0 * self.scale) as f64).powi(2)).sum::<f64>() / r.len().max(1) as f64;
            costs.push(c);
            turns.push([found.yaw - pose0.yaw, found.pitch - pose0.pitch]);
        }
        let least = costs.iter().copied().fold(f64::MAX, f64::min).max(1e-6);
        for (k, c) in costs.iter().enumerate() {
            self.fov_cost[k] = 0.97 * self.fov_cost[k] + c / least;
        }
        self.fov_frames += 1;
        self.fov_steady += 1;
        if self.fov_frames < 12 {
            return 1.0;
        }
        let (best, cost) = self.fov_cost.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).map(|(i, c)| (i, *c)).unwrap_or((0, 0.0));
        let current = self.fov_cost.get(current_index(&candidates, self.fov_deg)).copied().unwrap_or(f64::MAX);
        if cost < 0.97 * current {
            // The turn since the field last changed was measured with this one: rescaled by as much as this sample's turn is
            // larger through the new field (not the ratio of the two fields' focal lengths: a turn fitted through a wrong field
            // is already partly right, batch 1206: 1.45 for 0.9 overshot by 12 degrees), and only it (a field that changes
            // again does not rescale what an earlier one measured).
            let (old, new) = (turns.get(current_index(&candidates, self.fov_deg)).copied(), turns[best]);
            let measured = [pose1.yaw - pose0.yaw, pose1.pitch - pose0.pitch];
            let base = old.unwrap_or(measured);
            let along = base[0] * base[0] + base[1] * base[1];
            let s = if along > 1e-6 { ((new[0] * base[0] + new[1] * base[1]) / along).clamp(0.2, 5.0) } else { 1.0 };
            self.pose = self.rescaled(self.pose, s);
            let since = self.fov_since.0;
            for i in 0..self.poses.len() {
                if self.poses[i].0 >= since {
                    self.poses[i].1 = self.rescaled(self.poses[i].1, s);
                }
            }
            self.rate = [self.rate[0] * s, self.rate[1] * s];
            self.fov_deg = candidates[best];
            self.fov_steady = 0;
            return s;
        }
        1.0
    }
}

/// Cheap strided luma comparison against the previous level-0 frame outside screen-fixed margins.
/// Returns `true` only when the scene is virtually pixel-identical so static frames bypass the
/// 4-level f32 gradient pyramid + Harris corners + pyramidal Lucas-Kanade work.
fn is_frame_static(prev: &Level, cur: &Gray) -> bool {
    let (w, h) = (cur.w as usize, cur.h as usize);
    if prev.w != w || prev.h != h || w < 32 || h < 24 || prev.px.len() != cur.px.len() {
        return false;
    }
    let sx = (w / 24).max(1);
    let sy = (h / 14).max(1);
    let mut sum = 0.0f32;
    let mut max_d = 0.0f32;
    let mut count = 0usize;
    let (wf, hf) = (w as f32, h as f32);
    for y in (h / 10..h * 95 / 100).step_by(sy) {
        let yf = y as f32 / hf;
        for x in (w / 40..w * 39 / 40).step_by(sx) {
            if screen_fixed(x as f32 / wf, yf) {
                continue;
            }
            let i = y * w + x;
            let d = (prev.px[i] - cur.px[i] as f32).abs();
            sum += d;
            if d > max_d {
                max_d = d;
            }
            count += 1;
        }
    }
    count >= 24 && (sum / count as f32) < 0.5 && max_d < 6.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_sim::{Room, Shot};

    #[test]
    fn a_pose_projects_its_own_directions_back() {
        let lens = Lens::new([1920, 1080], 60.0);
        let pose = Pose { yaw: 0.7, pitch: -0.3 };
        let rows = pose.rows();
        for p in [[960.0, 540.0], [10.0, 20.0], [1900.0, 1000.0]] {
            let d = lens.direction(&rows, p);
            let q = lens.project(&rows, d).unwrap();
            assert!((q[0] - p[0]).abs() < 0.01 && (q[1] - p[1]).abs() < 0.01, "{q:?} {p:?}");
            // As geometry's eye sees it.
            let e = lens.view(pose).project([d[0] * 3.0, d[1] * 3.0, d[2] * 3.0]).unwrap();
            assert!((e[0] - p[0]).abs() < 0.05 && (e[1] - p[1]).abs() < 0.05, "{e:?} {p:?}");
        }
        assert!(Pose { yaw: 0.0, pitch: 0.3 }.forward()[1] > 0.2, "a positive pitch looks up");
        assert!(Pose { yaw: 0.3, pitch: 0.0 }.forward()[0] < -0.2, "a positive yaw looks left");
    }

    /// The turn measured from frames of a room seen by a turning view, against the turn that made them.
    fn turns(fov: f32, path: &dyn Fn(f32) -> Pose, seconds: f32) -> (ViewTracker, Vec<(Pose, Pose)>) {
        let (tracker, out, _) = turns_under(fov, path, seconds, &|_| {});
        (tracker, out)
    }

    /// [`turns`], with `over` drawn on each frame (what stays on the screen while the view turns).
    fn turns_under(fov: f32, path: &dyn Fn(f32) -> Pose, seconds: f32, over: &dyn Fn(&mut Gray)) -> (ViewTracker, Vec<(Pose, Pose)>, Vec<Step>) {
        let room = Room::panels(7);
        let (w, h) = (480u32, 270u32);
        let mut tracker = ViewTracker::new([w * 4, h * 4], 4.0);
        let mut out = Vec::new();
        let mut steps = Vec::new();
        let frames = (seconds * 60.0) as usize;
        let start = path(0.0);
        for i in 0..frames {
            let t = i as f32 / 60.0;
            let truth = path(t);
            let shot = Shot { size: [w, h], fov_v_deg: fov, pose: truth, eye: [0.0; 3] };
            let mut g = room.render(&shot);
            over(&mut g);
            steps.push(tracker.step(&g, t as f64));
            let (_, got) = tracker.now().unwrap();
            out.push((Pose { yaw: truth.yaw - start.yaw, pitch: truth.pitch - start.pitch }, got));
        }
        (tracker, out, steps)
    }

    #[test]
    fn a_turning_view_is_followed_from_its_frames() {
        // Turning right at 90 degrees a second, then left and up, then a flick.
        let path = |t: f32| {
            let yaw = if t < 1.0 { -1.57 * t } else if t < 1.5 { -1.57 + 1.2 * (t - 1.0) } else { -0.97 - 4.0 * (t - 1.5) };
            let pitch = if t < 1.0 { 0.0 } else { (0.3 * (t - 1.0)).min(0.25) };
            Pose { yaw, pitch }
        };
        let (_, out) = turns(60.0, &path, 1.8);
        let worst = out.iter().map(|(a, b)| (a.yaw - b.yaw).abs().max((a.pitch - b.pitch).abs())).fold(0.0f32, f32::max);
        // A tenth of a degree a second of turning at most, in all.
        assert!(worst.to_degrees() < 1.0, "worst {:.2} degrees; end {:?}", worst.to_degrees(), out.last());
    }

    #[test]
    fn review_the_optical_lens_uses_the_configured_vertical_angle() {
        let mut tracker = ViewTracker::new([3840, 2160], 4.0);
        tracker.set_fov_deg(60.20);
        let expected = Lens::new([3840, 2160], 60.20);
        let direction = expected.direction(&Pose::default().rows(), [300.0, 200.0]);
        let actual = tracker.lens().project(&Pose::default().rows(), direction).unwrap();
        assert!((actual[0] - 300.0).abs() < 0.1, "wrong horizontal projection {actual:?}");
    }

    #[test]
    fn review_pinned_fov_holds_across_turns_and_unpinning_re_enables_learning() {
        let room = Room::panels(7);
        let (w, h) = (480u32, 270u32);
        let mut tracker = ViewTracker::new([w * 4, h * 4], 4.0);
        tracker.set_fov_deg(60.20);
        let path = |t: f32| Pose { yaw: 0.7 * (t * 2.5).sin(), pitch: 0.2 * (t * 1.7).sin() };
        // Feed turns rendered at 80 deg while pinned at 60.20 deg: optical learning must NOT override it.
        // (A second of them: some six samples of the field, of which the first would already override it.)
        for i in 0..60 {
            let t = i as f32 / 60.0;
            let g = room.render(&Shot { size: [w, h], fov_v_deg: 80.0, pose: path(t), eye: [0.0; 3] });
            tracker.step(&g, t as f64);
        }
        assert_eq!(tracker.fov_deg, 60.20, "pinned FOV must not be overwritten by optical learning");
        // Once the registry preference disappears, optical learning resumes and converges toward 80 deg.
        tracker.learn_fov_from_view();
        // It has learnt it once it holds it for half a second.
        let mut held = 0;
        for i in 60..300 {
            let t = i as f32 / 60.0;
            let g = room.render(&Shot { size: [w, h], fov_v_deg: 80.0, pose: path(t), eye: [0.0; 3] });
            tracker.step(&g, t as f64);
            held = if (tracker.fov_deg - 80.0).abs() <= 5.0 { held + 1 } else { 0 };
            if held == 30 {
                break;
            }
        }
        assert!((tracker.fov_deg - 80.0).abs() <= 5.0, "expected unpinned tracker to learn ~80 deg, got {}", tracker.fov_deg);
    }

    #[test]
    fn the_field_of_view_is_learnt_from_turns() {
        let path = |t: f32| Pose { yaw: 0.8 * (t * 2.5).sin(), pitch: 0.25 * (t * 1.7).sin() };
        let (tracker, out) = turns(80.0, &path, 4.0);
        assert!((tracker.fov_deg - 80.0).abs() <= 5.0, "learnt {}", tracker.fov_deg);
        let worst = out.iter().enumerate().map(|(i, (a, b))| ((a.yaw - b.yaw).abs().to_degrees(), i)).fold((0.0f32, 0), |m, x| if x.0 > m.0 { x } else { m });
        eprintln!("field learnt {} (since {:?}); worst {:.2} degrees at frame {}", tracker.fov_deg, tracker.fov_since, worst.0, worst.1);
        // The turn measured before the field was learnt is rescaled as a whole when it is: a few degrees off at most, which
        // each line's own picture takes back when it comes into view again.
        let (a, b) = out.last().unwrap();
        assert!((a.yaw - b.yaw).abs().to_degrees() < 3.0, "{a:?} {b:?}");
    }

    /// Batch 1206, Enzo's recording, frame 83: the world moved 241 pixels in one frame while translations drawn over it stayed;
    /// the turn found was 77 pixels. A flick is followed whole, past what stays on the screen.
    #[test]
    fn a_flick_is_followed_whole_past_what_stays_on_the_screen() {
        // Labels that stay put (as translations shown over the game do, burned into Enzo's recording): high contrast, so they
        // hold the corners of a fifth of the grid's cells.
        let over = |g: &mut Gray| {
            let (w, h) = (g.w as usize, g.h as usize);
            for (x0, y0) in [(0.12, 0.2), (0.55, 0.25), (0.2, 0.6), (0.6, 0.65), (0.4, 0.45)] {
                let (x0, y0) = ((x0 * w as f32) as usize, (y0 * h as f32) as usize);
                for y in y0..y0 + h / 14 {
                    for x in x0..x0 + w / 9 {
                        let (a, b) = ((x - x0) / 3, (y - y0) / 4);
                        g.px[y * w + x] = if (a * 7 + b * 13 + (a * b) % 5) % 3 == 0 { 230 } else { 30 };
                    }
                }
            }
        };
        // Still, then 0.25 radians (14 degrees, about 230 pixels at 1080 high) in one frame, then still.
        let path = |t: f32| Pose { yaw: if t < 0.25 { 0.0 } else { -0.25 }, pitch: 0.0 };
        let (_, out, steps) = turns_under(60.0, &path, 0.5, &over);
        let (a, b) = out.last().unwrap();
        let room = Room::panels(7);
        let shot = |yaw: f32| {
            let mut g = room.render(&Shot { size: [480, 270], fov_v_deg: 60.0, pose: Pose { yaw, pitch: 0.0 }, eye: [0.0; 3] });
            over(&mut g);
            Pyramid::of(&g)
        };
        let coarse = coarse_shift(&shot(0.0), &shot(-0.25));
        let around: Vec<(f32, Step)> = out[14..18].iter().zip(&steps[14..18]).map(|((_, b), s)| (b.yaw.to_degrees(), *s)).collect();
        assert!((a.yaw - b.yaw).abs().to_degrees() < 0.5, "turned {:.2} degrees, found {:.2}; whole picture moved {coarse:?}; frames 14 to 17 {around:?}", a.yaw.to_degrees(), b.yaw.to_degrees());
    }

    /// The whole picture's shift after a flick (where points are looked for again when the turn's speed did not carry them).
    #[test]
    fn the_whole_picture_s_shift_is_found_after_a_flick() {
        let room = Room::panels(7);
        let shot = |yaw: f32| Shot { size: [480, 270], fov_v_deg: 60.0, pose: Pose { yaw, pitch: 0.0 }, eye: [0.0; 3] };
        let (a, b) = (Pyramid::of(&room.render(&shot(0.0))), Pyramid::of(&room.render(&shot(-0.25))));
        let top = (a.0.len() - 1) as i32;
        // 0.25 radians at 270 high and 60 degrees: about 59 pixels to the left, at the smallest size that many over 2^top.
        let expected = -(270.0 * 0.5 / 30f32.to_radians().tan() * 0.25f32.tan()) / (1 << top) as f32;
        let got = coarse_shift(&a, &b);
        assert!(got.is_some_and(|g| (g[0] as f32 - expected).abs() <= 1.5 && g[1].abs() <= 1), "{got:?}, expected about [{expected:.1}, 0]");
    }

    /// Batch 1206: a view 33 degrees high turning slowly was followed as a 60 degree one (learnt only from frames that
    /// turned more than 0.6 degrees each, and never below 40). It is learnt against a key frame.
    #[test]
    fn a_narrow_field_is_learnt_from_a_slow_turn() {
        let path = |t: f32| Pose { yaw: 0.16 * (t * 1.2).sin(), pitch: 0.05 * (t * 0.9).sin() };
        let (tracker, _) = turns(33.0, &path, 6.0);
        assert!((tracker.fov_deg - 33.0).abs() <= 3.0, "learnt {}", tracker.fov_deg);
    }

    #[test]
    fn a_still_view_stays_still_and_points_on_vrchat_s_own_figures_are_left_out() {
        assert!(screen_fixed(0.5, 0.5) && screen_fixed(0.97, 0.1) && screen_fixed(0.3, 0.02) && !screen_fixed(0.3, 0.5));
        let (_, out) = turns(60.0, &|_| Pose { yaw: 0.2, pitch: 0.1 }, 0.5);
        for (a, b) in out {
            assert!((a.yaw - b.yaw).abs() < 1e-3 && (a.pitch - b.pitch).abs() < 1e-3, "{b:?}");
        }
    }
}
