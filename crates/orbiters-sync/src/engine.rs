//! One device of one (environment, member) — DESIGN-V2 §2–§7. Deterministic and without I/O of its own: every call takes the
//! server ([`Server`]) and the time, and changes only [`State`], which the owner keeps durably (sealed) after each call. The desktop
//! runs one per account in a single actor (DESIGN-V2 §7); the model test runs several against an adversarial server.
//!
//! What it holds as verified never goes back: the log only extends its head (a fork or a rollback stops it), keys are only added
//! (one per epoch, kept forever), and an item is taken only at a higher version than the one held for its id.

use crate::enc::Hash;
use crate::hlc::{Clock, Hlc};
use crate::ids::DeviceId;
use crate::keys::{DeviceKey, Ring};
use crate::log::{Chain, Ctx, Entry, Op, Refused};
use crate::merge::{self, Record};
use crate::pairing::{self, PairState};
use crate::server::{reset_answer_bytes, Fail, GrantOp, PendingReset, Server, Step};
use crate::wire::{item_id, Envelope, Item, Verdict};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The most operations waiting to be sent (DESIGN-V2 §7); past it a write is refused, visibly.
pub const OUTBOX_MOST: usize = 1000;
/// Failed or cancelled pairings allowed per hour before a pause (DESIGN-V2 §4).
pub const PAIR_FAILURES_PER_HOUR: usize = 5;
const HOUR_MS: u64 = 3600 * 1000;
const PAGES_MOST: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Not in a log (no log yet, or waiting to be added).
    #[default]
    Outside,
    Member,
    /// Removed, or left: keeps what it could read, gets nothing newer.
    Removed,
    /// The log on Orbiters does not extend this device's history: stopped, data kept (DESIGN-V2 §2).
    Mismatch,
    /// The member's devices were reset by another device (a new genesis): stopped, data kept (DESIGN-V2 §5).
    Replaced,
}

/// One id's state here: the highest version verified (kept after expiry), and what it holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub version: u64,
    pub record: Option<Record>,
    pub expires_at: u64,
    /// The device that wrote the version held.
    #[serde(default)]
    pub writer: Option<DeviceId>,
}

/// An operation waiting to be sent: a stable id, so that it is sent once whatever happens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub op_id: String,
    pub kind: String,
    pub source: String,
    pub body: Value,
    pub deleted: bool,
    pub ttl_ms: u64,
    /// The time it was made here (its record's clock).
    pub at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    New,
    Approver,
}

/// This device's side of one pairing session, with every value frozen the first time it was seen (DESIGN-V2 §4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pairing {
    pub role: Role,
    #[serde(with = "crate::ids::b64_16")]
    pub sid: [u8; 16],
    pub new_device: DeviceId,
    pub approver: Option<DeviceId>,
    pub name: String,
    pub platform: String,
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub commit: Option<Hash>,
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub nonce: Option<[u8; 32]>,
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub opening: Option<[u8; 32]>,
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub transcript: Option<Hash>,
    /// New device: Same code was pressed (and sent). Approver: Add was pressed.
    pub pressed: bool,
    pub broken: bool,
    pub done: bool,
}

impl Pairing {
    pub fn code(&self) -> Option<String> {
        self.transcript.as_ref().map(pairing::code)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub chain: Option<Chain>,
    /// Every epoch's key (exported; the whole state is sealed by the platform).
    #[serde(default)]
    pub ring: String,
    pub status: Status,
    pub slots: BTreeMap<String, Slot>,
    pub cursor: u64,
    pub outbox: Vec<Pending>,
    /// Ops sent and accepted, by id (a resend after a crash is recognised): the last ones only.
    #[serde(default)]
    pub sent: Vec<String>,
    pub pairings: Vec<Pairing>,
    pub failures: Vec<u64>,
    pub clock: (u64, u32),
    /// A genesis this device made and waits to see installed (a start over takes 24 h).
    #[serde(default)]
    pub own_genesis: Option<(Entry, String)>,
    /// A start over waiting, as last seen.
    #[serde(default)]
    pub pending_reset: Option<PendingReset>,
    /// When the mailbox was last read whole (from counter 0).
    #[serde(default)]
    pub last_full: u64,
    /// The member has a log on Orbiters (as last seen): joining it, or making the first device.
    #[serde(default)]
    pub log_exists: bool,
}

/// An item that changed here: what it holds now (`None`: gone).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub kind: String,
    pub id: String,
    pub record: Option<Record>,
}

pub struct Engine {
    pub ctx: Ctx,
    key: DeviceKey,
    pub st: State,
    ring: Ring,
    clock: Clock,
    /// Keys this engine made (epoch, key bytes): the model test's ground truth.
    pub made: Vec<(u32, [u8; 32])>,
    /// The next read starts from counter 0 (after a start, a reconnect, a log change; hourly).
    full_due: bool,
    /// Ids whose item was retracted (its writer's removal, learned since, dates it after): the model test's to read.
    pub retracted: Vec<String>,
}

fn slot_key(kind: &str, id: &str) -> String {
    format!("{kind}/{id}")
}

impl Engine {
    pub fn new(ctx: Ctx, key: DeviceKey, st: State) -> Self {
        let ring = crate::ids::from_b64u(&st.ring).ok().and_then(|b| Ring::import(&zeroize::Zeroizing::new(b)).ok()).unwrap_or_default();
        let clock = Clock::resume(&key.id().to_string(), st.clock.0, st.clock.1);
        Self { ctx, key, st, ring, clock, made: Vec::new(), full_due: true, retracted: Vec::new() }
    }

    /// The connection was made again (the event stream reopened): the next catch-up reads the whole mailbox, so that nothing a
    /// server's cursor skipped stays missed (the cursor is a hint only, DESIGN-V2 §6).
    pub fn resync(&mut self) {
        self.full_due = true;
    }

    pub fn id(&self) -> DeviceId {
        self.key.id()
    }

    pub fn key(&self) -> &DeviceKey {
        &self.key
    }

    pub fn ring(&self) -> &Ring {
        &self.ring
    }

    fn set_ring(&mut self, ring: Ring) {
        self.st.ring = crate::ids::b64u(&ring.export());
        self.ring = ring;
    }

    fn remember_made(&mut self, ring: &Ring) {
        if let (Some(e), Some(k)) = (ring.epoch(), ring.epoch().and_then(|e| ring.get(e))) {
            self.made.push((e, *k.bytes()));
        }
    }

    pub fn member(&self) -> bool {
        self.st.status == Status::Member
    }

    /// Members can write once they hold the current epoch's key.
    pub fn ready(&self) -> bool {
        self.member() && self.st.chain.as_ref().is_some_and(|c| self.ring.epoch() == Some(c.epoch()))
    }

    pub fn stopped(&self) -> bool {
        matches!(self.st.status, Status::Mismatch | Status::Replaced)
    }

    // ---- The log, the keys, the mailbox -------------------------------------------------------------------------------------

    /// Catches up: the log from this device's head, the keys, a rekey owed after a leave, and the mailbox. Returns what changed.
    pub fn sync(&mut self, srv: &mut dyn Server, now: u64) -> Result<Vec<Change>, Fail> {
        if self.stopped() {
            return Ok(Vec::new());
        }
        let view = srv.log(self.st.chain.as_ref().map(|c| c.head_seq))?;
        let head_before = self.st.chain.as_ref().map(|c| c.head_hash);
        self.st.log_exists = view.genesis.is_some();
        self.st.pending_reset = view.pending_reset.clone();
        let me = self.id();
        match self.st.chain.as_mut() {
            Some(chain) => match chain.extend_all(view.genesis.as_ref(), &view.entries) {
                Ok(()) => {}
                Err(Refused::Replaced) => {
                    if !self.adopt_own_genesis(srv, &view)? {
                        self.st.status = Status::Replaced;
                    }
                    return Ok(Vec::new());
                }
                Err(_) => {
                    self.st.status = Status::Mismatch;
                    return Ok(Vec::new());
                }
            },
            None => {
                if self.adopt_own_genesis(srv, &view)? {
                    // A first log this device made.
                } else if let Some(p) = self.st.pairings.iter().find(|p| p.role == Role::New && p.pressed && !p.broken) {
                    // Joining: the whole log, verified from genesis, must hold the add of this device by the approver it compared
                    // with, carrying the very transcript it froze.
                    let (t, a) = (p.transcript, p.approver);
                    let full = srv.log(None)?;
                    if let Ok(chain) = Chain::from_entries(&self.ctx, &full.entries) {
                        let added_by = full.entries.iter().find(|e| e.op == Op::Add && e.subject == me).map(|e| e.by);
                        if t.is_some() && chain.transcripts.get(&me) == t.as_ref() && added_by == a {
                            self.st.chain = Some(chain);
                            for p in self.st.pairings.iter_mut().filter(|p| p.role == Role::New) {
                                p.done = true;
                            }
                        }
                    }
                }
            }
        }
        let Some(chain) = self.st.chain.clone() else { return Ok(Vec::new()) };
        let mut retracted = Vec::new();
        if head_before != Some(chain.head_hash) {
            self.full_due = true;
            // Items taken from a writer this device now knows was removed (or left), dated after that: retracted (A3). They were
            // taken before the removal was known (the server may withhold the log); the next whole read brings back what
            // members wrote for those ids. (Model test, seed 1517 of 100-step schedules.)
            let gone: Vec<String> = self
                .st
                .slots
                .iter()
                .filter(|(_, s)| s.writer.and_then(|w| chain.spans.get(&w)).and_then(|sp| sp.gone).is_some_and(|(_, at)| s.version / 1000 > at))
                .map(|(k, _)| k.clone())
                .collect();
            for k in gone {
                self.st.slots.remove(&k);
                let (kind, id) = k.split_once('/').unwrap_or((&k, ""));
                retracted.push(Change { kind: kind.into(), id: id.into(), record: None });
                self.retracted.push(k);
            }
        }
        self.st.status = if chain.is_member(&me) {
            Status::Member
        } else if chain.spans.contains_key(&me) {
            Status::Removed
        } else {
            Status::Outside
        };
        if self.st.status != Status::Member {
            return Ok(Vec::new());
        }
        // Keys: an envelope of the CURRENT epoch, valid against the verified chain, agreeing with every key held. Only the
        // current epoch: a device removed at r was a member only under earlier epochs, so it cannot seal a ring this device
        // would take (model test: a removed key colluding with the server sealed a ring of an epoch it had been in to a device
        // that held no key yet, and the true ring was then refused as disagreeing).
        if self.ring.epoch() != Some(chain.epoch()) {
            let mine = chain.transcripts.get(&me).copied();
            for env in srv.envelopes()? {
                if env.epoch != chain.epoch() {
                    continue;
                }
                let t = env.transcript.and(mine);
                if env.transcript.is_some() && t.is_none() {
                    continue;
                }
                if let Some(r) = env.open(&chain, &self.key, t.as_ref()) {
                    // Every key the one the log committed to (A9): a ring is pinned by the verified log, whoever sealed it.
                    if r.len() > self.ring.len() && r.agrees(&self.ring) && chain.ring_matches(&r) {
                        self.set_ring(r);
                    }
                }
            }
        }
        // A leave waits for a rekey: one member makes it (the log's CAS lets one win).
        if !chain.awaiting_rekey.is_empty() && self.ready() {
            let _ = self.rotate(srv, Op::Rekey, me, now);
        }
        if !self.ready() {
            return Ok(retracted);
        }
        retracted.extend(self.read_items(srv, now)?);
        Ok(retracted)
    }

    fn adopt_own_genesis(&mut self, srv: &mut dyn Server, view: &crate::server::LogView) -> Result<bool, Fail> {
        let Some((g, ring)) = self.st.own_genesis.clone() else { return Ok(false) };
        if view.genesis != Some(g.hash(&self.ctx)) {
            return Ok(false);
        }
        let mut chain = Chain::start(&self.ctx, &g).map_err(|_| Fail::Refused("invalid_entry".into()))?;
        let rest = srv.log(Some(0))?;
        if chain.extend_all(Some(&chain.genesis.clone()), &rest.entries).is_err() {
            return Ok(false);
        }
        let ring = crate::ids::from_b64u(&ring).ok().and_then(|b| Ring::import(&b).ok()).unwrap_or_default();
        // A new log: nothing of the old one is kept but what this device still has to send (the person's own changes).
        let (outbox, sent, failures) = (std::mem::take(&mut self.st.outbox), std::mem::take(&mut self.st.sent), std::mem::take(&mut self.st.failures));
        self.st = State { chain: Some(chain), status: Status::Member, clock: self.clock.last(), failures, outbox, sent, ..State::default() };
        self.set_ring(ring);
        Ok(true)
    }

    fn read_items(&mut self, srv: &mut dyn Server, now: u64) -> Result<Vec<Change>, Fail> {
        let chain = self.st.chain.clone().expect("member");
        let mut changes = Vec::new();
        // A whole read now and then: a cursor a server inflated (model test, seed 1) cannot hide items for longer than that.
        let full = self.full_due || now >= self.st.last_full.saturating_add(HOUR_MS);
        let mut cursor = if full { 0 } else { self.st.cursor };
        let mut unresolved: Option<u64> = None;
        for _ in 0..PAGES_MOST {
            let page = srv.items(cursor)?;
            for (c, item) in &page.items {
                let k = slot_key(&item.header.kind, &item.header.id);
                let held = self.st.slots.get(&k).map_or(0, |s| s.version);
                if item.header.version <= held {
                    continue;
                }
                match item.judge(&chain, &self.ring) {
                    Verdict::Valid(plain) => {
                        let record = match plain {
                            Some(p) => match serde_json::from_slice::<Record>(&p) {
                                Ok(r) => Some(r),
                                Err(_) => continue,
                            },
                            None => None,
                        };
                        if let Some(r) = &record {
                            self.clock.observe(&r.hlc, now);
                        }
                        let live = record.clone().filter(|_| item.header.expires_at > now);
                        self.st.slots.insert(k, Slot { version: item.header.version, record: live.clone(), expires_at: item.header.expires_at, writer: Some(item.header.writer) });
                        changes.push(Change { kind: item.header.kind.clone(), id: item.header.id.clone(), record: live });
                    }
                    Verdict::Unresolved => unresolved = Some(unresolved.map_or(*c, |u| u.min(*c))),
                    Verdict::Invalid => {}
                }
            }
            // The cursor is a hint only (re-reading is always safe): it never passes what is unresolved.
            cursor = cursor.max(page.cursor);
            if !page.more {
                break;
            }
        }
        self.st.cursor = unresolved.map_or(cursor, |u| cursor.min(u.saturating_sub(1)));
        if full {
            self.full_due = false;
            self.st.last_full = now;
        }
        // Expired here too, from the authenticated expiry; the version stays.
        for (k, slot) in self.st.slots.iter_mut() {
            if slot.record.is_some() && slot.expires_at <= now {
                slot.record = None;
                let (kind, id) = k.split_once('/').unwrap_or((k, ""));
                changes.push(Change { kind: kind.into(), id: id.into(), record: None });
            }
        }
        self.st.clock = self.clock.last();
        Ok(changes)
    }

    /// The records of a kind held now.
    pub fn records(&self, kind: &str) -> Vec<&Record> {
        let prefix = format!("{kind}/");
        self.st.slots.iter().filter(|(k, _)| k.starts_with(&prefix)).filter_map(|(_, s)| s.record.as_ref()).collect()
    }

    pub fn record(&self, kind: &str, source: &str) -> Option<&Record> {
        let id = item_id(&self.ring, kind, source)?;
        self.st.slots.get(&slot_key(kind, &id))?.record.as_ref()
    }

    /// Queues a change (DESIGN-V2 §7): the owner keeps the state durably before telling the person it is done. `op_id` makes
    /// it idempotent. Refused when the outbox is full (shown as "not synced yet").
    pub fn write(&mut self, op_id: &str, kind: &str, source: &str, body: Value, deleted: bool, ttl_ms: u64, now: u64) -> Result<(), Fail> {
        if self.st.outbox.iter().any(|p| p.op_id == op_id) || self.st.sent.iter().any(|s| s == op_id) {
            return Ok(());
        }
        if self.st.outbox.len() >= OUTBOX_MOST {
            return Err(Fail::Refused("outbox_full".into()));
        }
        self.st.outbox.push(Pending { op_id: op_id.into(), kind: kind.into(), source: source.into(), body, deleted, ttl_ms, at: now });
        Ok(())
    }

    /// Sends what waits, in order; an op leaves the outbox only once the server took it (or it changed nothing).
    pub fn flush(&mut self, srv: &mut dyn Server, now: u64) -> Result<(), Fail> {
        if !self.ready() {
            return Ok(());
        }
        while let Some(op) = self.st.outbox.first().cloned() {
            self.send(srv, &op, now)?;
            self.st.outbox.remove(0);
            self.st.sent.push(op.op_id);
            let len = self.st.sent.len();
            if len > OUTBOX_MOST {
                self.st.sent.drain(..len - OUTBOX_MOST);
            }
        }
        Ok(())
    }

    fn send(&mut self, srv: &mut dyn Server, op: &Pending, now: u64) -> Result<(), Fail> {
        let chain = self.st.chain.clone().expect("member");
        let id = item_id(&self.ring, &op.kind, &op.source).ok_or(Fail::Refused("no_key".into()))?;
        let k = slot_key(&op.kind, &id);
        let mine = Record { v: 1, source: op.source.clone(), hlc: self.clock.tick(op.at.max(1)), deleted: op.deleted, body: op.body.clone() };
        self.st.clock = self.clock.last();
        for _ in 0..6 {
            let slot = self.st.slots.get(&k).cloned().unwrap_or_default();
            let record = match &slot.record {
                Some(known) => {
                    let merged = merge::merge(merge::rule(&op.kind), known, &mine);
                    if &merged == known {
                        return Ok(());
                    }
                    merged
                }
                None => mine.clone(),
            };
            let version = (slot.version + 1).max(now.saturating_mul(1000));
            let expires_at = now + op.ttl_ms;
            let item = Item::seal(&self.ctx, &self.key, &chain, &self.ring, &op.kind, &id, version, expires_at, Some(&serde_json::to_vec(&record).unwrap_or_default())).map_err(|_| Fail::Refused("seal".into()))?;
            match srv.put(slot.version, &item) {
                Ok(()) => {
                    self.st.slots.insert(k, Slot { version, record: Some(record), expires_at, writer: Some(self.key.id()) });
                    return Ok(());
                }
                Err(Fail::Conflict(stored)) => {
                    // What is stored is taken only if it is this very id, authentic and newer; else the next read decides. (Model
                    // test, seed 81: a conflict answer carrying another id's authentic item was taken for this one.)
                    let stored = stored.filter(|s| s.header.kind == op.kind && s.header.id == id);
                    match stored.map(|s| (s.judge(&chain, &self.ring), s)) {
                        Some((Verdict::Valid(plain), s)) if s.header.version > slot.version => {
                            let record = plain.and_then(|p| serde_json::from_slice::<Record>(&p).ok());
                            self.st.slots.insert(k.clone(), Slot { version: s.header.version, record, expires_at: s.header.expires_at, writer: Some(s.header.writer) });
                        }
                        _ => {
                            self.sync(srv, now)?;
                        }
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Err(Fail::Conflict(None))
    }

    // ---- Membership --------------------------------------------------------------------------------------------------------

    /// Asks for the one-time code a first device or a start over needs (sent by email).
    pub fn request_code(&mut self, srv: &mut dyn Server, op: GrantOp) -> Result<(), Fail> {
        srv.request_code(op)
    }

    /// A first log (no log yet) or a start over (a new log, effective after 24 h unless a member accepts it sooner).
    pub fn genesis(&mut self, srv: &mut dyn Server, op: GrantOp, code: &str, now: u64) -> Result<(), Fail> {
        let me = self.id();
        let ring = Ring::first();
        let entry = Entry::make(&self.ctx, &self.key, 0, [0; 32], Op::Genesis, me, None, 0, now, Some(ring.commit(&self.ctx)));
        let chain = Chain::start(&self.ctx, &entry).map_err(|_| Fail::Refused("invalid_entry".into()))?;
        let env = Envelope::make(&self.ctx, &self.key, &chain, &ring, &me, None).map_err(|_| Fail::Refused("seal".into()))?;
        self.remember_made(&ring);
        srv.genesis(&entry, &env, op, code)?;
        self.st.own_genesis = Some((entry, crate::ids::b64u(&ring.export())));
        // A first log is there at once; a start over when Orbiters installs it.
        let view = srv.log(None)?;
        self.adopt_own_genesis(srv, &view)?;
        Ok(())
    }

    /// A member answers a waiting start over: it was me (immediate) or this was not me (cancelled).
    pub fn answer_reset(&mut self, srv: &mut dyn Server, accept: bool) -> Result<(), Fail> {
        let p = self.st.pending_reset.clone().ok_or(Fail::Refused("no_reset".into()))?;
        let sig = self.key.sign(&reset_answer_bytes(&self.ctx, &p.genesis, accept));
        srv.answer_reset(accept, &p.genesis, &sig)?;
        self.st.pending_reset = None;
        Ok(())
    }

    /// Removes another member (the next epoch's key, sealed to every remaining member, in the same transaction).
    pub fn remove(&mut self, srv: &mut dyn Server, target: &DeviceId, now: u64) -> Result<(), Fail> {
        self.sync(srv, now)?;
        let ok = self.st.chain.as_ref().is_some_and(|c| c.is_member(target)) && *target != self.id();
        if !ok || !self.ready() {
            return Err(Fail::Refused("not_member".into()));
        }
        self.rotate(srv, Op::Remove, *target, now)
    }

    /// Leaves (amendment A1): no new key from the one leaving; a remaining member rekeys. This device forgets its keys.
    pub fn leave(&mut self, srv: &mut dyn Server, now: u64) -> Result<(), Fail> {
        self.sync(srv, now)?;
        let chain = self.st.chain.clone().ok_or(Fail::Refused("not_member".into()))?;
        if !chain.is_member(&self.id()) {
            return Err(Fail::Refused("not_member".into()));
        }
        let e = Entry::make(&self.ctx, &self.key, chain.head_seq + 1, chain.head_hash, Op::Leave, self.id(), None, chain.epoch(), now, None);
        srv.append(std::slice::from_ref(&e), &[], None)?;
        let mut c = chain;
        c.extend(&e).map_err(|_| Fail::Conflict(None))?;
        self.st.chain = Some(c);
        self.st.status = Status::Removed;
        self.set_ring(Ring::default());
        Ok(())
    }

    /// A `remove` (of `subject`) or a `rekey`: the next epoch's key, sealed to every member after the entry.
    fn rotate(&mut self, srv: &mut dyn Server, op: Op, subject: DeviceId, now: u64) -> Result<(), Fail> {
        let chain = self.st.chain.clone().expect("member");
        let ring = self.ring.next();
        let e = Entry::make(&self.ctx, &self.key, chain.head_seq + 1, chain.head_hash, op, subject, None, chain.epoch() + 1, now, Some(ring.commit(&self.ctx)));
        let mut next = chain.clone();
        next.extend(&e).map_err(|_| Fail::Refused("invalid_entry".into()))?;
        let envs = next.roster().iter().map(|d| Envelope::make(&self.ctx, &self.key, &next, &ring, d, None)).collect::<anyhow::Result<Vec<_>>>().map_err(|_| Fail::Refused("seal".into()))?;
        // Made before it is sent: an append the server took but whose answer was lost still made this key.
        self.remember_made(&ring);
        srv.append(std::slice::from_ref(&e), &envs, None)?;
        self.st.chain = Some(next);
        self.set_ring(ring);
        Ok(())
    }

    // ---- Pairing (DESIGN-V2 §4) --------------------------------------------------------------------------------------------

    fn recent_failures(&mut self, now: u64) -> usize {
        self.st.failures.retain(|t| now.saturating_sub(*t) < HOUR_MS);
        self.st.failures.len()
    }

    /// Whether a new pairing may start now (5 failed or cancelled ones per hour, then a pause).
    pub fn may_pair(&mut self, now: u64) -> bool {
        self.recent_failures(now) < PAIR_FAILURES_PER_HOUR
    }

    /// The new device opens its pairing session (a new one replaces any earlier one, on both sides).
    pub fn pair_open(&mut self, srv: &mut dyn Server, name: &str, platform: &str, now: u64) -> Result<(), Fail> {
        if self.member() || !self.may_pair(now) {
            return Err(Fail::Refused("pairing_paused".into()));
        }
        let s = srv.pairing_open(name, platform)?;
        if s.new_device != self.id() || s.name != name || s.platform != platform || s.state != PairState::Offered {
            return Err(Fail::Refused("pairing_order".into()));
        }
        self.st.pairings.retain(|p| p.role != Role::New);
        self.st.pairings.push(Pairing { role: Role::New, sid: s.id, new_device: self.id(), approver: None, name: name.into(), platform: platform.into(), commit: None, nonce: None, opening: None, transcript: None, pressed: false, broken: false, done: false });
        Ok(())
    }

    /// The approver starts comparing with the session `sid` (one commitment, frozen with the claimed name and platform).
    pub fn pair_compare(&mut self, srv: &mut dyn Server, sid: &[u8; 16], now: u64) -> Result<(), Fail> {
        if !self.ready() || !self.may_pair(now) {
            return Err(Fail::Refused("pairing_paused".into()));
        }
        let s = srv.pairings()?.into_iter().find(|s| &s.id == sid).ok_or(Fail::Refused("not_found".into()))?;
        if s.state != PairState::Offered || self.st.chain.as_ref().is_some_and(|c| c.spans.contains_key(&s.new_device)) {
            return Err(Fail::Refused("pairing_order".into()));
        }
        let opening = *crate::keys::random32();
        let commit = pairing::commitment(&self.ctx, sid, &self.id(), &s.new_device, &opening);
        srv.pairing_step(sid, Step::Commit(commit))?;
        self.st.pairings.retain(|p| !(p.role == Role::Approver && p.new_device == s.new_device));
        self.st.pairings.push(Pairing { role: Role::Approver, sid: *sid, new_device: s.new_device, approver: Some(self.id()), name: s.name, platform: s.platform, commit: Some(commit), nonce: None, opening: Some(opening), transcript: None, pressed: false, broken: false, done: false });
        Ok(())
    }

    /// The person cancelled a pairing (on either side): cancelled on the server, counted as a failure (DESIGN-V2 §4 bound).
    pub fn pair_cancel(&mut self, srv: &mut dyn Server, sid: &[u8; 16], now: u64) -> Result<(), Fail> {
        match self.st.pairings.iter().position(|p| &p.sid == sid && !p.broken && !p.done) {
            Some(i) => self.break_pairing(srv, i, now),
            // Not compared here yet (a member refusing a request): the session only.
            None => srv.pairing_step(sid, Step::Cancel)?,
        }
        Ok(())
    }

    /// The devices asking to join that this member has not compared with yet (sessions offered, keys never in the log).
    pub fn offers(&mut self, srv: &mut dyn Server) -> Result<Vec<pairing::Session>, Fail> {
        if !self.ready() {
            return Ok(Vec::new());
        }
        let chain = self.st.chain.clone().expect("member");
        let mine: Vec<[u8; 16]> = self.st.pairings.iter().map(|p| p.sid).collect();
        Ok(srv.pairings()?.into_iter().filter(|s| s.state == PairState::Offered && !chain.spans.contains_key(&s.new_device) && !mine.contains(&s.id)).collect())
    }

    /// Marks a pairing broken (a value changed, a check failed): cancelled on the server, counted.
    fn break_pairing(&mut self, srv: &mut dyn Server, i: usize, now: u64) {
        let sid = self.st.pairings[i].sid;
        self.st.pairings[i].broken = true;
        self.st.failures.push(now);
        let _ = srv.pairing_step(&sid, Step::Cancel);
    }

    /// Moves every pairing of this device one step on (its own steps only), and writes the `add` once both people pressed.
    pub fn pair_advance(&mut self, srv: &mut dyn Server, now: u64) -> Result<(), Fail> {
        if self.st.pairings.iter().all(|p| p.broken || p.done) {
            return Ok(());
        }
        let sessions = srv.pairings()?;
        for i in 0..self.st.pairings.len() {
            let p = self.st.pairings[i].clone();
            if p.broken || p.done {
                continue;
            }
            let Some(s) = sessions.iter().find(|s| s.id == p.sid) else { continue };
            if matches!(s.state, PairState::Cancelled | PairState::Expired) {
                self.break_pairing(srv, i, now);
                continue;
            }
            // Whatever was frozen must be what the server shows now; else it is broken.
            let same = s.new_device == p.new_device
                && (p.approver.is_none() || s.approver == p.approver)
                && (p.commit.is_none() || s.commit == p.commit)
                && (p.nonce.is_none() || s.nonce.is_none() || s.nonce == p.nonce)
                && (p.role != Role::Approver || (s.name == p.name && s.platform == p.platform));
            if !same {
                self.break_pairing(srv, i, now);
                continue;
            }
            match p.role {
                Role::New => {
                    if s.state == PairState::Committed {
                        // Frozen before it is sent: a lost answer sends the very same nonce again.
                        let nonce = p.nonce.unwrap_or_else(|| *crate::keys::random32());
                        let q = &mut self.st.pairings[i];
                        q.approver = s.approver;
                        q.commit = s.commit;
                        q.nonce = Some(nonce);
                        srv.pairing_step(&p.sid, Step::Nonce(nonce))?;
                    } else if matches!(s.state, PairState::Revealed | PairState::ConfirmedNew | PairState::Done) && p.transcript.is_none() {
                        let (Some(a), Some(c), Some(n), Some(o)) = (p.approver, p.commit, p.nonce, s.opening) else {
                            self.break_pairing(srv, i, now);
                            continue;
                        };
                        if pairing::commitment(&self.ctx, &p.sid, &a, &p.new_device, &o) != c {
                            self.break_pairing(srv, i, now);
                            continue;
                        }
                        let q = &mut self.st.pairings[i];
                        q.opening = Some(o);
                        q.transcript = Some(pairing::transcript(&self.ctx, &p.sid, &a, &p.new_device, &p.name, &p.platform, &c, &n, &o));
                    }
                }
                Role::Approver => {
                    if s.state == PairState::Answered {
                        // The nonce is frozen the first time it is seen; a lost reveal is sent again, the same.
                        let (Some(n), Some(o), Some(c)) = (p.nonce.or(s.nonce), p.opening, p.commit) else { continue };
                        let q = &mut self.st.pairings[i];
                        q.nonce = Some(n);
                        q.transcript = Some(pairing::transcript(&self.ctx, &p.sid, &self.key.id(), &p.new_device, &p.name, &p.platform, &c, &n, &o));
                        srv.pairing_step(&p.sid, Step::Reveal(o))?;
                    } else if s.state == PairState::ConfirmedNew && p.pressed {
                        self.try_add(srv, p.sid, &s.confirm, now)?;
                        // The catch-up inside may have changed the list: the rest waits for the next step.
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    /// The new device's person pressed Same code: its signature over the frozen transcript.
    pub fn pair_same_code(&mut self, srv: &mut dyn Server) -> Result<(), Fail> {
        let i = self.st.pairings.iter().position(|p| p.role == Role::New && !p.broken && p.transcript.is_some()).ok_or(Fail::Refused("pairing_order".into()))?;
        let t = self.st.pairings[i].transcript.unwrap();
        let sig = pairing::confirm(&self.ctx, &self.key, &t);
        srv.pairing_step(&self.st.pairings[i].sid, Step::Confirm(sig))?;
        self.st.pairings[i].pressed = true;
        Ok(())
    }

    /// The approver's person pressed Add for `new_device`: the `add` is written once the new device confirmed too (now, or as
    /// soon as it does while the session lives).
    pub fn pair_add(&mut self, srv: &mut dyn Server, new_device: &DeviceId, now: u64) -> Result<(), Fail> {
        let i = self.st.pairings.iter().position(|p| p.role == Role::Approver && &p.new_device == new_device && !p.broken && !p.done && p.transcript.is_some()).ok_or(Fail::Refused("pairing_order".into()))?;
        self.st.pairings[i].pressed = true;
        self.pair_advance(srv, now)
    }

    fn try_add(&mut self, srv: &mut dyn Server, sid: [u8; 16], confirm: &Option<crate::keys::Sig>, now: u64) -> Result<(), Fail> {
        let find = |st: &State| st.pairings.iter().position(|p| p.role == Role::Approver && p.sid == sid);
        let Some(i) = find(&self.st) else { return Ok(()) };
        let p = self.st.pairings[i].clone();
        let (Some(t), Some(sig)) = (p.transcript, confirm) else { return Ok(()) };
        if !pairing::confirmed(&self.ctx, &p.new_device, &t, sig) {
            self.break_pairing(srv, i, now);
            return Ok(());
        }
        self.sync(srv, now)?;
        let Some(i) = find(&self.st) else { return Ok(()) };
        if !self.ready() || self.st.pairings[i].broken || self.st.pairings[i].done {
            return Ok(());
        }
        let chain = self.st.chain.clone().expect("member");
        let e = Entry::make(&self.ctx, &self.key, chain.head_seq + 1, chain.head_hash, Op::Add, p.new_device, Some(t), chain.epoch(), now, None);
        let mut next = chain;
        next.extend(&e).map_err(|_| Fail::Refused("invalid_entry".into()))?;
        let env = Envelope::make(&self.ctx, &self.key, &next, &self.ring, &p.new_device, Some(t)).map_err(|_| Fail::Refused("seal".into()))?;
        match srv.append(std::slice::from_ref(&e), std::slice::from_ref(&env), Some(&p.sid)) {
            Ok(()) => {
                self.st.chain = Some(next);
                self.st.pairings[i].done = true;
                Ok(())
            }
            // The log moved: read it and try again at the next step.
            Err(Fail::Conflict(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// The time this device gives a record now (tests).
    pub fn tick(&mut self, now: u64) -> Hlc {
        self.clock.tick(now)
    }

    /// The roster from this device's verified head (orbiters-link's `Peers::approved`, DESIGN-V2 §2).
    pub fn roster(&self) -> BTreeSet<DeviceId> {
        if self.member() {
            self.st.chain.as_ref().map(Chain::roster).unwrap_or_default()
        } else {
            BTreeSet::new()
        }
    }
}
