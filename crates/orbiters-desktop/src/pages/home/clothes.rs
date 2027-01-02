//! "Customize": all of the avatar and of the animation that plays that a person can change, in one small window beside the character,
//! under whose feet its button is. First what of the animation can be theirs ([`super::own`]), where there is something; then (batch
//! 1260) the avatar's parts, each to switch off and on again, so that one takes off a jacket or an accessory, or puts on what is off in
//! the game or starts off (`orbiters_character::starts_off`): those come below, and are read when they are switched on. What the pointer
//! is over in the list is lit on the avatar. Below those it wears are its own menu and what of it swings ([`super::own_menu`], batch 1329)
//! and its shapes ([`super::shapes`], batch 1317). One search finds all of them. What is switched is kept for each avatar on this computer (`crate::home_character`), and
//! changes nothing of the avatar itself.

use super::super::Cx;
use super::own::{self, Kind};
use super::shapes::Found;
use crate::home_character::sliders::Shown;
use crate::home_character::view::Lane;
use crate::home_character::{Host, Part};
use egui::{pos2, vec2, Align2, CursorIcon, Id, Key, Modifiers, Order, Rect, Sense, Ui};
use orbiters_character::parts::Is;
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Size, Variant};
use orbiters_ui::icons;

const PAD: f32 = 20.0;
const HEAD: f32 = 44.0;
const WIDE: f32 = 316.0;
const ROW_H: f32 = 40.0;
const ROW_GAP: f32 = 4.0;
/// The search field and what is under it.
const FIND: f32 = 48.0;
const FOOT: f32 = 46.0;
/// A small heading over a group of them.
const GROUP: f32 = 34.0;

pub const TITLE: &str = mark("What your avatar wears here");
pub const BUTTON: &str = mark("Customize");
pub const SAYS: &str = mark("Show or hide parts of your avatar");
pub const SAYS_BOTH: &str = mark("Show or hide parts of your avatar, and change this animation");
const ALL: &str = mark("Undo my changes");
/// (Off in the game, or off until it is put on here: true of both, whatever is on now.)
const OFF: &str = mark("More parts");
const UNREADABLE: &str = mark("Could not be read");
const SEARCH: &str = mark("Search parts, switches and shapes");
const NOT_FOUND: &str = mark("Nothing of your avatar has that name.");
const READING: &str = mark("Looking in your Unity project too…");
const PARTS: &str = mark("Parts");
/// What was switched takes this long to say that it is on its way.
const FOLLOWS: std::time::Duration = std::time::Duration::from_millis(400);
const UNNAMED: &str = mark("A part without a name");

/// The panel, in one window.
#[derive(Default)]
pub struct State {
    open: bool,
    closing: bool,
    pub own: own::State,
    pub shapes: super::shapes::State,
    pub logic: super::own_menu::State,
    pub find: String,
    /// Something was looked for since it was opened: what was read for that stays until it is closed.
    searched: bool,
    /// It was just opened: one types what one looks for, and presses nothing for it.
    types: bool,
    /// How far down its list is to be (the screenshot review).
    to: Option<f32>,
    /// How tall what is in it was.
    tall: f32,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.open
    }
    /// Its groups are open or folded up as they were left: what one sets every day is not opened every day.
    pub fn open(&mut self) {
        (self.open, self.closing, self.tall) = (true, false, 0.0);
        let shapes = std::mem::take(&mut self.shapes).open;
        self.shapes.open = shapes;
        (self.find, self.searched, self.types) = (String::new(), false, true);
    }
    pub fn close(&mut self, host: &mut Host) {
        if std::mem::take(&mut self.open) {
            self.closing = true;
            host.point_at(None);
            host.let_go_of_shape();
            host.let_go_of_menu();
            self.own.settle(host);
        }
    }
    pub fn goes_to(&mut self, down: f32) {
        self.to = Some(down);
    }
    /// The same where nothing of it is drawn any more.
    pub fn leave(&mut self, host: &mut Host) {
        self.close(host);
        host.leave_shapes();
        host.leave_menu();
    }
    fn gone(&mut self, host: &mut Host) {
        self.closing = false;
        self.own.show(None, host);
        host.leave_shapes();
        host.leave_menu();
    }
}

/// There is something to take off this avatar, or to set.
pub fn offers(host: &Host) -> bool {
    let parts = host.parts();
    parts.len() > 1 || parts.iter().any(|p| !p.worn) || has_shapes(host) || (!host.is_blank() && !host.swings().is_empty())
}

/// Its shapes can be set here: it is of a project of this computer, or that is said.
fn has_shapes(host: &Host) -> bool {
    host.source().is_some() || !matches!(host.shapes(), Shown::Closed)
}

/// What the button does, in full, where the animation that plays has `kind` to change.
pub fn says(host: &Host, kind: Option<Kind>) -> &'static str {
    match kind {
        None => tr(SAYS),
        Some(_) if offers(host) => tr(SAYS_BOTH),
        Some(kind) => kind.says(),
    }
}

/// A small heading over a group.
pub(super) fn heading(ui: &mut Ui, words: &str) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), GROUP), Sense::hover());
    let words = Txt::new(words, 12.5).weight(weight::MEDIUM).color(theme::fg_3());
    widgets::text_truncated(ui.painter(), pos2(line.left() + 2.0, line.bottom() - 14.0), Align2::LEFT_CENTER, &words, line.width() - 4.0);
}

/// The open panel, over the content beside the character. `kind`: what of the animation that plays can be changed; `anchor`: its button.
#[allow(clippy::too_many_arguments)]
pub fn panel(ui: &Ui, cx: &Cx, host: &mut Host, state: &mut State, page: Rect, lane: Lane, kind: Option<Kind>, anchor: Option<Rect>) {
    let ctx = ui.ctx().clone();
    state.own.take(&ctx, host);
    let Some(anchor) = anchor else {
        // Nothing to change any more, or another animation has nothing.
        state.close(host);
        state.gone(host);
        return;
    };
    if !state.open && !state.closing {
        return;
    }
    let on = state.open;
    if on {
        state.own.show(kind, host);
    }
    let area = Rect::from_min_max(pos2(lane.right, page.top() + cx.top), page.max);
    // (Each stays in its group, wherever its switch is: a row that is pressed does not run away.)
    let of = |worn: bool| host.parts().iter().filter(move |p| p.worn == worn).map(|p| (p.clone(), host.is_on(p)));
    let shapes = offers(host);
    let parts: Vec<(Part, bool)> = if shapes { of(true).chain(of(false)).collect() } else { vec![] };
    let others = parts.iter().position(|p| !p.0.worn);
    let find = state.find.trim().to_lowercase();
    state.searched |= !find.is_empty();
    if on && shapes {
        host.look_at_shapes(&ctx, cx.snap, state.shapes.open || state.searched);
        host.look_at_menu(&ctx, cx.snap, state.logic.menu || state.searched);
    }
    let (swings, head) = (!host.swings().is_empty(), if shapes { HEAD + FIND } else { HEAD });
    let foot = if shapes && host.is_changed() { FOOT } else { 0.0 };
    let all = parts.len() as f32 * (ROW_H + ROW_GAP) + if others.is_some() { GROUP } else { 0.0 } + if shapes { 8.0 + 3.0 * (ROW_H + ROW_GAP) } else { 0.0 };
    let most = area.height() - 24.0 - 2.0 * PAD - head - foot;
    // (What it is in all is known once it was drawn.)
    let list = (if state.tall > 0.0 { state.tall } else { all + if kind.is_some() { 150.0 } else { 0.0 } }).min(most);
    let size = vec2((WIDE + 2.0 * PAD).min(area.width() - 16.0), 2.0 * PAD + head + list + foot);
    let base = Rect::from_min_size(pos2(area.left() + 6.0, (area.bottom() - 12.0 - size.y).max(area.top() + 8.0).round()), size);
    let id = Id::unique("home-clothes");
    let pop = orbiters_ui::popup::popover(&ctx, id, anchor, base, on);
    if !on && (pop.gone || pop.opacity < 0.02) {
        state.gone(host);
        return;
    }
    let (mut close, mut switch, mut everything, mut over) = (false, None, false, None);
    let shown = orbiters_ui::front::area(&ctx, id.with("panel"), Order::Foreground, on).fixed_pos(pop.rect.min).show(&ctx, |ui| {
        ui.set_min_size(pop.rect.size());
        ui.multiply_opacity(pop.opacity);
        ui.interact(pop.rect, id.with("ground"), Sense::click());
        // The same surface as every other window's.
        orbiters_ui::paint::shadow(ui.painter(), pop.rect, 22.0, vec2(0.0, 14.0), 34.0, -8.0, theme::black(0.45 * pop.opacity));
        let pane = orbiters_ui::glass::pane_over(ui.painter(), id.with("glass"), pop.rect, 22.0, theme::surface_strong());
        pane.outline(ui.painter(), pop.rect, theme::squircle(22.0));
        let _words = theme::wear(&pane.tokens());
        let inner = pop.rect.shrink(PAD);
        // (One group is named over the window, two over each.)
        let both = kind.is_some() && shapes;
        let named = if both { tr(BUTTON) } else { kind.map_or(tr(TITLE), Kind::title) };
        let title = Txt::new(named, 17.0).weight(weight::SEMIBOLD).tracking(-0.01);
        widgets::text_truncated(ui.painter(), pos2(inner.left() + 2.0, inner.top() + 12.0), Align2::LEFT_CENTER, &title, inner.width() - 44.0);
        let corner = Rect::from_center_size(pos2(inner.right() - 13.0, inner.top() + 12.0), vec2(30.0, 30.0));
        close = widgets::activated(&IconButton::new(icons::X, mark("Close")).size(30.0, 13.0).id_salt("home-clothes-close").show_at(ui, corner));
        // (The avatar is read again with what was switched: it stands there as it was until then.)
        match host.follows() {
            Some(t) if t <= FOLLOWS => ctx.request_repaint_after(FOLLOWS - t),
            Some(_) => orbiters_ui::feedback::spinner(ui.painter(), pos2(corner.left() - 14.0, corner.center().y), 7.0, 2.0, theme::fg_3()),
            None => {}
        }
        if shapes {
            let line = Rect::from_min_size(pos2(inner.left(), inner.top() + HEAD - 6.0), vec2(inner.width(), 40.0));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(line).id_salt("home-clothes-find"));
            let field = widgets::search_field_clearable(&mut ui, "home-clothes-search", &mut state.find, tr(SEARCH), line.width());
            if field.changed() {
                state.to = Some(0.0);
            }
            if std::mem::take(&mut state.types) && on {
                field.request_focus();
            }
        }
        let rows = Rect::from_min_max(pos2(inner.left(), inner.top() + head), pos2(inner.right(), inner.bottom() - foot));
        let mut rows_ui = ui.new_child(egui::UiBuilder::new().max_rect(rows).id_salt("home-clothes-rows"));
        let mut list = egui::ScrollArea::vertical().id_salt("home-clothes-rows").auto_shrink([false, false]).max_height(rows.height());
        if let Some(down) = state.to.take() {
            list = list.vertical_scroll_offset(down.min(state.tall - rows.height()).max(0.0));
        }
        let drawn = list.show(&mut rows_ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            if !find.is_empty() {
                let hits: Vec<usize> = (0..parts.len()).filter(|i| parts[*i].0.name.to_lowercase().contains(&find)).collect();
                if !hits.is_empty() {
                    heading(ui, tr(PARTS));
                }
                for (k, i) in hits.iter().enumerate() {
                    if k > 0 {
                        ui.add_space(ROW_GAP);
                    }
                    let (hovered, pressed) = row(ui, id.with(*i), *i, &parts[*i].0, parts[*i].1);
                    over = hovered.then_some(*i).or(over);
                    switch = pressed.then_some(*i).or(switch);
                }
                let found = [
                    if hits.is_empty() { Found::None } else { Found::Some },
                    state.logic.found(ui, host, &find),
                    state.logic.found_moves(ui, host, &find),
                    state.shapes.found(ui, host, &find, |ui| heading(ui, tr(super::shapes::TITLE))),
                ];
                if found.contains(&Found::Reading) {
                    ui.add_space(8.0);
                    super::shapes::reading(ui, tr(READING));
                } else if found.iter().all(|f| *f == Found::None) {
                    ui.add_space(8.0);
                    super::shapes::says(ui, tr(NOT_FOUND));
                }
                return;
            }
            if both {
                heading(ui, kind.map_or("", Kind::title));
            }
            state.own.rows(ui, host, most, on);
            if both {
                ui.add_space(8.0);
                heading(ui, tr(TITLE));
            }
            for (i, (part, is_on)) in parts.iter().enumerate() {
                if others == Some(i) {
                    // (Before the parts that are off: an avatar can have dozens of those.)
                    ui.add_space(4.0);
                    groups(ui, host, state, swings);
                    heading(ui, tr(OFF));
                }
                let (hovered, pressed) = row(ui, id.with(i), i, part, *is_on);
                if hovered {
                    over = Some(i);
                }
                if pressed {
                    switch = Some(i);
                }
                if i + 1 < parts.len() {
                    ui.add_space(ROW_GAP);
                }
            }
            if shapes && others.is_none() {
                ui.add_space(8.0);
                groups(ui, host, state, swings);
            }
        });
        let tall = drawn.content_size.y.ceil();
        if tall != state.tall {
            state.tall = tall;
            ctx.request_repaint();
        }
        if foot > 0.0 {
            let line = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 32.0), inner.max);
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(line).id_salt("home-clothes-foot"));
            everything = widgets::activated(&Button::new(tr(ALL)).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Ghost).size(Size::Sm).id_salt("home-clothes-all").show(&mut ui));
        }
    });
    if on {
        host.point_at(over.map(|i: usize| &parts[i].0));
        if let Some(i) = switch {
            host.switch(Some(&parts[i].0), !parts[i].1);
            ctx.request_repaint();
        }
        if everything {
            host.switch(None, true);
            ctx.request_repaint();
        }
        state.own.follow(&ctx, host);
        close |= ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        close |= !state.own.draws() && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !shown.response.rect.contains(p) && !anchor.contains(p)));
    }
    if close {
        state.close(host);
        ctx.request_repaint();
    }
}

/// What of it one can set beside its parts: each group opens.
fn groups(ui: &mut Ui, host: &mut Host, state: &mut State, swings: bool) {
    state.logic.menu(ui, host);
    ui.add_space(if state.logic.menu { 8.0 } else { ROW_GAP });
    if swings {
        state.logic.moves(ui, host);
        ui.add_space(if state.logic.moves { 8.0 } else { ROW_GAP });
    }
    state.shapes.show(ui, host);
}

/// One part: its name and its switch. Whether the pointer or the focus is on it, and whether it was pressed.
fn row(ui: &mut Ui, id: Id, at: usize, part: &Part, on: bool) -> (bool, bool) {
    let name = match part.name.trim() {
        "" => tr(UNNAMED),
        name => name,
    };
    if part.is != Is::Unreadable {
        return switch_at(ui, id, ("home-clothes", at), name, None, on);
    }
    // (Nothing to switch: a line that says so, as calm as the others.)
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        widgets::frame(ui.painter(), rect, 12.0, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.10));
        let why = Txt::new(tr(UNREADABLE), 12.5).color(theme::fg_3());
        let wide = widgets::text_truncated(ui.painter(), pos2(rect.right() - 14.0, rect.center().y), Align2::RIGHT_CENTER, &why, rect.width() * 0.55).width();
        let words = Txt::new(name, 13.5).weight(weight::MEDIUM).color(theme::fg_3());
        widgets::text_truncated(ui.painter(), pos2(rect.left() + 16.0, rect.center().y), Align2::LEFT_CENTER, &words, rect.width() - 16.0 - 14.0 - 12.0 - wide);
    }
    (false, false)
}

/// A name and its switch in the same look; whether it was pressed.
pub(super) fn switch_row(ui: &mut Ui, salt: (&'static str, usize), name: &str, beside: Option<&str>, on: bool) -> bool {
    let id = ui.id().with(salt);
    switch_at(ui, id, salt, name, beside, on).1
}

/// The whole row presses the switch. `beside`: a word after the name.
fn switch_at(ui: &mut Ui, id: Id, salt: (&'static str, usize), name: &str, beside: Option<&str>, on: bool) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return (false, false);
    }
    let ctx = ui.ctx().clone();
    widgets::note_control(&ctx, name, rect, true);
    let lit = resp.hovered() || resp.has_focus() || resp.contains_pointer();
    let hover = anim::toggle(&ctx, id.with("hover"), lit, Spring::SNAPPY).clamp(0.0, 1.0);
    let there = anim::toggle(&ctx, id.with("on"), on, Spring::SNAPPY).clamp(0.0, 1.0);
    widgets::frame(ui.painter(), rect, 12.0, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.30 + 0.5 * hover));
    let switch = Rect::from_center_size(pos2(rect.right() - 12.0 - 24.0, rect.center().y), vec2(48.0, 28.0));
    let mut is_on = on;
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(switch).id_salt((salt, "switch")));
    let by_switch = widgets::toggle(&mut inside, salt, &mut is_on);
    let words = Txt::new(name, 13.5).weight(weight::MEDIUM).color(theme::mix(theme::fg_3(), theme::fg(), there));
    let (left, room) = (rect.left() + 16.0, switch.left() - 12.0 - rect.left() - 16.0);
    let end = widgets::text_truncated(ui.painter(), pos2(left, rect.center().y), Align2::LEFT_CENTER, &words, room * if beside.is_some() { 0.62 } else { 1.0 }).right();
    if let Some(beside) = beside {
        let beside = Txt::new(beside, 12.0).color(theme::fg_3());
        widgets::text_truncated(ui.painter(), pos2(end + 8.0, rect.center().y), Align2::LEFT_CENTER, &beside, left + room - end - 8.0);
    }
    let pressed = widgets::activated(&resp) || by_switch;
    resp.on_hover_cursor(CursorIcon::PointingHand);
    (lit, pressed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_stay_as_they_were_left_and_the_search_starts_empty() {
        let mut s = State::default();
        s.open();
        (s.shapes.open, s.logic.menu, s.find, s.types) = (true, true, "jacket".into(), false);
        s.open();
        assert!(s.shapes.open && s.logic.menu && !s.logic.moves, "what one sets every day is not opened every day");
        assert!(s.find.is_empty() && s.types, "one types at once");
    }
}
