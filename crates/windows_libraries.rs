//! Which file a system library is taken from, for each of our programs that loads some at their first use (`/DELAYLOAD`, its build.rs).
//!
//! Windows looks beside the program first: a `dxgi.dll` somebody put in the app's folder (a tool that draws over games comes as one) was taken
//! instead of Windows' own, and no window of the app opened (batch 1329). A program includes this file as a module, and what it loads at first
//! use comes from Windows' own folder. (Not for the whole process, as the setup does it: SteamVR's and the graphics drivers' libraries in here
//! have places of their own. And no image load policy: every game started from here would have it too.)

use std::ffi::{c_char, c_void};

/// The head of the C runtime's `DelayLoadInfo`.
#[repr(C)]
pub struct Wanted {
    size: u32,
    descriptor: *const c_void,
    place: *const c_void,
    library: *const c_char,
}

/// What the C runtime's loader asks before it loads a library or finds a function of it.
#[no_mangle]
#[used]
#[allow(non_upper_case_globals)] // (its name for it)
pub static __pfnDliNotifyHook2: unsafe extern "system" fn(u32, *const Wanted) -> *mut c_void = from_windows;

unsafe extern "system" fn from_windows(asks: u32, wanted: *const Wanted) -> *mut c_void {
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExA(name: *const c_char, file: *mut c_void, flags: u32) -> *mut c_void;
    }
    const BEFORE_IT_LOADS: u32 = 1; // `dliNotePreLoadLibrary`
    const SYSTEM32: u32 = 0x800; // `LOAD_LIBRARY_SEARCH_SYSTEM32`
    if asks != BEFORE_IT_LOADS || wanted.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: the loader gives its own structure, whose library is a name with its end. (Nothing: it goes on in its own way.)
    unsafe { LoadLibraryExA((*wanted).library, std::ptr::null_mut(), SYSTEM32) }
}
