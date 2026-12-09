//! SQLite can request READWRITE | CREATE on a WAL even for a mode=ro connection. Keep its
//! native file locking and WAL snapshots, but never let it create, modify or delete source files.
use rusqlite::ffi;
use std::ffi::{c_char, c_int, CStr};
use std::sync::OnceLock;

const NAME: &CStr = c"orbiters-vrcx-reader";
#[cfg(windows)]
const NATIVE: &CStr = c"win32";
#[cfg(not(windows))]
const NATIVE: &CStr = c"unix";

pub(super) fn name() -> Option<&'static CStr> {
    static READY: OnceLock<bool> = OnceLock::new();
    // Both native VFS implementations are built into our bundled SQLite for the life of the
    // process. Register a separately named, non-default copy. Only these connections select it.
    READY.get_or_init(|| unsafe {
        let native = ffi::sqlite3_vfs_find(NATIVE.as_ptr());
        if native.is_null() || (*native).xOpen.is_none() {
            return false;
        }
        let mut reader = Box::new(*native);
        reader.zName = NAME.as_ptr();
        reader.pNext = std::ptr::null_mut();
        reader.xOpen = Some(open);
        reader.xDelete = Some(refuse_delete);
        if ffi::sqlite3_vfs_register(reader.as_mut(), 0) != ffi::SQLITE_OK {
            return false;
        }
        Box::leak(reader); // SQLite retains the descriptor; the registration is process-wide.
        true
    }).then_some(NAME)
}

unsafe extern "C" fn open(
    _: *mut ffi::sqlite3_vfs, name: ffi::sqlite3_filename, file: *mut ffi::sqlite3_file,
    mut flags: c_int, actual: *mut c_int,
) -> c_int {
    // An unnamed file is SQLite's private scratch space for a query. Everything on a named
    // path must exist already and the OS handle must only permit reading.
    if !name.is_null() {
        flags &= !(ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE | ffi::SQLITE_OPEN_EXCLUSIVE | ffi::SQLITE_OPEN_DELETEONCLOSE);
        flags |= ffi::SQLITE_OPEN_READONLY;
    }
    // SQLite supplied the filename, storage and output arguments for this native VFS (our
    // descriptor has the same szOsFile). Its xOpen initializes the output even on error.
    let native = ffi::sqlite3_vfs_find(NATIVE.as_ptr());
    ((*native).xOpen.unwrap())(native, name, file, flags, actual)
}

unsafe extern "C" fn refuse_delete(_: *mut ffi::sqlite3_vfs, _: *const c_char, _: c_int) -> c_int {
    ffi::SQLITE_READONLY
}
