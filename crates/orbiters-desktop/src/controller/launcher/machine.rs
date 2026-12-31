use super::*;
use orbiters_core::mac_vr::Link;
use orbiters_core::{log_info, log_warn};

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
    pub(super) desktop: Mutex<CmdLines>,
    /// The route, kept ten minutes (it reads the registry and Steam's library file).
    pub(super) route: Mutex<Option<(Instant, Route)>>,
    /// The VRChats that run and their logs, as looked at when a private place is about to be handed over.
    pub(super) roster: Mutex<super::super::vrchats::Roster>,
    /// VRChat's folder (a test's; none: this computer's).
    pub(super) folder: Option<std::path::PathBuf>,
}

pub(super) const ROUTE_FOR: Duration = Duration::from_secs(10 * 60);

impl RealMachine {
    pub(super) fn log_dir(&self) -> Option<std::path::PathBuf> {
        self.folder.clone().or_else(orbiters_core::paths::vrchat_log_dir)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn route_now() -> Route {
        route(super::super::linux_vrchat::installed(), false)
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn route_now() -> Route {
        let steam_has_vrchat = orbiters_core::vrchat_start::steam_exe().and_then(|exe| exe.parent().map(|d| d.to_path_buf())).and_then(|steam| orbiters_core::vrchat_launch::vrchat_dir(&steam)).is_some();
        route(steam_has_vrchat, orbiters_core::vrchat_start::vrchat_launcher().is_some())
    }

    pub(super) fn route(&self, fresh: bool) -> Route {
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
    pub(super) tools: std::path::PathBuf,
    /// The program's library: VRChat, the engine, the records of what runs.
    pub(super) library: std::path::PathBuf,
    pub(super) play: Arc<super::super::obelisk_cli::Play>,
    /// Steam refused the saved sign-in at the last start: the set-up is offered again until it ran.
    pub(super) signed_out: AtomicBool,
    /// Home's own starts not told yet: each failure is told by its launch id, never another start's (an agent's), and a
    /// later start does not hide an earlier one's. Each with what it was asked with, to start that very one again.
    pub(super) home_launch: std::sync::Mutex<Vec<HomeLaunch>>,
    /// The render scale Home's next Play asks for (Settings, `LaunchSettings::mac_render_percent`).
    pub(super) render: std::sync::atomic::AtomicU32,
    /// Home's next Play asks the engine for the mouse and the camera (Settings, `OrbitSettings::mac_mouse_and_camera`).
    pub(super) mouse_and_camera: AtomicBool,
    pub(super) host_options: std::sync::Mutex<Option<EngineStatus>>,
    /// The session being quit and started again: one at a time.
    pub(super) restarting: std::sync::Mutex<Option<String>>,
    pub(super) repairing: AtomicBool,
    /// Starts in the headset the program refused because something lacks.
    /// How the next start in the headset gets its picture there, as the person chose.
    pub(super) vr_link: Mutex<Link>,
    pub(super) vr_quality: Mutex<orbiters_core::mac_vr::Quality>,
    pub(super) vr_stops: Mutex<(u64, Option<orbiters_core::mac_vr::VrStop>)>,
    /// The headset without a game.
    #[cfg(unix)]
    pub(super) lobby: Arc<super::super::headset_lobby::Lobby>,
}

/// What the program can do in a headset, now or once its engine is repaired.
#[derive(Clone, Copy, Default)]
pub struct VrOffered {
    pub(super) plays: bool,
    pub(super) wifi: bool,
    pub(super) quality: bool,
    /// Home there without a game.
    pub(super) panel: bool,
    /// N4N0's whole overlay there.
    pub(super) overlay: bool,
}

#[derive(Clone)]
pub struct EngineStatus {
    pub(super) program: std::path::PathBuf,
    pub(super) at: Instant,
    pub(super) options: Vec<&'static str>,
    /// It starts VRChat in a headset.
    pub(super) vr: bool,
    /// Over Wi-Fi too.
    pub(super) vr_link: bool,
    /// With a quality of its picture there.
    pub(super) vr_quality: bool,
    /// What it shows in the headset besides the game, by its own names.
    pub(super) vr_features: Vec<String>,
    pub(super) repair: orbiters_core::obelisk::EngineRepair,
}

impl EngineStatus {
    /// Whether it shows `feature` in the headset, by its own name for it.
    pub(super) fn shows(&self, feature: &str) -> bool {
        self.vr_features.iter().any(|known| known == feature)
    }
}

/// One of Home's own starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeLaunch {
    pub(super) id: u64,
    /// What it was started with, its profile among them: what it is started again with.
    pub(super) args: Vec<String>,
    /// The VRChat account its destination is of, when it is one's.
    pub(super) account: Option<String>,
    /// Its destination is that account's alone, whatever its instance is.
    pub(super) bound: bool,
    /// The place it was asked for, whether it rode with it (its link is among `args`) or comes after it: a start of it again is
    /// made from this, as the profiles are by then.
    pub(super) destination: Option<Place>,
    /// In the headset, and how its picture gets there.
    pub(super) vr: Option<Link>,
}

impl HomeLaunch {
    pub(super) fn place(&self) -> Option<Place> {
        let with_it = || orbiters_core::vrchat_launch::destination_of(&self.args).and_then(|(world, instance)| launcher_feed::place(&format!("{world}:{instance}"), ""));
        self.destination.clone().or_else(with_it)
    }

    /// Its arguments without a place.
    pub(super) fn without_place(&self) -> Vec<String> {
        self.args.iter().filter(|arg| !arg.starts_with("vrchat://")).cloned().collect()
    }
}

/// How many of Home's starts are kept.
pub(super) const HOME_LAUNCHES: usize = 16;

impl MacMachine {
    pub fn new(home: &std::path::Path) -> Self {
        // Whatever VRChat the engine runs, its hangs and quits that do not finish are kept as they happen.
        #[cfg(target_os = "macos")]
        if !cfg!(test) {
            let (library, home) = (orbiters_core::obelisk::library(home), home.to_path_buf());
            std::thread::Builder::new().name("vrchat-incidents".into()).spawn(move || super::super::incident::follow(library, home, orbiters_core::paths::logs_dir())).or_log("a thread could not be started");
        }
        MacMachine {
            tools: orbiters_core::obelisk::tools(&orbiters_core::paths::config_dir()),
            library: orbiters_core::obelisk::library(home),
            play: Arc::new(super::super::obelisk_cli::Play::installed()),
            signed_out: AtomicBool::new(false),
            home_launch: std::sync::Mutex::new(Vec::new()),
            render: std::sync::atomic::AtomicU32::new(orbiters_core::obelisk::DEFAULT_RENDER_PERCENT),
            mouse_and_camera: AtomicBool::new(true),
            host_options: std::sync::Mutex::new(None),
            restarting: std::sync::Mutex::new(None),
            repairing: AtomicBool::new(false),
            vr_link: Mutex::default(),
            vr_quality: Mutex::default(),
            vr_stops: Mutex::default(),
            #[cfg(unix)]
            lobby: Arc::new(super::super::headset_lobby::Lobby::beside(&orbiters_core::obelisk::tools(&orbiters_core::paths::config_dir()))),
        }
    }
}

#[cfg(test)]
impl MacMachine {
    /// One whose program (nothing that runs) and records are in a test's folder.
    pub(in crate::controller) fn in_folder(root: &std::path::Path) -> Self {
        // A restart reuses the stand-in installed by the first service.
        if orbiters_core::obelisk::program(&root.join("tools")).is_none() {
            let folder = root.join("tools/obelisk-cli-9.9.9-arm64");
            std::fs::create_dir_all(folder.join("SteamNative")).unwrap();
            std::fs::write(folder.join("SteamNative/obelisk-steam-host"), "").unwrap();
            std::fs::write(folder.join("obelisk-cli"), "").unwrap();
        }
        MacMachine {
            tools: root.join("tools"),
            library: root.join("library"),
            play: Arc::new(super::super::obelisk_cli::Play::new(root.join("gate.json"))),
            signed_out: AtomicBool::new(false),
            home_launch: std::sync::Mutex::new(Vec::new()),
            render: std::sync::atomic::AtomicU32::new(100),
            mouse_and_camera: AtomicBool::new(true),
            host_options: std::sync::Mutex::new(None),
            restarting: std::sync::Mutex::new(None),
            repairing: AtomicBool::new(false),
            vr_link: Mutex::default(),
            vr_quality: Mutex::default(),
            vr_stops: Mutex::default(),
            #[cfg(unix)]
            lobby: Arc::new(super::super::headset_lobby::Lobby::beside(&root.join("tools"))),
        }
    }
}

impl MacMachine {
    /// Whether Game session `session` is one Home started here and it still runs (the program's word on that launch).
    pub(in crate::controller) fn home_session_running(&self, session: &str) -> bool {
        #[cfg(target_os = "macos")]
        return self.play.home_game(&self.library).is_some_and(|game| game.session == session);
        #[cfg(not(target_os = "macos"))]
        self.home_launch_of(session).is_some()
    }

    /// Home's own start whose Game session is `session`, while it runs: what it was asked with.
    pub(super) fn home_launch_of(&self, session: &str) -> Option<HomeLaunch> {
        #[cfg(target_os = "macos")]
        if !self.home_session_running(session) {
            return None;
        }
        let launches = self.home_launch.locked().clone();
        launches.into_iter().find(|home| self.play.launch(home.id).is_some_and(|l| l.session.as_deref() == Some(session) && l.running && !l.over))
    }

    /// The profile of the VRChat running as process `pid`: as its launcher's own command line says it (what the game was
    /// really given, whoever started it), else as the launch it is of was made. `None`: not known.
    pub(super) fn profile_of(&self, pid: u32) -> Option<u32> {
        #[cfg(target_os = "macos")]
        let said = orbiters_core::mac_process::born(pid).and_then(|birth| orbiters_core::mac_process::started_with(pid, birth)).and_then(|(command, _)| super::super::incident::game_arguments(&command));
        #[cfg(not(target_os = "macos"))]
        let said: Option<Vec<String>> = None;
        match said {
            // (several, a saved flag beside the one asked for, name none)
            Some(args) => orbiters_core::vrchat_launch::profile_told(&args),
            None => {
                #[cfg(target_os = "macos")]
                if let Some(game) = self.play.home_game(&self.library).filter(|game| game.pid == pid) {
                    return Some(game.profile);
                }
                let launch = self.play.newest().filter(|l| !l.over)?;
                (launch.launcher == Some(pid) || (launch.launcher.is_none() && self.play.program() == Some(pid))).then_some(launch.profile)
            }
        }
    }

    /// Home's start with `args`, kept as one of its own.
    pub(super) fn start_home(&self, launch: HomeLaunch, steam: Option<u64>, ready: Option<EngineStatus>) -> Result<(), super::super::obelisk_cli::Refused> {
        let id = self.start_launch(&launch.args, launch.vr, steam, ready)?;
        let mut mine = self.home_launch.locked();
        mine.push(HomeLaunch { id, ..launch });
        let drop_old = mine.len().saturating_sub(HOME_LAUNCHES);
        mine.drain(..drop_old);
        Ok(())
    }

    /// The headset's words as they are now: their file.
    pub(super) fn write_words(&self, link: Link) -> Option<String> {
        super::super::headset_words::write(&self.tools.with_file_name("headset-words.json"), link) // i18n: not shown (a file)
    }

    /// Where the programs are kept.
    pub(super) fn tools(&self) -> &std::path::Path {
        &self.tools
    }

    /// The newest release of the program there is, got when the one here is too old (a download: never while a start is held).
    pub(super) fn newest_program(&self, progress: &dyn Fn(Option<EngineSetup>)) -> Result<std::path::PathBuf, String> {
        self.require_program(|| {
            progress(Some(EngineSetup::Downloading { percent: 0 }));
            if !cfg!(test) {
                let _ = super::super::obelisk_cli::update(&self.tools, &AtomicBool::new(false), &|step| progress(Some(step)));
            }
            progress(None);
        })
    }

    pub(super) fn require_program(&self, update: impl FnOnce()) -> Result<std::path::PathBuf, String> {
        if self.program().is_some_and(|program| orbiters_core::obelisk::too_old(&program)) {
            update();
        }
        self.program_to_start().map_err(|refused| refused.words())
    }

    /// The program to start VRChat with.
    pub(super) fn program_to_start(&self) -> Result<std::path::PathBuf, super::super::obelisk_cli::Refused> {
        let refused = |words: &str| super::super::obelisk_cli::Refused::Failed(words.to_string());
        let program = self.program().ok_or_else(|| refused(tr("VRChat is not set up on this Mac yet.")))?;
        if orbiters_core::obelisk::too_old(&program) {
            return Err(refused(tr("What runs VRChat on this Mac is too old and its new version could not be downloaded. Check the connection and try again.")));
        }
        Ok(program)
    }

    /// The Steam account the program is signed in with now.
    pub(super) fn steam_account(&self, program: &std::path::Path) -> Option<u64> {
        let mut account = None;
        super::super::obelisk_cli::run(program, &["status"], &AtomicBool::new(false), |event| {
            if let orbiters_core::obelisk::Event::Status { steam_id, .. } = event {
                account = steam_id.as_deref().and_then(|id| id.parse().ok());
            }
        })
        .ok()?;
        account
    }

    /// Whether the launch that is started again is still this person's to start: `may` it as it was, for its VRChat account, and
    /// its Steam account (`steam`, of the session that ran) the one it would run on.
    pub(super) fn same_accounts(&self, launch: &HomeLaunch, steam: Option<u64>, program: &std::path::Path, may: &dyn Fn(&HomeLaunch) -> Result<Vec<String>, String>) -> Result<Vec<String>, String> {
        let args = may(launch)?;
        if steam.is_some() && self.steam_account(program) == steam {
            return Ok(args);
        }
        Err(tr("The account VRChat was started with is no longer the one signed in: press Play to start it on this one.").into())
    }

    pub(super) fn restart(&self, session: &str, may: &dyn Fn(&HomeLaunch) -> Result<Vec<String>, String>) -> Result<(), String> {
        // Checked again on the click: the same session, still Home's, still running, its picture still lost.
        let launch = self
            .home_launch_of(session)
            .filter(|_| super::super::picture::lost().as_deref() == Some(session))
            .ok_or_else(|| tr("VRChat draws again, or is no longer the one Home started: nothing was done.").to_string())?;
        let program = self.newest_program(&|_| {})?;
        let steam = orbiters_core::obelisk::session_record_of(&self.library, session).ok().flatten().and_then(|r| r.account);
        self.same_accounts(&launch, steam, &program, may)?;
        self.close_session(&program, session)?;
        for _ in 0..2 {
            // Minutes may have passed: nothing is started for an account that is no longer the one signed in, nor over a
            // start made meanwhile (which the one start refuses).
            let args = self.same_accounts(&launch, steam, &program, may)?;
            // Said to the program too, which checks it against the session it starts with: no other account between the two.
            match self.start_home(HomeLaunch { args, destination: launch.place(), ..launch.clone() }, steam, None) {
                Ok(()) => return Ok(()),
                Err(super::super::obelisk_cli::Refused::Wait(wait) | super::super::obelisk_cli::Refused::Settling(wait)) if wait <= Duration::from_secs(100) => std::thread::sleep(wait + Duration::from_secs(1)),
                Err(refused) => return Err(refused.words()),
            }
        }
        Err(tr("VRChat could not be started again yet: press Play in a moment.").into())
    }

    /// The one start of this Mac's VRChat, shared by Home's Play and whoever else starts it.
    pub fn play(&self) -> &Arc<super::super::obelisk_cli::Play> {
        &self.play
    }

    /// The program's library (the engine's records).
    pub fn library(&self) -> &std::path::Path {
        &self.library
    }

    /// Identify the session at confirmation. A new game, or the private add-on's game, cannot take its place.
    #[cfg(target_os = "macos")]
    pub(in crate::controller) fn home_session(&self, pid: u32) -> Option<String> {
        self.play.home_game(&self.library).filter(|game| game.pid == pid).map(|game| game.session)
    }

    /// The same non-forced, session-specific quit for Home's Close and a lost-picture restart.
    pub(in crate::controller) fn close_session(&self, program: &std::path::Path, session: &str) -> Result<(), String> {
        // Asked to quit as its own Quit does, that very session only, never forced.
        let quit = ["steam", "quit", orbiters_core::obelisk::STEAM_APP, "--session", session, "--wait", "60"];
        let mut refused = None;
        let ran = super::super::obelisk_cli::run_for(program, &quit, Duration::from_secs(75), |line| {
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
        let until = Instant::now() + Duration::from_secs(90);
        while self.home_session_running(session) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(500));
        }
        if self.home_session_running(session) {
            return Err(tr("VRChat did not quit in time: quit it yourself, then press Play.").into());
        }
        Ok(())
    }

    /// The program to start the game with, when it is there.
    pub fn program(&self) -> Option<std::path::PathBuf> {
        orbiters_core::obelisk::program(&self.tools)
    }

    /// Home's start of VRChat with `args` through the shared start, at the render scale chosen in Settings (`render`,
    /// 25 to 100 % of the display's drawing resolution, the panel's pixels at most): its launch id, or why not. The
    /// add-on's starts (`start_launch_reserved`) keep the engine's own size, which its coordinates are measured in.
    /// For the Steam account `steam` or not at all, when one is named. In the headset (`vr`) the picture detail is no part of it: the eyes' size is the headset's.
    /// Over Wi-Fi only where the engine does that: such a start is refused, never made over the cable.
    pub(super) fn start_launch(&self, args: &[String], vr: Option<Link>, steam: Option<u64>, ready: Option<EngineStatus>) -> Result<u64, super::super::obelisk_cli::Refused> {
        let program = self.program_to_start()?;
        let render = self.render.load(Ordering::Relaxed);
        #[cfg(target_os = "macos")]
        let sizes = crate::mac_display::sizes();
        #[cfg(not(target_os = "macos"))]
        let sizes: Option<((u32, u32), (u32, u32))> = None;
        let percent = sizes.map(|(backing, panel)| orbiters_core::obelisk::render_percent(render, backing.0, panel.0));
        let status = match ready.filter(|status| status.program == program) {
            Some(status) => status,
            None => self.prepare_engine(&program, &|_| {}, &AtomicBool::new(false)).map_err(super::super::obelisk_cli::Refused::Failed)?,
        };
        #[cfg(unix)]
        let _held;
        let (words, panel);
        let mut options: Vec<&str> = if self.mouse_and_camera.load(Ordering::Relaxed) { status.options.clone() } else { Vec::new() };
        if let Some(link) = vr {
            if !status.vr {
                return Err(super::super::obelisk_cli::Refused::Failed(tr("What runs VRChat on this Mac cannot start it in a headset yet.").into()));
            }
            if link == Link::Wifi && !status.vr_link {
                return Err(super::super::obelisk_cli::Refused::Failed(tr("What runs VRChat on this Mac cannot reach a headset over Wi-Fi yet.").into()));
            }
            #[cfg(unix)]
            let (lobbys, held) = self.lobby.before_start(link);
            #[cfg(unix)]
            {
                _held = held;
            }
            options.extend(link.options());
            if status.vr_quality {
                // (The lobby's own while one runs, which is where this start goes: another would be refused.)
                #[cfg(unix)]
                let quality = lobbys.unwrap_or(*self.vr_quality.locked());
                #[cfg(not(unix))]
                let quality = *self.vr_quality.locked();
                options.extend([orbiters_core::mac_vr::VR_QUALITY, quality.word()]);
            }
            // (An engine that takes none of ours says its own.)
            if status.shows(orbiters_core::mac_vr::WORDS) {
                words = self.write_words(link);
                options.extend(words.as_deref().into_iter().flat_map(|file| [orbiters_core::mac_vr::VR_WORDS, file]));
            }
            // (Whatever the person's switch says: turned on during the game, the overlay finds its place.)
            if status.shows(orbiters_core::mac_vr::OVERLAY) {
                panel = super::super::headset_memory::panel();
                options.extend(panel.as_deref().into_iter().flat_map(|panel| [orbiters_core::mac_vr::VR_PANEL, panel]));
            }
        }
        // (Said, not left out: without it the engine takes the percent kept for the installation. Half on each side for the window beside the headset, which
        // the headset's picture does not come from.)
        let percent = if vr.is_some() { Some(50) } else { percent };
        self.play.start_rendered(&program, &self.library, args, percent, steam, &options)
    }

    pub(super) fn status(&self, program: &std::path::Path, fresh: bool) -> Result<EngineStatus, String> {
        // (A start waits for its answer on a busy Mac, and holds nobody up meanwhile: without one it knows of no headset.)
        let asked = fresh.then(|| super::super::obelisk_cli::host_options(program, STATUS_TO_START));
        let mut said = self.host_options.locked();
        if let Some(status) = said.as_ref().filter(|status| !fresh && status.program == program && status.at.elapsed() < STATUS_FOR) {
            return Ok(status.clone());
        }
        let super::super::obelisk_cli::Offers { options, vr, vr_link, vr_quality, vr_features, repair } = match asked.unwrap_or_else(|| super::super::obelisk_cli::host_options(program, STATUS_LIMIT)) {
            Ok(answer) => answer,
            // No answer is no news: what the same program said before stands, and it is asked again in a while.
            Err(why) => {
                *said = said.take().filter(|status| status.program == program);
                let Some(status) = said.as_mut() else { return Err(why) };
                if status.at.elapsed() >= STATUS_FOR {
                    log_warn!("obelisk-cli: status gave no answer, what it said before stands"); // i18n: not shown (the log)
                }
                status.at = Instant::now().checked_sub(STATUS_FOR - STATUS_AGAIN).unwrap_or_else(Instant::now);
                return if fresh { Err(why) } else { Ok(status.clone()) };
            }
        };
        let status = EngineStatus { program: program.to_path_buf(), at: Instant::now(), options, vr, vr_link, vr_quality, vr_features, repair };
        *said = Some(status.clone());
        Ok(status)
    }

    pub(super) fn prepare_engine(&self, program: &std::path::Path, repair: &dyn Fn(Option<Option<u8>>), stop: &AtomicBool) -> Result<EngineStatus, String> {
        // A press during a repair starts the game once that is over.
        while self.repairing.load(Ordering::Acquire) {
            if stop.load(Ordering::Relaxed) {
                return Err(tr("It is being repaired already.").into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // (Without an answer now, by the last one.)
        let status = self.status(program, true).or_else(|why| self.host_options.locked().clone().filter(|status| status.program == program).ok_or(why)).unwrap_or_else(|_| EngineStatus {
            program: program.to_path_buf(), at: Instant::now(), options: Vec::new(), vr: false, vr_link: false, vr_quality: false, vr_features: Vec::new(), repair: Default::default(),
        });
        let Some(problem) = status.repair.problem() else { return Ok(status) };
        self.repair(program, Some(problem), repair, stop)
    }

    pub(super) fn repair(&self, program: &std::path::Path, problem: Option<orbiters_core::obelisk::EngineProblem>, progress: &dyn Fn(Option<Option<u8>>), stop: &AtomicBool) -> Result<EngineStatus, String> {
        if self.repairing.swap(true, Ordering::AcqRel) {
            return Err(tr("It is being repaired already.").into());
        }
        // (Its files are replaced only while nothing runs on them.)
        #[cfg(unix)]
        let _held = self.lobby.hold();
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
                    let words = super::super::obelisk_cli::engine_words(&problem);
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
    pub fn start_launch_reserved(&self, args: &[String], token: Option<u64>) -> Result<u64, super::super::obelisk_cli::Refused> {
        let program = self.program_to_start()?;
        self.play.start_reserved(&program, &self.library, args, token)
    }
}

/// How long what the engine's `status` said counts, and when it is asked again after it gave no answer.
const STATUS_FOR: Duration = Duration::from_secs(60);
const STATUS_AGAIN: Duration = Duration::from_secs(15);
/// How long `status` may take beside a start, and before one (a Mac that builds or unpacks something answers late).
const STATUS_LIMIT: Duration = Duration::from_secs(5);
const STATUS_TO_START: Duration = Duration::from_secs(30);

/// A code of the engine for the log: those it is known to say, never a text of its own.
pub(in crate::controller) fn code_word(code: &str) -> &'static str {
    // i18n: not shown (a program's codes)
    const KNOWN: [&str; 22] = [
        "vr_not_installed", "vr_update_needed", "no_headset", "headset_offline", "unauthorized", "several_headsets", "unsupported_headset", "headset_app_missing", "vr_busy",
        "vr_unavailable", "vr_no_connection", "vr_failed", "game_running", "already_running", "another_game_running", "busy", "engine_files", "not_signed_in", "sign_in_expired",
        "other_account", "network", "not_paired",
    ];
    if code.is_empty() { "before the engine was asked" } else { KNOWN.into_iter().find(|known| *known == code).unwrap_or("another reason") } // i18n: not shown (the log)
}

impl MacMachine {
    /// The newest launch of the one start, which is Home's and an agent's alike, runs and is an agent's: none of Home's.
    pub(super) fn newest_is_an_agents(&self) -> bool {
        self.play.newest().is_some_and(|l| l.running && !l.over && !self.home_launch.locked().iter().any(|home| home.id == l.id))
    }

    /// Whether the game under launcher `pid` is an agent's.
    pub(super) fn agents(&self, pid: u32) -> bool {
        self.newest_is_an_agents() && self.play.newest().is_some_and(|l| l.launcher == Some(pid))
    }
}

impl MacMachine {
    /// Whether the game under launcher `pid` is one Home started in the headset.
    pub(super) fn in_headset(&self, pid: u32) -> bool {
        #[cfg(target_os = "macos")]
        if self.play.home_game(&self.library).is_some_and(|game| game.pid == pid && game.vr) {
            return true;
        }
        // (Until its record names the game: by the program that follows it.)
        self.play.newest().is_some_and(|l| l.vr && !l.over && (l.launcher == Some(pid) || (l.launcher.is_none() && self.play.program() == Some(pid))))
    }

    /// Whether the newest start was one in the headset.
    pub(super) fn newest_in_headset(&self) -> bool {
        self.play.newest().is_some_and(|l| l.vr)
    }

    /// Whether the engine starts VRChat in a headset, or would once repaired (which a start does first), and whether over Wi-Fi too; `None` while it never answered.
    pub(super) fn vr_offered(&self) -> Option<VrOffered> {
        let status = self.status(&self.program()?, false).ok()?;
        let repaired = |wanted: &str| status.repair.play_options_after_repair.as_ref().is_some_and(|options| options.iter().any(|option| option == wanted));
        Some(VrOffered {
            plays: status.vr || repaired(orbiters_core::mac_vr::VR),
            wifi: status.vr_link || repaired(orbiters_core::mac_vr::VR_LINK),
            panel: status.shows(orbiters_core::mac_vr::PANEL),
            overlay: status.shows(orbiters_core::mac_vr::OVERLAY),
            quality: status.vr_quality || repaired(orbiters_core::mac_vr::VR_QUALITY),
        })
    }

    /// A start in the headset came to nothing.
    pub(super) fn vr_stopped(&self, code: &str, why: &str, wait: Option<u64>) {
        log_info!("VRChat's start: in VR it came to nothing ({code})", code = orbiters_core::app_log::Word(code_word(code))); // i18n: not shown (the log)
        let mut stops = self.vr_stops.locked();
        *stops = (stops.0 + 1, Some(orbiters_core::mac_vr::VrStop { code: code.into(), why: why.into(), wait }));
    }

    /// How many did, and why the last.
    pub(super) fn vr_stops(&self) -> (u64, Option<orbiters_core::mac_vr::VrStop>) {
        self.vr_stops.locked().clone()
    }

    /// The size the game draws the whole screen at, for the render scale of the next start.
    pub(super) fn whole_screen(&self) -> Option<(u32, u32)> {
        #[cfg(target_os = "macos")]
        return crate::mac_display::sizes().map(|(backing, panel)| orbiters_core::obelisk::render_size(self.render.load(Ordering::Relaxed), backing, panel));
        #[cfg(not(target_os = "macos"))]
        None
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
        found.into_iter().map(|pid| (pid, !self.in_headset(pid))).collect()
    }

    fn running_profiles(&self) -> Vec<(u32, bool, Option<u32>)> {
        self.running().into_iter().map(|(pid, desktop)| (pid, desktop, self.profile_of(pid))).collect()
    }

    fn roster(&self) -> Option<Vec<crate::state::VrchatRunShown>> {
        use crate::state::{VrchatDriverShown, VrchatRunShown};
        // Only what its own log said of the very process that runs (its birth with its number).
        let Some(player) = super::super::incident::player().filter(|p| still_born(p.launcher, Some(p.birth))) else { return Some(Vec::new()) };
        #[cfg(target_os = "macos")]
        if !self.play.home_game(&self.library).is_some_and(|g| g.pid == player.launcher && g.birth == player.birth && Some(g.profile) == player.profile) {
            return Some(Vec::new());
        }
        let agents = self.agents(player.launcher);
        Some(vec![VrchatRunShown {
            pid: player.launcher,
            profile: player.profile.unwrap_or(0),
            profile_known: player.profile.is_some(),
            account_id: player.proven().map(str::to_owned),
            account: player.account,
            signed_out: player.signed_out,
            logged: player.logged,
            desktop: Some(!self.in_headset(player.launcher)),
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
        #[cfg(target_os = "macos")]
        return self.play.home_game(&self.library).map(|game| game.pid).filter(|pid| running.contains(pid));
        #[cfg(not(target_os = "macos"))]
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
        #[cfg(target_os = "macos")]
        return super::super::mac_game::log_problem(self.play(), &self.library);
        #[cfg(not(target_os = "macos"))]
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

    fn saved_window(&self) -> Option<SavedWindow> {
        let registry = orbiters_core::proton::Registry::read(&std::fs::read(orbiters_core::obelisk::vrchat_registry(&self.library)).ok()?, r"Software\VRChat\VRChat");
        Some(SavedWindow {
            width: registry.u32("Screenmanager Resolution Width_h182942802")?, // i18n: not shown (a registry value name)
            height: registry.u32("Screenmanager Resolution Height_h2627697771")?, // i18n: not shown (a registry value name)
            mode: registry.u32("Screenmanager Fullscreen mode_h3630240806").unwrap_or(1), // i18n: not shown (a registry value name)
        })
    }

    fn start(&self, args: &[String]) -> Result<(), String> {
        self.start_home(HomeLaunch { args: args.to_vec(), ..HomeLaunch::default() }, None, None).map_err(|refused| refused.words())
    }

    fn start_for(&self, args: &[String], errand: &Errand, ready: Option<EngineStatus>) -> Result<(), String> {
        let launch = HomeLaunch { id: 0, args: args.to_vec(), account: errand.owner().map(str::to_owned), bound: errand.bound, destination: errand.destination.clone(), vr: (errand.mode == LaunchMode::Vr).then(|| *self.vr_link.locked()) };
        let vr = launch.vr.is_some();
        self.start_home(launch, None, ready).map_err(|refused| {
            use super::super::obelisk_cli::Refused;
            let words = refused.words();
            if vr {
                let wait = match refused {
                    Refused::Wait(wait) | Refused::Settling(wait) => Some(wait.as_secs() + 1),
                    _ => None,
                };
                self.vr_stopped("", &words, wait);
            }
            words
        })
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
        let (home, failure) = launches.into_iter().find_map(|home| self.play.take_failure(home.id).map(|f| (home, f)))?;
        let (id, vr) = (home.id, home.vr.is_some());
        self.home_launch.locked().retain(|home| home.id != id);
        // Given up by the person: over, with nothing to say.
        if vr && failure.code == "cancelled" {
            return Some(String::new());
        }
        if matches!(failure.code.as_str(), "not_signed_in" | "sign_in_expired" | "not_installed") {
            self.signed_out.store(true, Ordering::Relaxed);
        }
        if vr {
            self.vr_stopped(&failure.code, &failure.words, None);
        }
        Some(failure.words)
    }

    fn install_engine(&self, progress: &dyn Fn(EngineSetup), stop: &AtomicBool) -> Result<(), String> {
        super::super::obelisk_cli::set_up(&self.tools, progress, stop).map_err(|failure| failure.words)?;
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
        let session = super::super::picture::lost()?;
        // Restart also requires this service's original arguments, including any private place.
        self.home_launch_of(&session).map(|_| session)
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
pub(super) fn log_trouble(dir: &std::path::Path) -> Option<LogTrouble> {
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
pub(super) fn still_born(pid: u32, birth: Option<(u64, u32)>) -> bool {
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
pub(super) const CMD_RETRY: Duration = Duration::from_secs(10);
pub(super) const CMD_TRIES: u32 = 6;

/// What each VRChat process's command line said (REQUEST15 second pass, S4): kept by process id and start time (a reused
/// id is read anew); an unreadable one is asked again every [`CMD_RETRY`], [`CMD_TRIES`] times, not cached for the life
/// of the process (its log may still say its profile through the roster).
#[derive(Default)]
pub struct CmdLines {
    pub(super) seen: HashMap<u32, CmdLine>,
}

#[derive(Clone, Copy)]
pub(super) struct CmdLine {
    pub(super) start: u64,
    pub(super) no_vr: bool,
    pub(super) profile: Option<u32>,
    pub(super) tries: u32,
    pub(super) next: Instant,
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
pub(super) fn runs_with_profiles(machine: &dyn Machine, roster: &[crate::state::VrchatRunShown]) -> Vec<(u32, bool, Option<u32>)> {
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


/// This computer's.
pub(in crate::controller) fn real_machine() -> Arc<dyn Machine> {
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
        let vrchats = super::super::linux_vrchat::running();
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
        system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing()); // not on Windows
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
            _ => super::super::linux_vrchat::start(args),
            // Easy Anti-Cheat's error of the start before is still on the screen: to Steam VRChat runs, and it would start none.
            // VRChat's own launcher does.
            #[cfg(windows)]
            Route::Steam if super::anticheat::look_left() && orbiters_core::vrchat_start::vrchat_launcher().is_some() => orbiters_core::vrchat_start::start_beside(args).map_err(|e| e.to_string()),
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
        return super::super::linux_vrchat::start_beside(args);
        #[cfg(not(target_os = "linux"))]
        orbiters_core::vrchat_start::start_beside(args).map_err(|e| e.to_string())
    }

    fn saved_window(&self) -> Option<SavedWindow> {
        saved_window()
    }

    fn roster_now(&self) -> Option<Vec<crate::state::VrchatRunShown>> {
        let vrchats = super::super::vrchats::vrchats_now();
        let runs = self.roster.locked().scan_whole(&vrchats, self.log_dir().as_deref());
        Some(super::super::vrchats::shown_all(&runs, None, None))
    }

    fn vrchats_seen(&self) -> Option<Arc<super::super::vrchats::Seen>> {
        Some(self.roster.locked().seen())
    }

    #[cfg(windows)]
    fn anticheat(&self) -> Option<orbiters_core::anticheat::Look> {
        orbiters_core::paths::roots().is_none().then(super::anticheat::look)
    }

    #[cfg(windows)]
    fn repair_anticheat(&self) -> Result<(), String> {
        super::anticheat::repair()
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
pub(super) fn saved_window() -> Option<SavedWindow> {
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
pub(super) fn saved_window() -> Option<SavedWindow> {
    super::super::linux_vrchat::saved_window()
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn saved_window() -> Option<SavedWindow> {
    None
}
