//! Databases of the smaller VRChat tools, that are only imported (batch 1236, owner: "go and look for other equivalent that seem to have at least
//! a little user base and support them as well"): VRCM, VRCAA, VRChatActivityTools, VRCTimeline, VRChat Albums and VRC PhotoN. What each writes
//! and where it was read in its source: docs/other-tools-databases.md.
//!
//! [`open`] makes of such a file a temporary database with VRCX's tables, holding only what was checked, and [`crate::history_import`]
//! reads that one with the readers it has for VRCX. The rest of the app knows nothing of these tools' tables.
//!
//! **These files come from phones and from other people.** One is known by its tables, never by its name. A copy of it is read ([`copied`]), so
//! that nothing is made beside it and nobody changes it meanwhile; the copy is opened read only, with its views and triggers off, read through
//! once before anything of it is used, and nothing in it is run. A text longer than [`LONGEST`] makes the file unreadable, more than
//! [`MOST_ROWS`] or [`MOST_TEXT`] too much. An id, a place, an address or a time that is not one is left out with its row. [`watched`] ends all of it, SQLite's
//! work and ours, when the app quits or it takes longer than [`PATIENCE`].
//!
//! **Whose it is.** VRCM writes the account. VRCTimeline, VRChat Albums and VRC PhotoN write who was in each visit, the person included, but not
//! which of them kept the file: of a visit the account has the time it was there itself ([`spans`]), and of the others and of the videos what lies in
//! that time. A visit where people are known by id and the account is not among them is another account's. What does not say whose it is (a visit
//! with names only, a video of no visit, all of VRCAA and VRChatActivityTools) stays out and is counted ([`No::Unsaid`]), unless the person says that the
//! file is theirs and nothing in it speaks against it.
//!
//! **Times without a zone.** VRCAA, VRChatActivityTools and VRCTimeline write the clock on the wall. They are placed with the zone of this
//! computer, by the rules it had on that day ([`Wall`]). Of the hour an autumn night has twice, the first is taken unless what was written before is
//! later than that. Who was in another zone then has these times shifted by the difference: the file says nothing about it.

use crate::history_store::Source;
use crate::other_tools::{iso, parse};
use crate::vrchat_accounts as va;
use rusqlite::config::DbConfig;
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, ErrorCode, OpenFlags, OptionalExtension as _, Row};
use serde::{Deserialize, Serialize};
use rusqlite::InterruptHandle;
use crate::locks::Locked as _;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The longest text or blob of a row that is read; none of the columns used come near.
const LONGEST: i32 = 1 << 20;
/// The longest name kept, in characters.
const NAME: usize = 200;
/// The longest address of a video kept.
const ADDRESS: usize = 4096;
/// How long a file may take to be copied, read and checked, all of it: a hostile one could keep us busy for good.
const PATIENCE: Duration = Duration::from_secs(20 * 60);
/// How many entries are taken from one file, and how much text in them: they are in memory at once before they are written.
const MOST_ROWS: u64 = 3_000_000;
const MOST_TEXT: u64 = 256 << 20;
/// How many comings one visit may have.
const MOST_PEOPLE: usize = 50_000;
/// What a clock that was wrong may be ahead of this one.
const AHEAD: i64 = 5 * 60_000;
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
    /// Nothing in it says whose it is.
    Unsaid(Source),
    /// More than is read from one file, or it takes too long.
    TooMuch,
    /// An import that was cut short, and its file is not there any more or is another now.
    Gone,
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
            No::Unsaid(_) => "does not say whose",         // i18n: not shown (the log)
            No::TooMuch => "too much in it",               // i18n: not shown (the log)
            No::Gone => "not the file it was",             // i18n: not shown (the log)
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
        Some(ErrorCode::DiskFull) => No::Space(1 << 30),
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
    /// Entries left out because nothing says whose they are.
    pub unsaid: u64,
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

/// What a read is of: a file, for whom, and how.
#[derive(Clone, Copy)]
pub(crate) struct Of<'a> {
    pub path: &'a Path,
    pub account: &'a str,
    /// The person said that the file is this account's: what does not say whose it is, is taken.
    pub mine: bool,
    /// Unix seconds.
    pub now: i64,
    /// This computer's distance from UTC in seconds at a time of UTC (`presence_history::local_offsets`).
    pub offset: &'a dyn Fn(i64) -> i32,
}

/// Opens a file, makes of it what its account can import, and gives that to `then`: until `then` is done with it, all of it is within the time
/// allowed, and ends when `stop` says so.
pub(crate) fn read<T>(of: Of, stop: &AtomicBool, then: impl FnOnce(Taken) -> Result<T, No>) -> Result<T, No> {
    watched(stop, PATIENCE, |watch| then(open(of, watch)?)).map_err(|no| match no {
        // Whichever step ran out of it: all that is wanted, so that a person knows what to free.
        No::Space(_) => No::Space(room_for(of.path)),
        no => no,
    })
}

/// The bytes free that a read of the file at `path` needs in the temporary folder: the copy, what is made of it on the way, and what is taken in the end.
fn room_for(path: &Path) -> u64 {
    stamps(path).iter().flatten().map(|s| s.0).sum::<u64>().saturating_mul(3).saturating_add(1 << 30)
}

/// Whether a read is to end.
struct Watch<'a> {
    stop: &'a AtomicBool,
    until: Instant,
    /// The connections at work.
    open: Mutex<Vec<InterruptHandle>>,
}

impl Watch<'_> {
    /// What SQLite does on `db` ends too when the read is to.
    fn over(&self, db: &Connection) {
        self.open.locked().push(db.get_interrupt_handle());
    }

    fn ended(&self) -> Option<No> {
        if self.stop.load(Ordering::Relaxed) {
            Some(No::Stopped)
        } else {
            (Instant::now() > self.until).then_some(No::TooMuch)
        }
    }

    fn goes_on(&self) -> Result<(), No> {
        self.ended().map_or(Ok(()), Err)
    }
}

/// `work`, given up when `stop` says so or after `patience`. SQLite's statements are broken off, whatever they are at; what is made of one that was
/// is not used.
fn watched<T>(stop: &AtomicBool, patience: Duration, work: impl FnOnce(&Watch) -> Result<T, No>) -> Result<T, No> {
    let watch = Watch { stop, until: Instant::now() + patience, open: Mutex::default() };
    watch.goes_on()?;
    let (done, waits) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        let watch = &watch;
        s.spawn(move || {
            while waits.recv_timeout(Duration::from_millis(50)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                if watch.ended().is_some() {
                    // Again and again: between two of its statements there is nothing to break off.
                    watch.open.locked().iter().for_each(InterruptHandle::interrupt);
                }
            }
        });
        let got = work(watch);
        drop(done);
        watch.goes_on().and(got)
    })
}

fn open(of: Of, watch: &Watch) -> Result<Taken, No> {
    if !va::is_user_id(of.account) {
        return Err(No::OtherAccount);
    }
    let db = Db::open(copied(of.path, watch)?, watch)?;
    let source = db.source()?;
    let out = Out::new(of.account, of.now * 1000, watch).map_err(|e| no(&e))?;
    let mut read = Read { db: &db, out, wall: Wall { offset: of.offset, last: None }, account: of.account };
    match source {
        Source::Vrcm => read.vrcm(),
        Source::Vrcaa => read.vrcaa(),
        Source::ActivityTools => read.activity_tools(),
        Source::Timeline => read.timeline(),
        Source::Albums => read.albums(),
        _ => read.photon(),
    }?;
    read.out.done(source, of.mine)
}

fn beside(path: &Path, end: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(end);
    PathBuf::from(p)
}

/// The size and time of the file and what SQLite puts beside it.
fn stamps(path: &Path) -> [Option<(u64, Option<std::time::SystemTime>)>; 3] {
    ["", "-wal", "-journal"].map(|end| std::fs::metadata(beside(path, end)).ok().map(|m| (m.len(), m.modified().ok())))
}

/// A copy of a picked file, in a folder of its own that goes with it.
struct Copied(PathBuf);

impl Copied {
    const FOLDER: &'static str = "orbiters-read-"; // i18n: not shown (a folder name)

    fn new() -> std::io::Result<Copied> {
        let all = std::env::temp_dir();
        // Those of an app that was ended by force.
        for old in std::fs::read_dir(&all).into_iter().flatten().flatten() {
            let of_yesterday = || old.metadata().ok()?.modified().ok()?.elapsed().ok().map(|t| t > Duration::from_secs(86_400));
            if old.file_name().to_string_lossy().starts_with(Self::FOLDER) && of_yesterday() == Some(true) {
                let _ = std::fs::remove_dir_all(old.path());
            }
        }
        let folder = all.join(format!("{}{}", Self::FOLDER, uuid::Uuid::new_v4().simple()));
        let mut make = std::fs::DirBuilder::new();
        // Where the temporary folder is everybody's, what is in this one is not.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&folder)?;
        Ok(Copied(folder))
    }

    fn file(&self) -> PathBuf {
        self.0.join("file.db") // i18n: not shown (a file name)
    }
}

impl Drop for Copied {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copies the database at `path` with its write-ahead log, as they are at one moment: again when somebody writes into them meanwhile. A write that was
/// begun and is not in either (a journal) makes it unreadable: its tool settles that when it is opened.
fn copied(path: &Path, watch: &Watch) -> Result<Copied, No> {
    use std::io::Read as _;
    let whole = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.is_file());
    let begins = |p: &Path, n: u64| -> std::io::Result<Vec<u8>> {
        let mut head = Vec::new();
        std::fs::File::open(p)?.take(n).read_to_end(&mut head).map(|_| head)
    };
    if !whole(path) {
        return Err(No::Unreadable);
    }
    if begins(path, 16).map_err(|_| No::Unreadable)? != b"SQLite format 3\0" {
        return Err(No::NotOne);
    }
    let need = room_for(path);
    if crate::disk::free_space(&std::env::temp_dir()).is_some_and(|free| free < need) {
        return Err(No::Space(need));
    }
    let to = Copied::new().map_err(|_| No::Unreadable)?;
    for turn in 0..4 {
        if turn > 0 {
            std::thread::sleep(Duration::from_millis(150));
        }
        let was = stamps(path);
        // One that is over is empty, gone, or begins with nothing.
        if was[2].is_some() && begins(&beside(path, "-journal"), 8).unwrap_or_default() == [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7] {
            continue;
        }
        let _ = std::fs::remove_file(beside(&to.file(), "-wal"));
        let mut all = true;
        for (end, there) in [("", was[0]), ("-wal", was[1])] {
            let Some((len, _)) = there else { continue };
            let from = beside(path, end);
            all = all && whole(&from) && copy_part(&from, &beside(&to.file(), end), len, watch)?;
        }
        if all && was[0].is_some() && stamps(path) == was {
            return Ok(to);
        }
    }
    Err(No::Unreadable)
}

/// Copies the first `len` bytes; whether they were all there.
fn copy_part(from: &Path, to: &Path, len: u64, watch: &Watch) -> Result<bool, No> {
    use std::io::{Read as _, Write as _};
    let Ok(mut from) = std::fs::File::open(from) else { return Ok(false) };
    let mut to = std::fs::File::create(to).map_err(|_| No::Unreadable)?;
    let mut part = vec![0; 1 << 20];
    let mut left = len;
    while left > 0 {
        watch.goes_on()?;
        let most = part.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let Ok(n @ 1..) = from.read(&mut part[..most]) else { return Ok(false) };
        to.write_all(&part[..n]).map_err(|e| if e.kind() == std::io::ErrorKind::StorageFull { No::Space(len) } else { No::Unreadable })?;
        left -= n as u64;
    }
    Ok(true)
}

/// A foreign file's copy, open to be read.
struct Db {
    db: Connection,
    /// Its own tables (not views, not virtual ones) with their columns (not computed ones), all in lower case.
    tables: BTreeMap<String, BTreeSet<String>>,
    /// Goes after the connection.
    _copy: Copied,
}

impl Db {
    fn open(copy: Copied, watch: &Watch) -> Result<Db, No> {
        let db = Connection::open_with_flags(copy.file(), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| no(&e))?;
        watch.over(&db);
        guarded(&db).map_err(|e| no(&e))?;
        let whole: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0)).map_err(|e| no(&e))?; // i18n: not shown (SQL)
        if whole != "ok" {
            return Err(No::Damaged);
        }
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
        Ok(Db { db, tables, _copy: copy })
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
    for (what, on) in [
        (DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true),
        (DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        (DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW, false),
    ] {
        db.set_db_config(what, on)?;
    }
    for (limit, most) in [(Limit::SQLITE_LIMIT_LENGTH, LONGEST), (Limit::SQLITE_LIMIT_ATTACHED, 0), (Limit::SQLITE_LIMIT_EXPR_DEPTH, 100), (Limit::SQLITE_LIMIT_COLUMN, 500), (Limit::SQLITE_LIMIT_TRIGGER_DEPTH, 1)] {
        db.set_limit(limit, most)?;
    }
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

/// The times the account was in a visit that lasted from `at` to `till`, from its own comings and goings (in their order), each with when it ended, and else
/// by when it had. It leaves with the visit; one who comes again had left before, whether that was seen or not.
fn spans(at: i64, till: Option<i64>, own: &[(i64, Option<i64>)]) -> Vec<Span> {
    let till = till.filter(|t| *t > at);
    let mut out: Vec<Span> = Vec::new();
    for (i, (from, to)) in own.iter().enumerate() {
        let from = (*from).max(at);
        if till.is_some_and(|t| from >= t) {
            continue;
        }
        let next = own.get(i + 1).map(|(next, _)| (*next).max(at));
        let to = to.filter(|t| *t > from).map(|t| till.map_or(t, |till| t.min(till))).or(if next.is_none() { till } else { None });
        match out.last_mut().filter(|last| last.to.is_some_and(|t| t >= from) || last.from == from) {
            Some(last) => {
                last.to = last.to.max(to);
                last.by = last.to.or(next);
            }
            None => out.push(Span { from, to, by: to.or(next) }),
        }
    }
    out
}

/// A time the account was somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    from: i64,
    to: Option<i64>,
    by: Option<i64>,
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
    /// Visits of other accounts.
    others: u64,
    /// Entries that do not say whose they are.
    unsaid: u64,
    /// Rows put aside ([`Out::aside`]), and the text in those taken.
    kept: u64,
    letters: u64,
    watch: &'a Watch<'a>,
}

impl<'a> Out<'a> {
    fn new(account: &str, now: i64, watch: &'a Watch<'a>) -> rusqlite::Result<Self> {
        // On the disk, and gone with the connection.
        let db = Connection::open("")?;
        watch.over(&db);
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
            CREATE TABLE {p}_feed_avatar (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT);
            CREATE TABLE a_visit (n INTEGER PRIMARY KEY, id INTEGER UNIQUE, at INTEGER, till INTEGER, location TEXT, world TEXT);
            CREATE TABLE a_person (n INTEGER PRIMARY KEY, visit INTEGER, who TEXT, called TEXT, at INTEGER, till INTEGER);
            CREATE TABLE a_video (n INTEGER PRIMARY KEY, visit INTEGER, at INTEGER, url TEXT, title TEXT);
            CREATE TABLE a_world (id UNIQUE, world TEXT, called TEXT);" // i18n: not shown (SQL)
        ))?;
        db.execute("INSERT INTO owners VALUES (1, ?1)", [account])?; // i18n: not shown (SQL)
        Ok(Self { db, prefix: p, account: account.into(), now, rows: 0, nameless: 0, others: 0, unsaid: 0, kept: 0, letters: 0, watch })
    }

    /// Whether there is time and room for more.
    fn goes_on(&self) -> Result<(), No> {
        self.watch.goes_on()?;
        if self.rows.max(self.kept) > MOST_ROWS || self.letters > MOST_TEXT { Err(No::TooMuch) } else { Ok(()) }
    }

    /// An entry taken, with this much text.
    fn takes(&mut self, texts: &[&str]) {
        self.rows += 1;
        self.letters += texts.iter().map(|t| t.len() as u64).sum::<u64>();
    }

    fn time(&self, ms: i64) -> bool {
        (FIRST_DAY..=self.now + AHEAD).contains(&ms)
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
        let called = name(called);
        // A place it does not say (private, offline) stays as the word.
        let (location, world) = (placed(location).map_or(String::new(), |(_, l)| l), name(world));
        self.takes(&[&called, &location, &world]);
        let (p, called) = (&self.prefix, &called);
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
        self.takes(&[&called, location]);
        let mut put = self.db.prepare_cached("INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?; // i18n: not shown (SQL)
        put.execute(params![iso(from), "OnPlayerJoined", called, location, who, 0])?; // i18n: not shown (the tool's own value)
        if let Some((to, ms)) = to.filter(|(to, ms)| *ms > 0 && *ms <= TOO_LONG && *to > from && self.time(*to)) {
            put.execute(params![iso(to), "OnPlayerLeft", called, location, who, ms])?; // i18n: not shown (the tool's own value)
        }
        Ok(())
    }

    /// Someone gone at `at` after `ms` with the person, of a tool that writes the coming by itself.
    fn left(&mut self, location: &str, who: &str, called: &str, at: i64, ms: i64) -> rusqlite::Result<()> {
        if !self.time(at) || !va::is_user_id(who) || who == self.account || !(1..=TOO_LONG).contains(&ms) {
            return Ok(());
        }
        let called = name(called);
        self.takes(&[&called, location]);
        self.db
            .prepare_cached("INSERT INTO gamelog_join_leave (created_at, type, display_name, location, user_id, time) VALUES (?1, 'OnPlayerLeft', ?2, ?3, ?4, ?5)")? // i18n: not shown (SQL)
            .execute(params![iso(at), called, location, who, ms])
            .map(drop)
    }

    fn video(&mut self, at: i64, url: &str, title: &str, location: &str) -> rusqlite::Result<()> {
        let url = url.trim();
        if !self.time(at) || !address(url) {
            return Ok(());
        }
        let title = name(title);
        self.takes(&[url, &title, location]);
        self.db
            .prepare_cached("INSERT INTO gamelog_video_play (created_at, video_url, video_name, location) VALUES (?1, ?2, ?3, ?4)")? // i18n: not shown (SQL)
            .execute(params![iso(at), url, title, location])
            .map(drop)
    }

    fn visit(&mut self, at: i64, to: Option<i64>, location: &str, world: &str) -> rusqlite::Result<Option<String>> {
        let Some((id, location)) = placed(location).filter(|_| self.time(at)) else { return Ok(None) };
        let ms = to.filter(|to| self.time(*to)).map(|to| to - at).filter(|ms| (1..=TOO_LONG).contains(ms)).unwrap_or(0);
        let world = name(world);
        self.takes(&[&location, &world]);
        self.db
            .prepare_cached("INSERT INTO gamelog_location (created_at, location, world_id, world_name, time) VALUES (?1, ?2, ?3, ?4, ?5)")? // i18n: not shown (SQL)
            .execute(params![iso(at), location, id, world, ms])?;
        Ok(Some(location))
    }

    /// Puts a visit of the file aside until it is known whose it is (its number in the file `id`, where it has one: the first of those that share it).
    fn aside(&mut self, id: Option<i64>, at: i64, till: Option<i64>, location: &str, world: &str) -> rusqlite::Result<i64> {
        self.kept += 1;
        let location = placed(location).map(|(_, l)| l).unwrap_or_default();
        self.db.prepare_cached("INSERT OR IGNORE INTO a_visit (id, at, till, location, world) VALUES (?1, ?2, ?3, ?4, ?5)")?.execute(params![id, at, till, location, name(world)])?; // i18n: not shown (SQL)
        Ok(self.db.last_insert_rowid())
    }

    /// The visit with the number `id` in the file: ours, and when it began.
    fn begun(&self, id: i64) -> rusqlite::Result<Option<(i64, i64)>> {
        self.db.prepare_cached("SELECT n, at FROM a_visit WHERE id = ?1")?.query_row([id], |r| Ok((r.get(0)?, r.get(1)?))).optional() // i18n: not shown (SQL)
    }

    /// Somebody who was in the visit `visit`.
    fn in_visit(&mut self, visit: i64, who: &str, called: &str, at: i64, till: Option<i64>) -> rusqlite::Result<i64> {
        self.kept += 1;
        let who = if va::is_user_id(who) { who } else { "" };
        self.db.prepare_cached("INSERT INTO a_person (visit, who, called, at, till) VALUES (?1, ?2, ?3, ?4, ?5)")?.execute(params![visit, who, name(called), at, till])?; // i18n: not shown (SQL)
        Ok(self.db.last_insert_rowid())
    }

    fn left_at(&mut self, person: i64, till: i64) -> rusqlite::Result<()> {
        self.db.prepare_cached("UPDATE a_person SET till = ?2 WHERE n = ?1")?.execute([person, till]).map(drop) // i18n: not shown (SQL)
    }

    /// A video of the visit `visit`, or of none.
    fn played(&mut self, visit: Option<i64>, at: i64, url: &str, title: &str) -> rusqlite::Result<()> {
        if !address(url.trim()) {
            return Ok(());
        }
        self.kept += 1;
        self.db.prepare_cached("INSERT INTO a_video (visit, at, url, title) VALUES (?1, ?2, ?3, ?4)")?.execute(params![visit, at, url.trim(), name(title)]).map(drop) // i18n: not shown (SQL)
    }

    /// A world by the number or id the file has for it: the first of those that share one.
    fn world(&mut self, id: impl rusqlite::ToSql, world: &str, called: &str) -> rusqlite::Result<()> {
        self.kept += 1;
        let world = if crate::vrchat_log::is_world_id(world) { world } else { "" };
        self.db.prepare_cached("INSERT OR IGNORE INTO a_world VALUES (?1, ?2, ?3)")?.execute(params![id, world, name(called)]).map(drop) // i18n: not shown (SQL)
    }

    fn world_of(&self, id: impl rusqlite::ToSql) -> rusqlite::Result<Option<(String, String)>> {
        self.db.prepare_cached("SELECT world, called FROM a_world WHERE id = ?1")?.query_row([id], |r| Ok((r.get(0)?, r.get(1)?))).optional() // i18n: not shown (SQL)
    }

    /// Takes of what was put aside what is the account's: the time it was in each visit itself, and of the others and of the videos what lies in it.
    /// What does not say whose it is stays out, unless the person said it is theirs (`mine`) and no visit here is another account's.
    fn settle(&mut self, mine: bool) -> Result<(), No> {
        // The people who have an id, of a visit.
        const KNOWN: &str = "SELECT 1 FROM a_person p WHERE p.visit = v.n AND p.who"; // i18n: not shown (SQL)
        self.db.execute_batch("CREATE INDEX a_person_of ON a_person (visit, who); CREATE INDEX a_video_of ON a_video (visit);").map_err(|e| no(&e))?; // i18n: not shown (SQL)
        let count = |sql: &str, args: &[&dyn rusqlite::ToSql]| self.db.query_row(sql, args, |r| r.get::<_, i64>(0)).map(i64::unsigned_abs).map_err(|e| no(&e));
        self.others += count(&format!("SELECT count(*) FROM a_visit v WHERE EXISTS ({KNOWN} <> '') AND NOT EXISTS ({KNOWN} = ?1)"), &[&self.account])?; // i18n: not shown (SQL)
        let unsaid = count(&format!("SELECT count(*) FROM a_visit v WHERE NOT EXISTS ({KNOWN} <> '')"), &[])? + count("SELECT count(*) FROM a_video WHERE visit IS NULL", &[])?; // i18n: not shown (SQL)
        let all = mine && self.others == 0;
        self.unsaid += if all { 0 } else { unsaid };
        let mut last = 0;
        loop {
            self.goes_on()?;
            let next = self
                .db
                .prepare_cached("SELECT n, at, till, location, world FROM a_visit WHERE n > ?1 ORDER BY n LIMIT 1") // i18n: not shown (SQL)
                .and_then(|mut q| q.query_row([last], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))).optional())
                .map_err(|e| no(&e))?;
            let Some((n, at, till, location, world)) = next else { break };
            last = n;
            self.settle_one(n, at, till, &location, &world, all)?;
        }
        if all {
            for (at, url, title) in self.videos_of(None)? {
                self.video(at, &url, &title, "").map_err(|e| no(&e))?;
            }
        }
        Ok(())
    }

    fn settle_one(&mut self, n: i64, at: i64, till: Option<i64>, location: &str, world: &str, all: bool) -> Result<(), No> {
        type Row = (String, String, i64, Option<i64>);
        let people = || -> rusqlite::Result<Vec<Row>> {
            let mut q = self.db.prepare_cached("SELECT who, called, at, till FROM a_person WHERE visit = ?1 ORDER BY at, n LIMIT ?2")?; // i18n: not shown (SQL)
            let rows = q.query_map([n, MOST_PEOPLE as i64 + 1], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect()
        };
        let people = people().map_err(|e| no(&e))?;
        if people.len() > MOST_PEOPLE {
            return Err(No::TooMuch);
        }
        let own: Vec<(i64, Option<i64>)> = people.iter().filter(|p| p.0 == self.account && self.time(p.2)).map(|p| (p.2, p.3)).collect();
        let there = if !own.is_empty() {
            spans(at, till, &own)
        } else if all && people.iter().all(|p| p.0.is_empty()) {
            vec![Span { from: at, to: till.filter(|t| *t > at), by: till.filter(|t| *t > at) }]
        } else {
            return Ok(());
        };
        let videos = self.videos_of(Some(n))?;
        let mut take = || -> rusqlite::Result<()> {
            for s in &there {
                let Some(location) = self.visit(s.from, s.to, location, world)? else { continue };
                for (who, called, at, till) in people.iter().filter(|p| p.0 != self.account).collect::<Vec<_>>() {
                    let till = till.filter(|t| t > at);
                    if !self.time(*at) || s.by.is_some_and(|by| *at >= by) || till.is_some_and(|t| t <= s.from) {
                        continue;
                    }
                    let from = (*at).max(s.from);
                    let to = till.map(|t| s.by.map_or(t, |by| t.min(by)));
                    self.together(&location, who, called, from, to.map(|to| (to, to - from)))?;
                }
                for (at, url, title) in videos.iter().filter(|(at, ..)| *at >= s.from && s.by.is_none_or(|by| *at <= by)) {
                    self.video(*at, url, title, &location)?;
                }
            }
            Ok(())
        };
        take().map_err(|e| no(&e))
    }

    fn videos_of(&self, visit: Option<i64>) -> Result<Vec<(i64, String, String)>, No> {
        let all = || -> rusqlite::Result<Vec<_>> {
            let mut q = self.db.prepare_cached("SELECT at, url, title FROM a_video WHERE visit IS ?1 ORDER BY n")?; // i18n: not shown (SQL)
            let rows = q.query_map([visit], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
            let (mut out, mut letters) = (Vec::new(), 0);
            for row in rows {
                let row = row?;
                letters += (row.1.len() + row.2.len()) as u64;
                out.push(row);
                // What is over is said by the check that follows.
                if letters > MOST_TEXT {
                    break;
                }
            }
            Ok(out)
        };
        all().map_err(|e| no(&e))
    }

    /// `mine`: the person said the file is the account's.
    fn done(mut self, source: Source, mine: bool) -> Result<Taken, No> {
        self.settle(mine)?;
        // These two write nothing of whose they are.
        let silent = matches!(source, Source::Vrcaa | Source::ActivityTools) && !mine && self.rows > 0;
        self.goes_on()?;
        if self.rows == 0 || silent {
            return Err(if self.others > 0 { No::OtherAccount } else if silent || self.unsaid > 0 { No::Unsaid(source) } else { No::Nothing });
        }
        self.db.execute_batch("DROP TABLE a_visit; DROP TABLE a_person; DROP TABLE a_video; DROP TABLE a_world; CREATE INDEX of_place ON gamelog_location (location); COMMIT;").map_err(|e| no(&e))?; // i18n: not shown (SQL)
        Ok(Taken { source, db: self.db, nameless: self.nameless, unsaid: self.unsaid })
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
            if n.is_multiple_of(1024) {
                self.out.goes_on()?;
            }
            f(self, r).map_err(|e| no(&e))?;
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
        // Beside these two its whole statistics lie in one text, which may be longer than anything else here and is not read.
        self.each("SELECT owner_user_id, version FROM vrcm_statistics LIMIT 100", &[], |_, r| { // i18n: not shown (SQL)
            owners.push((text(r, 0), number(r, 1)));
            Ok(())
        })?;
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
            for (table, column, only) in [("gamelog_location", "location", ""), ("gamelog_join_leave", "type", " WHERE type = 'OnPlayerJoined'")] { // i18n: not shown (SQL)
                if self.db.has(table, &[column]) {
                    self.out.unsaid += self.db.db.query_row(&format!("SELECT count(*) FROM {table}{only}"), [], |r| r.get::<_, i64>(0)).map(i64::unsigned_abs).map_err(|e| no(&e))?; // i18n: not shown (SQL)
                }
            }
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
        if self.db.has("location_history", &["worldId", "worldName"]) { // i18n: not shown (SQL)
            self.each("SELECT worldId, worldName FROM location_history", &[], |s, r| s.out.world(text(r, 0), "", &text(r, 1)))?; // i18n: not shown (SQL)
        }
        self.each("SELECT type, friendId, friendName, worldId, feedTimestamp FROM feed ORDER BY rowid", &[], |s, r| { // i18n: not shown (SQL)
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
            // The wall's clock, up to a day beside UTC's.
            let near = FIRST_DAY - DAY..=s.out.now + DAY;
            let Some(shown) = number(r, 4).and_then(|t| t.checked_mul(1000)).filter(|t| near.contains(t)) else { return Ok(()) };
            let at = s.wall.placed(shown, None);
            let world = text(r, 3);
            let called = if world.is_empty() { None } else { s.out.world_of(&world)? };
            s.out.feed(kind, at, &text(r, 1), &text(r, 2), &world, &called.unwrap_or_default().1, 0)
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
        self.each(&format!("SELECT Id, WorldId, WorldName, InstanceId, JoinedAt, LeftAt FROM WorldVisits WHERE {visits} = 0 ORDER BY Id"), &[], |s, r| { // i18n: not shown (SQL)
            let (Some(id), Some(at)) = (number(r, 0), s.wall.read(&text(r, 4), None)) else { return Ok(()) };
            let to = s.wall.read(&text(r, 5), Some(at));
            let location = Some(text(r, 3)).filter(|l| !l.is_empty()).unwrap_or_else(|| text(r, 1));
            s.out.aside(Some(id), at, to, &location, &text(r, 2)).map(drop)
        })?;
        // The visit looked at, by its number in the file and ours, and the last moment placed in it. Nobody is there before it begins, and the rows of
        // one visit are in their order: that tells an hour the night has twice apart.
        let mut there: Option<(i64, i64, i64)> = None;
        self.each(&format!("SELECT WorldVisitId, UserId, DisplayName, JoinedAt, LeftAt FROM PlayerSessions WHERE {people} = 0 ORDER BY WorldVisitId, rowid"), &[], |s, r| { // i18n: not shown (SQL)
            let Some((visit, from)) = s.in_order(&mut there, number(r, 0), &text(r, 3))? else { return Ok(()) };
            let to = s.wall.read(&text(r, 4), Some(from));
            s.out.in_visit(visit, &text(r, 1), &text(r, 2), from, to).map(drop)
        })?;
        if self.db.has("VideoRecords", &["DetectedAt", "Url", "Title", "WorldVisitId"]) {
            (there, self.wall.last) = (None, None);
            // Of no visit: by the order among themselves.
            let mut loose = None;
            self.each("SELECT DetectedAt, Url, Title, WorldVisitId FROM VideoRecords ORDER BY WorldVisitId, Id", &[], |s, r| { // i18n: not shown (SQL)
                if let Some((visit, at)) = s.in_order(&mut there, number(r, 3), &text(r, 0))? {
                    return s.out.played(Some(visit), at, &text(r, 1), &text(r, 2));
                }
                if there.is_some() {
                    return Ok(());
                }
                s.wall.last = loose;
                let Some(at) = s.wall.read(&text(r, 0), None) else { return Ok(()) };
                loose = Some(at);
                s.out.played(None, at, &text(r, 1), &text(r, 2))
            })?;
        }
        Ok(())
    }

    /// The moment `at` of the visit `id` of the file, and that visit; `there`: the visit of the row before, and the moment placed then.
    fn in_order(&mut self, there: &mut Option<(i64, i64, i64)>, id: Option<i64>, at: &str) -> rusqlite::Result<Option<(i64, i64)>> {
        if there.map(|t| t.0) != id {
            *there = match id {
                Some(id) => self.out.begun(id)?.map(|(n, at)| (id, n, at)),
                None => None,
            };
        }
        let Some((_, visit, last)) = there else { return Ok(None) };
        self.wall.last = Some(*last);
        let Some(at) = self.wall.read(at, None) else { return Ok(None) };
        *last = at;
        Ok(Some((*visit, at)))
    }

    /// VRChat Albums keeps the lines of VRChat's log: worlds entered, people come and gone. Who came and went belongs to the world entered last.
    fn albums(&mut self) -> Result<(), No> {
        let mut visit: Option<i64> = None;
        // Who is there, by id and by name.
        let mut there: HashMap<String, i64> = HashMap::new();
        let mut crowd = false;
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
                visit = Some(s.out.aside(None, at, None, &location, &called)?);
                return Ok(());
            }
            let Some(visit) = visit else { return Ok(()) };
            let key = if id.is_empty() { called.clone() } else { id.clone() };
            if kind == Some(1) {
                crowd |= there.len() >= MOST_PEOPLE;
                if !crowd {
                    there.insert(key, s.out.in_visit(visit, &id, &called, at, None)?);
                }
            } else if let Some(person) = there.remove(&key) {
                s.out.left_at(person, at)?;
            }
            Ok(())
        })?;
        if crowd { Err(No::TooMuch) } else { Ok(()) }
    }

    /// VRC PhotoN: the visits its pictures belong to, in seconds of UTC.
    fn photon(&mut self) -> Result<(), No> {
        let ms = |r: &Row, i: usize| number(r, i).and_then(|t| t.checked_mul(1000));
        self.each("SELECT id, world_id, name FROM worlds", &[], |s, r| s.out.world(number(r, 0), &text(r, 1), &text(r, 2)))?; // i18n: not shown (SQL)
        self.each("SELECT id, world_id, instance_id, started_at, ended_at FROM sessions ORDER BY id", &[], |s, r| { // i18n: not shown (SQL)
            let (Some(id), Some(at)) = (number(r, 0), ms(r, 3)) else { return Ok(()) };
            let Some((world, called)) = s.out.world_of(number(r, 1))? else { return Ok(()) };
            let instance = text(r, 2);
            let location = if instance.is_empty() { world } else { format!("{world}:{instance}") };
            s.out.aside(Some(id), at, ms(r, 4), &location, &called).map(drop)
        })?;
        self.each("SELECT session_id, user_id, display_name, joined_at, left_at FROM session_players ORDER BY id", &[], |s, r| { // i18n: not shown (SQL)
            let (Some(id), Some(from)) = (number(r, 0), ms(r, 3)) else { return Ok(()) };
            let Some((visit, _)) = s.out.begun(id)? else { return Ok(()) };
            s.out.in_visit(visit, &text(r, 1), &text(r, 2), from, ms(r, 4)).map(drop)
        })
    }
}

#[cfg(test)]
mod tests;
