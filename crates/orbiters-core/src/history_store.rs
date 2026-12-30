//! Orbiters - N4N0's own history of a VRChat account (batch 1214, owner: "make sure our database is as optimized as
//! possible so we have very low working overhead … the friend presence heatmap … displays instantly with 0 visible load").
//!
//! One SQLite file per account (`<config>/social/history-<hash>.sqlite3`), kept apart as the presence history was
//! (`docs/vrchat-accounts.md`), durable: never swept, never deleted on sign-out. It holds canonical UTC intervals, each
//! tagged with the recorder that saw it ([`Source`]): N4N0's own live list, and what VRCX, VRCX-0 and VRCNext recorded on
//! this computer. A heatmap reads a few hundred rows of one person (clustered `WITHOUT ROWID` keys) plus the account's
//! watched stretches, held in memory by the reader, and aggregates them with a time-zone table instead of a system call
//! per hour (`presence_history::local_offsets`).
//!
//! What changed from `presence-<hash>.sqlite3`: the watched time is one row per stretch for the whole list, not one per
//! friend per stretch (about 3,800 rows a day, which hit its 200,000-row cap and deleted history after some 50 days);
//! friends' membership of the list is one row per friendship. The mirror preserves intervals contributed by another computer.
//!
//! A save of the live list writes what changed, never a row per friend online (b1241: with 100 online that was 4.6 MB a
//! minute). Who is online now is in `open_now`, with one row for how far they were all seen; [`Reader`] puts the two
//! together, and what a crash leaves open ends there too. `sessions` alone is right again when a session ends, and never
//! more than [`CARRY_EVERY_SECS`] behind: that is what another computer and an earlier version read.

use crate::foreign::choice::{Choice, FIRST, PLACES};
use crate::locks::*;
use crate::presence_history::{self as ph, ExternalAll, Interval, PersonPresenceRaw, Sources};
use crate::vrchat_accounts;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// An open history (for crates that do not name SQLite themselves).
pub type Store = Connection;

/// Who saw it: a row's `source`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[repr(i64)]
pub enum Source {
    N4n0 = 0,
    Vrcx = 1,
    Vrcx0 = 2,
    Vrcnext = 3,
    // From here on, a number a version of before 0.3.18 does not know: such rows go to another of the person's computers under a kind of their
    // own (`orbiters_records`).
    /// A fork of VRCX-0 with its own folder.
    Vrcx0Nanashi = 4,
    // Only imported ([`crate::foreign`]). (Rows with a number this version does not know wait in `device_deferred`.)
    Vrcm = 5,
    Vrcaa = 6,
    ActivityTools = 7,
    Timeline = 8,
    Albums = 9,
    PhotoN = 10,
}

impl Source {
    pub const ALL: [Source; 11] = [
        Source::N4n0,
        Source::Vrcx,
        Source::Vrcx0,
        Source::Vrcnext,
        Source::Vrcx0Nanashi,
        Source::Vrcm,
        Source::Vrcaa,
        Source::ActivityTools,
        Source::Timeline,
        Source::Albums,
        Source::PhotoN,
    ];

    /// Whether its data only comes in by an import the person asks for: its database is never kept up with, nor written to.
    pub fn import_only(self) -> bool {
        self as i64 >= Source::Vrcm as i64
    }

    /// Of those, the ones that keep when the friends came and went.
    pub fn keeps_friends(self) -> bool {
        matches!(self, Source::Vrcm | Source::Vrcaa)
    }

    pub fn from_i64(v: i64) -> Option<Source> {
        Self::ALL.into_iter().find(|s| *s as i64 == v)
    }

    /// Its name in the store's `meta` keys and the app's log.
    pub fn key(self) -> &'static str {
        match self {
            Source::N4n0 => "n4n0",       // i18n: not shown (a key)
            Source::Vrcx => "vrcx",       // i18n: not shown (a key)
            Source::Vrcx0 => "vrcx0",     // i18n: not shown (a key)
            Source::Vrcnext => "vrcnext", // i18n: not shown (a key)
            Source::Vrcx0Nanashi => "vrcx0nanashi", // i18n: not shown (a key)
            Source::Vrcm => "vrcm", // i18n: not shown (a key)
            Source::Vrcaa => "vrcaa", // i18n: not shown (a key)
            Source::ActivityTools => "activitytools", // i18n: not shown (a key)
            Source::Timeline => "vrctimeline", // i18n: not shown (a key)
            Source::Albums => "vrcalbums", // i18n: not shown (a key)
            Source::PhotoN => "vrcphoton", // i18n: not shown (a key)
        }
    }

    pub(crate) fn mark(self, sources: &mut Sources) {
        match self {
            Source::N4n0 => sources.n4n0 = true,
            Source::Vrcx => sources.vrcx = true,
            Source::Vrcx0 => sources.vrcx0 = true,
            Source::Vrcnext => sources.vrcnext = true,
            _ => sources.others |= 1 << self as i64,
        }
    }
}

/// `observed.kind`: the friends list was watched (anyone on it seen online or offline).
pub const WATCHED: i64 = 0;
/// `observed.kind`: the account's own state in VRChat was known.
pub const OWNER_KNOWN: i64 = 1;
/// The end of a membership that has not ended.
pub const OPEN: i64 = i64::MAX;

/// The store's schema version (`PRAGMA user_version`). 1: nightly.53's store (presence and four placeholders) and
/// nightly.54's (import tables), both marked 1; 2: the schema runs again on either, so a .53 store gets the import tables;
/// 3: the imported tables hold one row per recorder (they held one row with a mask of recorders): [`repair_v2`];
/// 4: the full-text table `search` is gone (batch 1214 review: nothing ever wrote or read it; the history's searches read
/// and merge the rows, 5-160 ms on a whole store of three tools' years);
/// 5 (b1215/optim-db): indexes for the worn avatars by recorder and time, the avatars newest first and the open
/// memberships (schema.sql's end);
/// 6 (b1215/misc): `seen_worlds`, the worlds whose details the person looked at in Worlds in 3D;
/// 7 (b1215/auto): the account's automations and what they did ([`crate::automation_store`]);
/// 8 (b1235/databases): `friend_events`, what N4N0 itself saw VRChat say of the friends ([`crate::friend_journal`]);
/// 9 (b1237/automation): `flows` and `flow_log`, the Automation page's flows ([`crate::automation_store`]);
/// 10 (b1241/presence-writes): `open_now`, who is online now ([`apply_live`]). An earlier version opens such a store and
/// leaves the table alone.
pub(crate) const VERSION: i64 = 10;

/// The tables Home's import writes, as version 2 had them (one row, a `source_mask` of the recorders that had it).
const IMPORT_TABLES: [&str; 6] = ["stays", "met", "watched", "worn", "favorites", "places"]; // i18n: not shown (SQL and the store's own keys)

pub(crate) const SCHEMA: &str = include_str!("history_store/schema.sql"); // i18n: not shown (a file name)

/// Where `account`'s history lives.
pub fn file(account: &str) -> PathBuf {
    file_in(&crate::paths::config_dir(), account)
}

pub fn file_in(dir: &Path, account: &str) -> PathBuf {
    store_in(&dir.join("social"), account)
}

/// The same in the folder of the stores itself.
pub fn store_in(social: &Path, account: &str) -> PathBuf {
    social.join(format!("history-{}.sqlite3", vrchat_accounts::friend_hash(account)))
}

/// One opening at a time creates the file, so two threads never race the page size and the first WAL switch.
static CREATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn pragmas(conn: &Connection) -> rusqlite::Result<()> {
    conn.busy_timeout(std::time::Duration::from_secs(8))?;
    // A small page cache: a heatmap reads a few pages, the reader keeps what it needs in its own structures.
    conn.execute_batch("PRAGMA synchronous = NORMAL; PRAGMA temp_store = MEMORY; PRAGMA cache_size = -4096; PRAGMA mmap_size = 0;") // i18n: not shown (SQL)
}

/// The writes of ours that may take long say here which they are: SQLite tells one that waits only that another writes.
static HELD: std::sync::Mutex<Held> = std::sync::Mutex::new(Held { now: None, last: None });

struct Held {
    now: Option<(&'static str, Instant)>,
    /// The last that took a second or more: how long, and when it ended.
    last: Option<(&'static str, Duration, Instant)>,
}

/// One such write, from its lock to its end.
pub(crate) struct Holds;

pub(crate) fn holds(work: &'static str) -> Holds {
    HELD.locked().now = Some((work, Instant::now()));
    Holds
}

impl Drop for Holds {
    fn drop(&mut self) {
        let mut held = HELD.locked();
        if let Some((work, since)) = held.now.take().filter(|n| n.1.elapsed() >= Duration::from_secs(1)) {
            held.last = Some((work, since.elapsed(), Instant::now()));
        }
    }
}

/// Which write of this process held a store until now or within the last ten seconds, and for how long; none: another program's, or a
/// disk that stands still.
pub fn held_by() -> Option<(&'static str, Duration)> {
    let held = HELD.locked();
    let now = held.now.map(|(work, since)| (work, since.elapsed()));
    now.or_else(|| held.last.filter(|l| l.2.elapsed() < Duration::from_secs(10)).map(|l| (l.0, l.1)))
}

/// Another writes: the same write may go through later.
pub fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(
        e,
        rusqlite::Error::SqliteFailure(err, _)
            if matches!(err.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

/// Opens (creating it, with its schema) the history at `path` for writing. The legacy presence store beside it is taken in
/// once ([`take_in_legacy`]).
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let _create = CREATE.locked();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let fresh = !path.is_file();
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    if fresh {
        // 8 KB pages: a person's rows of years fit in a few of them (set before the first table).
        conn.execute_batch("PRAGMA page_size = 8192;")?; // i18n: not shown (SQL)
    }
    pragmas(&conn)?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?; // i18n: not shown (SQL)
    if version < VERSION {
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 1000;")?; // i18n: not shown (SQL)
        migrate(&conn)?;
    }
    Ok(conn)
}

/// The schema (every statement idempotent) and the new version in one transaction: another process opening the same
/// store waits, and a failure leaves the old version for the next start.
fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("BEGIN IMMEDIATE;")?; // i18n: not shown (SQL)
    let _holds = holds("a new version of the store"); // i18n: not shown (the log)
    let done = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).and_then(|now| { // i18n: not shown (SQL)
        if now >= VERSION {
            return Ok(());
        }
        let masked = vrchat_accounts::table_has_column(conn, "stays", "source_mask"); // i18n: not shown (SQL and the store's own keys)
        if masked {
            for t in IMPORT_TABLES {
                conn.execute_batch(&format!("ALTER TABLE {t} RENAME TO {t}_v2;"))?; // i18n: not shown (SQL)
            }
        }
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch("DROP TABLE IF EXISTS search;")?; // i18n: not shown (SQL)
        if masked {
            let r = repair_v2(conn)?;
            crate::log_info!(
                "history: imported rows kept one per recorder: {before} rows held {seen} recorders' records, now {after} rows ({merged} records of one recorder seen twice made one)", // i18n: not shown (the log)
                before = r.0,
                seen = r.1,
                after = r.2,
                merged = r.1 - r.2,
            );
            set_meta(conn, "repair_v3", &format!("{} {} {}", r.0, r.1, r.2))?; // i18n: not shown (SQL and the store's own keys)
            // Version 2 kept no instance of a visit: each recorder imported is read again by itself (Home goes on with an
            // import marked under way), which fills it in; until then its rows are read as they are.
            for src in Source::ALL {
                if meta(conn, &format!("imported:{}", src.key())).is_some() { // i18n: not shown (SQL and the store's own keys)
                    set_meta(conn, &format!("import_run:{}", src.key()), "repair 0")?; // i18n: not shown (SQL and the store's own keys)
                }
            }
        }
        conn.execute_batch(&format!("PRAGMA user_version = {VERSION};")) // i18n: not shown (SQL)
    });
    match done {
        Ok(()) => conn.execute_batch("COMMIT;"), // i18n: not shown (SQL)
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK;"); // i18n: not shown (SQL)
            Err(e)
        }
    }
}

/// The one-time repair of a version-2 store (nightly.54 to .64), inside [`migrate`]'s transaction: each `<table>_v2` row
/// becomes one row for each recorder in its mask, and the `_v2` tables go. Two rows of one recorder that were the same
/// thing read twice (a stay read before the recorder knew its length, then again after: version 2 keyed rows by their
/// length too) become one, with the length known and the name kept. Nothing else is dropped: every recorder keeps every
/// record it had. Returns (rows before, recorders' records in them, rows after).
fn repair_v2(conn: &Connection) -> rusqlite::Result<(i64, i64, i64)> {
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0));
    let (mut before, mut seen, mut after) = (0, 0, 0);
    for t in IMPORT_TABLES {
        before += count(&format!("SELECT count(*) FROM {t}_v2"))?; // i18n: not shown (SQL)
    }
    for src in Source::ALL {
        let (b, s) = (1i64 << src as i64, src as i64);
        for t in IMPORT_TABLES {
            seen += conn.query_row(&format!("SELECT count(*) FROM {t}_v2 WHERE source_mask & ?1"), [b], |r| r.get::<_, i64>(0))?; // i18n: not shown (SQL)
        }
        let longer = "seconds = max(seconds, excluded.seconds), name = CASE WHEN name = '' THEN excluded.name ELSE name END"; // i18n: not shown (SQL)
        for sql in [
            format!("INSERT INTO stays (start_at, world, source, seconds, name) SELECT start_at, world, {s}, seconds, name FROM stays_v2 WHERE source_mask & {b} ORDER BY seconds DESC ON CONFLICT (start_at, world, source) DO UPDATE SET {longer}"), // i18n: not shown (SQL and the store's own keys)
            format!("INSERT INTO met (user_idx, start_at, source, seconds, name) SELECT user_idx, start_at, {s}, seconds, name FROM met_v2 WHERE source_mask & {b} ORDER BY seconds DESC ON CONFLICT (user_idx, start_at, source) DO UPDATE SET {longer}"), // i18n: not shown (SQL and the store's own keys)
            format!("INSERT INTO watched (at, url, source, title, world) SELECT at, url, {s}, title, world FROM watched_v2 WHERE source_mask & {b} ON CONFLICT (at, url, source) DO NOTHING"), // i18n: not shown (SQL and the store's own keys)
            format!("INSERT INTO worn (avatar, at, source, seconds, name) SELECT avatar, at, {s}, seconds, name FROM worn_v2 WHERE source_mask & {b} ON CONFLICT (avatar, at, source) DO UPDATE SET {longer}"), // i18n: not shown (SQL and the store's own keys)
            format!("INSERT INTO favorites (world, list, source, name) SELECT world, list, {s}, name FROM favorites_v2 WHERE source_mask & {b} ON CONFLICT (world, list, source) DO NOTHING"), // i18n: not shown (SQL and the store's own keys)
            format!("INSERT INTO places (user_idx, at, together, location, source, world_name) SELECT user_idx, at, together, location, {s}, world_name FROM places_v2 WHERE source_mask & {b} ON CONFLICT (user_idx, at, together, location, source) DO NOTHING"), // i18n: not shown (SQL and the store's own keys)
        ] {
            conn.execute(&sql, [])?; // i18n: not shown (SQL)
        }
    }
    for t in IMPORT_TABLES {
        after += count(&format!("SELECT count(*) FROM {t}"))?; // i18n: not shown (SQL)
        conn.execute_batch(&format!("DROP TABLE {t}_v2;"))?; // i18n: not shown (SQL)
    }
    Ok((before, seen, after))
}

/// A reading connection to an existing history (none when there is no file yet).
pub fn open_reader(path: &Path) -> Option<Connection> {
    if !path.is_file() {
        return None;
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    pragmas(&conn).ok()?;
    conn.execute_batch("PRAGMA query_only = ON;").ok()?; // i18n: not shown (SQL)
    Some(conn)
}

pub fn meta(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT val FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional().ok().flatten() // i18n: not shown (SQL)
}

pub fn set_meta(conn: &Connection, key: &str, val: &str) -> rusqlite::Result<()> {
    conn.execute("INSERT INTO meta (key, val) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET val = excluded.val", params![key, val])?; // i18n: not shown (SQL)
    Ok(())
}

/// The row number of a VRChat user in the store, made the first time.
pub fn user_idx(conn: &Connection, vrc_id: &str) -> rusqlite::Result<i64> {
    if let Some(id) = find_user(conn, vrc_id) {
        return Ok(id);
    }
    conn.execute("INSERT INTO users (vrc_id) VALUES (?1)", [vrc_id])?; // i18n: not shown (SQL)
    Ok(conn.last_insert_rowid())
}

pub fn find_user(conn: &Connection, vrc_id: &str) -> Option<i64> {
    let mut q = conn.prepare_cached("SELECT id FROM users WHERE vrc_id = ?1").ok()?; // i18n: not shown (SQL)
    q.query_row([vrc_id], |r| r.get(0)).optional().ok().flatten()
}

// ---------------------------------------------------------------------------------------------------------------------
// Worlds visited and seen (batch 1215).

/// The worlds (ids, lower case) the store knows an instance of was entered: N4N0's own stays and every recorder's imported ones.
pub fn visited_worlds(conn: &Connection) -> rusqlite::Result<std::collections::HashSet<String>> {
    let mut q = conn.prepare("SELECT DISTINCT world FROM stays")?; // i18n: not shown (SQL)
    let rows = q.query_map([], |r| r.get::<_, String>(0))?;
    rows.map(|w| w.map(|w| w.to_ascii_lowercase())).collect()
}

/// The worlds (ids, lower case) whose details the person looked at in Worlds in 3D.
pub fn seen_worlds(conn: &Connection) -> rusqlite::Result<std::collections::HashSet<String>> {
    let mut q = conn.prepare("SELECT world FROM seen_worlds")?; // i18n: not shown (SQL)
    let rows = q.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

/// `world` was looked at, at `at` (Unix seconds): one row per world, its first and last look and how many.
pub fn mark_seen(conn: &Connection, world: &str, at: i64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO seen_worlds (world, first_at, last_at, looks) VALUES (?1, ?2, ?2, 1) ON CONFLICT (world) DO UPDATE SET last_at = max(last_at, excluded.last_at), looks = looks + 1", // i18n: not shown (SQL)
        params![world.to_ascii_lowercase(), at],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------------
// N4N0's own live list.

/// How long between two looks at the list may still be one watched stretch (an app restart, a sleep or a lost
/// connection longer than this ends it: what happened then is unknown).
pub const MAX_GAP_SECS: i64 = ph::MAX_HEARTBEAT_GAP_SECS;

/// What N4N0's live friends list showed since the last batch, for [`apply_live`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveBatch {
    /// The watched stretch `(start, end)` of the list.
    pub watched: Option<(i64, i64)>,
    /// The stretch in which the account's own state was known.
    pub owner_known: Option<(i64, i64)>,
    /// Who is online, from when (the account itself among them while it is in VRChat): `(user, start, end)`.
    pub online: Vec<(String, i64, i64)>,
    /// Who came onto the list, when.
    pub joined: Vec<(String, i64)>,
    /// Who went off it, last seen when.
    pub left: Vec<(String, i64)>,
    /// The first look of a stretch: everyone on the list (a membership left open by an earlier stretch for anyone else
    /// ends where that stretch ended).
    pub run_roster: Option<Vec<String>>,
    /// How many came online or went offline since the look before.
    pub moved: usize,
}

impl LiveBatch {
    pub fn is_empty(&self) -> bool {
        self.watched.is_none() && self.owner_known.is_none() && self.online.is_empty() && self.joined.is_empty() && self.left.is_empty() && self.run_roster.is_none()
    }
}

/// Turns looks at the live list into stretches, never across a gap longer than [`MAX_GAP_SECS`] and never past the last
/// look (recorded once for the list instead of once per friend).
#[derive(Default)]
pub struct LiveRecorder {
    account: Option<String>,
    last_at: Option<i64>,
    watched_start: Option<i64>,
    owner_known_start: Option<i64>,
    online: HashMap<String, i64>,
    roster: HashSet<String>,
    new_run: bool,
}

impl LiveRecorder {
    pub fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    pub fn is_active(&self) -> bool {
        self.account.is_some() && self.watched_start.is_some()
    }

    /// Ends everything at the last look (sign-out, a list that is not live, another account, shutdown).
    pub fn terminate(&mut self) {
        *self = Self::default();
    }

    fn end_run(&mut self) {
        self.watched_start = None;
        self.owner_known_start = None;
        self.online.clear();
        self.roster.clear();
        self.new_run = true;
    }

    /// One look at the live list of `account` at `now`: `friends` as `(id, in game)`.
    pub fn observe(&mut self, account: &str, now: i64, friends: &[(String, bool)], owner_observable: bool, owner_online: bool) -> LiveBatch {
        if self.account.as_deref() != Some(account) {
            *self = Self { account: Some(account.to_string()), new_run: true, ..Self::default() };
        }
        if let Some(prev) = self.last_at {
            if now < prev || now - prev > MAX_GAP_SECS {
                self.end_run();
            }
        }
        let mut batch = LiveBatch::default();
        let present: HashSet<String> = friends
            .iter()
            .filter(|(id, _)| vrchat_accounts::is_user_id(id) && !crate::service_accounts::is_service(id))
            .map(|(id, _)| id.clone())
            .collect();
        let last = self.last_at.unwrap_or(now);
        for id in self.roster.difference(&present) {
            batch.left.push((id.clone(), last));
        }
        for id in present.difference(&self.roster) {
            batch.joined.push((id.clone(), now));
        }
        batch.left.sort();
        batch.joined.sort();
        if self.new_run {
            let mut all: Vec<String> = present.iter().cloned().collect();
            all.sort();
            batch.run_roster = Some(all);
            self.new_run = false;
        }
        let in_game: HashSet<&str> = friends.iter().filter(|(id, on)| *on && present.contains(id)).map(|(id, _)| id.as_str()).collect();
        let owner_ok = owner_observable && vrchat_accounts::is_user_id(account);
        let before = self.online.len();
        self.online.retain(|id, _| in_game.contains(id.as_str()) || (owner_ok && owner_online && id == account));
        let stayed = self.online.len();
        for id in &in_game {
            self.online.entry((*id).to_string()).or_insert(now);
        }
        if owner_ok && owner_online {
            self.online.entry(account.to_string()).or_insert(now);
        }
        batch.moved = (before - stayed) + (self.online.len() - stayed);
        self.owner_known_start = if owner_ok { Some(self.owner_known_start.unwrap_or(now)) } else { None };
        self.watched_start = Some(self.watched_start.unwrap_or(now));
        self.roster = present;
        self.last_at = Some(now);
        self.fill(&mut batch, now);
        batch
    }

    /// Carries what is open to `now` when no new look came (within [`MAX_GAP_SECS`]; after a longer silence, ends it).
    pub fn heartbeat(&mut self, now: i64) -> Option<LiveBatch> {
        self.account.as_ref()?;
        let prev = self.last_at?;
        self.watched_start?;
        if now <= prev {
            return None;
        }
        if now - prev > MAX_GAP_SECS {
            self.end_run();
            self.last_at = None;
            return None;
        }
        self.last_at = Some(now);
        let mut batch = LiveBatch::default();
        self.fill(&mut batch, now);
        Some(batch)
    }

    fn fill(&self, batch: &mut LiveBatch, now: i64) {
        batch.watched = self.watched_start.map(|s| (s, now));
        batch.owner_known = self.owner_known_start.map(|s| (s, now));
        let mut online: Vec<(String, i64, i64)> = self.online.iter().map(|(id, s)| (id.clone(), *s, now)).collect();
        online.sort();
        batch.online = online;
    }
}

/// Batches waiting for the writer, kept small: stretches by their start (the latest end wins), list changes in order.
#[derive(Default, Debug)]
pub struct Pending {
    watched: HashMap<i64, i64>,
    owner_known: HashMap<i64, i64>,
    online: HashMap<(String, i64), Seen>,
    changes: Vec<Change>,
    /// The number of the newest look, and when it was. Every look names everyone online, so who is not in the newest one
    /// is no longer.
    look: u64,
    at: i64,
    moved: usize,
    /// The list is no longer watched ([`Pending::end_run`]).
    ended: bool,
}

/// How far somebody was seen online, and in which look last.
#[derive(Clone, Copy, Debug)]
struct Seen {
    end: i64,
    look: u64,
}

#[derive(Clone, Debug)]
enum Change {
    Roster(Vec<String>, i64),
    Joined(String, i64),
    Left(String, i64),
}

impl Pending {
    pub fn add(&mut self, b: LiveBatch) {
        let keep = |m: &mut HashMap<i64, i64>, (s, e): (i64, i64)| {
            let v = m.entry(s).or_insert(e);
            *v = (*v).max(e);
        };
        if let Some(roster) = b.run_roster {
            self.changes.push(Change::Roster(roster, b.watched.map_or(0, |w| w.0)));
        }
        self.look += 1;
        self.moved += b.moved;
        if let Some(w) = b.watched {
            self.at = w.1;
            keep(&mut self.watched, w);
        }
        if let Some(o) = b.owner_known {
            keep(&mut self.owner_known, o);
        }
        for (id, s, e) in b.online {
            let v = self.online.entry((id, s)).or_insert(Seen { end: e, look: 0 });
            *v = Seen { end: v.end.max(e), look: self.look };
        }
        self.changes.extend(b.left.into_iter().map(|(id, at)| Change::Left(id, at)));
        self.changes.extend(b.joined.into_iter().map(|(id, at)| Change::Joined(id, at)));
    }

    /// The list is no longer watched (the recorder ended: sign-out, another account, a sleep, a quit): everyone online ends
    /// where they were last seen.
    pub fn end_run(&mut self) {
        self.look += 1;
        self.ended = true;
    }

    pub fn is_empty(&self) -> bool {
        self.watched.is_empty() && self.owner_known.is_empty() && self.online.is_empty() && self.changes.is_empty() && !self.ended
    }

    /// What changed since the last flush (the writer flushes early past a number of them). Who only stays online is no
    /// change: with 64 of them every look was written at once.
    pub fn len(&self) -> usize {
        self.watched.len() + self.owner_known.len() + self.moved + self.changes.len()
    }
}

/// How old what `sessions` says of an open session may get. A session's own row is written when it begins and when it ends;
/// between, at the first save of each such part of the clock's hour, so that two computers that record the same session
/// write it as often, and device sync, which goes by how often, keeps the longer one as it does today.
pub const CARRY_EVERY_SECS: i64 = 300;

/// The end of `sessions m`: of N4N0's own that are open, as far as they were all seen.
const END: &str = "max(m.end_at, coalesce((SELECT t.seen_at FROM open_now o JOIN open_now t ON t.user_idx = 0 AND t.start_at = 0 WHERE m.source = 0 AND o.user_idx = m.user_idx AND o.start_at = m.start_at), 0))"; // i18n: not shown (SQL)

/// Whether the store has `open_now` (one that only an earlier version opened has not). Asked of the file, not of what this
/// connection remembers of it.
fn has_open_now(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'open_now')", [], |r| r.get(0)) // i18n: not shown (SQL)
}

/// Ends in `sessions` itself all that is open in this store: for a copy of it, which is then what every version reads.
pub(crate) fn end_open(conn: &Connection) -> rusqlite::Result<()> {
    if !has_open_now(conn)? || !conn.query_row("SELECT EXISTS(SELECT 1 FROM open_now)", [], |r| r.get::<_, bool>(0))? { // i18n: not shown (SQL)
        return Ok(());
    }
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "INSERT INTO sessions (user_idx, source, start_at, end_at) -- i18n: not shown (SQL)
            SELECT o.user_idx, 0, o.start_at, max(o.start_at, t.seen_at) FROM open_now o JOIN open_now t ON t.user_idx = 0 AND t.start_at = 0 WHERE o.user_idx > 0
            ON CONFLICT (user_idx, source, start_at) DO UPDATE SET end_at = max(end_at, excluded.end_at);
        UPDATE users SET last_online_at = max(last_online_at, coalesce((SELECT seen_at FROM open_now WHERE user_idx = 0 AND start_at = 0), 0))
            WHERE id IN (SELECT user_idx FROM open_now WHERE user_idx > 0);
        DELETE FROM open_now;",
    )?;
    tx.commit()
}

/// Writes what the live list showed, in one transaction: stretches first (by their start: a later end extends them),
/// then who came onto or went off the list, in order.
///
/// Of who is online only what differs from the file is written: who came on (their session, and that it is open), who went
/// off (their session's end), and the one row that says how far all the open ones were seen. The file is asked what it holds
/// open each time, so whatever an earlier write, crash or refusal left there comes out right with the next one.
pub fn apply_live(conn: &mut Connection, pending: Pending) -> rusqlite::Result<usize> {
    apply_live_ref(conn, &pending)
}

fn apply_live_ref(conn: &mut Connection, pending: &Pending) -> rusqlite::Result<usize> {
    if pending.is_empty() {
        return Ok(0);
    }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let _holds = holds("the live list"); // i18n: not shown (the log)
    let mut rows = 0usize;
    {
        let src = Source::N4n0 as i64;
        let mut obs = tx.prepare_cached(
            "INSERT INTO observed (source, kind, start_at, end_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (source, kind, start_at) DO UPDATE SET end_at = max(end_at, excluded.end_at)", // i18n: not shown (SQL)
        )?;
        for (s, e) in &pending.watched {
            rows += obs.execute(params![src, WATCHED, s, e])?;
        }
        for (s, e) in &pending.owner_known {
            rows += obs.execute(params![src, OWNER_KNOWN, s, e])?;
        }
        let mut ses = tx.prepare_cached(
            "INSERT INTO sessions (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (user_idx, source, start_at) DO UPDATE SET end_at = max(end_at, excluded.end_at)", // i18n: not shown (SQL)
        )?;
        let mut last_online = tx.prepare_cached("UPDATE users SET last_online_at = max(last_online_at, ?2) WHERE id = ?1")?; // i18n: not shown (SQL)
        // Open in the file, by the row number of who it is; and how far they were seen.
        let mut open: HashSet<(i64, i64)> = HashSet::new();
        let mut on_users: HashMap<String, i64> = HashMap::new();
        for row in tx.prepare_cached("SELECT o.user_idx, o.start_at, u.vrc_id FROM open_now o JOIN users u ON u.id = o.user_idx")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? { // i18n: not shown (SQL)
            let (u, s, id): (i64, i64, String) = row?;
            open.insert((u, s));
            on_users.insert(id, u);
        }
        let seen_at: Option<i64> = tx.query_row("SELECT seen_at FROM open_now WHERE user_idx = 0 AND start_at = 0", [], |r| r.get(0)).optional()?; // i18n: not shown (SQL)
        let carry = seen_at.is_some_and(|t| t.div_euclid(CARRY_EVERY_SECS) != pending.at.div_euclid(CARRY_EVERY_SECS));
        // The clock was set back, and the one row with it: what it said goes to whoever it said it of.
        let back = seen_at.is_some_and(|t| t > pending.at);
        let mut begin = tx.prepare_cached("INSERT INTO open_now (user_idx, start_at) VALUES (?1, ?2)")?; // i18n: not shown (SQL)
        let mut finish = tx.prepare_cached("DELETE FROM open_now WHERE user_idx = ?1 AND start_at = ?2")?; // i18n: not shown (SQL)
        let mut anyone = false;
        for ((id, s), seen) in &pending.online {
            let u = match on_users.get(id.as_str()) {
                Some(u) => *u,
                None => {
                    let u = user_idx(&tx, id)?;
                    on_users.insert(id.clone(), u);
                    u
                }
            };
            let was = open.remove(&(u, *s));
            let is = seen.look == pending.look;
            anyone |= is;
            let end = seen_at.filter(|_| was).map_or(seen.end, |t| t.max(seen.end));
            if was && is {
                if carry || back {
                    rows += ses.execute(params![u, src, s, end])?;
                }
                if back {
                    last_online.execute(params![u, end])?;
                }
                continue;
            }
            rows += ses.execute(params![u, src, s, end])?;
            last_online.execute(params![u, end])?;
            if is {
                rows += begin.execute(params![u, s])?;
            } else if was {
                rows += finish.execute(params![u, s])?;
            }
        }
        // Open in the file and in none of these looks: they ended where the last save saw them.
        for (u, s) in open {
            if let Some(end) = seen_at {
                rows += ses.execute(params![u, src, s, end.max(s)])?;
                last_online.execute(params![u, end])?;
            }
            rows += finish.execute(params![u, s])?;
        }
        if anyone {
            rows += tx.execute("INSERT INTO open_now (user_idx, start_at, seen_at) VALUES (0, 0, ?1) ON CONFLICT (user_idx, start_at) DO UPDATE SET seen_at = excluded.seen_at", [pending.at])?; // i18n: not shown (SQL)
        } else if seen_at.is_some() {
            rows += finish.execute(params![0, 0])?;
        }
        for change in &pending.changes {
            match change {
                Change::Roster(present, start) => {
                    // Memberships still open from an earlier stretch, of people not on the list now: they ended where the
                    // last watched stretch before this one ended (when exactly in the gap is unknown, and unwatched).
                    let ended: i64 = tx
                        .query_row(
                            "SELECT max(end_at) FROM observed WHERE source = ?1 AND kind = ?2 AND start_at < ?3", // i18n: not shown (SQL)
                            params![src, WATCHED, start],
                            |r| r.get::<_, Option<i64>>(0),
                        )?
                        .unwrap_or(0);
                    let set: HashSet<&str> = present.iter().map(String::as_str).collect();
                    let open: Vec<(i64, String, i64)> = {
                        let mut q = tx.prepare_cached(
                            // The end written out (OPEN), so that the partial index `members_open` serves it.
                            "SELECT m.user_idx, u.vrc_id, m.start_at FROM members m JOIN users u ON u.id = m.user_idx WHERE m.source = ?1 AND m.end_at = 9223372036854775807", // i18n: not shown (SQL)
                        )?;
                        let r = q.query_map(params![src], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.flatten().collect();
                        r
                    };
                    for (u, id, s) in open {
                        if !set.contains(id.as_str()) {
                            rows += tx.execute("UPDATE members SET end_at = ?4 WHERE user_idx = ?1 AND source = ?2 AND start_at = ?3", params![u, src, s, ended.max(s)])?; // i18n: not shown (SQL)
                        }
                    }
                }
                Change::Joined(id, at) => {
                    let u = user_idx(&tx, id)?;
                    let open: bool = tx
                        .query_row("SELECT 1 FROM members WHERE user_idx = ?1 AND source = ?2 AND end_at = ?3", params![u, src, OPEN], |_| Ok(())) // i18n: not shown (SQL)
                        .optional()?
                        .is_some();
                    if !open {
                        rows += tx.execute("INSERT OR IGNORE INTO members (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4)", params![u, src, at, OPEN])?; // i18n: not shown (SQL)
                    }
                }
                Change::Left(id, at) => {
                    if let Some(u) = find_user(&tx, id) {
                        rows += tx.execute("UPDATE members SET end_at = max(start_at, ?3) WHERE user_idx = ?1 AND source = ?2 AND end_at = ?4", params![u, src, at, OPEN])?; // i18n: not shown (SQL)
                    }
                }
            }
        }
    }
    tx.commit()?;
    Ok(rows)
}

/// The writer's side: the account's history held open, and what waits to be written to it.
#[derive(Default)]
pub struct Writer {
    account: Option<String>,
    conn: Option<Connection>,
    pub pending: Pending,
    busy_flushes: u32,
}

impl Writer {
    /// The list is no longer watched: the next [`Writer::flush`] ends everyone's session where they were last seen.
    pub fn end_run(&mut self) {
        self.pending.end_run();
    }

    /// Writes what waits (the file opened, and the legacy store taken in, the first time).
    /// Transient `SQLite: DatabaseBusy` / `DatabaseLocked` contention keeps `self.pending` queued
    /// for the next flush instead of dropping live presence and roster rows.
    pub fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let Some(account) = self.account.clone() else {
            self.pending = Pending::default();
            return;
        };
        if self.conn.is_none() {
            match open_account(&account) {
                Ok(c) => self.conn = Some(c),
                Err(e) => {
                    if is_busy(&e) {
                        self.busy_flushes = self.busy_flushes.saturating_add(1);
                        if self.busy_flushes <= 2 {
                            crate::log_info!("history: database busy opening account file (attempt {n}), keeping pending rows", n = self.busy_flushes); // i18n: not shown (the log)
                        } else {
                            crate::log_warn!("history: the account's file could not be opened ({e})", e = e); // i18n: not shown (the log)
                        }
                    } else {
                        crate::log_warn!("history: the account's file could not be opened ({e})", e = e); // i18n: not shown (the log)
                        self.pending = Pending::default();
                    }
                    return;
                }
            }
        }
        if let Some(conn) = self.conn.as_mut() {
            match apply_live_ref(conn, &self.pending) {
                Ok(_) => {
                    self.pending = Pending::default();
                    self.busy_flushes = 0;
                }
                Err(e) if is_busy(&e) => {
                    self.busy_flushes = self.busy_flushes.saturating_add(1);
                    if self.busy_flushes <= 2 {
                        crate::log_info!("history: database busy during live flush (attempt {n}), keeping pending rows for retry", n = self.busy_flushes); // i18n: not shown (the log)
                    } else {
                        crate::log_warn!("history: the live list could not be written ({e})", e = e); // i18n: not shown (the log)
                    }
                }
                Err(e) => {
                    crate::log_warn!("history: the live list could not be written ({e})", e = e); // i18n: not shown (the log)
                    self.pending = Pending::default();
                    self.busy_flushes = 0;
                    self.conn = None;
                }
            }
        }
    }

    /// Another account from now on (what waited for the previous one is written first).
    pub fn switch(&mut self, account: &str) {
        if self.account.as_deref() != Some(account) {
            self.flush();
            if !self.pending.is_empty() && self.busy_flushes > 0 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                self.flush();
            }
            self.pending = Pending::default();
            self.busy_flushes = 0;
            self.account = Some(account.to_string());
            self.conn = None;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Another recorder's history (VRCX, VRCX-0, VRCNext), as derived by `presence_history::derive_*_all`.

/// Puts `ext` in the store as `source`'s rows for `account`, replacing what that source held: only rows that differ are
/// written (a second pass over an unchanged database writes nothing). Returns the rows written or deleted.
pub fn apply_external(conn: &mut Connection, account: &str, source: Source, ext: &ExternalAll, at: i64) -> rusqlite::Result<usize> {
    apply_external_if(conn, account, source, ext, at, false).map(Option::unwrap_or_default)
}

/// [`apply_external`] for the background pass: nothing is written (`None`) when, at the moment of writing, `source` is
/// imported or its import is under way (the pass read it before; the import's rows are newer: Astra #5).
pub fn apply_external_unless_imported(conn: &mut Connection, account: &str, source: Source, ext: &ExternalAll, at: i64) -> rusqlite::Result<Option<usize>> {
    apply_external_if(conn, account, source, ext, at, true)
}

fn apply_external_if(conn: &mut Connection, account: &str, source: Source, ext: &ExternalAll, at: i64, unless_imported: bool) -> rusqlite::Result<Option<usize>> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let _holds = holds("another program's history"); // i18n: not shown (the log)
    if unless_imported {
        let key = source.key();
        if meta(&tx, &format!("imported:{key}")).is_some() || meta(&tx, &format!("import_run:{key}")).is_some_and(|v| !v.is_empty()) { // i18n: not shown (SQL and the store's own keys)
            return Ok(None);
        }
    }
    let src = source as i64;
    let owner = user_idx(&tx, account)?;
    let mut sessions: HashMap<(i64, i64), i64> = HashMap::new();
    let mut members: HashMap<(i64, i64), i64> = HashMap::new();
    let mut unknown: HashMap<(i64, i64), i64> = HashMap::new();
    let mut observed: HashMap<(i64, i64), i64> = HashMap::new();
    for iv in &ext.owner_sessions {
        sessions.insert((owner, iv.start), iv.end);
    }
    for iv in &ext.uptime {
        observed.insert((WATCHED, iv.start), iv.end);
    }
    for iv in &ext.owner_observed {
        observed.insert((OWNER_KNOWN, iv.start), iv.end);
    }
    for p in &ext.people {
        if !vrchat_accounts::is_user_id(&p.user_id) || p.user_id == account {
            continue;
        }
        let u = user_idx(&tx, &p.user_id)?;
        for iv in &p.online {
            let v = sessions.entry((u, iv.start)).or_insert(iv.end);
            *v = (*v).max(iv.end);
        }
        if let Some(first) = p.first_seen {
            members.insert((u, first), OPEN);
        }
        for iv in &p.unknown {
            unknown.insert((u, iv.start), iv.end);
        }
    }
    // Rows are corrected only within the time this read covers: older ones the recorder no longer has (trimmed, or a
    // read that starts later) stay.
    let cover = ext.uptime.first().zip(ext.uptime.last()).map(|(a, b)| (a.start, b.end));
    let mut rows = 0usize;
    for (table, want) in [("sessions", &sessions), ("members", &members), ("unknown", &unknown)] {
        rows += replace_rows(&tx, table, "user_idx", src, want, cover)?;
    }
    rows += replace_rows(&tx, "observed", "kind", src, &observed, cover)?;
    set_meta(&tx, &format!("mirror:{}", source.key()), &at.to_string())?;
    tx.commit()?;
    Ok(Some(rows))
}

/// Reconcile the current recorder's covered rows. Never erase or shorten an
/// interval from another device using the same recorder type.
fn replace_rows(tx: &rusqlite::Transaction<'_>, table: &str, key_col: &str, src: i64, want: &HashMap<(i64, i64), i64>, cover: Option<(i64, i64)>) -> rusqlite::Result<usize> {
    let mut have: HashMap<(i64, i64), i64> = HashMap::new();
    {
        let mut q = tx.prepare(&format!("SELECT {key_col}, start_at, end_at FROM {table} WHERE source = ?1"))?; // i18n: not shown (SQL)
        for row in q.query_map([src], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))? {
            let (k, e): ((i64, i64), i64) = row?;
            have.insert(k, e);
        }
    }
    let mut rows = 0usize;
    {
        // A recorder only corrects its local observations. Another device can use the
        // very same source number for an entirely different recorder database.
        let provenance = tx.table_exists(None, "device_peer_intervals")?;
        // A store from the earlier sync build can be opened by the importer
        // before the sync worker has had a chance to migrate it.
        let untracked = !provenance && tx.table_exists(None, "device_changes")?;
        let mut protected = if provenance {
            Some(tx.prepare("SELECT 1 FROM device_peer_intervals WHERE kind=?1 AND subject=?2 AND source=?3 AND start_at=?4")?) // i18n: not shown (SQL)
        } else {
            None
        };
        let mut from_peer = |k: &(i64, i64)| -> rusqlite::Result<bool> {
            match &mut protected {
                Some(q) => q.exists(params![table, k.0, src, k.1]),
                None => Ok(untracked),
            }
        };
        let mut del = tx.prepare(&format!("DELETE FROM {table} WHERE {key_col} = ?1 AND source = ?2 AND start_at = ?3"))?; // i18n: not shown (SQL)
        let covered = |start: i64| cover.is_some_and(|(a, b)| start >= a && start <= b);
        for (k, _) in have.iter().filter(|(k, _)| !want.contains_key(k) && covered(k.1)) {
            if !from_peer(k)? {
                rows += del.execute(params![k.0, src, k.1])?;
            }
        }
        let mut put = tx.prepare(&format!("INSERT INTO {table} ({key_col}, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO UPDATE SET end_at=excluded.end_at"))?; // i18n: not shown (SQL)
        for (k, e) in want.iter().filter(|(k, e)| have.get(k) != Some(e)) {
            if have.get(k).is_some_and(|old| old > e) && from_peer(k)? {
                continue;
            }
            rows += put.execute(params![k.0, src, k.1, e])?;
        }
    }
    Ok(rows)
}

/// When `source` was last put in the store from its own database (none: never).
pub fn mirrored_at(conn: &Connection, source: Source) -> Option<i64> {
    meta(conn, &format!("mirror:{}", source.key())).and_then(|v| v.parse().ok())
}

/// What one pass over another recorder's database did (for the app's log: numbers only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirrorReport {
    pub source: Source,
    /// Rows written or deleted in the store (0: nothing had changed).
    pub rows: usize,
    pub people: usize,
    pub millis: u64,
    /// Why it was not read (unchanged since the last pass, no room for a copy…).
    pub skipped: Option<&'static str>,
    /// Whether its app held it, so that a copy was read.
    pub copied: bool,
}

/// The recorders of `account` on this computer and their databases.
pub fn detected(account: &str) -> Vec<(Source, PathBuf)> {
    let mut out = Vec::new();
    for (variant, path) in vrchat_accounts::vrcx_dbs() {
        out.push((variant.stored(), path));
    }
    if let Some(path) = vrchat_accounts::vrcnext_dir().and_then(|dir| vrchat_accounts::vrcnext_db_for_account(&dir, account)) {
        if path.is_file() {
            out.push((Source::Vrcnext, path));
        }
    }
    out
}

/// A database's size and times with its write-ahead log: when it is the same, nothing was added.
fn signature(path: &Path) -> String {
    let part = |p: PathBuf| {
        std::fs::metadata(&p).ok().map_or_else(String::new, |m| {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
            format!("{}@{t}", m.len())
        })
    };
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    format!("{}|{}", part(path.to_path_buf()), part(PathBuf::from(wal)))
}

/// Whether some recorder of `account` on this computer was never put in the store (its history is then read where it
/// is, as before the store, until a pass has run).
pub fn needs_a_pass(conn: &Connection, account: &str) -> bool {
    detected(account).into_iter().any(|(src, _)| mirrored_at(conn, src).is_none() && crate::history_import::imported(conn, src).is_none())
}

/// Puts every recorder of `account` on this computer in its store: each database read once, in one pass for every
/// friend, only when it changed since the last pass; a database its app holds is copied only with room to spare.
pub fn mirror_account(conn: &mut Connection, account: &str, now: i64) -> Vec<MirrorReport> {
    detected(account).into_iter().map(|(src, path)| mirror_one(conn, account, src, &path, now)).collect()
}

/// One recorder's part of [`mirror_account`]: its database at `path` read whole and put in the store, or left as it was.
pub fn mirror_one(conn: &mut Connection, account: &str, src: Source, path: &Path, now: i64) -> MirrorReport {
    {
        let t0 = std::time::Instant::now();
        let sig = signature(path);
        let key = format!("mirror_sig:{}", src.key());
        let mut report = MirrorReport { source: src, rows: 0, people: 0, millis: 0, skipped: None, copied: false };
        if crate::history_import::imported(conn, src).is_some() || crate::history_import::unfinished(conn, src) {
            // Imported (Home's card): its database is not read again; the app's own list goes on from there.
            report.skipped = Some("imported"); // i18n: not shown (the log)
            return report;
        }
        if mirrored_at(conn, src).is_some() && meta(conn, &key).as_deref() == Some(sig.as_str()) {
            report.skipped = Some("unchanged"); // i18n: not shown (the log)
            return report;
        }
        let db = match vrchat_accounts::open_in_place(path) {
            Some(db) => db,
            None => match vrchat_accounts::open_copy_with_room(path) {
                Ok(db) => {
                    report.copied = true;
                    db
                }
                Err(why) => {
                    report.skipped = Some(why);
                    return report;
                }
            },
        };
        let read = crate::history_import::in_one_read(&db, || {
            crate::history_import::complete(&db, src, account, false)?;
            let ext = match src {
                Source::Vrcnext => ph::derive_vrcnext_all(&db, now),
                _ => ph::derive_vrcx_all(&db, Some(account), &vrchat_accounts::vrcx_table_prefix(account), now),
            };
            if ext.incomplete {
                return Err("a table could not be read"); // i18n: not shown (the log)
            }
            Ok(ext)
        });
        drop(db);
        let ext = match read {
            Ok(ext) => ext,
            Err(why) => {
                // Not read whole: what the store holds of it stays as it was, the next pass tries again.
                report.skipped = Some(why);
                return report;
            }
        };
        report.people = ext.people.len();
        match apply_external_unless_imported(conn, account, src, &ext, now) {
            Ok(Some(rows)) => {
                report.rows = rows;
                let _ = set_meta(conn, &key, &sig);
            }
            Ok(None) => report.skipped = Some("imported"), // i18n: not shown (the log)
            Err(e) => {
                crate::log_warn!("history: {src} could not be stored ({e})", src = src.key(), e = e); // i18n: not shown (the log)
                report.skipped = Some("not stored"); // i18n: not shown (the log)
            }
        }
        report.millis = t0.elapsed().as_millis() as u64;
        report
    }
}

/// A heatmap's data from the store and from the recorders read where they are, put together (before their first pass).
pub fn merge_raw(mut a: PersonPresenceRaw, b: PersonPresenceRaw) -> PersonPresenceRaw {
    let join = |x: Vec<Interval>, y: Vec<Interval>| {
        let mut all = x;
        all.extend(y);
        ph::merge_intervals(all, 0)
    };
    a.friend_sessions = join(a.friend_sessions, b.friend_sessions);
    a.friend_observed = join(a.friend_observed, b.friend_observed);
    a.owner_sessions = join(a.owner_sessions, b.owner_sessions);
    a.owner_observed = join(a.owner_observed, b.owner_observed);
    a.earliest_known = match (a.earliest_known, b.earliest_known) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, y) => x.or(y),
    };
    a.sources = Sources {
        n4n0: a.sources.n4n0 || b.sources.n4n0,
        vrcx: a.sources.vrcx || b.sources.vrcx,
        vrcx0: a.sources.vrcx0 || b.sources.vrcx0,
        vrcnext: a.sources.vrcnext || b.sources.vrcnext,
        others: a.sources.others | b.sources.others,
    };
    a
}

// ---------------------------------------------------------------------------------------------------------------------
// The legacy presence store (`presence-<hash>.sqlite3`, batch 1211).

/// Takes in the presence store of batch 1211 beside the history, once: its online spans, its watched time as the list's
/// (one row per stretch instead of one per friend), each friend's first and last sight as their membership and the
/// watched time between them they were not seen as unknown. The read is one snapshot and complete, or nothing is taken
/// in (tried again at the next start); the old file is never removed.
pub fn take_in_legacy(conn: &mut Connection, account: &str, legacy: &Path) -> rusqlite::Result<usize> {
    if meta(conn, "legacy_taken").is_some() || !legacy.is_file() {
        return Ok(0);
    }
    let Some(old) = vrchat_accounts::open(legacy) else { return Ok(0) };
    let (spans, events) = read_legacy(&old)?;
    drop(old);
    let now = crate::launcher_seen::now();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let _holds = holds("the older store taken in"); // i18n: not shown (the log)
    let src = Source::N4n0 as i64;
    let mut watched: Vec<Interval> = Vec::new();
    let mut seen: HashMap<String, Vec<Interval>> = HashMap::new();
    let mut rows = 0usize;
    for (user, kind, s, e) in &spans {
        if e <= s || !vrchat_accounts::is_user_id(user) {
            continue;
        }
        if kind == &ph::SPAN_ONLINE {
            let u = user_idx(&tx, user)?;
            rows += tx.execute("INSERT OR REPLACE INTO sessions (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4)", params![u, src, s, e])?; // i18n: not shown (SQL)
        } else if user == account {
            rows += tx.execute("INSERT OR REPLACE INTO observed (source, kind, start_at, end_at) VALUES (?1, ?2, ?3, ?4)", params![src, OWNER_KNOWN, s, e])?; // i18n: not shown (SQL)
        } else {
            watched.push(Interval::new(*s, *e));
            seen.entry(user.clone()).or_default().push(Interval::new(*s, *e));
        }
    }
    for (user, evs) in events {
        if !vrchat_accounts::is_user_id(&user) {
            continue;
        }
        let u = user_idx(&tx, &user)?;
        for iv in ph::events_to_intervals(&evs, now, false) {
            rows += tx.execute("INSERT OR IGNORE INTO sessions (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4)", params![u, src, iv.start, iv.end])?; // i18n: not shown (SQL)
        }
    }
    let watched = ph::merge_intervals(watched, 0);
    let last = watched.last().map_or(0, |iv| iv.end);
    for iv in &watched {
        rows += tx.execute("INSERT OR REPLACE INTO observed (source, kind, start_at, end_at) VALUES (?1, ?2, ?3, ?4)", params![src, WATCHED, iv.start, iv.end])?; // i18n: not shown (SQL)
    }
    for (user, own) in seen {
        let own = ph::merge_intervals(own, 0);
        let (first, last_seen) = (own[0].start, own[own.len() - 1].end);
        let u = user_idx(&tx, &user)?;
        // On the list at the old store's last look: still a member (the live list ends it if they are gone).
        let end = if last_seen >= last { OPEN } else { last_seen };
        rows += tx.execute("INSERT OR REPLACE INTO members (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4)", params![u, src, first, end])?; // i18n: not shown (SQL)
        // The list was watched but this friend not (another's span): not known offline.
        for gap in ph::subtract_intervals(&ph::clip_intervals(&watched, first, last_seen), &own) {
            rows += tx.execute("INSERT OR REPLACE INTO unknown (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4)", params![u, src, gap.start, gap.end])?; // i18n: not shown (SQL)
        }
    }
    set_meta(&tx, "legacy_taken", &now.to_string())?;
    tx.commit()?;
    Ok(rows)
}

type LegacyRows = (Vec<(String, i64, i64, i64)>, HashMap<String, Vec<ph::PresenceEvent>>);

/// The legacy store's spans and events in one read transaction: a table it never had counts as empty, any other failure
/// (a busy file, a row of the wrong type) is an error.
fn read_legacy(old: &Connection) -> rusqlite::Result<LegacyRows> {
    old.execute_batch("BEGIN;")?; // i18n: not shown (SQL)
    let got = (|| {
        let has = |t: &str| -> rusqlite::Result<bool> {
            old.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [t], |_| Ok(())).optional().map(|o| o.is_some()) // i18n: not shown (SQL)
        };
        let mut spans = Vec::new();
        if has("presence_spans")? {
            let mut q = old.prepare("SELECT user_id, kind, start_at, end_at FROM presence_spans")?; // i18n: not shown (SQL)
            for row in q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))? {
                spans.push(row?);
            }
        }
        let mut events: HashMap<String, Vec<ph::PresenceEvent>> = HashMap::new();
        if has("presence_events")? {
            let mut q = old.prepare("SELECT user_id, at, online FROM presence_events ORDER BY at, id")?; // i18n: not shown (SQL)
            for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))? {
                let (u, at, on) = row?;
                events.entry(u).or_default().push(ph::PresenceEvent { at, online: on != 0, duration_secs: None });
            }
        }
        Ok((spans, events))
    })();
    let _ = old.execute_batch("COMMIT;"); // i18n: not shown (SQL)
    got
}

/// Opens `account`'s history for writing, taking in the legacy presence store first if one is there.
pub fn open_account(account: &str) -> rusqlite::Result<Connection> {
    let mut conn = open(&file(account))?;
    if let Err(e) = take_in_legacy(&mut conn, account, &ph::db_file(account)) {
        crate::log_warn!("history: the earlier presence file could not be taken in ({e})", e = e); // i18n: not shown (the log)
    }
    Ok(conn)
}

/// The history of `account` for a write that has only `most` to wait for another writer (a quit). One that is as this version keeps it is
/// opened without waiting for anyone; another is made or brought up to date first, as ever.
pub fn open_account_within(account: &str, most: std::time::Duration) -> rusqlite::Result<Connection> {
    let quick = || -> rusqlite::Result<Option<Connection>> {
        let conn = Connection::open_with_flags(file(account), OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        pragmas(&conn)?;
        conn.busy_timeout(most)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?; // i18n: not shown (SQL)
        Ok((version == VERSION).then_some(conn))
    };
    match quick() {
        Ok(Some(conn)) => Ok(conn),
        Err(e) if is_busy(&e) => Err(e),
        _ => {
            let conn = open_account(account)?;
            conn.busy_timeout(most)?;
            Ok(conn)
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Reading.

/// What every heatmap of the account shares, read once and again only when another connection wrote.
#[derive(Default)]
struct Shared {
    /// Watched stretches of the list, by recorder.
    watched: HashMap<Source, Vec<Interval>>,
    owner_sessions: Vec<Interval>,
    owner_observed: Vec<Interval>,
    /// Which of the imported visits count.
    choice: Choice,
}

/// A reader of one account's history, kept open: a heatmap is a few indexed reads and an aggregation.
pub struct Reader {
    conn: Connection,
    account: String,
    data_version: Option<i64>,
    /// [`has_open_now`], as of the last look at the file.
    open_now: bool,
    shared: Shared,
}

impl Reader {
    /// A reader of `account`'s history at `path` (none while there is no file).
    pub fn open(path: &Path, account: &str) -> Option<Reader> {
        Some(Reader { conn: open_reader(path)?, account: account.to_string(), data_version: None, open_now: false, shared: Shared::default() })
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Where a session of `sessions m` ends.
    fn end(&self) -> &'static str {
        if self.open_now { END } else { "m.end_at" } // i18n: not shown (SQL)
    }

    /// Whether the store changed since the last read (another connection committed).
    pub fn refresh(&mut self) -> rusqlite::Result<bool> {
        let v: i64 = self.conn.query_row("PRAGMA data_version", [], |r| r.get(0))?; // i18n: not shown (SQL)
        if self.data_version == Some(v) {
            return Ok(false);
        }
        self.open_now = has_open_now(&self.conn)?;
        let mut shared = Shared::default();
        let mut known: HashMap<Source, Vec<Interval>> = HashMap::new();
        {
            let mut q = self.conn.prepare_cached("SELECT source, kind, start_at, end_at FROM observed")?; // i18n: not shown (SQL)
            for row in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)))?.flatten() {
                let (src, kind, s, e) = row;
                let Some(src) = Source::from_i64(src) else { continue };
                if kind == WATCHED {
                    shared.watched.entry(src).or_default().push(Interval::new(s, e));
                } else if kind == OWNER_KNOWN {
                    known.entry(src).or_default().push(Interval::new(s, e));
                }
            }
        }
        for v in shared.watched.values_mut() {
            *v = ph::merge_intervals(std::mem::take(v), 0);
        }
        shared.choice = Choice::of(&self.conn);
        // Of the friends' tools it is when they ran: all of it.
        let own = |ivs: Vec<Interval>| ivs.into_iter().map(|i| (i, None)).collect();
        let of = |(src, ivs): (Source, Vec<Interval>)| if src.keeps_friends() { ivs } else { shared.choice.online(src, own(ivs)) };
        shared.owner_observed = ph::merge_intervals(known.into_iter().flat_map(of).collect(), 0);
        if let Some(owner) = find_user(&self.conn, &self.account) {
            let mut q = self.conn.prepare_cached(&format!("SELECT source, start_at, {} FROM sessions m WHERE user_idx = ?1", self.end()))?; // i18n: not shown (SQL)
            let mut by: HashMap<Source, Vec<Interval>> = HashMap::new();
            for (src, iv) in q.query_map([owner], |r| Ok((r.get::<_, i64>(0)?, Interval::new(r.get(1)?, r.get(2)?))))?.flatten() {
                if let Some(src) = Source::from_i64(src) {
                    by.entry(src).or_default().push(iv);
                }
            }
            shared.owner_sessions = ph::merge_intervals(by.into_iter().flat_map(|(src, ivs)| shared.choice.online(src, own(ivs))).collect(), 0);
        }
        self.shared = shared;
        self.data_version = Some(v);
        Ok(true)
    }

    /// Everything known of `person` and the account, as the heatmap's aggregation takes it.
    pub fn raw(&mut self, person: &str, now: i64) -> rusqlite::Result<PersonPresenceRaw> {
        self.refresh()?;
        let mut raw = PersonPresenceRaw {
            owner_sessions: ph::clip_intervals(&self.shared.owner_sessions, 0, now),
            owner_observed: ph::clip_intervals(&self.shared.owner_observed, 0, now),
            ..Default::default()
        };
        let Some(u) = find_user(&self.conn, person) else { return Ok(raw) };
        let mut sessions: HashMap<Source, Vec<(Interval, Option<String>)>> = HashMap::new();
        {
            // Of an imported tool also where they were with the account then.
            let mut q = self.conn.prepare_cached(&format!("SELECT source, start_at, {}, CASE WHEN source >= {FIRST} THEN {PLACES} ELSE '' END FROM sessions m WHERE user_idx = ?1", self.end()))?; // i18n: not shown (SQL)
            for row in q.query_map([u], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)))?.flatten() {
                if let Some(src) = Source::from_i64(row.0) {
                    sessions.entry(src).or_default().push((Interval::new(row.1, row.2.min(now)), Some(row.3)));
                }
            }
        }
        let mut members: HashMap<Source, Vec<Interval>> = HashMap::new();
        let mut unknown: HashMap<Source, Vec<Interval>> = HashMap::new();
        for (table, into) in [("members", &mut members), ("unknown", &mut unknown)] {
            let mut q = self.conn.prepare_cached(&format!("SELECT source, start_at, end_at FROM {table} WHERE user_idx = ?1"))?; // i18n: not shown (SQL)
            for row in q.query_map([u], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?.flatten() {
                if let Some(src) = Source::from_i64(row.0) {
                    into.entry(src).or_default().push(Interval::new(row.1, row.2.min(now)));
                }
            }
        }
        let mut friend: Vec<Interval> = Vec::new();
        let mut observed: Vec<Interval> = Vec::new();
        let mut earliest: Option<i64> = None;
        for src in Source::ALL {
            let on = ph::merge_intervals(self.shared.choice.online(src, sessions.remove(&src).unwrap_or_default()), 0);
            let mut obs = match (members.remove(&src), self.shared.watched.get(&src)) {
                (Some(m), Some(w)) => {
                    let m = ph::merge_intervals(m, 0);
                    let seen = ph::intersect_intervals(&ph::clip_intervals(w, 0, now), &m);
                    let first = m.first().map(|iv| iv.start);
                    let o = ph::subtract_intervals(&seen, &ph::merge_intervals(unknown.remove(&src).unwrap_or_default(), 0));
                    if !o.is_empty() {
                        if let Some(f) = first {
                            earliest = Some(earliest.map_or(f, |e: i64| e.min(f)));
                        }
                    }
                    o
                }
                _ => Vec::new(),
            };
            if !obs.is_empty() {
                src.mark(&mut raw.sources);
                obs.extend(on.iter().copied());
            } else if !on.is_empty() {
                // Online time seen without the list's watched time: N4N0's taken in from the legacy events, or time a
                // recorder measured with someone not (yet) on the list (Astra #12). It is seen.
                src.mark(&mut raw.sources);
                obs.extend(on.iter().copied());
            }
            if let Some(first) = on.first() {
                if !obs.is_empty() {
                    earliest = Some(earliest.map_or(first.start, |e| e.min(first.start)));
                }
            }
            observed.extend(obs);
            friend.extend(on);
        }
        raw.friend_observed = ph::merge_intervals(observed, 0);
        raw.friend_sessions = ph::merge_intervals(friend, 0);
        raw.earliest_known = earliest.filter(|_| !raw.friend_observed.is_empty());
        Ok(raw)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Made-up histories, for tests and the timing benches (`examples/history_bench.rs`).

/// Fills `conn` with `friends` made-up friends of `account` over `days` days of a list watched 18 hours a day, each
/// friend with an evening habit, as N4N0's own (`Source::N4n0`) or another recorder's rows: the shape of the owner's real
/// history (about 600 sessions a friend over three years), never its content.
#[doc(hidden)]
pub fn synthetic(conn: &mut Connection, account: &str, friends: usize, days: i64, now: i64, source: Source) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    let src = source as i64;
    let start_day = now.div_euclid(86_400) - days;
    let mut rng = 0x2545_f491_4f6c_dd1du64 ^ (friends as u64);
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    {
        let mut obs = tx.prepare("INSERT OR REPLACE INTO observed (source, kind, start_at, end_at) VALUES (?1, ?2, ?3, ?4)")?; // i18n: not shown (SQL)
        let mut ses = tx.prepare("INSERT OR REPLACE INTO sessions (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4)")?; // i18n: not shown (SQL)
        for d in 0..days {
            let day = (start_day + d) * 86_400;
            let (s, e) = (day + 8 * 3600, (day + 26 * 3600).min(now));
            if e > s {
                obs.execute(params![src, WATCHED, s, e])?;
            }
        }
        let owner = user_idx(&tx, account)?;
        for d in 0..days {
            if next() % 3 == 0 {
                continue;
            }
            let day = (start_day + d) * 86_400;
            let s = day + (19 + (next() % 3) as i64) * 3600 + (next() % 3600) as i64;
            let e = (s + 3600 + (next() % 10_800) as i64).min(now);
            if e > s {
                ses.execute(params![owner, src, s, e])?;
                obs.execute(params![src, OWNER_KNOWN, s - 600, e])?;
            }
        }
        for f in 0..friends {
            let id = format!("usr_{:08x}-0000-4000-8000-{:012x}", f as u32, f as u64);
            let u = user_idx(&tx, &id)?;
            let habit = 17 + (next() % 7) as i64;
            let every = 2 + (next() % 3);
            tx.execute("INSERT OR REPLACE INTO members (user_idx, source, start_at, end_at) VALUES (?1, ?2, ?3, ?4)", params![u, src, start_day * 86_400, OPEN])?; // i18n: not shown (SQL)
            for d in 0..days {
                if next() % every != 0 {
                    continue;
                }
                let day = (start_day + d) * 86_400;
                let s = day + habit * 3600 + (next() % 7200) as i64 - 3600;
                let e = (s + 1800 + (next() % 14_400) as i64).min(now);
                if e > s {
                    ses.execute(params![u, src, s, e])?;
                }
            }
        }
    }
    tx.commit()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod live_tests;
