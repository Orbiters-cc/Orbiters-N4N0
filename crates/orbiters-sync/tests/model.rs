//! DESIGN-V2 §8: the model test. Two to four simulated devices of one member (one of them also signed in to a second member, the
//! account switch) run random schedules — add (pairing), remove, leave, start over, write, delete, expire, reconnect, crash and
//! restart, account switch — against the honest reference server ([`MemServer`]), with, in half the runs, an ADVERSARY between
//! each device and the server that may drop, delay (serve an old copy), duplicate, reorder and replay anything it saw, fork the
//! log, swap ciphertexts between ids and members, hand out envelopes it made, and lie in every field it can.
//!
//! Invariants, checked after every step on every device:
//! (a) every key a device holds was made by a device's engine, and every item it holds is one the honest server accepted from a
//!     member (so: produced by a member of its verified roster); (b) a removed device never holds a key of a later epoch; (c) what a
//!     device verified never goes back (its head, its keys, its versions); (d) with an honest server every schedule converges and
//!     nothing a device acknowledged is lost; (e) every schedule ends (bounded steps); (f) nothing is ever held or sent under
//!     another account.
//!
//! `MODEL_RUNS` (default 2000) and `MODEL_SEED` (one seed) select the runs. A failure prints its seed and the shortest failing
//! prefix of its schedule.

use orbiters_sync::engine::{Engine, Role, State};
use orbiters_sync::enc::Hash;
use orbiters_sync::keys::DeviceKey;
use orbiters_sync::hlc::Hlc;
use orbiters_sync::log::{Chain, Ctx, Entry, Op};
use orbiters_sync::merge::Record;
use orbiters_sync::mem::{Conn, MemServer, RESET_DELAY_MS};
use orbiters_sync::pairing::{PairState, Session};
use orbiters_sync::server::{Fail, GrantOp, LogView, Page, Server, Step};
use orbiters_sync::wire::{Envelope, Item};
use orbiters_sync::Ring;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashSet};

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

/// What the adversary saw, to replay it later.
#[derive(Default)]
struct Past {
    logs: Vec<LogView>,
    items: Vec<Item>,
    envelopes: Vec<Envelope>,
    sessions: Vec<Session>,
}

/// The adversary between one device and the honest server.
struct Adv<'a> {
    inner: Conn,
    rng: &'a mut Rng,
    on: bool,
    /// This device's real envelopes are withheld (mostly): it stays short of keys, where a rogue ring would matter.
    victim: bool,
    past: &'a mut Past,
    /// Keys the adversary holds: its own, and those of devices removed or gone, with the keys they held then (a removed device
    /// colluding with the server).
    evil: &'a [(DeviceKey, Ring)],
}

impl Adv<'_> {
    fn act(&mut self, p: u64) -> bool {
        self.on && self.rng.chance(p)
    }

    fn pick_evil(&mut self) -> (DeviceKey, Ring) {
        let (k, r) = &self.evil[self.rng.below(self.evil.len() as u64) as usize];
        (DeviceKey::from_bytes(&k.to_bytes()), r.clone())
    }

    /// A real position of the log at which `key` was a member: the log's prefix up to it, and the whole log.
    fn position_of(&mut self, key: &DeviceKey) -> Option<(Chain, Chain)> {
        let entries = self.inner.server().log_entries(&self.inner.ctx);
        let full = Chain::from_entries(&self.inner.ctx, &entries).ok()?;
        let seqs: Vec<u64> = (0..=full.head_seq).filter(|s| full.member_at(&key.id(), *s)).collect();
        if seqs.is_empty() {
            return None;
        }
        let seq = seqs[self.rng.below(seqs.len() as u64) as usize];
        Some((Chain::from_entries(&self.inner.ctx, &entries[..=seq as usize]).ok()?, full))
    }
}

impl Server for Adv<'_> {
    fn log(&mut self, after: Option<u64>) -> Result<LogView, Fail> {
        if self.act(5) {
            return Err(Fail::Unreachable);
        }
        let mut v = self.inner.log(after)?;
        self.past.logs.push(v.clone());
        if self.act(10) && !self.past.logs.is_empty() {
            // An old copy, a cut one, a repeated entry.
            let i = self.rng.below(self.past.logs.len() as u64) as usize;
            v = self.past.logs[i].clone();
        }
        if self.act(8) && !v.entries.is_empty() {
            let cut = self.rng.below(v.entries.len() as u64) as usize;
            v.entries.truncate(cut);
        }
        if self.act(6) {
            // A fork: an entry made by a key the adversary holds, at the end of what it shows.
            let k = self.pick_evil().0;
            let k = &k;
            let (seq, prev) = v.entries.last().map(|e| (e.seq + 1, e.hash(&self.inner.ctx))).unwrap_or((after.map_or(0, |a| a + 1), [0; 32]));
            let op = if self.rng.chance(50) { Op::Add } else { Op::Remove };
            let subject = if op == Op::Add { k.id() } else { self.inner.device };
            v.entries.push(Entry::make(&self.inner.ctx, k, seq, prev, op, subject, Some([7; 32]), 9, 1, (op == Op::Remove).then_some([7; 32])));
        }
        if self.act(4) {
            // Another genesis claimed.
            v.genesis = Some([self.rng.below(255) as u8; 32]);
        }
        if self.act(5) {
            v.pending_reset = None;
        }
        Ok(v)
    }

    fn append(&mut self, entries: &[Entry], envelopes: &[Envelope], pairing: Option<&[u8; 16]>) -> Result<(), Fail> {
        if self.act(6) {
            return Err(Fail::Unreachable);
        }
        let r = self.inner.append(entries, envelopes, pairing);
        if self.act(6) {
            // Done, but said lost.
            return Err(Fail::Unreachable);
        }
        r
    }

    fn genesis(&mut self, entry: &Entry, envelope: &Envelope, op: GrantOp, code: &str) -> Result<(), Fail> {
        self.inner.genesis(entry, envelope, op, code)
    }

    fn request_code(&mut self, op: GrantOp) -> Result<(), Fail> {
        self.inner.request_code(op)
    }

    fn answer_reset(&mut self, accept: bool, genesis: &Hash, sig: &orbiters_sync::keys::Sig) -> Result<(), Fail> {
        self.inner.answer_reset(accept, genesis, sig)
    }

    fn envelopes(&mut self) -> Result<Vec<Envelope>, Fail> {
        if self.act(5) {
            return Err(Fail::Unreachable);
        }
        let mut v = self.inner.envelopes()?;
        if self.on && self.victim && !self.rng.chance(15) {
            v.clear();
        }
        self.past.envelopes.extend(v.iter().cloned());
        if self.act(20) && !self.past.envelopes.is_empty() {
            let i = self.rng.below(self.past.envelopes.len() as u64) as usize;
            v.push(self.past.envelopes[i].clone());
        }
        if self.act(40) {
            // A ring the adversary made, sealed and properly signed by a removed key at a real position where it was a member,
            // served first.
            let k = self.pick_evil().0;
            if let Some((at, _)) = self.position_of(&k) {
                let mut rogue = Ring::first();
                for _ in 0..at.epoch() {
                    rogue = rogue.next();
                }
                if let Ok(e) = Envelope::make(&self.inner.ctx, &k, &at, &rogue, &self.inner.device, None) {
                    v.insert(0, e);
                }
            }
        }
        if self.act(10) {
            v.reverse();
        }
        if self.act(5) {
            v.clear();
        }
        Ok(v)
    }

    fn items(&mut self, after: u64) -> Result<Page, Fail> {
        if self.act(5) {
            return Err(Fail::Unreachable);
        }
        let mut p = self.inner.items(after)?;
        self.past.items.extend(p.items.iter().map(|(_, i)| i.clone()));
        if self.act(20) && !self.past.items.is_empty() {
            // Replays: anything seen, of any member, at a fresh counter.
            for _ in 0..3 {
                let i = self.rng.below(self.past.items.len() as u64) as usize;
                let c = after + 1 + self.rng.below(5);
                p.items.push((c, self.past.items[i].clone()));
            }
        }
        if self.act(15) {
            // The residual of amendment A3: an item forged by a removed key with the keys it held, at a position where it was a
            // member, for an id that exists, at the highest version its removal time allows.
            let (k, ring) = self.pick_evil();
            let stored = self.inner.server().stored(&self.inner.ctx);
            if let (Some((at, full)), false) = (self.position_of(&k), stored.is_empty()) {
                let target = stored[self.rng.below(stored.len() as u64) as usize].header.clone();
                let gone_at = full.spans.get(&k.id()).and_then(|s| s.gone).map(|g| g.1);
                if let (Some(gone_at), true) = (gone_at, ring.get(at.epoch()).is_some()) {
                    let now = self.inner.server().0.lock().unwrap().now;
                    let record = Record { v: 1, source: "forged".into(), hlc: Hlc { ms: gone_at, counter: 0, device: k.id().to_string() }, deleted: false, body: json!({ "forged": true }) };
                    let plain = serde_json::to_vec(&record).unwrap();
                    // At the latest version its removal allows (a residual), or later (never valid), or a tombstone.
                    let version = if self.rng.chance(50) { gone_at * 1000 } else { now * 1000 + 1 };
                    let body = if self.rng.chance(30) { None } else { Some(plain.as_slice()) };
                    if let Ok(item) = Item::seal(&self.inner.ctx, &k, &at, &ring, &target.kind, &target.id, version, now + 3_600_000, body) {
                        p.items.insert(0, (after + 1, item));
                    }
                }
            }
        }
        if self.act(10) {
            // A tombstone (no key needed) by a key that was never a member, at a real position, for an id that exists.
            let stranger = DeviceKey::from_bytes(&self.evil[0].0.to_bytes());
            let stored = self.inner.server().stored(&self.inner.ctx);
            let entries = self.inner.server().log_entries(&self.inner.ctx);
            if let (Ok(chain), false) = (Chain::from_entries(&self.inner.ctx, &entries), stored.is_empty()) {
                let target = stored[self.rng.below(stored.len() as u64) as usize].header.clone();
                let ring = Ring::default();
                let now = self.inner.server().0.lock().unwrap().now;
                if let Ok(item) = Item::seal(&self.inner.ctx, &stranger, &chain, &ring, &target.kind, &target.id, now * 1000 + 7, now + 3_600_000, None) {
                    p.items.insert(0, (after + 1, item));
                }
            }
        }
        if self.act(15) && p.items.len() >= 2 {
            // Swapped ciphertexts, a lied header.
            let (a, b) = (0, p.items.len() - 1);
            let ca = p.items[a].1.ciphertext.clone();
            p.items[a].1.ciphertext = p.items[b].1.ciphertext.clone();
            p.items[b].1.ciphertext = ca;
            p.items[0].1.header.version += 1_000_000;
        }
        if self.act(10) {
            p.items.reverse();
            p.items.extend(p.items.clone());
        }
        if self.act(10) && !p.items.is_empty() {
            p.items.remove(0);
        }
        if self.act(10) {
            p.cursor = self.rng.below(1000);
            p.more = self.rng.chance(30);
        }
        Ok(p)
    }

    fn put(&mut self, expected: u64, item: &Item) -> Result<(), Fail> {
        if self.act(5) {
            return Err(Fail::Unreachable);
        }
        if self.act(5) && !self.past.items.is_empty() {
            // A made-up conflict with something old.
            let i = self.rng.below(self.past.items.len() as u64) as usize;
            return Err(Fail::Conflict(Some(Box::new(self.past.items[i].clone()))));
        }
        let r = self.inner.put(expected, item);
        if self.act(5) {
            return Err(Fail::Unreachable);
        }
        r
    }

    fn pairing_open(&mut self, name: &str, platform: &str) -> Result<Session, Fail> {
        self.inner.pairing_open(name, platform)
    }

    fn pairings(&mut self) -> Result<Vec<Session>, Fail> {
        let mut v = self.inner.pairings()?;
        self.past.sessions.extend(v.iter().cloned());
        if self.act(15) && !v.is_empty() {
            let i = self.rng.below(v.len() as u64) as usize;
            match self.rng.below(5) {
                0 => v[i].nonce = Some([self.rng.below(255) as u8; 32]),
                1 => v[i].opening = Some([self.rng.below(255) as u8; 32]),
                2 => v[i].approver = Some(self.evil[0].0.id()),
                3 => v[i].state = PairState::ConfirmedNew,
                _ => v[i].name = "Not the name you saw".into(),
            }
        }
        if self.act(10) && !self.past.sessions.is_empty() {
            let i = self.rng.below(self.past.sessions.len() as u64) as usize;
            v.push(self.past.sessions[i].clone());
        }
        Ok(v)
    }

    fn pairing_step(&mut self, session: &[u8; 16], step: Step) -> Result<(), Fail> {
        if self.act(5) {
            return Err(Fail::Unreachable);
        }
        self.inner.pairing_step(session, step)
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
    Expire,
    Reconnect,
    Restart,
    Switch,
    Forget,
}

const ACTIONS: [Action; 13] = [Action::Genesis, Action::Pair, Action::Remove, Action::Leave, Action::Reset, Action::ResetAnswer, Action::Write, Action::Delete, Action::Expire, Action::Reconnect, Action::Restart, Action::Switch, Action::Forget];

struct Device {
    /// One engine per member this install signs in as.
    engines: BTreeMap<u64, Engine>,
    current: u64,
    /// Op ids written and acknowledged (kept durably by the engine's state).
    acked: BTreeSet<(u64, String)>,
    /// What it verified last (for invariant c): member → (genesis, head seq, head hash, ring length, versions).
    last: BTreeMap<u64, (Hash, u64, Hash, usize, BTreeMap<String, u64>)>,
}

fn ctx(member: u64) -> Ctx {
    Ctx { env: "production".into(), member }
}

struct World {
    srv: MemServer,
    devices: Vec<Device>,
    now: u64,
    past: Past,
    evil: Vec<(DeviceKey, Ring)>,
    adversarial: bool,
    /// The device whose envelopes the adversary withholds (adversarial runs, every other one).
    victim: Option<usize>,
    /// Residual forgeries (amendment A3) that a device took: counted, not failures.
    residual: usize,
    made: HashSet<[u8; 32]>,
    steps: usize,
    next_op: u64,
}

impl World {
    fn new(n: usize, adversarial: bool) -> Self {
        let srv = MemServer::default();
        srv.set_now(1_000_000);
        let devices = (0..n)
            .map(|_| {
                let key = DeviceKey::generate();
                let bytes = *key.to_bytes();
                let mut engines = BTreeMap::new();
                engines.insert(1, Engine::new(ctx(1), key, State::default()));
                engines.insert(2, Engine::new(ctx(2), DeviceKey::from_bytes(&bytes), State::default()));
                Device { engines, current: 1, acked: BTreeSet::new(), last: BTreeMap::new() }
            })
            .collect();
        World { srv, devices, now: 1_000_000, past: Past::default(), evil: vec![(DeviceKey::generate(), Ring::default())], adversarial, victim: None, residual: 0, made: HashSet::new(), steps: 0, next_op: 0 }
    }

    /// One call of device `d`'s current engine, through the adversary (or not).
    fn with<R>(&mut self, d: usize, rng: &mut Rng, f: impl FnOnce(&mut Engine, &mut dyn Server, u64) -> R) -> R {
        let member = self.devices[d].current;
        let id = self.devices[d].engines[&member].id();
        let conn = self.srv.conn(&ctx(member), id);
        let mut adv = Adv { inner: conn, rng, on: self.adversarial, victim: self.victim == Some(d), past: &mut self.past, evil: &self.evil };
        let now = self.now;
        let e = self.devices[d].engines.get_mut(&member).unwrap();
        let r = f(e, &mut adv, now);
        for (_, k) in e.made.drain(..) {
            self.made.insert(k);
        }
        let retracted: Vec<String> = e.retracted.drain(..).collect();
        if let Some(last) = self.devices[d].last.get_mut(&member) {
            for k in retracted {
                last.4.remove(&k);
            }
        }
        r
    }

    fn members(&self, member: u64) -> Vec<usize> {
        (0..self.devices.len()).filter(|d| self.devices[*d].current == member && self.devices[*d].engines[&member].member()).collect()
    }

    fn step(&mut self, rng: &mut Rng, action: Action) {
        self.steps += 1;
        self.now += 1 + rng.below(60_000);
        self.srv.set_now(self.now);
        let n = self.devices.len();
        let d = rng.below(n as u64) as usize;
        let member = self.devices[d].current;
        match action {
            Action::Genesis => {
                if self.srv.chain(&ctx(member)).is_none() {
                    let _ = self.with(d, rng, |e, s, _| e.request_code(s, GrantOp::Genesis));
                    let id = self.devices[d].engines[&member].id();
                    if let Some(code) = self.srv.code(&ctx(member), GrantOp::Genesis, &id) {
                        let _ = self.with(d, rng, |e, s, now| e.genesis(s, GrantOp::Genesis, &code, now));
                    }
                }
            }
            Action::Pair => {
                let approvers = self.members(member);
                if approvers.is_empty() || self.devices[d].engines[&member].member() {
                    return;
                }
                let a = approvers[rng.below(approvers.len() as u64) as usize];
                let _ = self.with(d, rng, |e, s, now| e.pair_open(s, "New one", "windows", now));
                let sid = self.devices[d].engines[&member].st.pairings.iter().find(|p| p.role == Role::New && !p.broken).map(|p| p.sid);
                let Some(sid) = sid else { return };
                let _ = self.with(a, rng, |e, s, now| e.pair_compare(s, &sid, now));
                for _ in 0..3 {
                    let _ = self.with(d, rng, |e, s, now| e.pair_advance(s, now));
                    let _ = self.with(a, rng, |e, s, now| e.pair_advance(s, now));
                }
                // The person compares the two codes, and presses only when they match.
                let new_code = self.devices[d].engines[&member].st.pairings.iter().find(|p| p.role == Role::New && p.sid == sid).and_then(|p| p.code());
                let new_id = self.devices[d].engines[&member].id();
                let app_code = self.devices[a].engines[&member].st.pairings.iter().find(|p| p.role == Role::Approver && p.sid == sid).and_then(|p| p.code());
                if new_code.is_some() && new_code == app_code {
                    let _ = self.with(d, rng, |e, s, _| e.pair_same_code(s));
                    let _ = self.with(a, rng, |e, s, now| e.pair_add(s, &new_id, now));
                    for _ in 0..3 {
                        let _ = self.with(a, rng, |e, s, now| e.pair_advance(s, now));
                        let _ = self.with(d, rng, |e, s, now| e.sync(s, now));
                    }
                }
            }
            Action::Remove => {
                let ms = self.members(member);
                if ms.len() < 2 || !self.devices[d].engines[&member].member() {
                    return;
                }
                let t = ms[rng.below(ms.len() as u64) as usize];
                if t == d {
                    return;
                }
                let target = self.devices[t].engines[&member].id();
                // A removed device may now collude with the server, with the keys it held.
                let removed = (DeviceKey::from_bytes(&self.devices[t].engines[&member].key().to_bytes()), self.devices[t].engines[&member].ring().clone());
                let _ = self.with(d, rng, |e, s, now| e.remove(s, &target, now));
                // Only a key really out of the log is the adversary's (a current member's key is outside the threat model).
                if self.srv.chain(&ctx(member)).is_some_and(|c| !c.is_member(&target)) {
                    self.evil.push(removed);
                }
            }
            Action::Leave => {
                if self.members(member).len() >= 2 && self.devices[d].engines[&member].member() {
                    let k = (DeviceKey::from_bytes(&self.devices[d].engines[&member].key().to_bytes()), self.devices[d].engines[&member].ring().clone());
                    let _ = self.with(d, rng, |e, s, now| e.leave(s, now));
                    if self.srv.chain(&ctx(member)).is_some_and(|c| !c.is_member(&k.0.id())) {
                        self.evil.push(k);
                    }
                }
            }
            Action::Reset => {
                if self.srv.chain(&ctx(member)).is_some() {
                    let _ = self.with(d, rng, |e, s, _| e.request_code(s, GrantOp::Reset));
                    let id = self.devices[d].engines[&member].id();
                    if let Some(code) = self.srv.code(&ctx(member), GrantOp::Reset, &id) {
                        let _ = self.with(d, rng, |e, s, now| e.genesis(s, GrantOp::Reset, &code, now));
                    }
                }
            }
            Action::ResetAnswer => {
                if rng.chance(50) {
                    // Time passes: a waiting start over takes effect.
                    self.now += RESET_DELAY_MS + 1;
                    self.srv.set_now(self.now);
                } else {
                    let accept = rng.chance(50);
                    let _ = self.with(d, rng, |e, s, now| {
                        let _ = e.sync(s, now);
                        e.answer_reset(s, accept)
                    });
                }
            }
            Action::Write | Action::Delete => {
                if !self.devices[d].engines[&member].member() {
                    return;
                }
                let kind = ["dismissed", "invite", "alert"][rng.below(3) as usize];
                let source = format!("m{member}-s{}", rng.below(4));
                self.next_op += 1;
                let op = format!("op{}", self.next_op);
                let deleted = matches!(action, Action::Delete);
                let body = json!({ "member": member, "n": self.next_op });
                let ttl = 3_600_000 * (1 + rng.below(48));
                let ok = self.with(d, rng, |e, _, now| e.write(&op, kind, &source, body, deleted, ttl, now)).is_ok();
                if ok {
                    self.devices[d].acked.insert((member, op));
                }
                let _ = self.with(d, rng, |e, s, now| e.flush(s, now));
            }
            Action::Expire => {
                self.now += 3_600_000 * rng.below(60);
                self.srv.set_now(self.now);
            }
            Action::Reconnect => {
                let _ = self.with(d, rng, |e, s, now| {
                    e.resync();
                    let _ = e.sync(s, now);
                    let _ = e.pair_advance(s, now);
                    e.flush(s, now)
                });
            }
            Action::Restart => {
                // The process ends: what was kept durably is all there is.
                let st: State = serde_json::from_str(&serde_json::to_string(&self.devices[d].engines[&member].st).unwrap()).unwrap();
                let key = DeviceKey::from_bytes(&self.devices[d].engines[&member].key().to_bytes());
                self.devices[d].engines.insert(member, Engine::new(ctx(member), key, st));
            }
            Action::Switch => {
                self.devices[d].current = if member == 1 { 2 } else { 1 };
            }
            Action::Forget => {
                // The person chooses to leave a stopped or removed state: this account starts again here with a new device key
                // (a key once in a log never joins it again, A6); what it held for the account goes, by their choice.
                let e = &self.devices[d].engines[&member];
                if e.stopped() || e.st.status == orbiters_sync::engine::Status::Removed {
                    self.devices[d].engines.insert(member, Engine::new(ctx(member), DeviceKey::generate(), State::default()));
                    self.devices[d].last.remove(&member);
                    self.devices[d].acked.retain(|(m, _)| *m != member);
                }
            }
        }
    }

    /// The invariants (a), (b), (c), (f) on every device. Err: which broke.
    fn check(&mut self) -> Result<(), String> {
        let accepted: HashSet<(u64, String, String, u64)> = self.srv.0.lock().unwrap().accepted.iter().map(|(c, i)| (c.member, i.header.kind.clone(), i.header.id.clone(), i.header.version)).collect();
        for (di, dev) in self.devices.iter_mut().enumerate() {
            for (member, e) in &dev.engines {
                // (a) keys made by engines only.
                for ep in 0..e.ring().len() as u32 {
                    let k = *e.ring().get(ep).unwrap().bytes();
                    if !self.made.contains(&k) {
                        return Err(format!("(a) device {di} member {member} holds a key nobody made (epoch {ep})"));
                    }
                }
                // (a) items: accepted from a member by the honest server; (f) under this very member.
                for (k, slot) in &e.st.slots {
                    {
                        let r = slot.record.clone().unwrap_or(Record { v: 1, source: format!("m{member}-tombstone"), hlc: Hlc { ms: 0, counter: 0, device: String::new() }, deleted: true, body: json!({ "member": member }) });
                        let (kind, id) = k.split_once('/').unwrap();
                        if !accepted.contains(&(*member, kind.to_string(), id.to_string(), slot.version)) {
                            // Allowed only as amendment A3's stated residual: forged by a key really removed from the log, with the
                            // keys it held, at a position where it was a member, and — on the device's own verified log — either
                            // no later than its removal (by version) or by a key whose removal this device has not seen yet (the
                            // server may withhold the log; model test, seed 907).
                            let span = slot.writer.and_then(|w| e.st.chain.as_ref().and_then(|c| c.spans.get(&w)).cloned());
                            let removed = self.evil.iter().any(|(k, _)| Some(k.id()) == slot.writer);
                            if removed && span.is_some_and(|s| s.gone.is_none_or(|(_, at)| slot.version / 1000 <= at)) {
                                self.residual += 1;
                                continue;
                            }
                            let span = slot.writer.and_then(|w| e.st.chain.as_ref().and_then(|c| c.spans.get(&w)).cloned());
                            return Err(format!(
                                "(a) device {di} member {member} holds {k} v{} the server never accepted (source {}, writer {:?} span {:?}, evil {}, own {})",
                                slot.version,
                                r.source,
                                slot.writer,
                                span,
                                self.evil.iter().any(|(k, _)| Some(k.id()) == slot.writer),
                                slot.writer == Some(e.id())
                            ));
                        }
                        if r.body["member"] != json!(member) || !r.source.starts_with(&format!("m{member}-")) {
                            return Err(format!("(f) device {di} member {member} holds another account's record"));
                        }
                    }
                }
                // (b) a removed device holds no key of an epoch after its removal (same log generation).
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
                // (c) nothing verified goes back (within one log generation).
                if let Some(c) = e.st.chain.as_ref() {
                    let versions: BTreeMap<String, u64> = e.st.slots.iter().map(|(k, s)| (k.clone(), s.version)).collect();
                    if let Some((g, seq, hash, ring_len, old)) = dev.last.get(member) {
                        if *g == c.genesis {
                            if c.head_seq < *seq || c.hash_at(*seq) != Some(*hash) {
                                return Err(format!("(c) device {di} member {member}: head went back"));
                            }
                            if e.ring().len() < *ring_len && e.member() {
                                return Err(format!("(c) device {di} member {member}: keys went back"));
                            }
                            for (k, v) in old {
                                if versions.get(k).is_some_and(|nv| nv < v) {
                                    return Err(format!("(c) device {di} member {member}: {k} went back"));
                                }
                            }
                        }
                    }
                    dev.last.insert(*member, (c.genesis, c.head_seq, c.head_hash, e.ring().len(), versions));
                }
            }
        }
        Ok(())
    }

    /// (d): with an honest server, devices that are members catch up and agree, and nothing they acknowledged is lost.
    fn converge(&mut self, rng: &mut Rng) -> Result<(), String> {
        self.adversarial = false;
        for _ in 0..6 {
            for d in 0..self.devices.len() {
                for member in [1u64, 2] {
                    self.devices[d].current = member;
                    let _ = self.with(d, rng, |e, s, now| {
                        // The server is honest again: every device reconnects (as the app does when its stream reopens).
                        e.resync();
                        let _ = e.sync(s, now);
                        let _ = e.flush(s, now);
                        e.sync(s, now)
                    });
                }
            }
        }
        let accepted: HashSet<(u64, String, String, u64)> = self.srv.0.lock().unwrap().accepted.iter().map(|(c, i)| (c.member, i.header.kind.clone(), i.header.id.clone(), i.header.version)).collect();
        for member in [1u64, 2] {
            let Some(sc) = self.srv.chain(&ctx(member)) else { continue };
            let mut views: Vec<(usize, BTreeMap<String, Option<serde_json::Value>>)> = Vec::new();
            let mut forged = BTreeSet::new();
            for (d, dev) in self.devices.iter().enumerate() {
                let e = &dev.engines[&member];
                if !e.member() || e.st.chain.as_ref().map(|c| c.genesis) != Some(sc.genesis) {
                    continue;
                }
                let c = e.st.chain.as_ref().unwrap();
                if c.head_hash != sc.head_hash {
                    return Err(format!("(d) device {d} member {member} did not reach the log's head"));
                }
                if !e.st.outbox.is_empty() {
                    return Err(format!("(d) device {d} member {member} still holds {} unsent ops", e.st.outbox.len()));
                }
                for (m, op) in &dev.acked {
                    if *m == member && !e.st.sent.contains(op) {
                        return Err(format!("(d) device {d} member {member}: acknowledged {op} lost"));
                    }
                }
                views.push((d, e.st.slots.iter().filter(|(_, s)| s.record.is_some()).map(|(k, s)| (k.clone(), s.record.as_ref().map(|r| r.body.clone()))).collect()));
                // An id where a device holds a residual forgery (A3), live or expired, may legitimately differ: left out of the
                // comparison (model test, seed 79: an expired forgery still outranks the older honest version, as it should).
                for (k, s) in &e.st.slots {
                    let (kind, id) = k.split_once('/').unwrap();
                    if !accepted.contains(&(member, kind.to_string(), id.to_string(), s.version)) {
                        forged.insert(k.clone());
                    }
                }
            }
            for (_, v) in views.iter_mut() {
                v.retain(|k, _| !forged.contains(k));
            }
            if let Some((first, v0)) = views.first() {
                for (d, v) in &views[1..] {
                    if v != v0 {
                        let diff: Vec<String> = v0.keys().chain(v.keys()).filter(|k| v0.get(*k) != v.get(*k)).map(|k| {
                            let at = |x: usize| self.devices[x].engines[&member].st.slots.get(k).map(|s| (s.version, s.writer.map(|w| w.to_string()[..6].to_string()), s.record.as_ref().map(|r| r.body.clone())));
                            let stored = self.srv.stored(&ctx(member)).into_iter().find(|i| format!("{}/{}", i.header.kind, i.header.id) == *k);
                            let judge = |x: usize| {
                                let e = &self.devices[x].engines[&member];
                                stored.as_ref().map(|i| (i.header.version, i.header.log_seq, i.header.epoch, i.header.expires_at, format!("{:?}", i.judge(e.st.chain.as_ref().unwrap(), e.ring())).chars().take(12).collect::<String>(), e.st.chain.as_ref().unwrap().spans.get(&i.header.writer).cloned(), e.ring().len()))
                            };
                            format!("{k}: {:?} vs {:?}; stored judged {:?} vs {:?}; now {}", at(*first), at(*d), judge(*first), judge(*d), self.now)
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
    // Every run starts with a first device, then random actions (more writes and pairings than resets).
    let mut s = vec![Action::Genesis, Action::Pair, Action::Pair];
    for _ in 0..len {
        let weights = [1, 6, 3, 2, 1, 2, 10, 4, 2, 6, 3, 2, 2];
        let total: u64 = weights.iter().sum();
        let mut x = r.below(total);
        for (i, w) in weights.iter().enumerate() {
            if x < *w {
                s.push(ACTIONS[i]);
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
    adversarial: usize,
    steps: usize,
    /// Runs that ended with more than one device of member 1.
    joined: usize,
    /// Log entries the server accepted, by op (genesis, add, remove, leave, rekey), over all runs and members.
    ops: [usize; 5],
    /// Devices that ended stopped (history mismatch or replaced) / removed.
    stopped: usize,
    removed: usize,
    /// Residual forgeries (A3) some device took.
    residual: usize,
    /// Live items the devices agreed on at the end.
    items: usize,
}

/// Runs one schedule; Err with the step that broke an invariant.
fn run(seed: u64, actions: &[Action], stats: &mut Stats) -> Result<(), String> {
    // Keys, nonces and ciphertexts too come from the seed: a run replays exactly.
    orbiters_sync::keys::seed_for_tests(Some(seed.wrapping_mul(0x2545_F491_4F6C_DD1D)));
    let mut rng = Rng(seed);
    let n = 2 + (seed % 3) as usize;
    let adversarial = seed % 2 == 1;
    let mut w = World::new(n, adversarial);
    if adversarial && seed % 4 == 3 {
        w.victim = Some((seed / 4 % n as u64) as usize);
    }
    for (i, a) in actions.iter().enumerate() {
        w.step(&mut rng, *a);
        w.check().map_err(|e| format!("step {i} ({a:?}): {e}"))?;
    }
    // (d) after every schedule, adversarial or not: once the server is honest again, the devices still members converge.
    w.converge(&mut rng).map_err(|e| format!("after the schedule: {e}"))?;
    w.check()?;
    stats.runs += 1;
    stats.adversarial += adversarial as usize;
    stats.steps += w.steps;
    stats.joined += (w.devices.iter().filter(|d| d.engines[&1].member()).count() > 1) as usize;
    stats.residual += w.residual;
    for member in [1u64, 2] {
        for e in w.srv.log_entries(&ctx(member)) {
            stats.ops[e.op as usize] += 1;
        }
        for d in &w.devices {
            let e = &d.engines[&member];
            stats.stopped += e.stopped() as usize;
            stats.removed += (e.st.status == orbiters_sync::engine::Status::Removed) as usize;
        }
    }
    stats.items += w.devices.iter().map(|d| d.engines[&1].records("dismissed").len() + d.engines[&1].records("alert").len() + d.engines[&1].records("invite").len()).max().unwrap_or(0);
    Ok(())
}

#[test]
fn the_model_holds_under_thousands_of_schedules() {
    let runs: u64 = std::env::var("MODEL_RUNS").ok().and_then(|v| v.parse().ok()).unwrap_or(2000);
    let seeds: Vec<u64> = match std::env::var("MODEL_SEED").ok().and_then(|v| v.parse().ok()) {
        Some(s) => vec![s],
        None => (1..=runs).collect(),
    };
    let len: usize = std::env::var("MODEL_STEPS").ok().and_then(|v| v.parse().ok()).unwrap_or(30);
    let mut stats = Stats::default();
    for seed in &seeds {
        let actions = schedule(*seed, len);
        match run(*seed, &actions, &mut stats) {
            Ok(()) => {}
            Err(e) => {
                // Shrink: the shortest failing prefix.
                let mut short = actions.len();
                for len in 1..actions.len() {
                    if run(*seed, &actions[..len], &mut Stats::default()).is_err() {
                        short = len;
                        break;
                    }
                }
                panic!("seed {seed} broke an invariant: {e}\nshortest failing prefix ({short} actions): {:?}", &actions[..short]);
            }
        }
    }
    let s = &stats;
    println!(
        "model: {} runs ({} adversarial), {} steps; log entries genesis {} add {} remove {} leave {} rekey {}; {} runs ended with several devices; devices stopped {}, removed {}; residual forgeries taken {}; items agreed {}",
        s.runs, s.adversarial, s.steps, s.ops[0], s.ops[1], s.ops[2], s.ops[3], s.ops[4], s.joined, s.stopped, s.removed, s.residual, s.items
    );
    // The schedules exercise the protocol: devices added in most runs' final logs, and every other op seen.
    assert!(s.ops[1] * 2 > s.runs && s.ops[2] > 0 && s.ops[3] > 0 && s.ops[4] > 0 && s.residual > 0, "the schedules do not exercise the protocol");
}
