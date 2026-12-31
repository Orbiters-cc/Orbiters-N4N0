//! Home's Free space tile (batch 1201 C round 4, Enzo: "make the cleaning tile smaller … a 'quick clean' … and a button 'move vrc
//! pics..'"): one compact row under N4N0's features, the size Quick clean frees and its two actions; their details open on demand
//! in a dialog over the page (never a scroll area inside the page's).
//!
//! Quick clean (controller/quick_clean.rs): a checklist (round 6) of VRChat's caches, the recordings of 3D captures already
//! reconstructed (chosen one by one or by age) and Orbiters' own caches, each with its size and what removing it costs; one
//! confirming press, and each row's result after. Move VRC pics (controller/move_pictures.rs): VRChat's pictures to a folder of
//! Photos & captures or another one; nothing of VRChat's pictures is ever deleted from here.

use super::Cx;
use crate::controller::vrchat_cache::{bytes_said, cleaning_words};
use crate::parts::move_pictures::State as MoveState;
use crate::parts::quick_clean::{Ask, Choice, State, RECORDINGS};
use egui::{pos2, vec2, Align2, CursorIcon, Id, Rect, Sense, Stroke, Ui};
use orbiters_core::locks::Locked as _;
use orbiters_i18n::{tr, tr_n};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Size, Variant};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Which dialog is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Dialog {
    #[default]
    None,
    Clean,
    Move,
}

fn dialog_id() -> Id {
    Id::unique("home-free-space-dialog")
}

fn title_popup_id() -> Id {
    Id::unique("title-free-space-popup")
}

fn title_popup_open_id() -> Id {
    title_popup_id().with("open")
}

fn title_popup_anchor_id() -> Id {
    title_popup_id().with("anchor")
}

/// Triggers the one-time Quick clean measurement when its state is still unknown.
pub fn ensure_measured(ctx: &egui::Context, ctl: &crate::backend::Ctl, status: &crate::parts::quick_clean::Status) {
    let asked = Id::unique("home-quick-clean-asked");
    if status.state == State::Unknown && !ctx.data(|d| d.get_temp::<bool>(asked).unwrap_or(false)) {
        ctx.data_mut(|d| d.insert_temp(asked, true));
        ctl.quick_clean(Ask::Measure);
    }
    // While the window shows the sizes, they are measured again (every two seconds an ask holds them up: batch 1215).
    if crate::win_cover::is_shown(ctx) {
        let id = Id::new("quick-clean-watch-asked");
        let now = ctx.input(|i| i.time);
        if ctx.data(|d| d.get_temp::<f64>(id)).is_none_or(|t| now - t >= 2.0 || now < t) {
            ctx.data_mut(|d| d.insert_temp(id, now));
            ctl.watch_quick_clean();
        }
    }
}

/// The person's choice: theirs from the settings, else the rows ticked by default.
fn choice_from(snap: &crate::state::Snapshot, status: &crate::parts::quick_clean::Status) -> Choice {
    snap.settings.quick_clean_choice.clone().unwrap_or_else(|| status.default_choice())
}

/// Short amount string shown in the title bar shortcut when there is something to free (same number as Home's card): the live
/// estimate, VRChat's downloads counted while it runs (batch 1214).
pub fn short_amount(snap: &crate::state::Snapshot) -> Option<String> {
    let status = &snap.quick_clean;
    if status.state != State::Measured {
        return None;
    }
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let total = status.estimate(&choice_from(snap, status), now);
    (total > 0).then(|| bytes_said(total))
}


/// The clean's bar in `rect`: its track, and what it freed so far, sprung between the steps it hears (batch 1214).
fn clean_bar(ctx: &egui::Context, p: &egui::Painter, rect: Rect, id: Id, fraction: f32) {
    let radius = theme::radius(rect.height() * 0.5);
    p.rect_filled(rect, radius, theme::white(0.07));
    let f = anim::spring_from(ctx, id, [0.0], [fraction.clamp(0.0, 1.0)], Spring::SOFT)[0].clamp(0.0, 1.0);
    if f > 0.001 {
        p.rect_filled(Rect::from_min_size(rect.min, vec2((rect.width() * f).max(rect.height()), rect.height())), radius, theme::accent());
    }
}

/// Where the title bar's Free space shortcut sits when there is room, or `None` when the bar is too narrow.
/// Never overlaps the assistant bar (or forces it to shrink/collapse) or the right-hand controls, and leaves a clear drag gap.
pub fn shortcut_rect(title_rect: Rect, base_strip: &crate::chat_bar::layout::Strip, right_edge: f32, wanted_w: f32) -> Option<Rect> {
    if !matches!(base_strip.bar, crate::chat_bar::layout::Bar::Full(_)) {
        return None;
    }
    const RIGHT_GAP: f32 = 8.0;
    const MIN_DRAG_GAP: f32 = 20.0;
    let right = right_edge - RIGHT_GAP;
    let left = right - wanted_w;
    let min_left = base_strip.bar.rect().right() + crate::chat_bar::layout::GAP + MIN_DRAG_GAP;
    if left < min_left {
        return None;
    }
    Some(Rect::from_min_size(pos2(left, title_rect.top() + crate::chat_bar::layout::BAR_TOP), vec2(wanted_w, crate::chat_bar::layout::BAR_H)))
}

/// Opens the title bar's Free space popup anchored under its button (screenshots and tests).
pub fn open_title_popup(ctx: &egui::Context) {
    close(ctx);
    ctx.data_mut(|d| d.insert_temp(title_popup_open_id(), true));
}

/// Closes the title bar's Free space popup.
pub fn close_title_popup(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(title_popup_open_id(), false));
}

/// Whether the title bar's Free space popup is currently open.
pub fn title_popup_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(title_popup_open_id()).unwrap_or(false))
}

/// Draws the title bar's Free space shortcut if there is room, returning its rect when shown (so the title bar can
/// mark it as kept and preserve the drag area everywhere else).
pub fn title_bar_shortcut(
    ui: &mut Ui,
    ctl: &crate::backend::Ctl,
    snap: &crate::state::Snapshot,
    title_rect: Rect,
    base_strip: &crate::chat_bar::layout::Strip,
    right_edge: f32,
) -> Option<Rect> {
    if !crate::controller::vrchat_cache::HERE {
        return None;
    }
    let ctx = ui.ctx().clone();
    ensure_measured(&ctx, ctl, &snap.quick_clean);
    let amount = short_amount(snap);
    let label_txt = amount.as_deref().map(|s| Txt::new(s, 11.5).weight(weight::MEDIUM));
    let wanted_w = match &label_txt {
        Some(t) => (10.0 + 14.0 + 6.0 + widgets::text_size(ui, t).x + 10.0).ceil(),
        None => 32.0,
    };
    let Some(rect) = shortcut_rect(title_rect, base_strip, right_edge, wanted_w) else {
        // Window narrowed so the shortcut no longer fits: close its popup too.
        if title_popup_open(&ctx) {
            close_title_popup(&ctx);
        }
        return None;
    };
    ctx.data_mut(|d| d.insert_temp(title_popup_anchor_id(), rect));
    let id = title_popup_id().with("btn");
    let open = title_popup_open(&ctx);
    let tip = match amount.as_deref() {
        Some(size) => tr!("{size} to free with your choice", size = size),
        None => tr("Free space").to_string(),
    };
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
    widgets::note_control(&ctx, tr("Free space"), rect, true);
    if widgets::activated(&resp) {
        if open {
            close_title_popup(&ctx);
        } else {
            open_title_popup(&ctx);
        }
    }
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() || open, Spring::SNAPPY);
    let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let br = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.05 * press) * orbiters_ui::morph::bounce(&ctx, rect));
    let p = ui.painter();
    let radius = theme::radius(br.height() * 0.5);
    let look = shortcut_look(open, label_txt.is_some(), hover);
    p.rect_filled(br, radius, look.bg);
    if look.stroke.a() > 0 {
        p.rect_stroke(br, radius, Stroke::new(1.0, look.stroke), egui::StrokeKind::Inside);
    }
    if let Some(t) = &label_txt {
        widgets::icon(p, pos2(br.left() + 17.0, br.center().y), icons::BROOM, 14.0, look.icon);
        let t = Txt::new(t.text.clone(), 11.5).weight(weight::MEDIUM).color(look.text);
        widgets::text(p, pos2(br.left() + 30.0, br.center().y), Align2::LEFT_CENTER, &t);
    } else {
        widgets::icon(p, br.center(), icons::BROOM, 15.0, look.icon);
    }
    Some(rect)
}

/// How the title bar's Free space shortcut is painted.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ShortcutLook {
    bg: egui::Color32,
    /// Transparent: no outline.
    stroke: egui::Color32,
    icon: egui::Color32,
    text: egui::Color32,
}

/// The shortcut's colours: `open` while its popup shows, `labelled` with the size beside the broom, `hover` 0 to 1. At rest it
/// is a quiet pill (batch 1213, the owner: "just a liiittle bit less attention catching"): a faint fill and no outline, the broom
/// a muted blue and the size in the bar's secondary grey; hovered or open, it is as strong as it was in nightly.48.
fn shortcut_look(open: bool, labelled: bool, hover: f32) -> ShortcutLook {
    let hover = hover.clamp(0.0, 1.0);
    if open {
        return ShortcutLook { bg: theme::alpha(theme::BLUE, 0.18), stroke: theme::alpha(theme::BLUE, 0.42), icon: theme::BLUE, text: theme::fg() };
    }
    if !labelled {
        return ShortcutLook {
            bg: theme::white(0.08 * hover),
            stroke: egui::Color32::TRANSPARENT,
            icon: theme::mix(theme::fg_3(), theme::fg(), hover),
            text: theme::fg(),
        };
    }
    ShortcutLook {
        bg: theme::white(0.035 + 0.085 * hover),
        stroke: theme::white(0.16 * hover),
        icon: theme::mix(theme::mix(theme::fg_3(), theme::BLUE, 0.55), theme::BLUE, hover),
        text: theme::mix(theme::mix(theme::fg_3(), theme::fg_2(), 0.5), theme::fg(), hover),
    }
}

/// Measures the exact vertical height needed by [`clean_panel_content`] at `width` so the title bar popup
/// follows its content with no empty band above the footer buttons, then scrolls once content exceeds `max_h`.
fn clean_panel_desired_height(
    ctx: &egui::Context,
    snap: &crate::state::Snapshot,
    width: f32,
    choice: &Choice,
    recordings_open: bool,
) -> f32 {
    let status = &snap.quick_clean;
    let inner_w = (width - 40.0).max(1.0);
    let row_w = (inner_w - 14.0).max(60.0);
    let vrchat_waits = status.vrchat_running && status.rows.iter().any(|r| r.vrchat && choice.ticked.contains(&r.id));
    let foot_h = 34.0 + if status.said.is_some() || status.state == State::Cleaning { 24.0 } else { 0.0 } + if vrchat_waits { 22.0 } else { 0.0 };
    let rows_h: f32 = if status.rows.is_empty() {
        30.0
    } else {
        ctx.fonts_mut(|fonts| {
            status
                .rows
                .iter()
                .map(|row| {
                    let job = Txt::new(tr(&row.cost), 12.0).color(theme::fg_3()).line_height(16.0).job((row_w - 28.0).max(40.0));
                    let cost_h = fonts.layout_job(job).size().y + 2.0;
                    let mut rh = 8.0 + 26.0 + cost_h + 8.0 + 1.0;
                    if row.outcome.is_some() || (row.vrchat && status.vrchat_running) {
                        rh += 20.0;
                    }
                    if row.id == RECORDINGS && !status.captures.is_empty() {
                        rh += 30.0;
                        if recordings_open {
                            rh += 4.0 + 30.0 + 4.0 + status.captures.len() as f32 * 28.0;
                        }
                    }
                    rh
                })
                .sum()
        })
    };
    // 40 px outer padding (20 top + 20 bottom), 38 px header, rows_h (+2 px rounding margin), foot_h + 10 px gap.
    (40.0 + 38.0 + rows_h + 2.0 + foot_h + 10.0).ceil()
}

/// Anchored popup under the title bar's Free space button, reusing the exact same Quick clean content as Home's modal.
pub fn title_bar_popup(ctx: &egui::Context, ctl: &crate::backend::Ctl, snap: &crate::state::Snapshot) {
    if !crate::controller::vrchat_cache::HERE {
        return;
    }
    let open = title_popup_open(ctx);
    let Some(anchor) = ctx.data(|d| d.get_temp::<Rect>(title_popup_anchor_id())) else {
        return;
    };
    let screen = ctx.content_rect();
    let width = 480.0_f32.min(screen.width() - 32.0).max(260.0);
    let x = (anchor.right() - width).clamp(screen.left() + 16.0, (screen.right() - width - 16.0).max(screen.left() + 16.0));
    let y = anchor.bottom() + 6.0;
    let max_h = (screen.bottom() - y - 16.0).min(600.0).max(160.0);
    let recordings_open = ctx.data(|d| d.get_temp::<bool>(Id::unique("quick-clean-recordings-open")).unwrap_or(false));
    let working = Id::unique("quick-clean-choice");
    let choice = ctx
        .data(|d| d.get_temp::<Option<Choice>>(working))
        .flatten()
        .unwrap_or_else(|| choice_from(snap, &snap.quick_clean));
    let wanted_h = clean_panel_desired_height(ctx, snap, width, &choice, recordings_open).min(max_h);
    let base = Rect::from_min_size(pos2(x, y), vec2(width, wanted_h));
    let pop = orbiters_ui::popup::popover(ctx, title_popup_id(), anchor, base, open);
    if !open && pop.gone {
        return;
    }
    let mut done = false;
    orbiters_ui::front::area(ctx, title_popup_id(), egui::Order::Foreground, open)
        .fixed_pos(pop.rect.min)
        .fade_in(false)
        .interactable(open)
        .show(ctx, |ui| {
            ui.set_min_size(pop.rect.size());
            ui.multiply_opacity(pop.opacity);
            widgets::panel(ui.painter(), pop.rect, 16.0);
            done = clean_panel_content(ui, ctl, snap, pop.rect);
        });
    if open {
        let pressed_outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !pop.rect.contains(p) && !anchor.contains(p)));
        if done || pressed_outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.data_mut(|d| d.insert_temp(Id::unique("quick-clean-choice"), None::<Choice>));
            close_title_popup(ctx);
        }
    }
}

fn picked_id() -> Id {
    Id::unique("home-move-pictures-picked")
}

/// The picker's answer, once the system's folder dialog closed (it runs on a thread of its own).
type Picked = Arc<Mutex<Option<Option<PathBuf>>>>;

/// The destination chosen in the Move dialog.
fn choice_id() -> Id {
    Id::unique("home-move-pictures-choice")
}


/// Home's compact tile.
pub fn card(ui: &mut Ui, cx: &mut Cx, index: usize) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
    tile(ui, cx, index, rect, false);
}

/// The same in `rect`, among the panels of Home somebody arranged: where it is narrow its buttons are their signs alone.
pub fn card_in(ui: &mut Ui, cx: &mut Cx, index: usize, rect: Rect) {
    tile(ui, cx, index, rect, rect.width() < 560.0);
}

fn tile(ui: &mut Ui, cx: &mut Cx, index: usize, rect: Rect, narrow: bool) {
    let ctx = ui.ctx().clone();
    let status = cx.snap.quick_clean.clone();
    // Measured once when the tile first shows (a walk of the folders: never on every frame).
    ensure_measured(&ctx, &cx.ctl, &status);
    let (rect, alpha) = super::entering(ui, cx, index, rect);
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    widgets::frame(&p, rect, 14.0, theme::surface());
    let chip = Rect::from_min_size(pos2(rect.left() + 12.0, rect.center().y - 16.0), vec2(32.0, 32.0));
    p.rect_filled(chip, theme::radius(10.0), theme::alpha(theme::BLUE, 0.12));
    widgets::icon(&p, chip.center(), icons::BROOM, 15.0, theme::BLUE);
    // The buttons first: the words get what is left.
    let mut x = rect.right() - 12.0;
    let move_button = Button::new(tr("Move VRC pics…")).icon(icons::FOLDER_OPEN).variant(Variant::Ghost).size(Size::Sm).id_salt("home-move-pictures").hint(tr("Moves VRChat's pictures to another folder: none is ever deleted"));
    let mw = if narrow { 32.0 } else { move_button.desired_width(ui) };
    x -= mw;
    let at = Rect::from_min_size(pos2(x, rect.center().y - 16.0), vec2(mw, 32.0));
    let moves = if narrow { IconButton::new(icons::FOLDER_OPEN, orbiters_i18n::mark("Move VRC pics…")).size(32.0, 15.0).id_salt("home-move-pictures").show_at(ui, at) } else { move_button.show_at(ui, at) };
    if moves.clicked() {
        ctx.data_mut(|d| d.insert_temp(dialog_id(), Dialog::Move));
    }
    let busy = matches!(status.state, State::Measuring | State::Cleaning);
    let clean_button = Button::new(tr("Quick clean…")).icon(icons::BROOM).variant(Variant::Secondary).size(Size::Sm).enabled(!busy).id_salt("home-quick-clean");
    let cw = if narrow { 32.0 } else { clean_button.desired_width(ui) };
    x -= cw + 8.0;
    let at = Rect::from_min_size(pos2(x, rect.center().y - 16.0), vec2(cw, 32.0));
    let cleans = if narrow { IconButton::new(icons::BROOM, orbiters_i18n::mark("Quick clean…")).size(32.0, 15.0).id_salt("home-quick-clean").show_at(ui, at) } else { clean_button.show_at(ui, at) };
    if cleans.clicked() && !busy {
        close_title_popup(&ctx);
        ctx.data_mut(|d| d.insert_temp(dialog_id(), Dialog::Clean));
    }
    let room = x - chip.right() - 24.0;
    let title = Txt::new(tr("Free space"), 14.0).weight(weight::SEMIBOLD);
    widgets::text_truncated(&p, pos2(chip.right() + 12.0, rect.center().y - 9.0), Align2::LEFT_CENTER, &title, room);
    let line = match status.state {
        State::Unknown | State::Measuring => tr("Measuring…").to_string(),
        State::Cleaning => cleaning_words(&status),
        State::Measured => status.said.clone().unwrap_or_else(|| {
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            tr!("{size} to free with your choice", size = bytes_said(status.estimate(&choice_of(cx, &status), now)))
        }),
    };
    widgets::text_truncated(&p, pos2(chip.right() + 12.0, rect.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(line, 12.0).color(theme::fg_3()), room);
    // While it cleans, its bar along the tile's foot, under the words.
    if let Some(fraction) = status.progress() {
        let bar = Rect::from_min_size(pos2(chip.right() + 12.0, rect.bottom() - 9.0), vec2(room.max(40.0), 3.0));
        clean_bar(&ctx, &p, bar, Id::unique("home-quick-clean-bar"), fraction);
    }
    match ctx.data(|d| d.get_temp::<Dialog>(dialog_id()).unwrap_or_default()) {
        Dialog::None => {}
        Dialog::Clean => clean_dialog(ui, cx, rect),
        Dialog::Move => move_dialog(ui, cx, rect),
    }
}

/// Opens the recordings' captures in the Quick clean dialog (the screenshots' scenes).
pub fn show_captures(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("quick-clean-recordings-open"), true));
}

/// Opens the Quick clean dialog, or (`moving`) the Move one (the screenshots' scenes).
pub fn open(ctx: &egui::Context, moving: bool) {
    ctx.data_mut(|d| d.insert_temp(dialog_id(), if moving { Dialog::Move } else { Dialog::Clean }));
}

fn close(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(dialog_id(), Dialog::None);
        // The next Move looks at VRChat's folder again.
        d.insert_temp(Id::unique("move-pictures-looked"), false);
    });
}

/// The dialog's panel over the page, under the tile when there is room, else over it.
fn panel_rect(ctx: &egui::Context, tile: Rect, height: f32) -> Rect {
    let screen = ctx.content_rect();
    let width = 480.0_f32.min(screen.width() - 32.0);
    let x = (tile.right() - width).clamp(16.0, screen.right() - width - 16.0);
    let height = height.min(screen.height() - 32.0);
    let y = if tile.bottom() + 8.0 + height <= screen.bottom() - 16.0 { tile.bottom() + 8.0 } else { tile.top() - 8.0 - height };
    // Always whole in the window, its buttons in sight, wherever the tile was scrolled to.
    let y = y.clamp(screen.top() + 16.0, (screen.bottom() - height - 16.0).max(screen.top() + 16.0));
    Rect::from_min_size(pos2(x, y), vec2(width, height))
}

/// A line of words, wrapped to `width`, at `at`; its height.
fn words(p: &egui::Painter, at: egui::Pos2, text: &str, size: f32, color: egui::Color32, width: f32) -> f32 {
    let galley = p.layout_job(Txt::new(text, size).color(color).line_height(size + 5.0).job(width));
    let h = galley.size().y;
    p.galley(at, galley, color);
    h
}

/// The person's choice: theirs from the settings, else the rows ticked by default.
fn choice_of(cx: &Cx, status: &crate::parts::quick_clean::Status) -> Choice {
    choice_from(cx.snap, status)
}

/// A box that is ticked or not, in `rect`.
fn tick(p: &egui::Painter, rect: Rect, on: bool, hovered: bool) {
    let radius = theme::radius(5.0);
    if on {
        p.rect_filled(rect, radius, if hovered { theme::accent_hover() } else { theme::accent() });
        widgets::icon(p, rect.center(), icons::CHECK, 12.0, theme::on_accent());
    } else {
        p.rect_stroke(rect, radius, Stroke::new(1.5, if hovered { theme::fg_2() } else { theme::fg_3() }), egui::StrokeKind::Inside);
    }
}

/// How long ago `at` was, in days ("today", "3 days ago").
fn age(at: i64, now: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    let days = ((now - at) / 86_400).max(0) as u64;
    if days == 0 { tr("today").to_string() } else { tr_n("{count} day ago", "{count} days ago", days) }
}

/// Round 6 (Enzo: "make it possible to choose what we clean in a more granular way"): a checklist, each row with its size and
/// what removing it costs, the recordings chosen one by one or by age, "Select all" and "None", the total as chosen, the choice
/// kept for next time, one confirming press, and each row's result afterwards. The list is the dialog's one scroll.
/// Shared by both Home's Free space modal and the title bar's Free space popup so they stay identical.
/// Returns `true` when Close was pressed.
fn clean_panel_content(ui: &mut Ui, ctl: &crate::backend::Ctl, snap: &crate::state::Snapshot, rect: Rect) -> bool {
    let ctx = ui.ctx().clone();
    let status = snap.quick_clean.clone();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    // The choice being made, held here while the dialog shows (the settings answer a moment later).
    let working = Id::unique("quick-clean-choice");
    let mut choice = ctx.data(|d| d.get_temp::<Option<Choice>>(working)).flatten().unwrap_or_else(|| choice_from(snap, &status));
    let before = choice.clone();
    let open_id = Id::unique("quick-clean-recordings-open");
    let mut open = ctx.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    let busy = matches!(status.state, State::Measuring | State::Cleaning);
    let mut done = false;
    let mut clean = false;

    let inner = rect.shrink(20.0);
    let p = ui.painter().clone();
    // The head: its name, Select all and None.
    widgets::text(&p, pos2(inner.left(), inner.top() + 12.0), Align2::LEFT_CENTER, &Txt::new(tr("Quick clean"), 16.0).weight(weight::SEMIBOLD));
    let none = Button::new(tr("None")).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("quick-clean-none");
    let nw = none.desired_width(ui);
    if none.show_at(ui, Rect::from_min_size(pos2(inner.right() - nw, inner.top()), vec2(nw, 26.0))).clicked() {
        choice.ticked.clear();
    }
    let all = Button::new(tr("Select all")).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("quick-clean-all");
    let aw = all.desired_width(ui);
    if all.show_at(ui, Rect::from_min_size(pos2(inner.right() - nw - 4.0 - aw, inner.top()), vec2(aw, 26.0))).clicked() {
        choice.ticked = status.rows.iter().map(|r| r.id.clone()).collect();
    }
    // The foot, from the bottom: the buttons, what the last clean did, why VRChat's rows wait.
    let vrchat_waits = status.vrchat_running && status.rows.iter().any(|r| r.vrchat && choice.ticked.contains(&r.id));
    let cleaning = status.progress();
    let foot_h = 34.0 + if status.said.is_some() || cleaning.is_some() { 24.0 } else { 0.0 } + if vrchat_waits { 22.0 } else { 0.0 };
    let mut fy = inner.bottom() - foot_h;
    if vrchat_waits {
        widgets::text_truncated(&p, pos2(inner.left(), fy + 9.0), Align2::LEFT_CENTER, &Txt::new(tr("VRChat is running: its rows are left until it is closed."), 12.0).color(theme::WARN), inner.width());
        fy += 22.0;
    }
    if let Some(fraction) = cleaning {
        // Batch 1214 (the owner: "a progress bar while cleaning"): what it freed so far, of what it set out to free.
        let words = widgets::text_truncated(&p, pos2(inner.left(), fy + 8.0), Align2::LEFT_CENTER, &Txt::new(cleaning_words(&status), 12.5).color(theme::fg_2()), inner.width() * 0.5);
        let bar = Rect::from_min_max(pos2(words.right() + 12.0, fy + 6.0), pos2(inner.right(), fy + 10.0));
        clean_bar(&ctx, &p, bar, Id::unique("quick-clean-bar"), fraction);
    } else if let Some(said) = &status.said {
        widgets::text_truncated(&p, pos2(inner.left(), fy + 10.0), Align2::LEFT_CENTER, &Txt::new(said, 12.5).color(if status.cleaned { theme::accent() } else { theme::fg_2() }), inner.width());
    }
    let buttons = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 32.0), vec2(inner.width(), 32.0));
    let total = status.total(&choice, now);
    let label = if status.state == State::Cleaning { tr("Cleaning…").to_string() } else { tr!("Clean {size}", size = bytes_said(total)) };
    let yes = Button::new(&label).icon(icons::TRASH).variant(Variant::Danger).size(Size::Sm).enabled(!busy && total > 0).id_salt("quick-clean-yes");
    let yw = yes.desired_width(ui);
    // A press of its own: the press that opened the dialog never cleans.
    if widgets::activated_fresh(&yes.show_at(ui, Rect::from_min_size(pos2(buttons.right() - yw, buttons.top()), vec2(yw, 32.0)))) {
        clean = true;
    }
    let close_b = Button::new(tr("Close")).variant(Variant::Ghost).size(Size::Sm).id_salt("quick-clean-close");
    let cw = close_b.desired_width(ui);
    if close_b.show_at(ui, Rect::from_min_size(pos2(buttons.right() - yw - 8.0 - cw, buttons.top()), vec2(cw, 32.0))).clicked() {
        done = true;
    }
    // The rows: the dialog's one scroll.
    let body = Rect::from_min_max(pos2(inner.left(), inner.top() + 38.0), pos2(inner.right(), inner.bottom() - foot_h - 10.0));
    p.line_segment([pos2(body.left(), body.top() - 4.0), pos2(body.right(), body.top() - 4.0)], Stroke::new(1.0, theme::white(0.06)));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
    egui::ScrollArea::vertical().id_salt("quick-clean-rows").max_height(body.height()).auto_shrink([false, false]).show(&mut child, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if status.rows.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
            widgets::text(ui.painter(), r.left_center(), Align2::LEFT_CENTER, &Txt::new(tr("Measuring…"), 12.5).color(theme::fg_3()));
        }
        for row in &status.rows {
            // Clear of the scroll bar on the right.
            let w = ui.available_width() - 14.0;
            let on = choice.ticked.contains(&row.id);
            let waits = row.vrchat && status.vrchat_running;
            ui.add_space(8.0);
            let (head, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let painter = ui.painter().clone();
            tick(&painter, Rect::from_center_size(pos2(head.left() + 9.0, head.center().y), vec2(18.0, 18.0)), on, resp.hovered());
            // Its size as measured now, VRChat's too while it runs (batch 1214): it waits for VRChat to close, said under its cost.
            let size = {
                let bytes = if row.id == RECORDINGS { status.chosen_captures(&choice, now).map(|c| c.bytes).sum() } else { row.bytes };
                Txt::new(bytes_said(bytes), 13.0).color(if on { theme::fg_2() } else { theme::fg_3() }).mono()
            };
            let size_rect = widgets::text_truncated(&painter, pos2(head.right(), head.center().y), Align2::RIGHT_CENTER, &size, 170.0);
            let title = Txt::new(tr(&row.title), 13.5).weight(weight::MEDIUM).color(if on { theme::fg() } else { theme::fg_2() });
            widgets::text_truncated(&painter, pos2(head.left() + 28.0, head.center().y), Align2::LEFT_CENTER, &title, size_rect.left() - head.left() - 40.0);
            if resp.clicked() && !busy {
                if on {
                    choice.ticked.retain(|id| id != &row.id);
                } else {
                    choice.ticked.push(row.id.clone());
                }
            }
            // What removing it costs.
            let job = Txt::new(tr(&row.cost), 12.0).color(theme::fg_3()).line_height(16.0).job(w - 28.0);
            let galley = ui.painter().layout_job(job);
            let (cost, _) = ui.allocate_exact_size(vec2(w, galley.size().y + 2.0), Sense::hover());
            ui.painter().galley(pos2(cost.left() + 28.0, cost.top()), galley, theme::fg_3());
            // What the last clean did of it, else why it waits.
            if let Some(o) = &row.outcome {
                let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                let ink = if o.whole { theme::accent() } else { theme::WARN };
                widgets::text_truncated(ui.painter(), pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(&o.said, 12.0).color(ink), w - 28.0);
            } else if waits {
                let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                widgets::text_truncated(ui.painter(), pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(tr("Waits for VRChat to close"), 12.0).color(theme::WARN), w - 28.0);
            }
            // The recordings: chosen by age, or one by one (a capture unticked is kept).
            if row.id == RECORDINGS && !status.captures.is_empty() {
                let count = status.chosen_captures(&choice, now).count();
                let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
                let words = if open { tr("Hide the captures") } else { tr("Choose captures") };
                let more = Button::new(words).icon(if open { icons::CARET_UP } else { icons::CARET_DOWN }).variant(Variant::Ghost).size(Size::Sm).id_salt("quick-clean-recordings-more");
                let mw = more.desired_width(ui);
                if more.show_at(ui, Rect::from_min_size(pos2(r.left() + 22.0, r.top() + 2.0), vec2(mw, 26.0))).clicked() {
                    open = !open;
                }
                widgets::text_truncated(ui.painter(), pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, &Txt::new(tr_n("{count} capture chosen", "{count} captures chosen", count as u64), 12.0).color(theme::fg_3()), w - mw - 40.0);
                if open {
                    ui.add_space(4.0);
                    let options = [
                        widgets::SegOption::new(0u32, tr("Any age")),
                        widgets::SegOption::new(7u32, tr("Older than a week")),
                        widgets::SegOption::new(30u32, tr("Older than a month")),
                    ];
                    let mut age_days = choice.age_days;
                    let seg_w = widgets::segmented_width(ui, &options, true);
                    let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
                    let mut seg = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.left() + 28.0, r.top()), vec2(seg_w.min(w - 28.0), 30.0))));
                    if widgets::segmented(&mut seg, "quick-clean-age", &mut age_days, &options, true) {
                        choice.age_days = age_days;
                    }
                    ui.add_space(4.0);
                    for c in &status.captures {
                        let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
                        let chosen = !c.kept;
                        let fits = c.older_than(choice.age_days, now);
                        // Ticked but outside the age chosen: dimmed, it stays as it is.
                        let mut box_painter = ui.painter().clone();
                        if chosen && !fits {
                            box_painter.multiply_opacity(0.4);
                        }
                        tick(&box_painter, Rect::from_center_size(pos2(r.left() + 37.0, r.center().y), vec2(16.0, 16.0)), chosen, resp.hovered());
                        let ink = if chosen && fits { theme::fg() } else { theme::fg_3() };
                        let size_rect = widgets::text_truncated(ui.painter(), pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, &Txt::new(bytes_said(c.bytes), 12.0).color(theme::fg_3()).mono(), 90.0);
                        let when = age(c.made_at, now);
                        let when_rect = widgets::text_truncated(ui.painter(), pos2(size_rect.left() - 12.0, r.center().y), Align2::RIGHT_CENTER, &Txt::new(&when, 12.0).color(theme::fg_3()), 110.0);
                        widgets::text_truncated(ui.painter(), pos2(r.left() + 54.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(&c.title, 12.5).color(ink), when_rect.left() - r.left() - 66.0);
                        if resp.clicked() && !busy {
                            ctl.quick_clean(Ask::Keep { dir: c.dir.clone(), keep: chosen });
                        }
                    }
                }
            }
            ui.add_space(8.0);
            let (line, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
            ui.painter().line_segment([line.left_center(), line.right_center()], Stroke::new(1.0, theme::white(0.05)));
        }
    });
    ctx.data_mut(|d| {
        d.insert_temp(open_id, open);
        d.insert_temp(working, Some(choice.clone()));
    });
    // The choice is kept for next time, as soon as it changes.
    if choice != before {
        ctl.patch_settings(serde_json::json!({ "quick_clean_choice": choice.clone() }));
    }
    if clean {
        // What the dialog showed: the rows that free now, the ages judged at the moment it drew them (review C1, C6).
        ctl.quick_clean(status.request(&choice, now));
    }
    done
}

fn clean_dialog(ui: &mut Ui, cx: &mut Cx, tile: Rect) {
    let ctx = ui.ctx().clone();
    let screen = ctx.content_rect();
    let rect = panel_rect(&ctx, tile, (screen.height() - 32.0).min(660.0));
    let mut done = false;
    orbiters_ui::front::area(&ctx, dialog_id(), egui::Order::Foreground, true).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.set_min_size(rect.size());
        widgets::panel(ui.painter(), rect, 18.0);
        done = clean_panel_content(ui, &cx.ctl, cx.snap, rect);
    });
    if done || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        ctx.data_mut(|d| d.insert_temp(Id::unique("quick-clean-choice"), None::<Choice>));
        close(&ctx);
    }
}

fn move_dialog(ui: &mut Ui, cx: &mut Cx, tile: Rect) {
    let ctx = ui.ctx().clone();
    let status = cx.snap.picture_move.clone();
    let folders = cx.snap.settings.picture_folders.clone();
    // VRChat's folder and its pictures, looked at once in the background as the dialog opens (review C3, C9): what is shown is what
    // a press moves.
    let looked_id = Id::unique("move-pictures-looked");
    if !ctx.data(|d| d.get_temp::<bool>(looked_id)).unwrap_or(false) {
        ctx.data_mut(|d| d.insert_temp(looked_id, true));
        cx.ctl.look_pictures();
    }
    let source = status.source.clone();
    let ready = status.ready;
    // The system's folder dialog's answer, when it came.
    let picked: Picked = ctx.data_mut(|d| d.get_temp_mut_or_insert_with(picked_id(), || Arc::new(Mutex::new(None))).clone());
    let mut choice: Option<PathBuf> = ctx.data(|d| d.get_temp::<Option<PathBuf>>(choice_id())).flatten();
    if let Some(Some(path)) = picked.locked().take() {
        choice = Some(path);
    }
    let rows = folders.len() as f32 + 1.0;
    let rect = panel_rect(&ctx, tile, 250.0 + rows * 36.0);
    let mut done = false;
    orbiters_ui::front::area(&ctx, dialog_id(), egui::Order::Foreground, true).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.set_min_size(rect.size());
        widgets::panel(ui.painter(), rect, 18.0);
        let inner = rect.shrink(20.0);
        let p = ui.painter().clone();
        widgets::text(&p, pos2(inner.left(), inner.top() + 10.0), Align2::LEFT_CENTER, &Txt::new(tr("Move VRChat's pictures"), 16.0).weight(weight::SEMIBOLD));
        let mut y = inner.top() + 34.0;
        let from = match (source.as_ref(), ready) {
            (Some(s), _) => tr!("From {folder}", folder = s.display()),
            (None, None) => tr("Measuring…").to_string(),
            (None, Some(_)) => tr("VRChat's picture folder was not found on this computer.").to_string(),
        };
        widgets::text_truncated(&p, pos2(inner.left(), y + 8.0), Align2::LEFT_CENTER, &Txt::new(from, 12.5).color(theme::fg_2()), inner.width());
        y += 26.0;
        widgets::text(&p, pos2(inner.left(), y + 8.0), Align2::LEFT_CENTER, &Txt::caps(tr("To")));
        y += 22.0;
        // The picture folders of Photos & captures, then another one.
        for f in &folders {
            let r = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 32.0));
            let on = choice.as_ref() == Some(f);
            let resp = ui.interact(r, Id::unique(("move-pictures-to", f.to_string_lossy().to_string())), Sense::click());
            if resp.hovered() || on {
                ui.painter().rect_filled(r, theme::radius(10.0), theme::white(if on { 0.08 } else { 0.04 }));
            }
            widgets::icon(ui.painter(), pos2(r.left() + 14.0, r.center().y), if on { icons::CHECK } else { icons::FOLDER_OPEN }, 14.0, if on { theme::accent() } else { theme::fg_3() });
            widgets::text_truncated(ui.painter(), pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, &Txt::new(f.display().to_string(), 13.0), r.width() - 40.0);
            if resp.clicked() {
                choice = Some(f.clone());
            }
            y += 36.0;
        }
        let other = choice.as_ref().filter(|c| !folders.contains(c));
        let label = other.map_or_else(|| tr("Another folder…").to_string(), |o| o.display().to_string());
        let pick = Button::new(&label).icon(icons::FOLDER_OPEN).variant(if other.is_some() { Variant::Secondary } else { Variant::Ghost }).size(Size::Sm).id_salt("move-pictures-other");
        let pw = pick.desired_width(ui).min(inner.width());
        if pick.show_at(ui, Rect::from_min_size(pos2(inner.left(), y), vec2(pw, 32.0))).clicked() {
            let out = picked.clone();
            let ctx2 = ctx.clone();
            // Counted as the window's work while its folder dialog is up (`crate::window_rest`).
            let working = super::Working::begin();
            let _ = std::thread::Builder::new().name("move-pictures-picker".into()).spawn(move || {
                let _working = working;
                let path = rfd::FileDialog::new().set_title(tr("Move VRChat's pictures to")).pick_folder();
                *out.locked() = Some(path);
                ctx2.request_repaint();
            });
        }
        y += 44.0;
        let note = tr("Each picture is copied, checked, then removed from VRChat's folder: none is ever deleted or replaced. A name already taken keeps both.");
        y += words(&p, pos2(inner.left(), y), note, 12.0, theme::fg_3(), inner.width()) + 6.0;
        if status.state == MoveState::Moving && status.total > 0 {
            let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 8.0))));
            widgets::progress(&mut bar, Id::unique("move-pictures-progress"), status.done as f32 / status.total as f32, 6.0);
            y += 14.0;
            widgets::text(&p, pos2(inner.left(), y + 8.0), Align2::LEFT_CENTER, &Txt::new(tr!("{done} of {total}", done = status.done, total = status.total), 12.0).color(theme::fg_2()));
        } else if let Some(said) = &status.said {
            words(&p, pos2(inner.left(), y), said, 12.5, theme::fg_2(), inner.width());
        } else if status.unfinished {
            words(&p, pos2(inner.left(), y), tr("An earlier move stopped before it finished: Move finishes it."), 12.5, theme::WARN, inner.width());
        }
        let buttons = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 34.0), vec2(inner.width(), 34.0));
        let moving = status.state == MoveState::Moving;
        // How many a press moves, as the look found them.
        let go_label = match (source.as_ref(), ready) {
            (Some(_), Some(n)) => tr_n("Move {count} picture", "Move {count} pictures", n),
            _ => tr("Move").to_string(),
        };
        let go = Button::new(&go_label)
            .icon(icons::FOLDER_OPEN)
            .variant(Variant::Primary)
            .size(Size::Sm)
            .enabled(!moving && choice.is_some() && source.is_some() && ready.is_some_and(|n| n > 0))
            .hint(tr("Choose where first"))
            .id_salt("move-pictures-go");
        let gw = go.desired_width(ui);
        if go.show_at(ui, Rect::from_min_size(pos2(buttons.right() - gw, buttons.top()), vec2(gw, 32.0))).clicked() {
            if let Some(to) = choice.clone() {
                cx.ctl.move_pictures(source.clone(), to);
            }
        }
        let cancel = Button::new(tr("Close")).variant(Variant::Ghost).size(Size::Sm).id_salt("move-pictures-close");
        let cw = cancel.desired_width(ui);
        if cancel.show_at(ui, Rect::from_min_size(pos2(buttons.right() - gw - 8.0 - cw, buttons.top()), vec2(cw, 32.0))).clicked() {
            done = true;
        }
    });
    ctx.data_mut(|d| d.insert_temp(choice_id(), choice));
    if done || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat_bar::layout::{Hit, Strip};
    use crate::parts::quick_clean::{Row, Status};

    #[test]
    fn title_bar_shortcut_fits_on_wide_window_and_hides_when_narrow() {
        let left_end = 180.0;
        let buttons_w = 4.0 + 44.0 * 3.0;
        // Wide window (1280px): fits with a clear drag gap and does not shrink or shift N4N0's bar.
        let wide = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
        let title = Rect::from_min_size(wide.min, vec2(wide.width(), 40.0));
        let right_edge = wide.right() - buttons_w;
        let base = Strip::new(wide, 40.0, left_end, right_edge);
        let btn = shortcut_rect(title, &base, right_edge, 88.0).expect("fits at 1280px");
        assert!(btn.left() > base.bar.rect().right() + crate::chat_bar::layout::GAP);
        assert!(btn.right() < right_edge);
        let with_btn = Strip::new(wide, 40.0, left_end, btn.left());
        assert_eq!(with_btn.bar, base.bar, "shortcut must never shrink or move the assistant bar");
        assert_eq!(with_btn.hit(btn.center()), Hit::Kept);
        assert_eq!(with_btn.hit(pos2((base.bar.rect().right() + btn.left()) * 0.5, 20.0)), Hit::Drag);

        // Narrow window (760px): hides before crowding the assistant bar.
        let narrow = Rect::from_min_size(pos2(0.0, 0.0), vec2(760.0, 600.0));
        let narrow_title = Rect::from_min_size(narrow.min, vec2(narrow.width(), 40.0));
        let narrow_right = narrow.right() - buttons_w;
        let narrow_base = Strip::new(narrow, 40.0, left_end, narrow_right);
        assert!(shortcut_rect(narrow_title, &narrow_base, narrow_right, 88.0).is_none(), "amount pill hides at 760px");
        // Very narrow (680px): even icon-only hides cleanly.
        let tiny = Rect::from_min_size(pos2(0.0, 0.0), vec2(680.0, 600.0));
        let tiny_title = Rect::from_min_size(tiny.min, vec2(tiny.width(), 40.0));
        let tiny_right = tiny.right() - buttons_w;
        let tiny_base = Strip::new(tiny, 40.0, left_end, tiny_right);
        assert!(shortcut_rect(tiny_title, &tiny_base, tiny_right, 32.0).is_none(), "icon-only hides at 680px");
    }

    /// Batch 1213: at rest the labelled shortcut is a step quieter than nightly.48's (fill 0.05 with a 0.08 outline, an 80 %
    /// blue broom, the size in fg_2): no outline, a fainter fill, dimmer broom and size. Hovered, it is as strong as before.
    #[test]
    fn the_free_space_shortcut_is_quieter_at_rest_and_full_strength_on_hover() {
        let luma = |c: egui::Color32| 0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b());
        let rest = shortcut_look(false, true, 0.0);
        assert_eq!(rest.stroke.a(), 0, "no outline at rest");
        assert!(rest.bg.a() < theme::white(0.05).a(), "fainter fill than nightly.48");
        assert!(luma(rest.text) < luma(theme::fg_2()), "the size is dimmer than the bar's secondary text");
        assert!(rest.text.a() > 0 && luma(rest.text) > luma(theme::fg_3()) - 0.5, "still reads as a control: at least the tertiary grey");
        assert!(luma(rest.icon) < luma(theme::mix(theme::BLUE, theme::fg(), 0.2)), "the broom is muted");
        let hover = shortcut_look(false, true, 1.0);
        assert_eq!(hover.bg, theme::white(0.12), "hover fill as before");
        assert_eq!(hover.stroke, theme::white(0.16), "hover outline as before");
        assert_eq!(hover.icon, theme::BLUE);
        assert_eq!(hover.text, theme::fg());
        let open = shortcut_look(true, true, 0.0);
        assert_eq!((open.icon, open.stroke), (theme::BLUE, theme::alpha(theme::BLUE, 0.42)), "open stays lit");
    }

    #[test]
    fn short_amount_matches_freeable_total_and_omits_zero() {
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        assert_eq!(short_amount(&snap), None, "unknown state shows icon only");
        snap.quick_clean = Status {
            state: State::Measured,
            rows: vec![Row { id: "vrchat-downloads".into(), bytes: 0, default_on: true, vrchat: true, ..Default::default() }],
            ..Default::default()
        };
        assert_eq!(short_amount(&snap), None, "0 bytes shows icon only");
        snap.quick_clean.rows[0].bytes = 2_100_000_000;
        let label = short_amount(&snap).expect("nonzero bytes shows short amount");
        assert_eq!(label, bytes_said(2_100_000_000));
    }

    #[test]
    fn title_bar_popup_height_follows_content_then_caps_for_scroll() {
        let ctx = egui::Context::default();
        let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
        snap.quick_clean = Status {
            state: State::Measured,
            rows: vec![Row {
                id: "vrchat-downloads".into(),
                title: "VRChat downloads".into(),
                cost: "Re-downloaded next time you visit.".into(),
                bytes: 500_000_000,
                default_on: true,
                vrchat: true,
                outcome: None,
            }],
            ..Default::default()
        };
        let choice = choice_from(&snap, &snap.quick_clean);
        let mut one_row_h = 0.0;
        let mut empty_h = 0.0;
        let mut tall_h = 0.0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let ctx = ui.ctx();
            one_row_h = clean_panel_desired_height(ctx, &snap, 480.0, &choice, false);
            let empty_snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
            empty_h = clean_panel_desired_height(ctx, &empty_snap, 480.0, &Choice::default(), false);
            let mut tall_snap = snap.clone();
            for i in 0..12 {
                tall_snap.quick_clean.rows.push(Row {
                    id: format!("row-{i}"),
                    title: format!("Cache {i}"),
                    cost: "Re-downloaded next time you visit.".into(),
                    bytes: 100_000_000,
                    default_on: false,
                    vrchat: false,
                    outcome: None,
                });
            }
            tall_h = clean_panel_desired_height(ctx, &tall_snap, 480.0, &choice, false);
        });
        out.textures_delta.clear();
        assert!(empty_h < one_row_h, "empty state ({empty_h}) must be shorter than one row ({one_row_h})");
        assert!(one_row_h < 220.0, "one short row should not leave a blank band (got {one_row_h})");
        assert!(tall_h > 600.0, "many rows ({tall_h}) should exceed max_h so the popup caps and scrolls");
    }
}
