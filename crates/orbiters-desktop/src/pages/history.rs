//! History (batch 1216 [1]: "merge the Visited worlds and Video history tabs into a new History tab"): what the person did
//! in VRChat, one timeline, the newest first and by day. Each stay in a world (a join of VRChat's logs, the tray service's
//! `visited-worlds.json`) is a card with the world's picture (one taken during that stay when there is one), when it began
//! and how long it lasted, the instance's kind, and the pictures taken there; the videos the world's player played during
//! that stay (`video-history.json`: same world, between the join and the next one) sit inside its card, so an evening reads
//! as it happened. A video no stay holds is a row of its own at its time.
//!
//! One search over both, and All / Worlds / Videos to see one kind alone; the video bookmark lists are chips beside them.
//! Every action of the two old pages stays on the item: a stay opens the world's page (its pictures, 3D captures, shares:
//! [`super::worlds`]), its menu opens it on VRChat, launches it, copies its link, name or ID, shares it, shows its pictures;
//! Select for launch makes it Home's destination; a video copies its link, opens, plays on the hand player and is
//! bookmarked ([`super::videos`]). Only the items in view are drawn (years of history are tens of thousands of rows), and
//! the item in view stays in place when new ones arrive above it.

use super::videos::{self, Row, RowLook};
use super::worlds::{self as world_part, CardAct};
use super::{Cx, Go, Job};
use crate::worlds::{Picture, VisitedWorld, THUMB_WIDTH};
use egui::{pos2, vec2, Align2, CornerRadius, CursorIcon, Id, Rect, Sense, TextureHandle, Ui, UiBuilder};
use orbiters_core::video_history::Played;
use orbiters_core::visited;
use orbiters_i18n::{fill, mark, tr, tr_n};
use orbiters_ui::anim::{self, ease, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, SegOption, Size, Variant};
use orbiters_ui::{format, icons, logo, popup};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// What the timeline shows: both, or one kind alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Filter {
    #[default]
    All,
    Worlds,
    Videos,
}

/// A stay this long at most is believed from one join to the next (a VRChat left open overnight is not a stay).
const LONGEST_STAY: u64 = 12 * 3600;
/// A stay whose end is not known (VRChat closed before the next join) holds the pictures and videos of this long.
const UNKNOWN_STAY: u64 = 3 * 3600;
/// How often the page looks whether the tray service wrote new visits.
const LOOK_EVERY: f64 = 5.0;

/// A stay in a world (one join), as the timeline tells it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Visit {
    pub(super) world_id: String,
    pub(super) name: String,
    /// When it was joined (Unix seconds).
    pub(super) start: u64,
    /// When the next world was joined, when that is the end of this one (same run of VRChat, within [`LONGEST_STAY`]).
    pub(super) end: Option<u64>,
    /// Still there: the latest join, VRChat running.
    pub(super) here: bool,
    /// The instance (what follows the world's id), when the runs VRChat's logs kept name it.
    pub(super) instance: Option<String>,
    /// The pictures taken during it: their places in the world's pictures (newest first).
    pub(super) shots: Vec<usize>,
    /// Its videos (places in [`Timeline::rows`]), the latest first.
    pub(super) videos: Vec<usize>,
}

impl Visit {
    /// Until when what happened belongs to it.
    fn until(&self, now: u64, next: Option<u64>) -> u64 {
        match (self.end, self.here) {
            (Some(end), _) => end,
            (None, true) => now.max(self.start) + 1,
            (None, false) => next.unwrap_or(u64::MAX).min(self.start + UNKNOWN_STAY),
        }
    }
}

/// An item of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    /// A day's heading: its name ("Today", "Yesterday", a weekday, a date), what it holds.
    Day { name: String, sub: String },
    /// A stay ([`Timeline::visits`]), with the videos shown inside its card (places in [`Timeline::rows`]).
    Visit { visit: usize, videos: Vec<usize> },
    /// A video of its own ([`Timeline::rows`]).
    Video(usize),
}

/// An item and where it is, from the top of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Placed {
    pub(super) kind: Kind,
    pub(super) top: f32,
    pub(super) height: f32,
    /// What it is, whatever is above it (the item kept in view as new ones arrive).
    pub(super) key: String,
}

/// The timeline, laid out.
#[derive(Default)]
pub(super) struct Timeline {
    pub(super) visits: Vec<Visit>,
    pub(super) rows: Vec<Row>,
    pub(super) items: Vec<Placed>,
    pub(super) height: f32,
    /// Made by this build (the item kept in view knows the timeline it was measured in).
    serial: u64,
}

/// The heights of the items (the same at every width, so years of history are laid out once).
const DAY_FIRST_H: f32 = 44.0;
const DAY_H: f32 = 68.0;
const GAP: f32 = 10.0;
const VISIT_H: f32 = 118.0;
const COVER: egui::Vec2 = vec2(160.0, 90.0);
const NESTED_TOP: f32 = 6.0;
const NESTED_H: f32 = 64.0;
const NESTED_BOTTOM: f32 = 8.0;
const NESTED_THUMB: egui::Vec2 = vec2(96.0, 54.0);
const VIDEO_H: f32 = 88.0;
const VIDEO_THUMB: egui::Vec2 = vec2(112.0, 63.0);
const CARD_RADIUS: f32 = 18.0;

/// What the timeline is made of.
pub(super) struct Sources<'a> {
    pub(super) visits: &'a visited::History,
    pub(super) worlds: &'a [Arc<VisitedWorld>],
    pub(super) videos: &'a [Played],
    /// VRChat runs now (the latest stay is still going on).
    pub(super) running: bool,
}

/// The stays of `visits`, oldest first, with their ends, instances, pictures and videos.
fn stays(src: &Sources, rows: &[Row], now: u64) -> Vec<Visit> {
    let worlds: HashMap<&str, &VisitedWorld> = src.worlds.iter().map(|w| (w.id.as_str(), w.as_ref())).collect();
    let mut joins: Vec<(u64, &str)> = src.visits.worlds.iter().flat_map(|(id, v)| v.visits.iter().map(move |at| (*at, id.as_str()))).collect();
    joins.sort_unstable();
    joins.dedup();
    // The instances the runs (and the latest joins) name, by world and time.
    let mut instances: HashMap<(&str, u64), &str> = HashMap::new();
    for j in src.visits.runs.iter().flat_map(|r| r.joins.iter()).chain(src.visits.instances.iter()) {
        instances.entry((j.world_id.as_str(), j.at)).or_insert(j.instance.as_str());
    }
    let mut starts: Vec<u64> = src.visits.runs.iter().map(|r| r.started).collect();
    starts.sort_unstable();
    let last = joins.len().saturating_sub(1);
    let mut visits: Vec<Visit> = joins
        .iter()
        .enumerate()
        .map(|(i, &(at, id))| {
            let next = joins.get(i + 1).map(|j| j.0);
            // VRChat started again between this join and the next: it was closed in between, at a time no log says.
            let restarted = starts.iter().any(|s| *s > at && next.is_none_or(|n| *s <= n));
            let end = next.filter(|n| !restarted && n - at <= LONGEST_STAY);
            let world = worlds.get(id);
            let name = src.visits.worlds.get(id).and_then(|v| v.name.clone()).filter(|n| !n.is_empty()).or_else(|| world.map(|w| w.name.clone()).filter(|n| !n.is_empty()));
            Visit {
                world_id: id.to_string(),
                name: name.unwrap_or_else(|| tr("A world").to_string()),
                start: at,
                end,
                here: i == last && src.running && !restarted,
                instance: instances.get(&(id, at)).map(|s| s.to_string()),
                shots: Vec::new(),
                videos: Vec::new(),
            }
        })
        .collect();
    // The pictures taken during each stay (a world's pictures are the newest first).
    for i in 0..visits.len() {
        let next = visits.get(i + 1).map(|v| v.start);
        let (start, until) = (visits[i].start, visits[i].until(now, next));
        if let Some(w) = worlds.get(visits[i].world_id.as_str()) {
            visits[i].shots = w.shots.iter().enumerate().filter(|(_, s)| (start..until).contains(&s.info.taken)).map(|(k, _)| k).collect();
        }
    }
    // Each video under the stay it played in: the stay begun last before it, of its world, that had not ended yet.
    for (j, row) in rows.iter().enumerate() {
        let k = visits.partition_point(|v| v.start <= row.when);
        let Some(k) = k.checked_sub(1) else { continue };
        let next = visits.get(k + 1).map(|v| v.start);
        let v = &visits[k];
        let same_world = row.world_id.as_deref().is_none_or(|w| w == v.world_id);
        if same_world && row.when < v.until(now, next) {
            visits[k].videos.push(j);
        }
    }
    visits
}

/// The timeline of `src` for `filter` and the search `q` (lowercase), the newest first and by day, laid out.
pub(super) fn build(src: &Sources, filter: Filter, q: &str, now: u64) -> Timeline {
    let q = q.trim();
    let find = orbiters_core::search::Query::new(q);
    let mut rows: Vec<Row> = src.videos.iter().map(Row::of_played).collect();
    rows.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| a.url.cmp(&b.url)));
    let visits = stays(src, &rows, now);
    let row_found: Vec<bool> = rows.iter().map(|r| r.matches(q)).collect();
    let mut held = vec![false; rows.len()];
    // (time, kind): the newest first once sorted.
    let mut events: Vec<(u64, Kind)> = Vec::new();
    if filter != Filter::Videos {
        for (i, v) in visits.iter().enumerate() {
            let named = q.is_empty() || find.matches(&v.name) || v.world_id.to_lowercase().contains(q);
            let shown: Vec<usize> = match filter {
                Filter::Worlds => Vec::new(),
                _ if named => v.videos.clone(),
                _ => v.videos.iter().copied().filter(|j| row_found[*j]).collect(),
            };
            for j in &v.videos {
                held[*j] = true;
            }
            if named || !shown.is_empty() {
                events.push((v.start, Kind::Visit { visit: i, videos: shown }));
            }
        }
    }
    if filter != Filter::Worlds {
        for (j, row) in rows.iter().enumerate() {
            if row_found[j] && (filter == Filter::Videos || !held[j]) {
                events.push((row.when, Kind::Video(j)));
            }
        }
    }
    events.sort_by(|a, b| b.0.cmp(&a.0));
    let mut items: Vec<Placed> = Vec::new();
    let mut y = 0.0;
    let mut day: Option<(i64, usize, usize, usize)> = None; // (day, its heading's place, worlds, videos)
    let close_day = |items: &mut Vec<Placed>, day: Option<(i64, usize, usize, usize)>| {
        if let Some((_, at, w, n)) = day {
            if let Kind::Day { sub, .. } = &mut items[at].kind {
                *sub = day_sub(w, n);
            }
        }
    };
    for (at, kind) in events {
        let (d, name) = videos::day(at, now);
        if day.is_none_or(|(was, ..)| was != d) {
            close_day(&mut items, day);
            let height = if items.is_empty() { DAY_FIRST_H } else { DAY_H };
            items.push(Placed { kind: Kind::Day { name, sub: String::new() }, top: y, height, key: format!("d{d}") });
            y += height;
            day = Some((d, items.len() - 1, 0, 0));
        }
        let Some((_, _, worlds, videos_n)) = day.as_mut() else { continue };
        let (height, key) = match &kind {
            Kind::Visit { visit, videos } => {
                *worlds += 1;
                *videos_n += videos.len();
                let v = &visits[*visit];
                let nested = if videos.is_empty() { 0.0 } else { NESTED_TOP + videos.len() as f32 * NESTED_H + NESTED_BOTTOM };
                (VISIT_H + nested + GAP, format!("v{}@{}", v.world_id, v.start))
            }
            Kind::Video(j) => {
                *videos_n += 1;
                (VIDEO_H + GAP, format!("y{}", rows[*j].url))
            }
            Kind::Day { .. } => continue,
        };
        items.push(Placed { kind, top: y, height, key });
        y += height;
    }
    close_day(&mut items, day);
    Timeline { visits, rows, items, height: y, serial: 0 }
}

/// What a day's heading says it holds: "3 worlds · 5 videos".
fn day_sub(worlds: usize, videos: usize) -> String {
    let mut parts = Vec::new();
    if worlds > 0 {
        parts.push(tr_n("{count} world", "{count} worlds", worlds as u64));
    }
    if videos > 0 {
        parts.push(tr_n("{count} video", "{count} videos", videos as u64));
    }
    parts.join(" · ")
}

/// How long a stay lasted: "1 h 26 min", "12 min".
fn stay_length(seconds: u64) -> String {
    let minutes = (seconds as f64 / 60.0).round().max(1.0) as u64;
    if minutes >= 60 {
        tr!("{hours} h {minutes} min", hours = minutes / 60, minutes = minutes % 60)
    } else {
        tr!("{minutes} min", minutes = minutes)
    }
}

/// What the timeline was made from: it is made again only when one of them changed.
#[derive(Clone, PartialEq)]
struct Made {
    visits: u64,
    worlds: usize,
    videos: usize,
    filter: Filter,
    query: String,
    running: bool,
    day: i64,
    language: orbiters_i18n::Language,
}

/// The item that was at the top of the view: its key, its top in the timeline it was measured in, that timeline.
type Anchor = (String, f32, u64);

#[derive(Default)]
pub struct State {
    /// The worlds' part: their list, a world's page, its shares.
    pub(crate) worlds: world_part::State,
    /// The videos' part: their history, the bookmark lists, the thumbnails.
    pub(crate) videos: videos::State,
    filter: Filter,
    query: String,
    /// The search and filter at the last frame: a new one starts at the top.
    searched: Option<String>,
    /// `visited-worlds.json`, read on a thread, and the file's time when it was.
    visits: Option<Arc<visited::History>>,
    loading: Job<(visited::History, Option<SystemTime>)>,
    read_at: Option<SystemTime>,
    /// Bumped at each reading.
    visits_serial: u64,
    file: super::Watch<u64, Option<SystemTime>>,
    file_at: Option<Option<SystemTime>>,
    timeline: Option<(Made, Arc<Timeline>)>,
    serial: u64,
    /// The scroll offset of the last frame, and the item that was at the top of the view.
    offset: f32,
    anchor: Option<Anchor>,
    /// Made-up history (screenshots): nothing is read from this computer; pictures handed in, by world id or picture path.
    fixed: bool,
    staged: HashMap<String, TextureHandle>,
    /// Screenshots: the bookmark picker opens on the first video drawn.
    pick_first: bool,
    /// Where the first stay was drawn (screenshots point at it).
    first_card: Option<Rect>,
}

impl State {
    /// Whether something is still being read (the screenshots wait for it).
    pub fn busy(&self) -> bool {
        self.loading.running() || self.worlds.busy() || self.videos.busy()
    }

    /// A world's page or its Share window is open (`crate::window_rest`).
    pub fn holds(&self) -> bool {
        self.worlds.holds()
    }

    /// Shows `filter` (a page of the window named by its old name: Worlds, Videos), back on the timeline.
    pub fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.videos.show_history();
    }

    pub fn filter(&self) -> Filter {
        self.filter
    }

    /// Opens world `id`'s page once its visits are read (a card of N4N0's answers).
    pub fn ask_world(&mut self, id: &str) {
        self.worlds.ask_world(id);
    }

    /// Screenshots: where the first stay was drawn.
    pub fn first_card(&self) -> Option<Rect> {
        self.first_card
    }

    /// Made-up history in place of this computer's (the screenshot review): `visits` and `worlds` the stays, `pictures`
    /// handed in by world id (its cover) or picture path; `filter` shown, `query` typed, and the bookmark picker open on
    /// the first video when `picker`.
    pub fn stand_in(&mut self, visits: visited::History, worlds: Vec<VisitedWorld>, pictures: Vec<(String, TextureHandle)>, filter: Filter, query: &str, picker: bool) {
        self.visits = Some(Arc::new(visits));
        self.visits_serial += 1;
        self.worlds.stand_in_list(worlds);
        self.staged.extend(pictures);
        self.fixed = true;
        self.filter = filter;
        self.query = query.to_string();
        self.pick_first = picker;
    }

    /// Reads the visits again when the tray service wrote them (looked at every few seconds while the page shows).
    fn refresh(&mut self, ctx: &egui::Context, visit: u64) {
        if self.fixed {
            return;
        }
        if let Some((history, at)) = self.loading.take() {
            self.visits = Some(Arc::new(history));
            self.visits_serial += 1;
            self.read_at = at;
        }
        let looked = self.file.keep(ctx, &visit, Duration::from_secs_f64(LOOK_EVERY), || {
            let file = visited::history_file();
            move || std::fs::metadata(&file).and_then(|m| m.modified()).ok()
        });
        if looked.is_some() {
            self.file_at = looked;
        }
        if self.loading.running() {
            return;
        }
        if let Some(at) = self.file_at.take() {
            if self.visits.is_none() || at != self.read_at {
                let file = visited::history_file();
                self.loading = Job::spawn(ctx, move || {
                    let at = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
                    (visited::History::load(&file), at)
                });
            }
        }
    }

    /// The timeline for what is read now, made again only when that changed.
    fn timeline(&mut self, running: bool, now: u64) -> Option<Arc<Timeline>> {
        let visits = self.visits.clone()?;
        let worlds = self.worlds.list().map_or(0, |l| l.as_ptr() as usize);
        let videos = self.videos.history().map_or(0, |h| Arc::as_ptr(h) as usize);
        let made = Made {
            visits: self.visits_serial,
            worlds,
            videos,
            filter: self.filter,
            query: self.query.trim().to_lowercase(),
            running,
            day: super::local_day(now).0,
            language: orbiters_i18n::language(),
        };
        if let Some((was, t)) = &self.timeline {
            if *was == made {
                return Some(t.clone());
            }
        }
        let empty = Arc::new(orbiters_core::video_history::History::default());
        let history = self.videos.history().cloned().unwrap_or(empty);
        let src = Sources { visits: &visits, worlds: self.worlds.list().unwrap_or(&[]), videos: &history.videos, running };
        let mut t = build(&src, made.filter, &made.query, now);
        self.serial += 1;
        t.serial = self.serial;
        let t = Arc::new(t);
        self.timeline = Some((made, t.clone()));
        Some(t)
    }
}

/// What the page shows on its first frame, read before it (`App::prepare`).
pub fn prepare(ui: &Ui, cx: &Cx, state: &mut State) {
    state.refresh(ui.ctx(), cx.visit);
    world_part::prepare(ui, cx, &mut state.worlds);
    videos::prepare(ui, cx, &mut state.videos);
}

/// What a press on a stay asks.
#[derive(Clone, Debug)]
enum VisitAct {
    /// The world's page, out of the stay's picture.
    Open(Rect),
    /// The world's page, picture `index` of the world's shown large.
    Picture(Rect, usize),
    /// Home's Where: this instance (or, not known, a new one of the world).
    Select,
    /// Of its menu, the stay's picture (what the world's page or a Share window grows out of).
    Card(CardAct, Rect),
}

pub fn show(ui: &mut Ui, cx: &mut Cx, state: &mut State) {
    let ctx = ui.ctx().clone();
    let page = ui.max_rect();
    state.refresh(&ctx, cx.visit);
    let now = state.videos.tick(&ctx, cx);
    // The timeline fades under the world's page while it flies open (how far, as the last frame drew it).
    let shown = 1.0 - ease::out_cubic(state.worlds.progress().clamp(0.0, 1.0));
    let interactive = !state.worlds.is_open();
    let mut acts: Vec<videos::Act> = Vec::new();
    if shown > 0.01 {
        let mut tu = ui.new_child(UiBuilder::new().max_rect(page).id_salt("history-page"));
        tu.multiply_opacity(shown);
        if !interactive {
            tu.disable();
        }
        timeline_page(&mut tu, cx, state, now, &mut acts);
    }
    world_part::show_over(ui, cx, &mut state.worlds);
    videos::finish(&ctx, cx, &mut state.videos, acts, now);
}

/// The heading, the filters and lists, and the timeline (or a list).
fn timeline_page(ui: &mut Ui, cx: &mut Cx, state: &mut State, now: u64, acts: &mut Vec<videos::Act>) {
    let ctx = ui.ctx().clone();
    let page = ui.max_rect();
    let head = Rect::from_min_size(pos2(page.left() + super::PAD_X, page.top() + cx.top + 8.0), vec2(page.width() - super::PAD_X * 2.0, super::HEADING_H));
    let folder_r = Rect::from_min_size(pos2(head.right() - 36.0, head.bottom() - 38.0), vec2(36.0, 36.0));
    let search_w = (head.width() * 0.32).clamp(200.0, 280.0);
    let search_r = Rect::from_min_size(pos2(folder_r.left() - 8.0 - search_w, head.bottom() - 40.0), vec2(search_w, 40.0));
    let controls_top = head.bottom() + 18.0;

    // The filters, then the lists (their chips wrap under them on narrow pages).
    let in_list = state.videos.shown_list().is_some();
    let options = [
        SegOption::new(Some(Filter::All), tr("All")),
        SegOption::new(Some(Filter::Worlds), tr("Worlds")),
        SegOption::new(Some(Filter::Videos), tr("Videos")),
    ];
    let seg_w = widgets::segmented_width(ui, &options, false);
    let mut chosen = if in_list { None } else { Some(state.filter) };
    let lists_x = head.left() + seg_w + 20.0;
    let lists_w = head.right() - lists_x;
    let new_list = state.filter == Filter::Videos || in_list;
    let show_lists = new_list || videos::has_lists(&state.videos);
    // The chips are laid out (and drawn) after the timeline, over it; their height is the one they had at the last frame.
    let chips_h = ctx.data(|d| d.get_temp::<f32>(Id::unique("history-chips-h"))).unwrap_or(40.0).max(40.0);
    let content_top = controls_top + chips_h + 20.0;
    let below = Rect::from_min_max(pos2(page.left(), content_top), page.max);

    // The search and filter: a new one starts at the top.
    let q = state.query.trim().to_lowercase();
    state.videos.set_query(&q);
    let asked = format!("{:?}|{}|{q}", state.filter, state.videos.shown_list().unwrap_or(""));
    let fresh = super::new_search(&mut state.searched, &asked);
    let timeline = if in_list { None } else { state.timeline(cx.snap.vrchat.running, now) };
    if timeline.as_ref().is_some_and(|t| !t.items.is_empty()) {
        // "Today" is yesterday after midnight.
        ctx.request_repaint_after(super::after_seconds(super::local_day(now).1));
    }
    // The item that was at the top of the view, where the timeline made since put it.
    let moved = match (&state.anchor, &timeline) {
        (Some((key, was, made)), Some(t)) if t.serial != *made && state.offset > 1.0 => t.items.iter().find(|i| i.key == *key).map(|i| i.top - was),
        _ => None,
    };
    let from = orbiters_ui::blur::next_shape(ui);
    let mut scroll = egui::ScrollArea::vertical().id_salt("history");
    if fresh {
        scroll = scroll.vertical_scroll_offset(0.0);
    } else if let Some(dy) = moved.filter(|d| d.abs() > 0.5) {
        scroll = scroll.vertical_scroll_offset((state.offset + dy).max(0.0));
    }
    let lead = content_top - page.top();
    let mut drawn_first = None;
    let output = scroll.auto_shrink([false, false]).scroll_bar_rect(below).show(ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: 32, right: 32, top: 0, bottom: 40 }).show(ui, |ui| {
            ui.add_space(lead);
            ui.spacing_mut().item_spacing = vec2(0.0, 20.0);
            if in_list {
                videos::list_page(ui, cx, &mut state.videos, now, acts);
                return;
            }
            match &timeline {
                None => loading(ui),
                Some(t) if t.items.is_empty() => empty_state(ui, cx, state, below.height() * 0.6),
                Some(t) => drawn_first = items(ui, cx, state, t, now, acts),
            }
        });
    });
    state.offset = output.state.clamped_offset().y;
    state.first_card = drawn_first;
    // The item at the top of the view now.
    state.anchor = timeline.as_ref().and_then(|t| {
        let top = state.offset - lead + cx.top;
        let i = t.items.partition_point(|i| i.top + i.height <= top);
        t.items.get(i).map(|i| (i.key.clone(), i.top, t.serial))
    });
    super::under_top(ui, cx, "history", from, content_top - 10.0);

    // The heading, the search, the pictures folder, the filters and the lists, over the timeline.
    let (head_r, head_a) = super::entering(ui, cx, 0, head);
    let sub = heading_sub(state, timeline.as_deref());
    {
        let mut hu = ui.new_child(UiBuilder::new().max_rect(head_r).id_salt("history-title"));
        hu.multiply_opacity(head_a);
        super::heading_in(&hu, head_r, tr("History"), Some(&sub), search_r.left() - head.left() - 16.0);
    }
    let mut su = ui.new_child(UiBuilder::new().max_rect(search_r).id_salt("history-search"));
    widgets::search_field(&mut su, "history-search", &mut state.query, tr("Search worlds and videos"), search_w);
    if IconButton::new(icons::IMAGES, mark("Open VRChat's pictures folder")).show_at(ui, folder_r).clicked() {
        if let Some(dir) = visited::screenshot_dirs().into_iter().next() {
            let r = crate::controller::open_path(&dir);
            cx.run(&ctx, r);
        }
    }
    let (seg_r, seg_a) = super::entering(ui, cx, 1, Rect::from_min_size(pos2(head.left(), controls_top), vec2(seg_w, 40.0)));
    let mut gu = ui.new_child(UiBuilder::new().max_rect(seg_r).id_salt("history-filters"));
    gu.multiply_opacity(seg_a);
    if widgets::segmented(&mut gu, "history-filter", &mut chosen, &options, false) {
        if let Some(f) = chosen {
            state.set_filter(f);
        }
    } else if in_list && chosen.is_some() {
        state.videos.show_history();
    }
    let mut h = 40.0;
    if show_lists && lists_w > 120.0 {
        let p = ui.painter();
        p.vline(lists_x - 10.0, (controls_top + 10.0)..=(controls_top + 30.0), egui::Stroke::new(1.0, theme::white(0.1)));
        h = videos::lists_row(ui, cx, &mut state.videos, pos2(lists_x, controls_top + 4.0), lists_w, new_list, acts).max(32.0) + 8.0;
    }
    ctx.data_mut(|d| d.insert_temp(Id::unique("history-chips-h"), h));
}

/// The line under the title: what the history holds.
fn heading_sub(state: &State, timeline: Option<&Timeline>) -> String {
    if let Some(id) = state.videos.shown_list() {
        let _ = id;
        return tr("A list of the videos you bookmarked").to_string();
    }
    let Some(t) = timeline else { return tr("Reading VRChat's logs…").to_string() };
    let worlds = {
        let mut ids: Vec<&str> = t.visits.iter().map(|v| v.world_id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    };
    let pictures: usize = state.worlds.list().map_or(0, |l| l.iter().map(|w| w.shots.len()).sum());
    let mut parts = vec![
        fill(&tr_n("{total} world", "{total} worlds", worlds as u64), &[("total", &format::integer(worlds as f64))]),
        fill(&tr_n("{total} video", "{total} videos", t.rows.len() as u64), &[("total", &format::integer(t.rows.len() as f64))]),
    ];
    if pictures > 0 {
        parts.push(fill(&tr_n("{total} picture", "{total} pictures", pictures as u64), &[("total", &format::integer(pictures as f64))]));
    }
    parts.join(" · ")
}

/// While the visits are read: cards that shimmer.
fn loading(ui: &mut Ui) {
    for _ in 0..4 {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), VISIT_H), Sense::hover());
        if ui.is_rect_visible(r) {
            super::sessions::shimmer_card(ui, r);
        }
    }
}

/// Nothing to show: why, and what shows here.
fn empty_state(ui: &mut Ui, cx: &Cx, state: &State, height: f32) {
    let searching = !state.query.trim().is_empty();
    let (title, text) = match (searching, state.filter) {
        (true, Filter::Worlds) => (tr("No world matches"), tr("Try another name.")),
        (true, Filter::Videos) => (tr("No video matches"), tr("Try a title, a channel, a world or a part of the link.")),
        (true, Filter::All) => (tr("Nothing matches"), tr("Try a world's name, a video's title, a channel or a part of a link.")),
        (false, _) if !cx.snap.vrchat.log_found => (tr("VRChat was not found"), tr("Your history shows up here once VRChat ran on this computer.")),
        (false, Filter::Worlds) => (tr("No world yet"), tr("Worlds you visit in VRChat show up here, with the pictures you take and the sessions you record there.")),
        (false, Filter::Videos) => (tr("No video yet"), tr("Videos the worlds' video players play in VRChat show up here, with the world and when, ready to copy or bookmark.")),
        (false, Filter::All) => (tr("Nothing yet"), tr("The worlds you visit in VRChat and the videos their players play show up here, day by day.")),
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height.max(240.0)), Sense::hover());
    let (rect, alpha) = super::entering(ui, cx, 2, rect);
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    let t = anim::clock(ui.ctx(), 30.0);
    let bob = -8.0 * ease::in_out(ease::mirror(t, 2.0));
    let lr = Rect::from_center_size(rect.center() + vec2(0.0, -44.0 + bob), logo::size_for_width(70.0));
    logo::paint(&p, lr, logo::Look::default());
    widgets::text(&p, rect.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, &Txt::new(title, 17.0).weight(weight::SEMIBOLD));
    let g = p.layout_job({
        let mut job = Txt::new(text, 13.0).color(theme::fg_3()).line_height(20.0).job(380.0);
        job.halign = egui::Align::Center;
        job
    });
    p.galley(pos2(rect.center().x, rect.center().y + 34.0), g, theme::fg_3());
}

/// The items in view; returns where the first stay was drawn.
fn items(ui: &mut Ui, cx: &mut Cx, state: &mut State, t: &Timeline, now: u64, acts: &mut Vec<videos::Act>) -> Option<Rect> {
    let ctx = ui.ctx().clone();
    let width = ui.available_width();
    let (area, _) = ui.allocate_exact_size(vec2(width, t.height), Sense::hover());
    let clip = ui.clip_rect();
    let first = t.items.partition_point(|i| area.top() + i.top + i.height < clip.top());
    let mut first_card = None;
    let mut pick = std::mem::take(&mut state.pick_first);
    let mut visit_act: Option<(usize, VisitAct)> = None;
    for (n, item) in t.items.iter().enumerate().skip(first) {
        let r = Rect::from_min_size(pos2(area.left(), area.top() + item.top), vec2(width, item.height));
        if r.top() > clip.bottom() {
            break;
        }
        // The first items in view come in one after the other when the page is entered.
        let (alpha, dy) = widgets::entrance(ui, Id::unique(("history-enter", cx.visit, n.min(12))), cx.entered, 1 + n.min(12));
        let r = r.translate(vec2(0.0, dy));
        let mut iu = ui.new_child(UiBuilder::new().max_rect(r).id_salt(("history-item", &item.key)));
        iu.multiply_opacity(alpha);
        match &item.kind {
            Kind::Day { name, sub } => day_heading(&iu, r, name, sub),
            Kind::Visit { visit, videos: shown } => {
                let v = &t.visits[*visit];
                let card = Rect::from_min_size(r.min, vec2(r.width(), r.height() - GAP));
                if first_card.is_none() {
                    first_card = Some(card);
                }
                if let Some(a) = visit_card(&mut iu, cx, state, card, v, now) {
                    visit_act = Some((*visit, a));
                }
                let mut y = card.top() + VISIT_H + NESTED_TOP;
                if !shown.is_empty() {
                    iu.painter().hline((card.left() + 16.0)..=(card.right() - 16.0), y - NESTED_TOP / 2.0, egui::Stroke::new(1.0, theme::white(0.06)));
                }
                for j in shown {
                    let row_r = Rect::from_min_size(pos2(card.left() + 16.0, y), vec2(card.width() - 32.0, NESTED_H));
                    y += NESTED_H;
                    if !iu.is_rect_visible(row_r) {
                        continue;
                    }
                    let look = RowLook { thumb: NESTED_THUMB, world: false, clock: true };
                    if let Some(a) = videos::row(&mut iu, &mut state.videos, row_r, &t.rows[*j], now, look, std::mem::take(&mut pick)) {
                        acts.push(a);
                    }
                }
            }
            Kind::Video(j) => {
                let card = Rect::from_min_size(r.min, vec2(r.width(), r.height() - GAP));
                widgets::frame(iu.painter(), card, CARD_RADIUS, theme::surface());
                let row_r = card.shrink2(vec2(14.0, 0.0));
                let look = RowLook { thumb: VIDEO_THUMB, world: true, clock: true };
                if let Some(a) = videos::row(&mut iu, &mut state.videos, row_r, &t.rows[*j], now, look, std::mem::take(&mut pick)) {
                    acts.push(a);
                }
            }
        }
    }
    if let Some((i, act)) = visit_act {
        visit_do(&ctx, cx, state, &t.visits[i], act);
    }
    first_card
}

/// A day's name, and what it holds beside it.
fn day_heading(ui: &Ui, r: Rect, name: &str, sub: &str) {
    let p = ui.painter();
    let y = r.bottom() - 18.0;
    let at = widgets::text(p, pos2(r.left() + 4.0, y), Align2::LEFT_CENTER, &Txt::new(name, 17.0).weight(weight::SEMIBOLD));
    if !sub.is_empty() {
        widgets::text_truncated(p, pos2(at.right() + 12.0, y + 1.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.5).color(theme::fg_3()), r.right() - at.right() - 16.0);
    }
}

/// The world of a stay, as History's worlds' part read it.
fn world_of<'a>(state: &'a State, v: &Visit) -> Option<&'a Arc<VisitedWorld>> {
    state.worlds.list()?.iter().find(|w| w.id == v.world_id)
}

/// A stay's picture: one taken during it, else the world's own (its newest picture, a capture's, VRChat's).
fn cover(ctx: &egui::Context, state: &mut State, v: &Visit, world: Option<&Arc<VisitedWorld>>) -> Option<TextureHandle> {
    if let Some(world) = world {
        if let Some(shot) = v.shots.first().and_then(|k| world.shots.get(*k)) {
            if let Some(t) = state.staged.get(&shot.path.to_string_lossy().to_string()) {
                return Some(t.clone());
            }
            if !state.fixed {
                return state.worlds.picture(ctx, &Picture::Shot { path: shot.path.clone(), size: shot.size, width: THUMB_WIDTH });
            }
        }
    }
    if let Some(t) = state.staged.get(&v.world_id) {
        return Some(t.clone());
    }
    let world = world?.clone();
    if state.fixed {
        return None;
    }
    let info = if world.shots.is_empty() && !world.sessions.iter().any(|s| s.has_thumbnail) { state.worlds.info(ctx, &world.id) } else { None };
    let picture = world_part::cover(&world, info.as_ref(), THUMB_WIDTH)?;
    state.worlds.picture(ctx, &picture)
}

/// A picture taken during a stay, small.
fn shot_texture(ctx: &egui::Context, state: &mut State, world: &VisitedWorld, k: usize) -> Option<TextureHandle> {
    let shot = world.shots.get(k)?;
    if let Some(t) = state.staged.get(&shot.path.to_string_lossy().to_string()) {
        return Some(t.clone());
    }
    if state.fixed {
        return None;
    }
    state.worlds.picture(ctx, &Picture::Shot { path: shot.path.clone(), size: shot.size, width: THUMB_WIDTH })
}

/// When a stay began, and until when or how long: "21:04 – 22:30 · 1 h 26 min", "Since 21:04 · You're here".
fn when_line(v: &Visit, now: u64) -> String {
    let start = crate::words::local_clock(v.start);
    match (v.end, v.here) {
        (_, true) => format!("{} · {}", tr!("Since {time}", time = start), stay_length(now.saturating_sub(v.start))),
        (Some(end), _) => format!("{start} – {} · {}", crate::words::local_clock(end), stay_length(end - v.start)),
        (None, false) => start,
    }
}

/// The instance's kind and region: "Friends+ · EU", when known.
fn instance_line(v: &Visit) -> Option<(&'static str, String)> {
    let instance = v.instance.as_deref().filter(|i| orbiters_core::vrchat_launch::is_destination(&v.world_id, i))?;
    let (access, region) = orbiters_core::launcher_feed::access(instance);
    Some((super::launcher::access_icon(access), format!("{} · {}", tr(super::launcher::access_name(access)), super::launcher::region_tag(&region))))
}

/// One stay: the picture, the world's name, when and how long, the instance, the pictures taken there; Select for launch
/// and its menu. Returns what was pressed.
fn visit_card(ui: &mut Ui, cx: &Cx, state: &mut State, r: Rect, v: &Visit, now: u64) -> Option<VisitAct> {
    let ctx = ui.ctx().clone();
    let world = world_of(state, v).cloned();
    let head = Rect::from_min_size(r.min, vec2(r.width(), VISIT_H));
    let id = Id::unique(("history-visit", &v.world_id, v.start));
    let resp = ui.interact(head, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SOFT);
    let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let p = ui.painter().clone();
    widgets::frame(&p, r, CARD_RADIUS, theme::mix(theme::surface(), theme::surface_soft(), 0.5 * hover));
    let cover_r = Rect::from_min_size(pos2(r.left() + 14.0, r.top() + (VISIT_H - COVER.y) / 2.0), COVER);
    let tex = cover(&ctx, state, v, world.as_ref());
    super::sessions::thumb_shape(&p, cover_r.shrink(1.5 * press), CornerRadius::same(12), tex.as_ref(), 1.0 + 0.05 * ease::out_cubic(hover));
    if v.here {
        let at = pos2(cover_r.left() + 8.0, cover_r.top() + 8.0);
        super::sessions::badge(&p, ui, at, tr("You're here"), theme::alpha(theme::ink_950(), 0.7), theme::accent(), false);
    }

    // The actions at the right: the menu, Select for launch; the pictures taken there before them.
    let menu_r = Rect::from_min_size(pos2(r.right() - 14.0 - 36.0, head.center().y - 18.0), vec2(36.0, 36.0));
    let select = Button::new(tr("Select for launch")).icon(icons::PLAY).variant(Variant::Secondary).size(Size::Sm).id_salt(("history-select", &v.world_id, v.start));
    let select_w = select.desired_width(ui);
    let select_r = Rect::from_min_size(pos2(menu_r.left() - 8.0 - select_w, head.center().y - 16.0), vec2(select_w, 32.0));
    let x = cover_r.right() + 16.0;
    let mut actions_left = select_r.left() - 12.0;
    let mut act = None;
    if let Some(w) = world.as_ref().filter(|_| !v.shots.is_empty()) {
        // As many as fit beside the words, three at most; the last says how many more.
        let tile = vec2(72.0, 40.5);
        let fit = (((actions_left - x - 220.0) / (tile.x + 6.0)).floor().max(0.0) as usize).min(3).min(v.shots.len());
        for i in 0..fit {
            let tr_r = Rect::from_min_size(pos2(actions_left - (fit - i) as f32 * (tile.x + 6.0) + 6.0 - 6.0, head.center().y - tile.y / 2.0), tile);
            let k = v.shots[i];
            let tex = shot_texture(&ctx, state, w, k);
            let tid = id.with(("shot", i));
            let tresp = ui.interact(tr_r, tid, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let th = anim::toggle(&ctx, tid.with("hover"), tresp.hovered(), Spring::SOFT);
            super::sessions::thumb_shape(&p, tr_r, CornerRadius::same(8), tex.as_ref(), 1.0 + 0.06 * th);
            let more = v.shots.len() - fit;
            if i + 1 == fit && more > 0 {
                p.rect_filled(tr_r, theme::radius(8.0), theme::black(0.55));
                widgets::text(&p, tr_r.center(), Align2::CENTER_CENTER, &Txt::new(format!("+{more}"), 13.0).weight(weight::SEMIBOLD));
            }
            if tresp.clicked() {
                act = Some(VisitAct::Picture(cover_r, k));
            }
        }
        if fit > 0 {
            actions_left -= fit as f32 * (tile.x + 6.0) + 8.0;
        }
    }
    let text_w = (actions_left - x).max(80.0);
    widgets::text_truncated(&p, pos2(x, head.top() + 32.0), Align2::LEFT_CENTER, &Txt::new(&v.name, 16.0).weight(weight::SEMIBOLD), text_w);
    widgets::text_truncated(&p, pos2(x, head.top() + 55.0), Align2::LEFT_CENTER, &Txt::new(when_line(v, now), 12.5).color(theme::fg_3()), text_w);
    let mut px = x;
    let py = head.top() + 84.0;
    let mut pills: Vec<(&str, String)> = Vec::new();
    if let Some((glyph, line)) = instance_line(v) {
        pills.push((glyph, line));
    }
    if !v.shots.is_empty() {
        pills.push((icons::IMAGES, tr_n("{count} picture", "{count} pictures", v.shots.len() as u64)));
    }
    if state.filter == Filter::Worlds && !v.videos.is_empty() {
        pills.push((icons::FILM_STRIP, tr_n("{count} video", "{count} videos", v.videos.len() as u64)));
    }
    for (glyph, label) in pills {
        let w = widgets::text_size(ui, &Txt::new(&label, 11.5)).x + 40.0;
        if px + w > actions_left {
            break;
        }
        px += widgets::pill_at(&p, ui, pos2(px, py), Some(glyph), &label) + 6.0;
    }

    if select.show_at(ui, select_r).clicked() {
        act = Some(VisitAct::Select);
    }
    if let Some(w) = world.as_ref() {
        let sharable = (w.reconstructed() > 0 || !w.shots.is_empty()) && !state.worlds.preparing_share();
        let acts = world_part::card_acts(w, sharable);
        let items: Vec<popup::Item> = acts.iter().map(|(i, _)| *i).collect();
        if let Some(i) = popup::menu_button(ui, ("history-visit-menu", &v.world_id, v.start), menu_r, icons::DOTS_THREE, tr("More"), &items) {
            act = Some(VisitAct::Card(acts[i].1, cover_r));
        }
        if let Some((_, a)) = popup::context_menu(ui, &resp, "history-visit", || world_part::card_acts(w, sharable), |(i, _)| *i) {
            act = Some(VisitAct::Card(a, cover_r));
        }
    }
    if act.is_none() && resp.clicked() {
        act = Some(VisitAct::Open(cover_r));
    }
    let _ = cx;
    act
}

/// Does what was pressed on a stay.
fn visit_do(ctx: &egui::Context, cx: &mut Cx, state: &mut State, v: &Visit, act: VisitAct) {
    let Some(world) = world_of(state, v).cloned() else { return };
    match act {
        VisitAct::Open(origin) | VisitAct::Card(CardAct::Open, origin) => state.worlds.open_world(ctx, &world.id, origin),
        VisitAct::Picture(origin, k) => {
            state.worlds.open_world(ctx, &world.id, origin);
            state.worlds.view_picture(k);
        }
        VisitAct::Select => {
            let instance = v.instance.clone().filter(|i| orbiters_core::vrchat_launch::is_destination(&v.world_id, i));
            cx.go = Some(Go::Visit { world_id: v.world_id.clone(), new: instance.is_none(), instance: instance.unwrap_or_default(), name: v.name.clone() });
        }
        VisitAct::Card(CardAct::Share(public), origin) => state.worlds.share(ctx, cx, &world, public, origin),
        VisitAct::Card(a, _) => world_part::card_act(ctx, cx, a, &world),
    }
}
