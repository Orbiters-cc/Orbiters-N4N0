//! The N4N0 mark: N, 4, N and 0 in a square of four glyphs cut from blocks (straight lines only), rasterised with
//! tiny-skia at the exact pixel size so it stays crisp; and the app's icon (`assets/app-icon.svg`, the glyph in a lime-to-mint
//! gradient on a clear ground, since batch 1213), which `examples/n4n0_icon.rs` writes out as the app's PNGs, ICO and ICNS.

use crate::anim::{self, ease};
use crate::theme;
use egui::{pos2, vec2, Color32, ColorImage, Context, Id, Painter, Rect, TextureHandle, TextureOptions, Vec2};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

/// The mark's glyphs as closed outlines in its view box; holes are outlines inside another (filled even-odd).
const SHAPES: &[&[(f32, f32)]] = &[
    // 0, bottom right: a block with two slanted slots.
    &[(513.0, 455.5), (939.5, 455.5), (939.5, 821.5), (513.0, 821.5)],
    &[(857.0, 528.231), (597.0, 528.231), (597.0, 635.45), (857.0, 569.054)],
    &[(597.0, 742.669), (857.0, 742.669), (857.0, 655.862), (597.0, 717.331)],
    // N, bottom left, and its corner.
    &[(0.5, 821.5), (0.5, 455.5), (192.0, 455.5), (407.0, 761.0), (407.0, 821.5), (338.0, 821.5), (161.5, 559.5), (82.5, 559.5), (82.5, 821.5)],
    &[(407.0, 455.5), (407.0, 616.5), (302.5, 455.5)],
    // N, top left, and its corner.
    &[(0.5, 366.5), (0.5, 0.5), (192.0, 0.5), (407.0, 306.0), (407.0, 366.5), (338.0, 366.5), (161.5, 104.5), (82.5, 104.5), (82.5, 366.5)],
    &[(407.0, 0.5), (407.0, 161.5), (302.5, 0.5)],
    // 4, top right, and its counter.
    &[
        (513.0, 366.5),
        (513.0, 138.0),
        (615.5, 0.5),
        (832.0, 0.5),
        (832.0, 245.5),
        (939.5, 245.5),
        (939.5, 326.5),
        (832.0, 326.5),
        (832.0, 366.5),
        (751.5, 366.5),
        (751.5, 326.5),
        (597.0, 326.5),
        (597.0, 366.5),
    ],
    &[(597.0, 245.5), (751.5, 245.5), (751.5, 82.5), (657.5, 82.5), (597.0, 161.5)],
];

/// The mark's view box.
pub const VIEW: Vec2 = Vec2::new(940.0, 822.0);

/// Size of the mark for a given width (keeps its 940:822 aspect).
pub fn size_for_width(width: f32) -> Vec2 {
    vec2(width, width * VIEW.y / VIEW.x)
}

fn mark_path() -> &'static tiny_skia::Path {
    static PATH: std::sync::OnceLock<tiny_skia::Path> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let mut pb = PathBuilder::new();
        for shape in SHAPES {
            pb.move_to(shape[0].0, shape[0].1);
            for &(x, y) in &shape[1..] {
                pb.line_to(x, y);
            }
            pb.close();
        }
        pb.finish().expect("the N4N0 mark")
    })
}

/// Fills the mark into `pixmap` in `color`, its view box mapped by `transform`.
fn fill_mark(pixmap: &mut Pixmap, color: Color32, alpha: f32, transform: Transform) {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r(), color.g(), color.b(), (alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
    paint.anti_alias = true;
    pixmap.fill_path(mark_path(), &paint, FillRule::EvenOdd, transform, None);
}

/// The mark alone, `w` × `h` pixels, in `color`.
pub fn rasterize(w: u32, h: u32, color: Color32) -> ColorImage {
    let mut pixmap = Pixmap::new(w.max(1), h.max(1)).expect("pixmap");
    fill_mark(&mut pixmap, color, 1.0, Transform::from_scale(w as f32 / VIEW.x, h as f32 / VIEW.y));
    ColorImage::from_rgba_premultiplied([pixmap.width() as usize, pixmap.height() as usize], pixmap.data())
}

/// The textures by pixel size and colour, the most recently drawn first.
#[derive(Clone, Default)]
struct Cache(Vec<(([u32; 2], [u8; 4]), TextureHandle)>);

/// Sizes kept (the marks on screen at once, icons in their colours included); a size seen once is let go.
const KEEP: usize = 10;

/// Paints the mark into `rect` in `color`.
pub fn paint(painter: &Painter, rect: Rect, color: Color32) {
    draw(painter, rect, rect, color, Color32::WHITE);
}

/// How wide the mark is drawn for an icon of `size` (a Phosphor glyph's font size): the glyph's whole width, its cuts need it.
pub const ICON_WIDTH: f32 = 1.0;

/// Paints the mark as an icon of `size` (a Phosphor glyph's font size) centred on `center`, in `color` (its opacity
/// through the tint, one texture per colour), on whole pixels so its cuts stay sharp at small sizes.
pub fn glyph(painter: &Painter, center: egui::Pos2, size: f32, color: Color32) {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    if a == 0 {
        return;
    }
    let ppp = painter.ctx().pixels_per_point();
    let rect = Rect::from_center_size(center, size_for_width(size * ICON_WIDTH));
    let px = vec2((rect.width() * ppp).round().max(1.0), (rect.height() * ppp).round().max(1.0));
    let min = pos2((rect.min.x * ppp).round() / ppp, (rect.min.y * ppp).round() / ppp);
    let shown = Rect::from_min_size(min, px / ppp);
    // (In Retro as N4N0's face: `n4n0_face::paint`.)
    let (made, tint) = if crate::retro::on() { (Color32::WHITE, color) } else { (Color32::from_rgb(r, g, b), Color32::WHITE.gamma_multiply(a as f32 / 255.0)) };
    draw(painter, shown, shown, made, tint);
}

/// The mark rasterised at `raster`'s pixel size in `color`, drawn into `shown` through `tint` (its opacity, without
/// another texture per opacity).
fn draw(painter: &Painter, raster: Rect, shown: Rect, color: Color32, tint: Color32) {
    let ctx: Context = painter.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let size = [(raster.width() * ppp).round().clamp(1.0, 4096.0) as u32, (raster.height() * ppp).round().clamp(1.0, 4096.0) as u32];
    let key = (size, color.to_array());
    let id = Id::unique("n4n0-logo");
    let texture = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(id);
        let i = cache.0.iter().position(|(k, _)| *k == key)?;
        let entry = cache.0.remove(i);
        let t = entry.1.clone();
        cache.0.insert(0, entry);
        Some(t)
    });
    let texture = texture.unwrap_or_else(|| {
        let t = ctx.load_texture(format!("n4n0-logo-{}x{}-{:?}", size[0], size[1], key.1), rasterize(size[0], size[1], color), TextureOptions::LINEAR);
        ctx.data_mut(|d| {
            let cache = d.get_temp_mut_or_default::<Cache>(id);
            cache.0.insert(0, (key, t.clone()));
            cache.0.truncate(KEEP);
        });
        t
    });
    painter.image(texture.id(), shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
}

/// Paints the mark into `rect` in the interface's white with the signal glitch started at `glitch` ([`anim::time`], a
/// strength: 1.2 for the splash, 0.8 on hover): cyan and violet echoes sliding apart and back, as the Orbiters mark's.
pub fn paint_glitched(painter: &Painter, rect: Rect, glitch: Option<(f64, f32)>) {
    paint_zoomed(painter, rect, 1.0, glitch);
}

/// [`paint_glitched`] rasterised for `rect` and shown `zoom` times as large around its centre: a mark whose size changes
/// every frame (the splash's) keeps one set of textures instead of making one per size.
pub fn paint_zoomed(painter: &Painter, rect: Rect, zoom: f32, glitch: Option<(f64, f32)>) {
    let zoom = if zoom.is_finite() { zoom.max(0.0) } else { 1.0 };
    let shown = Rect::from_center_size(rect.center(), rect.size() * zoom);
    if let Some((start, strength)) = glitch {
        let ctx = painter.ctx().clone();
        let duration = 0.6 + strength as f64 * 0.3;
        let t = anim::since(&ctx, start, duration);
        if t < duration {
            let k = (t / duration) as f32;
            let times = [0.0, 0.3, 0.65, 1.0];
            let dx = ease::keyframes_at(k, &times, &[0.0, -14.0 * strength, 8.0 * strength, 0.0], ease::out_cubic) * shown.width() / 34.0;
            let alpha = Color32::WHITE.gamma_multiply(ease::keyframes_at(k, &times, &[0.0, 0.9, 0.55, 0.0], ease::out_cubic));
            draw(painter, rect, shown.translate(vec2(dx, 0.0)), theme::CYAN, alpha);
            draw(painter, rect, shown.translate(vec2(-dx, 0.0)), theme::VIOLET, alpha);
        }
    }
    draw(painter, rect, shown, theme::mark(), Color32::WHITE);
}

/// The app's icon as drawn (batch 1213, the owner's artwork): the N4N0 glyph in a lime-to-mint gradient with two soft dark
/// shadows, on a clear ground, in a 690 × 630 canvas. `examples/n4n0_icon.rs` writes the app's PNGs, ICO and ICNS from it.
pub const APP_ICON_SVG: &str = include_str!("../assets/app-icon.svg");
/// The glyph's bounds in that canvas: left, top, right, bottom.
const ICON_GLYPH: [f32; 4] = [105.6, 101.6, 583.6, 519.6];
/// Below this many pixels the icon is drawn for legibility rather than as the artwork (see [`icon`]).
pub const ICON_SMALL_BELOW: u32 = 48;
/// How much of a small icon's width the glyph takes.
const ICON_SMALL_FILL: f32 = 0.94;

/// The app's icon, `size` × `size` pixels, from [`APP_ICON_SVG`]. From [`ICON_SMALL_BELOW`] pixels up it is the artwork: the
/// canvas' full height, the glyph about three quarters of the width, its soft shadows. Smaller (the taskbar's 16 to 40), scaling
/// that down would leave a blurred glyph a few pixels wide: the glyph fills the box instead, and its wide shadows give way to a
/// tight one, a pixel under it, which keeps its edge on light taskbars.
pub fn icon(size: u32) -> Pixmap {
    let size = size.max(1);
    let small = size < ICON_SMALL_BELOW;
    let svg = if small { APP_ICON_SVG.replace(r#"filter="url(#filter0_dd_258_6)""#, "") } else { APP_ICON_SVG.to_string() };
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).expect("the app icon's SVG");
    let [l, t, r, b] = ICON_GLYPH;
    let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
    // The square of the canvas shown: centred on the glyph; the artwork's height, or the glyph's width over its fill.
    let (side, view_cy) = if small { ((r - l) / ICON_SMALL_FILL, cy) } else { (tree.size().height(), tree.size().height() / 2.0) };
    let k = size as f32 / side;
    let at = Transform::from_row(k, 0.0, 0.0, k, -(cx - side / 2.0) * k, -(view_cy - side / 2.0) * k);
    let mut glyph = Pixmap::new(size, size).expect("pixmap");
    resvg::render(&tree, at, &mut glyph.as_mut());
    if !small {
        return glyph;
    }
    // The tight shadow: the glyph's own shape, a pixel lower (more from 32 up), blurred over a pixel, a little over half dark.
    let drop = if size >= 32 { 1.5 } else { 1.0 };
    let shadow = soft_shadow(&glyph, drop, 0.55);
    let mut out = shadow;
    out.draw_pixmap(0, 0, glyph.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
    out
}

/// `pixmap`'s shape in black at `opacity`, moved `drop` pixels down and blurred by a 3 × 3 box.
fn soft_shadow(pixmap: &Pixmap, drop: f32, opacity: f32) -> Pixmap {
    let (w, h) = (pixmap.width() as usize, pixmap.height() as usize);
    let alpha: Vec<f32> = pixmap.pixels().iter().map(|p| f32::from(p.alpha()) / 255.0).collect();
    let at = |x: i64, y: f32| -> f32 {
        // Sampled `drop` pixels up, between two rows.
        let y = y - drop;
        let (y0, f) = (y.floor() as i64, y - y.floor());
        let row = |yy: i64| if x < 0 || yy < 0 || x >= w as i64 || yy >= h as i64 { 0.0 } else { alpha[yy as usize * w + x as usize] };
        row(y0) * (1.0 - f) + row(y0 + 1) * f
    };
    let mut out = Pixmap::new(w as u32, h as u32).expect("pixmap");
    let data = out.data_mut();
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0.0;
            for dy in -1..=1_i64 {
                for dx in -1..=1_i64 {
                    sum += at(x as i64 + dx, (y as i64 + dy) as f32);
                }
            }
            let a = (sum / 9.0 * opacity).clamp(0.0, 1.0);
            // Premultiplied black: only alpha.
            data[(y * w + x) * 4 + 3] = (a * 255.0).round() as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_has_its_four_glyphs_and_their_holes() {
        // 2 × 2 glyphs: pixels inside each glyph are drawn, the 0's slots and the 4's counter are not.
        let image = rasterize(940, 822, Color32::WHITE);
        let alpha = |x: usize, y: usize| image.pixels[y * 940 + x].a();
        for (x, y) in [(40, 600), (40, 200), (700, 470), (560, 300), (900, 280)] {
            assert!(alpha(x, y) > 200, "glyph at {x}, {y}");
        }
        for (x, y) in [(700, 550), (700, 735), (700, 200), (470, 400), (470, 100)] {
            assert!(alpha(x, y) < 50, "hole or gap at {x}, {y}");
        }
    }

    /// The glyph's lit pixels (green over 128: the gradient runs lime to mint, the shadows are black): their bounds.
    fn lit_bounds(icon: &Pixmap) -> (u32, u32, u32, u32) {
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for y in 0..icon.height() {
            for x in 0..icon.width() {
                let p = icon.pixel(x, y).unwrap().demultiply();
                if p.alpha() > 128 && p.green() > 128 {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
            }
        }
        (x0, y0, x1, y1)
    }

    /// Batch 1213: the owner's icon replaces the white mark on the violet tile: the glyph in lime to mint on a clear ground.
    #[test]
    fn the_icon_is_the_lime_glyph_on_a_clear_ground() {
        for size in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
            let icon = icon(size);
            assert_eq!((icon.width(), icon.height()), (size, size));
            assert!(icon.pixel(0, 0).unwrap().alpha() < 40, "{size}: no tile in the corner");
            for p in icon.pixels() {
                let p = p.demultiply();
                if p.alpha() > 128 {
                    assert!(!(p.blue() as u16 > p.green() as u16 + 30 && p.red() > p.green()), "{size}: nothing violet: {p:?}");
                }
            }
            let (x0, _, x1, _) = lit_bounds(&icon);
            let fill = (x1 + 1 - x0) as f32 / size as f32;
            if size < ICON_SMALL_BELOW {
                assert!(fill > 0.85, "{size}: the glyph fills a small icon ({fill})");
            } else {
                assert!((0.65..0.85).contains(&fill), "{size}: the artwork's proportions ({fill})");
            }
        }
        // The top left N's stem, lit; the gap between the two columns of glyphs, not.
        let big = icon(256);
        let k = 256.0 / 630.0;
        let at = |x: f32, y: f32| big.pixel(((x - 29.6) * k) as u32, (y * k) as u32).unwrap().demultiply();
        let stem = at(125.0, 200.0);
        assert!(stem.alpha() > 240 && stem.green() > 200 && stem.red() > 100, "{stem:?}");
        assert!(at(340.0, 140.0).green() < 100, "the gap between the columns is clear");
    }

    /// At 16 pixels the 0's two slots still show: its block is not one blot.
    #[test]
    fn the_small_icon_keeps_the_0_s_slots() {
        let icon = icon(16);
        let (x0, y0, x1, y1) = lit_bounds(&icon);
        // The 0 is the bottom right glyph; down its middle column, lit and unlit alternate (block, slot, bar, slot, block).
        let x = x0 + (x1 - x0) * 3 / 4;
        let column: Vec<bool> = (y0 + (y1 - y0) / 2..=y1).map(|y| icon.pixel(x, y).unwrap().demultiply().green() > 150).collect();
        let changes = column.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes >= 2, "{column:?}");
    }
}
