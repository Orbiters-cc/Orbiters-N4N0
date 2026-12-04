//! DESIGN-V2 §8 under amendments A15 (the server is honest but curious) and A16 (no decision compares two devices' clocks): the
//! model test. Two to four simulated devices of one member (each also signed in to a second member: the account switch) run
//! seeded schedules — first device, pairing (the person pressing on the code shown), remove, leave, start over and its
//! answers, writes, deletes, a create and a delete while Orbiters cannot be reached, time passing (expiry, physical sweep),
//! reconnects, clean restarts, account switches, starting again, a removed device and a token thief acting through the API —
//! against the honest reference server, through FAULTS: calls that never reach it, answers lost after it committed, and
//! FAIL-STOP crashes at every boundary the engine has with the outside (before and after each request, before and after each
//! write of its state, a torn write keeping the old file). A crashed device is restarted from what its journal kept. Every
//! device's clock is skewed by up to six hours from the others'. A consumer like the desktop's applies each device's effects
//! and acknowledges them (and may crash between the two).
//!
//! Invariants, after every step on every device:
//! (a) every key held was made by an engine; every item held is exactly (same counter, same bytes) one the server accepted;
//! (b) a removed or departed device never holds a key of a later epoch, and no item accepted after its removal is under an
//!     epoch it holds (nothing new readable by it);
//! (c) the verified head, the keys and each id's counter never go back;
//! (d) after every schedule, with the faults off, every device that is a member of the current log reaches its head with an
//!     empty outbox, nothing parked, every write it acknowledged under that log delivered (its id received by the server),
//!     the same live items as the others, and an applied view (the consumer's) equal to what it holds;
//! (e) every schedule ends; (f) nothing held under one member is another's; (g) after every schedule, a device whose key is in a
//! log's roster is a member of it (nobody stranded by a lost answer or a crash); (h) no operation is applied twice;
//! (i) a start-up value (`Engine::seed`) is accepted only where the mailbox held nothing for its item (never over a later
//!     deletion or edit); (j) with no fault in the way, a flush leaves nothing waiting behind a refused operation.
//!
//! Round 7 (VERIFY5-F) adds: a DISK CLONE — a copy of a device's whole state running beside the original, the same key —,
//! more than 16 changes parked for want of room (24 items, a mailbox of 3), restores with nothing written since (the file's
//! mark, A32); and the invariant (m) per writer and item, changes reach the server in the order they were made (a parked
//! older change never lands after a newer one). A cloned key must be told (`key_cloned`) and that copy stop writing.
//!
//! Round 6 (VERIFY4-F) adds: a device's state file RESTORED from an earlier copy (a backup taken at some step, put back
//! later), a journal write REFUSED without the process stopping (a full disk: the engine goes on), items of mixed sizes under
//! a byte budget; and the invariants (k) an acknowledged change of an alert is never silently lost — the writer's item ends
//! with a version the server took after the acknowledgement, or the change is listed as `restored` — and (l) no write reaches
//! the server with a sequence the writer's file did not keep.
//!
//! Round 5 adds the faults that let the ordinary-use blockers through (VERIFY3-F): receipts evicted (a member keeps 1 in a
//! third of the runs: a late retry must still be refused), a full mailbox (4 live items in a fifth of the runs, the protocol's
//! number again before convergence), start-up inventories, the gate withdrawn for a few steps (every route answers
//! `not_found`), a sealed file that cannot be read until the next start, and account switches between a call and its
//! consumer.
//!
//! `MODEL_RUNS` (default 2000), `MODEL_STEPS` (default 30) and `MODEL_SEED` select the runs. A failure prints its seed and the
//! shortest failing prefix.

use orbiters_sync::enc::sha256;
use orbiters_sync::engine::{Engine, Role, State, Status};
use orbiters_sync::keys::DeviceKey;
use orbiters_sync::log::{Ctx, Entry};
use orbiters_sync::mem::{Conn, MemServer, RESET_DELAY_MS};
use orbiters_sync::merge::Record;
use orbiters_sync::pairing::Session;
use orbiters_sync::server::{Fail, GrantOp, LogView, Page, Put, Server, Step};
use orbiters_sync::wire::{Envelope, Item};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

/// SplitMix64: a deterministic stream from a seed.
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

/// The faults of one device's engine: shared by its connection and its journal. Fail-stop: once crashed, everything it tries
/// fails until it is restarted.
struct Faults {
    on: bool,
    down: bool,
    crashed: bool,
    rng: Rng,
    crashes: usize,
    /// Journal writes refused without a crash.
    refused: usize,
}

type F = Arc<Mutex<Faults>>;

impl Faults {
    fn crash(&mut self) -> Fail {
        self.crashed = true;
        self.crashes += 1;
        Fail::Stopped
    }
}

/// The connection to the honest server, through the faults.
struct Faulty {
    inner: Conn,
    f: F,
    /// The gate is withdrawn: every route answers as if it did not exist.
    gate_off: bool,
    /// The writer's file (invariant l) and where a violation is said.
    disk: Arc<Mutex<State>>,
    broken: Arc<Mutex<Option<String>>>,
}

impl Faulty {
    fn before(&self) -> Result<(), Fail> {
        let mut f = self.f.lock().unwrap();
        if f.crashed {
            return Err(Fail::Stopped);
        }
        if self.gate_off {
            return Err(Fail::Refused("not_found".into()));
        }
        if f.down {
            return Err(Fail::Unreachable);
        }
        if f.on {
            if f.rng.chance(2) {
                return Err(Fail::Unreachable);
            }
            if f.rng.chance(2) {
                return Err(f.crash());
            }
        }
        Ok(())
    }
    fn after<T>(&self, r: Result<T, Fail>) -> Result<T, Fail> {
        let mut f = self.f.lock().unwrap();
        if f.on {
            if f.rng.chance(2) {
                return Err(Fail::Unreachable); // done, its answer lost
            }
            if f.rng.chance(2) {
                return Err(f.crash()); // done, then the process stopped
            }
        }
        r
    }
}

macro_rules! through {
    ($self:ident, $call:expr) => {{
        $self.before()?;
        let r = $call;
        $self.after(r)
    }};
}

impl Server for Faulty {
    fn log(&mut self, after: Option<u64>, mark: u64) -> Result<LogView, Fail> {
        through!(self, self.inner.log(after, mark))
    }
    fn append(&mut self, e: &[Entry], v: &[Envelope], p: Option<&[u8; 16]>) -> Result<(), Fail> {
        through!(self, self.inner.append(e, v, p))
    }
    fn genesis(&mut self, e: &Entry, v: &Envelope, op: GrantOp, code: &str) -> Result<(), Fail> {
        through!(self, self.inner.genesis(e, v, op, code))
    }
    fn request_code(&mut self, op: GrantOp) -> Result<(), Fail> {
        through!(self, self.inner.request_code(op))
    }
    fn answer_reset(&mut self, accept: bool, g: &[u8; 32], sig: &[u8; 64]) -> Result<(), Fail> {
        through!(self, self.inner.answer_reset(accept, g, sig))
    }
    fn envelopes(&mut self) -> Result<Vec<Envelope>, Fail> {
        through!(self, self.inner.envelopes())
    }
    fn items(&mut self, after: u64) -> Result<Page, Fail> {
        through!(self, self.inner.items(after))
    }
    fn put(&mut self, expected: u64, item: &Item, op: &str, seq: u64) -> Result<Put, Fail> {
        // (l) nothing is sent with a sequence the file did not keep (A26).
        let kept = self.disk.lock().unwrap().next_seq;
        if seq > kept {
            *self.broken.lock().unwrap() = Some(format!("(l) {op} sent with sequence {seq}, the file kept {kept}"));
        }
        let r = through!(self, self.inner.put(expected, item, op, seq));
        if std::env::var("MODEL_TRACE").is_ok() {
            eprintln!("trace put {op} seq {seq} expected {expected} -> {:?}", r.as_ref().map(|p| (p.counter, p.replay, p.floor)).map_err(|e| format!("{e:?}").chars().take(40).collect::<String>()));
        }
        r
    }
    fn pairing_open(&mut self, name: &str, platform: &str) -> Result<Session, Fail> {
        through!(self, self.inner.pairing_open(name, platform))
    }
    fn pairings(&mut self) -> Result<Vec<Session>, Fail> {
        through!(self, self.inner.pairings())
    }
    fn pairing_step(&mut self, sid: &[u8; 16], step: Step) -> Result<(), Fail> {
        through!(self, self.inner.pairing_step(sid, step))
    }
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Genesis,
    Pair,
    Remove,
    Leave,
    Reset,
    ResetAnswer,
    Write,
    Delete,
    OfflineCreateDelete,
    Expire,
    Reconnect,
    Restart,
    Switch,
    Forget,
    RemovedWrites,
    Thief,
    Seed,
    GateOff,
    ReadError,
    SwitchMidFlight,
    Backup,
    RestoreOld,
    CloneDisk,
}

const ACTIONS: [(Action, u64); 23] = [
    (Action::Genesis, 1),
    (Action::Pair, 6),
    (Action::Remove, 3),
    (Action::Leave, 2),
    (Action::Reset, 1),
    (Action::ResetAnswer, 2),
    (Action::Write, 10),
    (Action::Delete, 4),
    (Action::OfflineCreateDelete, 2),
    (Action::Expire, 2),
    (Action::Reconnect, 6),
    (Action::Restart, 3),
    (Action::Switch, 2),
    (Action::Forget, 2),
    (Action::RemovedWrites, 1),
    (Action::Thief, 1),
    (Action::Seed, 3),
    (Action::GateOff, 2),
    (Action::ReadError, 1),
    (Action::SwitchMidFlight, 2),
    (Action::Backup, 2),
    (Action::RestoreOld, 1),
    (Action::CloneDisk, 1),
];

/// One account's engine on one device, its journal's file and its faults.
struct Install {
    engine: Engine,
    key: [u8; 32],
    disk: Arc<Mutex<State>>,
    f: F,
    /// The consumer's view: what it applied of the effects (kind/id → record), in the log it was applied under (a start over
    /// begins another view: the old log's items are not this log's).
    applied: BTreeMap<String, Record>,
    applied_log: Option<[u8; 32]>,
    /// Writes acknowledged (Ok), with the genesis they were made under and the server's counter then: source → op id (the
    /// latest per source).
    /// (op id, genesis, the server's counter then, the end of the change's life by the true time.)
    acked: BTreeMap<(String, String), Acked>,
    /// A copy of the app's folder — its file, the consumer's view (the local lists) — and what was acknowledged by then (put
    /// back by `RestoreOld`).
    backup: Option<Backup>,
    /// What it verified last (invariant c): genesis, head seq, head hash, ring length, counters.
    last: Option<([u8; 32], u64, [u8; 32], usize, BTreeMap<String, u64>)>,
    /// Its sealed file could not be read: nothing runs until the next start (the desktop's "Try again").
    unreadable: bool,
}

type Acked = (String, Option<[u8; 32]>, u64, u64);
type Backup = (State, BTreeMap<(String, String), Acked>, BTreeMap<String, Record>, Option<[u8; 32]>);

fn ctx(member: u64) -> Ctx {
    Ctx { env: "production".into(), member }
}

fn journal(disk: Arc<Mutex<State>>, f: F) -> impl FnMut(&State) -> Result<(), Fail> + Send + 'static {
    move |st: &State| {
        let mut ff = f.lock().unwrap();
        if ff.crashed {
            return Err(Fail::Stopped);
        }
        if ff.on && ff.rng.chance(2) {
            match ff.rng.below(4) {
                0 => return Err(ff.crash()), // before the write
                1 => {
                    *disk.lock().unwrap() = st.clone(); // after the write
                    return Err(ff.crash());
                }
                2 => return Err(ff.crash()), // torn: the old file stays
                _ => {
                    ff.refused += 1;
                    return Err(Fail::Stopped); // refused (a full disk): the old file stays, the process goes on
                }
            }
        }
        *disk.lock().unwrap() = st.clone();
        Ok(())
    }
}

impl Install {
    fn new(member: u64, key: [u8; 32], seed: u64) -> Self {
        let disk = Arc::new(Mutex::new(State::default()));
        let f = Arc::new(Mutex::new(Faults { on: false, down: false, crashed: false, rng: Rng(seed), crashes: 0, refused: 0 }));
        let mut engine = Engine::new(ctx(member), DeviceKey::from_bytes(&key), State::default());
        engine.set_journal(journal(disk.clone(), f.clone()));
        Install { engine, key, disk, f, applied: BTreeMap::new(), applied_log: None, acked: BTreeMap::new(), backup: None, last: None, unreadable: false }
    }

    /// The process starts again: only what the journal kept.
    fn restart(&mut self, member: u64) {
        let st = self.disk.lock().unwrap().clone();
        self.engine = Engine::new(ctx(member), DeviceKey::from_bytes(&self.key), st);
        self.engine.set_journal(journal(self.disk.clone(), self.f.clone()));
        self.f.lock().unwrap().crashed = false;
        self.unreadable = false;
    }
}

struct Device {
    installs: BTreeMap<u64, Install>,
    current: u64,
    /// This device's clock, ahead (or behind) the true time.
    skew: i64,
}

struct World {
    srv: MemServer,
    devices: Vec<Device>,
    now: u64,
    faults: bool,
    made: HashSet<[u8; 32]>,
    /// Removals seen: (member, the removed key, the epochs it held, the server counter at its removal, the log's genesis).
    removals: Vec<(u64, [u8; 32], usize, u64, [u8; 32])>,
    steps: usize,
    next_op: u64,
    seed: u64,
    /// The gate is withdrawn until this step.
    gate_until: usize,
    /// Operation ids of start-up values (invariant i).
    seeds: HashSet<String>,
    /// An invariant broken inside a step (reported by the next check).
    violation: Option<String>,
    /// One broken inside a call (the connection's).
    broken: Arc<Mutex<Option<String>>>,
    restores: usize,
    /// Items per member written to (4; 24 in an eleventh of the runs, with a mailbox of 3: many parked).
    sources: u64,
    /// Keys with more than one live copy (disk clones).
    cloned_keys: HashSet<[u8; 32]>,
}

impl World {
    fn new(n: usize, faults: bool, seed: u64) -> Self {
        let srv = MemServer::default();
        srv.set_now(1_000_000_000);
        let mut r = Rng(seed ^ 0x5EED);
        let devices = (0..n)
            .map(|d| {
                let mut installs = BTreeMap::new();
                for member in [1u64, 2] {
                    installs.insert(member, Install::new(member, *DeviceKey::generate().to_bytes(), seed.wrapping_mul(31).wrapping_add((d * 2) as u64 + member)));
                }
                let skew = r.below(12 * 3600 * 1000) as i64 - 6 * 3600 * 1000;
                Device { installs, current: 1, skew }
            })
            .collect();
        // Receipts evicted almost at once in a third of the runs, a small mailbox in a fifth.
        srv.set_limits(if seed % 3 == 0 { 1 } else { 0 }, if seed % 5 == 0 { 4 } else { 0 });
        // Items of mixed sizes under a small byte budget in a seventh of the runs (B8).
        if seed % 7 == 0 {
            srv.set_bytes_most(14_000);
        }
        // Many items for a mailbox of 3 in an eleventh: more than 16 changes parked (VERIFY5 B8).
        if seed % 11 == 0 {
            let receipts = srv.0.lock().unwrap().receipts_most;
            srv.set_limits(receipts, 3);
        }
        World { srv, devices, now: 1_000_000_000, faults, made: HashSet::new(), removals: Vec::new(), steps: 0, next_op: 0, seed, gate_until: 0, seeds: HashSet::new(), violation: None, broken: Arc::new(Mutex::new(None)), restores: 0, sources: if seed % 11 == 0 { 24 } else { 4 }, cloned_keys: HashSet::new() }
    }

    fn local(&self, d: usize) -> u64 {
        (self.now as i64 + self.devices[d].skew).max(1) as u64
    }

    /// One call of device `d`'s current engine through its faults; then its consumer applies and acknowledges the effects. A
    /// crash restarts it from its journal.
    fn with<R>(&mut self, d: usize, f: impl FnOnce(&mut Engine, &mut dyn Server, u64) -> Result<R, Fail>) -> Result<R, Fail> {
        let member = self.devices[d].current;
        let now = self.local(d);
        let gate_off = self.steps < self.gate_until;
        let ins = self.devices[d].installs.get_mut(&member).unwrap();
        if ins.unreadable {
            return Err(Fail::Stopped);
        }
        ins.f.lock().unwrap().on = self.faults;
        let mut conn = Faulty { inner: self.srv.conn(&ctx(member), ins.engine.id()), f: ins.f.clone(), gate_off, disk: ins.disk.clone(), broken: self.broken.clone() };
        let r = f(&mut ins.engine, &mut conn, now);
        for (_, k) in ins.engine.made.drain(..) {
            self.made.insert(k);
        }
        if !ins.f.lock().unwrap().crashed {
            // The consumer (as the desktop's actor): apply, then acknowledge.
            let log = ins.engine.st.chain.as_ref().map(|c| c.genesis);
            if log != ins.applied_log {
                ins.applied.clear();
                ins.applied_log = log;
            }
            let effects = ins.engine.effects().to_vec();
            for c in &effects {
                let k = format!("{}/{}", c.kind, c.id);
                match &c.record {
                    Some(r) => ins.applied.insert(k, r.clone()),
                    None => ins.applied.remove(&k),
                };
            }
            let _ = ins.engine.ack_effects(effects.len());
        }
        if ins.f.lock().unwrap().crashed {
            ins.restart(member);
        }
        r
    }

    fn members(&self, member: u64) -> Vec<usize> {
        (0..self.devices.len()).filter(|d| self.devices[*d].current == member && self.devices[*d].installs[&member].engine.member()).collect()
    }

    fn engine(&self, d: usize) -> &Engine {
        &self.devices[d].installs[&self.devices[d].current].engine
    }

    fn step(&mut self, rng: &mut Rng, action: Action) {
        self.steps += 1;
        self.now += 1 + rng.below(60_000);
        self.srv.set_now(self.now);
        let n = self.devices.len();
        let d = rng.below(n as u64) as usize;
        let member = self.devices[d].current;
        let c = ctx(member);
        match action {
            Action::Genesis => {
                if self.srv.chain(&c).is_none() {
                    let _ = self.with(d, |e, s, _| e.request_code(s, GrantOp::Genesis));
                    let id = self.engine(d).id();
                    if let Some(code) = self.srv.code(&c, GrantOp::Genesis, &id) {
                        let _ = self.with(d, |e, s, now| e.genesis(s, GrantOp::Genesis, &code, now));
                    }
                }
            }
            Action::Pair => {
                let approvers = self.members(member);
                if approvers.is_empty() || self.engine(d).member() {
                    return;
                }
                let a = approvers[rng.below(approvers.len() as u64) as usize];
                let _ = self.with(d, |e, s, now| e.sync(s, now).map(|_| ()));
                let _ = self.with(d, |e, s, now| e.pair_open(s, "New one", "windows", now));
                let sid = self.engine(d).st.pairings.iter().rev().find(|p| p.role == Role::New && !p.broken && !p.done).map(|p| p.sid);
                let Some(sid) = sid else { return };
                let _ = self.with(a, |e, s, now| e.pair_compare(s, &sid, now));
                for _ in 0..3 {
                    let _ = self.with(d, |e, s, now| e.pair_advance(s, now));
                    let _ = self.with(a, |e, s, now| e.pair_advance(s, now));
                }
                // The person compares the two codes shown, and presses on those only when they match (in either order).
                let code_n = self.engine(d).st.pairings.iter().find(|p| p.role == Role::New && p.sid == sid).and_then(|p| p.code());
                let code_a = self.engine(a).st.pairings.iter().find(|p| p.role == Role::Approver && p.sid == sid).and_then(|p| p.code());
                if let (Some(cn), Some(ca)) = (code_n, code_a) {
                    if cn == ca {
                        if rng.chance(50) {
                            let _ = self.with(d, |e, s, _| e.pair_same_code(s, &sid, &cn));
                            let _ = self.with(a, |e, s, now| e.pair_add(s, &sid, &ca, now));
                        } else {
                            let _ = self.with(a, |e, s, now| e.pair_add(s, &sid, &ca, now));
                            let _ = self.with(d, |e, s, _| e.pair_same_code(s, &sid, &cn));
                        }
                        for _ in 0..3 {
                            let _ = self.with(a, |e, s, now| e.pair_advance(s, now));
                            let _ = self.with(d, |e, s, now| e.pair_advance(s, now).and_then(|_| e.sync(s, now).map(|_| ())));
                        }
                    }
                }
            }
            Action::Remove => {
                let ms = self.members(member);
                if ms.len() < 2 || !self.engine(d).member() {
                    return;
                }
                let t = ms[rng.below(ms.len() as u64) as usize];
                if t == d {
                    return;
                }
                let target = self.engine(t).id();
                let (key, held) = (self.devices[t].installs[&member].key, self.engine(t).ring().len());
                let _ = self.with(d, |e, s, now| e.remove(s, &target, now));
                self.note_removal(member, &target, key, held);
            }
            Action::Leave => {
                if self.members(member).len() >= 2 && self.engine(d).member() {
                    let (id, key, held) = (self.engine(d).id(), self.devices[d].installs[&member].key, self.engine(d).ring().len());
                    let _ = self.with(d, |e, s, now| e.leave(s, now));
                    self.note_removal(member, &id, key, held);
                }
            }
            Action::Reset => {
                if self.srv.chain(&c).is_some() {
                    let _ = self.with(d, |e, s, _| e.request_code(s, GrantOp::Reset));
                    let id = self.engine(d).id();
                    if let Some(code) = self.srv.code(&c, GrantOp::Reset, &id) {
                        let _ = self.with(d, |e, s, now| e.genesis(s, GrantOp::Reset, &code, now));
                    }
                }
            }
            Action::ResetAnswer => {
                if rng.chance(50) {
                    self.now += RESET_DELAY_MS + 1;
                    self.srv.set_now(self.now);
                } else {
                    let accept = rng.chance(50);
                    let _ = self.with(d, |e, s, now| e.sync(s, now).map(|_| ()));
                    // The answer is bound to the request shown (F11).
                    if let Some(shown) = self.engine(d).st.pending_reset.clone() {
                        let _ = self.with(d, |e, s, _| e.answer_reset(s, accept, &shown.genesis));
                    }
                }
            }
            Action::Write | Action::Delete => self.write(d, rng, matches!(action, Action::Delete)),
            Action::OfflineCreateDelete => {
                // F12: a watch made and stopped while Orbiters cannot be reached.
                let ins = self.devices[d].installs.get_mut(&member).unwrap();
                ins.f.lock().unwrap().down = true;
                let source = format!("m{member}-s{}", rng.below(self.sources));
                self.next_op += 2;
                let (o1, o2) = (format!("op-model-{}", self.next_op - 1), format!("op-model-{}", self.next_op));
                let g = self.engine(d).st.chain.as_ref().map(|c| c.genesis);
                for (op, del) in [(o1, false), (o2, true)] {
                    let body = json!({ "member": member, "n": self.next_op });
                    let (c, until) = (self.counter(member), self.now + 3_600_000 * 24);
                    if self.with(d, |e, _, now| e.write(&op, "alert", &source, body, del, 3_600_000 * 24, now)).is_ok() {
                        self.devices[d].installs.get_mut(&member).unwrap().acked.insert(("alert".into(), source.clone()), (op, g, c, until));
                    }
                }
                let _ = self.with(d, |e, s, now| e.flush(s, now));
                self.devices[d].installs.get_mut(&member).unwrap().f.lock().unwrap().down = false;
            }
            Action::Expire => {
                self.now += 3_600_000 * rng.below(24 * 40);
                self.srv.set_now(self.now);
            }
            Action::Reconnect => {
                let _ = self.with(d, |e, s, now| {
                    e.resync();
                    e.sync(s, now)?;
                    e.pair_advance(s, now)?;
                    e.flush(s, now)
                });
            }
            Action::Restart => {
                let ins = self.devices[d].installs.get_mut(&member).unwrap();
                ins.restart(member);
            }
            Action::Switch => self.devices[d].current = if member == 1 { 2 } else { 1 },
            Action::Forget => {
                let e = self.engine(d);
                if e.stopped() || e.st.status == Status::Removed {
                    let seed = self.seed.wrapping_add(self.steps as u64);
                    self.devices[d].installs.insert(member, Install::new(member, *DeviceKey::generate().to_bytes(), seed));
                }
            }
            Action::RemovedWrites => {
                // A removed device keeps writing through the API: the server refuses it.
                if self.engine(d).st.status == Status::Removed {
                    self.next_op += 1;
                    let op = format!("op-model-{}", self.next_op);
                    let _ = self.with(d, |e, _, now| e.write(&op, "alert", &format!("m{member}-evil"), json!({ "member": member }), false, 3_600_000, now));
                    let _ = self.with(d, |e, s, now| e.flush(s, now));
                }
            }
            Action::Thief => {
                // Someone with only the sign-in: a key of its own, no code; asks to start over, to join, to write.
                let thief = DeviceKey::generate();
                let mut conn = self.srv.conn(&c, thief.id());
                let mut e = Engine::new(c.clone(), DeviceKey::from_bytes(&thief.to_bytes()), State::default());
                let _ = e.sync(&mut conn, self.now);
                let _ = e.genesis(&mut conn, GrantOp::Reset, "000000", self.now);
                let _ = e.pair_open(&mut conn, "Thief", "windows", self.now);
            }
            Action::Seed => {
                // A start-up inventory: a local copy (perhaps long out of date) offered for an item.
                if !self.engine(d).member() {
                    return;
                }
                let kind = ["dismissed", "invite", "alert"][rng.below(3) as usize];
                let source = format!("m{member}-s{}", rng.below(self.sources));
                self.next_op += 1;
                let op = format!("op-model-{}", self.next_op);
                let body = json!({ "member": member, "n": self.next_op, "seed": true });
                if matches!(self.with(d, |e, _, now| e.seed(&op, kind, &source, body, 3_600_000 * 24, now)), Ok(true)) {
                    self.seeds.insert(op);
                }
                let _ = self.with(d, |e, s, now| e.flush(s, now));
            }
            Action::GateOff => self.gate_until = self.steps + 1 + rng.below(3) as usize,
            Action::ReadError => self.devices[d].installs.get_mut(&member).unwrap().unreadable = true,
            Action::Backup => {
                // A copy of the file, as a backup tool would take it, with what was acknowledged by then.
                let ins = self.devices[d].installs.get_mut(&member).unwrap();
                let st = ins.disk.lock().unwrap().clone();
                ins.backup = Some((st, ins.acked.clone(), ins.applied.clone(), ins.applied_log));
            }
            Action::RestoreOld => {
                // The person puts the earlier copy back (changes made since are gone from this PC by their choice), and the
                // app starts again from it (B4).
                let ins = self.devices[d].installs.get_mut(&member).unwrap();
                if let Some((st, acked, applied, applied_log)) = ins.backup.take() {
                    self.restores += 1;
                    ins.applied = applied;
                    ins.applied_log = applied_log;
                    if std::env::var("MODEL_TRACE").is_ok() {
                        eprintln!("trace restore device {d} member {member}: outbox {:?} parked {:?} sent {:?} next_seq {} acked {:?}", st.outbox.iter().map(|p| (&p.op_id, &p.merged, p.seq)).collect::<Vec<_>>(), st.parked.iter().map(|(p, w)| (&p.op_id, w)).collect::<Vec<_>>(), st.sent, st.next_seq, acked.values().map(|a| &a.0).collect::<Vec<_>>());
                    }
                    *ins.disk.lock().unwrap() = st;
                    ins.acked = acked;
                    ins.last = None;
                    ins.restart(member);
                }
            }
            Action::CloneDisk => {
                // The whole disk of device d copied to another computer, both running (the same keys: A33).
                if self.devices.len() >= 5 {
                    return;
                }
                let mut installs = BTreeMap::new();
                for (m, ins) in &self.devices[d].installs {
                    let seed = self.seed.wrapping_add(self.steps as u64 * 7 + *m);
                    let mut copy = Install::new(*m, ins.key, seed);
                    *copy.disk.lock().unwrap() = ins.disk.lock().unwrap().clone();
                    copy.applied = ins.applied.clone();
                    copy.applied_log = ins.applied_log;
                    copy.restart(*m);
                    self.cloned_keys.insert(ins.key);
                    installs.insert(*m, copy);
                }
                let (current, skew) = (self.devices[d].current, self.devices[d].skew);
                self.devices.push(Device { installs, current, skew });
            }
            Action::SwitchMidFlight => {
                // A call made under one account; the person switches before its consumer ran; the other account works; then
                // the first account's consumer runs (as the desktop's actor of the old account must not: it applies into
                // that account's own view only).
                let other = if member == 1 { 2 } else { 1 };
                let _ = self.with(d, |e, s, now| {
                    e.sync(s, now)?;
                    e.flush(s, now)
                });
                self.devices[d].current = other;
                self.write(d, rng, false);
                self.devices[d].current = member;
                let _ = self.with(d, |e, s, now| e.sync(s, now).map(|_| ()));
                self.devices[d].current = other;
            }
        }
    }

    fn write(&mut self, d: usize, rng: &mut Rng, deleted: bool) {
        let member = self.devices[d].current;
        if !self.engine(d).member() {
            return;
        }
        let kind = ["dismissed", "invite", "alert"][rng.below(3) as usize];
        let source = format!("m{member}-s{}", rng.below(self.sources));
        self.next_op += 1;
        let op = format!("op-model-{}", self.next_op);
        // Mixed sizes: mostly small, some of a few KB (B8).
        let pad = "x".repeat(if rng.chance(20) { rng.below(6000) as usize } else { rng.below(40) as usize });
        let body = json!({ "member": member, "n": self.next_op, "pad": pad });
        let ttl = 3_600_000 * (1 + rng.below(24 * 40));
        let g = self.engine(d).st.chain.as_ref().map(|c| c.genesis);
        let (c, until) = (self.counter(member), self.now + ttl.min(orbiters_sync::engine::TTL_MOST));
        if self.with(d, |e, _, now| e.write(&op, kind, &source, body, deleted, ttl, now)).is_ok() {
            self.devices[d].installs.get_mut(&member).unwrap().acked.insert((kind.into(), source), (op, g, c, until));
        }
        let quiet = !self.faults && self.steps >= self.gate_until;
        let ready = self.engine(d).ready() && self.engine(d).floor_checked();
        let flushed = self.with(d, |e, s, now| e.flush(s, now));
        // (j) no fault in the way: everything was sent or parked, nothing waits behind a refusal (B8).
        if quiet && ready && flushed.is_ok() && !self.engine(d).st.outbox.is_empty() {
            self.violation = Some(format!("(j) device {d} member {member}: {} operations wait behind a refused one", self.engine(d).st.outbox.len()));
        }
    }

    /// The member's highest change counter on the server so far.
    fn counter(&self, member: u64) -> u64 {
        self.srv.0.lock().unwrap().accepted.iter().filter(|a| a.0.member == member).map(|a| a.1).max().unwrap_or(0)
    }

    fn note_removal(&mut self, member: u64, id: &orbiters_sync::DeviceId, key: [u8; 32], held: usize) {
        let Some(chain) = self.srv.chain(&ctx(member)) else { return };
        if chain.spans.get(id).is_some_and(|s| s.gone.is_some()) && !self.removals.iter().any(|r| r.1 == key) {
            let counter = self.srv.0.lock().unwrap().accepted.iter().filter(|a| a.0.member == member).map(|a| a.1).max().unwrap_or(0);
            self.removals.push((member, key, held, counter, chain.genesis));
        }
    }

    /// (a), (b), (c), (f) on every device.
    fn check(&mut self) -> Result<(), String> {
        if let Some(v) = self.violation.take().or_else(|| self.broken.lock().unwrap().take()) {
            return Err(v);
        }
        let accepted: BTreeMap<(u64, u64), [u8; 32]> = self.srv.0.lock().unwrap().accepted.iter().map(|(c, n, _, i, _)| ((c.member, *n), sha256(&serde_json::to_vec(i).unwrap()))).collect();
        let accepted_items: Vec<(u64, u64, u32, [u8; 32])> = self.srv.0.lock().unwrap().accepted.iter().map(|(c, n, _, i, g)| (c.member, *n, i.header.epoch, *g)).collect();
        // (h) an operation is applied at most once (a retry after a lost answer never applies it again over a later edit: F07).
        {
            let mut seen = HashSet::new();
            for (c, n, op, _, _) in self.srv.0.lock().unwrap().accepted.iter() {
                if !seen.insert((c.member, op.clone())) {
                    return Err(format!("(h) member {}: operation {op} applied twice (again at counter {n})", c.member));
                }
            }
        }
        // (m) per writer and item, changes reach the server in the order they were made (VERIFY5 B8): a later accepted
        // version never carries an older change of the same writer — keys with a live copy excepted (two writers, A33).
        {
            let cloned: HashSet<orbiters_sync::DeviceId> = self.cloned_keys.iter().map(|k| DeviceKey::from_bytes(k).id()).collect();
            let mut last: BTreeMap<(u64, [u8; 32], orbiters_sync::DeviceId, String, String), (u64, u64)> = BTreeMap::new();
            for (c, n, op, item, g) in self.srv.0.lock().unwrap().accepted.iter() {
                let Some(made) = op.strip_prefix("op-model-").and_then(|x| x.parse::<u64>().ok()) else { continue };
                if cloned.contains(&item.header.writer) {
                    continue;
                }
                let key = (c.member, *g, item.header.writer, item.header.kind.clone(), item.header.id.clone());
                if let Some((before, at)) = last.get(&key) {
                    if made < *before {
                        return Err(format!("(m) member {}: change {op} (made before op-model-{before}, taken at counter {at}) taken after it, at counter {n}", c.member));
                    }
                }
                last.insert(key, (made, *n));
            }
        }
        // (i) a start-up value is taken only where nothing was stored for its item (B2).
        for (c, n, op, item, _) in self.srv.0.lock().unwrap().accepted.iter() {
            if self.seeds.contains(op) && item.header.version != 1 {
                return Err(format!("(i) member {}: a start-up value ({op}) written over version {} (counter {n})", c.member, item.header.version - 1));
            }
        }
        // (b) nothing new under an epoch a removed device holds (in that log).
        for (member, _, held, at, genesis) in &self.removals {
            if let Some((_, n, ep, _)) = accepted_items.iter().find(|(m, n, ep, g)| m == member && g == genesis && n > at && (*ep as usize) < *held) {
                return Err(format!("(b) member {member}: item {n} accepted after a removal under epoch {ep}, which the removed device holds"));
            }
        }
        let trace = std::env::var("MODEL_TRACE").is_ok();
        for (di, dev) in self.devices.iter_mut().enumerate() {
            for (member, ins) in dev.installs.iter_mut() {
                let e = &ins.engine;
                if trace {
                    let disk = ins.disk.lock().unwrap();
                    for (k, s) in &e.st.slots {
                        let on = disk.slots.get(k).map(|d| d.counter);
                        if on != Some(s.counter) {
                            eprintln!("trace step {}: device {di} member {member}: {k} counter {} in memory, {on:?} on disk; outbox {} parked {}", self.steps, s.counter, e.st.outbox.len(), e.st.parked.len());
                        }
                    }
                }
                for ep in 0..e.ring().len() as u32 {
                    if !self.made.contains(e.ring().get(ep).unwrap().bytes()) {
                        return Err(format!("(a) device {di} member {member} holds a key nobody made (epoch {ep})"));
                    }
                }
                for (k, slot) in &e.st.slots {
                    if slot.counter == 0 {
                        continue;
                    }
                    if !accepted.contains_key(&(*member, slot.counter)) {
                        return Err(format!("(a) device {di} member {member} holds {k} at counter {} the server never accepted", slot.counter));
                    }
                    if slot.record.as_ref().is_some_and(|r| r.body.get("member").is_some_and(|m| *m != json!(member)) || !r.source.starts_with(&format!("m{member}-"))) {
                        return Err(format!("(f) device {di} member {member} holds another account's record"));
                    }
                }
                if let (Some(c), Some(sc)) = (e.st.chain.as_ref(), self.srv.chain(&ctx(*member))) {
                    if c.genesis == sc.genesis {
                        if let Some((gone, _)) = sc.spans.get(&e.id()).and_then(|s| s.gone) {
                            let before = sc.epoch_at(gone - 1).unwrap();
                            if e.ring().len() as u32 > before + 1 {
                                return Err(format!("(b) device {di} removed at {gone} holds epoch {}", e.ring().len() - 1));
                            }
                        }
                    }
                }
                // (c) on what the file KEPT (round 6: a journal write may be refused without the process stopping; what was
                // verified in memory only is read again after a restart, and nothing is sent until a write works).
                let kept = ins.disk.lock().unwrap().clone();
                let kept_ring = orbiters_sync::ids::from_b64u(&kept.ring).ok().and_then(|b| orbiters_sync::keys::Ring::import(&b).ok()).map_or(0, |r| r.len());
                let kept_member = kept.status == Status::Member;
                if let Some(c) = kept.chain.as_ref() {
                    let counters: BTreeMap<String, u64> = kept.slots.iter().map(|(k, s)| (k.clone(), s.counter)).collect();
                    if let Some((g, seq, hash, ring_len, old)) = &ins.last {
                        if *g == c.genesis {
                            if c.head_seq < *seq || c.hash_at(*seq) != Some(*hash) {
                                return Err(format!("(c) device {di} member {member}: head went back"));
                            }
                            if kept_ring < *ring_len && kept_member {
                                return Err(format!("(c) device {di} member {member}: keys went back"));
                            }
                            for (k, v) in old {
                                // A counter of 0 is nothing taken (a compare-and-set that found nothing stored): its absence
                                // after a restart is not going back (seed 2267).
                                if counters.get(k).copied().unwrap_or(0) < *v {
                                    return Err(format!("(c) device {di} member {member}: {k} went back"));
                                }
                            }
                        }
                    }
                    ins.last = Some((c.genesis, c.head_seq, c.head_hash, kept_ring, counters));
                }
            }
        }
        Ok(())
    }

    /// (d): with the faults off, the members of the current log catch up and agree, deliver what they acknowledged, and their
    /// consumers applied what they hold.
    fn converge(&mut self) -> Result<(), String> {
        self.faults = false;
        self.gate_until = 0;
        let receipts = self.srv.0.lock().unwrap().receipts_most;
        self.srv.set_limits(receipts, 0);
        self.srv.set_bytes_most(0);
        for dev in self.devices.iter_mut() {
            for (member, ins) in dev.installs.iter_mut() {
                if ins.unreadable {
                    ins.restart(*member);
                }
            }
        }
        for _ in 0..6 {
            for d in 0..self.devices.len() {
                for member in [1u64, 2] {
                    self.devices[d].current = member;
                    let _ = self.with(d, |e, s, now| {
                        e.resync();
                        e.sync(s, now)?;
                        e.flush(s, now)?;
                        e.sync(s, now).map(|_| ())
                    });
                }
            }
        }
        for member in [1u64, 2] {
            let Some(sc) = self.srv.chain(&ctx(member)) else { continue };
            // (g) nobody stranded: a device whose key is in the roster is a member (a lost genesis answer, a lost Same code,
            // a crash between them and the journal: F08).
            for (d, dev) in self.devices.iter().enumerate() {
                let e = &dev.installs[&member].engine;
                if sc.roster().contains(&e.id()) && !e.member() && !e.stopped() {
                    let add = self.srv.log_entries(&ctx(member)).into_iter().find(|x| x.subject == e.id()).map(|x| (x.op, x.seq, x.transcript.map(|t| t[0])));
                    let pairings: Vec<_> = e.st.pairings.iter().map(|p| (p.role, p.transcript.map(|t| t[0]), p.pressed, p.broken, p.done, p.approver.map(|a| a.to_string()[..4].to_string()))).collect();
                    return Err(format!(
                        "(g) device {d} member {member} is in the roster but not a member here ({:?}); own genesis {:?} log {:?}; entry {add:?}; pairings {pairings:?}",
                        e.st.status,
                        e.st.own_genesis.as_ref().map(|(g, _)| g.hash(&ctx(member))[0]),
                        sc.genesis[0]
                    ));
                }
            }
            let mut views: Vec<(usize, BTreeMap<String, (bool, serde_json::Value)>)> = Vec::new();
            for (d, dev) in self.devices.iter().enumerate() {
                let ins = &dev.installs[&member];
                let e = &ins.engine;
                if !e.member() || e.st.chain.as_ref().map(|c| c.genesis) != Some(sc.genesis) {
                    continue;
                }
                if e.st.chain.as_ref().unwrap().head_hash != sc.head_hash {
                    return Err(format!("(d) device {d} member {member} did not reach the log's head"));
                }
                // A copy told that another copy of its key writes stops writing (A33): the person sets it up again.
                if e.cloned() {
                    continue;
                }
                // Parked as `restored` (a restored file's doubtful change, listed) is a legitimate end; nothing else stays.
                let restored = |op: &str| e.parked().iter().any(|(p, why)| why == "restored" && (p.op_id == op || p.merged.iter().any(|m| m == op)));
                if !e.st.outbox.is_empty() || e.st.parked.iter().any(|(_, why)| why != "restored") {
                    return Err(format!("(d) device {d} member {member}: {} unsent, {} parked", e.st.outbox.len(), e.st.parked.len()));
                }
                for ((kind, source), (op, g, c, until)) in &ins.acked {
                    // A restored file's doubtful change is listed for its life, then dropped (it would have expired anyway).
                    if *g != Some(sc.genesis) || restored(op) || self.now >= *until {
                        continue;
                    }
                    // (k) an acknowledged change of an alert (a register: every one makes a new version) is on the server: a
                    // version of its item taken after the acknowledgement (A26: never answered "replay" and lost).
                    let id = orbiters_sync::wire::item_id(e.ring(), kind, source);
                    let taken = self.srv.0.lock().unwrap().accepted.iter().any(|(x, n, _, item, g)| x.member == member && *g == sc.genesis && n > c && item.header.kind == "alert" && Some(&item.header.id) == id.as_ref());
                    if kind == "alert" && !taken {
                        return Err(format!("(k) device {d} member {member}: acknowledged alert {source} ({op}) at counter {c} never reached the server (held {:?})", e.slot(kind, source).map(|s| s.counter)));
                    }
                    if !e.st.sent.contains(op) {
                        let disk = ins.disk.lock().unwrap();
                        return Err(format!(
                            "(d) device {d} member {member}: acknowledged {kind} {source} ({op}) not delivered (sent tail {:?}; disk outbox {:?}; status {:?})",
                            e.st.sent.iter().rev().take(4).collect::<Vec<_>>(),
                            disk.outbox.iter().map(|p| &p.op_id).collect::<Vec<_>>(),
                            e.st.status
                        ));
                    }
                }
                let live: BTreeMap<String, (bool, serde_json::Value)> = e.st.slots.iter().filter_map(|(k, s)| s.record.as_ref().map(|r| (k.clone(), (r.deleted, r.body.clone())))).collect();
                let applied: BTreeMap<String, (bool, serde_json::Value)> = ins.applied.iter().map(|(k, r)| (k.clone(), (r.deleted, r.body.clone()))).collect();
                if live != applied {
                    let diff: Vec<String> = live.keys().chain(applied.keys()).filter(|k| live.get(*k) != applied.get(*k)).map(|k| {
                        let slot = e.st.slots.get(k).map(|s| (s.counter, s.version, s.expires_at));
                        format!("{k}: holds {:?} {slot:?}, applied {:?}, effects waiting {}", live.get(k), applied.get(k), e.st.effects.len())
                    }).collect();
                    return Err(format!("(d) device {d} member {member}: its consumer did not apply what it holds: {diff:?}"));
                }
                views.push((d, live));
            }
            if let Some((first, v0)) = views.first() {
                for (d, v) in &views[1..] {
                    if v != v0 {
                        let diff: Vec<String> = v0.keys().chain(v.keys()).filter(|k| v0.get(*k) != v.get(*k)).map(|k| {
                            let at = |x: usize| self.devices[x].installs[&member].engine.st.slots.get(k).map(|s| (s.counter, s.version, s.expires_at, s.record.as_ref().map(|r| (r.deleted, r.body.clone()))));
                            let stored = self.srv.stored(&ctx(member)).into_iter().find(|i| format!("{}/{}", i.header.kind, i.header.id) == *k).map(|i| (i.header.version, i.header.expires_at));
                            format!("{k}: {:?} vs {:?}; stored {stored:?}; now {}", at(*first), at(*d), self.now)
                        }).collect();
                        return Err(format!("(d) member {member}: devices {first} and {d} hold different items: {diff:?}"));
                    }
                }
            }
        }
        Ok(())
    }
}

fn schedule(seed: u64, len: usize) -> Vec<Action> {
    let mut r = Rng(seed ^ 0xA5A5);
    let mut s = vec![Action::Genesis, Action::Pair, Action::Pair];
    let total: u64 = ACTIONS.iter().map(|(_, w)| w).sum();
    for _ in 0..len {
        let mut x = r.below(total);
        for (a, w) in ACTIONS {
            if x < w {
                s.push(a);
                break;
            }
            x -= w;
        }
    }
    s
}

#[derive(Default)]
struct Stats {
    runs: usize,
    faulty: usize,
    steps: usize,
    ops: [usize; 5],
    crashes: usize,
    accepted: usize,
    stopped: usize,
    removed: usize,
    items: usize,
    seeds_taken: usize,
    seeds_offered: usize,
    seq_replays: usize,
    full_refusals: usize,
    restores: usize,
    restored_parked: usize,
    refused_writes: usize,
    clones_found: usize,
    copies: usize,
}

fn run(seed: u64, actions: &[Action], stats: &mut Stats) -> Result<(), String> {
    orbiters_sync::keys::seed_for_tests(Some(seed.wrapping_mul(0x2545_F491_4F6C_DD1D)));
    let mut rng = Rng(seed);
    let n = 2 + (seed % 3) as usize;
    let faults = seed % 2 == 1;
    let mut w = World::new(n, faults, seed);
    for (i, a) in actions.iter().enumerate() {
        if std::env::var("MODEL_TRACE").is_ok() {
            eprintln!("trace: step {} {a:?}", i + 1);
        }
        w.step(&mut rng, *a);
        w.check().map_err(|e| format!("step {i} ({a:?}): {e}"))?;
    }
    w.converge().map_err(|e| format!("after the schedule: {e}"))?;
    w.check()?;
    stats.runs += 1;
    stats.faulty += faults as usize;
    stats.steps += w.steps;
    {
        let s = w.srv.0.lock().unwrap();
        stats.accepted += s.accepted.len();
        stats.seeds_taken += s.accepted.iter().filter(|a| w.seeds.contains(&a.2)).count();
        stats.seq_replays += s.seq_replays;
        stats.full_refusals += s.full_refusals;
    }
    stats.seeds_offered += w.seeds.len();
    stats.restores += w.restores;
    stats.clones_found += w.srv.clones();
    stats.copies += w.cloned_keys.len();
    for member in [1u64, 2] {
        for e in w.srv.log_entries(&ctx(member)) {
            stats.ops[e.op as usize] += 1;
        }
        for d in &w.devices {
            let ins = &d.installs[&member];
            stats.crashes += ins.f.lock().unwrap().crashes;
            stats.refused_writes += ins.f.lock().unwrap().refused;
            stats.restored_parked += ins.engine.parked().iter().filter(|(_, why)| why == "restored").count();
            stats.stopped += ins.engine.stopped() as usize;
            stats.removed += (ins.engine.st.status == Status::Removed) as usize;
        }
    }
    stats.items += w.devices.iter().map(|d| d.installs[&1].engine.st.slots.values().filter(|s| s.record.is_some()).count()).max().unwrap_or(0);
    Ok(())
}

#[test]
fn the_model_holds_under_thousands_of_schedules() {
    let runs: u64 = std::env::var("MODEL_RUNS").ok().and_then(|v| v.parse().ok()).unwrap_or(2000);
    let len: usize = std::env::var("MODEL_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
    let seeds: Vec<u64> = match std::env::var("MODEL_SEED").ok().and_then(|v| v.parse().ok()) {
        Some(s) => vec![s],
        None => (1..=runs).collect(),
    };
    let mut stats = Stats::default();
    for seed in &seeds {
        if std::env::var("MODEL_SEEDLOG").is_ok() {
            eprintln!("seed {seed}");
        }
        let actions = schedule(*seed, len);
        if let Err(e) = run(*seed, &actions, &mut stats) {
            let mut short = actions.len();
            for l in 1..actions.len() {
                if run(*seed, &actions[..l], &mut Stats::default()).is_err() {
                    short = l;
                    break;
                }
            }
            panic!("seed {seed} broke an invariant: {e}\nshortest failing prefix ({short} actions): {:?}", &actions[..short]);
        }
    }
    let s = &stats;
    println!(
        "model: {} runs ({} with faults), {} steps; crashes {}; items accepted {}; log entries genesis {} add {} remove {} leave {} rekey {}; devices stopped {}, removed {}; live items at the end {}; start-up values offered {} taken {}; late retries refused by sequence {}; full-mailbox refusals {}; files restored from a copy {}, their changes left listed as restored {}; journal writes refused {}; disk clones {} (writes refused as another copy's {})",
        s.runs, s.faulty, s.steps, s.crashes, s.accepted, s.ops[0], s.ops[1], s.ops[2], s.ops[3], s.ops[4], s.stopped, s.removed, s.items, s.seeds_offered, s.seeds_taken, s.seq_replays, s.full_refusals, s.restores, s.restored_parked, s.refused_writes, s.copies, s.clones_found
    );
    assert!(s.ops[1] * 2 > s.runs && s.ops[2] > 0 && s.ops[3] > 0 && s.ops[4] > 0 && (s.crashes > 0 || s.faulty == 0), "the schedules do not exercise the protocol");
}
