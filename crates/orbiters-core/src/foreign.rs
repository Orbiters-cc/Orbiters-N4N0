//! Databases of the smaller VRChat tools, that are only imported (batch 1236, owner: "go and look for other equivalent that seem to have at least
//! a little user base and support them as well"): VRCM, VRCAA, VRChatActivityTools, VRCTimeline, VRChat Albums and VRC PhotoN. What each writes
//! and where it was read in its source: docs/other-tools-databases.md.
//!
//! **An import is one thing that does not change:** a private copy of the file ([`copy`]), known by its content. [`take`] makes it and looks through it;
//! which tool's it is, whose, what it would bring and whether there is something to ask the person all come from the copy, and so does the import
//! ([`import`]). When the app quits meanwhile, [`resume`] goes on with that copy, or says that it is gone. Another file, or the same one a day
//! later, is another import from its beginning.
//!
//! **These files come from phones and from other people.** One is known by its tables, never by its name. Its copy is opened read only ([`file`]), with
//! its views and triggers off, read through once before anything of it is used, and nothing in it is run. An id, a place, an address or a time that is
//! not one is left out with its row. Every loop asks whether there is time and room for more ([`tools`]).
//!
//! **Whose it is.** VRCM writes the account. VRCTimeline, VRChat Albums and VRC PhotoN write who was in each visit, the person included, but not
//! which of them kept the file: of a visit the account has the time it was there itself, and of the others and of the videos what lies in that time.
//! A visit where people are known by id and the account is not among them is another account's. What does not say whose it is (a visit with names
//! only, a video of no visit, all of VRCAA and VRChatActivityTools) stays out and is counted, unless nothing in the file says it, nothing speaks against
//! it, and the person says that it is theirs.
//!
//! **Times** are what the file says, to the second. A leaving it does not have is not made up. VRCAA, VRChatActivityTools and VRCTimeline write the
//! clock on the wall: they are placed with the zone of this computer, by the rules it had on that day ([`file::Wall`]). Who was in another zone then has
//! these times shifted by the difference: the file says nothing about it.
//!
//! **What is there already:** [`keep`]. **Copies of two computers:** [`choice`].

mod copy;
mod file;
mod keep;
mod tools;

pub(crate) mod choice;

use crate::history_import::{self as hi, Failed, Imported, Preview};
use crate::history_store::{self as hs, Source};
use crate::vrchat_accounts as va;
use copy::{watched, Private, Watch};
use rusqlite::{params, Connection, ErrorCode, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use tools::{Piece, Tally};

/// Why nothing of a file is imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum No {
    /// Not a database.
    NotOne,
    Damaged,
    /// A database of something else.
    Unknown,
    /// Of a tool that keeps people and worlds by name only: nothing in it can be told apart.
    NamesOnly,
    /// Of a tool whose database is read where it is.
    Theirs(Source),
    /// Another VRChat account's.
    OtherAccount,
    /// Nothing in it says whose it is.
    Unsaid(Source),
    /// More than is read from one file, or it takes too long.
    TooMuch,
    /// An import that was cut short, and its copy is not there any more.
    Gone,
    /// Known, and nothing in it.
    Nothing,
    /// The bytes free it needs.
    Space(u64),
    /// It could not be opened, or changed meanwhile.
    Unreadable,
    /// The app quits.
    Stopped,
}

impl No {
    /// The log's word for it.
    pub fn word(self) -> &'static str {
        match self {
            No::NotOne => "not a database",                // i18n: not shown (the log)
            No::Damaged => "damaged",                      // i18n: not shown (the log)
            No::Unknown => "not a known tool's",           // i18n: not shown (the log)
            No::NamesOnly => "names without ids",          // i18n: not shown (the log)
            No::Theirs(_) => "read where it is",           // i18n: not shown (the log)
            No::OtherAccount => "another account's",       // i18n: not shown (the log)
            No::Unsaid(_) => "does not say whose",         // i18n: not shown (the log)
            No::TooMuch => "too much in it",               // i18n: not shown (the log)
            No::Gone => "its copy is gone",                // i18n: not shown (the log)
            No::Nothing => "nothing in it",                // i18n: not shown (the log)
            No::Space(_) => "not enough free space",       // i18n: not shown (the log)
            No::Unreadable => "could not be read",         // i18n: not shown (the log)
            No::Stopped => "stopped",                      // i18n: not shown (the log)
        }
    }
}

impl From<rusqlite::Error> for No {
    fn from(e: rusqlite::Error) -> No {
        match e.sqlite_error_code() {
            Some(ErrorCode::NotADatabase) => No::NotOne,
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::TooBig) => No::Damaged,
            Some(ErrorCode::DiskFull) => No::Space(1 << 30),
            _ => No::Unreadable,
        }
    }
}

impl From<No> for Failed {
    fn from(no: No) -> Failed {
        match no {
            No::Stopped => Failed::Stopped,
            No::Space(needed) => Failed::NoRoom(needed),
            no => Failed::Refused(no),
        }
    }
}

/// Where these tools keep their databases, of those that have a place of their own: the files that are there. (VRChatActivityTools is run from
/// any folder, VRCAA's is on a phone.)
pub fn found() -> Vec<(Source, PathBuf)> {
    let (config, local) = match crate::paths::others_folders_in_roots() {
        Some(r) => (Some(r.config.clone()), Some(r.local_data.clone())),
        None => (orbiters_home::config_dir(), orbiters_home::data_local_dir()),
    };
    found_in(config.as_deref(), local.as_deref())
}

fn found_in(config: Option<&Path>, local: Option<&Path>) -> Vec<(Source, PathBuf)> {
    let vrcm = if cfg!(any(windows, target_os = "macos")) { "VRCM" } else { "vrcm" }; // i18n: not shown (a folder name)
    let places: [(Source, Option<&Path>, &str, &str); 5] = [
        (Source::Vrcm, config, vrcm, "vrcm.db"),                                 // i18n: not shown (a file name)
        (Source::Timeline, config, "VRCTimeline", "vrchat_activity.db"),         // i18n: not shown (a file name)
        (Source::Albums, config, "vrchat-albums", "db.sqlite"),                  // i18n: not shown (a file name)
        (Source::Albums, config, "VRChatAlbums", "db.sqlite"),                   // i18n: not shown (a file name)
        (Source::PhotoN, local, "vrc-photon", "library.db"),                     // i18n: not shown (a file name)
    ];
    let mut out: Vec<(Source, PathBuf)> = Vec::new();
    for (source, root, folder, file) in places {
        let Some(path) = root.map(|r| r.join(folder).join(file)).filter(|p| p.is_file()) else { continue };
        if out.iter().all(|(s, _)| *s != source) {
            out.push((source, path));
        }
    }
    out
}

/// A file taken to be imported: its private copy and what was seen in it. The copy goes with this, unless an import of it was cut short.
#[derive(Debug)]
pub struct Held {
    pub tool: Source,
    /// Its content (SHA-256): what this import is, whatever its file was called and wherever it lay.
    pub id: String,
    /// What it brings; when [`Held::ask`], what a yes would bring.
    pub look: Preview,
    /// Nothing in it says whose it is, and nothing speaks against it: the person is asked.
    pub ask: bool,
    copy: Private,
}

/// What there is of one kind: what the file says is the account's, or what it does not say.
#[derive(Default)]
struct Part {
    first: Option<i64>,
    last: Option<i64>,
    people: HashSet<String>,
    visits: u64,
    rows: u64,
}

impl Part {
    fn at(&mut self, at: i64) {
        self.first = Some(self.first.map_or(at, |f| f.min(at)));
        self.last = Some(self.last.map_or(at, |l| l.max(at)));
        self.rows += 1;
    }

    fn who(&mut self, who: &str) {
        if !self.people.contains(who) {
            self.people.insert(who.into());
        }
    }

    fn add(&mut self, piece: &Piece) {
        match piece {
            Piece::Visit(v) => {
                self.at(v.at);
                self.visits += 1;
                v.people.iter().for_each(|t| {
                    self.at(t.at);
                    self.who(&t.who);
                });
                v.videos.iter().for_each(|p| self.at(p.at));
            }
            Piece::With(t, _) => {
                self.at(t.at);
                self.who(&t.who);
            }
            Piece::Seen { who, at, .. } => {
                self.at(*at);
                self.who(who);
            }
            Piece::Played(p) => self.at(p.at),
        }
    }

    fn friends(&mut self, p: &crate::presence_history::ExternalAll) {
        for person in &p.people {
            person.first_seen.into_iter().chain(person.online.iter().flat_map(|i| [i.start, i.end])).for_each(|at| self.at(at));
            self.who(&person.user_id);
        }
    }
}

/// Whose an account's copies are, in their names.
fn whose(account: &str) -> String {
    va::friend_hash(account)
}

fn history_of(conn: &Connection) -> PathBuf {
    conn.path().map(PathBuf::from).unwrap_or_default()
}

/// Looks through an open copy: its two parts, and what was counted.
fn looked(db: &file::Db, tool: Source, of: tools::For, watch: &Watch) -> Result<(Part, Part, Tally), No> {
    let (mut said, mut unsaid) = (Part::default(), Part::default());
    let (tally, friends) = tools::read(db, tool, of, watch, &mut |sure, piece| {
        if sure { said.add(&piece) } else { unsaid.add(&piece) }
        Ok(())
    })?;
    if let Some(p) = friends {
        // Only VRCM says whose friends they are.
        if tool == Source::Vrcm { said.friends(&p) } else { unsaid.friends(&p) }
    }
    Ok((said, unsaid, tally))
}

/// Takes the file at `path`, of whichever tool it is (or of `tool` only): copies it and looks through the copy. Nothing is written into the history `conn`.
pub fn take(conn: &Connection, account: &str, path: &Path, tool: Option<Source>, now: i64, stop: &AtomicBool) -> Result<Held, No> {
    take_at(conn, account, path, tool, now, stop, &crate::presence_history::local_offsets(now))
}

fn take_at(conn: &Connection, account: &str, path: &Path, only: Option<Source>, now: i64, stop: &AtomicBool, offset: &dyn Fn(i64) -> i32) -> Result<Held, No> {
    if !va::is_user_id(account) {
        return Err(No::OtherAccount);
    }
    let keeps: Vec<String> = runs(conn).into_iter().map(|(_, r)| r.file).collect();
    watched(stop, Some(copy::PATIENCE), |watch| {
        let bytes = hi::size_with_wal(path);
        let (copy, id, _) = copy::copied(path, &copy::folder(&history_of(conn)), &whose(account), &keeps, watch)?;
        let db = file::Db::open(copy.path(), watch)?;
        let tool = db.source()?;
        if only.is_some_and(|t| t != tool) {
            return Err(No::Unknown);
        }
        let (said, unsaid, tally) = looked(&db, tool, tools::For { account, now, offset }, watch)?;
        // Several accounts' in one file of VRCM: whose the rest is, a yes would not say either.
        let ask = said.rows == 0 && unsaid.rows > 0 && tally.others == 0;
        if said.rows == 0 && !ask {
            return Err(match tally {
                _ if unsaid.rows > 0 && tool == Source::Vrcm => No::Unsaid(tool),
                t if t.others > 0 => No::OtherAccount,
                t if t.nameless > 0 => No::NamesOnly,
                _ => No::Nothing,
            });
        }
        let left = if ask { 0 } else { unsaid.rows };
        let part = if ask { unsaid } else { said };
        let look = Preview {
            first_at: part.first.unwrap_or(0),
            last_at: part.last.unwrap_or(0),
            people: part.people.len() as u64,
            visits: part.visits,
            rows: part.rows,
            bytes,
            nameless: tally.nameless,
            unsaid: left,
            refused: None,
        };
        Ok(Held { tool, id, look, ask, copy })
    })
}

/// What an import that is not finished is: kept in the history's `meta`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Run {
    /// The copy's content and its name in the folder of the copies.
    id: String,
    file: String,
    /// The person said that it is theirs.
    mine: bool,
    /// A file they picked, not the tool's own database.
    picked: bool,
    /// Its copy was gone: said until they pick one again.
    gone: bool,
    /// What was seen in it.
    look: Preview,
}

fn run_key(tool: Source) -> String {
    format!("import_run:{}", tool.key())
}

fn run_of(conn: &Connection, tool: Source) -> Option<Run> {
    hs::meta(conn, &run_key(tool)).and_then(|v| serde_json::from_str(&v).ok())
}

fn runs(conn: &Connection) -> Vec<(Source, Run)> {
    Source::ALL.into_iter().filter(|s| s.import_only()).filter_map(|s| run_of(conn, s).map(|r| (s, r))).collect()
}

fn mark(conn: &Connection, tool: Source, run: Option<&Run>) -> Result<(), Failed> {
    let val = run.map(|r| serde_json::to_string(r).unwrap_or_default()).unwrap_or_default();
    hs::set_meta(conn, &run_key(tool), &val).map_err(|_| Failed::Store)
}

/// The tools an import of which was cut short: [`resume`] goes on with them.
pub fn interrupted(conn: &Connection) -> Vec<Source> {
    runs(conn).into_iter().filter(|(_, r)| !r.gone).map(|(s, _)| s).collect()
}

/// Whether an import of a picked file could not go on because its copy was gone. [`said_gone`] is for when the person picks one again.
pub fn gone(conn: &Connection) -> bool {
    runs(conn).iter().any(|(_, r)| r.gone)
}

pub fn said_gone(conn: &Connection) {
    for (tool, _) in runs(conn).iter().filter(|(_, r)| r.gone) {
        let _ = mark(conn, *tool, None);
    }
}

/// Imports what was taken. `picked`: a file the person chose; `mine`: they said that it is theirs, when it asked. Called again with the same it writes nothing
/// new. Stopped, its copy stays and [`resume`] goes on.
pub fn import(conn: &Connection, account: &str, held: &Held, picked: bool, mine: bool, now: i64, stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Imported, Failed> {
    import_at(conn, account, held, picked, mine, now, stop, &crate::presence_history::local_offsets(now), progress)
}

#[allow(clippy::too_many_arguments)]
fn import_at(conn: &Connection, account: &str, held: &Held, picked: bool, mine: bool, now: i64, stop: &AtomicBool, offset: &dyn Fn(i64) -> i32, progress: &mut dyn FnMut(u64, u64)) -> Result<Imported, Failed> {
    if held.ask && !mine {
        return Err(Failed::Refused(No::Unsaid(held.tool)));
    }
    // One of the same tool that was cut short comes first: it was asked for first, and the last one counts.
    if run_of(conn, held.tool).is_some_and(|r| !r.gone && r.id != held.id) {
        match resume_at(conn, account, held.tool, now, stop, offset, &mut |_, _| {}) {
            // That one can still go on: its copy and what says so stay, and this one waits until it is through.
            Err(e @ (Failed::Stopped | Failed::Store | Failed::NoRoom(_))) => return Err(e),
            // It is in, or its copy is gone or no good and nothing will ever go on with it.
            Ok(_) | Err(Failed::Refused(_) | Failed::Unreadable(_)) => {}
        }
    }
    let before = run_of(conn, held.tool);
    let run = Run { id: held.id.clone(), file: held.copy.file_name(), mine: held.ask, picked, gone: false, look: held.look.clone() };
    held.copy.stays(true);
    if let Err(e) = mark(conn, held.tool, Some(&run)) {
        held.copy.stays(false);
        return Err(e);
    }
    if let Some(old) = before.filter(|b| b.file != run.file) {
        copy::remove(&copy::folder(&history_of(conn)), &old.file);
    }
    go(conn, account, held.tool, &run, &held.copy, now, stop, offset, progress)
}

/// Goes on with an import of `tool` that was cut short, from its own copy. None: there is none, or it was of the tool's own database and its copy is gone, which
/// is still there to be imported.
pub fn resume(conn: &Connection, account: &str, tool: Source, now: i64, stop: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Option<Imported>, Failed> {
    resume_at(conn, account, tool, now, stop, &crate::presence_history::local_offsets(now), progress)
}

fn resume_at(conn: &Connection, account: &str, tool: Source, now: i64, stop: &AtomicBool, offset: &dyn Fn(i64) -> i32, progress: &mut dyn FnMut(u64, u64)) -> Result<Option<Imported>, Failed> {
    let Some(run) = run_of(conn, tool).filter(|r| !r.gone) else { return Ok(None) };
    let kept = watched(stop, None, |watch| Private::kept(&copy::folder(&history_of(conn)), &run.file, &run.id, watch));
    let copy = match kept {
        Ok(Some(copy)) => copy,
        Err(No::Stopped) => return Err(Failed::Stopped),
        _ if run.picked => {
            mark(conn, tool, Some(&Run { gone: true, picked: true, ..Run::default() }))?;
            return Err(Failed::Refused(No::Gone));
        }
        _ => {
            mark(conn, tool, None)?;
            return Ok(None);
        }
    };
    go(conn, account, tool, &run, &copy, now, stop, offset, progress).map(Some)
}

/// Writes all of a copy into the history: from the beginning, also when it goes on, for what is there already is not written again.
#[allow(clippy::too_many_arguments)]
fn go(conn: &Connection, account: &str, tool: Source, run: &Run, copy: &Private, now: i64, stop: &AtomicBool, offset: &dyn Fn(i64) -> i32, progress: &mut dyn FnMut(u64, u64)) -> Result<Imported, Failed> {
    let t0 = std::time::Instant::now();
    let done = written(conn, account, tool, run, copy, now, stop, offset, progress);
    match done {
        // It goes on with this copy at the next start.
        Err(e @ (Failed::Stopped | Failed::Store | Failed::NoRoom(_))) => return Err(e),
        Err(e) => {
            mark(conn, tool, None)?;
            copy.stays(false);
            return Err(e);
        }
        Ok(()) => {}
    }
    let Preview { first_at, last_at, people, visits, rows, bytes, nameless, unsaid, .. } = run.look;
    let imported = Imported { at: now, first_at, last_at, people, visits, rows, bytes, millis: t0.elapsed().as_millis() as u64, nameless, unsaid };
    let end = || -> rusqlite::Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        hs::set_meta(&tx, &format!("imported:{}", tool.key()), &serde_json::to_string(&imported).unwrap_or_default())?;
        hs::set_meta(&tx, &run_key(tool), "")?;
        tx.commit()
    };
    end().map_err(|_| Failed::Store)?;
    copy.stays(false);
    Ok(imported)
}

#[cfg(not(test))]
use crate::disk::free_space as room;
#[cfg(test)]
use tests::room;

#[allow(clippy::too_many_arguments)]
fn written(conn: &Connection, account: &str, tool: Source, run: &Run, copy: &Private, now: i64, stop: &AtomicBool, offset: &dyn Fn(i64) -> i32, progress: &mut dyn FnMut(u64, u64)) -> Result<(), Failed> {
    let needed = hi::needed(std::fs::metadata(copy.path()).map_or(0, |m| m.len()));
    if room(&copy::folder(&history_of(conn))).is_some_and(|free| free < needed) {
        return Err(Failed::NoRoom(needed));
    }
    let mut store = false;
    let got = watched(stop, None, |watch| {
        let db = file::Db::open(copy.path(), watch)?;
        let of = tools::For { account, now, offset };
        let mut brings = keep::Brings::default();
        let mut total = 1;
        tools::read(&db, tool, of, watch, &mut |sure, piece| {
            if sure || run.mine {
                total += 1;
                brings.add(&piece, account);
            }
            Ok(())
        })?;
        // What the history does ends with the read too.
        watch.over(conn);
        let mut keep = keep::Keep::new(conn, watch, tool, account, brings);
        let mut n = 0;
        let mut kept = |r: Result<(), keep::Halt>| {
            r.map_err(|halt| match halt {
                keep::Halt::Ended(no) => no,
                keep::Halt::Due => No::Stopped,
                keep::Halt::Store(e) => {
                    // Broken off by us, it is no fault.
                    if watch.goes_on().is_ok() {
                        crate::log_warn!("history: an import could not be written ({e})", e = e); // i18n: not shown (the log)
                    }
                    store = true;
                    No::Unreadable
                }
            })
        };
        progress(0, total);
        let (_, friends) = tools::read(&db, tool, of, watch, &mut |sure, piece| {
            if sure || run.mine {
                kept(keep.piece(piece))?;
                n += 1;
                if n % 256 == 0 {
                    progress(n, total);
                    watch.goes_on()?;
                }
            }
            Ok(())
        })?;
        // What is not kept yet of an import that is to end is written the next time.
        watch.goes_on()?;
        kept(keep.finish())?;
        if let Some(p) = friends.filter(|_| run.mine || tool == Source::Vrcm) {
            kept(keep.presence(&p))?;
        }
        progress(total, total);
        Ok(())
    });
    got.map_err(|no| if store && no != No::Stopped { Failed::Store } else { no.into() })
}

/// What the history has of a tool that is only imported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameFrom {
    pub visits: u64,
    pub people: u64,
    pub videos: u64,
    /// Anything at all: also what is none of those.
    pub any: bool,
}

/// Every table with rows of a recorder that an import writes.
const TABLES: [&str; 8] = ["stays", "met", "watched", "places", "sessions", "members", "unknown", "observed"]; // i18n: not shown (SQL)

/// What came from `tool`, by an import here or on another of the person's computers.
pub fn came_from(conn: &Connection, account: &str, tool: Source) -> CameFrom {
    let count = |sql: &str| conn.query_row(sql, [tool as i64], |r| r.get::<_, i64>(0)).unwrap_or(0).unsigned_abs();
    let me = hs::find_user(conn, account).unwrap_or(-1);
    CameFrom {
        visits: count("SELECT count(*) FROM stays WHERE source = ?1"), // i18n: not shown (SQL)
        people: count(&format!("SELECT count(*) FROM (SELECT user_idx FROM met WHERE source = ?1 UNION SELECT user_idx FROM places WHERE source = ?1 UNION SELECT user_idx FROM sessions WHERE source = ?1 UNION SELECT user_idx FROM members WHERE source = ?1) WHERE user_idx <> {me}")), // i18n: not shown (SQL)
        videos: count("SELECT count(*) FROM watched WHERE source = ?1"), // i18n: not shown (SQL)
        any: TABLES.iter().any(|t| count(&format!("SELECT EXISTS(SELECT 1 FROM {t} WHERE source = ?1)")) > 0), // i18n: not shown (SQL)
    }
}

/// Takes away all that came from `tool` and nothing else, at once; on the person's other computers too, as any row that is taken away.
pub fn remove(conn: &Connection, tool: Source) -> Result<(), Failed> {
    if !tool.import_only() {
        return Err(Failed::Store);
    }
    let cut_short = run_of(conn, tool);
    let gone = || -> rusqlite::Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        for table in TABLES {
            tx.execute(&format!("DELETE FROM {table} WHERE source = ?1"), params![tool as i64])?; // i18n: not shown (SQL)
        }
        tx.execute("DELETE FROM meta WHERE key IN (?1, ?2)", params![format!("imported:{}", tool.key()), run_key(tool)])?; // i18n: not shown (SQL)
        tx.commit()
    };
    gone().map_err(|e| {
        crate::log_warn!("history: what came from a tool could not be removed ({e})", e = e); // i18n: not shown (the log)
        Failed::Store
    })?;
    if let Some(run) = cut_short {
        copy::remove(&copy::folder(&history_of(conn)), &run.file);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
