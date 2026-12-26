//! What VRChat itself told N4N0 of the account's friends while the account was signed in here: came online or went offline, changed
//! place, changed status, became or stopped being a friend, and the invites, requests and boops that came. One row each in the account's
//! history (`friend_events`), for [`crate::other_tools`], which writes them into the databases of the tools that were closed then.
//!
//! **Why a table of its own.** The friends list on show may come from VRCX's or VRCNext's database (`launcher::Source::Database`), and
//! what the history's `sessions` and `places` keep of it is marked as N4N0's own: they cannot say where a row came from. This journal is
//! written only from a list that is signed in here and follows VRChat, so nothing in it ever came from another tool. Device sync carries it
//! as it is, so what another of the person's computers saw counts too.
//!
//! **What it does not hold**: a change of bio or avatar (VRChat's live messages no longer carry the avatar's picture, and N4N0's list has
//! no bio), and what happened while the list did not follow VRChat: the first list after that is a new start, not a change.

use crate::history_store as hs;
use crate::launcher::{Friend, InviteKind, LauncherState, Presence, Status, Whereabouts};
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};

/// How long a row is kept: long after every tool that could take it was closed.
pub const KEPT_MS: i64 = 30 * 86_400_000;
/// Someone gone from the list (or new on it) for this long has left it (or joined it): a list read in two parts is no unfriending.
const SETTLES_MS: i64 = 120_000;
/// More people than this leaving or joining the list at once is the list's doing, not theirs.
const AT_ONCE: usize = 3;

/// `friend_events.kind`. The numbers are the store's and device sync's: never renumbered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// `a`: where they are, `b`: its world's name.
    Online = 0,
    /// `a`, `b`: where they were last, `seconds` there.
    Offline = 1,
    /// `a`, `b`: where they are; `was_a`: where they were (empty: not said since they came online), `seconds` there.
    Moved = 2,
    /// `a`: the status, `b`: its text; `was_a`, `was_b`: before.
    Status = 3,
    Added = 4,
    Removed = 5,
    /// `a`: VRChat's id of it, `b`: the place, `was_a`: its world's name, `was_b`: the message, `more`: the picture's address.
    Invite = 6,
    /// `a`: VRChat's id of it, `was_b`: the message, `more`: the picture's address.
    Request = 7,
    /// `a`: VRChat's id of it, `b`: the emoji's.
    Boop = 8,
}

impl Kind {
    pub fn from_number(n: i64) -> Option<Kind> {
        use Kind::*;
        [Online, Offline, Moved, Status, Added, Removed, Invite, Request, Boop].into_iter().find(|k| *k as i64 == n)
    }

    /// An invite, a request or a boop: known by VRChat's id of it, not by when it was seen.
    pub fn is_notice(self) -> bool {
        matches!(self, Kind::Invite | Kind::Request | Kind::Boop)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub user_id: String,
    pub name: String,
    /// Unix milliseconds.
    pub at: i64,
    pub kind: Kind,
    pub seconds: i64,
    pub a: String,
    pub b: String,
    pub was_a: String,
    pub was_b: String,
    pub more: String,
}

impl Event {
    pub fn new(user_id: &str, name: &str, at: i64, kind: Kind) -> Self {
        Event { user_id: user_id.into(), name: name.into(), at, kind, seconds: 0, a: String::new(), b: String::new(), was_a: String::new(), was_b: String::new(), more: String::new() }
    }
}

/// VRChat's word for a status, as every tool stores it.
pub fn status_word(s: Status) -> &'static str {
    match s {
        Status::JoinMe => "join me", // i18n: not shown (VRChat's own value)
        Status::Active => "active",  // i18n: not shown (VRChat's own value)
        Status::AskMe => "ask me",   // i18n: not shown (VRChat's own value)
        Status::Busy => "busy",      // i18n: not shown (VRChat's own value)
        Status::Offline => "offline", // i18n: not shown (VRChat's own value)
    }
}

struct Person {
    name: String,
    status: Status,
    text: String,
    in_game: bool,
    /// The last place VRChat named (`wrld_…:…` or `private`); empty while it named none since they came online.
    place: String,
    world: String,
    since: i64,
    /// When they left that place for the next one, while between the two.
    left: Option<i64>,
    /// Not on the baseline: when they appeared, until it is sure they stay.
    new_since: Option<i64>,
    /// Missing from the list since.
    gone_since: Option<i64>,
    /// Only that they are a friend was known when they were first seen ([`Friend::only_listed`]).
    only_listed: bool,
}

/// Whether `w` is the place `at` names, without making its text.
fn is_at(at: &str, w: &Whereabouts) -> bool {
    match w {
        Whereabouts::World(p) => at.strip_prefix(p.world_id.as_str()).and_then(|r| r.strip_prefix(':')) == Some(p.instance_id.as_str()),
        Whereabouts::Private => at == "private",
        _ => false,
    }
}

/// The place `w` names, with its world's name (none: it names no place).
fn place_of(w: &Whereabouts) -> Option<(String, String)> {
    match w {
        Whereabouts::World(p) => Some((format!("{}:{}", p.world_id, p.instance_id), p.world_name.clone())),
        Whereabouts::Private => Some(("private".into(), String::new())), // i18n: not shown (VRChat's own value)
        _ => None,
    }
}

impl Person {
    fn new(f: &Friend, now: i64) -> Self {
        let in_game = f.presence == Presence::InGame;
        let (place, world) = in_game.then(|| place_of(&f.whereabouts)).flatten().unwrap_or_default();
        Person { name: f.name.clone(), status: f.status, text: f.status_text.clone(), in_game, place, world, since: now, left: None, new_since: None, gone_since: None, only_listed: f.only_listed }
    }

    fn update(&mut self, f: &Friend, now: i64, out: &mut Vec<Event>) {
        if self.name != f.name && !f.name.is_empty() {
            self.name = f.name.clone();
        }
        let in_game = f.presence == Presence::InGame;
        let make = |kind| Event::new(&f.id, &f.name, now, kind);
        // Between offline and a status there is a coming or a going, said by itself.
        if self.status != Status::Offline && f.status != Status::Offline && (self.status != f.status || self.text != f.status_text) {
            out.push(Event { a: status_word(f.status).into(), b: f.status_text.clone(), was_a: status_word(self.status).into(), was_b: self.text.clone(), ..make(Kind::Status) });
        }
        if self.status != f.status || self.text != f.status_text {
            self.status = f.status;
            self.text = f.status_text.clone();
        }
        match (self.in_game, in_game) {
            (false, true) => {
                let (place, world) = place_of(&f.whereabouts).unwrap_or_default();
                let traveling = matches!(f.whereabouts, Whereabouts::Traveling);
                out.push(Event { a: if traveling { "traveling".into() } else { place.clone() }, b: world.clone(), ..make(Kind::Online) }); // i18n: not shown (VRChat's own value)
                (self.place, self.world, self.since, self.left) = (place, world, now, None);
            }
            (true, false) => {
                let seconds = ((now - self.since) / 1000).max(0);
                out.push(Event { a: std::mem::take(&mut self.place), b: std::mem::take(&mut self.world), seconds, ..make(Kind::Offline) });
                (self.since, self.left) = (now, None);
            }
            (true, true) => {
                if is_at(&self.place, &f.whereabouts) {
                    self.left = None;
                    if let Whereabouts::World(p) = &f.whereabouts {
                        if self.world.is_empty() && !p.world_name.is_empty() {
                            self.world = p.world_name.clone();
                        }
                    }
                } else if matches!(f.whereabouts, Whereabouts::Traveling) {
                    self.left.get_or_insert(now);
                } else if let Some((place, world)) = place_of(&f.whereabouts) {
                    // The first place VRChat names after they came online has none before it (`was_a` empty).
                    let seconds = ((self.left.unwrap_or(now) - self.since) / 1000).max(0);
                    out.push(Event { a: place.clone(), b: world.clone(), was_a: std::mem::take(&mut self.place), seconds, ..make(Kind::Moved) });
                    (self.place, self.world, self.since, self.left) = (place, world, now, None);
                }
            }
            (false, false) => {}
        }
        self.in_game = in_game;
    }
}

/// Follows the friends list and says what changed in it. The caller gives it only lists that are signed in and live, and
/// [`reset`](Observer::reset)s it when the list stops being one.
#[derive(Default)]
pub struct Observer {
    account: String,
    people: HashMap<String, Person>,
    begun: bool,
    notices: HashSet<String>,
}

impl Observer {
    pub fn reset(&mut self) {
        self.people.clear();
        self.begun = false;
    }

    pub fn observe(&mut self, account: &str, list: &LauncherState, now: i64) -> Vec<Event> {
        let mut out = Vec::new();
        if self.account != account {
            *self = Observer { account: account.to_string(), ..Default::default() };
        }
        self.take_notices(list, &mut out);
        if list.everyone().next().is_none() {
            return out;
        }
        if !self.begun {
            self.people = list.everyone().map(|f| (f.id.clone(), Person::new(f, now))).collect();
            self.begun = true;
            return out;
        }
        let mut new = Vec::new();
        for f in list.everyone() {
            match self.people.get_mut(&f.id) {
                Some(p) => {
                    p.gone_since = None;
                    if p.only_listed {
                        // Who and where they are is known by now, or not yet: no news of theirs either way.
                        *p = Person { new_since: p.new_since, ..Person::new(f, now) };
                    } else {
                        p.update(f, now, &mut out);
                    }
                    if let Some(since) = p.new_since.filter(|since| !p.only_listed && now - since >= SETTLES_MS) {
                        p.new_since = None;
                        out.push(Event::new(&f.id, &p.name, since, Kind::Added));
                    }
                }
                None => new.push(f),
            }
        }
        let surely = new.len() <= AT_ONCE;
        for f in new {
            self.people.insert(f.id.clone(), Person { new_since: surely.then_some(now), ..Person::new(f, now) });
        }
        if self.people.len() > list.friends.len() + list.unnamed.len() {
            let here: HashSet<&str> = list.everyone().map(|f| f.id.as_str()).collect();
            let missing: Vec<String> = self.people.keys().filter(|id| !here.contains(id.as_str())).cloned().collect();
            if missing.len() > AT_ONCE {
                self.people.retain(|id, _| here.contains(id.as_str()));
            } else {
                for id in missing {
                    let Some(p) = self.people.get_mut(&id) else { continue };
                    let since = *p.gone_since.get_or_insert(now);
                    if now - since >= SETTLES_MS {
                        if p.new_since.is_none() {
                            out.push(Event::new(&id, &p.name, since, Kind::Removed));
                        }
                        self.people.remove(&id);
                    }
                }
            }
        }
        out
    }

    fn take_notices(&mut self, list: &LauncherState, out: &mut Vec<Event>) {
        for i in list.invites.iter().filter(|i| !i.id.is_empty() && !self.notices.contains(&i.id)) {
            let kind = match i.kind {
                InviteKind::Invite => Kind::Invite,
                InviteKind::Request => Kind::Request,
            };
            let (b, was_a) = i.place.as_ref().map(|p| (format!("{}:{}", p.world_id, p.instance_id), p.world_name.clone())).unwrap_or_default();
            out.push(Event { a: i.id.clone(), b, was_a, was_b: i.message.clone(), more: i.photo.clone().unwrap_or_default(), ..Event::new(&i.from_id, &i.from_name, i.received_at * 1000, kind) });
        }
        for b in list.boops.iter().filter(|b| !b.id.is_empty() && !self.notices.contains(&b.id)) {
            out.push(Event { a: b.id.clone(), b: b.emoji.clone().unwrap_or_default(), ..Event::new(&b.from_id, &b.from_name, b.received_at * 1000, Kind::Boop) });
        }
        self.notices.extend(out.iter().map(|e| e.a.clone()));
    }
}

/// Whether anything will ever read the journal of `conn`: a tool here takes it (`tool_on`), or device sync carries it to a computer where
/// one may. Nothing is written otherwise.
pub fn wanted(conn: &Connection, tool_on: bool) -> bool {
    tool_on || conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'device_stream')", [], |r| r.get(0)).unwrap_or(false) // i18n: not shown (SQL)
}

/// Writes `events`, each once. What is older than [`KEPT_MS`] goes, unless device sync keeps the store: it clears its own record with it.
pub fn keep(conn: &mut Connection, events: &[Event], now: i64) -> rusqlite::Result<usize> {
    let synced = wanted(conn, false);
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut written = 0;
    for e in events.iter().filter(|e| crate::vrchat_accounts::is_user_id(&e.user_id) && now - e.at < KEPT_MS) {
        let user = hs::user_idx(&tx, &e.user_id)?;
        written += tx
            .prepare_cached("INSERT OR IGNORE INTO friend_events (user_idx, at, kind, seconds, name, a, b, was_a, was_b, more) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)")? // i18n: not shown (SQL)
            .execute(params![user, e.at, e.kind as i64, e.seconds, e.name, e.a, e.b, e.was_a, e.was_b, e.more])?;
    }
    if !synced {
        tx.execute("DELETE FROM friend_events WHERE at < ?1", [now - KEPT_MS])?; // i18n: not shown (SQL)
    }
    tx.commit()?;
    Ok(written)
}

/// The newest row's number.
pub fn last(conn: &Connection) -> i64 {
    conn.query_row("SELECT coalesce(max(seq), 0) FROM friend_events", [], |r| r.get(0)).unwrap_or(0) // i18n: not shown (SQL)
}

/// The number before the first row that happened at `since` or later.
pub fn before(conn: &Connection, since: i64) -> rusqlite::Result<i64> {
    conn.query_row("SELECT coalesce((SELECT min(seq) - 1 FROM friend_events WHERE at >= ?1), (SELECT max(seq) FROM friend_events), 0)", [since], |r| r.get(0)) // i18n: not shown (SQL)
}

/// The rows after `seq`, in the order they came, `most` at most. A kind of a later version is left out (its number still counts).
pub fn after(conn: &Connection, seq: i64, most: usize) -> rusqlite::Result<Vec<(i64, Option<Event>)>> {
    conn.prepare_cached(&format!("{ROW} WHERE e.seq > ?1 ORDER BY e.seq LIMIT ?2"))?.query_map(params![seq, most as i64], event)?.collect() // i18n: not shown (SQL)
}

/// The next rows of `user_id` after `at` (`later`), or the last ones before it, the nearest first.
pub fn beside(conn: &Connection, user_id: &str, at: i64, later: bool) -> rusqlite::Result<Vec<Event>> {
    let Some(user) = hs::find_user(conn, user_id) else { return Ok(Vec::new()) };
    let (than, order) = if later { (">", "ASC") } else { ("<", "DESC") };
    conn.prepare_cached(&format!("{ROW} WHERE e.user_idx = ?1 AND e.at {than} ?2 ORDER BY e.at {order} LIMIT 60"))? // i18n: not shown (SQL)
        .query_map(params![user, at], event)?
        .filter_map(|r| r.map(|(_, e)| e).transpose())
        .collect()
}

const ROW: &str = "SELECT e.seq, u.vrc_id, e.name, e.at, e.kind, e.seconds, e.a, e.b, e.was_a, e.was_b, e.more FROM friend_events e JOIN users u ON u.id = e.user_idx"; // i18n: not shown (SQL)

fn event(r: &rusqlite::Row) -> rusqlite::Result<(i64, Option<Event>)> {
    let Some(kind) = Kind::from_number(r.get(4)?) else { return Ok((r.get(0)?, None)) };
    let event = Event {
        user_id: r.get(1)?,
        name: r.get(2)?,
        at: r.get(3)?,
        kind,
        seconds: r.get(5)?,
        a: r.get(6)?,
        b: r.get(7)?,
        was_a: r.get(8)?,
        was_b: r.get(9)?,
        more: r.get(10)?,
    };
    Ok((r.get(0)?, Some(event)))
}

/// Whether `user_id` has a row of `kind` between `from` and `to` (both included).
pub fn any(conn: &Connection, user_id: &str, kind: Kind, from: i64, to: i64) -> rusqlite::Result<bool> {
    let Some(user) = hs::find_user(conn, user_id) else { return Ok(false) };
    conn.prepare_cached("SELECT EXISTS(SELECT 1 FROM friend_events WHERE user_idx = ?1 AND kind = ?2 AND at BETWEEN ?3 AND ?4)")? // i18n: not shown (SQL)
        .query_row(params![user, kind as i64, from, to], |r| r.get(0))
}

#[cfg(test)]
#[path = "friend_journal_tests.rs"]
mod tests;
