//! One recording per marker write across all translation workers in this process.
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Generation {
    written: SystemTime,
    created: Option<SystemTime>,
    bytes: u64,
}

impl Generation {
    fn from(meta: fs::Metadata) -> Option<Self> {
        if !meta.is_file() {
            return None;
        }
        Some(Self { written: meta.modified().ok()?, created: meta.created().ok(), bytes: meta.len() })
    }

    // Only delete the same write. Open the marker against concurrent writes or
    // replacements while checking and deleting it by handle.
    #[cfg(windows)]
    pub(super) fn finish(self, path: &Path) {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::{
            FileDispositionInfo, SetFileInformationByHandle, DELETE, FILE_DISPOSITION_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        };
        let Ok(file) = fs::OpenOptions::new().access_mode((DELETE | FILE_READ_ATTRIBUTES).0).share_mode(FILE_SHARE_READ.0).open(path) else { return };
        if file.metadata().ok().and_then(Self::from) == Some(self) {
            let info = FILE_DISPOSITION_INFO { DeleteFile: true };
            // The owned handle stays open for this call, and info is the structure for this class.
            unsafe {
                let _ = SetFileInformationByHandle(
                    HANDLE(file.as_raw_handle()),
                    FileDispositionInfo,
                    std::ptr::from_ref(&info).cast(),
                    std::mem::size_of_val(&info) as u32,
                );
            }
        }
    }

    #[cfg(not(windows))]
    pub(super) fn finish(self, path: &Path) {
        if fs::metadata(path).ok().and_then(Self::from) == Some(self) {
            let _ = fs::remove_file(path);
        }
    }
}

pub(super) fn claim(path: &Path) -> Option<Generation> {
    static CONSUMED: Mutex<Option<Generation>> = Mutex::new(None);
    let stamp = Generation::from(fs::metadata(path).ok()?)?;
    let mut consumed = CONSUMED.lock().unwrap_or_else(|err| err.into_inner());
    if *consumed == Some(stamp) {
        return None;
    }
    *consumed = Some(stamp);
    Some(stamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_write_cannot_rearm_and_a_fresh_write_survives_the_previous_window() {
        let path = std::env::temp_dir().join(format!("orbiters-translate-marker-{}", std::process::id()));
        fs::write(&path, b"start").unwrap();
        let first = claim(&path).unwrap();
        assert!(claim(&path).is_none());
        fs::write(&path, b"start another window").unwrap();
        first.finish(&path);
        let second = claim(&path).unwrap();
        assert!(claim(&path).is_none());
        second.finish(&path);
        assert!(!path.exists());
    }
}
