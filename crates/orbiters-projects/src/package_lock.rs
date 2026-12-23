//! One nonblocking cross-process lock per project. Package plans may span
//! awaits, so ownership follows an open handle, not a thread or a runtime.
use std::{fs::File, io, path::Path};

#[cfg(unix)]
pub fn acquire(project: &Path) -> io::Result<File> {
    let f = File::open(project)?;
    f.try_lock().map_err(io::Error::from)?;
    Ok(f)
}

#[cfg(windows)]
pub fn acquire(project: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT};
    let id = crate::owned::id_of(project)?;
    let path = std::env::temp_dir().join(format!("orbiters-packages-{}-{}.lock", id.volume, id.index));
    File::options().write(true).create_new(true).share_mode(0).custom_flags((FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT).0).open(path)
}
