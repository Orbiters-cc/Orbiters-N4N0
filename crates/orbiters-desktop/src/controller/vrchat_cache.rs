//! VRChat's caches cleaned from here, without starting VRChat (batch 1201 C, Enzo: "If possible: clean VRChat caches without
//! needing new vrchat launch. There would be a button for it in the Home tab of the desktop window and the 'All tools'
//! window in the overlay").
//!
//! Only VRChat's own cache folders, by their names, directly in VRChat's own folder, and only what is inside them (each
//! folder stays):
//! - `Cache-WindowsPlayer`: the worlds and avatars downloaded (Unity's asset bundle cache);
//! - `TextureCache-WindowsPlayer`, `TextureDiskCache-WindowsPlayer`: pictures (thumbnails, world and avatar images);
//! - `HTTPCache-WindowsPlayer`: web answers VRChat kept.
//!
//! Never its settings (`config.json`, `LocalAvatarData`, `LocalPlayerModerations`), its logs, its pictures, its `OSC`
//! folder, its `Avatars`, `Cookies` or anything else. All of it comes back by itself: VRChat downloads again what it needs.
//!
//! What is cleaned is exactly what was measured and shown (review 2, C01): a measure makes a [`Plan`] of the cache roots, each
//! by its canonical path and its identity on the disk (volume and file number), none a link or a junction, each directly in
//! VRChat's own folder. A clean names the plan it confirms; each root is opened again and held (on Windows without letting it
//! be moved, renamed or deleted meanwhile), and goes on only if it is still the same directory at the same final path. A
//! `cache_directory` set in VRChat's `config.json` moves the worlds and avatars somewhere this app does not own: that folder
//! is never measured as VRChat's own nor cleaned here (VRChat's own Clear Cache does it).
//!
//! While VRChat runs, nothing is removed (review 2, C02): whether it runs is asked of the system right before the clean and
//! again every [`RUNNING_EVERY`] during it; the clean stops as soon as VRChat appears. VRChat holds these files open and keeps
//! its own index of what it downloaded, so a world or avatar it believes it has would fail to load until it restarts.

use super::{Controller, Shared};
use orbiters_core::app_log::OrLog as _;
use orbiters_i18n::{mark, tr, tr_ctx};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What a cache folder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    WorldsAndAvatars,
    Pictures,
    Web,
}

impl Kind {
    pub fn says(self) -> &'static str {
        match self {
            Kind::WorldsAndAvatars => tr("Worlds and avatars"),
            Kind::Pictures => tr_ctx("vrchat cache", "Pictures"),
            Kind::Web => tr_ctx("vrchat cache", "Web"),
        }
    }
}

/// The folders' names, directly in VRChat's own folder, and what each holds.
/// Whether VRChat's caches are on this computer: where VRChat runs here, and on a Mac, where it runs under the engine with its
/// folder in the engine's prefix ([`data_dir`]). Home's card and All tools' tile show where this is true.
pub const HERE: bool = orbiters_core::osc::VRCHAT_RUNS_HERE || cfg!(target_os = "macos");

/// VRChat's own folder, its caches in it: on a Mac the one in the engine's prefix (`obelisk::vrchat_log_dir`), the game Home
/// starts; elsewhere the one `paths::vrchat_log_dir` finds. A harness or a test (the app's folders given): the one under them.
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    if orbiters_core::paths::others_folders_in_roots().is_none() {
        let library = orbiters_core::obelisk::library(&orbiters_core::obelisk::home());
        return Some(orbiters_core::obelisk::vrchat_log_dir(&library)).filter(|p| p.is_dir());
    }
    orbiters_core::paths::vrchat_log_dir()
}

const FOLDERS: [(&str, Kind); 4] = [
    ("Cache-WindowsPlayer", Kind::WorldsAndAvatars),
    ("TextureCache-WindowsPlayer", Kind::Pictures),
    ("TextureDiskCache-WindowsPlayer", Kind::Pictures),
    ("HTTPCache-WindowsPlayer", Kind::Web),
];

/// How often a clean asks the system again whether VRChat runs.
const RUNNING_EVERY: Duration = Duration::from_millis(1500);

/// Where it stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    /// Not measured yet.
    #[default]
    Unknown,
    Measuring,
    Measured,
    Cleaning,
}

/// What every surface shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// Each kind's size in bytes, as last measured.
    pub sizes: Vec<(Kind, u64)>,
    /// What the last clean or measure came to, in words (none: nothing to say).
    pub said: Option<String>,
    /// The last clean went well.
    pub cleaned: bool,
    /// The measure a clean confirms (0: none to confirm): a surface sends it back with its Clean.
    #[serde(default)]
    pub plan: u64,
}

impl Status {
    pub fn total(&self) -> u64 {
        self.sizes.iter().map(|s| s.1).sum()
    }
}

/// What a surface asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    Measure,
    /// Clean what the measure `plan` found (its sizes were shown).
    Clean { plan: u64 },
}

pub const CLOSE_FIRST: &str = mark("Close VRChat first: it uses its cache while it runs. Nothing needs VRChat to start for this.");
pub const NOT_FOUND: &str = mark("VRChat's folder was not found on this computer.");
pub const FREED: &str = mark("{size} freed. VRChat downloads again what it needs.");
pub const PARTLY: &str = mark("{size} freed; {count} files could not be removed (in use or protected).");
pub const STOPPED: &str = mark("VRChat started: cleaning stopped after {size}. The rest stays.");
pub const CHANGED: &str = mark("VRChat's cache folders changed since they were measured: nothing was removed. Measured again.");
pub const MOVED: &str = mark("VRChat keeps its worlds and avatars in another folder (its config.json): only VRChat's own Clear Cache empties that one.");

/// A directory's identity on the disk: what tells it from another one at the same path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileId {
    volume: u64,
    index: u128,
}

/// A cache root as measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub kind: Kind,
    /// Canonical: no link, junction or `..` in it.
    pub path: PathBuf,
    pub id: FileId,
}

/// What a measure found, kept for the clean that confirms it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub id: u64,
    pub roots: Vec<Root>,
}

/// The plan of the last measure (one controller per process).
static PLAN: Mutex<Option<Plan>> = Mutex::new(None);
static NEXT_PLAN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Whether `meta` is a link of any kind (a symbolic link, a junction, a mount point: anything Windows calls a reparse point).
fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

/// An open directory, held while it is cleaned: on Windows it cannot be moved, renamed or deleted while held (no delete
/// sharing), and its final path is asked of the handle itself.
struct Held {
    #[cfg_attr(not(windows), allow(dead_code))]
    file: std::fs::File,
    path: PathBuf,
}

impl Held {
    /// Opens `path` itself (never what a link at it points to).
    fn open(path: &Path) -> std::io::Result<Self> {
        let meta = std::fs::symlink_metadata(path)?;
        if is_link(&meta) || !meta.is_dir() {
            return Err(std::io::Error::other("not a plain directory")); // i18n: not shown (compared, never said)
        }
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_READ_ATTRIBUTES: u32 = 0x80;
            const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            std::fs::OpenOptions::new()
                .access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)?
        };
        #[cfg(not(windows))]
        let file = std::fs::File::open(path)?;
        Ok(Self { file, path: path.to_path_buf() })
    }

    fn id(&self) -> std::io::Result<FileId> {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            // SAFETY: a handle this struct owns, and an out structure of ours.
            unsafe { GetFileInformationByHandle(windows::Win32::Foundation::HANDLE(self.file.as_raw_handle()), &mut info) }.map_err(std::io::Error::other)?;
            if info.dwFileAttributes & 0x400 != 0 {
                return Err(std::io::Error::other("a reparse point")); // i18n: not shown (compared, never said)
            }
            Ok(FileId { volume: info.dwVolumeSerialNumber as u64, index: ((info.nFileIndexHigh as u128) << 32) | info.nFileIndexLow as u128 })
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = self.file.metadata()?;
            Ok(FileId { volume: meta.dev(), index: meta.ino() as u128 })
        }
    }

    /// Where the held directory is now.
    fn final_path(&self) -> std::io::Result<PathBuf> {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED};
            let mut buffer = vec![0u16; 1024];
            // SAFETY: a handle this struct owns, into a buffer of ours of its length.
            let n = unsafe { GetFinalPathNameByHandleW(windows::Win32::Foundation::HANDLE(self.file.as_raw_handle()), &mut buffer, FILE_NAME_NORMALIZED) } as usize;
            if n == 0 || n > buffer.len() {
                return Err(std::io::Error::other("no final path")); // i18n: not shown (compared, never said)
            }
            Ok(PathBuf::from(String::from_utf16_lossy(&buffer[..n])))
        }
        #[cfg(not(windows))]
        {
            std::fs::canonicalize(&self.path)
        }
    }
}

/// `path` canonical (as [`Held::final_path`] says it on Windows: `\\?\C:\…`).
fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path)
}

/// VRChat's cache roots in its folder `data`: each directly in `data` (canonical), a plain directory (no link), with its
/// identity. A `cache_directory` in its `config.json` takes the worlds and avatars away from here: then they are left out,
/// and the second value says so.
pub fn roots(data: &Path) -> (Vec<Root>, bool) {
    let moved = std::fs::read_to_string(data.join("config.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|config| config.get("cache_directory").and_then(|c| c.as_str()).map(|c| !c.trim().is_empty()))
        .unwrap_or(false);
    let Ok(base) = canonical(data) else { return (Vec::new(), moved) };
    let mut out = Vec::new();
    for (name, kind) in FOLDERS {
        if moved && kind == Kind::WorldsAndAvatars {
            continue;
        }
        let path = base.join(name);
        let Ok(held) = Held::open(&path) else { continue };
        // Directly in VRChat's folder, by its own name: a link anywhere on the way would have moved it.
        let (Ok(id), Ok(real)) = (held.id(), canonical(&path)) else { continue };
        if real != path {
            continue;
        }
        out.push(Root { kind, path, id });
    }
    (out, moved)
}

/// The bytes under `path`, its links not followed; and whether any part could not be read.
pub fn size(path: &Path) -> (u64, bool) {
    let Ok(entries) = std::fs::read_dir(path) else { return (0, true) };
    let (mut total, mut unread) = (0, false);
    for entry in entries {
        let Ok(entry) = entry else {
            unread = true;
            continue;
        };
        let Ok(meta) = entry.path().symlink_metadata() else {
            unread = true;
            continue;
        };
        if is_link(&meta) {
            continue;
        }
        if meta.is_dir() {
            let (bytes, missed) = size(&entry.path());
            total += bytes;
            unread |= missed;
        } else if meta.is_file() {
            total += meta.len();
        }
    }
    (total, unread)
}

/// Each kind's size.
pub fn measure(roots: &[Root]) -> Vec<(Kind, u64)> {
    let mut sizes: Vec<(Kind, u64)> = Vec::new();
    for root in roots {
        let bytes = size(&root.path).0;
        match sizes.iter_mut().find(|s| s.0 == root.kind) {
            Some(s) => s.1 += bytes,
            None => sizes.push((root.kind, bytes)),
        }
    }
    sizes
}

/// What a clean came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub freed: u64,
    /// Entries that could not be removed or read.
    pub failed: usize,
    /// VRChat appeared: stopped there.
    pub stopped: bool,
    /// A root is not what was measured (moved, replaced, a link): nothing more was removed.
    pub changed: bool,
}

/// Removes what is inside each root of `plan` (the roots stay; a link inside goes as a link, never what it points to), each
/// root held and checked to be the very directory measured, at the same final path, before anything in it goes and again before
/// each entry. `running` is asked before anything, before each root and every [`RUNNING_EVERY`] within one: VRChat running
/// stops the clean.
pub fn clean(plan: &Plan, running: &mut dyn FnMut() -> bool) -> Cleaned {
    let mut out = Cleaned::default();
    if running() {
        out.stopped = true;
        return out;
    }
    let mut asked;
    for root in &plan.roots {
        // Asked again before each folder, and during a long one.
        if running() {
            out.stopped = true;
            return out;
        }
        asked = Instant::now();
        let held = match Held::open(&root.path) {
            Ok(h) => h,
            Err(_) => {
                out.changed = true;
                return out;
            }
        };
        let same = |held: &Held| held.id().is_ok_and(|id| id == root.id) && held.final_path().is_ok_and(|p| p == root.path);
        if !same(&held) {
            out.changed = true;
            return out;
        }
        let entries = match std::fs::read_dir(&root.path) {
            Ok(e) => e,
            Err(_) => {
                out.failed += 1;
                continue;
            }
        };
        for entry in entries {
            if asked.elapsed() >= RUNNING_EVERY {
                asked = Instant::now();
                if running() {
                    out.stopped = true;
                    return out;
                }
            }
            if !same(&held) {
                out.changed = true;
                return out;
            }
            let Ok(entry) = entry else {
                out.failed += 1;
                continue;
            };
            let path = root.path.join(entry.file_name());
            let Ok(meta) = path.symlink_metadata() else {
                out.failed += 1;
                continue;
            };
            if meta.is_dir() && !is_link(&meta) {
                let before = size(&path).0;
                if std::fs::remove_dir_all(&path).is_ok() {
                    out.freed += before;
                } else {
                    out.freed += before.saturating_sub(size(&path).0);
                    out.failed += 1;
                }
            } else {
                let bytes = if meta.is_file() { meta.len() } else { 0 };
                // A link (to a file or a folder) goes as a link.
                if std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir(&path)).is_ok() {
                    out.freed += bytes;
                } else {
                    out.failed += 1;
                }
            }
        }
    }
    out
}

/// Whether VRChat runs now, asked of the system (never the app's own view of it, which can be late).
pub fn vrchat_runs_now() -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    system.processes().values().any(|p| p.name().eq_ignore_ascii_case("VRChat.exe") || p.name().eq_ignore_ascii_case("VRChat"))
}

/// A size as people read it.
pub fn bytes_said(bytes: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else {
        format!("{:.0} KB", b / 1024.0)
    }
}

/// A measure of VRChat's folder `data`: its sizes, kept as the plan a clean may confirm.
fn measure_into_plan(data: &Path) -> (Vec<(Kind, u64)>, u64, bool) {
    let (roots, moved) = roots(data);
    let sizes = measure(&roots);
    let id = NEXT_PLAN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    *PLAN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Plan { id, roots });
    (sizes, id, moved)
}

impl Controller {
    /// Home's or All tools' button: measures VRChat's caches, or (the person's second press, naming the measure it confirms)
    /// cleans exactly what that measure found, while VRChat is closed.
    pub fn vrchat_cache(self: &Shared, ask: Ask) {
        let busy = self.update(|s| {
            let busy = matches!(s.vrchat_cache.state, State::Measuring | State::Cleaning);
            if !busy {
                s.vrchat_cache.state = if matches!(ask, Ask::Clean { .. }) { State::Cleaning } else { State::Measuring };
                s.vrchat_cache.said = None;
                s.vrchat_cache.cleaned = false;
            }
            busy
        });
        if busy {
            return;
        }
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("vrchat-cache".into()).spawn(move || {
            let status = match data_dir() {
                None => Status { state: State::Measured, said: Some(tr(NOT_FOUND).to_string()), ..Default::default() },
                Some(data) => match ask {
                    Ask::Measure => {
                        let (sizes, plan, moved) = measure_into_plan(&data);
                        let said = if vrchat_runs_now() { Some(tr(CLOSE_FIRST).to_string()) } else { moved.then(|| tr(MOVED).to_string()) };
                        Status { state: State::Measured, sizes, said, cleaned: false, plan }
                    }
                    Ask::Clean { plan } => {
                        let kept = PLAN.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|p| p.id == plan);
                        let result = kept.as_ref().map(|p| clean(p, &mut vrchat_runs_now));
                        let (sizes, plan, _) = measure_into_plan(&data);
                        let said = match result {
                            None => tr(CHANGED).to_string(),
                            Some(r) if r.changed => tr(CHANGED).to_string(),
                            Some(r) if r.stopped && r.freed == 0 => tr(CLOSE_FIRST).to_string(),
                            Some(r) if r.stopped => orbiters_i18n::fill(tr(STOPPED), &[("size", &bytes_said(r.freed))]),
                            Some(r) if r.failed == 0 => orbiters_i18n::fill(tr(FREED), &[("size", &bytes_said(r.freed))]),
                            Some(r) => orbiters_i18n::fill(tr(PARTLY), &[("size", &bytes_said(r.freed)), ("count", &r.failed.to_string())]),
                        };
                        let cleaned = result.is_some_and(|r| !r.changed && !r.stopped && r.failed == 0);
                        Status { state: State::Measured, sizes, said: Some(said), cleaned, plan }
                    }
                },
            };
            ctl.update(|s| s.vrchat_cache = status);
        });
        if let Err(e) = spawned {
            self.update(|s| s.vrchat_cache.state = State::Measured);
            Err::<(), _>(e).or_log("a thread could not be started");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own under the system's temp folder, removed when dropped.
    struct Scratch(PathBuf);
    impl Scratch {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A VRChat folder of its own in the test's temp folder: caches, and what must never be touched.
    fn stand_in() -> (Scratch, PathBuf) {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = Scratch(std::env::temp_dir().join(format!("orbiters-vrchat-cache-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))));
        let data = dir.path().join("VRChat");
        let write = |rel: &str, bytes: usize| {
            let path = data.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, vec![7u8; bytes]).unwrap();
        };
        write("Cache-WindowsPlayer/abc/1/__data", 4000);
        write("Cache-WindowsPlayer/abc/1/__info", 100);
        write("TextureCache-WindowsPlayer/t1", 500);
        write("HTTPCache-WindowsPlayer/h1", 50);
        write("config.json", 10);
        write("LocalAvatarData/usr_x/avtr_y", 20);
        write("OSC/usr_x/Avatars/avtr_y.json", 30);
        write("output_log_2026-12-01.txt", 40);
        write("Avatars/kept", 60);
        (dir, data)
    }

    fn plan_of(data: &Path) -> Plan {
        Plan { id: 1, roots: roots(data).0 }
    }

    fn never() -> impl FnMut() -> bool {
        || false
    }

    /// Mac pass (2026-12-02): VRChat runs on a Mac under the engine, its caches in the engine's prefix, so Home's card and All tools'
    /// tile are there too (they were hidden behind `VRCHAT_RUNS_HERE`, false on a Mac). A test or a harness (the app's folders
    /// given) reads the VRChat folder under those folders, never the person's own nor the engine's.
    #[test]
    fn a_mac_offers_vrchat_s_cache_and_a_test_reads_only_its_own_folder() {
        assert!(HERE, "Windows, Linux and a Mac all have VRChat's cache on the computer");
        let roots = orbiters_core::paths::roots().expect("a test's own folders");
        let own = roots.local_data.join("LocalLow").join("VRChat").join("VRChat");
        std::fs::create_dir_all(&own).unwrap();
        assert_eq!(data_dir(), Some(own), "the test's own VRChat folder, never the engine's prefix nor the person's");
    }

    /// Only the cache folders are found, and their sizes by kind; cleaning removes what is inside them, keeps each folder and
    /// never touches settings, logs, OSC or avatars.
    #[test]
    fn only_vrchat_s_caches_are_measured_and_cleaned() {
        let (_dir, data) = stand_in();
        let plan = plan_of(&data);
        let names: Vec<_> = plan.roots.iter().map(|r| r.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["Cache-WindowsPlayer", "TextureCache-WindowsPlayer", "HTTPCache-WindowsPlayer"]);
        assert_eq!(measure(&plan.roots), vec![(Kind::WorldsAndAvatars, 4100), (Kind::Pictures, 500), (Kind::Web, 50)]);
        assert_eq!(clean(&plan, &mut never()), Cleaned { freed: 4650, ..Default::default() });
        assert_eq!(measure(&plan.roots).iter().map(|s| s.1).sum::<u64>(), 0);
        for kept in ["config.json", "LocalAvatarData/usr_x/avtr_y", "OSC/usr_x/Avatars/avtr_y.json", "output_log_2026-12-01.txt", "Avatars/kept"] {
            assert!(data.join(kept).is_file(), "{kept} kept");
        }
        for folder in ["Cache-WindowsPlayer", "TextureCache-WindowsPlayer", "HTTPCache-WindowsPlayer"] {
            assert!(data.join(folder).is_dir(), "{folder} itself stays");
        }
    }

    /// Review 2, C01: a cache folder replaced after it was measured (another directory now at its path) is not cleaned: the
    /// measure named a directory by its identity, and the new one is not it. Nothing in it goes.
    #[test]
    fn a_folder_replaced_after_the_measure_is_never_cleaned() {
        let (dir, data) = stand_in();
        let plan = plan_of(&data);
        let cache = data.join("Cache-WindowsPlayer");
        std::fs::rename(&cache, dir.path().join("moved-away")).unwrap();
        std::fs::create_dir_all(cache.join("someone-elses")).unwrap();
        std::fs::write(cache.join("someone-elses/file"), b"keep").unwrap();
        let result = clean(&plan, &mut never());
        assert!(result.changed, "{result:?}");
        assert!(cache.join("someone-elses/file").is_file(), "the directory never measured keeps its files");
        assert!(dir.path().join("moved-away/abc/1/__data").is_file(), "nor is the measured one followed where it went");
    }

    /// Review 2, C01: `cache_directory` in VRChat's config moves the worlds and avatars elsewhere: that folder is neither measured
    /// as VRChat's own nor cleaned; what is in VRChat's own folder still is, and the measure says why the rest is not there.
    #[test]
    fn a_cache_moved_by_config_is_never_cleaned_here() {
        let (dir, data) = stand_in();
        let elsewhere = dir.path().join("Big drive");
        std::fs::create_dir_all(elsewhere.join("Cache-WindowsPlayer/x")).unwrap();
        std::fs::write(elsewhere.join("Cache-WindowsPlayer/x/__data"), vec![1u8; 900]).unwrap();
        std::fs::write(data.join("config.json"), serde_json::json!({ "cache_directory": elsewhere }).to_string()).unwrap();
        let (found, moved) = roots(&data);
        assert!(moved);
        assert!(found.iter().all(|r| r.kind != Kind::WorldsAndAvatars), "{found:?}");
        let plan = Plan { id: 1, roots: found };
        clean(&plan, &mut never());
        assert!(elsewhere.join("Cache-WindowsPlayer/x/__data").is_file(), "the moved cache is VRChat's to clean");
        assert!(data.join("Cache-WindowsPlayer/abc/1/__data").is_file(), "nor the old one beside its config");
        assert!(!data.join("TextureCache-WindowsPlayer/t1").exists(), "the pictures in VRChat's own folder are cleaned");
    }

    /// Review 2, C02: VRChat running before the clean: nothing goes; VRChat appearing during it: it stops there.
    #[test]
    fn a_clean_never_runs_beside_vrchat() {
        let (_dir, data) = stand_in();
        let plan = plan_of(&data);
        let result = clean(&plan, &mut || true);
        assert!(result.stopped && result.freed == 0, "{result:?}");
        assert!(data.join("Cache-WindowsPlayer/abc/1/__data").is_file());
        // Appearing once the worlds and avatars are cleaned: asked again before the next folder, and the clean stops there.
        let mut looks = 0;
        let mut running = || {
            looks += 1;
            looks > 2
        };
        let result = clean(&plan, &mut running);
        assert!(result.stopped && result.freed == 4100, "{result:?}");
        assert!(data.join("TextureCache-WindowsPlayer/t1").is_file() && data.join("HTTPCache-WindowsPlayer/h1").is_file(), "the rest stays");
    }

    #[test]
    fn sizes_read_as_people_read_them() {
        assert_eq!(bytes_said(3 * 1024 * 1024 * 1024 + 300 * 1024 * 1024), "3.3 GB");
        assert_eq!(bytes_said(45 * 1024 * 1024), "45 MB");
        assert_eq!(bytes_said(2048), "2 KB");
    }
}
