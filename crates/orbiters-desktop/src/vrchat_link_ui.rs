//! The question to link the VRChat account played here (owner 2026-12-16: "a quick popup in the desktop window and the
//! overlay saying do you want to associate your VRC acc to your orbiters acc? and that's it"), over the game: in a headset
//! (the band before the eyes, [`crate::overlay::floating::prompt`]) and over VRChat's window in desktop mode
//! ([`crate::overlay::orbit::desk_notice`]). N4N0's own window asks it with [`crate::pages::vrchat_link_card::popup`].
//!
//! The social cards' face ([`crate::social_notice_ui`]): the account's picture, the question, Yes and Not now, a quiet
//! "Don't ask again for this account" under them, the cross at the right end (closes it, the question stays on Home). When the
//! account is linked to another Orbiters account, a line says so after Yes found it; a refused Yes says Orbiters' words there.

use crate::backend::Ctl;
use crate::parts::vrchat_link::{Ask, Offer, Said, Status};
use crate::social_notice_ui::{paint_close, paint_pill, paint_shell, paint_wrapped, PillLook, CLOSE_W};
use egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, TextureId, Vec2};
use orbiters_i18n::{fill, mark, tr};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

pub const TITLE: &str = mark("Link the VRChat account “{name}” to Orbiters?");
/// Said beside the question after a Yes found that another Orbiters account holds the link: Yes asks again and never moves it.
pub const ELSEWHERE_BEFORE: &str = mark("{name} is linked elsewhere. Yes checks again without moving the link.");
/// What the link is for, where Orbiters takes it as it is made here (`Status::friends_on_claim`): never promised elsewhere.
pub const WHY: &str = mark("Your friends with N4N0 then see that you have it too, and you can tell each other you want to play.");
/// While nobody is signed in to Orbiters here: what Yes does, then what it waits for.
pub const WHY_SIGN_IN: &str = mark("Yes opens your browser to sign in to Orbiters, and the account is linked when you come back. Your friends with N4N0 then see that you have it too.");
pub const SIGN_IN_WAITS: &str = mark("Finish signing in to Orbiters in your browser. The account is linked when you come back.");
pub const LINKING: &str = mark("Linking…");
pub const YES: &str = mark("Yes, link it");
pub const NOT_NOW: &str = mark("Not now");
pub const NEVER: &str = mark("Don't ask again for this account");

/// The card in its units: without a line under the question, and with one (`tall`).
pub const CARD: Vec2 = vec2(440.0, 134.0);
pub const CARD_TALL: Vec2 = vec2(440.0, 164.0);
const PAD: f32 = 18.0;
const AVATAR: f32 = 56.0;
const WORDS_X: f32 = PAD + AVATAR + 14.0;
const PILL_H: f32 = 28.0;
const YES_W: f32 = 152.0;
const GAP: f32 = 10.0;
const OFF_H: f32 = 22.0;
/// The line's room: what a tall card adds.
const LINE: f32 = 30.0;

pub const VR_S: f32 = 2.2;
pub const VR_PX: [u32; 2] = [968, 295];
pub const VR_TALL_PX: [u32; 2] = [968, 361];
pub const VR_WIDTH_M: f32 = 0.36;
/// Before the eyes, a little low: where the social cards come.
pub const VR_SPOT: (f32, f32, f32) = (0.62, 0.17, 0.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Yes,
    NotNow,
    Never,
    Close,
}

/// What the overlay's card shows: the offer whose popup is up, whether a press is under way, and the words of a refused Yes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LinkCard {
    pub offer_id: String,
    pub name: String,
    pub image_url: String,
    pub elsewhere: bool,
    /// [`WHY`] is true on this server.
    pub why: bool,
    pub busy: bool,
    pub failed: Option<String>,
}

impl LinkCard {
    /// The card while the offer's popup is up.
    pub fn of(status: &Status) -> Option<Self> {
        let offer: &Offer = status.offer.as_ref().filter(|o| o.popup)?;
        Some(Self {
            offer_id: offer.vrchat_id.clone(),
            name: offer.display_name.clone(),
            image_url: offer.image_url.clone(),
            elsewhere: offer.elsewhere,
            why: status.friends_on_claim,
            busy: status.busy.is_some(),
            failed: failed(status, &offer.vrchat_id),
        })
    }

    pub fn tall(&self) -> bool {
        self.line().is_some()
    }

    pub fn size(&self) -> Vec2 {
        if self.tall() {
            CARD_TALL
        } else {
            CARD
        }
    }

    /// The line under the question: a refused Yes's words, else that it is linked elsewhere, else what it is for.
    pub fn line(&self) -> Option<String> {
        self.failed.clone().or_else(|| self.elsewhere.then(|| fill(tr(ELSEWHERE_BEFORE), &[("name", &self.name)]))).or_else(|| self.why.then(|| tr(WHY).to_string()))
    }

    /// Its id on the band and over the game: the account's (a press keeps it; a new account is a new card).
    pub fn id(&self) -> u64 {
        crate::social_notice_ui::look_of(&self.offer_id) | 1
    }

    /// What it asks for a press on `part`.
    pub fn ask(&self, part: Part) -> Ask {
        let vrchat_id = self.offer_id.clone();
        match part {
            Part::Yes => Ask::Link { vrchat_id },
            Part::NotNow => Ask::NotNow { vrchat_id },
            Part::Never => Ask::Never { vrchat_id },
            Part::Close => Ask::PopupClosed { vrchat_id },
        }
    }
}

/// Orbiters' words for a refused Yes on this account, said where it was pressed.
pub fn failed(status: &Status, vrchat_id: &str) -> Option<String> {
    match (&status.said, &status.about) {
        (Some(Said::Failed { message }), Some(about)) if about == vrchat_id => Some(message.clone()),
        _ => None,
    }
}

fn pill_y(card: &LinkCard) -> f32 {
    if card.tall() {
        64.0 + LINE
    } else {
        64.0
    }
}

fn room() -> f32 {
    CARD.x - CLOSE_W - 10.0 - WORDS_X
}

fn rect_of(card: &LinkCard, part: Part) -> Rect {
    let y = pill_y(card);
    match part {
        Part::Yes => Rect::from_min_size(pos2(WORDS_X, y), vec2(YES_W, PILL_H)),
        Part::NotNow => Rect::from_min_size(pos2(WORDS_X + YES_W + GAP, y), vec2(room() - YES_W - GAP, PILL_H)),
        Part::Never => Rect::from_min_size(pos2(WORDS_X, y + PILL_H + 8.0), vec2(room(), OFF_H)),
        Part::Close => Rect::from_min_max(pos2(CARD.x - CLOSE_W, 0.0), pos2(CARD.x, card.size().y)),
    }
}

/// The part at `p` (its units); none while a press is under way, but the cross.
pub fn part_at(card: &LinkCard, p: Pos2) -> Option<Part> {
    if !Rect::from_min_size(Pos2::ZERO, card.size()).contains(p) {
        return None;
    }
    if rect_of(card, Part::Close).contains(p) {
        return Some(Part::Close);
    }
    if card.busy {
        return None;
    }
    [Part::Yes, Part::NotNow, Part::Never].into_iter().find(|&part| rect_of(card, part).expand(4.0).contains(p))
}

pub fn part_at_uv(card: &LinkCard, uv: [f32; 2]) -> Option<Part> {
    let size = card.size();
    part_at(card, pos2(uv[0] * size.x, uv[1] * size.y))
}

/// Its keys' parts in reading order, the cross last.
pub fn keyed(card: &LinkCard) -> Vec<(Part, Rect)> {
    let mut out = Vec::new();
    if !card.busy {
        out.extend([Part::Yes, Part::NotNow, Part::Never].map(|p| (p, rect_of(card, p))));
    }
    out.push((Part::Close, rect_of(card, Part::Close)));
    out
}

/// The card from `at`, `s` points a unit.
pub fn paint(p: &Painter, at: Pos2, s: f32, ground: f32, card: &LinkCard, picture: Option<TextureId>, hover: Option<Part>) {
    let size = card.size();
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    let ur = |r: Rect| Rect::from_min_max(u(r.min.x, r.min.y), u(r.max.x, r.max.y));
    paint_shell(p, at, size, s, ground, hover.is_some());

    // The account's picture, its initial's ground and a person when it has none.
    let center = u(PAD + AVATAR * 0.5, 16.0 + AVATAR * 0.5);
    let avatar = Rect::from_center_size(center, Vec2::splat(AVATAR) * s);
    if let Some(id) = picture {
        orbiters_ui::paint::circle_texture(p, avatar, id, crate::avatar_gun_ui::cover_uv(avatar.size(), 1.0), Color32::WHITE);
    } else {
        p.circle_filled(center, AVATAR * 0.5 * s, theme::alpha(theme::accent(), 0.18));
        widgets::icon_fill(p, center, icons::USER, 24.0 * s, theme::accent());
    }
    orbiters_ui::paint::ring(p, center, (AVATAR * 0.5 + 1.0) * s, 1.8 * s, theme::alpha(theme::accent(), 0.85));

    let col_w = room() * s;
    let title = fill(tr(TITLE), &[("name", &card.name)]);
    let title_h = paint_wrapped(p, u(WORDS_X, 17.0), &title, &[14.5 * s, 14.0 * s, 13.5 * s, 13.0 * s, 12.5 * s], col_w, 2, true, theme::fg()) / s;
    if let Some(line) = card.line() {
        let ink = if card.failed.is_some() { theme::WARN } else { theme::fg_2() };
        paint_wrapped(p, u(WORDS_X, 17.0 + title_h + 5.0), &line, &[12.0 * s, 11.5 * s, 11.0 * s, 10.5 * s], col_w, 2, false, ink);
    }

    let yes = ur(rect_of(card, Part::Yes));
    if card.busy {
        paint_pill(p, yes, tr(LINKING), icons::CIRCLE_NOTCH, PillLook::Busy, false, s);
    } else {
        paint_pill(p, yes, tr(YES), icons::LINK_SIMPLE, PillLook::Primary, hover == Some(Part::Yes), s);
    }
    paint_pill(p, ur(rect_of(card, Part::NotNow)), tr(NOT_NOW), icons::CLOCK, PillLook::Quiet, hover == Some(Part::NotNow), s);

    // "Don't ask again for this account": quiet words on a faint ground, as the world notice's "Don't show again".
    let off = rect_of(card, Part::Never);
    let lit = hover == Some(Part::Never);
    let words = tr(NEVER);
    let lead = (11.0 + 12.0 + 5.0) * s;
    let words_room = off.width() * s - lead - 11.0 * s;
    let font = crate::mismatch::fitting(p, words, &[11.5 * s, 11.0 * s, 10.5 * s, 10.0 * s], words_room);
    let words_w = p.layout_no_wrap(words.to_string(), egui::FontId::proportional(font), theme::fg()).size().x.min(words_room);
    let pill = Rect::from_min_size(u(off.min.x, off.min.y), vec2(lead + words_w + 11.0 * s, OFF_H * s));
    p.rect_filled(pill, pill.height() / 2.0, theme::white(if lit { 0.15 } else { 0.06 }));
    let ink = if lit { theme::fg() } else { theme::fg_2() };
    widgets::icon(p, pos2(pill.left() + 17.0 * s, pill.center().y), icons::EYE_SLASH, 12.0 * s, ink);
    widgets::text_truncated(p, pos2(pill.left() + lead, pill.center().y), Align2::LEFT_CENTER, &Txt::new(words, font).weight(weight::MEDIUM).color(ink), words_room + 2.0 * s);

    paint_close(p, at, size, s, hover == Some(Part::Close));
}

/// The card in a headset, its picture from the overlay's slot ([`crate::social_notice_ui::prime_art`]).
pub fn paint_vr(p: &Painter, card: &LinkCard, hover: Option<Part>) {
    let pic = crate::social_notice_ui::art_texture(p.ctx(), &card.image_url);
    paint(p, Pos2::ZERO, VR_S, crate::world_notice::GROUND, card, pic, hover);
}

/// A digest of what it shows besides the part under the pointer and the language.
pub fn look(card: &LinkCard) -> u64 {
    crate::social_notice_ui::look_of((card, crate::social_notice_ui::art_version(&card.image_url)))
}

/// A press on `part`: said to the service.
pub fn press(backend: &Ctl, card: &LinkCard, part: Part) {
    backend.vrchat_link(card.ask(part));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(popup: bool, elsewhere: bool) -> Status {
        Status {
            offer: Some(Offer { vrchat_id: "usr_a".into(), display_name: "Nova".into(), elsewhere, popup, ..Default::default() }),
            ..Default::default()
        }
    }

    #[test]
    fn the_card_is_up_only_while_the_popup_is() {
        assert!(LinkCard::of(&status(false, false)).is_none());
        let card = LinkCard::of(&status(true, false)).unwrap();
        assert_eq!((card.name.as_str(), card.tall()), ("Nova", false));
    }

    #[test]
    fn each_part_asks_its_own_thing_for_the_account_shown() {
        let card = LinkCard::of(&status(true, false)).unwrap();
        let center = |part| {
            let r = rect_of(&card, part);
            pos2(r.left() + 20.0, r.center().y)
        };
        for (part, ask) in [
            (Part::Yes, Ask::Link { vrchat_id: "usr_a".into() }),
            (Part::NotNow, Ask::NotNow { vrchat_id: "usr_a".into() }),
            (Part::Never, Ask::Never { vrchat_id: "usr_a".into() }),
            (Part::Close, Ask::PopupClosed { vrchat_id: "usr_a".into() }),
        ] {
            assert_eq!(part_at(&card, center(part)), Some(part));
            assert_eq!(card.ask(part), ask);
        }
    }

    #[test]
    fn linked_elsewhere_is_said_before_yes_and_a_refusal_in_orbiters_words() {
        let card = LinkCard::of(&status(true, true)).unwrap();
        assert!(card.tall() && card.line().unwrap().contains("Nova"));
        let mut s = status(true, false);
        s.said = Some(Said::Failed { message: "Made-up refusal".into() });
        s.about = Some("usr_a".into());
        assert_eq!(LinkCard::of(&s).unwrap().line().as_deref(), Some("Made-up refusal"));
        s.about = Some("usr_other".into());
        assert!(LinkCard::of(&s).unwrap().line().is_none(), "another account's refusal is not this card's");
    }

    #[test]
    fn while_a_press_is_under_way_only_the_cross_takes_one() {
        let mut s = status(true, false);
        s.busy = Some("usr_a".into());
        let card = LinkCard::of(&s).unwrap();
        let yes = rect_of(&card, Part::Yes).center();
        assert_eq!(part_at(&card, yes), None);
        assert_eq!(keyed(&card).len(), 1);
    }

    #[test]
    fn the_card_paints_in_every_language_short_and_tall() {
        for language in orbiters_i18n::Language::TRANSLATED {
            orbiters_i18n::in_language(language, || {
                for elsewhere in [false, true] {
                    let card = LinkCard::of(&status(true, elsewhere)).unwrap();
                    let px = if card.tall() { VR_TALL_PX } else { VR_PX };
                    let mut canvas = crate::overlay::Canvas::new(px[0], px[1]);
                    for _ in 0..2 {
                        canvas.paint(0.0, |p| paint_vr(p, &card, Some(Part::Yes)));
                    }
                    assert!(canvas.pixels().iter().any(|&b| b != 0), "{language:?}: painted");
                    for words in [TITLE, WHY, YES, NOT_NOW, NEVER, ELSEWHERE_BEFORE, LINKING] {
                        assert_ne!(tr(words), words, "{language:?}: {words}");
                    }
                }
            });
        }
    }

    #[test]
    fn the_headset_pictures_hold_the_card_at_its_scale() {
        for (size, px) in [(CARD, VR_PX), (CARD_TALL, VR_TALL_PX)] {
            assert_eq!([(size.x * VR_S).ceil() as u32, (size.y * VR_S).ceil() as u32], px);
        }
    }
}
