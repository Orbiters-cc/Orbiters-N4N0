//! The VRChat bridge's game on a Mac (`docs/vrchat-bridge.md`, "On a Mac"): VRChat under Obelisk's engine, started through
//! the start Home's Play shares (`obelisk_cli::Play`, `MacMachine`), and known by that one launch only.
//!
//! - **One verified game.** What the bridge reads is bound to its own launch: the launch id the shared start gave, the Game
//!   session (its UUID, from the program or the engine's record) and the engine's launcher process with its birth time.
//!   Its log is the one VRChat began after that launch whose own argument list names the instance made for it; its window
//!   is the engine window server's (the launcher's own child `wsd`). A VRChat started from Home, or found after a restart
//!   of the service, is the person's: seen as running, never read, looked at or closed.
//! - **Start and renderer evidence.** A join in the log is not a working game (2026-11-22 19:54: the graphics went 7 s in and
//!   VRChat still logged its join). Arrival needs the game's window on screen, and the engine's log is followed from the
//!   launch on: its graphics server dropping the game (`VTEST_CLIENT_ERROR_CONTEXT_LOST`) is `renderer_lost`.
//! - **Close is graceful and session-specific:** `steam quit <app> --session <uuid>` (obelisk-cli 0.1.3), never `--force`.
//! - Everything else (instances, worlds, labels, publishing, reconstructions) is the app's, as on Windows
//!   ([`RealGame`]); input, OSC and 3D pictures are refused before they get here by the bridge's capabilities.

use super::game::{CaptureSeen, Failure, Find, Game, GameWindow, Identity, LaunchPlan, OscArg, PictureFiles, Seen, Shot, WorldPage};
use super::input::Input;
use super::mac::{self as native, MacWindow};
use super::real_game::{common_failure, RealGame};
use crate::addon::host::{GameHandle, Host, LaunchSeen, LeaseHandle, Refusal, Seat, Start, To};
use orbiters_core::mac_process::process;
use orbiters_core::obelisk;
use orbiters_core::settings::{Photo3dLength, PictureMode};
use orbiters_core::vrchat_log::LogWatcher;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// How much of the engine's log is read at one look, at most: the rest is read at the next looks, never skipped.
const ENGINE_LOG_LOOK: usize = 8 << 20;
/// How often the windows and the engine's log are looked at, at most: `seen` is asked many times a second while waiting.
const LOOK_EVERY: Duration = Duration::from_millis(700);
/// How often the bridge looks for a VRChat that is not its own, while none of its own runs.
const OTHERS_EVERY: Duration = Duration::from_secs(1);
/// The game draws while the frames it presented or showed grew within this (the engine counts shown frames every 2 s; its
/// window server says its presents every 60 of them or so, about every 3 s at the game's usual rate).
const DRAWING_WITHIN: Duration = Duration::from_secs(15);

/// When process `pid` started (Unix seconds), while it runs.
fn birth(pid: u32) -> Option<u64> {
    process(pid).map(|p| p.birth.0)
}

/// The engine's window server the launcher `launcher` started (its child `wsd`), with its birth.
fn window_server(launcher: u32) -> Option<(u32, (u64, u32))> {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing());
    let pid = system
        .processes()
        .values()
        .find(|p| p.parent() == Some(sysinfo::Pid::from_u32(launcher)) && p.name().to_string_lossy() == "wsd")
        .map(|p| p.pid().as_u32())?;
    let found = process(pid).filter(|p| p.parent == launcher)?;
    Some((pid, found.birth))
}

/// Which file a path is now (device, inode), to tell it from one put at its path since.
fn file_key(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt as _;
    (meta.dev(), meta.ino())
}

pub(crate) use orbiters_core::vrchat_head::log_of_launch;

/// Whether the log's world state says the local player arrived in the destination of the launch link `link` (its world
/// and instance exactly): after the last join, never between it and the local player's arrival.
pub(crate) fn arrived_at(world: &orbiters_core::vrchat_log::WorldState, link: Option<&str>) -> bool {
    let (Some(link), Some(world_id), Some(instance)) = (link, world.world_id.as_deref(), world.instance.as_deref()) else { return false };
    world.in_world && world.arrived && super::game::launch_link(world_id, instance) == link
}

/// Whether a Game session's record names the running launcher `pid` born at `birth` (seconds, microseconds) as its game:
/// the same process, not one that took its number since.
fn record_names(record: &obelisk::SessionRecord, pid: u32, birth: (u64, u32)) -> bool {
    !record.over() && record.game == Some(pid) && record.game_birth == Some(birth)
}

/// Whether the game's log at its path is still the file it was (`key`, `len` bytes at the last look), whole: the same file,
/// not shorter. Replaced, cut or gone, what it said is no longer this start's.
fn log_continues(key: (u64, u64), len: u64, now: ((u64, u64), u64)) -> bool {
    now.0 == key && now.1 >= len
}

/// The bridge's own game, verified: its Game session, the engine's launcher with its birth as the session's record
/// names them, and the launcher's own window server with its birth. Any of them changing ends the association.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ident {
    session: String,
    launcher: u32,
    birth: (u64, u32),
    wsd: Option<(u32, (u64, u32))>,
    /// When the session's record last said it is this game: read again at most every [`LOOK_EVERY`].
    verified: Instant,
}

/// The engine's log of this start, held open from the moment it was found (a new file each start): read whole, in order,
/// whatever later happens at its path.
struct EngineLog {
    file: std::fs::File,
    read: u64,
    /// The end of the last read, kept so that a line cut there is still found.
    tail: Vec<u8>,
    /// The most presents its window server said so far (`neptune unixlib wsi (wsd): <n> presents`).
    presents: Option<u64>,
    /// The size of the guest's last swapchain: what the game renders now (finding 10).
    swapchain: Option<(u32, u32)>,
    /// The windows its window server says it shows, and the last line not whole yet.
    windows: native::EngineWindows,
    line: Vec<u8>,
}

/// Whether the game draws: the frames its Game session's record says it has shown, as they grow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drawing {
    /// No count yet, or one that lost its continuity: nothing proven either way.
    Unknown,
    /// The count grew within [`DRAWING_WITHIN`].
    Yes,
    /// The count stopped growing.
    Stalled,
}

/// What the frames say at `now`: the shown frames of the Game session's record (`continuous` while counted whole, last grown
/// at `shown_grew`) and the presents of this start's window server (last grown at `presents_grew`). Either growing is a game
/// that draws. A covered window or a locked screen shows nothing while the game still presents, so only both stalled is a
/// frozen game, and only when the presents are known.
pub(crate) fn drawing(continuous: Option<bool>, shown_grew: Option<Instant>, presents_grew: Option<Instant>, now: Instant) -> Drawing {
    let recent = |at: Option<Instant>| at.is_some_and(|at| now.duration_since(at) <= DRAWING_WITHIN);
    if (continuous == Some(true) && recent(shown_grew)) || recent(presents_grew) {
        Drawing::Yes
    } else if presents_grew.is_some() {
        Drawing::Stalled
    } else {
        Drawing::Unknown
    }
}

#[derive(Default)]
struct Mine {
    /// The bridge's start, as the app made it, and its launch link.
    launch: Option<GameHandle>,
    at: Option<SystemTime>,
    link: Option<String>,
    /// The engine's log file at the launch (the previous start's): the one found after it is this start's.
    engine_before: Option<(u64, u64)>,
    engine: Option<EngineLog>,
    /// The verified game.
    ident: Option<Ident>,
    /// This start's own VRChat log (its arguments name the launch link), which file it is and how long it was at the last
    /// look, and its follower. Lost (replaced, cut, unreadable): all of it is forgotten, and with it the place.
    log: Option<PathBuf>,
    log_key: Option<(u64, u64)>,
    log_len: u64,
    args: Option<Vec<String>>,
    watcher: Option<LogWatcher>,
    /// The frames shown so far (the record's `shown`), when they last grew, and whether they are still counted whole.
    shown: Option<u64>,
    grew: Option<Instant>,
    continuous: Option<bool>,
    /// The presents its window server said, and when they last grew.
    presents: Option<u64>,
    presents_grew: Option<Instant>,
    /// The last look at the windows and the engine's log.
    looked: Option<Instant>,
    window: Option<MacWindow>,
    /// Each arrival authorized (this launch's held log, its own destination, the local player in it, drawing) is
    /// numbered: a screenshot taken under one is delivered only under the same.
    arrivals: u64,
    authorized: bool,
}

impl Mine {
    /// The game's own log can no longer be followed: what it said is forgotten (place, arguments).
    fn lose_log(&mut self) {
        self.authorized = false;
        self.log = None;
        self.log_key = None;
        self.log_len = 0;
        self.args = None;
        self.watcher = None;
    }

    /// Another game, or the association broken: nothing of the last one is kept.
    fn forget_game(&mut self) {
        self.authorized = false;
        self.ident = None;
        self.window = None;
        self.shown = None;
        self.grew = None;
        self.continuous = None;
        self.presents = None;
        self.presents_grew = None;
        self.looked = None;
    }
}

pub(super) struct MacGame {
    real: RealGame,
    host: Arc<dyn Host>,
    mine: Mutex<Mine>,
    /// The shared start reserved by [`Game::admit_start`] for the next launch, until it is made or given back.
    reserved: Mutex<Option<LeaseHandle>>,
    /// Another's VRChat as it was last looked for, and when.
    others: Mutex<Option<(Instant, Option<u32>)>>,
}

impl MacGame {
    pub(super) fn new(host: Arc<dyn Host>, exe: PathBuf) -> Self {
        Self { real: RealGame::new(host.clone(), exe), host, mine: Mutex::default(), reserved: Mutex::default(), others: Mutex::default() }
    }

    /// The bridge's own launch as the shared start says it now.
    fn launch(&self) -> Option<LaunchSeen> {
        let game = self.mine.lock().unwrap().launch.clone()?;
        self.host.game(&game).ok()?.launch
    }

    /// The bridge's own game while it runs: its launcher, verified with its Game session's record (the launcher's process
    /// and birth as the engine recorded them); a launch whose session is not named is not proven.
    fn own_launcher(&self) -> Option<u32> {
        let launch = self.launch().filter(|l| l.running && !l.over);
        let mut mine = self.mine.lock().unwrap();
        let Some((session, pid)) = launch.and_then(|l| Some((l.session?, l.launcher?))) else {
            mine.forget_game();
            return None;
        };
        let Some(now) = process(pid) else {
            mine.forget_game();
            return None;
        };
        let cached = mine.ident.as_ref().is_some_and(|i| i.session == session && i.launcher == pid && i.birth == now.birth);
        if cached && mine.ident.as_ref().is_some_and(|i| i.verified.elapsed() < LOOK_EVERY) {
            return Some(pid);
        }
        // The engine's record is read again: a session that ended, or names another game now, owns nothing.
        let library = obelisk::library(&obelisk::home());
        let record = obelisk::session_record_of(&library, &session);
        let named = match &record {
            Ok(Some(record)) => record_names(record, pid, now.birth),
            // Not readable this moment (being rewritten whole): the association stands only as long as it was just proven.
            Err(_) => cached && mine.ident.as_ref().is_some_and(|i| i.verified.elapsed() < LOOK_EVERY * 4),
            Ok(None) => false,
        };
        if !named {
            mine.forget_game();
            return None;
        }
        if cached {
            if let (Some(ident), Ok(Some(_))) = (mine.ident.as_mut(), &record) {
                ident.verified = Instant::now();
            }
            return Some(pid);
        }
        mine.forget_game();
        mine.ident = Some(Ident { session, launcher: pid, birth: now.birth, wsd: None, verified: Instant::now() });
        Some(pid)
    }

    /// [`Self::others_game`] for the bridge's own look, ten times a second while nobody plays through it: every session
    /// record the engine ever wrote is read for it, so at most every [`OTHERS_EVERY`]. Whoever decides on a start asks anew.
    fn others_game_lately(&self) -> Option<u32> {
        let mut lately = self.others.lock().unwrap();
        match *lately {
            Some((at, found)) if at.elapsed() < OTHERS_EVERY => found,
            _ => {
                let found = self.others_game(None);
                *lately = Some((Instant::now(), found));
                found
            }
        }
    }

    /// A VRChat that is not the bridge's: Home's, the person's own, one left from before a restart of the service.
    fn others_game(&self, own: Option<u32>) -> Option<u32> {
        self.host.state().others.into_iter().find(|pid| Some(*pid) != own)
    }

    /// Follows the bridge's own start: its log, its window, its frames, the engine's word on its graphics.
    fn look(&self, launcher: u32, library: &Path) {
        let mut mine = self.mine.lock().unwrap();
        // Its own VRChat log: found once, then held to be the same file, read in whole.
        if let Some(path) = mine.log.clone() {
            let now = std::fs::metadata(&path).ok().map(|m| (file_key(&m), m.len()));
            match (mine.log_key, now) {
                (Some(key), Some(now)) if log_continues(key, mine.log_len, now) => mine.log_len = now.1,
                _ => mine.lose_log(),
            }
        } else if let (Some(at), Some(link)) = (mine.at, mine.link.clone()) {
            if let Some((log, args)) = log_of_launch(&obelisk::vrchat_log_dir(library), at, &link) {
                if let Ok(meta) = std::fs::metadata(&log) {
                    mine.watcher = Some(LogWatcher::of_file(log.clone()));
                    mine.log_key = Some(file_key(&meta));
                    mine.log_len = meta.len();
                    mine.log = Some(log);
                    mine.args = Some(args);
                }
            }
        }
        if let Some(watcher) = mine.watcher.as_mut() {
            watcher.poll();
        }
        // The follower reads the very file whose arguments were verified, or nothing of it counts.
        let held = mine.watcher.as_ref().map(|w| (w.lost(), w.held()));
        if let Some((lost, held)) = held {
            if lost || held.is_some_and(|h| Some(h) != mine.log_key) {
                mine.lose_log();
            }
        }
        if mine.looked.is_some_and(|at| at.elapsed() < LOOK_EVERY) {
            return;
        }
        mine.looked = Some(Instant::now());
        // Its window server: the launcher's own child, the same process as when it was found.
        let wsd = mine.ident.as_ref().and_then(|i| i.wsd).filter(|(pid, born)| process(*pid).is_some_and(|p| p.parent == launcher && p.birth == *born)).or_else(|| window_server(launcher));
        if let Some(ident) = mine.ident.as_mut() {
            if ident.wsd != wsd {
                ident.wsd = wsd;
                mine.window = None;
            }
        }
        mine.window = wsd.and_then(|(pid, _)| native::game_window(&native::windows(), pid));
        // Its frames, from its own Game session's record.
        if let Some(session) = mine.ident.as_ref().map(|i| i.session.clone()) {
            // Not readable this time: the count is not known now, and nothing changes.
            if let Ok(Some(record)) = obelisk::session_record_of(library, &session) {
                match record.shown {
                    Some(shown) => {
                        if grown(mine.shown, shown.frames) {
                            mine.grew = Some(Instant::now());
                        }
                        mine.shown = Some(mine.shown.map_or(shown.frames, |before| before.max(shown.frames)));
                        // Once lost, continuity does not come back.
                        mine.continuous = Some(shown.continuous && mine.continuous != Some(false));
                    }
                    None => mine.continuous = mine.continuous.filter(|c| !c),
                }
            }
        }
        // The engine's log of this start: held open once found, read in order, never skipped.
        if mine.engine.is_none() {
            if let Ok(file) = std::fs::File::open(obelisk::engine_log(&obelisk::home())) {
                let key = file.metadata().ok().map(|m| file_key(&m));
                if key.is_some() && key != mine.engine_before {
                    mine.engine = Some(EngineLog { file, read: 0, tail: Vec::new(), presents: None, swapchain: None, windows: Default::default(), line: Vec::new() });
                }
            }
        }
        let read = mine.engine.as_mut().and_then(|engine| {
            read_engine_log(engine);
            engine.presents
        });
        {
            if let Some(presents) = read {
                // The first count read (a backlog, or the first line) is where it stands, not a growth; a smaller count is
                // a new swapchain counting from its own 0: its new base, not a growth.
                if grown(mine.presents, presents) {
                    mine.presents_grew = Some(Instant::now());
                }
                mine.presents = Some(presents);
            }
        }
    }

    /// The bridge's own window, while its game runs: shown by its verified window server, as listed now.
    fn own_window(&self, pid: u32) -> Option<MacWindow> {
        if self.own_launcher() != Some(pid) {
            return None;
        }
        let mine = self.mine.lock().unwrap();
        let (wsd, _) = mine.ident.as_ref()?.wsd?;
        let window = mine.window?;
        (window.owner == wsd).then_some(window)
    }

    /// Whether the window `id` is shown by the bridge's own verified window server now (checked again right before a
    /// capture: a window id names whatever window has it).
    fn window_is_ours(&self, id: u32) -> bool {
        let Some(pid) = self.own_launcher() else { return false };
        let Some((wsd, born)) = self.mine.lock().unwrap().ident.as_ref().and_then(|i| i.wsd) else { return false };
        // The very window chosen as the game's (not any window of the window server: its splash, a crash box).
        process(wsd).is_some_and(|p| p.parent == pid && p.birth == born) && native::game_window(&native::windows(), wsd).is_some_and(|w| w.id == id)
    }

    /// The title bar of the game's window `window`, in points: the window's own, as its window server says it; else from
    /// the size the game renders (`swapchain`) and the frame when they say it; else none.
    fn title_of(&self, window: &MacWindow, swapchain: Option<(u32, u32)>) -> f64 {
        let (scale, display) = (native::scale_of(window), native::display_frame(window));
        let covers = native::title_points(window, display) == 0.0;
        let said = self.mine.lock().unwrap().engine.as_ref().and_then(|e| e.windows.title((window.width, window.height), scale, covers));
        native::title_cut(said, swapchain.and_then(|(_, h)| native::title_from_guest(window.height, scale, h)))
    }

    /// Asks the program to quit the bridge's own game session, as the game's own Quit does: never forced.
    fn quit(&self) -> Result<(), Failure> {
        let gone = || Failure::new("vrchat_not_running", "The VRChat this bridge started is gone.", "Call get_state."); // i18n: not shown (an AI client reads it)
        let game = self.mine.lock().unwrap().launch.clone().ok_or_else(gone)?;
        self.host.close_game(&game).map_err(|refusal| match refusal {
            Refusal::GameGone => gone(),
            Refusal::NotYours => Failure::new("not_started_by_bridge", "The VRChat running now is not the one this bridge started, so it was not asked to close.", "Leave it alone and tell the person."), // i18n: not shown
            Refusal::ProgramTooOld => Failure::new(
                "close_failed",
                "What runs VRChat on this Mac is too old to close only the bridge's own game, so nothing was asked to close.", // i18n: not shown (an AI client reads it)
                "Tell the person: they can quit VRChat themselves; Orbiters - N4N0 gets a newer version at its next start.", // i18n: not shown
            ),
            Refusal::NotSetUp => Failure::new("close_failed", "What runs VRChat on this Mac is not there.", "Tell the person."), // i18n: not shown
            Refusal::CloseFailed(why) => Failure::new("close_failed", why, "Call get_state; if VRChat still runs, tell the person: they can quit VRChat themselves."), // i18n: not shown
            other => common_failure(&other).unwrap_or_else(|| Failure::new("close_failed", format!("{other:?}"), "Tell the person.")), // i18n: not shown
        })
    }
}

/// Whether a count grew: from one already read of this launch, never from none (a first count, even 0, proves nothing).
pub(crate) fn grown(before: Option<u64>, now: u64) -> bool {
    before.is_some_and(|before| now > before)
}

/// Reads what the held engine log gained since the last read, up to [`ENGINE_LOG_LOOK`] at a time (the rest next time).
/// Whether the game's graphics went is the follower's one decision (`picture::of`).
fn read_engine_log(engine: &mut EngineLog) {
    let len = engine.file.metadata().map_or(0, |m| m.len());
    if len <= engine.read || engine.file.seek(SeekFrom::Start(engine.read)).is_err() {
        return;
    }
    let mut bytes = std::mem::take(&mut engine.tail);
    let before = bytes.len();
    let _ = (&mut engine.file).take(ENGINE_LOG_LOOK as u64).read_to_end(&mut bytes);
    engine.read += (bytes.len() - before) as u64;
    for piece in bytes[before..].split_inclusive(|b| *b == b'\n') {
        engine.line.extend_from_slice(piece);
        if piece.ends_with(b"\n") {
            let line = std::mem::take(&mut engine.line);
            engine.windows.read(&String::from_utf8_lossy(&line));
        } else if engine.line.len() > 1 << 16 {
            engine.line.clear();
        }
    }
    let text = String::from_utf8_lossy(&bytes);
    // the last count said (each swapchain counts from its own 0: the largest would hide a new one's growth)
    engine.presents = obelisk::presents_last(&text).or(engine.presents);
    engine.swapchain = obelisk::swapchain_last(&text).or(engine.swapchain);
    // A line cut at the end is read again with what follows.
    engine.tail = bytes[bytes.len().saturating_sub(256)..].to_vec();
}

impl Game for MacGame {
    fn seen(&self) -> Seen {
        let base = self.real.base(&self.host.state());
        let library = obelisk::library(&obelisk::home());
        let mut seen = Seen {
            log_found: obelisk::vrchat_log_dir(&library).is_dir(),
            vrchat_user: base.vrchat_user,
            reconstruction: base.reconstruction,
            queue: base.queue,
            queue_waits_for: base.queue_waits_for,
            // The app's capture follows the VRChat on the network on a Mac, never this one: nothing of it is this game's.
            capture: CaptureSeen { state: "idle".into(), ..Default::default() },
            ..Default::default()
        };
        let own = self.own_launcher();
        let lost = self.launch().is_some_and(|l| l.lost);
        match own {
            Some(launcher) => {
                self.look(launcher, &library);
                let mine = self.mine.lock().unwrap();
                seen.running = true;
                seen.pid = Some(launcher);
                let drawn = drawing(mine.continuous, mine.grew, mine.presents_grew, Instant::now());
                // Lost only when the engine says so (or the game ends): frames that stop for a while (a long load, a
                // suspended compositor) are no proof of drawing, which keeps the arrival from being given, and no loss.
                // The one decision Home and the incident capture use too, of this very session (a quit accepted is none).
                seen.renderer_lost = lost;
                seen.desktop_mode = mine.args.as_ref().map(|a| a.iter().any(|x| x == "--no-vr"));
                let mut mine = mine;
                let link = mine.link.clone();
                let window = mine.window.is_some();
                let mut authorized = false;
                if let Some(watcher) = mine.watcher.as_ref().filter(|w| w.caught_up() && !w.lost() && w.held().is_some()) {
                    let world = &watcher.state;
                    seen.world_id = world.world_id.clone();
                    seen.world_name = world.world_name.clone();
                    seen.instance = world.instance.clone();
                    // In a world only once the local player arrived in this launch's own destination, as its own held log
                    // says, while its window is on screen and its frames grow.
                    authorized = arrived_at(world, link.as_deref()) && window && drawn == Drawing::Yes;
                    seen.in_world = authorized;
                    seen.local_player = world.local_player.clone();
                    seen.others = world.others();
                    seen.avatar_name = world.avatar_name.clone().or_else(|| world.local_player.as_ref().and_then(|me| world.avatars.get(me).cloned()));
                }
                if authorized && !mine.authorized {
                    mine.arrivals += 1;
                }
                mine.authorized = authorized;
                seen.arrival = authorized.then_some(mine.arrivals);
            }
            None => {
                // The bridge's start that never ran, or ended: why, for the agent.
                if let Some(launch) = self.launch().filter(|l| !l.running) {
                    seen.start_failed = launch.failure.or_else(|| {
                        launch.ended.map(|(seconds, frames)| format!("VRChat ended after {} s with {} frames shown.", seconds.map_or("?".into(), |s| s.to_string()), frames.map_or("?".into(), |f| f.to_string()))) // i18n: not shown (an AI client reads it)
                    });
                }
                if let Some(pid) = self.others_game_lately() {
                    // The person's (or one this run of the service did not start): running, and nothing else read.
                    seen.running = true;
                    seen.pid = Some(pid);
                }
            }
        }
        seen
    }

    fn camera_open(&self) -> Option<bool> {
        None
    }

    fn capture_kit(&self) -> Option<bool> {
        None
    }

    fn create_private_instance(&self, world: &str, region: &str) -> Result<String, Failure> {
        self.real.create_private_instance(world, region)
    }

    fn find_worlds(&self, find: &Find, page: usize) -> Result<WorldPage, Failure> {
        self.real.find_worlds(find, page)
    }

    fn launch(&self, plan: &LaunchPlan) -> Result<(), Failure> {
        let link = super::game::launch_link(&plan.world_id, &plan.instance);
        let engine_before = std::fs::metadata(obelisk::engine_log(&obelisk::home())).ok().map(|m| file_key(&m));
        let at = SystemTime::now();
        let lease = self.reserved.lock().unwrap().take();
        let to = self.real.made(&plan.world_id, &plan.instance).map(To::Made).ok_or_else(|| super::real_game::start_failure(Refusal::NotYours));
        let to = match to {
            Ok(to) => to,
            Err(failure) => {
                if let Some(lease) = lease {
                    let _ = self.host.abandon_start(&lease);
                }
                return Err(failure);
            }
        };
        let start = Start { seat: Seat::Shared { profile: plan.profile }, to, width: plan.width, height: plan.height };
        let id = self.host.start_game(lease, &start).map_err(|refusal| match refusal {
            Refusal::StartUnderWay => Failure::new("vrchat_starting", "A VRChat is starting already on this Mac (from Orbiters' Home, or another start).", "Wait a minute, then call get_state."), // i18n: not shown
            other => start_failure(other),
        })?;
        *self.mine.lock().unwrap() = Mine { launch: Some(id), at: Some(at), link: Some(link), engine_before, ..Default::default() };
        Ok(())
    }

    fn admit_start(&self, own_running: bool) -> Result<(), Failure> {
        self.release_start();
        let own = self.mine.lock().unwrap().launch.clone().filter(|_| own_running);
        // Reserved, not only looked at: from here no other start (Home's) is made until this one is or is given back.
        match self.host.reserve_start(own.as_ref()) {
            Ok(lease) => {
                *self.reserved.lock().unwrap() = Some(lease);
                Ok(())
            }
            // No Mac's machine here: nothing to reserve.
            Err(Refusal::NotHere) => Ok(()),
            Err(Refusal::StartUnderWay) => Err(Failure::new("vrchat_starting", "A VRChat is starting already on this Mac (from Orbiters' Home, or another start), so no instance was made.", "Wait a minute, then call get_state.")), // i18n: not shown (an AI client reads it)
            Err(refusal) => Err(start_failure(refusal)),
        }
    }

    fn release_start(&self) {
        if let Some(lease) = self.reserved.lock().unwrap().take() {
            let _ = self.host.abandon_start(&lease);
        }
    }

    fn start_ready(&self) -> Option<Duration> {
        self.host.start_ready()
    }

    fn launch_args(&self, pid: u32) -> Option<Vec<String>> {
        // Only this start's own log, read for its own launcher: never an intention, always what VRChat itself received.
        (self.own_launcher() == Some(pid)).then(|| self.mine.lock().unwrap().args.clone()).flatten()
    }

    fn identity(&self, pid: u32) -> Identity {
        match birth(pid) {
            Some(start) => Identity::Running(start),
            None => Identity::Gone,
        }
    }

    fn window(&self, pid: u32) -> Option<GameWindow> {
        let window = self.own_window(pid)?;
        // The bridge's own starts are at 100 % (said to the engine explicitly): the game's pixels are the content's (R2).
        // What the game renders is read from this start's own log (its last swapchain) when it is there; the window's
        // title bar from that size and the frame, else from whether the frame covers its display.
        let swapchain = self.mine.lock().unwrap().engine.as_ref().and_then(|e| e.swapchain);
        let scale = native::scale_of(&window);
        let title = self.title_of(&window, swapchain);
        let (width, height) = swapchain.unwrap_or_else(|| native::guest_pixels(&window, scale, title, 100));
        Some(GameWindow { handle: window.id as isize, width, height })
    }

    /// Its exact window in front of every other: the frontmost ordinary window is this one, shown by its window server.
    fn is_foreground(&self, window: &GameWindow) -> bool {
        u32::try_from(window.handle).is_ok_and(|id| native::front_window() == Some(id) && self.window_is_ours(id))
    }

    /// Nothing on a Mac: no input is sent to the game there, so its window is never brought in front of the person's.
    fn bring_forward(&self, _window: &GameWindow) {}

    /// The bridge's own Game session is asked to quit, whatever window was named (a game whose graphics went may have
    /// none): the session, not a window, is what is checked.
    fn close(&self, _window: &GameWindow) -> Result<(), Failure> {
        self.quit()
    }

    fn capture(&self, window: &GameWindow, max_width: u32) -> Result<Shot, Failure> {
        if native::screen_recording() != Some(true) {
            return Err(Failure::new(
                "screen_recording_not_allowed",
                "macOS does not let Orbiters - N4N0 record the screen, so VRChat's window cannot be looked at.", // i18n: not shown (an AI client reads it)
                "Tell the person: in Orbiters - N4N0's Settings, Experimental, VRChat bridge, press Allow screen recording (or allow Orbiters - N4N0 in System Settings, Privacy & Security, Screen Recording), then quit and reopen Orbiters - N4N0.", // i18n: not shown
            ));
        }
        if native::screen_locked() {
            return Err(Failure::new(
                "screen_locked",
                "The Mac's screen is locked: macOS does not let VRChat's window be drawn meanwhile, so its picture would be black.", // i18n: not shown (an AI client reads it)
                "Try again in a minute (the person has to unlock the Mac first), or tell them.", // i18n: not shown
            )
            .retry_after(60));
        }
        // The window id is checked again right before the picture: it must still be shown by this game's window server.
        let id = u32::try_from(window.handle).ok().filter(|id| self.window_is_ours(*id)).ok_or_else(|| {
            Failure::new("not_started_by_bridge", "That window is no longer this bridge's VRChat's, so it was not looked at.", "Call get_state.") // i18n: not shown (an AI client reads it)
        })?;
        let frame = self.mine.lock().unwrap().window;
        let owner = self.mine.lock().unwrap().ident.as_ref().and_then(|i| i.wsd);
        let png = native::capture_png(id).map_err(|e| Failure::new("screenshot_failed", format!("macOS did not give the window's picture: {e}"), "Call get_state; try again in a moment."))?; // i18n: not shown
        // The window may have changed hands while it was captured: the picture is kept only if it is still this game's.
        let still = self.window_is_ours(id) && self.mine.lock().unwrap().ident.as_ref().and_then(|i| i.wsd) == owner;
        if !still {
            return Err(Failure::new("not_started_by_bridge", "That window stopped being this bridge's VRChat's while it was looked at, so the picture was not kept.", "Call get_state.")); // i18n: not shown (an AI client reads it)
        }
        let image = image::load_from_memory(&png).map_err(|e| Failure::new("screenshot_failed", e.to_string(), "Try again in a moment."))?.to_rgba8(); // i18n: not shown
        // The title bar is the system's, not the game's: the picture is the content, as clicks and VRChat count it.
        let swapchain = self.mine.lock().unwrap().engine.as_ref().and_then(|e| e.swapchain);
        let top = frame.map_or(0, |f| native::title_rows(image.height(), f.height, self.title_of(&f, swapchain))).min(image.height().saturating_sub(1));
        let (width, height) = (image.width(), image.height() - top);
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for row in top..image.height() {
            for x in 0..width {
                let p = image.get_pixel(x, row).0;
                pixels.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
        }
        super::capture::encode(&super::capture::Bgra { width, height, pixels }, max_width).map_err(|e| Failure::new("screenshot_failed", e, "Try again in a moment.")) // i18n: not shown
    }

    fn osc(&self, _address: &str, _value: OscArg) -> Result<(), Failure> {
        Err(not_here())
    }

    fn wear(&self, _avatar_id: &str) -> Result<(), Failure> {
        Err(not_here())
    }

    fn osc_target(&self) -> Option<std::net::SocketAddr> {
        None
    }

    fn inject(&self, _window: &GameWindow, _input: &[Input]) -> Result<(), Failure> {
        Err(not_here())
    }

    fn release(&self, _input: &[Input]) {}

    fn take_picture(&self, _length: Photo3dLength, _mode: PictureMode) -> Result<(), Failure> {
        Err(not_here())
    }

    fn stop_picture(&self) {}

    fn picture_files(&self, session: &Path) -> PictureFiles {
        self.real.picture_files(session)
    }

    fn hold_reconstructions(&self, hold: bool) {
        self.real.hold_reconstructions(hold);
    }

    fn favorite_groups(&self) -> Result<Vec<(String, String)>, Failure> {
        self.real.favorite_groups()
    }
}

/// What starts sessions and knows this computer, on a Mac (docs/vrchat-bridge.md's "Trait dispositions"): no side
/// session, one VRChat at a time, the engine's own roster (the verified launchers the shared start and the engine's records
/// name), and nothing of Windows' (no Easy Anti-Cheat service to probe, no launcher left to end, no executable names).
pub(super) struct MacOpener {
    host: Arc<dyn Host>,
}

impl MacOpener {
    pub(super) fn new(host: Arc<dyn Host>) -> Self {
        Self { host }
    }

    fn running(&self) -> Vec<u32> {
        let state = self.host.state();
        state.games.unwrap_or_default().into_iter().map(|g| g.pid).chain(state.others).collect()
    }
}

impl super::game::Opener for MacOpener {
    fn side(&self, _session: &str, _profile: u32, _osc: (u16, u16)) -> Result<std::sync::Arc<dyn Game>, Failure> {
        Err(not_here())
    }

    fn forget(&self, _session: &str) {}

    fn rename(&self, _from: &str, _to: &str) {}

    fn vrchat_pids(&self) -> Vec<u32> {
        self.running()
    }

    fn others_profiles(&self) -> Vec<u32> {
        // Which profile another's is on is not the bridge's to know: each counts on the default one, the bridge's own.
        self.running().iter().map(|_| 0).collect()
    }

    fn eac(&self) -> super::sessions::Eac {
        super::sessions::Eac { service: "ABSENT".into(), driver: "ABSENT".into(), vrchat_runs: !self.running().is_empty(), launcher_runs: false, delete_pending: false } // i18n: not shown (states as Windows' sc names them)
    }

    fn memory_free(&self) -> Option<u64> {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        Some(system.available_memory())
    }

    fn limit(&self) -> usize {
        1
    }

    /// The engine's launcher whose window server owns the frontmost ordinary window, when that is one of the VRChats here.
    fn foreground_pid(&self) -> Option<u32> {
        let front = native::front_window()?;
        let windows = native::windows();
        let owner = windows.iter().find(|w| w.id == front)?.owner;
        // Only the game's own window counts (a splash or a crash box of the same window server does not).
        if native::game_window(&windows, owner).is_none_or(|w| w.id != front) {
            return None;
        }
        let launcher = process(owner)?.parent;
        self.running().contains(&launcher).then_some(launcher)
    }

    fn vrchats(&self) -> serde_json::Value {
        serde_json::Value::Array(
            self.running()
                .into_iter()
                .map(|_| serde_json::json!({ "profile": null, "account": null, "world_name": null, "desktop": true, "camera_open": null, "driven_by": null, "pictures_here": false }))
                .collect(),
        )
    }
}

/// A start held by the wait after an early end, `wait` still to go.
fn start_wait_failure(wait: Duration) -> Failure {
    Failure::new(
        "start_wait",
        format!("VRChat ended early {} s ago on this Mac; a start this soon after one makes Easy Anti-Cheat fail, so nothing was made or started.", (obelisk::AFTER_EARLY_END.saturating_sub(wait)).as_secs()), // i18n: not shown (an AI client reads it)
        format!("Wait {} s, then call go_to_world again.", wait.as_secs().max(1)), // i18n: not shown
    )
    .retry_after(wait.as_secs().max(1))
}

/// Why a start was not made, as the agent reads it.
fn start_failure(refusal: Refusal) -> Failure {
    if let Some(failure) = common_failure(&refusal) {
        return failure;
    }
    match refusal {
        Refusal::StartWait(wait) => start_wait_failure(wait),
        Refusal::StartRecords(wait) => records_failure(wait),
        Refusal::ProgramTooOld => Failure::new(
            "start_failed",
            "What runs VRChat on this Mac is too old for the bridge, so nothing was made or started.", // i18n: not shown (an AI client reads it)
            "Tell the person: Orbiters - N4N0 gets a newer version a little after it starts; reopen it, then call go_to_world again.", // i18n: not shown
        ),
        Refusal::NotSetUp | Refusal::NotHere => Failure::new("vrchat_not_installed", "VRChat is not set up on this Mac.", "Ask the person to set it up from Orbiters - N4N0's Home."), // i18n: not shown
        Refusal::AccountUnknown => Failure::new(
            "game_account_unknown",
            "VRChat's default profile on this Mac is not known to be signed in with the VRChat account signed in in Orbiters - N4N0, so no private instance goes to it.", // i18n: not shown (an AI client reads it)
            "Ask the person to press Play on Home on profile 0, without a place, and to sign in there with that account once; then try again.", // i18n: not shown
        ),
        Refusal::StartFailed(why) => Failure::new("start_failed", format!("VRChat did not start: {why}"), "Ask the person to look at Orbiters - N4N0's Home."), // i18n: not shown
        other => Failure::new("start_failed", format!("{other:?}"), "Call get_state."), // i18n: not shown (an AI client reads it)
    }
}

/// A start held by a record of the engine's that cannot be read: a wait while it may still be a start's, else the person.
fn records_failure(wait: Option<Duration>) -> Failure {
    match wait {
        Some(wait) => Failure::new(
            "start_wait",
            "A record of an earlier VRChat start on this Mac cannot be read, so whether it ended early is not known yet and nothing was made or started.", // i18n: not shown (an AI client reads it)
            format!("Wait {} s, then call go_to_world again.", wait.as_secs().max(1)), // i18n: not shown
        )
        .retry_after(wait.as_secs().max(1)),
        None => Failure::new(
            "start_blocked",
            "VRChat cannot be started on this Mac until a damaged record of its engine is set aside.", // i18n: not shown (an AI client reads it)
            "Tell the person: Orbiters - N4N0's Home shows the record and a Set aside button.", // i18n: not shown
        ),
    }
}

/// What a Mac's game answers for what its capabilities already refuse (a second line of defence).
fn not_here() -> Failure {
    super::caps::Capabilities::MAC.refusal("walk", &serde_json::Value::Null).unwrap_or_else(|| Failure::new("not_on_this_computer", "Not on this computer.", "Tell the person.")) // i18n: not shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_s_own_log_is_the_one_that_names_its_link() {
        let dir = std::env::temp_dir().join(format!("orbiters-mac-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let since = SystemTime::now() - Duration::from_secs(1);
        let link = "vrchat://launch?ref=orbiters.cc&id=wrld_1:2~private(usr_1)~region(eu)~nonce(n)";
        let head = |args: &[&str]| {
            let mut text = format!("2026.11.22 20:45:07 Debug      -  Launching with args: {}\n", args.len());
            for a in args {
                text.push_str(&format!("2026.11.22 20:45:07 Debug      -  Arg: {a}\n"));
            }
            text
        };
        // As VRChat under the engine wrote it on 2026-11-22: the exe, Steam's --no-vr, then ours in order.
        std::fs::write(dir.join("output_log_2026-11-22_20-45-03.txt"), head(&["Z:\\opt\\game\\VRChat.exe", "--no-vr", "-screen-fullscreen", "0", link])).unwrap();
        std::fs::write(dir.join("output_log_2026-11-22_20-50-00.txt"), head(&["Z:\\opt\\game\\VRChat.exe", "--no-vr"])).unwrap();
        let (log, args) = log_of_launch(&dir, since, link).expect("its own log");
        assert!(log.ends_with("output_log_2026-11-22_20-45-03.txt"));
        assert_eq!(args.last().map(String::as_str), Some(link));
        assert_eq!(log_of_launch(&dir, since, "vrchat://launch?ref=orbiters.cc&id=wrld_1:3"), None, "a log naming another instance is not this start's");
        assert_eq!(log_of_launch(&dir, SystemTime::now() + Duration::from_secs(60), link), None, "a log from before the start is not this start's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The verifier's cases: the launcher is the record's only with its recorded birth (a reused process number is not),
    /// and a log replaced or cut ends what its follower said.
    #[test]
    fn only_the_recorded_launcher_and_its_own_whole_log_are_the_bridge_s() {
        let record = |phase: &str| obelisk::SessionRecord { id: "s".into(), phase: phase.into(), game: Some(33466), seconds: None, frames: None, game_birth: Some((1795387812, 431)), shown: None, quit_accepted: None, account: None, supervisor: None, log_failed: false };
        assert!(record_names(&record("Running"), 33466, (1795387812, 431)));
        assert!(!record_names(&record("Running"), 33466, (1795387812, 432)), "the same number, another process");
        assert!(!record_names(&record("Running"), 33467, (1795387812, 431)));
        assert!(!record_names(&record("Finished"), 33466, (1795387812, 431)), "a session that ended owns nothing");
        let no_birth = obelisk::SessionRecord { game_birth: None, ..record("Running") };
        assert!(!record_names(&no_birth, 33466, (1795387812, 431)), "a record that does not say its birth proves nothing");
        assert!(log_continues((1, 7), 100, ((1, 7), 150)));
        assert!(!log_continues((1, 7), 100, ((1, 8), 150)), "another file at its path");
        assert!(!log_continues((1, 7), 100, ((1, 7), 40)), "cut shorter");
    }

    /// B1: a screenshot's arrival is this launch's exact destination with its local player in it, never the join before
    /// it (loading, spawning), never another instance of the same world, never with no launch link.
    #[test]
    fn arrival_is_the_launch_s_own_destination_with_its_local_player() {
        use orbiters_core::vrchat_log::{LogEvent, WorldState};
        let world = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";
        let ours = "11~private(usr_8784f94a-27ed-4a3b-9c1d-112233445566)~region(eu)~nonce(a)";
        let link = crate::bridge::game::launch_link(world, ours);
        let mut state = WorldState::default();
        state.apply(&LogEvent::Joining { world_id: world.into(), instance: ours.into(), at: None });
        assert!(!arrived_at(&state, Some(&link)), "Joining: loading");
        state.apply(&LogEvent::JoinedRoom { name: "W".into() });
        assert!(!arrived_at(&state, Some(&link)), "joined, spawning: not arrived");
        state.apply(&LogEvent::LocalPlayer { name: "Me".into() });
        assert!(arrived_at(&state, Some(&link)));
        assert!(!arrived_at(&state, None), "no launch of the bridge's");
        assert!(!arrived_at(&state, Some(&crate::bridge::game::launch_link(world, "12~private(usr_8784f94a-27ed-4a3b-9c1d-112233445566)~region(eu)~nonce(b)"))), "another instance");
        state.apply(&LogEvent::Joining { world_id: world.into(), instance: "12~private(usr_x)~region(eu)".into(), at: None });
        state.apply(&LogEvent::LocalPlayer { name: "Me".into() });
        assert!(!arrived_at(&state, Some(&link)), "moved on: the old destination is not where it is");
    }

    /// The game draws while its frames grow; a count that stopped is a frozen window, one without continuity is unknown.
    #[test]
    fn a_window_is_drawn_only_while_its_frames_grow() {
        let now = Instant::now();
        let (fresh, old) = (Some(now - Duration::from_secs(2)), Some(now - Duration::from_secs(40)));
        assert_eq!(drawing(Some(true), fresh, old, now), Drawing::Yes, "shown frames growing");
        assert_eq!(drawing(Some(true), old, fresh, now), Drawing::Yes, "covered, or the screen locked: presented, not shown");
        assert_eq!(drawing(Some(true), old, old, now), Drawing::Stalled, "neither: a frozen game");
        assert_eq!(drawing(Some(false), Some(now), None, now), Drawing::Unknown, "a log that lost its continuity, no presents known");
        assert_eq!(drawing(None, None, None, now), Drawing::Unknown, "no count yet");
        // M6: a first count (0, or a backlog's) is where it stands; only a later, larger one is drawing.
        assert!(!grown(None, 0) && !grown(None, 6452), "a first count proves nothing");
        assert!(!grown(Some(10), 10) && grown(Some(10), 11));
        // As this Mac's engine wrote them on 2026-11-22 23:56.
        let log = "neptune unixlib wsi (wsd): 6420 presents (4599 shown events), last 60: interval avg 55.840 ms\nneptune unixlib wsi (wsd): alive: 6452 presents, 4599 shown events, 7286 drains\nwsd: window 1 overlay: frame held 183.3 ms\n";
        assert_eq!(obelisk::presents_said(log), Some(6452));
        assert_eq!(obelisk::presents_said("nothing"), None);
        // Finding: each swapchain counts its own presents; the last count is where the current one stands.
        assert_eq!(obelisk::presents_last(log), Some(6452));
        assert_eq!(obelisk::presents_last("neptune unixlib wsi (wsd): 9000 presents (0 shown events)\nguest swapchain: created\nneptune unixlib wsi (wsd): 60 presents (0 shown events)\n"), Some(60));
    }
}
