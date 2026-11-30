//! My devices v2 with two (and three) of this app's real controllers, each with its account's actor on the in-memory reference
//! server (`orbiters_sync::mem`), driven through the presses the card sends: the first device with its emailed code, a pairing
//! whose code both show (with Add pressed before Same code too), a boop put away on one put away on the other, invites shown and
//! hidden on both, the friend alerts one list with nothing written back, a start over shown and refused, a change kept while
//! Orbiters cannot be reached and sent after a restart, nothing sent under another account, and a press on an older view refused.

use super::*;
use orbiters_core::launcher::{Boop, InviteKind};
use orbiters_core::settings::Settings;
use orbiters_n4n0_core::watches::When;
use orbiters_sync::mem::MemServer;
use std::sync::atomic::{AtomicBool, Ordering};

const MEMBER: u64 = 5;
const ACCOUNT: &str = "usr_00000000-0000-4000-8000-000000000001";

fn ctx() -> Ctx {
    Ctx { env: "production".into(), member: MEMBER }
}

fn controller() -> Shared {
    let mut settings = Settings::default();
    settings.devices.sync = true;
    let ctl = Controller::new(settings);
    ctl.update(|s| {
        s.launcher.source = Source::SignedIn { user_id: ACCOUNT.into(), name: "Pebble".into() };
        s.account.member = Some(format!("production/{MEMBER}"));
    });
    // (The controllers of this process share one settings folder: the kept lists count as read, never read from it.)
    ctl.friend_watch_loaded_for_tests();
    ctl
}

/// A connection to the reference server that can be cut (Orbiters unreachable).
struct Flaky {
    conn: orbiters_sync::mem::Conn,
    down: Arc<AtomicBool>,
}

macro_rules! up {
    ($self:ident, $call:expr) => {{
        if $self.down.load(Ordering::SeqCst) {
            return Err(Fail::Unreachable);
        }
        $call
    }};
}

impl Server for Flaky {
    fn log(&mut self, after: Option<u64>) -> Result<orbiters_sync::server::LogView, Fail> {
        up!(self, self.conn.log(after))
    }
    fn append(&mut self, e: &[orbiters_sync::log::Entry], v: &[orbiters_sync::wire::Envelope], p: Option<&[u8; 16]>) -> Result<(), Fail> {
        up!(self, self.conn.append(e, v, p))
    }
    fn genesis(&mut self, e: &orbiters_sync::log::Entry, v: &orbiters_sync::wire::Envelope, op: GrantOp, code: &str) -> Result<(), Fail> {
        up!(self, self.conn.genesis(e, v, op, code))
    }
    fn request_code(&mut self, op: GrantOp) -> Result<(), Fail> {
        up!(self, self.conn.request_code(op))
    }
    fn answer_reset(&mut self, accept: bool, g: &[u8; 32], sig: &[u8; 64]) -> Result<(), Fail> {
        up!(self, self.conn.answer_reset(accept, g, sig))
    }
    fn envelopes(&mut self) -> Result<Vec<orbiters_sync::wire::Envelope>, Fail> {
        up!(self, self.conn.envelopes())
    }
    fn items(&mut self, after: u64) -> Result<orbiters_sync::server::Page, Fail> {
        up!(self, self.conn.items(after))
    }
    fn put(&mut self, expected: u64, item: &orbiters_sync::wire::Item, op: &str, seq: u64) -> Result<orbiters_sync::server::Put, Fail> {
        up!(self, self.conn.put(expected, item, op, seq))
    }
    fn pairing_open(&mut self, name: &str, platform: &str) -> Result<Session, Fail> {
        up!(self, self.conn.pairing_open(name, platform))
    }
    fn pairings(&mut self) -> Result<Vec<Session>, Fail> {
        up!(self, self.conn.pairings())
    }
    fn pairing_step(&mut self, sid: &[u8; 16], step: orbiters_sync::server::Step) -> Result<(), Fail> {
        up!(self, self.conn.pairing_step(sid, step))
    }
}

impl Link for Flaky {
    fn capable(&mut self) -> Result<bool, Fail> {
        up!(self, Ok(true))
    }
    fn session(&self) -> Option<String> {
        None
    }
}

/// One controller with its actor (not on a thread: the test pumps it) and its messages.
struct Dev {
    ctl: Shared,
    actor: Actor,
    rx: mpsc::Receiver<Msg>,
    down: Arc<AtomicBool>,
}

impl Dev {
    fn new(srv: &MemServer) -> Self {
        // The reference server's clock: real time (lifetimes are judged by it).
        if srv.0.lock().unwrap().now == 0 {
            srv.set_now(super::super::unix_ms());
        }
        let ctl = controller();
        let down = Arc::new(AtomicBool::new(false));
        let (srv2, down2) = (srv.clone(), down.clone());
        let make: MakeLink = Box::new(move |key: &DeviceKey| Box::new(Flaky { conn: srv2.conn(&ctx(), key.id()), down: down2.clone() }) as Box<dyn Link>);
        let (actor, rx) = ctl.devices_actor_for_tests(make);
        Dev { ctl, actor, rx, down }
    }

    /// What was sent to the actor, then one turn.
    fn pump(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            assert!(self.actor.handle(msg));
        }
        self.actor.turn();
    }

    fn press(&mut self, action: Action) {
        self.pump();
        self.actor.act(action);
        self.pump();
    }

    fn status(&self) -> Status {
        self.ctl.view().devices.clone()
    }
}

/// `a` becomes the member's first device with the code "emailed" to it.
fn first(srv: &MemServer) -> Dev {
    let mut a = Dev::new(srv);
    a.pump();
    assert_eq!(a.status().state, State::NoLog);
    a.press(Action::RequestCode(CodeOp::Genesis));
    assert_eq!(a.status().code_for, Some(CodeOp::Genesis));
    let code = srv.code(&ctx(), GrantOp::Genesis, &a.actor.engine.id()).expect("a code was sent");
    a.press(Action::EnterCode(CodeOp::Genesis, code));
    assert_eq!(a.status().state, State::Member);
    assert_eq!(a.status().code_for, None);
    a
}

/// `n` joins through `a`: Ask to join, Compare codes, the same code on both, Same code and Add (in either order).
fn join(a: &mut Dev, n: &mut Dev, add_first: bool) {
    n.pump();
    assert_eq!(n.status().state, State::Outside);
    n.press(Action::Join);
    a.pump();
    let request = a.status().requests.into_iter().find(|r| r.id == n.actor.engine.id().to_string()).expect("the request shows on the member");
    assert_eq!(request.code, None);
    a.press(Action::Compare(request.sid.clone()));
    for _ in 0..2 {
        n.pump();
        a.pump();
    }
    let theirs = a.status().requests.into_iter().find(|r| r.sid == request.sid).unwrap().code.expect("compared");
    let mine = n.status().joining.unwrap().code.expect("compared");
    assert_eq!(mine, theirs, "both devices show the same code");
    // The presses carry the pairing and the code they were shown (F11).
    let add = Action::Add { sid: request.sid.clone(), code: theirs.clone() };
    let same = Action::SameCode { sid: n.status().joining.unwrap().sid, code: mine.clone() };
    if add_first {
        a.press(add);
        assert_ne!(n.status().state, State::Member, "nothing exists before the new device confirmed");
        n.press(same);
    } else {
        n.press(same);
        a.press(add);
    }
    a.pump();
    n.pump();
    assert_eq!(n.status().state, State::Member);
    a.pump();
    assert!(a.status().devices.iter().any(|d| d.id == n.actor.engine.id().to_string()));
}

fn two(srv: &MemServer) -> (Dev, Dev) {
    let mut a = first(srv);
    let mut b = Dev::new(srv);
    join(&mut a, &mut b, false);
    (a, b)
}

fn invite(id: &str) -> Invite {
    Invite { id: id.into(), kind: InviteKind::Invite, from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), place: None, message: "come".into(), received_at: 100 }
}

#[test]
fn a_new_device_joins_after_both_confirm_the_same_code_in_either_order() {
    let srv = MemServer::default();
    let (mut a, b) = two(&srv);
    let mut c = Dev::new(&srv);
    join(&mut a, &mut c, true);
    // Each shows the other devices by the names they publish.
    let mut b = b;
    b.pump();
    a.pump();
    let names: Vec<String> = b.status().devices.iter().map(|d| d.name.clone()).collect();
    assert_eq!(names.len(), 2);
    assert!(names.iter().all(|n| n.len() > 6), "names, not ids: {names:?}");
}

#[test]
fn a_boop_put_away_on_one_device_is_put_away_on_the_other_and_the_server_sees_neither_id_nor_content() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let boop = Boop { id: "bp_1".into(), from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), emoji: None, received_at: 100 };
    b.ctl.update(|s| s.launcher.boops = vec![boop.clone()]);
    a.ctl.devices_dismissed("bp_1");
    a.pump();
    b.pump();
    assert!(b.ctl.view().launcher.boops.is_empty());
    for item in srv.stored(&ctx()) {
        let raw = serde_json::to_string(&item).unwrap();
        assert!(!raw.contains("bp_1") && !raw.contains("boop"), "{raw}");
    }
}

#[test]
fn an_invite_received_on_one_shows_on_the_other_and_a_hide_on_either_hides_it_on_both() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    a.ctl.update(|s| s.launcher.invites = vec![invite("not_1")]);
    a.pump();
    b.pump();
    assert_eq!(b.ctl.view().launcher.invites.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["not_1"]);
    // Received on the other device too (VRChat listed it there): nothing new is written.
    let stored = srv.stored(&ctx()).len();
    let mut before = (*b.ctl.view()).clone();
    before.launcher.invites.clear();
    b.ctl.devices_observe(&before, &b.ctl.view());
    b.pump();
    assert_eq!(srv.stored(&ctx()).len(), stored);
    // Hidden on the laptop, where VRChat had no session: gone from the PC's list, and kept there as a hide to do at VRChat.
    b.ctl.update(|s| s.launcher.invites.clear());
    b.ctl.devices_invite_hidden("not_1", false);
    b.pump();
    a.pump();
    assert!(a.ctl.view().launcher.invites.is_empty());
    assert_eq!(a.actor.intents.locked().iter().map(|i| i.invite.as_str()).collect::<Vec<_>>(), ["not_1"]);
    // The hide carried the VRChat account it was made under, taken where it happened (F12).
    let record = a.actor.engine.record("invite", "not_1").cloned().unwrap();
    assert!(record.deleted);
    assert_eq!(record.body["account"], ACCOUNT);
}

#[test]
fn the_friend_alerts_are_one_list_and_nothing_is_written_back() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let watch = Watch { id: 7, account: ACCOUNT.into(), friend: "usr_friend".into(), name: "Moss".into(), when: When::JoinMe, every: false, made_at: 1_700_000_000, armed: true, fired: 0 };
    a.ctl.update(|s| s.friend_watch.watches = vec![watch.clone()]);
    a.ctl.devices_watches(&[watch.clone()]);
    a.pump();
    b.pump();
    let theirs = b.ctl.view().friend_watch.watches.clone();
    assert_eq!(theirs.len(), 1);
    assert_eq!((theirs[0].friend.as_str(), theirs[0].when, theirs[0].armed), ("usr_friend", When::JoinMe, true));
    // Applying it wrote nothing back.
    let accepted = srv.0.lock().unwrap().accepted.len();
    b.pump();
    a.pump();
    assert_eq!(srv.0.lock().unwrap().accepted.len(), accepted);
    // It fired once on the laptop (disarmed there): disarmed on the PC too, under the PC's own number.
    let mut fired = theirs[0].clone();
    fired.armed = false;
    fired.fired = 1;
    b.ctl.update(|s| s.friend_watch.watches = vec![fired.clone()]);
    b.ctl.devices_watches(&[fired]);
    b.pump();
    a.pump();
    let mine = a.ctl.view().friend_watch.watches.clone();
    assert_eq!((mine[0].id, mine[0].armed, mine[0].fired), (7, false, 1));
    // Stopped on the PC: gone on the laptop.
    a.ctl.update(|s| s.friend_watch.watches.clear());
    a.ctl.devices_watches(&[]);
    a.pump();
    b.pump();
    assert!(b.ctl.view().friend_watch.watches.is_empty());
}

#[test]
fn a_start_over_from_another_device_is_shown_with_its_answer_and_this_was_not_me_cancels_it() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let mut x = Dev::new(&srv);
    x.pump();
    assert_eq!(x.status().state, State::Outside);
    x.press(Action::RequestCode(CodeOp::Reset));
    let code = srv.code(&ctx(), GrantOp::Reset, &x.actor.engine.id()).unwrap();
    x.press(Action::EnterCode(CodeOp::Reset, code));
    a.pump();
    b.pump();
    let reset = a.status().reset.expect("shown on every member");
    assert!(!reset.own);
    assert!(b.status().reset.is_some());
    let shown = x.status().reset.map(|r| r.own);
    assert_ne!(shown, Some(false), "not shown to the asking device as someone else's");
    // An answer names the request it was shown: another one is refused (F11).
    a.press(Action::AnswerReset { accept: true, genesis: orbiters_sync::ids::b64u(&[7; 32]) });
    assert!(a.status().reset.is_some(), "a request not shown is not answered");
    a.press(Action::AnswerReset { accept: false, genesis: reset.genesis.clone() });
    b.pump();
    assert_eq!(b.status().reset, None);
    x.pump();
    assert_ne!(x.status().state, State::Member);
}

#[test]
fn a_change_made_while_orbiters_is_unreachable_is_kept_and_sent_after_a_restart() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let boop = Boop { id: "bp_9".into(), from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), emoji: None, received_at: 100 };
    b.ctl.update(|s| s.launcher.boops = vec![boop]);
    a.down.store(true, Ordering::SeqCst);
    a.ctl.devices_dismissed("bp_9");
    a.pump();
    assert_eq!(a.status().not_synced, 1, "kept, and said not synced yet");
    // The process ends: only the kept file survives (its contents, as written).
    let file = File { account: a.actor.account.clone(), key: b64(a.actor.engine.key().to_bytes().as_ref()), state: a.actor.engine.st.clone(), intents: a.actor.intents.locked().clone() };
    let file: File = serde_json::from_str(&serde_json::to_string(&file).unwrap()).unwrap();
    let down = a.down.clone();
    let srv2 = srv.clone();
    let make: MakeLink = Box::new(move |key: &DeviceKey| Box::new(Flaky { conn: srv2.conn(&ctx(), key.id()), down: down.clone() }) as Box<dyn Link>);
    let generation = a.actor.generation;
    a.actor = Actor::new(a.ctl.clone(), a.actor.account.clone(), ctx(), generation, make, Some(file), Arc::new(Mutex::new(None)));
    a.down.store(false, Ordering::SeqCst);
    a.pump();
    assert_eq!(a.status().not_synced, 0);
    b.pump();
    assert!(b.ctl.view().launcher.boops.is_empty());
}

#[test]
fn nothing_noted_under_another_account_reaches_this_accounts_actor() {
    let srv = MemServer::default();
    let (mut a, _b) = two(&srv);
    a.ctl.update(|s| s.account.member = Some(format!("production/{}", MEMBER + 1)));
    a.ctl.devices_dismissed("bp_2");
    assert!(a.rx.try_recv().is_err(), "not sent to the actor of account {MEMBER}");
    a.pump();
    assert_eq!(a.status().not_synced, 0);
}

#[test]
fn a_press_made_on_an_older_view_is_refused() {
    let srv = MemServer::default();
    let a = first(&srv);
    let generation = a.status().generation;
    a.ctl.devices_command(Command { generation: generation + 7, action: Action::Leave });
    assert!(a.rx.try_recv().is_err());
    a.ctl.devices_command(Command { generation, action: Action::Retry });
    assert!(matches!(a.rx.try_recv(), Ok(Msg::Act(Action::Retry))));
}

#[test]
fn a_removed_device_says_so_and_starts_again_with_a_new_key() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let old = b.actor.engine.id();
    a.press(Action::Remove(old.to_string()));
    b.pump();
    assert_eq!(b.status().state, State::Removed);
    b.press(Action::Forget);
    assert_ne!(b.actor.engine.id(), old, "a removed key is never used again");
    assert_eq!(b.status().state, State::Outside);
    join(&mut a, &mut b, false);
}

#[test]
fn an_actor_that_is_not_the_current_one_any_more_changes_nothing_outside_itself() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let boop = Boop { id: "bp_7".into(), from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), emoji: None, received_at: 100 };
    b.ctl.update(|s| s.launcher.boops = vec![boop]);
    a.ctl.devices_dismissed("bp_7");
    a.pump();
    // b's account was switched meanwhile (another actor is current): b's old actor reads the change but applies nothing; the
    // effect waits in its state for the actor that comes next (F04, F06).
    let generation = b.actor.generation;
    b.ctl.devices.locked().actor.as_mut().unwrap().generation = generation + 1;
    b.pump();
    assert_eq!(b.ctl.view().launcher.boops.len(), 1, "nothing applied by a stale actor");
    assert!(!b.actor.engine.effects().is_empty(), "kept for the next one");
    // Its successor (same account, same file) delivers it.
    b.ctl.devices.locked().actor.as_mut().unwrap().generation = generation;
    b.pump();
    assert!(b.ctl.view().launcher.boops.is_empty());
    assert!(b.actor.engine.effects().is_empty());
}

/// The direct link (stream L) on these devices: `devices_link_tests.rs`.
#[path = "devices_link_tests.rs"]
mod link;
