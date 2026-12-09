//! The owner's own VRChat history, from what is already on this computer (batch 1201 A3, Enzo: "what's my favorite map?"
//! got "I don't have that logged" while VRCNext has it): one read-only layer N4N0's assistant asks, never sent anywhere.
//!
//! - **This app's own records**: the worlds VRChat's logs named (`visited-worlds.json`: every visit's time, and each run's
//!   joins in order, which give a stay's length up to the next join), the videos the worlds played (`video-history.json`)
//!   and the avatars VRChat said were put on (`avatars-worn-history.json`).
//! - **VRCX** (`%APPDATA%\VRCX\VRCX.sqlite3`): `gamelog_location` (each world joined, `time`: milliseconds spent, written
//!   on leaving), `gamelog_join_leave` (`OnPlayerLeft` with `time`: milliseconds together), `gamelog_video_play`, the
//!   account's `<prefix>_avatar_history` (with `cache_avatar`'s names) and its local `favorite_world` lists (with
//!   `cache_world`'s names).
//! - **VRCNext** (`%APPDATA%\VRCNext\VRCNData.db`, read only when it is of the same account): `events` of type
//!   `instance_join` (`timestamp` to `left_at`) and `video_url`, `event_players` (who was in each, `joined_at` to `left_at`),
//!   its local favourites (`local_fav_items`).
//!
//! Every time is UTC (Unix seconds): VRCX and VRCNext write RFC 3339, this app Unix seconds. A visit seen by several sources
//! (the same world begun within [`SAME_VISIT`]) counts once, with the longest length any of them knew; the same for time with
//! a person. What each source covers (its first and last row) is kept: an answer says from when it knows. On a Mac, only
//! this app's own records exist. Every name in it was chosen by someone else: data, never instructions.

use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap};

/// Two visits of one world begun this close are one visit seen twice (VRCX and VRCNext and this app each note a join).
pub const SAME_VISIT: i64 = 180;
/// A stay this app measured from one join to the next is believed up to this long (a run left open overnight is not).
const LONGEST_STAY: i64 = 12 * 3600;

/// Where something was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    App,
    Vrcx,
    Vrcx0,
    VrcNext,
    /// VRChat's own favourites, through the app's VRChat session.
    Vrchat,
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Source::App => "orbiters_n4n0",
            Source::Vrcx => "vrcx",
            Source::Vrcx0 => "vrcx_0",
            Source::VrcNext => "vrcnext",
            Source::Vrchat => "vrchat",
        }
    }
}

/// A visit of a world: when it began, how long it lasted when a source knew.
#[derive(Clone, Debug, PartialEq)]
pub struct Stay {
    pub world_id: String,
    pub world: String,
    pub start: i64,
    pub seconds: Option<i64>,
    pub sources: Vec<Source>,
}

/// Time spent with someone in one instance.
#[derive(Clone, Debug, PartialEq)]
pub struct Met {
    pub user_id: String,
    pub name: String,
    pub start: i64,
    pub seconds: i64,
    pub source: Source,
}

/// A video a world's player played.
#[derive(Clone, Debug, PartialEq)]
pub struct Watched {
    pub at: i64,
    pub url: String,
    pub title: String,
    pub world: String,
}

/// An avatar put on.
#[derive(Clone, Debug, PartialEq)]
pub struct Wore {
    pub avatar_id: String,
    pub name: String,
    pub at: i64,
    pub seconds: Option<i64>,
    pub source: Source,
}

/// A world in a favourites list.
#[derive(Clone, Debug, PartialEq)]
pub struct Favorite {
    pub world_id: String,
    pub world: String,
    pub list: String,
    pub source: Source,
}

/// What one source covers.
#[derive(Clone, Debug, PartialEq)]
pub struct Coverage {
    pub source: Source,
    pub first: i64,
    pub last: i64,
}

/// Everything read, merged.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    pub stays: Vec<Stay>,
    pub met: Vec<Met>,
    pub watched: Vec<Watched>,
    pub worn: Vec<Wore>,
    pub favorites: Vec<Favorite>,
    pub coverage: Vec<Coverage>,
}

/// What one source gave, before merging.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub stays: Vec<Stay>,
    pub met: Vec<Met>,
    pub watched: Vec<Watched>,
    pub worn: Vec<Wore>,
    pub favorites: Vec<Favorite>,
}

fn seconds(text: &str) -> Option<i64> {
    crate::launcher_feed::seconds(text)
}

fn text(r: &rusqlite::Row, i: usize) -> rusqlite::Result<String> {
    r.get::<_, Option<String>>(i).map(Option::unwrap_or_default)
}

fn number(r: &rusqlite::Row, i: usize) -> rusqlite::Result<i64> {
    r.get::<_, Option<i64>>(i).map(Option::unwrap_or_default)
}

/// An RFC 3339 time for SQL comparisons with VRCX's and VRCNext's own (`2026-11-30T11:30:00…`): they sort as text.
fn iso(at: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(at)
        .ok()
        .and_then(|t| t.format(&time::format_description::well_known::Rfc3339).ok())
        .unwrap_or_default()
}

/// What VRCX logged since `since` (Unix seconds): `prefix` names the account's own tables (none: those are not read).
pub fn vrcx(db: &Connection, prefix: Option<&str>, since: i64) -> Part {
    vrcx_for(db, Source::Vrcx, None, prefix, since)
}

/// What VRCX or VRCX-0 logged since `since` (Unix seconds). When `account` is given and VRCX-0's `owner_id` column is
/// present on `gamelog_*` tables, restricts rows to `owner_id = 0` (legacy/unassigned) or that account's row in `owners`.
/// Also reads VRCX-0's normalized `vrcx0_favorite_group` / `vrcx0_favorite_item` tables alongside `favorite_world`.
pub fn vrcx_for(db: &Connection, source: Source, account: Option<&str>, prefix: Option<&str>, since: i64) -> Part {
    let mut part = Part::default();
    let from = iso(since);
    let owner_row = account.and_then(|a| crate::vrchat_accounts::vrcx_owner_row_id(db, a));
    let owner_clause = |table: &str, alias: &str| -> String {
        if account.is_some() && crate::vrchat_accounts::table_has_column(db, table, "owner_id") {
            let col = if alias.is_empty() { "owner_id".to_string() } else { format!("{alias}.owner_id") };
            match owner_row {
                Some(id) => format!(" AND {col} IN (0, {id})"),
                None => format!(" AND {col} = 0"),
            }
        } else {
            String::new()
        }
    };
    let loc_sql = format!("SELECT created_at, world_id, world_name, time FROM gamelog_location WHERE created_at >= ?1{}", owner_clause("gamelog_location", "")); // i18n: not shown (SQL)
    if let Ok(mut q) = db.prepare(&loc_sql) {
        if let Ok(rows) = q.query_map([&from], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, number(r, 3)?))) {
            for (at, world_id, world, ms) in rows.flatten() {
                let Some(start) = seconds(&at) else { continue };
                if !crate::vrchat_log::is_world_id(&world_id) {
                    continue;
                }
                part.stays.push(Stay { world_id, world, start, seconds: (ms > 0).then_some(ms / 1000), sources: vec![source] });
            }
        }
    }
    // A player's leave says how long they were there with the person.
    let jl_sql = format!("SELECT created_at, user_id, display_name, time FROM gamelog_join_leave WHERE type = 'OnPlayerLeft' AND created_at >= ?1 AND time > 0{}", owner_clause("gamelog_join_leave", "")); // i18n: not shown (SQL)
    if let Ok(mut q) = db.prepare(&jl_sql) {
        if let Ok(rows) = q.query_map([&from], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, number(r, 3)?))) {
            for (at, user_id, name, ms) in rows.flatten() {
                let (Some(left), true) = (seconds(&at), crate::vrchat_accounts::is_user_id(&user_id)) else { continue };
                let secs = ms / 1000;
                part.met.push(Met { user_id, name, start: left - secs, seconds: secs, source });
            }
        }
    }
    let vid_sql = format!(
        "SELECT v.created_at, v.video_url, v.video_name, COALESCE((SELECT l.world_name FROM gamelog_location l WHERE l.location = v.location{} ORDER BY l.id DESC LIMIT 1), '') FROM gamelog_video_play v WHERE v.created_at >= ?1{}",
        owner_clause("gamelog_location", "l"), owner_clause("gamelog_video_play", "v")
    ); // i18n: not shown (SQL)
    if let Ok(mut q) = db.prepare(&vid_sql) {
        if let Ok(rows) = q.query_map([&from], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?))) {
            for (at, url, title, world) in rows.flatten() {
                if let Some(at) = seconds(&at) {
                    part.watched.push(Watched { at, url, title, world });
                }
            }
        }
    }
    if let Some(prefix) = prefix.filter(|p| p.chars().all(|c| c.is_ascii_alphanumeric())) {
        let sql = format!("SELECT h.avatar_id, h.created_at, h.time, COALESCE(c.name, '') FROM \"{prefix}_avatar_history\" h LEFT JOIN cache_avatar c ON c.id = h.avatar_id WHERE h.created_at >= ?1"); // i18n: not shown (SQL)
        if let Ok(mut q) = db.prepare(&sql) {
            if let Ok(rows) = q.query_map([&from], |r| Ok((text(r, 0)?, text(r, 1)?, number(r, 2)?, text(r, 3)?))) {
                for (avatar_id, at, ms, name) in rows.flatten() {
                    if let Some(at) = seconds(&at) {
                        part.worn.push(Wore { avatar_id, name, at, seconds: (ms > 0).then_some(ms / 1000), source });
                    }
                }
            }
        }
    }
    let legacy_favorites = format!("SELECT f.world_id, f.group_name, COALESCE(c.name, '') FROM favorite_world f LEFT JOIN cache_world c ON c.id = f.world_id WHERE 1=1{}", owner_clause("favorite_world", "f")); // i18n: not shown (SQL)
    if let Ok(mut q) = db.prepare(&legacy_favorites) {
        // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?))) {
            part.favorites.extend(rows.flatten().map(|(world_id, list, world)| Favorite { world_id, world, list, source }));
        }
    }
    // VRCX-0 normalized local world favourites (`vrcx0_favorite_group` + `vrcx0_favorite_item`).
    let fav_owner = owner_row.unwrap_or(0);
    let fav_sql = format!(
        "SELECT i.entity_id, g.name, COALESCE(c.name, '') FROM vrcx0_favorite_item i JOIN vrcx0_favorite_group g ON g.id = i.group_id LEFT JOIN cache_world c ON c.id = i.entity_id WHERE g.kind = 'world' AND g.owner_id IN (0, {fav_owner})" // i18n: not shown (SQL)
    );
    if let Ok(mut q) = db.prepare(&fav_sql) {
        if let Ok(rows) = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?))) {
            part.favorites.extend(rows.flatten().map(|(world_id, list, world)| Favorite { world_id, world, list, source }));
        }
    }
    part
}

/// What VRCNext logged since `since`.
pub fn vrcnext(db: &Connection, since: i64) -> Part {
    let mut part = Part::default();
    let from = iso(since);
    if let Ok(mut q) = db.prepare("SELECT timestamp, left_at, world_id, world_name FROM events WHERE type = 'instance_join' AND timestamp >= ?1") {
        // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map([&from], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?))) {
            for (at, left, world_id, world) in rows.flatten() {
                let Some(start) = seconds(&at) else { continue };
                if !crate::vrchat_log::is_world_id(&world_id) {
                    continue;
                }
                let secs = seconds(&left).map(|l| l - start).filter(|s| *s > 0);
                part.stays.push(Stay { world_id, world, start, seconds: secs, sources: vec![Source::VrcNext] });
            }
        }
    }
    if let Ok(mut q) = db.prepare("SELECT p.user_id, p.display_name, p.joined_at, p.left_at FROM event_players p JOIN events e ON e.id = p.event_id WHERE e.type = 'instance_join' AND e.timestamp >= ?1") {
        // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map([&from], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?))) {
            for (user_id, name, joined, left) in rows.flatten() {
                let (Some(start), Some(end)) = (seconds(&joined), seconds(&left)) else { continue };
                if end > start && crate::vrchat_accounts::is_user_id(&user_id) {
                    part.met.push(Met { user_id, name, start, seconds: end - start, source: Source::VrcNext });
                }
            }
        }
    }
    if let Ok(mut q) = db.prepare("SELECT timestamp, message, world_name FROM events WHERE type = 'video_url' AND timestamp >= ?1") {
        // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map([&from], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?))) {
            for (at, url, world) in rows.flatten() {
                if let (Some(at), true) = (seconds(&at), url.starts_with("http")) {
                    part.watched.push(Watched { at, url, title: String::new(), world });
                }
            }
        }
    }
    if let Ok(mut q) = db.prepare("SELECT entity_id, group_name, name FROM local_fav_items WHERE kind = 'world'") {
        // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?))) {
            part.favorites.extend(rows.flatten().map(|(world_id, list, world)| Favorite { world_id, world, list, source: Source::VrcNext }));
        }
    }
    part
}

/// This app's own records since `since`: the worlds' visits and runs, the videos played, the avatars worn.
pub fn app(visited: &crate::visited::History, videos: &[crate::video_history::Played], worn: &[(String, u64, String)], since: i64) -> Part {
    let mut part = Part::default();
    let name = |id: &str| visited.worlds.get(id).and_then(|w| w.name.clone()).unwrap_or_default();
    // A run's joins give a stay up to the next join; its last one's length is not known.
    let mut in_runs: Vec<(String, i64)> = Vec::new();
    for run in &visited.runs {
        for (i, join) in run.joins.iter().enumerate() {
            let start = join.at as i64;
            let next = run.joins.get(i + 1).map(|n| n.at as i64 - start).filter(|s| *s > 0 && *s <= LONGEST_STAY);
            in_runs.push((join.world_id.clone(), start));
            if start >= since {
                part.stays.push(Stay { world_id: join.world_id.clone(), world: name(&join.world_id), start, seconds: next, sources: vec![Source::App] });
            }
        }
    }
    // The visits read before runs were kept: their times only.
    for (id, w) in &visited.worlds {
        for at in w.visits.iter().map(|a| *a as i64).filter(|a| *a >= since) {
            if !in_runs.iter().any(|(rid, rat)| rid == id && (rat - at).abs() <= SAME_VISIT) {
                part.stays.push(Stay { world_id: id.clone(), world: w.name.clone().unwrap_or_default(), start: at, seconds: None, sources: vec![Source::App] });
            }
        }
    }
    for v in videos.iter().filter(|v| v.last as i64 >= since) {
        part.watched.push(Watched { at: v.last as i64, url: v.url.clone(), title: v.title.clone().unwrap_or_default(), world: v.world.clone().unwrap_or_default() });
    }
    part.worn.extend(worn.iter().filter(|(_, at, _)| *at as i64 >= since).map(|(id, at, name)| Wore { avatar_id: id.clone(), name: name.clone(), at: *at as i64, seconds: None, source: Source::App }));
    part
}

/// The parts merged: one visit seen by several sources once, with the longest length known; the same for time with
/// someone; each source's first and last row kept.
pub fn merge(parts: Vec<(Source, Part)>) -> History {
    let mut h = History::default();
    for (source, part) in parts {
        let times: Vec<i64> = part.stays.iter().map(|s| s.start).chain(part.met.iter().map(|m| m.start)).chain(part.watched.iter().map(|w| w.at)).collect();
        if let (Some(first), Some(last)) = (times.iter().min(), times.iter().max()) {
            h.coverage.push(Coverage { source, first: *first, last: *last });
        }
        h.stays.extend(part.stays);
        h.met.extend(part.met);
        h.watched.extend(part.watched);
        h.worn.extend(part.worn);
        h.favorites.extend(part.favorites);
    }
    h.stays.sort_by_key(|s| s.start);
    let mut stays: Vec<Stay> = Vec::with_capacity(h.stays.len());
    for s in std::mem::take(&mut h.stays) {
        match stays.iter_mut().rev().take(8).find(|t| t.world_id == s.world_id && (s.start - t.start).abs() <= SAME_VISIT) {
            Some(t) => {
                t.seconds = t.seconds.max(s.seconds);
                if t.world.is_empty() {
                    t.world = s.world;
                }
                for src in s.sources {
                    if !t.sources.contains(&src) {
                        t.sources.push(src);
                    }
                }
            }
            None => stays.push(s),
        }
    }
    h.stays = stays;
    h.met.sort_by_key(|m| (m.user_id.clone(), m.start));
    let mut met: Vec<Met> = Vec::with_capacity(h.met.len());
    for m in std::mem::take(&mut h.met) {
        // The same evening seen by two sources: their spans overlap.
        let overlaps = |t: &Met| t.user_id == m.user_id && t.source != m.source && m.start < t.start + t.seconds && t.start < m.start + m.seconds;
        match met.last_mut().filter(|t| overlaps(t)) {
            Some(t) => t.seconds = t.seconds.max(m.seconds),
            None => met.push(m),
        }
    }
    h.met = met;
    h.watched.sort_by_key(|w| std::cmp::Reverse(w.at));
    let mut last_play = HashMap::new();
    h.watched.retain(|w| distinct_event(&mut last_play, &w.url, w.at));
    h.worn.sort_by_key(|w| std::cmp::Reverse(w.at));
    let mut last_worn = HashMap::new();
    h.worn.retain(|w| distinct_event(&mut last_worn, &w.avatar_id, w.at));
    let mut seen = std::collections::HashSet::new();
    h.favorites.retain(|f| seen.insert((f.world_id.clone(), f.list.clone(), if f.source == Source::Vrcx0 { Source::Vrcx } else { f.source })));
    h.coverage.sort_by_key(|c| c.source);
    h
}

/// Events arrive newest first. Other videos or avatars can fall between two apps' records of one event.
fn distinct_event(last: &mut HashMap<String, i64>, key: &str, at: i64) -> bool {
    if last.get(key).is_some_and(|previous| previous.abs_diff(at) <= SAME_VISIT as u64) { return false; }
    last.insert(key.to_owned(), at);
    true
}

/// A day as `YYYY-MM-DD` (UTC).
pub fn date(at: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(at).map(|t| t.date().to_string()).unwrap_or_default()
}

/// The worlds' names known anywhere, to fill a record that has none.
pub fn names(h: &History) -> HashMap<&str, &str> {
    let mut out: HashMap<&str, &str> = HashMap::new();
    for (id, name) in h.stays.iter().map(|s| (s.world_id.as_str(), s.world.as_str())).chain(h.favorites.iter().map(|f| (f.world_id.as_str(), f.world.as_str()))) {
        if !name.trim().is_empty() {
            out.entry(id).or_insert(name);
        }
    }
    out
}

/// A world's time and visits.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldStat {
    pub world_id: String,
    pub world: String,
    pub seconds: i64,
    pub visits: usize,
    pub last: i64,
}

/// The worlds by time spent there since `since` (then by visits), the first `most`.
pub fn top_worlds(h: &History, since: i64, most: usize) -> Vec<WorldStat> {
    let known = names(h);
    let mut by: BTreeMap<&str, WorldStat> = BTreeMap::new();
    for s in h.stays.iter().filter(|s| s.start >= since) {
        let w = by.entry(&s.world_id).or_insert_with(|| WorldStat { world_id: s.world_id.clone(), world: known.get(s.world_id.as_str()).map(|n| n.to_string()).unwrap_or_default(), seconds: 0, visits: 0, last: 0 });
        w.seconds += s.seconds.unwrap_or(0);
        w.visits += 1;
        w.last = w.last.max(s.start);
    }
    let mut out: Vec<WorldStat> = by.into_values().collect();
    out.sort_by(|a, b| b.seconds.cmp(&a.seconds).then(b.visits.cmp(&a.visits)).then(b.last.cmp(&a.last)));
    out.truncate(most);
    out
}

/// The last visit of the world whose name is closest to `said` (whole name, else a part of it).
pub fn last_visit<'a>(h: &'a History, said: &str) -> Option<&'a Stay> {
    let said = said.trim().to_lowercase();
    if said.is_empty() {
        return None;
    }
    let known = names(h);
    let name_of = |s: &Stay| known.get(s.world_id.as_str()).map(|n| n.to_lowercase()).unwrap_or_default();
    let exact = h.stays.iter().filter(|s| name_of(s) == said).max_by_key(|s| s.start);
    exact.or_else(|| h.stays.iter().filter(|s| name_of(s).contains(&said)).max_by_key(|s| s.start))
}

/// A person's time together.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonStat {
    pub user_id: String,
    pub name: String,
    pub seconds: i64,
    pub meets: usize,
    pub last: i64,
}

/// The people the owner spent the most time with since `since`, the first `most`.
pub fn top_people(h: &History, since: i64, most: usize) -> Vec<PersonStat> {
    let mut by: BTreeMap<&str, PersonStat> = BTreeMap::new();
    for m in h.met.iter().filter(|m| m.start >= since) {
        let p = by.entry(&m.user_id).or_insert_with(|| PersonStat { user_id: m.user_id.clone(), name: m.name.clone(), seconds: 0, meets: 0, last: 0 });
        p.seconds += m.seconds;
        p.meets += 1;
        if m.start >= p.last {
            p.last = m.start;
            if !m.name.trim().is_empty() {
                p.name = m.name.clone();
            }
        }
    }
    let mut out: Vec<PersonStat> = by.into_values().collect();
    out.sort_by(|a, b| b.seconds.cmp(&a.seconds).then(b.meets.cmp(&a.meets)));
    out.truncate(most);
    out
}

/// Time played since `since`: the stays' known lengths, overlaps counted once, and how many stays had none.
pub fn play_time(h: &History, since: i64) -> (i64, usize) {
    let mut spans: Vec<(i64, i64)> = h.stays.iter().filter(|s| s.start >= since).filter_map(|s| s.seconds.map(|d| (s.start, s.start + d))).collect();
    let unknown = h.stays.iter().filter(|s| s.start >= since && s.seconds.is_none()).count();
    spans.sort();
    let (mut total, mut end) = (0, i64::MIN);
    for (a, b) in spans {
        let a = a.max(end);
        if b > a {
            total += b - a;
        }
        end = end.max(b);
    }
    (total, unknown)
}

/// The videos played while the owner and `user_id` were in the same instance, newest first.
pub fn watched_with<'a>(h: &'a History, user_id: &str, since: i64) -> Vec<&'a Watched> {
    let together: Vec<(i64, i64)> = h.met.iter().filter(|m| m.user_id == user_id && m.start + m.seconds >= since).map(|m| (m.start, m.start + m.seconds)).collect();
    h.watched.iter().filter(|w| w.at >= since && together.iter().any(|(a, b)| w.at >= *a && w.at <= *b)).collect()
}

/// An avatar's wear.
#[derive(Clone, Debug, PartialEq)]
pub struct AvatarStat {
    pub avatar_id: String,
    pub name: String,
    pub seconds: i64,
    pub times: usize,
    pub last: i64,
}

/// The avatars worn most since `since` (by time when known, then by times put on).
pub fn top_avatars(h: &History, since: i64, most: usize) -> Vec<AvatarStat> {
    let mut by: BTreeMap<&str, AvatarStat> = BTreeMap::new();
    for w in h.worn.iter().filter(|w| w.at >= since) {
        let a = by.entry(&w.avatar_id).or_insert_with(|| AvatarStat { avatar_id: w.avatar_id.clone(), name: w.name.clone(), seconds: 0, times: 0, last: 0 });
        a.seconds += w.seconds.unwrap_or(0);
        a.times += 1;
        a.last = a.last.max(w.at);
        if a.name.trim().is_empty() {
            a.name = w.name.clone();
        }
    }
    let mut out: Vec<AvatarStat> = by.into_values().collect();
    out.sort_by(|a, b| b.seconds.cmp(&a.seconds).then(b.times.cmp(&a.times)));
    out.truncate(most);
    out
}

/// What VRCX-0, VRCX and VRCNext on this computer logged since `since`, for VRChat account `account` (VRCNext only when
/// it is of that account or says none; VRCX/VRCX-0's account tables only with one). Read only; nothing where none is (a Mac).
pub fn read_local(account: Option<&str>, since: i64) -> Vec<(Source, Part)> {
    let mut out = Vec::new();
    let prefix = account.map(crate::vrchat_accounts::vrcx_table_prefix);
    for (variant, path) in crate::vrchat_accounts::vrcx_dbs() {
        if let Some(db) = crate::vrchat_accounts::open(&path) {
            let source = match variant {
                crate::vrchat_accounts::VrcxVariant::Vrcx0 => Source::Vrcx0,
                crate::vrchat_accounts::VrcxVariant::Vrcx => Source::Vrcx,
            };
            out.push((source, vrcx_for(&db, source, account, prefix.as_deref(), since)));
        }
    }
    if let Some(dir) = crate::vrchat_accounts::vrcnext_dir() {
        let theirs = crate::vrchat_accounts::vrcnext_account(&dir);
        if theirs.as_deref().is_none_or(|a| account.is_none_or(|me| me == a)) {
            if let Some(db) = crate::vrchat_accounts::open(&dir.join("VRCNData.db")) {
                out.push((Source::VrcNext, vrcnext(&db, since)));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const W1: &str = "wrld_00000000-1201-4a00-8000-000000000001";
    const W2: &str = "wrld_00000000-1201-4a00-8000-000000000002";
    const W3: &str = "wrld_00000000-1201-4a00-8000-000000000003";
    const KIRA: &str = "usr_00000000-1201-4a00-8000-00000000000a";
    const MOTH: &str = "usr_00000000-1201-4a00-8000-00000000000b";

    fn vrcx_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, location TEXT, world_id TEXT, world_name TEXT, time INTEGER, group_name TEXT);
             CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER);
             CREATE TABLE gamelog_video_play (id INTEGER PRIMARY KEY, created_at TEXT, video_url TEXT, video_name TEXT, video_id TEXT, location TEXT, display_name TEXT, user_id TEXT);
             CREATE TABLE favorite_world (id INTEGER PRIMARY KEY, created_at TEXT, world_id TEXT, group_name TEXT);
             CREATE TABLE cache_world (id TEXT PRIMARY KEY, name TEXT);
             CREATE TABLE cache_avatar (id TEXT PRIMARY KEY, name TEXT);
             CREATE TABLE usr00000000120140008000000000000f_avatar_history (avatar_id TEXT PRIMARY KEY, created_at TEXT, time INTEGER);
             -- Midnight Rooftop: 3 h, then 2 h; Moon Garden 30 min (an offset time: 01:00+01:00 is 00:00 UTC).
             INSERT INTO gamelog_location (created_at, location, world_id, world_name, time) VALUES
               ('2026-11-20T20:00:00.000Z', '{W1}:1', '{W1}', 'Midnight Rooftop', 10800000),
               ('2026-11-25T20:00:00.000Z', '{W1}:2', '{W1}', 'Midnight Rooftop', 7200000),
               ('2026-11-26T01:00:00+01:00', '{W2}:3', '{W2}', 'Moon Garden', 1800000),
               ('2026-11-27T19:00:00.000Z', '{W2}:4', '{W2}', 'Moon Garden', 0);
             INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES
               ('2026-11-20T23:00:00.000Z', 'OnPlayerLeft', 'Kira', '{W1}:1', '{KIRA}', 10000000),
               ('2026-11-25T22:00:00.000Z', 'OnPlayerLeft', 'Moth', '{W1}:2', '{MOTH}', 3600000),
               ('2026-11-25T21:00:00.000Z', 'OnPlayerJoined', 'Moth', '{W1}:2', '{MOTH}', 0);
             INSERT INTO gamelog_video_play (created_at, video_url, video_name, location) VALUES ('2026-11-20T21:00:00.000Z', 'https://youtu.be/abc', 'Lofi set', '{W1}:1');
             INSERT INTO favorite_world (world_id, group_name) VALUES ('{W3}', 'Chill');
             INSERT INTO cache_world (id, name) VALUES ('{W3}', 'Sky Lounge');
             INSERT INTO cache_avatar (id, name) VALUES ('avtr_00000000-1201-4a00-8000-000000000001', 'Ultirex');
             INSERT INTO usr00000000120140008000000000000f_avatar_history (avatar_id, created_at, time) VALUES ('avtr_00000000-1201-4a00-8000-000000000001', '2026-11-25T20:00:00.000Z', 7200000);"
        ))
        .unwrap();
        db
    }

    fn vrcnext_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE events (id TEXT PRIMARY KEY, type TEXT, timestamp TEXT, world_id TEXT, world_name TEXT, location TEXT, message TEXT, left_at TEXT);
             CREATE TABLE event_players (event_id TEXT, user_id TEXT, display_name TEXT, image TEXT, joined_at TEXT, left_at TEXT);
             CREATE TABLE local_fav_items (id TEXT, group_name TEXT, kind TEXT, entity_id TEXT, name TEXT);
             -- The same Rooftop visit VRCX saw (begun 1 min later, 2 h 50 min long): once, the longer length kept.
             INSERT INTO events (id, type, timestamp, world_id, world_name, location, left_at) VALUES
               ('e1', 'instance_join', '2026-11-20T20:01:00.0000000Z', '{W1}', 'Midnight Rooftop', '{W1}:1', '2026-11-20T22:51:00.0000000Z'),
               ('e2', 'instance_join', '2026-11-28T18:00:00.0000000Z', '{W3}', 'Sky Lounge', '{W3}:7', '2026-11-28T18:45:00.0000000Z');
             INSERT INTO events (id, type, timestamp, world_name, message) VALUES ('v1', 'video_url', '2026-11-28T18:10:00.0000000Z', 'Sky Lounge', 'https://youtu.be/xyz');
             INSERT INTO event_players VALUES ('e1', '{KIRA}', 'Kira', '', '2026-11-20T20:05:00.0000000Z', '2026-11-20T22:40:00.0000000Z'),
                                              ('e2', '{MOTH}', 'Moth', '', '2026-11-28T18:00:00.0000000Z', '2026-11-28T18:45:00.0000000Z');
             INSERT INTO local_fav_items VALUES ('f1', 'Best', 'world', '{W1}', 'Midnight Rooftop');"
        ))
        .unwrap();
        db
    }

    fn history() -> History {
        let since = seconds("2026-09-01T00:00:00Z").unwrap();
        merge(vec![(Source::Vrcx, vrcx(&vrcx_db(), Some("usr00000000120140008000000000000f"), since)), (Source::VrcNext, vrcnext(&vrcnext_db(), since))])
    }

    #[test]
    fn three_sources_merge_into_one_history_without_counting_a_visit_twice() {
        let h = history();
        let rooftop: Vec<&Stay> = h.stays.iter().filter(|s| s.world_id == W1).collect();
        assert_eq!(rooftop.len(), 2, "VRCX's and VRCNext's view of the 20th is one visit: {rooftop:?}");
        assert_eq!(rooftop[0].seconds, Some(10800), "the longer length known");
        assert_eq!(rooftop[0].sources, [Source::Vrcx, Source::VrcNext]);
        // The offset time is UTC midnight.
        let garden = h.stays.iter().find(|s| s.world_id == W2).unwrap();
        assert_eq!(garden.start, seconds("2026-11-26T00:00:00Z").unwrap());
        let top = top_worlds(&h, 0, 3);
        assert_eq!((top[0].world.as_str(), top[0].seconds, top[0].visits), ("Midnight Rooftop", 18000, 2));
        assert_eq!((top[1].world.as_str(), top[1].seconds), ("Sky Lounge", 2700));
        assert_eq!((top[2].world.as_str(), top[2].visits), ("Moon Garden", 2), "a visit still under way (no length yet) counts as a visit");
        // Kira: VRCX's 10 000 s and VRCNext's 9 300 s of the same evening are one meeting.
        let people = top_people(&h, 0, 5);
        assert_eq!((people[0].name.as_str(), people[0].seconds, people[0].meets), ("Kira", 10000, 1));
        assert_eq!((people[1].name.as_str(), people[1].meets), ("Moth", 2));
        // Play time: overlaps once; the visit under way has no length.
        assert_eq!(play_time(&h, 0), (10800 + 7200 + 1800 + 2700, 1));
        // What was watched with Kira; with Moth (VRCNext's video in the Sky Lounge).
        assert_eq!(watched_with(&h, KIRA, 0).iter().map(|w| w.url.as_str()).collect::<Vec<_>>(), ["https://youtu.be/abc"]);
        assert_eq!(watched_with(&h, MOTH, 0).iter().map(|w| w.url.as_str()).collect::<Vec<_>>(), ["https://youtu.be/xyz"]);
        assert_eq!(last_visit(&h, "rooftop").map(|s| s.start), seconds("2026-11-25T20:00:00Z"));
        assert_eq!(top_avatars(&h, 0, 3)[0].name, "Ultirex");
        let favs: Vec<(&str, Source)> = h.favorites.iter().map(|f| (f.world.as_str(), f.source)).collect();
        assert!(favs.contains(&("Sky Lounge", Source::Vrcx)) && favs.contains(&("Midnight Rooftop", Source::VrcNext)), "{favs:?}");
        assert_eq!(h.coverage.iter().map(|c| c.source).collect::<Vec<_>>(), [Source::Vrcx, Source::VrcNext]);
    }

    #[test]
    fn a_period_and_a_missing_source_are_said_by_what_is_left() {
        // VRCNext alone (VRCX not on this computer), since the 27th.
        let since = seconds("2026-11-27T00:00:00Z").unwrap();
        let h = merge(vec![(Source::VrcNext, vrcnext(&vrcnext_db(), since))]);
        assert_eq!(top_worlds(&h, since, 5).iter().map(|w| w.world.as_str()).collect::<Vec<_>>(), ["Sky Lounge"]);
        assert_eq!(h.coverage.len(), 1);
        // Nothing at all: nothing to say, no panic.
        let none = merge(Vec::new());
        assert!(top_worlds(&none, 0, 5).is_empty() && top_people(&none, 0, 5).is_empty() && none.coverage.is_empty());
        assert_eq!(play_time(&none, 0), (0, 0));
        // Tables missing in a database (an older VRCX): what is there is read.
        let empty = Connection::open_in_memory().unwrap();
        assert_eq!(vrcx(&empty, Some("x"), 0), Part::default());
        assert_eq!(vrcnext(&empty, 0), Part::default());
    }

    #[test]
    fn this_app_s_own_runs_give_lengths_and_older_visits_count_once() {
        let mut visited = crate::visited::History::default();
        let at = |s: &str| seconds(s).unwrap() as u64;
        visited.worlds.insert(W1.into(), crate::visited::WorldVisits { name: Some("Midnight Rooftop".into()), visits: vec![at("2026-11-20T20:00:30Z"), at("2026-10-01T20:00:00Z")] });
        visited.runs.push(crate::visited::Run {
            log: "output_log_x.txt".into(),
            started: at("2026-11-20T19:59:00Z"),
            joins: vec![
                crate::visited::InstanceVisit { world_id: W1.into(), instance: "1".into(), at: at("2026-11-20T20:00:30Z") },
                crate::visited::InstanceVisit { world_id: W2.into(), instance: "3".into(), at: at("2026-11-20T23:00:00Z") },
            ],
        });
        let own = app(&visited, &[], &[], 0);
        assert_eq!(own.stays.len(), 3, "two joins of the run, one older visit (the run's join not counted again)");
        let h = merge(vec![(Source::App, own), (Source::Vrcx, vrcx(&vrcx_db(), None, 0))]);
        let rooftop: Vec<&Stay> = h.stays.iter().filter(|s| s.world_id == W1).collect();
        assert_eq!(rooftop.len(), 3, "the 20th once (app + VRCX), the 25th (VRCX), the 1st of October (app)");
        assert_eq!(h.coverage[0].source, Source::App);
        assert_eq!(h.coverage[0].first, seconds("2026-10-01T20:00:00Z").unwrap(), "the history starts there");
    }

    #[test]
    fn imported_history_counts_interleaved_records_once_and_preserves_distinct_lists() {
        let part = |source, at| Part {
            watched: vec![Watched { url: "one".into(), title: String::new(), world: String::new(), at }, Watched { url: "two".into(), title: String::new(), world: String::new(), at: at - 1 }],
            favorites: vec![Favorite { world_id: W1.into(), world: String::new(), list: "Places".into(), source }],
            ..Part::default()
        };
        let merged = merge(vec![(Source::Vrcx0, part(Source::Vrcx0, 100)), (Source::Vrcx, part(Source::Vrcx, 98))]);
        assert_eq!(merged.watched.len(), 2);
        assert_eq!(merged.favorites.len(), 1);
    }

    #[test]
    fn vrcx0_owner_scoped_gamelog_and_normalized_world_favorites_merge_cleanly() {
        let me = "usr_00000000-1201-4a00-8000-00000000000f";
        let other = "usr_00000000-1201-4a00-8000-00000000000e";
        let p = crate::vrchat_accounts::vrcx_table_prefix(me);
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE owners (id INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL UNIQUE);
             INSERT INTO owners (id, user_id) VALUES (1, '{me}'), (2, '{other}');
             CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, location TEXT, world_id TEXT, world_name TEXT, time INTEGER, group_name TEXT, owner_id INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER, owner_id INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE gamelog_video_play (id INTEGER PRIMARY KEY, created_at TEXT, video_url TEXT, video_name TEXT, video_id TEXT, location TEXT, display_name TEXT, user_id TEXT, owner_id INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE vrcx0_favorite_group (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, owner_id INTEGER NOT NULL DEFAULT 0, name TEXT NOT NULL, sort_order INTEGER NOT NULL, created_at TEXT NOT NULL);
             CREATE TABLE vrcx0_favorite_item (id INTEGER PRIMARY KEY AUTOINCREMENT, group_id INTEGER NOT NULL, entity_id TEXT NOT NULL, sort_order INTEGER, created_at TEXT NOT NULL);
             CREATE TABLE cache_world (id TEXT PRIMARY KEY, name TEXT);
             INSERT INTO gamelog_location (created_at, location, world_id, world_name, time, owner_id) VALUES
               ('2026-11-20T20:00:10.000Z', '{W1}:1', '{W1}', 'Midnight Rooftop', 11000000, 1),
               ('2026-11-29T10:00:00.000Z', '{W3}:9', '{W3}', 'Sky Lounge', 3600000, 1),
               ('2026-11-29T12:00:00.000Z', '{W2}:8', '{W2}', 'Other Account World', 9900000, 2);
             INSERT INTO vrcx0_favorite_group (id, kind, owner_id, name, sort_order, created_at) VALUES
               (1, 'world', 1, 'Night Spots', 0, '2026-12-01T00:00:00Z'),
               (2, 'world', 2, 'Alts', 0, '2026-12-01T00:00:00Z');
             INSERT INTO vrcx0_favorite_item (group_id, entity_id, created_at) VALUES
               (1, '{W2}', '2026-12-01T00:00:00Z'),
               (2, '{W3}', '2026-12-01T00:00:00Z');
             INSERT INTO cache_world (id, name) VALUES ('{W2}', 'Moon Garden');"
        ))
        .unwrap();
        let since = seconds("2026-09-01T00:00:00Z").unwrap();
        let v0 = vrcx_for(&db, Source::Vrcx0, Some(me), Some(&p), since);
        assert_eq!(v0.stays.len(), 2, "other owner's gamelog rows are excluded");
        assert_eq!(v0.favorites.len(), 1);
        assert_eq!((v0.favorites[0].world.as_str(), v0.favorites[0].list.as_str(), v0.favorites[0].source), ("Moon Garden", "Night Spots", Source::Vrcx0));

        // Merging VRCX + VRCX-0 deduplicates the Nov 20 Rooftop stay and keeps the longer duration (11 000 s).
        let h = merge(vec![(Source::Vrcx, vrcx(&vrcx_db(), Some(&p), since)), (Source::Vrcx0, v0)]);
        let rooftop: Vec<&Stay> = h.stays.iter().filter(|s| s.world_id == W1).collect();
        assert_eq!(rooftop.len(), 2);
        assert_eq!(rooftop[0].seconds, Some(11000));
        assert_eq!(rooftop[0].sources, [Source::Vrcx, Source::Vrcx0]);
    }
}
