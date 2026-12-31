//! VR settings' page "Where N4N0 shows" in the headset (batch 1304): VRChat's wheel, its Quick Menu, the wrist, each a card with its drawing and its
//! switch, and under it what belongs to it alone. Names, drawings and what opens the menu with none of them are `crate::where_shown`'s, the window's too.

use super::space_sheet::{draw_card_title, in_room, inks, pick, row, HIGH, LEFT, PAD, RIGHT};
use super::*;
use crate::where_shown::{self, Where};

const TOP: f32 = 12.0;
const FOOT: f32 = 492.0;
const ART: f32 = 148.0;
/// Under the cards, at the left: back to VR settings. What is said of the three stands beside it.
const BACK: Rect = Rect { min: Pos2 { x: 24.0, y: 506.0 }, max: Pos2 { x: 318.0, y: 564.0 } };

fn card(which: usize) -> Rect {
    let wide = (RIGHT - LEFT.left() - 24.0) / 3.0;
    r(LEFT.left() + which as f32 * (wide + 12.0), TOP, wide, FOOT - TOP)
}

pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let shown = &facts.space.shown;
    let mut out = Vec::new();
    for (i, place) in Where::ALL.into_iter().enumerate() {
        let (card, on) = (card(i), shown.on[i]);
        out.push(Item { action: pick(SpacePick::Show(place, !on)), rect: r(card.right() - 104.0, card.top() + 8.0, 96.0, HIGH), look: Look::SpaceSwitch(on) });
        // What belongs to one is there while it is on.
        if !on || place == Where::QuickMenu {
            continue;
        }
        for (hand, rect) in row(card, 0, &[1.0, 1.0]).into_iter().enumerate() {
            let (action, label, chosen) = match place {
                Where::Wheel => (SpacePick::WheelHand(hand, !shown.hands[hand]), [tr("Left hand"), tr("Right hand")][hand], shown.hands[hand]),
                // The card's name says "wrist" already: a language with a long word for it says the side alone.
                _ => (SpacePick::Wrist(hand), [tr_ctx("on the wrist's card", "Left wrist"), tr_ctx("on the wrist's card", "Right wrist")][hand], shown.wrist == hand),
            };
            out.push(Item { action: pick(action), rect, look: Look::SpaceChoice { label, on: chosen } });
        }
    }
    // (In a Mac's headset this page is all there is of the VR settings.)
    if facts.mac_headset {
        return out;
    }
    out.push(Item { action: pick(SpacePick::Page(SpacePage::Cards)), rect: BACK, look: Look::SpaceButton { icon: icons::ARROW_LEFT, label: tr(crate::vr_space::TITLE), main: false } });
    out
}

pub(super) fn draw_page(p: &Painter, facts: &Facts) {
    let shown = &facts.space.shown;
    for (i, place) in Where::ALL.into_iter().enumerate() {
        let (card, on) = (card(i), shown.on[i]);
        p.tile_filled(card, look::radius(18.0), look::tile());
        where_shown::paint(p, r(card.left() + PAD, card.top() + 18.0, ART, ART), place, on, inks());
        // Its name under its drawing, where a card's title is measured from its top.
        let words = Rect::from_min_max(pos2(card.left(), card.top() + ART + 18.0), card.max);
        let y = draw_card_title(p, words, place.name(), PAD);
        let foot = row(card, 0, &[1.0])[0].top() - 10.0;
        in_room(p, pos2(card.left() + PAD, y), place.why(), [16.0, 15.0, 13.5], weight::MEDIUM, look::muted(), vec2(card.width() - 2.0 * PAD, foot - y));
    }
    if let Some(note) = &shown.note {
        let x = BACK.right() + 20.0;
        in_room(p, pos2(x, BACK.top() + 2.0), note, [16.0, 14.5, 13.0], weight::MEDIUM, look::label(), vec2(RIGHT - x, BACK.height() + 6.0));
    }
}

pub(super) fn caption(pick: SpacePick) -> Option<(&'static str, &'static str)> {
    Some(match pick {
        SpacePick::Page(SpacePage::Shows) => (tr(where_shown::TITLE), tr("Around the wheel, the Quick Menu, or on your wrist")),
        SpacePick::Show(place, on) => (place.name(), if on { tr("Shows N4N0 there") } else { tr("Hides N4N0 there") }),
        SpacePick::WheelHand(hand, _) => ([tr("Left hand"), tr("Right hand")][hand.min(1)], Where::Wheel.name()),
        SpacePick::Wrist(hand) => ([tr("Left wrist"), tr("Right wrist")][hand.min(1)], tr("The wrist the watch is on.")),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::where_shown::{eight, Shown};

    fn facts(settings: &orbiters_core::settings::Settings) -> Facts {
        Facts { space: SpaceFacts { page: SpacePage::Shows, shown: Shown::of(settings), ..Default::default() }, ..Facts::default() }
    }

    /// Every way of having them: a switch for each that says what it is, what belongs to one only while it is on, and always the way back; all large
    /// enough for a laser and apart.
    #[test]
    fn each_of_the_eight_ways_has_its_switches_and_only_what_belongs_to_what_is_on() {
        for (on, settings) in eight() {
            let items = items(&facts(&settings));
            let has = |action: SpacePick| items.iter().any(|i| i.action == pick(action));
            for (i, place) in Where::ALL.into_iter().enumerate() {
                assert!(has(SpacePick::Show(place, !on[i])) && !has(SpacePick::Show(place, on[i])), "{place:?} in {on:?}");
            }
            assert_eq!((has(SpacePick::WheelHand(0, false)), has(SpacePick::WheelHand(1, false))), (on[0], on[0]), "{on:?}");
            assert_eq!((has(SpacePick::Wrist(0)), has(SpacePick::Wrist(1))), (on[2], on[2]), "{on:?}");
            assert!(has(SpacePick::Page(SpacePage::Cards)));
            for (i, a) in items.iter().enumerate() {
                assert!(a.rect.height() >= 58.0 && a.rect.width() >= 96.0, "{a:?}");
                assert!(a.rect.top() >= 0.0 && a.rect.bottom() <= 576.0 && a.rect.right() <= 1024.0, "{a:?}");
                assert!(items[i + 1..].iter().all(|b| !a.rect.intersects(b.rect)), "{a:?}");
            }
        }
    }

    /// What each says is whole in its card, and what is said under them beside the way back, in every language.
    #[test]
    fn the_words_fit_in_every_language() {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                let width = card(0).width() - 2.0 * PAD;
                for place in Where::ALL {
                    let high = measure_wrapped(place.why(), &look::font(13.5, weight::MEDIUM), width);
                    let room = row(card(0), 0, &[1.0])[0].top() - 10.0 - (TOP + ART + 18.0 + 62.0);
                    assert!(high <= room, "{language:?} {place:?}: {high} in {room}");
                }
                for (on, mut settings) in eight() {
                    (settings.n4n0.menu.button, settings.n4n0.wake_word, settings.n4n0.menu.wake_word) = (true, true, true);
                    let Some(note) = where_shown::in_vr(&settings) else { continue };
                    let high = measure_wrapped(&note, &look::font(13.0, weight::MEDIUM), RIGHT - BACK.right() - 20.0);
                    assert!(high <= BACK.height() + 6.0, "{language:?} {on:?}: {high} for {note:?}");
                }
            });
        }
    }
}
