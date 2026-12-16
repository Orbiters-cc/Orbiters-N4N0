//! Quit everything, first press (batch 1218 O10, the owner: "make it extend into a much larger button that will show how far it will close all:
//! VRChat > SteamVR > Virtual Desktop (if active) ... the user can click both time on the same spot quickly to close everything").
//!
//! At rest [`super::Zone::QmQuit`] is the round power button over the wing's outer end. Pressed once, its part grows outwards, away from the menu
//! ([`grown`]): the confirm keeps the round button's spot, with a margin all around it, and the chain of what closes runs beside it, each stage a switch.
//! The second press on the same spot closes what is chosen; with nothing chosen it does nothing and the button stays open. Untouched, it folds back
//! after `ARM_FOR` (6 s), as before. Nothing grows inwards over the caption's beta row: only the margin of [`MARGIN`] past the round button's edge.

use super::{look, measure, Action, Facts, Item, Look};
use crate::parts::quit_all::{Selection, Stage};
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rect, Stroke, Vec2};
use look::Tiles as _;
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};

/// Around the round button's spot, in the zone's units: the second press may land a little off and still confirms.
pub const MARGIN: f32 = 6.0;
/// The confirm: the round button (26) and its margins, then room for its word.
const CONFIRM_W: f32 = 104.0;
const GAP: f32 = 6.0;
const SEP_W: f32 = 16.0;
const PAD: f32 = 5.0;

fn chip_font() -> FontId {
    look::font(12.0, weight::SEMIBOLD)
}

fn confirm_font() -> FontId {
    look::font(12.5, weight::BOLD)
}

/// Program names, never translated.
pub fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Vrchat => "VRChat",
        Stage::SteamVr => "SteamVR",
        Stage::VirtualDesktop => "Virtual Desktop",
    }
}

/// The chain, in the order it closes: Virtual Desktop only while it is active.
pub fn stages(vd_active: bool) -> Vec<Stage> {
    let mut out = vec![Stage::Vrchat, Stage::SteamVr];
    if vd_active {
        out.push(Stage::VirtualDesktop);
    }
    out
}

pub fn chosen(selection: Selection, stage: Stage) -> bool {
    match stage {
        Stage::Vrchat => selection.vrchat,
        Stage::SteamVr => selection.steamvr,
        Stage::VirtualDesktop => selection.virtual_desktop,
    }
}

fn chip_w(stage: Stage) -> f32 {
    (measure(stage_name(stage), &chip_font()) + 36.0).ceil()
}

/// The grown part's size in the zone's units, from the round button's `side`: the confirm, the chain, their gaps.
pub fn size(side: f32, vd_active: bool) -> Vec2 {
    let list = stages(vd_active);
    let chain: f32 = list.iter().map(|s| chip_w(*s)).sum::<f32>() + SEP_W * (list.len() - 1) as f32;
    vec2(CONFIRM_W + GAP + chain + PAD * 2.0, side + MARGIN * 2.0)
}

/// Whether the part is grown now: pressed once and waiting, nothing under way.
pub fn expanded(facts: &Facts) -> bool {
    facts.corner.armed == Some(Action::QuitAll) && !facts.corner.quit.under_way()
}

/// The round button's place grown, `unit` the part's size of a zone unit: outwards from the menu's middle, the round button's spot (with its
/// margin) the confirm's. `outer_right`: the wing lies right of the menu (the right hand holds it).
pub fn grown(rest: Rect, unit: f32, vd_active: bool) -> Rect {
    let size = size(rest.height() / unit, vd_active) * unit;
    let outer_right = rest.center().x >= 0.0;
    let x0 = if outer_right { rest.left() - MARGIN * unit } else { rest.right() + MARGIN * unit - size.x };
    Rect::from_min_size(pos2(x0, rest.center().y - size.y / 2.0), size)
}

/// The confirm in the grown part: at the end where the round button was.
fn confirm_rect(w: f32, h: f32, wing_on_the_left: bool) -> Rect {
    if wing_on_the_left {
        Rect::from_min_max(pos2(w - CONFIRM_W, 0.0), pos2(w, h))
    } else {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(CONFIRM_W, h))
    }
}

/// The grown part's items: the confirm (a press with nothing chosen does nothing, and keeps it open), then each stage's switch.
pub fn items(w: f32, h: f32, facts: &Facts) -> Vec<Item> {
    let confirm = confirm_rect(w, h, facts.wing_on_the_left);
    let any = facts.corner.quit_selection.any();
    let mut out = vec![Item { action: if any { Action::QuitAll } else { Action::Idle }, rect: confirm, look: Look::QuitConfirm }];
    let mut x = if facts.wing_on_the_left { PAD } else { CONFIRM_W + GAP };
    let list = stages(facts.corner.virtual_desktop_active);
    for (i, stage) in list.iter().enumerate() {
        let cw = chip_w(*stage);
        out.push(Item { action: Action::QuitStage(*stage), rect: Rect::from_min_size(pos2(x, PAD), vec2(cw, h - PAD * 2.0)), look: Look::QuitStage(*stage) });
        x += cw + if i + 1 < list.len() { SEP_W } else { 0.0 };
    }
    out
}

/// Under the items: one pill, the danger's edge, and the carets of the chain between the switches.
pub fn backing(p: &Painter, w: f32, h: f32, facts: &Facts) {
    let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
    let radius = look::radius(h / 2.0);
    p.tile_filled(whole, radius, look::tile());
    p.tile_stroke(whole.shrink(0.75), radius, Stroke::new(1.5, theme::DANGER), egui::StrokeKind::Middle);
    let items = items(w, h, facts);
    for pair in items[1..].windows(2) {
        let between = pos2((pair[0].rect.right() + pair[1].rect.left()) / 2.0, h / 2.0);
        widgets::icon(p, between, icons::CARET_RIGHT, 13.0, look::muted());
    }
}

pub fn draw_confirm(p: &Painter, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    let any = facts.corner.quit_selection.any();
    let red = theme::DANGER;
    let inner = rect.shrink(4.0);
    let radius = look::radius(inner.height() / 2.0);
    let (fill, ink) = if !any {
        (look::tile_hover(), look::muted())
    } else if pressed {
        (theme::mix(red, Color32::BLACK, 0.2), Color32::WHITE)
    } else if hovered {
        (theme::mix(red, Color32::WHITE, 0.12), Color32::WHITE)
    } else {
        (red, Color32::WHITE)
    };
    p.tile_filled(inner, radius, fill);
    // The power sign where the round button had it: the eye finds the same spot.
    let sign = if facts.wing_on_the_left { pos2(rect.right() - MARGIN - 13.0, rect.center().y) } else { pos2(rect.left() + MARGIN + 13.0, rect.center().y) };
    widgets::icon(p, sign, icons::POWER, 17.0, ink);
    let word = if any { tr_ctx("quit", "Close") } else { tr("Choose") };
    let font = confirm_font();
    let room = CONFIRM_W - MARGIN - 26.0 - 10.0;
    let left = if facts.wing_on_the_left { rect.left() + 10.0 } else { sign.x + 17.0 };
    p.text(pos2(left, rect.center().y), Align2::LEFT_CENTER, super::fit(p, word, &font, room), font, ink);
}

pub fn draw_stage(p: &Painter, rect: Rect, stage: Stage, facts: &Facts, hovered: bool, pressed: bool) {
    let on = chosen(facts.corner.quit_selection, stage);
    let radius = look::radius(rect.height() / 2.0);
    let red = theme::DANGER;
    let fill = match (on, hovered || pressed) {
        (true, false) => theme::mix(look::tile(), red, 0.32),
        (true, true) => theme::mix(look::tile(), red, 0.45),
        (false, false) => look::tile(),
        (false, true) => look::tile_hover(),
    };
    p.tile_filled(rect, radius, fill);
    if !on {
        p.tile_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, look::muted()), egui::StrokeKind::Inside);
    }
    let lead = pos2(rect.left() + 15.0, rect.center().y);
    widgets::icon(p, lead, if on { icons::CHECK_CIRCLE } else { icons::CIRCLE }, 15.0, if on { Color32::WHITE } else { look::muted() });
    p.text(pos2(lead.x + 12.0, rect.center().y), Align2::LEFT_CENTER, stage_name(stage), chip_font(), if on { look::label() } else { look::muted() });
}

/// What pointing at a stage says.
pub fn stage_caption(stage: Stage, facts: &Facts) -> (String, String) {
    let line = if chosen(facts.corner.quit_selection, stage) { tr("Closes with the rest: press to keep it open") } else { tr("Stays open: press to close it too") };
    (stage_name(stage).to_string(), line.to_string())
}

/// The line while it waits for its second press: what that press closes, in order.
pub fn armed_line(facts: &Facts) -> String {
    let names: Vec<&str> = stages(facts.corner.virtual_desktop_active)
        .into_iter()
        .filter(|s| chosen(facts.corner.quit_selection, *s))
        .map(stage_name)
        .collect();
    if names.is_empty() {
        return tr("Choose what to close").to_string();
    }
    tr("Press again to close: {list}").replace("{list}", &names.join(" › "))
}
