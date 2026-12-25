//! The named cases of DESIGN-V2 §3–§5 and the verification's blockers, each against the honest reference server: the model test
//! (`model.rs`) explores random schedules, these pin the ones the table in F.md points at.

use orbiters_sync::engine::{Engine, Role, State, Status};
use orbiters_sync::keys::DeviceKey;
use orbiters_sync::log::{Ctx, Op};
use orbiters_sync::mem::{MemServer, RESET_DELAY_MS};
use orbiters_sync::server::{GrantOp, LogView, Server};
use serde_json::json;

fn ctx() -> Ctx {
    Ctx { env: "production".into(), member: 1 }
}

struct Dev {
    e: Engine,
}

impl Dev {
    fn new() -> Self {
        Dev { e: Engine::new(ctx(), DeviceKey::generate(), State::default()) }
    }
    fn conn(&self, srv: &MemServer) -> orbiters_sync::mem::Conn {
        srv.conn(&ctx(), self.e.id())
    }
    fn sync(&mut self, srv: &MemServer, now: u64) {
        let mut c = self.conn(srv);
        self.e.sync(&mut c, now).unwrap();
    }
}

fn first(srv: &MemServer, now: u64) -> Dev {
    first_with(srv, now, DeviceKey::generate())
}

fn first_with(srv: &MemServer, now: u64, key: DeviceKey) -> Dev {
    let mut a = Dev { e: Engine::new(ctx(), key, State::default()) };
    let mut c = a.conn(srv);
    a.e.request_code(&mut c, GrantOp::Genesis).unwrap();
    let code = srv.code(&ctx(), GrantOp::Genesis, &a.e.id()).unwrap();
    a.e.genesis(&mut c, GrantOp::Genesis, &code, now).unwrap();
    assert!(a.e.ready());
    a
}

/// The whole pairing, both people pressing. `add_first`: Add pressed on the approver before Same code on the new device (V09).
fn pair(srv: &MemServer, a: &mut Dev, n: &mut Dev, now: u64, add_first: bool) {
    let (mut ca, mut cn) = (a.conn(srv), n.conn(srv));
    n.e.pair_open(&mut cn, "New PC", "windows", now).unwrap();
    let sid = n.e.st.pairings.iter().find(|p| p.role == Role::New).unwrap().sid;
    a.e.pair_compare(&mut ca, &sid, now).unwrap();
    for _ in 0..2 {
        n.e.pair_advance(&mut cn, now).unwrap();
        a.e.pair_advance(&mut ca, now).unwrap();
    }
    n.e.pair_advance(&mut cn, now).unwrap();
    let code_n = n.e.st.pairings.iter().find(|p| p.sid == sid).unwrap().code().unwrap();
    let code_a = a.e.st.pairings.iter().find(|p| p.sid == sid).unwrap().code().unwrap();
    assert_eq!(code_n, code_a, "both devices show the same code");
    let nid = n.e.id();
    if add_first {
        a.e.pair_add(&mut ca, &sid, &code_a, now).unwrap();
        // Nothing exists yet: no stranded device.
        assert!(!srv.chain(&ctx()).unwrap().spans.contains_key(&nid));
        n.e.pair_same_code(&mut cn, &sid, &code_n).unwrap();
        a.e.pair_advance(&mut ca, now).unwrap();
    } else {
        n.e.pair_same_code(&mut cn, &sid, &code_n).unwrap();
        a.e.pair_add(&mut ca, &sid, &code_a, now).unwrap();
    }
    n.e.sync(&mut cn, now).unwrap();
    assert!(n.e.ready(), "the new device is a member with the key");
}

fn write(d: &mut Dev, srv: &MemServer, source: &str, n: u64, now: u64) {
    let mut c = d.conn(srv);
    d.e.write(&format!("op-test-{source}-{n}"), "dismissed", source, json!({ "n": n }), false, 3_600_000, now).unwrap();
    d.e.flush(&mut c, now).unwrap();
}

/// Who hears the roster hears a removal the moment it is verified: before it is saved, and so before the next request.
#[test]
fn a_removal_is_told_before_it_is_saved_and_before_anything_else_is_asked() {
    let srv = MemServer::default();
    let now = 1_000_000;
    let mut a = first(&srv, now);
    let (mut b, mut c) = (Dev::new(), Dev::new());
    pair(&srv, &mut a, &mut b, now, false);
    pair(&srv, &mut a, &mut c, now, false);
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let t = told.clone();
    a.e.on_roster(move |r| t.lock().unwrap().push(r.clone()));
    c.sync(&srv, now);
    c.e.remove(&mut c.conn(&srv), &b.e.id(), now).unwrap();
    // The disk refuses: the read stops at its first save.
    a.e.set_journal(|_| Err(orbiters_sync::server::Fail::Stopped));
    let mut conn = a.conn(&srv);
    assert!(a.e.sync(&mut conn, now).is_err());
    let told = told.lock().unwrap();
    assert_eq!(*told, vec![[a.e.id(), c.e.id()].into_iter().collect()]);
}

#[test]
fn an_offline_survivor_catches_up_through_adds_and_removes() {
    let srv = MemServer::default();
    let mut now = 1_000_000;
    let mut a = first(&srv, now);
    let (mut b, mut c, mut d) = (Dev::new(), Dev::new(), Dev::new());
    pair(&srv, &mut a, &mut b, now, false);
    pair(&srv, &mut a, &mut c, now, false);
    // b goes offline: c is removed, d added, then d removes a.
    now += 1000;
    a.e.remove(&mut a.conn(&srv), &c.e.id(), now).unwrap();
    pair(&srv, &mut a, &mut d, now, false);
    now += 1000;
    d.e.remove(&mut d.conn(&srv), &a.e.id(), now).unwrap();
    write(&mut d, &srv, "s1", 1, now);
    // b comes back: every step verifies from its own head, and it ends with the newest key and d's item.
    b.sync(&srv, now);
    assert!(b.e.ready());
    assert_eq!(b.e.roster(), [b.e.id(), d.e.id()].into_iter().collect());
    assert_eq!(b.e.ring().len(), 3);
    assert_eq!(b.e.records("dismissed").len(), 1);
    // c and a, removed, never get a key of a later epoch.
    c.sync(&srv, now);
    a.sync(&srv, now);
    assert_eq!(c.e.st.status, Status::Removed);
    assert_eq!(a.e.st.status, Status::Removed);
    assert!(c.e.ring().len() <= 1 && a.e.ring().len() <= 2);
}

#[test]
fn a_survivor_accepts_a_remover_it_never_saw_added() {
    let srv = MemServer::default();
    let now = 1_000_000;
    let mut a = first(&srv, now);
    let (mut b, mut c) = (Dev::new(), Dev::new());
    pair(&srv, &mut a, &mut b, now, false);
    // b offline: a adds c, c removes a.
    pair(&srv, &mut a, &mut c, now, false);
    c.e.remove(&mut c.conn(&srv), &a.e.id(), now + 5).unwrap();
    b.sync(&srv, now + 10);
    assert!(b.e.ready());
    assert_eq!(b.e.roster(), [b.e.id(), c.e.id()].into_iter().collect());
    assert_eq!(b.e.ring().epoch(), Some(1));
}

#[test]
fn leaving_with_survivors_rekeys_once_and_the_leaver_gets_nothing_newer() {
    let srv = MemServer::default();
    let now = 1_000_000;
    let mut a = first(&srv, now);
    let (mut b, mut c) = (Dev::new(), Dev::new());
    pair(&srv, &mut a, &mut b, now, false);
    pair(&srv, &mut a, &mut c, now, false);
    c.e.leave(&mut c.conn(&srv), now + 1).unwrap();
    assert_eq!(c.e.ring().len(), 0, "the leaver forgets its keys");
    // Both survivors see the leave; exactly one rekey is written (the log's compare-and-set).
    a.sync(&srv, now + 2);
    b.sync(&srv, now + 3);
    a.sync(&srv, now + 4);
    let log = srv.log_entries(&ctx());
    assert_eq!(log.iter().filter(|e| e.op == Op::Rekey).count(), 1);
    assert_eq!(a.e.ring().epoch(), Some(1));
    assert_eq!(b.e.ring().epoch(), Some(1));
    c.sync(&srv, now + 5);
    assert_eq!(c.e.st.status, Status::Removed);
    assert_eq!(c.e.ring().len(), 0);
}

#[test]
fn add_before_same_code_strands_nobody() {
    let srv = MemServer::default();
    let mut a = first(&srv, 1_000_000);
    let mut n = Dev::new();
    pair(&srv, &mut a, &mut n, 1_000_000, true);
}

#[test]
fn a_rolled_back_or_forked_log_stops_a_device_and_keeps_its_data() {
    struct Old(orbiters_sync::mem::Conn, LogView);
    impl Server for Old {
        fn log(&mut self, _: Option<u64>, _: u64) -> Result<LogView, orbiters_sync::server::Fail> {
            Ok(self.1.clone())
        }
        fn append(&mut self, a: &[orbiters_sync::log::Entry], b: &[orbiters_sync::wire::Envelope], c: Option<&[u8; 16]>) -> Result<(), orbiters_sync::server::Fail> {
            self.0.append(a, b, c)
        }
        fn genesis(&mut self, a: &orbiters_sync::log::Entry, b: &orbiters_sync::wire::Envelope, c: GrantOp, d: &str) -> Result<(), orbiters_sync::server::Fail> {
            self.0.genesis(a, b, c, d)
        }
        fn request_code(&mut self, op: GrantOp) -> Result<(), orbiters_sync::server::Fail> {
            self.0.request_code(op)
        }
        fn answer_reset(&mut self, a: bool, g: &[u8; 32], s: &[u8; 64]) -> Result<(), orbiters_sync::server::Fail> {
            self.0.answer_reset(a, g, s)
        }
        fn envelopes(&mut self) -> Result<Vec<orbiters_sync::wire::Envelope>, orbiters_sync::server::Fail> {
            self.0.envelopes()
        }
        fn items(&mut self, after: u64) -> Result<orbiters_sync::server::Page, orbiters_sync::server::Fail> {
            self.0.items(after)
        }
        fn put(&mut self, e: u64, i: &orbiters_sync::wire::Item, op: &str, seq: u64) -> Result<orbiters_sync::server::Put, orbiters_sync::server::Fail> {
            self.0.put(e, i, op, seq)
        }
        fn pairing_open(&mut self, n: &str, p: &str) -> Result<orbiters_sync::pairing::Session, orbiters_sync::server::Fail> {
            self.0.pairing_open(n, p)
        }
        fn pairings(&mut self) -> Result<Vec<orbiters_sync::pairing::Session>, orbiters_sync::server::Fail> {
            self.0.pairings()
        }
        fn pairing_step(&mut self, s: &[u8; 16], st: orbiters_sync::server::Step) -> Result<(), orbiters_sync::server::Fail> {
            self.0.pairing_step(s, st)
        }
    }
    let srv = MemServer::default();
    let now = 1_000_000;
    let mut a = first(&srv, now);
    let mut b = Dev::new();
    pair(&srv, &mut a, &mut b, now, false);
    write(&mut a, &srv, "s1", 1, now);
    b.sync(&srv, now);
    assert_eq!(b.e.records("dismissed").len(), 1);
    // The server now shows the log as it was before b was added (a rollback): b stops, keeps its data.
    let old = LogView { recoverable: false, revoked: false, genesis: srv.chain(&ctx()).map(|c| c.genesis), entries: srv.log_entries(&ctx())[..1].to_vec(), pending_reset: None, now: 0, floor: None, mark: None };
    let mut rolled = Old(b.conn(&srv), LogView { entries: old.entries[1..].to_vec(), ..old.clone() });
    // Asked from b's head (seq 1), an empty answer is no rollback; one showing a different entry at a seq b holds is.
    b.e.sync(&mut rolled, now).unwrap();
    assert_eq!(b.e.st.status, Status::Member);
    let mut forked = Old(b.conn(&srv), LogView { entries: vec![orbiters_sync::log::Entry::make(&ctx(), a.e.key(), 1, srv.chain(&ctx()).unwrap().hashes[0], Op::Leave, a.e.id(), None, 0, 5, None)], ..old });
    b.e.sync(&mut forked, now).unwrap();
    assert_eq!(b.e.st.status, Status::Mismatch);
    assert_eq!(b.e.records("dismissed").len(), 1, "data kept");
    // Stopped: the honest log does not restart it by itself (the person chooses to leave).
    b.sync(&srv, now);
    assert_eq!(b.e.st.status, Status::Mismatch);
}

#[test]
fn a_start_over_waits_a_day_unless_a_member_says_otherwise() {
    let srv = MemServer::default();
    let mut now = 1_000_000;
    let mut a = first(&srv, now);
    let mut b = Dev::new();
    pair(&srv, &mut a, &mut b, now, false);
    // Someone with the sign-in (and the email) starts over from a new device.
    let reset = |srv: &MemServer, x: &mut Dev, now: u64| {
        let mut c = x.conn(srv);
        x.e.request_code(&mut c, GrantOp::Reset).unwrap();
        let code = srv.code(&ctx(), GrantOp::Reset, &x.e.id()).unwrap();
        x.e.genesis(&mut c, GrantOp::Reset, &code, now).unwrap();
    };
    let mut x = Dev::new();
    reset(&srv, &mut x, now);
    a.sync(&srv, now);
    assert!(a.e.st.pending_reset.is_some(), "members see it at once");
    assert!(!x.e.member(), "not effective yet");
    // "This was not me": cancelled.
    let shown = a.e.st.pending_reset.clone().unwrap().genesis;
    a.e.answer_reset(&mut a.conn(&srv), false, &shown).unwrap();
    now += RESET_DELAY_MS + 1;
    srv.set_now(now);
    x.sync(&srv, now);
    a.sync(&srv, now);
    assert!(!x.e.member() && a.e.ready() && a.e.st.pending_reset.is_none());
    // Again, and nobody answers: after 24 hours it takes effect; the old members stop, keep their data, say why.
    let mut y = Dev::new();
    reset(&srv, &mut y, now);
    now += RESET_DELAY_MS + 1;
    srv.set_now(now);
    y.sync(&srv, now);
    a.sync(&srv, now);
    b.sync(&srv, now);
    assert!(y.e.ready());
    assert_eq!(a.e.st.status, Status::Replaced);
    assert_eq!(b.e.st.status, Status::Replaced);
    // A member's "It was me" makes the next one immediate.
    let mut z = Dev::new();
    reset(&srv, &mut z, now);
    y.sync(&srv, now);
    let shown = y.e.st.pending_reset.clone().unwrap().genesis;
    y.e.answer_reset(&mut y.conn(&srv), true, &shown).unwrap();
    z.sync(&srv, now);
    assert!(z.e.ready());
}

#[test]
fn a_removed_key_never_joins_again_and_codes_are_single_use() {
    let srv = MemServer::default();
    let now = 1_000_000;
    let mut a = first(&srv, now);
    let mut b = Dev::new();
    pair(&srv, &mut a, &mut b, now, false);
    a.e.remove(&mut a.conn(&srv), &b.e.id(), now).unwrap();
    // b cannot open a pairing with the same key (A6): the server refuses it.
    b.sync(&srv, now);
    assert_eq!(b.e.st.status, Status::Removed);
    let mut cb = b.conn(&srv);
    assert!(b.e.pair_open(&mut cb, "Again", "windows", now).is_err());
    // A code works once, for its op and device only.
    let mut x = Dev::new();
    let mut cx = x.conn(&srv);
    x.e.request_code(&mut cx, GrantOp::Reset).unwrap();
    let code = srv.code(&ctx(), GrantOp::Reset, &x.e.id()).unwrap();
    assert!(x.e.genesis(&mut cx, GrantOp::Genesis, &code, now).is_err());
    let mut y = Dev::new();
    assert!(y.e.genesis(&mut y.conn(&srv), GrantOp::Reset, &code, now).is_err());
}

/// B4 (VERIFY3-F): a retry whose answer was lost, sent again after the server forgot its receipt (thousands of later writes),
/// must not overwrite the edit another device made since. Round 4 re-merged it over the stored value (compare-and-set conflict)
/// and wrote the old value back; the write sequence (A20) answers it as a replay.
#[test]
fn a_late_retry_whose_receipt_is_gone_never_overwrites_a_later_edit() {
    let srv = MemServer::default();
    srv.set_limits(2, 0);
    let now = 1_000_000;
    let key = *DeviceKey::generate().to_bytes();
    let mut a = first_with(&srv, now, DeviceKey::from_bytes(&key));
    let mut b = Dev::new();
    pair(&srv, &mut a, &mut b, now, false);
    a.sync(&srv, now);
    // What a's file holds just before its request leaves (the sequence given and kept).
    let disk = std::sync::Arc::new(std::sync::Mutex::new(State::default()));
    let keep = disk.clone();
    a.e.set_journal(move |st: &State| {
        if st.outbox.first().is_some_and(|p| p.seq.is_some()) {
            *keep.lock().unwrap() = st.clone();
        }
        Ok(())
    });
    a.e.write("op-test-a-1", "alert", "s1", json!({ "n": 1 }), false, 3_600_000, now).unwrap();
    a.e.flush(&mut a.conn(&srv), now).unwrap();
    let before = disk.lock().unwrap().clone();
    assert_eq!(before.outbox.len(), 1, "the file had the operation with its sequence");
    // The answer was lost (a's process stopped). Meanwhile b changes the item, and other writes push the receipt out.
    b.sync(&srv, now + 1);
    b.e.write("op-test-b-1", "alert", "s1", json!({ "n": 2 }), false, 3_600_000, now + 1).unwrap();
    b.e.flush(&mut b.conn(&srv), now + 1).unwrap();
    for i in 0..4 {
        write(&mut b, &srv, &format!("other{i}"), i, now + 2);
    }
    // a starts again from its file and sends the very same operation again.
    let mut again = Dev { e: Engine::new(ctx(), DeviceKey::from_bytes(&key), before) };
    again.sync(&srv, now + 3);
    again.e.flush(&mut again.conn(&srv), now + 3).unwrap();
    assert!(again.e.st.outbox.is_empty());
    again.sync(&srv, now + 4);
    b.sync(&srv, now + 4);
    assert_eq!(b.e.record("alert", "s1").unwrap().body["n"], 2, "b's later edit stays");
    assert_eq!(again.e.record("alert", "s1").unwrap().body["n"], 2, "a re-merged what is stored");
}

/// B7: a full mailbox refuses a NEW item; that operation is parked (listed) and the others — changes of items already there —
/// still go; once there is room it is sent. An item too large is refused when written, never queued.
#[test]
fn a_full_mailbox_parks_a_new_item_and_the_others_go_on() {
    let srv = MemServer::default();
    srv.set_limits(0, 2);
    let now = 1_000_000;
    let mut a = first(&srv, now);
    let mut c = a.conn(&srv);
    for (i, src) in ["s1", "s2"].iter().enumerate() {
        a.e.write(&format!("op-test-{src}"), "alert", src, json!({ "n": i }), false, 3_600_000, now).unwrap();
    }
    a.e.flush(&mut c, now).unwrap();
    a.e.write("op-test-new", "alert", "s3", json!({ "n": 3 }), false, 3_600_000, now).unwrap();
    a.e.write("op-test-upd", "alert", "s1", json!({ "n": 4 }), false, 3_600_000, now).unwrap();
    a.e.flush(&mut c, now).unwrap();
    assert!(a.e.st.outbox.is_empty(), "nothing waits behind the refused one");
    assert_eq!(a.e.parked().iter().map(|(p, why)| (p.source.as_str(), why.as_str())).collect::<Vec<_>>(), [("s3", "mailbox_full")]);
    a.sync(&srv, now + 1);
    assert_eq!(a.e.record("alert", "s1").unwrap().body["n"], 4);
    assert_eq!(a.e.effective("alert", "s3").unwrap().body["n"], 3, "what waits is still what it will be");
    srv.set_limits(0, 0);
    a.e.flush(&mut c, now + 2).unwrap();
    assert!(a.e.parked().is_empty());
    a.sync(&srv, now + 3);
    assert_eq!(a.e.record("alert", "s3").unwrap().body["n"], 3);
    let huge = "x".repeat(20 * 1024);
    let r = a.e.write("op-test-huge", "alert", "s4", json!({ "text": huge }), false, 3_600_000, now);
    assert!(matches!(r, Err(orbiters_sync::server::Fail::Refused(ref c)) if c == "item_too_large"));
    assert!(a.e.st.outbox.is_empty());
}

/// B2: a start-up inventory (what a device's local files held when it started) never overwrites what the mailbox has —
/// a deletion made by another device included — and fills only what the mailbox never had.
#[test]
fn a_start_up_value_never_overwrites_a_deletion() {
    let srv = MemServer::default();
    let now = 1_000_000;
    let mut a = first(&srv, now);
    let mut b = Dev::new();
    pair(&srv, &mut a, &mut b, now, false);
    let mut ca = a.conn(&srv);
    a.e.write("op-test-1", "alert", "s1", json!({ "n": 1 }), false, 3_600_000, now).unwrap();
    a.e.flush(&mut ca, now).unwrap();
    a.e.write("op-test-2", "alert", "s1", json!({}), true, 3_600_000, now).unwrap();
    a.e.flush(&mut ca, now).unwrap();
    // b starts with an old local copy of s1 (it never read the mailbox since), and one of s2 nobody has.
    let mut cb = b.conn(&srv);
    assert!(b.e.seed("seed-test-1", "alert", "s1", json!({ "n": 1 }), 3_600_000, now).unwrap());
    assert!(b.e.seed("seed-test-2", "alert", "s2", json!({ "n": 9 }), 3_600_000, now).unwrap());
    b.e.flush(&mut cb, now).unwrap();
    b.sync(&srv, now + 1);
    a.sync(&srv, now + 1);
    assert!(a.e.record("alert", "s1").unwrap().deleted, "the deletion stays");
    assert!(b.e.record("alert", "s1").unwrap().deleted, "b takes the deletion");
    assert_eq!(a.e.record("alert", "s2").unwrap().body["n"], 9, "what nobody had is filled");
    // Known now: a second start-up seeds nothing.
    assert!(!b.e.seed("seed-test-3", "alert", "s1", json!({ "n": 1 }), 3_600_000, now + 2).unwrap());
}

fn alert(d: &mut Dev, srv: &MemServer, op: &str, source: &str, body: serde_json::Value, now: u64) {
    d.e.write(op, "alert", source, body, false, 3_600_000, now).unwrap();
    d.e.flush(&mut d.conn(srv), now).unwrap();
}

/// B4 (VERIFY4): the same PC's state file restored from an earlier copy. Round 5 gave its next change a sequence the server
/// had already applied (for the lost later state), was answered "replay" and counted it as sent: new changes vanished. Now
/// the first read compares the file with the server's floor: what the old file still had to send is asked about only (taken
/// if the server has its receipt, else parked as `restored`, never written as new), and new changes take sequences above
/// the floor.
#[test]
fn a_device_file_restored_from_an_earlier_copy_loses_no_new_change_and_replays_no_old_one() {
    for receipts in [0, 1] {
        let srv = MemServer::default();
        srv.set_limits(receipts, 0);
        let now = 1_000_000;
        let key = *DeviceKey::generate().to_bytes();
        let mut a = first_with(&srv, now, DeviceKey::from_bytes(&key));
        let mut b = Dev::new();
        pair(&srv, &mut a, &mut b, now, false);
        alert(&mut a, &srv, "op-test-r1", "s1", json!({ "n": 1 }), now);
        // The copy is taken while a change waits.
        a.e.write("op-test-r2", "alert", "s4", json!({ "n": 10 }), false, 3_600_000, now).unwrap();
        let copy = a.e.st.clone();
        // The later state sends it and more; then the PC is restored from the copy.
        a.e.flush(&mut a.conn(&srv), now).unwrap();
        alert(&mut a, &srv, "op-test-r3", "s1", json!({ "n": 3 }), now);
        b.sync(&srv, now);
        alert(&mut b, &srv, "op-test-r4", "s4", json!({ "n": 11 }), now);
        let mut r = Dev { e: Engine::new(ctx(), DeviceKey::from_bytes(&key), copy) };
        r.sync(&srv, now + 1);
        alert(&mut r, &srv, "op-test-r5", "s5", json!({ "n": 20 }), now + 1);
        r.e.flush(&mut r.conn(&srv), now + 1).unwrap();
        r.sync(&srv, now + 2);
        b.sync(&srv, now + 2);
        assert_eq!(b.e.record("alert", "s5").map(|x| x.body["n"].clone()), Some(json!(20)), "the new change arrives (receipts {receipts})");
        assert_eq!(b.e.record("alert", "s1").unwrap().body["n"], 3, "nothing older written over it");
        assert!(r.e.st.outbox.is_empty());
        let parked: Vec<_> = r.e.parked().iter().map(|(p, why)| (p.source.as_str(), why.as_str())).collect();
        if receipts == 0 {
            assert!(parked.is_empty(), "its receipt says it was applied: delivered");
        } else {
            assert_eq!(parked, [("s4", "restored")], "no receipt left: listed, not written again");
        }
        assert_eq!(b.e.record("alert", "s4").unwrap().body["n"], 11, "the old change never written over the later one");
    }
}

/// B4 (VERIFY4): a sequence must be in the journal before the write leaves. Round 5 set it in memory, and when that journal
/// write failed a second flush in the same turn sent it anyway.
#[test]
fn a_sequence_is_never_sent_before_it_is_kept() {
    let srv = MemServer::default();
    let now = 1_000_000;
    let mut a = first(&srv, now);
    let refuse = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let r2 = refuse.clone();
    a.e.set_journal(move |_: &State| if r2.load(std::sync::atomic::Ordering::SeqCst) { Err(orbiters_sync::server::Fail::Stopped) } else { Ok(()) });
    a.e.write("op-test-k1", "alert", "s1", json!({ "n": 1 }), false, 3_600_000, now).unwrap();
    refuse.store(true, std::sync::atomic::Ordering::SeqCst);
    let sent = srv.0.lock().unwrap().accepted.len();
    assert!(a.e.flush(&mut a.conn(&srv), now).is_err());
    assert!(a.e.flush(&mut a.conn(&srv), now).is_err());
    assert_eq!(srv.0.lock().unwrap().accepted.len(), sent, "nothing reached the server while the disk refused");
    assert_eq!(a.e.st.outbox[0].seq, None, "the sequence taken back");
    refuse.store(false, std::sync::atomic::Ordering::SeqCst);
    a.e.flush(&mut a.conn(&srv), now).unwrap();
    assert_eq!(srv.0.lock().unwrap().accepted.len(), sent + 1);
}

/// B8 (VERIFY4): parked writes of mixed sizes. A large one parked first used to set "full" for the flush, and a small one
/// behind it was put back without asking, every flush, though it fitted. Now each gets its turn.
#[test]
fn parked_writes_of_mixed_sizes_each_get_their_turn() {
    let srv = MemServer::default();
    let now = 1_000_000;
    let mut a = first(&srv, now);
    alert(&mut a, &srv, "op-test-m1", "w", json!({ "t": "x".repeat(2000) }), now);
    let live: usize = srv.stored(&ctx()).iter().map(|i| i.ciphertext.len()).sum();
    srv.set_bytes_most(live);
    alert(&mut a, &srv, "op-test-m2", "large", json!({ "t": "y".repeat(8000) }), now);
    alert(&mut a, &srv, "op-test-m3", "small", json!({ "t": "z".repeat(300) }), now);
    let mut parked: Vec<_> = a.e.parked().iter().map(|(p, _)| p.source.as_str()).collect();
    parked.sort();
    assert_eq!(parked, ["large", "small"]);
    // Room for the small one only: the large item replaced by a small value.
    alert(&mut a, &srv, "op-test-m4", "w", json!({ "t": "x" }), now);
    a.e.flush(&mut a.conn(&srv), now).unwrap();
    a.sync(&srv, now + 1);
    assert_eq!(a.e.record("alert", "small").map(|r| r.body["t"].as_str().unwrap().len()), Some(300), "the small one went");
    assert_eq!(a.e.parked().iter().map(|(p, why)| (p.source.as_str(), why.as_str())).collect::<Vec<_>>(), [("large", "mailbox_full")]);
}

/// VERIFY4 B5: a success answer of the capability that does not say yes or no was taken for "no" (and cached an hour). It is
/// now "not known" (asked again), never a no.
#[test]
fn a_capability_answer_that_says_neither_yes_nor_no_is_not_known() {
    struct Answer(&'static [u8]);
    impl orbiters_sync::remote::Transport for Answer {
        fn call(&self, _: &str, _: &str, _: &[(&str, &str)], _: Option<&[u8]>) -> anyhow::Result<(u16, Vec<u8>)> {
            Ok((200, self.0.to_vec()))
        }
    }
    let key = || DeviceKey::generate();
    assert!(orbiters_sync::remote::Remote::new(Answer(b"{}"), key()).capable().is_err());
    assert!(orbiters_sync::remote::Remote::new(Answer(b"<html>"), key()).capable().is_err());
    assert_eq!(orbiters_sync::remote::Remote::new(Answer(br#"{"enabled":false}"#), key()).capable().ok(), Some(false));
    assert_eq!(orbiters_sync::remote::Remote::new(Answer(br#"{"enabled":true}"#), key()).capable().ok(), Some(true));
}

/// A late retry across a start over made by the same device (model test, seed 9321): its answer was lost, its receipt
/// evicted, then the device started over (a new log) and sent it again. The server keeps the installing device's sequence at
/// a new log, so it is a replay, never applied a second time.
#[test]
fn a_late_retry_across_a_start_over_is_never_applied_twice() {
    struct LoseOnce(orbiters_sync::mem::Conn, bool);
    impl Server for LoseOnce {
        fn log(&mut self, a: Option<u64>, m: u64) -> Result<LogView, orbiters_sync::server::Fail> {
            self.0.log(a, m)
        }
        fn append(&mut self, e: &[orbiters_sync::log::Entry], v: &[orbiters_sync::wire::Envelope], p: Option<&[u8; 16]>) -> Result<(), orbiters_sync::server::Fail> {
            self.0.append(e, v, p)
        }
        fn genesis(&mut self, e: &orbiters_sync::log::Entry, v: &orbiters_sync::wire::Envelope, op: GrantOp, c: &str) -> Result<(), orbiters_sync::server::Fail> {
            self.0.genesis(e, v, op, c)
        }
        fn request_code(&mut self, op: GrantOp) -> Result<(), orbiters_sync::server::Fail> {
            self.0.request_code(op)
        }
        fn answer_reset(&mut self, a: bool, g: &[u8; 32], s: &[u8; 64]) -> Result<(), orbiters_sync::server::Fail> {
            self.0.answer_reset(a, g, s)
        }
        fn envelopes(&mut self) -> Result<Vec<orbiters_sync::wire::Envelope>, orbiters_sync::server::Fail> {
            self.0.envelopes()
        }
        fn items(&mut self, after: u64) -> Result<orbiters_sync::server::Page, orbiters_sync::server::Fail> {
            self.0.items(after)
        }
        fn put(&mut self, e: u64, i: &orbiters_sync::wire::Item, op: &str, seq: u64) -> Result<orbiters_sync::server::Put, orbiters_sync::server::Fail> {
            let r = self.0.put(e, i, op, seq);
            if std::mem::take(&mut self.1) {
                return Err(orbiters_sync::server::Fail::Unreachable); // done, its answer lost
            }
            r
        }
        fn pairing_open(&mut self, n: &str, p: &str) -> Result<orbiters_sync::pairing::Session, orbiters_sync::server::Fail> {
            self.0.pairing_open(n, p)
        }
        fn pairings(&mut self) -> Result<Vec<orbiters_sync::pairing::Session>, orbiters_sync::server::Fail> {
            self.0.pairings()
        }
        fn pairing_step(&mut self, sid: &[u8; 16], st: orbiters_sync::server::Step) -> Result<(), orbiters_sync::server::Fail> {
            self.0.pairing_step(sid, st)
        }
    }
    let srv = MemServer::default();
    srv.set_limits(1, 0);
    let now = 1_000_000;
    let mut a = first(&srv, now);
    let mut b = Dev::new();
    pair(&srv, &mut a, &mut b, now, false);
    a.e.write("op-test-x1", "alert", "s1", json!({ "n": 1 }), false, 3_600_000, now).unwrap();
    assert!(a.e.flush(&mut LoseOnce(a.conn(&srv), true), now).is_err(), "applied, the answer lost");
    alert(&mut b, &srv, "op-test-x2", "other", json!({ "n": 2 }), now);
    // a starts over (b says it was a), and sends again what waits.
    let mut c = a.conn(&srv);
    a.e.request_code(&mut c, GrantOp::Reset).unwrap();
    let code = srv.code(&ctx(), GrantOp::Reset, &a.e.id()).unwrap();
    a.e.genesis(&mut c, GrantOp::Reset, &code, now).unwrap();
    b.sync(&srv, now);
    let shown = b.e.st.pending_reset.clone().unwrap();
    b.e.answer_reset(&mut b.conn(&srv), true, &shown.genesis).unwrap();
    a.sync(&srv, now + 1);
    a.e.flush(&mut a.conn(&srv), now + 1).unwrap();
    let times = srv.0.lock().unwrap().accepted.iter().filter(|x| x.2 == "op-test-x1").count();
    assert_eq!(times, 1, "applied once");
}

/// VERIFY5 B4: two live copies of one device key (a cloned disk, or a restored backup running beside the original) gave the
/// same sequence to different changes; the second was answered "replay" and lost silently. The server now binds a sequence
/// to the first operation that used it: the copy is told (`key_cloned`), writes nothing more, and the person sets it up again.
#[test]
fn a_second_copy_of_a_device_key_is_told_and_writes_nothing_more() {
    let srv = MemServer::default();
    let now = 1_000_000;
    let key = *DeviceKey::generate().to_bytes();
    let mut a = first_with(&srv, now, DeviceKey::from_bytes(&key));
    let mut b = Dev::new();
    pair(&srv, &mut a, &mut b, now, false);
    a.sync(&srv, now);
    let mut copy = Dev { e: Engine::new(ctx(), DeviceKey::from_bytes(&key), a.e.st.clone()) };
    copy.sync(&srv, now);
    alert(&mut a, &srv, "op-test-c1", "s1", json!({ "n": 1 }), now);
    copy.e.write("op-test-c2", "alert", "s2", json!({ "n": 2 }), false, 3_600_000, now).unwrap();
    let r = copy.e.flush(&mut copy.conn(&srv), now);
    assert!(matches!(r, Err(orbiters_sync::server::Fail::Refused(ref c)) if c == "key_cloned"), "{r:?}");
    assert!(copy.e.cloned());
    // A NEW change of this copy would take a fresh sequence: nothing more from it, nothing reaches the server.
    let before = srv.0.lock().unwrap().accepted.len();
    copy.e.write("op-test-c3", "alert", "s3", json!({ "n": 3 }), false, 3_600_000, now).unwrap();
    assert!(copy.e.flush(&mut copy.conn(&srv), now).is_err(), "nothing more from this copy");
    assert_eq!(srv.0.lock().unwrap().accepted.len(), before);
    b.sync(&srv, now + 1);
    assert_eq!(b.e.record("alert", "s1").unwrap().body["n"], 1, "the original's change arrived");
}

/// VERIFY5 B4: a backup holding a queued alert change; the other PC wrote the same value, so the later state consumed it with
/// no write at all (the floor did not move); the other PC then deleted the alert; the backup is restored. The file's MARK,
/// told to the server at every read, says it is older: its queued change is only asked about, never written over the deletion.
#[test]
fn a_restored_file_with_nothing_written_since_is_known_by_its_mark() {
    let srv = MemServer::default();
    let now = 1_000_000;
    let key = *DeviceKey::generate().to_bytes();
    let mut a = first_with(&srv, now, DeviceKey::from_bytes(&key));
    let mut b = Dev::new();
    pair(&srv, &mut a, &mut b, now, false);
    a.sync(&srv, now);
    a.e.write("op-test-m1", "alert", "s1", json!({ "n": 7 }), false, 3_600_000, now).unwrap();
    let copy = a.e.st.clone();
    alert(&mut b, &srv, "op-test-m2", "s1", json!({ "n": 7 }), now);
    a.sync(&srv, now + 1);
    a.e.flush(&mut a.conn(&srv), now + 1).unwrap();
    assert!(a.e.st.outbox.is_empty(), "consumed with no write (the same value)");
    a.sync(&srv, now + 2);
    b.sync(&srv, now + 2);
    b.e.write("op-test-m3", "alert", "s1", json!({}), true, 3_600_000, now + 2).unwrap();
    b.e.flush(&mut b.conn(&srv), now + 2).unwrap();
    let mut r = Dev { e: Engine::new(ctx(), DeviceKey::from_bytes(&key), copy) };
    r.sync(&srv, now + 3);
    r.e.flush(&mut r.conn(&srv), now + 3).unwrap();
    b.sync(&srv, now + 4);
    assert!(b.e.record("alert", "s1").unwrap().deleted, "the deletion stands");
    assert_eq!(r.e.parked().iter().map(|(p, why)| (p.source.as_str(), why.as_str())).collect::<Vec<_>>(), [("s1", "restored")]);
}

/// VERIFY5 B8: with more than 16 changes parked for want of room, an older creation of an alert outside the first 16 could be
/// sent after its newer removal. A change now takes in any parked change of the same item: one pending change per item.
#[test]
fn more_than_16_parked_never_land_an_older_change_after_a_newer_one() {
    let srv = MemServer::default();
    let now = 1_000_000;
    let mut a = first(&srv, now);
    srv.set_limits(0, 1);
    let mut c = a.conn(&srv);
    for i in 0..20 {
        a.e.write(&format!("op-test-p{i:02}"), "alert", &format!("p{i}"), json!({ "n": i }), false, 3_600_000, now).unwrap();
    }
    a.e.flush(&mut c, now).unwrap();
    assert!(a.e.parked().len() >= 19);
    // The person removes the 18th.
    a.e.write("op-test-p17-gone", "alert", "p17", json!({}), true, 3_600_000, now).unwrap();
    srv.set_limits(0, 0);
    for _ in 0..3 {
        a.e.flush(&mut c, now).unwrap();
    }
    a.sync(&srv, now + 1);
    assert!(a.e.record("alert", "p17").is_none_or(|r| r.deleted), "the removal stands");
    assert!(a.e.parked().is_empty() && a.e.st.outbox.is_empty());
}
