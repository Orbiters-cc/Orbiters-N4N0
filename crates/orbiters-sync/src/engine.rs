//! One device of one (environment, member) — DESIGN-V2 §2–§7 with amendments A15 (an honest-but-curious server) and A16 (no
//! decision compares two devices' clocks). Deterministic and without I/O of its own: every call takes the server ([`Server`])
//! and this device's clock, and changes only [`State`]. The owner gives it a JOURNAL ([`Engine::set_journal`]): the engine
//! keeps its state through it at every point a crash must not lose (a change queued, a value frozen before it is sent, a
//! page read with its effects, an acknowledgement), and does not send what it could not keep.
//!
//! What it holds as verified never goes back: the log only extends its head (a fork or a rollback stops it), keys are only
//! added (one per epoch, kept forever), and an item is taken only with a server change counter above the one held for its id.
//! Effects of what other devices wrote wait in the state ([`State::effects`]) until the owner applied them and said so.

use crate::enc::Hash;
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

/// The most operations waiting to be sent (DESIGN-V2 §7): operations on one item are merged into one, so this many distinct
/// items; past it a write is refused, and the caller is told.
pub const OUTBOX_MOST: usize = 1000;
/// Failed or cancelled pairings allowed per hour before a pause (DESIGN-V2 §4).
pub const PAIR_FAILURES_PER_HOUR: usize = 5;
/// The longest life a device gives an item: under the server's 30 days with a day of margin (A16).
pub const TTL_MOST: u64 = 29 * 24 * 3600 * 1000;
const HOUR_MS: u64 = 3600 * 1000;
const PAIRING_MS: u64 = 10 * 60 * 1000;
const PAGES_MOST: usize = 200;
const CAS_TRIES: usize = 6;
/// Refused for want of room, tried again per flush at most: in turn, the oldest first, each tried one goes last (B8).
const PARKED_RETRY: usize = 16;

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

/// One id's state here: the server's change counter of the version held (the floor: only a higher one is taken; kept after
/// expiry), its compare-and-set version, and what it holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub version: u64,
    #[serde(default)]
    pub counter: u64,
    pub record: Option<Record>,
    pub expires_at: u64,
    /// The device that wrote the version held.
    #[serde(default)]
    pub writer: Option<DeviceId>,
}

/// An operation waiting to be sent: a stable id (the server answers a retry of it with its first receipt).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub op_id: String,
    pub kind: String,
    pub source: String,
    pub body: Value,
    pub deleted: bool,
    pub ttl_ms: u64,
    /// The ids of earlier operations on the same item merged into this one: delivered with it.
    #[serde(default)]
    pub merged: Vec<String>,
    /// This device's write sequence, given (and kept) before the first attempt: the server applies a sequence at most once,
    /// however long ago, so a retry whose answer was lost never overwrites a later edit (A20). A merged operation gets a new one.
    #[serde(default)]
    pub seq: Option<u64>,
    /// A start-up inventory value (B2): written only where the mailbox holds nothing for the item; if anything is there, it
    /// wins and this is dropped. A later change of the same item replaces it.
    #[serde(default)]
    pub seed: bool,
    /// From a state file the server shows was restored from an earlier copy (A26): it may have been applied already by the
    /// lost later state. Sent only as a question (a sequence certainly applied): taken if the server has its receipt (applied,
    /// delivered), else parked as `restored` (listed), never written as new.
    #[serde(default)]
    pub doubtful: bool,
}

impl Pending {
    fn record(&self) -> Record {
        Record { v: 1, source: self.source.clone(), deleted: self.deleted, body: self.body.clone() }
    }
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
    /// New device: Same code was pressed (kept before the confirmation is sent). Approver: Add was pressed.
    pub pressed: bool,
    pub broken: bool,
    pub done: bool,
    /// Server time when it began here: past ten minutes unfinished, it is broken here too.
    #[serde(default)]
    pub began: u64,
}

impl Pairing {
    pub fn code(&self) -> Option<String> {
        self.transcript.as_ref().map(pairing::code)
    }
}

/// An item that changed here: what it holds now (`None`: gone, expired).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub kind: String,
    pub id: String,
    pub record: Option<Record>,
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
    /// Operations the server refused (too large, malformed: for good; the mailbox full: tried again after the others at each
    /// flush): kept, listed, never blocking the others.
    #[serde(default)]
    pub parked: Vec<(Pending, String)>,
    /// The last write sequence this device gave.
    #[serde(default)]
    pub next_seq: u64,
    /// The owner's notes consumed — written, merged or judged to change nothing — kept until the notes are gone (B3): a note
    /// read again after a crash is never judged again against a later value.
    #[serde(default)]
    pub consumed: Vec<String>,
    /// When each `restored` parked operation was parked (server time): listed for its life, then dropped.
    #[serde(default)]
    pub restored_at: BTreeMap<String, u64>,
    /// How many times this file was kept (A32): told to the server with every read of the log, so a file below what the server
    /// was told is known restored even when nothing was written since.
    #[serde(default)]
    pub mark: u64,
    /// Another copy of this device's key writes too (a cloned disk, a restored backup running beside the original: A33): this
    /// one writes nothing more; the person sets this PC up again (a new key).
    #[serde(default)]
    pub cloned: bool,
    /// Ops sent and accepted, by id: the last ones only.
    #[serde(default)]
    pub sent: Vec<String>,
    pub pairings: Vec<Pairing>,
    pub failures: Vec<u64>,
    /// A genesis this device made, kept BEFORE it is sent (a lost answer or a crash still finds it installed).
    #[serde(default)]
    pub own_genesis: Option<(Entry, String)>,
    /// Earlier geneses this device made and has not seen installed (a later start over does not forget them: one of them may
    /// be the log already, its answer lost; model test, seed 363).
    #[serde(default)]
    pub older_geneses: Vec<(Entry, String)>,
    /// A start over waiting, as last seen.
    #[serde(default)]
    pub pending_reset: Option<PendingReset>,
    /// The server's clock as last heard (Unix ms): expiry and lifetimes are judged by it (A16).
    #[serde(default)]
    pub server_now: u64,
    /// This device's clock when it heard it: the server's time now is estimated with the time elapsed on this one clock alone.
    #[serde(default)]
    pub heard_local: u64,
    /// When the mailbox was last read whole (server time).
    #[serde(default)]
    pub last_full: u64,
    /// The member has a log on Orbiters (as last seen): joining it, or making the first device.
    #[serde(default)]
    pub log_exists: bool,
    /// What other devices changed, read and kept here, waiting for the owner to apply it (F06: delivered until acknowledged).
    #[serde(default)]
    pub effects: Vec<Change>,
}

type Journal = Box<dyn FnMut(&State) -> Result<(), Fail> + Send>;

type RosterSeen = Box<dyn Fn(&BTreeSet<DeviceId>) + Send>;

pub struct Engine {
    pub ctx: Ctx,
    key: DeviceKey,
    pub st: State,
    ring: Ring,
    recoverable: bool,
    journal: Option<Journal>,
    /// Told who the devices are at every save ([`Engine::on_roster`]).
    roster_seen: Option<RosterSeen>,
    /// Keys this engine made (epoch, key bytes): the model test's ground truth, in test builds only.
    #[cfg(any(test, feature = "fake"))]
    pub made: Vec<(u32, [u8; 32])>,
    /// The next read starts from counter 0 (after a start, a reconnect, a log change; hourly).
    full_due: bool,
    /// Whether this file's sequences were compared with the server's floor since it was loaded (A26): nothing is sent before.
    floor_checked: bool,
    /// Journal writes are held for one commit ([`Engine::atomically`]).
    deferred: bool,
    /// The last journal write failed: nothing is sent until one works (A26: never sent before it is kept).
    dirty: bool,
    /// The file's mark when it was loaded, and the last one kept (what the server is told: A32).
    loaded_mark: u64,
    kept_mark: u64,
}

/// How a send ended.
enum Sent {
    Done,
    /// A doubtful operation the server has no receipt of: parked as `restored`.
    Restored,
    /// The server applied sequences this file never gave: it was restored from an earlier copy.
    Rollback(u64),
}

fn slot_key(kind: &str, id: &str) -> String {
    format!("{kind}/{id}")
}

impl Engine {
    pub fn new(ctx: Ctx, key: DeviceKey, st: State) -> Self {
        let ring = crate::ids::from_b64u(&st.ring).ok().and_then(|b| Ring::import(&zeroize::Zeroizing::new(b)).ok()).unwrap_or_default();
        let mark = st.mark;
        Self {
            ctx,
            key,
            st,
            ring,
            recoverable: false,
            journal: None,
            roster_seen: None,
            #[cfg(any(test, feature = "fake"))]
            made: Vec::new(),
            full_due: true,
            floor_checked: false,
            deferred: false,
            dirty: false,
            loaded_mark: mark,
            kept_mark: mark,
        }
    }

    /// Where the state is kept: called with the whole state at every point that must survive a crash. An error stops the
    /// operation there (nothing after it is sent).
    pub fn set_journal(&mut self, journal: impl FnMut(&State) -> Result<(), Fail> + Send + 'static) {
        self.journal = Some(Box::new(journal));
    }

    /// Who hears the verified roster at every save, before the save and before anything else is asked of the server: a removal
    /// takes effect here at the moment it is learnt, not at the end of a turn that still has requests to make.
    pub fn on_roster(&mut self, seen: impl Fn(&BTreeSet<DeviceId>) + Send + 'static) {
        self.roster_seen = Some(Box::new(seen));
    }

    fn persist(&mut self) -> Result<(), Fail> {
        if self.deferred {
            return Ok(());
        }
        if let Some(seen) = &self.roster_seen {
            seen(&self.roster());
        }
        self.st.mark += 1;
        let kept = match self.journal.as_mut() {
            Some(j) => j(&self.st),
            None => Ok(()),
        };
        self.dirty = kept.is_err();
        match kept {
            Ok(()) => self.kept_mark = self.st.mark,
            Err(_) => self.st.mark -= 1,
        }
        kept
    }

    /// Runs `f` with its journal writes held, then keeps the state ONCE: all of it, or — the write failing — none of it (the
    /// state goes back to what it was). For the owner's notes: what a batch wrote and which notes it consumed are kept together.
    pub fn atomically<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R, Fail>) -> Result<R, Fail> {
        let before = self.st.clone();
        self.deferred = true;
        let done = f(self);
        self.deferred = false;
        match done.and_then(|v| self.persist().map(|_| v)) {
            Ok(v) => Ok(v),
            Err(e) => {
                self.st = before;
                Err(e)
            }
        }
    }

    /// ONE compare-and-set of an item on the version this device last read (`expected`), with no merging and no retry: what a
    /// lease needs (A37: a claim, a renewal or a goodbye never lands over a write it did not see). Ok(true): written. Ok(false):
    /// the item changed meanwhile (what is stored now is read into the slot): the caller reads again and decides. An error: the
    /// outcome is not known — the caller reads again (sync) before anything else; a later try is a new operation with a new
    /// sequence, judged on what it then reads. Kept in the journal before it leaves, like every write (A26).
    #[allow(clippy::too_many_arguments)]
    pub fn put_if(&mut self, srv: &mut dyn Server, kind: &str, source: &str, body: Value, deleted: bool, ttl_ms: u64, expected: u64, now: u64) -> Result<bool, Fail> {
        if !self.ready() || !self.floor_checked {
            return Err(Fail::Refused("not_ready".into()));
        }
        if self.st.cloned {
            return Err(Fail::Refused("key_cloned".into()));
        }
        // A change of the same item waiting in the queue would be applied over this one later: not mixed.
        let waits = |p: &Pending| p.kind == kind && p.source == source;
        if self.st.outbox.iter().any(waits) || self.st.parked.iter().any(|(p, why)| why == "mailbox_full" && waits(p)) {
            return Err(Fail::Refused("pending".into()));
        }
        if self.dirty {
            self.persist()?;
        }
        let chain = self.st.chain.clone().expect("member");
        let id = item_id(&self.ring, kind, source).ok_or(Fail::Refused("no_key".into()))?;
        let k = slot_key(kind, &id);
        let slot = self.st.slots.get(&k).cloned().unwrap_or_default();
        if slot.version != expected {
            return Ok(false);
        }
        let record = Record { v: 1, source: source.into(), deleted, body };
        let plain = serde_json::to_vec(&record).unwrap_or_default();
        if plain.len() + 40 > crate::wire::MAX_ITEM {
            return Err(Fail::Refused("item_too_large".into()));
        }
        let expires_at = self.time(now).saturating_add(ttl_ms.min(TTL_MOST));
        let item = Item::seal(&self.ctx, &self.key, &chain, &self.ring, kind, &id, expected + 1, expires_at, Some(&plain)).map_err(|_| Fail::Refused("no_key".into()))?;
        self.st.next_seq += 1;
        if let Err(e) = self.persist() {
            self.st.next_seq -= 1;
            return Err(e);
        }
        match srv.put(expected, &item, &Engine::op_id(), self.st.next_seq) {
            Ok(put) if !put.replay => {
                self.st.effects.push(Change { kind: kind.into(), id: id.clone(), record: Some(record.clone()) });
                self.st.slots.insert(k, Slot { version: expected + 1, counter: put.counter.max(slot.counter), record: Some(record), expires_at, writer: Some(self.key.id()) });
                self.persist()?;
                Ok(true)
            }
            Ok(_) => {
                self.full_due = true;
                Ok(false)
            }
            Err(Fail::Conflict(stored)) => {
                let stored = stored.filter(|s| s.header.kind == kind && s.header.id == id);
                if let Some(s) = stored {
                    if let Verdict::Valid(plain) = s.judge(&chain, &self.ring) {
                        let record = plain.and_then(|p| serde_json::from_slice::<Record>(&p).ok()).filter(|_| s.header.expires_at > self.time(now));
                        if record != slot.record {
                            self.st.effects.push(Change { kind: kind.into(), id: id.clone(), record: record.clone() });
                        }
                        self.st.slots.insert(k, Slot { version: s.header.version, counter: slot.counter, record, expires_at: s.header.expires_at, writer: Some(s.header.writer) });
                        self.persist()?;
                    } else {
                        self.full_due = true;
                    }
                }
                Ok(false)
            }
            Err(Fail::Refused(code)) if code == "key_cloned" => {
                self.st.cloned = true;
                self.persist()?;
                Err(Fail::Refused(code))
            }
            Err(e) => Err(e),
        }
    }

    /// Another copy of this device's key writes too: this one writes nothing more (A33).
    pub fn cloned(&self) -> bool {
        self.st.cloned
    }

    /// Whether this file was compared with the server's floor since it was loaded (nothing is sent before: A26).
    pub fn floor_checked(&self) -> bool {
        self.floor_checked
    }

    /// Whether the owner's note `op` was consumed already (B3).
    pub fn consumed(&self, op: &str) -> bool {
        self.st.consumed.iter().any(|c| c == op)
    }

    /// Records the owner's note `op` as consumed (kept with the next journal write: inside [`Engine::atomically`]).
    pub fn mark_consumed(&mut self, op: &str) {
        if !self.consumed(op) {
            self.st.consumed.push(op.to_string());
        }
    }

    /// Forgets consumed notes that are no longer kept (`live`: the ids still in the notes): they cannot come back.
    pub fn prune_consumed(&mut self, live: &[String]) {
        self.st.consumed.retain(|c| live.contains(c));
    }

    /// One item's slot here (tests and the model).
    pub fn slot(&self, kind: &str, source: &str) -> Option<&Slot> {
        self.st.slots.get(&slot_key(kind, &item_id(&self.ring, kind, source)?))
    }

    /// Once per load, before anything is sent: was this file restored from an earlier copy (A26)?
    fn check_floor(&mut self, view: &crate::server::LogView) -> Result<(), Fail> {
        if !self.floor_checked {
            // A floor above what this file gave, or a mark told above this file's (nothing written since included: A32).
            let floor = view.floor.unwrap_or(0);
            if floor > self.st.next_seq || view.mark.is_some_and(|m| m > self.loaded_mark) {
                self.st.mark = self.st.mark.max(view.mark.unwrap_or(0));
                self.restored(floor)?;
            }
            self.floor_checked = true;
        }
        Ok(())
    }

    /// The server's floor for this device is above what this file gave: it was restored from an earlier copy (A26). What it
    /// still has to send may have been applied by the lost later state: doubtful. New sequences start above the floor, and
    /// everything is read again before anything is sent.
    fn restored(&mut self, floor: u64) -> Result<(), Fail> {
        for p in self.st.outbox.iter_mut().chain(self.st.parked.iter_mut().filter(|(_, why)| why == "mailbox_full").map(|(p, _)| p)) {
            p.doubtful = true;
            p.seq = None;
        }
        self.st.next_seq = self.st.next_seq.max(floor);
        self.full_due = true;
        self.persist()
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

    #[cfg_attr(not(any(test, feature = "fake")), allow(unused_variables))]
    fn remember_made(&mut self, ring: &Ring) {
        #[cfg(any(test, feature = "fake"))]
        if let (Some(e), Some(k)) = (ring.epoch(), ring.epoch().and_then(|e| ring.get(e))) {
            self.made.push((e, *k.bytes()));
        }
    }

    /// The time items' lives and pairings' deadlines are judged by: the server's as last heard, plus what this device's own
    /// clock measured since (never another device's clock; a clock set back counts nothing). Without one heard, this device's.
    pub fn time(&self, local: u64) -> u64 {
        if self.st.server_now > 0 {
            self.st.server_now.saturating_add(local.saturating_sub(self.st.heard_local))
        } else {
            local
        }
    }

    fn heard(&mut self, server_now: u64, local: u64) {
        if server_now > 0 {
            self.st.server_now = server_now;
            self.st.heard_local = local;
        }
    }

    pub fn member(&self) -> bool {
        self.st.status == Status::Member
    }

    /// Holds the current epoch's key.
    fn keyed(&self) -> bool {
        self.member() && self.st.chain.as_ref().is_some_and(|c| self.ring.epoch() == Some(c.epoch()))
    }

    /// May write: a member holding the current key, with no departed device's key still current (a leave waits for its rekey;
    /// F03).
    pub fn ready(&self) -> bool {
        self.keyed() && self.st.chain.as_ref().is_some_and(|c| c.awaiting_rekey.is_empty())
    }

    pub fn stopped(&self) -> bool {
        matches!(self.st.status, Status::Mismatch | Status::Replaced)
    }

    /// The connection was made again (the event stream reopened): the next catch-up reads the whole mailbox.
    pub fn resync(&mut self) {
        self.full_due = true;
    }

    // ---- The log, the keys, the mailbox -------------------------------------------------------------------------------------

    /// Catches up: the log from this device's head, the keys, a rekey owed after a leave, and the mailbox. What other devices
    /// changed is added to [`State::effects`] (and returned).
    pub fn sync(&mut self, srv: &mut dyn Server, now: u64) -> Result<Vec<Change>, Fail> {
        if self.stopped() {
            return Ok(Vec::new());
        }
        let view = srv.log(self.st.chain.as_ref().map(|c| c.head_seq), self.kept_mark)?;
        self.heard(view.now, now);
        self.check_floor(&view)?;
        let head_before = self.st.chain.as_ref().map(|c| c.head_hash);
        self.st.log_exists = view.genesis.is_some();
        self.recoverable = view.recoverable;
        if view.revoked {
            self.st.status = Status::Removed;
            self.persist()?;
            return Ok(Vec::new());
        }
        self.st.pending_reset = view.pending_reset.clone();
        let me = self.id();
        match self.st.chain.clone() {
            Some(mut chain) => match chain.extend_all(view.genesis.as_ref(), &view.entries) {
                Ok(()) => self.st.chain = Some(chain),
                Err(Refused::Replaced) => {
                    if !self.adopt_own_genesis(srv, &view)? {
                        self.st.status = Status::Replaced;
                    }
                    self.persist()?;
                    return Ok(Vec::new());
                }
                Err(_) => {
                    self.st.status = Status::Mismatch;
                    self.persist()?;
                    return Ok(Vec::new());
                }
            },
            None => {
                if !self.adopt_own_genesis(srv, &view)? && view.genesis.is_some() {
                    self.join_if_added(&view);
                }
            }
        }
        let Some(chain) = self.st.chain.clone() else { return Ok(Vec::new()) };
        if head_before != Some(chain.head_hash) {
            self.full_due = true;
        }
        self.st.status = if chain.is_member(&me) {
            Status::Member
        } else if chain.spans.contains_key(&me) {
            Status::Removed
        } else {
            Status::Outside
        };
        // What was verified is kept before anything else is asked (a restart never comes back to an older head).
        self.persist()?;
        if self.st.status != Status::Member {
            return Ok(Vec::new());
        }
        // Keys: an envelope of the current epoch, valid against the verified chain, every key the one the log committed to (A9).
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
                    if r.len() > self.ring.len() && r.agrees(&self.ring) && chain.ring_matches(&r) {
                        self.set_ring(r);
                    }
                }
            }
        }
        self.persist()?;
        // A leave waits for a rekey: one member makes it (the log's compare-and-set lets one win). Until then nobody writes.
        if !chain.awaiting_rekey.is_empty() && self.keyed() {
            match self.rotate(srv, Op::Rekey, me, now) {
                Ok(()) | Err(Fail::Conflict(_)) | Err(Fail::Refused(_)) => {}
                Err(e) => return Err(e),
            }
        }
        if !self.keyed() {
            return Ok(Vec::new());
        }
        self.read_items(srv, now)
    }

    /// "Am I in?" — a device with no log here whose key is a member of the whole log, verified from genesis, is in: added by
    /// a member after the codes were compared (F08: whatever was lost meanwhile, a reply or its own Same code flag), or the
    /// log's first device itself, its file restored from a copy older than that (A27; model test, seed 95). Under A15 the
    /// verified log is the authority (round 7: even when this file holds another pairing of its own: a disk copy, model seed 761).
    fn join_if_added(&mut self, view: &crate::server::LogView) {
        let me = self.id();
        let Ok(chain) = Chain::from_entries(&self.ctx, &view.entries) else { return };
        if !chain.is_member(&me) {
            if chain.spans.contains_key(&me) {
                self.st.status = Status::Removed;
            }
            return;
        }
        // The log decides (A15): whatever pairing this file still holds (a copy of the disk may hold another's) is over.
        self.st.chain = Some(chain);
        for p in self.st.pairings.iter_mut().filter(|p| p.role == Role::New) {
            p.done = true;
        }
    }

    fn adopt_own_genesis(&mut self, srv: &mut dyn Server, view: &crate::server::LogView) -> Result<bool, Fail> {
        let mine = self.st.own_genesis.iter().chain(self.st.older_geneses.iter()).find(|(g, _)| view.genesis == Some(g.hash(&self.ctx))).cloned();
        let Some((g, ring)) = mine else { return Ok(false) };
        let mut chain = Chain::start(&self.ctx, &g).map_err(|_| Fail::Refused("invalid_entry".into()))?;
        let rest = srv.log(Some(0), self.kept_mark)?;
        if chain.extend_all(Some(&chain.genesis.clone()), &rest.entries).is_err() {
            return Ok(false);
        }
        let ring = crate::ids::from_b64u(&ring).ok().and_then(|b| Ring::import(&b).ok()).unwrap_or_default();
        // A new log: nothing of the old one is kept but what this device still has to send (the old log's effects not applied
        // yet are dropped with it: a start over begins anew).
        let keep = std::mem::take(&mut self.st);
        self.st = State {
            chain: Some(chain),
            status: Status::Member,
            failures: keep.failures,
            outbox: keep.outbox,
            parked: keep.parked,
            sent: keep.sent,
            // The sequence never goes back for this key: the server remembers the highest it applied (A20).
            next_seq: keep.next_seq,
            consumed: keep.consumed,
            restored_at: keep.restored_at,
            mark: keep.mark,
            cloned: keep.cloned,
            server_now: keep.server_now,
            heard_local: keep.heard_local,
            log_exists: true,
            ..State::default()
        };
        // What waited from the old log may have been taken there already, and the server may no longer know (the last device
        // leaving wipes everything): carried into the new log, it only ASKS — never written a second time (model seed 449).
        for p in self.st.outbox.iter_mut().chain(self.st.parked.iter_mut().filter(|(_, why)| why == "mailbox_full").map(|(p, _)| p)) {
            p.doubtful = true;
            p.seq = None;
        }
        self.set_ring(ring);
        self.full_due = true;
        Ok(true)
    }

    fn read_items(&mut self, srv: &mut dyn Server, now: u64) -> Result<Vec<Change>, Fail> {
        let chain = self.st.chain.clone().expect("member");
        let mut changes = Vec::new();
        let full = self.full_due || self.time(now) >= self.st.last_full.saturating_add(HOUR_MS);
        let mut cursor = if full { 0 } else { self.st.cursor };
        let mut unresolved: Option<u64> = None;
        for _ in 0..PAGES_MOST {
            let page = srv.items(cursor)?;
            self.heard(page.now, now);
            let mut taken = Vec::new();
            for (c, item) in &page.items {
                let k = slot_key(&item.header.kind, &item.header.id);
                if *c <= self.st.slots.get(&k).map_or(0, |s| s.counter) {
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
                        let live = record.filter(|_| item.header.expires_at > self.time(now));
                        self.st.slots.insert(k, Slot { version: item.header.version, counter: *c, record: live.clone(), expires_at: item.header.expires_at, writer: Some(item.header.writer) });
                        taken.push(Change { kind: item.header.kind.clone(), id: item.header.id.clone(), record: live });
                    }
                    Verdict::Unresolved => unresolved = Some(unresolved.map_or(*c, |u| u.min(*c))),
                    Verdict::Invalid => {}
                }
            }
            cursor = cursor.max(page.cursor);
            // The page and its effects are kept together (F06): a crash after this reads it again, idempotently.
            self.st.effects.extend(taken.iter().cloned());
            self.st.cursor = unresolved.map_or(cursor, |u| cursor.min(u.saturating_sub(1)));
            changes.extend(taken);
            self.persist()?;
            if !page.more {
                break;
            }
        }
        if full {
            self.full_due = false;
            self.st.last_full = self.time(now);
        }
        // Expired here too, by the server's time; the counter stays.
        let t = self.time(now);
        let mut expired = Vec::new();
        for (k, slot) in self.st.slots.iter_mut() {
            if slot.record.is_some() && slot.expires_at <= t {
                slot.record = None;
                let (kind, id) = k.split_once('/').unwrap_or((k, ""));
                expired.push(Change { kind: kind.into(), id: id.into(), record: None });
            }
        }
        if !expired.is_empty() {
            self.st.effects.extend(expired.iter().cloned());
            changes.extend(expired);
            self.persist()?;
        }
        Ok(changes)
    }

    /// The effects waiting to be applied by the owner (in order).
    pub fn effects(&self) -> &[Change] {
        &self.st.effects
    }

    /// The owner applied the first `n` effects: they are dropped (and that is kept).
    pub fn ack_effects(&mut self, n: usize) -> Result<(), Fail> {
        let n = n.min(self.st.effects.len());
        if n == 0 {
            return Ok(());
        }
        self.st.effects.drain(..n);
        self.persist()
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

    /// What `kind`/`source` will hold once what waits is sent: the record held, with the queued operation applied (F12).
    pub fn effective(&self, kind: &str, source: &str) -> Option<Record> {
        let mut v = self.record(kind, source).cloned();
        let known = self.known(kind, source);
        // What the full mailbox refused waits too (B8), under what was queued after it.
        let parked = self.st.parked.iter().filter(|(p, why)| why == "mailbox_full" && p.kind == kind && p.source == source).map(|(p, _)| p);
        for p in parked.chain(self.st.outbox.iter().filter(|p| p.kind == kind && p.source == source)) {
            if p.seed {
                if !known && v.is_none() {
                    v = Some(p.record());
                }
            } else {
                v = Some(merge::apply(merge::rule(kind), v.as_ref(), &p.record()));
            }
        }
        v
    }

    /// Start-up inventory (B2): what this device holds locally is written only for an item the mailbox never had (no slot, not
    /// even a deletion or an expired one) and nothing waits for. A local copy older than what was merged is never written back
    /// over it. Whether it was queued.
    pub fn seed(&mut self, op_id: &str, kind: &str, source: &str, body: Value, ttl_ms: u64, _now: u64) -> Result<bool, Fail> {
        let waits = |p: &Pending| p.kind == kind && p.source == source;
        if self.known(kind, source) || self.st.outbox.iter().any(waits) || self.st.parked.iter().any(|(p, why)| why == "mailbox_full" && waits(p)) {
            return Ok(false);
        }
        self.queue(op_id, kind, source, body, false, ttl_ms, true).map(|_| true)
    }

    /// Whether the mailbox has (or had: expired, deleted) a version of this item, as far as this device read.
    fn known(&self, kind: &str, source: &str) -> bool {
        item_id(&self.ring, kind, source).and_then(|id| self.st.slots.get(&slot_key(kind, &id))).is_some_and(|s| s.version > 0 || s.counter > 0 || s.record.is_some())
    }

    /// Operations refused by the server (or too large), with why: listed as not synced.
    pub fn parked(&self) -> &[(Pending, String)] {
        &self.st.parked
    }

    /// Queues a change, kept through the journal before this returns (DESIGN-V2 §7; F07: an error means it was NOT queued).
    /// Operations on one item merge into one. `op_id` makes a repeat of the same call do nothing.
    pub fn write(&mut self, op_id: &str, kind: &str, source: &str, body: Value, deleted: bool, ttl_ms: u64, _now: u64) -> Result<(), Fail> {
        self.queue(op_id, kind, source, body, deleted, ttl_ms, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn queue(&mut self, op_id: &str, kind: &str, source: &str, body: Value, deleted: bool, ttl_ms: u64, seed: bool) -> Result<(), Fail> {
        let has = |p: &Pending| p.op_id == op_id || p.merged.iter().any(|m| m == op_id);
        if self.st.outbox.iter().any(has) || self.st.parked.iter().any(|(p, _)| has(p)) || self.st.sent.iter().any(|s| s == op_id) {
            return Ok(());
        }
        let before = (self.st.outbox.clone(), self.st.parked.clone());
        let ttl_ms = ttl_ms.min(TTL_MOST);
        let op = Pending { op_id: op_id.into(), kind: kind.into(), source: source.into(), body, deleted, ttl_ms, merged: Vec::new(), seq: None, seed, doubtful: false };
        // Too large to ever be sent: refused now, to the caller (never a stuck head of the queue: B8).
        if serde_json::to_vec(&op.record()).map_or(true, |b| b.len() + 64 > crate::wire::MAX_ITEM) {
            return Err(Fail::Refused("item_too_large".into()));
        }
        // One pending operation per item across everything that waits (B8 of VERIFY5): an earlier change of this item parked
        // for want of room is taken back into the queue and this one is applied over it, so the older can never land after it.
        if let Some(j) = self.st.parked.iter().position(|(p, why)| why == "mailbox_full" && p.kind == kind && p.source == source) {
            let (mut old, _) = self.st.parked.remove(j);
            old.seq = None;
            self.st.outbox.push(old);
        }
        match self.st.outbox.iter().position(|p| p.kind == kind && p.source == source) {
            Some(i) => {
                // One operation per item: what both do, under the new id (the earlier one may have reached the server
                // already; applying the merged one after it gives the same value).
                // A start-up value is never merged into a real change: the change replaces it (B2).
                let under = (!self.st.outbox[i].seed).then(|| self.st.outbox[i].record());
                let merged = merge::apply(merge::rule(kind), under.as_ref(), &op.record());
                let ttl_ms = if self.st.outbox[i].seed { ttl_ms } else { self.st.outbox[i].ttl_ms.max(ttl_ms) };
                let mut ids = std::mem::take(&mut self.st.outbox[i].merged);
                ids.push(self.st.outbox[i].op_id.clone());
                self.st.outbox[i] = Pending { op_id: op.op_id, kind: op.kind, source: op.source, body: merged.body, deleted: merged.deleted, ttl_ms, merged: ids, seq: None, seed: false, doubtful: false };
            }
            None => {
                if self.st.outbox.len() >= OUTBOX_MOST {
                    (self.st.outbox, self.st.parked) = before;
                    return Err(Fail::Refused("outbox_full".into()));
                }
                // A long initial inventory must not strand the address needed to
                // start a connection. Only pass unsequenced start-up values.
                if matches!(kind, "link" | "dial" | "pictures" | "device") {
                    let pos = self.st.outbox.iter().rposition(|p| !p.seed || p.seq.is_some() || p.doubtful).map_or(0, |i| i + 1);
                    self.st.outbox.insert(pos, op);
                } else {
                    self.st.outbox.push(op);
                }
            }
        }
        if let Err(e) = self.persist() {
            (self.st.outbox, self.st.parked) = before;
            return Err(e);
        }
        Ok(())
    }

    /// Sends what waits, in order; an op leaves the outbox once the server took it (or it changed nothing). A refusal for good
    /// parks that op and goes on with the others (F05, F13: no head of line blocking).
    pub fn flush(&mut self, srv: &mut dyn Server, now: u64) -> Result<(), Fail> {
        self.flush_batch(srv, now, usize::MAX)
    }

    /// Leave the remaining writes in the durable outbox, in sequence order.
    pub fn flush_batch(&mut self, srv: &mut dyn Server, now: u64, mut budget: usize) -> Result<(), Fail> {
        // Never before this file was compared with the server's floor (A26).
        if !self.ready() || !self.floor_checked {
            return Ok(());
        }
        // Another copy of this key writes: nothing more from this one (A33).
        if self.st.cloned {
            return Err(Fail::Refused("key_cloned".into()));
        }
        // The last journal write failed: kept now, or nothing is sent (A26).
        if self.dirty {
            self.persist()?;
        }
        // `restored` operations are listed for their life, then dropped.
        let t = self.time(now);
        let before = self.st.parked.len();
        let at = std::mem::take(&mut self.st.restored_at);
        self.st.parked.retain(|(p, why)| why != "restored" || at.get(&p.op_id).is_none_or(|a| t < a.saturating_add(p.ttl_ms)));
        self.st.restored_at = at.into_iter().filter(|(id, _)| self.st.parked.iter().any(|(p, _)| &p.op_id == id)).collect();
        if self.st.parked.len() != before {
            self.persist()?;
        }
        // What the full mailbox refused is tried again, after the others (B8): up to PARKED_RETRY a flush, the oldest first,
        // each one refused again going last, so every one gets its turn whatever its size. A later change of the same item that
        // waits takes it in (applied over it), so the older one never lands after the newer.
        let mut tried = 0;
        let mut i = 0;
        while i < self.st.parked.len() && tried < PARKED_RETRY {
            if self.st.parked[i].1 != "mailbox_full" {
                i += 1;
                continue;
            }
            tried += 1;
            let (mut old, _) = self.st.parked.remove(i);
            old.seq = None;
            match self.st.outbox.iter().position(|p| p.kind == old.kind && p.source == old.source) {
                Some(j) => {
                    let newer = &mut self.st.outbox[j];
                    let under = (!newer.seed).then(|| old.record());
                    if newer.seed {
                        // The later one is a start-up value: the refused real change stays, the start-up value goes.
                        old.merged.push(newer.op_id.clone());
                        old.merged.extend(newer.merged.drain(..));
                        *newer = old;
                    } else {
                        let merged = merge::apply(merge::rule(&newer.kind), under.as_ref(), &newer.record());
                        newer.body = merged.body;
                        newer.deleted = merged.deleted;
                        newer.ttl_ms = newer.ttl_ms.max(old.ttl_ms);
                        newer.seq = None;
                        newer.merged.push(old.op_id);
                        newer.merged.extend(old.merged);
                    }
                }
                None => self.st.outbox.push(old),
            }
        }
        let mut retried = false;
        while let Some(mut op) = self.st.outbox.first().cloned() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            // A sequence is kept before it is sent; not kept, it is taken back and nothing is sent (A26).
            if op.seq.is_none() && !op.doubtful {
                self.st.next_seq += 1;
                op.seq = Some(self.st.next_seq);
                self.st.outbox[0].seq = op.seq;
                if let Err(e) = self.persist() {
                    self.st.outbox[0].seq = None;
                    self.st.next_seq -= 1;
                    return Err(e);
                }
            }
            match self.send(srv, &op, now) {
                Ok(Sent::Rollback(floor)) => {
                    self.restored(floor)?;
                    continue;
                }
                Ok(Sent::Restored) => {
                    self.st.outbox.remove(0);
                    self.st.restored_at.insert(op.op_id.clone(), t);
                    self.st.parked.push((op, "restored".into()));
                }
                Ok(Sent::Done) => {
                    self.st.outbox.remove(0);
                    self.st.sent.extend(op.merged.iter().cloned());
                    self.st.sent.push(op.op_id);
                    let len = self.st.sent.len();
                    if len > OUTBOX_MOST {
                        self.st.sent.drain(..len - OUTBOX_MOST);
                    }
                }
                // A life the server's clock does not allow: this device's estimate of it was off; heard again, tried again.
                Err(Fail::Refused(code)) if code == "expiry" && !retried => {
                    retried = true;
                    self.sync(srv, now)?;
                    continue;
                }
                // Refused: parked (listed), and the others go on (B8). Never applied, so a later try takes a new sequence.
                Err(Fail::Refused(code)) if code == "key_cloned" => {
                    self.st.cloned = true;
                    self.persist()?;
                    return Err(Fail::Refused(code));
                }
                Err(Fail::Refused(code)) if matches!(code.as_str(), "bad_request" | "item_too_large" | "mailbox_full") => {
                    self.st.outbox.remove(0);
                    self.st.parked.push((op, code));
                }
                Err(e) => return Err(e),
            }
            self.persist()?;
        }
        Ok(())
    }

    fn send(&mut self, srv: &mut dyn Server, op: &Pending, now: u64) -> Result<Sent, Fail> {
        let chain = self.st.chain.clone().expect("member");
        let id = item_id(&self.ring, &op.kind, &op.source).ok_or(Fail::Refused("no_key".into()))?;
        let k = slot_key(&op.kind, &id);
        let mine = op.record();
        for _ in 0..CAS_TRIES {
            let slot = self.st.slots.get(&k).cloned().unwrap_or_default();
            // A start-up value where the mailbox has (or had) something: what is there wins (B2).
            if op.seed && (slot.version > 0 || slot.counter > 0 || slot.record.is_some()) {
                return Ok(Sent::Done);
            }
            let record = merge::apply(merge::rule(&op.kind), slot.record.as_ref(), &mine);
            if slot.record.as_ref() == Some(&record) {
                return Ok(Sent::Done);
            }
            let expires_at = self.time(now).saturating_add(op.ttl_ms);
            let plain = serde_json::to_vec(&record).unwrap_or_default();
            // 24 bytes of nonce and 16 of tag around it: what the server would refuse for good is parked before it is tried (B8).
            if plain.len() + 40 > crate::wire::MAX_ITEM {
                return Err(Fail::Refused("item_too_large".into()));
            }
            let item = Item::seal(&self.ctx, &self.key, &chain, &self.ring, &op.kind, &id, slot.version + 1, expires_at, Some(&plain)).map_err(|_| Fail::Refused("no_key".into()))?;
            // A doubtful operation only ASKS (sequence 0: its receipt, or nothing written): never written as new (A26, A33).
            let seq = if op.doubtful { 0 } else { op.seq.unwrap_or(0) };
            match srv.put(slot.version, &item, &op.op_id, seq) {
                Ok(put) => {
                    if !put.replay {
                        // What is stored now is an effect too: the operation applied on another device's value may differ from
                        // what this device did locally.
                        self.st.effects.push(Change { kind: op.kind.clone(), id: id.clone(), record: Some(record.clone()) });
                        self.st.slots.insert(k, Slot { version: slot.version + 1, counter: put.counter.max(slot.counter), record: Some(record), expires_at, writer: Some(self.key.id()) });
                        return Ok(Sent::Done);
                    }
                    // Its receipt: the first attempt was taken (its answer lost); the next read brings what is stored.
                    if put.counter > 0 {
                        return Ok(Sent::Done);
                    }
                    // No receipt, a sequence at or below the floor (A26): a doubtful one stays unsent; a sequence of this
                    // file's own, the floor within what it gave: its own applied write, the receipt evicted (B4); the floor
                    // above what it gave: the file was restored from an earlier copy.
                    if op.doubtful {
                        return Ok(Sent::Restored);
                    }
                    if put.floor > self.st.next_seq {
                        return Ok(Sent::Rollback(put.floor));
                    }
                    return Ok(Sent::Done);
                }
                Err(Fail::Conflict(stored)) => {
                    // What is stored now (none: nothing, e.g. expired and swept: F05); the operation is applied on it again.
                    let stored = stored.filter(|s| s.header.kind == op.kind && s.header.id == id);
                    let next = match stored.map(|s| (s.judge(&chain, &self.ring), s)) {
                        Some((Verdict::Valid(plain), s)) => {
                            let record = plain.and_then(|p| serde_json::from_slice::<Record>(&p).ok()).filter(|_| s.header.expires_at > self.time(now));
                            Slot { version: s.header.version, counter: slot.counter, record, expires_at: s.header.expires_at, writer: Some(s.header.writer) }
                        }
                        Some(_) => {
                            self.sync(srv, now)?;
                            continue;
                        }
                        None => Slot { version: 0, record: None, ..slot },
                    };
                    if next.record != slot.record {
                        self.st.effects.push(Change { kind: op.kind.clone(), id: id.clone(), record: next.record.clone() });
                    }
                    self.st.slots.insert(k.clone(), next);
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

    /// A first log (no log yet) or a start over (a new log, effective after 24 h unless a member accepts it sooner). The genesis
    /// is kept before it is sent (F08): a lost answer or a crash finds it installed at the next catch-up.
    pub fn genesis(&mut self, srv: &mut dyn Server, op: GrantOp, code: &str, now: u64) -> Result<(), Fail> {
        let me = self.id();
        let ring = Ring::first();
        let entry = Entry::make(&self.ctx, &self.key, 0, [0; 32], Op::Genesis, me, None, 0, now, Some(ring.commit(&self.ctx)));
        let chain = Chain::start(&self.ctx, &entry).map_err(|_| Fail::Refused("invalid_entry".into()))?;
        let env = Envelope::make(&self.ctx, &self.key, &chain, &ring, &me, None).map_err(|_| Fail::Refused("seal".into()))?;
        self.remember_made(&ring);
        if let Some(earlier) = self.st.own_genesis.take() {
            if self.st.chain.as_ref().is_none_or(|c| c.genesis != earlier.0.hash(&self.ctx)) {
                self.st.older_geneses.push(earlier);
                let len = self.st.older_geneses.len();
                if len > 3 {
                    self.st.older_geneses.drain(..len - 3);
                }
            }
        }
        self.st.own_genesis = Some((entry.clone(), crate::ids::b64u(&ring.export())));
        self.persist()?;
        match srv.genesis(&entry, &env, op, code) {
            Ok(()) => {}
            // Refused for sure: nothing was installed.
            Err(Fail::Refused(c)) => {
                self.st.own_genesis = None;
                self.persist()?;
                return Err(Fail::Refused(c));
            }
            Err(e) => return Err(e),
        }
        // A first log is there at once; a start over when Orbiters installs it.
        let view = srv.log(None, self.kept_mark)?;
        self.heard(view.now, now);
        self.check_floor(&view)?;
        self.adopt_own_genesis(srv, &view)?;
        self.persist()
    }

    /// A member answers the waiting start over it was shown (`genesis`): it was me (immediate) or this was not me (cancelled).
    /// Another request than the one shown is refused (F11).
    pub fn answer_reset(&mut self, srv: &mut dyn Server, accept: bool, genesis: &Hash) -> Result<(), Fail> {
        let p = self.st.pending_reset.clone().ok_or(Fail::Refused("no_reset".into()))?;
        if &p.genesis != genesis {
            return Err(Fail::Refused("reset_changed".into()));
        }
        let sig = self.key.sign(&reset_answer_bytes(&self.ctx, &p.genesis, accept));
        srv.answer_reset(accept, &p.genesis, &sig)?;
        self.st.pending_reset = None;
        self.persist()
    }

    /// Removes another member (the next epoch's key, sealed to every remaining member, in the same transaction).
    pub fn remove(&mut self, srv: &mut dyn Server, target: &DeviceId, now: u64) -> Result<(), Fail> {
        self.sync(srv, now)?;
        let ok = self.st.chain.as_ref().is_some_and(|c| c.is_member(target)) && *target != self.id();
        if !ok || !self.keyed() {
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
        self.persist()
    }

    /// A `remove` (of `subject`) or a `rekey`: the next epoch's key, sealed to every member after the entry (this device
    /// included: a lost answer or a crash gets the key back from its own envelope).
    fn rotate(&mut self, srv: &mut dyn Server, op: Op, subject: DeviceId, now: u64) -> Result<(), Fail> {
        let chain = self.st.chain.clone().expect("member");
        let ring = self.ring.next();
        let e = Entry::make(&self.ctx, &self.key, chain.head_seq + 1, chain.head_hash, op, subject, None, chain.epoch() + 1, now, Some(ring.commit(&self.ctx)));
        let mut next = chain.clone();
        next.extend(&e).map_err(|_| Fail::Refused("invalid_entry".into()))?;
        let envs = next.roster().iter().map(|d| Envelope::make(&self.ctx, &self.key, &next, &ring, d, None)).collect::<anyhow::Result<Vec<_>>>().map_err(|_| Fail::Refused("seal".into()))?;
        self.remember_made(&ring);
        srv.append(std::slice::from_ref(&e), &envs, None)?;
        self.st.chain = Some(next);
        self.set_ring(ring);
        self.persist()
    }

    // ---- Pairing (DESIGN-V2 §4) --------------------------------------------------------------------------------------------

    fn recent_failures(&mut self, now: u64) -> usize {
        self.st.failures.retain(|t| now.saturating_sub(*t) < HOUR_MS);
        self.st.failures.len()
    }

    /// Whether a new pairing may start now (5 failed or cancelled ones per hour on this device, then a pause).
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
        // Earlier sessions stay known (a transcript of one may already be in the log: "am I in?"), broken.
        for p in self.st.pairings.iter_mut().filter(|p| p.role == Role::New && !p.done) {
            p.broken = true;
        }
        let began = self.time(now);
        self.st.pairings.push(Pairing { role: Role::New, sid: s.id, new_device: self.id(), approver: None, name: name.into(), platform: platform.into(), commit: None, nonce: None, opening: None, transcript: None, pressed: false, broken: false, done: false, began });
        let len = self.st.pairings.len();
        if len > 20 {
            self.st.pairings.drain(..len - 20);
        }
        self.persist()
    }

    /// Run after a successful sync. Keep the same signed commitments, nonces and
    /// transcript, but let the authenticated account authorize both participants.
    pub fn automatic(&mut self, srv: &mut dyn Server, name: &str, platform: &str, now: u64) -> Result<(), Fail> {
        if self.st.status == Status::Replaced {
            // A former member returning after recovery starts from the new root.
            // Retain this identity so a revoked device cannot escape its removal.
            let old = std::mem::take(&mut self.st);
            self.st = State {
                outbox: old.outbox,
                parked: old.parked,
                restored_at: old.restored_at,
                consumed: old.consumed,
                sent: old.sent,
                next_seq: old.next_seq,
                mark: old.mark,
                cloned: old.cloned,
                server_now: old.server_now,
                heard_local: old.heard_local,
                ..State::default()
            };
            self.set_ring(Ring::default());
            self.persist()?;
            self.sync(srv, now)?;
        }
        if self.stopped() || self.cloned() || self.st.status == Status::Removed {
            return Ok(());
        }
        if !self.member() && (!self.st.log_exists || self.recoverable) {
            return match self.genesis(srv, GrantOp::Genesis, "", now) {
                Err(Fail::Refused(c)) if c == "log_exists" => Ok(()),
                other => other,
            };
        }
        self.pair_advance(srv, now)?;
        if self.may_pair(now) {
            if self.ready() {
                if let Some(offer) = self.offers(srv)?.first() {
                    match self.pair_compare(srv, &offer.id, now) {
                        Err(Fail::Refused(c)) if c == "not_participant" || c == "pairing_order" => {}
                        result => result?,
                    }
                }
            } else if !self.member() && !self.st.pairings.iter().any(|p| p.role == Role::New && !p.done && !p.broken) {
                self.pair_open(srv, name, platform, now)?;
            }
        }
        let mut advance = false;
        for p in &mut self.st.pairings {
            if !p.done && !p.broken && !p.pressed && p.transcript.is_some() {
                p.pressed = true;
                advance = true;
            }
        }
        if advance {
            self.persist()?;
            self.pair_advance(srv, now)?;
        }
        Ok(())
    }

    /// The approver starts comparing with the session `sid`: its commitment and opening are kept before the commitment is sent.
    pub fn pair_compare(&mut self, srv: &mut dyn Server, sid: &[u8; 16], now: u64) -> Result<(), Fail> {
        if !self.ready() || !self.may_pair(now) {
            return Err(Fail::Refused("pairing_paused".into()));
        }
        let s = srv.pairings()?.into_iter().find(|s| &s.id == sid).ok_or(Fail::Refused("not_found".into()))?;
        if s.state != PairState::Offered || self.st.chain.as_ref().is_some_and(|c| c.spans.contains_key(&s.new_device)) {
            return Err(Fail::Refused("pairing_order".into()));
        }
        // No room for one more device (the roster, or the headroom kept for departures: B10).
        if self.st.chain.as_ref().is_some_and(|c| !c.may_add()) {
            return Err(Fail::Refused("devices_full".into()));
        }
        let opening = *crate::keys::random32();
        let commit = pairing::commitment(&self.ctx, sid, &self.id(), &s.new_device, &opening);
        self.st.pairings.retain(|p| !(p.role == Role::Approver && p.new_device == s.new_device && !p.done));
        let began = self.time(now);
        self.st.pairings.push(Pairing { role: Role::Approver, sid: *sid, new_device: s.new_device, approver: Some(self.id()), name: s.name, platform: s.platform, commit: Some(commit), nonce: None, opening: Some(opening), transcript: None, pressed: false, broken: false, done: false, began });
        self.persist()?;
        srv.pairing_step(sid, Step::Commit(commit))
    }

    /// The person cancelled a pairing (on either side): cancelled on the server, counted as a failure (DESIGN-V2 §4 bound).
    pub fn pair_cancel(&mut self, srv: &mut dyn Server, sid: &[u8; 16], now: u64) -> Result<(), Fail> {
        match self.st.pairings.iter().position(|p| &p.sid == sid && !p.broken && !p.done) {
            Some(i) => {
                self.break_pairing(srv, i, now);
                self.persist()
            }
            // Not compared here yet (a member refusing a request): the session only.
            None => srv.pairing_step(sid, Step::Cancel),
        }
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

    /// Marks a pairing broken (a value changed, a check failed, its time ran out): cancelled on the server, counted.
    fn break_pairing(&mut self, srv: &mut dyn Server, i: usize, now: u64) {
        let sid = self.st.pairings[i].sid;
        self.st.pairings[i].broken = true;
        self.st.failures.push(now);
        let _ = srv.pairing_step(&sid, Step::Cancel);
    }

    /// Moves every pairing of this device one step on (its own steps only), and writes the `add` once both people pressed. Each
    /// value is kept before it is sent, so a lost answer or a crash sends the very same one again.
    pub fn pair_advance(&mut self, srv: &mut dyn Server, now: u64) -> Result<(), Fail> {
        if self.st.pairings.iter().all(|p| p.broken || p.done) {
            return Ok(());
        }
        let sessions = srv.pairings()?;
        let t = self.time(now);
        for i in 0..self.st.pairings.len() {
            let p = self.st.pairings[i].clone();
            if p.broken || p.done {
                continue;
            }
            let Some(s) = sessions.iter().find(|s| s.id == p.sid) else {
                // Not listed any more (older than the server's window): past its time it is over here too (S11).
                if t.saturating_sub(p.began) >= PAIRING_MS {
                    if p.role == Role::New && p.approver.is_none() {
                        self.st.pairings[i].broken = true;
                        self.persist()?;
                    } else {
                        self.break_pairing(srv, i, now);
                    }
                }
                continue;
            };
            if s.state == PairState::Done {
                // Finished (perhaps while this device was away or its answer lost): the log says the rest.
                self.st.pairings[i].done = p.role == Role::Approver || self.st.pairings[i].done;
                continue;
            }
            // No member was online to answer. Retire this offer without charging
            // the failure budget or sending a cancellation for an expired request.
            if s.state == PairState::Expired && p.role == Role::New && p.approver.is_none() && s.approver.is_none() {
                self.st.pairings[i].broken = true;
                self.persist()?;
                continue;
            }
            if matches!(s.state, PairState::Cancelled | PairState::Expired) {
                self.break_pairing(srv, i, now);
                continue;
            }
            if p.role == Role::Approver && s.state == PairState::Offered && s.approver.is_none() {
                if let Some(c) = p.commit {
                    // The commitment was kept but never taken (a crash or a lost request): the same one again.
                    srv.pairing_step(&p.sid, Step::Commit(c))?;
                }
                continue;
            }
            // Whatever was frozen must be what the server shows now; else it is broken.
            let same = s.new_device == p.new_device
                && (p.approver.is_none() || s.approver == p.approver)
                && (p.commit.is_none() || s.commit == p.commit)
                && (p.nonce.is_none() || s.nonce.is_none() || s.nonce == p.nonce)
                && (p.opening.is_none() || s.opening.is_none() || s.opening == p.opening)
                && (p.role != Role::Approver || (s.name == p.name && s.platform == p.platform));
            if !same {
                self.break_pairing(srv, i, now);
                continue;
            }
            match p.role {
                Role::New => {
                    if s.state == PairState::Committed {
                        let nonce = p.nonce.unwrap_or_else(|| *crate::keys::random32());
                        let q = &mut self.st.pairings[i];
                        q.approver = s.approver;
                        q.commit = s.commit;
                        q.nonce = Some(nonce);
                        self.persist()?;
                        srv.pairing_step(&p.sid, Step::Nonce(nonce))?;
                    } else if matches!(s.state, PairState::Revealed | PairState::ConfirmedNew) && p.transcript.is_none() {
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
                        self.persist()?;
                    } else if s.state == PairState::Revealed && p.pressed {
                        // Same code was pressed and kept, its confirmation not taken yet: sent again, the same.
                        self.send_confirm(srv, i)?;
                    }
                }
                Role::Approver => {
                    if s.state == PairState::Answered {
                        let (Some(n), Some(o), Some(c)) = (p.nonce.or(s.nonce), p.opening, p.commit) else { continue };
                        let q = &mut self.st.pairings[i];
                        q.nonce = Some(n);
                        q.transcript = Some(pairing::transcript(&self.ctx, &p.sid, &self.key.id(), &p.new_device, &p.name, &p.platform, &c, &n, &o));
                        self.persist()?;
                        srv.pairing_step(&p.sid, Step::Reveal(o))?;
                    } else if s.state == PairState::ConfirmedNew && p.pressed {
                        self.try_add(srv, p.sid, &s.confirm, now)?;
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    fn send_confirm(&mut self, srv: &mut dyn Server, i: usize) -> Result<(), Fail> {
        let Some(t) = self.st.pairings[i].transcript else { return Err(Fail::Refused("pairing_order".into())) };
        let sig = pairing::confirm(&self.ctx, &self.key, &t);
        srv.pairing_step(&self.st.pairings[i].sid, Step::Confirm(sig))
    }

    /// The new device's person pressed Same code on the code it was shown (`sid`, `code`; F11): kept, then its signature over
    /// the frozen transcript is sent.
    pub fn pair_same_code(&mut self, srv: &mut dyn Server, sid: &[u8; 16], code: &str) -> Result<(), Fail> {
        let i = self.st.pairings.iter().position(|p| p.role == Role::New && &p.sid == sid && !p.broken && !p.done).ok_or(Fail::Refused("pairing_order".into()))?;
        if self.st.pairings[i].code().as_deref() != Some(code) {
            return Err(Fail::Refused("pairing_order".into()));
        }
        self.st.pairings[i].pressed = true;
        self.persist()?;
        self.send_confirm(srv, i)
    }

    /// The approver's person pressed Add on the request it was shown (`sid`, `code`; F11): the `add` is written once the new
    /// device confirmed too (now, or as soon as it does while the session lives).
    pub fn pair_add(&mut self, srv: &mut dyn Server, sid: &[u8; 16], code: &str, now: u64) -> Result<(), Fail> {
        let i = self.st.pairings.iter().position(|p| p.role == Role::Approver && &p.sid == sid && !p.broken && !p.done).ok_or(Fail::Refused("pairing_order".into()))?;
        if self.st.pairings[i].code().as_deref() != Some(code) {
            return Err(Fail::Refused("pairing_order".into()));
        }
        self.st.pairings[i].pressed = true;
        self.persist()?;
        self.pair_advance(srv, now)
    }

    fn try_add(&mut self, srv: &mut dyn Server, sid: [u8; 16], confirm: &Option<crate::keys::Sig>, now: u64) -> Result<(), Fail> {
        let find = |st: &State| st.pairings.iter().position(|p| p.role == Role::Approver && p.sid == sid);
        let Some(i) = find(&self.st) else { return Ok(()) };
        let p = self.st.pairings[i].clone();
        let (Some(t), Some(sig)) = (p.transcript, confirm) else { return Ok(()) };
        if !pairing::confirmed(&self.ctx, &p.new_device, &t, sig) {
            self.break_pairing(srv, i, now);
            return self.persist();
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
                self.persist()
            }
            // The log moved: read it and try again at the next step.
            Err(Fail::Conflict(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// The roster from this device's verified head (orbiters-link's `Peers::approved`, DESIGN-V2 §2).
    pub fn roster(&self) -> BTreeSet<DeviceId> {
        if self.member() {
            self.st.chain.as_ref().map(Chain::roster).unwrap_or_default()
        } else {
            BTreeSet::new()
        }
    }

    /// A fresh operation id.
    pub fn op_id() -> String {
        crate::ids::b64u(&crate::keys::random32()[..12])
    }
}
