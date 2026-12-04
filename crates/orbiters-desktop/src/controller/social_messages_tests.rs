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

use super::social_messages::tests::{serve_fake, Fake};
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

/// One app: a controller playing `account` with `friends`, signed in to the test's Orbiters with `token`, its key in `keys`.
fn app(w: &World, token: &str, account: &str, friends: &[&str], keys: &Scratch) -> Shared {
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
    ctl.start_social_messages();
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
    // Until Finch's app reports, nobody can be written to.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(a.view().social.orbiters.open, "Orbiters carries them for this member");
    assert!(a.view().social.orbiters.reachable.is_empty());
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
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(texts(&b2, &a_id).len(), 3, "a muted friend's message is not kept");
    if let Some(fake) = &w.fake {
        until("nothing waits on Orbiters", 10, || fake.lock().unwrap().mail.is_empty());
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

/// The same against a real backend of the test's own (`ORBITERS_MESSAGES_E2E`): run by hand.
#[test]
#[ignore]
fn two_apps_write_to_each_other_through_a_real_orbiters() {
    run(true);
}
