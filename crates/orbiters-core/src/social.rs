//! Social (batch 1201 D): what passed between the person and each VRChat friend (boops, invites, invite requests with
//! their messages, friend alerts), kept on this computer for each VRChat account, and where people were: the places the
//! app saw a friend in, the instances it saw someone share with the person, and what VRCX's and VRCNext's own logs say
//! of both.
//!
//! The device link shares places, boops, alerts and video sightings for the same account.
//! Invite bodies, chat messages and pending requests stay local.

#[cfg(test)]
mod as_before;
mod journal;
pub mod shared;

pub use journal::{Writing, Written};

use crate::launcher::{InviteKind, LauncherState, Place, Whereabouts};
use journal::{Change, Unwritten};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Entries kept for one person (the newest).
pub const ENTRIES_KEPT: usize = 200;
const ALERT_WINDOW: u64 = 180;

/// A reminder about sending a request. Separate from VRChat's shorter send cooldown.
pub const REQUEST_REMINDER_SECS: i64 = 60 * 60;
/// Places kept for one person (the newest).
pub const PLACES_KEPT: usize = 60;
/// People kept with places or entries (those seen longest ago go first).
pub const PEOPLE_KEPT: usize = 3000;
/// VRChat's saved messages (what an invite or an invite request carries) hold this many characters at most.
pub const MESSAGE_MAX: usize = 64;
/// What a history reads from each app at most.
pub const HISTORY_MOST: usize = 80;

/// Who sent it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Way {
    /// From the friend to the person.
    In,
    /// From the person to the friend.
    Out,
}

/// What it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// A boop, with VRChat's emoji id when it had one.
    Boop { emoji: Option<String> },
    /// An invite to a place (its world's name, its location text `wrld_…:…`), with its message, and its picture when it
    /// carried one: VRChat's address of it (received), or the copy sent, kept on this computer (sent).
    Invite {
        world: String,
        location: String,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        photo: Option<String>,
    },
    /// An invite request, with its message and its picture as for [`Kind::Invite`].
    Request {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        photo: Option<String>,
    },
    /// A friend alert that fired (its words, as the alert said them).
    Alert { text: String },
    /// An Orbiters message (batch 1204, contracts `Docs/n4n0-messages.md`): text carried by Orbiters between two people who
    /// both run Orbiters - N4N0, end to end encrypted; its id is `orb-<op>` (the sender's id for it, the same on both sides).
    Message { text: String },
}

/// One thing in a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// VRChat's notification id for what came in; ours (`out-…`, `alert-…`) for the rest. Kept once.
    pub id: String,
    /// Unix seconds.
    pub at: i64,
    pub way: Way,
    pub kind: Kind,
}

/// A video a world's player played while someone was in the person's instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenVideo {
    /// Unix seconds: when it started.
    pub at: i64,
    pub url: String,
    /// The world's name.
    pub world: String,
    /// Seen in the app's own record of the room (`true`), or matched afterwards from the video history by world and time.
    pub exact: bool,
}

/// Videos kept for one person (the newest).
pub const VIDEOS_KEPT: usize = 60;
/// The same link again within this is the same showing.
const SAME_SHOWING: i64 = 3 * 3600;

/// Where a visit was learnt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seen {
    /// The friends list said they were there (this app saw it).
    List,
    /// They were in the person's own instance (this app read it in VRChat's log).
    Met,
    /// VRCX's logs.
    Vrcx,
    /// VRCX-0's logs.
    Vrcx0,
    /// VRCNext's logs.
    VrcNext,
    /// Those of a recorder that came after these.
    Other(crate::history_store::Source),
}

/// One place someone was in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    /// Unix seconds: when they were seen there first.
    pub at: i64,
    pub place: Place,
    /// The person was in the same instance.
    pub together: bool,
    pub seen: Seen,
}

/// What this computer keeps for one VRChat account: read as [`Kept`], changed only by its own methods, which note each change
/// for the journal ([`journal`]).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Log {
    kept: Kept,
    #[serde(skip)]
    unwritten: Unwritten,
}

impl std::ops::Deref for Log {
    type Target = Kept;
    fn deref(&self) -> &Kept {
        &self.kept
    }
}

impl PartialEq for Log {
    fn eq(&self, other: &Self) -> bool {
        self.kept == other.kept
    }
}

/// What a [`Log`] holds, as its file has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// The VRChat account (`usr_…`) it is for.
    pub account: String,
    /// Each person's conversation, oldest first.
    #[serde(default)]
    pub entries: BTreeMap<String, Vec<Entry>>,
    /// Successful requests still awaiting an invite or a meeting. Kept in this account's file across restarts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requested: BTreeMap<String, i64>,
    /// Each person's places, oldest first.
    #[serde(default)]
    pub places: BTreeMap<String, Vec<Visit>>,
    /// The names of people met who are no friends (the friends list names the others).
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    /// Each person's videos seen together, oldest first.
    #[serde(default)]
    pub videos: BTreeMap<String, Vec<SeenVideo>>,
    /// The people whose Orbiters messages are muted on this computer (batch 1204): nothing of theirs is kept or notified.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub muted: std::collections::BTreeSet<String>,
    /// Each conversation's newest entry the person saw (Unix seconds): what came in after it is unread.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub read: BTreeMap<String, i64>,
}

impl Log {
    pub fn new(account: &str) -> Self {
        Self { kept: Kept { account: account.into(), ..Default::default() }, unwritten: Default::default() }
    }

    /// Adds `entry` to `person`'s conversation, once (by its id); false when it was there.
    pub fn add(&mut self, person: &str, entry: Entry) -> bool {
        let added = self.kept.add(person, &entry);
        if added {
            self.unwritten.note(Change::Entry(person.into(), entry));
            self.trim();
        }
        added
    }

    /// Keep nearby sightings together until a different instance or a long gap.
    pub fn saw(&mut self, person: &str, visit: Visit) -> bool {
        self.merge_visit(person, visit)
    }

    pub fn merge_visit(&mut self, person: &str, visit: Visit) -> bool {
        let changed = self.kept.merge_visit(person, &visit);
        if changed {
            self.unwritten.note(Change::Visit(person.into(), visit));
            self.trim();
        }
        changed
    }

    /// Sort the entire incoming batch before grouping. An intervening place
    /// later in the batch can distinguish a return already seen locally.
    pub fn merge_visits(&mut self, person: &str, incoming: Vec<Visit>) -> bool {
        let changed = self.kept.merge_visits(person, incoming.clone());
        if changed {
            self.unwritten.note(Change::Visits(person.into(), incoming));
            self.trim();
        }
        changed
    }

    /// Notes that `person` was in the room while `video` played: false when it is the same showing already kept.
    pub fn watched(&mut self, person: &str, video: SeenVideo) -> bool {
        let added = self.kept.watched(person, &video);
        if added {
            self.unwritten.note(Change::Video(person.into(), video));
        }
        added
    }

    /// Keeps `person`'s name: false when it was this one.
    pub fn name(&mut self, person: &str, name: &str) -> bool {
        if self.names.get(person).is_some_and(|n| n == name) {
            return false;
        }
        self.kept.names.insert(person.into(), name.into());
        self.unwritten.note(Change::Name(person.into(), name.into()));
        true
    }

    /// Lets go of the requests that no longer wait for an answer, by `waits` (the person, when it was sent): false when all do.
    pub fn settle_requests(&mut self, waits: impl Fn(&str, i64) -> bool) -> bool {
        let settled: Vec<String> = self.requested.iter().filter(|(p, at)| !waits(p, **at)).map(|(p, _)| p.clone()).collect();
        if settled.is_empty() {
            return false;
        }
        settled.iter().for_each(|p| _ = self.kept.requested.remove(p));
        self.unwritten.note(Change::Settled(settled));
        true
    }

    /// Mutes `person`'s Orbiters messages, or takes that back: false when it was so.
    pub fn mute(&mut self, person: &str, on: bool) -> bool {
        let changed = self.kept.mute(person, on);
        if changed {
            self.unwritten.note(Change::Muted(person.into(), on));
        }
        changed
    }

    /// Marks `person`'s conversation as seen up to its newest entry: false when nothing changed.
    pub fn mark_read(&mut self, person: &str) -> bool {
        let Some(newest) = self.entries.get(person).and_then(|l| l.last()).map(|e| e.at) else { return false };
        if self.read.get(person).is_some_and(|&at| at >= newest) {
            return false;
        }
        self.kept.read.insert(person.to_string(), newest);
        self.unwritten.note(Change::Read(person.into(), newest));
        true
    }

    /// Keeps [`PEOPLE_KEPT`] people: those whose newest entry or place is oldest go first.
    fn trim(&mut self) {
        let gone = self.kept.too_many();
        if !gone.is_empty() {
            self.kept.forget(&gone);
            self.unwritten.note(Change::Gone(gone));
        }
    }
}

// What changes a log, the same from [`Log`]'s methods and from its journal. Private: only those note what they do.
impl Kept {
    fn add(&mut self, person: &str, entry: &Entry) -> bool {
        if !crate::vrchat_accounts::is_user_id(person) {
            return false;
        }
        let list = self.entries.entry(person.into()).or_default();
        if list.iter().any(|e| match (&e.kind, &entry.kind) {
            (Kind::Alert { text: a }, Kind::Alert { text: b }) => a == b && e.at.abs_diff(entry.at) <= ALERT_WINDOW,
            _ => e.id == entry.id,
        }) {
            return false;
        }
        match (&entry.way, &entry.kind) {
            (Way::Out, Kind::Request { .. }) => {
                self.requested.insert(person.into(), entry.at);
            }
            (Way::In, Kind::Invite { .. }) if self.requested.get(person).is_some_and(|at| entry.at >= *at) => {
                self.requested.remove(person);
            }
            _ => {}
        }
        let at = list.partition_point(|e| e.at <= entry.at);
        list.insert(at, entry.clone());
        if list.len() > ENTRIES_KEPT {
            list.drain(..list.len() - ENTRIES_KEPT);
        }
        true
    }

    fn merge_visit(&mut self, person: &str, visit: &Visit) -> bool {
        if !crate::vrchat_accounts::is_user_id(person) {
            return false;
        }
        let list = self.places.entry(person.to_string()).or_default();
        let i = list.partition_point(|v| v.at <= visit.at);
        let end = (i + 1).min(list.len());
        for prior in &mut list[i.saturating_sub(1)..end] {
            if same_visit(prior, visit) {
                return combine_visit(prior, visit);
            }
        }
        if i == 0 && list.len() >= PLACES_KEPT {
            return false;
        }
        list.insert(i, visit.clone());
        if list.len() > PLACES_KEPT {
            list.remove(0);
        }
        true
    }

    fn merge_visits(&mut self, person: &str, incoming: Vec<Visit>) -> bool {
        if incoming.is_empty() || !crate::vrchat_accounts::is_user_id(person) {
            return false;
        }
        let list = self.places.entry(person.to_owned()).or_default();
        let mut merged = history(list, incoming, PLACES_KEPT);
        merged.reverse();
        if *list == merged {
            return false;
        }
        *list = merged;
        true
    }

    fn watched(&mut self, person: &str, video: &SeenVideo) -> bool {
        if !crate::vrchat_accounts::is_user_id(person) || video.url.is_empty() {
            return false;
        }
        let list = self.videos.entry(person.into()).or_default();
        if list.iter().any(|v| v.url == video.url && v.at.abs_diff(video.at) < SAME_SHOWING as u64) {
            return false;
        }
        list.push(video.clone());
        list.sort_by_key(|v| v.at);
        if list.len() > VIDEOS_KEPT {
            list.drain(..list.len() - VIDEOS_KEPT);
        }
        true
    }

    /// The Orbiters messages from each person newer than what the person saw of that conversation.
    pub fn unread(&self) -> BTreeMap<String, usize> {
        self.entries
            .iter()
            .filter_map(|(p, list)| {
                let seen = self.read.get(p).copied().unwrap_or(i64::MIN);
                let n = list.iter().filter(|e| e.way == Way::In && e.at > seen && matches!(e.kind, Kind::Message { .. })).count();
                (n > 0).then(|| (p.clone(), n))
            })
            .collect()
    }

    fn mute(&mut self, person: &str, on: bool) -> bool {
        if on {
            self.muted.insert(person.into())
        } else {
            self.muted.remove(person)
        }
    }

    /// The people of the log by the time of their newest entry, newest first.
    pub fn recent(&self) -> Vec<(&str, i64)> {
        let mut out: Vec<(&str, i64)> = self.entries.iter().filter_map(|(p, e)| Some((p.as_str(), e.last()?.at))).collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        out
    }

    /// The people past [`PEOPLE_KEPT`]: those whose newest entry or place is oldest.
    fn too_many(&self) -> Vec<String> {
        let people = self.entries.len().max(self.places.len());
        if people <= PEOPLE_KEPT {
            return Vec::new();
        }
        let mut last: BTreeMap<&str, i64> = BTreeMap::new();
        for (p, e) in &self.entries {
            last.insert(p, e.last().map_or(0, |e| e.at));
        }
        for (p, v) in &self.places {
            let at = v.last().map_or(0, |v| v.at);
            let slot = last.entry(p).or_insert(at);
            *slot = (*slot).max(at);
        }
        let mut order: Vec<(&str, i64)> = last.into_iter().collect();
        order.sort_by_key(|(_, at)| *at);
        let extra = order.len().saturating_sub(PEOPLE_KEPT);
        order.into_iter().take(extra).map(|(p, _)| p.to_string()).collect()
    }

    fn forget(&mut self, people: &[String]) {
        for p in people {
            self.entries.remove(p);
            self.places.remove(p);
            self.names.remove(p);
            self.videos.remove(p);
            self.read.remove(p);
        }
    }

    /// Merges what older builds kept twice: false when there was nothing to.
    fn tidy(&mut self) -> bool {
        let mut changed = false;
        for list in self.places.values_mut() {
            // As `history` leaves a list: in its order, no two neighbours one visit, not too many.
            let key = |v: &Visit| (v.at, v.place.world_id.clone(), v.place.instance_id.clone());
            if list.len() <= PLACES_KEPT && list.windows(2).all(|w| (w[0].at < w[1].at || key(&w[0]) <= key(&w[1])) && !same_visit(&w[0], &w[1])) {
                continue;
            }
            *list = history(&[], std::mem::take(list), PLACES_KEPT);
            list.reverse();
            changed = true;
        }
        for list in self.entries.values_mut() {
            let mut alerts = BTreeMap::<String, i64>::new();
            let before = list.len();
            list.retain(|entry| {
                if let Kind::Alert { text } = &entry.kind {
                    if alerts.get(text).is_some_and(|at| at.abs_diff(entry.at) <= ALERT_WINDOW) {
                        return false;
                    }
                    alerts.insert(text.clone(), entry.at);
                }
                true
            });
            changed |= list.len() != before;
        }
        changed
    }
}

/// The same instance of the same world (its kind and region are part of the instance's id).
pub fn same_instance(a: &Place, b: &Place) -> bool {
    a.world_id == b.world_id && a.instance_id == b.instance_id
}

/// The invites, invite requests and boops the friends list holds, as entries of their senders' conversations.
pub fn received(state: &LauncherState) -> Vec<(String, Entry)> {
    let mut out = Vec::new();
    for i in &state.invites {
        let kind = match i.kind {
            InviteKind::Invite => {
                let (world, location) = i.place.as_ref().map_or_else(Default::default, |p| (p.world_name.clone(), format!("{}:{}", p.world_id, p.instance_id)));
                Kind::Invite { world, location, message: i.message.clone(), photo: i.photo.clone() }
            }
            InviteKind::Request => Kind::Request { message: i.message.clone(), photo: i.photo.clone() },
        };
        out.push((i.from_id.clone(), Entry { id: i.id.clone(), at: i.received_at, way: Way::In, kind }));
    }
    for b in &state.boops {
        out.push((b.from_id.clone(), Entry { id: b.id.clone(), at: b.received_at, way: Way::In, kind: Kind::Boop { emoji: b.emoji.clone() } }));
    }
    out
}

/// The friends the list shows in a world's instance now, as visits seen at `now`.
pub fn places(state: &LauncherState, now: i64) -> Vec<(String, Visit)> {
    state
        .friends
        .iter()
        .filter_map(|f| match &f.whereabouts {
            Whereabouts::World(place) => Some((f.id.clone(), Visit { at: now, place: place.clone(), together: false, seen: Seen::List })),
            _ => None,
        })
        .collect()
}

/// The people VRChat's log says are in the person's own instance (`players`, by user id; the local player `me` left out),
/// as visits together at `now`.
pub fn met(players: &BTreeMap<String, String>, world_id: &str, world_name: &str, instance: &str, me: Option<&str>, now: i64) -> Vec<(String, String, Visit)> {
    let Some(place) = crate::launcher_feed::place(&format!("{world_id}:{instance}"), world_name) else { return Vec::new() };
    players
        .iter()
        .filter(|(id, _)| crate::vrchat_accounts::is_user_id(id) && Some(id.as_str()) != me)
        .map(|(id, name)| (id.clone(), name.clone(), Visit { at: now, place: place.clone(), together: true, seen: Seen::Met }))
        .collect()
}

pub(crate) fn same_visit(a: &Visit, b: &Visit) -> bool {
    a.at.abs_diff(b.at) <= 4 * 3600 && same_instance(&a.place, &b.place)
}

pub(crate) fn combine_visit(kept: &mut Visit, v: &Visit) -> bool {
    let changed = v.at < kept.at || (v.together && !kept.together) || (kept.place.world_name.is_empty() && !v.place.world_name.is_empty());
    kept.at = kept.at.min(v.at);
    kept.together |= v.together;
    if kept.place.world_name.is_empty() {
        kept.place.world_name.clone_from(&v.place.world_name);
    }
    changed
}

/// Sort before combining so that a stop elsewhere separates two visits to the same instance.
pub fn history(own: &[Visit], mut others: Vec<Visit>, most: usize) -> Vec<Visit> {
    others.extend_from_slice(own);
    others.sort_by(|a, b| (a.at, &a.place.world_id, &a.place.instance_id).cmp(&(b.at, &b.place.world_id, &b.place.instance_id)));
    let mut all: Vec<Visit> = Vec::new();
    // Walk newest first as the SQL reader does. combine_visit keeps the
    // earlier timestamp, so each gap is measured between adjacent sightings.
    for v in others.into_iter().rev() {
        if let Some(last) = all.last_mut().filter(|last| same_visit(last, &v)) {
            combine_visit(last, &v);
        } else {
            all.push(v);
        }
    }
    all.truncate(most);
    all
}

fn visit_of(at: &str, location: &str, world: &str, together: bool, seen: Seen) -> Option<Visit> {
    let at = crate::launcher_feed::seconds(at)?;
    let place = crate::launcher_feed::place(location, world)?;
    Some(Visit { at, place, together, seen })
}

/// What VRCX's logs say of `person` for the account whose tables start with `prefix`: the places its friends feed saw them
/// go to, and the instances they joined while the person was there (`gamelog_join_leave`), the newest `most` of each.
pub fn vrcx_history(db: &rusqlite::Connection, prefix: &str, person: &str, most: usize) -> Vec<Visit> {
    vrcx_history_for(db, None, prefix, person, most, Seen::Vrcx)
}

/// [`vrcx_history`] for VRCX or VRCX-0 (`seen`), scoping `gamelog_join_leave` by `owner_id` when VRCX-0's `owners` table
/// and `owner_id` column exist.
pub fn vrcx_history_for(db: &rusqlite::Connection, account: Option<&str>, prefix: &str, person: &str, most: usize, seen: Seen) -> Vec<Visit> {
    let mut out = Vec::new();
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
    let gps = format!("SELECT created_at, location, world_name FROM \"{prefix}_feed_gps\" WHERE user_id = ?1 ORDER BY id DESC LIMIT ?2"); // i18n: not shown (SQL)
    if let Ok(mut q) = db.prepare(&gps) {
        if let Ok(rows) = q.query_map(rusqlite::params![person, most as i64], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?))) {
            out.extend(rows.flatten().filter_map(|(at, location, world)| visit_of(&at, &location, &world, false, seen)));
        }
    }
    let owner_filter = if let Some(acct) = account.filter(|_| crate::vrchat_accounts::table_has_column(db, "gamelog_join_leave", "owner_id")) {
        match crate::vrchat_accounts::vrcx_owner_row_id(db, acct) {
            Some(id) => format!(" AND j.owner_id IN (0, {id})"), // i18n: not shown (SQL)
            None => " AND j.owner_id = 0".to_string(), // i18n: not shown (SQL)
        }
    } else {
        String::new()
    };
    let joins = format!("SELECT j.created_at, j.location, COALESCE((SELECT l.world_name FROM gamelog_location l WHERE l.location = j.location ORDER BY l.id DESC LIMIT 1), '') FROM gamelog_join_leave j WHERE j.user_id = ?1 AND j.type = 'OnPlayerJoined'{owner_filter} ORDER BY j.id DESC LIMIT ?2"); // i18n: not shown (SQL)
    if let Ok(mut q) = db.prepare(&joins) {
        if let Ok(rows) = q.query_map(rusqlite::params![person, most as i64], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?))) {
            out.extend(rows.flatten().filter_map(|(at, location, world)| visit_of(&at, &location, &world, true, seen)));
        }
    }
    out
}

/// What VRCNext's log says of `person`: the places it saw them go to (`friend_events` of type `friend_gps`).
pub fn vrcnext_history(db: &rusqlite::Connection, person: &str, most: usize) -> Vec<Visit> {
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
    let sql = "SELECT timestamp, location, world_name FROM friend_events WHERE friend_id = ?1 AND type = 'friend_gps' ORDER BY timestamp DESC LIMIT ?2"; // i18n: not shown (SQL)
    let Ok(mut q) = db.prepare(sql) else { return Vec::new() };
    let Ok(rows) = q.query_map(rusqlite::params![person, most as i64], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?))) else { return Vec::new() };
    rows.flatten().filter_map(|(at, location, world)| visit_of(&at, &location, &world, false, Seen::VrcNext)).collect()
}

/// Every person's places in VRCX's or VRCX-0's logs for the account whose tables start with `prefix` (Home's import,
/// batch 1214): [`vrcx_history_for`] for everyone at once, with no limit.
pub fn vrcx_places_all(db: &rusqlite::Connection, account: Option<&str>, prefix: &str, seen: Seen) -> Vec<(String, Visit)> {
    let mut out = Vec::new();
    if !prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
        return out;
    }
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
    let gps = format!("SELECT user_id, created_at, location, world_name FROM \"{prefix}_feed_gps\""); // i18n: not shown (SQL)
    if let Ok(mut q) = db.prepare(&gps) {
        if let Ok(rows) = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?))) {
            out.extend(rows.flatten().filter_map(|(who, at, location, world)| Some((who, visit_of(&at, &location, &world, false, seen)?))));
        }
    }
    // A world's name by instance: the newest the location log has (the per-person read asks it row by row).
    let mut names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Ok(mut q) = db.prepare("SELECT location, world_name FROM gamelog_location ORDER BY id") { // i18n: not shown (SQL)
        if let Ok(rows) = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?))) {
            names.extend(rows.flatten());
        }
    }
    let owner_filter = if let Some(acct) = account.filter(|_| crate::vrchat_accounts::table_has_column(db, "gamelog_join_leave", "owner_id")) {
        match crate::vrchat_accounts::vrcx_owner_row_id(db, acct) {
            Some(id) => format!(" AND owner_id IN (0, {id})"), // i18n: not shown (SQL)
            None => " AND owner_id = 0".to_string(),           // i18n: not shown (SQL)
        }
    } else {
        String::new()
    };
    let joins = format!("SELECT user_id, created_at, location FROM gamelog_join_leave WHERE type = 'OnPlayerJoined'{owner_filter}"); // i18n: not shown (SQL)
    if let Ok(mut q) = db.prepare(&joins) {
        if let Ok(rows) = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?))) {
            for (who, at, location) in rows.flatten() {
                let world = names.get(&location).map_or("", String::as_str);
                if let Some(v) = visit_of(&at, &location, world, true, seen) {
                    out.push((who, v));
                }
            }
        }
    }
    out
}

/// Every person's places in VRCNext's log (Home's import): [`vrcnext_history`] for everyone at once.
pub fn vrcnext_places_all(db: &rusqlite::Connection) -> Vec<(String, Visit)> {
    let text = |r: &rusqlite::Row, i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
    let sql = "SELECT friend_id, timestamp, location, world_name FROM friend_events WHERE type = 'friend_gps'"; // i18n: not shown (SQL)
    let Ok(mut q) = db.prepare(sql) else { return Vec::new() };
    let Ok(rows) = q.query_map([], |r| Ok((text(r, 0)?, text(r, 1)?, text(r, 2)?, text(r, 3)?))) else { return Vec::new() };
    rows.flatten().filter_map(|(who, at, location, world)| Some((who, visit_of(&at, &location, &world, false, Seen::VrcNext)?))).collect()
}

/// The videos seen together with someone: what the app saw in the room, and the video history's plays in a world and at a
/// time where a visit together was (`together`: those visits; a play counts when it started or last played within three
/// hours after one began). Newest first, the same showing once.
pub fn videos_together(kept: &[SeenVideo], together: &[Visit], played: &[crate::video_history::Played]) -> Vec<SeenVideo> {
    let mut out: Vec<SeenVideo> = kept.to_vec();
    for p in played {
        let Some(world) = p.world_id.as_deref() else { continue };
        for v in together.iter().filter(|v| v.together && v.place.world_id == world) {
            let start = v.at;
            let hit = [p.first as i64, p.last as i64].into_iter().find(|t| *t >= start - 60 && *t <= start + SAME_SHOWING);
            if let Some(at) = hit {
                if !out.iter().any(|o| o.url == p.url && (o.at - at).abs() < SAME_SHOWING) {
                    out.push(SeenVideo { at, url: p.url.clone(), world: p.world.clone().unwrap_or_else(|| v.place.world_name.clone()), exact: false });
                }
                break;
            }
        }
    }
    out.sort_by(|a, b| b.at.cmp(&a.at));
    out
}

/// Which of VRCX, VRCX-0 and VRCNext a history was read from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    pub vrcx: bool,
    #[serde(default)]
    pub vrcx0: bool,
    pub vrcnext: bool,
    /// The recorders after those: a bit each, by its number.
    #[serde(default)]
    pub others: u32,
}

/// What VRCX-0, VRCX and VRCNext on this computer say of `person` for `account` (VRCX/VRCX-0's tables of that account;
/// VRCNext's log when VRCNext names that account or none). Read only; nothing when none is there.
pub fn local_history(account: &str, person: &str) -> (Vec<Visit>, Read) {
    let mut out = Vec::new();
    let mut read = Read::default();
    use crate::history_store::Source as Stored;
    let prefix = crate::vrchat_accounts::vrcx_table_prefix(account);
    // A recorder imported into the account's own history (batch 1214) is read from there, never from its database again.
    let store = crate::history_import::reader(account);
    let imported = |s: Stored| store.as_ref().filter(|c| crate::history_import::imported(c, s).is_some());
    // What N4N0 saw by itself, kept in full there (the Social file keeps the last ones; batch 1214 step 3).
    if let Some(conn) = store.as_ref() {
        out.extend(crate::history_import::stored_visits(conn, None, person, HISTORY_MOST));
        for v in &out {
            match v.seen {
                Seen::Vrcx => read.vrcx = true,
                Seen::Vrcx0 => read.vrcx0 = true,
                Seen::VrcNext => read.vrcnext = true,
                Seen::Other(s) => read.others |= 1 << s as i64,
                _ => {}
            }
        }
    }
    for (variant, path) in crate::vrchat_accounts::vrcx_dbs() {
        let stored = variant.stored();
        let seen = crate::history_import::seen_of(stored);
        let visits = if imported(stored).is_some() {
            Vec::new()
        } else if let Some(db) = crate::vrchat_accounts::open(&path) {
            vrcx_history_for(&db, Some(account), &prefix, person, HISTORY_MOST, seen)
        } else {
            continue;
        };
        match seen {
            Seen::Vrcx0 => read.vrcx0 = true,
            Seen::Other(s) => read.others |= 1 << s as i64,
            _ => read.vrcx = true,
        }
        out.extend(visits);
    }
    if let Some(dir) = crate::vrchat_accounts::vrcnext_dir() {
        let theirs = crate::vrchat_accounts::vrcnext_account(&dir);
        if theirs.as_deref().is_none_or(|a| a == account) {
            if imported(Stored::Vrcnext).is_some() {
                read.vrcnext = true;
            } else if let Some(db) = crate::vrchat_accounts::open(&dir.join("VRCNData.db")) {
                out.extend(vrcnext_history(&db, person, HISTORY_MOST));
                read.vrcnext = true;
            }
        }
    }
    (out, read)
}

/// Where an account's log is kept: one file an account, named by a digest of its id.
pub fn file(account: &str) -> PathBuf {
    file_in(&crate::paths::config_dir(), account)
}

pub fn file_in(dir: &Path, account: &str) -> PathBuf {
    dir.join("social").join(format!("{}.json", crate::vrchat_accounts::friend_hash(account)))
}

/// The file beside [`file`]'s that holds what is newer than it ([`journal`]).
pub fn journal_file(path: &Path) -> PathBuf {
    journal::file_of(path)
}

/// The account's log as kept (a new one when none is, or it cannot be read).
pub fn load(path: &Path, account: &str) -> Log {
    let before = journal::stamp(path);
    let Ok(bytes) = std::fs::read(path) else { return Log::new(account) };
    match serde_json::from_slice::<Kept>(&bytes) {
        Ok(mut kept) if kept.account == account => {
            let base = journal::replay(path, before, &bytes, &mut kept);
            // Merged after the journal, as after the whole file it stands for. The journal's lines were made on what the file
            // says, not on what was merged: they go on only when nothing was.
            let tidied = kept.tidy();
            Log { kept, unwritten: Unwritten::of(base.filter(|_| !tidied)) }
        }
        Ok(_) => Log::new(account),
        Err(_) => {
            // Written by a newer build (or damaged): set aside whole, never written over by the next save (review 1204 #6).
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let aside = path.with_extension(format!("unreadable-{stamp}.json"));
            if let Err(e) = std::fs::rename(path, &aside) {
                crate::log_warn!("social: {path} could not be set aside ({e})", path = path.display(), e = e); // i18n: not shown (the log)
            }
            let _ = std::fs::rename(journal::file_of(path), aside.with_extension("journal"));
            Log::new(account)
        }
    }
}

/// Writes the log whole or not at all. The app writes what is new instead ([`Log::writing`]).
pub fn save(path: &Path, log: &Log) -> std::io::Result<()> {
    journal::write_whole(path, &log.kept).map(drop)
}

/// A message cut to what VRChat's saved messages hold, its ends trimmed.
pub fn message(text: &str) -> String {
    text.trim().chars().take(MESSAGE_MAX).collect::<String>().trim_end().to_string()
}

/// Duration (seconds) a "Want to play with you" state stays at full brightness (7 days).
pub const PLAY_INTENT_FULL_SECS: i64 = 7 * 86_400;
/// Duration (seconds) it fades linearly from full brightness to 0 after the first week (30 days).
pub const PLAY_INTENT_FADE_SECS: i64 = 30 * 86_400;
/// Total lifetime (seconds) before a "Want to play with you" state completely disappears (37 days).
pub const PLAY_INTENT_TOTAL_SECS: i64 = PLAY_INTENT_FULL_SECS + PLAY_INTENT_FADE_SECS;

/// Visual stage of a "Want to play with you" intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayIntentStage {
    /// Not active or completely expired (37+ days since last click).
    Off,
    /// Full brightness & glowing activation (0..=7 days since last click).
    Full,
    /// Linearly fading away (7..37 days since last click).
    Fading,
}

/// Brightness in `0.0..=1.0` for a "Want to play with you" intent set at `set_at` (Unix seconds) viewed at `now`:
/// - `1.0` for the first 7 days (`elapsed <= 7d`, including clock skew where `set_at > now`);
/// - linear fade from `1.0` down to `0.0` across the next 30 days (`7d < elapsed < 37d`);
/// - `0.0` once 37 days have elapsed (`elapsed >= 37d`).
pub fn play_intent_brightness(set_at: i64, now: i64) -> f32 {
    let elapsed = now.saturating_sub(set_at);
    if elapsed <= PLAY_INTENT_FULL_SECS {
        return 1.0;
    }
    let fade_elapsed = elapsed - PLAY_INTENT_FULL_SECS;
    if fade_elapsed >= PLAY_INTENT_FADE_SECS {
        return 0.0;
    }
    (1.0 - (fade_elapsed as f64 / PLAY_INTENT_FADE_SECS as f64)).clamp(0.0, 1.0) as f32
}

/// Stage corresponding to `set_at` at `now`.
pub fn play_intent_stage(set_at: Option<i64>, now: i64) -> (PlayIntentStage, f32) {
    let Some(at) = set_at else {
        return (PlayIntentStage::Off, 0.0);
    };
    let b = play_intent_brightness(at, now);
    if b <= 0.0 {
        (PlayIntentStage::Off, 0.0)
    } else if now.saturating_sub(at) <= PLAY_INTENT_FULL_SECS {
        (PlayIntentStage::Full, 1.0)
    } else {
        (PlayIntentStage::Fading, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::{Boop, Friend, Invite};

    #[test]
    fn orbiters_messages_newer_than_what_was_seen_are_unread() {
        let mut log = Log::new(ME);
        let msg = |id: &str, at: i64, way: Way| Entry { id: id.into(), at, way, kind: Kind::Message { text: "hi".into() } };
        assert!(log.add(A, msg("orb-1", 10, Way::In)));
        assert!(log.add(A, msg("orb-2", 20, Way::In)));
        assert!(log.add(A, msg("orb-3", 25, Way::Out)));
        assert!(log.add(A, Entry { id: "not_1".into(), at: 30, way: Way::In, kind: Kind::Boop { emoji: None } }));
        assert_eq!(log.unread().get(A), Some(&2), "only messages in, not boops or the person's own");
        assert!(log.mark_read(A));
        assert!(!log.mark_read(A), "nothing new");
        assert!(log.unread().is_empty());
        assert!(log.add(A, msg("orb-4", 40, Way::In)));
        assert_eq!(log.unread().get(A), Some(&1));
        // Kept as written, read back the same (an older file without these fields reads as none).
        let back: Log = serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap();
        assert_eq!(back, log);
        let old: Log = serde_json::from_str(&format!("{{\"account\":\"{ME}\"}}")).unwrap();
        assert!(old.muted.is_empty() && old.read.is_empty());
    }

    const A: &str = "usr_aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const B: &str = "usr_bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";
    const ME: &str = "usr_cccccccc-cccc-cccc-cccc-cccccccccccc";
    const LOC: &str = "wrld_11111111-1111-1111-1111-111111111111:12345~hidden(usr_cccccccc-cccc-cccc-cccc-cccccccccccc)~region(eu)";
    const LOC2: &str = "wrld_22222222-2222-2222-2222-222222222222:777~region(us)";

    fn place(location: &str, name: &str) -> Place {
        crate::launcher_feed::place(location, name).unwrap()
    }

    fn boop(id: &str, at: i64) -> Entry {
        Entry { id: id.into(), at, way: Way::In, kind: Kind::Boop { emoji: None } }
    }

    #[test]
    fn an_entry_is_kept_once_in_time_order() {
        let mut log = Log::new(ME);
        assert!(log.add(A, boop("n2", 20)));
        assert!(log.add(A, boop("n1", 10)));
        assert!(!log.add(A, boop("n2", 20)), "the same notification twice");
        assert!(!log.add("not a person", boop("n3", 30)));
        let ids: Vec<&str> = log.entries[A].iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["n1", "n2"]);
        for i in 0..(ENTRIES_KEPT + 5) {
            log.add(B, boop(&format!("b{i}"), 100 + i as i64));
        }
        assert_eq!(log.entries[B].len(), ENTRIES_KEPT);
        assert_eq!(log.entries[B][0].id, "b5", "the oldest go first");
        assert_eq!(log.recent()[0].0, B);
    }

    #[test]
    fn a_stay_is_one_visit_and_meeting_there_makes_it_together() {
        let mut log = Log::new(ME);
        let seen = Visit { at: 10, place: place(LOC, "Lounge"), together: false, seen: Seen::List };
        assert!(log.saw(A, seen.clone()));
        assert!(!log.saw(A, Visit { at: 20, ..seen.clone() }), "still there");
        assert!(log.saw(A, Visit { at: 30, together: true, seen: Seen::Met, ..seen.clone() }), "met there");
        assert_eq!(log.places[A].len(), 1);
        assert!(log.places[A][0].together);
        assert!(log.saw(A, Visit { at: 40, place: place(LOC2, "Cafe"), together: false, seen: Seen::List }));
        assert!(log.saw(A, Visit { at: 50, ..seen }), "back: a new visit");
        assert_eq!(log.places[A].len(), 3);
    }

    #[test]
    fn the_list_s_invites_and_boops_become_their_senders_entries() {
        let mut state = LauncherState::default();
        state.invites.push(Invite { id: "not_1".into(), kind: InviteKind::Invite, from_id: A.into(), from_name: "Nova".into(), from_icon: String::new(), place: Some(place(LOC, "Lounge")), message: "come!".into(), received_at: 5, photo: None });
        state.invites.push(Invite { id: "not_2".into(), kind: InviteKind::Request, from_id: B.into(), from_name: "Kite".into(), from_icon: String::new(), place: None, message: "can I?".into(), received_at: 6, photo: None });
        state.boops.push(Boop { id: "not_3".into(), from_id: A.into(), from_name: "Nova".into(), from_icon: String::new(), emoji: Some("default_wave".into()), received_at: 7 });
        let got = received(&state);
        assert_eq!(got.len(), 3);
        assert!(matches!(&got[0].1.kind, Kind::Invite { world, message, location, .. } if world == "Lounge" && message == "come!" && location.starts_with("wrld_1")));
        assert_eq!(got[1].0, B);
        assert!(matches!(&got[1].1.kind, Kind::Request { message, photo: None } if message == "can I?"));
        assert!(matches!(&got[2].1.kind, Kind::Boop { emoji: Some(e) } if e == "default_wave"));
        state.friends.push(Friend { id: A.into(), whereabouts: Whereabouts::World(place(LOC, "Lounge")), ..Default::default() });
        state.friends.push(Friend { id: B.into(), whereabouts: Whereabouts::Private, ..Default::default() });
        let seen = places(&state, 99);
        assert_eq!(seen.len(), 1, "a private place says nothing of where");
        assert_eq!(seen[0].1.at, 99);
    }

    #[test]
    fn people_in_the_room_are_met_but_the_person_is_not() {
        let players: BTreeMap<String, String> = [(A.to_string(), "Nova".to_string()), (ME.to_string(), "Me".to_string()), ("name:Ghost".to_string(), "Ghost".to_string())].into();
        let (world, instance) = LOC.split_once(':').unwrap();
        let got = met(&players, world, "Lounge", instance, Some(ME), 50);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].0.as_str(), got[0].1.as_str()), (A, "Nova"));
        assert!(got[0].2.together);
    }

    #[test]
    fn apps_logs_join_what_was_kept_without_counting_a_visit_twice() {
        let kept = vec![Visit { at: 1_000, place: place(LOC, ""), together: false, seen: Seen::List }];
        let others = vec![
            Visit { at: 1_200, place: place(LOC, "Lounge"), together: true, seen: Seen::Vrcx },
            Visit { at: 5_000, place: place(LOC2, "Cafe"), together: false, seen: Seen::VrcNext },
            Visit { at: 9_000, place: place(LOC, "Lounge"), together: false, seen: Seen::Vrcx },
        ];
        let h = history(&kept, others, 10);
        assert_eq!(h.len(), 3);
        assert_eq!(h[0].at, 9_000, "newest first");
        assert_eq!(h[2].at, 1_000);
        assert!(h[2].together, "VRCX saw them join the person there");
        assert_eq!(h[2].place.world_name, "Lounge", "the name comes from the app");
        assert_eq!(history(&kept, Vec::new(), 0).len(), 0);
    }

    #[test]
    fn vrcx_s_feed_and_game_log_give_places_and_meetings() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let p = crate::vrchat_accounts::vrcx_table_prefix(ME);
        db.execute_batch(&format!(
            "CREATE TABLE \"{p}_feed_gps\" (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, display_name TEXT, location TEXT, world_name TEXT, previous_location TEXT, time INTEGER, group_name TEXT);
             CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER);
             CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, location TEXT, world_id TEXT, world_name TEXT, time INTEGER, group_name TEXT);"
        ))
        .unwrap();
        db.execute(&format!("INSERT INTO \"{p}_feed_gps\" (created_at, user_id, location, world_name) VALUES ('2026-11-30T10:00:00Z', ?1, ?2, 'Cafe')"), [A, LOC2]).unwrap();
        db.execute(&format!("INSERT INTO \"{p}_feed_gps\" (created_at, user_id, location, world_name) VALUES ('2026-11-30T11:00:00Z', ?1, ?2, 'Cafe')"), [B, LOC2]).unwrap();
        db.execute("INSERT INTO gamelog_location (created_at, location, world_name) VALUES ('2026-11-30T09:00:00Z', ?1, 'Lounge')", [LOC]).unwrap();
        db.execute("INSERT INTO gamelog_join_leave (created_at, type, location, user_id) VALUES ('2026-11-30T09:05:00Z', 'OnPlayerJoined', ?1, ?2)", [LOC, A]).unwrap();
        db.execute("INSERT INTO gamelog_join_leave (created_at, type, location, user_id) VALUES ('2026-11-30T09:50:00Z', 'OnPlayerLeft', ?1, ?2)", [LOC, A]).unwrap();
        let got = vrcx_history(&db, &p, A, 10);
        assert_eq!(got.len(), 2);
        let gps = got.iter().find(|v| !v.together).unwrap();
        assert_eq!(gps.place.world_name, "Cafe");
        let together = got.iter().find(|v| v.together).unwrap();
        assert_eq!(together.place.world_name, "Lounge");
        assert_eq!(together.seen, Seen::Vrcx);
        // An app without those tables (another version): nothing, no error.
        let empty = rusqlite::Connection::open_in_memory().unwrap();
        assert!(vrcx_history(&empty, &p, A, 10).is_empty());

        // VRCX-0 owner-scoped gamelog_join_leave excludes another account's rows and tags Seen::Vrcx0.
        let v0 = rusqlite::Connection::open_in_memory().unwrap();
        v0.execute_batch(&format!(
            "CREATE TABLE owners (id INTEGER PRIMARY KEY AUTOINCREMENT, user_id TEXT NOT NULL UNIQUE);
             INSERT INTO owners (id, user_id) VALUES (1, '{ME}'), (2, '{B}');
             CREATE TABLE gamelog_join_leave (id INTEGER PRIMARY KEY, created_at TEXT, type TEXT, display_name TEXT, location TEXT, user_id TEXT, time INTEGER, owner_id INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE gamelog_location (id INTEGER PRIMARY KEY, created_at TEXT, location TEXT, world_id TEXT, world_name TEXT, time INTEGER, group_name TEXT, owner_id INTEGER NOT NULL DEFAULT 0);
             INSERT INTO gamelog_location (created_at, location, world_name, owner_id) VALUES ('2026-12-01T09:00:00Z', '{LOC}', 'Lounge', 1);
             INSERT INTO gamelog_join_leave (created_at, type, location, user_id, owner_id) VALUES
               ('2026-12-01T09:05:00Z', 'OnPlayerJoined', '{LOC}', '{A}', 1),
               ('2026-12-01T10:05:00Z', 'OnPlayerJoined', '{LOC2}', '{A}', 2);"
        ))
        .unwrap();
        let got0 = vrcx_history_for(&v0, Some(ME), &p, A, 10, Seen::Vrcx0);
        assert_eq!(got0.len(), 1);
        assert_eq!((got0[0].seen, got0[0].together, got0[0].place.world_name.as_str()), (Seen::Vrcx0, true, "Lounge"));
    }

    #[test]
    fn vrcnext_s_events_give_places() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE friend_events (id INTEGER PRIMARY KEY, timestamp TEXT, type TEXT, friend_id TEXT, friend_name TEXT, location TEXT, world_name TEXT, world_thumb TEXT, old_value TEXT, new_value TEXT);").unwrap();
        db.execute("INSERT INTO friend_events (timestamp, type, friend_id, location, world_name) VALUES ('2026-11-30T12:00:00', 'friend_gps', ?1, ?2, 'Cafe')", [A, LOC2]).unwrap();
        db.execute("INSERT INTO friend_events (timestamp, type, friend_id, location, world_name) VALUES ('2026-11-30T12:30:00', 'friend_status', ?1, '', '')", [A]).unwrap();
        let got = vrcnext_history(&db, A, 10);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].seen, Seen::VrcNext);
    }

    #[test]
    fn a_log_is_kept_whole_and_only_for_its_account() {
        let dir = crate::paths::test_roots().config.join(format!("social-test-{}", std::process::id()));
        let path = file_in(&dir, ME);
        let mut log = Log::new(ME);
        log.add(A, boop("n1", 1));
        save(&path, &log).unwrap();
        assert_eq!(load(&path, ME), log);
        assert_eq!(load(&path, A), Log::new(A), "another account's file is not this one's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn videos_seen_together_are_the_room_s_and_the_history_s_once() {
        let mut log = Log::new(ME);
        let v = |at, url: &str| SeenVideo { at, url: url.into(), world: "Lounge".into(), exact: true };
        assert!(log.watched(A, v(100, "https://youtu.be/a")));
        assert!(!log.watched(A, v(200, "https://youtu.be/a")), "the same showing");
        assert!(log.watched(A, v(100 + SAME_SHOWING + 1, "https://youtu.be/a")), "shown again later");
        let together = vec![Visit { at: 1_000, place: place(LOC, "Lounge"), together: true, seen: Seen::Met }, Visit { at: 9_000, place: place(LOC2, "Cafe"), together: false, seen: Seen::List }];
        let played = |url: &str, first: u64, world: &str| crate::video_history::Played { url: url.into(), first, last: first, world_id: Some(world.into()), world: Some("Lounge".into()), ..Default::default() };
        let (w1, _) = LOC.split_once(':').unwrap();
        let (w2, _) = LOC2.split_once(':').unwrap();
        let history = vec![played("https://youtu.be/b", 1_500, w1), played("https://youtu.be/c", 9_100, w2), played("https://youtu.be/d", 1_000 + SAME_SHOWING as u64 + 600, w1)];
        let got = videos_together(&log.videos[A], &together, &history);
        let urls: Vec<&str> = got.iter().map(|v| v.url.as_str()).collect();
        assert!(urls.contains(&"https://youtu.be/b"), "played there while together");
        assert!(!urls.contains(&"https://youtu.be/c"), "a visit apart says nothing");
        assert!(!urls.contains(&"https://youtu.be/d"), "long after");
        assert!(!got.iter().find(|v| v.url.ends_with('b')).unwrap().exact);
        assert!(got.windows(2).all(|w| w[0].at >= w[1].at), "newest first");
    }

    #[test]
    fn messages_are_cut_to_vrchat_s_length() {
        assert_eq!(message("  hi  "), "hi");
        assert_eq!(message(&"é".repeat(100)).chars().count(), MESSAGE_MAX);
    }

    /// Review 1204 #6: a file this build cannot read (a newer build's kind of entry) is set aside whole, never written over.
    #[test]
    fn a_file_this_build_cannot_read_is_set_aside_never_written_over() {
        let dir = std::env::temp_dir().join(format!("orbiters-social-aside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = file_in(&dir, ME);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let newer = format!(r#"{{"account":"{ME}","entries":{{"{A}":[{{"id":"x","at":1,"way":"In","kind":{{"Postcard":{{"text":"hi"}}}}}}]}}}}"#);
        std::fs::write(&path, &newer).unwrap();
        let log = load(&path, ME);
        assert!(log.entries.is_empty(), "nothing of it is read");
        save(&path, &log).unwrap();
        let aside: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".unreadable-")).collect();
        assert_eq!(aside.len(), 1, "set aside");
        assert_eq!(std::fs::read_to_string(aside[0].path()).unwrap(), newer, "whole, as it was");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn play_intent_fade_curve_stays_full_for_one_week_then_fades_linearly_over_thirty_days() {
        let t0 = 1_700_000_000i64;
        // Clock skew / immediate / end of week 1: full brightness.
        assert_eq!(play_intent_stage(None, t0), (PlayIntentStage::Off, 0.0));
        assert_eq!(play_intent_stage(Some(t0 + 60), t0), (PlayIntentStage::Full, 1.0));
        assert_eq!(play_intent_stage(Some(t0), t0), (PlayIntentStage::Full, 1.0));
        assert_eq!(play_intent_stage(Some(t0), t0 + 3 * 86_400), (PlayIntentStage::Full, 1.0));
        assert_eq!(play_intent_stage(Some(t0), t0 + PLAY_INTENT_FULL_SECS), (PlayIntentStage::Full, 1.0));

        // Midpoint of the 30-day fade (day 22 = 7 + 15): 0.5 brightness.
        let (stage, mid) = play_intent_stage(Some(t0), t0 + PLAY_INTENT_FULL_SECS + 15 * 86_400);
        assert_eq!(stage, PlayIntentStage::Fading);
        assert!((mid - 0.5).abs() < 1e-6, "mid={mid}");

        // Quarter remaining (day 29.5 = 7 + 22.5): 0.25 brightness.
        let (stage, q) = play_intent_stage(Some(t0), t0 + PLAY_INTENT_FULL_SECS + 22 * 86_400 + 43_200);
        assert_eq!(stage, PlayIntentStage::Fading);
        assert!((q - 0.25).abs() < 1e-6, "q={q}");

        // Monotonic decrease across the fade window.
        let mut prev = 1.0f32;
        for day in 8..37 {
            let b = play_intent_brightness(t0, t0 + day * 86_400);
            assert!(b < prev && b > 0.0, "day {day}: {b} vs {prev}");
            prev = b;
        }

        // Exact expiry at 37 days and beyond: completely off.
        assert_eq!(play_intent_stage(Some(t0), t0 + PLAY_INTENT_TOTAL_SECS), (PlayIntentStage::Off, 0.0));
        assert_eq!(play_intent_stage(Some(t0), t0 + PLAY_INTENT_TOTAL_SECS + 86_400), (PlayIntentStage::Off, 0.0));
    }

    #[test]
    fn continuous_visit_has_one_start_but_a_return_is_a_new_visit() {
        let v = |at, loc| Visit { at, place: place(loc, "Room"), seen: Seen::List, together: false };
        let mut log = Log::new(ME);
        assert!(log.saw(A, v(1200, LOC)));
        assert!(log.merge_visit(A, v(1, LOC)));
        assert_eq!(log.places[A].len(), 1);
        assert_eq!(log.places[A][0].at, 1);
        assert!(log.merge_visit(A, v(1300, LOC2)));
        assert!(log.merge_visit(A, v(1310, LOC)));
        assert_eq!(log.places[A].len(), 3);
        let all = history(&[v(1200, LOC)], vec![v(1, LOC), v(1300, LOC2), v(1310, LOC)], 5);
        assert_eq!(all.iter().map(|v| v.at).collect::<Vec<_>>(), [1310, 1300, 1]);
    }

    #[test]
    fn two_computers_alerting_for_one_friend_show_one_entry() {
        let alert = |id: &str, at, text: &str| Entry { id: id.into(), at, kind: Kind::Alert { text: text.into() }, way: Way::In };
        let mut log = Log::new(ME);
        assert!(log.add(A, alert("one", 1000, "online")));
        assert!(!log.add(A, alert("two", 1120, "online")));
        assert!(log.add(A, alert("three", 1120, "away")));
        assert!(log.add(B, alert("four", 1120, "online")));
        assert!(log.add(A, alert("five", 2000, "online")));
        assert_eq!(log.entries[A].len(), 3);
    }

    #[test]
    fn old_device_duplicates_are_merged_when_the_log_is_read() {
        let path = crate::paths::test_roots().config.join("device-duplicate-log.json");
        let mut log = Log::new(ME);
        let v = |at| Visit { at, place: place(LOC, "Room"), seen: Seen::List, together: false };
        log.kept.places.insert(A.to_string(), vec![v(100), v(2000)]);
        let alert = |id: &str, at| Entry { id: id.into(), at, kind: Kind::Alert { text: "away".into() }, way: Way::In };
        log.kept.entries.insert(A.to_string(), vec![alert("one", 100), alert("two", 200)]);
        save(&path, &log).unwrap();
        let log = load(&path, ME);
        assert_eq!(log.places[A], [v(100)]);
        assert_eq!(log.entries[A].len(), 1);
    }

    // A friend in a lasting instance on Monday, offline or private in between, again on Tuesday.
    #[test]
    fn r2_two_evenings_in_one_lasting_instance_are_two_visits() {
        let v = |at, together| Visit { at, place: place(LOC, "Room"), seen: Seen::Vrcx, together };
        let monday = 1_797_000_000; let tuesday = monday + 86_400;
        let shown = history(&[], vec![v(monday, false), v(tuesday, true)], 80);
        println!("shown: {:?}", shown.iter().map(|v| (v.at - monday, v.together)).collect::<Vec<_>>());
        assert_eq!(shown.len(), 2);
    }

    // The PC imported VRCX; the Mac (no VRCX folder) received those rows. What its own history reads.
    #[test]
    fn r2_rows_a_peer_imported_from_vrcx_are_in_my_history() {
        let me = "usr_00000000-0000-4000-8000-0000000000f1";
        let path = crate::history_store::file(me);
        let conn = crate::history_store::open(&path).unwrap();
        conn.execute_batch("INSERT INTO users(vrc_id) VALUES('usr_00000000-0000-4000-8000-0000000000f2');
            INSERT INTO stays VALUES(100,'wrld_a',1,600,'World','1'); INSERT INTO met VALUES(1,100,1,600,'Friend');
            INSERT INTO worn VALUES('avtr_a',100,1,600,'Avatar'); INSERT INTO watched VALUES(100,'https://example.test',1,'T','W');").unwrap();
        println!("vrcx here: {:?}", crate::vrchat_accounts::vrcx_dbs());
        let parts = crate::my_history::read_local(Some(me), 0);
        println!("parts: {}", parts.len());
        assert!(parts.iter().any(|(_, p)| !p.stays.is_empty() && !p.met.is_empty()), "received, never read");
        assert!(parts.iter().any(|(_,p)| !p.worn.is_empty() && !p.watched.is_empty()));
        conn.execute_batch("INSERT INTO places VALUES(1,100,1,'wrld_00000000-0000-0000-0000-000000000123:1',3,'Room');
            INSERT INTO sessions VALUES(1,2,100,900)").unwrap();
        let person="usr_00000000-0000-4000-8000-0000000000f2";
        let (visits, read) = local_history(me,person);
        assert!(read.vrcnext && visits.iter().any(|v| v.at == 100 && v.together));
        let raw = crate::history_store::Reader::open(&path, me).unwrap().raw(person,1000).unwrap();
        assert!(raw.friend_sessions.iter().any(|iv| iv.start==100 && iv.end==900));
    }

    #[test]
    fn long_gap_in_a_batch_preserves_both_evenings() {
        let v = |at| Visit { at, place: place(LOC, "Room"), seen: Seen::List, together: false };
        let mut log = Log::new(ME);
        assert!(log.merge_visits(A, vec![v(86401), v(1), v(86501)]));
        assert_eq!(log.places[A], [v(1), v(86401)]);
    }

    #[test]
    fn long_gap_in_an_existing_json_file_survives_reload() {
        let v = |at| Visit { at, place: place(LOC, "Room"), seen: Seen::List, together: false };
        let mut log = Log::new(ME);
        log.kept.places.insert(A.to_string(), vec![v(1), v(86401)]);
        let path = crate::paths::test_roots().config.join("device-two-evenings.json");
        save(&path, &log).unwrap();
        assert_eq!(load(&path, ME).places[A], [v(1), v(86401)]);
    }

    #[test]
    fn long_gap_survives_sightings_batches_and_json_reload() {
        let v = |at| Visit { at, place: place(LOC, "Room"), seen: Seen::List, together: false };
        let mut log = Log::new(ME);
        assert!(log.saw(A, v(1)));
        assert!(log.saw(A, v(86401)));
        assert!(log.merge_visit(A, v(172801)));
        assert!(log.merge_visits(A, vec![v(259201), v(259901)]));
        let path = crate::paths::test_roots().config.join("device-return-log.json");
        save(&path, &log).unwrap();
        assert_eq!(load(&path, ME).places[A], [v(1), v(86401), v(172801), v(259201)]);
    }
}
