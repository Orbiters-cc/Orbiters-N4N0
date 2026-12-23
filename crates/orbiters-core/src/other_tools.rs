//! Keeps the databases of VRCX, VRCX-0 and VRCNext up to date while those tools are closed (owner, 2026-12-23: "as long as Orbiters
//! N4N0 is open, all the others will stay up to date"): what N4N0 itself recorded and the tool missed is written into the tool's own
//! database, as the tool itself writes it. `docs/other-tools-databases.md` says, for each tool, what is written, what is not and why.
//!
//! **These are other programs' files.** Nothing is written unless the person turned the tool's switch on, the tool is closed (looked at
//! again right before the write and before it is committed), the database is on a disk of this computer, and its tables are exactly the ones
//! known here ([`layout`]). One transaction, all or nothing, with SQLite's own lock and no wait for it; nothing of the database's settings or
//! tables is changed, and no trigger, index or format of it touched. Before the first write ever the database is
//! checked, and before the first write of each day it is copied ([`backup`]).
//!
//! **Only what N4N0 saw itself**: the friends from [`crate::friend_journal`], the visits, people and videos from the history's rows whose
//! source is N4N0 (VRChat's own logs), here or on another of the person's computers. Never a row an import brought.
//!
//! **Once.** What a tool's database already has is looked for before each write (the tool ran, wrote the same moment, or was put back from
//! an older copy), and what the tool reads by itself at its next start (VRChat's logs) is left to it: see [`vrcx`] and [`vrcnext`].

pub mod backup;
pub mod layout;
pub mod place;
mod vrcnext;
mod vrcx;
#[cfg(test)]
mod tests;

pub use crate::history_store::Source as Tool;
use crate::app_log::Word;
use crate::friend_journal::{self as journal, Event, Kind};
use crate::history_live::ReadLog;
use crate::history_store as hs;
use crate::vrchat_accounts as va;
use rusqlite::{params, types::Value, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Something that just happened may still turn out otherwise (someone back online within three minutes never left, for VRCX): it waits.
const SETTLES_MS: i64 = 240_000;
/// A tool takes this long after its start before it writes everything it sees; what it saw at the very end may not be written.
const STARTS_MS: i64 = 120_000;
const ENDS_MS: i64 = 180_000;
/// A visit of another computer is over once nothing was added to it for this long (Unix seconds).
const STAY_SETTLES_S: i64 = 1_800;
/// Rows of the journal looked at in one pass, and visits: the next pass goes on.
const MOST_EVENTS: usize = 2_000;
const MOST_STAYS: usize = 100;
/// A pass that found nothing to write is not made again before this, unless something new came.
const LOOKS_EVERY_MS: i64 = 600_000;

/// The tools written to, in the order the settings show them.
pub const TOOLS: [Tool; 3] = [Tool::Vrcx, Tool::Vrcx0, Tool::Vrcnext];

/// Why nothing is written into a tool's database now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// Whether the tool runs cannot be known on this computer.
    CannotTell,
    /// On a network drive.
    Network,
    /// In a folder a cloud or sync program carries.
    Synced,
    /// Its tables are not those of a version known here.
    Layout,
    /// SQLite found it damaged.
    Damaged,
    /// The tool was never used with this VRChat account.
    NoAccount,
    /// Another program holds it.
    Locked,
    /// Not enough free space for its backup.
    Space { need: u64, free: u64 },
    /// Its backup could not be made.
    NoBackup,
    /// It could not be read or written.
    Failed,
    /// The tool was started meanwhile.
    Started,
}

impl Why {
    /// Its name for the log.
    pub fn word(self) -> Word {
        Word(match self {
            Why::CannotTell => "cannot tell whether it runs", // i18n: not shown (the log)
            Why::Network => "on a network drive",             // i18n: not shown (the log)
            Why::Synced => "in a synced folder",              // i18n: not shown (the log)
            Why::Layout => "tables not known",                // i18n: not shown (the log)
            Why::Damaged => "damaged",                        // i18n: not shown (the log)
            Why::NoAccount => "account not in it",            // i18n: not shown (the log)
            Why::Locked => "locked",                          // i18n: not shown (the log)
            Why::Space { .. } => "no space for its backup",   // i18n: not shown (the log)
            Why::NoBackup => "backup not made",               // i18n: not shown (the log)
            Why::Failed => "could not be written",            // i18n: not shown (the log)
            Why::Started => "it was started",                 // i18n: not shown (the log)
        })
    }
}

/// Where a tool stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Standing {
    Off,
    /// The tool is open: it writes by itself.
    Open,
    /// Everything that can be is in.
    UpToDate,
    Cannot(Why),
}

/// What the pass reads of the computer (tests give their own).
pub struct World<'a> {
    pub runs: &'a dyn Fn(Tool) -> Option<bool>,
    pub free: &'a dyn Fn(&Path) -> Option<u64>,
    /// Where the copies go.
    pub backups: PathBuf,
    /// VRChat's logs on this computer: when each began and was last written (Unix seconds).
    pub logs: Vec<(i64, i64)>,
    /// VRChat runs: a copy goes slowly, a megabyte at a time.
    pub gentle: bool,
    /// Unix milliseconds.
    pub now: i64,
}

/// When each of VRChat's log files began and was last written (Unix seconds); one whose beginning the disk does not say covers all before.
pub fn log_times(files: impl IntoIterator<Item = PathBuf>) -> Vec<(i64, i64)> {
    let unix = |t: std::io::Result<std::time::SystemTime>| t.ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64);
    files.into_iter().filter_map(|p| std::fs::metadata(p).ok()).filter_map(|m| Some((unix(m.created()).unwrap_or(0), unix(m.modified())?))).collect()
}

/// VRChat's log files in its folder.
pub fn logs_in(dir: &Path) -> Vec<PathBuf> {
    crate::history_live::logs(dir).into_iter().map(|(_, path, _)| path).collect()
}

/// A tool found on this computer and its database.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub tool: Tool,
    pub path: PathBuf,
}

/// The tools on this computer that have a database, for `account`.
pub fn found(account: &str) -> Vec<Found> {
    let mut out: Vec<Found> = va::discover_vrcx()
        .into_iter()
        .filter_map(|i| match i.variant {
            va::VrcxVariant::Vrcx => Some(Found { tool: Tool::Vrcx, path: vrcx::moved(&i.config_path).unwrap_or(i.db_path) }),
            va::VrcxVariant::Vrcx0 => Some(Found { tool: Tool::Vrcx0, path: i.db_path }),
        })
        .collect();
    out.extend(va::vrcnext_dir().and_then(|d| va::vrcnext_db_for_account(&d, account)).map(|path| Found { tool: Tool::Vrcnext, path }));
    out.retain(|f| f.path.is_file());
    out.sort_by_key(|f| TOOLS.iter().position(|t| *t == f.tool));
    out
}

/// A row written last: when it is no longer there, the tool's database was put back from an older copy or made anew.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Anchor {
    table: String,
    id: String,
    at: String,
}

/// What is kept for a tool and an account, in the account's history (`meta`, never carried by device sync).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Since when its switch is on (Unix milliseconds; 0: off). Nothing before is written.
    since: i64,
    /// The journal's rows dealt with, for friends and for invites and requests.
    friends: i64,
    notices: i64,
    /// The file the rest is about.
    file: String,
    /// SQLite found this file sound before the first write.
    checked: bool,
    anchor: Option<Anchor>,
    /// When the tool was seen running (Unix milliseconds, from and to), the last 30 days.
    ran: Vec<(i64, i64)>,
    /// The last write that wrote something, and how much.
    pub wrote_at: i64,
    pub wrote: u64,
}

fn key(tool: Tool) -> String {
    format!("other_tool:{}", tool.key())
}

impl State {
    fn load(store: &Connection, tool: Tool) -> State {
        hs::meta(store, &key(tool)).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
    }

    fn save(&self, store: &Connection, tool: Tool) -> rusqlite::Result<()> {
        hs::set_meta(store, &key(tool), &serde_json::to_string(self).unwrap_or_default())
    }

    /// Whether the tool ran at `at` and had been for long enough to write what happened then.
    fn ran_at(&self, at: i64) -> bool {
        self.ran.iter().any(|(from, to)| at >= from + STARTS_MS && at <= to - ENDS_MS)
    }

    /// The tool is seen running at `now`: a stretch goes on when it was seen within three minutes.
    fn saw_running(&mut self, now: i64) {
        match self.ran.last_mut().filter(|(_, to)| now - *to <= 180_000) {
            Some(last) => last.1 = now,
            None => self.ran.push((now, now)),
        }
        self.ran.retain(|(_, to)| now - to < journal::KEPT_MS);
    }
}

/// When a tool was last written to and with how much (Unix milliseconds; none: never).
pub fn last_write(store: &Connection, tool: Tool) -> Option<(i64, u64)> {
    let s = State::load(store, tool);
    (s.wrote_at > 0).then_some((s.wrote_at, s.wrote))
}

/// One statement of a write, in the order they are made.
struct Op {
    sql: Arc<str>,
    values: Vec<Value>,
    /// An entry the person sees in the tool, with its table and time (what an [`Anchor`] is made of).
    entry: Option<(Arc<str>, String)>,
}

/// What a pass would write, and what is dealt with once it is.
#[derive(Default)]
struct Plan {
    ops: Vec<Op>,
    friends: i64,
    notices: i64,
    done: Vec<String>,
}

impl Plan {
    fn put(&mut self, sql: &Arc<str>, values: Vec<Value>) {
        self.ops.push(Op { sql: sql.clone(), values, entry: None });
    }

    fn entry(&mut self, sql: &Arc<str>, table: &Arc<str>, at: &str, values: Vec<Value>) {
        self.ops.push(Op { sql: sql.clone(), values, entry: Some((table.clone(), at.to_string())) });
    }
}

/// What a plan is made from.
struct Job<'a> {
    tool: Tool,
    store: &'a Connection,
    db: &'a Connection,
    account: &'a str,
    /// The account's own name, for the lists of who was there; may be empty.
    me: &'a str,
    state: &'a State,
    logs: &'a [(i64, i64)],
    read: Vec<ReadLog>,
    now: i64,
}

/// A visit N4N0 recorded, over.
#[derive(Clone, Debug, PartialEq)]
struct Stay {
    /// Unix seconds.
    start: i64,
    end: i64,
    world: String,
    name: String,
    location: String,
}

impl Stay {
    fn what(&self) -> String {
        format!("{}:{}", self.start, self.world)
    }
}

/// Someone met during a visit.
struct Met {
    user_id: String,
    name: String,
    start: i64,
    seconds: i64,
}

fn text(s: impl Into<String>) -> Value {
    Value::Text(s.into())
}

/// `2026-12-23T18:04:05.123Z`, as VRCX and VRCX-0 write a time.
pub(crate) fn iso(ms: i64) -> String {
    let t = time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", t.year(), t.month() as u8, t.day(), t.hour(), t.minute(), t.second(), t.millisecond())
}

/// A tool's time in Unix milliseconds.
pub(crate) fn parse(at: &str) -> Option<i64> {
    let t = time::OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339).ok()?;
    i64::try_from(t.unix_timestamp_nanos() / 1_000_000).ok()
}

impl Job<'_> {
    /// The friends' events to write, and the journal's row they reach: those the tool was closed for, that have settled. Someone offline
    /// and back within `flap` never left, for the tool.
    fn friend_events(&self, flap: i64) -> rusqlite::Result<(Vec<Event>, i64)> {
        let mut reach = self.state.friends;
        let mut out = Vec::new();
        for (seq, e) in journal::after(self.store, self.state.friends, MOST_EVENTS)? {
            let Some(e) = e.filter(|e| !e.kind.is_notice()) else {
                reach = seq;
                continue;
            };
            if e.at > self.now - SETTLES_MS {
                break;
            }
            reach = seq;
            let back = match e.kind {
                Kind::Offline => journal::any(self.store, &e.user_id, Kind::Online, e.at + 1, e.at + flap)?,
                Kind::Online => journal::any(self.store, &e.user_id, Kind::Offline, e.at - flap, e.at - 1)?,
                _ => false,
            };
            if e.at >= self.state.since && !self.state.ran_at(e.at) && !back {
                out.push(e);
            }
        }
        out.sort_by_key(|e| e.at);
        Ok((out, reach))
    }

    /// The invites, requests and boops that came more than `wait` ago, and the journal's row they reach.
    fn notice_events(&self, wait: i64) -> rusqlite::Result<(Vec<Event>, i64)> {
        let mut reach = self.state.notices;
        let mut out = Vec::new();
        for (seq, e) in journal::after(self.store, self.state.notices, MOST_EVENTS)? {
            if let Some(e) = e.filter(|e| e.kind.is_notice()) {
                if e.at > self.now - wait {
                    break;
                }
                if e.at >= self.state.since && !e.a.is_empty() {
                    out.push(e);
                }
            }
            reach = seq;
        }
        Ok((out, reach))
    }

    /// The visits not dealt with yet, oldest first, each with whether it is surely over.
    fn stays(&self) -> rusqlite::Result<Vec<(Stay, bool)>> {
        stays(self.store, self.tool, self.state.since, &self.read, self.now)
    }

    /// The stay of this computer that goes on now: its start and place.
    fn open_stay(&self) -> Option<(i64, String)> {
        open_stay(&self.read, self.now)
    }

    fn met(&self, stay: &Stay) -> rusqlite::Result<Vec<Met>> {
        self.store
            .prepare_cached("SELECT u.vrc_id, m.name, m.start_at, m.seconds FROM met m JOIN users u ON u.id = m.user_idx WHERE m.source = 0 AND m.start_at BETWEEN ?1 AND ?2 ORDER BY m.start_at, u.vrc_id")? // i18n: not shown (SQL)
            .query_map(params![stay.start, stay.end], |r| Ok(Met { user_id: r.get(0)?, name: r.get(1)?, start: r.get(2)?, seconds: r.get(3)? }))?
            .filter(|m| m.as_ref().map_or(true, |m| m.user_id != self.account && m.seconds > 0))
            .collect()
    }

    /// The videos of a visit: when each played and its address.
    fn videos(&self, stay: &Stay) -> rusqlite::Result<Vec<(i64, String)>> {
        self.store
            .prepare_cached("SELECT at, url FROM watched WHERE source = 0 AND at BETWEEN ?1 AND ?2 ORDER BY at")? // i18n: not shown (SQL)
            .query_map(params![stay.start, stay.end], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    /// A world's name as N4N0 last knew it, for a row made before the name came.
    fn world_name(&self, given: &str, location: &str) -> String {
        if !given.is_empty() || !location.starts_with("wrld_") {
            return given.to_string();
        }
        let world = location.split(':').next().unwrap_or_default();
        self.store
            .query_row(
                "SELECT name FROM (SELECT name, start_at AS at FROM stays WHERE world = ?1 AND name <> '' UNION ALL SELECT b, at / 1000 FROM friend_events WHERE a >= ?1 || ':' AND a < ?1 || ';' AND b <> '') ORDER BY at DESC LIMIT 1", // i18n: not shown (SQL)
                [world],
                |r| r.get(0),
            )
            .unwrap_or_default()
    }
}

fn open_stay(read: &[ReadLog], now: i64) -> Option<(i64, String)> {
    read.iter()
        .filter(|l| now / 1000 - l.last_at < 600)
        .filter_map(|l| l.open.as_ref().map(|(start, world, instance)| (*start, format!("{world}:{instance}"))))
        .max_by_key(|(start, _)| *start)
}

fn stays(store: &Connection, tool: Tool, since: i64, read: &[ReadLog], now: i64) -> rusqlite::Result<Vec<(Stay, bool)>> {
    let now = now / 1000;
    let rows: Vec<(i64, i64, String, String, String)> = store
        .prepare_cached("SELECT start_at, seconds, world, name, instance FROM stays WHERE source = 0 AND start_at >= ?1 AND NOT EXISTS (SELECT 1 FROM other_tools_done WHERE tool = ?2 AND what = start_at || ':' || world) ORDER BY start_at LIMIT ?3")? // i18n: not shown (SQL)
        .query_map(params![(since / 1000).max(now - journal::KEPT_MS / 1000), tool as i64, MOST_STAYS as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .map(|(start, seconds, world, name, instance)| {
            let end = start + seconds.max(0);
            let open = read.iter().any(|l| now - l.last_at < 600 && l.open.as_ref().is_some_and(|(s, w, _)| *s == start && *w == world));
            // A visit of this computer is over as soon as its log says so; another computer's, once it stopped growing.
            let here = read.iter().any(|l| l.made <= start + 60 && l.last_at >= end && l.last_at >= start);
            let over = seconds > 0 && !open && (here || now - end >= STAY_SETTLES_S);
            // One without a length or an instance is not said anywhere: let go after the longest a visit may take.
            let hopeless = instance.is_empty() || (seconds <= 0 && now - start > 3 * 86_400);
            let location = if hopeless { String::new() } else { format!("{world}:{instance}") };
            (Stay { start, end, location, world, name }, over || hopeless)
        })
        .collect())
}

/// What the tool's database has of the friends near the events to write, so that no moment is there twice: the same value next to the same
/// person's, before or after. A quick change there and back stays two rows, as the value between them differs.
#[derive(Default)]
struct Near(std::collections::HashMap<(u8, String), Vec<(i64, String)>>);

impl Near {
    /// A tool notices up to two minutes apart from N4N0; someone going offline, up to five (it waits to be sure and writes the time then).
    const APART: i64 = 120_000;
    const LATE: i64 = 300_000;

    fn has(&mut self, feed: u8, user: &str, at: i64, value: &str) {
        self.0.entry((feed, user.to_string())).or_default().push((at, value.to_string()));
    }

    fn sort(&mut self) {
        self.0.values_mut().for_each(|v| v.sort_by_key(|(at, _)| *at));
    }

    /// Whether `value` at `at` is new; it is there from then on.
    fn take(&mut self, feed: u8, user: &str, at: i64, value: &str, late: bool) -> bool {
        let rows = self.0.entry((feed, user.to_string())).or_default();
        let i = rows.partition_point(|(t, _)| *t <= at);
        let before = i.checked_sub(1).map(|i| &rows[i]).is_some_and(|(t, v)| at - t <= Self::APART && v == value);
        let after = rows.get(i).is_some_and(|(t, v)| t - at <= if late { Self::LATE } else { Self::APART } && v == value);
        if before || after {
            return false;
        }
        rows.insert(i, (at, value.to_string()));
        true
    }
}

/// The time [`Near`] reads around `events`, as the tool's text.
fn around(events: &[Event]) -> Option<(String, String)> {
    let (first, last) = (events.iter().map(|e| e.at).min()?, events.iter().map(|e| e.at).max()?);
    Some((iso(first - Near::LATE), iso(last + Near::LATE)))
}

/// What a pass did.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub standing: Standing,
    /// Entries written now.
    pub wrote: u64,
    /// How long SQLite's lock was held (milliseconds), and the whole pass.
    pub held_ms: u64,
    pub took_ms: u64,
    pub backed_up: bool,
}

/// What the last pass over a tool saw, kept while the app runs: with nothing new, the next ones do not even open the database.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    at: i64,
    files: [Option<(u64, std::time::SystemTime)>; 2],
    last: i64,
    stays: Vec<String>,
}

/// Keeps the tools of one account up to date, a pass at a time.
#[derive(Default)]
pub struct Keeper {
    seen: std::collections::HashMap<(String, i64), Seen>,
    open: std::collections::HashSet<i64>,
}

fn stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn failed(e: &rusqlite::Error) -> Why {
    match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => Why::Locked,
        Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) => Why::Damaged,
        _ => Why::Failed,
    }
}

/// The tool's database for writing: never made, no wait for a lock another holds, and closing it does not take its write-ahead log in (a closed
/// tool can leave hundreds of megabytes there: see [`LOG_SHORT`]). These are the
/// connection's own settings; nothing of them stays in the file.
pub(crate) fn open_theirs(path: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    db.busy_timeout(Duration::from_millis(250))?;
    db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    db.execute_batch("PRAGMA wal_autocheckpoint = 0; PRAGMA cache_size = -8192;")?; // i18n: not shown (SQL)
    Ok(db)
}

/// A write-ahead log up to this long is taken into the database after a write, so that a tool closed for weeks finds no log grown by
/// ours; a longer one was left by the tool, and is taken in once a day, after the copy.
const LOG_SHORT: u64 = 8 << 20;

/// What the write-ahead log holds into the database itself, without a lock anyone would wait for (SQLite's passive checkpoint).
pub(crate) fn take_in_log(db: &Connection) {
    let _ = db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(())); // i18n: not shown (SQL)
}

/// Whether SQLite finds the database sound.
pub(crate) fn sound(db: &Connection) -> rusqlite::Result<bool> {
    Ok(db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0))? == "ok") // i18n: not shown (SQL)
}

/// The switch of `tool` as `on`: what happened before it was turned on is never written.
fn switched(state: &mut State, store: &Connection, on: bool, now: i64) -> bool {
    match (on, state.since) {
        (true, 0) => {
            let last = journal::last(store);
            *state = State { since: now, friends: last, notices: last, ran: std::mem::take(&mut state.ran), wrote_at: state.wrote_at, wrote: state.wrote, ..Default::default() };
            true
        }
        (false, s) if s != 0 => {
            state.since = 0;
            true
        }
        _ => false,
    }
}

impl Keeper {
    /// One pass over `found` for `account`, whose history is `store`. Called about once a minute, on a thread of low priority.
    pub fn pass(&mut self, store: &mut Connection, account: &str, me: &str, found: &Found, on: bool, world: &World) -> Done {
        let began = std::time::Instant::now();
        let mut done = Done { standing: Standing::Off, wrote: 0, held_ms: 0, took_ms: 0, backed_up: false };
        done.standing = match self.go(store, account, me, found, on, world, &mut done) {
            Ok(standing) => standing,
            // The tool opened between two looks: it is open, not in trouble.
            Err(Why::Started) => Standing::Open,
            Err(why) => Standing::Cannot(why),
        };
        done.took_ms = began.elapsed().as_millis() as u64;
        done
    }

    #[allow(clippy::too_many_arguments)]
    fn go(&mut self, store: &mut Connection, account: &str, me: &str, found: &Found, on: bool, world: &World, done: &mut Done) -> Result<Standing, Why> {
        let (tool, path) = (found.tool, found.path.as_path());
        let mut state = State::load(store, tool);
        if switched(&mut state, store, on, world.now) {
            state.save(store, tool).map_err(|_| Why::Failed)?;
            self.seen.remove(&(account.to_string(), tool as i64));
        }
        if !on {
            return Ok(Standing::Off);
        }
        let file = backup::name_of(path);
        if state.file != file {
            // Another file (the tool's folder was moved, or it is new): nothing known of the other holds.
            state = State { file: file.clone(), checked: false, anchor: None, ..state };
        }
        match (world.runs)(tool) {
            None => return Err(Why::CannotTell),
            Some(true) => {
                state.saw_running(world.now);
                self.open.insert(tool as i64);
                state.save(store, tool).map_err(|_| Why::Failed)?;
                return Ok(Standing::Open);
            }
            Some(false) => {}
        }
        // Once when the tool is noticed to have closed, whatever the last pass saw.
        let closed = self.open.remove(&(tool as i64));
        let read = crate::history_live::read_logs(store);
        let waiting: Vec<String> = stays(store, tool, state.since, &read, world.now).map_err(|_| Why::Failed)?.iter().map(|(s, over)| format!("{} {over}", s.what())).collect();
        let seen = Seen { at: world.now, files: [stamp(path), stamp(&backup::wal_of(path))], last: journal::last(store), stays: waiting };
        let id = (account.to_string(), tool as i64);
        let same = self.seen.get(&id).is_some_and(|s| s.files == seen.files && s.last == seen.last && s.stays == seen.stays);
        // Nothing new here and nothing changed there; what waits for its time is looked at every ten minutes.
        let nothing = seen.stays.is_empty() && state.friends.min(state.notices) >= seen.last;
        if !closed && same && (nothing || self.seen.get(&id).is_some_and(|s| world.now - s.at < LOOKS_EVERY_MS)) {
            return Ok(Standing::UpToDate);
        }
        if let Some(why) = place::trouble(path) {
            return Err(why);
        }
        let mut db = open_theirs(path).map_err(|e| failed(&e))?;
        layout::known(tool, &db, account)?;
        if state.anchor.as_ref().is_some_and(|a| !anchored(&db, tool, a)) {
            crate::log_info!("other tools: {tool} was put back or made anew, looked at again since its switch was turned on", tool = Word(tool.key())); // i18n: not shown (the log)
            state = State { friends: 0, notices: 0, ran: Vec::new(), anchor: None, checked: false, ..state };
            store.execute("DELETE FROM other_tools_done WHERE tool = ?1", [tool as i64]).map_err(|_| Why::Failed)?; // i18n: not shown (SQL)
        }
        // Twice at most: what there is to write is known before the day's copy is made, and looked at again after it.
        for again in [false, true] {
            // One view of the database from the first row read to the last written: SQLite refuses the write if anyone wrote meanwhile.
            let tx = db.transaction().map_err(|e| failed(&e))?;
            let job = Job { tool, store, db: &tx, account, me, state: &state, logs: &world.logs, read: read.clone(), now: world.now };
            let plan = match tool {
                Tool::Vrcnext => vrcnext::plan(&job),
                _ => vrcx::plan(&job),
            }
            .map_err(|e| failed(&e))?;
            if !plan.ops.is_empty() {
                if !again {
                    drop(tx);
                    if !state.checked {
                        if !sound(&db).map_err(|e| failed(&e))? {
                            return Err(Why::Damaged);
                        }
                        state.checked = true;
                    }
                    done.backed_up = backup::today(tool, path, &db, world)?;
                    continue;
                }
                let held = std::time::Instant::now();
                let wrote = write(&tx, &plan, tool, world)?;
                tx.commit().map_err(|e| failed(&e))?;
                done.held_ms = held.elapsed().as_millis() as u64;
                done.wrote = wrote.0;
                if wrote.0 > 0 {
                    (state.wrote_at, state.wrote) = (world.now, wrote.0);
                }
                state.anchor = wrote.1.or(state.anchor);
            }
            // The tool's database has it: from here a failure only means looking again, and finding it there.
            (state.friends, state.notices) = (plan.friends, plan.notices);
            settle(store, tool, &state, &plan.done, world.now).map_err(|_| Why::Failed)?;
            break;
        }
        if done.wrote > 0 && (done.backed_up || stamp(&backup::wal_of(path)).is_some_and(|(len, _)| len <= LOG_SHORT)) {
            take_in_log(&db);
        }
        drop(db);
        // The files as this pass left them, and what still waits.
        let files = [stamp(path), stamp(&backup::wal_of(path))];
        let stays = seen.stays.into_iter().filter(|s| !State::is_done(store, tool, s)).collect();
        self.seen.insert(id, Seen { files, stays, ..seen });
        Ok(Standing::UpToDate)
    }

    /// Forgets what was seen, so that the next pass looks at everything (a database put back).
    pub fn look_again(&mut self) {
        self.seen.clear();
    }
}

impl State {
    fn is_done(store: &Connection, tool: Tool, seen: &str) -> bool {
        let what = seen.split(' ').next().unwrap_or_default();
        store.query_row("SELECT EXISTS(SELECT 1 FROM other_tools_done WHERE tool = ?1 AND what = ?2)", params![tool as i64, what], |r| r.get(0)).unwrap_or(false) // i18n: not shown (SQL)
    }
}

fn settle(store: &mut Connection, tool: Tool, state: &State, done: &[String], now: i64) -> rusqlite::Result<()> {
    let tx = store.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for what in done {
        tx.execute("INSERT OR IGNORE INTO other_tools_done (tool, what, at) VALUES (?1, ?2, ?3)", params![tool as i64, what, now])?; // i18n: not shown (SQL)
    }
    tx.execute("DELETE FROM other_tools_done WHERE at < ?1", [now - 2 * journal::KEPT_MS])?; // i18n: not shown (SQL)
    state.save(&tx, tool)?;
    tx.commit()
}

fn anchored(db: &Connection, tool: Tool, a: &Anchor) -> bool {
    let at = if tool == Tool::Vrcnext { "timestamp" } else { "created_at" }; // i18n: not shown (SQL)
    // Its table is one this app wrote to; a name changed by hand in the store is no SQL.
    a.table.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && db.query_row(&format!("SELECT 1 FROM \"{}\" WHERE id = ?1 AND {at} = ?2", a.table), [&a.id, &a.at], |_| Ok(())).is_ok() // i18n: not shown (SQL)
}

/// The plan into the tool's database, inside its transaction: how many entries, and the last of them. The tool is looked for before the
/// first statement and after the last; one that started meanwhile finds its file untouched.
fn write(tx: &rusqlite::Transaction<'_>, plan: &Plan, tool: Tool, world: &World) -> Result<(u64, Option<Anchor>), Why> {
    let closed = || match (world.runs)(tool) {
        Some(false) => Ok(()),
        Some(true) => Err(Why::Started),
        None => Err(Why::CannotTell),
    };
    closed()?;
    let (mut entries, mut anchor) = (0, None);
    let mut looked = std::time::Instant::now();
    for op in &plan.ops {
        if looked.elapsed() > Duration::from_millis(250) {
            closed()?;
            looked = std::time::Instant::now();
        }
        let n = tx.prepare_cached(&op.sql).and_then(|mut q| q.execute(rusqlite::params_from_iter(op.values.iter()))).map_err(|e| failed(&e))?;
        if let Some((table, at)) = op.entry.as_ref().filter(|_| n > 0) {
            entries += 1;
            // A row with an id of its own says it; the others are numbered by SQLite.
            let id = match op.values.first() {
                Some(Value::Text(id)) if id.starts_with("n4n0_") => id.clone(),
                _ if table.ends_with("_notifications") => continue,
                _ => tx.last_insert_rowid().to_string(),
            };
            anchor = Some(Anchor { table: table.to_string(), id, at: at.clone() });
        }
    }
    #[cfg(test)]
    tests::before_commit();
    closed()?;
    Ok((entries, anchor))
}

/// Puts the copy `from` back as `found`'s database, the present one kept as a copy first. The tool's switch is the caller's to turn off:
/// left on, the next pass would write everything again.
pub fn restore(found: &Found, from: &Path, world: &World) -> Result<(), Why> {
    match (world.runs)(found.tool) {
        Some(false) => {}
        Some(true) => return Err(Why::Started),
        None => return Err(Why::CannotTell),
    }
    if let Some(why) = place::trouble(&found.path) {
        return Err(why);
    }
    backup::restore(found.tool, &found.path, from, world)
}
