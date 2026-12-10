//! The N4N0 page's Live graph (batch 1208), drawn as the website's graph of a run of N4N0 (its admin's "Over time, run by run",
//! `PerfRunChart.jsx`): N4N0 blue, VRChat orange, the whole computer grey, the same in every view; a legend above; a grid of
//! a few round values, the unit beside them; and under the pointer, a line through the second pointed at with every
//! series' value there. Here the legend also says each series' value now, so that the two programs compare at a glance.
//! The whole computer is also drawn apart by its stroke (dotted, thinner), not by its colour alone (batch 1208, verification
//! L7: its grey and VRChat's orange are close in light and for colour-blind eyes).

use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Shape, Stroke, Ui};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

/// The website's colours for the two programs.
pub const N4N0: Color32 = Color32::from_rgb(0x39, 0x87, 0xe5);
pub const VRCHAT: Color32 = Color32::from_rgb(0xd9, 0x59, 0x26);

/// The whole computer's grey: lighter than VRChat's orange on a dark page, darker on a light one, so that the two differ in
/// lightness too (and the line is dotted besides).
pub fn whole(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(0xc4, 0xc4, 0xcc)
    } else {
        Color32::from_rgb(0x4a, 0x4a, 0x54)
    }
}

/// How a line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke2 {
    Solid,
    /// A second measure of the same program.
    Dashed,
    /// The whole computer (or card): thinner, dotted.
    Dotted,
}

/// Two points further apart than this many of the cadence are not joined: nothing was measured between them.
const GAP_CADENCES: f32 = 2.5;

/// One line of the graph.
pub struct Line<'a> {
    pub label: &'a str,
    pub color: Color32,
    pub stroke: Stroke2,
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
    /// How much time it spans, ms, and its right edge: now (ms since 1970). Points sit at their real ages: a reading kept from
    /// before the card closed is drawn as old as it is (batch 1208, verification L4).
    pub span_ms: u64,
    pub now_ms: u64,
    /// Whether each point is joined to the one before ([`joined`]): not across a gap, nor (graphics card) across two cards.
    pub joins: Vec<bool>,
    /// The newest point is fresh (within that gap of now): only then does the legend say values "now".
    pub fresh: bool,
    /// A figure said in the legend that is no line of the graph (VRChat's frames per second beside frame times): no mark.
    pub extra_legend: Option<String>,
    /// That figure under the pointer (aligned with `times`), `(label, value)`: no mark either.
    pub extra_tip: Option<(&'a str, Vec<Option<String>>)>,
}

/// The longest time between two joined points, for a cadence.
pub fn gap_ms(every_ms: u64) -> u64 {
    (every_ms.max(1_000) as f32 * GAP_CADENCES) as u64
}

/// Whether a point (at `at`, made at a cadence of `every_ms`) is joined to the one before it: within a gap of the slower of
/// their two cadences, each point bringing its own (re-check of batch 1208, L6: the median of the last twenty broke the line
/// for ten points when a Mac went from a second to 15 s).
pub fn joined(before: (u64, u64), at: (u64, u64)) -> bool {
    at.0.saturating_sub(before.0) <= gap_ms(before.1.max(at.1))
}

/// A value in its unit, as the legend and the pointer say it.
pub fn value(v: Option<f32>, unit: &str) -> String {
    match v {
        None => crate::footprint_view::NONE.to_string(),
        Some(v) if unit == "%" && v >= 10.0 => format!("{v:.0} %"),
        Some(v) if unit == "%" => format!("{v:.1} %"),
        Some(v) if unit == "GB" => crate::footprint_view::mb(v * 1024.0),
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

/// The runs of points to join, as index ranges: broken where a value is missing or a point is not joined to the one before.
pub fn runs(joins: &[bool], values: &[Option<f32>]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for i in 0..joins.len().min(values.len()) {
        let joined = i > 0 && joins[i];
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
        out.push(s..joins.len().min(values.len()));
    }
    out
}

/// A line's mark in the legend and under the pointer, centred on `c`.
fn mark(p: &egui::Painter, c: egui::Pos2, color: Color32, stroke: Stroke2) {
    match stroke {
        Stroke2::Solid => {
            p.circle_filled(c, 4.5, color);
        }
        Stroke2::Dashed => {
            p.add(Shape::dashed_line(&[c - vec2(5.0, 0.0), c + vec2(6.0, 0.0)], Stroke::new(2.0, color), 3.0, 2.0));
        }
        Stroke2::Dotted => {
            for k in 0..3 {
                p.circle_filled(c + vec2(-4.0 + 4.5 * k as f32, 0.0), 1.4, color);
            }
        }
    }
}

/// The legend: each line's mark and name, with its value now (only while the newest point is fresh: a reading from before
/// is never said as now).
pub fn legend(ui: &mut Ui, graph: &Graph) {
    let width = ui.available_width();
    let items = legend_items(graph);
    // Laid out in rows as wide as the card.
    let galleys: Vec<_> = items.iter().map(|(_, _, t)| ui.painter().layout_job(Txt::new(t, 12.5).color(theme::fg_2()).job(f32::INFINITY))).collect();
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut x = 0.0;
    for (i, g) in galleys.iter().enumerate() {
        let w = if items[i].0.is_some() { 18.0 } else { 0.0 } + g.size().x + 18.0;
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
            let lead = match items[i].0 {
                Some((color, stroke)) => {
                    mark(p, pos2(x + 5.0, r.center().y), color, stroke);
                    18.0
                }
                None => 0.0,
            };
            let g = galleys[i].clone();
            let w = g.size().x;
            p.galley(pos2(x + lead, r.center().y - g.size().y / 2.0), g, theme::fg_2());
            x += lead + w + 18.0;
        }
    }
}

/// What the legend says, in order: each line with its mark and its value now, a figure that is no line (no mark), the guide.
fn legend_items(graph: &Graph) -> Vec<(Option<(Color32, Stroke2)>, String)> {
    graph
        .lines
        .iter()
        .map(|l| (Some((l.color, l.stroke)), format!("{}  {}", l.label, value(l.values.last().copied().flatten().filter(|_| graph.fresh), graph.unit))))
        .chain(graph.extra_legend.clone().map(|label| (None, label)))
        .chain(graph.guide.as_ref().map(|(_, label)| (Some((theme::fg_3(), Stroke2::Dashed)), label.clone())))
        .collect()
}

/// The graph itself, `height` tall, with the values under the pointer. `empty` is said in its middle while it has no point.
/// Its rectangle: whether it is on the screen (scrolled to) is what keeps the readings coming.
pub fn show(ui: &mut Ui, id: Id, graph: &Graph, height: f32, empty: &str) -> Rect {
    let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let p = ui.painter().clone();
    let label = |t: String| Txt::new(t, 11.0).color(theme::fg_3()).mono();
    let highest = graph.lines.iter().flat_map(|l| l.values.iter().flatten().copied()).chain(graph.guide.as_ref().map(|g| g.0)).fold(0.0f32, f32::max);
    let (top, step) = if graph.unit == "%" && highest <= 100.0 {
        let (t, s) = scale(highest, graph.floor);
        if t > 100.0 { (100.0, 25.0) } else { (t, s) }
    } else {
        scale(highest, graph.floor)
    };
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
    let now = graph.now_ms;
    let span = graph.span_ms.max(1) as f32;
    let x_of = |t: u64| plot.right() - now.saturating_sub(t) as f32 / span * plot.width();
    // The times: now at the right, a minute apart; one that would touch its neighbour is left out (a longer language), the
    // oldest kept.
    let minutes = (graph.span_ms / 60_000).max(1);
    let mut placed: Vec<(f32, f32, std::sync::Arc<egui::Galley>)> = Vec::new();
    for m in 0..=minutes {
        let x = plot.right() - (m * 60_000) as f32 / span * plot.width();
        let words = if m == 0 { tr("now").to_string() } else { orbiters_i18n::tr!("{minutes} min ago", minutes = m) };
        let g = p.layout_job(Txt::new(words, 11.0).color(theme::fg_3()).job(f32::INFINITY));
        let w = g.size().x;
        let left = if m == 0 { x - w } else if m == minutes { x } else { x - w / 2.0 };
        let clear = |placed: &Vec<(f32, f32, std::sync::Arc<egui::Galley>)>| placed.last().is_none_or(|(l, _, _)| left + w + 10.0 <= *l);
        if !clear(&placed) {
            if m != minutes {
                continue;
            }
            placed.pop();
        }
        placed.push((left, w, g));
    }
    for (left, _, g) in placed {
        let h = g.size().y;
        p.galley(pos2(left, plot.bottom() + 11.0 - h / 2.0), g, theme::fg_3());
    }
    if let Some((level, _)) = &graph.guide {
        let y = y_of(*level);
        p.add(Shape::dashed_line(&[pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.2, theme::alpha(theme::fg_3(), 0.9)), 5.0, 4.0));
    }
    if graph.times.is_empty() {
        widgets::text(&p, plot.center(), Align2::CENTER_CENTER, &Txt::new(empty, 12.5).color(theme::fg_3()));
        return outer;
    }
    let shown = |i: usize| now.saturating_sub(graph.times[i]) <= graph.span_ms;
    let clip = p.with_clip_rect(plot.expand2(vec2(0.0, 3.0)));
    for line in &graph.lines {
        for run in runs(&graph.joins, &line.values) {
            let points: Vec<egui::Pos2> = run.filter(|i| shown(*i)).filter_map(|i| line.values[i].map(|v| pos2(x_of(graph.times[i]), y_of(v)))).collect();
            match (points.len(), line.stroke) {
                (0, _) => {}
                (1, _) => {
                    clip.circle_filled(points[0], 1.6, line.color);
                }
                (_, Stroke2::Dashed) => {
                    clip.add(Shape::dashed_line(&points, Stroke::new(1.6, line.color), 4.0, 3.0));
                }
                (_, Stroke2::Dotted) => {
                    clip.add(Shape::dashed_line(&points, Stroke::new(1.3, line.color), 1.6, 2.4));
                }
                (_, Stroke2::Solid) => {
                    clip.add(Shape::line(points, Stroke::new(2.0, line.color)));
                }
            }
        }
    }
    // Under the pointer: the second nearest it, every value there.
    let Some(pointer) = response.hover_pos().filter(|at| plot.expand2(vec2(0.0, 8.0)).contains(*at)) else { return outer };
    let Some(i) = (0..graph.times.len()).filter(|i| shown(*i)).min_by(|a, b| (x_of(graph.times[*a]) - pointer.x).abs().total_cmp(&(x_of(graph.times[*b]) - pointer.x).abs())) else { return outer };
    let x = x_of(graph.times[i]);
    p.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], Stroke::new(1.0, theme::alpha(theme::fg(), 0.25)));
    for line in &graph.lines {
        if let Some(v) = line.values[i] {
            p.circle(pos2(x, y_of(v)), 4.0, line.color, Stroke::new(2.0, theme::surface_strong()));
        }
    }
    let ago = now.saturating_sub(graph.times[i]) / 1000;
    let title = if ago == 0 { tr("now").to_string() } else { orbiters_i18n::tr!("{seconds} s ago", seconds = ago) };
    let mut rows: Vec<(Option<(Color32, Stroke2)>, String, String)> = vec![(None, title, String::new())];
    rows.extend(graph.lines.iter().map(|l| (Some((l.color, l.stroke)), l.label.to_string(), value(l.values[i], graph.unit))));
    if let Some((label, vals)) = &graph.extra_tip {
        if let Some(Some(v)) = vals.get(i) {
            rows.push((None, (*label).to_string(), v.clone()));
        }
    }
    tooltip(ui, id, pointer, plot, &rows);
    outer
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
fn tooltip(ui: &Ui, id: Id, pointer: egui::Pos2, plot: Rect, rows: &[(Option<(Color32, Stroke2)>, String, String)]) {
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
    for (k, ((mark_of, _, _), (name, val))) in rows.iter().zip(names.into_iter().zip(values)).enumerate() {
        let y = r.top() + 8.0 + k as f32 * row_h + row_h / 2.0;
        let mut x = r.left() + 12.0;
        if let Some((color, stroke)) = mark_of {
            mark(&p, pos2(x + 4.0, y), *color, *stroke);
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

    fn joins_of(points: &[(u64, u64)]) -> Vec<bool> {
        (0..points.len()).map(|i| i > 0 && joined(points[i - 1], points[i])).collect()
    }

    /// A line breaks where nothing was measured and where seconds are missing.
    #[test]
    fn lines_break_at_gaps() {
        let joins = joins_of(&[0, 1000, 2000, 3000, 9000, 10000, 11000].map(|t| (t, 1_000)));
        let values = [Some(1.0), Some(2.0), None, Some(3.0), Some(4.0), Some(5.0), Some(6.0)];
        assert_eq!(runs(&joins, &values), vec![0..2, 3..4, 4..7]);
        assert_eq!(runs(&[], &[]), Vec::<std::ops::Range<usize>>::new());
    }

    /// Batch 1208, verification L6 and its re-check: beside a game a Mac reads every 15 s; its points are joined at that
    /// cadence, each point bringing its own, so the line goes on unbroken the moment the cadence changes (1 s to 15 s and back),
    /// and still breaks where readings are missing.
    #[test]
    fn the_gap_follows_the_cadence() {
        let mut points: Vec<(u64, u64)> = (0..30).map(|k| (1_000_000 + k * 1_000, 1_000)).collect();
        let last = points.last().unwrap().0;
        points.extend((1..10).map(|k| (last + k * 15_000, 15_000)));
        let last = points.last().unwrap().0;
        points.extend((1..5).map(|k| (last + k * 1_000, 1_000)));
        let values = vec![Some(1.0); points.len()];
        assert_eq!(runs(&joins_of(&points), &values), vec![0..points.len()], "no break where the cadence changes");
        // A minute without readings at a 15 s cadence is a gap.
        points.push((points.last().unwrap().0 + 60_000, 15_000));
        assert_eq!(runs(&joins_of(&points), &vec![Some(1.0); points.len()]).len(), 2);
    }

    #[test]
    fn values_read_in_their_unit() {
        assert_eq!(value(Some(41.26), "%"), "41 %");
        assert_eq!(value(Some(2.04), "%"), "2.0 %");
        assert_eq!(value(Some(11.46), "ms"), "11.5 ms");
        assert_eq!(value(Some(0.5), "GB"), "512 MB");
        assert_eq!(value(Some(6.25), "GB"), "6.2 GB");
        assert_eq!(value(None, "ms"), "—");
    }

    /// VRChat's frames per second are a figure beside the frame times, not a line of the graph: no mark of a line in the
    /// legend (it read as a second solid orange line that was nowhere on the graph).
    #[test]
    fn a_figure_that_is_no_line_gets_no_mark() {
        let graph = Graph {
            unit: "ms",
            times: vec![1_000],
            lines: vec![Line { label: "VRChat", color: Color32::RED, stroke: Stroke2::Solid, values: vec![Some(9.3)] }],
            guide: Some((11.1, "One refresh".into())),
            floor: 5.0,
            span_ms: 300_000,
            now_ms: 1_000,
            joins: vec![true],
            fresh: true,
            extra_legend: Some("VRChat FPS  90 FPS".into()),
            extra_tip: None,
        };
        let items = legend_items(&graph);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0], (Some((Color32::RED, Stroke2::Solid)), "VRChat  9.3 ms".to_string()));
        assert_eq!(items[1], (None, "VRChat FPS  90 FPS".to_string()));
        assert!(items[2].0.is_some_and(|(_, s)| s == Stroke2::Dashed));
    }
}
