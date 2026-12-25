//! The ways in from elsewhere: Home's compact tile, and the card among All tools.

use crate::pages::{Cx, Go};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

/// What it says under its name: how many run, or what it is for while none does.
fn line(cx: &Cx, short: bool) -> (String, bool) {
    match super::on(cx.snap) {
        0 if short => (tr("Alerts, status, invites").into(), false),
        0 => (tr("Alerts, status and invites that run on their own").into(), false),
        n => (super::on_says(n), true),
    }
}

/// Home's tile, in the row of its compact ones.
pub fn home(ui: &mut Ui, cx: &mut Cx, index: usize) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
    tile(ui, cx, index, rect, true);
}

/// The card among All tools, in `rect`.
pub fn tool(ui: &mut Ui, cx: &mut Cx, index: usize, rect: Rect) {
    tile(ui, cx, index, rect, false);
}

fn tile(ui: &mut Ui, cx: &mut Cx, index: usize, rect: Rect, compact: bool) {
    let ctx = ui.ctx().clone();
    let (rect, alpha) = crate::pages::entering(ui, cx, index, rect);
    let id = Id::unique(("automation-tile", compact));
    let resp = ui.interact(rect, id, Sense::click());
    widgets::note_control(&ctx, tr("Automation"), rect, true);
    if widgets::activated(&resp) {
        cx.go = Some(Go::Automation);
    }
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SOFT);
    let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - if compact { 0.01 } else { 0.025 } * press));
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    widgets::frame(&p, r, if compact { 14.0 } else { theme::CARD_RADIUS }, theme::mix(theme::surface(), theme::ink_800(), hover));
    let (says, on) = line(cx, !compact);
    let says = Txt::new(says, if compact { 12.0 } else { 12.5 }).color(if on { theme::accent() } else { theme::fg_3() });
    let color = theme::VIOLET;
    let caret = theme::mix(theme::fg_4(), theme::fg_2(), hover);
    if compact {
        let chip = Rect::from_min_size(pos2(r.left() + 12.0, r.center().y - 16.0), vec2(32.0, 32.0));
        p.rect_filled(chip, theme::radius(10.0), theme::alpha(color, 0.12));
        widgets::icon(&p, chip.center(), icons::MAGIC_WAND, 15.0, color);
        let room = r.right() - 40.0 - chip.right() - 12.0;
        widgets::text_truncated(&p, pos2(chip.right() + 12.0, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(tr("Automation"), 14.0).weight(weight::SEMIBOLD), room);
        widgets::text_truncated(&p, pos2(chip.right() + 12.0, r.center().y + 10.0), Align2::LEFT_CENTER, &says, room);
        widgets::icon(&p, pos2(r.right() - 22.0, r.center().y), icons::CARET_RIGHT, 14.0, caret);
        return;
    }
    // As the cards beside it are laid out (`home/tiles.rs`, `feature`).
    let inset = 24.0;
    let chip = Rect::from_min_size(r.min + vec2(inset, 22.0), vec2(36.0, 36.0));
    p.rect_filled(chip, theme::radius(11.0), theme::alpha(color, 0.12));
    widgets::icon(&p, chip.center(), icons::MAGIC_WAND, 17.0, color);
    let x = r.left() + inset;
    widgets::text_truncated(&p, pos2(x, r.bottom() - 46.0), Align2::LEFT_CENTER, &Txt::new(tr("Automation"), 15.5).weight(weight::SEMIBOLD), r.width() - 2.0 * inset);
    widgets::text_truncated(&p, pos2(x, r.bottom() - 24.0), Align2::LEFT_CENTER, &says, r.width() - 2.0 * inset);
    widgets::icon(&p, pos2(r.right() - inset - 8.0, chip.center().y), icons::CARET_RIGHT, 16.0, caret);
}
