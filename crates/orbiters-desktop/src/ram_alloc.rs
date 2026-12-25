//! Counting + optional backtrace-attributing global allocator for `--ram-study`.
//!
//! Compiled ONLY on Windows with `--features ram-study` (never in normal or test builds).
//! - Default (`ORBITERS_RAM_TRACE` unset or `0`): lock-free atomic counters only (zero heap overhead).
//! - `ORBITERS_RAM_TRACE=1`: records live allocations >= `TRACE_MIN_BYTES` with 12-frame
//!   `RtlCaptureStackBackTrace` into a spinlock-guarded table whose own memory is excluded via `IN_HOOK`.

#![cfg(all(windows, feature = "ram-study", not(test)))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};

const FRAMES: usize = 12;
const TRACE_MIN_BYTES: usize = 256;

#[link(name = "kernel32")]
extern "system" {
    fn RtlCaptureStackBackTrace(
        frames_to_skip: u32,
        frames_to_capture: u32,
        backtrace: *mut *mut c_void,
        backtrace_hash: *mut u32,
    ) -> u16;
    fn GetEnvironmentVariableA(name: *const u8, buf: *mut u8, size: u32) -> u32;
}

/// 0 = uninitialized, 1 = counters only, 2 = full stack tracing.
static TRACE_MODE: AtomicU8 = AtomicU8::new(0);

static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static LIVE_COUNT: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);
static TOTAL_ALLOC_BYTES: AtomicU64 = AtomicU64::new(0);
static TOTAL_ALLOC_COUNT: AtomicU64 = AtomicU64::new(0);
static TRACKER_OVERHEAD_BYTES: AtomicUsize = AtomicUsize::new(0);

/// 6 size buckets: <256, 256..4K, 4K..64K, 64K..1M, 1M..8M, >=8M
static BUCKET_BYTES: [AtomicUsize; 6] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];
static BUCKET_COUNT: [AtomicUsize; 6] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];

thread_local! {
    static IN_HOOK: Cell<bool> = const { Cell::new(false) };
}

fn bucket_for(size: usize) -> usize {
    if size < 256 {
        0
    } else if size < 4 * 1024 {
        1
    } else if size < 64 * 1024 {
        2
    } else if size < 1024 * 1024 {
        3
    } else if size < 8 * 1024 * 1024 {
        4
    } else {
        5
    }
}

fn trace_enabled() -> bool {
    match TRACE_MODE.load(Ordering::Relaxed) {
        2 => true,
        1 => false,
        _ => {
            let mut buf = [0u8; 8];
            // SAFETY: null-terminated ASCII env var name and valid stack buffer.
            let len = unsafe { GetEnvironmentVariableA(b"ORBITERS_RAM_TRACE\0".as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
            let on = len > 0 && buf[0] != b'0' && buf[0] != 0;
            TRACE_MODE.store(if on { 2 } else { 1 }, Ordering::Relaxed);
            on
        }
    }
}

struct SpinLock {
    locked: AtomicBool,
}

impl SpinLock {
    const fn new() -> Self {
        Self { locked: AtomicBool::new(false) }
    }

    #[inline]
    fn acquire(&self) {
        while self.locked.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            while self.locked.load(Ordering::Relaxed) {
                std::hint::spin_loop();
            }
        }
    }

    #[inline]
    fn release(&self) {
        self.locked.store(false, Ordering::Release);
    }
}

struct Entry {
    size: usize,
    frames: [usize; FRAMES],
}

struct Tracker {
    live: HashMap<usize, Entry>,
    small_bytes: usize,
    small_count: usize,
}

static TRACK_LOCK: SpinLock = SpinLock::new();
static mut TRACKER: Option<Tracker> = None;

#[inline]
fn capture_frames() -> [usize; FRAMES] {
    let mut raw = [std::ptr::null_mut::<c_void>(); FRAMES];
    // Skip 2 frames: capture_frames + GlobalAlloc method.
    // SAFETY: valid buffer of `FRAMES` pointers.
    let n = unsafe { RtlCaptureStackBackTrace(2, FRAMES as u32, raw.as_mut_ptr(), std::ptr::null_mut()) } as usize;
    let mut out = [0usize; FRAMES];
    for i in 0..n.min(FRAMES) {
        out[i] = raw[i] as usize;
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HookOutcome {
    Ran,
    Reentered,
    Teardown,
}

fn with_hook(f: impl FnOnce()) -> HookOutcome {
    match IN_HOOK.try_with(|flag| {
        if flag.get() {
            return HookOutcome::Reentered;
        }
        flag.set(true);
        f();
        flag.set(false);
        HookOutcome::Ran
    }) {
        Ok(outcome) => outcome,
        Err(_) => HookOutcome::Teardown,
    }
}

fn note_alloc(ptr: *mut u8, size: usize) {
    if ptr.is_null() {
        return;
    }
    let live = LIVE_BYTES.fetch_add(size, Ordering::Relaxed) + size;
    LIVE_COUNT.fetch_add(1, Ordering::Relaxed);
    TOTAL_ALLOC_BYTES.fetch_add(size as u64, Ordering::Relaxed);
    TOTAL_ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
    let b = bucket_for(size);
    BUCKET_BYTES[b].fetch_add(size, Ordering::Relaxed);
    BUCKET_COUNT[b].fetch_add(1, Ordering::Relaxed);
    let mut peak = PEAK_BYTES.load(Ordering::Relaxed);
    while live > peak {
        match PEAK_BYTES.compare_exchange_weak(peak, live, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(cur) => peak = cur,
        }
    }
    if !trace_enabled() {
        return;
    }
    let frames = if size >= TRACE_MIN_BYTES { capture_frames() } else { [0; FRAMES] };
    TRACK_LOCK.acquire();
    // SAFETY: guarded by `TRACK_LOCK` and `IN_HOOK == true`.
    unsafe {
        let map = (&raw mut TRACKER).as_mut().unwrap().get_or_insert_with(|| Tracker {
            live: HashMap::with_capacity(65536),
            small_bytes: 0,
            small_count: 0,
        });
        if size >= TRACE_MIN_BYTES {
            map.live.insert(ptr as usize, Entry { size, frames });
        } else {
            map.small_bytes += size;
            map.small_count += 1;
        }
    }
    TRACK_LOCK.release();
}

fn note_dealloc(ptr: *mut u8, size: usize) {
    if ptr.is_null() {
        return;
    }
    LIVE_BYTES.fetch_sub(size, Ordering::Relaxed);
    LIVE_COUNT.fetch_sub(1, Ordering::Relaxed);
    let b = bucket_for(size);
    BUCKET_BYTES[b].fetch_sub(size, Ordering::Relaxed);
    BUCKET_COUNT[b].fetch_sub(1, Ordering::Relaxed);
    if !trace_enabled() {
        return;
    }
    TRACK_LOCK.acquire();
    // SAFETY: guarded by `TRACK_LOCK` and `IN_HOOK == true`.
    unsafe {
        if let Some(map) = (&raw mut TRACKER).as_mut().unwrap().as_mut() {
            if size >= TRACE_MIN_BYTES {
                map.live.remove(&(ptr as usize));
            } else {
                map.small_bytes = map.small_bytes.saturating_sub(size);
                map.small_count = map.small_count.saturating_sub(1);
            }
        }
    }
    TRACK_LOCK.release();
}

pub struct RamAlloc;

// SAFETY: forwards all allocations to `System`.
unsafe impl GlobalAlloc for RamAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if with_hook(|| note_alloc(ptr, layout.size())) == HookOutcome::Reentered && !ptr.is_null() {
            TRACKER_OVERHEAD_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if with_hook(|| note_alloc(ptr, layout.size())) == HookOutcome::Reentered && !ptr.is_null() {
            TRACKER_OVERHEAD_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if with_hook(|| note_dealloc(ptr, layout.size())) == HookOutcome::Reentered && !ptr.is_null() {
            TRACKER_OVERHEAD_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let old_size = layout.size();
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() {
            let outcome = with_hook(|| {
                note_dealloc(ptr, old_size);
                note_alloc(new_ptr, new_size);
            });
            if outcome == HookOutcome::Reentered {
                if new_size >= old_size {
                    TRACKER_OVERHEAD_BYTES.fetch_add(new_size - old_size, Ordering::Relaxed);
                } else {
                    TRACKER_OVERHEAD_BYTES.fetch_sub(old_size - new_size, Ordering::Relaxed);
                }
            }
        }
        new_ptr
    }
}

#[derive(Clone, Copy)]
struct StackRow {
    bytes: usize,
    count: usize,
    max_single: usize,
    frames: [usize; FRAMES],
}

impl Default for StackRow {
    fn default() -> Self {
        Self { bytes: 0, count: 0, max_single: 0, frames: [0; FRAMES] }
    }
}

/// An ordinary run's memory by owner, for the signed-in bench (scripts/signed-in-bench.py): every 15 s, what
/// [`snapshot_json`] counts and what `more` says go to `<ORBITERS_RAM_DUMP>/<role>.txt`, over the last. Nothing without that folder.
pub fn dump_every(role: &'static str, more: impl Fn() -> String + Send + 'static) {
    let Some(folder) = std::env::var_os("ORBITERS_RAM_DUMP") else { return };
    let path = std::path::PathBuf::from(folder).join(format!("{role}.txt"));
    let _ = std::thread::Builder::new().name("ram dump".into()).spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(15));
        let _ = std::fs::write(&path, format!("ram {}\n{}", snapshot_json(128), more()));
    });
}

/// Snapshot of live Rust allocator usage + top live stack callsites (when `ORBITERS_RAM_TRACE=1`).
pub fn snapshot_json(top_n: usize) -> serde_json::Value {
    let live_bytes = LIVE_BYTES.load(Ordering::Relaxed);
    let live_count = LIVE_COUNT.load(Ordering::Relaxed);
    let peak_bytes = PEAK_BYTES.load(Ordering::Relaxed);
    let total_alloc_bytes = TOTAL_ALLOC_BYTES.load(Ordering::Relaxed);
    let total_alloc_count = TOTAL_ALLOC_COUNT.load(Ordering::Relaxed);
    let tracker_overhead_bytes = TRACKER_OVERHEAD_BYTES.load(Ordering::Relaxed);
    let buckets = [
        ("<256B", BUCKET_BYTES[0].load(Ordering::Relaxed), BUCKET_COUNT[0].load(Ordering::Relaxed)),
        ("256B..4K", BUCKET_BYTES[1].load(Ordering::Relaxed), BUCKET_COUNT[1].load(Ordering::Relaxed)),
        ("4K..64K", BUCKET_BYTES[2].load(Ordering::Relaxed), BUCKET_COUNT[2].load(Ordering::Relaxed)),
        ("64K..1M", BUCKET_BYTES[3].load(Ordering::Relaxed), BUCKET_COUNT[3].load(Ordering::Relaxed)),
        ("1M..8M", BUCKET_BYTES[4].load(Ordering::Relaxed), BUCKET_COUNT[4].load(Ordering::Relaxed)),
        (">=8M", BUCKET_BYTES[5].load(Ordering::Relaxed), BUCKET_COUNT[5].load(Ordering::Relaxed)),
    ];
    let buckets_json: Vec<_> = buckets
        .iter()
        .map(|(label, bytes, count)| serde_json::json!({ "bucket": label, "bytes": bytes, "count": count }))
        .collect();

    if !trace_enabled() {
        return serde_json::json!({
            "trace": false,
            "live_bytes": live_bytes,
            "live_count": live_count,
            "peak_bytes": peak_bytes,
            "total_alloc_bytes": total_alloc_bytes,
            "total_alloc_count": total_alloc_count,
            "tracker_overhead_bytes": tracker_overhead_bytes,
            "buckets": buckets_json,
        });
    }

    // Copy top rows onto stack while IN_HOOK=true so temporary HashMap/Vec never contaminates LIVE_BYTES.
    const MAX_OUT: usize = 128;
    let take = top_n.min(MAX_OUT);
    let mut rows = [StackRow::default(); MAX_OUT];
    let mut out_len = 0usize;
    let mut tracked_bytes = 0usize;
    let mut tracked_count = 0usize;
    let mut small_bytes = 0usize;
    let mut small_count = 0usize;
    let mut unique_stacks = 0usize;

    let _ = with_hook(|| {
        TRACK_LOCK.acquire();
        // SAFETY: guarded by `TRACK_LOCK` and `IN_HOOK == true`.
        unsafe {
            if let Some(map) = (&raw const TRACKER).as_ref().unwrap().as_ref() {
                small_bytes = map.small_bytes;
                small_count = map.small_count;
                let mut agg: HashMap<[usize; FRAMES], (usize, usize, usize)> = HashMap::with_capacity(map.live.len().min(4096));
                for entry in map.live.values() {
                    tracked_bytes += entry.size;
                    tracked_count += 1;
                    let slot = agg.entry(entry.frames).or_insert((0, 0, 0));
                    slot.0 += entry.size;
                    slot.1 += 1;
                    slot.2 = slot.2.max(entry.size);
                }
                unique_stacks = agg.len();
                let mut sorted: Vec<([usize; FRAMES], usize, usize, usize)> =
                    agg.into_iter().map(|(f, (b, c, m))| (f, b, c, m)).collect();
                sorted.sort_by(|a, b| b.1.cmp(&a.1));
                for (i, (frames, bytes, count, max_single)) in sorted.into_iter().take(take).enumerate() {
                    rows[i] = StackRow { bytes, count, max_single, frames };
                    out_len = i + 1;
                }
            }
        }
        TRACK_LOCK.release();
    });

    // SAFETY: plain query for main module base address.
    let module_base = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None).map_or(0usize, |h| h.0 as usize) };

    let top_stacks: Vec<_> = rows[..out_len]
        .iter()
        .map(|r| {
            let rvas: Vec<u64> = r
                .frames
                .iter()
                .copied()
                .take_while(|&a| a != 0)
                .map(|a| a as u64)
                .collect();
            serde_json::json!({
                "bytes": r.bytes,
                "count": r.count,
                "max_single": r.max_single,
                "addrs": rvas,
            })
        })
        .collect();

    serde_json::json!({
        "trace": true,
        "module_base": module_base,
        "live_bytes": live_bytes,
        "live_count": live_count,
        "peak_bytes": peak_bytes,
        "total_alloc_bytes": total_alloc_bytes,
        "total_alloc_count": total_alloc_count,
        "tracker_overhead_bytes": tracker_overhead_bytes,
        "tracked_bytes": tracked_bytes,
        "tracked_count": tracked_count,
        "small_bytes": small_bytes,
        "small_count": small_count,
        "unique_stacks": unique_stacks,
        "buckets": buckets_json,
        "top_stacks": top_stacks,
    })
}
