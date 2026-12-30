//! VR settings' page for what is seen in the headset before VRChat is there (batch 1311): the avatar worn in SteamVR, its mouth, and the launch screen, each
//! a row with its words and its switch. Their words are the window's own (`crate::pages::settings_registry`, `crate::launching`).

use super::space_sheet::{draw_card_title, in_room, pick, LEFT, PAD, RIGHT};
use super::*;
use crate::pages::settings_registry as registry;

/// What the page and the way to it are called.
pub(super) const TITLE: &str = mark("Avatar & launch screen");
const WHY: &str = mark("What you see in SteamVR until VRChat is there");

const TOP: f32 = 12.0;
const GAP: f32 = 12.0;
const TALL: f32 = 152.0;
/// Under them, at the left: back to VR settings.
const BACK: Rect = Rect { min: Pos2 { x: 24.0, y: 506.0 }, max: Pos2 { x: 318.0, y: 564.0 } };
const SIZES: [f32; 3] = [18.0, 16.5, 14.5];

fn row(which: usize) -> Rect {
    r(LEFT.left(), TOP + which as f32 * (TALL + GAP), RIGHT - LEFT.left(), TALL)
}

fn switch(card: Rect) -> Rect {
    r(card.right() - 112.0, card.center().y - 29.0, 96.0, 58.0)
}

/// The rows: what each is and what its switch does. The mouth's is there while there is an avatar to move it.
fn rows(facts: &Facts) -> Vec<(&'static str, &'static str, bool, SpacePick)> {
    let [avatar, speaks] = facts.space.avatar;
    let launching = facts.space.settings.launching;
    let mouth = avatar.then(|| (tr(registry::AVATAR_SPEAKS), tr(registry::AVATAR_SPEAKS_ABOUT), speaks, SpacePick::AvatarSpeaks(!speaks)));
    let (name, _, what) = crate::launching::switch_words();
    [Some((tr(registry::AVATAR_IN_VR), tr(registry::AVATAR_IN_VR_ABOUT), avatar, SpacePick::Avatar(!avatar))), mouth, Some((name, what, launching, SpacePick::Launching(!launching)))]
        .into_iter()
        .flatten()
        .collect()
}

pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let mut out: Vec<Item> = rows(facts).into_iter().enumerate().map(|(i, (_, _, on, action))| Item { action: pick(action), rect: switch(row(i)), look: Look::SpaceSwitch(on) }).collect();
    out.push(Item { action: pick(SpacePick::Page(SpacePage::Cards)), rect: BACK, look: Look::SpaceButton { icon: icons::ARROW_LEFT, label: tr(crate::vr_space::TITLE), main: false } });
    out
}

pub(super) fn draw_page(p: &Painter, facts: &Facts) {
    for (i, (name, what, ..)) in rows(facts).into_iter().enumerate() {
        let card = row(i);
        p.tile_filled(card, look::radius(18.0), look::tile());
        let y = draw_card_title(p, card, name, 128.0);
        in_room(p, pos2(card.left() + PAD, y), what, SIZES, weight::MEDIUM, look::muted(), vec2(card.width() - PAD - 128.0, card.bottom() - 10.0 - y));
    }
}

pub(super) fn caption(pick: SpacePick) -> Option<(&'static str, &'static str)> {
    Some(match pick {
        SpacePick::Page(SpacePage::Avatar) => (tr(TITLE), tr(WHY)),
        SpacePick::Avatar(_) => (tr(registry::AVATAR_IN_VR), tr(WHY)),
        SpacePick::AvatarSpeaks(_) => (tr(registry::AVATAR_SPEAKS), tr(registry::MICROPHONE)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(avatar: bool, speaks: bool, launching: bool) -> Facts {
        let mut space = SpaceFacts { page: SpacePage::Avatar, avatar: [avatar, speaks], ..Default::default() };
        space.settings.launching = launching;
        Facts { space, ..Facts::default() }
    }

    /// The avatar's switch is there whatever is on, with what a press makes of it; its mouth's only with it; and always the way back.
    #[test]
    fn the_avatar_is_switched_off_in_one_place_and_the_microphone_beside_it() {
        for n in 0..8 {
            let [avatar, speaks, launching] = [n & 1 != 0, n & 2 != 0, n & 4 != 0];
            let items = items(&facts(avatar, speaks, launching));
            let has = |action: SpacePick, on: bool| items.iter().any(|i| i.action == pick(action) && i.look == Look::SpaceSwitch(on));
            assert!(has(SpacePick::Avatar(!avatar), avatar) && has(SpacePick::Launching(!launching), launching));
            assert_eq!(has(SpacePick::AvatarSpeaks(!speaks), speaks), avatar);
            assert!(items.iter().any(|i| i.action == pick(SpacePick::Page(SpacePage::Cards))));
            for (i, a) in items.iter().enumerate() {
                assert!(a.rect.height() >= 58.0 && a.rect.width() >= 96.0 && a.rect.bottom() <= 576.0 && a.rect.right() <= 1024.0, "{a:?}");
                assert!(items[i + 1..].iter().all(|b| !a.rect.intersects(b.rect)), "{a:?}");
            }
        }
    }

    #[test]
    fn its_words_are_whole_in_every_language() {
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                for (name, what, ..) in rows(&facts(true, true, true)) {
                    let high = measure_wrapped(what, &look::font(SIZES[2], weight::MEDIUM), row(0).width() - PAD - 128.0);
                    assert!(high <= TALL - 62.0 - 10.0, "{language:?} {name}: {high}");
                }
            });
        }
    }
}
