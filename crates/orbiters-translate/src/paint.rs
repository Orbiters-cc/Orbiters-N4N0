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
/// What a cover may give up above or below, in its box's heights, where the box of another line lies on its own: the letters stay covered.
pub(crate) const OVER_LETTERS: f32 = 0.35;
/// How much longer than the original the box may grow before the translation takes two lines.
pub(crate) const LONGER: f32 = 2.2;
/// A wrapped translation can occupy two source rows at most.
const WORLD_ROWS: f32 = 2.0;
/// Widest texture.
const MOST_PIXELS: f32 = 2048.0;

/// How far round a line's box, in its own heights, its surface goes on with nothing else on it ([`crate::pipeline::clear_room`]), less what its neighbours need.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub left: f32,
    pub right: f32,
    pub above: f32,
    pub below: f32,
}

impl Room {
    /// As much as a translation may take ([`LONGER`]).
    pub const ANY: Self = Self { left: f32::INFINITY, right: f32::INFINITY, above: f32::INFINITY, below: f32::INFINITY };

    pub(crate) fn each(self, other: Self, of: fn(f32, f32) -> f32) -> Self {
        Self { left: of(self.left, other.left), right: of(self.right, other.right), above: of(self.above, other.above), below: of(self.below, other.below) }
    }

    /// Whether `other` lies within it, give or take `by`.
    pub(crate) fn holds(self, other: Self, by: f32) -> bool {
        other.left <= self.left + by && other.right <= self.right + by && other.above <= self.above + by && other.below <= self.below + by
    }

    fn high(self) -> f32 {
        1.0 + self.above + self.below
    }
}

/// A flat picture's translation painted within the room round its line.
pub struct Fitted {
    pub picture: Painted,
    /// What it takes of the room round its line.
    pub taken: Room,
    /// Its letters are as large as they would be with all the room there is.
    pub full: bool,
}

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
    /// `text` over a box of `width` x `height` metres coloured as `colours` say, with all the room it asks for round it.
    pub fn paint(&mut self, text: &str, colours: Colours, width: f32, height: f32) -> Painted {
        self.paint_within(text, colours, width, height, &[Room::ANY]).picture
    }

    /// The same within the room there is: `rooms` are the rectangles free round the box (one that is long, one that is high), and the translation goes where its letters
    /// come out largest. In its own box first, its letters down to [`SMALLEST`]; then on into the room beside it; then on rows between words; then smaller, for as long as it
    /// takes: it never leaves the room. (Less than none above or below: another line's box lies on this one's, which gives up as much there.)
    pub fn paint_within(&mut self, text: &str, colours: Colours, width: f32, height: f32, rooms: &[Room]) -> Fitted {
        let px_per_m = BOX_PIXELS / height.max(1e-4);
        let box_w = (width * px_per_m).clamp(8.0, MOST_PIXELS);
        let ink = text_colour(colours);
        let ink = egui::Color32::from_rgb(ink[0], ink[1], ink[2]);
        let family = orbiters_ui::fonts::family(500.0);
        let ctx = self.ctx.clone();
        let layout = |size: f32, wrap: f32| ctx.fonts_mut(|f| f.layout(text.to_string(), egui::FontId::new(size, family.clone()), ink, wrap));
        // Letters as tall as the original's, never taller. A Latin capital takes only part of its font's em: the strokes painted match the original's (batch 1209:
        // English over a Japanese line was set at the em of its letters, its capitals seven tenths of theirs, "a tiny size"). (Twice: letters of a script not drawn
        // before open their font on the first layout.)
        let letters = BOX_PIXELS * LETTERS_IN_BOX;
        let first = layout(letters, f32::INFINITY).mesh_bounds.height();
        let start = if first > 0.0 { letters * (letters / first).clamp(0.7, 1.7) } else { letters };
        let margin = BOX_PIXELS * 0.18;
        // Its own box, less what it gives up to its neighbours.
        let least = |of: fn(&Room) -> f32| rooms.iter().map(of).fold(0.0, f32::min).max(-OVER_LETTERS);
        let own = Room { left: 0.0, right: 0.0, above: least(|r| r.above), below: least(|r| r.below) };
        let row_h = own.high() * BOX_PIXELS;
        // (its edges fade, and lie under its neighbours' there)
        let fading = if row_h < BOX_PIXELS { 0.1 * BOX_PIXELS } else { 0.0 };
        let one_row = |size: f32, w: f32| {
            let g = layout(size, f32::INFINITY);
            (g.size().x <= w - margin && g.mesh_bounds.height() <= row_h - fading).then_some(g)
        };
        let smaller = |size: f32| (size * 0.94).max(1.0);
        // In its own box.
        let mut size = start;
        let mut fit = one_row(size, box_w).map(|g| (g, size, own));
        while fit.is_none() && size > start * SMALLEST {
            size = smaller(size);
            fit = one_row(size, box_w).map(|g| (g, size, own));
        }
        let most = size;
        if fit.is_none() {
            // Rows part between words, never inside one (batch 1209: "運営" on Enzo's board showed "Manageme" over "nt"): a word longer than a row makes the letters
            // smaller until it fits on one. Japanese and Chinese write no spaces and part anywhere.
            let unspaced = |w: &&str| w.chars().any(|c| matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0xFF66..=0xFF9F));
            let widest = |size: f32| {
                text.split_whitespace().filter(|w| !unspaced(w)).map(|w| ctx.fonts_mut(|f| f.layout_no_wrap(w.to_string(), egui::FontId::new(size, family.clone()), ink)).size().x).fold(0.0, f32::max)
            };
            for room in rooms {
                let room_w = ((room.left + room.right) * BOX_PIXELS + box_w).min(box_w * LONGER).min(MOST_PIXELS);
                let room_h = room.high() * BOX_PIXELS;
                let mut size = most;
                let (g, size) = loop {
                    if let Some(g) = one_row(size, room_w) {
                        break (g, size);
                    }
                    let wrap = (room_w - margin).max(1.0);
                    let g = layout(size, wrap);
                    if widest(size) <= wrap && (wrapped(&g) && g.size().y + margin <= room_h || size <= 1.0) {
                        break (g, size);
                    }
                    if size <= 1.0 {
                        break (g, size);
                    }
                    size = smaller(size);
                };
                if fit.as_ref().is_none_or(|f| size > f.1 * 1.001) {
                    fit = Some((g, size, *room));
                }
            }
        }
        let (galley, size, room) = fit.unwrap_or_else(|| (layout(size, f32::INFINITY), size, own));
        let quad_w = (galley.size().x + margin).max(box_w).min(MOST_PIXELS);
        let quad_h = if wrapped(&galley) { (galley.size().y + margin).max(row_h) } else { row_h };
        // On both sides as far as there is room on both, the rest where there is more.
        let share = |more: f32, before: f32, after: f32| {
            let first = (0.5 * more).max(more - after).min(before).max(0.0);
            (first, (more - first).max(0.0))
        };
        let (left, right) = share((quad_w - box_w).max(0.0) / BOX_PIXELS, room.left, room.right);
        let (above, below) = share((quad_h - row_h).max(0.0) / BOX_PIXELS, room.above - own.above, room.below - own.below);
        let (above, below) = (own.above + above, own.below + below);
        let (w, h) = (quad_w.ceil() as u32, quad_h.ceil() as u32);
        let rgba = self.draw(w, h, colours.background, &galley, ink, !wrapped(&galley), 0., None);
        let picture = Painted { font_descent_px: 0., top_extra_px: 0, leading_px: 0, width: w, height: h, rgba, quad_width: w as f32 / px_per_m, quad_height: h as f32 / px_per_m };
        Fitted { picture, taken: Room { left, right, above, below }, full: size >= most * 0.999 }
    }

    /// `room`: how long the label may be (metres from the source's start) before it covers the next line on its row.
    pub(crate) fn paint_world(&mut self, text: &str, colours: Colours, width: f32, height: f32, room: f32, leading: f32, em: Option<f32>) -> Painted {
        // On a vertical run each source letter is at most one column wide.
        // Using the height of the whole column made a single Latin glyph fill it.
        let world_letters = (width / height.max(1e-4)).min(1.0);
        let box_h = world_box_pixels(width, height);
        let px_per_m = box_h / height.max(1e-4);
        let box_w = (width * px_per_m).max(8.0);
        let ink = text_colour(colours);
        let ink32 = egui::Color32::from_rgb(ink[0], ink[1], ink[2]);
        // Letters as tall as the original's, never taller: a font's size is about its CJK letters' height, Latin
        // capitals are seven tenths of it.
        let letter_height = (box_h * LETTERS_IN_BOX * world_letters).max(1.0);
        let family = orbiters_ui::fonts::family(500.0);
        let layout = |ctx: &egui::Context, size: f32, wrap: f32| ctx.fonts_mut(|f| f.layout(text.to_string(), egui::FontId::new(size, family.clone()), ink32, wrap));
        // Twice: letters of a script not drawn before open their font on the first layout.
        let first = layout(&self.ctx, letter_height, f32::INFINITY);
        // A Latin capital occupies only part of its font's em. Match the actual
        // painted strokes to the measured source ink height.
        let start = if first.mesh_bounds.height() > 0.0 {
            letter_height * (letter_height / first.mesh_bounds.height()).clamp(0.7, 1.7)
        } else { letter_height };
        // (Never larger than the rows of its sign are written.)
        let start = em.map_or(start, |em| start.min(em * px_per_m)).max(1.0);
        let margin = box_h * 0.18;
        let (mut size, mut quad_w, mut quad_h) = (start, box_w, box_h);
        let mut wrap = f32::INFINITY;
        let fits = |g: &egui::Galley, w: f32, h: f32| g.size().x <= w - margin && g.mesh_bounds.height() <= h;
        let mut galley = layout(&self.ctx, size, wrap);
        if width >= height {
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
        if !fits(&galley, quad_w, quad_h) {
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
                // Fit long text inside the bounded world cover. Shrinking
                // the completed texture would reveal the word underneath.
                while galley.size().y + margin > WORLD_ROWS * box_h && size > 1.0 {
                    size = (size * 0.88).max(1.0);
                    galley = layout(&self.ctx, size, wrap);
                }
                quad_h = quad_h.max(galley.size().y + margin).min(WORLD_ROWS * box_h);
            }
        }
        let (w, h) = (quad_w.min(MOST_PIXELS).ceil() as u32, quad_h.ceil() as u32);
        let rgba = self.draw(w, h, colours.background, &galley, ink32, true, 0., None);
        Painted { font_descent_px: 0., top_extra_px: 0, leading_px: 0, width: w, height: h, rgba, quad_width: w as f32 / px_per_m, quad_height: h as f32 / px_per_m }
    }

    fn draw(&mut self, w: u32, h: u32, background: [u8; 3], galley: &std::sync::Arc<egui::Galley>, ink: egui::Color32, centre_ink: bool, leading: f32, origin_y: Option<f32>) -> Vec<u8> {
        let mut painter = orbiters_ui::software::Software::new(w, h);
        let size = egui::vec2(w as f32, h as f32);
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
        let galley = galley.clone();
        let mut full = self.ctx.run_ui(input, |ui| {
            let p = ui.painter();
            // Laid out again in this frame (batch 1209): fitting a translation lays it out at many sizes outside any frame, which fills
            // egui's font atlas, and a frame that starts with it nearly full makes a new one. A galley from before then points at glyphs
            // that are no longer there, and the cover came out with no words on it (two of the board's lines in a headset).
            let galley = p.layout_job((*galley.job).clone());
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

/// How much a line's baseline may rise or fall over its length (pixels) and still be drawn level: at least this, or
/// [`UPRIGHT_SHARE`] of the line's height.
pub const UPRIGHT_WITHIN_PX: f32 = 2.0;
pub const UPRIGHT_SHARE: f32 = 0.08;

/// The outline a line's cover is drawn along, from its corners as the view sees them (`[top left, top right, bottom
/// right, bottom left]`, pixels): `None` for a level line (drawn upright, as before), else a rectangle as long and as tall
/// as the line is seen, turned to its baseline. Only the baseline's slant is followed: a line read flat off the middle of
/// the view is placed facing the eye and comes back a trapezoid, sheared and narrower at one end, which drawn as it is
/// made level text look slanted (batch 1209, the flat board: "Nagisa Connect" in italics).
pub fn slanted_cover(outline: &[[f32; 2]; 4]) -> Option<[[f32; 2]; 4]> {
    let [tl, tr, br, bl] = *outline;
    let mid = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let apart = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let (left, right) = (mid(tl, bl), mid(tr, br));
    let (length, height) = (apart(left, right), 0.5 * (apart(tl, bl) + apart(tr, br)));
    if !(length > 1.0 && height > 0.0) || (right[1] - left[1]).abs() <= UPRIGHT_WITHIN_PX.max(UPRIGHT_SHARE * height) {
        return None;
    }
    let (c, s) = ((right[0] - left[0]) / length, (right[1] - left[1]) / length);
    let m = mid(left, right);
    let (along, across) = ([c * length / 2.0, s * length / 2.0], [-s * height / 2.0, c * height / 2.0]);
    let at = |a: f32, b: f32| [m[0] + a * along[0] + b * across[0], m[1] + a * along[1] + b * across[1]];
    Some([at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)])
}

/// Whether a line is drawn level ([`slanted_cover`]).
pub fn upright(outline: &[[f32; 2]; 4]) -> bool {
    slanted_cover(outline).is_none()
}

/// Batch 1209 (Enzo's board at an angle: a slanted line's translation was an upright box, its letters standing out
/// above one end and below the other): straight-alpha RGBA `w` x `h` drawn onto the outline `[top left, top right, bottom
/// right, bottom left]` (pixels; a line's corners as the view sees them, slanted, narrower at its far end), premultiplied,
/// clear outside it with a pixel's soft edge. Says the whole pixels it covers (left, top) and their size, with the picture.
pub fn on_outline(rgba: &[u8], w: u32, h: u32, outline: &[[f32; 2]; 4]) -> Option<([i32; 2], [u32; 2], Vec<u8>)> {
    if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize || outline.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let (lo, hi) = outline.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
    let (x0, y0) = (lo[0].floor(), lo[1].floor());
    let size = [((hi[0].ceil() - x0) as u32).max(1), ((hi[1].ceil() - y0) as u32).max(1)];
    if size[0] > 8192 || size[1] > 8192 {
        return None;
    }
    let corners = outline.map(|p| [(p[0] - x0) as f64, (p[1] - y0) as f64]);
    // The unit square (the picture) onto the outline as a projective map (Heckbert 1989), then back: each window pixel finds its place in the picture.
    let [p0, p1, p2, p3] = corners;
    let (dx1, dx2, dx3) = (p1[0] - p2[0], p3[0] - p2[0], p0[0] - p1[0] + p2[0] - p3[0]);
    let (dy1, dy2, dy3) = (p1[1] - p2[1], p3[1] - p2[1], p0[1] - p1[1] + p2[1] - p3[1]);
    let det = dx1 * dy2 - dx2 * dy1;
    let (g, hh) = if det.abs() < 1e-12 { (0.0, 0.0) } else { ((dx3 * dy2 - dx2 * dy3) / det, (dx1 * dy3 - dx3 * dy1) / det) };
    let m = [[p1[0] - p0[0] + g * p1[0], p3[0] - p0[0] + hh * p3[0], p0[0]], [p1[1] - p0[1] + g * p1[1], p3[1] - p0[1] + hh * p3[1], p0[1]], [g, hh, 1.0]];
    let inv = inverse3(m)?;
    // Signed distance inside each edge (pixels), for the soft edge: the outline's turn decides which side is in.
    let area: f64 = (0..4).map(|i| corners[i][0] * corners[(i + 1) % 4][1] - corners[(i + 1) % 4][0] * corners[i][1]).sum();
    if area.abs() < 1.0 {
        return None;
    }
    let edges: Vec<([f64; 2], [f64; 2], f64)> = (0..4)
        .map(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let len = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
            (a, [(b[0] - a[0]) / len, (b[1] - a[1]) / len], area.signum())
        })
        .collect();
    let at = |x: u32, y: u32| -> [f32; 4] {
        let i = ((y.min(h - 1) * w + x.min(w - 1)) * 4) as usize;
        let a = rgba[i + 3] as f32 / 255.0;
        [rgba[i] as f32 * a, rgba[i + 1] as f32 * a, rgba[i + 2] as f32 * a, rgba[i + 3] as f32]
    };
    let mut out = vec![0u8; (size[0] * size[1] * 4) as usize];
    for y in 0..size[1] {
        for x in 0..size[0] {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let cover: f64 = edges.iter().map(|(a, d, s)| (s * (d[0] * (py - a[1]) - d[1] * (px - a[0])) + 0.5).clamp(0.0, 1.0)).product();
            if cover <= 0.0 {
                continue;
            }
            let q = [inv[0][0] * px + inv[0][1] * py + inv[0][2], inv[1][0] * px + inv[1][1] * py + inv[1][2], inv[2][0] * px + inv[2][1] * py + inv[2][2]];
            if q[2].abs() < 1e-12 {
                continue;
            }
            let (u, v) = ((q[0] / q[2]).clamp(0.0, 1.0) as f32, (q[1] / q[2]).clamp(0.0, 1.0) as f32);
            let (fx, fy) = ((u * w as f32 - 0.5).max(0.0), (v * h as f32 - 0.5).max(0.0));
            let (sx, sy, tx, ty) = (fx.floor() as u32, fy.floor() as u32, fx.fract(), fy.fract());
            let (a, b, c, d) = (at(sx, sy), at(sx + 1, sy), at(sx, sy + 1), at(sx + 1, sy + 1));
            let o = ((y * size[0] + x) * 4) as usize;
            for k in 0..4 {
                let top = a[k] + (b[k] - a[k]) * tx;
                let bottom = c[k] + (d[k] - c[k]) * tx;
                out[o + k] = ((top + (bottom - top) * ty) * cover as f32).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Some(([x0 as i32, y0 as i32], size, out))
}

fn inverse3(m: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let c = |r: usize, k: usize| {
        let (r1, r2, k1, k2) = ((r + 1) % 3, (r + 2) % 3, (k + 1) % 3, (k + 2) % 3);
        m[r1][k1] * m[r2][k2] - m[r1][k2] * m[r2][k1]
    };
    let det = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    if det.abs() < 1e-12 {
        return None;
    }
    // The inverse is the cofactors' transpose over the determinant.
    Some([[c(0, 0) / det, c(1, 0) / det, c(2, 0) / det], [c(0, 1) / det, c(1, 1) / det, c(2, 1) / det], [c(0, 2) / det, c(1, 2) / det, c(2, 2) / det]])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Batch 1209: covers painted one after the other at many sizes (as a headset's lines are fitted) all carry their words, also after
    /// egui's font atlas filled and was made anew between the layout and the drawing.
    #[test]
    fn every_cover_has_its_words_after_the_font_atlas_is_made_anew() {
        let mut p = Painter::default();
        let c = Colours { background: [73, 61, 50], text: [242, 236, 226] };
        let words = |t: &Painted| t.rgba.chunks_exact(4).filter(|px| px[3] > 200 && px[0] > 140).count();
        for k in 0..120 {
            let height = 0.012 + 0.0007 * k as f32;
            let text = format!("Join the official group with the button below {k}");
            let world = p.paint_world(&text, c, 0.27, height, 0.4, 0.0, None);
            assert!(words(&world) > 50, "cover {k} in the world has no words");
            let flat = p.paint(&text, c, 0.27, height);
            assert!(words(&flat) > 50, "flat cover {k} has no words");
        }
    }

    /// Batch 1209: a picture drawn onto a slanted, narrowing outline fills it (its middle the picture's colour), is clear
    /// outside it, keeps its corners at the outline's corners, and is premultiplied.
    #[test]
    fn a_picture_drawn_along_a_slanted_outline_fills_it_and_nothing_else() {
        // Left half red, right half blue, opaque.
        let (w, h) = (40u32, 10u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [220, 20, 20, 255] } else { [20, 20, 220, 255] }).collect();
        // Rising to the right, its right end shorter (further).
        let outline = [[10.0, 30.0], [110.0, 10.0], [110.0, 26.0], [10.0, 52.0]];
        assert!(!upright(&outline));
        let ([x0, y0], size, out) = on_outline(&rgba, w, h, &outline).unwrap();
        assert_eq!([x0, y0], [10, 10]);
        assert_eq!(size, [100, 42]);
        let px = |x: f32, y: f32| {
            let i = (((y as i32 - y0) as u32 * size[0] + (x as i32 - x0) as u32) * 4) as usize;
            [out[i], out[i + 1], out[i + 2], out[i + 3]]
        };
        assert_eq!(px(20.0, 40.0)[3], 255, "inside near the left end");
        assert!(px(20.0, 40.0)[0] > 200, "the left half's red there");
        assert!(px(100.0, 20.0)[2] > 200, "the right half's blue near the right end");
        assert_eq!(px(60.0, 15.0)[3], 0, "above the slanted top edge (at 20 there): clear");
        assert_eq!(px(20.0, 26.0)[3], 0, "above the left end: clear");
        assert_eq!(px(105.0, 40.0)[3], 0, "below the right end: clear");
        assert!(out.chunks_exact(4).all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]), "premultiplied");
        assert!(upright(&[[0.0, 0.0], [50.0, 0.5], [50.4, 10.0], [0.3, 10.0]]), "a straight-on line stays an upright window");
    }

    /// No frame: where the cover fades into the surface its colour is the surface's (VR sandbox, 2026-11-13: covers showed
    /// a thin dark outline).
    #[test]
    fn clear_leading_space_extends_only_background_for_short_and_long_translations() {
        let mut painter = Painter::default();
        let colours = Colours { background: [0; 3], text: [255; 3] };
        for word in ["A", "A considerably longer translation"] {
            let draw = |p: &mut Painter, lead| p.paint_world(word, colours, 0.30, 0.10, 2., lead, None);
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
        let texture = p.paint_world("An unexpectedly long translated phrase", c, 0.035, 0.24, f32::INFINITY, 0.0, None);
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
        let free = p.paint_world("Pensée", c, w, h, f32::INFINITY, 0.0, None);
        let tight = p.paint_world("Pensée", c, w, h, w, 0.0, None);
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
            let texture = p.paint_world("Many more words than the original inscription", c, w, h, f32::INFINITY, 0.0, None);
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

    /// A flat picture's translation stays in the room round its line: letters as large as fit there, on one row or several, whichever side the room is on.
    #[test]
    fn a_translation_never_leaves_the_room_round_its_line() {
        let mut p = Painter::default();
        let c = Colours { background: [20; 3], text: [240; 3] };
        let none = Room { left: 0.0, right: 0.0, above: 0.0, below: 0.0 };
        for text in ["Management", "Follow the entire image change and implement.", "Contact us with Discord, since the author's account was suspended", "Exit"] {
            for (w, h) in [(0.30, 0.05), (0.10, 0.05), (0.06, 0.05)] {
                for rooms in [vec![none], vec![Room { right: 1.5, ..none }], vec![Room { below: 1.2, ..none }, Room { left: 0.4, right: 3.0, ..none }], vec![Room { left: 2.0, right: 0.2, above: 0.3, below: 0.3 }]] {
                    let f = p.paint_within(text, c, w, h, &rooms);
                    assert!(rooms.iter().any(|r| r.holds(f.taken, 0.03)), "{text:?} on {w} x {h} takes {:?} of {rooms:?}", f.taken);
                    assert!((f.picture.quad_width - w - (f.taken.left + f.taken.right) * h).abs() < 0.03 * h && (f.picture.quad_height - f.taken.high() * h).abs() < 0.03 * h, "its cover is its box and what it takes");
                }
            }
        }
        // With more room its letters are larger: they go where they come out largest.
        let tight = p.paint_within("Follow the entire image change", c, 0.1, 0.05, &[none]);
        let roomy = p.paint_within("Follow the entire image change", c, 0.1, 0.05, &[none, Room { below: 3.0, ..none }]);
        assert!(!tight.full && roomy.taken.below > 0.3, "{:?}", roomy.taken);
    }

    /// Batch 1209, Enzo's board: "運営" (two letters) translated "Management" showed "Manageme" over "nt". One word too long
    /// for its row is made smaller and stays whole on one row; words part between them.
    #[test]
    fn a_word_is_never_cut_between_rows() {
        let mut p = Painter::default();
        let c = Colours { background: [72, 60, 49], text: [242, 236, 226] };
        let word = p.paint("Management", c, 0.02, 0.02);
        assert!((word.quad_height - 0.02).abs() < 0.001, "one row: {word:?}");
        let words = p.paint("Planning and operations management team", c, 0.02, 0.02);
        assert!(words.quad_height > 0.02, "several words take two rows");
    }
}
