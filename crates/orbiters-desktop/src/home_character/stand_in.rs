//! The body that stands where an avatar has no files on this computer ([`orbiters_character::made_up::armature`]), with that said on its chest: on Home,
//! and in the headset, where it is worn as any other. What it says is painted here, in the language the app is in.
use egui::{pos2, vec2, Color32, Rect, Stroke, StrokeKind};
use orbiters_character::format::{Character, Picture};
use orbiters_character::made_up::armature::{armature, SIGN_SHAPE};
use orbiters_core::locks::*;
use orbiters_i18n::{language, mark, tr, Language};
use orbiters_ui::software::Software;
use orbiters_ui::theme::{font, weight};
use std::sync::{Arc, Mutex};

const SAYS: &str = mark("No avatar files on this computer");

/// The sign's picture, and what of its edge stays free; pixels.
const WIDE: u32 = 1024;
const HIGH: u32 = (WIDE as f32 * SIGN_SHAPE) as u32;
const FREE: f32 = 74.0;
/// How large its letters are at most, and at least.
const LARGEST: f32 = 172.0;
const SMALLEST: f32 = 60.0;
const PANEL: Color32 = Color32::from_rgb(24, 27, 34);
const EDGE: Color32 = Color32::from_rgb(96, 104, 120);
const LETTERS: Color32 = Color32::from_rgb(244, 246, 250);

/// It, with its sentence in the language the app is in now. The first time in a language takes a moment.
pub fn character() -> Arc<Character> {
    static MADE: Mutex<Option<(Language, Arc<Character>)>> = Mutex::new(None);
    let now = language();
    let mut made = MADE.locked();
    if let Some((_, c)) = made.as_ref().filter(|m| m.0 == now) {
        return c.clone();
    }
    let c = Arc::new(armature(picture(&sign(tr(SAYS)).0)));
    *made = Some((now, c.clone()));
    c
}

fn picture(pixels: &[u8]) -> Picture {
    let mut data = std::io::Cursor::new(vec![]);
    // (Written to memory: nothing of that can fail.)
    let _ = image::write_buffer_with_format(&mut data, pixels, WIDE, HIGH, image::ExtendedColorType::Rgba8, image::ImageFormat::Png);
    Picture { width: WIDE, height: HIGH, linear: false, data: data.into_inner() }
}

/// `words` on a dark plate, as large as they fit without a word being broken: its pixels, and how large that is.
fn sign(words: &str) -> (Vec<u8>, f32) {
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let mut painter = Software::new(WIDE, HIGH);
    let all = Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDE as f32, HIGH as f32));
    let mut size = LARGEST;
    let mut pixels = vec![];
    // (egui has its fonts from the first frame's end on.)
    for _ in 0..2 {
        let mut input = egui::RawInput { screen_rect: Some(all), time: Some(0.0), ..Default::default() };
        input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() });
        orbiters_ui::follow(&ctx);
        let mut full = ctx.run_ui(input, |ui| {
            let p = ui.painter();
            let plate = all.shrink(6.0);
            p.rect(plate, 70.0, PANEL, Stroke::new(8.0, EDGE), StrokeKind::Inside);
            size = largest(p, words, all.size() - vec2(FREE, FREE) * 2.0);
            let laid = laid(p, words, size, all.width() - FREE * 2.0);
            let (at, middle) = (all.center(), laid.rect.center());
            p.galley(pos2(at.x - middle.x, at.y - middle.y), laid, LETTERS);
        });
        painter.set_textures(&mut full.textures_delta);
        let primitives = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        pixels = painter.paint(&primitives, full.pixels_per_point, Color32::TRANSPARENT).to_vec();
        painter.free_textures(&mut full.textures_delta);
    }
    // (What is half there round the corners keeps the plate's colour, and not black.)
    for p in pixels.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        if a > 0 && a < 255 {
            p[..3].iter_mut().for_each(|c| *c = (u32::from(*c) * 255 / a).min(255) as u8);
        }
    }
    (pixels, size)
}

fn laid(p: &egui::Painter, words: &str, size: f32, wide: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(words.into(), font(size, weight::SEMIBOLD), LETTERS, wide);
    job.halign = egui::Align::Center;
    p.layout_job(job)
}

fn largest(p: &egui::Painter, words: &str, room: egui::Vec2) -> f32 {
    let mut size = LARGEST;
    while size > SMALLEST && !fits(p, words, size, room) {
        size -= 4.0;
    }
    size
}

/// It has room, and no word is wider than a line. (Japanese and Chinese have no spaces, and go on in the next line anywhere.)
fn fits(p: &egui::Painter, words: &str, size: f32, room: egui::Vec2) -> bool {
    let spaced = !matches!(language(), Language::Ja | Language::ZhHans);
    let whole = || words.split_whitespace().all(|w| laid(p, w, size, f32::INFINITY).size().x <= room.x);
    laid(p, words, size, room.x).size().y <= room.y && (!spaced || whole())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In each language it has room on the chest, in letters one can read at arm's length: the plate is 26 cm wide on a person of 1.75 m. With
    /// `ORBITERS_LOOK` a folder, the plates are written there.
    #[test]
    fn the_sentence_has_room_in_every_language() {
        let look = std::env::var_os("ORBITERS_LOOK").map(std::path::PathBuf::from);
        for l in Language::ALL {
            orbiters_i18n::set_language_here(l);
            let words = tr(SAYS);
            assert!(l == Language::En || words != SAYS, "{l:?}");
            let (pixels, size) = sign(words);
            assert_eq!(pixels.len(), (WIDE * HIGH * 4) as usize);
            assert!(size > 88.0, "{l:?}: {size}");
            let light = |x: u32, y: u32| pixels[((y * WIDE + x) * 4) as usize] > 180;
            // There are letters, and none at the plate's edge.
            assert!((0..HIGH).any(|y| (0..WIDE).any(|x| light(x, y))));
            let edge = FREE as u32 - 24;
            assert!(
                (0..HIGH).all(|y| (0..edge).chain(WIDE - edge..WIDE).all(|x| !light(x, y)))
                    && (0..edge).chain(HIGH - edge..HIGH).all(|y| (0..WIDE).all(|x| !light(x, y))),
                "{l:?}"
            );
            assert_eq!(pixels[3], 0, "its corners are round");
            if let Some(dir) = &look {
                std::fs::create_dir_all(dir).unwrap();
                std::fs::write(dir.join(format!("sign-{}.png", l.tag())), picture(&pixels).data).unwrap();
            }
        }
        orbiters_i18n::set_language_here(Language::En);
    }
}
