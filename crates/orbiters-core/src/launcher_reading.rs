//! A signed-in account's friends while they are being read from VRChat, page by page (10WH: friends as they come).
//!
//! VRChat gives a hundred friends a second at most: an account with thousands of them waited most of a minute for its first
//! friend. [`Reading`] holds what is in so far, and gives two things of it:
//! - [`Reading::coming`]: who is in already, for the friends column alone ([`Coming`]), which says that the rest is on its way;
//! - [`Reading::whole`]: the list, once everything is in. Only this one is ever the account's list
//!   ([`LauncherState`]): whoever acts on somebody *not* being in the list (a friend lost, someone who came online, a session
//!   that ended) reads that one, and so never takes a page that is missing for a person who left.
//!
//! VRChat's live messages are taken from the first page on: each is written down, and said again over what was asked before it came.
//! A page asked for after a message already knows what the message said, and wins over it.
//!
//! Pure: no network, no clock (the times are passed in).
use crate::launcher::*;
use crate::launcher_feed::{self, Decorations};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Instant;

/// The friends of an account that are in so far, on their way to its list: what the friends column shows meanwhile.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Coming {
    /// The account whose friends they are, its name, and whom it was verified for.
    pub user_id: String,
    pub name: String,
    pub verified_for: Option<VerifiedFor>,
    /// Those VRChat gave in this read, as they are now.
    pub friends: Vec<Friend>,
    /// Those VRChat said are friends no more since it began.
    pub gone: Vec<String>,
    /// The favourite groups, once they are in.
    pub favourites: Option<Vec<(String, String)>>,
    /// What may be sent to those who are in.
    pub possible: Possible,
    pub boop_emojis: Vec<BoopEmoji>,
    /// The words of the page that did not come, while the next try is waited for.
    pub failed: Option<String>,
}

impl Coming {
    /// The list to show: `shown` (the account's from before, or nobody's yet) with those who are in over it. Someone who is not in
    /// yet stays as they were known. `None` when `shown` is another account's: nothing of the two is mixed.
    pub fn over(&self, shown: &LauncherState) -> Option<LauncherState> {
        let theirs = match &shown.source {
            Source::SignedIn { user_id, .. } if *user_id == self.user_id => true,
            Source::SignedIn { .. } => return None,
            _ => false,
        };
        let mut out = shown.clone();
        if !theirs {
            // Nobody's list, or the copy another tool left on this computer: of that one nothing is the account's own word.
            out.source = Source::SignedIn { user_id: self.user_id.clone(), name: self.name.clone() };
            out.verified_for = self.verified_for.clone();
            (out.me, out.kept) = (None, None);
            out.friends.clear();
            out.unnamed.clear();
            out.groups.clear();
            out.invites.clear();
            out.boops.clear();
            out.group_announcements.clear();
        }
        out.possible = Possible { play: shown.possible.play, ..self.possible };
        if !theirs || out.boop_emojis.is_empty() {
            out.boop_emojis = self.boop_emojis.clone();
        }
        let gone: HashSet<&str> = self.gone.iter().map(String::as_str).collect();
        out.friends.retain(|f| !gone.contains(f.id.as_str()));
        out.unnamed.retain(|f| !self.knows(&f.id));
        let at: HashMap<String, usize> = out.friends.iter().enumerate().map(|(i, f)| (f.id.clone(), i)).collect();
        for f in &self.friends {
            match at.get(&f.id) {
                Some(&i) => {
                    let known = std::mem::replace(&mut out.friends[i], f.clone());
                    // The favourites come after the first pages: until then, the groups they were in.
                    if self.favourites.is_none() {
                        out.friends[i].favourite_groups = known.favourite_groups;
                    }
                }
                None => out.friends.push(f.clone()),
            }
        }
        let groups = self.favourites.clone().unwrap_or_else(|| favourites_of(&out));
        launcher_feed::regroup(&mut out, &groups);
        out.loading = self.failed.is_none();
        out.behind = out.behind.take().or_else(|| {
            let why = self.failed.clone().map_or(BehindWhy::Connecting, BehindWhy::Vrchat);
            Some(Behind { since: shown.kept, why })
        });
        Some(out)
    }

    /// Whether it is known of `id` where they are now, or that they are no friend any more. Else their page is still to come.
    pub fn knows(&self, id: &str) -> bool {
        self.now(id).is_some() || self.gone.iter().any(|g| g == id)
    }

    /// `id` as they are now, when they are in.
    pub fn now(&self, id: &str) -> Option<&Friend> {
        self.friends.iter().find(|f| f.id == id)
    }
}

/// The favourite groups `list` is sorted into, with their names.
fn favourites_of(list: &LauncherState) -> Vec<(String, String)> {
    list.groups.iter().filter(|g| g.kind == GroupKind::Favourite).map(|g| (g.id.clone(), g.name.clone())).collect()
}

/// The next thing to ask of VRChat, one request each but for the favourites and the (v1) notifications, whose pages are few.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// This page of the friends who are online (`false`) or offline (`true`).
    Friends { offline: bool, page: usize },
    FavouriteGroups,
    Favourites,
    Account,
    Notifications,
    NotificationsV2,
}

/// What VRChat answered to a [`Step`].
#[derive(Clone, Debug)]
pub enum Answer {
    Items(Vec<Value>),
    One(Value),
}

/// Friends a page holds; pages of a kind that are asked for at most.
const PAGE: usize = 100;
const PAGES: usize = 50;
/// Messages kept for one read: far more than one brings. Past it the read is given up rather than its memory growing.
const MESSAGES: usize = 20_000;

/// Someone as a page gave them.
#[derive(Clone, Debug)]
struct Entry {
    /// When the page was asked for: what VRChat said before is in it.
    asked: Instant,
    raw: Value,
    friend: Friend,
}

/// A live message, and when it came.
#[derive(Clone, Debug)]
struct Message {
    at: Instant,
    now: i64,
    kind: Kind,
    text: String,
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// Of this friend.
    Friend { id: String, says: Says },
    /// Of the account itself.
    Me,
    /// An invite, a request, a boop, or one that is over.
    Notice,
}

/// What a message says of a friend.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Says {
    /// Where they are now, or that they went offline.
    Where,
    /// Only who they are: their name, their status.
    Who,
    /// They are a friend now, or no friend any more.
    Made,
    Lost,
}

/// Someone as a read has them.
#[derive(Clone, Debug)]
pub enum Now {
    In(Box<Friend>, Option<Decorations>),
    /// A friend no more.
    Gone,
    /// Their page is still to come, or they are nobody of the account's.
    Not,
}

/// One read of an account's list, as far as it is.
#[derive(Default)]
pub struct Reading {
    step: Option<Step>,
    online: BTreeMap<String, Entry>,
    offline: BTreeMap<String, Entry>,
    favourites: Option<Vec<(String, String)>>,
    members: BTreeMap<String, Vec<String>>,
    /// The account's own answer, when it was asked for, and the state it says each friend is in.
    account: Option<(Instant, Value)>,
    states: BTreeMap<String, &'static str>,
    notices: (Vec<Value>, Vec<Value>),
    notices_asked: Option<Instant>,
    messages: Vec<Message>,
    /// When the live messages broke off, each time: what was said right after is not known.
    broke: Vec<Instant>,
    /// When the online friends were asked for again after a cut: who was read before that and is on no list of the account's any
    /// more is no friend any more.
    again: Option<Instant>,
    /// Where the read goes on once those are in.
    rejoin: Option<Step>,
    /// It cannot be gone on from.
    spoiled: bool,
}

/// Everything that came of a whole read.
pub struct Whole {
    pub state: LauncherState,
    pub favourites: Vec<(String, String)>,
    pub worn: BTreeMap<String, Decorations>,
    /// Each friend's answer, for the pictures' log.
    pub answers: Vec<(String, Value)>,
}

impl Reading {
    pub fn new() -> Self {
        Self { step: Some(Step::Friends { offline: false, page: 0 }), ..Self::default() }
    }

    /// What is asked next; none once everything is in.
    pub fn next(&self) -> Option<Step> {
        self.step
    }

    /// How many friends the pages gave.
    pub fn friends_in(&self) -> usize {
        self.online.len() + self.offline.len()
    }

    /// Whether what is in may be gone on from. However long the cut was: who is online is asked again after a long one, and the
    /// account's own word comes last.
    pub fn good(&self) -> bool {
        !self.spoiled
    }

    /// Goes on after a cut. `live`: VRChat's messages came all along since the online friends were asked for, or the cut was too
    /// short to matter. Else who is online is asked again (it is what changes); the offline pages in stay, and the account's own
    /// word, asked last, says who of them is offline still.
    pub fn resumes(&mut self, now: Instant, live: bool) {
        let online_done = !matches!(self.step, Some(Step::Friends { offline: false, page: 0 }));
        if live || !online_done {
            return;
        }
        self.again = Some(now);
        self.rejoin = match self.step {
            // Cut again on the way through who is online: on from where the first cut was.
            Some(Step::Friends { offline: false, .. }) => self.rejoin,
            // The account's word is from before the cut too: asked again, last as ever.
            None | Some(Step::Account | Step::Notifications | Step::NotificationsV2) => {
                self.account = None;
                self.states.clear();
                self.notices = Default::default();
                self.notices_asked = None;
                Some(Step::Account)
            }
            step => step,
        };
        self.step = Some(Step::Friends { offline: false, page: 0 });
    }

    /// Takes in what VRChat answered to `step`, asked for at `asked`.
    pub fn takes(&mut self, step: Step, asked: Instant, answer: Answer) {
        match (step, answer) {
            (Step::Friends { offline, page }, Answer::Items(items)) => {
                let more = items.len() >= PAGE && page + 1 < PAGES;
                for raw in items {
                    if let Some(friend) = launcher_feed::friend(&raw, !offline) {
                        let of = if offline { &mut self.offline } else { &mut self.online };
                        of.insert(friend.id.clone(), Entry { asked, raw, friend });
                    }
                }
                self.step = Some(match (more, offline) {
                    (true, _) => Step::Friends { offline, page: page + 1 },
                    (false, false) => self.rejoin.take().unwrap_or(Step::FavouriteGroups),
                    (false, true) => Step::Account,
                });
            }
            (Step::FavouriteGroups, Answer::One(v)) => {
                self.favourites = Some(launcher_feed::favourite_groups(&v));
                self.step = Some(Step::Favourites);
            }
            (Step::Favourites, Answer::One(v)) => {
                self.members = launcher_feed::favourites(&v);
                self.step = Some(Step::Friends { offline: true, page: 0 });
            }
            (Step::Account, Answer::One(v)) => {
                self.states = launcher_feed::friend_states(&v);
                self.account = Some((asked, v));
                self.step = Some(Step::Notifications);
            }
            (Step::Notifications, Answer::Items(items)) => {
                self.notices.0 = items;
                self.notices_asked = Some(asked);
                self.step = Some(Step::NotificationsV2);
            }
            (Step::NotificationsV2, Answer::Items(items)) => {
                self.notices.1 = items;
                self.step = None;
            }
            // An answer of the wrong shape is no answer, and would be asked for again without end.
            _ => (self.spoiled, self.step) = (true, None),
        }
    }

    /// A live message came. The friend it is about, when it is about one.
    pub fn hears(&mut self, at: Instant, now: i64, message: &str) -> Option<String> {
        let v = serde_json::from_str::<Value>(message).ok()?;
        let kind = v.get("type").and_then(Value::as_str).unwrap_or_default();
        let kind = match kind {
            "friend-online" | "friend-location" | "friend-active" | "friend-update" | "friend-add" | "friend-offline" | "friend-delete" => {
                let content = launcher_feed::decoded(v.get("content"));
                let id = content.get("userId").and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
                if !crate::vrchat_accounts::is_user_id(&id) {
                    return None;
                }
                let says = match kind {
                    "friend-update" => Says::Who,
                    "friend-add" => Says::Made,
                    "friend-delete" => Says::Lost,
                    _ => Says::Where,
                };
                Kind::Friend { id, says }
            }
            "user-update" | "user-location" => Kind::Me,
            "notification" | "notification-v2" | "notification-v2-delete" | "hide-notification" | "clear-notification" => Kind::Notice,
            _ => return None,
        };
        let about = if let Kind::Friend { id, .. } = &kind { Some(id.clone()) } else { None };
        if self.messages.len() >= MESSAGES {
            self.spoiled = true;
            self.messages.clear();
        }
        if !self.spoiled {
            self.messages.push(Message { at, now, kind, text: message.to_string() });
        }
        about
    }

    /// The live messages broke off.
    pub fn broke(&mut self, at: Instant) {
        self.broke.push(at);
    }

    /// How many messages came: those after are [`Self::since`]'s.
    pub fn heard(&self) -> usize {
        self.messages.len()
    }

    /// The messages that came after the first `heard`, in order.
    pub fn since(&self, heard: usize) -> impl Iterator<Item = &str> {
        self.messages.iter().skip(heard).map(|m| m.text.as_str())
    }

    /// The favourite groups, once they are in.
    pub fn favourites(&self) -> Option<&Vec<(String, String)>> {
        self.favourites.as_ref()
    }

    /// The entry that counts of someone two pages gave (they went offline, or came online, between the two): with the account's
    /// word, the one on its side (an online page alone says where they are); without it, the newer.
    fn entry(&self, id: &str) -> Option<&Entry> {
        match (self.online.get(id), self.offline.get(id)) {
            (Some(on), Some(off)) => Some(match self.states.get(id) {
                Some(&"offline") => off,
                Some(_) => on,
                None if off.asked >= on.asked => off,
                None => on,
            }),
            (on, off) => on.or(off),
        }
    }

    /// `entry` with the section the account itself says (VRCX's rule), over what the page lets guess.
    fn said(&self, id: &str, entry: &Entry) -> Friend {
        let Some(state) = self.states.get(id) else { return entry.friend.clone() };
        let mut v = entry.raw.clone();
        v["state"] = Value::String((*state).into());
        launcher_feed::friend(&v, self.online.contains_key(id)).unwrap_or_else(|| entry.friend.clone())
    }

    /// `id` as they are now: their page (or the account's word alone, [`launcher_feed::listed_only`]), then what VRChat said since.
    /// `said`: the messages about them, in order. `known`: them as they were known before.
    fn person(&self, id: &str, said: &[&Message], known: &dyn Fn(&str) -> Option<Friend>) -> Now {
        let entry = self.entry(id);
        let listed = self.states.get(id).copied();
        // Read before a cut, and in none of the account's lists after it.
        let mut lost = listed.is_none() && !self.states.is_empty() && self.again.zip(entry).is_some_and(|(again, e)| e.asked < again);
        let mut now = match (entry, listed) {
            _ if lost => None,
            (Some(entry), _) => Some(self.said(id, entry)),
            (None, Some(state)) => Some(launcher_feed::listed_only(id, state, known(id))),
            (None, None) => None,
        };
        let mut worn = entry.map(|e| launcher_feed::decorations(&e.raw));
        let mut last = None;
        for message in said {
            let Kind::Friend { says, .. } = message.kind else { continue };
            if entry.is_some_and(|e| message.at < e.asked) {
                continue;
            }
            match says {
                // A word about someone who is no friend any more may come late: only being made one again counts.
                Says::Where | Says::Who if lost => continue,
                // Who they are and not where makes nobody of the list out of someone who is not in yet.
                Says::Who if now.is_none() => continue,
                Says::Lost => (lost, now, worn, last) = (true, None, None, Some(message.at)),
                _ => {
                    // (A message that says too little to make a person of is about the one known: where they were is said over.)
                    let before = now.take().or_else(|| if says == Says::Where { known(id) } else { None });
                    let mut one = LauncherState { friends: before.into_iter().collect(), ..LauncherState::default() };
                    one.set_unnamed_apart();
                    let decorations = launcher_feed::apply(&mut one, &[], &message.text, message.now).decorations;
                    if let Some((_, d)) = decorations.into_iter().next() {
                        worn = Some(d);
                    }
                    (lost, now, last) = (false, one.friends.pop().or_else(|| one.unnamed.pop()), Some(message.at));
                }
            }
        }
        // The account's own word is newer, and VRChat's messages broke off between the two: which section they are in, and whether
        // they are a friend at all, it says. The last place known stays where it says nothing against it.
        let word = self.account.as_ref().map(|(at, _)| *at).filter(|_| !self.states.is_empty());
        if last.zip(word).is_some_and(|(last, word)| last < word && self.broke.iter().any(|broke| *broke >= last && *broke < word)) {
            match listed {
                None => (lost, now) = (true, None),
                Some(state) if now.as_ref().is_none_or(|f| section(f.presence) != state) => {
                    let before = now.take().or_else(|| entry.map(|e| self.said(id, e))).or_else(|| known(id));
                    let unknown = before.as_ref().is_none_or(|b| b.only_listed);
                    let mut f = launcher_feed::listed_only(id, state, before);
                    f.only_listed = unknown || f.presence == Presence::InGame;
                    (lost, now) = (false, Some(f));
                }
                Some(_) => {}
            }
        }
        match now {
            Some(mut f) => {
                if self.has_members() {
                    f.favourite_groups = self.members.get(id).cloned().unwrap_or_default();
                }
                Now::In(Box::new(f), worn)
            }
            None if lost => Now::Gone,
            None => Now::Not,
        }
    }

    /// `id` as they are now, alone: what one message changed. A friend nobody here can name yet is as one who is not in.
    pub fn now(&self, id: &str, known: &dyn Fn(&str) -> Option<Friend>) -> Now {
        let said: Vec<&Message> = self.messages.iter().filter(|m| matches!(&m.kind, Kind::Friend { id: of, .. } if of == id)).collect();
        match self.person(id, &said, known) {
            Now::In(f, _) if f.name.is_empty() => Now::Not,
            now => now,
        }
    }

    /// Everyone who is in, as they are now ([`Self::person`]), what they wear, and who is a friend no more.
    fn people(&self, known: &dyn Fn(&str) -> Option<Friend>) -> (BTreeMap<String, Friend>, BTreeMap<String, Decorations>, Vec<String>) {
        let mut said: BTreeMap<&str, Vec<&Message>> = BTreeMap::new();
        for message in &self.messages {
            if let Kind::Friend { id, .. } = &message.kind {
                said.entry(id).or_default().push(message);
            }
        }
        let ids: BTreeSet<&str> = self.online.keys().chain(self.offline.keys()).chain(self.states.keys()).map(String::as_str).chain(said.keys().copied()).collect();
        let (mut people, mut worn, mut gone) = (BTreeMap::new(), BTreeMap::new(), Vec::new());
        for id in ids {
            match self.person(id, said.get(id).map_or(&[][..], Vec::as_slice), known) {
                Now::In(f, d) => {
                    people.insert(id.to_string(), *f);
                    worn.extend(d.map(|d| (id.to_string(), d)));
                }
                Now::Gone => gone.push(id.to_string()),
                Now::Not => {}
            }
        }
        (people, worn, gone)
    }

    /// Whether who is in which favourite group is in.
    fn has_members(&self) -> bool {
        self.favourites.is_some() && !matches!(self.step, Some(Step::Favourites)) && self.rejoin != Some(Step::Favourites)
    }

    /// Those who are in so far, for [`Coming`]: the friends (but for those nobody here can name, [`LauncherState::unnamed`]), what they wear, who is a friend no more, and the favourite groups once
    /// it is known who is in which.
    #[allow(clippy::type_complexity)]
    pub fn coming(&self, known: &dyn Fn(&str) -> Option<Friend>) -> (Vec<Friend>, BTreeMap<String, Decorations>, Vec<String>, Option<Vec<(String, String)>>) {
        let (people, worn, gone) = self.people(known);
        (people.into_values().filter(|f| !f.name.is_empty()).collect(), worn, gone, self.favourites.clone().filter(|_| self.has_members()))
    }

    /// The account's list, once everything is in ([`Self::next`] is none). `known`: a friend as they were known before, for one the
    /// account lists and no page gave.
    pub fn whole(&self, known: &dyn Fn(&str) -> Option<Friend>) -> Whole {
        let (people, worn, _) = self.people(known);
        let me = self.account.as_ref().and_then(|(_, v)| {
            let mut v = v.clone();
            v["state"] = Value::String("online".into());
            launcher_feed::friend(&v, false)
        });
        let favourites = self.favourites.clone().unwrap_or_default();
        let (v1, v2) = &self.notices;
        let mut group_announcements: Vec<_> = v2.iter().filter_map(launcher_feed::group_announcement).collect();
        group_announcements.sort_by_key(|a| std::cmp::Reverse(a.received_at));
        group_announcements.truncate(32);
        let mut state = LauncherState {
            source: Source::SignedIn { user_id: me.as_ref().map(|m| m.id.clone()).unwrap_or_default(), name: me.as_ref().map(|m| m.name.clone()).unwrap_or_default() },
            possible: Possible { live_status: true, invites: true, request_invite: true, boop: true, play: true },
            me,
            friends: people.into_values().collect(),
            invites: v1.iter().filter_map(launcher_feed::invite).collect(),
            boops: v2.iter().filter_map(launcher_feed::boop).collect(),
            group_announcements,
            ..LauncherState::default()
        };
        state.set_unnamed_apart();
        let icons: HashMap<&str, &str> = state.friends.iter().map(|f| (f.id.as_str(), f.look.icon.as_str())).collect();
        for i in &mut state.invites {
            i.from_icon = icons.get(i.from_id.as_str()).copied().unwrap_or_default().to_string();
        }
        for b in &mut state.boops {
            if b.from_icon.is_empty() {
                b.from_icon = icons.get(b.from_id.as_str()).copied().unwrap_or_default().to_string();
            }
        }
        state.invites.sort_by_key(|i| std::cmp::Reverse(i.received_at));
        state.boops.sort_by_key(|b| std::cmp::Reverse(b.received_at));
        // What was said of the account and of its notifications since each was asked for.
        for m in &self.messages {
            let asked = match m.kind {
                Kind::Friend { .. } => continue,
                Kind::Me => self.account.as_ref().map(|(at, _)| *at),
                Kind::Notice => self.notices_asked,
            };
            if asked.is_some_and(|asked| m.at >= asked) {
                launcher_feed::apply(&mut state, &favourites, &m.text, m.now);
            }
        }
        launcher_feed::regroup(&mut state, &favourites);
        let answers = self.online.iter().chain(self.offline.iter().filter(|(id, _)| !self.online.contains_key(*id))).map(|(id, e)| (id.clone(), e.raw.clone())).collect();
        Whole { state, favourites, worn, answers }
    }
}

/// How the account's own lists name the section of `presence` ([`launcher_feed::friend_states`]).
fn section(presence: Presence) -> &'static str {
    match presence {
        Presence::InGame => "online",
        Presence::Website => "active",
        Presence::Offline => "offline",
    }
}

#[cfg(test)]
#[path = "launcher_reading_tests.rs"]
mod tests;
