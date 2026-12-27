//! What the pictures across devices hold in memory at rest, measured with a counting allocator (Rust's heap) and SQLite's
//! own counter: this device's index of 20 000 pictures (with its paths) and another device's 20 000 kept here. The only test
//! of this file: the allocator counts the whole process.

use orbiters_test_disk as _;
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
/// file, not memory. The heap kept by an index of 20 000 pictures and another device's 20 000, opened, written and read, then
/// at rest; and SQLite's own memory (its page cache is capped at 1 MB a store). Either index held in memory would be some 14 MB.
#[test]
fn twenty_thousand_pictures_at_rest() {
    let dir = tempfile::tempdir().unwrap();
    let n = 20_000u32;
    let heap0 = LIVE.load(Ordering::SeqCst);
    let found: Vec<(Entry, PathBuf)> = (0..n).map(|n| (entry(n), PathBuf::from(format!("C:/Users/Someone/Pictures/VRChat/2026-11/{n}.png")))).collect();
    let sql0 = Db::sqlite_memory();
    let db = Arc::new(Db::open(&dir.path().join("holder.db"), &[1; 32]).unwrap());
    let mut index = LocalIndex::open(db.clone());
    index.update(found).unwrap();
    let peer = [7u8; 32];
    let rdb = Arc::new(Db::open(&dir.path().join("reader.db"), &[2; 32]).unwrap());
    let mut store = RemoteStore::open(rdb.clone(), &[peer]);
    loop {
        let ask = IndexAsk { max_bytes: MAX_PAGE, ..store.ask_for(&peer) };
        if !store.apply(&peer, index.page(&ask)).unwrap() {
            break;
        }
    }
    assert_eq!(store.entries_of(&peer), n as usize);
    let heap = LIVE.load(Ordering::SeqCst) - heap0;
    let sql = Db::sqlite_memory() - sql0;
    assert!(heap as i64 + sql < 10_000_000, "under 10 MB for 20 000 pictures: {} + {}", heap, sql);
}
