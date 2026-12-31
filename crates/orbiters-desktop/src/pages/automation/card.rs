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

/// The same in `rect`, among the panels of Home somebody arranged.
pub fn tile_in(ui: &mut Ui, cx: &mut Cx, index: usize, rect: Rect) {
    tile(ui, cx, index, rect, true);
}

/// The card among All tools, in `rect`.
pub fn tool(ui: &mut Ui, cx: &mut Cx, index: usize, rect: Rect) {
    tile(ui, cx, index, rect, false);
}

fn tile(ui: &mut Ui, cx: &mut Cx, index: usize, rect: Rect, compact: bool) {
    let (says, on) = line(cx, !compact);
    let way = Entry { icon: icons::MAGIC_WAND, color: theme::VIOLET, name: tr("Automation"), says, on, dot: false };
    if entry(ui, cx, Id::unique(("automation-tile", compact)), index, rect, compact, &way) {
        cx.go = Some(Go::Automation);
    }
}

/// A way in to a page: its sign in its colour, its name, and a line under it (`on`: in the accent).
pub struct Entry<'a> {
    pub icon: &'static str,
    pub color: egui::Color32,
    pub name: &'a str,
    pub says: String,
    pub on: bool,
    /// A dot that breathes before the line: something goes on just now.
    pub dot: bool,
}

/// It as a tile, a low one or a card; whether it was pressed.
#[allow(clippy::too_many_arguments)]
pub fn entry(ui: &mut Ui, cx: &Cx, id: Id, index: usize, rect: Rect, compact: bool, way: &Entry) -> bool {
    let ctx = ui.ctx().clone();
    let (rect, alpha) = crate::pages::entering(ui, cx, index, rect);
    let resp = ui.interact(rect, id, Sense::click());
    widgets::note_control(&ctx, way.name, rect, true);
    let pressed = widgets::activated(&resp);
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SOFT);
    let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - if compact { 0.01 } else { 0.025 } * press));
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    widgets::frame(&p, r, if compact { 14.0 } else { theme::CARD_RADIUS }, theme::mix(theme::surface(), theme::ink_800(), hover));
    let says = Txt::new(way.says.as_str(), if compact { 12.0 } else { 12.5 }).color(if way.on { theme::accent() } else { theme::fg_3() });
    let color = way.color;
    let caret = theme::mix(theme::fg_4(), theme::fg_2(), hover);
    if compact && r.width() < SMALL {
        small(&p, r, way.icon, color, way.name, hover);
        if way.dot {
            widgets::status_dot(&p, pos2(r.right() - 14.0, r.top() + 14.0), widgets::Tone::Ok, true);
        }
        return pressed;
    }
    let dotted = |x: f32, y: f32| {
        if !way.dot {
            return 0.0;
        }
        widgets::status_dot(&p, pos2(x + 5.0, y), widgets::Tone::Ok, true);
        18.0
    };
    if compact {
        let chip = Rect::from_min_size(pos2(r.left() + 12.0, r.center().y - 16.0), vec2(32.0, 32.0));
        p.rect_filled(chip, theme::radius(10.0), theme::alpha(color, 0.12));
        widgets::icon(&p, chip.center(), way.icon, 15.0, color);
        let room = r.right() - 40.0 - chip.right() - 12.0;
        widgets::text_truncated(&p, pos2(chip.right() + 12.0, r.center().y - 9.0), Align2::LEFT_CENTER, &Txt::new(way.name, 14.0).weight(weight::SEMIBOLD), room);
        let dot = dotted(chip.right() + 12.0, r.center().y + 10.0);
        widgets::text_truncated(&p, pos2(chip.right() + 12.0 + dot, r.center().y + 10.0), Align2::LEFT_CENTER, &says, room - dot);
        widgets::icon(&p, pos2(r.right() - 22.0, r.center().y), icons::CARET_RIGHT, 14.0, caret);
        return pressed;
    }
    // As the cards beside it are laid out (`home/tiles.rs`, `feature`).
    let inset = 24.0;
    let chip = Rect::from_min_size(r.min + vec2(inset, 22.0), vec2(36.0, 36.0));
    p.rect_filled(chip, theme::radius(11.0), theme::alpha(color, 0.12));
    widgets::icon(&p, chip.center(), way.icon, 17.0, color);
    let x = r.left() + inset;
    widgets::text_truncated(&p, pos2(x, r.bottom() - 46.0), Align2::LEFT_CENTER, &Txt::new(way.name, 15.5).weight(weight::SEMIBOLD), r.width() - 2.0 * inset);
    let dot = dotted(x, r.bottom() - 24.0);
    widgets::text_truncated(&p, pos2(x + dot, r.bottom() - 24.0), Align2::LEFT_CENTER, &says, r.width() - 2.0 * inset - dot);
    widgets::icon(&p, pos2(r.right() - inset - 8.0, chip.center().y), icons::CARET_RIGHT, 16.0, caret);
    pressed
}

/// The widest a low tile is only its sign over its name.
pub const SMALL: f32 = 172.0;

/// A low tile too narrow for a line of words: its sign over its name.
pub fn small(p: &egui::Painter, r: Rect, icon: &str, color: egui::Color32, name: &str, hover: f32) {
    widgets::icon(p, pos2(r.center().x, r.center().y - 11.0), icon, 18.0, theme::mix(color, egui::Color32::WHITE, 0.25 * hover));
    let mut words = Txt::new(name, 13.0).weight(weight::SEMIBOLD);
    if p.layout_job(words.job(f32::INFINITY)).size().x > r.width() - 14.0 {
        words = Txt::new(name, 11.5).weight(weight::SEMIBOLD);
    }
    widgets::text_truncated(p, pos2(r.center().x, r.center().y + 12.0), Align2::CENTER_CENTER, &words, r.width() - 14.0);
}
