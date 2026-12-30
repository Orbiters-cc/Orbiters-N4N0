//! Settings, Appearance: the app's colours, its font and its background, each choice one press and drawn as what it gives.
//! Everything applies as it is chosen, to the page it is chosen on; one button puts Orbiters' own look back.

use super::appearance_looks as looks;
use super::{section_up_to, Cx, Job};
use crate::appearance::{self, Palette, ACCENTS, BACKGROUNDS, PALETTES, TINTS};
use egui::{pos2, vec2, Align2, Color32, ColorImage, Id, Painter, Rect, Response, Sense, Stroke, StrokeKind, Ui};
use orbiters_core::appearance::{AppearanceSettings, Background, BackgroundColors, BackgroundGrain, BackgroundStyle, CustomBlur, InterfaceSize, LensShape, Tint};
use orbiters_core::settings::Settings;
use orbiters_i18n::{mark, tr, tr_ctx};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::background::{self, Backdrop, Laid, Time};
use orbiters_ui::faces::{self, BUNDLED, INSTALLED};
use orbiters_ui::look::{self, Look, Oklch};
use orbiters_ui::photo::blur::Aperture;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, SegOption, Size, Variant};
use orbiters_ui::{icons, paint};
use std::collections::HashMap;
use std::sync::OnceLock;

// The cards.
pub const COLOURS: &str = mark("Colors");
pub const FONT: &str = mark("Font");
pub const BACKGROUND: &str = mark("Background");
/// Only that day, and for those who have it before (`orbiters_core::new_year`).
pub const NEW_YEAR: &str = mark("New Year's Day");
pub const NEW_YEAR_SHOWN: &str = mark("Fireworks today");
pub const NEW_YEAR_SHOWN_ABOUT: &str = mark("They rise over the background you chose, and menus in the headset close into them. What you chose stays, and is back as it was tomorrow.");
pub const NEW_YEAR_TRIAL: &str = mark("See it before the day");
pub const NEW_YEAR_TRIAL_ABOUT: &str = mark("All of New Year's Day, now. Only Orbiters' owners have this switch.");
pub const NEW_YEAR_THANKS: &str = mark("Thanks in the headset");
pub const NEW_YEAR_THANKS_ABOUT: &str = mark("What everybody sees once in VRChat, ten minutes into the new year. Shown as soon as you wear the headset and no menu is open. Only Orbiters' owners have this button.");
pub const NEW_YEAR_THANKS_SHOW: &str = mark("Show it now");
pub const NEW_YEAR_ONLY: &str = mark("Menus close with");
pub const NEW_YEAR_ONLY_ABOUT: &str = mark("In turn is what everybody has. With one of them, every menu in the headset closes with it.");
/// The fireworks menus close with, in the order of `orbiters_fireworks::shown::closings`, after all of them in turn.
const NEW_YEAR_CLOSINGS: [&str; 5] = [mark("In turn"), mark("Fireworks in bubbles"), mark("Paper planes"), mark("Peony"), mark("Crackling dragon eggs")];

// What the registry calls the controls that have no label of their own.
pub const RESET: &str = mark("Back to Orbiters' look");
pub const OWN_FONT: &str = mark("A font on this computer");

/// The website's specimen: the creator fonts draw Latin letters, so it is the same in every language.
const SPECIMEN: &str = "Your world, in your words.";

/// How many of this computer's fonts show before more are asked for.
const FONTS_FIRST: usize = 12;

#[derive(Default)]
pub struct State {
    /// The accent as typed, until it is a colour or left.
    hex: Option<String>,
    /// The hue held on the strip: greys have none of their own, so it stays where it was put.
    hue: Option<f32>,
    /// This computer's fonts, once asked for.
    fonts: Option<Job<Vec<(String, String)>>>,
    /// Their names, and where each one's specimen is read from.
    families: Option<Vec<(String, String)>>,
    fonts_open: bool,
    search: String,
    shown: usize,
    /// Specimens: a font's key to its picture, or that it has none.
    specimens: HashMap<String, Specimen>,
    /// A picture of the person's own being kept (`wallpaper_picture::keep`): its name, or why not.
    keeping: Option<Job<Result<String, String>>>,
    /// Why the last one was not kept.
    refused: Option<String>,
    /// The kept picture's tile: its name and its small picture, once read.
    tile: Option<(String, Job<Option<ColorImage>>, Option<egui::TextureHandle>)>,
    /// The first card's.
    looks: looks::State,
}

enum Specimen {
    Coming(Job<Option<ColorImage>>),
    Ready(egui::TextureHandle),
    None,
}

impl State {
    /// Screenshots: this computer's fonts shown as a list of these.
    pub(crate) fn stage_fonts(&mut self, names: &[&str]) {
        self.families = Some(names.iter().map(|n| (n.to_string(), String::new())).collect());
        self.fonts_open = true;
    }

    /// Whether Appearance holds decoded font specimen or wallpaper tile textures.
    pub(crate) fn has_unseen_cache(&self) -> bool {
        self.specimens.values().any(|s| matches!(s, Specimen::Ready(_))) || self.tile.as_ref().is_some_and(|t| t.2.is_some()) || self.looks.has_pictures()
    }

    /// Releases decoded font specimen textures and wallpaper tile thumbnail when leaving Appearance or Settings.
    pub(crate) fn release_pictures(&mut self) -> bool {
        if !self.has_unseen_cache() {
            return false;
        }
        self.specimens.clear();
        self.specimens.shrink_to_fit();
        self.tile = None;
        self.looks.release_pictures();
        true
    }
}

/// The sub-tab's cards; where each went is noted in `cards`. Whether the settings changed.
pub fn cards(ui: &mut Ui, cx: &mut Cx, state: &mut State, draft: &mut Settings, cards: &mut Vec<(&'static str, Rect)>) -> bool {
    let mut changed = false;
    let width = ui.available_width().min(1180.0);
    let mut card = |ui: &mut Ui, index: usize, title: &'static str, glyph: &str, about: &str, body: &mut dyn FnMut(&mut Ui)| {
        let r = ui.scope(|ui| section_up_to(ui, cx, width, index, glyph, tr(title), Some(about), |ui| body(ui)));
        cards.push((title, r.response.rect));
    };
    let reduced = draft.reduce_motion;
    let orbit = &mut draft.orbit;
    let a = &mut draft.appearance;
    let owner = cx.snap.new_year_trial;
    let days = &mut draft.new_year;
    if owner || cx.snap.new_year().here {
        card(ui, 7, NEW_YEAR, icons::SPARKLE, tr("A new year begins"), &mut |ui| {
            if owner {
                widgets::field(ui, tr(NEW_YEAR_TRIAL), Some(tr(NEW_YEAR_TRIAL_ABOUT)), 48.0, |ui| changed |= widgets::toggle(ui, "new-year-trial", &mut days.trial));
                widgets::separator(ui);
                let show = Button::new(tr(NEW_YEAR_THANKS_SHOW)).icon(icons::SPARKLE).variant(Variant::Secondary).size(Size::Sm).id_salt("new-year-thanks");
                widgets::field(ui, tr(NEW_YEAR_THANKS), Some(tr(NEW_YEAR_THANKS_ABOUT)), show.desired_width(ui), |ui| {
                    if show.show(ui).clicked() {
                        days.thanks_asked = days.thanks_asked.wrapping_add(1);
                        changed = true;
                    }
                });
                widgets::separator(ui);
                if days.trial {
                    heading(ui, tr(NEW_YEAR_ONLY), Some(tr(NEW_YEAR_ONLY_ABOUT)));
                    let chips = || NEW_YEAR_CLOSINGS.iter().enumerate().map(|(k, name)| widgets::Chip::new(tr(name)).selected(k == usize::from(days.only)).id_salt(("new-year-only", k)));
                    let widths: Vec<f32> = chips().map(|c| c.width(ui)).collect();
                    let (spots, h) = widgets::flow(&widths, ui.available_width(), widgets::CHIP_H, 8.0);
                    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                    let mut picked = None;
                    for (k, ((chip, at), w)) in chips().zip(&spots).zip(&widths).enumerate() {
                        let r = Rect::from_min_size(area.min + *at, vec2(w.min(area.width()), widgets::CHIP_H));
                        widgets::mark_control("new-year-only", "chip", r);
                        if chip.show_at(ui, r).pressed {
                            picked = Some(k as u8);
                        }
                    }
                    if let Some(k) = picked.filter(|k| *k != days.only) {
                        days.only = k;
                        changed = true;
                    }
                    ui.add_space(12.0);
                    widgets::separator(ui);
                }
            }
            let about = if reduced { tr("Reduce motion is on in App & updates: there are none.") } else { tr(NEW_YEAR_SHOWN_ABOUT) };
            widgets::field(ui, tr(NEW_YEAR_SHOWN), Some(about), 48.0, |ui| {
                let mut on = days.wanted();
                if widgets::toggle(ui, "new-year", &mut on) {
                    days.want(on);
                    changed = true;
                }
            });
        });
    }
    card(ui, 1, looks::THEME, icons::SPARKLE, tr("How everything in the window is drawn"), &mut |ui| {
        changed |= looks::theme_card(ui, &mut state.looks, a);
        widgets::separator(ui);
        logo_row(ui, a);
    });
    // Retro has its colours, letters and ground of its own. The panels beside VRChat's menus keep these ([`looks::needs_look`]), and the
    // window has them back with Normal.
    // Pixel art and ASCII are drawn in the person's own colours, ASCII in letters of its own.
    use orbiters_core::appearance::WindowTheme;
    let (retro, ascii, around) = (a.theme() == WindowTheme::Retro, a.theme() == WindowTheme::Ascii, orbiters_core::here::HERE.around());
    if !retro || around {
        let about = |usual: &'static str| if retro { tr(looks::MENUS_ABOUT) } else { usual };
        card(ui, 2, COLOURS, icons::PALETTE, about(tr("Text stays readable whatever you pick, and green, amber and red keep their meaning")), &mut |ui| changed |= colours(ui, state, a, orbit));
        if ascii && !around {
            card(ui, 3, FONT, icons::TEXT_T, tr(looks::ASCII_SIZE_ABOUT), &mut |ui| changed |= size(ui, a));
        } else {
            let usual = if ascii { tr(looks::ASCII_MENUS_ABOUT) } else { tr("Letters a font does not have, Japanese for one, come from the default") };
            card(ui, 3, FONT, icons::TEXT_T, about(usual), &mut |ui| changed |= font(ui, state, a));
        }
        card(ui, 4, BACKGROUND, icons::IMAGE, about(tr("Behind the window's pages: the backgrounds of profiles on orbiters.cc, or a picture of your own")), &mut |ui| changed |= backgrounds(ui, state, a, reduced));
    } else {
        card(ui, 3, FONT, icons::TEXT_T, tr(looks::SIZE_ABOUT), &mut |ui| changed |= size(ui, a));
    }
    // The avatar worn, on Home (batch 1252): in Retro too.
    let home = &mut draft.home;
    card(ui, 5, HOME, icons::HOUSE, tr("What Home shows beside its cards"), &mut |ui| {
        widgets::field(ui, tr(HOME_AVATAR), Some(tr(HOME_AVATAR_ABOUT)), 48.0, |ui| changed |= widgets::toggle(ui, "appearance-home-avatar", &mut home.character));
    });
    let can = !a.is_orbiters() || orbit.has_own_accent();
    let mut asked = false;
    card(ui, 6, RESET, icons::ARROW_COUNTER_CLOCKWISE, tr("The theme, the colors, the font, the size and the background, as they were."), &mut |ui| {
        ui.add_space(6.0);
        asked |= Button::new(tr("Reset")).icon(icons::ARROW_COUNTER_CLOCKWISE).size(Size::Sm).enabled(can).show(ui).clicked();
    });
    if asked {
        draft.appearance.reset();
        draft.orbit.accent_own = false;
        draft.orbit.accent = orbiters_core::settings::OrbitSettings::FIRST_ACCENT;
        (state.hex, state.hue) = (None, None);
        changed = true;
    }
    changed
}

/// The mark's animation: its grid, as pressing the mark in the sidebar opens it (it keeps what is chosen itself).
fn logo_row(ui: &mut Ui, a: &AppearanceSettings) {
    use super::logo_menu::{ask, chosen, ABOUT, TITLE};
    let name = chosen(a).name();
    let button = || Button::new(name).icon(icons::GRID_FOUR).size(Size::Sm).id_salt("appearance-logo");
    let wide = button().desired_width(ui);
    widgets::field(ui, tr(TITLE), Some(tr(ABOUT)), wide, |ui| {
        let resp = button().show(ui);
        widgets::mark_control("appearance-logo", "button", resp.rect);
        if resp.clicked() {
            ask(&resp);
        }
    });
}

// --- What every choice here is made of ---

/// A choice at `rect`: pressed or reached with the keyboard, its ring while it is the one, a fainter one under the pointer, a
/// clear one while it has the keys. `key` is what the settings' registry knows it by.
pub(super) fn choice(ui: &mut Ui, key: &'static str, n: usize, rect: Rect, radius: f32, chosen: bool, name: &str) -> (Response, bool) {
    let id = ui.scope_id().with((key, n));
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    widgets::mark_control(key, "tile", rect);
    let label = name.to_string();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, &label));
    let ctx = ui.ctx().clone();
    let on = anim::toggle(&ctx, id.with("on"), chosen, Spring::SNAPPY);
    let over = anim::toggle(&ctx, id.with("over"), resp.hovered(), Spring::SNAPPY);
    let p = ui.painter();
    if over > 0.01 && on < 0.99 {
        p.rect_stroke(rect.expand(2.0), theme::radius(orbiters_ui::looks::radius_around(radius, 2.0)), Stroke::new(1.5, theme::white(0.22 * over * (1.0 - on))), StrokeKind::Middle);
    }
    if on > 0.01 {
        p.rect_stroke(rect.expand(3.0), theme::radius(orbiters_ui::looks::radius_around(radius, 3.0)), Stroke::new(2.0, theme::alpha(theme::accent(), on)), StrokeKind::Middle);
    }
    if resp.has_focus() {
        p.rect_stroke(rect.expand(6.0), theme::radius(orbiters_ui::looks::radius_around(radius, 6.0)), Stroke::new(2.0, theme::fg()), StrokeKind::Middle);
    }
    let pressed = widgets::activated(&resp);
    (resp, pressed && !chosen)
}

/// A grid of `count` tiles (the choices of `key`) at least `min` wide and `h` high, over the rest of the width.
pub(super) fn grid(ui: &mut Ui, key: &str, count: usize, min: f32, h: f32, gap: f32, mut tile: impl FnMut(&mut Ui, usize, Rect)) {
    let w = ui.available_width();
    let n = (((w + gap) / (min + gap)).floor() as usize).clamp(1, count.max(1));
    let each = (w - gap * (n - 1) as f32) / n as f32;
    let rows = count.div_ceil(n);
    let (area, _) = ui.allocate_exact_size(vec2(w, rows as f32 * h + rows.saturating_sub(1) as f32 * gap), Sense::hover());
    for i in 0..count {
        let r = Rect::from_min_size(area.min + vec2((i % n) as f32 * (each + gap), (i / n) as f32 * (h + gap)), vec2(each, h));
        if ui.is_rect_visible(r) {
            tile(ui, i, r);
        } else {
            widgets::mark_control(key, "tile", r);
        }
    }
}

/// A row's name and what it says, above what fills the card's width under them.
pub(super) fn heading(ui: &mut Ui, label: &str, about: Option<&str>) {
    widgets::field(ui, label, about, 0.0, |_| {});
}

/// Orbiters' own glow, still.
fn glow(p: &Painter, r: Rect) {
    let blob = |at: egui::Pos2, size: f32, c: Color32| paint::shadow(&p.with_clip_rect(r.intersect(p.clip_rect())), Rect::from_center_size(at, vec2(size, size * 0.6)), size * 0.3, vec2(0.0, 0.0), size * 0.55, 0.0, c);
    // Clear of the corners, which are round.
    blob(pos2(r.left() + r.width() * 0.3, r.center().y - r.height() * 0.1), r.height() * 0.9, theme::alpha(theme::PURPLE, 0.2));
    blob(pos2(r.right() - r.width() * 0.26, r.center().y + r.height() * 0.06), r.height() * 0.8, theme::alpha(theme::BLUE, 0.15));
}

// --- Colours ---

fn colours(ui: &mut Ui, state: &mut State, a: &mut AppearanceSettings, orbit: &mut orbiters_core::settings::OrbitSettings) -> bool {
    let mut changed = false;
    heading(ui, tr("Palette"), Some(tr("The surfaces, the accent and the background's colors together.")));
    let mut picked: Option<&Palette> = None;
    grid(ui, "appearance-palette", PALETTES.len(), 150.0, 104.0, 14.0, |ui, i, r| {
        let palette = &PALETTES[i];
        let chosen = palette.is(a);
        let art = Rect::from_min_size(r.min, vec2(r.width(), 74.0));
        let (_, pressed) = choice(ui, "appearance-palette", i, art, 14.0, chosen, tr(palette.name));
        orbiters_ui::surface::drawing(ui.painter(), art.expand(1.0));
        // (Each choice here is shown in its own colours, in Retro too.)
        orbiters_ui::retro::keep(ui.painter(), art.expand(1.0));
        theme::in_tokens(&palette_tokens()[i], || palette_art(ui.painter(), art));
        named(ui.painter(), r, art, tr(palette.name), chosen);
        if pressed {
            picked = Some(palette);
        }
    });
    if let Some(palette) = picked {
        palette.apply(a);
        (state.hex, state.hue) = (None, None);
        changed = true;
    }
    ui.add_space(14.0);
    widgets::separator(ui);

    // The accent: some to press, then any.
    let wide = ACCENTS.len() as f32 * 38.0;
    widgets::field(ui, tr("Accent"), Some(tr("The main action, what is selected, and switches that are on.")), wide, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(wide, 36.0), Sense::hover());
        for (i, c) in ACCENTS.into_iter().enumerate() {
            let dot = Rect::from_center_size(pos2(r.left() + 19.0 + i as f32 * 38.0, r.center().y), vec2(26.0, 26.0));
            let color = Color32::from_rgb(c[0], c[1], c[2]);
            let name = look::hex(color);
            let (resp, pressed) = choice(ui, "appearance-accent", i, dot, 13.0, a.accent == c, &name);
            resp.on_hover_text(name);
            orbiters_ui::retro::keep(ui.painter(), dot.expand(1.0));
            ui.painter().circle_filled(dot.center(), 13.0, color);
            if a.accent == c {
                widgets::icon(ui.painter(), dot.center(), icons::CHECK, 13.0, ink_on(color));
            }
            if pressed {
                a.accent = c;
                (state.hex, state.hue) = (None, None);
                changed = true;
            }
        }
    });
    changed |= own_accent(ui, state, a);
    widgets::separator(ui);

    // The surfaces.
    let wide = TINTS.len() as f32 * 46.0;
    let about = tr!("What the greys lean to. {name} now.", name = tint_name(a.tint));
    widgets::field(ui, tr("Surfaces"), Some(&about), wide, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(wide, 40.0), Sense::hover());
        for (i, t) in TINTS.into_iter().enumerate() {
            let tile = Rect::from_center_size(pos2(r.left() + 23.0 + i as f32 * 46.0, r.center().y), vec2(34.0, 34.0));
            let (resp, pressed) = choice(ui, "appearance-tint", i, tile, 10.0, a.tint == t, tint_name(t));
            resp.on_hover_text(tint_name(t));
            let tokens = &tint_tokens()[i];
            let p = ui.painter();
            orbiters_ui::surface::drawing(p, tile.expand(1.0));
            orbiters_ui::retro::keep(p, tile.expand(1.0));
            p.rect_filled(tile, theme::radius(10.0), tokens.ink_950);
            p.rect_filled(tile.shrink(6.0), theme::radius(6.0), tokens.ink_800);
            p.rect_filled(tile.shrink(12.0), theme::radius(3.0), tokens.fg_3);
            p.rect_stroke(tile, theme::radius(10.0), Stroke::new(1.0, theme::white(0.14)), StrokeKind::Inside);
            if pressed {
                a.tint = t;
                changed = true;
            }
        }
    });

    if orbiters_core::here::HERE.around() {
        widgets::separator(ui);
        let mut own = orbit.has_own_accent();
        let menus = if orbiters_core::here::HERE.vr_overlay {
            tr("The color of Orbiters' panels beside VRChat's menus. Their own is picked in the headset, on the panels' settings.")
        } else {
            tr("The color of Orbiters' panels beside VRChat's menus. Their own is picked there, on the panels' settings.")
        };
        let options = [SegOption::new(false, tr("The app's accent")), SegOption::new(true, tr("Their own"))];
        widgets::field(ui, tr("Menus in VRChat"), Some(menus), 290.0, |ui| {
            if widgets::segmented(ui, "appearance-menus", &mut own, &options, true) {
                orbit.accent_own = own;
                if !own {
                    orbit.accent = orbiters_core::settings::OrbitSettings::FIRST_ACCENT;
                }
                changed = true;
            }
        });
    }
    changed
}

/// The palettes' colours, and the surfaces', worked out once.
fn palette_tokens() -> &'static [look::Tokens] {
    static TOKENS: OnceLock<Vec<look::Tokens>> = OnceLock::new();
    TOKENS.get_or_init(|| PALETTES.iter().map(|p| look::Tokens::of(&p.look())).collect())
}

fn tint_tokens() -> &'static [look::Tokens] {
    static TOKENS: OnceLock<Vec<look::Tokens>> = OnceLock::new();
    TOKENS.get_or_init(|| TINTS.iter().map(|t| look::Tokens::of(&Look { tint: appearance::tint(*t), accent: theme::base::ACCENT })).collect())
}

/// The hue strip's colour at `h` degrees, one of those that can be read on every surface.
pub(super) fn strip_color(h: f32) -> Color32 {
    Oklch { l: 0.8, c: 0.145, h }.color()
}

pub(super) const STRIP: usize = 48;

pub(super) fn strip() -> &'static [Color32; STRIP] {
    static STRIP_COLORS: OnceLock<[Color32; STRIP]> = OnceLock::new();
    STRIP_COLORS.get_or_init(|| std::array::from_fn(|i| strip_color(i as f32 / STRIP as f32 * 360.0)))
}

/// What is drawn on a swatch of `c`.
pub(super) fn ink_on(c: Color32) -> Color32 {
    if look::luminance(c) > 0.2 {
        theme::base::ON_ACCENT
    } else {
        Color32::WHITE
    }
}

/// A tile's name under its picture, the chosen one's brighter.
pub(super) fn named(p: &Painter, r: Rect, art: Rect, name: &str, chosen: bool) {
    let c = if chosen { theme::fg() } else { theme::fg_2() };
    widgets::text_truncated(p, pos2(r.left() + 4.0, art.bottom() + 17.0), Align2::LEFT_CENTER, &Txt::new(name, 12.5).weight(weight::MEDIUM).color(c), r.width() - 8.0);
}

/// A palette as the app looks in it: its page, a card, two lines, a button.
pub(super) fn palette_art(p: &Painter, r: Rect) {
    p.rect_filled(r, theme::radius(14.0), theme::ink_950());
    p.rect_stroke(r, theme::radius(14.0), Stroke::new(1.0, theme::white(0.1)), StrokeKind::Inside);
    let card = Rect::from_min_max(r.min + vec2(r.width() * 0.2, 14.0), r.max - vec2(12.0, 12.0));
    for (i, c) in [theme::accent(), theme::fg_4(), theme::fg_4()].into_iter().enumerate() {
        p.rect_filled(Rect::from_min_size(pos2(r.left() + 12.0, r.top() + 16.0 + i as f32 * 14.0), vec2(r.width() * 0.2 - 22.0, 5.0)), theme::radius(2.5), c);
    }
    p.rect_filled(card, theme::radius(9.0), theme::ink_800());
    let inner = card.shrink(10.0);
    p.rect_filled(Rect::from_min_size(inner.min, vec2(inner.width() * 0.62, 6.0)), theme::radius(3.0), theme::fg());
    p.rect_filled(Rect::from_min_size(inner.min + vec2(0.0, 12.0), vec2(inner.width() * 0.44, 5.0)), theme::radius(2.5), theme::fg_3());
    let pill = Rect::from_min_size(pos2(inner.right() - 40.0, inner.bottom() - 13.0), vec2(40.0, 13.0));
    p.rect_filled(pill, theme::radius(6.5), theme::accent());
    p.rect_filled(Rect::from_center_size(pill.center(), vec2(18.0, 3.0)), theme::radius(1.5), theme::on_accent());
}

/// Any accent: a hue, how vivid, or its code. The hue strip only has colours that can be read; a code that cannot is used
/// lightened, and the row says so.
fn own_accent(ui: &mut Ui, state: &mut State, a: &mut AppearanceSettings) -> bool {
    let mut changed = false;
    let set = Color32::from_rgb(a.accent[0], a.accent[1], a.accent[2]);
    let used = look::passing(set, appearance::tint(a.tint));
    let note = if used == set {
        tr("Drag along the colors, or type a code.").to_string()
    } else {
        tr!("{code} is too dark to read here: {used} is used, the nearest that can be.", code = look::hex(set), used = look::hex(used))
    };
    let preset = ACCENTS.contains(&a.accent);
    widgets::field(ui, tr("Your own accent"), Some(&note), 392.0, |ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
        let mut typed = state.hex.clone().unwrap_or_else(|| look::hex(set));
        let resp = widgets::text_field(ui, "appearance-accent-code", &mut typed, "#00da6d", 104.0, true);
        if resp.changed() {
            if let Some(c) = look::parse_hex(&typed) {
                a.accent = [c.r(), c.g(), c.b()];
                state.hue = None;
                changed = true;
            }
            state.hex = Some(typed);
        } else if !resp.has_focus() {
            state.hex = None;
        }
        // What it gives, beside the code (the field's own text ends inside its frame: the frame's room is added).
        ui.add_space(12.0);
        let (chip, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
        orbiters_ui::retro::keep(ui.painter(), Rect::from_center_size(chip.center(), vec2(28.0, 28.0)));
        ui.painter().circle_filled(chip.center(), 13.0, used);
        if !preset {
            ui.painter().circle_stroke(chip.center(), 16.0, Stroke::new(2.0, theme::accent()));
        }
        let mut hue = state.hue.unwrap_or_else(|| Oklch::of(set).h);
        if hue_bar(ui, "appearance-hue", tr("Your own accent"), 216.0, strip(), used, &mut hue) {
            let c = strip_color(hue);
            state.hue = Some(hue);
            state.hex = None;
            let c = [c.r(), c.g(), c.b()];
            changed |= a.accent != c;
            a.accent = c;
        }
    });
    changed
}

/// A bar of `colors`, all the hues, `width` wide, its knob in `used` at `hue` degrees: whether the pointer or the arrow keys moved it.
pub(super) fn hue_bar(ui: &mut Ui, key: &'static str, name: &str, width: f32, colors: &[Color32; STRIP], used: Color32, hue: &mut f32) -> bool {
    let (bar, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
    let id = ui.scope_id().with(key);
    let resp = ui.interact(bar, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
    widgets::mark_control(key, "slider", bar);
    resp.widget_info(|| egui::WidgetInfo::slider(true, f64::from(*hue), name));
    let track = Rect::from_center_size(bar.center(), vec2(bar.width(), 16.0));
    // (The colours themselves, in the retro theme too.)
    orbiters_ui::retro::keep(ui.painter(), track.expand(6.0));
    for (x, i) in [(track.left() + 8.0, 0), (track.right() - 8.0, 0)] {
        ui.painter().circle_filled(pos2(x, track.center().y), 8.0, colors[i]);
    }
    // One mesh, the colours running into each other.
    let mut mesh = egui::Mesh::default();
    for i in 0..=STRIP {
        let x = track.left() + 8.0 + i as f32 / STRIP as f32 * (track.width() - 16.0);
        let c = colors[i % STRIP];
        mesh.colored_vertex(pos2(x, track.top()), c);
        mesh.colored_vertex(pos2(x, track.bottom()), c);
        if i > 0 {
            let n = i as u32 * 2;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n + 1, n);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    let mut moved = false;
    if let (true, Some(pos)) = (resp.is_pointer_button_down_on() || resp.dragged(), resp.interact_pointer_pos()) {
        *hue = ((pos.x - track.left() - 8.0) / (track.width() - 16.0)).clamp(0.0, 1.0) * 359.0;
        moved = true;
    }
    if resp.has_focus() {
        let step = ui.input_mut(|i| {
            let by = |i: &mut egui::InputState, k| i.count_and_consume_key(egui::Modifiers::NONE, k) as f32;
            (by(i, egui::Key::ArrowRight) - by(i, egui::Key::ArrowLeft)) * 4.0
        });
        if step != 0.0 {
            *hue = (*hue + step).rem_euclid(360.0);
            moved = true;
        }
        ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        ui.painter().rect_stroke(track.expand(4.0), theme::radius(12.0), Stroke::new(2.0, theme::fg()), StrokeKind::Middle);
    }
    let knob = pos2(track.left() + 8.0 + *hue / 359.0 * (track.width() - 16.0), track.center().y);
    ui.painter().circle_filled(knob, 11.0, theme::ink_950());
    ui.painter().circle_filled(knob, 8.5, used);
    moved
}

fn tint_name(t: Tint) -> &'static str {
    match t {
        Tint::Zinc => tr_ctx("surfaces", "Zinc"),
        Tint::Graphite => tr_ctx("surfaces", "Graphite"),
        Tint::Slate => tr_ctx("surfaces", "Slate"),
        Tint::Moss => tr_ctx("surfaces", "Moss"),
        Tint::Stone => tr_ctx("surfaces", "Stone"),
        Tint::Plum => tr_ctx("surfaces", "Plum"),
        Tint::Black => tr_ctx("surfaces", "Black"),
    }
}

// --- Font ---

fn font(ui: &mut Ui, state: &mut State, a: &mut AppearanceSettings) -> bool {
    let mut changed = false;
    ui.add_space(8.0);
    let mut picked: Option<String> = None;
    grid(ui, "appearance-font", BUNDLED.len() + 1, 220.0, 78.0, 12.0, |ui, i, r| {
        let (key, name) = match i.checked_sub(1).map(|k| &BUNDLED[k]) {
            None => (String::new(), tr("Orbiters' own").to_string()),
            Some(b) => (b.id.to_string(), b.name.to_string()),
        };
        if specimen_tile(ui, state, "appearance-font", i, r, &key, &name, a.font == key) {
            picked = Some(key);
        }
    });
    ui.add_space(12.0);
    widgets::separator(ui);

    // This computer's.
    let installed = a.font.strip_prefix(INSTALLED).map(str::to_string);
    let about = match &installed {
        Some(family) => tr!("{font} now. It is drawn at Orbiters' size, so pages keep their layout.", font = family),
        None => tr("Any font installed here, drawn at Orbiters' size so pages keep their layout.").to_string(),
    };
    widgets::field(ui, tr(OWN_FONT), Some(&about), 160.0, |ui| {
        let label = if state.fonts_open { tr("Hide") } else { tr("Choose a font") };
        if Button::new(label).icon(if state.fonts_open { icons::CARET_UP } else { icons::CARET_DOWN }).size(Size::Sm).show(ui).clicked() {
            state.fonts_open = !state.fonts_open;
        }
    });
    if state.fonts_open {
        if let Some(family) = own_fonts(ui, state, installed.as_deref()) {
            picked = Some(format!("{INSTALLED}{family}"));
        }
    }
    if let Some(key) = picked {
        a.font = key;
        changed = true;
    }
    widgets::separator(ui);
    changed | size(ui, a)
}

/// How large the window's words and everything else in it are.
fn size(ui: &mut Ui, a: &mut AppearanceSettings) -> bool {
    let mut changed = false;
    let sizes = [SegOption::new(InterfaceSize::Small, tr_ctx("size", "Small")), SegOption::new(InterfaceSize::Default, tr_ctx("size", "Default")), SegOption::new(InterfaceSize::Large, tr_ctx("size", "Large"))];
    widgets::field(ui, tr("Size"), Some(tr("Of the text and everything in the window.")), 260.0, |ui| {
        changed |= widgets::segmented(ui, "appearance-size", &mut a.size, &sizes, true);
    });
    changed
}

/// The computer's fonts, found by a thread, as rows of the page: a search, then the first of them. The family pressed.
fn own_fonts(ui: &mut Ui, state: &mut State, chosen: Option<&str>) -> Option<String> {
    if state.families.is_none() {
        let job = state.fonts.get_or_insert_with(|| {
            Job::spawn(ui.ctx(), || {
                let path = |f: &faces::Installed| f.regular().map(|(p, i)| format!("{i}:{}", p.display())).unwrap_or_default();
                faces::installed().iter().map(|f| (f.family.clone(), path(f))).collect()
            })
        });
        match job.take() {
            Some(found) => state.families = Some(found),
            None => {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                widgets::text(ui.painter(), r.left_center(), Align2::LEFT_CENTER, &Txt::new(tr("Reading this computer's fonts…"), 12.5).color(theme::fg_3()));
                return None;
            }
        }
    }
    let width = ui.available_width();
    if widgets::search_field_clearable(ui, "appearance-font-search", &mut state.search, tr("Search this computer's fonts…"), width).changed() {
        state.shown = FONTS_FIRST;
    }
    ui.add_space(12.0);
    let wanted = orbiters_core::search::fold(&state.search);
    let families = state.families.take().unwrap_or_default();
    let mut found: Vec<&(String, String)> = families.iter().filter(|(f, _)| orbiters_core::search::fold(f).contains(&wanted)).collect();
    // The one chosen comes first, until something is searched.
    if wanted.is_empty() {
        found.sort_by_key(|(f, _)| Some(f.as_str()) != chosen);
    }
    let shown = found.len().min(state.shown.max(FONTS_FIRST));
    let mut picked = None;
    if found.is_empty() {
        widgets::text(ui.painter(), ui.cursor().min + vec2(0.0, 12.0), Align2::LEFT_CENTER, &Txt::new(tr("No font of that name here."), 12.5).color(theme::fg_3()));
        ui.add_space(28.0);
    }
    grid(ui, "appearance-installed", shown, 220.0, 78.0, 12.0, |ui, i, r| {
        let (family, path) = found[i];
        if !path.is_empty() && !state.specimens.contains_key(family) {
            let path = path.clone();
            let job = Job::spawn(ui.ctx(), move || {
                let (index, file) = path.split_once(':')?;
                faces::specimen(&std::fs::read(file).ok()?, index.parse().ok()?, SPECIMEN, 40.0)
            });
            state.specimens.insert(family.clone(), Specimen::Coming(job));
        }
        if specimen_tile(ui, state, "appearance-installed", i, r, family, family, Some(family.as_str()) == chosen) {
            picked = Some(family.clone());
        }
    });
    let more = found.len() - shown;
    if more > 0 {
        ui.add_space(8.0);
        let label = tr!("Show more ({count} more)", count = more);
        if Button::new(&label).variant(Variant::Ghost).size(Size::Sm).show(ui).clicked() {
            state.shown = shown + FONTS_FIRST * 4;
        }
    }
    ui.add_space(8.0);
    state.families = Some(families);
    picked
}

/// A font as a tile: the specimen in it, its name under. Whether it was pressed.
#[allow(clippy::too_many_arguments)]
fn specimen_tile(ui: &mut Ui, state: &mut State, control: &'static str, n: usize, r: Rect, key: &str, name: &str, chosen: bool) -> bool {
    let (_, pressed) = choice(ui, control, n, r, 12.0, chosen, name);
    let p = ui.painter().clone();
    p.rect_filled(r, theme::radius(12.0), theme::surface_soft());
    // (Retro writes everything in a face of its own: the default is shown as the others are, by a picture of it.)
    let own = key.is_empty() && orbiters_ui::retro::on();
    let key = if own { "own" } else { key };
    if !state.specimens.contains_key(key) {
        let made = if own { faces::own_specimen(SPECIMEN, 40.0) } else if key.is_empty() { None } else { BUNDLED.iter().find(|b| b.id == key).and_then(|b| faces::specimen(b.bytes(), 0, SPECIMEN, 40.0)) };
        let made = made.map_or(Specimen::None, |image| Specimen::Ready(ui.ctx().load_texture(format!("specimen-{key}"), image, egui::TextureOptions::LINEAR)));
        state.specimens.insert(key.to_string(), made);
    }
    if let Some(Specimen::Coming(job)) = state.specimens.get_mut(key) {
        if let Some(image) = job.take() {
            let made = image.map_or(Specimen::None, |image| Specimen::Ready(ui.ctx().load_texture(format!("specimen-{key}"), image, egui::TextureOptions::LINEAR)));
            state.specimens.insert(key.to_string(), made);
        }
    }
    let words = pos2(r.left() + 16.0, r.top() + 28.0);
    let room = r.width() - 32.0;
    match state.specimens.get(key) {
        Some(Specimen::Ready(t)) => {
            // Drawn at twice its size, so it is crisp at 200 %.
            let size = t.size_vec2() / 2.0;
            let k = (room / size.x).min(1.0);
            let at = Rect::from_min_size(pos2(words.x, words.y - size.y * k / 2.0), size * k);
            p.image(t.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), theme::fg());
        }
        Some(Specimen::Coming(_)) => {
            p.rect_filled(Rect::from_min_size(pos2(words.x, words.y - 5.0), vec2(room * 0.7, 10.0)), theme::radius(5.0), theme::white(0.06));
        }
        _ if key.is_empty() => {
            // The default, whichever is chosen now.
            let p = &p;
            widgets::text_truncated(p, words, Align2::LEFT_CENTER, &Txt::new(SPECIMEN, 18.0), room);
        }
        _ => {
            widgets::text_truncated(&p, words, Align2::LEFT_CENTER, &Txt::new(name, 18.0), room);
        }
    }
    let c = if chosen { theme::fg() } else { theme::fg_3() };
    widgets::text_truncated(&p, pos2(words.x, r.bottom() - 18.0), Align2::LEFT_CENTER, &Txt::new(name, 11.5).color(c), room - 18.0);
    if chosen {
        widgets::icon(&p, pos2(r.right() - 20.0, r.bottom() - 18.0), icons::CHECK, 13.0, theme::accent());
    }
    pressed
}

// --- Background ---

/// The scenes' names are the website's, the same in every language; their captions are its too.
fn scene_words(b: Background) -> (&'static str, &'static str) {
    match b {
        Background::None => ("Orbiters", tr("Keep it understated")),
        Background::AeroShards => ("Aero Shards 1", tr("Sculpted light")),
        Background::AeroShards2 => ("Aero Shards 2", tr("Glass prisms in flowing light")),
        Background::Grainient => ("Grainient", tr("Soft, flowing color")),
        Background::GradientWaves => ("Gradient Waves", tr("A luminous horizon")),
        Background::PatternWaves => ("Pattern Waves", tr("Dots rolling like silk")),
        Background::GradientAscii => ("Gradient ASCII", tr("A horizon drawn in characters")),
        Background::LeafShadow => ("Window Light", tr("Leaves swaying in the light")),
        Background::NeonGlyphs => ("Neon Glyphs", tr("Letters drifting in neon light")),
        Background::WoolStitches => ("Wool Stitches", tr("Knitted wool drifting slowly")),
        Background::SheddingMoon => ("Shedding Moon", tr("A moon the wind carries off as dust")),
        Background::LanternHill => ("Lantern Hill", tr("A lantern in a tree under a big moon")),
        Background::RingedGiant => ("Ringed Giant", tr("A banded planet turning in its rings")),
        Background::KoiPond => ("Koi Pond", tr("Koi under water the pointer ripples")),
        Background::RainOnGlass => ("Rain on Glass", tr("Street lights behind a wet window")),
        Background::DottedNebula => ("Dotted Nebula", tr("Glowing gas in dots; press to ring it")),
        Background::Picture => (tr("Your picture"), tr("A picture or a video")),
        Background::SeeThrough => (tr("See-through"), tr("Your desktop, behind the window")),
    }
}

/// A picture of the person's own (batch 1129 E3): the file picker, then the copy kept on a thread of its own.
fn choose_picture(ui: &Ui, state: &mut State) {
    let kinds = crate::wallpaper_picture::kinds();
    let Some(path) = rfd::FileDialog::new()
        .set_title(tr("Choose a picture or a video for the background"))
        .add_filter(tr("Pictures and videos"), &kinds)
        .add_filter(tr("Pictures"), &crate::wallpaper_picture::KINDS)
        .add_filter(tr("Videos"), &orbiters_core::appearance::VIDEO_KINDS)
        .pick_file()
    else {
        return;
    };
    state.refused = None;
    state.keeping = Some(Job::spawn(ui.ctx(), move || crate::wallpaper_picture::keep_any(&path).map_err(|e| e.to_string())));
}

/// The kept picture's tile, small: read once per name.
fn picture_tile(ui: &Ui, state: &mut State, name: &str) -> Option<egui::TextureHandle> {
    if state.tile.as_ref().is_none_or(|t| t.0 != name) {
        let read = name.to_string();
        let job = Job::spawn(ui.ctx(), move || {
            let shown = crate::wallpaper_picture::load_card(&read)?;
            let [w, h] = shown.image.size;
            let k = (320.0 / w as f32).max(180.0 / h as f32).min(1.0);
            let small = image::imageops::resize(
                &image::RgbaImage::from_raw(w as u32, h as u32, shown.image.as_raw().to_vec())?,
                ((w as f32 * k) as u32).max(1),
                ((h as f32 * k) as u32).max(1),
                image::imageops::FilterType::Triangle,
            );
            Some(ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw()))
        });
        state.tile = Some((name.to_string(), job, None));
    }
    let (_, job, texture) = state.tile.as_mut()?;
    if texture.is_none() {
        if let Some(Some(image)) = job.take() {
            *texture = Some(ui.ctx().load_texture("orbiters-appearance-picture", image, egui::TextureOptions::LINEAR)); // i18n: not shown (a texture's name)
        }
    }
    texture.clone()
}

fn backgrounds(ui: &mut Ui, state: &mut State, a: &mut AppearanceSettings, reduced: bool) -> bool {
    let mut changed = false;
    // A picture just kept: it is the background now; the one before it is given back.
    if let Some(done) = state.keeping.as_mut().and_then(|j| j.take()) {
        state.keeping = None;
        match done {
            Ok(name) => {
                let before = std::mem::replace(&mut a.picture, name);
                crate::wallpaper_picture::forget(&before, &a.picture);
                a.background = Background::Picture;
                changed = true;
            }
            Err(why) => state.refused = Some(why),
        }
    }
    if state.keeping.as_mut().is_some_and(|j| j.died()) {
        state.keeping = None;
        state.refused = Some(tr("The picture could not be read.").into());
    }
    ui.add_space(8.0);
    let mut picked = None;
    let mut choose = false;
    let kept = orbiters_core::appearance::is_kept_name(&a.picture).then(|| a.picture.clone());
    let thumb = kept.as_deref().and_then(|name| picture_tile(ui, state, name));
    let keeping = state.keeping.as_ref().is_some_and(Job::running);
    // See-through comes last, where the system can.
    let tiles = BACKGROUNDS.len() + 1 + usize::from(crate::see_through::can().see_through);
    grid(ui, "appearance-background", tiles, 150.0, 146.0, 14.0, |ui, i, r| {
        if i == BACKGROUNDS.len() {
            // A picture of one's own: the one kept, or the way to choose one.
            let art = Rect::from_min_size(r.min, vec2(r.width(), 100.0));
            let (name, caption) = scene_words(Background::Picture);
            let chosen = a.background == Background::Picture && kept.is_some();
            let (_, pressed) = choice(ui, "appearance-background", i, art, 14.0, chosen, name);
            let p = ui.painter();
            orbiters_ui::surface::drawing(p, art.expand(1.0));
            p.rect_filled(art, theme::radius(14.0), theme::ink_850());
            match &thumb {
                Some(t) => {
                    orbiters_ui::retro::keep(p, art.expand(1.0));
                    paint::squircle_texture(p, art, [theme::squircle(14.0); 4], t.id(), super::launcher::cover_uv(t.size_vec2(), art.size()), Color32::WHITE);
                }
                None if keeping => orbiters_ui::feedback::spinner(p, art.center(), 10.0, 2.2, theme::fg_3()),
                None => {
                    p.rect_stroke(art.shrink(1.0), theme::radius(13.0), Stroke::new(1.5, theme::white(0.14)), StrokeKind::Inside);
                    widgets::icon(p, art.center() - vec2(0.0, 8.0), icons::IMAGE, 24.0, theme::fg_3());
                    widgets::text(p, art.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, &Txt::new(tr("Choose a picture or video"), 11.5).weight(weight::MEDIUM).color(theme::fg_2()));
                }
            }
            if thumb.is_some() && kept.as_deref().is_some_and(orbiters_core::appearance::is_video_name) {
                // A video: its mark at the corner, on a dark round so it reads over any picture.
                let c = art.left_bottom() + vec2(18.0, -18.0);
                p.circle_filled(c, 12.0, theme::black(0.55));
                widgets::icon(p, c, icons::PLAY, 12.0, Color32::WHITE);
            }
            if chosen {
                let c = art.right_top() + vec2(-18.0, 18.0);
                p.circle_filled(c, 11.0, theme::accent());
                widgets::icon(p, c, icons::CHECK, 13.0, theme::on_accent());
            }
            named(p, r, art, name, chosen);
            widgets::text_truncated(p, pos2(r.left() + 4.0, art.bottom() + 35.0), Align2::LEFT_CENTER, &Txt::new(caption, 11.5).color(theme::fg_3()), r.width() - 8.0);
            if pressed && !keeping {
                match &kept {
                    Some(_) => picked = Some(Background::Picture),
                    None => choose = true,
                }
            }
            return;
        }
        let b = BACKGROUNDS.get(i).copied().unwrap_or(Background::SeeThrough);
        let art = Rect::from_min_size(r.min, vec2(r.width(), 100.0));
        let (name, caption) = scene_words(b);
        let chosen = a.background == b;
        let (_, pressed) = choice(ui, "appearance-background", i, art, 14.0, chosen, name);
        let p = ui.painter();
        orbiters_ui::surface::drawing(p, art.expand(1.0));
        orbiters_ui::retro::keep(p, art.expand(1.0));
        let bare = |p: &egui::Painter| {
            p.rect_filled(art, theme::radius(14.0), theme::ink_950());
            glow(p, art);
            p.rect_stroke(art, theme::radius(14.0), Stroke::new(1.0, theme::white(0.1)), StrokeKind::Inside);
        };
        if b == Background::None {
            // (What it is where it shows: in the usual look's colours.)
            if orbiters_ui::retro::on() {
                theme::in_tokens(&look::Tokens::of(&appearance::look(a)), || bare(p));
            } else {
                bare(p);
            }
        } else if b == Background::SeeThrough {
            see_through_art(p, art);
        } else {
            p.rect_filled(art, theme::radius(14.0), theme::ink_950());
            let drawn = appearance::backdrop_in(appearance::scene(b), a.background_colors, a.accent);
            // A page-wide scene, small.
            let laid = Laid { picture: true, radius: 14.0, size: Some(art.size() * 2.4), ..Laid::PAGE };
            background::paint(p, Id::unique(("appearance-scene", i)), art, &drawn, Time::STILL, laid);
        }
        if chosen {
            let c = art.right_top() + vec2(-18.0, 18.0);
            p.circle_filled(c, 11.0, theme::accent());
            widgets::icon(p, c, icons::CHECK, 13.0, theme::on_accent());
        }
        named(p, r, art, name, chosen);
        widgets::text_truncated(p, pos2(r.left() + 4.0, art.bottom() + 35.0), Align2::LEFT_CENTER, &Txt::new(caption, 11.5).color(theme::fg_3()), r.width() - 8.0);
        if pressed {
            picked = Some(b);
        }
    });
    if let Some(b) = picked {
        a.background = b;
        changed = true;
    }
    if choose {
        choose_picture(ui, state);
    }
    if let Some(why) = state.refused.clone() {
        ui.add_space(6.0);
        orbiters_ui::feedback::banner(ui, Id::unique(("appearance-picture-refused", &why)), widgets::Tone::Danger, &why, false);
    }
    if a.background == Background::Picture && kept.is_some() {
        let video = kept.as_deref().is_some_and(orbiters_core::appearance::is_video_name);
        ui.add_space(10.0);
        widgets::separator(ui);
        let (change, remove) = (Button::new(tr("Change")).icon(icons::IMAGE).variant(Variant::Secondary).size(Size::Sm), Button::new(tr("Remove")).icon(icons::TRASH).variant(Variant::Ghost).size(Size::Sm));
        let wide = change.desired_width(ui) + remove.desired_width(ui) + 8.0;
        let about = if video { tr(VIDEO_ABOUT) } else { tr(PICTURE_ABOUT) };
        widgets::field(ui, tr("Your picture"), Some(about), wide, |ui| {
            if remove.id_salt("appearance-picture-remove").show(ui).clicked() {
                crate::wallpaper_picture::forget(&a.picture, "");
                a.picture.clear();
                a.background = Background::None;
                state.tile = None;
                changed = true;
            }
            ui.add_space(8.0);
            if change.enabled(!keeping).id_salt("appearance-picture-change").show(ui).clicked() {
                choose_picture(ui, state);
            }
        });
        if video {
            widgets::separator(ui);
            widgets::field(ui, tr(SPEED), Some(tr(SPEED_ABOUT)), 284.0, |ui| {
                let speeds = orbiters_core::appearance::SPEEDS;
                let mut speed = a.custom.bounded().speed;
                if widgets::slider(ui, "appearance-speed", &mut speed, speeds, 0.05, |v| format!("{v:.2}×")) {
                    a.custom.speed = speed;
                    changed = true;
                }
            });
        }
        changed |= custom_look(ui, a);
        changed |= style_rows(ui, a);
        if video || a.custom.rain {
            widgets::separator(ui);
            let note = if reduced { tr("Reduce motion is on in App & updates: it stands still.") } else { tr(MOTION_WHY) };
            let mut now = Moves::of(a);
            let options = [SegOption::new(Moves::Never, tr("Still")), SegOption::new(Moves::AtRest, tr("Not while playing")), SegOption::new(Moves::Always, tr_ctx("motion", "Always"))];
            widgets::field(ui, tr("Motion"), Some(note), 320.0, |ui| {
                if widgets::segmented(ui, "appearance-motion", &mut now, &options, true) {
                    (a.animate, a.animate_while_playing) = (now != Moves::Never, now == Moves::Always);
                    changed = true;
                }
            });
        }
        return changed;
    }
    if a.background == Background::SeeThrough {
        return changed | see_through_rows(ui, a);
    }
    if a.background != Background::None {
        ui.add_space(10.0);
        widgets::separator(ui);
        let sets = [BackgroundColors::Own, BackgroundColors::Accent, BackgroundColors::Aurora, BackgroundColors::Ember, BackgroundColors::Lagoon, BackgroundColors::Daydream];
        let wide = sets.len() as f32 * 58.0;
        let about = tr!("{name} now.", name = colors_name(a.background_colors));
        widgets::field(ui, tr("Background's colors"), Some(&about), wide, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(wide, 40.0), Sense::hover());
            for (i, set) in sets.into_iter().enumerate() {
                let tile = Rect::from_center_size(pos2(r.left() + 29.0 + i as f32 * 58.0, r.center().y), vec2(48.0, 32.0));
                let (resp, pressed) = choice(ui, "appearance-background-colors", i, tile, 10.0, a.background_colors == set, colors_name(set));
                resp.on_hover_text(colors_name(set));
                swatches(ui.painter(), tile, &appearance::backdrop_in(appearance::scene(a.background), set, a.accent));
                if pressed {
                    a.background_colors = set;
                    changed = true;
                }
            }
        });
        changed |= style_rows(ui, a);
        widgets::separator(ui);
        let note = if reduced { tr("Reduce motion is on in App & updates: it stands still.") } else { tr(MOTION_WHY) };
        let mut now = Moves::of(a);
        let options = [SegOption::new(Moves::Never, tr("Still")), SegOption::new(Moves::AtRest, tr("Not while playing")), SegOption::new(Moves::Always, tr_ctx("motion", "Always"))];
        widgets::field(ui, tr("Motion"), Some(note), 320.0, |ui| {
            if widgets::segmented(ui, "appearance-motion", &mut now, &options, true) {
                (a.animate, a.animate_while_playing) = (now != Moves::Never, now == Moves::Always);
                changed = true;
            }
        });
    }
    changed
}

/// A window with another one and a wall seen through it.
fn see_through_art(p: &egui::Painter, art: Rect) {
    let clipped = p.with_clip_rect(art.intersect(p.clip_rect()));
    p.rect_filled(art, theme::radius(14.0), theme::mix(theme::ink_600(), theme::accent(), 0.35));
    let other = Rect::from_min_size(art.min + vec2(art.width() * 0.08, 14.0), vec2(art.width() * 0.5, 58.0));
    clipped.rect_filled(other, theme::radius(8.0), theme::fg_2());
    clipped.rect_filled(Rect::from_min_size(other.min, vec2(other.width(), 12.0)), 0.0, theme::fg_4());
    let window = Rect::from_min_max(art.min + vec2(art.width() * 0.3, 32.0), art.max - vec2(12.0, 12.0));
    clipped.rect_filled(window, theme::radius(10.0), theme::alpha(theme::ink_950(), 0.72));
    clipped.rect_stroke(window, theme::radius(10.0), Stroke::new(1.0, theme::white(0.2)), StrokeKind::Inside);
    clipped.rect_filled(Rect::from_min_size(window.min + vec2(12.0, 14.0), vec2(window.width() * 0.5, 5.0)), 0.0, theme::fg());
}

/// How the desktop is seen: the blur, of those this system has, and how dark it is.
fn see_through_rows(ui: &mut Ui, a: &mut AppearanceSettings) -> bool {
    let mut changed = false;
    let can = crate::see_through::can();
    ui.add_space(10.0);
    if !can.see_through {
        // (Chosen on another computer.)
        orbiters_ui::feedback::banner(ui, Id::unique("appearance-see-through"), widgets::Tone::Warn, tr("Windows cannot be see-through on this computer yet: the window is drawn plain."), false);
        return changed;
    }
    if !crate::see_through::is_made() {
        orbiters_ui::feedback::banner(ui, Id::unique("appearance-see-through"), widgets::Tone::Ok, tr("The window opens again by itself on this page to become see-through, once it has no work to finish."), false);
        ui.add_space(6.0);
    }
    widgets::separator(ui);
    let percent = |v: f32| format!("{v:.0} %");
    let about = match can.steps {
        [] => tr(SEE_BLUR_ABOUT).to_string(),
        [_] => tr("This desktop cannot blur what is behind a window.").to_string(),
        steps => tr!("This system has {count} amounts of it: the nearest one is taken.", count = steps.len()),
    };
    let wide = if can.steps.len() == 1 { 0.0 } else { 284.0 };
    widgets::field(ui, tr(SEE_BLUR), Some(&about), wide, |ui| {
        if can.steps.len() == 1 {
            return;
        }
        let mut blur = f32::from(can.nearest(a.see_through.blur));
        if widgets::slider(ui, "appearance-see-blur", &mut blur, 0.0..=100.0, 1.0, percent) {
            a.see_through.blur = can.nearest(blur.round() as u8);
            changed = true;
        }
    });
    widgets::separator(ui);
    widgets::field(ui, tr(SEE_DARK), Some(tr(SEE_DARK_ABOUT)), 284.0, |ui| {
        let mut darkness = f32::from(a.see_through.darkness.min(100));
        if widgets::slider(ui, "appearance-see-darkness", &mut darkness, 0.0..=100.0, 1.0, percent) {
            a.see_through.darkness = darkness.round() as u8;
            changed = true;
        }
    });
    changed
}

pub const SEE_BLUR: &str = mark("Blur behind the window");
pub const SEE_BLUR_ABOUT: &str = mark("How strongly what is behind it is blurred. Your system does it, at no cost to the app.");
pub const SEE_DARK: &str = mark("Darkness over the desktop");
pub const SEE_DARK_ABOUT: &str = mark("At 0 the window is as clear as its text stays readable, even over a white desktop.");

/// What the settings' search says of those two while the window is not see-through.
pub fn needs_see_through(s: &crate::state::Snapshot) -> Option<&'static str> {
    let shown = s.settings.appearance.background == Background::SeeThrough && crate::see_through::can().see_through;
    looks::needs_look(s).or((!shown).then_some(mark("Shown with the See-through background")))
}

/// How the background is drawn, whichever it is (batch 1260): its style, and how big that style's pixels or characters are.
fn style_rows(ui: &mut Ui, a: &mut AppearanceSettings) -> bool {
    let mut changed = false;
    widgets::separator(ui);
    let options = [
        SegOption::new(BackgroundStyle::Normal, tr_ctx("background style", "Normal")),
        SegOption::new(BackgroundStyle::PixelArt, tr("Pixel art")),
        SegOption::new(BackgroundStyle::Ascii, tr("ASCII")),
    ];
    let mut style = a.background_style();
    widgets::field(ui, tr(STYLE), Some(tr(STYLE_ABOUT)), widgets::segmented_width(ui, &options, true), |ui| {
        if widgets::segmented(ui, "appearance-background-style", &mut style, &options, true) {
            a.background_style = Some(style);
            changed = true;
        }
    });
    if style != BackgroundStyle::Normal {
        widgets::separator(ui);
        let about = if style == BackgroundStyle::Ascii { tr("How big each character is.") } else { tr("How big each pixel is.") };
        let options = [
            SegOption::new(BackgroundGrain::Small, tr_ctx("background style", "Small")),
            SegOption::new(BackgroundGrain::Medium, tr_ctx("background style", "Medium")),
            SegOption::new(BackgroundGrain::Large, tr_ctx("background style", "Large")),
        ];
        widgets::field(ui, tr(GRAIN), Some(about), widgets::segmented_width(ui, &options, true), |ui| {
            changed |= widgets::segmented(ui, "appearance-background-grain", &mut a.background_grain, &options, true);
        });
    }
    changed
}

pub const STYLE: &str = mark("Background's style");
pub const STYLE_ABOUT: &str = mark("Redraws any background, a picture or video of your own too, in big dithered pixels or in characters.");
pub const GRAIN: &str = mark("Style's size");
pub const RAIN: &str = mark("Rain on it");
pub const RAIN_ABOUT: &str = mark("Drops run down a misted window in front of it. The pointer wipes the mist.");
pub const PICTURE_ABOUT: &str = mark("Kept in Orbiters' own folder at a large screen's size, and darkened as much as the words over it need.");
pub const VIDEO_ABOUT: &str = mark("A copy is kept in Orbiters' own folder, so it stays when the file is moved. It plays without sound while this window is in front and in use, and stands still at its last picture otherwise. With Best look it plays behind the pages around VRChat's menus too.");
pub const SPEED: &str = mark("Video speed");
pub const SPEED_ABOUT: &str = mark("From a quarter of its speed to twice as fast. Changes as it plays.");
pub const FILTER_ABOUT: &str = mark("A color laid over it to dim it. Words stay readable at every setting: anything they still need is darkened.");
pub const BLUR_ABOUT: &str = mark("Softens it behind the pages. Lens spreads its highlights into the lens's shape.");

/// The filter's colours: the page's own dark first (none kept: the look of before at 30 %), then darks, the accent, a light.
const FILTERS: [Option<[u8; 3]>; 7] = [None, Some([0, 0, 0]), Some([0x0b, 0x10, 0x2a]), Some([0x24, 0x10, 0x2e]), Some([0x0c, 0x22, 0x18]), Some([0xff, 0xff, 0xff]), Some([0xf4, 0xe6, 0xd0])];

fn filter_name(c: Option<[u8; 3]>, accent: bool) -> &'static str {
    match c {
        _ if accent => tr("The app's accent"),
        None => tr("The page's own dark"),
        Some([0, 0, 0]) => tr("Black"),
        Some([0x0b, 0x10, 0x2a]) => tr("Night blue"),
        Some([0x24, 0x10, 0x2e]) => tr("Plum"),
        Some([0x0c, 0x22, 0x18]) => tr("Forest"),
        Some([0xff, 0xff, 0xff]) => tr("White"),
        Some(_) => tr("Warm light"),
    }
}

fn blur_name(b: CustomBlur) -> &'static str {
    match b {
        CustomBlur::Off => tr("None"),
        CustomBlur::Gaussian => tr("Gaussian"),
        CustomBlur::Lens => tr("Lens"),
        CustomBlur::Directional => tr("Directional"),
    }
}

pub fn shape_name(s: LensShape) -> &'static str {
    match s {
        LensShape::Round => tr("Round"),
        LensShape::Hexagon => tr("Hexagon"),
        LensShape::Pentagon => tr("Pentagon"),
        LensShape::Octagon => tr("Octagon"),
        LensShape::Star => tr("Star"),
    }
}

/// An opening's name, as [`shape_name`] says it.
pub fn aperture_name(a: Aperture) -> &'static str {
    shape_name(crate::wallpaper_picture::lens_shape(a))
}

/// A row of lens shape tiles over `width` (the custom background's blur, the depth blur of Edit in 3D and of a 3D capture
/// set as background): each the highlight it makes on the dark, its name under it. The one pressed, when another than
/// `chosen`.
pub fn shape_row(ui: &mut Ui, key: &'static str, chosen: Aperture, width: f32) -> Option<Aperture> {
    let n = Aperture::ALL.len() as f32;
    let step = (width / n).min(58.0);
    let (r, _) = ui.allocate_exact_size(vec2(step * n, 64.0), Sense::hover());
    let mut picked = None;
    for (i, shape) in Aperture::ALL.into_iter().enumerate() {
        let tile = Rect::from_min_size(pos2(r.left() + 4.0 + i as f32 * step, r.top() + 2.0), vec2(step - 8.0, 42.0));
        let name = aperture_name(shape);
        let (resp, pressed) = choice(ui, key, i, tile, 10.0, chosen == shape, name);
        resp.on_hover_text(name);
        let p = ui.painter();
        p.rect_filled(tile, theme::radius(10.0), theme::ink_950());
        paint_aperture(p, tile, shape, Color32::from_rgb(0xff, 0xe9, 0xc4));
        let c = if chosen == shape { theme::fg() } else { theme::fg_3() };
        widgets::text_truncated(p, pos2(tile.center().x, tile.bottom() + 11.0), Align2::CENTER_CENTER, &Txt::new(name, 10.5).color(c), step - 2.0);
        if pressed {
            picked = Some(shape);
        }
    }
    picked
}

/// A lens shape's tile: the highlight its opening makes, a soft bright shape on the dark (what an out-of-focus light becomes).
pub fn paint_aperture(p: &Painter, r: Rect, aperture: Aperture, color: Color32) {
    let outline = aperture.outline();
    let c = r.center();
    let radius = r.height().min(r.width()) * 0.36;
    // Its glow, then its body: the shape at three sizes, fainter outward.
    for (grow, alpha) in [(1.35, 0.10), (1.15, 0.22), (1.0, 0.9)] {
        let fill = theme::alpha(color, alpha);
        if outline.is_empty() {
            p.circle_filled(c, radius * grow, fill);
        } else {
            let points: Vec<egui::Pos2> = outline.iter().map(|[x, y]| c + vec2(*x, *y) * radius * grow).collect();
            // A fan from the middle (the star is not convex).
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(c, fill);
            for q in &points {
                mesh.colored_vertex(*q, fill);
            }
            let n = points.len() as u32;
            for i in 0..n {
                mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
            }
            p.add(mesh);
        }
    }
}

/// The filter over the person's own picture or video, and its blur: one row each, as every setting. Whether the settings
/// changed.
fn custom_look(ui: &mut Ui, a: &mut AppearanceSettings) -> bool {
    let mut changed = false;
    let mut look = a.custom.bounded();
    let accent = a.accent;
    let accent_is = |look: &orbiters_core::appearance::CustomLook| look.filter_color == Some(accent);
    widgets::separator(ui);
    let options: Vec<(Option<[u8; 3]>, bool)> = FILTERS.iter().map(|c| (*c, false)).chain(std::iter::once((Some(accent), true))).collect();
    let wide = options.len() as f32 * 46.0;
    let now = if accent_is(&look) { tr("The app's accent") } else { filter_name(look.filter_color, false) };
    let about = format!("{} {}", tr(FILTER_ABOUT), tr!("{name} now.", name = now));
    widgets::field(ui, tr("Filter color"), Some(&about), wide, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(wide, 40.0), Sense::hover());
        for (i, (c, is_accent)) in options.into_iter().enumerate() {
            let tile = Rect::from_center_size(pos2(r.left() + 23.0 + i as f32 * 46.0, r.center().y), vec2(36.0, 32.0));
            let chosen = if is_accent { accent_is(&look) } else { look.filter_color == c && !accent_is(&look) };
            let name = filter_name(c, is_accent);
            let (resp, pressed) = choice(ui, "appearance-filter-color", i, tile, 10.0, chosen, name);
            resp.on_hover_text(name);
            let fill = c.map_or_else(theme::ink_950, |[r, g, b]| Color32::from_rgb(r, g, b));
            let p = ui.painter();
            orbiters_ui::retro::keep(p, tile.expand(1.0));
            p.rect_filled(tile, theme::radius(10.0), fill);
            p.rect_stroke(tile, theme::radius(10.0), Stroke::new(1.0, theme::white(0.16)), StrokeKind::Inside);
            if pressed {
                look.filter_color = c;
                changed = true;
            }
        }
    });
    widgets::separator(ui);
    widgets::field(ui, tr("Filter opacity"), Some(tr("How much the filter dims it.")), 284.0, |ui| {
        let mut percent = look.filter_opacity * 100.0;
        if widgets::slider(ui, "appearance-filter-opacity", &mut percent, 0.0..=orbiters_core::appearance::FILTER_MOST * 100.0, 1.0, |v| format!("{v:.0} %")) {
            look.filter_opacity = percent / 100.0;
            changed = true;
        }
    });
    widgets::separator(ui);
    let kinds = [CustomBlur::Off, CustomBlur::Gaussian, CustomBlur::Lens, CustomBlur::Directional];
    let options: Vec<SegOption<CustomBlur>> = kinds.iter().map(|k| SegOption::new(*k, blur_name(*k))).collect();
    widgets::field(ui, tr("Blur"), Some(tr(BLUR_ABOUT)), widgets::segmented_width(ui, &options, true), |ui| {
        if widgets::segmented(ui, "appearance-blur", &mut look.blur, &options, true) {
            changed = true;
        }
    });
    if look.blur != CustomBlur::Off {
        widgets::separator(ui);
        widgets::field(ui, tr("Blur strength"), None, 284.0, |ui| {
            let mut percent = look.blur_amount * 100.0;
            if widgets::slider(ui, "appearance-blur-amount", &mut percent, 5.0..=100.0, 1.0, |v| format!("{v:.0} %")) {
                look.blur_amount = percent / 100.0;
                changed = true;
            }
        });
    }
    if look.blur == CustomBlur::Lens {
        widgets::separator(ui);
        let wide = LensShape::ALL.len() as f32 * 58.0;
        widgets::field(ui, tr("Lens shape"), Some(tr("The shape its highlights take.")), wide, |ui| {
            let chosen = crate::wallpaper_picture::aperture(look.lens_shape);
            if let Some(shape) = shape_row(ui, "appearance-lens-shape", chosen, wide) {
                look.lens_shape = crate::wallpaper_picture::lens_shape(shape);
                changed = true;
            }
        });
    }
    widgets::separator(ui);
    widgets::field(ui, tr(RAIN), Some(tr(RAIN_ABOUT)), 48.0, |ui| changed |= widgets::toggle(ui, "appearance-rain", &mut look.rain));
    if changed {
        a.custom = look;
    }
    changed
}

pub const MOTION_WHY: &str = mark("It moves while this window is in front and in use, and rests after half a minute. Not while playing: while VRChat or SteamVR runs it costs a game nothing.");

pub const HOME: &str = mark("Home");
pub const HOME_AVATAR: &str = mark("Show my avatar on Home");
pub const HOME_AVATAR_ABOUT: &str = mark("The avatar you wear stands beside Home's cards, when a Unity project on this computer has it.");

/// The settings' two switches about motion, as the one choice they are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Moves {
    Never,
    AtRest,
    Always,
}

impl Moves {
    fn of(a: &AppearanceSettings) -> Moves {
        match (a.animate, a.animate_while_playing) {
            (false, _) => Moves::Never,
            (true, false) => Moves::AtRest,
            (true, true) => Moves::Always,
        }
    }
}

fn colors_name(c: BackgroundColors) -> &'static str {
    match c {
        BackgroundColors::Own => tr("Its own colors"),
        BackgroundColors::Accent => tr("The app's accent"),
        BackgroundColors::Aurora => tr("Aurora"),
        BackgroundColors::Ember => tr("Ember"),
        BackgroundColors::Lagoon => tr("Lagoon"),
        BackgroundColors::Daydream => tr("Daydream"),
    }
}

/// Three colours in one tile: the darkest wide, the others on it.
fn swatches(p: &Painter, r: Rect, b: &Backdrop) {
    orbiters_ui::retro::keep(p, r.expand(1.0));
    p.rect_filled(r, theme::radius(10.0), b.colors[0]);
    p.rect_stroke(r, theme::radius(10.0), Stroke::new(1.0, theme::white(0.14)), StrokeKind::Inside);
    p.circle_filled(r.center() - vec2(8.0, 0.0), 8.0, b.colors[1]);
    p.circle_filled(r.center() + vec2(8.0, 0.0), 8.0, b.colors[2]);
}

/// What the settings' search says of the picture's row while no picture of one's own is the background.
pub fn needs_picture(s: &crate::state::Snapshot) -> Option<&'static str> {
    looks::needs_look(s).or_else(|| s.settings.appearance.shown_picture().is_none().then_some(mark("Shown with a picture of your own as the background")))
}

/// What the settings' search says of the video's speed while no video of one's own is the background.
pub fn needs_video(s: &crate::state::Snapshot) -> Option<&'static str> {
    looks::needs_look(s).or_else(|| (!s.settings.appearance.shown_picture().is_some_and(orbiters_core::appearance::is_video_name)).then_some(mark("Shown with a video of your own as the background")))
}

/// What the settings' search says of those that need something else.
pub fn needs_background(s: &crate::state::Snapshot) -> Option<&'static str> {
    looks::needs_look(s).or(match s.settings.appearance.background {
        Background::None => Some(mark("Shown with a background")),
        // A picture stands still and keeps its own colours.
        Background::Picture | Background::SeeThrough => Some(mark("Shown with an animated background")),
        _ => None,
    })
}

/// What the settings' search says of the background's style: any background has one.
pub fn needs_any(s: &crate::state::Snapshot) -> Option<&'static str> {
    let a = &s.settings.appearance;
    let none = matches!(a.background, Background::None | Background::SeeThrough) || (a.background == Background::Picture && a.shown_picture().is_none());
    looks::needs_look(s).or(none.then_some(mark("Shown with a background")))
}

/// And of how big it is.
pub fn needs_style(s: &crate::state::Snapshot) -> Option<&'static str> {
    needs_any(s).or((s.settings.appearance.background_style() == BackgroundStyle::Normal).then_some(mark("Shown with the Pixel art or ASCII style")))
}

/// What the settings' search says of the closings an owner tries one by one.
pub fn needs_new_year_trial(s: &crate::state::Snapshot) -> Option<&'static str> {
    (!s.settings.new_year.trial).then_some(mark("Shown when “See it before the day” is on"))
}

/// What the settings' search says of motion: a background that moves, a scene or a video of one's own.
pub fn needs_motion(s: &crate::state::Snapshot) -> Option<&'static str> {
    let a = &s.settings.appearance;
    // (Rain moves over a still picture too.)
    if a.shown_picture().is_some_and(|name| a.custom.rain || orbiters_core::appearance::is_video_name(name)) {
        return looks::needs_look(s);
    }
    needs_background(s)
}
