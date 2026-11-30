//! The device log (DESIGN-V2 §2): a signed hash chain per (environment, member), the only source of membership. Each device
//! verifies it from its own stored head forward and never accepts one that does not extend that head.
//!
//! Ops: `genesis` (seq 0, by = subject, epoch 0), `add` (by a member, a new key, with the pairing transcript, same epoch),
//! `remove` (by a member, another member, epoch + 1), `leave` (by = subject, same epoch; amendment A1), `rekey` (by a member,
//! epoch + 1, only while a `leave` waits for it). A key removed or gone is never added again (amendment A6).

use crate::enc::{Enc, Hash};
use crate::ids::DeviceId;
use crate::keys::{verify, DeviceKey, Ring, Sig, SyncKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The most devices a roster holds, and the most entries a log holds (DESIGN-V2 §2: cap and refuse).
pub const MAX_ROSTER: usize = 64;
pub const MAX_ENTRIES: u64 = 2000;
/// The most epochs a log can have: the whole ring (every epoch's key) is sealed to each device in one envelope, which the server
/// takes up to 8 KiB (176 keys: 46 bytes each in the exported ring, 64 around them and the sealed box's).
pub const EPOCHS_MOST: u32 = 176;
/// Headroom kept for departures (B10): an add is taken only while every device that could then be in the roster can still
/// leave or be removed, with its rekey — one epoch and at most two entries each. Leaves, removes and rekeys are never refused
/// for room; once the headroom is reached the member's devices can only shrink (or start over).
pub const EPOCHS_KEPT: u32 = MAX_ROSTER as u32;
pub const ENTRIES_KEPT: u64 = 2 * MAX_ROSTER as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Genesis,
    Add,
    Remove,
    Leave,
    Rekey,
}

impl Op {
    fn code(self) -> u32 {
        match self {
            Op::Genesis => 0,
            Op::Add => 1,
            Op::Remove => 2,
            Op::Leave => 3,
            Op::Rekey => 4,
        }
    }
}

/// Where a log lives: the environment ("production", "development") and the member. Inside every signature.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Ctx {
    pub env: String,
    pub member: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub seq: u64,
    #[serde(with = "crate::ids::b64_32")]
    pub prev: Hash,
    pub op: Op,
    pub subject: DeviceId,
    pub by: DeviceId,
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub transcript: Option<Hash>,
    pub key_epoch: u32,
    /// Unix ms, the signer's clock.
    pub at: u64,
    /// The commitment to the key of the epoch this entry starts (genesis, remove, rekey; amendment A9): a ring a device takes
    /// must hold, for every epoch, the key its entry committed to.
    #[serde(default, with = "crate::ids::b64_32_opt")]
    pub key_commit: Option<Hash>,
    #[serde(with = "crate::ids::b64_64")]
    pub sig: Sig,
}

impl Entry {
    pub fn signed_bytes(&self, ctx: &Ctx) -> Vec<u8> {
        Enc::new("orbiters-log/2")
            .str(&ctx.env)
            .u64(ctx.member)
            .u64(self.seq)
            .bytes(&self.prev)
            .u32(self.op.code())
            .bytes(self.subject.as_bytes())
            .bytes(self.by.as_bytes())
            .opt(self.transcript.as_ref())
            .u32(self.key_epoch)
            .u64(self.at)
            .opt(self.key_commit.as_ref())
            .done()
    }

    /// The entry's hash: what the next one names as `prev`.
    pub fn hash(&self, ctx: &Ctx) -> Hash {
        Enc::new("orbiters-log-hash/2").bytes(&self.signed_bytes(ctx)).bytes(&self.sig).hash()
    }

    /// A new entry signed by `key` (who must be `by`).
    #[allow(clippy::too_many_arguments)]
    pub fn make(ctx: &Ctx, key: &DeviceKey, seq: u64, prev: Hash, op: Op, subject: DeviceId, transcript: Option<Hash>, key_epoch: u32, at: u64, key_commit: Option<Hash>) -> Self {
        let mut e = Entry { seq, prev, op, subject, by: key.id(), transcript, key_epoch, at, key_commit, sig: [0; 64] };
        e.sig = key.sign(&e.signed_bytes(ctx));
        e
    }
}

/// The commitment a log entry makes to an epoch's key (A9): not the key, and binding.
pub fn key_commit(ctx: &Ctx, epoch: u32, key: &SyncKey) -> Hash {
    Enc::new("orbiters-key-commit/2").str(&ctx.env).u64(ctx.member).u32(epoch).bytes(key.bytes()).hash()
}

/// Why a log was not taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It does not extend the head this device holds (lower, a different hash at the same place, a gap): rollback or fork.
    Mismatch,
    /// It is another log (another genesis): the member's devices were reset.
    Replaced,
    /// An entry breaks a rule (signature, signer not a member, epochs, caps…).
    Invalid(&'static str),
}

/// One device's membership, as of a position of the log.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub added: u64,
    /// The seq of the entry that removed it (or where it left), and that entry's time.
    pub gone: Option<(u64, u64)>,
}

/// A log verified from genesis or from a stored head: the roster, the epochs, and what is needed to judge envelopes and items
/// against any earlier position.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chain {
    pub ctx: Ctx,
    #[serde(with = "crate::ids::b64_32")]
    pub genesis: Hash,
    pub head_seq: u64,
    #[serde(with = "crate::ids::b64_32")]
    pub head_hash: Hash,
    /// Every entry's hash, by seq.
    #[serde(with = "crate::ids::b64_32_vec")]
    pub hashes: Vec<Hash>,
    /// The key epoch after each entry, by seq.
    pub epochs: Vec<u32>,
    /// Every device that was ever a member, with its span.
    pub spans: BTreeMap<DeviceId, Span>,
    /// The devices that left and whose leaving no rekey followed yet.
    pub awaiting_rekey: BTreeSet<DeviceId>,
    /// The transcript of each `add`, by the device added.
    #[serde(default, with = "crate::ids::b64_32_map")]
    pub transcripts: BTreeMap<DeviceId, Hash>,
    /// Each epoch's key commitment, by epoch (A9).
    #[serde(default, with = "crate::ids::b64_32_vec")]
    pub commits: Vec<Hash>,
}

impl Chain {
    /// A chain of one genesis entry.
    pub fn start(ctx: &Ctx, genesis: &Entry) -> Result<Self, Refused> {
        if genesis.seq != 0 || genesis.prev != [0; 32] || genesis.op != Op::Genesis || genesis.by != genesis.subject || genesis.key_epoch != 0 || genesis.transcript.is_some() || genesis.key_commit.is_none() {
            return Err(Refused::Invalid("not a genesis"));
        }
        if !verify(&genesis.by, &genesis.signed_bytes(ctx), &genesis.sig) {
            return Err(Refused::Invalid("genesis signature"));
        }
        let h = genesis.hash(ctx);
        Ok(Self {
            ctx: ctx.clone(),
            genesis: h,
            head_seq: 0,
            head_hash: h,
            hashes: vec![h],
            epochs: vec![0],
            spans: BTreeMap::from([(genesis.subject, Span { added: 0, gone: None })]),
            awaiting_rekey: BTreeSet::new(),
            transcripts: BTreeMap::new(),
            commits: genesis.key_commit.into_iter().collect(),
        })
    }

    pub fn epoch(&self) -> u32 {
        *self.epochs.last().unwrap_or(&0)
    }

    /// Whether `d` is a member at position `seq` (after that entry).
    pub fn member_at(&self, d: &DeviceId, seq: u64) -> bool {
        self.spans.get(d).is_some_and(|s| s.added <= seq && s.gone.is_none_or(|(g, _)| seq < g))
    }

    pub fn is_member(&self, d: &DeviceId) -> bool {
        self.member_at(d, self.head_seq)
    }

    /// The members now.
    pub fn roster(&self) -> BTreeSet<DeviceId> {
        self.spans.iter().filter(|(_, s)| s.gone.is_none()).map(|(d, _)| *d).collect()
    }

    pub fn epoch_at(&self, seq: u64) -> Option<u32> {
        self.epochs.get(seq as usize).copied()
    }

    pub fn hash_at(&self, seq: u64) -> Option<Hash> {
        self.hashes.get(seq as usize).copied()
    }

    /// Whether one more device may be added (the roster's size and the headroom kept for departures, B10).
    pub fn may_add(&self) -> bool {
        self.roster().len() < MAX_ROSTER && self.head_seq + 1 + ENTRIES_KEPT < MAX_ENTRIES && self.epoch() + EPOCHS_KEPT < EPOCHS_MOST
    }

    /// Takes the next entry, or says why not. Nothing changes on a refusal.
    pub fn extend(&mut self, e: &Entry) -> Result<(), Refused> {
        if e.seq <= self.head_seq {
            // An entry this device already holds must be the very same one.
            return if self.hash_at(e.seq) == Some(e.hash(&self.ctx)) { Ok(()) } else { Err(Refused::Mismatch) };
        }
        if e.seq != self.head_seq + 1 || e.prev != self.head_hash {
            return Err(Refused::Mismatch);
        }
        if e.seq >= MAX_ENTRIES {
            return Err(Refused::Invalid("the log is full"));
        }
        if !self.is_member(&e.by) {
            return Err(Refused::Invalid("signer is not a member"));
        }
        if !verify(&e.by, &e.signed_bytes(&self.ctx), &e.sig) {
            return Err(Refused::Invalid("signature"));
        }
        let epoch = self.epoch();
        let ok = match e.op {
            Op::Genesis => false,
            Op::Add => !self.spans.contains_key(&e.subject) && e.transcript.is_some() && e.key_epoch == epoch && self.may_add() && e.key_commit.is_none(),
            Op::Remove => e.subject != e.by && self.is_member(&e.subject) && e.transcript.is_none() && e.key_epoch == epoch + 1 && e.key_commit.is_some(),
            Op::Leave => e.subject == e.by && e.transcript.is_none() && e.key_epoch == epoch && e.key_commit.is_none(),
            Op::Rekey => e.subject == e.by && e.transcript.is_none() && e.key_epoch == epoch + 1 && !self.awaiting_rekey.is_empty() && e.key_commit.is_some(),
        };
        if !ok {
            return Err(Refused::Invalid("the entry breaks a rule of its op"));
        }
        let h = e.hash(&self.ctx);
        match e.op {
            Op::Add => {
                self.spans.insert(e.subject, Span { added: e.seq, gone: None });
                self.transcripts.insert(e.subject, e.transcript.unwrap_or_default());
            }
            Op::Remove => {
                if let Some(s) = self.spans.get_mut(&e.subject) {
                    s.gone = Some((e.seq, e.at));
                }
                self.awaiting_rekey.remove(&e.subject);
            }
            Op::Leave => {
                if let Some(s) = self.spans.get_mut(&e.subject) {
                    s.gone = Some((e.seq, e.at));
                }
                self.awaiting_rekey.insert(e.subject);
            }
            Op::Rekey => self.awaiting_rekey.clear(),
            Op::Genesis => {}
        }
        if let Some(c) = e.key_commit {
            self.commits.push(c);
        }
        self.head_seq = e.seq;
        self.head_hash = h;
        self.hashes.push(h);
        self.epochs.push(e.key_epoch);
        Ok(())
    }

    /// Takes the entries the server gave from `since` on: they must extend this chain. A genesis that is not this one says the
    /// log was replaced. On a refusal this chain is left as it was.
    pub fn extend_all(&mut self, genesis: Option<&Hash>, entries: &[Entry]) -> Result<(), Refused> {
        if genesis.is_some_and(|g| *g != self.genesis) {
            return Err(Refused::Replaced);
        }
        let mut next = self.clone();
        for e in entries {
            next.extend(e)?;
        }
        *self = next;
        Ok(())
    }

    /// Whether `ring` holds exactly this log's keys: one per epoch up to the current one, each the key its entry committed to.
    pub fn ring_matches(&self, ring: &Ring) -> bool {
        ring.len() == self.commits.len() && (0..ring.len() as u32).all(|e| ring.get(e).map(|k| key_commit(&self.ctx, e, k)) == self.commits.get(e as usize).copied())
    }

    /// A chain verified from genesis (a device that holds no head yet: a joining device).
    pub fn from_entries(ctx: &Ctx, entries: &[Entry]) -> Result<Self, Refused> {
        let first = entries.first().ok_or(Refused::Invalid("no genesis"))?;
        let mut c = Chain::start(ctx, first)?;
        for e in &entries[1..] {
            c.extend(e)?;
        }
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx {
        Ctx { env: "production".into(), member: 7 }
    }

    #[test]
    fn a_log_is_taken_only_as_it_extends_the_head() {
        let (a, b, c) = (DeviceKey::generate(), DeviceKey::generate(), DeviceKey::generate());
        let g = Entry::make(&ctx(), &a, 0, [0; 32], Op::Genesis, a.id(), None, 0, 1, Some([5; 32]));
        let mut chain = Chain::start(&ctx(), &g).unwrap();
        let add = Entry::make(&ctx(), &a, 1, chain.head_hash, Op::Add, b.id(), Some([9; 32]), 0, 2, None);
        chain.extend(&add).unwrap();
        assert!(chain.is_member(&b.id()));
        // A stranger cannot add; a member cannot skip an epoch; a removed key cannot come back.
        let bad = Entry::make(&ctx(), &c, 2, chain.head_hash, Op::Add, c.id(), Some([1; 32]), 0, 3, None);
        assert_eq!(chain.clone().extend(&bad), Err(Refused::Invalid("signer is not a member")));
        let skip = Entry::make(&ctx(), &a, 2, chain.head_hash, Op::Remove, b.id(), None, 2, 3, Some([5; 32]));
        assert!(chain.clone().extend(&skip).is_err());
        let rm = Entry::make(&ctx(), &a, 2, chain.head_hash, Op::Remove, b.id(), None, 1, 3, Some([5; 32]));
        chain.extend(&rm).unwrap();
        assert!(!chain.is_member(&b.id()) && chain.member_at(&b.id(), 1));
        let back = Entry::make(&ctx(), &a, 3, chain.head_hash, Op::Add, b.id(), Some([2; 32]), 1, 4, None);
        assert!(chain.clone().extend(&back).is_err());
        // A fork at a known place, a gap, another environment, another genesis.
        let fork = Entry::make(&ctx(), &a, 2, chain.hashes[1], Op::Remove, b.id(), None, 1, 99, Some([5; 32]));
        assert_eq!(chain.clone().extend(&fork), Err(Refused::Mismatch));
        let gap = Entry::make(&ctx(), &a, 5, chain.head_hash, Op::Leave, a.id(), None, 1, 3, None);
        assert_eq!(chain.clone().extend(&gap), Err(Refused::Mismatch));
        let other = Ctx { env: "development".into(), member: 7 };
        assert!(Chain::start(&other, &g).is_err());
        let g2 = Entry::make(&ctx(), &c, 0, [0; 32], Op::Genesis, c.id(), None, 0, 1, Some([5; 32]));
        assert_eq!(chain.clone().extend_all(Some(&g2.hash(&ctx())), &[]), Err(Refused::Replaced));
    }

    /// B10: near the limits an add is refused, never a departure: from the last add the log can take, every device can still
    /// leave with its rekey, and the whole ring then still fits the server's 8 KiB envelope.
    #[test]
    fn at_the_limit_every_device_can_still_leave_with_its_rekey() {
        let a = DeviceKey::generate();
        let g = Entry::make(&ctx(), &a, 0, [0; 32], Op::Genesis, a.id(), None, 0, 1, Some([5; 32]));
        let mut chain = Chain::start(&ctx(), &g).unwrap();
        let mut ring = crate::keys::Ring::first();
        let next = |chain: &Chain, key: &DeviceKey, op: Op, subject: DeviceId, t: Option<Hash>, ep: u32, commit: Option<Hash>| {
            Entry::make(&ctx(), key, chain.head_seq + 1, chain.head_hash, op, subject, t, ep, 1, commit)
        };
        // Devices come and go until an add is refused: exactly when fewer than 64 epochs would be left.
        loop {
            let b = DeviceKey::generate();
            let add = next(&chain, &a, Op::Add, b.id(), Some([9; 32]), chain.epoch(), None);
            if chain.extend(&add).is_err() {
                break;
            }
            let rm = next(&chain, &a, Op::Remove, b.id(), None, chain.epoch() + 1, Some([5; 32]));
            chain.extend(&rm).unwrap();
            ring = ring.next();
        }
        assert_eq!(chain.epoch(), EPOCHS_MOST - EPOCHS_KEPT);
        assert!(!chain.may_add());
        // One step back from the limit: the last add the log takes fills the roster, then every device but one leaves.
        let mut chain = Chain::start(&ctx(), &g).unwrap();
        let mut ring = crate::keys::Ring::first();
        while chain.epoch() + 1 + EPOCHS_KEPT < EPOCHS_MOST {
            let b = DeviceKey::generate();
            chain.extend(&next(&chain, &a, Op::Add, b.id(), Some([9; 32]), chain.epoch(), None)).unwrap();
            chain.extend(&next(&chain, &a, Op::Remove, b.id(), None, chain.epoch() + 1, Some([5; 32]))).unwrap();
            ring = ring.next();
        }
        let mut others = Vec::new();
        while chain.may_add() {
            let b = DeviceKey::generate();
            chain.extend(&next(&chain, &a, Op::Add, b.id(), Some([9; 32]), chain.epoch(), None)).unwrap();
            others.push(b);
        }
        assert_eq!(chain.roster().len(), MAX_ROSTER);
        for b in &others {
            chain.extend(&next(&chain, b, Op::Leave, b.id(), None, chain.epoch(), None)).unwrap();
            chain.extend(&next(&chain, &a, Op::Rekey, a.id(), None, chain.epoch() + 1, Some([5; 32]))).unwrap();
            ring = ring.next();
        }
        assert_eq!(chain.roster().len(), 1);
        assert!(chain.epoch() < EPOCHS_MOST && chain.head_seq < MAX_ENTRIES);
        // The ring of every epoch, sealed to the device left, fits the server's 8 KiB.
        assert_eq!(ring.len() as u32, chain.epoch() + 1);
        let sealed = ring.seal_to(&a.id()).unwrap();
        assert!(sealed.len() <= 8 * 1024, "sealed ring {} bytes", sealed.len());
        // And the largest ring a log can ever have fits too.
        let mut most = crate::keys::Ring::first();
        while (most.len() as u32) < EPOCHS_MOST {
            most = most.next();
        }
        assert!(most.seal_to(&a.id()).unwrap().len() <= 8 * 1024);
    }

    #[test]
    fn a_leave_waits_for_a_rekey_by_a_remaining_member() {
        let (a, b) = (DeviceKey::generate(), DeviceKey::generate());
        let g = Entry::make(&ctx(), &a, 0, [0; 32], Op::Genesis, a.id(), None, 0, 1, Some([5; 32]));
        let mut chain = Chain::start(&ctx(), &g).unwrap();
        chain.extend(&Entry::make(&ctx(), &a, 1, chain.head_hash, Op::Add, b.id(), Some([9; 32]), 0, 2, None)).unwrap();
        // No rekey without a leave.
        assert!(chain.clone().extend(&Entry::make(&ctx(), &a, 2, chain.head_hash, Op::Rekey, a.id(), None, 1, 3, Some([5; 32]))).is_err());
        chain.extend(&Entry::make(&ctx(), &b, 2, chain.head_hash, Op::Leave, b.id(), None, 0, 3, None)).unwrap();
        assert_eq!(chain.epoch(), 0);
        // The one who left cannot rekey; a remaining member does.
        assert!(chain.clone().extend(&Entry::make(&ctx(), &b, 3, chain.head_hash, Op::Rekey, b.id(), None, 1, 4, Some([5; 32]))).is_err());
        chain.extend(&Entry::make(&ctx(), &a, 3, chain.head_hash, Op::Rekey, a.id(), None, 1, 4, Some([5; 32]))).unwrap();
        assert_eq!(chain.epoch(), 1);
        assert!(chain.awaiting_rekey.is_empty());
    }
}
