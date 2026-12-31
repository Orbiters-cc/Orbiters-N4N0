//! Arranging a page (batch 1314): the whole of it made smaller, so that nothing has to be scrolled to while something is carried; under it the chosen panel's sizes, and
//! beside it what is not on it. One frame for Home ([`crate::pages`]) and the menus' All tools, each a [`Board`]: what its panels are, where they go, how they look.
//!
//! A panel is dragged to its place, or chosen, "Move" pressed, and then its place: the others make room, the place it will have is the bright one, and it is carried beside
//! that place, never over it. It holds still in a trembling hand: a press becomes a drag only after [`DRAG_AFTER`], and another place has to be nearer than the one it has
//! by [`NEARER_BY`] for [`FOR_AS_LONG`] before the others move. Every change is kept as it is made, and Undo takes each back.

use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Key as Press, Painter, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::paint;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Variant};

/// How far a press goes before it carries the panel (points: a laser's tremble at the menu's distance stays under it).
const DRAG_AFTER: f32 = 14.0;
const NEARER_BY: f32 = 10.0;
const FOR_AS_LONG: f64 = 0.09;
const RADIUS: f32 = 14.0;
/// What a laser finds of a grip, however small it looks: as large as a button.
const GRIP: f32 = 44.0;
/// How many changes can be taken back.
const UNDOS: usize = 20;
/// Around the page's map, where a panel carried a little past its edge still has a place.
const PAST_EDGE: f32 = 36.0;

/// Which panel: its kind, and whose or which where there can be several of a kind.
pub type Key = (&'static str, String);

/// What a panel is called and how it looks.
#[derive(Clone)]
pub struct Face {
    pub name: String,
    pub icon: &'static str,
    pub color: Color32,
    /// Where what it has is still found once it is away, or why it stays. May be empty.
    pub away: &'static str,
}

/// Where the hand is, and the middle of what it carries.
#[derive(Clone, Copy, Debug)]
pub struct Hand {
    pub at: Pos2,
    pub middle: Pos2,
}

/// The words of what is beside the page.
pub struct Words {
    pub add: &'static str,
    /// Under it, on a board that offers few.
    pub how: &'static str,
    pub drop: &'static str,
    pub all_there: &'static str,
}

/// A page that can be arranged.
pub trait Board {
    type Page: Clone + PartialEq;

    /// As it comes.
    fn usual(&self) -> Self::Page;
    /// Every panel on it, in its place on a map this large.
    fn lay(&self, page: &Self::Page, map: Rect) -> Vec<(Key, Rect)>;
    /// The page with `key` where the hand has it: the nearest of all the places it could have, and how far that is; and how far the one it has on `now` is. `page` is the
    /// page as it was before, which may not have `key` on it yet.
    fn put(&self, page: &Self::Page, now: Option<&Self::Page>, key: &Key, map: Rect, hand: Hand) -> (Option<(Self::Page, f32)>, f32);
    /// One place on or back, for the keys.
    fn step(&self, page: &Self::Page, key: &Key, on: bool) -> Option<Self::Page>;
    /// The page with one more, at the first place it has room.
    fn with(&self, page: &Self::Page, key: &Key) -> Self::Page;
    /// The page without it; none: it stays.
    fn without(&self, page: &Self::Page, key: &Key) -> Option<Self::Page>;

    /// What its sizes are called, the smallest first, and which it has.
    fn sizes(&self, key: &Key) -> Vec<&'static str>;
    fn size(&self, page: &Self::Page, key: &Key) -> usize;
    fn sized(&self, page: &Self::Page, key: &Key, size: usize) -> Self::Page;
    /// A size as a small picture in `at`: the panel in `mine`, the rest of the page in `other`.
    fn size_picture(&self, p: &Painter, at: Rect, key: &Key, size: usize, mine: Color32, other: Color32);
    /// Something to say about the size it has, where the page does not show it.
    fn note(&self, _page: &Self::Page, _key: &Key) -> Option<&'static str> {
        None
    }
    /// The size it has with its corner pulled to `corner`, on a page whose panels have a corner to pull.
    fn pulled(&self, _page: &Self::Page, _key: &Key, _map: Rect, _corner: Pos2) -> Option<usize> {
        None
    }

    fn face(&self, key: &Key) -> Face;
    /// The corners its panels are drawn with.
    fn round(&self) -> f32 {
        RADIUS
    }
    /// What is under the panels; before they are drawn.
    fn ground(&self, _p: &Painter, _page: &Self::Page, _map: Rect) {}
    fn draw(&self, ui: &mut Ui, page: &Self::Page, key: &Key, at: Rect, alpha: f32);
    /// How large it is while it is carried, and it then.
    fn carried(&self, page: &Self::Page, key: &Key) -> Vec2;
    fn draw_carried(&self, ui: &mut Ui, page: &Self::Page, key: &Key, at: Rect) {
        self.draw(ui, page, key, at, 1.0);
    }

    fn words(&self) -> Words;
    /// The groups what can be added is in; none: it is a few, and all of it shows.
    fn groups(&self) -> &'static [&'static str] {
        &[]
    }
    /// What can be added, of that group, or by what is searched for; with what each is called.
    fn offers(&self, page: &Self::Page, group: usize, search: &str) -> Vec<(Key, String)>;
    /// How large one is among those, in a column this wide.
    fn offer_size(&self, key: &Key, wide: f32) -> Vec2;
    fn draw_offer(&self, ui: &mut Ui, key: &Key, name: &str, at: Rect, lit: f32);
}

/// What the person did.
#[derive(Clone, Debug, PartialEq)]
pub enum Did<P> {
    /// The page is now this.
    Changed(P),
    /// How everything looks.
    Look,
    Done,
}

/// Where what is carried goes.
#[derive(Clone, Debug, PartialEq)]
enum To<P> {
    /// The page with it there.
    Page(P),
    /// Off the page.
    Away(P),
    /// Nowhere: as it was.
    Back,
}

struct Moving<P> {
    key: Key,
    /// Carried with nothing held: the next press puts it down.
    by_press: bool,
    /// Its corner is pulled.
    pulls: bool,
    /// From the pointer to its middle.
    grab: Vec2,
    to: To<P>,
    /// Another place, nearer since then.
    nearer: Option<(To<P>, f64)>,
}

struct Pressed {
    key: Key,
    from: Pos2,
    grab: Vec2,
    /// It is among those that can be added.
    offered: bool,
}

pub struct Arrange<P> {
    chosen: Option<Key>,
    pressed: Option<Pressed>,
    moving: Option<Moving<P>>,
    /// The pointer as it was last over the page.
    at: Option<Pos2>,
    /// The pages before each change, the newest last.
    past: Vec<P>,
    group: usize,
    /// What is searched for among what can be added, while that is.
    search: Option<String>,
    leaf: usize,
    /// Where what can be added was drawn last.
    offered: Vec<(Key, Rect)>,
    /// Undo was asked for.
    undoing: bool,
    /// It was done with.
    done: bool,
}

impl<P> Default for Arrange<P> {
    fn default() -> Self {
        Self { chosen: None, pressed: None, moving: None, at: None, past: Vec::new(), group: 0, search: None, leaf: 0, offered: Vec::new(), undoing: false, done: false }
    }
}

/// Where `key` is among them.
pub fn of(key: &Key, blocks: &[(Key, Rect)]) -> Option<Rect> {
    blocks.iter().find(|b| b.0 == *key).map(|b| b.1)
}

/// The panes of the frame in `page`: the page's map, what is under it, what is beside it.
fn panes(page: Rect) -> (Rect, Rect, Rect) {
    let beside = (page.width() * 0.335).clamp(212.0, 330.0);
    let add = Rect::from_min_max(pos2(page.right() - beside, page.top()), page.max);
    let left = page.width() - beside - 18.0;
    let high = if left < TWO_LINES { 188.0 } else { 160.0 };
    let under = Rect::from_min_max(pos2(page.left(), page.bottom() - high), pos2(page.left() + left, page.bottom()));
    (Rect::from_min_max(page.min, pos2(under.right(), under.top() - 12.0)), under, add)
}

/// Narrower than this the sizes and what else can be done are on two lines.
const TWO_LINES: f32 = 560.0;

/// Where what is carried is drawn: at the hand, moved aside the least so that it never covers the place it will have.
fn beside(card: Vec2, hand: Pos2, slot: Option<Rect>, room: Rect) -> Rect {
    let inside = |r: Rect| r.translate(vec2((room.left() - r.left()).max(0.0) - (r.right() - room.right()).max(0.0), (room.top() - r.top()).max(0.0) - (r.bottom() - room.bottom()).max(0.0)));
    let want = inside(Rect::from_center_size(hand, card));
    let Some(slot) = slot.map(|s| s.expand(10.0)).filter(|s| s.intersects(want)) else { return want };
    let aside = [vec2(slot.left() - want.right(), 0.0), vec2(slot.right() - want.left(), 0.0), vec2(0.0, slot.top() - want.bottom()), vec2(0.0, slot.bottom() - want.top())];
    let over = |r: &Rect| r.intersect(slot).size().max(Vec2::ZERO).x * r.intersect(slot).size().max(Vec2::ZERO).y;
    aside.into_iter().map(|by| (by.length(), inside(want.translate(by)))).min_by(|a, b| {
        // (A page full of it: where it covers the least.)
        (over(&a.1) > 1.0, over(&a.1).max(1.0), a.0).partial_cmp(&(over(&b.1) > 1.0, over(&b.1).max(1.0), b.0)).unwrap_or(std::cmp::Ordering::Equal)
    }).map_or(want, |a| a.1)
}

impl<P: Clone + PartialEq> Arrange<P> {
    /// The panel chosen from outside (the screenshot review), carried to that place when given.
    pub fn stage(&mut self, key: Key, carried_at: Option<Pos2>) {
        self.at = carried_at;
        self.moving = carried_at.map(|_| Moving { key: key.clone(), by_press: true, pulls: false, grab: Vec2::ZERO, to: To::Back, nearer: None });
        self.chosen = Some(key);
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    /// The page as it was before the last change.
    pub fn undo(&mut self) -> Option<P> {
        self.moving = None;
        self.past.pop()
    }

    /// What can be added that shows now.
    pub fn offered(&self) -> impl Iterator<Item = &Key> {
        self.offered.iter().map(|o| &o.0)
    }

    /// The page being arranged over `full`, which is all it takes. `title`: its name, over it with the look, Undo and Done, on a page whose head does not have those.
    pub fn show<B: Board<Page = P>>(&mut self, ui: &mut Ui, full: Rect, title: Option<&str>, page: &P, b: &B) -> Option<Did<P>> {
        let ctx = ui.ctx().clone();
        let mut did = None;
        if self.done {
            // (Begun anew after Done: with nothing chosen.)
            (self.done, self.chosen) = (false, None);
        }
        let wide = (full.width() - 40.0).min(1080.0);
        let mut inside = Rect::from_min_max(pos2(full.center().x - wide / 2.0, full.top()), pos2(full.center().x + wide / 2.0, full.bottom()));
        if let Some(title) = title {
            self.title(ui, Rect::from_min_size(inside.min, vec2(wide, 40.0)), title, &mut did);
            inside.min.y += 52.0;
        }
        let (map, under, add) = panes(inside);
        if self.chosen.as_ref().is_some_and(|k| self.moving.is_none() && of(k, &b.lay(page, map)).is_none()) {
            self.chosen = None;
        }
        self.sizes(ui, under, page, b, &mut did);
        self.adding(ui, add, page, b, &mut did);
        self.follow(ui, page, b, map, add, &mut did);

        let shown = match (&self.moving, &did) {
            (Some(Moving { to: To::Page(to) | To::Away(to), .. }), _) => to.clone(),
            (None, Some(Did::Changed(new))) => new.clone(),
            _ => page.clone(),
        };
        let p = ui.painter().clone();
        b.ground(&p, &shown, map);
        let laid = b.lay(&shown, map);
        let carried = self.moving.as_ref().filter(|m| !m.pulls).map(|m| m.key.clone());
        // The place it will have, under the others as they make room.
        let slot = carried.as_ref().and_then(|k| of(k, &laid));
        if let Some(slot) = slot {
            let r = settle(&ctx, Id::unique("arrange-slot"), slot, Spring::SNAPPY);
            paint::fill_squircle(&p, r, theme::squircle(b.round()), theme::alpha(theme::accent(), 0.30));
            paint::stroke_squircle(&p, r, theme::squircle(b.round()), Stroke::new(2.5, theme::accent()));
        }
        for (key, rect) in laid.iter().filter(|l| Some(&l.0) != carried.as_ref()) {
            let r = settle(&ctx, Id::unique(("arrange-at", key)), *rect, Spring::BOUNCY);
            self.panel(ui, &shown, key, r, b, carried.is_some());
        }
        if let (Some(key), None) = (self.chosen.clone().filter(|_| carried.is_none()), self.pressed.as_ref()) {
            if let Some(rect) = of(&key, &laid) {
                let r = settle(&ctx, Id::unique(("arrange-at", &key)), rect, Spring::BOUNCY);
                self.grips(ui, &key, r, b.without(page, &key).is_some(), b.pulled(page, &key, map, r.max).is_some(), b.round());
            }
        }
        if let (Some(key), Some(m)) = (carried, self.moving.as_ref()) {
            if let Some(at) = self.at {
                let to = beside(b.carried(&shown, &key), at + m.grab * 0.4, slot, full.shrink(6.0));
                let r = settle(&ctx, Id::unique("arrange-carried"), to, Spring::SNAPPY);
                paint::shadow(ui.painter(), r, RADIUS, vec2(0.0, 10.0), 26.0, -2.0, theme::black(0.6));
                paint::fill_squircle(ui.painter(), r, theme::squircle(RADIUS), theme::ink_850());
                b.draw_carried(ui, &shown, &key, r);
                paint::stroke_squircle(ui.painter(), r.shrink(0.75), theme::squircle(RADIUS), Stroke::new(2.0, theme::white(0.7)));
            }
        }
        if std::mem::take(&mut self.undoing) && did.is_none() {
            return self.undo().map(Did::Changed);
        }
        self.done = matches!(did, Some(Did::Done));
        if let Some(Did::Changed(new)) = &did {
            if new == page {
                return None;
            }
            self.past.push(page.clone());
            if self.past.len() > UNDOS {
                self.past.remove(0);
            }
        }
        did
    }

    /// The page's name, and what its head has where it has one.
    fn title(&mut self, ui: &mut Ui, at: Rect, title: &str, did: &mut Option<Did<P>>) {
        let title = orbiters_ui::retro::caps(title);
        let title = Txt::new(title, 20.0).weight(weight::SEMIBOLD).tracking(-0.01);
        let mut left = at.width() - widgets::text_size(ui, &title).x - 12.0;
        let buttons = [(DONE, icons::CHECK, Variant::Primary), (UNDO, icons::ARROW_COUNTER_CLOCKWISE, Variant::Secondary), (LOOK, icons::PALETTE, Variant::Secondary)];
        // (Where the room ends their signs alone, Undo's first: Done has its word always.)
        let whole = [DONE, LOOK, UNDO].map(|id| {
            let w = Button::new(tr(id)).icon(icons::CHECK).desired_width(ui) + 8.0;
            let signs = if id == LOOK { 48.0 } else { 0.0 };
            let fits = id == DONE || w + signs <= left;
            left -= if fits { w } else { 48.0 };
            (id, fits)
        });
        let mut x = at.right();
        for (id, icon, variant) in buttons {
            let on = id != UNDO || self.can_undo();
            let whole = whole.iter().any(|w| w.0 == id && w.1);
            let button = Button::new(tr(id)).icon(icon).variant(variant).enabled(on).id_salt(("arrange", id));
            let w = if whole { button.desired_width(ui) } else { 40.0 };
            let r = Rect::from_min_size(pos2(x - w, at.top()), vec2(w, 40.0));
            x -= w + 8.0;
            // (With nothing to take back yet, the sign alone would look like one that works.)
            let pressed = if whole { button.show_at(ui, r).clicked() } else { on && IconButton::new(icon, id).size(40.0, 18.0).id_salt(("arrange", id)).show_at(ui, r).clicked() };
            if pressed {
                match id {
                    DONE => *did = Some(Did::Done),
                    LOOK => *did = Some(Did::Look),
                    _ => self.undoing = true,
                }
            }
        }
        widgets::text_truncated(ui.painter(), pos2(at.left(), at.center().y), Align2::LEFT_CENTER, &title, x - at.left());
    }

    /// The pointer and the keys over the page.
    fn follow<B: Board<Page = P>>(&mut self, ui: &mut Ui, page: &P, b: &B, map: Rect, add: Rect, did: &mut Option<Did<P>>) {
        let ctx = ui.ctx().clone();
        let now = anim::time(&ctx);
        // (Nothing lies over the page here: what is under the pointer is this map's.)
        let whole = ui.interact(map.expand(8.0), Id::unique("arrange-map"), Sense::click_and_drag());
        let (at, down, held, up, escape) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released(), i.key_pressed(Press::Escape)));
        self.at = at.or(self.at);
        if escape {
            // What is under way first, then what is chosen or searched for, then the page itself.
            if self.moving.take().is_none() && self.search.take().is_none() && self.chosen.take().is_none() {
                *did = Some(Did::Done);
            }
            self.pressed = None;
            return;
        }
        self.keys(&ctx, page, b, did);
        let Some(p) = self.at else { return };
        if self.moving.is_some() {
            return self.carry(&ctx, page, b, map, add, p, now, (down, held, up), did);
        }
        let blocks = b.lay(page, map);
        if down && whole.contains_pointer() {
            // The chosen one's grips are over its neighbours.
            if let Some((key, r)) = self.chosen.clone().and_then(|k| of(&k, &blocks).map(|r| (k, r))) {
                if b.pulled(page, &key, map, r.max).is_some() && grip(r.max - Vec2::splat(6.0)).contains(p) {
                    self.moving = Some(Moving { key, by_press: false, pulls: true, grab: r.max - p, to: To::Back, nearer: None });
                    return;
                }
                if grip(r.min).contains(p) && !r.shrink(r.size().min_elem() * 0.3).contains(p) {
                    if let Some(new) = b.without(page, &key) {
                        widgets::note_press(TAKE_AWAY);
                        self.chosen = None;
                        *did = Some(Did::Changed(new));
                        return;
                    }
                }
            }
            match blocks.iter().find(|q| q.1.contains(p)) {
                Some((key, r)) => self.pressed = Some(Pressed { key: key.clone(), from: p, grab: r.center() - p, offered: false }),
                None => self.chosen = None,
            }
        }
        if let Some((key, r)) = self.offered.iter().find(|o| down && o.1.contains(p) && add.contains(p)) {
            self.pressed = Some(Pressed { key: key.clone(), from: p, grab: r.center() - p, offered: true });
        }
        if let Some(pressed) = self.pressed.take() {
            if up || !held {
                if !pressed.offered {
                    widgets::note_press(&b.face(&pressed.key).name);
                    // (The keys are its own from here.)
                    ctx.memory_mut(|m| m.request_focus(panel_id(&pressed.key)));
                    self.chosen = Some(pressed.key);
                }
            } else if (p - pressed.from).length() > DRAG_AFTER {
                self.chosen = Some(pressed.key.clone());
                self.moving = Some(Moving { key: pressed.key, by_press: false, pulls: false, grab: pressed.grab, to: To::Back, nearer: None });
                ctx.request_repaint();
            } else {
                self.pressed = Some(pressed);
            }
        }
    }

    /// Something is on its way.
    #[allow(clippy::too_many_arguments)]
    fn carry<B: Board<Page = P>>(&mut self, ctx: &egui::Context, page: &P, b: &B, map: Rect, add: Rect, p: Pos2, now: f64, (down, held, up): (bool, bool, bool), did: &mut Option<Did<P>>) {
        let Some(moving) = self.moving.as_mut() else { return };
        let inside = map.expand(PAST_EDGE);
        let has = match &moving.to {
            To::Page(to) => Some(to),
            _ => None,
        };
        let on_page = of(&moving.key, &b.lay(page, map)).is_some();
        let (best, sure) = if moving.pulls {
            let to = b.pulled(page, &moving.key, map, p + moving.grab).map_or(To::Back, |size| To::Page(b.sized(page, &moving.key, size)));
            (to, true)
        } else if add.contains(p) && !inside.contains(p) || add.contains(p) && on_page {
            (if on_page { b.without(page, &moving.key).map_or(To::Back, To::Away) } else { To::Back }, true)
        } else if !inside.contains(p) {
            (To::Back, true)
        } else {
            let hand = Hand { at: p, middle: p + moving.grab };
            let (best, here) = b.put(page, has, &moving.key, map, hand);
            match best {
                // Nothing jumps over a hair's breadth.
                Some((to, far)) => (To::Page(to), has.is_none() || here - far > NEARER_BY),
                None => (To::Back, true),
            }
        };
        if best == moving.to {
            moving.nearer = None;
        } else {
            let since = moving.nearer.as_ref().filter(|n| n.0 == best).map_or(now, |n| n.1);
            if sure && (now - since >= FOR_AS_LONG || moving.to == To::Back) {
                (moving.to, moving.nearer) = (best, None);
            } else {
                moving.nearer = sure.then_some((best, since));
            }
            ctx.request_repaint();
        }
        ctx.set_cursor_icon(if moving.pulls { CursorIcon::ResizeNwSe } else { CursorIcon::Grabbing });
        // Let go, or pressed where it goes.
        let there = if moving.by_press { down && (inside.contains(p) || add.contains(p)) } else { up || !held };
        if there {
            let Some(moving) = self.moving.take() else { return };
            self.pressed = None;
            // (A quick hand lets go before its place was believed: where it is then counts.)
            match moving.nearer.map_or(moving.to, |n| n.0) {
                To::Page(new) if new != *page => *did = Some(Did::Changed(new)),
                To::Away(new) => {
                    self.chosen = None;
                    *did = Some(Did::Changed(new));
                }
                _ => {}
            }
        }
    }

    /// The chosen one by the keys, for whoever has a keyboard: the arrows move it, with Shift they change its size, Delete takes it away.
    fn keys<B: Board<Page = P>>(&mut self, ctx: &egui::Context, page: &P, b: &B, did: &mut Option<Did<P>>) {
        if self.moving.is_some() || ctx.text_edit_focused() {
            return;
        }
        let (on, back, shift, gone, undo) = ctx.input(|i| {
            let k = |k| i.key_pressed(k);
            (k(Press::ArrowDown) || k(Press::ArrowRight), k(Press::ArrowUp) || k(Press::ArrowLeft), i.modifiers.shift, k(Press::Delete), i.modifiers.command && k(Press::Z))
        });
        if undo && self.can_undo() {
            self.undoing = true;
            return;
        }
        // (What was taken away is chosen no more, and comes back by the keys all the same.)
        let Some(key) = self.chosen.clone() else { return };
        let new = if gone {
            b.without(page, &key)
        } else if on != back && shift {
            let (has, all) = (b.size(page, &key), b.sizes(&key).len());
            let to = if on { has + 1 } else { has.wrapping_sub(1) };
            (to < all).then(|| b.sized(page, &key, to))
        } else if on != back {
            b.step(page, &key, on)
        } else {
            None
        };
        if let Some(new) = new.filter(|n| n != page) {
            *did = Some(Did::Changed(new));
        }
    }

    fn panel<B: Board<Page = P>>(&mut self, ui: &mut Ui, shown: &P, key: &Key, r: Rect, b: &B, moving: bool) {
        let ctx = ui.ctx().clone();
        let id = panel_id(key);
        let name = b.face(key).name;
        widgets::note_control(&ctx, &name, r, true);
        // (By the keys it is reached as every control is; the arrows are then its own.)
        let resp = ui.interact(r, id, Sense::focusable_noninteractive());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
        if resp.gained_focus() {
            self.chosen = Some(key.clone());
        }
        if resp.has_focus() {
            ctx.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        }
        let pointed = !moving && ui.rect_contains_pointer(r);
        if pointed {
            ctx.set_cursor_icon(CursorIcon::Grab);
        }
        let on = |salt: &str, on: bool| anim::toggle(&ctx, id.with(salt), on, Spring::SNAPPY).clamp(0.0, 1.0);
        let hover = on("hover", pointed);
        let chosen = on("chosen", self.chosen.as_ref() == Some(key));
        let held = on("held", self.pressed.as_ref().is_some_and(|q| !q.offered && q.key == *key));
        let r = r.shrink(2.0 * held);
        b.draw(ui, shown, key, r, if moving { 0.6 } else { 1.0 });
        if hover.max(chosen) > 0.01 {
            // (Over its very edge: nothing of its colour looks out from behind the line.)
            paint::stroke_squircle(ui.painter(), r.expand(0.75), theme::squircle(b.round() + 0.75), Stroke::new(1.5 + chosen, theme::alpha(theme::fg(), (hover * 0.45).max(chosen))));
        }
    }

    /// What the chosen one is made larger and taken away by.
    fn grips(&self, ui: &mut Ui, key: &Key, r: Rect, goes: bool, pulls: bool, round: f32) {
        let p = ui.painter().clone();
        let pointer = ui.ctx().pointer_latest_pos();
        let lit = |c: Pos2, id: &str| anim::toggle(ui.ctx(), Id::unique(("arrange-grip", id, key)), pointer.is_some_and(|q| grip(c).contains(q)), Spring::SNAPPY).clamp(0.0, 1.0);
        if goes {
            let c = r.min;
            widgets::note_control(ui.ctx(), TAKE_AWAY_CORNER, grip(c), true);
            let lit = lit(c, "away");
            p.circle_filled(c, 13.0 + 2.0 * lit, theme::black(0.45));
            p.circle_filled(c, 11.5 + 2.0 * lit, theme::mix(Color32::from_rgb(0x3b, 0x3c, 0x42), theme::DANGER, lit));
            widgets::icon(&p, c, icons::MINUS, 14.0, Color32::WHITE);
        }
        if pulls {
            let c = r.max - Vec2::splat(6.0);
            widgets::note_control(ui.ctx(), PULL_CORNER, grip(c), true);
            let lit = lit(c, "pull");
            // The corner itself, thick and with round ends: something to hold.
            let round = round.max(8.0);
            let middle = r.max - Vec2::splat(round);
            const LEG: f32 = 5.0;
            let mut points = vec![middle + vec2(round, -LEG)];
            points.extend((0..=16).map(|i| {
                let a = std::f32::consts::FRAC_PI_2 * i as f32 / 16.0;
                middle + vec2(a.cos(), a.sin()) * round
            }));
            points.push(middle + vec2(-LEG, round));
            let wide = 6.0 + 2.0 * lit;
            for (w, ink) in [(wide + 3.0, theme::ink_950()), (wide, Color32::WHITE)] {
                for end in [points[0], points[points.len() - 1]] {
                    p.circle_filled(end, w / 2.0, ink);
                }
                p.add(egui::Shape::line(points.clone(), Stroke::new(w, ink)));
            }
        }
    }

    /// Under the page: the chosen one's sizes and what else can be done with it; with none chosen, how it goes, and the way back to the page as it comes.
    fn sizes<B: Board<Page = P>>(&mut self, ui: &mut Ui, pane: Rect, page: &P, b: &B, did: &mut Option<Did<P>>) {
        let p = ui.painter().clone();
        paint::fill_squircle(&p, pane, theme::squircle(20.0), theme::white(0.045));
        let inside = pane.shrink2(vec2(16.0, 12.0));
        let carrying = self.moving.as_ref().is_some_and(|m| m.by_press);
        let line = pos2(inside.left(), inside.top() + 14.0);
        // (One on its way from beside the page is not on it yet.)
        let there = |k: &Key| of(k, &b.lay(page, Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0)))).is_some();
        let Some(key) = self.chosen.clone().filter(there) else {
            let galley = p.layout_job(Txt::new(tr(HOW), 14.5).color(theme::fg_2()).line_height(20.0).job(inside.width()));
            p.galley(inside.min + vec2(0.0, 2.0), galley, theme::fg_2());
            let back = Button::new(tr(PUT_BACK)).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Secondary).enabled(*page != b.usual() && self.moving.is_none()).id_salt("arrange-back");
            let w = back.desired_width(ui).min(inside.width());
            if back.show_at(ui, Rect::from_min_size(pos2(inside.left(), inside.bottom() - 42.0), vec2(w, 42.0))).clicked() {
                self.chosen = None;
                *did = Some(Did::Changed(b.usual()));
            }
            return;
        };
        let face = b.face(&key);
        widgets::icon(&p, line + vec2(11.0, 0.0), face.icon, 21.0, face.color);
        let name = Txt::new(face.name.as_str(), 17.0).weight(weight::SEMIBOLD);
        let wide = widgets::text_size(ui, &name).x.min(inside.width() - 68.0);
        widgets::text_truncated(&p, line + vec2(32.0, 0.0), Align2::LEFT_CENTER, &name, inside.width() - 68.0);
        let (hint, ink) = if carrying { (tr(PRESS_WHERE), theme::accent()) } else { (tr(b.note(page, &key).unwrap_or(DRAG_OR_MOVE)), theme::fg_2()) };
        let left = inside.width() - 32.0 - wide - 14.0 - 36.0;
        // Back to the page as a whole, which has the way to how it was.
        let close = Rect::from_center_size(pos2(inside.right() - 13.0, line.y), Vec2::splat(34.0));
        if IconButton::new(icons::X, mark("Choose none")).size(34.0, 15.0).id_salt("arrange-none").show_at(ui, close).clicked() {
            (self.chosen, self.moving) = (None, None);
        }
        if left > 90.0 {
            // (Smaller before it is cut.)
            let mut size = 13.5;
            while size > 11.5 && widgets::text_size(ui, &Txt::new(hint, size)).x > left {
                size -= 0.5;
            }
            widgets::text_truncated(&p, line + vec2(32.0 + wide + 14.0, 1.0), Align2::LEFT_CENTER, &Txt::new(hint, size).color(ink), left);
        }

        let names = b.sizes(&key);
        // (Pulled by its corner, the size it would have now.)
        let has = b.size(match self.moving.as_ref() { Some(Moving { pulls: true, to: To::Page(to), .. }) => to, _ => page }, &key);
        let two = pane.width() < TWO_LINES;
        let top = inside.top() + 34.0;
        let does = if two { inside.width() } else { (inside.width() * 0.34).clamp(150.0, 210.0) };
        let cards = if two { inside.width() } else { inside.width() - does - 16.0 };
        let high = if two { 74.0 } else { inside.bottom() - top };
        let w = ((cards - 8.0 * (names.len() as f32 - 1.0)) / names.len().max(1) as f32).min(92.0);
        for (i, name) in names.iter().enumerate() {
            let r = Rect::from_min_size(pos2(inside.left() + i as f32 * (w + 8.0), top), vec2(w, high));
            let picture = |p: &Painter, at: Rect, mine: Color32, other: Color32| b.size_picture(p, at, &key, i, mine, other);
            if size_card(ui, r, (&key, i), *name, i == has, &picture) && i != has {
                self.moving = None;
                *did = Some(Did::Changed(b.sized(page, &key, i)));
            }
        }
        // Move, and away: beside the sizes, or under them.
        let gone = b.without(page, &key);
        let half = (does - 8.0) / 2.0;
        let (first, second) = if two {
            let y = top + high + 10.0;
            let first = Rect::from_min_max(pos2(inside.left(), y), pos2(inside.left() + half, inside.bottom()));
            (first, first.translate(vec2(half + 8.0, 0.0)))
        } else {
            let first = Rect::from_min_size(pos2(inside.right() - does, top), vec2(does, (high - 8.0) / 2.0));
            (first, first.translate(vec2(0.0, first.height() + 8.0)))
        };
        let words = if carrying { tr("Cancel") } else { tr(MOVE) };
        if Button::new(words).icon(icons::ARROWS_OUT_CARDINAL).variant(Variant::Secondary).id_salt("arrange-move").hint(tr(PRESS_WHERE)).show_at(ui, first).clicked() {
            self.moving = (!carrying).then(|| Moving { key: key.clone(), by_press: true, pulls: false, grab: Vec2::ZERO, to: To::Back, nearer: None });
        }
        match gone {
            Some(new) => {
                if Button::new(tr(TAKE_AWAY)).icon(icons::MINUS).variant(Variant::Secondary).id_salt("arrange-away").hint(tr(face.away)).show_at(ui, second).clicked() {
                    (self.chosen, self.moving) = (None, None);
                    *did = Some(Did::Changed(new));
                }
            }
            // It says why it stays, in the button's place.
            None => {
                let (mut size, mut galley) = (12.5, None);
                while size >= 10.5 {
                    let g = p.layout_job(Txt::new(tr(face.away), size).color(theme::fg_2()).line_height(size + 3.5).job(second.width()));
                    let fits = g.size().y <= second.height() + 6.0;
                    galley = Some(g);
                    if fits {
                        break;
                    }
                    size -= 0.5;
                }
                if let Some(g) = galley {
                    p.galley(pos2(second.left(), second.top() + ((second.height() - g.size().y) / 2.0).max(0.0)), g, theme::fg_2());
                }
            }
        }
    }

    /// Beside the page: what can be added, by a press or by dragging it to its place; and where one of the page's is dropped to take it away.
    fn adding<B: Board<Page = P>>(&mut self, ui: &mut Ui, pane: Rect, page: &P, b: &B, did: &mut Option<Did<P>>) {
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let words = b.words();
        paint::fill_squircle(&p, pane, theme::squircle(20.0), theme::white(0.045));
        let inside = pane.shrink2(vec2(14.0, 12.0));
        let mut y = inside.top();
        let searches = !b.groups().is_empty();
        let head = Rect::from_min_size(inside.min, vec2(inside.width(), 40.0));
        let mut find = self.search.clone();
        if let Some(search) = find.as_mut() {
            let close = Rect::from_min_size(pos2(head.right() - 40.0, y), Vec2::splat(40.0));
            let field = Rect::from_min_max(head.min, pos2(close.left() - 6.0, head.bottom()));
            let mut child = ui.new_child(UiBuilder::new().max_rect(field).id_salt("arrange-search"));
            let resp = widgets::search_field(&mut child, "arrange-search", search, tr("Search"), field.width());
            if self.search.as_deref().is_some_and(str::is_empty) && search.is_empty() && !ctx.data(|d| d.get_temp::<bool>(asked_id()).unwrap_or(false)) {
                resp.request_focus();
                ctx.data_mut(|d| d.insert_temp(asked_id(), true));
            }
            if resp.changed() {
                self.leaf = 0;
            }
            if IconButton::new(icons::X, mark("Close")).size(40.0, 17.0).id_salt("arrange-search-close").show_at(ui, close).clicked() {
                find = None;
                self.leaf = 0;
            }
        } else {
            ctx.data_mut(|d| d.remove_temp::<bool>(asked_id()));
            let mut end = head.right();
            if searches {
                let button = Button::new(tr("Search")).icon(icons::MAGNIFYING_GLASS).variant(Variant::Secondary).id_salt("arrange-find");
                let w = button.desired_width(ui).min(head.width() * 0.6);
                end -= w + 8.0;
                if button.show_at(ui, Rect::from_min_size(pos2(head.right() - w, y), vec2(w, 38.0))).clicked() {
                    (find, self.leaf) = (Some(String::new()), 0);
                }
            }
            widgets::text_truncated(&p, pos2(head.left() + 4.0, head.center().y - 1.0), Align2::LEFT_CENTER, &Txt::new(tr(words.add), 18.0).weight(weight::SEMIBOLD), end - head.left() - 4.0);
        }
        self.search = find;
        y += 40.0;
        let offers = b.offers(page, self.group, self.search.as_deref().unwrap_or_default());
        if self.search.is_none() && searches {
            y += 8.0;
            let names: Vec<&str> = b.groups().iter().map(|g| tr(*g)).collect();
            // As wide as their words ask, all of the row's width between them; smaller where the language is long.
            let mut size = 14.0;
            let measured = |size: f32| names.iter().map(|n| widgets::text_size(ui, &Txt::new(*n, size).weight(weight::SEMIBOLD)).x).collect::<Vec<f32>>();
            while size > 11.0 && measured(size).iter().sum::<f32>() + 14.0 * names.len() as f32 + 5.0 * (names.len() as f32 - 1.0) > inside.width() {
                size -= 0.5;
            }
            let widths = measured(size);
            let spare = (inside.width() - 5.0 * (names.len() as f32 - 1.0) - widths.iter().sum::<f32>()) / names.len() as f32;
            let mut x = inside.left();
            for (i, name) in names.iter().enumerate() {
                let r = Rect::from_min_size(pos2(x, y), vec2(widths[i] + spare, 38.0));
                x = r.right() + 5.0;
                if chip(ui, r, name, size, i == self.group) && i != self.group {
                    (self.group, self.leaf) = (i, 0);
                }
            }
            y += 38.0;
        } else if self.search.is_none() && !offers.is_empty() {
            let galley = p.layout_job(Txt::new(tr(words.how), 13.5).color(theme::fg_2()).line_height(18.0).job(inside.width() - 8.0));
            let high = galley.size().y;
            p.galley(pos2(inside.left() + 4.0, y - 2.0), galley, theme::fg_2());
            y += high;
        }
        y += 12.0;
        // As many as fit, the rest on the next leaves.
        let room = Rect::from_min_max(pos2(inside.left(), y), inside.max);
        let sizes: Vec<Vec2> = offers.iter().map(|o| b.offer_size(&o.0, room.width())).collect();
        let mut leaves = leaves(&sizes, room.size());
        if leaves.len() > 1 {
            leaves = self::leaves(&sizes, room.size() - vec2(0.0, 50.0));
        }
        self.leaf = self.leaf.min(leaves.len().saturating_sub(1));
        self.offered.clear();
        let mut added = None;
        let going = self.moving.is_some();
        for (i, at) in leaves.get(self.leaf).into_iter().flatten() {
            let (key, name) = &offers[*i];
            let r = Rect::from_min_size(room.min + *at, sizes[*i]);
            let id = Id::unique(("arrange-offer", key));
            let resp = ui.interact(r, id, if going { Sense::hover() } else { Sense::click() });
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
            widgets::note_control(&ctx, name, r, true);
            let lit = anim::toggle(&ctx, id.with("lit"), !going && (resp.hovered() || resp.has_focus()), Spring::SNAPPY).clamp(0.0, 1.0);
            b.draw_offer(ui, key, name, r, lit);
            self.offered.push((key.clone(), r));
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !going {
                widgets::note_press(name);
                added = Some(key.clone());
            }
        }
        if let Some(key) = added {
            *did = Some(Did::Changed(b.with(page, &key)));
            self.chosen = Some(key);
        }
        if offers.is_empty() {
            // Said in the middle of its room, so that it does not look like a list that did not come.
            let (words, icon) = if self.search.is_some() { (NOTHING_FOUND, icons::MAGNIFYING_GLASS) } else { (words.all_there, icons::CHECK) };
            // (A sentence a line: no word is broken where a language has no spaces.)
            let words = tr(words).replace(". ", ".\n").replace('\u{3002}', "\u{3002}\n");
            let mut job = Txt::new(words.trim_end(), 14.0).color(theme::fg_2()).line_height(20.0).job(room.width().min(280.0) - 24.0);
            job.halign = egui::Align::Center;
            let galley = p.layout_job(job);
            let signed = room.height() >= galley.size().y + 60.0;
            let top = room.center().y - galley.size().y / 2.0 + if signed { 22.0 } else { 0.0 };
            if signed {
                widgets::icon(&p, pos2(room.center().x, top - 28.0), icon, 30.0, theme::fg_4());
            }
            p.galley(pos2(room.center().x, top), galley, theme::fg_2());
        }
        if leaves.len() > 1 {
            let y = inside.bottom() - 20.0;
            let c = inside.center().x;
            for (on, icon, name, x) in [(self.leaf > 0, icons::CARET_LEFT, mark("Previous"), c - 74.0), (self.leaf + 1 < leaves.len(), icons::CARET_RIGHT, NEXT, c + 74.0)] {
                let r = Rect::from_center_size(pos2(x, y), vec2(44.0, 40.0));
                if on && !going && IconButton::new(icon, name).size(40.0, 18.0).id_salt(("arrange-leaf", name)).show_at(ui, r).clicked() {
                    self.leaf = if name == NEXT { self.leaf + 1 } else { self.leaf.saturating_sub(1) };
                }
            }
            widgets::text(&p, pos2(c, y), Align2::CENTER_CENTER, &Txt::new(orbiters_i18n::tr!("{n} of {all}", n = self.leaf + 1, all = leaves.len()), 14.0).color(theme::fg_2()));
        }
        // One of the page's on its way: this is where it is let go to take it away.
        let takes = self.moving.as_ref().is_some_and(|m| !m.pulls && b.without(page, &m.key).is_some_and(|new| new != *page));
        let shown = anim::toggle(&ctx, Id::unique("arrange-takes"), takes, Spring::SNAPPY).clamp(0.0, 1.0);
        if shown > 0.01 {
            let over = anim::toggle(&ctx, Id::unique("arrange-over"), matches!(self.moving.as_ref().map(|m| &m.to), Some(To::Away(_))), Spring::SNAPPY).clamp(0.0, 1.0);
            let mut p = p.clone();
            p.multiply_opacity(shown);
            paint::fill_squircle(&p, pane, theme::squircle(20.0), theme::alpha(theme::mix(theme::ink_850(), theme::DANGER, 0.22 * over), 0.94));
            paint::stroke_squircle(&p, pane.shrink(1.5), theme::squircle(20.0), Stroke::new(2.0, theme::alpha(theme::mix(theme::fg_3(), theme::DANGER, over), 0.8)));
            widgets::icon(&p, pane.center() - vec2(0.0, 26.0), icons::MINUS, 38.0, theme::mix(theme::fg_2(), theme::fg(), over));
            let mut job = Txt::new(tr(words.drop), 15.5).weight(weight::SEMIBOLD).line_height(20.0).job(pane.width() - 40.0);
            job.halign = egui::Align::Center;
            let galley = p.layout_job(job);
            p.galley(pos2(pane.center().x, pane.center().y + 6.0), galley, theme::fg());
        }
    }
}

fn panel_id(key: &Key) -> Id {
    Id::unique(("arrange-panel", key))
}

fn asked_id() -> Id {
    Id::unique("arrange-search-asked")
}

fn grip(c: Pos2) -> Rect {
    Rect::from_center_size(c, Vec2::splat(GRIP))
}

/// What can be added in rows, as many as a leaf has room for: which and where, each row from the left.
fn leaves(sizes: &[Vec2], room: Vec2) -> Vec<Vec<(usize, Vec2)>> {
    const GAP: Vec2 = vec2(12.0, 12.0);
    let mut out: Vec<Vec<(usize, Vec2)>> = Vec::new();
    let (mut leaf, mut y, mut i) = (Vec::new(), 0.0, 0);
    while i < sizes.len() {
        let (mut wide, mut high, mut n) = (0.0f32, 0.0f32, 0);
        while let Some(s) = sizes.get(i + n).filter(|s| n == 0 || wide + GAP.x + s.x <= room.x + 0.5) {
            wide += s.x + if n > 0 { GAP.x } else { 0.0 };
            high = high.max(s.y);
            n += 1;
        }
        if y + high > room.y + 0.5 && !leaf.is_empty() {
            out.push(std::mem::take(&mut leaf));
            y = 0.0;
        }
        let mut x = 0.0;
        for (k, s) in sizes.iter().enumerate().skip(i).take(n) {
            leaf.push((k, vec2(x, y)));
            x += s.x + GAP.x;
        }
        y += high + GAP.y;
        i += n;
    }
    if !leaf.is_empty() {
        out.push(leaf);
    }
    out
}

/// A rectangle on its way to where it belongs.
fn settle(ctx: &egui::Context, id: Id, to: Rect, spring: Spring) -> Rect {
    let v = anim::spring(ctx, id, [to.left(), to.top(), to.width(), to.height()], spring);
    Rect::from_min_size(pos2(v[0], v[1]), vec2(v[2].max(1.0), v[3].max(1.0)))
}

/// One of the groups. Whether it was pressed.
fn chip(ui: &mut Ui, r: Rect, name: &str, size: f32, on: bool) -> bool {
    let id = Id::unique(("arrange-group", name));
    let resp = ui.interact(r, id, Sense::click());
    widgets::note_control(ui.ctx(), name, r, true);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, name));
    let hover = anim::toggle(ui.ctx(), id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY).clamp(0.0, 1.0);
    let lit = anim::toggle(ui.ctx(), id.with("on"), on, Spring::SNAPPY).clamp(0.0, 1.0);
    let p = ui.painter();
    p.rect_filled(r, theme::radius(r.height() / 2.0), theme::mix(theme::white(0.06 + 0.06 * hover), theme::fg(), lit));
    widgets::text(p, r.center(), Align2::CENTER_CENTER, &Txt::new(name, size).weight(weight::SEMIBOLD).color(theme::mix(theme::fg_2(), theme::ink_950(), lit)));
    widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand))
}

/// A size as a small picture of the page with the panel in it, and its name. Whether it was pressed.
fn size_card(ui: &mut Ui, r: Rect, id: (&Key, usize), name: &'static str, on: bool, picture: &dyn Fn(&Painter, Rect, Color32, Color32)) -> bool {
    let ctx = ui.ctx().clone();
    let name = tr(name);
    let id = Id::unique(("arrange-size", id));
    let resp = ui.interact(r, id, Sense::click());
    widgets::note_control(&ctx, name, r, true);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, name));
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY).clamp(0.0, 1.0);
    let lit = anim::toggle(&ctx, id.with("on"), on, Spring::SNAPPY).clamp(0.0, 1.0);
    let p = ui.painter().clone();
    paint::fill_squircle(&p, r, theme::squircle(14.0), theme::mix(theme::white(0.05 + 0.05 * hover), theme::alpha(theme::accent(), 0.20), lit));
    if lit > 0.01 {
        paint::stroke_squircle(&p, r.shrink(1.0), theme::squircle(14.0), Stroke::new(2.0, theme::alpha(theme::accent(), lit)));
    }
    let at = Rect::from_center_size(pos2(r.center().x, r.top() + (r.height() - 22.0) / 2.0 + 1.0), vec2((r.width() - 16.0).min(66.0), (r.height() - 38.0).min(44.0)));
    picture(&p, at, theme::mix(theme::fg_2(), theme::accent(), lit), theme::white(0.13));
    // A long language's word in a narrow card: smaller before it is cut.
    let mut size = 13.0;
    let ink = theme::mix(theme::fg_2(), theme::fg(), lit.max(hover));
    while size > 10.0 && widgets::text_size(ui, &Txt::new(name, size).weight(weight::SEMIBOLD)).x > r.width() - 8.0 {
        size -= 0.5;
    }
    widgets::text_truncated(&p, pos2(r.center().x, r.bottom() - 13.0), Align2::CENTER_CENTER, &Txt::new(name, size).weight(weight::SEMIBOLD).color(ink), r.width() - 6.0);
    widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand))
}

pub const ARRANGE: &str = mark("Arrange");
const DONE: &str = mark("Done");
const UNDO: &str = mark("Undo");
const LOOK: &str = mark("Customize");
const NEXT: &str = mark("Next");
const HOW: &str = mark("Hold a panel and drag it to its place. Press it to change its size, move it or take it away.");
const PRESS_WHERE: &str = mark("Press the place it goes to.");
const DRAG_OR_MOVE: &str = mark("Drag it, or press Move and then its place");
const MOVE: &str = mark("Move");
const TAKE_AWAY: &str = mark("Take away");
const PUT_BACK: &str = mark("Put back as it was");
const NOTHING_FOUND: &str = mark("Nothing by that name");
/// The grips' names, for the tests alone.
const TAKE_AWAY_CORNER: &str = "arrange-corner-away"; // i18n: not shown (a test's name of a control)
const PULL_CORNER: &str = "arrange-corner-pull"; // i18n: not shown (a test's name of a control)

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};
    use orbiters_core::widget_grid as grid;

    /// (which, how wide, on the page): a page of four columns, in the order it has.
    type Panel = (&'static str, usize, bool);
    const FULL: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1024.0, 576.0));

    struct Four;

    impl Four {
        fn changed(&self, page: &[Panel], key: &Key, change: impl Fn(&mut Panel)) -> Vec<Panel> {
            let mut out = page.to_vec();
            out.iter_mut().filter(|p| p.0 == key.0).for_each(change);
            out
        }
    }

    impl Board for Four {
        type Page = Vec<Panel>;

        fn usual(&self) -> Vec<Panel> {
            vec![("a", 4, true), ("b", 2, true), ("c", 2, true), ("d", 4, true), ("e", 2, true), ("f", 1, false)]
        }

        fn lay(&self, page: &Vec<Panel>, map: Rect) -> Vec<(Key, Rect)> {
            let shown: Vec<&Panel> = page.iter().filter(|p| p.2).collect();
            let cells: Vec<grid::Cells> = shown.iter().map(|p| (p.1 as u8, 1)).collect();
            let one = vec2(map.width() / 4.0, 56.0);
            shown.iter().zip(grid::pack(&cells, 4)).map(|(p, at)| {
                let [x, y, w, h] = at.cells();
                ((p.0, String::new()), Rect::from_min_size(map.min + vec2(x, y) * one, vec2(w, h) * one).shrink(4.0))
            }).collect()
        }

        fn put(&self, page: &Vec<Panel>, now: Option<&Vec<Panel>>, key: &Key, map: Rect, hand: super::Hand) -> (Option<(Vec<Panel>, f32)>, f32) {
            let far = |page: &Vec<Panel>| of(key, &self.lay(page, map)).map_or(f32::MAX, |r| (r.center() - hand.middle).length());
            let mut rest = page.clone();
            let from = rest.iter().position(|p| p.0 == key.0).unwrap();
            let one = rest.remove(from);
            let all = (0..=rest.len()).map(|n| {
                let mut new = rest.clone();
                new.insert(n, (one.0, one.1, true));
                (far(&new), new)
            });
            let best = all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|b| (b.1, b.0));
            (best, now.map_or(f32::MAX, far))
        }

        fn step(&self, page: &Vec<Panel>, key: &Key, on: bool) -> Option<Vec<Panel>> {
            let i = page.iter().position(|p| p.0 == key.0)?;
            let to = if on { i + 1 } else { i.checked_sub(1)? };
            let mut new = page.clone();
            (to < page.len()).then(|| new.swap(i, to))?;
            Some(new)
        }

        fn with(&self, page: &Vec<Panel>, key: &Key) -> Vec<Panel> {
            self.changed(page, key, |p| p.2 = true)
        }

        fn without(&self, page: &Vec<Panel>, key: &Key) -> Option<Vec<Panel>> {
            (key.0 != "a").then(|| self.changed(page, key, |p| p.2 = false))
        }

        fn sizes(&self, _: &Key) -> Vec<&'static str> {
            vec!["one", "two", "four"]
        }

        fn size(&self, page: &Vec<Panel>, key: &Key) -> usize {
            page.iter().find(|p| p.0 == key.0).map_or(0, |p| p.1 / 2)
        }

        fn sized(&self, page: &Vec<Panel>, key: &Key, size: usize) -> Vec<Panel> {
            self.changed(page, key, |p| p.1 = [1, 2, 4][size])
        }

        fn size_picture(&self, _: &Painter, _: Rect, _: &Key, _: usize, _: Color32, _: Color32) {}

        fn pulled(&self, page: &Vec<Panel>, key: &Key, map: Rect, corner: Pos2) -> Option<usize> {
            let r = of(key, &self.lay(page, map))?;
            let cells = (corner.x - r.left()) / (map.width() / 4.0);
            (0..3).min_by(|a, b| ([1.0, 2.0, 4.0][*a] - cells).abs().total_cmp(&([1.0, 2.0, 4.0][*b] - cells).abs()))
        }

        fn face(&self, key: &Key) -> Face {
            Face { name: key.0.into(), icon: icons::HOUSE, color: Color32::RED, away: "" }
        }

        fn draw(&self, _: &mut Ui, _: &Vec<Panel>, _: &Key, _: Rect, _: f32) {}

        fn carried(&self, _: &Vec<Panel>, _: &Key) -> Vec2 {
            vec2(150.0, 60.0)
        }

        fn words(&self) -> Words {
            Words { add: "Add", how: "how", drop: "drop", all_there: "all" }
        }

        fn offers(&self, page: &Vec<Panel>, _: usize, _: &str) -> Vec<(Key, String)> {
            page.iter().filter(|p| !p.2).map(|p| ((p.0, String::new()), format!("add {}", p.0))).collect()
        }

        fn offer_size(&self, _: &Key, wide: f32) -> Vec2 {
            vec2(wide, 50.0)
        }

        fn draw_offer(&self, _: &mut Ui, _: &Key, _: &str, _: Rect, _: f32) {}
    }

    /// The page with a hand over it.
    struct Hand {
        ctx: egui::Context,
        map: Arrange<Vec<Panel>>,
        page: Vec<Panel>,
        t: f64,
        done: bool,
        changes: usize,
    }

    impl Hand {
        fn new() -> Self {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            widgets::watch_controls();
            let mut hand = Self { ctx, map: Arrange::default(), page: Four.usual(), t: 0.0, done: false, changes: 0 };
            hand.wait(2);
            hand
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.t += 1.0 / 60.0;
            let input = RawInput { screen_rect: Some(FULL), time: Some(self.t), events, ..Default::default() };
            let (map, page) = (&mut self.map, &self.page);
            let mut did = None;
            let mut out = self.ctx.run_ui(input, |ui| {
                if let Some(new) = map.show(ui, FULL, Some("Arrange"), page, &Four) {
                    did = Some(new);
                }
            });
            out.textures_delta.clear();
            match did {
                Some(Did::Changed(new)) => {
                    assert_ne!(new, self.page, "a change that is none");
                    (self.page, self.changes) = (new, self.changes + 1);
                }
                Some(Did::Done) => self.done = true,
                Some(Did::Look) | None => {}
            }
        }

        fn to(&mut self, p: Pos2) {
            self.frame(vec![Event::PointerMoved(p)]);
        }

        fn button(&mut self, p: Pos2, pressed: bool) {
            self.frame(vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }

        fn click(&mut self, p: Pos2) {
            self.to(p);
            self.button(p, true);
            self.frame(vec![]);
            self.button(p, false);
            self.wait(2);
        }

        /// Held at `from` and brought to `to`, not let go.
        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.to(from);
            self.button(from, true);
            for i in 1..=4 {
                self.to(from + (to - from) * (i as f32 / 4.0));
            }
        }

        fn key(&mut self, key: Press, modifiers: Modifiers) {
            self.frame(vec![Event::ModifiersChanged(modifiers)]);
            for pressed in [true, false] {
                self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
            }
            self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        }

        fn wait(&mut self, frames: usize) {
            (0..frames).for_each(|_| self.frame(vec![]));
        }

        fn rect(&self, id: &'static str) -> Rect {
            of(&(id, String::new()), &Four.lay(&self.page, map())).unwrap()
        }

        fn block(&self, id: &'static str) -> Pos2 {
            self.rect(id).center()
        }

        /// A button or a card by its words.
        fn control(&self, words: &str) -> Pos2 {
            widgets::control(&self.ctx, words).unwrap_or_else(|| panic!("no {words}")).0.center()
        }

        fn order(&self) -> String {
            self.page.iter().filter(|p| p.2).map(|p| p.0).collect()
        }

        fn chosen(&self) -> Option<&'static str> {
            self.map.chosen.as_ref().map(|k| k.0)
        }
    }

    /// As `show` has it for [`FULL`].
    fn map() -> Rect {
        panes(Rect::from_min_max(pos2(20.0, 52.0), pos2(1004.0, 576.0))).0
    }

    fn beside_the_page() -> Rect {
        panes(Rect::from_min_max(pos2(20.0, 52.0), pos2(1004.0, 576.0))).2
    }

    #[test]
    fn a_panel_is_dragged_to_its_place_and_a_quick_hand_puts_it_where_it_lets_go() {
        for frames in [0, 20] {
            let mut h = Hand::new();
            let to = h.block("a");
            h.drag(h.block("d"), to);
            h.wait(frames);
            assert_eq!(h.changes, 0, "nothing is kept before it is let go");
            h.button(to, false);
            assert_eq!((h.order().as_str(), h.changes), ("dabce", 1), "after {frames}");
        }
    }

    /// A hand that shakes while it presses chooses the panel and moves nothing; one that shakes over the border of two places keeps the first.
    #[test]
    fn a_trembling_hand_moves_nothing() {
        let mut h = Hand::new();
        let at = h.block("b");
        h.to(at);
        h.button(at, true);
        for i in 0..40 {
            h.to(at + vec2(if i % 2 == 0 { 9.0 } else { -9.0 }, (i % 3) as f32 * 3.0));
        }
        h.button(at, false);
        h.wait(3);
        assert_eq!((h.changes, h.chosen()), (0, Some("b")));
        let line = h.block("b") + (h.block("a") - h.block("b")) * 0.5;
        h.drag(h.block("e"), line);
        h.wait(12);
        let place = |h: &Hand| h.map.moving.as_ref().map(|m| m.to.clone()).unwrap();
        let was = place(&h);
        for i in 0..60 {
            h.to(line + vec2(0.0, if i % 2 == 0 { 4.0 } else { -4.0 }));
            assert_eq!(place(&h), was, "{i}");
        }
    }

    #[test]
    fn a_panel_goes_by_two_presses_too_and_escape_lets_it_be() {
        let mut h = Hand::new();
        h.click(h.block("d"));
        h.click(h.control(tr(MOVE)));
        assert!(h.map.moving.is_some());
        h.key(Press::Escape, Modifiers::NONE);
        assert!(h.map.moving.is_none() && !h.done && h.changes == 0);
        h.click(h.control(tr(MOVE)));
        // (The laser is over the map only as it presses.)
        h.click(h.block("a"));
        assert_eq!((h.order().as_str(), h.map.moving.is_none()), ("dabce", true));
        h.key(Press::Escape, Modifiers::NONE);
        assert!(!h.done && h.chosen().is_none(), "what is chosen first");
        h.key(Press::Escape, Modifiers::NONE);
        assert!(h.done);
        // Done with one chosen, and arranging again: nothing is chosen, and the way back to how it was shows.
        h.click(h.block("d"));
        h.click(h.control("Done"));
        h.wait(2);
        assert!(h.chosen().is_none());
        h.click(h.block("d"));
        h.click(h.control("Choose none"));
        h.wait(2);
        assert!(h.chosen().is_none());
        h.click(h.control(tr(PUT_BACK)));
        assert_eq!(h.page, Four.usual());
    }

    #[test]
    fn sizes_taking_away_adding_and_every_way_back() {
        let mut h = Hand::new();
        h.click(h.block("b"));
        h.click(h.control("four"));
        assert_eq!(h.page[1], ("b", 4, true));
        h.click(h.control(tr(TAKE_AWAY)));
        assert_eq!(h.order(), "acde");
        h.click(h.control("Undo"));
        assert_eq!((h.order().as_str(), h.page[1]), ("abcde", ("b", 4, true)), "Undo brings back what was taken away, as it was");
        h.click(h.control("Undo"));
        assert_eq!(h.page, Four.usual());
        assert!(!h.map.can_undo());
        // Dropped beside the page it is off it; one that stays is not.
        let shelf = beside_the_page().center();
        for (id, order) in [("a", "abcde"), ("c", "abde")] {
            h.drag(h.block(id), shelf);
            h.wait(12);
            h.button(shelf, false);
            h.wait(2);
            assert_eq!(h.order(), order);
        }
        // From there by a press, and by dragging it to its place.
        h.click(h.control("add c"));
        assert_eq!((h.order().as_str(), h.chosen()), ("abcde", Some("c")));
        let to = h.block("a");
        h.drag(h.control("add f"), to);
        h.wait(12);
        h.button(to, false);
        assert!(h.page.iter().any(|p| p.0 == "f" && p.2), "{:?}", h.page);
        // Back as it comes is a change like any other.
        let mine = h.page.clone();
        h.click(pos2(map().right() - 4.0, map().bottom() - 2.0));
        h.click(h.control(tr(PUT_BACK)));
        assert_eq!(h.page, Four.usual());
        h.click(h.control("Undo"));
        assert_eq!(h.page, mine);
        h.click(h.control("Done"));
        assert!(h.done);
    }

    /// The grips of the chosen one are as large to a laser as a button, and do what they look like.
    #[test]
    fn the_grips_are_large_and_take_away_and_pull() {
        let mut h = Hand::new();
        h.click(h.block("b"));
        for name in [TAKE_AWAY_CORNER, PULL_CORNER] {
            let r = widgets::control(&h.ctx, name).unwrap_or_else(|| panic!("no {name}")).0;
            assert!(r.width() >= 44.0 && r.height() >= 44.0, "{name}");
        }
        let corner = h.rect("b").max;
        let to = corner + vec2(map().width() / 2.0, 0.0);
        // (Taken by the very edge of what a laser finds.)
        h.drag(corner + vec2(12.0, 12.0), to);
        h.wait(12);
        h.button(to, false);
        assert_eq!(h.page[1], ("b", 4, true));
        h.wait(40);
        h.click(h.rect("b").min + vec2(-14.0, 6.0));
        assert_eq!(h.order(), "acde");
        // One that stays has no such grip: a press there chooses it.
        h.click(h.block("a"));
        h.click(h.rect("a").min + vec2(6.0, 6.0));
        assert_eq!((h.order().as_str(), h.chosen()), ("acde", Some("a")));
    }

    #[test]
    fn the_keys_move_the_chosen_one_change_its_size_and_take_it_away() {
        let mut h = Hand::new();
        h.click(h.block("d"));
        h.key(Press::ArrowUp, Modifiers::NONE);
        assert_eq!(h.order(), "abdce");
        h.key(Press::ArrowUp, Modifiers::NONE);
        assert_eq!(h.order(), "adbce", "the keys are still its own");
        h.key(Press::ArrowLeft, Modifiers::SHIFT);
        assert_eq!(h.page[1], ("d", 2, true));
        h.key(Press::Delete, Modifiers::NONE);
        assert_eq!(h.order(), "abce");
        h.key(Press::Z, Modifiers::COMMAND);
        assert_eq!(h.order(), "adbce");
    }

    /// What is carried never covers the place it will have, wherever the hand is and however large that place is.
    #[test]
    fn what_is_carried_leaves_its_place_in_sight() {
        let room = FULL.shrink(6.0);
        for (card, slot) in [(vec2(200.0, 110.0), vec2(392.0, 118.0)), (vec2(190.0, 58.0), vec2(620.0, 60.0)), (vec2(68.0, 51.0), vec2(74.0, 55.0)), (vec2(200.0, 60.0), vec2(150.0, 380.0))] {
            for sx in 0..5 {
                for sy in 0..5 {
                    let slot = Rect::from_min_size(map().min + (map().size() - slot).max(Vec2::ZERO) * vec2(sx as f32, sy as f32) / 4.0, slot);
                    for i in 0..400 {
                        let hand = pos2(6.0 + (i % 20) as f32 * 53.0, 6.0 + (i / 20) as f32 * 29.0);
                        let r = beside(card, hand, Some(slot), room);
                        assert!(room.expand(0.1).contains_rect(r), "{hand:?} {r:?}");
                        let over = r.intersect(slot);
                        assert!(over.width() <= 0.1 || over.height() <= 0.1, "{hand:?}: {r:?} over {slot:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn what_can_be_added_is_all_on_some_leaf_and_nothing_lies_on_another() {
        let sizes: Vec<Vec2> = (0..23).map(|i| [vec2(92.0, 72.0), vec2(216.0, 129.0), vec2(300.0, 90.0), vec2(141.0, 72.0)][i * 7 % 4]).collect();
        let room = vec2(302.0, 300.0);
        let leaves = leaves(&sizes, room);
        assert_eq!(leaves.iter().flatten().map(|l| l.0).collect::<Vec<_>>(), (0..23).collect::<Vec<_>>());
        for leaf in &leaves {
            for (n, (i, at)) in leaf.iter().enumerate() {
                let r = Rect::from_min_size(at.to_pos2(), sizes[*i]);
                assert!(r.right() <= room.x + 0.5 && r.bottom() <= room.y + 0.5, "{r:?}");
                assert!(leaf[..n].iter().all(|(j, b)| !Rect::from_min_size(b.to_pos2(), sizes[*j]).intersects(r.shrink(0.5))));
            }
        }
    }
}
