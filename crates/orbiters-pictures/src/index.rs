//! One device's index of its own pictures and 3D captures.
//!
//! Each change (a picture added or changed, one gone) takes the next number of this device's own counter; a page is the
//! changes above the asker's cursor, in order ([`LocalIndex::page`]). The index lives in a generation (a random number
//! made with it): a device that lost its index file starts another generation, and every other device reads it whole
//! again. Tombstones (pictures gone) are kept up to [`MAX_TOMBS`]; a cursor older than the oldest one kept starts over
//! (`reset`), so a device can never miss a removal. Nothing here compares clocks: `taken` is shown, not used.

use crate::wire::{IndexAsk, IndexPage, MAX_PAGE, VERSION};
use crate::{fsx, Id};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Tombstones kept; beyond it the oldest go and cursors before them start over.
pub const MAX_TOMBS: usize = 20_000;
/// Entries one device's index may hold (and that another device keeps of it).
pub const MAX_ENTRIES: usize = 200_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// A picture (VRChat's, or any in the folders the app shows): one file.
    Picture,
    /// A 3D capture or recording of N4N0: a folder, moved as one unit ([`crate::capture`]).
    Capture,
}

/// What the gallery needs of a picture without its bytes: counters, filters, search and "who was there" work on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: Id,
    pub kind: Kind,
    /// Its file's (or folder's) name, for the copy made here.
    pub name: String,
    /// When it was taken, Unix seconds, as its device recorded it (shown and sorted; never a decision).
    pub taken: u64,
    pub world_id: String,
    pub world_name: String,
    pub instance: Option<String>,
    /// Who was in the instance, as already recorded on its device.
    pub people: Vec<String>,
    /// Bytes on its device (a capture: all its files).
    pub bytes: u64,
    /// Width and height in pixels when known.
    pub dims: Option<[u32; 2]>,
    /// Its thumbnail's hash, when its device made one already (else asked with [`crate::wire::PrepareAsk`]).
    pub thumb: Option<Id>,
}

fn cut(s: &mut String, max: usize) {
    if s.len() > max {
        let mut end = max;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
}

impl Entry {
    /// The entry within its bounds (long names cut, at most 80 people of 64 bytes): one entry is never more than ~7 KB.
    pub fn bounded(mut self) -> Entry {
        cut(&mut self.name, 200);
        cut(&mut self.world_id, 100);
        cut(&mut self.world_name, 200);
        if let Some(i) = &mut self.instance {
            cut(i, 300);
        }
        self.people.truncate(80);
        for p in &mut self.people {
            cut(p, 64);
        }
        self
    }

    fn size(&self) -> usize {
        postcard::to_stdvec(self).map_or(8 * 1024, |b| b.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Item {
    entry: Entry,
    seq: u64,
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    v: u8,
    generation: u64,
    seq: u64,
    floor: u64,
    items: Vec<Item>,
    tombs: Vec<(Id, u64)>,
}

/// This device's index. The paths never leave the device: a page carries entries, and the blob source serves by hash.
#[derive(Debug)]
pub struct LocalIndex {
    generation: u64,
    seq: u64,
    /// Changes at or below this number may have lost their tombstones: a cursor below it starts over.
    floor: u64,
    items: HashMap<Id, Item>,
    tombs: HashMap<Id, u64>,
    order: BTreeMap<u64, Id>,
}

/// A generation number nobody else picked: from the system's randomness through BLAKE3 (no extra dependency).
pub fn new_generation() -> u64 {
    let mut h = blake3::Hasher::new();
    h.update(&std::process::id().to_le_bytes());
    h.update(&format!("{:?}", std::time::SystemTime::now()).into_bytes());
    h.update(&format!("{:?}", std::time::Instant::now()).into_bytes());
    let local = 0u8;
    h.update(&format!("{:p}", &local).into_bytes());
    let n = u64::from_le_bytes(h.finalize().as_bytes()[..8].try_into().unwrap_or([1; 8]));
    n.max(1)
}

impl LocalIndex {
    pub fn new() -> LocalIndex {
        LocalIndex { generation: new_generation(), seq: 0, floor: 0, items: HashMap::new(), tombs: HashMap::new(), order: BTreeMap::new() }
    }

    /// The index kept in `file`; a missing or unreadable one starts a new generation (the others read it whole again).
    pub fn load(file: &Path) -> LocalIndex {
        let Some(saved) = std::fs::read(file).ok().and_then(|b| postcard::from_bytes::<Saved>(&b).ok()).filter(|s| s.v == VERSION) else {
            return LocalIndex::new();
        };
        let mut index = LocalIndex { generation: saved.generation, seq: saved.seq, floor: saved.floor, items: HashMap::new(), tombs: HashMap::new(), order: BTreeMap::new() };
        for item in saved.items {
            index.order.insert(item.seq, item.entry.id);
            index.items.insert(item.entry.id, item);
        }
        for (id, seq) in saved.tombs {
            index.order.insert(seq, id);
            index.tombs.insert(id, seq);
        }
        index
    }

    /// Kept whole and atomically (a crash leaves the old file or the new one).
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        let saved = Saved {
            v: VERSION,
            generation: self.generation,
            seq: self.seq,
            floor: self.floor,
            items: self.items.values().cloned().collect(),
            tombs: self.tombs.iter().map(|(id, s)| (*id, *s)).collect(),
        };
        fsx::write_atomic(file, &postcard::to_stdvec(&saved).map_err(std::io::Error::other)?)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn head(&self) -> u64 {
        self.seq
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn contains(&self, id: &Id) -> bool {
        self.items.contains_key(id)
    }

    pub fn get(&self, id: &Id) -> Option<&Entry> {
        self.items.get(id).map(|i| &i.entry)
    }

    /// Where a picture of the index is on this device.
    pub fn path_of(&self, id: &Id) -> Option<&Path> {
        self.items.get(id).map(|i| i.path.as_path())
    }

    pub fn ids(&self) -> impl Iterator<Item = &Id> {
        self.items.keys()
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// Makes the index what the scan `found` (each with where it is): new and changed entries take new numbers, the ones
    /// not found any more become tombstones. Two files with the same bytes are one entry (the first path kept). Whether
    /// anything changed.
    pub fn update(&mut self, found: Vec<(Entry, PathBuf)>) -> bool {
        let mut seen: HashMap<Id, (Entry, PathBuf)> = HashMap::with_capacity(found.len());
        for (entry, path) in found {
            if seen.len() >= MAX_ENTRIES {
                break;
            }
            let entry = entry.bounded();
            seen.entry(entry.id).or_insert((entry, path));
        }
        let mut changed = false;
        let gone: Vec<Id> = self.items.keys().filter(|id| !seen.contains_key(*id)).copied().collect();
        for id in gone {
            if let Some(item) = self.items.remove(&id) {
                self.order.remove(&item.seq);
            }
            let seq = self.next_seq();
            self.order.insert(seq, id);
            self.tombs.insert(id, seq);
            changed = true;
        }
        // Deterministic order of numbering: oldest taken first, then by id.
        let mut seen: Vec<(Entry, PathBuf)> = seen.into_values().collect();
        seen.sort_by(|a, b| (a.0.taken, a.0.id).cmp(&(b.0.taken, b.0.id)));
        for (entry, path) in seen {
            if self.items.get(&entry.id).is_some_and(|i| i.entry == entry && i.path == path) {
                continue;
            }
            if let Some(old) = self.items.remove(&entry.id) {
                self.order.remove(&old.seq);
            }
            if let Some(t) = self.tombs.remove(&entry.id) {
                self.order.remove(&t);
            }
            let seq = self.next_seq();
            self.order.insert(seq, entry.id);
            self.items.insert(entry.id, Item { entry, seq, path });
            changed = true;
        }
        self.trim_tombs();
        changed
    }

    fn trim_tombs(&mut self) {
        while self.tombs.len() > MAX_TOMBS {
            let Some((&seq, &id)) = self.order.iter().find(|(_, id)| self.tombs.contains_key(*id)) else { break };
            self.order.remove(&seq);
            self.tombs.remove(&id);
            self.floor = self.floor.max(seq);
        }
    }

    /// The page answering `ask` (see the module's text). At most `ask.max_bytes` (and [`MAX_PAGE`]) of entries, at least
    /// one change when there is any.
    pub fn page(&self, ask: &IndexAsk) -> IndexPage {
        let reset = ask.generation != self.generation || (ask.after > 0 && ask.after < self.floor) || ask.after > self.seq;
        let from = if reset { 0 } else { ask.after };
        let budget = ask.max_bytes.clamp(4 * 1024, MAX_PAGE) as usize - 64;
        let mut used = 0usize;
        let mut page = IndexPage { v: VERSION, generation: self.generation, reset, from, next: from, head: self.seq, more: false, entries: Vec::new(), removed: Vec::new() };
        for (&seq, id) in self.order.range(from + 1..) {
            let cost = match self.items.get(id) {
                Some(item) => item.entry.size(),
                None if from == 0 => {
                    page.next = seq; // a fresh read needs no tombstones
                    continue;
                }
                None => 33,
            };
            if used + cost > budget && (!page.entries.is_empty() || !page.removed.is_empty()) {
                page.more = true;
                break;
            }
            used += cost;
            match self.items.get(id) {
                Some(item) => page.entries.push(item.entry.clone()),
                None => page.removed.push(*id),
            }
            page.next = seq;
        }
        page
    }
}

impl Default for LocalIndex {
    fn default() -> Self {
        LocalIndex::new()
    }
}

#[cfg(test)]
pub(crate) fn entry(n: u32) -> Entry {
    let mut id = [0u8; 32];
    id[..4].copy_from_slice(&n.to_be_bytes());
    id[31] = 1;
    Entry {
        id,
        kind: Kind::Picture,
        name: format!("VRChat_2026-11-{:02}_{n}.png", n % 28 + 1),
        taken: 1_790_000_000 + n as u64 * 60,
        world_id: "wrld_00000000-1111-2222-3333-444444444444".into(),
        world_name: "Made-up Lounge".into(),
        instance: Some("12345~private(usr_00000000-aaaa-bbbb-cccc-dddddddddddd)~region(eu)".into()),
        people: vec!["Alex Example".into(), "Sam Sample".into()],
        bytes: 3_000_000,
        dims: Some([1920, 1080]),
        thumb: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(index: &LocalIndex, after: u64) -> IndexAsk {
        IndexAsk { v: VERSION, generation: index.generation(), after, max_bytes: MAX_PAGE }
    }

    fn found(ns: impl IntoIterator<Item = u32>) -> Vec<(Entry, PathBuf)> {
        ns.into_iter().map(|n| (entry(n), PathBuf::from(format!("pictures/{n}.png")))).collect()
    }

    #[test]
    fn pages_cover_every_change_once_and_in_order() {
        let mut index = LocalIndex::new();
        assert!(index.update(found(0..3000)));
        let mut after = 0;
        let mut got = Vec::new();
        let mut pages = 0;
        loop {
            let p = index.page(&IndexAsk { max_bytes: 64 * 1024, ..ask(&index, after) });
            assert!(!p.reset && p.from == after);
            assert!(crate::wire::encode(&p).len() <= 64 * 1024, "{}", crate::wire::encode(&p).len());
            got.extend(p.entries.iter().map(|e| e.id));
            after = p.next;
            pages += 1;
            if !p.more {
                break;
            }
        }
        assert!(pages > 3);
        assert_eq!(got.len(), 3000);
        assert_eq!(after, index.head());
        // Nothing new: an empty page at the head.
        let p = index.page(&ask(&index, after));
        assert!(p.entries.is_empty() && !p.more && p.next == after);
    }

    #[test]
    fn a_removal_reaches_a_cursor_and_a_fresh_read_skips_it() {
        let mut index = LocalIndex::new();
        index.update(found(0..10));
        let head = index.head();
        assert!(index.update(found(1..10)));
        let p = index.page(&ask(&index, head));
        assert_eq!(p.removed, vec![entry(0).id]);
        let fresh = index.page(&ask(&index, 0));
        assert_eq!(fresh.entries.len(), 9);
        assert!(fresh.removed.is_empty());
        // Unchanged scan: nothing new.
        let h = index.head();
        assert!(!index.update(found(1..10)));
        assert_eq!(index.head(), h);
    }

    #[test]
    fn another_generation_or_a_cursor_past_lost_tombstones_starts_over() {
        let mut index = LocalIndex::new();
        index.update(found(0..5));
        let p = index.page(&IndexAsk { generation: index.generation() ^ 1, ..ask(&index, 3) });
        assert!(p.reset && p.from == 0 && p.entries.len() == 5);
        // A cursor ahead of the head (the index file was replaced by an older one): over again.
        assert!(index.page(&ask(&index, index.head() + 10)).reset);
        index.floor = 4;
        assert!(index.page(&ask(&index, 2)).reset);
    }

    #[test]
    fn it_survives_a_restart_and_a_lost_file_is_a_new_generation() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("index.bin");
        let mut index = LocalIndex::new();
        index.update(found(0..20));
        index.save(&file).unwrap();
        let again = LocalIndex::load(&file);
        assert_eq!((again.generation(), again.head(), again.len()), (index.generation(), index.head(), 20));
        assert_eq!(again.path_of(&entry(3).id), Some(Path::new("pictures/3.png")));
        std::fs::write(&file, b"garbage").unwrap();
        assert_ne!(LocalIndex::load(&file).generation(), index.generation());
    }

    #[test]
    fn the_same_bytes_in_two_places_are_one_entry() {
        let mut index = LocalIndex::new();
        let mut f = found(0..1);
        f.push((entry(0), PathBuf::from("copy/0.png")));
        index.update(f);
        assert_eq!(index.len(), 1);
    }

    #[test]
    fn long_fields_are_cut_to_their_bounds() {
        let mut e = entry(1);
        e.name = "é".repeat(500);
        e.people = vec!["x".repeat(300); 500];
        let e = e.bounded();
        assert!(e.name.len() <= 200 && e.people.len() == 80 && e.people[0].len() == 64);
        assert!(e.size() < 8 * 1024);
    }
}
