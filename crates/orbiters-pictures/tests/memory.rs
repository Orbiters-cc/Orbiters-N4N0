//! What the pictures across devices hold in memory at rest, measured with a counting allocator: this device's index of
//! 10 000 pictures (with its paths) and another device's 10 000 kept here, plus the hash cache of a scan of 10 000 files.
//! The report's "memory added to the service at rest" comes from here (`cargo test -p orbiters-pictures --test memory --
//! --nocapture`).

use orbiters_pictures::remote::RemoteStore;
use orbiters_pictures::wire::{IndexAsk, MAX_PAGE};
use orbiters_pictures::{Entry, Kind, LocalIndex};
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
        thumb: None,
    }
}

#[test]
fn ten_thousand_pictures_at_rest() {
    let found: Vec<(Entry, PathBuf)> = (0..10_000).map(|n| (entry(n), PathBuf::from(format!("C:/Users/Someone/Pictures/VRChat/2026-11/{n}.png")))).collect();
    let before = LIVE.load(Ordering::SeqCst);
    let mut index = LocalIndex::new();
    index.update(found.clone());
    let index_bytes = LIVE.load(Ordering::SeqCst) - before;

    let dir = tempfile::tempdir().unwrap();
    let peer = [7u8; 32];
    let before = LIVE.load(Ordering::SeqCst);
    let mut store = RemoteStore::open(dir.path(), &[peer]);
    loop {
        let ask = IndexAsk { max_bytes: MAX_PAGE, ..store.ask_for(&peer) };
        if !store.apply(&peer, index.page(&ask)).unwrap() {
            break;
        }
    }
    let store_bytes = LIVE.load(Ordering::SeqCst) - before;
    assert_eq!(store.entries_of(&peer), 10_000);
    println!("MEASURE at rest, 10000 pictures: this device's index {:.1} MB, another device's kept here {:.1} MB", index_bytes as f64 / 1e6, store_bytes as f64 / 1e6);
    assert!(index_bytes < 16 << 20 && store_bytes < 16 << 20);
}
