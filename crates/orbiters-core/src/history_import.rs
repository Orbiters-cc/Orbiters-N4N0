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

use crate::avatar_search::PublicAvatar;
use crate::history_store::{self as hs, Source};
use crate::my_history as mh;
use crate::presence_history as ph;
use crate::social;
use crate::foreign::{self, No};
use crate::vrchat_accounts::{self, ReadOnlyDb};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Rows written in one transaction.
pub const BATCH: usize = 5_000;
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

/// A file the person picked, of a tool that is only imported.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picked {
    pub path: PathBuf,
    /// They said it is this account's, when nothing in it does.
    pub mine: bool,
    /// Its import was cut short and goes on: with the very same content, or not at all.
    pub again: bool,
}

/// How far the import of a picked file came. Beside the marker of the tool's own database (`import_run:`), which is another file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Cut {
    /// What was read, for this account ([`in_order`]), and how many rows of it are in.
    sig: String,
    done: usize,
    /// None any more: the file was gone or another, which is said until one is picked.
    file: Option<Picked>,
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

impl From<No> for Failed {
    fn from(no: No) -> Failed {
        match no {
            No::Stopped => Failed::Stopped,
            No::Space(needed) => Failed::NoRoom(needed),
            no => Failed::Refused(no),
        }
    }
}

/// The recorders of `account` on this computer: those kept up with, and those only imported.
pub fn here(account: &str) -> Vec<(Source, std::path::PathBuf)> {
    let mut out = hs::detected(account);
    out.extend(crate::foreign::found());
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
pub fn preview(src: Source, path: &Path, account: &str, stop: &AtomicBool) -> Option<Preview> {
    let p = Preview { bytes: size_with_wal(path), ..Preview::default() };
    if src.import_only() {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let of = foreign::Of { path, account, mine: false, now, offset: &ph::local_offsets(now) };
        let got = foreign::read(of, stop, |taken| {
            if taken.source != src {
                return Err(No::Unknown);
            }
            let p = Preview { nameless: taken.nameless, unsaid: taken.unsaid, ..p.clone() };
            counted(&taken.db, src, account, p).ok_or(No::Unreadable)
        });
        return match got {
            // It may be read the next time.
            Err(No::Unreadable | No::Space(_) | No::Stopped) => None,
            Err(no) => Some(Preview { refused: Some(no), ..p }),
            Ok(p) => Some(p),
        };
    }
    let db = vrchat_accounts::open_in_place(path).or_else(|| vrchat_accounts::open_copy_with_room(path).ok())?;
    counted(&db, src, account, p)
}

fn counted(db: &Connection, src: Source, account: &str, mut p: Preview) -> Option<Preview> {
    let mut times = Vec::new();
    match src {
        Source::Vrcnext => {
            p.people = scalar(db, "SELECT COUNT(DISTINCT friend_id) FROM friend_events WHERE type IN ('friend_online', 'friend_offline')").unwrap_or(0) as u64; // i18n: not shown (SQL)
            p.visits = scalar(db, "SELECT COUNT(*) FROM events WHERE type = 'instance_join'").unwrap_or(0) as u64; // i18n: not shown (SQL)
            for table in ["friend_events", "events", "event_players"] {
                p.rows += scalar(db, &format!("SELECT COUNT(*) FROM {table}")).unwrap_or(0) as u64; // i18n: not shown (SQL)
            }
            times.extend(text_at(db, "SELECT MIN(timestamp) FROM friend_events")); // i18n: not shown (SQL)
            times.extend(text_at(db, "SELECT MIN(timestamp) FROM events")); // i18n: not shown (SQL)
            times.extend(text_at(db, "SELECT MAX(timestamp) FROM friend_events")); // i18n: not shown (SQL)
            times.extend(text_at(db, "SELECT MAX(timestamp) FROM events")); // i18n: not shown (SQL)
        }
        _ => {
            let prefix = vrchat_accounts::vrcx_table_prefix(account);
            if !prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
                return None;
            }
            let feed = format!("\"{prefix}_feed_online_offline\"");
            p.people = scalar(db, &format!("SELECT COUNT(DISTINCT user_id) FROM {feed}")).unwrap_or(0) as u64; // i18n: not shown (SQL)
            // The owner's own visits: VRCX-0 keeps several accounts' in one table (`owner_id`), as `my_history` reads them.
            // Only stays in a world, as the import keeps them (not the rows of travelling or of being offline).
            let owner = if vrchat_accounts::table_has_column(db, "gamelog_location", "owner_id") {
                match vrchat_accounts::vrcx_owner_row_id(db, account) {
                    Some(id) => format!(" AND owner_id IN (0, {id})"), // i18n: not shown (SQL)
                    None => " AND owner_id = 0".to_string(), // i18n: not shown (SQL)
                }
            } else {
                String::new()
            };
            p.visits = scalar(db, &format!("SELECT COUNT(*) FROM gamelog_location WHERE world_id LIKE 'wrld_%'{owner}")).unwrap_or(0) as u64; // i18n: not shown (SQL)
            for table in [feed.clone(), format!("\"{prefix}_feed_gps\""), "gamelog_location".into(), "gamelog_join_leave".into()] {
                p.rows += scalar(db, &format!("SELECT COUNT(*) FROM {table}")).unwrap_or(0) as u64; // i18n: not shown (SQL)
            }
            for table in [feed, "gamelog_location".into()] {
                times.extend(text_at(db, &format!("SELECT MIN(created_at) FROM {table}"))); // i18n: not shown (SQL)
                times.extend(text_at(db, &format!("SELECT MAX(created_at) FROM {table}"))); // i18n: not shown (SQL)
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
/// or the presence pass's.
fn required(src: Source, prefix: &str, whole: bool) -> Vec<(String, &'static [&'static str])> {
    if !whole {
        return match src {
            Source::Vrcnext => vec![("friend_events".into(), &["timestamp", "friend_id", "type"][..]), ("events".into(), &["timestamp", "left_at", "type"][..])],
            _ => vec![
                (format!("{prefix}_feed_online_offline"), &["user_id", "created_at", "type"][..]),
                (format!("{prefix}_feed_gps"), &["user_id", "created_at"][..]),
                (format!("{prefix}_feed_status"), &["user_id", "created_at"][..]),
                (format!("{prefix}_feed_avatar"), &["user_id", "created_at"][..]),
                (format!("{prefix}_feed_bio"), &["user_id", "created_at"][..]),
                ("gamelog_location".into(), &["created_at", "time"][..]),
                ("gamelog_join_leave".into(), &["created_at", "type", "user_id", "time"][..]),
            ],
        };
    }
    match src {
        Source::Vrcnext => vec![
            ("friend_events".into(), &["timestamp", "friend_id", "type", "location", "world_name"][..]),
            ("events".into(), &["id", "timestamp", "left_at", "world_id", "world_name", "type", "message"][..]),
            ("event_players".into(), &["event_id", "user_id", "display_name", "joined_at", "left_at"][..]),
            ("local_fav_items".into(), &["entity_id", "group_name", "name", "kind"][..]),
            ("avatar_tracking".into(), &["avatar_id"][..]),
        ],
        _ => vec![
            (format!("{prefix}_feed_online_offline"), &["user_id", "created_at", "type"][..]),
            (format!("{prefix}_feed_gps"), &["user_id", "created_at", "location", "world_name"][..]),
            (format!("{prefix}_feed_status"), &["user_id", "created_at"][..]),
            (format!("{prefix}_feed_avatar"), &["user_id", "created_at"][..]),
            (format!("{prefix}_feed_bio"), &["user_id", "created_at"][..]),
            (format!("{prefix}_avatar_history"), &["avatar_id", "created_at", "time"][..]),
            ("gamelog_location".into(), &["created_at", "location", "world_id", "world_name", "time"][..]),
            ("gamelog_join_leave".into(), &["created_at", "type", "display_name", "location", "user_id", "time"][..]),
            ("gamelog_video_play".into(), &["created_at", "video_url", "video_name", "location"][..]),
            ("favorite_world".into(), &["world_id", "group_name"][..]),
            ("cache_world".into(), &["id", "name"][..]),
            ("cache_avatar".into(), &["id", "name"][..]),
            ("vrcx0_favorite_item".into(), &["entity_id", "group_id"][..]),
            ("vrcx0_favorite_group".into(), &["id", "name", "kind", "owner_id"][..]),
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
    for (table, columns) in required(src, &prefix, whole) {
        if !ph::has_table(db, &table).map_err(|_| "its tables could not be listed")? { // i18n: not shown (the log)
            continue;
        }
        if !columns.iter().all(|c| vrchat_accounts::table_has_column(db, &table, c)) {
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
    if src.import_only() {
        let from = Where::Tool(src, path);
        return import_foreign(conn, account, from, now, stop, &ph::local_offsets(now), progress).map(|(_, imported)| imported);
    }
    room(conn, path)?;
    let db = match vrchat_accounts::open_in_place(path) {
        Some(db) => db,
        None => vrchat_accounts::open_copy_with_room(path).map_err(Failed::Unreadable)?,
    };
    take_in(conn, account, src, db, size_with_wal(path), now, stop, progress)
}

/// Imports a file the person picked, of a tool that is only imported: which one its tables say. As often as wanted: only what is new comes in.
pub fn import_file(conn: &mut Connection, account: &str, file: &Picked, now: i64, stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<(Source, Imported), Failed> {
    import_foreign(conn, account, Where::Picked(file), now, stop, &ph::local_offsets(now), progress)
}

/// Where the database of a tool that is only imported is from.
#[derive(Clone, Copy)]
pub(crate) enum Where<'a> {
    /// The tool's own place: of this tool, or nothing.
    Tool(Source, &'a Path),
    Picked(&'a Picked),
}

fn cut_key(src: Source) -> String {
    format!("import_file:{}", src.key())
}

fn cut(conn: &Connection, src: Source) -> Option<Cut> {
    hs::meta(conn, &cut_key(src)).and_then(|v| serde_json::from_str(&v).ok())
}

/// The picked files whose import was cut short (the app quit), to go on with; and whether there was one whose file was gone, so that the person has to
/// pick it again.
pub fn interrupted(conn: &Connection) -> (Vec<Picked>, bool) {
    let cuts: Vec<Cut> = Source::ALL.into_iter().filter(|s| s.import_only()).filter_map(|s| cut(conn, s)).collect();
    let gone = cuts.iter().any(|c| c.file.is_none());
    (cuts.into_iter().filter_map(|c| c.file).map(|f| Picked { again: true, ..f }).collect(), gone)
}

pub(crate) fn import_foreign(conn: &mut Connection, account: &str, from: Where, now: i64, stop: &AtomicBool, offset: &dyn Fn(i64) -> i32, progress: &mut dyn FnMut(u64, u64)) -> Result<(Source, Imported), Failed> {
    let t0 = std::time::Instant::now();
    let (path, mine) = match from {
        Where::Tool(_, path) => (path, false),
        Where::Picked(file) => (file.path.as_path(), file.mine),
    };
    let before: Vec<(Source, Cut)> = Source::ALL.into_iter().filter_map(|s| cut(conn, s).map(|c| (s, c))).collect();
    let goes_on = match from {
        Where::Picked(file) if file.again => {
            let Some(cut) = before.iter().find(|(_, c)| c.file.as_ref().is_some_and(|f| f.path == file.path)) else { return Err(Failed::Stopped) };
            Some(cut)
        }
        Where::Picked(_) => {
            // One is picked: what was said of another that was gone is done with.
            for (src, _) in before.iter().filter(|(_, c)| c.file.is_none()) {
                hs::set_meta(conn, &cut_key(*src), "").map_err(|_| Failed::Store)?;
            }
            None
        }
        Where::Tool(..) => None,
    };
    let gone = |conn: &Connection| match goes_on {
        Some((src, _)) => {
            let _ = hs::set_meta(conn, &cut_key(*src), &serde_json::to_string(&Cut::default()).unwrap_or_default());
            Failed::Refused(No::Gone)
        }
        None => Failed::Refused(No::Unreadable),
    };
    if goes_on.is_some() && !path.is_file() {
        return Err(gone(conn));
    }
    room(conn, path)?;
    let bytes = size_with_wal(path);
    let got = foreign::read(foreign::Of { path, account, mine, now, offset }, stop, |taken| {
        if matches!(from, Where::Tool(src, _) if src != taken.source) {
            return Err(No::Unknown);
        }
        let (nameless, unsaid) = (taken.nameless, taken.unsaid);
        let whole = read_whole(&taken.db, taken.source, account, now, bytes).map_err(|why| {
            crate::log_warn!("history: what was made of a file could not be read ({why})", why = why); // i18n: not shown (the log)
            No::Unreadable
        })?;
        let (preview, mut read) = whole;
        let sig = in_order(&mut read);
        Ok((taken.source, Whole { preview: Preview { nameless, unsaid, ..preview }, read, sig }))
    });
    let (source, whole) = match got {
        Ok(got) => got,
        // The same file would be read as it was the first time.
        Err(no) if goes_on.is_some() && !matches!(no, No::Stopped | No::Space(_) | No::Unreadable) => return Err(gone(conn)),
        Err(no) => return Err(no.into()),
    };
    if goes_on.is_some_and(|(src, cut)| *src != source || cut.sig != whole.sig) {
        return Err(gone(conn));
    }
    let picked = match from {
        Where::Picked(file) => Some(Picked { again: false, ..file.clone() }),
        Where::Tool(..) => None,
    };
    let imported = keep(conn, account, source, whole, picked, t0, now, stop, progress)?;
    Ok((source, imported))
}

/// Whether the history's drive has the room an import of the database at `path` wants.
fn room(conn: &Connection, path: &Path) -> Result<(), Failed> {
    let needed = needed(size_with_wal(path));
    let folder = conn.path().map(Path::new).and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
    if crate::disk::free_space(&folder).is_some_and(|free| free < needed) {
        return Err(Failed::NoRoom(needed));
    }
    Ok(())
}

/// Puts what the open database `db` (`bytes` large) holds into the history.
#[allow(clippy::too_many_arguments)]
fn take_in(conn: &mut Connection, account: &str, src: Source, db: ReadOnlyDb, bytes: u64, now: i64, stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Imported, Failed> {
    let t0 = std::time::Instant::now();
    let (preview, mut read) = read_whole(&db, src, account, now, bytes).map_err(Failed::Unreadable)?;
    drop(db);
    let sig = in_order(&mut read);
    keep(conn, account, src, Whole { preview, read, sig }, None, t0, now, stop, progress)
}

/// All that was read from a recorder's database. `read`'s rows are in an order that depends on their content only (some readers give theirs in a hash
/// map's order), and `sig` is a digest of that content: a stopped run goes on only over the very same rows (Astra #4), else it
/// starts again (writing a row twice changes nothing).
struct Whole {
    preview: Preview,
    read: Read,
    sig: String,
}

/// Writes what was read into the history (`picked`: from this file, not from the tool's own database).
#[allow(clippy::too_many_arguments)]
fn keep(conn: &mut Connection, account: &str, src: Source, whole: Whole, picked: Option<Picked>, t0: std::time::Instant, now: i64, stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Imported, Failed> {
    if stop.load(Ordering::Relaxed) {
        return Err(Failed::Stopped);
    }
    let Whole { preview, read: got, sig } = whole;
    let total = got.rows.len() as u64 + 1;
    let run_key = if picked.is_some() { cut_key(src) } else { format!("import_run:{}", src.key()) };
    let so_far = |done: usize| match &picked {
        Some(file) => serde_json::to_string(&Cut { sig: sig.clone(), done, file: Some(file.clone()) }).unwrap_or_default(),
        None => format!("{sig} {done}"),
    };
    let was = if picked.is_some() {
        cut(conn, src).filter(|c| c.sig == sig).map(|c| c.done)
    } else {
        hs::meta(conn, &run_key).and_then(|v| v.split_once(' ').filter(|(s, _)| *s == sig).and_then(|(_, d)| d.parse::<usize>().ok()))
    };
    let mut done = was.unwrap_or(0).min(got.rows.len());
    if done == 0 {
        // Marked as under way before anything is written: an app quit from here on goes on by itself at the next start,
        // and the background pass leaves this recorder alone meanwhile (Astra #5).
        hs::set_meta(conn, &run_key, &so_far(0)).map_err(|_| Failed::Store)?;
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
        for row in &got.rows[done..end] {
            put(&tx, row, src).map_err(|_| Failed::Store)?;
        }
        tx.execute("INSERT INTO meta (key, val) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET val = excluded.val", params![run_key, so_far(end)]) // i18n: not shown (SQL)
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
        bytes: preview.bytes,
        millis: t0.elapsed().as_millis() as u64,
        nameless: preview.nameless,
        unsaid: preview.unsaid,
    };
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|_| Failed::Store)?;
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
    // By their time, then by a digest of all they say (the texts themselves, of every row at once, are too much for a million of them). A
    // fixed-key hasher: the same rows give the same digest in every run of the same build.
    let time = |r: &Row| match r {
        Row::Stay(s) => s.start,
        Row::Met(m) => m.start,
        Row::Watched(w) => w.at,
        Row::Wore(w) => w.at,
        Row::Place(_, v) => v.at,
        Row::Avatar(at, _) => *at,
        Row::Favorite(_) | Row::AvatarDetails(_) => 0,
    };
    let mut text = String::new();
    let mut keyed: Vec<(u8, i64, u64, Row)> = std::mem::take(&mut got.rows)
        .into_iter()
        .map(|r| {
            text.clear();
            let _ = std::fmt::Write::write_fmt(&mut text, format_args!("{r:?}"));
            let mut h = std::collections::hash_map::DefaultHasher::new();
            text.hash(&mut h);
            (kind(&r), time(&r), h.finish(), r)
        })
        .collect();
    keyed.sort_unstable_by_key(|(k, at, digest, _)| (*k, *at, *digest));
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (k, at, digest, _) in &keyed {
        (k, at, digest).hash(&mut h);
    }
    got.rows = keyed.into_iter().map(|(_, _, _, r)| r).collect();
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

fn timeline_part(conn: &Connection, src: Source, since: i64) -> mh::Part {
    let b = src as i64;
    let s = mh_source(src);
    let mut part = mh::Part::default();
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, String>(i);
    if let Ok(mut q) = conn.prepare("SELECT world, name, start_at, seconds, instance FROM stays WHERE source = ?1 AND start_at >= ?2") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map(params![b, since], |r| Ok(mh::Stay { world_id: text(r, 0)?, world: text(r, 1)?, instance: text(r, 4)?, start: r.get(2)?, seconds: Some(r.get::<_, i64>(3)?).filter(|v| *v >= 0), sources: vec![s] })) {
            part.stays.extend(rows.flatten());
        }
    }
    if let Ok(mut q) = conn.prepare("SELECT at, url, title, world FROM watched WHERE source = ?1 AND at >= ?2") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map(params![b, since], |r| Ok(mh::Watched { at: r.get(0)?, url: text(r, 1)?, title: text(r, 2)?, world: text(r, 3)? })) {
            part.watched.extend(rows.flatten());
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
    let history = mh::merge(Source::ALL.into_iter().map(|src| (mh_source(src), timeline_part(conn, src, 0))).collect());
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

/// What the history holds of `src` for the owner's own history ([`mh::read_local`] after an import), since `since`.
pub fn part(conn: &Connection, src: Source, since: i64) -> mh::Part {
    let b = src as i64;
    let s = mh_source(src);
    let mut part = timeline_part(conn, src, since);
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, String>(i);
    if let Ok(mut q) = conn.prepare("SELECT u.vrc_id, m.name, m.start_at, m.seconds FROM met m JOIN users u ON u.id = m.user_idx WHERE m.source = ?1 AND m.start_at >= ?2") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map(params![b, since], |r| Ok(mh::Met { user_id: text(r, 0)?, name: text(r, 1)?, start: r.get(2)?, seconds: r.get(3)?, source: s })) {
            part.met.extend(rows.flatten());
        }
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
    let mut out: Vec<social::Visit> = Vec::new();
    let Ok(mut q) = conn.prepare_cached("SELECT at,location,world_name,together,source FROM places WHERE user_idx=?1 AND (?2 IS NULL OR source=?2) ORDER BY at DESC") else { return out }; // i18n: not shown (SQL)
    let Ok(rows) = q.query_map(params![user, src.map(|s| s as i64)], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?, r.get::<_, i64>(4)?))
    }) else { return out };
    for (at, location, world, together, source) in rows.flatten() {
        let Some(place) = crate::launcher_feed::place(&location, &world) else { continue };
        let Some(src) = Source::from_i64(source) else { continue };
        let seen = match (src, together) {
            (Source::N4n0, true) => social::Seen::Met,
            (Source::N4n0, false) => social::Seen::List,
            _ => seen_of(src),
        };
        let v = social::Visit { at, place, together, seen };
        if let Some(last) = out.last_mut().filter(|last| social::same_visit(last, &v)) {
            social::combine_visit(last, v);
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
