//! VRChat through another of the member's computers (batch 1239, B): a computer with no VRChat sign-in hands its requests to
//! the one that has it, which makes them with its own session and its own limits.
//!
//! **What may be read through it is [`ALLOWED`], what may be done [`deed::Deed`], and nothing else.** Both computers go by them:
//! the asking one before it sends, the signed-in one before it does anything (an older or a wrong one on the other side
//! decides nothing). To let a new read through, add ONE line to the list: its path and its family (the pace it shares). An
//! action is done only for a press of the person's ([`carry::pressed`]), and once ([`Ledger`]). Never on either: anything that
//! signs in or out, `GET /auth` (it answers with the session's token), and an account's e-mail or password.

pub mod carry;
pub mod deed;
pub mod desk;
mod rules;
mod wall;

use crate::locks::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// One kind of read that may go through.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    /// Its path under `/api/1`: `:id` is any one id, `:me` the signed-in account's own.
    path: &'static str,
    /// Whose turn it takes on the signed-in computer.
    pub family: &'static str,
}

const fn read(path: &'static str, family: &'static str) -> Rule {
    Rule { path, family }
}

/// Everything that may be read through another computer.
pub const ALLOWED: &[Rule] = &[
    // The account, its friends and what it keeps of them.
    read("/auth/user", "auth"),
    read("/auth/user/friends", "friends"),
    read("/auth/user/favoritelimits", "favorites"),
    read("/auth/user/notifications", "notifications"),
    read("/notifications", "notifications"),
    read("/favorite/groups", "favorites"),
    read("/favorites", "favorites"),
    read("/users/:id", "users"),
    read("/users/:id/mutuals", "users"),
    read("/users/:id/mutuals/friends", "users"),
    read("/profile/:id", "users"),
    // Worlds, instances and avatars.
    read("/worlds", "worlds"),
    read("/worlds/active", "worlds"),
    read("/worlds/favorites", "worlds"),
    read("/worlds/:id", "worlds"),
    read("/instances/:id", "instances"),
    read("/instances/:id/shortName", "instances"),
    read("/avatars", "avatars"),
    read("/avatars/favorites", "avatars"),
    read("/avatars/:id", "avatars"),
    read("/analysis/:id/:id", "avatars"),
    // Groups and events.
    read("/users/:id/groups", "groups"),
    read("/users/:me/groups/permissions", "groups"),
    read("/groups/:id", "groups"),
    read("/groups/:id/roles", "groups"),
    read("/groups/:id/permissions", "groups"),
    read("/groups/:id/members", "groups"),
    read("/groups/:id/members/search", "groups"),
    read("/groups/:id/members/:id", "groups"),
    read("/groups/:id/instances", "groups"),
    read("/groups/:id/posts", "groups"),
    read("/calendar", "groups"),
    read("/calendar/:id", "groups"),
    // The account's own files and emojis.
    read("/files", "files"),
    read("/file/:id", "files"),
    read("/inventory", "inventory"),
    read("/inventory/template/:id", "inventory"),
];

impl Rule {
    /// Whether `path` (no query) is this rule's, for the account `me`; the more exact of two rules is asked first.
    fn is(&self, path: &str, me: &str) -> bool {
        let (mut mine, mut theirs) = (self.path.split('/'), path.split('/'));
        loop {
            match (mine.next(), theirs.next()) {
                (None, None) => return true,
                (Some(":id"), Some(s)) if one_id(s) => {}
                (Some(":me"), Some(s)) if !me.is_empty() && s == me => {}
                (Some(word), Some(s)) if word == s => {}
                _ => return false,
            }
        }
    }

    fn holes(&self) -> usize {
        self.path.matches(':').count()
    }
}

/// One segment of a path that is an id: never a step up, a hidden slash, or a way out of the segment.
fn one_id(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    !s.is_empty()
        && s.len() <= 512
        && !matches!(s, "." | "..")
        && !["%2f", "%5c", "%2e", "%00", "%0a", "%0d", "%25"].iter().any(|hidden| lower.contains(hidden))
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~!$&'()*+,;=:@%".contains(&b))
}

/// A read for the signed-in computer. No cookie, no header, no host: those are its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub method: String,
    /// Under `/api/1`, with its query.
    pub path: String,
}

impl Asked {
    pub fn get(path: impl Into<String>) -> Asked {
        Asked { method: "GET".into(), path: path.into() }
    }

    /// The rule that lets it through for the account `me`.
    pub fn rule(&self, me: &str) -> Option<&'static Rule> {
        let (path, query) = self.path.split_once('?').unwrap_or((&self.path, ""));
        if self.method != "GET" || self.path.len() > 2048 || !query.bytes().all(|b| b.is_ascii_graphic() && b != b'#') {
            return None;
        }
        ALLOWED.iter().filter(|r| r.is(path, me)).min_by_key(|r| r.holes())
    }
}

/// What another computer is given of the account itself: what this app shows or reads of it. Whatever else VRChat says of the
/// account (its e-mail, its other accounts, its log-in name, keys, dates) stays at the signed-in one. A page that needs another
/// field of the person's own account adds it here.
const OF_THE_ACCOUNT: &[&str] = &[
    "id", "displayName", "pronouns", "bio", "bioLinks", "tags", "languages", "badges", "note", "date_joined", "hasVrcPlus",
    "status", "statusDescription", "statusHistory", "state", "location", "platform", "last_platform", "last_activity", "last_login",
    "iconUrl", "userIcon", "profilePicOverride", "profilePicOverrideThumbnail", "currentAvatar", "currentAvatarImageUrl", "currentAvatarThumbnailImageUrl", "imageUrl",
    "hasSharedConnectionsOptOut", "bannerUrl", "bannerType", "bannerColor", "bannerCustomUrl", "iconFrame", "nameplateEffect",
    "friends", "onlineFriends", "activeFriends", "offlineFriends",
];

/// `body` with no more of the account `me` than [`OF_THE_ACCOUNT`], wherever it stands: alone, in a list, in a member's `user`, in
/// an event's content. Not JSON: as it is (a picture).
pub fn without_private(body: &[u8], me: &str) -> Vec<u8> {
    let Ok(mut v) = serde_json::from_slice::<Value>(body) else { return body.to_vec() };
    if !take_private(&mut v, me, false) {
        return body.to_vec();
    }
    serde_json::to_vec(&v).unwrap_or_else(|_| b"{}".to_vec())
}

/// Whether something was taken out of `v`. `own`: it is known to be the account.
fn take_private(v: &mut Value, me: &str, own: bool) -> bool {
    match v {
        Value::Object(o) => {
            // Told by what it holds as well: only the account's own record has these.
            const ITS_OWN: [&str; 8] = ["obfuscatedEmail", "hasEmail", "emailVerified", "twoFactorAuthEnabled", "hasPassword", "steamDetails", "discordDetails", "googleDetails"];
            let is = |name: &str| o.get(name).and_then(Value::as_str).is_some_and(|id| !id.is_empty() && id == me);
            let (own, of_it) = (own || is("id") || ITS_OWN.iter().any(|name| o.contains_key(*name)), is("userId"));
            let before = o.len();
            if own {
                o.retain(|name, _| OF_THE_ACCOUNT.contains(&name.as_str()));
            }
            let mut taken = o.len() != before;
            for (name, v) in o.iter_mut() {
                taken |= take_private(v, me, of_it && name == "user");
            }
            taken
        }
        Value::Array(a) => a.iter_mut().fold(false, |taken, v| take_private(v, me, false) || taken),
        Value::String(s) => {
            let Some(mut held) = wall::inner(s) else { return false };
            let taken = take_private(&mut held, me, false);
            if taken {
                *s = held.to_string();
            }
            taken
        }
        _ => false,
    }
}

/// VRChat's events as another computer may have them, by the rules of an answer: without what is private of the account `me`,
/// and none that carries this one's session or cannot be read to see that it does not.
pub fn events_for_another(client: &crate::vrchat_api::ClientLock, me: &str, events: Vec<String>) -> Vec<String> {
    let values = client.locked_as("through_check").session_values();
    let clean = |event: String| {
        serde_json::from_str::<serde::de::IgnoredAny>(&event).ok()?;
        let event = String::from_utf8(without_private(event.as_bytes(), me)).ok()?;
        (!wall::carries_a_session(event.as_bytes(), &values)).then_some(event)
    };
    events.into_iter().filter_map(clean).collect()
}

// ---- Once ---------------------------------------------------------------------------------------------------------------------

/// What became of an action, by its id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "s", rename_all = "snake_case")]
pub enum Outcome {
    /// Under way now.
    Running,
    /// VRChat answered.
    Done { status: u16, body: String },
    /// It was sent, or was about to be, and what VRChat did with it is not known: never sent again.
    Unknown,
    /// It never came, and will not be done if it still does.
    Never,
}

/// What a request may do now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Its first and only time: written down before this is said.
    Go,
    /// It was here before, or may have been: what became of it.
    Before(Outcome),
    /// It is not done: this id was another request's, or is none this computer would give.
    Refused,
    /// It is not done: it could not be written down first.
    Unwritten,
    /// It is not done: what was done before cannot be read, and it may be among it.
    Unread,
    /// It is not done: that computer's share of a minute or a day is used up ([`A_MINUTE`], [`A_DAY`]).
    Enough,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    at: i64,
    /// Empty: only asked about ([`Ledger::ask`]).
    digest: String,
    outcome: Outcome,
}

/// One computer's actions.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Book {
    /// Up to this number an id that is not in `entries` was forgotten: it may have been done.
    floor: u64,
    entries: BTreeMap<String, Entry>,
    /// Since when its actions are counted for [`A_DAY`], and how many.
    #[serde(default)]
    day: (i64, u32),
}

fn is_hex(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The number an action's id begins with, and the mark of the ledger that gave it ([`deed_id`]); none for what is no such id.
fn parts_of(id: &str) -> Option<(u64, &str)> {
    if id.len() != 48 || !is_hex(id) {
        return None;
    }
    Some((u64::from_str_radix(&id[..16], 16).ok()?, &id[16..32]))
}

fn number_of(id: &str) -> Option<u64> {
    parts_of(id).map(|(number, _)| number)
}

/// The id of an action: the number and the mark the signed-in computer gave ([`Ledger::next`]), and eight random bytes.
pub(crate) fn deed_id((number, mark): (u64, &str)) -> Option<String> {
    if mark.len() != 16 || !is_hex(mark) {
        return None;
    }
    Some(format!("{number:016x}{mark}{}", carry::random_id()?.get(..16)?)) // i18n: not shown (an id)
}

impl Book {
    /// The highest number seen.
    fn highest(&self) -> u64 {
        self.entries.keys().filter_map(|id| number_of(id)).max().unwrap_or(0).max(self.floor)
    }

    /// Makes room for one more action, or one more id only asked about: the oldest by their numbers go, and from then on every
    /// number up to theirs counts as forgotten. No clock says what is old.
    fn room(&mut self, asked_about: bool) -> bool {
        let most = if asked_about { ASKED_MOST } else { KEPT_MOST };
        while self.entries.values().filter(|e| e.digest.is_empty() == asked_about).count() >= most {
            // (The ids are in the order of their numbers.)
            let Some(old) = self.entries.iter().find(|(_, e)| e.digest.is_empty() == asked_about && e.outcome != Outcome::Running).map(|(id, _)| id.clone()) else { return false };
            self.entries.remove(&old);
            self.floor = self.floor.max(number_of(&old).unwrap_or(0));
        }
        true
    }

    /// The answers' bodies past their time go; whether there was one.
    fn fades(&mut self, now: i64) -> bool {
        let mut faded = false;
        for old in self.entries.values_mut().filter(|e| now.abs_diff(e.at) > DAY_MS) {
            if let Outcome::Done { body, .. } = &mut old.outcome {
                faded |= !std::mem::take(body).is_empty();
            }
        }
        faded
    }
}

/// So many of something in a minute, by computer.
#[derive(Default)]
struct Minute(BTreeMap<String, (Instant, u32)>);

impl Minute {
    /// One more of `device`, if it is not past `most`.
    fn one(&mut self, device: &str, most: u32) -> bool {
        let (since, times) = self.0.entry(device.to_string()).or_insert_with(|| (Instant::now(), 0));
        if since.elapsed() >= Duration::from_secs(60) {
            (*since, *times) = (Instant::now(), 0);
        }
        *times = times.saturating_add(1);
        *times <= most
    }
}

/// Whether this process, and no other, writes down what is done for the other computers: `lock` is locked by it from the first
/// time on until it ends (the system frees it then, however it ends). Two starts of the app in one instant can both come to run;
/// each with a list of its own in memory would do the same action once more, and write over the other's. Asked before a list
/// of what was done is read to go by; without it nothing is done, and what only reads goes on. The other one may have ended by
/// the next time it is asked.
pub fn alone(lock: &std::path::Path) -> bool {
    static HELD: std::sync::Mutex<BTreeMap<PathBuf, std::fs::File>> = std::sync::Mutex::new(BTreeMap::new());
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let mut held = HELD.locked();
    if held.contains_key(lock) {
        return true;
    }
    let locked = lock.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(lock)).and_then(|file| file.try_lock().map(|()| file).map_err(std::io::Error::from));
    match locked {
        Ok(file) => {
            held.insert(lock.to_path_buf(), file);
            true
        }
        Err(e) => {
            if !SAID.swap(true, std::sync::atomic::Ordering::SeqCst) {
                crate::log_warn!("VRChat: nothing is done for your other devices here for now: another N4N0 of this computer has their list ({e})", e = e); // i18n: not shown (the log)
            }
            false
        }
    }
}

/// The actions done for the other computers, each once: kept sealed on disk, so that a restart in the middle never does one
/// twice. An id is written down BEFORE its action is sent; with no answer written after it, it is unknown for good.
///
/// Only the newest are kept, each computer's by themselves. What was forgotten never counts as new, nor as never done: an id
/// begins with a number this computer gave ([`Ledger::next`]), and up to the highest one forgotten the answer is "unknown".
/// The same goes for the whole file: an id bears the mark made with it, and one of another mark is of a file that was lost.
///
/// One for a file in the process ([`desk::Desk::of`]), and one process ([`alone`]): a second would write over what this one
/// wrote down.
pub struct Ledger {
    file: Option<PathBuf>,
    /// What this process locks before it reads the file ([`alone`]).
    lock: Option<PathBuf>,
    /// The file was read, with the lock held. Before that nothing is known, and nothing done.
    loaded: bool,
    /// The file still says what is no longer so: the last write failed.
    behind: bool,
    /// Random, made with the file; an id is good for this file alone.
    mark: String,
    books: BTreeMap<String, Book>,
    /// The file is there and could not be read: nothing is done until it can be (it may name what would be done twice).
    unreadable: bool,
    /// Ids written down only because they were asked about.
    asked: Minute,
    begun: Minute,
}

const LEDGER_ENTROPY: &[u8] = b"orbiters-vrchat-through/3";
const LEDGER_MAX: usize = 32 * 1024 * 1024;
/// Of each computer: actions, and ids that were only asked about.
const KEPT_MOST: usize = 128;
const ASKED_MOST: usize = 32;
/// No id is this far ahead of the last one: its number was not given here.
const AHEAD_MOST: u64 = 1024;
/// So many ids of one computer are written down in a minute only because they were asked about: each is a write to the disk.
const ASKED_A_MINUTE: u32 = 30;
/// So many actions are done for one computer at most: more than anybody presses, and too few to write a list full unseen.
pub const A_MINUTE: u32 = 30;
pub const A_DAY: u32 = 300;
/// The day [`A_DAY`] counts, and how long an answer's body is kept at most (what became of the action is kept on).
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// A longer body of an answer is not kept (the asking computer reads the thing again).
const BODY_MOST: usize = 8 * 1024;

impl Ledger {
    /// Of a file, with the lock beside it (`None`: in memory, tests).
    pub fn open(file: Option<PathBuf>) -> Ledger {
        let lock = file.as_ref().map(|f| f.with_extension("lock")); // i18n: not shown (a file name)
        Self::with(file, lock)
    }

    /// Of `file`, once `lock` is this process's ([`alone`]).
    pub fn with(file: Option<PathBuf>, lock: Option<PathBuf>) -> Ledger {
        let mark = carry::random_id().map(|id| id[..16].to_string());
        let mut ledger = Ledger { loaded: file.is_none(), behind: false, file, lock, unreadable: mark.is_none(), mark: mark.unwrap_or_default(), books: BTreeMap::new(), asked: Minute::default(), begun: Minute::default() };
        // (An action may be a long time away: what is past its time does not wait for it.)
        ledger.fade(crate::diagnostics::now_ms() as i64);
        ledger
    }

    /// The file is read, now if it was not, and no other process has it.
    fn ready(&mut self) -> bool {
        if self.loaded {
            return true;
        }
        let Some(file) = self.file.as_ref().filter(|_| self.lock.as_deref().is_none_or(alone)) else { return false };
        self.loaded = true;
        match super::read_at_most(file, LEDGER_MAX) {
            Ok(sealed) => match crate::dpapi::crypt(&sealed, LEDGER_ENTROPY, false).ok().and_then(|plain| serde_json::from_slice(&plain).ok()) {
                Some((mark, books)) => (self.mark, self.books) = (mark, books),
                None => self.unreadable = true,
            },
            Err(e) => self.unreadable |= e.kind() != std::io::ErrorKind::NotFound,
        }
        // Whatever ran when the last run ended: nobody can say.
        self.books.values_mut().flat_map(|b| b.entries.values_mut()).filter(|e| e.outcome == Outcome::Running).for_each(|e| e.outcome = Outcome::Unknown);
        true
    }

    /// Nothing answers with an answer's body past its time, and the file does not hold it: one that could not be written is
    /// tried again each time this is asked, until it is.
    pub(crate) fn fade(&mut self, now: i64) {
        if !self.ready() {
            return;
        }
        if self.books.values_mut().fold(false, |faded, b| b.fades(now) || faded) || self.behind {
            let _ = self.keep();
        }
    }

    /// Whether the file holds more than it should ([`Ledger::fade`]).
    pub(crate) fn behind(&self) -> bool {
        self.behind
    }

    /// The number `device`'s next action begins with, above every one it used, whatever either computer forgot or restarted;
    /// and this ledger's mark. None while another process has the file: a number given now would be of no ledger.
    pub fn next(&mut self, device: &str) -> Option<(u64, &str)> {
        if !self.ready() {
            return None;
        }
        Some((self.books.get(device).map_or(0, Book::highest).saturating_add(1), &self.mark))
    }

    /// What `digest` says whole ([`deed::Deed::digest`]) is about to be done for `device`, by the id it gave it.
    pub fn begin(&mut self, device: &str, id: &str, digest: String, now: i64) -> Turn {
        let Some((number, mark)) = parts_of(id) else { return Turn::Refused };
        if !self.ready() {
            return Turn::Unwritten;
        }
        if self.unreadable {
            return Turn::Unread;
        }
        // Given by a ledger that is lost: it may have been done.
        if mark != self.mark {
            return Turn::Before(Outcome::Unknown);
        }
        self.fade(now);
        let book = self.books.entry(device.to_string()).or_default();
        if let Some(entry) = book.entries.get(id) {
            // A question that came first closed this id ([`Ledger::ask`]): it has no digest.
            return if entry.digest.is_empty() || entry.digest == digest { Turn::Before(entry.outcome.clone()) } else { Turn::Refused };
        }
        if number <= book.floor {
            return Turn::Before(Outcome::Unknown);
        }
        if number > book.highest().saturating_add(AHEAD_MOST) {
            return Turn::Refused;
        }
        if now.abs_diff(book.day.0) > DAY_MS {
            book.day = (now, 0);
        }
        if book.day.1 >= A_DAY || !self.begun.one(device, A_MINUTE) {
            return Turn::Enough;
        }
        if !book.room(false) {
            return Turn::Unwritten;
        }
        book.day.1 += 1;
        book.entries.insert(id.to_string(), Entry { at: now, digest, outcome: Outcome::Running });
        if self.keep() {
            Turn::Go
        } else {
            self.drop_one(device, id);
            Turn::Unwritten
        }
    }

    fn drop_one(&mut self, device: &str, id: &str) {
        if let Some(book) = self.books.get_mut(device) {
            book.entries.remove(id);
        }
    }

    fn running(&mut self, device: &str, id: &str) -> Option<&mut Entry> {
        // Closed as not done, or known already: a late answer does not reopen it.
        self.books.get_mut(device)?.entries.get_mut(id).filter(|e| e.outcome == Outcome::Running)
    }

    /// What VRChat answered (`None`: its outcome is unknown).
    pub fn finish(&mut self, device: &str, id: &str, answer: Option<(u16, &[u8])>) {
        let Some(entry) = self.running(device, id) else { return };
        entry.outcome = match answer {
            Some((status, body)) => Outcome::Done { status, body: std::str::from_utf8(body).ok().filter(|b| b.len() <= BODY_MOST).unwrap_or_default().to_string() },
            None => Outcome::Unknown,
        };
        // Not kept: after a restart it reads as unknown, never as something to do again.
        let _ = self.keep();
    }

    /// It was begun and never sent: certain, so that whoever asks is told it was not done.
    pub fn undone(&mut self, device: &str, id: &str) {
        let Some(entry) = self.running(device, id) else { return };
        entry.outcome = Outcome::Never;
        let _ = self.keep();
    }

    /// What became of `id`, asked after its answer was lost. One that never came is closed: late on its way, it is not done.
    /// "Never" is said only of one that is written down as that, or whose number is above every one forgotten.
    pub fn ask(&mut self, device: &str, id: &str, now: i64) -> Outcome {
        // Another process has the list: it may have done it.
        if !self.ready() {
            return Outcome::Unknown;
        }
        // One of another ledger's: that one is lost, and with it what became of it.
        let Some(number) = parts_of(id).filter(|(_, mark)| !self.unreadable && *mark == self.mark).map(|(number, _)| number) else { return Outcome::Unknown };
        self.fade(now);
        let book = self.books.entry(device.to_string()).or_default();
        if let Some(entry) = book.entries.get(id) {
            return entry.outcome.clone();
        }
        if number <= book.floor || number > book.highest().saturating_add(AHEAD_MOST) {
            return Outcome::Unknown;
        }
        if !self.asked.one(device, ASKED_A_MINUTE) || !book.room(true) {
            return Outcome::Unknown;
        }
        book.entries.insert(id.to_string(), Entry { at: now, digest: String::new(), outcome: Outcome::Never });
        if self.keep() {
            Outcome::Never
        } else {
            self.drop_one(device, id);
            Outcome::Unknown
        }
    }

    /// Everything of a computer that was removed, but for the number it had come to and its day: linked again, what it asked for
    /// before is still not new.
    pub fn forget(&mut self, device: &str) {
        if !self.ready() {
            return;
        }
        let Some(book) = self.books.get_mut(device) else { return };
        *book = Book { floor: book.highest(), entries: BTreeMap::new(), day: book.day };
        let _ = self.keep();
    }

    fn keep(&mut self) -> bool {
        // (What cannot be read is never written over: nothing of it waits to be.)
        let kept = self.writes();
        self.behind = !kept && !self.unreadable;
        kept
    }

    fn writes(&self) -> bool {
        let Some(file) = &self.file else { return true };
        if self.unreadable || !self.loaded {
            return false;
        }
        let Ok(plain) = serde_json::to_vec(&(&self.mark, &self.books)) else { return false };
        let Ok(sealed) = crate::dpapi::crypt(&plain, LEDGER_ENTROPY, true) else { return false };
        // (One that could not be read again would stop everything.)
        sealed.len() <= LEDGER_MAX && file.parent().is_none_or(|dir| std::fs::create_dir_all(dir).is_ok()) && crate::write_atomic_private(file, &sealed).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "usr_00000000-0000-4000-8000-000000000001";
    const YOU: &str = "usr_00000000-0000-4000-8000-000000000002";

    #[test]
    fn nothing_of_a_sign_in_goes_through() {
        for path in ["/auth", "/auth/", "/auth/user/../../auth", "/auth/twofactorauth/totp/verify", "/auth/device/code", "/logout", "/users/%2e%2e", "/users/a%2Fb", "/users/a#b", "//auth", "/users/", ""] {
            assert!(Asked::get(path).rule(ME).is_none(), "{path}");
        }
        assert!(Asked { method: "POST".into(), path: "/auth/user".into() }.rule(ME).is_none());
        assert_eq!(Asked::get("/worlds/active?n=25&offset=0").rule(ME).unwrap().path, "/worlds/active", "the exact rule before the one with an id");
    }

    /// Whatever VRChat adds to the account's record stays at the signed-in computer, wherever the record stands.
    #[test]
    fn of_the_account_itself_only_what_the_app_shows_leaves() {
        let own = serde_json::json!({ "id": ME, "displayName": "Pebble", "status": "active", "currentAvatar": "avtr_a", "onlineFriends": [YOU],
            "username": "private", "obfuscatedEmail": "private", "steamId": "private", "discordId": "private", "discordDetails": { "id": "private" }, "friendKey": "private", "somethingNew": "private" });
        let mut no_id = own.clone();
        no_id.as_object_mut().unwrap().remove("id");
        let other = serde_json::json!({ "id": YOU, "displayName": "Moss", "friendKey": "", "somethingNew": "theirs" });
        for (body, shows) in [
            (own.clone(), "/currentAvatar"),
            (serde_json::json!([other, own]), "/1/onlineFriends"),
            (serde_json::json!({ "id": "gmem_a", "userId": ME, "groupId": "grp_a", "user": { "displayName": "Pebble", "steamId": "private" } }), "/groupId"),
            (serde_json::json!({ "type": "user-update", "content": serde_json::json!({ "userId": ME, "user": no_id }).to_string() }), "/content"),
        ] {
            let kept = without_private(body.to_string().as_bytes(), ME);
            let text = String::from_utf8(kept.clone()).unwrap();
            assert!(text.contains("Pebble") && !text.contains("private"), "{text}");
            assert!(serde_json::from_slice::<Value>(&kept).unwrap().pointer(shows).is_some(), "{text}");
        }
        let theirs = format!(" {other}");
        assert_eq!(without_private(theirs.as_bytes(), ME), theirs.as_bytes(), "another person's is passed on as it came");
    }

    #[test]
    fn an_action_is_done_once_whatever_is_lost() {
        let dir = std::env::temp_dir().join(format!("orbiters-through-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("through.bin");
        let start = crate::diagnostics::now_ms() as i64;
        let boop = || deed::Deed::Boop { user: YOU.into(), emoji: None }.digest(ME, None);
        let mut ledger = Ledger::open(Some(file.clone()));
        let mark = ledger.mark.clone();
        let id = |n: u64| deed_id((n, &mark)).unwrap();
        let (one, two, three, nine) = (id(1), id(2), id(3), id(4));
        assert_eq!(ledger.begin("pc", &one, boop(), start), Turn::Go);
        assert_eq!(ledger.begin("pc", &one, boop(), start + 1), Turn::Before(Outcome::Running), "sent again while it runs");
        ledger.finish("pc", &one, Some((200, b"{}")));
        let done = Outcome::Done { status: 200, body: "{}".into() };
        assert_eq!((ledger.begin("pc", &one, boop(), start + 2), ledger.ask("pc", &one, start + 2)), (Turn::Before(done.clone()), done.clone()));
        assert_eq!(ledger.begin("pc", &one, deed::Deed::LeaveGroup { group: "grp_a".into() }.digest(ME, None), start + 3), Turn::Refused, "an id is one request's");
        assert_eq!(ledger.begin("mac", &one, boop(), start + 3), Turn::Go, "each computer's own ids");
        // Stopped in the middle: nobody knows, and it is not done again.
        assert_eq!(ledger.begin("pc", &two, boop(), start + 4), Turn::Go);
        let mut ledger = Ledger::open(Some(file.clone()));
        assert_eq!(ledger.begin("pc", &two, boop(), start + 5), Turn::Before(Outcome::Unknown));
        assert_eq!(ledger.ask("pc", &one, start + 5), done);
        // Asked about before it came: closed, and not done when it comes after all.
        assert_eq!(ledger.ask("pc", &three, start + 6), Outcome::Never);
        assert_eq!(ledger.begin("pc", &three, boop(), start + 7), Turn::Before(Outcome::Never));
        // The computer removed.
        ledger.forget("pc");
        assert!(ledger.books["pc"].entries.is_empty() && !ledger.books["mac"].entries.is_empty());
        assert_eq!(ledger.begin("pc", &one, boop(), start + 8), Turn::Before(Outcome::Unknown), "linked again: what it had asked for is still not new");
        // A file that cannot be read may name what would be done twice: nothing is done.
        std::fs::write(&file, b"damaged").unwrap();
        assert_eq!(Ledger::open(Some(file.clone())).begin("pc", &nine, boop(), start), Turn::Unread);
        // Lost altogether, and with it that one of its ids was done: the new one neither does it nor says it never was.
        std::fs::remove_file(&file).unwrap();
        let mut ledger = Ledger::open(Some(file));
        assert_eq!((ledger.ask("mac", &one, start), ledger.begin("mac", &one, boop(), start)), (Outcome::Unknown, Turn::Before(Outcome::Unknown)));
        let next = deed_id(ledger.next("mac").unwrap()).unwrap();
        assert_eq!(ledger.begin("mac", &next, boop(), start), Turn::Go);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two starts of the app in one instant: the one that has no lock does nothing, takes nothing of the other's away, and
    /// goes on with what that one wrote once it is over, however it ended. (The other one is a process of its own: this test,
    /// run again.)
    #[test]
    fn nothing_is_done_while_another_process_has_the_list() {
        use std::io::{BufRead, Read};
        const THEIRS: &str = "ORBITERS_TEST_HAS_THE_LIST";
        const SETTINGS: &str = "ORBITERS_TEST_SETTINGS";
        let boop = || deed::Deed::Boop { user: YOU.into(), emoji: None }.digest(ME, None);
        let start = crate::diagnostics::now_ms() as i64;
        if let Some(dir) = std::env::var_os(THEIRS).map(PathBuf::from) {
            // The same settings as the other one's, as two starts of one app have: on a Mac and on Linux the key of the seal is there.
            let config = PathBuf::from(std::env::var_os(SETTINGS).unwrap());
            crate::paths::set_roots(crate::paths::Roots { config, local_data: dir.join("local"), cache: dir.join("cache"), documents: dir.join("documents") }).unwrap();
            let mut ledger = Ledger::with(Some(dir.join("acts.bin")), Some(dir.join("acts.lock")));
            let id = deed_id(ledger.next("pc").unwrap()).unwrap();
            assert_eq!(ledger.begin("pc", &id, boop(), start), Turn::Go);
            ledger.finish("pc", &id, Some((200, b"{}")));
            println!("\ndone {id}");
            let _ = std::io::stdin().read(&mut [0]);
            return;
        }
        let dir = std::env::temp_dir().join(format!("orbiters-through-alone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut other = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "vrchat_api::through::tests::nothing_is_done_while_another_process_has_the_list", "--nocapture"])
            .env(THEIRS, &dir)
            .env(SETTINGS, crate::paths::config_dir())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let said = std::io::BufReader::new(other.stdout.take().unwrap()).lines().map_while(|l| l.ok()).find_map(|l| l.strip_prefix("done ").map(str::to_string));
        let (file, lock) = (dir.join("acts.bin"), dir.join("acts.lock"));
        let mut ledger = Ledger::with(Some(file.clone()), Some(lock.clone()));
        let written = std::fs::read(&file).ok();
        let id = said.unwrap_or_default();
        let refused = (ledger.next("pc").is_none(), ledger.begin("pc", &id, boop(), start), ledger.ask("pc", &id, start));
        ledger.forget("pc");
        ledger.fade(start + 3 * DAY_MS as i64);
        let untouched = std::fs::read(&file).ok() == written;
        // Not asked to end: ended.
        let _ = other.kill();
        let _ = other.wait();
        let since = Instant::now();
        while ledger.next("pc").is_none() && since.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(written.is_some() && untouched);
        assert_eq!(refused, (true, Turn::Unwritten, Outcome::Unknown));
        assert_eq!(ledger.begin("pc", &id, boop(), start), Turn::Before(Outcome::Done { status: 200, body: "{}".into() }), "what the other one did");
        let next = deed_id(ledger.next("pc").unwrap()).unwrap();
        assert_eq!(ledger.begin("pc", &next, boop(), start), Turn::Go);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An answer's body past its time that could not be taken off the disk at first is, once the disk takes it, though nothing
    /// else changed since.
    #[test]
    fn an_old_answer_leaves_the_file_even_if_the_first_write_failed() {
        let dir = std::env::temp_dir().join(format!("orbiters-through-behind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (folder, away) = (dir.join("list"), dir.join("away"));
        let (file, lock) = (folder.join("acts.bin"), dir.join("acts.lock"));
        let now = crate::diagnostics::now_ms() as i64;
        let mut ledger = Ledger::with(Some(file.clone()), Some(lock.clone()));
        let id = deed_id(ledger.next("pc").unwrap()).unwrap();
        assert_eq!(ledger.begin("pc", &id, deed::Deed::Boop { user: YOU.into(), emoji: None }.digest(ME, None), now), Turn::Go);
        ledger.finish("pc", &id, Some((200, b"private words")));
        let on_disk = || Ledger::with(Some(file.clone()), Some(lock.clone())).ask("pc", &id, now);
        let whole = Outcome::Done { status: 200, body: "private words".into() };
        assert_eq!((on_disk(), ledger.behind()), (whole.clone(), false));
        // The folder cannot be written to: a file stands in its place.
        std::fs::rename(&folder, &away).unwrap();
        std::fs::write(&folder, b"").unwrap();
        ledger.fade(now + 2 * DAY_MS as i64);
        assert!(ledger.behind());
        std::fs::remove_file(&folder).unwrap();
        std::fs::rename(&away, &folder).unwrap();
        assert_eq!(on_disk(), whole, "still there");
        ledger.fade(now + 2 * DAY_MS as i64);
        assert_eq!((on_disk(), ledger.behind()), (Outcome::Done { status: 200, body: String::new() }, false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Many actions later, whatever the clock says by then: a forgotten id is neither new nor said to have never been done, and
    /// one computer's many ids leave the other one's alone.
    #[test]
    fn what_was_forgotten_is_never_new_and_each_computer_has_its_own_room() {
        let boop = || deed::Deed::Boop { user: YOU.into(), emoji: None }.digest(ME, None);
        let mut ledger = Ledger::open(None);
        let first = deed_id(ledger.next("pc").unwrap()).unwrap();
        assert_eq!(ledger.begin("pc", &first, boop(), 0), Turn::Go);
        ledger.finish("pc", &first, Some((200, b"{}")));
        let theirs = deed_id(ledger.next("mac").unwrap()).unwrap();
        assert_eq!(ledger.begin("mac", &theirs, boop(), 0), Turn::Go);
        for i in 0..KEPT_MOST as i64 {
            // The clock leaps to and fro.
            let now = if i % 2 == 0 { i64::MAX / 2 } else { -1 };
            let id = deed_id(ledger.next("pc").unwrap()).unwrap();
            ledger.begun = Minute::default();
            assert_eq!(ledger.begin("pc", &id, boop(), now), Turn::Go, "{i}");
            ledger.finish("pc", &id, None);
        }
        assert_eq!((ledger.begin("pc", &first, boop(), 1), ledger.ask("pc", &first, 1)), (Turn::Before(Outcome::Unknown), Outcome::Unknown));
        assert_eq!(ledger.ask("mac", &theirs, 1), Outcome::Running, "the other computer's own");
        // Asked about without end: written down so many times at most, and its next action still goes.
        let asked = (0..500).filter(|_| {
            let id = deed_id(ledger.next("pc").unwrap()).unwrap();
            ledger.ask("pc", &id, 2) == Outcome::Never
        }).count();
        assert!(asked <= ASKED_A_MINUTE as usize, "{asked}");
        let id = deed_id(ledger.next("pc").unwrap()).unwrap();
        assert_eq!(ledger.begin("pc", &id, boop(), 3), Turn::Go);
        assert_eq!(ledger.begin("pc", &deed_id((u64::MAX, &ledger.mark)).unwrap(), boop(), 3), Turn::Refused, "a number nobody gave");
    }

    /// A computer that presses by itself comes to an end, whatever it unlinks in between, and leaves the others theirs.
    #[test]
    fn no_computer_does_more_than_a_person_would() {
        let mut ledger = Ledger::open(None);
        let mut one = |device: &str, minute_over: bool| {
            if minute_over {
                ledger.begun = Minute::default();
            }
            let id = deed_id(ledger.next(device).unwrap()).unwrap();
            let turn = ledger.begin(device, &id, deed::Deed::Boop { user: YOU.into(), emoji: None }.digest(ME, None), 1);
            ledger.finish(device, &id, None);
            ledger.forget(device);
            turn
        };
        assert_eq!((0..A_MINUTE + 5).filter(|_| one("pc", false) == Turn::Go).count() as u32, A_MINUTE);
        assert_eq!((one("pc", false), one("mac", false)), (Turn::Enough, Turn::Go));
        assert_eq!((0..A_DAY).filter(|_| one("pc", true) == Turn::Go).count() as u32, A_DAY - A_MINUTE);
    }
}
