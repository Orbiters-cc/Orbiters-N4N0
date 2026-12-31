//! What N4N0 keeps recording into the account's history by itself (batch 1214 step 3): what VRCX, VRCX-0 and VRCNext
//! recorded, without them. Every row is N4N0's own (`Source::N4n0`), beside the rows an import brought.
//!
//! - **VRChat's output logs** (no VRChat request at all): each log on this computer is read on from where it was, once a
//!   minute and at start, also the logs of the times N4N0 was not running. A world's stay with its instance and length
//!   (`Joining` to `OnLeftRoom`), each person met there with how long (`met`), each video a world's player played
//!   (`watched`), each avatar the account wore there (OSC `/avatar/change`, [`Worn`]) with how long.
//! - **Friends' places** ([`put_places`]): what VRChat's pipeline said of where they are, kept in full (the Social file
//!   keeps their last 60).
//!
//! **Whose a log is.** A log is the account's whose own player it names (its `OnPlayerJoined <name> (usr_…)` with the
//! `Initialized PlayerAPI "<name>" is local` beside it). Each row is given to the account named when it was made; rows
//! made before a log names anyone wait for its first account. When the log names another player as local (a sign-in to
//! another account in the same run), the rows made while that was not settled are let go, never given to either. Of the
//! log of another account, this account's history keeps only where it was read up to (nothing of what it said).
//!
//! **A log gone quiet** is not closed for good: what is still open is written with the length known so far (the log's
//! last line), and corrected when its end comes. Only a log quiet for [`LONGEST`] is finished. A log replaced under its
//! name (shorter, or made at another time) is read from its start.
//!
//! What a log said and where it was read up to are written in one transaction: a read stopped half way (the app quit) goes
//! on from there, and reading a log again writes nothing twice (each row is keyed by what it is).

use crate::history_import::{put, Row};
use crate::history_store::{self as hs, Source};
use crate::my_history as mh;
use crate::vrchat_log::LogEvent;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufRead, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// A stay, a time together or an avatar worn longer than this is not believed (a log left open over days): it is kept
/// without a length. A log not written for this long is finished.
const LONGEST: i64 = 2 * 86_400;
/// Lines read at most in one transaction (a long log is written in several, each with where it was read up to).
#[cfg(not(test))]
const LINES_A_STEP: usize = 200_000;
/// A few lines in the tests, so that their logs take several steps.
#[cfg(test)]
const LINES_A_STEP: usize = 4;

/// A stay begun and not ended yet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Open {
    world: String,
    #[serde(default)]
    instance: String,
    start: i64,
    #[serde(default)]
    name: String,
}

/// Where a log was read up to, and what it had begun there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct FileState {
    offset: u64,
    /// When the file was made (Unix seconds, 0 unknown): another file under the same name is read from its start.
    #[serde(default)]
    made: i64,
    /// The log is another account's: nothing else of it is kept here.
    #[serde(default)]
    theirs: bool,
    /// The local player's account (`usr_…`), once the log named it.
    #[serde(default)]
    me: String,
    /// The local player's name, from `Initialized PlayerAPI "<name>" is local`.
    #[serde(default)]
    local: String,
    /// The log named another local player and its account is not known yet: what is made meanwhile is nobody's.
    #[serde(default)]
    unsettled: bool,
    #[serde(default)]
    stay: Option<Open>,
    /// Who is in the instance now: when they came and their name.
    #[serde(default)]
    present: BTreeMap<String, (i64, String)>,
    /// The avatar worn now in this run, since when.
    #[serde(default)]
    worn: Option<(String, i64)>,
    /// The time of the last line with one.
    #[serde(default)]
    last_at: i64,
    /// Everything it said is in (what was open closed at its last line).
    #[serde(default)]
    finished: bool,
}

/// Rows read, each with the account it is given to: `me` when it was made, "" while the log named no one yet (given to
/// its first account), `None` when nobody's.
#[derive(Default)]
struct Turn {
    rows: Vec<(Option<String>, Row)>,
}

fn length(start: i64, end: i64) -> Option<i64> {
    let s = end - start;
    (s > 0 && s <= LONGEST).then_some(s)
}

impl FileState {
    fn owner(&self) -> Option<String> {
        (!self.unsettled).then(|| self.me.clone())
    }

    fn stay_row(&self, open: &Open, end: i64) -> Row {
        Row::Stay(mh::Stay {
            world_id: open.world.clone(),
            world: open.name.clone(),
            instance: open.instance.clone(),
            start: open.start,
            seconds: length(open.start, end),
            sources: vec![mh::Source::App],
        })
    }

    /// The open stay and the times together end at `end`: written, and forgotten when `close`, else written with the
    /// length known so far (corrected when they end).
    fn end_stay(&mut self, end: i64, close: bool, out: &mut Turn) {
        let who = self.owner();
        if let Some(open) = self.stay.clone() {
            if close || length(open.start, end).is_some() {
                out.rows.push((who.clone(), self.stay_row(&open, end)));
            }
        }
        for (user_id, (start, name)) in &self.present {
            if let Some(seconds) = length(*start, end) {
                out.rows.push((who.clone(), Row::Met(mh::Met { user_id: user_id.clone(), name: name.clone(), start: *start, seconds, source: mh::Source::App })));
            }
        }
        if close {
            self.stay = None;
            self.present.clear();
        }
    }

    /// The avatar worn ends at `end` (written with how long), or is written with the length known so far.
    fn end_worn(&mut self, end: i64, close: bool, out: &mut Turn) {
        if let Some((avatar, since)) = self.worn.clone() {
            out.rows.push((self.owner(), Row::Wore(mh::Wore { avatar_id: avatar, name: String::new(), at: since, seconds: length(since, end), source: mh::Source::App })));
            if close {
                self.worn = None;
            }
        }
    }

    fn apply(&mut self, e: LogEvent, out: &mut Turn) {
        let at = |t: Option<u64>| t.map(|t| t as i64);
        match e {
            LogEvent::Joining { world_id, instance, at: t } => {
                let Some(t) = at(t) else { return };
                self.end_stay(t, true, out);
                self.stay = Some(Open { world: world_id, instance, start: t, name: String::new() });
            }
            LogEvent::EnteringRoom { name } | LogEvent::JoinedRoom { name } => {
                if let Some(open) = self.stay.as_mut().filter(|o| o.name.is_empty()) {
                    open.name = name;
                }
            }
            LogEvent::LeftRoom { at: t } => {
                let Some(t) = at(t) else { return };
                self.end_stay(t, true, out);
            }
            LogEvent::LocalPlayer { name } => {
                // VRChat writes the local player's own `OnPlayerJoined` a line or three before it says which player is
                // local: that player was taken as someone met.
                let id = self.present.iter().find(|(_, (_, n))| *n == name).map(|(id, _)| id.clone());
                if let Some(id) = &id {
                    self.present.remove(id);
                }
                match id {
                    Some(id) if self.me.is_empty() || id != self.me => self.settle(id, out),
                    Some(_) => self.unsettled = false,
                    // Another local player whose account the log has not said: nobody's until it does.
                    None if !self.me.is_empty() && name != self.local => self.unsettled = true,
                    None => {}
                }
                self.local = name;
            }
            LogEvent::PlayerJoined { name, user_id, at: t } => {
                let Some(t) = at(t) else { return };
                if !self.local.is_empty() && name == self.local && crate::vrchat_accounts::is_user_id(&user_id) {
                    if self.me != user_id || self.unsettled {
                        self.settle(user_id, out);
                    }
                } else if crate::vrchat_accounts::is_user_id(&user_id) && self.stay.is_some() {
                    self.present.entry(user_id).or_insert((t, name));
                }
            }
            LogEvent::PlayerLeft { user_id, at: t, .. } => {
                let Some(t) = at(t) else { return };
                if let Some((start, name)) = self.present.remove(&user_id) {
                    if let Some(seconds) = length(start, t) {
                        out.rows.push((self.owner(), Row::Met(mh::Met { user_id, name, start, seconds, source: mh::Source::App })));
                    }
                }
            }
            LogEvent::Video { url, at: t } => {
                let Some(t) = at(t) else { return };
                let world = self.stay.as_ref().map(|o| o.name.clone()).unwrap_or_default();
                out.rows.push((self.owner(), Row::Watched(mh::Watched { at: t, url, title: String::new(), world })));
            }
            _ => {}
        }
    }

    /// The log names `id` as its local player's account.
    fn settle(&mut self, id: String, out: &mut Turn) {
        if !self.me.is_empty() && self.me != id {
            // Another account in the same run: the avatar the one before wore is not this one's (what was made while the
            // log had not said who is local was nobody's already).
            self.worn = None;
        } else if self.me.is_empty() {
            // The rows made before the log named anyone are this first account's.
            for (who, _) in out.rows.iter_mut() {
                if who.as_deref() == Some("") {
                    *who = Some(id.clone());
                }
            }
        }
        self.me = id;
        self.unsettled = false;
    }

    /// The account wore `avatar` at `at` (Unix seconds), in this log's run.
    fn wore(&mut self, avatar: String, at: i64, out: &mut Turn) {
        if self.worn.as_ref().is_some_and(|(a, _)| *a == avatar) {
            return;
        }
        self.end_worn(at, true, out);
        out.rows.push((self.owner(), Row::Wore(mh::Wore { avatar_id: avatar.clone(), name: String::new(), at, seconds: None, source: mh::Source::App })));
        self.worn = Some((avatar, at));
        self.last_at = self.last_at.max(at);
    }
}

/// The own avatar changed (OSC `/avatar/change`) at `at` (Unix seconds), while VRChat wrote the log `log` (its file name):
/// given to that log's account, with how long it was worn (to the next change, or the log's last line).
#[derive(Clone, Debug, PartialEq)]
pub struct Worn {
    pub log: String,
    pub avatar: String,
    pub at: i64,
}

/// What a pass over the logs did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Followed {
    /// Logs read on (some bytes or their end).
    pub logs: usize,
    pub bytes: u64,
    /// Rows written for this account.
    pub rows: usize,
    pub millis: u64,
}

fn state_key(name: &str) -> String {
    format!("log:{name}")
}

/// What a log of this computer was read up to: the stay it left open, and the time it covers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReadLog {
    pub open: Option<(i64, String, String)>,
    /// Its last line with a time (Unix seconds).
    pub last_at: i64,
    /// When the file was made (0: not known).
    pub made: i64,
}

/// The logs read into `conn` that are this account's (`open`: the stay's start, world and instance).
pub(crate) fn read_logs(conn: &Connection) -> Vec<ReadLog> {
    let Ok(mut q) = conn.prepare("SELECT val FROM meta WHERE key GLOB 'log:*'") else { return Vec::new() }; // i18n: not shown (SQL)
    let Ok(rows) = q.query_map([], |r| r.get::<_, String>(0)) else { return Vec::new() };
    rows.flatten()
        .filter_map(|v| serde_json::from_str::<FileState>(&v).ok())
        .filter(|s| !s.theirs && s.last_at > 0)
        .map(|s| ReadLog { open: s.stay.map(|o| (o.start, o.world, o.instance)), last_at: s.last_at, made: s.made })
        .collect()
}

/// The VRChat logs in `dir`, oldest first (their names carry the time the run began).
pub(crate) fn logs(dir: &Path) -> Vec<(String, std::path::PathBuf, std::fs::Metadata)> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<_> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name.starts_with("output_log_") && name.ends_with(".txt")).then(|| Some((name, e.path(), e.metadata().ok()?))).flatten()
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn secs(t: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    t.ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64)
}

/// Reads VRChat's logs in `dir` on from where each was read, for `account`'s history `conn`: see the module. `worn` are
/// the avatar changes not kept yet: those of a log whose account is known are taken (kept here when it is this account),
/// the others left for a later pass. `now` (Unix seconds) says which logs are finished; `stop` makes it leave between two
/// steps (what was written stays).
pub fn follow_logs(conn: &mut Connection, account: &str, dir: &Path, now: i64, worn: &mut Vec<Worn>, stop: &AtomicBool) -> Followed {
    follow_listed(conn, account, || logs(dir), now, worn, stop)
}

/// Like [`follow_logs`], limited to the caller's selection, already ordered oldest first.
#[cfg(target_os = "macos")]
pub fn follow_files(conn: &mut Connection, account: &str, paths: Vec<std::path::PathBuf>, now: i64, worn: &mut Vec<Worn>, stop: &AtomicBool) -> Followed {
    follow_listed(conn, account, || {
        paths.into_iter().filter_map(|path| {
            let name = path.file_name()?.to_str()?.to_owned();
            let meta = std::fs::symlink_metadata(&path).ok()?;
            meta.is_file().then_some((name, path, meta))
        }).collect()
    }, now, worn, stop)
}

fn follow_listed(conn: &mut Connection, account: &str, logs: impl FnOnce() -> Vec<(String, std::path::PathBuf, std::fs::Metadata)>,
    now: i64, worn: &mut Vec<Worn>, stop: &AtomicBool) -> Followed {
    let t0 = std::time::Instant::now();
    let mut done = Followed::default();
    let files = logs();
    // Changes of a log no longer there are let go once nothing could still name its account.
    worn.retain(|w| now - w.at < LONGEST || files.iter().any(|f| f.0 == w.log));
    for (name, path, meta) in &files {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let key = state_key(name);
        let made = secs(meta.created()).unwrap_or(0);
        let mut state: FileState = hs::meta(conn, &key).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
        if meta.len() < state.offset || (state.made != 0 && made != 0 && state.made != made) {
            // Another file under the same name: read from its start.
            state = FileState::default();
        }
        if state.theirs {
            // Another account's log: read on with nothing of it (a sign-in to this account later in the run is read).
            state = FileState { offset: state.offset, ..Default::default() };
        }
        state.made = made;
        let mut mine_worn: Vec<Worn> = Vec::new();
        worn.retain(|w| if w.log == *name { mine_worn.push(w.clone()); false } else { true });
        if state.finished && state.offset >= meta.len() && mine_worn.is_empty() {
            continue;
        }
        let quiet = now - secs(meta.modified()).unwrap_or(now) > LONGEST;
        let mut held: Vec<(Option<String>, Row)> = Vec::new();
        let mut before = state.offset;
        let read_from = state.offset;
        loop {
            let mut turn = Turn { rows: std::mem::take(&mut held) };
            let Ok(more) = read_on(path, &mut state, &mut turn) else { break };
            let at_end = !more;
            if at_end && !state.me.is_empty() {
                // The avatars worn meanwhile, once the log's account is known; what is open, with the length known so far
                // (when the log said more, or an avatar changed).
                let changed = state.offset != read_from || !mine_worn.is_empty();
                for w in mine_worn.drain(..) {
                    state.wore(w.avatar, w.at, &mut turn);
                }
                let (end, close) = (state.last_at, quiet && !state.finished);
                if changed || close {
                    state.end_stay(end, close, &mut turn);
                    state.end_worn(end, close, &mut turn);
                }
                state.finished |= close;
            }
            if state.me.is_empty() && !(quiet && at_end) {
                // Its account is not known yet: read on, holding what was read (VRChat names the local player at its first
                // world, which may come late in a long log). A log still being written is read again from where it was
                // written, next time.
                if more {
                    held = turn.rows;
                    continue;
                }
                break;
            }
            if state.me.is_empty() {
                // A log quiet for days that never named anyone, read to its end: finished, nobody's.
                state.finished = true;
            }
            let rows: Vec<Row> = turn.rows.into_iter().filter(|(w, _)| w.as_deref() == Some(account)).map(|(_, r)| r).collect();
            let theirs = !state.me.is_empty() && state.me != account;
            if state.offset == before && rows.is_empty() && !state.finished && !theirs {
                break;
            }
            let Ok(tx) = conn.transaction() else { return done };
            let _holds = crate::history_store::holds("the game's log"); // i18n: not shown (the log)
            let mut ok = true;
            for row in &rows {
                ok &= put(&tx, row, Source::N4n0).is_ok();
            }
            // Of another account's log, only where it was read up to.
            let kept = if theirs { FileState { offset: state.offset, made: state.made, theirs: true, finished: state.finished, ..Default::default() } } else { state.clone() };
            let val = serde_json::to_string(&kept).unwrap_or_default();
            ok &= tx.execute("INSERT INTO meta (key, val) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET val = excluded.val", params![key, val]).is_ok(); // i18n: not shown (SQL)
            if !ok || tx.commit().is_err() {
                return done;
            }
            done.rows += rows.len();
            done.bytes += state.offset - before;
            before = state.offset;
            if at_end || stop.load(Ordering::Relaxed) {
                break;
            }
        }
        if state.me.is_empty() {
            // Kept for when the log names its account.
            worn.extend(mine_worn);
        }
        done.logs += 1;
    }
    done.millis = t0.elapsed().as_millis() as u64;
    done
}

/// Reads whole lines of `path` from `state.offset` (at most [`LINES_A_STEP`]) into `state` and `turn`: true when more is
/// left. A line still being written is left for the next read.
fn read_on(path: &Path, state: &mut FileState, turn: &mut Turn) -> std::io::Result<bool> {
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(state.offset))?;
    let mut reader = std::io::BufReader::with_capacity(1 << 20, file.take(u64::MAX));
    let mut line = Vec::new();
    for _ in 0..LINES_A_STEP {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 || line.last() != Some(&b'\n') {
            return Ok(false);
        }
        state.offset += n as u64;
        if let Some(t) = line.get(..19).and_then(|s| std::str::from_utf8(s).ok()).and_then(crate::visited::log_time) {
            state.last_at = state.last_at.max(t as i64);
        }
        if let Some(e) = crate::vrchat_log::parse_bytes(&line) {
            state.apply(e, turn);
        }
    }
    Ok(true)
}

/// Keeps friends' `places` (person, visit) seen by N4N0 in `conn`, as N4N0's rows.
pub fn put_places(conn: &mut Connection, places: &[(String, crate::social::Visit)]) -> rusqlite::Result<()> {
    // Take the writer turn before looking up users, so a busy writer can be waited for.
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let _holds = crate::history_store::holds("the places"); // i18n: not shown (the log)
    for (person, v) in places {
        put(&tx, &Row::Place(person.clone(), v.clone()), Source::N4n0)?;
    }
    tx.commit()
}

#[cfg(test)]
mod tests;
