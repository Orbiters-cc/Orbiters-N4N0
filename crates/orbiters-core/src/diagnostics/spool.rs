//! What the processes of the app share about diagnostics reports, on disk beside the app's log ([`super::spool_dir`]), under one
//! lock (`reports.lock`, let go of by the system when its process ends):
//!
//! - **The consent** (`reports-state.json`, [`State`]): written by the service when the setting is applied ([`apply`]), read by
//!   every process before it keeps a line or a report. Its generation changes at every turn off or on: what was collected under
//!   another generation is never sent.
//! - **The queue** (`reports.jsonl`, one masked report a line): every add rewrites the file at once (a torn write leaves the old
//!   one whole); at most [`WAITING_MAX`], the oldest that is not an error first.
//! - **Crash records** (`crash-<pid>-<n>.json`): what a panicking thread writes alone, without reading or rewriting the queue;
//!   the service masks and queues them ([`super::send`]).
//!
//! Turned off, the queue, the crash records and what was sent (`reports-sent.json`) are deleted.
//!
//! **Off is immediate and survives a kill** (Astra 1214, second look A, B): a turn off is first a mark in this process's
//! memory ([`revoke`]: cannot fail) and a small file of its own beside the state, written at once and flushed ([`veto`],
//! `reports-off`): every process reads both with the state ([`state`]), so nothing waits for the queue's lock or the settings'
//! saver. Only the person's explicit turn on lifts them, once the new consent is written ([`lift`]).
//!
//! **A consent is a random 128-bit id** ([`State::generation`], never a counter), made at every turn on and whenever the state
//! is missing or unreadable; then everything of before (queue, crash records, the run's mark and record) is deleted under the
//! lock (second look F).

use crate::locks::*;
use super::{Severity, Waiting};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const WAITING_MAX: usize = 60;
const FILE: &str = "reports.jsonl";
const LOCK: &str = "reports.lock";
const STATE: &str = "reports-state.json";
pub(crate) const SENT: &str = "reports-sent.json";
const CRASH: &str = "crash-";

/// The person's choice as the service last applied it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The consent's id: random, new at every turn off or on and at every start without a readable state (0: none).
    pub generation: u128,
    pub on: bool,
    /// The notice was answered (or the switch moved): reports may go.
    pub told: bool,
    /// When `on` last changed (milliseconds since 1970): what was logged before is not this generation's.
    pub since_ms: u64,
}

/// Where the turn off is kept on disk ([`veto`]).
const VETO: &str = "reports-off";
/// What else of a run is a diagnostic's, deleted with the queue when a consent ends or a state is lost: the run's mark and its
/// crash record ([`super::ended`]), with what their writes leave beside them.
pub(crate) const RUN_FILES: &[&str] = &["service-running.json", "service-exit.json", "service-running.json.tmp", "service-running.json.alive", "service-crash.bin", "service-crash.txt"];

/// The folders turned off in this process ([`revoke`]).
static REVOKED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

fn revoked(dir: &Path) -> bool {
    REVOKED.locked().iter().any(|d| d == dir)
}

/// Off in this process at once, whatever the disk does.
pub fn revoke(dir: &Path) {
    let mut all = REVOKED.locked();
    if !all.iter().any(|d| d == dir) {
        all.push(dir.to_path_buf());
    }
}

/// The turn off, on disk at once (written and flushed, no lock): every process reads it with the state, and a start finds
/// it whatever the settings file says.
pub fn veto(dir: &Path) -> std::io::Result<()> {
    use std::io::Write as _;
    std::fs::create_dir_all(dir)?;
    let mut file = std::fs::File::create(dir.join(VETO))?;
    file.write_all(b"off\n")?;
    file.sync_all()
}

/// Whether a turn off is kept on disk.
pub fn vetoed(dir: &Path) -> bool {
    dir.join(VETO).exists()
}

/// The person turned it on again and the new consent is written: the turn off goes, on disk and in this process.
pub(crate) fn lift(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(VETO));
    REVOKED.locked().retain(|d| d != dir);
}

/// The process forgets its turn off (tests: a process that was killed).
#[cfg(test)]
pub(crate) fn forget_revocation(dir: &Path) {
    REVOKED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|d| d != dir);
}

/// The queue's lock, within `wait` (`None` when another process holds it longer, or it cannot be made).
pub fn hold(dir: &Path, wait: Duration) -> Option<File> {
    std::fs::create_dir_all(dir).ok()?;
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(LOCK)).ok()?;
    let until = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return None,
        }
    }
}

/// The state as written, if it reads and holds a consent.
fn written(dir: &Path) -> Option<State> {
    std::fs::read(dir.join(STATE)).ok().and_then(|b| serde_json::from_slice::<State>(&b).ok()).filter(|s| s.generation != 0)
}

/// The consent now: off when none is written or it does not read, when this process was turned off ([`revoke`]) or a turn off
/// is kept on disk ([`veto`]).
pub fn state(dir: &Path) -> State {
    let state = written(dir).unwrap_or_default();
    if state.on && (revoked(dir) || vetoed(dir)) {
        return State { on: false, ..state };
    }
    state
}

/// A new consent's id: random, never 0.
fn new_id() -> u128 {
    uuid::Uuid::new_v4().as_u128().max(1)
}

/// The service applies the setting: written at once. A turn on or off, or a state that was missing or did not read, makes a new
/// consent (a new random id) and deletes everything of before: what waits, what was sent, the crash records, the run's mark and
/// record. A turn off kept on disk or in this process reads as off here: only [`lift`] after this ends it.
pub fn apply(dir: &Path, on: bool, told: bool, now_ms: u64) -> std::io::Result<State> {
    apply_within(dir, on, told, now_ms, APPLY_WAIT)
}

/// How long [`apply`] waits for the queue's lock.
pub const APPLY_WAIT: Duration = Duration::from_secs(2);

/// [`apply`], waiting at most `wait` for the queue's lock.
pub fn apply_within(dir: &Path, on: bool, told: bool, now_ms: u64, wait: Duration) -> std::io::Result<State> {
    let _held = hold(dir, wait).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::WouldBlock))?;
    let read = written(dir);
    let before = state(dir);
    let mut next = State { told, ..before };
    if read.is_none() || before.on != on {
        next = State { generation: new_id(), on, told, since_ms: now_ms };
        forget(dir);
    }
    if !on {
        forget(dir);
    }
    if Some(next) != read {
        crate::write_atomic(&dir.join(STATE), &serde_json::to_vec(&next)?)?;
    }
    Ok(next)
}

/// Everything waiting, every crash record, what was sent and what a run left: gone (under [`hold`]). The record of a run that is
/// still mapped stays until it lets it go ([`super::ended::disarm`]).
fn forget(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(FILE));
    let _ = std::fs::remove_file(dir.join(SENT));
    for path in crash_records(dir) {
        let _ = std::fs::remove_file(path);
    }
    for name in RUN_FILES {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// Every report waiting, the oldest first (a line that does not read is left out, the others kept).
pub fn read(dir: &Path) -> Vec<Waiting> {
    let text = std::fs::read(dir.join(FILE)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The queue as `all` says, written at once (under [`hold`]).
pub fn write(dir: &Path, all: &[Waiting]) -> std::io::Result<()> {
    let mut lines = String::new();
    for w in all {
        lines.push_str(&serde_json::to_string(w)?);
        lines.push('\n');
    }
    crate::write_atomic(&dir.join(FILE), lines.as_bytes())
}

/// Adds `report` within `wait` for the lock, if the consent still keeps it (its generation, on): the whole queue written again
/// at once. Past [`WAITING_MAX`], the oldest report that is not an error goes (the oldest error when all are). `Ok(false)`: not
/// kept (off, or another generation).
pub fn append(dir: &Path, report: &Waiting, wait: Duration) -> std::io::Result<bool> {
    let _held = hold(dir, wait).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::WouldBlock))?;
    let now = state(dir);
    if !now.on || now.generation != report.generation {
        return Ok(false);
    }
    let mut all = read(dir);
    all.push(report.clone());
    trim(&mut all);
    write(dir, &all)?;
    Ok(true)
}

/// `all` down to [`WAITING_MAX`]: the oldest that are not errors first.
pub fn trim(all: &mut Vec<Waiting>) {
    while all.len() > WAITING_MAX {
        let at = all.iter().position(|w| w.severity != Severity::Error).unwrap_or(0);
        all.remove(at);
    }
}

/// The crash records waiting, oldest name first.
pub fn crash_records(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(CRASH) && n.ends_with(".json")))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

/// Writes a crash record collected under consent `generation`, only while that consent holds: under the queue's lock if it is
/// free at once (a turn off holding it is never waited for: the record is dropped), never read or rewriting the queue.
pub fn write_crash_under(dir: &Path, generation: u128, bytes: &[u8]) -> std::io::Result<bool> {
    let Some(_held) = hold(dir, Duration::ZERO) else { return Ok(false) };
    let now = state(dir);
    if !now.on || now.generation != generation {
        return Ok(false);
    }
    write_crash(dir, bytes).map(|()| true)
}

/// Writes a crash record of its own, without the lock or the queue (a panicking thread).
pub fn write_crash(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let at = time::OffsetDateTime::now_utc().unix_timestamp_nanos();
    std::fs::create_dir_all(dir)?;
    // Written whole beside, then named: a reader never sees half of one.
    let name = format!("{CRASH}{at:024}-{}-{n}", std::process::id());
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, dir.join(format!("{name}.json")))
}
