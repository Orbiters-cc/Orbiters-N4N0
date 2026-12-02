//! VRChat's status unfolded (batch 1201 C round 4, Enzo: "I would like the VRChat status element to be a foldable, folded by default,
//! with all those info"): beside the window's side, from the side's row, all that status.vrchat.com's public data gives, in Orbiters'
//! own look: the overall state and when it was read, the day's graphs (online users, API latency, requests, error rate), each
//! service in its group with its state, the incidents not resolved with their latest update and when, the maintenance scheduled or
//! under way with its window, and the way to the page itself. One panel, no scroll area inside it; it folds back from its own
//! caret or the side's row.
//!
//! The update texts are VRChat's own words, shown as they are.

use crate::controller::vrchat_service::{event_state, MetricKind, PAGE};
use crate::state::Snapshot;
use egui::{pos2, vec2, Align2, Color32, Id, Pos2, Rect, Stroke};
use orbiters_i18n::tr;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, Size, Variant};

/// A time (Unix seconds) as the person's clock says it: "14:05", or "3 Dec 14:05" on another day.
fn when(at: i64) -> String {
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(at) else { return String::new() };
    let t = time::UtcOffset::current_local_offset().map_or(t, |o| t.to_offset(o));
    let now = time::OffsetDateTime::now_utc();
    if t.date() == now.date() {
        format!("{:02}:{:02}", t.hour(), t.minute())
    } else {
        format!("{} {} {:02}:{:02}", t.day(), orbiters_i18n::tr(month(t.month())), t.hour(), t.minute())
    }
}

fn month(m: time::Month) -> &'static str {
    use time::Month::*;
    match m {
        January => orbiters_i18n::mark("Jan"),
        February => orbiters_i18n::mark("Feb"),
        March => orbiters_i18n::mark("Mar"),
        April => orbiters_i18n::mark("Apr"),
        May => orbiters_i18n::mark("May"),
        June => orbiters_i18n::mark("Jun"),
        July => orbiters_i18n::mark("Jul"),
        August => orbiters_i18n::mark("Aug"),
        September => orbiters_i18n::mark("Sep"),
        October => orbiters_i18n::mark("Oct"),
        November => orbiters_i18n::mark("Nov"),
        December => orbiters_i18n::mark("Dec"),
    }
}

/// A graph: its points as a line over a soft area, in `rect`.
fn sparkline(p: &egui::Painter, rect: Rect, points: &[f32], ink: Color32) {
    if points.len() < 2 {
        return;
    }
    let (lo, hi) = points.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let span = (hi - lo).max(f32::EPSILON);
    let at = |i: usize, v: f32| pos2(rect.left() + rect.width() * i as f32 / (points.len() - 1) as f32, rect.bottom() - rect.height() * ((v - lo) / span));
    let line: Vec<Pos2> = points.iter().enumerate().map(|(i, v)| at(i, *v)).collect();
    let mut area = line.clone();
    area.push(rect.right_bottom());
    area.push(rect.left_bottom());
    // A soft area under the line, as columns (a filled shape of many points is not convex).
    for w in line.windows(2) {
        let quad = vec![w[0], w[1], pos2(w[1].x, rect.bottom()), pos2(w[0].x, rect.bottom())];
        p.add(egui::Shape::convex_polygon(quad, theme::alpha(ink, 0.16), Stroke::NONE));
    }
    p.add(egui::Shape::line(line, Stroke::new(1.5, ink)));
}

/// What the panel needs of height for `snap`'s details, at `width`.
fn height(snap: &Snapshot) -> f32 {
    let d = &snap.vrchat_service.details;
    let graphs = if d.metrics.is_empty() { 30.0 } else { 2.0 * 78.0 + 8.0 };
    let groups = d.services.iter().map(|s| s.group.as_str()).collect::<std::collections::BTreeSet<_>>().len().max(1);
    let per_column = d.services.len().div_ceil(2).max(1) as f32;
    let services = 22.0 + per_column.max(groups as f32) * 22.0;
    let events = d.events.iter().map(|e| if e.update.is_empty() { 52.0 } else { 92.0 }).sum::<f32>();
    56.0 + graphs + 14.0 + services + 14.0 + events + 56.0
}

/// The unfolded details beside the side's row `row`; true when the person folded them from the panel's own caret.
pub fn details(ui: &mut egui::Ui, snap: &Snapshot, row: Rect) -> bool {
    let ctx = ui.ctx().clone();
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
            widgets::text(&p, pos2(inner.left() + 20.0, inner.top() + 32.0), Align2::LEFT_CENTER, &Txt::new(tr!("status.vrchat.com · read at {time}", time = when(d.read_at)), 11.5).color(theme::fg_3()));
        }
        let caret = Rect::from_center_size(pos2(inner.right() - 14.0, inner.top() + 14.0), vec2(30.0, 30.0));
        if widgets::activated(&IconButton::new(icons::CARET_LEFT, orbiters_i18n::mark("Fold")).size(30.0, 14.0).id_salt("vrchat-status-fold").show_at(ui, caret)) {
            fold = true;
        }
        let mut y = inner.top() + 52.0;
        // The day's graphs, two by two.
        if d.metrics.is_empty() {
            widgets::text(&p, pos2(inner.left(), y + 8.0), Align2::LEFT_CENTER, &Txt::new(tr("Graphs: reading…"), 12.0).color(theme::fg_3()));
            y += 30.0;
        } else {
            let cell_w = (inner.width() - 10.0) / 2.0;
            for (i, m) in d.metrics.iter().enumerate() {
                let cell = Rect::from_min_size(pos2(inner.left() + (i % 2) as f32 * (cell_w + 10.0), y + (i / 2) as f32 * 86.0), vec2(cell_w, 78.0));
                p.rect_filled(cell, theme::radius(12.0), theme::white(0.03));
                let head = cell.shrink2(vec2(10.0, 8.0));
                widgets::text(&p, pos2(head.left(), head.top() + 7.0), Align2::LEFT_CENTER, &Txt::new(m.kind.title(), 12.0).weight(weight::MEDIUM).color(theme::fg_2()));
                if let Some(v) = m.kind.value(m.last) {
                    widgets::text(&p, pos2(head.right(), head.top() + 7.0), Align2::RIGHT_CENTER, &Txt::new(v, 12.5).weight(weight::SEMIBOLD).mono());
                }
                let ink = if m.kind == MetricKind::ApiErrors && m.last > 0.01 { theme::WARN } else { theme::accent() };
                sparkline(&p, Rect::from_min_max(pos2(head.left(), head.top() + 20.0), head.max), &m.points, ink);
            }
            y += 2.0 * 86.0;
        }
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
    fold
}
