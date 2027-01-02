//! VR play's favourite headset and the programs that start with VRChat ([`orbiters_core::vr_start`], batch 1216): what
//! the service does with them. SteamVR's files are written by the service alone, only while SteamVR is closed and never
//! from a sandboxed app or a test; while SteamVR runs, its startup switches are told through its own API by whoever holds
//! the SteamVR connection (the overlay, or the service when the overlay is off).

use crate::controller::video_cacher::is_cacher;
use crate::controller::Shared;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_core::vr_start::{self as core, HeadsetSeen, SteamFiles, Switch, VrStartSettings};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(target_os = "macos")]
pub(crate) mod mac;

/// A program started here, by what tells it from any other: its own handle, on a Mac the process its app came up as.
#[cfg(not(target_os = "macos"))]
type Started = std::process::Child;
#[cfg(target_os = "macos")]
type Started = mac::Started;

/// Programs can start with VRChat here: with a headset's Play or a desktop's.
pub const HERE: bool = orbiters_core::vrchat_launch::VR_HERE || cfg!(target_os = "macos");

/// A sandboxed app (a live check's) may be shown a real SteamVR's files, read only: the `openvrpaths.vrpath` named here.
pub const VRPATH_VARIABLE: &str = "ORBITERS_VR_START_VRPATH";

pub(crate) use crate::children::sandboxed;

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
    keep_choices(ctl, always);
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
            // Tried again as long as it waits (every 15 seconds): each cause is one report a run of the app, then a line of the log.
            Err(e) if new_cause(&e) => log_warn!("VR play's tools: SteamVR's start of {key} was not changed: {e}", key = switch.key, e = e), // i18n: not shown (a log's line)
            Err(e) => log_info!("VR play's tools: SteamVR's start of {key} is still not changed: {e}", key = switch.key, e = e), // i18n: not shown (a log's line)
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

/// Whether a switch was not left unchanged for this cause before, in this run of the app.
fn new_cause(e: &anyhow::Error) -> bool {
    use orbiters_core::app_log::Plain as _;
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let (cause, mut said) = (e.plain(), SAID.locked());
    let new = !said.contains(&cause);
    if new {
        said.push(cause);
    }
    new
}

/// How often SteamVR's switches are read against the person's ticks while SteamVR runs.
const CHOICES_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

/// The switches as last read, in which run of SteamVR (its PID; `None`: closed), and when.
static SWITCHES: Mutex<Option<(Option<u32>, core::Seen, std::time::Instant)>> = Mutex::new(None);

/// The person's ticks kept against SteamVR's switches ([`core::observe`]): read at the app's start, before every Play in VR
/// and every [`CHOICES_EVERY`] while SteamVR runs. Only read here; a switch to put back waits for [`settle`] or the overlay
/// like a pressed one. Never while the developer VR sandbox holds SteamVR's files: it turns every switch off for itself.
fn keep_choices(ctl: &Shared, always: bool) {
    if cfg!(test) || sandboxed() || crate::steamvr_start::sandbox_runs() {
        return;
    }
    let snap = ctl.view();
    let run = snap.steamvr.pid.filter(|_| snap.steamvr.running);
    let before = SWITCHES.locked().clone();
    let due = match &before {
        None => true,
        Some((_, _, at)) => always || run.is_some() && at.elapsed() >= CHOICES_EVERY,
    };
    if !due {
        return;
    }
    let Some(apps) = files().map(|f| steamvr_apps(&f)) else { return };
    let names = if run.is_some() { running_names() } else { Vec::new() };
    let opened = just_opened(&apps, &names, before.as_ref().is_some_and(|(r, _, _)| r.is_some() && *r == run));
    keep_choices_from(ctl, &apps, run, before.as_ref(), &opened);
    if run.is_some() {
        note_running(ctl, &apps, &names);
    }
    *SWITCHES.locked() = Some((run, core::seen(&apps), std::time::Instant::now()));
}

fn keep_choices_from(ctl: &Shared, apps: &[core::SteamVrApp], run: Option<u32>, before: Option<&(Option<u32>, core::Seen, std::time::Instant)>, opened: &[String]) {
    let was = ctl.view().settings.vr_start.clone();
    let same_run = before.filter(|(r, _, _)| r.is_some() && *r == run).map(|(_, seen, _)| seen);
    let found = core::observe(&was, apps, same_run, opened);
    if found.chosen == was.chosen && found.put_back.is_empty() {
        return;
    }
    for s in &found.put_back {
        // SteamVR does this by itself after a crash, and it is put right: nothing to report (production 12-23).
        log_info!("VR play's tools: SteamVR's start of {key} was off though it is ticked here; put back", key = s.key); // i18n: not shown (a log's line)
    }
    ctl.update_settings(move |s| found.keep(&was, &mut s.vr_start));
}

/// The applications that came up less than a minute ago ([`core::observe`]'s `itself`). `watched`: the last look was in this
/// run of SteamVR too; at a first look nothing is known to have just opened.
fn just_opened(apps: &[core::SteamVrApp], names: &[String], watched: bool) -> Vec<String> {
    static UP: Mutex<Vec<(String, Option<std::time::Instant>)>> = Mutex::new(Vec::new());
    let mut up = UP.locked();
    let was = std::mem::take(&mut *up);
    let since = |key: &str| was.iter().find(|(k, _)| k == key).map_or(watched.then(std::time::Instant::now), |(_, at)| *at);
    *up = apps.iter().filter(|a| is_up(a, names)).map(|a| (a.key.clone(), since(&a.key))).collect();
    up.iter().filter(|(_, at)| at.is_some_and(|at| at.elapsed().as_secs() < 60)).map(|(k, _)| k.clone()).collect()
}

/// The ticked applications that run now, kept for this run of SteamVR: one closed later is not started again by Play.
fn note_running(ctl: &Shared, apps: &[core::SteamVrApp], names: &[String]) {
    let vr = ctl.view().settings.vr_start.clone();
    let ticked = core::steamvr_due(&vr, apps);
    if ticked.is_empty() {
        return;
    }
    let Some(run) = crate::steamvr_start::current_session() else { return };
    let up: Vec<String> = ticked.into_iter().filter(|(app, _)| is_up(app, names)).map(|(app, _)| app.key).collect();
    remember_ran(ctl, run, &up);
}

fn remember_ran(ctl: &Shared, run: crate::steamvr_start::Session, up: &[String]) {
    let with = |vr: &VrStartSettings| core::ran_with(vr.ran.as_ref(), run, now() as u64, up);
    let vr = &ctl.view().settings.vr_start;
    if vr.ran.as_ref() != Some(&with(vr)) {
        ctl.update_settings(|s| s.vr_start.ran = Some(with(&s.vr_start)));
    }
}

/// The file names of the programs that run (cheap: no process is opened, so it also names those of another user or raised).
fn running_names() -> Vec<String> {
    crate::perf::running::programs().into_iter().map(|p| p.name).collect()
}

/// Whether an application runs: a program of its file name (from any folder: a second copy of the same tool is one too
/// many), or Steam says so for one only Steam can start.
fn is_up(app: &core::SteamVrApp, names: &[String]) -> bool {
    let file = app.binary.as_deref().and_then(Path::file_name);
    file.is_some_and(|f| names.iter().any(|n| Path::new(n).as_os_str().eq_ignore_ascii_case(f))) || app.steam_app.is_some_and(orbiters_core::vrchat_start::steam_app_runs)
}

/// The ticked applications Play in VR may start in this run of SteamVR ([`core::may_start`]). `steamvr_started`:
/// whether SteamVR started an application itself in this run ([`core::started_by_steamvr`]).
fn startable(due: Vec<(core::SteamVrApp, bool)>, vr: &VrStartSettings, run: crate::steamvr_start::Session, steamvr_started: impl Fn(&str) -> bool) -> Vec<(core::SteamVrApp, bool)> {
    due.into_iter()
        .filter(|(app, _)| {
            let may = core::may_start(vr.ran.as_ref(), run, &app.key, steamvr_started(&app.key));
            if !may {
                log_info!("VR play's tools: {name} ran already since SteamVR started: not started again", name = app.name); // i18n: not shown (a log's line)
            }
            may
        })
        .collect()
}

/// SteamVR's startup applications with their switches, as its files say now.
fn steamvr_apps(files: &SteamFiles) -> Vec<core::SteamVrApp> {
    let appconfig = std::fs::read_to_string(files.config.join("appconfig.json")).unwrap_or_default();
    let switches = files.vrappconfig();
    core::steamvr_apps(&appconfig, |p| std::fs::read_to_string(p).ok(), |key| core::autolaunch_in(&switches, key))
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
/// waiting told to it. Only observations and successful changes are sent back. `run`: which run of SteamVR this is.
pub fn on_steamvr(client: &orbiters_openvr::Client, run: u32, vr: &VrStartSettings) -> (Option<HeadsetSeen>, Vec<Switch>) {
    let mut headset = None;
    if client.device_class(0) == orbiters_openvr::DeviceClass::Hmd {
        // Prop_TrackingSystemName, Prop_ManufacturerName, Prop_ModelNumber, Prop_SerialNumber.
        let text = |property: i32| client.string_property(0, property).unwrap_or_default();
        let seen = HeadsetSeen { driver: core::driver_name(&text(1000)), manufacturer: text(1005), model: text(1001), serial: text(1002), last_used: now() };
        if !seen.driver.is_empty() && seen.driver != "orbiters_sandbox" {
            headset = Some(seen);
        }
    }
    (headset, on_steamvr_switches(client, run, &vr.steamvr_pending))
}

/// The models of the headset and of the hands' controllers, and how the headset is reached, for the error reports: what this
/// connection to SteamVR says now, never a serial number. None without a headset, or with a stand-in of one.
pub fn models(client: &orbiters_openvr::Client) -> Option<orbiters_core::diagnostics::vr_models::VrModels> {
    use orbiters_openvr::{prop, ControllerRole, DeviceClass, MAX_DEVICES};
    if client.device_class(0) != DeviceClass::Hmd {
        return None;
    }
    let text = |device: u32, property: i32| client.string_property(device, property).unwrap_or_default();
    let (said, actual) = (text(0, prop::TRACKING_SYSTEM_NAME), text(0, prop::ACTUAL_TRACKING_SYSTEM_NAME));
    let chain = chain(&said, &actual)?;
    let mut hands: Vec<u32> = [ControllerRole::LeftHand, ControllerRole::RightHand].into_iter().filter_map(|role| client.controller_index(role)).collect();
    // Just come, a controller has no hand yet.
    if hands.len() < 2 {
        hands = (1..MAX_DEVICES as u32).filter(|i| client.device_class(*i) == DeviceClass::Controller).take(2).collect();
    }
    let controllers: Vec<String> = hands.into_iter().map(|i| text(i, prop::MODEL_NUMBER)).collect();
    Some(orbiters_core::diagnostics::vr_models::VrModels::of(&text(0, prop::MANUFACTURER_NAME), &text(0, prop::MODEL_NUMBER), &controllers, chain))
}

/// How the headset is reached, by the names of its driver: the one it gives as its own, and the one that really serves it.
/// `Some(None)`: not known. None: a stand-in, not a headset.
fn chain(said: &str, actual: &str) -> Option<Option<&'static str>> {
    use orbiters_core::diagnostics::vr_models::driver_code;
    let code = match driver_code(actual) {
        0 => driver_code(said),
        code => code,
    };
    Some(match code {
        1 => Some("SteamVR tracking"), // i18n: not shown (a report)
        // Virtual Desktop's Quest gives Meta's driver as its own.
        2 if actual.is_empty() => None,
        2 => Some("Meta Link"), // i18n: not shown (a report)
        3 => Some("Virtual Desktop"), // i18n: not shown (a report)
        4 => Some("Steam Link"), // i18n: not shown (a report)
        5 => Some("ALVR"),
        6 => Some("Windows Mixed Reality"), // i18n: not shown (a report)
        7 => Some("Pico Connect"), // i18n: not shown (a report)
        8 => return None,
        _ => None,
    })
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

/// `VRApplicationError_UnknownApplication`: SteamVR has no such application, or none yet. It takes our connection before it has read which ones
/// there are: two seconds after its start it knew none.
const UNKNOWN_APPLICATION: i32 = 104;
/// A switch SteamVR did not take is told to it again after so long, then once more, and a last time.
const TOLD_AGAIN: [std::time::Duration; 3] = [std::time::Duration::from_secs(5), std::time::Duration::from_secs(15), std::time::Duration::from_secs(30)];

/// The switches told to a run of SteamVR that still wait, and when each is told again.
#[derive(Default)]
struct Telling {
    run: u32,
    asked: Vec<Asked>,
}

struct Asked {
    switch: Switch,
    tries: usize,
    /// None: not again in this run. It waits for SteamVR's end, when its file is written ([`settle`]).
    next: Option<std::time::Instant>,
}

static TELLING: Mutex<Telling> = Mutex::new(Telling { run: 0, asked: Vec::new() });

impl Telling {
    /// Whether one of the switches that wait is to be told now.
    fn due(&mut self, run: u32, pending: &[Switch], now: std::time::Instant) -> bool {
        if std::mem::replace(&mut self.run, run) != run {
            self.asked.clear();
        }
        self.asked.retain(|a| pending.contains(&a.switch));
        pending.iter().any(|s| self.asked.iter().find(|a| a.switch == *s).is_none_or(|a| a.next.is_some_and(|at| now >= at)))
    }

    /// Tells those that are due (`set`), and says which are settled. What failed is reported with the last try only.
    fn tell(&mut self, run: u32, pending: &[Switch], now: std::time::Instant, set: impl Fn(&Switch) -> Result<(), i32>) -> Vec<Switch> {
        let mut settled = Vec::new();
        if !self.due(run, pending, now) {
            return settled;
        }
        for switch in pending {
            let at = self.asked.iter().position(|a| a.switch == *switch).unwrap_or_else(|| {
                self.asked.push(Asked { switch: switch.clone(), tries: 0, next: Some(now) });
                self.asked.len() - 1
            });
            let asked = &mut self.asked[at];
            if asked.next.is_none_or(|at| now < at) {
                continue;
            }
            let again = TOLD_AGAIN.get(asked.tries).copied();
            asked.tries += 1;
            // (One that was taken too, while it waits still: the word of that may have been lost.)
            asked.next = again.map(|wait| now + wait);
            match (set(switch), again) {
                (Ok(()), _) => settled.push(switch.clone()),
                // Uninstalled: nothing is left to turn off. (Not at once: one SteamVR has not read yet would start with it all the same.)
                (Err(UNKNOWN_APPLICATION), None) if !switch.on => settled.push(switch.clone()),
                (Err(code), Some(_)) => log_info!("VR play's tools: SteamVR did not change the start of {key} yet (error {code}); it is asked again", key = switch.key, code = code), // i18n: not shown (a log's line)
                (Err(code), None) => log_warn!("VR play's tools: SteamVR did not change the start of {key} (error {code}), asked {tries} times", key = switch.key, code = code, tries = asked.tries), // i18n: not shown (a log's line)
            }
        }
        settled
    }
}

/// Whether a switch that waits is to be told to this run of SteamVR now: a new one, or one it did not take a while ago.
pub fn switches_due(run: u32, pending: &[Switch]) -> bool {
    TELLING.locked().due(run, pending, std::time::Instant::now())
}

/// Tells SteamVR the switches that are due; those it accepted. What it did not take stays pending.
pub fn on_steamvr_switches(client: &orbiters_openvr::Client, run: u32, pending: &[Switch]) -> Vec<Switch> {
    TELLING.locked().tell(run, pending, std::time::Instant::now(), |s| client.set_application_auto_launch(&s.key, s.on))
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

/// Keep the OS handle of the child we created, with the program it is. Never reopen a PID, even if the image path matches.
struct Session<C = Started> {
    generation: u64,
    children: Vec<(PathBuf, C)>,
}

impl<C> Session<C> {
    const fn new() -> Self {
        Session { generation: 0, children: Vec::new() }
    }

    /// `child` is of the game that is up; given back when that game ended while the OS was creating it.
    fn remember(&mut self, generation: u64, path: PathBuf, child: C) -> Option<C> {
        if self.generation == generation {
            self.children.push((path, child));
            None
        } else {
            Some(child)
        }
    }

    /// The game ended: what was started with it and closes with it, as the tools are set now (a switch pressed in the game counts).
    fn finish(&mut self, tools: &[core::OwnTool]) -> Vec<C> {
        self.generation = self.generation.wrapping_add(1);
        std::mem::take(&mut self.children).into_iter().filter(|(path, _)| closes_with_vrchat(tools, path)).map(|(_, child)| child).collect()
    }
}

/// Whether the program at `path` is one of `tools` that closes with VRChat.
fn closes_with_vrchat(tools: &[core::OwnTool], path: &Path) -> bool {
    tools.iter().any(|t| t.close_with_vrchat && core::tool_id(&t.path) == core::tool_id(path))
}

static STARTED: Mutex<Session> = Mutex::new(Session::new());

/// Which of `tools` run here, and VRCVideoCacher from any folder, by their path (on a Mac, every app that runs). VRChat starts at that
/// moment: of the programs that run, only those with a name of these are asked where they are.
fn running_programs(tools: &[&Path]) -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let _ = tools;
        let mut system = sysinfo::System::new();
        system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet)); // not on Windows
        system.processes().values().filter_map(|p| p.exe()).filter_map(mac::app_of).collect()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let names: Vec<String> = tools.iter().filter_map(|t| t.file_name()).map(|n| n.to_string_lossy().into_owned()).chain([crate::controller::video_cacher::EXE.to_string()]).collect();
        crate::perf::running::programs_at(&names.iter().map(String::as_str).collect::<Vec<_>>()).into_iter().map(|(_, at)| at).collect()
    }
}

/// Whether a program is on this computer (an app is a folder on a Mac).
pub fn is_there(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    if mac::is_app(path) {
        return true;
    }
    path.is_file()
}

/// What starts with a play in that mode: N4N0's own tools, and for Desktop play the SteamVR applications it also starts
/// there (their own program; with VR, SteamVR starts those itself).
fn due_now(vr: &VrStartSettings, desktop: bool) -> Vec<(String, PathBuf, Vec<String>)> {
    let apps = if desktop && vr.desktop_too.is_empty() { Vec::new() } else { files().map(|f| steamvr_apps(&f)).unwrap_or_default() };
    due_with_apps(vr, desktop, &apps)
}

fn due_with_apps(vr: &VrStartSettings, desktop: bool, apps: &[core::SteamVrApp]) -> Vec<(String, PathBuf, Vec<String>)> {
    // At hand-off SteamVR may not have spawned its own startup apps yet. Leave those
    // executables to it even when a shortcut to one was added with the picker.
    let mut out = Vec::new();
    for tool in core::due(&vr.tools, desktop) {
        if !desktop && apps.iter().any(|a| core::chosen_on(vr, &a.key).unwrap_or(a.autolaunch) && a.binary.as_deref().is_some_and(|p| core::tool_id(p) == core::tool_id(&tool.path))) {
            continue;
        }
        out.push((tool.name.clone(), tool.path.clone(), tool.args.clone()));
    }
    if desktop {
        for key in &vr.desktop_too {
            // Not listed by SteamVR any more: started all the same from N4N0's record, or said to be gone.
            let app = apps.iter().find(|a| a.key.eq_ignore_ascii_case(key)).cloned().or_else(|| vr.chosen.iter().find(|c| c.key.eq_ignore_ascii_case(key)).map(core::Chosen::as_app));
            if let Some((name, binary, arguments)) = app.and_then(|a| Some((a.name, a.binary?, a.arguments))) {
                out.push((name, binary, core::split_args(&arguments)));
            }
        }
    }
    one_cacher(out, !desktop && apps.iter().any(|a| core::chosen_on(vr, &a.key).unwrap_or(a.autolaunch) && a.binary.as_deref().is_some_and(is_cacher)))
}

/// A person can have two copies of VRCVideoCacher, N4N0's and Steam's: one is started, Steam's (it is kept up to date),
/// and none when SteamVR starts one (`steamvrs`).
fn one_cacher(mut due: Vec<(String, PathBuf, Vec<String>)>, steamvrs: bool) -> Vec<(String, PathBuf, Vec<String>)> {
    let copies: Vec<PathBuf> = due.iter().map(|d| d.1.clone()).filter(|p| is_cacher(p)).collect();
    let steams = |p: &PathBuf| p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("steamapps"));
    let keep = copies.iter().filter(|p| p.is_file()).find(|p| steams(p)).or_else(|| copies.iter().find(|p| p.is_file())).or(copies.first()).filter(|_| !steamvrs).cloned();
    due.retain(|d| !is_cacher(&d.1) || Some(&d.1) == keep.as_ref());
    due
}

/// Why a ticked program did not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// Its program is not on this computer any more.
    Gone,
    /// SteamVR does not list it any more, and it has no program of its own to start.
    NotListed,
    /// SteamVR did not come up.
    NoSteamVr,
    /// Windows starts it only as administrator, which needs the person's yes: neither SteamVR nor this app can.
    AsAdmin,
    /// Windows would not start it, however often it was asked: its file is held, or not to be run.
    Refused,
    /// It was asked to start and is not running.
    NotRunning,
}

impl Why {
    /// For the log: a report hides anything it does not know to be ours.
    fn word(self) -> &'static str {
        match self {
            Why::Gone => "its program is gone", // i18n: not shown (the log)
            Why::NotListed => "SteamVR does not list it", // i18n: not shown (the log)
            Why::NoSteamVr => "SteamVR did not answer", // i18n: not shown (the log)
            Why::AsAdmin => "Windows starts it only as administrator", // i18n: not shown (the log)
            Why::Refused => "Windows refused to start it", // i18n: not shown (the log)
            Why::NotRunning => "it did not open", // i18n: not shown (the log)
        }
    }

    /// Nothing failed here: the person is told what it is, and no report is made of it.
    fn is_no_failure(self) -> bool {
        matches!(self, Why::Gone | Why::AsAdmin)
    }

    fn says(self, name: &str) -> String {
        use orbiters_i18n::tr;
        match self {
            Why::Gone => tr!("{name} (its program was not found)", name = name),
            Why::NotListed => tr!("{name} (SteamVR does not list it any more)", name = name),
            Why::NoSteamVr => tr!("{name} (SteamVR did not answer)", name = name),
            Why::AsAdmin => tr!("{name} (it needs administrator rights: start it yourself)", name = name),
            Why::Refused => tr!("{name} (Windows would not let it start)", name = name),
            Why::NotRunning => tr!("{name} (it did not open)", name = name),
        }
    }
}

/// How a program refused to start, for the person.
fn why_not(path: &Path, e: &std::io::Error) -> Why {
    /// `ERROR_ELEVATION_REQUIRED`.
    const ELEVATION_REQUIRED: i32 = 740;
    if !is_there(path) {
        Why::Gone
    } else if cfg!(windows) && e.raw_os_error() == Some(ELEVATION_REQUIRED) {
        Why::AsAdmin
    } else if cfg!(windows) && orbiters_update::starts::in_use(e) {
        Why::Refused
    } else {
        Why::NotRunning
    }
}

/// What tells a file that is held from one that is not to be run, for the log: whether `path`, which Windows would not start as a program,
/// can be read. (60657: both SteamVR and this app were refused, and nothing said by what.)
fn how_held(path: &Path) -> orbiters_core::app_log::Word {
    let of_windows = path.components().any(|part| part.as_os_str().eq_ignore_ascii_case("WindowsApps"));
    orbiters_core::app_log::Word(match std::fs::File::open(path) {
        _ if of_windows => "it is one of Windows' own apps", // i18n: not shown (the log)
        Ok(_) => "its file can be read, not run", // i18n: not shown (the log)
        Err(e) if e.raw_os_error() == Some(32) => "its file is held by another program", // i18n: not shown (the log)
        Err(_) => "its file cannot be read either", // i18n: not shown (the log)
    })
}

/// What SteamVR and Windows said of a program that did not start, for the log ("it did not open" alone said neither).
#[derive(Default)]
struct Said {
    /// SteamVR's `EVRApplicationError`; none: it does not list it, and was not asked.
    steamvr: Option<i32>,
    own: Option<std::io::Error>,
    /// Of one Windows refused: [`how_held`].
    held: Option<orbiters_core::app_log::Word>,
}

impl std::fmt::Display for Said {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use orbiters_core::app_log::Plain as _;
        match self.steamvr {
            Some(code) => write!(f, "SteamVR: error {code}")?, // i18n: not shown (the log)
            None => f.write_str("SteamVR does not list it")?, // i18n: not shown (the log)
        }
        match &self.own {
            Some(e) => write!(f, "; its own program: {}", e.plain())?, // i18n: not shown (the log)
            None => {}
        }
        match self.held {
            Some(held) => write!(f, ", {held}"),
            None => Ok(()),
        }
    }
}

impl orbiters_core::app_log::Plain for Said {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// Right after VRChat's start was handed off (`desktop`: Play in Desktop): the programs due started, on a thread of their
/// own, each once (one that runs already is left), never holding the game's start. Not in a test.
pub fn after_start(ctl: &Shared, desktop: bool) {
    if cfg!(test) {
        return;
    }
    let vr = ctl.view().settings.vr_start.clone();
    let steamvr_ticks = !desktop && vr.chosen.iter().any(|c| core::chosen_on(&vr, &c.key) == Some(true));
    if core::due(&vr.tools, desktop).is_empty() && (!desktop || vr.desktop_too.is_empty()) && !steamvr_ticks {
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
            let paths: Vec<&Path> = due.iter().map(|d| d.1.as_path()).collect();
            let running = running_programs(&paths);
            let mut chosen = core::to_start(&paths, &running);
            // From another folder too: two of them never run.
            if running.iter().any(|p| is_cacher(p)) {
                chosen.retain(|i| !is_cacher(paths[*i]));
            }
            let mut failed = Vec::new();
            for (i, (name, path, args)) in due.into_iter().enumerate() {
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
                        let late = STARTED.locked().remember(generation, path.clone(), child);
                        if let Some(mut late) = late.filter(|_| closes_with_vrchat(&ctl.view().settings.vr_start.tools, &path)) {
                            close_child(&mut late);
                        }
                    }
                    Err(e) => {
                        let why = why_not(&path, &e);
                        if why.is_no_failure() {
                            log_info!("VR play's tools: {name} did not start: {why} ({e})", name = name, why = orbiters_core::app_log::Word(why.word()), e = e); // i18n: not shown (a log's line)
                        } else {
                            let held = if why == Why::Refused { how_held(&path) } else { orbiters_core::app_log::Word(why.word()) };
                            log_warn!("VR play's tools: {name} did not start: {e}, {held}", name = name, e = e, held = held); // i18n: not shown (a log's line)
                        }
                        failed.push(why.says(&name));
                    }
                }
            }
            if steamvr_ticks {
                failed.extend(start_what_steamvr_did_not(&ctl, generation));
            }
            if !failed.is_empty() {
                ctl.notify(crate::controller::NoticeKind::Error, orbiters_i18n::tr!("Did not start with VRChat: {names}", names = failed.join(", ")));
            }
        })
        .or_log("a thread could not be started");
}

/// SteamVR starts its applications within about five seconds of its own start: what it has not started by then was ticked
/// too late for this run of it, or its switch was lost.
const STEAMVR_STARTS_ITS_OWN: u64 = 20;
/// How long SteamVR may take to come up after Play in VR.
const STEAMVR_COMES_UP: std::time::Duration = std::time::Duration::from_secs(180);
/// How long a tool asked to start may take to be there.
const TOOL_OPENS: std::time::Duration = std::time::Duration::from_secs(30);

/// Play in VR on a SteamVR that runs already (or that lost a switch): the ticked applications it did not start, started
/// through it. Says which did not, and why.
fn start_what_steamvr_did_not(ctl: &Shared, generation: u64) -> Vec<String> {
    let Some(files) = files() else { return Vec::new() };
    let live = || STARTED.locked().generation == generation;
    let deadline = std::time::Instant::now() + STEAMVR_COMES_UP;
    let client = loop {
        if !live() || crate::steamvr_start::sandbox_runs() {
            return Vec::new();
        }
        let up = crate::steamvr_start::current_session().filter(|(_, since)| now().saturating_sub(*since as i64) >= STEAMVR_STARTS_ITS_OWN as i64);
        if let Some(run) = up {
            if let Ok(client) = orbiters_openvr::Client::connect(orbiters_openvr::AppType::Background) {
                break Some((client, run));
            }
        }
        if std::time::Instant::now() >= deadline {
            break None;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    };
    // The choices as they are now: SteamVR may have taken minutes to come up.
    let vr = ctl.view().settings.vr_start.clone();
    let due = core::steamvr_due(&vr, &steamvr_apps(&files));
    let Some((client, run)) = client else { return due.iter().map(|(app, _)| Why::NoSteamVr.says(&app.name)).collect() };
    let switches = files.vrappconfig();
    let due = startable(due, &vr, run, |key| core::started_by_steamvr(&switches, key, run.1));
    start_missing(
        &due,
        |app| {
            let up = client.application_runs(&app.key) || is_up(app, &running_names());
            if up {
                remember_ran(ctl, run, std::slice::from_ref(&app.key));
            }
            up
        },
        |app| client.launch_overlay_application(&app.key),
        |path, args| start(path, args).map(|_| ()),
        |waited| {
            std::thread::sleep(std::time::Duration::from_secs(1));
            live() && waited < TOOL_OPENS.as_secs()
        },
    )
}

/// The applications of `due` that do not run (`runs`), each asked of SteamVR (`ask`), its own program started (`own`) when
/// SteamVR refuses or does not list it, then looked for until `wait` (given the seconds waited) says to stop. What is still
/// not there, with why.
fn start_missing(
    due: &[(core::SteamVrApp, bool)],
    runs: impl Fn(&core::SteamVrApp) -> bool,
    ask: impl Fn(&core::SteamVrApp) -> Result<(), i32>,
    own: impl Fn(&Path, &[String]) -> std::io::Result<()>,
    mut wait: impl FnMut(u64) -> bool,
) -> Vec<String> {
    let mut failed = Vec::new();
    let mut asked: Vec<&core::SteamVrApp> = Vec::new();
    for (app, listed) in due {
        if runs(app) {
            continue;
        }
        let gone = app.binary.as_deref().is_some_and(|b| !b.is_file());
        let mut said = Said::default();
        let started = if gone {
            Err(Why::Gone)
        } else {
            let refused = if *listed { ask(app).err() } else { Some(0) };
            said.steamvr = refused.filter(|_| *listed);
            match (refused, &app.binary) {
                (None, _) => Ok(()),
                (Some(code), Some(binary)) => {
                    log_info!("VR play's tools: SteamVR did not start {name} (listed: {listed}, error {code}); its own program is", name = app.name, listed = listed, code = code); // i18n: not shown (a log's line)
                    own(binary, &core::split_args(&app.arguments)).map_err(|e| {
                        let why = why_not(binary, &e);
                        said.held = (why == Why::Refused).then(|| how_held(binary));
                        said.own = Some(e);
                        why
                    })
                }
                (Some(_), None) => Err(if *listed { Why::NotRunning } else { Why::NotListed }),
            }
        };
        match started {
            Ok(()) => {
                log_info!("VR play's tools: {name} asked to start: SteamVR had not started it", name = app.name); // i18n: not shown (a log's line)
                asked.push(app);
            }
            // Removed from the computer since it was ticked (59163), or Windows wants the person's yes for it: they are told, and nothing failed here.
            Err(why) if why.is_no_failure() => {
                log_info!("VR play's tools: {name} did not start: {why}", name = app.name, why = orbiters_core::app_log::Word(why.word())); // i18n: not shown (a log's line)
                failed.push(why.says(&app.name));
            }
            Err(why) => {
                log_warn!("VR play's tools: {name} did not start: {why} ({said})", name = app.name, why = orbiters_core::app_log::Word(why.word()), said = said); // i18n: not shown (a log's line)
                failed.push(why.says(&app.name));
            }
        }
    }
    let mut waited = 0;
    while !asked.is_empty() {
        asked.retain(|app| !runs(app));
        waited += 1;
        if asked.is_empty() || !wait(waited) {
            break;
        }
    }
    failed.extend(asked.iter().map(|app| Why::NotRunning.says(&app.name)));
    failed
}

/// Starts a program as the person would: in its own folder, no window of ours, not tied to this app.
#[cfg(target_os = "macos")]
fn start(path: &Path, args: &[String]) -> std::io::Result<Started> {
    mac::start(path, args)
}

#[cfg(not(target_os = "macos"))]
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
        // Somebody may have the file for a moment (60657).
        orbiters_update::starts::when_free(orbiters_update::starts::FREE_WITHIN, || !crate::children::quitting(), || {
            command.creation_flags(0x0000_0200 | 0x0100_0000).spawn().or_else(|_| command.creation_flags(0x0000_0200).spawn())
        })
        .0
    }
    #[cfg(not(windows))]
    command.spawn()
}

#[cfg(target_os = "macos")]
fn close_child(started: &mut Started) {
    mac::close(started);
}

#[cfg(not(target_os = "macos"))]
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

/// VRChat ended: of what was started with it, what closes with it (`tools`, as they are set now) is closed.
pub fn vrchat_ended(tools: &[core::OwnTool]) {
    let children = STARTED.locked().finish(tools);
    for mut child in children {
        close_child(&mut child);
    }
}

/// A program chosen with "+": an app.
#[cfg(target_os = "macos")]
pub fn tool_from(path: &Path) -> Option<core::OwnTool> {
    mac::tool_from(path)
}

/// A program chosen with "+": a shortcut is read for the program it opens and its arguments.
#[cfg(not(target_os = "macos"))]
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

#[cfg(not(any(windows, target_os = "macos")))]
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

/// The settings as the next start of the program reads them from the file (for tests: a window page never reads that file).
#[cfg(test)]
pub(crate) fn written_and_read_again(settings: &orbiters_core::settings::Settings) -> orbiters_core::settings::Settings {
    let folder = std::env::temp_dir().join(format!("vr-start-update-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("settings.json");
    settings.save_to(&file).unwrap();
    let read = orbiters_core::settings::Settings::load_from(&file);
    std::fs::remove_dir_all(&folder).unwrap();
    read
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::vr_start::Applied;

    #[test]
    fn the_way_to_a_headset_is_said_only_when_it_is_known() {
        for (said, actual, way) in [
            ("lighthouse", "lighthouse", Some("SteamVR tracking")),
            ("oculus", "oculus", Some("Meta Link")),
            ("oculus", "oculus_virtualdesktop", Some("Virtual Desktop")),
            // Meta Link or Virtual Desktop: it does not say.
            ("oculus", "", None),
            ("vrlink", "vrlink", Some("Steam Link")),
            ("alvr_server", "", Some("ALVR")),
            ("holographic", "holographic", Some("Windows Mixed Reality")),
            ("somebody's own", "", None),
        ] {
            assert_eq!(chain(said, actual), Some(way), "{said} {actual}");
            assert!(way.is_none_or(|way| orbiters_core::diagnostics::vr_models::CHAINS.contains(&way)));
        }
        assert_eq!(chain("orbiters_sandbox", "orbiters_sandbox"), None, "a stand-in");
        assert_eq!(chain("null", ""), None, "SteamVR's own stand-in");
    }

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

    /// "Close it when VRChat ends" is asked when it ends: switched on (or off) while the game ran, it counts at once. The Mac's test
    /// session of 2026-12-23: switched on in the game, Calculator stayed open.
    #[test]
    fn closing_with_vrchat_counts_as_it_is_set_when_vrchat_ends() {
        let at = |name: &str| core::OwnTool::at(Path::new(name), vec![]);
        let mut tools = vec![at("/Tools/Late.app"), at("/Tools/Changed.app"), at("/Tools/Kept.app"), at("/Tools/Not Ours.app")];
        tools[1].close_with_vrchat = true;
        tools[3].close_with_vrchat = true;
        let mut session = Session::<&str>::new();
        let generation = session.generation;
        for (path, child) in [("/Tools/Late.app", "late"), ("/Tools/Changed.app", "changed"), ("/Tools/Kept.app", "kept"), ("/Tools/Removed.app", "removed")] {
            assert_eq!(session.remember(generation, path.into(), child), None);
        }
        // Pressed while VRChat runs.
        tools[0].close_with_vrchat = true;
        tools[1].close_with_vrchat = false;
        assert_eq!(session.finish(&tools), ["late"], "what this start opened, as it is set now; one the person opened is left");
        assert_eq!(session.remember(generation, "/Tools/Late.app".into(), "too late"), Some("too late"), "its game ended meanwhile");
        assert!(session.finish(&tools).is_empty());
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
        let tool = core::OwnTool { close_with_vrchat: true, ..core::OwnTool::at(Path::new("C:/Tools/waiting.exe"), vec![]) };
        let mut session = Session::new();
        let generation = session.generation;
        assert!(session.remember(generation, tool.path.clone(), waiting()).is_none());
        let mut children = session.finish(std::slice::from_ref(&tool));
        assert_eq!(children.len(), 1);
        let mut owned = children.pop().unwrap();
        assert!(owned.try_wait().unwrap().is_none());
        close_child(&mut owned);
        assert!(!owned.wait().unwrap().success());
        assert!(other.try_wait().unwrap().is_none(), "a separate copy still belongs to the user");
        let mut late = session.remember(generation, tool.path.clone(), waiting()).expect("a late child cannot belong to another session");
        assert!(session.children.is_empty());
        close_child(&mut late);
        let _ = late.wait();
        drop(other.stdin.take());
        let _ = other.wait();
    }

    fn steamvr_app(key: &str, binary: Option<&Path>, on: bool) -> core::SteamVrApp {
        core::SteamVrApp { key: key.into(), name: key.into(), binary: binary.map(Path::to_path_buf), arguments: "--quiet \"two words\"".into(), steam_app: None, autolaunch: on }
    }

    /// The night of 2026-12-20: SteamVR ran already when the tools were ticked, and starts its own only as it starts.
    #[test]
    fn a_tool_ticked_while_steamvr_runs_is_started_at_play_and_one_that_runs_is_left() {
        use std::cell::RefCell;
        let here = std::env::current_exe().unwrap();
        let apps = ["late", "running", "refused", "steam-only"].map(|k| steamvr_app(k, (k != "steam-only").then_some(here.as_path()), true));
        let mut vr = VrStartSettings::default();
        for app in &apps {
            vr.chosen = core::choose(&vr.chosen, app, true);
        }
        vr.chosen = core::choose(&vr.chosen, &steamvr_app("off", Some(&here), false), false);
        vr.chosen = core::choose(&vr.chosen, &steamvr_app("gone", Some(Path::new("Z:/nowhere/gone.exe")), false), true);
        let due = core::steamvr_due(&vr, &apps);
        let (asked, own, open) = (RefCell::new(vec![]), RefCell::new(vec![]), RefCell::new(vec!["running".to_string()]));
        let failed = start_missing(
            &due,
            |a| open.borrow().contains(&a.key),
            |a| {
                asked.borrow_mut().push(a.key.clone());
                if a.key == "refused" {
                    return Err(103);
                }
                if a.key == "late" {
                    open.borrow_mut().push(a.key.clone());
                }
                Ok(())
            },
            |path, args| {
                own.borrow_mut().push((path.to_path_buf(), args.to_vec()));
                open.borrow_mut().push("refused".into());
                Ok(())
            },
            |waited| waited < 3,
        );
        assert_eq!(*asked.borrow(), ["late", "refused", "steam-only"]);
        assert_eq!(*own.borrow(), [(here, vec!["--quiet".to_string(), "two words".to_string()])]);
        assert_eq!(failed, [Why::Gone.says("gone"), Why::NotRunning.says("steam-only")]);
    }

    /// SteamVR could not start a listed program (109), nor could this app, and nothing said why. What Windows said is in the report;
    /// one it starts only as administrator is the person's to start, and they are told so.
    #[test]
    fn a_tool_neither_steamvr_nor_windows_starts_says_why() {
        let here = std::env::current_exe().unwrap();
        let due = [(steamvr_app("one", Some(&here), true), true)];
        let with = |code: i32| start_missing(&due, |_| false, |_| Err(109), |_, _| Err(std::io::Error::from_raw_os_error(code)), |_| false);
        assert_eq!(with(31), [Why::NotRunning.says("one")]);
        // 60657: SteamVR and this app were both denied.
        assert_eq!(with(5), [if cfg!(windows) { Why::Refused } else { Why::NotRunning }.says("one")]);
        assert_eq!(how_held(&here).0, "its file can be read, not run");
        let admin = why_not(&here, &std::io::Error::from_raw_os_error(740));
        assert_eq!(admin, if cfg!(windows) { Why::AsAdmin } else { Why::NotRunning });
        assert_eq!(with(740), [admin.says("one")]);
        assert_eq!(why_not(Path::new("Z:/nowhere/gone.exe"), &std::io::Error::from_raw_os_error(740)), Why::Gone);
        assert!(Why::AsAdmin.is_no_failure() && Why::Gone.is_no_failure() && !Why::NotRunning.is_no_failure() && !Why::NotListed.is_no_failure());
        // (Access denied: each system has its own number for it.)
        let denied = if cfg!(windows) { 5 } else { 13 };
        let said = Said { steamvr: Some(109), own: Some(std::io::Error::from_raw_os_error(denied)), held: Some(how_held(&here)) };
        assert_eq!(said.to_string(), format!("SteamVR: error 109; its own program: PermissionDenied (os {denied}), its file can be read, not run"));
        assert_eq!(Said::default().to_string(), "SteamVR does not list it");
    }

    /// 60657: another program had the tool's file for a moment, as an antivirus that looks at it, and it was given up at once.
    #[cfg(windows)]
    #[test]
    fn a_tool_whose_program_is_held_for_a_moment_is_started() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = std::env::temp_dir().join(format!("orbiters-held-tool-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("tool.exe");
        std::fs::copy(Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32").join("where.exe"), &program).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&program).unwrap();
        assert_eq!(how_held(&program).0, "its file is held by another program");
        let later = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(700));
            drop(held);
        });
        let started = start(&program, &["cmd".into()]).map(|mut tool| tool.wait());
        later.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(started.unwrap().unwrap().success());
    }

    /// Two seconds after its start SteamVR knew none of its applications yet, and a switch was given up for as long as it ran. It is
    /// told again a few times, each in its own time; only then it counts as failed, and one that is to be off as uninstalled.
    #[test]
    fn a_switch_steamvr_does_not_know_yet_is_told_again_a_few_times() {
        use std::cell::{Cell, RefCell};
        let pending = core::with_switch(&core::with_switch(&core::with_switch(&[], "on", true), "off", false), "known", true);
        let (began, known, asked) = (std::time::Instant::now(), Cell::new(false), RefCell::new(Vec::<String>::new()));
        let set = |s: &Switch| {
            asked.borrow_mut().push(s.key.clone());
            if known.get() || s.key == "known" { Ok(()) } else { Err(UNKNOWN_APPLICATION) }
        };
        let at = |s: u64| began + std::time::Duration::from_secs(s);
        let keys = |told: Vec<Switch>| told.into_iter().map(|s| s.key).collect::<Vec<_>>();
        let mut t = Telling::default();
        assert!(t.due(1, &pending, at(0)) && !t.due(1, &[], at(0)));
        assert_eq!(keys(t.tell(1, &pending, at(0), set)), ["known"], "one that is off is not taken for uninstalled yet");
        let left: Vec<Switch> = pending.iter().filter(|s| s.key != "known").cloned().collect();
        // Not at every turn of the loop, also while the one taken is still on its way to the settings.
        assert!(!t.due(1, &pending, at(4)) && !t.due(1, &left, at(4)) && t.tell(1, &left, at(4), set).is_empty());
        asked.borrow_mut().clear();
        // It knows them by now.
        known.set(true);
        assert!(t.due(1, &left, at(5)));
        assert_eq!(keys(t.tell(1, &left, at(5), set)), ["on", "off"]);
        assert_eq!(*asked.borrow(), ["on", "off"]);
        // It never does: four times in all, then no more in this run, and once again in the next.
        known.set(false);
        asked.borrow_mut().clear();
        let mut t = Telling::default();
        let told: Vec<Vec<String>> = (0..600).map(|s| keys(t.tell(1, &left, at(s), set))).filter(|k| !k.is_empty()).collect();
        assert_eq!(told, [["off"]], "nothing is left to turn off of one that is not there");
        assert_eq!(asked.borrow().iter().filter(|k| *k == "on").count(), 1 + TOLD_AGAIN.len());
        assert!(!t.due(1, &left, at(9999)) && t.due(2, &left, at(9999)));
        // Chosen anew it is asked at once.
        let other = core::with_switch(&left, "on", false);
        assert!(!t.tell(2, &left, at(10_000), set).iter().any(|s| s.key == "on") && t.due(2, &other, at(10_001)));
    }

    /// Play in VR leaves what the person closed since SteamVR started, and what they do not have ticked.
    #[test]
    fn play_leaves_a_tool_closed_by_hand_in_this_run_of_steamvr() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let apps = ["closed", "never-came-up", "ticked-late", "unticked"].map(|k| steamvr_app(k, None, k != "unticked"));
        keep_choices_from(&ctl, &apps, Some(7), None, &[]);
        let run = (7, now() as u64 - 20);
        remember_ran(&ctl, run, &[]);
        remember_ran(&ctl, run, &["closed".to_string()]);
        let names = |run| {
            let vr = ctl.view().settings.vr_start.clone();
            let due = startable(core::steamvr_due(&vr, &apps), &vr, run, |key| key != "ticked-late");
            due.into_iter().map(|(a, _)| a.key).collect::<Vec<_>>()
        };
        assert_eq!(names(run), ["never-came-up", "ticked-late"]);
        assert_eq!(names((9, run.1)), ["ticked-late"], "another run N4N0 did not watch: SteamVR started the others");
    }

    #[test]
    fn a_tool_counts_as_just_opened_only_when_it_was_seen_to_come_up() {
        let apps = [steamvr_app("a", Some(Path::new("C:/One/ATool.exe")), true), steamvr_app("b", Some(Path::new("C:/One/BTool.exe")), true)];
        assert!(just_opened(&apps, &["ATool.exe".into()], false).is_empty(), "there at the first look");
        assert_eq!(just_opened(&apps, &["ATool.exe".into(), "BTool.exe".into()], true), ["b"]);
        assert!(just_opened(&apps, &[], true).is_empty());
    }

    #[test]
    fn of_two_copies_of_vrcvideocacher_one_starts_and_it_is_steams() {
        let root = std::env::temp_dir().join(format!("two-cachers-{}", uuid::Uuid::new_v4()));
        let (ours, steams) = (root.join("ours/VRCVideoCacher.exe"), root.join("steamapps/common/VRCVideoCacher/VRCVideoCacher.exe"));
        for p in [&ours, &steams] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        let other = Path::new("C:/Other.exe");
        let vr = VrStartSettings { tools: [ours.as_path(), other, &steams].map(|p| core::OwnTool::at(p, vec![])).to_vec(), ..Default::default() };
        let paths = |due: Vec<(String, PathBuf, Vec<String>)>| due.into_iter().map(|d| d.1).collect::<Vec<_>>();
        assert_eq!(paths(due_with_apps(&vr, true, &[])), [other, &steams]);
        assert_eq!(paths(due_with_apps(&vr, false, &[steamvr_app("cacher", Some(&ours), true)])), [other], "SteamVR starts one");
        std::fs::remove_file(&steams).unwrap();
        assert_eq!(paths(due_with_apps(&vr, true, &[])), [ours.as_path(), other], "ours goes on when Steam's is gone");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_copy_from_another_folder_counts_as_running() {
        let app = steamvr_app("a", Some(Path::new("C:/One/Tool.exe")), true);
        assert!(is_up(&app, &["tool.EXE".to_string()]) && !is_up(&app, &["Tool2.exe".to_string()]));
    }

    /// Another account in N4N0, and an app started again on SteamVR files that lost their switches.
    #[test]
    fn ticks_survive_an_account_change_and_a_start_of_the_app_on_lost_switches() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let on = [steamvr_app("a", None, true), steamvr_app("b", None, false)];
        keep_choices_from(&ctl, &on, Some(1), None, &[]);
        ctl.update_settings(|s| s.vr_start.tools.push(core::OwnTool::at(Path::new("C:/Own.exe"), vec![])));
        let before = ctl.view().settings.vr_start.clone();
        ctl.test_another_account("someone");
        ctl.test_another_account("someone-else");
        assert_eq!(ctl.view().settings.vr_start, before);
        // Started again (nothing seen yet in this run), the switches off in SteamVR's files.
        let ctl = crate::controller::Controller::new((*ctl.view().settings).clone());
        keep_choices_from(&ctl, &[steamvr_app("a", None, false), steamvr_app("b", None, false)], None, None, &[]);
        let vr = ctl.view().settings.vr_start.clone();
        assert_eq!((core::chosen_on(&vr, "a"), vr.tools), (Some(true), before.tools));
        assert_eq!(vr.steamvr_pending, [Switch { key: "a".into(), on: true }]);
        assert!(owed(&ctl.view().settings.vr_start), "written back while SteamVR is closed");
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
