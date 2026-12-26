//! "Boop…" (batch 1215, owner: "Be able to select all the available specific boop emoji / sticker by right clicking on a
//! friend in the friend list and clicking "Boop ...". Have the same option in the user modal.").
//!
//! A popover over the window where the friend's menu (or the profile's "More…") was pressed: the plain boop first, one
//! press as ever, then every emoji the account can send: VRChat's defaults, then its own (uploaded with VRChat+, of its
//! inventory), read when the choice opens (`controller/launcher_emojis.rs`). One press boops with it and closes.

use super::launcher;
use super::Cx;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Ui, UiBuilder};
use orbiters_core::launcher::{Action, BoopEmoji, Friend};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, IconButton};
use orbiters_ui::{anim, icons, paint, popup};

/// What is open: whose boop, where, since which frame.
#[derive(Clone, Debug, PartialEq)]
struct Open {
    friend: String,
    name: String,
    at: Pos2,
    opened: u64,
    /// The account's own emojis asked for (once per opening).
    asked: bool,
}

fn open_id() -> Id {
    Id::unique("boop-picker")
}

/// Opens the choice for `friend`, at `at`.
pub fn open(ctx: &egui::Context, friend: &Friend, at: Pos2) {
    let opened = ctx.cumulative_pass_nr();
    let o = Open { friend: friend.id.clone(), name: friend.name.clone(), at, opened, asked: false };
    ctx.data_mut(|d| d.insert_temp(open_id(), Some(o)));
}

/// Whether the choice is open.
pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Option<Open>>(open_id())).flatten().is_some()
}

fn close(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(open_id(), None::<Open>));
}

const CELL: f32 = 40.0;
const COLUMNS: usize = 9;

/// The rows of cells `n` emojis take.
fn rows(n: usize) -> usize {
    n.div_ceil(COLUMNS)
}

/// Draws the choice while it is open (once a frame, whatever page shows).
pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut launcher::State) {
    let ctx = ui.ctx().clone();
    let Some(mut o) = ctx.data(|d| d.get_temp::<Option<Open>>(open_id())).flatten() else { return };
    let clock = anim::time(&ctx);
    // The friend as the list has them now (their boop's cool-down); gone from it, the choice closes.
    let Some(friend) = state.data.friends.iter().find(|f| f.id == o.friend).cloned() else {
        close(&ctx);
        return;
    };
    if !o.asked {
        o.asked = true;
        state.act(cx, clock, Action::AccountEmojis);
    }
    let reach = state.boop_reach(&friend, clock);
    let emojis: Vec<BoopEmoji> = state.data.boop_emojis.clone();
    let (defaults, own): (Vec<&BoopEmoji>, Vec<&BoopEmoji>) = emojis.iter().partition(|e| e.id.starts_with("default_"));
    let screen = ctx.content_rect();
    let width = (COLUMNS as f32 * CELL + 40.0).min(screen.width() - 32.0);
    let body_h = rows(defaults.len()) as f32 * CELL + if own.is_empty() { 0.0 } else { 34.0 + rows(own.len()) as f32 * CELL };
    let height = (74.0 + 52.0 + body_h + 24.0).min(screen.height() - 32.0);
    let min = pos2((o.at.x - 24.0).clamp(16.0, screen.right() - width - 16.0), (o.at.y + 8.0).clamp(16.0, screen.bottom() - height - 16.0));
    let rect = Rect::from_min_size(min, vec2(width, height));
    let mut chosen: Option<Option<String>> = None;
    let mut done = false;
    orbiters_ui::front::area(&ctx, open_id(), egui::Order::Foreground, true).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.set_min_size(rect.size());
        widgets::panel(ui.painter(), rect, 18.0);
        let inner = rect.shrink(20.0);
        let p = ui.painter().clone();
        widgets::text_truncated(&p, pos2(inner.left(), inner.top() + 10.0), Align2::LEFT_CENTER, &Txt::new(tr!("Boop {name}", name = o.name), 16.0).weight(weight::SEMIBOLD), inner.width() - 40.0);
        let close = Rect::from_center_size(pos2(inner.right() - 14.0, inner.top() + 10.0), vec2(30.0, 30.0));
        if widgets::activated(&IconButton::new(icons::X, orbiters_i18n::mark("Close")).size(30.0, 14.0).id_salt("boop-picker-close").show_at(ui, close)) {
            done = true;
        }
        let line = match reach {
            launcher::states::Reach::Cooling(left) => tr!("Boop again in {n} s", n = left),
            launcher::states::Reach::Sent => tr("Booped!").to_string(),
            launcher::states::Reach::Ready => tr("Choose an emoji, or boop without one").to_string(),
            launcher::states::Reach::Elsewhere => tr("This can only be done on the computer that is signed in to VRChat.").to_string(),
            _ => tr("Boops need your VRChat sign-in in N4N0.").to_string(),
        };
        widgets::text_truncated(&p, pos2(inner.left(), inner.top() + 34.0), Align2::LEFT_CENTER, &Txt::new(line, 12.5).color(theme::fg_3()), inner.width());
        let ready = reach.pressable();
        // The plain boop: one press, as on the row and the profile.
        let plain = widgets::Button::new(tr("Boop")).icon(icons::HAND_WAVING).variant(widgets::Variant::Secondary).size(widgets::Size::Sm).enabled(ready).id_salt("boop-picker-plain");
        let pw = plain.desired_width(ui);
        if widgets::activated(&plain.show_at(ui, Rect::from_min_size(pos2(inner.left(), inner.top() + 54.0), vec2(pw, 32.0)))) && ready {
            chosen = Some(None);
        }
        let area = Rect::from_min_max(pos2(inner.left(), inner.top() + 98.0), inner.max);
        let mut child = ui.new_child(UiBuilder::new().max_rect(area));
        // The one list of this popover: it scrolls here, over the page, never inside the page's scroll.
        egui::ScrollArea::vertical().id_salt("boop-picker-grid").max_height(area.height()).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            if let Some(e) = grid(ui, state, &defaults, ready, "default") {
                chosen = Some(Some(e));
            }
            if !own.is_empty() {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                widgets::text(ui.painter(), pos2(r.left(), r.center().y + 4.0), Align2::LEFT_CENTER, &Txt::new(tr("Yours"), 13.0).weight(weight::SEMIBOLD).color(theme::fg_2()));
                if let Some(e) = grid(ui, state, &own, ready, "own") {
                    chosen = Some(Some(e));
                }
            }
        });
    });
    if let Some(emoji) = chosen {
        state.act(cx, clock, Action::Boop { to: friend.id.clone(), emoji });
        done = true;
    }
    let outside = ctx.cumulative_pass_nr() > o.opened + 1 && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p)));
    if done || ctx.input(|i| i.key_pressed(egui::Key::Escape)) || (outside && !popup::any_open(&ctx)) {
        close(&ctx);
    } else {
        ctx.data_mut(|d| d.insert_temp(open_id(), Some(o)));
    }
}

/// A grid of emojis; the id of the one pressed.
fn grid(ui: &mut Ui, state: &mut launcher::State, emojis: &[&BoopEmoji], ready: bool, salt: &str) -> Option<String> {
    let (area, _) = ui.allocate_exact_size(vec2(COLUMNS as f32 * CELL, rows(emojis.len()) as f32 * CELL), Sense::hover());
    let mut pressed = None;
    for (i, e) in emojis.iter().enumerate() {
        let cell = Rect::from_min_size(area.min + vec2((i % COLUMNS) as f32 * CELL, (i / COLUMNS) as f32 * CELL), vec2(CELL, CELL)).shrink(2.0);
        let id = Id::unique(("boop-picker-emoji", salt, &e.id));
        let resp = ui.interact(cell, id, if ready { Sense::click() } else { Sense::hover() });
        let h = if ready { anim::toggle(ui.ctx(), id.with("hover"), resp.hovered(), anim::Spring::BOUNCY) } else { 0.0 };
        let p = ui.painter();
        p.rect_filled(cell, theme::radius(10.0), theme::white(0.03 + 0.07 * h));
        let opacity = if ready { 1.0 } else { 0.45 };
        if e.picture.is_empty() {
            let size = 21.0 + 3.0 * h;
            widgets::text(p, cell.center(), Align2::CENTER_CENTER, &Txt::new(&e.glyph, size).color(Color32::WHITE.gamma_multiply(opacity)));
        } else {
            match state.picture(&e.picture) {
                Some(t) => paint::circle_texture(p, cell.shrink(6.0 - 2.0 * h), t.id(), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(opacity)),
                None => widgets::icon(p, cell.center(), icons::SMILEY, 18.0, theme::fg_3()),
            }
        }
        if ready && widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand)) {
            pressed = Some(e.id.clone());
        }
    }
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_opens_and_closes_and_its_grid_holds_every_emoji() {
        let ctx = &egui::Context::default();
        open(ctx, &Friend { id: "usr_pebble".into(), name: "Pebble".into(), ..Default::default() }, Pos2::ZERO);
        assert!(is_open(ctx));
        close(ctx);
        assert!(!is_open(ctx));
        assert_eq!(rows(65), 8);
        assert_eq!(rows(9), 1);
        assert_eq!(rows(0), 0);
    }
}
