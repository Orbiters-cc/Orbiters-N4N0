//! Home's Free space tile (batch 1201 C round 4, Enzo: "make the cleaning tile smaller … a 'quick clean' … and a button 'move vrc
//! pics..'"): one compact row under N4N0's features, the size Quick clean frees and its two actions; their details open on demand
//! in a dialog over the page (never a scroll area inside the page's).
//!
//! Quick clean (controller/quick_clean.rs): VRChat's worlds and avatars, and the recordings of 3D captures already reconstructed;
//! its dialog shows each part's size and how many captures, lets the person keep a capture's recording, and says what such a
//! capture can no longer do; one confirming press. Move VRC pics (controller/move_pictures.rs): VRChat's pictures to a folder of
//! Photos & captures or another one; nothing of VRChat's pictures is ever deleted from here.

use super::Cx;
use crate::controller::vrchat_cache::bytes_said;
use crate::parts::move_pictures::State as MoveState;
use crate::parts::quick_clean::{Ask, State};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Stroke, Ui};
use orbiters_i18n::{tr, tr_ctx, tr_n};
use orbiters_ui::icons;
use orbiters_core::locks::Locked as _;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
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

fn picked_id() -> Id {
    Id::unique("home-move-pictures-picked")
}

/// The picker's answer, once the system's folder dialog closed (it runs on a thread of its own).
type Picked = Arc<Mutex<Option<Option<PathBuf>>>>;

/// The destination chosen in the Move dialog.
fn choice_id() -> Id {
    Id::unique("home-move-pictures-choice")
}

/// What the Quick clean confirmation says a capture can no longer do once its recording is gone.
pub const RECORDINGS: &str = orbiters_i18n::mark("They stay viewable, shareable and editable, but can no longer be reconstructed again: a better reconstruction later would need their recordings.");

/// Home's compact tile.
pub fn card(ui: &mut Ui, cx: &mut Cx, index: usize) {
    let ctx = ui.ctx().clone();
    let status = cx.snap.quick_clean.clone();
    // Measured once when the tile first shows (a walk of the folders: never on every frame).
    let asked = Id::unique("home-quick-clean-asked");
    if status.state == State::Unknown && !ctx.data(|d| d.get_temp::<bool>(asked).unwrap_or(false)) {
        ctx.data_mut(|d| d.insert_temp(asked, true));
        cx.ctl.quick_clean(Ask::Measure);
    }
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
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
    let mw = move_button.desired_width(ui);
    x -= mw;
    if move_button.show_at(ui, Rect::from_min_size(pos2(x, rect.center().y - 16.0), vec2(mw, 32.0))).clicked() {
        ctx.data_mut(|d| d.insert_temp(dialog_id(), Dialog::Move));
    }
    let busy = matches!(status.state, State::Measuring | State::Cleaning);
    let clean_button = Button::new(tr("Quick clean…")).icon(icons::BROOM).variant(Variant::Secondary).size(Size::Sm).enabled(!busy).id_salt("home-quick-clean");
    let cw = clean_button.desired_width(ui);
    x -= cw + 8.0;
    if clean_button.show_at(ui, Rect::from_min_size(pos2(x, rect.center().y - 16.0), vec2(cw, 32.0))).clicked() {
        ctx.data_mut(|d| d.insert_temp(dialog_id(), Dialog::Clean));
    }
    let room = x - chip.right() - 24.0;
    let title = Txt::new(tr("Free space"), 14.0).weight(weight::SEMIBOLD);
    widgets::text_truncated(&p, pos2(chip.right() + 12.0, rect.center().y - 9.0), Align2::LEFT_CENTER, &title, room);
    let line = match status.state {
        State::Unknown | State::Measuring => tr("Measuring…").to_string(),
        State::Cleaning => tr("Cleaning…").to_string(),
        State::Measured => status.said.clone().unwrap_or_else(|| tr!("{size} to free: VRChat's worlds and avatars, 3D captures' recordings", size = bytes_said(status.total()))),
    };
    widgets::text_truncated(&p, pos2(chip.right() + 12.0, rect.center().y + 10.0), Align2::LEFT_CENTER, &Txt::new(line, 12.0).color(theme::fg_3()), room);
    match ctx.data(|d| d.get_temp::<Dialog>(dialog_id()).unwrap_or_default()) {
        Dialog::None => {}
        Dialog::Clean => clean_dialog(ui, cx, rect),
        Dialog::Move => move_dialog(ui, cx, rect),
    }
}

/// Opens the Quick clean dialog, or (`moving`) the Move one (the screenshots' scenes).
pub fn open(ctx: &egui::Context, moving: bool) {
    ctx.data_mut(|d| d.insert_temp(dialog_id(), if moving { Dialog::Move } else { Dialog::Clean }));
}

fn close(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(dialog_id(), Dialog::None));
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

fn clean_dialog(ui: &mut Ui, cx: &mut Cx, tile: Rect) {
    let ctx = ui.ctx().clone();
    let status = cx.snap.quick_clean.clone();
    let rows = status.captures.len().min(6) as f32;
    // Orbiters' own caches (`controller::cleanable`): a row each, under the captures.
    let parts_h = status.parts.len() as f32 * 44.0;
    let rect = panel_rect(&ctx, tile, 300.0 + rows * 40.0 + parts_h);
    let mut done = false;
    orbiters_ui::front::area(&ctx, dialog_id(), egui::Order::Foreground, true).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.set_min_size(rect.size());
        widgets::panel(ui.painter(), rect, 18.0);
        let inner = rect.shrink(20.0);
        let p = ui.painter().clone();
        widgets::text(&p, pos2(inner.left(), inner.top() + 10.0), Align2::LEFT_CENTER, &Txt::new(tr("Quick clean"), 16.0).weight(weight::SEMIBOLD));
        let mut y = inner.top() + 36.0;
        // VRChat's part.
        let row = |p: &egui::Painter, y: f32, name: &str, size: String| {
            widgets::text(p, pos2(inner.left(), y + 10.0), Align2::LEFT_CENTER, &Txt::new(name, 13.5));
            widgets::text(p, pos2(inner.right(), y + 10.0), Align2::RIGHT_CENTER, &Txt::new(size, 13.0).color(theme::fg_2()).mono());
        };
        let cache = if status.vrchat_running { tr("Left while VRChat runs").to_string() } else { bytes_said(status.cache_bytes) };
        row(&p, y, tr("VRChat's worlds and avatars"), cache);
        y += 26.0;
        let count = status.capture_count();
        row(&p, y, &tr_n("Recordings of {count} reconstructed capture", "Recordings of {count} reconstructed captures", count as u64), bytes_said(status.capture_bytes()));
        y += 30.0;
        y += words(&p, pos2(inner.left(), y), tr(RECORDINGS), 12.0, theme::fg_3(), inner.width()) + 8.0;
        // Each capture, kept or not: the one list (it scrolls in this dialog, over the page).
        if !status.captures.is_empty() {
            let list = Rect::from_min_max(pos2(inner.left(), y), pos2(inner.right(), y + rows * 40.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
            egui::ScrollArea::vertical().id_salt("quick-clean-captures").max_height(list.height()).show(&mut child, |ui| {
                // 38 + 2 = the 40 a row is given above: up to six rows show whole, with no bar.
                ui.spacing_mut().item_spacing.y = 2.0;
                for c in &status.captures {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
                    let ink = if c.kept { theme::fg_3() } else { theme::fg() };
                    widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(&c.title, 13.0).color(ink), r.width() - 190.0);
                    widgets::text(ui.painter(), pos2(r.right() - 120.0, r.center().y), Align2::RIGHT_CENTER, &Txt::new(bytes_said(c.bytes), 12.0).color(theme::fg_3()).mono());
                    widgets::text(ui.painter(), pos2(r.right() - 58.0, r.center().y), Align2::RIGHT_CENTER, &Txt::new(tr("Keep"), 12.0).color(theme::fg_3()));
                    let mut keep = c.kept;
                    let mut switch = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.right() - 52.0, r.center().y - 14.0), vec2(52.0, 28.0))));
                    if widgets::toggle(&mut switch, ("quick-clean-keep", c.dir.to_string_lossy().to_string()), &mut keep) {
                        cx.ctl.quick_clean(Ask::Keep { dir: c.dir.clone(), keep });
                    }
                }
            });
        }
        // Each of Orbiters' own caches: its size and its own press, never part of the Clean press below.
        let mut y = y + rows * 40.0 + 4.0;
        for part in &status.parts {
            p.line_segment([pos2(inner.left(), y), pos2(inner.right(), y)], Stroke::new(1.0, theme::white(0.06)));
            let r = Rect::from_min_size(pos2(inner.left(), y + 4.0), vec2(inner.width(), 36.0));
            let empty = Button::new(tr_ctx("cache", "Empty")).icon(icons::TRASH).variant(Variant::Secondary).size(Size::Sm).enabled(!part.busy && part.bytes > 0).id_salt(("quick-clean-part", part.id.as_str()));
            let ew = empty.desired_width(ui);
            if empty.show_at(ui, Rect::from_min_size(pos2(r.right() - ew, r.center().y - 16.0), vec2(ew, 32.0))).clicked() {
                cx.ctl.quick_clean(Ask::EmptyPart { id: part.id.clone() });
            }
            let said = match &part.said {
                Some(s) => Txt::new(s.clone(), 12.0).color(theme::fg_2()),
                None => Txt::new(bytes_said(part.bytes), 13.0).color(theme::fg_2()).mono(),
            };
            widgets::text_truncated(&p, pos2(r.right() - ew - 12.0, r.center().y), Align2::RIGHT_CENTER, &said, 170.0);
            widgets::text_truncated(&p, pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(tr(&part.title), 13.5), r.width() - ew - 190.0);
            y += 44.0;
        }
        if let Some(said) = &status.said {
            words(&p, pos2(inner.left(), inner.bottom() - 70.0), said, 12.5, if status.cleaned { theme::accent() } else { theme::fg_2() }, inner.width());
        }
        let buttons = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 34.0), vec2(inner.width(), 34.0));
        let total = status.total();
        let busy = matches!(status.state, State::Measuring | State::Cleaning);
        let label = if status.state == State::Cleaning { tr("Cleaning…").to_string() } else { tr!("Clean {size}", size = bytes_said(total)) };
        let yes = Button::new(&label).icon(icons::TRASH).variant(Variant::Danger).size(Size::Sm).enabled(!busy && total > 0 && status.cache_plan != 0).id_salt("quick-clean-yes");
        let yw = yes.desired_width(ui);
        // A press of its own: the press that opened the dialog never cleans.
        if widgets::activated_fresh(&yes.show_at(ui, Rect::from_min_size(pos2(buttons.right() - yw, buttons.top()), vec2(yw, 32.0)))) {
            cx.ctl.quick_clean(Ask::Clean { plan: status.cache_plan });
        }
        let cancel = Button::new(tr("Close")).variant(Variant::Ghost).size(Size::Sm).id_salt("quick-clean-close");
        let cw = cancel.desired_width(ui);
        if cancel.show_at(ui, Rect::from_min_size(pos2(buttons.right() - yw - 8.0 - cw, buttons.top()), vec2(cw, 32.0))).clicked() {
            done = true;
        }
    });
    if done || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close(&ctx);
    }
}

fn move_dialog(ui: &mut Ui, cx: &mut Cx, tile: Rect) {
    let ctx = ui.ctx().clone();
    let status = cx.snap.picture_move.clone();
    let folders = cx.snap.settings.picture_folders.clone();
    let source = crate::controller::move_pictures::vrchat_pictures();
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
        let from = source.as_ref().map_or_else(|| tr("VRChat's picture folder was not found on this computer.").to_string(), |s| tr!("From {folder}", folder = s.display()));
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
        } else if crate::controller::move_pictures::journal_file().is_file() {
            words(&p, pos2(inner.left(), y), tr("An earlier move stopped before it finished: Move finishes it."), 12.5, theme::WARN, inner.width());
        }
        let buttons = Rect::from_min_size(pos2(inner.left(), inner.bottom() - 34.0), vec2(inner.width(), 34.0));
        let moving = status.state == MoveState::Moving;
        let go = Button::new(tr("Move")).icon(icons::FOLDER_OPEN).variant(Variant::Primary).size(Size::Sm).enabled(!moving && choice.is_some() && source.is_some()).hint(tr("Choose where first")).id_salt("move-pictures-go");
        let gw = go.desired_width(ui);
        if go.show_at(ui, Rect::from_min_size(pos2(buttons.right() - gw, buttons.top()), vec2(gw, 32.0))).clicked() {
            if let Some(to) = choice.clone() {
                cx.ctl.move_pictures(to);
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
