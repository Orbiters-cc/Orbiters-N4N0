//! What the window's VRChat status (`pages::vrchat_status`) and the overlay's sheet (`overlay::orbit::panels::status_sheet`) draw
//! alike (batch 1201 C round 5): a graph's cell, its line and area, and times as the person's clock says them.

use crate::parts::vrchat_service::{Metric, MetricKind};
use egui::{pos2, Color32, Pos2, Rect, Stroke};
use orbiters_ui::theme;

/// A time (Unix seconds) as the person's clock says it: "14:05", or "3 Dec 14:05" on another day.
pub fn when(at: i64) -> String {
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(at) else { return String::new() };
    let t = time::UtcOffset::current_local_offset().map_or(t, |o| t.to_offset(o));
    let now = time::OffsetDateTime::now_utc();
    if t.date() == now.date() {
        format!("{:02}:{:02}", t.hour(), t.minute())
    } else {
        format!("{} {:02}:{:02}", orbiters_i18n::tr!("{day} {month}", day = t.day(), month = orbiters_i18n::tr(month(t.month()))), t.hour(), t.minute())
    }
}

pub fn month(m: time::Month) -> &'static str {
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

/// The range a graph is drawn in: from zero (its area means "this much") to a little over its day's highest step; at least
/// 1 % for the error rate (its usual thousandths of a percent would otherwise fill the box).
pub fn y_range(kind: MetricKind, values: &[f32]) -> (f32, f32) {
    let top = values.iter().copied().filter(|v| v.is_finite()).fold(0.0f32, f32::max);
    let floor = if kind == MetricKind::ApiErrors { 0.01 } else { f32::EPSILON };
    (0.0, (top * 1.1).max(floor))
}

/// A graph in `rect`: its steps on the day's time axis (a gap where no sample fell), a soft area under its line down to
/// zero, all kept inside `rect`. The area is one mesh per run of steps: round 4 drew a convex shape per column, and a column
/// lying flat on the baseline (a step at the day's lowest) made egui's edge smoothing draw thin lines across the window
/// (Enzo's picture of 2026-12-03).
pub fn sparkline(p: &egui::Painter, rect: Rect, m: &Metric, ink: Color32) {
    let p = p.with_clip_rect(rect.expand(1.0).intersect(p.clip_rect()));
    let values: Vec<f32> = m.points.iter().flatten().copied().filter(|v| v.is_finite()).collect();
    let n = m.points.len();
    if values.is_empty() || n == 0 {
        return;
    }
    let (lo, hi) = y_range(m.kind, &values);
    let x = |i: usize| rect.left() + rect.width() * (i as f32 + 0.5) / n as f32;
    let y = |v: f32| rect.bottom() - rect.height() * ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, theme::white(0.06)));
    // The runs of steps that have a value, each drawn on its own: a missing step stays a gap.
    let mut runs: Vec<Vec<Pos2>> = Vec::new();
    let mut run = Vec::new();
    for (i, v) in m.points.iter().enumerate() {
        match v.filter(|v| v.is_finite()) {
            Some(v) => run.push(pos2(x(i), y(v))),
            None if !run.is_empty() => runs.push(std::mem::take(&mut run)),
            None => {}
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    let fill = theme::alpha(ink, if m.kind.rescaled() { 0.08 } else { 0.16 });
    for run in runs {
        if run.len() == 1 {
            p.circle_filled(run[0], 1.5, ink);
            continue;
        }
        let mut mesh = egui::Mesh::default();
        for (k, pt) in run.iter().enumerate() {
            mesh.colored_vertex(*pt, fill);
            mesh.colored_vertex(pos2(pt.x, rect.bottom()), fill);
            if k > 0 {
                let i = k as u32 * 2;
                mesh.add_triangle(i - 2, i - 1, i);
                mesh.add_triangle(i - 1, i + 1, i);
            }
        }
        p.add(egui::Shape::mesh(mesh));
        p.add(egui::Shape::line(run, Stroke::new(1.5, ink)));
    }
}

#[cfg(test)]
mod graph_tests {
    use super::*;

    /// Every graph starts at zero; the error rate's top is at least 1 %, the others a little over their day's highest.
    #[test]
    fn each_graph_has_a_sensible_range() {
        assert_eq!(y_range(MetricKind::ApiErrors, &[0.0, 0.000_003]), (0.0, 0.01));
        let (lo, hi) = y_range(MetricKind::OnlineUsers, &[54_000.0, 103_000.0]);
        assert!(lo == 0.0 && (113_000.0..113_400.0).contains(&hi), "{hi}");
        assert!(y_range(MetricKind::ApiLatency, &[0.0, 0.0]).1 > 0.0);
        assert_eq!(y_range(MetricKind::ApiRequests, &[f32::NAN, 0.5]).1, 0.55);
    }
}

/// What a graph's cell shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// Its points (maybe being read again, or older than a read that failed).
    Plot,
    /// Being read, nothing to show yet.
    Loading,
    /// Not read, and none older to show: "Couldn't load" and its Retry.
    Failed,
}

pub fn cell(m: Option<&Metric>) -> Cell {
    match m {
        Some(m) if !m.points.is_empty() => Cell::Plot,
        Some(m) if m.failed => Cell::Failed,
        _ => Cell::Loading,
    }
}

/// The ink of a graph's line.
pub fn ink(m: &Metric) -> Color32 {
    if m.kind == MetricKind::ApiErrors && m.last > 0.01 { theme::WARN } else { theme::accent() }
}

pub const COULD_NOT_LOAD: &str = orbiters_i18n::mark("Couldn't load");
