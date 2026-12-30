//! VRChat across the member's devices (sync 1130 S) on two of this app's real controllers, end to end in one process: each with
//! its account's actor on the in-memory reference server and the real link over loopback (as `devices_link_tests.rs`), each
//! with a made-up VRChat (recorded replies: nothing reaches VRChat). The hand-over with the person's consent, the account
//! asked for, a giver whose session ended, the sign-out's two choices, one event host whose messages reach the other once, and
//! an account switch, a removal, a crash and a link that went away in the middle of these.

use super::*;
use crate::controller::vrchat_devices::through::WhyNot;
use crate::controller::vrchat_devices::Role;
use crate::controller::vrchat_login::Acts;
use crate::devices::Consent;
use orbiters_core::vrchat_api::{Routed, Sent, SharedPace};
use serde_json::json;
use std::time::{Duration, Instant};

const VRCHAT: &str = "usr_00000000-0000-4000-8000-0000000000dd";

fn switches_on(d: &Dev) {
    d.ctl.devices.locked().start_network = true;
    d.ctl.update(|s| s.settings.devices.sync = true);
}

/// A made-up VRChat: who is signed in is `who` (a 401 when it is `None`), everything else is not found. Every request recorded.
fn vrchat(who: Arc<Mutex<Option<&'static str>>>) -> Arc<dyn Fn(&Sent) -> Routed + Send + Sync> {
    Arc::new(move |s: &Sent| {
        if s.url.ends_with("/auth/user") && s.method == "GET" {
            return match *who.lock().unwrap() {
                Some(id) => Routed::Answer(200, json!({ "id": id, "displayName": "Pebble" })),
                None => Routed::Answer(401, json!({ "error": { "message": "Missing Credentials" } })),
            };
        }
        if s.url.ends_with("/logout") {
            return Routed::Answer(200, json!({}));
        }
        Routed::Answer(404, json!({}))
    })
}

fn signed_in(d: &Dev, who: &Arc<Mutex<Option<&'static str>>>) -> Arc<Mutex<Vec<Sent>>> {
    d.ctl.test_vrchat_for_member(Some(VRCHAT), vrchat(who.clone()))
}

/// Signed out of VRChat, its last account `last` (shown as "sign in again"), VRChat allowed by Orbiters.
fn signed_out(d: &Dev, last: &str, who: &Arc<Mutex<Option<&'static str>>>) -> Arc<Mutex<Vec<Sent>>> {
    let sent = d.ctl.test_vrchat_for_member(None, vrchat(who.clone()));
    let last = last.to_string();
    let stamp = d.ctl.vrchat_now().unwrap();
    d.ctl.publish_login(&stamp, |st, _| st.known = Some(orbiters_core::vrchat_api::User { id: last, display_name: "Pebble".into(), ..Default::default() }));
    sent
}

fn user_of(d: &Dev) -> Option<String> {
    d.ctl.view().vrchat_login.user.as_ref().map(|u| u.id.clone())
}

fn role_of(d: &Dev) -> Option<Role> {
    d.ctl.devices_share().map(|s| s.role.locked().clone())
}

fn asks(d: &Dev) -> Vec<String> {
    d.status().vrchat_asks.iter().map(|a| a.id.clone()).collect()
}

/// The person on `d` answers the question shown (the first one), with the code and account it shows.
fn answer(d: &mut Dev, consent: Consent) {
    let q = d.status().vrchat_asks.first().expect("a question is up").clone();
    press_on(d, &q, consent);
}

/// The press on question `q` as it was shown.
fn press_on(d: &mut Dev, q: &crate::devices::VrchatAsk, consent: Consent) {
    d.press(Action::VrchatAnswer { question: q.question.clone(), code: q.code.clone(), account: q.account.clone(), consent });
}

/// "Sign out here only" pressed on what `d` shows now.
fn here_only(d: &Dev) -> crate::controller::vrchat_login::Command {
    crate::controller::vrchat_login::Command::SignOutHere { version: d.ctl.view().vrchat_login.session }
}

/// "Sign out everywhere" pressed on what `d` shows now.
fn everywhere(d: &Dev) -> crate::controller::vrchat_login::Command {
    crate::controller::vrchat_login::Command::SignOutEverywhere { version: d.ctl.view().vrchat_login.session }
}

/// The store key of `d`'s devices now (tests read its store).
fn key_of(d: &Dev) -> Option<crate::controller::vrchat_devices::StoreKey> {
    scope_of(d).map(|s| s.key())
}

/// A press's scope on `d` now (round 6: made only where a press happens).
fn scope_of(d: &Dev) -> Option<crate::controller::vrchat_devices::Scope> {
    d.ctl.vrchat_scope_at_press().ok().flatten()
}

fn hand_outs(sent: &Arc<Mutex<Vec<Sent>>>) -> usize {
    sent.lock().unwrap().iter().filter(|s| s.url.ends_with("/auth/user")).count()
}

/// Pumps both actors until `done` holds (the links and the hand-over run on their own threads meanwhile).
fn until(a: &mut Dev, b: &mut Dev, what: &str, done: impl Fn(&Dev, &Dev) -> bool) {
    let start = Instant::now();
    while !done(a, b) {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "waited too long for: {what} (a: {:?} {:?} {:?} link {}, b: {:?} {:?} {:?} {:?} link {})",
            role_of(a),
            asks(a),
            a.status().state,
            a.actor.direct.is_some(),
            role_of(b),
            user_of(b),
            b.ctl.view().vrchat_login.from_device,
            b.status().state,
            b.actor.direct.is_some()
        );
        a.pump();
        b.pump();
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Pumps both for `for_` and checks `never` holds at no point.
fn never(a: &mut Dev, b: &mut Dev, for_: Duration, what: &str, never: impl Fn(&Dev, &Dev) -> bool) {
    let start = Instant::now();
    while start.elapsed() < for_ {
        assert!(!never(a, b), "{what}");
        a.pump();
        b.pump();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(!never(a, b), "{what}");
}

/// a and b paired, both switches on, each reaching the other directly over loopback.
fn linked(srv: &MemServer) -> (Dev, Dev) {
    let (mut a, mut b) = two(srv);
    switches_on(&a);
    switches_on(&b);
    until(&mut a, &mut b, "each reaches the other directly", |a, b| {
        a.status().devices.iter().any(|d| d.link == Some(crate::device_link_view::LinkLine::Lan)) && b.status().devices.iter().any(|d| d.link == Some(crate::device_link_view::LinkLine::Lan))
    });
    (a, b)
}

#[test]
fn a_device_without_a_session_gets_the_other_s_once_the_person_there_allows_it() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let a_sent = signed_in(&a, &who);
    let b_sent = signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    // b asks; a's person is asked (in the window and the tray), and nothing leaves a meanwhile.
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    assert!(user_of(&b).is_none());
    assert_eq!(hand_outs(&a_sent), 0, "nothing given, not even looked at, before the person answers");
    let told = crate::system_notice::take_shown_of("use your VRChat sign-in?");
    assert!(told.iter().any(|(title, _)| title.starts_with("Let ") && title.ends_with("use your VRChat sign-in?")), "{told:?}");
    // Always: b gets a's session (the account it last had), shared on both; a remembers b.
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b signed in with a's session", |_, b| user_of(b).is_some());
    assert_eq!(user_of(&b).as_deref(), Some(VRCHAT));
    until(&mut a, &mut b, "both say the session is shared", |a, b| a.ctl.view().vrchat_login.shared && b.ctl.view().vrchat_login.shared);
    assert!(a.status().devices.iter().any(|d| d.id == b_id && d.vrchat_always));
    assert!(asks(&a).is_empty());
    a.pump();
    assert_eq!(a.ctl.devices_share().unwrap().told_for_tests(), 0, "what was told is forgotten with its question (S16)");
    // b checked it with VRChat once, with a's cookie (the made-up one), and kept it: never through Orbiters.
    assert!(b_sent.lock().unwrap().iter().any(|s| s.url.ends_with("/auth/user")));
    for (_, _, _, item, _) in srv.0.lock().unwrap().accepted.iter() {
        assert!(!["vrchat", "session", "cookie"].iter().any(|w| item.header.kind.contains(w)), "a session in the mailbox: {}", item.header.kind);
    }
    // The line "Getting your sign-in from…" is gone once signed in.
    assert!(b.ctl.view().vrchat_login.from_device.is_none());
}

#[test]
fn the_account_asked_for_and_a_giver_whose_session_ended_give_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    a.ctl.start_vrchat_diagnostics();
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let a_sent = signed_in(&a, &who);
    // b last had another account: a says so and sends nothing; nobody is asked.
    signed_out(&b, "usr_someone_else", &who);
    never(&mut a, &mut b, Duration::from_secs(3), "another account than the one shown here", |a, b| user_of(b).is_some() || !asks(a).is_empty());
    assert_eq!(hand_outs(&a_sent), 0);
    // b's last account is a's, a's person said Always, but VRChat ended a's session: a looks, says so, gives nothing.
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    *who.lock().unwrap() = None;
    answer(&mut a, Consent::Always);
    // a looks when b asks again, on threads and a link that take the time the computer leaves them: waited for, not given seconds.
    until(&mut a, &mut b, "a looks before giving, and its own session ends with it", |a, b| {
        assert!(user_of(b).is_none(), "a session VRChat ended is given");
        hand_outs(&a_sent) >= 1 && a.ctl.vrchat_session().is_none()
    });
    never(&mut a, &mut b, Duration::from_secs(4), "a session VRChat ended is given", |_, b| user_of(b).is_some());
    assert!(a.ctl.vrchat_session().is_none());
    // That end went to the diagnostics (with what the controller holding the process-wide sink knows of its devices).
    let ends = crate::controller::vrchat_devices::ENDS.lock().unwrap();
    assert!(ends.iter().any(|l| l["call"] == "GET /auth/user" && l["status"] == 401 && l["class"] == "unauthorized_confirmed"), "{ends:?}");
}

#[test]
fn signing_out_here_only_keeps_the_others_signed_in_and_stops_asking() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let a_sent = signed_in(&a, &who);
    let b_sent = signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b signed in", |_, b| user_of(b).is_some() && b.ctl.view().vrchat_login.shared);
    // Here only: b forgets it, VRChat is not told, a stays signed in, and b does not take it back by itself.
    b.ctl.vrchat_command(here_only(&b));
    until(&mut a, &mut b, "b signed out", |_, b| user_of(b).is_none() && !b.ctl.view().vrchat_login.busy);
    assert!(!b_sent.lock().unwrap().iter().any(|s| s.url.ends_with("/logout")), "VRChat not told");
    assert!(a.ctl.vrchat_session().is_some(), "a stays signed in");
    let given = hand_outs(&a_sent);
    never(&mut a, &mut b, Duration::from_secs(3), "b takes the session back after signing out here", |_, b| user_of(b).is_some());
    assert_eq!(hand_outs(&a_sent), given, "b did not even ask");
    // Everywhere, from a: VRChat is told (it ends the session on every device holding it).
    a.ctl.vrchat_command(everywhere(&a));
    until(&mut a, &mut b, "a signed out", |a, _| user_of(a).is_none() && !a.ctl.view().vrchat_login.busy);
    assert!(a_sent.lock().unwrap().iter().any(|s| s.url.ends_with("/logout") && s.method == "PUT"), "VRChat told");
}

#[test]
fn one_device_holds_the_events_and_the_other_gets_them_once() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    for d in [&a, &b] {
        d.ctl.update(|s| s.launcher.source = Source::SignedIn { user_id: VRCHAT.into(), name: "Pebble".into() });
    }
    until(&mut a, &mut b, "one host and one follower", |a, b| {
        matches!((role_of(a), role_of(b)), (Some(Role::Host { .. }), Some(Role::Follow { .. })) | (Some(Role::Follow { .. }), Some(Role::Host { .. })))
    });
    let (host, follower) = if matches!(role_of(&a), Some(Role::Host { .. })) { (&a, &b) } else { (&b, &a) };
    // The follower's list: one friend, offline; its pipeline is the host's stand-in (no websocket here).
    let friend = "usr_00000000-0000-4000-8000-0000000000aa";
    follower.ctl.test_list(orbiters_core::launcher::LauncherState {
        source: Source::SignedIn { user_id: VRCHAT.into(), name: "Pebble".into() },
        friends: vec![orbiters_core::launcher_feed::friend(&json!({"id": friend, "displayName": "Nova", "location": "offline"}), false).unwrap()],
        ..Default::default()
    });
    follower.ctl.launcher_open_pipeline_for_tests();
    assert!(follower.ctl.vrchat_following(VRCHAT));
    // The host's pipeline says the friend came online: the follower's list follows it.
    let message = json!({"type": "friend-online", "content": json!({"userId": friend, "location": "private", "platform": "standalonewindows", "user": {"id": friend, "displayName": "Nova", "status": "active"}}).to_string()}).to_string();
    // Sent once: delivered (acknowledged), not repeated until it shows (S12).
    host.ctl.vrchat_forward(VRCHAT, &message);
    let start = Instant::now();
    while follower.ctl.view().launcher.friend(friend).map(|f| f.presence) != Some(orbiters_core::launcher::Presence::InGame) {
        assert!(start.elapsed() < Duration::from_secs(10), "the follower never got the host's one message");
        std::thread::sleep(Duration::from_millis(50));
    }
    // A turn before each call goes through the host (its limiter); the follower's own is not the only one.
    let share = follower.ctl.devices_share().unwrap();
    let host_id = host.actor.engine.id();
    let pace = crate::controller::vrchat_devices::test_pace(&share, host_id, VRCHAT);
    assert!(pace.ask(VRCHAT, "users").is_some(), "the host answers a turn");
    assert!(pace.ask("usr_another", "users").is_none(), "another account paces alone");
}

#[test]
fn an_account_switch_in_the_middle_takes_nothing_under_the_new_account() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let a_sent = signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    // b's Orbiters account changes before a's person answers: b's actor is not current any more.
    b.ctl.sign_in_for_test("77");
    answer(&mut a, Consent::Always);
    never(&mut a, &mut b, Duration::from_secs(4), "a session taken under another Orbiters account", |_, b| user_of(b).is_some());
    assert_eq!(hand_outs(&a_sent), 0, "nothing given to a device whose account changed");
}

#[test]
fn a_device_removed_in_the_middle_loses_its_question_and_gets_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let a_sent = signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    let shown = a.status().vrchat_asks[0].clone();
    a.press(Action::Remove(b_id.clone()));
    a.pump();
    assert!(asks(&a).is_empty(), "the question of a removed device goes");
    a.pump();
    assert_eq!(a.ctl.devices_share().unwrap().told_for_tests(), 0, "and what was told of it (S16)");
    // A press made on the question shown before answers nothing.
    press_on(&mut a, &shown, Consent::Always);
    never(&mut a, &mut b, Duration::from_secs(3), "a removed device gets the session", |_, b| user_of(b).is_some());
    assert_eq!(hand_outs(&a_sent), 0);
    assert!(a.status().devices.iter().all(|d| !d.vrchat_always));
}

#[test]
fn always_holds_through_a_crash_and_a_link_that_went_away() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    // b crashes while it waits; a's link goes away and comes back, then a's person answers Always.
    b.restart(&srv);
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    assert!(a.ctl.devices_share().is_none(), "the share ends with the link");
    switches_on(&a);
    until(&mut a, &mut b, "a's link back", |a, _| a.ctl.devices_share().is_some());
    until(&mut a, &mut b, "a asks its person again", |a, _| asks(a) == [b_id.clone()]);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b signed in", |_, b| user_of(b).is_some());
    // The session ends on b; asked again, a gives it without asking its person (Always is kept), after a's link came back again.
    b.ctl.vrchat_command(here_only(&b));
    until(&mut a, &mut b, "b signed out", |_, b| user_of(b).is_none() && !b.ctl.view().vrchat_login.busy);
    b.ctl.vrchat_allow_asks(scope_of(&b).as_ref());
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    switches_on(&a);
    until(&mut a, &mut b, "b signed in again, nobody asked", |a, b| {
        assert!(asks(a).is_empty(), "Always held");
        user_of(b).is_some()
    });
}

fn hosting(a: &Dev, b: &Dev) -> bool {
    matches!((role_of(a), role_of(b)), (Some(Role::Host { .. }), Some(Role::Follow { .. })) | (Some(Role::Follow { .. }), Some(Role::Host { .. })))
}

/// The event host through a crash and a removal: the host crashing and coming back is followed again; a host removed by the
/// follower is replaced by it, and the removed device holds nothing.
#[test]
fn the_event_host_comes_back_after_a_crash_and_is_replaced_when_removed() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    until(&mut a, &mut b, "one host and one follower", hosting);
    // The host crashes (its actor and its link start again from its file): one hosts again, the other follows.
    if matches!(role_of(&a), Some(Role::Host { .. })) {
        a.restart(&srv);
    } else {
        b.restart(&srv);
    }
    until(&mut a, &mut b, "one host and one follower after the crash", hosting);
    // The follower removes the host: it holds the events itself; the removed device holds nothing.
    let a_hosts = matches!(role_of(&a), Some(Role::Host { .. }));
    if a_hosts {
        b.press(Action::Remove(a.actor.engine.id().to_string()));
    } else {
        a.press(Action::Remove(b.actor.engine.id().to_string()));
    }
    // The removed device's lease is never taken over while it lives (round 4, the foundation's lease: a claim over it is
    // refused, and a refused claim makes no host); its life ends first.
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        a.pump();
        b.pump();
        let follower = if a_hosts { &b } else { &a };
        assert!(!matches!(role_of(follower), Some(Role::Host { .. })), "a host over another device's live lease");
        std::thread::sleep(Duration::from_millis(30));
    }
    later(&srv, LEASE_LAPSED_MS);
    until(&mut a, &mut b, "the follower hosts, the removed device does not", |a, b| {
        let (follower, removed) = if a_hosts { (b, a) } else { (a, b) };
        matches!(role_of(follower), Some(Role::Host { .. })) && !matches!(role_of(removed), Some(Role::Host { .. }) | Some(Role::Follow { .. }))
    });
}

/// A follower whose Orbiters account changed applies none of the host's messages.
#[test]
fn a_follower_whose_account_changed_applies_nothing_of_the_host() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    for d in [&a, &b] {
        d.ctl.update(|s| s.launcher.source = Source::SignedIn { user_id: VRCHAT.into(), name: "Pebble".into() });
    }
    until(&mut a, &mut b, "one host and one follower", hosting);
    let (host, follower) = if matches!(role_of(&a), Some(Role::Host { .. })) { (&a, &b) } else { (&b, &a) };
    follower.ctl.launcher_open_pipeline_for_tests();
    let share = follower.ctl.devices_share().unwrap();
    follower.ctl.sign_in_for_test("77");
    let message = json!({"type": "friend-online", "content": json!({"userId": "usr_x", "location": "private"}).to_string()}).to_string();
    for _ in 0..20 {
        host.ctl.vrchat_forward(VRCHAT, &message);
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(share.position_for_tests(), None, "a batch taken under another account");
}

// ---- Review round (REVIEW-S.md): each scenario, end to end -------------------------------------------------------------------

/// A made-up VRChat whose look at who is signed in takes 1.5 s while `slow` is set (and counts how often it began).
fn vrchat_slow(who: Arc<Mutex<Option<&'static str>>>, slow: Arc<AtomicBool>, began: Arc<std::sync::atomic::AtomicUsize>) -> Arc<dyn Fn(&Sent) -> Routed + Send + Sync> {
    let inner = vrchat(who);
    Arc::new(move |s: &Sent| {
        if s.url.ends_with("/auth/user") && slow.load(Ordering::SeqCst) {
            began.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(1500));
        }
        inner(s)
    })
}

/// b holds a's session (Always), then signs out here and asks again (as after its session ended).
fn always_then_signed_out_here(a: &mut Dev, b: &mut Dev, who: &Arc<Mutex<Option<&'static str>>>) {
    always_then(a, b, who, |_, _| {});
}

/// [`always_then_signed_out_here`], with `meanwhile` done before b asks again.
fn always_then(a: &mut Dev, b: &mut Dev, who: &Arc<Mutex<Option<&'static str>>>, meanwhile: impl FnOnce(&mut Dev, &mut Dev)) {
    let b_id = b.actor.engine.id().to_string();
    until(a, b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    answer(a, Consent::Always);
    until(a, b, "b signed in", |_, b| user_of(b).is_some());
    b.ctl.vrchat_command(here_only(&b));
    until(a, b, "b signed out", |_, b| user_of(b).is_none() && !b.ctl.view().vrchat_login.busy);
    meanwhile(a, b);
    signed_out(b, VRCHAT, who);
    b.ctl.vrchat_allow_asks(scope_of(&b).as_ref());
}

/// S01: a giver that cannot verify its devices with Orbiters right now gives nothing, Always or not; once it can, it gives.
#[test]
fn a_giver_that_cannot_verify_its_devices_with_orbiters_gives_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    // Orbiters out of reach for a, its last verification from before b asks again: fail closed.
    always_then(&mut a, &mut b, &who, |a, b| {
        a.down.store(true, Ordering::SeqCst);
        pump_all(&mut [a, b], Duration::from_millis(300));
    });
    // b's question within a second, then the 3 s its give waits for a's roster at most.
    never(&mut a, &mut b, Duration::from_millis(5500), "a session given on a roster not verified with Orbiters", |_, b| user_of(b).is_some());
    a.down.store(false, Ordering::SeqCst);
    until(&mut a, &mut b, "given once a's devices are verified again", |_, b| user_of(b).is_some());
}

/// S02: "This time" answered for one VRChat account gives nothing of another the giver switched to meanwhile; the device is
/// asked again for that one.
#[test]
fn this_time_is_for_that_request_and_that_vrchat_account_only() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let other = Arc::new(Mutex::new(Some("usr_other")));
    signed_in(&a, &who);
    // b had no account before: the giver's is fine, but only the one the person was asked about.
    b.ctl.test_vrchat_for_member(None, vrchat(who.clone()));
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    assert!(a.status().vrchat_asks[0].account == "Pebble");
    // a switches to another VRChat account, then its person answers the question shown (about the first one).
    let a_sent = a.ctl.test_vrchat_for_member(Some("usr_other"), vrchat(other.clone()));
    answer(&mut a, Consent::ThisTime);
    never(&mut a, &mut b, Duration::from_secs(4), "another account's session given on a This time", |_, b| user_of(b).is_some());
    assert_eq!(hand_outs(&a_sent), 0, "not even looked at");
    until(&mut a, &mut b, "asked again, for the other account", |a, _| asks(a) == [b_id.clone()]);
}

/// S03: two devices with the same name: each question and row carries the code of its key, which each device shows as its
/// own, and the look-alike is said; answering one device's question gives nothing to the other.
#[test]
fn two_devices_with_the_same_name_are_told_apart_by_their_codes() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let mut c = Dev::new(&srv);
    join(&mut a, &mut c, false);
    for d in [&a, &b, &c] {
        switches_on(d);
        d.ctl.update(|s| s.settings.devices.name = "Desk PC".into());
    }
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    signed_out(&c, VRCHAT, &who);
    let start = Instant::now();
    while a.status().vrchat_asks.len() < 2 {
        assert!(start.elapsed() < Duration::from_secs(30), "both ask: {:?}", a.status().vrchat_asks);
        for d in [&mut a, &mut b, &mut c] {
            d.pump();
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let status = a.status();
    let (b_code, c_code) = (b.status().this_code, c.status().this_code);
    assert_ne!(b_code, c_code);
    assert!(status.vrchat_asks.iter().all(|q| q.look_alike && (q.code == b_code || q.code == c_code)));
    assert!(status.devices.iter().all(|d| d.look_alike && !d.code.is_empty()));
    // The person answers b's question (found by its code), not c's.
    let shown = status.vrchat_asks.iter().find(|q| q.code == b_code).unwrap().clone();
    press_on(&mut a, &shown, Consent::Always);
    let start = Instant::now();
    while user_of(&b).is_none() {
        assert!(start.elapsed() < Duration::from_secs(30), "b signed in");
        for d in [&mut a, &mut b, &mut c] {
            d.pump();
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(user_of(&c).is_none(), "c got nothing of b's answer");
}

/// S05: taking Always back while the giver's VRChat look is under way gives nothing.
#[test]
fn taking_always_back_during_validation_gives_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let (slow, began) = (Arc::new(AtomicBool::new(false)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    a.ctl.test_vrchat_for_member(Some(VRCHAT), vrchat_slow(who.clone(), slow.clone(), began.clone()));
    signed_out(&b, VRCHAT, &who);
    // The first hand-over (a look at the session goes before it: later ones within a minute reuse it).
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    slow.store(true, Ordering::SeqCst);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "a's look under way", |_, _| began.load(Ordering::SeqCst) > 0);
    a.press(Action::VrchatStop(b_id));
    slow.store(false, Ordering::SeqCst);
    never(&mut a, &mut b, Duration::from_secs(4), "a session given after Always was taken back", |_, b| user_of(b).is_some());
}

/// Rule 3: the giver's Orbiters account changes while its VRChat look is under way: nothing leaves.
#[test]
fn a_giver_whose_account_changes_during_validation_gives_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let (slow, began) = (Arc::new(AtomicBool::new(false)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    a.ctl.test_vrchat_for_member(Some(VRCHAT), vrchat_slow(who.clone(), slow.clone(), began.clone()));
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    slow.store(true, Ordering::SeqCst);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "a's look under way", |_, _| began.load(Ordering::SeqCst) > 0);
    a.ctl.sign_in_for_test("78");
    never(&mut a, &mut b, Duration::from_secs(4), "a session given under an account that changed", |_, b| user_of(b).is_some());
}

/// S06: a revocation the disk refuses still holds at once, and nothing is given to anyone until it is kept.
#[test]
fn a_revocation_that_cannot_be_kept_blocks_every_hand_over() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let a_sent = signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    always_then_signed_out_here(&mut a, &mut b, &who);
    let a_key = a.actor.engine.id().to_string();
    crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().insert(a_key.clone());
    let given = hand_outs(&a_sent);
    a.press(Action::VrchatStop(b.actor.engine.id().to_string()));
    assert!(a.status().vrchat_blocked && a.status().devices.iter().all(|d| !d.vrchat_always));
    never(&mut a, &mut b, Duration::from_secs(3), "a session given while a revocation is not kept", |_, b| user_of(b).is_some());
    assert_eq!(hand_outs(&a_sent), given);
    crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().remove(&a_key);
    until(&mut a, &mut b, "kept at last, and the device is asked about again", |a, _| !a.status().vrchat_blocked && !asks(a).is_empty());
}

/// S06: an Always the disk refuses gives nothing.
#[test]
fn an_always_that_cannot_be_kept_gives_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let a_sent = signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    let a_key = a.actor.engine.id().to_string();
    crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().insert(a_key.clone());
    answer(&mut a, Consent::Always);
    never(&mut a, &mut b, Duration::from_secs(3), "a session given on an Always that was not kept", |_, b| user_of(b).is_some());
    assert_eq!(hand_outs(&a_sent), 0);
    crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().remove(&a_key);
}

/// S07: with the switch off a sign-out writes nothing of this feature; with it on, "Sign out here only" keeps the refusal
/// first, and when it cannot, nothing is signed out and the person is told.
#[test]
fn a_sign_out_keeps_its_refusal_first_and_writes_nothing_with_the_switch_off() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b signed in", |_, b| user_of(b).is_some() && b.ctl.view().vrchat_login.shared);
    // The disk refuses: not signed out, said.
    crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().insert(b_id.clone());
    b.ctl.vrchat_command(here_only(&b));
    until(&mut a, &mut b, "the sign-out refused", |_, b| !b.ctl.view().vrchat_login.busy);
    assert!(user_of(&b).is_some() && b.ctl.view().vrchat_login.error.is_some());
    crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().remove(&b_id);
    b.ctl.vrchat_command(here_only(&b));
    until(&mut a, &mut b, "b signed out", |_, b| user_of(b).is_none() && !b.ctl.view().vrchat_login.busy);
    assert!(b.ctl.vrchat_asks_refused(key_of(&b).as_ref()), "kept");
    // The switch off: a sign-out of a's own writes nothing of this feature.
    a.ctl.update(|s| s.settings.devices.sync = false);
    let key = format!("{}/{}", a.actor.account, a.actor.engine.id());
    let before = crate::controller::vrchat_devices::KEPT.lock().unwrap().get(&key).cloned();
    a.ctl.vrchat_command(everywhere(&a));
    until(&mut a, &mut b, "a signed out", |a, _| user_of(a).is_none() && !a.ctl.view().vrchat_login.busy);
    assert_eq!(crate::controller::vrchat_devices::KEPT.lock().unwrap().get(&key).cloned(), before, "nothing written with the switch off");
}

/// S08: a shared session's status says so at every publish (a waiting state that reset it is put right), and a plain Sign out
/// of it is refused with what to choose.
#[test]
fn a_shared_session_never_offers_a_plain_sign_out() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b signed in, shared", |_, b| user_of(b).is_some() && b.ctl.view().vrchat_login.shared);
    let stamp = b.ctl.vrchat_now().unwrap();
    b.ctl.publish_login(&stamp, |st, _| st.shared = false);
    assert!(b.ctl.view().vrchat_login.shared, "the session's own state, not a reset flag");
    b.ctl.vrchat_command(crate::controller::vrchat_login::Command::SignOut);
    until(&mut a, &mut b, "the plain sign-out answered", |_, b| !b.ctl.view().vrchat_login.busy);
    assert!(user_of(&b).is_some(), "still signed in");
    assert!(b.ctl.view().vrchat_login.error.as_deref().is_some_and(|e| e.contains("Sign out here only")));
}

/// S10 (round 3): an approved device not signed in to that VRChat account gets no events and no turns; evidence is single-use
/// per renewal and a stale or replayed one is refused; a follower's reported waits hold only its own turns, never the host's;
/// signing out ends its subscription at the next delivery.
#[test]
fn a_hostile_approved_device_gets_no_events_and_cannot_stall_the_host() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    until(&mut a, &mut b, "a hosts its account", |a, _| matches!(role_of(a), Some(Role::Host { .. })));
    let (a_id, b_id) = (a.actor.engine.id(), b.actor.engine.id());
    let share = b.ctl.devices_share().unwrap();
    let call = |kind, body: serde_json::Value| match share.call_for_tests(&a_id, kind, body.to_string().as_bytes()) {
        Some(orbiters_link::Reply::Ok(b)) => serde_json::from_slice::<serde_json::Value>(&b).unwrap(),
        other => panic!("{other:?}"),
    };
    for evidence in [0u64, 1, 2, u64::MAX] {
        assert_eq!(call(orbiters_link::wire::HOST_EVENTS, json!({ "follow": VRCHAT, "evidence": evidence }))["ok"], false, "not signed in to that account");
    }
    assert!(call(orbiters_link::wire::RATE_SLOT, json!({ "wait": 3_600_000u64 }))["w"].is_null(), "no follower, no say");
    // Signed in, it follows with fresh evidence; the evidence it renewed with is used up.
    signed_in(&b, &who);
    until(&mut a, &mut b, "b follows a", |_, b| matches!(role_of(b), Some(Role::Follow { .. })));
    let queue = a.ctl.devices_share().unwrap().host_queue_for_tests().expect("a hosts");
    let used = queue.follower_evidence(&b_id).expect("b follows");
    assert_eq!(call(orbiters_link::wire::HOST_EVENTS, json!({ "follow": VRCHAT, "evidence": used }))["ok"], false, "the evidence it renewed with, again");
    assert_eq!(call(orbiters_link::wire::HOST_EVENTS, json!({ "follow": VRCHAT, "evidence": used.saturating_sub(1) }))["ok"], false, "older evidence");
    // Its waits hold its own turns only: the host's own calls go on.
    call(orbiters_link::wire::RATE_SLOT, json!({ "wait": 3_600_000u64 }));
    call(orbiters_link::wire::RATE_SLOT, json!({ "wait": 3_600_000u64 }));
    let host_wait = orbiters_core::vrchat_api::host_turn("users");
    assert!(host_wait < Duration::from_secs(30), "the host held by a peer's report: {host_wait:?}");
    let own = call(orbiters_link::wire::RATE_SLOT, json!({ "f": "worlds" }))["w"].as_u64().unwrap();
    assert!((50_000..=60_000).contains(&own), "its own turn waits at most a minute: {own}");
    let unknown = call(orbiters_link::wire::RATE_SLOT, json!({ "f": "made-up-family" }))["w"].as_u64().unwrap();
    assert!(unknown >= 50_000, "a name the host does not know is its \"other\" family, waiting too: {unknown}");
    // b signs out: its evidence says so, and its subscription ends at the next delivery.
    b.ctl.test_vrchat_for_member(None, vrchat(who.clone()));
    until(&mut a, &mut b, "the host knows b is signed out", |a, _| a.ctl.devices_share().unwrap().evidence_for_tests(&b_id, VRCHAT).is_none());
    a.ctl.vrchat_forward(VRCHAT, &json!({"type": "friend-online", "content": "{}"}).to_string());
    until(&mut a, &mut b, "b's subscription ended", |a, _| a.ctl.devices_share().unwrap().host_queue_for_tests().is_some_and(|q| q.followers() == 0));
}

/// S11: a host that switches VRChat account ends its subscriptions first: nothing of the new account reaches the old follower.
#[test]
fn a_host_that_switches_account_ends_its_subscriptions_first() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    for d in [&a, &b] {
        d.ctl.update(|s| s.launcher.source = Source::SignedIn { user_id: VRCHAT.into(), name: "Pebble".into() });
    }
    until(&mut a, &mut b, "one host and one follower", hosting);
    let (mut host, mut follower) = if matches!(role_of(&a), Some(Role::Host { .. })) { (a, b) } else { (b, a) };
    follower.ctl.launcher_open_pipeline_for_tests();
    let other = Arc::new(Mutex::new(Some("usr_other")));
    host.ctl.test_vrchat_for_member(Some("usr_other"), vrchat(other));
    until(&mut host, &mut follower, "the host's role for the old account ended", |h, _| !matches!(role_of(h), Some(Role::Host { user, .. }) if user == VRCHAT));
    assert_eq!(host.ctl.devices_share().unwrap().host_queue_for_tests().map_or(0, |q| q.followers()), 0);
    let at = follower.ctl.devices_share().unwrap().position_for_tests();
    host.ctl.vrchat_forward("usr_other", &json!({"type": "friend-online", "content": "{}"}).to_string());
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(follower.ctl.devices_share().unwrap().position_for_tests(), at, "nothing of the other account delivered");
}

/// S12: offline, online and offline again with the same text inside a minute all reach the follower (no payload dedupe), each
/// delivered once.
#[test]
fn successive_presence_changes_all_reach_the_follower() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    for d in [&a, &b] {
        d.ctl.update(|s| s.launcher.source = Source::SignedIn { user_id: VRCHAT.into(), name: "Pebble".into() });
    }
    until(&mut a, &mut b, "one host and one follower", hosting);
    let (host, follower) = if matches!(role_of(&a), Some(Role::Host { .. })) { (&a, &b) } else { (&b, &a) };
    let friend = "usr_00000000-0000-4000-8000-0000000000aa";
    follower.ctl.test_list(orbiters_core::launcher::LauncherState {
        source: Source::SignedIn { user_id: VRCHAT.into(), name: "Pebble".into() },
        friends: vec![orbiters_core::launcher_feed::friend(&json!({"id": friend, "displayName": "Nova", "location": "offline"}), false).unwrap()],
        ..Default::default()
    });
    follower.ctl.launcher_open_pipeline_for_tests();
    let online = json!({"type": "friend-online", "content": json!({"userId": friend, "location": "private", "platform": "standalonewindows", "user": {"id": friend, "displayName": "Nova", "status": "active"}}).to_string()}).to_string();
    let offline = json!({"type": "friend-offline", "content": json!({"userId": friend}).to_string()}).to_string();
    let presence = || follower.ctl.view().launcher.friend(friend).map(|f| f.presence);
    use orbiters_core::launcher::Presence::{InGame, Offline};
    // Last: the follower's acknowledgement of a batch lost on its way back (blocker 6). The host sends that batch again
    // (applied once), and the message after it must not be taken for the batch already applied.
    for (message, expect, acknowledgement_lost) in [(&online, InGame, false), (&offline, Offline, false), (&online, InGame, true), (&offline, Offline, false)] {
        if acknowledgement_lost {
            crate::controller::vrchat_devices::LOSE_ACK.lock().unwrap().insert(follower.actor.engine.id());
        }
        host.ctl.vrchat_forward(VRCHAT, message);
        let start = Instant::now();
        while presence() != Some(expect) {
            assert!(start.elapsed() < Duration::from_secs(10), "{expect:?} never arrived (now {:?})", presence());
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Rule 5: what a device signed in by hand-over and its event host send VRChat is reads only.
#[test]
fn nothing_here_changes_vrchat_on_another_device_s_behalf() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let a_sent = signed_in(&a, &who);
    let b_sent = signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b signed in", |_, b| user_of(b).is_some());
    until(&mut a, &mut b, "one host and one follower", hosting);
    for _ in 0..20 {
        a.pump();
        b.pump();
    }
    for sent in [&a_sent, &b_sent] {
        assert!(sent.lock().unwrap().iter().all(|s| s.method == "GET"), "{:?}", sent.lock().unwrap().iter().map(|s| (s.method.clone(), s.url.clone())).collect::<Vec<_>>());
    }
}

/// S17: an invite, a request or a boop that arrives is told once on this device (by VRChat's notification id), whatever way it
/// came; what was on show when the run started is not told; nothing with the switch off.
#[test]
fn an_arrival_is_told_once_per_device() {
    let srv = MemServer::default();
    let d = Dev::new(&srv);
    let invite = |id: &str, kind: InviteKind| Invite { id: id.into(), kind, from_id: "usr_friend".into(), from_name: "Moss S17\u{202E}".into(), from_icon: String::new(), place: None, message: String::new(), received_at: 1, photo: None };
    let told = || crate::system_notice::take_shown_of("Moss S17").len();
    let _ = crate::system_notice::take_shown_of("Moss S17");
    // Off: nothing.
    d.ctl.update(|s| s.settings.devices.sync = false);
    d.ctl.update(|s| s.devices.offered = Some(true));
    d.ctl.update(|s| s.launcher.invites = vec![invite("not_off", InviteKind::Invite)]);
    switches_on(&d);
    d.ctl.update(|s| s.launcher.invites = vec![invite("not_off", InviteKind::Invite), invite("not_seed", InviteKind::Request)]);
    assert_eq!(told(), 0, "what is on show when it starts is not told");
    d.ctl.update(|s| s.launcher.invites.push(invite("not_new", InviteKind::Invite)));
    d.ctl.update(|s| s.launcher.boops.push(Boop { id: "not_boop".into(), from_id: "usr_friend".into(), from_name: "Moss S17".into(), from_icon: String::new(), emoji: None, received_at: 1 }));
    // The same notification again (from the host, the mailbox): not told again.
    d.ctl.update(|s| s.launcher.invites.retain(|i| i.id != "not_new"));
    d.ctl.update(|s| s.launcher.invites.push(invite("not_new", InviteKind::Invite)));
    assert_eq!(told(), 2, "one invite, one boop, once each");
}

// ---- Round 3 (VERIFY-S.md): each residual, end to end ------------------------------------------------------------------------

/// [`vrchat_slow`] with the look going on while `slow` is set, `took` at most.
fn vrchat_slow_for(who: Arc<Mutex<Option<&'static str>>>, slow: Arc<AtomicBool>, began: Arc<std::sync::atomic::AtomicUsize>, took: Duration) -> Arc<dyn Fn(&Sent) -> Routed + Send + Sync> {
    let inner = vrchat(who);
    Arc::new(move |s: &Sent| {
        if s.url.ends_with("/auth/user") && slow.load(Ordering::SeqCst) {
            began.fetch_add(1, Ordering::SeqCst);
            let start = Instant::now();
            while slow.load(Ordering::SeqCst) && start.elapsed() < took {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        inner(s)
    })
}

/// Signed out of VRChat with `route` as its VRChat, its last account `last`.
fn signed_out_with(d: &Dev, last: &str, route: Arc<dyn Fn(&Sent) -> Routed + Send + Sync>) -> Arc<Mutex<Vec<Sent>>> {
    let sent = d.ctl.test_vrchat_for_member(None, route);
    let stamp = d.ctl.vrchat_now().unwrap();
    let last = last.to_string();
    d.ctl.publish_login(&stamp, |st, _| st.known = Some(orbiters_core::vrchat_api::User { id: last, display_name: "Pebble".into(), ..Default::default() }));
    sent
}

fn pump_all(devs: &mut [&mut Dev], for_: Duration) {
    let start = Instant::now();
    while start.elapsed() < for_ {
        for d in devs.iter_mut() {
            d.pump();
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn until_all(devs: &mut [&mut Dev], what: &str, done: impl Fn(&[&mut Dev]) -> bool) {
    let start = Instant::now();
    while !done(devs) {
        assert!(start.elapsed() < Duration::from_secs(30), "waited too long for: {what}");
        for d in devs.iter_mut() {
            d.pump();
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// S01: a device removed on a third device while the giver's VRChat look is under way (the giver's roster young but read
/// before the removal) gets nothing: the giver releases only on a roster read begun after its look.
#[test]
fn a_removal_committed_on_another_device_during_the_look_is_seen_before_giving() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let mut c = Dev::new(&srv);
    join(&mut a, &mut c, false);
    for d in [&a, &b, &c] {
        switches_on(d);
    }
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let (slow, began) = (Arc::new(AtomicBool::new(false)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    a.ctl.test_vrchat_for_member(Some(VRCHAT), vrchat_slow_for(who.clone(), slow.clone(), began.clone(), Duration::from_secs(30)));
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until_all(&mut [&mut a, &mut b, &mut c], "a asks its person", |d| asks(d[0]) == [b_id.clone()]);
    slow.store(true, Ordering::SeqCst);
    answer(&mut a, Consent::Always);
    until_all(&mut [&mut a, &mut b, &mut c], "a's look under way", |_| began.load(Ordering::SeqCst) > 0);
    // a reads its roster after the question (b still a member; every turn reads it) ...
    a.pump();
    // ... then c removes b, and a does not read again before its look ends.
    c.press(Action::Remove(b_id.clone()));
    until_all(&mut [&mut c], "the removal committed", |d| d[0].status().devices.iter().all(|x| x.id != b_id));
    slow.store(false, Ordering::SeqCst);
    // The look is over and a takes no turn: a give going by the read before it would leave now.
    let over = Instant::now();
    while over.elapsed() < Duration::from_millis(700) {
        assert!(user_of(&b).is_none(), "a session given to a device removed before the release");
        std::thread::sleep(Duration::from_millis(50));
    }
    // a reads again (within the time its give waits for that), and b is no member any more.
    pump_all(&mut [&mut a, &mut b, &mut c], Duration::from_millis(1500));
    assert!(user_of(&b).is_none(), "a session given to a device removed before the release");
}

/// S05: taking Always back while a hand-off is in its section waits for it: once the revocation returns, nothing more leaves,
/// and the device's next question goes to the person.
#[test]
fn taking_always_back_waits_for_a_hand_off_in_progress_and_then_nothing_leaves() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    always_then_signed_out_here(&mut a, &mut b, &who);
    let me = a.actor.engine.id();
    // Inside the step (after its last check, before the transport), the revocation starts on a thread of its own (what the
    // press does) and the step holds on 1.5 s: the revocation must wait for the hand-off.
    let waited: Arc<Mutex<Option<Duration>>> = Arc::new(Mutex::new(None));
    let (share, b_key, out) = (Arc::downgrade(&a.ctl.devices_share().unwrap()), b.actor.engine.id().to_string(), waited.clone());
    *crate::controller::vrchat_devices::GIVE_HOOK.lock().unwrap() = Some(Arc::new(move |giver: &orbiters_sync::DeviceId| {
        if *giver != me || out.lock().unwrap().is_some() {
            return;
        }
        *out.lock().unwrap() = Some(Duration::ZERO);
        let (share, b_key, out) = (share.clone(), b_key.clone(), out.clone());
        // (From here on, not from when that thread gets its turn: on a busy computer it began over a second later.)
        let pressed = Instant::now();
        std::thread::spawn(move || {
            if let Some(share) = share.upgrade() {
                share.revoke(&share.scope_now(), &b_key);
            }
            *out.lock().unwrap() = Some(pressed.elapsed());
        });
        std::thread::sleep(Duration::from_millis(1500));
    }));
    until(&mut a, &mut b, "the revocation ended", |_, _| waited.lock().unwrap().is_some_and(|w| !w.is_zero()));
    *crate::controller::vrchat_devices::GIVE_HOOK.lock().unwrap() = None;
    let waited = waited.lock().unwrap().unwrap();
    assert!(waited >= Duration::from_millis(1500), "the revocation returned while a hand-off was still before the transport ({waited:?})");
    // The one decided before the revocation arrives; the next is asked of the person.
    until(&mut a, &mut b, "b signed in by the hand-off decided first", |_, b| user_of(b).is_some());
    b.ctl.vrchat_command(here_only(&b));
    until(&mut a, &mut b, "b signed out", |_, b| user_of(b).is_none() && !b.ctl.view().vrchat_login.busy);
    signed_out(&b, VRCHAT, &who);
    b.ctl.vrchat_allow_asks(scope_of(&b).as_ref());
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "asked of the person again", |a, _| asks(a) == [b_id.clone()]);
    assert!(user_of(&b).is_none());
}

/// S02: a press made on a question of the share before (made again since: a link that went away and came back) answers
/// nothing, nor one made with another code or account than the question's.
#[test]
fn a_press_made_before_the_share_was_made_again_answers_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    let before = a.status().vrchat_asks[0].clone();
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    switches_on(&a);
    until(&mut a, &mut b, "the share made again asks again", |a, _| a.status().vrchat_asks.iter().any(|q| q.id == b_id && q.question != before.question));
    let now = a.status().vrchat_asks[0].clone();
    press_on(&mut a, &before, Consent::Always);
    press_on(&mut a, &crate::devices::VrchatAsk { code: "0000-0000-0000-0000".into(), ..now.clone() }, Consent::Always);
    press_on(&mut a, &crate::devices::VrchatAsk { account: "Someone".into(), ..now.clone() }, Consent::Always);
    never(&mut a, &mut b, Duration::from_secs(3), "a press on what is not the question shown answered it", |_, b| user_of(b).is_some());
    assert!(a.status().vrchat_asks.iter().any(|q| q.question == now.question), "the live question is still up");
    press_on(&mut a, &now, Consent::Always);
    until(&mut a, &mut b, "the press on the live question gives", |_, b| user_of(b).is_some());
}

/// S03: two member devices showing one code: the person is never offered an approval for it, an Always already given does
/// not hold, and the rows say so; with the codes told apart again it holds.
#[test]
fn two_member_devices_with_one_code_are_never_given_a_session() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let (a_key, b_key) = (a.actor.engine.id(), b.actor.engine.id());
    let b_id = b_key.to_string();
    always_then(&mut a, &mut b, &who, |_, _| {
        let same = crate::controller::vrchat_devices::code_of(&a_key);
        crate::controller::vrchat_devices::CODES.lock().unwrap().insert(b_key.to_string(), same);
    });
    never(&mut a, &mut b, Duration::from_secs(4), "a session given to a device whose code is another's", |a, b| user_of(b).is_some() || !asks(a).is_empty());
    assert!(a.status().devices.iter().any(|d| d.id == b_id && d.conflict), "the row says so");
    crate::controller::vrchat_devices::CODES.lock().unwrap().remove(&b_key.to_string());
    until(&mut a, &mut b, "given once the codes differ", |_, b| user_of(b).is_some());
}

/// S04: a session given while the taker's VRChat look at it is under way is not kept when, meanwhile, the taker turned sharing
/// off (or its Orbiters account changed).
fn adoption_cut(meanwhile: impl FnOnce(&mut Dev)) {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    let (slow, began) = (Arc::new(AtomicBool::new(false)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    signed_out_with(&b, VRCHAT, vrchat_slow_for(who.clone(), slow.clone(), began.clone(), Duration::from_secs(30)));
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    slow.store(true, Ordering::SeqCst);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b's look at the session under way", |_, _| began.load(Ordering::SeqCst) > 0);
    meanwhile(&mut b);
    slow.store(false, Ordering::SeqCst);
    never(&mut a, &mut b, Duration::from_millis(2500), "a session kept after its taking ended", |_, b| user_of(b).is_some());
}

#[test]
fn a_session_taken_while_its_taker_turns_sharing_off_is_not_kept() {
    adoption_cut(|b| {
        b.ctl.update(|s| s.settings.devices.sync = false);
        b.pump();
    });
}

#[test]
fn a_session_taken_while_its_taker_s_account_changes_is_not_kept() {
    adoption_cut(|b| b.ctl.sign_in_for_test("79"));
}

/// The rows of `d` say this of the last hand-over.
fn not_taken(d: &Dev) -> Option<crate::devices::HandOver> {
    d.status().devices.iter().find_map(|x| x.hand_over)
}

/// A made-up VRChat for the taker: `here` answers each look at the given session; `None`: the network gives way.
fn takers(here: Arc<Mutex<Option<(u16, serde_json::Value)>>>) -> Arc<dyn Fn(&Sent) -> Routed + Send + Sync> {
    Arc::new(move |s: &Sent| match here.lock().unwrap().clone() {
        Some((status, body)) if s.url.ends_with("/auth/user") => Routed::Answer(status, body),
        Some(_) => Routed::Answer(404, json!({})),
        None => Routed::Drop,
    })
}

/// Batch 1239, the night's fault: VRChat takes the giver's sign-in there and not here. Both computers say so; nothing but the
/// one look was sent with it, the giver's own session is neither looked at again nor touched, and it is not tried again by
/// itself; a press tries it again.
#[test]
fn a_sign_in_vrchat_refuses_here_is_said_on_both_and_costs_the_giver_nothing() {
    use crate::devices::{HandOver, NotTaken};
    for (answer, why) in [
        ((401, json!({ "error": { "message": "Missing Credentials" } })), NotTaken::Refused),
        ((200, json!({ "requiresTwoFactorAuth": ["totp", "otp"] })), NotTaken::SecondStep),
    ] {
        let srv = MemServer::default();
        let (mut a, mut b) = linked(&srv);
        let who = Arc::new(Mutex::new(Some(VRCHAT)));
        let a_sent = signed_in(&a, &who);
        let here = Arc::new(Mutex::new(Some(answer)));
        let b_sent = signed_out_with(&b, VRCHAT, takers(here.clone()));
        let b_id = b.actor.engine.id().to_string();
        until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
        let version = a.ctl.vrchat_session_version();
        answer_always(&mut a);
        until(&mut a, &mut b, "both say it", |a, b| not_taken(a) == Some(HandOver { here: false, why }) && not_taken(b) == Some(HandOver { here: true, why }));
        let looks = hand_outs(&a_sent);
        // (A device asks again a second or two after a round that brought nothing.)
        never(&mut a, &mut b, Duration::from_millis(2500), "tried again by itself", |_, _| hand_outs(&b_sent) > 1);
        assert!(b_sent.lock().unwrap().iter().all(|s| s.method == "GET" && s.url.ends_with("/auth/user")), "nothing else was sent with it");
        assert_eq!((user_of(&a).as_deref(), a.ctl.vrchat_session_version(), hand_outs(&a_sent)), (Some(VRCHAT), version, looks), "the giver's session stays, not doubted");
        assert!(!a_sent.lock().unwrap().iter().any(|s| s.url.ends_with("/logout")));
        // Pressed: tried again, and taken now that VRChat takes it.
        *here.lock().unwrap() = Some((200, json!({ "id": VRCHAT, "displayName": "Pebble" })));
        let a_id = a.actor.engine.id().to_string();
        b.press(Action::VrchatTryAgain(a_id));
        until(&mut a, &mut b, "taken after the press", |_, b| user_of(b).is_some());
        until(&mut a, &mut b, "nothing more to say", |a, b| not_taken(a).is_none() && not_taken(b).is_none());
    }
}

/// Batch 1239: the network gave way under the one look (a computer just back on it). It was tried again half an hour later.
#[test]
fn a_look_the_network_cut_is_tried_again_by_itself() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    let here = Arc::new(Mutex::new(None));
    let b_sent = signed_out_with(&b, VRCHAT, takers(here.clone()));
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    answer_always(&mut a);
    until(&mut a, &mut b, "it is said as passing", |_, b| not_taken(b) == Some(crate::devices::HandOver { here: true, why: crate::devices::NotTaken::Passing }));
    assert!(b_sent.lock().unwrap().len() >= 3, "looked again at once first");
    *here.lock().unwrap() = Some((200, json!({ "id": VRCHAT, "displayName": "Pebble" })));
    until(&mut a, &mut b, "signed in by itself", |_, b| user_of(b).is_some());
}

/// A result nobody waits for (another request, a stranger's words) says and changes nothing.
#[test]
fn a_result_for_another_request_is_not_believed() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let a_id = a.actor.engine.id();
    let body = serde_json::to_vec(&json!({ "v": 1, "request": "0".repeat(32), "taken": false, "class": "unauthorized", "at": "look", "status": 401 })).unwrap();
    let reply = b.ctl.devices_share().unwrap().call_for_tests(&a_id, orbiters_link::wire::SESSION_RESULT, &body);
    assert!(matches!(reply, Some(orbiters_link::Reply::Ok(r)) if r.as_ref() == br#"{"ok":false}"#));
    never(&mut a, &mut b, Duration::from_millis(500), "believed", |a, _| not_taken(a).is_some());
}

fn answer_always(d: &mut Dev) {
    answer(d, Consent::Always);
}

/// S08: a sign-out pressed on a session that was replaced since does nothing (VRChat not told, nothing forgotten) and says so.
#[test]
fn a_sign_out_pressed_on_a_session_since_replaced_does_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let first = signed_in(&a, &who);
    let (stale_everywhere, stale_here) = (everywhere(&a), here_only(&a));
    let second = signed_in(&a, &who);
    for stale in [stale_everywhere, stale_here] {
        a.ctl.vrchat_command(stale);
        until(&mut a, &mut b, "the stale sign-out answered", |a, _| !a.ctl.view().vrchat_login.busy);
        assert!(user_of(&a).is_some(), "still signed in");
        assert!(a.ctl.view().vrchat_login.error.as_deref().is_some_and(|e| e.contains("changed since")), "{:?}", a.ctl.view().vrchat_login.error);
    }
    for sent in [&first, &second] {
        assert!(!sent.lock().unwrap().iter().any(|s| s.url.ends_with("/logout")), "VRChat told");
    }
    // Pressed on what is shown now, it is done.
    a.ctl.vrchat_command(everywhere(&a));
    until(&mut a, &mut b, "signed out", |a, _| user_of(a).is_none() && !a.ctl.view().vrchat_login.busy);
    assert!(second.lock().unwrap().iter().any(|s| s.url.ends_with("/logout") && s.method == "PUT"), "VRChat told");
}

/// S06: a revocation the disk refused never comes back as a grant: not after a restart while the disk still refuses (nothing
/// is given or taken), nor once the disk works again (the person is asked again).
#[test]
fn a_revocation_that_could_not_be_kept_never_comes_back_after_a_restart() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    always_then(&mut a, &mut b, &who, |a, b| {
        let a_key = a.actor.engine.id().to_string();
        crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().insert(a_key);
        a.press(Action::VrchatStop(b.actor.engine.id().to_string()));
    });
    a.restart(&srv);
    never(&mut a, &mut b, Duration::from_secs(4), "a revoked device given a session after a restart", |a, b| user_of(b).is_some() || !asks(a).is_empty());
    assert!(a.status().vrchat_trouble.is_some(), "the person is told");
    crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().remove(&a.actor.engine.id().to_string());
    until(&mut a, &mut b, "asked of the person once the disk works", |a, _| asks(a) == [b_id.clone()] && a.status().vrchat_trouble.is_none());
    assert!(user_of(&b).is_none());
}

/// S06/S07: a store that cannot be read gives and takes nothing and says so; Reset starts it again with every grant gone.
#[test]
fn an_unreadable_store_gives_nothing_until_it_is_reset() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    let a_key = a.actor.engine.id().to_string();
    always_then(&mut a, &mut b, &who, |a, _| {
        crate::controller::vrchat_devices::UNREADABLE.lock().unwrap().insert(a_key.clone());
        a.ctl.update(|s| s.settings.devices.sync = false);
        a.pump();
        switches_on(a);
    });
    never(&mut a, &mut b, Duration::from_secs(4), "given or asked with the store unreadable", |a, b| user_of(b).is_some() || !asks(a).is_empty());
    assert!(a.status().vrchat_trouble.is_some() && a.status().vrchat_blocked);
    // A sign-out on a device whose store cannot be read takes nothing afterwards either (fail closed).
    assert!(a.ctl.vrchat_asks_refused(key_of(&a).as_ref()));
    a.press(Action::VrchatReset);
    until(&mut a, &mut b, "asked of the person after the reset", |a, _| asks(a) == [b_id.clone()] && a.status().vrchat_trouble.is_none());
    assert!(user_of(&b).is_none());
}

/// S18: what a session's end says of the other devices is counted only when every other device's record is known.
#[test]
fn what_this_device_knows_of_the_others_is_said_only_when_known() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    // b's record not read yet: not known (not zero).
    a.ctl.devices_share().unwrap().others.lock().unwrap().clear();
    let around = a.ctl.vrchat_around(Some(VRCHAT));
    assert_eq!((around.others, around.others_signed_in), (None, None));
    signed_in(&b, &who);
    until(&mut a, &mut b, "a knows b is signed in", |a, _| a.ctl.vrchat_around(Some(VRCHAT)).others_signed_in == Some(1));
    assert_eq!(a.ctl.vrchat_around(Some(VRCHAT)).others, Some(1));
    assert_eq!(a.ctl.vrchat_around(Some("usr_another")).others_signed_in, Some(0), "another account's");
}

// ---- Round 4: the foundation's lease (S14), a revocation's intent, another copy of this computer -------------------------------

/// The reference server's clock moved on by `ms` (it does not move by itself in tests: lives end only when it is moved).
fn later(srv: &MemServer, ms: u64) {
    let now = srv.0.lock().unwrap().now;
    srv.set_now(now + ms);
}

/// Past a lease's life and the foundation's margin.
const LEASE_LAPSED_MS: u64 = 6_000 + orbiters_sync::lease::GRACE_MS + 1_000;

/// Less than the lease's life, and past the point a host renews it at.
const RENEWAL_DUE_MS: u64 = 3_000;

fn hosts(devs: &[&mut Dev]) -> usize {
    devs.iter().filter(|d| matches!(role_of(d), Some(Role::Host { .. }))).count()
}

fn lease_holder(d: &Dev) -> Option<orbiters_sync::DeviceId> {
    orbiters_sync::lease::observe(&d.actor.engine, crate::controller::vrchat_devices::LEASE_KIND, &format!("vrchat:{VRCHAT}"), crate::controller::unix_ms()).holder
}

/// The lease renewed twice, the server's clock moved each time to where a renewal is due; never more than one host.
fn renewed_with_one_host(srv: &MemServer, devs: &mut [&mut Dev], what: &str) {
    let ends = |d: &Dev| orbiters_sync::lease::observe(&d.actor.engine, crate::controller::vrchat_devices::LEASE_KIND, &format!("vrchat:{VRCHAT}"), crate::controller::unix_ms()).expires_at;
    for _ in 0..2 {
        let before = ends(devs[0]);
        later(srv, RENEWAL_DUE_MS);
        until_all(devs, "the lease renewed", |d| {
            assert!(hosts(d) <= 1, "two hosts among {what}");
            ends(d[0]) > before
        });
        for _ in 0..10 {
            for i in 0..devs.len() {
                devs[i].pump();
                assert!(hosts(devs) <= 1, "two hosts among {what}");
            }
        }
    }
}

/// S14: two contenders, then a third, for one VRChat account's events: once they have converged there is never more than one
/// host, through several renewals of the lease.
#[test]
fn the_event_lease_has_one_host_among_two_and_three_contenders() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let mut c = Dev::new(&srv);
    join(&mut a, &mut c, false);
    for d in [&a, &b, &c] {
        switches_on(d);
    }
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    until_all(&mut [&mut a, &mut b, &mut c], "two contenders: one host, one follower", |d| hosts(d) == 1 && d.iter().take(2).any(|x| matches!(role_of(x), Some(Role::Follow { .. }))));
    renewed_with_one_host(&srv, &mut [&mut a, &mut b, &mut c], "two contenders");
    signed_in(&c, &who);
    until_all(&mut [&mut a, &mut b, &mut c], "three contenders: one host, two followers", |d| hosts(d) == 1 && d.iter().filter(|x| matches!(role_of(x), Some(Role::Follow { .. }))).count() == 2);
    renewed_with_one_host(&srv, &mut [&mut a, &mut b, &mut c], "three contenders");
}

/// S14: a former host (its lease lapsed while it was away, another device holds it now) that signs out says goodbye: the
/// foundation writes nothing, and the current host keeps it.
#[test]
fn a_goodbye_from_a_former_host_never_evicts_the_current_one() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    until(&mut a, &mut b, "one host and one follower", hosting);
    let (mut former, mut other) = if matches!(role_of(&a), Some(Role::Host { .. })) { (a, b) } else { (b, a) };
    // The host is away (not a turn of its own) until its lease lapses and the other takes it.
    let other_id = other.actor.engine.id();
    later(&srv, LEASE_LAPSED_MS);
    let start = Instant::now();
    while !matches!(role_of(&other), Some(Role::Host { .. })) {
        assert!(start.elapsed() < Duration::from_secs(40), "the lapsed lease taken");
        other.pump();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(matches!(role_of(&former), Some(Role::Host { .. })), "the former host still believes it holds it");
    // It signs out: its turn says goodbye.
    former.ctl.test_vrchat_for_member(None, vrchat(who.clone()));
    former.pump();
    assert_eq!(lease_holder(&former), Some(other_id), "the goodbye evicted the current host");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        former.pump();
        other.pump();
        assert!(matches!(role_of(&other), Some(Role::Host { .. })) && lease_holder(&other) == Some(other_id), "the current host lost the lease");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// A revocation whose write failed, then the share ended (the app closed) before it could be kept: at the next start, with the
/// disk working again, its mark takes every Always back and the person is asked again.
#[test]
fn a_revocation_whose_write_failed_is_taken_back_at_the_next_start() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    let a_key = a.actor.engine.id().to_string();
    always_then(&mut a, &mut b, &who, |a, b| {
        crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().insert(a_key.clone());
        a.press(Action::VrchatStop(b.actor.engine.id().to_string()));
        // The app closes while the disk still refuses: the share ends without it kept.
        a.ctl.update(|s| s.settings.devices.sync = false);
        a.pump();
        assert!(a.ctl.devices_share().is_none());
        std::thread::sleep(Duration::from_millis(500));
        // The disk works again; the app starts again.
        crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().remove(&a_key);
        switches_on(a);
    });
    never(&mut a, &mut b, Duration::from_secs(4), "an Always revoked before the app closed came back", |_, b| user_of(b).is_some());
    until(&mut a, &mut b, "the person is asked again", |a, _| asks(a) == [b_id.clone()]);
}

/// A revocation the disk refused is kept in the background as soon as the disk works again, with no turn of the actor; nothing
/// is given meanwhile.
#[test]
fn a_revocation_not_kept_is_kept_in_the_background() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    always_then_signed_out_here(&mut a, &mut b, &who);
    let (a_key, b_id) = (a.actor.engine.id().to_string(), b.actor.engine.id().to_string());
    crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().insert(a_key.clone());
    let share = a.ctl.devices_share().unwrap();
    share.revoke(&share.scope_now(), &b_id);
    assert!(share.machine.lock().unwrap().kept().is_none(), "nothing given or taken while it is not kept");
    crate::controller::vrchat_devices::FAIL_KEPT.lock().unwrap().remove(&a_key);
    let start = Instant::now();
    loop {
        let kept = crate::controller::vrchat_devices::load(&share.key).unwrap();
        let kept = matches!(kept.entries.get(&crate::controller::vrchat_devices::grant_key(&b_id, VRCHAT)), Some(crate::controller::vrchat_devices::Entry::Revoked { .. }));
        // (The marks go right after it is kept, on that other thread: both are waited for.)
        let marks = crate::controller::vrchat_devices::marked(&share.key);
        if kept && marks == Ok(vec![]) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "without a turn: kept {kept}, its marks {marks:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A device that cannot mark a revocation's intent gives nothing (an Always included) and says so.
#[test]
fn a_device_that_cannot_mark_a_revocation_gives_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let a_key = a.actor.engine.id().to_string();
    let _ = &a_key;
    let dirs = crate::controller::vrchat_devices::mark_dirs(&a.ctl.devices_share().unwrap().key);
    always_then(&mut a, &mut b, &who, |a, _| {
        // Both places of the marks taken by plain files: no mark can be written (real files, this test process's folders).
        for dir in &dirs {
            std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
            let _ = std::fs::remove_dir_all(dir);
            std::fs::write(dir, b"in the way").unwrap();
        }
        a.ctl.update(|s| s.settings.devices.sync = false);
        a.pump();
        switches_on(a);
    });
    never(&mut a, &mut b, Duration::from_secs(4), "given with no way to mark a revocation", |_, b| user_of(b).is_some());
    assert!(a.status().vrchat_trouble.is_some());
    for dir in &dirs {
        std::fs::remove_file(dir).unwrap();
    }
}

/// Another copy of this computer writes (its key cloned): nothing is given or taken while that shows. (A cloned giver is
/// also stopped by its roster: its sync fails. The taker here is the cloned one: only its own refusal stands.)
#[test]
fn another_copy_of_this_computer_gives_and_takes_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    always_then(&mut a, &mut b, &who, |_, b| {
        b.actor.engine.st.cloned = true;
        b.pump();
    });
    never(&mut a, &mut b, Duration::from_secs(4), "a session given by a computer whose key another copy uses", |_, b| user_of(b).is_some());
}

// ---- Round 5 (VERIFY2-S.md): each blocker, end to end ----------------------------------------------------------------------------

/// Blocker 3: a session being taken while the taker's devices share is made again (same account, same VRChat client) is not
/// kept: it belongs to the share generation it started in.
#[test]
fn a_session_taken_while_the_taker_s_share_is_made_again_is_not_kept() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    let (slow, began) = (Arc::new(AtomicBool::new(false)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    signed_out_with(&b, VRCHAT, vrchat_slow_for(who.clone(), slow.clone(), began.clone(), Duration::from_secs(30)));
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    slow.store(true, Ordering::SeqCst);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b's look at the session under way", |_, _| began.load(Ordering::SeqCst) > 0);
    // The giver gives nothing more from now on (so only the session already under way could sign b in).
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    // b's share is made again while its look runs (its link goes and comes back); the taking under way holds the old one.
    let held = b.ctl.devices_share().unwrap();
    let before = held.share_generation();
    b.ctl.update(|s| s.settings.devices.sync = false);
    b.pump();
    switches_on(&b);
    until(&mut a, &mut b, "b's share made again", |_, b| b.ctl.devices_share().is_some_and(|s| s.share_generation() != before));
    slow.store(false, Ordering::SeqCst);
    never(&mut a, &mut b, Duration::from_millis(2500), "a session kept under a share made again", |_, b| user_of(b).is_some());
    drop(held);
}

/// Blocker 4: a give whose look and roster read are done, paused before its step while the actor asks Orbiters about the
/// capability again (the hourly ask), never hands off under the generation it started in, whatever the answer.
#[test]
fn a_give_paused_while_the_capability_is_asked_again_gives_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let paused = pause_next_give(&a);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "a give paused before its step", |_, _| paused.is_there());
    // The hourly ask comes now, and Orbiters answers yes, all in this turn.
    a.actor.capable_at = 0;
    a.pump();
    assert!(!a.ctl.devices_share().unwrap().needs_capability(), "Orbiters said yes again");
    assert!(!paused.hands_off_once_let_go(), "handed off under the generation before the capability was asked again");
    until(&mut a, &mut b, "given by a later give", |_, b| user_of(b).is_some());
}

/// Blocker 5: "Ask each time" (Always taken back), then "This time" on the next question: the other PC signs in.
#[test]
fn this_time_after_ask_each_time_signs_the_other_pc_in() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    always_then(&mut a, &mut b, &who, |a, b| {
        a.press(Action::VrchatStop(b.actor.engine.id().to_string()));
    });
    until(&mut a, &mut b, "asked again after Ask each time", |a, _| asks(a) == [b_id.clone()]);
    answer(&mut a, Consent::ThisTime);
    until(&mut a, &mut b, "b signed in on This time", |_, b| user_of(b).is_some());
    assert!(a.status().devices.iter().all(|d| !d.vrchat_always), "This time is not Always");
}

/// Blocker 2 (round 6): a sign-out pressed by member A, with member 77 signing in (and A's share ending) between its press
/// and its write: the refusal is written for nobody, A's store keeps what it had, and the sign-out says it was not done.
#[test]
fn a_sign_out_whose_member_changed_after_the_press_writes_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b signed in", |_, b| user_of(b).is_some() && b.ctl.view().vrchat_login.shared);
    let key = key_of(&b).expect("b's store");
    let before = crate::controller::vrchat_devices::load(&key).unwrap();
    b.ctl.vrchat_login.lock().unwrap().between = Some(Box::new(|ctl, at| {
        if at == "sign-out-admitted" {
            // Another member signs in, and the first one's devices share ends (as its actor's retirement does).
            ctl.sign_in_for_test("77");
            if let Some(share) = ctl.devices_share() {
                ctl.devices_drop_share(share.generation());
            }
        }
    }));
    b.ctl.vrchat_command(here_only(&b));
    // (What member A's sign-out says is published for A only: member 77's view does not show it.)
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        b.pump();
        std::thread::sleep(Duration::from_millis(30));
    }
    b.ctl.vrchat_login.lock().unwrap().between = None;
    assert_eq!(crate::controller::vrchat_devices::load(&key).unwrap(), before, "a store written for a member no longer signed in");
}

/// Blocker 6: a follower whose subscription is no longer renewed goes back to its own pipeline by itself (never left
/// without live updates).
#[test]
fn a_follower_not_renewed_goes_back_to_its_own_pipeline() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    until(&mut a, &mut b, "one host and one follower", hosting);
    let (host_id, follower_is_a) = if matches!(role_of(&a), Some(Role::Host { .. })) { (a.actor.engine.id(), false) } else { (b.actor.engine.id(), true) };
    crate::controller::vrchat_devices::REFUSE_FOLLOW.lock().unwrap().insert(host_id);
    until(&mut a, &mut b, "the follower reads VRChat itself again", |a, b| {
        let follower = if follower_is_a { a } else { b };
        matches!(role_of(follower), Some(Role::Alone)) && !follower.ctl.vrchat_following(VRCHAT)
    });
    crate::controller::vrchat_devices::REFUSE_FOLLOW.lock().unwrap().remove(&host_id);
}

fn running(d: &Dev, on: bool) {
    d.ctl.update(|s| s.vrchat.running = on);
}

/// Blocker 7: the game PC sleeps with "VRChat runs here" in its last record: once that record is stale (by the server's
/// clock) the other PC holds the events without giving them up again and again.
#[test]
fn a_sleeping_game_pc_does_not_make_the_other_flap() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    running(&b, true);
    until(&mut a, &mut b, "the game PC holds the events", |_, b| matches!(role_of(b), Some(Role::Host { .. })));
    // Past any earlier giving up of a's (its pause of a few seconds).
    *a.ctl.devices_share().unwrap().yielded.lock().unwrap() = None;
    // b sleeps (no turn, its record says VRChat runs); its lease and its record age by the server's clock.
    later(&srv, LEASE_LAPSED_MS + 21_000);
    let start = Instant::now();
    while !matches!(role_of(&a), Some(Role::Host { .. })) {
        assert!(start.elapsed() < Duration::from_secs(20), "a takes the events over");
        a.pump();
        std::thread::sleep(Duration::from_millis(30));
    }
    let start = Instant::now();
    // Nothing holds a back from giving them up at any of these turns.
    while start.elapsed() < Duration::from_millis(1500) {
        a.pump();
        assert!(matches!(role_of(&a), Some(Role::Host { .. })), "a gave the events up for a sleeping PC");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Blocker 7: a host gives the lease up to a fresh "VRChat runs here" device at most once in a while, even when that device
/// does not take it.
#[test]
fn a_host_gives_the_lease_up_at_most_once_in_a_while() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    until(&mut a, &mut b, "one host and one follower", hosting);
    let (mut host, mut other) = if matches!(role_of(&a), Some(Role::Host { .. })) { (a, b) } else { (b, a) };
    running(&other, true);
    // other publishes its fresh record (written, then sent), then does not take its chance (no turn of its own).
    for _ in 0..3 {
        other.pump();
        std::thread::sleep(Duration::from_millis(30));
    }
    let start = Instant::now();
    while !matches!(role_of(&host), Some(Role::Alone)) {
        assert!(start.elapsed() < Duration::from_secs(20), "the host gives it up for the game PC");
        host.pump();
        std::thread::sleep(Duration::from_millis(30));
    }
    let gave_up = Instant::now();
    // Its chance passes; the host takes it back and keeps it within YIELD_EVERY.
    let mut held_since = None;
    while gave_up.elapsed() < Duration::from_millis(2900) {
        host.pump();
        match role_of(&host) {
            Some(Role::Host { .. }) => {
                held_since.get_or_insert(Instant::now());
            }
            _ => assert!(held_since.is_none(), "given up again {:?} after the first time", gave_up.elapsed()),
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(held_since.is_some(), "taken back after the candidate's chance");
    let _ = &mut other;
}

// ---- Round 6 (VERIFY3-S.md): root causes A and B, events, marks ------------------------------------------------------------

thread_local! {
    /// Dropped as the thread it was put on ends: how a test knows that a give is over.
    static UNTIL_THIS_THREAD_ENDS: std::cell::RefCell<Option<mpsc::Sender<()>>> = const { std::cell::RefCell::new(None) };
}

/// A give paused before its step, until the test lets it go.
struct PausedGive {
    giver: orbiters_sync::DeviceId,
    /// The share generation it started in, once it is there.
    started: Arc<Mutex<Option<u64>>>,
    go: mpsc::Sender<()>,
    over: mpsc::Receiver<()>,
}

impl PausedGive {
    fn is_there(&self) -> bool {
        self.started.lock().unwrap().is_some()
    }

    /// Lets it go on; whether it handed the session off, known once its thread has ended.
    fn hands_off_once_let_go(self) -> bool {
        let started = self.started.lock().unwrap().expect("a give is paused");
        drop(self.go);
        assert_eq!(self.over.recv_timeout(Duration::from_secs(30)), Err(mpsc::RecvTimeoutError::Disconnected), "the give ends");
        crate::controller::vrchat_devices::BEFORE_STEP.lock().unwrap().remove(&self.giver);
        crate::controller::vrchat_devices::SENT.lock().unwrap().contains(&(self.giver, started))
    }
}

/// The next give of `giver` is paused before its step.
fn pause_next_give(giver: &Dev) -> PausedGive {
    let me = giver.actor.engine.id();
    let started: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    // Only what is handed off from now counts (the setup's own hand-over is forgotten).
    crate::controller::vrchat_devices::SENT.lock().unwrap().retain(|(d, _)| *d != me);
    let (go, held) = mpsc::channel::<()>();
    let (ending, over) = mpsc::channel::<()>();
    let (first, flag, share) = (Mutex::new(Some((held, ending))), started.clone(), Arc::downgrade(&giver.ctl.devices_share().unwrap()));
    crate::controller::vrchat_devices::BEFORE_STEP.lock().unwrap().insert(me, Arc::new(move || {
        let Some((held, ending)) = first.lock().unwrap().take() else { return };
        UNTIL_THIS_THREAD_ENDS.with(|t| *t.borrow_mut() = Some(ending));
        *flag.lock().unwrap() = share.upgrade().map(|s| s.share_generation());
        // Until the test drops its end (the limit is only against a hang).
        let _ = held.recv_timeout(Duration::from_secs(60));
    }));
    PausedGive { giver: me, started, go, over }
}

/// a gives b Always, b signs out here and asks again, and a's next give is paused before its step.
fn a_give_paused(a: &mut Dev, b: &mut Dev, who: &Arc<Mutex<Option<&'static str>>>) -> PausedGive {
    always_then(a, b, who, |_, _| {});
    let paused = pause_next_give(a);
    until(a, b, "a give paused before its step", |_, _| paused.is_there());
    paused
}

/// Blocker A: a device this PC removes gets nothing from the moment of the press, even while the roster lags (here: the
/// server cannot be reached, the removal not even made).
#[test]
fn a_device_being_removed_here_gets_nothing_even_while_the_roster_lags() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let paused = a_give_paused(&mut a, &mut b, &who);
    a.down.store(true, Ordering::SeqCst);
    a.press(Action::Remove(b.actor.engine.id().to_string()));
    assert!(!paused.hands_off_once_let_go(), "handed to a device this PC is removing");
    a.down.store(false, Ordering::SeqCst);
    never(&mut a, &mut b, Duration::from_secs(3), "a device being removed here got a session", |_, b| user_of(b).is_some());
}

/// Root cause B: the roster a hand-off goes by must still be fresh when the hand-off is made (a give that slept past it gives
/// nothing).
#[test]
fn a_give_whose_roster_read_grew_old_gives_nothing() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let paused = a_give_paused(&mut a, &mut b, &who);
    // Its read, made before the pause, is older than what counts as fresh by the time it goes on.
    *a.ctl.devices_share().unwrap().roster_fresh.lock().unwrap() = Duration::from_millis(50);
    std::thread::sleep(Duration::from_millis(100));
    assert!(!paused.hands_off_once_let_go(), "handed off on a roster read older than its freshness");
}

/// Blocker D: the supervisor's own capability ask (and Retry) ends the share's clearance while it runs; a give in progress
/// hands nothing off under it.
#[test]
fn the_supervisor_s_capability_ask_and_retry_end_the_clearance() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let paused = a_give_paused(&mut a, &mut b, &who);
    let api = orbiters_core::account::Api::new(orbiters_core::account::Server::current());
    // Its cached answer has run out: it asks Orbiters now.
    a.ctl.devices.lock().unwrap().offered = None;
    let _ = a.ctl.devices_offered(&a.actor.account, &api, "token");
    assert!(!paused.hands_off_once_let_go(), "handed off while the supervisor asked the capability again");
    until(&mut a, &mut b, "given once the actor's own ask said yes", |_, b| user_of(b).is_some());
    // Retry: the same.
    b.ctl.vrchat_command(here_only(&b));
    until(&mut a, &mut b, "b signed out", |_, b| user_of(b).is_none() && !b.ctl.view().vrchat_login.busy);
    let paused = pause_next_give(&a);
    signed_out(&b, VRCHAT, &who);
    b.ctl.vrchat_allow_asks(scope_of(&b).as_ref());
    until(&mut a, &mut b, "a give paused before its step", |_, _| paused.is_there());
    a.press(Action::Retry);
    assert!(!paused.hands_off_once_let_go(), "handed off after Retry");
}

/// Root cause A, giver: what a give was for changes while it waits for its step: another Orbiters member (then the same one
/// again) on the same Windows user, or VRChat sharing switched off and on again (the same member, VRChat sign-in and capability:
/// only the share's generation moved, which only the scope's check sees). Nothing leaves under the scope it started in.
#[test]
fn a_give_under_one_member_stops_when_another_signs_in() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let paused = a_give_paused(&mut a, &mut b, &who);
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    switches_on(&a);
    assert!(!paused.hands_off_once_let_go(), "handed off under a scope that changed (sharing off and on)");
    // Re-enabling the single switch starts a new link on the next actor turn.
    a.pump();
    // Another member, then the first again.
    let paused = pause_next_give(&a);
    until(&mut a, &mut b, "another give paused", |_, _| paused.is_there());
    a.ctl.sign_in_for_test(&(MEMBER + 1).to_string());
    a.ctl.sign_in_for_test(&MEMBER.to_string());
    assert!(!paused.hands_off_once_let_go(), "handed off under a member no longer signed in");
}

/// Root cause A, an answer: pressed under one member, applied after another signed in: nothing written.
#[test]
fn an_answer_pressed_under_one_member_is_not_applied_under_another() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    let key = a.ctl.devices_share().unwrap().key.clone();
    let mine = Arc::downgrade(&a.ctl);
    *crate::controller::vrchat_devices::ANSWER_HOOK.lock().unwrap() = Some(Arc::new(move |ctl: &Shared| {
        if mine.upgrade().is_some_and(|m| Arc::ptr_eq(&m, ctl)) {
            ctl.sign_in_for_test("77");
        }
    }));
    answer(&mut a, Consent::Always);
    *crate::controller::vrchat_devices::ANSWER_HOOK.lock().unwrap() = None;
    let entry = crate::controller::vrchat_devices::load(&key).unwrap().entries.get(&crate::controller::vrchat_devices::grant_key(&b_id, VRCHAT)).cloned();
    assert!(!matches!(entry, Some(crate::controller::vrchat_devices::Entry::Always { .. })), "an Always written under another member: {entry:?}");
}

/// Root cause A, a sign-out: pressed by member B while member A's share is still registered (A's actor not yet retired):
/// A's store is not touched, and B's sign-out is done.
#[test]
fn a_sign_out_by_another_member_never_touches_the_first_member_s_store() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b signed in", |_, b| user_of(b).is_some());
    let first = b.ctl.devices_share().unwrap().key.clone();
    let before = crate::controller::vrchat_devices::load(&first).unwrap();
    // Member 77 signs in on b (same Windows user), with a VRChat sign-in of its own; b's actor is not pumped.
    b.ctl.sign_in_for_test("77");
    b.ctl.test_vrchat_for_member(Some(VRCHAT), vrchat(who.clone()));
    b.ctl.vrchat_command(here_only(&b));
    let start = Instant::now();
    while b.ctl.view().vrchat_login.busy || user_of(&b).is_some() {
        assert!(start.elapsed() < Duration::from_secs(10), "member 77's sign-out done (error: {:?})", b.ctl.view().vrchat_login.error);
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(crate::controller::vrchat_devices::load(&first).unwrap(), before, "member A's store changed by member 77's sign-out");
}

/// Blocker E: a batch the launcher could not take (its pipeline replaced meanwhile) is not acknowledged; the host sends it
/// again, and it is taken by the new pipeline.
#[test]
fn a_batch_the_launcher_did_not_take_is_sent_again_and_taken() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    for d in [&a, &b] {
        d.ctl.update(|s| s.launcher.source = Source::SignedIn { user_id: VRCHAT.into(), name: "Pebble".into() });
    }
    until(&mut a, &mut b, "one host and one follower", hosting);
    let (host, follower) = if matches!(role_of(&a), Some(Role::Host { .. })) { (&a, &b) } else { (&b, &a) };
    let friend = "usr_00000000-0000-4000-8000-0000000000aa";
    follower.ctl.test_list(orbiters_core::launcher::LauncherState {
        source: Source::SignedIn { user_id: VRCHAT.into(), name: "Pebble".into() },
        friends: vec![orbiters_core::launcher_feed::friend(&json!({"id": friend, "displayName": "Nova", "location": "offline"}), false).unwrap()],
        ..Default::default()
    });
    follower.ctl.launcher_open_pipeline_for_tests();
    let presence = || follower.ctl.view().launcher.friend(friend).map(|f| f.presence);
    // Settled (its first batches taken: nothing owed, no list to read again)...
    std::thread::sleep(Duration::from_millis(2500));
    // ...then the pipeline ends (a wake, a restart of its source) and is not yet replaced when the batch comes.
    follower.ctl.devices_share().unwrap().stop_token_for_tests();
    let online = json!({"type": "friend-online", "content": json!({"userId": friend, "location": "private", "platform": "standalonewindows", "user": {"id": friend, "displayName": "Nova", "status": "active"}}).to_string()}).to_string();
    host.ctl.vrchat_forward(VRCHAT, &online);
    std::thread::sleep(Duration::from_millis(800));
    assert_ne!(presence(), Some(orbiters_core::launcher::Presence::InGame));
    // The new pipeline: the same batch, sent again, is taken.
    follower.ctl.launcher_open_pipeline_for_tests();
    let start = Instant::now();
    while presence() != Some(orbiters_core::launcher::Presence::InGame) {
        assert!(start.elapsed() < Duration::from_secs(10), "a batch the launcher did not take was lost");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Blocker E: a batch of another delivery than the one this device subscribed to (a retired stream) is not taken.
#[test]
fn a_batch_of_a_retired_delivery_is_not_taken() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    for d in [&a, &b] {
        d.ctl.update(|s| s.launcher.source = Source::SignedIn { user_id: VRCHAT.into(), name: "Pebble".into() });
    }
    until(&mut a, &mut b, "one host and one follower", hosting);
    let (host, follower) = if matches!(role_of(&a), Some(Role::Host { .. })) { (&a, &b) } else { (&b, &a) };
    let friend = "usr_00000000-0000-4000-8000-0000000000bb";
    follower.ctl.test_list(orbiters_core::launcher::LauncherState {
        source: Source::SignedIn { user_id: VRCHAT.into(), name: "Pebble".into() },
        friends: vec![orbiters_core::launcher_feed::friend(&json!({"id": friend, "displayName": "Nova", "location": "offline"}), false).unwrap()],
        ..Default::default()
    });
    follower.ctl.launcher_open_pipeline_for_tests();
    let host_share = host.ctl.devices_share().unwrap();
    let term = host_share.host_queue_for_tests().unwrap().term;
    let online = json!({"type": "friend-online", "content": json!({"userId": friend, "location": "private", "platform": "standalonewindows", "user": {"id": friend, "displayName": "Nova", "status": "active"}}).to_string()}).to_string();
    let stale = crate::controller::vrchat_devices::Events { v: 1, user: VRCHAT.into(), term, delivery: 12345, seq: 1, m: vec![online], up: None, resync: false, feed_down: false };
    let reply = host_share.call_for_tests(&follower.actor.engine.id(), orbiters_link::wire::HOST_EVENTS, &serde_json::to_vec(&stale).unwrap());
    assert!(matches!(reply, Some(orbiters_link::Reply::Ok(ref b)) if b.as_ref() == br#"{"ok":false}"#), "{reply:?}");
    assert_ne!(follower.ctl.view().launcher.friend(friend).map(|f| f.presence), Some(orbiters_core::launcher::Presence::InGame));
}

/// Blocker E: a host heard from no more (no batch, no heartbeat): its follower reads VRChat itself again on its own clock,
/// without a turn of its actor.
#[test]
fn a_silent_host_s_follower_falls_back_by_itself() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    until(&mut a, &mut b, "one host and one follower", hosting);
    let (host, follower) = if matches!(role_of(&a), Some(Role::Host { .. })) { (&a, &b) } else { (&b, &a) };
    crate::controller::vrchat_devices::HOST_MUTE.lock().unwrap().insert(host.actor.engine.id());
    let start = Instant::now();
    while !matches!(role_of(follower), Some(Role::Alone)) {
        assert!(start.elapsed() < Duration::from_secs(10), "a follower of a silent host still follows");
        std::thread::sleep(Duration::from_millis(100));
    }
    crate::controller::vrchat_devices::HOST_MUTE.lock().unwrap().remove(&host.actor.engine.id());
}

/// Blocker E: a host whose own VRChat feed is down says so and gives the lease up; its follower reads VRChat itself again.
#[test]
fn a_host_whose_feed_is_down_gives_the_events_up() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    until(&mut a, &mut b, "one host and one follower", hosting);
    let a_hosts = matches!(role_of(&a), Some(Role::Host { .. }));
    {
        let host = if a_hosts { &a } else { &b };
        host.ctl.vrchat_forward_up(VRCHAT, false, false);
    }
    let host_holds = |a: &Dev, b: &Dev| matches!(role_of(if a_hosts { a } else { b }), Some(Role::Host { .. }));
    let other_follows = |a: &Dev, b: &Dev| matches!(role_of(if a_hosts { b } else { a }), Some(Role::Follow { .. }));
    until(&mut a, &mut b, "a host whose feed is down gives the events up, and its follower stops following it", |a, b| !host_holds(a, b) && !other_follows(a, b));
    never(&mut a, &mut b, Duration::from_secs(1), "the events taken back with the feed still down", host_holds);
    assert!(!other_follows(&a, &b), "its follower still follows it");
}

/// Blocker B: the taker's share ends (its actor drops it, as on a lost link) while a taking under way still holds it, and no
/// new share is made meanwhile: the taking keeps nothing.
#[test]
fn a_session_taken_while_the_taker_s_share_ends_is_not_kept() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    let (slow, began) = (Arc::new(AtomicBool::new(false)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    signed_out_with(&b, VRCHAT, vrchat_slow_for(who.clone(), slow.clone(), began.clone(), Duration::from_secs(30)));
    let b_id = b.actor.engine.id().to_string();
    until(&mut a, &mut b, "a asks its person", |a, _| asks(a) == [b_id.clone()]);
    slow.store(true, Ordering::SeqCst);
    answer(&mut a, Consent::Always);
    until(&mut a, &mut b, "b's look at the session under way", |_, _| began.load(Ordering::SeqCst) > 0);
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    // b's share ends while its look runs; the taking holds the share; b's actor makes no new one (no turn).
    let held = b.ctl.devices_share().unwrap();
    b.ctl.devices_drop_share(held.generation());
    slow.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(1000));
    assert!(user_of(&b).is_none(), "a session kept under a share that ended");
    drop(held);
}

#[test]
fn automatic_devices_restore_the_same_account_without_a_question() {
    let srv = MemServer::default();
    let (mut a,mut b)=(Dev::new(&srv), Dev::new(&srv));
    a.ctl.devices.locked().manual=false;
    b.ctl.devices.locked().manual=false;
    let who=Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a,&who);
    signed_out(&b,VRCHAT,&who);
    until(&mut a,&mut b,"automatic handover",|a,b|!asks(a).is_empty() || user_of(b).is_some());
    assert!(asks(&a).is_empty());
    assert_eq!(user_of(&b).as_deref(),Some(VRCHAT));
}

#[test]
fn signing_out_with_sync_off_still_blocks_automatic_restore() {
    let srv = MemServer::default();
    let (mut a, mut b) = (Dev::new(&srv), Dev::new(&srv));
    a.ctl.devices.locked().manual = false;
    b.ctl.devices.locked().manual = false;
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let dir = crate::pages::test_root().join("devices-off-signout");
    std::fs::create_dir_all(&dir).unwrap();
    b.ctl.vrchat_login.lock().unwrap().cache_path = Some(dir.join("account.json"));
    signed_in(&a, &who);
    signed_out(&b, VRCHAT, &who);
    until(&mut a, &mut b, "automatic sign-in", |_, b| user_of(b).is_some());
    b.ctl.update(|s| s.settings.devices.sync = false);
    b.pump();
    b.ctl.vrchat_command(here_only(&b));
    until(&mut a, &mut b, "signed out", |_, b| user_of(b).is_none() && !b.ctl.view().vrchat_login.busy);
    b.ctl.update(|s| s.settings.devices.sync = true);
    // From its link's return on, b would ask within a second and be answered at once.
    until(&mut a, &mut b, "b's link back", |_, b| {
        assert!(user_of(b).is_none(), "signed back in after sign-out");
        b.ctl.devices_share().is_some() && b.status().devices.iter().any(|d| d.link == Some(crate::device_link_view::LinkLine::Lan))
    });
    never(&mut a, &mut b, Duration::from_secs(3), "signed back in after sign-out", |_, b| user_of(b).is_some());
}

// ---- VRChat through another of the member's computers (batch 1239) ----------------------------------------------------------

const NOVA: &str = "usr_00000000-0000-4000-8000-0000000000cc";

/// [`vrchat`], with one friend in the account's list, whose page can be read.
fn vrchat_with_a_friend(who: Arc<Mutex<Option<&'static str>>>) -> Arc<dyn Fn(&Sent) -> Routed + Send + Sync> {
    let account = vrchat(who);
    Arc::new(move |s: &Sent| {
        let nova = json!({ "id": NOVA, "displayName": "Nova", "location": "offline", "status": "active" });
        let path = s.url.split("/api/1").nth(1).unwrap_or_default();
        match path.split('?').next().unwrap_or_default() {
            "/auth/user/friends" => Routed::Answer(200, if path.contains("offline=true") { json!([nova]) } else { json!([]) }),
            "/favorite/groups" | "/favorites" | "/auth/user/notifications" | "/notifications" => Routed::Answer(200, json!([])),
            _ if s.method != "GET" => Routed::Answer(200, json!({})),
            p if p.ends_with(NOVA) => Routed::Answer(200, nova),
            _ => account(s),
        }
    })
}

type Sents = Arc<Mutex<Vec<Sent>>>;

/// a signed in with its list read, b with nobody signed in and its last account `last`: b may use VRChat through a.
fn borrowing(srv: &MemServer, last: &str) -> (Dev, Dev, Arc<Mutex<Option<&'static str>>>, Sents, Sents) {
    let (a, b) = linked(srv);
    b.ctl.devices.locked().through = true;
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let a_sent = a.ctl.test_vrchat_for_member(Some(VRCHAT), vrchat_with_a_friend(who.clone()));
    a.ctl.launcher_tick();
    assert!(a.ctl.view().launcher.friend(NOVA).is_some(), "a's own list: {:?} {:?}", a.ctl.view().launcher.behind, a_sent.lock().unwrap().iter().map(|s| s.url.clone()).collect::<Vec<_>>());
    let b_sent = signed_out(&b, last, &who);
    (a, b, who, a_sent, b_sent)
}

const LOUNGE: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
const CLUB: &str = "grp_00000000-0000-4000-8000-000000000007";

/// [`vrchat_with_a_friend`], with what else Home shows of the account: an invite, a request for one, two boops, world
/// favourites and a group, which change as VRChat's do.
fn vrchat_with_a_home(who: Arc<Mutex<Option<&'static str>>>) -> Arc<dyn Fn(&Sent) -> Routed + Send + Sync> {
    let rest = vrchat_with_a_friend(who);
    let (held, member) = (Mutex::new(Vec::<serde_json::Value>::new()), AtomicBool::new(true));
    Arc::new(move |s: &Sent| {
        let ok = |v: serde_json::Value| Routed::Answer(200, v);
        let path = s.url.split("/api/1").nth(1).unwrap_or_default();
        let (at, query) = path.split_once('?').unwrap_or((path, ""));
        let club = json!({ "id": CLUB, "groupId": CLUB, "name": "Club", "ownerId": NOVA, "memberCount": 3, "myMember": { "membershipStatus": if member.load(Ordering::SeqCst) { "member" } else { "inactive" } } });
        match (s.method.as_str(), at) {
            ("GET", "/auth/user/notifications") => ok(json!([
                { "id": "not_join", "type": "invite", "senderUserId": NOVA, "senderUsername": "Nova", "created_at": "2026-12-26T09:00:00Z", "details": { "worldId": format!("{LOUNGE}:777~region(eu)"), "worldName": "Lounge" } },
                { "id": "not_ask", "type": "requestInvite", "senderUserId": NOVA, "senderUsername": "Nova", "created_at": "2026-12-26T09:01:00Z", "details": {} },
            ])),
            ("GET", "/notifications") => ok(json!(["not_boop_1", "not_boop_2"].map(|id| json!({ "id": id, "type": "boop", "senderUserId": NOVA, "createdAt": "2026-12-26T09:02:00Z", "data": { "boopingUserDisplayName": "Nova" } })))),
            ("GET", "/favorite/groups") if query.contains("type=world") => ok(json!([{ "name": "worlds1", "displayName": "Chill", "type": "world" }])),
            ("GET", "/favorites") if query.contains("type=world") => ok(json!(*held.lock().unwrap())),
            ("POST", "/favorites") => {
                let body: serde_json::Value = serde_json::from_str(s.body.as_deref().unwrap()).unwrap();
                let one = json!({ "id": "fvrt_1", "type": "world", "favoriteId": body["favoriteId"], "tags": body["tags"] });
                held.lock().unwrap().push(one.clone());
                ok(one)
            }
            ("DELETE", "/favorites/fvrt_1") => {
                held.lock().unwrap().clear();
                ok(json!({}))
            }
            ("GET", p) if p == format!("/users/{VRCHAT}/groups") => ok(if member.load(Ordering::SeqCst) { json!([club]) } else { json!([]) }),
            ("GET", p) if p == format!("/users/{VRCHAT}") => ok(json!({ "id": VRCHAT, "displayName": "Pebble", "status": "active", "state": "online" })),
            ("GET", p) if p == format!("/groups/{CLUB}") => ok(club),
            ("POST", p) if p == format!("/groups/{CLUB}/leave") => {
                member.store(false, Ordering::SeqCst);
                ok(json!({}))
            }
            _ => rest(s),
        }
    })
}

/// [`borrowing`] with [`vrchat_with_a_home`], b's Home on show and doing what is pressed there.
fn at_home(srv: &MemServer) -> (Dev, Dev, Sents, Sents) {
    let (mut a, mut b) = linked(srv);
    b.ctl.devices.locked().through = true;
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    let a_sent = a.ctl.test_vrchat_for_member(Some(VRCHAT), vrchat_with_a_home(who.clone()));
    a.ctl.launcher_tick();
    let b_sent = signed_out(&b, VRCHAT, &who);
    b.ctl.launcher_machine(Arc::new(Pc::default()));
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    until(&mut a, &mut b, "b's Home offers what a does", |_, b| {
        b.ctl.launcher_tick();
        b.ctl.view().launcher.possible.boop
    });
    (a, b, a_sent, b_sent)
}

/// A computer VRChat is installed on, whether it runs there (as process 10), and what it was started with.
#[derive(Default)]
struct Pc {
    runs: AtomicBool,
    started: Mutex<Vec<Vec<String>>>,
}
impl crate::controller::launcher::Machine for Pc {
    fn running(&self) -> Vec<(u32, bool)> {
        self.runs.load(Ordering::SeqCst).then_some((10, true)).into_iter().collect()
    }
    fn running_profiles(&self) -> Vec<(u32, bool, Option<u32>)> {
        self.running().into_iter().map(|(pid, desktop)| (pid, desktop, Some(0))).collect()
    }
    fn installed(&self) -> bool {
        true
    }
    fn start(&self, args: &[String]) -> Result<(), String> {
        self.started.lock().unwrap().push(args.to_vec());
        Ok(())
    }
}

fn through(d: &Dev) -> Option<bool> {
    d.ctl.view().vrchat_login.through.as_ref().map(|t| t.live)
}

fn nova_of(d: &Dev) -> Option<orbiters_core::launcher::Presence> {
    d.ctl.view().launcher.friend(NOVA).map(|f| f.presence)
}

fn nova_is(online: bool) -> String {
    let (kind, content) = match online {
        true => ("friend-online", json!({"userId": NOVA, "location": "private", "platform": "standalonewindows", "user": {"id": NOVA, "displayName": "Nova", "status": "active"}})),
        false => ("friend-offline", json!({"userId": NOVA})),
    };
    json!({"type": kind, "content": content.to_string()}).to_string()
}

#[test]
fn a_computer_with_no_sign_in_reads_and_follows_through_the_one_that_has_it() {
    let srv = MemServer::default();
    let (mut a, mut b, _, a_sent, b_sent) = borrowing(&srv, VRCHAT);
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    let login = b.ctl.view().vrchat_login.clone();
    assert_eq!(login.user.as_ref().map(|u| u.id.as_str()), Some(VRCHAT), "every page has its account");
    assert!(login.own_user().is_none() && !login.shared && login.session == 0, "and nobody is signed in here");
    assert!(b.ctl.vrchat_signed_in_now().is_none());
    // The list, as a has it: not one request to VRChat for it, from either.
    let before = a_sent.lock().unwrap().len();
    b.ctl.launcher_tick();
    assert!(nova_of(&b).is_some(), "b shows the account's friends");
    assert_eq!(a_sent.lock().unwrap().len(), before, "{:?}", a_sent.lock().unwrap()[before..].iter().map(|s| s.url.clone()).collect::<Vec<_>>());
    // Its events, once b's list is there.
    until(&mut a, &mut b, "a holds the events and b follows them", |a, b| matches!((role_of(a), role_of(b)), (Some(Role::Host { .. }), Some(Role::Follow { .. }))));
    b.ctl.launcher_tick();
    a.ctl.vrchat_forward(VRCHAT, &nova_is(true));
    until(&mut a, &mut b, "the friend online on b too", |_, b| nova_of(b) == Some(orbiters_core::launcher::Presence::InGame));
    // a says so on b's own line, with the way to end it beside it.
    until(&mut a, &mut b, "a shows who uses VRChat through it", |a, _| a.status().devices.iter().any(|d| d.vrchat_through));
    assert!(b.status().devices.iter().all(|d| !d.vrchat_through));
    // A person's page opened on both: read once.
    let read = |d: &Dev| d.ctl.vrchat_session().unwrap().client.detached("test", |_| Ok(()), |c| c.user(NOVA)).map(|u| u.display_name);
    assert_eq!(read(&b).as_deref(), Ok("Nova"));
    assert_eq!(read(&b).as_deref(), Ok("Nova"));
    let pages = a_sent.lock().unwrap().iter().filter(|s| s.url.ends_with(NOVA)).count();
    assert_eq!(pages, 1);
    // Nothing of a flow or a background pass changes anything through it.
    let boop = b.ctl.vrchat_session().unwrap().client.detached("test", |_| Ok(()), |c| c.boop(NOVA, None));
    assert_eq!(boop.err(), Some(orbiters_core::vrchat_api::Error::NotThrough));
    assert!(a_sent.lock().unwrap().iter().all(|s| s.method == "GET"));
    assert!(b_sent.lock().unwrap().is_empty(), "b itself never asks VRChat");
}

#[test]
fn a_press_is_done_once_by_the_other_computer_which_says_so_and_a_flow_never_is() {
    use orbiters_core::launcher::{Action as Home, Notice};
    use orbiters_core::vrchat_api::through::carry::pressed;
    let srv = MemServer::default();
    let (mut a, mut b, _, a_sent, b_sent) = borrowing(&srv, VRCHAT);
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    b.ctl.launcher_tick();
    assert!(nova_of(&b).is_some());
    let done = |a_sent: &Sents| a_sent.lock().unwrap().iter().filter(|s| s.method != "GET").cloned().collect::<Vec<_>>();
    let boop = || Home::As { account: VRCHAT.into(), action: Box::new(Home::Boop { to: NOVA.into(), emoji: None }) };
    // What a flow or a rule does by the launcher's own way.
    assert!(matches!(b.ctl.launcher_do(boop()), Some(Notice::Failed { .. })));
    assert!(done(&a_sent).is_empty());
    // The same, pressed.
    b.ctl.launcher_action(boop(), true);
    until(&mut a, &mut b, "the boop sent by a", |_, _| !done(&a_sent).is_empty());
    // (Written down before it is sent, as one that is not sure yet.)
    until(&mut a, &mut b, "a says what it did for b", |a, _| a.status().vrchat_deeds.first().is_some_and(|d| d.sure));
    assert_eq!(a.status().vrchat_deeds.len(), 1);
    let deed = a.status().vrchat_deeds[0].clone();
    assert_eq!((deed.kind, deed.person.as_str(), deed.sure), (crate::devices::DeedKind::Boop, "Nova", true));
    assert!(b.status().vrchat_deeds.is_empty());
    never(&mut a, &mut b, Duration::from_secs(1), "sent twice", |_, _| done(&a_sent).len() != 1);
    // With a picture: over the link's own way for files, whole, and no copy of it left on either.
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend((0..300_000u32).map(|i| (i % 253) as u8));
    let client = b.ctl.vrchat_session().unwrap().client;
    let hash = orbiters_link::hash_of(&png);
    pressed(|| client.detached("test", |_| Ok(()), |c| c.request_invite_with_photo(NOVA, None, png.clone()))).unwrap();
    let sent = done(&a_sent);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].upload.as_ref().map(|(_, bytes)| bytes == &png), Some(true));
    let lent = |d: &Dev| d.ctl.devices_share().unwrap().lent.locked().clone().unwrap();
    assert!(orbiters_link::BlobSource::path_of(&*lent(&b), &hash).is_none(), "lent no longer");
    assert!(lent(&a).none_fetched(), "nor kept there");
    // Removed on a: from that press on nothing is done for it. What was done stays to be read until the person leaves.
    let b_id = b.actor.engine.id().to_string();
    a.press(Action::Remove(b_id));
    a.pump();
    assert!(pressed(|| client.detached("test", |_| Ok(()), |c| c.request_invite(NOVA))).is_err());
    assert_eq!(done(&a_sent).len(), 2);
    assert!(b_sent.lock().unwrap().is_empty(), "b itself never asks VRChat");
    assert_eq!(a.status().vrchat_deeds.len(), 2);
    a.press(Action::Leave);
    a.pump();
    assert!(a.status().vrchat_deeds.is_empty(), "{:?}", a.status().state);
}

/// Home's own buttons, one of each kind, pressed on b as its window shows them: each is done once, by a or on this computer,
/// and none once a does nothing for b any more.
#[test]
fn every_press_of_home_is_done_once_through_the_other_computer() {
    use crate::backend::Backend as _;
    use orbiters_core::launcher::{Action as Home, LaunchMode, LeaveStep, Notice, PersonGroups};
    use orbiters_core::vrchat_api::through::carry::pressed;
    let srv = MemServer::default();
    let (mut a, mut b, a_sent, b_sent) = at_home(&srv);
    let pc = Arc::new(Pc::default());
    let game = || Arc::new(crate::controller::travel::tests::Fake { running: vec![10], server: Some(10), ..Default::default() });
    let runs = game();
    pc.runs.store(true, Ordering::SeqCst);
    b.ctl.launcher_machine(pc.clone());
    *b.ctl.travel.locked() = Some(runs.clone());
    b.ctl.update(|s| {
        s.launcher.possible.play = true;
        s.vrchat.running = true;
        s.vrchat.world.in_world = true;
        s.vrchat.world.world_id = Some(LOUNGE.into());
        s.vrchat.world.instance = Some("776~region(eu)".into());
    });
    let ctl = b.ctl.clone();
    let window = crate::backend::Local::new(ctl.clone());
    let press = |action: Home| assert!(crate::pages::launcher::State::press_for_tests(&ctl.view(), action.clone(), |bound| window.launcher(bound)), "{action:?} went nowhere");
    let place = |instance: &str| orbiters_core::launcher_feed::place(&format!("{LOUNGE}:{instance}"), "").unwrap();
    // What VRChat was told by a, from the `from`th on (its own sign-out apart).
    let told = |from: usize| -> Vec<String> {
        let sent = a_sent.lock().unwrap();
        sent.iter().filter(|s| s.method != "GET" && !s.url.ends_with("/logout")).skip(from).map(|s| format!("{} {}", s.method, s.url.split("/api/1").nth(1).unwrap_or_default())).collect()
    };
    let mut seen = 0;
    let mut once = |a: &mut Dev, b: &mut Dev, what: &str, expected: &[String]| {
        until(a, b, what, |_, b| {
            let said = b.ctl.view().launcher.notice.clone();
            assert!(!matches!(said, Some(Notice::Error(_) | Notice::Failed { .. })), "{what}: {said:?}");
            told(seen).len() >= expected.len()
        });
        never(a, b, Duration::from_millis(400), what, |_, _| told(seen).len() > expected.len());
        let done = told(seen);
        assert!(done.iter().zip(expected).all(|(done, expected)| done.starts_with(expected)), "{what}: {done:?}");
        seen += done.len();
    };

    // To a person.
    press(Home::RequestInvite { to: NOVA.into() });
    once(&mut a, &mut b, "a request for an invite", &[format!("POST /requestInvite/{NOVA}")]);
    press(Home::Boop { to: NOVA.into(), emoji: None });
    once(&mut a, &mut b, "a boop", &[format!("POST /users/{NOVA}/boop")]);
    press(Home::Invite { to: NOVA.into(), message: None });
    once(&mut a, &mut b, "an invite", &[format!("POST /invite/{NOVA}")]);

    // Put away: a request at VRChat too, a boop only here.
    press(Home::Dismiss { id: "not_ask".into() });
    once(&mut a, &mut b, "a request put away", &["PUT /auth/user/notifications/not_ask/hide".into()]);
    press(Home::Dismiss { id: "not_boop_1".into() });
    until(&mut a, &mut b, "a boop put away", |_, b| b.ctl.view().launcher.boops.iter().map(|b| b.id.as_str()).eq(["not_boop_2"]));
    press(Home::DismissBoops { ids: vec!["not_boop_2".into()] });
    until(&mut a, &mut b, "the other boops put away", |_, b| b.ctl.view().launcher.boops.is_empty());
    assert!(b.ctl.view().launcher.invites.iter().map(|i| i.id.as_str()).eq(["not_join"]));
    once(&mut a, &mut b, "nothing at VRChat for a boop", &[]);

    // Join, into the VRChat that runs here: a public place by its link, another as the account's invite to itself.
    press(Home::JoinRunning { mode: LaunchMode::Desktop, destination: place("777~region(eu)") });
    until(&mut a, &mut b, "the link in the game", |_, _| !runs.written.lock().unwrap().is_empty());
    once(&mut a, &mut b, "nothing at VRChat for a link", &[]);
    press(Home::JoinRunning { mode: LaunchMode::Desktop, destination: place(&format!("778~hidden({NOVA})~region(eu)")) });
    once(&mut a, &mut b, "an invite to oneself", &[format!("POST /invite/myself/to/{LOUNGE}:778")]);
    assert_eq!(*runs.written.lock().unwrap(), [orbiters_core::vrchat_launch::link(LOUNGE, "777~region(eu)")]);

    // Join, VRChat not running: it is started there.
    pc.runs.store(false, Ordering::SeqCst);
    *b.ctl.travel.locked() = Some(Arc::new(crate::controller::travel::tests::Fake::default()));
    b.ctl.update(|s| s.vrchat.running = false);
    let started = |n: usize| pc.started.lock().unwrap().get(n).map(|args| args.join(" "));
    b.ctl.launcher_starts_are_over_for_tests();
    press(Home::AcceptInvite { invite: "not_join".into(), mode: LaunchMode::Desktop });
    until(&mut a, &mut b, "VRChat started in the invite's instance", |_, _| started(0).is_some());
    until(&mut a, &mut b, "the invite's card gone", |_, b| b.ctl.view().launcher.invites.is_empty());
    b.ctl.launcher_starts_are_over_for_tests();
    press(Home::PlayAt { mode: LaunchMode::Desktop, profile: 1, destination: place("779~region(eu)") });
    until(&mut a, &mut b, "VRChat started on a profile", |_, _| started(1).is_some());
    assert!(started(0).unwrap().contains(&format!("{LOUNGE}:777")) && started(1).unwrap().contains(&format!("{LOUNGE}:779")) && started(1).unwrap().contains("--profile=1"), "{:?}", pc.started.lock().unwrap());
    once(&mut a, &mut b, "nothing at VRChat for a start", &[]);

    // A world's star, on and off.
    let star = |b: &Dev, on: bool| {
        let f = &b.ctl.view().world_favorites;
        f.busy.is_none() && f.read && f.worlds.iter().any(|w| w.world == LOUNGE) == on
    };
    window.world_favorite(VRCHAT, LOUNGE, None, true);
    once(&mut a, &mut b, "a world among the favourites", &["POST /favorites".into()]);
    until(&mut a, &mut b, "its star", |_, b| star(b, true));
    window.world_favorite(VRCHAT, LOUNGE, None, false);
    once(&mut a, &mut b, "a world no favourite any more", &["DELETE /favorites/fvrt_1".into()]);
    until(&mut a, &mut b, "no star", |_, b| star(b, false));

    // A group left, from the account's own window.
    press(Home::OpenProfile { id: VRCHAT.into() });
    until(&mut a, &mut b, "the account's window", |_, b| b.ctl.view().launcher.profile.as_ref().is_some_and(|p| p.friend.id == VRCHAT));
    press(Home::ProfileMore { id: VRCHAT.into() });
    until(&mut a, &mut b, "its groups", |_, b| matches!(b.ctl.view().launcher.profile.as_ref().map(|p| p.groups.clone()), Some(PersonGroups::Shown(groups)) if groups.len() == 1));
    a.ctl.groups_forget_waits_for_tests();
    press(Home::LeaveGroup { group: CLUB.into() });
    once(&mut a, &mut b, "a group left", &[format!("POST /groups/{CLUB}/leave")]);
    until(&mut a, &mut b, "said to be left", |_, b| b.ctl.view().launcher.leaving.iter().any(|l| l.group == CLUB && l.step == LeaveStep::Left));
    assert!(b_sent.lock().unwrap().is_empty(), "b itself never asks VRChat: {:?}", b_sent.lock().unwrap().iter().map(|s| s.url.clone()).collect::<Vec<_>>());

    // The use over, and a window that still shows the list: nothing of it is done, here or there.
    let shown = b.ctl.view();
    a.ctl.vrchat_command(crate::controller::vrchat_login::Command::SignOut);
    until(&mut a, &mut b, "nothing goes through a", |_, b| through(b).is_none() && user_of(b).is_none());
    let late = game();
    pc.runs.store(true, Ordering::SeqCst);
    *b.ctl.travel.locked() = Some(late.clone());
    b.ctl.launcher_starts_are_over_for_tests();
    b.ctl.update(|s| s.launcher.possible.play = true);
    let there = place("777~region(eu)");
    for action in [
        Home::JoinRunning { mode: LaunchMode::Desktop, destination: there.clone() },
        Home::Play { mode: LaunchMode::Desktop, destination: Some(there.clone()) },
        Home::PlayAt { mode: LaunchMode::Desktop, profile: 2, destination: there },
        Home::Boop { to: NOVA.into(), emoji: None },
        Home::RequestInvite { to: NOVA.into() },
        Home::Invite { to: NOVA.into(), message: None },
        Home::LeaveGroup { group: CLUB.into() },
    ] {
        let mut said = None;
        crate::pages::launcher::State::press_for_tests(&shown, action.clone(), |bound| {
            said = pressed(|| ctl.launcher_do(bound));
            true
        });
        assert!(matches!(said, Some(Notice::Error(_) | Notice::Failed { .. })), "{action:?}: {said:?}");
    }
    once(&mut a, &mut b, "nothing once it is over", &[]);
    assert!(late.written.lock().unwrap().is_empty() && pc.started.lock().unwrap().len() == 2);
}

/// What the devices did is for the member signed in: it is not in the log of notices, which whoever signs in to Orbiters next
/// on this computer reads, and the system's own notification, which stays in its list, names nothing.
#[test]
fn what_the_devices_did_is_in_no_log_of_this_computer() {
    use orbiters_core::vrchat_api::through::carry::pressed;
    let srv = MemServer::default();
    let (mut a, mut b, a_sent, _) = at_home(&srv);
    let dir = crate::pages::test_root().join("devices-notice-log");
    let _ = std::fs::remove_dir_all(&dir);
    *a.ctl.notice_logs_for_tests.locked() = Some(dir.clone());
    let log = || orbiters_core::notice_log::newest(&dir, 50).into_iter().map(|e| e.text).collect::<Vec<_>>();
    let toasts = |d: &Dev| d.ctl.notices.locked().iter().filter(|n| matches!(n, crate::controller::Notice::Toast { message, .. } if message.contains("in a VRChat group"))).count();
    a.ctl.groups_forget_waits_for_tests();
    let client = b.ctl.vrchat_session().unwrap().client;
    pressed(|| client.detached("test", |_| Ok(()), |c| Ok(c.leave_group(CLUB)))).unwrap().unwrap();
    assert_eq!(a_sent.lock().unwrap().iter().filter(|s| s.method == "POST").count(), 1);
    until(&mut a, &mut b, "a's window says it", |a, _| toasts(a) == 1);
    assert!(log().is_empty(), "{:?}", log());
    // The log itself is kept: an ordinary notice is there.
    a.ctl.notify(NoticeKind::Info, "of this computer");
    assert_eq!(log(), ["of this computer"]);
    let mut system = Vec::new();
    let start = Instant::now();
    while system.is_empty() && start.elapsed() < Duration::from_secs(20) {
        system = crate::system_notice::take_shown_of("VRChat through this computer");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!system.is_empty() && system.iter().all(|(_, text)| text == "Another of your devices did something in a VRChat group. See what in N4N0, Settings, My devices."), "{system:?}");
    a.ctl.sign_in_for_test("another");
    assert_eq!((toasts(&a), log()), (0, vec!["of this computer".to_string()]));
}

/// The next person at this computer sees nothing of it, however long what is the first one's takes to end.
#[test]
fn what_was_done_for_a_device_is_not_shown_to_the_next_member() {
    use orbiters_core::vrchat_api::through::carry::pressed;
    let srv = MemServer::default();
    let (mut a, mut b, _, _, _) = borrowing(&srv, VRCHAT);
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    let client = b.ctl.vrchat_session().unwrap().client;
    pressed(|| client.detached("test", |_| Ok(()), |c| c.boop(NOVA, None))).unwrap();
    until(&mut a, &mut b, "a shows it", |a, _| a.ctl.view().devices.vrchat_deeds.len() == 1);
    let epoch = a.ctl.identity_epoch();
    let toasts = |d: &Dev| d.ctl.notices.locked().iter().filter(|n| matches!(n, crate::controller::Notice::Toast { message, .. } if message.starts_with("of a's devices"))).count();
    assert!(a.ctl.devices_says(epoch, NoticeKind::Info, "of a's devices".into()));
    assert_eq!(toasts(&a), 1);
    // Another member signs in with the words on their way: past the caller's own look, before they are put up. That change goes
    // on meanwhile (the member is the other one at once), and what is said is not theirs to see.
    let (changed, change) = std::sync::mpsc::channel();
    let ctl = a.ctl.clone();
    *a.ctl.devices_between.locked() = Some(Box::new(move || {
        let theirs = ctl.clone();
        std::thread::spawn(move || {
            theirs.sign_in_for_test("another");
            let _ = changed.send(());
        });
        let start = Instant::now();
        while ctl.identity_epoch() == epoch {
            assert!(start.elapsed() < Duration::from_secs(20), "the account change waits for a notice");
            std::thread::sleep(Duration::from_millis(5));
        }
    }));
    assert!(!a.ctl.devices_says(epoch, NoticeKind::Info, "of a's devices, in between".into()));
    change.recv_timeout(Duration::from_secs(20)).expect("the account change goes on");
    assert_eq!((a.ctl.view().devices == Default::default(), toasts(&a)), (true, 0));
    a.actor.show();
    assert!(!a.ctl.devices_says(epoch, NoticeKind::Info, "of a's devices, late".into()));
    assert_eq!((a.ctl.view().devices == Default::default(), toasts(&a)), (true, 0));
}

/// The sign-in itself comes over, for the same account: what the other computer did not do is offered at the next look, and what
/// that one says of itself late, or had read before, takes nothing of it away.
#[test]
fn a_sign_in_here_offers_what_the_other_computer_did_not() {
    let srv = MemServer::default();
    let (mut a, mut b, who, _, _) = borrowing(&srv, VRCHAT);
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    b.ctl.launcher_tick();
    b.ctl.launcher_tick();
    let before = b.ctl.vrchat_session().unwrap();
    // While that one is the way, its word counts.
    assert!(b.ctl.vrchat_through_does(&before.client, Acts::Reads));
    let theirs = (*b.ctl.view().launcher).clone();
    assert!(theirs.elsewhere && !theirs.possible.boop);
    // This computer's own list, read with a's late word arriving in the middle.
    let (rest, late, words) = (vrchat_with_a_friend(who), Arc::new(Mutex::new(Vec::new())), Arc::downgrade(&b.ctl));
    let (told, old) = (late.clone(), before.client.clone());
    b.ctl.test_vrchat_for_member(Some(VRCHAT), Arc::new(move |s: &Sent| {
        if let Some(ctl) = words.upgrade().filter(|_| s.url.contains("/auth/user/friends")) {
            told.lock().unwrap().push(ctl.vrchat_through_does(&old, Acts::Reads));
        }
        rest(s)
    }));
    b.ctl.launcher_tick();
    let offers = || {
        let shown = b.ctl.view().launcher.clone();
        shown.possible.boop && !shown.elsewhere && !shown.checking
    };
    assert!(offers());
    assert!(!late.lock().unwrap().is_empty() && late.lock().unwrap().iter().all(|taken| !taken), "{late:?}");
    // The same after it, and a list read through a before.
    assert!(!b.ctl.vrchat_through_does(&before.client, Acts::Reads) && offers());
    assert!(!b.ctl.launcher_commit_read_of(&before.by, Some((&before.client, true)), theirs) && offers());
}

/// Whoever misuses this computer cannot take the list of it away by removing it.
#[test]
fn what_was_done_for_a_device_outlives_this_one_s_removal() {
    use orbiters_core::vrchat_api::through::carry::pressed;
    let srv = MemServer::default();
    let (mut a, mut b, _, _, _) = borrowing(&srv, VRCHAT);
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    let client = b.ctl.vrchat_session().unwrap().client;
    pressed(|| client.detached("test", |_| Ok(()), |c| c.boop(NOVA, None))).unwrap();
    b.press(Action::Remove(a.actor.engine.id().to_string()));
    until(&mut a, &mut b, "a removed", |a, _| a.status().state == crate::devices::State::Removed);
    assert_eq!(a.status().vrchat_deeds.len(), 1);
    a.press(Action::Forget);
    a.pump();
    assert!(a.status().state != crate::devices::State::Removed);
    assert_eq!(a.status().vrchat_deeds.len(), 1, "started again on this device");
}

/// Everything the groups' pages change is done through the other computer, once each; a picture is never uploaded through it.
#[test]
fn a_group_is_changed_through_the_other_computer_and_no_picture_uploaded() {
    use crate::controller::groups::{world, Kind, Outcome, Reply, Request, LOCAL_LINK};
    const OWNER: &str = "usr_test";
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    b.ctl.devices.locked().through = true;
    let who = Arc::new(Mutex::new(Some(OWNER)));
    let shown: world::Shown = Default::default();
    let (account, group) = (vrchat_with_a_friend(who.clone()), world::route(shown.clone()));
    let a_sent = a.ctl.test_vrchat_for_member(Some(OWNER), Arc::new(move |s: &Sent| if ["/groups/", "/file"].iter().any(|p| s.url.contains(p)) { group(s) } else { account(s) }));
    a.ctl.launcher_tick();
    let b_sent = signed_out(&b, OWNER, &who);
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    let scope = crate::controller::vrchat_data::Scope::of(&b.ctl.view());
    let ask = |r: Request| {
        // (VRChat's pace, a second between two of a kind, is not what is looked at. Nor is the age of a's list of devices: nobody
        // turns the devices' actors meanwhile, which read it again in the app, see [`read_everything`].)
        a.ctl.groups_forget_waits_for_tests();
        a.ctl.devices_share().unwrap().read_ago_for_tests(Duration::ZERO);
        b.ctl.groups(LOCAL_LINK, scope.clone(), r)
    };
    for kind in Kind::ALL {
        let before = shown.lock().unwrap().done.len();
        let upload = matches!(kind, Kind::UploadGallery | Kind::UploadIcon);
        let sealed = match ask(Request::Prepare { write: world::write_of(kind, &ask) }) {
            Reply::Prepared(sealed) => sealed,
            // (Whether the account may upload is not even told.)
            Reply::Failed(_) if upload => continue,
            other => panic!("{kind:?}: {other:?}"),
        };
        let said = ask(Request::Commit { op: sealed.op.clone(), digest: sealed.digest() });
        let done = shown.lock().unwrap().done[before..].to_vec();
        assert_eq!(done.len(), usize::from(!upload), "{kind:?}: {said:?} {done:?}");
        assert!(upload || matches!(said, Reply::Outcome { outcome: Outcome::Done(_), .. }), "{kind:?}: {said:?}");
    }
    assert!(a_sent.lock().unwrap().iter().all(|s| s.upload.is_none()));
    assert!(b_sent.lock().unwrap().is_empty(), "b itself never asks VRChat");
}

#[test]
fn nothing_read_through_another_computer_is_kept_unsealed() {
    let srv = MemServer::default();
    let (mut a, mut b, ..) = borrowing(&srv, VRCHAT);
    let dir = crate::pages::test_root().join("through-kept-unsealed");
    let _ = std::fs::remove_dir_all(&dir);
    b.ctl.kept_at_for_tests(dir.join("vrchat"));
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    b.ctl.launcher_tick();
    assert!(nova_of(&b).is_some());
    b.ctl.kept_save(true);
    let account = orbiters_core::vrchat_store::Account::verified(b.ctl.view().launcher.verified_for.as_ref().unwrap()).unwrap();
    assert!(!orbiters_core::vrchat_store::there(&dir.join("vrchat"), &account), "no store of an account not signed in here");
    assert!(b.ctl.kept_with(&account, |_| ()).is_none());
    let sealed = std::fs::read(dir.join("vrchat-through.bin")).unwrap();
    assert!(!sealed.windows(4).any(|w| w == b"Nova") && !sealed.windows(4).any(|w| w == b"usr_"), "sealed");
}

#[test]
fn after_a_restart_what_was_read_through_the_other_computer_is_there_and_goes_with_it() {
    let srv = MemServer::default();
    let (mut a, mut b, ..) = borrowing(&srv, VRCHAT);
    let dir = crate::pages::test_root().join("through-kept-restart");
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("vrchat-through.bin");
    b.ctl.kept_at_for_tests(dir.join("vrchat"));
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    b.ctl.launcher_tick();
    assert!(nova_of(&b).is_some());
    b.ctl.kept_save(true);
    assert!(file.exists());
    // As after a restart: nothing of it in memory, and a cannot be reached.
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    until(&mut a, &mut b, "a is away", |_, b| through(b) == Some(false));
    b.ctl.vrchat_login.locked().end_through();
    let stamp = b.ctl.vrchat_now().unwrap();
    b.ctl.publish_login(&stamp, |_, _| {});
    b.ctl.launcher_tick();
    assert!(nova_of(&b).is_none() && user_of(&b).is_none());
    until(&mut a, &mut b, "it is there again, a being away", |_, b| through(b) == Some(false));
    b.ctl.launcher_tick();
    assert!(nova_of(&b).is_some(), "the friends as they were");
    let shown = b.ctl.view().launcher.clone();
    assert!(shown.kept.is_some(), "said to be of before");
    assert!(shown.checking && !shown.possible.boop, "what a does now is not known, whatever it did when this was kept");
    // a is back: it goes on.
    switches_on(&a);
    until(&mut a, &mut b, "b goes on through a", |_, b| through(b) == Some(true));
    // Another Orbiters member finds nothing of it.
    assert!(b.ctl.kept_through(&"0".repeat(32)).is_none());
    assert!(!file.exists());
    b.ctl.launcher_tick();
    b.ctl.kept_save(true);
    assert!(file.exists(), "kept again while it is used");
    // Unlinked: gone from the disk.
    let b_id = b.actor.engine.id().to_string();
    a.press(Action::Remove(b_id));
    until(&mut a, &mut b, "nothing of it is left on b", |_, b| {
        b.ctl.vrchat_through_follows_devices();
        through(b).is_none() && !file.exists()
    });
    b.ctl.kept_save(true);
    assert!(!file.exists(), "nor written again");
}

/// In every id and name of [`marked`], so that a file holding anything of it (or named by it) is found.
const MARKED: &str = "5ea1ed00";
const MARKED_FRIEND: &str = "usr_5ea1ed00-0000-4000-8000-0000000000f1";
const MARKED_AVATAR: &str = "avtr_5ea1ed00-0000-4000-8000-0000000000a1";
const MARKED_WORLD: &str = "wrld_5ea1ed00-0000-4000-8000-0000000000b1";
const MARKED_GROUP: &str = "grp_5ea1ed00-0000-4000-8000-0000000000c1";

fn marked_picture(n: u8) -> String {
    format!("https://api.vrchat.cloud/api/1/image/file_5ea1ed00-0000-4000-8000-0000000000{n:02x}/1/256")
}

/// An account with a friend, an avatar, a world and a group, each with a picture, all of them carrying [`MARKED`].
fn marked(who: Arc<Mutex<Option<&'static str>>>) -> Arc<dyn Fn(&Sent) -> Routed + Send + Sync> {
    let account = vrchat(who);
    Arc::new(move |s: &Sent| {
        let friend = json!({ "id": MARKED_FRIEND, "displayName": "Nova 5ea1ed00", "location": format!("{MARKED_WORLD}:123~region(us)"), "platform": "standalonewindows", "status": "active", "currentAvatarThumbnailImageUrl": marked_picture(1) });
        let avatar = json!({ "id": MARKED_AVATAR, "name": "Avatar 5ea1ed00", "authorId": MARKED_FRIEND, "authorName": "Nova 5ea1ed00", "releaseStatus": "public", "imageUrl": marked_picture(2), "thumbnailImageUrl": marked_picture(2) });
        let world = json!({ "id": MARKED_WORLD, "name": "World 5ea1ed00", "authorId": MARKED_FRIEND, "releaseStatus": "public", "imageUrl": marked_picture(3), "thumbnailImageUrl": marked_picture(3) });
        let group = json!({ "id": MARKED_GROUP, "groupId": MARKED_GROUP, "name": "Group 5ea1ed00", "ownerId": VRCHAT, "myMember": { "permissions": ["*"] }, "roles": [] });
        let path = s.url.split("/api/1").nth(1).unwrap_or_default();
        match path.split('?').next().unwrap_or_default() {
            p if p.starts_with("/image/") => {
                let mut bytes = std::io::Cursor::new(Vec::new());
                image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(64, 64, image::Rgba([9, 80, 160, 255]))).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
                Routed::Bytes(200, bytes.into_inner())
            }
            "/auth/user/friends" => Routed::Answer(200, if path.contains("offline=true") { json!([]) } else { json!([friend]) }),
            p if p.ends_with(MARKED_FRIEND) => Routed::Answer(200, friend),
            "/avatars" | "/avatars/favorites" => Routed::Answer(200, json!([avatar])),
            p if p.ends_with(MARKED_AVATAR) => Routed::Answer(200, avatar),
            p if p.ends_with(MARKED_WORLD) => Routed::Answer(200, world),
            p if p == format!("/users/{VRCHAT}/groups") => Routed::Answer(200, json!([group])),
            p if p == format!("/users/{VRCHAT}/groups/permissions") => Routed::Answer(200, json!({ MARKED_GROUP: ["*"] })),
            p if p.ends_with(MARKED_GROUP) => Routed::Answer(200, group),
            "/favorite/groups" | "/favorites" | "/auth/user/notifications" | "/notifications" => Routed::Answer(200, json!([])),
            _ => account(s),
        }
    })
}

/// The files under `dir` named by or holding anything of [`marked`].
fn files_marked(dir: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for e in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.to_string_lossy().contains(MARKED) || std::fs::read(&path).is_ok_and(|b| memchr::memmem::find(&b, MARKED.as_bytes()).is_some()) {
                found.push(path.strip_prefix(dir).unwrap().to_string_lossy().into_owned());
            }
        }
    }
    found.sort();
    found
}

/// What the pages of `d` read of [`marked`]: people, avatars, worlds, groups, and their pictures as each page asks for them. `now`:
/// asked before each step: nobody turns the devices' actors meanwhile, and the other computer answers only while its list of
/// devices is new ([`through`]'s `DESK_FRESH`), which a slow run outlasts.
fn read_everything(d: &Dev, now: &dyn Fn()) {
    use crate::controller::groups::{Request as Groups, LOCAL_LINK};
    use crate::controller::vrchat_data::{Request, Response, Scope};
    use crate::worlds::{profile_pictures::Profiles, Picture};
    now();
    d.ctl.launcher_tick();
    assert!(matches!(d.ctl.view().launcher.friend(MARKED_FRIEND).unwrap().whereabouts, orbiters_core::launcher::Whereabouts::World(_)), "in a world: where it is seen");
    let ctl: crate::backend::Ctl = Arc::new(crate::backend::Local::new(d.ctl.clone()));
    let scope = || Scope::of(&d.ctl.view());
    let asked = |r: Request| {
        now();
        ctl.vrchat_data(scope(), r).unwrap()
    };
    let groups = |r: Groups| {
        now();
        let _ = d.ctl.groups(LOCAL_LINK, scope(), r);
    };
    assert!(matches!(asked(Request::Friends), Response::Friends(f) if f.len() == 1));
    for request in [Request::Avatars { ids: vec![MARKED_AVATAR.into()] }, Request::Worlds { ids: vec![MARKED_WORLD.into()] }] {
        let Response::Avatars { pictures, errors, .. } = asked(request) else { panic!("pictures") };
        assert!(pictures.len() == 1 && errors.is_empty(), "{errors:?}");
    }
    assert!(matches!(asked(Request::FeaturedAvatars { page: 0 }), Response::PublicAvatarPage { avatars, .. } if avatars.len() == 1));
    let _ = asked(Request::PublicAvatar { id: MARKED_AVATAR.into() });
    let _ = asked(Request::Wearing { ids: vec![MARKED_AVATAR.into()], ask: true });
    let _ = asked(Request::PersonPicture { user: MARKED_FRIEND.into() });
    groups(Groups::Discover);
    groups(Groups::Open { group: MARKED_GROUP.into() });
    groups(Groups::Explore);
    d.ctl.kept_save(true);
    d.ctl.social_observe(&d.ctl.view());
    d.ctl.social_written_for_tests(VRCHAT);
    let of = scope();
    let picture = |of: Picture| {
        now();
        assert!(crate::worlds::read_for_tests(&ctl, &of).is_some(), "{of:?}");
    };
    picture(Picture::World { scope: of.clone(), world_id: MARKED_WORLD.into(), url: marked_picture(3) });
    picture(Picture::Avatar { scope: of.clone(), avatar_id: MARKED_AVATAR.into(), url: marked_picture(2) });
    picture(Picture::Wide { scope: of.clone(), url: marked_picture(4) });
    now();
    let (tx, rx) = std::sync::mpsc::channel();
    let profiles = Profiles::for_scope(&of);
    let kept = profiles.load(&marked_picture(1), Some(MARKED_FRIEND), Some(crate::worlds::profile_fetch(&ctl, &of)), |_| (), Box::new(move |image| tx.send(image.is_some()).unwrap()));
    if kept.is_none() {
        assert_eq!(rx.recv_timeout(Duration::from_secs(20)), Ok(true), "profile picture");
    }
}

/// Every file of this computer looked at after its pages read all they can through the other one: none holds anything of
/// it, even where this account was signed in here before and has a folder. The same pages, the account signed in here, leave
/// files (so the search finds what there is to find).
#[test]
fn no_file_here_holds_what_was_read_through_another_computer() {
    use crate::controller::vrchat_data::{Request, Response, Scope};
    use crate::worlds::Picture;
    use orbiters_core::vrchat_store as store;
    // Test folders and the profile loaders are process-wide. Another page changing accounts can cancel our picture,
    // and deleting the local control's files can take a live history writer's SQLite journal away from another test.
    // Give both computers one process of their own. Its test root goes as a whole once the process exits.
    const CHILD: &str = "ORBITERS_TEST_REMOTE_FILES";
    if std::env::var_os(CHILD).is_none() {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "controller::devices::tests::vrchat_e2e::no_file_here_holds_what_was_read_through_another_computer", "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && out.contains("checked both computers"), "{out}\n{}", String::from_utf8_lossy(&run.stderr));
        return;
    }
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    b.ctl.devices.locked().through = true;
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    // a notes where it saw the account's friends, in the same folder here.
    a.ctl.social.locked().quiet = true;
    a.ctl.test_vrchat_for_member(Some(VRCHAT), marked(who.clone()));
    a.ctl.launcher_tick();
    signed_out(&b, VRCHAT, &who);
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    b.ctl.launcher_tick();
    let account = store::Account::verified(b.ctl.view().launcher.verified_for.as_ref().unwrap()).unwrap();
    assert!(store::begin(&store::root(), &account));
    b.ctl.kept_at_for_tests(store::root());
    let root = crate::pages::test_root();
    assert_eq!(files_marked(&root), Vec::<String>::new());
    read_everything(&b, &|| a.ctl.devices_share().unwrap().read_ago_for_tests(Duration::ZERO));
    assert_eq!(files_marked(&root), Vec::<String>::new(), "left here by VRChat through another computer");
    // What is shown at every opening is here all the same, sealed: the window has each in its first frame, asking nobody.
    let (dir, now_kept) = (orbiters_core::vrchat_through::dir(), |of: Picture| crate::worlds::at_once::kept(&of, 1.0).is_some());
    let of = Scope::of(&b.ctl.view());
    let avatar = || Picture::Avatar { scope: of.clone(), avatar_id: MARKED_AVATAR.into(), url: marked_picture(2) };
    // Count the four real reads in this frame, as in a_kept_picture_is_in_the_frame_that_asks.
    // Time spent waiting for a CPU must not spend the frame's budget before the next picture is tried.
    crate::worlds::at_once::start_again();
    crate::worlds::at_once::charge_each(Some(Duration::from_millis(1)));
    assert!(now_kept(avatar()) && now_kept(Picture::World { scope: of.clone(), world_id: MARKED_WORLD.into(), url: marked_picture(3) }));
    assert!(now_kept(Picture::Profile { scope: of.clone(), url: marked_picture(1), user: Some(MARKED_FRIEND.into()) }) && now_kept(Picture::Wide { scope: of.clone(), url: marked_picture(4) }));
    crate::worlds::at_once::charge_each(None);
    let known = b.ctl.vrchat_data(of.clone(), Request::Wearing { ids: vec![MARKED_AVATAR.into()], ask: false });
    assert!(matches!(known, Ok(Response::Wearing(l)) if l.iter().any(|a| a.id == MARKED_AVATAR && a.known && !a.picture.is_empty())), "nor is VRChat asked what it is called again");
    assert!(orbiters_core::vrchat_through::wearing(&dir).is_some_and(|w| w.user == VRCHAT && !w.list.is_empty()), "for the first picture of Home");
    let unasked = || -> anyhow::Result<Vec<u8>> { panic!("asked again") };
    let sent = b.ctl.kept_through_picture(&marked_picture(2), unasked).unwrap();
    // Over: all of it goes, and what was on its way when it ended is not written after.
    let late = b.ctl.kept_through_picture(&marked_picture(9), || {
        b.ctl.kept_through_forget();
        Ok(sent.clone())
    });
    assert_eq!(late.unwrap(), sent, "shown to who asked");
    assert!(!dir.exists(), "nothing of it is left");
    crate::worlds::at_once::start_again();
    assert!(!now_kept(avatar()));
    // Signed in here, the same is kept, as ever.
    a.ctl.kept_at_for_tests(store::root());
    a.ctl.social.locked().quiet = false;
    read_everything(&a, &|| ());
    let kept = files_marked(&root);
    println!("kept when signed in here: {kept:#?}");
    for place in ["avatar-thumbnails", "world-thumbnails", "/worlds/", "/avatars/", "/pictures/", "state.sqlite3", "/social/history-"] {
        assert!(kept.iter().any(|f| f.replace('\\', "/").contains(place)), "{place} in {kept:?}");
    }
    assert!(kept.iter().any(|f| f.contains("social") && (f.ends_with(".json") || f.ends_with(".journal"))), "where friends were, in {kept:?}");
    println!("checked both computers");
}

#[test]
fn a_computer_that_goes_away_leaves_what_is_known_and_comes_back_by_itself() {
    let srv = MemServer::default();
    let (mut a, mut b, ..) = borrowing(&srv, VRCHAT);
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    b.ctl.launcher_tick();
    until(&mut a, &mut b, "b follows a's events", |_, b| matches!(role_of(b), Some(Role::Follow { .. })));
    a.ctl.update(|s| s.settings.devices.sync = false);
    a.pump();
    until(&mut a, &mut b, "b says a is away", |_, b| through(b) == Some(false));
    // Its list is due meanwhile: nothing is tried while a cannot be reached.
    b.ctl.launcher_due_for_tests();
    for _ in 0..3 {
        b.ctl.launcher_tick();
    }
    assert_eq!(b.ctl.launcher_due_for_tests(), 0, "asked of a computer that is away");
    let view = b.ctl.view();
    assert!(nova_of(&b).is_some(), "what is known stays");
    assert!(matches!(view.launcher.behind.as_ref().map(|b| &b.why), Some(orbiters_core::launcher::BehindWhy::Away(_))), "{:?}", view.launcher.behind);
    assert!(view.launcher.notice.is_none(), "no error in the way");
    assert!(!matches!(role_of(&b), Some(Role::Follow { .. })));
    // What happened meanwhile is there once a is back, with nothing pressed.
    a.ctl.launcher_message(&nova_is(true));
    switches_on(&a);
    until(&mut a, &mut b, "b goes on through a", |_, b| through(b) == Some(true));
    let start = Instant::now();
    while nova_of(&b) != Some(orbiters_core::launcher::Presence::InGame) {
        assert!(start.elapsed() < Duration::from_secs(20), "what b missed never came");
        a.pump();
        b.pump();
        b.ctl.launcher_tick();
        std::thread::sleep(Duration::from_millis(50));
    }
    b.ctl.launcher_tick();
    assert!(b.ctl.view().launcher.behind.is_none(), "{:?}", b.ctl.view().launcher.behind);
}

#[test]
fn a_sign_in_that_ends_or_a_device_removed_ends_what_went_through_it() {
    let srv = MemServer::default();
    let (mut a, mut b, _, a_sent, _) = borrowing(&srv, VRCHAT);
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    b.ctl.launcher_tick();
    let client = b.ctl.vrchat_session().unwrap().client;
    // Removed on a: nothing is answered from that press on, whatever b still believes.
    let b_id = b.actor.engine.id().to_string();
    a.press(Action::Remove(b_id));
    a.pump();
    let asked = a_sent.lock().unwrap().len();
    assert!(client.detached("test", |_| Ok(()), |c| c.user(NOVA)).is_err());
    assert_eq!(a_sent.lock().unwrap().len(), asked);
    until(&mut a, &mut b, "nothing of it is left on b", |_, b| {
        b.ctl.vrchat_through_follows_devices();
        through(b).is_none() && user_of(b).is_none()
    });
    assert!(nova_of(&b).is_none(), "nor on its pages");
}

/// "Stop sharing" on a, for a device never let anything before, or a signed out there, and b hears of it by a's answer alone: over at once on b, with what it showed.
#[test]
fn an_answer_that_says_it_is_over_ends_it_at_once() {
    for stopped in [true, false] {
        let srv = MemServer::default();
        let (mut a, mut b, _, a_sent, _) = borrowing(&srv, VRCHAT);
        until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
        b.ctl.launcher_tick();
        assert!(nova_of(&b).is_some());
        let client = b.ctl.vrchat_session().unwrap().client;
        let read = || client.detached("test", |_| Ok(()), |c| c.user(NOVA)).map(drop);
        let share = a.ctl.devices_share().unwrap();
        let b_id = b.actor.engine.id();
        if stopped {
            // The list of devices is old and Orbiters cannot be asked for it: nothing is given, and nothing is over.
            share.read_ago_for_tests(Duration::from_secs(3600));
            let asked = a_sent.lock().unwrap().len();
            assert!(read().is_err());
            assert_eq!(a_sent.lock().unwrap().len(), asked);
            assert_eq!(through(&b), Some(true), "for a moment, not for good");
            a.pump();
            assert_eq!(read(), Ok(()));
            // Nor what a says before it has read which devices there are, as in the moment after its start.
            share.just_started_for_tests();
            assert!(read().is_err());
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(through(&b), Some(true), "for a moment, not for good");
            a.pump();
            assert_eq!(read(), Ok(()));
            // A change asked by its path, as an older version may: only what has a name is done.
            let press = json!({ "v": 1, "me": VRCHAT, "want": { "w": "do", "asked": { "id": "0".repeat(32), "method": "POST", "path": format!("/users/{NOVA}/boop"), "body": "{}", "pressed": true } } });
            use orbiters_core::vrchat_api::through::carry::{Said, Why};
            assert_eq!(share.desk_for_tests(&b_id, &serde_json::to_vec(&press).unwrap()), Said::Not { why: Why::NotAllowed });
            let permitted = share.permission(&b_id);
            a.press(Action::VrchatStop(b_id.to_string()));
            assert!(share.permission(&b_id) != permitted, "what was pressed before is not for the time after it");
        } else {
            a.ctl.vrchat_command(crate::controller::vrchat_login::Command::SignOut);
            let start = Instant::now();
            while a.ctl.view().vrchat_login.user.is_some() || a.ctl.view().vrchat_login.busy {
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        // b's own turn never comes, and a's record of itself still says "signed in" on b.
        assert!(read().is_err());
        let start = Instant::now();
        while through(&b).is_some() || user_of(&b).is_some() || nova_of(&b).is_some() {
            assert!(start.elapsed() < Duration::from_secs(5), "still through a (stopped: {stopped})");
            b.ctl.launcher_tick();
            std::thread::sleep(Duration::from_millis(20));
        }
        if stopped {
            never(&mut a, &mut b, Duration::from_secs(3), "through a again", |_, b| through(b).is_some());
            // After a start of a's app, and after b was removed and linked again, as ever.
            let id = b_id.to_string();
            let mut started = crate::controller::vrchat_devices::Machine::start(share.machine.locked().scope.clone());
            started.departed(&[id.clone()]);
            assert!(!started.lets(&id) && started.member_grant(&id, VRCHAT) == crate::controller::vrchat_devices::Decision::Refuse);
            assert!(a.status().devices.iter().any(|d| d.id == id && d.vrchat_refused && !d.vrchat_through));
            // The way back is a press there.
            a.press(Action::VrchatAllow(id));
            until(&mut a, &mut b, "b uses VRChat through a again", |_, b| through(b) == Some(true));
        }
        assert!(a_sent.lock().unwrap().iter().all(|s| s.method == "GET" || s.url.ends_with("/logout")));
    }
}

#[test]
fn signed_out_there_or_another_account_nothing_goes_through() {
    let srv = MemServer::default();
    let (mut a, mut b, ..) = borrowing(&srv, VRCHAT);
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    a.ctl.vrchat_command(crate::controller::vrchat_login::Command::SignOut);
    until(&mut a, &mut b, "a signed out: nothing to go through", |_, b| through(b).is_none() && user_of(b).is_none());
    // Another account than the one last used here is not taken for it.
    let srv = MemServer::default();
    let (mut a, mut b, ..) = borrowing(&srv, "usr_someone_else");
    never(&mut a, &mut b, Duration::from_secs(3), "another account shown", |_, b| user_of(b).is_some());
}

#[test]
fn after_a_sign_out_here_only_a_press_goes_through_and_a_sign_in_here_ends_it() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let dir = crate::pages::test_root().join("through-chosen");
    std::fs::create_dir_all(&dir).unwrap();
    b.ctl.vrchat_login.lock().unwrap().cache_path = Some(dir.join("account.json"));
    b.ctl.update(|s| s.devices.offered = Some(true));
    b.ctl.devices.locked().through = true;
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&a, &who);
    signed_in(&b, &who);
    b.pump();
    b.ctl.vrchat_command(crate::controller::vrchat_login::Command::SignOut);
    until(&mut a, &mut b, "offered, nothing by itself", |_, b| b.ctl.view().vrchat_login.through_offer.is_some());
    never(&mut a, &mut b, Duration::from_secs(3), "through a with nothing pressed", |_, b| through(b).is_some());
    b.ctl.vrchat_command(crate::controller::vrchat_login::Command::UseThrough);
    until(&mut a, &mut b, "through a once pressed", |_, b| through(b) == Some(true));
    assert!(b.ctl.view().vrchat_login.through_offer.is_none());
    // Signed in here: this computer's own from then on, and never both.
    signed_in(&b, &who);
    until(&mut a, &mut b, "its own sign-in", |_, b| b.ctl.view().vrchat_login.own_user().is_some());
    assert!(through(&b).is_none() && b.ctl.vrchat_through_held().is_none());
    assert!(!b.ctl.vrchat_session().unwrap().client.lock().unwrap().goes_through());
}

fn offer_of(d: &Dev) -> Option<crate::controller::vrchat_login::ThroughOffer> {
    d.ctl.view().vrchat_login.through_offer.clone()
}

fn why_of(d: &Dev) -> Option<WhyNot> {
    d.ctl.devices.locked().through_why
}

/// a's link goes or comes, as its N4N0 is closed or started; what it said of its sign-in stays with b.
fn runs(d: &mut Dev, on: bool) {
    d.ctl.update(|s| s.settings.devices.sync = on);
    d.pump();
    assert!(on || d.actor.direct.is_none());
}

/// No direct way to the computer that is signed in: said, but not at once, and gone by itself with the way, also where what was
/// known through it stays on show.
#[test]
fn no_direct_way_is_said_once_it_lasts_and_goes_by_itself() {
    use crate::controller::vrchat_login::ThroughOffer;
    let srv = MemServer::default();
    let (mut a, mut b, ..) = borrowing(&srv, VRCHAT);
    b.ctl.devices.locked().through = false;
    until(&mut a, &mut b, "a says it is signed in", |_, b| b.ctl.devices_share().is_some_and(|s| s.others.locked().values().any(|o| o.0)));
    runs(&mut a, false);
    b.ctl.devices.locked().through = true;
    for held in [false, true] {
        until(&mut a, &mut b, "no way to a", |_, b| why_of(b) == Some(WhyNot::NoWay));
        assert_eq!(offer_of(&b), None, "not at once (held: {held})");
        until(&mut a, &mut b, "it is said", |_, b| matches!(offer_of(b), Some(ThroughOffer::NoWay(_))));
        assert_eq!(through(&b), held.then_some(false));
        runs(&mut a, true);
        until(&mut a, &mut b, "by itself through a", |_, b| through(b) == Some(true));
        assert_eq!((offer_of(&b), why_of(&b)), (None, None));
        runs(&mut a, false);
    }
}

/// The other computer's N4N0 is from before this: said, also once there is no way to it any more, until it is updated.
#[test]
fn an_older_n4n0_there_is_said_until_it_is_updated() {
    use crate::controller::vrchat_login::ThroughOffer;
    let srv = MemServer::default();
    let (mut a, mut b, ..) = borrowing(&srv, VRCHAT);
    b.ctl.devices.locked().through = false;
    runs(&mut a, false);
    a.ctl.devices.locked().before_through = true;
    runs(&mut a, true);
    b.ctl.devices.locked().through = true;
    let older = |b: &Dev| matches!(offer_of(b), Some(ThroughOffer::Update(_)));
    until(&mut a, &mut b, "a is too old", |_, b| older(b) && why_of(b) == Some(WhyNot::Older));
    runs(&mut a, false);
    until(&mut a, &mut b, "a is gone", |_, b| b.status().devices.iter().all(|d| d.link != Some(crate::device_link_view::LinkLine::Lan)));
    never(&mut a, &mut b, Duration::from_secs(4), "something else said", |_, b| !older(b));
    // With nothing remembered, its record alone, which does not say that it can, is no proof that it cannot.
    let record = |b: &Dev| b.actor.engine.st.slots.iter().filter(|(k, _)| k.starts_with("vrcstate/")).filter_map(|(_, s)| s.record.clone()).find(|r| r.source != b.actor.engine.id().to_string()).unwrap().body;
    assert_eq!((record(&b)["in"].as_bool(), record(&b).get("through")), (Some(true), None));
    runs(&mut b, false);
    runs(&mut b, true);
    until(&mut a, &mut b, "not known: no direct way", |_, b| matches!(offer_of(b), Some(ThroughOffer::NoWay(_))));
    a.ctl.devices.locked().before_through = false;
    runs(&mut a, true);
    until(&mut a, &mut b, "by itself through a", |_, b| through(b) == Some(true));
    assert_eq!((offer_of(&b), why_of(&b)), (None, None));
}

#[test]
fn a_session_vrchat_ended_goes_through_the_other_computer_at_once() {
    let srv = MemServer::default();
    let (mut a, mut b, ..) = borrowing(&srv, VRCHAT);
    // b has its own session, and VRChat ends it.
    let ended = Arc::new(Mutex::new(Some(VRCHAT)));
    signed_in(&b, &ended);
    b.pump();
    assert!(through(&b).is_none());
    *ended.lock().unwrap() = None;
    assert!(b.ctl.vrchat_session().unwrap().client.locked().current_user().is_err());
    b.ctl.test_settle();
    until(&mut a, &mut b, "through a, with nothing pressed", |_, b| through(b) == Some(true));
}

/// Batch 1262: the friends' graph one computer has read stands on the one that uses VRChat through it, with not one request to VRChat, and is
/// there after a restart, sealed. Another account, a computer VRChat is not shared with and one removed get nothing, and what a computer gave
/// goes with it.
#[test]
fn the_friends_graph_of_one_computer_stands_on_the_other_and_goes_with_it() {
    use crate::controller::groups::{Reply, Request, LOCAL_LINK};
    use orbiters_core::friend_graph::{Input, Kept};
    use orbiters_link::{wire::FRIENDS, DeviceId as LinkId};
    let srv = MemServer::default();
    let (mut a, mut b, _, a_sent, b_sent) = borrowing(&srv, VRCHAT);
    let dir = crate::pages::test_root().join("through-friends-graph");
    let _ = std::fs::remove_dir_all(&dir);
    a.ctl.kept_at_for_tests(dir.join("a").join("vrchat"));
    b.ctl.kept_at_for_tests(dir.join("b").join("vrchat"));
    let file = dir.join("b").join("vrchat-through-friends.bin");
    until(&mut a, &mut b, "b uses VRChat through a", |_, b| through(b) == Some(true));
    b.ctl.launcher_tick();
    let now = crate::controller::unix_ms() as i64 / 1000;
    // As a real list: everyone knows forty others. One of them b read itself, later than a did.
    let id = |i: usize| if i == 0 { NOVA.to_string() } else { format!("usr_{i:08x}-1262-4000-8000-{i:012x}") };
    let kept = |i: usize, n: usize| Kept { with: (1..=n).map(|k| id((i + k) % 223)).collect(), ..Default::default() };
    a.ctl.friends_put_for_tests((0..223).map(|i| (id(i), now - 5 * 86_400, kept(i, 40))).collect());
    b.ctl.friends_put_for_tests(vec![(id(7), now - 86_400, kept(7, 1))]);
    let open = |d: &Dev| -> Input {
        let scope = crate::controller::vrchat_data::Scope::of(&d.ctl.view());
        match d.ctl.groups(LOCAL_LINK, scope, Request::FriendGraph { open: true }) {
            Reply::FriendGraph(i) => *i,
            other => panic!("{other:?}"),
        }
    };
    let asked = |sent: &Sents| sent.lock().unwrap().iter().filter(|s| s.url.contains("/mutuals")).count();
    let have = |d: &Dev| d.ctl.friends_have_for_tests();
    let began = Instant::now();
    assert_eq!(open(&b).common.len(), 0);
    until(&mut a, &mut b, "a's graph is on b", |_, b| {
        b.ctl.friends_step_for_tests(now);
        have(b).len() == 223
    });
    println!("a graph of 223 friends from another computer: {} ms", began.elapsed().as_millis());
    let input = open(&b);
    assert_eq!((input.common.len(), input.given, input.old), (1, true, 0));
    let of = |d: &Dev, i: usize| have(d).into_iter().find(|r| r.0 == id(i)).map(|r| (r.1, r.2.with.len(), r.2.by.is_some()));
    assert_eq!(of(&b, 3), Some((now - 5 * 86_400, 40, true)), "the time it was read, not when it came");
    assert_eq!(of(&b, 7), Some((now - 86_400, 1, false)), "b's own is newer");
    b.ctl.friends_step_for_tests(now);
    assert_eq!((asked(&a_sent), asked(&b_sent)), (0, 0), "VRChat is asked nothing");

    // Kept, sealed, over a restart.
    let sealed = std::fs::read(&file).unwrap();
    assert!(!sealed.windows(4).any(|w| w == b"usr_"));
    b.ctl.friends_forget_for_tests();
    assert_eq!((open(&b).common.len(), have(&b).len()), (1, 223));

    // The same computer, asked for another account.
    let a_id = LinkId::from_bytes(a.actor.engine.id().as_bytes()).unwrap();
    let link = b.actor.direct.as_ref().unwrap().background().upgrade().unwrap();
    let ask = |account: &str| {
        let body = json!({ "account": account, "of": [id(3)] }).to_string();
        match link.block_on(|l| async { l.call(a_id, FRIENDS, body.as_bytes()).await }) {
            Ok(orbiters_link::Reply::Ok(told)) => String::from_utf8(told.to_vec()).unwrap().matches("\"with\"").count(),
            _ => 0,
        }
    };
    assert_eq!((ask(VRCHAT), ask("usr_00000000-0000-4000-8000-0000000000ee")), (1, 0));

    // "Stop sharing" on a; and what a gave goes from b, not what b read itself. Removed: all of it, with the file.
    a.press(Action::VrchatStop(b.actor.engine.id().to_string()));
    assert_eq!(ask(VRCHAT), 0, "stopped for that computer");
    b.ctl.friends_given_by(Vec::new());
    assert_eq!(have(&b).len(), 1);
    a.press(Action::Remove(b.actor.engine.id().to_string()));
    until(&mut a, &mut b, "it is over on b", |_, b| {
        b.ctl.vrchat_through_follows_devices();
        through(b).is_none() && !file.exists()
    });
    b.ctl.friends_step_for_tests(now);
    assert!(!file.exists() && have(&b).is_empty(), "nothing is left, nor written again");
}

/// Nothing is sent or asked for with "Use my devices together" off on either side, and a removed computer's records go.
#[test]
fn no_friends_graph_moves_with_the_devices_apart() {
    let srv = MemServer::default();
    let (mut a, mut b) = linked(&srv);
    let who = Arc::new(Mutex::new(Some(VRCHAT)));
    for d in [&a, &b] {
        let sent = d.ctl.test_vrchat_for_member(Some(VRCHAT), vrchat_with_a_friend(who.clone()));
        d.ctl.launcher_tick();
        assert!(!sent.lock().unwrap().is_empty());
    }
    let now = crate::controller::unix_ms() as i64 / 1000;
    let record = |by: Option<String>| (NOVA.to_string(), now - 9, orbiters_core::friend_graph::Kept { by, ..Default::default() });
    let near = |d: &Dev| d.actor.direct.as_ref().is_some_and(|l| l.friends.ask());
    a.ctl.friends_put_for_tests(vec![record(None)]);
    until(&mut a, &mut b, "each reaches the other", |a, b| near(a) && near(b));
    let sync = |d: &Dev, on: bool| d.ctl.update(|s| s.settings.devices.sync = on);
    until(&mut a, &mut b, "it comes while they are together", |_, b| near(b) && b.ctl.friends_have_for_tests().len() == 1);
    // Off on b, at once and before its actor's next turn: what came is not shown any more, and a's exchange has nobody to ask.
    let (theirs, ours) = (a.actor.direct.as_ref().unwrap().friends.clone(), b.actor.direct.as_ref().unwrap().friends.clone());
    sync(&b, false);
    assert!(!ours.ask());
    b.pump();
    b.ctl.vrchat_through_follows_devices();
    assert!(b.ctl.friends_have_for_tests().is_empty());
    sync(&a, false);
    assert!(!theirs.ask());
    // Together again, then a is removed: gone from b too.
    sync(&a, true);
    sync(&b, true);
    until(&mut a, &mut b, "it comes again", |_, b| near(b) && b.ctl.friends_have_for_tests().len() == 1);
    let gone = a.actor.engine.id().to_string();
    b.press(Action::Remove(gone));
    until(&mut a, &mut b, "and goes with the computer", |_, b| b.ctl.friends_have_for_tests().is_empty());
}
