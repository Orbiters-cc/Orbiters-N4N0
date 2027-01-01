//! Orbiters messages end to end on this app's real controllers (batch 1204): each with its own key folder and VRChat account,
//! their messages' threads running as in the service, against an Orbiters on this computer: by default the contract's routes
//! in this process (`social_messages::tests`' fake), or a real backend given by `ORBITERS_MESSAGES_E2E`
//! (`<base>|<credential A>|<credential B>|<credential C>|<usr A>|<usr B>|<usr C>`: three throwaway members whose VRChat
//! links the backend holds as proven; never the owner's environment). Made-up people only.
//!
//! What is proven: the two apps find each other only once both name each other; a message goes from one to the other and
//! shows in its conversation (unread until seen); one sent while the other app is closed waits on Orbiters and arrives
//! when it starts again; a muted friend's message is dropped and leaves Orbiters; a stranger cannot send; and Orbiters
//! never sees the text.

use super::social_messages::report_pause;
use super::social_messages::tests::{serve_fake, Fake};
use super::vrchat_link::UNLINKED_EVERY;
use super::*;
use crate::controller::social::Command;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A folder of its own under the tests' redirected data folder, removed after.
struct Scratch(PathBuf);

impl Scratch {
    fn new(what: &str) -> Scratch {
        let dir = orbiters_core::paths::local_data_root().join(format!("messages-e2e-{what}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Where the test's Orbiters is, its three members' credentials and VRChat accounts.
struct World {
    api: orbiters_core::account::Api,
    tokens: [String; 3],
    ids: [String; 3],
    fake: Option<Arc<std::sync::Mutex<Fake>>>,
}

fn made_up_id() -> String {
    format!("usr_{}", uuid::Uuid::new_v4())
}

fn world(real: bool) -> World {
    if real {
        let given = std::env::var("ORBITERS_MESSAGES_E2E").expect("ORBITERS_MESSAGES_E2E: <base>|<A>|<B>|<C>|<usr A>|<usr B>|<usr C>");
        let p: Vec<&str> = given.split('|').collect();
        assert_eq!(p.len(), 7, "ORBITERS_MESSAGES_E2E has seven parts");
        assert!(!p[0].contains(":4100") && !p[0].contains(":4000") && !p[0].contains("orbiters.cc"), "never the owner's environments");
        return World { api: orbiters_core::account::Api::at(p[0]), tokens: [p[1].into(), p[2].into(), p[3].into()], ids: [p[4].into(), p[5].into(), p[6].into()], fake: None };
    }
    let fake = Arc::new(std::sync::Mutex::new(Fake::default()));
    let api = serve_fake(fake.clone());
    World { api, tokens: ["orbit-wren".into(), "orbit-finch".into(), "orbit-stranger".into()], ids: [made_up_id(), made_up_id(), made_up_id()], fake: Some(fake) }
}

/// One app whose person said yes to the friends' codes.
fn app(w: &World, token: &str, account: &str, friends: &[&str], keys: &Scratch) -> Shared {
    app_asked(w, token, account, friends, keys, true)
}

/// One app: a controller playing `account` with `friends`, signed in to the test's Orbiters with `token`, its key in `keys`.
fn app_asked(w: &World, token: &str, account: &str, friends: &[&str], keys: &Scratch, yes: bool) -> Shared {
    let ctl = app_by_hand(w, token, account, friends, keys, yes);
    ctl.start_social_messages();
    ctl
}

/// The same without its messages' thread: its turns are the test's ([`Controller::messages_tick`]).
fn app_by_hand(w: &World, token: &str, account: &str, friends: &[&str], keys: &Scratch, yes: bool) -> Shared {
    let ctl = Controller::new(Settings::default());
    let list: Vec<orbiters_core::launcher::Friend> = friends.iter().map(|id| orbiters_core::launcher::Friend { id: id.to_string(), name: format!("Friend {}", &id[4..8]), ..Default::default() }).collect();
    let account = account.to_string();
    ctl.update(|s| {
        s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: account.clone(), name: "Sample".into() };
        s.launcher.friends = list;
        // The Social tab's account, as `social_observe` sets it from the published list.
        let mut social = (*s.social).clone();
        social.account = Some(account.clone());
        s.social.set(social);
    });
    ctl.messages_for_tests(w.api.clone(), token, keys.0.clone());
    ctl.update(|s| s.settings.consent.friends = yes);
    ctl
}

fn stop(ctl: &Shared) {
    ctl.quitting.store(true, std::sync::atomic::Ordering::Relaxed);
    // The thread leaves at its next turn; its stream at its next line (a ping at most 20 s away on a real server).
    ctl.rests.wake_all();
    std::thread::sleep(Duration::from_millis(600));
}

fn until(what: &str, secs: u64, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(secs), "{what}: not within {secs} s");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `n` whole turns of the app's messages thread, begun after this call: `each` is done before each, and the thread woken.
fn turns(ctl: &Shared, n: usize, each: impl Fn()) {
    let made = || ctl.wake_ups().get("social-messages").copied().unwrap_or(0);
    // (The first that ends may have been under way already.)
    for _ in 0..=n {
        let before = made();
        each();
        ctl.rests.wake("social-messages");
        let start = Instant::now();
        while made() == before {
            assert!(start.elapsed() < Duration::from_secs(120), "the messages thread has no turn");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Turns with everything the thread times due: what it would ask of Orbiters by itself, it has asked.
fn turns_with_all_due(ctl: &Shared) {
    turns(ctl, 2, || ctl.messages_due_now());
}

fn texts(ctl: &Shared, with: &str) -> Vec<(orbiters_core::social::Way, String)> {
    ctl.view()
        .social
        .threads
        .get(with)
        .map(|t| t.iter().filter_map(|e| if let orbiters_core::social::Kind::Message { text } = &e.kind { Some((e.way, text.clone())) } else { None }).collect())
        .unwrap_or_default()
}

fn write(ctl: &Shared, to: &str, text: &str) {
    ctl.social_command(Command::Message { to: to.into(), text: text.into(), op: String::new(), epoch: 0 });
}

fn forget_logs(ids: &[String]) {
    for id in ids {
        let _ = std::fs::remove_file(orbiters_core::social::file(id));
        let _ = std::fs::remove_file(orbiters_core::social::journal_file(&orbiters_core::social::file(id)));
    }
}

fn run(real: bool) {
    use orbiters_core::social::Way::{In, Out};
    let w = world(real);
    let [a_id, b_id, c_id] = w.ids.clone();
    forget_logs(&w.ids);
    let (a_keys, b_keys, c_keys) = (Scratch::new("a"), Scratch::new("b"), Scratch::new("c"));

    // Wren names Finch, the stranger names Finch; Finch names only Wren.
    let a = app(&w, &w.tokens[0], &a_id, &[&b_id], &a_keys);
    let c = app(&w, &w.tokens[2], &c_id, &[&b_id], &c_keys);
    // Until Finch's app reports, nobody can be written to (waited for, not slept on: a busy machine answers late).
    until("Orbiters carries them for this member", 30, || a.view().social.orbiters.open && c.view().social.orbiters.open);
    turns_with_all_due(&a);
    turns_with_all_due(&c);
    assert!(a.view().social.orbiters.reachable.is_empty() && c.view().social.orbiters.reachable.is_empty());
    let b = app(&w, &w.tokens[1], &b_id, &[&a_id], &b_keys);
    until("Wren and Finch find each other", 30, || a.view().social.orbiters.reachable.contains(&b_id) && b.view().social.orbiters.reachable.contains(&a_id));
    assert!(!b.view().social.orbiters.reachable.contains(&c_id) && !c.view().social.orbiters.reachable.contains(&b_id), "naming someone is not enough");

    // A message, both ways.
    write(&a, &b_id, "  Movie night at nine?  ");
    until("Finch gets it", 30, || texts(&b, &a_id) == vec![(In, "Movie night at nine?".to_string())]);
    until("it leaves Wren's queue", 10, || a.view().social.orbiters.pending.is_empty() && texts(&a, &b_id) == vec![(Out, "Movie night at nine?".to_string())]);
    assert_eq!(b.view().social.unread.get(&a_id), Some(&1), "unread until seen");
    b.social_command(Command::Read { person: a_id.clone() });
    until("seen", 5, || b.view().social.unread.is_empty());
    write(&b, &a_id, "Count me in 🍿");
    until("Wren gets the answer", 30, || texts(&a, &b_id).last() == Some(&(In, "Count me in 🍿".to_string())));

    // Finch's app closes; what Wren writes meanwhile waits on Orbiters, and arrives when it starts again.
    stop(&b);
    write(&a, &b_id, "Saved you a seat");
    until("Orbiters took it", 30, || a.view().social.orbiters.pending.is_empty());
    let b2 = app(&w, &w.tokens[1], &b_id, &[&a_id], &b_keys);
    until("it arrives at the next start", 30, || texts(&b2, &a_id).last() == Some(&(In, "Saved you a seat".to_string())));
    assert_eq!(texts(&b2, &a_id).len(), 3, "what was kept before is still there, nothing twice");

    // Muted: Wren's next message is dropped on Finch's side, and leaves Orbiters all the same.
    b2.social_command(Command::Mute { person: a_id.clone(), on: true });
    until("muted", 5, || b2.view().social.orbiters.muted.contains(&a_id));
    write(&a, &b_id, "Did you see my message?");
    until("Orbiters took it", 30, || a.view().social.orbiters.pending.is_empty());
    // (An app keeps a message before Orbiters forgets it.)
    match &w.fake {
        Some(fake) => until("nothing waits on Orbiters", 30, || fake.lock().unwrap().mail.is_empty()),
        None => std::thread::sleep(Duration::from_secs(4)),
    }
    assert_eq!(texts(&b2, &a_id).len(), 3, "a muted friend's message is not kept");
    if let Some(fake) = &w.fake {
        assert!(!fake.lock().unwrap().seen.iter().any(|b| b.contains("Movie night") || b.contains("Saved you a seat") || b.contains("Count me in")), "Orbiters never sees the text");
    }

    // The stranger cannot write to Finch: not sent, with why.
    write(&c, &b_id, "hi");
    until("refused", 10, || c.view().social.orbiters.pending.first().is_some_and(|p| p.failed.is_some()));
    let op = c.view().social.orbiters.pending[0].op.clone();
    c.social_command(Command::Discard { op });
    until("discarded", 5, || c.view().social.orbiters.pending.is_empty());

    for ctl in [&a, &b2, &c] {
        stop(ctl);
    }
    forget_logs(&w.ids);
}

#[test]
fn two_apps_write_to_each_other_through_orbiters_end_to_end() {
    run(false);
}

/// How many times the app signed in with `token` asked `what` ("METHOD route").
fn asked(w: &World, token: &str, what: &str) -> usize {
    w.fake.as_ref().unwrap().lock().unwrap().asked.get(&format!("{token} {what}")).copied().unwrap_or(0)
}

/// Batch 1302: with the switch off this app asks Orbiters nothing about friends; turned off, what it sent goes, at once, and does not come back.
#[test]
fn nothing_of_the_friends_goes_while_off_and_turning_off_takes_it_back() {
    let w = world(false);
    let keys = Scratch::new("consent");
    let [wren, finch, _] = &w.ids;
    let ctl = app_asked(&w, &w.tokens[0], wren, &[finch], &keys, false);
    let fake = w.fake.as_ref().unwrap();
    turns_with_all_due(&ctl);
    assert!(fake.lock().unwrap().asked.is_empty(), "not a word while off: {:?}", fake.lock().unwrap().asked);
    ctl.update(|s| s.settings.consent = s.settings.consent.with_friends(true));
    until("the friends' codes once on", 30, || {
        ctl.rests.wake("social-messages");
        fake.lock().unwrap().hashes_of(wren) == 1
    });
    ctl.update(|s| s.settings.consent = s.settings.consent.with_friends(false));
    assert!(ctl.friend_codes_forget(&w.api, &w.tokens[0]), "Orbiters heard it");
    turns_with_all_due(&ctl);
    assert_eq!(fake.lock().unwrap().hashes_of(wren), 0);
    assert_eq!(asked(&w, &w.tokens[0], "DELETE /n4n0/calls/presence?forget=true"), 1);
    assert!(asked(&w, &w.tokens[0], "DELETE /n4n0/messages/device") > 0 && !ctl.settings().consent.friends_to_forget);
    // A list that was on its way as it was turned off: owed again.
    ctl.friend_codes_sent();
    assert!(ctl.settings().consent.friends_to_forget);
    // Orbiters away: owed still.
    ctl.update(|s| s.settings.consent = s.settings.consent.with_friends(false));
    assert!(!ctl.friend_codes_forget(&orbiters_core::account::Api::at("http://127.0.0.1:1/"), "t") && ctl.settings().consent.friends_to_forget);
    stop(&ctl);
}

fn pending_of(ctl: &Shared) -> Vec<(String, Option<String>)> {
    ctl.view().social.orbiters.pending.iter().map(|p| (p.text.clone(), p.failed.clone())).collect()
}

/// Review 1204 #1 and #7: a friends list kept from the last run is never used for Orbiters (nothing reported, nothing
/// taken in: the mail waits), and every message on its way ends sent or not sent with why, whatever closes the way: the
/// list not read yet, the gate shutting with one queued, writing while it is shut, signing out. The words stay for Retry.
#[test]
fn every_message_on_its_way_ends_sent_or_not_sent_with_why() {
    let w = world(false);
    let fake = w.fake.clone().unwrap();
    let [a_id, b_id, _] = w.ids.clone();
    forget_logs(&w.ids);
    let (a_keys, b_keys) = (Scratch::new("a"), Scratch::new("b"));
    let a = app(&w, &w.tokens[0], &a_id, &[&b_id], &a_keys);
    let b = app(&w, &w.tokens[1], &b_id, &[&a_id], &b_keys);
    let wren = w.tokens[0].as_str();
    until("they find each other", 30, || a.view().social.orbiters.reachable.contains(&b_id) && b.view().social.orbiters.reachable.contains(&a_id));

    // Wren's app shows the list kept from the last run (VRChat not read yet).
    a.update(|s| s.launcher.kept = Some(1));
    turns(&a, 1, || ());
    let (reports, reads) = (asked(&w, wren, "PUT /n4n0/messages/device"), asked(&w, wren, "GET /n4n0/messages/inbox"));
    write(&b, &a_id, "Waiting for you");
    until("Orbiters took Finch's", 10, || b.view().social.orbiters.pending.is_empty());
    write(&a, &b_id, "Typed while the list loads");
    until("not sent, with why", 10, || pending_of(&a).first().is_some_and(|(_, why)| why.as_deref().is_some_and(|t| t.contains("friends list"))));
    assert!(a.view().social.orbiters.reachable.is_empty(), "nobody is reachable on a kept list");
    turns_with_all_due(&a);
    assert_eq!((asked(&w, wren, "PUT /n4n0/messages/device"), asked(&w, wren, "GET /n4n0/messages/inbox")), (reports, reads), "no report and no inbox read on a kept list");
    assert!(texts(&a, &b_id).is_empty() && !fake.lock().unwrap().mail.is_empty(), "Finch's message waits on Orbiters");
    // VRChat answers: the list is live, the message comes in, and Retry sends the one that was not sent.
    a.update(|s| s.launcher.kept = None);
    until("it comes in", 30, || texts(&a, &b_id) == vec![(orbiters_core::social::Way::In, "Waiting for you".to_string())]);
    let op = a.view().social.orbiters.pending[0].op.clone();
    a.social_command(Command::Retry { op });
    until("sent on Retry", 30, || a.view().social.orbiters.pending.is_empty() && texts(&b, &a_id).len() == 2);

    // The gate shuts with a message queued: not sent, with why; and nothing more is asked while it is shut.
    fake.lock().unwrap().closed = true;
    a.messages_ask_gate_now();
    write(&a, &b_id, "Queued as it shuts");
    until("not sent, as it is off", 30, || pending_of(&a).iter().all(|(_, why)| why.is_some()));
    assert_eq!(pending_of(&a), [("Queued as it shuts".to_string(), Some(orbiters_i18n::tr("Orbiters messages are off right now.").to_string()))]);
    // (What that turn had begun is over.)
    turns(&a, 1, || ());
    let before = (asked(&w, wren, "PUT /n4n0/messages/device"), asked(&w, wren, "GET /n4n0/messages/inbox"), asked(&w, wren, "GET /n4n0/messages/events"), asked(&w, wren, "POST /n4n0/messages"));
    // Written while it is shut: kept at once, not sent.
    write(&a, &b_id, "Written while shut");
    until("kept, not sent", 5, || pending_of(&a).len() == 2 && pending_of(&a).iter().all(|(_, why)| why.is_some()));
    turns_with_all_due(&a);
    let after = (asked(&w, wren, "PUT /n4n0/messages/device"), asked(&w, wren, "GET /n4n0/messages/inbox"), asked(&w, wren, "GET /n4n0/messages/events"), asked(&w, wren, "POST /n4n0/messages"));
    assert_eq!(before, after, "no report, inbox, stream or send while Orbiters says it does not carry them");
    for op in a.view().social.orbiters.pending.iter().map(|p| p.op.clone()).collect::<Vec<_>>() {
        a.social_command(Command::Discard { op });
    }
    until("discarded", 5, || a.view().social.orbiters.pending.is_empty());

    // Open again; signed out with one on its way: kept, not sent, with why.
    fake.lock().unwrap().closed = false;
    a.messages_ask_gate_now();
    until("open again", 30, || a.view().social.orbiters.reachable.contains(&b_id));
    fake.lock().unwrap().down = true;
    a.messages_queue_for_tests(&a_id, crate::parts::social::Pending { op: crate::controller::social_seal::new_op(), to: b_id.clone(), text: "As I sign out".into(), at: 0, failed: None });
    a.messages_leave(None);
    assert_eq!(pending_of(&a), vec![("As I sign out".to_string(), Some(orbiters_i18n::tr("Sign in to Orbiters to send it.").to_string()))]);
    for ctl in [&a, &b] {
        stop(ctl);
    }
    forget_logs(&w.ids);
}

/// Messages are turned off on Orbiters while this app is in the middle of a turn, past its question whether they are on: what was on its way
/// says that they are off, not that Orbiters could not be reached (its report refused) or did not take it (the message itself).
#[test]
fn a_message_that_meets_the_gate_as_it_shuts_says_they_are_off() {
    for at in ["PUT /n4n0/messages/device", "POST /n4n0/messages"] {
        let w = world(false);
        let fake = w.fake.clone().unwrap();
        let [a_id, b_id, _] = w.ids.clone();
        forget_logs(&w.ids);
        let (a_keys, b_keys) = (Scratch::new("a"), Scratch::new("b"));
        let a = app_by_hand(&w, &w.tokens[0], &a_id, &[&b_id], &a_keys, true);
        let b = app_by_hand(&w, &w.tokens[1], &b_id, &[&a_id], &b_keys, true);
        // (Each goes alone first, then with its friends; then they know of each other.)
        for _ in 0..3 {
            for ctl in [&a, &b] {
                ctl.messages_due_now();
                ctl.messages_tick();
            }
        }
        assert!(a.view().social.orbiters.reachable.contains(&b_id));
        fake.lock().unwrap().shuts_at = Some(at);
        a.messages_due_now();
        write(&a, &b_id, "As it shuts");
        assert_eq!(pending_of(&a), [("As it shuts".to_string(), None)], "on its way");
        a.messages_tick();
        assert_eq!(pending_of(&a), [("As it shuts".to_string(), Some(orbiters_i18n::tr("Orbiters messages are off right now.").to_string()))], "{at}");
        assert!(!a.view().social.orbiters.open, "{at}");
        // On again: Retry sends it.
        (fake.lock().unwrap().shuts_at, fake.lock().unwrap().closed) = (None, false);
        a.messages_ask_gate_now();
        a.messages_due_now();
        a.messages_tick();
        a.social_command(Command::Retry { op: a.view().social.orbiters.pending[0].op.clone() });
        a.messages_due_now();
        a.messages_tick();
        assert!(pending_of(&a).is_empty() && !fake.lock().unwrap().mail.is_empty(), "{at}");
        for ctl in [&a, &b] {
            ctl.quitting.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        forget_logs(&w.ids);
    }
}

/// Review 1204 #8: the member switches to another VRChat account while Orbiters fails: its report is tried again after
/// longer and longer pauses (never at every turn), and nothing of the first account's inbox runs meanwhile.
#[test]
fn a_report_that_keeps_failing_is_tried_again_after_longer_pauses() {
    let w = world(false);
    let fake = w.fake.clone().unwrap();
    let [a_id, b_id, c_id] = w.ids.clone();
    forget_logs(&w.ids);
    let (a_keys, b_keys) = (Scratch::new("a"), Scratch::new("b"));
    let a = app(&w, &w.tokens[0], &a_id, &[&b_id], &a_keys);
    let b = app(&w, &w.tokens[1], &b_id, &[&a_id], &b_keys);
    let wren = w.tokens[0].as_str();
    until("they find each other", 30, || a.view().social.orbiters.reachable.contains(&b_id));
    let (began, reports) = (Instant::now(), asked(&w, wren, "PUT /n4n0/messages/device"));
    fake.lock().unwrap().down = true;
    // Wren's app now plays another account.
    a.update(|s| {
        s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: c_id.clone(), name: "Sample".into() };
        let mut social = (*s.social).clone();
        social.account = Some(c_id.clone());
        s.social.set(social);
    });
    turns(&a, 1, || ());
    let reads = asked(&w, wren, "GET /n4n0/messages/inbox");
    turns(&a, 10, || ());
    let tries = asked(&w, wren, "PUT /n4n0/messages/device") - reports;
    // At most the tries whose pauses are over by now (one, unless the computer was busy for seconds) and one of the first account's
    // that was due just then, against one at every turn.
    let mut over = Duration::ZERO;
    let allowed = 2 + (1..=20).take_while(|n| { over += report_pause(*n); over <= began.elapsed() }).count();
    assert!((1..=allowed).contains(&tries), "{tries} reports in ten turns, {allowed} at most");
    // Each failure in a row makes the pause twice as long: 3 s here, 60 s doubling to 10 min in the app.
    let failed = a.messages_report_failures();
    assert!(failed >= 1);
    a.messages_due_now();
    until("another that fails", 30, || a.messages_report_failures() > failed);
    assert_eq!([1, 2, 3, 4, 5, 40].map(|n| report_pause(n).as_secs()), [3, 6, 12, 24, 24, 24]);
    turns_with_all_due(&a);
    assert_eq!(asked(&w, wren, "GET /n4n0/messages/inbox"), reads, "the first account's inbox is not read meanwhile");
    for ctl in [&a, &b] {
        stop(ctl);
    }
    forget_logs(&w.ids);
}

fn early_hashes(w: &World) -> Vec<String> {
    w.fake.as_ref().unwrap().lock().unwrap().early_hashes.clone()
}

/// Astra 1214 SOC-01: an account Orbiters does not take as a proven link never gets its friends' hashes sent, on the
/// messages route; once linked, the list follows the report that confirmed it.
#[test]
fn no_friend_hash_leaves_before_orbiters_takes_the_account_as_linked() {
    let w = world(false);
    let fake = w.fake.clone().unwrap();
    let [a_id, b_id, _] = w.ids.clone();
    forget_logs(&w.ids);
    fake.lock().unwrap().unlinked.insert(a_id.clone());
    let a_keys = Scratch::new("a");
    let a = app(&w, &w.tokens[0], &a_id, &[&b_id], &a_keys);
    let wren = w.tokens[0].as_str();
    until("refused at least twice", 30, || asked(&w, wren, "PUT /n4n0/messages/device") >= 2);
    assert!(early_hashes(&w).is_empty(), "hashes sent before the link was confirmed: {:?}", early_hashes(&w));
    assert!(a.view().social.orbiters.problem.is_some(), "the reason is shown");
    // Linked now: the account is taken alone, then its list follows.
    fake.lock().unwrap().unlinked.clear();
    until("the list reaches Orbiters", 30, || fake.lock().unwrap().hashes_of(&a_id) == 1);
    assert!(early_hashes(&w).is_empty(), "{:?}", early_hashes(&w));
    stop(&a);
    forget_logs(&w.ids);
}

/// The list of linked accounts as Orbiters would answer it: `account`, proven or only claimed.
fn linked(ctl: &Shared, account: &str, proven: bool) {
    let account = orbiters_core::vrchat_links::Linked { vrchat_id: account.to_string(), proven, ..Default::default() };
    ctl.update(|s| s.vrchat_link = crate::parts::vrchat_link::Status { read: true, open: true, max: 5, accounts: vec![account], ..Default::default() });
}

/// Batch 1297, with messages on and with "Want to play with you" alone: an account the list of linked accounts does not show as
/// proven is never named to Orbiters, whatever is due and whoever comes to its friends list, and the reason is shown; its link proven,
/// it is reported at once; its link gone, the app's registration is removed once and nothing more goes.
#[test]
fn an_account_without_a_proven_link_is_never_named_and_a_link_made_is_reported_at_once() {
    for (messages_off, device) in [(false, "/n4n0/messages/device"), (true, "/n4n0/play-intents/device")] {
        let w = world(false);
        let fake = w.fake.clone().unwrap();
        let [a_id, b_id, c_id] = w.ids.clone();
        forget_logs(&w.ids);
        fake.lock().unwrap().messages_off = messages_off;
        let a_keys = Scratch::new("a");
        let friend = |id: &str| orbiters_core::launcher::Friend { id: id.to_string(), name: "Sample".into(), ..Default::default() };
        // The list says nothing yet (its first read is under way) as the thread starts.
        let a = Controller::new(Settings::default());
        a.messages_for_tests(w.api.clone(), &w.tokens[0], a_keys.0.clone());
        a.update(|s| {
            s.vrchat_link = Default::default();
            s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: a_id.clone(), name: "Sample".into() };
            s.launcher.friends = vec![friend(&b_id)];
            let mut social = (*s.social).clone();
            social.account = Some(a_id.clone());
            s.social.set(social);
        });
        a.start_social_messages();
        let wren = w.tokens[0].as_str();
        let named = || fake.lock().unwrap().seen.iter().filter(|b| b.contains(&a_id)).count();
        let reports = || asked(&w, wren, &format!("PUT {device}"));
        until("the gate was asked", 30, || asked(&w, wren, "GET /n4n0/messages") >= 1);
        turns_with_all_due(&a);
        assert_eq!(named(), 0, "the list is not read yet");
        assert_eq!(a.view().social.orbiters.problem, None, "nothing is known against it");
        // Claimed only.
        linked(&a, &a_id, false);
        turns_with_all_due(&a);
        a.update(|s| s.launcher.friends = vec![friend(&b_id), friend(&c_id)]);
        turns_with_all_due(&a);
        assert_eq!((named(), reports()), (0, 0), "never named, whoever comes");
        assert_eq!(a.view().social.orbiters.problem.is_some(), !messages_off, "the reason is shown where messages are on");
        assert!(!a.view().social.play_intents.open);
        // Proven: at once, then the friends.
        linked(&a, &a_id, true);
        until("the list reaches Orbiters", 10, || fake.lock().unwrap().hashes_of(&a_id) == 2);
        until("open", 10, || a.view().social.play_intents.open && a.view().social.orbiters.problem.is_none());
        assert!(early_hashes(&w).is_empty(), "{:?}", early_hashes(&w));
        // The link went.
        linked(&a, &a_id, false);
        let gone = || asked(&w, wren, "DELETE /n4n0/play-intents/device") + if messages_off { 0 } else { asked(&w, wren, "DELETE /n4n0/messages/device") };
        until("removed", 10, || gone() == 1);
        turns(&a, 1, || ());
        let before = (named(), reports());
        turns_with_all_due(&a);
        assert_eq!((named(), reports(), gone()), (before.0, before.1, 1), "nothing more of it, and removed once");
        assert_eq!(fake.lock().unwrap().hashes_of(&a_id), 0);
        // Batch 1329: where Orbiters says a claim is enough for "Want to play with you", the same claimed account is reported, its friends after.
        a.update(|s| s.vrchat_link.friends_on_claim = true);
        until("the claimed account's list reaches Orbiters", 10, || fake.lock().unwrap().hashes_of(&a_id) == 2);
        until("open for a claim", 10, || a.view().social.play_intents.open && a.view().social.orbiters.problem.is_none());
        assert!(early_hashes(&w).is_empty(), "{:?}", early_hashes(&w));
        // Turned off on the server: nothing more of it, and what was registered is removed.
        a.update(|s| s.vrchat_link.friends_on_claim = false);
        until("removed again", 10, || gone() == 2);
        assert_eq!(fake.lock().unwrap().hashes_of(&a_id), 0);
        stop(&a);
        forget_logs(&w.ids);
    }
}

/// Batch 1297: the list of linked accounts not known, Orbiters' refusal is taken for its time, not for ten minutes or until the next
/// change of the friends list; another account is asked for at once.
#[test]
fn a_refused_account_waits_whoever_comes_to_its_friends_list() {
    let w = world(false);
    let fake = w.fake.clone().unwrap();
    let [a_id, b_id, c_id] = w.ids.clone();
    forget_logs(&w.ids);
    fake.lock().unwrap().unlinked.insert(a_id.clone());
    let a_keys = Scratch::new("a");
    let a = app(&w, &w.tokens[0], &a_id, &[], &a_keys);
    let wren = w.tokens[0].as_str();
    let reports = || asked(&w, wren, "PUT /n4n0/messages/device");
    until("refused", 30, || reports() >= 1);
    let (began, before) = (Instant::now(), reports());
    for n in 0..6 {
        a.update(|s| s.launcher.friends.push(orbiters_core::launcher::Friend { id: made_up_id(), name: format!("Sample {n}"), ..Default::default() }));
        turns_with_all_due(&a);
    }
    let allowed = 1 + (began.elapsed().as_secs() / UNLINKED_EVERY.as_secs()) as usize;
    assert!(reports() - before <= allowed, "{} reports in {:?}, {allowed} at most", reports() - before, began.elapsed());
    a.update(|s| {
        s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: c_id.clone(), name: "Sample".into() };
        s.launcher.friends = vec![orbiters_core::launcher::Friend { id: b_id.clone(), name: "Sample".into(), ..Default::default() }];
        let mut social = (*s.social).clone();
        social.account = Some(c_id.clone());
        s.social.set(social);
    });
    until("the other account", 10, || fake.lock().unwrap().hashes_of(&c_id) == 1);
    assert!(early_hashes(&w).is_empty(), "{:?}", early_hashes(&w));
    stop(&a);
    forget_logs(&w.ids);
}

/// Astra 1214 SOC-01 and SOC-06 with messages off on the server: a gate that does not answer starts nothing; Orbiters'
/// "off" goes to "Want to play with you" alone, which sends no hashes for an unlinked account, opens once it is linked
/// later, and is removed again at sign-out.
#[test]
fn want_to_play_alone_waits_for_the_link_reopens_after_it_and_leaves_at_sign_out() {
    let w = world(false);
    let fake = w.fake.clone().unwrap();
    let [a_id, b_id, _] = w.ids.clone();
    forget_logs(&w.ids);
    {
        let mut f = fake.lock().unwrap();
        f.gate_down = true;
        f.unlinked.insert(a_id.clone());
    }
    let a_keys = Scratch::new("a");
    let a = app(&w, &w.tokens[0], &a_id, &[&b_id], &a_keys);
    let wren = w.tokens[0].as_str();
    until("the gate was asked", 30, || asked(&w, wren, "GET /n4n0/messages") >= 1);
    turns_with_all_due(&a);
    assert_eq!(asked(&w, wren, "PUT /n4n0/play-intents/device"), 0, "an unanswered gate is not \"off\"");
    // Orbiters says messages are off: "Want to play with you" alone, refused for this account.
    {
        let mut f = fake.lock().unwrap();
        f.gate_down = false;
        f.messages_off = true;
    }
    a.messages_ask_gate_now();
    until("refused", 30, || asked(&w, wren, "PUT /n4n0/play-intents/device") >= 1);
    // Linked later: asked again when due (4 s in tests), and it opens.
    fake.lock().unwrap().unlinked.clear();
    until("open after the link", 30, || a.view().social.play_intents.open);
    until("the list reaches Orbiters", 30, || fake.lock().unwrap().hashes_of(&a_id) == 1);
    assert!(early_hashes(&w).is_empty(), "{:?}", early_hashes(&w));
    // Signed out: the app is removed through the route it registered on.
    a.messages_leave(None);
    until("removed", 10, || asked(&w, wren, "DELETE /n4n0/play-intents/device") == 1);
    stop(&a);
    forget_logs(&w.ids);
}
