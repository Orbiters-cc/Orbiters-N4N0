//! A small scene to show surfaces over, where each kind of them is to be chosen (Settings, Appearance): drawn by what draws the
//! window's own, over a picture that is sharp where nothing lies on it.

use super::*;
use egui::{ColorImage, TextureHandle, TextureOptions};

/// The picture's size, and how much smaller its blurred copies are.
const SIZE: [usize; 2] = [340, 200];
const LESS: usize = 4;
/// The blurs of a body and of its edge, in the copies' pixels: a scene this small has as much less of them.
const BLURS: [f32; 2] = [4.6, 0.8];

/// The scene in one set of colours.
pub struct Scene {
    sharp: TextureHandle,
    /// The same, as the window's background is kept for its surfaces ([`Behind`]).
    copies: TextureHandle,
}

impl Scene {
    /// Bands of light in `accent` over the theme's darkest.
    pub fn new(ctx: &Context, accent: Color32) -> Self {
        let sharp = picture(accent);
        let copies = copies(&sharp);
        let load = |name: &str, [w, h]: [usize; 2], of: &[[f32; 3]]| {
            let pixels = of.iter().map(|c| Color32::from_rgb(byte(c[0]), byte(c[1]), byte(c[2]))).collect();
            ctx.load_texture(name, ColorImage::new([w, h], pixels), TextureOptions::LINEAR)
        };
        Self { sharp: load("orbiters-surface-scene", SIZE, &sharp), copies: load("orbiters-surface-scene-behind", [SIZE[0] / LESS, SIZE[1] / LESS * 2], &copies) } // i18n: not shown (names of textures)
    }

    /// The scene over `area`, in corners of `radius`.
    pub fn paint(&self, painter: &Painter, area: Rect, radius: f32) {
        paint::squircle_texture(painter, area, [theme::squircle(radius); 4], self.sharp.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }

    fn behind(&self, area: Rect) -> Behind {
        Behind { texture: self.copies.id(), area, k: 1.0, veil: None }
    }

    /// A frame of `fill` over the scene in `area`; `usual` is its colour as ever.
    pub fn frame(&self, painter: &Painter, area: Rect, rect: Rect, radius: f32, fill: Fill, usual: Color32) {
        self.surface(painter, area, rect, radius, fill, usual, Size::Frame);
    }

    /// An element of `fill`, likewise.
    pub fn element(&self, painter: &Painter, area: Rect, rect: Rect, radius: f32, fill: Fill, usual: Color32) {
        self.surface(painter, area, rect, radius, fill, usual, Size::Element);
    }

    fn surface(&self, painter: &Painter, area: Rect, rect: Rect, radius: f32, fill: Fill, usual: Color32, size: Size) {
        let ppp = painter.ctx().pixels_per_point();
        painter.add(match fill {
            Fill::Transparent => flat(rect, radius, looks::corners(), usual, ppp),
            Fill::Plain => flat(rect, radius, looks::corners(), opaque(usual), ppp),
            Fill::Translucent | Fill::Glass => body(rect, radius, looks::corners(), fill, &self.behind(area), size, true, ppp),
        });
    }
}

fn byte(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Three waves of light, each with a sharp crest, and a few lines a page could have.
fn picture(accent: Color32) -> Vec<[f32; 3]> {
    let part = |c: Color32| [c.r(), c.g(), c.b()].map(|x| f32::from(x) / 255.0);
    let (ground, light) = (part(theme::ink_950()), part(accent));
    let [w, h] = SIZE;
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let mut lit = 0.0f32;
            let mut white = 0.0f32;
            for i in 0..3 {
                let i = i as f32;
                let crest = 0.12 + 0.3 * i + 0.13 * (u * 5.2 + i * 1.9).sin();
                let under = (v - crest) * h as f32;
                let edge = (under + 0.5).clamp(0.0, 1.0);
                lit += edge * (-(v - crest).max(0.0) * 7.0).exp() * (0.95 - 0.12 * i);
                white += edge * (1.0 - under / 3.0).clamp(0.0, 1.0) * 0.55;
            }
            out.push(std::array::from_fn(|c| ground[c] + (light[c] - ground[c]) * lit.min(1.0) + white));
        }
    }
    out
}

/// Its two blurs with the brightness of glass, one over the other.
fn copies(sharp: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let [w, h] = [SIZE[0] / LESS, SIZE[1] / LESS];
    let mut small = vec![[0.0f32; 3]; w * h];
    for (i, out) in small.iter_mut().enumerate() {
        let (x, y) = (i % w * LESS, i / w * LESS);
        for at in (0..LESS * LESS).map(|k| (y + k / LESS) * SIZE[0] + x + k % LESS) {
            (0..3).for_each(|c| out[c] += sharp[at][c] / (LESS * LESS) as f32);
        }
    }
    let m = glass::material();
    let mut out = Vec::with_capacity(2 * w * h);
    for sigma in [BLURS[0] * m.blur / Material::PANEL.blur, BLURS[1]] {
        let across = blurred(&small, w, h, sigma, true);
        out.extend(blurred(&across, w, h, sigma, false).into_iter().map(|c| m.toned(c)));
    }
    out
}

fn blurred(of: &[[f32; 3]], w: usize, h: usize, sigma: f32, across: bool) -> Vec<[f32; 3]> {
    let reach = (sigma * 2.5).ceil() as i32;
    let weights: Vec<f32> = (-reach..=reach).map(|d| (-(d * d) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let all: f32 = weights.iter().sum();
    (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            let mut sum = [0.0f32; 3];
            for (d, weight) in (-reach..=reach).zip(&weights) {
                let (x, y) = if across { ((x + d).clamp(0, w as i32 - 1), y) } else { (x, (y + d).clamp(0, h as i32 - 1)) };
                let c = of[y as usize * w + x as usize];
                (0..3).for_each(|k| sum[k] += c[k] * weight / all);
            }
            sum
        })
        .collect()
}
