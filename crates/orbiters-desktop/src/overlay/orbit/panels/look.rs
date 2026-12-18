//! Orbiters' colours, at a cool dark temperature that sits beside VRChat's teal without copying it.

use egui::{Color32, CornerRadius, FontFamily, FontId};
use orbiters_ui::look::Oklch;
use orbiters_ui::theme;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// The look the app has chosen, for whatever is painted outside [`super::with_render_style`].
pub(super) struct Chosen {
    accent: AtomicU32,
    retro: AtomicBool,
    dots: AtomicBool,
}
/// What the app starts with: the default accent, the modern look.
const fn first() -> Chosen {
    Chosen { accent: AtomicU32::new(0x00da6d), retro: AtomicBool::new(false), dots: AtomicBool::new(false) }
}

/// One for the whole process: the app has one look.
#[cfg(not(test))]
static CHOSEN: Chosen = first();
#[cfg(not(test))]
pub(super) fn chosen<T>(f: impl FnOnce(&Chosen) -> T) -> T {
    f(&CHOSEN)
}
// The tests run side by side in one process, each a person with a look of its own: a retro test's look reached the plain tests painting
// beside it on other threads, and their pills and tab rows were measured in its monospace halfway through (VR1115 flaky). As
// `orbiters_i18n::in_language` is for the language, a test's look is its thread's.
#[cfg(test)]
thread_local! {
    static CHOSEN: Chosen = const { first() };
}
#[cfg(test)]
pub(super) fn chosen<T>(f: impl FnOnce(&Chosen) -> T) -> T {
    CHOSEN.with(f)
}

/// What is chosen in the sheet of Settings. With the retro look what is lit is a grey, as all of it goes through one colour afterwards: a dark colour must not dim it.
pub(super) fn choose(accent: [u8; 3], retro: bool, dots: bool) {
    let accent = if retro { [185; 3] } else { accent };
    chosen(|c| {
        c.accent.store(u32::from_be_bytes([0, accent[0], accent[1], accent[2]]), Ordering::Relaxed);
        c.retro.store(retro, Ordering::Relaxed);
        c.dots.store(retro && dots, Ordering::Relaxed);
    });
}

/// This test thread's look made retro or modern (the look is a test thread's own: [`chosen`]).
#[cfg(test)]
pub(crate) fn set_retro_for_test(retro: bool) {
    choose([0x00, 0xda, 0x6d], retro, false);
}

/// Whether the retro look is chosen.
pub fn retro() -> bool {
    super::render_settings().map_or_else(|| chosen(|c| c.retro.load(Ordering::Relaxed)), |s| s.theme == orbiters_core::settings::MenuLook::Retro)
}

/// Whether Optimized (ultra-lightweight) rendering is chosen.
pub fn optimized() -> bool {
    super::render_settings().map_or_else(super::super::ground::optimized, |s| s.rendering.is_optimized())
}

/// How pictures are drawn: in the retro menu's dots if they are not to keep their colours, as they are otherwise.
pub fn picture_look() -> Option<orbiters_ui::software::PictureLook> {
    super::render_settings().map_or_else(|| chosen(|c| c.dots.load(Ordering::Relaxed)), |s| s.theme == orbiters_core::settings::MenuLook::Retro && !s.retro_pictures).then_some(super::super::retro::phosphor as orbiters_ui::software::PictureLook)
}

/// Text of the look chosen, for what lays out its own: the retro menu's monospace, a little smaller as it is wider.
pub fn txt(text: impl Into<String>, size: f32) -> theme::Txt {
    let txt = theme::Txt::new(text, size);
    if retro() {
        theme::Txt { size: size * 0.9, ..txt }.mono()
    } else {
        txt
    }
}

/// A corner of a picture: the look chosen has them or does not.
pub fn picture_radii(radii: [f32; 4]) -> [f32; 4] {
    if retro() {
        [0.0; 4]
    } else {
        radii
    }
}

/// The accent chosen.
pub fn accent() -> Color32 {
    let [r, g, b] = super::render_settings().map(|s| if s.theme == orbiters_core::settings::MenuLook::Retro { [185; 3] } else { s.accent }).unwrap_or_else(|| { let [_, r, g, b] = chosen(|c| c.accent.load(Ordering::Relaxed)).to_be_bytes(); [r, g, b] });
    Color32::from_rgb(r, g, b)
}

/// What reads on it: dark on a light colour, white on a dark one.
pub fn on_accent() -> Color32 {
    let c = accent();
    if 0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32 > 110.0 {
        theme::on_accent()
    } else {
        Color32::WHITE
    }
}

/// A font of the look chosen: the retro menu's monospace, a little smaller as it is wider.
pub fn font(size: f32, weight: f32) -> FontId {
    if retro() {
        FontId::new(size * 0.9, FontFamily::Monospace)
    } else {
        theme::font(size, weight)
    }
}

/// A corner of the look chosen: the retro menu's are hard.
pub fn radius(r: f32) -> CornerRadius {
    theme::radius(if retro() { r.min(3.0) } else { r })
}

/// The surfaces, in the app's own look (Settings, Appearance): its ink ramp with its tint, one step lighter per level, as the
/// window's pages have them (`docs/overlay-design.md`). The retro look keeps the greys it was drawn for: its one pass makes
/// everything of one colour afterwards.
mod retro_ink {
    use egui::Color32;
    pub const PANEL: Color32 = Color32::from_rgba_premultiplied(14, 18, 21, 248);
    pub const OPAQUE: Color32 = Color32::from_rgb(14, 18, 21);
    pub const HEADER: Color32 = Color32::from_rgb(20, 25, 29);
    pub const TILE: Color32 = Color32::from_rgb(29, 35, 40);
    pub const TILE_HOVER: Color32 = Color32::from_rgb(38, 50, 54);
    pub const TILE_DOWN: Color32 = Color32::from_rgb(50, 66, 70);
    pub const ACCENT_SOFT: Color32 = Color32::from_rgb(20, 66, 46);
    pub const CELL_NEAR: Color32 = Color32::from_rgb(40, 39, 50);
    pub const CELL_FAR: Color32 = Color32::from_rgb(29, 28, 38);
}

/// A floating panel's fill (a pill, the strip): nearly solid, so that a bright world does not wash its words out.
pub fn panel() -> Color32 {
    if retro() { retro_ink::PANEL } else { theme::alpha(theme::ink_900(), 248.0 / 255.0) }
}
/// The ground of what covers a page's worth (a sheet, the wing's backing): the window's page.
pub fn opaque() -> Color32 {
    if retro() { retro_ink::OPAQUE } else { theme::ink_950() }
}
/// A band at a panel's head.
pub fn header() -> Color32 {
    if retro() { retro_ink::HEADER } else { theme::ink_850() }
}
/// A tile, at rest, pointed at and held.
pub fn tile() -> Color32 {
    if retro() { retro_ink::TILE } else { theme::ink_800() }
}
pub fn tile_hover() -> Color32 {
    if retro() { retro_ink::TILE_HOVER } else { theme::ink_700() }
}
pub fn tile_down() -> Color32 {
    if retro() { retro_ink::TILE_DOWN } else { theme::ink_600() }
}
/// How deep a surface in a tool's colour is: at rest, under the pointer, held. Nothing of it moves or changes size between them: a button held stays where the
/// laser found it (docs/overlay-design.md, "States").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Rest,
    Pointed,
    Held,
}

pub fn tone(hovered: bool, pressed: bool) -> Tone {
    if pressed {
        Tone::Held
    } else if hovered {
        Tone::Pointed
    } else {
        Tone::Rest
    }
}

/// A surface in a tool's colour (a card, a tile, a quiet button): its hue, as deep as the look's tiles so that white words read on it, with as much colour as
/// its depth holds. Worked out by lightness and hue (OKLCH), not mixed into a grey: amber stays amber and does not turn brown. What has no colour of its own
/// (the brand's mark) gives the look's plain tile, a step lighter under the pointer.
pub fn tonal(hue: Color32, tone: Tone) -> Color32 {
    if retro() {
        return theme::mix(tile(), hue, match tone { Tone::Rest => 0.16, Tone::Pointed => 0.24, Tone::Held => 0.30 });
    }
    let (k, base) = (Oklch::of(hue), Oklch::of(theme::ink_800()));
    let (lift, most) = match tone {
        Tone::Rest => (0.085, 0.075),
        Tone::Pointed => (0.14, 0.1),
        Tone::Held => (0.185, 0.11),
    };
    Oklch { l: base.l + lift, c: k.c.min(most), h: k.h }.color()
}

/// A tool's colour itself: the fill of a button that acts, and of what is on. Lighter under the pointer, deeper held.
pub fn solid(hue: Color32, tone: Tone) -> Color32 {
    match tone {
        Tone::Rest => hue,
        Tone::Pointed => theme::mix(hue, Color32::WHITE, 0.16),
        Tone::Held => theme::mix(hue, Color32::BLACK, 0.2),
    }
}

/// What reads on a tool's colour ([`solid`]): the look's dark ink in its hue, or white, whichever reads better.
pub fn on(hue: Color32) -> Color32 {
    let k = Oklch::of(hue);
    let dark = Oklch { l: 0.185, c: (k.c * 0.2).min(0.03), h: k.h }.color();
    if orbiters_ui::look::contrast(dark, hue) >= orbiters_ui::look::contrast(Color32::WHITE, hue) { dark } else { Color32::WHITE }
}

/// A tool's colour for its icon on its own surface ([`tonal`]): lifted until it reads there, its hue kept. A grey stays the grey it is: what is greyed
/// out is not lit.
pub fn bright(hue: Color32) -> Color32 {
    let k = Oklch::of(hue);
    if k.c < 0.03 {
        return hue;
    }
    Oklch { l: k.l.max(0.84), c: k.c.min(0.13), h: k.h }.color()
}

/// The accent, quiet: under something chosen.
pub fn accent_soft() -> Color32 {
    if retro() { retro_ink::ACCENT_SOFT } else { theme::mix(theme::ink_850(), accent(), 0.30) }
}
/// Words, as the app's look has them (Settings, Appearance). The panels keep their own ink whatever its tint: they lie on
/// VRChat's menus, where a greyer or a lighter one would read worse.
pub fn label() -> Color32 {
    theme::fg()
}

pub fn muted() -> Color32 {
    theme::fg_2()
}
/// A cell of the ring, near the wheel and at its outer edge: the tiles' surface, nearly flat (a dark-to-darker fall was VRChat's own wheel's, round 14's judges),
/// in the look's own ink.
pub fn cell_near() -> Color32 {
    if retro() { retro_ink::CELL_NEAR } else { theme::ink_750() }
}
pub fn cell_far() -> Color32 {
    if retro() { retro_ink::CELL_FAR } else { theme::ink_800() }
}
/// A panel's corners, as the app's cards and tiles have them.
pub const RADIUS: f32 = orbiters_ui::theme::CARD_RADIUS * 0.8;

/// A sheet's outer corners, in its head's units: one for its head and its foot, whatever page is on it; the retro look's are hard.
pub fn sheet_radius() -> f32 {
    if retro() { 3.0 } else { (RADIUS + 2.0).round() }
}
pub const TILE_RADIUS: f32 = orbiters_ui::theme::TILE_RADIUS * 0.8;
/// How much of the ground's pattern is left under a sheet's head, where the tabs' names are read.
pub const HEAD_PATTERN: f32 = 0.35;

/// `top` laid over `under`, as one colour (both as egui keeps them, alpha in).
pub fn over(under: Color32, top: Color32) -> Color32 {
    let keep = 255 - top.a() as u32;
    let lay = |under: u8, top: u8| (top as u32 + (under as u32 * keep + 127) / 255).min(255) as u8;
    Color32::from_rgba_premultiplied(lay(under.r(), top.r()), lay(under.g(), top.g()), lay(under.b(), top.b()), lay(under.a(), top.a()))
}
/// A row's corners (a friend, an instance, a world in a list), and a card's (All tools' large tiles, a popup): the tile's, a little rounder as they are larger.
pub const ROW_RADIUS: f32 = TILE_RADIUS + 2.0;
pub const CARD_RADIUS: f32 = TILE_RADIUS + 4.0;

/// From this corner on, in the part's units, a surface is a tile or a card (the smallest are a picture's frame, 7); under it, it is a mark: a box to tick,
/// a bar, a small cover's stand-in.
pub const TILE_FROM: f32 = 7.0;

/// The squircle corners of a surface drawn with `corners`, as the window's cards and tiles have them (`orbiters_ui::widgets::frame`: the same outline,
/// [`orbiters_ui::paint::squircle_points_corners`], and the same doubling of the radius, [`theme::squircle`]), top left first and clockwise; `None` for what
/// keeps the corners given: the retro look's hard ones, a mark's, and a pill's (a corner of half its height, round as the window's buttons are; a corner
/// is kept whole numbers, so half a height may be a unit short of it).
fn squircle_corners(rect: egui::Rect, corners: CornerRadius) -> Option<[f32; 4]> {
    if optimized() || retro() {
        return None;
    }
    let radii = [corners.nw, corners.ne, corners.se, corners.sw].map(f32::from);
    let most = radii.into_iter().fold(0.0, f32::max);
    let short = rect.width().min(rect.height());
    (most >= TILE_FROM && 2.0 * most < short - 1.01).then(|| radii.map(theme::squircle))
}

/// A picture covering a tile, or a tile's part (its top, say): the same outline as [`Tiles::tile_filled`] with the same `corners`, so that a picture and
/// the card it lies on keep one edge.
pub fn tile_texture(p: &egui::Painter, rect: egui::Rect, corners: impl Into<CornerRadius>, id: egui::TextureId, uv: egui::Rect, tint: Color32) {
    let corners = corners.into();
    match squircle_corners(rect, corners) {
        Some(radii) => orbiters_ui::paint::squircle_texture(p, rect, radii, id, uv, tint),
        None => {
            p.add(egui::epaint::RectShape::filled(rect, corners, tint).with_texture(id, uv));
        }
    }
}

/// The overlay's surfaces: `egui`'s own two calls, with the window's corners on what is a tile ([`squircle_corners`]). Everything that follows a tile's
/// outline goes through these with the tile's own rectangle and corner, so that a ring, a wash over it or a shadow under it is the same curve.
pub trait Tiles {
    /// [`egui::Painter::rect_filled`].
    fn tile_filled(&self, rect: egui::Rect, corners: impl Into<CornerRadius>, fill: impl Into<Color32>);
    /// [`egui::Painter::rect_stroke`]: a tile's line lies inside the outline `kind` gives it.
    fn tile_stroke(&self, rect: egui::Rect, corners: impl Into<CornerRadius>, stroke: impl Into<egui::Stroke>, kind: egui::StrokeKind);
}
impl Tiles for egui::Painter {
    fn tile_filled(&self, rect: egui::Rect, corners: impl Into<CornerRadius>, fill: impl Into<Color32>) {
        let (corners, fill) = (corners.into(), fill.into());
        match squircle_corners(rect, corners) {
            Some(radii) if radii.iter().all(|r| *r == radii[0]) => orbiters_ui::paint::fill_squircle(self, rect, radii[0], fill),
            Some(radii) => orbiters_ui::paint::fill_convex(self, &orbiters_ui::paint::squircle_points_corners(rect, radii), |_| fill),
            None => {
                self.rect_filled(rect, corners, fill);
            }
        }
    }
    fn tile_stroke(&self, rect: egui::Rect, corners: impl Into<CornerRadius>, stroke: impl Into<egui::Stroke>, kind: egui::StrokeKind) {
        let (corners, stroke) = (corners.into(), stroke.into());
        // The outline the line follows: the tile's own, whichever way the line was said to lie on its rectangle.
        let outline = match kind {
            egui::StrokeKind::Inside => rect,
            egui::StrokeKind::Middle => rect.expand(stroke.width / 2.0),
            egui::StrokeKind::Outside => rect.expand(stroke.width),
        };
        match squircle_corners(outline, corners) {
            Some(radii) if radii.iter().all(|r| *r == radii[0]) => orbiters_ui::paint::stroke_squircle(self, outline, radii[0], stroke),
            Some(radii) => {
                let half = stroke.width / 2.0;
                self.add(egui::Shape::closed_line(orbiters_ui::paint::squircle_points_corners(outline.shrink(half), radii.map(|r| (r - half).max(0.0))), stroke));
            }
            None => {
                self.rect_stroke(rect, corners, stroke, kind);
            }
        }
    }
}
