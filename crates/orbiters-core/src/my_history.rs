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
    /// A recorder that came after those.
    Other(crate::history_store::Source),
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Source::App => "orbiters_n4n0",
            Source::Vrcx => "vrcx",
            Source::Vrcx0 => "vrcx_0",
            Source::VrcNext => "vrcnext",
            Source::Vrchat => "vrchat",
            Source::Other(s) => s.key(),
        }
    }
}

/// A visit of a world: when it began, how long it lasted when a source knew.
#[derive(Clone, Debug, PartialEq)]
pub struct Stay {
    pub world_id: String,
    pub world: String,
    /// The instance (what follows the world id in VRChat's location), when the source knew it.
    pub instance: String,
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

/// The instance part of a VRChat location `world:instance` of `world_id` ("" when it is not one: travelling, offline).
pub fn instance_of(location: &str, world_id: &str) -> String {
    location.strip_prefix(world_id).and_then(|r| r.strip_prefix(':')).unwrap_or_default().to_string()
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
    let loc_sql = format!("SELECT created_at, world_id, world_name, time, location FROM gamelog_location WHERE created_at >= ?1{}", owner_clause("gamelog_location", "")); // i18n: not shown (SQL)
    if let Ok(mut q) = db.prepare(&loc_sql) {
        if let Ok(rows) = q.query_map([&from], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, number(r, 3)?, text(r, 4)?))) {
            for (at, world_id, world, ms, location) in rows.flatten() {
                let Some(start) = seconds(&at) else { continue };
                if !crate::vrchat_log::is_world_id(&world_id) {
                    continue;
                }
                let instance = instance_of(&location, &world_id);
                part.stays.push(Stay { world_id, world, instance, start, seconds: (ms > 0).then_some(ms / 1000), sources: vec![source] });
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
        "SELECT v.created_at, v.video_url, v.video_name, COALESCE((SELECT l.world_name FROM gamelog_location l WHERE l.location = v.location ORDER BY l.id DESC LIMIT 1), '') FROM gamelog_video_play v WHERE v.created_at >= ?1{}",
        owner_clause("gamelog_video_play", "v")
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
        // (An older VRCX's has no length: 0, not known.)
        let time = if crate::vrchat_accounts::table_has_column(db, &format!("{prefix}_avatar_history"), "time") { "h.time" } else { "0" };
        let sql = format!("SELECT h.avatar_id, h.created_at, {time}, COALESCE(c.name, '') FROM \"{prefix}_avatar_history\" h LEFT JOIN cache_avatar c ON c.id = h.avatar_id WHERE h.created_at >= ?1"); // i18n: not shown (SQL)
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
    if let Ok(mut q) = db.prepare("SELECT f.world_id, f.group_name, COALESCE(c.name, '') FROM favorite_world f LEFT JOIN cache_world c ON c.id = f.world_id") {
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
    let has_location = crate::vrchat_accounts::table_has_column(db, "events", "location");
    let join_sql = if has_location {
        "SELECT timestamp, left_at, world_id, world_name, location FROM events WHERE type = 'instance_join' AND timestamp >= ?1" // i18n: not shown (SQL)
    } else {
        "SELECT timestamp, left_at, world_id, world_name, '' FROM events WHERE type = 'instance_join' AND timestamp >= ?1" // i18n: not shown (SQL)
    };
    if let Ok(mut q) = db.prepare(join_sql) {
        if let Ok(rows) = q.query_map([&from], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?, text(r, 4)?))) {
            for (at, left, world_id, world, location) in rows.flatten() {
                let Some(start) = seconds(&at) else { continue };
                if !crate::vrchat_log::is_world_id(&world_id) {
                    continue;
                }
                let secs = seconds(&left).map(|l| l - start).filter(|s| *s > 0);
                let instance = instance_of(&location, &world_id);
                part.stays.push(Stay { world_id, world, instance, start, seconds: secs, sources: vec![Source::VrcNext] });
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
                part.stays.push(Stay { world_id: join.world_id.clone(), world: name(&join.world_id), instance: String::new(), start, seconds: next, sources: vec![Source::App] });
            }
        }
    }
    // The visits read before runs were kept: their times only.
    for (id, w) in &visited.worlds {
        for at in w.visits.iter().map(|a| *a as i64).filter(|a| *a >= since) {
            if !in_runs.iter().any(|(rid, rat)| rid == id && (rat - at).abs() <= SAME_VISIT) {
                part.stays.push(Stay { world_id: id.clone(), world: w.name.clone().unwrap_or_default(), instance: String::new(), start: at, seconds: None, sources: vec![Source::App] });
            }
        }
    }
    for v in videos.iter().filter(|v| v.last as i64 >= since) {
        part.watched.push(Watched { at: v.last as i64, url: v.url.clone(), title: v.title.clone().unwrap_or_default(), world: v.world.clone().unwrap_or_default() });
    }
    part.worn.extend(worn.iter().filter(|(_, at, _)| *at as i64 >= since).map(|(id, at, name)| Wore { avatar_id: id.clone(), name: name.clone(), at: *at as i64, seconds: None, source: Source::App }));
    part
}

// ---------------------------------------------------------------------------------------------------------------------
// The near-duplicate rule (batch 1214, owner: "if I import the 3 of them, are you sure it won't create duplicates?").
//
// The store keeps each source's own record of a thing; every answer puts records of one thing together here, by a rule
// that depends only on the records, never on the order the sources were read or imported in:
// 1. One source's repeats: records of one source of the same thing (the same world and instance, the same person, the
//    same video, the same avatar) where the next begins at most [`REJOIN`] after the previous ended are one (a rejoin
//    after a lost connection, or a join a recorder wrote again: VRCNext once wrote the same join every few seconds for
//    hours). An unknown instance matches any.
// 2. Across sources: a record of one source and one of another are the same thing when they begin at most [`SAME_START`]
//    apart (stays: also the same instance when both know it), or, for time with a person, when their spans overlap.
//    Closest pairs are matched first, and a thing never takes two records of one source (two real visits of a world a
//    minute apart stay two, whatever another source says).
// 3. A thing that begins inside another of the same known instance while that one lasts (or [`REJOIN`] after) is that
//    visit: one is never in one instance twice at once (VRCNext wrote the same join again in the middle of a visit).
// 4. The thing then spans from the earliest begin to the latest known end of its records (their union, never the
//    longest alone); its name is the first non-empty one in source order; it lists every source that saw it.

/// Records of different sources of one thing begin at most this far apart ([`SAME_VISIT`]). Measured on real databases:
/// of 5,140 VRCX stays, 4,874 have VRCNext's record within 2 s; matching closest first, one record of a source at most,
/// and the instance keep two real visits apart however close.
pub const SAME_START: i64 = SAME_VISIT;
/// One source's records of the same thing are one when the next begins at most this long after the previous ended.
pub const REJOIN: i64 = 60;
/// Two videos of the same link this close are one play.
pub const SAME_PLAY: i64 = 60;

/// One record to put together: its thing (`key`, `instance`), its span and its source.
struct Rec {
    key: String,
    instance: String,
    start: i64,
    end: Option<i64>,
    source: Source,
}

fn instances_agree(a: &str, b: &str) -> bool {
    a.is_empty() || b.is_empty() || a == b
}

/// Groups `recs` (indexes into it) by the near-duplicate rule. `overlap`: records of different sources whose spans
/// overlap are also the same thing (time with a person). The result depends only on the records' contents.
fn things(recs: &[Rec], cross: i64, overlap: bool) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..recs.len()).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (&recs[a], &recs[b]);
        (&x.key, x.start, x.source, x.end, &x.instance).cmp(&(&y.key, y.start, y.source, y.end, &y.instance))
    });
    let mut out = Vec::new();
    let mut i = 0;
    while i < order.len() {
        let mut j = i;
        while j < order.len() && recs[order[j]].key == recs[order[i]].key {
            j += 1;
        }
        out.extend(things_of_one_key(recs, &order[i..j], cross, overlap));
        i = j;
    }
    out.sort_by_key(|g| g.iter().map(|&k| recs[k].start).min());
    out
}

/// The last of the `open` ones (their places, in the order they were made) that `is` the one looked for, among those something begun at `start`
/// can still belong to. Records come by their begin, and what one reaches ([`REJOIN`] after `reach`) only grows when a record joins it: one that
/// ended too long before this record ended too long before every later one, so it leaves `open` for good where the search passes it.
fn last_open(open: &mut Vec<usize>, start: i64, reach: impl Fn(usize) -> i64, is: impl Fn(usize) -> bool) -> Option<usize> {
    for i in (0..open.len()).rev() {
        let k = open[i];
        if start > reach(k) + REJOIN {
            open.remove(i);
        } else if is(k) {
            return Some(k);
        }
    }
    None
}

/// `sorted`: the records of one thing by their begin ([`things`]).
fn things_of_one_key(recs: &[Rec], sorted: &[usize], cross: i64, overlap: bool) -> Vec<Vec<usize>> {
    // 1. One source's repeats, in time order.
    struct Unit {
        members: Vec<usize>,
        source: Source,
        instance: String,
        start: i64,
        reach: i64,
        end: Option<i64>,
    }
    let mut units: Vec<Unit> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for &k in sorted {
        let r = &recs[k];
        let reach = r.end.unwrap_or(r.start).max(r.start);
        match last_open(&mut open, r.start, |u| units[u].reach, |u| units[u].source == r.source && instances_agree(&units[u].instance, &r.instance)) {
            Some(u) => {
                let u = &mut units[u];
                u.members.push(k);
                u.reach = u.reach.max(reach);
                u.end = match (u.end, r.end) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                if u.instance.is_empty() {
                    u.instance = r.instance.clone();
                }
            }
            None => {
                open.push(units.len());
                units.push(Unit { members: vec![k], source: r.source, instance: r.instance.clone(), start: r.start, reach, end: r.end });
            }
        }
    }
    // 2. Across sources: candidate pairs, closest first.
    let mut pairs: Vec<(i64, i64, usize, usize)> = Vec::new();
    for a in 0..units.len() {
        for b in a + 1..units.len() {
            let (x, y) = (&units[a], &units[b]);
            if y.start > x.reach.max(x.start + cross) + cross {
                break;
            }
            if x.source == y.source || !instances_agree(&x.instance, &y.instance) {
                continue;
            }
            let near = (y.start - x.start).abs() <= cross;
            let overlapping = overlap && y.start < x.reach && x.start < y.reach;
            if near || overlapping {
                let end_gap = match (x.end, y.end) {
                    (Some(p), Some(q)) => (p - q).abs(),
                    _ => 0,
                };
                pairs.push(((y.start - x.start).abs() + end_gap, x.start.min(y.start), a, b));
            }
        }
    }
    pairs.sort();
    let mut root: Vec<usize> = (0..units.len()).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    let mut sources: Vec<Vec<Source>> = units.iter().map(|u| vec![u.source]).collect();
    for (_, _, a, b) in pairs {
        let (ra, rb) = (find(&mut root, a), find(&mut root, b));
        if ra == rb || sources[ra].iter().any(|s| sources[rb].contains(s)) {
            continue;
        }
        let (keep, gone) = (ra.min(rb), ra.max(rb));
        root[gone] = keep;
        let moved = std::mem::take(&mut sources[gone]);
        sources[keep].extend(moved);
    }
    // (start, reach, instance, members) of each thing so far.
    let mut groups: BTreeMap<usize, (i64, i64, String, Vec<usize>)> = BTreeMap::new();
    for (u, unit) in units.iter().enumerate() {
        let r = find(&mut root, u);
        let g = groups.entry(r).or_insert_with(|| (unit.start, unit.reach, String::new(), Vec::new()));
        g.0 = g.0.min(unit.start);
        g.1 = g.1.max(unit.reach);
        if g.2.is_empty() {
            g.2 = unit.instance.clone();
        }
        g.3.extend(unit.members.iter().copied());
    }
    // 3. A thing that begins inside another of the same instance (both known), while that one lasts: one is never in one
    //    instance twice at once, so it is that visit (a join a recorder wrote again in the middle of it).
    let mut things: Vec<(i64, i64, String, Vec<usize>)> = groups.into_values().collect();
    things.sort_by(|a, b| (a.0, &a.3).cmp(&(b.0, &b.3)));
    let mut out: Vec<(i64, i64, String, Vec<usize>)> = Vec::new();
    open.clear();
    for t in things {
        // One of an unknown instance is inside no other, and no other inside it.
        if t.2.is_empty() {
            out.push(t);
            continue;
        }
        match last_open(&mut open, t.0, |o| out[o].1, |o| out[o].2 == t.2) {
            Some(o) => {
                let o = &mut out[o];
                o.1 = o.1.max(t.1);
                o.3.extend(t.3);
            }
            None => {
                open.push(out.len());
                out.push(t);
            }
        }
    }
    out.into_iter().map(|t| t.3).collect()
}

/// The members of a thing in source order, then time: the first non-empty name among them is the thing's.
fn by_source(recs: &[Rec], group: &[usize]) -> Vec<usize> {
    let mut g = group.to_vec();
    g.sort_by_key(|&k| (recs[k].source, recs[k].start));
    g
}

fn span_of(recs: &[Rec], group: &[usize]) -> (i64, Option<i64>) {
    let start = group.iter().map(|&k| recs[k].start).min().unwrap_or(0);
    let end = group.iter().filter_map(|&k| recs[k].end).max();
    // A tool that is only imported says so when somebody was there for no time at all; of another it is an end it did not see.
    let sure = group.iter().any(|&k| recs[k].end.is_some() && matches!(recs[k].source, Source::Other(s) if s.import_only()));
    (start, end.filter(|e| *e > start || sure))
}

/// The parts merged by the near-duplicate rule above; each source's first and last row kept.
pub fn merge(parts: Vec<(Source, Part)>) -> History {
    let mut h = History::default();
    let mut stays: Vec<(Source, Stay)> = Vec::new();
    let mut met: Vec<(Source, Met)> = Vec::new();
    let mut watched: Vec<(Source, Watched)> = Vec::new();
    let mut worn: Vec<(Source, Wore)> = Vec::new();
    for (source, part) in parts {
        let times: Vec<i64> = part.stays.iter().map(|s| s.start).chain(part.met.iter().map(|m| m.start)).chain(part.watched.iter().map(|w| w.at)).collect();
        if let (Some(first), Some(last)) = (times.iter().min(), times.iter().max()) {
            // One source in two parts (this app's files and what it recorded into the history) covers both.
            match h.coverage.iter_mut().find(|c| c.source == source) {
                Some(c) => (c.first, c.last) = (c.first.min(*first), c.last.max(*last)),
                None => h.coverage.push(Coverage { source, first: *first, last: *last }),
            }
        }
        stays.extend(part.stays.into_iter().map(|s| (s.sources.first().copied().unwrap_or(source), s)));
        met.extend(part.met.into_iter().map(|m| (m.source, m)));
        watched.extend(part.watched.into_iter().map(|w| (source, w)));
        worn.extend(part.worn.into_iter().map(|w| (w.source, w)));
        h.favorites.extend(part.favorites);
    }
    // Visits.
    let recs: Vec<Rec> = stays
        .iter()
        .map(|(src, s)| Rec { key: s.world_id.clone(), instance: s.instance.clone(), start: s.start, end: s.seconds.map(|d| s.start + d), source: *src })
        .collect();
    for g in things(&recs, SAME_START, false) {
        let g = by_source(&recs, &g);
        let (start, end) = span_of(&recs, &g);
        let first = &stays[g[0]].1;
        let mut sources: Vec<Source> = g.iter().flat_map(|&k| stays[k].1.sources.iter().copied().chain([stays[k].0])).collect();
        sources.sort();
        sources.dedup();
        h.stays.push(Stay {
            world_id: first.world_id.clone(),
            world: g.iter().map(|&k| &stays[k].1.world).find(|n| !n.is_empty()).cloned().unwrap_or_default(),
            instance: g.iter().map(|&k| &stays[k].1.instance).find(|n| !n.is_empty()).cloned().unwrap_or_default(),
            start,
            seconds: end.map(|e| e - start),
            sources,
        });
    }
    // Time with people.
    let recs: Vec<Rec> = met.iter().map(|(src, m)| Rec { key: m.user_id.clone(), instance: String::new(), start: m.start, end: Some(m.start + m.seconds.max(0)), source: *src }).collect();
    for g in things(&recs, SAME_START, true) {
        let g = by_source(&recs, &g);
        let (start, end) = span_of(&recs, &g);
        let first = &met[g[0]].1;
        h.met.push(Met {
            user_id: first.user_id.clone(),
            name: g.iter().map(|&k| &met[k].1.name).find(|n| !n.trim().is_empty()).cloned().unwrap_or_default(),
            start,
            seconds: end.map_or(0, |e| e - start),
            source: first.source,
        });
    }
    // Videos.
    let recs: Vec<Rec> = watched.iter().map(|(src, w)| Rec { key: w.url.clone(), instance: String::new(), start: w.at, end: None, source: *src }).collect();
    for g in things(&recs, SAME_PLAY, false) {
        let g = by_source(&recs, &g);
        let first = &watched[g[0]].1;
        h.watched.push(Watched {
            at: g.iter().map(|&k| watched[k].1.at).min().unwrap_or(first.at),
            url: first.url.clone(),
            title: g.iter().map(|&k| &watched[k].1.title).find(|n| !n.is_empty()).cloned().unwrap_or_default(),
            world: g.iter().map(|&k| &watched[k].1.world).find(|n| !n.is_empty()).cloned().unwrap_or_default(),
        });
    }
    h.watched.sort_by_key(|w| std::cmp::Reverse(w.at));
    // Avatars worn.
    let recs: Vec<Rec> = worn.iter().map(|(src, w)| Rec { key: w.avatar_id.clone(), instance: String::new(), start: w.at, end: w.seconds.map(|d| w.at + d), source: *src }).collect();
    for g in things(&recs, SAME_PLAY, false) {
        let g = by_source(&recs, &g);
        let (start, end) = span_of(&recs, &g);
        let first = &worn[g[0]].1;
        h.worn.push(Wore {
            avatar_id: first.avatar_id.clone(),
            name: g.iter().map(|&k| &worn[k].1.name).find(|n| !n.is_empty()).cloned().unwrap_or_default(),
            at: start,
            seconds: end.map(|e| e - start),
            source: first.source,
        });
    }
    h.worn.sort_by_key(|w| std::cmp::Reverse(w.at));
    let mut seen = std::collections::HashSet::new();
    h.favorites.sort_by(|a, b| (a.source, &a.world_id, &a.list).cmp(&(b.source, &b.world_id, &b.list)));
    h.favorites.retain(|f| seen.insert((f.world_id.clone(), f.source)));
    h.coverage.sort_by_key(|c| c.source);
    h
}

/// The length of the union of `spans` (`(start, end)`): time counted once where spans overlap.
fn union_len(mut spans: Vec<(i64, i64)>) -> i64 {
    spans.sort();
    let (mut total, mut end) = (0, i64::MIN);
    for (a, b) in spans {
        let a = a.max(end);
        if b > a {
            total += b - a;
        }
        end = end.max(b);
    }
    total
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
    let mut by: BTreeMap<&str, (WorldStat, Vec<(i64, i64)>)> = BTreeMap::new();
    for s in h.stays.iter().filter(|s| s.start >= since) {
        let (w, spans) = by.entry(&s.world_id).or_insert_with(|| (WorldStat { world_id: s.world_id.clone(), world: known.get(s.world_id.as_str()).map(|n| n.to_string()).unwrap_or_default(), seconds: 0, visits: 0, last: 0 }, Vec::new()));
        spans.extend(s.seconds.map(|d| (s.start, s.start + d)));
        w.visits += 1;
        w.last = w.last.max(s.start);
    }
    let mut out: Vec<WorldStat> = by.into_values().map(|(mut w, spans)| {
        w.seconds = union_len(spans);
        w
    }).collect();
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
    let mut by: BTreeMap<&str, (PersonStat, Vec<(i64, i64)>)> = BTreeMap::new();
    for m in h.met.iter().filter(|m| m.start >= since) {
        let (p, spans) = by.entry(&m.user_id).or_insert_with(|| (PersonStat { user_id: m.user_id.clone(), name: m.name.clone(), seconds: 0, meets: 0, last: 0 }, Vec::new()));
        spans.push((m.start, m.start + m.seconds));
        p.meets += 1;
        if m.start >= p.last {
            p.last = m.start;
            if !m.name.trim().is_empty() {
                p.name = m.name.clone();
            }
        }
    }
    let mut out: Vec<PersonStat> = by.into_values().map(|(mut p, spans)| {
        p.seconds = union_len(spans);
        p
    }).collect();
    out.sort_by(|a, b| b.seconds.cmp(&a.seconds).then(b.meets.cmp(&a.meets)));
    out.truncate(most);
    out
}

/// Time played since `since`: the stays' known lengths, overlaps counted once, and how many stays had none.
pub fn play_time(h: &History, since: i64) -> (i64, usize) {
    let spans: Vec<(i64, i64)> = h.stays.iter().filter(|s| s.start >= since).filter_map(|s| s.seconds.map(|d| (s.start, s.start + d))).collect();
    let unknown = h.stays.iter().filter(|s| s.start >= since && s.seconds.is_none()).count();
    (union_len(spans), unknown)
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
    let mut by: BTreeMap<&str, (AvatarStat, Vec<(i64, i64)>)> = BTreeMap::new();
    for w in h.worn.iter().filter(|w| w.at >= since) {
        let (a, spans) = by.entry(&w.avatar_id).or_insert_with(|| (AvatarStat { avatar_id: w.avatar_id.clone(), name: w.name.clone(), seconds: 0, times: 0, last: 0 }, Vec::new()));
        spans.extend(w.seconds.map(|d| (w.at, w.at + d)));
        a.times += 1;
        a.last = a.last.max(w.at);
        if a.name.trim().is_empty() {
            a.name = w.name.clone();
        }
    }
    let mut out: Vec<AvatarStat> = by.into_values().map(|(mut a, spans)| {
        a.seconds = union_len(spans);
        a
    }).collect();
    out.sort_by(|a, b| b.seconds.cmp(&a.seconds).then(b.times.cmp(&a.times)));
    out.truncate(most);
    out
}

/// The account's stored history (including any recorder on another device),
/// supplemented by local recorders until this computer imports them.
pub fn read_local(account: Option<&str>, since: i64) -> Vec<(Source, Part)> {
    use crate::history_store::Source as Stored;
    let mut out = Vec::new();
    let prefix = account.map(crate::vrchat_accounts::vrcx_table_prefix);
    let store = account.and_then(crate::history_import::reader);
    let imported = |s: Stored| store.as_ref().filter(|c| crate::history_import::imported(c, s).is_some());
    for (variant, path) in crate::vrchat_accounts::vrcx_dbs() {
        let stored = variant.stored();
        let source = crate::history_import::mh_source(stored);
        if imported(stored).is_some() {
            continue;
        }
        if let Some(db) = crate::vrchat_accounts::open(&path) {
            out.push((source, vrcx_for(&db, source, account, prefix.as_deref(), since)));
        }
    }
    if let Some(dir) = crate::vrchat_accounts::vrcnext_dir() {
        let theirs = crate::vrchat_accounts::vrcnext_account(&dir);
        if imported(Stored::Vrcnext).is_none() && theirs.as_deref().is_none_or(|a| account.is_none_or(|me| me == a)) {
            if let Some(db) = crate::vrchat_accounts::open(&dir.join("VRCNData.db")) {
                out.push((Source::VrcNext, vrcnext(&db, since)));
            }
        }
    }
    if let Some(conn) = store.as_ref() {
        for stored in Stored::ALL {
            let part = crate::history_import::part(conn, stored, since);
            if !(part.stays.is_empty() && part.met.is_empty() && part.watched.is_empty() && part.worn.is_empty() && part.favorites.is_empty()) {
                out.push((crate::history_import::mh_source(stored), part));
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
             INSERT INTO cache_avatar (id, name) VALUES ('avtr_00000000-1201-4a00-8000-000000000001', 'Astrorex');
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
        assert_eq!(rooftop[0].seconds, Some(10800), "from the earliest join to the latest leave (VRCX's 20:00-23:00 holds VRCNext's 20:01-22:51)");
        assert_eq!(rooftop[0].sources, [Source::Vrcx, Source::VrcNext]);
        // The offset time is UTC midnight.
        let garden = h.stays.iter().find(|s| s.world_id == W2).unwrap();
        assert_eq!(garden.start, seconds("2026-11-26T00:00:00Z").unwrap());
        let top = top_worlds(&h, 0, 3);
        assert_eq!((top[0].world.as_str(), top[0].seconds, top[0].visits), ("Midnight Rooftop", 18000, 2));
        assert_eq!((top[1].world.as_str(), top[1].seconds), ("Sky Lounge", 2700));
        assert_eq!((top[2].world.as_str(), top[2].visits), ("Moon Garden", 2), "a visit still under way (no length yet) counts as a visit");
        // Kira: VRCX's 10 000 s (20:13:20-23:00) and VRCNext's 9 300 s (20:05-22:40) of the same evening are one meeting
        // over their union, 20:05-23:00.
        let people = top_people(&h, 0, 5);
        assert_eq!((people[0].name.as_str(), people[0].seconds, people[0].meets), ("Kira", 10500, 1));
        assert_eq!((people[1].name.as_str(), people[1].meets), ("Moth", 2));
        // Play time: overlaps once; the visit under way has no length.
        assert_eq!(play_time(&h, 0), (10800 + 7200 + 1800 + 2700, 1));
        // What was watched with Kira; with Moth (VRCNext's video in the Sky Lounge).
        assert_eq!(watched_with(&h, KIRA, 0).iter().map(|w| w.url.as_str()).collect::<Vec<_>>(), ["https://youtu.be/abc"]);
        assert_eq!(watched_with(&h, MOTH, 0).iter().map(|w| w.url.as_str()).collect::<Vec<_>>(), ["https://youtu.be/xyz"]);
        assert_eq!(last_visit(&h, "rooftop").map(|s| s.start), seconds("2026-11-25T20:00:00Z"));
        assert_eq!(top_avatars(&h, 0, 3)[0].name, "Astrorex");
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

        // Merging VRCX + VRCX-0 deduplicates the Nov 20 Rooftop stay over both spans: 20:00:00 to 23:03:30 (11 010 s).
        let h = merge(vec![(Source::Vrcx, vrcx(&vrcx_db(), Some(&p), since)), (Source::Vrcx0, v0)]);
        let rooftop: Vec<&Stay> = h.stays.iter().filter(|s| s.world_id == W1).collect();
        assert_eq!(rooftop.len(), 2);
        assert_eq!(rooftop[0].seconds, Some(11010));
        assert_eq!(rooftop[0].sources, [Source::Vrcx, Source::Vrcx0]);
    }
    fn stay(world: &str, instance: &str, start: i64, seconds: Option<i64>, source: Source) -> Stay {
        Stay { world_id: world.into(), world: String::new(), instance: instance.into(), start, seconds, sources: vec![source] }
    }

    fn met(user: &str, start: i64, seconds: i64, source: Source) -> Met {
        Met { user_id: user.into(), name: String::new(), start, seconds, source }
    }

    fn part_of(stays: Vec<Stay>, mets: Vec<Met>, watched: Vec<Watched>) -> Part {
        Part { stays, met: mets, watched, ..Part::default() }
    }

    /// Astra #11: time with a person seen by two sources over [0, 600) and [300, 900) is one meeting of 900 s (their
    /// union, not the longer alone), and a video at 750 was watched together.
    #[test]
    fn overlapping_meetings_of_two_sources_are_one_over_their_union() {
        let v = Watched { at: 750, url: "https://youtu.be/v".into(), title: String::new(), world: String::new() };
        let h = merge(vec![(Source::Vrcx, part_of(vec![], vec![met(KIRA, 0, 600, Source::Vrcx)], vec![])), (Source::VrcNext, part_of(vec![], vec![met(KIRA, 300, 600, Source::VrcNext)], vec![v]))]);
        assert_eq!(h.met.len(), 1);
        assert_eq!((h.met[0].start, h.met[0].seconds), (0, 900));
        assert_eq!(top_people(&h, 0, 5)[0].seconds, 900);
        assert_eq!(watched_with(&h, KIRA, 0).len(), 1);
    }

    /// Astra #11: two real visits of a world in two instances two minutes apart stay two, also within one source; the
    /// same visit seen by another source three minutes later is matched with the closest one only.
    #[test]
    fn two_visits_of_a_world_minutes_apart_stay_two() {
        let a = vec![stay(W1, "1", 0, Some(100), Source::Vrcx), stay(W1, "2", 120, Some(3_600), Source::Vrcx)];
        let b = vec![stay(W1, "2", 121, Some(3_600), Source::VrcNext)];
        let h = merge(vec![(Source::Vrcx, part_of(a, vec![], vec![])), (Source::VrcNext, part_of(b, vec![], vec![]))]);
        assert_eq!(h.stays.len(), 2, "{:?}", h.stays);
        assert_eq!(h.stays[1].sources, vec![Source::Vrcx, Source::VrcNext]);
        assert_eq!(top_worlds(&h, 0, 5)[0].seconds, 100 + 3_601, "the visits' union");
        // Starts 181 s apart, an hour each, one source each: two visits do not make two hours of one.
        let far = merge(vec![(Source::Vrcx, part_of(vec![stay(W2, "", 0, Some(3_600), Source::Vrcx)], vec![], vec![])), (Source::VrcNext, part_of(vec![stay(W2, "", 181, Some(3_600), Source::VrcNext)], vec![], vec![]))]);
        assert_eq!(top_worlds(&far, 0, 5)[0].seconds, play_time(&far, 0).0, "a world's time is its visits' union, as play time");
    }

    /// Astra #11: video X at 100 and 102 from two sources and Y at 101 between them: X once, Y once.
    #[test]
    fn a_video_of_two_sources_is_once_whatever_lies_between() {
        let w = |at: i64, url: &str| Watched { at, url: url.into(), title: String::new(), world: String::new() };
        let h = merge(vec![
            (Source::Vrcx, part_of(vec![], vec![], vec![w(100, "https://youtu.be/x"), w(101, "https://youtu.be/y")])),
            (Source::VrcNext, part_of(vec![], vec![], vec![w(102, "https://youtu.be/x")])),
        ]);
        let mut urls: Vec<&str> = h.watched.iter().map(|w| w.url.as_str()).collect();
        urls.sort();
        assert_eq!(urls, vec!["https://youtu.be/x", "https://youtu.be/y"]);
    }

    /// One source writing the same join again every 10 s for 10 minutes (VRCNext did, on one day of a real database) is
    /// one visit; the result is the same whatever order the sources come in.
    #[test]
    fn a_join_written_again_and_again_is_one_visit_in_any_order() {
        let mut again: Vec<Stay> = (0..60).map(|k| stay(W1, "5", 1 + k * 10, Some(3), Source::VrcNext)).collect();
        again.push(stay(W1, "5", 0, None, Source::VrcNext));
        let vrcx = part_of(vec![stay(W1, "5", 0, Some(605), Source::Vrcx), stay(W3, "", 900, None, Source::Vrcx)], vec![], vec![]);
        let a = merge(vec![(Source::Vrcx, vrcx.clone()), (Source::VrcNext, part_of(again.clone(), vec![], vec![]))]);
        again.reverse();
        let b = merge(vec![(Source::VrcNext, part_of(again, vec![], vec![])), (Source::Vrcx, vrcx)]);
        assert_eq!(a.stays.len(), 2, "{:?}", a.stays);
        assert_eq!(a.stays[0].seconds, Some(605));
        assert_eq!(a.stays, b.stays);
    }

    /// The real databases: VRCNext wrote a join again in the middle of a visit VRCX recorded whole, minutes after its start
    /// and with no length: the same visit (one is never in one instance twice at once), whatever the order.
    #[test]
    fn a_join_written_again_inside_a_visit_is_that_visit() {
        let vrcx = part_of(vec![stay(W1, "7", 0, Some(3_600), Source::Vrcx), stay(W1, "8", 3_700, Some(600), Source::Vrcx)], vec![], vec![]);
        let mut next = vec![stay(W1, "7", 1, Some(3_598), Source::VrcNext), stay(W1, "7", 1_800, None, Source::VrcNext), stay(W1, "7", 2_400, None, Source::VrcNext)];
        let a = merge(vec![(Source::Vrcx, vrcx.clone()), (Source::VrcNext, part_of(next.clone(), vec![], vec![]))]);
        next.reverse();
        let b = merge(vec![(Source::VrcNext, part_of(next, vec![], vec![])), (Source::Vrcx, vrcx)]);
        assert_eq!(a.stays.len(), 2, "the other instance is another visit: {:?}", a.stays);
        assert_eq!((a.stays[0].start, a.stays[0].seconds), (0, Some(3_600)));
        assert_eq!(a.stays, b.stays);
    }

    #[test]
    fn overlapping_recordings_a_half_hour_apart_are_one_stay_and_meeting() {
        let src=Source::App;
        let h=merge(vec![(src,part_of(vec![stay(W1,"1",0,Some(3000),src),stay(W1,"1",1800,Some(2200),src)],
            vec![met(KIRA,0,3000,src),met(KIRA,1800,2200,src)],vec![]))]);
        assert_eq!(h.stays.len(),1);
        assert_eq!(h.stays[0].seconds,Some(4000));
        assert_eq!(h.met.len(),1);
        assert_eq!(h.met[0].seconds,4000);
    }

    /// [`things_of_one_key`] as it was until 10WH: each record looked for its own among all the earlier ones. The measure of what must not change.
    fn as_before(recs: &[Rec], sorted: &[usize], cross: i64, overlap: bool) -> Vec<Vec<usize>> {
        // 1. One source's repeats, in time order.
        struct Unit {
            members: Vec<usize>,
            source: Source,
            instance: String,
            start: i64,
            reach: i64,
            end: Option<i64>,
        }
        let mut units: Vec<Unit> = Vec::new();
        for &k in sorted {
            let r = &recs[k];
            let reach = r.end.unwrap_or(r.start).max(r.start);
            let open = units.iter_mut().rev().find(|u| u.source == r.source && instances_agree(&u.instance, &r.instance) && r.start <= u.reach + REJOIN);
            match open {
                Some(u) => {
                    u.members.push(k);
                    u.reach = u.reach.max(reach);
                    u.end = match (u.end, r.end) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    };
                    if u.instance.is_empty() {
                        u.instance = r.instance.clone();
                    }
                }
                None => units.push(Unit { members: vec![k], source: r.source, instance: r.instance.clone(), start: r.start, reach, end: r.end }),
            }
        }
        // 2. Across sources: candidate pairs, closest first.
        let mut pairs: Vec<(i64, i64, usize, usize)> = Vec::new();
        for a in 0..units.len() {
            for b in a + 1..units.len() {
                let (x, y) = (&units[a], &units[b]);
                if y.start > x.reach.max(x.start + cross) + cross {
                    break;
                }
                if x.source == y.source || !instances_agree(&x.instance, &y.instance) {
                    continue;
                }
                let near = (y.start - x.start).abs() <= cross;
                let overlapping = overlap && y.start < x.reach && x.start < y.reach;
                if near || overlapping {
                    let end_gap = match (x.end, y.end) {
                        (Some(p), Some(q)) => (p - q).abs(),
                        _ => 0,
                    };
                    pairs.push(((y.start - x.start).abs() + end_gap, x.start.min(y.start), a, b));
                }
            }
        }
        pairs.sort();
        let mut root: Vec<usize> = (0..units.len()).collect();
        fn find(root: &mut [usize], mut i: usize) -> usize {
            while root[i] != i {
                root[i] = root[root[i]];
                i = root[i];
            }
            i
        }
        let mut sources: Vec<Vec<Source>> = units.iter().map(|u| vec![u.source]).collect();
        for (_, _, a, b) in pairs {
            let (ra, rb) = (find(&mut root, a), find(&mut root, b));
            if ra == rb || sources[ra].iter().any(|s| sources[rb].contains(s)) {
                continue;
            }
            let (keep, gone) = (ra.min(rb), ra.max(rb));
            root[gone] = keep;
            let moved = std::mem::take(&mut sources[gone]);
            sources[keep].extend(moved);
        }
        // (start, reach, instance, members) of each thing so far.
        let mut groups: BTreeMap<usize, (i64, i64, String, Vec<usize>)> = BTreeMap::new();
        for (u, unit) in units.iter().enumerate() {
            let r = find(&mut root, u);
            let g = groups.entry(r).or_insert_with(|| (unit.start, unit.reach, String::new(), Vec::new()));
            g.0 = g.0.min(unit.start);
            g.1 = g.1.max(unit.reach);
            if g.2.is_empty() {
                g.2 = unit.instance.clone();
            }
            g.3.extend(unit.members.iter().copied());
        }
        // 3. A thing that begins inside another of the same instance (both known), while that one lasts: one is never in one
        //    instance twice at once, so it is that visit (a join a recorder wrote again in the middle of it).
        let mut things: Vec<(i64, i64, String, Vec<usize>)> = groups.into_values().collect();
        things.sort_by(|a, b| (a.0, &a.3).cmp(&(b.0, &b.3)));
        let mut out: Vec<(i64, i64, String, Vec<usize>)> = Vec::new();
        for t in things {
            let host = out.iter_mut().rev().find(|o| !t.2.is_empty() && o.2 == t.2 && t.0 <= o.1 + REJOIN);
            match host {
                Some(o) => {
                    o.1 = o.1.max(t.1);
                    o.3.extend(t.3);
                }
                None => out.push(t),
            }
        }
        out.into_iter().map(|t| t.3).collect()
    }

    /// Made-up records of one thing, crowded so that everything meets: several sources over the same visits, unknown instances among known ones,
    /// ends that are missing, before the begin (a clock set back) or very late, and many begins at the same second.
    fn crowd(next: &mut impl FnMut(i64) -> i64) -> Vec<Rec> {
        let sources = [Source::App, Source::Vrcx, Source::Vrcx0, Source::VrcNext, Source::Other(crate::history_store::Source::Timeline)];
        let (many, over, instances, kinds) = (1 + next(40), [30, 400, 3_000, 40_000][next(4) as usize], 1 + next(4), 1 + next(5));
        let mut at = 0;
        let mut recs: Vec<Rec> = Vec::new();
        for _ in 0..many {
            // Often the very second of the one before, or [`REJOIN`] or [`SAME_START`] from it, one more or less.
            at = match next(6) {
                0 => at,
                1 => at + REJOIN - 1 + next(3),
                2 => at + SAME_START - 1 + next(3),
                _ => next(over),
            };
            let length = match next(8) {
                0 | 1 => None,
                2 => Some(0),
                3 => Some(-next(500)),
                4 => Some(next(20_000)),
                _ => Some(next(600)),
            };
            let instance = next(instances + 1);
            recs.push(Rec {
                key: W1.into(),
                instance: if instance == 0 { String::new() } else { instance.to_string() },
                start: at,
                end: length.map(|l| at + l),
                source: sources[next(kinds) as usize],
            });
            // The begin of the next is often counted from the end of this one.
            if let (Some(l), 0) = (length, next(3)) {
                at += l;
            }
        }
        recs
    }

    #[test]
    fn looking_among_the_open_ones_alone_changes_no_visit() {
        let mut seed = 1241_u64;
        let mut next = move |below: i64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as i64
        };
        let (mut joined, mut apart) = (0, 0);
        for round in 0..20_000 {
            let recs = crowd(&mut next);
            let mut sorted: Vec<usize> = (0..recs.len()).collect();
            sorted.sort_by(|&a, &b| {
                let (x, y) = (&recs[a], &recs[b]);
                (x.start, x.source, x.end, &x.instance).cmp(&(y.start, y.source, y.end, &y.instance))
            });
            for (cross, overlap) in [(SAME_START, false), (SAME_START, true), (SAME_PLAY, false)] {
                let now = things_of_one_key(&recs, &sorted, cross, overlap);
                let said = || recs.iter().map(|r| format!("{} {:?} {:?} {:?}", r.start, r.end, r.source, r.instance)).collect::<Vec<_>>();
                assert_eq!(now, as_before(&recs, &sorted, cross, overlap), "round {round}, {cross} {overlap}: {:#?}", said());
                joined += recs.len() - now.len();
                apart += now.len() - 1;
            }
        }
        assert!(joined > 100_000 && apart > 100_000, "the made-up histories hold both: {joined} joined, {apart} apart");
    }
}

