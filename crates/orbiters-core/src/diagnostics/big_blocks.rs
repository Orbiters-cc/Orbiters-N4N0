//! The big blocks of memory this program holds now, and the place in it each was asked at: which answers "what are those
//! 200 MB" on a person's own computer from the log alone (2026-12-26: a window left alone held 200 MB where the bench's held
//! 60). Only blocks of [`BIG`] or more are looked at, so the allocator's common way costs one comparison. A place is a
//! number: how far into the program's file it is, which that version's symbols turn into a name. Nothing of what a block holds.

use std::sync::atomic::{AtomicUsize, Ordering};

/// What counts as big.
pub(super) const BIG: usize = 2 << 20;
const ROWS: usize = 128;
/// Callers kept of each: enough to come out of the standard library's own.
const CALLERS: usize = 14;

struct Row {
    /// Where the block is; 0: a free row, 1: one being written.
    at: AtomicUsize,
    size: AtomicUsize,
    callers: [AtomicUsize; CALLERS],
}

static HELD: [Row; ROWS] = [const { Row { at: AtomicUsize::new(0), size: AtomicUsize::new(0), callers: [const { AtomicUsize::new(0) }; CALLERS] } }; ROWS];

#[link(name = "kernel32")]
extern "system" {
    fn RtlCaptureStackBackTrace(skip: u32, count: u32, frames: *mut *mut std::ffi::c_void, hash: *mut u32) -> u16;
    fn GetModuleHandleW(name: *const u16) -> *mut std::ffi::c_void;
    fn RtlPcToFileHeader(place: *const std::ffi::c_void, start: *mut *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

/// Most of the program's own callers said of a panic.
const OF_A_PANIC: usize = 40;

/// Who called this, the nearest first: the program's own code only, each from the program's start, as that version's symbols name it.
pub(crate) fn callers() -> Vec<usize> {
    // (As many as Windows gives at once.)
    let mut frames = [std::ptr::null_mut(); 62];
    // SAFETY: a list of ours, as long as said; then this program's own start, and that of whatever program or library each place is in.
    unsafe {
        let seen = RtlCaptureStackBackTrace(0, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut()) as usize;
        let start = GetModuleHandleW(std::ptr::null());
        let ours = |place: &&*mut std::ffi::c_void| RtlPcToFileHeader(**place, &mut std::ptr::null_mut()) == start;
        frames[..seen].iter().filter(ours).map(|place| *place as usize - start as usize).take(OF_A_PANIC).collect()
    }
}

/// A big block was given. Allocates nothing; with no row free it is left out.
#[cold]
pub(super) fn given(block: *mut u8, size: usize) {
    let mut frames = [std::ptr::null_mut(); CALLERS];
    // SAFETY: a list of ours, as long as said.
    let seen = unsafe { RtlCaptureStackBackTrace(1, CALLERS as u32, frames.as_mut_ptr(), std::ptr::null_mut()) } as usize;
    for row in &HELD {
        if row.at.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_ok() {
            row.size.store(size, Ordering::Relaxed);
            for (i, caller) in row.callers.iter().enumerate() {
                caller.store(if i < seen { frames[i] as usize } else { 0 }, Ordering::Relaxed);
            }
            row.at.store(block as usize, Ordering::Release);
            return;
        }
    }
}

/// A big block goes back: to be said before it does, as another thread may be given the same place at once.
#[cold]
pub(super) fn gone(block: *mut u8) {
    for row in &HELD {
        if row.at.compare_exchange(block as usize, 0, Ordering::AcqRel, Ordering::Relaxed).is_ok() {
            return;
        }
    }
}

/// One place's blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub bytes: usize,
    pub blocks: usize,
    /// The program's own callers, the nearest first, from its start in memory.
    pub callers: Vec<usize>,
}

/// The big blocks held now, by the place that asked for them, the most memory first.
pub fn held() -> Vec<Held> {
    // SAFETY: asks for this program's own start.
    let start = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    let mut out: Vec<Held> = Vec::new();
    for row in &HELD {
        let at = row.at.load(Ordering::Acquire);
        if at <= 1 {
            continue;
        }
        let bytes = row.size.load(Ordering::Relaxed);
        let callers: Vec<usize> = row.callers.iter().map(|c| c.load(Ordering::Relaxed)).filter(|&c| c > start && c - start < 1 << 30).map(|c| c - start).collect();
        if row.at.load(Ordering::Acquire) != at {
            continue; // Gone meanwhile.
        }
        match out.iter_mut().find(|h| h.callers == callers) {
            Some(same) => {
                same.bytes += bytes;
                same.blocks += 1;
            }
            None => out.push(Held { bytes, blocks: 1, callers }),
        }
    }
    out.sort_by_key(|h| std::cmp::Reverse(h.bytes));
    out
}

/// For a line of the log: sizes and places, which are numbers of the program's own.
pub struct Line(pub Vec<Held>);

impl std::fmt::Display for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, h) in self.0.iter().enumerate() {
            write!(f, "{}{} x {:.1} MB at", if i == 0 { "" } else { "; " }, h.blocks, h.bytes as f64 / h.blocks as f64 / 1048576.0)?; // i18n: not shown (the log)
            for c in &h.callers {
                write!(f, " {c:x}")?;
            }
        }
        Ok(())
    }
}

impl crate::app_log::Plain for Line {
    fn plain(&self) -> String {
        self.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_big_block_is_known_while_it_is_held() {
        // Not this program's allocator in a test: told as the allocator tells it.
        let block = 0x7654_3210_0000usize as *mut u8;
        let mine = |size: usize| held().into_iter().find(|h| h.bytes == size);
        given(block, BIG + 12_345);
        let seen = mine(BIG + 12_345).expect("held");
        assert_eq!(seen.blocks, 1);
        assert!(!seen.callers.is_empty(), "who asked is known");
        let line = Line(vec![seen]).to_string();
        assert!(line.starts_with("1 x 2.0 MB at "), "{line}");
        gone(block);
        assert_eq!(mine(BIG + 12_345), None);
        gone(block); // Never told of: nothing happens.
    }
}
