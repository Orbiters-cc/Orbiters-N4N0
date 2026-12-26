//! "No 3D picture of this world yet" in desktop mode (Request20), and the avatar gun's card and the card of a 3D picture just taken
//! the same way (`crate::avatar_gun_ui`, `crate::overlay::offer_card`): the card of [`crate::world_notice`] in the bottom right
//! corner of VRChat's window (VRChat's own hints are in its top corners, the menu mismatch corner in its bottom left), a
//! window of its own as the panels are: it never takes the focus, and only its card's pixels take the mouse, everything
//! around it goes to the game. A click on the card takes a 3D picture, on its cross closes it (that world is not told again).
//! It fades in and out at its window's alpha: no new picture for that.
//!
//! **Reachable on a screen** (batch 1203, Enzo: "This popup is not clickable on desktop because if I open the quick menu to
//! get the mouse pointer, the popup disappears"). In desktop VRChat the mouse is the game's until a menu frees it, so a card
//! with buttons must stay while one is open:
//! - It stays while VRChat's Quick Menu or wheel or one of our pages is open, and its time waits meanwhile (the service
//!   hears it is held, [`Command::NoticeHeld`], as the headset's band does behind a menu). It went before: with the Quick
//!   Menu open the foot of our wing ("Share 3D capture", Stop) reached the corner at 16:9 and wider, our strip did in
//!   narrower windows, and any page of ours or VRChat's wheel put it away. Now it lies where nothing is ([`place`]): its
//!   corner, a little smaller in it when a part reaches down to it, else the bottom left corner, else lifted over what holds
//!   it up in either column (a top corner last, in a small window). Only VRChat's camera panel (or no room anywhere) still
//!   puts it away, held.
//! - Windows' pointer clicks it (the Quick Menu, a page of ours opened from it); over VRChat's wheel, the pointer that Left
//!   Alt gives does.
//! - Its keys, with no pointer at all: Left Alt and 1, 2, 3 press its buttons in reading order, the cross last. As on the
//!   wheel (Enzo: its key caps show only while Alt is held), the card shows them only while Left Alt is held, each on its
//!   button. With VRChat's wheel open the numbers stay the wheel's, so the card has no keys then.

use super::desktop::PanelWindow;
use crate::backend::Ctl;
use crate::controller::explorer::{Command, WorldNotice};
use crate::world_notice::{self, Part, CARD_TALL};
use egui::{pos2, vec2, Pos2, Rect, Vec2};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;

/// Its margin from the window's edges, in its units.
const MARGIN: f32 = 14.0;

/// Where the world notice lies in a VRChat window of `client` pixels (window pixels), and its zoom (pixels a unit): in
/// the bottom right corner, by the window's height and a little smaller than the panels (1.35 at 1080 high), so that with
/// VRChat's Quick Menu open it lies right of the menu's foot and under our wing in every shape of window (`tests`).
pub(crate) fn rect(client: Vec2) -> (Rect, f32) {
    rect_of(client, CARD_TALL)
}

/// [`rect`] for a card of `card` units (the avatar gun's is a little larger).
pub(crate) fn rect_of(client: Vec2, card: Vec2) -> (Rect, f32) {
    corner_of(client, card, 1.0, true)
}

/// The card at `shrink` of its size in the bottom right corner (`right`) or the bottom left one.
fn corner_of(client: Vec2, card: Vec2, shrink: f32, right: bool) -> (Rect, f32) {
    corner_at(client, card, shrink, right, true)
}

/// The card at `shrink` of its size in a corner: right or left, bottom or top.
fn corner_at(client: Vec2, card: Vec2, shrink: f32, right: bool, bottom: bool) -> (Rect, f32) {
    let zoom = (client.y / 800.0).min(client.x / 1100.0).clamp(0.7, 2.0) * shrink;
    let size = card * zoom;
    let m = MARGIN * zoom;
    let x = if right { client.x - m - size.x } else { m };
    let y = if bottom { client.y - m - size.y } else { m };
    (Rect::from_min_size(pos2(x, y), size), zoom)
}

/// How much smaller the card may be to stay in its corner when a part of a menu reaches down to it (at 1080 high, its smallest is
/// still as large as the window's own card).
const SHRINK: [f32; 4] = [1.0, 0.88, 0.77, 0.67];

/// Where the card lies with `parts` over VRChat's window (window pixels): in the bottom right corner at its size; else there a little
/// smaller, under what reaches down to it; else in the bottom left corner the same way; else in either of those columns lifted right
/// over what holds it up (the menu mismatch corner, a strip's words), in the window's lower half; last, in a top corner (where
/// VRChat's own hints show, only when nothing else is left: a small window with a menu open). None: no room anywhere.
pub(crate) fn place(client: Vec2, card: Vec2, parts: &[Rect]) -> Option<(Rect, f32)> {
    let window = Rect::from_min_size(Pos2::ZERO, client);
    let fits = |r: &Rect| window.contains_rect(*r) && clear(*r, parts);
    let corners = |bottom: bool| [true, false].into_iter().flat_map(move |right| SHRINK.into_iter().map(move |shrink| corner_at(client, card, shrink, right, bottom)));
    let lifted = corners(true).filter_map(|(r, zoom)| {
        let step = 8.0;
        (1..)
            .map(|i| r.translate(vec2(0.0, -step * i as f32)))
            .take_while(|r| r.top() >= client.y * 0.5)
            .find(fits)
            .map(|r| (r, zoom))
    });
    corners(true).filter(|(r, _)| fits(r)).chain(lifted).chain(corners(false).filter(|(r, _)| fits(r))).next()
}

/// VRChat's wheel in a window of `client` pixels: its disc.
pub(crate) fn wheel_rect(client: Vec2) -> Rect {
    let (center, radius) = super::zones::wheel(client);
    Rect::from_center_size(center, Vec2::splat(radius * 2.0))
}

/// VRChat's Quick Menu itself in a window of `client` pixels: its panels and its row of icons under them (in its units
/// from its centre, as `zones` has them), a little room around.
pub(crate) fn quick_menu_rect(client: Vec2) -> Rect {
    let (center, unit) = super::zones::quick_menu(client);
    let units = Rect::from_min_max(pos2(-352.0, -300.0), pos2(352.0, super::zones::QM_ICONS_Y + 22.0)).expand(4.0);
    Rect::from_min_max(center + units.min.to_vec2() * unit, center + units.max.to_vec2() * unit)
}

/// Whether the card at `card` is clear of everything in `parts` (window pixels).
pub(crate) fn clear(card: Rect, parts: &[Rect]) -> bool {
    !parts.iter().any(|p| p.intersects(card.expand(4.0)))
}

/// What a corner card shows: the world notice, the avatar gun's card. Its face, its parts and what a press on one asks.
pub(crate) trait Shown {
    type Part: Copy + PartialEq + std::fmt::Debug + std::hash::Hash;
    /// What it is now (a new one, or a new state of it, is a new id).
    fn id(&self) -> u64;
    fn up(&self, now_ms: u64) -> bool;
    /// Its size in its units.
    fn size(&self) -> Vec2;
    /// Where it lies with `parts` over a VRChat window of `client` pixels, and its zoom: a bottom corner ([`place`]) unless it
    /// has a place of its own ("Stop translating" at the top centre, [`super::desk_stop`]).
    fn place(&self, client: Vec2, parts: &[Rect]) -> Option<(Rect, f32)> {
        place(client, self.size(), parts)
    }
    fn part_at(&self, p: Pos2) -> Option<Self::Part>;
    /// A digest of what its picture shows besides its part under the pointer and the language.
    fn look(&self, now_ms: u64) -> u64;
    fn paint(&self, p: &egui::Painter, zoom: f32, hover: Option<Self::Part>, now_ms: u64);
    fn press(&self, backend: &Ctl, part: Self::Part);
    /// It could not show (something lies on its place): the service keeps its time.
    fn held(&self, _backend: &Ctl) {}
    /// The mouse is on it: the service starts its time again (batch 1201 B), at most every [`world_notice::POINTED_EVERY`].
    fn pointed(&self, _backend: &Ctl) {}
    /// Whether a press on `part` puts it away at once (before the service's word): yes for a notice; the card of a 3D picture just
    /// taken stays for what its share does next, and goes only by its cross.
    fn goes_on_press(&self, _part: Self::Part) -> bool {
        true
    }
    fn opacity(&self, now_ms: u64) -> f32;
    /// What its keys press (Left Alt and 1, 2, …): its parts that take a press now, in reading order, the cross last, each with
    /// its place in its units (where its key's cap shows).
    fn keyed(&self) -> Vec<(Self::Part, Rect)>;
}

/// Where a part's key cap shows: on a cross's middle, at a button's start (over its icon).
fn cap_at(r: Rect) -> Pos2 {
    if r.width() <= 60.0 {
        r.center()
    } else if r.height() >= 40.0 {
        // A tall slot (the share card's): at its edge, before what it says.
        pos2(r.left() + 12.0, r.center().y)
    } else {
        pos2(r.left() + 16.0, r.center().y)
    }
}

/// The key caps of a card's parts (`keyed`), at `zoom`: what Left Alt and that number presses.
pub(crate) fn paint_caps(p: &egui::Painter, zoom: f32, keyed: &[Rect]) {
    use orbiters_ui::theme;
    for (i, r) in keyed.iter().enumerate().take(9) {
        let cap = Rect::from_center_size(cap_at(*r) * zoom, Vec2::splat(18.0 * zoom));
        p.rect_filled(cap, 5.0 * zoom, theme::alpha(theme::ink_950(), 0.94));
        p.rect_stroke(cap, 5.0 * zoom, egui::Stroke::new(1.2 * zoom, theme::white(0.7)), egui::StrokeKind::Inside);
        let digit = (i + 1).to_string();
        orbiters_ui::widgets::text(p, cap.center(), egui::Align2::CENTER_CENTER, &orbiters_ui::theme::Txt::new(&digit, 12.0 * zoom).weight(orbiters_ui::theme::weight::SEMIBOLD).color(theme::fg()));
    }
}

impl Shown for WorldNotice {
    type Part = Part;
    fn id(&self) -> u64 {
        self.id
    }
    fn up(&self, now_ms: u64) -> bool {
        WorldNotice::up(self, now_ms)
    }
    fn size(&self) -> Vec2 {
        world_notice::size(self)
    }
    fn part_at(&self, p: Pos2) -> Option<Part> {
        world_notice::part_of(self, p)
    }
    fn look(&self, _now_ms: u64) -> u64 {
        // Its point, its switch's words (batch 1129 D), and whether "Don't show again" was pressed (batch 1215).
        super::super::floating::prompt::look_of((self.earns == Some(1.0), self.switch.as_ref().map(|s| s.label()), self.off))
    }
    fn paint(&self, p: &egui::Painter, zoom: f32, hover: Option<Part>, _now_ms: u64) {
        world_notice::paint_notice(p, Pos2::ZERO, zoom, world_notice::GROUND, self, hover);
    }
    fn press(&self, backend: &Ctl, part: Part) {
        if let Some(command) = world_notice::command(self, Some(part)) {
            backend.explorer(command);
        }
    }
    fn held(&self, backend: &Ctl) {
        backend.explorer(Command::NoticeHeld { id: self.id });
    }
    fn pointed(&self, backend: &Ctl) {
        backend.explorer(Command::NoticePointed { id: self.id });
    }
    /// "Don't show again" keeps it: it says there, for a moment, where to turn these cards back on (batch 1215).
    fn goes_on_press(&self, part: Part) -> bool {
        self.off || part != Part::Off
    }
    fn opacity(&self, now_ms: u64) -> f32 {
        world_notice::opacity(self, now_ms)
    }
    fn keyed(&self) -> Vec<(Part, Rect)> {
        world_notice::keyed_of(self)
    }
}

/// The card of a 3D picture just taken (batch 1201 B round 2, [`crate::overlay::offer_card`]), in the same corner.
impl Shown for crate::overlay::offer_card::OfferCard {
    type Part = crate::overlay::offer_card::Part;
    fn id(&self) -> u64 {
        self.offer.id
    }
    fn up(&self, now_ms: u64) -> bool {
        self.offer.until_ms > now_ms
    }
    fn size(&self) -> Vec2 {
        crate::overlay::offer_card::CARD
    }
    fn part_at(&self, p: Pos2) -> Option<Self::Part> {
        crate::overlay::offer_card::part_at(self, p)
    }
    fn look(&self, _now_ms: u64) -> u64 {
        crate::overlay::offer_card::look(self)
    }
    fn paint(&self, p: &egui::Painter, zoom: f32, hover: Option<Self::Part>, _now_ms: u64) {
        crate::overlay::offer_card::paint(p, Pos2::ZERO, zoom, world_notice::GROUND, self, hover);
    }
    fn press(&self, backend: &Ctl, part: Self::Part) {
        match crate::overlay::offer_card::press(self, part) {
            Some(crate::overlay::offer_card::Press::Explorer(command)) => {
                crate::overlay::offer_card::desk_ask(None);
                backend.explorer(command);
            }
            Some(crate::overlay::offer_card::Press::Ask(on)) => crate::overlay::offer_card::desk_ask(on.then_some(self.offer.id)),
            // On a screen, the window's own share dialog on its friends, as "Share to …" beside the camera does there.
            Some(crate::overlay::offer_card::Press::Friends(key)) => backend.show_page(&format!("share-to:{key}")), // i18n: not shown (a page's name for the app)
            Some(crate::overlay::offer_card::Press::Shares) => crate::overlay::offer_card::desk_share(self.offer.id),
            Some(crate::overlay::offer_card::Press::Make(key, to)) => {
                crate::overlay::offer_card::desk_share(self.offer.id);
                crate::overlay::offer_card::make(backend, key, to);
            }
            None => {}
        }
    }
    fn pointed(&self, backend: &Ctl) {
        backend.explorer(Command::OfferPointed { offer: self.offer.id });
    }
    /// Behind a menu, or one open: its time starts again, as with the mouse on it.
    fn held(&self, backend: &Ctl) {
        backend.explorer(Command::OfferPointed { offer: self.offer.id });
    }
    fn goes_on_press(&self, part: Self::Part) -> bool {
        part == crate::overlay::offer_card::Part::Close
    }
    fn opacity(&self, _now_ms: u64) -> f32 {
        1.0
    }
    fn keyed(&self) -> Vec<(Self::Part, Rect)> {
        crate::overlay::offer_card::parts(self)
    }
}

impl Shown for crate::controller::avatar_gun::Card {
    type Part = crate::avatar_gun_ui::Part;
    fn id(&self) -> u64 {
        crate::avatar_gun_ui::shown_id(self)
    }
    fn up(&self, now_ms: u64) -> bool {
        crate::controller::avatar_gun::Card::up(self, now_ms)
    }
    fn size(&self) -> Vec2 {
        crate::avatar_gun_ui::size(self)
    }
    fn part_at(&self, p: Pos2) -> Option<Self::Part> {
        crate::avatar_gun_ui::part_at(self, p)
    }
    fn look(&self, now_ms: u64) -> u64 {
        // Its words, and its line of time left in sixty steps.
        super::super::floating::prompt::look_of((&self.from, &self.avatar, (self.left(now_ms) * 60.0).ceil() as u32))
    }
    fn paint(&self, p: &egui::Painter, zoom: f32, hover: Option<Self::Part>, now_ms: u64) {
        crate::avatar_gun_ui::paint_card(p, Pos2::ZERO, zoom, world_notice::GROUND, self, None, hover, self.left(now_ms));
    }
    fn press(&self, backend: &Ctl, part: Self::Part) {
        backend.avatar_gun(crate::avatar_gun_ui::command(self, part));
    }
    fn opacity(&self, now_ms: u64) -> f32 {
        crate::avatar_gun_ui::opacity(self, now_ms)
    }
    // No `held`: whoever fired waits for the answer, and its line of time left says how long.
    fn keyed(&self) -> Vec<(Self::Part, Rect)> {
        crate::avatar_gun_ui::keyed(self)
    }
}

/// A group photo announcement (batch 1211, [`crate::social_notice_ui`]), in the same corner.
impl Shown for crate::parts::social_notice::GroupPhotoCard {
    type Part = crate::social_notice_ui::Part;
    fn id(&self) -> u64 {
        self.id
    }
    fn up(&self, now_ms: u64) -> bool {
        crate::parts::social_notice::GroupPhotoCard::up(self, now_ms)
    }
    fn size(&self) -> Vec2 {
        crate::social_notice_ui::GROUP_CARD
    }
    fn part_at(&self, p: Pos2) -> Option<Self::Part> {
        crate::social_notice_ui::group_part_at(self, p)
    }
    fn look(&self, _now_ms: u64) -> u64 {
        super::super::floating::prompt::group_look(self)
    }
    fn paint(&self, p: &egui::Painter, zoom: f32, hover: Option<Self::Part>, _now_ms: u64) {
        let pic = crate::social_notice_ui::art_texture(p.ctx(), &self.group_icon);
        crate::social_notice_ui::paint_group_photo(p, Pos2::ZERO, zoom, world_notice::GROUND, self, pic, hover);
    }
    fn press(&self, backend: &Ctl, part: Self::Part) {
        match part {
            crate::social_notice_ui::Part::Primary => backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::GroupPhotoInviteMe { id: self.id }),
            crate::social_notice_ui::Part::Close => backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::DismissGroupPhoto { id: self.id }),
        }
    }
    fn held(&self, backend: &Ctl) {
        backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::HeldGroupPhoto { id: self.id });
    }
    fn pointed(&self, backend: &Ctl) {
        backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::PointedGroupPhoto { id: self.id });
    }
    fn goes_on_press(&self, part: Self::Part) -> bool {
        part == crate::social_notice_ui::Part::Close
    }
    fn opacity(&self, now_ms: u64) -> f32 {
        crate::social_notice_ui::opacity_of(self.until_ms, self.for_ms, now_ms)
    }
    fn keyed(&self) -> Vec<(Self::Part, Rect)> {
        crate::social_notice_ui::group_keyed(self)
    }
}

/// A friend who wants to play (batch 1211, [`crate::social_notice_ui`]), in the same corner.
impl Shown for crate::parts::social_notice::WantToPlayCard {
    type Part = crate::social_notice_ui::Part;
    fn id(&self) -> u64 {
        self.id
    }
    fn up(&self, now_ms: u64) -> bool {
        crate::parts::social_notice::WantToPlayCard::up(self, now_ms)
    }
    fn size(&self) -> Vec2 {
        crate::social_notice_ui::PLAY_CARD
    }
    fn part_at(&self, p: Pos2) -> Option<Self::Part> {
        crate::social_notice_ui::play_part_at(self, p)
    }
    fn look(&self, _now_ms: u64) -> u64 {
        super::super::floating::prompt::play_look(self)
    }
    fn paint(&self, p: &egui::Painter, zoom: f32, hover: Option<Self::Part>, _now_ms: u64) {
        let pic = crate::social_notice_ui::art_texture(p.ctx(), &self.from_icon);
        crate::social_notice_ui::paint_want_to_play(p, Pos2::ZERO, zoom, world_notice::GROUND, self, pic, hover);
    }
    fn press(&self, backend: &Ctl, part: Self::Part) {
        match part {
            crate::social_notice_ui::Part::Primary => {
                if self.can_invite {
                    backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::WantToPlayAct { id: self.id });
                } else {
                    backend.show_page(&format!("social-user:{}", self.from_id)); // i18n: not shown (route id)
                    backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::DismissWantToPlay { id: self.id });
                }
            }
            crate::social_notice_ui::Part::Close => backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::DismissWantToPlay { id: self.id }),
        }
    }
    fn held(&self, backend: &Ctl) {
        backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::HeldWantToPlay { id: self.id });
    }
    fn pointed(&self, backend: &Ctl) {
        backend.social_notice(crate::parts::social_notice::SocialNoticeCommand::PointedWantToPlay { id: self.id });
    }
    fn goes_on_press(&self, part: Self::Part) -> bool {
        part == crate::social_notice_ui::Part::Close || !self.can_invite
    }
    fn opacity(&self, now_ms: u64) -> f32 {
        crate::social_notice_ui::opacity_of(self.until_ms, self.for_ms, now_ms)
    }
    fn keyed(&self) -> Vec<(Self::Part, Rect)> {
        crate::social_notice_ui::play_keyed(self)
    }
}

/// The question to link the VRChat account played here (owner 2026-12-16, [`crate::vrchat_link_ui`]), in the same corner, until
/// it is answered: Yes stays to say how it went.
impl Shown for crate::vrchat_link_ui::LinkCard {
    type Part = crate::vrchat_link_ui::Part;
    fn id(&self) -> u64 {
        crate::vrchat_link_ui::LinkCard::id(self)
    }
    fn up(&self, _now_ms: u64) -> bool {
        true
    }
    fn size(&self) -> Vec2 {
        crate::vrchat_link_ui::LinkCard::size(self)
    }
    fn part_at(&self, p: Pos2) -> Option<Self::Part> {
        crate::vrchat_link_ui::part_at(self, p)
    }
    fn look(&self, _now_ms: u64) -> u64 {
        crate::vrchat_link_ui::look(self)
    }
    fn paint(&self, p: &egui::Painter, zoom: f32, hover: Option<Self::Part>, _now_ms: u64) {
        let pic = crate::social_notice_ui::art_texture(p.ctx(), &self.image_url);
        crate::vrchat_link_ui::paint(p, Pos2::ZERO, zoom, world_notice::GROUND, self, pic, hover);
    }
    fn press(&self, backend: &Ctl, part: Self::Part) {
        crate::vrchat_link_ui::press(backend, self, part);
    }
    fn goes_on_press(&self, part: Self::Part) -> bool {
        part != crate::vrchat_link_ui::Part::Yes
    }
    fn opacity(&self, _now_ms: u64) -> f32 {
        1.0
    }
    fn keyed(&self) -> Vec<(Self::Part, Rect)> {
        crate::vrchat_link_ui::keyed(self)
    }
}

/// The part that Left Alt and number `key` (an index) presses on `n`, when its keys are `live`.
fn key_part<T: Shown>(n: &T, key: Option<usize>, live: bool) -> Option<T::Part> {
    n.keyed().into_iter().nth(key.filter(|_| live)?).map(|(part, _)| part)
}

/// What is over VRChat's window this turn, and how the person reaches a card there.
pub(crate) struct Room<'a> {
    /// VRChat's camera panel is up: the card goes away (held) until it closes.
    pub away: bool,
    /// What lies over VRChat's window (window pixels): its Quick Menu or wheel, parts of ours, the menu mismatch corner.
    pub parts: &'a [Rect],
    /// VRChat's window at `origin` (screen pixels), `client` pixels large.
    pub origin: Pos2,
    pub client: Vec2,
    /// A menu is open (VRChat's or ours), or Left Alt is held: its time waits.
    pub hold: bool,
    /// Its keys are live (VRChat in front with the keyboard, the numbers not the wheel's), and Left Alt is held (its caps show).
    pub keys: bool,
    pub alt: bool,
}

/// What the person did at a card this turn.
#[derive(Default)]
pub(crate) struct Input {
    /// The card window's buttons since the last turn (down or up), or the buttons of the pointer Left Alt gives over the wheel.
    pub clicks: Vec<bool>,
    /// Where the pointer is (screen pixels).
    pub cursor: (i32, i32),
    /// Left Alt and a number just pressed, as an index.
    pub key: Option<usize>,
}

/// A card in the bottom right corner of VRChat's window, a window of its own.
pub(crate) struct Card<T: Shown> {
    pub(super) window: Option<PanelWindow>,
    canvas: Option<crate::overlay::Canvas>,
    px: [u32; 2],
    /// What its picture shows: what it is, its look, the part under the pointer, the language, its key caps.
    drawn: Option<(u64, u64, Option<T::Part>, orbiters_i18n::Language, bool)>,
    /// A button went down on this part of this card.
    down: Option<(u64, T::Part)>,
    /// The card pressed here: it goes at once, before the service's word.
    gone: Option<u64>,
    /// When the service last heard that it is held back; that the mouse is on it.
    held_said: Option<Instant>,
    pointed_said: Option<Instant>,
    /// Where it lies now (screen pixels), while it shows.
    at: Option<Rect>,
}

impl<T: Shown> Default for Card<T> {
    fn default() -> Self {
        Self { window: None, canvas: None, px: [0, 0], drawn: None, down: None, gone: None, held_said: None, pointed_said: None, at: None }
    }
}

impl<T: Shown> Card<T> {
    pub(super) fn owns(&self, id: isize) -> bool {
        self.window.as_ref().is_some_and(|w| w.id() == id)
    }

    /// Whether it shows at the screen's point `p`.
    pub(super) fn covers(&self, p: Pos2) -> bool {
        self.at.is_some_and(|r| r.contains(p))
    }

    /// Whether it shows now.
    pub(super) fn showing(&self) -> bool {
        self.at.is_some()
    }

    pub(super) fn hide(&mut self) {
        if let Some(w) = self.window.as_mut() {
            w.hide();
        }
        self.canvas = None;
        self.drawn = None;
        self.down = None;
        self.at = None;
    }

    /// Releases the hidden layered HWND + GDI bitmap when desktop overlays are idle.
    pub(super) fn evict(&mut self) {
        if !self.showing() {
            self.window = None;
            self.canvas = None;
            self.px = [0, 0];
            self.drawn = None;
        }
    }

    pub(super) fn raise(&self) {
        if let Some(w) = self.window.as_ref().filter(|w| w.presented()) {
            w.raise();
        }
    }

    /// The service hears it is held (its time waits), once a second.
    fn hold(&mut self, n: &T, backend: &Ctl, now: Instant) {
        if self.held_said.is_none_or(|at| now.duration_since(at) >= Duration::from_secs(1)) {
            self.held_said = Some(now);
            n.held(backend);
        }
    }

    /// One turn: `shown` the service's, `room` what is over VRChat's window, `input` what the person did. Says whether a press acted.
    pub(super) fn update(&mut self, backend: &Ctl, shown: Option<&T>, room: &Room, input: &Input, now: Instant, widget_ctx: &mut super::desktop::WidgetCtx) -> bool {
        let now_ms = crate::controller::unix_ms();
        let Some(n) = shown.filter(|n| n.up(now_ms) && self.gone != Some(n.id())) else {
            self.hide();
            return false;
        };
        let placed = (!room.away).then(|| n.place(room.client, room.parts)).flatten();
        let Some((rect, zoom)) = placed else {
            self.hide();
            self.hold(n, backend, now);
            return false;
        };
        if room.hold {
            self.hold(n, backend, now);
        }
        // Left Alt and a number: that part pressed, wherever the pointer is.
        if let Some(part) = key_part(n, input.key, room.keys) {
            n.press(backend, part);
            if n.goes_on_press(part) {
                self.gone = Some(n.id());
                self.hide();
            } else {
                self.drawn = None;
            }
            return true;
        }
        let px = [rect.width().ceil() as u32, rect.height().ceil() as u32];
        if self.px != px || self.window.is_none() || self.canvas.is_none() {
            if self.px != px || self.window.is_none() {
                self.window = PanelWindow::new(px[0], px[1], true).map_err(|e| log_warn!("corner card window: {e}", e = e)).ok(); // i18n: not shown (a log's line)
            }
            self.canvas = Some(crate::overlay::Canvas::with_shared(widget_ctx.get_or_init(), px[0], px[1], 1.0));
            self.px = px;
            self.drawn = None;
        }
        let screen = rect.translate(room.origin.to_vec2());
        let c = pos2(input.cursor.0 as f32, input.cursor.1 as f32);
        let over = screen.contains(c).then(|| n.part_at(((c - screen.min) / zoom).to_pos2())).flatten();
        if world_notice::pointed_due(&mut self.pointed_said, over.is_some(), now) {
            n.pointed(backend);
        }
        let mut acted = false;
        for &down in &input.clicks {
            if down {
                self.down = over.map(|p| (n.id(), p));
            } else if let Some((id, part)) = self.down.take() {
                if id == n.id() && over == Some(part) {
                    n.press(backend, part);
                    if n.goes_on_press(part) {
                        self.gone = Some(id);
                        acted = true;
                    } else {
                        // Drawn again at once as it is now (a question up, a share on its way).
                        self.drawn = None;
                        return true;
                    }
                }
            }
        }
        if acted {
            self.hide();
            return true;
        }
        let (Some(window), Some(canvas)) = (self.window.as_mut(), self.canvas.as_mut()) else { return false };
        let caps = room.keys && room.alt;
        let look = (n.id(), n.look(now_ms), over, orbiters_i18n::language(), caps);
        if self.drawn != Some(look) {
            let keyed: Vec<Rect> = if caps { n.keyed().into_iter().map(|(_, r)| r).collect() } else { Vec::new() };
            // The first paint loads the fonts.
            for _ in 0..if self.drawn.is_none() { 2 } else { 1 } {
                canvas.paint(0.0, |p| {
                    n.paint(p, zoom, over, now_ms);
                    paint_caps(p, zoom, &keyed);
                });
            }
            window.picture(canvas.pixels(), [0, 0, px[0], px[1]]);
            self.drawn = Some(look);
        }
        let alpha = (n.opacity(now_ms) * 255.0).round() as u8;
        window.place_if_changed(POINT { x: screen.min.x.round() as i32, y: screen.min.y.round() as i32 }, alpha);
        self.at = Some(screen);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    const SIZES: [(f32, f32); 7] = [(800.0, 600.0), (1024.0, 768.0), (1280.0, 720.0), (1600.0, 900.0), (1920.0, 1080.0), (2560.0, 1440.0), (3440.0, 1440.0)];

    /// Request20: in every shape of VRChat's window the card lies whole inside it, in its bottom right corner, clear of
    /// the menu mismatch corner (bottom left) and of VRChat's hints (its top corners), and with VRChat's Quick Menu open
    /// it lies clear of the menu, and in a 16:9 or wider window of our wing too (it may stay up then, where the pointer
    /// is free to press it).
    #[test]
    fn the_card_lies_in_the_bottom_right_corner_of_every_window() {
        for (w, h) in SIZES {
            let client = vec2(w, h);
            let (card, zoom) = rect(client);
            let window = Rect::from_min_size(Pos2::ZERO, client);
            assert!(window.contains_rect(card), "{w}x{h}: {card:?}");
            assert!(card.left() > w / 2.0 && card.top() > h * 0.7, "{w}x{h}: bottom right: {card:?}");
            assert!((w - card.right() - MARGIN * zoom).abs() < 0.5 && (h - card.bottom() - MARGIN * zoom).abs() < 0.5, "{w}x{h}: in the corner");
            assert!(card.width() <= w * 0.34, "{w}x{h}: small: {}", card.width());
            let (corner, _) = super::super::desktop::Corner::rect(client);
            assert!(!corner.intersects(card), "{w}x{h}: the mismatch corner");
            let qm = quick_menu_rect(client);
            let wing: Vec<Rect> = super::super::zones::layout(super::super::zones::Around::QuickMenu, client)
                .into_iter()
                .filter(|p| !p.zone.only_while_needed())
                .map(|p| p.rect)
                .collect();
            if w / h < 16.0 / 9.0 - 0.01 {
                // Batch 1215: the card is a row taller ("Don't show again"); in a 4:3 window its whole size reaches the menu's foot by a
                // few pixels, so with the Quick Menu open it lies there a little smaller, still in the corner (`place`).
                let (r, _) = place(client, CARD_TALL, &[qm]).expect("room beside the Quick Menu");
                assert!(clear(r, &[qm]) && r.right() > w * 0.9 && r.top() > h * 0.7, "{w}x{h}: {r:?}");
            } else {
                assert!(clear(card, &[qm]), "{w}x{h}: the Quick Menu {qm:?} {card:?}");
            }
            if w / h >= 16.0 / 9.0 - 0.01 {
                assert!(clear(card, &wing), "{w}x{h}: our wing");
            } else {
                // In a squarish window our parts go under the menu in a strip that reaches the corner: there the card is
                // held back while the Quick Menu is open, never laid over them.
                assert!(!clear(card, &wing), "{w}x{h}: the strip under the menu");
            }
        }
    }

    /// What lies on its place holds it back; what does not, does not.
    #[test]
    fn only_what_lies_on_its_place_holds_it_back() {
        let client = vec2(1920.0, 1080.0);
        let (card, _) = rect(client);
        assert!(clear(card, &[]));
        assert!(!clear(card, &[Rect::from_center_size(card.center(), vec2(10.0, 10.0))]));
        assert!(clear(card, &[Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))]));
    }

    /// Every part the Quick Menu's layouts (the wing with its foot rows, the strip) and a page of ours on it may lay over VRChat's window.
    fn quick_menu_parts(client: Vec2, strip: bool, sheet: bool) -> Vec<Rect> {
        use super::super::zones::{self, Around, Zone};
        let mut parts: Vec<Rect> = zones::layout_as(Around::QuickMenu, client, strip).into_iter().map(|p| p.rect).collect();
        parts.push(quick_menu_rect(client));
        if sheet {
            let (take, back) = zones::sheet_places(client, 1.0);
            parts.extend(take.into_iter().chain(back).chain(zones::place(Zone::SheetHint, client)).chain(zones::place(Zone::SheetPeek, client)).map(|p| p.rect));
        }
        parts
    }

    /// Every card that shows in the corner: the world notice (with and without its switch), the card of a 3D picture just taken, the avatar
    /// gun's (with and without its hint).
    const CARDS: [Vec2; 5] = [world_notice::CARD_TALL, world_notice::CARD_TALLER, crate::overlay::offer_card::CARD, crate::avatar_gun_ui::CARD, crate::avatar_gun_ui::TALL];

    /// Batch 1203, why the card went (Enzo: "if I open the quick menu to get the mouse pointer, the popup disappears"): at its corner and
    /// size, the foot of our wing ("Share 3D capture") lies on it with the Quick Menu open, in a 1920 x 1080 window as in a 1440p
    /// screen's maximized window (2560 x 1369), and the strip does in a squarish one; any page of ours put it away besides.
    #[test]
    fn the_wing_s_foot_lay_on_the_card_s_corner() {
        use super::super::zones::{self, Zone};
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1369.0)] {
            let client = vec2(w, h);
            let share = zones::place(Zone::QmShare, client).expect("the wing fits").rect;
            assert!(!clear(rect(client).0, &[share]), "{w}x{h}");
        }
    }

    /// With VRChat's Quick Menu open (the wing with all its rows, or the strip; a page of ours on it or not), its wheel with our ring
    /// around it, or nothing, every corner card finds a place over VRChat's window in every shape of it: clear of all of it and of the
    /// menu mismatch corner, whole inside the window, at no less than two thirds of its size, in its lower half but in a small window.
    #[test]
    fn with_a_menu_open_every_card_finds_room() {
        use super::super::zones::{self, Around};
        let (mut missing, mut top) = (Vec::new(), Vec::new());
        for (w, h) in SIZES.into_iter().chain([(2560.0, 1369.0), (1920.0, 1009.0), (1920.0, 1200.0)]) {
            let client = vec2(w, h);
            let window = Rect::from_min_size(Pos2::ZERO, client);
            let (corner, _) = super::super::desktop::Corner::rect(client);
            let mut menus: Vec<(&str, Vec<Rect>)> = vec![("nothing", Vec::new())];
            for (strip, sheet) in [(false, false), (false, true), (true, false), (true, true)] {
                menus.push((["wing", "wing + page", "strip", "strip + page"][strip as usize * 2 + sheet as usize], quick_menu_parts(client, strip, sheet)));
            }
            menus.push(("wheel", zones::layout(Around::Wheel, client).into_iter().map(|p| p.rect).chain([wheel_rect(client)]).collect()));
            for (menu, mut parts) in menus {
                parts.push(corner);
                for card in CARDS {
                    let base = rect_of(client, card).1;
                    let Some((r, zoom)) = place(client, card, &parts) else {
                        missing.push(format!("{w}x{h} {menu}: no room for {card:?}"));
                        continue;
                    };
                    assert!(window.contains_rect(r) && clear(r, &parts), "{w}x{h} {menu}: {r:?}");
                    assert!(zoom >= base * 0.66, "{w}x{h} {menu}: {zoom} of {base}");
                    if r.top() < h * 0.5 {
                        top.push(format!("{w}x{h} {menu}: {card:?}"));
                    }
                    if menu == "nothing" {
                        assert_eq!((r, zoom), rect_of(client, card), "{w}x{h}: with nothing open, its corner and size as before");
                    }
                }
            }
        }
        // Only the avatar gun's first change with its hint (the tallest card) in a 4:3 window with the Quick Menu open: put away until it closes, as before.
        assert!(missing.iter().all(|m| (m.starts_with("800x600") || m.starts_with("1024x768")) && m.ends_with("[344.0 186.0]")), "no room: {missing:#?}");
        // In the window's upper half (a top corner, where VRChat's own hints are) only in a small window.
        assert!(top.iter().all(|t| t.starts_with("800x600") || t.starts_with("1024x768")), "top corner: {top:#?}");
    }

    /// The keys press the card's parts in reading order, the cross last: the world notice's "Take a 3D picture", its switch, its
    /// "Don't show again" (batch 1215), its cross (once "Don't show again" was pressed, its cross alone);
    /// the share card's two slots then its cross (Not now / Share while it asks); the avatar gun's two answers.
    #[test]
    fn its_keys_follow_its_buttons() {
        use crate::controller::explorer::WorldNotice;
        let notice = WorldNotice { id: 7, world_id: "wrld_x".into(), world_name: "A world".into(), earns: Some(1.0), until_ms: u64::MAX, for_ms: 12_000, switch: None, off: false };
        assert_eq!(key_part(&notice, Some(0), true), Some(Part::Take));
        assert_eq!(key_part(&notice, Some(1), true), Some(Part::Off));
        assert_eq!(key_part(&notice, Some(2), true), Some(Part::Close));
        assert_eq!(key_part(&notice, Some(3), true), None, "no fourth");
        assert_eq!(key_part(&notice, Some(0), false), None, "keys not live (the wheel's numbers, another program in front)");
        assert_eq!(key_part(&notice, None, true), None);
        for (k, (part, r)) in notice.keyed().into_iter().enumerate() {
            assert_eq!(notice.part_at(cap_at(r)), Some(part), "cap {} lies on its part", k + 1);
        }
        assert!(notice.goes_on_press(Part::Take) && notice.goes_on_press(Part::Close) && !notice.goes_on_press(Part::Off), "Don't show again stays to say so");
        let said = WorldNotice { off: true, ..notice.clone() };
        assert_eq!(said.keyed().into_iter().map(|(p, _)| p).collect::<Vec<_>>(), vec![Part::Close]);
        assert!(said.goes_on_press(Part::Close));
        let gun = crate::controller::avatar_gun::Card {
            id: 1,
            kind: crate::controller::avatar_gun::CardKind::Ask,
            from: "Kite".into(),
            avatar_id: "avtr_x".into(),
            avatar: "Robot".into(),
            thumbnail: String::new(),
            until_ms: u64::MAX,
            for_ms: 20_000,
            hint: crate::controller::avatar_gun::Hint::None,
        };
        use crate::avatar_gun_ui::Part as G;
        assert_eq!(gun.keyed().into_iter().map(|(p, _)| p).collect::<Vec<_>>(), vec![G::Main, G::Other]);
        for (part, r) in gun.keyed() {
            assert_eq!(gun.part_at(cap_at(r)), Some(part));
        }
    }
}
