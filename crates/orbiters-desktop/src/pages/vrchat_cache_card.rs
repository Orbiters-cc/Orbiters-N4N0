//! Home's card for VRChat's caches (batch 1201 C): their sizes first (measured when the card first shows), then Clean, a
//! second press to confirm, refused while VRChat runs with the reason said (controller/vrchat_cache.rs).

use super::{section, Cx};
use crate::controller::vrchat_cache::{bytes_said, Ask, State, CLOSE_FIRST};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_i18n::tr;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};

/// Whether VRChat runs (nothing is cleaned then).
fn vrchat_runs(cx: &Cx) -> bool {
    cx.snap.vrchat.running || !cx.snap.vrchat.runs.is_empty()
}

pub fn card(ui: &mut Ui, cx: &mut Cx, index: usize) {
    let status = cx.snap.vrchat_cache.clone();
    // Measured once when the card first shows (a measure is a walk of the folders: never on every frame).
    let asked = Id::unique("home-vrchat-cache-asked");
    if status.state == State::Unknown && !ui.ctx().data(|d| d.get_temp::<bool>(asked).unwrap_or(false)) {
        ui.ctx().data_mut(|d| d.insert_temp(asked, true));
        cx.ctl.vrchat_cache(Ask::Measure);
    }
    let confirm_id = Id::unique("home-vrchat-cache-confirm");
    let mut confirm = ui.ctx().data(|d| d.get_temp::<bool>(confirm_id).unwrap_or(false));
    let running = vrchat_runs(cx);
    let total = status.total();
    section(ui, cx, index, icons::BROOM, tr("VRChat's cache"), Some(tr("Worlds, avatars and pictures VRChat downloaded: they come back by themselves when needed")), |ui| {
        // The sizes, each on its row.
        match status.state {
            State::Unknown | State::Measuring if status.sizes.is_empty() => line(ui, tr("Measuring…"), theme::fg_3()),
            _ if status.sizes.is_empty() => line(ui, tr("No cache found."), theme::fg_3()),
            _ => {
                for (kind, bytes) in &status.sizes {
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                    widgets::text(ui.painter(), row.left_center(), Align2::LEFT_CENTER, &Txt::new(kind.says(), 13.0).color(theme::fg_2()));
                    widgets::text(ui.painter(), row.right_center(), Align2::RIGHT_CENTER, &Txt::new(bytes_said(*bytes), 12.5).color(theme::fg_2()).mono());
                }
                widgets::separator(ui);
            }
        }
        if let Some(said) = &status.said {
            line(ui, said, if status.cleaned { theme::accent() } else { theme::fg_3() });
        } else if running {
            line(ui, tr(CLOSE_FIRST), theme::fg_3());
        }
        ui.add_space(6.0);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        let busy = matches!(status.state, State::Measuring | State::Cleaning);
        // Only a finished measure is confirmed: what is cleaned is exactly what it found (review 2, C01).
        let can = !busy && !running && total > 0 && status.plan != 0;
        if confirm && can {
            // The second press: what goes, said on the button itself.
            let words = tr!("Clean {size}", size = bytes_said(total));
            let yes = Button::new(&words).icon(icons::TRASH).variant(Variant::Danger).size(Size::Sm).id_salt("home-vrchat-cache-yes");
            let w = yes.desired_width(ui);
            // A press of its own (the one that showed it never cleans: a double click on Clean VRChat's cache stays a single ask).
            if widgets::activated_fresh(&yes.show_at(ui, Rect::from_min_size(pos2(row.right() - w, row.top()), vec2(w, 32.0)))) {
                cx.ctl.vrchat_cache(Ask::Clean { plan: status.plan });
                confirm = false;
            }
            let no = Button::new(tr("Cancel")).variant(Variant::Ghost).size(Size::Sm).id_salt("home-vrchat-cache-no");
            let nw = no.desired_width(ui);
            if no.show_at(ui, Rect::from_min_size(pos2(row.right() - w - 8.0 - nw, row.top()), vec2(nw, 32.0))).clicked() {
                confirm = false;
            }
        } else {
            let label = match status.state {
                State::Cleaning => tr("Cleaning…").to_string(),
                State::Measuring => tr("Measuring…").to_string(),
                _ => tr("Clean VRChat's cache").to_string(),
            };
            let hint = if running { tr(CLOSE_FIRST) } else { tr("Shows what goes, then asks once more") };
            let clean = Button::new(&label).icon(icons::BROOM).variant(Variant::Secondary).size(Size::Sm).enabled(can).hint(hint).id_salt("home-vrchat-cache-clean");
            let w = clean.desired_width(ui);
            if clean.show_at(ui, Rect::from_min_size(pos2(row.right() - w, row.top()), vec2(w, 32.0))).clicked() {
                confirm = true;
            }
            let again = Button::new(tr("Measure again")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Ghost).size(Size::Sm).enabled(!busy).id_salt("home-vrchat-cache-measure");
            let aw = again.desired_width(ui);
            if again.show_at(ui, Rect::from_min_size(pos2(row.right() - w - 8.0 - aw, row.top()), vec2(aw, 32.0))).clicked() {
                cx.ctl.vrchat_cache(Ask::Measure);
            }
        }
    });
    if running || status.state == State::Cleaning {
        confirm = false;
    }
    ui.ctx().data_mut(|d| d.insert_temp(confirm_id, confirm));
}

fn line(ui: &mut Ui, text: &str, color: egui::Color32) {
    let w = ui.available_width();
    let galley = ui.painter().layout_job(Txt::new(text, 12.5).color(color).line_height(18.0).job(w));
    let (r, _) = ui.allocate_exact_size(vec2(w, galley.size().y + 6.0), Sense::hover());
    ui.painter().galley(pos2(r.left(), r.top() + 3.0), galley, color);
}
