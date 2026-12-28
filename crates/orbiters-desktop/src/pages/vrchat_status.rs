//! VRChat's status unfolded (batch 1201 C round 4, Enzo: "I would like the VRChat status element to be a foldable, folded by default,
//! with all those info"): beside the window's side, from the side's row, all that status.vrchat.com's public data gives, in Orbiters'
//! own look: the overall state and when it was read, the day's graphs (online users, API latency, requests, error rate), each
//! service in its group with its state, the incidents not resolved with their latest update and when, the maintenance scheduled or
//! under way with its window, and the way to the page itself. One panel, no scroll area inside it; it folds back from its own
//! caret, the side's row or a press anywhere else.
//!
//! The update texts are VRChat's own words, shown as they are.
//!
//! Round 5: each graph shows as soon as it came, the last copy (kept on disk by the service) at once while it is read again;
//! one still being read shimmers, one that could not be read says so with its Retry. Showing the panel asks the service to
//! read again when what it has is older than a minute (`controller::vrchat_service::stale`).

use crate::backend::Ctl;
use crate::controller::vrchat_service::{event_state, MetricKind, PAGE};
use crate::status_view::{cell, ink, sparkline, when, Cell, COULD_NOT_LOAD};
use crate::state::Snapshot;
use egui::{pos2, vec2, Align2, Id, Rect, Stroke};
use orbiters_i18n::tr;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Size, Variant};

/// Whether the details are shown for the first frame since they were not (`id` keeps the frame they last showed).
fn just_shown(ctx: &egui::Context, id: Id) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data(|d| d.get_temp::<u64>(id));
    ctx.data_mut(|d| d.insert_temp(id, pass));
    last.is_none_or(|l| l + 1 < pass)
}

/// What the panel needs of height for `snap`'s details, at `width`.
fn height(snap: &Snapshot) -> f32 {
    let d = &snap.vrchat_service.details;
    let graphs = 2.0 * 78.0 + 8.0;
    let groups = d.services.iter().map(|s| s.group.as_str()).collect::<std::collections::BTreeSet<_>>().len().max(1);
    let per_column = d.services.len().div_ceil(2).max(1) as f32;
    let services = if d.services.is_empty() { 40.0 } else { 22.0 + per_column.max(groups as f32) * 22.0 };
    let events = d.events.iter().map(|e| if e.update.is_empty() { 52.0 } else { 92.0 }).sum::<f32>();
    56.0 + graphs + 14.0 + services + 14.0 + events + 56.0
}

/// Whether the pointer went down this frame outside the details at `rect` and the row `row`, whose own press folds them.
fn pressed_elsewhere(ctx: &egui::Context, rect: Rect, row: Rect) -> bool {
    ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !rect.contains(at) && !row.contains(at)))
}

/// The unfolded details beside the side's row `row`; true when the person folded them: the panel's own caret, or a press
/// anywhere outside of it (which does what it was made on all the same).
pub fn details(ui: &mut egui::Ui, snap: &Snapshot, ctl: &Ctl, row: Rect) -> bool {
    let ctx = ui.ctx().clone();
    if just_shown(&ctx, Id::unique("vrchat-status-shown")) {
        ctl.vrchat_status(false);
    }
    let screen = ctx.content_rect();
    let status = &snap.vrchat_service;
    let d = &status.details;
    let width = 420.0_f32.min(screen.width() - row.right() - 32.0).max(300.0);
    let h = height(snap).min(screen.height() - 32.0);
    let top = (row.bottom() - h).clamp(16.0, (screen.bottom() - h - 16.0).max(16.0));
    let rect = Rect::from_min_size(pos2(row.right() + 12.0, top), vec2(width, h));
    let mut fold = false;
    orbiters_ui::front::area(&ctx, Id::unique("vrchat-status-details"), egui::Order::Foreground, true).fixed_pos(rect.min).interactable(true).show(&ctx, |ui| {
        ui.set_min_size(rect.size());
        widgets::panel(ui.painter(), rect, 18.0);
        let inner = rect.shrink(18.0);
        let p = ui.painter().clone();
        // The overall state, and when it was read.
        let tone = crate::appearance::service_tone(status.health);
        p.circle_filled(pos2(inner.left() + 6.0, inner.top() + 12.0), 5.0, tone.color());
        widgets::text_truncated(&p, pos2(inner.left() + 20.0, inner.top() + 12.0), Align2::LEFT_CENTER, &Txt::new(status.health.says(), 16.0).weight(weight::SEMIBOLD), inner.width() - 60.0);
        if d.read_at > 0 {
            // A read that failed leaves the last one up, said with its time.
            let (line, color) = if d.failed { (tr!("Couldn't update: shown from {time}", time = when(d.read_at)), theme::WARN) } else { (tr!("status.vrchat.com · read at {time}", time = when(d.read_at)), theme::fg_3()) };
            widgets::text_truncated(&p, pos2(inner.left() + 20.0, inner.top() + 32.0), Align2::LEFT_CENTER, &Txt::new(line, 11.5).color(color), inner.width() - 60.0);
        }
        let caret = Rect::from_center_size(pos2(inner.right() - 14.0, inner.top() + 14.0), vec2(30.0, 30.0));
        if widgets::activated(&IconButton::new(icons::CARET_LEFT, orbiters_i18n::mark("Fold")).size(30.0, 14.0).id_salt("vrchat-status-fold").show_at(ui, caret)) {
            fold = true;
        }
        let mut y = inner.top() + 52.0;
        // The day's graphs, two by two: each as soon as it came, shimmering while it is first read, or not read with a Retry.
        let cell_w = (inner.width() - 10.0) / 2.0;
        for (i, kind) in MetricKind::ALL.iter().enumerate() {
            let rect = Rect::from_min_size(pos2(inner.left() + (i % 2) as f32 * (cell_w + 10.0), y + (i / 2) as f32 * 86.0), vec2(cell_w, 78.0));
            p.rect_filled(rect, theme::radius(12.0), theme::white(0.03));
            let head = rect.shrink2(vec2(10.0, 8.0));
            widgets::text_truncated(&p, pos2(head.left(), head.top() + 7.0), Align2::LEFT_CENTER, &Txt::new(kind.title(), 12.0).weight(weight::MEDIUM).color(theme::fg_2()), head.width() - 70.0);
            let plot = Rect::from_min_max(pos2(head.left(), head.top() + 20.0), head.max);
            let m = d.metric(*kind);
            match (cell(m), m) {
                (Cell::Plot, Some(m)) => {
                    if let Some(v) = m.kind.value(m.last) {
                        let v = Txt::new(v, 12.5).weight(weight::SEMIBOLD).mono().color(if m.failed { theme::fg_3() } else { theme::fg() });
                        widgets::text(&p, pos2(head.right(), head.top() + 7.0), Align2::RIGHT_CENTER, &v);
                    }
                    sparkline(&p, plot, m, if m.failed { theme::fg_3() } else { ink(m) });
                    if m.failed {
                        let mark = Rect::from_center_size(pos2(head.right() - 6.0, plot.top() + 8.0), vec2(16.0, 16.0));
                        widgets::icon(&p, mark.center(), icons::WARNING, 12.0, theme::WARN);
                        ui.interact(mark, Id::unique(("vrchat-status-stale", i)), egui::Sense::hover()).on_hover_text(tr!("Couldn't update: shown from {time}", time = when(m.read_at)));
                    }
                }
                (Cell::Failed, _) => {
                    widgets::text(&p, pos2(plot.left(), plot.center().y), Align2::LEFT_CENTER, &Txt::new(tr(COULD_NOT_LOAD), 12.0).color(theme::fg_3()));
                    let retry = Button::new(tr("Retry")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Ghost).size(Size::Sm).id_salt(("vrchat-status-retry", i));
                    let rw = retry.desired_width(ui).min(plot.width() * 0.6);
                    if widgets::activated(&retry.show_at(ui, Rect::from_min_size(pos2(plot.right() - rw, plot.center().y - 14.0), vec2(rw, 28.0)))) {
                        ctl.vrchat_status(true);
                    }
                }
                _ => orbiters_ui::feedback::shimmer(&p, plot.shrink2(vec2(0.0, 4.0)), 8.0),
            }
        }
        y += 2.0 * 86.0;
        y += 6.0;
        // The services, a group per column.
        let mut groups: Vec<&str> = Vec::new();
        for s in &d.services {
            if !groups.contains(&s.group.as_str()) {
                groups.push(&s.group);
            }
        }
        let col_w = (inner.width() - 10.0) / 2.0;
        let mut bottom = y;
        if groups.is_empty() {
            // Never read (or not for a day): reading, or what failed and its Retry.
            let said = if d.loading { tr("Reading status.vrchat.com…") } else { tr("Couldn't read status.vrchat.com") };
            widgets::text_truncated(&p, pos2(inner.left(), y + 14.0), Align2::LEFT_CENTER, &Txt::new(said, 12.5).color(theme::fg_3()), inner.width() - 100.0);
            let retry = Button::new(tr("Retry")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Ghost).size(Size::Sm).id_salt("vrchat-status-retry-summary");
            if !d.loading && widgets::activated(&retry.show_at(ui, Rect::from_min_size(pos2(inner.right() - 92.0, y), vec2(92.0, 28.0)))) {
                ctl.vrchat_status(true);
            }
            bottom = y + 30.0;
        }
        for (c, g) in groups.iter().take(2).enumerate() {
            let x = inner.left() + c as f32 * (col_w + 10.0);
            let mut yy = y;
            let name = if g.is_empty() { tr("Services").to_string() } else { g.to_uppercase() };
            widgets::text_truncated(&p, pos2(x, yy + 8.0), Align2::LEFT_CENTER, &Txt::new(name, 10.5).weight(weight::SEMIBOLD).color(theme::fg_3()), col_w);
            yy += 22.0;
            for s in d.services.iter().filter(|s| s.group.as_str() == *g) {
                p.circle_filled(pos2(x + 4.0, yy + 9.0), 3.5, crate::appearance::service_tone(s.state.health()).color());
                widgets::text_truncated(&p, pos2(x + 14.0, yy + 9.0), Align2::LEFT_CENTER, &Txt::new(&s.name, 12.5), col_w - 14.0);
                yy += 22.0;
            }
            bottom = bottom.max(yy);
        }
        y = bottom + 10.0;
        // Incidents and maintenance.
        for e in &d.events {
            p.line_segment([pos2(inner.left(), y), pos2(inner.right(), y)], Stroke::new(1.0, theme::white(0.06)));
            y += 8.0;
            let kind = if e.maintenance { tr("Maintenance") } else { tr("Incident") };
            widgets::text_truncated(&p, pos2(inner.left(), y + 8.0), Align2::LEFT_CENTER, &Txt::new(&e.name, 13.5).weight(weight::SEMIBOLD), inner.width() - 110.0);
            widgets::text(&p, pos2(inner.right(), y + 8.0), Align2::RIGHT_CENTER, &Txt::new(event_state(e), 11.5).color(theme::WARN));
            y += 22.0;
            let window = match (e.from, e.until) {
                (Some(a), Some(b)) => tr!("{kind}, {from} to {until}", kind = kind, from = when(a), until = when(b)),
                _ if e.at > 0 => tr!("{kind}, updated {time}", kind = kind, time = when(e.at)),
                _ => kind.to_string(),
            };
            widgets::text_truncated(&p, pos2(inner.left(), y + 6.0), Align2::LEFT_CENTER, &Txt::new(window, 11.5).color(theme::fg_3()), inner.width());
            y += 18.0;
            if !e.update.is_empty() {
                // At most three lines of VRChat's own words.
                let mut job = Txt::new(&e.update, 12.0).color(theme::fg_2()).line_height(16.0).job(inner.width());
                job.wrap.max_rows = 3;
                let galley = p.layout_job(job);
                let gh = galley.size().y;
                p.galley(pos2(inner.left(), y), galley, theme::fg_2());
                y += gh + 6.0;
            }
        }
        // The page itself.
        let open = Button::new(tr("Open status.vrchat.com")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Secondary).size(Size::Sm).id_salt("vrchat-status-open");
        let ow = open.desired_width(ui);
        if open.show_at(ui, Rect::from_min_size(pos2(inner.left(), inner.bottom() - 32.0), vec2(ow.min(inner.width()), 32.0))).clicked() {
            let _ = crate::controller::open_url(PAGE);
        }
    });
    fold || pressed_elsewhere(&ctx, rect, row)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Batch 1260: a press anywhere but on the details or on their row folds them; the row's own press is the row's to answer.
    #[test]
    fn a_press_outside_folds_the_details_and_one_inside_does_not() {
        let (rect, row) = (Rect::from_min_size(pos2(230.0, 80.0), vec2(420.0, 400.0)), Rect::from_min_size(pos2(12.0, 440.0), vec2(200.0, 40.0)));
        let ctx = egui::Context::default();
        let mut at = |place: egui::Pos2, button: egui::PointerButton| {
            let mut told = false;
            for pressed in [true, false] {
                let events = vec![egui::Event::PointerMoved(place), egui::Event::PointerButton { pos: place, button, pressed, modifiers: Default::default() }];
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1200.0, 700.0))), events, ..Default::default() }, |ui| told |= pressed_elsewhere(ui.ctx(), rect, row));
                out.textures_delta.clear();
            }
            told
        };
        use egui::PointerButton::{Primary, Secondary};
        assert!(at(pos2(900.0, 300.0), Primary) && at(pos2(60.0, 60.0), Primary) && at(pos2(900.0, 300.0), Secondary));
        assert!(!at(rect.center(), Primary) && !at(row.center(), Primary));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| assert!(!pressed_elsewhere(ui.ctx(), rect, row), "the pointer resting outside is no press"));
        out.textures_delta.clear();
    }
}
