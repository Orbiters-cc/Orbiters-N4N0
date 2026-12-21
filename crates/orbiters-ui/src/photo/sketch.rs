//! Ink bleed and Pencil: two looks of React Bits' "SVG Filter Pack" (its `inkBleed` and `pencilShading` filters, MIT +
//! Commons Clause, notice in THIRD_PARTY_LICENSES.md), their maths ported from SVG filter primitives to the editor's
//! passes. The Toolkit's photoshoot (`PhotoshootEffects.shader`) and the GPU (`gpu.wgsl`) do the same steps, so a look
//! is the same in all three places for the same settings.
//!
//! The filters work on encoded values (`color-interpolation-filters="sRGB"`), with their noise from SVG's
//! `feTurbulence` (the specification's Perlin noise and its seeded tables, [`Turbulence`]). A filter's lengths are
//! pixels of the picture it is given; here they are pixels of a picture [`REFERENCE_HEIGHT`] high (the example's), scaled
//! with the picture's height, so a preview, a saved picture and a 4K one look alike. The noise is fixed to the picture:
//! the same on every frame of a moving view, never crawling. Measured against Chrome's own output of the filters
//! (1280×720): within 1.8 of 255 on average.

use super::{decode, encode, Image, InkBleed, Pencil};
use rayon::prelude::*;
use std::sync::OnceLock;

/// The height in pixels the filters' lengths are given for (the example's picture).
pub const REFERENCE_HEIGHT: f32 = 720.0;

/// Size of the lattice of `feTurbulence` (`BSize`).
const B: usize = 0x100;
/// Entries of its tables (`BSize + BSize + 2`).
pub const LATTICE: usize = B + B + 2;

/// The seeded tables of SVG's `feTurbulence` (SVG 1.1, 15.24, `init`): a shuffled lattice and a gradient per colour
/// channel. Chrome's, Firefox's and the specification's code make the same ones from a seed.
pub struct Turbulence {
    selector: [usize; LATTICE],
    gradient: [[[f32; 2]; LATTICE]; 4],
}

impl Turbulence {
    pub fn new(seed: i64) -> Self {
        const M: i64 = 2_147_483_647;
        let random = |s: i64| {
            let r = 16807 * (s % 127_773) - 2836 * (s / 127_773);
            if r <= 0 {
                r + M
            } else {
                r
            }
        };
        let mut s = seed;
        if s <= 0 {
            s = -(s % (M - 1)) + 1;
        }
        if s > M - 1 {
            s = M - 1;
        }
        let mut selector = [0usize; LATTICE];
        let mut gradient = [[[0f64; 2]; LATTICE]; 4];
        for g in gradient.iter_mut() {
            for (i, sel) in selector.iter_mut().enumerate().take(B) {
                *sel = i;
                for j in 0..2 {
                    s = random(s);
                    g[i][j] = ((s % (B as i64 * 2)) - B as i64) as f64 / B as f64;
                }
                let n = (g[i][0] * g[i][0] + g[i][1] * g[i][1]).sqrt();
                g[i][0] /= n;
                g[i][1] /= n;
            }
        }
        let mut i = B;
        loop {
            i -= 1;
            if i == 0 {
                break;
            }
            let k = selector[i];
            s = random(s);
            let j = (s % B as i64) as usize;
            selector[i] = selector[j];
            selector[j] = k;
        }
        for i in 0..B + 2 {
            selector[B + i] = selector[i];
            for g in gradient.iter_mut() {
                g[B + i] = g[i];
            }
        }
        let gradient = gradient.map(|g| g.map(|v| [v[0] as f32, v[1] as f32]));
        Self { selector, gradient }
    }

    /// The tables of a seed used here, made once.
    pub fn seeded(seed: i64) -> &'static Turbulence {
        static TABLES: OnceLock<[Turbulence; 4]> = OnceLock::new();
        let t = TABLES.get_or_init(|| SEEDS.map(Turbulence::new));
        &t[SEEDS.iter().position(|s| *s == seed).expect("a seed of SEEDS")]
    }

    /// As the GPU and the Toolkit read them: the lattice (`LATTICE` values), then each channel's gradients (x, y).
    pub fn flat(&self) -> Vec<f32> {
        let mut out: Vec<f32> = self.selector.iter().map(|v| *v as f32).collect();
        for g in &self.gradient {
            out.extend(g.iter().flat_map(|v| [v[0], v[1]]));
        }
        out
    }

    /// The specification's `noise2` for colour channel `c` at `(x, y)`.
    fn noise2(&self, c: usize, x: f32, y: f32) -> f32 {
        let tx = x + 4096.0;
        let ty = y + 4096.0;
        let (ix, iy) = (tx as i32, ty as i32);
        let bx0 = (ix & 0xff) as usize;
        let bx1 = (bx0 + 1) & 0xff;
        let by0 = (iy & 0xff) as usize;
        let by1 = (by0 + 1) & 0xff;
        let rx0 = tx - ix as f32;
        let rx1 = rx0 - 1.0;
        let ry0 = ty - iy as f32;
        let ry1 = ry0 - 1.0;
        let i = self.selector[bx0];
        let j = self.selector[bx1];
        let (b00, b10, b01, b11) = (self.selector[i + by0], self.selector[j + by0], self.selector[i + by1], self.selector[j + by1]);
        let sx = rx0 * rx0 * (3.0 - 2.0 * rx0);
        let sy = ry0 * ry0 * (3.0 - 2.0 * ry0);
        let g = &self.gradient[c];
        let u = rx0 * g[b00][0] + ry0 * g[b00][1];
        let v = rx1 * g[b10][0] + ry0 * g[b10][1];
        let a = u + sx * (v - u);
        let u = rx0 * g[b01][0] + ry1 * g[b01][1];
        let v = rx1 * g[b11][0] + ry1 * g[b11][1];
        let b = u + sx * (v - u);
        a + sy * (b - a)
    }

    /// `feTurbulence type="fractalNoise"`'s value of channel `c` (0 to 1) at the point `(x, y)`.
    pub fn fractal(&self, c: usize, frequency: [f32; 2], octaves: u32, x: f32, y: f32) -> f32 {
        let (mut vx, mut vy) = (x * frequency[0], y * frequency[1]);
        let (mut sum, mut ratio) = (0.0, 1.0);
        for _ in 0..octaves {
            sum += self.noise2(c, vx, vy) / ratio;
            vx *= 2.0;
            vy *= 2.0;
            ratio *= 2.0;
        }
        ((sum + 1.0) * 0.5).clamp(0.0, 1.0)
    }
}

/// The filters' seeds: the ink's roughness and paper fibres, the pencil's two hatchings.
pub const SEEDS: [i64; 4] = [INK_SEED, FIBRE_SEED, HATCH_A_SEED, HATCH_B_SEED];
pub const INK_SEED: i64 = 7;
pub const FIBRE_SEED: i64 = 3;
pub const HATCH_A_SEED: i64 = 11;
pub const HATCH_B_SEED: i64 = 5;
/// The noises' frequencies (per pixel of the reference) and octaves.
pub const INK_NOISE: ([f32; 2], u32) = ([0.035, 0.035], 3);
pub const FIBRES: ([f32; 2], u32) = ([0.9, 0.9], 2);
pub const HATCH_A: ([f32; 2], u32) = ([0.012, 0.85], 2);
pub const HATCH_B: ([f32; 2], u32) = ([0.85, 0.012], 2);

/// Pixels of the picture per pixel of the reference.
pub fn scale(height: u32) -> f32 {
    (height as f32 / REFERENCE_HEIGHT).max(1e-3)
}

/// Where the noise is read for the pixel `(x, y)` of a picture of `scale`: the pixel's centre in pixels of the
/// reference, and the half pixel Chrome adds (its noise matches at the pixel's index plus one).
pub fn noise_point(x: u32, y: u32, scale: f32) -> (f32, f32) {
    ((x as f32 + 0.5) / scale + 0.5, (y as f32 + 0.5) / scale + 0.5)
}

/// Sub-points a side for the fine noises (the paper's fibres, the hatching) of a picture under the reference's height:
/// there they would change faster than its pixels and alias (a small preview streaked where the picture is not), so
/// each pixel averages them over `n × n` points, as the picture drawn large and made smaller would. 1 from the reference
/// up, at most 4.
pub fn subsamples(scale: f32) -> u32 {
    if scale >= 1.0 {
        1
    } else {
        ((1.0 / scale).ceil() as u32).clamp(1, 4)
    }
}

/// The outline's Laplacian: its taps' distance in pixels (a pixel of the reference, but at least one of the picture's),
/// and the gain that brings a wider one back to the reference's (a Laplacian grows with the square of its taps'
/// distance). From the reference's height up, `(scale, 1)`: under it the picture has no detail between its pixels for
/// closer taps to see.
pub fn outline_taps(scale: f32) -> (f32, f32) {
    let taps = scale.max(1.0);
    (taps, (scale / taps) * (scale / taps))
}

/// [`noise_point`] of the sub-point `(i, j)` of `n × n` in the pixel `(x, y)` (the pixel's centre when `n` is 1).
pub fn sub_point(x: u32, y: u32, i: u32, j: u32, n: u32, scale: f32) -> (f32, f32) {
    let step = 1.0 / n as f32;
    ((x as f32 + (i as f32 + 0.5) * step) / scale + 0.5, (y as f32 + (j as f32 + 0.5) * step) / scale + 0.5)
}

/// The filters' grey (`feColorMatrix` with Rec. 709's weights) of an encoded colour.
pub fn grey(c: [f32; 3]) -> f32 {
    c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
}

/// How far the ink is pushed about (pixels of the reference), and how much it spreads after.
pub fn ink_reach(bleed: f32) -> (f32, f32) {
    let b = bleed.clamp(0.0, 1.0);
    (2.0 + b * 12.0, 0.3 + b * 1.6)
}

/// The ink where the softened grey is darker than the threshold (`feComponentTransfer`, slope 9).
pub fn ink_tone(grey: f32, threshold: f32) -> f32 {
    (9.0 * grey - 9.0 * threshold.clamp(0.2, 0.9) + 0.5).clamp(0.0, 1.0)
}

/// Light specks of the paper's fibres over the ink: what shows of the paper (0 to 1, as the ink's tone).
pub fn grained(ink: f32, fibre: f32, grain: f32) -> f32 {
    let g = grain.clamp(0.0, 1.0);
    let speck = (g * 0.25 - g * 0.5 * fibre).clamp(0.0, 1.0);
    speck + ink * (1.0 - speck)
}

/// The pencil's shading of a tone: its hatching (0 to 1) weighs `strokes`, its darkness the rest; what is left of the
/// paper (0 to 1).
pub fn pencil_light(tone: f32, hatch: f32, strokes: f32) -> f32 {
    let s = strokes.clamp(0.0, 1.0);
    let (k1, k2) = (s * 1.25, (1.0 - s) * 0.75);
    let alpha = (k1 + k2).min(1.0);
    let dark = 1.0 - tone;
    1.0 - (k1 * dark * hatch + k2 * dark).clamp(0.0, alpha) / alpha
}

/// The pencil's tone (`feFuncR type="gamma"`): darker as `darkness` grows.
pub fn pencil_tone(grey: f32, darkness: f32) -> f32 {
    grey.clamp(0.0, 1.0).powf(1.25 - darkness.clamp(0.0, 1.0) * 0.75)
}

/// The outline's ink from the softened grey's Laplacian (0: ink, 1: paper).
pub fn pencil_lines(edges: f32, outline: f32) -> f32 {
    let o = outline.clamp(0.0, 1.0) * 14.0;
    (1.0 + o * 0.035 - o * edges.clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

/// The cross-hatching: two noises streaked across and down, mixed, and their contrast raised (0 to 1).
pub fn hatching(a: [f32; 2], b: [f32; 2]) -> f32 {
    // Each noise's red and alpha, mixed as premultiplied colours (`feComposite arithmetic`), then unpremultiplied.
    let alpha = 0.65 * a[1] + 0.35 * b[1];
    let red = 0.65 * a[0] * a[1] + 0.35 * b[0] * b[1];
    let r = if alpha > 0.0 { red / alpha } else { 0.0 };
    (2.4 * r - 0.55).clamp(0.0, 1.0)
}

/// The colour of a tone between the ink (0) and the paper (1), encoded.
pub fn colorize(tone: f32, ink: [u8; 3], paper: [u8; 3]) -> [f32; 3] {
    let t = tone.clamp(0.0, 1.0);
    std::array::from_fn(|k| {
        let (i, p) = (ink[k] as f32 / 255.0, paper[k] as f32 / 255.0);
        i + (p - i) * t
    })
}

/// Straight encoded colour and alpha of each pixel.
fn shown(img: &Image) -> Vec<([f32; 3], f32)> {
    img.data
        .par_iter()
        .map(|p| {
            let a = p[3];
            if a <= 0.0 {
                ([0.0; 3], 0.0)
            } else {
                ([encode(p[0] / a), encode(p[1] / a), encode(p[2] / a)], a)
            }
        })
        .collect()
}

/// Ink bleed: the picture's dark parts as ink soaked into paper, ragged at the edges, with fibres showing through.
pub fn ink_bleed(img: &mut Image, s: &InkBleed) {
    let (w, h) = (img.width as usize, img.height as usize);
    if w == 0 || h == 0 {
        return;
    }
    let k = scale(img.height);
    let shown = shown(img);
    let ink_noise = Turbulence::seeded(INK_SEED);
    let fibres = Turbulence::seeded(FIBRE_SEED);
    let (push, spread) = ink_reach(s.bleed);
    let push = push * k;
    // The grey pushed about by the noise (`feDisplacementMap`, read at the nearest pixel), premultiplied.
    let mut rough = Image::new(img.width, img.height);
    rough.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let (px, py) = noise_point(x as u32, y as u32, k);
            let dx = push * (ink_noise.fractal(0, INK_NOISE.0, INK_NOISE.1, px, py) - 0.5);
            let dy = push * (ink_noise.fractal(1, INK_NOISE.0, INK_NOISE.1, px, py) - 0.5);
            let sx = ((x as f32 + dx + 0.5).floor() as i64).clamp(0, w as i64 - 1) as usize;
            let sy = ((y as f32 + dy + 0.5).floor() as i64).clamp(0, h as i64 - 1) as usize;
            let (c, a) = shown[sy * w + sx];
            *o = [grey(c) * a, a, 0.0, 0.0];
        }
    });
    super::blur::gaussian(&mut rough, spread * k);
    let (ink, paper) = s.colors.colors();
    let n = subsamples(k);
    let step = 1.0 / n as f32;
    img.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, p) in row.iter_mut().enumerate() {
            // Each sub-point its own ink (the bled grey between pixels; at 1 a side, the pixel's own) and fibres, averaged.
            let mut sum = 0.0;
            for j in 0..n {
                for i in 0..n {
                    let b = rough.sample(x as f32 + (i as f32 + 0.5) * step, y as f32 + (j as f32 + 0.5) * step);
                    let g = if b[1] > 0.0 { b[0] / b[1] } else { 0.0 };
                    let (px, py) = sub_point(x as u32, y as u32, i, j, n, k);
                    sum += grained(ink_tone(g, s.threshold), fibres.fractal(0, FIBRES.0, FIBRES.1, px, py), s.grain);
                }
            }
            let c = colorize(sum / (n * n) as f32, ink, paper);
            let a = p[3];
            *p = [decode(c[0]) * a, decode(c[1]) * a, decode(c[2]) * a, a];
        }
    });
}

/// Pencil: the picture's tones shaded with cross-hatched strokes and its edges drawn as lines, in graphite on paper.
pub fn pencil(img: &mut Image, s: &Pencil) {
    let (w, h) = (img.width as usize, img.height as usize);
    if w == 0 || h == 0 {
        return;
    }
    let k = scale(img.height);
    let shown = shown(img);
    let mut smooth = Image { width: img.width, height: img.height, data: shown.par_iter().map(|(c, a)| [grey(*c) * a, *a, 0.0, 0.0]).collect() };
    super::blur::gaussian(&mut smooth, 1.3 * k);
    let at = |x: f32, y: f32| {
        let v = smooth.sample(x, y);
        if v[1] > 0.0 {
            v[0] / v[1]
        } else {
            0.0
        }
    };
    let (ta, tb) = (Turbulence::seeded(HATCH_A_SEED), Turbulence::seeded(HATCH_B_SEED));
    let (ink, paper) = s.colors.colors();
    let n = subsamples(k);
    let (taps, gain) = outline_taps(k);
    img.data.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, p) in row.iter_mut().enumerate() {
            let (g, _) = shown[y * w + x];
            let tone = pencil_tone(grey(g), s.darkness);
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            // `feConvolveMatrix`'s Laplacian, its taps a pixel of the reference apart (at least one of the picture's).
            let mut around = 0.0;
            for (dx, dy) in [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)] {
                around += at(cx + dx * taps, cy + dy * taps);
            }
            let lines = pencil_lines((gain * (8.0 * at(cx, cy) - around)).clamp(0.0, 1.0), s.outline);
            // The hatching of each sub-point (at 1 a side, the pixel's centre), averaged.
            let mut drawn = 0.0;
            for j in 0..n {
                for i in 0..n {
                    let (px, py) = sub_point(x as u32, y as u32, i, j, n, k);
                    let hatch = hatching(
                        [ta.fractal(0, HATCH_A.0, HATCH_A.1, px, py), ta.fractal(3, HATCH_A.0, HATCH_A.1, px, py)],
                        [tb.fractal(0, HATCH_B.0, HATCH_B.1, px, py), tb.fractal(3, HATCH_B.0, HATCH_B.1, px, py)],
                    );
                    drawn += pencil_light(tone, hatch, s.strokes) * lines;
                }
            }
            let c = colorize(drawn / (n * n) as f32, ink, paper);
            let a = p[3];
            *p = [decode(c[0]) * a, decode(c[1]) * a, decode(c[2]) * a, a];
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photo::{InkColors, Rgba8};

    #[test]
    fn turbulence_tables_are_the_specifications() {
        // The lattice is a permutation of 0..256 repeated, the gradients unit vectors.
        let t = Turbulence::new(7);
        let mut seen: Vec<usize> = t.selector[..B].to_vec();
        seen.sort();
        assert_eq!(seen, (0..B).collect::<Vec<_>>());
        assert_eq!(t.selector[B..B + 2], t.selector[..2]);
        for g in &t.gradient {
            for v in g.iter() {
                assert!(((v[0] * v[0] + v[1] * v[1]).sqrt() - 1.0).abs() < 1e-5);
            }
        }
        // Noise is zero on the lattice and stays within its range.
        assert!(t.noise2(0, 3.0, 5.0).abs() < 1e-6);
        for i in 0..200 {
            let v = t.fractal(1, [0.035, 0.035], 3, i as f32 * 3.7, i as f32 * 1.3);
            assert!((0.0..=1.0).contains(&v));
        }
        // Different seeds, different noise.
        assert_ne!(Turbulence::new(3).flat(), t.flat());
        assert_eq!(t.flat().len(), LATTICE * 9);
    }

    #[test]
    fn the_steps_follow_the_filters() {
        // Ink: dark under the threshold, paper above, the switch 1/9 wide.
        assert_eq!(ink_tone(0.3, 0.65), 0.0);
        assert_eq!(ink_tone(0.9, 0.65), 1.0);
        assert!((ink_tone(0.65, 0.65) - 0.5).abs() < 1e-6);
        // No grain leaves the ink as it is; fibres darker than the middle lighten it.
        assert_eq!(grained(0.0, 0.2, 0.0), 0.0);
        assert!((grained(0.0, 0.0, 1.0) - 0.25).abs() < 1e-6 && grained(0.0, 0.8, 1.0) == 0.0);
        // Pencil: white paper stays white, black is shaded by the strokes and the rest.
        assert_eq!(pencil_light(1.0, 0.7, 0.35), 1.0);
        let k = 0.35 * 1.25 + 0.65 * 0.75;
        assert!((pencil_light(0.0, 1.0, 0.35) - 0.0).abs() < 1e-6);
        assert!((pencil_light(0.0, 0.0, 0.35) - (1.0 - 0.65 * 0.75 / k)).abs() < 1e-6);
        assert_eq!(pencil_lines(0.0, 0.8), 1.0);
        assert!(pencil_lines(0.2, 0.8) < 0.1);
        assert!((pencil_tone(0.5, 0.6) - 0.5f32.powf(0.8)).abs() < 1e-6);
        assert_eq!(colorize(0.0, [27, 26, 31], [243, 239, 230]), [27.0 / 255.0, 26.0 / 255.0, 31.0 / 255.0]);
    }

    fn picture() -> Image {
        // Dark on the left half, light on the right, a mid grey band across.
        let (w, h) = (96u32, 64u32);
        let mut px = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let v = if (28..36).contains(&y) { 128 } else if x < 48 { 30 } else { 230 };
                px.extend([v, v, v, 255]);
            }
        }
        Image::from_rgba8(&Rgba8::new(w, h, px))
    }

    #[test]
    fn ink_bleed_turns_dark_to_ink_and_light_to_paper() {
        let mut img = picture();
        ink_bleed(&mut img, &InkBleed::default());
        let out = img.to_rgba8();
        let at = |x: usize, y: usize| &out.pixels[(y * 96 + x) * 4..(y * 96 + x) * 4 + 4];
        let (ink, paper) = InkColors::Black.colors();
        // The dark side is ink, the light side paper (fibres only lighten the ink).
        assert!(at(10, 10)[0].abs_diff(ink[0]) <= 12, "{:?}", at(10, 10));
        assert!(at(80, 50)[0].abs_diff(paper[0]) <= 2, "{:?}", at(80, 50));
        assert_eq!(at(80, 50)[3], 255);
        // The same settings give the same picture (no randomness from run to run).
        let mut again = picture();
        ink_bleed(&mut again, &InkBleed::default());
        assert_eq!(again.to_rgba8(), out);
        // Its colours are the chosen ones.
        let mut blue = picture();
        ink_bleed(&mut blue, &InkBleed { colors: InkColors::Blue, ..Default::default() });
        let b = blue.to_rgba8();
        assert!(b.pixels[(10 * 96 + 10) * 4 + 2] > b.pixels[(10 * 96 + 10) * 4], "blue ink");
    }

    #[test]
    fn pencil_draws_edges_and_shades_the_dark() {
        let mut img = picture();
        pencil(&mut img, &Pencil::default());
        let out = img.to_rgba8();
        let lum = |x: usize, y: usize| out.pixels[(y * 96 + x) * 4] as f32;
        let mean = |x0: usize, x1: usize, y0: usize, y1: usize| {
            let mut s = 0.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    s += lum(x, y);
                }
            }
            s / ((x1 - x0) * (y1 - y0)) as f32
        };
        // The dark side is shaded darker than the light side, and the edge between them is drawn.
        assert!(mean(4, 40, 4, 24) + 60.0 < mean(56, 92, 4, 24), "{} {}", mean(4, 40, 4, 24), mean(56, 92, 4, 24));
        let edge = (40..56).map(|x| lum(x, 12)).fold(f32::MAX, f32::min);
        assert!(edge < mean(56, 92, 4, 24) - 80.0, "an outline at the edge: {edge}");
    }

    #[test]
    fn a_layers_transparent_parts_stay_transparent() {
        let mut layer = Image::new(40, 40);
        for y in 10..30 {
            for x in 10..30 {
                layer.data[y * 40 + x] = [0.2, 0.2, 0.2, 1.0];
            }
        }
        let mut pencilled = layer.clone();
        ink_bleed(&mut layer, &InkBleed::default());
        pencil(&mut pencilled, &Pencil::default());
        for img in [&layer, &pencilled] {
            assert_eq!(img.data[0], [0.0; 4]);
            assert_eq!(img.data[20 * 40 + 20][3], 1.0);
        }
    }

    #[test]
    fn the_look_holds_at_any_size() {
        // The same picture at its size and at twice it: the mean tone and the share of ink agree.
        let small = picture();
        let rgba = small.to_rgba8();
        let mut big_px = Vec::new();
        for y in 0..128usize {
            for x in 0..192usize {
                let i = ((y / 2) * 96 + x / 2) * 4;
                big_px.extend_from_slice(&rgba.pixels[i..i + 4]);
            }
        }
        let big = Image::from_rgba8(&Rgba8::new(192, 128, big_px));
        for look in 0..2 {
            let (mut a, mut b) = (small.clone(), big.clone());
            if look == 0 {
                ink_bleed(&mut a, &InkBleed::default());
                ink_bleed(&mut b, &InkBleed::default());
            } else {
                pencil(&mut a, &Pencil::default());
                pencil(&mut b, &Pencil::default());
            }
            let mean = |i: &Image| i.to_rgba8().pixels.chunks(4).map(|p| p[0] as f32).sum::<f32>() / (i.data.len() as f32);
            assert!((mean(&a) - mean(&b)).abs() < 12.0, "look {look}: {} {}", mean(&a), mean(&b));
        }
    }

    #[test]
    fn a_small_picture_looks_like_a_large_one_made_smaller() {
        // A preview under the reference's height: its outlines, ink, fibres and hatching agree with the picture drawn at
        // the reference's height and made smaller (box), instead of aliasing into specks and streaks. A snowy texture
        // (6-pixel flecks: detail the small picture still has, so only aliasing tells them apart; away from the ink's
        // threshold, where the grain alone would cross it) with a dark disc and bar.
        let (big_w, big_h, f) = (240u32, 720u32, 3u32);
        let mut px = Vec::with_capacity((big_w * big_h * 4) as usize);
        for y in 0..big_h {
            for x in 0..big_w {
                let hash = ((x / 6).wrapping_mul(73_856_093) ^ (y / 6).wrapping_mul(19_349_663)).wrapping_mul(2_654_435_761) >> 24;
                let (dx, dy) = (x as f32 - 120.0, y as f32 - 300.0);
                let v = if dx * dx + dy * dy < 70.0 * 70.0 || (180..200).contains(&x) { 40 } else { 200 + (hash % 50) as i32 };
                px.extend([v as u8, v as u8, v as u8, 255]);
            }
        }
        let big_px = Rgba8::new(big_w, big_h, px);
        let (small_w, small_h) = (big_w / f, big_h / f);
        let mut small_px = Vec::with_capacity((small_w * small_h * 4) as usize);
        for y in 0..small_h {
            for x in 0..small_w {
                for c in 0..4 {
                    let mut sum = 0u32;
                    for j in 0..f {
                        for i in 0..f {
                            sum += big_px.pixels[(((y * f + j) * big_w + x * f + i) * 4 + c) as usize] as u32;
                        }
                    }
                    small_px.push(((sum + f * f / 2) / (f * f)) as u8);
                }
            }
        }
        let mut means = [0.0f32; 2];
        for look in 0..2 {
            let (mut big, mut small) = (Image::from_rgba8(&big_px), Image::from_rgba8(&Rgba8::new(small_w, small_h, small_px.clone())));
            if look == 0 {
                ink_bleed(&mut big, &InkBleed::default());
                ink_bleed(&mut small, &InkBleed::default());
            } else {
                pencil(&mut big, &Pencil::default());
                pencil(&mut small, &Pencil::default());
            }
            let (big, small) = (big.to_rgba8(), small.to_rgba8());
            let mut off = 0.0f32;
            for y in 0..big_h / f {
                for x in 0..big_w / f {
                    let mut sum = 0.0;
                    for j in 0..f {
                        for i in 0..f {
                            sum += big.pixels[(((y * f + j) * big_w + x * f + i) * 4) as usize] as f32;
                        }
                    }
                    off += (small.pixels[((y * (big_w / f) + x) * 4) as usize] as f32 - sum / (f * f) as f32).abs();
                }
            }
            let mean = off / ((big_w / f) * (big_h / f)) as f32;
            println!("look {look}: {mean:.2} of 255 off the large picture made smaller");
            means[look] = mean;
        }
        // Without the sub-points and the outline's wider taps: 1.97 and 39.8; with them, 1.38 and 4.0.
        assert!(means[0] < 1.6 && means[1] < 5.0, "ink, pencil: {means:?} of 255 off the large picture made smaller");
    }
}
