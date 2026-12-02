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
    /// Changes at every turn off or on.
    pub generation: u64,
    pub on: bool,
    /// The notice was answered (or the switch moved): reports may go.
    pub told: bool,
    /// When `on` last changed (milliseconds since 1970): what was logged before is not this generation's.
    pub since_ms: u64,
}

impl State {
    /// Whether what is collected now may be kept: on, and from this generation's start.
    pub fn keeps(&self, at_ms: u64) -> bool {
        self.on && at_ms >= self.since_ms
    }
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

/// The consent now. None written yet (no service applied it): off.
pub fn state(dir: &Path) -> State {
    std::fs::read(dir.join(STATE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The service applies the setting: written at once, the generation changed when `on` changed; turned off, everything waiting
/// and what was sent is deleted.
pub fn apply(dir: &Path, on: bool, told: bool, now_ms: u64) -> std::io::Result<State> {
    let _held = hold(dir, Duration::from_secs(2)).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::WouldBlock))?;
    let before = state(dir);
    let exists = dir.join(STATE).exists();
    let mut next = State { told, ..before };
    if before.on != on || !exists {
        next = State { generation: before.generation + 1, on, told, since_ms: now_ms };
    }
    if !on {
        forget(dir);
    }
    if next != before || !exists {
        crate::write_atomic(&dir.join(STATE), &serde_json::to_vec(&next)?)?;
    }
    Ok(next)
}

/// Everything waiting, every crash record and what was sent: gone (under [`hold`]).
fn forget(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(FILE));
    let _ = std::fs::remove_file(dir.join(SENT));
    for path in crash_records(dir) {
        let _ = std::fs::remove_file(path);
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
