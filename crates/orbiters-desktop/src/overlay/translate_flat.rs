//! A picture translated flat (batch 1205): VRChat's camera's own picture (its Spout stream) and the held translation screen's (the part of
//! the eye behind it, warped flat). Read the desktop's way ([`crate::overlay::orbit::desk_translate`]): the picture is both eyes of a view
//! looking along −Z, its lines followed with places snapped; then each translation is laid where its line is in the picture, never over
//! another one ([`lay_out`]: Enzo's hand-held frame had "stray words overlapping each other"), and drawn into the picture ([`compose`]).
//!
//! Nothing here talks to SteamVR: the reading thread reads and composes, the overlay's turn only shows what was composed.

use egui::{pos2, vec2, Rect};
use orbiters_translate::core::{Quad, Scene};
use orbiters_translate::geometry::EyeView;
use orbiters_translate::ocr::Rgba;
use orbiters_translate::paint::Painted;
use orbiters_translate::pipeline::Look;
use orbiters_translate::place::{Pair, Placed};
use orbiters_translate::view_track::{Lens, Pose, FOV_DEFAULT_DEG};
use std::sync::Arc;

/// A part this large or larger is read again about its middle at its own scale, every other look (as the desktop does).
const ZOOM_FROM: u32 = 1500;
const ZOOM_SIDE: u32 = 960;
/// The room left between two translations moved apart, picture pixels.
const GAP_PX: f32 = 3.0;

/// The view a picture of `size` pixels is read through when nothing says where the view looks: an eye at the origin looking along -Z, VRChat's default field
/// of view (degrees from top to bottom: one picture tells no distance, so it only sets how large letters are in degrees, which the reader's rules measure).
pub(crate) fn view(size: [u32; 2]) -> EyeView {
    Lens::new(size, FOV_DEFAULT_DEG).view(Pose::default())
}

/// Where a translation's quad lies in the picture it was read in, pixels of that picture: the box round its corners seen through [`view`]. `None` when it is
/// not in front.
pub(crate) fn screen_rect(quad: &Quad, size: [u32; 2]) -> Option<Rect> {
    let v = view(size);
    let corners = Placed { pose: quad.pose, width: quad.width, height: quad.height, measured: false, distance: 0.0 }.corners();
    let points: Option<Vec<[f32; 2]>> = corners.iter().map(|c| v.project(*c)).collect();
    let points = points?;
    let (mut min, mut max) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
    for p in points {
        min = min.min(pos2(p[0], p[1]));
        max = max.max(pos2(p[0], p[1]));
    }
    let r = Rect::from_min_max(min, max);
    (r.is_finite() && r.width() >= 2.0 && r.height() >= 2.0).then_some(r)
}

/// A translation where it goes in the picture (its pixels), and its painting.
#[derive(Clone, Debug)]
pub(crate) struct Label {
    pub track: u64,
    pub rect: Rect,
    pub picture: Arc<Painted>,
}

/// The view a picture of `size` pixels is read through when nothing says where the view looks: an eye at the origin looking along -Z, VRChat's default field
/// of view (degrees from top to bottom: one picture tells no distance, so it only sets how large letters are in degrees, which the reader's rules measure).
pub(crate) fn view(size: [u32; 2]) -> EyeView {
    Lens::new(size, FOV_DEFAULT_DEG).view(Pose::default())
}

/// Where a translation's quad lies in the picture it was read in, pixels of that picture: the box round its corners seen through [`view`]. `None` when it is
/// not in front.
pub(crate) fn screen_rect(quad: &Quad, size: [u32; 2]) -> Option<Rect> {
    let v = view(size);
    let corners = Placed { pose: quad.pose, width: quad.width, height: quad.height, measured: false, distance: 0.0 }.corners();
    let points: Option<Vec<[f32; 2]>> = corners.iter().map(|c| v.project(*c)).collect();
    let points = points?;
    let (mut min, mut max) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
    for p in points {
        min = min.min(pos2(p[0], p[1]));
        max = max.max(pos2(p[0], p[1]));
    }
    let r = Rect::from_min_max(min, max);
    (r.is_finite() && r.width() >= 2.0 && r.height() >= 2.0).then_some(r)
}

/// What a look at a flat picture reads: all of it, and every other look its middle at its own scale too.
pub(crate) fn look<'a>(rgba: &'a [u8], size: [u32; 2], zoom_now: bool) -> Look<'a> {
    let v = view(size);
    let picture = Rgba { width: size[0], height: size[1], pixels: rgba };
    let area = [0, 0, size[0], size[1]];
    let zoom = (zoom_now && size[0] > ZOOM_FROM).then(|| {
        let side = ZOOM_SIDE.min(size[0]).min(size[1]);
        [size[0] / 2 - side / 2, size[1] / 2 - side / 2, side, side]
    });
    Look { pair: Pair { pictures: [picture, picture], from: [[0, 0]; 2], views: [v, v] }, area, shown: &[], zoom }
}

/// The scene's translations where they lie in the picture of `size` it was read in, laid out ([`lay_out`]).
pub(crate) fn labels(scene: &Scene, size: [u32; 2]) -> Vec<Label> {
    let found = scene.quads.iter().filter_map(|q| Some(Label { track: q.track, rect: screen_rect(q, size)?, picture: q.picture.clone() })).collect();
    lay_out(found, Rect::from_min_size(pos2(0.0, 0.0), vec2(size[0] as f32, size[1] as f32)))
}

/// Each translation inside `bounds` and over no other: in reading order (top to bottom, then left to right), one that would cover one laid
/// before is moved just below it, else just above, and left out when neither has room. A translation alone keeps its line's place.
pub(crate) fn lay_out(mut labels: Vec<Label>, bounds: Rect) -> Vec<Label> {
    labels.sort_by(|a, b| a.rect.top().total_cmp(&b.rect.top()).then(a.rect.left().total_cmp(&b.rect.left())));
    let mut laid: Vec<Label> = Vec::with_capacity(labels.len());
    for mut label in labels {
        let Some(rect) = inside(label.rect, bounds) else { continue };
        let free = |r: Rect, laid: &[Label]| laid.iter().all(|l| !overlaps(l.rect, r));
        let placed = if free(rect, &laid) {
            Some(rect)
        } else {
            // Below whatever it covers, as many times as that covers another; then above.
            let mut down = rect;
            let mut tries = 0;
            while !free(down, &laid) && tries < 8 {
                let bottom = laid.iter().filter(|l| overlaps(l.rect, down)).map(|l| l.rect.bottom()).fold(down.top(), f32::max);
                down = down.translate(vec2(0.0, bottom + GAP_PX - down.top()));
                tries += 1;
            }
            let down = Some(down).filter(|r| r.bottom() <= bounds.bottom() && free(*r, &laid));
            down.or_else(|| {
                let mut up = rect;
                let mut tries = 0;
                while !free(up, &laid) && tries < 8 {
                    let top = laid.iter().filter(|l| overlaps(l.rect, up)).map(|l| l.rect.top()).fold(up.bottom(), f32::min);
                    up = up.translate(vec2(0.0, top - GAP_PX - up.bottom()));
                    tries += 1;
                }
                Some(up).filter(|r| r.top() >= bounds.top() && free(*r, &laid))
            })
        };
        if let Some(rect) = placed {
            label.rect = rect;
            laid.push(label);
        }
    }
    laid
}

/// `r` moved inside `bounds` (none when larger than they are).
fn inside(r: Rect, bounds: Rect) -> Option<Rect> {
    if r.width() > bounds.width() + 0.5 || r.height() > bounds.height() + 0.5 || !r.is_finite() {
        return None;
    }
    let dx = (bounds.left() - r.left()).max(0.0) + (bounds.right() - r.right()).min(0.0);
    let dy = (bounds.top() - r.top()).max(0.0) + (bounds.bottom() - r.bottom()).min(0.0);
    Some(r.translate(vec2(dx, dy)))
}

/// Two translations cover each other (touching edges do not).
fn overlaps(a: Rect, b: Rect) -> bool {
    let i = a.intersect(b);
    i.width() > 0.5 && i.height() > 0.5
}

/// The picture shown: `base` (straight RGBA of `size`, none: clear) scaled to `out`, each label drawn over it where it lies. Straight alpha.
pub(crate) fn compose(base: Option<&[u8]>, size: [u32; 2], labels: &[Label], out: [u32; 2]) -> Vec<u8> {
    let (ow, oh) = (out[0].max(1), out[1].max(1));
    let mut rgba = match base {
        Some(b) if size == out => b.to_vec(),
        Some(b) => scaled(b, size, [ow, oh]),
        None => vec![0u8; (ow * oh * 4) as usize],
    };
    let (sx, sy) = (ow as f32 / size[0].max(1) as f32, oh as f32 / size[1].max(1) as f32);
    for label in labels {
        let r = Rect::from_min_max(pos2(label.rect.left() * sx, label.rect.top() * sy), pos2(label.rect.right() * sx, label.rect.bottom() * sy));
        draw(&mut rgba, [ow, oh], &label.picture, r);
    }
    rgba
}

/// `picture` (straight alpha) scaled into `r` of `canvas` (straight alpha), over what is there.
fn draw(canvas: &mut [u8], size: [u32; 2], picture: &Painted, r: Rect) {
    if picture.width == 0 || picture.height == 0 || picture.rgba.len() < (picture.width * picture.height * 4) as usize || r.width() < 1.0 || r.height() < 1.0 {
        return;
    }
    let (x0, y0) = (r.left().floor().max(0.0) as u32, r.top().floor().max(0.0) as u32);
    let (x1, y1) = ((r.right().ceil() as u32).min(size[0]), (r.bottom().ceil() as u32).min(size[1]));
    for y in y0..y1 {
        let v = ((y as f32 + 0.5 - r.top()) / r.height()).clamp(0.0, 1.0);
        for x in x0..x1 {
            let u = ((x as f32 + 0.5 - r.left()) / r.width()).clamp(0.0, 1.0);
            let src = sample(&picture.rgba, picture.width, picture.height, u * picture.width as f32 - 0.5, v * picture.height as f32 - 0.5);
            let a = src[3] / 255.0;
            if a <= 0.0 {
                continue;
            }
            let i = ((y * size[0] + x) * 4) as usize;
            let da = canvas[i + 3] as f32 / 255.0;
            let oa = a + da * (1.0 - a);
            for k in 0..3 {
                let c = (src[k] * a + canvas[i + k] as f32 * da * (1.0 - a)) / oa.max(1e-6);
                canvas[i + k] = c.round().clamp(0.0, 255.0) as u8;
            }
            canvas[i + 3] = (oa * 255.0).round() as u8;
        }
    }
}

/// A bilinear sample of straight RGBA at (`x`, `y`) pixels (pixel middles at .0), its colour weighed by its alpha (clear pixels do not
/// darken the edges).
fn sample(rgba: &[u8], w: u32, h: u32, x: f32, y: f32) -> [f32; 4] {
    let (x, y) = (x.clamp(0.0, (w - 1) as f32), y.clamp(0.0, (h - 1) as f32));
    let (xa, ya) = (x.floor() as u32, y.floor() as u32);
    let (xb, yb) = ((xa + 1).min(w - 1), (ya + 1).min(h - 1));
    let (tx, ty) = (x - xa as f32, y - ya as f32);
    let px = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i] as f32, rgba[i + 1] as f32, rgba[i + 2] as f32, rgba[i + 3] as f32]
    };
    let weights = [(px(xa, ya), (1.0 - tx) * (1.0 - ty)), (px(xb, ya), tx * (1.0 - ty)), (px(xa, yb), (1.0 - tx) * ty), (px(xb, yb), tx * ty)];
    let alpha: f32 = weights.iter().map(|(p, k)| p[3] * k).sum();
    let mut out = [0.0, 0.0, 0.0, alpha];
    if alpha > 0.0 {
        for c in 0..3 {
            out[c] = weights.iter().map(|(p, k)| p[c] * p[3] * k).sum::<f32>() / alpha;
        }
    }
    out
}

/// Straight RGBA of `size` scaled to `to` (bilinear).
pub(crate) fn scaled(rgba: &[u8], size: [u32; 2], to: [u32; 2]) -> Vec<u8> {
    let (w, h) = (size[0].max(1), size[1].max(1));
    let mut out = vec![0u8; (to[0] * to[1] * 4) as usize];
    if rgba.len() < (w * h * 4) as usize {
        return out;
    }
    let (sx, sy) = (w as f32 / to[0].max(1) as f32, h as f32 / to[1].max(1) as f32);
    for y in 0..to[1] {
        for x in 0..to[0] {
            let p = sample(rgba, w, h, (x as f32 + 0.5) * sx - 0.5, (y as f32 + 0.5) * sy - 0.5);
            let i = ((y * to[0] + x) * 4) as usize;
            for k in 0..4 {
                out[i + k] = p[k].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// A frame's rows (`stride` bytes each, BGRA when `bgra`) as tight RGBA, opaque.
pub(crate) fn rgba_of(data: &[u8], stride: usize, size: [u32; 2], bgra: bool) -> Vec<u8> {
    let (w, h) = (size[0] as usize, size[1] as usize);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let Some(row) = data.get(y * stride..y * stride + w * 4) else { break };
        let to = &mut out[y * w * 4..(y + 1) * w * 4];
        for (d, s) in to.chunks_exact_mut(4).zip(row.chunks_exact(4)) {
            if bgra {
                d.copy_from_slice(&[s[2], s[1], s[0], 255]);
            } else {
                d.copy_from_slice(&[s[0], s[1], s[2], 255]);
            }
        }
    }
    out
}

/// The square-to-quad homography: (s, t) from 0 to 1 over a picture (s right, t down) to where that lies in another, its corners at `quad`
/// (top left, top right, bottom right, bottom left).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Homography([f32; 8]);

impl Homography {
    pub(crate) fn to_quad(quad: [[f32; 2]; 4]) -> Option<Self> {
        let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = quad;
        let (dx1, dx2, dx3) = (x1 - x2, x3 - x2, x0 - x1 + x2 - x3);
        let (dy1, dy2, dy3) = (y1 - y2, y3 - y2, y0 - y1 + y2 - y3);
        let det = dx1 * dy2 - dx2 * dy1;
        if det.abs() < 1e-9 || !det.is_finite() {
            return None;
        }
        let g = (dx3 * dy2 - dx2 * dy3) / det;
        let h = (dx1 * dy3 - dx3 * dy1) / det;
        Some(Self([x1 - x0 + g * x1, x3 - x0 + h * x3, x0, y1 - y0 + g * y1, y3 - y0 + h * y3, y0, g, h]))
    }

    pub(crate) fn apply(&self, s: f32, t: f32) -> [f32; 2] {
        let [a, b, c, d, e, f, g, h] = self.0;
        let z = g * s + h * t + 1.0;
        [(a * s + b * t + c) / z, (d * s + e * t + f) / z]
    }
}

/// The part of an eye's picture inside `quad` (whole-eye pixels: its corners, top left first, clockwise as seen) drawn flat into `out`
/// pixels, perspective undone. `eye` is that eye's part read (`width` x `height` RGBA from `from` in the whole eye). `tint`: the screen's own
/// darkening over the eye while it was read (0 to 1), taken back out.
pub(crate) fn warp(eye: &[u8], width: u32, height: u32, from: [u32; 2], quad: [[f32; 2]; 4], out: [u32; 2], tint: f32) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || eye.len() < (width * height * 4) as usize {
        return None;
    }
    let h = Homography::to_quad(quad)?;
    let gain = 1.0 / (1.0 - tint.clamp(0.0, 0.9));
    let mut rgba = vec![0u8; (out[0] * out[1] * 4) as usize];
    for y in 0..out[1] {
        let t = (y as f32 + 0.5) / out[1] as f32;
        for x in 0..out[0] {
            let s = (x as f32 + 0.5) / out[0] as f32;
            let [ex, ey] = h.apply(s, t);
            let p = sample(eye, width, height, ex - from[0] as f32 - 0.5, ey - from[1] as f32 - 0.5);
            let i = ((y * out[0] + x) * 4) as usize;
            for k in 0..3 {
                rgba[i + k] = (p[k] * gain).round().clamp(0.0, 255.0) as u8;
            }
            rgba[i + 3] = 255;
        }
    }
    Some(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(colour: [u8; 4], w: u32, h: u32) -> Arc<Painted> {
        Arc::new(Painted { font_descent_px: 0., top_extra_px: 0, leading_px: 0, width: w, height: h, rgba: colour.iter().copied().cycle().take((w * h * 4) as usize).collect(), quad_width: 0.1, quad_height: 0.02 })
    }

    fn label(track: u64, x: f32, y: f32, w: f32, h: f32) -> Label {
        Label { track, rect: Rect::from_min_size(pos2(x, y), vec2(w, h)), picture: painted([255, 0, 0, 255], 4, 2) }
    }

    /// Batch 1205, Enzo's pictures of the hand-held frame: translations drawn over each other. Laid out, none covers another, all stay in the
    /// picture, and one alone keeps its place.
    #[test]
    fn translations_never_cover_each_other() {
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        let laid = lay_out(vec![label(1, 50.0, 100.0, 200.0, 40.0), label(2, 80.0, 110.0, 220.0, 40.0), label(3, 60.0, 120.0, 100.0, 30.0), label(4, 300.0, 10.0, 80.0, 20.0)], bounds);
        assert_eq!(laid.len(), 4, "room for all four");
        for (i, a) in laid.iter().enumerate() {
            assert!(bounds.contains_rect(a.rect), "{:?} inside", a.rect);
            for b in &laid[i + 1..] {
                assert!(!overlaps(a.rect, b.rect), "{:?} and {:?}", a.rect, b.rect);
            }
        }
        let alone = laid.iter().find(|l| l.track == 4).unwrap();
        assert_eq!(alone.rect, Rect::from_min_size(pos2(300.0, 10.0), vec2(80.0, 20.0)), "nothing near it: where its line is");
        let first = laid.iter().find(|l| l.track == 1).unwrap();
        assert_eq!(first.rect.top(), 100.0, "the first in reading order keeps its place");
    }

    #[test]
    fn one_with_no_room_is_left_out_and_one_past_the_edge_comes_in() {
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 60.0));
        let laid = lay_out(vec![label(1, 0.0, 0.0, 200.0, 30.0), label(2, 0.0, 30.0, 200.0, 30.0), label(3, 10.0, 10.0, 150.0, 30.0)], bounds);
        assert_eq!(laid.iter().map(|l| l.track).collect::<Vec<_>>(), vec![1, 2], "the third had no room left");
        let laid = lay_out(vec![label(5, 180.0, 50.0, 60.0, 20.0)], bounds);
        assert_eq!(laid[0].rect, Rect::from_min_size(pos2(140.0, 40.0), vec2(60.0, 20.0)));
    }

    #[test]
    fn a_label_is_drawn_where_it_lies_over_the_picture() {
        let base = vec![10u8, 20, 30, 255].repeat(100 * 50);
        let out = compose(Some(&base), [100, 50], &[label(1, 20.0, 10.0, 40.0, 20.0)], [200, 100]);
        let at = |x: u32, y: u32| &out[((y * 200 + x) * 4) as usize..((y * 200 + x) * 4 + 4) as usize];
        assert_eq!(at(80, 40), &[255, 0, 0, 255], "inside the label (scaled twice)");
        assert_eq!(at(10, 10), &[10, 20, 30, 255], "the picture elsewhere");
        let clear = compose(None, [100, 50], &[label(1, 20.0, 10.0, 40.0, 20.0)], [100, 50]);
        assert_eq!(clear[((5 * 100 + 5) * 4 + 3) as usize], 0, "clear around a label on VRChat's camera");
        assert_eq!(&clear[((20 * 100 + 40) * 4) as usize..((20 * 100 + 40) * 4 + 4) as usize], &[255, 0, 0, 255]);
    }

    /// The screen's picture: what lies inside its corners in the eye, flat, the screen's tint taken back out.
    #[test]
    fn the_part_behind_the_screen_comes_out_flat() {
        // An eye's part of 40 x 20 from (100, 200): left half dark grey, right half light grey, darkened 20 % by the screen.
        let (w, h) = (40u32, 20u32);
        let mut eye = Vec::new();
        for _y in 0..h {
            for x in 0..w {
                let v = if x < w / 2 { 80u8 } else { 160 };
                eye.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let quad = [[100.0, 200.0], [140.0, 200.0], [140.0, 220.0], [100.0, 220.0]];
        let out = warp(&eye, w, h, [100, 200], quad, [80, 40], 0.2).unwrap();
        let at = |x: u32, y: u32| out[((y * 80 + x) * 4) as usize];
        assert_eq!(at(10, 20), 100, "80 / 0.8");
        assert_eq!(at(70, 20), 200, "160 / 0.8");
        // Seen at a slant (the right edge farther: shorter), the middle of the screen is not the middle of its outline in the eye.
        let slant = Homography::to_quad([[0.0, 0.0], [100.0, 20.0], [100.0, 80.0], [0.0, 100.0]]).unwrap();
        let mid = slant.apply(0.5, 0.5);
        assert!(mid[0] > 50.0 && (mid[1] - 50.0).abs() < 0.01, "{mid:?}");
        assert_eq!(slant.apply(1.0, 1.0).map(|v| v.round()), [100.0, 80.0]);
    }

    #[test]
    fn a_spout_frame_becomes_tight_rgba() {
        let bgra = [1u8, 2, 3, 9, 4, 5, 6, 9, 0, 0, 7, 8, 9, 9, 0, 0];
        assert_eq!(rgba_of(&bgra, 8, [2, 2], true), vec![3, 2, 1, 255, 6, 5, 4, 255, 7, 0, 0, 255, 0, 9, 9, 255]);
    }
}
