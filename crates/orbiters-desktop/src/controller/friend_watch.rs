//! Friend alerts (batch 1130 K: "can you send me a notif when <friend> gets in blue?"). N4N0's assistant keeps a watch
//! ([`orbiters_n4n0_core::watches`]) on what Home's friends list already says of a friend; it is looked at each time the
//! state that list is part of is published ([`Controller::friend_watch_observe`], from [`Controller::publish`]): nothing
//! more is asked of VRChat for it, no timer runs. When a watch fires: on Windows the desktop's card, else the system's notification (where
//! the system gives the app none, the window's own), and the headset's band when the VR overlay runs ([`Alert`],
//! `crate::friend_watch_ui`). The watches are kept in `friend-alerts.json` beside the settings, and listed with their
//! Stop on the N4N0 page.

use super::{Controller, NoticeKind};
use crate::state::Snapshot;
use orbiters_core::launcher::Source;
use orbiters_core::locks::*;
use orbiters_i18n::tr;
use orbiters_n4n0_core::context::{data, NAME_CHARS};
use orbiters_n4n0_core::automations::SetBy;
use orbiters_n4n0_core::watches::{self, Fired, Watch, When};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

/// What the window and the headset show of the friend alerts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub watches: Vec<Watch>,
    /// The alert that fired last, while it is up (the headset's band shows it).
    #[serde(default)]
    pub alert: Option<Alert>,
}

/// An alert that fired: its words, and how long the band shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    /// This run's number for it (the band's id), from 1.
    pub id: u64,
    pub friend: String,
    pub text: String,
    /// Unix ms.
    pub until_ms: u64,
    pub for_ms: u64,
    /// Told by a flow of the Automation page (`controller/flows.rs`), and the question it asks with it, when it asks one
    /// ([`crate::automations_view::Ask`]).
    #[serde(default)]
    pub flow: bool,
    #[serde(default)]
    pub ask: Option<u64>,
    /// The word of the button that says yes to it.
    #[serde(default)]
    pub yes: String,
}

impl Alert {
    pub fn up(&self, now_ms: u64) -> bool {
        now_ms < self.until_ms
    }
}

/// Where a flow's words come from, under them (`controller/flows.rs`).
pub const FROM_FLOW: &str = orbiters_i18n::mark("Automation · N4N0");

/// How long the band shows an alert, and how long it may wait behind a menu at most.
pub const ALERT_MS: u64 = 10_000;
const HOLD_MAX_MS: u64 = 120_000;

/// A press on an alert or on the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// Yes or no to the question an alert of a flow asks.
    Answer { ask: u64, yes: bool },
    /// The list's Stop: that watch removed.
    Remove { id: u64 },
    /// Undo: the watch removed last put back where it was.
    Back { id: u64 },
    /// The band's cross: the alert put away.
    Dismiss { id: u64 },
    /// The band could not show it (a menu is up): its time waits, a little.
    Held { id: u64 },
    /// A friend row's "Notify when…" (Home, Social: batch 1201 C round 3): an alert on the friend (`usr_…`) for a state `when`
    /// ([`When::Any`]: none) and/or words their status text must contain, once or every time; kept. Nothing is kept that asks
    /// for nothing.
    Watch { friend: String, when: When, contains: Option<String>, every: bool },
    Unwatch { friend: String, when: When },
    /// The Notifications list's switch: a watch on or off, kept either way.
    Switch { id: u64, on: bool },
}

/// How many alerts the friend `friend` has (their row's bell): VRChat ids are the same whatever account looks.
pub fn watched(s: &Snapshot, friend: &str) -> usize {
    s.friend_watch.watches.iter().filter(|w| w.friend == friend).count()
}

/// The alerts switched on (the Notifications button's count): every one the list shows.
pub fn pending(s: &Snapshot) -> usize {
    s.friend_watch.watches.iter().filter(|w| w.on).count()
}

/// Whether a friend row's menu can keep an alert: a VRChat account signed in here whose friends list shows.
pub fn can_watch(s: &Snapshot) -> bool {
    live_account(s).is_some()
}

#[derive(Default)]
pub(super) struct Runtime {
    loaded: bool,
    pub(super) alerts: u64,
    /// The alert held back, and since when (Unix ms).
    pub(super) held: Option<(u64, u64)>,
    /// The snapshot of the list last written (its ticket): an older snapshot is never written after it (My devices, B1).
    saved: u64,
    /// The snapshot whose change for the other devices was kept last: an older one never makes a note after it (VERIFY5 B3).
    noted: u64,
    /// The watch removed last and its place on the list, for Undo.
    gone: Option<(usize, Watch)>,
    /// A test's list, never read from the file and never written there ([`Controller::friend_watch_loaded_for_tests`]).
    #[cfg(test)]
    no_file: bool,
}

/// One save of the alerts at a time: the note for the other devices, then the file (My devices).
static SAVE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Snapshots of the list are numbered where they are taken (inside the state's update): the file follows the newest.
static TICKET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(super) fn friend_watch_ticket() -> u64 {
    TICKET.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
}

#[cfg(test)]
thread_local! {
    /// Tests: the friend alerts' file refuses to be written (a full disk), on this thread.
    pub(super) static FAIL_SAVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Tests: how many times the friend alerts' file was written, on this thread.
    pub(super) static SAVES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The file the watches are kept in.
pub fn file() -> PathBuf {
    orbiters_core::paths::config_dir().join("friend-alerts.json")
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    watches: Vec<Watch>,
}

fn now_s() -> u64 {
    orbiters_core::visited::now()
}

/// The owner's own instance (`wrld_…:…`) while VRChat runs and says it.
pub(super) fn mine(s: &Snapshot) -> Option<String> {
    let w = &s.vrchat.world;
    (s.vrchat.running).then(|| w.world_id.clone().zip(w.instance.clone()).map(|(a, b)| format!("{a}:{b}"))).flatten()
}

/// The VRChat account whose live list is on show: signed in here, or VRCX's / VRCNext's copy while that app runs and
/// writes it (stream V: it follows VRChat as closely as their files). A copy nobody writes now is not watched.
fn live_account(s: &Snapshot) -> Option<&str> {
    match &s.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id),
        Source::Database { following: true, account, .. } if !account.is_empty() => Some(account),
        _ => None,
    }
}

/// A friend as the model is told of them: where, how, and what helps now.
pub(super) fn friend_json(f: &orbiters_core::launcher::Friend) -> Value {
    use orbiters_core::launcher::{Presence, Whereabouts};
    let colour = match (f.presence, f.status) {
        (Presence::Offline, _) => None,
        (_, orbiters_core::launcher::Status::JoinMe) => Some("blue (join me)"), // i18n: not shown
        (_, orbiters_core::launcher::Status::Active) => Some("green (online)"), // i18n: not shown
        (_, orbiters_core::launcher::Status::AskMe) => Some("orange (ask me)"), // i18n: not shown
        (_, orbiters_core::launcher::Status::Busy) => Some("red (do not disturb)"), // i18n: not shown
        _ => None,
    };
    let (place, next) = match &f.whereabouts {
        Whereabouts::World(p) if f.presence == Presence::InGame => (data(&p.world_name, NAME_CHARS), Some("join them, or ask them for an invite (request_invite)")), // i18n: not shown
        Whereabouts::Private if f.presence == Presence::InGame => {
            ("a private instance".to_string(), Some("only an invite gets the owner in: offer to ask THIS friend for one (request_invite); suggest no one else unless asked")) // i18n: not shown
        }
        Whereabouts::Traveling => ("between worlds".to_string(), None), // i18n: not shown
        // Batch 1201 A: in the game by VRCX's / VRCNext's log, with no place said since (or a place this source cannot
        // tell): in the game all the same. Said "offline" before, the model told the owner nobody was online.
        _ if f.presence == Presence::InGame => ("in the game, where is not known".to_string(), None), // i18n: not shown
        _ if f.presence == Presence::Website => ("on the website, not in the game".to_string(), Some("a friend alert can tell the owner when they come in the game (watch_friend online)")), // i18n: not shown
        _ => ("offline".to_string(), Some("a friend alert can tell the owner when they come online (watch_friend online)")), // i18n: not shown
    };
    // For N4N0's own answer in the person's language (batch 1201 A; `_` fields never reach the model: `cited::for_model`).
    let (kind, world) = match &f.whereabouts {
        Whereabouts::World(p) if f.presence == Presence::InGame => ("world", data(&p.world_name, NAME_CHARS)),
        Whereabouts::Private if f.presence == Presence::InGame => ("private", String::new()),
        Whereabouts::Traveling if f.presence == Presence::InGame => ("traveling", String::new()),
        _ if f.presence == Presence::InGame => ("unknown", String::new()),
        _ if f.presence == Presence::Website => ("website", String::new()),
        _ => ("offline", String::new()),
    };
    json!({
        "ref": f.id,
        "name": data(&f.name, NAME_CHARS),
        "section": match f.presence { Presence::InGame => "in the game", Presence::Website => "on the website", Presence::Offline => "offline" }, // i18n: not shown
        "status": colour,
        "status_text": data(&f.status_text, NAME_CHARS),
        "where": place,
        "next": next,
        "_where": kind,
        "_world": world,
    })
}

/// [`friend_json`] as the owner can act on it from this computer now (owner feedback on 0.3.13-dev.12: connected through
/// VRCX / VRCNext the answer said "Join one or request an invite" while requesting was impossible and the cards offered no
/// Join). With VRChat's session here: as is. Without: joining by VRChat's own link where the instance lets the owner in
/// (what the friend's card offers), and nothing that asks VRChat (an invite request, a boop).
pub(super) fn friend_json_for(f: &orbiters_core::launcher::Friend, s: &Snapshot) -> Value {
    use orbiters_core::launcher::{Presence, Whereabouts};
    let mut v = friend_json(f);
    if let (Presence::InGame, Some(at)) = (f.presence, at(f)) {
        v["can_join"] = json!(can_join(f, s));
        let with: Vec<Value> = beside(f, &at, s).take(WITH).map(|o| json!(data(&o.name, NAME_CHARS))).collect();
        if !with.is_empty() {
            v["with"] = Value::Array(with); // Other friends of the owner's in that same instance.
        }
        if mine(s).is_some_and(|m| m == at) {
            v["with_the_owner_now"] = json!(true);
        }
        v["_at"] = json!(at);
    }
    if matches!(s.launcher.source, Source::SignedIn { .. }) {
        return v;
    }
    let me = match &s.launcher.source {
        Source::Database { following: true, account, .. } => account.as_str(),
        _ => "",
    };
    let has = |id: &str| s.launcher.is_friend(id);
    let next = match &f.whereabouts {
        Whereabouts::World(p) if f.presence == Presence::InGame => {
            if !me.is_empty() && orbiters_core::launcher_feed::joinable_without_asking(&p.instance_id, me, &has) {
                "join them (Join on their card: VRChat's own link). Asking for an invite is NOT possible now (no VRChat sign-in in Orbiters - N4N0): do not offer it" // i18n: not shown
            } else {
                "their instance takes only invited people or a group's members, and asking for an invite needs the owner's VRChat sign-in in Orbiters - N4N0, which is not on: say they cannot be joined from here; offer neither Join nor a request" // i18n: not shown
            }
        }
        Whereabouts::Private if f.presence == Presence::InGame => {
            "a private instance: only an invite gets the owner in, and asking for one needs the owner's VRChat sign-in in Orbiters - N4N0, which is not on: say so; do not offer a request" // i18n: not shown
        }
        _ => return v,
    };
    v["next"] = Value::String(next.into());
    v
}

/// Other friends in a friend's instance named with them, at most.
const WITH: usize = 8;

/// The instance a friend is seen in (`wrld_…:…`).
fn at(f: &orbiters_core::launcher::Friend) -> Option<String> {
    match &f.whereabouts {
        orbiters_core::launcher::Whereabouts::World(p) => Some(format!("{}:{}", p.world_id, p.instance_id)),
        _ => None,
    }
}

/// The owner's other friends in the instance `there` that `f` is in.
fn beside<'a>(f: &'a orbiters_core::launcher::Friend, there: &'a str, s: &'a Snapshot) -> impl Iterator<Item = &'a orbiters_core::launcher::Friend> {
    s.launcher.friends.iter().filter(move |o| o.id != f.id && o.presence == orbiters_core::launcher::Presence::InGame && at(o).as_deref() == Some(there))
}

/// Whether the owner can go where `f` is without asking anyone: what Join on their card goes by.
pub(crate) fn can_join(f: &orbiters_core::launcher::Friend, s: &Snapshot) -> bool {
    use orbiters_core::launcher::{Presence, Whereabouts};
    let me = match &s.launcher.source {
        Source::SignedIn { user_id, .. } => user_id.as_str(),
        Source::Database { following: true, account, .. } => account.as_str(),
        _ => return false,
    };
    let has = |id: &str| s.launcher.is_friend(id);
    matches!(&f.whereabouts, Whereabouts::World(p) if f.presence == Presence::InGame && orbiters_core::launcher_feed::joinable_without_asking(&p.instance_id, me, &has))
}

/// The friends in the game now, for "who should I join?" (batch 1260: N4N0 named friends who might come later while eleven
/// were there): those one can join first, the ones who ask to be joined (blue) before the others, then favourites, then
/// where the most friends are; then those in a private instance; those already with the owner last.
pub(super) fn to_join(s: &Snapshot) -> Vec<Value> {
    use orbiters_core::launcher::Status;
    let mut here: Vec<_> = s.launcher.sections().in_game.into_iter().collect();
    let with_me = mine(s);
    here.sort_by_cached_key(|f| {
        let there = at(f);
        let already = there.is_some() && there == with_me;
        let friends = there.as_deref().map_or(0, |t| beside(f, t, s).count());
        (already, !can_join(f, s), f.status != Status::JoinMe, f.favourite_groups.is_empty(), std::cmp::Reverse(friends))
    });
    here.into_iter().take(TO_JOIN).map(|f| friend_json_for(f, s)).collect()
}

/// How many of them are given.
const TO_JOIN: usize = 24;

/// What the owner can do with friends from here, said once with a friends list (stream V round 2), or nothing when signed in.
pub(super) fn connection_note(s: &Snapshot) -> Option<&'static str> {
    match &s.launcher.source {
        Source::SignedIn { .. } => None,
        Source::Database { following: true, .. } => Some("Connected to VRChat through VRCX or VRCNext, without a VRChat sign-in in Orbiters - N4N0: joining friends by VRChat's own link works where their instance allows; invites, invite requests and boops cannot be sent from here. Propose only what each friend's `next` says."), // i18n: not shown
        _ => Some("This list is a copy that is not live, and there is no VRChat sign-in in Orbiters - N4N0: nothing can be sent to friends from here; where they are may be out of date."), // i18n: not shown
    }
}

/// How fresh the friends list is, said with it (batch 1201 A: Home showed 2 in the game while VRChat had 7): `None` while it
/// follows VRChat live; else since when it may be behind, so that no answer says "nobody" of a list that is not live.
pub(super) fn freshness_note(s: &Snapshot) -> Option<String> {
    let now = orbiters_core::visited::now() as i64;
    let ago = |at: i64| (now - at).max(0) / 60;
    let launcher = &s.launcher;
    if let Some(at) = launcher.kept {
        return Some(format!("The list kept from the last run, last live {} minutes ago: who is online may have changed.", ago(at))); // i18n: not shown
    }
    if let Some(behind) = &launcher.behind {
        return Some(match behind.since {
            Some(at) => format!("Not following VRChat right now (live {} minutes ago): who is online may have changed.", ago(at)), // i18n: not shown
            None => "Not following VRChat right now: who is online may have changed.".to_string(), // i18n: not shown
        });
    }
    match &launcher.source {
        Source::Database { following: false, read_at, .. } => {
            Some(format!("VRCX / VRCNext stopped writing {} minutes ago: who is online may have changed.", ago(*read_at))) // i18n: not shown
        }
        Source::Database { following: true, .. } => {
            Some("Read from VRCX / VRCNext, which follow VRChat: friends they did not see come online are not in it.".to_string()) // i18n: not shown
        }
        _ => None,
    }
}

impl Controller {
    /// The watches kept, read once (at the start of the loops, and before any is changed).
    pub(super) fn friend_watch_load(&self) {
        {
            let mut rt = self.friend_watch.locked();
            if std::mem::replace(&mut rt.loaded, true) {
                return;
            }
        }
        let kept: Kept = match orbiters_core::read_text(&file()) {
            Ok(Some(text)) => serde_json::from_str(&text).unwrap_or_else(|e| {
                orbiters_core::log_warn!("friend alerts: {path} could not be read ({e})", path = file().display(), e = e); // i18n: not shown (the log)
                Kept::default()
            }),
            _ => Kept::default(),
        };
        if !kept.watches.is_empty() {
            self.update(|s| s.friend_watch.watches = kept.watches);
        }
    }

    /// Tests of several controllers in one process (they share one settings folder): the kept list counts as read, without
    /// reading the file another test may be writing, nor writing over it.
    #[cfg(test)]
    pub(super) fn friend_watch_loaded_for_tests(&self) {
        let mut rt = self.friend_watch.locked();
        (rt.loaded, rt.no_file) = (true, true);
    }

    /// Keeps the watches changed here, and tells the member's other devices (My devices), in ONE order under one lock: a
    /// snapshot older than one already noted or written is dropped whole — no note, no file (VERIFY5 B3: a delayed save never
    /// brings back what a newer one removed); then the change for the other devices is kept, then this computer's file (a crash
    /// between never leaves the list changed here and the change for the others lost; both are idempotent when done again).
    /// `stamp`: the Orbiters sign-in of the action (B1). Not kept (said): the file waits too and is written once it is.
    pub(super) fn friend_watch_save(&self, watches: &[Watch], ticket: u64, stamp: Option<super::devices::DevicesStamp>) {
        let _one = SAVE.locked();
        let newest = { let rt = self.friend_watch.locked(); rt.saved.max(rt.noted) };
        if ticket < newest {
            return;
        }
        if !self.devices_watches(watches, stamp) {
            return;
        }
        self.friend_watch.locked().noted = ticket;
        if self.friend_watch_write(watches, ticket).is_err() {
            self.notify(super::NoticeKind::Error, tr("Your friend alerts could not be saved on this computer. Free some space: they are saved again with the next change.").to_string());
        }
    }

    /// Keeps a snapshot of the watches (`ticket`: numbered where it was taken) as another device changed them (nothing is told
    /// back), in the same order: one older than the newest noted or written is never written after it (B1, B3). An error when
    /// they could not be written: the change from the other device is then not acknowledged, and applied (and saved) again.
    pub(super) fn friend_watch_keep(&self, watches: &[Watch], ticket: u64) -> Result<(), String> {
        let _one = SAVE.locked();
        let newest = { let rt = self.friend_watch.locked(); rt.saved.max(rt.noted) };
        if ticket < newest {
            return Ok(());
        }
        self.friend_watch_write(watches, ticket)
    }

    /// The file written (under [`SAVE`]).
    fn friend_watch_write(&self, watches: &[Watch], ticket: u64) -> Result<(), String> {
        #[cfg(test)]
        if FAIL_SAVE.with(|f| f.get()) {
            return Err("refused (test)".into()); // i18n: not shown (the log)
        }
        let kept = Kept { watches: watches.to_vec() };
        let written = serde_json::to_vec_pretty(&kept).map_err(std::io::Error::other).and_then(|bytes| {
            #[cfg(test)]
            if self.friend_watch.locked().no_file {
                return Ok(());
            }
            if let Some(dir) = file().parent() {
                std::fs::create_dir_all(dir)?;
            }
            orbiters_core::write_atomic(&file(), &bytes)
        });
        if written.is_ok() {
            self.friend_watch.locked().saved = ticket;
            #[cfg(test)]
            SAVES.with(|n| n.set(n.get() + 1));
        }
        written.map_err(|e| {
            orbiters_core::log_warn!("friend alerts: not saved ({e})", e = e); // i18n: not shown (the log)
            e.to_string()
        })
    }

    /// The friends list or the owner's place was published changed: the watches of the account on show are looked at, and
    /// what fired is told. Never while a publish holds its turn (it publishes again).
    pub(super) fn friend_watch_observe(&self, published: &Snapshot) {
        let Some(account) = live_account(published) else { return };
        // My devices: under the Orbiters member that snapshot was published for, only while it is the one signed in (B1).
        let stamp = self.devices_stamp_for(published.account.member.as_deref());
        if !published.friend_watch.watches.iter().any(|w| w.account == account) {
            return;
        }
        let mut fired: Vec<Fired> = Vec::new();
        let mut kept = None;
        let now = super::unix_ms();
        self.update_if(|s| {
            let Some(account) = live_account(s).map(str::to_string) else { return false };
            let mine = mine(s);
            let mut watches = s.friend_watch.watches.clone();
            let (changed, now_fired) = watches::observe(&mut watches, &account, &s.launcher.friends, mine.as_deref());
            if !changed {
                return false;
            }
            if let Some(last) = now_fired.last() {
                let mut rt = self.friend_watch.locked();
                rt.alerts += 1;
                rt.held = None;
                s.friend_watch.alert = Some(Alert { id: rt.alerts, friend: last.friend.clone(), text: last.says(), until_ms: now + ALERT_MS, for_ms: ALERT_MS, flow: false, ask: None, yes: String::new() });
            }
            s.friend_watch.watches = watches.clone();
            kept = Some((watches, friend_watch_ticket()));
            fired = now_fired;
            true
        });
        if let Some((watches, ticket)) = kept {
            self.friend_watch_save(&watches, ticket, stamp);
        }
        for f in fired {
            self.friend_alert_out(&f);
        }
    }

    /// What fired, told where the person is, **once**: on Windows by its card, with its sound; where no card may show (the sounds are off,
    /// "Do not disturb", a program fills the screen…) and on the other systems by the system's notification; else by the window.
    ///
    /// (Until batch 1310 Windows showed its own notification here, and the same alert came round as an entry of that friend's conversation,
    /// which had a sound and a card: twice the same news. Of several that fired together only the last had that card.)
    fn friend_alert_out(&self, fired: &Fired) {
        if cfg!(windows) {
            let card = crate::desktop_notify::DesktopNotice::alert(&fired.friend, &fired.name, fired.when, fired.contains.clone());
            if self.notify_sound_with(super::notify_sounds::Cue::Other, Some(&fired.friend), card).card {
                return;
            }
        }
        let text = fired.says();
        // (On a Mac a click on it opens that friend.)
        let route = crate::desktop_notify::social_user_route(&fired.friend);
        let shown = crate::system_notice::told_on("friend alerts", &text, tr("A friend alert you asked N4N0 for"), &route, false); // i18n: not shown (the log)
        if !shown {
            self.notify(NoticeKind::Info, text);
        }
    }

    /// A press on an alert or on the list.
    pub fn friend_watch_command(&self, command: Command) {
        match command {
            Command::Answer { ask, yes } => self.flows_answer(ask, yes),
            Command::Remove { id } => {
                // My devices: the Orbiters sign-in of the press (VERIFY5 B1).
                let stamp = self.devices_stamp();
                self.friend_watch_load();
                let mut kept = None;
                let mut gone = None;
                self.update_if(|s| {
                    let Some(at) = s.friend_watch.watches.iter().position(|w| w.id == id) else { return false };
                    gone = Some((at, s.friend_watch.watches.remove(at)));
                    kept = Some((s.friend_watch.watches.clone(), friend_watch_ticket()));
                    true
                });
                if let Some((watches, ticket)) = kept {
                    self.friend_watch.locked().gone = gone;
                    self.friend_watch_save(&watches, ticket, stamp);
                }
            }
            Command::Back { id } => {
                let stamp = self.devices_stamp();
                let Some((at, mut watch)) = self.friend_watch.locked().gone.take_if(|(_, w)| w.id == id) else { return };
                let mut kept = None;
                self.update_if(|s| {
                    // The same alert set again meanwhile, or another account's list.
                    let same = |w: &Watch| w.account == watch.account && w.friend == watch.friend && w.when == watch.when && w.contains == watch.contains;
                    if live_account(s) != Some(watch.account.as_str()) || s.friend_watch.watches.iter().any(same) {
                        return false;
                    }
                    let mine = mine(s);
                    // What came to hold meanwhile is told the next time.
                    watch.armed &= !s.launcher.friends.iter().find(|f| f.id == watch.friend).is_some_and(|f| watch.holds(f, mine.as_deref()));
                    let all = &mut s.friend_watch.watches;
                    if all.iter().any(|w| w.id == watch.id) {
                        watch.id = all.iter().map(|w| w.id).max().unwrap_or(0) + 1;
                    }
                    all.insert(at.min(all.len()), watch.clone());
                    kept = Some((all.clone(), friend_watch_ticket()));
                    true
                });
                if let Some((watches, ticket)) = kept {
                    self.friend_watch_save(&watches, ticket, stamp);
                }
            }
            Command::Watch { friend, when, contains, every } => {
                let _ = self.friend_watch_keep_for(&friend, when, contains.as_deref().and_then(watches::cleaned_contains), every);
            }
            Command::Switch { id, on } => {
                let stamp = self.devices_stamp();
                self.friend_watch_load();
                let mut kept = None;
                self.update_if(|s| {
                    let mine = mine(s);
                    let friends = s.launcher.friends.clone();
                    let Some(w) = s.friend_watch.watches.iter_mut().find(|w| w.id == id && w.on != on) else { return false };
                    w.on = on;
                    // Switched on while it already holds: told the next time it comes to hold, not at once.
                    if on {
                        w.armed = !friends.iter().find(|f| f.id == w.friend).is_some_and(|f| w.holds(f, mine.as_deref()));
                    }
                    kept = Some((s.friend_watch.watches.clone(), friend_watch_ticket()));
                    true
                });
                if let Some((watches, ticket)) = kept {
                    self.friend_watch_save(&watches, ticket, stamp);
                }
            }
            Command::Unwatch { friend, when } => {
                let stamp = self.devices_stamp();
                self.friend_watch_load();
                let mut kept = None;
                self.update_if(|s| {
                    let before = s.friend_watch.watches.len();
                    s.friend_watch.watches.retain(|w| !(w.friend == friend && w.when == when));
                    let changed = s.friend_watch.watches.len() != before;
                    if changed {
                        kept = Some((s.friend_watch.watches.clone(), friend_watch_ticket()));
                    }
                    changed
                });
                if let Some((watches, ticket)) = kept {
                    self.friend_watch_save(&watches, ticket, stamp);
                }
            }
            Command::Dismiss { id } => {
                self.update_if(|s| s.friend_watch.alert.take_if(|a| a.id == id).is_some());
            }
            Command::Held { id } => {
                let now = super::unix_ms();
                let first = {
                    let mut rt = self.friend_watch.locked();
                    match rt.held {
                        Some((held, at)) if held == id => at,
                        _ => {
                            rt.held = Some((id, now));
                            now
                        }
                    }
                };
                if now.saturating_sub(first) < HOLD_MAX_MS {
                    self.update_if(|s| match s.friend_watch.alert.as_mut().filter(|a| a.id == id) {
                        Some(a) => {
                            a.until_ms = now + a.for_ms;
                            true
                        }
                        None => false,
                    });
                }
            }
        }
    }

    /// The assistant's watch_friend: a watch kept on the friend `said` names, or what to tell the owner instead.
    pub(super) fn friend_watch_add(&self, said: &str, when: When, every: bool, contains: Option<String>) -> Result<Value, String> {
        let stamp = self.devices_stamp();
        self.friend_watch_load();
        let s = self.view();
        let account = live_account(&s).ok_or("Friend alerts watch the friends list of the VRChat account signed in in Orbiters - N4N0: none is signed in (Settings, VRChat account).")?.to_string(); // i18n: not shown
        let (id, name) = orbiters_n4n0_core::names::pick(said, s.launcher.friends.iter().map(|f| (f.id.as_str(), f.name.as_str())), |n| orbiters_n4n0_core::context::quoted(n, NAME_CHARS))?;
        let friend = s.launcher.friends.iter().find(|f| f.id == id).ok_or("No such friend.")?; // i18n: not shown
        let watch = Watch { by: SetBy::Assistant, id: 0, account: account.clone(), friend: id.clone(), name: name.clone(), when, every, made_at: now_s(), armed: true, fired: 0, contains: contains.and_then(|c| watches::cleaned_contains(&c)), on: true };
        if !watch.asks_something() {
            return Err("watch_friend needs a state or words of the status text.".into()); // i18n: not shown
        }
        if watch.holds(friend, mine(&s).as_deref()) {
            return Ok(json!({ "kept": false, "already_true": true, "friend": friend_json_for(friend, &s), "note": "It is already so: say it, nothing was kept." })); // i18n: not shown
        }
        let words = watch.contains.clone();
        let mut kept = Vec::new();
        let mut ticket = 0;
        self.update(|s| {
            let w = &mut s.friend_watch.watches;
            w.retain(|x| !(x.account == account && x.friend == id && x.when == when && x.contains == words));
            let next = w.iter().map(|x| x.id).max().unwrap_or(0) + 1;
            w.push(Watch { id: next, ..watch });
            let excess = w.len().saturating_sub(watches::MOST);
            w.drain(..excess);
            kept = w.clone();
            ticket = friend_watch_ticket();
        });
        self.friend_watch_save(&kept, ticket, stamp.clone());
        let told = if crate::system_notice::reach() == crate::system_notice::Reach::Yes {
            "a notification of the system (Windows, macOS, Linux's where installed), and in the headset while Orbiters' VR overlay runs" // i18n: not shown
        } else {
            "in the Orbiters window: this system has no notifications from the app yet" // i18n: not shown
        };
        Ok(json!({ "kept": true, "friend": data(&name, NAME_CHARS), "every_time": every, "told_by": told, "listed_on": "Notifications, at the top of the friends list (Home and Social), where it can be switched off or deleted" })) // i18n: not shown
    }

    /// A friend row's "Notify when…": an alert kept on the friend `friend` (their id on the list) for `when` and/or the words
    /// `contains`, once or `every` time. One already holding now (the friend is online already) is not fired at once: it fires
    /// the next time it comes to hold. One asking for nothing is not kept.
    pub(super) fn friend_watch_keep_for(&self, friend: &str, when: When, contains: Option<String>, every: bool) -> Result<(), String> {
        let stamp = self.devices_stamp();
        self.friend_watch_load();
        let s = self.view();
        let account = live_account(&s).ok_or("no VRChat account signed in")?.to_string(); // i18n: not shown (the log)
        let found = s.launcher.friends.iter().find(|f| f.id == friend).ok_or("not on the friends list")?; // i18n: not shown (the log)
        let mut watch = Watch { by: SetBy::Me, id: 0, account: account.clone(), friend: friend.to_string(), name: found.name.clone(), when, every, made_at: now_s(), armed: true, fired: 0, contains, on: true };
        if !watch.asks_something() {
            return Err("nothing to wait for".into()); // i18n: not shown (the log)
        }
        watch.armed = !watch.holds(found, mine(&s).as_deref());
        let words = watch.contains.clone();
        drop(s);
        let mut kept = Vec::new();
        let mut ticket = 0;
        self.update(|s| {
            let w = &mut s.friend_watch.watches;
            w.retain(|x| !(x.account == account && x.friend == friend && x.when == when && x.contains == words));
            let next = w.iter().map(|x| x.id).max().unwrap_or(0) + 1;
            w.push(Watch { id: next, ..watch });
            let excess = w.len().saturating_sub(watches::MOST);
            w.drain(..excess);
            kept = w.clone();
            ticket = friend_watch_ticket();
        });
        self.friend_watch_save(&kept, ticket, stamp);
        Ok(())
    }

    /// The assistant's watches: the alerts kept.
    pub(super) fn friend_watch_list(&self) -> Value {
        self.friend_watch_load();
        let s = self.view();
        let items: Vec<Value> = s
            .friend_watch
            .watches
            .iter()
            .map(|w| json!({ "ref": w.friend, "name": data(&w.name, NAME_CHARS), "when": w.when.key(), "status_contains": w.contains.as_deref().map(|c| data(c, NAME_CHARS)), "on": w.on, "every_time": w.every, "for_this_vrchat_account": live_account(&s) == Some(w.account.as_str()) }))
            .collect();
        json!({ "friends": items })
    }

    /// The assistant's stop_watching: the alerts about the friend `said` names (by the name kept, or the list's), or all.
    pub(super) fn friend_watch_stop(&self, said: Option<&str>) -> Result<Value, String> {
        let stamp = self.devices_stamp();
        self.friend_watch_load();
        let s = self.view();
        let ids: Vec<u64> = match said {
            None => s.friend_watch.watches.iter().map(|w| w.id).collect(),
            Some(said) => {
                let named = |w: &Watch| s.launcher.friends.iter().find(|f| f.id == w.friend).map_or(w.name.clone(), |f| f.name.clone());
                let people: Vec<(String, String)> = s.friend_watch.watches.iter().map(|w| (w.friend.clone(), named(w))).collect();
                let (friend, _) = orbiters_n4n0_core::names::pick(said, people.iter().map(|(i, n)| (i.as_str(), n.as_str())), |n| orbiters_n4n0_core::context::quoted(n, NAME_CHARS))
                    .map_err(|_| format!("No friend alert about {}.", orbiters_n4n0_core::context::quoted(said, NAME_CHARS)))?; // i18n: not shown
                s.friend_watch.watches.iter().filter(|w| w.friend == friend).map(|w| w.id).collect()
            }
        };
        if ids.is_empty() {
            return Ok(json!({ "stopped": 0, "note": "There were no friend alerts." })); // i18n: not shown
        }
        let mut kept = Vec::new();
        let mut ticket = 0;
        self.update(|s| {
            s.friend_watch.watches.retain(|w| !ids.contains(&w.id));
            kept = s.friend_watch.watches.clone();
            ticket = friend_watch_ticket();
        });
        self.friend_watch_save(&kept, ticket, stamp.clone());
        Ok(json!({ "stopped": ids.len() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::{Friend, Presence, Status as Vrc, Whereabouts};

    // (Shaped as VRChat's own ids: a friend's conversation keeps no other's entries, and an alert that came round as one was the second telling.)
    fn friend(status: Vrc) -> Friend {
        Friend { id: "usr_0e000000-0000-4000-8000-000000000001".into(), name: "Neris".into(), status, presence: Presence::InGame, whereabouts: Whereabouts::Private, ..Default::default() }
    }

    /// What this test would have had shown of `name`, whom no other test has (the sinks are the process's): the desktop's cards and the
    /// system's notifications, **both**, so that news told on one and the other counts twice.
    fn told_of(name: &str) -> Vec<String> {
        // (Of what is pushed there a Mac shows only what its host lets through: not a friend's alert, which is the system's notification already.)
        let shows = |c: &crate::desktop_notify::DesktopNotice| cfg!(not(target_os = "macos")) || crate::desktop_notify::mac_says(c).is_some();
        let cards = crate::desktop_notify::take_captured(|c| c.people.iter().any(|p| p.name == name)).into_iter().filter(shows).map(|c| format!("{}: {}", c.title, c.subtitle));
        cards.chain(crate::system_notice::take_shown_of(name).into_iter().map(|(title, _)| title)).collect()
    }

    fn told() -> Vec<String> {
        told_of("Neris")
    }

    fn shown(ctl: &Controller, status: Vrc) {
        ctl.update(|s| {
            s.launcher.source = Source::SignedIn { user_id: "usr_0e000000-0000-4000-8000-000000000009".into(), name: String::new() };
            s.launcher.friends = vec![friend(status), Friend { id: "usr_0e000000-0000-4000-8000-000000000002".into(), name: "Moth".into(), ..Default::default() }].into();
        });
    }

    /// The owner's "send me a notif when <friend> gets in blue": kept while the friend is orange, told once when the
    /// list (as VRChat's pipeline keeps it) says blue (the system's notification, the headset's band), then gone; every
    /// time fires again after the condition stopped holding; already true says so and keeps nothing; kept across a
    /// restart (a condition that came true meanwhile fires when the list comes back); the list's Stop and stop_watching
    /// remove them; the band's alert is held behind a menu and put away by its cross.
    #[test]
    fn a_friend_alert_fires_from_the_list_once_or_every_time_and_is_kept() {
        let _ = std::fs::remove_file(file());
        told();
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        // Without the VRChat account's live list: said, nothing kept.
        assert!(ctl.friend_watch_add("Neris", When::JoinMe, false, None).unwrap_err().contains("signed in"));
        shown(&ctl, Vrc::AskMe);
        let kept = ctl.friend_watch_add("neris", When::JoinMe, false, None).unwrap();
        assert_eq!(kept["kept"], true, "{kept}");
        let already = ctl.friend_watch_add("Neris", When::AskMe, false, None).unwrap();
        assert_eq!((already["kept"].as_bool(), already["already_true"].as_bool()), (Some(false), Some(true)), "orange now: said, not kept");
        assert!(ctl.friend_watch_add("Neirs", When::JoinMe, false, None).unwrap_err().contains("did you mean"));
        assert_eq!(ctl.view().friend_watch.watches.len(), 1);
        assert!(told().is_empty(), "nothing told yet");
        // VRChat says blue: told once, and gone.
        shown(&ctl, Vrc::JoinMe);
        let said = told();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("Neris") && (said[0].contains("blue") || said[0].contains("Join me")), "{said:?}");
        let s = ctl.view();
        assert!(s.friend_watch.watches.is_empty(), "once: gone");
        let alert = s.friend_watch.alert.clone().expect("the headset's band has it");
        assert!(alert.text.contains("Neris") && alert.text.contains("blue"), "{}", alert.text);
        shown(&ctl, Vrc::AskMe);
        shown(&ctl, Vrc::JoinMe);
        assert!(told().is_empty(), "not again");
        // The band: held behind a menu (its time waits), put away by its cross.
        let before = ctl.view().friend_watch.alert.clone().unwrap().until_ms;
        std::thread::sleep(std::time::Duration::from_millis(5));
        ctl.friend_watch_command(Command::Held { id: alert.id });
        assert!(ctl.view().friend_watch.alert.as_ref().unwrap().until_ms > before);
        ctl.friend_watch_command(Command::Dismiss { id: alert.id + 1 });
        assert!(ctl.view().friend_watch.alert.is_some(), "another alert's cross: nothing");
        ctl.friend_watch_command(Command::Dismiss { id: alert.id });
        assert!(ctl.view().friend_watch.alert.is_none());
        // Every time, kept across a restart: orange now, blue while the app was away fires when the list comes back.
        shown(&ctl, Vrc::AskMe);
        ctl.friend_watch_add("Neris", When::JoinMe, true, None).unwrap();
        ctl.friend_watch_add("Moth", When::Online, false, None).unwrap();
        drop(ctl);
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.friend_watch_load();
        assert_eq!(ctl.view().friend_watch.watches.len(), 2, "read back");
        shown(&ctl, Vrc::JoinMe);
        assert_eq!(told().len(), 1);
        shown(&ctl, Vrc::Active);
        shown(&ctl, Vrc::JoinMe);
        assert_eq!(told().len(), 1, "every time: again after it stopped holding");
        assert_eq!(ctl.view().friend_watch.watches.len(), 2, "every time stays");
        // The assistant's list and stop, and the page's Stop.
        let listed = ctl.friend_watch_list();
        assert_eq!(listed["friends"].as_array().unwrap().len(), 2);
        assert_eq!(ctl.friend_watch_stop(Some("moth")).unwrap()["stopped"], 1);
        let id = ctl.view().friend_watch.watches[0].id;
        ctl.friend_watch_command(Command::Remove { id });
        assert!(ctl.view().friend_watch.watches.is_empty());
        let kept: Kept = serde_json::from_str(&std::fs::read_to_string(file()).unwrap()).unwrap();
        assert!(kept.watches.is_empty(), "the file follows");
        // Stream V: no sign-in here, VRCX runs and writes its copy of the same account: the alert fires from it; a copy
        // nobody writes now watches nothing.
        let copy = |ctl: &Controller, status: Vrc, following: bool| {
            ctl.update(|s| {
                s.launcher.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: 0, following, account: "usr_0e000000-0000-4000-8000-000000000009".into() };
                s.launcher.friends = vec![friend(status)].into();
            });
        };
        copy(&ctl, Vrc::AskMe, true);
        ctl.friend_watch_add("Neris", When::JoinMe, false, None).unwrap();
        copy(&ctl, Vrc::JoinMe, false);
        assert!(told().is_empty(), "a copy VRCX no longer writes says nothing of now");
        copy(&ctl, Vrc::JoinMe, true);
        assert_eq!(told().len(), 1, "VRCX's live copy fires it");
        // A friend row's "Notify when…" (batch 1201 C round 3): in the game, every time; a friend online already is told the next
        // time they come online, not at once; their row's bell counts it.
        shown(&ctl, Vrc::Active);
        assert!(can_watch(&ctl.view()));
        ctl.friend_watch_command(Command::Watch { friend: "usr_0e000000-0000-4000-8000-000000000001".into(), when: When::Online, contains: None, every: true });
        assert_eq!((watched(&ctl.view(), "usr_0e000000-0000-4000-8000-000000000001"), watched(&ctl.view(), "usr_0e000000-0000-4000-8000-000000000002")), (1, 0));
        assert!(told().is_empty(), "online already: not told at once");
        ctl.update(|s| s.launcher.friends = vec![Friend { presence: Presence::Offline, ..friend(Vrc::Active) }].into());
        shown(&ctl, Vrc::Active);
        let said = told();
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(watched(&ctl.view(), "usr_0e000000-0000-4000-8000-000000000001"), 1, "every time: kept");
        ctl.friend_watch_command(Command::Unwatch { friend: "usr_0e000000-0000-4000-8000-000000000001".into(), when: When::Online });
        assert_eq!(watched(&ctl.view(), "usr_0e000000-0000-4000-8000-000000000001"), 0);
        // Words of the status text with a state, both to hold; switched off it tells nothing and stays listed; on again, the next time.
        let status = |ctl: &Controller, status: Vrc, text: &str| {
            ctl.update(|s| {
                s.launcher.source = Source::SignedIn { user_id: "usr_0e000000-0000-4000-8000-000000000009".into(), name: String::new() };
                s.launcher.friends = vec![Friend { status_text: text.into(), ..friend(status) }].into();
            });
        };
        status(&ctl, Vrc::AskMe, "afk");
        ctl.friend_watch_command(Command::Watch { friend: "usr_0e000000-0000-4000-8000-000000000001".into(), when: When::JoinMe, contains: Some("  Gaming ".into()), every: true });
        let id = ctl.view().friend_watch.watches.iter().find(|w| w.contains.as_deref() == Some("Gaming")).expect("kept with its words").id;
        assert_eq!(pending(&ctl.view()), 1);
        status(&ctl, Vrc::JoinMe, "afk");
        assert!(told().is_empty(), "blue, but not the words");
        status(&ctl, Vrc::JoinMe, "late night GAMING");
        let said = told();
        assert!(said.len() == 1 && said[0].contains("Gaming"), "{said:?}");
        ctl.friend_watch_command(Command::Switch { id, on: false });
        assert_eq!(pending(&ctl.view()), 0);
        status(&ctl, Vrc::AskMe, "afk");
        status(&ctl, Vrc::JoinMe, "gaming");
        assert!(told().is_empty(), "off: nothing");
        assert_eq!(watched(&ctl.view(), "usr_0e000000-0000-4000-8000-000000000001"), 1, "off, still listed");
        ctl.friend_watch_command(Command::Switch { id, on: true });
        status(&ctl, Vrc::JoinMe, "gaming");
        assert!(told().is_empty(), "on again while it holds: not at once");
        status(&ctl, Vrc::AskMe, "afk");
        status(&ctl, Vrc::JoinMe, "gaming");
        assert_eq!(told().len(), 1, "the next time");
        // Asking for nothing keeps nothing.
        ctl.friend_watch_command(Command::Watch { friend: "usr_0e000000-0000-4000-8000-000000000001".into(), when: When::Any, contains: Some("   ".into()), every: true });
        assert_eq!(watched(&ctl.view(), "usr_0e000000-0000-4000-8000-000000000001"), 1);
        ctl.friend_watch_command(Command::Remove { id });
        assert_eq!(watched(&ctl.view(), "usr_0e000000-0000-4000-8000-000000000001"), 0);
        // Several at once: each of them, once (on Windows only the last had a card, and each a notification of Windows' beside it).
        let pair = |presence: Presence| {
            ctl.update(|s| s.launcher.friends = vec![Friend { id: "usr_0e000000-0000-4000-8000-000000000003".into(), name: "Ylva".into(), presence, ..friend(Vrc::Active) }, Friend { id: "usr_0e000000-0000-4000-8000-000000000004".into(), name: "Orrin".into(), presence, ..friend(Vrc::Active) }].into());
        };
        pair(Presence::Offline);
        for who in ["usr_0e000000-0000-4000-8000-000000000003", "usr_0e000000-0000-4000-8000-000000000004"] {
            ctl.friend_watch_command(Command::Watch { friend: who.into(), when: When::Online, contains: None, every: false });
        }
        pair(Presence::InGame);
        for name in ["Ylva", "Orrin"] {
            assert_eq!(told_of(name).len(), 1, "{name}");
        }
        // No card where the sounds are off, and the system's notification refused (a Mac whose System Settings turn the app's off, a program outside its
        // application, a toast that failed): the window's own notice tells it instead (Mac round 2).
        let wren = |presence| Friend { id: "usr_0e000000-0000-4000-8000-000000000005".into(), name: "Tovik".into(), presence, ..friend(Vrc::Active) };
        ctl.update(|s| {
            s.launcher.source = Source::SignedIn { user_id: "usr_0e000000-0000-4000-8000-000000000009".into(), name: String::new() };
            s.launcher.friends = vec![wren(Presence::Offline)].into();
            s.settings.sounds.on = false;
        });
        let _ = ctl.take_notices();
        crate::system_notice::fail_for("Tovik");
        ctl.friend_watch_command(Command::Watch { friend: "usr_0e000000-0000-4000-8000-000000000005".into(), when: When::Online, contains: None, every: false });
        ctl.update(|s| s.launcher.friends = vec![wren(Presence::InGame)].into());
        assert!(told_of("Tovik").is_empty(), "no card, and refused: nothing of the system's");
        let notices = ctl.take_notices();
        assert!(notices.iter().any(|n| matches!(n, crate::controller::Notice::Toast { message, .. } if message.contains("Tovik"))), "the window tells it: {notices:?}");
        let _ = std::fs::remove_file(file());
    }
}
