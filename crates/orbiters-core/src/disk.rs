//! A disk's free space, and what it is.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// How often this process could not write because a disk was full.
static FULL: AtomicU64 = AtomicU64::new(0);

/// Less than this left, and a disk is as good as full: what the app writes at once (its files, a download) no longer fits.
pub const NEARLY_FULL: u64 = 200 << 20;

/// Whether a line of the log ([`crate::app_log`]) says a disk was full: the kind and the systems' codes of a write that
/// found no room (Windows 112 and 39; 28 elsewhere), and SQLite's own word for it.
fn says_full(line: &str) -> bool {
    line.contains("StorageFull") || line.contains("SQLite: DiskFull") || line.contains("(os 112)") || (cfg!(windows) && line.contains("(os 39)")) || (cfg!(not(windows)) && line.contains("(os 28)")) // i18n: not shown
}

/// Whether a line says a disk was full, counted ([`times_full`]: the person is told by the window). It stays in the log and
/// is no report: the disk is theirs to clear. Production 12-18..12-28: 14 reports from four people, nothing to fix in any.
pub(crate) fn full_disk(line: &str) -> bool {
    let full = says_full(line);
    if full {
        FULL.fetch_add(1, Ordering::Relaxed);
    }
    full
}

/// A disk has no room for what is about to be written, found before anything failed.
pub fn found_full() {
    FULL.fetch_add(1, Ordering::Relaxed);
}

/// How often this process found a disk full: what tells the person looks whether it grew.
pub fn times_full() -> u64 {
    FULL.load(Ordering::Relaxed)
}

/// Of the folders the app writes to, the one on the disk with the least room, when that is [`NEARLY_FULL`].
pub fn fullest(folders: &[PathBuf], free: impl Fn(&Path) -> Option<u64>) -> Option<PathBuf> {
    let (left, folder) = folders.iter().filter_map(|f| Some((free(f)?, f))).min_by_key(|(left, _)| *left)?;
    (left < NEARLY_FULL).then(|| folder.clone())
}

/// Free bytes, for this person, on the disk holding `dir` (which must exist); `None` when the system would not say. One question
/// for that folder, not a list of every volume.
pub fn free_space(dir: &Path) -> Option<u64> {
    imp::free_space(dir)
}

/// What a disk is on, as far as the system says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// The same for two disks of one device.
    pub number: Option<u32>,
    /// Whether reading here and there costs it time (a hard disk).
    pub seeks: Option<bool>,
}

/// What the disk whose root is `root` (`C:\\`) is on: asked of it, which needs no right on it. Nothing is said off Windows.
pub fn device(root: &Path) -> Device {
    #[cfg(windows)]
    return imp::device(root);
    #[cfg(not(windows))]
    {
        let _ = root;
        Device::default()
    }
}

/// Whether reading here and there on the disk that holds `dir` costs it time, by what it says itself ([`device`]). Links are followed: a
/// library is often moved to another disk with one. `None` for a disk without a letter (a network's) and off Windows.
pub fn seeks(dir: &Path) -> Option<bool> {
    use std::path::{Component, Prefix};
    let real = dir.canonicalize().ok()?;
    let Some(Component::Prefix(prefix)) = real.components().next() else { return None };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else { return None };
    device(Path::new(&format!("{}:\\", char::from(letter)))).seeks // i18n: not shown (a disk's root)
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        fn DeviceIoControl(
            device: *mut std::ffi::c_void,
            code: u32,
            given: *const u32,
            given_size: u32,
            answer: *mut u32,
            answer_size: u32,
            returned: *mut u32,
            overlapped: *mut std::ffi::c_void,
        ) -> i32;
    }

    pub fn device(root: &std::path::Path) -> super::Device {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002D_1080;
        const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
        const SEEK_PENALTY: u32 = 7;
        let name = root.to_string_lossy();
        let Some(letter) = name.strip_suffix('\\').filter(|n| n.len() == 2 && n.ends_with(':')) else { return Default::default() };
        // Opened to be asked about alone.
        let Ok(volume) = std::fs::OpenOptions::new().access_mode(0).share_mode(7).open(format!(r"\\.\{letter}")) else { return Default::default() };
        let ask = |code: u32, given: &[u32], answer: &mut [u32]| {
            let mut got = 0u32;
            let given_at = if given.is_empty() { std::ptr::null() } else { given.as_ptr() };
            // SAFETY: both buffers are as long as they are said to be, and the handle is open for the call.
            unsafe {
                DeviceIoControl(
                    volume.as_raw_handle().cast(),
                    code,
                    given_at,
                    std::mem::size_of_val(given) as u32,
                    answer.as_mut_ptr(),
                    std::mem::size_of_val(answer) as u32,
                    &mut got,
                    std::ptr::null_mut(),
                ) != 0
            }
        };
        // STORAGE_DEVICE_NUMBER: type, number, partition. STORAGE_PROPERTY_QUERY: property, query, a byte more;
        // DEVICE_SEEK_PENALTY_DESCRIPTOR: version, size, whether it seeks.
        let (mut number, mut seeks) = ([0u32; 3], [0u32; 3]);
        super::Device {
            number: ask(IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], &mut number).then_some(number[1]),
            seeks: ask(IOCTL_STORAGE_QUERY_PROPERTY, &[SEEK_PENALTY, 0, 0], &mut seeks).then_some(seeks[2] & 0xFF != 0),
        }
    }

    pub fn free_space(dir: &std::path::Path) -> Option<u64> {
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut available = 0u64;
        // SAFETY: a NUL-terminated path and an out-parameter; the totals are not asked for.
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then_some(available)
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::os::unix::ffi::OsStrExt;

    pub fn free_space(dir: &std::path::Path) -> Option<u64> {
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: plain integers, all of them valid as zero.
        let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: a NUL-terminated path and an out-parameter.
        let failed = unsafe { libc::statfs(path.as_ptr(), &mut stats) };
        (failed == 0).then(|| stats.f_bavail * u64::from(stats.f_bsize))
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::os::unix::ffi::OsStrExt;

    pub fn free_space(dir: &std::path::Path) -> Option<u64> {
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: plain integers, all of them valid as zero.
        let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: a NUL-terminated path and an out-parameter.
        let failed = unsafe { libc::statvfs(path.as_ptr(), &mut stats) };
        // (`f_bavail`: what is left to a person, not to root; counted in fragments.)
        (failed == 0).then(|| (stats.f_bavail as u64).saturating_mul(stats.f_frsize as u64))
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod imp {
    pub fn free_space(_dir: &std::path::Path) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    /// A folder's disk is asked as its root is, and what is no folder has no disk.
    #[test]
    fn a_folder_is_asked_through_its_disk() {
        let here = std::env::temp_dir();
        #[cfg(windows)]
        {
            let real = here.canonicalize().unwrap();
            let letter = real.to_string_lossy().trim_start_matches(r"\\?\").chars().next().unwrap();
            assert_eq!(super::seeks(&here), super::device(std::path::Path::new(&format!("{letter}:\\"))).seeks);
        }
        #[cfg(not(windows))]
        assert_eq!(super::seeks(&here), None);
        assert_eq!(super::seeks(&here.join("orbiters-no-such-folder")), None);
    }

    /// Production 12-18..12-28: a full disk was reported. It is counted for the window to say, never reported.
    #[test]
    fn a_full_disk_is_counted_and_not_reported() {
        use crate::app_log::Plain as _;
        let full = std::io::Error::from_raw_os_error(if cfg!(windows) { 112 } else { 28 }).plain();
        let line = format!("social: <settings>/….json could not be written ({full})");
        assert!(!super::full_disk("social: <settings>/….json could not be written (PermissionDenied (os 5))"));
        let before = super::times_full();
        assert!(super::full_disk(&line), "from the first");
        assert!(super::full_disk(&line) && super::full_disk(&format!("a file could not be written: {full}")));
        assert!(super::full_disk("videos: the history could not be written (SQLite: DiskFull)"), "a database's words for it are another writer's");
        assert_eq!(super::times_full(), before + 4);
        assert!(!super::full_disk("a file could not be written: PermissionDenied (os 5)"));
    }

    #[test]
    fn the_fullest_disk_is_the_one_named() {
        use std::path::{Path, PathBuf};
        let free = |f: &Path| match f.to_str()? { "a" => Some(5u64 << 30), "b" => Some(3 << 20), "c" => Some(90 << 20), _ => None };
        let of = |names: &[&str]| super::fullest(&names.iter().map(PathBuf::from).collect::<Vec<_>>(), free);
        assert_eq!(of(&["a", "c", "b", "gone"]), Some("b".into()));
        assert_eq!(of(&["a", "gone"]), None, "there is room everywhere");
    }

    #[test]
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    fn a_disk_says_how_much_room_it_has() {
        assert!(super::free_space(&std::env::temp_dir()).is_some_and(|free| free > 0));
        assert_eq!(super::free_space(&std::env::temp_dir().join("orbiters-no-such-folder").join("x")), None);
    }
}
