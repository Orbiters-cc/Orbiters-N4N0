//! Process-local breadcrumbs for the overlay watchdog. No video, URLs, poses or thread names.
//! Samples never take a lock owned by the thread being diagnosed.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u32)]
pub enum Work {
    Submit,
    Upload,
    Capture,
    Decode,
    GpuMap,
    FrameSync,
}

static ACTIVE: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
static ACCEPTED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

pub struct Active(Option<&'static AtomicU64>);

impl Drop for Active {
    fn drop(&mut self) {
        if let Some(slot) = self.0 {
            slot.store(0, Relaxed);
        }
    }
}

/// A nested operation (such as a decoder waiting on Map) retains both labels with the same thread id.
#[must_use]
pub fn doing(work: Work) -> Active {
    // SAFETY: the OS id of the calling thread, no handles or pointers.
    #[cfg(windows)]
    let tid = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
    #[cfg(not(windows))]
    let tid = 0u32;
    let mark = ((work as u64 + 1) << 32) | u64::from(tid);
    Active(ACTIVE.iter().find(|slot| slot.compare_exchange(0, mark, Relaxed, Relaxed).is_ok()))
}

pub fn submit<T>(call: impl FnOnce() -> Result<(), T>) -> Result<(), T> {
    let _active = doing(Work::Submit);
    let result = call();
    let count = if result.is_ok() { &ACCEPTED } else { &REFUSED };
    count.fetch_add(1, Relaxed);
    result
}

pub fn counts() -> (u64, u64) {
    (ACCEPTED.load(Relaxed), REFUSED.load(Relaxed))
}

pub fn active() -> impl Iterator<Item = (u32, Work)> {
    const WORK: [Work; 6] = [Work::Submit, Work::Upload, Work::Capture, Work::Decode, Work::GpuMap, Work::FrameSync];
    ACTIVE.iter().filter_map(|slot| {
        let value = slot.load(Relaxed);
        Some((value as u32, *WORK.get(((value >> 32) as usize).checked_sub(1)?)?))
    })
}
