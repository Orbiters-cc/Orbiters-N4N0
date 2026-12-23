//! Keeps the databases of VRCX, VRCX-0 and VRCNext up to date while those tools are closed (owner, 2026-12-23: "as long as Orbiters
//! N4N0 is open, all the others will stay up to date"): what N4N0 itself recorded and the tool missed is written into the tool's own
//! database, as the tool itself writes it. `docs/other-tools-databases.md` says, for each tool, what is written, what is not and why.
//!
//! **These are other programs' files.** Nothing is written unless the person turned the tool's switch on, the tool is closed (looked at
//! again right before the write and before it is committed), the database is on a disk of this computer, and its tables are exactly the ones
//! known here ([`layout`]). Short transactions, each all or nothing, with SQLite's own lock and no wait for it; nothing of the database's settings or
//! tables is changed, and no trigger, index or format of it touched. Before the first write ever the database is
//! checked, and before the first write of each day it is copied ([`backup`]). Afterwards the file is as the tool itself leaves it when it
//! closes, with nothing in its write-ahead log ([`take_in_log`]).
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
/// A visit of another computer is over once nothing was added to it for this long and another one began after it; the last one, whose
/// computer may only be silent, once nothing was added for a day (Unix seconds).
const STAY_SETTLES_S: i64 = 1_800;
const LAST_STAY_SETTLES_S: i64 = 86_400;
/// A row dated further ahead than this was made by a clock that was wrong: it is stepped over.
const AHEAD_MS: i64 = 300_000;
/// Rows of the journal looked at for one write, and statements about visits (a visit is never split). A pass makes as many writes as there is
/// work for, with the lock let go between them.
const CHUNK: usize = 200;
const SMALLEST_CHUNK: usize = 10;
const MOST_STAYS: usize = 100;
/// The time a write may take with SQLite's lock; past it, it is taken back and made in smaller pieces.
const HELD_MOST: Duration = Duration::from_millis(180);
/// A pass that found nothing to write is not made again before this, unless something new came or what waits is due.
const LOOKS_EVERY_MS: i64 = 600_000;
/// Rows written last that are remembered ([`State::anchors`]).
const ANCHORS: usize = 8;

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
    /// It is kept in another journal mode than the tool sets.
    Mode,
    /// The tool's settings name a database that is not there now (its drive is away).
    Away,
    /// Its first check waits until VRChat is closed.
    Playing,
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
            Why::Mode => "another journal mode",              // i18n: not shown (the log)
            Why::Away => "its database is not there now",     // i18n: not shown (the log)
            Why::Playing => "first check waits for VRChat",   // i18n: not shown (the log)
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
    /// Everything that can be is in, and nothing waits.
    UpToDate,
    /// What there was is in; something waits, or is left out for a reason the person can do something about.
    Waits(Wait),
    Cannot(Why),
}

/// What is not in the tool's database yet, the first of these that is so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Wait {
    /// The tool is told to keep no game log: visits are left out.
    GameLogOff,
    /// Something that just happened: a few minutes.
    Soon,
    /// A visit that is not surely over.
    Visit,
    /// Visits the tool reads from VRChat's logs by itself when it opens.
    Reads,
    /// Invites VRChat may still give the tool: a day.
    Invites,
}

/// What the pass reads of the computer (tests give their own).
pub struct World<'a> {
    pub runs: &'a dyn Fn(Tool) -> Option<bool>,
    pub free: &'a dyn Fn(&Path) -> Option<u64>,
    /// Where the copies go.
    pub backups: PathBuf,
    /// VRChat's logs on this computer: when each began and was last written (Unix seconds).
    pub logs: Vec<(i64, i64)>,
    /// Whether VRChat runs: a visit goes on, and a copy goes slowly, a megabyte at a time.
    pub vrchat: &'a dyn Fn() -> bool,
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
            va::VrcxVariant::Vrcx => vrcx::database(&i.config_path, i.db_path).map(|path| Found { tool: Tool::Vrcx, path }),
            va::VrcxVariant::Vrcx0 => i.db_path.is_file().then_some(Found { tool: Tool::Vrcx0, path: i.db_path }),
        })
        .collect();
    out.extend(va::vrcnext_dir().and_then(|d| va::vrcnext_db_for_account(&d, account)).filter(|p| p.is_file()).map(|path| Found { tool: Tool::Vrcnext, path }));
    out.sort_by_key(|f| TOOLS.iter().position(|t| *t == f.tool));
    out
}

/// A row written lately, looked for to tell whether the tool's database was put back from an older copy or made anew.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Anchor {
    table: String,
    id: String,
    at: String,
    /// What the tool keeps of it elsewhere, where the person cannot delete it (VRCNext's totals): a world or a person, and a time.
    #[serde(default)]
    witness: Option<(String, String)>,
}

/// A time the tool was seen running (Unix milliseconds). Once it closed, only the part of it is kept in which it wrote for this account
/// (`sure`): it may have run under another account, or signed out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Ran {
    from: i64,
    to: i64,
    #[serde(default)]
    sure: bool,
}

/// What is kept for a tool and an account, in the account's history (`meta`, never carried by device sync).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// The moment the tool's switch was turned on that the rest is about (Unix milliseconds). The moment itself is the setting's, one for every
    /// account: with another one, all but the file starts anew.
    since: i64,
    /// The journal's rows dealt with, for friends and for invites and requests.
    friends: i64,
    notices: i64,
    /// The file the rest is about.
    file: String,
    /// SQLite found this file sound before the first write.
    checked: bool,
    /// The last rows written, the newest last, and when the file was made (Unix seconds): see [`put_back`].
    anchors: Vec<Anchor>,
    made: i64,
    /// The write-ahead log may hold a write of ours that is not in the file yet (Orbiters ended between the two).
    log_left: bool,
    /// When the tool was seen running, the last 30 days.
    ran: Vec<Ran>,
    /// The last write that wrote something, and how much.
    wrote_at: i64,
    wrote: u64,
}

/// When the file was made (Unix seconds; 0: the disk does not say).
fn made(path: &Path) -> i64 {
    let made = |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64);
    std::fs::metadata(path).and_then(|m| m.created()).ok().and_then(made).unwrap_or(0)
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
        self.ran.iter().any(|r| r.sure && at >= r.from && at <= r.to)
    }

    /// The tool is seen running at `now`: a stretch goes on when it was seen within three minutes.
    fn saw_running(&mut self, now: i64) {
        match self.ran.last_mut().filter(|r| !r.sure && now - r.to <= 180_000) {
            Some(last) => last.to = now,
            None => self.ran.push(Ran { from: now, to: now, sure: false }),
        }
        self.ran.retain(|r| now - r.to < journal::KEPT_MS);
    }

    /// Of the times the tool ran, what it wrote for this account itself: between its first and its last row of the account in each. What
    /// N4N0 saw outside of that the tool would have written too, had it been signed in to the account; a moment it did write is found.
    fn settle_ran(&mut self, wrote: impl Fn(i64, i64) -> rusqlite::Result<Option<(i64, i64)>>) -> rusqlite::Result<()> {
        for r in self.ran.iter_mut().filter(|r| !r.sure) {
            let (from, to) = wrote(r.from, r.to)?.map_or((1, 0), |(first, last)| (first.max(r.from + STARTS_MS), last.min(r.to - ENDS_MS)));
            *r = Ran { from, to, sure: true };
        }
        self.ran.retain(|r| r.from <= r.to);
        Ok(())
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
    /// An entry the person sees in the tool, with its table and time.
    entry: Option<(Arc<str>, String)>,
    /// Remembered as an [`Anchor`], with its witness.
    anchor: Option<Option<(String, String)>>,
}

/// What a pass would write, and what is dealt with once it is.
#[derive(Default)]
struct Plan {
    ops: Vec<Op>,
    friends: i64,
    notices: i64,
    done: Vec<String>,
    /// There is more to look at right after this.
    more: bool,
    /// What is left for later, and when the first of what just happened is due.
    waits: Option<Wait>,
    due: Option<i64>,
}

impl Plan {
    fn wait(&mut self, w: Wait) {
        self.waits = Some(self.waits.map_or(w, |v| v.min(w)));
    }

    fn put(&mut self, sql: &Arc<str>, values: Vec<Value>) {
        self.ops.push(Op { sql: sql.clone(), values, entry: None, anchor: None });
    }

    fn entry(&mut self, sql: &Arc<str>, table: &Arc<str>, at: &str, values: Vec<Value>) {
        self.ops.push(Op { sql: sql.clone(), values, entry: Some((table.clone(), at.to_string())), anchor: None });
    }

    /// The entry put last is one to look for later.
    fn remember(&mut self, witness: Option<(String, String)>) {
        if let Some(op) = self.ops.last_mut() {
            op.anchor = Some(witness);
        }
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
    vrchat: bool,
    now: i64,
    /// How much one write takes ([`CHUNK`]).
    most: usize,
    names: std::cell::RefCell<std::collections::HashMap<String, String>>,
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
    /// Whether `e` is half of someone going offline and coming back within `flap`: for the tool they never left.
    fn flapped(&self, e: &Event, flap: i64) -> rusqlite::Result<bool> {
        match e.kind {
            Kind::Offline => journal::any(self.store, &e.user_id, Kind::Online, e.at + 1, e.at + flap),
            Kind::Online => journal::any(self.store, &e.user_id, Kind::Offline, e.at - flap, e.at - 1),
            _ => Ok(false),
        }
    }

    /// The friends' events to write: those the tool was closed for, that have settled ([`Job::flapped`] ones left out).
    fn friend_events(&self, flap: i64, plan: &mut Plan) -> rusqlite::Result<Vec<Event>> {
        plan.friends = self.state.friends;
        let mut out = Vec::new();
        let rows = journal::after(self.store, self.state.friends, self.most)?;
        plan.more |= rows.len() == self.most;
        for (seq, e) in rows {
            if let Some(e) = e.filter(|e| !e.kind.is_notice() && e.at >= self.state.since && e.at <= self.now + AHEAD_MS) {
                if e.at > self.now - SETTLES_MS {
                    plan.wait(Wait::Soon);
                    plan.due = Some(e.at + SETTLES_MS);
                    plan.more = false;
                    break;
                }
                if !self.state.ran_at(e.at) && !self.flapped(&e, flap)? {
                    out.push(e);
                }
            }
            plan.friends = seq;
        }
        out.sort_by_key(|e| e.at);
        Ok(out)
    }

    /// The invites, requests and boops that came more than `wait` ago.
    fn notice_events(&self, wait: i64, plan: &mut Plan) -> rusqlite::Result<Vec<Event>> {
        plan.notices = self.state.notices;
        let mut out = Vec::new();
        let rows = journal::after(self.store, self.state.notices, self.most)?;
        let mut full = rows.len() == self.most;
        for (seq, e) in rows {
            if let Some(e) = e.filter(|e| e.kind.is_notice() && !e.a.is_empty() && e.at >= self.state.since && e.at <= self.now + AHEAD_MS) {
                if e.at > self.now - wait {
                    plan.wait(if wait > SETTLES_MS { Wait::Invites } else { Wait::Soon });
                    full = false;
                    break;
                }
                out.push(e);
            }
            plan.notices = seq;
        }
        plan.more |= full;
        Ok(out)
    }

    /// The visits not dealt with yet, oldest first, each with whether it is surely over.
    fn stays(&self) -> rusqlite::Result<Vec<(Stay, bool)>> {
        stays(self.store, self.tool, self.state.since, &self.going(), &self.read, self.now)
    }

    fn going(&self) -> Vec<(i64, String, String)> {
        going(&self.read, self.logs, self.vrchat, self.now)
    }

    /// The stay of this computer that goes on now: its start and place.
    fn open_stay(&self) -> Option<(i64, String)> {
        self.going().into_iter().map(|(start, world, instance)| (start, format!("{world}:{instance}"))).max_by_key(|(start, _)| *start)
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
        if let Some(name) = self.names.borrow().get(world) {
            return name.clone();
        }
        let name: String = self
            .store
            .query_row(
                "SELECT name FROM (SELECT name, start_at AS at FROM stays WHERE world = ?1 AND name <> '' UNION ALL SELECT b, at / 1000 FROM friend_events WHERE a >= ?1 || ':' AND a < ?1 || ';' AND b <> '') ORDER BY at DESC LIMIT 1", // i18n: not shown (SQL)
                [world],
                |r| r.get(0),
            )
            .unwrap_or_default();
        self.names.borrow_mut().insert(world.to_string(), name.clone());
        name
    }
}

/// The stays of this computer's logs that may still go on, each with its start, world and instance. While VRChat runs, that of its newest log,
/// however long nothing was written there (a quiet world, someone asleep). Once it closed, that of any log N4N0 has not read to its end.
fn going(read: &[ReadLog], logs: &[(i64, i64)], vrchat: bool, now: i64) -> Vec<(i64, String, String)> {
    let newest = read.iter().map(|l| (l.made, l.last_at)).max();
    read.iter()
        .filter(|l| {
            let unread = logs.iter().any(|(made, written)| *made == l.made && (l.last_at < written - 120 || now / 1000 - written < SETTLES_MS / 1000));
            unread || (vrchat && newest == Some((l.made, l.last_at)))
        })
        .filter_map(|l| l.open.clone())
        .collect()
}

fn stays(store: &Connection, tool: Tool, since: i64, going: &[(i64, String, String)], read: &[ReadLog], now: i64) -> rusqlite::Result<Vec<(Stay, bool)>> {
    let now = now / 1000;
    let rows: Vec<(i64, i64, String, String, String)> = store
        .prepare_cached("SELECT start_at, seconds, world, name, instance FROM stays WHERE source = 0 AND start_at >= ?1 AND NOT EXISTS (SELECT 1 FROM other_tools_done WHERE tool = ?2 AND what = start_at || ':' || world) ORDER BY start_at LIMIT ?3")? // i18n: not shown (SQL)
        .query_map(params![(since / 1000).max(now - journal::KEPT_MS / 1000), tool as i64, MOST_STAYS as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let newest: i64 = store.query_row("SELECT coalesce(max(start_at), 0) FROM stays WHERE source = 0 AND start_at <= ?1", [now], |r| r.get(0))?; // i18n: not shown (SQL)
    Ok(rows
        .into_iter()
        .map(|(start, seconds, world, name, instance)| {
            let end = start + seconds.max(0);
            let open = going.iter().any(|(s, w, _)| *s == start && *w == world);
            // A visit of this computer is over as soon as its log says so; another computer's, once it stopped growing.
            let here = read.iter().any(|l| l.made <= start + 60 && l.last_at >= end && l.last_at >= start);
            let over = seconds > 0 && !open && (here || now - end >= if newest > start { STAY_SETTLES_S } else { LAST_STAY_SETTLES_S });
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
    /// How long the write-ahead log took to go into the database (milliseconds).
    pub log_ms: u64,
}

/// What the last pass over a tool saw, kept while the app runs: with nothing new, the next ones do not even open the database.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    at: i64,
    files: [Option<(u64, std::time::SystemTime)>; 2],
    last: i64,
    stays: Vec<String>,
    standing: Standing,
    due: Option<i64>,
}

/// Keeps the tools of one account up to date, a pass at a time.
#[derive(Default)]
pub struct Keeper {
    seen: std::collections::HashMap<(String, i64), Seen>,
    open: std::collections::HashSet<i64>,
    /// The first pass (Unix milliseconds): what the tools did before is not known.
    began: Option<i64>,
    /// How much one write takes, once [`CHUNK`] took too long on this computer.
    most: std::collections::HashMap<i64, usize>,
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

/// How often the tool is looked for while something takes long.
const LOOKS: Duration = Duration::from_millis(if cfg!(test) { 40 } else { 250 });

/// The tool is closed, or why nothing is to be done now.
fn closed(tool: Tool, world: &World) -> Result<(), Why> {
    match (world.runs)(tool) {
        Some(false) => Ok(()),
        Some(true) => Err(Why::Started),
        None => Err(Why::CannotTell),
    }
}

/// The tool's database for writing: never made, no wait for a lock another holds. Closed, it leaves beside the file what it found there: a
/// write-ahead log that holds something is the tool's, unless [`take_in_log`] took it in; an empty one goes, as when the tool itself closes.
pub(crate) struct Theirs {
    db: Connection,
    path: PathBuf,
}

impl std::ops::Deref for Theirs {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.db
    }
}

impl std::ops::DerefMut for Theirs {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.db
    }
}

impl Drop for Theirs {
    fn drop(&mut self) {
        if stamp(&backup::wal_of(&self.path)).is_some_and(|(len, _)| len == 0) {
            let _ = self.db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false);
        }
    }
}

/// These settings are the connection's own; nothing of them stays in the file.
pub(crate) fn open_theirs(path: &Path) -> rusqlite::Result<Theirs> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    db.busy_timeout(Duration::from_millis(250))?;
    db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    db.execute_batch("PRAGMA wal_autocheckpoint = 0; PRAGMA cache_size = -8192;")?; // i18n: not shown (SQL)
    Ok(Theirs { db, path: path.to_path_buf() })
}

/// `work` on another thread, given up as soon as `stop` says why (asked every [`LOOKS`]).
fn watched<T: Send>(db: &mut Connection, stop: impl Fn() -> Result<(), Why>, work: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send) -> Result<T, Why> {
    let handle = db.get_interrupt_handle();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        s.spawn(move || {
            lower_priority();
            let _ = tx.send(work(db));
        });
        let mut why = None;
        loop {
            match rx.recv_timeout(LOOKS) {
                Ok(done) => return why.map_or_else(|| done.map_err(|e| failed(&e)), Err),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(Why::Failed),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    why = why.or(stop().err());
                    if why.is_some() {
                        handle.interrupt();
                    }
                }
            }
        }
    })
}

/// This thread below normal priority: Windows does not hand down its parent's.
fn lower_priority() {
    #[cfg(windows)]
    // SAFETY: the calling thread's own pseudo handle.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// A write-ahead log up to this long goes into the database at one go.
const LOG_SHORT: u64 = 8 << 20;

/// Leaves the file as the tool leaves it when it closes: everything in the database, nothing in the write-ahead log. A log with something in
/// it beside a closed tool's file would be read into any older copy the person puts there, and damage it.
///
/// A tool that was ended by force can leave hundreds of megabytes there, which it would take in itself at its next start: these go first
/// without a lock anyone waits for (SQLite's passive checkpoint), given up when the tool starts; then emptying the log takes a moment.
/// Whether the log is empty now; if not, the tool has started, and does it.
pub(crate) fn take_in_log(db: &mut Theirs, tool: Tool, world: &World) -> bool {
    let long = stamp(&backup::wal_of(&db.path)).is_some_and(|(len, _)| len > LOG_SHORT);
    if long && (closed(tool, world).is_err() || watched(db, || closed(tool, world), |db| db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))).is_err()) { // i18n: not shown (SQL)
        return false;
    }
    #[cfg(test)]
    tests::before_log();
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get::<_, i64>(0)).is_ok_and(|busy| busy == 0) // i18n: not shown (SQL)
}

/// Whether SQLite finds the database sound. It reads the whole file: at half speed, and given up when `stop` says so.
fn sound(db: &mut Connection, stop: impl Fn() -> Result<(), Why>) -> Result<bool, Why> {
    watched(db, stop, |db| {
        let mut since = std::time::Instant::now();
        db.progress_handler(2_000, Some(move || {
            let worked = since.elapsed();
            if worked >= Duration::from_millis(5) {
                std::thread::sleep(worked.min(Duration::from_millis(50)));
                since = std::time::Instant::now();
            }
            false
        }))?;
        let is = db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0)); // i18n: not shown (SQL)
        db.progress_handler(0, None::<fn() -> bool>)?;
        Ok(is? == "ok") // i18n: not shown (SQLite's own word)
    })
}

/// The state for the switch as it is (`since`: when it was turned on; 0: off). What happened before that is never written, and an account
/// that was away when it was turned off, or a copy put back, starts with it as the others do.
fn switched(state: &mut State, store: &Connection, tool: Tool, since: i64) -> rusqlite::Result<bool> {
    if state.since == since {
        return Ok(false);
    }
    let from = if since > 0 { journal::before(store, since)? } else { 0 };
    *state = State { since, friends: from, notices: from, anchors: Vec::new(), ..std::mem::take(state) };
    store.execute("DELETE FROM other_tools_done WHERE tool = ?1", [tool as i64])?; // i18n: not shown (SQL)
    Ok(true)
}

impl Keeper {
    /// One pass over `found` for `account`, whose history is `store`. `since`: when the tool's switch was turned on (Unix milliseconds; 0: it is
    /// off). Called about once a minute, on a thread of low priority.
    pub fn pass(&mut self, store: &mut Connection, account: &str, me: &str, found: &Found, since: i64, world: &World) -> Done {
        let began = std::time::Instant::now();
        let mut done = Done { standing: Standing::Off, wrote: 0, held_ms: 0, took_ms: 0, backed_up: false, log_ms: 0 };
        done.standing = match self.go(store, account, me, found, since, world, &mut done) {
            Ok(standing) => standing,
            // The tool opened between two looks: it is open, not in trouble.
            Err(Why::Started) => Standing::Open,
            Err(why) => Standing::Cannot(why),
        };
        done.took_ms = began.elapsed().as_millis() as u64;
        done
    }

    #[allow(clippy::too_many_arguments)]
    fn go(&mut self, store: &mut Connection, account: &str, me: &str, found: &Found, since: i64, world: &World, done: &mut Done) -> Result<Standing, Why> {
        let (tool, path) = (found.tool, found.path.as_path());
        let mut state = State::load(store, tool);
        if switched(&mut state, store, tool, since).map_err(|_| Why::Failed)? {
            state.save(store, tool).map_err(|_| Why::Failed)?;
            self.seen.remove(&(account.to_string(), tool as i64));
        }
        if since == 0 && !state.log_left {
            return Ok(Standing::Off);
        }
        if !path.is_file() {
            return Err(Why::Away);
        }
        let file = backup::name_of(path);
        if state.file != file {
            // Another file (the tool's folder was moved, or it is new): nothing known of the other holds.
            state = State { file: file.clone(), checked: false, anchors: Vec::new(), log_left: false, wrote_at: 0, wrote: 0, ..state };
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
        if state.log_left {
            finish(path, tool, world)?;
            state.log_left = false;
            state.save(store, tool).map_err(|_| Why::Failed)?;
            if since == 0 {
                return Ok(Standing::Off);
            }
        }
        // Once when the tool is noticed to have closed, whatever the last pass saw.
        let closed = self.open.remove(&(tool as i64));
        let read = crate::history_live::read_logs(store);
        let vrchat = (world.vrchat)();
        let open = going(&read, &world.logs, vrchat, world.now);
        let waiting: Vec<String> = stays(store, tool, state.since, &open, &read, world.now).map_err(|_| Why::Failed)?.iter().map(|(s, over)| format!("{} {over}", s.what())).collect();
        let mut seen = Seen { at: world.now, files: [stamp(path), stamp(&backup::wal_of(path))], last: journal::last(store), stays: waiting, standing: Standing::UpToDate, due: None };
        let id = (account.to_string(), tool as i64);
        // Nothing new here and nothing changed there; what waits for its time is looked at when it is due, and every ten minutes.
        if let Some(before) = self.seen.get(&id).filter(|s| !closed && s.files == seen.files && s.last == seen.last && s.stays == seen.stays) {
            let nothing = seen.stays.is_empty() && state.friends.min(state.notices) >= seen.last;
            if nothing || (world.now - before.at < LOOKS_EVERY_MS && before.due.is_none_or(|due| world.now < due)) {
                return Ok(before.standing.clone());
            }
        }
        if let Some(why) = place::trouble(path) {
            return Err(why);
        }
        let mut db = open_theirs(path).map_err(|e| failed(&e))?;
        layout::known(tool, &db, account)?;
        let unseen = *self.began.get_or_insert(world.now) > state.wrote_at || state.ran.last().is_some_and(|r| r.to > state.wrote_at);
        let back = put_back(&db, tool, path, &state, !unseen);
        if back.friends || back.visits {
            crate::log_info!("other tools: {tool} was put back or made anew, looked at again since its switch was turned on", tool = Word(tool.key())); // i18n: not shown (the log)
            let from = journal::before(store, since).map_err(|_| Why::Failed)?;
            state = State { friends: from, notices: from, ran: Vec::new(), anchors: Vec::new(), checked: false, ..state };
        }
        if back.visits {
            store.execute("DELETE FROM other_tools_done WHERE tool = ?1", [tool as i64]).map_err(|_| Why::Failed)?; // i18n: not shown (SQL)
        }
        state
            .settle_ran(|from, to| match tool {
                Tool::Vrcnext => vrcnext::wrote(&db, from, to),
                _ => vrcx::wrote(&db, account, from, to),
            })
            .map_err(|e| failed(&e))?;
        let written = self.write_all(store, &mut db, account, me, tool, path, world, &read, vrchat, &mut state, done);
        if state.log_left {
            let began = std::time::Instant::now();
            if take_in_log(&mut db, tool, world) {
                state.log_left = false;
            }
            done.log_ms = began.elapsed().as_millis() as u64;
            state.made = made(path);
            state.save(store, tool).map_err(|_| Why::Failed)?;
        }
        drop(db);
        let (waits, due) = written?;
        // The files as this pass left them, and what still waits.
        seen.files = [stamp(path), stamp(&backup::wal_of(path))];
        seen.stays.retain(|s| !State::is_done(store, tool, s));
        seen.standing = waits.map_or(Standing::UpToDate, Standing::Waits);
        seen.due = due;
        let standing = seen.standing.clone();
        self.seen.insert(id, seen);
        Ok(standing)
    }

    /// Writes what there is, a piece at a time. What still waits, and when it is due.
    #[allow(clippy::too_many_arguments)]
    fn write_all(&mut self, store: &mut Connection, db: &mut Theirs, account: &str, me: &str, tool: Tool, path: &Path, world: &World, read: &[ReadLog], vrchat: bool, state: &mut State, done: &mut Done) -> Result<(Option<Wait>, Option<i64>), Why> {
        // Known sound and copied: only once there is something to write, which is then looked for again.
        let mut ready = false;
        loop {
            let most = *self.most.entry(tool as i64).or_insert(CHUNK);
            // One view of the database from the first row read to the last written: SQLite refuses the write if anyone wrote meanwhile.
            let tx = db.transaction().map_err(|e| failed(&e))?;
            let job = Job { tool, store, db: &tx, account, me, state, logs: &world.logs, read: read.to_vec(), vrchat, now: world.now, most, names: Default::default() };
            let plan = match tool {
                Tool::Vrcnext => vrcnext::plan(&job),
                _ => vrcx::plan(&job),
            }
            .map_err(|e| failed(&e))?;
            if !plan.ops.is_empty() {
                if !ready {
                    drop(tx);
                    if !state.checked {
                        // It reads the whole file, once: not beside VRChat.
                        let stop = || if (world.vrchat)() { Err(Why::Playing) } else { closed(tool, world) };
                        stop()?;
                        if !sound(db, stop)? {
                            return Err(Why::Damaged);
                        }
                        state.checked = true;
                    }
                    done.backed_up = backup::before_write(tool, path, db, world, state.wrote_at > 0)?;
                    // Said before the write: ended between its commit and the log taken in, the next pass takes it in.
                    state.log_left = true;
                    state.save(store, tool).map_err(|_| Why::Failed)?;
                    ready = true;
                    continue;
                }
                let held = std::time::Instant::now();
                let limit = (most > SMALLEST_CHUNK).then_some(HELD_MOST);
                let Some((entries, anchors)) = write(&tx, &plan, tool, world, limit)? else {
                    drop(tx);
                    done.held_ms = done.held_ms.max(held.elapsed().as_millis() as u64);
                    self.most.insert(tool as i64, (most / 2).max(SMALLEST_CHUNK));
                    continue;
                };
                tx.commit().map_err(|e| failed(&e))?;
                done.held_ms = done.held_ms.max(held.elapsed().as_millis() as u64);
                #[cfg(test)]
                tests::after_commit();
                done.wrote += entries;
                if entries > 0 {
                    (state.wrote_at, state.wrote) = (world.now, done.wrote);
                }
                state.anchors.extend(anchors);
                state.anchors.drain(..state.anchors.len().saturating_sub(ANCHORS));
            } else {
                drop(tx);
            }
            // The tool's database has it: from here a failure only means looking again, and finding it there.
            (state.friends, state.notices) = (plan.friends, plan.notices);
            settle(store, tool, state, &plan.done, world.now).map_err(|_| Why::Failed)?;
            if !plan.more {
                return Ok((plan.waits, plan.due));
            }
            std::thread::sleep(Duration::from_millis(if vrchat { 50 } else { 2 }));
        }
    }

    /// Forgets what was seen, so that the next pass looks at everything (a database put back).
    pub fn look_again(&mut self) {
        self.seen.clear();
    }
}

/// Takes in the log a write of ours left when Orbiters ended right after it. The file may have been changed by hand since: looked at as a whole
/// first, and left as it is when the two do not fit.
fn finish(path: &Path, tool: Tool, world: &World) -> Result<(), Why> {
    if stamp(&backup::wal_of(path)).is_none_or(|(len, _)| len == 0) {
        return Ok(());
    }
    if let Some(why) = place::trouble(path) {
        return Err(why);
    }
    let mut db = open_theirs(path).map_err(|e| failed(&e))?;
    if !sound(&mut db, || closed(tool, world))? {
        return Err(Why::Damaged);
    }
    if take_in_log(&mut db, tool, world) { Ok(()) } else { Err(Why::Locked) }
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

/// What of the tool's database is as before the last writes: it was put back from an older copy, or made anew.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Back {
    friends: bool,
    visits: bool,
}

/// Whether the tool's database is an older copy of the one written to, or a new one. A row that is gone does not say so alone: the person may
/// have deleted it in the tool, and then it must not come back, nor count twice. What does:
/// - the tool was not open since that row was written, so nobody can have deleted it there (`shut`);
/// - VRCX, VRCX-0: a friend's row, which they have no way to delete; or a visit's place and its last line both, which they delete one by one;
/// - VRCNext: its totals are behind the row (deleting an entry leaves them). For friends' rows without one, the last three gone together, which at
///   worst brings rows back that count for nothing;
/// - none of the rows there, and the file itself a newer one.
fn put_back(db: &Connection, tool: Tool, path: &Path, state: &State, shut: bool) -> Back {
    let gone: Vec<bool> = state.anchors.iter().map(|a| !anchored(db, tool, a)).collect();
    if !gone.contains(&true) {
        return Back::default();
    }
    let all = Back { friends: true, visits: true };
    if shut || (!gone.contains(&false) && state.made > 0 && made(path) > state.made) {
        return all;
    }
    let is_gone = |n: usize| gone.get(n) == Some(&true);
    if tool != Tool::Vrcnext {
        let place = |a: &Anchor| a.table.starts_with("gamelog_"); // i18n: not shown (SQL)
        let friend = state.anchors.iter().enumerate().any(|(i, a)| !place(a) && is_gone(i));
        let last: Vec<usize> = (0..gone.len()).filter(|i| state.anchors.get(*i).is_some_and(place)).collect();
        let visit = last.len() >= 2 && last.iter().rev().take(2).all(|i| is_gone(*i));
        return if friend || visit { all } else { Back::default() };
    }
    let behind = |kind: &str| {
        state.anchors.iter().enumerate().any(|(i, a)| is_gone(i) && a.witness.as_ref().is_some_and(|(who, at)| who.starts_with(kind) && !witnessed(db, who, at)))
    };
    if behind("wrld_") {
        return all;
    }
    let friends: Vec<usize> = (0..gone.len()).filter(|i| state.anchors.get(*i).is_some_and(|a| a.table == "friend_events")).collect(); // i18n: not shown (SQL)
    Back { friends: behind("usr_") || (friends.len() >= 3 && friends.iter().rev().take(3).all(|i| is_gone(*i))), visits: false }
}

/// Whether VRCNext's totals of the world or person `who` go as far as `at`.
fn witnessed(db: &Connection, who: &str, at: &str) -> bool {
    let sql = if who.starts_with("wrld_") { "SELECT last_visited >= ?2 FROM world_tracking WHERE world_id = ?1" } else { "SELECT last_status_at >= ?2 FROM user_tracking WHERE user_id = ?1" }; // i18n: not shown (SQL)
    db.query_row(sql, [who, at], |r| r.get::<_, Option<bool>>(0)).is_ok_and(|v| v == Some(true))
}

/// The plan into the tool's database, inside its transaction: how many entries, and the last of them (none: it took longer than `limit`, and is to
/// be taken back). The tool is looked for before the first statement and after the last; one that started meanwhile finds its file untouched.
fn write(tx: &rusqlite::Transaction<'_>, plan: &Plan, tool: Tool, world: &World, limit: Option<Duration>) -> Result<Option<(u64, Vec<Anchor>)>, Why> {
    closed(tool, world)?;
    let (mut entries, mut anchors) = (0, Vec::new());
    let began = std::time::Instant::now();
    let mut looked = began;
    for op in &plan.ops {
        if limit.is_some_and(|l| began.elapsed() > l) {
            return Ok(None);
        }
        if looked.elapsed() > LOOKS {
            closed(tool, world)?;
            looked = std::time::Instant::now();
        }
        let n = tx.prepare_cached(&op.sql).and_then(|mut q| q.execute(rusqlite::params_from_iter(op.values.iter()))).map_err(|e| failed(&e))?;
        if let Some((table, at)) = op.entry.as_ref().filter(|_| n > 0) {
            entries += 1;
            // A row with an id of its own says it; the others are numbered by SQLite.
            let Some(witness) = op.anchor.clone() else { continue };
            let id = match op.values.first() {
                Some(Value::Text(id)) if id.starts_with("n4n0_") => id.clone(),
                _ => tx.last_insert_rowid().to_string(),
            };
            anchors.push(Anchor { table: table.to_string(), id, at: at.clone(), witness });
        }
    }
    #[cfg(test)]
    tests::before_commit();
    closed(tool, world)?;
    Ok(Some((entries, anchors)))
}

/// Puts the copy `from` back as `found`'s database, the present one kept as a copy first. The tool's switch is the caller's to turn off:
/// left on, the next pass would write everything again. `store` is the account's history, which remembers that a log may be left behind.
pub fn restore(store: &Connection, found: &Found, from: &Path, world: &World) -> Result<(), Why> {
    closed(found.tool, world)?;
    if !found.path.is_file() {
        return Err(Why::Away);
    }
    if let Some(why) = place::trouble(&found.path) {
        return Err(why);
    }
    let mut state = State::load(store, found.tool);
    state.log_left = true;
    state.save(store, found.tool).map_err(|_| Why::Failed)?;
    let done = backup::restore(found.tool, &found.path, from, world);
    // Nothing left behind: said so. Else the next pass looks.
    if stamp(&backup::wal_of(&found.path)).is_none_or(|(len, _)| len == 0) {
        state.log_left = false;
        state.save(store, found.tool).map_err(|_| Why::Failed)?;
    }
    done
}
