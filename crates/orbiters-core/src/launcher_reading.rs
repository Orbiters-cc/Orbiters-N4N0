//! A signed-in account's friends while they are being read from VRChat, page by page (10WH: friends as they come).
//!
//! VRChat gives a hundred friends a second at most: an account with thousands of them waited most of a minute for its first
//! friend. [`Reading`] holds what is in so far, and gives two things of it:
//! - [`Reading::coming`]: who is in already, for the friends column alone ([`Coming`]), which says that the rest is on its way;
//! - [`Reading::whole`]: the list, once everything is in. Only this one is ever the account's list
//!   ([`LauncherState`]): whoever acts on somebody *not* being in the list (a friend lost, someone who came online, a session
//!   that ended) reads that one, and so never takes a page that is missing for a person who left.
//!
//! VRChat's live messages are taken from before the first page: each is written down, and said again over what was asked before
//! it came. A page asked for after a message already knows what the message said, and wins over it.
//!
//! Pure: no network, no clock (the times are passed in).
use crate::launcher::*;
use crate::launcher_feed::{self, Decorations};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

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
            out.groups.clear();
            out.invites.clear();
            out.boops.clear();
            out.group_announcements.clear();
        }
        out.possible = Possible { play: shown.possible.play, ..self.possible };
        if out.boop_emojis.is_empty() {
            out.boop_emojis = self.boop_emojis.clone();
        }
        let gone: HashSet<&str> = self.gone.iter().map(String::as_str).collect();
        out.friends.retain(|f| !gone.contains(f.id.as_str()));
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
    Friend { id: String, deleted: bool },
    /// Of the account itself.
    Me,
    /// An invite, a request, a boop, or one that is over.
    Notice,
}

/// One read of an account's list, as far as it is.
pub struct Reading {
    /// The first page's time: how fresh all of it is.
    begun: Instant,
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
    /// Friends the account still lists that no page gave (someone moved from a page to the next between the two): kept as they
    /// were known, once ([`Reading::whole`]).
    pub missed: BTreeSet<String>,
    /// Each friend's answer, for the pictures' log.
    pub answers: Vec<(String, Value)>,
}

impl Reading {
    pub fn new(now: Instant) -> Self {
        Self {
            begun: now,
            step: Some(Step::Friends { offline: false, page: 0 }),
            online: BTreeMap::new(),
            offline: BTreeMap::new(),
            favourites: None,
            members: BTreeMap::new(),
            account: None,
            states: BTreeMap::new(),
            notices: Default::default(),
            notices_asked: None,
            messages: Vec::new(),
            broke: Vec::new(),
            again: None,
            rejoin: None,
            spoiled: false,
        }
    }

    /// What is asked next; none once everything is in.
    pub fn next(&self) -> Option<Step> {
        self.step
    }

    /// Whether anything of it is in.
    pub fn has_friends(&self) -> bool {
        !self.online.is_empty() || !self.offline.is_empty()
    }

    /// How many friends the pages gave.
    pub fn friends_in(&self) -> usize {
        self.online.len() + self.offline.len()
    }

    /// Whether what is in may be gone on from at `now`: read within `fresh`.
    pub fn good(&self, now: Instant, fresh: Duration) -> bool {
        !self.spoiled && now.saturating_duration_since(self.begun) < fresh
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
            Some(Step::Friends { offline: false, .. }) => None,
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

    /// A live message came.
    pub fn hears(&mut self, at: Instant, now: i64, message: &str) {
        let Ok(v) = serde_json::from_str::<Value>(message) else { return };
        let kind = v.get("type").and_then(Value::as_str).unwrap_or_default();
        let kind = match kind {
            "friend-online" | "friend-location" | "friend-active" | "friend-update" | "friend-add" | "friend-offline" | "friend-delete" => {
                let content = launcher_feed::decoded(v.get("content"));
                let id = content.get("userId").and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
                if !crate::vrchat_accounts::is_user_id(&id) {
                    return;
                }
                Kind::Friend { id, deleted: kind == "friend-delete" }
            }
            "user-update" | "user-location" => Kind::Me,
            "notification" | "notification-v2" | "notification-v2-delete" | "hide-notification" | "clear-notification" => Kind::Notice,
            _ => return,
        };
        if self.messages.len() >= MESSAGES {
            self.spoiled = true;
            self.messages.clear();
        }
        if !self.spoiled {
            self.messages.push(Message { at, now, kind, text: message.to_string() });
        }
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

    /// Whether `message` about `id` is newer than what the read knows of them: it came after their page was asked for, and the
    /// account's own word, when it is newer still, did not come over a break in the messages (who went meanwhile is in that word
    /// alone).
    fn counts(&self, message: &Message, id: &str, entry: Option<&Entry>) -> bool {
        if entry.is_some_and(|e| message.at < e.asked) {
            return false;
        }
        let word = self.account.as_ref().map(|(at, _)| *at).filter(|at| self.states.contains_key(id) && message.at < *at);
        word.is_none_or(|word| !self.broke.iter().any(|broke| *broke >= message.at && *broke < word))
    }

    /// Everyone who is in, as they are now: their page, then what VRChat said since. `known`: someone as they were known before,
    /// for a message about a person no page gave yet. And who is a friend no more.
    fn people(&self, known: &dyn Fn(&str) -> Option<Friend>) -> (BTreeMap<String, Friend>, BTreeMap<String, Decorations>, Vec<String>) {
        let mut people = BTreeMap::new();
        let mut worn = BTreeMap::new();
        let mut gone = Vec::new();
        let ids: BTreeSet<&String> = self.online.keys().chain(self.offline.keys()).collect();
        for id in ids {
            let Some(entry) = self.entry(id) else { continue };
            // Read before a cut, and in none of the account's lists after it.
            if !self.states.is_empty() && !self.states.contains_key(id) && self.again.is_some_and(|again| entry.asked < again) {
                gone.push(id.clone());
                continue;
            }
            worn.insert(id.clone(), launcher_feed::decorations(&entry.raw));
            people.insert(id.clone(), self.said(id, entry));
        }
        // What came since, over those it is about alone (each message sorts the list it is applied to).
        let mut touched = LauncherState::default();
        let mut about: BTreeMap<&str, bool> = BTreeMap::new();
        for message in &self.messages {
            let Kind::Friend { id, deleted } = &message.kind else { continue };
            if !self.counts(message, id, self.entry(id)) {
                continue;
            }
            if about.insert(id, *deleted).is_none() {
                // (A message that says too little to make a person of is about the one known.)
                touched.friends.extend(people.get(id).cloned().or_else(|| known(id)));
            }
            for (id, d) in launcher_feed::apply(&mut touched, &[], &message.text, message.now).decorations {
                worn.insert(id, d);
            }
        }
        for f in touched.friends {
            people.insert(f.id.clone(), f);
        }
        for (id, deleted) in about {
            if deleted {
                people.remove(id);
                worn.remove(id);
                gone.push(id.to_string());
            }
        }
        for f in people.values_mut() {
            if self.has_members() {
                f.favourite_groups = self.members.get(&f.id).cloned().unwrap_or_default();
            }
        }
        (people, worn, gone)
    }

    /// Whether who is in which favourite group is in.
    fn has_members(&self) -> bool {
        self.favourites.is_some() && !matches!(self.step, Some(Step::Favourites)) && self.rejoin != Some(Step::Favourites)
    }

    /// Those who are in so far, for [`Coming`]: the friends, what they wear, who is a friend no more, and the favourite groups once
    /// it is known who is in which.
    #[allow(clippy::type_complexity)]
    pub fn coming(&self, known: &dyn Fn(&str) -> Option<Friend>) -> (Vec<Friend>, BTreeMap<String, Decorations>, Vec<String>, Option<Vec<(String, String)>>) {
        let (people, worn, gone) = self.people(known);
        (people.into_values().collect(), worn, gone, self.favourites.clone().filter(|_| self.has_members()))
    }

    /// The account's list, once everything is in ([`Self::next`] is none). `before`: its friends as they were known; `missed`:
    /// those the last read missed ([`Whole::missed`]) and this one may not miss again (an account VRChat closed stays in the
    /// lists of its friends and is on no page).
    pub fn whole(&self, before: &[Friend], missed: &BTreeSet<String>) -> Whole {
        let old: HashMap<&str, &Friend> = before.iter().map(|f| (f.id.as_str(), f)).collect();
        let (mut people, worn, gone) = self.people(&|id| old.get(id).map(|f| (*f).clone()));
        let mut kept = BTreeSet::new();
        for (id, state) in &self.states {
            if people.contains_key(id) || missed.contains(id) || gone.contains(id) {
                continue;
            }
            if let Some(f) = old.get(id.as_str()) {
                let mut f = placed((*f).clone(), state);
                f.favourite_groups = self.members.get(id).cloned().unwrap_or_default();
                people.insert(id.clone(), f);
                kept.insert(id.clone());
            }
        }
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
        Whole { state, favourites, worn, missed: kept, answers }
    }
}

/// Someone as they were known, in the section the account's lists say they are in now.
fn placed(mut f: Friend, state: &str) -> Friend {
    match state {
        "offline" => (f.presence, f.whereabouts, f.status) = (Presence::Offline, Whereabouts::Offline, Status::Offline),
        "active" => (f.presence, f.whereabouts, f.platform) = (Presence::Website, Whereabouts::Website, Platform::Web),
        // In the game, somewhere: only a place known from the game itself is one.
        _ if f.presence != Presence::InGame => (f.presence, f.whereabouts) = (Presence::InGame, Whereabouts::Private),
        _ => {}
    }
    f
}

#[cfg(test)]
#[path = "launcher_reading_tests.rs"]
mod tests;
