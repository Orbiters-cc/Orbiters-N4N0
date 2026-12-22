//! The splats of one small view (a capture's card, batch 1233): of a set of hundreds of thousands, what a picture a few hundred pixels across can
//! show from about where its camera stands. What lies outside the view and a margin around it is left out; splats finer than a pixel are
//! merged with those that share their pixel and depth, as the tree of a shared capture merges them ([`crate::tree`]); what stands behind
//! surfaces nothing shows through is left out too. The set that comes back draws like the whole one at that size, for a small part of its
//! memory and time, from anywhere the camera moves within the margin.

use crate::camera::Camera;
use crate::gaussians::{sigmoid, Gaussians};
use crate::tree::{merge, Moment};
use rayon::prelude::*;

/// Splats fainter than this never show.
const FAINTEST: f32 = 0.02;
/// How deep a cell that is merged is, for how wide: pixels of the view.
const DEEP: f32 = 3.0;
/// The blocks what is hidden is worked out in (pixels), and how little light goes through where nothing behind shows.
const BLOCK: f32 = 4.0;
const THROUGH: f32 = 0.004;

/// Runs `f` with what it shares out kept to a few threads: small sets are made while the person scrolls.
pub fn calmly<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    match rayon::ThreadPoolBuilder::new().num_threads(3).build() {
        Ok(pool) => pool.install(f),
        Err(_) => f(),
    }
}

/// Where a splat is in the view: across, down (pixels), ahead (metres), and its largest and smallest standard deviation there (pixels).
struct Placed {
    x: f32,
    y: f32,
    z: f32,
    large: f32,
    i: u32,
}

fn placed(g: &Gaussians, i: usize, cam: &Camera) -> Option<Placed> {
    let m = g.means[i];
    let v: [f32; 3] = std::array::from_fn(|k| cam.r[k][0] * m[0] + cam.r[k][1] * m[1] + cam.r[k][2] * m[2] + cam.t[k]);
    if v[2] < 0.1 || sigmoid(g.opacity_logits[i]) < FAINTEST {
        return None;
    }
    let s = g.log_scales[i];
    let large = s[0].max(s[1]).max(s[2]).exp() * cam.fy / v[2];
    Some(Placed { x: cam.fx * v[0] / v[2] + cam.cx, y: cam.fy * v[1] / v[2] + cam.cy, z: v[2], large, i: i as u32 })
}

/// The splats of `g` that `cam`'s picture shows, and as far as `margin` pixels around and behind its edges.
pub fn of_view(g: &Gaussians, cam: &Camera, margin: f32) -> Gaussians {
    let (w, h) = (cam.width as f32, cam.height as f32);
    let inside = |p: &Placed, by: f32| p.x > -by && p.y > -by && p.x < w + by && p.y < h + by;
    let near: Vec<Placed> = (0..g.len()).into_par_iter().filter_map(|i| placed(g, i, cam)).filter(|p| inside(p, margin + 2.0 * p.large.min(4.0 * h))).collect();
    // The fine ones by their pixel and depth; the others stay as they are.
    let (fine, coarse): (Vec<Placed>, Vec<Placed>) = near.into_par_iter().partition(|p| p.large < 0.5);
    let step = (1.0 + DEEP / cam.fy).ln();
    let mut keyed: Vec<(u64, u32)> = fine
        .par_iter()
        .map(|p| {
            let c = |v: f32| (v + 4096.0).clamp(0.0, 16383.0) as u64;
            (((((p.z / 0.1).ln() / step) as u64) << 28) | (c(p.y) << 14) | c(p.x), p.i)
        })
        .collect();
    keyed.par_sort_unstable();
    let groups: Vec<&[(u64, u32)]> = keyed.chunk_by(|a, b| a.0 == b.0).collect();
    let merged: Vec<Moment> = groups.par_iter().map(|c| merge(&c.iter().map(|(_, i)| Moment::of(g, *i as usize)).collect::<Vec<_>>())).collect();
    let mut all = Gaussians::default();
    for p in &coarse {
        let i = p.i as usize;
        all.push(g.means[i], g.log_scales[i], g.rotations[i], g.opacity_logits[i], g.colors[i]);
    }
    for m in &merged {
        m.push_to(&mut all);
    }
    shown(&all, cam, margin)
}

/// What a splat covers seen from the camera (square metres, at the splat): a disc seen edge on hides next to nothing.
fn facing(g: &Gaussians, i: usize, cam: &Camera) -> f32 {
    let [w, x, y, z] = g.rotations[i];
    let n = (w * w + x * x + y * y + z * z).max(1e-12);
    let axes = [
        [1.0 - 2.0 * (y * y + z * z) / n, 2.0 * (x * y + w * z) / n, 2.0 * (x * z - w * y) / n],
        [2.0 * (x * y - w * z) / n, 1.0 - 2.0 * (x * x + z * z) / n, 2.0 * (y * z + w * x) / n],
        [2.0 * (x * z + w * y) / n, 2.0 * (y * z - w * x) / n, 1.0 - 2.0 * (x * x + y * y) / n],
    ];
    let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
    for (axis, s) in axes.iter().zip(g.log_scales[i]) {
        let [u, v]: [f32; 2] = std::array::from_fn(|r| s.exp() * (0..3).map(|k| cam.r[r][k] * axis[k]).sum::<f32>());
        (a, b, c) = (a + u * u, b + u * v, c + v * v);
    }
    std::f32::consts::TAU * (a * c - b * b).max(0.0).sqrt()
}

/// What of `g` shows in the picture and its margin: from the nearest on, a splat is left out once no light comes through anywhere near it.
fn shown(g: &Gaussians, cam: &Camera, margin: f32) -> Gaussians {
    let mut order: Vec<Placed> = (0..g.len()).into_par_iter().filter_map(|i| placed(g, i, cam)).collect();
    order.par_sort_unstable_by(|a, b| a.z.total_cmp(&b.z));
    let (cols, rows) = (((cam.width as f32 + 2.0 * margin) / BLOCK).ceil() as i64, ((cam.height as f32 + 2.0 * margin) / BLOCK).ceil() as i64);
    let mut through = vec![1.0f32; (cols * rows) as usize];
    // What the camera's move uncovers: an edge shifts by about the margin.
    let around = (margin / BLOCK).ceil() as i64;
    let mut kept = Gaussians::default();
    for p in &order {
        let (bx, by) = ((p.x + margin) / BLOCK, (p.y + margin) / BLOCK);
        let reach = (2.0 * p.large / BLOCK).ceil().min(64.0) as i64;
        let (cx, cy) = (bx.floor() as i64, by.floor() as i64);
        let look = reach + around;
        // Every other block is enough to see a gap by.
        let seen = (cy - look..=cy + look).step_by(2).any(|y| (cx - look..=cx + look).step_by(2).any(|x| x >= 0 && y >= 0 && x < cols && y < rows && through[(y * cols + x) as usize] > THROUGH));
        if !seen {
            continue;
        }
        let i = p.i as usize;
        kept.push(g.means[i], g.log_scales[i], g.rotations[i], g.opacity_logits[i], g.colors[i]);
        let alpha = sigmoid(g.opacity_logits[i]);
        let area = facing(g, i, cam) * (cam.fy / p.z).powi(2);
        if p.large < BLOCK {
            if cx >= 0 && cy >= 0 && cx < cols && cy < rows {
                through[(cy * cols + cx) as usize] *= 1.0 - (alpha * area / (BLOCK * BLOCK)).min(0.95);
            }
        } else {
            let thin = (area / (std::f32::consts::TAU * p.large * p.large)).min(1.0);
            let r = (p.large / BLOCK).ceil().min(64.0) as i64;
            for y in (cy - r).max(0)..=(cy + r).min(rows - 1) {
                for x in (cx - r).max(0)..=(cx + r).min(cols - 1) {
                    let (dx, dy) = ((x as f32 + 0.5 - bx) * BLOCK / p.large, (y as f32 + 0.5 - by) * BLOCK / p.large);
                    through[(y * cols + x) as usize] *= 1.0 - alpha * thin * (-0.5 * (dx * dx + dy * dy)).exp();
                }
            }
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gaussians::logit;

    /// Splats as wide as they are apart: nothing shows through.
    fn wall(g: &mut Gaussians, z: f32, half: i32, spacing: f32, color: [f32; 3]) {
        for y in -half..=half {
            for x in -half..=half {
                g.push([x as f32 * spacing, y as f32 * spacing, z], [spacing.ln(), spacing.ln(), 0.001f32.ln()], [1.0, 0.0, 0.0, 0.0], logit(0.97), color);
            }
        }
    }

    fn cam() -> Camera {
        Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1.0, 320, 180)
    }

    /// A fine wall comes back a fraction of its splats, its colour kept, and what is behind the camera does not come back.
    #[test]
    fn a_small_view_keeps_what_it_shows() {
        let mut g = Gaussians::default();
        wall(&mut g, 3.0, 400, 0.008, [0.8, 0.2, 0.1]);
        let front = g.len();
        wall(&mut g, -5.0, 60, 0.05, [0.0, 1.0, 0.0]);
        let small = of_view(&g, &cam(), 8.0);
        assert!(!small.is_empty() && small.len() < front / 3, "{} of {}", small.len(), g.len());
        assert!(small.means.iter().all(|m| m[2] > 2.0), "nothing behind the camera");
        assert!(small.colors.iter().all(|c| (c[0] - 0.8).abs() < 0.01 && (c[2] - 0.1).abs() < 0.01));
    }

    /// What stands behind an opaque wall is left out. (One of splats wide enough to stay as they are: fine ones merged into one a pixel let a
    /// few hundredths of the light through, and what shows by it stays.)
    #[test]
    fn what_a_wall_hides_is_left_out() {
        let mut g = Gaussians::default();
        wall(&mut g, 3.0, 200, 0.02, [0.8, 0.2, 0.1]);
        wall(&mut g, 9.0, 60, 0.05, [0.0, 0.0, 1.0]);
        let small = of_view(&g, &cam(), 8.0);
        let behind = small.means.iter().filter(|m| m[2] > 6.0).count();
        assert!(small.len() > 10_000 && behind < small.len() / 50, "{behind} of {}", small.len());
    }

    /// A gap in what stands in front keeps what shows through it.
    #[test]
    fn what_shows_through_a_gap_stays() {
        let mut g = Gaussians::default();
        wall(&mut g, 3.0, 200, 0.02, [1.0, 0.0, 0.0]);
        let holed: Vec<usize> = (0..g.len()).filter(|i| g.means[*i][0].hypot(g.means[*i][1]) > 0.4).collect();
        let mut h = Gaussians::default();
        for i in holed {
            h.push(g.means[i], g.log_scales[i], g.rotations[i], g.opacity_logits[i], g.colors[i]);
        }
        wall(&mut h, 9.0, 60, 0.05, [0.0, 0.0, 1.0]);
        let small = of_view(&h, &cam(), 8.0);
        assert!(small.means.iter().any(|m| m[2] > 6.0 && m[0].abs() < 0.5 && m[1].abs() < 0.5));
    }
}
