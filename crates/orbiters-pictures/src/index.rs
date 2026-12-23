//! One device's index of its own pictures and 3D captures, kept in the store ([`crate::db`]), none of it in memory.
//!
//! Each change (a picture added or changed, one gone) takes the next number of this device's own counter; a page is the
//! changes above the asker's cursor, in order ([`LocalIndex::page`]). The index lives in a generation (a random number made
//! with it): a device that lost its store starts another generation, and every other device reads it whole again. Removals
//! are kept up to [`MAX_TOMBS`]; an incremental cursor older than the oldest one kept starts over (`reset`), so a device never
//! misses a removal; a whole read keeps going whatever the floor, unless removals made since its own start were dropped
//! (review B11). Nothing here compares clocks: `taken` is shown, not used.

use crate::db::{err, Db};
use crate::wire::{IndexAsk, IndexPage, MAX_PAGE, VERSION};
use crate::Id;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Removals kept; beyond it the oldest go and incremental cursors before them start over.
pub const MAX_TOMBS: usize = 20_000;
/// Entries one device's index may hold (and that another device keeps of it).
pub const MAX_ENTRIES: usize = 200_000;

/// The bounds of an entry's fields (bytes): what a device writes is cut to them, what it receives must be within them.
pub const NAME_MAX: usize = 200;
pub const WORLD_ID_MAX: usize = 100;
pub const WORLD_NAME_MAX: usize = 200;
pub const INSTANCE_MAX: usize = 300;
pub const PEOPLE_MAX: usize = 80;
pub const PERSON_MAX: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// A picture (VRChat's, or any in the folders the app shows): one file.
    Picture,
    /// A 3D capture or recording of N4N0: a folder, moved as one unit ([`crate::capture`]).
    Capture,
    /// A complete MP4, transferred as a single file.
    Video,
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
    /// Rounded video length. Zero means unknown. Encoded after the v1
    /// container so an older reader can still decode every entry in it.
    #[serde(skip)]
    pub duration_s: u32,
}

fn cut(s: &mut String, max: usize) {
    if s.len() > max {
        let mut end = max;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.shrink_to_fit();
    }
}

impl Entry {
    /// The entry within its bounds (long names cut, at most 80 people of 64 bytes): what this device writes.
    pub fn bounded(mut self) -> Entry {
        cut(&mut self.name, NAME_MAX);
        cut(&mut self.world_id, WORLD_ID_MAX);
        cut(&mut self.world_name, WORLD_NAME_MAX);
        if let Some(i) = &mut self.instance {
            cut(i, INSTANCE_MAX);
        }
        self.people.truncate(PEOPLE_MAX);
        for p in &mut self.people {
            cut(p, PERSON_MAX);
        }
        self
    }

    /// Whether an entry received from another device is within the bounds (else its page is refused whole: nothing of a
    /// peer's oversized fields is kept, review B08).
    pub fn fits(&self) -> bool {
        self.name.len() <= NAME_MAX
            && self.world_id.len() <= WORLD_ID_MAX
            && self.world_name.len() <= WORLD_NAME_MAX
            && self.instance.as_ref().is_none_or(|i| i.len() <= INSTANCE_MAX)
            && self.people.len() <= PEOPLE_MAX
            && self.people.iter().all(|p| p.len() <= PERSON_MAX)
            && self.dims.is_none_or(|[w, h]| w <= 1 << 16 && h <= 1 << 16)
    }

    pub(crate) fn size(&self) -> usize {
        postcard::to_stdvec(self).map_or(8 * 1024, |b| b.len()) + if self.kind == Kind::Video { 4 } else { 0 }
    }
}

#[derive(Serialize, Deserialize)]
struct Row {
    entry: Entry,
    path: String,
}

impl Row {
    fn decode(bytes: &[u8]) -> Option<Self> {
        let (mut row, tail) = postcard::take_from_bytes::<Row>(bytes).ok()?;
        crate::wire::read_lengths(tail, [&mut row.entry])?;
        Some(row)
    }
}

/// This device's index. The paths never leave the device: a page carries entries, and the blob source serves by hash.
pub struct LocalIndex {
    db: Arc<Db>,
    generation: u64,
    seq: u64,
    /// Changes at or below this number may have lost their removal: an incremental cursor below it starts over.
    floor: u64,
}

/// A generation number nobody else picked (the system's randomness).
pub fn new_generation() -> u64 {
    use rand_core::RngCore;
    rand_core::OsRng.next_u64().max(1)
}

impl LocalIndex {
    /// The index kept in `db`; an empty store starts a new generation (the others read it whole again).
    pub fn open(db: Arc<Db>) -> LocalIndex {
        let generation = db.meta_u64("generation").filter(|g| *g != 0);
        let mut index = LocalIndex { generation: generation.unwrap_or_else(new_generation), seq: db.meta_u64("seq").unwrap_or(0), floor: db.meta_u64("floor").unwrap_or(0), db };
        if generation.is_none() {
            let conn = index.db.lock();
            let _ = index.db.set_meta_u64(&conn, "generation", index.generation);
            drop(conn);
            index.seq = 0;
        }
        index
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn head(&self) -> u64 {
        self.seq
    }

    pub fn len(&self) -> usize {
        self.db.lock().query_row("SELECT COUNT(*) FROM local", [], |r| r.get::<_, i64>(0)).unwrap_or(0) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn contains(&self, id: &Id) -> bool {
        self.db.lock().query_row("SELECT 1 FROM local WHERE id=?1", [id.as_slice()], |_| Ok(())).optional().ok().flatten().is_some()
    }

    fn row(&self, id: &Id) -> Option<Row> {
        let data: Vec<u8> = self.db.lock().query_row("SELECT data FROM local WHERE id=?1", [id.as_slice()], |r| r.get(0)).ok()?;
        Row::decode(&self.db.unseal("local", id, &data)?)
    }

    pub fn get(&self, id: &Id) -> Option<Entry> {
        self.row(id).map(|r| r.entry)
    }

    /// Where a picture of the index is on this device.
    pub fn path_of(&self, id: &Id) -> Option<PathBuf> {
        self.row(id).map(|r| PathBuf::from(r.path))
    }

    /// Every id of the index (for a list made while the store is busy: never asked of the store from inside one of its own
    /// reads, which would wait on itself).
    pub fn ids(&self) -> std::collections::HashSet<Id> {
        let conn = self.db.lock();
        let rows: Vec<Vec<u8>> = conn.prepare("SELECT id FROM local").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        rows.into_iter().filter_map(|v| <Id>::try_from(v.as_slice()).ok()).collect()
    }

    /// The kind of an entry, without unsealing it.
    pub fn kind_of(&self, id: &Id) -> Option<Kind> {
        let k: i64 = self.db.lock().query_row("SELECT kind FROM local WHERE id=?1", [id.as_slice()], |r| r.get(0)).ok()?;
        match k { 0 => Some(Kind::Picture), 1 => Some(Kind::Capture), 2 => Some(Kind::Video), _ => None }
    }

    /// Makes the index what the scan `found` (each with where it is): new and changed entries take new numbers, the ones not
    /// found any more become removals. Two files with the same bytes are one entry (the first path kept). Whether anything
    /// changed. One transaction: a crash leaves the index before or after.
    pub fn update(&mut self, found: Vec<(Entry, PathBuf)>) -> std::io::Result<bool> {
        self.apply(found, false)
    }

    /// Append a small batch without reading or retiring the rest of the library.
    pub(crate) fn append(&mut self, found: Vec<(Entry, PathBuf)>) -> std::io::Result<bool> {
        self.apply(found, true)
    }

    fn apply(&mut self, found: Vec<(Entry, PathBuf)>, append: bool) -> std::io::Result<bool> {
        let capacity = if append { MAX_ENTRIES.saturating_sub(self.len()) } else { MAX_ENTRIES };
        let mut seen: HashMap<Id, (Entry, String)> = HashMap::with_capacity(found.len());
        for (entry, path) in found {
            if seen.len() >= capacity {
                break;
            }
            if append && self.contains(&entry.id) {
                continue;
            }
            let Some(path) = path.to_str().map(str::to_string) else { continue };
            let entry = entry.bounded();
            seen.entry(entry.id).or_insert((entry, path));
        }
        let db = self.db.clone();
        let conn = db.lock();
        let tx = conn.unchecked_transaction().map_err(err)?;
        // What is there: kept as it is, changed, or gone (ids only in memory).
        let mut gone: Vec<Id> = Vec::new();
        if !append {
            let mut stmt = tx.prepare("SELECT id, data FROM local").map_err(err)?;
            let mut rows = stmt.query([]).map_err(err)?;
            while let Some(r) = rows.next().map_err(err)? {
                let id: Vec<u8> = r.get(0).map_err(err)?;
                let data: Vec<u8> = r.get(1).map_err(err)?;
                let Ok(id) = <Id>::try_from(id.as_slice()) else { continue };
                let same = match seen.get(&id) {
                    None => {
                        gone.push(id);
                        continue;
                    }
                    Some((e, p)) => db.unseal("local", &id, &data).and_then(|b| Row::decode(&b)).is_some_and(|row| row.entry == *e && row.path == *p),
                };
                if same {
                    seen.remove(&id);
                }
            }
        }
        let changed = !gone.is_empty() || !seen.is_empty();
        for id in gone {
            self.seq += 1;
            tx.execute("DELETE FROM local WHERE id=?1", [id.as_slice()]).map_err(err)?;
            tx.execute("INSERT OR REPLACE INTO tomb(id, seq) VALUES(?1, ?2)", params![id.as_slice(), self.seq as i64]).map_err(err)?;
        }
        let mut new: Vec<(Entry, String)> = seen.into_values().collect();
        new.sort_by(|a, b| (a.0.taken, a.0.id).cmp(&(b.0.taken, b.0.id)));
        for (entry, path) in new {
            self.seq += 1;
            let id = entry.id;
            let kind = entry.kind as i64;
            let row = Row { entry, path };
            let mut plain = postcard::to_stdvec(&row).map_err(std::io::Error::other)?;
            crate::wire::write_lengths(&mut plain, [&row.entry]);
            let data = db.seal("local", &id, &plain);
            tx.execute("DELETE FROM tomb WHERE id=?1", [id.as_slice()]).map_err(err)?;
            tx.execute("INSERT OR REPLACE INTO local(id, seq, kind, data) VALUES(?1, ?2, ?3, ?4)", params![id.as_slice(), self.seq as i64, kind, data]).map_err(err)?;
        }
        // The oldest removals past the cap go; incremental cursors before them start over.
        let tombs: i64 = tx.query_row("SELECT COUNT(*) FROM tomb", [], |r| r.get(0)).map_err(err)?;
        if tombs as usize > MAX_TOMBS {
            let excess = tombs as usize - MAX_TOMBS;
            let cut: i64 = tx.query_row("SELECT seq FROM tomb ORDER BY seq LIMIT 1 OFFSET ?1", [excess as i64 - 1], |r| r.get(0)).map_err(err)?;
            tx.execute("DELETE FROM tomb WHERE seq <= ?1", [cut]).map_err(err)?;
            self.floor = self.floor.max(cut as u64);
        }
        db.set_meta_u64(&tx, "seq", self.seq)?;
        db.set_meta_u64(&tx, "floor", self.floor)?;
        tx.commit().map_err(err)?;
        Ok(changed)
    }

    /// The page answering `ask` (see the module's text). At most `ask.max_bytes` (and [`MAX_PAGE`]) of entries, at least
    /// one change when there is any.
    pub fn page(&self, ask: &IndexAsk) -> IndexPage {
        let stale = if ask.fresh { ask.after > 0 && self.floor > ask.start } else { ask.after > 0 && ask.after < self.floor };
        let reset = ask.generation != self.generation || ask.after > self.seq || ask.start > self.seq || stale;
        let (from, fresh, start) = if reset { (0, true, self.seq) } else { (ask.after, ask.fresh, ask.start) };
        let budget = ask.max_bytes.clamp(4 * 1024, MAX_PAGE) as usize - 128;
        let mut used = 0usize;
        let mut page = IndexPage { v: VERSION, generation: self.generation, reset, from, start, next: from, head: self.seq, more: false, entries: Vec::new(), removed: Vec::new() };
        let conn = self.db.lock();
        let mut after = from;
        // A read that failed part way is never taken for the end (review note on B11): the head is not acknowledged.
        let mut failed = false;
        'pages: loop {
            let Ok(mut stmt) = conn.prepare_cached(
                "SELECT seq, id, data FROM local WHERE seq > ?1 UNION ALL SELECT seq, id, NULL FROM tomb WHERE seq > ?1 AND (?2 = 0 OR seq > ?3) ORDER BY seq LIMIT 512",
            ) else {
                failed = true;
                break;
            };
            let Ok(rows) = stmt.query_map(params![after as i64, fresh as i64, start as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, Option<Vec<u8>>>(2)?))) else {
                failed = true;
                break;
            };
            let mut any = false;
            for row in rows {
                let Ok((seq, id, data)) = row else {
                    failed = true;
                    break 'pages;
                };
                any = true;
                after = seq as u64;
                let Ok(id) = <Id>::try_from(id.as_slice()) else { continue };
                let entry = data.and_then(|d| self.db.unseal("local", &id, &d)).and_then(|b| Row::decode(&b)).map(|r| r.entry);
                let cost = entry.as_ref().map_or(33, Entry::size);
                if used + cost > budget && (!page.entries.is_empty() || !page.removed.is_empty()) {
                    page.more = true;
                    break 'pages;
                }
                used += cost;
                match entry {
                    Some(e) => page.entries.push(e),
                    None => page.removed.push(id),
                }
                page.next = seq as u64;
            }
            if !any {
                break;
            }
        }
        // Read to the end: the cursor is the index's head (review B11). What lies between the last change sent and the head
        // is only removals a whole read does not need, so the next look is incremental, never another whole read.
        if failed {
            page.more = true;
        } else if !page.more {
            page.next = page.next.max(self.seq);
        }
        page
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
        duration_s: 0, thumb: None,
    }
}

#[cfg(test)]
pub(crate) fn index() -> LocalIndex {
    LocalIndex::open(Arc::new(Db::in_memory(&[5; 32])))
}

#[cfg(test)]
pub(crate) fn found(ns: impl IntoIterator<Item = u32>) -> Vec<(Entry, PathBuf)> {
    ns.into_iter().map(|n| (entry(n), PathBuf::from(format!("pictures/{n}.png")))).collect()
}

/// The index's file name in a folder (one store per account link).
pub fn store_file(dir: &Path) -> PathBuf {
    dir.join("pictures.db")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(index: &LocalIndex, after: u64) -> IndexAsk {
        IndexAsk { v: VERSION, generation: index.generation(), after, max_bytes: MAX_PAGE, fresh: false, start: 0 }
    }

    #[test]
    fn pages_cover_every_change_once_and_in_order() {
        let mut index = index();
        assert!(index.update(found(0..3000)).unwrap());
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
        let p = index.page(&ask(&index, after));
        assert!(p.entries.is_empty() && !p.more && p.next == after);
    }

    /// Review note on B11: a row that cannot be read part way through a page is never stepped over as if the read had ended:
    /// the page says there is more and its cursor stays before the row, so the head is not acknowledged with rows unread.
    #[test]
    fn a_row_that_cannot_be_read_never_acknowledges_the_head() {
        let mut index = index();
        index.update(found(0..20)).unwrap();
        let head = index.head();
        // A damaged row in the middle (an id stored as a number: it does not read as bytes).
        let mid: i64 = index.db.lock().query_row("SELECT seq FROM local ORDER BY seq LIMIT 1 OFFSET 10", [], |r| r.get(0)).unwrap();
        index.db.lock().execute("UPDATE local SET id = 12345 WHERE seq = ?1", [mid]).unwrap();
        let p = index.page(&ask(&index, 0));
        assert!(p.more, "not the end");
        assert!(p.next < mid as u64 && p.next < head, "the cursor stays before the damaged row: {} / {mid} / {head}", p.next);
    }

    #[test]
    fn a_removal_reaches_a_cursor_and_a_fresh_read_skips_it() {
        let mut index = index();
        index.update(found(0..10)).unwrap();
        let head = index.head();
        assert!(index.update(found(1..10)).unwrap());
        let p = index.page(&ask(&index, head));
        assert_eq!(p.removed, vec![entry(0).id]);
        let fresh = index.page(&IndexAsk { fresh: true, start: index.head(), ..ask(&index, 0) });
        assert_eq!(fresh.entries.len(), 9);
        assert!(fresh.removed.is_empty());
        let h = index.head();
        assert!(!index.update(found(1..10)).unwrap());
        assert_eq!(index.head(), h);
    }

    #[test]
    fn another_generation_or_a_cursor_past_lost_removals_starts_over() {
        let mut index = index();
        index.update(found(0..5)).unwrap();
        let p = index.page(&IndexAsk { generation: index.generation() ^ 1, ..ask(&index, 3) });
        assert!(p.reset && p.from == 0 && p.entries.len() == 5 && p.start == index.head());
        assert!(index.page(&ask(&index, index.head() + 10)).reset);
        index.floor = 4;
        assert!(index.page(&ask(&index, 2)).reset);
    }

    /// B11: over 20 000 removals put the floor above many pages of older pictures still there: a whole read (new or after a
    /// restart) still reaches the end, never sent back to the beginning.
    #[test]
    fn a_whole_read_finishes_after_more_removals_than_are_kept() {
        let mut index = index();
        index.update(found(0..30_000)).unwrap();
        index.update(found(0..5_000)).unwrap(); // 25 000 removed: the floor is now above the 5 000 kept
        assert!(index.floor > 0);
        let mut after = 0;
        let mut start = 0;
        let mut fresh = false;
        let mut generation = 0;
        let mut got = std::collections::HashSet::new();
        for _ in 0..1000 {
            let p = index.page(&IndexAsk { v: VERSION, generation, after, max_bytes: 16 * 1024, fresh, start });
            if p.reset {
                assert!(got.is_empty(), "sent back to the beginning after {} pictures", got.len());
                start = p.start;
                fresh = true;
                generation = p.generation;
            }
            got.extend(p.entries.iter().map(|e| e.id));
            after = p.next;
            if !p.more {
                break;
            }
        }
        assert_eq!(got.len(), 5_000);
        // The cursor it ends with is the head: the next look is incremental and finds nothing (B11).
        assert_eq!(after, index.head());
        let next = index.page(&IndexAsk { v: VERSION, generation, after, max_bytes: 16 * 1024, fresh: false, start: 0 });
        assert!(!next.reset && next.entries.is_empty() && next.removed.is_empty() && !next.more);
    }

    #[test]
    fn it_survives_a_restart_and_a_store_of_another_key_is_a_new_generation() {
        let dir = tempfile::tempdir().unwrap();
        let file = store_file(dir.path());
        let (generation, head) = {
            let mut index = LocalIndex::open(Arc::new(Db::open(&file, &[1; 32]).unwrap()));
            index.update(found(0..20)).unwrap();
            (index.generation(), index.head())
        };
        let again = LocalIndex::open(Arc::new(Db::open(&file, &[1; 32]).unwrap()));
        assert_eq!((again.generation(), again.head(), again.len()), (generation, head, 20));
        assert_eq!(again.path_of(&entry(3).id), Some(PathBuf::from("pictures/3.png")));
        drop(again);
        assert_ne!(LocalIndex::open(Arc::new(Db::open(&file, &[2; 32]).unwrap())).generation(), generation);
    }

    #[test]
    fn the_same_bytes_in_two_places_are_one_entry() {
        let mut index = index();
        let mut f = found(0..1);
        f.push((entry(0), PathBuf::from("copy/0.png")));
        index.update(f).unwrap();
        assert_eq!(index.len(), 1);
    }

    #[test]
    fn long_fields_are_cut_and_received_ones_must_fit() {
        let mut e = entry(1);
        e.name = "é".repeat(500);
        e.people = vec!["x".repeat(300); 500];
        assert!(!e.fits());
        let e = e.bounded();
        assert!(e.fits() && e.name.len() <= NAME_MAX && e.people.len() == PEOPLE_MAX && e.people[0].len() == PERSON_MAX);
        assert!(e.size() < 8 * 1024);
    }
}
