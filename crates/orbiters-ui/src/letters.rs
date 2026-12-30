//! Letters as pictures of their own, for a text that sparks are to become (`orbiters_fireworks::Words`): Montserrat, whose strokes end square and whose
//! corners are sharp, extra bold for a single word and lighter for lines to read. For Russian, Japanese, Korean and Chinese the app brings the signs of the New Year's message alone, as
//! strong and as sharp (`scripts/thanks_letters.py`); for any other sign there is the boldest of the system's fonts for its script.

use egui::FontData;
use orbiters_fireworks::{Drawn, Face};
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::prelude::{FontRef, MetadataProvider};
use std::collections::HashMap;
use std::sync::Mutex;

/// How strong the letters of a large word are, and of the lines that are read.
pub const WORD: f32 = 800.0;
pub const LINES: f32 = 500.0;
/// Each dot is so many by so many while a letter is filled: its edge is then known to a fraction of a dot.
const FINER: u32 = 3;

/// What Montserrat, as the app brings it, does not have of the message in a language.
fn more(language: &str) -> Option<&'static [u8]> {
    Some(match language {
        "ru" => include_bytes!("../assets/faces/Montserrat/Montserrat-Cyrillic.ttf"),
        "ja" => include_bytes!("../assets/faces/NotoSansJP/NotoSansJP.ttf"),
        "ko" => include_bytes!("../assets/faces/NotoSansKR/NotoSansKR.ttf"),
        "zh-Hans" => include_bytes!("../assets/faces/NotoSansSC/NotoSansSC.ttf"),
        _ => return None,
    })
}

fn has(d: &FontData, c: char) -> bool {
    FontRef::from_index(d.bytes(), d.index).is_ok_and(|font| font.charmap().map(c).is_some())
}

/// The letters a text in `language` (a tag, `pt-BR`) is written with.
pub struct Letters {
    language: String,
    weight: f32,
    /// The app's own, the first that has a letter writes it.
    own: Vec<FontData>,
    /// By letter: the system's face for one that those do not have.
    others: Mutex<HashMap<char, Option<std::sync::Arc<FontData>>>>,
}

impl Letters {
    pub fn of(language: &str, weight: f32) -> Option<Self> {
        let first = crate::faces::BUNDLED.iter().find(|b| b.id == "montserrat")?.bytes();
        let own = [Some(first), more(language)].into_iter().flatten().map(FontData::from_static).collect();
        Some(Self { language: language.into(), weight, own, others: Mutex::default() })
    }

    /// Whether some font here has it: one that none has would be an empty box, or nothing.
    pub fn has(&self, c: char) -> bool {
        self.with(c, |font, _| font.charmap().map(c).is_some()).unwrap_or(false)
    }

    /// `f` with the font that writes `c`, and where in it (its weight) that is.
    fn with<R>(&self, c: char, f: impl FnOnce(&FontRef, &Location) -> R) -> Option<R> {
        let go = |d: &FontData| {
            let font = FontRef::from_index(d.bytes(), d.index).ok()?;
            let at = font.axes().location([("wght", self.weight)]);
            Some(f(&font, &at))
        };
        if let Some(own) = self.own.iter().find(|d| has(d, c)) {
            return go(own);
        }
        let other = self.others.lock().unwrap_or_else(|e| e.into_inner()).entry(c).or_insert_with(|| crate::fonts::boldest(c, &self.language).map(Into::into)).clone();
        go(other.as_deref().or(self.own.first())?)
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
        let l = Letters::of("en", WORD).unwrap();
        let h = l.letter('H', 100.0);
        assert!((60.0..80.0).contains(&h.top) && (h.high as f32 - h.top).abs() <= 1.0, "from the line up: {} of {}", h.top, h.high);
        assert!(l.step('H', 100.0) > h.wide as f32 && l.step('i', 100.0) < l.step('m', 100.0));
        let at = |x: usize, y: usize| h.covers[y * h.wide + x];
        assert_eq!((at(h.wide / 8, h.high / 4), at(h.wide / 2, h.high / 4), at(h.wide / 2, h.high / 2)), (255, 0, 255), "a stem, the gap, the bar");
        assert!(l.letter(' ', 100.0).covers.is_empty() && l.step(' ', 100.0) > 10.0);
        let p = l.letter('p', 100.0);
        assert!(p.high as f32 > p.top + 10.0, "it reaches below the line");
    }

    /// Whatever fonts a computer has: none of them is asked. (Wrong after a change of the message: `scripts/thanks_letters.py`.)
    #[test]
    fn every_sign_of_the_message_is_the_app_s_own() {
        for tag in orbiters_fireworks::messages::TAGS {
            let (l, m) = (Letters::of(tag, LINES).unwrap(), orbiters_fireworks::messages::message(tag));
            let missing: String = m.lines.iter().chain([&m.word]).flat_map(|t| t.chars()).filter(|c| !c.is_whitespace() && *c != '\u{200b}' && !l.own.iter().any(|d| has(d, *c))).collect();
            assert!(missing.is_empty(), "{tag}: {missing}");
        }
    }

    /// In every script the lines are lighter than the word: the app's own faces have both.
    #[test]
    fn lines_are_lighter_than_the_word() {
        for (tag, c) in [("en", 'H'), ("ru", '\u{43f}'), ("ja", '\u{3042}'), ("ko", '\u{ace0}'), ("zh-Hans", '\u{8c22}')] {
            let ink = |weight| Letters::of(tag, weight).unwrap().letter(c, 240.0).covers.iter().map(|v| u64::from(*v)).sum::<u64>() as f32;
            assert!(ink(LINES) < 0.92 * ink(WORD), "{tag}: {} of {}", ink(LINES), ink(WORD));
        }
    }

    /// A stroke is as wide to its very end, and its corners are filled: nothing rounds them, neither the letters nor how they are drawn.
    #[test]
    fn corners_are_sharp() {
        let some = [("en", "HTEiIL4"), ("pl", "\u{17c}z"), ("ru", "\u{41d}\u{43f}"), ("ko", "\u{ace0}")];
        for ((tag, signs), weight) in some.into_iter().flat_map(|s| [(s, WORD), (s, LINES)]) {
            let l = Letters::of(tag, weight).unwrap();
            for c in signs.chars() {
                let d = l.letter(c, 240.0);
                // The leftmost of its lowest or highest rows: over a rounded end a stroke is narrower there than a little further in.
                let row = |y: usize| d.covers[y * d.wide..(y + 1) * d.wide].iter().map(|v| f32::from(*v) / 255.0).sum::<f32>();
                let ends = [(1, 8), (d.high - 2, d.high - 9)].map(|(end, inner)| row(end) / row(inner).max(1.0));
                assert!(ends.iter().any(|e| (0.93..1.5).contains(e)), "{tag} {c}: {ends:?}");
            }
        }
    }

    /// Its letters stand out from a bright world for the dark behind them, and that is there with them alone: no bars before they come and once they are
    /// gone. (No graphics card, no test.)
    #[test]
    fn the_message_stands_out_from_a_bright_world() {
        use egui_wgpu::wgpu;
        use orbiters_fireworks::{messages, shown, Engine, Eye, Moment, Targets, Words};
        const SIDE: u32 = 1200;
        let Ok(gpu) = crate::offscreen::Offscreen::new() else { return };
        let (d, q) = (gpu.device(), gpu.queue());
        let engine = Engine::new(d, q, &[(wgpu::TextureFormat::Rgba8Unorm, 1)]);
        let words = Words::new(&Letters::of("en", WORD).unwrap(), &Letters::of("en", LINES).unwrap(), &messages::message("en"));
        let written = engine.write(&words);
        let whole = wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 };
        let to = d.create_texture(&wgpu::TextureDescriptor { label: None, size: whole, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8Unorm, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
        // How far a pixel is from an edge of the word (0) or the lines (1), from -1 well outside to 1: their plane is 92 by 52 cm, a metre away.
        let (wide, high) = (words.size[0] as f32, words.size[1] as f32);
        let per = SIDE as f32 * 0.5 / 25f32.to_radians().tan() / 100.0;
        let from_edge = |x: u32, y: u32, text: usize| {
            let at = |p: u32, long: f32, dots: f32| (((p as f32 + 0.5 - SIDE as f32 * 0.5) / per / long + 0.5) * dots) as i32;
            let (u, v) = (at(x, 92.0, wide), at(y, 52.0, high));
            if u < 0 || v < 0 || u >= wide as i32 || v >= high as i32 { -1.0 } else { f32::from(words.picture[(v as usize * wide as usize + u as usize) * 4 + text]) / 127.5 - 1.0 }
        };
        let read = [(false, Some(0), 5.7), (false, Some(1), 8.3), (false, Some(1), 12.0), (false, Some(1), 16.8), (true, Some(0), 2.6), (true, Some(1), 10.5)];
        let bare = [(false, None, 3.6), (false, None, 17.6), (true, None, 0.4), (true, None, 4.7), (true, None, 16.1)];
        for (calm, text, t) in read.into_iter().chain(bare) {
            let show = engine.make(shown::thanks(calm).unwrap()).unwrap();
            let eye = [0.0, 1.6, 0.0];
            let mut enc = d.create_command_encoder(&Default::default());
            engine.draw_message(&mut enc, &show, &mut Targets::default(), &Moment { day: 0.35, ..Moment::plain(t, 77, eye) }, &written, &[Eye::plain([SIDE; 2], eye, 0.0, 0.0, 50.0)], &to.create_view(&Default::default()), [SIDE; 2]);
            let row = (SIDE * 4).next_multiple_of(256);
            let copy = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(row * SIDE), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            enc.copy_texture_to_buffer(to.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &copy, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } }, whole);
            q.submit([enc.finish()]);
            copy.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
            d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let data = copy.slice(..).get_mapped_range().unwrap();
            let Some(text) = text else {
                // What hides the world shines there as much, or it is a shadow of nothing.
                let dark = (0..SIDE * SIDE).map(|k| &data[(k / SIDE * row + k % SIDE * 4) as usize..][..4]).map(|p| i32::from(p[3]) - i32::from(p[0].max(p[1]).max(p[2]))).max();
                assert!(dark < Some(26), "calm {calm}, {t} s: {dark:?} of 255 darker without a letter");
                continue;
            };
            let (mut letters, mut beside, mut inside) = (Vec::new(), Vec::new(), Vec::new());
            for (x, y) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y))) {
                let from = from_edge(x, y, text);
                let o = (y * row + x * 4) as usize;
                let on = |k: usize, world: f32| (f32::from(data[o + k]) + world * (1.0 - f32::from(data[o + 3]) / 255.0)).min(255.0) as u8;
                let light = || crate::look::luminance(egui::Color32::from_rgb(on(0, 214.0), on(1, 222.0), on(2, 232.0)));
                if from > 0.35 {
                    inside.push([0, 1, 2].map(|k| data[o + k]));
                }
                if from > 0.15 { letters.push(light()) } else if from < -0.25 && from > -0.95 { beside.push(light()) }
            }
            letters.sort_by(f32::total_cmp);
            beside.sort_by(f32::total_cmp);
            let contrast = (letters[letters.len() / 2] + 0.05) / (beside[beside.len() * 3 / 4] + 0.05);
            assert!(contrast >= 4.5, "calm {calm}, {t} s: {contrast:.1}");
            // And they are of one colour from top to bottom and from edge to edge, once they stand.
            if ![8.3, 16.8].contains(&t) {
                for k in 0..3 {
                    let mut of: Vec<u8> = inside.iter().map(|p| p[k]).collect();
                    of.sort_unstable();
                    let (low, high) = (of[of.len() / 50], of[of.len() * 49 / 50]);
                    assert!(high - low <= 8, "calm {calm}, {t} s: colour {k} from {low} to {high}");
                }
            }
        }
    }
}
