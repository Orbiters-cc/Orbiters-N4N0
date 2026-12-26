//! The private copy an import is made of. Whatever a person picks, or a tool has on this computer, is copied once, as of one moment, and only the copy
//! is read from then on: what it is, whose, and what comes in. Its content is its name (SHA-256). It stays until its import is finished, so an import
//! that was cut short goes on with the very same data, whatever became of the file.
//!
//! The copies lie in a folder of their own beside the history, with a file in it that says so. Only there, and only what has the name of such a copy,
//! is anything ever cleaned away.

use super::No;
use crate::locks::Locked as _;
use rusqlite::backup::{Backup, StepResult};
use rusqlite::config::DbConfig;
use rusqlite::{Connection, InterruptHandle, OpenFlags};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// How long a file may take to be copied, read and checked, all of it: a hostile one could keep us busy for good.
pub(super) const PATIENCE: Duration = Duration::from_secs(20 * 60);
/// Free space kept beyond the copy (AGENTS.md: never fill a disk).
const KEEP_FREE: u64 = 1 << 30;
const FOLDER: &str = "imports"; // i18n: not shown (a folder name)
const MARK: &str = "orbiters-imports"; // i18n: not shown (a file name)
const DAY: Duration = Duration::from_secs(86_400);

/// Whether a read is to end.
pub(super) struct Watch<'a> {
    stop: &'a AtomicBool,
    /// None: it reads what was read to its end before.
    until: Option<Instant>,
    /// The connections at work.
    open: Mutex<Vec<InterruptHandle>>,
}

impl Watch<'_> {
    /// What SQLite does on `db` ends too when the read is to.
    pub(super) fn over(&self, db: &Connection) {
        self.open.locked().push(db.get_interrupt_handle());
    }

    fn ended(&self) -> Option<No> {
        if self.stop.load(Ordering::Relaxed) {
            Some(No::Stopped)
        } else {
            self.until.is_some_and(|t| Instant::now() > t).then_some(No::TooMuch)
        }
    }

    pub(super) fn goes_on(&self) -> Result<(), No> {
        self.ended().map_or(Ok(()), Err)
    }
}

/// `work`, given up when `stop` says so or after `patience`. SQLite's statements are broken off, whatever they are at; what is made of one that was
/// is not used.
pub(super) fn watched<T>(stop: &AtomicBool, patience: Option<Duration>, work: impl FnOnce(&Watch) -> Result<T, No>) -> Result<T, No> {
    let watch = Watch { stop, until: patience.map(|p| Instant::now() + p), open: Mutex::default() };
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
        match got {
            // An error of our breaking it off is not the file's.
            Err(_) => watch.goes_on().and(got),
            Ok(_) => got,
        }
    })
}

pub(super) fn beside(path: &Path, end: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(end);
    PathBuf::from(p)
}

/// The size and time of the file and what SQLite puts beside it.
fn stamps(path: &Path) -> [Option<(u64, Option<SystemTime>)>; 3] {
    ["", "-wal", "-shm"].map(|end| std::fs::metadata(beside(path, end)).ok().map(|m| (m.len(), m.modified().ok())))
}

/// The bytes free that a copy of the file at `path` needs.
pub(super) fn room_for(path: &Path) -> u64 {
    // Made in two steps when it has a log.
    crate::history_import::size_with_wal(path).saturating_mul(2).saturating_add(KEEP_FREE)
}

/// The copies this program works with now: never cleaned away.
static LIVE: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// A private copy. The file goes with this, unless its import is to go on after the next start ([`Private::stays`]).
#[derive(Debug)]
pub(super) struct Private {
    path: PathBuf,
    stays: AtomicBool,
}

impl Private {
    fn at(path: PathBuf, stays: bool) -> Private {
        LIVE.locked().insert(path.clone());
        Private { path, stays: AtomicBool::new(stays) }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn file_name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    pub(super) fn stays(&self, stays: bool) {
        self.stays.store(stays, Ordering::Relaxed);
    }

    /// The one kept under this name in `folder`: none when it is gone or not what it was.
    pub(super) fn kept(folder: &Path, file: &str, id: &str, watch: &Watch) -> Result<Option<Private>, No> {
        let path = folder.join(file);
        if named(file).is_none_or(|n| n.id != Some(id)) || !path.is_file() {
            return Ok(None);
        }
        let copy = Private::at(path, true);
        let same = digest(copy.path(), watch)? == id;
        copy.stays(same);
        Ok(same.then_some(copy))
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        if !self.stays.load(Ordering::Relaxed) {
            for end in ["", "-journal", "-wal", "-shm"] {
                let _ = std::fs::remove_file(beside(&self.path, end));
            }
        }
        LIVE.locked().remove(&self.path);
    }
}

/// The parts of a copy's name: whose history it is for, its content once that is known, a number of its own.
struct Named<'a> {
    whose: &'a str,
    id: Option<&'a str>,
}

fn named(file: &str) -> Option<Named<'_>> {
    let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let whose = |s: &str| s.len() >= 8 && s.len() <= 64 && hex(s, s.len());
    if let Some(done) = file.strip_suffix(".db") {
        let (w, rest) = done.split_once('-')?;
        let (id, n) = rest.split_once('-')?;
        return (whose(w) && hex(id, 64) && hex(n, 32)).then_some(Named { whose: w, id: Some(id) });
    }
    let begun = ["", "-journal", "-wal", "-shm"].iter().find_map(|end| file.strip_suffix(end)?.strip_suffix(".part"))?;
    let (w, n) = begun.split_once('-')?;
    (whose(w) && hex(n, 32)).then_some(Named { whose: w, id: None })
}

/// The folder of the copies, beside the history at `history`.
pub(super) fn folder(history: &Path) -> PathBuf {
    history.parent().unwrap_or(Path::new("")).join(FOLDER)
}

fn make(folder: &Path) -> std::io::Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    let mut make = std::fs::DirBuilder::new();
    // They hold whom somebody met: nobody else's business.
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(folder)?;
    std::fs::write(folder.join(MARK), "Orbiters - N4N0 keeps the file of an import here until the import is finished.\n") // i18n: not shown (a file's content)
}

/// Takes away the copy of this name, if it is one and nobody works with it.
pub(super) fn remove(folder: &Path, file: &str) {
    let path = folder.join(file);
    if named(file).is_some() && !LIVE.locked().contains(&path) {
        let _ = std::fs::remove_file(path);
    }
}

/// Takes away what an end by force left behind: copies of this account no import goes on with (`keeps`) after a day, another's after a month. Nothing
/// else in the folder, and nothing at all where the folder is not ours.
fn clean(folder: &Path, whose: &str, keeps: &[String]) {
    if !folder.join(MARK).is_file() {
        return;
    }
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let file = entry.file_name().to_string_lossy().into_owned();
        let Some(name) = named(&file) else { continue };
        let age = entry.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()?.elapsed().ok());
        let most = if name.whose == whose { DAY } else { 30 * DAY };
        if age.is_some_and(|a| a > most) && !keeps.contains(&file) && !LIVE.locked().contains(&entry.path()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn io(e: &std::io::Error, need: u64) -> No {
    if e.kind() == std::io::ErrorKind::StorageFull { No::Space(need) } else { No::Unreadable }
}

/// Copies the database at `path` with all that is in its log into `folder`, for the account `whose` (a digest). Gives the copy, its content's SHA-256 and
/// its size.
pub(super) fn copied(path: &Path, folder: &Path, whose: &str, keeps: &[String], watch: &Watch) -> Result<(Private, String, u64), No> {
    // Where the file truly is: its log lies beside that, not beside a link to it.
    let path = &real(path);
    let head = head(path)?;
    if head.len() < 16 || &head[..16] != b"SQLite format 3\0" {
        return Err(No::NotOne);
    }
    make(folder).map_err(|e| io(&e, KEEP_FREE))?;
    // First, so that what is left of an earlier one is not in the way of this one.
    clean(folder, whose, keeps);
    let need = room_for(path);
    if crate::disk::free_space(folder).is_some_and(|free| free < need) {
        return Err(No::Space(need));
    }
    let number = uuid::Uuid::new_v4().simple();
    let part = Private::at(folder.join(format!("{whose}-{number}.part")), false);
    // Bytes 18 and 19: it keeps a log. Then reading it where it is makes files beside it, unless its tool has it open and they are there.
    let logs = head.get(18..20) == Some(&[2, 2]);
    let held = |s: &[Option<(u64, Option<SystemTime>)>; 3]| s[1].is_some() && s[2].is_some();
    let copied = if !logs || held(&stamps(path)) { backed_up(path, part.path(), logs, watch) } else { still(path, part.path(), watch) };
    copied.map_err(|no| if matches!(no, No::Space(_)) { No::Space(need) } else { no })?;
    let id = digest(part.path(), watch)?;
    let bytes = std::fs::metadata(part.path()).map_err(|_| No::Unreadable)?.len();
    let done = folder.join(format!("{whose}-{id}-{number}.db"));
    std::fs::rename(part.path(), &done).map_err(|_| No::Unreadable)?;
    Ok((Private::at(done, false), id, bytes))
}

fn real(path: &Path) -> PathBuf {
    let Ok(real) = std::fs::canonicalize(path) else { return path.into() };
    // Windows' long form of a plain path, which not every reader takes.
    #[cfg(windows)]
    if let Some(plain) = real.to_str().and_then(|p| p.strip_prefix(r"\\?\")).filter(|p| p.as_bytes().get(1) == Some(&b':') && p.len() < 240) {
        return plain.into();
    }
    real
}

fn head(path: &Path) -> Result<Vec<u8>, No> {
    use std::io::Read as _;
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(No::Unreadable);
    }
    let mut head = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(100).read_to_end(&mut head)).map_err(|_| No::Unreadable)?;
    Ok(head)
}

/// SQLite's own backup: as of one moment, whatever its tool writes meanwhile. The file is open for the copying only: it is closed when that is through,
/// fails or is to end.
fn backed_up(from: &Path, to: &Path, logs: bool, watch: &Watch) -> Result<(), No> {
    let src = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    watch.over(&src);
    // Nothing of its log is moved into it when we close it: that is its tool's to do.
    src.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    if logs {
        // One moment for the whole copy: it would begin again whenever its tool writes. As any reader of SQLite's it marks its place beside the log
        // (`-shm`), and its tool goes on writing; only the log is not made shorter until this is closed.
        src.execute_batch("BEGIN")?; // i18n: not shown (SQL)
        src.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get::<_, i64>(0))?; // i18n: not shown (SQL)
    }
    let mut dst = Connection::open(to)?;
    {
        let backup = Backup::new(&src, &mut dst)?;
        let mut waited = 0;
        loop {
            watch.goes_on()?;
            match backup.step(2048)? {
                StepResult::Done => break,
                StepResult::More => waited = 0,
                // Its tool is writing.
                _ if waited < 200 => {
                    waited += 1;
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => return Err(No::Unreadable),
            }
        }
    }
    drop(src);
    one_file(&dst)
}

/// Copies a database that keeps a log and that nobody has open, with its log: again when it changes meanwhile.
fn still(from: &Path, to: &Path, watch: &Watch) -> Result<(), No> {
    for turn in 0..4 {
        if turn > 0 {
            std::thread::sleep(Duration::from_millis(150));
        }
        let was = stamps(from);
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(beside(to, end));
        }
        let all = copy_part(from, to, watch)? && (was[1].is_none() || copy_part(&beside(from, "-wal"), &beside(to, "-wal"), watch)?);
        if all && stamps(from) == was {
            let db = Connection::open(to)?;
            watch.over(&db);
            db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
            db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
            return one_file(&db);
        }
    }
    Err(No::Unreadable)
}

/// All of it in one file, the log's rows too, and no log from now on.
fn one_file(db: &Connection) -> Result<(), No> {
    let mode: String = db.query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))?; // i18n: not shown (SQL)
    if mode == "delete" { Ok(()) } else { Err(No::Unreadable) }
}

/// Copies a file; whether it could be read to its end.
fn copy_part(from: &Path, to: &Path, watch: &Watch) -> Result<bool, No> {
    use std::io::Write as _;
    let mut to = std::fs::File::create(to).map_err(|e| io(&e, 0))?;
    each_part(from, watch, |part| to.write_all(part).map_err(|e| io(&e, 0)))
}

fn each_part(from: &Path, watch: &Watch, mut take: impl FnMut(&[u8]) -> Result<(), No>) -> Result<bool, No> {
    use std::io::Read as _;
    let Ok(mut from) = std::fs::File::open(from) else { return Ok(false) };
    let mut part = vec![0; 1 << 20];
    loop {
        watch.goes_on()?;
        match from.read(&mut part) {
            Ok(0) => return Ok(true),
            Ok(n) => take(&part[..n])?,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Ok(false),
        }
    }
}

fn digest(path: &Path, watch: &Watch) -> Result<String, No> {
    let mut sha = Sha256::new();
    let whole = each_part(path, watch, |part| {
        sha.update(part);
        Ok(())
    })?;
    if !whole {
        return Err(No::Unreadable);
    }
    Ok(sha.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
