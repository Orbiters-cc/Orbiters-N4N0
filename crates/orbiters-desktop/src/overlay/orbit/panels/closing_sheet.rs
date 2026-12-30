//! "Closing effect", from Appearance on the sheet of settings, in a headset: what a menu does as it closes (`overlay::closing`), each shown by the
//! very shaders it closes with, and the fire's colour. All on the page at once, nothing scrolls: what each does is said under the page as it is pointed at.

use super::*;
use orbiters_core::settings::{ClosingEffect, OrbitSettings};
use crate::closing_look::{name, COLOUR, STILL, TITLE, WHY};
use orbiters_i18n::tr;

const X: f32 = 20.0;
const WIDE: f32 = 1024.0 - X * 2.0;
const GAP: f32 = 14.0;
const TOP: f32 = 46.0;
const CHOICE_W: f32 = (WIDE - GAP * 3.0) / 4.0;
/// Inside a choice, round its picture.
const FRAME: f32 = 8.0;
const PICTURE_W: f32 = CHOICE_W - FRAME * 2.0;
/// As the pictures are (`closing_look::preview::SIZE`): how much smaller they are on the page.
pub const PICTURE_SCALE: f32 = PICTURE_W / crate::closing_look::preview::SIZE[0];
const PICTURE_H: f32 = PICTURE_SCALE * crate::closing_look::preview::SIZE[1];
/// Under it, its name.
const NAME_H: f32 = 34.0;
const CHOICE_H: f32 = FRAME + PICTURE_H + NAME_H;
const ACROSS: usize = 4;
const ROWS: usize = ClosingEffect::ALL.len().div_ceil(ACROSS);
const COLOUR_TOP: f32 = TOP + (CHOICE_H + GAP) * ROWS as f32;
const COLOUR_H: f32 = 118.0;
const SWATCH: f32 = 44.0;

/// The effects' pictures as the page's textures, in the order of [`ClosingEffect::ALL`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClosingFacts {
    pub pictures: [Option<egui::TextureId>; ClosingEffect::ALL.len()],
    /// Reduce motion is on: menus close without one.
    pub still: bool,
}

pub(super) fn choice_rect(i: usize) -> Rect {
    r(X + (i % ACROSS) as f32 * (CHOICE_W + GAP), TOP + (i / ACROSS) as f32 * (CHOICE_H + GAP), CHOICE_W, CHOICE_H)
}

pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let chosen = facts.orbit.closing;
    let mut out: Vec<Item> = ClosingEffect::ALL
        .into_iter()
        .enumerate()
        .map(|(i, effect)| Item { action: Action::Set(Pick::Closing(effect)), rect: choice_rect(i), look: Look::ClosingChoice { effect, on: effect == chosen } })
        .collect();
    // The bar lies where the menus' own colour's does on the sheet of settings: it is read by the same measure ([`hue_at`]).
    let bar = settings_sheet::hue_bar();
    let y = COLOUR_TOP + COLOUR_H - 16.0 - SWATCH;
    out.push(Item { action: Action::Set(Pick::Hue), rect: Rect::from_min_size(pos2(bar.left(), y + 2.0), vec2(bar.width(), 40.0)), look: Look::HueBar });
    let left = bar.right() + 26.0;
    let step = (X + WIDE - 18.0 - left - SWATCH) / (OrbitSettings::FIRES.len() - 1) as f32;
    for i in 0..OrbitSettings::FIRES.len() {
        out.push(Item { action: Action::Set(Pick::FireSwatch(i)), rect: r(left + i as f32 * step, y, SWATCH, SWATCH), look: Look::FireSwatch(i) });
    }
    out
}

/// What the page is, over the choices (the tabs over it say only "All tools"), and the card of the fire's colour under them.
pub(super) fn draw_page(p: &Painter, facts: &Facts) {
    let (title, font) = (tr(TITLE), look::font(18.0, weight::SEMIBOLD));
    let at = pos2(X + 4.0, TOP / 2.0 + 2.0);
    let end = p.text(at, Align2::LEFT_CENTER, title, font, look::label()).right() + 12.0;
    let (words, font) = fitted(p, tr(if facts.closing.still { STILL } else { WHY }), 14.5, weight::MEDIUM, X + WIDE - end, 11.0);
    p.text(pos2(end, at.y + 1.0), Align2::LEFT_CENTER, words, font, look::muted());
    let card = r(X, COLOUR_TOP, WIDE, COLOUR_H);
    let fill = if look::retro() { look::header() } else { theme::alpha(theme::ink_850(), 0.82) };
    p.tile_filled(card, look::radius(look::CARD_RADIUS), fill);
    p.tile_stroke(card, look::radius(look::CARD_RADIUS), Stroke::new(1.0, Color32::from_white_alpha(16)), egui::StrokeKind::Inside);
    let font = look::font(18.0, weight::SEMIBOLD);
    p.text(pos2(card.left() + 18.0, card.top() + 26.0), Align2::LEFT_CENTER, fit(p, tr(COLOUR), &font, WIDE - 36.0), font, look::label());
}

pub(super) fn draw_choice(p: &Painter, rect: Rect, effect: ClosingEffect, on: bool, facts: &Facts, hovered: bool, pressed: bool) {
    let radius = look::radius(look::CARD_RADIUS);
    p.tile_filled(rect, radius, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
    let stage = Rect::from_min_size(rect.min + vec2(FRAME, FRAME), vec2(PICTURE_W, PICTURE_H));
    // A dark place, as the worlds these are seen in most.
    p.tile_filled(stage, look::radius(look::CARD_RADIUS - FRAME), Color32::from_rgb(13, 15, 20));
    if let Some(id) = ClosingEffect::ALL.iter().position(|e| *e == effect).and_then(|i| facts.closing.pictures[i]) {
        // The retro look keeps to its one colour, but these are what they are.
        COLOURS.with(|l| l.borrow_mut().push(stage));
        p.image(id, stage, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    if on {
        p.tile_stroke(rect, radius, Stroke::new(3.0, look::accent()), egui::StrokeKind::Inside);
        let mark = pos2(rect.right() - 20.0, stage.bottom() + NAME_H / 2.0);
        p.circle_filled(mark, 10.0, look::accent());
        widgets::icon(p, mark, icons::CHECK, 13.0, look::on_accent());
    }
    let (words, font) = fitted(p, name(effect), 18.0, weight::BOLD, NAME_W, LEAST_NAME);
    p.text(pos2(rect.left() + 12.0, stage.bottom() + NAME_H / 2.0), Align2::LEFT_CENTER, words, font, look::label());
}

/// A name's room, beside the mark of the one chosen, and how small it may be written for it.
const NAME_W: f32 = CHOICE_W - 12.0 - 34.0;
const LEAST_NAME: f32 = 13.0;

pub(super) fn draw_swatch(p: &Painter, rect: Rect, i: usize, facts: &Facts, hovered: bool) {
    COLOURS.with(|l| l.borrow_mut().push(rect));
    let [red, green, blue] = OrbitSettings::FIRES[i];
    p.circle_filled(rect.center(), rect.width() / 2.0 - if hovered { 2.0 } else { 5.0 }, Color32::from_rgb(red, green, blue));
    if facts.orbit.closing_color == OrbitSettings::FIRES[i] {
        p.circle_stroke(rect.center(), rect.width() / 2.0 - 1.0, Stroke::new(3.0, Color32::WHITE));
    }
}

/// The way here, in the head of Appearance on the sheet of settings: what is chosen now.
pub(super) fn draw_open(p: &Painter, rect: Rect, hovered: bool, pressed: bool) {
    p.tile_filled(rect, look::radius(14.0), if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
    widgets::icon(p, pos2(rect.left() + 22.0, rect.center().y), icons::SPARKLE, 19.0, look::label());
    let (words, font) = fitted(p, tr(TITLE), 17.0, weight::SEMIBOLD, rect.width() - 40.0 - 34.0, 12.0);
    p.text(pos2(rect.left() + 40.0, rect.center().y), Align2::LEFT_CENTER, words, font, look::label());
    widgets::icon(p, pos2(rect.right() - 18.0, rect.center().y), icons::CARET_RIGHT, 18.0, look::label());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::closing_look::says;
    use orbiters_i18n::{in_language, Language};

    /// Every choice and every colour is on the page, a laser's size, and on nothing else; one choice is lit, the one saved.
    #[test]
    fn every_effect_and_colour_is_on_the_page_at_once() {
        for closing in ClosingEffect::ALL {
            let facts = Facts { sheet: Some(Sheet::Closing), orbit: OrbitSettings { closing, ..Default::default() }, ..Facts::default() };
            let items = items(&facts);
            for (n, a) in items.iter().enumerate() {
                assert!(a.rect.left() >= X && a.rect.right() <= 1024.0 - X && a.rect.top() >= 16.0 && a.rect.bottom() <= 576.0 - 16.0, "{:?}", a.rect);
                assert!(a.rect.width() >= 40.0 && a.rect.height() >= 40.0, "a laser's size");
                assert!(items[n + 1..].iter().all(|b| !a.rect.intersects(b.rect)), "{:?} on another", a.look);
            }
            let lit: Vec<_> = items.iter().filter_map(|i| if let Look::ClosingChoice { effect, on: true } = i.look { Some(effect) } else { None }).collect();
            assert_eq!(lit, [closing]);
        }
    }

    /// Said in each language, each name whole under its picture in the app's font.
    #[test]
    fn the_effects_are_said_in_each_language() {
        for language in Language::ALL {
            in_language(language, || {
                for effect in ClosingEffect::ALL {
                    if language != Language::En {
                        assert_ne!(says(effect), in_language(Language::En, || says(effect)), "{language:?}");
                    }
                    let wide = measure(name(effect), &look::font(LEAST_NAME, weight::BOLD));
                    assert!(wide <= NAME_W, "{:?} in {language:?}: {wide} of {NAME_W}", name(effect));
                }
            });
        }
    }
}
