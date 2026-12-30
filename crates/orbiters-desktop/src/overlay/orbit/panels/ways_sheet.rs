//! What "Calibrate trackers" opens (batch 1295; the owner: "two clear ways of calibrating the trackers playspace"): fitting the avatar first, across
//! the page, then the two ways of calibrating the trackers' space side by side under a name of their own. Three things with three names, each a
//! button as large as its card.

use super::*;
use crate::overlay::orbit::before::Pick;
use crate::vr_space::{self, Way};
use orbiters_i18n::mark;

const FIT: Rect = Rect { min: Pos2 { x: 24.0, y: 12.0 }, max: Pos2 { x: 1000.0, y: 222.0 } };
/// The ways' own name, and the ways under it.
const NAME_Y: f32 = 254.0;
const WAYS_TOP: f32 = 282.0;
const WAYS_FOOT: f32 = 564.0;

/// What fitting the avatar is good for, and how.
pub const FIT_WHY: &str = mark("When your avatar's feet or hips don't follow yours.");
pub const FIT_HOW: &str = mark("Stand straight in the mirror, then pull both triggers.");
const SPACE: &str = mark("Your trackers' space");
const SPACE_WHY: &str = mark("When the trackers themselves show up in the wrong place.");

pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let mut out = Vec::new();
    // (Only the avatar that is worn can be fitted, and only to trackers.)
    if facts.before.is_some_and(|shown| shown.worn.trackers) {
        out.push(Item { action: Action::Before(Pick::Calibrate), rect: FIT, look: Look::SpaceFit });
    }
    if facts.space.status.can_shake() {
        let wide = (FIT.width() - 12.0) / 2.0;
        for (which, way) in vr_space::ways().into_iter().enumerate() {
            let rect = r(FIT.left() + which as f32 * (wide + 12.0), WAYS_TOP, wide, WAYS_FOOT - WAYS_TOP);
            out.push(Item { action: space_sheet::pick(SpacePick::Ask(way.ask)), rect, look: Look::SpaceWay(which) });
        }
    }
    out
}

pub(super) fn draw_page(p: &Painter, facts: &Facts) {
    let (name, font) = fitted(p, tr(SPACE), 21.0, weight::BOLD, 400.0, 15.0);
    let ink = look::label();
    let wide = p.layout_no_wrap(name.clone(), font.clone(), ink).size().x;
    p.text(pos2(FIT.left() + 4.0, NAME_Y), Align2::LEFT_CENTER, name, font, ink);
    let from = FIT.left() + 4.0 + wide + 16.0;
    // While one is under way it is said where it is guided; what stands is said here.
    let says = facts.space.status.view().filter(|v| !v.ways || !v.calls()).map_or(tr(SPACE_WHY), |v| v.title);
    let (says, font) = fitted(p, says, 17.0, weight::MEDIUM, FIT.right() - from, 12.0);
    p.text(pos2(from, NAME_Y + 1.0), Align2::LEFT_CENTER, says, font, look::muted());
}

fn ground(p: &Painter, rect: Rect, hovered: bool, pressed: bool) {
    let radius = look::radius(18.0);
    p.tile_filled(rect, radius, if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() });
    if hovered {
        p.tile_stroke(rect.shrink(1.0), radius, Stroke::new(2.0, look::accent()), egui::StrokeKind::Middle);
    }
}

/// The avatar's fitting: who stands there, its name and what it takes.
pub(super) fn draw_fit(p: &Painter, rect: Rect, hovered: bool, pressed: bool) {
    ground(p, rect, hovered, pressed);
    let tint = before_draw::tint(Pick::Calibrate);
    let disc = Rect::from_center_size(pos2(rect.left() + 112.0, rect.center().y), vec2(148.0, 148.0));
    p.circle_filled(disc.center(), 74.0, look::tonal(tint, look::tone(hovered, pressed)));
    widgets::icon(p, disc.center(), before_draw::icon(Pick::Calibrate), 92.0, look::bright(tint));
    let (x, width) = (disc.right() + 34.0, rect.right() - 24.0 - disc.right() - 34.0);
    let (name, font) = fitted(p, before_draw::name(Pick::Calibrate), 30.0, weight::BOLD, width, 20.0);
    p.text(pos2(x, rect.top() + 56.0), Align2::LEFT_CENTER, name, font, look::label());
    let y = space_sheet::in_room(p, pos2(x, rect.top() + 84.0), tr(FIT_WHY), [19.0, 17.0, 15.0], weight::MEDIUM, look::muted(), vec2(width, 50.0));
    space_sheet::in_room(p, pos2(x, y + 5.0), tr(FIT_HOW), [19.0, 17.0, 15.0], weight::SEMIBOLD, look::label(), vec2(width, rect.bottom() - 10.0 - y));
}

/// One of the two ways, small in the settings' card and large where one chooses.
pub(super) fn draw_way(p: &Painter, rect: Rect, way: &Way, hovered: bool, pressed: bool) {
    let large = rect.height() > 220.0;
    if large {
        ground(p, rect, hovered, pressed);
    } else {
        // On a card already: a shade over it, as its buttons.
        let radius = look::radius(14.0);
        p.tile_filled(rect, radius, if pressed { look::tile_down() } else { look::tile_hover() });
        if hovered {
            p.tile_stroke(rect, radius, Stroke::new(2.0, theme::alpha(look::label(), 0.6)), egui::StrokeKind::Inside);
        }
    }
    let (art, gap, fonts, name_font) = if large { (134.0, 16.0, [18.0, 16.5, 15.0], 26.0) } else { ((rect.height() - 98.0).min(76.0), 9.0, [14.5, 13.5, 12.5], 18.0) };
    let ground = if large { look::tile() } else { look::tile_hover() };
    vr_space::paint_art(p, Rect::from_center_size(pos2(rect.center().x, rect.top() + gap + art / 2.0), vec2(art, art)), way.art, 0.6, vr_space::Inks { ground, ..space_sheet::inks() });
    let width = rect.width() - if large { 48.0 } else { 20.0 };
    let (name, font) = fitted(p, way.name, name_font, weight::BOLD, width, 13.0);
    let y = rect.top() + gap + art + name_font * 0.5 + 6.0;
    p.text(pos2(rect.center().x, y), Align2::CENTER_CENTER, name, font, look::label());
    let top = y + name_font * 0.5 + 5.0;
    let made = |size: f32| {
        let mut job = egui::text::LayoutJob::simple(way.line.to_string(), look::font(size, weight::MEDIUM), look::muted(), width);
        job.halign = egui::Align::Center;
        p.layout_job(job)
    };
    let room = rect.bottom() - 6.0 - top;
    let line = fonts.into_iter().map(made).reduce(|a, b| if a.size().y <= room { a } else { b }).expect("three sizes");
    p.galley(pos2(rect.center().x, top), line, look::muted());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::orbit::before::{Shown, Worn};
    use crate::vr_space::{Ask, Calibration, SpaceStatus};

    fn page(trackers: bool, calibration: Calibration) -> Facts {
        Facts {
            before: Some(Shown { worn: Worn { trackers, ..Default::default() }, row: true, ways: true, ..Default::default() }),
            space: SpaceFacts { status: SpaceStatus { calibration, ..Default::default() }, page: SpacePage::Ways, ..Default::default() },
            ..Default::default()
        }
    }

    /// Three things, three names: the avatar's is not to be taken for the trackers' space.
    #[test]
    fn the_avatar_comes_first_and_largest_then_the_two_ways() {
        let of = |facts: &Facts| items(facts).iter().map(|i| i.action).collect::<Vec<_>>();
        let ways = [Ask::Calibrate, Ask::Shake].map(|a| space_sheet::pick(SpacePick::Ask(a)));
        let whole = page(true, Calibration::Ready);
        assert_eq!(of(&whole), [Action::Before(Pick::Calibrate), ways[0], ways[1]]);
        let laid = items(&whole);
        assert!(laid[1..].iter().all(|w| w.rect.area() < laid[0].rect.area() && w.rect.top() > laid[0].rect.bottom()));
        assert!(laid.iter().all(|i| i.rect.right() <= 1000.0 && i.rect.bottom() <= 576.0));
        assert_eq!(of(&page(false, Calibration::Lined { within_mm: 3 })), ways);
        assert_eq!(of(&page(true, Calibration::Looking)), [Action::Before(Pick::Calibrate)], "none while one is under way");
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                let [eight, shake] = vr_space::ways();
                let names = [before_draw::name(Pick::Calibrate), eight.name, shake.name, before_draw::name(Pick::Trackers)];
                assert_eq!(names.iter().collect::<std::collections::BTreeSet<_>>().len(), names.len(), "{language:?}: {names:?}");
            });
        }
    }

    /// Small and large, each way's words end within its button, at a size a headset reads.
    #[test]
    fn a_ways_words_fit_its_button_in_every_language() {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                for (wide, room, size) in [(216.0 - 20.0, 58.0, 12.5), (482.0 - 48.0, 84.0, 15.0)] {
                    for way in vr_space::ways() {
                        let high = measure_wrapped(way.line, &look::font(size, weight::MEDIUM), wide);
                        assert!(high <= room, "{language:?}: {} is {high} high in {room}", way.line);
                    }
                }
            });
        }
    }
}
