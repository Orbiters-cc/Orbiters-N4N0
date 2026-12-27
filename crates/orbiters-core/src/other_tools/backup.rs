//! The copies of other tools' databases, in N4N0's own folder: the one from before N4N0 ever wrote to it, kept for good; one before the first
//! write of each later day, the last three kept; and what a restored copy replaced, the last three kept and the first since the tool's switch was
//! last turned on. Made with SQLite's backup, so that what the tool left in its write-ahead log is in it, and put back with it, as one transaction
//! of the tool's database. Days and times in the names are UTC. Beside them is what [`super::notes`] keeps.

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

/// Where the database at `path` really is, links followed: SQLite keeps its log beside the file itself. As given when it is not there.
pub(super) fn real(path: &Path) -> PathBuf {
    let Ok(real) = path.canonicalize() else { return path.to_path_buf() };
    // Windows gives an extended path, which not everything takes.
    match real.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(plain) if plain.as_bytes().get(1) == Some(&b':') => PathBuf::from(plain),
        _ => real,
    }
}

/// What stands for `what` in names and records: nothing of the person's folders.
fn hashed(what: &std::ffi::OsStr) -> String {
    Sha256::digest(what.to_string_lossy().as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

pub(super) fn name_of(path: &Path) -> String {
    hashed(path.as_os_str())
}

/// Where the copies go: this computer's own data, never a folder that follows the person to another.
pub fn folder() -> PathBuf {
    crate::paths::local_data_root().join("other-tools-backups") // i18n: not shown (a file name)
}

fn size(path: &Path) -> u64 {
    [path.to_path_buf(), wal_of(path)].iter().map(|p| std::fs::metadata(p).map_or(0, |m| m.len())).sum()
}

fn utc(ms: i64) -> time::OffsetDateTime {
    time::OffsetDateTime::from_unix_timestamp(ms / 1000).unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
}

fn day(now: i64) -> String {
    let t = utc(now);
    format!("{:04}-{:02}-{:02}", t.year(), t.month() as u8, t.day())
}

pub(super) fn moment(now: i64) -> String {
    let t = utc(now);
    format!("{}-{:02}{:02}{:02}", day(now), t.hour(), t.minute(), t.second())
}

/// The tool's, wherever its database was moved to: the copy from before N4N0 stays that. VRCNext has one for each account, told apart by its name.
fn start_of(tool: Tool, path: &Path) -> String {
    match tool {
        Tool::Vrcnext => format!("{}-{}-", tool.key(), hashed(real(path).file_name().unwrap_or_default())),
        _ => format!("{}-", tool.key()),
    }
}

const FIRST: &str = "first-"; // i18n: not shown (a file name)
const REPLACED: &str = "before-restore-"; // i18n: not shown (a file name)
/// A damaged database is kept as it is, with what lay beside it.
const BESIDE: [&str; 2] = ["-wal", "-shm"]; // i18n: not shown (file names)

fn with(path: &Path, end: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(end);
    p.into()
}

/// The tool's files whose name goes on with `kind`, the newest first, each with what follows in its name. One dated ahead of `now` was made by a clock
/// that was wrong: it counts as the oldest.
fn named(dir: &Path, tool: Tool, path: &Path, kind: &str, now: i64) -> Vec<(String, Backup)> {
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
            let beside: u64 = BESIDE.iter().filter_map(|end| std::fs::metadata(with(&e.path(), end)).ok()).map(|m| m.len()).sum();
            Some((day, Backup { path: e.path(), at, bytes: m.len() + beside }))
        })
        .collect();
    let tomorrow = moment(now.saturating_add(86_400_000));
    out.sort_by(|a, b| (a.0 > tomorrow).cmp(&(b.0 > tomorrow)).then_with(|| b.0.cmp(&a.0)));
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

/// The copies there are at `now` (Unix milliseconds).
pub fn copies(dir: &Path, tool: Tool, path: &Path, now: i64) -> Copies {
    let of = |kind| named(dir, tool, path, kind, now).into_iter().map(|(_, b)| b).collect::<Vec<_>>();
    // The oldest, should there ever be two.
    Copies { first: of(FIRST).pop(), days: of(""), replaced: of(REPLACED) }
}

/// The copy still to be made before a write (none: it is there): the first one ever, or else the day's. `wrote`: N4N0 wrote to this database
/// before (without the first copy, someone took it away: a later one is none).
pub(super) fn due(tool: Tool, path: &Path, world: &World, wrote: bool) -> Option<PathBuf> {
    let (start, day) = (start_of(tool, path), day(world.now));
    let first = named(&world.backups, tool, path, FIRST, world.now);
    if first.iter().any(|(d, _)| *d == day) {
        return None;
    }
    let kind = if first.is_empty() && !wrote { FIRST } else { "" };
    Some(world.backups.join(format!("{start}{kind}{day}.sqlite3"))).filter(|to| !to.is_file())
}

/// Makes the copy to have before a write, unless it is there. Whether one was made now.
pub(super) fn before_write(tool: Tool, path: &Path, db: &Connection, world: &World, wrote: bool) -> Result<bool, Why> {
    let Some(to) = due(tool, path, world, wrote) else { return Ok(false) };
    make(tool, path, db, &to, world)?;
    keep_last(world, tool, path, "", &to, 0);
    Ok(true)
}

/// Deletes all but the last copies of a kind, never `new`, the one just made, nor the oldest made since `since` (Unix milliseconds; 0: none).
fn keep_last(world: &World, tool: Tool, path: &Path, kind: &str, new: &Path, since: i64) {
    let all = named(&world.backups, tool, path, kind, world.now);
    let from = moment(since);
    let oldest = all.iter().rev().find(|(when, _)| since > 0 && *when >= from).map(|(_, b)| b.path.clone());
    for (_, old) in all.iter().filter(|(_, b)| b.path != new).skip(KEPT - 1).filter(|(_, b)| Some(&b.path) != oldest.as_ref()) {
        let _ = std::fs::remove_file(&old.path);
        for end in BESIDE {
            let _ = std::fs::remove_file(with(&old.path, end));
        }
    }
}

/// Whether a copy of `path` fits, and the space to leave beside it.
pub(super) fn room(path: &Path, world: &World) -> Result<(), Why> {
    // The folder is made with the first copy; until then its drive is that of the one above it.
    let at = world.backups.ancestors().find(|a| a.is_dir()).unwrap_or(&world.backups);
    let need = size(path) + LEAVE;
    let free = (world.free)(at).ok_or(Why::NoBackup)?;
    if free < need { Err(Why::Space { need, free }) } else { Ok(()) }
}

/// A copy of `db` (the database at `path`) at `to`, under another name until it is whole.
fn make(tool: Tool, path: &Path, db: &Connection, to: &Path, world: &World) -> Result<(), Why> {
    std::fs::create_dir_all(&world.backups).map_err(|_| Why::NoBackup)?;
    room(path, world)?;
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
        // Its own drive full is another matter than the tool's.
        run(db, &mut copy, tool, world).map_err(|why| if why == Why::Full { Why::NoBackup } else { why })?;
        // On its own: one file, whatever the original's log is.
        copy.query_row("PRAGMA journal_mode = DELETE", [], |r| r.get::<_, String>(0)).map_err(|e| if super::failed(&e) == Why::Damaged { Why::Damaged } else { Why::NoBackup })?; // i18n: not shown (SQL)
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
        if looked.elapsed() > super::looks() {
            looked = Instant::now();
            super::closed(tool, world)?;
            gentle = (world.vrchat)();
        }
    }
}

/// Puts `from` back as the tool's database at `path`: checked first, the present state kept as a copy of its own (never in place of
/// an earlier one: the second press of "Restore" would take the last trace of it), then all pages in one transaction of it, taken back whole if
/// the tool starts or this computer stops meanwhile. A present database SQLite cannot read is kept as it is, file by file, and replaced by a new one.
/// `on_at`: when the tool's switch was last turned on.
pub(super) fn restore(tool: Tool, path: &Path, from: &Path, world: &World, on_at: i64) -> Result<(), Why> {
    let mut copy = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|_| Why::NoBackup)?;
    match super::sound(&mut copy, || super::closed(tool, world)) {
        Ok(true) => {}
        Err(why @ (Why::Started | Why::CannotTell)) => return Err(why),
        _ => return Err(Why::NoBackup),
    }
    let when = format!("{}{REPLACED}{}", start_of(tool, path), moment(world.now));
    let kept = (0..100).map(|n| world.backups.join(if n == 0 { format!("{when}.sqlite3") } else { format!("{when}-{n}.sqlite3") })).find(|p| !p.exists()).ok_or(Why::NoBackup)?; // i18n: not shown (a file name)
    // The write needs as much again in the tool's own folder.
    let need = size(from) + LEAVE;
    let free = path.parent().and_then(world.free).ok_or(Why::Failed)?;
    if free < need {
        return Err(Why::Space { need, free });
    }
    let whole = super::open_theirs(path).map_err(|e| super::failed(&e)).and_then(|now| make(tool, path, &now, &kept, world));
    let written = match whole {
        Ok(()) => write_over(tool, path, &copy, world),
        Err(why) => Err(why),
    };
    match written {
        Err(Why::Damaged) => {
            if !kept.exists() {
                keep_as_it_is(path, &kept, world)?;
            }
            replace(tool, path, &copy, world)?;
        }
        other => other?,
    }
    // Only now: a restore that failed takes no earlier copy with it.
    keep_last(world, tool, path, REPLACED, &kept, on_at);
    Ok(())
}

fn write_over(tool: Tool, path: &Path, copy: &Connection, world: &World) -> Result<(), Why> {
    let mut theirs = super::open_theirs(path).map_err(|e| super::failed(&e))?;
    run(copy, &mut theirs, tool, world)?;
    as_theirs(&theirs)?;
    // The tool started: it does it itself.
    let _ = super::take_in_log(&mut theirs, tool, world);
    Ok(())
}

/// The copy is one file; the tool's is kept as the tool keeps it.
fn as_theirs(db: &Connection) -> Result<(), Why> {
    db.query_row("PRAGMA journal_mode = WAL", [], |r| r.get::<_, String>(0)).map(drop).map_err(|e| super::failed(&e)) // i18n: not shown (SQL)
}

/// The files of a database SQLite cannot read, as they are, at `kept`.
fn keep_as_it_is(path: &Path, kept: &Path, world: &World) -> Result<(), Why> {
    room(path, world)?;
    std::fs::create_dir_all(&world.backups).map_err(|_| Why::NoBackup)?;
    let made = ["", BESIDE[0], BESIDE[1]].iter().try_for_each(|end| match std::fs::copy(with(path, end), with(kept, end)) {
        Err(e) if !(e.kind() == std::io::ErrorKind::NotFound && !end.is_empty()) => Err(e),
        _ => Ok(()),
    });
    made.map_err(|_| {
        for end in ["", BESIDE[0], BESIDE[1]] {
            let _ = std::fs::remove_file(with(kept, end));
        }
        Why::NoBackup
    })
}

/// A new database made from `copy` beside the damaged one, then in its place.
fn replace(tool: Tool, path: &Path, copy: &Connection, world: &World) -> Result<(), Why> {
    let new = with(path, ".n4n0-new"); // i18n: not shown (a file name)
    let clean = || {
        for end in ["", BESIDE[0], BESIDE[1]] {
            let _ = std::fs::remove_file(with(&new, end));
        }
    };
    clean();
    let done = (|| {
        let mut db = Connection::open(&new).map_err(|e| super::failed(&e))?;
        run(copy, &mut db, tool, world)?;
        as_theirs(&db)?;
        drop(db);
        // Whoever may read and write the old one may the new one.
        #[cfg(unix)]
        std::fs::metadata(path).and_then(|m| std::fs::set_permissions(&new, m.permissions())).map_err(|_| Why::Failed)?;
        super::closed(tool, world)?;
        // The old log first: beside the new file it would be read into it. All of it is in the copy just kept.
        for end in BESIDE {
            match std::fs::remove_file(with(path, end)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(Why::Failed),
                _ => {}
            }
        }
        std::fs::rename(&new, path).map_err(|_| Why::Failed)
    })();
    clean();
    done
}
