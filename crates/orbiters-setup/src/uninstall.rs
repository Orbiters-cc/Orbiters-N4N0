//! The uninstaller (batch 1203 A): everything Orbiters - N4N0 and its setup put on this Windows account, what of it always
//! goes, what the person chooses, and what is never touched.
//!
//! **Always removed**: the program files its install record lists ([`crate::install::remove_program_files`]), the
//! installed-apps entry, the Start menu and desktop shortcuts, the start with Windows, the setup's sign-in retries
//! (`RunOnce`), the notifications' name (`AppUserModelId`), SteamVR's start of the app and its manifest, the tracking
//! smoothing driver, SteamVR's own sections for the app (bindings, the driver's settings; only once SteamVR is closed),
//! the VRChat bridge's entry in Claude Code and Codex (by the app itself: `--uninstall-cleanup`), downloaded updates and the
//! app's leftovers in the temporary folder. What the FPS booster changed comes back first.
//!
//! **The person's choice**, each with its size ([`Part`]): settings and sign-ins, caches, downloaded speech models, and,
//! off by default and only after a second confirmation, their captures and pictures ([`Part::Personal`]).
//!
//! **Never touched**: VRChat's files, the person's Unity projects (a project's `Library` that is a link into Orbiters' Unity
//! cache keeps that cache, and the summary says so: no project is left broken), other tools' settings beyond the entries
//! Orbiters added, the Orbiters Unity tools' shared files (`Avatars`, `Mixer`, the Orbiters account they share), and
//! anything reached through a link.
//!
//! Everything outside the files goes through [`Machine`] (the registry, processes, SteamVR, the app's own cleanup), which a
//! test replaces; the folders come from [`Roots`]. Running it again, or after a run that was cut, finishes what is left.

use crate::install::{self, pinned_way, real_dir, remove_owned, Kind, Progress};
use orbiters_i18n::tr;
use orbiters_update::{InstallRecord, Made, APP_EXE, AUTOMATION_CLASS, AUTOMATION_END, AUTOMATION_KEY, DISPLAY_NAME, LINK_KEY, RECORD_FILE, RUN_KEY, RUN_VALUE, UNINSTALL_KEY};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What the person chose to remove beside what always goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choices {
    pub settings: bool,
    pub caches: bool,
    pub models: bool,
    /// Their captures and pictures: only after a second confirmation in the window, never in a quiet run.
    pub personal: bool,
}

impl Choices {
    /// The defaults, and what a quiet run (Windows' Uninstall with `/quiet`) does: settings, sign-ins and the person's
    /// captures stay (for an install again); what can be made or downloaded again goes.
    pub const SAFE: Choices = Choices { settings: false, caches: true, models: true, personal: false };

    pub fn wants(&self, part: Part) -> bool {
        match part {
            Part::Settings => self.settings,
            Part::Caches => self.caches,
            Part::Models => self.models,
            Part::Personal => self.personal,
        }
    }
}

/// A group of what the person chooses to remove.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Settings,
    Caches,
    Models,
    Personal,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Settings, Part::Caches, Part::Models, Part::Personal];

    pub fn title(self) -> &'static str {
        match self {
            Part::Settings => tr("Settings and sign-ins"),
            Part::Caches => tr("Caches"),
            Part::Models => tr("Downloaded speech models"),
            Part::Personal => tr("Your captures and pictures"),
        }
    }
}

/// The person's folders the uninstall looks in (a test gives its own).
#[derive(Clone, Debug, Default)]
pub struct Roots {
    /// `%LOCALAPPDATA%`.
    pub local: PathBuf,
    /// `%APPDATA%`.
    pub config: PathBuf,
    /// `%TEMP%`.
    pub temp: PathBuf,
    /// The Start menu's programs folder.
    pub start_menu: Option<PathBuf>,
    pub desktop: Option<PathBuf>,
    pub documents: Option<PathBuf>,
    pub pictures: Option<PathBuf>,
    pub home: Option<PathBuf>,
    /// The other fixed disks' roots (`D:\`): a Unity cache may be at `<disk>\Orbiters\UnityCache`.
    pub other_disks: Vec<PathBuf>,
}

impl Roots {
    /// This Windows account's.
    pub fn real() -> Self {
        // The setup sandbox: every folder of the account inside it, no other disk.
        if let Some(s) = orbiters_update::setup_sandbox() {
            return Roots {
                local: s.join("Local"),
                config: s.join("Roaming"),
                temp: s.join("Temp"),
                start_menu: crate::system::start_menu_folder(),
                desktop: crate::system::desktop_folder(),
                documents: Some(s.join("Documents")),
                pictures: Some(s.join("Pictures")),
                home: Some(s.join("Home")),
                other_disks: Vec::new(),
            };
        }
        let local = orbiters_home::data_local_dir().unwrap_or_default();
        let system = local.components().take(2).collect::<PathBuf>();
        Roots {
            local,
            config: orbiters_home::config_dir().unwrap_or_default(),
            temp: std::env::temp_dir(),
            start_menu: crate::system::start_menu_folder(),
            desktop: crate::system::desktop_folder(),
            documents: orbiters_home::document_dir(),
            pictures: orbiters_home::picture_dir(),
            home: orbiters_home::home_dir(),
            other_disks: crate::system::fixed_disks().into_iter().filter(|d| !d.starts_with(&system)).collect(),
        }
    }

    /// `%LOCALAPPDATA%\Orbiters`, which N4N0 shares with the Orbiters Unity tools.
    pub fn shared(&self) -> PathBuf {
        self.local.join("Orbiters")
    }

    fn settings_file(&self) -> PathBuf {
        self.config.join("Orbiters").join("Desktop").join("settings.json")
    }
}

/// One thing to remove: `path`, reached from `top` through real folders only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub part: Part,
    pub top: PathBuf,
    pub path: PathBuf,
    pub kind: Kind,
}

/// What stays, why, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub what: String,
    pub path: Option<PathBuf>,
}

/// What an uninstall would remove of the person's choices, measured.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub targets: Vec<Target>,
    /// Kept whatever is chosen (a Unity cache a project's Library leads to).
    pub kept: Vec<Kept>,
}

impl Plan {
    pub fn of(&self, part: Part) -> impl Iterator<Item = &Target> {
        self.targets.iter().filter(move |t| t.part == part)
    }

    /// The bytes of `part`, as they are now (links not followed).
    pub fn size(&self, part: Part) -> u64 {
        self.of(part).map(|t| size_of(&t.path)).sum()
    }

    /// The person's own folders it would remove ([`Part::Personal`]), for the window to show one by one.
    pub fn personal_folders(&self) -> Vec<PathBuf> {
        self.of(Part::Personal).map(|t| t.path.clone()).collect()
    }
}

/// The bytes under `path`: a file's, or a real folder's files', links neither counted nor followed.
pub fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
    if meta.file_type().is_symlink() || is_reparse(&meta) {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| size_of(&e.path())).sum()
}

fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}

/// What N4N0 keeps at the top of the shared `Orbiters` folder that is a setting, a sign-in or a choice of the person's
/// (everything else of [`install::OWN_DATA`] and [`install::OWN_LISTS`] is a cache).
const SETTINGS_NAMES: &[&str] = &[
    "vrchat-session.bin",
    "vrchat-session.bin.prev",
    "vrchat-devices",
    "orbit-vr-tune.json",
    "camera-panel-fit.json",
    "avatars-worn.json",
    "avatars-worn-history.json",
    "vrchat-link-asked.json",
    // Copies of other tools' databases from before N4N0 wrote to them: they cannot be made again, and may be the person's only way back.
    "other-tools-backups",
];

/// Lists of [`install::OWN_LISTS`] that hold the person's choices.
const SETTINGS_LISTS: &[&str] = &["hidden-projects", "kept-projects"];

/// Names in the temporary folder that are N4N0's leftovers (prefixes), never another program's.
const TEMP_PREFIXES: &[&str] = &["orbiters-n4n0-dolly-", "orbiters-share", "orbiters-smooth-", "orbiters-vr-eye-", "orbiters-blend-", "orbiters-uninstall-"];


/// Whether the project folder `project` has its `Library` as a link that leads to `cache`.
fn library_leads_to(project: &Path, cache: &Path) -> bool {
    let library = project.join("Library");
    let Ok(meta) = std::fs::symlink_metadata(&library) else { return false };
    if !(meta.file_type().is_symlink() || is_reparse(&meta)) {
        return false;
    }
    match (std::fs::canonicalize(&library), std::fs::canonicalize(cache)) {
        (Ok(a), Ok(b)) => a == b,
        // A link that cannot be followed now: taken as leading there (kept), never as free to remove.
        _ => true,
    }
}

/// The Unity cache folders under `root` (`...\Orbiters\UnityCache`): those no project leads to go with the caches; one a
/// project's `Library` is a link to stays, as does one whose record cannot say which project it is for.
fn unity_caches(root: &Path, top: &Path, targets: &mut Vec<Target>, kept: &mut Vec<Kept>) {
    if !real_dir(root) {
        return;
    }
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        if !real_dir(&path) {
            continue;
        }
        let record_file = path.with_extension("json");
        // The record a Unity cache keeps beside it (`orbiters-projects`' `storage.rs`): which project it is for.
        let project = std::fs::read(&record_file)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v["project"].as_str().filter(|p| !p.is_empty()).map(PathBuf::from));
        match project {
            Some(project) if !library_leads_to(&project, &path) => {
                targets.push(Target { part: Part::Caches, top: top.to_path_buf(), path: path.clone(), kind: Kind::Folder });
                targets.push(Target { part: Part::Caches, top: top.to_path_buf(), path: record_file, kind: Kind::File });
            }
            Some(project) => kept.push(Kept {
                what: orbiters_i18n::tr!(
                    "A Unity cache, kept: the Library of {project} is a link to it, and removing it would break that project. Use Unity projects' storage in the app to move it back, or delete the project's Library link first.",
                    project = project.display()
                ),
                path: Some(path),
            }),
            None => kept.push(Kept { what: tr("A Unity cache, kept: its record does not say which project it is for.").into(), path: Some(path) }),
        }
    }
}

/// Every person-chosen thing to remove, from the folders in `roots` (`programs`: the file stems of the install's programs,
/// whose crash logs are N4N0's).
pub fn plan(roots: &Roots, programs: &[String]) -> Plan {
    let mut plan = Plan::default();
    let (local, config) = (&roots.local, &roots.config);
    let shared = roots.shared();
    let folder = |part, top: &Path, path: PathBuf| Target { part, top: top.to_path_buf(), path, kind: Kind::Folder };
    // Settings and sign-ins: N4N0's settings folder whole (its settings, its keys and sealed sign-ins, My devices' keys,
    // its histories), the window's background pictures, what was made for the avatar on Home, the sounds chosen for automations, and the shared folder's sign-ins and choices.
    plan.targets.push(folder(Part::Settings, config, config.join("Orbiters").join("Desktop")));
    plan.targets.push(folder(Part::Settings, local, shared.join("Desktop").join("Backgrounds")));
    plan.targets.push(folder(Part::Settings, local, shared.join("Desktop").join("Home")));
    plan.targets.push(folder(Part::Settings, local, shared.join("Desktop").join("Sounds")));
    // Caches: its cache folder, and the shared folder's caches, lists and logs (by name).
    plan.targets.push(folder(Part::Caches, local, shared.join("Desktop").join("cache")));
    plan.targets.push(folder(Part::Models, local, shared.join("Models")));
    if real_dir(&shared) {
        for target in install::own_targets(&shared, programs) {
            let name = target.0.strip_prefix(&shared).ok().and_then(|r| r.components().next()).map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
            let settings = SETTINGS_NAMES.contains(&name.as_str()) || SETTINGS_LISTS.iter().any(|l| install::of_list(l, &name));
            plan.targets.push(Target { part: if settings { Part::Settings } else { Part::Caches }, top: local.clone(), path: target.0, kind: target.1 });
        }
        unity_caches(&shared.join("UnityCache"), local, &mut plan.targets, &mut plan.kept);
    }
    for disk in &roots.other_disks {
        unity_caches(&disk.join("Orbiters").join("UnityCache"), disk, &mut plan.targets, &mut plan.kept);
    }
    // The person's own: where their captures are (the settings say, else the defaults), and the folders N4N0 made beside.
    for path in personal_folders(roots) {
        let top = path.parent().map(Path::to_path_buf).unwrap_or_default();
        plan.targets.push(folder(Part::Personal, &top, path));
    }
    plan.targets.retain(|t| std::fs::symlink_metadata(&t.path).is_ok());
    plan
}

/// The folders of the person's captures and pictures that exist: the sessions and raw captures folders (the app's settings,
/// else their defaults), and in `Documents\Orbiters` and `Pictures\Orbiters` what N4N0 made there. Never a folder that is,
/// or holds, one of Windows' own (a drive, the home folder, Documents...): a setting pointing there is refused.
pub fn personal_folders(roots: &Roots) -> Vec<PathBuf> {
    let settings = std::fs::read(roots.settings_file()).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let chosen = |key: &str| settings.as_ref().and_then(|s| s[key].as_str()).filter(|s| !s.is_empty()).map(PathBuf::from);
    let documents = roots.documents.as_ref().map(|d| d.join("Orbiters"));
    let mut folders = Vec::new();
    folders.extend(chosen("sessions_dir"));
    folders.extend(chosen("raw_captures_dir"));
    if let Some(d) = &documents {
        for name in ["Sessions", "Raw captures", "Shared captures", "Downloaded pictures", "From my devices"] { // i18n: not shown (the folders' names N4N0 makes)
            folders.push(d.join(name));
        }
    }
    folders.extend(roots.home.as_ref().map(|h| h.join("Orbiters").join("Sessions")));
    folders.extend(roots.pictures.as_ref().map(|p| p.join("Orbiters").join("Group banners")));
    let protected: Vec<&PathBuf> = [&roots.documents, &roots.pictures, &roots.home, &roots.desktop].into_iter().flatten().chain([&roots.local, &roots.config, &roots.temp]).collect();
    let mut seen = Vec::new();
    folders.retain(|f| {
        let key = install::same_key(f);
        let fresh = !seen.contains(&key);
        seen.push(key);
        fresh && f.is_absolute() && f.components().count() > 2 && !protected.iter().any(|p| p.starts_with(f)) && real_dir(f)
    });
    folders
}

/// What runs beside the uninstall that it must not pull a driver or an overlay out from under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Other {
    SteamVr,
    VrChat,
}

impl Other {
    pub fn name(self) -> &'static str {
        match self {
            Other::SteamVr => "SteamVR",
            Other::VrChat => "VRChat",
        }
    }
}

/// What the uninstall asks of Windows and the programs around it (a test's records what it was asked).
pub trait Machine {
    /// A text value of the person's registry (`HKCU`).
    fn registry_text(&self, key: &str, value: &str) -> Option<String>;
    fn registry_has_key(&self, key: &str) -> bool;
    /// True when the value was there and is gone.
    fn registry_delete_value(&self, key: &str, value: &str) -> bool;
    /// True when the key was there and is gone (with all under it).
    fn registry_delete_key(&self, key: &str) -> bool;
    /// SteamVR and VRChat, when they run (read only: nothing is closed by name).
    fn others_running(&self) -> Vec<Other>;
    /// Closes this install's programs as its own Quit does ([`install::close_app`]).
    fn close_app(&self, dir: &Path, programs: &[PathBuf], progress: &Progress, silent: bool) -> anyhow::Result<()>;
    /// What the FPS booster changed comes back ([`install::finish_booster`]).
    fn finish_booster(&self, progress: &Progress, silent: bool);
    /// SteamVR forgets the app's start and manifest.
    fn forget_steamvr_app(&self);
    /// The tracking smoothing driver leaves SteamVR's list and its files go.
    fn remove_driver(&self) -> Result<(), String>;
    /// SteamVR's settings file (`steamvr.vrsettings`).
    fn steamvr_settings(&self) -> Option<PathBuf>;
    /// The app's own `--uninstall-cleanup`, run from `dir`: its lines (`removed\t...`, `kept\t...\t...`).
    fn app_cleanup(&self, dir: &Path) -> Result<Vec<String>, String>;
    /// Explorer is told the shortcuts changed.
    fn refresh_shell(&self) {}
    /// Ends `programs`, each by its process whose whole path is one of them (never by name); whether none runs any more.
    fn end_programs(&self, programs: &[PathBuf]) -> bool;
}

/// The VRChat bridge add-on's folder in the local data (`orbiters-desktop`'s `addon/store.rs`): the app's entirely, and removed with
/// it whatever is chosen (its program is a private one, never left on a computer).
pub const ADDON_FOLDER: &str = "N4N0 add-on";

/// The add-on's programs under `folder`, found through real folders only (none is looked for through a link).
fn addon_programs(top: &Path, folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if pinned_way(top, &folder.join("x")).is_none() {
        return found;
    }
    let mut folders = vec![(folder.to_path_buf(), 0)];
    while let Some((at, depth)) = folders.pop() {
        for entry in std::fs::read_dir(&at).into_iter().flatten().flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
            if is_reparse(&meta) {
                continue;
            }
            if meta.is_dir() && depth < 8 {
                folders.push((entry.path(), depth + 1));
            } else if meta.is_file() && entry.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
                found.push(entry.path());
            }
        }
    }
    found
}

/// The notifications' name and icon for Windows (`orbiters-desktop`'s `system_notice.rs`).
pub const NOTIFICATION_KEY: &str = r"Software\Classes\AppUserModelId\Orbiters.N4N0";
/// Retries the setup leaves for the next sign-in (`system.rs`).
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const RUN_ONCE_VALUES: &[&str] = &["OrbitersN4N0UpdateRetry", "OrbitersN4N0Recover"];
/// SteamVR's sections for the app in `steamvr.vrsettings`: its own (bindings, start), the one SteamVR makes for its program,
/// and the smoothing driver's.
const STEAMVR_SECTIONS: &[&str] = &[orbiters_update::STEAMVR_APP_KEY, "system.generated.orbiters-desktop.exe", "driver_orbiters_smooth"];

/// `text` (`steamvr.vrsettings`) without the app's sections; `None` when it has none or is not a settings file.
pub fn without_steamvr_sections(text: &str) -> Option<String> {
    let mut settings: serde_json::Value = serde_json::from_str(text).ok()?;
    let object = settings.as_object_mut()?;
    let before = object.len();
    object.retain(|key, _| !STEAMVR_SECTIONS.iter().any(|s| key.eq_ignore_ascii_case(s)));
    (object.len() != before).then(|| serde_json::to_string_pretty(&settings).unwrap_or_default())
}

/// What became of an uninstall.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// What was removed, in words.
    pub removed: Vec<String>,
    /// What stays, why and where.
    pub kept: Vec<Kept>,
    /// What could not be removed (in use?): the uninstall can be run again for it.
    pub left: Vec<String>,
    /// The log, in the temporary folder.
    pub log: Option<PathBuf>,
    /// Nothing of the app was found at all.
    pub nothing_found: bool,
}

/// The uninstall's log, in the temporary folder: every step as it is done, so that a run that is cut leaves what it did.
pub struct Log {
    path: Option<PathBuf>,
}

impl Log {
    pub fn open(temp: &Path) -> Self {
        let stamp = time::OffsetDateTime::now_utc().unix_timestamp();
        // (The folder may not be there yet: a setup sandbox's stand-in, or a Temp cleared meanwhile.)
        let _ = std::fs::create_dir_all(temp);
        let path = temp.join(format!("Orbiters-N4N0-uninstall-{stamp}.log"));
        let made = std::fs::write(&path, format!("Orbiters - N4N0 uninstall, {}\n", env!("ORBITERS_VERSION"))).is_ok(); // i18n: not shown (a log)
        Self { path: made.then_some(path) }
    }

    pub fn line(&self, text: &str) {
        eprintln!("{text}");
        if let Some(path) = &self.path {
            use std::io::Write as _;
            if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(path) {
                let _ = writeln!(file, "{text}");
            }
        }
    }
}

/// The uninstall was cancelled by the person before anything was removed.
#[derive(Debug)]
pub struct Cancelled;
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr("The uninstall was cancelled: nothing was removed."))
    }
}
impl std::error::Error for Cancelled {}

/// Whether anything of the app is on this account when no install record is: its entries, shortcuts or folders.
pub fn leftovers(roots: &Roots, machine: &dyn Machine) -> bool {
    let shortcut = |d: &Option<PathBuf>| d.as_ref().is_some_and(|d| d.join(format!("{DISPLAY_NAME}.lnk")).exists());
    machine.registry_has_key(UNINSTALL_KEY)
        || machine.registry_text(RUN_KEY, RUN_VALUE).is_some_and(|v| v.to_ascii_lowercase().contains(&APP_EXE.to_ascii_lowercase()))
        || machine.registry_has_key(NOTIFICATION_KEY)
        || shortcut(&roots.start_menu)
        || shortcut(&roots.desktop)
        || roots.config.join("Orbiters").join("Desktop").exists()
        || roots.shared().join("Desktop").exists()
        || roots.shared().join("Models").exists()
        || roots.shared().join(ADDON_FOLDER).exists()
}

/// How long the uninstall waits for SteamVR and VRChat to close, in the window, before it says it still waits.
const OTHERS_STEP: Duration = Duration::from_millis(500);

/// Uninstalls the install in `dir` (`None`: none is left, only what an earlier run or an old install left elsewhere),
/// removing what always goes and what `choices` asks. `silent`: nobody to ask (nothing waits for SteamVR, nothing is closed
/// by force). An error only when the program files could not be removed or the person cancelled; anything else that stays is
/// in the summary.
pub fn uninstall_with(dir: Option<&Path>, choices: Choices, progress: &Progress, silent: bool, roots: &Roots, machine: &dyn Machine) -> anyhow::Result<Summary> {
    let log = Log::open(&roots.temp);
    let mut summary = Summary { log: log.path.clone(), ..Default::default() };
    log.line(&format!("folder: {:?}, choices: {choices:?}, silent: {silent}", dir)); // i18n: not shown (a log)
    let record = match dir {
        Some(dir) => InstallRecord::load(dir).map_err(|e| crate::swap::unreadable(&dir.join(RECORD_FILE), e))?,
        None => None,
    };
    let dir = dir.filter(|_| record.is_some());
    if dir.is_none() && !leftovers(roots, machine) {
        log.line("nothing of the app was found"); // i18n: not shown (a log)
        summary.nothing_found = true;
        progress.done_with(1.0, tr("Nothing was left to remove"));
        return Ok(summary);
    }

    // 1. The app closes, as its own Quit does.
    if let (Some(dir), Some(record)) = (dir, &record) {
        progress.step(0.04, tr("Closing Orbiters - N4N0…"));
        machine.close_app(dir, &install::own_programs(dir, record.files.iter().map(String::as_str)), progress, silent)?;
        log.line("the app is closed"); // i18n: not shown (a log)
    }
    // 1b. The VRChat bridge add-on's program, should one still run (the app ends it with itself; an older one may not have): its
    // folder goes below.
    let addon_running = addon_programs(&roots.local, &roots.shared().join(ADDON_FOLDER));
    if !addon_running.is_empty() && !machine.end_programs(&addon_running) {
        log.line("the add-on's program still runs"); // i18n: not shown (a log)
    }
    // 2. SteamVR and VRChat: never a driver or an overlay pulled out of a live session. The window waits for them to close
    // (the person may go on at once); a quiet run goes on, and SteamVR lets go of the driver when it closes.
    let mut others = machine.others_running();
    if !others.is_empty() && !silent {
        progress.step(0.06, tr("Waiting for SteamVR and VRChat to close…"));
        while !others.is_empty() && !progress.going_on() {
            progress.waiting(others.iter().map(|o| o.name().to_string()).collect());
            if progress.cancelled() {
                progress.waiting(Vec::new());
                log.line("cancelled while SteamVR or VRChat ran"); // i18n: not shown (a log)
                return Err(Cancelled.into());
            }
            std::thread::sleep(OTHERS_STEP);
            others = machine.others_running();
        }
        progress.waiting(Vec::new());
    }
    let steamvr_runs = others.contains(&Other::SteamVr);
    log.line(&format!("running beside: {others:?}")); // i18n: not shown (a log)

    // 3. An update that was cut: put back whole first, so that its files go with the rest.
    let record = match (dir, record) {
        (Some(dir), Some(_)) => {
            crate::swap::recover(dir)?;
            InstallRecord::load(dir).map_err(|e| crate::swap::unreadable(&dir.join(RECORD_FILE), e))?
        }
        _ => None,
    };

    // 4. What only the app knows how to undo: the bridge's entries in other tools.
    if let (Some(dir), Some(record)) = (dir, &record) {
        if record.app_cleanup {
            progress.step(0.1, tr("Removing the VRChat bridge from Claude Code and Codex…"));
            match machine.app_cleanup(dir) {
                Ok(lines) => {
                    for line in lines {
                        log.line(&format!("app: {line}")); // i18n: not shown (a log)
                        let mut parts = line.splitn(3, '\t');
                        match (parts.next(), parts.next(), parts.next()) {
                            (Some("removed"), Some(what), _) => summary.removed.push(said(what)),
                            (Some("kept"), Some(what), why) => summary.kept.push(Kept { what: format!("{}: {}", said(what), said(why.unwrap_or_default())), path: None }),
                            _ => {}
                        }
                    }
                }
                Err(e) => {
                    log.line(&format!("app cleanup: {e}")); // i18n: not shown (a log)
                    summary.kept.push(Kept { what: tr!("The VRChat bridge's entry in Claude Code or Codex could not be checked: {error}", error = e), path: None });
                }
            }
        }
    }

    // 5. What the FPS booster changed comes back.
    progress.step(0.14, tr("Putting back what the FPS booster changed…"));
    machine.finish_booster(progress, silent);

    // 6. Windows' entries.
    progress.step(0.2, tr("Removing it from Windows…"));
    let ours_here = |value: Option<String>| match (dir, value) {
        (Some(dir), Some(v)) => install::same_key(Path::new(v.trim_matches('"').split("\" ").next().unwrap_or(""))).starts_with(&format!("{}\\", install::same_key(dir))),
        // No install left: only a value naming the app's program.
        (None, Some(v)) => v.to_ascii_lowercase().contains(&APP_EXE.to_ascii_lowercase()),
        _ => false,
    };
    let entry_location = machine.registry_text(UNINSTALL_KEY, "InstallLocation");
    let entry_ours = match (dir, &entry_location) {
        (Some(dir), Some(location)) => install::same_dir(Path::new(location), dir),
        (_, None) => machine.registry_has_key(UNINSTALL_KEY),
        // Another folder's install: its entry is not this one's.
        (None, Some(location)) => !Path::new(location).join(RECORD_FILE).exists(),
    };
    if entry_ours && machine.registry_delete_key(UNINSTALL_KEY) {
        summary.removed.push(tr("Its entry in Windows' installed apps").into());
    }
    if ours_here(machine.registry_text(RUN_KEY, RUN_VALUE)) && machine.registry_delete_value(RUN_KEY, RUN_VALUE) {
        summary.removed.push(tr("Its start with Windows").into());
    }
    for value in RUN_ONCE_VALUES {
        if machine.registry_delete_value(RUN_ONCE, value) {
            log.line(&format!("removed RunOnce {value}")); // i18n: not shown (a log)
        }
    }
    if machine.registry_delete_key(AUTOMATION_KEY) {
        log.line("removed what opens .automation files"); // i18n: not shown (a log)
    }
    if machine.registry_delete_key(LINK_KEY) {
        log.line("removed what opens the app's links"); // i18n: not shown (a log)
    }
    if machine.registry_text(AUTOMATION_END, "").is_some_and(|c| c == AUTOMATION_CLASS) {
        machine.registry_delete_key(AUTOMATION_END);
    } else {
        // Another program's: only our own line in it goes.
        machine.registry_delete_value(&format!(r"{AUTOMATION_END}\OpenWithProgids"), AUTOMATION_CLASS);
    }
    if machine.registry_delete_key(NOTIFICATION_KEY) {
        summary.removed.push(tr("Its name for Windows' notifications").into());
    }

    // 7. Shortcuts: the record's, and where the setup puts them (an older record names none).
    let mut shortcuts: Vec<PathBuf> = [&roots.start_menu, &roots.desktop].into_iter().flatten().map(|d| d.join(format!("{DISPLAY_NAME}.lnk"))).collect();
    for made in record.iter().flat_map(|r| r.made.iter()) {
        if let Made::Shortcut(at) = made {
            shortcuts.push(PathBuf::from(at));
        }
    }
    let mut shortcuts_gone = false;
    for link in shortcuts {
        let named = link.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&format!("{DISPLAY_NAME}.lnk")));
        if named && std::fs::symlink_metadata(&link).is_ok_and(|m| m.is_file()) && install::remove_file(&link).is_ok() {
            log.line(&format!("removed {}", link.display())); // i18n: not shown (a log)
            shortcuts_gone = true;
        }
    }
    if shortcuts_gone {
        summary.removed.push(tr("Its shortcuts").into());
    }
    machine.refresh_shell();

    // 8. SteamVR: the app's start and manifest, the driver, and SteamVR's own sections for them once it is closed.
    progress.step(0.26, tr("Removing it from SteamVR…"));
    machine.forget_steamvr_app();
    match machine.remove_driver() {
        Ok(()) => summary.removed.push(tr("Its SteamVR driver (tracking smoothing) and its start with SteamVR").into()),
        Err(e) => {
            log.line(&format!("the smoothing driver: {e}")); // i18n: not shown (a log)
            summary.left.push(tr!("The SteamVR driver: {error}", error = e));
        }
    }
    if let Some(file) = machine.steamvr_settings() {
        match std::fs::read_to_string(&file).ok().and_then(|t| without_steamvr_sections(&t)) {
            Some(_) if steamvr_runs => summary.kept.push(Kept {
                what: tr("SteamVR's settings for the app's controls and driver: SteamVR was running. They are harmless, and go if you run the uninstall again once it is closed.").into(),
                path: Some(file.clone()),
            }),
            Some(text) => {
                let draft = file.with_extension("vrsettings.orbiters-uninstall");
                let written = std::fs::write(&draft, text).and_then(|_| std::fs::rename(&draft, &file));
                match written {
                    Ok(()) => summary.removed.push(tr("SteamVR's settings for its controls and driver").into()),
                    Err(e) => {
                        let _ = std::fs::remove_file(&draft);
                        summary.left.push(tr!("SteamVR's settings could not be written: {error}", error = e));
                    }
                }
            }
            None => {}
        }
    }

    // 9. The program files.
    if let (Some(dir), Some(record)) = (dir, &record) {
        progress.step(0.35, tr("Removing its files…"));
        let failed = install::remove_program_files(dir, record, &mut |fraction, label| progress.step(fraction, label));
        for f in &failed {
            log.line(&format!("not removed: {f}")); // i18n: not shown (a log)
        }
        anyhow::ensure!(failed.is_empty(), "{}", tr!("These files could not be removed (in use?): {files}", files = failed.join(", ")));
        summary.removed.push(tr!("The program, in {folder}", folder = dir.display()));
    }

    // 10. Always: downloaded updates, and the app's leftovers in the temporary folder.
    progress.step(0.88, tr("Tidying up…"));
    let shared = roots.shared();
    if std::fs::symlink_metadata(shared.join("Desktop").join("updates")).is_ok() {
        remove_target(&Target { part: Part::Caches, top: roots.local.clone(), path: shared.join("Desktop").join("updates"), kind: Kind::Folder }, &mut summary, &log);
    }
    remove_temporaries(&roots.temp, &log);
    // The VRChat bridge add-on, all of it, whatever was chosen; through real folders only, and what is in use is said.
    let addon = shared.join(ADDON_FOLDER);
    if std::fs::symlink_metadata(&addon).is_ok() {
        let before = summary.left.len();
        remove_target(&Target { part: Part::Caches, top: roots.local.clone(), path: addon, kind: Kind::Folder }, &mut summary, &log);
        if summary.left.len() == before {
            summary.removed.push(tr("The VRChat bridge add-on").into());
        }
    }

    // 11. What the person chose.
    let programs: Vec<String> = record.iter().flat_map(|r| r.files.iter()).filter_map(|f| f.strip_suffix(".exe")).filter(|s| !s.contains(['/', '\\'])).map(str::to_string).collect();
    let programs = if programs.is_empty() { vec!["orbiters-desktop".to_string(), "orbiters-setup".to_string()] } else { programs };
    let plan = plan(roots, &programs);
    for part in Part::ALL {
        let targets: Vec<&Target> = plan.of(part).collect();
        if targets.is_empty() {
            continue;
        }
        if !choices.wants(part) {
            let at = match part {
                Part::Settings => Some(roots.config.join("Orbiters").join("Desktop")),
                Part::Models => Some(shared.join("Models")),
                Part::Caches => Some(shared.clone()),
                Part::Personal => targets.first().and_then(|t| t.path.parent().map(Path::to_path_buf)),
            };
            summary.kept.push(Kept { what: tr!("{part}: kept, as you chose.", part = part.title()), path: at });
            continue;
        }
        let before = summary.left.len();
        for target in targets {
            remove_target(target, &mut summary, &log);
        }
        if summary.left.len() == before {
            summary.removed.push(part.title().to_string());
        }
    }
    summary.kept.extend(plan.kept.iter().cloned());
    if choices.caches {
        // The FPS booster's frame logs (Off by default) and its reminder, by its own rules.
        if pinned_way(&roots.local, &shared.join("logs").join("x")).is_some() {
            orbiters_booster::log::remove_logs(&shared.join("logs"));
        }
        let booster = shared.join("booster");
        if pinned_way(&roots.local, &booster.join("to-put-back.json")).is_some() {
            let _ = std::fs::remove_file(booster.join("to-put-back.json"));
            let _ = std::fs::remove_dir(&booster);
        }
    }
    // Folders left empty: N4N0's own, then the shared ones (another tool's file keeps them; a link stays a link).
    for empty in [
        shared.join("logs"),
        shared.join("UnityCache"),
        shared.join("Desktop"),
        shared.clone(),
        roots.config.join("Orbiters"),
    ]
    .into_iter()
    .chain(roots.other_disks.iter().flat_map(|d| [d.join("Orbiters").join("UnityCache"), d.join("Orbiters")]))
    .chain(roots.documents.iter().map(|d| d.join("Orbiters")))
    .chain(roots.home.iter().map(|h| h.join("Orbiters")))
    .chain(roots.pictures.iter().map(|p| p.join("Orbiters")))
    {
        if real_dir(&empty) {
            let _ = std::fs::remove_dir(&empty);
        }
    }

    // 12. What it cannot remove, said.
    if roots.config.join("Unity").join("Editor-5.x").join("Preferences").join("MCB").join("account.dat").exists() {
        summary.kept.push(Kept { what: tr("Your Orbiters account's sign-in for the Orbiters Unity tools: they share it. Sign out there to remove it.").into(), path: None });
    }
    summary.kept.push(Kept {
        what: tr("Any Windows Firewall rule Windows made when you let the app use the network: removing one needs administrator rights (Windows Security, Firewall, Allow an app through firewall).").into(),
        path: None,
    });
    for line in summary.removed.iter().map(|r| format!("removed: {r}")).chain(summary.kept.iter().map(|k| format!("kept: {} {}", k.what, k.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default()))).chain(summary.left.iter().map(|l| format!("left: {l}"))) {
        log.line(&line);
    }
    progress.done_with(1.0, tr("Uninstalled"));
    Ok(summary)
}

/// The app's cleanup lines (`orbiters-desktop`'s `uninstall_cleanup.rs`, in English) as the person reads them.
fn said(text: &str) -> String {
    if let Some(name) = text.strip_prefix("the VRChat bridge in ") {
        return tr!("The VRChat bridge's entry in {name}", name = name);
    }
    if text == "it leads to another computer: not the app's" { // i18n: not shown (the app's line, read)
        return tr("it leads to another computer, so it is not the app's").to_string();
    }
    text.to_string()
}

/// Removes `target` through real folders only; what could not be, in the summary.
fn remove_target(target: &Target, summary: &mut Summary, log: &Log) {
    if std::fs::symlink_metadata(&target.path).is_err() {
        return;
    }
    let result = match pinned_way(&target.top, &target.path) {
        Some(_pins) => remove_owned(&target.path, target.kind).map_err(|e| format!("{} ({e})", target.path.display())),
        None => Err(tr!("{path} is reached through a link to another folder: nothing in it was removed", path = target.path.display())),
    };
    match result {
        Ok(()) => log.line(&format!("removed {}", target.path.display())), // i18n: not shown (a log)
        Err(e) => {
            log.line(&format!("left {e}")); // i18n: not shown (a log)
            summary.left.push(e);
        }
    }
}

/// N4N0's leftovers in the temporary folder ([`TEMP_PREFIXES`]): each a file or a real folder, never through a link; the
/// uninstaller's own copy that runs now stays (it goes once it has ended).
fn remove_temporaries(temp: &Path, log: &Log) {
    let me = std::env::current_exe().ok().map(|p| install::same_key(&p));
    for entry in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !TEMP_PREFIXES.iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let path = entry.path();
        if me.as_deref() == Some(install::same_key(&path).as_str()) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        let kind = if meta.is_dir() && !is_reparse(&meta) { Kind::Folder } else { Kind::File };
        if remove_owned(&path, kind).is_ok() {
            log.line(&format!("removed {}", path.display())); // i18n: not shown (a log)
        }
    }
}

/// The exit code of an uninstall: 0 done, 1 failed (or not installed), 2 cancelled, 3 done with something left (the summary
/// says what; running it again finishes it).
pub fn exit_code(result: &anyhow::Result<Summary>) -> i32 {
    match result {
        Ok(summary) if summary.left.is_empty() => 0,
        Ok(_) => 3,
        Err(e) if e.downcast_ref::<Cancelled>().is_some() => 2,
        Err(_) => 1,
    }
}

/// This computer's [`Machine`].
pub struct Windows;

impl Machine for Windows {
    fn registry_text(&self, key: &str, value: &str) -> Option<String> {
        crate::system::read_text(key, value)
    }
    fn registry_has_key(&self, key: &str) -> bool {
        crate::system::has_key(key)
    }
    fn registry_delete_value(&self, key: &str, value: &str) -> bool {
        crate::system::delete_value(key, value)
    }
    fn registry_delete_key(&self, key: &str) -> bool {
        crate::system::delete_key(key)
    }
    fn others_running(&self) -> Vec<Other> {
        crate::system::others_running()
    }
    fn close_app(&self, dir: &Path, programs: &[PathBuf], progress: &Progress, silent: bool) -> anyhow::Result<()> {
        install::close_app(dir, programs, progress, silent)
    }
    fn end_programs(&self, programs: &[PathBuf]) -> bool {
        if crate::system::processes_of(programs).is_empty() {
            return true;
        }
        crate::system::terminate_programs(programs);
        crate::system::wait_for_programs(programs, Duration::from_secs(5), || false)
    }
    // In the setup sandbox, what is the person's own stays untouched: the FPS booster's journal, SteamVR, its driver
    // list and settings, and the other tools' settings the app's cleanup would change.
    fn finish_booster(&self, progress: &Progress, silent: bool) {
        if orbiters_update::setup_sandbox().is_none() {
            install::finish_booster(progress, silent)
        }
    }
    fn forget_steamvr_app(&self) {
        crate::system::forget_steamvr();
    }
    fn remove_driver(&self) -> Result<(), String> {
        if orbiters_update::setup_sandbox().is_some() {
            return Ok(());
        }
        orbiters_smooth::uninstall().map_err(|e| format!("{e:#}"))
    }
    fn steamvr_settings(&self) -> Option<PathBuf> {
        orbiters_update::setup_sandbox().is_none().then(orbiters_booster::vrsettings::settings_path_for_user).flatten()
    }
    fn app_cleanup(&self, dir: &Path) -> Result<Vec<String>, String> {
        if orbiters_update::setup_sandbox().is_some() {
            return Ok(vec!["kept\tthe VRChat bridge in Claude Code and Codex\tthe setup sandbox changes no other tool".into()]); // i18n: not shown (a test's sandbox)
        }
        crate::system::run_for_lines(&dir.join(APP_EXE), &["--uninstall-cleanup"], Duration::from_secs(60))
    }
    fn refresh_shell(&self) {
        crate::system::refresh_shell();
    }
}

/// This Windows account's uninstall of `dir`.
pub fn uninstall(dir: Option<&Path>, choices: Choices, progress: &Progress, silent: bool) -> anyhow::Result<Summary> {
    uninstall_with(dir, choices, progress, silent, &Roots::real(), &Windows)
}

#[cfg(test)]
#[path = "uninstall_tests.rs"]
mod tests;
