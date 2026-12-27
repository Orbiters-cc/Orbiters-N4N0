//! What N4N0 costs beside VRChat over the last five minutes, as graphs: which lines a view has, their scale, their gaps and what is
//! said of them. The service's recorder makes the points (`crate::perf::recorder`); Settings' Live card (`crate::pages::live_chart`)
//! and the menus' Footprint page (`crate::overlay`, its own drawing) show the same graphs from here.

use crate::perf::live::{LivePoint, SPAN_S};
use egui::Color32;
use orbiters_i18n::tr;
use std::collections::VecDeque;

/// The website's colours for the two programs.
pub const N4N0: Color32 = Color32::from_rgb(0x39, 0x87, 0xe5);
pub const VRCHAT: Color32 = Color32::from_rgb(0xd9, 0x59, 0x26);

/// How a line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke2 {
    Solid,
    /// A second measure of the same program.
    Dashed,
    /// The whole computer (or card): thinner, dotted.
    Dotted,
    /// No line: a stretch of the graph's ground ([`Graph::resting`]).
    Shade,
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
    /// Said first in the legend, with no mark: how to read the graph ("Lower is better").
    pub hint: Option<&'a str>,
    /// Each point at which N4N0 drew no frame at all, and how long that point stands for, ms: no work and no missing reading. Its
    /// stretch is shaded. Empty in the views it says nothing of.
    pub resting: Vec<Option<u64>>,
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

/// A graph's scale: its top, the values written beside it, and where a value stands.
pub struct Scale {
    pub top: f32,
    pub ticks: Vec<f32>,
    pub step: f32,
}

impl Scale {
    /// From 0, even all the way up: a height read is a share of what the line at the top allows.
    pub fn of(graph: &Graph) -> Self {
        let guide = graph.guide.as_ref().map(|g| g.0);
        let measured = graph.lines.iter().flat_map(|l| l.values.iter().flatten().copied()).fold(0.0f32, f32::max);
        let highest = measured.max(guide.unwrap_or(0.0));
        let (mut top, mut step) = scale(highest, graph.floor);
        if graph.unit == "%" && highest <= 100.0 && top > 100.0 {
            (top, step) = (100.0, 25.0);
        }
        // With a line, only a little over it (room for its words), or over what was measured.
        if let Some(guide) = guide {
            top = (guide * 1.2).max(measured * 1.08).max(graph.floor);
        }
        let ticks = (0..=(top / step + 0.01) as usize).map(|k| k as f32 * step).collect();
        Self { top, ticks, step }
    }

    /// Where `v` stands: 0 at the foot, 1 at the top.
    pub fn at(&self, v: f32) -> f32 {
        (v / self.top).clamp(0.0, 1.0)
    }
}

/// The stretches of time with no frame drawn, as (from, to) ms since 1970, joined where one follows the other.
pub fn rests(graph: &Graph) -> Vec<(u64, u64)> {
    let mut out: Vec<(u64, u64)> = Vec::new();
    for (at, rest) in graph.times.iter().zip(&graph.resting) {
        let Some(over) = rest else { continue };
        let from = at.saturating_sub(*over);
        match out.last_mut() {
            Some(last) if from <= last.1 + 500 => last.1 = *at,
            _ => out.push((from, *at)),
        }
    }
    out
}

/// What a line drew at a point, in words: the value, or that no frame was drawn.
pub fn said_at(graph: &Graph, line: usize, point: usize) -> String {
    if line == 0 && graph.resting.get(point).is_some_and(Option::is_some) {
        return tr("no frame").to_string();
    }
    value(graph.lines[line].values[point], graph.unit)
}

/// The words on the guide itself: its level and the rate it comes from.
pub fn guide_words(level: f32) -> String {
    format!("{level:.1} ms · {:.0} Hz", 1000.0 / level.max(0.01)) // i18n: not shown (units)
}

/// What the legend says, in order: how to read it, each line with its mark and its value now, a figure that is no line (no mark),
/// the guide, and the shade of the moments with no frame.
pub fn legend_items(graph: &Graph) -> Vec<(Option<(Color32, Stroke2)>, String)> {
    let last = graph.times.len().checked_sub(1).filter(|_| graph.fresh);
    let grey = Color32::from_gray(0x90);
    graph
        .hint
        .map(|h| (None, h.to_string()))
        .into_iter()
        .chain(graph.lines.iter().enumerate().map(|(i, l)| {
            let now = last.map_or_else(|| value(None, graph.unit), |at| said_at(graph, i, at));
            (Some((l.color, l.stroke)), format!("{}  {now}", l.label))
        }))
        .chain(graph.extra_legend.clone().map(|label| (None, label)))
        .chain(graph.guide.as_ref().map(|(_, label)| (Some((grey, Stroke2::Dashed)), label.clone())))
        .chain(graph.resting.iter().any(Option::is_some).then(|| (Some((grey, Stroke2::Shade)), tr("At rest: no frame to draw").to_string())))
        .collect()
}

/// A number of the scale: as round as its step.
pub fn tick(v: f32, step: f32) -> String {
    if step < 1.0 && v.fract().abs() > 1e-3 {
        format!("{v:.1}")
    } else {
        format!("{v:.0}")
    }
}

/// What the Live graph compares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LiveView {
    #[default]
    FrameTime,
    Processor,
    GraphicsCard,
    Memory,
}

/// What the Live card says of its points at `now_ms` (batch 1208, verification L4): kept from before it closed, they are drawn
/// at their real ages, and only the newest, when fresh, says what runs now (VR or the desktop, the headset's rate).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiveFacts {
    /// How often points come now, ms: as the service says (a second when it says nothing).
    pub every_ms: u64,
    /// The newest point, when within a gap of now.
    pub fresh: Option<LivePoint>,
    /// From it: VRChat's frames from SteamVR (VR), N4N0's loop running, window loop fallback, one refresh of the headset.
    pub vr: bool,
    pub ours: bool,
    pub window: bool,
    pub headset_ms: Option<f32>,
    /// Out of VR: one refresh of the screen the loop that drew is on, when it said its rate.
    pub screen_ms: Option<f32>,
}

/// Freshness goes by the service's cadence now, or the newest point's own if slower (re-check of batch 1208, L4/L6: the
/// median of the last twenty intervals blanked the readings for ten points after the cadence changed).
pub fn live_facts(points: &VecDeque<LivePoint>, now_ms: u64, every_said_ms: u32) -> LiveFacts {
    let every_ms = u64::from(every_said_ms).max(1_000);
    let fresh = points.back().copied().filter(|p| now_ms.saturating_sub(p.at_ms) <= gap_ms(every_ms.max(point_every(p))));
    let vrchat = fresh.and_then(|p| p.vrchat);
    LiveFacts {
        every_ms,
        fresh,
        vr: vrchat.is_some() || fresh.is_some_and(|p| p.n4n0_vr),
        ours: fresh.is_some_and(|p| p.n4n0_ms.is_some()),
        window: fresh.is_some_and(|p| p.n4n0_window),
        headset_ms: vrchat.and_then(|v| v.budget_ms).or_else(|| fresh.filter(|p| p.n4n0_vr).and_then(|p| p.refresh_hz).map(orbiters_booster::frames::budget_ms)),
        screen_ms: fresh.filter(|p| !p.n4n0_vr && p.vrchat.is_none()).and_then(|p| p.refresh_hz).map(orbiters_booster::frames::budget_ms),
    }
}

/// How often points came when this one was made, ms (a second for a point that does not say).
fn point_every(p: &LivePoint) -> u64 {
    u64::from(p.every_ms).max(1_000)
}

/// Whether each point is joined to the one before: within a gap of their own cadences, and, for the graphics card
/// (`by_card`), on the same card (re-check of batch 1208: the window's Intel card shown before VRChat started on the RTX
/// would otherwise run on into it, under its name).
pub fn live_joins(points: &VecDeque<LivePoint>, by_card: bool) -> Vec<bool> {
    (0..points.len())
        .map(|i| {
            i > 0 && {
                let (a, b) = (&points[i - 1], &points[i]);
                joined((a.at_ms, point_every(a)), (b.at_ms, point_every(b))) && (!by_card || a.card == b.card)
            }
        })
        .collect()
}


/// The graph of `view` over the last five minutes of `points`. `now_ms`: its right edge. `whole`: the whole computer's grey, on the
/// ground it is drawn on. `screen_ms`: one refresh of the screen it is looked at on, where the one who draws it knows it (out of VR).
pub fn graph(view: LiveView, points: &VecDeque<LivePoint>, now_ms: u64, facts: &LiveFacts, whole: Color32, screen_ms: Option<f32>) -> Graph<'static> {
    let of = |f: &dyn Fn(&LivePoint) -> Option<f32>| points.iter().map(f).collect::<Vec<_>>();
    let solid = |label: &'static str, color, values| Line { label, color, stroke: Stroke2::Solid, values };
    let three = |values: &dyn Fn(usize) -> Vec<Option<f32>>, all: &'static str| {
        vec![solid("N4N0", N4N0, values(0)), solid("VRChat", VRCHAT, values(1)), Line { label: all, color: whole, stroke: Stroke2::Dotted, values: values(2) }]
    };
    let mut graph = Graph {
        unit: "%",
        times: points.iter().map(|p| p.at_ms).collect(),
        lines: Vec::new(),
        guide: None,
        floor: 10.0,
        span_ms: SPAN_S * 1000,
        now_ms,
        joins: live_joins(points, view == LiveView::GraphicsCard),
        fresh: facts.fresh.is_some(),
        extra_legend: None,
        extra_tip: None,
        hint: None,
        resting: Vec::new(),
    };
    match view {
        LiveView::FrameTime => {
            graph.unit = "ms"; // i18n: not shown (a unit)
            graph.floor = 5.0;
            graph.hint = Some(tr("Lower is better"));
            graph.lines = vec![solid("N4N0", N4N0, of(&|p| p.n4n0_ms))];
            graph.resting = points.iter().map(|p| p.n4n0_ms.is_none().then(|| point_every(p))).collect();
            // VRChat's lines while some of the five minutes has them; what is said of them, from the newest point only.
            if points.iter().any(|p| p.vrchat.is_some()) {
                graph.lines.push(solid(tr("VRChat · graphics card"), VRCHAT, of(&|p| p.vrchat.map(|v| v.gpu_ms))));
                graph.lines.push(Line { label: tr("VRChat · processor"), color: VRCHAT, stroke: Stroke2::Dashed, values: of(&|p| p.vrchat.map(|v| v.cpu_ms)) });
                let fps = |v: crate::perf::live::LiveFrames| format!("{:.0} FPS", v.fps); // i18n: not shown (a unit)
                graph.extra_legend = Some(format!("{}  {}", tr("VRChat FPS"), facts.fresh.and_then(|p| p.vrchat).map_or_else(|| crate::footprint_view::NONE.to_string(), fps)));
                graph.extra_tip = Some((tr("VRChat FPS"), points.iter().map(|p| p.vrchat.map(fps)).collect()));
            }
            // In VR the headset's refresh alone (none when SteamVR did not say it), else the screen's.
            let hz = |ms: f32| format!("{:.0}", 1000.0 / ms.max(0.01));
            graph.guide = if facts.vr {
                facts.headset_ms.map(|ms| (ms, orbiters_i18n::tr!("Smooth in your headset at {rate} Hz: at most {ms} ms", rate = hz(ms), ms = format!("{ms:.1}"))))
            } else {
                screen_ms.or(facts.screen_ms).map(|ms| (ms, orbiters_i18n::tr!("Smooth on this screen at {rate} Hz: at most {ms} ms", rate = hz(ms), ms = format!("{ms:.1}"))))
            };
        }
        LiveView::Processor => graph.lines = three(&|i| of(&|p| p.cpu[i]), tr("Whole computer")),
        LiveView::GraphicsCard => graph.lines = three(&|i| of(&|p| p.gpu[i]), tr("Whole card")),
        LiveView::Memory => {
            graph.unit = "GB"; // i18n: not shown (a unit)
            graph.floor = 1.0;
            graph.lines = three(&|i| of(&|p| p.mem_mb[i].map(|mb| mb / 1024.0)), tr("Whole computer"));
        }
    }
    graph
}

/// Where a line's marks are, for a look of one colour, along `points`, left to right, `apart` from each other: at the same places
/// across the graph whatever moves under them, and at its end when it is too short to pass one.
pub fn beads(points: &[egui::Pos2], left: f32, apart: f32) -> Vec<egui::Pos2> {
    let mut out = Vec::new();
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut k = ((a.x - left) / apart).floor() + 1.0;
        while left + k * apart <= b.x {
            out.push(a.lerp(b, (left + k * apart - a.x) / (b.x - a.x).max(1e-3)));
            k += 1.0;
        }
    }
    if out.is_empty() {
        out.extend(points.last().copied());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(ms: &[Option<f32>], hz: Option<f32>) -> VecDeque<LivePoint> {
        ms.iter().enumerate().map(|(i, ms)| LivePoint { seq: i as u64 + 1, at_ms: 1_000_000 + i as u64 * 1000, n4n0_ms: *ms, refresh_hz: hz, every_ms: 1000, ..Default::default() }).collect()
    }

    /// The line of the screen's refresh is in view on every screen, near the top and not on it, and so is a frame that took longer.
    #[test]
    fn the_refresh_line_and_what_goes_over_it_are_in_view() {
        for hz in [60.0, 120.0, 360.0] {
            let points = drawn(&[Some(0.9), Some(1.3)], Some(hz));
            let facts = live_facts(&points, 1_001_500, 1000);
            let g = graph(LiveView::FrameTime, &points, 1_001_500, &facts, Color32::GRAY, None);
            let level = g.guide.as_ref().expect("a rate gives a line").0;
            assert!((level - 1000.0 / hz).abs() < 0.01);
            let scale = Scale::of(&g);
            assert!((0.5..0.95).contains(&scale.at(level)), "{hz}: the line at {}", scale.at(level));
            let points = drawn(&[Some(2.0 * level)], Some(hz));
            let over = Scale::of(&graph(LiveView::FrameTime, &points, 1_000_500, &live_facts(&points, 1_000_500, 1000), Color32::GRAY, None));
            assert!(over.at(level) < over.at(2.0 * level) && over.at(2.0 * level) < 1.0, "{hz}: a slow frame is cut off");
        }
        // The screen looked at counts before the one the loop said; no rate known, no line.
        let points = drawn(&[Some(1.0)], None);
        let facts = live_facts(&points, 1_000_500, 1000);
        assert!(graph(LiveView::FrameTime, &points, 1_000_500, &facts, Color32::GRAY, None).guide.is_none());
        assert_eq!(graph(LiveView::FrameTime, &points, 1_000_500, &facts, Color32::GRAY, Some(8.0)).guide.map(|g| g.0), Some(8.0));
    }

    /// No frame drawn is shaded over its own time and said in words; seconds that were not recorded are left blank.
    #[test]
    fn a_moment_with_no_frame_is_neither_a_gap_nor_zero() {
        let mut points = drawn(&[Some(1.0), None, None, Some(1.0)], None);
        points.push_back(LivePoint { seq: 5, at_ms: 1_060_000, n4n0_ms: Some(2.0), every_ms: 1000, ..Default::default() });
        let facts = live_facts(&points, 1_060_500, 1000);
        let g = graph(LiveView::FrameTime, &points, 1_060_500, &facts, Color32::GRAY, None);
        assert_eq!(rests(&g), vec![(1_000_000, 1_002_000)], "its two seconds, and not the missing minute");
        assert_eq!(runs(&g.joins, &g.lines[0].values), vec![0..1, 3..4, 4..5]);
        assert_eq!((said_at(&g, 0, 1), said_at(&g, 0, 0)), (tr("no frame").to_string(), "1.0 ms".into()));
    }
    /// Points thirty seconds apart (a closed app on a Mac) are one line, also where the window opens and they come every three seconds, and
    /// where it closes again. Only what was not recorded is a gap: the computer asleep for five minutes.
    #[test]
    fn a_closed_app_s_points_are_one_line_and_only_sleep_is_a_gap() {
        let mut points: VecDeque<LivePoint> = VecDeque::new();
        let mut add = |at_s: u64, every_s: u64| {
            let seq = points.len() as u64 + 1;
            points.push_back(LivePoint { seq, at_ms: 1_000_000 + at_s * 1000, every_ms: every_s as u32 * 1000, n4n0_ms: Some(1.0), ..Default::default() });
        };
        for (at_s, every_s) in [(0, 30), (30, 30), (60, 30), (88, 3), (91, 3), (94, 3), (124, 30), (154, 30), (454, 30), (484, 30)] {
            add(at_s, every_s);
        }
        let joins = live_joins(&points, false);
        assert_eq!(runs(&joins, &points.iter().map(|p| p.n4n0_ms).collect::<Vec<_>>()), vec![0..8, 8..10]);
    }
}
