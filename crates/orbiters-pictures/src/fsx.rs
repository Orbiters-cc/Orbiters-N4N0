//! Files written whole: a crash leaves the old file or the new one, never half of one.

use std::io::Write;
use std::path::Path;

/// Writes `bytes` to a temporary file beside `file`, flushes it to the disk, then renames it over `file`.
pub fn write_atomic(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, file).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// A symbolic link, or on Windows any reparse point (a junction): never followed by anything here.
pub fn is_link(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return false };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

/// The BLAKE3 hash of a file's bytes.
pub fn hash_file(path: &Path) -> std::io::Result<crate::Id> {
    let mut h = blake3::Hasher::new();
    h.update_reader(std::fs::File::open(path)?)?;
    Ok(*h.finalize().as_bytes())
}

/// When a file was last changed, in nanoseconds (0 when the system does not say): part of the hash cache's key.
pub fn mtime_ns(meta: &std::fs::Metadata) -> u128 {
    meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
}

/// Bytes read or written between two looks at `stop` (well under 100 ms on any disk).
const CHUNK: usize = 1 << 20;

/// The BLAKE3 hash of what `reader` gives, looking at `stop` between chunks: `None` when stopped (review B09).
pub fn hash_reader_stop(mut reader: impl std::io::Read, stop: &dyn Fn() -> bool) -> std::io::Result<Option<crate::Id>> {
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        if stop() {
            return Ok(None);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(Some(*h.finalize().as_bytes()));
        }
        h.update(&buf[..n]);
    }
}

/// [`hash_file`], looking at `stop` between chunks.
pub fn hash_file_stop(path: &Path, stop: &dyn Fn() -> bool) -> std::io::Result<Option<crate::Id>> {
    hash_reader_stop(std::fs::File::open(path)?, stop)
}

/// Copies `src` into `dst`, a file made new (never over one), looking at `stop` between chunks: on a stop or an error
/// what was written goes (it was made by this call). Whether it finished.
pub fn copy_new_stop(src: &Path, dst: &Path, stop: &dyn Fn() -> bool) -> std::io::Result<bool> {
    copy_new(src, dst, stop, true)
}

/// For private staging only. The caller must flush the verified files before
/// committing its journal. This avoids flushing locally reused files twice.
pub fn copy_new_staged(src: &Path, dst: &Path, stop: &dyn Fn() -> bool) -> std::io::Result<bool> {
    copy_new(src, dst, stop, false)
}

fn copy_new(src: &Path, dst: &Path, stop: &dyn Fn() -> bool, flush: bool) -> std::io::Result<bool> {
    use std::io::{Read, Write};
    let mut input = std::fs::File::open(src)?;
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(dst)?;
    let mut buf = vec![0u8; CHUNK];
    let copied = (|| -> std::io::Result<bool> {
        loop {
            if stop() {
                return Ok(false);
            }
            let n = input.read(&mut buf)?;
            if n == 0 {
                if flush {
                    out.sync_all()?;
                }
                return Ok(true);
            }
            out.write_all(&buf[..n])?;
        }
    })();
    if !matches!(copied, Ok(true)) {
        drop(out);
        let _ = std::fs::remove_file(dst);
    }
    copied
}

/// Tests: what happens between the check of a file and its deletion (another program replacing it).
#[cfg(test)]
pub(crate) static BETWEEN: std::sync::Mutex<Option<Box<dyn Fn(&Path) + Send>>> = std::sync::Mutex::new(None);

/// Deletes the file at `path` only if its bytes hash to `id`, the check and the deletion made on ONE open handle (review
/// B03): a file put there meanwhile by someone else is never the one deleted. Whether it was deleted.
/// Moves `from` (a file or a folder) to `to` only where nothing is there (review B02): ONE operation of the system that
/// refuses an existing name (`AlreadyExists`), so a file or folder the person, a sync client or another program put there in
/// the meantime is never replaced — Linux `renameat2(RENAME_NOREPLACE)`, macOS and iOS `renamex_np(RENAME_EXCL)`, Windows
/// `MoveFileExW` without `MOVEFILE_REPLACE_EXISTING`. Where the system has none (or the disk refuses it) it fails; there is no
/// check-then-rename fallback.
pub fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| std::io::Error::other("a path with NUL"));
        let (f, t) = (c(from)?, c(to)?);
        // SAFETY: two NUL-terminated paths, relative to the working folder.
        let r = unsafe { libc::renameat2(libc::AT_FDCWD, f.as_ptr(), libc::AT_FDCWD, t.as_ptr(), libc::RENAME_NOREPLACE) };
        if r == 0 {
            return Ok(());
        }
        Err(std::io::Error::last_os_error())
    }
    #[cfg(target_os = "android")]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| std::io::Error::other("a path with NUL"));
        let (f, t) = (c(from)?, c(to)?);
        // SAFETY: two NUL-terminated paths, relative to the working folder. Android: the system call (bionic's renameat2 only
        // from API 30).
        let r = unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, f.as_ptr(), libc::AT_FDCWD, t.as_ptr(), libc::RENAME_NOREPLACE) };
        if r == 0 {
            return Ok(());
        }
        Err(std::io::Error::last_os_error())
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| std::io::Error::other("a path with NUL"));
        let (f, t) = (c(from)?, c(to)?);
        // SAFETY: two NUL-terminated paths.
        let r = unsafe { libc::renamex_np(f.as_ptr(), t.as_ptr(), libc::RENAME_EXCL) };
        if r == 0 {
            return Ok(());
        }
        Err(std::io::Error::last_os_error())
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;
        let w = |p: &Path| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (f, t) = (w(from), w(to));
        // SAFETY: two NUL-terminated wide paths; no flag: an existing `to` is refused (files and folders alike).
        let ok = unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileExW(f.as_ptr(), t.as_ptr(), 0) };
        if ok != 0 {
            return Ok(());
        }
        Err(std::io::Error::last_os_error())
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios", windows)))]
    {
        let _ = (from, to);
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "no rename that refuses an existing name here"))
    }
}

pub fn delete_if_hash(path: &Path, id: &crate::Id) -> std::io::Result<bool> {
    delete_if_hash_stop(path, id, &|| false)
}

// Interruption must keep both file and ledger entry. Ok(false) means the file changed.
fn matches_file(f: &std::fs::File, id: &crate::Id, stop: &dyn Fn() -> bool) -> std::io::Result<bool> {
    let digest = hash_reader_stop(f, stop)?.ok_or(std::io::ErrorKind::Interrupted)?;
    if stop() {
        return Err(std::io::ErrorKind::Interrupted.into());
    }
    Ok(&digest == id)
}

#[cfg(windows)]
pub fn delete_if_hash_stop(path: &Path, id: &crate::Id, stop: &dyn Fn() -> bool) -> std::io::Result<bool> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO};
    const GENERIC_READ: u32 = 0x8000_0000;
    const DELETE: u32 = 0x0001_0000;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    // Shared for reading only: nobody can write, rename or delete it while it is held.
    let f = std::fs::OpenOptions::new().access_mode(GENERIC_READ | DELETE).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
    if !f.metadata()?.is_file() || is_link(path) {
        return Ok(false);
    }
    if !matches_file(&f, id, stop)? {
        return Ok(false);
    }
    #[cfg(test)]
    if let Some(between) = BETWEEN.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        between(path);
    }
    let info = FILE_DISPOSITION_INFO { DeleteFile: true as _ };
    // SAFETY: a live handle of this call, a struct of the type the class names, its size.
    let ok = unsafe { SetFileInformationByHandle(f.as_raw_handle() as _, FileDispositionInfo, &info as *const _ as *const _, std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(true)
}

/// Deletes the file at `path` only if its bytes hash to `id`: checked on an open descriptor, deleted only if the path still
/// names that very file (device and inode) right before (review B03; a POSIX system deletes by name only).
#[cfg(unix)]
pub fn delete_if_hash_stop(path: &Path, id: &crate::Id, stop: &dyn Fn() -> bool) -> std::io::Result<bool> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
    let held = f.metadata()?;
    if !held.is_file() || !matches_file(&f, id, stop)? {
        return Ok(false);
    }
    #[cfg(test)]
    if let Some(between) = BETWEEN.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        between(path);
    }
    let now = std::fs::symlink_metadata(path)?;
    if now.dev() != held.dev() || now.ino() != held.ino() {
        return Ok(false);
    }
    std::fs::remove_file(path)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// B03: a file put in place of the checked one between the check and the deletion is never deleted.
    #[test]
    fn a_file_replaced_between_check_and_delete_survives() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("cached.png");
        std::fs::write(&p, b"the picture").unwrap();
        let id = hash_file(&p).unwrap();
        let replaced = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let r = replaced.clone();
        let away = dir.path().join("away.png");
        *BETWEEN.lock().unwrap() = Some(Box::new(move |path: &Path| {
            if std::fs::rename(path, &away).is_ok() && std::fs::write(path, b"the person's own file").is_ok() {
                r.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }));
        let deleted = delete_if_hash(&p, &id);
        *BETWEEN.lock().unwrap() = None;
        if replaced.load(std::sync::atomic::Ordering::SeqCst) {
            assert_eq!(std::fs::read(&p).unwrap(), b"the person's own file", "the replacement survives");
        } else {
            assert!(deleted.unwrap() && !p.exists(), "held: nobody could replace it, and it went");
        }
        // Other bytes: never deleted.
        std::fs::write(&p, b"other").unwrap();
        assert!(!delete_if_hash(&p, &id).unwrap() && p.exists());
    }

    #[test]
    fn a_copy_and_a_hash_stop_between_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("big");
        std::fs::write(&src, vec![7u8; 5 << 20]).unwrap();
        let n = std::sync::atomic::AtomicU32::new(0);
        let stop = || n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 2;
        assert!(!copy_new_stop(&src, &dir.path().join("copy"), &stop).unwrap());
        assert!(!dir.path().join("copy").exists(), "what a stopped copy wrote goes");
        n.store(0, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(hash_file_stop(&src, &stop).unwrap(), None);
        assert!(copy_new_stop(&src, &dir.path().join("copy"), &|| false).unwrap());
        assert_eq!(hash_file(&dir.path().join("copy")).unwrap(), hash_file(&src).unwrap());
    }
}
