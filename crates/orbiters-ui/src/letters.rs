//! Letters as pictures of their own, for a text that sparks are to become (`orbiters_fireworks::Words`): Nunito's extra bold, which the app
//! brings, and for signs it does not have the boldest of the system's fonts for their script.

use egui::FontData;
use orbiters_fireworks::{Drawn, Face};
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::prelude::{FontRef, MetadataProvider};
use std::collections::HashMap;
use std::sync::Mutex;

const WEIGHT: f32 = 800.0;
/// Each dot is so many by so many while a letter is filled: its edge is then known to a fraction of a dot.
const FINER: u32 = 3;

/// The letters a text in `language` (a tag, `pt-BR`) is written with.
pub struct Letters {
    language: String,
    own: FontData,
    /// By letter: the system's face for one that Nunito does not have.
    others: Mutex<HashMap<char, Option<std::sync::Arc<FontData>>>>,
}

impl Letters {
    pub fn of(language: &str) -> Option<Self> {
        let nunito = crate::faces::BUNDLED.iter().find(|b| b.id == "nunito")?;
        Some(Self { language: language.into(), own: FontData::from_static(nunito.bytes()), others: Mutex::default() })
    }

    /// Whether some font here has it: one that none has would be an empty box, or nothing.
    pub fn has(&self, c: char) -> bool {
        self.with(c, |font, _| font.charmap().map(c).is_some()).unwrap_or(false)
    }

    /// `f` with the font that writes `c`, and where in it (its weight) that is.
    fn with<R>(&self, c: char, f: impl FnOnce(&FontRef, &Location) -> R) -> Option<R> {
        let has = |d: &FontData| FontRef::from_index(d.bytes(), d.index).is_ok_and(|font| font.charmap().map(c).is_some());
        let go = |d: &FontData| {
            let font = FontRef::from_index(d.bytes(), d.index).ok()?;
            let at = font.axes().location([("wght", WEIGHT)]);
            Some(f(&font, &at))
        };
        if has(&self.own) {
            return go(&self.own);
        }
        let other = self.others.lock().unwrap_or_else(|e| e.into_inner()).entry(c).or_insert_with(|| crate::fonts::boldest(c, &self.language).map(Into::into)).clone();
        go(other.as_deref().unwrap_or(&self.own))
    }
}

/// An outline in dots, y down, the pen on the line at 0.
struct Pen(tiny_skia::PathBuilder);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to(a, -b, x, -y);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(a, -b, c, -d, x, -y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

impl Face for Letters {
    fn step(&self, c: char, size: f32) -> f32 {
        self.with(c, |font, at| font.charmap().map(c).and_then(|g| font.glyph_metrics(Size::new(size), at).advance_width(g))).flatten().unwrap_or(0.0)
    }

    fn letter(&self, c: char, size: f32) -> Drawn {
        let path = self.with(c, |font, at| {
            let glyph = font.outline_glyphs().get(font.charmap().map(c)?)?;
            let mut pen = Pen(tiny_skia::PathBuilder::new());
            glyph.draw(DrawSettings::unhinted(Size::new(size), at), &mut pen).ok()?;
            pen.0.finish()
        });
        let Some(path) = path.flatten() else { return Drawn::default() };
        let b = path.bounds();
        let (left, top) = (b.left().floor(), b.top().floor());
        let (wide, high) = ((b.right().ceil() - left).max(1.0) as u32, (b.bottom().ceil() - top).max(1.0) as u32);
        let Some(mut mask) = tiny_skia::Mask::new(wide * FINER, high * FINER) else { return Drawn::default() };
        let to = tiny_skia::Transform::from_translate(-left, -top).post_scale(FINER as f32, FINER as f32);
        mask.fill_path(&path, tiny_skia::FillRule::Winding, true, to);
        let (fine, all) = (mask.data(), (FINER * FINER) as f32);
        let covers = (0..high * wide)
            .map(|k| {
                let (x, y) = (k % wide * FINER, k / wide * FINER);
                let sum: u32 = (0..FINER * FINER).map(|n| u32::from(fine[((y + n / FINER) * wide * FINER + x + n % FINER) as usize])).sum();
                (sum as f32 / all).round() as u8
            })
            .collect();
        Drawn { wide: wide as usize, high: high as usize, left, top: -top, covers }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_stands_on_its_line_and_is_filled() {
        let l = Letters::of("en").unwrap();
        let h = l.letter('H', 100.0);
        assert!((60.0..80.0).contains(&h.top) && (h.high as f32 - h.top).abs() <= 1.0, "from the line up: {} of {}", h.top, h.high);
        assert!(l.step('H', 100.0) > h.wide as f32 && l.step('i', 100.0) < l.step('m', 100.0));
        let at = |x: usize, y: usize| h.covers[y * h.wide + x];
        assert_eq!((at(h.wide / 8, h.high / 4), at(h.wide / 2, h.high / 4), at(h.wide / 2, h.high / 2)), (255, 0, 255), "a stem, the gap, the bar");
        assert!(l.letter(' ', 100.0).covers.is_empty() && l.step(' ', 100.0) > 10.0);
        let p = l.letter('p', 100.0);
        assert!(p.high as f32 > p.top + 10.0, "it reaches below the line");
    }

    /// (Japanese, Korean and Chinese need the fonts Windows and a Mac have: a Linux that has none is left out.)
    #[test]
    fn every_sign_of_the_message_is_there() {
        for tag in orbiters_fireworks::messages::TAGS {
            let (l, m) = (Letters::of(tag).unwrap(), orbiters_fireworks::messages::message(tag));
            let missing: String = m.lines.iter().chain([&m.word]).flat_map(|t| t.chars()).filter(|c| !c.is_whitespace() && *c != '\u{200b}' && !l.has(*c)).collect();
            assert!(missing.is_empty() || cfg!(target_os = "linux"), "{tag}: {missing}");
        }
    }
}
