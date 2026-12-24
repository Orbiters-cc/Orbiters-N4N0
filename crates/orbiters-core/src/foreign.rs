//! Databases of the smaller VRChat tools, that are only imported (batch 1236, owner: "go and look for other equivalent that seem to have at least
//! a little user base and support them as well"): VRCM, VRCAA, VRChatActivityTools, VRCTimeline, VRChat Albums and VRC PhotoN. What each writes
//! and where it was read in its source: docs/other-tools-databases.md.
//!
//! [`open`] makes of such a file a temporary database with VRCX's tables, holding only what was checked, and [`crate::history_import`]
//! reads that one with the readers it has for VRCX. The rest of the app knows nothing of these tools' tables.
//!
//! **These files come from phones and from other people.** One is known by its tables, never by its name; it is opened read only, with its
//! views and triggers off, read through once before anything of it is used, and nothing in it is run. A text longer than [`LONGEST`] makes the
//! file unreadable. An id, a place, an address or a time that is not one is left out with its row.
//!
//! **Whose it is.** VRCM writes the account. VRCTimeline, VRChat Albums and VRC PhotoN write who was in each visit, the person included: a visit
//! where people are known by id and the account is not among them is another account's, and stays out. VRCAA and VRChatActivityTools
//! say nothing of it: what they hold goes to the account on show, whose name the card says.
//!
//! **Times without a zone.** VRCAA, VRChatActivityTools and VRCTimeline write the clock on the wall. They are placed with the zone of this
//! computer, by the rules it had on that day ([`Wall`]). Of the hour an autumn night has twice, the first is taken unless what was written before is
//! later than that. Who was in another zone then has these times shifted by the difference: the file says nothing about it.

use crate::history_store::Source;
use crate::other_tools::{iso, parse};
use crate::vrchat_accounts::{self as va, ReadOnlyDb};
use rusqlite::config::DbConfig;
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, ErrorCode, OpenFlags, Row};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// The longest text or blob of a row that is read; none of the columns used come near.
const LONGEST: i32 = 1 << 20;
/// The longest name kept, in characters.
const NAME: usize = 200;
/// The longest address of a video kept.
const ADDRESS: usize = 4096;
/// How long a file may take to be read: a hostile one could keep SQLite busy for good.
const PATIENCE: Duration = Duration::from_secs(20 * 60);
/// VRChat's first day (2014-01-16), before which nothing was recorded.
const FIRST_DAY: i64 = 1_389_830_400_000;
const DAY: i64 = 86_400_000;
/// A visit or a time together longer than this is a mistake of its recorder: its length is not known.
const TOO_LONG: i64 = 7 * DAY;

/// Why nothing of a file is imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum No {
    /// Not a database.
    NotOne,
    Damaged,
    /// A database of something else.
    Unknown,
    /// Of a tool that keeps people and worlds by name only: nothing in it can be told apart.
    NamesOnly,
    /// Of a tool whose database is read where it is.
    Theirs(Source),
    /// Another VRChat account's.
    OtherAccount,
    /// Known, and nothing in it.
    Nothing,
    /// The bytes free it needs.
    Space(u64),
    /// It could not be opened, or changed meanwhile.
    Unreadable,
    /// The app quits.
    Stopped,
}

impl No {
    /// The log's word for it.
    pub fn word(self) -> &'static str {
        match self {
            No::NotOne => "not a database",                // i18n: not shown (the log)
            No::Damaged => "damaged",                      // i18n: not shown (the log)
            No::Unknown => "not a known tool's",           // i18n: not shown (the log)
            No::NamesOnly => "names without ids",          // i18n: not shown (the log)
            No::Theirs(_) => "read where it is",           // i18n: not shown (the log)
            No::OtherAccount => "another account's",       // i18n: not shown (the log)
            No::Nothing => "nothing in it",                // i18n: not shown (the log)
            No::Space(_) => "not enough free space",       // i18n: not shown (the log)
            No::Unreadable => "could not be read",         // i18n: not shown (the log)
            No::Stopped => "stopped",                      // i18n: not shown (the log)
        }
    }
}

fn no(e: &rusqlite::Error) -> No {
    match e.sqlite_error_code() {
        Some(ErrorCode::NotADatabase) => No::NotOne,
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::TooBig) => No::Damaged,
        _ => No::Unreadable,
    }
}

/// What was made of a file.
pub struct Taken {
    pub source: Source,
    /// VRCX's tables, for the account asked: a database of its own that goes when this does.
    pub db: Connection,
    /// Meetings left out because the tool wrote a name and no id.
    pub nameless: u64,
}

/// Where these tools keep their databases, of those that have a place of their own: the files that are there. (VRChatActivityTools is run from
/// any folder, VRCAA's is on a phone.)
pub fn found() -> Vec<(Source, PathBuf)> {
    let (config, local) = match crate::paths::others_folders_in_roots() {
        Some(r) => (Some(r.config.clone()), Some(r.local_data.clone())),
        None => (orbiters_home::config_dir(), orbiters_home::data_local_dir()),
    };
    found_in(config.as_deref(), local.as_deref())
}

fn found_in(config: Option<&Path>, local: Option<&Path>) -> Vec<(Source, PathBuf)> {
    let vrcm = if cfg!(any(windows, target_os = "macos")) { "VRCM" } else { "vrcm" }; // i18n: not shown (a folder name)
    let places: [(Source, Option<&Path>, &str, &str); 5] = [
        (Source::Vrcm, config, vrcm, "vrcm.db"),                                 // i18n: not shown (a file name)
        (Source::Timeline, config, "VRCTimeline", "vrchat_activity.db"),         // i18n: not shown (a file name)
        (Source::Albums, config, "vrchat-albums", "db.sqlite"),                  // i18n: not shown (a file name)
        (Source::Albums, config, "VRChatAlbums", "db.sqlite"),                   // i18n: not shown (a file name)
        (Source::PhotoN, local, "vrc-photon", "library.db"),                     // i18n: not shown (a file name)
    ];
    let mut out: Vec<(Source, PathBuf)> = Vec::new();
    for (source, root, folder, file) in places {
        let Some(path) = root.map(|r| r.join(folder).join(file)).filter(|p| p.is_file()) else { continue };
        if out.iter().all(|(s, _)| *s != source) {
            out.push((source, path));
        }
    }
    out
}

/// Opens the file at `path` and makes of it what `account` can import. `offset`: this computer's distance from UTC in seconds at a time of UTC
/// (`presence_history::local_offsets`).
pub fn open(path: &Path, account: &str, now: i64, stop: &AtomicBool, offset: &dyn Fn(i64) -> i32) -> Result<Taken, No> {
    use std::io::Read as _;
    if !va::is_user_id(account) {
        return Err(No::OtherAccount);
    }
    let was = stamps(path);
    let mut head = Vec::new();
    std::fs::File::open(path).map_err(|_| No::Unreadable)?.take(16).read_to_end(&mut head).map_err(|_| No::Unreadable)?;
    if head != b"SQLite format 3\0" {
        return Err(No::NotOne);
    }
    // What is made of it lies in the temporary folder.
    let size: u64 = was.iter().flatten().map(|s| s.0).sum();
    let need = size + (1 << 30);
    if crate::disk::free_space(&std::env::temp_dir()).is_some_and(|free| free < need) {
        return Err(No::Space(need));
    }
    let db = Db::open(path)?;
    let source = db.source()?;
    let out = Out::new(account, now * 1000, stop).map_err(|e| no(&e))?;
    let mut read = Read { db: &db, out, wall: Wall { offset, last: None }, account };
    let got = match source {
        Source::Vrcm => read.vrcm(),
        Source::Vrcaa => read.vrcaa(),
        Source::ActivityTools => read.activity_tools(),
        Source::Timeline => read.timeline(),
        Source::Albums => read.albums(),
        _ => read.photon(),
    };
    let out = read.out;
    got?;
    if out.stopped() {
        return Err(No::Stopped);
    }
    // Read without a lock when nothing was beside it: a tool that wrote meanwhile may have been seen half way.
    if db.still && stamps(path) != was {
        return Err(No::Unreadable);
    }
    out.done(source)
}

/// The size and time of the file and what SQLite puts beside it.
fn stamps(path: &Path) -> [Option<(u64, Option<std::time::SystemTime>)>; 3] {
    ["", "-wal", "-journal"].map(|end| {
        let mut p = path.as_os_str().to_owned();
        p.push(end);
        std::fs::metadata(PathBuf::from(p)).ok().map(|m| (m.len(), m.modified().ok()))
    })
}

/// A foreign file, open to be read.
struct Db {
    db: ReadOnlyDb,
    /// Read as it lies: nothing is locked and nothing made beside it.
    still: bool,
    /// Its own tables (not views, not virtual ones) with their columns (not computed ones), all in lower case.
    tables: BTreeMap<String, BTreeSet<String>>,
}

impl Db {
    fn open(path: &Path) -> Result<Db, No> {
        // With no log and no journal beside it the file is whole by itself.
        let still = stamps(path)[1..].iter().all(Option::is_none);
        let uri = va::sqlite_uri(path, still);
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI;
        let there = Connection::open_with_flags(uri, flags).and_then(|c| guarded(&c).map(|()| c)).map(ReadOnlyDb::from);
        let db = match there {
            Ok(db) => db,
            Err(e) if matches!(no(&e), No::NotOne | No::Damaged) => return Err(no(&e)),
            // Its log cannot be read where it is (a folder that is only readable, a tool that holds it): a copy can.
            Err(_) => {
                let db = va::open_copy_with_room(path).map_err(|_| No::Unreadable)?;
                guarded(&db).map_err(|e| no(&e))?;
                db
            }
        };
        let whole: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0)).map_err(|e| no(&e))?; // i18n: not shown (SQL)
        if whole != "ok" {
            return Err(No::Damaged);
        }
        db.set_limit(Limit::SQLITE_LIMIT_LENGTH, LONGEST).map_err(|e| no(&e))?;
        // All of it as of one moment, also when its tool goes on writing.
        db.execute_batch("BEGIN").map_err(|e| no(&e))?; // i18n: not shown (SQL)
        let mut tables: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        {
            let mut q = db
                .prepare("SELECT lower(m.name), lower(c.name) FROM sqlite_schema m, pragma_table_xinfo(m.name) c WHERE m.type = 'table' AND upper(m.sql) GLOB 'CREATE TABLE*' AND c.hidden = 0") // i18n: not shown (SQL)
                .map_err(|e| no(&e))?;
            let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| no(&e))?;
            for row in rows {
                let (table, column) = row.map_err(|_| No::Damaged)?;
                tables.entry(table).or_default().insert(column);
            }
        }
        Ok(Db { db, still, tables })
    }

    fn has(&self, table: &str, columns: &[&str]) -> bool {
        self.tables.get(&table.to_ascii_lowercase()).is_some_and(|t| columns.iter().all(|c| t.contains(&c.to_ascii_lowercase())))
    }

    /// The column where the table has it (an older version may not).
    fn column(&self, table: &str, column: &str) -> String {
        if self.has(table, &[column]) { format!("\"{column}\"") } else { "NULL".into() } // i18n: not shown (SQL)
    }

    /// Whose the database is, by its tables.
    fn source(&self) -> Result<Source, No> {
        let known: [(Source, &[(&str, &[&str])]); 7] = [
            (Source::Vrcm, &[("vrcm_statistics", &["owner_user_id", "version"])]), // i18n: not shown (SQL)
            (Source::Vrcm, &[("friend_activity_events", &["ownerUserId", "friendUserId", "displayName", "type", "occurredAtMillis"]), ("friend_activity_sessions", &["ownerUserId", "friendUserId", "displayName", "startedAtMillis", "endedAtMillis", "durationMillis"])]), // i18n: not shown (SQL)
            (Source::Vrcaa, &[("feed", &["type", "feedId", "friendId", "friendName", "worldId", "feedTimestamp"])]), // i18n: not shown (SQL)
            (Source::ActivityTools, &[("ActivityLogs", &["ID", "ActivityType", "Timestamp", "UserName", "WorldID", "WorldName"])]), // i18n: not shown (SQL)
            (Source::Timeline, &[("WorldVisits", &["Id", "WorldId", "WorldName", "InstanceId", "JoinedAt", "LeftAt"]), ("PlayerSessions", &["WorldVisitId", "DisplayName", "UserId", "JoinedAt", "LeftAt"])]), // i18n: not shown (SQL)
            (Source::Albums, &[("VRChatWorldJoinLogModels", &["worldId", "worldName", "worldInstanceId", "joinDateTime"]), ("VRChatPlayerJoinLogModels", &["playerId", "playerName", "joinDateTime"]), ("VRChatPlayerLeaveLogModels", &["playerId", "playerName", "leaveDateTime"])]), // i18n: not shown (SQL)
            (Source::PhotoN, &[("sessions", &["id", "started_at", "ended_at", "world_id", "instance_id"]), ("session_players", &["session_id", "user_id", "display_name", "joined_at", "left_at"]), ("worlds", &["id", "world_id", "name"])]), // i18n: not shown (SQL)
        ];
        if let Some((source, _)) = known.iter().find(|(_, tables)| tables.iter().all(|(t, c)| self.has(t, c))) {
            return Ok(*source);
        }
        // VRCToolBox and the one before it, VRC Memory Archive, VRCLogAnalyzer.
        let names: [&[(&str, &[&str])]; 4] = [
            &[("WorldVisits", &["WorldName", "VisitTime"])],                                              // i18n: not shown (SQL)
            &[("USER_ACTIVITY", &[]), ("WORLD_VISIT", &[])],                                              // i18n: not shown (SQL)
            &[("visits", &["world_name", "entry_time"]), ("player_events", &[])],                         // i18n: not shown (SQL)
            &[("WorldVisitHistory", &[]), ("UserEncounterHistory", &[])],                                 // i18n: not shown (SQL)
        ];
        if names.iter().any(|tables| tables.iter().all(|(t, c)| self.has(t, c))) {
            return Err(No::NamesOnly);
        }
        if self.has("configs", &["key", "value"]) && self.has("gamelog_location", &["created_at", "location"]) {
            let source = match (self.has("owners", &["user_id"]), va::in_seconds(&self.db)) {
                (_, true) => Source::Vrcx0Nanashi,
                (true, _) => Source::Vrcx0,
                _ => Source::Vrcx,
            };
            return Err(No::Theirs(source));
        }
        if self.has("friend_events", &["friend_id", "timestamp"]) && self.has("event_players", &["event_id", "user_id"]) {
            return Err(No::Theirs(Source::Vrcnext));
        }
        Err(No::Unknown)
    }
}

/// Nothing of the file's own is run, and nothing in it is trusted.
fn guarded(db: &Connection) -> rusqlite::Result<()> {
    db.busy_timeout(Duration::from_millis(500))?;
    for (what, on) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false),
    ] {
        db.set_db_config(what, on)?;
    }
    for (limit, most) in [(Limit::SQLITE_LIMIT_ATTACHED, 0), (Limit::SQLITE_LIMIT_EXPR_DEPTH, 100), (Limit::SQLITE_LIMIT_COLUMN, 500), (Limit::SQLITE_LIMIT_TRIGGER_DEPTH, 1)] {
        db.set_limit(limit, most)?;
    }
    let until = Instant::now() + PATIENCE;
    db.progress_handler(100_000, Some(move || Instant::now() > until))?;
    db.execute_batch("PRAGMA query_only = ON; PRAGMA cell_size_check = ON; PRAGMA mmap_size = 0;")?; // i18n: not shown (SQL)
    db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get::<_, i64>(0)).map(drop) // i18n: not shown (SQL)
}

/// A text of a row, whatever its column was declared as: nothing for anything else.
fn text(r: &Row, i: usize) -> String {
    match r.get_ref(i) {
        Ok(ValueRef::Text(t)) => std::str::from_utf8(t).unwrap_or_default().to_string(),
        _ => String::new(),
    }
}

fn number(r: &Row, i: usize) -> Option<i64> {
    match r.get_ref(i) {
        Ok(ValueRef::Integer(n)) => Some(n),
        Ok(ValueRef::Text(t)) => std::str::from_utf8(t).ok()?.trim().parse().ok(),
        _ => None,
    }
}

/// A name as it may be shown: one line, no signs that turn the text around, not without end.
fn name(raw: &str) -> String {
    let turns = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    raw.chars().filter(|c| !c.is_control() && !turns(*c)).take(NAME).collect::<String>().trim().to_string()
}

/// A place as `world:instance` with its world's id: none when either is not one. A world alone is a place without an instance.
fn placed(location: &str) -> Option<(String, String)> {
    let (world, instance) = location.trim().split_once(':').unwrap_or((location.trim(), ""));
    if !crate::vrchat_log::is_world_id(world) || !crate::vrchat_log::is_instance(instance) {
        return None;
    }
    Some((world.to_string(), if instance.is_empty() { world.to_string() } else { format!("{world}:{instance}") }))
}

fn address(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")) && url.len() <= ADDRESS && !url.chars().any(|c| c.is_control() || c.is_whitespace()) // i18n: not shown (an address)
}

/// A time these tools write as text (`2026-12-23 18:04:05.1234567`, with `T`, a fraction and a zone or not) in Unix milliseconds, and whether it says
/// its zone; without one, as if it were UTC.
fn written(at: &str) -> Option<(i64, bool)> {
    let at = at.trim();
    let b = at.as_bytes();
    let digits = |from: usize, n: usize| -> Option<i64> { b.get(from..from + n)?.iter().try_fold(0, |v, c| c.is_ascii_digit().then(|| v * 10 + i64::from(c - b'0'))) };
    let sign = |i: usize, any: &[u8]| b.get(i).is_some_and(|c| any.contains(c));
    if !(sign(4, b"-") && sign(7, b"-") && sign(10, b" T") && sign(13, b":") && sign(16, b":")) {
        return None;
    }
    let month = time::Month::try_from(u8::try_from(digits(5, 2)?).ok()?).ok()?;
    let day = time::Date::from_calendar_date(i32::try_from(digits(0, 4)?).ok()?, month, u8::try_from(digits(8, 2)?).ok()?).ok()?;
    let clock = time::Time::from_hms(u8::try_from(digits(11, 2)?).ok()?, u8::try_from(digits(14, 2)?).ok()?, u8::try_from(digits(17, 2)?).ok()?).ok()?;
    let mut ms = time::PrimitiveDateTime::new(day, clock).assume_utc().unix_timestamp() * 1000;
    let mut i = 19;
    if sign(i, b".") {
        let from = i + 1;
        i = from + b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        ms += (0..3).fold(0, |v, k| v * 10 + if from + k < i { i64::from(b[from + k] - b'0') } else { 0 });
    }
    let zone = at.get(i..)?.trim();
    if zone.is_empty() {
        return Some((ms, false));
    }
    if zone.eq_ignore_ascii_case("z") {
        return Some((ms, true));
    }
    let z = zone.as_bytes();
    let two = |k: usize| -> Option<i64> { z.get(k..k + 2)?.iter().try_fold(0, |v, c| c.is_ascii_digit().then(|| v * 10 + i64::from(c - b'0'))) };
    let minutes = match z.len() {
        6 if z[3] == b':' => two(1)? * 60 + two(4)?,
        5 => two(1)? * 60 + two(3)?,
        _ => return None,
    };
    let minutes = match z[0] {
        b'+' => minutes,
        b'-' => -minutes,
        _ => return None,
    };
    Some((ms - minutes * 60_000, true))
}

/// The clock on this computer's wall, to place times written without a zone. All in milliseconds.
struct Wall<'a> {
    /// The distance from UTC in seconds at a time of UTC in seconds.
    offset: &'a dyn Fn(i64) -> i32,
    /// The time placed before.
    last: Option<i64>,
}

impl Wall<'_> {
    /// When the wall showed `shown` (as if it were UTC): of an hour the night has twice the first, unless `after` or the time placed before is within
    /// it and later. An hour the night skips is moved on as the clock was.
    fn placed(&mut self, shown: i64, after: Option<i64>) -> i64 {
        let at = |utc: i64| i64::from((self.offset)(utc.div_euclid(1000))) * 1000;
        let (before, then) = (at(shown - DAY), at(shown + DAY));
        let mut fits: Vec<i64> = [shown - before, shown - then].into_iter().filter(|utc| shown - at(*utc) == *utc).collect();
        fits.sort_unstable();
        fits.dedup();
        let utc = match fits[..] {
            [first, second] => {
                // Rows are not always in the order of their times: one of long after says nothing.
                let later = |t: Option<i64>| t.is_some_and(|t| t > first && t <= second);
                if later(after) || later(self.last) { second } else { first }
            }
            [only] => only,
            _ => shown - before,
        };
        self.last = Some(utc);
        utc
    }

    /// The time `at`, placed when it does not say its zone.
    fn read(&mut self, at: &str, after: Option<i64>) -> Option<i64> {
        let (ms, zoned) = written(at)?;
        Some(if zoned { ms } else { self.placed(ms, after) })
    }
}

/// Someone in a visit.
struct Person {
    id: String,
    name: String,
    from: i64,
    to: Option<i64>,
}

/// A visit of the person whose tool it is.
#[derive(Default)]
struct Visit {
    at: i64,
    to: Option<i64>,
    location: String,
    world: String,
    people: Vec<Person>,
}

/// What of VRCX's tables a friend's row goes into.
#[derive(Clone, Copy)]
enum Feed {
    Online,
    Offline,
    Moved,
    Status,
    Bio,
    Avatar,
}

/// The temporary database, in VRCX-0's shape (the account is said), with only what was checked.
struct Out<'a> {
    db: Connection,
    prefix: String,
    account: String,
    now: i64,
    rows: u64,
    nameless: u64,
    others: u64,
    stop: &'a AtomicBool,
}

impl<'a> Out<'a> {
    fn new(account: &str, now: i64, stop: &'a AtomicBool) -> rusqlite::Result<Self> {
        // On the disk, and gone with the connection.
        let db = Connection::open("")?;
        let p = va::vrcx_table_prefix(account);
        db.execute_batch(&format!(
            "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF; PRAGMA cache_size = -65536; BEGIN;
            CREATE TABLE owners (id INTEGER PRIMARY KEY, user_id TEXT);
            CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, location TEXT, world_id TEXT, world_name TEXT, time INTEGER, owner_id INTEGER DEFAULT 1);
            CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER, owner_id INTEGER DEFAULT 1);
            CREATE TABLE gamelog_video_play (id INTEGER PRIMARY KEY, created_at TEXT, video_url TEXT, video_name TEXT, location TEXT, owner_id INTEGER DEFAULT 1);
            CREATE TABLE {p}_feed_online_offline (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, type TEXT, location TEXT, world_name TEXT, time INTEGER);
            CREATE TABLE {p}_feed_gps (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, location TEXT, world_name TEXT);
            CREATE TABLE {p}_feed_status (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT);
            CREATE TABLE {p}_feed_bio (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT);
            CREATE TABLE {p}_feed_avatar (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT);" // i18n: not shown (SQL)
        ))?;
        db.execute("INSERT INTO owners VALUES (1, ?1)", [account])?; // i18n: not shown (SQL)
        Ok(Self { db, prefix: p, account: account.into(), now, rows: 0, nameless: 0, others: 0, stop })
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn time(&self, ms: i64) -> bool {
        (FIRST_DAY..=self.now + DAY).contains(&ms)
    }

    /// Whether a row about this person can be used. Somebody with a name and no id is counted.
    fn person(&mut self, id: &str, name: &str) -> bool {
        if va::is_user_id(id) {
            return id != self.account;
        }
        self.nameless += u64::from(!name.trim().is_empty());
        false
    }

    /// Something of a friend; `ms`: how long the state before it lasted.
    fn feed(&mut self, kind: Feed, at: i64, who: &str, called: &str, location: &str, world: &str, ms: i64) -> rusqlite::Result<()> {
        if !self.time(at) || !self.person(who, called) {
            return Ok(());
        }
        let (p, called) = (&self.prefix, name(called));
        // A place it does not say (private, offline) stays as the word.
        let (location, world) = (placed(location).map_or(String::new(), |(_, l)| l), name(world));
        self.rows += 1;
        let (table, word) = match kind {
            Feed::Online => ("feed_online_offline", "Online"),   // i18n: not shown (SQL)
            Feed::Offline => ("feed_online_offline", "Offline"), // i18n: not shown (SQL)
            Feed::Moved => ("feed_gps", ""),                     // i18n: not shown (SQL)
            Feed::Status => ("feed_status", ""),                 // i18n: not shown (SQL)
            Feed::Bio => ("feed_bio", ""),                       // i18n: not shown (SQL)
            Feed::Avatar => ("feed_avatar", ""),                 // i18n: not shown (SQL)
        };
        let at = iso(at);
        match kind {
            Feed::Online | Feed::Offline => self
                .db
                .prepare_cached(&format!("INSERT INTO {p}_{table} (created_at, user_id, display_name, type, location, world_name, time) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)"))? // i18n: not shown (SQL)
                .execute(params![at, who, called, word, location, world, ms.clamp(0, TOO_LONG)]),
            Feed::Moved => self
                .db
                .prepare_cached(&format!("INSERT INTO {p}_{table} (created_at, user_id, display_name, location, world_name) VALUES (?1, ?2, ?3, ?4, ?5)"))? // i18n: not shown (SQL)
                .execute(params![at, who, called, location, world]),
            _ => self.db.prepare_cached(&format!("INSERT INTO {p}_{table} (created_at, user_id, display_name) VALUES (?1, ?2, ?3)"))?.execute(params![at, who, called]), // i18n: not shown (SQL)
        }
        .map(drop)
    }

    /// Someone with the person from `from`, `ms` long when that is known.
    fn together(&mut self, location: &str, who: &str, called: &str, from: i64, to: Option<(i64, i64)>) -> rusqlite::Result<()> {
        if !self.time(from) || !self.person(who, called) {
            return Ok(());
        }
        let called = name(called);
        self.rows += 1;
        let mut put = self.db.prepare_cached("INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?; // i18n: not shown (SQL)
        put.execute(params![iso(from), "OnPlayerJoined", called, location, who, 0])?; // i18n: not shown (the tool's own value)
        if let Some((to, ms)) = to.filter(|(to, ms)| *ms > 0 && *ms <= TOO_LONG && *to > from && *to <= self.now + DAY) {
            put.execute(params![iso(to), "OnPlayerLeft", called, location, who, ms])?; // i18n: not shown (the tool's own value)
        }
        Ok(())
    }

    /// Someone gone at `at` after `ms` with the person, of a tool that writes the coming by itself.
    fn left(&mut self, location: &str, who: &str, called: &str, at: i64, ms: i64) -> rusqlite::Result<()> {
        if !self.time(at) || !va::is_user_id(who) || who == self.account || !(1..=TOO_LONG).contains(&ms) {
            return Ok(());
        }
        self.rows += 1;
        self.db
            .prepare_cached("INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES (?1, 'OnPlayerLeft', ?2, ?3, ?4, ?5)")? // i18n: not shown (SQL)
            .execute(params![iso(at), name(called), location, who, ms])
            .map(drop)
    }

    fn video(&mut self, at: i64, url: &str, title: &str, location: &str) -> rusqlite::Result<()> {
        let url = url.trim();
        if !self.time(at) || !address(url) {
            return Ok(());
        }
        self.rows += 1;
        self.db
            .prepare_cached("INSERT INTO gamelog_video_play (created_at, video_url, video_name, location) VALUES (?1, ?2, ?3, ?4)")? // i18n: not shown (SQL)
            .execute(params![iso(at), url, name(title), location])
            .map(drop)
    }

    fn visit(&mut self, at: i64, to: Option<i64>, location: &str, world: &str) -> rusqlite::Result<Option<String>> {
        let Some((id, location)) = placed(location).filter(|_| self.time(at)) else { return Ok(None) };
        let ms = to.map(|to| to - at).filter(|ms| (1..=TOO_LONG).contains(ms)).unwrap_or(0);
        self.rows += 1;
        self.db
            .prepare_cached("INSERT INTO gamelog_location (created_at, location, world_id, world_name, time) VALUES (?1, ?2, ?3, ?4, ?5)")? // i18n: not shown (SQL)
            .execute(params![iso(at), location, id, name(world), ms])?;
        Ok(Some(location))
    }

    /// The visits of the account, of a tool that writes everybody in them, the person too.
    fn visits(&mut self, all: Vec<Visit>) -> rusqlite::Result<()> {
        let mine = |v: &Visit| v.people.iter().any(|p| p.id == self.account);
        let foreign = |v: &Visit| !mine(v) && v.people.iter().any(|p| va::is_user_id(&p.id));
        let others = all.iter().filter(|v| foreign(v)).count() as u64;
        // A visit in which nobody has an id (an old log) is anybody's of this file: the account's only when no other is in it.
        let keep: Vec<bool> = all.iter().map(|v| mine(v) || others == 0).collect();
        self.others += others;
        for (v, _) in all.into_iter().zip(keep).filter(|(_, keep)| *keep) {
            if self.stopped() {
                return Ok(());
            }
            let Some(location) = self.visit(v.at, v.to, &v.location, &v.world)? else { continue };
            for p in v.people {
                self.together(&location, &p.id, &p.name, p.from, p.to.map(|to| (to, to - p.from)))?;
            }
        }
        Ok(())
    }

    fn done(self, source: Source) -> Result<Taken, No> {
        if self.rows == 0 {
            return Err(if self.others > 0 { No::OtherAccount } else { No::Nothing });
        }
        self.db.execute_batch("CREATE INDEX of_place ON gamelog_location (location); COMMIT;").map_err(|e| no(&e))?; // i18n: not shown (SQL)
        Ok(Taken { source, db: self.db, nameless: self.nameless })
    }
}

/// Reads one tool's tables into [`Out`].
struct Read<'a> {
    db: &'a Db,
    out: Out<'a>,
    wall: Wall<'a>,
    account: &'a str,
}

impl Read<'_> {
    /// Goes through the rows of `sql`; one that cannot be read says the file is damaged.
    fn each(&mut self, sql: &str, args: &[&dyn rusqlite::ToSql], mut f: impl FnMut(&mut Self, &Row) -> rusqlite::Result<()>) -> Result<(), No> {
        let db = self.db;
        let mut q = db.db.prepare(sql).map_err(|_| No::Unknown)?;
        let mut rows = q.query(args).map_err(|e| no(&e))?;
        let mut n = 0u32;
        while let Some(r) = rows.next().map_err(|e| no(&e))? {
            n = n.wrapping_add(1);
            if n.is_multiple_of(1024) && self.out.stopped() {
                return Err(No::Stopped);
            }
            f(self, r).map_err(|e| if e.sqlite_error_code() == Some(ErrorCode::DiskFull) { No::Space(1 << 30) } else { no(&e) })?;
        }
        Ok(())
    }

    /// VRCM: the file it exports (VRCX's tables with its own `vrcm_statistics`), or its own database on a computer.
    fn vrcm(&mut self) -> Result<(), No> {
        if self.db.has("vrcm_statistics", &["owner_user_id"]) {
            self.vrcm_export()
        } else {
            self.vrcm_own()
        }
    }

    fn vrcm_export(&mut self) -> Result<(), No> {
        let mut owners = Vec::new();
        // Beside these two its whole statistics lie in one text, which is not read and may be longer than anything else here.
        self.db.db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 1_000_000_000).map_err(|e| no(&e))?;
        self.each("SELECT owner_user_id, version FROM vrcm_statistics LIMIT 100", &[], |_, r| { // i18n: not shown (SQL)
            owners.push((text(r, 0), number(r, 1)));
            Ok(())
        })?;
        self.db.db.set_limit(Limit::SQLITE_LIMIT_LENGTH, LONGEST).map_err(|e| no(&e))?;
        match owners.iter().find(|(o, _)| o == self.account) {
            None => return Err(if owners.is_empty() { No::Nothing } else { No::OtherAccount }),
            Some((_, version)) if *version != Some(1) => return Err(No::Unknown),
            _ => {}
        }
        let p = self.out.prefix.clone();
        for (table, kind) in [("feed_online_offline", None), ("feed_gps", Some(Feed::Moved)), ("feed_status", Some(Feed::Status)), ("feed_bio", Some(Feed::Bio)), ("feed_avatar", Some(Feed::Avatar))] { // i18n: not shown (SQL)
            let table = format!("{p}_{table}");
            if !self.db.has(&table, &["created_at", "user_id"]) {
                continue;
            }
            let c = |name: &str| self.db.column(&table, name);
            let sql = format!("SELECT created_at, user_id, {}, {}, {}, {}, {} FROM \"{table}\" ORDER BY rowid", c("display_name"), c("type"), c("location"), c("world_name"), c("time")); // i18n: not shown (SQL)
            self.each(&sql, &[], |s, r| {
                let Some(at) = parse(&text(r, 0)) else { return Ok(()) };
                let kind = match (kind, text(r, 3).as_str()) {
                    (Some(k), _) => k,
                    (None, "Online") => Feed::Online,   // i18n: not shown (the tool's own value)
                    (None, "Offline") => Feed::Offline, // i18n: not shown (the tool's own value)
                    _ => return Ok(()),
                };
                s.out.feed(kind, at, &text(r, 1), &text(r, 2), &text(r, 4), &text(r, 5), number(r, 6).unwrap_or(0))
            })?;
        }
        // These two do not say whose they are.
        if owners.len() != 1 {
            return Ok(());
        }
        if self.db.has("gamelog_location", &["created_at", "location", "world_name", "time"]) {
            self.each("SELECT created_at, location, world_name, time FROM gamelog_location ORDER BY rowid", &[], |s, r| { // i18n: not shown (SQL)
                let Some(at) = parse(&text(r, 0)) else { return Ok(()) };
                let to = number(r, 3).filter(|ms| *ms > 0).and_then(|ms| at.checked_add(ms));
                s.out.visit(at, to, &text(r, 1), &text(r, 2)).map(drop)
            })?;
        }
        if self.db.has("gamelog_join_leave", &["created_at", "type", "display_name", "location", "user_id", "time"]) {
            self.each("SELECT created_at, type, user_id, display_name, location, time FROM gamelog_join_leave ORDER BY rowid", &[], |s, r| { // i18n: not shown (SQL)
                let Some(at) = parse(&text(r, 0)) else { return Ok(()) };
                let location = placed(&text(r, 4)).map(|(_, l)| l).unwrap_or_default();
                match text(r, 1).as_str() {
                    "OnPlayerJoined" => s.out.together(&location, &text(r, 2), &text(r, 3), at, None), // i18n: not shown (the tool's own value)
                    "OnPlayerLeft" => s.out.left(&location, &text(r, 2), &text(r, 3), at, number(r, 5).unwrap_or(0)), // i18n: not shown (the tool's own value)
                    _ => Ok(()),
                }
            })?;
        }
        Ok(())
    }

    fn vrcm_own(&mut self) -> Result<(), No> {
        let account = self.account;
        let (mut mine, mut any) = (false, false);
        for table in ["friend_activity_events", "friend_activity_sessions"] { // i18n: not shown (SQL)
            let sql = format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE ownerUserId = ?1), EXISTS(SELECT 1 FROM {table})"); // i18n: not shown (SQL)
            let (m, a): (bool, bool) = self.db.db.query_row(&sql, [account], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| no(&e))?;
            (mine, any) = (mine || m, any || a);
        }
        if !mine {
            return Err(if any { No::OtherAccount } else { No::Nothing });
        }
        let c = |table: &str, name: &str| self.db.column(table, name);
        let sql = format!(
            "SELECT occurredAtMillis, friendUserId, displayName, type, {}, {}, {} FROM friend_activity_events WHERE ownerUserId = ?1 ORDER BY id", // i18n: not shown (SQL)
            c("friend_activity_events", "location"), // i18n: not shown (SQL)
            c("friend_activity_events", "worldId"),  // i18n: not shown (SQL)
            c("friend_activity_events", "worldName"), // i18n: not shown (SQL)
        );
        self.each(&sql, &[&account], |s, r| {
            let kind = match text(r, 3).as_str() {
                "Online" => Feed::Online,                  // i18n: not shown (the tool's own value)
                "Offline" => Feed::Offline,                // i18n: not shown (the tool's own value)
                "LocationChanged" => Feed::Moved,          // i18n: not shown (the tool's own value)
                "StatusChanged" => Feed::Status,           // i18n: not shown (the tool's own value)
                "BioChanged" => Feed::Bio,                 // i18n: not shown (the tool's own value)
                "AvatarChanged" => Feed::Avatar,           // i18n: not shown (the tool's own value)
                _ => return Ok(()),
            };
            let location = Some(text(r, 4)).filter(|l| !l.is_empty()).unwrap_or_else(|| text(r, 5));
            s.out.feed(kind, number(r, 0).unwrap_or(0), &text(r, 1), &text(r, 2), &location, &text(r, 6), 0)
        })?;
        let sql = format!(
            "SELECT startedAtMillis, endedAtMillis, durationMillis, friendUserId, displayName, {}, {} FROM friend_activity_sessions WHERE ownerUserId = ?1 ORDER BY id", // i18n: not shown (SQL)
            c("friend_activity_sessions", "location"), // i18n: not shown (SQL)
            c("friend_activity_sessions", "worldId"),  // i18n: not shown (SQL)
        );
        self.each(&sql, &[&account], |s, r| {
            let (from, ms) = (number(r, 0).unwrap_or(0), number(r, 2).unwrap_or(0));
            let to = number(r, 1).or(from.checked_add(ms));
            let location = Some(text(r, 5)).filter(|l| !l.is_empty()).unwrap_or_else(|| text(r, 6));
            let location = placed(&location).map(|(_, l)| l).unwrap_or_default();
            s.out.together(&location, &text(r, 3), &text(r, 4), from, to.map(|to| (to, ms)))
        })
    }

    /// VRCAA's feed: the friends, seen from the phone. It keeps the world without the instance.
    fn vrcaa(&mut self) -> Result<(), No> {
        let own: bool = self.db.db.query_row("SELECT EXISTS(SELECT 1 FROM feed WHERE friendId = ?1)", [self.account], |r| r.get(0)).map_err(|e| no(&e))?; // i18n: not shown (SQL)
        if own {
            // Nobody is their own friend: it is of somebody who has this account as one.
            return Err(No::OtherAccount);
        }
        let named = self.db.has("location_history", &["worldId", "worldName"]); // i18n: not shown (SQL)
        let world = if named { "(SELECT worldName FROM location_history l WHERE l.worldId = f.worldId)" } else { "''" }; // i18n: not shown (SQL)
        self.each(&format!("SELECT type, friendId, friendName, worldId, feedTimestamp, {world} FROM feed f ORDER BY rowid"), &[], |s, r| { // i18n: not shown (SQL)
            let kind = match number(r, 0) {
                Some(0) => Feed::Online,
                Some(1) => Feed::Offline,
                Some(2) => Feed::Moved,
                Some(3) => Feed::Status,
                Some(7) => Feed::Avatar,
                // Asked to be friends, friends no more, friends, another name: seen at that moment, no more.
                Some(4..=6 | 8) => Feed::Bio,
                _ => return Ok(()),
            };
            let Some(shown) = number(r, 4).and_then(|t| t.checked_mul(1000)).filter(|t| s.out.time(*t)) else { return Ok(()) };
            let at = s.wall.placed(shown, None);
            s.out.feed(kind, at, &text(r, 1), &text(r, 2), &text(r, 3), &text(r, 5), 0)
        })
    }

    /// VRChatActivityTools: where the person went and what played there. Whom they met it keeps by name.
    fn activity_tools(&mut self) -> Result<(), No> {
        let url = self.db.column("ActivityLogs", "Url"); // i18n: not shown (SQL)
        let mut place = String::new();
        self.each(&format!("SELECT ActivityType, Timestamp, WorldID, WorldName, UserName, {url} FROM ActivityLogs ORDER BY ID"), &[], |s, r| { // i18n: not shown (SQL)
            let kind = number(r, 0);
            if !matches!(kind, Some(0 | 1 | 13)) {
                return Ok(());
            }
            let Some(at) = s.wall.read(&text(r, 1), None) else { return Ok(()) };
            match kind {
                Some(0) => place = s.out.visit(at, None, &text(r, 2), &text(r, 3))?.unwrap_or_default(),
                Some(1) => s.out.nameless += u64::from(!text(r, 4).is_empty()),
                _ => s.out.video(at, &text(r, 5), "", &place)?,
            }
            Ok(())
        })
    }

    /// VRCTimeline. What the person typed in by hand, from memory, is not what a program saw: left out.
    fn timeline(&mut self) -> Result<(), No> {
        let by_hand = |t: &str| if self.db.has(t, &["IsManual"]) { "coalesce(IsManual, 0)" } else { "0" }; // i18n: not shown (SQL)
        let (visits, people) = (by_hand("WorldVisits"), by_hand("PlayerSessions")); // i18n: not shown (SQL)
        let mut all: Vec<Visit> = Vec::new();
        let mut of: HashMap<i64, usize> = HashMap::new();
        self.each(&format!("SELECT Id, WorldId, WorldName, InstanceId, JoinedAt, LeftAt FROM WorldVisits WHERE {visits} = 0 ORDER BY Id"), &[], |s, r| { // i18n: not shown (SQL)
            let (Some(id), Some(at)) = (number(r, 0), s.wall.read(&text(r, 4), None)) else { return Ok(()) };
            let to = s.wall.read(&text(r, 5), Some(at));
            let location = Some(text(r, 3)).filter(|l| !l.is_empty()).unwrap_or_else(|| text(r, 1));
            of.insert(id, all.len());
            all.push(Visit { at, to, location, world: text(r, 2), people: Vec::new() });
            Ok(())
        })?;
        self.wall.last = None;
        self.each(&format!("SELECT WorldVisitId, UserId, DisplayName, JoinedAt, LeftAt FROM PlayerSessions WHERE {people} = 0 ORDER BY WorldVisitId, rowid"), &[], |s, r| { // i18n: not shown (SQL)
            let Some(visit) = number(r, 0).and_then(|v| of.get(&v)).map(|i| &mut all[*i]) else { return Ok(()) };
            // Nobody is there before the visit begins, so that an hour the night has twice is told apart by it.
            s.wall.last = Some(visit.at);
            let Some(from) = s.wall.read(&text(r, 3), None) else { return Ok(()) };
            let to = s.wall.read(&text(r, 4), Some(from));
            visit.people.push(Person { id: text(r, 1), name: text(r, 2), from, to });
            Ok(())
        })?;
        if self.db.has("VideoRecords", &["DetectedAt", "Url", "Title", "WorldVisitId"]) {
            let mut videos = Vec::new();
            self.each("SELECT DetectedAt, Url, Title, WorldVisitId FROM VideoRecords ORDER BY Id", &[], |s, r| { // i18n: not shown (SQL)
                let visit = number(r, 3).and_then(|v| of.get(&v)).copied();
                s.wall.last = visit.map(|i| all[i].at);
                if let Some(at) = s.wall.read(&text(r, 0), None) {
                    videos.push((at, text(r, 1), text(r, 2), visit));
                }
                Ok(())
            })?;
            self.videos(&all, videos)?;
        }
        self.out.visits(all).map_err(|e| no(&e))
    }

    /// The videos of the visits that are the account's (one of no visit goes by the whole file).
    fn videos(&mut self, all: &[Visit], videos: Vec<(i64, String, String, Option<usize>)>) -> Result<(), No> {
        let with = |v: &Visit, f: &dyn Fn(&str) -> bool| v.people.iter().any(|p| f(&p.id));
        let mine = |v: &Visit| with(v, &|id| id == self.account);
        let others = all.iter().any(|v| !mine(v) && with(v, &va::is_user_id));
        let kept: Vec<_> = videos.into_iter().filter(|(_, _, _, v)| !others || v.is_some_and(|i| mine(&all[i]))).collect();
        for (at, url, title, visit) in kept {
            let location = visit.and_then(|i| placed(&all[i].location)).map(|(_, l)| l).unwrap_or_default();
            self.out.video(at, &url, &title, &location).map_err(|e| no(&e))?;
        }
        Ok(())
    }

    /// VRChat Albums keeps the lines of VRChat's log: worlds entered, people come and gone. Who came and went belongs to the world entered last.
    fn albums(&mut self) -> Result<(), No> {
        let mut all: Vec<Visit> = Vec::new();
        // Who is there: the place in the visit's people, by id and by name.
        let mut there: HashMap<String, usize> = HashMap::new();
        let sql = "SELECT joinDateTime AS at, 0 AS kind, worldId, worldInstanceId, worldName FROM VRChatWorldJoinLogModels \
            UNION ALL SELECT joinDateTime, 1, playerId, '', playerName FROM VRChatPlayerJoinLogModels \
            UNION ALL SELECT leaveDateTime, 2, playerId, '', playerName FROM VRChatPlayerLeaveLogModels ORDER BY 1, 2"; // i18n: not shown (SQL)
        self.each(sql, &[], |s, r| {
            let Some((at, _)) = written(&text(r, 0)) else { return Ok(()) };
            let (kind, id, called) = (number(r, 1), text(r, 2), text(r, 4));
            if kind == Some(0) {
                there.clear();
                let instance = text(r, 3);
                let location = if instance.is_empty() { id } else { format!("{id}:{instance}") };
                all.push(Visit { at, to: None, location, world: called, people: Vec::new() });
                return Ok(());
            }
            let Some(visit) = all.last_mut() else { return Ok(()) };
            let key = if id.is_empty() { called.clone() } else { id.clone() };
            if kind == Some(1) {
                there.insert(key, visit.people.len());
                visit.people.push(Person { id, name: called, from: at, to: None });
            } else if let Some(p) = there.remove(&key).map(|i| &mut visit.people[i]) {
                p.to = Some(at);
                if p.id == s.account {
                    visit.to = Some(at);
                }
            }
            Ok(())
        })?;
        self.out.visits(all).map_err(|e| no(&e))
    }

    /// VRC PhotoN: the visits its pictures belong to, in seconds of UTC.
    fn photon(&mut self) -> Result<(), No> {
        let mut all: Vec<Visit> = Vec::new();
        let mut of: HashMap<i64, usize> = HashMap::new();
        let ms = |r: &Row, i: usize| number(r, i).and_then(|t| t.checked_mul(1000));
        self.each("SELECT s.id, w.world_id, s.instance_id, w.name, s.started_at, s.ended_at FROM sessions s JOIN worlds w ON w.id = s.world_id ORDER BY s.id", &[], |_, r| { // i18n: not shown (SQL)
            let (Some(id), Some(at)) = (number(r, 0), ms(r, 4)) else { return Ok(()) };
            let (world, instance) = (text(r, 1), text(r, 2));
            let location = if instance.is_empty() { world } else { format!("{world}:{instance}") };
            of.insert(id, all.len());
            all.push(Visit { at, to: ms(r, 5), location, world: text(r, 3), people: Vec::new() });
            Ok(())
        })?;
        self.each("SELECT session_id, user_id, display_name, joined_at, left_at FROM session_players ORDER BY id", &[], |_, r| { // i18n: not shown (SQL)
            let (Some(i), Some(from)) = (number(r, 0).and_then(|v| of.get(&v)), ms(r, 3)) else { return Ok(()) };
            all[*i].people.push(Person { id: text(r, 1), name: text(r, 2), from, to: ms(r, 4) });
            Ok(())
        })?;
        self.out.visits(all).map_err(|e| no(&e))
    }
}
