//! The changes made to an account's log since its file was written whole, one line each, in a file beside it
//! (`<hash>.journal`): a line costs its own size, where the whole file was written again for each (21 MB a minute for an
//! invite every five seconds in a 1.8 MB log, 411 MB with 40 MB).
//!
//! - The file starts with an id, the journal with the same one: a journal is read only with the file it continues. One left
//!   by a crash between the new file and its removal, or beside a file an older build wrote since, is not that file's.
//! - Each line has a checksum. One cut short or damaged is left out, and the next write is a whole one.
//! - The journal is put into the file (a whole write) once it is long ([`room`]), and each time the two files are not exactly
//!   as this program left them: what is held in memory is the truth, as it was when every write was whole.
//! - An older build reads the file alone: a log a little older.

use super::{Entry, Kept, Log, SeenVideo, Visit};
use serde::{Deserialize, Serialize};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

/// A change, as [`Log`]'s own methods made it: made again in the same order on the same log, it gives the same log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Change {
    Entry(String, Entry),
    Visit(String, Visit),
    Visits(String, Vec<Visit>),
    Video(String, SeenVideo),
    Name(String, String),
    /// Requests that wait for an answer no longer.
    Settled(Vec<String>),
    Muted(String, bool),
    Read(String, i64),
    /// People dropped past the limit. Said, not worked out again: reading a journal stays quick with thousands of people.
    Gone(Vec<String>),
}

impl Kept {
    fn apply(&mut self, change: Change) {
        match change {
            Change::Entry(person, entry) => _ = self.add(&person, &entry),
            Change::Visit(person, visit) => _ = self.merge_visit(&person, &visit),
            Change::Visits(person, visits) => _ = self.merge_visits(&person, visits),
            Change::Video(person, video) => _ = self.watched(&person, &video),
            Change::Name(person, name) => _ = self.names.insert(person, name),
            Change::Settled(people) => people.iter().for_each(|p| _ = self.requested.remove(p)),
            Change::Muted(person, on) => _ = self.mute(&person, on),
            Change::Read(person, at) => _ = self.read.insert(person, at),
            Change::Gone(people) => self.forget(&people),
        }
    }
}

/// The two files as this program left them.
#[derive(Clone, Debug)]
pub(super) struct Base {
    id: String,
    /// The file's size and time.
    main: Option<(u64, SystemTime)>,
    /// The journal's length (0: none yet).
    journal: u64,
}

/// What the files do not hold yet of a [`Log`].
#[derive(Clone, Debug, Default)]
pub(super) struct Unwritten {
    files: Files,
    changes: Vec<Change>,
}

#[derive(Clone, Debug, Default)]
enum Files {
    /// Not known to hold this log: the next write is a whole one.
    #[default]
    Unknown,
    Known(Base),
    /// Being written (by the [`Writing`] of this number): what changes meanwhile is noted for the next one.
    Writing(u64),
}

/// Changes kept waiting for a write at most; past them the whole log is written.
const CHANGES_MOST: usize = 20_000;

impl Unwritten {
    pub(super) fn of(base: Option<Base>) -> Self {
        Self { files: base.map_or(Files::Unknown, Files::Known), changes: Vec::new() }
    }

    pub(super) fn note(&mut self, change: Change) {
        if matches!(self.files, Files::Unknown) {
            return;
        }
        if self.changes.len() >= CHANGES_MOST {
            *self = Self::default();
            return;
        }
        self.changes.push(change);
    }
}

/// How long the journal of a file of `main` bytes may get. A quarter of the file: a line then costs at most about five times
/// its size, the whole writes counted in; 4 MB at most, so that reading it stays quick.
fn room(main: u64) -> u64 {
    (main / 4).clamp(64 << 10, 4 << 20)
}

pub(super) fn file_of(path: &Path) -> PathBuf {
    path.with_extension("journal")
}

/// One write of a log, taken from it while it is held ([`Log::writing`]) and done with it let go ([`Writing::write`]). One at a
/// time for a file; [`Log::written`] is told how it went.
pub struct Writing {
    number: u64,
    base: Option<Base>,
    changes: Vec<Change>,
    lines: Vec<u8>,
    /// The log itself, when the whole of it is to be written.
    whole: Option<Kept>,
}

/// How a [`Writing`] went.
pub struct Written {
    number: u64,
    base: Option<Base>,
    /// What is still in no file.
    changes: Vec<Change>,
}

impl Log {
    /// Takes what the files at `path` do not hold yet. The log is copied only when it is to be written whole.
    pub fn writing(&mut self, path: &Path) -> Writing {
        static NUMBERS: AtomicU64 = AtomicU64::new(1);
        let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
        let changes = std::mem::take(&mut self.unwritten.changes);
        let mut lines = Vec::new();
        let base = match std::mem::replace(&mut self.unwritten.files, Files::Writing(number)) {
            Files::Known(base) if base.is_as_left(path) && changes.iter().all(|c| line(c, &mut lines).is_ok()) => Some(base),
            _ => None,
        };
        let append = base.as_ref().is_some_and(|b| b.journal + lines.len() as u64 <= room(b.main.map_or(0, |(len, _)| len)));
        Writing { number, base, changes, lines, whole: (!append).then(|| self.kept.clone()) }
    }

    /// Takes back how a write went: what is in no file yet is written with the next one. Nothing when the log was read again
    /// meanwhile (another account's was held): it goes by the files it was read from.
    pub fn written(&mut self, written: Written) {
        if !matches!(self.unwritten.files, Files::Writing(n) if n == written.number) {
            return;
        }
        let since = std::mem::take(&mut self.unwritten.changes);
        self.unwritten = Unwritten::of(written.base);
        written.changes.into_iter().chain(since).for_each(|c| self.unwritten.note(c));
    }
}

impl Writing {
    pub fn write(self, path: &Path) -> (std::io::Result<()>, Written) {
        let Self { number, mut base, changes, lines, whole } = self;
        let result = match whole.map(|kept| write_whole(path, &kept)) {
            Some(Ok(new)) => {
                base = Some(new);
                Ok(())
            }
            // No room for another whole file: the lines may still fit where they were going.
            Some(Err(e)) => base.as_mut().map_or(Err(e), |b| b.append(path, &lines)),
            None => base.as_mut().map_or(Ok(()), |b| b.append(path, &lines)),
        };
        let changes = if result.is_ok() { Vec::new() } else { changes };
        (result, Written { number, base, changes })
    }
}

pub(super) fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let m = path.metadata().ok()?;
    Some((m.len(), m.modified().ok()?))
}

impl Base {
    fn is_as_left(&self, path: &Path) -> bool {
        self.main.is_some() && self.main == stamp(path) && (self.journal == 0 || file_of(path).metadata().is_ok_and(|m| m.len() == self.journal))
    }

    fn append(&mut self, path: &Path, lines: &[u8]) -> std::io::Result<()> {
        if lines.is_empty() {
            return Ok(());
        }
        // Not yet begun: whatever another file's journal left there goes.
        let new = self.journal == 0;
        let mut bytes = if new { head(&self.id).into_bytes() } else { Vec::new() };
        bytes.extend_from_slice(lines);
        let mut file = std::fs::OpenOptions::new().write(true).create(new).truncate(new).open(file_of(path))?;
        file.seek(SeekFrom::Start(self.journal))?;
        if let Err(e) = file.write_all(&bytes) {
            // A full disk took a part of it: taken away again (if not, the journal is not as left, and a whole write follows).
            let _ = file.set_len(self.journal);
            return Err(e);
        }
        self.journal += bytes.len() as u64;
        Ok(())
    }
}

/// How a file with a journal starts. An older build passes over the field, and leaves it out when it writes.
const MARK: &[u8] = b"{\"journal\":\"";

fn head(id: &str) -> String {
    format!("orbiters-social-1 {id}\n") // i18n: not shown (a file's first line)
}

/// The id a file's journal must have.
fn id_of(main: &[u8]) -> Option<&str> {
    let rest = main.strip_prefix(MARK)?;
    std::str::from_utf8(&rest[..rest.iter().position(|b| *b == b'"')?]).ok()
}

/// Writes the log whole or not at all (a temporary file put in its place), with a new id: what the journal held is in it.
pub(super) fn write_whole(path: &Path, kept: &Kept) -> std::io::Result<Base> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let mut bytes = [MARK, id.as_bytes(), b"\""].concat();
    let brace = bytes.len();
    serde_json::to_writer(&mut bytes, kept).map_err(std::io::Error::other)?;
    bytes[brace] = b',';
    let tmp = path.with_extension("json.tmp");
    let put = || {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&bytes)?;
        // On the disk before it takes the old one's place: a power cut then finds one of the two, never an empty file.
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    };
    if let Err(e) = put() {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    #[cfg(unix)]
    if let Some(dir) = path.parent().and_then(|d| std::fs::File::open(d).ok()) {
        let _ = dir.sync_all();
    }
    let _ = std::fs::remove_file(file_of(path));
    Ok(Base { id, main: stamp(path), journal: 0 })
}

fn sum(json: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(json)[..4].iter().map(|b| format!("{b:02x}")).collect()
}

fn line(change: &Change, out: &mut Vec<u8>) -> serde_json::Result<()> {
    let json = serde_json::to_vec(change)?;
    out.extend_from_slice(sum(&json).as_bytes());
    out.push(b' ');
    out.extend_from_slice(&json);
    out.push(b'\n');
    Ok(())
}

/// A line's change: `None` when it is cut short or damaged, an error when it is whole and this build does not know it.
fn change_of(line: &[u8]) -> Option<serde_json::Result<Change>> {
    let (said, json) = line.strip_suffix(b"\n")?.split_at_checked(9)?;
    (said[8] == b' ' && said[..8] == *sum(json).as_bytes()).then(|| serde_json::from_slice(json))
}

/// Reads the file at `path` (its bytes `main`, its stamp taken before they were read) with its journal into `kept`. What is
/// returned goes on from there; `None`: the next write is a whole one.
pub(super) fn replay(path: &Path, before: Option<(u64, SystemTime)>, main: &[u8], kept: &mut Kept) -> Option<Base> {
    let id = id_of(main)?.to_string();
    let journal = file_of(path);
    let bytes = match std::fs::read(&journal) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            crate::log_warn!("social: {path} could not be read ({e})", path = journal.display(), e = e); // i18n: not shown (the log)
            return None;
        }
    };
    let Some(lines) = bytes.strip_prefix(head(&id).as_bytes()) else { return Some(Base { id, main: before, journal: 0 }) };
    let (mut sound, mut unknown) = (true, false);
    for line in lines.split_inclusive(|b| *b == b'\n') {
        match change_of(line) {
            Some(Ok(change)) => kept.apply(change),
            Some(Err(_)) => unknown = true,
            None => sound = false,
        }
    }
    if unknown {
        // A newer build's kind of change: the next write leaves it out, so the journal is set aside first, as such a file is.
        let _ = std::fs::copy(&journal, path.with_extension(format!("unreadable-{id}.journal"))); // i18n: not shown (a file name)
    }
    (sound && !unknown).then_some(Base { id, main: before, journal: bytes.len() as u64 })
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
