//! A translation drawn as the world's own text, the way Word Lens did it: the original's place filled with the colour
//! around it (its edges fading into the surface, no frame), the translation in the original's text colour, as large as
//! the original letters and fitted into its box: smaller letters first, then a longer box, then two lines.

use crate::track::Colours;
mod word;
pub(crate) use word::WordLayout;

/// A translation ready for its overlay: RGBA with straight (not premultiplied) alpha, and the size its quad takes in the room (a box made longer
/// or taller than the original's when the translation needed room), metres.
#[derive(Clone, Debug, PartialEq)]
pub struct Painted {
    pub leading_px: u32,
    /// Number of texture rows above the measured source rectangle.
    pub top_extra_px: u32,
    /// Natural descent of the resolved face at the chosen world font size.
    pub font_descent_px: f32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub quad_width: f32,
    pub quad_height: f32,
}

/// Pixels across the original box's height: enough for crisp letters at the sizes signs are read at.
const BOX_PIXELS: f32 = 72.0;
/// The original letters' height against their box's: a run's box is [`crate::runs::RUN_HEIGHT`] letters high.
const LETTERS_IN_BOX: f32 = 1.0 / crate::runs::RUN_HEIGHT;
/// The smallest letters against the original's, before the box grows.
const SMALLEST: f32 = 0.75;
/// How much longer than the original the box may grow before the translation takes two lines.
const LONGER: f32 = 2.2;
/// A wrapped translation can occupy two source rows at most.
const WORLD_ROWS: f32 = 2.0;
/// Widest texture.
const MOST_PIXELS: f32 = 2048.0;

pub struct Painter {
    ctx: egui::Context,
}

fn ink_inset(width: f32, height: f32, leading: f32, text_width: f32, world: bool) -> f32 {
    let edge = if world { 0.10 } else { 0.36 };
    (height * edge).min((width - leading - text_width) * 0.5).max(0.)
}

/// A galley of more than one row.
fn wrapped(g: &egui::Galley) -> bool {
    g.rows.len() > 1
}

fn world_box_pixels(width: f32, height: f32) -> f32 {
    // Reserve room for a translation to grow while retaining the whole source
    // aspect, even for a banner wider than the texture limit at 72 pixels high.
    BOX_PIXELS.min(MOST_PIXELS * height.max(1e-4) / (LONGER * width.max(1e-4))).max(1.0)
}

impl Painted {
    /// Scale a cached texture to today's source measurement. SteamVR takes a width
    /// and derives height from texture aspect, so both limits need one uniform scale.
    pub(crate) fn world_size(&self, width: f32, height: f32) -> [f32; 2] {
        let pixel = (height / world_box_pixels(width, height)).max(width / self.width as f32).max(height / self.height as f32)
            .min(if self.font_descent_px>0. || width >= height { f32::INFINITY } else { width * LONGER / self.width as f32 }).min(height * WORLD_ROWS / self.height as f32);
        [self.width as f32 * pixel, self.height as f32 * pixel]
    }
}

impl Default for Painter {
    fn default() -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        // egui has no fonts to measure with before a first frame. Its atlas goes to each picture's painter whole
        // ([`Painter::draw`]), so what this frame changed is not needed.
        let mut first = ctx.run_ui(egui::RawInput::default(), |_| {});
        first.textures_delta.clear();
        Self { ctx }
    }
}

/// The colour to write in: the original's text colour, unless it would not read on the background (then black or white).
pub fn text_colour(c: Colours) -> [u8; 3] {
    let lum = |c: [u8; 3]| {
        let f = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
    };
    let contrast = |a: [u8; 3], b: [u8; 3]| {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    };
    if contrast(c.text, c.background) >= 3.0 {
        c.text
    } else if contrast([0; 3], c.background) > contrast([255; 3], c.background) {
        [16, 16, 16]
    } else {
        [250, 250, 250]
    }
}

impl Painter {
    /// `text` over a box of `width` x `height` metres coloured as `colours` say.
    pub fn paint(&mut self, text: &str, colours: Colours, width: f32, height: f32) -> Painted {
        self.paint_with_letters(text, colours, width, height, None, width, 0.)
    }

    /// `room`: how long the label may be (metres from the source's start) before it covers the next line on its row.
    pub(crate) fn paint_world(&mut self, text: &str, colours: Colours, width: f32, height: f32, room: f32, leading: f32) -> Painted {
        // On a vertical run each source letter is at most one column wide.
        // Using the height of the whole column made a single Latin glyph fill it.
        self.paint_with_letters(text, colours, width, height, Some((width / height.max(1e-4)).min(1.0)), room, leading)
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_with_letters(&mut self, text: &str, colours: Colours, width: f32, height: f32, world_letters: Option<f32>, room: f32, leading: f32) -> Painted {
        let box_h = if world_letters.is_some() { world_box_pixels(width, height) } else { BOX_PIXELS };
        let px_per_m = box_h / height.max(1e-4);
        let box_w = (width * px_per_m).max(8.0);
        let ink = text_colour(colours);
        let ink32 = egui::Color32::from_rgb(ink[0], ink[1], ink[2]);
        // Letters as tall as the original's, never taller: a font's size is about its CJK letters' height, Latin
        // capitals are seven tenths of it.
        let letter_height = (box_h * LETTERS_IN_BOX * world_letters.unwrap_or(1.0)).max(1.0);
        let family = orbiters_ui::fonts::family(500.0);
        let layout = |ctx: &egui::Context, size: f32, wrap: f32| ctx.fonts_mut(|f| f.layout(text.to_string(), egui::FontId::new(size, family.clone()), ink32, wrap));
        // Twice: letters of a script not drawn before open their font on the first layout.
        let first = layout(&self.ctx, letter_height, f32::INFINITY);
        // A Latin capital occupies only part of its font's em. Match the actual
        // painted strokes to the measured source ink height (on flat pictures too since batch 1209: English over a Japanese
        // line was set at the em of its letters, its capitals seven tenths of theirs, "a tiny size").
        let start = if first.mesh_bounds.height() > 0.0 {
            letter_height * (letter_height / first.mesh_bounds.height()).clamp(0.7, 1.7)
        } else { letter_height };
        let margin = box_h * 0.18;
        let (mut size, mut quad_w, mut quad_h) = (start, box_w, box_h);
        let mut wrap = f32::INFINITY;
        let fits = |g: &egui::Galley, w: f32, h: f32| g.size().x <= w - margin && (if world_letters.is_some() || !wrapped(g) { g.mesh_bounds.height() } else { g.size().y }) <= h;
        let mut galley = layout(&self.ctx, size, wrap);
        if world_letters.is_some() && width >= height {
            // Reserve the entire source even for a short translation. A longer one
            // has the row to its right up to the next source or the texture limit.
            let room_w = (room * px_per_m).min(MOST_PIXELS).max(box_w);
            quad_w = (galley.size().x + margin).clamp(box_w, room_w);
            while !fits(&galley, quad_w, quad_h) && size > 1.0 {
                size = (size * 0.94).max(1.0);
                galley = layout(&self.ctx, size, wrap);
            }
            let leading_px = (leading * px_per_m).floor().min((MOST_PIXELS - quad_w.ceil()).max(0.));
            let w = (quad_w.ceil() + leading_px).min(MOST_PIXELS) as u32;
            let h = quad_h.ceil() as u32;
            let rgba = self.draw(w, h, colours.background, &galley, ink32, true, leading_px, None);
            return Painted { font_descent_px: 0., top_extra_px: 0, leading_px: leading_px as u32, width: w, height: h, rgba, quad_width: w as f32 / px_per_m, quad_height: h as f32 / px_per_m };
        }
        if world_letters.is_some() && !fits(&galley, quad_w, quad_h) {
            // Text in the world keeps its words' height and runs on into the free room after them; its letters shrink
            // only where a longer label would cover the next line (orchestrator 2026-12-07: near17g's "Pens" and "Rain"
            // showed "Pensée" and "La pluie" at 60% of their words' height, fitted to the words' width).
            let room_w = (room * px_per_m).clamp(box_w, (box_w * LONGER).min(MOST_PIXELS));
            quad_w = (galley.size().x + margin).clamp(box_w, room_w);
        }
        while !fits(&galley, quad_w, quad_h) && size > start * SMALLEST {
            size *= 0.94;
            galley = layout(&self.ctx, size, wrap);
        }
        if !fits(&galley, quad_w, quad_h) {
            let needed = galley.size().x + margin;
            if needed <= box_w * LONGER {
                quad_w = needed;
            } else {
                // Two lines (or more), the box as long as it may grow and taller.
                quad_w = (box_w * LONGER).min(MOST_PIXELS);
                wrap = (quad_w - margin).max(1.0);
                galley = layout(&self.ctx, size, wrap);
                if world_letters.is_some() {
                    // Fit long text inside the bounded world cover. Shrinking
                    // the completed texture would reveal the word underneath.
                    while galley.size().y + margin > WORLD_ROWS * box_h && size > 1.0 {
                        size = (size * 0.88).max(1.0);
                        galley = layout(&self.ctx, size, wrap);
                    }
                }
                quad_h = quad_h.max(galley.size().y + margin);
                if world_letters.is_some() { quad_h = quad_h.min(WORLD_ROWS * box_h); }
            }
        }
        let (w, h) = (quad_w.min(MOST_PIXELS).ceil() as u32, quad_h.ceil() as u32);
        let rgba = self.draw(w, h, colours.background, &galley, ink32, world_letters.is_some() || !wrapped(&galley), 0., None);
        Painted { font_descent_px: 0., top_extra_px: 0, leading_px: 0, width: w, height: h, rgba, quad_width: w as f32 / px_per_m, quad_height: h as f32 / px_per_m }
    }

    fn draw(&mut self, w: u32, h: u32, background: [u8; 3], galley: &std::sync::Arc<egui::Galley>, ink: egui::Color32, centre_ink: bool, leading: f32, origin_y: Option<f32>) -> Vec<u8> {
        let mut painter = orbiters_ui::software::Software::new(w, h);
        let size = egui::vec2(w as f32, h as f32);
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
        let galley = galley.clone();
        let mut full = self.ctx.run_ui(input, |ui| {
            let p = ui.painter();
            // From the line's start, as the original was written (the box's padding before it), centred across.
            let centre = if centre_ink && galley.mesh_bounds.is_finite() { galley.mesh_bounds.center().y } else { galley.size().y * 0.5 };
            let at = egui::pos2(leading + ink_inset(size.x, size.y, leading, galley.size().x, centre_ink), origin_y.unwrap_or(size.y * 0.5 - centre));
            p.galley(at, galley.clone(), ink);
        });
        // A new painter has none of the fonts' atlas: the whole of it first (egui sends only what changed since its last
        // frame), then what this frame changed.
        let atlas = self.ctx.fonts(|f| f.image());
        let mut whole = egui::epaint::textures::TexturesDelta::default();
        whole.set.insert(egui::TextureId::default(), std::iter::once(egui::epaint::ImageDelta::full(atlas, egui::TextureOptions::LINEAR)).collect());
        painter.set_textures(&mut whole);
        painter.set_textures(&mut full.textures_delta);
        let primitives = self.ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        let text = painter.paint(&primitives, full.pixels_per_point, egui::Color32::TRANSPARENT).to_vec();
        painter.free_textures(&mut full.textures_delta);
        // The cover: the background colour, its edges fading over a few pixels into the surface, the text over it.
        let feather = (h as f32 * 0.06).max(2.0);
        let mut out = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let edge = (x as f32 + 0.5).min(w as f32 - x as f32 - 0.5).min(y as f32 + 0.5).min(h as f32 - y as f32 - 0.5);
                let a = (edge / feather).clamp(0.0, 1.0);
                let a = a * a * (3.0 - 2.0 * a);
                let i = ((y * w + x) * 4) as usize;
                let ta = text[i + 3] as f32 / 255.0;
                for c in 0..3 {
                    // Text over the background (the painter's text is premultiplied), the whole at the cover's alpha,
                    // straight: SteamVR takes overlay pictures as sRGB, and a premultiplied fading edge (colour × alpha)
                    // turns into a dark ring once linearised (sandbox, 2026-11-13: a thin dark outline round each cover).
                    let v = text[i + c] as f32 + background[c] as f32 * (1.0 - ta);
                    out[i + c] = v.round().clamp(0.0, 255.0) as u8;
                }
                out[i + 3] = (a * 255.0).round() as u8;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No frame: where the cover fades into the surface its colour is the surface's (VR sandbox, 2026-11-13: covers showed
    /// a thin dark outline).
    #[test]
    fn clear_leading_space_extends_only_background_for_short_and_long_translations() {
        let mut painter = Painter::default();
        let colours = Colours { background: [0; 3], text: [255; 3] };
        for word in ["A", "A considerably longer translation"] {
            let draw = |p: &mut Painter, lead| p.paint_world(word, colours, 0.30, 0.10, 2., lead);
            let original = draw(&mut painter, 0.);
            let guard = draw(&mut painter, 0.02);
            assert!(guard.leading_px > 0);
            assert_eq!(guard.width, original.width + guard.leading_px);
            assert_eq!(original.height, guard.height);
            for (row, padded) in original.rgba.chunks_exact(4 * original.width as usize)
                .zip(guard.rgba.chunks_exact(4 * guard.width as usize)) {
                let rgb = |p: &[u8]| p[0] > 128;
                assert!(row.chunks_exact(4).map(rgb).eq(padded.chunks_exact(4).skip(guard.leading_px as usize).map(rgb)));
            }
        }
    }

    #[test]
    fn the_covers_edge_is_the_surfaces_colour() {
        let mut p = Painter::default();
        let bg = [240u8, 200, 20];
        let c = Colours { background: bg, text: [10, 10, 10] };
        let painted = p.paint("West Gate", c, 0.30, 0.04);
        let (w, h) = (painted.width, painted.height);
        if let Ok(dir) = std::env::var("ORBITERS_TRANSLATE_STILLS") {
            let mut over = crate::picture::Picture::new(w + 40, h + 40, [bg[0], bg[1], bg[2], 255]);
            for y in 0..h {
                for x in 0..w {
                    let i = ((y * w + x) * 4) as usize;
                    let o = (((y + 20) * (w + 40) + x + 20) * 4) as usize;
                    let a = painted.rgba[i + 3] as f32 / 255.0;
                    for k in 0..3 {
                        over.rgba[o + k] = (painted.rgba[i + k] as f32 * a + over.rgba[o + k] as f32 * (1.0 - a)).round() as u8;
                    }
                }
            }
            over.save_png(&std::path::Path::new(&dir).join("cover-on-yellow.png")).ok();
        }
        for y in 0..h {
            for x in 0..w {
                let edge = x.min(w - 1 - x).min(y).min(h - 1 - y);
                let i = ((y * w + x) * 4) as usize;
                let a = painted.rgba[i + 3] as f32 / 255.0;
                if edge < 2 && a > 0.01 {
                    for k in 0..3 {
                        let straight = painted.rgba[i + k] as f32;
                        assert!((straight - bg[k] as f32).abs() < 30.0, "pixel ({x}, {y}) of {w} x {h}: {:?} at alpha {a}", &painted.rgba[i..i + 4]);
                    }
                }
            }
        }
    }

    #[test]
    fn even_a_column_or_a_cached_large_translation_fits_the_current_source() {
        let mut p = Painter::default();
        let c = Colours { background: [30;3], text: [230;3] };
        let texture = p.paint_world("An unexpectedly long translated phrase", c, 0.035, 0.24, f32::INFINITY, 0.0);
        for (w, h) in [(0.035, 0.24), (0.008, 0.04)] {
            let [width,height] = texture.world_size(w,h);
            assert!(width <= w * LONGER + 1e-6 && height <= h * WORLD_ROWS + 1e-6);
            assert!((width/height - texture.width as f32/texture.height as f32).abs() < 1e-5);
        }
    }

    /// near17g: "Pens" (0.24 x 0.115 m) read "Pensée" at 60% of the word's height. With free room after it the label keeps
    /// the word's letters and runs on; with the next line just after the word it stays the word's length (smaller letters).
    #[test]
    fn a_longer_translation_runs_into_free_room_before_its_letters_shrink() {
        let mut p = Painter::default();
        let c = Colours { background: [20, 30, 60], text: [230; 3] };
        let (w, h) = (0.24, 0.115);
        let free = p.paint_world("Pensée", c, w, h, f32::INFINITY, 0.0);
        let tight = p.paint_world("Pensée", c, w, h, w, 0.0);
        let [free_w, free_h] = free.world_size(w, h);
        let [tight_w, tight_h] = tight.world_size(w, h);
        assert!((free_h - h).abs() < 0.01 * h && (tight_h - h).abs() < 0.01 * h, "{free_h} {tight_h}");
        assert!(free_w > w * 1.05 && free_w <= w * LONGER, "free room: {free_w}");
        // (Below the smallest letters the label still grows a little: covering the next line's start beats cut words.)
        assert!(tight_w < free_w * 0.95, "the next line right after: {tight_w} against {free_w}");
        // The letters: ink rows in the free label span more of its height than in the tight one.
        let ink_rows = |t: &Painted| (0..t.height).filter(|&y| (0..t.width).any(|x| t.rgba[((y * t.width + x) * 4) as usize] > 180)).count() as f32 / t.height as f32;
        assert!(ink_rows(&free) > ink_rows(&tight) * 1.15, "{} vs {}", ink_rows(&free), ink_rows(&tight));
    }

    #[test]
    #[ignore = "requires the recorded near17m before/after stereo patches"]
    fn near17m_rain_records_the_previous_whole_ink_fit_in_both_eyes_at_rest() {
        use crate::picture::Picture;
        // A half-contrast stroke relative to the median background. The same
        // definition applies to white translated ink and the source's blue ink.
        fn ink_height(pic: &Picture) -> usize {
            let background: [i32;3] = std::array::from_fn(|k| {
                let mut values: Vec<_> = pic.rgba.chunks_exact(4).map(|p| p[k]).collect();
                let mid=values.len()/2;
                i32::from(*values.select_nth_unstable(mid).1)
            });
            let delta = |p: &[u8]| (0..3).map(|k|(i32::from(p[k])-background[k]).pow(2)).sum::<i32>();
            let peak=pic.rgba.chunks_exact(4).map(delta).max().unwrap();
            let rows: Vec<_>=pic.rgba.chunks_exact(pic.width as usize*4).enumerate()
                .filter_map(|(y,row)| row.chunks_exact(4).any(|p| 4*delta(p)>=peak).then_some(y)).collect();
            rows.last().unwrap()-rows.first().unwrap()+1
        }
        let root=std::path::PathBuf::from(std::env::var_os("ORBITERS_NEAR17M_PATCHES").unwrap());
        for stamp in [27062349,98734648,183405166,222416268,288124686] {
            let load=|side: &str| Picture::load_png(&root.join(format!("46248-{stamp}-8-{side}.png"))).unwrap();
            for eye in ["left","right"] {
                let source=ink_height(&load(&format!("after-{eye}")));
                let paint=ink_height(&load(&format!("before-{eye}")));
                println!("Rain {stamp} {eye}: source {source}, translation {paint} px");
                assert!(paint.abs_diff(source)<=1);
            }
            assert_eq!(ink_height(&load("submitted-paint")),48);
        }

    }

    #[test]
    fn unreadable_colours_turn_black_or_white() {
        assert_eq!(text_colour(Colours { background: [240, 240, 240], text: [20, 30, 40] }), [20, 30, 40]);
        assert_eq!(text_colour(Colours { background: [240, 240, 240], text: [220, 220, 220] }), [16, 16, 16]);
        assert_eq!(text_colour(Colours { background: [20, 20, 30], text: [40, 40, 40] }), [250, 250, 250]);
    }

    #[test]
    fn a_long_translation_or_a_wide_banner_still_covers_its_whole_source() {
        let mut p = Painter::default();
        let c = Colours { background: [0;3], text: [255;3] };
        for (w,h) in [(0.035,0.24),(4.5,0.04)] {
            let texture = p.paint_world("Many more words than the original inscription", c, w, h, f32::INFINITY, 0.0);
            let [qw,qh] = texture.world_size(w,h);
            assert!(qw + 1e-5 >= w && qh + 1e-5 >= h, "source {w} x {h}, cover {qw} x {qh}");
        }
    }

    #[test]
    fn a_long_translation_grows_its_box_and_short_ones_keep_it() {
        let mut p = Painter::default();
        let c = Colours { background: [235, 228, 210], text: [20, 20, 20] };
        let short = p.paint("Exit", c, 0.3, 0.05);
        assert!((short.quad_width - 0.3).abs() < 0.01 && (short.quad_height - 0.05).abs() < 0.001, "{short:?}");
        assert_eq!(short.rgba.len() as u32, short.width * short.height * 4);
        let long = p.paint("Authorized personnel only beyond this point, thank you for your understanding and patience today", c, 0.3, 0.05);
        assert!(long.quad_width > 0.3 && long.quad_width <= 0.3 * LONGER + 0.01, "{}", long.quad_width);
        assert!(long.quad_height > 0.05, "two lines");
        // The middle is opaque background or ink, the edge fades out.
        let mid = ((short.height / 2 * short.width + 2) * 4) as usize;
        assert!(short.rgba[mid + 3] < 200, "edges fade");
        let centre = ((short.height / 2 * short.width + short.width / 2) * 4 + 3) as usize;
        assert_eq!(short.rgba[centre], 255);
    }
}
