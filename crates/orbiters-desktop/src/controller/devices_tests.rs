//! My devices v2 with two (and three) of this app's real controllers, each with its account's actor on the in-memory reference
//! server (`orbiters_sync::mem`), driven through the presses the card sends: the first device with its emailed code, a pairing
//! whose code both show (with Add pressed before Same code too), a boop put away on one put away on the other, invites shown and
//! hidden on both, the friend alerts one list with nothing written back, a start over shown and refused, a change kept while
//! Orbiters cannot be reached and sent after a restart, nothing sent under another account, and a press on an older view refused.
//!
//! Round 5 (VERIFY3-F): an account switch with two real actor threads, a file that could not be read then "Try again", the
//! gate withdrawn, a change kept across a crash before the actor saw it, a local list that could not be saved, hides at
//! VRChat with no room left, a start-up inventory that must not undo a deletion, a full mailbox, and a call back asked by a
//! device whose clock is hours off.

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
    ctl.devices.locked().manual = true;
    ctl.update(|s| {
        s.launcher.source = Source::SignedIn { user_id: ACCOUNT.into(), name: "Pebble".into() };
        s.account.member = Some(format!("production/{MEMBER}"));
    });
    // Who is signed in, as the account thread installs them (the notes are stamped with it).
    ctl.sign_in_for_test(&MEMBER.to_string());
    // (The controllers of this process share one settings folder: the kept lists count as read, never read from it.)
    ctl.friend_watch_loaded_for_tests();
    ctl
}

thread_local! {
    /// The notes file refuses to be written (a full disk), on this thread.
    pub(super) static FAIL_NOTES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The VRChat account signed in here, for the hides' rules (no VRChat session in tests).
    pub(super) static VRCHAT_NOW: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// A connection to the reference server that can be cut (Orbiters unreachable), and whose gate can be withdrawn (every
/// route answers 404 `not_found`, as the production gate does).
struct Flaky {
    conn: orbiters_sync::mem::Conn,
    down: Arc<AtomicBool>,
    gate_off: Arc<AtomicBool>,
    /// The capability check alone fails (not known).
    cap_down: Arc<AtomicBool>,
}

macro_rules! up {
    ($self:ident, $call:expr) => {{
        if $self.down.load(Ordering::SeqCst) {
            return Err(Fail::Unreachable);
        }
        if $self.gate_off.load(Ordering::SeqCst) {
            return Err(Fail::Refused("not_found".into()));
        }
        $call
    }};
}

/// The supervisor's connection in tests: the reference server, each call logged (member, what) and slowed down.
pub(super) struct Slow {
    pub(super) conn: orbiters_sync::mem::Conn,
    pub(super) delay_ms: Arc<std::sync::atomic::AtomicU64>,
    pub(super) calls: Arc<Mutex<Vec<(u64, &'static str)>>>,
    pub(super) member: u64,
}

macro_rules! slow {
    ($self:ident, $what:literal, $call:expr) => {{
        $self.calls.locked().push(($self.member, $what));
        std::thread::sleep(Duration::from_millis($self.delay_ms.load(Ordering::SeqCst)));
        $call
    }};
}

impl Server for Slow {
    fn log(&mut self, after: Option<u64>, mark: u64) -> Result<orbiters_sync::server::LogView, Fail> {
        slow!(self, "log", self.conn.log(after, mark))
    }
    fn append(&mut self, e: &[orbiters_sync::log::Entry], v: &[orbiters_sync::wire::Envelope], p: Option<&[u8; 16]>) -> Result<(), Fail> {
        slow!(self, "append", self.conn.append(e, v, p))
    }
    fn genesis(&mut self, e: &orbiters_sync::log::Entry, v: &orbiters_sync::wire::Envelope, op: GrantOp, code: &str) -> Result<(), Fail> {
        slow!(self, "genesis", self.conn.genesis(e, v, op, code))
    }
    fn request_code(&mut self, op: GrantOp) -> Result<(), Fail> {
        slow!(self, "code", self.conn.request_code(op))
    }
    fn answer_reset(&mut self, a: bool, g: &[u8; 32], sig: &[u8; 64]) -> Result<(), Fail> {
        slow!(self, "reset", self.conn.answer_reset(a, g, sig))
    }
    fn envelopes(&mut self) -> Result<Vec<orbiters_sync::wire::Envelope>, Fail> {
        slow!(self, "envelopes", self.conn.envelopes())
    }
    fn items(&mut self, after: u64) -> Result<orbiters_sync::server::Page, Fail> {
        slow!(self, "items", self.conn.items(after))
    }
    fn put(&mut self, expected: u64, item: &orbiters_sync::wire::Item, op: &str, seq: u64) -> Result<orbiters_sync::server::Put, Fail> {
        slow!(self, "put", self.conn.put(expected, item, op, seq))
    }
    fn pairing_open(&mut self, name: &str, platform: &str) -> Result<Session, Fail> {
        slow!(self, "pairing", self.conn.pairing_open(name, platform))
    }
    fn pairings(&mut self) -> Result<Vec<Session>, Fail> {
        slow!(self, "pairings", self.conn.pairings())
    }
    fn pairing_step(&mut self, sid: &[u8; 16], step: orbiters_sync::server::Step) -> Result<(), Fail> {
        slow!(self, "step", self.conn.pairing_step(sid, step))
    }
}

impl Link for Slow {
    fn capable(&mut self) -> Result<bool, Fail> {
        slow!(self, "capability", Ok(true))
    }
    fn session(&self) -> Option<String> {
        None
    }
}

impl Server for Flaky {
    fn log(&mut self, after: Option<u64>, mark: u64) -> Result<orbiters_sync::server::LogView, Fail> {
        up!(self, self.conn.log(after, mark))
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
        if self.down.load(Ordering::SeqCst) || self.cap_down.load(Ordering::SeqCst) {
            return Err(Fail::Unreachable);
        }
        Ok(!self.gate_off.load(Ordering::SeqCst))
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
    gate_off: Arc<AtomicBool>,
    cap_down: Arc<AtomicBool>,
}

impl Dev {
    fn new(srv: &MemServer) -> Self {
        // The reference server's clock: real time (lifetimes are judged by it).
        if srv.0.lock().unwrap().now == 0 {
            srv.set_now(super::super::unix_ms());
        }
        let ctl = controller();
        let (down, gate_off, cap_down) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let make = make_flaky(srv, &down, &gate_off, &cap_down);
        let (actor, rx) = ctl.devices_actor_for_tests(make);
        Dev { ctl, actor, rx, down, gate_off, cap_down }
    }

    /// The process ends (nothing in memory survives but the controller's kept notes) and a new actor starts from the file as
    /// it was written.
    fn restart(&mut self, srv: &MemServer) {
        let file = File { account: self.actor.account.clone(), key: b64(self.actor.engine.key().to_bytes().as_ref()), state: self.actor.engine.st.clone(), intents: self.actor.intents.locked().clone() };
        let file: File = serde_json::from_str(&serde_json::to_string(&file).unwrap()).unwrap();
        let make = make_flaky(srv, &self.down, &self.gate_off, &self.cap_down);
        let generation = self.actor.generation;
        let fence = self.ctl.devices.locked().actor.as_ref().unwrap().fence.clone();
        let epoch = self.ctl.identity_epoch();
        self.actor = Actor::new(self.ctl.clone(), self.actor.account.clone(), ctx(), generation, epoch, fence, make, Some(file), None, Arc::new(Mutex::new(None)));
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

fn make_flaky(srv: &MemServer, down: &Arc<AtomicBool>, gate_off: &Arc<AtomicBool>, cap_down: &Arc<AtomicBool>) -> MakeLink {
    let (srv, down, gate_off, cap_down) = (srv.clone(), down.clone(), gate_off.clone(), cap_down.clone());
    Box::new(move |key: &DeviceKey| Box::new(Flaky { conn: srv.conn(&ctx(), key.id()), down: down.clone(), gate_off: gate_off.clone(), cap_down: cap_down.clone() }) as Box<dyn Link>)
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
    Invite { id: id.into(), kind: InviteKind::Invite, from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), place: None, message: "come".into(), received_at: 100, photo: None }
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
    a.ctl.devices_dismissed("bp_1", a.ctl.devices_stamp());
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
    // Hiding at VRChat what was dismissed elsewhere is the person's choice (round 6): on here.
    a.ctl.update(|s| s.settings.devices.hide_at_vrchat = true);
    VRCHAT_NOW.with(|v| *v.borrow_mut() = Some(ACCOUNT.into()));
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
    b.ctl.devices_invite_hidden("not_1", false, Some(ACCOUNT.into()), b.ctl.devices_stamp());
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
    let watch = Watch { by: Default::default(), id: 7, account: ACCOUNT.into(), friend: "usr_friend".into(), name: "Moss".into(), when: When::JoinMe, every: false, made_at: 1_700_000_000, armed: true, fired: 0, contains: None, on: true };
    a.ctl.update(|s| s.friend_watch.watches = vec![watch.clone()]);
    a.ctl.devices_watches(&[watch.clone()], a.ctl.devices_stamp());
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
    b.ctl.devices_watches(&[fired], b.ctl.devices_stamp());
    b.pump();
    a.pump();
    let mine = a.ctl.view().friend_watch.watches.clone();
    assert_eq!((mine[0].id, mine[0].armed, mine[0].fired), (7, false, 1));
    // Stopped on the PC: gone on the laptop.
    a.ctl.update(|s| s.friend_watch.watches.clear());
    a.ctl.devices_watches(&[], a.ctl.devices_stamp());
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
    a.ctl.devices_dismissed("bp_9", a.ctl.devices_stamp());
    a.pump();
    assert_eq!(a.status().not_synced, 1, "kept, and said not synced yet");
    // The process ends: only the kept file survives (its contents, as written).
    a.restart(&srv);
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
    a.ctl.sign_in_for_test(&(MEMBER + 1).to_string());
    a.ctl.devices_dismissed("bp_2", a.ctl.devices_stamp());
    assert!(a.rx.try_recv().is_err(), "not sent to the actor of account {MEMBER}");
    assert!(a.ctl.devices_notes_of(&format!("production/{MEMBER}")).unwrap().is_empty());
    // And the actor of the account signed in before does nothing any more.
    a.pump();
    assert_eq!(a.actor.engine.st.outbox.len(), 0);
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
    a.ctl.devices_dismissed("bp_7", a.ctl.devices_stamp());
    a.pump();
    // b's account was switched meanwhile (another actor is current): b's old actor does nothing at all — no call, nothing
    // applied (F04, B1); the change waits on Orbiters for the actor that comes next.
    let generation = b.actor.generation;
    b.ctl.devices.locked().actor.as_mut().unwrap().generation = generation + 1;
    let counter = b.actor.engine.st.slots.values().map(|s| s.counter).max();
    b.pump();
    assert_eq!(b.ctl.view().launcher.boops.len(), 1, "nothing applied by a stale actor");
    assert_eq!(b.actor.engine.st.slots.values().map(|s| s.counter).max(), counter, "nothing read by a stale actor");
    // Its successor (same account, same file) delivers it.
    b.ctl.devices.locked().actor.as_mut().unwrap().generation = generation;
    b.pump();
    assert!(b.ctl.view().launcher.boops.is_empty());
    assert!(b.actor.engine.effects().is_empty());
}

fn watch(friend: &str, made_at: u64) -> Watch {
    Watch { by: Default::default(), id: 7, account: ACCOUNT.into(), friend: friend.into(), name: "Moss".into(), when: When::JoinMe, every: false, made_at, armed: true, fired: 0, contains: None, on: true }
}

/// Waits (at most 10 s) until `done` holds.
fn eventually(what: &str, done: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long for: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn test_server(srv: &MemServer, delay_ms: u64) -> TestServer {
    TestServer { srv: srv.clone(), offered: Arc::new(AtomicBool::new(true)), delay_ms: Arc::new(std::sync::atomic::AtomicU64::new(delay_ms)), calls: Default::default(), fail_read: Default::default(), read_delay_ms: Default::default(), reads: Default::default() }
}

/// B1: the supervisor's account switch with two REAL actor threads and Orbiters answering slowly. Account 5's actor is in the
/// middle of its calls when someone else signs in: it is retired — fenced, stopped and its thread ended — before anything of
/// the new account is asked, no call of it happens after, and the view is the new actor's.
#[test]
fn an_account_switch_retires_the_old_actor_before_anything_of_the_new_account_is_asked() {
    let srv = MemServer::default();
    srv.set_now(super::super::unix_ms());
    let ctl = controller();
    let t = test_server(&srv, 120);
    ctl.devices.locked().test_server = Some(t.clone());
    ctl.devices_supervise();
    let first = ctl.devices.locked().actor.as_ref().map(|h| h.account.clone()).expect("account 5's actor");
    assert_eq!(first, format!("production/{MEMBER}"));
    eventually("account 5's actor calling Orbiters", || t.calls.locked().iter().any(|(m, _)| *m == MEMBER));
    let other = MEMBER + 1;
    ctl.sign_in_for_test(&other.to_string());
    ctl.devices_supervise();
    let calls = t.calls.locked().clone();
    let asked = calls.iter().position(|(m, _)| *m == other).expect("the new account was asked");
    assert!(calls[asked..].iter().all(|(m, _)| *m != MEMBER), "a call of account 5 after the new account was asked: {calls:?}");
    let second = ctl.devices.locked().actor.as_ref().map(|h| (h.generation, h.account.clone())).expect("the new account's actor");
    assert_eq!(second.1, format!("production/{other}"));
    std::thread::sleep(Duration::from_millis(800));
    let calls = t.calls.locked().clone();
    assert!(calls[asked..].iter().all(|(m, _)| *m != MEMBER), "a call of account 5 later: {calls:?}");
    assert_eq!(ctl.view().devices.generation, second.0, "only the current actor shows");
    ctl.stop_devices();
    ctl.devices_retire();
}

/// B7: a file that could not be read (another program had it) leaves no actor registered; "Try again" starts a fresh one,
/// which reads it.
#[test]
fn a_file_that_could_not_be_read_leaves_no_actor_behind_and_try_again_starts_a_fresh_one() {
    let srv = MemServer::default();
    srv.set_now(super::super::unix_ms());
    let ctl = controller();
    let t = test_server(&srv, 0);
    t.fail_read.store(true, Ordering::SeqCst);
    ctl.devices.locked().test_server = Some(t.clone());
    ctl.devices_supervise();
    eventually("shown as unavailable", || matches!(ctl.view().devices.state, State::Unavailable(_)));
    eventually("deregistered", || ctl.devices.locked().actor.is_none());
    t.fail_read.store(false, Ordering::SeqCst);
    let generation = ctl.view().devices.generation;
    ctl.devices_command(Command { generation, action: Action::Retry });
    ctl.devices_supervise();
    eventually("a fresh actor running", || ctl.view().devices.state == State::NoLog);
    assert!(ctl.devices.locked().actor.is_some());
    ctl.stop_devices();
    ctl.devices_retire();
}

/// B5: Orbiters withdraws the offer (the gate answers 404 on every route): the actor stops at once with its direct link, and
/// applies nothing more; what this computer holds stays.
#[test]
fn a_withdrawn_gate_stops_the_actor_and_its_link_and_nothing_more_is_applied() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    b.ctl.devices.locked().start_network = true;
    b.ctl.update(|s| s.settings.devices.sync = true);
    b.pump();
    assert!(b.actor.direct.is_some(), "b's direct link runs");
    let boop = Boop { id: "bp_5".into(), from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), emoji: None, received_at: 100 };
    b.ctl.update(|s| s.launcher.boops = vec![boop]);
    b.gate_off.store(true, Ordering::SeqCst);
    a.ctl.devices_dismissed("bp_5", a.ctl.devices_stamp());
    a.pump();
    b.pump();
    assert!(b.actor.direct.is_none(), "its link stopped");
    assert!(b.ctl.devices.locked().actor.is_none(), "deregistered");
    assert_eq!(b.status().state, State::Absent);
    assert_eq!(b.status().offered, Some(false));
    assert_eq!(b.ctl.view().launcher.boops.len(), 1, "nothing applied once withdrawn");
    // A stream reconnecting, a turn: still nothing.
    b.actor.handle(Msg::Resync);
    b.actor.turn();
    assert_eq!(b.ctl.view().launcher.boops.len(), 1);
    assert!(!b.actor.engine.st.slots.is_empty(), "what it held is kept");
}

/// B3, the producer's side: a change is kept in the notes file before the hook returns, so a crash before the actor saw it
/// loses nothing; once in the engine's journal it leaves the notes.
#[test]
fn a_change_kept_before_its_actor_saw_it_survives_a_crash() {
    let _real = orbiters_test_disk::really();
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let boop = Boop { id: "bp_6".into(), from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), emoji: None, received_at: 100 };
    b.ctl.update(|s| s.launcher.boops = vec![boop]);
    a.ctl.devices_dismissed("bp_6", a.ctl.devices_stamp());
    // The process stops before the actor read its messages: what was only in memory is gone.
    while a.rx.try_recv().is_ok() {}
    a.restart(&srv);
    a.pump();
    b.pump();
    assert!(b.ctl.view().launcher.boops.is_empty(), "put away on the other device");
    assert!(a.ctl.devices_notes_of(&format!("production/{MEMBER}")).unwrap().is_empty(), "out of the notes once in the journal");
    // The disk refusing the notes: said, and kept with the next change.
    FAIL_NOTES.with(|f| f.set(true));
    a.ctl.devices_dismissed("bp_7", a.ctl.devices_stamp());
    FAIL_NOTES.with(|f| f.set(false));
    assert_eq!(a.ctl.devices.locked().unkept.len(), 1);
    a.ctl.devices_dismissed("bp_8", a.ctl.devices_stamp());
    assert_eq!(a.ctl.devices_notes_of(&format!("production/{MEMBER}")).unwrap().len(), 2);
    assert!(a.ctl.devices.locked().unkept.is_empty());
}

/// B3, the destination's side: a change from another device is acknowledged only once the local list it changes was saved.
/// A failed save leaves it waiting (shown), and the next turn saves the list — although the one in memory changed already.
#[test]
fn a_change_from_another_device_is_acknowledged_only_once_the_local_list_is_saved() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let w = watch("usr_friend", 1_700_000_000);
    a.ctl.update(|s| s.friend_watch.watches = vec![w.clone()]);
    a.ctl.devices_watches(std::slice::from_ref(&w), a.ctl.devices_stamp());
    a.pump();
    b.pump();
    assert_eq!(b.ctl.view().friend_watch.watches.len(), 1);
    a.ctl.update(|s| s.friend_watch.watches.clear());
    a.ctl.devices_watches(&[], a.ctl.devices_stamp());
    a.pump();
    super::super::friend_watch::FAIL_SAVE.with(|f| f.set(true));
    b.pump();
    super::super::friend_watch::FAIL_SAVE.with(|f| f.set(false));
    assert!(b.ctl.view().friend_watch.watches.is_empty(), "shown");
    assert!(b.status().held_back > 0, "said to wait");
    assert!(!b.actor.engine.effects().is_empty(), "not acknowledged");
    b.pump();
    assert_eq!(b.status().held_back, 0);
    assert!(b.actor.engine.effects().is_empty(), "acknowledged once saved");
}

/// B3: with no room left for hides waiting for VRChat, what other devices changed waits unapplied (and is said so) instead of
/// being acknowledged and dropped; applied once there is room.
#[test]
fn hides_with_no_room_left_wait_unapplied_and_are_applied_once_there_is_room() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let now = super::super::unix_ms();
    b.ctl.update(|s| s.settings.devices.hide_at_vrchat = true);
    VRCHAT_NOW.with(|v| *v.borrow_mut() = Some(ACCOUNT.into()));
    b.actor.intents.locked().extend((0..INTENTS_MOST).map(|i| Intent { invite: format!("old_{i}"), vrchat: ACCOUNT.into(), at: now, tried: false }));
    a.ctl.update(|s| s.launcher.invites = vec![invite("not_8")]);
    a.pump();
    b.pump();
    a.ctl.update(|s| s.launcher.invites.clear());
    a.ctl.devices_invite_hidden("not_8", false, Some(ACCOUNT.into()), a.ctl.devices_stamp());
    a.pump();
    b.pump();
    assert!(b.status().held_back > 0, "said to wait");
    assert!(!b.actor.intents.locked().iter().any(|i| i.invite == "not_8"));
    b.actor.intents.locked().truncate(10);
    b.pump();
    assert_eq!(b.status().held_back, 0);
    assert!(b.actor.intents.locked().iter().any(|i| i.invite == "not_8"), "kept, to be done at VRChat");
}

/// B2: an actor starting again offers what this computer holds as start-up values only: an alert deleted on another device
/// meanwhile is not brought back; an alert nobody had is taken.
#[test]
fn a_restart_s_inventory_never_brings_back_an_alert_deleted_elsewhere() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let w = watch("usr_friend", 1_700_000_000);
    a.ctl.update(|s| s.friend_watch.watches = vec![w.clone()]);
    a.ctl.devices_watches(std::slice::from_ref(&w), a.ctl.devices_stamp());
    a.pump();
    b.pump();
    assert_eq!(b.ctl.view().friend_watch.watches.len(), 1);
    // Stopped on b while a is not running; a starts again with its list still holding the alert.
    b.ctl.update(|s| s.friend_watch.watches.clear());
    b.ctl.devices_watches(&[], b.ctl.devices_stamp());
    b.pump();
    a.restart(&srv);
    a.ctl.devices_publish_all();
    a.pump();
    assert!(a.ctl.view().friend_watch.watches.is_empty(), "the deletion applied here");
    b.pump();
    assert!(b.ctl.view().friend_watch.watches.is_empty(), "and never brought back");
    assert!(a.actor.engine.record("alert", &watch_source(&w)).is_some_and(|r| r.deleted));
    // One only this computer has: offered at the next start, and taken.
    let mine = watch("usr_other", 1_700_000_500);
    a.ctl.update(|s| s.friend_watch.watches = vec![mine.clone()]);
    a.restart(&srv);
    a.ctl.devices_publish_all();
    a.pump();
    b.pump();
    assert_eq!(b.ctl.view().friend_watch.watches.iter().map(|w| w.friend.as_str()).collect::<Vec<_>>(), ["usr_other"]);
}

/// B8: a full mailbox refuses a new alert: it is parked and listed with what it is, a change of an alert already there still
/// goes, and the parked one is sent once there is room.
#[test]
fn a_full_mailbox_parks_a_new_alert_lists_it_and_lets_other_changes_through() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let w1 = watch("usr_friend", 1_700_000_000);
    a.ctl.update(|s| s.friend_watch.watches = vec![w1.clone()]);
    a.ctl.devices_watches(std::slice::from_ref(&w1), a.ctl.devices_stamp());
    a.pump();
    b.pump();
    srv.set_limits(0, srv.stored(&ctx()).len());
    let w2 = watch("usr_other", 1_700_000_500);
    a.ctl.update(|s| s.friend_watch.watches = vec![w1.clone(), w2.clone()]);
    a.ctl.devices_watches(&[w1.clone(), w2.clone()], a.ctl.devices_stamp());
    a.pump();
    assert_eq!(a.status().parked, vec![crate::devices::Parked { kind: "alert".into(), why: "mailbox_full".into(), about: "Moss".into() }]);
    let mut w1b = w1.clone();
    w1b.armed = false;
    a.ctl.update(|s| s.friend_watch.watches = vec![w1b.clone(), w2.clone()]);
    a.ctl.devices_watches(&[w1b.clone(), w2.clone()], a.ctl.devices_stamp());
    a.pump();
    b.pump();
    assert_eq!(b.ctl.view().friend_watch.watches.iter().map(|w| (w.friend.as_str(), w.armed)).collect::<Vec<_>>(), [("usr_friend", false)]);
    srv.set_limits(0, 0);
    a.pump();
    b.pump();
    assert!(a.status().parked.is_empty());
    assert_eq!(b.ctl.view().friend_watch.watches.len(), 2);
}

/// VERIFY4 B1: the worker took its identity epoch only after it read its file, so a sign-in in between gave it the NEXT
/// identity's epoch, and it acted (with the earlier account's keys) as current. The epoch is now taken with the credential when
/// the actor is selected, and the connection admits that epoch only.
#[test]
fn a_worker_selected_for_one_identity_never_acts_under_the_next() {
    let srv = MemServer::default();
    srv.set_now(super::super::unix_ms());
    let ctl = controller();
    let t = test_server(&srv, 0);
    t.read_delay_ms.store(300, Ordering::SeqCst);
    ctl.devices.locked().test_server = Some(t.clone());
    ctl.devices_supervise();
    // Someone else signs in while the worker is still reading account 5's file.
    ctl.sign_in_for_test(&(MEMBER + 1).to_string());
    let asked = t.calls.locked().len();
    std::thread::sleep(Duration::from_millis(900));
    let calls = t.calls.locked().clone();
    assert!(calls[asked..].iter().all(|(m, _)| *m != MEMBER), "account 5's worker called Orbiters after the switch: {calls:?}");
    assert_ne!(ctl.view().devices.state, State::NoLog, "nothing of account 5 shown");
    ctl.stop_devices();
    ctl.devices_retire();
}

/// Round 6, item 2: what another device dismissed is hidden at VRChat by this one only when the person switched that on (off
/// by default). Off: hidden in Orbiters here, nothing sent to VRChat. On: sent once, for the VRChat account of the hide, and
/// never while it is not known whether Orbiters still offers My devices (a gate 404 whose check then fails): fail closed.
#[test]
fn hiding_at_vrchat_for_another_device_is_off_by_default_once_when_on_and_never_while_unknown() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    super::super::launcher::HIDE_SPY.with(|s| *s.borrow_mut() = Some(Vec::new()));
    let spied = || super::super::launcher::HIDE_SPY.with(|s| s.borrow().clone().unwrap_or_default());
    // Off (the default): hidden here, nothing sent.
    a.ctl.update(|s| s.launcher.invites = vec![invite("not_a"), invite("not_b")]);
    a.pump();
    b.pump();
    a.ctl.update(|s| s.launcher.invites.retain(|i| i.id != "not_a"));
    a.ctl.devices_invite_hidden("not_a", false, Some(ACCOUNT.into()), a.ctl.devices_stamp());
    a.pump();
    b.pump();
    assert!(!b.ctl.view().launcher.invites.iter().any(|i| i.id == "not_a"), "hidden in Orbiters");
    assert!(spied().is_empty(), "nothing sent to VRChat with the switch off");
    // On: the hide waits here (no VRChat session for it yet).
    b.ctl.update(|s| s.settings.devices.hide_at_vrchat = true);
    VRCHAT_NOW.with(|v| *v.borrow_mut() = Some(ACCOUNT.into()));
    super::super::launcher::HIDE_SPY.with(|s| *s.borrow_mut() = None);
    a.ctl.update(|s| s.launcher.invites.clear());
    a.ctl.devices_invite_hidden("not_b", false, Some(ACCOUNT.into()), a.ctl.devices_stamp());
    a.pump();
    b.pump();
    assert_eq!(b.actor.intents.locked().iter().map(|i| i.invite.as_str()).collect::<Vec<_>>(), ["not_b"]);
    // A session appears just as the gate answers 404 and the check fails: nothing sent while unknown.
    super::super::launcher::HIDE_SPY.with(|s| *s.borrow_mut() = Some(Vec::new()));
    b.gate_off.store(true, Ordering::SeqCst);
    b.cap_down.store(true, Ordering::SeqCst);
    b.pump();
    b.pump();
    assert!(spied().is_empty(), "nothing sent while unknown");
    assert!(b.status().checking, "said");
    // It answers yes: sent once, for the hide's VRChat account; never again.
    b.gate_off.store(false, Ordering::SeqCst);
    b.cap_down.store(false, Ordering::SeqCst);
    b.pump();
    b.pump();
    b.pump();
    assert_eq!(spied(), [("not_b".to_string(), ACCOUNT.to_string())]);
    assert!(!b.status().checking);
    super::super::launcher::HIDE_SPY.with(|s| *s.borrow_mut() = None);
}

/// Round 6, item 3: a capability check that fails (offline) is not a withdrawal: nothing new is applied, the PC keeps what it
/// has, and it resumes by itself at the next yes (no destructive flapping).
#[test]
fn an_unknown_capability_applies_nothing_new_and_resumes_by_itself() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let boop = Boop { id: "bp_c".into(), from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), emoji: None, received_at: 100 };
    b.ctl.update(|s| s.launcher.boops = vec![boop]);
    b.actor.handle(Msg::Resync);
    b.cap_down.store(true, Ordering::SeqCst);
    a.ctl.devices_dismissed("bp_c", a.ctl.devices_stamp());
    a.pump();
    b.pump();
    assert_eq!(b.ctl.view().launcher.boops.len(), 1, "nothing new applied while unknown");
    assert!(b.ctl.devices.locked().actor.is_some(), "not withdrawn: still registered");
    b.cap_down.store(false, Ordering::SeqCst);
    b.pump();
    assert!(b.ctl.view().launcher.boops.is_empty(), "applied once it said yes");
}

/// VERIFY4 B3: an alert removed here was saved in the local file before the change for the other devices was kept; a crash
/// between lost the deletion for good. The change is now kept first; when it cannot be, the local file waits too.
#[test]
fn an_alert_removal_is_kept_for_the_other_devices_before_this_computer_s_file() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let w = watch("usr_friend", 1_700_000_000);
    a.ctl.update(|s| s.friend_watch.watches = vec![w.clone()]);
    a.ctl.devices_watches(std::slice::from_ref(&w), a.ctl.devices_stamp());
    a.pump();
    b.pump();
    let saves = super::super::friend_watch::SAVES.with(|n| n.get());
    FAIL_NOTES.with(|f| f.set(true));
    a.ctl.friend_watch_stop(None).unwrap();
    FAIL_NOTES.with(|f| f.set(false));
    assert_eq!(super::super::friend_watch::SAVES.with(|n| n.get()), saves, "the local file waits for the change to be kept");
    assert_eq!(a.ctl.devices.locked().unkept.len(), 1);
    a.ctl.devices_keep_unkept_then(true);
    assert_eq!(super::super::friend_watch::SAVES.with(|n| n.get()), saves + 1, "written once the change is kept");
    a.pump();
    b.pump();
    assert!(b.ctl.view().friend_watch.watches.is_empty());
}

/// VERIFY4 B3: a note judged to change nothing (the value was already the same) was not recorded; read again after a crash
/// before the notes were trimmed, it was judged against a later deletion and brought the alert back. Consumed notes are now
/// kept in the journal before the trim.
#[test]
fn a_note_judged_to_change_nothing_is_never_judged_again_after_a_crash() {
    let _real = orbiters_test_disk::really();
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let w = watch("usr_friend", 1_700_000_000);
    b.ctl.update(|s| s.friend_watch.watches = vec![w.clone()]);
    b.ctl.devices_watches(std::slice::from_ref(&w), b.ctl.devices_stamp());
    b.pump();
    a.pump();
    // a sees the same value, and notes it (nothing to change).
    let account = format!("production/{MEMBER}");
    let op = "op-test-same-value".to_string();
    let note = Note::WatchSet { source: watch_source(&w), body: watch_body(&w) };
    a.ctl.devices.locked().notes_mem.insert(account.clone(), vec![(op.clone(), note.clone())]);
    a.pump();
    assert!(a.ctl.devices_notes_of(&account).unwrap().is_empty(), "consumed, trimmed");
    // The trim was lost (a crash): the note is read again — after b deleted the alert.
    a.ctl.devices.locked().notes_mem.insert(account.clone(), vec![(op, note)]);
    b.ctl.update(|s| s.friend_watch.watches.clear());
    b.ctl.devices_watches(&[], b.ctl.devices_stamp());
    b.pump();
    a.pump();
    b.pump();
    assert!(a.ctl.view().friend_watch.watches.is_empty(), "the deletion stands here");
    assert!(b.ctl.view().friend_watch.watches.is_empty(), "and is not undone there");
}

/// VERIFY4 B3: a notes file that could not be read was taken for "none", and the next change wrote a file with only itself.
/// With the real sealed files: an unreadable one is never written over; the change waits, and both arrive once it is readable.
/// "Start again on this device" then drops the account's notes.
#[test]
fn an_unreadable_notes_file_is_never_written_over() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let dir = std::env::temp_dir().join(format!("orbiters-devices-notes-{}", Engine::op_id()));
    std::fs::create_dir_all(&dir).unwrap();
    a.ctl.devices.locked().notes_dir = Some(dir.clone());
    let boops = ["bp_r1", "bp_r2"].map(|id| Boop { id: id.into(), from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), emoji: None, received_at: 100 });
    b.ctl.update(|s| s.launcher.boops = boops.to_vec());
    assert!(a.ctl.devices_dismissed("bp_r1", a.ctl.devices_stamp()));
    // The notes file itself (its writers' lock file lies beside it since review K01).
    let path = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| !n.to_string_lossy().starts_with('.'))).unwrap();
    let good = std::fs::read(&path).unwrap();
    std::fs::write(&path, b"not a sealed file").unwrap();
    assert!(!a.ctl.devices_dismissed("bp_r2", a.ctl.devices_stamp()), "not kept: said");
    assert_eq!(std::fs::read(&path).unwrap(), b"not a sealed file", "never written over");
    std::fs::write(&path, &good).unwrap();
    a.ctl.devices_keep_unkept();
    assert_eq!(a.ctl.devices_notes_of(&format!("production/{MEMBER}")).unwrap().len(), 2);
    a.pump();
    b.pump();
    assert!(b.ctl.view().launcher.boops.is_empty(), "both arrive");
    // Kept, not drained yet, then "Start again on this device": gone with the key.
    assert!(a.ctl.devices_dismissed("bp_r3", a.ctl.devices_stamp()));
    a.actor.act(Action::Forget);
    assert!(a.ctl.devices_notes_of(&format!("production/{MEMBER}")).unwrap().is_empty());
    assert!(a.actor.engine.st.outbox.iter().all(|p| p.kind != "dismissed"), "nothing of the earlier key enters the new one");
    let _ = std::fs::remove_dir_all(&dir);
}

/// VERIFY5 B1: a delayed action (a launch, then the dismissal; an alert change) took its Orbiters member when it finished. The
/// stamp is now taken at the person's action; a note whose stamp is no longer the sign-in on show is refused — never written
/// into another member's mailbox.
#[test]
fn a_change_made_under_one_sign_in_never_enters_another_member_s_mailbox() {
    let srv = MemServer::default();
    let (a, _b) = two(&srv);
    let stamp = a.ctl.devices_stamp();
    assert_eq!(stamp.as_ref().map(|s| s.account.clone()), Some(format!("production/{MEMBER}")));
    a.ctl.sign_in_for_test(&(MEMBER + 1).to_string());
    a.ctl.devices.locked().offered = Some((format!("production/{}", MEMBER + 1), true, super::super::unix_ms()));
    assert!(a.ctl.devices_dismissed("bp_late", stamp.clone()));
    assert!(a.ctl.devices_notes_of(&format!("production/{}", MEMBER + 1)).unwrap().is_empty(), "not into the member signed in now");
    assert!(a.ctl.devices_notes_of(&format!("production/{MEMBER}")).unwrap().is_empty(), "nor the earlier one's, no longer current");
    // Signed out and back to the same member: another sign-in (epoch); the earlier stamp is refused too.
    a.ctl.sign_in_for_test(&MEMBER.to_string());
    assert!(a.ctl.devices_dismissed("bp_late", stamp));
    assert!(a.ctl.devices_notes_of(&format!("production/{MEMBER}")).unwrap().is_empty());
}

/// VERIFY5 B3: a recurring alert fires while the owner removes it; the removal's save went first and the delayed save of the
/// earlier snapshot then queued a WatchSet that brought the alert back on both PCs. A snapshot older than one already noted
/// is now dropped whole: no note, no file.
#[test]
fn a_delayed_alert_save_never_brings_back_a_removal() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let w = watch("usr_friend", 1_700_000_000);
    a.ctl.update(|s| s.friend_watch.watches = vec![w.clone()]);
    a.ctl.devices_watches(std::slice::from_ref(&w), a.ctl.devices_stamp());
    a.pump();
    b.pump();
    let stamp = a.ctl.devices_stamp();
    let mut fired = w.clone();
    fired.fired = 1;
    let older = super::super::friend_watch::friend_watch_ticket();
    let newer = super::super::friend_watch::friend_watch_ticket();
    a.ctl.update(|s| s.friend_watch.watches.clear());
    a.ctl.friend_watch_save(&[], newer, stamp.clone());
    a.ctl.friend_watch_save(std::slice::from_ref(&fired), older, stamp);
    a.pump();
    b.pump();
    assert!(b.ctl.view().friend_watch.watches.is_empty(), "the removal stands there");
    assert!(a.actor.engine.record("alert", &watch_source(&w)).is_some_and(|r| r.deleted), "and in the mailbox");
}

/// VERIFY5 B3: a dismissal whose note for the other devices could not be kept (an unreadable or full notes file) was still put
/// away here; a crash then lost the peer's half. Not kept now means nothing done here either (the person is told).
#[test]
fn a_dismissal_whose_note_cannot_be_kept_is_not_done_here_either() {
    let srv = MemServer::default();
    let (a, _b) = two(&srv);
    a.ctl.update(|s| {
        s.launcher.source = Source::Database { app: orbiters_core::launcher::DatabaseApp::Vrcx, read_at: 1, following: true, account: ACCOUNT.into() };
        s.launcher.invites = vec![invite("not_copy")];
    });
    FAIL_NOTES.with(|f| f.set(true));
    a.ctl.launcher_do(orbiters_core::launcher::Action::Dismiss { id: "not_copy".into() });
    FAIL_NOTES.with(|f| f.set(false));
    assert_eq!(a.ctl.view().launcher.invites.len(), 1, "still shown: nothing put away here");
}

/// VERIFY5 B4: another copy of this computer's devices key writes: this one is told, says so plainly, writes nothing more,
/// and offers to be set up again.
#[test]
fn a_second_copy_of_this_computer_says_so_and_writes_nothing_more() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    let mut copy = Dev::new(&srv);
    let key = *a.actor.engine.key().to_bytes();
    let mut engine = Engine::new(ctx(), DeviceKey::from_bytes(&key), a.actor.engine.st.clone());
    std::mem::swap(&mut copy.actor.engine, &mut engine);
    copy.actor.link = make_flaky(&srv, &copy.down, &copy.gate_off, &copy.cap_down)(&DeviceKey::from_bytes(&key));
    copy.pump();
    let boop = Boop { id: "bp_k".into(), from_id: "usr_friend".into(), from_name: "Moss".into(), from_icon: String::new(), emoji: None, received_at: 100 };
    b.ctl.update(|s| s.launcher.boops = vec![boop]);
    a.ctl.devices_dismissed("bp_k", a.ctl.devices_stamp());
    a.pump();
    copy.ctl.devices_dismissed("bp_other", copy.ctl.devices_stamp());
    copy.pump();
    assert_eq!(copy.status().state, State::Cloned);
    assert!(copy.actor.engine.cloned());
    b.pump();
    assert!(b.ctl.view().launcher.boops.is_empty(), "the original's change arrived");
}

/// VERIFY5 B5: the member's credential replaced (same member, same sign-in): the running actor kept its old credential and, once
/// that was revoked, stayed on "checking" for good. A new credential now starts an actor that uses it.
#[test]
fn a_replaced_credential_starts_an_actor_that_uses_it() {
    let srv = MemServer::default();
    srv.set_now(super::super::unix_ms());
    let ctl = controller();
    let t = test_server(&srv, 0);
    ctl.devices.locked().test_server = Some(t.clone());
    ctl.devices_supervise();
    let first = ctl.devices.locked().actor.as_ref().map(|h| (h.generation, h.cred.clone())).unwrap();
    ctl.replace_credential_for_test("orbit-test-renewed");
    ctl.devices_supervise();
    let second = ctl.devices.locked().actor.as_ref().map(|h| (h.generation, h.cred.clone())).unwrap();
    assert_ne!(second.0, first.0, "another actor");
    assert_eq!(second.1, cred_of("orbit-test-renewed"), "with the new credential");
    ctl.stop_devices();
    ctl.devices_retire();
}

/// VERIFY5 (new): an unreadable devices file restarted the worker at once, over and over, waking every loop. It is now read
/// again after a growing pause (5 s first), said once; "Try again" reads it at once.
#[test]
fn an_unreadable_file_is_read_again_after_a_pause_never_in_a_loop() {
    let srv = MemServer::default();
    srv.set_now(super::super::unix_ms());
    let ctl = controller();
    let t = test_server(&srv, 0);
    t.fail_read.store(true, Ordering::SeqCst);
    ctl.devices.locked().test_server = Some(t.clone());
    ctl.start_devices();
    eventually("read once, and said", || matches!(ctl.view().devices.state, State::Unavailable(_)));
    std::thread::sleep(Duration::from_secs(1));
    let reads = t.reads.load(Ordering::SeqCst);
    assert!((1..=2).contains(&reads), "read again after a pause, not in a loop: {reads} reads");
    assert!(matches!(ctl.view().devices.state, State::Unavailable(_)));
    // "Try again": read at once.
    t.fail_read.store(false, Ordering::SeqCst);
    ctl.devices_command(Command { generation: ctl.view().devices.generation, action: Action::Retry });
    eventually("read again at once", || ctl.view().devices.state == State::NoLog);
    ctl.stop_devices();
    ctl.devices_retire();
}

/// "Share projects" switched: the actor takes its turn at once. It waited for its next one, up to a minute, while Home said that no
/// computer has the avatar worn.
#[test]
fn sharing_switched_is_acted_on_at_once() {
    let srv = MemServer::default();
    srv.set_now(super::super::unix_ms());
    let ctl = controller();
    let t = test_server(&srv, 0);
    ctl.devices.locked().test_server = Some(t.clone());
    ctl.start_devices();
    eventually("the actor's first turn", || ctl.view().devices.state == State::NoLog);
    std::thread::sleep(Duration::from_millis(700));
    let asked = || t.calls.locked().len();
    let shares = ctl.view().settings.devices.share_projects;
    for on in [!shares, shares] {
        let before = asked();
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(asked(), before, "at rest until then");
        ctl.update(|s| s.settings.devices.share_projects = on);
        eventually("a turn at once", || asked() > before);
        std::thread::sleep(Duration::from_millis(300));
    }
    ctl.stop_devices();
    ctl.devices_retire();
}

/// VERIFY5, the hide switch on: a hide sent at VRChat, its effect not acknowledged (the alerts' file refused in the same
/// batch), used to be made again from the retained effect and sent twice. The mark of the attempt now stays for the invite's
/// life. Switching off, or another VRChat account, drops what waits at once.
#[test]
fn with_the_switch_on_a_hide_is_sent_once_and_what_waits_goes_with_consent_or_the_account() {
    let srv = MemServer::default();
    let (mut a, mut b) = two(&srv);
    b.ctl.update(|s| s.settings.devices.hide_at_vrchat = true);
    VRCHAT_NOW.with(|v| *v.borrow_mut() = Some(ACCOUNT.into()));
    super::super::launcher::HIDE_SPY.with(|s| *s.borrow_mut() = Some(Vec::new()));
    let spied = || super::super::launcher::HIDE_SPY.with(|s| s.borrow().clone().unwrap_or_default());
    a.ctl.update(|s| s.launcher.invites = vec![invite("not_o")]);
    a.pump();
    b.pump();
    // The hide and an alert change in one batch; the alerts' file refuses: the batch stays unacknowledged.
    let w = watch("usr_friend", 1_700_000_000);
    a.ctl.update(|s| s.friend_watch.watches = vec![w.clone()]);
    a.ctl.devices_watches(std::slice::from_ref(&w), a.ctl.devices_stamp());
    a.ctl.update(|s| s.launcher.invites.clear());
    a.ctl.devices_invite_hidden("not_o", false, Some(ACCOUNT.into()), a.ctl.devices_stamp());
    a.pump();
    super::super::friend_watch::FAIL_SAVE.with(|f| f.set(true));
    b.pump();
    b.pump();
    b.pump();
    super::super::friend_watch::FAIL_SAVE.with(|f| f.set(false));
    assert_eq!(spied().len(), 1, "sent once: {:?}", spied());
    // Queued hides go with the consent or the account: another VRChat account signed in, nothing waits any more.
    super::super::launcher::HIDE_SPY.with(|s| *s.borrow_mut() = None);
    b.actor.intents.locked().push(Intent { invite: "not_q".into(), vrchat: ACCOUNT.into(), at: super::super::unix_ms(), tried: false });
    VRCHAT_NOW.with(|v| *v.borrow_mut() = Some("usr_someone_else".into()));
    b.pump();
    assert!(!b.actor.intents.locked().iter().any(|i| i.invite == "not_q"), "dropped with the VRChat account");
    VRCHAT_NOW.with(|v| *v.borrow_mut() = Some(ACCOUNT.into()));
    b.actor.intents.locked().push(Intent { invite: "not_r".into(), vrchat: ACCOUNT.into(), at: super::super::unix_ms(), tried: false });
    b.ctl.update(|s| s.settings.devices.hide_at_vrchat = false);
    b.pump();
    assert!(!b.actor.intents.locked().iter().any(|i| i.invite == "not_r"), "dropped with the consent");
}

/// The direct link (stream L) on these devices: `devices_link_tests.rs`.
#[path = "devices_link_tests.rs"]
mod link;

/// The other devices' pictures (stream P) on these devices: `devices_pictures_tests.rs`.
#[path = "devices_pictures_tests.rs"]
mod pictures;
/// VRChat across these devices (sync 1130 S): `vrchat_devices_e2e.rs`.
#[path = "vrchat_devices_e2e.rs"]
mod vrchat_e2e;

/// Review K02: a file that opens but is another account's (restored into this one's name), or holds no whole device key, is an
/// error — never "none", which would make a new identity and write it over the file.
#[test]
fn another_account_s_file_or_a_broken_key_is_an_error_not_a_new_identity() {
    let key = b64(DeviceKey::generate().to_bytes().as_ref());
    let file = |account: &str, key: &str| File { account: account.into(), key: key.into(), state: Kept::default(), intents: Vec::new() };
    assert!(usable(file("production/42", &key), "production/42").is_ok());
    assert!(usable(file("production/43", &key), "production/42").is_err(), "another account's");
    assert!(usable(file("development/42", &key), "production/42").is_err(), "another environment's");
    assert!(usable(file("production/42", "not-base64!"), "production/42").is_err(), "a key that does not decode");
    assert!(usable(file("production/42", &b64(&[1u8; 31])), "production/42").is_err(), "a key of another length");
}

/// Review H2-N: "Start again on this device" removes the earlier key's notes BEFORE a new key exists; when they cannot be
/// removed, nothing is reset (the same key, the notes still there) and the person is told — never a new key with old notes.
#[test]
fn start_again_never_leaves_old_notes_for_the_new_key() {
    let srv = MemServer::default();
    let (mut a, _b) = two(&srv);
    let account = format!("production/{MEMBER}");
    assert!(a.ctl.devices_dismissed("bp_n1", a.ctl.devices_stamp()));
    let before = a.actor.engine.id();
    FAIL_NOTES.with(|f| f.set(true));
    a.actor.act(Action::Forget);
    FAIL_NOTES.with(|f| f.set(false));
    assert_eq!(a.actor.engine.id(), before, "nothing reset while the old notes could not be removed");
    assert_eq!(a.ctl.devices_notes_of(&account).unwrap().len(), 1, "the notes still there, for the same key");
    a.actor.act(Action::Forget);
    assert_ne!(a.actor.engine.id(), before, "reset once they could be removed");
    assert!(a.ctl.devices_notes_of(&account).unwrap().is_empty());
}

#[test]
fn an_unlisted_member_never_opens_storage_or_retries_the_404_in_a_loop() {
    let ctl = controller();
    let t = test_server(&MemServer::default(), 0);
    t.offered.store(false, Ordering::SeqCst);
    ctl.devices.locked().test_server = Some(t.clone());
    for _ in 0..10 {
        assert_eq!(ctl.devices_supervise(), Some(Duration::from_millis(CAPABILITY_EVERY_MS)));
    }
    assert_eq!(t.calls.locked().as_slice(), &[(MEMBER, "capability")]);
    assert_eq!(t.reads.load(Ordering::SeqCst), 0);
    assert!(ctl.devices.locked().actor.is_none());
    assert_eq!(ctl.view().devices.state, State::Absent);
}

#[test]
fn the_join_wait_uses_the_stream_instead_of_polling_every_three_seconds() {
    let source=include_str!("devices.rs");
    let wait=source.split("let waiting = actor.engine.st.pairings").nth(1).unwrap().split("let mut view_only").next().unwrap();
    assert!(wait.contains("from_secs(45)") || wait.contains("from_secs(30)") || wait.contains("from_secs(60)"));
}

/// 2026-12-23: every refusal was "server::Fail" in the log and in the reports.
#[test]
fn a_refusal_is_named_in_the_log_by_its_code_alone() {
    use orbiters_core::app_log::Plain as _;
    let said = |f: Fail| super::Cause::of(&f).plain();
    assert_eq!(said(Fail::Refused("rate_limited".into())), "refused: rate limited");
    assert_eq!(said(Fail::Refused("Somebody's own words".into())), "refused");
    assert_eq!(said(Fail::Unreachable), "unreachable");
}

#[test]
fn first_inventory_is_sent_in_bounded_turns_without_losing_writes() {
    let mut a = first(&MemServer::default());
    let now = a.actor.now();
    for i in 0..21 {
        a.actor.engine.seed(&Engine::op_id(), "alert", &format!("watch-{i}"), json!({"i": i}), LONG_TTL, now).unwrap();
    }
    a.pump();
    assert!(a.actor.engine.st.outbox.len() >= 15, "more than six writes in the first turn");
    for _ in 0..5 {
        a.pump();
    }
    assert!(a.actor.engine.st.outbox.is_empty());
    assert_eq!(a.actor.engine.records("alert").len(), 21);
}
