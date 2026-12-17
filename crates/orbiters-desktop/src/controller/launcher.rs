//! N4N0 as a VRChat launcher (REQUEST10), the controller side: what Home's friends list, profile modal, invite card and
//! Play buttons read (`Snapshot::launcher`, an [`orbiters_core::launcher::LauncherState`]) and the [`Action`]s they send.
//!
//! - Signed in to VRChat in N4N0 (Settings > VRChat account): every friend (pages of 100, a second apart), the
//!   favourite friend groups, the invites, invite requests and boops waiting; then VRChat's pipeline (one websocket)
//!   keeps it all live. A full read again only when the pipeline comes back after a cut, or every 30 minutes.
//! - Otherwise: VRCNext's or VRCX's own copy (`orbiters_core::launcher_local`), read again every 2 minutes, with
//!   [`Possible`] saying that live status, invites and boops need the sign-in.
//! - Play: VRChat through Steam (`-applaunch 438100`) with the launch options of Settings; never a second VRChat: when
//!   one runs, a destination goes to it through its own link pipe (`travel`), else an invite to oneself.
//! - Play on a Mac ([`MacMachine`]): VRChat runs there through Obelisk's engine (`orbiters_core::obelisk`), one game at a
//!   time, on the profile chosen on Home; a destination goes with the start, or to a game that runs as an invite to oneself.
//! - A private destination, where this computer uses several VRChat profiles, goes in two steps
//!   (`orbiters_core::vrchat_launch::way`, the one rule of every start and delivery): VRChat starts without it, and it is
//!   delivered once that very VRChat's own log proves the account it is for ([`Pending`]).
use orbiters_core::vrchat_api::ClientLock;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::vrchat_scope::{By, MachineParts, Session, Stamp};
use super::{Controller, Shared};
use orbiters_core::launcher::{Action, Behind, BehindWhy, EngineSetup, Game, Invite, JoinFailure, JoinStep, Joining, LaunchMode, LauncherState, LogTrouble, Notice, Place, Possible, Profile, SentKind, Source, Whereabouts};
use orbiters_core::launcher_feed::{self, Cooldowns, Decorations};
use orbiters_core::vrchat_api::{Asks, Client, Error, Turns};
use orbiters_core::vrchat_launch::{desktop_window, SavedWindow, To, Way};
use orbiters_i18n::tr;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOCAL_EVERY: Duration = Duration::from_secs(120);

/// [`orbiters_core::launcher_local::stamp`]; nothing of the person's in tests.
fn local_stamp() -> u64 {
    if cfg!(test) { 0 } else { orbiters_core::launcher_local::stamp() }
}
/// A world or decoration lookup that failed (not "not found": a time-out, VRChat unreachable) is asked again after this.
const LOOKUP_AGAIN: Duration = Duration::from_secs(10 * 60);
/// A profile's details, kept per person this long (at most this many people).
const PROFILE_FOR: Duration = Duration::from_secs(5 * 60);
const PROFILES_KEPT: usize = 64;
/// Boops put away, remembered this long (VRChat may list them again on every full read).
/// A local copy caught busy is read again after this.
const LOCAL_RETRY: Duration = Duration::from_secs(10);
/// VRCX / VRCNext wrote since the last read: read again, at most this often (stream V: as fresh as their files).
const LOCAL_SOON: Duration = Duration::from_secs(15);
const FULL_EVERY: Duration = Duration::from_secs(30 * 60);
/// How long "Dismiss all" can be taken back (its Undo, batch 1203).
pub const UNDO_FOR: Duration = Duration::from_secs(8);
/// A device that follows another's VRChat events (sync 1130 S) reads its list in full this rarely; the host reads every
/// [`FULL_EVERY`] and says when its pipeline missed messages (this device then reads at once).
const FOLLOWER_FULL_EVERY: Duration = Duration::from_secs(6 * 3600);
const GAME_EVERY: Duration = Duration::from_secs(5);
/// A start just asked for counts as "starting" this long (Steam, then Easy Anti-Cheat, then VRChat's process).
const STARTING_FOR: Duration = Duration::from_secs(60);
/// How long a start's claim on its VRChat profile holds when no VRChat with that profile shows up: a slow start (Steam,
/// Easy Anti-Cheat, an update) is still a start, so this is long; a VRChat seen on the profile ends the claim at once.
const PROFILE_HELD: Duration = Duration::from_secs(180);
/// A start past [`PROFILE_HELD`] whose VRChat was never seen is not forgotten: its profile takes no new start from a
/// person until they, told so, press again within [`CONFIRM_WITHIN`] (VRChat may still come: a long Steam update), however
/// long that is; a start nobody pressed (an agent's) may take the profile after this long.
const PROFILE_LAPSED: Duration = Duration::from_secs(10 * 60);
const CONFIRM_WITHIN: Duration = Duration::from_secs(20);
/// How long a VRChat whose profile is not known holds every start before the person may override it.
const UNKNOWN_WAIT: Duration = Duration::from_secs(60);
/// The same on a Mac, where the person presses Play in Obelisk (its sign-in, an update check, Easy Anti-Cheat).
const MAC_STARTING_FOR: Duration = Duration::from_secs(180);
/// How long an action's outcome stays in the state (the page's "Sent", the error it took back).
const NOTICE_FOR: Duration = Duration::from_secs(3);
/// After a failed read of VRChat: the first try again, doubling up to the longest (with jitter), never every tick.
const RETRY_FIRST: Duration = Duration::from_secs(30);
const RETRY_LONGEST: Duration = Duration::from_secs(10 * 60);
/// A pipeline that came back asks for a full read only when the last one is older than this (else it waits until then).
const RESYNC_AFTER: Duration = Duration::from_secs(5 * 60);
/// An accepted invite is hidden at VRChat once the account is in its instance; if it never gets there in this time, the
/// card comes back (and VRChat still has the invite).
const ARRIVE_WITHIN: Duration = Duration::from_secs(10 * 60);
const PENDING_FOR: Duration = Duration::from_secs(10 * 60);
/// How long a VRChat that is up may take to say who is signed in (a person may have to sign in there) before a place that
/// waits for it is given up.
const PROOF_WITHIN: Duration = Duration::from_secs(5 * 60);
/// How long a VRChat that is up may take to enter its first world before a place that waits for it is handed over all the same.
const ENTER_WITHIN: Duration = Duration::from_secs(5 * 60);
/// How long a place handed to a VRChat that is in a world may take to show in its log; one that came with a start, the start
/// and sign-in too.
const HANDED_WITHIN: Duration = Duration::from_secs(5 * 60);
const STARTED_WITHIN: Duration = Duration::from_secs(6 * 60);
/// How long a join may follow VRChat's "Failed creating world instance" for the same place before it counts (it came 1 to 3 s
/// after it on every start that carried an API-made instance, 2026-12-01 and 02).
const REFUSED_FOR: Duration = Duration::from_secs(15);
/// A VRChat that goes this soon after it came may be followed by the one that stays (VRChat's launcher, Easy Anti-Cheat).
const AGAIN_WITHIN: Duration = Duration::from_secs(60);
/// A VRChat that has run this long without a log to read is not going to have one (it makes it within seconds).
const LOG_WITHIN: Duration = Duration::from_secs(90);
/// A log nobody wrote in for this long is not that of a VRChat that runs.
const LOG_STILL: Duration = Duration::from_secs(10 * 60);
/// Why Home starts no VRChat where the app cannot ([`orbiters_core::here::Here::starts_vrchat`]).
#[cfg(target_os = "linux")]
pub const CANNOT_START: &str = super::linux_vrchat::NOT_YET;
#[cfg(not(target_os = "linux"))]
pub const CANNOT_START: &str = "";

/// Why another profile does not start while VRChat runs on a Mac ([`orbiters_core::vrchat_launch::SEVERAL_HERE`]): Home says
/// it under its Play button, and a press that comes anyway is told it.
pub const ONE_GAME: &str = if orbiters_core::here::LINUX {
    orbiters_i18n::mark("One VRChat runs at a time here: quit it to start on another profile.")
} else {
    orbiters_i18n::mark("One VRChat runs at a time on a Mac: quit it to start on another profile.")
};
/// How long a Play asked for before VRChat was in Obelisk waits for it (its sign-in to Steam, then gigabytes to download).
const PLAY_WHEN_READY_FOR: Duration = Duration::from_secs(60 * 60);

/// The game on this computer, real or a test's.
pub trait Machine: Send + Sync {
    /// The VRChats running here: process id and whether it runs in Desktop mode (`--no-vr`).
    fn running(&self) -> Vec<(u32, bool)>;
    fn installed(&self) -> bool;
    /// Starts VRChat with these arguments (after `-applaunch 438100`).
    fn start(&self, args: &[String]) -> Result<(), String>;
    /// On a Mac, the render scale Home's next start asks for (25 to 100 %); nothing elsewhere.
    fn set_render_percent(&self, _percent: u32) {}
    /// On a Mac, whether Home's starts ask the engine for the mouse and the camera (Settings); nothing elsewhere.
    fn set_mouse_and_camera(&self, _on: bool) {}
    /// Starts one more VRChat beside those running, with these arguments (`--profile=N` among them): through VRChat's own
    /// launcher, since Steam starts a game once.
    fn start_beside(&self, args: &[String]) -> Result<(), String> {
        self.start(args)
    }
    /// The VRChats running here with their profile: process id, Desktop mode, `--profile` (0 without one) as its command
    /// line says it; `None` when its command line could not be read (the profile is not known).
    fn running_profiles(&self) -> Vec<(u32, bool, Option<u32>)> {
        self.running().into_iter().map(|(pid, desktop)| (pid, desktop, None)).collect()
    }
    /// The VRChats that run here as their own logs say them, where this machine is what knows (a Mac's); elsewhere `None`:
    /// the watcher's roster (`vrchat.runs`).
    fn roster(&self) -> Option<Vec<crate::state::VrchatRunShown>> {
        None
    }
    /// The same, looked at this moment: whose a VRChat is right before a private place is handed to it.
    fn roster_now(&self) -> Option<Vec<crate::state::VrchatRunShown>> {
        self.roster()
    }
    /// What its looks at the VRChats saw, for whoever else looks at them here ([`super::vrchats::Roster::seeing`]).
    fn vrchats_seen(&self) -> Option<Arc<super::vrchats::Seen>> {
        None
    }
    /// What a start needs that may take long (a program to download), done before anything is decided or held.
    fn make_ready(&self, _progress: &dyn Fn(Option<EngineSetup>), _repair: &dyn Fn(Option<Option<u8>>), _stop: &AtomicBool) -> Result<Option<EngineStatus>, String> {
        Ok(None)
    }
    /// The profile of the newest start made here, where starts are followed as this machine's own (a Mac's).
    fn newest_profile(&self) -> Option<u32> {
        None
    }
    /// The desktop window VRChat saved for its next start (Unity's `Screenmanager` values): width, height, fullscreen mode.
    fn saved_window(&self) -> Option<SavedWindow> {
        None
    }
    /// A Mac without what runs VRChat there (Obelisk): nothing to install the game with yet.
    fn engine_missing(&self) -> bool {
        false
    }
    /// Whether `start` only opens what the person presses Play in (Obelisk on a Mac): the options cannot be given,
    /// a destination waits for the game, and a running game takes a destination as an invite only.
    fn by_hand(&self) -> bool {
        false
    }
    /// Opens what runs VRChat here, or where it is got (`Action::OpenEngine`).
    fn open_engine(&self) -> Result<(), String> {
        Ok(())
    }
    /// Whether a by-hand machine starts the game itself after all (a Mac, through the engine without a window): `start`
    /// then takes the arguments, a destination goes with them, and nothing is opened for the person to press Play in.
    fn direct(&self) -> bool {
        false
    }
    /// A start is still under way (the engine or an update of the game may download before the game shows).
    fn starting(&self) -> bool {
        false
    }
    /// Of the VRChats `running` here, the person's own whose window the panels around VRChat's menus lie over (a Mac's; elsewhere the watchers know it).
    fn desktop_game(&self, _running: &[u32]) -> Option<u32> {
        None
    }
    /// The engine there gives VRChat's stream camera (a Mac's; elsewhere it is VRChat's own Spout); `game`: the process of the person's own VRChat that runs.
    fn camera(&self, _game: Option<u32>) -> (bool, Option<orbiters_core::obelisk::HostFeatures>) {
        (false, None)
    }
    /// Why the last start failed after `start` returned, told once.
    fn start_failure(&self) -> Option<String> {
        None
    }
    /// Sets up what runs VRChat here (`Action::InstallEngine`), the game included; `progress` hears each step and
    /// `stop` ends it early.
    fn install_engine(&self, _progress: &dyn Fn(EngineSetup), _stop: &AtomicBool) -> Result<(), String> {
        Err(tr("VRChat could not be started: nothing to install on this computer.").into())
    }
    /// A Mac's machine, whose one start others share (`None` elsewhere, and for a test's).
    fn as_mac(&self) -> Option<&MacMachine> {
        None
    }
    /// A record of what runs VRChat here that cannot be read, for Home (a Mac's engine).
    fn start_trouble(&self) -> Option<orbiters_core::launcher::StartTrouble> {
        None
    }
    /// Sets that record aside: where it went, or why it was left (in the person's words).
    fn set_aside(&self, _file: &str) -> Result<String, String> {
        Err(tr("There is no such record on this computer.").into())
    }
    /// The Game session of a VRChat this N4N0 started (Home) that still runs and lost its picture for good.
    fn picture_lost(&self) -> Option<String> {
        None
    }
    /// Starts as [`Machine::start`], for what `errand` asks for (kept with the start, to make it again).
    fn start_for(&self, args: &[String], _errand: &Errand, _ready: Option<EngineStatus>) -> Result<(), String> {
        self.start(args)
    }
    /// The newest start made here, where starts are followed as this machine's own (a Mac's): its number, and the VRChat it
    /// became once it is up.
    fn newest_launch(&self) -> Option<(u64, Option<u32>)> {
        None
    }
    /// Why VRChat's log cannot be read here, asked while VRChat runs and none of its own is.
    fn log_problem(&self) -> Option<LogTrouble> {
        None
    }
    /// Quits that session (`session`, checked again: still Home's, still running, still lost) and starts VRChat again
    /// with what that very launch was started with, through the one start; blocks until done or refused (in the person's
    /// words). `may` says what that launch may be made with now (as it was; without its place, when that one goes after it), or
    /// why it may not be (the VRChat account it was for is not the one signed in): asked before the quit and again before the
    /// start.
    fn restart_lost(&self, _session: &str, _may: &dyn Fn(&HomeLaunch) -> Result<Vec<String>, String>) -> Result<(), String> {
        Err(tr("There is nothing to start again.").into())
    }
    /// The engine's files no VRChat starts on (a Mac's engine), and what ends it.
    fn engine_problem(&self) -> Option<orbiters_core::obelisk::EngineProblem> {
        None
    }
    /// Installs what the engine is made of again; `progress` hears how far it is. Blocks until done or not (in the
    /// person's words).
    fn repair_engine(&self, _progress: &dyn Fn(Option<u8>), _stop: &AtomicBool) -> Result<(), String> {
        Err(tr("There is nothing to repair on this computer.").into())
    }
}

/// How VRChat is started on this computer: through Steam only when Steam's library really holds it; else through the
/// launcher VRChat registers for its links (the Meta store's VRChat, or one installed outside Steam).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Steam,
    Launcher,
    NotInstalled,
}

pub fn route(steam_has_vrchat: bool, launcher_registered: bool) -> Route {
    if steam_has_vrchat {
        Route::Steam
    } else if launcher_registered {
        Route::Launcher
    } else {
        Route::NotInstalled
    }
}

#[derive(Default)]
pub struct RealMachine {
    /// Each VRChat's Desktop mode and profile from its command line, by process and start time.
    desktop: Mutex<CmdLines>,
    /// The route, kept ten minutes (it reads the registry and Steam's library file).
    route: Mutex<Option<(Instant, Route)>>,
    /// The VRChats that run and their logs, as looked at when a private place is about to be handed over.
    roster: Mutex<super::vrchats::Roster>,
    /// VRChat's folder (a test's; none: this computer's).
    folder: Option<std::path::PathBuf>,
}

const ROUTE_FOR: Duration = Duration::from_secs(10 * 60);

impl RealMachine {
    fn log_dir(&self) -> Option<std::path::PathBuf> {
        self.folder.clone().or_else(orbiters_core::paths::vrchat_log_dir)
    }

    #[cfg(target_os = "linux")]
    fn route_now() -> Route {
        route(super::linux_vrchat::installed(), false)
    }

    #[cfg(not(target_os = "linux"))]
    fn route_now() -> Route {
        let steam_has_vrchat = orbiters_core::vrchat_start::steam_exe().and_then(|exe| exe.parent().map(|d| d.to_path_buf())).and_then(|steam| orbiters_core::vrchat_launch::vrchat_dir(&steam)).is_some();
        route(steam_has_vrchat, orbiters_core::vrchat_start::vrchat_launcher().is_some())
    }

    fn route(&self, fresh: bool) -> Route {
        let mut kept = self.route.locked();
        match *kept {
            Some((at, r)) if !fresh && at.elapsed() < ROUTE_FOR => r,
            _ => {
                let r = Self::route_now();
                *kept = Some((Instant::now(), r));
                r
            }
        }
    }
}

/// VRChat on this Mac: started by N4N0 itself, through Obelisk's engine without its window (`obelisk_cli`).
pub struct MacMachine {
    /// Where N4N0 keeps the program it downloaded.
    tools: std::path::PathBuf,
    /// The program's library: VRChat, the engine, the records of what runs.
    library: std::path::PathBuf,
    play: Arc<super::obelisk_cli::Play>,
    /// Steam refused the saved sign-in at the last start: the set-up is offered again until it ran.
    signed_out: AtomicBool,
    /// Home's own starts not told yet: each failure is told by its launch id, never another start's (an agent's), and a
    /// later start does not hide an earlier one's. Each with what it was asked with, to start that very one again.
    home_launch: std::sync::Mutex<Vec<HomeLaunch>>,
    /// The render scale Home's next Play asks for (Settings, `LaunchSettings::mac_render_percent`).
    render: std::sync::atomic::AtomicU32,
    /// Home's next Play asks the engine for the mouse and the camera (Settings, `OrbitSettings::mac_mouse_and_camera`).
    mouse_and_camera: AtomicBool,
    host_options: std::sync::Mutex<Option<EngineStatus>>,
    /// The session being quit and started again: one at a time.
    restarting: std::sync::Mutex<Option<String>>,
    repairing: AtomicBool,
}

#[derive(Clone)]
pub struct EngineStatus {
    program: std::path::PathBuf,
    at: Instant,
    options: Vec<&'static str>,
    repair: orbiters_core::obelisk::EngineRepair,
}

/// One of Home's own starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeLaunch {
    id: u64,
    /// What it was started with, its profile among them: what it is started again with.
    args: Vec<String>,
    /// The VRChat account its destination is of, when it is one's.
    account: Option<String>,
    /// Its destination is that account's alone, whatever its instance is.
    bound: bool,
    /// The place it was asked for, whether it rode with it (its link is among `args`) or comes after it: a start of it again is
    /// made from this, as the profiles are by then.
    destination: Option<Place>,
}

impl HomeLaunch {
    fn place(&self) -> Option<Place> {
        let with_it = || orbiters_core::vrchat_launch::destination_of(&self.args).and_then(|(world, instance)| launcher_feed::place(&format!("{world}:{instance}"), ""));
        self.destination.clone().or_else(with_it)
    }

    /// Its arguments without a place.
    fn without_place(&self) -> Vec<String> {
        self.args.iter().filter(|arg| !arg.starts_with("vrchat://")).cloned().collect()
    }
}

/// How many of Home's starts are kept.
const HOME_LAUNCHES: usize = 16;

impl MacMachine {
    pub fn new(home: &std::path::Path) -> Self {
        // A newer release of the program (the engine's fixes come with it) is got once per run, a little after the start.
        let tools = orbiters_core::obelisk::tools(&orbiters_core::paths::config_dir());
        std::thread::Builder::new().name("obelisk-update".into()).spawn(move || {
            if cfg!(test) {
                return;
            }
            std::thread::sleep(Duration::from_secs(15));
            super::obelisk_cli::update(&tools, &AtomicBool::new(false), &|_| {});
        }).or_log("a thread could not be started");
        // Whatever VRChat the engine runs, its hangs and quits that do not finish are kept as they happen.
        #[cfg(target_os = "macos")]
        if !cfg!(test) {
            let (library, home) = (orbiters_core::obelisk::library(home), home.to_path_buf());
            std::thread::Builder::new().name("vrchat-incidents".into()).spawn(move || super::incident::follow(library, home, orbiters_core::paths::logs_dir())).or_log("a thread could not be started");
        }
        MacMachine {
            tools: orbiters_core::obelisk::tools(&orbiters_core::paths::config_dir()),
            library: orbiters_core::obelisk::library(home),
            play: Arc::new(super::obelisk_cli::Play::new(orbiters_core::paths::config_dir().join("obelisk-start-gate.json"))),
            signed_out: AtomicBool::new(false),
            home_launch: std::sync::Mutex::new(Vec::new()),
            render: std::sync::atomic::AtomicU32::new(orbiters_core::obelisk::DEFAULT_RENDER_PERCENT),
            mouse_and_camera: AtomicBool::new(true),
            host_options: std::sync::Mutex::new(None),
            restarting: std::sync::Mutex::new(None),
            repairing: AtomicBool::new(false),
        }
    }
}

#[cfg(test)]
impl MacMachine {
    /// One whose program (nothing that runs) and records are in a test's folder.
    pub(super) fn in_folder(root: &std::path::Path) -> Self {
        let folder = root.join("tools/obelisk-cli-9.9.9-arm64");
        std::fs::create_dir_all(folder.join("SteamNative")).unwrap();
        std::fs::write(folder.join("SteamNative/obelisk-steam-host"), "").unwrap();
        std::fs::write(folder.join("obelisk-cli"), "").unwrap();
        MacMachine {
            tools: root.join("tools"),
            library: root.join("library"),
            play: Arc::new(super::obelisk_cli::Play::default()),
            signed_out: AtomicBool::new(false),
            home_launch: std::sync::Mutex::new(Vec::new()),
            render: std::sync::atomic::AtomicU32::new(100),
            mouse_and_camera: AtomicBool::new(true),
            host_options: std::sync::Mutex::new(None),
            restarting: std::sync::Mutex::new(None),
            repairing: AtomicBool::new(false),
        }
    }
}

impl MacMachine {
    /// Whether Game session `session` is one Home started here and it still runs (the program's word on that launch).
    fn home_session_running(&self, session: &str) -> bool {
        self.home_launch_of(session).is_some()
    }

    /// Home's own start whose Game session is `session`, while it runs: what it was asked with.
    fn home_launch_of(&self, session: &str) -> Option<HomeLaunch> {
        let launches = self.home_launch.locked().clone();
        launches.into_iter().find(|home| self.play.launch(home.id).is_some_and(|l| l.session.as_deref() == Some(session) && l.running && !l.over))
    }

    /// The profile of the VRChat running as process `pid`: as its launcher's own command line says it (what the game was
    /// really given, whoever started it), else as the launch it is of was made. `None`: not known.
    fn profile_of(&self, pid: u32) -> Option<u32> {
        #[cfg(target_os = "macos")]
        let said = orbiters_core::mac_process::born(pid).and_then(|birth| orbiters_core::mac_process::started_with(pid, birth)).and_then(|(command, _)| super::incident::game_arguments(&command));
        #[cfg(not(target_os = "macos"))]
        let said: Option<Vec<String>> = None;
        match said {
            // (several, a saved flag beside the one asked for, name none)
            Some(args) => orbiters_core::vrchat_launch::profile_told(&args),
            None => {
                let launch = self.play.newest().filter(|l| !l.over)?;
                (launch.launcher == Some(pid) || (launch.launcher.is_none() && self.play.program() == Some(pid))).then_some(launch.profile)
            }
        }
    }

    /// Home's start with `args`, kept as one of its own.
    fn start_home(&self, launch: HomeLaunch, steam: Option<u64>, ready: Option<EngineStatus>) -> Result<(), super::obelisk_cli::Refused> {
        let id = self.start_launch(&launch.args, steam, ready)?;
        let mut mine = self.home_launch.locked();
        mine.push(HomeLaunch { id, ..launch });
        let drop_old = mine.len().saturating_sub(HOME_LAUNCHES);
        mine.drain(..drop_old);
        Ok(())
    }

    /// The newest release of the program there is, got when the one here is too old (a download: never while a start is held).
    fn newest_program(&self, progress: &dyn Fn(Option<EngineSetup>)) -> Result<std::path::PathBuf, String> {
        self.require_program(|| {
            progress(Some(EngineSetup::Downloading { percent: 0 }));
            if !cfg!(test) {
                super::obelisk_cli::update(&self.tools, &AtomicBool::new(false), &|step| progress(Some(step)));
            }
            progress(None);
        })
    }

    fn require_program(&self, update: impl FnOnce()) -> Result<std::path::PathBuf, String> {
        if self.program().is_some_and(|program| orbiters_core::obelisk::too_old(&program)) {
            update();
        }
        self.program_to_start().map_err(|refused| refused.words())
    }

    /// The program to start VRChat with.
    fn program_to_start(&self) -> Result<std::path::PathBuf, super::obelisk_cli::Refused> {
        let refused = |words: &str| super::obelisk_cli::Refused::Failed(words.to_string());
        let program = self.program().ok_or_else(|| refused(tr("VRChat is not set up on this Mac yet.")))?;
        if orbiters_core::obelisk::too_old(&program) {
            return Err(refused(tr("What runs VRChat on this Mac is too old and its new version could not be downloaded. Check the connection and try again.")));
        }
        Ok(program)
    }

    /// The Steam account the program is signed in with now.
    fn steam_account(&self, program: &std::path::Path) -> Option<u64> {
        let mut account = None;
        super::obelisk_cli::run(program, &["status"], &AtomicBool::new(false), |event| {
            if let orbiters_core::obelisk::Event::Status { steam_id, .. } = event {
                account = steam_id.as_deref().and_then(|id| id.parse().ok());
            }
        })
        .ok()?;
        account
    }

    /// Whether the launch that is started again is still this person's to start: `may` it as it was, for its VRChat account, and
    /// its Steam account (`steam`, of the session that ran) the one it would run on.
    fn same_accounts(&self, launch: &HomeLaunch, steam: Option<u64>, program: &std::path::Path, may: &dyn Fn(&HomeLaunch) -> Result<Vec<String>, String>) -> Result<Vec<String>, String> {
        let args = may(launch)?;
        if steam.is_some() && self.steam_account(program) == steam {
            return Ok(args);
        }
        Err(tr("The account VRChat was started with is no longer the one signed in: press Play to start it on this one.").into())
    }

    fn restart(&self, session: &str, may: &dyn Fn(&HomeLaunch) -> Result<Vec<String>, String>) -> Result<(), String> {
        // Checked again on the click: the same session, still Home's, still running, its picture still lost.
        let launch = self
            .home_launch_of(session)
            .filter(|_| super::picture::lost().as_deref() == Some(session))
            .ok_or_else(|| tr("VRChat draws again, or is no longer the one Home started: nothing was done.").to_string())?;
        let program = self.newest_program(&|_| {})?;
        let steam = orbiters_core::obelisk::session_record_of(&self.library, session).ok().flatten().and_then(|r| r.account);
        self.same_accounts(&launch, steam, &program, may)?;
        // Asked to quit as its own Quit does, that very session only, never forced.
        let quit = ["steam", "quit", orbiters_core::obelisk::STEAM_APP, "--session", session, "--wait", "60"];
        let mut refused = None;
        let ran = super::obelisk_cli::run_for(&program, &quit, Duration::from_secs(75), |line| {
            if let Some(code) = serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| (v["event"] == "error").then(|| v["code"].as_str().map(str::to_owned)).flatten()) {
                refused = Some(code);
            }
        });
        match refused.as_deref() {
            None | Some("not_running") => {}
            Some(code) => return Err(tr!("VRChat could not be asked to quit ({code}): quit it yourself, then press Play.", code = code).to_string()),
        }
        if let (None, Err(e)) = (&refused, ran) {
            return Err(tr!("VRChat could not be asked to quit: {reason}", reason = e).to_string());
        }
        // It ended (or ends): then the one start, which keeps its 80 s after an early end and one start at a time.
        let until = Instant::now() + Duration::from_secs(90);
        while self.home_session_running(session) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(500));
        }
        if self.home_session_running(session) {
            return Err(tr("VRChat did not quit in time: quit it yourself, then press Play.").into());
        }
        for _ in 0..2 {
            // Minutes may have passed: nothing is started for an account that is no longer the one signed in, nor over a
            // start made meanwhile (which the one start refuses).
            let args = self.same_accounts(&launch, steam, &program, may)?;
            // Said to the program too, which checks it against the session it starts with: no other account between the two.
            match self.start_home(HomeLaunch { args, destination: launch.place(), ..launch.clone() }, steam, None) {
                Ok(()) => return Ok(()),
                Err(super::obelisk_cli::Refused::Wait(wait) | super::obelisk_cli::Refused::Settling(wait)) if wait <= Duration::from_secs(100) => std::thread::sleep(wait + Duration::from_secs(1)),
                Err(refused) => return Err(refused.words()),
            }
        }
        Err(tr("VRChat could not be started again yet: press Play in a moment.").into())
    }

    /// The one start of this Mac's VRChat, shared by Home's Play and whoever else starts it.
    pub fn play(&self) -> &Arc<super::obelisk_cli::Play> {
        &self.play
    }

    /// The program's library (the engine's records).
    pub fn library(&self) -> &std::path::Path {
        &self.library
    }

    /// The program to start the game with, when it is there.
    pub fn program(&self) -> Option<std::path::PathBuf> {
        orbiters_core::obelisk::program(&self.tools)
    }

    /// Home's start of VRChat with `args` through the shared start, at the render scale chosen in Settings (`render`,
    /// 25 to 100 % of the display's drawing resolution, the panel's pixels at most): its launch id, or why not. The
    /// add-on's starts (`start_launch_reserved`) keep the engine's own size, which its coordinates are measured in.
    /// For the Steam account `steam` or not at all, when one is named.
    fn start_launch(&self, args: &[String], steam: Option<u64>, ready: Option<EngineStatus>) -> Result<u64, super::obelisk_cli::Refused> {
        let program = self.program_to_start()?;
        let render = self.render.load(Ordering::Relaxed);
        #[cfg(target_os = "macos")]
        let sizes = crate::mac_display::sizes();
        #[cfg(not(target_os = "macos"))]
        let sizes: Option<((u32, u32), (u32, u32))> = None;
        let percent = sizes.map(|(backing, panel)| orbiters_core::obelisk::render_percent(render, backing.0, panel.0));
        let status = match ready.filter(|status| status.program == program) {
            Some(status) => status,
            None => self.prepare_engine(&program, &|_| {}, &AtomicBool::new(false)).map_err(super::obelisk_cli::Refused::Failed)?,
        };
        let options = if self.mouse_and_camera.load(Ordering::Relaxed) { status.options.as_slice() } else { &[] };
        self.play.start_rendered(&program, &self.library, args, percent, steam, options)
    }

    fn status(&self, program: &std::path::Path, fresh: bool) -> Result<EngineStatus, String> {
        let mut said = self.host_options.locked();
        if let Some(status) = said.as_ref().filter(|status| !fresh && status.program == program && status.at.elapsed() < Duration::from_secs(60)) {
            return Ok(status.clone());
        }
        *said = None;
        let (options, repair) = super::obelisk_cli::host_options(program)?;
        let status = EngineStatus { program: program.to_path_buf(), at: Instant::now(), options, repair };
        *said = Some(status.clone());
        Ok(status)
    }

    fn prepare_engine(&self, program: &std::path::Path, repair: &dyn Fn(Option<Option<u8>>), stop: &AtomicBool) -> Result<EngineStatus, String> {
        if self.repairing.load(Ordering::Acquire) {
            return Err(tr("It is being repaired already.").into());
        }
        let status = self.status(program, true).unwrap_or_else(|_| EngineStatus {
            program: program.to_path_buf(), at: Instant::now(), options: Vec::new(), repair: Default::default(),
        });
        let Some(problem) = status.repair.problem() else { return Ok(status) };
        self.repair(program, Some(problem), repair, stop)
    }

    fn repair(&self, program: &std::path::Path, problem: Option<orbiters_core::obelisk::EngineProblem>, progress: &dyn Fn(Option<Option<u8>>), stop: &AtomicBool) -> Result<EngineStatus, String> {
        if self.repairing.swap(true, Ordering::AcqRel) {
            return Err(tr("It is being repaired already.").into());
        }
        if let Some(problem) = problem {
            self.play.needs_repair(problem);
            progress(Some(None));
        }
        let before = self.play.engine_problem();
        let result = self.play.repair(program, stop, &|percent| progress(Some(percent)));
        let after = self.status(program, true);
        let done = match (result, after) {
            (Err(failure), _) => Err(match failure.code.as_str() {
                "busy" => tr("A game runs on what runs VRChat: quit it, then press Repair.").to_string(),
                "voile_failed" => tr("What runs VRChat could not be downloaded again. Check the connection and the free space, and try again: nothing was changed.").to_string(),
                _ => failure.words,
            }),
            (Ok(()), Err(words)) => {
                if let Some(problem) = before {
                    self.play.needs_repair(problem);
                }
                Err(words)
            }
            (Ok(()), Ok(status)) => match status.repair.problem() {
                None => Ok(status),
                Some(problem) => {
                    let words = super::obelisk_cli::engine_words(&problem);
                    self.play.needs_repair(problem);
                    Err(words)
                }
            },
        };
        progress(None);
        self.repairing.store(false, Ordering::Release);
        done
    }

    /// The same, with a reservation's `token` (`Play::reserve`).
    pub fn start_launch_reserved(&self, args: &[String], token: Option<u64>) -> Result<u64, super::obelisk_cli::Refused> {
        let program = self.program_to_start()?;
        self.play.start_reserved(&program, &self.library, args, token)
    }
}

impl MacMachine {
    /// The newest launch of the one start, which is Home's and an agent's alike, runs and is an agent's: none of Home's.
    fn newest_is_an_agents(&self) -> bool {
        self.play.newest().is_some_and(|l| l.running && !l.over && !self.home_launch.locked().iter().any(|home| home.id == l.id))
    }

    /// Whether the game under launcher `pid` is an agent's.
    fn agents(&self, pid: u32) -> bool {
        self.newest_is_an_agents() && self.play.newest().is_some_and(|l| l.launcher == Some(pid))
    }
}

impl Machine for MacMachine {
    fn running(&self) -> Vec<(u32, bool)> {
        // What the engine's own records name, while that very process lives (its birth as recorded: a process that took
        // the number of a game long gone is not it); else what this N4N0's start said. Records that could not be read are
        // no proof that nothing runs: then the program's word, as before a record exists.
        let recorded = orbiters_core::obelisk::session_games_born(&self.library);
        let recorded_none = recorded.as_ref().is_none_or(Vec::is_empty);
        let mut found: Vec<u32> = recorded.unwrap_or_default().into_iter().filter(|(pid, birth)| still_born(*pid, *birth)).map(|(pid, _)| pid).collect();
        // Before the record names the game's process, the program's word that it runs: under the process it said, else
        // under the program's own (alive for exactly as long as it follows the game), never a made-up 0.
        if found.is_empty() && recorded_none {
            if let Some(said) = self.play.running() {
                found.extend(said.or_else(|| self.play.program()));
            }
        }
        found.sort_unstable();
        found.dedup();
        // No headset on a Mac: the desktop game, always.
        found.into_iter().map(|pid| (pid, true)).collect()
    }

    fn running_profiles(&self) -> Vec<(u32, bool, Option<u32>)> {
        self.running().into_iter().map(|(pid, desktop)| (pid, desktop, self.profile_of(pid))).collect()
    }

    fn roster(&self) -> Option<Vec<crate::state::VrchatRunShown>> {
        use crate::state::{VrchatDriverShown, VrchatRunShown};
        // Only what its own log said of the very process that runs (its birth with its number).
        let Some(player) = super::incident::player().filter(|p| still_born(p.launcher, Some(p.birth))) else { return Some(Vec::new()) };
        let agents = self.agents(player.launcher);
        Some(vec![VrchatRunShown {
            pid: player.launcher,
            profile: player.profile.unwrap_or(0),
            profile_known: player.profile.is_some(),
            account_id: player.proven().map(str::to_owned),
            account: player.account,
            signed_out: player.signed_out,
            logged: player.logged,
            desktop: Some(true),
            driver: if agents { VrchatDriverShown::Agent { session: "main".into() } } else { VrchatDriverShown::Person }, // i18n: not shown (the session's name, as an agent has it)
            ..VrchatRunShown::default()
        }])
    }

    fn make_ready(&self, progress: &dyn Fn(Option<EngineSetup>), repair: &dyn Fn(Option<Option<u8>>), stop: &AtomicBool) -> Result<Option<EngineStatus>, String> {
        let program = self.newest_program(progress)?;
        self.prepare_engine(&program, repair, stop).map(Some)
    }

    fn newest_profile(&self) -> Option<u32> {
        self.play.newest().map(|l| l.profile)
    }

    fn desktop_game(&self, running: &[u32]) -> Option<u32> {
        // (before the engine's record names the game, a launch is known by its program alone: not an agent's either)
        running.iter().copied().find(|pid| !self.agents(*pid) && !(self.play.program() == Some(*pid) && self.newest_is_an_agents()))
    }

    fn camera(&self, game: Option<u32>) -> (bool, Option<orbiters_core::obelisk::HostFeatures>) {
        let Some(game) = game else {
            let available = self.mouse_and_camera.load(Ordering::Relaxed) && self.program().is_some_and(|program| {
                self.status(&program, false).is_ok_and(|status| status.options.contains(&orbiters_core::obelisk::SHARED_TEXTURES))
            });
            return (available, None);
        };
        if let Some(launch) = self.play.newest().filter(|launch| launch.running && !launch.over && launch.launcher.or_else(|| self.play.program()) == Some(game)) {
            if self.home_launch.locked().iter().any(|home| home.id == launch.id) {
                return (launch.host_features.shared_textures, Some(launch.host_features));
            }
        }
        (orbiters_core::obelisk::host_folder(&orbiters_core::obelisk::user_tmp(), game).join("shared").is_dir(), None)
    }

    fn newest_launch(&self) -> Option<(u64, Option<u32>)> {
        self.play.newest().map(|l| (l.id, l.launcher.filter(|_| !l.over)))
    }

    fn log_problem(&self) -> Option<LogTrouble> {
        log_trouble(&orbiters_core::obelisk::vrchat_log_dir(&self.library))
    }

    fn installed(&self) -> bool {
        !self.signed_out.load(Ordering::Relaxed) && orbiters_core::obelisk::engine(&self.tools, &self.library) == orbiters_core::obelisk::Engine::Ready
    }

    fn engine_missing(&self) -> bool {
        orbiters_core::obelisk::engine(&self.tools, &self.library) == orbiters_core::obelisk::Engine::Missing
    }

    fn by_hand(&self) -> bool {
        true
    }

    fn direct(&self) -> bool {
        true
    }

    fn set_render_percent(&self, percent: u32) {
        self.render.store(percent, Ordering::Relaxed);
    }

    fn set_mouse_and_camera(&self, on: bool) {
        self.mouse_and_camera.store(on, Ordering::Relaxed);
    }

    fn start(&self, args: &[String]) -> Result<(), String> {
        self.start_home(HomeLaunch { args: args.to_vec(), ..HomeLaunch::default() }, None, None).map_err(|refused| refused.words())
    }

    fn start_for(&self, args: &[String], errand: &Errand, ready: Option<EngineStatus>) -> Result<(), String> {
        let launch = HomeLaunch { id: 0, args: args.to_vec(), account: errand.owner().map(str::to_owned), bound: errand.bound, destination: errand.destination.clone() };
        self.start_home(launch, None, ready).map_err(|refused| refused.words())
    }

    fn engine_problem(&self) -> Option<orbiters_core::obelisk::EngineProblem> {
        self.play.engine_problem()
    }

    fn repair_engine(&self, progress: &dyn Fn(Option<u8>), stop: &AtomicBool) -> Result<(), String> {
        let program = self.newest_program(&|_| {})?;
        self.repair(&program, None, &|step| if let Some(percent) = step { progress(percent) }, stop).map(|_| ())
    }

    fn starting(&self) -> bool {
        self.play.starting()
    }

    fn start_failure(&self) -> Option<String> {
        let launches = self.home_launch.locked().clone();
        let (id, failure) = launches.into_iter().find_map(|home| self.play.take_failure(home.id).map(|f| (home.id, f)))?;
        self.home_launch.locked().retain(|home| home.id != id);
        if matches!(failure.code.as_str(), "not_signed_in" | "sign_in_expired" | "not_installed") {
            self.signed_out.store(true, Ordering::Relaxed);
        }
        Some(failure.words)
    }

    fn install_engine(&self, progress: &dyn Fn(EngineSetup), stop: &AtomicBool) -> Result<(), String> {
        super::obelisk_cli::set_up(&self.tools, progress, stop).map_err(|failure| failure.words)?;
        self.signed_out.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn as_mac(&self) -> Option<&MacMachine> {
        Some(self)
    }

    fn start_trouble(&self) -> Option<orbiters_core::launcher::StartTrouble> {
        let trouble = self.play.trouble(&self.library)?;
        Some(orbiters_core::launcher::StartTrouble {
            file: trouble.file.display().to_string(),
            folder: trouble.unlistable,
            blocks: trouble.blocks,
            set_aside_in: trouble.settled_in.map(|d| d.as_secs().max(1)),
        })
    }

    fn picture_lost(&self) -> Option<String> {
        let session = super::picture::lost()?;
        self.home_session_running(&session).then_some(session)
    }

    fn restart_lost(&self, session: &str, may: &dyn Fn(&HomeLaunch) -> Result<Vec<String>, String>) -> Result<(), String> {
        {
            let mut restarting = self.restarting.locked();
            if restarting.is_some() {
                return Err(tr("VRChat is being started again already.").into());
            }
            *restarting = Some(session.to_owned());
        }
        let done = self.restart(session, may);
        *self.restarting.locked() = None;
        done
    }

    fn set_aside(&self, file: &str) -> Result<String, String> {
        let aside = self.play.set_aside(&self.library, std::path::Path::new(file))?;
        let text = format!("Set aside VRChat's engine record {file}: it is now {}", aside.display()); // i18n: not shown (for the log)
        if !cfg!(test) {
            orbiters_core::notice_log::append(&orbiters_core::paths::logs_dir(), "detail", &text, time::OffsetDateTime::now_utc().unix_timestamp());
        }
        Ok(aside.display().to_string())
    }
}

/// Why the logs in VRChat's folder `dir` cannot be read while it runs; `None` where they can.
fn log_trouble(dir: &std::path::Path) -> Option<LogTrouble> {
    let denied = |path: &std::path::Path| Some(LogTrouble::Denied(path.display().to_string()));
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(LogTrouble::NoFolder),
        Err(_) => return denied(dir),
    };
    let logs = entries.flatten().filter(|e| {
        let name = e.file_name();
        let name = name.to_string_lossy();
        name.starts_with("output_log_") && name.ends_with(".txt")
    });
    let newest = logs.filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).max();
    match newest {
        None => Some(LogTrouble::NotWritten),
        Some((at, _)) if at.elapsed().is_ok_and(|still| still > LOG_STILL) => Some(LogTrouble::NotWritten),
        Some((_, log)) if std::fs::File::open(&log).is_err() => denied(&log),
        Some(_) => None,
    }
}

/// Whether process `pid` lives and, when its record says its birth, is that same process (a reused number is not).
fn still_born(pid: u32, birth: Option<(u64, u32)>) -> bool {
    #[cfg(target_os = "macos")]
    {
        let born = orbiters_core::mac_process::born(pid);
        match birth {
            Some(birth) => born == Some(birth),
            None => born.is_some(),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = birth;
        let mut system = sysinfo::System::new();
        system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[sysinfo::Pid::from_u32(pid)]), true, sysinfo::ProcessRefreshKind::nothing().without_tasks());
        system.process(sysinfo::Pid::from_u32(pid)).is_some()
    }
}

/// How often, and how many times, a VRChat's command line Windows would not give is asked again.
const CMD_RETRY: Duration = Duration::from_secs(10);
const CMD_TRIES: u32 = 6;

/// What each VRChat process's command line said (REQUEST15 second pass, S4): kept by process id and start time (a reused
/// id is read anew); an unreadable one is asked again every [`CMD_RETRY`], [`CMD_TRIES`] times, not cached for the life
/// of the process (its log may still say its profile through the roster).
#[derive(Default)]
pub struct CmdLines {
    seen: HashMap<u32, CmdLine>,
}

#[derive(Clone, Copy)]
struct CmdLine {
    start: u64,
    no_vr: bool,
    profile: Option<u32>,
    tries: u32,
    next: Instant,
}

impl CmdLines {
    /// Forgets the processes not in `alive` (id, start time); the ones whose command line is to be read now.
    pub fn due(&mut self, alive: &[(u32, u64)], now: Instant) -> Vec<u32> {
        self.seen.retain(|pid, line| alive.iter().any(|(p, s)| p == pid && *s == line.start));
        alive
            .iter()
            .filter(|(pid, _)| match self.seen.get(pid) {
                None => true,
                Some(line) => line.profile.is_none() && line.tries < CMD_TRIES && now >= line.next,
            })
            .map(|(pid, _)| *pid)
            .collect()
    }

    /// What one read of `pid`'s command line gave (empty: Windows would not say).
    pub fn record(&mut self, pid: u32, start: u64, args: &[String], now: Instant) {
        let tries = self.seen.get(&pid).filter(|l| l.start == start).map_or(0, |l| l.tries) + 1;
        let profile = (!args.is_empty()).then(|| orbiters_core::vrchat_launch::profile_of(args));
        self.seen.insert(pid, CmdLine { start, no_vr: args.iter().any(|a| a == "--no-vr"), profile, tries, next: now + CMD_RETRY });
    }

    /// Desktop mode and profile of `pid` as read (`None`: not known).
    pub fn get(&self, pid: u32) -> (bool, Option<u32>) {
        self.seen.get(&pid).map_or((false, None), |l| (l.no_vr, l.profile))
    }
}

/// The VRChats running (process, Desktop mode, profile): the profile as their own log said it once the roster read its
/// arguments, else as their command line says it, else unknown (`None`): a VRChat whose log has not said its arguments
/// yet is never taken for profile 0 (REQUEST15 fix B5). (Whether there are several profiles goes by both:
/// [`Controller::launcher_several`].)
fn runs_with_profiles(machine: &dyn Machine, roster: &[crate::state::VrchatRunShown]) -> Vec<(u32, bool, Option<u32>)> {
    machine
        .running_profiles()
        .into_iter()
        .map(|(pid, desktop, profile)| (pid, desktop, roster.iter().find(|r| r.pid == pid && r.profile_known).map(|r| r.profile).or(profile)))
        .collect()
}

/// Home's profile choice: every profile used before (with the account last seen on it), running or starting now, by
/// number; profile 0 always.
pub fn game_profiles(
    known: &BTreeMap<u32, String>,
    runs: &[(u32, bool, Option<u32>)],
    roster: &[crate::state::VrchatRunShown],
    starting: &[(u32, LaunchMode)],
) -> Vec<orbiters_core::launcher::GameProfile> {
    let mut numbers: Vec<u32> = std::iter::once(0).chain(known.keys().copied()).chain(runs.iter().filter_map(|r| r.2)).chain(starting.iter().map(|s| s.0)).collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers
        .into_iter()
        .map(|profile| {
            let run = runs.iter().find(|r| r.2 == Some(profile));
            let shown = run.and_then(|r| roster.iter().find(|s| s.pid == r.0));
            orbiters_core::launcher::GameProfile {
                profile,
                account: shown.and_then(|s| s.account.clone()).or_else(|| known.get(&profile).cloned()),
                running: run.map(|r| if r.1 { LaunchMode::Desktop } else { LaunchMode::Vr }),
                starting: starting.iter().find(|s| s.0 == profile && run.is_none()).map(|s| s.1),
                assistant: shown.is_some_and(|s| s.driver != crate::state::VrchatDriverShown::Person),
            }
        })
        .collect()
}

/// What one press asks for, whole: carried as one thing through every hand-off (a start, a set-up that comes first, a game
/// that is still coming up), so that no part of it is ever used with another press's.
#[derive(Clone, Debug, PartialEq)]
pub struct Errand {
    mode: LaunchMode,
    /// The profile chosen; `None`: none was (the default one for a start, whichever runs for a game that does).
    profile: Option<u32>,
    destination: Option<Place>,
    /// The VRChat account whose list it was pressed on.
    account: Option<String>,
    /// The destination is that account's alone, whatever its instance is (an invite's, one made for it).
    bound: bool,
    /// Into the game that runs or starts only: none is ever started for it.
    running_only: bool,
    /// The invite it accepts.
    invite: Option<String>,
    /// Pressed again for a place that was not delivered: into the VRChat that runs on its profile, when one does.
    again: bool,
    /// The Orbiters member who asked for it, and when: what is said of it on its way is theirs alone.
    asked: Option<Stamp>,
}

impl Errand {
    /// VRChat's own start.
    fn plain(mode: LaunchMode, profile: Option<u32>) -> Self {
        Errand { mode, profile, destination: None, account: None, bound: false, running_only: false, invite: None, again: false, asked: None }
    }

    fn to(self, destination: Option<Place>, account: Option<&str>) -> Self {
        Errand { destination, account: account.map(str::to_owned), ..self }
    }

    /// A destination of a signed-in account's list: it goes only while that account is the one signed in and on show.
    fn scoped(&self) -> bool {
        self.destination.is_some() && self.account.is_some()
    }

    /// The account its destination is of, for a start that may be made again.
    fn owner(&self) -> Option<&str> {
        self.account.as_deref().filter(|_| self.destination.is_some())
    }

    /// Whose what is said of its destination on its way is: its account's, for the member who asked; nobody's (`Ok(None)`) for
    /// a public one asked for on no account's list. `Err`: an account's, and by whom is not known: it is said to nobody.
    fn by(&self) -> Result<Option<By>, ()> {
        if !self.private() && self.owner().is_none() {
            return Ok(None);
        }
        match (&self.asked, self.owner()) {
            (Some(stamp), Some(user)) => Ok(Some(By { stamp: stamp.clone(), user: user.to_owned() })),
            _ => Err(()),
        }
    }

    /// Whether its destination is not everyone's.
    fn private(&self) -> bool {
        self.destination.as_ref().is_some_and(|place| self.bound || !orbiters_core::vrchat_launch::is_public_instance(&place.instance_id))
    }
}

/// A destination asked for with a VRChat that is still coming up: it goes there once that one is up, or once that very one's
/// own log proves its account.
#[derive(Clone, Debug)]
struct Pending {
    errand: Errand,
    since: Instant,
    /// It goes only to a VRChat proven to be its account's ([`Way::AfterProof`]).
    proof: bool,
    /// The VRChats that ran before the start it waits for: none of them is it.
    before: Vec<u32>,
    /// That start, where starts are followed as this machine's own.
    launch: Option<u64>,
    /// That VRChat, once it was seen, and since when: no other one is it.
    seen: Option<(u32, Instant)>,
}

/// What a look at the VRChats that run says of a [`Pending`].
#[derive(Clone, Debug, PartialEq)]
enum Waited {
    Wait(JoinStep),
    Deliver,
    /// Forgotten: the game was not started.
    Over,
    Failed(JoinFailure),
}

impl Pending {
    /// `newest`: the machine's newest start ([`Machine::newest_launch`]); `starting`: it is still under way; `trouble`: why
    /// the log of a VRChat that runs, and has had the time to make one, cannot be read.
    fn look(&mut self, newest: Option<(u64, Option<u32>)>, runs: &[(u32, bool, Option<u32>)], roster: &[crate::state::VrchatRunShown], starting: bool, trouble: Option<&LogTrouble>) -> Waited {
        if !self.proof && self.since.elapsed() > PENDING_FOR {
            return Waited::Over;
        }
        if self.launch.is_some_and(|mine| newest.is_some_and(|(id, _)| id != mine)) {
            return Waited::Failed(JoinFailure::Elsewhere);
        }
        let process = newest.filter(|_| self.launch.is_some()).and_then(|(_, pid)| pid);
        let found = match self.seen {
            // (The start followed says it became another process than the one seen: that one is not it.)
            Some((pid, _)) if process.is_some_and(|said| said != pid) => return Waited::Failed(JoinFailure::Elsewhere),
            Some((pid, at)) => match runs.iter().find(|run| run.0 == pid) {
                Some(run) => Some(run),
                // One that went as soon as it came: a PC's start may have another come in its place, for a while.
                None if self.launch.is_none() && at.elapsed() < AGAIN_WITHIN => {
                    self.seen = None;
                    self.since = Instant::now().checked_sub(PENDING_FOR - AGAIN_WITHIN).unwrap_or(self.since);
                    return Waited::Wait(JoinStep::Starting);
                }
                None => return Waited::Failed(JoinFailure::Gone),
            },
            // The start followed is the one that became this process; elsewhere, the VRChat that came on its profile since.
            None => runs.iter().filter(|run| !self.before.contains(&run.0)).find(|run| match self.launch {
                Some(_) => process == Some(run.0),
                None => !self.proof || run.2 == self.errand.profile,
            }),
        };
        let Some(&(pid, _, profile)) = found else {
            // Up, and nothing of it can be read: not even its profile.
            if let Some(trouble) = trouble.filter(|_| self.proof && runs.iter().any(|run| run.2.is_none() && !self.before.contains(&run.0))) {
                return Waited::Failed(JoinFailure::Log(trouble.clone()));
            }
            return match self.proof && self.since.elapsed() > PENDING_FOR && !starting {
                true => Waited::Failed(JoinFailure::Gone),
                false => Waited::Wait(JoinStep::Starting),
            };
        };
        // Asked for with a start on another profile than the one that is up: not this game's.
        if self.errand.profile.is_some_and(|asked| profile.is_some_and(|on| on != asked)) {
            return Waited::Failed(JoinFailure::Elsewhere);
        }
        if !self.proof {
            return Waited::Deliver;
        }
        let since = self.seen.get_or_insert((pid, Instant::now())).1;
        let said = roster.iter().find(|r| r.pid == pid && r.profile_known && Some(r.profile) == self.errand.profile);
        match orbiters_core::vrchat_launch::way(true, self.errand.owner(), To::Running { several: true, proven: said.and_then(|r| r.account_id.as_deref()) }) {
            // Proven, and in no world yet: VRChat drops a link that comes before it is in one (2026-12-02, Home's Where
            // landed home), so it waits for its log to say it entered the first (once a long load is over, it goes all the
            // same: the arrival is checked after).
            Way::Direct if said.is_some_and(|r| r.travels.read && !r.travels.entered) && since.elapsed() < ENTER_WITHIN => Waited::Wait(JoinStep::Entering),
            Way::Direct => Waited::Deliver,
            Way::OtherAccount => Waited::Failed(JoinFailure::OtherAccount),
            _ => match trouble {
                Some(trouble) if since.elapsed() > LOG_WITHIN => Waited::Failed(JoinFailure::Log(trouble.clone())),
                _ if since.elapsed() > PROOF_WITHIN => Waited::Failed(JoinFailure::NoProof),
                _ => Waited::Wait(JoinStep::SigningIn),
            },
        }
    }
}

/// A place handed to a VRChat, or that went with its start, followed until that VRChat's own log shows it there or says why
/// not: nothing is ever said to have arrived on the strength of a link written alone (2026-12-02: VRChat wrote that it ignored
/// it, and Home had said "Sent").
#[derive(Clone, Debug)]
struct Arriving {
    errand: Errand,
    /// The VRChat it went to; `None`: a start carried it, and it is the first VRChat to come up after `before` (on the errand's
    /// profile, where one was asked for).
    pid: Option<u32>,
    before: Vec<u32>,
    /// What that VRChat's log had said when it was handed over: only what comes after counts.
    seen: orbiters_core::vrchat_log::Travels,
    since: Instant,
    /// It went with a start: the start and a sign-in come first.
    started: bool,
    /// Handed again once already, after VRChat ignored it.
    again: bool,
    /// When its log first said VRChat could not make or open it: a start goes on to join it all the same (every API-made instance
    /// a start carried logged it, then joined), so it counts only once [`REFUSED_FOR`] passed without the join.
    refused_since: Option<Instant>,
    /// VRChat opened the world's page for it (a running game that did not travel by itself): said once.
    paged: bool,
    /// It went as an invite to oneself: the person accepts it in VRChat ([`JoinStep::AcceptInvite`]).
    invited: bool,
    /// Home is to say it is on its way, once that VRChat's log is read (where none is, nothing could ever be told).
    show: bool,
    /// Home says so.
    shown: bool,
}

/// What a look at the VRChats says of an [`Arriving`].
#[derive(Clone, Debug, PartialEq)]
enum Arrival {
    Wait,
    /// Its log shows it there.
    There,
    /// VRChat ignored it, and is in a world now: handed again, once.
    Again(u32),
    Failed(JoinFailure),
    /// Nothing can be told (that VRChat closed, its log is not read): given up without a word.
    Unknown,
    /// The running VRChat opened the world's page and waits for the person's Join: said, and still followed.
    Page,
}

impl Arriving {
    fn new(errand: Errand, pid: Option<u32>, before: Vec<u32>, roster: &[crate::state::VrchatRunShown]) -> Self {
        let seen = pid.and_then(|pid| roster.iter().find(|r| r.pid == pid)).map(|r| r.travels.clone()).unwrap_or_default();
        Arriving { errand, started: pid.is_none(), pid, before, seen, since: Instant::now(), again: false, refused_since: None, paged: false, invited: false, show: false, shown: false }
    }

    fn place(&self) -> Option<String> {
        self.errand.destination.as_ref().map(|p| format!("{}:{}", p.world_id, p.instance_id))
    }

    fn look(&mut self, runs: &[(u32, bool, Option<u32>)], roster: &[crate::state::VrchatRunShown]) -> Arrival {
        let Some(place) = self.place() else { return Arrival::Unknown };
        let within = if self.started && !self.again { STARTED_WITHIN } else { HANDED_WITHIN };
        let late = self.since.elapsed() > within;
        if self.pid.is_none() {
            let profile = self.errand.profile;
            self.pid = roster
                .iter()
                .filter(|r| !self.before.contains(&r.pid) && runs.iter().any(|run| run.0 == r.pid))
                .find(|r| profile.is_none_or(|p| r.profile_known && r.profile == p))
                .map(|r| r.pid);
        }
        let Some(pid) = self.pid else { return if late { Arrival::Unknown } else { Arrival::Wait } };
        if !runs.iter().any(|run| run.0 == pid) {
            return Arrival::Unknown;
        }
        let Some(now) = roster.iter().find(|r| r.pid == pid).map(|r| &r.travels).filter(|t| t.read) else {
            return if late { Arrival::Unknown } else { Arrival::Wait };
        };
        if now.joins > self.seen.joins && now.at.as_deref() == Some(place.as_str()) {
            return Arrival::There;
        }
        if now.refused > self.seen.refused {
            if let Some((_, words)) = now.refused_at.as_ref().filter(|(at, _)| *at == place) {
                let since = *self.refused_since.get_or_insert_with(Instant::now);
                if since.elapsed() > REFUSED_FOR {
                    return Arrival::Failed(JoinFailure::Refused(words.clone()));
                }
                return Arrival::Wait;
            }
        }
        if now.ignored > self.seen.ignored && now.ignored_at.as_deref() == Some(place.as_str()) {
            if self.again {
                return Arrival::Failed(JoinFailure::Ignored);
            }
            if !now.entered {
                return if late { Arrival::Failed(JoinFailure::Ignored) } else { Arrival::Wait };
            }
            self.again = true;
            self.seen = now.clone();
            self.since = Instant::now();
            return Arrival::Again(pid);
        }
        // A running game that did not travel by itself shows the world's page: the person's Join is what is left (owner's rule 2).
        if !self.started && !self.paged && now.world_pages > self.seen.world_pages {
            self.paged = true;
            return Arrival::Page;
        }
        // In another world than the one asked, and nothing of this place since: VRChat went there instead.
        if now.joins > self.seen.joins && now.entered {
            let other = now.name.clone().or_else(|| now.at.as_deref().and_then(|at| at.split_once(':')).map(|(world, _)| world.to_string())).unwrap_or_default();
            return Arrival::Failed(JoinFailure::WentElsewhere(other));
        }
        if late {
            return Arrival::Failed(if self.invited { JoinFailure::InviteNotAccepted } else { JoinFailure::NotArrived });
        }
        Arrival::Wait
    }
}

/// Why a place was not handed over.
enum HandFailure {
    /// In the person's words.
    Said(Notice),
    Not(super::travel::GoFailure),
}

/// A private destination whose account is not known: nothing can prove a VRChat to be its own.
fn nobodys() -> Notice {
    Notice::Error(tr("This place is private: sign in to VRChat in Settings to go there.").into())
}

/// A place of one VRChat account, pressed as another's.
fn made_for_another() -> Notice {
    Notice::Error(tr("This place was made for another VRChat account: choose another one.").into())
}

/// The person pressed Join for a game that has gone since.
fn no_longer_running() -> Notice {
    Notice::Error(tr("VRChat is no longer running: choose a profile and press Play to start it there.").into())
}

/// A start on `profile` just asked for where one game runs at a time: shown at once, before the next look.
fn starting_on(machine: &mut MachineParts, profile: u32, mode: LaunchMode) {
    machine.game = Game::Starting(mode);
    machine.profiles.iter_mut().for_each(|p| p.starting = None);
    match machine.profiles.iter_mut().find(|p| p.profile == profile) {
        Some(p) => p.starting = Some(mode),
        None => {
            machine.profiles.push(orbiters_core::launcher::GameProfile { profile, starting: Some(mode), ..Default::default() });
            machine.profiles.sort_by_key(|p| p.profile);
        }
    }
}

/// This computer's.
pub(super) fn real_machine() -> Arc<dyn Machine> {
    if cfg!(target_os = "macos") {
        // (A test's is nobody's home: nothing of this Mac's own is read.)
        let home = if cfg!(test) { std::env::temp_dir().join(format!("orbiters-no-home-{}", std::process::id())) } else { orbiters_core::obelisk::home() };
        Arc::new(MacMachine::new(&home))
    } else {
        Arc::new(RealMachine::default())
    }
}

impl Machine for RealMachine {
    fn running(&self) -> Vec<(u32, bool)> {
        self.running_profiles().into_iter().map(|(pid, desktop, _)| (pid, desktop)).collect()
    }

    #[cfg(target_os = "linux")]
    fn running_profiles(&self) -> Vec<(u32, bool, Option<u32>)> {
        if orbiters_core::paths::roots().is_some() {
            return Vec::new();
        }
        let vrchats = super::linux_vrchat::running();
        let alive: Vec<(u32, u64)> = vrchats.iter().map(|p| (p.pid, p.started_s())).collect();
        let mut lines = self.desktop.locked();
        let now = Instant::now();
        let due = lines.due(&alive, now);
        for p in vrchats.iter().filter(|p| due.contains(&p.pid)) {
            lines.record(p.pid, p.started_s(), &p.args, now);
        }
        alive.iter().map(|(pid, _)| {
            let (no_vr, profile) = lines.get(*pid);
            (*pid, no_vr, profile)
        }).collect()
    }

    #[cfg(windows)]
    fn running_profiles(&self) -> Vec<(u32, bool, Option<u32>)> {
        if orbiters_core::paths::roots().is_some() {
            return Vec::new();
        }
        // LF-12: reuse the shared NtQuerySystemInformation process snapshot (zero OpenProcess calls while idle);
        // only open a newly seen VRChat PID via sysinfo::ProcessesToUpdate::Some to read its command line once.
        let processes = crate::perf::scan_cached(Duration::from_secs(3));
        let alive: Vec<(u32, u64)> = processes
            .iter()
            .filter(|p| p.name.eq_ignore_ascii_case("vrchat.exe") || p.name.eq_ignore_ascii_case("vrchat"))
            .map(|p| (p.pid, p.created.max(0) as u64))
            .collect();
        let mut lines = self.desktop.locked();
        let now = Instant::now();
        let due: Vec<sysinfo::Pid> = lines.due(&alive, now).into_iter().map(sysinfo::Pid::from_u32).collect();
        if !due.is_empty() {
            let mut system = sysinfo::System::new();
            system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&due), true, sysinfo::ProcessRefreshKind::nothing().with_cmd(sysinfo::UpdateKind::Always));
            for pid in due {
                let args: Vec<String> = system.process(pid).map(|p| p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect()).unwrap_or_default();
                let start = alive.iter().find(|(p, _)| *p == pid.as_u32()).map_or(0, |(_, s)| *s);
                lines.record(pid.as_u32(), start, &args, now);
            }
        }
        alive.iter().map(|(pid, _)| {
            let (no_vr, profile) = lines.get(*pid);
            (*pid, no_vr, profile)
        }).collect()
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    fn running_profiles(&self) -> Vec<(u32, bool, Option<u32>)> {
        if orbiters_core::paths::roots().is_some() {
            return Vec::new();
        }
        let mut system = sysinfo::System::new();
        system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing());
        let alive: Vec<(u32, u64)> = system
            .processes()
            .values()
            .filter(|p| matches!(p.name().to_string_lossy().to_lowercase().as_str(), "vrchat.exe" | "vrchat"))
            .map(|p| (p.pid().as_u32(), p.start_time()))
            .collect();
        let mut lines = self.desktop.locked();
        let now = Instant::now();
        let due: Vec<sysinfo::Pid> = lines.due(&alive, now).into_iter().map(sysinfo::Pid::from_u32).collect();
        if !due.is_empty() {
            system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&due), true, sysinfo::ProcessRefreshKind::nothing().with_cmd(sysinfo::UpdateKind::Always));
            for pid in due {
                let args: Vec<String> = system.process(pid).map(|p| p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect()).unwrap_or_default();
                let start = alive.iter().find(|(p, _)| *p == pid.as_u32()).map_or(0, |(_, s)| *s);
                lines.record(pid.as_u32(), start, &args, now);
            }
        }
        alive.iter().map(|(pid, _)| {
            let (no_vr, profile) = lines.get(*pid);
            (*pid, no_vr, profile)
        }).collect()
    }

    fn installed(&self) -> bool {
        self.route(false) != Route::NotInstalled
    }

    fn start(&self, args: &[String]) -> Result<(), String> {
        // Through Steam as a person does when Steam has VRChat; else VRChat's own launcher with the link first (as it
        // registers itself), the options after: never reordered, `-screen-fullscreen 0` stays a pair.
        match self.route(true) {
            #[cfg(target_os = "linux")]
            _ => super::linux_vrchat::start(args),
            #[cfg(not(target_os = "linux"))]
            Route::Steam => orbiters_core::vrchat_start::start(args).map_err(|e| e.to_string()),
            #[cfg(not(target_os = "linux"))]
            Route::Launcher => orbiters_core::vrchat_start::start_beside(args).map_err(|e| e.to_string()),
            #[cfg(not(target_os = "linux"))]
            Route::NotInstalled => Err(tr("VRChat was not found on this computer. Install it from Steam, or start it once.").into()),
        }
    }

    fn start_beside(&self, args: &[String]) -> Result<(), String> {
        // VRChat's own launch.exe with `--profile`: a process of its own every time (measured 2026-11-15).
        #[cfg(target_os = "linux")]
        return super::linux_vrchat::start_beside(args);
        #[cfg(not(target_os = "linux"))]
        orbiters_core::vrchat_start::start_beside(args).map_err(|e| e.to_string())
    }

    fn saved_window(&self) -> Option<SavedWindow> {
        saved_window()
    }

    fn roster_now(&self) -> Option<Vec<crate::state::VrchatRunShown>> {
        let vrchats = super::vrchats::vrchats_now();
        let runs = self.roster.locked().scan_whole(&vrchats, self.log_dir().as_deref());
        Some(super::vrchats::shown_all(&runs, None, None))
    }

    fn vrchats_seen(&self) -> Option<Arc<super::vrchats::Seen>> {
        Some(self.roster.locked().seen())
    }

    fn log_problem(&self) -> Option<LogTrouble> {
        match self.log_dir() {
            Some(dir) => log_trouble(&dir),
            None => Some(LogTrouble::NoFolder),
        }
    }
}

/// VRChat's saved window, read from its registry key (read only; only looked at while no VRChat runs).
#[cfg(windows)]
fn saved_window() -> Option<SavedWindow> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let dword = |name: &str| {
        let mut value = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        // SAFETY: a u32 and its size are passed; the names live for the call.
        let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(r"Software\VRChat\VRChat"), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut size)) };
        status.is_ok().then_some(value)
    };
    Some(SavedWindow {
        width: dword("Screenmanager Resolution Width_h182942802")?, // i18n: not shown (a registry value name)
        height: dword("Screenmanager Resolution Height_h2627697771")?, // i18n: not shown (a registry value name)
        mode: dword("Screenmanager Fullscreen mode_h3630240806").unwrap_or(3), // i18n: not shown (a registry value name)
    })
}

#[cfg(target_os = "linux")]
fn saved_window() -> Option<SavedWindow> {
    super::linux_vrchat::saved_window()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn saved_window() -> Option<SavedWindow> {
    None
}

/// What the launcher keeps besides the published state.
pub(super) struct Runtime {
    /// The account the state was read for (`None`: the local databases), and the Orbiters member.
    loaded_for: Option<Option<String>>,
    loaded_by: Option<Stamp>,
    loaded_at: Option<Instant>,
    /// Reads of VRChat that failed in a row, and when the next try is (none: the usual clock).
    failures: u32,
    retry_at: Option<Instant>,
    /// What VRCX and VRCNext had written when their copy was last read ([`orbiters_core::launcher_local::stamp`]).
    local_stamp: u64,
    favourite_groups: Vec<(String, String)>,
    cooldowns: Cooldowns,
    /// Decoration template id → picture (`None` while unknown or failed).
    pictures: HashMap<String, Option<String>>,
    /// Which friend wears which decorations.
    worn: BTreeMap<String, Decorations>,
    /// World id → its name and picture (`None` once asked and not given).
    worlds: HashMap<String, Option<(String, String)>>,
    /// Worlds known from before this run (`vrchat_kept`), read long ago: asked again when someone is there.
    old_worlds: std::collections::HashSet<String>,
    /// World and decoration ids whose lookup failed for a passing reason, and when: asked again after [`LOOKUP_AGAIN`].
    lookup_failed: HashMap<String, Instant>,
    /// Profiles' details read, by person: `/profile`, `/users`, mutuals.
    profiles: HashMap<String, (Instant, serde_json::Value, serde_json::Value, Option<(u32, u32)>)>,
    /// What was put away here, kept in `launcher-dismissed.json` (`super::dismissals`); read once, before the first list shows.
    dismissed: Option<super::dismissals::Dismissals>,
    /// The boops "Dismiss all" just put away, and when: its Undo brings them back for [`UNDO_FOR`].
    undo: Option<(Vec<orbiters_core::launcher::Boop>, Instant, Source)>,
    pipeline: Option<Arc<AtomicBool>>,
    /// Whose messages the pipeline's are.
    pipeline_by: Option<By>,
    /// The client (one sign-in, one grant) the pipeline was opened with.
    pipeline_client: Option<Arc<ClientLock>>,
    /// Invites accepted here, waiting for the account to arrive in their instance before VRChat is told to hide them.
    accepted: Vec<Accepted>,
    /// Accepted invites whose hide is being sent now.
    hiding: Vec<String>,
    /// Bumped at each profile opened: an older request's answer writes nothing.
    profile_request: u64,
    /// Bumped at every change of the source on show (another account, a new sign-in, signed out): work started for an
    /// older one (a profile read) writes nothing.
    epoch: u64,
    /// The pipeline came back after a cut: read everything again (what came meanwhile was missed).
    resync: Arc<AtomicBool>,
    game_checked: Option<Instant>,
    /// Where to go once the VRChat that is coming up is there, as it was asked for (it goes to that account only).
    pending: Option<Pending>,
    /// A place handed over, until its VRChat's log shows it there ([`Arriving`]).
    arriving: Option<Arriving>,
    /// A place that was not delivered, as it was asked for: kept to try again.
    kept: Option<Errand>,
    /// The VRChats that run without a log of their own to read, since when; and why none can be read here.
    unlogged: HashMap<u32, Instant>,
    log_trouble: Option<LogTrouble>,
    /// On a Mac: Play was asked for while VRChat was not in Obelisk yet (its install, or Obelisk's own, was started
    /// from here); it is played once it is there, within [`PLAY_WHEN_READY_FOR`].
    play_when_ready: Option<Instant>,
    /// What is played then: the press last made, whole (none: VRChat's own start), and when it was made.
    queued: Option<(Errand, Instant)>,
    /// What the Mac's engine is made of is being installed again: how far, when known.
    repairing: Option<Option<u8>>,
    /// Starts under way, by profile (Home's Play and profile choice, Go there, an agent's): each claims its
    /// profile from before the start until a VRChat on it is seen, or [`PROFILE_HELD`] passed (REQUEST15 fix B4).
    starting: Vec<Claim>,
    claims_made: u64,
    /// VRChats whose profile is not known, since when (by process id), and a press on a profile told about them that a
    /// second press within [`CONFIRM_WITHIN`] confirms (REQUEST15 third pass, S4).
    unknown_since: HashMap<u32, Instant>,
    unknown_confirm: Option<(u32, Instant, Vec<u32>)>,
    /// The account's own profile changes no sooner than this ([`mine::CHANGE_EVERY`] apart).
    mine_next: Option<Instant>,
    /// How the list follows VRChat (batch 1129 B): when it was last known to be VRChat's own, the pipeline, the reads.
    following: Following,
}

/// How the list on show follows VRChat: what says it is current, what keeps it from being so ([`Behind`]).
#[derive(Default)]
struct Following {
    /// When the list on show was last known to be VRChat's own (Unix seconds): a full read, or a look with the pipeline up.
    live_at: Option<i64>,
    /// The pipeline's connection is up (its last word).
    pipeline_up: bool,
    /// Since when the pipeline is not up: opened and not connected yet, or dropped (none while up).
    pipeline_down: Option<Instant>,
    /// The words of the last read that failed, while reads fail; and whether it was VRChat's "too many requests" (whose
    /// own wait stands even when the pipeline comes back).
    failed: Option<String>,
    rate_limited: bool,
    /// The end of the last look, by both clocks: a gap far longer than the looks' pace is a computer that slept.
    looked: Option<(Instant, i64)>,
    /// What the page was last told (for the log: each change once).
    told: Option<Behind>,
}

impl Runtime {
    /// The worlds of places shown without a name, to ask for (VRChat's friend list names the instance only).
    fn wanted_worlds(&self, list: &LauncherState) -> Vec<String> {
        let mut ids = unnamed_worlds(list);
        ids.retain(|id| !self.worlds.contains_key(id));
        // Named from before this run, long ago: asked again, as each world was in every run.
        if !self.old_worlds.is_empty() {
            for id in places(list).map(|p| &p.world_id) {
                if self.old_worlds.contains(id) && !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
        ids.retain(|id| self.lookup_failed.get(id).is_none_or(|t| t.elapsed() > LOOKUP_AGAIN));
        ids
    }

    /// The decorations worn whose picture is to be asked for.
    fn wanted_pictures(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .worn
            .values()
            .flat_map(|d| [d.icon_frame.clone(), d.nameplate.clone()])
            .flatten()
            .filter(|id| !self.pictures.contains_key(id) && self.lookup_failed.get(id).is_none_or(|t| t.elapsed() > LOOKUP_AGAIN))
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }
}

/// A start's claim on a VRChat profile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Claim {
    pub profile: u32,
    pub mode: LaunchMode,
    pub at: Instant,
    pub id: u64,
    /// The person was told this start never showed: a press on its profile until then starts again.
    pub confirm_by: Option<Instant>,
}

impl Claim {
    fn holds(&self) -> bool {
        self.at.elapsed() < PROFILE_HELD
    }

    /// Still barring its profile to a start nobody pressed (an agent's): holding, or lapsed for less than
    /// [`PROFILE_LAPSED`]. A person is asked about it however old it is (see [`Controller::launcher_claim`]).
    fn kept(&self) -> bool {
        self.at.elapsed() < PROFILE_HELD + PROFILE_LAPSED
    }
}

/// An invite accepted here, until VRChat is told to hide it (the account got there) or its card comes back.
#[derive(Clone)]
struct Accepted {
    invite: Invite,
    at: Instant,
    /// The account whose invite it is: only its own session hides it, only its own list gets the card back.
    owner: String,
    /// Where the account was at the press: being there already is no proof of having arrived.
    from: Option<(String, String)>,
    /// Arrived; the hide failed this many times (it is tried again a minute later, at most [`HIDE_TRIES`] times).
    hide_failures: u32,
    hide_again: Option<Instant>,
    /// The account was seen somewhere else than `from` since the press: coming back to `from` is an arrival then.
    moved: bool,
}

const HIDE_TRIES: u32 = 5;
const HIDE_AGAIN: Duration = Duration::from_secs(60);

impl Default for Runtime {
    fn default() -> Self {
        Self {
            loaded_for: None,
            loaded_by: None,
            pipeline_by: None,
            loaded_at: None,
            failures: 0,
            retry_at: None,
            local_stamp: 0,
            favourite_groups: Vec::new(),
            cooldowns: Cooldowns::default(),
            pictures: HashMap::new(),
            worn: BTreeMap::new(),
            worlds: HashMap::new(),
            old_worlds: Default::default(),
            lookup_failed: HashMap::new(),
            profiles: HashMap::new(),
            dismissed: None,
            undo: None,
            pipeline: None,
            pipeline_client: None,
            accepted: Vec::new(),
            hiding: Vec::new(),
            profile_request: 0,
            epoch: 0,
            resync: Arc::new(AtomicBool::new(false)),
            game_checked: None,
            pending: None,
            arriving: None,
            kept: None,
            unlogged: HashMap::new(),
            log_trouble: None,
            play_when_ready: None,
            queued: None,
            repairing: None,
            starting: Vec::new(),
            claims_made: 0,
            mine_next: None,
            unknown_since: HashMap::new(),
            unknown_confirm: None,
            following: Following::default(),
        }
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Everything VRChat says, read once: friends (online pages then offline pages), the account, favourite groups and who
/// is in them, invites and boops waiting. Each call is paced by the client (one a second per kind).
pub fn read_signed_in(client: &ClientLock) -> Result<(LauncherState, Vec<(String, String)>, BTreeMap<String, Decorations>), Error> {
    let mut vrchat = Turns::new(client);
    let mut friends = BTreeMap::new();
    let mut worn = BTreeMap::new();
    let mut fields = PictureFields::default();
    let mut pages = Vec::new();
    for offline in [false, true] {
        for page in 0..50 {
            let items = vrchat.ask(Some("friends"), |c| c.friends_page(offline, page * 100))?;
            let n = items.len();
            pages.push((offline, items));
            if n < 100 {
                break;
            }
        }
    }
    let mut me_value = vrchat.ask(Some("auth"), Client::current_user_value)?;
    // Which section each friend is in, as the account itself says (VRCX's rule), over what their entry lets guess.
    let states = launcher_feed::friend_states(&me_value);
    for (offline, items) in &pages {
        for v in items {
            let mut v = std::borrow::Cow::Borrowed(v);
            if let Some(state) = v.get("id").and_then(serde_json::Value::as_str).and_then(|id| states.get(id)) {
                v.to_mut()["state"] = serde_json::Value::String((*state).into());
            }
            if let Some(f) = launcher_feed::friend(&v, !offline) {
                if !friends.contains_key(&f.id) {
                    fields.count(&f.id, &v);
                }
                worn.insert(f.id.clone(), launcher_feed::decorations(&v));
                friends.entry(f.id.clone()).or_insert(f);
            }
        }
    }
    crate::worlds::profile_pictures::note(&fields.line());
    me_value["state"] = serde_json::Value::String("online".into());
    let me = launcher_feed::friend(&me_value, false);
    let groups = launcher_feed::favourite_groups(&vrchat.ask(Some("favorites"), Client::favourite_groups_value)?);
    let members = launcher_feed::favourites(&Client::favourite_friends_value(&mut vrchat)?);
    // Notifications are a nicety: their failure leaves the list.
    let invites: Vec<_> = Client::notifications(&mut vrchat).unwrap_or_default().iter().filter_map(launcher_feed::invite).collect();
    let v2 = vrchat.ask(Some("notifications"), Client::notifications_v2).unwrap_or_default();
    let boops: Vec<_> = v2.iter().filter_map(launcher_feed::boop).collect();
    let mut group_announcements: Vec<_> = v2.iter().filter_map(launcher_feed::group_announcement).collect();
    group_announcements.sort_by_key(|a| std::cmp::Reverse(a.received_at));
    group_announcements.truncate(32);
    let boop_emojis = emojis::offered(me.as_ref().map(|m| m.id.as_str()));
    let mut state = LauncherState {
        source: Source::SignedIn { user_id: me.as_ref().map(|m| m.id.clone()).unwrap_or_default(), name: me.as_ref().map(|m| m.name.clone()).unwrap_or_default() },
        possible: Possible { live_status: true, invites: true, request_invite: true, boop: true, play: true },
        me,
        friends: friends.into_values().collect(),
        invites,
        boops,
        group_announcements,
        boop_emojis,
        ..LauncherState::default()
    };
    for f in &mut state.friends {
        f.favourite_groups = members.get(&f.id).cloned().unwrap_or_default();
    }
    let icons: HashMap<String, String> = state.friends.iter().map(|f| (f.id.clone(), f.look.icon.clone())).collect();
    for i in &mut state.invites {
        i.from_icon = icons.get(&i.from_id).cloned().unwrap_or_default();
    }
    for b in &mut state.boops {
        if b.from_icon.is_empty() {
            b.from_icon = icons.get(&b.from_id).cloned().unwrap_or_default();
        }
    }
    state.invites.sort_by_key(|i| std::cmp::Reverse(i.received_at));
    state.boops.sort_by_key(|b| std::cmp::Reverse(b.received_at));
    launcher_feed::regroup(&mut state, &groups);
    Ok((state, groups, worn))
}

/// Which field each person's picture came from in VRChat's friends list ([`launcher_feed::ICON_FIELDS`]), for the
/// pictures' log: counts, and digests of the ids of those with none (never a name or an address).
#[derive(Default)]
struct PictureFields {
    from: BTreeMap<&'static str, usize>,
    none: Vec<String>,
}

impl PictureFields {
    fn count(&mut self, id: &str, v: &serde_json::Value) {
        match launcher_feed::icon_field(v) {
            Some(field) => *self.from.entry(field).or_default() += 1,
            None => self.none.push(crate::worlds::profile_pictures::who(Some(id))),
        }
    }

    fn line(&self) -> String {
        let from: Vec<String> = self.from.iter().map(|(field, n)| format!("{field} {n}")).collect();
        let none: Vec<&str> = self.none.iter().take(40).map(String::as_str).collect();
        format!("friends list pictures from: {}; none {} {}", from.join(", "), self.none.len(), none.join(" ")) // i18n: not shown (a log line)
    }
}

/// A look this long after the last one (by either clock) follows a sleep of the computer (or a process that stood still): the
/// looks' own pace is two minutes at the most.
const SLEPT_AFTER: Duration = Duration::from_secs(4 * 60);
/// The pipeline down this long is said on the page, and the list is read in full every [`FULL_WHILE_DOWN`] until it is back.
const LIVE_GRACE: Duration = Duration::from_secs(2 * 60);
const FULL_WHILE_DOWN: Duration = Duration::from_secs(10 * 60);
/// The pipeline down this long missed messages: read the list again once it is back.
const MISSED_AFTER: Duration = Duration::from_secs(30);

/// Whether a look `gap` after the last one by the steady clock, `wall` seconds after it by the wall clock (which goes on
/// while a Mac sleeps, as Windows' steady clock does), follows a sleep.
fn slept(gap: Duration, wall: i64) -> bool {
    gap.max(Duration::from_secs(wall.max(0) as u64)) > SLEPT_AFTER
}

/// What a look knows of how a signed-in account's list follows VRChat.
#[derive(Clone, Debug, Default)]
struct Grounds {
    /// The VRChat session is not usable now: it waits for Orbiters' yes, or is being read back.
    waiting: bool,
    /// It waits for Orbiters, which did not answer (out of reach), or whose last yes is too old.
    orbiters: bool,
    /// The saved session is being read back and VRChat did not answer it.
    vrchat_unanswered: bool,
    /// The list was read in this run (not the one kept from before).
    read: bool,
    /// The words of the last failed read, while reads fail.
    failed: Option<String>,
    pipeline_up: bool,
    down_for: Option<Duration>,
}

/// Why the list does not follow VRChat now, or `None`. The pipeline's live updates make a list current even while full reads
/// fail; a list never read in this run is current only once read.
fn behind_why(g: &Grounds) -> Option<BehindWhy> {
    if g.orbiters {
        return Some(BehindWhy::Orbiters);
    }
    if g.vrchat_unanswered {
        return Some(BehindWhy::Vrchat(Error::Unavailable.to_string()));
    }
    if g.waiting {
        return Some(BehindWhy::Connecting);
    }
    if let Some(failed) = g.failed.as_ref().filter(|_| !g.pipeline_up || !g.read) {
        return Some(BehindWhy::Vrchat(failed.clone()));
    }
    if !g.read {
        return Some(BehindWhy::Connecting);
    }
    if !g.pipeline_up && g.down_for.is_some_and(|d| d > LIVE_GRACE) {
        return Some(BehindWhy::Live);
    }
    None
}

/// How long after the `failures`-th failed read in a row the next one is: 30 s doubling to 10 minutes, spread by
/// `random` over three quarters to five quarters of that, and never before VRChat's own "try again in".
fn retry_wait(failures: u32, e: &Error, random: u16) -> Duration {
    let base = RETRY_FIRST.saturating_mul(1 << failures.saturating_sub(1).min(10)).min(RETRY_LONGEST);
    let wait = base.mul_f64(0.75 + f64::from(random) / 131072.0);
    match e {
        Error::RateLimited(d) => wait.max(*d),
        _ => wait,
    }
}

fn random() -> u16 {
    let b = *uuid::Uuid::new_v4().as_bytes();
    u16::from_be_bytes([b[0], b[1]])
}

/// A token for one pipeline connection: only a session that is over stops the pipeline; anything else (no network, a
/// time-out, a 429, a 5xx) is tried again after the pipeline's wait.
fn pipeline_token(client: &ClientLock) -> Result<String, orbiters_core::pipeline::NoToken> {
    token_outcome(client.detached("pipeline_token", |_| Ok(()), |c| c.pipeline_token().map(|s| s.0)))
}

fn token_outcome(token: Result<String, Error>) -> Result<String, orbiters_core::pipeline::NoToken> {
    use orbiters_core::pipeline::NoToken;
    token.map_err(|e| match e {
        Error::Unauthorized | Error::Disabled => NoToken::Refused,
        _ => NoToken::Later,
    })
}

fn notice_or_changed(notice: Option<Notice>) -> Notice {
    notice.unwrap_or_else(changed_account)
}

fn changed_account() -> Notice {
    Notice::Error(tr("Your VRChat account changed: try again.").into())
}

/// Runs `send` on `client` only while it is still `account`'s session, under the one lock the send itself takes: a
/// sign-in that changed between the press and now never sends.
fn send_as<T>(client: &ClientLock, account: &str, send: impl FnOnce(&mut Client) -> Result<T, Error>) -> Result<T, Notice> {
    let mut mismatch = false;
    let res = client.detached(
        "launcher_send",
        |c| {
            if c.signed_in_user_id() != Some(account) {
                mismatch = true;
                return Err(Error::Unauthorized);
            }
            Ok(())
        },
        send,
    );
    if mismatch {
        return Err(changed_account());
    }
    res.map_err(|e| Notice::Error(error_text(&e)))
}

/// [`send_as`], admitted by `admit` once the client is checked (nothing leaves when it says no).
fn send_as_if<T>(client: &ClientLock, account: &str, admit: &dyn Fn() -> bool, send: impl FnOnce(&mut Client) -> Result<T, Error>) -> Result<T, Notice> {
    let mut mismatch = false;
    let res = client.detached(
        "launcher_send_if",
        |c| {
            if c.signed_in_user_id() != Some(account) || !admit() {
                mismatch = true;
                return Err(Error::Unauthorized);
            }
            Ok(())
        },
        send,
    );
    if mismatch {
        return Err(changed_account());
    }
    res.map_err(|e| Notice::Error(error_text(&e)))
}

/// The words for an action that could not be done (in the page's language).
pub fn error_text(e: &Error) -> String {
    e.to_string()
}

impl Controller {
    /// The signed-in VRChat session, when the feature and the session allow it, and whose it is.
    fn launcher_client(&self) -> Option<Session> {
        self.vrchat_session()
    }

    /// The live VRChat roster on this computer: on a Mac, Home's authenticated fresh engine player
    /// (verified against process birth by `MacMachine::roster`); on Windows/Linux, `snap.vrchat.runs`.
    pub(super) fn launcher_roster(&self, snap: &crate::state::Snapshot) -> Vec<crate::state::VrchatRunShown> {
        let machine = self.launcher_machine_now();
        machine.roster().unwrap_or_else(|| snap.vrchat.runs.clone())
    }

    /// The client, only when the list on show is this very account's: a press on a row read for another account (the
    /// sign-in changed, its new list is still being read) never sends from the new one.
    /// `expected` is the account the press was made on ([`Action::As`]); a press that names none sends nothing.
    pub(super) fn launcher_sender(&self, expected: Option<&str>) -> Result<Session, Notice> {
        let Some(session) = self.launcher_client() else {
            if self.view().vrchat_login.waiting {
                return Err(Notice::Error(tr("Your VRChat session waits for Orbiters to answer. Try again in a moment.").into()));
            }
            return Err(Notice::Error(tr("Sign in to VRChat in Settings to boop and ask for invites.").into()));
        };
        match (&self.view().launcher.source, expected) {
            (Source::SignedIn { user_id, .. }, Some(expected)) if *user_id == session.by.user && session.by.user == expected => Ok(session),
            _ => Err(changed_account()),
        }
    }

    pub(super) fn start_launcher(self: &Shared) {
        // On macOS, watch Obelisk's sessions folder with FSEvents so a game started by hand wakes the launcher
        // immediately instead of polling every GAME_EVERY (5 s) while idle.
        #[cfg(target_os = "macos")]
        let sessions_watched = {
            let machine = self.launcher_machine_now();
            if let Some(mac) = machine.as_mac() {
                let weak = Arc::downgrade(self);
                orbiters_core::folder_watch::watch_tree("obelisk-engine", vec![mac.library.join("Voile"), mac.tools.clone()], move || {
                    if let Some(ctl) = weak.upgrade() {
                        if let Some(mac) = ctl.launcher_machine_now().as_mac() {
                            *mac.host_options.locked() = None;
                        }
                        ctl.launcher.locked().game_checked = None;
                        ctl.rests.wake("launcher");
                    }
                });
            }
            let w = Arc::downgrade(self);
            let dir = self.launcher_machine_now().as_mac().map(|m| orbiters_core::obelisk::sessions_dir(m.library()));
            dir.is_some_and(|dir| {
                orbiters_core::folder_watch::watch("obelisk-sessions", vec![dir], move || {
                    if let Some(ctl) = w.upgrade() {
                        ctl.rests.wake("launcher");
                    }
                })
            })
        };
        #[cfg(not(target_os = "macos"))]
        let sessions_watched = false;
        // A VRChat account just signed in wakes it: its list is read at once, not at the next look (r21).
        self.schedule(
            super::scheduler::Lane::Io,
            "launcher",
            |s| {
                let login = &s.vrchat_login;
                (s.vrchat.running, s.vrchat.runs.len(), s.launcher.game.clone(), login.user.as_ref().map(|u| u.id.clone()), (login.revision, login.allowed, login.waiting, login.restoring))
            },
            move |ctl| {
                if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                    return super::scheduler::Step::Done;
                }
                ctl.launcher_tick();
                super::scheduler::Step::Wait(Some(ctl.launcher_rests(sessions_watched)))
            },
        );
    }

    /// How long until the next look: two seconds while an interface shows the list, a game runs or starts, or anything waits (a
    /// place to deliver, an accepted invite, a name or a picture to ask for); else until the list is read again, looked at now
    /// and then while signed in (the connection to VRChat may have come back), and at its own pace where the game is not seen in
    /// the process list (a Mac).
    fn launcher_rests(&self, sessions_watched: bool) -> Duration {
        const TURN: Duration = Duration::from_secs(2);
        const AT_REST: Duration = Duration::from_secs(30);
        let view = self.view();
        let game = view.vrchat.running || !view.vrchat.runs.is_empty() || matches!(view.launcher.game, Game::Starting(_) | Game::Running(_));
        let rt = self.launcher.locked();
        let waits = !rt.starting.is_empty() || !rt.accepted.is_empty() || !rt.hiding.is_empty() || rt.pending.is_some() || rt.kept.is_some() || rt.play_when_ready.is_some() || rt.repairing.is_some();
        let asks = rt.pipeline.is_some() && (!rt.wanted_worlds(&view.launcher).is_empty() || !rt.wanted_pictures().is_empty());
        let (signed_in, by_hand) = (view.vrchat_login.user.is_some() || view.vrchat_login.waiting, self.launcher_machine_now().by_hand());
        if game || waits || asks || view.vrchat.remote || self.shown() {
            return TURN;
        }
        let read = match rt.retry_at {
            Some(at) => at.saturating_duration_since(Instant::now()),
            None => super::rest::until(rt.loaded_at, if signed_in { FULL_EVERY } else { LOCAL_EVERY }),
        };
        let poll_game = by_hand && !sessions_watched;
        read.min(if poll_game { GAME_EVERY } else if signed_in { AT_REST } else { LOCAL_EVERY }).max(TURN)
    }

    /// One look: is the source still the one read, is a read due, is the game running; then what the page says of how the
    /// list follows VRChat. A look long after the last one (the computer slept) opens the pipeline again and reads the list.
    pub(super) fn launcher_tick(self: &Shared) {
        let woke = {
            let rt = self.launcher.locked();
            rt.following.looked.is_some_and(|(at, wall)| slept(at.elapsed(), now() - wall))
        };
        if woke {
            log_info!("friends list: a look after a sleep: the pipeline opened again and the list read in full"); // i18n: not shown (a log line)
        }
        self.service_accounts_tick();
        self.launcher_look(woke);
        self.launcher_follow();
        self.launcher.locked().following.looked = Some((Instant::now(), now()));
    }

    fn launcher_look(self: &Shared, woke: bool) {
        // The VRChat session waits for Orbiters (the environment or account just changed, Orbiters out of reach): the list
        // on show stays as it is, neither cleared nor replaced by the local copy, and nothing is read until it is back (r20).
        let session = self.launcher_client();
        let told = self.view().vrchat_login.user.as_ref().map(|u| u.id.clone());
        // Signed in, but the window is not told yet (the sign-in's own look comes first): its list would be nobody's.
        let untold = session.as_ref().is_some_and(|s| told.as_deref() != Some(s.by.user.as_str()));
        // A saved session being restored, the account's list last on show shown meanwhile (REQUEST28): it stays too.
        let restoring = session.is_none() && {
            let view = self.view();
            view.vrchat_login.restoring && view.launcher.kept.is_some()
        };
        if self.view().vrchat_login.waiting || untold || restoring {
            let (machine, check_game) = {
                let mut rt = self.launcher.locked();
                let check_game = rt.game_checked.is_none_or(|t| t.elapsed() > GAME_EVERY);
                if check_game {
                    rt.game_checked = Some(Instant::now());
                }
                (self.launcher_machine_now(), check_game)
            };
            if check_game {
                self.launcher_game(machine.as_ref());
            }
            return;
        }
        let account = session.as_ref().map(|s| s.by.user.clone());
        let by = session.as_ref().map(|s| s.by.clone());
        let client = session.map(|s| s.client);
        // What was kept of this account, when it is there for the first time in this run (or again after another).
        let seed = by.as_ref().filter(|by| {
            let rt = self.launcher.locked();
            rt.loaded_for.as_ref() != Some(&Some(by.user.clone())) || rt.loaded_by.as_ref().is_none_or(|b| !b.same(&by.stamp))
        }).and_then(|by| self.kept_seed(by));
        let mut kept_list = None;
        let reopen;
        let source_changed;
        let mut dropped = false;
        let mut forgotten = false;
        let following = account.as_deref().is_some_and(|u| self.vrchat_following(u));
        let (due, machine, check_game) = {
            let mut rt = self.launcher.locked();
            // Another account of VRChat's, or the same one for another Orbiters member (or at another time of theirs).
            let another = matches!((&rt.loaded_by, &by), (Some(a), Some(b)) if !a.same(&b.stamp));
            let changed = rt.loaded_for.as_ref() != Some(&account) || another;
            // The same account signed in again (a new grant, a new client): its old connection stops, a new one opens.
            let regranted = !changed && rt.pipeline.is_some() && !matches!((&rt.pipeline_client, &client), (Some(a), Some(b)) if Arc::ptr_eq(a, b));
            // After a sleep the connection may be dead without knowing it yet (nothing told it): a new one opens at once.
            if changed || regranted || woke {
                if let Some(stop) = rt.pipeline.take() {
                    stop.store(true, Ordering::Release);
                    rt.following.pipeline_up = false;
                    rt.following.pipeline_down.get_or_insert_with(Instant::now);
                }
                rt.pipeline_client = None;
                rt.pipeline_by = None;
            }
            // Its live updates come back with a new grant, also once they stopped on the old one's revocation (r20).
            let stopped = !changed && rt.pipeline.is_none() && rt.loaded_at.is_some() && account.is_some();
            reopen = (regranted || stopped) && client.is_some();
            if changed {
                rt.pictures.clear();
                rt.worn.clear();
            }
            if changed || regranted {
                rt.epoch += 1;
            }
            source_changed = changed && rt.loaded_for.is_some();
            if changed {
                rt.failures = 0;
                rt.retry_at = None;
                rt.following = Following { looked: rt.following.looked, ..Following::default() };
                // What one account was shown (or refused) is not another's: its caches, its accepted invites, its
                // destination waiting for a Mac's game.
                rt.worlds.clear();
                rt.lookup_failed.clear();
                rt.profiles.clear();
                rt.accepted.clear();
                dropped = rt.pending.take().is_some();
                forgotten = rt.kept.take().is_some() || dropped;
                // A cool-down taken by one account's press says nothing of another's.
                rt.cooldowns = Cooldowns::default();
                rt.old_worlds.clear();
                // Its own from before: names and pictures stay while its list is read again.
                if let Some(seed) = seed {
                    rt.worlds.extend(seed.worlds.into_iter().map(|(id, w)| (id, Some(w))));
                    rt.old_worlds.extend(seed.old_worlds);
                    rt.pictures.extend(seed.decorations.into_iter().map(|(id, p)| (id, Some(p))));
                    kept_list = seed.list;
                    let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
                    if let Some(list) = kept_list.as_mut() {
                        list.boops.retain(|b| !dismissed.has_boop(b));
                    }
                }
            }
            // While the live updates are down, the list is read in full more often (they are tried again meanwhile).
            let live_down = rt.following.pipeline_down.is_some_and(|t| t.elapsed() > LIVE_GRACE);
            let every = match account {
                Some(_) if live_down => FULL_WHILE_DOWN,
                // The event host does the periodic reads; this device reads again when the host says it missed messages.
                Some(_) if following => FOLLOWER_FULL_EVERY,
                Some(_) => FULL_EVERY,
                None => LOCAL_EVERY,
            };
            // The pipeline came back: a full read, but not more often than every few minutes (kept pending meanwhile).
            let resync = rt.resync.load(Ordering::Acquire) && rt.loaded_at.is_none_or(|t| t.elapsed() > RESYNC_AFTER);
            // Woken from a sleep: read now, unless VRChat itself asked to wait.
            // Stream V: no sign-in, and VRCX or VRCNext wrote since their copy was read (one look at their files' times).
            let wrote = account.is_none() && rt.retry_at.is_none() && rt.loaded_at.is_some_and(|t| t.elapsed() > LOCAL_SOON) && local_stamp() != rt.local_stamp;
            let due = changed
                || wrote
                || (woke && account.is_some() && !rt.following.rate_limited)
                || match rt.retry_at {
                    // After a failure only its own clock counts.
                    Some(at) => Instant::now() >= at,
                    None => resync || rt.loaded_at.is_none_or(|t| t.elapsed() > every),
                };
            if due {
                rt.resync.store(false, Ordering::Release);
            }
            let check_game = rt.game_checked.is_none_or(|t| t.elapsed() > GAME_EVERY);
            if check_game {
                rt.game_checked = Some(Instant::now());
            }
            (due, self.launcher_machine_now(), check_game)
        };
        if forgotten {
            self.joining_goes(None);
        }
        if dropped {
            self.launcher_say(changed_account());
        }
        if check_game {
            self.launcher_game(machine.as_ref());
        }
        if let (true, Some(client), Some(by)) = (reopen, &client, &by) {
            self.launcher_pipeline(client.clone(), by.clone());
        }
        // Another source: the previous account's list (friends, invites, notes, the open profile) is not shown to it,
        // not even while its own list is read or failing to be read.
        if source_changed {
            if !self.blank_launcher(|l| matches!(&l.source, Source::SignedIn { user_id, .. } if Some(user_id) != account.as_ref())) {
                self.forget_launcher(|l| l.profile = None);
            }
        }
        // Its list as it was last on show, until it is read again (REQUEST28).
        if let (Some(list), Some(by)) = (kept_list, &by) {
            self.publish_launcher(by, |l| {
                let shown = matches!(&l.source, Source::SignedIn { user_id, .. } if *user_id == by.user);
                if !shown {
                    *l = list;
                } else if l.kept.is_some() {
                    l.possible = list.possible;
                }
            });
        }
        if due {
            if self.view().launcher.friends.is_empty() {
                self.forget_launcher(|l| l.loading = true);
            }
            match (&client, &by) {
                (Some(client), Some(by)) => self.launcher_read_signed_in(client, by),
                _ => self.launcher_read_local(),
            }
        }
        self.launcher_settle_accepted(client.as_ref(), by.as_ref());
        if let (Some(client), Some(by)) = (&client, &by) {
            self.launcher_resolve_pictures(client, by);
            self.launcher_resolve_worlds(client, by);
        }
    }

    /// The names and pictures of the worlds friends are in (VRChat's friend list names the instance only): two a look,
    /// each kept for the session (the client keeps worlds a day too).
    fn launcher_resolve_worlds(&self, client: &Arc<ClientLock>, by: &By) {
        let wanted: Vec<String> = {
            let rt = self.launcher.locked();
            let mut ids = rt.wanted_worlds(&self.view().launcher);
            ids.truncate(2);
            ids
        };
        let mut found = Vec::new();
        let mut failed = Vec::new();
        for id in wanted {
            match client.detached("launcher_world", |_| Ok(()), |c| c.world(&id)) {
                Ok(w) => found.push((id, Some((w.name, if w.thumbnail_image_url.is_empty() { w.image_url } else { w.thumbnail_image_url })))),
                // Not shown to this account (private, deleted): asked no more.
                Err(Error::NotFound) => found.push((id, None)),
                Err(Error::RateLimited(_)) => break,
                // Passing (a time-out, VRChat unreachable): again later, not never.
                Err(_) => failed.push(id),
            }
        }
        let mut renamed = HashMap::new();
        let worlds = {
            let mut rt = self.launcher.locked();
            for (id, w) in &found {
                if rt.old_worlds.remove(id) && w.is_some() && rt.worlds.get(id) != Some(w) {
                    renamed.insert(id.clone(), w.clone());
                }
            }
            rt.worlds.extend(found);
            for id in failed {
                rt.lookup_failed.insert(id, Instant::now());
            }
            // Nothing known to write in (every unnamed world still unknown or not given): no copy, no publish. A world
            // already known is still written into a friend who just moved there.
            if renamed.is_empty() && !unnamed_worlds(&self.view().launcher).iter().any(|id| matches!(rt.worlds.get(id), Some(Some(_)))) {
                return;
            }
            rt.worlds.clone()
        };
        self.publish_launcher(by, |state| {
            if !renamed.is_empty() {
                rename_worlds(state, &renamed);
            }
            fill_worlds(state, &worlds)
        });
    }

    fn launcher_game(self: &Shared, machine: &dyn Machine) {
        let view = self.view();
        // A Mac runs its own VRChat through Obelisk whatever it follows on the network; where Obelisk is not, a Mac
        // that follows a VRChat elsewhere is not told to get it.
        let remote = view.vrchat.remote;
        let here = if machine.by_hand() { !(remote && machine.engine_missing()) } else { orbiters_core::osc::VRCHAT_RUNS_HERE && !remote };
        // The watchers list every VRChat every 3 s already: the processes are looked at here only when they see one, or
        // while a start is under way (a Mac's game is looked for by its own scan).
        // The claims as they are before this look at the processes: only these may be ended by what it sees.
        let observed: Vec<u64> = self.launcher.locked().starting.iter().map(|c| c.id).collect();
        let claimed = !observed.is_empty();
        let look = here && (machine.by_hand() || !view.vrchat.runs.is_empty() || view.vrchat.running || claimed || matches!(view.launcher.game, Game::Starting(_) | Game::Running(_)));
        let roster = machine.roster().unwrap_or_else(|| view.vrchat.runs.clone());
        let runs = if look { runs_with_profiles(machine, &roster) } else { Vec::new() };
        let claims = self.launcher_retire_claims(&observed, &runs);
        {
            let mut rt = self.launcher.locked();
            let unknown: Vec<u32> = runs.iter().filter(|r| r.2.is_none()).map(|r| r.0).collect();
            rt.unknown_since.retain(|pid, _| unknown.contains(pid));
            for pid in unknown {
                rt.unknown_since.entry(pid).or_insert_with(Instant::now);
            }
        }
        // The accounts seen on each profile are remembered, so the choice says whose each one is.
        let learned: Vec<(u32, String)> = roster
            .iter()
            // Only a profile its log confirmed: until then the roster's 0 means "not known".
            .filter(|r| r.profile_known)
            .filter_map(|r| r.account.clone().filter(|a| !a.is_empty()).map(|a| (r.profile, a)))
            .filter(|(p, a)| view.settings.launch.profiles.get(p) != Some(a) && *p <= orbiters_core::vrchat_launch::PROFILE_MAX)
            .collect();
        if !learned.is_empty() {
            self.update_settings(|s| s.launch.profiles.extend(learned));
        }
        let running: Vec<(u32, bool)> = runs.iter().map(|r| (r.0, r.1)).collect();
        let trouble = if here { machine.start_trouble() } else { None };
        let picture_lost = if here { machine.picture_lost() } else { None };
        let desktop_game = if here { machine.desktop_game(&running.iter().map(|(pid, _)| *pid).collect::<Vec<_>>()) } else { None };
        machine.set_mouse_and_camera(view.settings.orbit.mac_mouse_and_camera);
        let (camera, home_features) = if here { machine.camera(desktop_game) } else { (false, None) };
        orbiters_core::here::engine_gives_camera(camera);
        let repairing = self.launcher.locked().repairing;
        let engine_trouble = if here { machine.engine_problem() } else { None }.map(|p| orbiters_core::launcher::EngineTrouble { paths: p.paths, action: p.action, repairing: repairing.is_some(), percent: repairing.flatten() });
        // A start that failed after it was asked for (the game's own start, far from the press): said, and over.
        let failed = machine.start_failure();
        if let Some(words) = &failed {
            *self.launcher_started.locked() = None;
            let pending = self.launcher.locked().pending.take();
            if let Some(pending) = pending.filter(|pending| pending.proof) {
                self.launcher_join_failed(pending.errand, JoinFailure::Gone);
            }
            let notice = Notice::Error(tr!("VRChat could not be started: {reason}", reason = words));
            let asked = self.vrchat_now();
            self.launcher_notice(asked.as_ref(), notice.clone());
            let ctl = self.clone();
            std::thread::Builder::new().name("launcher-start-failed".into()).spawn(move || {
                std::thread::sleep(NOTICE_FOR);
                ctl.launcher_notice_over(asked.as_ref(), &notice);
            }).or_log("a thread could not be started");
        }
        let game = match running.first() {
            Some((_, desktop)) => Game::Running(if *desktop { LaunchMode::Desktop } else { LaunchMode::Vr }),
            None if !here => Game::NotRunning,
            None => match view.launcher.game {
                // Still starting for as long as the machine says so (the engine may download first).
                Game::Starting(mode) if failed.is_none() && machine.starting() => Game::Starting(mode),
                // A start just asked for is "starting" until VRChat shows up (or a minute passes).
                Game::Starting(mode) if failed.is_none() && self.launcher_started_recently() => Game::Starting(mode),
                _ if machine.engine_missing() => Game::NoEngine,
                _ if !machine.installed() => Game::NotInstalled,
                _ => Game::NotRunning,
            },
        };
        // The start asked for on a Mac came up: quit soon after (to play on another profile), it is not one still under way.
        // (Held by a press being decided right now, it is looked at again at the next look.)
        if matches!(game, Game::Running(_)) && machine.direct() {
            if let Some(mut started) = self.launcher_started.try_locked() {
                *started = None;
            }
        }
        // A Mac's one start is followed by its machine, not by the claims of the starts beside one another.
        let starting = match game {
            Game::Starting(mode) if machine.by_hand() => vec![(machine.newest_profile().unwrap_or(0), mode)],
            _ => claims,
        };
        // Where the game is started by hand in another app, no profile can be given to it.
        let profiles = if here && (!machine.by_hand() || machine.direct()) { game_profiles(&self.view().settings.launch.profiles, &runs, &roster, &starting) } else { Vec::new() };
        let several = self.launcher_several(machine, None);
        if here {
            self.launcher_look_for_logs(machine, &runs, &roster, several);
            self.launcher_go_pending(machine, &runs, &roster);
        }
        let log_trouble = self.launcher.locked().log_trouble.clone();
        // VRChat is in Obelisk now, and Play was asked for before it was: played at once (Obelisk comes to the front).
        let waited = match game {
            Game::NoEngine | Game::NotInstalled => None,
            _ => self.launcher.locked().play_when_ready.take(),
        };
        if let Some(since) = waited {
            // Used once, whole, whatever comes of it.
            let queued = self.launcher.locked().queued.take();
            let fresh = |at: &Instant| at.elapsed() < PLAY_WHEN_READY_FOR;
            if machine.by_hand() && matches!(game, Game::NotRunning) && fresh(&since) {
                let errand = match queued {
                    Some((errand, at)) if fresh(&at) => errand,
                    old => Errand::plain(LaunchMode::Desktop, old.and_then(|(errand, _)| errand.profile)),
                };
                let ctl = self.clone();
                std::thread::Builder::new().name("launcher-queued".into()).spawn(move || {
                    let notice = ctl.launcher_run(errand);
                    ctl.launcher_say(notice);
                }).or_log("a thread could not be started");
            } else if let Some((errand, _)) = queued.filter(|(errand, _)| errand.destination.is_some()) {
                // Its game did not come, or another is there: said, and nothing is started for it.
                self.launcher_join_failed(errand, JoinFailure::Elsewhere);
            }
        }
        // Published only when something changed (this runs every few seconds).
        self.publish_machine(|m| {
            let unresolved = runs.iter().filter(|r| r.2.is_none()).count() as u32;
            // A set-up that ended (VRChat is there to play) is no longer on show.
            if matches!(m.engine_setup, Some(EngineSetup::Checking | EngineSetup::Game { .. })) && !matches!(game, Game::NotInstalled | Game::NoEngine) {
                m.engine_setup = None;
            }
            m.several_profiles = several;
            m.log_trouble = log_trouble;
            m.picture_lost = picture_lost;
            m.desktop_game = desktop_game;
            m.camera = camera;
            m.home_features = home_features;
            m.engine_trouble = engine_trouble;
            m.unresolved = unresolved;
            m.start_trouble = trouble;
            m.profiles = profiles;
            // VRChat ended: the programs started with it that close with it are closed (batch 1216).
            if crate::vr_start::session_ended(&m.game, &game) {
                crate::vr_start::vrchat_ended();
            }
            m.game = game;
            m.play = here;
        });
    }

    fn launcher_started_recently(&self) -> bool {
        // A game the person starts by hand in Obelisk takes its sign-in, an update check and Easy Anti-Cheat first.
        let patience = if self.launcher_machine_now().by_hand() { MAC_STARTING_FOR } else { STARTING_FOR };
        self.launcher_started.locked().is_some_and(|t| t.elapsed() < patience)
    }

    /// Whether the logs of the VRChats that run are read, and why not where they have had the time (with one VRChat profile
    /// nothing goes by a log, and none is looked for).
    fn launcher_look_for_logs(&self, machine: &dyn Machine, runs: &[(u32, bool, Option<u32>)], roster: &[crate::state::VrchatRunShown], several: bool) {
        if !several {
            let mut rt = self.launcher.locked();
            rt.unlogged.clear();
            rt.log_trouble = None;
            return;
        }
        let unread: Vec<u32> = runs.iter().map(|run| run.0).filter(|pid| !roster.iter().any(|r| r.pid == *pid && r.logged)).collect();
        let late = {
            let mut rt = self.launcher.locked();
            rt.unlogged.retain(|pid, _| unread.contains(pid));
            for pid in &unread {
                rt.unlogged.entry(*pid).or_insert_with(Instant::now);
            }
            runs.len() == unread.len() && rt.unlogged.values().any(|since| since.elapsed() > LOG_WITHIN)
        };
        // Said of the games that run: with the last one it was said of, it is over.
        let trouble = late.then(|| machine.log_problem()).flatten();
        self.launcher.locked().log_trouble = trouble;
    }

    /// The destination that waits for a VRChat coming up: delivered once that one is up (as an invite to oneself, which VRChat
    /// shows once the person is in), or, for a private one where there are several profiles, once that very VRChat's own log
    /// proves its account; else Home says why not, and it is kept.
    fn launcher_go_pending(self: &Shared, machine: &dyn Machine, runs: &[(u32, bool, Option<u32>)], roster: &[crate::state::VrchatRunShown]) {
        self.launcher_arrivals(runs, roster);
        let newest = machine.newest_launch();
        let starting = machine.starting();
        let (waited, pending) = {
            let mut rt = self.launcher.locked();
            let trouble = rt.log_trouble.clone().filter(|_| rt.unlogged.values().any(|since| since.elapsed() > LOG_WITHIN));
            let Some(pending) = rt.pending.as_mut() else { return };
            let waited = pending.look(newest, runs, roster, starting, trouble.as_ref());
            let pending = pending.clone();
            if !matches!(waited, Waited::Wait(_)) {
                rt.pending = None;
            }
            (waited, pending)
        };
        // The VRChat it was proven for, or that came up for it: no other one takes it.
        let Pending { errand, proof, seen, .. } = pending;
        match waited {
            Waited::Wait(step) if proof => self.joining_goes(Some(step)),
            Waited::Wait(_) | Waited::Over => {}
            Waited::Failed(why) => self.launcher_join_failed(errand, why),
            Waited::Deliver => {
                let ctl = self.clone();
                let asked = self.vrchat_now();
                std::thread::Builder::new().name("launcher-pending".into()).spawn(move || {
                    // To the account it was asked for only (the pending one is dropped at an account change, and checked here).
                    let notice = ctl.launcher_deliver(&errand, seen.map(|(pid, _)| pid));
                    match &notice {
                        Notice::Error(words) if proof => ctl.launcher_join_failed(errand, JoinFailure::NotSent(words.clone())),
                        // Followed by its own log until it is there ([`Arriving`]), where it went by the link.
                        _ if proof && ctl.launcher_shows_arriving(&errand) => ctl.joining_goes(Some(JoinStep::Arriving)),
                        _ if proof => ctl.joining_goes(None),
                        _ => {}
                    }
                    ctl.launcher_notice(asked.as_ref(), notice.clone());
                    std::thread::sleep(NOTICE_FOR);
                    ctl.launcher_notice_over(asked.as_ref(), &notice);
                }).or_log("a thread could not be started");
            }
        }
    }

    /// VRChat was started without the private place of `errand`: it waits for that VRChat to prove its account. `before`: the
    /// VRChats that ran before that start.
    fn launcher_join_after(&self, machine: &dyn Machine, errand: Errand, before: Vec<u32>) {
        let world = errand.destination.as_ref().map(|place| place.world_name.clone()).unwrap_or_default();
        let by = errand.by();
        {
            let mut rt = self.launcher.locked();
            let profile = errand.profile.or(Some(0));
            rt.kept = None;
            rt.pending = Some(Pending { errand: Errand { profile, ..errand }, since: Instant::now(), proof: true, before, launch: machine.newest_launch().map(|(id, _)| id), seen: None });
        }
        // (Nothing to say to anyone else signed in by now, nor of the place before.)
        if !by.is_ok_and(|by| self.publish_joining(by.as_ref(), Joining { world, step: JoinStep::Starting })) {
            self.joining_goes(None);
        }
    }

    /// A place that was not delivered: Home says why, it is kept, and the card of the invite it is of comes back.
    fn launcher_join_failed(&self, errand: Errand, why: JoinFailure) {
        let world = errand.destination.as_ref().map(|place| place.world_name.clone()).unwrap_or_default();
        let by = errand.by();
        {
            let mut rt = self.launcher.locked();
            if let Some(accepted) = errand.invite.as_ref().and_then(|id| rt.accepted.iter_mut().find(|a| a.invite.id == *id)) {
                // (Given back as one that never got there: at the next look.)
                accepted.at = Instant::now().checked_sub(ARRIVE_WITHIN + Duration::from_secs(1)).unwrap_or(accepted.at);
            }
            rt.kept = Some(errand);
        }
        // (Nothing to say to anyone else signed in by now.)
        if !by.is_ok_and(|by| self.publish_joining(by.as_ref(), Joining { world, step: JoinStep::Failed(why) })) {
            self.joining_goes(None);
        }
    }

    /// Whether the game that runs on this Mac is positively another account's than `account` (each one's own log says so), where
    /// there are several profiles: the account's own invite to itself would reach no game here.
    fn launcher_game_is_anothers(&self, machine: &dyn Machine, account: Option<&str>) -> bool {
        let Some(account) = account.filter(|_| machine.by_hand() && self.launcher_several(machine, None)) else { return false };
        let roster = machine.roster_now().unwrap_or_default();
        let runs = machine.running();
        let anothers = |pid: u32| roster.iter().any(|r| r.pid == pid && r.account_id.as_deref().is_some_and(|id| id != account));
        !runs.is_empty() && runs.iter().all(|run| anothers(run.0))
    }

    /// The place of `errand` does not go to the game that runs, which is another account's: said, and kept for another try.
    fn launcher_not_this_game(&self, errand: Errand) -> Notice {
        // (One that waited for that game to say whose it is has its answer too.)
        let waited = {
            let mut rt = self.launcher.locked();
            let waits = rt.pending.as_ref().is_some_and(|pending| pending.proof);
            waits.then(|| rt.pending.take()).flatten()
        };
        if let Some(waited) = waited {
            self.launcher_join_failed(waited.errand, JoinFailure::OtherAccount);
        }
        self.launcher_join_failed(errand, JoinFailure::OtherAccount);
        Notice::Error(tr("VRChat is running as another account: switch accounts there, then press Try again.").into())
    }

    /// `place` went with a start made again: what waited for it, or kept it, is over.
    fn launcher_went_with_it(&self, place: &Place) {
        let over = {
            let mut rt = self.launcher.locked();
            let same = |errand: &Errand| errand.destination.as_ref().is_some_and(|d| (&d.world_id, &d.instance_id) == (&place.world_id, &place.instance_id));
            let waited = rt.pending.as_ref().is_some_and(|pending| pending.proof && same(&pending.errand));
            let kept = rt.kept.as_ref().is_some_and(same);
            if waited {
                rt.pending = None;
            }
            if kept {
                rt.kept = None;
            }
            waited || kept
        };
        if over {
            self.joining_goes(None);
        }
    }

    /// Go there's start for a private place that does not go with one, of the VRChat account `account`: on the default profile,
    /// the place after it.
    pub(super) fn launcher_start_there(self: &Shared, world: &str, instance: &str, bound: bool, account: &str) -> Result<(), String> {
        let Some(place) = launcher_feed::place(&format!("{world}:{instance}"), "") else { return Err(tr("VRChat does not know this world.").into()) };
        let mode = self.view().settings.launch.last_mode;
        match self.launcher_play_on(Errand { bound, asked: self.vrchat_now(), ..Errand::plain(mode, Some(0)).to(Some(place), Some(account)) }) {
            Notice::Error(words) => Err(words),
            _ => Ok(()),
        }
    }

    /// The place kept is given up.
    fn launcher_forget_joining(&self) {
        if self.launcher.locked().kept.take().is_some() {
            self.joining_goes(None);
        }
    }

    /// A press again for the place kept, whose VRChat is up (its profile's) or coming up: it waits for that one's proof; where it
    /// cannot be told whose that one is, the account's own invite to itself goes, which is nobody else's.
    fn launcher_join_running(&self, machine: &dyn Machine, errand: &Errand) -> Option<Notice> {
        let view = self.view();
        let roster = machine.roster().unwrap_or_else(|| view.vrchat.runs.clone());
        let runs = runs_with_profiles(machine, &roster);
        let on = errand.profile.unwrap_or(0);
        let unproven = matches!(view.launcher.joining.as_ref().map(|j| &j.step), Some(JoinStep::Failed(why)) if why.unproven());
        if unproven && runs.iter().any(|run| run.2.is_none_or(|profile| profile == on)) {
            if self.launcher_game_is_anothers(machine, errand.account.as_deref()) {
                return Some(self.launcher_not_this_game(errand.clone()));
            }
            let notice = errand.destination.as_ref().map(|place| self.launcher_invite_self(place, errand.account.as_deref()))?;
            if !matches!(notice, Notice::Error(_)) {
                self.launcher_forget_joining();
            }
            return Some(notice);
        }
        let run = runs.into_iter().find(|run| run.2 == Some(on))?;
        self.launcher_join_after(machine, errand.clone(), Vec::new());
        {
            let mut rt = self.launcher.locked();
            if let Some(pending) = rt.pending.as_mut() {
                // That very one, whoever started it: its own log says whose it is.
                pending.launch = None;
                pending.seen = Some((run.0, Instant::now()));
            }
        }
        self.joining_goes(Some(JoinStep::SigningIn));
        Some(Notice::Sent { to: errand.destination.as_ref().map(|p| p.world_id.clone()).unwrap_or_default(), action: SentKind::Join })
    }

    /// The place of `errand`, to the VRChat that runs: as an invite to oneself on a Mac, by its link elsewhere (or such an invite
    /// where the link cannot be given): to the process `to` alone, where one is named.
    fn launcher_deliver(&self, errand: &Errand, to: Option<u32>) -> Notice {
        let Some(place) = &errand.destination else { return no_longer_running() };
        let machine = self.launcher_machine_now();
        if machine.by_hand() {
            return self.launcher_invite_self(place, errand.account.as_deref());
        }
        let travel: Arc<dyn super::travel::Travel> = self.travel.locked().clone().unwrap_or_else(|| Arc::new(super::travel::Real));
        let agents = self.launcher_agents(machine.as_ref());
        let processes = travel.running();
        let chosen = super::travel::route(false, &processes, &agents, |p| travel.whose(p));
        if chosen == super::travel::Route::Start {
            return no_longer_running();
        }
        let roster = machine.roster_now().unwrap_or_else(|| self.view().vrchat.runs.clone());
        let went = self.launcher_hand(machine.as_ref(), travel.as_ref(), chosen, &processes, &agents, errand, to);
        match &went {
            Ok(super::travel::Went::Direct) => self.launcher_follow_arrival(errand, to.or_else(|| super::travel::the_persons(&processes, &agents, travel.as_ref())), Vec::new(), &roster, true),
            Ok(super::travel::Went::Invited(super::travel::Detour::InGame)) => self.launcher_follow_invite(errand, to.or_else(|| super::travel::the_persons(&processes, &agents, travel.as_ref())), &roster),
            Ok(super::travel::Went::Started) => self.launcher_follow_arrival(errand, None, processes.clone(), &roster, true),
            _ => {}
        }
        self.launcher_handed(errand, went)
    }

    /// Follows the place of `errand`, handed to the VRChat `pid` (or, `None`, gone with a start made beside `before`), until its
    /// log shows it there; `show`: Home says it is on its way meanwhile.
    pub(super) fn launcher_follow_arrival(&self, errand: &Errand, pid: Option<u32>, before: Vec<u32>, roster: &[crate::state::VrchatRunShown], show: bool) {
        if errand.destination.is_none() {
            return;
        }
        let arriving = Arriving { show, ..Arriving::new(errand.clone(), pid, before, roster) };
        self.launcher.locked().arriving = Some(arriving);
    }

    /// Whether the place of `errand`, just handed over, is followed by a log that is read: Home then says it is on its way.
    fn launcher_shows_arriving(&self, errand: &Errand) -> bool {
        let mut rt = self.launcher.locked();
        let Some(a) = rt.arriving.as_mut().filter(|a| a.errand == *errand && a.seen.read) else { return false };
        a.shown = true;
        true
    }

    /// Go there's place (Worlds, 3D worlds, events, the assistant, the overlay), handed to the person's VRChat or gone with a
    /// start: followed as Home's are ([`Arriving`]), and said on Home when it does not arrive.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn launcher_follow_go(&self, world: &str, instance: &str, bound: bool, account: &str, went: &super::travel::Went, processes: &[u32], agents: &super::travel::Agents, travel: &dyn super::travel::Travel, roster: &[crate::state::VrchatRunShown]) {
        let name = self.launcher.locked().worlds.get(world).cloned().flatten().map(|(name, _)| name).unwrap_or_default();
        let Some(place) = launcher_feed::place(&format!("{world}:{instance}"), &name) else { return };
        let errand = Errand { bound, asked: self.vrchat_now(), ..Errand::plain(self.view().settings.launch.last_mode, Some(0)).to(Some(place), Some(account)) };
        match went {
            super::travel::Went::Direct => self.launcher_follow_arrival(&errand, super::travel::the_persons(processes, agents, travel), Vec::new(), roster, true),
            super::travel::Went::Started => self.launcher_follow_arrival(&errand, None, processes.to_vec(), &[], true),
            super::travel::Went::Invited(super::travel::Detour::InGame) => self.launcher_follow_invite(&errand, super::travel::the_persons(processes, agents, travel), roster),
            super::travel::Went::Invited(_) => {}
        }
    }

    /// An invite to oneself sent for `errand` into the game that runs (owner's decision, 2026-12-03): Home says it waits for him to
    /// accept it in VRChat, until its log shows him there; else, after a while, that it was not accepted, with Send it again.
    fn launcher_follow_invite(&self, errand: &Errand, pid: Option<u32>, roster: &[crate::state::VrchatRunShown]) {
        if errand.destination.is_none() {
            return;
        }
        let mut arriving = Arriving { invited: true, ..Arriving::new(errand.clone(), pid, Vec::new(), roster) };
        let world = errand.destination.as_ref().map(|place| place.world_name.clone()).unwrap_or_default();
        arriving.shown = errand.by().is_ok_and(|by| self.publish_joining(by.as_ref(), Joining { world, step: JoinStep::AcceptInvite }));
        self.launcher.locked().arriving = Some(arriving);
    }

    /// The place handed over, as its VRChat's log says now: there (nothing more is said), handed again once where VRChat
    /// ignored it, or why it is not there, with Try again.
    fn launcher_arrivals(self: &Shared, runs: &[(u32, bool, Option<u32>)], roster: &[crate::state::VrchatRunShown]) {
        let (arrival, arriving) = {
            let mut rt = self.launcher.locked();
            let Some(arriving) = rt.arriving.as_mut() else { return };
            let arrival = arriving.look(runs, roster);
            let copy = arriving.clone();
            if !matches!(arrival, Arrival::Wait | Arrival::Again(_) | Arrival::Page) {
                rt.arriving = None;
            }
            (arrival, copy)
        };
        // What each kind of instance did by each route, for the owner's test of what a running VRChat does with a link (batch 1203).
        if !matches!(arrival, Arrival::Wait) {
            let kind = arriving.errand.destination.as_ref().map(|p| format!("{:?}", p.access)).unwrap_or_default();
            let route = if arriving.started { "a start carrying the link" } else { "the link into the running game" }; // i18n: not shown (a log line)
            log_info!("launch route: {kind} instance by {route}: {arrival:?} after {secs:.0} s", kind = kind, route = route, arrival = arrival, secs = arriving.since.elapsed().as_secs_f32()); // i18n: not shown (a log line)
        }
        let joining = self.view().launcher.joining.clone();
        let on_show = joining.as_ref().is_some_and(|j| matches!(j.step, JoinStep::Arriving | JoinStep::PressJoin | JoinStep::AcceptInvite));
        match arrival {
            Arrival::Wait => {
                let read = arriving.pid.is_some_and(|pid| roster.iter().any(|r| r.pid == pid && r.travels.read));
                if arriving.show && !arriving.shown && read {
                    let world = arriving.errand.destination.as_ref().map(|place| place.world_name.clone()).unwrap_or_default();
                    // "Joining…" until VRChat's log says what it did: joined, or opened the world's page (then: press Join).
                    if arriving.errand.by().is_ok_and(|by| self.publish_joining(by.as_ref(), Joining { world, step: JoinStep::Arriving })) {
                        if let Some(a) = self.launcher.locked().arriving.as_mut().filter(|a| a.errand == arriving.errand) {
                            a.shown = true;
                        }
                    }
                }
            }
            Arrival::There => {
                let mut rt = self.launcher.locked();
                if rt.kept.as_ref() == Some(&arriving.errand) {
                    rt.kept = None;
                }
                drop(rt);
                if on_show {
                    self.joining_goes(None);
                }
            }
            Arrival::Unknown => {
                if on_show {
                    self.joining_goes(None);
                }
            }
            Arrival::Page => {
                let world = arriving.errand.destination.as_ref().map(|place| place.world_name.clone()).unwrap_or_default();
                if arriving.errand.by().is_ok_and(|by| self.publish_joining(by.as_ref(), Joining { world, step: JoinStep::PressJoin })) {
                    if let Some(a) = self.launcher.locked().arriving.as_mut().filter(|a| a.errand == arriving.errand) {
                        a.shown = true;
                    }
                }
            }
            Arrival::Failed(why) => {
                log_info!("launcher: a place handed to VRChat did not arrive: {why:?}", why = why); // i18n: not shown (a log line)
                self.launcher_join_failed(arriving.errand, why);
            }
            Arrival::Again(pid) => {
                let ctl = self.clone();
                std::thread::Builder::new().name("launcher-again".into()).spawn(move || {
                    // Once more, now that VRChat is in a world: the very game it went to, and only while it may have it.
                    let machine = ctl.launcher_machine_now();
                    let travel: Arc<dyn super::travel::Travel> = ctl.travel.locked().clone().unwrap_or_else(|| Arc::new(super::travel::Real));
                    let agents = ctl.launcher_agents(machine.as_ref());
                    let processes = travel.running();
                    let went = ctl.launcher_hand(machine.as_ref(), travel.as_ref(), super::travel::Route::Pipe, &processes, &agents, &arriving.errand, Some(pid));
                    if went.is_err() {
                        ctl.launcher.locked().arriving = None;
                        ctl.launcher_join_failed(arriving.errand, JoinFailure::Ignored);
                    }
                }).or_log("a thread could not be started");
            }
        }
    }

    /// The VRChats agents run, and whether this computer uses several profiles, for [`super::travel`].
    pub(super) fn launcher_agents(&self, machine: &dyn Machine) -> super::travel::Agents {
        super::travel::Agents { main: self.sides.main_pid(), sides: self.sides.side_pids(), several: self.launcher_several(machine, None) }
    }

    /// The place of `errand` along the route `chosen`: how it went. Whoever takes the link is asked whose it is as it does, and
    /// whether it is the one named (`to`): never a private link of one account's to another's game.
    #[allow(clippy::too_many_arguments)]
    fn launcher_hand(&self, machine: &dyn Machine, travel: &dyn super::travel::Travel, chosen: super::travel::Route, processes: &[u32], agents: &super::travel::Agents, errand: &Errand, to: Option<u32>) -> Result<super::travel::Went, HandFailure> {
        let Some(place) = errand.destination.as_ref() else { return Err(HandFailure::Said(no_longer_running())) };
        let account = errand.account.as_deref();
        if errand.scoped() && !self.launcher_live(account) {
            return Err(HandFailure::Said(changed_account()));
        }
        let may = |pid: Option<u32>| (to.is_none() || pid == to) && self.launcher_may_hand(machine, pid, &place.instance_id, errand.bound, account);
        // A start is Home's Play in the errand's mode, with the default profile's Options (VRChat started beside the agents').
        let options = orbiters_core::vrchat_launch::arguments(errand.mode, &self.view().settings.launch, None);
        // Into a running VRChat a place that is not public goes as the account's own invite to itself, sent now (owner's decision,
        // 2026-12-03): he accepts it in VRChat. Where it cannot be sent, the link goes, and VRChat shows the world's page with Join.
        if chosen == super::travel::Route::Pipe && super::travel::invite_in_game(&place.instance_id) {
            if let Some(account) = account {
                if let Ok(session) = self.launcher_sender(Some(account)) {
                    match send_as(&session.client, account, |c| c.invite_self(&place.world_id, &place.instance_id)) {
                        Ok(()) => return Ok(super::travel::Went::Invited(super::travel::Detour::InGame)),
                        Err(_) => log_info!("launcher: the invite to oneself could not be sent: the link goes (VRChat's page)"), // i18n: not shown (a log line)
                    }
                }
            }
        }
        // Into a running VRChat, an instance that is not public goes with its short name, read now for the account it is for.
        let short = || self.launcher_short_name(account, place);
        super::travel::go_on(travel, chosen, processes, agents, &place.world_id, &place.instance_id, &short, &options, &may).map_err(HandFailure::Not)
    }

    /// The short name of `place` for the link into a running VRChat, read with `account`'s session (an instance that is not
    /// public: VRChat's own launch links and VRCX's carry it). `None` for a public one, or when it cannot be read: the bare link
    /// goes then, as it did, and the arrival check says if VRChat does not go there.
    fn launcher_short_name(&self, account: Option<&str>, place: &Place) -> Option<String> {
        if orbiters_core::vrchat_launch::is_public_instance(&place.instance_id) {
            return None;
        }
        let account = account?;
        let session = self.launcher_sender(Some(account)).ok()?;
        match send_as(&session.client, account, |c| c.instance_short_name(&place.world_id, &place.instance_id)) {
            Ok(short) => short,
            Err(_) => {
                log_info!("launcher: the instance's short name could not be read: the bare link goes"); // i18n: not shown (a log line)
                None
            }
        }
    }

    /// What is said of how it went; the account's own invite to itself is sent where that is the way (no start is held by then: it
    /// waits for VRChat).
    fn launcher_handed(&self, errand: &Errand, went: Result<super::travel::Went, HandFailure>) -> Notice {
        use super::travel::{GoFailure, Went};
        let Some(place) = errand.destination.clone() else { return no_longer_running() };
        let account = errand.account.as_deref();
        match went.map_err(|failure| match failure {
            HandFailure::Said(notice) => Err(notice),
            HandFailure::Not(failure) => Ok(failure),
        }) {
            Ok(Went::Direct | Went::Started | Went::Invited(_)) => Notice::Sent { to: place.world_id, action: SentKind::Join },
            Err(Err(notice)) => notice,
            Err(Ok(failure)) => match failure {
                GoFailure::Invite(why) => match (self.launcher_sender(account), account) {
                    (Ok(session), Some(account)) => match send_as(&session.client, account, |c| c.invite_self(&place.world_id, &place.instance_id)) {
                        Ok(()) => Notice::Sent { to: place.world_id, action: SentKind::Join },
                        Err(notice) => notice,
                    },
                    _ if self.launcher_client().is_some() => changed_account(),
                    // What its log's trouble is, where that is why.
                    _ if why == super::travel::Detour::Unidentified => match self.launcher_machine_now().log_problem() {
                        Some(trouble) => Notice::Error(crate::pages::launcher::destinations::log_words(&trouble)),
                        None => Notice::Error(tr("Sign in to VRChat in Settings so an invite to this instance can be sent to you.").into()),
                    },
                    _ => Notice::Error(tr("VRChat did not take the link. Sign in to VRChat in Settings so an invite can be sent instead.").into()),
                },
                GoFailure::AgentBusy => Notice::Error(tr("Only the assistant's VRChat is running. Close it first.").into()),
                GoFailure::Start(words) => Notice::Error(tr!("VRChat could not be started: {reason}", reason = words)),
                GoFailure::BadDestination => Notice::Error(tr("VRChat does not know this world.").into()),
            },
        }
    }

    /// An outcome nobody waits for, shown as an action's is.
    fn launcher_say(self: &Shared, notice: Notice) {
        let asked = self.vrchat_now();
        self.launcher_notice(asked.as_ref(), notice.clone());
        let ctl = self.clone();
        std::thread::Builder::new().name("launcher-said".into()).spawn(move || {
            std::thread::sleep(NOTICE_FOR);
            ctl.launcher_notice_over(asked.as_ref(), &notice);
        }).or_log("a thread could not be started");
    }

    /// Whether this computer uses several VRChat profiles: one other than the default one is on Home's choice, or runs or starts now
    /// (Home's or an agent's), the one a start is about to be made on (`starting`) among them. Nothing else says so. What runs is
    /// what its command line says and what its log does: one that says the default profile takes nothing from the other.
    pub(super) fn launcher_several(&self, machine: &dyn Machine, starting: Option<u32>) -> bool {
        let view = self.view();
        let roster = machine.roster().unwrap_or_else(|| view.vrchat.runs.clone());
        let mut now: Vec<u32> = machine.running_profiles().into_iter().filter_map(|run| run.2).chain(roster.iter().filter(|r| r.profile_known).map(|r| r.profile)).chain(starting).collect();
        {
            let rt = self.launcher.locked();
            now.extend(rt.starting.iter().filter(|claim| claim.holds()).map(|claim| claim.profile));
            now.extend(rt.pending.iter().filter_map(|pending| pending.errand.profile));
        }
        now.extend(self.sides.marks().into_iter().map(|mark| mark.profile));
        now.extend(machine.newest_profile().filter(|_| machine.starting()));
        now.extend(view.launcher.profiles.iter().filter(|p| p.starting.is_some()).map(|p| p.profile));
        orbiters_core::vrchat_launch::several(view.settings.launch.profiles.keys().copied(), now)
    }

    /// Takes `profile`, which does not run, off Home's choice: what is remembered of it goes (VRChat's own sign-in on it is
    /// VRChat's).
    fn launcher_forget_profile(self: &Shared, profile: u32) -> Option<Notice> {
        let machine = self.launcher_machine_now();
        {
            // No start is decided meanwhile: one just decided on this profile counts, and one decided after counts without it.
            let _started = self.launcher_started.locked();
            let shown = self.view().launcher.profiles.iter().any(|p| p.profile == profile && (p.running.is_some() || p.starting.is_some()));
            let roster = machine.roster().unwrap_or_else(|| self.view().vrchat.runs.clone());
            let starts = self.launcher_claimed(profile) || (machine.starting() && machine.newest_profile() == Some(profile));
            let runs = || runs_with_profiles(machine.as_ref(), &roster).iter().any(|run| run.2 == Some(profile));
            if shown || starts || runs() {
                return Some(Notice::Error(tr("VRChat is already running.").into()));
            }
            self.update_settings(|s| drop(s.launch.profiles.remove(&profile)));
        }
        // Home's choice as it is now.
        self.launcher_game(machine.as_ref());
        None
    }

    /// How the destination of `errand` goes to a VRChat about to be started on `profile`: the one rule.
    /// Owner's rule 1 (2026-12-03): a private place goes with the start, on whatever profile is chosen. Before the start, a profile
    /// whose last sign-in (its VRChat log, remembered on Home's profile choice) is another account than the one the place is for
    /// is said, with what to do, rather than starting a game that cannot enter it. Unknown: it starts.
    fn launcher_profile_mismatch(&self, errand: &Errand, profile: u32) -> Option<Notice> {
        if !errand.private() {
            return None;
        }
        let owner = errand.owner()?;
        let view = self.view();
        let me = view.vrchat_login.user.as_ref().filter(|u| u.id == owner)?;
        let known = view.settings.launch.profiles.get(&profile).map(|name| name.trim()).filter(|name| !name.is_empty())?;
        let mine = me.display_name.trim();
        (!mine.is_empty() && !known.eq_ignore_ascii_case(mine)).then(|| {
            Notice::Error(tr!(
                "VRChat's profile {profile} was last signed in as {other}, not {me}: this instance is {me}'s. Choose {me}'s profile, or a New · Public instance.",
                profile = profile,
                other = known,
                me = mine
            ))
        })
    }

    fn launcher_start_way(&self, machine: &dyn Machine, errand: &Errand, profile: u32) -> Way {
        orbiters_core::vrchat_launch::way(errand.private(), errand.owner(), To::Start { several: self.launcher_several(machine, Some(profile)) })
    }

    /// The account of the VRChat that runs as process `pid`: what its own log says at this moment, its command line and its log
    /// agreeing on its profile.
    fn launcher_account_of(&self, machine: &dyn Machine, pid: u32) -> Option<String> {
        let roster = machine.roster_now().unwrap_or_else(|| self.view().vrchat.runs.clone());
        let said = roster.iter().find(|r| r.pid == pid && r.profile_known)?;
        let (_, _, profile) = machine.running_profiles().into_iter().find(|run| run.0 == pid)?;
        said.account_id.clone().filter(|_| profile.is_none_or(|profile| profile == said.profile))
    }

    /// Whether the VRChat of process `pid` (`None`: one started on the default profile) may be handed the link of `instance`:
    /// the one rule, for a destination of the account `owner` (`bound`: whatever its instance is).
    pub(super) fn launcher_may_hand(&self, machine: &dyn Machine, pid: Option<u32>, instance: &str, bound: bool, owner: Option<&str>) -> bool {
        use orbiters_core::vrchat_launch::{is_public_instance, way};
        let private = bound || !is_public_instance(instance);
        let several = private && self.launcher_several(machine, pid.is_none().then_some(0));
        let game = pid.filter(|_| several).and_then(|pid| self.launcher_account_of(machine, pid));
        let to = match pid {
            Some(_) => To::Running { several, proven: game.as_deref() },
            None => To::Start { several },
        };
        way(private, owner, to) == Way::Direct
    }

    /// Whether `place` is an instance made here for a VRChat account: that one's alone, whatever its kind. `Err`: made for
    /// another than the one `account` pressed it as, where there are several profiles.
    /// (`starting`: the profile chosen for the start.)
    fn launcher_made(&self, place: &Place, account: Option<&str>, starting: Option<u32>) -> Result<bool, Notice> {
        match self.made_for(&place.world_id, &place.instance_id) {
            None => Ok(false),
            Some(owner) if account == Some(owner.as_str()) => Ok(true),
            Some(_) if self.launcher_several(self.launcher_machine_now().as_ref(), starting) => Err(made_for_another()),
            Some(_) => Ok(false),
        }
    }

    fn launcher_invite_self(&self, place: &Place, account: Option<&str>) -> Notice {
        // Only for the account the press was made on, while its list is on show (AN-2).
        match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => match send_as(&session.client, account, |c| c.invite_self(&place.world_id, &place.instance_id)) {
                Ok(()) => Notice::Sent { to: place.world_id.clone(), action: SentKind::Join },
                Err(notice) => notice,
            },
            _ if self.launcher_client().is_some() => changed_account(),
            _ => Notice::Error(tr("Sign in to VRChat in Settings so an invite to this instance can be sent to you.").into()),
        }
    }

    fn launcher_read_local(&self) {
        // What they had written before this read: a write during it is read again next time.
        self.launcher.locked().local_stamp = local_stamp();
        // (Tests never look at the person's own VRCX or VRCNext.)
        let read = if cfg!(test) { Ok(orbiters_core::launcher_local::nothing()) } else { orbiters_core::launcher_local::read_now() };
        let Ok(mut state) = read else {
            // Caught while VRCX / VRCNext write their copy: the list on show stays if it is a local copy; again in a few
            // seconds. A list read with a VRChat sign-in that is over goes at once (its private details with it).
            {
                let mut rt = self.launcher.locked();
                rt.loaded_for = Some(None);
                rt.retry_at = Some(Instant::now() + LOCAL_RETRY);
            }
            if self.blank_launcher(|l| matches!(l.source, Source::SignedIn { .. })) {
                self.forget_launcher(|l| l.loading = false);
            }
            return;
        };
        let groups: Vec<(String, String)> = state.groups.iter().filter(|g| g.kind == orbiters_core::launcher::GroupKind::Favourite).map(|g| (g.id.clone(), g.name.clone())).collect();
        {
            let mut rt = self.launcher.locked();
            // What was put away here stays away (the copy's files still list it).
            let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
            keep_away(&mut state, dismissed, true);
            rt.loaded_for = Some(None);
            rt.loaded_at = Some(Instant::now());
            rt.retry_at = None;
            rt.favourite_groups = groups;
        }
        self.publish_local_list(|shown| {
            // The account's own profile is read on its own (`launcher_mine`): kept for the same account only.
            if shown.source == state.source {
                state.mine = shown.mine.clone();
            }
            // An open profile stays only when the source is the same copy (never from a VRChat sign-in into a local one).
            let same_source = matches!((&shown.source, &state.source), (Source::Database { app: a, .. }, Source::Database { app: b, .. }) if a == b);
            state.profile = shown.profile.clone().filter(|p| same_source && state.friends.iter().any(|f| f.id == p.friend.id));
            state.notice = shown.notice.clone();
            *shown = state;
        });
    }

    fn launcher_read_signed_in(self: &Shared, client: &Arc<ClientLock>, by: &By) {
        let read = read_signed_in(client);
        // The sign-in (or the Orbiters member) changed while the pages were read: this read belongs to no one shown; the
        // next look starts again.
        if !self.launcher_client().is_some_and(|s| s.by.user == by.user && s.by.stamp.same(&by.stamp)) {
            return;
        }
        let account = Some(by.user.clone());
        match read {
            Ok((mut state, groups, worn)) => {
                let pipeline = {
                    let mut rt = self.launcher.locked();
                    rt.loaded_for = Some(account);
                    rt.loaded_by = Some(by.stamp.clone());
                    rt.loaded_at = Some(Instant::now());
                    rt.failures = 0;
                    rt.retry_at = None;
                    rt.following.live_at = Some(now());
                    rt.following.failed = None;
                    rt.following.rate_limited = false;
                    // What the pipeline missed while it was down is in this read.
                    rt.resync.store(false, Ordering::Release);
                    rt.favourite_groups = groups;
                    rt.worn = worn;
                    rt.cooldowns.mark(&mut state.friends, now());
                    // Accepted here and on the way: VRChat still lists them until the account arrives.
                    state.invites.retain(|i| !rt.accepted.iter().any(|a| a.invite.id == i.id));
                    let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
                    keep_away(&mut state, dismissed, false);
                    for f in &mut state.friends {
                        if let Some(d) = rt.worn.get(&f.id) {
                            apply_pictures(&rt.pictures, d, &mut f.look);
                        }
                    }
                    // The worlds named already keep their names: a full read does not blank them for a moment.
                    fill_worlds(&mut state, &rt.worlds);
                    rt.pipeline.is_none()
                };
                self.launcher_commit_read(by, state);
                if pipeline {
                    self.launcher_pipeline(client.clone(), by.clone());
                }
            }
            Err(e) => {
                {
                    // Tried for this account: the next try after a growing wait, never every two seconds.
                    let mut rt = self.launcher.locked();
                    rt.loaded_for = Some(account);
                    rt.loaded_by = Some(by.stamp.clone());
                    rt.failures += 1;
                    rt.retry_at = Some(Instant::now() + retry_wait(rt.failures, &e, random()));
                    rt.following.failed = Some(error_text(&e));
                    rt.following.rate_limited = matches!(e, Error::RateLimited(_));
                }
                let text = error_text(&e);
                // Said once per run of failures (an expired session, VRChat unreachable), not at every try again.
                if self.launcher.locked().failures == 1 && self.vrchat_now().is_some_and(|n| n.same(&by.stamp)) {
                    self.notify(super::NoticeKind::Error, text.clone());
                }
                if self.vrchat_now().is_some_and(|n| n.same(&by.stamp)) {
                    self.forget_launcher(|l| l.loading = false);
                }
                self.publish_notice(Some(&by.stamp), |_| Some(Some(Notice::Error(text))));
            }
        }
    }

    /// A full read's list into the state: published only when it differs from what is on show.
    pub(super) fn launcher_commit_read(self: &Shared, by: &By, mut state: LauncherState) {
        #[cfg(test)]
        self.test_point("commit");
        self.publish_launcher(by, |shown| {
            // The own profile, card lists and all, stays for the same account (it is read on its own, `launcher_mine`): a
            // scheduled read never erases them.
            let same_account = shown.source == state.source;
            if same_account {
                state.mine = shown.mine.clone();
            }
            // An open profile stays only when the list on show was this same account's, and the person is in it.
            state.profile = shown.profile.clone().filter(|p| same_account && (state.friends.iter().any(|f| f.id == p.friend.id) || state.me.as_ref().is_some_and(|m| m.id == p.friend.id)));
            state.notice = shown.notice.clone();
            state.loading = false;
            *shown = state;
        });
    }

    /// The worlds' names and pictures, and the decorations', known in this run ([`super::vrchat_kept`] keeps them).
    pub(super) fn launcher_lookups(&self) -> (HashMap<String, (String, String)>, HashMap<String, String>) {
        let rt = self.launcher.locked();
        let worlds = rt.worlds.iter().filter(|(id, _)| !rt.old_worlds.contains(*id)).filter_map(|(id, w)| Some((id.clone(), w.clone()?))).collect();
        (worlds, rt.pictures.iter().filter_map(|(id, p)| Some((id.clone(), p.clone()?))).collect())
    }

    /// The one pipeline connection, until the account changes (or the session ends).
    fn launcher_pipeline(self: &Shared, client: Arc<ClientLock>, by: By) {
        let stop = Arc::new(AtomicBool::new(false));
        let user = by.user.clone();
        {
            let mut rt = self.launcher.locked();
            rt.pipeline = Some(stop.clone());
            rt.pipeline_client = Some(client.clone());
            rt.pipeline_by = Some(by);
            // Down until it says it is up (since the drop, when it dropped before).
            rt.following.pipeline_up = false;
            rt.following.pipeline_down.get_or_insert_with(Instant::now);
        }
        // Another of the member's devices holds this account's events (sync 1130 S): its messages come over the direct link,
        // through this very stand-in, and no websocket is opened here.
        if self.vrchat_follows(&user, &stop) {
            return;
        }
        // Tests never open a websocket to VRChat.
        if cfg!(test) {
            return;
        }
        let weak = Arc::downgrade(self);
        let mine = stop.clone();
        let host_user = user.clone();
        let spawned = std::thread::Builder::new().name("vrchat-pipeline".into()).spawn(move || {
            let ended = orbiters_core::pipeline::run(
                &stop,
                || pipeline_token(&client),
                |message| {
                    // A message of an account (or a sign-in) that is no longer the one shown is not applied.
                    if let Some(ctl) = weak.upgrade() {
                        ctl.launcher_message_of(&stop, message);
                        // The member's other devices that follow this one's events get it too (sync 1130 S).
                        if !stop.load(Ordering::Acquire) {
                            ctl.vrchat_forward(&host_user, message);
                        }
                    }
                },
                |up| {
                    if let Some(ctl) = weak.upgrade() {
                        ctl.launcher_pipeline_says(&stop, up);
                    }
                },
            );
            if ended == orbiters_core::pipeline::Ended::Refused {
                if let Some(ctl) = weak.upgrade() {
                    let mut rt = ctl.launcher.locked();
                    if rt.pipeline.as_ref().is_some_and(|p| Arc::ptr_eq(p, &stop)) {
                        rt.pipeline = None;
                        rt.pipeline_client = None;
                        rt.following.pipeline_up = false;
                        rt.following.pipeline_down.get_or_insert_with(Instant::now);
                    }
                }
            }
        });
        if spawned.is_err() {
            let mut rt = self.launcher.locked();
            if rt.pipeline.as_ref().is_some_and(|p| Arc::ptr_eq(p, &mine)) {
                rt.pipeline = None;
                rt.pipeline_client = None;
            }
        }
    }

    /// The pipeline `from` is up, or down (only while it is still the launcher's). Up after it was down a while: what came
    /// meanwhile was missed, so the list is read in full (at once after failed reads: VRChat is reachable again, unless it
    /// asked to wait). The same path the pipeline's thread takes; tests call it for a made-up connection.
    pub(super) fn launcher_pipeline_says(&self, from: &Arc<AtomicBool>, up: bool) -> bool {
        let mut rt = self.launcher.locked();
        if !rt.pipeline.as_ref().is_some_and(|p| Arc::ptr_eq(p, from)) || from.load(Ordering::Acquire) {
            return false;
        }
        let was_down = rt.following.pipeline_down.map(|t| t.elapsed());
        rt.following.pipeline_up = up;
        // Whose events these are (each event says its account: S11).
        let whose = rt.pipeline_by.as_ref().map(|b| b.user.clone()).unwrap_or_default();
        if !up {
            rt.following.pipeline_down.get_or_insert_with(Instant::now);
            drop(rt);
            self.vrchat_forward_up(&whose, false, false);
            return true;
        }
        rt.following.pipeline_down = None;
        rt.following.live_at = Some(now());
        if was_down.is_some_and(|d| d > MISSED_AFTER) {
            rt.resync.store(true, Ordering::Release);
        }
        let read_now = rt.failures > 0 && !rt.following.rate_limited;
        if read_now {
            rt.retry_at = Some(Instant::now());
        }
        drop(rt);
        // Followers of this device's events hear it too, and read again what it missed (sync 1130 S).
        self.vrchat_forward_up(&whose, up, was_down.is_some_and(|d| d > MISSED_AFTER));
        if read_now || was_down.is_some_and(|d| d > MISSED_AFTER) {
            self.rests.wake("launcher");
        }
        true
    }

    /// Tests: the pipeline the next look would open for the session there is (sync 1130 S: the event host's stand-in when
    /// this device follows one).
    #[cfg(test)]
    pub(super) fn launcher_open_pipeline_for_tests(self: &Shared) {
        let session = self.vrchat_session().expect("signed in to VRChat");
        self.launcher_pipeline(session.client, session.by);
    }

    /// The event host's pipeline missed messages (sync 1130 S): this device, following it, reads the list again.
    /// Whether the live pipeline took it (sync 1130 S, round 6: a follower acknowledges a batch only once taken).
    pub(super) fn launcher_resync_from_host(&self, from: &Arc<AtomicBool>) -> bool {
        let rt = self.launcher.locked();
        if !rt.pipeline.as_ref().is_some_and(|p| Arc::ptr_eq(p, from)) || from.load(Ordering::Acquire) {
            return false;
        }
        rt.resync.store(true, Ordering::Release);
        drop(rt);
        self.rests.wake("launcher");
        true
    }

    /// Who holds this account's events changed (sync 1130 S): the pipeline there is stops, and the next look opens the right
    /// one (this device's own, or the host's stand-in).
    pub(super) fn launcher_events_moved(&self) {
        {
            let mut rt = self.launcher.locked();
            if let Some(stop) = rt.pipeline.take() {
                stop.store(true, Ordering::Release);
                rt.following.pipeline_up = false;
                rt.following.pipeline_down.get_or_insert_with(Instant::now);
            }
            rt.pipeline_client = None;
            rt.pipeline_by = None;
        }
        self.rests.wake("launcher");
    }

    /// What the page says of how the list follows VRChat: nothing while it does; else why not and since when.
    fn launcher_follow(&self) {
        let view = self.view();
        let user = match &view.launcher.source {
            Source::SignedIn { user_id, .. } => Some(user_id.clone()),
            _ => None,
        };
        let signed_in = user.is_some();
        let login = &view.vrchat_login;
        let session = self.vrchat_session().is_some();
        // The sign-in's own lock, never under the launcher's.
        let orbiters = login.waiting && self.vrchat_orbiters_unanswered();
        let vrchat_unanswered = !session && login.restoring && self.vrchat_restore_unanswered();
        let grounds = {
            let mut rt = self.launcher.locked();
            if rt.following.pipeline_up {
                rt.following.live_at = Some(now());
            }
            Grounds {
                waiting: login.waiting || (!session && login.restoring),
                orbiters,
                vrchat_unanswered,
                // Read in this run, for this very account (not the list kept from before).
                read: rt.loaded_at.is_some() && rt.loaded_for.as_ref() == Some(&user) && view.launcher.kept.is_none(),
                failed: rt.following.failed.clone(),
                pipeline_up: rt.following.pipeline_up,
                down_for: rt.following.pipeline_down.map(|t| t.elapsed()),
            }
        };
        let behind = signed_in.then(|| behind_why(&grounds)).flatten().map(|why| {
            let since = view.launcher.kept.or(self.launcher.locked().following.live_at);
            Behind { since, why }
        });
        {
            let mut rt = self.launcher.locked();
            if rt.following.told != behind {
                let why = match behind.as_ref().map(|b| &b.why) {
                    None => "following VRChat",                         // i18n: not shown (a log line)
                    Some(BehindWhy::Connecting) => "connecting",        // i18n: not shown (a log line)
                    Some(BehindWhy::Orbiters) => "waiting for Orbiters", // i18n: not shown (a log line)
                    Some(BehindWhy::Vrchat(_)) => "VRChat not answering", // i18n: not shown (a log line)
                    Some(BehindWhy::Live) => "live updates down",       // i18n: not shown (a log line)
                };
                log_info!("friends list: {why}", why = why); // i18n: not shown (a log line)
                rt.following.told = behind.clone();
            }
        }
        if view.launcher.behind != behind {
            self.forget_launcher(|l| l.behind = behind.filter(|_| matches!(l.source, Source::SignedIn { .. })));
        }
    }

    /// One message of the pipeline `from`: applied only while it is still the launcher's pipeline (an old connection
    /// of an account, or of a sign-in, that was replaced never writes into the list on show).
    /// Whether the live pipeline took it (sync 1130 S, round 6: a follower acknowledges a batch only once taken).
    pub(super) fn launcher_message_of(&self, from: &Arc<AtomicBool>, message: &str) -> bool {
        self.launcher_apply(Some(from), message)
    }

    /// One pipeline message applied to the list.
    #[cfg(test)]
    pub(super) fn launcher_message(&self, message: &str) {
        let _ = self.launcher_apply(None, message);
    }

    /// Applies `message`; with `from`, only while that is still the launcher's pipeline. The check and the write happen
    /// under the launcher's lock held throughout, so a pipeline replaced meanwhile (another account, a new sign-in)
    /// cannot write into the new list between the two.
    fn launcher_apply(&self, from: Option<&Arc<AtomicBool>>, message: &str) -> bool {
        let mut rt = self.launcher.locked();
        if let Some(from) = from {
            if !rt.pipeline.as_ref().is_some_and(|p| Arc::ptr_eq(p, from)) || from.load(Ordering::Acquire) {
                return false;
            }
        }
        // Whose connection it came on.
        let by = match (from, &rt.pipeline_by) {
            (Some(_), Some(by)) => by.clone(),
            // Tests hand a message in for the session there is.
            (None, _) => match self.vrchat_session() {
                Some(session) => session.by,
                None => return false,
            },
            _ => return false,
        };
        let dismissed = rt.dismissed.get_or_insert_with(load_dismissed).clone();
        // A clear or hide from VRChat (another device) also ends an accepted invite waiting here: its card never comes
        // back. Seen by applying the message to the accepted ones alone.
        if !rt.accepted.is_empty() {
            let mut probe = LauncherState { invites: rt.accepted.iter().map(|a| a.invite.clone()).collect(), ..LauncherState::default() };
            launcher_feed::apply(&mut probe, &[], message, now());
            let left: Vec<String> = probe.invites.iter().map(|i| i.id.clone()).collect();
            rt.accepted.retain(|a| left.contains(&a.invite.id));
        }
        let accepted: Vec<String> = rt.accepted.iter().map(|a| a.invite.id.clone()).chain(rt.hiding.iter().cloned()).collect();
        let groups = rt.favourite_groups.clone();
        let mut applied = None;
        self.publish_launcher(&by, |state| {
            let a = launcher_feed::apply(state, &groups, message, now());
            state.boops.retain(|b| !dismissed.has_boop(b));
            // An invite accepted here and on the way does not come back with a repeated notification.
            state.invites.retain(|i| !accepted.contains(&i.id));
            applied = Some(a);
        });
        for (id, d) in applied.unwrap_or_default().decorations {
            rt.worn.insert(id, d);
        }
        // Someone moved to a world to name, or wears what has no picture yet.
        if !unnamed_worlds(&self.view().launcher).is_empty() || !rt.wanted_pictures().is_empty() {
            self.rests.wake("launcher");
        }
        true
    }

    /// Decorations' pictures, a few per look (each one a call, paced), then written into the friends that wear them.
    fn launcher_resolve_pictures(&self, client: &Arc<ClientLock>, by: &By) {
        let wanted: Vec<String> = {
            let mut ids = self.launcher.locked().wanted_pictures();
            ids.truncate(3);
            ids
        };
        if wanted.is_empty() {
            return;
        }
        let mut found = Vec::new();
        let mut failed = Vec::new();
        for id in wanted {
            match client.detached("launcher_picture", |_| Ok(()), |c| c.inventory_template_picture(&id)) {
                Ok(p) => found.push((id, Some(p))),
                Err(Error::NotFound | Error::InvalidResponse) => found.push((id, None)),
                Err(Error::RateLimited(_)) => break,
                Err(_) => failed.push(id),
            }
        }
        let (pictures, worn) = {
            let mut rt = self.launcher.locked();
            rt.pictures.extend(found);
            for id in failed {
                rt.lookup_failed.insert(id, Instant::now());
            }
            (rt.pictures.clone(), rt.worn.clone())
        };
        self.publish_launcher(by, |state| {
            for f in &mut state.friends {
                if let Some(d) = worn.get(&f.id) {
                    apply_pictures(&pictures, d, &mut f.look);
                }
            }
        });
    }

    /// What Home sends. Runs on its own thread; the outcome shows in `launcher.notice` for a few seconds, and an action
    /// that could not be done is said in the app's toast too.
    pub fn launcher_action(self: &Shared, action: Action) {
        let ctl = self.clone();
        // Its outcome is said to the member who asked for it.
        let asked = self.vrchat_now();
        // What it changes for the member's other devices goes under the Orbiters sign-in of the press (My devices, VERIFY5 B1).
        let stamp = self.devices_stamp();
        std::thread::Builder::new().name("launcher-action".into()).spawn(move || {
            let Some(notice) = ctl.launcher_do_as(action, stamp) else { return };
            ctl.launcher_notice(asked.as_ref(), notice.clone());
            std::thread::sleep(NOTICE_FOR);
            ctl.launcher_notice_over(asked.as_ref(), &notice);
        }).or_log("a thread could not be started");
    }

    /// An action's outcome, for the member who `asked` for it: into the state, and when it failed, into the toast as well.
    pub(super) fn launcher_notice(&self, asked: Option<&Stamp>, notice: Notice) {
        let still = match (asked, self.vrchat_now()) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same(&b),
            _ => false,
        };
        if let (true, Notice::Error(text) | Notice::Failed { text, .. }) = (still, &notice) {
            self.notify(super::NoticeKind::Error, text.clone());
        }
        self.publish_notice(asked, |_| Some(Some(notice)));
    }

    /// The outcome's time is over: gone from the state, unless another action's replaced it.
    pub(super) fn launcher_notice_over(&self, asked: Option<&Stamp>, notice: &Notice) {
        self.publish_notice(asked, |shown| (shown == Some(notice)).then_some(None));
    }

    pub(super) fn launcher_do(self: &Shared, action: Action) -> Option<Notice> {
        let stamp = self.devices_stamp();
        self.launcher_do_as(action, stamp)
    }

    /// [`Self::launcher_do`] with the My devices stamp taken at the press.
    pub(super) fn launcher_do_as(self: &Shared, action: Action, stamp: Option<super::devices::DevicesStamp>) -> Option<Notice> {
        // The account the press was made on (the page names it); none, or one bound twice: nothing is sent for it.
        let (account, action) = match action {
            Action::As { account, action } if !matches!(*action, Action::As { .. }) => (Some(account), *action),
            Action::As { .. } => return Some(changed_account()),
            action => (None, action),
        };
        let account = account.as_deref();
        match action {
            Action::Play { mode, destination } => {
                let bound = match destination.as_ref().map(|place| self.launcher_made(place, account, None)).transpose() {
                    Ok(bound) => bound.unwrap_or(false),
                    Err(refused) => return Some(refused),
                };
                Some(self.launcher_run(Errand { bound, ..Errand::plain(mode, None).to(destination, account) }))
            }
            Action::PlayOn { mode, profile } => Some(self.launcher_run(Errand::plain(mode, Some(profile)))),
            // Home's Where (REQUEST20 2): the chosen profile, right into the chosen instance.
            Action::PlayAt { mode, profile, destination } => {
                let bound = match self.launcher_made(&destination, account, Some(profile)) {
                    Ok(bound) => bound,
                    Err(refused) => return Some(refused),
                };
                Some(self.launcher_run(Errand { bound, ..Errand::plain(mode, Some(profile)).to(Some(destination), account) }))
            }
            Action::JoinRunning { mode, destination } => {
                let bound = match self.launcher_made(&destination, account, None) {
                    Ok(bound) => bound,
                    Err(refused) => return Some(refused),
                };
                Some(self.launcher_run(Errand { bound, running_only: true, ..Errand::plain(mode, None).to(Some(destination), account) }))
            }
            // The account's own profile: REQUEST15 7b.
            Action::EditProfile(edit) => self.launcher_edit_mine(edit, account),
            Action::ListPictures(kind) => {
                self.launcher_list_pictures(kind, account);
                None
            }
            Action::AccountEmojis => {
                self.launcher_account_emojis(account);
                None
            }
            Action::ReadMine => {
                if let Ok(session) = self.launcher_sender(account) {
                    self.launcher_read_mine(&session);
                }
                None
            }
            Action::AcceptInvite { invite, mode } => Some(self.launcher_accept(&invite, Errand::plain(mode, None), account, stamp)),
            Action::AcceptInviteOn { invite, mode, profile } => Some(self.launcher_accept(&invite, Errand::plain(mode, Some(profile)), account, stamp)),
            Action::AcceptInviteRunning { invite, mode } => Some(self.launcher_accept(&invite, Errand { running_only: true, ..Errand::plain(mode, None) }, account, stamp)),
            Action::Dismiss { id } => {
                self.launcher_dismiss(&id, account, stamp);
                None
            }
            Action::DismissBoops { ids } => {
                self.launcher_dismiss_boops(&ids, account, stamp);
                None
            }
            Action::UndoDismiss { ids } => {
                self.launcher_undo_dismiss(&ids);
                None
            }
            Action::RequestInvite { to } => Some(self.launcher_send(false, &to, None, account)),
            Action::Boop { to, emoji } => Some(self.launcher_send(true, &to, emoji.as_deref(), account)),
            // Social (batch 1201 D): an invite into the instance the account is in, a request with its message.
            Action::Invite { to, message } => Some(self.launcher_invite_with(&to, true, message.as_deref(), None, account)),
            Action::RequestInviteSaying { to, message } => Some(self.launcher_invite_with(&to, false, Some(&message), None, account)),
            // Round 3: with a picture (VRChat Plus), read and made ready here on this press only.
            Action::InviteWithPicture { to, invite, message, picture } => Some(self.launcher_invite_with(&to, invite, message.as_deref(), Some(&picture), account)),
            Action::As { .. } => Some(changed_account()),
            Action::OpenProfile { id } => {
                self.launcher_profile(&id, account);
                None
            }
            Action::JoinAgain => {
                let kept = self.launcher.locked().kept.clone()?;
                let errand = Errand { again: true, running_only: false, ..kept };
                // Its card is back: accepted as from there.
                let back = errand.invite.clone().filter(|id| self.view().launcher.invites.iter().any(|i| i.id == *id));
                Some(match (back, errand.account.clone()) {
                    (Some(invite), Some(account)) => self.launcher_accept(&invite, errand, Some(&account), stamp),
                    _ => self.launcher_run(errand),
                })
            }
            Action::ForgetJoining => {
                {
                    let mut rt = self.launcher.locked();
                    rt.kept = None;
                    rt.arriving = None;
                    rt.pending = rt.pending.take().filter(|pending| !pending.proof);
                }
                self.joining_goes(None);
                None
            }
            Action::ForgetProfile { profile } => (profile != 0).then(|| self.launcher_forget_profile(profile)).flatten(),
            Action::OpenEngine => {
                let machine = self.launcher_machine_now();
                // Opened to download VRChat in it: the game is played once it is there.
                if machine.by_hand() && !machine.engine_missing() && !machine.installed() {
                    let mut rt = self.launcher.locked();
                    rt.play_when_ready = Some(Instant::now());
                    rt.queued = None;
                }
                machine.open_engine().err().map(Notice::Error)
            }
            Action::InstallEngine { profile } => match orbiters_core::vrchat_launch::main_profile(u64::from(profile)) {
                Some(profile) => self.launcher_install_engine(profile),
                None => Some(Notice::Error(tr("VRChat does not know this profile.").into())),
            },
            Action::RestartLostGame { session } => {
                let machine = self.launcher_machine_now();
                // The session the press was made on, never whichever lost its picture since.
                if machine.picture_lost().as_deref() != Some(session.as_str()) {
                    return Some(Notice::Error(tr("VRChat draws again, or is no longer the one Home started: nothing was done.").into()));
                }
                self.addon_yields_start();
                let ctl = self.clone();
                let asked = self.vrchat_now();
                std::thread::Builder::new().name("launcher-restart-lost".into()).spawn(move || {
                    // Its account is the one signed in; its place goes with the start or is delivered after it, by the profiles there
                    // are now, however it went the first time.
                    let (after, with_it) = (Mutex::new(None), Mutex::new(None));
                    let may = |launch: &HomeLaunch| {
                        if launch.account.as_deref().is_some_and(|account| !ctl.launcher_live(Some(account))) {
                            return Err(tr("The account VRChat was started with is no longer the one signed in: press Play to start it on this one.").to_string());
                        }
                        *after.locked() = None;
                        *with_it.locked() = None;
                        let Some(place) = launch.place() else { return Ok(launch.args.clone()) };
                        let profile = orbiters_core::vrchat_launch::profile_of(&launch.args);
                        let errand = Errand { bound: launch.bound, asked: asked.clone(), ..Errand::plain(LaunchMode::Desktop, Some(profile)).to(Some(place.clone()), launch.account.as_deref()) };
                        let mut args = launch.without_place();
                        match ctl.launcher_start_way(machine.as_ref(), &errand, profile) {
                            Way::Direct => {
                                args.push(orbiters_core::vrchat_launch::link(&place.world_id, &place.instance_id));
                                *with_it.locked() = Some(place);
                                Ok(args)
                            }
                            Way::AfterProof => {
                                *after.locked() = Some(errand);
                                Ok(args)
                            }
                            _ => Err(tr("This place is private: sign in to VRChat in Settings to go there.").to_string()),
                        }
                    };
                    match machine.restart_lost(&session, &may) {
                        Ok(()) => {
                            if let Some(errand) = after.locked().take() {
                                ctl.launcher_join_after(machine.as_ref(), errand, Vec::new());
                            }
                            if let Some(place) = with_it.locked().take() {
                                ctl.launcher_went_with_it(&place);
                            }
                            *ctl.launcher_started.locked() = Some(Instant::now());
                            let profile = machine.newest_profile().unwrap_or(0);
                            ctl.publish_machine(|m| starting_on(m, profile, LaunchMode::Desktop));
                            ctl.notify(super::NoticeKind::Success, tr("VRChat is starting again.").to_string());
                        }
                        Err(why) => ctl.launcher_notice(asked.as_ref(), Notice::Error(why)),
                    }
                    ctl.launcher_game(machine.as_ref());
                }).or_log("a thread could not be started");
                None
            }
            Action::RepairEngine => {
                let machine = self.launcher_machine_now();
                {
                    let mut rt = self.launcher.locked();
                    if rt.repairing.is_some() || machine.engine_problem().is_none() {
                        return None;
                    }
                    rt.repairing = Some(None);
                }
                self.launcher_game(machine.as_ref());
                let ctl = self.clone();
                let asked = self.vrchat_now();
                std::thread::Builder::new().name("launcher-repair-engine".into()).spawn(move || {
                    let step = |percent: Option<u8>| {
                        ctl.launcher.locked().repairing = Some(percent);
                        ctl.publish_machine(|m| {
                            if let Some(t) = &mut m.engine_trouble {
                                t.percent = percent;
                            }
                        });
                    };
                    let done = machine.repair_engine(&step, &ctl.quitting);
                    ctl.launcher.locked().repairing = None;
                    ctl.launcher_game(machine.as_ref());
                    match done {
                        Ok(()) => ctl.notify(super::NoticeKind::Success, tr("What runs VRChat was repaired: press Play.").to_string()),
                        Err(why) => ctl.launcher_notice(asked.as_ref(), Notice::Error(why)),
                    }
                }).or_log("a thread could not be started");
                None
            }
            Action::SetAsideRecord { file } => {
                let machine = self.launcher_machine_now();
                match machine.set_aside(&file) {
                    Ok(aside) => {
                        self.notify(super::NoticeKind::Success, tr!("The damaged record was set aside: {path}", path = aside));
                        // Home shows the records as they are now.
                        self.launcher_game(machine.as_ref());
                        None
                    }
                    Err(why) => Some(Notice::Error(why)),
                }
            }
            Action::CloseProfile => {
                self.forget_launcher(|l| l.profile = None);
                None
            }
            Action::Refresh => {
                {
                    let mut rt = self.launcher.locked();
                    rt.loaded_at = None;
                    rt.retry_at = None;
                }
                // A list that waits for Orbiters or for VRChat to answer the saved session: those are asked again now too.
                self.vrchat_try_again();
                self.rests.wake("launcher");
                None
            }
        }
    }

    /// Accepts the invite `invite` of the list of `account` and plays it as `errand` says (its mode, its profile). One accept per
    /// invite, reserved before anything starts; the card goes at once and VRChat hides the invite once the account got there
    /// ([`Self::launcher_settle_accepted`]).
    fn launcher_accept(self: &Shared, invite: &str, errand: Errand, account: Option<&str>, stamp: Option<super::devices::DevicesStamp>) -> Notice {
        // Stream V round 2: an invite VRCX or VRCNext recorded, with no session here: VRChat's own link to its instance (no
        // session needed), and put away here (VRChat's copy of it is hidden by whoever has a session).
        if let Some(owner) = account.filter(|a| self.vrchat_signed_in_now().is_none() && self.launcher_copy_of(a)) {
            let found = self.view().launcher.invites.iter().find(|i| i.id == invite).cloned();
            let Some(found) = found.filter(|i| i.place.is_some()) else { return Notice::Error(tr("This invite is no longer here.").into()) };
            let notice = self.launcher_run(Errand { bound: true, ..errand.to(found.place.clone(), Some(owner)) });
            if !matches!(notice, Notice::Error(_)) {
                self.launcher_dismiss(invite, Some(owner), stamp);
            }
            return notice;
        }
        // An invite is the account's whose list showed it: never accepted for another, nor with no sign-in.
        let owner = match (self.launcher_sender(account), account) {
            (Ok(_), Some(owner)) => owner.to_string(),
            (sender, _) => return notice_or_changed(sender.err()),
        };
        let found = self.view().launcher.invites.iter().find(|i| i.id == invite).cloned();
        let Some(found) = found.filter(|i| i.place.is_some()) else { return Notice::Error(tr("This invite is no longer here.").into()) };
        // One accept per invite: reserved before anything starts (two presses, two threads).
        {
            let from = match &self.view().launcher.me {
                Some(me) => match &me.whereabouts {
                    Whereabouts::World(p) => Some((p.world_id.clone(), p.instance_id.clone())),
                    _ => None,
                },
                None => None,
            };
            let mut rt = self.launcher.locked();
            if rt.accepted.iter().any(|a| a.invite.id == invite) {
                return Notice::Error(tr("This invite is no longer here.").into());
            }
            rt.accepted.push(Accepted { invite: found.clone(), at: Instant::now(), owner: owner.clone(), from, hide_failures: 0, hide_again: None, moved: false });
        }
        let notice = self.launcher_run(Errand { bound: true, invite: Some(invite.to_string()), ..errand.to(found.place.clone(), Some(&owner)) });
        if matches!(notice, Notice::Error(_)) {
            // Not on the way: the reservation goes, the card stays.
            self.launcher.locked().accepted.retain(|a| a.invite.id != invite);
        } else {
            // The card goes here at once; VRChat hides the invite only once the account got there (a start that
            // fails, or lands at home, leaves it in VRChat and brings the card back).
            self.forget_launcher(|l| l.invites.retain(|i| i.id != invite));
        }
        notice
    }

    /// One press, done: on the profile it names, or as Play does.
    fn launcher_run(self: &Shared, mut errand: Errand) -> Notice {
        if (errand.private() || errand.scoped()) && errand.asked.is_none() {
            errand.asked = self.vrchat_now();
        }
        if errand.again {
            let machine = self.launcher_machine_now();
            if errand.scoped() && !self.launcher_live(errand.account.as_deref()) {
                return changed_account();
            }
            if let Some(notice) = self.launcher_join_running(machine.as_ref(), &errand) {
                return notice;
            }
        }
        let waiting = self.launcher.locked().pending.as_ref().map(|pending| pending.since);
        let elsewhere = errand.destination.is_some();
        let notice = if errand.profile.is_some() { self.launcher_play_on(errand) } else { self.launcher_play(errand) };
        if !matches!(notice, Notice::Error(_)) {
            // Another start or place by now: the one kept is over, and so is the one that waited.
            self.launcher_forget_joining();
            let mut over = false;
            if elsewhere {
                let mut rt = self.launcher.locked();
                over = rt.pending.as_ref().is_some_and(|pending| pending.proof && Some(pending.since) == waiting);
                if over {
                    rt.pending = None;
                }
            }
            if over {
                self.joining_goes(None);
            }
        }
        notice
    }

    /// Play: VRChat started, or the running one sent to the destination. With a profile (a Mac's start on a profile chosen,
    /// where one game runs at a time) it only starts: a game that runs, on that profile or another, refuses it.
    fn launcher_play(self: &Shared, errand: Errand) -> Notice {
        self.addon_yields_start();
        let (mode, profile, scoped) = (errand.mode, errand.profile, errand.scoped());
        let (destination, account) = (errand.destination.clone(), errand.account.clone());
        let account = account.as_deref();
        if !self.view().launcher.possible.play {
            return Notice::Error(tr("VRChat runs on another device: Play works on the computer that runs it.").into());
        }
        // Ids come from the network (a friend's location, an invite) or over IPC: only VRChat's own grammar goes on.
        if destination.as_ref().is_some_and(|p| !orbiters_core::vrchat_launch::is_destination(&p.world_id, &p.instance_id)) {
            return Notice::Error(tr("VRChat does not know this world.").into());
        }
        // A destination from a signed-in account's list (a friend's room, an invite) goes only while that account is
        // the one signed in and on show: checked here and again right before the hand-off.
        if scoped && !self.launcher_live(account) {
            return changed_account();
        }
        let machine = self.launcher_machine_now();
        // What a start needs first (a program to download), before anything is held.
        let ready = if machine.direct() && machine.installed() && machine.running().is_empty() {
            let repair = |step: Option<Option<u8>>| {
                self.launcher.locked().repairing = step;
                let trouble = machine.engine_problem().map(|problem| orbiters_core::launcher::EngineTrouble {
                    paths: problem.paths, action: problem.action, repairing: step.is_some(), percent: step.flatten(),
                });
                self.publish_machine(|parts| parts.engine_trouble = trouble);
            };
            match machine.make_ready(&|step| { self.publish_machine(|parts| parts.engine_setup = step); }, &repair, &self.quitting) {
                Ok(ready) => ready,
                Err(words) => return Notice::Error(words),
            }
        } else { None };
        // One start at a time: held from the look at the running VRChats to the start, so that two presses (or a press
        // and an invite's Accept, on their own threads) never start two; and none while one is starting.
        let mut started = self.launcher_started.locked();
        let running = machine.running();
        let settings = self.view().settings.launch.clone();
        if let (Some(profile), false) = (profile, running.is_empty()) {
            let roster = machine.roster().unwrap_or_default();
            let same = runs_with_profiles(machine.as_ref(), &roster).iter().any(|r| r.2 == Some(profile));
            return Notice::Error(if same { tr("VRChat is already running.").into() } else { tr(ONE_GAME).into() });
        }
        if !running.is_empty() {
            // Never a second VRChat: the running one goes there.
            let Some(place) = destination else { return Notice::Error(tr("VRChat is already running.").into()) };
            if machine.by_hand() {
                drop(started);
                if self.launcher_game_is_anothers(machine.as_ref(), account) {
                    return self.launcher_not_this_game(Errand { destination: Some(place), ..errand });
                }
                return self.launcher_invite_self(&place, account);
            }
            let travel: Arc<dyn super::travel::Travel> = self.travel.locked().clone().unwrap_or_else(|| Arc::new(super::travel::Real));
            let agents = self.launcher_agents(machine.as_ref());
            // Only marked VRChats run: travel starts the person's own VRChat. That start is under the same
            // start lock (two Joins at once start one), and none while one is starting.
            // The route is decided once, from one look at the processes, and that route is the one taken.
            let processes = travel.running();
            let chosen = super::travel::route(false, &processes, &agents, |p| travel.whose(p));
            if chosen == super::travel::Route::Start && errand.running_only {
                // (The person's is gone, or only the assistant's run.)
                return no_longer_running();
            }
            if chosen == super::travel::Route::Start && self.launcher_start_way(machine.as_ref(), &errand, 0) != Way::Direct {
                // Beside the assistant's, and private: the start on the default profile, as chosen on Home.
                drop(started);
                return self.launcher_play_on(Errand { profile: Some(0), ..errand });
            }
            if chosen == super::travel::Route::Start {
                if started.is_some_and(|t| t.elapsed() < STARTING_FOR) {
                    return Notice::Error(tr("Starting VRChat…").into());
                }
                // The claim's own words: a start that never showed asks for a second press, and that is said here
                // (REQUEST15 third pass: it was turned into "Starting VRChat…" while it armed the second press).
                if let Err(notice) = self.launcher_claim(0, mode) {
                    return notice;
                }
            }
            // To the game that runs: nothing is started, and nothing is held while VRChat answers.
            let held = (chosen == super::travel::Route::Start).then_some(started);
            let errand = Errand { destination: Some(place), ..errand };
            let roster = machine.roster_now().unwrap_or_else(|| self.view().vrchat.runs.clone());
            let went = self.launcher_hand(machine.as_ref(), travel.as_ref(), chosen, &processes, &agents, &errand, None);
            // Followed by its VRChat's own log until it is there ([`Arriving`]).
            match &went {
                Ok(super::travel::Went::Direct) => self.launcher_follow_arrival(&errand, super::travel::the_persons(&processes, &agents, travel.as_ref()), Vec::new(), &roster, true),
                Ok(super::travel::Went::Invited(super::travel::Detour::InGame)) => self.launcher_follow_invite(&errand, super::travel::the_persons(&processes, &agents, travel.as_ref()), &roster),
                Ok(super::travel::Went::Started) => self.launcher_follow_arrival(&errand, None, processes.clone(), &[], true),
                _ => {}
            }
            if let Some(mut started) = held {
                if matches!(went, Ok(super::travel::Went::Started)) {
                    *started = Some(Instant::now());
                } else {
                    self.launcher_unclaim_last_if(true);
                }
            }
            return self.launcher_handed(&errand, went);
        }
        if machine.by_hand() {
            return self.launcher_play_by_hand(machine.as_ref(), errand, &mut started, ready);
        }
        if started.is_some_and(|t| t.elapsed() < STARTING_FOR) {
            return Notice::Error(tr("Starting VRChat…").into());
        }
        if errand.running_only {
            return no_longer_running();
        }
        if !machine.installed() {
            return Notice::Error(tr("VRChat was not found on this computer. Install it from Steam, or start it once.").into());
        }
        let way = self.launcher_start_way(machine.as_ref(), &errand, 0);
        if let Some(said) = self.launcher_profile_mismatch(&errand, 0) {
            return said;
        }
        if !matches!(way, Way::Direct | Way::AfterProof) {
            return nobodys();
        }
        let with_it = destination.as_ref().filter(|_| way == Way::Direct);
        let mut args = orbiters_core::vrchat_launch::arguments(mode, &settings, with_it.map(|p| (p.world_id.as_str(), p.instance_id.as_str())));
        // The window VRChat saved (read while none runs): kept before a VR start shrinks it, given back to Desktop.
        let saved = machine.saved_window();
        let mut keep_window = None;
        match mode {
            // A window chosen in Home's Options is the one asked for: nothing given back over it.
            LaunchMode::Desktop if settings.chosen(0).sets_window() => {}
            LaunchMode::Desktop => {
                let extra = desktop_window(saved, settings.desktop_window);
                let link = args.iter().position(|a| a.starts_with("vrchat://")).unwrap_or(args.len());
                args.splice(link..link, extra);
            }
            LaunchMode::Vr if settings.tiny_window_on(0) => keep_window = saved.filter(SavedWindow::normal).filter(|w| settings.desktop_window != Some(*w)),
            LaunchMode::Vr => {}
        }
        if scoped && !self.launcher_live(account) {
            return changed_account();
        }
        // Claimed before the start, under the start lock: no other start can take profile 0 meanwhile. A refused claim
        // (another start under way, on any profile) starts nothing (REQUEST15 second pass, blocker 6).
        let claim = match self.launcher_claim(0, mode) {
            Ok(id) => id,
            Err(notice) => return notice,
        };
        // The VRChats there before the start (a bridge's session may run): the one it opens is none of them.
        let before: Vec<u32> = machine.running().into_iter().map(|(pid, _)| pid).collect();
        // VR play's favourite headset into SteamVR's settings while it is closed (batch 1216): VRChat's start starts SteamVR.
        if mode == LaunchMode::Vr {
            crate::vr_start::settle(self, true);
        }
        match machine.start(&args) {
            Ok(()) => {
                crate::vr_start::after_start(self, mode == LaunchMode::Desktop);
                if way == Way::AfterProof {
                    self.launcher_join_after(machine.as_ref(), errand, Vec::new());
                } else if with_it.is_some() {
                    // Gone with the start: its log says whether VRChat opened there ([`Arriving`]).
                    self.launcher_follow_arrival(&errand, None, before, &[], true);
                }
                *started = Some(Instant::now());
                drop(started);
                self.publish_machine(|m| m.game = Game::Starting(mode));
                if settings.last_mode != mode || keep_window.is_some() {
                    self.update_settings(|s| {
                        s.launch.last_mode = mode;
                        if keep_window.is_some() {
                            s.launch.desktop_window = keep_window;
                        }
                    });
                }
                Notice::Sent { to: destination.map(|p| p.world_id).unwrap_or_default(), action: SentKind::Launch }
            }
            Err(words) => {
                self.launcher_unclaim(claim);
                Notice::Error(tr!("VRChat could not be started: {reason}", reason = words))
            }
        }
    }

    /// Claims `profile` for a start that is about to be made, called under the start lock (`launcher_started`): refused
    /// while another start holds any profile (one start at a time) or a marked VRChat holds this one. The claim
    /// keeps every other start of Orbiters off that profile until a VRChat on it is seen (REQUEST15 fix B4).
    /// This computer's machine now.
    /// Its own lock, held only to clone it: read under the launcher's lock, and by the state's observers that a publish
    /// made under the launcher's lock runs (batch 1211: taking the launcher's lock there again stopped the launcher).
    pub(super) fn launcher_machine_now(&self) -> Arc<dyn Machine> {
        self.launcher_machine.locked().clone()
    }

    /// The lock starts are made under.
    pub(super) fn launcher_started_lock(&self) -> std::sync::MutexGuard<'_, Option<Instant>> {
        self.launcher_started.locked()
    }

    pub(super) fn launcher_claim(&self, profile: u32, mode: LaunchMode) -> Result<u64, Notice> {
        self.launcher_claim_as(profile, mode, true)
    }

    /// [`Self::launcher_claim`] for a start nobody pressed (an agent's): a lapsed start on the profile is never
    /// overridden by it.
    pub(super) fn launcher_claim_unattended(&self, profile: u32, mode: LaunchMode) -> Result<u64, Notice> {
        self.launcher_claim_as(profile, mode, false)
    }

    fn launcher_claim_as(&self, profile: u32, mode: LaunchMode, person: bool) -> Result<u64, Notice> {
        if self.sides.marks().iter().any(|m| m.profile == profile) {
            return Err(Notice::Error(tr!("The assistant's VRChat uses profile {n}: choose another profile.", n = profile)));
        }
        let mut rt = self.launcher.locked();
        if rt.starting.iter().any(Claim::holds) {
            return Err(Notice::Error(tr("Starting VRChat…").into()));
        }
        // A start on this profile that never showed (past its time): not started again behind its back. The person is
        // told once; a press again within a few seconds says it is not coming, and starts.
        let now = Instant::now();
        // Past its lapse, an agent's start may take the profile; a person is always asked first.
        if !person {
            rt.starting.retain(|c| c.profile != profile || c.kept());
        }
        if let Some(lapsed) = rt.starting.iter_mut().find(|c| c.profile == profile) {
            match lapsed.confirm_by {
                Some(by) if person && now < by => {
                    let id = lapsed.id;
                    rt.starting.retain(|c| c.id != id);
                }
                _ => {
                    if person {
                        lapsed.confirm_by = Some(now + CONFIRM_WITHIN);
                    }
                    let minutes = (lapsed.at.elapsed().as_secs() / 60).max(1);
                    return Err(Notice::Error(tr!(
                        "VRChat was asked to start on profile {n} {m} min ago and has not shown up yet. If it is not coming, press Play again to start it anyway.",
                        n = profile,
                        m = minutes
                    )));
                }
            }
        }
        rt.claims_made += 1;
        let id = rt.claims_made;
        rt.starting.push(Claim { profile, mode, at: now, id, confirm_by: None });
        Ok(id)
    }

    /// Ends the claims of `observed` (those that existed before the look that read `runs`) whose profile `runs` shows
    /// running. A claim made after that look (a start while an old VRChat of the same profile was quitting) is never
    /// ended by it (REQUEST15 second pass, blocker 6). Returns the claims still holding, for the profile choice.
    pub(super) fn launcher_retire_claims(&self, observed: &[u64], runs: &[(u32, bool, Option<u32>)]) -> Vec<(u32, LaunchMode)> {
        let mut rt = self.launcher.locked();
        rt.starting.retain(|c| !(observed.contains(&c.id) && runs.iter().any(|r| r.2 == Some(c.profile))));
        rt.starting.iter().filter(|c| c.holds()).map(|c| (c.profile, c.mode)).collect()
    }

    /// A start that did not happen gives its claim back.
    pub(super) fn launcher_unclaim(&self, id: u64) {
        self.launcher.locked().starting.retain(|c| c.id != id);
    }

    /// [`Self::launcher_unclaim`] of the newest claim, when `made`.
    fn launcher_unclaim_last_if(&self, made: bool) {
        if made {
            let mut rt = self.launcher.locked();
            let last = rt.claims_made;
            rt.starting.retain(|c| c.id != last);
        }
    }

    /// Whether a start holds `profile`, or one that never showed still bars it (lapsed, not yet confirmed by the person).
    pub(super) fn launcher_profile_barred(&self, profile: u32) -> bool {
        self.launcher.locked().starting.iter().any(|c| c.kept() && c.profile == profile)
    }

    /// Whether a start holds `profile` now.
    pub(super) fn launcher_claimed(&self, profile: u32) -> bool {
        self.launcher.locked().starting.iter().any(|c| c.holds() && c.profile == profile)
    }

    /// Home's Play with a profile chosen (REQUEST15 7a): a VRChat on `profile`, beside the ones running on other profiles
    /// (VRChat's own launcher with `--profile`), never a second one on the same profile. Through Steam when none runs.
    /// With Home's Where (REQUEST20 2), right into `destination`: its link goes last ([`vrchat_launch::arguments_on`]);
    /// one from the list of `account` (an invite, a friend's room) goes only while that account is signed in and on show.
    ///
    /// [`vrchat_launch::arguments_on`]: orbiters_core::vrchat_launch::arguments_on
    fn launcher_play_on(self: &Shared, errand: Errand) -> Notice {
        self.addon_yields_start();
        let (mode, profile, scoped) = (errand.mode, errand.profile.unwrap_or(0), errand.scoped());
        let (destination, account) = (errand.destination.clone(), errand.account.clone());
        let account = account.as_deref();
        if !self.view().launcher.possible.play {
            return Notice::Error(tr("VRChat runs on another device: Play works on the computer that runs it.").into());
        }
        if orbiters_core::vrchat_launch::main_profile(u64::from(profile)).is_none() {
            return Notice::Error(tr("VRChat does not know this profile.").into());
        }
        // Only VRChat's own grammar goes on, as Play's (a destination comes from the network or over IPC).
        if destination.as_ref().is_some_and(|p| !orbiters_core::vrchat_launch::is_destination(&p.world_id, &p.instance_id)) {
            return Notice::Error(tr("VRChat does not know this world.").into());
        }
        if scoped && !self.launcher_live(account) {
            return changed_account();
        }
        let machine = self.launcher_machine_now();
        if machine.by_hand() {
            // A Mac: one VRChat at a time, on the profile chosen (a game the person starts by hand takes none).
            return if machine.direct() {
                self.launcher_play(errand)
            } else if profile == 0 {
                self.launcher_play(Errand { profile: None, ..errand })
            } else {
                Notice::Error(tr("On a Mac, VRChat runs one profile, through Obelisk.").into())
            };
        }
        // The same start lock as Play: from the look at the running VRChats to the start, two presses start one.
        let mut started = self.launcher_started.locked();
        let view = self.view();
        let runs = runs_with_profiles(machine.as_ref(), &view.vrchat.runs);
        if runs.iter().any(|r| r.2 == Some(profile)) {
            // A place chosen while VRChat runs on this profile goes into that game (owner's decision, 2026-12-03: Where is useful in
            // game; a public place as its link, another as an invite to oneself); nothing else starts a second game on it.
            if errand.destination.is_some() {
                drop(started);
                // (Play's own way into the game that runs: no profile to start, never a second game.)
                return self.launcher_play(Errand { profile: None, running_only: true, ..errand });
            }
            return Notice::Error(tr!("VRChat already runs on profile {n}: choose another profile to start one more.", n = profile));
        }
        // A VRChat whose profile is not known yet could be on this one: wait until it says (a few seconds). One that has
        // still not said after a minute (its log never named it) does not hold Play for its whole life: the person is
        // told, and a second press starts anyway.
        let unknown: Vec<u32> = runs.iter().filter(|r| r.2.is_none()).map(|r| r.0).collect();
        if !unknown.is_empty() {
            let now = Instant::now();
            let mut rt = self.launcher.locked();
            rt.unknown_since.retain(|pid, _| unknown.contains(pid));
            // Every unknown one must have had its minute: a VRChat starting now is not passed because an older one
            // never said its profile (REQUEST15 fourth pass).
            let newest = unknown.iter().map(|pid| *rt.unknown_since.entry(*pid).or_insert(now)).max().unwrap_or(now);
            if now.duration_since(newest) < UNKNOWN_WAIT {
                return Notice::Error(tr("A VRChat is starting and has not said its profile yet: try again in a moment.").into());
            }
            // The confirmation is for these very VRChats: another one appearing (or one going) asks again.
            let mut set = unknown.clone();
            set.sort_unstable();
            match &rt.unknown_confirm {
                Some((p, by, seen)) if *p == profile && now < *by && *seen == set => rt.unknown_confirm = None,
                _ => {
                    rt.unknown_confirm = Some((profile, now + CONFIRM_WITHIN, set));
                    let minutes = (now.duration_since(newest).as_secs() / 60).max(1);
                    return Notice::Error(tr!(
                        "A VRChat running for {m} min has not said its profile. If it is not on profile {n}, press Play again to start anyway.",
                        m = minutes,
                        n = profile
                    ));
                }
            }
        }
        if runs.is_empty() && started.is_some_and(|t| t.elapsed() < STARTING_FOR) {
            return Notice::Error(tr("Starting VRChat…").into());
        }
        if !machine.installed() {
            return Notice::Error(tr("VRChat was not found on this computer. Install it from Steam, or start it once.").into());
        }
        let settings = view.settings.launch.clone();
        // VRChat's saved window is one for all its profiles: the same care as Play's.
        let saved = machine.saved_window();
        let mut keep_window = None;
        let window = match mode {
            LaunchMode::Desktop => desktop_window(saved, settings.desktop_window),
            LaunchMode::Vr => {
                if runs.is_empty() && settings.tiny_window_on(profile) {
                    keep_window = saved.filter(SavedWindow::normal).filter(|w| settings.desktop_window != Some(*w));
                }
                Vec::new()
            }
        };
        // A private destination goes with the start, or after it, by the one rule.
        let way = self.launcher_start_way(machine.as_ref(), &errand, profile);
        if let Some(said) = self.launcher_profile_mismatch(&errand, profile) {
            return said;
        }
        if !matches!(way, Way::Direct | Way::AfterProof) {
            return nobodys();
        }
        let with_it = destination.as_ref().filter(|_| way == Way::Direct);
        let args = orbiters_core::vrchat_launch::arguments_on(mode, &settings, window, profile, with_it.map(|p| (p.world_id.as_str(), p.instance_id.as_str())));
        // Checked again right before the hand-off: the account may have changed while VRChat's runs were looked at.
        if scoped && !self.launcher_live(account) {
            return changed_account();
        }
        // The claim is made before the start and while the start lock is held: a second press, Go there or an agent
        // sees it from the moment this one decided (REQUEST15 fix B4).
        let claim = match self.launcher_claim(profile, mode) {
            Ok(id) => id,
            Err(notice) => return notice,
        };
        if mode == LaunchMode::Vr && runs.is_empty() {
            crate::vr_start::settle(self, true);
        }
        let result = if runs.is_empty() { machine.start(&args) } else { machine.start_beside(&args) };
        if result.is_err() {
            self.launcher_unclaim(claim);
        } else {
            crate::vr_start::after_start(self, mode == LaunchMode::Desktop);
        }
        match result {
            Ok(()) => {
                if way == Way::AfterProof {
                    self.launcher_join_after(machine.as_ref(), errand, runs.iter().map(|run| run.0).collect());
                } else if with_it.is_some() {
                    // Gone with the start: its log says whether VRChat opened there ([`Arriving`]).
                    self.launcher_follow_arrival(&errand, None, runs.iter().map(|run| run.0).collect(), &[], true);
                }
                *started = Some(Instant::now());
                drop(started);
                self.publish_machine(|m| {
                    if runs.is_empty() {
                        m.game = Game::Starting(mode);
                    }
                    match m.profiles.iter_mut().find(|p| p.profile == profile) {
                        Some(p) => p.starting = Some(mode),
                        None => {
                            m.profiles.push(orbiters_core::launcher::GameProfile { profile, starting: Some(mode), ..Default::default() });
                            m.profiles.sort_by_key(|p| p.profile);
                        }
                    }
                });
                if settings.last_mode != mode || keep_window.is_some() {
                    self.update_settings(|s| {
                        s.launch.last_mode = mode;
                        if keep_window.is_some() {
                            s.launch.desktop_window = keep_window;
                        }
                    });
                }
                Notice::Sent { to: destination.map(|p| p.world_id).unwrap_or_default(), action: SentKind::Launch }
            }
            Err(words) => Notice::Error(tr!("VRChat could not be started: {reason}", reason = words)),
        }
    }

    /// Accepted invites: hidden at VRChat once their own account is in their instance (having moved there after the
    /// press); a hide that failed is tried again a minute later. After [`ARRIVE_WITHIN`] without arriving, the card comes
    /// back, in its own account's list only.
    fn launcher_settle_accepted(&self, client: Option<&Arc<ClientLock>>, by: Option<&By>) {
        let view = self.view();
        let shown = match &view.launcher.source {
            Source::SignedIn { user_id, .. } => Some(user_id.clone()),
            _ => None,
        };
        let here = match &view.launcher.me {
            Some(me) => match &me.whereabouts {
                Whereabouts::World(p) => Some((p.world_id.clone(), p.instance_id.clone())),
                _ => None,
            },
            None => None,
        };
        let (hide, back) = {
            let mut rt = self.launcher.locked();
            if rt.accepted.is_empty() {
                return;
            }
            let arrived = |a: &Accepted| a.invite.place.as_ref().is_some_and(|p| here.as_ref().is_some_and(|(w, i)| *w == p.world_id && *i == p.instance_id)) && (a.from != here || a.moved);
            let mut hide = Vec::new();
            let mut back = Vec::new();
            for mut a in std::mem::take(&mut rt.accepted) {
                if here.is_some() && a.from != here {
                    a.moved = true;
                }
                if shown.as_deref() != Some(a.owner.as_str()) {
                    // Another account's list is on show: nothing of this one's is hidden or shown with it (an account
                    // change drops them all; this covers a list still being replaced).
                    rt.accepted.push(a);
                } else if a.hide_failures > 0 || arrived(&a) {
                    if a.hide_again.is_none_or(|t| Instant::now() >= t) {
                        hide.push(a);
                    } else {
                        rt.accepted.push(a);
                    }
                } else if a.at.elapsed() > ARRIVE_WITHIN {
                    back.push(a);
                } else {
                    rt.accepted.push(a);
                }
            }
            // While their hide is on the way they still count as accepted (a repeated notification stays out).
            rt.hiding = hide.iter().map(|a: &Accepted| a.invite.id.clone()).collect();
            (hide, back)
        };
        for mut a in hide {
            // With the owner's own session only, under the lock the hide takes.
            let done = client.is_some_and(|client| {
                send_as(client, &a.owner, |c| match c.hide_notification(&a.invite.id) {
                    Err(Error::NotFound) => Ok(()),
                    other => other,
                })
                .is_ok()
            });
            if !done {
                a.hide_failures += 1;
                a.hide_again = Some(Instant::now() + HIDE_AGAIN);
                if a.hide_failures < HIDE_TRIES {
                    self.launcher.locked().accepted.push(a);
                } else {
                    log_warn!("launcher: an accepted invite could not be hidden at VRChat after {HIDE_TRIES} tries", HIDE_TRIES = HIDE_TRIES); // i18n: not shown (a log line)
                }
            }
        }
        self.launcher.locked().hiding.clear();
        if let (false, Some(by)) = (back.is_empty(), by) {
            self.publish_launcher(by, |l| {
                for a in back {
                    // Its own account's list only (checked again: the list may have changed meanwhile).
                    if !matches!(&l.source, Source::SignedIn { user_id, .. } if *user_id == a.owner) {
                        continue;
                    }
                    if !l.invites.iter().any(|i| i.id == a.invite.id) {
                        l.invites.push(a.invite);
                    }
                }
                l.invites.sort_by_key(|i| std::cmp::Reverse(i.received_at));
            });
        }
    }

    /// A Mac where VRChat is not set up: what runs it is downloaded and checked, the person signs in to Steam, VRChat
    /// downloads, each step shown on Home; then it is played on `profile` (the one last asked for), without another press.
    /// One at a time.
    fn launcher_install_engine(self: &Shared, profile: u32) -> Option<Notice> {
        let machine = self.launcher_machine_now();
        if !machine.by_hand() {
            return None;
        }
        {
            // The press last made; one that only goes on with the set-up of the same profile keeps where that one goes.
            let mut rt = self.launcher.locked();
            if rt.queued.as_ref().is_none_or(|(queued, _)| queued.profile.unwrap_or(0) != profile) {
                rt.queued = Some((Errand::plain(LaunchMode::Desktop, Some(profile)), Instant::now()));
            }
        }
        if !machine.installed() {
            let mut first = false;
            self.publish_machine(|m| {
                first = matches!(m.engine_setup, None | Some(EngineSetup::Failed(_)));
                if first {
                    m.engine_setup = Some(EngineSetup::Downloading { percent: 0 });
                }
            });
            if !first {
                return None;
            }
            let step = |step: EngineSetup| {
                self.publish_machine(|m| m.engine_setup = Some(step));
            };
            if let Err(words) = machine.install_engine(&step, &self.quitting) {
                self.publish_machine(|m| m.engine_setup = Some(EngineSetup::Failed(words.clone())));
                return Some(Notice::Error(tr!("VRChat could not be set up: {reason}", reason = words)));
            }
        }
        self.launcher.locked().play_when_ready = Some(Instant::now());
        self.publish_machine(|m| m.engine_setup = None);
        let opened = if machine.direct() { None } else { machine.open_engine().err().map(Notice::Error) };
        self.launcher_game(machine.as_ref());
        opened
    }

    /// A Mac: VRChat started on `profile` by the engine itself; or, where it cannot be, Obelisk opened for the person to
    /// press Play in (no profile then), the destination waiting for the game.
    /// `started` is the start's lock, held by [`Self::launcher_play`].
    fn launcher_play_by_hand(self: &Shared, machine: &dyn Machine, errand: Errand, started: &mut Option<Instant>, ready: Option<EngineStatus>) -> Notice {
        let direct = machine.direct();
        let profile = errand.profile.unwrap_or(0);
        let destination = errand.destination.clone();
        let account = errand.account.clone();
        let account = account.as_deref();
        // Started by N4N0 itself, straight into the destination, as on a PC (or without it, when that one goes after the start).
        let way = if direct { self.launcher_start_way(machine, &errand, profile) } else { Way::Direct };
        if let Some(said) = self.launcher_profile_mismatch(&errand, profile).filter(|_| direct) {
            return said;
        }
        let given = matches!(way, Way::Direct | Way::AfterProof);
        let args = if direct {
            let settings = self.view().settings.launch.clone();
            let there = destination.as_ref().filter(|_| way == Way::Direct).map(|p| (p.world_id.as_str(), p.instance_id.as_str()));
            orbiters_core::obelisk::game_arguments(orbiters_core::vrchat_launch::arguments_on(LaunchMode::Desktop, &settings, Vec::new(), profile, there))
        } else {
            Vec::new()
        };
        let under_way = started.is_some_and(|t| t.elapsed() < MAC_STARTING_FOR) || machine.starting();
        if errand.running_only && !under_way {
            return no_longer_running();
        }
        if direct && !machine.installed() {
            // Not set up yet: the set-up starts (or goes on), and the game follows it, into where this press goes.
            if destination.is_some() {
                if !given {
                    return nobodys();
                }
                self.launcher.locked().queued = Some((errand, Instant::now()));
            }
            self.launcher_action(Action::InstallEngine { profile });
            return Notice::Sent { to: destination.map(|p| p.world_id).unwrap_or_default(), action: SentKind::Launch };
        }
        if machine.engine_missing() {
            let _ = machine.open_engine();
            return Notice::Error(tr("VRChat runs on a Mac through Obelisk, a free app. Get it, turn on Beta versions in its settings, then download VRChat in it.").into());
        }
        if !machine.installed() {
            let _ = machine.open_engine();
            return Notice::Error(tr("Download VRChat in Obelisk (with Beta versions on in its settings), then come back.").into());
        }
        // A second Play while the first start is under way starts nothing again, and keeps the destination the first
        // asked for (a plain Play asks for none); a new destination replaces it.
        if under_way {
            // Another profile's: one start at a time, and nothing of this one goes to the account of that one. (One for the
            // game that starts goes to its own account, as an invite to oneself, whichever profile that is.)
            let newest = machine.newest_profile().unwrap_or(0);
            if direct && !errand.running_only && newest != profile {
                return Notice::Error(tr("Starting VRChat…").into());
            }
            if destination.is_some() {
                let profile = direct.then_some(newest).or(errand.profile);
                let errand = Errand { profile, ..errand };
                // Into a game already on its way it is a hand-off, not a start: a private place waits for that game's proof.
                if way == Way::AfterProof || (errand.private() && self.launcher_several(machine, profile)) {
                    self.launcher_join_after(machine, errand, Vec::new());
                } else {
                    self.launcher.locked().pending = Some(Pending { errand, since: Instant::now(), proof: false, before: Vec::new(), launch: None, seen: None });
                }
            }
            return Notice::Sent { to: destination.map(|p| p.world_id).unwrap_or_default(), action: SentKind::Launch };
        }
        machine.set_render_percent(self.view().settings.launch.mac_render_percent);
        machine.set_mouse_and_camera(self.view().settings.orbit.mac_mouse_and_camera);
        // Checked on what is launched: the account that is signed in, and the one of the profile it starts on.
        if errand.scoped() && !self.launcher_live(account) {
            return changed_account();
        }
        if !given {
            return nobodys();
        }
        // A destination is of the account it was asked on: a start of it again is too.
        match machine.start_for(&args, &errand, ready) {
            Ok(()) => {
                // Bound to the account it was asked on.
                *started = Some(Instant::now());
                // A game the person starts by hand takes its destination as an invite once it is up.
                if way == Way::AfterProof {
                    self.launcher_join_after(machine, errand.clone(), Vec::new());
                } else {
                    self.launcher.locked().pending = (!direct && destination.is_some()).then(|| Pending { errand: errand.clone(), since: Instant::now(), proof: false, before: Vec::new(), launch: None, seen: None });
                }
                self.publish_machine(|m| if direct { starting_on(m, profile, LaunchMode::Desktop) } else { m.game = Game::Starting(LaunchMode::Desktop) });
                Notice::Sent { to: destination.map(|p| p.world_id).unwrap_or_default(), action: SentKind::Launch }
            }
            Err(words) => Notice::Error(tr!("VRChat could not be started: {reason}", reason = words)),
        }
    }

    /// Hides an invite, a request or a boop here; an invite or a request is hidden at VRChat too (nobody is told).
    fn launcher_dismiss(&self, id: &str, account: Option<&str>, stamp: Option<super::devices::DevicesStamp>) {
        // A press made on another account's list changes nothing of the list on show (nor the kept dismissals).
        let shown = match &self.view().launcher.source {
            Source::SignedIn { user_id, .. } => Some(user_id.clone()),
            _ => None,
        };
        if shown.is_some() && shown.as_deref() != account {
            return;
        }
        // A signed-in list's dismissal is kept (30 days) only while that account is still the one signed in: a list left on
        // show for a moment after a sign-out or a switch changes nothing (REQUEST15 third pass, blocker 2).
        if shown.is_some() && !self.launcher_live(account) {
            return;
        }
        // `stamp`: the Orbiters sign-in of the press, taken when it was made and carried to the end (My devices, B1).
        let was_invite = self.view().launcher.invites.iter().any(|i| i.id == id);
        // A copy's invites and requests (VRCX / VRCNext, stream V round 2) are read again from their files: kept put away too.
        let copy = matches!(self.view().launcher.source, Source::Database { .. });
        if self.view().launcher.boops.iter().any(|b| b.id == id) || (copy && was_invite) {
            // Put away on the member's other devices too (My devices), kept for them BEFORE it is kept here; not kept (said):
            // nothing is put away here either, so the two never disagree after a crash (VERIFY5 B3).
            if !self.devices_dismissed(id, stamp.clone()) {
                return;
            }
            // VRChat lists a boop again at each full read (and VRCX's and VRCNext's copies keep it): remembered here, on disk, so
            // that it does not come back, after a restart too (batch 1203).
            let boop = self.view().launcher.boops.iter().find(|b| b.id == id).cloned();
            let mut rt = self.launcher.locked();
            let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
            dismissed.add(account.unwrap_or_default(), id, boop.as_ref(), now());
            save_dismissed(dismissed);
            drop(rt);
        }
        // Hidden on the other devices too, kept for them BEFORE anything here or at VRChat (B3), under the press's sign-in (B1);
        // done at VRChat by another device only where the person switched that on. Not kept (said): nothing is done.
        if was_invite && !self.devices_invite_hidden(id, false, account.map(str::to_string), stamp.clone()) {
            return;
        }
        self.forget_launcher(|l| {
            l.invites.retain(|i| i.id != id);
            l.boops.retain(|b| b.id != id);
        });
        if was_invite && self.launcher_hide_at_vrchat(id, account) {
            self.devices_invite_hidden(id, true, account.map(str::to_string), stamp);
        }
    }

    /// "Dismiss all" (batch 1203): the boops `ids` listed now put away here as each one's cross would, in one write; kept a moment for
    /// its Undo. A press made on another account's list does nothing. With My devices on, each goes to the other devices as a cross
    /// would; one that could not be kept for them stays (as with its cross).
    fn launcher_dismiss_boops(&self, ids: &[String], account: Option<&str>, stamp: Option<super::devices::DevicesStamp>) {
        let shown = match &self.view().launcher.source {
            Source::SignedIn { user_id, .. } => Some(user_id.clone()),
            _ => None,
        };
        if (shown.is_some() && shown.as_deref() != account) || (shown.is_some() && !self.launcher_live(account)) {
            return;
        }
        let listed: Vec<orbiters_core::launcher::Boop> = self.view().launcher.boops.iter().filter(|b| ids.contains(&b.id)).cloned().collect();
        let gone: Vec<orbiters_core::launcher::Boop> = listed.into_iter().filter(|b| self.devices_dismissed(&b.id, stamp.clone())).collect();
        if gone.is_empty() {
            return;
        }
        {
            let mut rt = self.launcher.locked();
            let at = now();
            let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
            for b in &gone {
                dismissed.add(account.unwrap_or_default(), &b.id, Some(b), at);
            }
            save_dismissed(dismissed);
            rt.undo = Some((gone.clone(), Instant::now(), self.view().launcher.source.clone()));
        }
        let ids: Vec<&str> = gone.iter().map(|b| b.id.as_str()).collect();
        self.forget_launcher(|l| l.boops.retain(|b| !ids.contains(&b.id.as_str())));
    }

    /// "Dismiss all"'s Undo: what it just put away, back on the list and no longer kept as put away, within [`UNDO_FOR`]. (With My devices
    /// on, the other devices keep them put away: there is no taking back there.)
    fn launcher_undo_dismiss(&self, ids: &[String]) {
        let (back, source) = {
            let mut rt = self.launcher.locked();
            let Some((boops, at, source)) = rt.undo.take() else { return };
            if at.elapsed() > UNDO_FOR {
                return;
            }
            let (back, keep): (Vec<_>, Vec<_>) = boops.into_iter().partition(|b| ids.contains(&b.id));
            if !keep.is_empty() {
                rt.undo = Some((keep, at, source.clone()));
            }
            let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
            dismissed.remove(&back);
            save_dismissed(dismissed);
            (back, source)
        };
        if !back.is_empty() {
            self.publish_boops_back(&source, &back);
        }
    }

    /// Takes out of `list` the boops put away here: the list kept from the last run, before it shows (batch 1203: nothing flashes back).
    pub(super) fn launcher_without_dismissed(&self, list: &mut LauncherState) {
        let mut rt = self.launcher.locked();
        let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
        list.boops.retain(|b| !dismissed.has_boop(b));
    }

    /// Whether this computer has a session to hide something at VRChat as `account` (nothing is sent).
    pub(super) fn launcher_can_hide_at_vrchat(&self, account: &str) -> bool {
        #[cfg(test)]
        if HIDE_SPY.with(|s| s.borrow().is_some()) {
            return true;
        }
        self.launcher_sender(Some(account)).is_ok()
    }

    /// Hides the invite or request `id` at VRChat (nobody is told), when this computer has a session for `account`. Whether it went.
    pub(super) fn launcher_hide_at_vrchat(&self, id: &str, account: Option<&str>) -> bool {
        #[cfg(test)]
        if HIDE_SPY.with(|s| s.borrow_mut().as_mut().map(|v| v.push((id.to_string(), account.unwrap_or_default().to_string()))).is_some()) {
            return true;
        }
        match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => send_as(&session.client, account, |c| c.hide_notification(id)).is_ok(),
            _ => false,
        }
    }

    /// [`Self::launcher_hide_at_vrchat`] admitted by `admit` INSIDE VRChat's client lock, right before the request leaves (My
    /// devices, the hide switch on: consent and the actor checked at the last moment, VERIFY5).
    pub(super) fn launcher_hide_at_vrchat_if(&self, id: &str, account: Option<&str>, admit: &dyn Fn() -> bool) -> bool {
        #[cfg(test)]
        if HIDE_SPY.with(|s| s.borrow().is_some()) {
            return admit() && self.launcher_hide_at_vrchat(id, account);
        }
        match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => send_as_if(&session.client, account, admit, |c| c.hide_notification(id)).is_ok(),
            _ => false,
        }
    }

    /// Boops put away on another of the member's devices (My devices): kept put away here as if done here.
    /// Whether they were kept (the file written): only then does My devices acknowledge them (B3).
    pub(super) fn launcher_dismissed_elsewhere(&self, ids: &[String]) -> bool {
        let saved = {
            let view = self.view();
            let account = super::social::account_of(&view).unwrap_or_default().to_string();
            let mut rt = self.launcher.locked();
            let at = now();
            let dismissed = rt.dismissed.get_or_insert_with(load_dismissed);
            for id in ids {
                dismissed.add(&account, id, view.launcher.boops.iter().find(|b| &b.id == id), at);
            }
            save_dismissed(dismissed)
        };
        self.forget_launcher(|l| l.boops.retain(|b| !ids.contains(&b.id)));
        saved
    }

    /// Whether `account` is the one signed in right now (the session, not the list on show). Never waits for what VRChat is being
    /// asked: it is looked at while a start is held.
    fn launcher_live(&self, account: Option<&str>) -> bool {
        let Some(account) = account else { return false };
        match self.vrchat_signed_in_now() {
            Some(now) => now == account,
            // Stream V round 2: no session here, and the list on show is VRCX's / VRCNext's copy of that account, followed now.
            None => self.launcher_copy_of(account),
        }
    }

    /// Whether the list on show is VRCX's or VRCNext's followed copy of `account` (stream V).
    fn launcher_copy_of(&self, account: &str) -> bool {
        matches!(&self.view().launcher.source, Source::Database { following: true, account: a, .. } if a == account && !a.is_empty())
    }

    fn launcher_send(&self, boop: bool, to: &str, emoji: Option<&str>, account: Option<&str>) -> Notice {
        let kind = if boop { SentKind::Boop } else { SentKind::RequestInvite };
        // Refused before anything left: keyed, so that the page takes back its "Sent" for this person.
        let failed = |n: Notice| match n {
            Notice::Error(text) => Notice::Failed { to: to.into(), action: kind, text },
            other => other,
        };
        let (session, account) = match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => (session, account),
            (Err(notice), _) => return failed(notice),
            (Ok(_), None) => return failed(changed_account()),
        };
        let at = now();
        let taken = self.launcher.locked().cooldowns.take(boop, to, at);
        if let Err(until) = taken {
            return Notice::CoolingDown { to: to.into(), until };
        }
        // With the press's account only, checked under the lock the send takes.
        let sent = {
            let mut c = session.client.locked();
            if c.signed_in_user_id() != Some(account) {
                drop(c);
                self.launcher.locked().cooldowns.release(boop, to);
                return failed(changed_account());
            }
            if boop { c.boop(to, emoji) } else { c.request_invite(to) }
        };
        let notice = match sent {
            Ok(()) => {
                // Social's history of this friend (batch 1201 D).
                let kind = if boop { orbiters_core::social::Kind::Boop { emoji: emoji.map(str::to_string) } } else { orbiters_core::social::Kind::Request { message: String::new(), photo: None } };
                self.social_sent(account, to, kind);
                Notice::Sent { to: to.into(), action: if boop { SentKind::Boop } else { SentKind::RequestInvite } }
            }
            Err(e) => {
                // Not sent (refused or never left): the person may try again at once. A maybe-sent keeps its cool-down.
                if !matches!(e, Error::OutcomeUnknown) {
                    self.launcher.locked().cooldowns.release(boop, to);
                }
                Notice::Failed { to: to.into(), action: if boop { SentKind::Boop } else { SentKind::RequestInvite }, text: error_text(&e) }
            }
        };
        let cooldowns = self.launcher.locked().cooldowns.clone();
        self.publish_launcher(&session.by, |l| cooldowns.mark(&mut l.friends, now()));
        notice
    }

    /// Social (batch 1201 D): an invite into the instance the account is in now, or an invite request, carrying `message`
    /// in one of VRChat's twelve saved messages of that kind: one that says it already, else the last VRChat lets change now
    /// (written first), else nothing is sent and the person is told how long to wait. A request keeps the request's
    /// cool-down. Only with the press's account, checked under the lock the send takes.
    /// An invite or an invite request, with `message` in a saved message, and `picture` (a file on this computer) when one
    /// was chosen: made ready by [`super::invite_picture::prepare`] and sent in the same request to VRChat (VRChat Plus).
    fn launcher_invite_with(&self, to: &str, invite: bool, message: Option<&str>, picture: Option<&std::path::Path>, account: Option<&str>) -> Notice {
        use orbiters_core::vrchat_api::{choose_slot, MessageKind, Slot};
        let kind = if invite { SentKind::Invite } else { SentKind::RequestInvite };
        let failed = |text: String| Notice::Failed { to: to.into(), action: kind, text };
        let (session, account) = match (self.launcher_sender(account), account) {
            (Ok(session), Some(account)) => (session, account),
            (Err(Notice::Error(text)), _) => return failed(text),
            (Err(notice), _) => return notice,
            (Ok(_), None) => return failed(tr("This list is of another VRChat account now: nothing was sent.").into()),
        };
        let location = if invite {
            match super::social::own_instance(&self.view()) {
                Some(location) => Some(location),
                None => return failed(tr("You're in no instance VRChat can invite to now: join one, then invite.").into()),
            }
        } else {
            None
        };
        let message = message.map(orbiters_core::social::message).filter(|m| !m.is_empty());
        // A picture needs VRChat Plus (said before anything is read or sent), then is made ready here: what fails says
        // nothing reached VRChat.
        let png = match picture {
            None => None,
            Some(_) if !self.view().launcher.me.as_ref().is_some_and(|me| me.look.supporter) => {
                return failed(tr("Sending a picture with an invite needs VRChat Plus. Nothing was sent.").into());
            }
            Some(path) => match super::invite_picture::prepare(path) {
                Ok(png) => Some(png),
                Err(problem) => return failed(tr!("Nothing was sent: {why}", why = super::invite_picture::problem_text(problem))),
            },
        };
        let at = now();
        if !invite {
            if let Err(until) = self.launcher.locked().cooldowns.take(false, to, at) {
                return Notice::CoolingDown { to: to.into(), until };
            }
        }
        let release = |me: &Self| {
            if !invite {
                me.launcher.locked().cooldowns.release(false, to);
            }
        };
        let sent = {
            let mut c = session.client.locked();
            if c.signed_in_user_id() != Some(account) {
                drop(c);
                release(self);
                return failed(tr("This list is of another VRChat account now: nothing was sent.").into());
            }
            let slot = match &message {
                None => Ok(None),
                Some(text) => {
                    let kind = if invite { MessageKind::Invite } else { MessageKind::Request };
                    match c.saved_messages(kind).map(|saved| choose_slot(&saved, text)) {
                        Ok(Slot::Use(slot)) => Ok(Some(slot)),
                        Ok(Slot::Write(slot)) => c.write_saved_message(kind, slot, text).map(|_| Some(slot)),
                        Ok(Slot::Wait(minutes)) => {
                            drop(c);
                            release(self);
                            return failed(tr!("VRChat lets each of your 12 saved messages change once an hour, and they all changed lately: try again in {minutes} min, or send it without a message.", minutes = minutes));
                        }
                        Err(e) => Err(e),
                    }
                }
            };
            slot.and_then(|slot| match (invite, slot, &location, png.clone()) {
                (true, slot, Some(location), Some(png)) => c.invite_with_photo(to, location, slot, png),
                (false, slot, _, Some(png)) => c.request_invite_with_photo(to, slot, png),
                (true, slot, Some(location), None) => c.invite(to, location, slot),
                (false, Some(slot), _, None) => c.request_invite_saying(to, slot),
                _ => c.request_invite(to),
            })
        };
        match sent {
            Ok(()) => {
                let text = message.unwrap_or_default();
                // The copy sent, kept beside the conversations for its bubble.
                let photo = png.as_deref().and_then(|png| super::invite_picture::keep(&super::invite_picture::kept_dir(account), png)).map(|p| p.to_string_lossy().to_string());
                let entry = if invite {
                    let world = self.view().vrchat.world.world_name.clone().unwrap_or_default();
                    orbiters_core::social::Kind::Invite { world, location: location.unwrap_or_default(), message: text, photo }
                } else {
                    orbiters_core::social::Kind::Request { message: text, photo }
                };
                self.social_sent(account, to, entry);
                if !invite {
                    let cooldowns = self.launcher.locked().cooldowns.clone();
                    self.publish_launcher(&session.by, |l| cooldowns.mark(&mut l.friends, now()));
                }
                Notice::Sent { to: to.into(), action: kind }
            }
            Err(e) => {
                if !matches!(e, Error::OutcomeUnknown) {
                    release(self);
                }
                // With a picture, whether it reached VRChat: it goes in the same request, so a refusal means it did not.
                match (&png, &e) {
                    (None, _) => failed(error_text(&e)),
                    (Some(_), Error::OutcomeUnknown) => failed(tr("VRChat may have received it with the picture: look in VRChat before sending it again.").into()),
                    // VRChat answers a photo invite it will not take with a 403: no VRChat Plus (any more), or no longer friends.
                    (Some(_), Error::NotFound) => failed(tr("VRChat refused the picture: it takes one only from VRChat Plus, and only between friends. Nothing was sent.").into()),
                    (Some(_), e) => failed(tr!("Not sent, and the picture did not reach VRChat: {why}", why = error_text(e))),
                }
            }
        }
    }

    fn launcher_profile(&self, id: &str, account: Option<&str>) {
        // The row, the source it came from and this request, taken together under the launcher's lock: a press made on
        // another account's list opens nothing, and a later request (or account) makes this one write nothing.
        // The client and whose session it is are read first (never a client's lock under the launcher's).
        let session = self.launcher_client();
        let client_account = session.as_ref().map(|s| s.by.user.clone());
        let (friend, epoch, request, session) = {
            let mut rt = self.launcher.locked();
            let view = self.view();
            let shown = match &view.launcher.source {
                Source::SignedIn { user_id, .. } => Some(user_id.as_str()),
                _ => None,
            };
            if shown != account {
                return;
            }
            // A signed-in list's profile opens only while its account is still signed in: nothing of the row (its note)
            // is shown from a list whose session ended (REQUEST15 third pass, blocker 2).
            if shown.is_some() && client_account.as_deref() != account {
                return;
            }
            let Some(friend) = view.launcher.friend(id).cloned().or_else(|| view.launcher.me.clone().filter(|m| m.id == id)) else { return };
            let session = session.filter(|_| client_account.as_deref() == account);
            rt.profile_request += 1;
            let request = rt.profile_request;
            let mut open = Profile { friend: friend.clone(), loading: session.is_some(), ..Profile::default() };
            // Stream V round 2: VRCX's / VRCNext's copy keeps their bio, links and pronouns (one row read; none in tests).
            if let (None, Source::Database { app, account, .. }, false) = (&session, &view.launcher.source, cfg!(test)) {
                if let Some((bio, links, pronouns)) = orbiters_core::launcher_local::profile_of(*app, account, id) {
                    (open.bio, open.links, open.pronouns) = (bio, links, pronouns);
                }
            }
            match &session {
                Some(session) => self.publish_launcher(&session.by, |l| l.profile = Some(open)),
                None => self.publish_local_list(|l| l.profile = Some(open)),
            };
            (friend, rt.epoch, request, session)
        };
        let Some(Session { client, by }) = session else { return };
        let kept = self.launcher.locked().profiles.get(id).filter(|(at, ..)| at.elapsed() < PROFILE_FOR).map(|(_, p, u, m)| (p.clone(), u.clone(), *m));
        let (public, user, mutuals) = match kept {
            Some(kept) => kept,
            None => {
                // Each call only while this profile is still the one open (clicking down a list asks for the last one).
                let wanted = || {
                    let rt = self.launcher.locked();
                    rt.epoch == epoch && rt.profile_request == request && self.view().launcher.profile.as_ref().is_some_and(|p| p.friend.id == id)
                };
                if !wanted() {
                    return;
                }
                let public = client.detached("launcher_profile", |_| Ok(()), |c| c.public_profile(id)).unwrap_or(serde_json::Value::Null);
                if !wanted() {
                    return;
                }
                let user = client.detached("launcher_user", |_| Ok(()), |c| c.user_value(id)).unwrap_or(serde_json::Value::Null);
                if !wanted() {
                    return;
                }
                let mutuals = client.detached("launcher_mutuals", |_| Ok(()), |c| c.mutuals(id)).ok();
                let mut rt = self.launcher.locked();
                if rt.epoch != epoch {
                    return;
                }
                if rt.profiles.len() >= PROFILES_KEPT {
                    rt.profiles.retain(|_, (at, ..)| at.elapsed() < PROFILE_FOR);
                    if rt.profiles.len() >= PROFILES_KEPT {
                        rt.profiles.clear();
                    }
                }
                rt.profiles.insert(id.to_string(), (Instant::now(), public.clone(), user.clone(), mutuals));
                (public, user, mutuals)
            }
        };
        let profile = launcher_feed::profile(friend, &public, &user, mutuals);
        // Checked and written under the launcher's lock: an account change in between writes nothing.
        let rt = self.launcher.locked();
        if rt.epoch != epoch || rt.profile_request != request {
            return;
        }
        self.publish_launcher(&by, |l| {
            if l.profile.as_ref().is_some_and(|p| p.friend.id == profile.friend.id) {
                l.profile = Some(profile);
            }
        });
        drop(rt);
    }

    #[cfg(test)]
    pub(super) fn launcher_machine(&self, machine: Arc<dyn Machine>) {
        *self.launcher_machine.lock().unwrap() = machine;
    }
}

/// What was put away here taken out of a list just read: its boops (by id, or by who sent it and when, whichever source read it),
/// and with `invites` (a copy of VRCX's or VRCNext's, whose files still list them) its invites and requests.
pub(super) fn keep_away(state: &mut LauncherState, dismissed: &super::dismissals::Dismissals, invites: bool) {
    state.boops.retain(|b| !dismissed.has_boop(b));
    if invites {
        state.invites.retain(|i| !dismissed.has_id(&i.id));
    }
}

/// The record of what was put away, read from its file (`super::dismissals`).
fn load_dismissed() -> super::dismissals::Dismissals {
    super::dismissals::Dismissals::load(super::dismissals::file().as_deref(), now())
}

#[cfg(test)]
thread_local! {
    /// Tests: a VRChat session that records each hide asked of it (none: no session), on this thread.
    pub(super) static HIDE_SPY: std::cell::RefCell<Option<Vec<(String, String)>>> = const { std::cell::RefCell::new(None) };
}

/// Whether it was written (tests without a file of their own keep it in memory: always).
fn save_dismissed(kept: &super::dismissals::Dismissals) -> bool {
    kept.save(super::dismissals::file().as_deref())
}

/// The places of the list: the invites', then the friends' in the list's order.
fn places(state: &LauncherState) -> impl Iterator<Item = &Place> {
    let by_id: HashMap<&str, &orbiters_core::launcher::Friend> = state.friends.iter().map(|f| (f.id.as_str(), f)).collect();
    let friends: Vec<&Place> = state
        .groups
        .iter()
        .flat_map(|g| g.members.iter())
        .filter_map(|id| by_id.get(id.as_str()).copied())
        .filter_map(|f| match &f.whereabouts {
            orbiters_core::launcher::Whereabouts::World(p) => Some(p),
            _ => None,
        })
        .collect();
    state.invites.iter().filter_map(|i| i.place.as_ref()).chain(friends)
}

/// Worlds whose name or picture changed since they were kept: their new ones, in every place of the state.
fn rename_worlds(state: &mut LauncherState, worlds: &HashMap<String, Option<(String, String)>>) {
    let friends = state.friends.iter_mut().chain(state.me.iter_mut()).chain(state.profile.iter_mut().map(|p| &mut p.friend)).filter_map(|f| match &mut f.whereabouts {
        orbiters_core::launcher::Whereabouts::World(p) => Some(p),
        _ => None,
    });
    for p in friends.chain(state.invites.iter_mut().filter_map(|i| i.place.as_mut())) {
        if let Some(Some((name, picture))) = worlds.get(&p.world_id) {
            (p.world_name, p.world_picture) = (name.clone(), picture.clone());
        }
    }
}

/// The worlds named by a place whose name is not known yet, friends in the list's order first.
pub fn unnamed_worlds(state: &LauncherState) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for p in places(state) {
        if p.world_name.is_empty() && !ids.contains(&p.world_id) {
            ids.push(p.world_id.clone());
        }
    }
    ids
}

/// Writes the known worlds' names and pictures into every place of the state.
pub fn fill_worlds(state: &mut LauncherState, worlds: &HashMap<String, Option<(String, String)>>) {
    let fill = |p: &mut Place| {
        if let Some(Some((name, picture))) = worlds.get(&p.world_id) {
            if p.world_name.is_empty() {
                p.world_name = name.clone();
            }
            if p.world_picture.is_empty() {
                p.world_picture = picture.clone();
            }
        }
    };
    let friends = state.friends.iter_mut().chain(state.me.iter_mut()).chain(state.profile.iter_mut().map(|p| &mut p.friend));
    for f in friends {
        if let orbiters_core::launcher::Whereabouts::World(p) = &mut f.whereabouts {
            fill(p);
        }
    }
    for i in &mut state.invites {
        if let Some(p) = &mut i.place {
            fill(p);
        }
    }
}

fn apply_pictures(pictures: &HashMap<String, Option<String>>, d: &Decorations, look: &mut orbiters_core::launcher::Look) {
    let get = |id: &Option<String>| id.as_ref().and_then(|id| pictures.get(id).cloned().flatten()).unwrap_or_default();
    look.icon_frame = get(&d.icon_frame);
    look.nameplate = get(&d.nameplate);
}

#[path = "launcher_mine.rs"]
mod mine;
#[path = "launcher_emojis.rs"]
mod emojis;

#[cfg(test)]
#[path = "launcher_tests.rs"]
mod tests;
#[cfg(test)]
pub(super) use tests::pretend_this_computer;

/// M13: the Mac's roster takes a recorded game only as the very process recorded (its birth), never one that reused its number.
#[cfg(all(test, target_os = "macos"))]
#[test]
fn a_recorded_game_is_running_only_as_the_process_recorded() {
    let me = std::process::id();
    let birth = orbiters_core::mac_process::born(me).expect("this test's own process");
    assert!(still_born(me, Some(birth)));
    assert!(!still_born(me, Some((birth.0, birth.1.wrapping_add(1)))), "the same number, another birth");
    assert!(still_born(me, None), "an older record without a birth: by its number");
    assert!(!still_born(u32::MAX - 7, None));
}
