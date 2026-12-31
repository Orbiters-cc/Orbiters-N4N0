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
use orbiters_core::history_import::Timeline as Stored;
use orbiters_core::video_history::Played;
use orbiters_core::visited;
use orbiters_i18n::{mark, tr, tr_n, tr_n_grouped};
use orbiters_ui::anim::{self, ease, Spring};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, IconButton, SegOption, Size, Variant};
use orbiters_ui::{icons, logo, popup, shared};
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
    /// Its world in the worlds' list the timeline was made with (its pictures, captures), when listed.
    pub(super) world: Option<usize>,
    /// No join of it was read (the logs that had it are gone): a world known by its pictures or captures alone, at
    /// the latest of them, all its pictures with it (Visited worlds listed it too).
    pub(super) seen: bool,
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
    /// How many worlds were visited, how many pictures were taken in them (the heading says so).
    pub(super) worlds: usize,
    pub(super) pictures: usize,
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
#[derive(Clone, Debug)]
struct SharedStay {
    world_id: String,
    instance: String,
    name: String,
    at: u64,
    end: Option<u64>,
}

fn stays(src: &Sources, rows: &[Row], now: u64, shared: Option<&SharedStay>, stored: &Stored) -> Vec<Visit> {
    let worlds: HashMap<&str, usize> = src.worlds.iter().enumerate().map(|(i, w)| (w.id.as_str(), i)).collect();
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
            let world = worlds.get(id).copied();
            let name = src.visits.worlds.get(id).and_then(|v| v.name.clone()).filter(|n| !n.is_empty()).or_else(|| world.map(|w| src.worlds[w].name.clone()).filter(|n| !n.is_empty()));
            Visit {
                world_id: id.to_string(),
                name: name.unwrap_or_else(|| tr("A world").to_string()),
                start: at,
                end,
                here: i == last && src.running && !restarted,
                instance: instances.get(&(id, at)).map(|s| s.to_string()),
                world,
                seen: false,
                shots: Vec::new(),
                videos: Vec::new(),
            }
        })
        .collect();
    // Join the account's unbounded history into this display only. Keep the
    // local join time (and its live indicator) for a matching recorder entry.
    let local = visits.len();
    for stay in &stored.stays {
        let start = stay.start as u64;
        let instance = (!stay.instance.is_empty()).then(|| stay.instance.clone());
        let end = stay.seconds.and_then(|d| start.checked_add(d as u64));
        let near = orbiters_core::my_history::SAME_START as u64;
        let i = visits[..local].partition_point(|v| v.start < start.saturating_sub(near));
        let matching = visits[i..local].iter_mut().take_while(|v| v.start <= start.saturating_add(near))
            .filter(|v| v.world_id == stay.world_id && (instance.is_none() || v.instance.is_none() || v.instance == instance))
            .min_by_key(|v| v.start.abs_diff(start));
        if let Some(v) = matching {
            if v.instance.is_none() { v.instance = instance; }
            if !v.here && v.end.is_none() { v.end = end.filter(|e| *e > v.start); }
        } else {
            visits.push(Visit {
                world_id: stay.world_id.clone(), name: if stay.world.is_empty() {tr("A world").into()} else {stay.world.clone()},
                start, end, here: false, instance, world: worlds.get(stay.world_id.as_str()).copied(),
                seen: false, shots: Vec::new(), videos: Vec::new(),
            });
        }
    }
    if visits.len() != local {visits.sort_by(|a,b| (a.start,&a.world_id).cmp(&(b.start,&b.world_id)));}
    // The account store outlives the timeline's limited join list. Bring the selected
    // stay into this view only, preserving its exact instance even after its run rolled off.
    if let Some(s) = shared {
        let i = visits.partition_point(|v| (v.start, &v.world_id) < (s.at, &s.world_id));
        if let Some(v) = visits.get_mut(i).filter(|v| v.world_id == s.world_id && v.start == s.at) {
            v.instance = Some(s.instance.clone());
            if !v.here && s.end.is_some() {
                v.end = s.end;
            }
        } else {
            visits.insert(
                i,
                Visit {
                    world_id: s.world_id.clone(),
                    name: if s.name.is_empty() { tr("A world").into() } else { s.name.clone() },
                    start: s.at,
                    end: s.end,
                    here: false,
                    instance: Some(s.instance.clone()),
                    world: worlds.get(s.world_id.as_str()).copied(),
                    seen: false,
                    shots: Vec::new(),
                    videos: Vec::new(),
                },
            );
        }
    }
    // The pictures taken during each stay (a world's pictures are the newest first).
    for i in 0..visits.len() {
        let next = visits.get(i + 1).map(|v| v.start);
        let (start, until) = (visits[i].start, visits[i].until(now, next));
        if let Some(w) = visits[i].world.map(|w| &src.worlds[w]) {
            visits[i].shots = w.shots.iter().enumerate().filter(|(_, s)| (start..until).contains(&s.info.taken)).map(|(k, _)| k).collect();
        }
    }
    // The worlds no join was read of, known by their pictures or captures: at their latest, with all their pictures.
    let joined: std::collections::HashSet<&str> = visits.iter().map(|v| v.world_id.as_str()).collect();
    let mut seen: Vec<Visit> = src
        .worlds
        .iter()
        .enumerate()
        .filter(|(_, w)| !joined.contains(w.id.as_str()) && shared.is_none_or(|s| s.world_id != w.id) && w.last > 0)
        .map(|(i, w)| Visit {
            world_id: w.id.clone(),
            name: if w.name.is_empty() { tr("A world").to_string() } else { w.name.clone() },
            start: w.last,
            end: None,
            here: false,
            instance: None,
            world: Some(i),
            seen: true,
            shots: (0..w.shots.len()).collect(),
            videos: Vec::new(),
        })
        .collect();
    if !seen.is_empty() {
        visits.append(&mut seen);
        visits.sort_by_key(|v| v.start);
    }
    // Each video under the stay it played in: the stay begun last before it, of its world, that had not ended yet.
    for (j, row) in rows.iter().enumerate() {
        let k = visits.partition_point(|v| v.start <= row.when);
        let Some(k) = k.checked_sub(1) else { continue };
        if visits[k].seen {
            continue;
        }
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
    build_with_shared(src, filter, q, now, None, &Stored::default())
}

fn build_with_shared(src: &Sources, filter: Filter, q: &str, now: u64, shared: Option<&SharedStay>, stored: &Stored) -> Timeline {
    let q = q.trim();
    let find = orbiters_core::search::Query::new(q);
    let mut rows: Vec<Row> = src.videos.iter().map(Row::of_played).collect();
    if !stored.videos.is_empty() {
        let local: HashMap<_,_> = src.videos.iter().map(|v| (orbiters_core::video_history::canonical(&v.url), v)).collect();
        for v in &stored.videos {
            let duplicate = local.get(&orbiters_core::video_history::canonical(&v.url)).is_some_and(|p| {
                [p.first,p.last].iter().any(|at| at.abs_diff(v.last) <= orbiters_core::my_history::SAME_PLAY as u64)
            });
            if !duplicate { rows.push(Row::of_played(v)); }
        }
    }
    rows.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| a.url.cmp(&b.url)));
    let visits = stays(src, &rows, now, shared, stored);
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
    let mut ids: Vec<&str> = visits.iter().map(|v| v.world_id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    let (worlds, pictures) = (ids.len(), src.worlds.iter().map(|w| w.shots.len()).sum());
    Timeline { visits, rows, items, height: y, worlds, pictures, serial: 0 }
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
pub(super) fn stay_length(seconds: u64) -> String {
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
    worlds: u64,
    videos: u64,
    filter: Filter,
    query: String,
    running: bool,
    day: i64,
    language: orbiters_i18n::Language,
}

/// The item that was at the top of the view: its key, its top in the timeline it was measured in, that timeline.
type Anchor = (String, f32, u64);

type FileTimes = [Option<SystemTime>; 3];

/// What a reading brought: only what is not as the page has it.
struct Reading {
    visits: Option<visited::History>,
    stored: Option<Stored>,
    /// What the account's history is now ([`orbiters_core::history_import::timeline_unless`]).
    mark: Option<u64>,
    at: FileTimes,
}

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
    loading: Job<Reading>,
    stored: Stored,
    /// The mark of `stored` (none: not read yet).
    mark: Option<u64>,
    account: Option<String>,
    read_at: FileTimes,
    /// Bumped at each reading that brought something else.
    visits_serial: u64,
    shared: Option<SharedStay>,
    jump_to_shared: bool,
    file: super::Watch<u64, FileTimes>,
    file_at: Option<FileTimes>,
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

    /// Whether History (worlds or videos) holds decoded GPU textures safe to release while unseen.
    pub fn has_unseen_cache(&self) -> bool {
        self.worlds.has_unseen_cache() || self.videos.has_unseen_cache() || self.timeline.is_some()
    }

    /// Releases decoded world covers, picture loaders, and YouTube thumbnails while History is unseen or backgrounded.
    pub fn let_go_of_unseen_cache(&mut self) -> bool {
        let mut shed = false;
        shed |= self.worlds.release_pictures();
        shed |= self.videos.release_pictures();
        // Laid out again in the page's first frame back, from what was read.
        shed |= self.timeline.take().is_some();
        shed
    }

    /// Shows `filter` (a page of the window named by its old name: Worlds, Videos), back on the timeline.
    pub fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.videos.show_history();
    }

    pub fn filter(&self) -> Filter {
        self.filter
    }

    pub fn open_shared(&mut self, world_id: String, instance: String, name: String, at: u64, end: Option<u64>) {
        self.worlds.close_picture();
        self.worlds.close_world();
        self.set_filter(Filter::All);
        self.query.clear();
        self.shared = Some(SharedStay { world_id, instance, name, at, end });
        self.jump_to_shared = true;
        self.timeline = None;
        self.anchor = None;
    }

    /// The account-specific join is only part of the timeline while visiting it from a profile.
    pub fn leave_shared(&mut self) {
        if self.shared.take().is_some() {
            self.timeline = None;
            self.jump_to_shared = false;
            self.anchor = None;
        }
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

    pub(crate) fn stand_in_stored(&mut self, stored: Stored) {
        self.stored = stored;
        self.visits_serial += 1;
    }

    /// Reads the visits again when the tray service wrote them (looked at every few seconds while the page shows).
    fn refresh(&mut self, ctx: &egui::Context, visit: u64, account: Option<&str>) {
        if self.fixed {
            return;
        }
        if self.account.as_deref() != account {
            if self.account.is_some() {
                self.shared = None;
                self.jump_to_shared = false;
            }
            self.account = account.map(str::to_owned);
            self.file.stop();
            self.file_at = None;
            self.loading = Job::default();
            self.stored = Stored::default();
            self.mark = None;
            self.visits = None;
            self.timeline = None;
        }
        if let Some(read) = self.loading.take() {
            self.visits_serial += u64::from(read.visits.is_some() || read.stored.is_some());
            if let Some(visits) = read.visits {
                self.visits = Some(Arc::new(visits));
            }
            if let Some(stored) = read.stored {
                self.stored = stored;
            }
            self.mark = read.mark;
            self.read_at = read.at;
        }
        let looked = self.file.keep(ctx, &visit, Duration::from_secs_f64(LOOK_EVERY), || {
            let file = visited::history_file();
            let db = account.map(orbiters_core::history_store::file);
            let wal = db.as_ref().map(|p| p.with_extension("sqlite3-wal"));
            move || [Some(&file), db.as_ref(), wal.as_ref()].map(|p| p.and_then(|p| p.metadata().and_then(|m| m.modified()).ok()))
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
                let account = self.account.clone();
                let had = self.mark;
                let new_visits = self.visits.is_none() || at[0] != self.read_at[0];
                self.loading = Job::spawn(ctx, move || {
                    let (mark, stored) = match account.as_deref().and_then(orbiters_core::history_import::reader) {
                        Some(conn) => orbiters_core::history_import::timeline_unless(&conn, had),
                        // No history (yet): an empty one, said once.
                        None => (Some(0), (had != Some(0)).then(Stored::default)),
                    };
                    Reading { visits: new_visits.then(|| visited::History::load(&file)), stored, mark, at }
                });
            }
        }
    }

    /// The timeline for what is read now, made again only when that changed.
    fn timeline(&mut self, running: bool, now: u64) -> Option<Arc<Timeline>> {
        let visits = self.visits.clone()?;
        let worlds = self.worlds.list_serial();
        let videos = self.videos.history_serial();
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
        let mut t = build_with_shared(&src, made.filter, &made.query, now, self.shared.as_ref(), &self.stored);
        self.serial += 1;
        t.serial = self.serial;
        let t = Arc::new(t);
        self.timeline = Some((made, t.clone()));
        Some(t)
    }
}

/// Whether what [`prepare`] asked for is in (`App::ready_first_page`).
pub fn prepared(state: &State) -> bool {
    state.fixed || state.visits.is_some()
}

/// What the page shows on its first frame, read before it (`App::prepare`).
pub fn prepare(ui: &Ui, cx: &Cx, state: &mut State) {
    state.refresh(ui.ctx(), cx.visit, crate::controller::social::any_account_of(cx.snap));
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
    state.refresh(&ctx, cx.visit, crate::controller::social::any_account_of(cx.snap));
    let now = state.videos.tick(&ctx, cx);
    // The timeline fades under the world's page while it flies open (how far, as the last frame drew it).
    let shown = 1.0 - ease::out_cubic(state.worlds.progress().clamp(0.0, 1.0));
    let interactive = !state.worlds.is_open();
    let mut acts: Vec<videos::Act> = Vec::new();
    if shown > 0.01 || state.worlds.is_flying() {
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
    // The lists are the videos': not beside the worlds alone.
    let show_lists = new_list || (state.filter == Filter::All && videos::has_lists(&state.videos));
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
    // The stay under way says how long it lasts so far: drawn again when that turns a minute (rounded at the half).
    if let Some(v) = timeline.as_ref().and_then(|t| t.visits.iter().rev().find(|v| v.here)) {
        ctx.request_repaint_after(super::after_seconds(60 - (now.saturating_sub(v.start) + 30) % 60));
    }
    // The item that was at the top of the view, where the timeline made since put it.
    let moved = match (&state.anchor, &timeline) {
        (Some((key, was, made)), Some(t)) if t.serial != *made && state.offset > 1.0 => t.items.iter().find(|i| i.key == *key).map(|i| i.top - was),
        _ => None,
    };
    let from = orbiters_ui::blur::next_shape(ui);
    let mut scroll = egui::ScrollArea::vertical().id_salt("history");
    let jump = if state.jump_to_shared {
        timeline.as_ref().and_then(|t| {
            let s = state.shared.as_ref()?;
            let key = format!("v{}@{}", s.world_id, s.at);
            let i = t.items.iter().position(|item| item.key == key)?;
            let previous = &t.items[i.saturating_sub(1)];
            Some(if matches!(previous.kind, Kind::Day { .. }) { previous.top } else { t.items[i].top })
        })
    } else {
        None
    };
    if let Some(top) = jump {
        state.jump_to_shared = false;
        scroll = scroll.vertical_scroll_offset(top);
    } else if fresh {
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
    super::under_top(ui, cx, "history", from, content_top - 10.0, output.state.clamped_offset().y);

    // The heading, the search, the pictures folder, the filters and the lists, over the timeline.
    let (head_r, head_a) = super::entering(ui, cx, 0, head);
    let sub = heading_sub(state, timeline.as_deref());
    {
        let mut hu = ui.new_child(UiBuilder::new().max_rect(head_r).id_salt("history-title"));
        hu.multiply_opacity(head_a);
        super::heading_in(&hu, head_r, tr("History"), Some(sub.as_str()).filter(|s| !s.is_empty()), search_r.left() - head.left() - 16.0);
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
    if state.videos.shown_list().is_some() {
        return tr("A list of the videos you bookmarked").to_string();
    }
    let Some(t) = timeline else { return tr("Reading VRChat's logs…").to_string() };
    let (worlds, pictures) = (t.worlds, t.pictures);
    if worlds == 0 && t.rows.is_empty() {
        return String::new();
    }
    let mut parts = vec![tr_n_grouped("{count} world", "{count} worlds", worlds as u64), tr_n_grouped("{count} video", "{count} videos", t.rows.len() as u64)];
    if pictures > 0 {
        parts.push(tr_n_grouped("{count} picture", "{count} pictures", pictures as u64));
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
                if let Some(a) = visit_card(&mut iu, state, card, v, now) {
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
    let at = widgets::text(p, pos2(r.left() + 4.0, y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(name), 17.0).weight(weight::SEMIBOLD));
    if !sub.is_empty() {
        widgets::text_truncated(p, pos2(at.right() + 12.0, y + 1.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.5).color(theme::fg_3()), r.right() - at.right() - 16.0);
    }
}

/// The world of a stay, as History's worlds' part read it (the timeline is made again when that list changes).
fn world_of<'a>(state: &'a State, v: &Visit) -> Option<&'a Arc<VisitedWorld>> {
    state.worlds.list()?.get(v.world?).filter(|w| w.id == v.world_id)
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
fn visit_card(ui: &mut Ui, state: &mut State, r: Rect, v: &Visit, now: u64) -> Option<VisitAct> {
    let ctx = ui.ctx().clone();
    let world = world_of(state, v).cloned();
    let head = Rect::from_min_size(r.min, vec2(r.width(), VISIT_H));
    let id = Id::unique(("history-visit", &v.world_id, v.start));
    let resp = ui.interact(head, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SOFT);
    let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let mut p = ui.painter().clone();
    let cover_r = Rect::from_min_size(pos2(r.left() + 14.0, r.top() + (VISIT_H - COVER.y) / 2.0), COVER);
    // The world's page grows out of the picture, and the name goes with it: their places are empty meanwhile.
    let mut taking = shared::source(&p, id, Some(world_part::who(&v.world_id)), cover_r);
    if taking.is_out() {
        // (Its page fades it; what goes with the page does not.)
        p.set_opacity(1.0);
    }
    widgets::frame(&p, r, CARD_RADIUS, theme::mix(theme::surface(), theme::surface_soft(), 0.5 * hover));
    let tex = cover(&ctx, state, v, world.as_ref());
    super::sessions::shared_picture(&mut taking, &p, cover_r.shrink(1.5 * press), [12.0; 4], tex.as_ref(), 1.0 + 0.05 * ease::out_cubic(hover));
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
            let tr_r = Rect::from_min_size(pos2(actions_left - (fit - i) as f32 * (tile.x + 6.0), head.center().y - tile.y / 2.0), tile);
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
    taking.text(super::sessions::NAME, &p, pos2(x, head.top() + 32.0), Align2::LEFT_CENTER, &Txt::new(&v.name, 16.0).weight(weight::SEMIBOLD), text_w);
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
    taking.done(&p);
    if act.is_none() && resp.clicked() {
        act = Some(VisitAct::Open(cover_r));
    }
    act
}

/// Does what was pressed on a stay.
fn visit_do(ctx: &egui::Context, cx: &mut Cx, state: &mut State, v: &Visit, act: VisitAct) {
    // Home's Where needs nothing of the world's list (a world whose pictures were not read yet is chosen as well).
    if let VisitAct::Select = act {
        let instance = v.instance.clone().filter(|i| orbiters_core::vrchat_launch::is_destination(&v.world_id, i));
        cx.go = Some(Go::Visit { world_id: v.world_id.clone(), new: instance.is_none(), instance: instance.unwrap_or_default(), name: v.name.clone() });
        return;
    }
    let Some(world) = world_of(state, v).cloned() else { return };
    match act {
        VisitAct::Open(origin) | VisitAct::Card(CardAct::Open, origin) => state.worlds.open_world(ctx, &world.id, origin),
        VisitAct::Picture(origin, k) => {
            state.worlds.open_world(ctx, &world.id, origin);
            state.worlds.view_picture(k);
        }
        VisitAct::Select => {}
        VisitAct::Card(CardAct::Share(public), origin) => state.worlds.share(ctx, cx, &world, public, origin),
        VisitAct::Card(a, _) => world_part::card_act(ctx, cx, a, &world),
    }
}

#[cfg(test)]
mod refresh_bench;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{Backend, Ctl};
    use crate::ipc::N4n0Command;
    use crate::state::Snapshot;
    use egui::{Event, Key, Modifiers, PointerButton, RawInput};
    use orbiters_core::settings::Settings;
    use orbiters_core::video_history::{Bookmarks, History};
    use orbiters_core::visited::{InstanceVisit, Run};
    use orbiters_ui::toast;
    use std::path::PathBuf;
    use std::sync::Mutex;

    const H: u64 = 3600;
    const D: u64 = 86_400;

    fn now_secs() -> u64 {
        visited::now()
    }

    /// Today's local noon: nothing of a test's day moves to another day however late it runs.
    fn noon() -> u64 {
        let now = now_secs();
        now + super::super::local_day(now).1 - 12 * H
    }

    /// Visits of the worlds `joins` names (world, at), in one VRChat run per `runs` start, instances named after the world.
    fn visits_of(joins: &[(&str, u64)], runs: &[u64]) -> visited::History {
        let mut h = visited::History::default();
        let mut runs: Vec<Run> = runs.iter().map(|s| Run { log: format!("output_log_{s}.txt"), started: *s, joins: Vec::new() }).collect();
        for (world, at) in joins {
            h.record(world, *at);
            h.worlds.get_mut(*world).unwrap().name = Some(world.trim_start_matches("wrld_").to_string());
            if let Some(r) = runs.iter_mut().rev().find(|r| r.started <= *at) {
                r.joins.push(InstanceVisit { world_id: world.to_string(), instance: format!("{}~region(eu)", at % 100_000), at: *at });
            }
        }
        h.runs = runs;
        h
    }

    fn played(url: &str, at: u64, world: Option<&str>, title: &str) -> Played {
        Played {
            url: url.into(),
            title: Some(title.into()),
            first: at,
            last: at,
            plays: 1,
            world_id: world.map(str::to_string),
            world: world.map(|w| w.trim_start_matches("wrld_").to_string()),
            ..Default::default()
        }
    }

    fn timeline(visits: &visited::History, videos: &[Played], running: bool, filter: Filter, q: &str, now: u64) -> Timeline {
        build(&Sources { visits, worlds: &[], videos, running }, filter, q, now)
    }

    /// What the timeline shows, in order: "day Today", "visit alpha [v1]", "video v2".
    fn shown(t: &Timeline) -> Vec<String> {
        t.items
            .iter()
            .map(|i| match &i.kind {
                Kind::Day { name, .. } => format!("day {name}"),
                Kind::Visit { visit, videos } => {
                    let v = &t.visits[*visit];
                    format!("visit {} {:?}", v.name, videos.iter().map(|j| t.rows[*j].title.clone().unwrap_or_default()).collect::<Vec<_>>())
                }
                Kind::Video(j) => format!("video {}", t.rows[*j].title.clone().unwrap_or_default()),
            })
            .collect()
    }

    #[test]
    fn history_shows_peer_recorder_stays_and_videos_without_polluting_the_local_file() {
        let account = "usr_00000000-0000-4000-8000-0000000000f3";
        let path = orbiters_core::history_store::file(account);
        assert!(path.starts_with(orbiters_core::paths::test_roots().config.clone()));
        let db = orbiters_core::history_store::open(&path).unwrap();
        db.execute_batch(
            "INSERT INTO stays VALUES(100,'wrld_from_peer',1,600,'A','42'),(120,'wrld_from_peer',3,580,'A','42');
            INSERT INTO watched VALUES(150,'https://example.test/a',1,'Video','A')",
        )
        .unwrap();
        let mut state = State::default();
        let ctx = egui::Context::default();
        let start = std::time::Instant::now();
        while state.visits.is_none() {
            state.refresh(&ctx, 1, Some(account));
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(10));
        }
        let t = state.timeline(false, 1000).unwrap();
        let visits: Vec<_> = t.visits.iter().filter(|v| v.world_id == "wrld_from_peer").collect();
        assert_eq!(visits.len(), 1);
        assert_eq!(visits[0].instance.as_deref(), Some("42"));
        assert_eq!(visits[0].videos.len(), 1);
        assert_eq!(t.rows[visits[0].videos[0]].world_id.as_deref(), Some("wrld_from_peer"));
        assert!(!state.visits.as_ref().unwrap().worlds.contains_key("wrld_from_peer"));
        state.refresh(&ctx, 2, None);
        assert!(state.timeline(false, 1000).is_none());
    }

    /// The recorder of friends writes the same file every half minute: the page neither reads its history again nor lays it out again for that.
    /// What it shows comes as before, whoever wrote it.
    #[test]
    fn a_friend_coming_online_reads_no_history_again_and_a_visit_that_ends_does() {
        let account = "usr_00000000-0000-4000-8000-0000000010f4";
        let write = |sql: &str| orbiters_core::history_store::open(&orbiters_core::history_store::file(account)).unwrap().execute_batch(sql).unwrap();
        write("INSERT INTO users (id, vrc_id) VALUES (1, 'usr_friend'); INSERT INTO stays VALUES(100,'wrld_mark',0,-1,'A','42');");
        let ctx = egui::Context::default();
        let mut state = State::default();
        let mut look = 0;
        // As the page's own look a few seconds later: what the file is now, and the reading it asks for, taken.
        let mut looked = |state: &mut State, account: &str| {
            look += 1;
            refresh_bench::reading(state, &ctx, look, account);
            let t = state.timeline(false, 5_000).unwrap();
            let ends: Vec<_> = t.visits.iter().filter(|v| v.world_id.starts_with("wrld_mark")).map(|v| (v.start, v.end)).collect();
            (state.visits_serial, t.serial, ends)
        };
        let first = looked(&mut state, account);
        assert_eq!(first.2, [(100, None)]);
        write("INSERT INTO sessions VALUES (1, 0, 100, 130)");
        assert_eq!(looked(&mut state, account), first, "a friend came online");
        write("UPDATE sessions SET end_at = 160");
        assert_eq!(looked(&mut state, account), first, "and is online still");
        write("UPDATE stays SET seconds = 600");
        let ended = looked(&mut state, account);
        assert_eq!(ended.2, [(100, Some(700))], "a visit's end, known late");
        assert!(ended.0 > first.0);
        write("INSERT INTO stays VALUES(2000,'wrld_mark_import',1,60,'B','7')");
        assert_eq!(looked(&mut state, account).2.len(), 2, "an import");
        write("DELETE FROM stays WHERE source = 1");
        assert_eq!(looked(&mut state, account).2.len(), 1, "and its removal");
        // Another account, whose history is empty, and this one again.
        let other = "usr_00000000-0000-4000-8000-0000000010f5";
        drop(orbiters_core::history_store::open(&orbiters_core::history_store::file(other)).unwrap());
        assert!(looked(&mut state, other).2.is_empty());
        assert_eq!(looked(&mut state, account).2, [(100, Some(700))]);
    }

    #[test]
    fn shared_link_targets_one_stay_even_after_the_original_log_rolls_off() {
        let n = noon();
        let mut state = State::default();
        state.visits = Some(Arc::new(visits_of(&[("wrld_a", n), ("wrld_a", n + H)], &[n])));
        state.filter = Filter::Videos;
        state.query = "other".into();
        state.open_shared("wrld_a".into(), "112".into(), "Shore".into(), n - H, Some(n - 60));
        let t = state.timeline(false, n + 2 * H).unwrap();
        assert_eq!(t.visits.len(), 3);
        assert_eq!(t.visits[0].instance.as_deref(), Some("112"));
        assert_eq!(t.visits[0].end, Some(n - 60));
        assert!(t.items.iter().any(|i| i.key == format!("vwrld_a@{}", n - H)));
        assert_eq!(state.visits.as_ref().unwrap().worlds["wrld_a"].visits.len(), 2, "does not alter the on-disk list");
        state.open_shared("wrld_a".into(), "223".into(), "Shore".into(), n, None);
        let t = state.timeline(false, n + 2 * H).unwrap();
        assert_eq!(t.visits.len(), 2);
        assert_eq!(t.visits[0].instance.as_deref(), Some("223"));
    }

    /// A video sits in the stay it played in: the stay of its world begun last before it and not over yet. One played in
    /// a world after another was joined stands on its own; one with no world goes with the stay of the moment.
    #[test]
    fn a_video_sits_under_the_stay_it_played_in() {
        let n = noon();
        let visits = visits_of(&[("wrld_alpha", n - 5 * H), ("wrld_beta", n - 3 * H), ("wrld_gamma", n - H)], &[n - 6 * H]);
        let videos = [
            played("https://youtu.be/v1", n - 4 * H, Some("wrld_alpha"), "v1"),
            played("https://youtu.be/v2", n - 3 * H + 600, Some("wrld_alpha"), "v2"),
            played("https://youtu.be/v3", n - 2 * H, None, "v3"),
            played("https://youtu.be/v4", n - 30 * 60, Some("wrld_gamma"), "v4"),
        ];
        let t = timeline(&visits, &videos, true, Filter::All, "", n);
        assert_eq!(shown(&t), ["day Today", r#"visit gamma ["v4"]"#, "video v2", r#"visit beta ["v3"]"#, r#"visit alpha ["v1"]"#]);
        let (alpha, gamma) = (&t.visits[0], &t.visits[2]);
        assert_eq!(alpha.end, Some(n - 3 * H), "a stay ends when the next world is joined");
        assert_eq!(alpha.instance.as_deref(), Some(format!("{}~region(eu)", (n - 5 * H) % 100_000).as_str()));
        assert!(gamma.here && gamma.end.is_none(), "VRChat runs: the latest stay goes on");
        assert!(when_line(gamma, n).starts_with("Since "), "{}", when_line(gamma, n));
        assert!(when_line(alpha, n).ends_with("2 h 0 min"), "{}", when_line(alpha, n));
        // VRChat closed: nobody is there any more.
        let t = timeline(&visits, &videos, false, Filter::All, "", n);
        assert!(!t.visits[2].here);
        // Each item is where the one before it ends.
        let mut y = 0.0;
        for i in &t.items {
            assert_eq!(i.top, y);
            y += i.height;
        }
        assert_eq!(t.height, y);
        assert_eq!((t.worlds, t.pictures), (3, 0));
    }

    /// A stay's end is the next join only within the same VRChat run and within twelve hours: VRChat closed in between
    /// (a run began since) or left open overnight, the end is not known and the stay holds what came within three hours.
    #[test]
    fn a_stay_ends_at_the_next_join_of_the_same_run_only() {
        let n = noon();
        let visits = visits_of(&[("wrld_alpha", n - 30 * H), ("wrld_beta", n - 6 * H), ("wrld_gamma", n - 2 * H)], &[n - 31 * H, n - 3 * H]);
        let videos = [played("https://youtu.be/late", n - 2 * H - 600, Some("wrld_beta"), "late"), played("https://youtu.be/in", n - 5 * H, Some("wrld_beta"), "in")];
        let t = timeline(&visits, &videos, false, Filter::All, "", n);
        let ends: Vec<Option<u64>> = t.visits.iter().map(|v| v.end).collect();
        assert_eq!(ends, [None, None, None], "24 h apart, then VRChat started again, then the last");
        // Beta's end is not known: what played within three hours of its join is its own, what came later is not.
        assert_eq!(shown(&t)[1..], [r#"visit gamma []"#.to_string(), "video late".into(), r#"visit beta ["in"]"#.into(), "day Yesterday".into(), "visit alpha []".into()]);
        assert_eq!(when_line(&t.visits[1], n), crate::words::local_clock(n - 6 * H), "only when it began");
    }

    /// A world whose joins VRChat's logs no longer have, known by its pictures, still shows (Visited worlds listed it): at
    /// its latest picture, with all of them, its videos never put in it.
    #[test]
    fn a_world_known_by_its_pictures_alone_still_shows() {
        let n = noon();
        let visits = visits_of(&[("wrld_alpha", n - H)], &[n - 2 * H]);
        let shot = |at: u64| visited::Shot { path: PathBuf::from(format!("C:/p/{at}.png")), size: 1, info: visited::ShotInfo { taken: at, ..Default::default() }, sha256: None, clean_sha256: None };
        let old = VisitedWorld { id: "wrld_old".into(), name: "Old Haunt".into(), last: n - 3 * H, visits: 0, shots: vec![shot(n - 3 * H), shot(n - 9 * D)], layers: Default::default(), sessions: Vec::new() };
        let worlds = [Arc::new(old)];
        let videos = [played("https://youtu.be/x", n - 3 * H + 60, None, "x")];
        let t = build(&Sources { visits: &visits, worlds: &worlds, videos: &videos, running: false }, Filter::All, "", n);
        assert_eq!(shown(&t), ["day Today", "visit alpha []", "video x", "visit Old Haunt []"]);
        let old = t.visits.iter().find(|v| v.seen).unwrap();
        assert_eq!((old.shots.len(), old.world, old.instance.as_deref()), (2, Some(0), None));
        assert_eq!((t.worlds, t.pictures), (2, 2));
    }

    /// Worlds shows the stays alone, Videos the videos alone; a search shows the stays it names with all their videos, and
    /// of the others only the videos it finds, in their stay.
    #[test]
    fn the_filters_and_the_search_choose_what_shows() {
        let n = noon();
        let visits = visits_of(&[("wrld_alpha", n - 5 * H), ("wrld_beta", n - 3 * H)], &[n - 6 * H]);
        let videos = [
            played("https://youtu.be/a1", n - 4 * H, Some("wrld_alpha"), "Lo-fi beats"),
            played("https://youtu.be/a2", n - 4 * H + 60, Some("wrld_alpha"), "Jazz cafe"),
            played("https://youtu.be/b1", n - 2 * H, Some("wrld_beta"), "Rain sounds"),
        ];
        let t = timeline(&visits, &videos, false, Filter::Worlds, "", n);
        assert_eq!(shown(&t), ["day Today", "visit beta []", "visit alpha []"]);
        let t = timeline(&visits, &videos, false, Filter::Videos, "", n);
        assert_eq!(shown(&t), ["day Today", "video Rain sounds", "video Jazz cafe", "video Lo-fi beats"]);
        assert_eq!(t.items[0].kind, Kind::Day { name: "Today".into(), sub: "3 videos".into() });
        let t = timeline(&visits, &videos, false, Filter::All, "lo-fi", n);
        assert_eq!(shown(&t), ["day Today", r#"visit alpha ["Lo-fi beats"]"#]);
        assert_eq!(t.items[0].kind, Kind::Day { name: "Today".into(), sub: "1 world · 1 video".into() });
        let t = timeline(&visits, &videos, false, Filter::All, "beta", n);
        assert_eq!(shown(&t), ["day Today", r#"visit beta ["Rain sounds"]"#]);
        let t = timeline(&visits, &videos, false, Filter::Videos, "beta", n);
        assert_eq!(shown(&t), ["day Today", "video Rain sounds"], "a video is found by its world's name");
        assert!(timeline(&visits, &videos, false, Filter::All, "zeppelin", n).items.is_empty());
        // A link with no title, channel or world (a stream, a site no title was found for) shows when nothing is searched.
        let bare = [played("https://stream.vrcdn.live/live/x.live.ts", n - H, None, "")].map(|mut p| {
            p.title = None;
            p.world = None;
            p
        });
        let t = timeline(&visits_of(&[], &[]), &bare, false, Filter::Videos, "", n);
        assert_eq!(t.items.len(), 2, "its day and itself");
    }

    /// The days: Today, Yesterday, then the weekdays, then dates (with their year a year back), the newest first.
    #[test]
    fn the_timeline_is_by_day_the_newest_first() {
        let n = noon();
        let visits = visits_of(&[("wrld_alpha", n - 400 * D), ("wrld_beta", n - 3 * D), ("wrld_gamma", n - D), ("wrld_delta", n - H)], &[]);
        let t = timeline(&visits, &[], false, Filter::All, "", n);
        let days: Vec<&str> = t.items.iter().filter_map(|i| if let Kind::Day { name, .. } = &i.kind { Some(name.as_str()) } else { None }).collect();
        assert_eq!(days.len(), 4, "{days:?}");
        assert_eq!(days[..2], ["Today", "Yesterday"]);
        let year = time::OffsetDateTime::from_unix_timestamp((n - 400 * D) as i64).unwrap().year().to_string();
        assert!(days[3].contains(&year), "{days:?}");
        assert_eq!(t.items[0].height, DAY_FIRST_H);
        let keys: std::collections::HashSet<&str> = t.items.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(keys.len(), t.items.len(), "every item has its own key");
    }

    /// Years of history: up to every world VRChat's file keeps (5000 of them), ten stays each over three years, and as many
    /// videos. The timeline is made once for them (then again only when they change or the search does), and a frame draws
    /// only what shows: what a frame costs does not grow with the history. Making it costs what the history has, not its
    /// square: counted in the processor's cycles of this thread, which a loaded computer does not change.
    #[test]
    fn years_of_history_are_laid_out_at_once() {
        // SAFETY: it takes nothing and always succeeds.
        #[cfg(windows)]
        let me = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        #[cfg(windows)]
        let spent = || crate::overlay::stand_in_bench::thread_cycles(std::iter::once(me)).values().sum::<u64>();
        // (no cycles there: the time this thread itself worked)
        #[cfg(not(windows))]
        let spent = || {
            let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            // SAFETY: a timespec of ours for the clock to fill.
            assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) }, 0);
            t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
        };
        let n = noon();
        let cost = |worlds: u64| {
            let mut visits = visited::History::default();
            for w in 0..worlds {
                let id = format!("wrld_{w:05}");
                for k in 0..10u64 {
                    visits.record(&id, n - (w * 7919 + k * 104_729) % (3 * 365 * D));
                }
                visits.worlds.get_mut(&id).unwrap().name = Some(format!("World number {w}"));
            }
            visits.runs = (0..20).map(|r| Run { log: format!("output_log_{r}.txt"), started: n - (20 - r) * 3 * H, joins: Vec::new() }).collect();
            let videos: Vec<Played> = (0..worlds).map(|i| played(&format!("https://youtu.be/v{i}"), n - (i * 15_485_863) % (3 * 365 * D), Some(&format!("wrld_{i:05}")), &format!("Video {i}"))).collect();
            let from = spent();
            let t = timeline(&visits, &videos, true, Filter::All, "", n);
            let found = timeline(&visits, &videos, true, Filter::All, "number 42", n);
            let cycles = spent() - from;
            assert_eq!(t.visits.len() as u64, worlds * 10);
            assert!(!found.items.is_empty());
            cycles
        };
        let (few, many) = (cost(100), cost(1000));
        assert!(few > 0 && many <= few * 30, "ten times the history: {many} for {few}");
    }

    /// What the page asked of N4N0 (copies).
    #[derive(Default)]
    struct Recorder {
        n4n0: Mutex<Vec<N4n0Command>>,
    }

    impl Backend for Recorder {
        fn n4n0(&self, command: N4n0Command) {
            self.n4n0.lock().unwrap().push(command);
        }
        fn patch_settings(&self, _patch: serde_json::Value) {}
        fn view(&self) -> Arc<Snapshot> {
            Arc::new(Snapshot::new(Settings::default()))
        }
        fn take_notices(&self) -> Vec<crate::controller::Notice> {
            Vec::new()
        }
        fn library_version(&self) -> u64 {
            0
        }
        fn attach(&self, _ctx: &egui::Context) {}
        fn start_capture(&self) {}
        fn stop_capture(&self) {}
        fn pause_capture(&self, _paused: bool) {}
        fn start_test_capture(&self) {}
        fn import_raw_capture(&self, _dir: PathBuf) {}
        fn trash_session(&self, _dir: PathBuf) {}
        fn clean_up(&self, _trim: Vec<PathBuf>, _delete: Vec<PathBuf>) {}
        fn reconstruct(&self, _dir: PathBuf) {}
        fn stop_reconstruction(&self) {}
        fn unqueue_reconstruction(&self, _dir: PathBuf) {}
        fn send_to_mixer(&self, _dir: PathBuf, _title: String) {}
        fn sign_in(&self) {}
        fn reopen_sign_in(&self) {}
        fn cancel_sign_in(&self) {}
        fn sign_out(&self) {}
        fn request_worker_log(&self) {}
        fn worker_log(&self) -> Option<Vec<String>> {
            None
        }
        fn upload_pictures(&self, _world_id: String, _world_name: String, _paths: Vec<PathBuf>) {}
        fn upload_preview(&self, _world_id: String, _world_name: String, _session: PathBuf) {}
        fn request_maps(&self) {}
        fn maps(&self) -> Option<crate::state::MapsMine> {
            None
        }
        fn frames(&self, _chunk: crate::state::FrameChunk) {}
        fn headset(&self, _in_use: bool) {}
        fn walk_boost(&self, _strength: f32) {}
        fn osc_reconnect(&self) {}
        fn updates(&self, _action: crate::ipc::UpdateAction) {}
        fn quit(&self) {}
    }

    /// The page in a 1048 × 780 window, frame by frame, over made-up visits and videos (the bookmarks saved in a file of
    /// the test's, nothing read from this computer).
    struct Harness {
        ctx: egui::Context,
        recorder: Arc<Recorder>,
        ctl: Ctl,
        snap: Snapshot,
        toasts: toast::Toasts,
        state: State,
        time: f64,
        go: Option<Go>,
    }

    impl Harness {
        fn new(visits: visited::History, videos: History, file: PathBuf) -> Self {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            widgets::watch_controls();
            let recorder = Arc::new(Recorder::default());
            let ctl: Ctl = recorder.clone();
            let mut state = State::default();
            state.videos.stand_in(videos, Bookmarks::default(), None, false, Vec::new());
            state.videos.save_bookmarks_to(file);
            state.stand_in(visits, Vec::new(), Vec::new(), Filter::All, "", false);
            let mut snap = Snapshot::new(Settings::default());
            snap.vrchat.log_found = true;
            Self { ctx, recorder, ctl, snap, toasts: toast::Toasts::default(), state, time: 0.0, go: None }
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.frame_said(events);
        }

        /// A frame with nothing done; how soon it asked for the next, and the texts it painted, in small letters.
        fn frame_lower(&mut self) -> (Duration, String) {
            let (asked, said) = self.frame_said(Vec::new());
            (asked, said.to_lowercase())
        }

        fn frame_said(&mut self, events: Vec<Event>) -> (Duration, String) {
            self.time += 1.0 / 60.0;
            let input = RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1048.0, 780.0))), time: Some(self.time), events, ..Default::default() };
            let (ctl, snap, toasts, state, go) = (&self.ctl, &self.snap, &mut self.toasts, &mut self.state, &mut self.go);
            let mut output = self.ctx.run_ui(input, |ui| {
                let mut cx = Cx { ctl, snap, toasts: &mut *toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 40.0, go: None };
                show(ui, &mut cx, state);
                if cx.go.is_some() {
                    *go = cx.go.take();
                }
            });
            output.textures_delta.clear();
            (crate::pages::rest::asked(&output), crate::pages::rest::texts(&output))
        }

        fn settle(&mut self) {
            for _ in 0..90 {
                self.frame(Vec::new());
            }
        }

        fn click(&mut self, at: egui::Pos2) {
            let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(at), button(true)]);
            self.frame(vec![button(false)]);
        }

        fn wheel(&mut self, at: egui::Pos2, dy: f32) {
            let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel };
            self.frame(vec![Event::PointerMoved(at), wheel]);
            self.settle();
        }

        fn control(&self, label: &str) -> Rect {
            widgets::control(&self.ctx, label).unwrap_or_else(|| panic!("{label} is not drawn")).0
        }

        /// Where the item at the top of the view is now, from the top of the view: its key and that.
        fn top_item(&self) -> (String, f32) {
            let (key, ..) = self.state.anchor.clone().expect("an item at the top");
            let t = &self.state.timeline.as_ref().expect("a timeline").1;
            let item = t.items.iter().find(|i| i.key == key).unwrap();
            (key, item.top - self.state.offset)
        }
    }

    /// The old Video history's row actions, now on the timeline's videos: Copy link, a bookmark in a new list, taken out
    /// again; the picker closes with Escape.
    #[test]
    fn a_video_is_bookmarked_in_a_new_list_copied_and_taken_out() {
        let dir = std::env::temp_dir().join(format!("orbiters-history-page-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("video-bookmarks.json");
        let _ = std::fs::remove_file(&file);
        let mut videos = History::default();
        videos.record("https://www.youtube.com/watch?v=36YnV9STBqc", now_secs() - 60, None, Some("Movie Night"));
        let mut h = Harness::new(visited::History::default(), videos, file.clone());
        h.settle();
        h.click(h.control("Copy link").center());
        assert_eq!(h.recorder.n4n0.lock().unwrap().as_slice(), &[N4n0Command::CopyText { text: "https://www.youtube.com/watch?v=36YnV9STBqc".into() }]);
        h.click(h.control("Bookmark in a list").center());
        h.settle();
        h.click(h.control("Add").center());
        let saved = Bookmarks::read(&file).0;
        assert_eq!(saved.lists.iter().map(|l| (l.name.as_str(), l.videos.len())).collect::<Vec<_>>(), vec![("Favourites", 1)]);
        h.settle();
        assert!(widgets::control(&h.ctx, "In your lists: change them").is_some(), "the row's bookmark says so");
        let add = h.control("Add");
        let (right, bottom) = (add.right() + 16.0, add.top() + 44.0);
        let top = bottom - (64.0 + 40.0 + 9.0 + 52.0);
        h.click(egui::pos2(right - 150.0, top + 82.0));
        assert!(Bookmarks::read(&file).0.lists[0].videos.is_empty(), "taken out");
        h.frame(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        h.frame(Vec::new());
        assert_eq!(h.state.videos.picker_closing(), Some(true));
        h.settle();
        assert_eq!(h.state.videos.picker_closing(), None);
        std::fs::remove_dir_all(dir).ok();
    }

    /// Only the clock changes here: the stay under way says how long it lasts at each new minute, and at midnight
    /// Today becomes Yesterday, each drawn when it is due, not later and not every frame.
    #[test]
    fn what_the_clock_alone_changes_asks_for_its_frame() {
        let dir = std::env::temp_dir().join(format!("orbiters-history-clock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Half a minute before the local midnight, a world joined fifty seconds ago, VRChat running.
        let (_, to_midnight) = super::super::local_day(now_secs());
        let now = now_secs() + to_midnight - 30;
        let mut h = Harness::new(visits_of(&[("wrld_alpha", now - 50)], &[now - 120]), History::default(), dir.join("video-bookmarks.json"));
        h.snap.vrchat.running = true;
        h.state.videos.clock = Some(now);
        h.settle();
        let (asked, said) = h.frame_lower();
        assert!(said.contains("today") && said.contains("since") && said.contains("1 min"), "{said}");
        // In thirty seconds it is another day (the stay's two minutes come ten seconds after).
        assert!(asked > Duration::from_secs(29) && asked < Duration::from_secs(31), "midnight's frame: {asked:?}");
        h.state.videos.clock = Some(now + 30);
        h.settle();
        let (asked, said) = h.frame_lower();
        assert!(said.contains("yesterday") && !said.contains("today"), "{said}");
        assert!(asked > Duration::from_secs(9) && asked < Duration::from_secs(11), "the stay's next minute: {asked:?}");
        h.state.videos.clock = Some(now + 40);
        let (_, said) = h.frame_lower();
        assert!(said.contains("2 min"), "{said}");
        std::fs::remove_dir_all(dir).ok();
    }

    /// Read lower down, the item at the top of the view stays where it is when a new stay comes in above it; at the very
    /// top, the new one shows.
    #[test]
    fn the_item_in_view_stays_put_as_new_ones_arrive() {
        let dir = std::env::temp_dir().join(format!("orbiters-history-anchor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = now_secs();
        let joins: Vec<(String, u64)> = (1..40u64).map(|k| (format!("wrld_w{k}"), now - k * 5 * H)).collect();
        let refs = |extra: Option<(&str, u64)>| {
            let mut j: Vec<(&str, u64)> = joins.iter().map(|(w, at)| (w.as_str(), *at)).collect();
            j.extend(extra);
            visits_of(&j, &[now - 300 * H])
        };
        let mut h = Harness::new(refs(None), History::default(), dir.join("video-bookmarks.json"));
        h.settle();
        assert_eq!(h.state.offset, 0.0);
        h.wheel(egui::pos2(500.0, 500.0), -900.0);
        let (key, y) = h.top_item();
        assert!(h.state.offset > 300.0, "scrolled: {}", h.state.offset);
        // A world joined now: the timeline grows above, the view follows the item it showed.
        h.state.stand_in(refs(Some(("wrld_new", now - 60))), Vec::new(), Vec::new(), Filter::All, "", false);
        h.settle();
        assert_eq!(h.top_item().0, key);
        assert!((h.top_item().1 - y).abs() < 1.0, "{y} then {}", h.top_item().1);
        // Back at the top, the next one shows at once.
        h.wheel(egui::pos2(500.0, 500.0), 100_000.0);
        assert_eq!(h.state.offset, 0.0);
        h.state.stand_in(refs(Some(("wrld_newer", now - 30))), Vec::new(), Vec::new(), Filter::All, "", false);
        h.settle();
        assert_eq!(h.state.offset, 0.0);
        let said = h.frame_lower().1;
        assert!(said.contains("newer"), "{said}");
        std::fs::remove_dir_all(dir).ok();
    }

    /// Left for another page, the timeline is given back; the first frame back shows the same item at the same height.
    #[test]
    fn the_timeline_given_back_while_away_is_there_in_the_first_frame_back() {
        let dir = std::env::temp_dir().join(format!("orbiters-history-back-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = now_secs();
        let joins: Vec<(String, u64)> = (1..40u64).map(|k| (format!("wrld_w{k}"), now - k * 5 * H)).collect();
        let joins: Vec<(&str, u64)> = joins.iter().map(|(w, at)| (w.as_str(), *at)).collect();
        let mut h = Harness::new(visits_of(&joins, &[now - 300 * H]), History::default(), dir.join("video-bookmarks.json"));
        h.settle();
        h.wheel(egui::pos2(500.0, 500.0), -900.0);
        let (was, said) = (h.top_item(), h.frame_lower().1);
        assert!(h.state.has_unseen_cache() && h.state.let_go_of_unseen_cache());
        assert!(h.state.timeline.is_none() && !h.state.has_unseen_cache(), "nothing left to give back");
        assert_eq!(h.frame_lower().1, said, "the first frame back is the page as it was");
        assert_eq!(h.top_item().0, was.0);
        assert!((h.top_item().1 - was.1).abs() < 1.0, "{} then {}", was.1, h.top_item().1);
        std::fs::remove_dir_all(dir).ok();
    }

    /// Select for launch on a stay chooses its instance in Home's Where, or a new one of the world when it is not known.
    #[test]
    fn select_for_launch_chooses_the_stay_in_home() {
        let dir = std::env::temp_dir().join(format!("orbiters-history-select-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = now_secs();
        let mut h = Harness::new(visits_of(&[("wrld_4cf1a2b3-1111-4c2d-8e3f-5a6b7c8d9e01", now - H)], &[now - 2 * H]), History::default(), dir.join("video-bookmarks.json"));
        h.settle();
        h.click(h.control("Select for launch").center());
        let instance = format!("{}~region(eu)", (now - H) % 100_000);
        assert_eq!(h.go, Some(Go::Visit { world_id: "wrld_4cf1a2b3-1111-4c2d-8e3f-5a6b7c8d9e01".into(), instance, name: "4cf1a2b3-1111-4c2d-8e3f-5a6b7c8d9e01".into(), new: false }));
        std::fs::remove_dir_all(dir).ok();
    }
}
