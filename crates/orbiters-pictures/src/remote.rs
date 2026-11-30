//! What this device knows of the other devices' indexes: one file per device (`<dir>/<device in hex>.bin`), holding that
//! device's entries and the cursor they were read up to, written together (a crash leaves the entries and the cursor of
//! one moment; the next read continues from there). A read that starts over (another generation, a reset) is staged
//! aside and replaces what shows only once it reached the index's head, so a device's tiles never vanish meanwhile.
//! Bounded: [`MAX_ENTRIES`] a device, [`MAX_TOTAL`] in all; beyond, the rest is not kept and the view says so.

use crate::index::MAX_ENTRIES;
use crate::wire::{IndexAsk, IndexPage, MAX_PAGE, VERSION};
use crate::{fsx, hex, Entry, Id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Entries kept of all the other devices together.
pub const MAX_TOTAL: usize = 500_000;
/// A device's file is written at least this often while a long read runs (and at its end); a crash costs at most the
/// pages since.
const SAVE_EVERY: Duration = Duration::from_secs(5);

pub type DeviceKey = [u8; 32];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Read {
    generation: u64,
    next: u64,
    entries: HashMap<Id, Entry>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PeerIndex {
    v: u8,
    current: Read,
    /// A whole read under way (from a reset or a new generation), shown only once complete.
    staging: Option<Read>,
    head: u64,
    /// The last read reached the head (nothing more to ask until a pointer or a page says so).
    complete: bool,
    /// Entries left out by the caps.
    truncated: bool,
}

/// Why a page was not taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not the continuation of what was asked (a late page): nothing changed, ask again.
    Stale,
    /// Not a page of this protocol.
    Malformed,
}

pub struct RemoteStore {
    dir: PathBuf,
    peers: BTreeMap<DeviceKey, PeerIndex>,
    dirty: HashSet<DeviceKey>,
    saved_at: Option<Instant>,
    /// Another number each time what shows changed.
    pub revision: u64,
}

impl RemoteStore {
    /// The store in `dir` (made if missing), with the devices `roster` holds: files of devices not in it are removed.
    pub fn open(dir: &Path, roster: &[DeviceKey]) -> RemoteStore {
        let mut peers = BTreeMap::new();
        for key in roster {
            let file = dir.join(format!("{}.bin", hex(key)));
            let p: PeerIndex = std::fs::read(&file).ok().and_then(|b| postcard::from_bytes(&b).ok()).filter(|p: &PeerIndex| p.v == VERSION).unwrap_or_default();
            peers.insert(*key, p);
        }
        let mut store = RemoteStore { dir: dir.to_path_buf(), peers, dirty: HashSet::new(), saved_at: None, revision: 1 };
        store.forget_others(roster);
        store
    }

    /// The roster changed: a device that left is forgotten here (its file removed, its tiles gone); a new one starts empty.
    pub fn forget_others(&mut self, roster: &[DeviceKey]) {
        let keep: HashSet<&DeviceKey> = roster.iter().collect();
        let gone: Vec<DeviceKey> = self.peers.keys().filter(|k| !keep.contains(k)).copied().collect();
        for k in &gone {
            self.peers.remove(k);
            self.dirty.remove(k);
        }
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for item in rd.flatten() {
                let name = item.file_name().to_string_lossy().into_owned();
                let known = name.strip_suffix(".bin").and_then(crate::from_hex).is_some_and(|k| keep.contains(&k));
                if !known && (name.ends_with(".bin") || name.contains(".tmp")) {
                    let _ = std::fs::remove_file(item.path());
                }
            }
        }
        for k in roster {
            self.peers.entry(*k).or_default();
        }
        if !gone.is_empty() {
            self.revision += 1;
        }
    }

    /// What to ask `peer` next.
    pub fn ask_for(&self, peer: &DeviceKey) -> IndexAsk {
        let p = self.peers.get(peer);
        let (generation, after) = match p {
            Some(PeerIndex { staging: Some(s), .. }) => (s.generation, s.next),
            Some(p) => (p.current.generation, p.current.next),
            None => (0, 0),
        };
        IndexAsk { v: VERSION, generation, after, max_bytes: MAX_PAGE }
    }

    /// The pointer of `peer` in the mailbox says its index is at (`generation`, `head`): whether there is something to
    /// read.
    pub fn behind(&self, peer: &DeviceKey, generation: u64, head: u64) -> bool {
        let Some(p) = self.peers.get(peer) else { return false };
        p.staging.is_some() || p.current.generation != generation || p.current.next < head || !p.complete
    }

    fn total(&self) -> usize {
        self.peers.values().map(|p| p.current.entries.len() + p.staging.as_ref().map_or(0, |s| s.entries.len())).sum()
    }

    /// Takes one page `peer` answered to [`RemoteStore::ask_for`]. Whether more is to be asked.
    pub fn apply(&mut self, peer: &DeviceKey, page: IndexPage) -> Result<bool, Refused> {
        if page.v != VERSION || page.next < page.from || page.entries.len() + page.removed.len() > MAX_ENTRIES {
            return Err(Refused::Malformed);
        }
        let asked = self.ask_for(peer);
        let total = self.total();
        let Some(p) = self.peers.get_mut(peer) else { return Err(Refused::Stale) };
        let starts_over = page.reset || page.generation != asked.generation;
        if starts_over {
            if page.from != 0 {
                return Err(Refused::Malformed);
            }
            p.staging = Some(Read { generation: page.generation, next: 0, entries: HashMap::new() });
        } else if page.from != asked.after {
            return Err(Refused::Stale);
        }
        let mut room = MAX_TOTAL.saturating_sub(total);
        let read = match p.staging.as_mut() {
            Some(s) => s,
            None => &mut p.current,
        };
        for id in &page.removed {
            read.entries.remove(id);
        }
        for e in page.entries {
            let e = e.bounded();
            let new = !read.entries.contains_key(&e.id);
            if new && (read.entries.len() >= MAX_ENTRIES || room == 0) {
                p.truncated = true;
                continue;
            }
            room = room.saturating_sub(new as usize);
            read.entries.insert(e.id, e);
        }
        read.next = page.next;
        p.head = page.head;
        p.complete = !page.more;
        if !page.more {
            if let Some(s) = p.staging.take() {
                p.current = s;
            }
        }
        // What shows changes only with the current read (a staged one shows once whole).
        if p.staging.is_none() {
            self.revision += 1;
        }
        self.dirty.insert(*peer);
        if !page.more || self.saved_at.is_none_or(|t| t.elapsed() >= SAVE_EVERY) {
            self.save();
        }
        Ok(page.more)
    }

    /// Writes the files of the devices changed since the last write (entries and cursor together).
    pub fn save(&mut self) {
        let _ = std::fs::create_dir_all(&self.dir);
        for key in std::mem::take(&mut self.dirty) {
            let Some(p) = self.peers.get_mut(&key) else { continue };
            p.v = VERSION;
            if let Ok(bytes) = postcard::to_stdvec(&*p) {
                if fsx::write_atomic(&self.dir.join(format!("{}.bin", hex(&key))), &bytes).is_err() {
                    self.dirty.insert(key);
                }
            }
        }
        self.saved_at = Some(Instant::now());
    }

    /// Every other device's pictures, one tile per picture (a picture on two devices names both), without those `here`.
    pub fn tiles(&self, here: &dyn Fn(&Id) -> bool) -> Vec<Tile> {
        let mut by_id: HashMap<Id, Tile> = HashMap::new();
        for (key, p) in &self.peers {
            for (id, e) in &p.current.entries {
                if here(id) {
                    continue;
                }
                by_id.entry(*id).or_insert_with(|| Tile { entry: e.clone(), holders: Vec::new() }).holders.push(*key);
            }
        }
        let mut tiles: Vec<Tile> = by_id.into_values().collect();
        tiles.sort_by(|a, b| (b.entry.taken, b.entry.id).cmp(&(a.entry.taken, a.entry.id)));
        tiles
    }

    /// One device's entries as shown now.
    pub fn entries_of(&self, peer: &DeviceKey) -> usize {
        self.peers.get(peer).map_or(0, |p| p.current.entries.len())
    }

    /// Whether a read of `peer` is under way or more is known to wait.
    pub fn pending(&self, peer: &DeviceKey) -> bool {
        self.peers.get(peer).is_some_and(|p| p.staging.is_some() || !p.complete)
    }

    pub fn truncated(&self) -> bool {
        self.peers.values().any(|p| p.truncated)
    }

    pub fn entry(&self, id: &Id) -> Option<(Entry, Vec<DeviceKey>)> {
        let mut found: Option<(Entry, Vec<DeviceKey>)> = None;
        for (key, p) in &self.peers {
            if let Some(e) = p.current.entries.get(id) {
                found.get_or_insert_with(|| (e.clone(), Vec::new())).1.push(*key);
            }
        }
        found
    }
}

/// One picture of the other devices, and which of them hold it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    pub entry: Entry,
    pub holders: Vec<DeviceKey>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{entry, LocalIndex};

    fn pull(store: &mut RemoteStore, peer: &DeviceKey, index: &LocalIndex, max_pages: usize) -> usize {
        let mut pages = 0;
        while pages < max_pages {
            let ask = IndexAsk { max_bytes: 16 * 1024, ..store.ask_for(peer) };
            pages += 1;
            if !store.apply(peer, index.page(&ask)).unwrap() {
                break;
            }
        }
        pages
    }

    #[test]
    fn a_read_resumes_after_a_crash_and_converges() {
        let dir = tempfile::tempdir().unwrap();
        let peer = [7u8; 32];
        let mut index = LocalIndex::new();
        index.update((0..2000).map(|n| (entry(n), PathBuf::from(format!("{n}")))).collect());
        let mut store = RemoteStore::open(dir.path(), &[peer]);
        pull(&mut store, &peer, &index, 3);
        store.save(); // what a crash after the last write leaves
        drop(store);
        let mut store = RemoteStore::open(dir.path(), &[peer]);
        // A staged first read is resumed where it was, not started over.
        assert!(store.ask_for(&peer).after > 0);
        pull(&mut store, &peer, &index, 10_000);
        assert_eq!(store.entries_of(&peer), 2000);
        assert!(!store.pending(&peer));
        // Changes on the other side: one picture deleted there, one new.
        index.update((1..2001).map(|n| (entry(n), PathBuf::from(format!("{n}")))).collect());
        assert!(store.behind(&peer, index.generation(), index.head()));
        pull(&mut store, &peer, &index, 10);
        assert!(store.entry(&entry(0).id).is_none() && store.entry(&entry(2000).id).is_some());
        assert_eq!(store.entries_of(&peer), 2000);
    }

    #[test]
    fn a_new_generation_replaces_the_tiles_only_once_read_whole() {
        let dir = tempfile::tempdir().unwrap();
        let peer = [7u8; 32];
        let mut index = LocalIndex::new();
        index.update((0..500).map(|n| (entry(n), PathBuf::from(format!("{n}")))).collect());
        let mut store = RemoteStore::open(dir.path(), &[peer]);
        pull(&mut store, &peer, &index, 1000);
        // The other device lost its index file: a new generation with fewer pictures.
        let mut fresh = LocalIndex::new();
        fresh.update((0..300).map(|n| (entry(n), PathBuf::from(format!("{n}")))).collect());
        let ask = IndexAsk { max_bytes: 8 * 1024, ..store.ask_for(&peer) };
        assert!(store.apply(&peer, fresh.page(&ask)).unwrap());
        assert_eq!(store.entries_of(&peer), 500, "the old tiles stay while the new read is under way");
        pull(&mut store, &peer, &fresh, 1000);
        assert_eq!(store.entries_of(&peer), 300);
    }

    #[test]
    fn a_late_page_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let peer = [7u8; 32];
        let mut index = LocalIndex::new();
        index.update((0..50).map(|n| (entry(n), PathBuf::from(format!("{n}")))).collect());
        let mut store = RemoteStore::open(dir.path(), &[peer]);
        let first = index.page(&store.ask_for(&peer));
        store.apply(&peer, first.clone()).unwrap();
        let rev = store.revision;
        // The same page again (a retry whose first answer did arrive): stale unless it is a reset.
        assert_eq!(store.apply(&peer, IndexPage { reset: false, ..first }), Err(Refused::Stale));
        assert_eq!(store.revision, rev);
    }

    #[test]
    fn a_device_that_left_is_forgotten_with_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = ([1u8; 32], [2u8; 32]);
        let mut index = LocalIndex::new();
        index.update(vec![(entry(1), PathBuf::from("1"))]);
        let mut store = RemoteStore::open(dir.path(), &[a, b]);
        pull(&mut store, &a, &index, 5);
        pull(&mut store, &b, &index, 5);
        assert_eq!(store.tiles(&|_| false)[0].holders.len(), 2, "one tile, two holders");
        store.forget_others(&[b]);
        assert!(!dir.path().join(format!("{}.bin", hex(&a))).exists());
        assert_eq!(store.tiles(&|_| false)[0].holders, vec![b]);
        assert!(store.tiles(&|id| *id == entry(1).id).is_empty(), "here already: no tile");
    }
}
