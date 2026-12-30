//! VR settings' "Buttons" page in the headset (batch 1235): what drags the space and what turns it, each large in its card, changed
//! by pressing the button wanted on the controller. Words and choices are `crate::vr_space::buttons`'.

use super::space_sheet::{draw_card_title, inks, lines, pick, row, HIGH, LEFT, PAD, RIGHT, RIGHT_X};
use super::*;
use crate::vr_space::buttons::{self, Preset, Which};
use crate::vr_space::{self, Ask, Gesture};
use orbiters_core::settings::{SpaceHand, SpacePress};

const TOP: f32 = 84.0;
const FOOT: f32 = 490.0;

fn card(which: Which) -> Rect {
    match which {
        Which::Drag => Rect::from_min_max(pos2(LEFT.left(), TOP), pos2(LEFT.right(), FOOT)),
        Which::Turn => Rect::from_min_max(pos2(RIGHT_X, TOP), pos2(RIGHT, FOOT)),
    }
}

/// `n` in a row from one side of the page to the other.
fn across(y: f32, n: usize) -> impl Iterator<Item = Rect> {
    let wide = (RIGHT - LEFT.left() - 12.0 * (n - 1) as f32) / n as f32;
    (0..n).map(move |i| r(LEFT.left() + i as f32 * (wide + 12.0), y, wide, HIGH))
}

fn press_of(which: Which, facts: &Facts) -> Option<SpacePress> {
    match which {
        Which::Drag => Some(facts.space.settings.grab),
        Which::Turn => facts.space.settings.turn,
    }
}

pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let mut out = Vec::new();
    let now = Preset::of(&facts.space.settings);
    for (preset, rect) in Preset::ALL.into_iter().zip(across(12.0, 3)) {
        out.push(Item { action: pick(SpacePick::Preset(preset)), rect, look: Look::SpaceChoice { label: preset.words().0, on: now == Some(preset) } });
    }
    for which in [Which::Drag, Which::Turn] {
        let card = card(which);
        let press = press_of(which, facts);
        let listening = facts.space.status.listening == Some(which);
        let change = |rect| {
            let (icon, label) = if listening { (icons::X, tr("Cancel")) } else { (icons::GAME_CONTROLLER, if press.is_some() { tr("Change the button") } else { tr("Choose a button") }) };
            Item { action: pick(SpacePick::Ask(Ask::Listen(which))), rect, look: Look::SpaceButton { icon, label, main: false } }
        };
        // Back to both hands, where they can.
        if which == Which::Turn && press.is_some() && !listening {
            let foot = row(card, 0, &[1.0, 1.0]);
            out.push(change(foot[0]));
            out.push(Item { action: pick(SpacePick::Press(which, None)), rect: foot[1], look: Look::SpaceButton { icon: icons::X, label: tr("No button"), main: false } });
        } else {
            out.push(change(row(card, 0, &[1.0])[0]));
        }
        let Some(press) = press.filter(|_| !listening) else { continue };
        for (twice, rect) in [false, true].into_iter().zip(row(card, 2, &[1.0, 1.0])) {
            out.push(Item { action: pick(SpacePick::Press(which, Some(SpacePress { twice, ..press }))), rect, look: Look::SpaceChoice { label: if twice { tr("Twice, then hold") } else { tr("Hold") }, on: press.twice == twice } });
        }
        for (hand, rect) in SpaceHand::ALL.into_iter().zip(row(card, 1, &[1.0, 1.0, 1.0])) {
            out.push(Item { action: pick(SpacePick::Press(which, Some(SpacePress { hand, ..press }))), rect, look: Look::SpaceChoice { label: buttons::hand_words(hand), on: press.hand == hand } });
        }
    }
    for ((action, icon, label), rect) in [
        (pick(SpacePick::Page(SpacePage::Cards)), icons::ARROW_LEFT, tr(vr_space::TITLE)),
        (pick(SpacePick::Ask(Ask::Bindings { desktop: false })), icons::SLIDERS_HORIZONTAL, tr("Advanced: SteamVR's bindings")),
    ]
    .into_iter()
    .zip(across(504.0, 2))
    {
        out.push(Item { action, rect, look: Look::SpaceButton { icon, label, main: false } });
    }
    out
}

pub(super) fn draw_page(p: &Painter, facts: &Facts) {
    let space = &facts.space;
    for which in [Which::Drag, Which::Turn] {
        let card = card(which);
        p.tile_filled(card, look::radius(18.0), look::tile());
        let said = buttons::said(which, &space.settings, space.status.pads);
        let (x, width) = (card.left() + PAD, card.width() - 2.0 * PAD);
        let gesture = match which {
            Which::Drag => Gesture::Pull,
            Which::Turn if space.settings.turn.is_some() => Gesture::Twist,
            Which::Turn => Gesture::Wheel,
        };
        vr_space::paint_gesture(p, r(card.right() - PAD - 132.0, card.top() + 22.0, 132.0, 52.0), gesture, inks());
        let y = draw_card_title(p, card, said.title, 160.0) - 8.0;
        let (name, how, clash) = if space.status.listening == Some(which) {
            (tr("Press a button…"), tr("On either controller: once to hold it, twice to press twice and hold. Any but the trigger."), None)
        } else {
            (said.button, said.how.as_str(), said.clash)
        };
        let (name, font) = fitted(p, name, 32.0, weight::BOLD, width, 20.0);
        p.text(pos2(x, y + 22.0), Align2::LEFT_CENTER, name, font, if space.status.listening == Some(which) { look::accent() } else { look::label() });
        let y = lines(p, pos2(x, y + 46.0), how, 17.0, weight::MEDIUM, look::label(), width, 3);
        if let Some(clash) = clash {
            lines(p, pos2(x, y + 4.0), clash, 15.0, weight::MEDIUM, look::muted(), width, 2);
        }
    }
}

/// One of a few: the chosen in the accent, with a tick.
pub(super) fn draw_choice(p: &Painter, rect: Rect, label: &str, on: bool, hovered: bool, pressed: bool) {
    let radius = look::radius(14.0);
    p.tile_filled(rect, radius, if on { look::accent() } else if pressed { look::tile_down() } else { look::tile_hover() });
    let ink = if on { look::on_accent() } else { look::label() };
    if hovered {
        p.tile_stroke(rect, radius, Stroke::new(2.0, theme::alpha(ink, 0.6)), egui::StrokeKind::Inside);
    }
    let tick = if on { 26.0 } else { 0.0 };
    let (label, font) = fitted(p, label, 18.0, weight::SEMIBOLD, rect.width() - 20.0 - tick, 12.0);
    let wide = p.layout_no_wrap(label.clone(), font.clone(), ink).size().x + tick;
    let left = rect.center().x - wide / 2.0;
    if on {
        widgets::icon(p, pos2(left + 9.0, rect.center().y), icons::CHECK, 19.0, ink);
    }
    p.text(pos2(left + tick, rect.center().y), Align2::LEFT_CENTER, label, font, ink);
}

pub(super) fn caption(pick: SpacePick) -> Option<(&'static str, &'static str)> {
    Some(match pick {
        SpacePick::Preset(preset) => preset.words(),
        SpacePick::Press(_, None) => (tr("No button"), tr("Dragging with both hands still turns it, if either hand can drag.")),
        SpacePick::Ask(Ask::Listen(_)) => (tr("Change the button"), tr("Then press the one you want on your controller")),
        SpacePick::Ask(Ask::Bindings { .. }) => (tr("Advanced"), tr("Opens N4N0's buttons in SteamVR")),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::settings::VrSpaceSettings;

    #[test]
    fn every_choice_is_large_apart_and_leads_somewhere() {
        for preset in Preset::ALL {
            for listening in [None, Some(Which::Drag), Some(Which::Turn)] {
                let (grab, turn) = preset.presses();
                let space = SpaceFacts { page: SpacePage::Buttons, settings: VrSpaceSettings { grab, turn, ..Default::default() }, status: crate::vr_space::SpaceStatus { listening, ..Default::default() }, ..Default::default() };
                let facts = Facts { space, ..Facts::default() };
                let items = items(&facts);
                for (i, a) in items.iter().enumerate() {
                    assert!(a.rect.height() >= 58.0 && a.rect.width() >= 96.0 && a.rect.bottom() <= 576.0 && a.rect.right() <= 1024.0, "{a:?}");
                    assert!(items[i + 1..].iter().all(|b| !a.rect.intersects(b.rect)), "{a:?}");
                }
                let has = |action| items.iter().any(|i| i.action == pick(action));
                assert!(has(SpacePick::Ask(Ask::Listen(Which::Drag))) && has(SpacePick::Ask(Ask::Listen(Which::Turn))) && has(SpacePick::Page(SpacePage::Cards)));
            }
        }
    }
}
