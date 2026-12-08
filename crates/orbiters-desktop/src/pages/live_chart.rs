//! The N4N0 page's Live graph (batch 1208), drawn as the website's graph of a run of N4N0 (its admin's "Over time, run by run",
//! `PerfRunChart.jsx`): N4N0 blue, VRChat orange, the whole computer grey, the same in every view; a legend above; a grid of
//! a few round values, the unit beside them; and under the pointer, a line through the second pointed at with every
//! series' value there. Here the legend also says each series' value now, so that the two programs compare at a glance.

use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Shape, Stroke, Ui};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

/// The website's colours for the two programs and the whole computer.
pub const N4N0: Color32 = Color32::from_rgb(0x39, 0x87, 0xe5);
pub const VRCHAT: Color32 = Color32::from_rgb(0xd9, 0x59, 0x26);
pub const WHOLE: Color32 = Color32::from_rgb(0x8b, 0x8b, 0x94);

/// Two points further apart than this (ms) are not joined: nothing was measured between them.
const GAP_MS: u64 = 2_500;

/// One line of the graph.
pub struct Line<'a> {
    pub label: &'a str,
    pub color: Color32,
    /// Drawn dashed: a second measure of the same program.
    pub dashed: bool,
    /// One value a point (`None`: not measured then).
    pub values: Vec<Option<f32>>,
}

/// A graph: the points' times (ms since 1970, oldest first), its lines, a level drawn across it (the headset's budget), and
/// the least height of its scale.
pub struct Graph<'a> {
    pub unit: &'a str,
    pub times: Vec<u64>,
    pub lines: Vec<Line<'a>>,
    pub guide: Option<(f32, String)>,
    pub floor: f32,
    /// How much time it spans, ms (the newest point at its right).
    pub span_ms: u64,
}

/// A value in its unit, as the legend and the pointer say it.
pub fn value(v: Option<f32>, unit: &str) -> String {
    match v {
        None => crate::footprint_view::NONE.to_string(),
        Some(v) if unit == "%" && v >= 10.0 => format!("{v:.0} %"),
        Some(v) if unit == "%" => format!("{v:.1} %"),
        Some(v) => format!("{v:.1} {unit}"),
    }
}

/// The scale's top and its step: about four round steps over the highest value (a tenth of room above it), never under
/// `floor`.
pub fn scale(highest: f32, floor: f32) -> (f32, f32) {
    let want = (highest.max(0.0) * 1.1).max(floor).max(1e-3);
    let raw = want / 4.0;
    let magnitude = 10f32.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * magnitude).find(|s| *s >= raw * 0.999).unwrap_or(10.0 * magnitude);
    ((want / step).ceil() * step, step)
}

/// The runs of points to join, as index ranges: broken where a value is missing or the time between two points is a gap.
pub fn runs(times: &[u64], values: &[Option<f32>]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for i in 0..times.len().min(values.len()) {
        let joined = i > 0 && times[i].saturating_sub(times[i - 1]) <= GAP_MS;
        if values[i].is_none() {
            if let Some(s) = start.take() {
                out.push(s..i);
            }
        } else if let Some(s) = start.filter(|_| !joined) {
            out.push(s..i);
            start = Some(i);
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push(s..times.len().min(values.len()));
    }
    out
}

/// The legend: a dot (a dash for a dashed line) and each line's name, with its value now.
pub fn legend(ui: &mut Ui, graph: &Graph) {
    let width = ui.available_width();
    let items: Vec<(Color32, bool, String)> = graph
        .lines
        .iter()
        .map(|l| (l.color, l.dashed, format!("{}  {}", l.label, value(l.values.last().copied().flatten(), graph.unit))))
        .chain(graph.guide.as_ref().map(|(_, label)| (WHOLE, true, label.clone())))
        .collect();
    // Laid out in rows as wide as the card.
    let galleys: Vec<_> = items.iter().map(|(_, _, t)| ui.painter().layout_job(Txt::new(t, 12.5).color(theme::fg_2()).job(f32::INFINITY))).collect();
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut x = 0.0;
    for (i, g) in galleys.iter().enumerate() {
        let w = 18.0 + g.size().x + 18.0;
        if x + w > width && x > 0.0 {
            rows.push(Vec::new());
            x = 0.0;
        }
        rows.last_mut().unwrap().push(i);
        x += w;
    }
    for row in rows {
        let (r, _) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
        let p = ui.painter();
        let mut x = r.left();
        for i in row {
            let (color, dashed, _) = items[i];
            let c = pos2(x + 5.0, r.center().y);
            if dashed {
                p.add(Shape::dashed_line(&[c - vec2(5.0, 0.0), c + vec2(6.0, 0.0)], Stroke::new(2.0, color), 3.0, 2.0));
            } else {
                p.circle_filled(c, 4.5, color);
            }
            let g = galleys[i].clone();
            let w = g.size().x;
            p.galley(pos2(x + 18.0, r.center().y - g.size().y / 2.0), g, theme::fg_2());
            x += 18.0 + w + 18.0;
        }
    }
}

/// The graph itself, `height` tall, with the values under the pointer. `empty` is said in its middle while it has no point.
pub fn show(ui: &mut Ui, id: Id, graph: &Graph, height: f32, empty: &str) {
    let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let p = ui.painter().clone();
    let label = |t: String| Txt::new(t, 11.0).color(theme::fg_3()).mono();
    let highest = graph.lines.iter().flat_map(|l| l.values.iter().flatten().copied()).chain(graph.guide.as_ref().map(|g| g.0)).fold(0.0f32, f32::max);
    let (top, step) = scale(highest, graph.floor);
    // Room for the scale's numbers on the left, the times under it.
    let left_room = [top, top / 2.0].iter().map(|v| p.layout_job(label(tick(*v, step)).job(f32::INFINITY)).size().x).fold(0.0f32, f32::max) + 10.0;
    let plot = Rect::from_min_max(pos2(outer.left() + left_room, outer.top() + 16.0), pos2(outer.right() - 4.0, outer.bottom() - 20.0));
    let grid = theme::alpha(theme::fg(), 0.07);
    widgets::text(&p, pos2(outer.left(), outer.top() + 4.0), Align2::LEFT_CENTER, &label(graph.unit.to_string()));
    let y_of = |v: f32| plot.bottom() - (v / top).clamp(0.0, 1.0) * plot.height();
    let mut v = 0.0;
    while v <= top + step * 0.01 {
        let y = y_of(v);
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0, grid));
        widgets::text(&p, pos2(plot.left() - 8.0, y), Align2::RIGHT_CENTER, &label(tick(v, step)));
        v += step;
    }
    let newest = graph.times.last().copied().unwrap_or(0);
    let span = graph.span_ms.max(1) as f32;
    let x_of = |t: u64| plot.right() - newest.saturating_sub(t) as f32 / span * plot.width();
    // The times: now at the right, a minute apart.
    let minutes = (graph.span_ms / 60_000).max(1);
    let every = if plot.width() < 360.0 { 2 } else { 1 };
    for m in (0..=minutes).step_by(every) {
        let x = plot.right() - (m * 60_000) as f32 / span * plot.width();
        let words = if m == 0 { tr("now").to_string() } else { orbiters_i18n::tr!("{minutes} min ago", minutes = m) };
        let anchor = if m == 0 { Align2::RIGHT_CENTER } else if m == minutes { Align2::LEFT_CENTER } else { Align2::CENTER_CENTER };
        widgets::text(&p, pos2(x, plot.bottom() + 11.0), anchor, &Txt::new(words, 11.0).color(theme::fg_3()));
    }
    if let Some((level, _)) = &graph.guide {
        let y = y_of(*level);
        p.add(Shape::dashed_line(&[pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.2, theme::alpha(WHOLE, 0.8)), 5.0, 4.0));
    }
    if graph.times.is_empty() {
        widgets::text(&p, plot.center(), Align2::CENTER_CENTER, &Txt::new(empty, 12.5).color(theme::fg_3()));
        return;
    }
    let shown = |i: usize| newest.saturating_sub(graph.times[i]) <= graph.span_ms;
    let clip = p.with_clip_rect(plot.expand2(vec2(0.0, 3.0)));
    for line in &graph.lines {
        for run in runs(&graph.times, &line.values) {
            let points: Vec<egui::Pos2> = run.filter(|i| shown(*i)).filter_map(|i| line.values[i].map(|v| pos2(x_of(graph.times[i]), y_of(v)))).collect();
            match points.len() {
                0 => {}
                1 => {
                    clip.circle_filled(points[0], 1.6, line.color);
                }
                _ if line.dashed => {
                    clip.add(Shape::dashed_line(&points, Stroke::new(1.6, line.color), 4.0, 3.0));
                }
                _ => {
                    clip.add(Shape::line(points, Stroke::new(2.0, line.color)));
                }
            }
        }
    }
    // Under the pointer: the second nearest it, every value there.
    let Some(pointer) = response.hover_pos().filter(|at| plot.expand2(vec2(0.0, 8.0)).contains(*at)) else { return };
    let Some(i) = (0..graph.times.len()).filter(|i| shown(*i)).min_by(|a, b| (x_of(graph.times[*a]) - pointer.x).abs().total_cmp(&(x_of(graph.times[*b]) - pointer.x).abs())) else { return };
    let x = x_of(graph.times[i]);
    p.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.0, theme::alpha(theme::fg(), 0.25)));
    for line in &graph.lines {
        if let Some(v) = line.values[i] {
            p.circle(pos2(x, y_of(v)), 4.0, line.color, Stroke::new(2.0, theme::surface_strong()));
        }
    }
    let ago = newest.saturating_sub(graph.times[i]) / 1000;
    let title = if ago == 0 { tr("now").to_string() } else { orbiters_i18n::tr!("{seconds} s ago", seconds = ago) };
    let mut rows: Vec<(Option<(Color32, bool)>, String, String)> = vec![(None, title, String::new())];
    rows.extend(graph.lines.iter().map(|l| (Some((l.color, l.dashed)), l.label.to_string(), value(l.values[i], graph.unit))));
    tooltip(ui, id, pointer, plot, &rows);
}

/// A number of the scale: as round as its step.
fn tick(v: f32, step: f32) -> String {
    if step < 1.0 && v.fract().abs() > 1e-3 {
        format!("{v:.1}")
    } else {
        format!("{v:.0}")
    }
}

/// The values under the pointer, in a raised box beside it (over the card's edge if it must, never off the window).
fn tooltip(ui: &Ui, id: Id, pointer: egui::Pos2, plot: Rect, rows: &[(Option<(Color32, bool)>, String, String)]) {
    let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, id.with("live-tip")));
    let names: Vec<_> = rows.iter().map(|(c, t, _)| p.layout_job(Txt::new(t, 12.0).color(if c.is_some() { theme::fg_2() } else { theme::fg() }).weight(if c.is_some() { weight::REGULAR } else { weight::SEMIBOLD }).job(f32::INFINITY))).collect();
    let values: Vec<_> = rows.iter().map(|(_, _, v)| p.layout_job(Txt::new(v, 12.0).color(theme::fg()).mono().job(f32::INFINITY))).collect();
    let name_w = names.iter().map(|g| g.size().x).fold(0.0f32, f32::max);
    let value_w = values.iter().map(|g| g.size().x).fold(0.0f32, f32::max);
    let row_h = 18.0;
    let size = vec2(12.0 + 14.0 + name_w + 16.0 + value_w + 12.0, 10.0 + rows.len() as f32 * row_h + 6.0);
    let screen = ui.ctx().content_rect();
    let mut at = pos2(pointer.x + 14.0, (pointer.y - size.y / 2.0).clamp(plot.top() - 8.0, plot.bottom() - size.y + 8.0));
    if at.x + size.x > screen.right() - 8.0 || at.x + size.x > plot.right() + 40.0 {
        at.x = pointer.x - 14.0 - size.x;
    }
    at.x = at.x.clamp(screen.left() + 8.0, (screen.right() - 8.0 - size.x).max(screen.left() + 8.0));
    at.y = at.y.clamp(screen.top() + 8.0, (screen.bottom() - 8.0 - size.y).max(screen.top() + 8.0));
    let r = Rect::from_min_size(at, size);
    p.rect_filled(r.translate(vec2(0.0, 2.0)), theme::radius(10.0), theme::black(0.25));
    p.rect_filled(r, theme::radius(10.0), theme::surface_strong());
    p.rect_stroke(r, theme::radius(10.0), theme::hairline(), egui::StrokeKind::Inside);
    for (k, ((mark, _, _), (name, val))) in rows.iter().zip(names.into_iter().zip(values)).enumerate() {
        let y = r.top() + 8.0 + k as f32 * row_h + row_h / 2.0;
        let mut x = r.left() + 12.0;
        if let Some((color, dashed)) = mark {
            if *dashed {
                p.add(Shape::dashed_line(&[pos2(x, y), pos2(x + 10.0, y)], Stroke::new(2.0, *color), 3.0, 2.0));
            } else {
                p.circle_filled(pos2(x + 4.0, y), 4.0, *color);
            }
            x += 14.0;
        }
        p.galley(pos2(x, y - name.size().y / 2.0), name, theme::fg_2());
        p.galley(pos2(r.right() - 12.0 - val.size().x, y - val.size().y / 2.0), val, theme::fg());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// About four round steps over the highest value, never under the floor.
    #[test]
    fn the_scale_is_round() {
        assert_eq!(scale(41.0, 10.0), (60.0, 20.0));
        assert_eq!(scale(0.4, 10.0), (10.0, 2.5));
        assert_eq!(scale(13.9, 5.0), (20.0, 5.0));
        for highest in [0.0, 0.3, 3.7, 13.9, 41.0, 87.0, 99.0, 100.0, 1234.0] {
            let (top, step) = scale(highest, 1.0);
            let steps = top / step;
            assert!(top >= highest * 1.1 - 1e-3 && (steps - steps.round()).abs() < 1e-3 && (3.0..=8.0).contains(&steps.round()), "{highest}: {top} {step}");
        }
    }

    /// A line breaks where nothing was measured and where seconds are missing.
    #[test]
    fn lines_break_at_gaps() {
        let times = [0, 1000, 2000, 3000, 9000, 10000, 11000];
        let values = [Some(1.0), Some(2.0), None, Some(3.0), Some(4.0), Some(5.0), Some(6.0)];
        assert_eq!(runs(&times, &values), vec![0..2, 3..4, 4..7]);
        assert_eq!(runs(&[], &[]), Vec::<std::ops::Range<usize>>::new());
    }

    #[test]
    fn values_read_in_their_unit() {
        assert_eq!(value(Some(41.26), "%"), "41 %");
        assert_eq!(value(Some(2.04), "%"), "2.0 %");
        assert_eq!(value(Some(11.46), "ms"), "11.5 ms");
        assert_eq!(value(None, "ms"), "—");
    }
}
