//! The honest server, in memory: the same rules as the server's `services/n4n0/devices` (contracts v2), the reference the model
//! test checks devices against and the stand-in of tests with several devices. Not used by a build people run.

use crate::enc::Hash;
use crate::ids::DeviceId;
use crate::keys::{verify, Sig};
use crate::log::{Chain, Ctx, Entry, Op, Refused};
use crate::pairing::{self, PairState, Session};
use crate::server::{reset_answer_bytes, Fail, GrantOp, LogView, Page, PendingReset, Put, Server, Step};
use crate::wire::{Envelope, Item, MAX_ITEM};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub const PAIRING_MS: u64 = 10 * 60 * 1000;
pub const RESET_DELAY_MS: u64 = 24 * 3600 * 1000;
pub const MAX_ITEMS: usize = 2000;
/// The longest life an item may ask for (the server's clock).
pub const TTL_MOST: u64 = 30 * 24 * 3600 * 1000;
/// Operation ids remembered per member (their receipts).
pub const RECEIPTS: usize = 4000;
/// An expired item stays (served, marked expired by its own life) this long after it expired: a device that saw only an
/// older version learns of the newer one before the older one could outlive it (model test, seed 31).
pub const RETAIN_MS: u64 = 30 * 24 * 3600 * 1000;

#[derive(Clone)]
struct Pending {
    entry: Entry,
    envelope: Envelope,
    effective_at: u64,
}

#[derive(Default, Clone)]
struct Member {
    witnessed: u64,
    revoked: std::collections::BTreeSet<DeviceId>,
    entries: Vec<Entry>,
    chain: Option<Chain>,
    envelopes: Vec<Envelope>,
    items: BTreeMap<(String, String), (u64, Item)>,
    counter: u64,
    pairings: BTreeMap<[u8; 16], (Session, u64)>,
    reset: Option<Pending>,
    codes: BTreeMap<(GrantOp, DeviceId), String>,
    /// Operation id → the counter its write got, in order of arrival (bounded).
    receipts: Vec<Receipt>,
    /// Per device, the highest write sequence applied (A20): a sequence at or below it is a replay, however old.
    /// With the operation that took it (A33: the same sequence again under another operation is another copy of the key).
    applied: BTreeMap<DeviceId, (u64, String)>,
    /// Per device, the highest file mark it told (A32).
    marks: BTreeMap<DeviceId, u64>,
    /// Test counter: writes refused because another copy of the same key used their sequence (A33).
    clones: usize,
}

/// A write taken: its operation id, its counter, and the device and sequence it was taken at (A33: a sequence belongs to the
/// first operation that used it).
#[derive(Clone, Debug)]
struct Receipt {
    op: String,
    counter: u64,
    device: DeviceId,
    seq: u64,
}

#[derive(Default)]
pub struct State {
    members: BTreeMap<Ctx, Member>,
    pub now: u64,
    next: u64,
    /// Every item version ever accepted, by member, with its counter, operation id and the log's genesis then: the model
    /// test's ground truth.
    pub accepted: Vec<(Ctx, u64, String, Item, Hash)>,
    /// The server's time when each of `accepted` was taken (the lease test judges lapses by it).
    pub accepted_at: Vec<u64>,
    /// Test knobs (0: the protocol's numbers): how many receipts a member keeps, how many live items its mailbox takes.
    pub receipts_most: usize,
    pub items_most: usize,
    /// Test knob: the live items' ciphertext bytes a member's mailbox takes (0: the protocol's 4 MB).
    pub bytes_most: usize,
    /// Counts for tests: retries answered by their write sequence (no receipt left), writes refused by a full mailbox.
    pub seq_replays: usize,
    pub full_refusals: usize,
}

#[derive(Clone, Default)]
pub struct MemServer(pub Arc<Mutex<State>>);

impl MemServer {
    pub fn conn(&self, ctx: &Ctx, device: DeviceId) -> Conn {
        Conn { srv: self.clone(), ctx: ctx.clone(), device }
    }

    pub fn set_now(&self, now: u64) {
        self.0.lock().unwrap().now = now;
    }

    /// Writes refused because another copy of the same key used their sequence (tests).
    pub fn clones(&self) -> usize {
        self.0.lock().unwrap().members.values().map(|m| m.clones).sum()
    }

    /// Smaller limits than the protocol's, for tests: receipts kept per member, live items per mailbox (0: the protocol's).
    pub fn set_limits(&self, receipts: usize, items: usize) {
        let mut s = self.0.lock().unwrap();
        s.receipts_most = receipts;
        s.items_most = items;
    }

    /// The live bytes a mailbox takes, for tests (0: the protocol's).
    pub fn set_bytes_most(&self, bytes: usize) {
        self.0.lock().unwrap().bytes_most = bytes;
    }

    /// The one-time code sent "by email" for `op` to `device` (tests read it as the person would).
    pub fn code(&self, ctx: &Ctx, op: GrantOp, device: &DeviceId) -> Option<String> {
        self.0.lock().unwrap().members.get(ctx).and_then(|m| m.codes.get(&(op, *device)).cloned())
    }

    /// The server's own verified chain of a member.
    pub fn chain(&self, ctx: &Ctx) -> Option<Chain> {
        self.0.lock().unwrap().members.get(ctx).and_then(|m| m.chain.clone())
    }

    pub fn stored(&self, ctx: &Ctx) -> Vec<Item> {
        self.0.lock().unwrap().members.get(ctx).map(|m| m.items.values().map(|(_, i)| i.clone()).collect()).unwrap_or_default()
    }

    /// Tests of an adversary: a member's raw state cloned (to serve it later, as an old copy).
    pub fn log_entries(&self, ctx: &Ctx) -> Vec<Entry> {
        self.0.lock().unwrap().members.get(ctx).map(|m| m.entries.clone()).unwrap_or_default()
    }
}

pub struct Conn {
    srv: MemServer,
    pub ctx: Ctx,
    pub device: DeviceId,
}

impl Conn {
    /// The server behind (the model test's adversary reads it: a malicious server sees all it stores).
    pub fn server(&self) -> &MemServer {
        &self.srv
    }
}

fn refused(code: &str) -> Fail {
    Fail::Refused(code.to_string())
}

impl State {
    fn member(&mut self, ctx: &Ctx) -> &mut Member {
        self.members.entry(ctx.clone()).or_default()
    }

    /// A start over whose 24 hours passed takes effect (on any call).
    fn settle(&mut self, ctx: &Ctx) {
        let now = self.now;
        let m = self.member(ctx);
        if m.reset.as_ref().is_some_and(|p| p.effective_at <= now) {
            let p = m.reset.take().unwrap();
            install(m, ctx, p.entry, p.envelope);
        }
        // Items expired for a month go, as the database's sweep does (the counter stays: what comes next is higher).
        m.items.retain(|_, (_, i)| i.header.expires_at.saturating_add(RETAIN_MS) > now);
        m.pairings.retain(|_, (s, at)| {
            if now.saturating_sub(*at) > PAIRING_MS && !matches!(s.state, PairState::Done | PairState::Cancelled) {
                s.state = PairState::Expired;
            }
            true
        });
    }
}

/// A new log replaces whatever was there: its entries, envelopes, items and sessions go.
fn install(m: &mut Member, ctx: &Ctx, entry: Entry, envelope: Envelope) {
    let chain = Chain::start(ctx, &entry).expect("checked before");
    // A new log: of the sequences applied, only the installing device's stays (every other key of the old log can no longer
    // write here, so its entry can go: the map is bounded by the log; A26).
    let applied = m.applied.get(&entry.subject).map(|s| (entry.subject, s.clone())).into_iter().collect();
    let marks = m.marks.get(&entry.subject).map(|s| (entry.subject, *s)).into_iter().collect();
    let mut revoked = std::mem::take(&mut m.revoked);
    if let Some(old) = &m.chain {
        revoked.extend(old.spans.keys().filter(|id| !old.is_member(id)).copied());
    }
    // A legacy, explicitly authorized reset can designate its own signer.
    revoked.remove(&entry.subject);
    *m = Member { revoked, codes: std::mem::take(&mut m.codes), counter: m.counter, receipts: std::mem::take(&mut m.receipts), applied, marks, clones: m.clones, ..Member::default() };
    m.entries = vec![entry];
    m.chain = Some(chain);
    m.envelopes = vec![envelope];
}

impl Server for Conn {
    fn log(&mut self, after: Option<u64>, mark: u64) -> Result<LogView, Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.settle(&self.ctx);
        let now = s.now;
        let m = s.member(&self.ctx);
        let from = after.map_or(0, |a| a + 1) as usize;
        let floor = Some(m.applied.get(&self.device).map_or(0, |a| a.0));
        // The highest mark told before, then this one (A32).
        let told = m.marks.get(&self.device).copied().unwrap_or(0);
        if mark > told {
            m.marks.insert(self.device, mark);
        }
        let mark = Some(told);
        if m.chain.as_ref().is_some_and(|c| c.is_member(&self.device)) {
            m.witnessed = now;
        }
        Ok(LogView {
            revoked: m.revoked.contains(&self.device) && m.chain.as_ref().is_none_or(|c| !c.spans.contains_key(&self.device)),
            recoverable: m.chain.as_ref().is_some_and(|c| !c.spans.contains_key(&self.device)) && now.saturating_sub(m.witnessed) >= RESET_DELAY_MS,
            now,
            floor,
            mark,
            genesis: m.chain.as_ref().map(|c| c.genesis),
            entries: m.entries.iter().skip(from).cloned().collect(),
            pending_reset: m.reset.as_ref().map(|p| PendingReset { by: p.entry.by, name: String::new(), genesis: p.entry.hash(&self.ctx), effective_at: p.effective_at }),
        })
    }

    fn append(&mut self, entries: &[Entry], envelopes: &[Envelope], pairing: Option<&[u8; 16]>) -> Result<(), Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.settle(&self.ctx);
        let ctx = self.ctx.clone();
        let now = s.now;
        let me = self.device;
        let m = s.member(&ctx);
        let Some(chain) = m.chain.as_ref() else { return Err(refused("no_log")) };
        // One entry per append: each entry's own obligations (envelopes, pairing) are checked.
        if entries.len() != 1 {
            return Err(refused("bad_request"));
        }
        let first = &entries[0];
        if first.seq != chain.head_seq + 1 || first.prev != chain.head_hash {
            return Err(Fail::Conflict(None));
        }
        let mut next = chain.clone();
        for e in entries {
            if e.by != me {
                return Err(refused("not_signer"));
            }
            next.extend(e).map_err(|r| match r {
                Refused::Mismatch => Fail::Conflict(None),
                _ => refused("invalid_entry"),
            })?;
        }
        // Envelopes: made by the caller at the new head, to exactly the devices the last entry gives keys to.
        let last = entries.last().unwrap();
        let wanted: Vec<DeviceId> = match last.op {
            Op::Add => vec![last.subject],
            Op::Remove | Op::Rekey => next.roster().into_iter().collect(),
            _ => vec![],
        };
        let mut got: Vec<DeviceId> = envelopes.iter().map(|e| e.to).collect();
        got.sort();
        let mut want = wanted.clone();
        want.sort();
        if got != want || envelopes.iter().any(|e| e.by != me || e.log_seq != next.head_seq || e.log_hash != next.head_hash || e.epoch != next.epoch()) {
            return Err(refused("envelopes"));
        }
        if last.op == Op::Add {
            // The pairing must be confirmed by the new device over this very transcript, with this caller as its approver.
            let sid = pairing.ok_or_else(|| refused("pairing_required"))?;
            let (sess, _) = m.pairings.get(sid).ok_or_else(|| refused("pairing_required"))?;
            let t = session_transcript(&ctx, sess).ok_or_else(|| refused("pairing_required"))?;
            let ok = sess.state == PairState::ConfirmedNew && sess.approver == Some(me) && sess.new_device == last.subject && last.transcript == Some(t) && envelopes[0].transcript == Some(t);
            if !ok {
                return Err(refused("pairing_required"));
            }
            m.pairings.get_mut(sid).unwrap().0.state = PairState::Done;
        }
        if next.roster().is_empty() {
            // The last device left: nothing can read what is kept any more, so all of it goes (no log again).
            let revoked = std::mem::take(&mut m.revoked);
            *m = Member { revoked, codes: std::mem::take(&mut m.codes), counter: m.counter, ..Member::default() };
            return Ok(());
        }
        if last.op == Op::Remove {
            m.revoked.insert(last.subject);
        }
        m.witnessed = now;
        m.entries.extend(entries.iter().cloned());
        m.envelopes.retain(|e| !want.contains(&e.to) || e.epoch > next.epoch());
        m.envelopes.extend(envelopes.iter().cloned());
        m.chain = Some(next);
        Ok(())
    }

    fn genesis(&mut self, entry: &Entry, envelope: &Envelope, op: GrantOp, code: &str) -> Result<(), Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.settle(&self.ctx);
        let now = s.now;
        let ctx = self.ctx.clone();
        let me = self.device;
        let m = s.member(&ctx);
        let auto = op == GrantOp::Genesis && code.is_empty();
        if auto && (m.revoked.contains(&me) || m.chain.as_ref().is_some_and(|c| c.spans.contains_key(&me) || now.saturating_sub(m.witnessed) < RESET_DELAY_MS)) {
            return Err(refused("log_exists"));
        }
        if !auto && m.codes.get(&(op, me)).map(String::as_str) != Some(code) {
            return Err(refused("grant"));
        }
        let chain = Chain::start(&ctx, entry).map_err(|_| refused("invalid_entry"))?;
        if entry.by != me || envelope.to != me || envelope.by != me || envelope.log_seq != 0 || envelope.log_hash != chain.head_hash || envelope.epoch != 0 {
            return Err(refused("envelopes"));
        }
        m.codes.remove(&(op, me));
        match (op, m.chain.is_some()) {
            (GrantOp::Genesis, exists) if !exists || auto => {
                install(m, &ctx, entry.clone(), envelope.clone());
                m.witnessed = now;
            }
            (GrantOp::Reset, true) => m.reset = Some(Pending { entry: entry.clone(), envelope: envelope.clone(), effective_at: now + RESET_DELAY_MS }),
            _ => return Err(refused("grant")),
        }
        Ok(())
    }

    fn request_code(&mut self, op: GrantOp) -> Result<(), Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.next += 1;
        let code = format!("{:06}", 100_000 + s.next % 900_000);
        let me = self.device;
        s.member(&self.ctx).codes.insert((op, me), code);
        Ok(())
    }

    fn answer_reset(&mut self, accept: bool, genesis: &Hash, sig: &Sig) -> Result<(), Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.settle(&self.ctx);
        let ctx = self.ctx.clone();
        let me = self.device;
        let m = s.member(&ctx);
        let member = m.chain.as_ref().is_some_and(|c| c.is_member(&me));
        let Some(p) = m.reset.clone() else { return Err(refused("no_reset")) };
        if !member || p.entry.hash(&ctx) != *genesis || !verify(&me, &reset_answer_bytes(&ctx, genesis, accept), sig) {
            return Err(refused("not_member"));
        }
        m.reset = None;
        if accept {
            install(m, &ctx, p.entry, p.envelope);
        }
        Ok(())
    }

    fn envelopes(&mut self) -> Result<Vec<Envelope>, Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.settle(&self.ctx);
        let me = self.device;
        Ok(s.member(&self.ctx).envelopes.iter().filter(|e| e.to == me).cloned().collect())
    }

    fn items(&mut self, after: u64) -> Result<Page, Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.settle(&self.ctx);
        let m = s.member(&self.ctx);
        let me = self.device;
        if !m.chain.as_ref().is_some_and(|c| c.is_member(&me)) {
            return Err(refused("not_member"));
        }
        let mut all: Vec<(u64, Item)> = m.items.values().filter(|(c, _)| *c > after).cloned().collect();
        all.sort_by_key(|(c, _)| *c);
        let more = all.len() > 50;
        all.truncate(50);
        let cursor = all.last().map_or(after, |(c, _)| *c);
        Ok(Page { items: all, cursor, more, now: s.now })
    }

    fn put(&mut self, expected: u64, item: &Item, op: &str, seq: u64) -> Result<Put, Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.settle(&self.ctx);
        let ctx = self.ctx.clone();
        let me = self.device;
        let now = s.now;
        let receipts_most = if s.receipts_most == 0 { RECEIPTS } else { s.receipts_most };
        let items_most = if s.items_most == 0 { MAX_ITEMS } else { s.items_most };
        let bytes_most = if s.bytes_most == 0 { 4 << 20 } else { s.bytes_most };
        // The production route's rule (codec.js `opId`): an id it would refuse is refused here too (B6).
        if !(8..=64).contains(&op.len()) || !op.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'.' | b'-')) {
            return Err(refused("bad_request"));
        }
        let m = s.member(&ctx);
        // The same operation again: its first receipt, nothing written.
        if let Some(c) = m.receipts.iter().find(|r| r.op == op).map(|r| r.counter) {
            return Ok(Put { counter: c, replay: true, floor: m.applied.get(&me).map_or(0, |a| a.0) });
        }
        // Sequence 0 only ASKS (A33): its receipt if it was taken, else nothing written (a restored file's doubtful change).
        if seq == 0 {
            return Ok(Put { counter: 0, replay: true, floor: m.applied.get(&me).map_or(0, |a| a.0) });
        }
        let Some(chain) = m.chain.as_ref() else { return Err(refused("not_member")) };
        let h = &item.header;
        // The writer is the caller, a member now, writing under the CURRENT epoch with no rekey owed (F03), signed.
        let sig_ok = verify(&h.writer, &crate::enc::Enc::new("orbiters-item-sig/2").bytes(&h.bytes(&ctx)).bytes(&crate::enc::sha256(&item.ciphertext)).done(), &item.sig);
        if h.writer != me || !chain.is_member(&me) || !sig_ok || h.log_seq > chain.head_seq || chain.epoch_at(h.log_seq) != Some(h.epoch) {
            return Err(refused("not_member"));
        }
        if h.epoch != chain.epoch() {
            return Err(refused("stale_epoch"));
        }
        if !chain.awaiting_rekey.is_empty() {
            return Err(refused("rekey_pending"));
        }
        if item.ciphertext.len() > MAX_ITEM {
            return Err(refused("item_too_large"));
        }
        if h.expires_at > now + TTL_MOST || h.expires_at <= now {
            return Err(refused("expiry"));
        }
        let key = (h.kind.clone(), h.id.clone());
        let stored = m.items.get(&key).map(|(_, i)| i.header.version).unwrap_or(0);
        if stored != expected || h.version != expected + 1 {
            return Err(Fail::Conflict(m.items.get(&key).map(|(_, i)| Box::new(i.clone()))));
        }
        // An older write of this device, its receipt long gone: applied once already (or overtaken by a later one of the same
        // device, which sends one at a time): never applied again over what came since (A20, B4). After the compare-and-set,
        // as on the production route.
        if let Some((floor, last)) = m.applied.get(&me).cloned().filter(|a| seq <= a.0) {
            // That sequence was taken by ANOTHER operation of this key: a second copy of this device writes (A33). Known from the
            // latest applied sequence whatever the receipts, and from the receipts for earlier ones.
            if (seq == floor && last != op) || m.receipts.iter().any(|r| r.device == me && r.seq == seq && r.op != op) {
                m.clones += 1;
                return Err(refused("key_cloned"));
            }
            s.seq_replays += 1;
            return Ok(Put { counter: 0, replay: true, floor });
        }
        let live = m.items.values().filter(|(_, i)| i.header.expires_at > now).count();
        // As the production route: the live count (a replaced live item needs no room) and the live bytes (its own given back).
        let replaced = m.items.get(&key).filter(|(_, i)| i.header.expires_at > now).map(|(_, i)| i.ciphertext.len());
        let bytes: usize = m.items.values().filter(|(_, i)| i.header.expires_at > now).map(|(_, i)| i.ciphertext.len()).sum::<usize>() - replaced.unwrap_or(0) + item.ciphertext.len();
        if (replaced.is_none() && live >= items_most) || bytes > bytes_most {
            s.full_refusals += 1;
            return Err(refused("mailbox_full"));
        }
        let genesis = chain.genesis;
        m.counter += 1;
        let c = m.counter;
        m.items.insert(key, (c, item.clone()));
        m.receipts.push(Receipt { op: op.to_string(), counter: c, device: me, seq });
        m.applied.insert(me, (seq, op.to_string()));
        if m.receipts.len() > receipts_most {
            m.receipts.remove(0);
        }
        s.accepted.push((ctx, c, op.to_string(), item.clone(), genesis));
        s.accepted_at.push(now);
        Ok(Put { counter: c, replay: false, floor: seq })
    }

    fn pairing_open(&mut self, name: &str, platform: &str) -> Result<Session, Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.settle(&self.ctx);
        s.next += 1;
        let n = s.next;
        let now = s.now;
        let me = self.device;
        let m = s.member(&self.ctx);
        if m.revoked.contains(&me) || m.chain.as_ref().is_none_or(|c| c.spans.contains_key(&me)) {
            return Err(refused("not_joinable"));
        }
        for (sess, _) in m.pairings.values_mut() {
            if sess.new_device == me && !matches!(sess.state, PairState::Done | PairState::Expired) {
                sess.state = PairState::Cancelled;
            }
        }
        let mut id = [0u8; 16];
        id[..8].copy_from_slice(&n.to_be_bytes());
        id[8..].copy_from_slice(&crate::keys::random32()[..8]);
        let sess = Session { id, new_device: me, name: name.chars().take(64).collect(), platform: platform.chars().take(16).collect(), approver: None, commit: None, nonce: None, opening: None, confirm: None, state: PairState::Offered };
        m.pairings.insert(id, (sess.clone(), now));
        Ok(sess)
    }

    fn pairings(&mut self) -> Result<Vec<Session>, Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.settle(&self.ctx);
        let me = self.device;
        let m = s.member(&self.ctx);
        let member = m.chain.as_ref().is_some_and(|c| c.is_member(&me));
        Ok(m.pairings.values().map(|(s, _)| s).filter(|s| s.new_device == me || member).cloned().collect())
    }

    fn pairing_step(&mut self, sid: &[u8; 16], step: Step) -> Result<(), Fail> {
        let mut s = self.srv.0.lock().unwrap();
        s.settle(&self.ctx);
        let ctx = self.ctx.clone();
        let me = self.device;
        let m = s.member(&ctx);
        let member = m.chain.as_ref().is_some_and(|c| c.is_member(&me));
        let Some((sess, _)) = m.pairings.get_mut(sid) else { return Err(refused("not_found")) };
        use PairState::*;
        // Only a participant moves a session, or cancels it by a wrong step (S10): the new device, its approver, or a member
        // before anyone committed.
        if me != sess.new_device && sess.approver != Some(me) && !(member && sess.approver.is_none()) {
            return Err(refused("not_participant"));
        }
        // A finished session stays as it ended.
        if matches!(sess.state, Done | Cancelled | Expired) {
            return Err(refused("pairing_order"));
        }
        // One shot each: a second, different value cancels the session.
        let order = |sess: &mut Session| {
            sess.state = Cancelled;
            refused("pairing_order")
        };
        match (step, sess.state) {
            (Step::Cancel, Offered | Committed | Answered | Revealed | ConfirmedNew) if me == sess.new_device || sess.approver == Some(me) || (member && sess.approver.is_none()) => {
                sess.state = Cancelled;
            }
            (Step::Commit(c), Offered) if member && me != sess.new_device => {
                sess.approver = Some(me);
                sess.commit = Some(c);
                sess.state = Committed;
            }
            (Step::Nonce(n), Committed) if me == sess.new_device => {
                sess.nonce = Some(n);
                sess.state = Answered;
            }
            (Step::Reveal(r), Answered) if sess.approver == Some(me) => {
                let a = sess.approver.unwrap();
                if Some(pairing::commitment(&ctx, &sess.id, &a, &sess.new_device, &r)) != sess.commit {
                    sess.state = Cancelled;
                    return Err(refused("pairing_failed"));
                }
                sess.opening = Some(r);
                sess.state = Revealed;
            }
            (Step::Confirm(sig), Revealed) if me == sess.new_device => {
                let t = session_transcript(&ctx, sess).ok_or_else(|| refused("pairing_order"))?;
                if !pairing::confirmed(&ctx, &sess.new_device, &t, &sig) {
                    return Err(order(sess));
                }
                sess.confirm = Some(sig);
                sess.state = ConfirmedNew;
            }
            _ => return Err(order(sess)),
        }
        Ok(())
    }
}

/// The transcript of a session whose values are all set.
pub fn session_transcript(ctx: &Ctx, s: &Session) -> Option<Hash> {
    Some(pairing::transcript(ctx, &s.id, &s.approver?, &s.new_device, &s.name, &s.platform, &s.commit?, &s.nonce?, &s.opening?))
}
