//! Small one-colour SVG drawings: another app's own glyphs, where a preview mirrors that app (Discord's event window,
//! VRChat's calendar). Rasterised with resvg at the exact pixel size, white, kept by name and size, and tinted when
//! drawn, as [`crate::discord_logo`] is.

use egui::{pos2, vec2, Color32, ColorImage, Id, Painter, Rect, TextureHandle, TextureOptions};

/// The drawing filling `w` × `h` pixels (centred, its proportions kept), white on transparent; `currentColor` reads as
/// white. `None` when the SVG cannot be read.
pub fn rasterize(svg: &str, w: u32, h: u32) -> Option<ColorImage> {
    let svg = svg.replace("currentColor", "#ffffff");
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let mut pixmap = tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
    let k = (w as f32 / size.width()).min(h as f32 / size.height());
    let (dx, dy) = ((w as f32 - size.width() * k) * 0.5, (h as f32 - size.height() * k) * 0.5);
    resvg::render(&tree, tiny_skia::Transform::from_row(k, 0.0, 0.0, k, dx, dy), &mut pixmap.as_mut());
    Some(ColorImage::from_rgba_premultiplied([pixmap.width() as usize, pixmap.height() as usize], pixmap.data()))
}

/// The textures by name and pixel size, the most recently drawn first.
#[derive(Clone, Default)]
struct Cache(Vec<((&'static str, [u32; 2]), TextureHandle)>);
const KEEP: usize = 48;

/// Paints `svg` (named `name`: one name, one drawing) into `rect`, in `color`, on whole pixels.
pub fn paint(painter: &Painter, name: &'static str, svg: &str, rect: Rect, color: Color32) {
    if color.a() == 0 || rect.width() < 1.0 || rect.height() < 1.0 {
        return;
    }
    let ctx = painter.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let px = [(rect.width() * ppp).round().clamp(1.0, 1024.0) as u32, (rect.height() * ppp).round().clamp(1.0, 1024.0) as u32];
    let min = pos2((rect.min.x * ppp).round() / ppp, (rect.min.y * ppp).round() / ppp);
    let shown = Rect::from_min_size(min, vec2(px[0] as f32, px[1] as f32) / ppp);
    let id = Id::unique("svg-glyphs");
    let key = (name, px);
    let found = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(id);
        let i = cache.0.iter().position(|(k, _)| *k == key)?;
        let entry = cache.0.remove(i);
        let t = entry.1.clone();
        cache.0.insert(0, entry);
        Some(t)
    });
    let texture = match found {
        Some(t) => t,
        None => {
            let Some(image) = rasterize(svg, px[0], px[1]) else { return };
            let t = ctx.load_texture(format!("svg-{name}-{}x{}", px[0], px[1]), image, TextureOptions::LINEAR);
            ctx.data_mut(|d| {
                let cache = d.get_temp_mut_or_default::<Cache>(id);
                cache.0.insert(0, (key, t.clone()));
                cache.0.truncate(KEEP);
            });
            t
        }
    };
    painter.image(texture.id(), shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_fills_its_box_in_white_and_a_broken_one_is_none() {
        let svg = r#"<svg viewBox="0 0 10 10" xmlns="http://www.w3.org/2000/svg"><rect width="10" height="10" fill="currentColor"/></svg>"#;
        let image = rasterize(svg, 8, 8).expect("a square");
        assert_eq!(image.size, [8, 8]);
        assert_eq!(image.pixels[4 * 8 + 4], Color32::WHITE);
        assert!(rasterize("<svg", 8, 8).is_none());
    }
}
