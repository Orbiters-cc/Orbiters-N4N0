//! What a frame of the mark's animations is drawn on: a small transparent picture as large as the mark and the room round it,
//! in the mark's own units, with what a canvas has that they need (even-odd fills, a pen kept inside the mark, a soft light, an
//! eraser). Its pixels lie on those of the mark at rest ([`super::rasterize`]), so an animation ends on it without a step.

use super::{mark_path, VIEW};
use egui::{Color32, ColorImage};
use tiny_skia::{BlendMode, Color, FillRule, GradientStop, LineJoin, LinearGradient, Mask, Paint, Path, PathBuilder, Pixmap, Point, Rect, Shader, SpreadMode, Stroke, Transform};

/// A point in the mark's units.
pub(super) type P = [f32; 2];

pub(super) struct Sheet {
    pub map: Pixmap,
    /// The mark's own size in pixels, and how many of them lie at its left and over it.
    mark: [u32; 2],
    margin: [u32; 2],
    to: Transform,
    /// Pixels in a unit.
    px: f32,
    /// The mark's shape, once a pen was drawn with.
    shape: Option<Mask>,
}

fn path(outlines: &[Vec<P>]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for o in outlines.iter().filter(|o| o.len() > 2) {
        pb.move_to(o[0][0], o[0][1]);
        for p in &o[1..] {
            pb.line_to(p[0], p[1]);
        }
        pb.close();
    }
    pb.finish()
}

fn color(c: Color32, alpha: f32) -> Color {
    Color::from_rgba8(c.r(), c.g(), c.b(), (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn paint(c: Color32, alpha: f32) -> Paint<'static> {
    Paint { shader: Shader::SolidColor(color(c, alpha)), anti_alias: true, ..Default::default() }
}

impl Sheet {
    /// For a mark of `mark` pixels with `reach` of its width free at its left, over it, at its right and under it.
    pub fn new(mark: [u32; 2], reach: [f32; 4]) -> Option<Self> {
        let [l, t, r, b] = reach.map(|v| (v * mark[0] as f32).ceil() as u32 + 1);
        let (sx, sy) = (mark[0] as f32 / VIEW.x, mark[1] as f32 / VIEW.y);
        let to = Transform::from_row(sx, 0.0, 0.0, sy, l as f32, t as f32);
        Some(Self { map: Pixmap::new(mark[0] + l + r, mark[1] + t + b)?, mark, margin: [l, t], to, px: sx, shape: None })
    }

    pub fn is_for(&self, mark: [u32; 2]) -> bool {
        self.mark == mark
    }

    /// Where the sheet lies when the mark fills `rect`.
    pub fn place(&self, rect: egui::Rect) -> egui::Rect {
        let one = rect.size() / egui::vec2(self.mark[0] as f32, self.mark[1] as f32);
        let min = rect.min - egui::vec2(self.margin[0] as f32, self.margin[1] as f32) * one;
        egui::Rect::from_min_size(min, egui::vec2(self.map.width() as f32, self.map.height() as f32) * one)
    }

    pub fn image(&self) -> ColorImage {
        ColorImage::from_rgba_premultiplied([self.map.width() as usize, self.map.height() as usize], self.map.data())
    }

    pub fn clear(&mut self) {
        self.map.fill(Color::TRANSPARENT);
    }

    /// Fills `outlines`, those inside another being holes.
    pub fn fill(&mut self, outlines: &[Vec<P>], c: Color32, alpha: f32) {
        if let Some(path) = path(outlines) {
            self.map.fill_path(&path, &paint(c, alpha), FillRule::EvenOdd, self.to, None);
        }
    }

    /// A side of a block: filled, and gone round with a line `seam` wide of its own colour so that no gap shows beside the next.
    pub fn side(&mut self, corners: [P; 4], c: Color32, seam: f32, alpha: f32) {
        if let Some(path) = path(&[corners.to_vec()]) {
            let paint = paint(c, alpha);
            self.map.fill_path(&path, &paint, FillRule::EvenOdd, self.to, None);
            self.map.stroke_path(&path, &paint, &Stroke { width: seam, miter_limit: 10.0, ..Default::default() }, self.to, None);
        }
    }

    /// A pen `width` wide along `line`, seen only inside the mark; between two colours, they go across the mark from corner to corner.
    pub fn pen(&mut self, line: &[P], width: f32, [from, to]: [Color32; 2], alpha: f32) {
        let mut pb = PathBuilder::new();
        pb.move_to(line[0][0], line[0][1]);
        for p in &line[1..] {
            pb.line_to(p[0], p[1]);
        }
        let Some(path) = pb.finish() else { return };
        let mut paint = paint(from, alpha);
        if from != to {
            let stops = vec![GradientStop::new(0.0, color(from, alpha)), GradientStop::new(1.0, color(to, alpha))];
            paint.shader = LinearGradient::new(Point::from_xy(0.0, 0.0), Point::from_xy(VIEW.x, VIEW.y), stops, SpreadMode::Pad, Transform::identity()).unwrap_or(paint.shader);
        }
        let (w, h, at) = (self.map.width(), self.map.height(), self.to);
        let shape = self.shape.get_or_insert_with(|| {
            let mut mask = Mask::new(w, h).expect("a mask as large as the sheet");
            mask.fill_path(mark_path(), FillRule::EvenOdd, true, at);
            mask
        });
        self.map.stroke_path(&path, &paint, &Stroke { width, miter_limit: 10.0, line_join: LineJoin::Miter, ..Default::default() }, at, Some(shape));
    }

    /// Takes away what is there between two corners.
    pub fn cut(&mut self, min: P, max: P) {
        if let Some(rect) = Rect::from_ltrb(min[0], min[1], max[0], max[1]) {
            let paint = Paint { blend_mode: BlendMode::Clear, anti_alias: true, ..Default::default() };
            self.map.fill_rect(rect, &paint, self.to, None);
        }
    }

    /// Everything on it, fainter.
    pub fn fade(&mut self, alpha: f32) {
        let by = (alpha.clamp(0.0, 1.0) * 256.0).round() as u32;
        for v in self.map.data_mut() {
            *v = ((u32::from(*v) * by + 128) >> 8) as u8;
        }
    }

    /// The light of `outlines` round them, reaching about `reach` units (a canvas' `shadowBlur`).
    pub fn glow(&mut self, outlines: &[Vec<P>], c: Color32, reach: f32, alpha: f32) {
        let sigma = reach * self.px * 0.5;
        let Some(path) = path(outlines).filter(|_| sigma > 0.2) else { return };
        let (w, h) = (self.map.width() as usize, self.map.height() as usize);
        // Only as much of the sheet as the light reaches.
        let Some(b) = path.bounds().transform(self.to) else { return };
        let room = sigma * 3.0 + 2.0;
        let (x0, y0) = ((b.left() - room).max(0.0) as usize, (b.top() - room).max(0.0) as usize);
        let (x1, y1) = (((b.right() + room).ceil().max(0.0) as usize).min(w), ((b.bottom() + room).ceil().max(0.0) as usize).min(h));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (cw, ch) = (x1 - x0, y1 - y0);
        let Some(mut mask) = Mask::new(cw as u32, ch as u32) else { return };
        mask.fill_path(&path, FillRule::EvenOdd, true, self.to.post_translate(-(x0 as f32), -(y0 as f32)));
        let mut light: Vec<f32> = mask.data().iter().map(|v| f32::from(*v)).collect();
        for r in boxes(sigma) {
            across(&mut light, cw, r);
            down(&mut light, cw, r);
        }
        let c = [c.r(), c.g(), c.b(), 255].map(|v| f32::from(v) / 255.0);
        let data = self.map.data_mut();
        for (y, row) in light.chunks_exact(cw).enumerate() {
            let at = ((y0 + y) * w + x0) * 4;
            for (d, l) in data[at..at + cw * 4].chunks_exact_mut(4).zip(row) {
                let a = l * alpha.min(1.0);
                for (v, c) in d.iter_mut().zip(c) {
                    *v = (a * c + f32::from(*v) * (1.0 - a / 255.0) + 0.5) as u8;
                }
            }
        }
    }
}

/// How far to each side three boxes in a row reach to blur as a bell of `sigma` does.
fn boxes(sigma: f32) -> [usize; 3] {
    let v = 12.0 * sigma * sigma;
    let least = (((v / 3.0 + 1.0).sqrt() as usize).saturating_sub(1)) / 2;
    let w = (2 * least + 1) as f32;
    let small = ((3.0 * w * w + 12.0 * w + 9.0 - v) / (4.0 * w + 4.0)).round();
    std::array::from_fn(|i| least + usize::from(i as f32 >= small))
}

fn across(light: &mut [f32], w: usize, r: usize) {
    let mut before = vec![0.0; w];
    let part = 1.0 / (2 * r + 1) as f32;
    for row in light.chunks_exact_mut(w) {
        before.copy_from_slice(row);
        let mut sum: f32 = before[..r.min(w)].iter().sum();
        for x in 0..w {
            sum += before.get(x + r).copied().unwrap_or(0.0);
            row[x] = sum * part;
            sum -= if x >= r { before[x - r] } else { 0.0 };
        }
    }
}

fn down(light: &mut [f32], w: usize, r: usize) {
    let before = light.to_vec();
    let row = |y: usize| before.get(y * w..(y + 1) * w);
    let mut sum = vec![0.0; w];
    let add = |sum: &mut [f32], row: Option<&[f32]>, by: f32| {
        if let Some(row) = row {
            sum.iter_mut().zip(row).for_each(|(s, v)| *s += v * by);
        }
    };
    for y in 0..r {
        add(&mut sum, row(y), 1.0);
    }
    let part = 1.0 / (2 * r + 1) as f32;
    for (y, out) in light.chunks_exact_mut(w).enumerate() {
        add(&mut sum, row(y + r), 1.0);
        out.iter_mut().zip(&sum).for_each(|(o, s)| *o = s.max(0.0) * part);
        if y >= r {
            add(&mut sum, row(y - r), -1.0);
        }
    }
}
