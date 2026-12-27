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
//! **Done is done.** What was written, was found already there, or was left out, is never written again for that tool and account, whatever the
//! file looks like later: a deletion in the tool stays one, and a copy put back stays the copy. Also when the account's history, which holds
//! what is done, is an older one or a new one ([`notes`]). In doubt something is left out rather than written twice.
//!
//! **Only what N4N0 saw itself**: the friends from [`crate::friend_journal`], the visits, people and videos from the history's rows whose
//! source is N4N0 (VRChat's own logs), here or on another of the person's computers. Never a row an import brought.
//!
//! **Once.** What a tool's database already has is looked for before each write (the tool ran, or wrote the same moment), and what the tool reads by itself at its next start (VRChat's logs) is left to it: see [`vrcx`] and [`vrcnext`].

pub mod backup;
pub mod layout;
mod notes;
pub mod place;
mod vrcnext;
pub mod vrcnext_flows;
mod vrcx;
#[cfg(test)]
mod tests;

pub use crate::history_store::Source as Tool;
use crate::app_log::Word;
use crate::friend_journal::{self as journal, Event, Kind};
use crate::history_live::ReadLog;
use crate::history_store as hs;
use crate::vrchat_accounts as va;
use notes::Notes;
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
const MOST_STAYS: usize = 300;
/// The time a write may take with SQLite's lock; past it, it is taken back and made in smaller pieces.
const HELD_MOST: Duration = Duration::from_millis(180);
/// A pass that found nothing to write is not made again before this, unless something new came or what waits is due.
const LOOKS_EVERY_MS: i64 = 600_000;
/// A switch turned on longer ago than this, of which neither the account's history nor the notes know anything: both were lost.
const LOST_MS: i64 = 600_000;
/// Free space on the tool's drive under which its database is not opened: its write-ahead log and index need some.
const DRIVE_MIN: u64 = 16 << 20;
/// The times a tool was seen running that are kept.
const RUNS: usize = 1_000;

/// The tools written to, in the order the settings show them.
pub const TOOLS: [Tool; 4] = [Tool::Vrcx, Tool::Vrcx0, Tool::Vrcx0Nanashi, Tool::Vrcnext];

/// Whether the tool is VRCX-0 or its fork: the same tables and the same way of reading VRChat's logs on.
fn like_vrcx0(tool: Tool) -> bool {
    matches!(tool, Tool::Vrcx0 | Tool::Vrcx0Nanashi)
}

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
    /// The drive its database is on is full.
    Full,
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
            Why::Full => "its drive is full",                 // i18n: not shown (the log)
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
    /// Whether a program other than this one has the file open, or its log, whatever it is called (none: the system would not say).
    pub held: &'a dyn Fn(&Path) -> Option<bool>,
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
            v => i.db_path.is_file().then_some(Found { tool: v.stored(), path: i.db_path }),
        })
        .collect();
    out.extend(va::vrcnext_dir().and_then(|d| va::vrcnext_db_for_account(&d, account)).filter(|p| p.is_file()).map(|path| Found { tool: Tool::Vrcnext, path }));
    out.sort_by_key(|f| TOOLS.iter().position(|t| *t == f.tool));
    out
}

/// A time the tool was seen running (Unix milliseconds), and, once it closed, the part of it in which it wrote for this account (`sure`): it may
/// have run under another account, or signed out. One in which it wrote nothing for this account is let go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Ran {
    from: i64,
    to: i64,
    #[serde(default)]
    sure: Option<(i64, i64)>,
    /// Its files when it was first seen in it ([`stamps`]), and whether they changed since.
    #[serde(default)]
    files: String,
    #[serde(default)]
    writes: bool,
    /// From when it may have run, and until when: before and after it was seen so, there is a minute nobody looked in ([`State::ran_at`]).
    #[serde(default)]
    around: (i64, i64),
    /// It was not seen running: its files changed while N4N0 was not there (VRCNext only, whose rows can be deleted).
    #[serde(default)]
    unseen: bool,
}


/// A write about to be made. Found at the next pass, it says Orbiters ended before the write was settled.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Intent {
    /// The tool's files before it ([`stamps`]).
    files: String,
    friends: i64,
    notices: i64,
    done: Vec<String>,
}

/// What is kept for a tool and an account, in the account's history (`meta`, never carried by device sync).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// The moment the tool's switch was turned on (Unix milliseconds; 0: it is off). The moment itself is the setting's, one for every account.
    since: i64,
    /// The journal's rows dealt with, for friends and for invites and requests. Never back.
    friends: i64,
    notices: i64,
    /// When the tool was seen running.
    ran: Vec<Ran>,
    /// How many writes there were; [`notes`] says the same, or this is an older history.
    writes: u64,
    /// Nothing that was due by then is written (Unix milliseconds): the last write before this history was an older or a new one.
    floor: i64,
    /// The tool's files as they were last known ([`stamps`]), and when.
    left: Option<(String, i64)>,
    intent: Option<Intent>,
    /// The last write that wrote something, and how much.
    wrote_at: i64,
    wrote: u64,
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

    /// Whether the tool ran at `at` and had been for long enough to write what happened then. `whole`: also when it may have been, for what is
    /// not there may have been deleted; only someone going offline it surely writes minutes later.
    fn ran_at(&self, at: i64, whole: bool, offline: bool) -> bool {
        self.ran.iter().any(|r| {
            r.sure.is_some_and(|(from, to)| at >= from && at <= to && if whole { r.unseen || !offline || at <= to - ENDS_MS } else { at >= r.from + STARTS_MS && at <= r.to - ENDS_MS })
        })
    }

    /// Whether the tool was seen running, and wrote for this account, at any time from `from` to `to`; `unseen`: whether it may have been, by its files.
    fn ran_in(&self, from: i64, to: i64, unseen: bool) -> bool {
        self.ran.iter().any(|r| r.sure.is_some() && r.unseen == unseen && from <= r.to && to >= r.from)
    }

    /// The tool is seen running at `now`: a stretch goes on when it was last seen so within six minutes, for a pass can be late. A new one may
    /// have begun at `since`.
    fn saw_running(&mut self, now: i64, since: i64, files: String) {
        match self.ran.last_mut().filter(|r| r.sure.is_none() && !r.unseen && (0..=360_000).contains(&(now - r.to))) {
            Some(last) => (last.to, last.writes) = (now, last.writes || last.files != files),
            None => self.ran.push(Ran { from: now, to: now, sure: None, files, writes: false, around: (since, now), unseen: false }),
        }
        self.ran.drain(..self.ran.len().saturating_sub(RUNS));
    }

    /// The clock was ahead and is right again: nothing noted of the past lies after `now`, or it would cover what is yet to happen. Whether
    /// anything was cut.
    fn not_after(&mut self, now: i64) -> bool {
        let ahead = |r: &Ran| r.to.max(r.around.1).max(r.sure.map_or(0, |s| s.1)) > now;
        if self.floor <= now && !self.ran.iter().any(ahead) {
            return false;
        }
        self.floor = self.floor.min(now);
        self.ran.retain(|r| r.from <= now && r.sure.is_none_or(|s| s.0 <= now));
        for r in &mut self.ran {
            r.to = r.to.min(now);
            r.around = (r.around.0.min(now), r.around.1.min(now));
            r.sure = r.sure.map(|(from, to)| (from, to.min(now)));
        }
        true
    }

    /// Nobody knows whether the tool ran from `from`, or a moment before, to `to`: what is not in VRCNext from then may have been deleted there.
    fn unknown(&mut self, tool: Tool, from: i64, to: i64) {
        if tool == Tool::Vrcnext {
            self.ran.push(Ran { from: from - SETTLES_MS, to, sure: None, files: String::new(), writes: true, around: (0, 0), unseen: true });
        }
    }

    /// Of the times the tool ran, what it wrote for this account itself: between its first and its last row of the account in each. What
    /// N4N0 saw outside of that the tool would have written too, had it been signed in to the account; a moment it did write is found. `whole`: the
    /// database is this account's alone, and its rows can be deleted: a run in which it wrote anything counts from beginning to end.
    fn settle_ran(&mut self, whole: bool, wrote: impl Fn(i64, i64) -> rusqlite::Result<Option<(i64, i64)>>) -> rusqlite::Result<()> {
        let mut out = Vec::with_capacity(self.ran.len());
        for r in &self.ran {
            let sure = match r.sure {
                None if whole => (r.writes || wrote(r.from, r.to)?.is_some()).then_some(if r.unseen { (r.from, r.to) } else { (r.around.0.min(r.from), r.around.1.max(r.to)) }),
                None => wrote(r.from, r.to)?,
                known => known,
            };
            out.extend(sure.map(|_| Ran { sure, files: String::new(), ..r.clone() }));
        }
        self.ran = out;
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
    /// An entry the person sees in the tool.
    entry: bool,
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
        self.ops.push(Op { sql: sql.clone(), values, entry: false });
    }

    fn entry(&mut self, sql: &Arc<str>, values: Vec<Value>) {
        self.ops.push(Op { sql: sql.clone(), values, entry: true });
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
        let from = self.state.since.max(self.state.floor - SETTLES_MS + 1);
        let mut out = Vec::new();
        let rows = journal::after(self.store, self.state.friends, self.most)?;
        plan.more |= rows.len() == self.most;
        for (seq, e) in rows {
            if let Some(e) = e.filter(|e| !e.kind.is_notice() && e.at >= from && e.at <= self.now + AHEAD_MS) {
                if e.at > self.now - SETTLES_MS {
                    plan.wait(Wait::Soon);
                    plan.due = Some(e.at + SETTLES_MS);
                    plan.more = false;
                    break;
                }
                if !self.state.ran_at(e.at, self.tool == Tool::Vrcnext, e.kind == Kind::Offline) && !self.flapped(&e, flap)? {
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
        let from = self.state.since.max(self.state.floor - wait + 1);
        let mut out = Vec::new();
        let rows = journal::after(self.store, self.state.notices, self.most)?;
        let mut full = rows.len() == self.most;
        for (seq, e) in rows {
            if let Some(e) = e.filter(|e| e.kind.is_notice() && !e.a.is_empty() && e.at >= from && e.at <= self.now + AHEAD_MS) {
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

    /// A visit of another start N4N0 has at that very moment (Unix milliseconds) in the same world: a row of it is not one of `stay`.
    fn another_stay(&self, stay: &Stay, at: i64) -> rusqlite::Result<bool> {
        if at % 1000 != 0 || at / 1000 == stay.start {
            return Ok(false);
        }
        self.store.prepare_cached("SELECT EXISTS(SELECT 1 FROM stays WHERE source = 0 AND start_at = ?1 AND world = ?2)")?.query_row(params![at / 1000, stay.world], |r| r.get(0)) // i18n: not shown (SQL)
    }

    /// Whether a log file of this computer tells of `stay`.
    fn logged_here(&self, stay: &Stay) -> bool {
        self.logs.iter().any(|(from, to)| stay.start >= from - 60 && stay.start <= to + 60)
    }

    fn going(&self) -> Vec<(i64, String, String)> {
        going(&self.read, self.logs, self.vrchat, self.now)
    }

    /// The stay of this computer that goes on now: its start and place.
    fn open_stay(&self) -> Option<(i64, String)> {
        self.going().into_iter().map(|(start, world, instance)| (start, format!("{world}:{instance}"))).max_by_key(|(start, _)| *start)
    }

    /// Who was met during `stay`. Of two visits at the same time (the clock was set back) the later one's: nobody is in both.
    fn met(&self, stay: &Stay) -> rusqlite::Result<Vec<Met>> {
        self.store
            .prepare_cached("SELECT u.vrc_id, m.name, m.start_at, m.seconds FROM met m JOIN users u ON u.id = m.user_idx WHERE m.source = 0 AND m.start_at BETWEEN ?1 AND ?2 AND NOT EXISTS (SELECT 1 FROM stays s WHERE s.source = 0 AND s.start_at > ?1 AND s.start_at <= m.start_at AND s.start_at + s.seconds >= m.start_at) ORDER BY m.start_at, u.vrc_id")? // i18n: not shown (SQL)
            .query_map(params![stay.start, stay.end], |r| Ok(Met { user_id: r.get(0)?, name: r.get(1)?, start: r.get(2)?, seconds: r.get(3)? }))?
            .filter(|m| m.as_ref().map_or(true, |m| m.user_id != self.account && m.seconds > 0))
            .collect::<rusqlite::Result<Vec<Met>>>()
            .map(|all| {
                // Nobody comes twice without leaving: what a wrong clock put into the same time is another visit's.
                let mut until = std::collections::HashMap::new();
                all.into_iter().filter(|m| until.get(&m.user_id).is_none_or(|t| m.start >= *t) && until.insert(m.user_id.clone(), m.start + m.seconds).is_none_or(|_| true)).collect()
            })
    }

    /// The videos of a visit: when each played and its address.
    fn videos(&self, stay: &Stay) -> rusqlite::Result<Vec<(i64, String)>> {
        self.store
            .prepare_cached("SELECT at, url FROM watched WHERE source = 0 AND at BETWEEN ?1 AND ?2 AND NOT EXISTS (SELECT 1 FROM stays s WHERE s.source = 0 AND s.start_at > ?1 AND s.start_at <= at AND s.start_at + s.seconds >= at) ORDER BY at")? // i18n: not shown (SQL)
            .query_map(params![stay.start, stay.end], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    /// A world's name as N4N0 itself last saw it, for a row made before the name came. One that came in from another tool, or from a file somebody made,
    /// is not passed on: what is written into a tool's database is what N4N0 recorded.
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
                "SELECT name FROM (SELECT name, start_at AS at FROM stays WHERE source = 0 AND world = ?1 AND name <> '' UNION ALL SELECT b, at / 1000 FROM friend_events WHERE a >= ?1 || ':' AND a < ?1 || ';' AND b <> '') ORDER BY at DESC LIMIT 1", // i18n: not shown (SQL)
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

/// (One that ends ahead of now was dated by a clock that was wrong.)
fn stays(store: &Connection, tool: Tool, since: i64, going: &[(i64, String, String)], read: &[ReadLog], now: i64) -> rusqlite::Result<Vec<(Stay, bool)>> {
    let now = now / 1000;
    let rows: Vec<(i64, i64, String, String, String)> = store
        .prepare_cached("SELECT start_at, seconds, world, name, instance FROM stays WHERE source = 0 AND start_at >= ?1 AND start_at + seconds <= ?4 AND NOT EXISTS (SELECT 1 FROM other_tools_done WHERE tool = ?2 AND what = start_at || ':' || world) ORDER BY start_at LIMIT ?3")? // i18n: not shown (SQL)
        .query_map(params![(since / 1000).max(now - journal::KEPT_MS / 1000), tool as i64, MOST_STAYS as i64, now + AHEAD_MS / 1000], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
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
    /// The tools whose drive was full: its free space and the moment then. Not tried again before there is more, or ten minutes later.
    full: std::collections::HashMap<i64, (u64, i64)>,
    /// The account of each tool's last pass: another's, or none since Orbiters started, says nobody looked at the tool meanwhile.
    looked: std::collections::HashMap<i64, String>,
    /// When a tool was last seen closed.
    closed_at: std::collections::HashMap<i64, i64>,
    /// How much one write takes, once [`CHUNK`] took too long on this computer.
    most: std::collections::HashMap<i64, usize>,
}

fn stamp(path: &Path) -> Option<(u64, std::time::SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// When the files were last written to, if that was from `from` to `now` (Unix milliseconds); else `now`.
fn changed_by(path: &Path, from: i64, now: i64) -> i64 {
    let at = |(_, at): (u64, std::time::SystemTime)| i64::try_from(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis()).ok();
    [stamp(path), stamp(&backup::wal_of(path))].into_iter().flatten().filter_map(at).max().filter(|at| (from..now).contains(at)).unwrap_or(now)
}

/// The database and its write-ahead log as they are now: any write into them, by anyone, makes this another. An empty log is as none.
fn stamps(path: &Path) -> String {
    [stamp(path), stamp(&backup::wal_of(path)).filter(|(len, _)| *len > 0)]
        .map(|s| s.map_or("-".to_string(), |(len, at)| format!("{len}:{}", at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()))))
        .join("|")
}

fn failed(e: &rusqlite::Error) -> Why {
    match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => Why::Locked,
        Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) => Why::Damaged,
        Some(rusqlite::ErrorCode::DiskFull) => Why::Full,
        _ => Why::Failed,
    }
}

/// Whether the files at `path` can be written. SQLite falls back to only reading one that cannot, and then leaves its log and index beside it as
/// only readable too: the tool could not write any more.
fn writable(path: &Path) -> Result<(), Why> {
    let mut index = path.as_os_str().to_owned();
    index.push("-shm"); // i18n: not shown (a file name)
    for p in [path.to_path_buf(), backup::wal_of(path), index.into()] {
        match std::fs::OpenOptions::new().write(true).open(p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(Why::Failed),
            _ => {}
        }
    }
    Ok(())
}

/// How often the tool is looked for while something takes long.
#[cfg(not(test))]
fn looks() -> Duration {
    Duration::from_millis(250)
}

/// (A test can say how often: [`tests::LOOKS`].)
#[cfg(test)]
fn looks() -> Duration {
    tests::LOOKS.get()
}

/// The tool is closed, or why nothing is to be done now.
fn closed(tool: Tool, world: &World) -> Result<(), Why> {
    match (world.runs)(tool) {
        Some(false) => Ok(()),
        Some(true) => Err(Why::Started),
        None => Err(Why::CannotTell),
    }
}

/// The tool is closed, and its database in nobody's hands: several programs use VRCX's file under names of their own. Where the system does not
/// say who has it open, the names decide.
fn free_of_others(tool: Tool, path: &Path, world: &World) -> Result<(), Why> {
    closed(tool, world)?;
    if (world.held)(path) == Some(true) { Err(Why::Locked) } else { Ok(()) }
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
    va::readable_times(&db);
    Ok(Theirs { db, path: path.to_path_buf() })
}

/// `work` on another thread, given up as soon as `stop` says why (asked every [`looks`]).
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
            match rx.recv_timeout(looks()) {
                Ok(done) => {
                    #[cfg(test)]
                    tests::CUT_SHORT.set(why.is_some() && done.is_err());
                    return why.map_or_else(|| done.map_err(|e| failed(&e)), Err);
                }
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
pub(crate) fn lower_priority() {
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
/// The log is empty then; if not, why (the tool started, and does it; the drive is full).
pub(crate) fn take_in_log(db: &mut Theirs, tool: Tool, world: &World) -> Result<(), Why> {
    let long = stamp(&backup::wal_of(&db.path)).is_some_and(|(len, _)| len > LOG_SHORT);
    if long {
        closed(tool, world)?;
        watched(db, || closed(tool, world), |db| db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(())))?; // i18n: not shown (SQL)
    }
    #[cfg(test)]
    tests::before_log();
    match db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get::<_, i64>(0)) { // i18n: not shown (SQL)
        Ok(0) => Ok(()),
        Ok(_) => Err(Why::Locked),
        Err(e) => Err(failed(&e)),
    }
}

/// Whether SQLite finds the database sound. It reads the whole file: at half speed, and given up when `stop` says so.
fn sound(db: &mut Connection, stop: impl Fn() -> Result<(), Why>) -> Result<bool, Why> {
    #[cfg(test)]
    tests::CHECKS.set(tests::CHECKS.get() + 1);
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

impl Keeper {
    /// One pass over `found` for `account`, whose history is `store`. `since`: when the tool's switch was turned on (Unix milliseconds; 0: it is
    /// off). Called about once a minute, on a thread of low priority.
    pub fn pass(&mut self, store: &mut Connection, account: &str, me: &str, found: &Found, since: i64, world: &World) -> Done {
        let began = std::time::Instant::now();
        let mut done = Done { standing: Standing::Off, wrote: 0, held_ms: 0, took_ms: 0, backed_up: false, log_ms: 0 };
        // The file itself, links followed: its log lies beside it, not beside a link to it.
        let path = backup::real(&found.path);
        done.standing = match self.go(store, account, me, found.tool, &path, since, world, &mut done) {
            Ok(standing) => standing,
            // The tool opened between two looks: it is open, not in trouble.
            Err(Why::Started) => Standing::Open,
            Err(why) => {
                match why {
                    // Not read again until it is another file.
                    Why::Damaged => {
                        if let Ok((mut notes, _)) = Notes::load(&world.backups) {
                            let note = notes.file(&path);
                            (note.checked, note.damaged) = (false, stamps(&path));
                            let _ = notes.save(&world.backups);
                        }
                    }
                    Why::Full => {
                        self.full.entry(found.tool as i64).or_insert((free_beside(&path, world).unwrap_or(0), world.now));
                    }
                    _ => {}
                }
                Standing::Cannot(why)
            }
        };
        done.took_ms = began.elapsed().as_millis() as u64;
        done
    }

    #[allow(clippy::too_many_arguments)]
    fn go(&mut self, store: &mut Connection, account: &str, me: &str, tool: Tool, path: &Path, since: i64, world: &World, done: &mut Done) -> Result<Standing, Why> {
        let id = (account.to_string(), tool as i64);
        let mut state = State::load(store, tool);
        let (mut notes, noted) = Notes::load(&world.backups)?;
        if since == 0 {
            if state.since != 0 {
                state.since = 0;
                state.save(store, tool).map_err(|_| Why::Failed)?;
                self.seen.remove(&id);
            }
            // The database of a tool that is off is not looked at. Only what a write of ours may have left beside it goes in, tried once.
            if std::mem::take(&mut notes.file(path).log_left) && notes.save(&world.backups).is_ok() && path.is_file() {
                let _ = finish(path, tool, world);
            }
            return Ok(Standing::Off);
        }
        if state.not_after(world.now) {
            state.save(store, tool).map_err(|_| Why::Failed)?;
            self.seen.remove(&id);
        }
        let as_noted = notes.clone();
        if state.since != since {
            // What happened before the switch was turned on is never written, and what is done stays done: the journal is not gone back in.
            let from = journal::before(store, since).map_err(|_| Why::Failed)?;
            // On for long, and nobody knows of a write: that was lost, here and there.
            let lost = state == State::default() && !noted && world.now - since > LOST_MS;
            state = State { since, friends: state.friends.max(from), notices: state.notices.max(from), floor: if lost { world.now } else { state.floor }, left: None, ..state };
            if lost {
                // Said in both places as a write is, for the history may be lost once more before there is one.
                state.writes = 1;
                state.unknown(tool, world.now, world.now);
            }
            state.save(store, tool).map_err(|_| Why::Failed)?;
            self.seen.remove(&id);
        }
        let own = notes.account(tool, account);
        if own.writes > state.writes {
            // The account's history is an older one, or new: what was due by the last write is done, whatever it says.
            crate::log_info!("other tools: {tool}: the history is older than the last write, nothing of before is written", tool = Word(tool.key())); // i18n: not shown (the log)
            (state.floor, state.writes) = (state.floor.max(own.at.min(world.now)), own.writes);
            state.unknown(tool, state.floor, world.now);
            state.save(store, tool).map_err(|_| Why::Failed)?;
            self.seen.remove(&id);
        } else if own.writes < state.writes {
            (own.writes, own.at, own.wrote) = (state.writes, own.at.max(world.now), own.wrote || state.wrote_at > 0);
        }
        notes.file(path).on_at = since;
        if notes != as_noted || !noted {
            notes.save(&world.backups)?;
        }
        if !path.is_file() {
            return Err(Why::Away);
        }
        // Changed while N4N0 was not there to see who did it: the tool ran, some time between then and its last change.
        let away = self.looked.insert(tool as i64, account.to_string()).as_deref() != Some(account);
        if let Some((_, from)) = state.left.clone().filter(|(files, from)| away && tool == Tool::Vrcnext && *from < world.now && *files != stamps(path)) {
            // Running still: until now. (Changed by a write of N4N0 itself that was cut short: until then, a few minutes at most.)
            let to = if (world.runs)(tool) == Some(true) { world.now } else { changed_by(path, from, world.now) };
            // Seen running until then, it ran on: who went offline just before, it wrote after N4N0 was gone.
            let from = if state.ran.last().is_some_and(|r| r.sure.is_none() && r.to >= from) { from - ENDS_MS } else { from };
            state.ran.push(Ran { from, to, sure: None, files: String::new(), writes: true, around: (0, 0), unseen: true });
            state.left = Some((stamps(path), world.now));
            state.save(store, tool).map_err(|_| Why::Failed)?;
        }
        match (world.runs)(tool) {
            None => return Err(Why::CannotTell),
            Some(true) => {
                state.saw_running(world.now, self.may_run_since(tool, world.now), stamps(path));
                state.left = Some((stamps(path), world.now));
                self.open.insert(tool as i64);
                state.save(store, tool).map_err(|_| Why::Failed)?;
                return Ok(Standing::Open);
            }
            Some(false) => {
                self.closed_at.insert(tool as i64, world.now);
            }
        }
        if let Some(i) = state.intent.take() {
            // Orbiters ended in the middle of a write. The files as they were before it: it was not made. Else it was, and the tool may have been used
            // since, or a copy put back: what is not there then stays out.
            let made = i.files != stamps(path);
            if made {
                (state.friends, state.notices) = (state.friends.max(i.friends), state.notices.max(i.notices));
            }
            settle(store, tool, &state, if made { &i.done } else { &[] }, world.now).map_err(|_| Why::Failed)?;
        }
        if !notes.file(path).damaged.is_empty() && notes.file(path).damaged == stamps(path) {
            return Err(Why::Damaged);
        }
        if notes.file(path).log_left {
            self.room_beside(tool, path, world)?;
            finish(path, tool, world)?;
            notes.file(path).log_left = false;
            notes.save(&world.backups)?;
        }
        // Once when the tool is noticed to have closed, whatever the last pass saw.
        let closed = self.open.remove(&(tool as i64));
        let read = crate::history_live::read_logs(store);
        let vrchat = (world.vrchat)();
        let open = going(&read, &world.logs, vrchat, world.now);
        let waiting: Vec<String> = stays(store, tool, state.since, &open, &read, world.now).map_err(|_| Why::Failed)?.iter().map(|(s, over)| format!("{} {over}", s.what())).collect();
        let mut seen = Seen { at: world.now, files: [stamp(path), stamp(&backup::wal_of(path))], last: journal::last(store), stays: waiting, standing: Standing::UpToDate, due: None };
        // Nothing new here and nothing changed there; what waits for its time is looked at when it is due, and every ten minutes.
        if let Some(before) = self.seen.get(&id).filter(|s| !closed && s.files == seen.files && s.last == seen.last && s.stays == seen.stays) {
            let nothing = seen.stays.is_empty() && state.friends.min(state.notices) >= seen.last;
            if nothing || ((0..LOOKS_EVERY_MS).contains(&(world.now - before.at)) && before.due.is_none_or(|due| world.now < due)) {
                return Ok(before.standing.clone());
            }
        }
        if let Some(why) = place::trouble(path) {
            return Err(why);
        }
        if let Err(why) = free_of_others(tool, path, world) {
            // Another program at work on it: what it writes itself is looked for as the tool's own.
            if why == Why::Locked {
                state.saw_running(world.now, self.may_run_since(tool, world.now), stamps(path));
                state.left = Some((stamps(path), world.now));
                self.open.insert(tool as i64);
                state.save(store, tool).map_err(|_| Why::Failed)?;
            }
            return Err(why);
        }
        // Emptied (a crash, a full drive): SQLite takes that for a new database without tables.
        let bytes = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
        if bytes(path) == 0 && bytes(&backup::wal_of(path)) == 0 {
            return Err(Why::Damaged);
        }
        self.room_beside(tool, path, world)?;
        writable(path)?;
        let mut db = open_theirs(path).map_err(|e| failed(&e))?;
        layout::known(tool, &db, account)?;
        if let Some(r) = state.ran.last_mut().filter(|r| tool == Tool::Vrcnext && r.sure.is_none() && !r.unseen) {
            // It went on for a moment after it was last seen.
            r.around.1 = changed_by(path, r.to, world.now);
            r.writes |= r.files != stamps(path);
        }
        state
            .settle_ran(tool == Tool::Vrcnext, |from, to| match tool {
                Tool::Vrcnext => vrcnext::wrote(&db, from, to),
                _ => vrcx::wrote(&db, account, from, to),
            })
            .map_err(|e| failed(&e))?;
        let written = self.write_all(store, &mut db, account, me, tool, path, world, &read, vrchat, &mut state, &mut notes, done);
        let mut left = Ok(());
        if notes.file(path).log_left {
            let began = std::time::Instant::now();
            left = take_in_log(&mut db, tool, world);
            done.log_ms = began.elapsed().as_millis() as u64;
            if left.is_ok() {
                notes.file(path).log_left = false;
                notes.save(&world.backups)?;
            }
        }
        drop(db);
        // As they are now, with the log taken in: what changes them from here on is somebody else.
        let files = stamps(path);
        // (Said again now and then: what still waits may be weeks from the last change.)
        if state.left.as_ref().is_none_or(|(f, at)| *f != files || !(0..LOOKS_EVERY_MS).contains(&(world.now - at))) {
            state.left = Some((files, world.now));
            state.save(store, tool).map_err(|_| Why::Failed)?;
        }
        let (waits, due) = written?;
        if left == Err(Why::Full) {
            return Err(Why::Full);
        }
        // The files as this pass left them, and what still waits.
        seen.files = [stamp(path), stamp(&backup::wal_of(path))];
        seen.stays.retain(|s| !State::is_done(store, tool, s));
        seen.standing = waits.map_or(Standing::UpToDate, Standing::Waits);
        seen.due = due;
        let standing = seen.standing.clone();
        self.seen.insert(id, seen);
        Ok(standing)
    }

    /// From when a tool now seen running may have run. What VRCNext wrote in its first moments may have been deleted since, so for it that is when it
    /// was last seen closed; of the others it is now, and their rows of before are found.
    fn may_run_since(&self, tool: Tool, now: i64) -> i64 {
        self.closed_at.get(&(tool as i64)).copied().filter(|at| tool == Tool::Vrcnext && (now - 360_000..now).contains(at)).unwrap_or(now)
    }

    /// Whether the tool's drive has room for its write-ahead log; one that was full is not tried again before something was freed, or ten minutes later.
    fn room_beside(&mut self, tool: Tool, path: &Path, world: &World) -> Result<(), Why> {
        let free = free_beside(path, world);
        if free.is_some_and(|f| f < DRIVE_MIN) {
            return Err(Why::Full);
        }
        if let Some((was, at)) = self.full.get(&(tool as i64)) {
            if free.is_none_or(|f| f <= was + (1 << 20)) && (0..LOOKS_EVERY_MS).contains(&(world.now - at)) {
                return Err(Why::Full);
            }
            self.full.remove(&(tool as i64));
        }
        Ok(())
    }

    /// Writes what there is, a piece at a time. What still waits, and when it is due.
    #[allow(clippy::too_many_arguments)]
    fn write_all(&mut self, store: &mut Connection, db: &mut Theirs, account: &str, me: &str, tool: Tool, path: &Path, world: &World, read: &[ReadLog], vrchat: bool, state: &mut State, notes: &mut Notes, done: &mut Done) -> Result<(Option<Wait>, Option<i64>), Why> {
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
                    let wrote = notes.wrote(tool, account);
                    // Without room for the copy the file is not even read.
                    if backup::due(tool, path, world, wrote).is_some() {
                        backup::room(path, world)?;
                    }
                    if !notes.file(path).checked {
                        // It reads the whole file, once: not beside VRChat.
                        let stop = || if (world.vrchat)() { Err(Why::Playing) } else { closed(tool, world) };
                        stop()?;
                        if !sound(db, stop)? {
                            return Err(Why::Damaged);
                        }
                        let note = notes.file(path);
                        (note.checked, note.damaged) = (true, String::new());
                        notes.save(&world.backups)?;
                    }
                    done.backed_up = backup::before_write(tool, path, db, world, wrote)?;
                    // Said before the write: ended between its commit and the log taken in, the next pass takes it in.
                    notes.file(path).log_left = true;
                    notes.save(&world.backups)?;
                    ready = true;
                    continue;
                }
                // Asked again right before the write; from here on SQLite's own lock keeps others out.
                free_of_others(tool, path, world)?;
                // Before anything is written, both places know of it: the account's history first, or a note of a write it never heard of would
                // hold back what is still to be written.
                state.writes += 1;
                state.intent = Some(Intent { files: stamps(path), friends: plan.friends, notices: plan.notices, done: plan.done.clone() });
                state.save(store, tool).map_err(|_| Why::Failed)?;
                note(notes, tool, account, state.writes, world.now);
                notes.account(tool, account).wrote = true;
                notes.save(&world.backups)?;
                let held = std::time::Instant::now();
                let limit = (most > SMALLEST_CHUNK).then_some(HELD_MOST);
                let written = write(&tx, &plan, tool, world, limit).and_then(|n| match n {
                    Some(n) => tx.commit().map(|()| Some(n)).map_err(|e| failed(&e)),
                    None => {
                        drop(tx);
                        Ok(None)
                    }
                });
                done.held_ms = done.held_ms.max(held.elapsed().as_millis() as u64);
                state.intent = None;
                let entries = match written {
                    Ok(Some(entries)) => entries,
                    not => {
                        // Taken back: as if it had not been tried.
                        state.save(store, tool).map_err(|_| Why::Failed)?;
                        not?;
                        self.most.insert(tool as i64, (most / 2).max(SMALLEST_CHUNK));
                        continue;
                    }
                };
                #[cfg(test)]
                tests::after_commit();
                done.wrote += entries;
                if entries > 0 {
                    (state.wrote_at, state.wrote) = (world.now, done.wrote);
                }
            } else {
                drop(tx);
                if !plan.done.is_empty() || (plan.friends, plan.notices) != (state.friends, state.notices) {
                    // What is found there, or left out, is done as what is written is.
                    state.writes += 1;
                }
            }
            (state.friends, state.notices) = (plan.friends, plan.notices);
            state.left = Some((stamps(path), world.now));
            settle(store, tool, state, &plan.done, world.now).map_err(|_| Why::Failed)?;
            if notes.account(tool, account).writes != state.writes {
                note(notes, tool, account, state.writes, world.now);
                notes.save(&world.backups)?;
            }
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

fn note(notes: &mut Notes, tool: Tool, account: &str, writes: u64, now: i64) {
    let own = notes.account(tool, account);
    // Never back, also when the clock is.
    (own.writes, own.at) = (writes, own.at.max(now));
}

fn free_beside(path: &Path, world: &World) -> Option<u64> {
    path.parent().and_then(world.free)
}

/// Takes in the log a write of ours left when Orbiters ended right after it. The file may have been changed by hand since: looked at as a whole
/// first, and left as it is when the two do not fit.
fn finish(path: &Path, tool: Tool, world: &World) -> Result<(), Why> {
    if stamp(&backup::wal_of(path)).is_none_or(|(len, _)| len == 0) {
        return Ok(());
    }
    free_of_others(tool, path, world)?;
    if let Some(why) = place::trouble(path) {
        return Err(why);
    }
    writable(path)?;
    let mut db = open_theirs(path).map_err(|e| failed(&e))?;
    // Held by another program: said before the whole of it is read.
    db.execute_batch("BEGIN IMMEDIATE; ROLLBACK").map_err(|e| failed(&e))?; // i18n: not shown (SQL)
    if !sound(&mut db, || closed(tool, world))? {
        return Err(Why::Damaged);
    }
    take_in_log(&mut db, tool, world)
}

impl State {
    fn is_done(store: &Connection, tool: Tool, seen: &str) -> bool {
        let what = seen.split(' ').next().unwrap_or_default();
        store.query_row("SELECT EXISTS(SELECT 1 FROM other_tools_done WHERE tool = ?1 AND what = ?2)", params![tool as i64, what], |r| r.get(0)).unwrap_or(false) // i18n: not shown (SQL)
    }
}

/// The visits done are never forgotten: a few dozen bytes each.
fn settle(store: &mut Connection, tool: Tool, state: &State, done: &[String], now: i64) -> rusqlite::Result<()> {
    let tx = store.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for what in done {
        tx.execute("INSERT OR IGNORE INTO other_tools_done (tool, what, at) VALUES (?1, ?2, ?3)", params![tool as i64, what, now])?; // i18n: not shown (SQL)
    }
    state.save(&tx, tool)?;
    tx.commit()
}

/// The plan into the tool's database, inside its transaction: how many entries (none: it took longer than `limit`, and is to be taken back). The
/// tool is looked for before the first statement and after the last; one that started meanwhile finds its file untouched.
fn write(tx: &rusqlite::Transaction<'_>, plan: &Plan, tool: Tool, world: &World, limit: Option<Duration>) -> Result<Option<u64>, Why> {
    closed(tool, world)?;
    let mut entries = 0;
    let began = std::time::Instant::now();
    let mut looked = began;
    for op in &plan.ops {
        if limit.is_some_and(|l| began.elapsed() > l) {
            return Ok(None);
        }
        if looked.elapsed() > looks() {
            closed(tool, world)?;
            looked = std::time::Instant::now();
        }
        let n = tx.prepare_cached(&op.sql).and_then(|mut q| q.execute(rusqlite::params_from_iter(op.values.iter()))).map_err(|e| failed(&e))?;
        entries += u64::from(op.entry && n > 0);
    }
    #[cfg(test)]
    tests::before_commit();
    closed(tool, world)?;
    Ok(Some(entries))
}

/// Puts the copy `from` back as `found`'s database, the present one kept as a copy first. The tool's switch is the caller's to turn off. What was
/// done stays done: turned on again, only what happens from then on is written. 
pub fn restore(found: &Found, from: &Path, world: &World) -> Result<(), Why> {
    closed(found.tool, world)?;
    let path = &backup::real(&found.path);
    if !path.is_file() {
        return Err(Why::Away);
    }
    free_of_others(found.tool, path, world)?;
    if let Some(why) = place::trouble(path) {
        return Err(why);
    }
    writable(path)?;
    let (mut notes, _) = Notes::load(&world.backups)?;
    notes.file(path).log_left = true;
    let on_at = notes.file(path).on_at;
    notes.save(&world.backups)?;
    let done = backup::restore(found.tool, path, from, world, on_at);
    // Nothing left behind: said so. Else the next pass looks.
    if stamp(&backup::wal_of(path)).is_none_or(|(len, _)| len == 0) {
        notes.file(path).log_left = false;
        notes.save(&world.backups)?;
    }
    done
}
