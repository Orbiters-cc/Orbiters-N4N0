//! Typeset a horizontal world translation on the observed baseline.
use super::{text_colour, world_box_pixels, Colours, Painted, Painter, LETTERS_IN_BOX, MOST_PIXELS};
use crate::track::LetterBody;
use std::sync::Arc;

/// The smallest words between two rows, against the original's letters.
const LEAST_BETWEEN: f32 = 0.5;
/// Letters measured taller than their line's length makes them by more than this took in something else than the line.
const NARROW: f32 = 1.3;

#[derive(Clone)]
pub(crate) struct WordLayout {
    galley: Arc<egui::Galley>,
    origin_y: f32,
    width: u32,
    height: u32,
    leading: u32,
    top_extra: u32,
    px_per_m: f32,
    descent: f32,
    size: f32,
}

impl WordLayout {
    /// The size it is written at: the font's em, metres.
    pub fn em(&self) -> f32 { self.size / self.px_per_m }

    pub fn signature(&self) -> [f32; 5] {
        [self.size, self.origin_y, self.width as f32, self.height as f32, self.top_extra as f32]
    }
    /// The translated strokes on the source plane. The feather around a
    /// neighbour covers background and cannot determine the type size.
    pub fn ink_placement(&self, source: &crate::place::Placed) -> crate::place::Placed {
        let bounds = self.galley.mesh_bounds;
        let inset = super::ink_inset(self.width as f32, self.height as f32, self.leading as f32, self.galley.size().x, true);
        let x = -0.5 * source.width + (inset + bounds.center().x) / self.px_per_m;
        let y = 0.5 * source.height - (self.origin_y - self.top_extra as f32 + bounds.center().y) / self.px_per_m;
        let mut ink = *source;
        let centre = crate::geometry::apply(&source.pose, [x, y, 0.]);
        for (row, value) in ink.pose.iter_mut().zip(centre) { row[3] = value; }
        ink.width = bounds.width() / self.px_per_m;
        ink.height = bounds.height() / self.px_per_m;
        ink
    }

    pub fn paint(self, painter: &mut Painter, colours: Colours) -> Painted {
        let [r, g, b] = text_colour(colours);
        let rgba = painter.draw(
            self.width,
            self.height,
            colours.background,
            &self.galley,
            egui::Color32::from_rgb(r, g, b),
            true,
            self.leading as f32,
            Some(self.origin_y),
        );
        Painted {
            font_descent_px: self.descent,
            leading_px: self.leading,
            top_extra_px: self.top_extra,
            width: self.width,
            height: self.height,
            rgba,
            quad_width: self.width as f32 / self.px_per_m,
            quad_height: self.height as f32 / self.px_per_m,
        }
    }
}

fn baseline(line: &egui::Galley) -> f32 {
    line.rows.first().and_then(|row| row.glyphs.first().map(|g| row.pos.y + g.pos.y)).unwrap_or(0.)
}

impl Painter {
    /// How large the source is written, as the size of our font (its em, metres), from the height its letters were measured at and from
    /// its length. The length is the surer one: the ink of close or slanted rows runs together, never their ends.
    pub(crate) fn source_em(&self, source: &str, body: Option<LetterBody>, width: f32, height: f32) -> Option<f32> {
        let family = orbiters_ui::fonts::family(500.);
        let layout = |word: &str| self.ctx.fonts_mut(|f| f.layout(word.to_owned(), egui::FontId::new(128., family.clone()), egui::Color32::PLACEHOLDER, f32::INFINITY));
        let reference = layout(&body.and_then(|b| b.letter).map_or_else(|| source.to_owned(), |c| c.to_string()));
        let run = layout(source);
        if width < height || !reference.mesh_bounds.is_finite() || run.size().x < 1. { return None; }
        let margin = 0.5 * (1. - LETTERS_IN_BOX);
        let [top, bottom] = body.map_or([margin, 1. - margin], |b| [b.top, b.bottom]);
        let by_height = (bottom - top) * height * 128. / reference.mesh_bounds.height().max(1.);
        let by_length = width * 128. / run.size().x;
        // (Letters drawn narrower than ours are as tall as measured.)
        Some(if by_height > NARROW * by_length { by_length } else { by_height })
    }

    /// The limits callback gives the space above/below this source rectangle for
    /// the candidate width. Each smaller candidate checks its own footprint.
    pub(crate) fn world_word(
        &self,
        source: &str,
        text: &str,
        body: Option<LetterBody>,
        width: f32,
        height: f32,
        room: f32,
        leading: f32,
        em: Option<f32>,
        limits: impl Fn(f32, f32) -> [f32; 2],
    ) -> Option<WordLayout> {
        let box_h = world_box_pixels(width, height);
        let px_per_m = box_h / height;
        let box_w = (width * px_per_m).clamp(8., MOST_PIXELS);
        let family = orbiters_ui::fonts::family(500.);
        let layout = |word: &str, size| {
            self.ctx.fonts_mut(|f| f.layout(word.to_owned(), egui::FontId::new(size, family.clone()), egui::Color32::PLACEHOLDER, f32::INFINITY))
        };
        // At large reference size the atlas border and pixel snapping contribute
        // less than a source pixel. An isolated glyph supplies its measured cap,
        // ascender or x-height; for joined script use the complete read run.
        let letter = body.and_then(|b| b.letter.map(|c| c.to_string()));
        let reference = layout(letter.as_deref().unwrap_or(source), 128.);
        if !reference.mesh_bounds.is_finite() || text.trim().is_empty() {
            return None;
        }
        let margin = 0.5 * (1. - LETTERS_IN_BOX);
        let [top, bottom] = body.map_or([margin, 1. - margin], |b| [b.top, b.bottom]);
        let ratio = em.map_or((bottom - top) * box_h / reference.mesh_bounds.height().max(1.), |em| em * px_per_m / 128.);
        let nominal = (128. * ratio).max(1.);
        // (Letters smaller than what was measured: in the middle of it.)
        let anchor = 0.5 * (top + bottom) * box_h + (baseline(&reference) - reference.mesh_bounds.center().y) * ratio;
        let max_w = (room * px_per_m).clamp(box_w, MOST_PIXELS);
        let side = 0.18 * box_h;
        let feather = (box_h * 0.06).max(2.);
        let candidate = |size| {
            let g = layout(text, size);
            let start_y = anchor - baseline(&g);
            let ink_top = start_y + g.mesh_bounds.top();
            let ink_end = start_y + g.mesh_bounds.bottom();
            let run_w = (g.size().x + side).clamp(box_w, max_w).ceil();
            let lead = (leading * px_per_m).floor().min(MOST_PIXELS - run_w).max(0.);
            let [above, below] = limits(lead / px_per_m, run_w / px_per_m);
            let upto = (above * px_per_m).min(box_h).floor();
            let beyond = (below * px_per_m).min(box_h).floor();
            let natural_descent = g.rows.iter().flat_map(|r| &r.glyphs).map(|glyph| glyph.font_face_height - glyph.font_face_ascent).fold(0., f32::max);
            // One raster pixel of clearance at either neighbouring row; the
            // source's whole original patch is retained even in a crowded list.
            let fits = g.size().x + side <= max_w
                && ink_top >= 1. - upto
                && ink_end <= box_h + beyond - 1.
                && (em.is_some() || g.mesh_bounds.height() <= box_h * LETTERS_IN_BOX + natural_descent);
            let extend_top = (feather - ink_top).ceil().min(upto).max(0.);
            let extend_end = (ink_end + feather - box_h).ceil().min(beyond).max(0.);
            (
                fits,
                WordLayout {
                    galley: g,
                    origin_y: start_y + extend_top,
                    width: (run_w + lead) as u32,
                    height: (box_h + extend_top + extend_end).ceil() as u32,
                    top_extra: extend_top as u32,
                    leading: lead as u32,
                    px_per_m,
                    descent: natural_descent,
                    size,
                },
            )
        };
        let (fits, full) = candidate(nominal);
        if fits {
            return Some(full);
        }
        // (Smaller than that, it is not read any more: it goes on the line's own box instead.)
        let (mut lo, mut hi) = ((LEAST_BETWEEN * nominal).max(1.), nominal);
        let (fits, mut best) = candidate(lo);
        if !fits {
            return None;
        }
        while hi - lo > 0.125 {
            let mid = (hi + lo) * 0.5;
            let (fits, small) = candidate(mid);
            if fits {
                lo = mid;
                best = small;
            } else {
                hi = mid;
            }
        }
        Some(best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn descenders_use_free_room_and_shrink_at_a_neighbour_without_shifting_the_baseline() {
        let mut painter = Painter::default();
        let colours = Colours { background: [0; 3], text: [255; 3] };
        let body = Some(LetterBody { letter: Some('H'), top: 1. / 6., bottom: 5. / 6. });
        let run = |p: &mut Painter, below| {
            let layout = p.world_word("Hall", "Happy", body, 0.28, 0.12, 1.0, 0., None, |_, _| [f32::INFINITY, below]).unwrap();
            let ink_baseline = layout.origin_y + baseline(&layout.galley) - layout.top_extra as f32;
            let size = layout.size;
            (layout.paint(p, colours), size, ink_baseline)
        };
        let (free, large, b0) = run(&mut painter, f32::INFINITY);
        let (crowded, small, b1) = run(&mut painter, -0.005);
        assert!(small < large && free.font_descent_px >= crowded.font_descent_px);
        assert!((b0 - b1).abs() < 0.001, "font origin must place both runs on the original baseline");
        let last = |p: &Painted| {
            p.rgba.chunks_exact(4 * p.width as usize).rposition(|r| r.chunks_exact(4).any(|px| px[0] > 128)).unwrap() as f32 + 1. - p.top_extra_px as f32
        };
        let ceiling = 72. - 0.005 * (72. / 0.12);
        assert!(last(&free) > ceiling && last(&crowded) < ceiling);
        assert!(crowded.quad_width >= 0.28 && crowded.quad_height >= 0.12);
        // A neighbour that leaves room for letters a third as large only (until batch 1235 it was painted so): not readable, so it is for the line's own box to take the words.
        assert!(painter.world_word("Hall", "Happy", body, 0.28, 0.12, 1.0, 0., None, |_, _| [f32::INFINITY, -0.009]).is_none());
    }

    #[test]
    fn a_lowercase_only_source_sets_the_x_height_of_its_translation() {
        let p = Painter::default();
        let extent = Some(LetterBody { letter: Some('x'), top: 1. / 6., bottom: 5. / 6. });
        let x = p.world_word("xxx", "xxxxx", extent, 0.35, 0.12, 1., 0., None, |_, _| [f32::INFINITY; 2]).unwrap();
        let cap =
            p.world_word("XXX", "XXXXX", Some(LetterBody { letter: Some('X'), ..extent.unwrap() }), 0.35, 0.12, 1., 0., None, |_, _| [f32::INFINITY; 2]).unwrap();
        assert!(x.size > cap.size, "the same observed x-height corresponds to a larger font size than cap height");
        assert!((x.galley.mesh_bounds.height() - cap.galley.mesh_bounds.height()).abs() <= 2.);
    }
}
