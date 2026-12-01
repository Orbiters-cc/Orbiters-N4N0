//! Social (batch 1201 D, Enzo: "In Orbiters N4N0 desktop, the N4N0 tab will be replaced by a new tab 'Social' where the
//! user will be able to chat with people … all the requests, invites and boops will appear in the chat history"; "Being
//! able to see the instances history on everyone in the room or any friend").
//!
//! What passed between the person and each friend, and where people were, kept on this computer for each VRChat account
//! (`orbiters_core::social`): looked at each time the state the friends list is part of is published
//! ([`Controller::social_observe`], from [`Controller::publish`]), as the friend alerts are. Nothing more is asked of VRChat
//! for it. What the person sends goes through the friends list's own sends (`launcher.rs`), which write it here once VRChat
//! took it ([`Controller::social_sent`]). An instances history is read on a press, from what was kept here and VRCX's and
//! VRCNext's own logs on this computer ([`Command::History`]). Nothing of it leaves the computer.

use super::Controller;
use crate::state::Snapshot;
use orbiters_core::launcher::Source;
use orbiters_core::locks::*;
use orbiters_core::social::{self, Entry, Kind, Log, Read, SeenVideo, Visit, Way};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The entries of one conversation the state carries (the newest); the file keeps more.
pub const THREAD_SHOWN: usize = 60;
/// Places alone are written at most this often (a friend moving is no reason to write the file each time).
const PLACES_EVERY: Duration = Duration::from_secs(60);

/// A press of the Social tab or of its window in the overlay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// The instances history of a person (a friend, someone in the room).
    History { person: String },
    /// The history put away.
    CloseHistory,
}

/// What the Social tab and the overlay's Social window read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// The VRChat account it is of.
    pub account: Option<String>,
    /// Each person's newest entries, oldest first.
    pub threads: BTreeMap<String, Vec<Entry>>,
    /// The people with an entry, the newest conversation first, and its time.
    pub recent: Vec<(String, i64)>,
    /// Names of people met who are not in the friends list.
    pub names: BTreeMap<String, String>,
    /// The instances history asked for.
    pub history: Option<History>,
}

/// Someone's instances history, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub person: String,
    pub visits: Vec<Visit>,
    /// Which apps' logs were read.
    pub read: Read,
    /// The videos seen together, newest first (what the app saw in the room, and the video history's plays matched to the
    /// visits together).
    #[serde(default)]
    pub videos: Vec<SeenVideo>,
    /// Still being read.
    pub loading: bool,
}

#[derive(Default)]
pub(super) struct Runtime {
    /// The log of the account observed last.
    log: Option<Log>,
    /// The friend alert written last (its number).
    alert: Option<u64>,
    /// Places changed since the file was written, and when it was.
    places_dirty: bool,
    written: Option<Instant>,
    /// The history asked last (its number): an older answer is dropped.
    asked: u64,
}

/// The VRChat account whose live list is on show: signed in here, or VRCX's / VRCNext's copy while that app follows VRChat.
pub fn account_of(s: &Snapshot) -> Option<&str> {
    match &s.launcher.source {
        Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id),
        Source::Database { following: true, account, .. } if !account.is_empty() => Some(account),
        _ => None,
    }
}

/// The instance the person is in now (`wrld_…:…`), while VRChat runs here and has arrived there.
pub fn own_instance(s: &Snapshot) -> Option<String> {
    let w = &s.vrchat.world;
    if !(s.vrchat.running && w.in_world) {
        return None;
    }
    let (world, instance) = (w.world_id.as_deref()?, w.instance.as_deref()?);
    orbiters_core::vrchat_launch::is_destination(world, instance).then(|| format!("{world}:{instance}"))
}

fn now() -> i64 {
    orbiters_core::launcher_seen::now()
}

/// What the state carries of `log`.
fn status_of(log: &Log, history: Option<History>) -> Status {
    let threads = log.entries.iter().map(|(p, e)| (p.clone(), e[e.len().saturating_sub(THREAD_SHOWN)..].to_vec())).collect();
    let recent = log.recent().into_iter().map(|(p, at)| (p.to_string(), at)).collect();
    Status { account: Some(log.account.clone()), threads, recent, names: log.names.clone(), history }
}

/// Looks at a published state: what came in, where friends are, who is in the room, an alert that fired. Returns whether
/// the conversations changed (the places alone do not show until a history is asked).
pub fn observe(log: &mut Log, s: &Snapshot, alert_seen: &mut Option<u64>, now: i64) -> (bool, bool) {
    let mut entries = false;
    let mut places = false;
    for (person, entry) in social::received(&s.launcher) {
        entries |= log.add(&person, entry);
    }
    for (person, visit) in social::places(&s.launcher, now) {
        places |= log.saw(&person, visit);
    }
    let w = &s.vrchat.world;
    if s.vrchat.running && w.in_world && w.arrived {
        if let (Some(world), Some(instance)) = (w.world_id.as_deref(), w.instance.as_deref()) {
            let name = w.world_name.clone().unwrap_or_default();
            let account = log.account.clone();
            // What a world's player plays now, seen with everyone in the room.
            let playing = w.last_video.as_ref().map(|v| SeenVideo { at: v.at.map_or(now, |t| t as i64), url: v.url.clone(), world: name.clone(), exact: true });
            for (person, shown, visit) in social::met(&w.players, world, &name, instance, Some(&account), now) {
                places |= log.saw(&person, visit);
                if let Some(video) = &playing {
                    places |= log.watched(&person, video.clone());
                }
                if s.launcher.friend(&person).is_none() && log.names.get(&person) != Some(&shown) {
                    log.names.insert(person, shown);
                    entries = true;
                }
            }
        }
    }
    if let Some(alert) = &s.friend_watch.alert {
        if *alert_seen != Some(alert.id) {
            *alert_seen = Some(alert.id);
            let entry = Entry { id: format!("alert-{now}-{}", alert.id), at: now, way: Way::In, kind: Kind::Alert { text: alert.text.clone() } };
            entries |= log.add(&alert.friend, entry);
        }
    }
    (entries, places)
}

impl Controller {
    /// Looks at what was published (the friends list, the room, an alert): see [`observe`]. The account's file is read the
    /// first time, written when a conversation changed, and at most once a minute for places alone.
    pub(super) fn social_observe(&self, published: &Snapshot) {
        let Some(account) = account_of(published).map(str::to_string) else { return };
        let path = social::file(&account);
        let (entries, write) = {
            let mut rt = self.social.locked();
            if rt.log.as_ref().is_none_or(|l| l.account != account) {
                rt.log = Some(social::load(&path, &account));
                rt.places_dirty = false;
                rt.written = None;
                rt.alert = published.friend_watch.alert.as_ref().map(|a| a.id);
            }
            let Runtime { log, alert, .. } = &mut *rt;
            let Some(log) = log.as_mut() else { return };
            let (entries, places) = observe(log, published, alert, now());
            rt.places_dirty |= places;
            let due = rt.written.is_none_or(|t| t.elapsed() >= PLACES_EVERY);
            let write = (entries || (rt.places_dirty && due)).then(|| rt.log.clone()).flatten();
            if write.is_some() {
                rt.places_dirty = false;
                rt.written = Some(Instant::now());
            }
            (entries.then(|| rt.log.clone()).flatten(), write)
        };
        if let Some(log) = write {
            self.social_write(&path, &log);
        }
        let first = published.social.account.as_deref() != Some(account.as_str());
        let shown = if entries.is_some() { entries } else if first { self.social.locked().log.clone() } else { None };
        if let Some(log) = shown {
            self.update(|s| {
                // A history asked for another account's list goes with it.
                let history = s.social.history.clone().filter(|_| s.social.account.as_deref() == Some(log.account.as_str()));
                s.social.set(status_of(&log, history));
            });
        }
    }

    fn social_write(&self, path: &std::path::Path, log: &Log) {
        if let Err(e) = social::save(path, log) {
            orbiters_core::log_warn!("social: {path} could not be written ({e})", path = path.display(), e = e); // i18n: not shown (the log)
        }
    }

    /// Something the person sent that VRChat took (a boop, an invite, an invite request), written in that friend's
    /// conversation of the account it went with.
    pub(super) fn social_sent(&self, account: &str, to: &str, kind: Kind) {
        let path = social::file(account);
        let at = now();
        let log = {
            let mut rt = self.social.locked();
            if rt.log.as_ref().is_none_or(|l| l.account != account) {
                rt.log = Some(social::load(&path, account));
                rt.places_dirty = false;
            }
            let Some(log) = rt.log.as_mut() else { return };
            let id = format!("out-{}-{}", super::unix_ms(), log.entries.get(to).map_or(0, Vec::len));
            if !log.add(to, Entry { id, at, way: Way::Out, kind }) {
                return;
            }
            log.clone()
        };
        self.social_write(&path, &log);
        self.update(|s| {
            let history = s.social.history.clone();
            s.social.set(status_of(&log, history));
        });
    }

    /// A press of the Social tab or window.
    pub fn social_command(self: &super::Shared, command: Command) {
        match command {
            Command::CloseHistory => {
                self.update(|s| {
                    let mut status = (*s.social).clone();
                    status.history = None;
                    s.social.set(status);
                });
            }
            Command::History { person } => {
                if !orbiters_core::vrchat_accounts::is_user_id(&person) {
                    return;
                }
                let Some(account) = account_of(&self.view()).map(str::to_string) else { return };
                let (asked, own, seen) = {
                    let mut rt = self.social.locked();
                    rt.asked += 1;
                    let log = rt.log.as_ref().filter(|l| l.account == account);
                    let own = log.and_then(|l| l.places.get(&person).cloned()).unwrap_or_default();
                    let seen = log.and_then(|l| l.videos.get(&person).cloned()).unwrap_or_default();
                    (rt.asked, own, seen)
                };
                // At once what this computer kept, then with what the apps' logs add.
                let shown = social::history(&own, Vec::new(), social::HISTORY_MOST);
                self.update(|s| {
                    let mut status = (*s.social).clone();
                    let videos = social::videos_together(&seen, &shown, &[]);
                    status.history = Some(History { person: person.clone(), visits: shown, read: Read::default(), loading: true, videos });
                    s.social.set(status);
                });
                let weak = std::sync::Arc::downgrade(self);
                let _ = std::thread::Builder::new()
                    .name("social-history".into())
                    .spawn(move || {
                        let (others, read) = social::local_history(&account, &person);
                        let visits = social::history(&own, others, social::HISTORY_MOST);
                        let played = orbiters_core::video_history::History::load(&orbiters_core::video_history::history_file()).videos;
                        let videos = social::videos_together(&seen, &visits, &played);
                        let Some(ctl) = weak.upgrade() else { return };
                        if ctl.social.locked().asked != asked {
                            return;
                        }
                        ctl.update(|s| {
                            if s.social.history.as_ref().is_none_or(|h| h.person != person) {
                                return;
                            }
                            let mut status = (*s.social).clone();
                            status.history = Some(History { person: person.clone(), visits, read, loading: false, videos });
                            s.social.set(status);
                        });
                    });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::launcher::{Boop, Friend, Whereabouts};

    const ME: &str = "usr_cccccccc-cccc-cccc-cccc-cccccccccccc";
    const A: &str = "usr_aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    const STRANGER: &str = "usr_dddddddd-dddd-dddd-dddd-dddddddddddd";
    const WORLD: &str = "wrld_11111111-1111-1111-1111-111111111111";
    const INSTANCE: &str = "12345~region(eu)";

    fn snapshot() -> Snapshot {
        let mut s = Snapshot::new(Default::default());
        let mut launcher = orbiters_core::launcher::LauncherState { source: Source::SignedIn { user_id: ME.into(), name: "Me".into() }, ..Default::default() };
        launcher.friends.push(Friend { id: A.into(), name: "Nova".into(), ..Default::default() });
        s.launcher.set(launcher);
        s
    }

    #[test]
    fn a_boop_an_alert_and_the_room_become_the_history_once() {
        let mut s = snapshot();
        let mut l = (*s.launcher).clone();
        l.boops.push(Boop { id: "not_1".into(), from_id: A.into(), from_name: "Nova".into(), from_icon: String::new(), emoji: None, received_at: 10 });
        l.friends[0].whereabouts = Whereabouts::World(orbiters_core::launcher_feed::place(&format!("{WORLD}:777"), "Cafe").unwrap());
        s.launcher.set(l);
        s.friend_watch.alert = Some(crate::controller::friend_watch::Alert { id: 4, friend: A.into(), text: "Nova is online".into(), until_ms: 0, for_ms: 0 });
        let mut world = (*s.vrchat.world).clone();
        world.world_id = Some(WORLD.into());
        world.world_name = Some("Lounge".into());
        world.instance = Some(INSTANCE.into());
        world.in_world = true;
        world.arrived = true;
        world.players.insert(ME.into(), "Me".into());
        world.players.insert(STRANGER.into(), "Pebble".into());
        s.vrchat.world.set(world);
        s.vrchat.running = true;

        let mut log = Log::new(ME);
        let mut alert = None;
        let (entries, places) = observe(&mut log, &s, &mut alert, 100);
        assert!(entries && places);
        assert_eq!(log.entries[A].len(), 2, "the boop and the alert");
        assert_eq!(log.places[A].len(), 1, "where the list said Nova is");
        assert!(log.places[STRANGER][0].together, "met in the room");
        assert!(!log.places.contains_key(ME), "never the person themself");
        assert_eq!(log.names.get(STRANGER).map(String::as_str), Some("Pebble"), "a name for someone who is no friend");
        assert_eq!(observe(&mut log, &s, &mut alert, 120), (false, false), "nothing new: nothing written");
        let status = status_of(&log, None);
        assert_eq!(status.recent[0].0, A);
        assert_eq!(status.account.as_deref(), Some(ME));
    }

    #[test]
    fn invites_go_only_to_an_instance_the_person_is_in() {
        let mut s = snapshot();
        assert_eq!(own_instance(&s), None);
        let mut world = (*s.vrchat.world).clone();
        world.world_id = Some(WORLD.into());
        world.instance = Some(INSTANCE.into());
        world.in_world = true;
        s.vrchat.world.set(world);
        assert_eq!(own_instance(&s), None, "VRChat is not running");
        s.vrchat.running = true;
        assert_eq!(own_instance(&s).as_deref(), Some(format!("{WORLD}:{INSTANCE}").as_str()));
    }

    #[test]
    fn a_stale_copy_s_account_records_nothing() {
        let mut s = snapshot();
        assert_eq!(account_of(&s), Some(ME));
        let mut l = (*s.launcher).clone();
        l.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: 0, following: false, account: ME.into() };
        s.launcher.set(l);
        assert_eq!(account_of(&s), None);
    }
}
