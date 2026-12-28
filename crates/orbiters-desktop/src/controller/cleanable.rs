//! Orbiters' own caches in Quick clean's checklist (batch 1201 C rounds 4 and 6): each its own row, with its size and what
//! removing it costs. They are Orbiters' regenerable data (made again or downloaded again when needed), so emptying one is safe
//! at any time, VRChat running or not.
//!
//! A row is one registration in [`PARTS`]: something that measures and empties, behind [`Cleanable`] ([`Fns`] makes one of two
//! functions, [`Folders`] of folders in the app's cache folder, [`OldFiles`] of files older than so many days).
//!
//! Not offered, on purpose: the speech models (they are N4N0's installed voice, not a cache: Settings › Voice removes them),
//! Unity's Orbiters cache (a project's Library may be a link into it: the projects' own rule decides, not this list), the
//! window's own working files (an edit or a drag under way), VRChat's `LocalAvatarData` and `OSC` (settings, not caches).

use super::Controller;
use orbiters_i18n::mark;
use std::path::{Path, PathBuf};

/// The avatar search's row (Orbiters' own cache of it, `controller::avatar_cache`).
pub const AVATAR_SEARCH_ID: &str = "avatar-search";
pub const AVATAR_SEARCH: &str = mark("Avatar search (Orbiters)");
/// A part emptied but for entries in use.
pub const PARTLY: &str = mark("{size} freed; {count} could not be removed (in use).");

/// A part of Orbiters' own data that Quick clean shows and empties; `C` is what it is measured and emptied with (the
/// service's controller).
pub trait Cleanable<C: ?Sized>: Sync {
    /// Its stable name, what the person's choice keeps.
    fn id(&self) -> &'static str;
    /// Its row's name (English, marked for translation).
    fn title(&self) -> &'static str;
    /// What removing it costs, in one short honest line (English, marked).
    fn cost(&self) -> &'static str;
    /// Ticked before the person chooses.
    fn default_on(&self) -> bool {
        false
    }
    /// Its size on disk now.
    fn measure(&self, c: &C) -> u64;
    /// Empties it, safe at any time: the bytes freed, and how many entries could not go.
    fn empty(&self, c: &C) -> (u64, u64) {
        self.empty_reporting(c, &mut |_| {})
    }
    /// [`Cleanable::empty`], telling `freed` the bytes of each entry as it goes (batch 1214: Quick clean's progress bar moves
    /// while a large folder of Orbiters' empties, not only once it is done). A part that cannot tell says it all at the end.
    fn empty_reporting(&self, c: &C, freed: &mut dyn FnMut(u64)) -> (u64, u64);
}

/// A part from a measuring and an emptying function (`empty` tells its callback each entry's bytes as it goes).
pub struct Fns<C: ?Sized + 'static> {
    pub id: &'static str,
    pub title: &'static str,
    pub cost: &'static str,
    pub measure: fn(&C) -> u64,
    pub empty: fn(&C, &mut dyn FnMut(u64)) -> (u64, u64),
}

impl<C: ?Sized + 'static> Cleanable<C> for Fns<C> {
    fn id(&self) -> &'static str {
        self.id
    }
    fn title(&self) -> &'static str {
        self.title
    }
    fn cost(&self) -> &'static str {
        self.cost
    }
    fn measure(&self, c: &C) -> u64 {
        (self.measure)(c)
    }
    fn empty_reporting(&self, c: &C, freed: &mut dyn FnMut(u64)) -> (u64, u64) {
        (self.empty)(c, freed)
    }
}

/// Folders of the app's cache folder (`root`, in a test the test's own), emptied of what is in them (they stay).
pub struct Folders {
    pub id: &'static str,
    pub title: &'static str,
    pub cost: &'static str,
    pub names: &'static [&'static str],
    pub root: fn() -> PathBuf,
}

impl<C: ?Sized> Cleanable<C> for Folders {
    fn id(&self) -> &'static str {
        self.id
    }
    fn title(&self) -> &'static str {
        self.title
    }
    fn cost(&self) -> &'static str {
        self.cost
    }
    fn measure(&self, _: &C) -> u64 {
        let root = (self.root)();
        self.names.iter().map(|n| size_of(&root.join(n))).sum()
    }
    fn empty_reporting(&self, _: &C, freed: &mut dyn FnMut(u64)) -> (u64, u64) {
        let root = (self.root)();
        self.names.iter().map(|n| empty_dir_reporting(&root.join(n), freed)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    }
}

/// The files directly in a folder last changed more than `days` ago (the app's logs).
pub struct OldFiles {
    pub id: &'static str,
    pub title: &'static str,
    pub cost: &'static str,
    pub days: u64,
    pub dir: fn() -> PathBuf,
}

impl<C: ?Sized> Cleanable<C> for OldFiles {
    fn id(&self) -> &'static str {
        self.id
    }
    fn title(&self) -> &'static str {
        self.title
    }
    fn cost(&self) -> &'static str {
        self.cost
    }
    fn measure(&self, _: &C) -> u64 {
        old_files(&(self.dir)(), self.days, std::time::SystemTime::now()).iter().map(|(_, b)| b).sum()
    }
    fn empty_reporting(&self, _: &C, freed: &mut dyn FnMut(u64)) -> (u64, u64) {
        remove_older_reporting(&(self.dir)(), self.days, std::time::SystemTime::now(), freed)
    }
}

/// Whether `meta` is a link of any kind (a symbolic link, a junction): never followed.
fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

/// What `dir` holds: its files, in its folders too; links neither followed nor counted.
pub fn size_of(dir: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(dir) else { return 0 };
    if is_link(&meta) || !meta.is_dir() {
        return 0;
    }
    let mut total = 0;
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = entry.path().symlink_metadata() else { continue };
        if is_link(&m) {
            continue;
        }
        total += if m.is_dir() { size_of(&entry.path()) } else { m.len() };
    }
    total
}

/// Empties `dir` (it stays): (freed, could not go). A link inside goes as a link, never what it points to; a link as
/// `dir` itself is left alone.
pub fn empty_dir(dir: &Path) -> (u64, u64) {
    empty_dir_reporting(dir, &mut |_| {})
}

/// [`empty_dir`], telling `freed` each removed file's bytes as it goes.
pub fn empty_dir_reporting(dir: &Path, freed_now: &mut dyn FnMut(u64)) -> (u64, u64) {
    let Ok(meta) = std::fs::symlink_metadata(dir) else { return (0, 0) };
    if is_link(&meta) || !meta.is_dir() {
        return (0, 0);
    }
    let (mut freed, mut failed) = (0, 0);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(m) = path.symlink_metadata() else { continue };
        if is_link(&m) {
            // A link: removed as itself (a directory junction with remove_dir, a file link with remove_file).
            if std::fs::remove_dir(&path).or_else(|_| std::fs::remove_file(&path)).is_err() {
                failed += 1;
            }
        } else if m.is_dir() {
            let (f, n) = empty_dir_reporting(&path, freed_now);
            freed += f;
            failed += n;
            if std::fs::remove_dir(&path).is_err() && n == 0 {
                failed += 1;
            }
        } else if std::fs::remove_file(&path).is_ok() {
            freed += m.len();
            freed_now(m.len());
        } else {
            failed += 1;
        }
    }
    (freed, failed)
}

/// Whether `name` is one of the app's own logs (review C4): what its processes write in the logs folder (`n4n0.log`, `n4n0.3.log`,
/// `notices.log`, `<process>.old.log`, `camera-events.jsonl`, `fps-test-report.txt`…). Anything else found there is not the app's to
/// remove, however old.
pub fn app_log_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".log") || name.ends_with(".jsonl") || name == "fps-test-report.txt"
}

/// The logs folder `dir`, held while it is read and emptied (review C4): only a plain folder of its own (no link or junction, which
/// could lead to a shared archive), named by a full path, and not a drive's root or a folder right under one (a broad override).
fn logs_root(dir: &Path) -> Option<super::vrchat_cache::Held> {
    if !dir.is_absolute() || dir.parent().and_then(Path::parent).is_none() {
        return None;
    }
    super::vrchat_cache::Held::open(dir).ok()
}

/// The app's logs ([`app_log_name`]) directly in the logs folder `dir` last changed more than `days` before `now`, with their sizes
/// (links left out); none when `dir` is no plain logs folder ([`logs_root`]).
pub fn old_files(dir: &Path, days: u64, now: std::time::SystemTime) -> Vec<(PathBuf, u64)> {
    if logs_root(dir).is_none() {
        return Vec::new();
    }
    old_files_in(dir, days, now)
}

fn old_files_in(dir: &Path, days: u64, now: std::time::SystemTime) -> Vec<(PathBuf, u64)> {
    let cut = std::time::Duration::from_secs(days * 86_400);
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            if !app_log_name(&e.file_name().to_string_lossy()) {
                return None;
            }
            let m = e.path().symlink_metadata().ok()?;
            let old = now.duration_since(m.modified().ok()?).is_ok_and(|age| age > cut);
            (m.is_file() && !is_link(&m) && old).then(|| (e.path(), m.len()))
        })
        .collect()
}

/// Removes [`old_files`]: (freed, could not go).
pub fn remove_older(dir: &Path, days: u64, now: std::time::SystemTime) -> (u64, u64) {
    remove_older_reporting(dir, days, now, &mut |_| {})
}

/// [`remove_older`], telling `freed` each removed file's bytes as it goes. The folder is held from the listing to the last removal
/// and checked to be the very one listed before each (as VRChat's caches are): on Windows it cannot be moved or replaced meanwhile.
pub fn remove_older_reporting(dir: &Path, days: u64, now: std::time::SystemTime, freed: &mut dyn FnMut(u64)) -> (u64, u64) {
    let Some(held) = logs_root(dir) else { return (0, 0) };
    let (Ok(id), Ok(at)) = (held.id(), held.final_path()) else { return (0, 0) };
    let same = || held.id().is_ok_and(|now| now == id) && held.final_path().is_ok_and(|p| p == at);
    let files = old_files_in(dir, days, now);
    let mut out = (0, 0);
    for (path, bytes) in files {
        if !same() || path.symlink_metadata().map_or(true, |m| !m.is_file() || is_link(&m)) {
            out.1 += 1;
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            freed(bytes);
            out.0 += bytes;
        } else {
            out.1 += 1;
        }
    }
    out
}

fn avatar_search_measure(c: &Controller) -> u64 {
    c.measure_avatar_cache().bytes
}

fn avatar_search_empty(c: &Controller, freed: &mut dyn FnMut(u64)) -> (u64, u64) {
    let e = c.empty_avatar_cache_reporting(freed);
    (e.freed, e.failed)
}

fn cache_root() -> PathBuf {
    orbiters_core::paths::cache_dir()
}

fn logs() -> PathBuf {
    orbiters_core::paths::logs_dir()
}

/// The registered parts, in their rows' order, after VRChat's and the recordings.
pub static PARTS: &[&dyn Cleanable<Controller>] = &[
    &Fns {
        id: AVATAR_SEARCH_ID,
        title: AVATAR_SEARCH,
        cost: mark("Your next avatar search waits for VRChat and the search sites again."),
        measure: avatar_search_measure,
        empty: avatar_search_empty,
    },
    &Folders {
        id: "world-pictures",
        title: mark("World and capture pictures"),
        cost: mark("Downloaded again the next time a page shows them."),
        names: &["worlds", "captures"],
        root: cache_root,
    },
    &Folders {
        id: "gallery-thumbnails",
        title: mark("Gallery thumbnails"),
        cost: mark("Made again from your pictures when the galleries show them; your pictures stay."),
        names: &["thumbs-v2", "small-3d", "home-stills", "home-standing", orbiters_projects::character::packed::Folders::NAME, orbiters_project_sync::pictures::FOLDER],
        root: cache_root,
    },
    &Folders {
        id: "3d-worlds",
        title: mark("3D worlds downloaded"),
        cost: mark("A 3D world downloads again the next time you open it."),
        names: &["3d-worlds"],
        root: cache_root,
    },
    &OldFiles {
        id: "old-logs",
        title: mark("Logs older than two weeks"),
        cost: mark("Orbiters' notes of what went wrong: they help when you report a problem."),
        days: 14,
        dir: logs,
    },
];

/// What emptying a part came to, said.
pub fn said(freed: u64, failed: u64) -> String {
    let size = super::vrchat_cache::bytes_said(freed);
    if failed == 0 {
        orbiters_i18n::fill(orbiters_i18n::tr(super::quick_clean::DONE), &[("size", &size)])
    } else {
        orbiters_i18n::fill(orbiters_i18n::tr(PARTLY), &[("size", &size), ("count", &failed)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let dir = crate::pages::test_root().join(format!("cleanable-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn file(path: &Path, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![7u8; bytes]).unwrap();
    }

    /// Every folder row measures and empties only its own folders (they stay), nested folders included; what is beside them stays.
    #[test]
    fn a_folder_row_empties_only_its_folders() {
        let s = scratch("folders");
        file(&s.0.join("worlds/web/wrld_a.json"), 100);
        file(&s.0.join("captures/a.img"), 50);
        file(&s.0.join("thumbs-v2/b.qoi"), 30);
        file(&s.0.join("settings-like.json"), 9);
        thread_local!(static ROOT: std::cell::RefCell<PathBuf> = const { std::cell::RefCell::new(PathBuf::new()) });
        ROOT.with(|r| *r.borrow_mut() = s.0.clone());
        fn root() -> PathBuf {
            ROOT.with(|r| r.borrow().clone())
        }
        let pictures = Folders { id: "world-pictures", title: "", cost: "", names: &["worlds", "captures"], root };
        assert_eq!(Cleanable::<()>::measure(&pictures, &()), 150);
        assert_eq!(Cleanable::<()>::empty(&pictures, &()), (150, 0));
        // Batch 1214: the progress bar hears each file as it goes, and they add up to what was freed.
        file(&s.0.join("worlds/web/wrld_b.json"), 70);
        file(&s.0.join("captures/c.img"), 30);
        let mut heard = Vec::new();
        assert_eq!(Cleanable::<()>::empty_reporting(&pictures, &(), &mut |b| heard.push(b)), (100, 0));
        heard.sort_unstable();
        assert_eq!(heard, [30, 70], "one report per file removed");
        assert_eq!(Cleanable::<()>::measure(&pictures, &()), 0);
        assert!(s.0.join("worlds").is_dir() && s.0.join("captures").is_dir(), "the folders stay");
        assert!(s.0.join("thumbs-v2/b.qoi").is_file() && s.0.join("settings-like.json").is_file(), "the rest stays");
        let missing = Folders { id: "x", title: "", cost: "", names: &["nothing-here"], root };
        assert_eq!((Cleanable::<()>::measure(&missing, &()), Cleanable::<()>::empty(&missing, &())), (0, (0, 0)));
    }

    /// Only the logs older than the row's days go.
    #[test]
    fn only_old_logs_go() {
        let s = scratch("logs");
        file(&s.0.join("old.log"), 40);
        file(&s.0.join("new.log"), 60);
        let old = std::fs::File::options().write(true).open(s.0.join("old.log")).unwrap();
        old.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(20 * 86_400)).unwrap();
        drop(old);
        let now = std::time::SystemTime::now();
        assert_eq!(old_files(&s.0, 14, now).iter().map(|(_, b)| *b).sum::<u64>(), 40);
        assert_eq!(remove_older(&s.0, 14, now), (40, 0));
        assert!(!s.0.join("old.log").exists() && s.0.join("new.log").is_file());
    }

    /// Review C4: only the app's own logs go, and only from a plain logs folder: a logs folder that is a junction to a shared archive
    /// yields nothing (what it leads to stays), files of other names stay however old, and a relative or drive-root folder is refused.
    #[test]
    fn old_logs_never_leave_the_app_s_own_logs() {
        let s = scratch("logs-scope");
        let logs = s.0.join("logs");
        let aged = |p: &Path| {
            let f = std::fs::File::options().write(true).open(p).unwrap();
            f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400)).unwrap();
        };
        for name in ["n4n0.2.log", "notices.log", "camera-events.jsonl", "family.jpg", "project.blend", "qr-test-sender.txt"] {
            file(&logs.join(name), 10);
            aged(&logs.join(name));
        }
        let now = std::time::SystemTime::now();
        let mut names: Vec<String> = old_files(&logs, 14, now).iter().map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["camera-events.jsonl", "n4n0.2.log", "notices.log"]);
        assert_eq!(remove_older(&logs, 14, now), (30, 0));
        for kept in ["family.jpg", "project.blend", "qr-test-sender.txt"] {
            assert!(logs.join(kept).is_file(), "{kept} stays");
        }
        assert!(old_files(Path::new("logs"), 14, now).is_empty(), "a relative folder");
        assert!(old_files(&std::env::temp_dir().ancestors().last().unwrap().to_path_buf(), 14, now).is_empty(), "a drive's root");
        #[cfg(windows)]
        {
            let archive = s.0.join("archive");
            file(&archive.join("old-trip.log"), 10);
            aged(&archive.join("old-trip.log"));
            let link = s.0.join("linked-logs");
            assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&archive).output().unwrap().status.success());
            assert!(old_files(&link, 14, now).is_empty(), "a junction is never read");
            assert_eq!(remove_older(&link, 14, now), (0, 0));
            assert!(archive.join("old-trip.log").is_file(), "what it leads to stays");
            std::fs::remove_dir(&link).unwrap();
        }
    }

    /// Every part registered has a name, a cost line and a stable id; none is ticked before the person chooses.
    #[test]
    fn every_part_says_what_it_costs() {
        let mut ids = std::collections::HashSet::new();
        for p in PARTS {
            assert!(!p.title().is_empty() && !p.cost().is_empty() && ids.insert(p.id()), "{}", p.id());
            assert!(!p.default_on(), "{}", p.id());
        }
        assert!(ids.contains(AVATAR_SEARCH_ID));
    }

    #[test]
    fn what_a_part_freed_is_said() {
        assert_eq!(said(212_000_000, 0), "202 MB freed.");
        assert_eq!(said(1_048_576, 2), "1 MB freed; 2 could not be removed (in use).");
    }
}
