//! The copies of other tools' databases: one before the first write of each day, the last three kept, in N4N0's own folder. Made with
//! SQLite's backup, so that what the tool left in its write-ahead log is in it, and put back with it, as one transaction of the tool's
//! database.

use super::{Tool, Why, World};
use rusqlite::backup::{Backup as Copy, StepResult};
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Copies kept for a database.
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

/// The copies of `path`, the newest first.
pub fn list(dir: &Path, tool: Tool, path: &Path) -> Vec<Backup> {
    let start = start_of(tool, path);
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
    out.into_iter().map(|(_, b)| b).collect()
}

/// The day's copy, made unless it is there. Whether it was made now.
pub(super) fn today(tool: Tool, path: &Path, db: &Connection, world: &World) -> Result<bool, Why> {
    let start = start_of(tool, path);
    let to = world.backups.join(format!("{start}{}.sqlite3", day(world.now)));
    if to.is_file() {
        return Ok(false);
    }
    make(tool, path, db, &to, world)?;
    for old in list(&world.backups, tool, path).into_iter().skip(KEPT) {
        let _ = std::fs::remove_file(old.path);
    }
    Ok(true)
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
    let clean = || {
        for end in ["", "-wal", "-shm", "-journal"] { // i18n: not shown (file names)
            let mut p = partial.as_os_str().to_owned();
            p.push(end);
            let _ = std::fs::remove_file(PathBuf::from(p));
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
    let (pages, rest) = if world.gentle { GENTLE } else { (PAGES, REST) };
    let (mut looked, mut waited) = (Instant::now(), Duration::ZERO);
    loop {
        match copy.step(pages).map_err(|e| super::failed(&e))? {
            StepResult::Done => return Ok(()),
            StepResult::More => std::thread::sleep(rest),
            _ if waited < Duration::from_secs(1) => {
                waited += Duration::from_millis(50);
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => return Err(Why::Locked),
        }
        if looked.elapsed() > Duration::from_millis(250) {
            looked = Instant::now();
            if (world.runs)(tool) != Some(false) {
                return Err(Why::Started);
            }
        }
    }
}

/// Puts `from` back as the tool's database at `path`: checked first, the present state kept as `…-before-restore`, then all pages in one
/// transaction of it, taken back whole if the tool starts or this computer stops meanwhile.
pub(super) fn restore(tool: Tool, path: &Path, from: &Path, world: &World) -> Result<(), Why> {
    let copy = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|_| Why::NoBackup)?;
    if !super::sound(&copy).unwrap_or(false) {
        return Err(Why::NoBackup);
    }
    let now = super::open_theirs(path).map_err(|e| super::failed(&e))?;
    let kept = world.backups.join(format!("{}before-restore.sqlite3", start_of(tool, path)));
    // The write needs as much again in the tool's own folder.
    let need = size(from) + LEAVE;
    let free = path.parent().and_then(world.free).ok_or(Why::Failed)?;
    if free < need {
        return Err(Why::Space { need, free });
    }
    make(tool, path, &now, &kept, world)?;
    drop(now);
    let mut theirs = super::open_theirs(path).map_err(|e| super::failed(&e))?;
    run(&copy, &mut theirs, tool, world)?;
    // The copy is one file; the tool's is kept as the tool keeps it.
    theirs.query_row("PRAGMA journal_mode = WAL", [], |r| r.get::<_, String>(0)).map_err(|e| super::failed(&e))?; // i18n: not shown (SQL)
    super::take_in_log(&theirs);
    Ok(())
}
