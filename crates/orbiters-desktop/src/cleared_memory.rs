//! The block a graphics driver clears for itself and does not use, given back to the computer.
//!
//! A driver may clear a large block when a program gets its first graphics queue, and then hardly touch it: 16 to 18 MB
//! with NVIDIA's (measured on an RTX 4080 on 2026-12-25; after 200 more command lists 4 KB of it had come back). Nothing
//! asked of D3D12 avoids it. Windows itself drops such pages when memory runs short; [`after_a_new_device`] has it do so
//! once the device is up. A page of zeros goes back to the computer at once and is written nowhere: whoever touches it
//! again gets it cleared as it was, without a disk read. The program's commit (what it may use) stays the same.
//!
//! Only the zeros of such a block: one piece with [`CLEARED`] bytes of them or more in memory, at least half of the piece
//! (the driver may keep something it does use beside them: 8 MB in a window with a video). No driver is asked for by name;
//! where there is no such block, nothing happens. Never memory that holds something: letting that go would lower Task
//! Manager's figure for a moment and give the computer nothing (measured too: of 400 MB of zeros let go, 380 were free at
//! once; of 400 MB with something in them, none).

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// How long after the last new device the one look is: what the driver sets up with it is over by then.
const SET_UP_FOR: Duration = Duration::from_secs(4);
/// How many zeros a block has at least, and what is let go of at a time.
#[cfg(windows)]
const CLEARED: usize = 8 << 20;
#[cfg(windows)]
const PAGE: usize = 4096;
#[cfg(windows)]
const PART: usize = 16 * PAGE;

/// The devices made since the thread that waits began; 0: none waits.
static MADE: AtomicU32 = AtomicU32::new(0);

/// To be called once a graphics device was made (the window's, a view's, a video's): one look, [`SET_UP_FOR`] later, on a
/// thread of its own that then ends. Costs its caller nothing.
pub(crate) fn after_a_new_device() {
    if !cfg!(windows) || MADE.fetch_add(1, Ordering::AcqRel) > 0 {
        return;
    }
    let started = std::thread::Builder::new().name("cleared memory".into()).spawn(|| { // i18n: not shown (a thread's name)
        crate::threads::lower_priority();
        loop {
            let made = MADE.load(Ordering::Acquire);
            std::thread::sleep(SET_UP_FOR);
            if MADE.load(Ordering::Acquire) != made {
                continue; // Another one meanwhile: one look for both, once that one is up.
            }
            #[cfg(all(test, windows))]
            let _alone = tests::alone();
            #[cfg(windows)]
            let_go(0..usize::MAX);
            if MADE.compare_exchange(made, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                return;
            }
        }
    });
    if started.is_err() {
        MADE.store(0, Ordering::Release);
    }
}

/// Lets go of the zeros of each cleared, unused block in `within` (see the module), and says how many bytes that was.
/// Plain memory of this program only: not what a graphics card reads, nor a page someone locked. What another thread
/// writes meanwhile is kept: a page let go keeps what it holds, this only takes it out of the working set.
#[cfg(windows)]
fn let_go(within: std::ops::Range<usize>) -> usize {
    use std::ffi::c_void;
    use windows::Win32::System::Memory::{VirtualQuery, VirtualUnlock, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_PRIVATE, PAGE_READWRITE};

    let mut read = vec![0u64; PART / 8];
    let mut gone = 0;
    let mut at = within.start;
    while at < within.end {
        let mut piece = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: only asks about an address of this process; the answer's size is as said.
        if unsafe { VirtualQuery(Some(at as *const c_void), &mut piece, size_of_val(&piece)) } == 0 {
            break; // Above the last address a program has.
        }
        let base = piece.BaseAddress as usize;
        at = base + piece.RegionSize;
        let one_piece = piece.AllocationBase == piece.BaseAddress && piece.RegionSize >= CLEARED;
        if !one_piece || piece.State != MEM_COMMIT || piece.Type != MEM_PRIVATE || piece.Protect != PAGE_READWRITE {
            continue;
        }
        // Looked at whole first: a block in use, with zeros here and there, is left alone.
        let cleared: Vec<usize> = (0..piece.RegionSize / PART).map(|i| base + i * PART).filter(|&part| is_cleared(part, &mut read)).collect();
        if (cleared.len() * PART) < CLEARED.max(piece.RegionSize / 2) {
            continue;
        }
        for part in cleared {
            // Again, at this moment.
            if is_cleared(part, &mut read) {
                // SAFETY: takes the pages out of the working set and changes nothing they hold (documented for pages that are
                // not locked, as these are not: the call then answers "not locked", which is no failure here).
                let _ = unsafe { VirtualUnlock(part as *const c_void, PART) };
                gone += PART;
            }
        }
    }
    gone
}

/// Whether the [`PART`] bytes at `part` are in memory, this program's alone, locked by nobody and all zeros.
#[cfg(windows)]
fn is_cleared(part: usize, read: &mut [u64]) -> bool {
    use std::ffi::c_void;
    /// PSAPI_WORKING_SET_EX_INFORMATION, and its flags: in memory; shared, locked or a large page.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Page {
        at: usize,
        flags: usize,
    }
    const PRESENT: usize = 1;
    const NOT_OURS: usize = 1 << 15 | 1 << 22 | 1 << 23;
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32QueryWorkingSetEx(process: *mut c_void, pages: *mut Page, bytes: u32) -> i32;
        fn ReadProcessMemory(process: *mut c_void, at: *const c_void, to: *mut c_void, bytes: usize, read: *mut usize) -> i32;
    }
    assert_eq!(size_of_val(read), PART);
    let mut pages: [Page; PART / PAGE] = std::array::from_fn(|i| Page { at: part + i * PAGE, flags: 0 });
    // SAFETY: the list is as long as said; only asks about pages.
    let known = unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), pages.as_mut_ptr(), size_of_val(&pages) as u32) } != 0;
    if !known || pages.iter().any(|p| p.flags & PRESENT == 0 || p.flags & NOT_OURS != 0) {
        return false;
    }
    // SAFETY: `read` has room for a part (asserted). Through the system, not by a pointer: whoever owns the block may free
    // it meanwhile, and this then fails instead of ending the program.
    let done = unsafe { ReadProcessMemory(GetCurrentProcess(), part as *const c_void, read.as_mut_ptr().cast(), PART, std::ptr::null_mut()) } != 0;
    done && read.iter().all(|&word| word == 0)
}

#[cfg(all(test, windows))]
mod tests {
    use super::{let_go, PART};
    use orbiters_core::locks::Locked;
    use std::ffi::c_void;
    use windows::Win32::System::Memory::{VirtualAlloc, VirtualFree, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE};

    const MB: usize = 1 << 20;

    /// One look at a time: one through the whole program (another test's graphics device asks for it too) lets go of the
    /// blocks these tests count.
    pub(super) fn alone() -> std::sync::MutexGuard<'static, ()> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        ONE.locked()
    }

    /// Memory of a test's own, in one piece, freed at its end.
    struct Piece(*mut u8, usize);
    // SAFETY: a plain address; the tests write through it one byte at a time, as volatile writes.
    unsafe impl Sync for Piece {}
    impl Piece {
        fn new(bytes: usize) -> Self {
            // SAFETY: new memory, freed when dropped.
            let at = unsafe { VirtualAlloc(None, bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as *mut u8;
            assert!(!at.is_null());
            Self(at, bytes)
        }
        fn cleared(bytes: usize) -> Self {
            let piece = Self::new(bytes);
            // SAFETY: within the piece.
            unsafe { std::ptr::write_bytes(piece.0, 0, bytes) };
            piece
        }
        fn put(&self, at: usize, value: u8) {
            assert!(at < self.1);
            // SAFETY: within the piece (asserted).
            unsafe { self.0.add(at).write_volatile(value) }
        }
        fn get(&self, at: usize) -> u8 {
            assert!(at < self.1);
            // SAFETY: within the piece (asserted).
            unsafe { self.0.add(at).read_volatile() }
        }
        fn let_go(&self) -> usize {
            let_go(self.0 as usize..self.0 as usize + self.1)
        }
    }
    impl Drop for Piece {
        fn drop(&mut self) {
            // SAFETY: what `new` got, once.
            let _ = unsafe { VirtualFree(self.0 as *mut c_void, 0, MEM_RELEASE) };
        }
    }

    #[test]
    fn a_cleared_block_nobody_uses_is_let_go_and_what_it_holds_stays() {
        let _alone = alone();
        let block = Piece::cleared(16 * MB);
        block.put(MB + 5000, 7);
        assert_eq!(block.let_go(), 16 * MB - PART);
        assert_eq!(block.let_go(), 0, "it has not come back by itself");
        assert_eq!((block.get(MB + 5000), block.get(3 * MB)), (7, 0));
        block.put(3 * MB, 9);
        assert_eq!(block.get(3 * MB), 9);
    }

    #[test]
    fn what_is_used_beside_the_zeros_is_left_alone() {
        let _alone = alone();
        let block = Piece::cleared(24 * MB);
        for page in (16 * MB..24 * MB).step_by(4096) {
            block.put(page, 5);
        }
        assert_eq!(block.let_go(), 16 * MB);
        assert!((16 * MB..24 * MB).step_by(4096).all(|page| block.get(page) == 5));
    }

    #[test]
    fn a_block_in_use_a_small_one_and_one_never_touched_are_left_alone() {
        let _alone = alone();
        let used = Piece::cleared(24 * MB);
        for part in (0..24 * MB).step_by(PART).filter(|part| part / PART % 5 < 3) {
            used.put(part, 1);
        }
        assert_eq!(used.let_go(), 0, "more than half of it holds something");
        assert_eq!(Piece::cleared(4 * MB).let_go(), 0, "small");
        assert_eq!(Piece::new(16 * MB).let_go(), 0, "never touched: not in memory");
    }

    #[test]
    fn nothing_written_meanwhile_is_lost() {
        let _alone = alone();
        let block = Piece::cleared(16 * MB);
        std::thread::scope(|s| {
            // A writer that goes through the block from its end, a page at a time, while it is let go of over and over.
            let writer = s.spawn(|| (0..16 * MB).step_by(4096).rev().for_each(|at| block.put(at + 11, (at >> 12) as u8 | 1)));
            while !writer.is_finished() {
                block.let_go();
            }
        });
        for at in (0..16 * MB).step_by(4096) {
            assert_eq!(block.get(at + 11), (at >> 12) as u8 | 1, "at {at}");
        }
    }

    #[test]
    fn a_whole_program_is_looked_through_without_harm() {
        let _alone = alone();
        let_go(0..usize::MAX);
    }
}
