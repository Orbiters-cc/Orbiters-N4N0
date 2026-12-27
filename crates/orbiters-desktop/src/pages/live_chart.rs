//! The N4N0 page's Live graph (batch 1208), drawn as the website's graph of a run of N4N0 (its admin's "Over time, run by run",
//! `PerfRunChart.jsx`): N4N0 blue, VRChat orange, the whole computer grey, the same in every view; a legend above; a grid of
//! a few round values, the unit beside them; and under the pointer, a line through the second pointed at with every
//! series' value there. Here the legend also says each series' value now, so that the two programs compare at a glance.
//! The whole computer is also drawn apart by its stroke (dotted, thinner), not by its colour alone (batch 1208, verification
//! L7: its grey and VRChat's orange are close in light and for colour-blind eyes).
//!
//! In Retro, which has one colour, the two programs are told apart by form: VRChat's line is quieter and carries diamonds, filled on a
//! solid line and hollow on a dashed one, on the graph, in the legend and under the pointer alike ([`beads`]).

use egui::{pos2, vec2, Align2, Color32, Id, Rect, Sense, Shape, Stroke, Ui};
use orbiters_i18n::tr;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{retro, widgets};

pub use crate::live_graph::*;

/// The whole computer's grey: lighter than VRChat's orange on a dark page, darker on a light one, so that the two differ in
/// lightness too (and the line is dotted besides).
pub fn whole(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(0xc4, 0xc4, 0xcc)
    } else {
        Color32::from_rgb(0x4a, 0x4a, 0x54)
    }
}

/// The colour a line is drawn in: in Retro N4N0's is the brightest.
fn ink(color: Color32) -> Color32 {
    match color {
        _ if !retro::on() => color,
        N4N0 => theme::fg(),
        VRCHAT => theme::accent(),
        _ => theme::fg_3(),
    }
}

/// VRChat's diamond on its lines, in Retro.
fn diamond(p: &egui::Painter, c: egui::Pos2, r: f32, stroke: Stroke2) {
    let points = vec![c - vec2(0.0, r), c + vec2(r, 0.0), c + vec2(0.0, r), c - vec2(r, 0.0)];
    let fill = if stroke == Stroke2::Dashed { theme::ink_900() } else { theme::accent() };
    p.add(Shape::convex_polygon(points, fill, Stroke::new(1.3, theme::accent())));
}

/// How far apart the diamonds are.
const BEADS: f32 = 56.0;

/// Where they are on a line through `points`, left to right: at the same places across the graph whatever moves under them, and at
/// its end when it is too short to pass one.
fn beads(points: &[egui::Pos2], left: f32) -> Vec<egui::Pos2> {
    let mut out = Vec::new();
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut k = ((a.x - left) / BEADS).floor() + 1.0;
        while left + k * BEADS <= b.x {
            out.push(a.lerp(b, (left + k * BEADS - a.x) / (b.x - a.x).max(1e-3)));
            k += 1.0;
        }
    }
    if out.is_empty() {
        out.extend(points.last().copied());
    }
    out
}

/// How strongly a stretch with no frame is shaded.
const REST_SHADE: f32 = 0.08;

/// A line's mark in the legend and under the pointer, centred on `c`.
fn mark(p: &egui::Painter, c: egui::Pos2, color: Color32, stroke: Stroke2) {
    let of_vrchat = retro::on() && color == VRCHAT;
    let color = ink(color);
    match stroke {
        // (There a line's mark is a piece of it.)
        Stroke2::Solid if retro::on() => {
            p.line_segment([c - vec2(6.0, 0.0), c + vec2(7.0, 0.0)], Stroke::new(if of_vrchat { 1.4 } else { 2.6 }, color));
        }
        Stroke2::Solid => {
            p.circle_filled(c, 4.5, color);
        }
        Stroke2::Dashed => {
            p.add(Shape::dashed_line(&[c - vec2(5.0, 0.0), c + vec2(6.0, 0.0)], Stroke::new(2.0, color), 3.0, 2.0));
        }
        Stroke2::Shade => {
            p.rect_filled(Rect::from_center_size(c, vec2(12.0, 12.0)), 0.0, theme::alpha(theme::fg(), 2.0 * REST_SHADE));
        }
        Stroke2::Dotted => {
            for k in 0..3 {
                let at = c + vec2(-4.0 + 4.5 * k as f32, 0.0);
                if retro::on() {
                    p.rect_filled(Rect::from_center_size(at, vec2(2.0, 2.0)), 0.0, color);
                } else {
                    p.circle_filled(at, 1.4, color);
                }
            }
        }
    }
    if of_vrchat {
        diamond(p, c + vec2(0.5, 0.0), 3.6, stroke);
    }
}

/// The legend: each line's mark and name, with its value now (only while the newest point is fresh: a reading from before
/// is never said as now).
pub fn legend(ui: &mut Ui, graph: &Graph) {
    let width = ui.available_width();
    let items = legend_items(graph);
    // Laid out in rows as wide as the card.
    let galleys: Vec<_> = items.iter().map(|(_, t)| ui.painter().layout_job(Txt::new(t, 12.5).color(theme::fg_2()).job(f32::INFINITY))).collect();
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

/// The graph itself, `height` tall, with the values under the pointer. `empty` is said in its middle while it has no point.
/// Its rectangle: whether it is on the screen (scrolled to) is what keeps the readings coming.
pub fn show(ui: &mut Ui, id: Id, graph: &Graph, height: f32, empty: &str) -> Rect {
    let (outer, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let p = ui.painter().clone();
    let label = |t: String| Txt::new(t, 11.0).color(theme::fg_3()).mono();
    let scale = Scale::of(graph);
    // Room for the scale's numbers on the left, the times under it.
    let left_room = scale.ticks.iter().map(|v| p.layout_job(label(tick(*v, scale.step)).job(f32::INFINITY)).size().x).fold(0.0f32, f32::max) + 10.0;
    let plot = Rect::from_min_max(pos2(outer.left() + left_room, outer.top() + 16.0), pos2(outer.right() - 4.0, outer.bottom() - 20.0));
    let grid = theme::alpha(theme::fg(), 0.07);
    widgets::text(&p, pos2(outer.left(), outer.top() + 4.0), Align2::LEFT_CENTER, &label(graph.unit.to_string()));
    let y_of = |v: f32| plot.bottom() - scale.at(v) * plot.height();
    for v in &scale.ticks {
        let y = y_of(*v);
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0, grid));
        widgets::text(&p, pos2(plot.left() - 8.0, y), Align2::RIGHT_CENTER, &label(tick(*v, scale.step)));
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
    // The moments with no frame, under everything: shaded over their own time.
    for (from, to) in rests(graph) {
        let (from, to) = (x_of(from).max(plot.left()), x_of(to));
        if to > plot.left() {
            p.rect_filled(Rect::from_min_max(pos2(from, plot.top()), pos2(to, plot.bottom())), 0.0, theme::alpha(theme::fg(), REST_SHADE));
        }
    }
    if let Some((level, _)) = &graph.guide {
        let y = y_of(*level);
        widgets::text(&p, pos2(plot.left() + 6.0, y - 8.0), Align2::LEFT_CENTER, &Txt::new(guide_words(*level), 11.0).color(theme::fg_2()).mono());
        p.add(Shape::dashed_line(&[pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.2, theme::alpha(theme::fg_3(), 0.9)), 5.0, 4.0));
    }
    if graph.times.is_empty() {
        widgets::text(&p, plot.center(), Align2::CENTER_CENTER, &Txt::new(empty, 12.5).color(theme::fg_3()));
        return outer;
    }
    let shown = |i: usize| now.saturating_sub(graph.times[i]) <= graph.span_ms;
    let clip = p.with_clip_rect(plot.expand2(vec2(0.0, 3.0)));
    for line in &graph.lines {
        let (color, of_vrchat) = (ink(line.color), retro::on() && line.color == VRCHAT);
        for run in runs(&graph.joins, &line.values) {
            let points: Vec<egui::Pos2> = run.filter(|i| shown(*i)).filter_map(|i| line.values[i].map(|v| pos2(x_of(graph.times[i]), y_of(v)))).collect();
            let along = if of_vrchat { beads(&points, plot.left()) } else { Vec::new() };
            match (points.len(), line.stroke) {
                (1, _) if of_vrchat => {}
                (0, _) => {}
                (1, _) => {
                    clip.circle_filled(points[0], 1.6, color);
                }
                (_, Stroke2::Dashed) => {
                    clip.add(Shape::dashed_line(&points, Stroke::new(1.6, color), 4.0, 3.0));
                }
                (_, Stroke2::Shade) => {}
                (_, Stroke2::Dotted) => {
                    clip.add(Shape::dashed_line(&points, Stroke::new(1.3, color), 1.6, 2.4));
                }
                (_, Stroke2::Solid) => {
                    clip.add(Shape::line(points, Stroke::new(if of_vrchat { 1.4 } else { 2.0 }, color)));
                }
            }
            for at in along {
                diamond(&clip, at, 3.6, line.stroke);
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
            let at = pos2(x, y_of(v));
            if retro::on() && line.color == VRCHAT {
                diamond(&p, at, 5.5, line.stroke);
            } else if retro::on() {
                p.rect_filled(Rect::from_center_size(at, vec2(11.0, 11.0)), 0.0, theme::surface_strong());
                p.rect_filled(Rect::from_center_size(at, vec2(7.0, 7.0)), 0.0, ink(line.color));
            } else {
                p.circle(at, 4.0, line.color, Stroke::new(2.0, theme::surface_strong()));
            }
        }
    }
    let ago = now.saturating_sub(graph.times[i]) / 1000;
    let title = if ago == 0 { tr("now").to_string() } else { orbiters_i18n::tr!("{seconds} s ago", seconds = ago) };
    let mut rows: Vec<(Option<(Color32, Stroke2)>, String, String)> = vec![(None, title, String::new())];
    rows.extend(graph.lines.iter().enumerate().map(|(k, l)| (Some((l.color, l.stroke)), l.label.to_string(), said_at(graph, k, i))));
    if let Some((label, vals)) = &graph.extra_tip {
        if let Some(Some(v)) = vals.get(i) {
            rows.push((None, (*label).to_string(), v.clone()));
        }
    }
    tooltip(ui, id, pointer, plot, &rows);
    outer
}

/// The values under the pointer, in a raised box beside it (over the card's edge if it must, never off the window).
fn tooltip(ui: &Ui, id: Id, pointer: egui::Pos2, plot: Rect, rows: &[(Option<(Color32, Stroke2)>, String, String)]) {
    let p = orbiters_ui::front::painter(ui.ctx(), egui::LayerId::new(egui::Order::Tooltip, id.with("live-tip")));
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

    /// Retro's diamonds stand still across the graph as its line moves under them, are on the line, and a line too short for one has
    /// one all the same: it would be taken for N4N0's.
    #[test]
    fn every_line_of_vrchat_carries_its_mark() {
        let line = |from: f32, n: usize| (0..n).map(|k| pos2(from + 10.0 * k as f32, 100.0 + from + 10.0 * k as f32)).collect::<Vec<_>>();
        let seen = beads(&line(3.0, 30), 0.0);
        assert_eq!(seen.iter().map(|p| p.x.round()).collect::<Vec<_>>(), vec![56.0, 112.0, 168.0, 224.0, 280.0]);
        assert!(seen.iter().all(|p| (p.y - p.x - 100.0).abs() < 1e-2), "{seen:?}");
        assert_eq!(beads(&line(60.0, 3), 0.0), vec![pos2(80.0, 180.0)]);
        assert_eq!(beads(&line(60.0, 1), 0.0).len(), 1);
        assert!(beads(&[], 0.0).is_empty());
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
            hint: None,
            resting: Vec::new(),
        };
        let items = legend_items(&graph);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0], (Some((Color32::RED, Stroke2::Solid)), "VRChat  9.3 ms".to_string()));
        assert_eq!(items[1], (None, "VRChat FPS  90 FPS".to_string()));
        assert!(items[2].0.is_some_and(|(_, s)| s == Stroke2::Dashed));
    }
}
