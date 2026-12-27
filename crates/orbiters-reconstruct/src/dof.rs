//! A viewer's depth of field (crate::gpu::Gpu::dof, shaders/project.wgsl): each splat blurred on the GPU by its own
//! circle of confusion, a thin lens's, for its depth along the view. A point `z` metres ahead, seen through a lens of
//! `aperture` metres across focused at `focus` metres, spreads over a disc `fy · aperture · |1/focus − 1/z|` pixels
//! across (`fy`: the camera's focal length in pixels): nothing at the focus, growing on either side of it, towards
//! `fy · aperture / focus` far behind it. The splat's 2D covariance grows by that disc's variance (a disc of radius r
//! has r²/4 along each axis) and its opacity falls as its footprint grows, so the light it gives is kept (as the 2D filter
//! keeps it). Foreground and background scale the disc in front of the focus and behind it.
//!
//! A lens of a shape ([`Lens`], batch 1232): a splat whose disc outgrows it by far is drawn as the disc itself, a flat
//! round, hexagon, pentagon, octagon or star of that size ([`DepthOfField::shaped`]), its weight kept, as a real lens
//! spreads a point of light over the shape of its opening. Smaller discs grow the splat's Gaussian as above, so a
//! gaussian depth blur, and every splat near the focus, draws as before.
//!
//! Auto focus (crate::gpu::Gpu::probe): the projection pass also adds, at one pixel, each splat's optical depth there
//! (−ln(1 − α), α as the raster sees it and without the depth of field's blur) into [`BINS`] bins of depth. Light
//! through a set of splats keeps `Π(1 − α) = e^(−Σ optical depth)` in any order, so the bins say, without sorting, at
//! what depth what is under the pixel has hidden half of what lies behind it: the nearest surface that dominates the
//! pixel ([`focus_of`]). Under the sky, or nothing that hides half, the focus is far away ([`FAR_FOCUS`]).

/// Bins of the auto focus's depth histogram, from [`NEAREST`] to [`FARTHEST`] metres, evenly in the log of the depth.
pub const BINS: usize = 256;
pub const NEAREST: f32 = 0.05;
pub const FARTHEST: f32 = 2000.0;
/// The histogram's fixed point: optical depth × this per splat (a splat at most −ln(0.01) ≈ 4.6, so a bin holds
/// 220 000 opaque splats before it would wrap).
pub const SCALE: f32 = 4096.0;
/// Where the focus goes when nothing under the dot hides half of what is behind it (the sky, the background).
pub const FAR_FOCUS: f32 = 1000.0;
/// The aperture at full strength, in metres across: a subject 2 m away in a 60° view with the background far behind
/// it puts the background in discs about 8 % of the picture's height across.
pub const APERTURE_MAX: f32 = 0.2;
/// The largest disc, as a share of the picture's height (a splat near the eye focused far away would otherwise cover
/// the view, and cost as much).
pub const MAX_COC: f32 = 0.12;

/// The shape of the lens's opening: Gaussian grows each splat's own shape (the depth blur of before); the others draw a
/// splat far out of focus as that shape (project.wgsl, raster.wgsl `entry_weight`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lens {
    #[default]
    Gaussian,
    Round,
    Hexagon,
    Pentagon,
    Octagon,
    Star,
}

/// A star's inner corners, as a share of its outer ones (orbiters_ui::photo::blur::Aperture's star).
pub const STAR_INNER: f32 = 0.45;
/// A splat is drawn as the lens's shape once the disc's variance is this many times its own largest.
pub const SHAPED_OVER: f32 = 3.0;
/// ... and the disc at least this many pixels across its radius.
pub const SHAPED_RADIUS: f32 = 2.5;

impl Lens {
    /// Its corners (0 for round), the turn of the first from straight up (radians, clockwise on screen), its inner
    /// corners' share (1 but for the star) and its area for a radius of 1: the shaders' `frame.lens`. Zero for
    /// Gaussian (no splat shaped).
    pub fn uniform(self) -> [f32; 4] {
        use std::f32::consts::{PI, TAU};
        let polygon = |n: f32| n / 2.0 * (TAU / n).sin();
        match self {
            Lens::Gaussian => [0.0; 4],
            Lens::Round => [0.0, 0.0, 1.0, PI],
            Lens::Hexagon => [6.0, PI / 6.0, 1.0, polygon(6.0)],
            Lens::Pentagon => [5.0, 0.0, 1.0, polygon(5.0)],
            Lens::Octagon => [8.0, PI / 8.0, 1.0, polygon(8.0)],
            Lens::Star => [10.0, 0.0, STAR_INNER, 10.0 * 0.5 * STAR_INNER * (TAU / 10.0).sin()],
        }
    }

    /// How far a point `d` (pixels, y down) from the middle of a shape of radius `r` is, as a share of the way to its edge
    /// along the same direction (below 1 inside): raster.wgsl `lens_reach`.
    pub fn reach(self, d: [f32; 2], r: f32) -> f32 {
        let [n, turn, inner, _] = self.uniform();
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt() / r.max(1e-6);
        if n < 3.0 {
            return len;
        }
        use std::f32::consts::TAU;
        let step = TAU / n;
        // The angle from straight up, clockwise on screen (y down), from the first corner.
        let a = (d[0].atan2(-d[1]) - turn).rem_euclid(TAU);
        let k = (a / step).floor();
        let along = a - k * step;
        let odd = (k as i32) % 2 == 1;
        let (r0, r1) = if odd { (inner, 1.0) } else { (1.0, if inner < 1.0 { inner } else { 1.0 }) };
        // The edge between the corners at 0 (radius r0) and `step` (radius r1), along the angle `along`.
        let edge = r0 * r1 * step.sin() / (r0 * along.sin() + r1 * (step - along).sin());
        len / edge
    }
}

/// The depth of field a viewer draws with. Off with an aperture of 0 (the default).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DepthOfField {
    /// The lens's opening, metres across (0: everything sharp).
    pub aperture: f32,
    /// Metres along the view to what is sharp.
    pub focus: f32,
    /// 0 to 1: how much of the disc shows in front of the focus and behind it.
    pub near: f32,
    pub far: f32,
    /// Tints the splats at the focus (while a focus distance is being set).
    pub show_plane: bool,
    /// The opening's shape.
    pub lens: Lens,
}

impl DepthOfField {
    pub fn on(&self) -> bool {
        self.aperture > 0.0 && self.focus > 0.0 && (self.near > 0.0 || self.far > 0.0)
    }

    /// The disc a point `z` metres along the view spreads over, in pixels across, for a camera of focal length `fy`
    /// pixels and a picture `height` pixels high (as project.wgsl computes it).
    pub fn coc(&self, fy: f32, height: f32, z: f32) -> f32 {
        if !self.on() || z <= 0.0 {
            return 0.0;
        }
        let d = 1.0 / self.focus - 1.0 / z;
        let side = if d > 0.0 { self.far } else { self.near };
        (fy * self.aperture * d.abs() * side.clamp(0.0, 1.0)).min(MAX_COC * height)
    }

    /// The variance (pixels²) the disc adds along each axis of a splat's 2D covariance.
    pub fn variance(&self, fy: f32, height: f32, z: f32) -> f32 {
        let r = 0.5 * self.coc(fy, height, z);
        r * r / 4.0
    }

    /// A 2D covariance `(a, b, c)` (pixels², `[[a, b], [b, c]]`) and opacity blurred by the disc for depth `z`: wider,
    /// fainter, its weight kept (as project.wgsl does).
    pub fn blur(&self, fy: f32, height: f32, z: f32, cov: [f32; 3], opacity: f32) -> ([f32; 3], f32) {
        let v = self.variance(fy, height, z);
        if v <= 0.0 {
            return (cov, opacity);
        }
        let [a, b, c] = cov;
        let before = a * c - b * b;
        let (a2, c2) = (a + v, c + v);
        let after = a2 * c2 - b * b;
        ([a2, b, c2], opacity * (before / after).max(0.0).sqrt())
    }

    /// A splat drawn as the lens's shape at depth `z` (project.wgsl): the shape's radius in pixels and the opacity that
    /// keeps the splat's weight over its area; none for a Gaussian lens, or while the disc does not outgrow the splat's
    /// own covariance `cov` by [`SHAPED_OVER`] (then [`DepthOfField::blur`] draws it).
    pub fn shaped(&self, fy: f32, height: f32, z: f32, cov: [f32; 3], opacity: f32) -> Option<(f32, f32)> {
        let area = self.lens.uniform()[3];
        let v = self.variance(fy, height, z);
        if area <= 0.0 || v <= 0.0 {
            return None;
        }
        let [a, b, c] = cov;
        let mid = 0.5 * (a + c);
        let largest = mid + (mid * mid - (a * c - b * b)).max(0.0).sqrt();
        let r = 2.0 * (v + mid).sqrt();
        if v < SHAPED_OVER * largest || r < SHAPED_RADIUS {
            return None;
        }
        // A Gaussian's weight is its peak times 2π√det; a flat shape's, its opacity times its area.
        let weight = opacity * std::f32::consts::TAU * (a * c - b * b).max(0.0).sqrt();
        Some((r, weight / (area * r * r)))
    }
}

/// The bin of a depth (metres), as project.wgsl bins it.
pub fn bin_of(z: f32) -> usize {
    let t = (z.max(1e-6).ln() - NEAREST.ln()) / (FARTHEST.ln() - NEAREST.ln());
    ((t * BINS as f32).floor().max(0.0) as usize).min(BINS - 1)
}

/// The depth at `t` bins from the nearest (fractions between).
fn depth_at(t: f32) -> f32 {
    (NEAREST.ln() + t / BINS as f32 * (FARTHEST.ln() - NEAREST.ln())).exp()
}

/// The focus distance of a probe's histogram: the depth at which what is under the pixel, front to back, has let
/// through half of the light (optical depth ln 2), between the bin's ends by how far into it that falls; [`FAR_FOCUS`]
/// when it never does.
pub fn focus_of(bins: &[u32]) -> f32 {
    let half = std::f32::consts::LN_2;
    let mut seen = 0.0f32;
    for (i, &b) in bins.iter().enumerate() {
        let od = b as f32 / SCALE;
        if od > 0.0 && seen + od >= half {
            let into = ((half - seen) / od).clamp(0.0, 1.0);
            return depth_at(i as f32 + into);
        }
        seen += od;
    }
    FAR_FOCUS
}

/// The optical depth a splat of blending weight `alpha` adds to its bin, in the histogram's fixed point.
pub fn optical_depth(alpha: f32) -> u32 {
    (-(1.0 - alpha.clamp(0.0, 0.99)).ln() * SCALE).round() as u32
}

/// Eases the focus from `from` towards `to` over `dt` seconds (in the log of the distance, so near and far ease alike;
/// about 0.12 s to get most of the way).
pub fn ease(from: f32, to: f32, dt: f32) -> f32 {
    if !(from > 0.0) || !from.is_finite() {
        return to;
    }
    let k = 1.0 - (-dt.max(0.0) / 0.12).exp();
    (from.ln() + (to.ln() - from.ln()) * k).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_shape_reaches_its_edge_at_one() {
        use std::f32::consts::PI;
        // Round: the radius every way.
        for a in [0.0f32, 1.0, 2.5, 4.0] {
            assert!((Lens::Round.reach([10.0 * a.sin(), -10.0 * a.cos()], 10.0) - 1.0).abs() < 1e-5);
        }
        // Polygons: at 1 on their corners (straight up for a pentagon, 30° off for a hexagon) and on their sides' middles
        // at the apothem.
        let at = |lens: Lens, angle: f32, len: f32| lens.reach([len * angle.sin(), -len * angle.cos()], 1.0);
        assert!((at(Lens::Pentagon, 0.0, 1.0) - 1.0).abs() < 1e-5, "a pentagon's corner points up");
        assert!((at(Lens::Pentagon, PI / 5.0, (PI / 5.0).cos()) - 1.0).abs() < 1e-5);
        assert!((at(Lens::Hexagon, PI / 6.0, 1.0) - 1.0).abs() < 1e-5);
        assert!((at(Lens::Hexagon, 0.0, (PI / 6.0).cos()) - 1.0).abs() < 1e-5, "a hexagon's flat side is up");
        assert!((at(Lens::Octagon, PI / 8.0, 1.0) - 1.0).abs() < 1e-5);
        // The star: its points at 1, its inner corners at STAR_INNER, a point between points well inside a pentagon's reach.
        assert!((at(Lens::Star, 0.0, 1.0) - 1.0).abs() < 1e-5);
        assert!((at(Lens::Star, PI / 5.0, STAR_INNER) - 1.0).abs() < 1e-5);
        assert!(at(Lens::Star, PI / 5.0, 0.6) > 1.0, "outside between two points");
        assert!(at(Lens::Pentagon, PI / 5.0, 0.6) < 1.0);
        // Areas: the shape's, for a radius of 1.
        assert!((Lens::Round.uniform()[3] - PI).abs() < 1e-6);
        assert!((Lens::Hexagon.uniform()[3] - 1.5 * 3f32.sqrt()).abs() < 1e-5);
        assert_eq!(Lens::Gaussian.uniform(), [0.0; 4]);
    }

    #[test]
    fn the_focus_is_where_half_the_light_is_hidden() {
        let mut bins = vec![0u32; BINS];
        // A thin veil at 1 m (lets 90 % through), a surface at 4 m (hides 80 %), more behind at 30 m.
        bins[bin_of(1.0)] += optical_depth(0.1);
        bins[bin_of(4.0)] += optical_depth(0.8);
        bins[bin_of(30.0)] += optical_depth(0.99);
        let f = focus_of(&bins);
        let step = (FARTHEST.ln() - NEAREST.ln()) / BINS as f32;
        assert!((f.ln() - 4f32.ln()).abs() <= step * 1.01, "{f}");
        // Without the surface, past the veil: the far wall.
        bins[bin_of(4.0)] = 0;
        assert!((focus_of(&bins).ln() - 30f32.ln()).abs() <= step * 1.01);
        // Nothing that hides half: far away (the sky).
        let mut thin = vec![0u32; BINS];
        thin[bin_of(2.0)] = optical_depth(0.3);
        assert_eq!(focus_of(&thin), FAR_FOCUS);
        assert_eq!(focus_of(&vec![0; BINS]), FAR_FOCUS);
        // Several faint splats at one depth add up to a surface.
        let mut many = vec![0u32; BINS];
        for _ in 0..4 {
            many[bin_of(7.0)] += optical_depth(0.25);
        }
        assert!((focus_of(&many).ln() - 7f32.ln()).abs() <= step * 1.01);
    }

    #[test]
    fn easing_heads_for_the_new_focus_without_overshooting() {
        let mut f = 2.0;
        let mut last = f;
        for _ in 0..30 {
            f = ease(f, 10.0, 1.0 / 60.0);
            assert!(f > last && f <= 10.0);
            last = f;
        }
        assert!(f > 9.0, "{f}");
        assert_eq!(ease(0.0, 5.0, 0.016), 5.0, "nothing to ease from");
    }
}
