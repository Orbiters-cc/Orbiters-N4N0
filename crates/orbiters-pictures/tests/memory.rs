//! What the pictures across devices hold in memory at rest, measured with a counting allocator (Rust's heap) and SQLite's
//! own counter: this device's index of 50 000 pictures (with its paths) and another device's 50 000 kept here.
//! The report's "memory added to the service at rest" comes from here (`cargo test -p orbiters-pictures --test memory --
//! --nocapture`).

use orbiters_pictures::db::Db;
use orbiters_pictures::remote::RemoteStore;
use orbiters_pictures::wire::{IndexAsk, MAX_PAGE};
use orbiters_pictures::{Entry, Kind, LocalIndex};
use std::sync::Arc;
use std::alloc::{GlobalAlloc, Layout, System};
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as isize, Ordering::SeqCst);
        // SAFETY: forwarded as is to the system allocator.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as isize, Ordering::SeqCst);
        // SAFETY: forwarded as is to the system allocator.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static A: Counting = Counting;

fn entry(n: u32) -> Entry {
    let mut id = [0u8; 32];
    id[..4].copy_from_slice(&n.to_be_bytes());
    Entry {
        id,
        kind: Kind::Picture,
        name: format!("VRChat_2026-11-{:02}_{:02}-{:02}-{:02}.{:03}_2560x1440.png", n % 28 + 1, n % 24, n % 60, n % 59, n % 1000),
        taken: 1_790_000_000 + n as u64 * 37,
        world_id: format!("wrld_{:08x}-1111-2222-3333-444444444444", n % 300),
        world_name: format!("Made-up World {}", n % 300),
        instance: Some(format!("{}~private(usr_00000000-0000-0000-0000-{:012})~region(eu)", 10_000 + n % 900, n % 50)),
        people: (0..6).map(|p| format!("Invented Person {p}")).collect(),
        bytes: 4_000_000,
        dims: Some([2560, 1440]),
        duration_s: 0, thumb: None,
    }
}

/// The service at rest holds no index (it is in the store, sealed, on disk): what grows with the pictures is the store's
/// file, not memory. Measured: the heap kept by an index of 50 000 pictures and another device's 50 000, opened, written
/// and read, then at rest; and SQLite's own memory (its page cache is capped at 1 MB a store).
#[test]
fn fifty_thousand_pictures_at_rest() {
    let dir = tempfile::tempdir().unwrap();
    let n = 50_000u32;
    let heap0 = LIVE.load(Ordering::SeqCst);
    let found: Vec<(Entry, PathBuf)> = (0..n).map(|n| (entry(n), PathBuf::from(format!("C:/Users/Someone/Pictures/VRChat/2026-11/{n}.png")))).collect();
    let sql0 = Db::sqlite_memory();
    let db = Arc::new(Db::open(&dir.path().join("holder.db"), &[1; 32]).unwrap());
    let mut index = LocalIndex::open(db.clone());
    index.update(found).unwrap();
    let peer = [7u8; 32];
    let rdb = Arc::new(Db::open(&dir.path().join("reader.db"), &[2; 32]).unwrap());
    let mut store = RemoteStore::open(rdb.clone(), &[peer]);
    let t = std::time::Instant::now();
    loop {
        let ask = IndexAsk { max_bytes: MAX_PAGE, ..store.ask_for(&peer) };
        if !store.apply(&peer, index.page(&ask)).unwrap() {
            break;
        }
    }
    let took = t.elapsed();
    assert_eq!(store.entries_of(&peer), n as usize);
    let heap = LIVE.load(Ordering::SeqCst) - heap0;
    let sql = Db::sqlite_memory() - sql0;
    let disk: u64 = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.metadata().unwrap().len()).sum();
    println!(
        "MEASURE at rest, 50000 pictures here and 50000 of another device: heap {:.2} MB, SQLite {:.2} MB, on disk {:.1} MB; read whole from the store in {took:?}",
        heap as f64 / 1e6,
        sql as f64 / 1e6,
        disk as f64 / 1e6
    );
    assert!(heap as i64 + sql < 10_000_000, "under 10 MB for 50 000 pictures: {} + {}", heap, sql);
}

/// S03: "keep a copy of everything" over 50 000 pictures of another device: its whole plan in one pass over the store, then
/// taken item by item without listing anything again. Measured: the plan's time and size, and the time to take every item.
#[test]
fn a_mirror_of_fifty_thousand_plans_once() {
    let dir = tempfile::tempdir().unwrap();
    let n = 50_000u32;
    let found: Vec<(Entry, PathBuf)> = (0..n).map(|n| (entry(n), PathBuf::from(format!("C:/x/{n}.png")))).collect();
    let mut index = LocalIndex::open(Arc::new(Db::open(&dir.path().join("h.db"), &[1; 32]).unwrap()));
    index.update(found).unwrap();
    let peer = [7u8; 32];
    let mut store = RemoteStore::open(Arc::new(Db::open(&dir.path().join("r.db"), &[2; 32]).unwrap()), &[peer]);
    loop {
        let ask = IndexAsk { max_bytes: MAX_PAGE, ..store.ask_for(&peer) };
        if !store.apply(&peer, index.page(&ask)).unwrap() {
            break;
        }
    }
    let kept: std::collections::HashSet<[u8; 32]> = std::collections::HashSet::new();
    let t = std::time::Instant::now();
    let plan = store.missing(&|id| kept.contains(id));
    let planned = t.elapsed();
    assert_eq!(plan.len(), n as usize);
    let total = plan.iter().fold(0u64, |a, m| a.saturating_add(m.1));
    let t = std::time::Instant::now();
    let mut queue: std::collections::VecDeque<_> = plan.into_iter().collect();
    let mut left = total;
    while let Some((_, b)) = queue.pop_front() {
        left = left.saturating_sub(b);
    }
    assert_eq!(left, 0);
    println!("MEASURE mirror of 50000: planned in one pass in {planned:?}, every item taken in {:?}", t.elapsed());
}
