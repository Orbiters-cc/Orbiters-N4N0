//! What this device knows of the other devices' indexes, in the store ([`crate::db`]): each device's entries (sealed) and
//! the cursor they were read up to, written in one transaction per page (a crash leaves the entries and the cursor of one
//! moment; the next read continues from there). A whole read (another generation, a reset) is staged aside and replaces
//! what shows only once it reached the index's head. Nothing of it is held in memory.
//!
//! Bounded against a device that sends too much (review B08): an entry must be within its fields' bounds or its page is
//! refused; [`MAX_ENTRIES`] and [`MAX_BYTES`] a device, [`MAX_TOTAL`] in all (beyond: left out, and the view says so); a page
//! that announces more must move its cursor forward and carry something; a whole read takes at most [`MAX_PAGES`] pages.

use crate::db::Db;
use crate::index::MAX_ENTRIES;
use crate::wire::{IndexAsk, IndexPage, MAX_PAGE, VERSION};
use crate::{hex, Entry, Id, Kind};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

/// Entries kept of all the other devices together.
pub const MAX_TOTAL: usize = 500_000;
/// Sealed bytes kept of one device's index.
pub const MAX_BYTES: u64 = 256 << 20;
/// Pages of one whole read at most (500 000 entries in pages of one entry would be more: such a peer is refused).
pub const MAX_PAGES: u32 = 20_000;

pub type DeviceKey = [u8; 32];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Staging {
    generation: u64,
    next: u64,
    start: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Cursor {
    generation: u64,
    next: u64,
    head: u64,
    /// The last read reached the head.
    complete: bool,
    /// Entries left out by the caps.
    truncated: bool,
    staging: Option<Staging>,
    /// Pages and restarts since the last time a read reached the head: a peer that never lets a read end (pages that go on,
    /// restart after restart) is refused at the bound, whatever the calls and resets in between (review B08).
    pages: u32,
    resets: u32,
}

/// Restarts of a whole read (a reset, a new generation) taken before one reaches the head.
pub const MAX_RESETS: u32 = 4;

/// Why a page was not taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not the continuation of what was asked (a late page): nothing changed, ask again.
    Stale,
    /// Not a page this device takes (out of bounds, no progress, too many pages): the read stops.
    Malformed,
}

pub struct RemoteStore {
    db: Arc<Db>,
    /// Entries and sealed bytes one side of one device's index may hold ([`MAX_ENTRIES`], [`MAX_BYTES`]; tests lower them).
    max_entries: u64,
    max_bytes: u64,
    /// Another number each time what shows changed.
    pub revision: u64,
}

/// One picture of the other devices, and which of them hold it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    pub entry: Entry,
    pub holders: Vec<DeviceKey>,
}

/// What a long list needs of a picture to put it in order and count it: nothing of it is unsealed ([`RemoteStore::lines`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub id: Id,
    pub kind: Kind,
    pub taken: u64,
    pub holders: Vec<DeviceKey>,
}

impl RemoteStore {
    /// The store in `db`, with the devices `roster` holds: devices not in it are forgotten.
    pub fn open(db: Arc<Db>, roster: &[DeviceKey]) -> RemoteStore {
        let mut store = RemoteStore { db, revision: 1, max_entries: MAX_ENTRIES as u64, max_bytes: MAX_BYTES };
        store.forget_others(roster);
        store
    }

    fn cursor(&self, dev: &DeviceKey) -> Cursor {
        let data: Option<Vec<u8>> = self.db.lock().query_row("SELECT data FROM cursor WHERE dev=?1", [dev.as_slice()], |r| r.get(0)).optional().ok().flatten();
        data.and_then(|d| postcard::from_bytes(&d).ok()).unwrap_or_default()
    }

    /// The roster changed: a device that left is forgotten here (its entries and cursor removed, its tiles gone).
    pub fn forget_others(&mut self, roster: &[DeviceKey]) {
        let keep: HashSet<&[u8]> = roster.iter().map(|k| k.as_slice()).collect();
        let conn = self.db.lock();
        let devs: Vec<Vec<u8>> = conn.prepare("SELECT DISTINCT dev FROM remote UNION SELECT dev FROM cursor").and_then(|mut s| s.query_map([], |r| r.get(0))?.collect()).unwrap_or_default();
        let mut gone = false;
        for d in devs.iter().filter(|d| !keep.contains(d.as_slice())) {
            let _ = conn.execute("DELETE FROM remote WHERE dev=?1", [d.as_slice()]);
            let _ = conn.execute("DELETE FROM cursor WHERE dev=?1", [d.as_slice()]);
            gone = true;
        }
        drop(conn);
        if gone {
            self.revision += 1;
        }
    }

    /// Lower bounds (tests: a capacity reached without 200 000 entries).
    pub fn with_limits(mut self, entries: u64, bytes: u64) -> RemoteStore {
        self.max_entries = entries;
        self.max_bytes = bytes;
        self
    }

    /// What to ask `peer` next.
    pub fn ask_for(&self, peer: &DeviceKey) -> IndexAsk {
        let c = self.cursor(peer);
        match c.staging {
            Some(s) => IndexAsk { v: VERSION, generation: s.generation, after: s.next, max_bytes: MAX_PAGE, fresh: true, start: s.start },
            None => IndexAsk { v: VERSION, generation: c.generation, after: c.next, max_bytes: MAX_PAGE, fresh: false, start: 0 },
        }
    }

    /// The pointer of `peer` in the mailbox says its index is at (`generation`, `head`): whether there is something to read.
    pub fn behind(&self, peer: &DeviceKey, generation: u64, head: u64) -> bool {
        let c = self.cursor(peer);
        c.staging.is_some() || c.generation != generation || c.next < head || !c.complete
    }

    /// Takes one page `peer` answered to [`RemoteStore::ask_for`]. Whether more is to be asked. A page is taken whole or
    /// not at all (one transaction; a failed write acknowledges nothing).
    pub fn apply(&mut self, peer: &DeviceKey, page: IndexPage) -> Result<bool, Refused> {
        if page.v != VERSION || page.next < page.from || page.entries.len() + page.removed.len() > MAX_ENTRIES {
            return Err(Refused::Malformed);
        }
        // Progress or nothing: a page that says "more" moves its cursor and carries something (no endless pages).
        if page.more && (page.next <= page.from || (page.entries.is_empty() && page.removed.is_empty())) {
            return Err(Refused::Malformed);
        }
        if !page.entries.iter().all(Entry::fits) {
            return Err(Refused::Malformed);
        }
        let asked = self.ask_for(peer);
        let mut c = self.cursor(peer);
        let starts_over = page.reset || page.generation != asked.generation;
        if starts_over {
            if page.from != 0 {
                return Err(Refused::Malformed);
            }
            c.resets += 1;
            if c.resets > MAX_RESETS {
                return Err(Refused::Malformed);
            }
            c.staging = Some(Staging { generation: page.generation, next: 0, start: page.start });
        } else if page.from != asked.after {
            return Err(Refused::Stale);
        }
        c.pages += 1;
        if c.pages > MAX_PAGES {
            return Err(Refused::Malformed);
        }
        let (max_entries, max_bytes) = (self.max_entries, self.max_bytes);
        let db = self.db.clone();
        let conn = db.lock();
        let Ok(tx) = conn.unchecked_transaction() else { return Err(Refused::Stale) };
        let staged = c.staging.is_some() as i64;
        let fail = |_: rusqlite::Error| Refused::Stale;
        if starts_over {
            tx.execute("DELETE FROM remote WHERE dev=?1 AND staged=1", [peer.as_slice()]).map_err(fail)?;
        }
        for id in &page.removed {
            tx.execute("DELETE FROM remote WHERE dev=?1 AND staged=?2 AND id=?3", params![peer.as_slice(), staged, id.as_slice()]).map_err(fail)?;
        }
        // The side being written has its own quota (a whole re-read beside the old set never competes with it, B08); the
        // total counts the other devices and this side.
        let side = |sql: &str| -> Result<u64, Refused> { Ok(tx.query_row(sql, params![peer.as_slice(), staged], |r| r.get::<_, i64>(0)).map_err(fail)? as u64) };
        let mut mine = side("SELECT COUNT(*) FROM remote WHERE dev=?1 AND staged=?2")?;
        let mut bytes = side("SELECT COALESCE(SUM(LENGTH(data)),0) FROM remote WHERE dev=?1 AND staged=?2")?;
        let other = side("SELECT COUNT(*) FROM remote WHERE dev=?1 AND staged<>?2")?;
        let all = tx.query_row("SELECT COUNT(*) FROM remote", [], |r| r.get::<_, i64>(0)).map_err(fail)? as u64;
        let mut total = all.saturating_sub(other);
        for e in page.entries {
            let id = e.id;
            let old: Option<i64> = tx.query_row("SELECT LENGTH(data) FROM remote WHERE dev=?1 AND staged=?2 AND id=?3", params![peer.as_slice(), staged, id.as_slice()], |r| r.get(0)).optional().map_err(fail)?;
            let Ok(mut plain) = postcard::to_stdvec(&e) else { continue };
            crate::wire::write_lengths(&mut plain, [&e]);
            let data = db.seal("remote", &[peer.as_slice(), id.as_slice()].concat(), &plain);
            // A replacement counts its net bytes (B08).
            let after = bytes.saturating_sub(old.unwrap_or(0).max(0) as u64).saturating_add(data.len() as u64);
            if (old.is_none() && (mine >= max_entries || total >= MAX_TOTAL as u64)) || after > max_bytes {
                c.truncated = true;
                continue;
            }
            if old.is_none() {
                mine += 1;
                total += 1;
            }
            bytes = after;
            let kind = e.kind as i64;
            tx.execute(
                "INSERT OR REPLACE INTO remote(dev, staged, id, taken, bytes, kind, data) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![peer.as_slice(), staged, id.as_slice(), e.taken.min(i64::MAX as u64) as i64, e.bytes.min(i64::MAX as u64) as i64, kind, data],
            )
            .map_err(fail)?;
        }
        match c.staging.as_mut() {
            Some(s) => s.next = page.next,
            None => c.next = page.next,
        }
        c.head = page.head;
        c.complete = !page.more;
        let mut shows = c.staging.is_none();
        if !page.more {
            if let Some(s) = c.staging.take() {
                tx.execute("DELETE FROM remote WHERE dev=?1 AND staged=0", [peer.as_slice()]).map_err(fail)?;
                tx.execute("UPDATE remote SET staged=0 WHERE dev=?1 AND staged=1", [peer.as_slice()]).map_err(fail)?;
                c.generation = s.generation;
                c.next = s.next;
                shows = true;
            }
            c.pages = 0;
            c.resets = 0;
        }
        let Ok(cursor) = postcard::to_stdvec(&c) else { return Err(Refused::Stale) };
        tx.execute("INSERT OR REPLACE INTO cursor(dev, data) VALUES(?1, ?2)", params![peer.as_slice(), cursor]).map_err(fail)?;
        tx.commit().map_err(fail)?;
        drop(conn);
        if shows {
            self.revision += 1;
        }
        Ok(page.more)
    }

    fn unseal(&self, dev: &[u8], id: &[u8], data: &[u8]) -> Option<Entry> {
        let plain = self.db.unseal("remote", &[dev, id].concat(), data)?;
        let (mut entry, tail) = postcard::take_from_bytes::<Entry>(&plain).ok()?;
        crate::wire::read_lengths(tail, [&mut entry])?;
        Some(entry)
    }

    /// Every other device's picture, one tile per picture (a picture on two devices names both), without those `here`,
    /// handed one at a time (nothing of the whole list is held).
    pub fn for_each_tile(&self, here: &dyn Fn(&Id) -> bool, f: &mut dyn FnMut(Tile)) {
        let conn = self.db.lock();
        let Ok(mut stmt) = conn.prepare("SELECT id, dev, data FROM remote WHERE staged=0 ORDER BY id, dev") else { return };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, Vec<u8>>(2)?))) else { return };
        let mut current: Option<Tile> = None;
        for (id, dev, data) in rows.flatten() {
            let (Ok(id), Ok(dev)) = (<Id>::try_from(id.as_slice()), <DeviceKey>::try_from(dev.as_slice())) else { continue };
            if current.as_ref().is_some_and(|t| t.entry.id == id) {
                if let Some(t) = current.as_mut() {
                    t.holders.push(dev);
                }
                continue;
            }
            if let Some(t) = current.take() {
                f(t);
            }
            if here(&id) {
                continue;
            }
            if let Some(entry) = self.unseal(&dev, &id, &data) {
                current = Some(Tile { entry, holders: vec![dev] });
            }
        }
        if let Some(t) = current.take() {
            f(t);
        }
    }

    /// Every tile as a list (tests).
    pub fn tiles(&self, here: &dyn Fn(&Id) -> bool) -> Vec<Tile> {
        let mut out = Vec::new();
        self.for_each_tile(here, &mut |t| out.push(t));
        out.sort_by(|a, b| (b.entry.taken, b.entry.id).cmp(&(a.entry.taken, a.entry.id)));
        out
    }

    /// Every other device's picture, the newest first, one line per picture: a list of thousands is put in order without
    /// opening any entry (each is read with [`RemoteStore::entry`] once it shows).
    pub fn lines(&self) -> Vec<Line> {
        let conn = self.db.lock();
        let Ok(mut stmt) = conn.prepare("SELECT id, dev, taken, kind FROM remote WHERE staged=0 ORDER BY id, dev") else { return Vec::new() };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))) else { return Vec::new() };
        let mut out: Vec<Line> = Vec::new();
        for (id, dev, taken, kind) in rows.flatten() {
            let (Ok(id), Ok(dev)) = (<Id>::try_from(id.as_slice()), <DeviceKey>::try_from(dev.as_slice())) else { continue };
            if let Some(last) = out.last_mut().filter(|l| l.id == id) {
                last.holders.push(dev);
                continue;
            }
            let kind = match kind {
                k if k == Kind::Picture as i64 => Kind::Picture,
                k if k == Kind::Capture as i64 => Kind::Capture,
                k if k == Kind::Video as i64 => Kind::Video,
                _ => continue,
            };
            out.push(Line { id, kind, taken: taken.max(0) as u64, holders: vec![dev] });
        }
        out.sort_by(|a, b| b.taken.cmp(&a.taken).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// The oldest pictures not here (`skip`), up to `n`, oldest first: what "keep a copy of everything" takes next, without
    /// listing everything each time (review S03).
    pub fn oldest(&self, n: usize, skip: &dyn Fn(&Id) -> bool) -> Vec<Id> {
        let conn = self.db.lock();
        let Ok(mut stmt) = conn.prepare("SELECT DISTINCT id, taken FROM remote WHERE staged=0 ORDER BY taken, id") else { return Vec::new() };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, Vec<u8>>(0)) else { return Vec::new() };
        rows.flatten().filter_map(|id| <Id>::try_from(id.as_slice()).ok()).filter(|id| !skip(id)).take(n).collect()
    }

    /// The bytes of the pictures not here (`skip`): the whole size "keep a copy of everything" needs. Checked sums.
    pub fn bytes_missing(&self, skip: &dyn Fn(&Id) -> bool) -> Option<u64> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare("SELECT id, MAX(bytes) FROM remote WHERE staged=0 GROUP BY id").ok()?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, i64>(1)?))).ok()?;
        let mut total = 0u64;
        for (id, b) in rows.flatten() {
            let Ok(id) = <Id>::try_from(id.as_slice()) else { continue };
            if !skip(&id) {
                total = total.checked_add(b.max(0) as u64)?;
            }
        }
        Some(total)
    }

    /// Every picture of the other devices not `here`, once (a picture on two devices once), oldest first, with its size:
    /// "keep a copy of everything"'s whole plan in one pass over the index (review S03).
    pub fn missing(&self, here: &dyn Fn(&Id) -> bool) -> Vec<(Id, u64)> {
        let conn = self.db.lock();
        let Ok(mut stmt) = conn.prepare("SELECT id, MIN(taken) AS t, MAX(bytes) FROM remote WHERE staged=0 GROUP BY id ORDER BY t, id") else { return Vec::new() };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, i64>(2)?))) else { return Vec::new() };
        rows.flatten().filter_map(|(id, b)| Some((<Id>::try_from(id.as_slice()).ok()?, b.max(0) as u64))).filter(|(id, _)| !here(id)).collect()
    }

    /// One device's entries as shown now.
    pub fn entries_of(&self, peer: &DeviceKey) -> usize {
        self.db.lock().query_row("SELECT COUNT(*) FROM remote WHERE dev=?1 AND staged=0", [peer.as_slice()], |r| r.get::<_, i64>(0)).unwrap_or(0) as usize
    }

    /// Whether a read of `peer` is under way or more is known to wait.
    pub fn pending(&self, peer: &DeviceKey) -> bool {
        let c = self.cursor(peer);
        c.staging.is_some() || !c.complete
    }

    pub fn truncated(&self) -> bool {
        let conn = self.db.lock();
        let Ok(mut stmt) = conn.prepare("SELECT data FROM cursor") else { return false };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, Vec<u8>>(0)) else { return false };
        let any = rows.flatten().filter_map(|d| postcard::from_bytes::<Cursor>(&d).ok()).any(|c| c.truncated);
        any
    }

    /// A picture's entry and its holders.
    pub fn entry(&self, id: &Id) -> Option<(Entry, Vec<DeviceKey>)> {
        let conn = self.db.lock();
        let mut stmt = conn.prepare_cached("SELECT dev, data FROM remote WHERE staged=0 AND id=?1 ORDER BY dev").ok()?;
        let rows: Vec<(Vec<u8>, Vec<u8>)> = stmt.query_map([id.as_slice()], |r| Ok((r.get(0)?, r.get(1)?))).ok()?.flatten().collect();
        drop(stmt);
        drop(conn);
        let mut found: Option<(Entry, Vec<DeviceKey>)> = None;
        for (dev, data) in rows {
            let Ok(dev) = <DeviceKey>::try_from(dev.as_slice()) else { continue };
            if let Some(e) = self.unseal(&dev, id, &data) {
                found.get_or_insert_with(|| (e, Vec::new())).1.push(dev);
            }
        }
        found
    }

    /// Diagnostics: a device's key as a short name.
    pub fn short(dev: &DeviceKey) -> String {
        hex(dev)[..6].to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{entry, found, LocalIndex};

    fn store(roster: &[DeviceKey]) -> (RemoteStore, Arc<Db>) {
        let db = Arc::new(Db::in_memory(&[3; 32]));
        (RemoteStore::open(db.clone(), roster), db)
    }

    fn holder(ns: std::ops::Range<u32>) -> LocalIndex {
        let mut index = LocalIndex::open(Arc::new(Db::in_memory(&[4; 32])));
        index.update(found(ns)).unwrap();
        index
    }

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
        let file = dir.path().join("s.db");
        let peer = [7u8; 32];
        let mut index = holder(0..2000);
        {
            let mut store = RemoteStore::open(Arc::new(Db::open(&file, &[3; 32]).unwrap()), &[peer]);
            pull(&mut store, &peer, &index, 3);
        }
        let mut store = RemoteStore::open(Arc::new(Db::open(&file, &[3; 32]).unwrap()), &[peer]);
        assert!(store.ask_for(&peer).after > 0, "resumed, not started over");
        pull(&mut store, &peer, &index, 10_000);
        assert_eq!(store.entries_of(&peer), 2000);
        assert!(!store.pending(&peer));
        index.update(found(1..2001)).unwrap();
        assert!(store.behind(&peer, index.generation(), index.head()));
        pull(&mut store, &peer, &index, 10);
        assert!(store.entry(&entry(0).id).is_none() && store.entry(&entry(2000).id).is_some());
        assert_eq!(store.entries_of(&peer), 2000);
    }

    #[test]
    fn a_new_generation_replaces_the_tiles_only_once_read_whole() {
        let peer = [7u8; 32];
        let index = holder(0..500);
        let (mut store, _) = store(&[peer]);
        pull(&mut store, &peer, &index, 1000);
        let fresh = holder(0..300);
        let ask = IndexAsk { max_bytes: 8 * 1024, ..store.ask_for(&peer) };
        assert!(store.apply(&peer, fresh.page(&ask)).unwrap());
        assert_eq!(store.entries_of(&peer), 500, "the old tiles stay while the new read is under way");
        pull(&mut store, &peer, &fresh, 1000);
        assert_eq!(store.entries_of(&peer), 300);
    }

    #[test]
    fn a_late_page_changes_nothing() {
        let peer = [7u8; 32];
        let index = holder(0..50);
        let (mut store, _) = store(&[peer]);
        let first = index.page(&store.ask_for(&peer));
        store.apply(&peer, first.clone()).unwrap();
        let rev = store.revision;
        assert_eq!(store.apply(&peer, IndexPage { reset: false, ..first }), Err(Refused::Stale));
        assert_eq!(store.revision, rev);
    }

    #[test]
    fn a_device_that_left_is_forgotten() {
        let (a, b) = ([1u8; 32], [2u8; 32]);
        let index = holder(1..2);
        let (mut store, _) = store(&[a, b]);
        pull(&mut store, &a, &index, 5);
        pull(&mut store, &b, &index, 5);
        assert_eq!(store.tiles(&|_| false)[0].holders.len(), 2, "one tile, two holders");
        let wanted: Vec<Line> = store.tiles(&|_| false).into_iter().map(|t| Line { id: t.entry.id, kind: t.entry.kind, taken: t.entry.taken, holders: t.holders }).collect();
        assert_eq!(store.lines(), wanted, "the same list, nothing opened");
        store.forget_others(&[b]);
        assert_eq!(store.entries_of(&a), 0);
        assert_eq!(store.tiles(&|_| false)[0].holders, vec![b]);
        assert!(store.tiles(&|id| *id == entry(1).id).is_empty(), "here already: no tile");
    }

    /// B08: a peer that sends oversized fields, pages that never advance or never end, is refused, and nothing of it is kept.
    #[test]
    fn a_hostile_peer_s_pages_are_refused() {
        let peer = [9u8; 32];
        let (mut store, _) = store(&[peer]);
        let mut big = entry(1);
        big.world_name = "w".repeat(100_000);
        let page = |entries: Vec<Entry>, from: u64, next: u64, more: bool, reset: bool| IndexPage { v: VERSION, generation: 5, reset, from, start: 9, next, head: 9, more, entries, removed: vec![] };
        assert_eq!(store.apply(&peer, page(vec![big], 0, 1, false, true)), Err(Refused::Malformed));
        assert_eq!(store.entries_of(&peer), 0);
        // A first page, then one that says "more" without moving, then one that says "more" with nothing in it.
        assert_eq!(store.apply(&peer, page(vec![entry(1)], 0, 1, true, true)), Ok(true));
        assert_eq!(store.apply(&peer, page(vec![entry(2)], 1, 1, true, false)), Err(Refused::Malformed));
        assert_eq!(store.apply(&peer, page(vec![], 1, 5, true, false)), Err(Refused::Malformed));
    }

    /// B11: a whole read leaves the cursor at the holder's head: its pointer is then quiet, and the next read is incremental
    /// (no second whole read), also after a restart.
    #[test]
    fn after_a_whole_read_the_pointer_is_quiet_and_the_next_read_incremental() {
        let peer = [7u8; 32];
        let mut index = holder(0..30_000);
        index.update(found(0..5_000)).unwrap(); // 25 000 removed
        let (mut store, db) = store(&[peer]);
        pull(&mut store, &peer, &index, 100_000);
        assert_eq!(store.entries_of(&peer), 5_000);
        assert!(!store.behind(&peer, index.generation(), index.head()), "quiet on the same pointer");
        let again = RemoteStore::open(db, &[peer]);
        assert!(!again.behind(&peer, index.generation(), index.head()), "after a restart too");
        let ask = again.ask_for(&peer);
        assert!(!ask.fresh && ask.after == index.head());
        let p = index.page(&ask);
        assert!(!p.reset && p.entries.is_empty());
    }

    /// B08: a replacement counts its net bytes; a peer that restarts its read again and again is refused; a whole re-read
    /// at full capacity replaces the old set instead of emptying it.
    #[test]
    fn replacements_restarts_and_a_full_re_read_stay_within_bounds() {
        let peer = [9u8; 32];
        let (fresh, _) = store(&[peer]);
        let mut s1 = fresh.with_limits(100, 16 * 1024);
        let page = |entries: Vec<Entry>, gen: u64, from: u64, next: u64, more: bool, reset: bool| IndexPage { v: VERSION, generation: gen, reset, from, start: 50, next, head: 50, more, entries, removed: vec![] };
        // 10 entries, then the same ids again with large fields: the bytes they would take are refused.
        let small: Vec<Entry> = (0..10).map(entry).collect();
        assert_eq!(s1.apply(&peer, page(small, 1, 0, 10, false, true)), Ok(false));
        let big: Vec<Entry> = (0..10).map(|n| Entry { people: vec!["p".repeat(64); 80], ..entry(n) }).collect();
        s1.apply(&peer, page(big, 1, 10, 20, false, false)).unwrap();
        assert!(s1.truncated(), "replacements over the byte quota are refused");
        // Restart after restart without ever reaching the end: refused at the bound.
        let mut refused = false;
        for g in 2..20 {
            if s1.apply(&peer, page(vec![entry(1)], g, 0, 1, true, true)).is_err() {
                refused = true;
                break;
            }
        }
        assert!(refused, "a read that restarts for ever is refused");
        // At capacity (100 entries shown), a whole re-read of 100 other entries replaces them: never an empty gallery.
        let (fresh, _) = store(&[peer]);
        let mut store = fresh.with_limits(100, 1 << 30);
        let full = holder(0..100);
        pull(&mut store, &peer, &full, 1000);
        assert_eq!(store.entries_of(&peer), 100);
        let other = holder(1000..1100);
        pull(&mut store, &peer, &other, 1000);
        assert_eq!(store.entries_of(&peer), 100, "the new set, whole");
        assert!(store.entry(&entry(1050).id).is_some());
    }

    #[test]
    fn what_is_kept_is_sealed_and_the_service_holds_none_of_it() {
        let peer = [7u8; 32];
        let index = holder(0..10);
        let (mut store, db) = store(&[peer]);
        pull(&mut store, &peer, &index, 10);
        let datas: Vec<Vec<u8>> = db.lock().prepare("SELECT data FROM remote").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert_eq!(datas.len(), 10);
        assert!(datas.iter().all(|d| !d.windows(10).any(|w| w == b"Made-up Lo") && !d.windows(5).any(|w| w == b"Alex ")));
        assert_eq!(store.oldest(3, &|_| false).len(), 3);
        assert_eq!(store.bytes_missing(&|_| false), Some(30_000_000));
    }
}
