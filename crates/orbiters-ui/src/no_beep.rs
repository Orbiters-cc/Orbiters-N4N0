//! Windows plays its warning sound with every message box, whichever desktop it is on: a test's, on one nobody sees, may be heard by whoever
//! sits at the computer. Development builds only; no product setting.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static HELD: AtomicUsize = AtomicUsize::new(0);

/// How many sounds were held back so far.
pub fn held() -> usize {
    HELD.load(Ordering::Relaxed)
}

#[cfg(all(debug_assertions, target_arch = "x86_64"))]
unsafe extern "system" fn nothing(_: u32) -> i32 {
    HELD.fetch_add(1, Ordering::Relaxed);
    1
}

/// From now on this process's message boxes make no sound: the one call to Windows' core all of them go through answers here. Whether that is
/// so; where it is not, no box is to be opened.
pub fn silence() -> bool {
    static SILENT: OnceLock<bool> = OnceLock::new();
    *SILENT.get_or_init(|| replace().is_some())
}

/// (No build people run has any of this.)
#[cfg(not(all(debug_assertions, target_arch = "x86_64")))]
fn replace() -> Option<()> {
    None
}

#[cfg(all(debug_assertions, target_arch = "x86_64"))]
fn replace() -> Option<()> {
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::System::Memory::{VirtualProtect, PAGE_EXECUTE_READWRITE};
    // mov rax, <nothing>; jmp rax
    let mut code = [0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xE0];
    code[2..10].copy_from_slice(&(nothing as unsafe extern "system" fn(u32) -> i32 as usize).to_le_bytes());
    // SAFETY: the start of a function of this process's own copy of the library (a stub of 32 bytes), written before anything here opens a
    // box; what replaces it takes and gives the same.
    unsafe {
        let at = GetProcAddress(GetModuleHandleW(w!("win32u.dll")).ok()?, s!("NtUserMessageBeep"))? as *mut u8;
        let mut before = Default::default();
        VirtualProtect(at.cast(), code.len(), PAGE_EXECUTE_READWRITE, &mut before).ok()?;
        std::ptr::copy_nonoverlapping(code.as_ptr(), at, code.len());
        VirtualProtect(at.cast(), code.len(), before, &mut before).ok()
    }
}
