//! The program read ahead of itself on a computer that waits for its disk (batch 1277). Windows brings a program's pages in as they are
//! first run, a few at a time: with the program no longer in memory and a disk that turns, the first page of the window alone was some
//! thousand reads one after the other (production 59772, 59812: 12 and 17 s, 0.1 s of them work). A start whose first steps wait has the
//! whole program read once, in its order, beside what it does. A start that does not wait is left alone.

use crate::app_log::OrLog as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static BEGUN: AtomicBool = AtomicBool::new(false);
/// A step that takes this long and hardly works waits (a whole start is a fifth of a second to half a one).
const WAITS: Duration = Duration::from_millis(150);

/// A step of the start took `took`, `worked` of it at work.
pub(crate) fn after_a_step(took: Duration, worked: Option<Duration>) {
    if took < WAITS || worked.is_some_and(|w| w * 3 > took) || BEGUN.swap(true, Ordering::Relaxed) || cfg!(test) {
        return;
    }
    // A development build's measure of a start without it.
    if cfg!(debug_assertions) && std::env::var_os("ORBITERS_NO_READ_AHEAD").is_some() {
        return;
    }
    std::thread::Builder::new().name("read-ahead".into()).spawn(read).or_log("a thread could not be started"); // i18n: not shown (the log)
}

/// This program's pages as Windows has them mapped: where, and how many bytes.
#[cfg(windows)]
fn program() -> Option<(usize, usize)> {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    // SAFETY: the program's own header, which stays mapped for its life: "MZ", the offset of "PE" at 0x3C, the image's size 0x50 after it.
    unsafe {
        let base = GetModuleHandleW(None).ok()?.0 as usize;
        let word = |at: usize| ((base + at) as *const u32).read_unaligned();
        let pe = word(0x3C) as usize;
        (word(0) & 0xFFFF == 0x5A4D && word(pe) == 0x4550).then(|| (base, word(pe + 0x50) as usize))
    }
}

/// Reads the program into the memory Windows has free (none of it counts as the process's).
#[cfg(windows)]
fn read() {
    use windows::Win32::System::Memory::{PrefetchVirtualMemory, WIN32_MEMORY_RANGE_ENTRY};
    use windows::Win32::System::Threading::GetCurrentProcess;
    /// So much at a time: what the start itself asks for meanwhile comes in between.
    const PART: usize = 4 << 20;
    let Some((base, size)) = program() else { return };
    let begun = std::time::Instant::now();
    for at in (0..size).step_by(PART) {
        let part = WIN32_MEMORY_RANGE_ENTRY { VirtualAddress: (base + at) as *mut _, NumberOfBytes: PART.min(size - at) };
        // SAFETY: a range of this process's own mapped program; it is only read.
        if unsafe { PrefetchVirtualMemory(GetCurrentProcess(), &[part], 0) }.is_err() {
            break;
        }
    }
    crate::log_info!("start: the disk is waited for; the program was read ahead in {ms} ms", ms = begun.elapsed().as_millis() as u64); // i18n: not shown (the log)
}

#[cfg(not(windows))]
fn read() {}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn the_program_is_found_and_read() {
        let (base, size) = super::program().unwrap();
        let here = super::program as usize;
        assert!(size > 1 << 20 && (base..base + size).contains(&here), "{base:x} {size}");
        super::read();
    }
}
