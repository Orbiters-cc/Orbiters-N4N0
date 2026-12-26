//! The changes made to an account's log since its file was written whole, one line each, in a file beside it
//! (`<hash>.journal`): a line costs its own size, where the whole file was written again for each (21 MB a minute for an
//! invite every five seconds in a 1.8 MB log, 411 MB with 40 MB).
//!
//! - The file starts with an id, the journal with the same one: a journal is read only with the file it continues, never one
//!   left beside a file an older build wrote since.
//! - Each line has a checksum. One cut short or damaged is left out.
//! - Once the journal is long ([`room`]) it is put into the file ([`Fold`]), on a thread of its own: what came in shows, and
//!   sounds, on the thread that writes it, and never waits for the disk to take the whole file. The new file names the journal
//!   it has taken in and how much of it, so that its one rename is the whole step: a crash before it or after finds everything.
//! - When the two files are not as this program left them, the log held in memory is the truth, written whole at once.
//! - Lines are not flushed to the disk one by one, as the whole file never was: a crash of the app loses none, a power cut
//!   those of the last seconds. A whole file is flushed before it takes the old one's place.
//! - An older build reads the file alone: a log a little older.

use super::{Entry, Kept, Log, SeenVideo, Visit};
use crate::locks::*;
use serde::{Deserialize, Serialize};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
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
    /// What was kept twice was merged, when the log was read.
    Tidied,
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
            Change::Tidied => _ = self.tidy(),
        }
    }
}

type Stamp = Option<(u64, SystemTime)>;

/// The two files as this program left them.
#[derive(Debug)]
pub(super) struct Base {
    /// The journal's id.
    id: String,
    /// The file's size and time.
    main: Stamp,
    /// The journal's length on the disk.
    journal: u64,
    /// Where its next line goes: after its last good one. 0: it is begun anew.
    end: u64,
    /// The length at which it is put into the file.
    fold_at: u64,
}

/// What the files do not hold yet of a [`Log`].
#[derive(Debug, Default)]
pub(super) struct Unwritten {
    files: Files,
    changes: Vec<Change>,
    /// The journal being put into the file, and the new file once it is there.
    folding: Option<Arc<Mutex<Option<Made>>>>,
}

/// A copy of a log is of what it holds: only the log itself goes on with its files.
impl Clone for Unwritten {
    fn clone(&self) -> Self {
        Self::default()
    }
}

#[derive(Debug, Default)]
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
        Self { files: base.map_or(Files::Unknown, Files::Known), ..Default::default() }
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

    /// The new file, when it is made.
    fn made(&mut self) -> Option<Made> {
        let slot = self.folding.take()?;
        // Asked before the look: one that ended just after has left its file there.
        let ended = Arc::strong_count(&slot) == 1;
        let made = slot.locked().take();
        if made.is_none() && !ended {
            self.folding = Some(slot);
        } else if let (None, Files::Known(base)) = (&made, &mut self.files) {
            // It could not be made (a full disk): tried again when as much has come once more.
            base.fold_at = base.end + base.room();
        }
        made
    }
}

/// How long the journal of a file of `main` bytes may get. A quarter of the file: a line then costs at most about five times
/// its size, the whole files counted in; 4 MB at most, so that reading it stays quick.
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
    /// The files to go on with, or the log itself when they are not known to hold the rest.
    to: Result<Base, Kept>,
    changes: Vec<Change>,
    lines: Vec<u8>,
    made: Option<Made>,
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
        let made = self.unwritten.made();
        let changes = std::mem::take(&mut self.unwritten.changes);
        let mut lines = Vec::new();
        let to = match std::mem::replace(&mut self.unwritten.files, Files::Writing(number)) {
            Files::Known(base) if base.is_as_left(path) && changes.iter().all(|c| line(c, &mut lines).is_ok()) => Ok(base),
            _ => Err(self.kept.clone()),
        };
        Writing { number, to, changes, lines, made }
    }

    /// Takes back how a write went: what is in no file yet is written with the next one. Nothing when the log was read again
    /// meanwhile (another account's was held): it goes by the files it was read from.
    pub fn written(&mut self, written: Written) {
        if !matches!(self.unwritten.files, Files::Writing(n) if n == written.number) {
            return;
        }
        let since = std::mem::take(&mut self.unwritten.changes);
        self.unwritten.files = written.base.map_or(Files::Unknown, Files::Known);
        written.changes.into_iter().chain(since).for_each(|c| self.unwritten.note(c));
    }

    /// The journal is long: what puts it into the file, to be run away from anything that waits.
    pub fn fold_due(&mut self, path: &Path) -> Option<Fold> {
        let Unwritten { files: Files::Known(base), folding: folding @ None, .. } = &mut self.unwritten else { return None };
        if base.end == 0 || base.end < base.fold_at {
            return None;
        }
        let slot = folding.insert(Default::default()).clone();
        Some(Fold { path: path.to_path_buf(), main: base.main, id: base.id.clone(), end: base.end, slot })
    }
}

impl Writing {
    pub fn write(self, path: &Path) -> (std::io::Result<()>, Written) {
        let Self { number, to, changes, lines, made } = self;
        let (result, base) = match to {
            Ok(mut base) => {
                if let Some(made) = made {
                    base.take(path, made);
                }
                (base.append(path, &lines), Some(base))
            }
            Err(kept) => match write_whole(path, &kept) {
                Ok(base) => (Ok(()), Some(base)),
                Err(e) => (Err(e), None),
            },
        };
        let changes = if result.is_ok() { Vec::new() } else { changes };
        (result, Written { number, base, changes })
    }
}

/// A journal to be put into its file: the two are read, and written as one new file beside them. The next [`Writing`] puts
/// it in the file's place; until then, and if there is none, the two are as good as ever.
pub struct Fold {
    path: PathBuf,
    main: Stamp,
    id: String,
    end: u64,
    slot: Arc<Mutex<Option<Made>>>,
}

/// The new file, not in its place yet; taken away when it never gets there.
#[derive(Debug)]
struct Made {
    file: PathBuf,
    id: String,
    /// What it was made of: this file, with the journal of this id up to here.
    main: Stamp,
    of: String,
    end: u64,
}

impl Drop for Made {
    fn drop(&mut self) {
        // Nothing there when it took the file's place.
        let _ = std::fs::remove_file(&self.file);
    }
}

impl Fold {
    pub fn run(self) {
        match self.make() {
            Ok(made) => *self.slot.locked() = Some(made),
            Err(e) => crate::log_warn!("social: the journal of {path} could not be put into it ({e})", path = self.path.display(), e = e), // i18n: not shown (the log)
        }
    }

    fn make(&self) -> std::io::Result<Made> {
        let lost = || std::io::Error::from(std::io::ErrorKind::InvalidData);
        // From the files, not from the log in memory: nobody waits for a copy of it.
        let main = std::fs::read(&self.path)?;
        let mut kept: Kept = serde_json::from_slice(&main).map_err(std::io::Error::other)?;
        let mut journal = std::fs::read(file_of(&self.path))?;
        journal.truncate(self.end as usize);
        let (id, start) = Ids::of(&main).start(&journal).ok_or_else(lost)?;
        if id != self.id || journal.len() as u64 != self.end {
            return Err(lost());
        }
        drop(main);
        apply_lines(&journal[start..], &mut kept);
        self.clear_leftovers();
        let id = new_id();
        let made = Made { file: self.path.with_extension(format!("{id}.tmp")), id, main: self.main, of: self.id.clone(), end: self.end };
        write_file(&made.file, &format!("{} {} {}", made.id, made.of, made.end), &kept)?;
        Ok(made)
    }

    /// New files that a crash left here. An hour old: never one being made.
    fn clear_leftovers(&self) {
        let (Some(dir), Some(name)) = (self.path.parent(), self.path.file_stem().and_then(|n| n.to_str())) else { return };
        for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let ours = file.file_name().to_str().is_some_and(|f| f.strip_prefix(name).is_some_and(|f| f.starts_with('.')) && f.ends_with(".tmp"));
            let age = file.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if ours && age.is_some_and(|a| a.as_secs() > 3600) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

pub(super) fn stamp(path: &Path) -> Stamp {
    let m = path.metadata().ok()?;
    Some((m.len(), m.modified().ok()?))
}

impl Base {
    fn room(&self) -> u64 {
        room(self.main.map_or(0, |(len, _)| len))
    }

    fn is_as_left(&self, path: &Path) -> bool {
        self.main.is_some() && self.main == stamp(path) && (self.end == 0 || file_of(path).metadata().is_ok_and(|m| m.len() == self.journal))
    }

    /// Puts the new file in the file's place. Lines written since it was begun stay in the journal: the file says from where
    /// it goes on. Without any, the journal is begun anew.
    fn take(&mut self, path: &Path, made: Made) {
        if made.main != self.main || made.of != self.id || made.end > self.end {
            return;
        }
        if std::fs::rename(&made.file, path).is_ok() {
            self.main = stamp(path);
            if made.end == self.end {
                (self.id, self.end) = (made.id.clone(), 0);
            }
        }
        self.fold_at = self.end + self.room();
    }

    fn append(&mut self, path: &Path, lines: &[u8]) -> std::io::Result<()> {
        if lines.is_empty() {
            return Ok(());
        }
        // Begun anew: whatever is in it goes, another file's or taken in already.
        let new = self.end == 0;
        let mut bytes = if new { head(&self.id).into_bytes() } else { Vec::new() };
        bytes.extend_from_slice(lines);
        let mut file = std::fs::OpenOptions::new().write(true).create(new).truncate(new).open(file_of(path))?;
        if !new && self.journal > self.end {
            // A line a power cut left torn.
            file.set_len(self.end)?;
            self.journal = self.end;
        }
        file.seek(SeekFrom::Start(self.end))?;
        if let Err(e) = file.write_all(&bytes) {
            // A full disk took a part of it: taken away again (if not, the journal is not as left, and a whole write follows).
            let _ = file.set_len(self.end);
            return Err(e);
        }
        self.end += bytes.len() as u64;
        self.journal = self.end;
        Ok(())
    }
}

/// How a file with a journal starts. An older build passes over the field, and leaves it out when it writes.
const MARK: &[u8] = b"{\"journal\":\"";

fn head(id: &str) -> String {
    format!("orbiters-social-1 {id}\n") // i18n: not shown (a file's first line)
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// The journals a file goes on with.
struct Ids {
    /// Its own.
    id: String,
    /// The one it has taken in, and up to where: what is after that is newer than the file.
    taken: Option<(String, u64)>,
    /// Written by an older build, without an id: what it holds stands for one.
    older: bool,
}

impl Ids {
    fn of(main: &[u8]) -> Self {
        use sha2::{Digest, Sha256};
        let said = main.strip_prefix(MARK).and_then(|m| std::str::from_utf8(&m[..m.iter().position(|b| *b == b'"')?]).ok());
        let Some(said) = said else {
            return Self { id: Sha256::digest(main)[..16].iter().map(|b| format!("{b:02x}")).collect(), taken: None, older: true };
        };
        let mut words = said.split(' ');
        let id = words.next().unwrap_or_default().to_string();
        let taken = words.next().zip(words.next()).and_then(|(of, end)| Some((of.to_string(), end.parse().ok()?)));
        Self { id, taken, older: false }
    }

    /// Where in `journal` the lines newer than the file begin, and the journal's id: `None` when it is another file's.
    fn start(&self, journal: &[u8]) -> Option<(String, usize)> {
        let own = head(&self.id);
        if journal.starts_with(own.as_bytes()) {
            return Some((self.id.clone(), own.len()));
        }
        let (of, end) = self.taken.as_ref()?;
        (journal.starts_with(head(of).as_bytes()) && journal.len() as u64 > *end).then(|| (of.clone(), *end as usize))
    }
}

/// Writes `kept` to a new file at `to`, on the disk before this returns: a power cut after the file took another's place
/// never finds it empty.
fn write_file(to: &Path, ids: &str, kept: &Kept) -> std::io::Result<()> {
    let mut bytes = [MARK, ids.as_bytes(), b"\""].concat();
    let brace = bytes.len();
    serde_json::to_writer(&mut bytes, kept).map_err(std::io::Error::other)?;
    bytes[brace] = b',';
    let mut file = std::fs::File::create(to)?;
    file.write_all(&bytes)?;
    file.sync_all()
}

/// Writes the log whole or not at all (a temporary file put in its place): what the journal held is in it.
pub(super) fn write_whole(path: &Path, kept: &Kept) -> std::io::Result<Base> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let (id, tmp) = (new_id(), path.with_extension("json.tmp"));
    if let Err(e) = write_file(&tmp, &id, kept).and_then(|()| std::fs::rename(&tmp, path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    let _ = std::fs::remove_file(file_of(path));
    let mut base = Base { id, main: stamp(path), journal: 0, end: 0, fold_at: 0 };
    base.fold_at = base.room();
    Ok(base)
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

#[derive(Default)]
struct Lines {
    /// Where the last whole line ends.
    end: usize,
    /// A damaged line has whole ones after it.
    damaged: bool,
    /// A newer build's kind of change is among them.
    unknown: bool,
}

/// Makes the changes of `lines`, those that can be read. The same bytes always give the same.
fn apply_lines(lines: &[u8], kept: &mut Kept) -> Lines {
    let (mut out, mut at, mut bad) = (Lines::default(), 0, false);
    for line in lines.split_inclusive(|b| *b == b'\n') {
        at += line.len();
        match change_of(line) {
            None => bad = true,
            Some(change) => {
                (out.end, out.damaged) = (at, bad);
                match change {
                    Ok(change) => kept.apply(change),
                    Err(_) => out.unknown = true,
                }
            }
        }
    }
    out
}

/// Reads the journal of the file at `path` (its bytes `main`, its stamp taken before they were read) into `kept`. What is
/// returned goes on from there; `None`: the next write is a whole one.
pub(super) fn replay(path: &Path, before: Stamp, main: &[u8], kept: &mut Kept) -> Option<Base> {
    let journal = file_of(path);
    let bytes = match std::fs::read(&journal) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            crate::log_warn!("social: {path} could not be read ({e})", path = journal.display(), e = e); // i18n: not shown (the log)
            return None;
        }
    };
    let ids = Ids::of(main);
    let mut base = Base { id: ids.id.clone(), main: before, journal: bytes.len() as u64, end: 0, fold_at: 0 };
    let mut soon = ids.older;
    if let Some((id, start)) = ids.start(&bytes) {
        let lines = apply_lines(&bytes[start..], kept);
        (base.id, base.end) = (id, (start + lines.end) as u64);
        soon |= lines.damaged || lines.unknown;
        if lines.unknown {
            // Not in the file the journal is put into next: set aside first, as a file this build cannot read is.
            let _ = std::fs::copy(&journal, path.with_extension(format!("unreadable-{}.journal", ids.id))); // i18n: not shown (a file name)
        }
    }
    if !soon {
        base.fold_at = base.room();
    }
    Some(base)
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
