//! The copies of other tools' databases, in N4N0's own folder: the one from before N4N0 ever wrote to it, kept for good; one before the first
//! write of each later day, the last three kept; and what a restored copy replaced, the last three kept. Made with
//! SQLite's backup, so that what the tool left in its write-ahead log is in it, and put back with it, as one transaction of the tool's
//! database.

use super::{Tool, Why, World};
use rusqlite::backup::{Backup as Copy, StepResult};
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Copies of the days, and of what was replaced, kept for a database.
pub const KEPT: usize = 3;
/// Free space left on the drive beyond a copy (AGENTS.md's disk rule).
pub const LEAVE: u64 = 2 << 30;
/// Pages copied in one go, and the rest given to the disk after it.
const PAGES: i32 = 1024;
const REST: Duration = Duration::from_millis(5);
/// The same while VRChat runs: some 60 MB a second at most.
const GENTLE: (i32, Duration) = (256, Duration::from_millis(15));

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Backup {
    pub path: PathBuf,
    /// When it was made (Unix seconds).
    pub at: i64,
    pub bytes: u64,
}

pub(super) fn wal_of(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push("-wal"); // i18n: not shown (a file name)
    p.into()
}

/// What stands for the database at `path` in names and records: nothing of the person's folders.
pub(super) fn name_of(path: &Path) -> String {
    Sha256::digest(path.to_string_lossy().as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// Where the copies go: this computer's own data, never a folder that follows the person to another.
pub fn folder() -> PathBuf {
    crate::paths::local_data_root().join("other-tools-backups") // i18n: not shown (a file name)
}

fn size(path: &Path) -> u64 {
    [path.to_path_buf(), wal_of(path)].iter().map(|p| std::fs::metadata(p).map_or(0, |m| m.len())).sum()
}

fn day(now: i64) -> String {
    let now = now / 1000;
    let t = time::OffsetDateTime::from_unix_timestamp(now + i64::from(crate::presence_history::local_utc_offset_secs(now))).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!("{:04}-{:02}-{:02}", t.year(), t.month() as u8, t.day())
}

fn start_of(tool: Tool, path: &Path) -> String {
    format!("{}-{}-", tool.key(), name_of(path))
}

const FIRST: &str = "first-"; // i18n: not shown (a file name)
const REPLACED: &str = "before-restore-"; // i18n: not shown (a file name)

/// The files of `path` whose name goes on with `kind`, the newest first, each with what follows in its name.
fn named(dir: &Path, tool: Tool, path: &Path, kind: &str) -> Vec<(String, Backup)> {
    let start = format!("{}{kind}", start_of(tool, path));
    let mut out: Vec<(String, Backup)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let day = name.strip_prefix(&start)?.strip_suffix(".sqlite3")?.to_string();
            if !day.starts_with(|c: char| c.is_ascii_digit()) {
                return None;
            }
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            let at = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
            Some((day, Backup { path: e.path(), at, bytes: m.len() }))
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

/// The copies of a database.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Copies {
    /// From before N4N0 first wrote to it.
    pub first: Option<Backup>,
    /// Of the later days, the newest first.
    pub days: Vec<Backup>,
    /// What a restored copy replaced, the newest first.
    pub replaced: Vec<Backup>,
}

impl Copies {
    pub fn bytes(&self) -> u64 {
        self.first.iter().chain(&self.days).chain(&self.replaced).map(|b| b.bytes).sum()
    }
}

pub fn copies(dir: &Path, tool: Tool, path: &Path) -> Copies {
    let of = |kind| named(dir, tool, path, kind).into_iter().map(|(_, b)| b).collect::<Vec<_>>();
    // The oldest, should there ever be two.
    Copies { first: of(FIRST).pop(), days: of(""), replaced: of(REPLACED) }
}

/// The copy to have before a write: the first one ever, or else the day's, made unless it is there. `wrote`: N4N0 wrote to this database before
/// (without the first copy, someone took it away: a later one is none). Whether one was made now.
pub(super) fn before_write(tool: Tool, path: &Path, db: &Connection, world: &World, wrote: bool) -> Result<bool, Why> {
    let (start, day) = (start_of(tool, path), day(world.now));
    let first = named(&world.backups, tool, path, FIRST);
    if first.iter().any(|(d, _)| *d == day) {
        return Ok(false);
    }
    if first.is_empty() && !wrote {
        make(tool, path, db, &world.backups.join(format!("{start}{FIRST}{day}.sqlite3")), world)?;
        return Ok(true);
    }
    let to = world.backups.join(format!("{start}{day}.sqlite3"));
    if to.is_file() {
        return Ok(false);
    }
    make(tool, path, db, &to, world)?;
    keep_last(world, tool, path, "");
    Ok(true)
}

fn keep_last(world: &World, tool: Tool, path: &Path, kind: &str) {
    for (_, old) in named(&world.backups, tool, path, kind).into_iter().skip(KEPT) {
        let _ = std::fs::remove_file(old.path);
    }
}

/// A copy of `db` (the database at `path`) at `to`, under another name until it is whole.
fn make(tool: Tool, path: &Path, db: &Connection, to: &Path, world: &World) -> Result<(), Why> {
    std::fs::create_dir_all(&world.backups).map_err(|_| Why::NoBackup)?;
    let need = size(path) + LEAVE;
    let free = (world.free)(&world.backups).ok_or(Why::NoBackup)?;
    if free < need {
        return Err(Why::Space { need, free });
    }
    let partial = to.with_extension("partial"); // i18n: not shown (a file name)
    // Of an earlier day too, when Orbiters ended in the middle of one.
    let start = start_of(tool, path);
    let clean = || {
        for left in std::fs::read_dir(&world.backups).into_iter().flatten().flatten() {
            let name = left.file_name().to_string_lossy().into_owned();
            if name.starts_with(&start) && name.contains(".partial") { // i18n: not shown (a file name)
                let _ = std::fs::remove_file(left.path());
            }
        }
    };
    clean();
    let made = (|| {
        let mut copy = Connection::open(&partial).map_err(|_| Why::NoBackup)?;
        run(db, &mut copy, tool, world)?;
        // On its own: one file, whatever the original's log is.
        copy.query_row("PRAGMA journal_mode = DELETE", [], |r| r.get::<_, String>(0)).map_err(|_| Why::NoBackup)?; // i18n: not shown (SQL)
        drop(copy);
        std::fs::rename(&partial, to).map_err(|_| Why::NoBackup)
    })();
    clean();
    made
}

/// Copies `from` into `to`, left at once when the tool starts: a copy not finished is taken back by SQLite.
fn run(from: &Connection, to: &mut Connection, tool: Tool, world: &World) -> Result<(), Why> {
    let copy = Copy::new(from, to).map_err(|_| Why::NoBackup)?;
    let mut gentle = (world.vrchat)();
    let (mut looked, mut waited) = (Instant::now(), Duration::ZERO);
    loop {
        let (pages, rest) = if gentle { GENTLE } else { (PAGES, REST) };
        match copy.step(pages).map_err(|e| super::failed(&e))? {
            StepResult::Done => return Ok(()),
            StepResult::More => std::thread::sleep(rest),
            _ if waited < Duration::from_secs(1) => {
                waited += Duration::from_millis(50);
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => return Err(Why::Locked),
        }
        if looked.elapsed() > super::LOOKS {
            looked = Instant::now();
            super::closed(tool, world)?;
            gentle = (world.vrchat)();
        }
    }
}

/// Puts `from` back as the tool's database at `path`: checked first, the present state kept as a copy of its own (never in place of
/// an earlier one: the second press of "Restore" would take the last trace of it), then all pages in one transaction of it, taken back whole if the tool starts or this computer stops meanwhile.
pub(super) fn restore(tool: Tool, path: &Path, from: &Path, world: &World) -> Result<(), Why> {
    let mut copy = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|_| Why::NoBackup)?;
    match super::sound(&mut copy, || super::closed(tool, world)) {
        Ok(true) => {}
        Err(why @ (Why::Started | Why::CannotTell)) => return Err(why),
        _ => return Err(Why::NoBackup),
    }
    let now = super::open_theirs(path).map_err(|e| super::failed(&e))?;
    let t = time::OffsetDateTime::from_unix_timestamp(world.now / 1000).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    let when = format!("{}{REPLACED}{}-{:02}{:02}{:02}", start_of(tool, path), day(world.now), t.hour(), t.minute(), t.second());
    let kept = (0..100).map(|n| world.backups.join(if n == 0 { format!("{when}.sqlite3") } else { format!("{when}-{n}.sqlite3") })).find(|p| !p.exists()).ok_or(Why::NoBackup)?; // i18n: not shown (a file name)
    // The write needs as much again in the tool's own folder.
    let need = size(from) + LEAVE;
    let free = path.parent().and_then(world.free).ok_or(Why::Failed)?;
    if free < need {
        return Err(Why::Space { need, free });
    }
    make(tool, path, &now, &kept, world)?;
    keep_last(world, tool, path, REPLACED);
    drop(now);
    let mut theirs = super::open_theirs(path).map_err(|e| super::failed(&e))?;
    run(&copy, &mut theirs, tool, world)?;
    // The copy is one file; the tool's is kept as the tool keeps it.
    theirs.query_row("PRAGMA journal_mode = WAL", [], |r| r.get::<_, String>(0)).map_err(|e| super::failed(&e))?; // i18n: not shown (SQL)
    super::take_in_log(&mut theirs, tool, world);
    Ok(())
}
