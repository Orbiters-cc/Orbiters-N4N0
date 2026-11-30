//! VRChat across the member's devices (sync 1130 S) on two of this app's real controllers, end to end in one process: each with
//! its account's actor on the in-memory reference server and the real link over loopback (as `devices_link_tests.rs`), each
//! with a made-up VRChat (recorded replies: nothing reaches VRChat). The hand-over with the person's consent, the account
//! asked for, a giver whose session ended, the sign-out's two choices, one event host whose messages reach the other once, and
//! an account switch, a removal, a crash and a link that went away in the middle of these.

use super::*;
use crate::controller::vrchat_devices::Role;
use crate::devices::Consent;
use orbiters_core::vrchat_api::{Routed, Sent, SharedPace};
use serde_json::json;
use std::time::{Duration, Instant};

const VRCHAT: &str = "usr_test";

fn switches_on(d: &Dev) {
    d.ctl.update(|s| {
        s.settings.experimental.device_link = true;
        s.settings.experimental.vrchat_devices = true;
    });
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
    let told = crate::system_notice::take_shown();
    assert!(told.iter().any(|(title, _)| title.starts_with("Let ") && title.ends_with("use your VRChat sign-in?")), "{told:?}");
    // Always: b gets a's session (the account it last had), shared on both; a remembers b.
    a.press(Action::VrchatAnswer { device: b_id.clone(), consent: Consent::Always });
    until(&mut a, &mut b, "b signed in with a's session", |_, b| user_of(b).is_some());
    assert_eq!(user_of(&b).as_deref(), Some(VRCHAT));
    until(&mut a, &mut b, "both say the session is shared", |a, b| a.ctl.view().vrchat_login.shared && b.ctl.view().vrchat_login.shared);
    assert!(a.status().devices.iter().any(|d| d.id == b_id && d.vrchat_always));
    assert!(asks(&a).is_empty());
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
    a.press(Action::VrchatAnswer { device: b_id, consent: Consent::Always });
    never(&mut a, &mut b, Duration::from_secs(4), "a session VRChat ended is given", |_, b| user_of(b).is_some());
    assert!(hand_outs(&a_sent) >= 1, "a looked before giving");
    assert!(a.ctl.vrchat_session().is_none(), "and its own session ended with it");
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
    a.press(Action::VrchatAnswer { device: b_id, consent: Consent::Always });
    until(&mut a, &mut b, "b signed in", |_, b| user_of(b).is_some() && b.ctl.view().vrchat_login.shared);
    // Here only: b forgets it, VRChat is not told, a stays signed in, and b does not take it back by itself.
    b.ctl.vrchat_command(crate::controller::vrchat_login::Command::SignOutHere);
    until(&mut a, &mut b, "b signed out", |_, b| user_of(b).is_none() && !b.ctl.view().vrchat_login.busy);
    assert!(!b_sent.lock().unwrap().iter().any(|s| s.url.ends_with("/logout")), "VRChat not told");
    assert!(a.ctl.vrchat_session().is_some(), "a stays signed in");
    let given = hand_outs(&a_sent);
    never(&mut a, &mut b, Duration::from_secs(3), "b takes the session back after signing out here", |_, b| user_of(b).is_some());
    assert_eq!(hand_outs(&a_sent), given, "b did not even ask");
    // Everywhere, from a: VRChat is told (it ends the session on every device holding it).
    a.ctl.vrchat_command(crate::controller::vrchat_login::Command::SignOut);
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
    let start = Instant::now();
    while follower.ctl.view().launcher.friend(friend).map(|f| f.presence) != Some(orbiters_core::launcher::Presence::InGame) {
        assert!(start.elapsed() < Duration::from_secs(10), "the follower never got the host's message");
        host.ctl.vrchat_forward(&message);
        std::thread::sleep(Duration::from_millis(100));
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
    a.press(Action::VrchatAnswer { device: b_id, consent: Consent::Always });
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
    a.press(Action::Remove(b_id.clone()));
    a.pump();
    assert!(asks(&a).is_empty(), "the question of a removed device goes");
    a.press(Action::VrchatAnswer { device: b_id, consent: Consent::Always });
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
    a.ctl.update(|s| s.settings.experimental.device_link = false);
    a.pump();
    assert!(a.ctl.devices_share().is_none(), "the share ends with the link");
    switches_on(&a);
    until(&mut a, &mut b, "a's link back", |a, _| a.ctl.devices_share().is_some());
    until(&mut a, &mut b, "a asks its person again", |a, _| asks(a) == [b_id.clone()]);
    a.press(Action::VrchatAnswer { device: b_id.clone(), consent: Consent::Always });
    until(&mut a, &mut b, "b signed in", |_, b| user_of(b).is_some());
    // The session ends on b; asked again, a gives it without asking its person (Always is kept), after a's link came back again.
    b.ctl.vrchat_command(crate::controller::vrchat_login::Command::SignOutHere);
    until(&mut a, &mut b, "b signed out", |_, b| user_of(b).is_none() && !b.ctl.view().vrchat_login.busy);
    b.ctl.vrchat_asks_others(true);
    a.ctl.update(|s| s.settings.experimental.device_link = false);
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
        host.ctl.vrchat_forward(&message);
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(share.seen_for_tests(), 0, "a message applied under another account");
}
