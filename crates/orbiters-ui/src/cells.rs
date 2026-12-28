//! The window's two themes made of cells (Settings, Appearance; batch 1260): **Pixel art**, big square pixels with stepped corners,
//! and **ASCII**, characters of one width. Unlike Retro ([`crate::retro`]) they keep the person's own colours and background.
//!
//! How a page becomes one, without knowing:
//!
//! - its corners are asked of [`crate::looks`] as ever, which gives [`stairs`] or none;
//! - the shared controls have a drawing of their own here ([`level`], [`switch`], [`shade`], [`icon`]);
//! - every box a page draws is gone over when its pass ends ([`finish`]): a light and a dark side in Pixel art, a border of
//!   `+`, `-` and `|` in ASCII.
//!
//! A shade is a dither: tiles of four by four pixels, or characters, by how much of them is inked ([`dither`]). It is never put
//! under words, which lie on flat colours whose contrast is checked as in the usual looks.
//!
//! Nothing here asks for a frame, and nothing here runs without one of the themes.

use crate::looks::{self, Art};
use crate::widgets::Variant;
use crate::{fonts, icons, paint, theme};
use egui::epaint::{CircleShape, RectShape, StrokeKind};
use egui::{pos2, vec2, Align2, Color32, ColorImage, Context, FontFamily, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, Vec2};
use skrifa::instance::{LocationRef, Size};
use skrifa::MetadataProvider;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// A pixel of Pixel art, in points.
pub const PIXEL: f32 = 3.0;
/// The height of a character that shades something, in points.
const CHARACTER: f32 = 13.0;

/// The theme of cells the window is drawn in, if it is one.
pub fn art() -> Option<Art> {
    match looks::now().theme {
        looks::Theme::Cells(art) => Some(art),
        _ => None,
    }
}

pub fn on() -> bool {
    art().is_some()
}

pub(crate) fn pixels() -> bool {
    art() == Some(Art::Pixels)
}

// ---------------------------------------------------------------------------------------------------- corners

/// How far a corner of `radius` reaches in whole pixels of Pixel art.
pub(crate) fn reach(radius: f32, limit: f32) -> f32 {
    let n = (radius.min(limit) / PIXEL).floor().min(64.0);
    // (Of one pixel no step can be made.)
    if n < 2.0 { 0.0 } else { n * PIXEL }
}

/// A corner's steps, from its end on the vertical side to its end on the horizontal one: how far in each point lies, in
/// points. `r` is whole pixels ([`reach`]).
pub(crate) fn stairs(r: f32) -> Vec<Vec2> {
    let n = (r / PIXEL).round().max(0.0) as usize;
    let round = |row: usize| {
        let (n, up) = (n as f32, n as f32 - row as f32 - 0.5);
        (n - (n * n - up * up).max(0.0).sqrt()).round()
    };
    let mut points: Vec<Vec2> = Vec::with_capacity(2 * n);
    for row in (0..n).rev() {
        let x = round(row);
        // (Rows that are as far in as the one before are the same side.)
        if points.last().is_some_and(|p| p.x == x * PIXEL) {
            points.pop();
        } else {
            points.push(vec2(x, row as f32 + 1.0) * PIXEL);
        }
        points.push(vec2(x, row as f32) * PIXEL);
    }
    points
}

// ---------------------------------------------------------------------------------------------------- shades

/// The tiles a shade is made of, from none inked to all of it, side by side in one picture.
struct Tiles {
    art: Art,
    ppp: f32,
    texture: TextureHandle,
    count: usize,
    size: Vec2,
}

/// The order in which the sixteen pixels of a tile are inked.
const BAYER: [usize; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

fn tiles(ctx: &Context, art: Art) -> Arc<Tiles> {
    let ppp = ctx.pixels_per_point();
    let id = egui::Id::unique(match art {
        Art::Pixels => "orbiters-cells-pixels",
        Art::Ascii => "orbiters-cells-characters",
    });
    if let Some(t) = ctx.data(|d| d.get_temp::<Arc<Tiles>>(id)).filter(|t| t.ppp == ppp) {
        return t;
    }
    let made = match art {
        Art::Pixels => {
            let mut image = ColorImage::filled([17 * 4, 4], Color32::TRANSPARENT);
            for level in 0..17 {
                for (i, first) in BAYER.iter().enumerate() {
                    if *first < level {
                        image.pixels[i / 4 * 17 * 4 + level * 4 + i % 4] = Color32::WHITE;
                    }
                }
            }
            let texture = ctx.load_texture("cells", image, egui::TextureOptions::NEAREST); // i18n: not shown (a texture's name)
            Tiles { art, ppp, texture, count: 17, size: Vec2::splat(4.0 * whole(PIXEL, ppp)) }
        }
        Art::Ascii => {
            let (levels, count) = crate::background::characters();
            // (The drawing nearest above the size it is seen at.)
            let tall = CHARACTER * ppp;
            let (w, h, bytes) = levels.iter().rev().find(|l| l.1 as f32 >= tall).unwrap_or(&levels[0]);
            let image = ColorImage::new([*w, *h], bytes.iter().map(|v| Color32::from_white_alpha(*v)).collect());
            let texture = ctx.load_texture("cells", image, egui::TextureOptions::LINEAR); // i18n: not shown (a texture's name)
            let aspect = *w as f32 / crate::background::CHARACTER_COLUMNS as f32 / *h as f32;
            Tiles { art, ppp, texture, count, size: vec2(whole(CHARACTER * aspect, ppp), whole(CHARACTER, ppp)) }
        }
    };
    let made = Arc::new(made);
    ctx.data_mut(|d| d.insert_temp(id, made.clone()));
    made
}

impl Tiles {
    fn mesh(&self) -> Mesh {
        Mesh::with_texture(self.texture.id())
    }

    /// The tile inked by `level` (0 to 1) at `at`, no more of it than lies in `within`.
    fn put(&self, mesh: &mut Mesh, at: Rect, within: Rect, level: f32, color: Color32) {
        let i = (level.clamp(0.0, 1.0) * (self.count - 1) as f32).round() as usize;
        let seen = at.intersect(within);
        if i == 0 || !seen.is_positive() || mesh.vertices.len() > 60_000 {
            return;
        }
        let across = match self.art {
            Art::Pixels => self.count,
            Art::Ascii => crate::background::CHARACTER_COLUMNS,
        } as f32;
        let part = |p: Pos2| {
            let t = (p - at.min) / at.size();
            pos2((i as f32 + t.x) / across, t.y)
        };
        mesh.add_rect_with_uv(seen, Rect::from_min_max(part(seen.min), part(seen.max)), color);
    }
}

/// A shade over `rect`: how much of it is inked with `color` where, 0 to 1. Only what lies `inside` is drawn: whole characters, and
/// pixels up to a stepped corner.
pub fn dither(painter: &Painter, rect: Rect, color: Color32, inside: impl Fn(Pos2) -> bool, level: impl Fn(Pos2) -> f32) {
    let Some(art) = art() else { return };
    let seen = rect.intersect(painter.clip_rect());
    if !seen.is_positive() || color.a() == 0 {
        return;
    }
    let tiles = tiles(painter.ctx(), art);
    let rect = snapped(rect, tiles.ppp);
    let mut mesh = tiles.mesh();
    let from = ((seen.min - rect.min).max(Vec2::ZERO) / tiles.size).floor();
    let mut y = rect.top() + from.y * tiles.size.y;
    while y < seen.bottom() {
        let mut x = rect.left() + from.x * tiles.size.x;
        while x < seen.right() {
            let tile = Rect::from_min_size(pos2(x, y), tiles.size);
            let part = tile.intersect(rect).shrink(0.5);
            if [part.left_top(), part.right_top(), part.left_bottom(), part.right_bottom()].into_iter().all(&inside) {
                tiles.put(&mut mesh, tile, rect, level(part.center()), color);
            } else if art == Art::Pixels {
                // (A corner's steps are a pixel wide: the tile's pixels that lie inside.)
                let pixel = tiles.size / 4.0;
                for i in 0..16 {
                    let one = Rect::from_min_size(tile.min + pixel * vec2((i % 4) as f32, (i / 4) as f32), pixel).intersect(rect);
                    if one.is_positive() && inside(one.center()) {
                        tiles.put(&mut mesh, tile, one, level(part.center()), color);
                    }
                }
            }
            x += tiles.size.x;
        }
        y += tiles.size.y;
    }
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

/// A gradient between two colours inside `points`: the first one flat, and the second dithered over it.
pub(crate) fn gradient(painter: &Painter, points: &[Pos2], [first, second]: [Color32; 2], share: impl Fn(Pos2) -> f32) {
    paint::fill_convex(painter, points, |_| first);
    dither(painter, Rect::from_points(points), second, |p| holds(points, p), share);
}

/// Whether the polygon `points` holds `p`.
fn holds(points: &[Pos2], p: Pos2) -> bool {
    let mut within = false;
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            within = !within;
        }
    }
    within
}

// ---------------------------------------------------------------------------------------------------- controls

/// A box as the theme has it, at once: for a picture of the theme in a window that is in another, whose boxes are not gone over.
pub fn boxed(p: &Painter, rect: Rect, radius: f32, fill: Color32, stroke: Stroke) {
    let Some(art) = art() else { return };
    let shape = RectShape::new(rect, theme::radius(radius), fill, stroke, StrokeKind::Inside);
    let pass = Pass { art, ppp: p.ctx().pixels_per_point(), clip: p.clip_rect(), kept: &[] };
    p.add(pass.rect(&shape).unwrap_or(Shape::Rect(shape)));
}

/// How full something is: a bar that ends in a dither, or a row of characters.
pub fn level(p: &Painter, r: Rect, f: f32, color: Color32) {
    let Some(art) = art() else { return };
    let (f, ppp) = (f.clamp(0.0, 1.0), p.ctx().pixels_per_point());
    match art {
        Art::Pixels => {
            let r = snapped(r, ppp);
            p.rect_filled(r, 0.0, theme::white(0.09));
            if f <= 0.0 {
                return;
            }
            let pixel = whole(PIXEL, ppp);
            let end = r.left() + ((r.width() * f / pixel).round().max(1.0) * pixel).min(r.width());
            // (A full one has no end.)
            let flat = if f >= 1.0 { end } else { (end - 4.0 * pixel).max(r.left()) };
            p.rect_filled(Rect::from_min_max(r.min, pos2(flat, r.bottom())), 0.0, color);
            dither(p, Rect::from_min_max(pos2(flat, r.top()), pos2(end, r.bottom())), color, |_| true, |_| 0.6);
        }
        Art::Ascii => {
            let tiles = tiles(p.ctx(), art);
            let n = (r.width() / tiles.size.x).floor().max(1.0);
            // (They fill the width whatever it is.)
            let step = r.width() / n;
            let top = whole(r.center().y - tiles.size.y * 0.5, ppp);
            let mut mesh = tiles.mesh();
            for i in 0..n as usize {
                let tile = Rect::from_min_size(pos2(r.left() + i as f32 * step + (step - tiles.size.x) * 0.5, top), tiles.size);
                let lit = (f * n - i as f32).clamp(0.0, 1.0);
                if lit > 0.05 {
                    tiles.put(&mut mesh, tile, tile, 0.35 + 0.65 * lit, color);
                } else {
                    tiles.put(&mut mesh, tile, tile, FAINT, theme::fg_4());
                }
            }
            p.add(Shape::mesh(mesh));
        }
    }
}

/// The level of the faintest characters: a dot.
const FAINT: f32 = 0.12;

/// The handle of a slider at `c`, `hover` 0 to 1.
pub(crate) fn handle(p: &Painter, c: Pos2, hover: f32) {
    let size = if pixels() { vec2(4.0 * PIXEL, 6.0 * PIXEL) } else { vec2(7.0, 18.0) };
    let r = snapped(Rect::from_center_size(c, size), p.ctx().pixels_per_point());
    p.rect_filled(r.expand(1.0), 0.0, theme::ink_950());
    p.rect_filled(r, 0.0, theme::mix(theme::fg(), theme::accent_hover(), hover * 0.5));
}

/// A switch: its slot, lit by `lit`, and its block `at` 0 to 1 along it.
pub fn switch(p: &Painter, slot: Rect, at: f32, lit: f32) {
    let ppp = p.ctx().pixels_per_point();
    let slot = snapped(slot, ppp);
    let side = slot.height() - 2.0 * PIXEL;
    let left = slot.left() + PIXEL + at * (slot.width() - 2.0 * PIXEL - side);
    // (In steps of a pixel.)
    let left = if pixels() { slot.left() + ((left - slot.left()) / PIXEL).round() * PIXEL } else { left };
    let block = Rect::from_min_size(pos2(left, slot.top() + PIXEL), Vec2::splat(side));
    if pixels() {
        p.rect_filled(slot, theme::radius(2.0 * PIXEL), theme::mix(theme::ink_600(), theme::accent(), lit));
        p.rect_filled(block, theme::radius(2.0 * PIXEL), Color32::WHITE);
        return;
    }
    p.rect_filled(slot, 0.0, theme::ink_750());
    let line = theme::mix(theme::fg_4(), theme::accent(), lit);
    p.rect_stroke(slot, 0.0, Stroke::new(1.0, line), StrokeKind::Inside);
    let tiles = tiles(p.ctx(), Art::Ascii);
    let mut mesh = tiles.mesh();
    for (free, level) in [(Rect::from_min_max(slot.min, pos2(block.left(), slot.bottom())), 0.5), (Rect::from_min_max(pos2(block.right(), slot.top()), slot.max), FAINT)] {
        let n = ((free.width() - 4.0) / tiles.size.x).floor().max(0.0) as usize;
        for i in 0..n {
            let x = free.center().x + (i as f32 - n as f32 * 0.5) * tiles.size.x;
            let tile = Rect::from_min_size(pos2(x, slot.center().y - tiles.size.y * 0.5), tiles.size);
            tiles.put(&mut mesh, tile, tile, level, line);
        }
    }
    p.add(Shape::mesh(mesh));
    p.rect_filled(block, 0.0, theme::mix(theme::fg_3(), theme::accent(), lit));
}

/// What a button's box has over its flat colour in Pixel art: a dithered shade along its foot, below its words.
pub(crate) fn shade(p: &Painter, r: Rect, variant: Variant) {
    if !pixels() || !matches!(variant, Variant::Primary | Variant::Stop) || r.height() < 32.0 {
        return;
    }
    let foot = Rect::from_min_max(pos2(r.left() + 3.0 * PIXEL, r.bottom() - 3.0 * PIXEL), pos2(r.right() - 3.0 * PIXEL, r.bottom() - PIXEL));
    dither(p, foot, theme::black(0.3), |_| true, |_| 0.5);
}

/// The shadow of a window over the page in Pixel art: a dither at its right and under it.
pub(crate) fn shadow(p: &Painter, r: Rect, color: Color32) {
    if !pixels() || r.width().min(r.height()) < 40.0 {
        return;
    }
    let by = 4.0 * PIXEL;
    for part in [Rect::from_min_max(pos2(r.right(), r.top() + by), pos2(r.right() + by, r.bottom())), Rect::from_min_max(pos2(r.left() + by, r.bottom()), r.max + Vec2::splat(by))] {
        dither(p, part, color.to_opaque(), |_| true, |_| 0.5);
    }
}

/// The characters that say what an icon says.
const SAID: [(&str, &str); 14] = [
    (icons::X, "x"),
    (icons::PLUS, "+"),
    (icons::MINUS, "-"),
    (icons::CARET_LEFT, "<"),
    (icons::CARET_RIGHT, ">"),
    (icons::CARET_DOWN, "v"),
    (icons::CARET_UP, "^"),
    (icons::ARROW_LEFT, "<-"),
    (icons::ARROW_RIGHT, "->"),
    (icons::DOTS_THREE, "..."),
    (icons::STAR, "*"),
    (icons::WARNING, "!"),
    (icons::INFO, "i"),
    (icons::LIST, "="),
];

type Runs = Arc<Vec<[f32; 3]>>;

thread_local! {
    /// The rows of pixels an icon is, by the glyph, its variant and how many pixels it is across.
    static ICONS: RefCell<HashMap<(char, bool, u32), Runs>> = RefCell::new(HashMap::new());
}

/// An icon as the theme has it; `false` where it is drawn as ever.
pub(crate) fn icon(p: &Painter, center: Pos2, glyph: &str, size: f32, filled: bool, color: Color32) -> bool {
    match art() {
        None => false,
        Some(Art::Ascii) => {
            let Some((_, said)) = SAID.iter().find(|(icon, _)| *icon == glyph) else { return false };
            let size = if said.len() > 1 { size * 0.8 } else { size };
            p.text(center, Align2::CENTER_CENTER, said, FontId::new(size, FontFamily::Monospace), color);
            true
        }
        Some(Art::Pixels) => {
            let ppp = p.ctx().pixels_per_point();
            // (About twelve across, each of whole screen pixels; one of a single screen pixel is no picture made of pixels.)
            let pixel = (size * ppp / 12.0).round();
            let Some(c) = glyph.chars().next().filter(|_| pixel >= 2.0) else { return false };
            let n = (size * ppp / pixel).round() as u32;
            let runs = ICONS.with(|held| {
                let mut held = held.borrow_mut();
                if held.len() > 512 {
                    held.clear();
                }
                held.entry((c, filled, n)).or_insert_with(|| Arc::new(runs(c, filled, n).unwrap_or_default())).clone()
            });
            if runs.is_empty() {
                return false;
            }
            let pixel = pixel / ppp;
            let from = snapped(Rect::from_center_size(center, Vec2::splat(n as f32 * pixel)), ppp).min;
            let mut mesh = Mesh::default();
            for [x, y, long] in runs.iter() {
                mesh.add_colored_rect(Rect::from_min_size(from + vec2(*x, *y) * pixel, vec2(*long, 1.0) * pixel), color);
            }
            p.add(Shape::mesh(mesh));
            true
        }
    }
}

/// How much of a pixel an icon's line covers for it to be inked.
const COVERED: f32 = 0.36;

/// The icon `c` on a grid `n` across: each row's inked stretches, as where it begins and how long it is.
fn runs(c: char, filled: bool, n: u32) -> Option<Vec<[f32; 3]>> {
    const FINE: u32 = 8;
    let font = skrifa::FontRef::from_index(if filled { fonts::PHOSPHOR_FILL } else { fonts::PHOSPHOR }, 0).ok()?;
    let side = n * FINE;
    let size = Size::new(side as f32);
    let metrics = font.metrics(size, LocationRef::default());
    let glyph = font.charmap().map(c)?;
    let wide = font.glyph_metrics(size, LocationRef::default()).advance_width(glyph)?;
    let path = crate::faces::outline(&font, glyph, size, (side as f32 - wide) * 0.5, side as f32 * 0.5 + (metrics.ascent + metrics.descent) * 0.5)?;
    let mut mask = tiny_skia::Mask::new(side, side)?;
    mask.fill_path(&path, tiny_skia::FillRule::Winding, true, tiny_skia::Transform::identity());
    let inked = |x: u32, y: u32| {
        let sum: u32 = (0..FINE).flat_map(|v| (0..FINE).map(move |u| (u, v))).map(|(u, v)| u32::from(mask.data()[((y * FINE + v) * side + x * FINE + u) as usize])).sum();
        sum as f32 / (255 * FINE * FINE) as f32 >= COVERED
    };
    let mut runs: Vec<[f32; 3]> = Vec::new();
    for y in 0..n {
        let mut before = false;
        for x in 0..n {
            let now = inked(x, y);
            match runs.last_mut() {
                Some(run) if now && before => run[2] += 1.0,
                _ if now => runs.push([x as f32, y as f32, 1.0]),
                _ => {}
            }
            before = now;
        }
    }
    Some(runs)
}

// ---------------------------------------------------------------------------------------------------- the end of a pass

/// The end of a pass in one of the themes: every box its layers hold is drawn as the theme has it.
pub(crate) fn finish(ctx: &Context) {
    let Some(art) = art() else { return };
    let (kept, layers) = crate::retro::said(ctx);
    let ppp = ctx.pixels_per_point();
    ctx.graphics_mut(|g| {
        for layer in layers {
            let Some(list) = g.get_mut(layer) else { continue };
            let kept: Vec<Rect> = kept.iter().filter(|(of, _)| *of == layer).map(|(_, r)| *r).collect();
            for i in 0..list.next_idx().0 {
                list.mutate_shape(egui::layers::ShapeIdx(i), |s| Pass { art, ppp, clip: s.clip_rect, kept: &kept }.shape(&mut s.shape));
            }
        }
    });
}

struct Pass<'a> {
    art: Art,
    ppp: f32,
    clip: Rect,
    /// Where what is drawn stays as it is.
    kept: &'a [Rect],
}

/// Boxes less high than this have no border: a mark, a bar, a chip.
const BOX: f32 = 24.0;

impl Pass<'_> {
    fn shape(&self, s: &mut Shape) {
        let new = match s {
            Shape::Vec(all) => return all.iter_mut().for_each(|s| self.shape(s)),
            Shape::Rect(r) => self.rect(r),
            Shape::Circle(c) => self.circle(c),
            _ => None,
        };
        if let Some(new) = new {
            *s = new;
        }
    }

    fn is_kept(&self, area: Rect) -> bool {
        let area = area.intersect(self.clip);
        self.kept.iter().any(|k| k.contains_rect(area))
    }

    fn rect(&self, r: &RectShape) -> Option<Shape> {
        let c = r.corner_radius;
        let most = [c.nw, c.ne, c.se, c.sw].into_iter().max().unwrap_or(0);
        // (Square is what bars, lines and grounds are; those are left alone, as is what is turned or soft.)
        if most == 0 || r.blur_width > 0.0 || r.angle != 0.0 || self.is_kept(r.rect) {
            return None;
        }
        let cut = looks::cut(r, looks::corners(), self.ppp);
        let big = r.rect.height() >= BOX && r.rect.width() >= BOX && r.rect.intersects(self.clip);
        if !big {
            return cut;
        }
        let area = snapped(r.rect, self.ppp);
        let faint = r.stroke.width <= 1.5 && r.stroke.color.a() < 60;
        let lined = r.stroke.width > 0.0 && r.stroke.color.a() > 0;
        let border = match self.art {
            Art::Ascii => {
                if !lined && (r.brush.is_some() || r.fill.a() < 24) {
                    return cut;
                }
                // A hairline of a little white would be no character: the faintest words' colour instead.
                let color = if lined && !faint { r.stroke.color } else { theme::alpha(theme::fg_4(), if lined { 1.0 } else { (f32::from(r.fill.a()) / 90.0).min(1.0) }) };
                border(area, color, self.ppp)
            }
            Art::Pixels => {
                let radii = [c.nw, c.ne, c.se, c.sw].map(f32::from);
                if lined && !faint {
                    // A line someone chose the colour of (what is chosen, a warning) is a pixel wide.
                    let mut wide = r.clone();
                    wide.stroke.width = whole(PIXEL, self.ppp);
                    wide.stroke_kind = StrokeKind::Inside;
                    return looks::cut(&wide, looks::corners(), self.ppp);
                }
                if r.brush.is_some() || (!lined && r.fill.a() < 24) {
                    return cut;
                }
                let much = if lined { 1.0 } else { (f32::from(r.fill.a()) / 160.0).min(1.0) };
                let sides = sides(area, radii, self.ppp, much);
                // (A hairline is the border the sides are now.)
                let mut plain = r.clone();
                plain.stroke = Stroke::NONE;
                let fill = if r.fill.a() > 0 { looks::cut(&plain, looks::corners(), self.ppp).unwrap_or(Shape::Rect(plain)) } else { Shape::Noop };
                return Some(Shape::Vec(vec![fill, sides]));
            }
        };
        let mut plain = r.clone();
        plain.stroke = Stroke::NONE;
        plain.corner_radius = egui::CornerRadius::ZERO;
        Some(Shape::Vec(vec![Shape::Rect(plain), border]))
    }

    fn circle(&self, c: &CircleShape) -> Option<Shape> {
        let r = c.radius;
        let area = Rect::from_center_size(c.center, Vec2::splat(2.0 * r));
        if self.art != Art::Pixels || r < 1.5 || self.is_kept(area) {
            return None;
        }
        let area = snapped(area, self.ppp);
        // A dot is one square, or a few.
        let points = looks::outline(area, [r; 4], looks::corners());
        let mut parts = Vec::with_capacity(2);
        if c.fill.a() > 0 {
            parts.push(Shape::mesh(paint::convex_mesh(&points, |_| c.fill, 0.0)));
        }
        if c.stroke.width > 0.0 && c.stroke.color.a() > 0 {
            parts.push(Shape::closed_line(points, Stroke::new(whole(c.stroke.width, self.ppp), c.stroke.color)));
        }
        Some(Shape::Vec(parts))
    }
}

/// The two sides of a box in Pixel art, each a pixel wide along its inside: light at the top and the left, dark at the others.
fn sides(rect: Rect, radii: [f32; 4], ppp: f32, much: f32) -> Shape {
    let wide = whole(PIXEL, ppp);
    let inner = rect.shrink(wide * 0.5);
    let limit = 0.5 * inner.width().min(inner.height());
    let corner = |i: usize, at: Pos2, inward: Vec2| looks::corner_curve(looks::corners(), i, at, inward, looks::reach(looks::corners(), (radii[i] - wide * 0.5).max(0.0), limit));
    let corners = [
        corner(0, inner.left_top(), vec2(1.0, 1.0)),
        corner(1, inner.right_top(), vec2(-1.0, 1.0)),
        corner(2, inner.right_bottom(), vec2(-1.0, -1.0)),
        corner(3, inner.left_bottom(), vec2(1.0, -1.0)),
    ];
    // They meet in the middle of the top right corner and of the bottom left one.
    let [(up, down), (under, beside)] = [&corners[1], &corners[3]].map(|c| (&c[..=c.len() / 2], &c[c.len() / 2..]));
    let light: Vec<Pos2> = beside.iter().chain(&corners[0]).chain(up).copied().collect();
    let dark: Vec<Pos2> = down.iter().chain(&corners[2]).chain(under).copied().collect();
    let line = |points, color| Shape::line(points, Stroke::new(wide, color));
    Shape::Vec(vec![line(light, theme::white(0.13 * much)), line(dark, theme::black(0.38 * much))])
}

/// `+--+` and `|` round `rect`, a little inside it.
fn border(rect: Rect, color: Color32, ppp: f32) -> Shape {
    const ARM: f32 = 3.0;
    let line = whole(1.0, ppp);
    let r = snapped(rect.shrink(ARM), ppp);
    let mut mesh = Mesh::default();
    let mut bar = |min: Pos2, size: Vec2| mesh.add_colored_rect(Rect::from_min_size(min, size), color);
    for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
        bar(c - vec2(ARM, line * 0.5), vec2(2.0 * ARM, line));
        bar(c - vec2(line * 0.5, ARM), vec2(line, ARM - line * 0.5));
        bar(c + vec2(-line * 0.5, line * 0.5), vec2(line, ARM - line * 0.5));
    }
    // Between two corners as many as fit, each a character's step.
    let dashes = |long: f32, step: f32, dash: f32| {
        let free = (long - 2.0 * ARM).max(0.0);
        let n = (free / step).round().clamp(0.0, 400.0);
        let step = free / n.max(1.0);
        (0..n as usize).map(move |i| (ARM + (i as f32 + 0.5 * (1.0 - dash)) * step, step * dash))
    };
    for (at, long) in dashes(r.width(), 7.0, 0.6) {
        bar(pos2(r.left() + at, r.top() - line * 0.5), vec2(long, line));
        bar(pos2(r.left() + at, r.bottom() - line * 0.5), vec2(long, line));
    }
    for (at, long) in dashes(r.height(), CHARACTER, 0.82) {
        bar(pos2(r.left() - line * 0.5, r.top() + at), vec2(line, long));
        bar(pos2(r.right() - line * 0.5, r.top() + at), vec2(line, long));
    }
    Shape::mesh(mesh)
}

fn whole(v: f32, ppp: f32) -> f32 {
    (v * ppp).round().max(1.0) / ppp
}

fn snapped(r: Rect, ppp: f32) -> Rect {
    let s = |p: Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);
    Rect::from_min_max(s(r.min), s(r.max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::looks::{Looks, Theme};

    const RECT: Rect = Rect { min: pos2(12.0, 12.0), max: pos2(212.0, 92.0) };

    fn drawn(theme: Theme, body: impl Fn(&Painter)) -> Vec<Shape> {
        looks::with(Looks { theme, ..Looks::ORBITERS }, || {
            let ctx = Context::default();
            looks::install(&ctx);
            let mut out = ctx.run_ui(Default::default(), |ui| body(ui.painter()));
            out.textures_delta.clear();
            out.shapes.into_iter().map(|s| s.shape).collect()
        })
    }

    /// A card a page draws by itself has the theme's border and keeps its place; what is square, and what is kept, stays as drawn.
    #[test]
    fn a_page_s_boxes_take_the_theme_and_what_is_kept_does_not() {
        let card = |p: &Painter| { p.rect_filled(RECT, theme::radius(18.0), Color32::from_gray(40)); };
        let bounds = |shapes: &[Shape]| shapes.iter().fold(Rect::NOTHING, |a, s| a.union(s.visual_bounding_rect()));
        for art in [Art::Pixels, Art::Ascii] {
            let boxed = drawn(Theme::Cells(art), card);
            assert!(!boxed.iter().any(|s| matches!(s, Shape::Rect(_))), "{art:?}: it has a border");
            assert!(bounds(&boxed).expand(0.6).contains_rect(RECT) && RECT.expand(1.1).contains_rect(bounds(&boxed)), "{art:?}: {:?}", bounds(&boxed));
            let square = |p: &Painter| { p.rect_filled(RECT, 0.0, Color32::from_gray(40)); };
            assert!(drawn(Theme::Cells(art), square).iter().any(|s| matches!(s, Shape::Rect(_))), "{art:?}: a bar stays one");
            let kept = |p: &Painter| {
                crate::retro::keep(p, RECT);
                card(p);
            };
            assert!(drawn(Theme::Cells(art), kept).iter().any(|s| matches!(s, Shape::Rect(_))), "{art:?}: a kept picture stays itself");
        }
    }

    /// Steps go in whole pixels, never back, and end on both sides: anything else would tear a card's outline.
    #[test]
    fn a_stepped_corner_goes_from_side_to_side() {
        for n in 2..20 {
            let r = n as f32 * PIXEL;
            let points = stairs(r);
            let (first, last) = (points[0], points[points.len() - 1]);
            assert_eq!((first.x, last.y), (0.0, 0.0), "{n}");
            assert!(first.y <= r && last.x <= r, "{n}: {points:?}");
            assert!(points.windows(2).all(|p| (p[0].x == p[1].x) != (p[0].y == p[1].y) && p[1].x >= p[0].x && p[1].y <= p[0].y), "{n}: {points:?}");
        }
    }

    /// Every icon the theme draws on its grid can still be told: some of it is inked and some is not.
    #[test]
    fn icons_survive_the_grid() {
        for glyph in [icons::X, icons::CHECK, icons::CARET_DOWN, icons::HOUSE, icons::MAGNIFYING_GLASS, icons::IMAGE, icons::LIST] {
            for filled in [false, true] {
                let inked: f32 = runs(glyph.chars().next().unwrap(), filled, 12).unwrap().iter().map(|r| r[2]).sum();
                assert!((8.0..130.0).contains(&inked), "{glyph:?} {filled}: {inked}");
            }
        }
    }
}
