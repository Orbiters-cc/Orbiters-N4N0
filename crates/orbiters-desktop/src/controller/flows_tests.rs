//! The flows as the service runs them, from the friends list it publishes to what it does, against a VRChat made up of recorded answers: nothing
//! here reaches VRChat, plays a sound or touches a folder of the person's (`automations::open_store`: one of its own in tests).

use super::*;
use crate::automations_view::Command;
use orbiters_core::launcher::{Friend, Invite, Presence, Source, Whereabouts};
use orbiters_core::settings::Settings;
use orbiters_n4n0_core::automations::{Act, Condition, Rule, Trigger, Why};
use orbiters_n4n0_core::flows::{Check, Clock, Start};
use orbiters_n4n0_core::watches::When;
use serde_json::json;
use std::sync::{Arc, Mutex};

const KIRA: &str = "usr_00000000-0000-4000-8000-00000000bb01";
const MOSS: &str = "usr_00000000-0000-4000-8000-00000000bb02";
const PIP: &str = "usr_00000000-0000-4000-8000-00000000bb03";

type Calls = Arc<Mutex<Vec<(String, String)>>>;

/// An account of the test's own (its store with it, gone when the test ends).
struct Kit {
    ctl: Shared,
    me: String,
    calls: Calls,
}

impl Drop for Kit {
    fn drop(&mut self) {
        self.ctl.automations_load(None);
        forget(&self.me);
    }
}

fn forget(account: &str) {
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(format!("orbiters-automations-test-{}-{}", std::process::id(), orbiters_core::vrchat_accounts::friend_hash(account))));
}

fn account(n: u32) -> String {
    format!("usr_00000000-0000-4000-8000-0000000c{n:04x}")
}

fn kit(n: u32, replies: Vec<(u16, serde_json::Value)>) -> Kit {
    let me = account(n);
    forget(&me);
    kit_of(me, replies)
}

/// [`kit`] on the store the account has.
fn kit_of(me: String, replies: Vec<(u16, serde_json::Value)>) -> Kit {
    let ctl = Controller::new(Settings::default());
    ctl.friend_watch_loaded_for_tests();
    let (_, calls) = ctl.test_vrchat_as(&me, replies);
    let kit = Kit { ctl, me, calls };
    kit.sign_in(&kit.me);
    kit
}

fn person(id: &str) -> Person {
    Person::new(id, match id { KIRA => "Kira", MOSS => "Moss", _ => "Pip" })
}

fn friend(id: &str, presence: Presence) -> Friend {
    Friend { id: id.into(), name: person(id).name, status: Dot::Active, presence, whereabouts: Whereabouts::Private, ..Default::default() }
}

fn tell() -> Step {
    Step::Tell { text: String::new() }
}

fn only(ids: &[&str]) -> Who {
    Who::People { people: ids.iter().map(|i| person(i)).collect() }
}

fn online(who: Who) -> Start {
    Start::Friend { who, when: When::Online, contains: None }
}

impl Kit {
    fn sign_in(&self, me: &str) {
        self.ctl.update(|s| {
            s.launcher.source = Source::SignedIn { user_id: me.into(), name: "Me".into() };
            s.launcher.me = Some(Friend { id: me.into(), name: "Me".into(), status: Dot::Active, presence: Presence::InGame, ..Default::default() });
            s.launcher.mine = Some(orbiters_core::launcher::MyProfile { loaded: true, ..Default::default() });
        });
    }

    /// The friends list as VRChat's connection would have it published.
    fn friends(&self, now: &[(&str, Presence)]) {
        self.ctl.update(|s| s.launcher.friends = now.iter().map(|(id, p)| friend(id, *p)).collect::<Vec<_>>().into());
    }

    fn in_a_room(&self) {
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

    fn asks_for_an_invite(&self, request: &str, from: &str) {
        self.ctl.update(|s| s.launcher.invites.push(Invite { id: request.into(), kind: InviteKind::Request, from_id: from.into(), from_name: person(from).name, from_icon: String::new(), place: None, message: String::new(), received_at: now_s(), photo: None }));
    }

    /// A press on Turn on.
    fn on(&self, flow: Flow) -> u64 {
        self.ctl.automations_do(Command::SaveFlow { flow: Box::new(Flow { on: true, ..flow }), instead_of: None, token: 7 }, SetBy::Me).unwrap();
        let saved = self.ctl.view().automations.saved.expect("told back");
        assert_eq!(saved.token, 7);
        saved.id
    }

    fn flow(&self, id: u64) -> Flow {
        self.ctl.view().automations.flows.iter().find(|f| f.id == id).cloned().expect("on the list")
    }

    fn turn(&self) -> Option<Duration> {
        self.ctl.flows_turn()
    }

    fn went(&self) -> Vec<Went> {
        self.ctl.view().automations.ran.iter().map(|r| r.went.clone()).collect()
    }

    fn band(&self) -> Option<Alert> {
        self.ctl.view().friend_watch.alert.clone()
    }

    /// What was asked of VRChat, by its path.
    fn asked(&self) -> Vec<String> {
        self.calls.lock().unwrap().iter().map(|(m, u)| format!("{m} {}", u.trim_start_matches("https://api.vrchat.cloud/api/1"))).collect()
    }
}

fn ok() -> (u16, serde_json::Value) {
    (200, json!({}))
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
    k.friends(&[(KIRA, Presence::Offline)]);
    k.on(Flow::new(online(only(&[KIRA])), vec![Step::Tell { text: "{friend} is here, come!".into() }, Step::Status { status: Dot::JoinMe }]));
    k.friends(&[(KIRA, Presence::InGame)]);
    k.turn();
    assert_eq!(k.band().unwrap().text, "Kira is here, come!");
    assert_eq!(k.asked(), [format!("PUT /users/{me}")]);
    assert_eq!(k.ctl.view().launcher.me.as_ref().unwrap().status, Dot::JoinMe);
    // Gone and back a while later (the same person within two seconds is once).
    std::thread::sleep(Duration::from_millis(2_100));
    k.friends(&[(KIRA, Presence::Offline)]);
    k.friends(&[(KIRA, Presence::InGame)]);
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
    k.ctl.flows.locked().parked[0].run.at -= flows::ASK_S;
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
    let run = Run { flow: mine, at: now_s(), people: vec![person(KIRA)], cause: Cause::Friend { when: When::Online, contains: None } };
    k.ctl.flows_went(&k.me, &run, Went::Done);
    assert!(!k.ctl.flows_change(&k.me, mine, |f| f.on = false));
    assert_eq!((k.flow(theirs).name.as_str(), k.flow(theirs).ran, k.flow(theirs).on), ("Theirs", 0, true));
    assert!(k.went().is_empty());
    // Signed out: nothing runs, nothing waits.
    k.ctl.update(|s| (s.launcher.source, s.launcher.me) = (Source::Nothing, None));
    k.friends(&[(KIRA, Presence::Offline), (MOSS, Presence::InGame)]);
    assert_eq!(k.turn(), None);
    assert!(k.ctl.view().automations.flows.is_empty() && k.ctl.flows.locked().engine.at_rest());
    // Back: its own again.
    k.sign_in(&k.me);
    assert_eq!((k.flow(mine).name.as_str(), k.flow(mine).ran), ("Mine", 0));
    forget(&other);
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
    let run = || Run { flow: id, at: now_s(), people: vec![person(KIRA)], cause: Cause::Friend { when: When::Online, contains: None } };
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

/// The scheduler's own count of the task's turns over a real two seconds: none without a flow on, while the list is published a hundred times.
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
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(turns(&k), before, "no flow on: the task is never woken");
    // One on: a turn for its being turned on, one for each time the friend comes, none in between.
    k.on(Flow::new(online(only(&[KIRA])), vec![Step::Sound { sound: Sound::Notice }]));
    std::thread::sleep(Duration::from_millis(300));
    let on = turns(&k);
    assert!(on - before <= 2, "{}", on - before);
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(turns(&k), on, "asleep until a friend moves");
    k.friends(&[(KIRA, Presence::Offline)]);
    k.friends(&[(KIRA, Presence::InGame)]);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((turns(&k) - on, k.went().len()), (1, 1));
    k.ctl.quitting.store(true, std::sync::atomic::Ordering::Relaxed);
}
