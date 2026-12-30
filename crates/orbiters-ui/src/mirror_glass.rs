//! A glass mirror as an icon: an upright glass in its double frame, the light on it twice (Enzo, batch 1308: "The mirror button icon in the
//! overlay should be a glass mirror and not symmetry icon", then "dont put a stand on the mirror icon", with a picture of this one). Phosphor has
//! none. Drawn as its regular glyphs are: a square of 256, lines 16 wide with round ends, finer inside the frame.

use egui::{Color32, Painter, Pos2, Rect, Vec2};

const NAME: &str = "mirror-glass";
const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" fill="none" stroke="#ffffff" stroke-width="16" stroke-linecap="round" stroke-linejoin="round"><rect x="40" y="16" width="176" height="224" rx="30"/><g stroke-width="10"><rect x="70" y="46" width="116" height="164" rx="14"/><path d="M94 128l50-50M96 98l18-18M112 178l50-50M142 176l18-18"/></g></svg>"##;

/// Paints it centred on `center`, `size` across as a glyph of that size is, in `color`.
pub fn glyph(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    crate::svg_glyph::paint(painter, NAME, SVG, Rect::from_center_size(center, Vec2::splat(size)), color);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At the sizes it is shown, the frame, the clear glass and the light on it are there and apart.
    #[test]
    fn it_reads_as_a_mirror_at_its_sizes() {
        for n in [20_u32, 27, 40, 60] {
            let image = crate::svg_glyph::rasterize(SVG, n, n).expect("an SVG that reads");
            let ink = |x: f32, y: f32| image.pixels[(y / 256.0 * n as f32) as usize * n as usize + (x / 256.0 * n as f32) as usize].a();
            assert!(ink(40.0, 128.0) > 120 && ink(216.0, 128.0) > 120 && ink(128.0, 16.0) > 120, "{n}: the frame");
            assert!(ink(160.0, 100.0) < 30 && ink(96.0, 160.0) < 30, "{n}: clear glass");
            assert!(ink(119.0, 103.0) > 60 && ink(137.0, 153.0) > 60, "{n}: the light on it");
            assert!(ink(14.0, 128.0) == 0 && ink(242.0, 60.0) == 0, "{n}: nothing beside it");
        }
    }
}
