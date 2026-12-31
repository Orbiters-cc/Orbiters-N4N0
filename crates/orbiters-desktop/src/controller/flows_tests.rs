//! The flows as the service runs them, from the friends list it publishes to what it does, against a VRChat made up of recorded answers: nothing
//! here reaches VRChat, plays a sound or touches a folder of the person's (`automations::open_store`: one of its own in tests).

use super::*;
use crate::automations_view::Command;
use orbiters_core::launcher::{Friend, Invite, Presence, Source, Whereabouts};
use orbiters_core::settings::Settings;
use orbiters_n4n0_core::automations::{Act, Condition, Rule, Trigger, Why};
use orbiters_n4n0_core::flows::{Check, Clock, More, Start};
use orbiters_n4n0_core::watches::When;
use serde_json::json;
use std::sync::{Arc, Mutex};

pub(in crate::controller) const KIRA: &str = "usr_00000000-0000-4000-8000-00000000bb01";
pub(in crate::controller) const MOSS: &str = "usr_00000000-0000-4000-8000-00000000bb02";
const PIP: &str = "usr_00000000-0000-4000-8000-00000000bb03";

type Calls = Arc<Mutex<Vec<(String, String)>>>;

/// An account of the test's own (its store with it, gone when the test ends).
pub(in crate::controller) struct Kit {
    pub(in crate::controller) ctl: Shared,
    pub(in crate::controller) me: String,
    calls: Calls,
}

impl Drop for Kit {
    fn drop(&mut self) {
        self.ctl.automations_load(None);
        forget(&self.me);
    }
}

fn forget(account: &str) {
    let _ = std::fs::remove_dir_all(crate::controller::automations::test_folder(account));
}

fn account(n: u32) -> String {
    format!("usr_00000000-0000-4000-8000-0000000c{n:04x}")
}

pub(in crate::controller) fn kit(n: u32, replies: Vec<(u16, serde_json::Value)>) -> Kit {
    let me = account(n);
    forget(&me);
    kit_of(me, replies)
}

/// [`kit`] on the store the account has.
pub(in crate::controller) fn kit_of(me: String, replies: Vec<(u16, serde_json::Value)>) -> Kit {
    let ctl = Controller::new(Settings::default());
    ctl.friend_watch_loaded_for_tests();
    let (_, calls) = ctl.test_vrchat_as(&me, replies);
    let kit = Kit { ctl, me, calls };
    kit.sign_in(&kit.me);
    kit
}

/// Nobody signed in yet, with the stores in the folder `social`.
pub(in crate::controller) fn kit_in(social: &std::path::Path, me: String, replies: Vec<(u16, serde_json::Value)>) -> Kit {
    let ctl = Controller::new(Settings::default());
    ctl.friend_watch_loaded_for_tests();
    ctl.automations.locked().social = Some(social.to_path_buf());
    let (_, calls) = ctl.test_vrchat_as(&me, replies);
    Kit { ctl, me, calls }
}

pub(in crate::controller) fn person(id: &str) -> Person {
    Person::new(id, match id { KIRA => "Kira", MOSS => "Moss", _ => "Pip" })
}

pub(in crate::controller) fn friend(id: &str, presence: Presence) -> Friend {
    Friend { id: id.into(), name: person(id).name, status: Dot::Active, presence, whereabouts: Whereabouts::Private, ..Default::default() }
}

pub(in crate::controller) fn tell() -> Step {
    Step::Tell { text: String::new() }
}

pub(in crate::controller) fn only(ids: &[&str]) -> Who {
    Who::People { people: ids.iter().map(|i| person(i)).collect() }
}

fn online(who: Who) -> Start {
    Start::Friend { who, when: When::Online, contains: None }
}

impl Kit {
    pub(in crate::controller) fn sign_in(&self, me: &str) {
        self.ctl.update(|s| {
            s.launcher.source = Source::SignedIn { user_id: me.into(), name: "Me".into() };
            s.launcher.me = Some(Friend { id: me.into(), name: "Me".into(), status: Dot::Active, presence: Presence::InGame, ..Default::default() });
            s.launcher.mine = Some(orbiters_core::launcher::MyProfile { loaded: true, ..Default::default() });
        });
    }

    /// The friends list as VRChat's connection would have it published.
    pub(in crate::controller) fn friends(&self, now: &[(&str, Presence)]) {
        self.ctl.update(|s| s.launcher.friends = now.iter().map(|(id, p)| friend(id, *p)).collect::<Vec<_>>().into());
    }

    pub(in crate::controller) fn in_a_room(&self) {
        let me = self.me.clone();
        self.ctl.update(|s| {
            let w = &mut s.vrchat.world;
            w.world_id = Some("wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b".into());
            w.instance = Some(format!("12345~private({me})~region(eu)"));
            (w.in_world, w.arrived, w.local_player) = (true, true, Some("Me".into()));
            w.players.insert(me.clone(), "Me".into());
            s.vrchat.running = true;
        });
    }

    pub(in crate::controller) fn asks_for_an_invite(&self, request: &str, from: &str) {
        self.ctl.update(|s| s.launcher.invites.push(Invite { id: request.into(), kind: InviteKind::Request, from_id: from.into(), from_name: person(from).name, from_icon: String::new(), place: None, message: String::new(), received_at: now_s(), photo: None }));
    }

    /// A press on Turn on.
    pub(in crate::controller) fn on(&self, flow: Flow) -> u64 {
        self.ctl.automations_do(Command::SaveFlow { flow: Box::new(Flow { on: true, ..flow }), instead_of: None, token: 7 }, SetBy::Me).unwrap();
        let saved = self.ctl.view().automations.saved.expect("told back");
        assert_eq!(saved.token, 7);
        saved.id
    }

    pub(in crate::controller) fn flow(&self, id: u64) -> Flow {
        self.ctl.view().automations.flows.iter().find(|f| f.id == id).cloned().expect("on the list")
    }

    pub(in crate::controller) fn turn(&self) -> Option<Duration> {
        self.ctl.flows_turn()
    }

    pub(in crate::controller) fn went(&self) -> Vec<Went> {
        self.ctl.view().automations.ran.iter().map(|r| r.went.clone()).collect()
    }

    pub(in crate::controller) fn band(&self) -> Option<Alert> {
        self.ctl.view().friend_watch.alert.clone()
    }

    /// What was asked of VRChat, by its path.
    pub(in crate::controller) fn asked(&self) -> Vec<String> {
        self.calls.lock().unwrap().iter().map(|(m, u)| format!("{m} {}", u.trim_start_matches("https://api.vrchat.cloud/api/1"))).collect()
    }
}

pub(in crate::controller) fn ok() -> (u16, serde_json::Value) {
    (200, json!({}))
}

/// On a Mac what a flow tells is macOS's notification alone: a click on it opens this page (its question is answered there), and it is
/// silent when N4N0's own sound played.
#[cfg(target_os = "macos")]
#[test]
fn a_mac_is_told_once_and_a_click_opens_the_page() {
    let k = kit(41, Vec::new());
    k.ctl.update(|s| s.settings.sounds.on = false);
    k.ctl.flows_desktop("Told without a sound", Played::Cue(Cue::Other), None);
    let page = super::super::assistant::AUTOMATION.to_string();
    assert_eq!(crate::system_notice::take_routed_of("Told without a sound"), [("Told without a sound".into(), page.clone(), false)]);
    k.ctl.update(|s| s.settings.sounds.on = true);
    // (A sound of another test may just have played: two are never that close.)
    let sounded = (0..40).any(|_| {
        k.ctl.flows_desktop("Told with a sound", Played::Cue(Cue::Other), None);
        let told = crate::system_notice::take_routed_of("Told with a sound");
        assert!(told.len() == 1 && told[0].1 == page, "{told:?}");
        std::thread::sleep(Duration::from_millis(if told[0].2 { 0 } else { 200 }));
        told[0].2
    });
    assert!(sounded, "macOS's sound never played over ours");
    crate::system_notice::take_shown_of("Told with");
}

/// "When Kira comes online, tell me in VR", as a person would make it: told on the band and written down, once per time they come; asked of
/// nobody. A friend who is there already when it is turned on is no news.
#[test]
fn a_friend_coming_online_is_told_and_written_down() {
    let k = kit(1, vec![]);
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::Offline)]);
    let id = k.on(Flow::new(online(only(&[KIRA])), vec![tell()]));
    assert_eq!(k.turn(), None, "nothing to wait for: asleep until a friend moves");
    assert!(k.band().is_none(), "there already: no news");
    k.friends(&[(KIRA, Presence::Offline), (MOSS, Presence::Offline)]);
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::InGame)]);
    assert!(k.band().is_none(), "told by the task, never while the list is published");
    assert_eq!(k.turn(), None);
    let band = k.band().expect("told");
    assert!(band.flow && band.ask.is_none() && band.text.contains("Kira") && !band.text.contains("Moss"), "{band:?}");
    assert_eq!(k.went(), [Went::Done]);
    assert_eq!((k.flow(id).ran, k.flow(id).on), (1, true));
    // The same list again: nothing more.
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::InGame)]);
    k.turn();
    assert_eq!(k.went().len(), 1);
    assert!(k.asked().is_empty(), "VRChat is asked nothing: {:?}", k.asked());
}

/// Two friends who come right after each other are one message that grows, on the same band; one that runs once is off after it.
#[test]
fn friends_who_come_together_are_one_message_and_once_is_once() {
    let k = kit(2, vec![]);
    k.friends(&[(KIRA, Presence::Offline), (MOSS, Presence::Offline), (PIP, Presence::Offline)]);
    let many = k.on(Flow::new(online(Who::Anyone), vec![tell()]));
    let once = k.on(Flow { once: true, ..Flow::new(online(only(&[KIRA])), vec![Step::Sound { sound: Sound::Boop }]) });
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::Offline), (PIP, Presence::Offline)]);
    k.turn();
    let first = k.band().unwrap();
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::InGame), (PIP, Presence::Offline)]);
    k.turn();
    let second = k.band().unwrap();
    assert_eq!(second.id, first.id, "the same band");
    assert!(second.text.contains("Kira") && second.text.contains("Moss"), "{}", second.text);
    assert_eq!((k.flow(once).on, k.flow(once).ran, k.flow(many).ran), (false, 1, 2));
}

/// A flow's own words are what is told, blanks filled; and its status step asks VRChat for that once, not at all when it is so already.
#[test]
fn a_status_is_set_once_and_the_own_words_are_told() {
    let me = account(3);
    let k = kit(3, vec![(200, json!({ "id": me, "status": "join me" }))]);
    k.friends(&[(KIRA, Presence::Offline), (MOSS, Presence::Offline)]);
    k.on(Flow::new(online(only(&[KIRA, MOSS])), vec![Step::Tell { text: "{friend} is here, come!".into() }, Step::Status { status: Dot::JoinMe }]));
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::Offline)]);
    k.turn();
    assert_eq!(k.band().unwrap().text, "Kira is here, come!");
    assert_eq!(k.asked(), [format!("PUT /users/{me}")]);
    assert_eq!(k.ctl.view().launcher.me.as_ref().unwrap().status, Dot::JoinMe);
    // Started once more, by someone else (the same person within two seconds is once).
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::InGame)]);
    k.turn();
    assert_eq!(k.went(), [Went::Done, Went::Done]);
    assert_eq!(k.asked().len(), 1, "so already: nothing asked");
}

/// VRChat refuses the first step: its own words are kept, what follows does not run, and the flow stays on with the failure on it.
#[test]
fn what_vrchat_refuses_ends_the_run_and_says_why() {
    let k = kit(4, vec![(400, json!({ "error": { "message": "Status is locked for now", "status_code": 400 } }))]);
    k.friends(&[(KIRA, Presence::Offline)]);
    let id = k.on(Flow::new(online(only(&[KIRA])), vec![Step::Status { status: Dot::Busy }, tell()]));
    k.friends(&[(KIRA, Presence::InGame)]);
    k.turn();
    let Some(Went::Failed { step: 0, text }) = k.went().first().cloned() else { panic!("{:?}", k.went()) };
    assert!(text.contains("Status is locked"), "{text}");
    assert!(k.band().is_none(), "the step after it did not run");
    assert!(k.flow(id).on && matches!(k.flow(id).last, Some(Last { went: Went::Failed { .. }, .. })));
    assert_eq!(k.ctl.view().launcher.me.as_ref().unwrap().status, Dot::Active);
}

/// A friend the person named asks for an invite: invited at once into the account's instance, their request put away, and never again for the same
/// request, after a restart either.
#[test]
fn someone_named_who_asks_is_invited_once_whatever_restarts() {
    let k = kit(5, vec![ok(), ok(), ok()]);
    k.in_a_room();
    let id = k.on(Flow::new(Start::InviteRequest { who: only(&[KIRA]) }, vec![Step::Invite, tell()]));
    k.asks_for_an_invite("not_named", KIRA);
    k.turn();
    assert_eq!(k.asked().iter().filter(|c| c.starts_with(&format!("POST /invite/{KIRA}"))).count(), 1, "{:?}", k.asked());
    assert_eq!(k.went(), [Went::Done]);
    assert!(k.ctl.view().launcher.invites.is_empty(), "its request is put away");
    assert!(k.ctl.view().automations.asks.is_empty(), "never asked: they are named");
    // The service starts again, and VRChat lists the request still.
    let again = Controller::new(Settings::default());
    again.friend_watch_loaded_for_tests();
    let (_, calls) = again.test_vrchat_as(&k.me, vec![ok(), ok()]);
    let after = std::mem::ManuallyDrop::new(Kit { ctl: again, me: k.me.clone(), calls });
    after.sign_in(&k.me);
    after.in_a_room();
    assert_eq!(after.flow(id).ran, 1, "read from the store");
    after.asks_for_an_invite("not_named", KIRA);
    after.turn();
    assert!(after.asked().is_empty(), "answered already: {:?}", after.asked());
    assert_eq!(after.went().len(), 1);
    after.ctl.automations_load(None);
}

/// Anyone else who asks waits for the person's yes: yes invites and goes on, no and no answer do not, and a flow turned off takes its
/// question with it.
#[test]
fn anyone_else_waits_for_a_yes() {
    let k = kit(6, vec![ok(), ok(), ok()]);
    k.in_a_room();
    k.friends(&[(KIRA, Presence::Website), (MOSS, Presence::Website)]);
    let id = k.on(Flow::new(Start::InviteRequest { who: Who::Anyone }, vec![Step::Invite, Step::Sound { sound: Sound::Notice }]));
    k.asks_for_an_invite("not_yes", KIRA);
    let wait = k.turn().expect("until the question ends");
    assert!(wait <= Duration::from_secs(flows::ASK_S as u64) && wait > Duration::from_secs(100), "{wait:?}");
    let ask = k.ctl.view().automations.asks[0].clone();
    assert_eq!((ask.flow, ask.people.len()), (id, 1));
    assert_eq!(k.band().unwrap().ask, Some(ask.id), "on the headset's band too");
    assert!(k.asked().is_empty(), "nothing before the yes");
    // Looked at again meanwhile: one question.
    k.friends(&[(KIRA, Presence::Website), (MOSS, Presence::InGame)]);
    k.turn();
    assert_eq!(k.ctl.view().automations.asks.len(), 1);
    k.ctl.flows_answer(ask.id, true);
    assert!(k.ctl.view().automations.asks.is_empty() && k.band().is_none(), "gone at the press");
    k.turn();
    assert_eq!(k.went(), [Went::Done]);
    assert_eq!(k.asked().iter().filter(|c| c.starts_with(&format!("POST /invite/{KIRA}"))).count(), 1);
    let asked = k.asked().len();
    // No.
    k.asks_for_an_invite("not_no", MOSS);
    k.turn();
    let ask = k.ctl.view().automations.asks[0].id;
    k.ctl.flows_answer(ask, false);
    k.turn();
    assert_eq!(k.went()[0], Went::Refused);
    // No answer: gone after two minutes (the question's age moved, not the clock).
    k.asks_for_an_invite("not_late", MOSS);
    k.turn();
    k.ctl.flows.locked().parked[0].until -= flows::ASK_S;
    assert_eq!(k.turn(), None);
    assert_eq!(k.went()[0], Went::Unanswered);
    assert!(k.ctl.view().automations.asks.is_empty() && k.band().is_none());
    // Turned off while it asks: the question goes, and a late yes does nothing.
    k.asks_for_an_invite("not_off", MOSS);
    k.turn();
    let ask = k.ctl.view().automations.asks[0].id;
    k.ctl.flows_switch(id, false).unwrap();
    assert!(k.ctl.view().automations.asks.is_empty() && k.band().is_none());
    k.ctl.flows_answer(ask, true);
    k.turn();
    assert_eq!(k.asked().len(), asked, "only the yes asked VRChat anything");
}

/// Signing out ends what waits; the other account has its own flows, and neither one's run lands on the other's flow of the same number.
#[test]
fn two_accounts_never_run_or_change_each_others_flows() {
    let k = kit(7, vec![]);
    let other = account(0x70);
    forget(&other);
    k.friends(&[(KIRA, Presence::Offline)]);
    let mine = k.on(Flow { name: "Mine".into(), ..Flow::new(online(only(&[KIRA])), vec![tell()]) });
    // Started, and the account changes before the task has its turn.
    k.friends(&[(KIRA, Presence::InGame)]);
    k.sign_in(&other);
    assert!(k.ctl.view().automations.flows.is_empty(), "the other's list");
    let theirs = k.on(Flow { name: "Theirs".into(), ..Flow::new(online(only(&[MOSS])), vec![tell()]) });
    assert_eq!(mine, theirs, "each account's numbers start at 1");
    k.turn();
    assert!(k.band().is_none() && k.went().is_empty(), "the run ended with its account");
    // A run of the first one's that ends only now, and a change of its flow: refused, the other's is as it was.
    let run = Run::new(mine, now_s(), vec![person(KIRA)], Cause::Friend { when: When::Online, contains: None });
    k.ctl.flows_went(&k.me, &run, Went::Done);
    assert!(!k.ctl.flows_change(&k.me, mine, |f| f.on = false));
    assert_eq!((k.flow(theirs).name.as_str(), k.flow(theirs).ran, k.flow(theirs).on), ("Theirs", 0, true));
    assert!(k.went().is_empty());
    // Signed out: nothing runs, nothing waits.
    k.ctl.update(|s| (s.launcher.source, s.launcher.me) = (Source::Nothing, None));
    k.friends(&[(KIRA, Presence::Offline), (MOSS, Presence::InGame)]);
    assert_eq!(k.turn(), None);
    assert!(k.went().is_empty() && k.band().is_none() && k.ctl.flows.locked().engine.at_rest());
    // Back: its own again.
    k.sign_in(&k.me);
    assert_eq!((k.flow(mine).name.as_str(), k.flow(mine).ran), ("Mine", 0));
    forget(&other);
}

/// Another write holds `me`'s store until the connection given back ends it; ours gives up soon.
fn busy(k: &Kit, me: &str) -> store::Connection {
    let other = crate::controller::automations::open_store_for_tests(me);
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    k.ctl.automations.locked().conn.as_ref().unwrap().busy_timeout(Duration::from_millis(20)).unwrap();
    other
}

fn stored(conn: &store::Connection) -> Vec<String> {
    flows::read(&store::flows(conn).unwrap()).0.into_iter().map(|f| f.name).collect()
}

/// Another write holds the store for longer than SQLite waits: the person's edits and a run are shown, and the last of them is in the store once
/// that write is over. Deleted before that, the flow comes back by Undo as it was edited, however long the other write still takes.
#[test]
fn an_edit_behind_a_busy_store_is_written_later() {
    let k = kit(46, vec![]);
    let id = k.on(Flow { name: "Before".into(), ..Flow::new(Start::Press, vec![tell()]) });
    let other = busy(&k, &k.me);
    k.on(Flow { name: "Between".into(), ..k.flow(id) });
    k.on(Flow { name: "After".into(), ..k.flow(id) });
    k.ctl.flows_went(&k.me, &Run::new(id, now_s(), vec![], Cause::Press), Went::Done);
    assert!(k.turn().expect("looks again") <= AGAIN);
    assert_eq!((k.flow(id).name.as_str(), stored(&other)), ("After", vec!["Before".to_string()]));
    other.execute_batch("COMMIT").unwrap();
    assert_eq!(k.turn(), None);
    assert_eq!((stored(&other), k.flow(id).ran, store::recent_flows(&other, 9).unwrap().len()), (vec!["After".to_string()], 1, 1));

    let other = busy(&k, &k.me);
    k.on(Flow { name: "Newest".into(), ..k.flow(id) });
    let ends = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        other.execute_batch("COMMIT").unwrap();
        other
    });
    k.ctl.flows_remove(id).unwrap();
    let other = ends.join().unwrap();
    assert!(stored(&other).is_empty());
    k.turn();
    k.ctl.flows_back(id).unwrap();
    assert_eq!((stored(&other), k.flow(id).name.as_str()), (vec!["Newest".to_string()], "Newest"));
}

/// Another account signs in while an edit waits: that one's flow of the same number stays as it is, and the edit is shown and written when its own
/// account is back.
#[test]
fn an_edit_that_waits_is_written_to_its_own_account_alone() {
    let k = kit(42, vec![]);
    let theirs = account(43);
    forget(&theirs);
    let id = k.on(Flow { name: "Mine".into(), ..Flow::new(Start::Press, vec![tell()]) });
    let other = busy(&k, &k.me);
    k.on(Flow { name: "Mine, edited".into(), ..k.flow(id) });
    k.sign_in(&theirs);
    assert_eq!(k.on(Flow { name: "Theirs".into(), ..Flow::new(Start::Press, vec![tell()]) }), id, "each account's numbers start at 1");
    other.execute_batch("COMMIT").unwrap();
    k.turn();
    let (mine, others) = (other, crate::controller::automations::open_store_for_tests(&theirs));
    assert_eq!((stored(&mine), stored(&others)), (vec!["Mine".to_string()], vec!["Theirs".to_string()]));
    k.sign_in(&k.me);
    k.turn();
    assert_eq!((k.flow(id).name.as_str(), stored(&mine), stored(&others)), ("Mine, edited", vec!["Mine, edited".to_string()], vec!["Theirs".to_string()]));
    forget(&theirs);
}

/// Try it now tells and plays with a friend standing in, says why it would not run just now, and nothing others would see happens: VRChat
/// is asked nothing, nothing is counted or written.
#[test]
fn a_try_does_only_what_the_person_notices() {
    let k = kit(8, vec![]);
    k.friends(&[(KIRA, Presence::Offline)]);
    let flow = Flow { only_if: vec![Check::Clock(Clock::Playing)], ..Flow::new(online(only(&[KIRA])), vec![tell(), Step::Status { status: Dot::Busy }, Step::Invite]) };
    k.ctl.automations_do(Command::Try { flow: Box::new(flow), token: 3 }, SetBy::Me).unwrap();
    k.turn();
    let tried = k.ctl.view().automations.tried.clone().unwrap();
    assert_eq!((tried.token, tried.with, tried.would_not), (3, Some(person(KIRA)), Some(Why::NotPlaying)));
    assert!(k.band().unwrap().text.contains("Kira"));
    assert!(k.asked().is_empty() && k.went().is_empty() && k.ctl.view().automations.asks.is_empty());
}

/// A flow that waits for its moment has the task sleep exactly until then, runs, and sleeps to the next; the clock set or the computer slept meanwhile
/// has the moment reckoned again, and what was slept through is written down, not made up.
#[test]
fn a_time_comes_and_one_slept_through_is_written_down() {
    let k = kit(9, vec![]);
    let id = k.on(Flow::new(Start::Every { minutes: 1 }, vec![Step::Sound { sound: Sound::Notice }]));
    let since = now_s() - 59;
    assert!(k.ctl.flows_change(&k.me, id, |f| f.since = since));
    let wait = k.turn().expect("the next minute");
    assert!(wait <= Duration::from_secs(1), "{wait:?}");
    std::thread::sleep(wait + Duration::from_millis(30));
    let next = k.turn().expect("the one after");
    assert_eq!(k.went(), [Went::Done]);
    assert!(next > Duration::from_secs(57) && next <= Duration::from_secs(60), "{next:?}");
    // Off: no moment, no waiting.
    k.ctl.flows_switch(id, false).unwrap();
    assert_eq!(k.turn(), None);
    assert!(k.ctl.flows.locked().reckoned.is_none() && k.ctl.flows.locked().engine.at_rest());
}

/// More than 30 runs in a minute by the same friend: the flow turns itself off, said on it, and turned on again it runs again.
#[test]
fn a_flow_that_runs_in_circles_is_turned_off() {
    let k = kit(10, vec![]);
    k.friends(&[(KIRA, Presence::Offline)]);
    let id = k.on(Flow::new(online(only(&[KIRA])), vec![Step::Sound { sound: Sound::Notice }]));
    let run = || Run::new(id, now_s(), vec![person(KIRA)], Cause::Friend { when: When::Online, contains: None });
    for _ in 0..flows::RUNS_MOST + 5 {
        k.ctl.flows.locked().queue.push_back(run());
    }
    k.turn();
    let f = k.flow(id);
    assert!(!f.on && f.stopped, "{f:?}");
    assert!(f.ran as usize <= flows::RUNS_MOST + 1, "{}", f.ran);
    k.ctl.flows_switch(id, true).unwrap();
    assert!(k.flow(id).on && !k.flow(id).stopped);
}

/// A request that both an auto-accept rule and a flow answer is one invite, the rule's; the flow does the rest.
#[test]
fn a_rule_and_a_flow_on_one_request_invite_once() {
    let k = kit(11, vec![ok(), ok(), ok(), ok()]);
    k.in_a_room();
    let rule = Rule { id: 0, account: String::new(), trigger: Trigger::InviteRequest { from: vec![person(KIRA)] }, conditions: vec![], act: Act::InviteToMyInstance, until: None, by: SetBy::Me, made_at: 0, paused: false, last_acted: None, acted: 0 };
    k.ctl.automations_do(Command::Save { rule }, SetBy::Me).unwrap();
    k.on(Flow::new(Start::InviteRequest { who: only(&[KIRA]) }, vec![Step::Invite, tell()]));
    k.asks_for_an_invite("not_both", KIRA);
    k.turn();
    // The rule answers on a thread of its own, as ever.
    let until = Instant::now() + Duration::from_secs(10);
    while k.ctl.view().automations.history.is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(k.asked().iter().filter(|c| c.starts_with("POST /invite/")).count(), 1, "{:?}", k.asked());
    assert_eq!(k.ctl.view().automations.history.len(), 1);
    assert_eq!(k.went(), [Went::Done]);
}

/// An edit that makes a rule or a friend alert more than those hold keeps it as a flow, and only then is the old one gone.
#[test]
fn an_edit_past_a_rule_or_an_alert_becomes_a_flow_in_its_place() {
    let k = kit(12, vec![]);
    k.friends(&[(KIRA, Presence::Offline)]);
    let rule = Rule { id: 0, account: String::new(), trigger: Trigger::InviteRequest { from: vec![person(KIRA)] }, conditions: vec![Condition::FewerThan { players: 8 }], act: Act::InviteToMyInstance, until: None, by: SetBy::Assistant, made_at: 0, paused: false, last_acted: None, acted: 0 };
    let rule = k.ctl.automations_do(Command::Save { rule }, SetBy::Assistant).unwrap().unwrap();
    let edited = Flow { id: 0, steps: vec![Step::Invite, tell()], ..Flow::of_rule(&rule) };
    // One that cannot be kept leaves the rule.
    let wrong = Flow { steps: vec![], ..edited.clone() };
    assert!(k.ctl.automations_do(Command::SaveFlow { flow: Box::new(wrong), instead_of: Some(Old::Rule(rule.id)), token: 1 }, SetBy::Me).is_err());
    assert_eq!(k.ctl.view().automations.rules.len(), 1);
    k.ctl.automations_do(Command::SaveFlow { flow: Box::new(edited), instead_of: Some(Old::Rule(rule.id)), token: 2 }, SetBy::Me).unwrap();
    let st = k.ctl.view().automations.clone();
    assert!(st.rules.is_empty());
    assert_eq!((st.flows.len(), st.flows[0].by, st.flows[0].made_at), (1, SetBy::Assistant, rule.made_at), "who made it and when stay");
    assert_eq!(st.flows[0].only_if, [Check::There(Condition::FewerThan { players: 8 })]);
}

/// What the older programs kept, as they wrote it, acts as it did there: a rule of 0.3.17's store answers by itself and the flows
/// have no part in it.
#[test]
fn a_rule_of_an_older_store_answers_as_it_did() {
    let me = account(13);
    forget(&me);
    {
        let conn = crate::controller::automations::open_store_for_tests(&me);
        // 0.3.17's own text of a rule: no field of a later one.
        let rule = json!({ "id": 3, "account": me, "trigger": { "on": "invite_request", "from": [{ "id": KIRA, "name": "Kira" }] }, "conditions": [{ "if": "fewer_than", "players": 8 }], "made_at": 7 });
        store::put(&conn, 3, &rule.to_string()).unwrap();
        conn.execute_batch("DROP TABLE flows; DROP TABLE flow_log; PRAGMA user_version = 8;").unwrap();
    }
    let k = kit_of(me, vec![ok(), ok(), ok()]);
    k.in_a_room();
    assert_eq!(k.ctl.view().automations.rules.len(), 1, "{:?}", k.ctl.view().automations.problem);
    assert!(k.ctl.view().automations.flows.is_empty());
    k.asks_for_an_invite("not_older", KIRA);
    let until = Instant::now() + Duration::from_secs(10);
    while k.ctl.view().automations.history.is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(k.ctl.view().automations.history[0].outcome, orbiters_n4n0_core::automations::Outcome::Invited);
    assert_eq!(k.turn(), None);
    assert_eq!(k.asked().iter().filter(|c| c.starts_with(&format!("POST /invite/{KIRA}"))).count(), 1, "{:?}", k.asked());
    assert_eq!(k.ctl.view().automations.rules[0].acted, 1);
}

/// With no flow on, nothing is kept and nothing waits, however often the list is published; with one a friend starts, the task sleeps until a
/// friend moves; with one the clock starts, until its moment.
#[test]
fn nothing_costs_anything_at_rest() {
    let k = kit(14, vec![]);
    k.friends(&[(KIRA, Presence::Offline)]);
    let id = k.on(Flow::new(online(Who::Anyone), vec![tell()]));
    k.ctl.flows_switch(id, false).unwrap();
    for start in [Start::World, Start::Someone { who: Who::Everyone, comes: false }, Start::MyStatus { to: None }, Start::Invited { who: Who::Anyone }] {
        let id = k.on(Flow::new(start, vec![tell()]));
        k.ctl.flows_switch(id, false).unwrap();
    }
    for i in 0..200 {
        k.friends(&[(KIRA, if i % 2 == 0 { Presence::InGame } else { Presence::Offline })]);
    }
    {
        let rt = k.ctl.flows.locked();
        assert!(rt.engine.at_rest() && rt.queue.is_empty() && rt.waiting.is_empty() && rt.reckoned.is_none(), "off: nothing kept");
    }
    assert_eq!(k.turn(), None);
    k.ctl.flows_switch(id, true).unwrap();
    k.friends(&[(KIRA, Presence::Offline)]);
    k.turn();
    assert_eq!(k.turn(), None, "no timer for a friend");
    assert!(k.went().is_empty() || k.went() == [Went::Done]);
}

/// The scheduler's own count of the task's turns: none without a flow on, while the list is published a hundred times.
#[test]
fn the_task_has_no_turn_while_no_flow_is_on() {
    let k = kit(15, vec![]);
    k.friends(&[(KIRA, Presence::Offline)]);
    k.ctl.start_flows();
    std::thread::sleep(Duration::from_millis(300));
    let turns = |k: &Kit| k.ctl.rests.register_counter(TASK).load(std::sync::atomic::Ordering::Relaxed);
    let before = turns(&k);
    for i in 0..100 {
        k.friends(&[(KIRA, if i % 2 == 0 { Presence::InGame } else { Presence::Offline })]);
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(turns(&k), before, "no flow on: the task is never woken");
    // One on: a turn for its being turned on, one for each time the friend comes, none in between.
    k.on(Flow::new(online(only(&[KIRA])), vec![Step::Sound { sound: Sound::Notice }]));
    std::thread::sleep(Duration::from_millis(300));
    let on = turns(&k);
    assert!(on - before <= 2, "{}", on - before);
    assert_eq!(k.turn(), None, "a turn asks for no other by a time");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(turns(&k), on, "asleep until a friend moves");
    k.friends(&[(KIRA, Presence::Offline)]);
    k.friends(&[(KIRA, Presence::InGame)]);
    let since = std::time::Instant::now();
    while turns(&k) == on {
        assert!(since.elapsed() < Duration::from_secs(30), "no turn for the friend who came");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!((turns(&k) - on, k.went().len()), (1, 1));
    k.ctl.quitting.store(true, std::sync::atomic::Ordering::Relaxed);
}

const WORLD: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";

impl Kit {
    /// The game's log says the account is in `instance` of a world called `name` with these people.
    fn in_world(&self, instance: &str, name: &str, others: &[&str]) {
        let me = self.me.clone();
        self.ctl.update(|s| {
            let w = &mut s.vrchat.world;
            (w.world_id, w.world_name, w.instance) = (Some(WORLD.into()), Some(name.into()), Some(instance.into()));
            (w.in_world, w.arrived, w.local_player) = (true, true, Some("Me".into()));
            w.players = std::iter::once((me.clone(), "Me".to_string())).chain(others.iter().map(|id| (id.to_string(), person(id).name))).collect();
            s.vrchat.running = true;
        });
    }

    fn between_worlds(&self) {
        self.ctl.update(|s| {
            let w = &mut s.vrchat.world;
            (w.in_world, w.arrived) = (false, false);
            w.players.clear();
        });
    }

    /// As if the account had been followed, and in its instance, for `seconds` more.
    fn long_there(&self) {
        self.ctl.flows.locked().engine.earlier(60);
    }

    fn my_status(&self, status: Dot) {
        self.ctl.update(|s| s.launcher.me.as_mut().unwrap().status = status);
    }

    fn says(&self) -> String {
        self.band().map(|a| a.text).unwrap_or_default()
    }
}

/// "When I enter another world", with a check of its kind and the world and the people in its words.
#[test]
fn arriving_in_another_world_is_told_with_its_name() {
    let k = kit(20, vec![]);
    k.in_world("1~region(eu)", "First Room", &[]);
    k.on(Flow { only_if: vec![Check::More(More::Access { any_of: vec![orbiters_core::launcher::InstanceAccess::Public] })], ..Flow::new(Start::World, vec![Step::Tell { text: "{people} in {world}".into() }]) });
    k.turn();
    assert_eq!(k.says(), "", "where they were when it was turned on");
    k.between_worlds();
    k.in_world("2~region(eu)", "Midnight Rooftop", &[KIRA]);
    k.turn();
    assert_eq!(k.says(), "2 in Midnight Rooftop");
    k.between_worlds();
    k.in_world(&format!("3~private({KIRA})~region(eu)"), "Hidden Room", &[KIRA]);
    k.turn();
    assert_eq!((k.says().as_str(), k.went().len()), ("2 in Midnight Rooftop", 1), "an invite instance is not public, and that is no line of its own");
    assert!(k.asked().is_empty());
}

/// Someone joins, someone leaves: a stranger too for "anyone"; the leaving one is said a few seconds later, once, by a timer that is there only then.
#[test]
fn joining_and_leaving_my_instance_is_told() {
    let k = kit(21, vec![]);
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::InGame)]);
    k.in_world("1~region(eu)", "Room", &[]);
    k.on(Flow::new(Start::Someone { who: Who::Everyone, comes: true }, vec![tell()]));
    k.on(Flow::new(Start::Someone { who: only(&[KIRA]), comes: false }, vec![Step::Tell { text: "Bye {friend}".into() }]));
    k.on(Flow { only_if: vec![Check::More(More::Friend { not: true })], ..Flow::new(Start::Someone { who: Who::Everyone, comes: true }, vec![Step::Sound { sound: Sound::Boop }]) });
    k.long_there();
    k.in_world("1~region(eu)", "Room", &[KIRA, PIP]);
    assert_eq!(k.turn(), None);
    assert!(k.says().contains("Kira") && k.says().contains("Pip"), "{}", k.says());
    let ran = k.ctl.view().automations.ran.clone();
    assert_eq!(ran.iter().find(|r| r.flow == 3).map(|r| r.people.clone()), Some(vec![person(PIP)]), "only who is no friend");
    k.in_world("1~region(eu)", "Room", &[PIP]);
    let wait = k.turn().expect("until it is sure");
    assert!(wait <= Duration::from_secs(flows::LEFT_S as u64), "{wait:?}");
    assert!(!k.says().contains("Bye"));
    std::thread::sleep(wait + Duration::from_millis(30));
    assert_eq!(k.turn(), None);
    assert_eq!(k.says(), "Bye Kira");
    assert!(k.asked().is_empty());
}

/// The account's own status starts a flow; what a flow sets does not start that one again, and two that answer each other end.
#[test]
fn my_status_starts_flows_that_do_not_go_round() {
    let me = account(22);
    let k = kit(22, vec![(200, json!({ "id": me, "status": "ask me" })), (200, json!({ "id": me, "status": "join me" }))]);
    k.friends(&[]);
    let a = k.on(Flow::new(Start::MyStatus { to: Some(Dot::Busy) }, vec![Step::Status { status: Dot::AskMe }]));
    let b = k.on(Flow::new(Start::MyStatus { to: None }, vec![Step::Tell { text: "changed".into() }]));
    k.turn();
    k.my_status(Dot::Busy);
    while k.turn().is_some_and(|d| d < Duration::from_secs(1)) {}
    assert_eq!(k.asked(), [format!("PUT /users/{me}")]);
    assert_eq!(k.ctl.view().launcher.me.as_ref().unwrap().status, Dot::AskMe);
    let ran = |id: u64| k.flow(id).ran;
    assert_eq!((ran(a), ran(b)), (1, 2), "once for the person's change, once for the flow's");
}

/// An invite that comes starts a flow once, whatever restarts; its world is in its words, and a check of who they are counts.
#[test]
fn an_invite_is_told_once_with_its_world() {
    let k = kit(23, vec![]);
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::InGame)]);
    let flow = Flow { only_if: vec![Check::More(More::Theirs { any_of: vec![Dot::Active] })], ..Flow::new(Start::Invited { who: Who::Anyone }, vec![tell()]) };
    k.on(flow);
    let invite = |id: &str| {
        let place = orbiters_core::launcher::Place { world_id: "wrld_00000000-0000-4000-8000-0000000000c1".into(), world_name: "Midnight Rooftop".into(), world_picture: String::new(), instance_id: "4242".into(), access: orbiters_core::launcher::InstanceAccess::Public, region: String::new() };
        Invite { id: id.into(), kind: InviteKind::Invite, from_id: KIRA.into(), from_name: "Kira".into(), from_icon: String::new(), place: Some(place), message: String::new(), received_at: now_s(), photo: None }
    };
    k.ctl.update(|s| s.launcher.invites.push(invite("not_in_1")));
    k.turn();
    assert_eq!(k.says(), "Kira invites you to Midnight Rooftop");
    k.friends(&[(KIRA, Presence::InGame)]);
    k.turn();
    assert_eq!(k.went(), [Went::Done], "once");
    k.ctl.flows.locked().requests.clear();
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::InGame)]);
    k.turn();
    assert_eq!(k.went(), [Went::Done], "after a restart too");
    assert!(k.asked().is_empty());
}

/// Run runs it at once and each time, checks and all; one that starts otherwise is not run by it.
#[test]
fn a_press_on_run_runs_it() {
    let k = kit(24, vec![]);
    let id = k.on(Flow { only_if: vec![Check::Clock(Clock::Playing)], ..Flow::new(Start::Press, vec![tell()]) });
    let run = || k.ctl.automations_do(Command::RunFlow { id }, SetBy::Me).map(drop);
    run().unwrap();
    k.turn();
    assert_eq!(k.went(), [Went::NotRun { why: Why::NotPlaying }], "a press that did nothing says why");
    k.in_world("1", "Room", &[]);
    run().unwrap();
    k.turn();
    run().unwrap();
    k.turn();
    assert_eq!((k.went().len(), k.flow(id).ran), (3, 2));
    let other = k.on(Flow::new(online(Who::Anyone), vec![tell()]));
    assert!(k.ctl.automations_do(Command::RunFlow { id: other }, SetBy::Me).is_err());
}

/// At most once in a while: what starts it meanwhile is nothing, not even a line.
#[test]
fn a_flow_keeps_still_between_two_runs() {
    let k = kit(25, vec![]);
    k.friends(&[(KIRA, Presence::Offline), (MOSS, Presence::Offline)]);
    let id = k.on(Flow { rest: 300, ..Flow::new(online(Who::Anyone), vec![Step::Sound { sound: Sound::Notice }]) });
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::Offline)]);
    k.turn();
    k.friends(&[(KIRA, Presence::InGame), (MOSS, Presence::InGame)]);
    k.turn();
    assert_eq!((k.went().len(), k.flow(id).ran), (1, 1));
}

/// Deleted and undone: a flow with its number, its history and its switch, one of a newer version whole, a rule and a friend alert where they
/// were; once, and never into another account.
#[test]
fn what_was_deleted_comes_back_as_it_was() {
    let k = kit(26, vec![]);
    k.friends(&[(KIRA, Presence::Offline)]);
    let first = k.on(Flow { name: "First".into(), ..Flow::new(online(only(&[KIRA])), vec![tell()]) });
    let second = k.on(Flow::new(online(only(&[MOSS])), vec![tell()]));
    k.friends(&[(KIRA, Presence::InGame)]);
    k.turn();
    let before = k.ctl.view().automations.flows.clone();
    let does = |c: Command| k.ctl.automations_do(c, SetBy::Me).map(drop);
    does(Command::RemoveFlow { id: first }).unwrap();
    assert_eq!(k.ctl.view().automations.flows.len(), 1);
    // One made meanwhile takes another number, and the one that ran is not its history.
    does(Command::BackFlow { id: first }).unwrap();
    assert_eq!(k.ctl.view().automations.flows, before);
    assert_eq!(k.ctl.flows_read().flows, before, "in the store too");
    assert!(does(Command::BackFlow { id: first }).is_err(), "once");
    does(Command::RemoveFlow { id: second }).unwrap();
    let third = k.on(Flow::new(online(only(&[PIP])), vec![tell()]));
    assert!(third > second, "a number is not given twice: {third}");
    does(Command::BackFlow { id: second }).unwrap();
    assert_eq!(k.ctl.view().automations.flows.iter().map(|f| f.id).collect::<Vec<_>>(), [first, second, third]);

    // A newer version's: byte for byte.
    let newer = r#"{"kind":99,"name":"Lights","start":{"on":"midi","note":3}}"#;
    store::put_flow(k.ctl.automations.locked().conn.as_ref().unwrap(), 40, newer).unwrap();
    k.ctl.automations_load(Some(&k.me));
    does(Command::RemoveFlow { id: 40 }).unwrap();
    assert!(k.ctl.view().automations.newer.is_empty());
    does(Command::BackFlow { id: 40 }).unwrap();
    assert_eq!(k.ctl.view().automations.newer, [(40, "Lights".to_string())]);
    assert!(store::flows(k.ctl.automations.locked().conn.as_ref().unwrap()).unwrap().contains(&(40, newer.to_string())));

    let rule = Rule { id: 0, account: String::new(), trigger: Trigger::InviteRequest { from: vec![person(KIRA)] }, conditions: vec![], act: Act::InviteToMyInstance, until: None, by: SetBy::Assistant, made_at: 0, paused: false, last_acted: None, acted: 0 };
    let rule = k.ctl.automations_do(Command::Save { rule }, SetBy::Assistant).unwrap().unwrap();
    does(Command::Remove { id: rule.id }).unwrap();
    assert!(k.ctl.view().automations.rules.is_empty());
    does(Command::Back { id: rule.id }).unwrap();
    assert_eq!(k.ctl.view().automations.rules, [rule]);
    assert!(does(Command::Back { id: 1 }).is_err());

    use crate::controller::friend_watch::Command as Alerts;
    for who in [KIRA, MOSS] {
        k.friends(&[(KIRA, Presence::Offline), (MOSS, Presence::Offline)]);
        k.ctl.friend_watch_command(Alerts::Watch { friend: who.into(), when: When::Online, contains: None, every: true });
    }
    let alerts = k.ctl.view().friend_watch.watches.clone();
    assert_eq!(alerts.len(), 2);
    k.ctl.friend_watch_command(Alerts::Remove { id: alerts[0].id });
    k.ctl.friend_watch_command(Alerts::Back { id: alerts[0].id });
    k.ctl.friend_watch_command(Alerts::Back { id: alerts[0].id });
    assert_eq!(k.ctl.view().friend_watch.watches, alerts, "where it was, once");

    does(Command::RemoveFlow { id: first }).unwrap();
    let other = account(0x71);
    forget(&other);
    k.sign_in(&other);
    assert!(does(Command::BackFlow { id: first }).is_err());
    assert!(k.ctl.view().automations.flows.is_empty());
    k.ctl.automations_load(None);
    forget(&other);
}

/// A flow the first version of the page can run is written so that it still does; one with something new says so, and that version keeps it aside.
#[test]
fn an_older_version_still_runs_what_it_can() {
    let k = kit(27, vec![]);
    let old = k.on(Flow::new(online(Who::Anyone), vec![tell()]));
    let new = k.on(Flow { rest: 60, ..Flow::new(online(Who::Anyone), vec![tell()]) });
    assert_eq!((k.flow(old).kind, k.flow(new).kind), (1, 2));
    // Its new part taken out again: the first kind.
    let mut edited = k.flow(new);
    edited.rest = 0;
    k.on(edited);
    assert_eq!(k.flow(new).kind, 1);
}

/// A try of each new start says what it would, with nobody asked anything.
#[test]
fn every_new_start_can_be_tried() {
    let k = kit(28, vec![]);
    k.friends(&[(KIRA, Presence::Offline)]);
    k.in_world("1", "Room", &[KIRA]);
    let starts = [Start::World, Start::Someone { who: Who::Everyone, comes: true }, Start::Someone { who: only(&[KIRA]), comes: false }, Start::MyStatus { to: Some(Dot::Busy) }, Start::Invited { who: Who::Anyone }, Start::Press];
    let says = ["You are in Room", "Kira is in your instance", "Kira left your instance", "Your status is now Busy", "Kira invites you to Room", "You pressed Run"];
    for (start, says) in starts.into_iter().zip(says) {
        k.ctl.automations_do(Command::Try { flow: Box::new(Flow::new(start, vec![tell(), Step::Status { status: Dot::Busy }])), token: 1 }, SetBy::Me).unwrap();
        k.turn();
        assert_eq!(k.says(), says);
    }
    assert!(k.asked().is_empty() && k.went().is_empty());
}

fn switched(name: &str, turn: Turn) -> Step {
    Step::Switch { name: name.into(), turn }
}

/// A switch one flow turns is what another looks at, and is so after a restart; what a flow does otherwise is written down as that.
#[test]
fn a_switch_joins_two_flows_and_is_kept() {
    let k = kit(40, vec![]);
    let party = k.on(Flow::new(flows::Start::Press, vec![switched("Party", Turn::Flip)]));
    let looks = k.on(Flow { only_if: vec![flows::Check::More(flows::More::Switch { name: "Party".into(), on: true })], otherwise: vec![switched("Quiet", Turn::On)], ..Flow::new(flows::Start::Press, vec![switched("Loud", Turn::On)]) });
    let on = || k.ctl.view().automations.switches.clone();
    k.ctl.flows_press(looks).unwrap();
    k.turn();
    assert_eq!(on(), ["Quiet"]);
    assert_eq!(k.went()[0], Went::Otherwise { why: Why::Switch { name: "Party".into(), on: false } });
    k.ctl.flows_press(party).unwrap();
    k.ctl.flows_press(looks).unwrap();
    k.turn();
    assert_eq!(on(), ["Quiet", "Party", "Loud"]);
    assert_eq!(k.went()[0], Went::Done);
    let me = k.me.clone();
    k.ctl.automations_load(Some(&me));
    assert_eq!(on(), ["Quiet", "Party", "Loud"], "after a restart too");
    k.ctl.flows_press(party).unwrap();
    k.turn();
    assert_eq!(on(), ["Quiet", "Loud"]);
}

/// What a flow does otherwise still names who started it.
#[test]
fn otherwise_names_who_it_was() {
    let k = kit(45, vec![]);
    k.friends(&[(KIRA, Presence::Offline)]);
    let party = flows::Check::More(flows::More::Switch { name: "Party".into(), on: true });
    k.on(Flow { only_if: vec![party], otherwise: vec![Step::Tell { text: "{friend} can wait".into() }], ..Flow::new(online(only(&[KIRA])), vec![tell()]) });
    k.friends(&[(KIRA, Presence::InGame)]);
    k.turn();
    assert_eq!(k.band().unwrap().text, "Kira can wait");
}

/// A wait puts the rest off, asleep until its moment; the rest is dropped when the flow is changed or turned off meanwhile.
#[test]
fn a_wait_puts_the_rest_off() {
    let k = kit(47, vec![]);
    let steps = |last: &str| vec![switched("One", Turn::On), Step::Wait { seconds: 60 }, switched(last, Turn::On)];
    let id = k.on(Flow::new(flows::Start::Press, steps("Two")));
    let on = || k.ctl.view().automations.switches.clone();
    let come = || k.ctl.flows.locked().later.iter_mut().for_each(|l| l.at -= 60);
    k.ctl.flows_press(id).unwrap();
    let sleeps = k.turn().expect("a moment to wake at");
    assert!((55..=60).contains(&sleeps.as_secs()), "{sleeps:?}");
    assert_eq!(on(), ["One"]);
    assert!(k.went().is_empty(), "not done yet");
    come();
    assert_eq!(k.turn(), None);
    assert_eq!((on(), k.went()), (vec!["One".to_string(), "Two".into()], vec![Went::Done]));
    // Changed while it waits: the rest is not what the flow does any more.
    k.ctl.flows_press(id).unwrap();
    k.turn();
    k.on(Flow { id, ..Flow::new(flows::Start::Press, steps("Three")) });
    come();
    k.turn();
    assert!(!on().contains(&"Three".to_string()) && k.went().len() == 1);
    // Off while it waits: nothing waits.
    k.ctl.flows_press(id).unwrap();
    k.turn();
    k.ctl.flows_switch(id, false).unwrap();
    assert_eq!(k.turn(), None);
    assert!(k.ctl.flows.locked().later.is_empty());
}

/// A parameter of the avatar starts a flow, once each time it comes to it; without such a flow nothing is listened to.
#[test]
fn a_parameter_of_the_avatar_starts_a_flow() {
    let k = kit(48, vec![]);
    let listens = || k.ctl.flows_listen.load(std::sync::atomic::Ordering::Relaxed);
    assert!(!listens());
    let id = k.on(Flow::new(flows::Start::Parameter { name: "Hat".into(), is: flows::Goes::On }, vec![switched("Hat", Turn::Flip)]));
    assert!(listens());
    k.ctl.flows_parameter("Hat", &OscValue::Bool(true));
    k.turn();
    assert!(k.went().is_empty(), "how the avatar was when it was first listened to");
    k.ctl.flows.locked().engine.earlier(60);
    for (on, runs) in [(false, 0), (true, 1), (true, 1), (false, 1), (true, 2)] {
        k.ctl.flows_parameter("Hat", &OscValue::Bool(on));
        k.ctl.flows_parameter("Tail", &OscValue::Bool(on));
        k.turn();
        assert_eq!(k.went().len(), runs);
    }
    k.ctl.flows_switch(id, false).unwrap();
    assert!(!listens());
}

/// What touches the avatar or VRChat's camera fails with words while the game does not run, and VRChat is asked nothing.
#[test]
fn nothing_is_done_in_a_game_that_does_not_run() {
    let k = kit(49, vec![]);
    let avatar = Person::new("avtr_00000000-0000-4000-8000-000000000001", "Fox");
    for step in [Step::Picture, Step::Avatar { avatar }, Step::Parameter { name: "Hat".into(), to: flows::ONE, turn: true }, Step::State { state: Person::new("s1", "Cosy") }] {
        let id = k.on(Flow::new(flows::Start::Press, vec![step]));
        k.ctl.flows_press(id).unwrap();
        k.turn();
        assert!(matches!(&k.went()[0], Went::Failed { step: 0, .. }), "{:?}", k.went()[0]);
    }
    assert!(k.asked().is_empty());
}

/// Try it now: a switch stays as it is, nothing waits, and nothing of the avatar is touched.
#[test]
fn a_try_leaves_switches_and_the_avatar_alone() {
    let k = kit(44, vec![]);
    let flow = Flow::new(flows::Start::Press, vec![switched("Party", Turn::On), Step::Wait { seconds: 5 }, Step::Picture]);
    k.ctl.flows_try(flow, 9);
    k.turn();
    assert!(k.ctl.view().automations.switches.is_empty() && k.ctl.flows.locked().later.is_empty() && k.went().is_empty());
    assert_eq!(k.ctl.view().automations.tried.as_ref().map(|t| t.token), Some(9));
}

/// A parameter is set as the kind of value the avatar has it as.
#[test]
fn a_parameter_is_set_as_the_kind_it_is() {
    use rosc::OscType;
    assert_eq!(as_it_is(Some(&OscValue::Bool(false)), flows::ONE), Some(OscType::Bool(true)));
    assert_eq!(as_it_is(Some(&OscValue::Int(3)), 7_000), Some(OscType::Int(7)));
    assert_eq!(as_it_is(Some(&OscValue::Float(0.0)), 250), Some(OscType::Float(0.25)));
    assert_eq!(as_it_is(Some(&OscValue::Float(0.0)), 9_000), Some(OscType::Float(1.0)));
    assert_eq!(as_it_is(None, flows::ONE), None);
}
