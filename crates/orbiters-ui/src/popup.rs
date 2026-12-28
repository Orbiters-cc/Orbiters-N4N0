//! Lists that open from a control: a dropdown (a value picked among options, the version of a package) and a menu of
//! actions (a "…" button). The list grows out of its control with a spring, takes the pointer on press like the other
//! controls, and closes on a press elsewhere, on Escape or once something is picked; while it closes it shrinks back
//! into its control, which bounces as it lands ([`crate::morph`]). A context menu ([`context_menu`]) is the same list,
//! opened by a right press on a card at the pointer.

use crate::anim::{self, Spring};
use crate::theme::{self, weight, Txt};
use crate::widgets::{self, icon, note_control, text, text_in_line};
use crate::{icons, morph};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Order, Rect, Sense, Ui};

/// What stands for a row by its own picture, left of its label: a program's icon, or its first letter when it has none.
#[derive(Clone, Copy, Debug)]
pub enum Picture {
    Icon(egui::TextureId),
    Letter(char),
}

/// One row of a list.
#[derive(Clone, Copy, Debug)]
pub struct Item<'a> {
    pub label: &'a str,
    /// A quieter second label on the right (a version's channel, a shortcut).
    pub detail: Option<&'a str>,
    pub glyph: Option<&'a str>,
    /// A dot filled in this colour where the icon goes: what the row stands for is a colour (a status), as it shows elsewhere.
    pub dot: Option<Color32>,
    /// The row's own picture where the icon goes; its [`Item::dot`] then stands before its [`Item::detail`].
    pub picture: Option<Picture>,
    /// Red, for destructive actions.
    pub danger: bool,
    /// Shown dim and takes no press: what cannot be done now, its [`Item::detail`] saying why.
    pub disabled: bool,
}

impl<'a> Item<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, detail: None, glyph: None, dot: None, picture: None, danger: false, disabled: false }
    }

    pub fn detail(mut self, d: &'a str) -> Self {
        self.detail = Some(d);
        self
    }

    pub fn icon(mut self, glyph: &'a str) -> Self {
        self.glyph = Some(glyph);
        self
    }

    /// A dot of `color` in the icon's place (in place of any icon).
    pub fn dot(mut self, color: Color32) -> Self {
        self.dot = Some(color);
        self
    }

    /// The row's own picture in the icon's place.
    pub fn picture(mut self, picture: Picture) -> Self {
        self.picture = Some(picture);
        self
    }

    /// The room its detail takes on the right, with its dot before it.
    fn detail_width(&self, ui: &Ui) -> f32 {
        let dot = if self.picture.is_some() && self.dot.is_some() { DOT_RADIUS * 2.0 + 7.0 } else { 0.0 };
        self.detail.map_or(0.0, |d| widgets::text_size(ui, &Txt::new(d, 11.5)).x + 10.0) + dot
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }
}

const ROW_H: f32 = 34.0;
const PAD: f32 = 6.0;
const MAX_LIST_H: f32 = 300.0;
/// A row's dot ([`Item::dot`]): the size of the status dot on the pill that opens a status list.
const DOT_RADIUS: f32 = 4.5;

fn open_id(id: Id) -> Id {
    id.with("popup-open")
}

/// Whether the list of the control `id` is open.
pub fn is_open(ctx: &egui::Context, id: Id) -> bool {
    ctx.data(|d| d.get_temp::<bool>(open_id(id))).unwrap_or(false)
}

fn set_open(ctx: &egui::Context, id: Id, open: bool) {
    // Enter or Space on what has the focus, no press of the pointer: the keyboard opens it, and works in it.
    let trigger = if open && !is_open(ctx, id) && ctx.input(|i| !i.pointer.any_pressed() && (i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space))) {
        ctx.memory(|m| m.focused())
    } else {
        by_keys(ctx, id).filter(|_| open).map(|k| k.trigger)
    };
    ctx.data_mut(|d| {
        d.insert_temp(open_id(id), open);
        match trigger {
            Some(trigger) => {
                d.insert_temp(id.with("popup-keys"), ByKeys { trigger, placed: false });
            }
            None => d.remove::<ByKeys>(id.with("popup-keys")),
        }
    });
}

/// A list the keyboard opened.
#[derive(Clone, Copy)]
struct ByKeys {
    /// What had the focus as it opened: it gets it back.
    trigger: Id,
    /// One of its rows has had the focus.
    placed: bool,
}

/// The focus on its way back to the control of a list that closed.
#[derive(Clone, Copy)]
struct Back {
    trigger: Id,
    /// The pass it closed in.
    closed: u64,
}

/// Gives the focus back to what opened the list `id`: once the list, in front of everything until it closed, no longer keeps what
/// is under it from having it, and unless something else took it meanwhile.
fn give_back(ctx: &egui::Context, id: Id) {
    let key = id.with("popup-back");
    let Some(back) = ctx.data(|d| d.get_temp::<Back>(key)) else { return };
    // (Nor while the key that picked is held: its repeats would open the list again.)
    let held = ctx.input(|i| i.key_down(egui::Key::Enter) || i.key_down(egui::Key::Space));
    if held || ctx.cumulative_pass_nr() < back.closed + 2 {
        ctx.request_repaint();
        return;
    }
    ctx.data_mut(|d| d.remove::<Back>(key));
    ctx.memory_mut(|m| {
        if m.focused().is_none() {
            m.request_focus(back.trigger);
        }
    });
}

/// Whether what presses `resp` is only a key held since before (the one that opened its list). The key stays there to be read: a
/// page asks whether a pick was the keyboard's.
fn only_held(resp: &egui::Response) -> bool {
    let enter_or_space = |e: &egui::Event| match e {
        egui::Event::Key { key: egui::Key::Enter | egui::Key::Space, pressed: true, repeat, .. } => Some(*repeat),
        _ => None,
    };
    resp.clicked() && !resp.clicked_by(egui::PointerButton::Primary) && resp.ctx.input(|i| {
        let mut presses = i.events.iter().filter_map(enter_or_space).peekable();
        presses.peek().is_some() && presses.all(|repeat| repeat)
    })
}

fn by_keys(ctx: &egui::Context, id: Id) -> Option<ByKeys> {
    ctx.data(|d| d.get_temp(id.with("popup-keys")))
}

/// Opens the list of the control `id` as a press on it would (a picture of the interface with that list open).
pub fn open(ctx: &egui::Context, id: Id) {
    set_open(ctx, id, true);
}

/// Whether any list opened from a control is open (a dialog leaves Escape to it).
pub fn any_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(Id::unique("orbiters-popup-open-pass"))).is_some_and(|p| p + 1 >= ctx.cumulative_pass_nr())
}

/// What opens in place rather than over the page (a field's matches in a form) is a list as far as Escape goes: said every frame it is
/// open.
pub fn note_open(ctx: &egui::Context) {
    // The pass is read first: the context cannot be read while its memory is locked for writing.
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::unique("orbiters-popup-open-pass"), pass));
}

/// Where a popover (a panel under the button that opened it) is this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Popover {
    /// Its rect now.
    pub rect: Rect,
    /// How opaque it is.
    pub opacity: f32,
    /// Closed and landed back on its button: drop it.
    pub gone: bool,
}

/// A popover sitting at `base` while `open`: it grows out of the corner nearest its `anchor` (the button that opened
/// it) on a bouncy spring and, once closed, shrinks back into it the same way, fading, and the button bounces as it
/// lands ([`morph`]). Keep it (drawing nothing clickable) until [`Popover::gone`]; opened again before, it turns back
/// from where it is.
pub fn popover(ctx: &egui::Context, id: Id, anchor: Rect, base: Rect, open: bool) -> Popover {
    let travel = morph::travel(ctx, id.with("popover"), open, Spring::BOUNCY);
    if travel.landed {
        morph::land(ctx, anchor, travel.landing);
    }
    let k = travel.t;
    let corner = pos2(
        if (base.right() - anchor.center().x).abs() < (base.left() - anchor.center().x).abs() { base.right() } else { base.left() },
        if base.top() >= anchor.center().y { base.top() } else { base.bottom() },
    );
    let s = 0.94 + 0.06 * k;
    let towards = if corner.y == base.top() { -8.0 } else { 8.0 };
    let rect = Rect::from_min_max(corner + (base.min - corner) * s, corner + (base.max - corner) * s).translate(vec2(0.0, towards * (1.0 - k)));
    Popover { rect, opacity: k.clamp(0.0, 1.0), gone: travel.done }
}

/// A dropdown in `rect`: the chosen value and a caret on a neutral pill; pressed, the options open under it, the
/// chosen one ticked. Returns the index picked this frame.
pub fn dropdown(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    rect: Rect,
    value: &str,
    items: &[Item<'_>],
    selected: Option<usize>,
    enabled: bool,
) -> Option<usize> {
    widgets::mark_control(&widgets::salt_key(&id_salt), "dropdown", rect);
    let id = ui.scope_id().with(("dropdown", id_salt));
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    note_control(ui.ctx(), value, rect, enabled);
    let open = is_open(ui.ctx(), id);
    if enabled && widgets::activated(&resp) {
        set_open(ui.ctx(), id, !open);
    }
    let ctx = ui.ctx().clone();
    let hover = anim::toggle(&ctx, id.with("hover"), enabled && (resp.hovered() || open), Spring::SNAPPY);
    let press = anim::toggle(&ctx, id.with("press"), enabled && resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let flip = anim::toggle(&ctx, id.with("caret"), is_open(&ctx, id), Spring::BOUNCY);
    let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.04 * press) * morph::bounce(&ctx, rect));
    let mut p = ui.painter().clone();
    if !enabled {
        p.multiply_opacity(0.45);
    }
    p.rect_filled(r, theme::radius(r.height() * 0.5), theme::mix(theme::control(), theme::ink_600(), hover));
    text_in_line(&p, pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(value, 12.5).weight(weight::MEDIUM), r.width() - 14.0 - 30.0);
    // The caret turns over while the list is open.
    let c = pos2(r.right() - 16.0, r.center().y);
    let k = flip.clamp(-0.2, 1.2);
    let s = 3.6;
    let dy = s * 0.5 * (1.0 - 2.0 * k);
    p.line(vec![pos2(c.x - s, c.y - dy), pos2(c.x, c.y + dy), pos2(c.x + s, c.y - dy)], egui::Stroke::new(1.6, theme::fg_2()));
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    list(&ctx, id, rect, items, selected, || rect.width().max(160.0), false)
}

/// A round "…" (or other `glyph`) button in `rect` with a menu of `items`; returns the index picked this frame.
pub fn menu_button(ui: &mut Ui, id_salt: impl egui::AsIdSalt, rect: Rect, glyph: &str, label: &str, items: &[Item<'_>]) -> Option<usize> {
    let id = ui.scope_id().with(("menu", id_salt));
    let resp = ui.interact(rect, id, Sense::click());
    note_control(ui.ctx(), label, rect, true);
    let open = is_open(ui.ctx(), id);
    if widgets::activated(&resp) {
        widgets::note_press(label);
        set_open(ui.ctx(), id, !open);
    }
    let ctx = ui.ctx().clone();
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() || open, Spring::SNAPPY);
    let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.1 * press) * morph::bounce(&ctx, rect));
    let p = ui.painter();
    p.circle_filled(r.center(), r.width() * 0.5, theme::mix(theme::control(), theme::ink_600(), hover));
    icon(p, r.center(), glyph, 17.0, theme::mix(theme::fg_2(), theme::fg(), hover));
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(label);
    list(&ctx, id, rect, items, None, || menu_width(ui, items), false)
}

/// The list of `items` for a control its caller draws (a chip): `pressed` this frame opens or closes it, and it closes
/// as the others do (a press elsewhere, Escape, a pick), under `anchor` or above it when there is no room below.
/// Returns the index picked this frame.
pub fn list_from(ctx: &egui::Context, id: Id, anchor: Rect, pressed: bool, items: &[Item<'_>], selected: Option<usize>, width: f32) -> Option<usize> {
    if pressed {
        set_open(ctx, id, !is_open(ctx, id));
    }
    list(ctx, id, anchor, items, selected, || width, false)
}

/// How wide a list of `items` must be for every row to show whole: its icon or dot, its label (as bold as a chosen one), its detail and the tick of a chosen
/// row, with the row's and the list's margins ([`list`]).
pub fn list_width(ui: &Ui, items: &[Item<'_>]) -> f32 {
    let lead = if items.iter().any(|i| i.glyph.is_some() || i.dot.is_some() || i.picture.is_some()) { 26.0 } else { 0.0 };
    items
        .iter()
        .map(|i| {
            let label = widgets::text_size(ui, &Txt::new(i.label, 13.0).weight(weight::SEMIBOLD)).x;
            let detail = i.detail_width(ui);
            // The row's left margin and lead, a gap between label and detail, the tick's column and the right margin.
            2.0 * PAD + 10.0 + lead + label + 12.0 + detail + 22.0 + 10.0
        })
        .fold(0.0, f32::max)
        .ceil()
}

fn menu_width(ui: &Ui, items: &[Item<'_>]) -> f32 {
    let label = items.iter().map(|i| widgets::text_size(ui, &Txt::new(i.label, 13.0)).x).fold(0.0, f32::max);
    let detail = items.iter().map(|i| i.detail_width(ui)).fold(0.0, f32::max);
    (label + detail + 2.0 * PAD + 24.0 + 30.0).max(180.0)
}

/// A context menu for `response` (a card, a row): a right press on it opens the list at the pointer, which closes like
/// the other lists. `rows` makes what it offers, `item` is how a row of it reads: both only as a press opens it and while
/// it shows (a page has a menu on every card and draws none of them). Returns the row picked this frame. `id_salt` tells
/// apart several menus of one response; the rows may change while it is open (they are made every frame then), an empty
/// list never opens.
pub fn context_menu<R>(
    ui: &Ui,
    response: &egui::Response,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    rows: impl FnOnce() -> Vec<R>,
    item: impl for<'r> Fn(&'r R) -> Item<'r>,
) -> Option<R> {
    let ctx = ui.ctx().clone();
    let id = response.id.with(("context-menu", id_salt));
    let at_id = id.with("at");
    let at = ctx.data(|d| d.get_temp::<egui::Pos2>(at_id));
    let secondary = ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary));
    let press = if secondary && response.contains_pointer() { ctx.input(|i| i.pointer.interact_pos()) } else { None };
    if press.is_none() && at.is_none() {
        return None;
    }
    let rows = rows();
    let items: Vec<Item<'_>> = rows.iter().map(&item).collect();
    let at = match press.filter(|_| !items.is_empty()) {
        Some(p) => {
            ctx.data_mut(|d| d.insert_temp(at_id, p));
            set_open(&ctx, id, true);
            p
        }
        None => at?,
    };
    let (picked, gone) = list_at(&ctx, id, Rect::from_center_size(at, vec2(2.0, 2.0)), &items, None, || menu_width(ui, &items), true);
    // Its point is kept until the list shrank back into it.
    if gone {
        ctx.data_mut(|d| d.remove_temp::<egui::Pos2>(at_id));
    }
    rows.into_iter().nth(picked?)
}

/// The list of the control `id` under (or over, near the window's bottom) `anchor`, while it is open or closing. `at_point`:
/// a context menu, from the pointer's corner rather than the control's edge. `width` is asked only then: a menu's is measured, and most menus of a page are closed.
fn list(ctx: &egui::Context, id: Id, anchor: Rect, items: &[Item<'_>], selected: Option<usize>, width: impl FnOnce() -> f32, at_point: bool) -> Option<usize> {
    list_at(ctx, id, anchor, items, selected, width, at_point).0
}

/// [`list`], and whether it is closed and back in its anchor.
fn list_at(ctx: &egui::Context, id: Id, anchor: Rect, items: &[Item<'_>], selected: Option<usize>, width: impl FnOnce() -> f32, at_point: bool) -> (Option<usize>, bool) {
    let open = is_open(ctx, id);
    let travel = morph::travel(ctx, id.with("list"), open, Spring::BOUNCY);
    if travel.landed {
        morph::land(ctx, anchor, travel.landing);
    }
    let k = travel.t;
    if !open {
        give_back(ctx, id);
    }
    if !open && k < 0.02 {
        return (None, travel.done);
    }
    if open {
        note_open(ctx);
    }
    let width = width();
    let screen = ctx.content_rect();
    // A control's list keeps to its height and scrolls; a context menu's rows are actions to see at a glance, as tall as the
    // window allows.
    let h = (items.len() as f32 * ROW_H + 2.0 * PAD).min(if at_point { screen.height() - 16.0 } else { MAX_LIST_H });
    let gap = if at_point { 2.0 } else { 6.0 };
    let below = anchor.bottom() + gap + h <= screen.bottom() - 8.0 || anchor.top() - gap - h < screen.top() + 8.0;
    // Under the control's left edge, or its right edge on the right half of the window (it stays over what it belongs
    // to); a context menu to the right of the pointer unless it would not fit there.
    let left = if at_point {
        if anchor.left() + width <= screen.right() - 8.0 { anchor.left() } else { anchor.right() - width }
    } else if anchor.center().x > screen.center().x {
        anchor.right() - width
    } else {
        anchor.left()
    };
    let left = left.min(screen.right() - 8.0 - width).max(screen.left() + 8.0);
    let base = if below {
        Rect::from_min_size(pos2(left, anchor.bottom() + gap), vec2(width, h))
    } else {
        Rect::from_min_size(pos2(left, anchor.top() - gap - h), vec2(width, h))
    };
    // Grows from the edge that touches the control.
    let kk = k.clamp(0.0, 1.15);
    let grow = 0.92 + 0.08 * kk;
    let size = vec2(base.width() * (0.97 + 0.03 * kk), base.height() * grow);
    let rect = if below {
        Rect::from_min_size(pos2(base.center().x - size.x * 0.5, base.top() - 6.0 * (1.0 - kk)), size)
    } else {
        Rect::from_min_size(pos2(base.center().x - size.x * 0.5, base.bottom() - size.y + 6.0 * (1.0 - kk)), size)
    };
    let mut picked = None;
    let keys = by_keys(ctx, id).filter(|_| open);
    let row_id = |i: usize| id.with(("row", i));
    // Where the keyboard goes in this frame: into a list it opened, to the chosen row or else the first; then up and down, no
    // further than the ends.
    let can = |i: &usize| !items[*i].disabled;
    let on = if open { ctx.memory(|m| m.focused()).and_then(|f| (0..items.len()).find(|i| row_id(*i) == f)) } else { None };
    let goes = match (keys, on) {
        (Some(ByKeys { placed: false, .. }), None) => selected.filter(|i| *i < items.len() && can(i)).or_else(|| (0..items.len()).find(can)),
        (_, Some(at)) => {
            let (up, down) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
            match (up, down) {
                (true, false) => (0..at).rev().find(can),
                (false, true) => (at + 1..items.len()).find(can),
                _ => None,
            }
        }
        _ => None,
    };
    if let (Some(keys), Some(_)) = (keys, on) {
        ctx.data_mut(|d| d.insert_temp(id.with("popup-keys"), ByKeys { placed: true, ..keys }));
    }
    let area = crate::front::area(ctx, id.with("list"), Order::Tooltip, open).fixed_pos(rect.min).show(ctx, |ui| {
        ui.set_min_size(rect.size());
        ui.multiply_opacity(k.clamp(0.0, 1.0));
        widgets::panel(ui.painter(), rect, 14.0);
        let inner = rect.shrink(PAD);
        let mut lu = ui.new_child(egui::UiBuilder::new().max_rect(inner).id_salt("rows"));
        lu.set_clip_rect(inner.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt("popup-rows").auto_shrink([false, false]).max_height(inner.height()).show(&mut lu, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for (i, item) in items.iter().enumerate() {
                let (r, _) = ui.allocate_exact_size(vec2(inner.width(), ROW_H), Sense::hover());
                let live = open && !item.disabled;
                widgets::note_control(ctx, item.label, r, live);
                let resp = ui.interact(r, row_id(i), if live { Sense::click() } else { Sense::hover() });
                if goes == Some(i) {
                    resp.request_focus();
                    resp.scroll_to_me(None);
                }
                if on == Some(i) {
                    // The arrows are the list's here: egui's go to whatever is nearest, out of it too.
                    ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
                }
                if live && widgets::activated(&resp) && !only_held(&resp) {
                    widgets::note_press(item.label);
                    picked = Some(i);
                }
                let hover = anim::toggle(ctx, id.with(("row-hover", i)), live && (resp.hovered() || resp.has_focus()), Spring::SNAPPY);
                let p = ui.painter();
                let chosen = selected == Some(i);
                if chosen && crate::retro::on() {
                    p.rect_filled(r, theme::radius(9.0), theme::mix(theme::accent(), theme::accent_hover(), hover));
                } else if hover > 0.01 {
                    let fill = if item.danger { theme::alpha(theme::DANGER, 0.12 * hover) } else { theme::white(0.07 * hover) };
                    p.rect_filled(r, theme::radius(9.0), fill);
                }
                let fg = if item.disabled {
                    theme::fg_4()
                } else if item.danger {
                    theme::DANGER
                } else if chosen {
                    theme::fg()
                } else {
                    theme::mix(theme::fg_2(), theme::fg(), hover)
                };
                let mut x = r.left() + 10.0;
                if let Some(picture) = item.picture {
                    let at = Rect::from_center_size(pos2(x + 9.0, r.center().y), vec2(18.0, 18.0));
                    let tint = if item.disabled { 0.45 } else { 1.0 };
                    match picture {
                        Picture::Icon(id) => {
                            p.image(id, at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(tint));
                        }
                        Picture::Letter(c) => {
                            p.circle_filled(at.center(), 9.0, theme::alpha(theme::fg_3(), 0.22 * tint));
                            text(p, at.center(), Align2::CENTER_CENTER, &Txt::new(c, 10.5).weight(weight::BOLD).color(fg));
                        }
                    }
                    x += 28.0;
                } else if let Some(color) = item.dot {
                    // Its own colour whatever the row's state; dimmed with it when it takes no press.
                    p.circle_filled(pos2(x + 8.0, r.center().y), DOT_RADIUS, if item.disabled { theme::alpha(color, 0.45) } else { color });
                    x += 26.0;
                } else if let Some(g) = item.glyph {
                    icon(p, pos2(x + 8.0, r.center().y), g, 15.0, fg);
                    x += 26.0;
                }
                let right = r.right() - 10.0 - if selected.is_some() { 22.0 } else { 0.0 };
                let detail_w = item.detail_width(ui);
                let weight = if chosen { weight::SEMIBOLD } else { weight::REGULAR };
                text_in_line(p, pos2(x, r.center().y), Align2::LEFT_CENTER, &Txt::new(item.label, 13.0).weight(weight).color(fg), right - x - detail_w);
                if let (Some(color), Some(_)) = (item.dot, item.picture) {
                    p.circle_filled(pos2(right - detail_w + 10.0 + DOT_RADIUS, r.center().y), DOT_RADIUS, color);
                }
                if let Some(d) = item.detail {
                    text_in_line(p, pos2(right, r.center().y), Align2::RIGHT_CENTER, &Txt::new(d, 11.5).color(theme::fg_3()), f32::INFINITY);
                }
                if chosen {
                    icon(p, pos2(r.right() - 18.0, r.center().y), icons::CHECK, 14.0, theme::accent());
                }
                if live {
                    resp.on_hover_cursor(CursorIcon::PointingHand);
                }
            }
        });
    });
    if open {
        // A press anywhere else (the control itself toggles on its own) or Escape closes it.
        let pressed_outside =
            ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p)));
        if picked.is_some() || pressed_outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            set_open(ctx, id, false);
            // (A press elsewhere takes the focus where it lands.)
            if let Some(keys) = keys.filter(|_| !pressed_outside) {
                let pass = ctx.cumulative_pass_nr();
                ctx.data_mut(|d| d.insert_temp(id.with("popup-back"), Back { trigger: keys.trigger, closed: pass }));
                ctx.request_repaint();
            }
        }
    }
    (picked, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::{CircleShape, ClippedShape, Shape};

    fn circles(shapes: &[ClippedShape]) -> Vec<CircleShape> {
        fn walk(shape: &Shape, out: &mut Vec<CircleShape>) {
            match shape {
                Shape::Circle(c) => out.push(*c),
                Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        out
    }

    /// VRR-16: a page's "…" buttons measured their whole closed menus, every frame.
    #[test]
    fn a_closed_menu_is_not_measured() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let items: Vec<Item> = ["Open in VRChat", "Copy the link", "Remove it"].into_iter().map(Item::new).collect();
        let frame = |n: u32, open: bool| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 400.0))), time: Some(n as f64 / 60.0), ..Default::default() };
            let measured = std::cell::Cell::new(0);
            let mut full = ctx.run_ui(input, |ui| {
                set_open(ui.ctx(), Id::unique("a-menu"), open);
                list(ui.ctx(), Id::unique("a-menu"), Rect::from_min_size(pos2(20.0, 20.0), vec2(32.0, 32.0)), &items, None, || {
                    measured.set(measured.get() + 1);
                    menu_width(ui, &items)
                }, false);
            });
            full.textures_delta.clear();
            measured.get()
        };
        let closed: u32 = (0..20).map(|n| frame(n, false)).sum();
        assert_eq!(closed, 0);
        let open: u32 = (20..60).map(|n| frame(n, true)).sum();
        assert!(open >= 30, "{open}");
    }

    /// Request16 1: the status list in French cut "Rejoins-moi" and "Demande-moi" to an ellipsis at its fixed width. A list [`list_width`] wide shows every
    /// row whole: no label or detail is cut.
    #[test]
    fn a_list_as_wide_as_its_rows_cuts_none() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let id = Id::unique("a-wide-list");
        let rows = [
            ("Rejoins-moi", "Tes amis te rejoignent sans demander"),
            ("En ligne", "Tes amis peuvent te rejoindre"),
            ("Demande-moi", "Tes amis demandent avant de venir"),
            ("Occupé", "Ni invitations ni demandes"),
        ];
        let items: Vec<Item> = rows.into_iter().map(|(l, d)| Item::new(l).detail(d).dot(theme::accent())).collect();
        let anchor = Rect::from_min_size(pos2(40.0, 40.0), vec2(110.0, 28.0));
        let mut cut = Vec::new();
        let mut texts = 0;
        for f in 0..120 {
            let input = egui::RawInput { time: Some(f as f64 / 60.0), screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let width = list_width(ui, &items);
                list_from(ui.ctx(), id, anchor, f == 1, &items, Some(2), width);
            });
            out.textures_delta.clear();
            fn walk(shape: &Shape, cut: &mut Vec<String>, texts: &mut usize) {
                match shape {
                    Shape::Text(t) => {
                        *texts += 1;
                        if t.galley.elided {
                            cut.push(t.galley.text().to_string());
                        }
                    }
                    Shape::Vec(v) => v.iter().for_each(|s| walk(s, cut, texts)),
                    _ => {}
                }
            }
            (cut, texts) = (Vec::new(), 0);
            out.shapes.iter().for_each(|s| walk(&s.shape, &mut cut, &mut texts));
        }
        assert!(texts >= 8, "the rows' texts are drawn ({texts})");
        assert!(cut.is_empty(), "cut: {cut:?}");
    }

    /// Opened by the keyboard, a list left the focus on its control: the arrows then went about the page behind it.
    #[test]
    fn a_list_the_keyboard_opens_is_worked_by_it_and_gives_the_focus_back() {
        use egui::{Event, Key};
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let items = [Item::new("Low"), Item::new("Medium"), Item::new("High").disabled(), Item::new("Ultra")];
        let mut t = 0.0;
        let trigger = std::cell::Cell::new(Id::NULL);
        let mut frame = |events: Vec<Event>| {
            t += 1.0 / 60.0;
            let input = egui::RawInput { time: Some(t), events, screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))), ..Default::default() };
            let mut picked = None;
            let mut out = ctx.run_ui(input, |ui| {
                trigger.set(ui.scope_id().with(("dropdown", "quality")));
                picked = dropdown(ui, "quality", Rect::from_min_size(pos2(20.0, 60.0), vec2(200.0, 34.0)), "Medium", &items, Some(1), true);
                // What egui's own arrows would find.
                for y in [10.0, 330.0] {
                    ui.interact(Rect::from_min_size(pos2(20.0, y), vec2(200.0, 30.0)), Id::unique(("around", y as i32)), Sense::click());
                }
            });
            out.textures_delta.clear();
            picked
        };
        let key = |key, pressed, repeat| Event::Key { key, physical_key: None, pressed, repeat, modifiers: Default::default() };
        let mut tap = |k: Option<Key>| {
            let picked = frame(k.map(|k| key(k, true, false)).into_iter().collect());
            // Held for a moment, as a hand does.
            let held = (0..4).fold(picked, |p, _| p.or(frame(k.filter(|k| *k == Key::Enter).map(|k| key(k, true, true)).into_iter().collect())));
            let after = frame(k.map(|k| key(k, false, false)).into_iter().collect());
            (0..20).fold(held.or(after), |p, _| p.or(frame(vec![])))
        };
        tap(None);
        let trigger = trigger.get();
        let row = |i: usize| Some(trigger.with(("row", i)));
        let focused = || ctx.memory(|m| m.focused());
        ctx.memory_mut(|m| m.request_focus(trigger));
        tap(None);
        assert_eq!(tap(Some(Key::Enter)), None, "the press that opens it picks nothing");
        assert_eq!(focused(), row(1), "the chosen row");
        tap(Some(Key::ArrowDown));
        assert_eq!(focused(), row(3), "past the one that takes no press");
        tap(Some(Key::ArrowDown));
        assert_eq!(focused(), row(3), "no further than the end");
        for _ in 0..4 {
            tap(Some(Key::ArrowUp));
        }
        assert_eq!(focused(), row(0), "nor than the beginning");
        assert_eq!(tap(Some(Key::Enter)), Some(0));
        assert_eq!((is_open(&ctx, trigger), focused()), (false, Some(trigger)), "picked: back to its control");
        tap(Some(Key::Space));
        assert_eq!(focused(), row(1));
        tap(Some(Key::Escape));
        assert_eq!((is_open(&ctx, trigger), focused()), (false, Some(trigger)), "put away: back to its control");
    }

    /// DPG-5: a card's menu is made when a right press opens it and while it shows, never for a card at rest, before or
    /// after. It made its rows, translated them and measured them for every card in view at every frame.
    #[test]
    fn a_context_menu_is_made_only_while_it_shows() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let made = std::cell::Cell::new(0);
        let card = Rect::from_min_size(pos2(40.0, 40.0), vec2(200.0, 120.0));
        let at = pos2(90.0, 90.0);
        let mut t = 0.0;
        let mut frame = |events: Vec<egui::Event>| {
            t += 1.0 / 60.0;
            let input = egui::RawInput { time: Some(t), events, screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))), ..Default::default() };
            let mut picked = None;
            let mut out = ctx.run_ui(input, |ui| {
                let resp = ui.interact(card, Id::unique("a-card"), Sense::click());
                let rows = || {
                    made.set(made.get() + 1);
                    vec![(1, "Open".to_string()), (2, "Copy".to_string())]
                };
                picked = context_menu(ui, &resp, "menu", rows, |(_, label)| Item::new(label));
            });
            out.textures_delta.clear();
            picked
        };
        let button = |pos, button, pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
        for _ in 0..30 {
            frame(vec![egui::Event::PointerMoved(at)]);
        }
        assert_eq!(made.get(), 0, "a card at rest, the pointer on it, makes no menu");
        frame(vec![button(at, egui::PointerButton::Secondary, true)]);
        assert_eq!(made.get(), 1, "a right press makes it, on that frame");
        frame(vec![button(at, egui::PointerButton::Secondary, false)]);
        for _ in 0..60 {
            frame(vec![]);
        }
        assert_eq!(made.get(), 62, "and it is made while it is open");
        // Its second row, pressed.
        let row = at + vec2(40.0, 2.0 + PAD + ROW_H * 1.5);
        frame(vec![egui::Event::PointerMoved(row)]);
        frame(vec![egui::Event::PointerMoved(row)]);
        let picked = frame(vec![button(row, egui::PointerButton::Primary, true)]);
        assert_eq!(picked, Some((2, "Copy".to_string())), "the row itself comes back");
        frame(vec![button(row, egui::PointerButton::Primary, false)]);
        for _ in 0..240 {
            frame(vec![]);
        }
        let closed = made.get();
        for _ in 0..60 {
            frame(vec![egui::Event::PointerMoved(at)]);
        }
        assert_eq!(made.get(), closed, "closed, it is made no more");
    }

    /// Request16 1: a row with a dot shows it filled in its own colour once the list is open (it was an outline glyph in the row's grey).
    #[test]
    fn a_rows_dot_is_filled_in_its_colour() {
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let id = Id::unique("a-status-list");
        let colours = [theme::BLUE, theme::accent(), theme::WARN, theme::DANGER];
        let items: Vec<Item> = ["Join me", "Online", "Ask me", "Busy"].into_iter().zip(colours).map(|(l, c)| Item::new(l).detail("what it means").dot(c)).collect();
        let anchor = Rect::from_min_size(pos2(40.0, 40.0), vec2(110.0, 28.0));
        let mut dots = Vec::new();
        for f in 0..120 {
            let input = egui::RawInput { time: Some(f as f64 / 60.0), screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                list_from(ui.ctx(), id, anchor, f == 1, &items, Some(2), 300.0);
            });
            out.textures_delta.clear();
            dots = circles(&out.shapes);
        }
        assert!(is_open(&ctx, id));
        for c in colours {
            assert!(dots.iter().any(|d| d.fill == c && d.radius == DOT_RADIUS), "a dot filled in {c:?} among {dots:?}");
        }
        // Filled, not rings.
        assert!(dots.iter().all(|d| d.stroke.is_empty()));
    }
}
