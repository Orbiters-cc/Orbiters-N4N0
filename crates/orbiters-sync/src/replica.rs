//! A device's side of the member's devices: its registration and session, the key ring, the devices it trusts, and its copy of
//! the mailbox, caught up from a cursor and written with compare-and-set (a conflict is merged by the kind's rule and written
//! again). The desktop keeps [`Saved`] in its own sealed file between runs; a phone will in its own store.
//!
//! What the server says is checked where it can be (review of 2026-11-30): a key is taken only from a device this one trusts —
//! itself, a device of its trusted roster, or, for a device being added, the device it compared codes with and the person
//! confirmed — over that device's signature, for this account, environment and epoch, never an older epoch than one taken
//! before; a key is sealed only to devices of the trusted roster; a deletion the server declares does not erase what this device
//! read; an item that cannot be opened keeps what was read before and is read again later.

use crate::api::{code_of, ApiError, Client, Devices, Envelope, Item, Message, Transport};
use crate::crypt;
use crate::hlc::{Clock, Hlc};
use crate::ids::DeviceId;
use crate::keys::{verify_envelope, KeyRing};
use crate::merge::{self, Record};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

/// How long a device may stay away before it reads the whole mailbox again (tombstones expire after 30 days).
pub const FULL_AFTER_MS: u64 = 25 * 24 * 3600 * 1000;
/// Items re-encrypted under the current epoch per catch-up (lazily, after a rotation; the epochs they need are kept meanwhile).
const REWRITE_MOST: usize = 20;
const CONFLICT_TRIES: usize = 6;
const DAY_MS: u64 = 24 * 3600 * 1000;
/// Direct messages remembered, against replays.
const SEEN_MESSAGES: usize = 256;

/// The kind under which a device approved by another is told to the rest (`source` = its id; a removal is a tombstone).
pub const ROSTER: &str = "roster";

/// One item as this device last knew it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub version: u32,
    pub epoch: u32,
    /// What was read of it (kept when the server declares it deleted or a newer version cannot be opened).
    pub record: Option<Record>,
    /// The member's counter of its last change as read here (never reused, unlike a version after an expiry: review B15).
    #[serde(default)]
    pub seq: u64,
    /// When it expires (Unix ms; 0: unknown).
    #[serde(default)]
    pub expires_ms: u64,
}

/// What a device keeps between runs (the ring is kept apart, sealed: [`KeyRing::export`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub member_id: u64,
    pub cursor: u64,
    /// Unix ms of the last whole catch-up.
    pub synced_at_ms: u64,
    /// "kind/id" → entry.
    pub entries: BTreeMap<String, Entry>,
    /// The approved devices this device trusts (its own roster): keys go only to them, and only come from them.
    #[serde(default)]
    pub trusted: BTreeSet<DeviceId>,
    /// While pending: the approving devices whose code the person confirmed here (a key is taken from them only).
    #[serde(default)]
    pub pinned: BTreeSet<DeviceId>,
    /// The highest key epoch taken: never an older one after it.
    #[serde(default)]
    pub epoch_seen: u32,
    /// The hybrid clock's last time (ms, counter), so a restart never goes back.
    #[serde(default)]
    pub clock: (u64, u32),
}

/// An item that changed here from another device: what it is now (`None`: gone).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub kind: String,
    pub id: String,
    pub record: Option<Record>,
}

/// Where this device stands with the member's devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Approved, with the key.
    Ready,
    /// Waiting for an approved device to approve it.
    Pending,
}

pub struct Replica<T: Transport> {
    pub client: Client<T>,
    /// The environment the account is of (production, development): bound into every ring and envelope.
    scope: String,
    ring: Option<KeyRing>,
    saved: Saved,
    clock: Clock,
    standing: Option<Standing>,
    /// Comparisons under way, this run only (a restart starts a comparison again): as the approver, the value committed to,
    /// by pending device; as the pending device, the commitment answered and the value sent, by approver.
    committed: HashMap<DeviceId, [u8; 32]>,
    sent: HashMap<DeviceId, (String, [u8; 32])>,
    /// The codes of the comparisons finished, by the other device.
    codes: HashMap<DeviceId, String>,
    seen_messages: VecDeque<String>,
}

fn key(kind: &str, id: &str) -> String {
    format!("{kind}/{id}")
}

/// Unix ms of an ISO time the server gives ("2026-11-30T12:34:56.789Z"); 0 when it is not one.
pub fn iso_ms(text: &str) -> u64 {
    let n = |a: usize, b: usize| text.get(a..b).and_then(|t| t.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d), Some(hh), Some(mm), Some(ss)) = (n(0, 4), n(5, 7), n(8, 10), n(11, 13), n(14, 16), n(17, 19)) else { return 0 };
    let ms = if text.as_bytes().get(19) == Some(&b'.') { n(20, 23).unwrap_or(0) } else { 0 };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let total = ((days * 24 + hh) * 60 + mm) * 60 + ss;
    if total < 0 {
        0
    } else {
        (total as u64) * 1000 + ms as u64
    }
}

impl<T: Transport> Replica<T> {
    /// `scope`: the environment the account is of ("production", "development"…).
    pub fn new(client: Client<T>, scope: &str, ring: Option<KeyRing>, saved: Saved) -> Self {
        let clock = Clock::resume(&client.id().to_string(), saved.clock.0, saved.clock.1);
        Self { client, scope: scope.to_string(), ring, saved, clock, standing: None, committed: HashMap::new(), sent: HashMap::new(), codes: HashMap::new(), seen_messages: VecDeque::new() }
    }

    pub fn ring(&self) -> Option<&KeyRing> {
        self.ring.as_ref()
    }

    pub fn saved(&self) -> &Saved {
        &self.saved
    }

    pub fn id(&self) -> DeviceId {
        self.client.id()
    }

    /// Approved and holding the key (not only historical key material: review S07).
    pub fn ready(&self) -> bool {
        self.standing == Some(Standing::Ready) && self.ring.is_some()
    }

    /// The keys and what was read with them go (made pending, removed): what the person confirmed while pending stays.
    fn forget_keys(&mut self) {
        self.ring = None;
        self.standing = Some(Standing::Pending);
        let pinned = std::mem::take(&mut self.saved.pinned);
        self.saved = Saved { member_id: self.saved.member_id, pinned, clock: self.clock.last(), ..Saved::default() };
    }

    /// Registers (or signs in) as a device of the member the credential is, and gets the key when approved: a first device
    /// makes it.
    pub fn connect(&mut self) -> anyhow::Result<Standing> {
        let registered = self.client.register()?;
        if self.saved.member_id != registered.member_id {
            // Another account signed in here: nothing of the previous one is kept.
            self.ring = None;
            self.saved = Saved { member_id: registered.member_id, clock: self.clock.last(), ..Saved::default() };
        }
        if !registered.device.approved() {
            self.forget_keys();
            return Ok(Standing::Pending);
        }
        self.refresh_key()
    }

    /// A ring sealed to `to` with this device's signature.
    fn envelope(&self, ring: &KeyRing, to: &DeviceId) -> anyhow::Result<Envelope> {
        let sealed_key = ring.seal_to(to)?;
        let signature = self.client.key().sign_envelope(&self.scope, self.saved.member_id, to, ring.epoch(), &sealed_key);
        Ok(Envelope { sealed_key, signature })
    }

    /// The key as the server holds it sealed for this device, taken only from a device this one trusts; a first device (no key
    /// yet, no other approved device) makes it.
    pub fn refresh_key(&mut self) -> anyhow::Result<Standing> {
        let me = self.id();
        match self.client.key_sealed() {
            Ok(sealed) => {
                if self.ring.as_ref().map(KeyRing::epoch) == Some(sealed.epoch) {
                    self.standing = Some(Standing::Ready);
                    return Ok(Standing::Ready);
                }
                let sealer = sealed.sealer.ok_or_else(|| anyhow::anyhow!("the key comes with no sealer"))?;
                let trusted_sealer = sealer == me || if self.saved.trusted.is_empty() { self.saved.pinned.contains(&sealer) } else { self.saved.trusted.contains(&sealer) };
                if !trusted_sealer {
                    if self.saved.trusted.is_empty() {
                        // Approved by a device the person did not confirm here: no key is taken (it waits, pending, for one).
                        self.ring = None;
                        self.standing = Some(Standing::Pending);
                        return Ok(Standing::Pending);
                    }
                    // An established device keeps its key: one from a device it does not trust is refused, loudly.
                    anyhow::bail!("Orbiters offered this device a key from a device none of yours added");
                }
                anyhow::ensure!(verify_envelope(&sealer, &self.scope, self.saved.member_id, &me, sealed.epoch, &sealed.sealed_key, &sealed.signature), "the key's signature is wrong");
                anyhow::ensure!(sealed.epoch >= self.saved.epoch_seen, "an older key than one already taken");
                let ring = KeyRing::open(self.client.key(), &self.scope, self.saved.member_id, &sealed.sealed_key)?;
                anyhow::ensure!(ring.epoch() == sealed.epoch, "the key's epoch is not the one announced");
                anyhow::ensure!(ring.roster.contains(&me) && ring.roster.contains(&sealer), "the key's roster does not name its devices");
                // A new ring with nothing of what this device read before ("Start over" elsewhere) starts from the beginning.
                if self.ring.as_ref().is_some_and(|old| old.id_key() != ring.id_key()) {
                    let keep = (self.saved.member_id, self.clock.last());
                    self.saved = Saved { member_id: keep.0, clock: keep.1, ..Saved::default() };
                }
                self.saved.trusted = ring.roster.clone();
                self.saved.epoch_seen = sealed.epoch;
                self.saved.pinned.clear();
                self.ring = Some(ring);
                self.standing = Some(Standing::Ready);
                Ok(Standing::Ready)
            }
            Err(e) if code_of(&e) == Some("not_approved") => {
                // Made pending again ("Start over" on another device, or removed): what it read under the old key is of no use.
                self.forget_keys();
                Ok(Standing::Pending)
            }
            Err(e) if code_of(&e) == Some("not_found") => {
                let devices = self.client.devices()?;
                let others = devices.devices.iter().any(|d| d.approved() && d.device_id != me);
                anyhow::ensure!(!others, "approved devices exist but none sealed the key to this one");
                let roster = BTreeSet::from([me]);
                let ring = KeyRing::new(&self.scope, self.saved.member_id, devices.epoch + 1).with_roster(&roster);
                self.client.put_first_key(ring.epoch(), &self.envelope(&ring, &me)?)?;
                self.saved = Saved { member_id: self.saved.member_id, trusted: roster, epoch_seen: ring.epoch(), clock: self.clock.last(), ..Saved::default() };
                self.ring = Some(ring);
                self.standing = Some(Standing::Ready);
                Ok(Standing::Ready)
            }
            Err(e) => Err(e),
        }
    }

    pub fn devices(&self) -> anyhow::Result<Devices> {
        self.client.devices()
    }

    fn ring_or_fail(&self) -> anyhow::Result<&KeyRing> {
        self.ring.as_ref().filter(|_| self.standing != Some(Standing::Pending)).ok_or_else(|| anyhow::anyhow!("this device has no key yet"))
    }

    fn open(&mut self, item: &Item, now_ms: u64) -> Option<Record> {
        let sealed = item.ciphertext.as_deref().filter(|_| !item.deleted)?;
        let ring = self.ring.as_ref()?;
        let plain = crypt::open_item(ring, &item.kind, &item.id, item.version, item.epoch, sealed).ok()?;
        let record: Record = serde_json::from_slice(&plain).ok()?;
        self.clock.observe(&record.hlc, now_ms);
        Some(record)
    }

    /// Reads what changed since the cursor (everything, after a long absence) and re-encrypts a few items of older epochs.
    pub fn catch_up(&mut self, now_ms: u64) -> anyhow::Result<Vec<Change>> {
        self.catch_up_once(now_ms, true)
    }

    fn catch_up_once(&mut self, now_ms: u64, may_refresh: bool) -> anyhow::Result<Vec<Change>> {
        self.ring_or_fail()?;
        let full = now_ms.saturating_sub(self.saved.synced_at_ms) > FULL_AFTER_MS;
        let start = if full { 0 } else { self.saved.cursor };
        let mut cursor = start;
        let mut seen = BTreeSet::new();
        let mut changes = Vec::new();
        // The first change that could not be opened: the cursor stays before it, so it is read again (review B07).
        let mut unread: Option<u64> = None;
        let mut newer_key = false;
        loop {
            let page = self.client.mailbox(cursor, None)?;
            for item in &page.items {
                let k = key(&item.kind, &item.id);
                seen.insert(k.clone());
                if let Some(e) = self.saved.entries.get(&k) {
                    let known = if e.seq != 0 { e.seq >= item.seq } else { e.version >= item.version };
                    if known {
                        continue;
                    }
                }
                let expires_ms = item.expires_at.as_deref().map(iso_ms).unwrap_or(0);
                let before = self.saved.entries.get(&k).and_then(|e| e.record.clone());
                let server_deleted = item.deleted || item.ciphertext.is_none();
                let record = if server_deleted {
                    // A deletion the server declares is not authenticated (review B16): what was read stays, but for a device's
                    // address, which the server removes with the device.
                    if item.kind == "link" { None } else { before.clone() }
                } else {
                    match self.open(item, now_ms) {
                        Some(r) => Some(r),
                        None => {
                            // Not readable now: what was read stays, and it is read again (after a newer key, if it needs one).
                            unread = Some(unread.map_or(item.seq, |u| u.min(item.seq)));
                            newer_key |= self.ring.as_ref().is_some_and(|r| item.epoch > r.epoch());
                            continue;
                        }
                    }
                };
                self.saved.entries.insert(k, Entry { version: item.version, epoch: item.epoch, record: record.clone(), seq: item.seq, expires_ms });
                if before != record {
                    changes.push(Change { kind: item.kind.clone(), id: item.id.clone(), record });
                }
            }
            cursor = page.cursor.max(cursor);
            // Kept page by page (review B08): a later page that fails does not lose this one.
            self.saved.cursor = unread.map_or(cursor, |u| cursor.min(u.saturating_sub(1)));
            if !page.more {
                break;
            }
        }
        if full && unread.is_none() {
            // What the whole listing no longer has expired meanwhile.
            let gone: Vec<String> = self.saved.entries.keys().filter(|k| !seen.contains(*k)).cloned().collect();
            for k in gone {
                if let Some(Entry { record: Some(_), .. }) = self.saved.entries.remove(&k) {
                    let (kind, id) = k.split_once('/').unwrap_or((&k, ""));
                    changes.push(Change { kind: kind.to_string(), id: id.to_string(), record: None });
                }
            }
            self.saved.synced_at_ms = now_ms;
        }
        // Expired here too, on time (review S01).
        let expired: Vec<String> = self.saved.entries.iter().filter(|(_, e)| e.expires_ms != 0 && e.expires_ms <= now_ms).map(|(k, _)| k.clone()).collect();
        for k in expired {
            if let Some(Entry { record: Some(_), .. }) = self.saved.entries.remove(&k) {
                let (kind, id) = k.split_once('/').unwrap_or((&k, ""));
                changes.push(Change { kind: kind.to_string(), id: id.to_string(), record: None });
            }
        }
        self.apply_roster();
        self.saved.clock = self.clock.last();
        if newer_key && may_refresh {
            // An item under a key not taken yet: the key, then the same reading again, once.
            self.refresh_key()?;
            let mut more = self.catch_up_once(now_ms, false)?;
            changes.append(&mut more);
            return Ok(changes);
        }
        self.rewrite_older(now_ms);
        Ok(changes)
    }

    /// Devices added by another device since this one's last key: trusted too. Only additions written under the current key or
    /// later count (a removed device, which kept older keys, cannot add one); a removal is a tombstone.
    fn apply_roster(&mut self) {
        let floor = self.saved.epoch_seen;
        let prefix = format!("{ROSTER}/");
        let mut add = Vec::new();
        let mut drop = Vec::new();
        for (k, e) in &self.saved.entries {
            let (true, Some(r)) = (k.starts_with(&prefix), e.record.as_ref()) else { continue };
            let Ok(device) = r.source.parse::<DeviceId>() else { continue };
            if r.deleted {
                drop.push(device);
            } else if e.epoch >= floor {
                add.push(device);
            }
        }
        for d in drop {
            if d != self.id() {
                self.saved.trusted.remove(&d);
            }
        }
        self.saved.trusted.extend(add);
    }

    /// Items still under an older epoch are written again under the current one (content and expiry unchanged).
    fn rewrite_older(&mut self, now_ms: u64) {
        let Some(epoch) = self.ring.as_ref().map(KeyRing::epoch) else { return };
        let older: Vec<(String, Record, u64)> =
            self.saved.entries.iter().filter(|(_, e)| e.epoch < epoch && e.record.is_some()).take(REWRITE_MOST).map(|(k, e)| (k.clone(), e.record.clone().unwrap(), e.expires_ms)).collect();
        for (k, record, expires_ms) in older {
            let (kind, id) = k.split_once('/').unwrap_or((&k, ""));
            let (kind, id) = (kind.to_string(), id.to_string());
            let ttl = (expires_ms > now_ms).then(|| (expires_ms - now_ms).div_ceil(DAY_MS).clamp(1, 30) as u32);
            // A failure leaves it under its epoch, which rotations keep while it is needed; tried again next time.
            let _ = self.put(&kind, &id, record, ttl);
        }
    }

    /// The live records of a kind: source → record (tombstones included, so that a hide is seen as one).
    pub fn records(&self, kind: &str) -> Vec<&Record> {
        let prefix = format!("{kind}/");
        self.saved.entries.iter().filter(|(k, _)| k.starts_with(&prefix)).filter_map(|(_, e)| e.record.as_ref()).collect()
    }

    /// The id an item about `source` has in this kind.
    pub fn item_id(&self, kind: &str, source: &str) -> anyhow::Result<String> {
        if kind == "link" {
            return Ok(self.id().to_string());
        }
        crypt::item_id(self.ring_or_fail()?, kind, source)
    }

    /// The record about `source` in this kind, as this device knows it.
    pub fn record(&self, kind: &str, source: &str) -> Option<&Record> {
        let id = self.item_id(kind, source).ok()?;
        self.saved.entries.get(&key(kind, &id))?.record.as_ref()
    }

    /// A new version of the item about `source`: merged with what is known by the kind's rule and written. The record now held.
    pub fn write(&mut self, kind: &str, source: &str, body: Value, deleted: bool, now_ms: u64) -> anyhow::Result<Record> {
        self.write_for(kind, source, body, deleted, now_ms, None)
    }

    /// [`Self::write`] kept `ttl_days` (1 to 30; the kind's default when `None`).
    pub fn write_for(&mut self, kind: &str, source: &str, body: Value, deleted: bool, now_ms: u64, ttl_days: Option<u32>) -> anyhow::Result<Record> {
        let id = self.item_id(kind, source)?;
        let record = Record { v: 1, source: source.to_string(), hlc: self.clock.tick(now_ms), deleted, body };
        self.saved.clock = self.clock.last();
        let merged = match self.saved.entries.get(&key(kind, &id)).and_then(|e| e.record.as_ref()) {
            Some(known) => {
                let merged = merge::merge(merge::rule(kind), known, &record);
                // A grow-only fact already there, a tombstone already down: nothing to write.
                if &merged == known {
                    return Ok(merged);
                }
                merged
            }
            None => record,
        };
        self.put(kind, &id, merged, ttl_days)
    }

    /// Writes `record` at the next version; on a conflict, merges with what is stored and tries again.
    fn put(&mut self, kind: &str, id: &str, mut record: Record, ttl_days: Option<u32>) -> anyhow::Result<Record> {
        let ttl = ttl_days.or((kind == "link").then_some(7));
        for _ in 0..CONFLICT_TRIES {
            let version = self.saved.entries.get(&key(kind, id)).map_or(0, |e| e.version) + 1;
            let ring = self.ring_or_fail()?;
            let (epoch, sealed) = crypt::seal_item(ring, kind, id, version, &serde_json::to_vec(&record)?)?;
            match self.client.put_item(kind, id, version, epoch, &sealed, ttl) {
                Ok(item) => {
                    let expires_ms = item.expires_at.as_deref().map(iso_ms).unwrap_or(0);
                    self.saved.entries.insert(key(kind, id), Entry { version: item.version, epoch, record: Some(record.clone()), seq: item.seq, expires_ms });
                    return Ok(record);
                }
                Err(e) if code_of(&e) == Some("version_conflict") => {
                    let stored = e.downcast_ref::<ApiError>().and_then(|a| a.item.clone());
                    let Some(stored) = stored else {
                        // Expired meanwhile: written again from version 1.
                        self.saved.entries.remove(&key(kind, id));
                        continue;
                    };
                    let now = stored.updated_at.as_deref().map(iso_ms).unwrap_or(0);
                    let theirs = self.open(&stored, now);
                    let before = self.saved.entries.get(&key(kind, id)).and_then(|e| e.record.clone());
                    let expires_ms = stored.expires_at.as_deref().map(iso_ms).unwrap_or(0);
                    self.saved.entries.insert(key(kind, id), Entry { version: stored.version, epoch: stored.epoch, record: theirs.clone().or(before), seq: stored.seq, expires_ms });
                    if let Some(theirs) = theirs {
                        let merged = merge::merge(merge::rule(kind), &theirs, &record);
                        if merged == theirs {
                            return Ok(theirs);
                        }
                        record = merged;
                    }
                }
                Err(e) if code_of(&e) == Some("epoch_conflict") => {
                    self.refresh_key()?;
                }
                Err(e) => return Err(e),
            }
        }
        anyhow::bail!("the item kept changing on other devices")
    }

    /// Starts the comparison of codes with a pending device (this one approved): the commitment to a value of its own.
    pub fn compare_with(&mut self, pending: &DeviceId) -> anyhow::Result<()> {
        let reveal = *crate::keys::random32();
        let commit = crate::pairing::commitment(&self.id(), pending, &reveal);
        self.client.pairing_step(pending, "commit", &crate::ids::b64u(&commit))?;
        self.committed.insert(*pending, reveal);
        self.codes.remove(pending);
        Ok(())
    }

    /// Moves every comparison this device takes part in one step on (its own steps), and says where each stands.
    pub fn comparisons(&mut self) -> anyhow::Result<Vec<crate::pairing::View>> {
        let me = self.id();
        let value = |t: &Option<String>| -> Option<[u8; 32]> { crate::ids::from_b64u(t.as_deref()?).ok()?.try_into().ok() };
        let mut views = Vec::new();
        for p in self.client.pairings()? {
            if p.device == me {
                // The pending side: answer a commitment with a value of its own, once; the code once the reveal opens it.
                // (A value is sent for one commitment only: a new commitment gets a new value.)
                let mine = match self.sent.get(&p.approver).filter(|(commit, _)| *commit == p.commit) {
                    Some((_, n)) => *n,
                    None if p.nonce.is_none() => {
                        let n = *crate::keys::random32();
                        self.client.pairing_step(&p.approver, "nonce", &crate::ids::b64u(&n))?;
                        self.sent.insert(p.approver, (p.commit.clone(), n));
                        n
                    }
                    // A value this run did not send (an earlier run's): this comparison cannot be finished here.
                    None => {
                        views.push(crate::pairing::View { pending: me, approver: p.approver, code: None, broken: true });
                        continue;
                    }
                };
                let commit = value(&Some(p.commit.clone()));
                let (code, broken) = match (value(&p.reveal), commit) {
                    (Some(reveal), Some(commit)) if crate::pairing::commitment(&p.approver, &me, &reveal) == commit => (Some(crate::pairing::code(&p.approver, &me, &reveal, &mine)), false),
                    (Some(_), _) => (None, true),
                    (None, _) => (None, false),
                };
                match &code {
                    Some(c) => self.codes.insert(p.approver, c.clone()),
                    None => self.codes.remove(&p.approver),
                };
                views.push(crate::pairing::View { pending: me, approver: p.approver, code, broken });
            } else if p.approver == me {
                let Some(reveal) = self.committed.get(&p.device).copied() else {
                    // Another run's (or a replaced) comparison: started again from here when asked.
                    continue;
                };
                if crate::ids::b64u(&crate::pairing::commitment(&me, &p.device, &reveal)) != p.commit {
                    continue;
                }
                let code = match value(&p.nonce) {
                    Some(nonce) => {
                        if p.reveal.is_none() {
                            self.client.pairing_step(&p.device, "reveal", &crate::ids::b64u(&reveal))?;
                        }
                        Some(crate::pairing::code(&me, &p.device, &reveal, &nonce))
                    }
                    None => None,
                };
                if let Some(c) = &code {
                    self.codes.insert(p.device, c.clone());
                }
                views.push(crate::pairing::View { pending: p.device, approver: me, code, broken: false });
            }
        }
        Ok(views)
    }

    /// The person saw the same code on `approver` (pending side): a key is taken from it, and from no other device.
    pub fn confirm(&mut self, approver: &DeviceId) -> anyhow::Result<()> {
        anyhow::ensure!(self.codes.contains_key(approver), "no finished comparison with that device");
        self.saved.pinned.insert(*approver);
        Ok(())
    }

    /// Approves a pending device after a finished comparison here: added to the trusted roster, the ring sealed and signed to it,
    /// and the other devices told (a roster item).
    pub fn approve(&mut self, target: &DeviceId) -> anyhow::Result<()> {
        anyhow::ensure!(self.codes.contains_key(target), "compare the codes with that device first");
        let mut roster = self.saved.trusted.clone();
        roster.insert(self.id());
        roster.insert(*target);
        let mut attempt = |this: &mut Self| -> anyhow::Result<()> {
            let ring = this.ring_or_fail()?.clone().with_roster(&roster);
            let envelope = this.envelope(&ring, target)?;
            this.client.approve(target, ring.epoch(), &envelope).map(|_| ())
        };
        match attempt(self) {
            Err(e) if code_of(&e) == Some("epoch_conflict") => {
                self.refresh_key()?;
                attempt(self)?;
            }
            other => other?,
        }
        self.saved.trusted.insert(*target);
        self.codes.remove(target);
        self.committed.remove(target);
        // (At the replica's own clock: the times its writes carry come from the caller's.)
        let now = self.clock.last().0;
        self.write(ROSTER, &target.to_string(), json!({ "by": self.id() }), false, now)?;
        Ok(())
    }

    /// Removes a device (this one included). An approved one's removal rotates the key to every remaining approved device, all of
    /// which must be in this device's trusted roster (a device the server lists but none of the member's devices added gets no key).
    pub fn remove(&mut self, target: &DeviceId) -> anyhow::Result<()> {
        if self.ready() {
            // What was added meanwhile is known first.
            let _ = self.catch_up(self.clock.last().0);
        }
        let devices = self.client.devices()?;
        let Some(device) = devices.devices.iter().find(|d| &d.device_id == target) else { return Ok(()) };
        let remaining: BTreeSet<DeviceId> = devices.devices.iter().filter(|d| d.approved() && &d.device_id != target).map(|d| d.device_id).collect();
        if !device.approved() || remaining.is_empty() {
            self.client.remove(target, None)?;
        } else {
            let unknown: Vec<String> = remaining.iter().filter(|d| !self.saved.trusted.contains(d)).map(ToString::to_string).collect();
            anyhow::ensure!(unknown.is_empty(), "Orbiters lists as approved devices none of yours added: {}", unknown.join(", "));
            // Every epoch still needed by a live item is kept (review B07).
            let needed: BTreeSet<u32> = self.saved.entries.values().filter(|e| e.record.is_some()).map(|e| e.epoch).collect();
            let rotated = self.ring_or_fail()?.rotated_keeping(&needed).with_roster(&remaining);
            let envelopes = remaining.iter().map(|d| Ok((*d, self.envelope(&rotated, d)?))).collect::<anyhow::Result<Vec<_>>>()?;
            self.client.remove(target, Some((rotated.epoch(), envelopes)))?;
            self.saved.epoch_seen = rotated.epoch();
            self.ring = Some(rotated);
            self.saved.trusted = remaining;
        }
        if target == &self.id() {
            self.forget_keys();
            return Ok(());
        }
        self.saved.trusted.remove(target);
        if self.ready() && self.record(ROSTER, &target.to_string()).is_some_and(|r| !r.deleted) {
            let now = self.clock.last().0;
            self.write(ROSTER, &target.to_string(), Value::Null, true, now)?;
        }
        Ok(())
    }

    /// "Start over": a new key for this device alone; every other device must be compared and approved again; the mailbox is
    /// emptied.
    pub fn start_over(&mut self) -> anyhow::Result<()> {
        let epoch = self.client.devices()?.epoch + 1;
        let me = self.id();
        let roster = BTreeSet::from([me]);
        let ring = KeyRing::new(&self.scope, self.saved.member_id, epoch).with_roster(&roster);
        self.client.start_over(epoch, &self.envelope(&ring, &me)?)?;
        self.saved = Saved { member_id: self.saved.member_id, trusted: roster, epoch_seen: epoch, clock: self.clock.last(), ..Saved::default() };
        self.ring = Some(ring);
        self.standing = Some(Standing::Ready);
        Ok(())
    }

    /// This device's addressing info for stream L (opaque bytes), as its `link` item.
    pub fn publish_link(&mut self, payload: &[u8], now_ms: u64) -> anyhow::Result<()> {
        let id = self.id().to_string();
        self.write("link", &id, json!({ "payload": crate::ids::b64u(payload), "at": now_ms }), false, now_ms).map(|_| ())
    }

    /// Every other trusted device's addressing info: (device, bytes, when it was published, Unix ms).
    pub fn links(&self) -> Vec<(DeviceId, Vec<u8>, u64)> {
        self.records("link")
            .into_iter()
            .filter(|r| !r.deleted)
            .filter_map(|r| {
                let device: DeviceId = r.source.parse().ok()?;
                let payload = crate::ids::from_b64u(r.body["payload"].as_str()?).ok()?;
                (device != self.id() && self.saved.trusted.contains(&device)).then_some((device, payload, r.body["at"].as_u64().unwrap_or(0)))
            })
            .collect()
    }

    /// A small direct message through the server (`to`: one device, or every other approved one).
    pub fn send(&self, to: Option<&DeviceId>, kind: &str, body: Value) -> anyhow::Result<()> {
        let ring = self.ring_or_fail()?;
        let to_text = to.map_or_else(|| "*".to_string(), |d| d.to_string());
        let mut nonce = [0u8; 16];
        rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut nonce);
        let plain = serde_json::to_vec(&json!({ "v": 1, "id": crate::ids::b64u(&nonce), "kind": kind, "body": body }))?;
        let (epoch, sealed) = crypt::seal_message(ring, &self.id().to_string(), &to_text, &plain)?;
        self.client.send_message(to, epoch, &sealed).map(|_| ())
    }

    /// A message received: (kind, body), or `None` when it does not open (another key, tampered, addressed elsewhere), comes from
    /// a device this one does not trust, under an older key, in another format, or was received before (review S03).
    pub fn open_message(&mut self, message: &Message) -> Option<(String, Value)> {
        let ring = self.ring.as_ref()?;
        if message.epoch != ring.epoch() || !self.saved.trusted.contains(&message.from) {
            return None;
        }
        let from = message.from.to_string();
        let plain = [self.id().to_string(), "*".to_string()].iter().find_map(|to| crypt::open_message(ring, message.epoch, &from, to, &message.ciphertext).ok())?;
        let v: Value = serde_json::from_slice(&plain).ok()?;
        if v["v"] != 1 {
            return None;
        }
        let id = format!("{from}/{}", v["id"].as_str()?);
        if self.seen_messages.contains(&id) {
            return None;
        }
        self.seen_messages.push_back(id);
        while self.seen_messages.len() > SEEN_MESSAGES {
            self.seen_messages.pop_front();
        }
        Some((v["kind"].as_str()?.to_string(), v["body"].clone()))
    }

    /// The newest clock this device has seen (tests).
    pub fn now(&mut self, now_ms: u64) -> Hlc {
        self.clock.tick(now_ms)
    }

    /// The session's token, for the event stream.
    pub fn session(&self) -> Option<String> {
        self.client.session()
    }

    /// The devices this one trusts and Orbiters lists as approved: whom a link may admit (review B03: never the server's word alone).
    pub fn approved(&self) -> anyhow::Result<Vec<DeviceId>> {
        Ok(self.client.devices()?.devices.into_iter().filter(|d| d.approved() && self.saved.trusted.contains(&d.device_id)).map(|d| d.device_id).collect())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn iso_times_read_as_the_server_writes_them() {
        assert_eq!(super::iso_ms("1970-01-01T00:00:00.000Z"), 0);
        assert_eq!(super::iso_ms("2026-11-30T12:34:56.789Z"), 1_796_042_096_789);
        assert_eq!(super::iso_ms("2000-03-01T00:00:01Z"), 951_868_801_000);
        assert_eq!(super::iso_ms("nonsense"), 0);
    }
}
