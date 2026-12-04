//! "No 3D picture of this world yet" in desktop mode (Request20), and the avatar gun's card the same way (`crate::avatar_gun_ui`): the card of [`crate::world_notice`] in the bottom right
//! corner of VRChat's window (VRChat's own hints are in its top corners, the menu mismatch corner in its bottom left), a
//! window of its own as the panels are: it never takes the focus, and only its card's pixels take the mouse, everything
//! around it goes to the game. It shows only with nothing in its way: not while one of our pages is open, nor VRChat's
//! wheel (it holds the pointer) or camera panel, nor while VRChat's Quick Menu or a part of ours lies on its place; held
//! back, it tells the service, which keeps its time waiting ([`Command::NoticeHeld`], as the headset's band does). A click
//! on the card takes a 3D picture, on its cross closes it (that world is not told again). It fades in and out at its
//! window's alpha: no new picture for that.

use super::desktop::PanelWindow;
use crate::backend::Ctl;
use crate::controller::explorer::{Command, WorldNotice};
use crate::world_notice::{self, Part, CARD};
use egui::{pos2, Pos2, Rect, Vec2};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;

/// Its margin from the window's edges, in its units.
const MARGIN: f32 = 14.0;

/// Where the world notice lies in a VRChat window of `client` pixels (window pixels), and its zoom (pixels a unit): in
/// the bottom right corner, by the window's height and a little smaller than the panels (1.35 at 1080 high), so that with
/// VRChat's Quick Menu open it lies right of the menu's foot and under our wing in every shape of window (`tests`).
pub(crate) fn rect(client: Vec2) -> (Rect, f32) {
    rect_of(client, CARD)
}

/// [`rect`] for a card of `card` units (the avatar gun's is a little larger).
pub(crate) fn rect_of(client: Vec2, card: Vec2) -> (Rect, f32) {
    let zoom = (client.y / 800.0).min(client.x / 1100.0).clamp(0.7, 2.0);
    let size = card * zoom;
    let m = MARGIN * zoom;
    (Rect::from_min_size(pos2(client.x - m - size.x, client.y - m - size.y), size), zoom)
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
        world_notice::part_at_in(p, self.switch.is_some())
    }
    fn look(&self, _now_ms: u64) -> u64 {
        // Its point, and its switch's words (batch 1129 D).
        super::super::floating::prompt::look_of((self.earns == Some(1.0), self.switch.as_ref().map(|s| s.label())))
    }
    fn paint(&self, p: &egui::Painter, zoom: f32, hover: Option<Part>, _now_ms: u64) {
        world_notice::paint_card_with(p, Pos2::ZERO, zoom, world_notice::GROUND, self.earns == Some(1.0), self.switch.as_ref(), hover);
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
    fn opacity(&self, now_ms: u64) -> f32 {
        world_notice::opacity(self, now_ms)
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
            None => {}
        }
    }
    fn pointed(&self, backend: &Ctl) {
        backend.explorer(Command::OfferPointed { offer: self.offer.id });
    }
    fn goes_on_press(&self, part: Self::Part) -> bool {
        part == crate::overlay::offer_card::Part::Close
    }
    fn opacity(&self, _now_ms: u64) -> f32 {
        1.0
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
}

/// A card in the bottom right corner of VRChat's window, a window of its own.
pub(crate) struct Card<T: Shown> {
    pub(super) window: Option<PanelWindow>,
    canvas: Option<crate::overlay::Canvas>,
    px: [u32; 2],
    /// What its picture shows: what it is, its look, the part under the pointer, the language.
    drawn: Option<(u64, u64, Option<T::Part>, orbiters_i18n::Language)>,
    /// A button went down on this part of this card.
    down: Option<(u64, T::Part)>,
    /// The card pressed here: it goes at once, before the service's word.
    gone: Option<u64>,
    /// When the service last heard that it is held back; that the mouse is on it.
    held_said: Option<Instant>,
    pointed_said: Option<Instant>,
}

impl<T: Shown> Default for Card<T> {
    fn default() -> Self {
        Self { window: None, canvas: None, px: [0, 0], drawn: None, down: None, gone: None, held_said: None, pointed_said: None }
    }
}

impl<T: Shown> Card<T> {
    pub(super) fn owns(&self, id: isize) -> bool {
        self.window.as_ref().is_some_and(|w| w.id() == id)
    }

    pub(super) fn hide(&mut self) {
        if let Some(w) = self.window.as_mut() {
            w.hide();
        }
        self.down = None;
    }

    pub(super) fn raise(&self) {
        if let Some(w) = self.window.as_ref().filter(|w| w.presented()) {
            w.raise();
        }
    }

    /// One turn: `shown` the service's, `in_the_way` one of our pages or VRChat's wheel or camera panel, `parts` what else
    /// lies over VRChat's window now (its Quick Menu, parts of ours), VRChat's window at `origin` (screen pixels) of `client`
    /// pixels, `clicks` the card window's buttons since the last turn (down or up), the pointer at `cursor`. Says whether a
    /// press acted.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn update(&mut self, backend: &Ctl, shown: Option<&T>, in_the_way: bool, parts: &[Rect], origin: Pos2, client: Vec2, clicks: &[bool], cursor: (i32, i32), now: Instant) -> bool {
        let now_ms = crate::controller::unix_ms();
        let Some(n) = shown.filter(|n| n.up(now_ms) && self.gone != Some(n.id())) else {
            self.hide();
            return false;
        };
        let (rect, zoom) = rect_of(client, n.size());
        if in_the_way || !clear(rect, parts) {
            self.hide();
            if self.held_said.is_none_or(|at| now.duration_since(at) >= Duration::from_secs(1)) {
                self.held_said = Some(now);
                n.held(backend);
            }
            return false;
        }
        let px = [rect.width().ceil() as u32, rect.height().ceil() as u32];
        if self.px != px || self.window.is_none() {
            self.window = PanelWindow::new(px[0], px[1], true).map_err(|e| log_warn!("corner card window: {e}", e = e)).ok(); // i18n: not shown (a log's line)
            self.canvas = Some(crate::overlay::Canvas::new(px[0], px[1]));
            self.px = px;
            self.drawn = None;
        }
        let screen = rect.translate(origin.to_vec2());
        let c = pos2(cursor.0 as f32, cursor.1 as f32);
        let over = screen.contains(c).then(|| n.part_at(((c - screen.min) / zoom).to_pos2())).flatten();
        if world_notice::pointed_due(&mut self.pointed_said, over.is_some(), now) {
            n.pointed(backend);
        }
        let mut acted = false;
        for &down in clicks {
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
        let look = (n.id(), n.look(now_ms), over, orbiters_i18n::language());
        if self.drawn != Some(look) {
            // The first paint loads the fonts.
            for _ in 0..if self.drawn.is_none() { 2 } else { 1 } {
                canvas.paint(0.0, |p| n.paint(p, zoom, over, now_ms));
            }
            window.picture(canvas.pixels(), [0, 0, px[0], px[1]]);
            self.drawn = Some(look);
        }
        let alpha = (n.opacity(now_ms) * 255.0).round() as u8;
        window.place_if_changed(POINT { x: screen.min.x.round() as i32, y: screen.min.y.round() as i32 }, alpha);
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
            assert!(clear(card, &[qm]), "{w}x{h}: the Quick Menu {qm:?} {card:?}");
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
}
