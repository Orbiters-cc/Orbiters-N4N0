//! What Orbiters - N4N0 takes of this computer, from All tools' memory pill (batch 1201 C round 5, Enzo: "it would be nice if
//! it could give more numbers like how much CPU, GPU and RAM it takes"): the window's Footprint rows (`crate::footprint_view`)
//! laid out for a laser: the whole computer above, then each of Orbiters' processes with its memory, its
//! processor share (of the whole computer · in cores), its share of the graphics card and its memory there, VRChat after
//! for scale. While the page shows it asks the service, every two seconds, to measure the graphics card ([`watch`]). A row whose
//! reason line names what holds its memory or processor (live translation, the speech recognition) has a Turn off right beside
//! that line (batch 1213, Enzo: "add buttons to disable translation or text recognition in one click when they are activated").

//!
//! Its tabs beside the rows are the window's Live graphs (`crate::live_graph`: the same lines, colours, scale and words, from the same
//! recording), drawn larger. A graph is drawn again when a point comes, never for the time that passes: its right edge is its newest
//! point.

use super::*;
use crate::footprint_view::Row;
use crate::live_graph::{self as graph, LiveView, Stroke2};
use crate::perf::live::{LivePoint, Series};
use std::collections::VecDeque;
use std::sync::Arc;
use orbiters_i18n::{mark, tr};

pub const OPEN_WHY: &str = mark("Its memory, processor and graphics card, process by process.");

/// What the page shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FootprintFacts {
    pub rows: Vec<Row>,
    pub machine: Option<String>,
    pub gpu_note: Option<&'static str>,
    /// The tab: the programs' rows (none), or a graph.
    pub view: Option<LiveView>,
    pub minutes: Shown,
}

impl FootprintFacts {
    pub fn of(snap: &crate::state::Snapshot, view: Option<LiveView>, minutes: Shown) -> Self {
        Self { view, minutes, rows: crate::footprint_view::rows(snap), machine: crate::footprint_view::machine(snap), gpu_note: crate::footprint_view::gpu_note(snap) }
    }
}

/// The five minutes a graph shows. Two are the same when their newest point is: compared every turn.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub points: Arc<VecDeque<LivePoint>>,
    pub every_ms: u32,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.every_ms == other.every_ms && self.points.len() == other.points.len() && self.points.back() == other.points.back()
    }
}

/// The five minutes as this page keeps them, followed while it shows.
#[derive(Default)]
pub struct Minutes {
    series: Series,
    shown: Shown,
}

impl Minutes {
    pub fn follow(&mut self, snap: &crate::state::Snapshot) {
        self.series.merge(&snap.footprint.tail);
        if self.series.last() != self.shown.points.back() || self.series.points().len() != self.shown.points.len() {
            self.shown.points = Arc::new(self.series.points().clone());
        }
        if snap.footprint.live {
            self.shown.every_ms = snap.footprint.live_every_ms;
        }
    }

    pub fn lacks(&self) -> bool {
        self.series.lacks()
    }

    pub fn shown(&self) -> Shown {
        self.shown.clone()
    }
}

/// When the page last asked (Unix ms).
static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The page shows: the service measures the graphics card while this keeps coming (at most every two seconds).
pub fn watch(backend: &dyn crate::backend::Backend) {
    if due(&ASKED) {
        backend.watch_footprint();
    }
}

/// Its graphs miss points (it just opened): all that was recorded is asked for. Apart from [`watch`], which the menu's usage pill has
/// mostly just asked.
pub fn fill(backend: &dyn crate::backend::Backend) {
    static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if due(&ASKED) {
        backend.live_whole();
    }
}

fn due(asked: &std::sync::atomic::AtomicU64) -> bool {
    use std::sync::atomic::Ordering;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    let due = now.saturating_sub(asked.load(Ordering::Relaxed)) >= 2_000;
    if due {
        asked.store(now, Ordering::Relaxed);
    }
    due
}

const X: f32 = 24.0;
const TABS: (f32, f32) = (6.0, 40.0);
const MACHINE_Y: f32 = 68.0;
const HEAD_Y: f32 = 100.0;
const FIRST: f32 = 116.0;
/// Right edges of the columns shared with the window.
#[cfg(target_os = "macos")]
const COLUMNS: [f32; crate::footprint_view::COLUMNS] = [1024.0 - X - 285.0, 1024.0 - X - 120.0, 1024.0 - X];
#[cfg(not(target_os = "macos"))]
const COLUMNS: [f32; crate::footprint_view::COLUMNS] = [1024.0 - X - 470.0, 1024.0 - X - 320.0, 1024.0 - X - 220.0, 1024.0 - X - 100.0, 1024.0 - X];

/// A row's place on the page: its top and height, or none once the page is full.
struct Placed {
    top: f32,
    tall: f32,
}

impl Placed {
    /// Its name's line; the reason line is under it.
    fn mid(&self, noted: bool) -> f32 {
        self.top + self.tall / 2.0 - if noted { 9.0 } else { 0.0 }
    }
}

/// Where the rows go, as many as fit.
fn placed(rows: &[Row]) -> Vec<Placed> {
    let mut y = FIRST;
    let bottom = 576.0 - 56.0;
    let mut out = Vec::new();
    for row in rows {
        // A reason line takes a line of its own; with its button beside it, a little more.
        let tall = if row.part { 34.0 } else { 44.0 } + match (&row.note, row.off) {
            (Some(_), Some(_)) => 22.0,
            (Some(_), None) => 16.0,
            _ => 0.0,
        };
        if y + tall > bottom {
            break;
        }
        out.push(Placed { top: y, tall });
        y += tall;
    }
    out
}

/// A row's left edge (a part of the program above is set in).
fn left(row: &Row) -> f32 {
    X + if row.part { 22.0 } else { 0.0 }
}

/// The names' room: up to the RAM column.
const NAME_RIGHT: f32 = COLUMNS[0] - 110.0;
const OFF_W: f32 = 112.0;
const OFF_H: f32 = 26.0;
/// The reason line's font, and the gap between it and its Turn off.
fn note_font() -> egui::FontId {
    look::font(13.5, weight::MEDIUM)
}
const OFF_GAP: f32 = 12.0;

/// The reason line's room: the whole line under the row's figures (they are on the name's line), its Turn off after it.
fn note_room(row: &Row) -> f32 {
    1024.0 - X - left(row) - if row.off.is_some() { OFF_W + OFF_GAP } else { 0.0 }
}

/// The Turn off beside a reason line: on its line, right after its words (as long as they are, in the language now).
fn off_rect(row: &Row, at: &Placed) -> Rect {
    let line = at.mid(true) + 20.0;
    let words = row.note.as_deref().map_or(0.0, |n| super::measure(n, &note_font()).min(note_room(row)));
    r(left(row) + words + OFF_GAP, line - OFF_H / 2.0, OFF_W, OFF_H)
}

/// Its presses: a Turn off per row whose reason line names what can be turned off.
pub(super) fn items(facts: &Facts) -> Vec<Item> {
    let rows: &[Row] = if facts.footprint.view.is_none() { &facts.footprint.rows } else { &[] };
    let tabs = tabs();
    let wide = (1024.0 - X * 2.0) / tabs.len() as f32;
    let tab = |(i, view): (usize, &Option<LiveView>)| Item { action: Action::FootprintView(*view), rect: r(X + i as f32 * wide, TABS.0, wide, TABS.1).shrink(3.0), look: Look::FootprintView(*view) };
    let tabs: Vec<Item> = tabs.iter().enumerate().map(tab).collect();
    tabs.into_iter()
        .chain(rows.iter()
        .zip(placed(rows))
        .filter_map(|(row, at)| {
            let off = row.off.filter(|_| row.note.is_some())?;
            Some(Item { action: Action::FootprintOff(off), rect: off_rect(row, &at), look: Look::FootprintOff(off) })
        }))
        .collect()
}

/// The tabs, in order. The graphics card has none on a Mac: its figures are not given there.
fn tabs() -> &'static [Option<LiveView>] {
    #[cfg(target_os = "macos")]
    return &[None, Some(LiveView::FrameTime), Some(LiveView::Processor), Some(LiveView::Memory)];
    #[cfg(not(target_os = "macos"))]
    return &[None, Some(LiveView::FrameTime), Some(LiveView::Processor), Some(LiveView::GraphicsCard), Some(LiveView::Memory)];
}

pub(super) fn tab_label(view: Option<LiveView>) -> &'static str {
    match view {
        None => tr("Programs"),
        Some(LiveView::FrameTime) => tr("Frame time"),
        Some(LiveView::Processor) => tr("Processor"),
        Some(LiveView::GraphicsCard) => tr("Graphics card"),
        Some(LiveView::Memory) => tr("Memory"),
    }
}

pub(super) fn tab_why(view: Option<LiveView>) -> &'static str {
    match view {
        None => OPEN_WHY,
        Some(LiveView::FrameTime) => mark("How long each frame of N4N0 takes to make, over the last five minutes. Lower is better."),
        Some(_) => mark("N4N0 beside VRChat and the whole computer, over the last five minutes."),
    }
}

pub(super) fn draw_tab(p: &Painter, rect: Rect, view: Option<LiveView>, on: bool, hovered: bool) {
    draw_segmented_option(p, rect, tab_label(view), look::font(16.0, weight::SEMIBOLD), on, hovered);
}

/// A line's colour in this look. The retro one has a single colour, in which N4N0's blue and VRChat's orange are the same: VRChat's
/// line is quieter there and carries diamonds, as in the window's ([`diamond`]).
fn ink(color: Color32) -> Color32 {
    match color {
        _ if !look::retro() => color,
        graph::N4N0 => look::label(),
        graph::VRCHAT => look::accent(),
        _ => look::muted(),
    }
}

/// VRChat's diamond on its lines, in the retro look: hollow on a dashed one.
fn diamond(p: &Painter, c: Pos2, r: f32, stroke: Stroke2) {
    let points = vec![c - vec2(0.0, r), c + vec2(r, 0.0), c + vec2(0.0, r), c - vec2(r, 0.0)];
    let fill = if stroke == Stroke2::Dashed { look::opaque() } else { look::accent() };
    p.add(Shape::convex_polygon(points, fill, Stroke::new(2.0, look::accent())));
}

/// How far apart the diamonds are.
const BEADS: f32 = 84.0;

/// A legend's mark, centred on `c`.
fn mark_at(p: &Painter, c: Pos2, color: Color32, stroke: Stroke2) {
    let of_vrchat = look::retro() && color == graph::VRCHAT;
    let color = ink(color);
    match stroke {
        // (There a line's mark is a piece of it.)
        Stroke2::Solid if look::retro() => {
            p.line_segment([c - vec2(9.0, 0.0), c + vec2(9.0, 0.0)], Stroke::new(if of_vrchat { 2.0 } else { 4.0 }, color));
        }
        Stroke2::Solid => {
            p.circle_filled(c, 6.0, color);
        }
        Stroke2::Dashed => p.extend(Shape::dashed_line(&[c - vec2(8.0, 0.0), c + vec2(9.0, 0.0)], Stroke::new(3.0, color), 5.0, 3.0)),
        Stroke2::Dotted => p.extend((0..3).map(|k| Shape::circle_filled(c + vec2(-6.0 + 6.0 * k as f32, 0.0), 2.0, color))),
        Stroke2::Shade => {
            p.rect_filled(Rect::from_center_size(c, vec2(16.0, 16.0)), 0.0, theme::alpha(look::label(), 2.0 * REST_SHADE));
        }
    }
    if of_vrchat {
        diamond(p, c, 5.5, stroke);
    }
}

/// How strongly a stretch with no frame is shaded.
const REST_SHADE: f32 = 0.1;

/// The graph of `view`: its legend in as many rows as it takes, then the curves to the page's foot.
fn draw_graph(p: &Painter, view: LiveView, minutes: &Shown) {
    let points = &minutes.points;
    let now = points.back().map_or(0, |at| at.at_ms);
    let facts = graph::live_facts(points, now, minutes.every_ms);
    let g = graph::graph(view, points, now, &facts, look::label(), None);
    let font = look::font(15.5, weight::SEMIBOLD);
    let (mut x, mut y) = (X, 66.0);
    for (what, words) in graph::legend_items(&g) {
        let lead = if what.is_some() { 24.0 } else { 0.0 };
        let words = fit(p, &words, &font, 1024.0 - X * 2.0 - lead);
        let ink = if what.is_some() { look::label() } else { look::muted() };
        let wide = lead + p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
        if x > X && x + wide > 1024.0 - X {
            (x, y) = (X, y + 26.0);
        }
        if let Some((color, stroke)) = what {
            mark_at(p, pos2(x + 8.0, y), color, stroke);
        }
        p.text(pos2(x + lead, y), Align2::LEFT_CENTER, words, font.clone(), ink);
        x += wide + 26.0;
    }
    let plot = Rect::from_min_max(pos2(X + 54.0, y + 36.0), pos2(1024.0 - X, 576.0 - 34.0));
    let small = look::font(14.0, weight::MEDIUM);
    let scale = graph::Scale::of(&g);
    let y_of = |v: f32| plot.bottom() - scale.at(v) * plot.height();
    for v in &scale.ticks {
        let y = y_of(*v);
        p.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(1.0, theme::alpha(look::label(), 0.11)));
        p.text(pos2(plot.left() - 10.0, y), Align2::RIGHT_CENTER, graph::tick(*v, scale.step), small.clone(), look::muted());
    }
    p.text(pos2(plot.left() - 10.0, plot.top() - 17.0), Align2::RIGHT_CENTER, g.unit, small.clone(), look::muted());
    let x_of = |t: u64| plot.right() - now.saturating_sub(t) as f32 / g.span_ms as f32 * plot.width();
    let foot = plot.bottom() + 18.0;
    p.text(pos2(plot.left(), foot), Align2::LEFT_CENTER, tr!("{minutes} min ago", minutes = g.span_ms / 60_000), small.clone(), look::muted());
    p.text(pos2(plot.right(), foot), Align2::RIGHT_CENTER, tr("now"), small.clone(), look::muted());
    if points.is_empty() {
        p.text(plot.center(), Align2::CENTER_CENTER, tr("Measuring…"), look::font(18.0, weight::MEDIUM), look::muted());
        return;
    }
    let clip = p.with_clip_rect(plot.expand2(vec2(0.0, 3.0)));
    for (from, to) in graph::rests(&g) {
        clip.rect_filled(Rect::from_min_max(pos2(x_of(from), plot.top()), pos2(x_of(to), plot.bottom())), 0.0, theme::alpha(look::label(), REST_SHADE));
    }
    if let Some((level, _)) = &g.guide {
        let y = y_of(*level);
        p.extend(Shape::dashed_line(&[pos2(plot.left(), y), pos2(plot.right(), y)], Stroke::new(2.0, look::muted()), 9.0, 6.0));
        p.text(pos2(plot.left() + 8.0, y - 13.0), Align2::LEFT_CENTER, graph::guide_words(*level), small, look::label());
    }
    for line in &g.lines {
        let (color, of_vrchat) = (ink(line.color), look::retro() && line.color == graph::VRCHAT);
        for run in graph::runs(&g.joins, &line.values) {
            let at: Vec<Pos2> = run.filter_map(|i| line.values[i].map(|v| pos2(x_of(g.times[i]), y_of(v)))).collect();
            let along = if of_vrchat { graph::beads(&at, plot.left(), BEADS) } else { Vec::new() };
            match (at.len(), line.stroke) {
                (0, _) | (_, Stroke2::Shade) => {}
                (1, _) if of_vrchat => {}
                (1, _) => {
                    clip.circle_filled(at[0], 2.5, color);
                }
                (_, Stroke2::Solid) => {
                    clip.add(Shape::line(at, Stroke::new(if of_vrchat { 2.0 } else { 3.0 }, color)));
                }
                (_, Stroke2::Dashed) => clip.extend(Shape::dashed_line(&at, Stroke::new(2.5, color), 7.0, 5.0)),
                (_, Stroke2::Dotted) => clip.extend(Shape::dashed_line(&at, Stroke::new(2.0, color), 2.5, 4.0)),
            }
            for at in along {
                diamond(&clip, at, 5.5, line.stroke);
            }
        }
    }
}

/// A Turn off: quiet (a tile like the page's, the reason's colour on its words) until the laser is on it.
pub(super) fn draw_item(p: &Painter, item: &Item, hovered: bool, pressed: bool) {
    let Look::FootprintOff(off) = item.look else { return };
    let rect = item.rect;
    let fill = if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() };
    p.tile_filled(rect, look::radius(rect.height() / 2.0), fill);
    let ink = if hovered || pressed { look::label() } else { theme::WARN };
    let (words, font) = fitted(p, off.label(), 14.5, weight::SEMIBOLD, rect.width() - 40.0, 11.5);
    let wide = p.layout_no_wrap(words.clone(), font.clone(), ink).size().x;
    let start = rect.center().x - (wide + 22.0) / 2.0;
    widgets::icon(p, pos2(start + 8.0, rect.center().y), if off == crate::footprint_view::TurnOff::SpeechDownload { icons::X } else { icons::POWER }, 15.0, ink);
    p.text(pos2(start + 22.0, rect.center().y), Align2::LEFT_CENTER, words, font, ink);
}

pub(super) fn draw_page(p: &Painter, facts: &Facts) {
    let f = &facts.footprint;
    draw_segmented_track(p, r(X, TABS.0, 1024.0 - X * 2.0, TABS.1));
    if let Some(view) = f.view {
        return draw_graph(p, view, &f.minutes);
    }
    let font = look::font(16.0, weight::MEDIUM);
    let machine = match &f.machine {
        Some(line) => tr!("This computer: {figures}", figures = line),
        None => tr("Measuring…").to_string(),
    };
    p.text(pos2(X, MACHINE_Y), Align2::LEFT_CENTER, fit(p, &machine, &font, 1024.0 - X * 2.0), font, look::label());
    if f.rows.is_empty() {
        p.text(pos2(X, FIRST + 12.0), Align2::LEFT_CENTER, tr("Measured every few seconds while Orbiters runs."), look::font(16.0, weight::MEDIUM), look::muted());
        return;
    }
    let heading = look::font(13.0, weight::BOLD);
    for (label, x) in crate::footprint_view::headings().into_iter().zip(COLUMNS) {
        p.text(pos2(x, HEAD_Y), Align2::RIGHT_CENTER, label.to_uppercase(), heading.clone(), look::muted());
    }
    for (i, (row, at)) in f.rows.iter().zip(placed(&f.rows)).enumerate() {
        if i > 0 && !row.part {
            p.line_segment([pos2(X, at.top), pos2(1024.0 - X, at.top)], Stroke::new(1.0, theme::alpha(look::label(), 0.11)));
        }
        let mid = at.mid(row.note.is_some());
        let left = left(row);
        let name_w = NAME_RIGHT - left;
        let name = if row.part { look::font(16.0, weight::MEDIUM) } else { look::font(18.0, weight::SEMIBOLD) };
        p.text(pos2(left, mid), Align2::LEFT_CENTER, fit(p, &row.name, &name, name_w), name, if row.part { look::muted() } else { look::label() });
        if let Some(note) = &row.note {
            let small = note_font();
            // Its whole line under the figures, its Turn off right after it ([`items`]).
            p.text(pos2(left, at.mid(true) + 20.0), Align2::LEFT_CENTER, fit(p, note, &small, note_room(row)), small, theme::WARN);
        }
        let value = look::font(if row.part { 15.0 } else { 16.5 }, weight::SEMIBOLD);
        for (text, x) in row.values().into_iter().zip(COLUMNS) {
            p.text(pos2(x, mid), Align2::RIGHT_CENTER, text, value.clone(), if row.part { look::muted() } else { look::label() });
        }
    }
    let small = look::font(13.5, weight::MEDIUM);
    p.text(pos2(X, 576.0 - 40.0), Align2::LEFT_CENTER, fit(p, crate::footprint_view::memory_note(), &small, 1024.0 - X * 2.0), small.clone(), look::muted());
    if let Some(note) = f.gpu_note {
        p.text(pos2(X, 576.0 - 18.0), Align2::LEFT_CENTER, fit(p, note, &small, 1024.0 - X * 2.0), small, look::muted());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its columns stay on the page, with room for the names.
    #[test]
    fn its_columns_stay_on_the_page() {
        assert!(COLUMNS.windows(2).all(|w| w[0] < w[1]) && COLUMNS[COLUMNS.len() - 1] <= 1024.0 && COLUMNS[0] - 110.0 - X > 300.0);
    }

    /// Batch 1213: each reason line is whole in every language, its Turn off right after its words on the same line, inside the
    /// page, under the row's figures and clear of them.
    #[test]
    fn each_turn_off_sits_right_after_its_whole_reason_line() {
        use crate::footprint_view::{TurnOff, SPEECH_LOADED, TRANSLATION_LOADED};
        for lang in orbiters_i18n::Language::ALL {
            // In this thread's language alone: the process's is every other test's too.
            orbiters_i18n::in_language(lang, || {
            let row = |note: &str, off| Row { name: "x".into(), note: Some(tr(note).to_string()), off: Some(off), part: true, ..Default::default() };
            let rows = vec![row(TRANSLATION_LOADED, TurnOff::Translation), row(SPEECH_LOADED, TurnOff::Speech)];
            for (row, at) in rows.iter().zip(placed(&rows)) {
                let b = off_rect(row, &at);
                let words = super::super::measure(row.note.as_deref().unwrap(), &note_font());
                assert!(words <= note_room(row), "{lang:?}: {:?} is whole", row.note);
                assert!((b.left() - (left(row) + words + OFF_GAP)).abs() < 0.5, "{lang:?}: right after its words");
                assert!(b.right() <= 1024.0 - X && b.top() >= at.mid(true) + 6.0 && b.bottom() <= at.top + at.tall, "{lang:?}: inside its row, under the figures: {b:?}");
            }
            });
        }
    }
}
