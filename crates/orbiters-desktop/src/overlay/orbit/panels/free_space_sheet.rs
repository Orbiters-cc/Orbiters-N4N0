//! Free space sheet in the overlay (batch 1212): the same data and actions as Home's Free space modal
//! (`pages/vrchat_cache_card.rs`: `parts::quick_clean`, `parts::move_pictures`), laid out natively for
//! the 1024 x 576 overlay sheet at laser sizes with one scroll area at most.

use super::*;
use crate::controller::vrchat_cache::bytes_said;
use crate::parts::move_pictures::State as MoveState;
use crate::parts::quick_clean::{Choice, State as CleanState, RECORDINGS};
use orbiters_i18n::{mark, tr, tr_n};
use std::path::PathBuf;

pub const TITLE: &str = mark("Free space");
pub const OPEN_WHY: &str = mark("Quick clean and move VRChat's pictures.");

const X: f32 = 24.0;
const BAR_TOP: f32 = 10.0;
const BAR_H: f32 = 44.0;
pub const BODY_TOP: f32 = 66.0;
pub const BODY_BOTTOM: f32 = 496.0;
const FOOT_TOP: f32 = 506.0;
const FOOT_H: f32 = 52.0;
const BODY_W: f32 = 1024.0 - X * 2.0 - 20.0;
const ROW_GAP: f32 = 10.0;
const CAPTURE_H: f32 = 46.0;
const CAPTURE_GAP: f32 = 6.0;
const FOLDER_H: f32 = 52.0;
const FOLDER_GAP: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FreeSpaceTab {
    #[default]
    Clean,
    Move,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreeSpaceBtn {
    SelectAll,
    SelectNone,
    Clean,
    MoveGo,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FreeSpaceFacts {
    pub tab: FreeSpaceTab,
    pub status: crate::parts::quick_clean::Status,
    pub choice: Choice,
    pub captures_open: bool,
    /// Rounded to whole UTC days so `Facts` stays equal across idle turns.
    pub now_day_secs: i64,
    pub picture_move: crate::parts::move_pictures::Status,
    pub picture_folders: Vec<PathBuf>,
    pub move_source: Option<PathBuf>,
    /// How many of VRChat's pictures a press moves, as the service's look found them (none: not looked yet).
    pub move_ready: Option<u64>,
    pub move_choice: Option<usize>,
    pub move_unfinished: bool,
}

/// How long ago `at` was, in days ("today", "3 days ago").
fn age_label(at: i64, now: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    let days = ((now - at) / 86_400).max(0) as u64;
    if days == 0 { tr("today").to_string() } else { tr_n("{count} day ago", "{count} days ago", days) }
}

/// Measured pill width for a button with an optional icon.
fn pill_w(label: &str, size: f32, icon: bool, least: f32) -> f32 {
    let font = look::font(size, weight::SEMIBOLD);
    let pad = if icon { 56.0 } else { 32.0 };
    (measure(label, &font) + pad).ceil().max(least)
}

fn header_rects(fs: &FreeSpaceFacts) -> (Rect, Rect, Option<Rect>, Option<Rect>) {
    let clean_w = pill_w(tr("Quick clean"), 15.5, true, 148.0).min(280.0);
    let move_w = pill_w(tr("Move VRC pics…"), 15.5, true, 168.0).min(300.0);
    let clean_tab = r(X, BAR_TOP, clean_w, BAR_H);
    let move_tab = r(clean_tab.right() + 10.0, BAR_TOP, move_w, BAR_H);
    if fs.tab != FreeSpaceTab::Clean {
        return (clean_tab, move_tab, None, None);
    }
    let none_w = pill_w(tr("None"), 14.5, false, 84.0).min(170.0);
    let all_w = pill_w(tr("Select all"), 14.5, false, 110.0).min(210.0);
    let right = 1024.0 - X;
    let none_r = r(right - none_w, BAR_TOP + 2.0, none_w, BAR_H - 4.0);
    let all_r = r(none_r.left() - 8.0 - all_w, BAR_TOP + 2.0, all_w, BAR_H - 4.0);
    let show_select = all_r.left() >= move_tab.right() + 12.0;
    (clean_tab, move_tab, show_select.then_some(all_r), show_select.then_some(none_r))
}

fn clean_button_rect(fs: &FreeSpaceFacts) -> Rect {
    let total = fs.status.total(&fs.choice, fs.now_day_secs);
    let label = if fs.status.state == CleanState::Cleaning {
        tr("Cleaning…").to_string()
    } else {
        tr!("Clean {size}", size = bytes_said(total))
    };
    let w = pill_w(&label, 17.0, true, 180.0).clamp(180.0, 340.0);
    r(1024.0 - X - w, FOOT_TOP, w, FOOT_H)
}

/// The Move button's words: how many pictures a press moves, as the look found them (review C3).
fn move_label(fs: &FreeSpaceFacts) -> String {
    match (fs.move_source.as_ref(), fs.move_ready) {
        (Some(_), Some(n)) => tr_n("Move {count} picture", "Move {count} pictures", n),
        _ => tr("Move").to_string(),
    }
}

/// Whether a press of Move moves something now.
fn move_can_go(fs: &FreeSpaceFacts) -> bool {
    fs.picture_move.state != MoveState::Moving
        && fs.move_source.is_some()
        && fs.move_ready.is_some_and(|n| n > 0)
        && fs.move_choice.is_some_and(|i| i < fs.picture_folders.len())
}

fn move_button_rect(fs: &FreeSpaceFacts) -> Rect {
    let w = pill_w(&move_label(fs), 17.0, true, 150.0).clamp(150.0, 300.0);
    r(1024.0 - X - w, FOOT_TOP, w, FOOT_H)
}

/// A row's height: a third line for what the last clean did of it, or for why it waits (VRChat's while it runs).
fn row_height(row: &crate::parts::quick_clean::Row, vrchat_running: bool) -> f32 {
    if row.outcome.is_some() || (row.vrchat && vrchat_running) { 94.0 } else { 72.0 }
}

#[derive(Clone, Debug)]
enum CleanEntry {
    Row(usize, Rect),
    CapturesToggle(Rect),
    AgeChips([Rect; 3]),
    Capture(usize, Rect),
}

fn clean_layout(fs: &FreeSpaceFacts) -> (Vec<CleanEntry>, f32) {
    let mut out = Vec::new();
    let mut y = 0.0_f32;
    for (i, row) in fs.status.rows.iter().enumerate() {
        let h = row_height(row, fs.status.vrchat_running);
        out.push(CleanEntry::Row(i, r(X, y, BODY_W, h)));
        y += h + ROW_GAP;
        if row.id == RECORDINGS && !fs.status.captures.is_empty() {
            out.push(CleanEntry::CapturesToggle(r(X + 36.0, y, BODY_W - 36.0, 42.0)));
            y += 42.0 + 8.0;
            if fs.captures_open {
                let chip_x = X + 36.0;
                let gap = 8.0;
                let labels = [tr("Any age"), tr("Older than a week"), tr("Older than a month")];
                let avail = BODY_W - 36.0 - gap * 2.0;
                let mut widths = [
                    pill_w(labels[0], 14.0, false, 110.0),
                    pill_w(labels[1], 14.0, false, 150.0),
                    pill_w(labels[2], 14.0, false, 150.0),
                ];
                let sum: f32 = widths.iter().sum();
                if sum > avail {
                    let k = avail / sum;
                    for w in &mut widths {
                        *w = (*w * k).floor();
                    }
                }
                let r0 = r(chip_x, y, widths[0], 38.0);
                let r1 = r(r0.right() + gap, y, widths[1], 38.0);
                let r2 = r(r1.right() + gap, y, widths[2], 38.0);
                out.push(CleanEntry::AgeChips([r0, r1, r2]));
                y += 38.0 + 8.0;
                for ci in 0..fs.status.captures.len() {
                    out.push(CleanEntry::Capture(ci, r(X + 36.0, y, BODY_W - 36.0, CAPTURE_H)));
                    y += CAPTURE_H + CAPTURE_GAP;
                }
                y += 4.0;
            }
        }
    }
    (out, y)
}

fn move_layout(fs: &FreeSpaceFacts) -> (Vec<(usize, Rect)>, f32, f32) {
    let mut y = 38.0_f32;
    let mut folders = Vec::with_capacity(fs.picture_folders.len());
    for i in 0..fs.picture_folders.len() {
        folders.push((i, r(X, y, BODY_W, FOLDER_H)));
        y += FOLDER_H + FOLDER_GAP;
    }
    if folders.is_empty() {
        y += 58.0;
    }
    let note_y = y + 8.0;
    let total = note_y + 110.0;
    (folders, note_y, total)
}

pub fn content_height(facts: &Facts) -> f32 {
    match facts.free_space.tab {
        FreeSpaceTab::Clean => clean_layout(&facts.free_space).1,
        FreeSpaceTab::Move => move_layout(&facts.free_space).2,
    }
}

pub fn max_scroll(facts: &Facts) -> f32 {
    (content_height(facts) + 8.0 - (BODY_BOTTOM - BODY_TOP)).max(0.0)
}

pub fn row_tops(facts: &Facts) -> Vec<f32> {
    match facts.free_space.tab {
        FreeSpaceTab::Clean => clean_layout(&facts.free_space)
            .0
            .into_iter()
            .filter_map(|e| match e {
                CleanEntry::Row(_, rect) | CleanEntry::CapturesToggle(rect) | CleanEntry::Capture(_, rect) => Some(rect.top()),
                CleanEntry::AgeChips(rects) => Some(rects[0].top()),
            })
            .collect(),
        FreeSpaceTab::Move => move_layout(&facts.free_space).0.into_iter().map(|(_, rect)| rect.top()).collect(),
    }
}

fn visible_rect(rect: Rect, scroll: f32) -> Option<Rect> {
    let moved = rect.translate(vec2(0.0, BODY_TOP - scroll));
    let clip = Rect::from_min_max(pos2(0.0, BODY_TOP), pos2(1024.0, BODY_BOTTOM));
    let cut = moved.intersect(clip);
    (cut.width() > 1.0 && cut.height() > 1.0).then_some(cut)
}

pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let fs = &facts.free_space;
    let mut out = Vec::new();
    let (clean_tab, move_tab, all_r, none_r) = header_rects(fs);
    out.push(Item { action: Action::FreeSpaceTab(FreeSpaceTab::Clean), rect: clean_tab, look: Look::FreeSpaceTab(FreeSpaceTab::Clean) });
    out.push(Item { action: Action::FreeSpaceTab(FreeSpaceTab::Move), rect: move_tab, look: Look::FreeSpaceTab(FreeSpaceTab::Move) });
    let busy = matches!(fs.status.state, CleanState::Measuring | CleanState::Cleaning);
    if let Some(rect) = all_r {
        out.push(Item { action: if busy { Action::Idle } else { Action::FreeSpaceSelectAll }, rect, look: Look::FreeSpaceButton(FreeSpaceBtn::SelectAll) });
    }
    if let Some(rect) = none_r {
        out.push(Item { action: if busy { Action::Idle } else { Action::FreeSpaceSelectNone }, rect, look: Look::FreeSpaceButton(FreeSpaceBtn::SelectNone) });
    }
    match fs.tab {
        FreeSpaceTab::Clean => {
            let (entries, _) = clean_layout(fs);
            for entry in entries {
                match entry {
                    CleanEntry::Row(i, rect) => {
                        if let Some(hit_r) = visible_rect(rect, facts.gallery_scroll) {
                            out.push(Item { action: if busy { Action::Idle } else { Action::FreeSpaceToggleRow(i) }, rect: hit_r, look: Look::FreeSpaceRow(i) });
                        }
                    }
                    CleanEntry::CapturesToggle(rect) => {
                        if let Some(hit_r) = visible_rect(rect, facts.gallery_scroll) {
                            out.push(Item { action: Action::FreeSpaceToggleCaptures, rect: hit_r, look: Look::FreeSpaceCapturesToggle });
                        }
                    }
                    CleanEntry::AgeChips(rects) => {
                        for (days, rect) in [0u32, 7, 30].into_iter().zip(rects) {
                            if let Some(hit_r) = visible_rect(rect, facts.gallery_scroll) {
                                out.push(Item { action: if busy { Action::Idle } else { Action::FreeSpaceAge(days) }, rect: hit_r, look: Look::FreeSpaceAge(days) });
                            }
                        }
                    }
                    CleanEntry::Capture(ci, rect) => {
                        if let Some(hit_r) = visible_rect(rect, facts.gallery_scroll) {
                            out.push(Item { action: if busy { Action::Idle } else { Action::FreeSpaceToggleCapture(ci) }, rect: hit_r, look: Look::FreeSpaceCapture(ci) });
                        }
                    }
                }
            }
            let total = fs.status.total(&fs.choice, fs.now_day_secs);
            out.push(Item {
                action: if !busy && total > 0 { Action::FreeSpaceClean } else { Action::Idle },
                rect: clean_button_rect(fs),
                look: Look::FreeSpaceButton(FreeSpaceBtn::Clean),
            });
        }
        FreeSpaceTab::Move => {
            let moving = fs.picture_move.state == MoveState::Moving;
            let (folders, _, _) = move_layout(fs);
            for (i, rect) in folders {
                if let Some(hit_r) = visible_rect(rect, facts.gallery_scroll) {
                    out.push(Item { action: if moving { Action::Idle } else { Action::FreeSpaceMovePick(i) }, rect: hit_r, look: Look::FreeSpaceFolder(i) });
                }
            }
            let can_go = move_can_go(fs);
            out.push(Item {
                action: if can_go { Action::FreeSpaceMoveGo } else { Action::Idle },
                rect: move_button_rect(fs),
                look: Look::FreeSpaceButton(FreeSpaceBtn::MoveGo),
            });
        }
    }
    out
}

fn draw_tick(p: &Painter, center: Pos2, side: f32, on: bool, hovered: bool, dimmed: bool) {
    let rect = Rect::from_center_size(center, Vec2::splat(side));
    let radius = look::radius(6.0);
    let alpha = if dimmed { 0.4 } else { 1.0 };
    if on {
        let fill = if hovered { theme::mix(look::accent(), Color32::WHITE, 0.14) } else { look::accent() };
        p.tile_filled(rect, radius, theme::alpha(fill, alpha));
        widgets::icon(p, rect.center(), icons::CHECK, side * 0.65, theme::alpha(look::on_accent(), alpha));
    } else {
        p.tile_stroke(
            rect,
            radius,
            Stroke::new(2.0, theme::alpha(if hovered { look::label() } else { look::muted() }, alpha)),
            egui::StrokeKind::Inside,
        );
    }
}

pub(super) fn draw_page(p: &Painter, facts: &Facts, hover: Option<usize>, pressed: Option<usize>) {
    let fs = &facts.free_space;
    let items = sheet_items(Sheet::FreeSpace, facts);
    let is_hovered = |look: Look| hover.and_then(|i| items.get(i)).is_some_and(|it| it.look == look);
    let is_pressed = |look: Look| pressed.and_then(|i| items.get(i)).is_some_and(|it| it.look == look);

    // Header divider and footer divider.
    p.line_segment([pos2(X, BODY_TOP - 6.0), pos2(1024.0 - X, BODY_TOP - 6.0)], Stroke::new(1.0, Color32::from_white_alpha(24)));
    p.line_segment([pos2(X, BODY_BOTTOM + 4.0), pos2(1024.0 - X, BODY_BOTTOM + 4.0)], Stroke::new(1.0, Color32::from_white_alpha(24)));

    // Header controls.
    let (clean_tab, move_tab, all_r, none_r) = header_rects(fs);
    for (tab, rect, icon, label) in [
        (FreeSpaceTab::Clean, clean_tab, icons::BROOM, tr("Quick clean")),
        (FreeSpaceTab::Move, move_tab, icons::FOLDER_OPEN, tr("Move VRC pics…")),
    ] {
        let on = fs.tab == tab;
        let hov = is_hovered(Look::FreeSpaceTab(tab));
        let prs = is_pressed(Look::FreeSpaceTab(tab));
        let fill = if on {
            theme::alpha(look::accent(), 0.24)
        } else if prs {
            look::tile_down()
        } else if hov {
            look::tile_hover()
        } else {
            look::tile()
        };
        let rad = look::radius(rect.height() / 2.0);
        p.tile_filled(rect, rad, fill);
        if on {
            p.tile_stroke(rect.shrink(0.5), rad, Stroke::new(1.5, theme::alpha(look::accent(), 0.7)), egui::StrokeKind::Inside);
        }
        let ink = if on { look::label() } else { look::muted() };
        let font = look::font(15.5, if on { weight::BOLD } else { weight::SEMIBOLD });
        let text = fit(p, label, &font, rect.width() - 48.0);
        let tw = p.layout_no_wrap(text.clone(), font.clone(), ink).size().x;
        let start = rect.center().x - (tw + 26.0) / 2.0;
        widgets::icon(p, pos2(start + 9.0, rect.center().y), icon, 18.0, if on { look::accent() } else { ink });
        p.text(pos2(start + 26.0, rect.center().y), Align2::LEFT_CENTER, text, font, ink);
    }
    let busy = matches!(fs.status.state, CleanState::Measuring | CleanState::Cleaning);
    for (opt_r, btn, label) in [
        (all_r, FreeSpaceBtn::SelectAll, tr("Select all")),
        (none_r, FreeSpaceBtn::SelectNone, tr("None")),
    ] {
        if let Some(rect) = opt_r {
            let hov = !busy && is_hovered(Look::FreeSpaceButton(btn));
            let prs = !busy && is_pressed(Look::FreeSpaceButton(btn));
            let fill = if prs { look::tile_down() } else if hov { look::tile_hover() } else { look::tile() };
            p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
            let font = look::font(14.5, weight::SEMIBOLD);
            let ink = if busy { look::muted() } else { look::label() };
            p.text(rect.center(), Align2::CENTER_CENTER, fit(p, label, &font, rect.width() - 20.0), font, ink);
        }
    }

    // Clipped scrollable body (one scroll area).
    let clip = Rect::from_min_max(pos2(0.0, BODY_TOP), pos2(1024.0, BODY_BOTTOM));
    let bp = p.with_clip_rect(p.clip_rect().intersect(clip));
    match fs.tab {
        FreeSpaceTab::Clean => {
            if fs.status.rows.is_empty() {
                let msg = if fs.status.state == CleanState::Measured {
                    tr!("Clean {size}", size = bytes_said(0))
                } else {
                    tr("Measuring…").to_string()
                };
                bp.text(pos2(X + 12.0, BODY_TOP + 36.0), Align2::LEFT_CENTER, msg, look::font(17.0, weight::MEDIUM), look::muted());
            } else {
                let (entries, _) = clean_layout(fs);
                for entry in entries {
                    match entry {
                        CleanEntry::Row(i, rect) => {
                            let rect = rect.translate(vec2(0.0, BODY_TOP - facts.gallery_scroll));
                            if rect.bottom() < BODY_TOP || rect.top() > BODY_BOTTOM {
                                continue;
                            }
                            let row = &fs.status.rows[i];
                            let on = fs.choice.ticked.contains(&row.id);
                            let waits = row.vrchat && fs.status.vrchat_running;
                            let hov = !busy && is_hovered(Look::FreeSpaceRow(i));
                            let prs = !busy && is_pressed(Look::FreeSpaceRow(i));
                            tile_back(&bp, rect, hov, prs, on && !waits);
                            draw_tick(&bp, pos2(rect.left() + 26.0, rect.top() + 28.0), 24.0, on, hov, false);
                            // Its size as measured now, VRChat's too while it runs (batch 1214: it follows what VRChat downloads as
                            // people arrive); that it waits for VRChat to close is said under its cost.
                            let size_text = {
                                let bytes = if row.id == RECORDINGS {
                                    fs.status.chosen_captures(&fs.choice, fs.now_day_secs).map(|c| c.bytes).sum()
                                } else {
                                    row.bytes
                                };
                                bytes_said(bytes)
                            };
                            let size_font = look::font(17.0, weight::BOLD);
                            let size_ink = if on && !waits { look::label() } else { look::muted() };
                            let size_w = bp.layout_no_wrap(size_text.clone(), size_font.clone(), size_ink).size().x.min(280.0);
                            bp.text(pos2(rect.right() - 18.0, rect.top() + 26.0), Align2::RIGHT_CENTER, fit(&bp, &size_text, &size_font, 280.0), size_font, size_ink);
                            let title_font = look::font(17.0, weight::SEMIBOLD);
                            let title_room = (rect.width() - 56.0 - size_w - 28.0).max(80.0);
                            bp.text(pos2(rect.left() + 52.0, rect.top() + 26.0), Align2::LEFT_CENTER, fit(&bp, tr(&row.title), &title_font, title_room), title_font, if on { look::label() } else { look::muted() });
                            let cost_font = look::font(14.0, weight::REGULAR);
                            bp.text(pos2(rect.left() + 52.0, rect.top() + 52.0), Align2::LEFT_CENTER, fit(&bp, tr(&row.cost), &cost_font, rect.width() - 70.0), cost_font, look::muted());
                            if let Some(o) = &row.outcome {
                                let out_font = look::font(14.0, weight::SEMIBOLD);
                                let out_ink = if o.whole { look::accent() } else { theme::WARN };
                                bp.text(pos2(rect.left() + 52.0, rect.top() + 76.0), Align2::LEFT_CENTER, fit(&bp, &o.said, &out_font, rect.width() - 70.0), out_font, out_ink);
                            } else if waits {
                                let wait_font = look::font(14.0, weight::SEMIBOLD);
                                bp.text(pos2(rect.left() + 52.0, rect.top() + 76.0), Align2::LEFT_CENTER, fit(&bp, tr("Waits for VRChat to close"), &wait_font, rect.width() - 70.0), wait_font, theme::WARN);
                            }
                        }
                        CleanEntry::CapturesToggle(rect) => {
                            let rect = rect.translate(vec2(0.0, BODY_TOP - facts.gallery_scroll));
                            if rect.bottom() < BODY_TOP || rect.top() > BODY_BOTTOM {
                                continue;
                            }
                            let hov = is_hovered(Look::FreeSpaceCapturesToggle);
                            let prs = is_pressed(Look::FreeSpaceCapturesToggle);
                            tile_back(&bp, rect, hov, prs, false);
                            let count = fs.status.chosen_captures(&fs.choice, fs.now_day_secs).count();
                            let words = if fs.captures_open { tr("Hide the captures") } else { tr("Choose captures") };
                            let icon = if fs.captures_open { icons::CARET_UP } else { icons::CARET_DOWN };
                            widgets::icon(&bp, pos2(rect.left() + 20.0, rect.center().y), icon, 16.0, look::label());
                            let font = look::font(15.0, weight::SEMIBOLD);
                            let chosen = tr_n("{count} capture chosen", "{count} captures chosen", count as u64);
                            let cw = bp.layout_no_wrap(chosen.clone(), look::font(14.0, weight::MEDIUM), look::muted()).size().x;
                            bp.text(pos2(rect.left() + 38.0, rect.center().y), Align2::LEFT_CENTER, fit(&bp, words, &font, (rect.width() - cw - 68.0).max(80.0)), font, look::label());
                            bp.text(pos2(rect.right() - 16.0, rect.center().y), Align2::RIGHT_CENTER, chosen, look::font(14.0, weight::MEDIUM), look::muted());
                        }
                        CleanEntry::AgeChips(rects) => {
                            let opts = [(0u32, tr("Any age")), (7u32, tr("Older than a week")), (30u32, tr("Older than a month"))];
                            for ((days, label), rect) in opts.into_iter().zip(rects) {
                                let rect = rect.translate(vec2(0.0, BODY_TOP - facts.gallery_scroll));
                                if rect.bottom() < BODY_TOP || rect.top() > BODY_BOTTOM {
                                    continue;
                                }
                                let on = fs.choice.age_days == days;
                                let hov = !busy && is_hovered(Look::FreeSpaceAge(days));
                                let prs = !busy && is_pressed(Look::FreeSpaceAge(days));
                                let rad = look::radius(rect.height() / 2.0);
                                let fill = if on {
                                    theme::alpha(look::accent(), 0.25)
                                } else if prs {
                                    look::tile_down()
                                } else if hov {
                                    look::tile_hover()
                                } else {
                                    look::tile()
                                };
                                bp.tile_filled(rect, rad, fill);
                                if on {
                                    bp.tile_stroke(rect.shrink(0.5), rad, Stroke::new(1.5, theme::alpha(look::accent(), 0.75)), egui::StrokeKind::Inside);
                                }
                                let font = look::font(14.0, if on { weight::BOLD } else { weight::MEDIUM });
                                bp.text(rect.center(), Align2::CENTER_CENTER, fit(&bp, label, &font, rect.width() - 16.0), font, if on { look::label() } else { look::muted() });
                            }
                        }
                        CleanEntry::Capture(ci, rect) => {
                            let rect = rect.translate(vec2(0.0, BODY_TOP - facts.gallery_scroll));
                            if rect.bottom() < BODY_TOP || rect.top() > BODY_BOTTOM {
                                continue;
                            }
                            let c = &fs.status.captures[ci];
                            let chosen = !c.kept;
                            let fits = c.older_than(fs.choice.age_days, fs.now_day_secs);
                            let hov = !busy && is_hovered(Look::FreeSpaceCapture(ci));
                            let prs = !busy && is_pressed(Look::FreeSpaceCapture(ci));
                            tile_back(&bp, rect, hov, prs, false);
                            draw_tick(&bp, pos2(rect.left() + 24.0, rect.center().y), 20.0, chosen, hov, chosen && !fits);
                            let size_s = bytes_said(c.bytes);
                            let when_s = age_label(c.made_at, fs.now_day_secs);
                            let small = look::font(14.0, weight::MEDIUM);
                            bp.text(pos2(rect.right() - 16.0, rect.center().y), Align2::RIGHT_CENTER, &size_s, small.clone(), look::muted());
                            bp.text(pos2(rect.right() - 114.0, rect.center().y), Align2::RIGHT_CENTER, &when_s, small, look::muted());
                            let ink = if chosen && fits { look::label() } else { look::muted() };
                            let tfont = look::font(15.0, weight::MEDIUM);
                            bp.text(pos2(rect.left() + 48.0, rect.center().y), Align2::LEFT_CENTER, fit(&bp, &c.title, &tfont, (rect.width() - 250.0).max(80.0)), tfont, ink);
                        }
                    }
                }
            }
            // Footer: status/warning on left, Clean button on right.
            let btn = clean_button_rect(fs);
            let total = fs.status.total(&fs.choice, fs.now_day_secs);
            let estimate = fs.status.estimate(&fs.choice, fs.now_day_secs);
            let vrchat_waits = fs.status.vrchat_running && fs.status.rows.iter().any(|r| r.vrchat && fs.choice.ticked.contains(&r.id));
            let foot_room = (btn.left() - X - 16.0).max(80.0);
            let progress = fs.status.progress();
            if let (true, Some(fraction)) = (vrchat_waits, progress) {
                // Review C7: in a world the default choice (VRChat's downloads and the recordings) cleans the recordings while VRChat's
                // rows wait: both are said, the wait above, the clean's progress below it, as the window's dialog does.
                let wf = look::font(14.5, weight::SEMIBOLD);
                bp_or_foot(p, pos2(X, FOOT_TOP + 12.0), tr("VRChat is running: its rows are left until it is closed."), wf, theme::WARN, foot_room);
                let sf = look::font(14.5, weight::MEDIUM);
                let words = crate::controller::vrchat_cache::cleaning_words(&fs.status);
                let words_w = (measure(&words, &sf) + 12.0).min(foot_room * 0.55);
                bp_or_foot(p, pos2(X, FOOT_TOP + 38.0), &words, sf, look::label(), words_w - 12.0);
                let track = r(X + words_w, FOOT_TOP + 34.0, (foot_room - words_w).max(24.0), 8.0);
                p.tile_filled(track, look::radius(4.0), look::tile());
                if fraction > 0.0 {
                    p.tile_filled(r(track.left(), track.top(), (track.width() * fraction).max(8.0), 8.0), look::radius(4.0), look::accent());
                }
            } else if vrchat_waits {
                let wf = look::font(14.5, weight::SEMIBOLD);
                bp_or_foot(p, pos2(X, FOOT_TOP + 14.0), tr("VRChat is running: its rows are left until it is closed."), wf, theme::WARN, foot_room);
                let line = fs.status.said.clone().unwrap_or_else(|| tr!("{size} to free with your choice", size = bytes_said(estimate)));
                let sf = look::font(14.5, weight::MEDIUM);
                bp_or_foot(p, pos2(X, FOOT_TOP + 38.0), &line, sf, if fs.status.cleaned { look::accent() } else { look::muted() }, foot_room);
            } else if let Some(fraction) = progress {
                // Batch 1214 (the owner: "a progress bar while cleaning"): what it freed so far, of what it set out to free, over its bar.
                let sf = look::font(15.0, weight::MEDIUM);
                bp_or_foot(p, pos2(X, FOOT_TOP + 14.0), &crate::controller::vrchat_cache::cleaning_words(&fs.status), sf, look::label(), foot_room);
                let track = r(X, FOOT_TOP + 34.0, foot_room, 8.0);
                p.tile_filled(track, look::radius(4.0), look::tile());
                if fraction > 0.0 {
                    p.tile_filled(r(X, FOOT_TOP + 34.0, (foot_room * fraction).max(8.0), 8.0), look::radius(4.0), look::accent());
                }
            } else {
                let line = match fs.status.state {
                    CleanState::Unknown | CleanState::Measuring => tr("Measuring…").to_string(),
                    CleanState::Cleaning => tr("Cleaning…").to_string(),
                    CleanState::Measured => fs.status.said.clone().unwrap_or_else(|| tr!("{size} to free with your choice", size = bytes_said(estimate))),
                };
                let sf = look::font(16.0, weight::MEDIUM);
                bp_or_foot(p, pos2(X, FOOT_TOP + FOOT_H / 2.0), &line, sf, if fs.status.cleaned { look::accent() } else { look::label() }, foot_room);
            }
            let enabled = !busy && total > 0;
            let hov = enabled && is_hovered(Look::FreeSpaceButton(FreeSpaceBtn::Clean));
            let prs = enabled && is_pressed(Look::FreeSpaceButton(FreeSpaceBtn::Clean));
            let rad = look::radius(btn.height() / 2.0);
            let (fill, ink) = if !enabled {
                (look::tile(), look::muted())
            } else if prs {
                (theme::mix(theme::DANGER, Color32::BLACK, 0.2), Color32::WHITE)
            } else if hov {
                (theme::mix(theme::DANGER, Color32::WHITE, 0.14), Color32::WHITE)
            } else {
                (theme::DANGER, Color32::WHITE)
            };
            p.tile_filled(btn, rad, fill);
            let label = if fs.status.state == CleanState::Cleaning {
                tr("Cleaning…").to_string()
            } else {
                tr!("Clean {size}", size = bytes_said(total))
            };
            let font = look::font(17.0, weight::BOLD);
            let text = fit(p, &label, &font, btn.width() - 52.0);
            let tw = p.layout_no_wrap(text.clone(), font.clone(), ink).size().x;
            let start = btn.center().x - (tw + 28.0) / 2.0;
            widgets::icon(p, pos2(start + 10.0, btn.center().y), icons::TRASH, 20.0, ink);
            p.text(pos2(start + 28.0, btn.center().y), Align2::LEFT_CENTER, text, font, ink);
        }
        FreeSpaceTab::Move => {
            let moving = fs.picture_move.state == MoveState::Moving;
            let from = match (fs.move_source.as_ref(), fs.move_ready) {
                (Some(s), _) => tr!("From {folder}", folder = s.display()),
                // Not looked at yet (the service looks in the background as Move opens).
                (None, None) => tr("Measuring…").to_string(),
                (None, Some(_)) => tr("VRChat's picture folder was not found on this computer.").to_string(),
            };
            let top_y = BODY_TOP - facts.gallery_scroll;
            bp.text(pos2(X, top_y + 16.0), Align2::LEFT_CENTER, fit(&bp, &from, &look::font(15.0, weight::MEDIUM), BODY_W), look::font(15.0, weight::MEDIUM), look::muted());
            let (folders, note_y, _) = move_layout(fs);
            if folders.is_empty() {
                let msg = tr("Add a picture folder in Photos & captures on your computer to move VRChat's pictures from here.");
                let job = egui::text::LayoutJob::simple(msg.to_string(), look::font(15.0, weight::MEDIUM), look::muted(), BODY_W);
                bp.galley(pos2(X, top_y + 44.0), bp.layout_job(job), look::muted());
            } else {
                for (i, rect) in folders {
                    let rect = rect.translate(vec2(0.0, BODY_TOP - facts.gallery_scroll));
                    if rect.bottom() < BODY_TOP || rect.top() > BODY_BOTTOM {
                        continue;
                    }
                    let on = fs.move_choice == Some(i);
                    let hov = !moving && is_hovered(Look::FreeSpaceFolder(i));
                    let prs = !moving && is_pressed(Look::FreeSpaceFolder(i));
                    tile_back(&bp, rect, hov, prs, on);
                    widgets::icon(&bp, pos2(rect.left() + 24.0, rect.center().y), if on { icons::CHECK } else { icons::FOLDER_OPEN }, 20.0, if on { look::accent() } else { look::muted() });
                    let path_s = fs.picture_folders[i].display().to_string();
                    let font = look::font(16.0, if on { weight::SEMIBOLD } else { weight::MEDIUM });
                    bp.text(pos2(rect.left() + 50.0, rect.center().y), Align2::LEFT_CENTER, fit(&bp, &path_s, &font, rect.width() - 68.0), font, look::label());
                }
            }
            let ny = top_y + note_y;
            let note = tr("Each picture is copied, checked, then removed from VRChat's folder: none is ever deleted or replaced. A name already taken keeps both.");
            let job = egui::text::LayoutJob::simple(note.to_string(), look::font(14.5, weight::REGULAR), look::muted(), BODY_W);
            let galley = bp.layout_job(job);
            let nh = galley.size().y;
            bp.galley(pos2(X, ny), galley, look::muted());
            let sy = ny + nh + 12.0;
            if moving && fs.picture_move.total > 0 {
                let frac = (fs.picture_move.done as f32 / fs.picture_move.total as f32).clamp(0.0, 1.0);
                let track = r(X, sy, BODY_W, 10.0);
                bp.tile_filled(track, look::radius(5.0), look::tile());
                if frac > 0.0 {
                    bp.tile_filled(r(X, sy, (BODY_W * frac).max(10.0), 10.0), look::radius(5.0), look::accent());
                }
                let prog = tr!("{done} of {total}", done = fs.picture_move.done, total = fs.picture_move.total);
                bp.text(pos2(X, sy + 24.0), Align2::LEFT_CENTER, prog, look::font(14.5, weight::MEDIUM), look::label());
            } else if let Some(said) = &fs.picture_move.said {
                bp.text(pos2(X, sy + 10.0), Align2::LEFT_CENTER, fit(&bp, said, &look::font(15.0, weight::MEDIUM), BODY_W), look::font(15.0, weight::MEDIUM), look::label());
            } else if fs.move_unfinished {
                bp.text(pos2(X, sy + 10.0), Align2::LEFT_CENTER, fit(&bp, tr("An earlier move stopped before it finished: Move finishes it."), &look::font(15.0, weight::SEMIBOLD), BODY_W), look::font(15.0, weight::SEMIBOLD), theme::WARN);
            }
            // Footer: Move button.
            let btn = move_button_rect(fs);
            let can_go = move_can_go(fs);
            let hov = can_go && is_hovered(Look::FreeSpaceButton(FreeSpaceBtn::MoveGo));
            let prs = can_go && is_pressed(Look::FreeSpaceButton(FreeSpaceBtn::MoveGo));
            let rad = look::radius(btn.height() / 2.0);
            let (fill, ink) = if !can_go {
                (look::tile(), look::muted())
            } else if prs {
                (theme::mix(look::accent(), Color32::BLACK, 0.2), look::on_accent())
            } else if hov {
                (theme::mix(look::accent(), Color32::WHITE, 0.14), look::on_accent())
            } else {
                (look::accent(), look::on_accent())
            };
            p.tile_filled(btn, rad, fill);
            let font = look::font(17.0, weight::BOLD);
            let text = fit(p, &move_label(fs), &font, btn.width() - 52.0);
            let tw = p.layout_no_wrap(text.clone(), font.clone(), ink).size().x;
            let start = btn.center().x - (tw + 28.0) / 2.0;
            widgets::icon(p, pos2(start + 10.0, btn.center().y), icons::FOLDER_OPEN, 20.0, ink);
            p.text(pos2(start + 28.0, btn.center().y), Align2::LEFT_CENTER, text, font, ink);
        }
    }
}

fn bp_or_foot(p: &Painter, at: Pos2, text: &str, font: FontId, ink: Color32, room: f32) {
    p.text(at, Align2::LEFT_CENTER, fit(p, text, &font, room), font, ink);
}

pub fn caption(action: Action, facts: &Facts) -> Option<(String, String)> {
    Some(match action {
        Action::FreeSpace => {
            let line = if facts.free_space_bytes > 0 {
                tr!("{size} to free with your choice", size = bytes_said(facts.free_space_bytes))
            } else {
                tr(OPEN_WHY).to_string()
            };
            (tr(TITLE).into(), line)
        }
        Action::FreeSpaceClean => (tr("Quick clean").into(), tr("Clean the chosen items.").into()),
        Action::FreeSpaceMoveGo => (tr("Move VRChat's pictures").into(), tr("Moves VRChat's pictures to another folder: none is ever deleted").into()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::quick_clean::{Capture, Row, Status};

    #[test]
    fn its_items_stay_in_the_sheet_and_never_overlap() {
        let now = 100 * 86_400;
        let status = Status {
            state: CleanState::Measured,
            cache_plan: 1,
            rows: vec![
                Row { id: "vrchat-downloads".into(), title: "VRChat downloads".into(), cost: "Worlds and avatars download again as you visit.".into(), bytes: 4_200_000_000, default_on: true, vrchat: true, outcome: None },
                Row { id: RECORDINGS.into(), title: "3D capture recordings".into(), cost: "Reconstructed 3D captures stay.".into(), bytes: 1_800_000_000, default_on: true, vrchat: false, outcome: None },
                Row { id: "old-logs".into(), title: "Old logs".into(), cost: "Recent logs stay.".into(), bytes: 120_000_000, default_on: false, vrchat: false, outcome: None },
            ],
            captures: vec![
                Capture { dir: PathBuf::from("c1"), title: "Sunset Rooftop".into(), bytes: 900_000_000, kept: false, made_at: now - 2 * 86_400 },
                Capture { dir: PathBuf::from("c2"), title: "Forest Cabin".into(), bytes: 900_000_000, kept: false, made_at: now - 40 * 86_400 },
            ],
            vrchat_running: false,
            said: None,
            cleaned: false,
            ..Default::default()
        };
        let choice = status.default_choice();
        for tab in [FreeSpaceTab::Clean, FreeSpaceTab::Move] {
            for captures_open in [false, true] {
                let facts = Facts {
                    sheet: Some(Sheet::FreeSpace),
                    free_space: FreeSpaceFacts {
                        tab,
                        status: status.clone(),
                        choice: choice.clone(),
                        captures_open,
                        now_day_secs: now,
                        picture_folders: vec![PathBuf::from("D:/VRChat Pictures"), PathBuf::from("E:/Archive")],
                        move_source: Some(PathBuf::from("C:/Users/Test/Pictures/VRChat")),
                        move_ready: Some(1_234),
                        move_choice: Some(0),
                        ..Default::default()
                    },
                    ..Facts::default()
                };
                let list = items(&facts);
                for (i, a) in list.iter().enumerate() {
                    assert!(a.rect.left() >= 0.0 && a.rect.right() <= 1024.0 && a.rect.top() >= 0.0 && a.rect.bottom() <= 576.0, "{tab:?} {captures_open}: out of bounds {:?}", a.rect);
                    for b in &list[i + 1..] {
                        assert!(!a.rect.intersects(b.rect), "{tab:?} {captures_open}: {:?} overlaps {:?}", a.look, b.look);
                    }
                }
            }
        }
    }
}
