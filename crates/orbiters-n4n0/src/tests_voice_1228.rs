//! Batch 1228 N3, a user: "it's hard to tell when it's listening or not and tends to turn itself on when not intended, ending up
//! wasting several usages on just regular speaking to others". Each test is what a person who plays and talks to the people
//! around them does, at human pace, and what reaches Orbiters' assistant (the stand-in server's requests: one is a usage).

use super::*;
use crate::runtime::Source;

/// Signed in, the speech models installed, VRChat running: N4N0 can listen. Its server answers each request with `answer`.
fn listening_ready() -> (Arc<TestHost>, Shared, FakeWorkerState, Arc<Mutex<Vec<Value>>>) {
    let (t, n, d) = n4n0_on(Settings::default(), Arc::new(Watcher::new(|| Box::new(NoMedia))));
    *d.ears.allowed.lock().unwrap() = true;
    let answer = format!("{}{}", delta("Sure."), done(json!([]), json!([])));
    let (base, bodies) = orbiters(vec![answer.clone(), answer.clone(), answer]);
    t.sign_in(base, "test");
    t.scene(|s| s.vrchat = true);
    n.n4n0.lock().unwrap().voice.installed = true;
    n.publish();
    n.voice_follow();
    let worker = d.ears.workers.lock().unwrap().first().cloned().expect("the ears run while VRChat does");
    (t, n, worker, bodies)
}

/// The listen N4N0 asked the worker for last: its number, and whether it is held (a Talk button).
fn last_listen(worker: &FakeWorkerState) -> Option<(u64, bool)> {
    worker.commands().iter().rev().find_map(|c| match c {
        VoiceCommand::Listen { id, hold, .. } => Some((*id, *hold)),
        _ => None,
    })
}

fn listens(worker: &FakeWorkerState) -> usize {
    worker.commands().iter().filter(|c| matches!(c, VoiceCommand::Listen { .. })).count()
}

/// The worker says what it heard for listen `id`.
fn heard(worker: &FakeWorkerState, id: u64, text: &str) {
    worker.say(VoiceEvent::Finalizing { listen: id });
    worker.say(VoiceEvent::Heard { listen: id, text: text.into(), for_n4n0: true, seconds: 1.4, decode_ms: 40 });
}

/// Nothing went to the assistant, nothing shows as said to N4N0.
fn nothing_sent(t: &TestHost, bodies: &Arc<Mutex<Vec<Value>>>, why: &str) {
    std::thread::sleep(Duration::from_millis(150));
    assert!(bodies.lock().unwrap().is_empty(), "{why}: a usage spent on {:?}", bodies.lock().unwrap());
    assert!(!t.view().lines.iter().any(|l| l.who == N4n0Who::You), "{why}: shown as said to N4N0");
}

fn listening_source(n: &Shared) -> Option<Source> {
    n.n4n0.lock().unwrap().listening.map(|(s, _)| s)
}

/// N4N0's menu called up for a tile (a 3D picture's timer here), the person goes on talking to a friend: the menu's use ends
/// the listen its opening started, and what the friend heard goes nowhere. Before batch 1228 the sentence was sent.
#[test]
fn n4n0_s_menu_used_for_a_tile_sends_nothing_said_to_others() {
    let (t, n, worker, bodies) = listening_ready();
    n.menu_open(false);
    assert_eq!(listening_source(&n), Some(Source::Call), "calling N4N0 up still listens at once");
    let (id, hold) = last_listen(&worker).expect("listening");
    assert!(!hold);
    n.command(Command::Photo3DCancel);
    assert_eq!(listening_source(&n), None, "the menu was used for something else");
    assert_eq!(worker.commands().last(), Some(&VoiceCommand::Cancel), "the worker drops it");
    heard(&worker, id, "yeah I'm coming, give me a sec");
    nothing_sent(&t, &bodies, "a menu used for a tile");
    t.shutdown(&n);
}

/// The same act that called N4N0 up closes its menu, and ends its listen before anything is sent or counted.
#[test]
fn calling_n4n0_again_cancels_its_listen_before_anything_is_sent() {
    let (t, n, worker, bodies) = listening_ready();
    n.menu_open(true);
    n.menu_overlay_state(true, false);
    assert_eq!(listening_source(&n), Some(Source::Call));
    let (id, _) = last_listen(&worker).unwrap();
    n.menu_open(true);
    assert_eq!(listening_source(&n), None, "closed by the same act");
    heard(&worker, id, "no wait, I was talking to Sam");
    nothing_sent(&t, &bodies, "a call cancelled by the same act");
    t.shutdown(&n);
}

/// The menu put away any other way (pointed away, timed out, Back): its listen ends with it.
#[test]
fn the_menu_put_away_ends_its_listen_unsaid() {
    let (t, n, worker, bodies) = listening_ready();
    n.menu_open(false);
    n.menu_overlay_state(true, false);
    let (id, _) = last_listen(&worker).unwrap();
    n.menu_overlay_state(false, false);
    assert_eq!(listening_source(&n), None);
    heard(&worker, id, "haha that's so funny");
    nothing_sent(&t, &bodies, "a menu put away");
    t.shutdown(&n);
}

/// The nominal case is unchanged: called up, the person says what they want at once, and N4N0 gets it.
#[test]
fn a_call_answered_at_once_still_reaches_n4n0() {
    let (t, n, worker, bodies) = listening_ready();
    n.menu_open(false);
    let (id, _) = last_listen(&worker).unwrap();
    heard(&worker, id, "tell me something about the sea");
    status_when(&t, |s| !s.thinking && !the_answers(s).is_empty());
    assert_eq!(bodies.lock().unwrap().len(), 1, "one request, one usage");
    t.shutdown(&n);
}

/// Social opens on N4N0's conversation by default: opening Social to see friends is no request to N4N0, so it listens to
/// nothing (before batch 1228 it listened hands-free and sent every sentence said around). Asking to talk to N4N0 (its
/// Talk, N4N0 chosen) still listens by itself, as the owner asked (F24).
#[test]
fn social_opened_where_n4n0_s_conversation_was_up_listens_to_nothing() {
    let (t, n, worker, bodies) = listening_ready();
    let before = listens(&worker);
    n.command(Command::AskPage { open: true, quiet: true });
    assert_eq!(listens(&worker), before, "nothing listened to");
    assert!(n.n4n0.lock().unwrap().listening.is_none() && !t.view().voice.automatic);
    n.ask_follow();
    assert_eq!(listens(&worker), before, "and nothing arms it later");
    // The person's own Talk there listens.
    n.command(Command::AskTalk { down: true, stamp: n.stamped(), press: None });
    assert_eq!(last_listen(&worker).map(|l| l.1), Some(true), "Talk held");
    let press = n.n4n0.lock().unwrap().voice.press;
    n.command(Command::AskTalk { down: false, stamp: None, press });
    n.command(Command::AskPage { open: false, quiet: false });
    // Asked for: hands-free, as before.
    n.command(Command::AskPage { open: true, quiet: false });
    assert_eq!(listening_source(&n), Some(Source::AskAuto));
    nothing_sent(&t, &bodies, "Social opened");
    t.shutdown(&n);
}

/// Hands-free that hears nobody speak stops: it does not listen on for ever to what is said around, and Talk starts it again.
#[test]
fn hands_free_that_hears_nobody_stops_listening() {
    let (t, n, worker, bodies) = listening_ready();
    n.ask_page(true);
    let (id, _) = last_listen(&worker).unwrap();
    heard(&worker, id, "");
    n.ask_follow();
    n.publish();
    assert!(!t.view().voice.automatic, "hands-free ended");
    assert!(n.n4n0.lock().unwrap().listening.is_none());
    assert_eq!(last_listen(&worker).map(|l| l.0), Some(id), "no new listen armed");
    nothing_sent(&t, &bodies, "silence");
    t.shutdown(&n);
}

/// A hesitation, a laugh or a breath is never a request: nothing is sent, nothing is counted.
#[test]
fn a_hesitation_is_never_sent() {
    let (t, n, worker, bodies) = listening_ready();
    for nothing in ["Hmm.", "Uh…", "Haha!", "Euh"] {
        n.app_talk(true, false, n.stamped(), None);
        let (id, hold) = last_listen(&worker).unwrap();
        assert!(hold);
        let press = n.n4n0.lock().unwrap().voice.press;
        n.app_talk(false, false, None, press);
        heard(&worker, id, nothing);
        nothing_sent(&t, &bodies, nothing);
    }
    t.shutdown(&n);
}

/// The menu's own dictation button (a search) is a deliberate act: it takes over a call's listen and is not ended by the
/// menu's use that follows from it.
#[test]
fn dictation_takes_over_a_call_s_listen() {
    let (t, n, worker, _bodies) = listening_ready();
    n.menu_open(false);
    let (call, _) = last_listen(&worker).unwrap();
    n.command(Command::Dictate);
    assert_eq!(listening_source(&n), Some(Source::Touch), "the dictation's own listen");
    assert!(last_listen(&worker).unwrap().0 > call);
    t.shutdown(&n);
}
