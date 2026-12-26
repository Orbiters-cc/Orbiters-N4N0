//! In-memory [`Peers`], [`Signalling`], [`BlobSource`] and [`NetworkCost`]: what the tests run two devices with, and
//! what the desktop's link runs on until the device list (stream F, `orbiters-sync`) is wired in. Nothing here touches
//! a disk or the network.

use crate::{locked, now_ms, BlobSource, DeviceId, NetworkCost, Peers, Signalling};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// A device list held in memory.
#[derive(Default)]
pub struct MemoryPeers {
    approved: Mutex<Vec<DeviceId>>,
    lan_key: Mutex<Option<[u8; 32]>>,
}

impl MemoryPeers {
    pub fn new(approved: impl IntoIterator<Item = DeviceId>) -> Arc<MemoryPeers> {
        Arc::new(MemoryPeers { approved: Mutex::new(approved.into_iter().collect()), lan_key: Mutex::new(None) })
    }

    pub fn approve(&self, id: DeviceId) {
        let mut a = locked(&self.approved);
        if !a.contains(&id) {
            a.push(id);
        }
    }

    pub fn remove(&self, id: &DeviceId) {
        locked(&self.approved).retain(|a| a != id);
    }

    pub fn set_lan_key(&self, key: Option<[u8; 32]>) {
        *locked(&self.lan_key) = key;
    }
}

impl Peers for MemoryPeers {
    fn approved(&self) -> Vec<DeviceId> {
        locked(&self.approved).clone()
    }

    fn lan_key(&self) -> Option<[u8; 32]> {
        *locked(&self.lan_key)
    }
}

/// The mailbox's `link` items, shared by every device of a test: [`MemoryBoard::device`] gives each its own view.
#[derive(Default)]
pub struct MemoryBoard {
    items: Mutex<HashMap<DeviceId, (Vec<u8>, u64)>>,
    pub publishes: AtomicU64,
    pub reads: AtomicU64,
    /// While set, every call fails (the server unreachable).
    pub down: AtomicBool,
    /// "Dial me" requests left in the mailbox: (from, to, protocol), oldest first.
    pub dials: Mutex<Vec<(DeviceId, DeviceId, &'static [u8])>>,
}

impl MemoryBoard {
    pub fn new() -> Arc<MemoryBoard> {
        Arc::default()
    }

    pub fn device(self: &Arc<Self>, id: DeviceId) -> Arc<MemorySignalling> {
        Arc::new(MemorySignalling { board: self.clone(), me: id })
    }

    pub fn payload(&self, id: &DeviceId) -> Option<Vec<u8>> {
        locked(&self.items).get(id).map(|(p, _)| p.clone())
    }
}

pub struct MemorySignalling {
    board: Arc<MemoryBoard>,
    me: DeviceId,
}

impl Signalling for MemorySignalling {
    fn publish(&self, payload: &[u8]) -> Result<(), String> {
        if self.board.down.load(Ordering::Relaxed) {
            return Err("unreachable".into());
        }
        self.board.publishes.fetch_add(1, Ordering::Relaxed);
        locked(&self.board.items).insert(self.me, (payload.to_vec(), now_ms()));
        Ok(())
    }

    fn read_all(&self) -> Result<Vec<(DeviceId, Vec<u8>, u64)>, String> {
        if self.board.down.load(Ordering::Relaxed) {
            return Err("unreachable".into());
        }
        self.board.reads.fetch_add(1, Ordering::Relaxed);
        Ok(locked(&self.board.items).iter().map(|(id, (p, at))| (*id, p.clone(), *at)).collect())
    }

    fn ask_to_dial(&self, to: DeviceId, alpn: &'static [u8]) -> Result<(), String> {
        if self.board.down.load(Ordering::Relaxed) {
            return Err("unreachable".into());
        }
        locked(&self.board.dials).push((self.me, to, alpn));
        Ok(())
    }
}

/// Files served by hash.
#[derive(Default)]
pub struct MemorySource {
    files: Mutex<HashMap<[u8; 32], PathBuf>>,
    /// Somebody plays on this device.
    pub playing: AtomicBool,
}

impl MemorySource {
    pub fn new() -> Arc<MemorySource> {
        Arc::default()
    }

    /// Serves `path` under the BLAKE3 hash of its bytes now, which it gives.
    pub fn add(&self, path: PathBuf) -> std::io::Result<[u8; 32]> {
        let hash = crate::blobs::hash_file(&path)?;
        locked(&self.files).insert(hash, path);
        Ok(hash)
    }

    /// Serves `path` under `hash`, whatever its bytes (a test of what the receiver does with a wrong file).
    pub fn add_as(&self, hash: [u8; 32], path: PathBuf) {
        locked(&self.files).insert(hash, path);
    }
}

impl BlobSource for MemorySource {
    fn path_of(&self, hash: &[u8; 32]) -> Option<PathBuf> {
        locked(&self.files).get(hash).cloned()
    }

    fn gently(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }
}

/// A network whose cost is what the test sets.
#[derive(Default)]
pub struct FixedCost(pub AtomicBool);

impl NetworkCost for FixedCost {
    fn metered(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Serves nothing.
pub struct NoBlobs;

impl BlobSource for NoBlobs {
    fn path_of(&self, _: &[u8; 32]) -> Option<PathBuf> {
        None
    }
}
