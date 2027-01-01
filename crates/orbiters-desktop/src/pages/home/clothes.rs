//! "Customize": all of the avatar and of the animation that plays that a person can change, in one small window beside the character,
//! under whose feet its button is. First what of the animation can be theirs ([`super::own`]), where there is something; then (batch
//! 1260) the avatar's parts, each to switch off and on again, so that one takes off a jacket or an accessory, or puts on what is off in
//! the game or starts off (`orbiters_character::starts_off`): those come below, and are read when they are switched on. What the pointer
//! is over in the list is lit on the avatar. Below those it wears its shapes ([`super::shapes`], batch 1317). What is switched is kept for each avatar on this computer (`crate::home_character`), and
//! changes nothing of the avatar itself.

use super::super::Cx;
use super::own::{self, Kind};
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
const UNNAMED: &str = mark("A part without a name");

/// The panel, in one window.
#[derive(Default)]
pub struct State {
    open: bool,
    closing: bool,
    pub own: own::State,
    pub shapes: super::shapes::State,
    /// How far down its list is to be (the screenshot review).
    to: Option<f32>,
    /// How tall what is in it was.
    tall: f32,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn open(&mut self) {
        (self.open, self.closing, self.tall, self.shapes) = (true, false, 0.0, Default::default());
    }
    pub fn close(&mut self, host: &mut Host) {
        if std::mem::take(&mut self.open) {
            self.closing = true;
            host.point_at(None);
            host.let_go_of_shape();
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
    }
    fn gone(&mut self, host: &mut Host) {
        self.closing = false;
        self.own.show(None, host);
        host.leave_shapes();
    }
}

/// There is something to take off this avatar.
pub fn offers(host: &Host) -> bool {
    let parts = host.parts();
    parts.len() > 1 || parts.iter().any(|p| !p.worn) || has_shapes(host)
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
fn heading(ui: &mut Ui, words: &str) {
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
    let parts: Vec<(Part, bool)> = if offers(host) { of(true).chain(of(false)).collect() } else { vec![] };
    let others = parts.iter().position(|p| !p.0.worn);
    let shapes = !parts.is_empty();
    if on && shapes {
        host.look_at_shapes(&ctx, cx.snap, state.shapes.open);
    }
    let foot = if !parts.is_empty() && host.is_changed() { FOOT } else { 0.0 };
    let all = parts.len() as f32 * (ROW_H + ROW_GAP) + if others.is_some() { GROUP } else { 0.0 } + if shapes { 8.0 + ROW_H } else { 0.0 };
    let most = area.height() - 24.0 - 2.0 * PAD - HEAD - foot;
    // (What it is in all is known once it was drawn.)
    let list = (if state.tall > 0.0 { state.tall } else { all + if kind.is_some() { 150.0 } else { 0.0 } }).min(most);
    let size = vec2((WIDE + 2.0 * PAD).min(area.width() - 16.0), 2.0 * PAD + HEAD + list + foot);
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
        let both = kind.is_some() && !parts.is_empty();
        let named = if both { tr(BUTTON) } else { kind.map_or(tr(TITLE), Kind::title) };
        let title = Txt::new(named, 17.0).weight(weight::SEMIBOLD).tracking(-0.01);
        widgets::text_truncated(ui.painter(), pos2(inner.left() + 2.0, inner.top() + 12.0), Align2::LEFT_CENTER, &title, inner.width() - 44.0);
        let corner = Rect::from_center_size(pos2(inner.right() - 13.0, inner.top() + 12.0), vec2(30.0, 30.0));
        close = widgets::activated(&IconButton::new(icons::X, mark("Close")).size(30.0, 13.0).id_salt("home-clothes-close").show_at(ui, corner));
        let rows = Rect::from_min_max(pos2(inner.left(), inner.top() + HEAD), pos2(inner.right(), inner.bottom() - foot));
        let mut rows_ui = ui.new_child(egui::UiBuilder::new().max_rect(rows).id_salt("home-clothes-rows"));
        let mut list = egui::ScrollArea::vertical().id_salt("home-clothes-rows").auto_shrink([false, false]).max_height(rows.height());
        if let Some(down) = state.to.take() {
            list = list.vertical_scroll_offset(down.min(state.tall - rows.height()).max(0.0));
        }
        let drawn = list.show(&mut rows_ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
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
                    if shapes {
                        ui.add_space(4.0);
                        state.shapes.show(ui, host);
                    }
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
                state.shapes.show(ui, host);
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

/// One part: its name and its switch, which the whole row presses. Whether the pointer or the focus is on it, and whether it was
/// pressed.
fn row(ui: &mut Ui, id: Id, at: usize, part: &Part, on: bool) -> (bool, bool) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return (false, false);
    }
    let ctx = ui.ctx().clone();
    let name = match part.name.trim() {
        "" => tr(UNNAMED),
        name => name,
    };
    if part.is == Is::Unreadable {
        // (Nothing to switch: a line that says so, as calm as the others.)
        widgets::frame(ui.painter(), rect, 12.0, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.10));
        let why = Txt::new(tr(UNREADABLE), 12.5).color(theme::fg_3());
        let wide = widgets::text_truncated(ui.painter(), pos2(rect.right() - 14.0, rect.center().y), Align2::RIGHT_CENTER, &why, rect.width() * 0.55).width();
        let words = Txt::new(name, 13.5).weight(weight::MEDIUM).color(theme::fg_3());
        widgets::text_truncated(ui.painter(), pos2(rect.left() + 16.0, rect.center().y), Align2::LEFT_CENTER, &words, rect.width() - 16.0 - 14.0 - 12.0 - wide);
        return (false, false);
    }
    widgets::note_control(&ctx, name, rect, true);
    let lit = resp.hovered() || resp.has_focus() || resp.contains_pointer();
    let hover = anim::toggle(&ctx, id.with("hover"), lit, Spring::SNAPPY).clamp(0.0, 1.0);
    let there = anim::toggle(&ctx, id.with("on"), on, Spring::SNAPPY).clamp(0.0, 1.0);
    widgets::frame(ui.painter(), rect, 12.0, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.30 + 0.5 * hover));
    let switch = Rect::from_center_size(pos2(rect.right() - 12.0 - 24.0, rect.center().y), vec2(48.0, 28.0));
    let mut is_on = on;
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(switch).id_salt(("home-clothes-switch", at)));
    let by_switch = widgets::toggle(&mut inside, ("home-clothes", at), &mut is_on);
    let words = Txt::new(name, 13.5).weight(weight::MEDIUM).color(theme::mix(theme::fg_3(), theme::fg(), there));
    widgets::text_truncated(ui.painter(), pos2(rect.left() + 16.0, rect.center().y), Align2::LEFT_CENTER, &words, switch.left() - 12.0 - rect.left() - 16.0);
    let pressed = widgets::activated(&resp) || by_switch;
    resp.on_hover_cursor(CursorIcon::PointingHand);
    (lit, pressed)
}
