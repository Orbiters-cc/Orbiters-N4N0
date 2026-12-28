//! Appearance's first card: the window's theme, and in the usual one its corners and what its frames and elements are made of.
//! Each choice is a tile drawn by what draws the window itself.

use super::appearance::{choice, grid, heading, hue_bar, ink_on, named, strip, strip_color};
use egui::{pos2, vec2, Align2, Color32, Painter, Rect, Sense, Stroke, StrokeKind, Ui};
use orbiters_core::appearance::{AppearanceSettings, Corners, Fill, GlassLook, WindowTheme, RETRO_COLOR};
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_ui::look::{self, Oklch};
use orbiters_ui::looks;
use orbiters_ui::surface::{self, Scene};
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, SegOption};
use orbiters_ui::{cells, icons, paint, retro};

pub const THEME: &str = mark("Theme");
pub const CORNERS: &str = mark("Corners");
pub const FRAMES: &str = mark("Windows and side panels");
pub const ELEMENTS: &str = mark("Cards, buttons and fields");
pub const GLASS: &str = mark("Glass");
pub const RETRO: &str = mark("Retro's color");
pub const ANY_COLOR: &str = mark("Any color");
pub const SIZE_ABOUT: &str = mark("Retro has its own letters. How large everything is stays your choice.");
pub const ASCII_SIZE_ABOUT: &str = mark("ASCII has its own letters. How large everything is stays your choice.");
pub const ASCII_MENUS_ABOUT: &str = mark("The window is in ASCII: this is the font of Orbiters' panels beside VRChat's menus.");
pub const PICTURES: &str = mark("Pictures in Retro");
pub const MENUS_ABOUT: &str = mark("The window is in Retro: this is the look of Orbiters' panels beside VRChat's menus.");

pub const THEME_ABOUT: &str = mark("Normal, with corners and surfaces to choose; Retro, all in one color like an old terminal; Pixel art and ASCII, in your own colors.");
pub const CORNERS_ABOUT: &str = mark("Of everything with corners: windows, cards, buttons, pictures.");
pub const FRAMES_ABOUT: &str = mark("What opens over a page, your friends list, Automation's elements and a Unity project's panel.");
pub const ELEMENTS_ABOUT: &str = mark("What lies on the pages and in the windows.");
pub const GLASS_ABOUT: &str = mark("How Glass looks. What is Translucent has the same blur and colors. Text stays readable whatever you pick.");
pub const RETRO_ABOUT: &str = mark("Everything is drawn in it. One too dark to read is drawn a little lighter.");
pub const PICTURES_ABOUT: &str = mark("Drawn in that one color too, or as they are.");

/// Said where a choice cannot be drawn as chosen.
const NOT_OPTIMIZED: &str = mark("Optimized rendering is on: Translucent and Glass are drawn as Plain.");
const NOT_HERE: &str = mark("This computer's graphics are too slow for Translucent and Glass: they are drawn as Plain.");

/// The colours Retro has to press: N4N0's green, those old screens had, and Orbiters' own violet.
const RETRO_COLORS: [[u8; 3]; 6] = [RETRO_COLOR, [0xff, 0xb0, 0x00], [0x35, 0xc8, 0xff], [0xff, 0x5a, 0x4f], [0xb7, 0x8a, 0xff], [0xe6, 0xe6, 0xe6]];

/// A tile's drawing, and the tile with its name.
const ART: f32 = 92.0;
const TILE: f32 = ART + 30.0;

/// The scene the surfaces are shown over, in the colours it was made in.
#[derive(Default)]
pub struct State {
    scene: Option<((u32, GlassLook), Scene)>,
    /// The hue held on Retro's strip (greys have none).
    hue: Option<f32>,
    /// Its colour as typed, until it is one or left.
    code: Option<String>,
}

impl State {
    pub fn has_pictures(&self) -> bool {
        self.scene.is_some()
    }

    pub fn release_pictures(&mut self) {
        self.scene = None;
    }
}

/// The card's rows. Whether the settings changed.
pub fn theme_card(ui: &mut Ui, state: &mut State, a: &mut AppearanceSettings) -> bool {
    let mut changed = false;
    heading(ui, tr(THEME), Some(tr(THEME_ABOUT)));
    let themes = [(WindowTheme::Normal, tr_ctx("window theme", "Normal")), (WindowTheme::Retro, tr("Retro")), (WindowTheme::PixelArt, tr("Pixel art")), (WindowTheme::Ascii, tr("ASCII"))];
    grid(ui, "appearance-theme", themes.len(), 150.0, TILE, 14.0, |ui, i, r| {
        let (theme, name) = themes[i];
        let chosen = a.theme() == theme;
        let art = art(r);
        let (_, pressed) = choice(ui, "appearance-theme", i, art, 14.0, chosen, name);
        surface::drawing(ui.painter(), art.expand(1.0));
        // (Each in its own colours, whichever is the window's.)
        retro::keep(ui.painter(), art);
        match theme {
            WindowTheme::PixelArt | WindowTheme::Ascii => {
                let of = if theme == WindowTheme::Ascii { looks::Art::Ascii } else { looks::Art::Pixels };
                theme::in_tokens(&look::Tokens::of(&crate::appearance::look(a)), || looks::with(looks::Looks { theme: looks::Theme::Cells(of), ..looks::now() }, || cells_art(ui.painter(), art)));
            }
            WindowTheme::Normal if retro::on() => theme::in_tokens(&look::Tokens::of(&crate::appearance::look(a)), || super::appearance::palette_art(ui.painter(), art)),
            WindowTheme::Normal => super::appearance::palette_art(ui.painter(), art),
            WindowTheme::Retro => retro_art(ui.painter(), art, a.retro_color()),
        }
        named(ui.painter(), r, art, name, chosen);
        if pressed {
            a.theme = Some(theme);
            changed = true;
        }
    });
    // (Pixel art and ASCII have corners and surfaces of their own, and the colours below.)
    if matches!(a.theme(), WindowTheme::PixelArt | WindowTheme::Ascii) {
        return changed;
    }
    ui.add_space(12.0);
    widgets::separator(ui);
    if a.theme() == WindowTheme::Retro {
        return changed | retro_rows(ui, state, a);
    }

    heading(ui, tr(CORNERS), Some(tr(CORNERS_ABOUT)));
    grid(ui, "appearance-corners", Corners::ALL.len(), 116.0, TILE, 14.0, |ui, i, r| {
        let corners = Corners::ALL[i];
        let name = corners_name(corners);
        let chosen = a.corners() == corners;
        let art = art(r);
        let (_, pressed) = choice(ui, "appearance-corners", i, art, 14.0, chosen, name);
        let mut worn = a.clone();
        worn.corners = Some(corners);
        looks::with(crate::appearance::looks(&worn), || corners_art(ui.painter(), art));
        named(ui.painter(), r, art, name, chosen);
        if pressed {
            a.corners = Some(corners);
            changed = true;
        }
    });
    ui.add_space(12.0);
    widgets::separator(ui);

    // (What was moved in this frame is taken up in the tiles at once, and in the window from the next one.)
    orbiters_ui::glass::tune(crate::appearance::glass(a));
    let drawn_in = (theme::generation(), a.glass);
    if state.scene.as_ref().is_none_or(|(of, _)| *of != drawn_in) {
        state.scene = Some((drawn_in, Scene::new(ui.ctx(), theme::accent())));
    }
    let Some((_, scene)) = &state.scene else { return changed };
    let mut rows = [(FRAMES, FRAMES_ABOUT, "appearance-frames", a.frames()), (ELEMENTS, ELEMENTS_ABOUT, "appearance-elements", a.elements())];
    for (row, (label, about, key, now)) in rows.iter_mut().enumerate() {
        let was = *now;
        heading(ui, tr(label), Some(tr(about)));
        grid(ui, key, Fill::ALL.len(), 150.0, TILE, 14.0, |ui, i, r| {
            let fill = Fill::ALL[i];
            let art = art(r);
            let (_, pressed) = choice(ui, key, i, art, 14.0, was == fill, fill_name(fill));
            surface::drawing(ui.painter(), art.expand(1.0));
            scene.paint(ui.painter(), art, 14.0);
            if row == 0 { frame_art(ui.painter(), scene, art, fill) } else { element_art(ui.painter(), scene, art, fill) }
            named(ui.painter(), r, art, fill_name(fill), was == fill);
            if pressed {
                *now = fill;
            }
        });
        if row == 0 {
            ui.add_space(12.0);
            widgets::separator(ui);
        }
    }
    let [(.., frames), (.., elements)] = rows;
    if frames != a.frames() {
        a.frames = Some(frames);
        changed = true;
    }
    if elements != a.elements() {
        a.elements = Some(elements);
        changed = true;
    }
    if a.has_glass() {
        ui.add_space(12.0);
        widgets::separator(ui);
        changed |= glass_rows(ui, &mut a.glass);
    }
    // Where it is not what it gives, why.
    let through = |f: Fill| matches!(f, Fill::Translucent | Fill::Glass);
    if (through(a.frames()) || through(a.elements())) && !surface::shines_through(ui.ctx()) {
        ui.add_space(8.0);
        let why = if orbiters_ui::is_optimized() { NOT_OPTIMIZED } else { NOT_HERE };
        ui.label(Txt::new(tr(why), 12.5).color(theme::fg_3()).job(ui.available_width()));
    }
    changed
}

/// The glass's own controls: the tiles above show it as it is moved, and so does the window.
const SLIDERS: [(&str, &str, &str); 5] = [
    ("appearance-glass-blur", BLUR, mark("How blurred what is behind it is.")),
    ("appearance-glass-refraction", REFRACTION, mark("How far its edge bends what is behind it.")),
    ("appearance-glass-light", EDGE_LIGHT, mark("How bright the line around it is.")),
    ("appearance-glass-tint", TINT, mark("How much of the surfaces' own color is in it.")),
    ("appearance-glass-saturation", SATURATION, mark("How strongly the colors behind it come through.")),
];
const BLUR: &str = mark("Blur strength");
const REFRACTION: &str = mark("Refraction");
const EDGE_LIGHT: &str = mark("Edge light");
const TINT: &str = mark("Glass tint");
const SATURATION: &str = mark("Saturation");
/// What the settings' search knows of them.
pub const GLASS_ROWS: &[&str] = &[BLUR, REFRACTION, EDGE_LIGHT, TINT, SATURATION];
pub const GLASS_RESET: &str = mark("Reset the glass");

fn glass_rows(ui: &mut Ui, glass: &mut GlassLook) -> bool {
    let mut now = glass.bounded();
    let was = now;
    let usual = now == GlassLook::USUAL;
    let label = tr(GLASS_RESET);
    let mut reset = false;
    widgets::field(ui, tr(GLASS), Some(tr(GLASS_ABOUT)), 200.0, |ui| {
        reset = widgets::Button::new(label).icon(icons::ARROW_COUNTER_CLOCKWISE).size(widgets::Size::Sm).enabled(!usual).show(ui).clicked();
    });
    let values = [&mut now.blur, &mut now.refraction, &mut now.edge_light, &mut now.tint, &mut now.saturation];
    for (i, ((key, name, about), value)) in SLIDERS.into_iter().zip(values).enumerate() {
        let range = if i == 0 { f32::from(GlassLook::LEAST_BLUR)..=f32::from(GlassLook::MOST_BLUR) } else { 0.0..=f32::from(GlassLook::MOST) };
        widgets::field(ui, tr(name), Some(tr(about)), 284.0, |ui| {
            let mut percent = f32::from(*value);
            if widgets::slider(ui, key, &mut percent, range, 5.0, |v| format!("{v:.0} %")) {
                *value = percent.round() as u8;
            }
        });
    }
    if reset {
        now = GlassLook::USUAL;
    }
    *glass = now;
    now != was
}

fn art(tile: Rect) -> Rect {
    Rect::from_min_size(tile.min, vec2(tile.width(), ART))
}

fn corners_name(c: Corners) -> &'static str {
    match c {
        Corners::Rounded => tr_ctx("corners", "Rounded"),
        Corners::Squircle => tr_ctx("corners", "Squircle"),
        Corners::Bevel => tr_ctx("corners", "Bevel"),
        Corners::Rabbet => tr_ctx("corners", "Rabbet"),
        Corners::Sharp => tr_ctx("corners", "Sharp"),
    }
}

fn fill_name(f: Fill) -> &'static str {
    match f {
        Fill::Transparent => tr_ctx("surface", "Transparent"),
        Fill::Plain => tr_ctx("surface", "Plain"),
        Fill::Translucent => tr_ctx("surface", "Translucent"),
        Fill::Glass => tr_ctx("surface", "Glass"),
    }
}

/// A line of text, as a bar.
fn line(p: &Painter, at: egui::Pos2, w: f32, h: f32, c: Color32) {
    p.rect_filled(Rect::from_min_size(at, vec2(w, h)), theme::radius(h * 0.5), c);
}

/// A card with a picture and a button in the corners of now.
fn corners_art(p: &Painter, art: Rect) {
    let shape = |rect: Rect, radius: f32, c: Color32| paint::fill_convex(p, &paint::squircle_points(rect, theme::squircle(radius)), |_| c);
    let card = Rect::from_center_size(art.center(), vec2((art.width() - 20.0).min(132.0), art.height() - 16.0));
    shape(card, 20.0, theme::ink_800());
    paint::stroke_squircle(p, card, theme::squircle(20.0), Stroke::new(1.0, theme::white(0.16)));
    let picture = Rect::from_min_size(card.min + vec2(12.0, 12.0), vec2(30.0, 30.0));
    shape(picture, 9.0, theme::fg_4());
    let x = picture.right() + 9.0;
    line(p, pos2(x, picture.top() + 6.0), (card.right() - 14.0 - x).min(44.0), 6.0, theme::fg());
    line(p, pos2(x, picture.top() + 18.0), (card.right() - 14.0 - x).min(30.0), 5.0, theme::fg_3());
    let button = Rect::from_min_max(pos2(card.left() + 12.0, card.bottom() - 28.0), card.max - vec2(12.0, 11.0));
    shape(button, 9.0, theme::accent());
    line(p, button.center() - vec2(13.0, 2.0), 26.0, 4.0, theme::on_accent());
}

/// A window over the page.
fn frame_art(p: &Painter, scene: &Scene, art: Rect, fill: Fill) {
    let r = Rect::from_center_size(art.center(), vec2((art.width() * 0.72).min(190.0), art.height() - 22.0));
    scene.frame(p, art, r, 15.0, drawn(fill), theme::ink_900());
    if !matches!(fill, Fill::Glass) {
        paint::stroke_squircle(p, r, theme::squircle(15.0), theme::hairline());
    }
    let at = r.min + vec2(14.0, 14.0);
    line(p, at, r.width() * 0.46, 6.0, theme::fg());
    line(p, at + vec2(0.0, 13.0), r.width() * 0.62, 5.0, theme::fg_3());
    line(p, at + vec2(0.0, 23.0), r.width() * 0.5, 5.0, theme::fg_3());
    let button = Rect::from_min_size(r.max - vec2(50.0, 24.0), vec2(38.0, 13.0));
    line(p, button.min, button.width(), button.height(), theme::accent());
}

/// Cards and a button on the page.
fn element_art(p: &Painter, scene: &Scene, art: Rect, fill: Fill) {
    let inner = art.shrink2(vec2(14.0, 13.0));
    let half = (inner.width() - 8.0) * 0.5;
    for i in 0..2 {
        let r = Rect::from_min_size(inner.min + vec2(i as f32 * (half + 8.0), 0.0), vec2(half, 38.0));
        scene.element(p, art, r, 10.0, drawn(fill), theme::surface());
        line(p, r.min + vec2(10.0, 10.0), half * 0.5, 6.0, theme::fg());
        line(p, r.min + vec2(10.0, 22.0), half * 0.68, 5.0, theme::fg_2());
    }
    let button = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 22.0), vec2(half, 22.0));
    scene.element(p, art, button, 9.0, drawn(fill), theme::surface_strong());
    line(p, button.center() - vec2(half * 0.25, 2.5), half * 0.5, 5.0, theme::fg());
}

fn drawn(fill: Fill) -> looks::Fill {
    match fill {
        Fill::Transparent => looks::Fill::Transparent,
        Fill::Plain => looks::Fill::Plain,
        Fill::Translucent => looks::Fill::Translucent,
        Fill::Glass => looks::Fill::Glass,
    }
}

// --- Pixel art and ASCII ---

/// A card with a bar and a button, as the theme of now draws them.
fn cells_art(p: &Painter, art: Rect) {
    let p = &p.with_clip_rect(art.intersect(p.clip_rect()));
    p.rect_filled(art, theme::radius(14.0), theme::ink_950());
    let card = Rect::from_center_size(art.center(), vec2((art.width() - 24.0).min(168.0), art.height() - 18.0));
    let edge = Stroke::new(1.0, theme::white(0.1));
    cells::boxed(p, card, 15.0, theme::ink_800(), edge);
    line(p, card.min + vec2(14.0, 14.0), card.width() * 0.5, 6.0, theme::fg());
    let bar = Rect::from_min_size(card.min + vec2(14.0, 27.0), vec2(card.width() - 28.0, 6.0));
    cells::level(p, bar, 0.62, theme::accent());
    let button = Rect::from_min_max(pos2(card.left() + 14.0, card.bottom() - 34.0), pos2(card.center().x + 10.0, card.bottom() - 9.0));
    cells::boxed(p, button, 12.0, theme::accent(), Stroke::NONE);
    line(p, button.center() - vec2(14.0, 2.0), 28.0, 4.0, theme::on_accent());
    let switch = Rect::from_min_size(pos2(card.right() - 14.0 - 38.0, button.top() + 2.0), vec2(38.0, 21.0));
    cells::switch(p, switch, 1.0, 1.0);
}

// --- Retro ---

/// The one-colour terminal, small.
fn retro_art(p: &Painter, art: Rect, color: [u8; 3]) {
    let shade = |k: f32| Color32::from_rgb((f32::from(color[0]) * k) as u8, (f32::from(color[1]) * k) as u8, (f32::from(color[2]) * k) as u8);
    let mask = p.with_clip_rect(art.intersect(p.clip_rect()));
    p.rect_filled(art, theme::radius(14.0), shade(0.05));
    let line_at = |a: egui::Pos2, b: egui::Pos2, k: f32| {
        mask.line_segment([a, b], Stroke::new(1.0, shade(k)));
    };
    let mut x = art.left() + 14.0;
    while x < art.right() - 6.0 {
        line_at(pos2(x, art.top() + 1.0), pos2(x, art.bottom() - 1.0), 0.11);
        x += 14.0;
    }
    let mut y = art.top() + 14.0;
    while y < art.bottom() - 6.0 {
        line_at(pos2(art.left() + 1.0, y), pos2(art.right() - 1.0, y), 0.11);
        y += 14.0;
    }
    let r = Rect::from_center_size(art.center(), art.size() - vec2(40.0, 28.0));
    let cut = 10.0;
    let outline = vec![r.left_top() + vec2(cut, 0.0), r.right_top(), r.right_bottom() - vec2(0.0, cut), r.right_bottom() - vec2(cut, 0.0), r.left_bottom(), r.left_top() + vec2(0.0, cut)];
    p.add(egui::Shape::convex_polygon(outline, shade(0.09), Stroke::new(1.0, shade(0.62))));
    let text = Txt::new("> N4N0", 13.0).mono().color(shade(1.0)); // i18n: not shown (a drawing's prompt)
    let words = widgets::text(p, r.left_center() + vec2(16.0, -8.0), Align2::LEFT_CENTER, &text);
    p.rect_filled(Rect::from_min_size(pos2(words.right() + 4.0, words.top() + 2.0), vec2(7.0, words.height() - 4.0)), 0.0, shade(1.0));
    let (n, w) = (12, (r.width() - 32.0) / 12.0);
    for i in 0..n {
        p.rect_filled(Rect::from_min_size(pos2(r.left() + 16.0 + i as f32 * w, r.center().y + 9.0), vec2(w - 2.5, 6.0)), 0.0, shade(if i < 8 { 0.85 } else { 0.22 }));
    }
    p.rect_stroke(art, theme::radius(14.0), Stroke::new(1.0, theme::white(0.1)), StrokeKind::Inside);
}

/// Its colour, and whether pictures keep theirs.
fn retro_rows(ui: &mut Ui, state: &mut State, a: &mut AppearanceSettings) -> bool {
    let mut changed = false;
    let now = a.retro_color();
    let used = Color32::from_rgb(now[0], now[1], now[2]);
    let wide = RETRO_COLORS.len() as f32 * 38.0;
    widgets::field(ui, tr(RETRO), Some(tr(RETRO_ABOUT)), wide, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(wide, 36.0), Sense::hover());
        for (i, c) in RETRO_COLORS.into_iter().enumerate() {
            let dot = Rect::from_center_size(pos2(r.left() + 19.0 + i as f32 * 38.0, r.center().y), vec2(26.0, 26.0));
            let color = Color32::from_rgb(c[0], c[1], c[2]);
            let name = look::hex(color);
            let (resp, pressed) = choice(ui, "appearance-retro", i, dot, 13.0, now == c, &name);
            resp.on_hover_text(name);
            retro::keep(ui.painter(), dot);
            ui.painter().circle_filled(dot.center(), 13.0, color);
            if now == c {
                widgets::icon(ui.painter(), dot.center(), icons::CHECK, 13.0, ink_on(color));
            }
            if pressed {
                a.retro_color = Some(c);
                (state.hue, state.code) = (None, None);
                changed = true;
            }
        }
    });
    widgets::field(ui, tr(ANY_COLOR), Some(tr("Drag along the colors, or type a code.")), 344.0, |ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
        let mut typed = state.code.clone().unwrap_or_else(|| look::hex(used));
        let resp = widgets::text_field(ui, "appearance-retro-code", &mut typed, "#2be36a", 104.0, true);
        if resp.changed() {
            if let Some(c) = look::parse_hex(&typed) {
                a.retro_color = Some([c.r(), c.g(), c.b()]);
                state.hue = None;
                changed = true;
            }
            state.code = Some(typed);
        } else if !resp.has_focus() {
            state.code = None;
        }
        ui.add_space(12.0);
        let mut hue = state.hue.unwrap_or_else(|| Oklch::of(used).h);
        if hue_bar(ui, "appearance-retro-hue", tr(RETRO), 216.0, strip(), used, &mut hue) {
            (state.hue, state.code) = (Some(hue), None);
            let c = strip_color(hue);
            let c = [c.r(), c.g(), c.b()];
            changed |= now != c;
            a.retro_color = Some(c);
        }
    });
    widgets::separator(ui);
    let mut keep = a.retro_pictures();
    let options = [SegOption::new(false, tr("Monochrome")), SegOption::new(true, tr("In their colors"))];
    widgets::field(ui, tr(PICTURES), Some(tr(PICTURES_ABOUT)), 290.0, |ui| {
        if widgets::segmented(ui, "appearance-retro-pictures", &mut keep, &options, true) {
            a.retro_pictures = Some(keep);
            changed = true;
        }
    });
    changed
}

/// What the settings' search says of the usual theme's choices while Retro is on.
pub fn needs_normal(s: &crate::state::Snapshot) -> Option<&'static str> {
    (s.settings.appearance.theme() != WindowTheme::Normal).then_some(mark("Shown with the Normal theme"))
}

/// And of the glass's own controls while nothing is of glass.
pub fn needs_glass(s: &crate::state::Snapshot) -> Option<&'static str> {
    (!s.settings.appearance.has_glass()).then_some(mark("Shown while something is made of Glass"))
}

/// Of the colours and the background while Retro is on: the window has its own then, but the panels beside VRChat's menus are
/// still drawn in these, so they go only where there are no such panels.
pub fn needs_look(s: &crate::state::Snapshot) -> Option<&'static str> {
    let of_its_own = s.settings.appearance.theme() == WindowTheme::Retro && !orbiters_core::here::HERE.around();
    of_its_own.then_some(mark("Shown with the Normal theme"))
}

/// Of the font, which ASCII has of its own too.
pub fn needs_font(s: &crate::state::Snapshot) -> Option<&'static str> {
    let of_its_own = matches!(s.settings.appearance.theme(), WindowTheme::Retro | WindowTheme::Ascii) && !orbiters_core::here::HERE.around();
    of_its_own.then_some(mark("Shown with the Normal theme"))
}

/// And of Retro's while it is not.
pub fn needs_retro(s: &crate::state::Snapshot) -> Option<&'static str> {
    (s.settings.appearance.theme() != WindowTheme::Retro).then_some(mark("Shown with the Retro theme"))
}
