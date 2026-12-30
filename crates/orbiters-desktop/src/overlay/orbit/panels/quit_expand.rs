//! Quit everything, first press (batch 1218 O10, redesigned in batch 1219 item 2: the owner: "I was seeing it more like the circle
//! of the button extends to show more content (also including a cancel button), here it looks very awkward and unbalanced").
//!
//! At rest [`super::Zone::QmQuit`] is the round power button at the wing's outer top corner. Pressed once, its circle extends upwards
//! and inwards into a compact rounded container aligned with the Quick Menu side tiles ([`grown`]): the confirm button keeps the round
//! button's exact spot (with [`MARGIN`] all around it for two-click confirmation on the same spot), a Cancel (`✕`) button sits beside
//! it, and the selectable target toggles stack cleanly above them. Untouched, it folds back after `ARM_FOR` (6 s), as before.

use super::{look, Action, Facts, Item, Look};
use crate::parts::quit_all::{Selection, Stage};
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rect, Stroke, Vec2};
use look::Tiles as _;
use orbiters_i18n::{tr, tr_ctx};
use orbiters_ui::theme::{self, weight};
use orbiters_ui::{icons, widgets};

/// Around the round button's spot, in the zone's units: the second press may land a little off and still confirms.
pub const MARGIN: f32 = 6.0;
/// Quick Menu side tiles width (`524.0 - 362.0`), so the expanded container aligns cleanly with the wing.
const WING_W: f32 = 162.0;
/// Total container width: flush with the wing's inner edge and extending [`MARGIN`] past the circle's outer edge.
const CARD_W: f32 = WING_W + MARGIN;
const PAD: f32 = 8.0;
const STAGE_H: f32 = 26.0;
const STAGE_GAP: f32 = 6.0;
const BOTTOM_GAP: f32 = 8.0;
const CANCEL_SIZE: f32 = 30.0;
const ACTION_GAP: f32 = 6.0;
const CONFIRM_W: f32 = CARD_W - PAD - CANCEL_SIZE - ACTION_GAP;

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

/// What runs on this computer of what can be closed.
pub fn running(snap: &crate::state::Snapshot) -> Selection {
    Selection { vrchat: snap.vrchat.running && !snap.vrchat.remote, steamvr: snap.steamvr.running, virtual_desktop: snap.virtual_desktop_active }
}

/// The same for who sees it in a headset: SteamVR draws it there, whatever the service has read of it yet.
pub fn running_in_headset(snap: &crate::state::Snapshot) -> Selection {
    Selection { steamvr: true, ..running(snap) }
}

/// The chain, in the order it closes: only what runs (batch 1308, the owner: "On the close button confirmation dialog, remove VRChat when it's
/// not running").
pub fn stages(running: Selection) -> Vec<Stage> {
    [Stage::Vrchat, Stage::SteamVr, Stage::VirtualDesktop].into_iter().filter(|stage| running.has(*stage)).collect()
}

/// Whether `size` (in zone units) is the expanded container rather than the resting circle.
pub fn is_grown(size: Vec2) -> bool {
    size.x > super::super::zones::QM_QUIT * 1.5 || size.y > super::super::zones::QM_QUIT * 1.5
}

/// The grown container's size in the zone's units, from the round button's `side`: stacked targets above the confirm + cancel row.
pub fn size(side: f32, running: Selection) -> Vec2 {
    let n = stages(running).len();
    let stages_h = n as f32 * STAGE_H + (n.saturating_sub(1)) as f32 * STAGE_GAP;
    let bottom_h = side + MARGIN * 2.0;
    vec2(CARD_W, PAD + stages_h + BOTTOM_GAP + bottom_h)
}

/// What the second press closes: chosen, and running still.
pub fn chosen(facts: &Facts) -> Selection {
    facts.corner.quit_selection.within(facts.corner.running)
}

/// Whether the part is grown now: pressed once and waiting, nothing under way.
pub fn expanded(facts: &Facts) -> bool {
    facts.corner.armed == Some(Action::QuitAll) && !facts.corner.quit.under_way()
}

/// The round button's place grown, `unit` the part's size of a zone unit: extends upward and inward from the round button's spot,
/// aligned flush with the Quick Menu wing's inner edge and keeping the original circle inside the confirm button's spot.
pub fn grown(rest: Rect, unit: f32, running: Selection) -> Rect {
    let sz = size(rest.height() / unit, running) * unit;
    let outer_right = rest.center().x >= 0.0;
    let x0 = if outer_right { rest.right() + MARGIN * unit - sz.x } else { rest.left() - MARGIN * unit };
    let y1 = rest.bottom() + MARGIN * unit;
    Rect::from_min_size(pos2(x0, y1 - sz.y), sz)
}

fn bottom_h(h: f32, running: Selection) -> f32 {
    let n = stages(running).len();
    let stages_h = n as f32 * STAGE_H + (n.saturating_sub(1)) as f32 * STAGE_GAP;
    (h - PAD - stages_h - BOTTOM_GAP).max(38.0)
}

/// The confirm in the grown container: bottom corner where the round button was.
fn confirm_rect(w: f32, h: f32, bh: f32, wing_on_the_left: bool) -> Rect {
    let top = h - bh;
    if wing_on_the_left {
        Rect::from_min_max(pos2(0.0, top), pos2(CONFIRM_W, h))
    } else {
        Rect::from_min_max(pos2(w - CONFIRM_W, top), pos2(w, h))
    }
}

/// The Cancel button in the grown container: inner side of the bottom row, well clear of the original circle spot.
fn cancel_rect(w: f32, h: f32, bh: f32, wing_on_the_left: bool) -> Rect {
    let cy = h - bh * 0.5;
    let top = cy - CANCEL_SIZE * 0.5;
    let left = if wing_on_the_left { w - PAD - CANCEL_SIZE } else { PAD };
    Rect::from_min_size(pos2(left, top), vec2(CANCEL_SIZE, CANCEL_SIZE))
}

/// The grown container's items: confirm (index 0, over the original circle), Cancel, then each target stage toggle stacked above.
pub fn items(w: f32, h: f32, facts: &Facts) -> Vec<Item> {
    let bh = bottom_h(h, facts.corner.running);
    let confirm = confirm_rect(w, h, bh, facts.wing_on_the_left);
    let cancel = cancel_rect(w, h, bh, facts.wing_on_the_left);
    let any = chosen(facts).any();
    let mut out = vec![
        Item { action: if any { Action::QuitAll } else { Action::Idle }, rect: confirm, look: Look::QuitConfirm },
        Item { action: Action::QuitCancel, rect: cancel, look: Look::QuitCancel },
    ];
    let list = stages(facts.corner.running);
    let mut y = PAD;
    let row_w = w - PAD * 2.0;
    for stage in list {
        out.push(Item {
            action: Action::QuitStage(stage),
            rect: Rect::from_min_size(pos2(PAD, y), vec2(row_w, STAGE_H)),
            look: Look::QuitStage(stage),
        });
        y += STAGE_H + STAGE_GAP;
    }
    out
}

/// Under the items: one balanced rounded container matching the wing's squircle radius, with a subtle divider above the action row.
pub fn backing(p: &Painter, w: f32, h: f32, facts: &Facts) {
    let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
    let radius = look::radius(18.0);
    p.tile_filled(whole, radius, theme::mix(look::opaque(), look::tile(), 0.45));
    p.tile_stroke(whole.shrink(0.75), radius, Stroke::new(1.5, theme::alpha(theme::DANGER, 0.85)), egui::StrokeKind::Middle);
    let bh = bottom_h(h, facts.corner.running);
    let div_y = h - bh - BOTTOM_GAP * 0.5;
    p.line_segment([pos2(PAD, div_y), pos2(w - PAD, div_y)], Stroke::new(1.0, Color32::from_white_alpha(20)));
}

pub fn draw_confirm(p: &Painter, rect: Rect, facts: &Facts, hovered: bool, pressed: bool) {
    let any = chosen(facts).any();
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
    // Keep the power icon on the exact center of the resting circular button so the eye never loses its target.
    let sign = if facts.wing_on_the_left {
        pos2(rect.left() + MARGIN + 13.0, rect.center().y)
    } else {
        pos2(rect.right() - MARGIN - 13.0, rect.center().y)
    };
    widgets::icon(p, sign, icons::POWER, 17.0, ink);
    let word = if any { tr_ctx("quit", "Close") } else { tr("Choose") };
    let font = confirm_font();
    let (left, right) = if facts.wing_on_the_left {
        (sign.x + 12.0, inner.right() - 8.0)
    } else {
        (inner.left() + 8.0, sign.x - 12.0)
    };
    let room = (right - left).max(20.0);
    p.text(pos2((left + right) * 0.5, rect.center().y), Align2::CENTER_CENTER, super::fit(p, word, &font, room), font, ink);
}

pub fn draw_cancel(p: &Painter, rect: Rect, hovered: bool, pressed: bool) {
    let radius = look::radius(rect.height() / 2.0);
    let fill = if pressed {
        look::tile_down()
    } else if hovered {
        look::tile_hover()
    } else {
        theme::mix(look::tile(), Color32::WHITE, 0.06)
    };
    p.tile_filled(rect, radius, fill);
    p.tile_stroke(
        rect.shrink(0.5),
        radius,
        Stroke::new(1.0, Color32::from_white_alpha(if hovered { 64 } else { 28 })),
        egui::StrokeKind::Inside,
    );
    widgets::icon(p, rect.center(), icons::X, 14.0, if hovered || pressed { look::label() } else { look::muted() });
}

pub fn draw_stage(p: &Painter, rect: Rect, stage: Stage, facts: &Facts, hovered: bool, pressed: bool) {
    let on = chosen(facts).has(stage);
    let radius = look::radius(rect.height() / 2.0);
    let red = theme::DANGER;
    let fill = match (on, hovered || pressed) {
        (true, false) => theme::mix(look::tile(), red, 0.30),
        (true, true) => theme::mix(look::tile(), red, 0.44),
        (false, false) => theme::mix(look::tile(), Color32::WHITE, 0.03),
        (false, true) => look::tile_hover(),
    };
    p.tile_filled(rect, radius, fill);
    if !on {
        p.tile_stroke(rect.shrink(0.5), radius, Stroke::new(1.0, Color32::from_white_alpha(36)), egui::StrokeKind::Inside);
    }
    let lead = pos2(rect.left() + 14.0, rect.center().y);
    widgets::icon(p, lead, if on { icons::CHECK_CIRCLE } else { icons::CIRCLE }, 15.0, if on { Color32::WHITE } else { look::muted() });
    let font = chip_font();
    let text_left = lead.x + 12.0;
    let room = (rect.right() - 10.0 - text_left).max(20.0);
    p.text(pos2(text_left, rect.center().y), Align2::LEFT_CENTER, super::fit(p, stage_name(stage), &font, room), font, if on { look::label() } else { look::muted() });
}

/// What pointing at a stage says.
pub fn stage_caption(stage: Stage, facts: &Facts) -> (String, String) {
    let line = if chosen(facts).has(stage) { tr("Closes with the rest: press to keep it open") } else { tr("Stays open: press to close it too") };
    (stage_name(stage).to_string(), line.to_string())
}

/// The line while it waits for its second press: what that press closes, in order.
pub fn armed_line(facts: &Facts) -> String {
    let names: Vec<&str> = stages(chosen(facts)).into_iter().map(stage_name).collect();
    if names.is_empty() {
        return tr("Choose what to close").to_string();
    }
    names.join(" › ")
}
