//! For tests alone: a test program that names this crate (`use orbiters_test_disk as _;`) does not force its files onto the disk.
//!
//! The app does it at each file it must not lose to a power cut, thousands of times in a run of the tests, and each waits for
//! the disk: 8 ms, a second when it is busy. The tests' folders are thrown away, and what one program wrote every other
//! reads all the same, also after the writer was killed. So here `FlushFileBuffers` answers that it is done, and `MoveFileExW`
//! moves without waiting. Whoever calls them, SQLite and Rust's own library included: the program's table of imported functions is
//! changed before `main`.
//!
//! Never in the app: it is a dev-dependency everywhere, and xtask's tests fail when it is anything else.
//! A test about what is on the disk holds [`really`]. `ORBITERS_TEST_REAL_FLUSH=1` leaves the whole program as the app is.
//! On other systems it does nothing.

use std::sync::atomic::{AtomicUsize, Ordering};

static REAL: AtomicUsize = AtomicUsize::new(0);
static SKIPPED: AtomicUsize = AtomicUsize::new(0);

/// While it lives, files are forced onto the disk as in the app (in the whole program: tests beside it only get slower).
#[must_use]
pub struct Really(());

pub fn really() -> Really {
    REAL.fetch_add(1, Ordering::SeqCst);
    Really(())
}

impl Drop for Really {
    fn drop(&mut self) {
        REAL.fetch_sub(1, Ordering::SeqCst);
    }
}

/// How many times this program did not wait for the disk so far.
pub fn skipped() -> usize {
    SKIPPED.load(Ordering::SeqCst)
}

#[cfg(all(windows, target_pointer_width = "64"))]
mod imports {
    use super::{Ordering, REAL, SKIPPED};
    use std::ffi::{c_void, CStr};
    use std::sync::atomic::AtomicPtr;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut u8;
        fn VirtualProtect(at: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32;
        fn GetEnvironmentVariableW(name: *const u16, into: *mut u16, size: u32) -> u32;
    }

    const PAGE_READWRITE: u32 = 4;
    const MOVEFILE_WRITE_THROUGH: u32 = 8;

    type Flush = unsafe extern "system" fn(*mut c_void) -> i32;
    type Move = unsafe extern "system" fn(*const u16, *const u16, u32) -> i32;
    static FLUSH: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static MOVE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    unsafe extern "system" fn flush(file: *mut c_void) -> i32 {
        if REAL.load(Ordering::SeqCst) == 0 {
            SKIPPED.fetch_add(1, Ordering::SeqCst);
            return 1;
        }
        // SAFETY: the system's own function, kept before this one took its place.
        unsafe { std::mem::transmute::<*mut c_void, Flush>(FLUSH.load(Ordering::SeqCst))(file) }
    }

    unsafe extern "system" fn move_file(from: *const u16, to: *const u16, how: u32) -> i32 {
        let real = REAL.load(Ordering::SeqCst) != 0;
        if !real && how & MOVEFILE_WRITE_THROUGH != 0 {
            SKIPPED.fetch_add(1, Ordering::SeqCst);
        }
        let how = if real { how } else { how & !MOVEFILE_WRITE_THROUGH };
        // SAFETY: as above.
        unsafe { std::mem::transmute::<*mut c_void, Move>(MOVE.load(Ordering::SeqCst))(from, to, how) }
    }

    /// Run by the C runtime before `main`: no other thread is there yet.
    extern "C" fn start() {
        const SWITCH: &[u8] = b"ORBITERS_TEST_REAL_FLUSH\0";
        let mut name = [0u16; SWITCH.len()];
        for (to, from) in name.iter_mut().zip(SWITCH) {
            *to = u16::from(*from);
        }
        // SAFETY: a name that ends in a zero; no buffer is asked for.
        if unsafe { GetEnvironmentVariableW(name.as_ptr(), std::ptr::null_mut(), 0) } != 0 {
            return;
        }
        // SAFETY: the program's own image as the loader mapped it, read where its headers say.
        unsafe {
            let base = GetModuleHandleW(std::ptr::null());
            let at = |rva: u32| base.add(rva as usize);
            let nt = at(at(0x3c).cast::<u32>().read_unaligned());
            // Signature and file header (24 bytes), then the 64-bit optional header, whose second directory (at 120) is the imports.
            let mut library = at(nt.add(24 + 120).cast::<u32>().read_unaligned());
            if library == base {
                return;
            }
            // Each library: where its names are, two fields not needed, its own name, where the functions' addresses are.
            loop {
                let field = |n: usize| library.cast::<u32>().add(n).read_unaligned();
                let (names, functions) = (field(0), field(4));
                if functions == 0 {
                    return;
                }
                let mut n = 0;
                while names != 0 {
                    let name = at(names).cast::<u64>().add(n).read_unaligned();
                    if name == 0 {
                        break;
                    }
                    // (the top bit: a number in place of a name; a name follows two bytes of hint)
                    if name >> 63 == 0 {
                        let (kept, ours) = match CStr::from_ptr(at(name as u32).add(2).cast()).to_bytes() {
                            b"FlushFileBuffers" => (&FLUSH, flush as *mut c_void),
                            b"MoveFileExW" => (&MOVE, move_file as *mut c_void),
                            _ => {
                                n += 1;
                                continue;
                            }
                        };
                        let slot = at(functions).cast::<*mut c_void>().add(n);
                        let mut was = 0;
                        if VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut was) != 0 {
                            kept.store(slot.read(), Ordering::SeqCst);
                            slot.write(ours);
                            VirtualProtect(slot.cast(), 8, was, &mut was);
                        }
                    }
                    n += 1;
                }
                library = library.add(20);
            }
        }
    }

    #[used]
    #[link_section = ".CRT$XCU"]
    static START: extern "C" fn() = start;
}

#[cfg(all(test, windows, target_pointer_width = "64"))]
mod tests {
    use super::*;

    /// One test: the count is the program's.
    #[test]
    fn a_file_is_not_forced_onto_the_disk_unless_a_test_asks_for_it() {
        let path = std::env::temp_dir().join(format!("orbiters-test-disk-{}", std::process::id()));
        let mut file = std::fs::File::create(&path).unwrap();
        std::io::Write::write_all(&mut file, b"here").unwrap();
        let sync = || file.sync_all().unwrap();
        if std::env::var_os("ORBITERS_TEST_REAL_FLUSH").is_none() {
            sync();
            assert_eq!(skipped(), 1);
        }
        let before = skipped();
        let real = really();
        sync();
        assert_eq!(skipped(), before);
        drop(real);
        assert_eq!(std::fs::read(&path).unwrap(), b"here");
        std::fs::remove_file(path).unwrap();
    }
}
