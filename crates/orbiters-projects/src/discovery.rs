use orbiters_i18n::tr;
use crate::avatars::{self, Avatar, SceneCache};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Kind {
    Avatars,
    Worlds,
    Vrchat,
    #[default]
    Unity,
}
impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Avatars => tr("Avatars"),
            Self::Worlds => tr("Worlds"),
            Self::Vrchat => "VRChat",
            Self::Unity => "Unity",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Project {
    pub path: PathBuf,
    pub name: String,
    pub unity: String,
    pub kind: Kind,
    pub modified: u64,
    /// On the page's list ([`crate::gallery`], a Unity 6 trial's own record), not only found on a disk.
    pub registered: bool,
    /// Creator Companion or ALCOM list it.
    #[serde(default)]
    pub shared: bool,
    pub missing: bool,
    pub avatars: Vec<Avatar>,
    /// The worlds its scenes were uploaded as (`wrld_…` blueprint IDs), with My World's thumbnail when it keeps one.
    #[serde(default)]
    pub worlds: Vec<Avatar>,
}

/// A scan's projects, shared: a scan is handed on at each of its steps, and what is handed on is not copied (PRJ-11). Changing them
/// copies them first when somebody else has them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "Vec<Project>", into = "Vec<Project>")]
pub struct Projects(Arc<Vec<Project>>);

impl From<Vec<Project>> for Projects {
    fn from(list: Vec<Project>) -> Self {
        Self(Arc::new(list))
    }
}
impl From<Projects> for Vec<Project> {
    fn from(projects: Projects) -> Self {
        Arc::unwrap_or_clone(projects.0)
    }
}
impl FromIterator<Project> for Projects {
    fn from_iter<T: IntoIterator<Item = Project>>(list: T) -> Self {
        Vec::from_iter(list).into()
    }
}
impl IntoIterator for Projects {
    type Item = Project;
    type IntoIter = std::vec::IntoIter<Project>;
    fn into_iter(self) -> Self::IntoIter {
        Vec::from(self).into_iter()
    }
}
impl<'a> IntoIterator for &'a Projects {
    type Item = &'a Project;
    type IntoIter = std::slice::Iter<'a, Project>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl std::ops::Deref for Projects {
    type Target = Vec<Project>;
    fn deref(&self) -> &Vec<Project> {
        &self.0
    }
}
impl std::ops::DerefMut for Projects {
    fn deref_mut(&mut self) -> &mut Vec<Project> {
        Arc::make_mut(&mut self.0)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Scan {
    pub projects: Projects,
    pub last_full: u64,
    pub full_scan_ms: u64,
    pub directories: u64,
    pub warnings: Vec<String>,
    /// Creator Companion's or ALCOM's project list is on this computer.
    #[serde(default)]
    pub companion: bool,
    #[serde(skip)]
    pub status: String,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}
pub fn stamp(path: &Path) -> u64 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}
pub fn fingerprint(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos().min(u64::MAX as u128) as u64)
}
/// How a folder's name is compared, as this system's disks do by default: whatever its case and separators on Windows, its case on a
/// Mac, its very name elsewhere. A name alone does not tell two folders apart where a disk does otherwise ([`same`]).
pub fn key(path: &Path) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        return path.to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\").trim_end_matches('\\').to_lowercase();
    }
    match path.to_str() {
        Some(text) => text.trim_end_matches('/').into(),
        None => path.as_os_str().as_encoded_bytes().escape_ascii().to_string(),
    }
}

/// Whether two paths are one project's: the same however they are spelled, but not two folders whose names differ only by case
/// where a disk keeps those apart.
pub fn same(a: &Path, b: &Path) -> bool {
    key(a) == key(b) && !apart(a, b)
}

/// Two folders there, whatever their names say.
fn apart(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| if cfg!(windows) { p.to_string_lossy().replace('/', "\\") } else { p.to_string_lossy().into_owned() };
    plain(a) != plain(b) && crate::owned::id_of(a).ok().zip(crate::owned::id_of(b).ok()).is_some_and(|(a, b)| a != b)
}

/// For tests: a folder whose disk keeps names that differ by case apart, where this computer can make one.
#[cfg(test)]
pub(crate) fn by_case(dir: &Path) -> bool {
    std::fs::create_dir_all(dir).unwrap();
    #[cfg(windows)]
    let _ = std::process::Command::new("fsutil.exe").args(["file", "setCaseSensitiveInfo"]).arg(dir).arg("enable").output();
    std::fs::create_dir(dir.join("probe")).unwrap();
    let apart = !dir.join("PROBE").exists();
    std::fs::remove_dir(dir.join("probe")).unwrap();
    apart
}

pub fn parse_version(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.trim().strip_prefix("m_EditorVersion:").map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned))
}
pub fn manifest_kind(text: &str) -> Kind {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return Kind::Unity };
    let has = |name: &str| ["locked", "dependencies"].iter().any(|section| v[section].as_object().is_some_and(|m| m.contains_key(name)));
    if has("com.vrchat.avatars") {
        Kind::Avatars
    } else if has("com.vrchat.worlds") {
        Kind::Worlds
    } else if ["locked", "dependencies"].iter().any(|s| v[s].as_object().is_some_and(|m| m.keys().any(|k| k.starts_with("com.vrchat.")))) {
        Kind::Vrchat
    } else {
        Kind::Unity
    }
}
pub fn decode_registry_path(bytes: &[u8]) -> Option<PathBuf> {
    let bytes = &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())];
    let s = std::str::from_utf8(bytes).ok()?.trim();
    (!s.is_empty()).then(|| PathBuf::from(s))
}
pub fn skip_dir(name: &str) -> bool {
    const SKIPPED: [&str; 10] = ["windows", "programdata", "$recycle.bin", "system volume information", "appdata", "library", "temp", "logs", "obj", "node_modules"]; // i18n: not shown (folder names and a macOS query the scan skips or asks for)
    SKIPPED.iter().any(|s| name.eq_ignore_ascii_case(s))
        || name.get(..13).is_some_and(|n| n.eq_ignore_ascii_case("program files"))
        // Dot-folders, on every system (PROJECTS-9, Enzo 2026-11-19: "Yes"): caches, tools' state, test stand-ins.
        || name.starts_with('.')
        || (cfg!(target_os = "macos") && mac_only_skip(&name.to_ascii_lowercase()))
}
/// Hidden folders (the Trash, Spotlight's and Time Machine's, a shell's caches) and what the Finder shows as one file: an
/// application or a photo library, never a place for a Unity project. A Unity project's own `Library` is never reached,
/// since a walk stops at a project's folder.
fn mac_only_skip(name: &str) -> bool {
    cfg!(target_os = "macos") && (name.starts_with('.') || [".app", ".framework", ".bundle", ".photoslibrary", ".musiclibrary", ".tvlibrary"].iter().any(|x| name.ends_with(x)))
}
/// Whether reading this folder makes macOS ask the person for permission in the app's name: the folders of the home
/// folder it guards (its Library is left out anyway, and Spotlight answers for all of them without asking anybody).
pub(crate) fn asks_permission(path: &Path) -> bool {
    cfg!(target_os = "macos")
        && path.parent().is_some_and(|parent| orbiters_home::home_dir().as_deref() == Some(parent))
        && path.file_name().is_some_and(|n| ["Desktop", "Documents", "Downloads", "Movies", "Music", "Pictures"].iter().any(|g| n == *g)) // i18n: not shown (folder names and a macOS query the scan skips or asks for)
}
pub use crate::owned::is_link;
pub fn is_project(path: &Path) -> bool {
    path.join("ProjectSettings/ProjectVersion.txt").is_file() && !unfinished_copy(path)
}
/// Whether `path` is a copy still being made (or cut short): its marker names this very folder. An older version's
/// empty marker counts too; one naming another folder (copied, restored) does not.
pub(crate) fn unfinished_copy(path: &Path) -> bool {
    let marker = path.join(crate::templates::INCOMPLETE);
    match std::fs::read(&marker) {
        Ok(bytes) if bytes.is_empty() => true,
        Ok(bytes) => serde_json::from_slice::<crate::templates::Marker>(&bytes).is_ok_and(|m| match m.folder {
            // The very folder the copy made, by identity when the marker has it, wherever it is now: renamed, or its disk under another
            // letter (PRJ-8). A project restored at its place with the marker, or a copy of the folder, is another folder.
            Some(id) => crate::owned::is_same(path, id),
            None => key(&m.destination) == key(path),
        }),
        Err(_) => false,
    }
}
pub fn describe(path: PathBuf, registered: bool, _scenes: &mut SceneCache) -> Project {
    let unity = std::fs::read_to_string(path.join("ProjectSettings/ProjectVersion.txt")).ok().and_then(|s| parse_version(&s)).unwrap_or_default();
    let kind = std::fs::read_to_string(path.join("Packages/vpm-manifest.json")).map(|s| manifest_kind(&s)).unwrap_or_default();
    let modified = [path.clone(), path.join("Assets"), path.join("Packages/vpm-manifest.json"), path.join("ProjectSettings/ProjectVersion.txt")]
        .iter()
        .map(|p| stamp(p))
        .max()
        .unwrap_or(0);
    let avatars = vec![];
    Project {
        name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        missing: !is_project(&path),
        path,
        unity,
        kind,
        modified,
        registered,
        shared: false,
        avatars,
        worlds: vec![],
    }
}
/// What the scenes of the projects held when they were last read, so that one that did not change is not read again. The scan's own
/// (PRJ-11: it was part of what a scan hands on, 1 MB copied at each step), in a file of its own.
struct Scenes {
    cache: SceneCache,
    /// What was read of its file.
    kept: u64,
}

impl Scenes {
    fn file() -> PathBuf {
        crate::data_dir().join("unity-scenes.json")
    }

    fn load() -> Scenes {
        #[derive(Deserialize)]
        struct Before {
            scenes: SceneCache,
        }
        let kept = || serde_json::from_slice(&std::fs::read(Self::file()).ok()?).ok();
        // Up to 0.3.10 it was with the projects.
        let before = || Some(serde_json::from_slice::<Before>(&std::fs::read(crate::data_dir().join("unity-projects.json")).ok()?).ok()?.scenes);
        let (cache, kept) = match kept() {
            Some(cache) => (cache, true),
            None => (before().unwrap_or_default(), false),
        };
        let kept = if kept { sum(&cache) } else { 0 };
        Scenes { cache, kept }
    }

    /// Forgets the scenes of what is not among `projects` any more (PRJ-12).
    fn keep_only(&mut self, projects: &[Project]) {
        let there: HashSet<&Path> = projects.iter().map(|p| p.path.as_path()).collect();
        self.cache.retain(|scene, _| scene.ancestors().any(|a| there.contains(a)));
    }

    fn save(&mut self) {
        let now = sum(&self.cache);
        if now != self.kept && crate::write_json(&Self::file(), &self.cache).is_ok() {
            self.kept = now;
        }
    }
}

/// Differs when what a cache holds does.
fn sum(cache: &SceneCache) -> u64 {
    use std::hash::{Hash, Hasher};
    cache.iter().fold(cache.len() as u64 + 1, |sum, (path, scene)| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (path, scene.modified, scene.len, scene.avatars.len(), &scene.dependencies).hash(&mut h);
        sum.wrapping_add(h.finish())
    })
}

pub fn cached() -> Scan {
    std::fs::read(crate::data_dir().join("unity-projects.json")).ok().and_then(|s| serde_json::from_slice(&s).ok()).unwrap_or_default()
}

pub fn seeds(registered: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = registered.to_vec();
    if let Some(dir) = crate::hub_data_dir() {
        if let Ok(text) = std::fs::read_to_string(dir.join("projects-v1.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                collect_paths(&v, &mut paths);
            }
        }
        // The folder Unity Hub makes new projects in: disks are not walked as widely here as on Windows.
        #[cfg(target_os = "macos")]
        if let Ok(text) = std::fs::read_to_string(dir.join("projectDir.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                collect_paths(&v, &mut paths);
            }
        }
    }
    // A harness's private Hub/VCC lists are its complete environment; never augment them from the real editor.
    if orbiters_core::paths::roots().is_some() {
        return paths;
    }
    #[cfg(target_os = "macos")]
    if let Some(prefs) = orbiters_home::home_dir().map(|h| h.join("Library/Preferences/com.unity3d.UnityEditor5.x.plist")) {
        paths.extend(recent_projects(&prefs));
    }
    #[cfg(windows)]
    {
        if let Ok(k) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey(r"Software\Unity Technologies\Unity Editor 5.x") {
            for (n, v) in k.enum_values().flatten() {
                if n.starts_with("RecentlyUsedProjectPaths-") && v.vtype == winreg::enums::REG_BINARY {
                    if let Some(p) = decode_registry_path(&v.bytes) {
                        paths.push(p);
                    }
                }
            }
        }
    }
    paths
}
/// What Unity's editor keeps of its recent projects, on the Mac in its preferences (`RecentlyUsedProjectPaths-<n>`).
#[cfg(target_os = "macos")]
fn recent_projects(prefs: &Path) -> Vec<PathBuf> {
    let Ok(all) = plist::Value::from_file(prefs) else { return vec![] };
    let Some(all) = all.into_dictionary() else { return vec![] };
    all.iter().filter(|(k, _)| k.starts_with("RecentlyUsedProjectPaths-")).filter_map(|(_, v)| v.as_string().map(PathBuf::from)).collect()
}
fn collect_paths(v: &serde_json::Value, paths: &mut Vec<PathBuf>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, v) in m {
                let p = PathBuf::from(k);
                if p.is_absolute() {
                    paths.push(p);
                }
                collect_paths(v, paths);
            }
        }
        serde_json::Value::Array(a) => {
            for v in a {
                collect_paths(v, paths);
            }
        }
        serde_json::Value::String(s) => {
            let p = PathBuf::from(s);
            if p.is_absolute() {
                paths.push(p);
            }
        }
        _ => {}
    }
}
pub fn fixed_disks() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
        (0..26)
            .filter_map(|i| {
                if unsafe { GetLogicalDrives() } & (1 << i) == 0 {
                    return None;
                }
                let s = format!("{}:\\", (b'A' + i) as char);
                let w: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
                (unsafe { GetDriveTypeW(windows::core::PCWSTR(w.as_ptr())) } == 3).then(|| PathBuf::from(s))
            })
            .collect()
    }
    #[cfg(target_os = "macos")]
    {
        crate::mac::fixed_disks()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        vec![]
    }
}
/// Where a walk of the disks starts. On the Mac the startup disk holds nothing of the person's outside `/Users`, and
/// walking another volume makes the system ask for permission (it guards external disks): that waits for a press on
/// Refresh, Spotlight finding what it has indexed there meanwhile.
fn scan_roots(_force: bool) -> Vec<PathBuf> {
    if let Some(roots) = orbiters_core::paths::roots() {
        return vec![roots.documents.clone()];
    }
    #[cfg(target_os = "macos")]
    return mac_scan_roots(_force, fixed_disks);
    #[cfg(not(target_os = "macos"))]
    fixed_disks()
}

#[cfg(target_os = "macos")]
fn mac_scan_roots(force: bool, disks: impl FnOnce() -> Vec<PathBuf>) -> Vec<PathBuf> {
    std::iter::once(PathBuf::from("/Users")).chain(if force { disks() } else { vec![] }.into_iter().filter(|disk| disk != Path::new("/"))).collect()
}
/// The projects Spotlight knows of, wherever they are: what a walk would find, instantly and without a permission
/// question for the folders macOS guards. Reading a project found in one is what makes it ask, and only then.
#[cfg(target_os = "macos")]
fn spotlight_projects() -> Vec<PathBuf> {
    projects_of_version_files(crate::mac::spotlight("kMDItemFSName == 'ProjectVersion.txt'")) // i18n: not shown (folder names and a macOS query the scan skips or asks for)
}
/// The projects `<project>/ProjectSettings/ProjectVersion.txt` files name, without those a walk would not go to.
#[cfg(target_os = "macos")]
fn projects_of_version_files(files: Vec<PathBuf>) -> Vec<PathBuf> {
    files
        .into_iter()
        .filter(|f| f.ends_with("ProjectSettings/ProjectVersion.txt"))
        .filter_map(|f| f.parent()?.parent().map(Path::to_path_buf))
        .filter(|p| !p.components().any(|c| matches!(c, std::path::Component::Normal(n) if skip_dir(&n.to_string_lossy()))))
        .collect()
}
pub fn low_priority() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::*;
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    // The class macOS gives work that is not waited for, as the Finder's copies. No thread is made slower than that: the
    // class below it can take minutes to read a folder while the computer is busy.
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn pthread_set_qos_class_self_np(class: u32, relative_priority: i32) -> i32;
        }
        const QOS_CLASS_UTILITY: u32 = 0x11;
        // SAFETY: only changes the calling thread's class.
        unsafe {
            pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
        }
    }
}

/// Streams quick results before walking disks. No project/store mutation occurs here.
pub fn discover(mut scan: Scan, force: bool, cancel: &AtomicBool, publish: impl FnMut(&Scan)) -> anyhow::Result<Scan> {
    low_priority();
    let mut notify = publish;
    let mut checkpoint = Checkpoint::new(CHECKPOINT_EVERY);
    let mut publish = |scan: &Scan| {
        // Keep useful results across a window close while a large disk is still being enumerated: written now and then
        // (PROJECTS-7: it was the whole file, flushed to disk, at every step: ~740 times a scan with 400 projects), and
        // in full at the end.
        if !cancel.load(Ordering::Relaxed) && checkpoint.due(Instant::now()) {
            let _ = crate::write_json(&crate::data_dir().join("unity-projects.json"), scan);
        }
        notify(scan);
    };
    let mut scenes = Scenes::load();
    let listed = crate::gallery::listed(&crate::vcc_dir());
    scan.warnings = listed.warning.iter().cloned().collect();
    scan.companion = listed.companion;
    let registered = listed.projects;
    let mut known = Known { shared: listed.shared, ..Default::default() };
    let mut found = HashMap::new();
    for p in &registered {
        known.listed.insert(put(&mut found, p.clone()));
    }
    for p in &scan.projects {
        keep(&mut found, p.path.clone());
    }
    // Orbiters' own records: the Unity 6 trials, and copies that are not on the list, wherever they are.
    let app = crate::data_dir();
    for p in crate::unity6::trial::folders(&app) {
        known.trials.insert(keep(&mut found, p));
    }
    for p in crate::copies::folders(&app) {
        known.copies.insert(keep(&mut found, p));
    }
    rebuild(&mut scan, &found, &known);
    scenes.keep_only(&scan.projects);
    scan.status = tr("Finding nearby projects").into();
    publish(&scan);
    let seeds = seeds(&registered);
    let mut roots = HashSet::new();
    for p in &seeds {
        if is_project(p) {
            keep(&mut found, p.clone());
        }
        if let Some(parent) = p.parent() {
            roots.insert(parent.to_path_buf());
        }
    }
    // Copies that were cut short, found without a record of them.
    let mut cut = vec![];
    crate::walk::near(roots.into_iter(), Some(2), !force, cancel, |p| match unfinished_copy(&p) {
        true => cut.push(p),
        false => drop(keep(&mut found, p)),
    });
    rebuild(&mut scan, &found, &known);
    publish(&scan);
    let mut enriched = HashSet::new();
    enrich(&mut scan, &mut scenes.cache, cancel, &mut enriched, &mut publish);
    scenes.save();
    if force || now().saturating_sub(scan.last_full) >= 3600 {
        scan.status = tr("Scanning fixed local disks").into();
        publish(&scan);
        let start = Instant::now();
        #[cfg(target_os = "macos")]
        {
            for p in if orbiters_core::paths::roots().is_none() { spotlight_projects() } else { Vec::new() } {
                keep(&mut found, p);
            }
            rebuild(&mut scan, &found, &known);
            publish(&scan);
        }
        // What the last walk found of the folders that did not change since; Refresh looks at every one again.
        let folders = crate::data_dir().join("unity-folders.bin");
        let index = Arc::new(if force { Default::default() } else { crate::walk::Index::load(&folders) });
        let walked = crate::walk::disks(crate::walk::devices(scan_roots(force)), !force, &index, cancel, |p| match unfinished_copy(&p) {
            true => cut.push(p),
            false => drop(keep(&mut found, p)),
        });
        let _ = index.save(&folders, &walked.recorded, walked.cut);
        scan.warnings.extend(walked.warnings);
        scan.full_scan_ms = start.elapsed().as_millis() as u64;
        scan.directories = walked.folders;
        if !cancel.load(Ordering::Relaxed) {
            scan.last_full = now();
        }
        rebuild(&mut scan, &found, &known);
        publish(&scan);
        enrich(&mut scan, &mut scenes.cache, cancel, &mut enriched, &mut publish);
    }
    for p in cut {
        crate::copies::adopt(&crate::data_dir(), &p);
    }
    scenes.save();
    scan.status.clear();
    if !cancel.load(Ordering::Relaxed) {
        crate::write_json(&crate::data_dir().join("unity-projects.json"), &scan)?;
    }
    Ok(scan)
}
/// How often a scan writes what it found so far.
const CHECKPOINT_EVERY: Duration = Duration::from_secs(5);

/// Whether a scan's results are due to be written: the first time, then once per period.
struct Checkpoint {
    every: Duration,
    last: Option<Instant>,
}
impl Checkpoint {
    fn new(every: Duration) -> Self {
        Self { every, last: None }
    }
    fn due(&mut self, now: Instant) -> bool {
        let due = self.last.is_none_or(|last| now.saturating_duration_since(last) >= self.every);
        if due {
            self.last = Some(now);
        }
        due
    }
}

/// Whether a folder of `path` (it included) is a dot-folder, which the walk skips (PROJECTS-9).
fn in_dot_folder(path: &Path) -> bool {
    path.components().any(|c| matches!(c, std::path::Component::Normal(n) if n.to_string_lossy().starts_with('.')))
}

/// What is shown wherever it is, by its place among what was found.
#[derive(Default)]
struct Known {
    /// On Orbiters' page ([`crate::gallery`]).
    listed: HashSet<String>,
    /// Creator Companion or ALCOM list it ([`key`]).
    shared: HashSet<String>,
    /// Unity 6 trials, in the gallery by Orbiters' own record.
    trials: HashSet<String>,
    /// Copies that could not be listed yet.
    copies: HashSet<String>,
}

/// Where `p` is among what was found: by its name whatever its case, or, where a disk keeps two folders apart whose names differ
/// by case only, by its very name.
fn place(found: &HashMap<String, PathBuf>, p: &Path) -> String {
    let k = key(p);
    match found.get(&k) {
        Some(other) if apart(other, p) => format!("={}", p.to_string_lossy().replace('/', "\\")),
        _ => k,
    }
}

/// Puts `p` among what was found, in the place of another spelling of it.
fn put(found: &mut HashMap<String, PathBuf>, p: PathBuf) -> String {
    let k = place(found, &p);
    found.insert(k.clone(), p);
    k
}

/// The same, keeping the spelling that is there.
fn keep(found: &mut HashMap<String, PathBuf>, p: PathBuf) -> String {
    let k = place(found, &p);
    found.entry(k.clone()).or_insert(p);
    k
}

fn rebuild(scan: &mut Scan, found: &HashMap<String, PathBuf>, known: &Known) {
    let mut old: HashMap<String, _> = HashMap::new();
    for p in &scan.projects {
        // (A folder that differs by case only has its own, under its very name.)
        old.insert(place(found, &p.path), (p.avatars.clone(), p.worlds.clone()));
    }
    scan.projects = found
        .iter()
        // A project found earlier inside a dot-folder (a cache from before PROJECTS-9, a seed) is not proposed again;
        // one the person registered stays wherever it is.
        .filter(|(k, p)| known.listed.contains(*k) || (is_project(p) && (known.trials.contains(*k) || known.copies.contains(*k) || !in_dot_folder(p))))
        .map(|(k, p)| {
            let mut project = describe(p.clone(), known.listed.contains(k) || known.trials.contains(k), &mut SceneCache::new());
            project.shared = known.shared.contains(&key(p));
            (project.avatars, project.worlds) = old.get(k).cloned().unwrap_or_default();
            project
        })
        .collect();
    order(&mut scan.projects);
}

/// The list's order: the person's projects first, the latest changed first, ties by their place: the same order at every
/// look (found in a map, they came in any order, and a list kept from a run before was reshuffled by the next look).
fn order(projects: &mut [Project]) {
    projects.sort_by(|a, b| (std::cmp::Reverse(a.registered), std::cmp::Reverse(a.modified), &a.path).cmp(&(std::cmp::Reverse(b.registered), std::cmp::Reverse(b.modified), &b.path)));
}

#[cfg(test)]
#[test]
fn projects_changed_at_the_same_time_keep_one_order() {
    let project = |name: &str, registered: bool| {
        let mut p = describe(PathBuf::from(format!("C:/no-such-place/{name}")), registered, &mut SceneCache::new());
        p.modified = 1_797_739_434;
        p
    };
    let mut a = vec![project("Night Market World", false), project("Hoverboard Prop", false), project("Kitsune Avatar", true)];
    let mut b = vec![project("Kitsune Avatar", true), project("Hoverboard Prop", false), project("Night Market World", false)];
    order(&mut a);
    order(&mut b);
    let names = |l: &[Project]| l.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&a), ["Kitsune Avatar", "Hoverboard Prop", "Night Market World"]);
    assert_eq!(names(&a), names(&b), "whatever order they were found in");
}
fn enrich(scan: &mut Scan, scenes: &mut SceneCache, cancel: &AtomicBool, enriched: &mut HashSet<PathBuf>, publish: &mut impl FnMut(&Scan)) {
    for i in 0..scan.projects.len() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let p = &scan.projects[i];
        if !matches!(p.kind, Kind::Avatars | Kind::Worlds) || !enriched.insert(p.path.clone()) {
            continue;
        }
        let path = p.path.clone();
        scan.status = if p.kind == Kind::Worlds { tr!("Reading worlds in {project}", project = p.name) } else { tr!("Reading avatars in {project}", project = p.name) };
        publish(scan);
        let (items, complete) = avatars::in_project_until(&path, scenes, cancel);
        // A readable Assets root does not guarantee its subfolders, scenes or prefabs were readable.
        if !complete {
            continue;
        }
        let (worlds, avatars): (Vec<Avatar>, Vec<Avatar>) = items.into_iter().partition(Avatar::is_world);
        // (Nothing is copied, nor handed on again, for a project that shows what it showed.)
        if scan.projects[i].avatars != avatars || scan.projects[i].worlds != worlds {
            let project = &mut scan.projects[i];
            (project.avatars, project.worlds) = (avatars, worlds);
            publish(scan);
        }
    }
}
/// What a walk of `dir` finds.
#[cfg(test)]
pub(crate) fn found_in(dir: &Path) -> Vec<PathBuf> {
    let mut found = vec![];
    crate::walk::near(std::iter::once(dir.to_path_buf()), None, false, &AtomicBool::new(false), |p| found.push(p));
    found.sort();
    found
}

pub fn find_editor(version: &str) -> Option<PathBuf> {
    crate::unity6::editors::find(version).usable().map(|c| c.program.clone())
}

/// Every program this computer's Unity Hub, VCC and ALCOM files name for `version`, in the order they are tried, each
/// with where it was named. Hints only ([`crate::unity6::editors`] asks each program what it is), and absolute paths
/// only: an empty or relative setting names nothing (an empty `secondaryInstallPath.json` must not become a path in
/// the current folder).
pub fn editor_hints(version: &str) -> Vec<(PathBuf, crate::unity6::editors::Hint)> {
    hints_in(version, crate::hub_data_dir().as_deref(), &default_editor_folders(), &crate::vcc_dir())
}

/// The folders under which Unity Hub puts editors by itself.
fn default_editor_folders() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        let roots = [Some(PathBuf::from("/Applications")), orbiters_home::home_dir().map(|h| h.join("Applications"))];
        roots.into_iter().flatten().map(|r| r.join("Unity/Hub/Editor")).collect()
    } else {
        vec![PathBuf::from(r"C:\Program Files\Unity\Hub\Editor")]
    }
}

/// The program of the editor installed in `folder`, a folder Unity Hub made for it (`.../Hub/Editor/<version>`).
fn editor_in_folder(folder: &Path) -> PathBuf {
    folder.join(if cfg!(target_os = "macos") { "Unity.app/Contents/MacOS/Unity" } else { "Editor/Unity.exe" })
}

/// The program of an editor named as Unity Hub's files, VCC or ALCOM do. On the Mac they name the program, the `Unity.app`
/// bundle or the folder that holds it; elsewhere a path with an extension is the program and one without its folder.
fn editor_program(path: PathBuf) -> PathBuf {
    if cfg!(target_os = "macos") {
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")) {
            path.join("Contents/MacOS/Unity")
        } else if path.join("Unity.app").is_dir() {
            editor_in_folder(&path)
        } else {
            path
        }
    } else if path.extension().is_some() {
        path
    } else {
        editor_in_folder(&path)
    }
}

/// [`find_editor`] with its places given (tests: the app goes through [`crate::unity6::editors::find`]).
#[cfg(test)]
fn find_editor_in(version: &str, hub: Option<&Path>, folders: &[PathBuf], vcc: &Path) -> Option<PathBuf> {
    use crate::unity6::editors::{find_with, probe, Hint};
    // Search only the requested version: opening another editor could upgrade a project.
    if let Some(c) = find_with(version, hints_in(version, hub, folders, vcc), &probe).usable() {
        return Some(c.program.clone());
    }
    let more = database_editors_in(version, vcc).into_iter().map(|p| (p, Hint::VccDatabase)).collect();
    find_with(version, more, &probe).usable().map(|c| c.program.clone())
}

/// [`editor_hints`] with its places given.
fn hints_in(version: &str, hub: Option<&Path>, folders: &[PathBuf], vcc: &Path) -> Vec<(PathBuf, crate::unity6::editors::Hint)> {
    use crate::unity6::editors::Hint;
    let mut candidates: Vec<(PathBuf, Hint)> = vec![];
    // Unity Hub names the folder after the version alone, with the architecture too when two are installed side by side
    // (`-arm64`, `-x86_64`). Unity for Apple silicon first: the other one runs under Rosetta, if at all.
    let suffixes: &[&str] = if cfg!(target_os = "macos") { &["-arm64", "", "-x86_64"] } else { &[""] };
    for folder in folders {
        candidates.extend(suffixes.iter().map(|s| (editor_in_folder(&folder.join(format!("{version}{s}"))), Hint::HubFolder)));
    }
    if let Some(hub) = hub {
        if let Ok(s) = std::fs::read_to_string(hub.join("editors-v2.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                let mut listed = vec![];
                editor_entries(&v, version, &mut listed);
                candidates.extend(listed.into_iter().map(|p| (p, Hint::HubList)));
            }
        }
        if let Ok(s) = std::fs::read_to_string(hub.join("secondaryInstallPath.json")) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                for p in [v.as_str(), v["secondaryInstallPath"].as_str()].into_iter().flatten().map(str::trim).filter(|p| !p.is_empty()) {
                    for suffix in suffixes {
                        candidates.push((editor_in_folder(&PathBuf::from(p).join(format!("{version}{suffix}"))), Hint::HubSecondary));
                    }
                }
            }
        }
        // The install folder given to every user of the computer, in Hub's settings or its machine-wide file.
        #[cfg(target_os = "macos")]
        for file in [hub.join("settings.json"), PathBuf::from("/Library/Application Support/Unity/config/services-config.json")] {
            let settings: serde_json::Value = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            if let Some(p) = settings["machineWideSecondaryInstallLocation"].as_str().filter(|p| !p.trim().is_empty()) {
                candidates.extend(suffixes.iter().map(|s| (editor_in_folder(&PathBuf::from(p).join(format!("{version}{s}"))), Hint::HubSecondary)));
            }
        }
    }
    if let Ok(s) = std::fs::read_to_string(vcc.join("settings.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
            if let Some(p) = v["preferredUnityEditors"][version].as_str().filter(|p| !p.trim().is_empty()) {
                candidates.push((if cfg!(target_os = "macos") { editor_program(PathBuf::from(p)) } else { PathBuf::from(p) }, Hint::VccSettings));
            }
        }
    }
    candidates.retain(|(p, _)| p.is_absolute());
    candidates
}

/// Editors of `version` VCC or ALCOM found or were given (outside Unity Hub's lists), as their database records them.
pub fn database_editors(version: &str) -> Vec<PathBuf> {
    database_editors_in(version, &crate::vcc_dir())
}

fn database_editors_in(version: &str, vcc: &Path) -> Vec<PathBuf> {
    let Some(wanted) = vrc_get_vpm::version::UnityVersion::parse(version) else { return vec![] };
    crate::theirs::editors(vcc)
        .into_iter()
        .filter(|(v, _)| vrc_get_vpm::version::UnityVersion::parse(v) == Some(wanted))
        .map(|(_, p)| if cfg!(target_os = "macos") { editor_program(p) } else { p })
        .filter(|p| p.is_absolute())
        .collect()
}
fn editor_entries(v: &serde_json::Value, version: &str, out: &mut Vec<PathBuf>) {
    match v {
        serde_json::Value::Array(a) => {
            for v in a {
                editor_entries(v, version, out);
            }
        }
        serde_json::Value::Object(m) => {
            if v["version"].as_str() == Some(version) {
                for k in ["location", "path"] {
                    if let Some(p) = v[k].as_str() {
                        out.push(editor_program(PathBuf::from(p)));
                    }
                    // Unity Hub on the Mac gives a list.
                    #[cfg(target_os = "macos")]
                    if let Some(list) = v[k].as_array() {
                        out.extend(list.iter().filter_map(|p| p.as_str()).map(|p| editor_program(PathBuf::from(p))));
                    }
                }
            }
            for (k, v) in m {
                if k == version {
                    if let Some(p) = v.as_str() {
                        out.push(PathBuf::from(p));
                    }
                }
                editor_entries(v, version, out);
            }
        }
        _ => {}
    }
}

#[cfg(all(test, target_os = "macos"))]
mod mac_tests {
    use super::*;

    /// An application bundle holding a stand-in for the program.
    fn fake_editor(folder: &Path) -> PathBuf {
        let program = folder.join("Unity.app/Contents/MacOS/Unity");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        program
    }

    #[test]
    fn an_editor_is_found_in_every_place_unity_hub_keeps_one() {
        let temp = tempfile::tempdir().unwrap();
        let vcc = temp.path().join("vcc");
        let hub = temp.path().join("hub");
        std::fs::create_dir_all(&hub).unwrap();
        let usual = temp.path().join("Applications/Unity/Hub/Editor");
        let find = |version: &str| find_editor_in(version, Some(&hub), std::slice::from_ref(&usual), &vcc);
        assert_eq!(find("2022.3.22f1"), None, "nothing installed");

        // Where Unity Hub installs them, an editor for Apple silicon before one for Intel.
        let intel = fake_editor(&usual.join("2022.3.22f1-x86_64"));
        assert_eq!(find("2022.3.22f1").as_ref(), Some(&intel));
        let plain = fake_editor(&usual.join("2022.3.22f1"));
        assert_eq!(find("2022.3.22f1").as_ref(), Some(&plain));
        let apple = fake_editor(&usual.join("2022.3.22f1-arm64"));
        assert_eq!(find("2022.3.22f1").as_ref(), Some(&apple));
        assert_eq!(find("2022.3.21f1"), None, "only the version asked for: another could upgrade the project");

        // Located by hand: Unity Hub's list, naming the bundle, its folder or the program, as a string or a list.
        let located = fake_editor(&temp.path().join("Elsewhere/2021.3.8f1"));
        let bundle = located.parent().unwrap().parent().unwrap().parent().unwrap().to_path_buf();
        for location in [
            serde_json::json!(bundle),
            serde_json::json!([bundle]),
            serde_json::json!(bundle.parent().unwrap()),
            serde_json::json!(located),
        ] {
            let editors = serde_json::json!({"schema_version": "v2", "data": [{"version": "2021.3.8f1", "location": location, "architecture": "arm64"}]});
            std::fs::write(hub.join("editors-v2.json"), editors.to_string()).unwrap();
            assert_eq!(find("2021.3.8f1").as_ref(), Some(&located), "{location}");
        }

        // The install folder chosen in Unity Hub's preferences, a JSON string.
        let secondary = temp.path().join("External/Editors");
        let there = fake_editor(&secondary.join("2020.3.1f1"));
        std::fs::write(hub.join("secondaryInstallPath.json"), serde_json::json!(secondary).to_string()).unwrap();
        assert_eq!(find("2020.3.1f1").as_ref(), Some(&there));

        // The one given to every user of the computer.
        let wide = temp.path().join("Shared/Editors");
        let shared = fake_editor(&wide.join("2019.4.31f1"));
        std::fs::write(hub.join("settings.json"), serde_json::json!({"machineWideSecondaryInstallLocation": wide}).to_string()).unwrap();
        assert_eq!(find("2019.4.31f1").as_ref(), Some(&shared));

        // What VCC's settings prefer, by its bundle.
        let preferred = fake_editor(&temp.path().join("Preferred"));
        std::fs::create_dir_all(&vcc).unwrap();
        let settings = serde_json::json!({"preferredUnityEditors": {"2018.4.20f1": preferred.parent().unwrap().parent().unwrap().parent().unwrap()}});
        std::fs::write(vcc.join("settings.json"), settings.to_string()).unwrap();
        assert_eq!(find("2018.4.20f1").as_ref(), Some(&preferred));
    }

    #[test]
    fn the_walk_keeps_out_of_what_is_not_the_persons_and_finds_projects_in_folders_named_like_it() {
        for skipped in [".Trash", ".Spotlight-V100", ".fseventsd", ".cache", "Blender.app", "Photos Library.photoslibrary", "Library"] {
            assert!(skip_dir(skipped), "{skipped}");
        }
        let temp = tempfile::tempdir().unwrap();
        let project = |at: &str| {
            let p = temp.path().join(at);
            std::fs::create_dir_all(p.join("ProjectSettings")).unwrap();
            std::fs::write(p.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 2022.3.22f1\n").unwrap();
            // A project's own Library is not what the skip is about: the walk stops at the project's folder.
            std::fs::create_dir_all(p.join("Library/PackageCache")).unwrap();
            key(&p)
        };
        let wanted = [project("Unity Projects/Avatar"), project("Deep/er/still/World")];
        project(".Trash/Thrown away");
        project("Library/Application Support/Orbiters/templates/base");
        project("Applications/Some.app/Contents/Project");
        project("Unity Projects/Avatar/Assets/Nested");
        let mut keys: Vec<String> = found_in(temp.path()).iter().map(|p| key(p)).collect();
        keys.sort();
        let mut expected = wanted.to_vec();
        expected.sort();
        assert_eq!(keys, expected);
    }

    /// PROJECTS-9: a project inside a dot-folder is not found by the walk; one beside it is.
    #[test]
    fn the_walk_skips_dot_folders() {
        let temp = tempfile::tempdir().unwrap();
        let project = |at: &str| {
            let p = temp.path().join(at);
            std::fs::create_dir_all(p.join("ProjectSettings")).unwrap();
            std::fs::write(p.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 2022.3.22f1\n").unwrap();
            key(&p)
        };
        let wanted = project("Projects/Mine");
        project(".orbiters-build/runs/Stand-in");
        project("Projects/.cache/Other");
        assert_eq!(found_in(temp.path()).iter().map(|p| key(p)).collect::<Vec<_>>(), [wanted]);
    }

    #[test]
    fn folders_the_system_guards_are_not_walked_unless_refresh_was_pressed() {
        let home = orbiters_home::home_dir().unwrap();
        assert!(asks_permission(&home.join("Documents")));
        assert!(asks_permission(&home.join("Desktop")));
        assert!(asks_permission(&home.join("Downloads")));
        assert!(!asks_permission(&home.join("Documents/Unity")), "inside it, a project already named there got us here");
        assert!(!asks_permission(&home.join("Unity Projects")));
        assert!(!asks_permission(Path::new("/Volumes/SSD/Documents")));
        assert_eq!(scan_roots(false), [orbiters_core::paths::test_roots().documents.clone()]);
        assert_eq!(mac_scan_roots(false, || panic!("no disk scan")), [PathBuf::from("/Users")]);
        assert_eq!(mac_scan_roots(true, || vec!["/".into(), "/Volumes/SSD".into()]), [PathBuf::from("/Users"), PathBuf::from("/Volumes/SSD")]);
    }

    /// What a walk of this computer's `/Users` finds and how long it takes, printed (reads only, never a folder that makes
    /// the system ask): `cargo test -p orbiters-projects real_walk -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_walk() {
        let start = Instant::now();
        let mut found = vec![];
        let walked = crate::walk::disks(crate::walk::devices(vec![PathBuf::from("/Users")]), true, &Arc::default(), &AtomicBool::new(false), |p| found.push(p));
        println!("{} folders in {:?}: {} projects", walked.folders, start.elapsed(), found.len());
        let start = Instant::now();
        let spotlight = spotlight_projects();
        println!("Spotlight in {:?}: {} projects", start.elapsed(), spotlight.len());
        for p in found.iter().chain(&spotlight) {
            println!("  {}", p.display());
        }
    }

    #[test]
    fn spotlights_version_files_name_their_projects() {
        let files = [
            "/Users/enzo/Documents/Avatar/ProjectSettings/ProjectVersion.txt",
            "/Volumes/SSD/World/ProjectSettings/ProjectVersion.txt",
            "/Users/enzo/.Trash/Old/ProjectSettings/ProjectVersion.txt",
            "/Users/enzo/Library/Application Support/Orbiters/templates/base/ProjectSettings/ProjectVersion.txt",
            "/Users/enzo/Avatar/Library/PackageCache/x/ProjectSettings/ProjectVersion.txt",
            "/Users/enzo/Notes/ProjectVersion.txt",
        ]
        .map(PathBuf::from);
        assert_eq!(projects_of_version_files(files.to_vec()), [PathBuf::from("/Users/enzo/Documents/Avatar"), PathBuf::from("/Volumes/SSD/World")]);
    }

    #[test]
    fn unity_hub_and_the_editors_preferences_propose_projects() {
        let temp = tempfile::tempdir().unwrap();
        let prefs = temp.path().join("com.unity3d.UnityEditor5.x.plist");
        let mut all = plist::Dictionary::new();
        all.insert("RecentlyUsedProjectPaths-0".into(), plist::Value::String("/Users/enzo/Avatar".into()));
        all.insert("RecentlyUsedProjectPaths-1".into(), plist::Value::String("/Volumes/SSD/World".into()));
        all.insert("kAutoRefresh".into(), plist::Value::Integer(1.into()));
        // Written as the system does, in binary.
        plist::Value::Dictionary(all).to_file_binary(&prefs).unwrap();
        let mut recent = recent_projects(&prefs);
        recent.sort();
        assert_eq!(recent, [PathBuf::from("/Users/enzo/Avatar"), PathBuf::from("/Volumes/SSD/World")]);
        assert!(recent_projects(&temp.path().join("not there")).is_empty());
        // Unity Hub's two files: every absolute path in them is a proposal.
        let mut paths = vec![];
        collect_paths(&serde_json::json!({"schema_version": "v1", "data": {"/Users/enzo/Hub Avatar": {"path": "/Users/enzo/Hub Avatar", "title": "Hub Avatar"}}}), &mut paths);
        collect_paths(&serde_json::json!({"directoryPath": "/Users/enzo/Unity Projects"}), &mut paths);
        assert!(paths.contains(&PathBuf::from("/Users/enzo/Hub Avatar")) && paths.contains(&PathBuf::from("/Users/enzo/Unity Projects")));
    }
}

#[cfg(test)]
mod retained_lists {
    use super::*;

    /// Verifier, point 8: a stand-in found inside a dot-folder before (kept in the cache) is not proposed again after a
    /// Refresh; the same place registered by the person stays.
    #[test]
    fn cached_finds_in_dot_folders_are_dropped_but_registered_ones_stay() {
        // A base whose own name has no dot (a default temporary folder's does: ".tmp…").
        let temp = tempfile::Builder::new().prefix("dots").tempdir().unwrap();
        let make = |at: &str| {
            let p = temp.path().join(at);
            std::fs::create_dir_all(p.join("ProjectSettings")).unwrap();
            std::fs::write(p.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 2022.3.22f1\n").unwrap();
            p
        };
        let stand_in = make(".orbiters-build/runs/Stand-in");
        let mine = make(".hidden/Mine");
        let plain = make("Projects/Plain");
        let found: HashMap<String, PathBuf> = [&stand_in, &mine, &plain].into_iter().map(|p| (key(p), p.clone())).collect();
        let known = Known { listed: [key(&mine)].into_iter().collect(), ..Default::default() };
        let mut scan = Scan::default();
        rebuild(&mut scan, &found, &known);
        let mut kept: Vec<PathBuf> = scan.projects.iter().map(|p| p.path.clone()).collect();
        kept.sort();
        let mut wanted = vec![mine.clone(), plain.clone()];
        wanted.sort();
        assert_eq!(kept, wanted);
    }

    /// PRJ-11: a scan hands its projects on without copying them, and a project that shows what it showed copies none.
    #[test]
    fn a_scan_hands_its_projects_on_without_copying_them() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Assets")).unwrap();
        std::fs::write(dir.path().join("Assets/Avatar.unity"), scene("Fox", AVATAR)).unwrap();
        let mut scan = Scan { projects: vec![Project { path: dir.path().to_path_buf(), kind: Kind::Avatars, ..Default::default() }].into(), ..Default::default() };
        let mut scenes = SceneCache::new();
        let look = |scan: &mut Scan, scenes: &mut SceneCache| {
            let mut handed = vec![];
            enrich(scan, scenes, &AtomicBool::new(false), &mut HashSet::new(), &mut |s: &Scan| handed.push(s.clone()));
            handed
        };
        assert_eq!(look(&mut scan, &mut scenes).len(), 2, "its avatars are new");
        let before = scan.clone();
        let handed = look(&mut scan, &mut scenes);
        assert!(handed.len() == 1 && Arc::ptr_eq(&handed[0].projects.0, &before.projects.0) && Arc::ptr_eq(&scan.projects.0, &before.projects.0));
        assert_eq!(scan.projects[0].avatars.len(), 1);
        // What is in the cache and the file, and what the page has, stay what they are.
        let written: Scan = serde_json::from_slice(&serde_json::to_vec(&scan).unwrap()).unwrap();
        assert_eq!((written.projects.len(), &written.projects[0].avatars), (1, &scan.projects[0].avatars));
        assert!(!serde_json::to_string(&scan).unwrap().contains("scenes"));
        scan.projects.clear();
        assert_eq!(before.projects.len(), 1, "what was handed on is not changed");
        // PRJ-12: the scenes of a project that is not there any more are not kept.
        let mut kept = Scenes { cache: scenes, kept: 0 };
        kept.cache.insert(dir.path().join("Other/Assets/B.unity"), Default::default());
        kept.cache.insert(PathBuf::from("Elsewhere/Assets/B.unity"), Default::default());
        let all = sum(&kept.cache);
        kept.keep_only(&before.projects);
        assert_eq!(kept.cache.len(), 2);
        assert_ne!(sum(&kept.cache), all);
        kept.keep_only(&[]);
        assert!(kept.cache.is_empty());
    }

    /// Orbiters' own: a Unity 6 trial is in the list without any list of VCC's, and says so; a copy not listed yet is found wherever
    /// it is. Neither makes another project of its name.
    #[test]
    fn orbiters_own_projects_are_shown_by_its_own_record() {
        let temp = tempfile::Builder::new().prefix("own").tempdir().unwrap();
        let make = |at: &str| {
            let p = temp.path().join(at);
            std::fs::create_dir_all(p.join("ProjectSettings")).unwrap();
            std::fs::write(p.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 2022.3.22f1\n").unwrap();
            p
        };
        let (trial, copy, listed, plain) = (make(".a/Trial"), make(".b/Copy"), make("Listed"), make("Plain"));
        let mut found = HashMap::new();
        let mut known = Known::default();
        known.listed.insert(put(&mut found, listed.clone()));
        known.shared.insert(key(&listed));
        keep(&mut found, plain.clone());
        for p in [&trial, &listed] {
            known.trials.insert(keep(&mut found, p.clone()));
        }
        known.copies.insert(keep(&mut found, copy.clone()));
        let mut scan = Scan::default();
        rebuild(&mut scan, &found, &known);
        let of = |p: &Path| scan.projects.iter().find(|x| x.path == p).map(|x| (x.registered, x.shared));
        assert_eq!(of(&trial), Some((true, false)), "in the gallery, by Orbiters' own record");
        assert_eq!(of(&listed), Some((true, true)), "a trial the person added in VCC");
        assert_eq!((of(&copy), of(&plain)), (Some((false, false)), Some((false, false))));
        assert_eq!(scan.projects.len(), 4);
    }

    /// Fourth verification, Major 8: two folders whose names differ by case only are two projects, where a disk keeps them apart;
    /// two spellings of one are one.
    #[test]
    fn folders_that_differ_by_case_are_told_apart_where_a_disk_does() {
        let temp = tempfile::Builder::new().prefix("case").tempdir().unwrap();
        let disk = by_case(temp.path());
        println!("a disk that tells names apart by case: {disk}");
        let (a, b) = (temp.path().join("Avatar"), temp.path().join("AVATAR"));
        for p in [&a, &b] {
            std::fs::create_dir_all(p.join("ProjectSettings")).unwrap();
            std::fs::write(p.join("ProjectSettings/ProjectVersion.txt"), "m_EditorVersion: 2022.3.22f1\n").unwrap();
        }
        let apart = crate::owned::id_of(&a).unwrap() != crate::owned::id_of(&b).unwrap();
        assert_eq!((apart, same(&a, &b), same(&a, &a)), (disk, !disk, true));
        // Orbiters' list has both, and takes off the one named.
        let vcc = temp.path().join("vcc");
        let listed = || crate::gallery::listed(&vcc).projects;
        crate::gallery::add(&vcc, &a).unwrap();
        crate::gallery::add(&vcc, &b).unwrap();
        let mut both = listed();
        both.sort();
        assert_eq!(both, if disk { vec![b.clone(), a.clone()] } else { vec![a.clone()] });
        crate::gallery::remove(&vcc, &a).unwrap();
        assert_eq!(listed(), if disk { vec![b.clone()] } else { vec![] });
        let mut found = HashMap::new();
        let first = put(&mut found, a.clone());
        #[cfg(windows)]
        assert_eq!(keep(&mut found, PathBuf::from(a.to_string_lossy().replace('\\', "/"))), first, "other separators are the same");
        let second = keep(&mut found, b.clone());
        assert_eq!((first != second, found.len()), (apart, if apart { 2 } else { 1 }));
        let known = Known { listed: [first.clone()].into_iter().collect(), ..Default::default() };
        let mut scan = Scan::default();
        rebuild(&mut scan, &found, &known);
        assert_eq!(scan.projects.iter().filter(|p| p.registered).count(), 1, "the listed one alone");
        // The same without a disk of either kind: two folders there, one name.
        let mut apart: HashMap<String, PathBuf> = [(key(&a), temp.path().to_path_buf())].into();
        assert_ne!(place(&apart, &a), key(&a));
        apart.insert(key(&a), a.clone());
        assert_eq!(place(&apart, &a), key(&a));
    }

    /// PROJECTS-7: 740 publishes over a scan of a minute write the cache a dozen times, not 740.
    #[test]
    fn a_scan_writes_its_cache_now_and_then() {
        let mut checkpoint = Checkpoint::new(CHECKPOINT_EVERY);
        let start = Instant::now();
        let writes = (0..740).filter(|i| checkpoint.due(start + Duration::from_millis(i * 60_000 / 740))).count();
        assert!((12..=13).contains(&writes), "{writes}");
        assert!(Checkpoint::new(CHECKPOINT_EVERY).due(start), "the first one at once");
    }

    const AVATAR: &str = "avtr_11111111-2222-3333-4444-555555555555";
    const OTHER_AVATAR: &str = "avtr_77777777-2222-3333-4444-555555555555";
    const WORLD: &str = "wrld_99999999-2222-3333-4444-555555555555";

    /// A scene with one uploaded avatar or world.
    fn scene(name: &str, id: &str) -> String {
        format!(
            "%YAML 1.1\n--- !u!1 &100\nGameObject:\n  m_Name: {name}\n--- !u!4 &101\nTransform:\n  m_GameObject: {{fileID: 100}}\n  m_Father: {{fileID: 0}}\n--- !u!114 &102\nMonoBehaviour:\n  m_GameObject: {{fileID: 100}}\n  blueprintId: {id}\n"
        )
    }

    /// What a project shows, its uploaded avatars and its worlds, stays what it showed while one of its scenes cannot
    /// be read: a scene with bytes that are no text (damaged, or caught half written), or one with a line that is read
    /// and longer than is looked at of a line. Such a scene answering "nothing uploaded" as a complete answer took the
    /// avatar off its project, and the world with it. Once the scene reads again, the project shows what it holds.
    #[test]
    fn a_project_keeps_its_avatars_and_worlds_while_a_scene_cannot_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("Assets");
        std::fs::create_dir(&assets).unwrap();
        let (avatar, world) = (assets.join("Avatar.unity"), assets.join("World.unity"));
        std::fs::write(&avatar, scene("Fox", AVATAR)).unwrap();
        std::fs::write(&world, scene("VRCWorld", WORLD)).unwrap();
        let mut scan = Scan { projects: vec![Project { path: dir.path().to_path_buf(), name: "Project".into(), kind: Kind::Avatars, ..Default::default() }].into(), ..Default::default() };
        let mut scenes = SceneCache::new();
        let cancel = AtomicBool::new(false);
        let mut read_again = |scan: &mut Scan| enrich(scan, &mut scenes, &cancel, &mut HashSet::new(), &mut |_: &Scan| {});
        let shown = |scan: &Scan| {
            let ids = |list: &[Avatar]| list.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
            (ids(&scan.projects[0].avatars), ids(&scan.projects[0].worlds))
        };
        read_again(&mut scan);
        assert_eq!(shown(&scan), (vec![AVATAR.to_string()], vec![WORLD.to_string()]));

        // The avatar's scene with a byte that is no text in its blueprint ID.
        let mut damaged = scene("Fox", AVATAR).into_bytes();
        let at = damaged.windows(AVATAR.len()).position(|w| w == AVATAR.as_bytes()).unwrap();
        damaged[at + 5] = 0xff;
        damaged.push(b'\n');
        std::fs::write(&avatar, &damaged).unwrap();
        read_again(&mut scan);
        assert_eq!(shown(&scan), (vec![AVATAR.to_string()], vec![WORLD.to_string()]), "a damaged scene took the project's avatar off it");

        // The world's scene with a name longer than is looked at of a line, the avatar's still damaged.
        std::fs::write(&world, scene(&"W".repeat(100_000), WORLD)).unwrap();
        read_again(&mut scan);
        assert_eq!(shown(&scan), (vec![AVATAR.to_string()], vec![WORLD.to_string()]), "a scene read short changed what the project shows");

        // Both read again: the project shows what they hold now.
        std::fs::write(&avatar, scene("Another fox", OTHER_AVATAR)).unwrap();
        std::fs::write(&world, scene("VRCWorld again", WORLD)).unwrap();
        read_again(&mut scan);
        assert_eq!(shown(&scan), (vec![OTHER_AVATAR.to_string()], vec![WORLD.to_string()]));
    }
}

#[cfg(test)]
mod editor_hint_tests {
    use super::*;

    /// M8: Unity Hub's files are hints. An empty or relative install folder names no program (it would be a path in the
    /// current folder), and a program found where a hint says is used only for its own version.
    #[test]
    fn empty_and_relative_hints_name_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let hub = temp.path().join("hub");
        let vcc = temp.path().join("vcc");
        std::fs::create_dir_all(&hub).unwrap();
        std::fs::create_dir_all(&vcc).unwrap();
        // What this PC's Hub had: an empty secondary path, no editors-v2.json.
        std::fs::write(hub.join("secondaryInstallPath.json"), "\"\"").unwrap();
        std::fs::write(vcc.join("settings.json"), serde_json::json!({ "preferredUnityEditors": { "6000.0.67f1": "", "2022.3.22f1": "Editors/Unity.exe" } }).to_string()).unwrap();
        for version in ["6000.0.67f1", "2022.3.22f1"] {
            let hints = hints_in(version, Some(&hub), &[], &vcc);
            assert!(hints.iter().all(|(p, _)| p.is_absolute()), "{hints:?}");
            assert!(hints.is_empty(), "{hints:?}");
        }
        assert_eq!(find_editor_in("6000.0.67f1", Some(&hub), &[], &vcc), None);
        // A real folder named in it: its version's program, from that folder.
        let editors = temp.path().join("Editors");
        let program = editor_in_folder(&editors.join("6000.0.67f1"));
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "stand-in").unwrap();
        std::fs::write(hub.join("secondaryInstallPath.json"), serde_json::json!(editors).to_string()).unwrap();
        let hints = hints_in("6000.0.67f1", Some(&hub), &[], &vcc);
        let suffixes = if cfg!(target_os = "macos") { &["-arm64", "", "-x86_64"][..] } else { &[""][..] };
        let expected: Vec<_> = suffixes.iter().map(|suffix| (editor_in_folder(&editors.join(format!("6000.0.67f1{suffix}"))), crate::unity6::editors::Hint::HubSecondary)).collect();
        assert_eq!(hints, expected);
        assert_eq!(find_editor_in("6000.0.67f1", Some(&hub), &[], &vcc), Some(program), "found, its version unread: usable, not verified");
        assert_eq!(find_editor_in("2022.3.22f1", Some(&hub), &[], &vcc), None, "only the version asked for");
    }
}
