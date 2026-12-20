//! Box culling before projection (batch 1229, stereo + cull): a viewer's set is cut at upload into cells, each
//! Gaussian into the cell of its mean, and each view's projection (shaders/project.wgsl) skips the
//! Gaussians of the cells no part of which can reach its pixels. One wide view of a room shows about a third of a
//! capture and a cube face a sixth: the rest cost the projection a read of its 64 bytes of parameters each, to find
//! it draws nothing.
//!
//! Exact: a cell is skipped only when none of its Gaussians' footprints, as the projection would draw them, reaches
//! the view's pixels (see [`Cells::flags`]); what is drawn does not change.
//!
//! The cells are cones from the set's middle ([`build_polar`]): [`SIDES`]² directions on each side of a cube around it, by
//! [`SHELLS`] shells of distance cut at the means' quantiles. A view's planes all meet at its eye, which stays near
//! where the capture was taken: cones cross few of them, where a grid of boxes (16³ measured) kept the cells around
//! the eye, the densest, in every view (heavy picture, one wide view: 64 % of the splats in the cells kept, against
//! 37 % with cones; 25 % lie in the view). Each cell keeps a sphere: a
//! centre, the farthest mean from it, and the farthest reach of a footprint (mean distance plus 3.33 σ of the largest
//! axis). A Gaussian reaching farther than its cell's half extent, or than the median cell's, goes to [`ALWAYS`] instead, which every view draws, so
//! that a few large ones do not make their cells' spheres cover the room.

use crate::camera::Camera;
use crate::gaussians::Gaussians;

/// Cones: directions on each side of a cube around the set's middle, and shells of distance ([`build_polar`]): 6 × 16² × 40 = 61440 cells.
pub const SIDES: usize = 16;
pub const SHELLS: usize = 40;
/// The cell id of Gaussians every view draws (too large for their cell, or not finite).
pub const ALWAYS: u16 = u16::MAX;
/// Words of the flags each view uploads: a bit for every id a u16 can hold, [`ALWAYS`] included.
pub const FLAG_WORDS: usize = 65536 / 32;
/// The most σ a footprint reaches (common.wgsl `alpha_reach`: 3.33 σ at most), with room for rounding.
const REACH_SIGMAS: f32 = 3.34;
/// Pixels of slack beyond the view's edge a footprint may reach and still be skipped: none of it is shown.
const SLACK_PX: f32 = 2.0;
/// Means a quantile cut is taken from at most (a sample, evenly spaced).
const SAMPLE: usize = 65536;

#[derive(Clone, Copy, Debug, Default)]
struct Bound {
    centre: [f32; 3],
    /// The farthest mean from the centre.
    means: f32,
    /// The farthest a footprint reaches from the centre: mean distance plus [`REACH_SIGMAS`] σ.
    reach: f32,
    /// The largest [`REACH_SIGMAS`] σ of a Gaussian in the cell.
    largest: f32,
    count: u32,
}

/// A set's cells ([`build`]).
#[derive(Clone, Debug, Default)]
pub struct Cells {
    bounds: Vec<Bound>,
    /// Gaussians every view draws.
    pub always: usize,
}

/// The settings of a view's projection that widen footprints beyond a Gaussian's own (crate::gpu::Frame).
#[derive(Clone, Copy, Debug)]
pub struct Widening {
    /// Variance added to every footprint along x and y (pixels²): the 2D filter, plus the confidence control's blur.
    pub var_px: f32,
    /// The frustum clamp's limits on x/z and y/z (crate::cpu::FRUSTUM_CLAMP): the Jacobian is taken no farther out.
    pub clamp: [f32; 2],
    /// The near plane (metres along the view).
    pub near: f32,
}

/// Cuts a set into cells: each Gaussian's cell id, two to a word (the even Gaussian in the low half), and the cells.
pub fn build(g: &Gaussians) -> (Vec<u32>, Cells) {
    build_polar(g, SIDES, SHELLS)
}

/// Cells as cones from the set's middle (each axis's median mean): `sides` × `sides` directions on each of a cube's six faces, by `shells` shells of distance
/// (quantiles), so that a view from near the middle, whose planes all meet at its eye, crosses few of them.
pub fn build_polar(g: &Gaussians, sides: usize, shells: usize) -> (Vec<u32>, Cells) {
    let sides = sides.clamp(1, 16);
    let shells = shells.clamp(1, (65535 / (6 * sides * sides)).max(1));
    let n = g.len();
    let step = n.div_ceil(SAMPLE).max(1);
    let sample: Vec<[f32; 3]> = g.means.iter().step_by(step).copied().filter(|m| m.iter().all(|x| x.is_finite())).collect();
    let mut centre = [0f32; 3];
    for (a, c) in centre.iter_mut().enumerate() {
        let mut v: Vec<f32> = sample.iter().map(|m| m[a]).collect();
        v.sort_unstable_by(f32::total_cmp);
        *c = v.get(v.len() / 2).copied().unwrap_or(0.0);
    }
    let dist = |m: [f32; 3]| ((m[0] - centre[0]).powi(2) + (m[1] - centre[1]).powi(2) + (m[2] - centre[2]).powi(2)).sqrt();
    let mut d: Vec<f32> = sample.iter().map(|m| dist(*m)).collect();
    d.sort_unstable_by(f32::total_cmp);
    let cuts: Vec<f32> = (1..shells).map(|k| d.get(k * d.len() / shells).copied().unwrap_or(0.0)).collect();
    // A cell's own size: half the diagonal of its piece of shell (its depth, and its width across at its far side). A
    // Gaussian smaller than that stays in its cell even when the cell holds only a few means (a small set's cells do).
    let far = d.last().copied().unwrap_or(0.0);
    let size = |c: usize| {
        let shell = c / (6 * sides * sides);
        let r0 = if shell == 0 { 0.0 } else { cuts[shell - 1] };
        let r1 = cuts.get(shell).copied().unwrap_or(far).max(r0);
        let across = r1 * 2.0 / sides as f32;
        0.5 * ((r1 - r0).powi(2) + 2.0 * across * across).sqrt()
    };
    build_cells(g, 6 * sides * sides * shells, size, |m| {
        let v = [m[0] - centre[0], m[1] - centre[1], m[2] - centre[2]];
        let a = [v[0].abs(), v[1].abs(), v[2].abs()];
        let axis = if a[0] >= a[1] && a[0] >= a[2] { 0 } else if a[1] >= a[2] { 1 } else { 2 };
        let face = axis * 2 + usize::from(v[axis] < 0.0);
        let big = a[axis].max(1e-9);
        let (p, q) = ((axis + 1) % 3, (axis + 2) % 3);
        let bin = |x: f32| (((x / big + 1.0) * 0.5 * sides as f32) as usize).min(sides - 1);
        let shell = cuts.partition_point(|&c| c <= dist(m));
        ((shell * 6 + face) * sides + bin(v[p])) * sides + bin(v[q])
    })
}

fn build_cells(g: &Gaussians, cells: usize, size: impl Fn(usize) -> f32, cell_of: impl Fn([f32; 3]) -> usize + Sync) -> (Vec<u32>, Cells) {
    use rayon::prelude::*;
    let n = g.len();
    // Each one's reach and cell, on every core (the set's first frame waits for them).
    let reaches: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let ls = g.log_scales[i];
            let largest = ls[0].max(ls[1]).max(ls[2]);
            REACH_SIGMAS * ((2.0 * largest).exp() + g.filter(i)).sqrt()
        })
        .collect();
    let reach = |i: usize| reaches[i];
    let mut ids: Vec<u16> = g
        .means
        .par_iter()
        .zip(reaches.par_iter())
        .map(|(m, r)| if m.iter().all(|x| x.is_finite()) && r.is_finite() { cell_of(*m) as u16 } else { ALWAYS })
        .collect();
    // Each cell's box of means.
    let mut lo = vec![[f32::INFINITY; 3]; cells];
    let mut hi = vec![[f32::NEG_INFINITY; 3]; cells];
    for (m, &id) in g.means.iter().zip(&ids) {
        if id == ALWAYS {
            continue;
        }
        let c = id as usize;
        for a in 0..3 {
            lo[c][a] = lo[c][a].min(m[a]);
            hi[c][a] = hi[c][a].max(m[a]);
        }
    }
    let mut bounds: Vec<Bound> = (0..cells)
        .map(|c| {
            if lo[c][0] > hi[c][0] {
                return Bound::default();
            }
            let centre = [0.5 * (lo[c][0] + hi[c][0]), 0.5 * (lo[c][1] + hi[c][1]), 0.5 * (lo[c][2] + hi[c][2])];
            Bound { centre, ..Bound::default() }
        })
        .collect();
    let half_extent: Vec<f32> = (0..cells)
        .map(|c| if lo[c][0] > hi[c][0] { 0.0 } else { 0.5 * ((hi[c][0] - lo[c][0]).powi(2) + (hi[c][1] - lo[c][1]).powi(2) + (hi[c][2] - lo[c][2]).powi(2)).sqrt() })
        .collect();
    // Second pass: the spheres; a Gaussian reaching farther than its cell's half extent, than a typical cell's and than
    // the cell's own size (a cell of a few means has next to none) is drawn by every view instead.
    let typical = {
        let mut e: Vec<f32> = half_extent.iter().copied().filter(|e| *e > 0.0).collect();
        e.sort_unstable_by(f32::total_cmp);
        e.get(e.len() / 2).copied().unwrap_or(0.0).max(0.01)
    };
    let mut always = 0;
    for (i, id) in ids.iter_mut().enumerate() {
        if *id == ALWAYS {
            always += 1;
            continue;
        }
        let c = *id as usize;
        let r = reach(i);
        if r > half_extent[c].max(typical).max(size(c)) {
            *id = ALWAYS;
            always += 1;
            continue;
        }
        let b = &mut bounds[c];
        let m = g.means[i];
        let d = ((m[0] - b.centre[0]).powi(2) + (m[1] - b.centre[1]).powi(2) + (m[2] - b.centre[2]).powi(2)).sqrt();
        b.means = b.means.max(d);
        b.reach = b.reach.max(d + r);
        b.largest = b.largest.max(r);
        b.count += 1;
    }
    let mut words = vec![0u32; n.div_ceil(2)];
    for (i, id) in ids.iter().enumerate() {
        words[i / 2] |= u32::from(*id) << (16 * (i % 2));
    }
    (words, Cells { bounds, always })
}

impl Cells {
    /// Cells no Gaussian is in.
    pub fn len(&self) -> usize {
        self.bounds.iter().filter(|b| b.count > 0).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The flags of the cells a view can show (bit `id` of word `id / 32`; [`ALWAYS`] always set), and the Gaussians
    /// in them, [`Cells::always`] included.
    ///
    /// A Gaussian's footprint, as the projection draws it, reaches at most 3.33 σ of its 2D covariance, whose
    /// variance along x is at most fx² σ²(1 + u_c²)/z² for σ its largest axis (3D filter included), u_c its x/z
    /// clamped to the frustum clamp, plus `var_px`; and likewise along y. A cell is skipped when, for one side of the
    /// view widened by `3.33 √var_px` and [`SLACK_PX`] pixels, every footprint of the cell lies beyond it: its mean's
    /// distance to that plane exceeds its reach scaled by √(1 + clamp²)/√(1 + L²) (L the side's slope); or when every
    /// mean lies before the near plane, which the projection drops.
    pub fn flags(&self, cam: &Camera, widen: &Widening, out: &mut [u32]) -> usize {
        out.fill(0);
        let set = |out: &mut [u32], id: usize| out[id / 32] |= 1 << (id % 32);
        set(out, ALWAYS as usize);
        let extra = REACH_SIGMAS * widen.var_px.max(0.0).sqrt() + SLACK_PX;
        // Slopes of the four sides (x/z right and left, y/z down and up), each widened, and their normals' lengths.
        let (fx, fy) = (cam.fx.max(1e-6), cam.fy.max(1e-6));
        let right = (cam.width as f32 - 0.5 + extra - cam.cx) / fx;
        let left = (cam.cx + 0.5 + extra) / fx;
        let down = (cam.height as f32 - 0.5 + extra - cam.cy) / fy;
        let up = (cam.cy + 0.5 + extra) / fy;
        let kx = (1.0 + widen.clamp[0] * widen.clamp[0]).sqrt();
        let ky = (1.0 + widen.clamp[1] * widen.clamp[1]).sqrt();
        // Per side: the plane's normal in the camera (outward), its length, and how much a reach grows there.
        let sides = [([1.0f32, 0.0, -right], kx), ([-1.0, 0.0, -left], kx), ([0.0, 1.0, -down], ky), ([0.0, -1.0, -up], ky)];
        let sides = sides.map(|(nrm, k)| {
            let len = (nrm[0] * nrm[0] + nrm[1] * nrm[1] + nrm[2] * nrm[2]).sqrt();
            ([nrm[0] / len, nrm[1] / len, nrm[2] / len], (k / len.max(1.0)).max(1.0) - 1.0)
        });
        let mut shown = 0;
        for (c, b) in self.bounds.iter().enumerate() {
            if b.count == 0 {
                continue;
            }
            let p = [
                cam.r[0][0] * b.centre[0] + cam.r[0][1] * b.centre[1] + cam.r[0][2] * b.centre[2] + cam.t[0],
                cam.r[1][0] * b.centre[0] + cam.r[1][1] * b.centre[1] + cam.r[1][2] * b.centre[2] + cam.t[1],
                cam.r[2][0] * b.centre[0] + cam.r[2][1] * b.centre[1] + cam.r[2][2] * b.centre[2] + cam.t[2],
            ];
            let mut seen = p[2] + b.means >= widen.near;
            for (nrm, grow) in &sides {
                if !seen {
                    break;
                }
                let d = nrm[0] * p[0] + nrm[1] * p[1] + nrm[2] * p[2];
                seen = d <= b.reach + grow * b.largest;
            }
            if seen {
                set(out, c);
                shown += b.count as usize;
            }
        }
        shown + self.always
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam(width: u32, height: u32, f: f32) -> Camera {
        Camera { r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], t: [0.0; 3], fx: f, fy: f, cx: width as f32 * 0.5 - 0.5, cy: height as f32 * 0.5 - 0.5, width, height }
    }

    #[test]
    fn a_view_keeps_the_cells_before_it_and_skips_those_behind_and_aside() {
        let mut g = Gaussians::default();
        // A ring of small Gaussians around the eye, 5 m away.
        for k in 0..3600 {
            let a = k as f32 * std::f32::consts::TAU / 3600.0;
            g.push([5.0 * a.sin(), (k % 7) as f32 * 0.1, 5.0 * a.cos()], [-4.0; 3], [1.0, 0.0, 0.0, 0.0], 0.0, [0.5; 3]);
        }
        let (ids, cells) = build(&g);
        assert_eq!(ids.len(), 1800);
        assert_eq!(cells.always, 0);
        let mut flags = vec![0u32; FLAG_WORDS];
        let widen = Widening { var_px: 0.3, clamp: [1.3, 1.3], near: 0.05 };
        // A 90° view along +z: about a quarter of the ring, and never one behind.
        let shown = cells.flags(&cam(256, 256, 128.0), &widen, &mut flags);
        assert!(shown >= 900 && shown < 1800, "{shown}");
        for (i, m) in g.means.iter().enumerate() {
            let id = (ids[i / 2] >> (16 * (i % 2))) & 0xFFFF;
            let flagged = flags[id as usize / 32] >> (id % 32) & 1 == 1;
            // Every mean inside the view (with its footprint) is kept.
            if m[2] > 0.0 && (m[0] / m[2]).abs() < 1.05 && (m[1] / m[2]).abs() < 1.05 {
                assert!(flagged, "{m:?}");
            }
            if m[2] < -1.0 {
                assert!(!flagged, "{m:?}");
            }
        }
    }

    #[test]
    fn large_gaussians_are_always_drawn() {
        let mut g = Gaussians::default();
        for k in 0..2000 {
            g.push([k as f32 * 0.01, 0.0, 0.0], [-5.0; 3], [1.0, 0.0, 0.0, 0.0], 0.0, [0.5; 3]);
        }
        g.push([1.0, 0.0, 0.0], [2.0; 3], [1.0, 0.0, 0.0, 0.0], 0.0, [0.5; 3]);
        g.push([f32::NAN, 0.0, 0.0], [0.0; 3], [1.0, 0.0, 0.0, 0.0], 0.0, [0.5; 3]);
        let (ids, cells) = build(&g);
        assert_eq!(cells.always, 2);
        assert_eq!(ids[1000] & 0xFFFF, u32::from(ALWAYS));
        assert_eq!(ids[1000] >> 16, u32::from(ALWAYS));
    }
}
