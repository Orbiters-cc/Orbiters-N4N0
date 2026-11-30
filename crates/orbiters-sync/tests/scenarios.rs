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
    let mut a = Dev::new();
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
    d.e.write(&format!("op-{source}-{n}"), "dismissed", source, json!({ "n": n }), false, 3_600_000, now).unwrap();
    d.e.flush(&mut c, now).unwrap();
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
        fn log(&mut self, _: Option<u64>) -> Result<LogView, orbiters_sync::server::Fail> {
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
        fn put(&mut self, e: u64, i: &orbiters_sync::wire::Item, op: &str) -> Result<orbiters_sync::server::Put, orbiters_sync::server::Fail> {
            self.0.put(e, i, op)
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
    let old = LogView { genesis: srv.chain(&ctx()).map(|c| c.genesis), entries: srv.log_entries(&ctx())[..1].to_vec(), pending_reset: None, now: 0 };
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
