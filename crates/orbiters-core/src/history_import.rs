//! Home's "Import database" (batch 1214, owner: "auto-detect if the user has VRCX, VRCNext or VRCX-0 … show an 'Import
//! database' card for each of them"): one press puts what a recorder kept on this computer into the account's own history
//! ([`crate::history_store`]), after which the app never opens that recorder's database again for what was imported. Its
//! folder is still looked at, so that a database that grew a lot since is offered again.
//!
//! What is imported, for the account the app follows (VRCX's tables of that account, VRCX-0's rows of its owner, VRCNext's
//! file of that account), each row tagged with the recorder it came from:
//! - friends' online time and when the recorder watched (the activity heatmap): [`crate::presence_history`]'s readers;
//! - the owner's visits, time with people, videos played, avatars worn and favourite worlds (N4N0's answers about the
//!   owner's own history): [`crate::my_history`]'s readers;
//! - where each person was seen, and the instances shared with them (Social's history of a person): [`crate::social`]'s;
//! - the avatars worn with what the recorders knew of them (Public Avatars' "You wore"): [`crate::avatar_history`]'s.
//!
//! The same readers the app used on the recorders' files read them once here, so what a feature shows after an import is
//! what it showed before (tests compare both). Two recorders' copies of the same row are kept once (VRCX-0 continues
//! VRCX's database: most rows are the same), each recorder's bit set on it. Writing is in transactions of [`BATCH`] rows;
//! the count done is kept with each, so that a stopped import goes on where it was; writing a row twice changes nothing.
//! Never sent anywhere; the recorder's database is opened read only (or copied, with room, when its app holds it).

use crate::app_log::Word;
use crate::avatar_search::PublicAvatar;
use crate::foreign::{self, choice::{Choice, Time, PLACES}, No};
use crate::history_store::{self as hs, Source};
use crate::my_history as mh;
use crate::presence_history as ph;
use crate::social;
use crate::vrchat_accounts;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Rows written in one transaction.
pub const BATCH: usize = if cfg!(test) { 250 } else { 5_000 };
/// A database offered again after its import once it is this much larger (a quarter more).
pub const GREW_NOTABLY: f64 = 1.25;
/// Free space kept on the history's drive beyond what an import may write (AGENTS.md: never fill a disk).
pub const KEEP_FREE: u64 = 1 << 30;

pub(crate) fn mh_source(src: Source) -> mh::Source {
    match src {
        Source::Vrcx => mh::Source::Vrcx,
        Source::Vrcx0 => mh::Source::Vrcx0,
        Source::Vrcnext => mh::Source::VrcNext,
        Source::N4n0 => mh::Source::App,
        _ => mh::Source::Other(src),
    }
}

pub(crate) fn seen_of(src: Source) -> social::Seen {
    match src {
        Source::Vrcx => social::Seen::Vrcx,
        Source::Vrcx0 => social::Seen::Vrcx0,
        Source::Vrcnext => social::Seen::VrcNext,
        _ => social::Seen::Other(src),
    }
}

/// The recorder's name as its app says it.
pub fn app_name(src: Source) -> &'static str {
    match src {
        Source::Vrcx => "VRCX",       // i18n: not shown (an app's name)
        Source::Vrcx0 => "VRCX-0",    // i18n: not shown (an app's name)
        Source::Vrcnext => "VRCNext", // i18n: not shown (an app's name)
        Source::N4n0 => "Orbiters - N4N0", // i18n: not shown (an app's name)
        Source::Vrcx0Nanashi => "VRCX-0-Nanashi", // i18n: not shown (an app's name)
        Source::Vrcm => "VRCM", // i18n: not shown (an app's name)
        Source::Vrcaa => "VRCAA", // i18n: not shown (an app's name)
        Source::ActivityTools => "VRChatActivityTools", // i18n: not shown (an app's name)
        Source::Timeline => "VRCTimeline", // i18n: not shown (an app's name)
        Source::Albums => "VRChat Albums", // i18n: not shown (an app's name)
        Source::PhotoN => "VRC PhotoN", // i18n: not shown (an app's name)
    }
}

/// What a recorder's database holds, said on its card before anything is imported.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preview {
    /// Unix seconds of its first and last row (0: none).
    pub first_at: i64,
    pub last_at: i64,
    /// Friends it saw come and go.
    pub people: u64,
    /// The owner's visits of worlds (as many as the import brings).
    pub visits: u64,
    /// Rows of the tables imported.
    pub rows: u64,
    /// The database's size with its write-ahead log.
    pub bytes: u64,
    /// Meetings its tool wrote without an id, which stay out.
    pub nameless: u64,
    /// Entries that do not say whose they are, which stay out.
    pub unsaid: u64,
    /// Nothing of it can be imported, and why.
    pub refused: Option<No>,
}

/// What an import put in the store: kept in `meta`, said on the card when it is done.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Imported {
    /// When it finished (Unix seconds).
    pub at: i64,
    pub first_at: i64,
    pub last_at: i64,
    /// Friends whose online time came in.
    pub people: u64,
    /// The owner's visits of worlds.
    pub visits: u64,
    /// Rows read from the recorder (all kinds).
    pub rows: u64,
    /// The recorder's database size then: offered again once it grew [`GREW_NOTABLY`].
    pub bytes: u64,
    pub millis: u64,
    /// Meetings its tool wrote without an id, which stayed out.
    pub nameless: u64,
    /// Entries that do not say whose they are, which stayed out.
    pub unsaid: u64,
}

/// Why an import stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// Not enough free space: the bytes it needs on the history's drive.
    NoRoom(u64),
    /// Its database could not be opened (or copied: the reason).
    Unreadable(&'static str),
    /// The history could not be written.
    Store,
    /// Asked to stop (the app quits): what was written stays, the next import goes on from there.
    Stopped,
    /// Nothing of this file is imported, and why.
    Refused(No),
}

/// The recorders of `account` on this computer: those kept up with, and those only imported.
pub fn here(account: &str) -> Vec<(Source, std::path::PathBuf)> {
    let mut out = hs::detected(account);
    out.extend(foreign::found());
    out
}

/// A database's size with its write-ahead log.
pub fn size_with_wal(path: &Path) -> u64 {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    [path.to_path_buf(), std::path::PathBuf::from(wal)].iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum()
}

fn scalar(db: &Connection, sql: &str) -> Option<i64> {
    db.query_row(sql, [], |r| r.get::<_, Option<i64>>(0)).ok().flatten()
}

fn text_at(db: &Connection, sql: &str) -> Option<i64> {
    db.query_row(sql, [], |r| r.get::<_, Option<String>>(0)).ok().flatten().and_then(|t| crate::launcher_feed::seconds(&t))
}

/// What the database at `path` holds for `account`: a few counts and its earliest and latest times (the tools' rows are
/// not in time order: VRCNext keeps what it took over from VRCX after its own).
pub fn preview(src: Source, path: &Path, account: &str) -> Option<Preview> {
    if src.import_only() {
        return None;
    }
    let db = vrchat_accounts::open_in_place(path).or_else(|| vrchat_accounts::open_copy_with_room(path).ok())?;
    let mut p = Preview { bytes: size_with_wal(path), ..Preview::default() };
    let mut times = Vec::new();
    match src {
        Source::Vrcnext => {
            p.people = scalar(&db, "SELECT COUNT(DISTINCT friend_id) FROM friend_events WHERE type IN ('friend_online', 'friend_offline')").unwrap_or(0) as u64; // i18n: not shown (SQL)
            p.visits = scalar(&db, "SELECT COUNT(*) FROM events WHERE type = 'instance_join'").unwrap_or(0) as u64; // i18n: not shown (SQL)
            for table in ["friend_events", "events", "event_players"] {
                p.rows += scalar(&db, &format!("SELECT COUNT(*) FROM {table}")).unwrap_or(0) as u64; // i18n: not shown (SQL)
            }
            times.extend(text_at(&db, "SELECT MIN(timestamp) FROM friend_events")); // i18n: not shown (SQL)
            times.extend(text_at(&db, "SELECT MIN(timestamp) FROM events")); // i18n: not shown (SQL)
            times.extend(text_at(&db, "SELECT MAX(timestamp) FROM friend_events")); // i18n: not shown (SQL)
            times.extend(text_at(&db, "SELECT MAX(timestamp) FROM events")); // i18n: not shown (SQL)
        }
        _ => {
            let prefix = vrchat_accounts::vrcx_table_prefix(account);
            if !prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
                return None;
            }
            let feed = format!("\"{prefix}_feed_online_offline\"");
            p.people = scalar(&db, &format!("SELECT COUNT(DISTINCT user_id) FROM {feed}")).unwrap_or(0) as u64; // i18n: not shown (SQL)
            // The owner's own visits: VRCX-0 keeps several accounts' in one table (`owner_id`), as `my_history` reads them.
            // Only stays in a world, as the import keeps them (not the rows of travelling or of being offline).
            let owner = if vrchat_accounts::table_has_column(&db, "gamelog_location", "owner_id") {
                match vrchat_accounts::vrcx_owner_row_id(&db, account) {
                    Some(id) => format!(" AND owner_id IN (0, {id})"), // i18n: not shown (SQL)
                    None => " AND owner_id = 0".to_string(), // i18n: not shown (SQL)
                }
            } else {
                String::new()
            };
            p.visits = scalar(&db, &format!("SELECT COUNT(*) FROM gamelog_location WHERE world_id LIKE 'wrld_%'{owner}")).unwrap_or(0) as u64; // i18n: not shown (SQL)
            for table in [feed.clone(), format!("\"{prefix}_feed_gps\""), "gamelog_location".into(), "gamelog_join_leave".into()] {
                p.rows += scalar(&db, &format!("SELECT COUNT(*) FROM {table}")).unwrap_or(0) as u64; // i18n: not shown (SQL)
            }
            for table in [feed, "gamelog_location".into()] {
                times.extend(text_at(&db, &format!("SELECT MIN(created_at) FROM {table}"))); // i18n: not shown (SQL)
                times.extend(text_at(&db, &format!("SELECT MAX(created_at) FROM {table}"))); // i18n: not shown (SQL)
            }
        }
    }
    p.first_at = times.iter().copied().min().unwrap_or(0);
    p.last_at = times.iter().copied().max().unwrap_or(0);
    Some(p)
}

/// The free space an import of a database of `bytes` wants on the history's drive: what it may write (with the
/// write-ahead log; a quarter of the recorder's database is far above the tenth measured) and [`KEEP_FREE`] kept.
pub fn needed(bytes: u64) -> u64 {
    bytes / 4 + KEEP_FREE
}

/// What was imported from `src` into this history, if it was.
pub fn imported(conn: &Connection, src: Source) -> Option<Imported> {
    hs::meta(conn, &format!("imported:{}", src.key())).and_then(|v| serde_json::from_str(&v).ok())
}

/// The names of the recorders whose bit is set in `others` (`presence_history::Sources`, `social::Read`).
pub fn names_of(others: u32) -> impl Iterator<Item = &'static str> {
    Source::ALL.into_iter().filter(move |s| others & 1 << *s as i64 != 0).map(app_name)
}

/// Whether `src`'s database (now `bytes` large) is to be offered: never imported, or grown a lot since.
pub fn to_offer(conn: &Connection, src: Source, bytes: u64) -> bool {
    imported(conn, src).is_none_or(|i| bytes as f64 > i.bytes as f64 * GREW_NOTABLY)
}

/// One kind of row to write, in the order an import writes them (its count done is kept: a stopped import resumes).
#[derive(Debug)]
pub(crate) enum Row {
    Stay(mh::Stay),
    Met(mh::Met),
    Watched(mh::Watched),
    Wore(mh::Wore),
    Favorite(mh::Favorite),
    Place(String, social::Visit),
    Avatar(i64, PublicAvatar),
    AvatarDetails(PublicAvatar),
}

/// Everything read from one recorder for one account.
struct Read {
    presence: ph::ExternalAll,
    rows: Vec<Row>,
}

fn read(db: &Connection, src: Source, account: &str, now: i64) -> Read {
    let prefix = vrchat_accounts::vrcx_table_prefix(account);
    let presence = match src {
        Source::Vrcnext => ph::derive_vrcnext_all(db, now),
        _ => ph::derive_vrcx_all(db, Some(account), &prefix, now),
    };
    let part = match src {
        Source::Vrcnext => mh::vrcnext(db, 0),
        _ => mh::vrcx_for(db, mh_source(src), Some(account), Some(&prefix), 0),
    };
    let places = match src {
        Source::Vrcnext => social::vrcnext_places_all(db),
        _ => social::vrcx_places_all(db, Some(account), &prefix, seen_of(src)),
    };
    let (worn, details) = match src {
        Source::Vrcnext => (Vec::new(), crate::avatar_history::vrcnext_all(db)),
        _ => (crate::avatar_history::vrcx_all(db, account, app_name(src)), Vec::new()),
    };
    let mut rows = Vec::new();
    rows.extend(part.stays.into_iter().map(Row::Stay));
    rows.extend(part.met.into_iter().map(Row::Met));
    rows.extend(part.watched.into_iter().map(Row::Watched));
    rows.extend(part.worn.into_iter().map(Row::Wore));
    rows.extend(part.favorites.into_iter().map(Row::Favorite));
    rows.extend(places.into_iter().map(|(p, v)| Row::Place(p, v)));
    rows.extend(worn.into_iter().map(|(at, a)| Row::Avatar(at, a)));
    rows.extend(details.into_iter().map(Row::AvatarDetails));
    Read { presence, rows }
}

pub(crate) fn put(tx: &rusqlite::Transaction<'_>, row: &Row, src: Source) -> rusqlite::Result<()> {
    // The recorder's own row of the thing: a later read of it corrects it (a length learnt since, a name), and never
    // touches another recorder's row. A read that knows less (no length, no name) keeps what an earlier one knew; a video's
    // title and world are always the recorder's own (a store repaired from version 2 had them from another recorder).
    let s = src as i64;
    match row {
        Row::Stay(st) => tx.prepare_cached(
            "INSERT INTO stays (start_at, world, source, seconds, name, instance) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (start_at, world, source) DO UPDATE SET seconds = CASE WHEN excluded.seconds >= 0 THEN excluded.seconds ELSE seconds END, name = CASE WHEN excluded.name = '' THEN name ELSE excluded.name END, instance = CASE WHEN excluded.instance = '' THEN instance ELSE excluded.instance END", // i18n: not shown (SQL)
        )?.execute(params![st.start, st.world_id, s, st.seconds.unwrap_or(-1), st.world, st.instance]).map(drop),
        Row::Met(m) => {
            let user = hs::user_idx(tx, &m.user_id)?;
            tx.prepare_cached(
                "INSERT INTO met (user_idx, start_at, source, seconds, name) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (user_idx, start_at, source) DO UPDATE SET seconds = excluded.seconds, name = CASE WHEN excluded.name = '' THEN name ELSE excluded.name END", // i18n: not shown (SQL)
            )?.execute(params![user, m.start, s, m.seconds, m.name]).map(drop)
        }
        Row::Watched(w) => tx.prepare_cached(
            "INSERT INTO watched (at, url, source, title, world) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (at, url, source) DO UPDATE SET title = excluded.title, world = excluded.world", // i18n: not shown (SQL)
        )?.execute(params![w.at, w.url, s, w.title, w.world]).map(drop),
        Row::Wore(w) => tx.prepare_cached(
            "INSERT INTO worn (avatar, at, source, seconds, name) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (avatar, at, source) DO UPDATE SET seconds = CASE WHEN excluded.seconds >= 0 THEN excluded.seconds ELSE seconds END, name = CASE WHEN excluded.name = '' THEN name ELSE excluded.name END", // i18n: not shown (SQL)
        )?.execute(params![w.avatar_id, w.at, s, w.seconds.unwrap_or(-1), w.name]).map(drop),
        Row::Favorite(f) => tx.prepare_cached(
            "INSERT INTO favorites (world, list, source, name) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (world, list, source) DO UPDATE SET name = CASE WHEN excluded.name = '' THEN name ELSE excluded.name END", // i18n: not shown (SQL)
        )?.execute(params![f.world_id, f.list, s, f.world]).map(drop),
        Row::Place(person, v) => {
            let user = hs::user_idx(tx, person)?;
            tx.prepare_cached(
                "INSERT INTO places (user_idx, at, together, location, source, world_name) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (user_idx, at, together, location, source) DO UPDATE SET world_name = CASE WHEN excluded.world_name = '' THEN world_name ELSE excluded.world_name END", // i18n: not shown (SQL)
            )?.execute(params![user, v.at, v.together, format!("{}:{}", v.place.world_id, v.place.instance_id), s, v.place.world_name]).map(drop)
        }
        Row::Avatar(at, a) => put_avatar(tx, src, 0, *at, a),
        Row::AvatarDetails(a) => put_avatar(tx, src, 1, 0, a),
    }
}

fn put_avatar(tx: &rusqlite::Transaction<'_>, src: Source, kind: i64, at: i64, a: &PublicAvatar) -> rusqlite::Result<()> {
    let data = serde_json::to_string(a).unwrap_or_default();
    tx.prepare_cached(
        "INSERT INTO avatars (id, source, kind, at, data) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (id, source, kind) DO UPDATE SET at = max(at, excluded.at), data = excluded.data", // i18n: not shown (SQL)
    )?
    .execute(params![a.id, src as i64, kind, at, data])
    .map(drop)
}

/// The columns the readers ask of each table of `src`'s database, when the table is there (a recorder that never had a
/// table has none of its rows; one whose table lacks a column would be read as if it had none): the import's (`whole`)
/// or the presence pass's. A name that begins with `_` follows the account's prefix.
fn required(src: Source, whole: bool) -> Vec<(&'static str, &'static [&'static str])> {
    if !whole {
        return match src {
            Source::Vrcnext => vec![("friend_events", &["timestamp", "friend_id", "type"][..]), ("events", &["timestamp", "left_at", "type"][..])],
            _ => vec![
                ("_feed_online_offline", &["user_id", "created_at", "type"][..]),
                ("_feed_gps", &["user_id", "created_at"][..]),
                ("_feed_status", &["user_id", "created_at"][..]),
                ("_feed_avatar", &["user_id", "created_at"][..]),
                ("_feed_bio", &["user_id", "created_at"][..]),
                ("gamelog_location", &["created_at", "time"][..]),
                ("gamelog_join_leave", &["created_at", "type", "user_id", "time"][..]),
            ],
        };
    }
    match src {
        Source::Vrcnext => vec![
            ("friend_events", &["timestamp", "friend_id", "type", "location", "world_name"][..]),
            ("events", &["id", "timestamp", "left_at", "world_id", "world_name", "type", "message"][..]),
            ("event_players", &["event_id", "user_id", "display_name", "joined_at", "left_at"][..]),
            ("local_fav_items", &["entity_id", "group_name", "name", "kind"][..]),
            ("avatar_tracking", &["avatar_id"][..]),
        ],
        _ => vec![
            ("_feed_online_offline", &["user_id", "created_at", "type"][..]),
            ("_feed_gps", &["user_id", "created_at", "location", "world_name"][..]),
            ("_feed_status", &["user_id", "created_at"][..]),
            ("_feed_avatar", &["user_id", "created_at"][..]),
            ("_feed_bio", &["user_id", "created_at"][..]),
            // (How long each was worn, `time`, came to VRCX's table later: without it that alone is not known.)
            ("_avatar_history", &["avatar_id", "created_at"][..]),
            ("gamelog_location", &["created_at", "location", "world_id", "world_name", "time"][..]),
            ("gamelog_join_leave", &["created_at", "type", "display_name", "location", "user_id", "time"][..]),
            ("gamelog_video_play", &["created_at", "video_url", "video_name", "location"][..]),
            ("favorite_world", &["world_id", "group_name"][..]),
            ("cache_world", &["id", "name"][..]),
            ("cache_avatar", &["id", "name"][..]),
            ("vrcx0_favorite_item", &["entity_id", "group_id"][..]),
            ("vrcx0_favorite_group", &["id", "name", "kind", "owner_id"][..]),
        ],
    }
}

/// Whether every table of `src`'s database that is there has the columns the readers ask (the import's: `whole`) and
/// reads to its end.
pub(crate) fn complete(db: &Connection, src: Source, account: &str, whole: bool) -> Result<(), &'static str> {
    let prefix = vrchat_accounts::vrcx_table_prefix(account);
    if src != Source::Vrcnext && !prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("not an account's database"); // i18n: not shown (the log)
    }
    for (name, columns) in required(src, whole) {
        let table = if name.starts_with('_') { format!("{prefix}{name}") } else { name.to_string() };
        if !ph::has_table(db, &table).map_err(|_| "its tables could not be listed")? { // i18n: not shown (the log)
            continue;
        }
        if let Some(column) = columns.iter().find(|c| !vrchat_accounts::table_has_column(db, &table, c)) {
            // (Both are the recorder's own names; the account's part of the table's stays out.)
            crate::log_warn!("history: {tool}'s table {name} has no column {column}", tool = Word(src.key()), name = Word(name), column = Word(column)); // i18n: not shown (the log)
            return Err("a table lacks a column"); // i18n: not shown (the log)
        }
        // Every page of the table, as the readers will go through them (a damaged one fails here).
        let scan = format!("SELECT count(*) FROM \"{table}\" WHERE coalesce(length({}), 0) >= 0", columns[0]); // i18n: not shown (SQL)
        if db.query_row(&scan, [], |r| r.get::<_, i64>(0)).is_err() {
            return Err("a table could not be read"); // i18n: not shown (the log)
        }
    }
    Ok(())
}

/// Runs `f` over `db` as one snapshot: what an app writes meanwhile is either all seen or not at all.
pub(crate) fn in_one_read<T>(db: &Connection, f: impl FnOnce() -> Result<T, &'static str>) -> Result<T, &'static str> {
    db.execute_batch("BEGIN;").map_err(|_| "busy")?; // i18n: not shown (SQL)
    // The snapshot starts with the first read.
    let got = match db.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)) { // i18n: not shown (SQL)
        Ok(_) => f(),
        Err(_) => Err("busy"), // i18n: not shown (the log)
    };
    let _ = db.execute_batch("COMMIT;"); // i18n: not shown (SQL)
    got
}

/// Everything an import takes from the database, read whole and as one snapshot, or why not.
fn read_whole(db: &Connection, src: Source, account: &str, now: i64, bytes: u64) -> Result<(Preview, Read), &'static str> {
    in_one_read(db, || {
        complete(db, src, account, true)?;
        let preview = preview_of(db, src, account, bytes);
        let got = read(db, src, account, now);
        if got.presence.incomplete {
            return Err("a table could not be read"); // i18n: not shown (the log)
        }
        Ok((preview, got))
    })
}

/// Whether an import of `src` was stopped part way (the app quit): it goes on by itself at the next start.
pub fn unfinished(conn: &Connection, src: Source) -> bool {
    hs::meta(conn, &format!("import_run:{}", src.key())).is_some_and(|v| !v.is_empty())
}

/// Imports `src`'s database at `path` for `account` into its history `conn`: everything the app's features read from it.
/// `progress(done, total)` after each transaction; `stop` makes it leave between two (what was written stays).
pub fn import(conn: &mut Connection, account: &str, src: Source, path: &Path, now: i64, stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Imported, Failed> {
    let t0 = std::time::Instant::now();
    let bytes = size_with_wal(path);
    let needed = needed(bytes);
    let folder = conn.path().map(Path::new).and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
    if crate::disk::free_space(&folder).is_some_and(|free| free < needed) {
        return Err(Failed::NoRoom(needed));
    }
    let db = match vrchat_accounts::open_in_place(path) {
        Some(db) => db,
        None => vrchat_accounts::open_copy_with_room(path).map_err(Failed::Unreadable)?,
    };
    let (preview, got) = read_whole(&db, src, account, now, bytes).map_err(Failed::Unreadable)?;
    drop(db);
    if stop.load(Ordering::Relaxed) {
        return Err(Failed::Stopped);
    }
    let mut got = got;
    // The rows in an order that depends on their content only (some readers give theirs in a hash map's order), and a
    // digest of that content with the presence: a stopped run goes on only over the very same rows (Astra #4), else it
    // starts again (writing a row twice changes nothing).
    let sig = in_order(&mut got);
    let total = got.rows.len() as u64 + 1;
    let run_key = format!("import_run:{}", src.key());
    let mut done = hs::meta(conn, &run_key)
        .and_then(|v| v.split_once(' ').filter(|(s, _)| *s == sig).and_then(|(_, d)| d.parse::<usize>().ok()))
        .unwrap_or(0)
        .min(got.rows.len());
    if done == 0 {
        // Marked as under way before anything is written: an app quit from here on goes on by itself at the next start,
        // and the background pass leaves this recorder alone meanwhile (Astra #5).
        hs::set_meta(conn, &run_key, &format!("{sig} 0")).map_err(|_| Failed::Store)?;
    }
    // The presence of this read, also when going on (it writes only what differs from what the store holds).
    hs::apply_external(conn, account, src, &got.presence, now).map_err(|_| Failed::Store)?;
    progress(done as u64 + 1, total);
    while done < got.rows.len() {
        if stop.load(Ordering::Relaxed) {
            return Err(Failed::Stopped);
        }
        let end = (done + BATCH).min(got.rows.len());
        // Immediate: the writer's lock is taken first, so a batch never fails half way on another writer's commit.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|_| Failed::Store)?;
        let _holds = crate::history_store::holds("an import"); // i18n: not shown (the log)
        for row in &got.rows[done..end] {
            put(&tx, row, src).map_err(|_| Failed::Store)?;
        }
        tx.execute("INSERT INTO meta (key, val) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET val = excluded.val", params![run_key, format!("{sig} {end}")]) // i18n: not shown (SQL)
            .map_err(|_| Failed::Store)?;
        tx.commit().map_err(|_| Failed::Store)?;
        done = end;
        progress(done as u64 + 1, total);
    }
    let visits = got.rows.iter().filter(|r| matches!(r, Row::Stay(_))).count() as u64;
    let imported = Imported {
        at: now,
        first_at: preview.first_at,
        last_at: preview.last_at,
        people: got.presence.people.len() as u64,
        visits,
        rows: total - 1,
        bytes,
        millis: t0.elapsed().as_millis() as u64,
        ..Imported::default()
    };
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|_| Failed::Store)?;
    let _holds = crate::history_store::holds("the end of an import"); // i18n: not shown (the log)
    // Favourites are a list as it is now, not a history: what the recorder no longer lists goes (Astra #11).
    let listed: std::collections::HashSet<(&str, &str)> = got.rows.iter().filter_map(|r| match r { Row::Favorite(f) => Some((f.world_id.as_str(), f.list.as_str())), _ => None }).collect();
    let gone: Vec<(String, String)> = {
        let mut q = tx.prepare("SELECT world, list FROM favorites WHERE source = ?1").map_err(|_| Failed::Store)?; // i18n: not shown (SQL)
        let rows = q.query_map([src as i64], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|_| Failed::Store)?;
        rows.flatten().filter(|(w, l)| !listed.contains(&(w.as_str(), l.as_str()))).collect()
    };
    for (w, l) in gone {
        tx.execute("DELETE FROM favorites WHERE world = ?1 AND list = ?2 AND source = ?3", params![w, l, src as i64]).map_err(|_| Failed::Store)?; // i18n: not shown (SQL)
    }
    for (key, val) in [(format!("imported:{}", src.key()), serde_json::to_string(&imported).unwrap_or_default()), (run_key, String::new())] {
        tx.execute("INSERT INTO meta (key, val) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET val = excluded.val", params![key, val]) // i18n: not shown (SQL)
            .map_err(|_| Failed::Store)?;
    }
    tx.commit().map_err(|_| Failed::Store)?;
    Ok(imported)
}

/// Puts `got`'s rows in an order that depends only on what they are, and gives a digest of them (the presence is written
/// again by every run: it holds stretches that end now).
fn in_order(got: &mut Read) -> String {
    use std::hash::{Hash, Hasher};
    let kind = |r: &Row| match r {
        Row::Stay(_) => 0u8,
        Row::Met(_) => 1,
        Row::Watched(_) => 2,
        Row::Wore(_) => 3,
        Row::Favorite(_) => 4,
        Row::Place(..) => 5,
        Row::Avatar(..) => 6,
        Row::AvatarDetails(_) => 7,
    };
    let mut keyed: Vec<(u8, String, Row)> = std::mem::take(&mut got.rows).into_iter().map(|r| (kind(&r), format!("{r:?}"), r)).collect();
    keyed.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    // A fixed-key hasher: the same rows give the same digest in every run of the same build.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (k, text, _) in &keyed {
        k.hash(&mut h);
        text.hash(&mut h);
    }
    got.rows = keyed.into_iter().map(|(_, _, r)| r).collect();
    format!("{:016x}-{}", h.finish(), got.rows.len())
}

fn preview_of(db: &Connection, src: Source, account: &str, bytes: u64) -> Preview {
    // The same counts as the card's, from the database already open.
    let mut p = Preview { bytes, ..Preview::default() };
    let at = |sql: &str| text_at(db, sql);
    let times: Vec<i64> = match src {
        Source::Vrcnext => [at("SELECT MIN(timestamp) FROM friend_events"), at("SELECT MIN(timestamp) FROM events"), at("SELECT MAX(timestamp) FROM friend_events"), at("SELECT MAX(timestamp) FROM events")] // i18n: not shown (SQL)
            .into_iter()
            .flatten()
            .collect(),
        _ => {
            let prefix = vrchat_accounts::vrcx_table_prefix(account);
            let feed = format!("\"{prefix}_feed_online_offline\"");
            [feed, "gamelog_location".to_string()]
                .iter()
                .filter(|_| prefix.chars().all(|c| c.is_ascii_alphanumeric()))
                .flat_map(|t| [at(&format!("SELECT MIN(created_at) FROM {t}")), at(&format!("SELECT MAX(created_at) FROM {t}"))]) // i18n: not shown (SQL)
                .flatten()
                .collect()
        }
    };
    p.first_at = times.iter().copied().min().unwrap_or(0);
    p.last_at = times.iter().copied().max().unwrap_or(0);
    p
}

fn timeline_part(conn: &Connection, src: Source, since: i64, choice: &Choice) -> mh::Part {
    let b = src as i64;
    let s = mh_source(src);
    let mut part = mh::Part::default();
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, String>(i);
    if let Ok(mut q) = conn.prepare("SELECT world, name, start_at, seconds, instance FROM stays WHERE source = ?1 AND start_at >= ?2") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map(params![b, since], |r| Ok(mh::Stay { world_id: text(r, 0)?, world: text(r, 1)?, instance: text(r, 4)?, start: r.get(2)?, seconds: Some(r.get::<_, i64>(3)?).filter(|v| *v >= 0), sources: vec![s] })) {
            part.stays.extend(rows.flatten().filter(|s| choice.visit(b, &s.world_id, s.start)));
        }
    }
    if let Ok(mut q) = conn.prepare("SELECT at, url, title, world FROM watched WHERE source = ?1 AND at >= ?2") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map(params![b, since], |r| Ok(mh::Watched { at: r.get(0)?, url: text(r, 1)?, title: text(r, 2)?, world: text(r, 3)? })) {
            part.watched.extend(rows.flatten().filter(|w| choice.video(b, w.at, &w.world)));
        }
    }
    part
}

/// Read-only History view. Avoid loading the much larger player and presence
/// tables, and never write account data into the computer-wide JSON files.
#[derive(Default)]
pub struct Timeline {
    pub stays: Vec<mh::Stay>,
    pub videos: Vec<crate::video_history::Played>,
}

pub fn timeline(conn: &Connection) -> Timeline {
    let choice = Choice::of(conn);
    let history = mh::merge(Source::ALL.into_iter().map(|src| (mh_source(src), timeline_part(conn, src, 0, &choice))).collect());
    let videos = history.watched.into_iter().filter(|w| crate::video_history::openable(&w.url)).map(|w| {
        let i = history.stays.partition_point(|s| s.start <= w.at);
        let stay = i.checked_sub(1).map(|i| &history.stays[i]).filter(|s| {
            w.at - s.start <= s.seconds.unwrap_or(3 * 3600) && (w.world.is_empty() || w.world == s.world || w.world == s.world_id)
        });
        crate::video_history::Played {
            url: w.url, title: (!w.title.is_empty()).then_some(w.title), channel: None,
            first: w.at as u64, last: w.at as u64, plays: 1, looked_up: true,
            world_id: stay.map(|s| s.world_id.clone()), world: (!w.world.is_empty()).then_some(w.world),
        }
    }).collect();
    Timeline { stays: history.stays, videos }
}

/// A mark of all that [`timeline`] is made of: every row of `stays` and `watched`, whole ([`Choice`] reads the first alone). Whoever wrote a row
/// (the recorder, an import, its removal, device sync, a program of another version), another content is another mark. None: it could not be read.
fn timeline_mark(conn: &Connection) -> Option<u64> {
    use rusqlite::types::ValueRef;
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for sql in ["SELECT start_at, world, source, seconds, name, instance FROM stays", "SELECT at, url, source, title, world FROM watched"] { // i18n: not shown (SQL)
        let mut q = conn.prepare(sql).ok()?;
        let columns = q.column_count();
        let mut rows = q.query([]).ok()?;
        let mut n = 0_u64;
        while let Some(r) = rows.next().ok()? {
            for i in 0..columns {
                match r.get_ref(i).ok()? {
                    ValueRef::Null => h.write_u8(0),
                    ValueRef::Integer(v) => h.write_i64(v),
                    ValueRef::Real(v) => h.write_u64(v.to_bits()),
                    ValueRef::Text(v) | ValueRef::Blob(v) => {
                        h.write_usize(v.len());
                        h.write(v);
                    }
                }
            }
            n += 1;
        }
        h.write_u64(n);
    }
    Some(h.finish())
}

/// The timeline, unless it is the one `had` is the mark of (then only the mark comes back). The history's file changes at least every 30 s
/// while friends come and go, and almost never in what the timeline shows. Both are of one moment: one read transaction.
pub fn timeline_unless(conn: &Connection, had: Option<u64>) -> (Option<u64>, Option<Timeline>) {
    let _one = conn.unchecked_transaction();
    let mark = timeline_mark(conn);
    let same = mark.is_some() && mark == had;
    (mark, (!same).then(|| timeline(conn)))
}

/// What the history holds of `src` for the owner's own history ([`mh::read_local`] after an import), since `since`.
pub fn part(conn: &Connection, src: Source, since: i64) -> mh::Part {
    let choice = if src.import_only() { Choice::of(conn) } else { Choice::default() };
    let b = src as i64;
    let s = mh_source(src);
    let mut part = timeline_part(conn, src, since, &choice);
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, String>(i);
    let places = if src.import_only() { PLACES } else { "''" };
    let mut met: Vec<(mh::Met, String)> = Vec::new();
    if let Ok(mut q) = conn.prepare(&format!("SELECT u.vrc_id, m.name, m.start_at, m.seconds, {places} FROM met m JOIN users u ON u.id = m.user_idx WHERE m.source = ?1 AND m.start_at >= ?2")) { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map(params![b, since], |r| Ok((mh::Met { user_id: text(r, 0)?, name: text(r, 1)?, start: r.get(2)?, seconds: r.get(3)?, source: s }, text(r, 4)?))) {
            met.extend(rows.flatten());
        }
    }
    if src.import_only() {
        met.sort_by(|(a, _), (b, _)| (&a.user_id, a.start).cmp(&(&b.user_id, b.start)));
        for of in met.chunk_by(|a, b| a.0.user_id == b.0.user_id) {
            let times: Vec<Time> = of.iter().map(|(m, places)| Time { at: m.start, secs: m.seconds, places: Some(places) }).collect();
            part.met.extend(of.iter().zip(choice.times(b, &times)).filter_map(|((m, _), secs)| Some(mh::Met { seconds: secs?, ..m.clone() })));
        }
    } else {
        part.met.extend(met.into_iter().map(|m| m.0));
    }
    if let Ok(mut q) = conn.prepare("SELECT avatar, name, at, seconds FROM worn WHERE source = ?1 AND at >= ?2 ORDER BY avatar, at") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map(params![b, since], |r| Ok(mh::Wore { avatar_id: text(r, 0)?, name: text(r, 1)?, at: r.get(2)?, seconds: Some(r.get::<_, i64>(3)?).filter(|v| *v >= 0), source: s })) {
            part.worn.extend(rows.flatten());
        }
    }
    if let Ok(mut q) = conn.prepare("SELECT world, name, list FROM favorites WHERE source = ?1") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map(params![b], |r| Ok(mh::Favorite { world_id: text(r, 0)?, world: text(r, 1)?, list: text(r, 2)?, source: s })) {
            part.favorites.extend(rows.flatten());
        }
    }
    part
}

/// Read adjacent sightings together before counting against the limit, including
/// recorder rows synced from computers where that recorder is installed.
pub(crate) fn stored_visits(conn: &Connection, src: Option<Source>, person: &str, most: usize) -> Vec<social::Visit> {
    let Some(user) = hs::find_user(conn, person) else { return Vec::new() };
    let choice = Choice::of(conn);
    let mut out: Vec<social::Visit> = Vec::new();
    let Ok(mut q) = conn.prepare_cached("SELECT at,location,world_name,together,source FROM places WHERE user_idx=?1 AND (?2 IS NULL OR source=?2) ORDER BY at DESC") else { return out }; // i18n: not shown (SQL)
    let Ok(rows) = q.query_map(params![user, src.map(|s| s as i64)], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?, r.get::<_, i64>(4)?))
    }) else { return out };
    for (at, location, world, together, source) in rows.flatten() {
        let Some(place) = crate::launcher_feed::place(&location, &world) else { continue };
        let Some(src) = Source::from_i64(source) else { continue };
        if together && !choice.seen(source, &location, at) {
            continue;
        }
        let seen = match (src, together) {
            (Source::N4n0, true) => social::Seen::Met,
            (Source::N4n0, false) => social::Seen::List,
            _ => seen_of(src),
        };
        let v = social::Visit { at, place, together, seen };
        if let Some(last) = out.last_mut().filter(|last| social::same_visit(last, &v)) {
            social::combine_visit(last, &v);
        } else if out.len() == most {
            break;
        } else {
            out.push(v);
        }
    }
    out
}

/// Where `person` was seen and the instances shared with them, as `src` recorded it ([`social::local_history`] after an
/// import): the newest `most` of each, as the recorder was read.
pub fn places(conn: &Connection, src: Source, person: &str, most: usize) -> Vec<social::Visit> {
    if src == Source::N4n0 || conn.table_exists(None, "device_changes").unwrap_or(false) {
        return stored_visits(conn, Some(src), person, most);
    }
    let Some(user) = hs::find_user(conn, person) else { return Vec::new() };
    let mut out = Vec::new();
    for together in [false, true] {
        let Ok(mut q) = conn.prepare_cached("SELECT at, location, world_name FROM places WHERE user_idx = ?1 AND together = ?2 AND source = ?3 ORDER BY at DESC LIMIT ?4") else { continue }; // i18n: not shown (SQL)
        let Ok(rows) = q.query_map(params![user, together, src as i64, most as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))) else { continue };
        for (at, location, world) in rows.flatten() {
            if let Some(place) = crate::launcher_feed::place(&location, &world) {
                // N4N0's own: the friends list said it, or they were in the person's own instance.
                let seen = match (src, together) {
                    (Source::N4n0, true) => social::Seen::Met,
                    (Source::N4n0, false) => social::Seen::List,
                    _ => seen_of(src),
                };
                out.push(social::Visit { at, place, together, seen });
            }
        }
    }
    out
}

/// The avatars `src` saw worn, with when ([`crate::avatar_history`] after an import), newest first.
pub fn avatars_worn(conn: &Connection, src: Source) -> Vec<(i64, PublicAvatar)> {
    let Ok(mut q) = conn.prepare("SELECT at, data FROM avatars WHERE source = ?1 AND kind = 0 ORDER BY at DESC, id") else { return Vec::new() }; // i18n: not shown (SQL)
    let Ok(rows) = q.query_map([src as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) else { return Vec::new() };
    rows.flatten().filter_map(|(at, data)| Some((at, serde_json::from_str(&data).ok()?))).collect()
}

/// What `src` knew of these avatars (VRCNext's platforms, ranks and tags), by id.
pub fn avatar_details(conn: &Connection, src: Source, ids: &[String]) -> HashMap<String, PublicAvatar> {
    let mut out = HashMap::new();
    let Ok(mut q) = conn.prepare("SELECT data FROM avatars WHERE id = ?1 AND source = ?2 AND kind = 1") else { return out }; // i18n: not shown (SQL)
    for id in ids {
        if let Some(a) = q.query_row(params![id, src as i64], |r| r.get::<_, String>(0)).ok().and_then(|d| serde_json::from_str::<PublicAvatar>(&d).ok()) {
            out.insert(id.clone(), a);
        }
    }
    out
}

/// The account's history opened to read, when it has one: what was imported (each reader asks [`imported`] for each
/// recorder) and what N4N0 recorded by itself ([`crate::history_live`]; Astra W1: a history without any import was
/// never read).
pub fn reader(account: &str) -> Option<Connection> {
    reader_at(&hs::file(account))
}

/// [`reader`] for the history at `path`.
pub fn reader_at(path: &Path) -> Option<Connection> {
    hs::open_reader(path)
}

#[cfg(test)]
mod tests;
