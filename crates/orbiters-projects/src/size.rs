//! How much room a project takes on disk, and how much of it is Library (what Unity makes again from the project's own
//! files when it is missing). Walking a large project takes seconds, so each answer is kept
//! (`Orbiters/project-sizes.json`) with what it was measured against: the modification times of the folders a change
//! of size shows in (the project's own, Assets, Packages, ProjectSettings and Library, which Unity touches each time
//! it opens the project). A project whose stamp is the same, measured less than a day ago, is not walked again.
use orbiters_core::locks::*;
use crate::discovery;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// A measured answer is walked again after this long even when its stamp did not change (files changed deep in
/// Assets leave the folders above them as they were).
pub const FRESH_SECS: u64 = 24 * 3600;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Size {
    /// Every file's length, in bytes. On the Mac what the files occupy on disk, as the Finder's "on disk" says: their
    /// blocks, hard links and clones of one file counted once. Clones are cheap there, and common.
    pub total: u64,
    /// Of `total`, what Library holds.
    pub library: u64,
    pub files: u64,
}

impl Size {
    /// What a copy without Library takes (Temp, Logs and obj are small next to it).
    pub fn without_library(&self) -> u64 {
        self.total.saturating_sub(self.library)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Entry {
    stamp: u64,
    /// Unix seconds.
    measured: u64,
    size: Size,
}

/// What the cache says of a project: its last size (if it was ever measured) and whether that still holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lookup {
    pub size: Option<Size>,
    pub fresh: bool,
}

fn cache_file() -> PathBuf {
    crate::data_dir().join("project-sizes.json")
}

/// One read-modify-write of the cache at a time.
static CACHE: Mutex<()> = Mutex::new(());

fn read(file: &Path) -> HashMap<String, Entry> {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// What a change of size shows in: the latest modification time of the project's folder and the folders under it
/// that hold its files.
pub fn stamp(project: &Path) -> u64 {
    ["", "Assets", "Packages", "ProjectSettings", "Library", "Packages/vpm-manifest.json"] // i18n: not shown (Unity's folder names)
        .iter()
        .map(|p| discovery::fingerprint(&project.join(p)))
        .fold(0, u64::max)
}

/// The cached size of `project`. Reads one small file; call on a worker.
pub fn lookup(project: &Path) -> Lookup {
    lookup_in(&cache_file(), project, discovery::now())
}

fn lookup_in(file: &Path, project: &Path, now: u64) -> Lookup {
    let _one = CACHE.locked();
    match read(file).remove(&discovery::key(project)) {
        Some(e) => Lookup { size: Some(e.size), fresh: e.stamp == stamp(project) && now.saturating_sub(e.measured) < FRESH_SECS },
        None => Lookup::default(),
    }
}

/// Walks `project` (never following links or reparse points) and keeps the answer. Seconds for a large project: call
/// on a worker; `cancel` stops it.
pub fn measure(project: &Path, cancel: &AtomicBool) -> anyhow::Result<Size> {
    measure_in(&cache_file(), project, cancel, discovery::now())
}

fn measure_in(file: &Path, project: &Path, cancel: &AtomicBool, now: u64) -> anyhow::Result<Size> {
    if !project.metadata()?.is_dir() {
        return Err(std::io::Error::from(std::io::ErrorKind::NotADirectory).into());
    }
    // Stamped before the walk: a change while it runs makes the answer stale, not the next one wrong.
    let stamp = stamp(project);
    let size = walk(project, cancel)?;
    let _one = CACHE.locked();
    let mut all = read(file);
    all.insert(discovery::key(project), Entry { stamp, measured: now, size });
    // A cache that cannot be written only means walking again next time.
    let _ = crate::write_json(file, &all);
    Ok(size)
}

fn walk(project: &Path, cancel: &AtomicBool) -> anyhow::Result<Size> {
    let library = project.join("Library");
    let mut size = Size::default();
    let mut occupied = Occupied::default();
    let entries = walkdir::WalkDir::new(project)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !e.metadata().ok().is_some_and(|m| discovery::is_link(&m)));
    for entry in entries {
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::from(std::io::ErrorKind::Interrupted).into());
        }
        // A file that went away or cannot be read while walking: left out.
        let e = match entry {
            Ok(e) => e,
            Err(e) if e.depth() == 0 => return Err(e.into_io_error().unwrap_or_else(|| std::io::ErrorKind::Other.into()).into()),
            Err(_) => continue,
        };
        if !e.file_type().is_file() {
            continue;
        }
        let len = occupied.of(&e);
        size.total += len;
        size.files += 1;
        if e.path().starts_with(&library) {
            size.library += len;
        }
    }
    Ok(size)
}

/// What each file of a walk adds to a project's size.
#[derive(Default)]
struct Occupied {
    /// Hard links and clones already counted, by device and file or clone family.
    #[cfg(target_os = "macos")]
    counted: std::collections::HashSet<(u64, u64, bool)>,
}

impl Occupied {
    #[cfg(not(target_os = "macos"))]
    fn of(&mut self, e: &walkdir::DirEntry) -> u64 {
        e.metadata().map(|m| m.len()).unwrap_or(0)
    }

    #[cfg(target_os = "macos")]
    fn of(&mut self, e: &walkdir::DirEntry) -> u64 {
        use std::os::unix::fs::MetadataExt;
        let Ok(m) = e.metadata() else { return 0 };
        let again = m.nlink() > 1 && !self.counted.insert((m.dev(), m.ino(), false));
        let again = again || crate::mac::clone_family(e.path()).is_some_and(|family| !self.counted.insert((m.dev(), family, true)));
        // A block here is 512 bytes, whatever the disk's own are (stat(2)).
        if again { 0 } else { m.blocks().saturating_mul(512) }
    }
}

/// The room left on the disk that holds `path` (or the nearest folder above it that exists), for the user running
/// this.
pub fn free_space(path: &Path) -> Option<u64> {
    let mut dir = path;
    while !dir.exists() {
        dir = dir.parent()?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut free = 0u64;
        // SAFETY: a valid, null-terminated path and a valid out pointer.
        unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free as *mut u64), None, None) }.ok()?;
        Some(free)
    }
    #[cfg(target_os = "macos")]
    {
        crate::mac::volume_of(dir).map(|v| v.free)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: a valid C string and a statvfs to fill; all zeros is a valid value of one.
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        (unsafe { libc::statvfs(path.as_ptr(), &mut s) } == 0).then(|| (s.f_bavail as u64).saturating_mul(s.f_frsize as u64))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = dir;
        None
    }
}

/// The room on a disk, and the size of the units it gives it out in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Room {
    pub free: u64,
    pub unit: u64,
}

/// What nearly every disk has.
pub const UNIT: u64 = 4096;

/// The [`Room`] of the disk that holds `path` (or the nearest folder above it that exists). A unit that cannot be asked is [`UNIT`].
pub fn room(path: &Path) -> Option<Room> {
    Some(Room { free: free_space(path)?, unit: unit(path).unwrap_or(UNIT) })
}

/// The size of the units the disk that holds `path` gives its room out in.
pub fn unit(path: &Path) -> Option<u64> {
    let dir = path.ancestors().find(|p| p.exists())?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceW, GetVolumePathNameW};
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
        // The disk's root (or the folder a disk is mounted at): never longer than the path it is the start of.
        let mut root = vec![0u16; wide.len().max(260) + 2];
        let (mut sectors, mut bytes) = (0u32, 0u32);
        // SAFETY: a null-terminated path, and a buffer whose length is given with it.
        unsafe { GetVolumePathNameW(PCWSTR(wide.as_ptr()), &mut root) }.ok()?;
        // SAFETY: the null-terminated root just written, and valid out pointers.
        unsafe { GetDiskFreeSpaceW(PCWSTR(root.as_ptr()), Some(&mut sectors), Some(&mut bytes), None, None) }.ok()?;
        Some(u64::from(sectors) * u64::from(bytes))
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: a valid C string and a statvfs to fill; all zeros is a valid value of one.
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        (unsafe { libc::statvfs(path.as_ptr(), &mut s) } == 0).then_some(s.f_frsize as u64)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = dir;
        None
    }
}

/// What files and folders take, wherever they are put: a disk gives its room out in units (4 KiB on most, up to 128 KiB on an external
/// exFAT drive), so many small files take more than their lengths (PRJ-4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Need {
    pub files: u64,
    pub folders: u64,
    /// The files' lengths.
    pub bytes: u64,
    /// The same, each rounded up to the unit `512 << i`.
    rounded: [u64; UNITS],
}
/// Units of 512 bytes to 2 MiB.
const UNITS: usize = 13;
/// What a file's or a folder's own entry takes, about (NTFS's are 1 KiB).
const ENTRY: u64 = 1024;
/// Left free on the disk a copy goes to: Unity, and the system, need some to go on.
pub const RESERVE: u64 = 1024 * 1024 * 1024;

impl Need {
    pub fn file(&mut self, length: u64) {
        self.files += 1;
        self.bytes = self.bytes.saturating_add(length);
        for (i, sum) in self.rounded.iter_mut().enumerate() {
            *sum = sum.saturating_add(length.div_ceil(512 << i).saturating_mul(512 << i));
        }
    }
    pub fn folder(&mut self) {
        self.folders += 1;
    }
    pub fn add(&mut self, other: &Need) {
        self.files += other.files;
        self.folders += other.folders;
        self.bytes = self.bytes.saturating_add(other.bytes);
        for (sum, more) in self.rounded.iter_mut().zip(&other.rounded) {
            *sum = sum.saturating_add(*more);
        }
    }
    /// What it takes on a disk of this unit.
    pub fn on(&self, unit: u64) -> u64 {
        let i = (0..UNITS).find(|i| 512u64 << i >= unit).unwrap_or(UNITS - 1);
        let entries = (self.files + self.folders).saturating_mul(ENTRY);
        self.rounded[i].saturating_add(entries).saturating_add(self.folders.saturating_mul(unit.max(4096)))
    }
    /// What must be free on a disk of this unit for it to be put there.
    pub fn room(&self, unit: u64) -> u64 {
        self.on(unit).saturating_add(RESERVE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PRJ-4: many small files on a disk of large units take far more than their lengths.
    #[test]
    fn small_files_take_whole_units() {
        let mut need = Need::default();
        for _ in 0..100_000 {
            need.file(3000);
        }
        need.file(0);
        need.folder();
        assert_eq!((need.files, need.bytes), (100_001, 300_000_000));
        let entries = 100_002 * ENTRY;
        assert_eq!(need.on(4096), 100_000 * 4096 + entries + 4096);
        assert_eq!(need.on(128 * 1024), 100_000 * 128 * 1024 + entries + 128 * 1024, "13 GB for 300 MB");
        assert_eq!(need.on(512), 100_000 * 3072 + entries + 4096);
        assert_eq!(need.room(4096), need.on(4096) + RESERVE);
        let mut twice = need.clone();
        twice.add(&need);
        assert_eq!((twice.on(4096), twice.files), (2 * need.on(4096), 200_002));
        // This computer's own disk has some unit.
        let room = room(&std::env::temp_dir()).unwrap();
        assert!(room.free > 0 && room.unit >= 512 && room.unit.is_power_of_two(), "{room:?}");
    }

    fn project(root: &Path) {
        for (file, len) in [("Assets/a.png", 1000), ("Assets/Sub/b.fbx", 500), ("Library/ArtifactDB", 4000), ("ProjectSettings/ProjectVersion.txt", 24)] {
            let p = root.join(file);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![0u8; len]).unwrap();
        }
    }

    #[test]
    fn an_unreadable_project_root_keeps_its_io_cause() {
        let path = std::env::temp_dir().join(format!("size-invalid-{}", std::process::id()));
        std::fs::write(&path, b"file").unwrap();
        let error = measure_in(&path, &path, &AtomicBool::new(false), 0).unwrap_err();
        assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotADirectory);
        std::fs::remove_file(&path).unwrap();
        let error = measure_in(&path, &path, &AtomicBool::new(false), 0).unwrap_err();
        assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn measures_a_project_and_its_library() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path().join("Project");
        project(&p);
        let cache = temp.path().join("sizes.json");
        let size = measure_in(&cache, &p, &AtomicBool::new(false), 1000).unwrap();
        if cfg!(target_os = "macos") {
            // Whole blocks: each file's 512-byte sectors at least, and a little more than its length.
            assert_eq!(size.files, 4);
            assert!(size.library >= 4000 && size.library < 4000 + 4096 * 2, "{size:?}");
            assert!(size.total >= 5524 && size.total < 5524 + 4 * 4096 * 2, "{size:?}");
            assert_eq!(size.without_library(), size.total - size.library);
        } else {
            assert_eq!(size, Size { total: 5524, library: 4000, files: 4 });
            assert_eq!(size.without_library(), 1524);
        }
        assert!(measure_in(&cache, &p, &AtomicBool::new(true), 1000).is_err(), "cancelled");
    }

    #[test]
    fn a_kept_size_holds_until_the_project_changes_or_a_day_passed() {
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path().join("Project");
        project(&p);
        let cache = temp.path().join("sizes.json");
        assert_eq!(lookup_in(&cache, &p, 1000), Lookup::default());
        let size = measure_in(&cache, &p, &AtomicBool::new(false), 1000).unwrap();
        assert_eq!(lookup_in(&cache, &p, 1000 + 60), Lookup { size: Some(size), fresh: true });
        assert_eq!(lookup_in(&cache, &p, 1000 + FRESH_SECS), Lookup { size: Some(size), fresh: false });
        // A file added at the project's top changes its folder's stamp: the size shown stays until measured again.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(p.join("Added.txt"), "new").unwrap();
        assert_eq!(lookup_in(&cache, &p, 1000 + 60), Lookup { size: Some(size), fresh: false });
        // Another spelling of the same folder finds the same entry.
        let other = PathBuf::from(p.to_string_lossy().replace('\\', "/").to_uppercase());
        if cfg!(windows) {
            assert!(lookup_in(&cache, &other, 1000).size.is_some());
        }
    }

    #[test]
    fn free_space_is_read_from_the_nearest_folder() {
        let temp = tempfile::tempdir().unwrap();
        if cfg!(any(windows, unix)) {
            assert!(free_space(&temp.path().join("not/made/yet")).is_some_and(|f| f > 0));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_counts_once_however_many_names_or_clones_it_has() {
        const LEN: u64 = 1 << 20;
        let temp = tempfile::tempdir().unwrap();
        let p = temp.path().join("Project");
        std::fs::create_dir_all(p.join("Assets")).unwrap();
        let data: Vec<u8> = (0..LEN).map(|i| (i ^ (i >> 8)) as u8).collect();
        std::fs::write(p.join("Assets/a.bin"), &data).unwrap();
        let alone = walk(&p, &AtomicBool::new(false)).unwrap();
        assert!(alone.total >= LEN && alone.total < LEN + 65536, "{alone:?}");

        // A hard link holds nothing more.
        std::fs::hard_link(p.join("Assets/a.bin"), p.join("Assets/link.bin")).unwrap();
        let linked = walk(&p, &AtomicBool::new(false)).unwrap();
        assert_eq!((linked.total, linked.files), (alone.total, 2));

        // Nor does an APFS clone (std::fs::copy clones there).
        std::fs::copy(p.join("Assets/a.bin"), p.join("Assets/clone.bin")).unwrap();
        if crate::mac::clone_family(&p.join("Assets/clone.bin")).is_some() {
            let cloned = walk(&p, &AtomicBool::new(false)).unwrap();
            assert_eq!((cloned.total, cloned.files), (alone.total, 3));
        }

        // A sparse file holds what was written to it, not its length.
        let sparse = std::fs::File::create(p.join("Assets/sparse.bin")).unwrap();
        sparse.set_len(1 << 30).unwrap();
        drop(sparse);
        let with_sparse = walk(&p, &AtomicBool::new(false)).unwrap();
        assert!(with_sparse.total < alone.total + (1 << 20), "{with_sparse:?}");

        // Another file with the same bytes is another file.
        std::fs::write(p.join("Assets/b.bin"), &data).unwrap();
        let twice = walk(&p, &AtomicBool::new(false)).unwrap();
        assert!(twice.total >= with_sparse.total + LEN, "{twice:?}");
    }
}
