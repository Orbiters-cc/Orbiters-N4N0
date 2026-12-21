//! VR play's favourite headset and the programs that start with VRChat ([`orbiters_core::vr_start`], batch 1216): what
//! the service does with them. SteamVR's files are written by the service alone, only while SteamVR is closed and never
//! from a sandboxed app or a test; while SteamVR runs, its startup switches are told through its own API by whoever holds
//! the SteamVR connection (the overlay, or the service when the overlay is off).

use crate::controller::Shared;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_core::vr_start::{self as core, HeadsetSeen, SteamFiles, Switch, VrStartSettings};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A sandboxed app (a live check's) may be shown a real SteamVR's files, read only: the `openvrpaths.vrpath` named here.
pub const VRPATH_VARIABLE: &str = "ORBITERS_VR_START_VRPATH";

/// An app that is not the person's own: a sandboxed one (its own account folders), a harness's or a test's.
fn sandboxed() -> bool {
    std::env::var_os(orbiters_home::SANDBOX_VARIABLE).is_some() || crate::children::sandboxed_service().is_some() || orbiters_core::paths::roots().is_some()
}

/// SteamVR's files: the person's own; in a sandboxed app only those [`VRPATH_VARIABLE`] names (read only); none in a test.
pub fn files() -> Option<SteamFiles> {
    if cfg!(test) {
        return None;
    }
    if sandboxed() {
        let named = std::env::var_os(VRPATH_VARIABLE)?;
        return SteamFiles::from_vrpath(&std::fs::read_to_string(named).ok()?);
    }
    SteamFiles::for_user()
}

/// Whether SteamVR's files may be written here: the person's own app, SteamVR closed, and not the developer VR sandbox's
/// SteamVR (which restores its own copy of the files).
fn may_write() -> bool {
    !cfg!(test) && !sandboxed() && !orbiters_openvr::server_running() && !crate::steamvr_start::sandbox_runs()
}

/// The copy of `steamvr.vrsettings` as it was before N4N0's last change to it.
fn backup_path() -> PathBuf {
    orbiters_core::paths::platform_settings_file().with_file_name("steamvr.vrsettings.before-n4n0")
}

/// Whether SteamVR's files owe the settings something: the favourite not the one written, or switches waiting.
pub fn owed(vr: &VrStartSettings) -> bool {
    vr.favourite.as_deref() != vr.applied.as_ref().map(|a| a.driver.as_str()) || !vr.steamvr_pending.is_empty()
}

/// Only an unchanged, held priority needs no work. A switch may have changed even when
/// the number waiting and the timestamp of the unrelated headset file are identical.
#[derive(PartialEq)]
struct Attempt {
    favourite: Option<String>,
    modified: Option<std::time::SystemTime>,
    switches: Vec<Switch>,
}

impl Attempt {
    fn new(vr: &VrStartSettings, modified: Option<std::time::SystemTime>) -> Self {
        Self { favourite: vr.favourite.clone(), modified, switches: vr.steamvr_pending.clone() }
    }
}

static TRIED: Mutex<Option<(Attempt, std::time::Instant)>> = Mutex::new(None);

/// SteamVR's files told what the settings say, while SteamVR is closed: the favourite's key (or its undo) and the
/// startup switches waiting. `always`: right before a VR start, the file is read again whatever was done before (a
/// restored copy gets the key back: H7). Never blocks long: one small file read and written.
pub fn settle(ctl: &Shared, always: bool) {
    tell_if_not_the_favourite(ctl, &ctl.view().settings.vr_start);
    if !may_write() {
        return;
    }
    // One writer at a time: in this process (the keeper's turn and a Play), and across processes (a file lock), each
    // reading the settings and SteamVR's file only once it holds the turn.
    static ONE: Mutex<()> = Mutex::new(());
    let _turn = ONE.locked();
    let vr = ctl.view().settings.vr_start.clone();
    // Once per run of the app even when nothing seems owed: a record lost leaves a key only the copy of before tells.
    let first = TRIED.locked().is_none();
    if !(always || first || owed(&vr)) {
        return;
    }
    let Some(files) = files() else { return };
    let modified = std::fs::metadata(files.settings()).and_then(|m| m.modified()).ok();
    let attempt = Attempt::new(&vr, modified);
    if !always && TRIED.locked().as_ref().is_some_and(|(last, at)| *last == attempt && at.elapsed().as_secs() < 15) {
        return;
    }
    let Some(_across) = lock_across() else {
        log_warn!("VR play's headset: another Orbiters - N4N0 is changing SteamVR's settings; left for now"); // i18n: not shown (a log's line)
        return;
    };
    if !may_write() {
        return;
    }
    *TRIED.locked() = Some((attempt, std::time::Instant::now()));
    match core::plan_file(&files.settings(), &backup_path(), vr.favourite.as_deref(), vr.applied.as_ref()) {
        Ok(plan) => {
            if let Some(hold) = &plan.done.hold {
                log_info!("VR play's headset: {hold:?} holds the favourite; nothing written for it", hold = hold); // i18n: not shown (a log's line)
            }
            // The record first: an app stopped between the two writes still knows what it wrote.
            if plan.done.applied != vr.applied {
                let next = plan.done.applied.clone();
                ctl.update_settings(move |s| s.vr_start.applied = next);
            }
            match core::commit_file(&files.settings(), &backup_path(), &plan) {
                Ok(()) => {
                    if plan.done.text.is_some() {
                        log_info!("VR play's headset: SteamVR's settings now {what} (copy of before: {copy})", what = describe(plan.done.applied.as_ref(), vr.favourite.as_deref()), copy = backup_path().display()); // i18n: not shown (a log's line)
                    }
                }
                Err(e) => {
                    log_warn!("VR play's headset: SteamVR's settings were left as they are: {e}", e = e); // i18n: not shown (a log's line)
                    // The file did not change: nor does the record.
                    let back = vr.applied.clone();
                    ctl.update_settings(move |s| s.vr_start.applied = back);
                }
            }
        }
        Err(e) => log_warn!("VR play's headset: SteamVR's settings were left as they are: {e}", e = e), // i18n: not shown (a log's line)
    }
    let mut told: Vec<Switch> = Vec::new();
    for switch in &vr.steamvr_pending {
        match core::set_autolaunch_in(&files.vrappconfig(), &switch.key, switch.on) {
            Ok(()) => told.push(switch.clone()),
            Err(e) => log_warn!("VR play's tools: SteamVR's start of {key} was not changed: {e}", key = switch.key, e = e), // i18n: not shown (a log's line)
        }
    }
    if !told.is_empty() {
        // The next click can have the same size, key and value as a previous successful write.
        if let Some((last, _)) = TRIED.locked().as_mut() {
            last.switches.clear();
        }
        // A switch chosen again meanwhile stays waiting.
        ctl.update_settings(|s| acknowledge(&mut s.vr_start, &told));
    }
}

/// The lock across processes on SteamVR's files: an exclusive lock on a file of N4N0's own (beside its settings), held
/// while the guard lives. `None`: another process holds it for longer than a moment.
fn lock_across() -> Option<std::fs::File> {
    let path = orbiters_core::paths::platform_settings_file().with_file_name("vr-start.lock");
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path).ok()?;
    for _ in 0..20 {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(_) => return None,
        }
    }
    None
}

fn describe(applied: Option<&core::Applied>, favourite: Option<&str>) -> String {
    match (applied, favourite) {
        (Some(a), _) => format!("load driver {} first (loadPriority {} over {:?})", a.driver, a.wrote, a.previous), // i18n: not shown (a log's line)
        (None, Some(f)) => format!("leave driver {f} as the person set it"), // i18n: not shown (a log's line)
        (None, None) => "as before the favourite".into(), // i18n: not shown (a log's line)
    }
}

/// With SteamVR running and connected (`client`): the headset it uses added to N4N0's record, and the startup switches
/// waiting told to it. Only observations and successful changes are sent back.
pub fn on_steamvr(client: &orbiters_openvr::Client, vr: &VrStartSettings) -> (Option<HeadsetSeen>, Vec<Switch>) {
    let mut headset = None;
    if client.device_class(0) == orbiters_openvr::DeviceClass::Hmd {
        // Prop_TrackingSystemName, Prop_ManufacturerName, Prop_ModelNumber, Prop_SerialNumber.
        let text = |property: i32| client.string_property(0, property).unwrap_or_default();
        let seen = HeadsetSeen { driver: core::driver_name(&text(1000)), manufacturer: text(1005), model: text(1001), serial: text(1002), last_used: now() };
        if !seen.driver.is_empty() && seen.driver != "orbiters_sandbox" {
            headset = Some(seen);
        }
    }
    (headset, on_steamvr_switches(client, vr).unwrap_or_default())
}

pub fn steamvr_report(ctl: &Shared, headset: Option<HeadsetSeen>, told: &[Switch]) {
    ctl.update_settings(|s| {
        if let Some(seen) = headset {
            s.vr_start.headsets = core::record_seen(&s.vr_start.headsets, seen);
        }
        acknowledge(&mut s.vr_start, told);
    });
}

/// A reply can arrive after more clicks. Acknowledge only the exact choices that succeeded.
pub fn acknowledge(vr: &mut VrStartSettings, told: &[Switch]) {
    vr.steamvr_pending.retain(|pending| !told.contains(pending));
}

/// The switches SteamVR accepted. Failed requests stay pending.
pub fn on_steamvr_switches(client: &orbiters_openvr::Client, vr: &VrStartSettings) -> Option<Vec<Switch>> {
    let mut told = vr.steamvr_pending.clone();
    told.retain(|switch| match client.set_application_auto_launch(&switch.key, switch.on) {
        Ok(()) => true,
        Err(code) => {
            log_warn!("VR play's tools: SteamVR did not change the start of {key} (error {code})", key = switch.key, code = code); // i18n: not shown (a log's line)
            false
        }
    });
    (!told.is_empty()).then_some(told)
}

/// The headset SteamVR uses now, when it is not the favourite: what to tell the person (in their words), once per
/// SteamVR session.
pub fn not_the_favourite(vr: &VrStartSettings) -> Option<(String, String)> {
    let favourite = vr.favourite.as_deref()?;
    let now = vr.headsets.first()?;
    (now.driver != favourite).then(|| {
        let maker = core::Maker::of(&now.manufacturer, &now.model, &now.driver);
        (favourite.to_string(), core::model_name(&now.manufacturer, &now.model, maker))
    })
}

/// The SteamVR session last told about (its record's time).
static TOLD: Mutex<Option<i64>> = Mutex::new(None);

/// H8: SteamVR started on another headset than the favourite (it was not connected): said once, for a session recorded in
/// the last ten minutes.
fn tell_if_not_the_favourite(ctl: &Shared, vr: &VrStartSettings) {
    let Some(latest) = vr.headsets.first() else { return };
    if now() - latest.last_used > 600 || *TOLD.locked() == Some(latest.last_used) {
        return;
    }
    *TOLD.locked() = Some(latest.last_used);
    if let Some((favourite, used)) = not_the_favourite(vr) {
        let wanted = vr
            .headsets
            .iter()
            .find(|h| h.driver == favourite)
            .map(|h| core::model_name(&h.manufacturer, &h.model, core::Maker::of(&h.manufacturer, &h.model, &h.driver)))
            .unwrap_or_else(|| core::model_name("", "", core::Maker::of("", "", &favourite)));
        let words = if wanted.is_empty() {
            orbiters_i18n::tr!("Your favourite headset was not found as SteamVR started: it runs on {used}.", used = used)
        } else {
            orbiters_i18n::tr!("{wanted} was not found as SteamVR started: it runs on {used}.", wanted = wanted, used = used)
        };
        ctl.notify(crate::controller::NoticeKind::Info, words);
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

// ------------------------------------------------------------------------------------------------------------- the tools

/// Keep the OS handle of the child we created. Never reopen a PID, even if the image path matches.
#[derive(Default)]
struct Session {
    generation: u64,
    children: Vec<std::process::Child>,
}

impl Session {
    fn remember(&mut self, generation: u64, mut child: std::process::Child) {
        if self.generation == generation {
            self.children.push(child);
        } else {
            // The game ended while the OS was creating the child.
            close_child(&mut child);
        }
    }

    fn finish(&mut self) -> Vec<std::process::Child> {
        self.generation = self.generation.wrapping_add(1);
        std::mem::take(&mut self.children)
    }
}

static STARTED: Mutex<Session> = Mutex::new(Session { generation: 0, children: Vec::new() });

/// The programs that run here, by their path.
fn running_programs() -> Vec<PathBuf> {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet));
    system.processes().values().filter_map(|p| p.exe().map(Path::to_path_buf)).collect()
}

/// What starts with a play in that mode: N4N0's own tools, and for Desktop play the SteamVR applications it also starts
/// there (their own program; with VR, SteamVR starts those itself).
fn due_now(vr: &VrStartSettings, desktop: bool) -> Vec<(String, PathBuf, Vec<String>, bool)> {
    let apps = if desktop && vr.desktop_too.is_empty() {
        Vec::new()
    } else if let Some(files) = files() {
        let appconfig = std::fs::read_to_string(files.config.join("appconfig.json")).unwrap_or_default();
        let switches = files.vrappconfig();
        core::steamvr_apps(&appconfig, |p| std::fs::read_to_string(p).ok(), |key| !desktop && core::autolaunch_in(&switches, key))
    } else {
        Vec::new()
    };
    due_with_apps(vr, desktop, &apps)
}

fn due_with_apps(vr: &VrStartSettings, desktop: bool, apps: &[core::SteamVrApp]) -> Vec<(String, PathBuf, Vec<String>, bool)> {
    // At hand-off SteamVR may not have spawned its own startup apps yet. Leave those
    // executables to it even when a shortcut to one was added with the picker.
    let mut out = Vec::new();
    for tool in core::due(&vr.tools, desktop) {
        if !desktop && apps.iter().any(|a| a.autolaunch && a.binary.as_deref().is_some_and(|p| core::tool_id(p) == core::tool_id(&tool.path))) {
            continue;
        }
        out.push((tool.name.clone(), tool.path.clone(), tool.args.clone(), tool.close_with_vrchat));
    }
    if desktop {
        for app in apps.iter().filter(|a| vr.desktop_too.iter().any(|k| k.eq_ignore_ascii_case(&a.key))) {
            if let Some(binary) = &app.binary {
                out.push((app.name.clone(), binary.clone(), core::split_args(&app.arguments), false));
            }
        }
    }
    out
}

/// Right after VRChat's start was handed off (`desktop`: Play in Desktop): the programs due started, on a thread of their
/// own, each once (one that runs already is left), never holding the game's start. Not in a test.
pub fn after_start(ctl: &Shared, desktop: bool) {
    if cfg!(test) {
        return;
    }
    let vr = ctl.view().settings.vr_start.clone();
    if core::due(&vr.tools, desktop).is_empty() && (!desktop || vr.desktop_too.is_empty()) {
        return;
    }
    let generation = STARTED.locked().generation;
    let ctl = ctl.clone();
    std::thread::Builder::new()
        .name("vr-start-tools".into())
        .spawn(move || {
            // Consecutive profiles can hand off before the first worker has spawned anything.
            // Take the process snapshot inside the turn, after any earlier starts.
            static TURN: Mutex<()> = Mutex::new(());
            let _turn = TURN.locked();
            if STARTED.locked().generation != generation {
                return;
            }
            let due = due_now(&vr, desktop);
            let running = running_programs();
            let paths: Vec<&Path> = due.iter().map(|d| d.1.as_path()).collect();
            let chosen = core::to_start(&paths, &running);
            let mut failed = Vec::new();
            for (i, (name, path, args, close)) in due.into_iter().enumerate() {
                if !chosen.contains(&i) {
                    log_info!("VR play's tools: {name} runs already, or starts once for two tools", name = name); // i18n: not shown (a log's line)
                    continue;
                }
                if STARTED.locked().generation != generation {
                    break;
                }
                match start(&path, &args) {
                    Ok(child) => {
                        log_info!("VR play's tools: started {name} ({path})", path = path.display(), name = name); // i18n: not shown (a log's line)
                        if close {
                            STARTED.locked().remember(generation, child);
                        }
                    }
                    Err(e) => {
                        log_warn!("VR play's tools: {name} did not start: {e}", name = name, e = e); // i18n: not shown (a log's line)
                        failed.push(name);
                    }
                }
            }
            if !failed.is_empty() {
                ctl.notify(crate::controller::NoticeKind::Error, orbiters_i18n::tr!("Did not start with VRChat: {names}", names = failed.join(", ")));
            }
        })
        .or_log("a thread could not be started");
}

/// Starts a program as the person would: in its own folder, no window of ours, not tied to this app.
fn start(path: &Path, args: &[String]) -> std::io::Result<std::process::Child> {
    let mut command = std::process::Command::new(path);
    command.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if let Some(dir) = path.parent() {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB: it outlives the app; without the breakaway where a job refuses it.
        command.creation_flags(0x0000_0200 | 0x0100_0000);
        match command.spawn() {
            Ok(child) => return Ok(child),
            Err(_) => {
                command.creation_flags(0x0000_0200);
            }
        }
    }
    command.spawn()
}

fn close_child(child: &mut std::process::Child) {
    match child.try_wait() {
        Ok(Some(_)) => {}
        Ok(None) => {
            if let Err(e) = child.kill() {
                log_warn!("VR play's tools: could not close a program with VRChat: {e}", e = e); // i18n: not shown (a log's line)
            }
        }
        Err(e) => log_warn!("VR play's tools: could not check a program at exit: {e}", e = e), // i18n: not shown (a log's line)
    }
}

/// A successful hand-off can still fail before VRChat appears. An additional profile
/// starting or running keeps the current tools alive.
pub fn session_ended(before: &orbiters_core::launcher::Game, after: &orbiters_core::launcher::Game) -> bool {
    use orbiters_core::launcher::Game;
    matches!(before, Game::Running(_) | Game::Starting(_)) && matches!(after, Game::NotRunning | Game::NotInstalled | Game::NoEngine)
}

pub fn vrchat_ended() {
    let children = STARTED.locked().finish();
    for mut child in children {
        close_child(&mut child);
    }
}

/// A program chosen with "+": a shortcut is read for the program it opens and its arguments.
pub fn tool_from(path: &Path) -> Option<core::OwnTool> {
    let is_link = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
    let (target, args) = if is_link { shortcut_target(path)? } else { (path.to_path_buf(), Vec::new()) };
    if !target.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        return None;
    }
    let mut tool = core::OwnTool::at(&target, args);
    if is_link {
        if let Some(stem) = path.file_stem() {
            tool.name = stem.to_string_lossy().into_owned();
        }
    }
    Some(tool)
}

#[cfg(windows)]
fn shortcut_target(link: &Path) -> Option<(PathBuf, Vec<String>)> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    // SAFETY: COM on this thread, a shell link read from the file, buffers of the size passed.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shell.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link.as_os_str()), STGM_READ).ok()?;
        let mut target = [0u16; 1024];
        shell.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
        let mut args = [0u16; 2048];
        let _ = shell.GetArguments(&mut args);
        let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
        let target = PathBuf::from(text(&target));
        let args = core::split_args(&text(&args));
        (!target.as_os_str().is_empty()).then_some((target, args))
    }
}

#[cfg(not(windows))]
fn shortcut_target(_link: &Path) -> Option<(PathBuf, Vec<String>)> {
    None
}

/// VRCFaceTracking in a Steam library when SteamVR does not list it among its applications: offered as one of N4N0's own
/// tools (switched off until chosen).
pub fn face_tracking(files: &SteamFiles, steamvr_lists_it: bool, tools: &[core::OwnTool]) -> Option<core::OwnTool> {
    if steamvr_lists_it {
        return None;
    }
    let steam = files.steam()?;
    let vdf = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")).ok()?;
    let mut libraries = orbiters_core::vrchat_launch::libraries(&vdf);
    libraries.push(steam.to_path_buf());
    let path = core::face_tracking_in(&libraries)?;
    (!tools.iter().any(|t| t.id == core::tool_id(&path))).then(|| core::OwnTool { off: true, ..core::OwnTool::at(&path, Vec::new()) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::vr_start::Applied;

    #[test]
    fn a_late_steamvr_reply_never_erases_a_reversal_or_a_neighbour() {
        let sent = core::with_switch(&[], "a", true);
        let mut vr = VrStartSettings { steamvr_pending: core::with_switch(&sent, "b", true), ..Default::default() };
        vr.steamvr_pending = core::with_switch(&vr.steamvr_pending, "a", false);
        let current = vr.steamvr_pending.clone();
        acknowledge(&mut vr, &sent);
        assert_eq!(vr.steamvr_pending, current);
        acknowledge(&mut vr, &current[1..]);
        assert_eq!(vr.steamvr_pending, &current[..1]);
    }

    #[test]
    fn two_single_tool_changes_are_different_even_when_the_headset_file_does_not_change() {
        let mut vr = VrStartSettings { steamvr_pending: core::with_switch(&[], "a", true), ..Default::default() };
        let first = Attempt::new(&vr, None);
        vr.steamvr_pending = core::with_switch(&[], "b", true);
        assert!(first != Attempt::new(&vr, None));
        vr.steamvr_pending = core::with_switch(&[], "a", false);
        assert!(first != Attempt::new(&vr, None));
    }

    #[test]
    fn tools_end_with_the_last_game_even_after_a_failed_handoff() {
        use orbiters_core::launcher::{Game, LaunchMode};
        let running = Game::Running(LaunchMode::Vr);
        let starting = Game::Starting(LaunchMode::Desktop);
        assert!(session_ended(&starting, &Game::NotRunning));
        assert!(session_ended(&running, &Game::NotInstalled));
        assert!(session_ended(&running, &Game::NotRunning));
        assert!(!session_ended(&starting, &running));
        assert!(!session_ended(&running, &starting));
        assert!(!session_ended(&running, &running));
    }

    #[cfg(windows)]
    #[test]
    fn ending_play_closes_only_our_child_even_if_another_copy_has_the_same_path() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        // Two inert command interpreters waiting for EOF on independent pipes. No desktop input.
        let waiting = || {
            Command::new("cmd.exe").args(["/d", "/q"]).creation_flags(0x0800_0000)
                .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
        };
        let mut other = waiting();
        let mut session = Session::default();
        let generation = session.generation;
        session.remember(generation, waiting());
        let mut children = session.finish();
        assert_eq!(children.len(), 1);
        let mut owned = children.pop().unwrap();
        assert!(owned.try_wait().unwrap().is_none());
        close_child(&mut owned);
        assert!(!owned.wait().unwrap().success());
        assert!(other.try_wait().unwrap().is_none(), "a separate copy still belongs to the user");
        session.remember(generation, waiting());
        assert!(session.children.is_empty(), "a late child cannot belong to another session");
        drop(other.stdin.take());
        let _ = other.wait();
    }

    #[test]
    fn a_shortcut_and_an_autolaunch_manifest_have_one_starter_per_mode() {
        let tool = core::OwnTool::at(Path::new("C:/VR Tools/Face.exe"), vec![]);
        let settings = VrStartSettings { tools: vec![tool], ..Default::default() };
        let mut apps = [core::SteamVrApp {
            key: "face".into(), name: "Face".into(), binary: Some(PathBuf::from(r"c:\vr tools\face.exe")),
            arguments: String::new(), steam_app: None, autolaunch: true,
        }];
        assert!(due_with_apps(&settings, false, &apps).is_empty(), "SteamVR starts it");
        assert_eq!(due_with_apps(&settings, true, &apps).len(), 1);
        apps[0].autolaunch = false;
        assert_eq!(due_with_apps(&settings, false, &apps).len(), 1, "the shortcut now owns the VR start");
    }

    #[test]
    fn the_mode_and_launch_order_survive_missing_tools_and_unicode_paths() {
        let mut first = core::OwnTool::at(Path::new("C:/VR Tools/Étoile.exe"), vec!["two words".into()]);
        first.desktop = false;
        let second = core::OwnTool::at(Path::new("C:/VR Tools/音.exe"), vec![]);
        let mut last = core::OwnTool::at(Path::new("C:/VR Tools/last.exe"), vec![]);
        last.vr = false;
        let settings = VrStartSettings { tools: vec![first, second, last], ..Default::default() };
        let vr = due_now(&settings, false);
        assert_eq!(vr.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["Étoile", "音"]);
        assert_eq!(vr[0].2, ["two words"]);
        assert_eq!(due_now(&settings, true).iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["音", "last"]);
    }

    #[test]
    fn h4_tests_and_sandboxed_apps_never_reach_steamvrs_files() {
        assert!(files().is_none());
        assert!(!may_write());
    }

    #[test]
    fn h7_owed_is_a_favourite_not_written_or_a_switch_waiting() {
        let mut vr = VrStartSettings::default();
        assert!(!owed(&vr));
        vr.favourite = Some("oculus".into());
        assert!(owed(&vr));
        vr.applied = Some(Applied { driver: "oculus".into(), previous: None, wrote: core::FAVOURITE_PRIORITY });
        assert!(!owed(&vr));
        vr.favourite = None;
        assert!(owed(&vr), "cleared: the key is owed back");
        vr.applied = None;
        vr.steamvr_pending = core::with_switch(&[], "benaclejames.vrcft", true);
        assert!(owed(&vr));
    }

    #[test]
    fn h8_a_headset_other_than_the_favourite_is_said() {
        let mut vr = VrStartSettings { favourite: Some("oculus".into()), ..Default::default() };
        assert_eq!(not_the_favourite(&vr), None, "nothing seen yet");
        vr.headsets = vec![HeadsetSeen { driver: "lighthouse".into(), manufacturer: "Valve".into(), model: "Index".into(), ..Default::default() }];
        assert_eq!(not_the_favourite(&vr), Some(("oculus".into(), "Valve Index".into())));
        vr.headsets[0].driver = "oculus".into();
        assert_eq!(not_the_favourite(&vr), None);
    }

    #[cfg(windows)]
    #[test]
    fn t2_a_chosen_program_is_an_exe() {
        let tool = tool_from(Path::new("C:\\Tools\\VRCFaceTracking.exe")).unwrap();
        assert_eq!((tool.name.as_str(), tool.vr, tool.desktop, tool.off), ("VRCFaceTracking", true, true, false));
        assert!(tool_from(Path::new("C:\\Tools\\readme.txt")).is_none());
    }
}
