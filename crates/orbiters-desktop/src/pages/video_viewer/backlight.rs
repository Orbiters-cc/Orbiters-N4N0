//! The light behind the video: the frame on screen, made very small, blurred past its edges and its colours strengthened, drawn under it
//! large. It is taken from the frame already decoded for the picture (nothing is decoded for it), on the processor, some thousand pixels at
//! a time; the graphics card draws one more small picture and does no pass of its own. From one frame to the next it eases, so a cut or a
//! flash in the video never flashes the window; once a paused video's light has come to its last frame, nothing runs.

use egui::{pos2, vec2, Color32, ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions};
use orbiters_video::player::DecodedFrame;
use std::time::Duration;

/// Cells along the frame's longer side.
const CELLS: usize = 32;
/// Cells around the frame that its light reaches.
const REACH: usize = 6;
/// The blur (cells): the light falls to nothing within [`REACH`].
const SIGMA: f32 = 2.1;
/// How much stronger its colours are than the video's.
const SATURATION: f32 = 1.5;
const STRENGTH: f32 = 1.25;
/// How fast it follows the video (seconds to two thirds of the way), and how often it is made again.
const FOLLOW: f64 = 0.14;
const EVERY: f64 = 1.0 / 30.0;

type Cell = [f32; 3];

#[derive(Default)]
pub struct Backlight {
    size: (usize, usize),
    goal: Vec<Cell>,
    shown: Vec<Cell>,
    texture: Option<TextureHandle>,
    last: Option<f64>,
    settled: bool,
    /// The frame it follows.
    serial: Option<u64>,
}

impl Backlight {
    /// The frame on screen now is `frame`.
    pub fn follow(&mut self, frame: &DecodedFrame) {
        if self.serial.replace(frame.serial) == Some(frame.serial) {
            return;
        }
        let size = cells(frame.width, frame.height);
        small(frame, size, &mut self.goal);
        if self.size != size || self.shown.len() != self.goal.len() {
            self.size = size;
            self.shown.clone_from(&self.goal);
            self.last = None;
        }
        self.settled = false;
    }

    /// Gives back what it holds (switched off, no picture).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Eases towards the frame on screen; asks for another frame of the window only while it still moves.
    pub fn advance(&mut self, ctx: &Context) {
        if self.settled || self.goal.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let since = self.last.map_or(EVERY, |t| now - t);
        if since < EVERY {
            ctx.request_repaint_after(Duration::from_secs_f64(EVERY - since));
            return;
        }
        let k = (1.0 - (-since / FOLLOW).exp()) as f32;
        let mut far = 0.0f32;
        for (s, g) in self.shown.iter_mut().zip(&self.goal) {
            for c in 0..3 {
                s[c] += (g[c] - s[c]) * k;
                far = far.max((g[c] - s[c]).abs());
            }
        }
        self.last = Some(now);
        if far < 1.0 {
            self.shown.clone_from(&self.goal);
            self.settled = true;
            self.last = None;
        } else {
            ctx.request_repaint_after(Duration::from_secs_f64(EVERY));
        }
        let image = light(&self.shown, self.size);
        match self.texture.as_mut() {
            Some(t) => t.set(image, TextureOptions::LINEAR),
            None => self.texture = Some(ctx.load_texture("video-viewer-backlight", image, TextureOptions::LINEAR)),
        }
    }

    /// Draws it around `picture`, within the convex outline `inside` (the window's).
    pub fn paint(&self, painter: &Painter, picture: Rect, inside: &[Pos2], alpha: f32) {
        let Some(t) = &self.texture else { return };
        let cell = picture.size() / vec2(self.size.0.max(1) as f32, self.size.1.max(1) as f32);
        let whole = picture.expand2(cell * REACH as f32);
        // (What lies outside the texture is its border, which is clear.)
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        orbiters_ui::paint::texture_in(painter, inside, whole, t.id(), uv, Color32::WHITE.gamma_multiply(alpha.clamp(0.0, 1.0)));
    }
}

fn cells(w: u32, h: u32) -> (usize, usize) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let k = CELLS as f32 / w.max(h);
    (((w * k).round() as usize).max(3), ((h * k).round() as usize).max(3))
}

/// Each cell's mean colour, of a few of its pixels.
fn small(frame: &DecodedFrame, (cw, ch): (usize, usize), out: &mut Vec<Cell>) {
    const EACH: usize = 3;
    let (w, h) = (frame.width as usize, frame.height as usize);
    out.clear();
    for y in 0..ch {
        for x in 0..cw {
            let mut sum = [0u32; 3];
            for j in 0..EACH {
                let py = ((y * EACH + j) * 2 + 1) * h / (2 * EACH * ch);
                for i in 0..EACH {
                    let px = ((x * EACH + i) * 2 + 1) * w / (2 * EACH * cw);
                    if let Some(p) = frame.rgba.get((py * w + px) * 4..(py * w + px) * 4 + 3) {
                        for c in 0..3 {
                            sum[c] += p[c] as u32;
                        }
                    }
                }
            }
            out.push(sum.map(|s| s as f32 / (EACH * EACH) as f32));
        }
    }
}

/// The picture of the light: `cells` blurred past the frame's edges. A bright place gives light, a dark one none: it is clear there, never
/// a shadow. Its outermost pixels are clear.
fn light(cells: &[Cell], (cw, ch): (usize, usize)) -> ColorImage {
    let (w, h) = (cw + 2 * REACH, ch + 2 * REACH);
    let weights: Vec<f32> = (0..=REACH).map(|d| (-((d * d) as f32) / (2.0 * SIGMA * SIGMA)).exp()).collect();
    let total: f32 = weights[0] + 2.0 * weights[1..].iter().sum::<f32>();
    // Across, then down.
    let mut across = vec![[0.0f32; 3]; w * ch];
    for y in 0..ch {
        for x in 0..w {
            let into = &mut across[y * w + x];
            for sx in x.saturating_sub(2 * REACH)..=x.min(cw - 1) {
                let k = weights[(sx + REACH).abs_diff(x)] / total;
                let from = cells[y * cw + sx];
                for c in 0..3 {
                    into[c] += from[c] * k;
                }
            }
        }
    }
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0.0f32; 3];
            for sy in y.saturating_sub(2 * REACH)..=y.min(ch - 1) {
                let k = weights[(sy + REACH).abs_diff(y)] / total;
                let from = across[sy * w + x];
                for c in 0..3 {
                    sum[c] += from[c] * k;
                }
            }
            let edge = x == 0 || y == 0 || x == w - 1 || y == h - 1;
            pixels.push(if edge { Color32::TRANSPARENT } else { glow(sum) });
        }
    }
    ColorImage::new([w, h], pixels)
}

fn glow(c: Cell) -> Color32 {
    let grey = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    let c = c.map(|v| ((grey + (v - grey) * SATURATION) * STRENGTH).clamp(0.0, 255.0));
    let most = c[0].max(c[1]).max(c[2]);
    Color32::from_rgba_premultiplied(c[0] as u8, c[1] as u8, c[2] as u8, (most * 0.9) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn frame(w: u32, h: u32, at: impl Fn(u32, u32) -> [u8; 3]) -> DecodedFrame {
        let rgba = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| { let [r, g, b] = at(x, y); [r, g, b, 255] }).collect();
        DecodedFrame { serial: SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed), seek: 0, pts_s: 0.0, width: w, height: h, rgba }
    }

    /// Beside each edge it has the colour the video has there, a black video gives none, and it is clear where it ends.
    #[test]
    fn the_light_is_the_videos_own_at_each_edge() {
        for (w, h) in [(320, 180), (90, 160), (400, 60)] {
            let mut b = Backlight::default();
            b.follow(&frame(w, h, |x, _| if x < w / 2 { [230, 30, 20] } else { [20, 40, 230] }));
            let (cw, ch) = b.size;
            let image = light(&b.goal, b.size);
            let at = |x: usize, y: usize| image.pixels[y * image.size[0] + x];
            let (left, right) = (at(REACH - 2, REACH + ch / 2), at(REACH + cw + 1, REACH + ch / 2));
            assert!(left.r() > 40 && left.r() > 3 * left.b(), "{w}x{h}: {left:?}");
            assert!(right.b() > 40 && right.b() > 3 * right.r(), "{w}x{h}: {right:?}");
            assert_eq!(at(0, REACH + ch / 2), Color32::TRANSPARENT);
            b.follow(&frame(w, h, |_, _| [0, 0, 0]));
            assert!(light(&b.goal, b.size).pixels.iter().all(|p| *p == Color32::TRANSPARENT), "{w}x{h}: a black video");
        }
    }

    /// Paused, it comes to the last frame and then asks for nothing more. Its cost is printed (`--nocapture`).
    #[test]
    fn a_paused_videos_light_comes_to_rest() {
        let ctx = Context::default();
        let mut b = Backlight::default();
        b.follow(&frame(320, 180, |_, _| [10, 10, 10]));
        b.advance(&ctx);
        let next = frame(1920, 1080, |x, y| [(x / 8) as u8, (y / 5) as u8, 90]);
        let from = std::time::Instant::now();
        for _ in 0..50 {
            b.serial = None;
            b.follow(&next);
        }
        let followed = from.elapsed() / 50;
        let from = std::time::Instant::now();
        for _ in 0..50 {
            std::hint::black_box(light(&b.goal, b.size));
        }
        println!("backlight of 1920x1080: {followed:?} to make small, {:?} to blur", from.elapsed() / 50);
        let mut asked = 0;
        for i in 1..120 {
            let input = egui::RawInput { time: Some(i as f64 / 30.0), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| b.advance(ui.ctx()));
            out.textures_delta.clear();
            if !b.settled {
                asked = i;
            }
        }
        assert!(b.settled && b.shown == b.goal && (2..60).contains(&asked), "still moving at {asked}");
    }
}
