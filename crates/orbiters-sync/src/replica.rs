//! A device's side of the member's devices: its registration and session, the key ring, and its copy of the mailbox, caught up
//! from a cursor and written with compare-and-set (a conflict is merged by the kind's rule and written again). The desktop keeps
//! [`Saved`] in its own sealed file between runs; a phone will in its own store.

use crate::api::{code_of, Client, Devices, Item, Message, Transport};
use crate::crypt;
use crate::hlc::{Clock, Hlc};
use crate::ids::DeviceId;
use crate::keys::KeyRing;
use crate::merge::{self, Record};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// How long a device may stay away before it reads the whole mailbox again (tombstones expire after 30 days).
pub const FULL_AFTER_MS: u64 = 25 * 24 * 3600 * 1000;
/// Items re-encrypted under the current epoch per catch-up (lazily, after a rotation).
const REWRITE_MOST: usize = 20;
const CONFLICT_TRIES: usize = 6;

/// One item as this device last knew it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub version: u32,
    pub epoch: u32,
    /// `None`: deleted at the server, or not readable with the keys this device has.
    pub record: Option<Record>,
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
    ring: Option<KeyRing>,
    saved: Saved,
    clock: Clock,
}

fn key(kind: &str, id: &str) -> String {
    format!("{kind}/{id}")
}

impl<T: Transport> Replica<T> {
    pub fn new(client: Client<T>, ring: Option<KeyRing>, saved: Saved) -> Self {
        let clock = Clock::new(&client.id().to_string());
        Self { client, ring, saved, clock }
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

    fn forget_everything(&mut self) {
        self.ring = None;
        self.saved = Saved { member_id: self.saved.member_id, ..Saved::default() };
    }

    /// Registers (or signs in) as a device of the member the credential is, and gets the key when approved: a first device
    /// makes it.
    pub fn connect(&mut self) -> anyhow::Result<Standing> {
        let registered = self.client.register()?;
        if self.saved.member_id != registered.member_id {
            // Another account signed in here: nothing of the previous one is kept.
            self.forget_everything();
            self.saved.member_id = registered.member_id;
        }
        if !registered.device.approved() {
            return Ok(Standing::Pending);
        }
        self.refresh_key()
    }

    /// The key as the server holds it sealed for this device; a first device (no key yet, no other approved device) makes it.
    pub fn refresh_key(&mut self) -> anyhow::Result<Standing> {
        match self.client.key_sealed() {
            Ok((epoch, sealed)) => {
                if self.ring.as_ref().map(KeyRing::epoch) != Some(epoch) {
                    let ring = KeyRing::open(self.client.key(), self.saved.member_id, &sealed)?;
                    // A new ring with nothing of what this device read before ("Start over" elsewhere) starts from the beginning.
                    if self.ring.as_ref().is_some_and(|old| old.id_key() != ring.id_key()) {
                        self.saved = Saved { member_id: self.saved.member_id, ..Saved::default() };
                    }
                    self.ring = Some(ring);
                }
                Ok(Standing::Ready)
            }
            Err(e) if code_of(&e) == Some("not_approved") => {
                // Made pending again ("Start over" on another device): what it read under the old key is of no use.
                self.forget_everything();
                Ok(Standing::Pending)
            }
            Err(e) if code_of(&e) == Some("not_found") => {
                let devices = self.client.devices()?;
                let others = devices.devices.iter().any(|d| d.approved() && d.device_id != self.id());
                anyhow::ensure!(!others, "approved devices exist but none sealed the key to this one");
                let ring = KeyRing::new(self.saved.member_id, devices.epoch + 1);
                self.client.put_first_key(ring.epoch(), &ring.seal_to(&self.id())?)?;
                self.saved = Saved { member_id: self.saved.member_id, ..Saved::default() };
                self.ring = Some(ring);
                Ok(Standing::Ready)
            }
            Err(e) => Err(e),
        }
    }

    pub fn devices(&self) -> anyhow::Result<Devices> {
        self.client.devices()
    }

    fn ring_or_fail(&self) -> anyhow::Result<&KeyRing> {
        self.ring.as_ref().ok_or_else(|| anyhow::anyhow!("this device has no key yet"))
    }

    fn open(&mut self, item: &Item) -> Option<Record> {
        let sealed = item.ciphertext.as_deref().filter(|_| !item.deleted)?;
        let ring = self.ring.as_ref()?;
        let plain = crypt::open_item(ring, &item.kind, &item.id, item.version, item.epoch, sealed).ok()?;
        let record: Record = serde_json::from_slice(&plain).ok()?;
        self.clock.observe(&record.hlc);
        Some(record)
    }

    /// Reads what changed since the cursor (everything, after a long absence) and re-encrypts a few items of older epochs.
    pub fn catch_up(&mut self, now_ms: u64) -> anyhow::Result<Vec<Change>> {
        self.ring_or_fail()?;
        let full = now_ms.saturating_sub(self.saved.synced_at_ms) > FULL_AFTER_MS;
        let mut cursor = if full { 0 } else { self.saved.cursor };
        let mut seen = std::collections::BTreeSet::new();
        let mut changes = Vec::new();
        loop {
            let page = self.client.mailbox(cursor, None)?;
            for item in &page.items {
                let k = key(&item.kind, &item.id);
                seen.insert(k.clone());
                if self.saved.entries.get(&k).is_some_and(|e| e.version >= item.version) {
                    continue;
                }
                let record = self.open(item);
                let before = self.saved.entries.get(&k).and_then(|e| e.record.clone());
                self.saved.entries.insert(k, Entry { version: item.version, epoch: item.epoch, record: record.clone() });
                if before != record {
                    changes.push(Change { kind: item.kind.clone(), id: item.id.clone(), record });
                }
            }
            cursor = page.cursor.max(cursor);
            if !page.more {
                break;
            }
        }
        if full {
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
        self.saved.cursor = cursor;
        self.rewrite_older(now_ms);
        Ok(changes)
    }

    /// Items still under an older epoch are written again under the current one (their content unchanged).
    fn rewrite_older(&mut self, _now_ms: u64) {
        let Some(epoch) = self.ring.as_ref().map(KeyRing::epoch) else { return };
        let older: Vec<(String, Record)> = self.saved.entries.iter().filter(|(_, e)| e.epoch < epoch && e.record.is_some()).take(REWRITE_MOST).map(|(k, e)| (k.clone(), e.record.clone().unwrap())).collect();
        for (k, record) in older {
            let (kind, id) = k.split_once('/').unwrap_or((&k, ""));
            let (kind, id) = (kind.to_string(), id.to_string());
            let _ = self.put(&kind, &id, record, None);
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
                    self.saved.entries.insert(key(kind, id), Entry { version: item.version, epoch, record: Some(record.clone()) });
                    return Ok(record);
                }
                Err(e) if code_of(&e) == Some("version_conflict") => {
                    let stored = e.downcast_ref::<crate::api::ApiError>().and_then(|a| a.item.clone());
                    let Some(stored) = stored else {
                        // Expired meanwhile: written again from version 1.
                        self.saved.entries.remove(&key(kind, id));
                        continue;
                    };
                    let theirs = self.open(&stored);
                    self.saved.entries.insert(key(kind, id), Entry { version: stored.version, epoch: stored.epoch, record: theirs.clone() });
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

    /// Approves a pending device: the ring sealed to it.
    pub fn approve(&mut self, target: &DeviceId) -> anyhow::Result<()> {
        let sealed = self.ring_or_fail()?.seal_to(target)?;
        let epoch = self.ring_or_fail()?.epoch();
        match self.client.approve(target, epoch, &sealed) {
            Err(e) if code_of(&e) == Some("epoch_conflict") => {
                self.refresh_key()?;
                let ring = self.ring_or_fail()?;
                self.client.approve(target, ring.epoch(), &ring.seal_to(target)?).map(|_| ())
            }
            other => other.map(|_| ()),
        }
    }

    /// Removes a device (this one included). An approved one's removal rotates the key to every remaining approved device.
    pub fn remove(&mut self, target: &DeviceId) -> anyhow::Result<()> {
        let devices = self.client.devices()?;
        let Some(device) = devices.devices.iter().find(|d| &d.device_id == target) else { return Ok(()) };
        let remaining: Vec<DeviceId> = devices.devices.iter().filter(|d| d.approved() && &d.device_id != target).map(|d| d.device_id).collect();
        if !device.approved() || remaining.is_empty() {
            self.client.remove(target, None)?;
        } else {
            let rotated = self.ring_or_fail()?.rotated();
            let envelopes = remaining.iter().map(|d| Ok((*d, rotated.seal_to(d)?))).collect::<anyhow::Result<Vec<_>>>()?;
            self.client.remove(target, Some((rotated.epoch(), envelopes)))?;
            self.ring = Some(rotated);
        }
        if target == &self.id() {
            self.forget_everything();
        }
        Ok(())
    }

    /// "Start over": a new key for this device alone; every other device must be approved again; the mailbox is emptied.
    pub fn start_over(&mut self) -> anyhow::Result<()> {
        let epoch = self.client.devices()?.epoch + 1;
        let ring = KeyRing::new(self.saved.member_id, epoch);
        self.client.start_over(epoch, &ring.seal_to(&self.id())?)?;
        self.saved = Saved { member_id: self.saved.member_id, ..Saved::default() };
        self.ring = Some(ring);
        Ok(())
    }

    /// This device's addressing info for stream L (opaque bytes), as its `link` item.
    pub fn publish_link(&mut self, payload: &[u8], now_ms: u64) -> anyhow::Result<()> {
        let id = self.id().to_string();
        self.write("link", &id, json!({ "payload": crate::ids::b64u(payload), "at": now_ms }), false, now_ms).map(|_| ())
    }

    /// Every other device's addressing info: (device, bytes, when it was published, Unix ms).
    pub fn links(&self) -> Vec<(DeviceId, Vec<u8>, u64)> {
        self.records("link")
            .into_iter()
            .filter(|r| !r.deleted)
            .filter_map(|r| {
                let device: DeviceId = r.source.parse().ok()?;
                let payload = crate::ids::from_b64u(r.body["payload"].as_str()?).ok()?;
                (device != self.id()).then_some((device, payload, r.body["at"].as_u64().unwrap_or(0)))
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

    /// A message received: (kind, body), or `None` when it does not open (another key, tampered, addressed elsewhere).
    pub fn open_message(&self, message: &Message) -> Option<(String, Value)> {
        let ring = self.ring.as_ref()?;
        let from = message.from.to_string();
        let plain = [self.id().to_string(), "*".to_string()].iter().find_map(|to| crypt::open_message(ring, message.epoch, &from, to, &message.ciphertext).ok())?;
        let v: Value = serde_json::from_slice(&plain).ok()?;
        Some((v["kind"].as_str()?.to_string(), v["body"].clone()))
    }

    /// The newest clock this device has seen (tests).
    pub fn now(&mut self, now_ms: u64) -> Hlc {
        self.clock.tick(now_ms)
    }

    /// Takes in the state an earlier run kept, under its key (the desktop's sealed files).
    pub fn restore(&mut self, ring: Option<KeyRing>, saved: Saved) {
        self.ring = ring;
        self.saved = saved;
    }

    /// The session's token, for the event stream.
    pub fn session(&self) -> Option<String> {
        self.client.session()
    }

    /// Whether the given device id is this one's.
    pub fn is_me(&self, id: &str) -> bool {
        id == self.id().to_string()
    }

    /// The approved devices (for `orbiters-link`'s admission).
    pub fn approved(&self) -> anyhow::Result<Vec<DeviceId>> {
        Ok(self.client.devices()?.devices.into_iter().filter(|d| d.approved()).map(|d| d.device_id).collect())
    }
}
