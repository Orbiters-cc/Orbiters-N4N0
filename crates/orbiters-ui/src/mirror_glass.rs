//! A glass mirror as an icon: an oval glass on its stand, with the light on it (Enzo, batch 1308: "The mirror button icon in the overlay should be
//! a glass mirror and not symmetry icon"). Phosphor has none. Drawn as its regular glyphs are: a square of 256, lines 16 wide with round ends.

use egui::{Color32, Painter, Pos2, Rect, Vec2};

const NAME: &str = "mirror-glass";
const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" fill="none" stroke="#ffffff" stroke-width="16" stroke-linecap="round" stroke-linejoin="round"><ellipse cx="128" cy="100" rx="64" ry="76"/><path d="M128 176v48M84 224h88M104 104l32-36M120 136l36-40"/></svg>"##;

/// Paints it centred on `center`, `size` across as a glyph of that size is, in `color`.
pub fn glyph(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    crate::svg_glyph::paint(painter, NAME, SVG, Rect::from_center_size(center, Vec2::splat(size)), color);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At the sizes it is shown, the glass, its stand and the light on it are there and apart: a ring of ink with clear glass in it, and a foot.
    #[test]
    fn it_reads_as_a_mirror_at_its_sizes() {
        for n in [20_u32, 27, 40, 60] {
            let image = crate::svg_glyph::rasterize(SVG, n, n).expect("an SVG that reads");
            let ink = |x: f32, y: f32| image.pixels[(y / 256.0 * n as f32) as usize * n as usize + (x / 256.0 * n as f32) as usize].a();
            assert!(ink(64.0, 100.0) > 120 && ink(192.0, 100.0) > 120, "{n}: the frame's sides");
            // (Between the frame and the light on the glass, a whole pixel from both at 20.)
            assert!(ink(84.0, 96.0) < 30 && ink(172.0, 108.0) < 30, "{n}: clear glass");
            assert!(ink(128.0, 200.0) > 120 && ink(100.0, 224.0) > 120, "{n}: its stand");
            assert!(ink(40.0, 200.0) == 0 && ink(216.0, 40.0) == 0, "{n}: nothing beside it");
        }
    }
}
