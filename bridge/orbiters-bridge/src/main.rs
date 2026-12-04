//! The VRChat bridge: the add-on of Orbiters - N4N0, a program of its own that lets an agent start VRChat in desktop mode, go from
//! private instance to private instance, look at the screen, walk around, take 3D pictures and close the game.
//! `docs/vrchat-bridge.md` tells the whole of it; in short:
//!
//! - The app starts it, over pipes only the two of them have ([`orbiters_addon::wire`]), for accounts the server says have the
//!   `n4n0-vrchat-bridge` feature, and only while Settings has it on. Without both nothing is done ([`keeper`]).
//! - Agents reach it through the app's own front door (127.0.0.1 only, a token, no other `Host` or `Origin`:
//!   [`orbiters_addon::front_door`]); it listens nowhere itself. What it answers there is [`mcp`].
//! - What is the app's (instances, games, the capture, Orbiters) is asked of it ([`orbiters_addon::host`]), and decided there.
//! - The rules of what is done here live in the tools ([`tools`]), between the agent and [`game::Game`]: only a game the bridge
//!   itself started, only strict private instances of the signed-in account, keyboard and mouse only into the foreground game
//!   window, the person's own input pausing everything ([`person`]), and every press bounded and released ([`input`], [`guard`]).
//! - It reads the game's log and window, and sends startup arguments, OSC and ordinary window input. It opens no handle to
//!   the game's process, reads none of its memory, injects nothing, and does nothing around Easy Anti-Cheat.
//! - It also does what the Unity projects tab does ([`projects`]): projects, packages, repositories, Unity's editors, new
//!   projects and copies, the Library move, Orbiters' packages and world uploads, behind the same gate, address and token.

// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use(log_error, log_info, log_warn)]
extern crate orbiters_core;

pub mod capture;
pub mod caps;
use orbiters_addon::shown::{ClientSeen, LogLine, Said};
// It drives a real game window through Windows; the bridge does nothing where VRChat does not run.
#[cfg(all(test, windows))]
mod e2e;
#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod stand;
#[cfg(all(test, windows))]
mod order_tests;
pub mod game;
pub mod guard;
pub mod input;
pub mod journal;
pub mod vr;
pub mod keeper;
pub mod lab;
pub mod mac;
pub mod map;
pub mod map_tool;
pub mod mcp;
pub mod person;
pub mod projects;
mod real_game;
#[cfg(target_os = "macos")]
mod real_mac;
mod real_publish;
#[cfg(not(target_os = "macos"))]
mod real_side;
pub mod sandbox;
pub mod service;
pub mod sessions;
pub mod tools;
pub mod tour;
pub mod win;
mod words;

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    prepare();
    sandboxed()?;
    orbiters_core::panic_log::install();
    let args: Vec<String> = std::env::args().skip(1).collect();
    service::run(&args)
}

/// Started by a sandboxed app (`--hidden --sandbox <folder>`, a developer's test), this program and its helpers keep their files in
/// that folder too: its `config`, `local`, `cache` and `documents`, as the app's own (`ORBITERS_SANDBOX_ROOT`).
fn sandboxed() -> anyhow::Result<()> {
    let Some(root) = std::env::var_os("ORBITERS_SANDBOX_ROOT").filter(|r| !r.is_empty()).map(std::path::PathBuf::from) else { return Ok(()) };
    let roots = orbiters_core::paths::Roots { config: root.join("config"), local_data: root.join("local"), cache: root.join("cache"), documents: root.join("documents") };
    for dir in [&roots.config, &roots.local_data, &roots.cache, &roots.documents] {
        std::fs::create_dir_all(dir)?;
    }
    orbiters_core::paths::set_roots(roots)
}

/// Only Windows' own libraries are looked for from here on, and the process's multithreaded COM apartment is held until it ends
/// (what threads that join none of their own use, `orbiters-desktop`'s `hold_the_mta` tells).
#[cfg(windows)]
fn prepare() {
    // SAFETY: plain calls; the cookie is never handed back, so the apartment lasts as long as the process.
    unsafe {
        let _ = windows::Win32::System::LibraryLoader::SetDefaultDllDirectories(windows::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32);
        let _ = windows::Win32::System::Com::CoIncrementMTAUsage();
    }
}

use orbiters_core::locks::*;
use game::{Failure, Game, OscArg};
use guard::Guard;
use orbiters_addon::host::Standing;
use input::{Held, Hold, Input, Order};
use person::{Heard, OwnInput, Paused, Presence};
use orbiters_i18n::tr;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A client is "connected" this long after its last request: the protocol has no connection to watch.
const CONNECTED_FOR: Duration = Duration::from_secs(60);
/// How many actions the log keeps.
const LOG_LINES: usize = 80;

/// Limits the lab shortens: a fake game starts in a moment.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Instances made at most this often: the API's rules ask for restraint, and VRChat itself kicks people who hop too fast.
    pub instance_every: Duration,
    /// How long a start may take to reach its world (a large world on a first visit downloads for a while).
    pub start_limit: Duration,
    /// How long its VRChat, asked to close, may take to go before the agent is told it did not.
    pub close_limit: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self { instance_every: Duration::from_secs(30), start_limit: Duration::from_secs(240), close_limit: Duration::from_secs(30) }
    }
}

/// A 3D picture the agent took in this run.
#[derive(Clone, Debug)]
pub(crate) struct PictureRecord {
    pub session: PathBuf,
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    pub length_s: u32,
}

/// A start of the game that has not arrived yet.
#[derive(Clone, Debug)]
pub(crate) struct Going {
    pub world_id: String,
    pub instance: String,
    pub since: Instant,
    /// Starting is the next step (the game before it is being closed).
    pub started: bool,
}

/// A private instance the bridge created for a start that did not happen (a close that timed out, a wait it gave up, a
/// launch refused): the next go_to_world to the same world and region in [`KEPT_FOR`] resumes it instead of making
/// another.
#[derive(Clone, Debug)]
pub(crate) struct Kept {
    pub world_id: String,
    pub region: String,
    pub instance: String,
    pub at: Instant,
}

/// How long a [`Kept`] destination is resumed.
pub(crate) const KEPT_FOR: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// What the bridge knows of its own run.
#[derive(Default)]
pub(crate) struct Run {
    /// The destination kept from a start that did not happen.
    pub kept: Option<Kept>,
    /// The VRChat the bridge started: only that one is ever acted on. A VRChat somebody else started is theirs.
    pub pid: Option<u32>,
    /// `pid` is only the main session's candidate: the first VRChat seen after its launch, which may be the person's
    /// own started at the same moment (a new process proves nothing). It becomes the bridge's once it arrives in the
    /// private instance made for this start (nobody else knows that instance); until then nothing is sent to it, and
    /// it is never closed: a candidate that turns up elsewhere, or not at all, is let go, left alone.
    pub candidate: bool,
    /// When `pid`'s process started (the system's list): with the pid, the identity of the bridge's VRChat, checked at every
    /// act. A pid alone can be another process later.
    pub created: Option<u64>,
    /// A VRChat that came up during a start of the bridge's and could never be proven its own: it may be the bridge's,
    /// still running on the account. Said to the agent (get_state) and to the person (the bridge's log); never closed.
    pub unproven: Option<String>,
    /// The bridge asked its VRChat to close (it was somewhere it must not be), when, and why: until the process is seen gone
    /// nothing acts on it and nothing is told; then `event` says why.
    pub closing_out: Option<Closing>,
    /// The last recording this session started (its session folder): the only one the bridge's Stop ends.
    pub recording: Option<std::path::PathBuf>,
    /// A recording this session asked for is starting (its folder not known yet).
    pub starting_picture: bool,
    /// When the bridge last launched this session's VRChat (`None`: one it did not launch, adopted or taken over).
    pub launched_at: Option<Instant>,
    pub going: Option<Going>,
    /// The bridge itself is closing the game: its going away is no news.
    pub closing: bool,
    /// The last time an instance was made.
    pub last_instance: Option<Instant>,
    pub pictures: Vec<PictureRecord>,
    /// The last thing that happened by itself: the game gone, a start that did not arrive.
    pub event: Option<String>,
    /// The worlds this session arrived in (lowercase ids), oldest first: the only ones its agent may label, besides the
    /// one it is in.
    pub been: Vec<String>,
    /// The instance its VRChat arrived in last (`world:number`, [`tools::place_key`]): moved anywhere else not its own
    /// private, the bridge leaves.
    pub placed: Option<String>,
    /// Instances this session was in or asked for before the start under way: what a log still shows of them is the past,
    /// never where a new start landed.
    pub earlier: Vec<String>,
    /// The bridge closed its VRChat because it was somewhere it must not be: its going away is that, not a crash.
    pub leaving: bool,
    /// The last event is such a leaving (`landed_elsewhere`).
    pub left: bool,
    /// The last event is a start that crashed before it arrived (`start_crashed`: a Mac's engine).
    pub crashed: bool,
    /// The window's client size when its VRChat arrived (what `-screen-width` and `-screen-height` asked): the size clicks'
    /// coordinates are for, put back when someone changed it.
    pub size: Option<(u32, u32)>,
    /// A side session's start the bridge gave up on: when, the launch's moment, and where it was going. A VRChat of it that
    /// comes up afterwards is this session's ([`Game::adopt`]), never the person's (2026-11-15 12:25).
    pub given_up: Option<(Instant, std::time::SystemTime, Option<Going>)>,
}

/// The bridge's own VRChat being closed because it was somewhere it must not be (or the person started theirs).
#[derive(Clone, Debug)]
pub(crate) struct Closing {
    pub since: Instant,
    /// What the agent is told once it is gone, and whether it counts as left elsewhere (`landed_elsewhere`).
    pub why: String,
    pub left: bool,
    /// Told already that it did not close in time.
    pub told: bool,
}

/// One VRChat the bridge drives (bridge/sessions.rs): `main`, the app's own, or a side session beside anything else.
pub struct Session {
    /// `main`, or `p<profile>-<random>`: what an agent passes as `session`.
    pub id: String,
    /// VRChat's `--profile` (`None`: main without one, the default).
    pub profile: Option<u32>,
    /// A side session's OSC ports, in and out (`None`: main, on VRChat's defaults).
    pub osc: Option<(u16, u16)>,
    pub game: Arc<dyn Game>,
    /// Lock order in the bridge (read 2026-11-19 for the night2 hang question; nothing checks it but reading): a lock on the
    /// left may be held while one on its right is taken, never the reverse.
    ///
    /// - `Session::action` and `Bridge::opening` are only ever tried (`try_lock`, "busy"): they never wait, so they cannot
    ///   close a cycle; whatever runs under them takes the locks below in this order.
    /// - `Bridge::opening` -> `Bridge::launching` -> `Session::run` (`open_session` -> `launch_side`); `launching` is held
    ///   across a launch (its Easy Anti-Cheat wait), never under `run`.
    /// - `Bridge::sides` -> `Session::run` (`heard`, through `Session::pid`), `Bridge::sides` -> `Session::lease`
    ///   (`session_of`). Never `run` -> `sides`.
    /// - `Session::run` -> leaves only: `Bridge::journal`, `Bridge::log`, and the game's own locks (the lab's `state`). Two
    ///   sessions' `run` at once only in `open_session`'s rename, whose new session nobody else holds yet.
    /// - `Bridge::standing` -> `Bridge::presence`, `Bridge::sides`, a session's turn: the app's words are done one at a time.
    /// - A session's turn to send (`Held::order`) -> `Bridge::presence`, `Session::presence`, `Bridge::last_close`,
    ///   `Bridge::guard` (-> `Held`'s own set), and the game's `osc`, `inject` and `release`. Never two sessions' turns at
    ///   once, and never taken under `run`, `sides` or a presence; a release waits there for the one message going out.
    /// - Nothing that waits is called under `run`: a session's held input coming up (`release_session`: its turn, OSC,
    ///   `SendInput`, the guard's pipe), a window looked for (`GetWindowTextW` sends to the window's thread) or asked to close. Those
    ///   run after `run` is let go, with what must hold meanwhile marked first (`Run::closing_out`).
    /// - Game calls never take a bridge lock (`Game`'s methods and the lab's are leaves).
    pub(crate) run: Mutex<Run>,
    /// One action at a time in this session: a second one is told so rather than waiting behind it.
    pub(crate) action: Mutex<()>,
    pub(crate) held: Held,
    /// The person's own input in this session's window (side sessions): it pauses this session only.
    pub(crate) presence: Mutex<Presence>,
    /// Who drives it, for side sessions.
    pub(crate) lease: Mutex<Option<sessions::Lease>>,
    pub(crate) opened: Instant,
    /// A VR session's sandbox (vr.rs): its VRChat runs in VR, driven by emulated controllers, not keys and clicks.
    pub(crate) vr: Mutex<Option<Arc<dyn vr::VrRig>>>,
    /// A VR session's last screenshot size: `mouse` takes its pixels.
    pub(crate) vr_shot: Mutex<Option<(u32, u32)>>,
}

impl Session {
    pub(crate) fn new(id: &str, profile: Option<u32>, osc: Option<(u16, u16)>, game: Arc<dyn Game>) -> Arc<Self> {
        Arc::new(Self {
            id: id.to_string(),
            profile,
            osc,
            game,
            run: Mutex::default(),
            action: Mutex::new(()),
            held: Held::default(),
            presence: Mutex::default(),
            lease: Mutex::new(None),
            opened: Instant::now(),
            vr: Mutex::new(None),
            vr_shot: Mutex::new(None),
        })
    }

    /// The sandbox of a VR session.
    pub fn vr(&self) -> Option<Arc<dyn vr::VrRig>> {
        self.vr.locked().clone()
    }

    pub fn is_main(&self) -> bool {
        self.osc.is_none()
    }

    /// The VRChat this session started, while it runs.
    /// The VRChat this session owns: never a candidate not proven yet.
    pub fn pid(&self) -> Option<u32> {
        let run = self.run.locked();
        run.pid.filter(|_| !run.candidate)
    }
}

/// Whose turn it is to have the keyboard and the mouse: only one VRChat window can be the foreground, so the steps that
/// need it (keys, clicks, bringing a window forward) take turns between sessions, the one that asked first next.
#[derive(Default)]
pub(crate) struct FocusTurn {
    /// The session holding the turn, and when it last used it.
    holder: Option<(String, Instant)>,
    /// Sessions waiting: when they first asked, and last asked.
    waiting: Vec<(String, Instant, Instant)>,
}

/// A turn not used for this long is free for the next session.
pub(crate) const FOCUS_HOLD: Duration = Duration::from_secs(8);
/// A waiter that stopped asking for this long loses its place.
const FOCUS_WAITER: Duration = Duration::from_secs(30);

impl FocusTurn {
    /// Asks for the turn for `session`: `Ok` with it, or the seconds to wait.
    pub(crate) fn ask(&mut self, session: &str, now: Instant) -> Result<(), u64> {
        self.waiting.retain(|w| now.duration_since(w.2) < FOCUS_WAITER);
        if let Some((holder, used)) = self.holder.clone() {
            if holder == session {
                self.holder = Some((session.to_string(), now));
                return Ok(());
            }
            if now.duration_since(used) < FOCUS_HOLD {
                self.wait(session, now);
                return Err((FOCUS_HOLD - now.duration_since(used)).as_secs() + 1);
            }
        }
        self.wait(session, now);
        // Free: the one that asked first gets it.
        let first = self.waiting.iter().min_by_key(|w| w.1).map(|w| w.0.clone());
        if first.as_deref() == Some(session) {
            self.waiting.retain(|w| w.0 != session);
            self.holder = Some((session.to_string(), now));
            Ok(())
        } else {
            Err(2)
        }
    }

    fn wait(&mut self, session: &str, now: Instant) {
        match self.waiting.iter_mut().find(|w| w.0 == session) {
            Some(w) => w.2 = now,
            None => self.waiting.push((session.to_string(), now, now)),
        }
    }

    /// `session` is done with it (closed, or gone).
    pub(crate) fn leave(&mut self, session: &str) {
        if self.holder.as_ref().is_some_and(|h| h.0 == session) {
            self.holder = None;
        }
        self.waiting.retain(|w| w.0 != session);
    }

    pub(crate) fn holder(&self) -> Option<&str> {
        self.holder.as_ref().map(|h| h.0.as_str())
    }
}

/// A tool call's way of knowing it should end: its client went away, or the service stopped it.
#[derive(Clone)]
pub struct Call {
    client_gone: Arc<AtomicBool>,
    stop_at_start: u64,
}

impl Call {
    pub fn client_gone(&self) -> bool {
        self.client_gone.load(Ordering::Relaxed)
    }
}

/// What releases input if this process dies (guard.rs), while the bridge listens.
#[derive(Default)]
struct Guarding {
    /// It is to be there.
    on: bool,
    guard: Option<Guard>,
}

impl Guarding {
    /// Whether `line` reached it.
    fn tell(&mut self, line: &str) -> bool {
        let told = self.guard.as_mut().is_some_and(|guard| guard.alive() && guard.tell(line).is_ok());
        if !told {
            // One that cannot be told is none: the next that is needed is another.
            self.guard = None;
        }
        told
    }
}

/// The running bridge's state and rules. Lives for as long as the program; [`keeper::Keeper`] opens and closes it.
pub struct Bridge {
    /// The main session's game: the app's own VRChat.
    pub game: Arc<dyn Game>,
    pub(crate) timing: Timing,
    /// The person: their input anywhere on this computer, the hotkey and Settings' Pause.
    pub(crate) presence: Mutex<Presence>,
    pub(crate) own_input: Arc<OwnInput>,
    guard: Mutex<Guarding>,
    /// How often the guard was lost with something down, and no other could be had: what was down came up.
    unguarded: AtomicU64,
    guard_exe: Option<PathBuf>,
    /// The session of before, which tools without `session` act on.
    pub(crate) main: Arc<Session>,
    /// Side sessions, in the order they were opened.
    pub(crate) sides: Mutex<Vec<Arc<Session>>>,
    /// What starts side sessions and knows the computer (`None`: none can be opened).
    pub(crate) opener: Mutex<Option<Arc<dyn game::Opener>>>,
    /// N4N0's world feedback, for the label tools (`None`: they say it is not there).
    pub(crate) feedback: Mutex<Option<Arc<dyn game::Feedback>>>,
    /// What the pause key does.
    pause: Mutex<Option<Arc<dyn Fn() -> Standing + Send + Sync>>>,
    /// The number of the app's latest word on Pause that was gone by ([`Bridge::stand`]).
    standing: Mutex<u64>,
    /// The pause key is being handed to the app: what it says meanwhile is that.
    by_key: AtomicBool,
    /// Publishing pictures, the app's environment and the pictures' files (`None`: those tools say it is not there).
    pub(crate) publish: Mutex<Option<Arc<dyn game::Publish>>>,
    /// The worlds arrived in and the pictures taken, kept across restarts (journal.rs).
    pub(crate) journal: Mutex<journal::Journal>,
    /// One launch of VRChat at a time on this computer: a new VRChat is told apart from the others by appearing after it.
    pub(crate) launching: Mutex<()>,
    /// One open_session at a time: a second call for a profile whose start runs saw no session yet and launched again (BRIDGE-6).
    pub(crate) opening: Mutex<()>,
    pub(crate) focus: Mutex<FocusTurn>,
    log: Mutex<VecDeque<LogLine>>,
    client: Mutex<Option<(String, Instant)>>,
    in_flight: AtomicUsize,
    /// Bumped by every take-over: what started before it ends.
    stops: AtomicU64,
    /// The last close: the person's Stop (`true`) or the bridge's own, and why.
    last_close: Mutex<Option<(bool, String)>>,
    /// The Unity projects tools and their jobs.
    pub projects: projects::Projects,
    /// The worlds' maps from their 3D pictures, and the avatars' moves (map_tool.rs).
    pub(crate) maps: map_tool::Maps,
    /// What this computer's VRChat can be made to do (caps.rs): everything on Windows.
    caps: Mutex<caps::Capabilities>,
}

impl Bridge {
    /// `guard_exe`: the program whose `--bridge-guard` releases input when this process dies (`None` in tests, whose
    /// program is the test harness).
    pub fn new(game: Arc<dyn Game>, guard_exe: Option<PathBuf>) -> Arc<Self> {
        Self::with_timing(game, guard_exe, Timing::default())
    }

    pub fn with_timing(game: Arc<dyn Game>, guard_exe: Option<PathBuf>, timing: Timing) -> Arc<Self> {
        let bridge = Arc::new(Self {
            main: Session::new(sessions::MAIN, None, None, game.clone()),
            game,
            timing,
            presence: Mutex::default(),
            own_input: Arc::default(),
            guard: Mutex::default(),
            unguarded: AtomicU64::new(0),
            guard_exe,
            sides: Mutex::new(Vec::new()),
            opener: Mutex::new(None),
            feedback: Mutex::new(None),
            pause: Mutex::new(None),
            standing: Mutex::new(0),
            by_key: AtomicBool::new(false),
            publish: Mutex::new(None),
            journal: Mutex::default(),
            launching: Mutex::new(()),
            opening: Mutex::new(()),
            focus: Mutex::default(),
            log: Mutex::new(VecDeque::new()),
            client: Mutex::new(None),
            in_flight: AtomicUsize::new(0),
            stops: AtomicU64::new(0),
            last_close: Mutex::new(None),
            projects: projects::Projects::default(),
            maps: map_tool::Maps::default(),
            caps: Mutex::new(caps::Capabilities::here()),
        });
        // The Unity tools look at the person again at the moment they act (verify-n4n0 6).
        let weak = Arc::downgrade(&bridge);
        bridge.projects.set_presence(Arc::new(move || weak.upgrade().and_then(|b| b.paused())));
        bridge
    }

    /// What this computer's VRChat can be made to do.
    pub fn capabilities(&self) -> caps::Capabilities {
        *self.caps.locked()
    }

    /// Another computer's capabilities, for the tests that play a Mac's or a PC's bridge on any computer.
    pub fn set_capabilities(&self, caps: caps::Capabilities) {
        *self.caps.locked() = caps;
    }

    /// Fills in what the bridge itself knows.
    pub fn said_into(&self, said: &mut Said) {
        said.capabilities = self.capabilities();
        said.paused = self.paused_for_status();
        said.client = self.client_seen();
        said.acting = self.in_flight.load(Ordering::Relaxed) > 0;
        said.log = self.log.locked().iter().cloned().collect();
    }

    /// The pause as Settings shows it: which kind, not its countdown, or the state would change every second.
    fn paused_for_status(&self) -> Option<Paused> {
        self.paused().map(|p| match p {
            Paused::Person { .. } => Paused::Person { resumes_in_s: 0 },
            Paused::Held => Paused::Held,
        })
    }

    fn client_seen(&self) -> Option<ClientSeen> {
        let client = self.client.locked();
        client
            .as_ref()
            .map(|(name, at)| ClientSeen { name: name.clone(), connected: at.elapsed() < CONNECTED_FOR || self.in_flight.load(Ordering::Relaxed) > 0 })
    }

    /// A client made a request. `name` is what it calls itself, when it said.
    pub(crate) fn client_heard(&self, name: Option<&str>) {
        let mut client = self.client.locked();
        // What a client calls itself is shown in Settings: a name, not a page.
        let name = name
            .map(|n| n.chars().filter(|c| !c.is_control()).take(64).collect::<String>())
            .or_else(|| client.as_ref().map(|c| c.0.clone()))
            .unwrap_or_else(|| tr("An MCP client").into());
        *client = Some((name, Instant::now()));
    }

    pub fn log(&self, ok: bool, text: impl Into<String>) {
        let mut log = self.log.locked();
        log.push_back(LogLine { at: orbiters_core::visited::now(), text: text.into(), ok });
        while log.len() > LOG_LINES {
            log.pop_front();
        }
    }

    /// Paused on the whole computer: the hotkey, Settings, or the person's input anywhere in the last 30 s. The main session,
    /// and every step that needs the keyboard and the mouse, stop for it.
    pub fn paused(&self) -> Option<Paused> {
        self.presence.locked().paused(Instant::now())
    }

    /// Paused for this session: the main session as [`Bridge::paused`] (as ever); a side session by the hotkey, Settings,
    /// or the person's own input in its window, not by their input elsewhere (OSC and screenshots need nothing of theirs).
    pub fn paused_in(&self, session: &Session) -> Option<Paused> {
        match self.persons(session, false) {
            Some(Paused::Person { .. }) | None if !session.is_main() && session.game.persons_capture_here() => {
                // The person records in this session's VRChat (they chose it on the Capture page): its input waits for them.
                Some(Paused::Person { resumes_in_s: 30 })
            }
            paused => paused,
        }
    }

    /// What of `session`'s the person has, by what they did: its input through the keyboard and the mouse (`computer`), which
    /// waits for them on the whole computer, or its own (OSC).
    fn persons(&self, session: &Session, computer: bool) -> Option<Paused> {
        let now = Instant::now();
        match self.presence.locked().paused(now) {
            Some(paused) if computer || session.is_main() || paused == Paused::Held => Some(paused),
            _ if session.is_main() => None,
            _ => session.presence.locked().paused(now),
        }
    }

    /// `session`'s turn to send, if it may still: nobody took over since `call` began (the hotkey, Settings, the person's own
    /// input, Stop, the bridge's own closing). Looked at under the turn: each of those says so first, and then releases what is
    /// down under the turn too. So what is sent in this one was let before they did, and comes up by them; or is not sent.
    pub(crate) fn its_turn<'s>(&self, session: &'s Session, call: &Call, computer: bool) -> Result<Order<'s>, Failure> {
        let order = session.held.order();
        if call.client_gone() {
            return Err(Self::client_gone());
        }
        if self.stopped_since(call) {
            return Err(self.stopped_failure());
        }
        match self.persons(session, computer) {
            Some(paused) => Err(tools::paused_failure(&paused)),
            None => Ok(order),
        }
    }

    fn client_gone() -> Failure {
        Failure::new("client_gone", "The client disconnected: input was released.", "Call the tool again if this still makes sense.") // i18n: not shown (an AI client reads it in the tool's answer)
    }

    /// Every session, main first.
    pub fn sessions(&self) -> Vec<Arc<Session>> {
        std::iter::once(self.main.clone()).chain(self.sides.locked().iter().cloned()).collect()
    }

    /// What starts side sessions and knows the computer.
    pub fn set_opener(&self, opener: Arc<dyn game::Opener>) {
        *self.opener.locked() = Some(opener);
    }

    pub fn set_feedback(&self, feedback: Arc<dyn game::Feedback>) {
        *self.feedback.locked() = Some(feedback);
    }

    pub fn set_publish(&self, publish: Arc<dyn game::Publish>) {
        *self.publish.locked() = Some(publish);
    }

    /// Keeps the journal in `path` from now on (read from it now).
    pub fn keep_journal(&self, path: &std::path::Path) {
        let (journal, loaded) = journal::Journal::at(path);
        *self.journal.locked() = journal;
        match loaded {
            journal::Loaded::Whole => {}
            journal::Loaded::Aside(aside) => self.log(false, tr!("The record of worlds visited and pictures taken was damaged: what could be read of it is used, and it is kept as it was in {path}.", path = aside.display())),
            journal::Loaded::Not(error) => self.log(false, tr!("The record of worlds visited and pictures taken could not be read ({error}): it stays as it is, and is tried again before anything is added to it.", error = error)),
        }
    }

    /// What the person's listener heard.
    pub fn heard(&self, heard: Heard) {
        match heard {
            Heard::PersonInput => {
                let now = Instant::now();
                self.presence.locked().person_input(now);
                // Their input in a side session's window is theirs to that session: it waits for them.
                for side in self.sides.locked().iter() {
                    if let Some(window) = side.pid().and_then(|pid| side.game.window(pid)) {
                        if side.game.is_foreground(&window) {
                            side.presence.locked().person_input(now);
                        }
                    }
                }
                self.release_all();
            }
            Heard::Hotkey => {
                // The app's own state is the one there is: it tells this bridge ([`Bridge::told`]), and everybody else.
                let pause = self.pause.locked().clone();
                let held = match pause {
                    Some(pause) => {
                        {
                            // No word of the app's is gone by meanwhile ([`Bridge::follow`]).
                            let _one = self.standing.locked();
                            self.by_key.store(true, Ordering::SeqCst);
                            // At once, if that is what it is to be; going on waits for the app's word.
                            if !self.presence.locked().held() {
                                self.set_held(true);
                            }
                        }
                        let word = pause();
                        self.by_key.store(false, Ordering::SeqCst);
                        self.stand(word);
                        word.paused
                    }
                    // Nobody else's (the lab): its own.
                    None => {
                        let held = !self.presence.locked().held();
                        self.set_held(held);
                        held
                    }
                };
                self.log(true, if held { tr("Paused by the hotkey.") } else { tr("Going on: resumed by the hotkey.") });
            }
        }
    }

    /// What the pause key does: the app's pause, for everything it does for this bridge. What the app then says.
    pub fn set_pause(&self, pause: Arc<dyn Fn() -> Standing + Send + Sync>) {
        *self.pause.lock().unwrap() = Some(pause);
    }

    /// Held, or going on: what it held comes up.
    fn set_held(&self, held: bool) {
        {
            let mut presence = self.presence.locked();
            if held {
                presence.set_held(true);
            } else {
                presence.resume();
            }
        }
        self.release_all();
    }

    /// Paused or not as the app's word says, unless a later one was heard (they can come by different ways: an answer, a
    /// command). When this returns, nothing is down from before it.
    pub fn stand(&self, word: Standing) {
        // One at a time: the latest is the last to be done, too.
        let mut heard = self.standing.lock().unwrap();
        if word.revision >= *heard {
            *heard = word.revision;
            self.set_held(word.paused);
        }
    }

    /// Paused or not, as the app's word is by now, however it came: nothing changes, nothing comes up, by one that says the same.
    pub fn follow(&self, word: Standing) {
        let mut heard = self.standing.lock().unwrap();
        // The person's key is on its way to the app, which answers it.
        if word.revision <= *heard || self.by_key.load(Ordering::SeqCst) {
            return;
        }
        *heard = word.revision;
        if self.presence.lock().unwrap().held() != word.paused {
            self.set_held(word.paused);
        }
    }

    /// The person paused, or goes on, in Settings: the app's word of it.
    pub fn told(&self, word: Standing) {
        let held = || self.presence.lock().unwrap().held();
        let before = held();
        self.stand(word);
        let now = held();
        if before != now && !self.by_key.load(Ordering::SeqCst) {
            self.log(true, if now { tr("Paused from Settings.") } else { tr("Going on: resumed from Settings.") });
        }
    }

    /// The app's next word, where there is no app: in the lab and in tests.
    pub fn next_word(&self, paused: bool) -> Standing {
        Standing { revision: *self.standing.lock().unwrap() + 1, paused }
    }

    /// The app pauses it, or has it go on, where there is no app.
    pub fn hold(&self, held: bool) {
        self.told(self.next_word(held));
    }

    /// The person takes control back: everything held comes up, what runs ends, a recording stops, and the game (left as
    /// it is) is not the bridge's any more.
    pub fn take_over(&self, why: &str) {
        self.close_down(why, true);
    }

    /// The bridge closes without the person asking (Orbiters' grant lapsed, a new token, the account or server changed):
    /// what is held comes up and what runs ends as for Stop, but the VRChat it started stays its own, to go on with (or close)
    /// once it listens again (BRIDGE-5).
    pub fn wind_down(&self, why: &str) {
        self.close_down(why, false);
    }

    /// What a call is told that comes while the bridge is closed.
    pub(crate) fn closed_failure() -> Failure {
        Failure::new("bridge_closed", "The bridge is closed in Orbiters - N4N0 now.", "Wait 30 s, then call get_state: the bridge opens again by itself when it can.").retry_after(30) // i18n: not shown (an AI client reads it in the tool's answer)
    }

    /// Why the calls running now were ended: the person's Stop, or the bridge closing by itself.
    pub(crate) fn stopped_failure(&self) -> Failure {
        match self.last_close.locked().clone() {
            Some((false, why)) => Failure::new("bridge_closed", why, "Wait 30 s, then call get_state: the bridge opens again by itself when it can."), // i18n: not shown (an AI client reads it in the tool's answer)
            _ => Failure::new(
                "stopped",
                "The person took control back in Orbiters - N4N0.", // i18n: not shown (an AI client reads it in the tool's answer)
                "Stop here: the person has to turn the bridge on again.", // i18n: not shown (an AI client reads it in the tool's answer)
            ),
        }
    }

    fn close_down(&self, why: &str, by_person: bool) {
        *self.last_close.locked() = Some((by_person, why.to_string()));
        self.stops.fetch_add(1, Ordering::Relaxed);
        self.release_all();
        // A copy, a Library move, a scan or a size ends where it safely can; a package change finishes.
        self.projects.stop_all();
        for session in self.sessions() {
            let (was_running, was_going) = {
                let mut run = session.run.locked();
                // A side session's VRChat stays the bridge's, to be closed by close_session: only what runs ends. The main
                // one's is the person's from their Stop on; a close of the bridge's own keeps it, and where it was going.
                // A candidate never proven is nobody's to stop anything of.
                let owned = run.pid.is_some() && !run.candidate;
                if !by_person {
                    (owned, false)
                } else {
                    if session.is_main() {
                        run.pid = None;
                        run.created = None;
                        run.candidate = false;
                    }
                    (owned, run.going.take().is_some())
                }
            };
            if was_going {
                session.game.hold_reconstructions(false);
            }
            // Only the recording this session started: never one of the person's.
            let capture = session.game.seen().capture;
            let mine = {
                let run = session.run.locked();
                run.starting_picture || (capture.session.is_some() && capture.session == run.recording)
            };
            if was_running && mine && matches!(capture.state.as_str(), "starting" | "recording" | "paused") {
                session.game.stop_picture();
            }
            // A side picture had the app: it goes back to the person's VRChat now (BRIDGE-4).
            session.game.give_back();
        }
        self.log(true, why.to_string());
    }

    /// Starts telling the guard; called when the service starts listening.
    pub(crate) fn start_guard(&self) -> Result<(), String> {
        let Some(exe) = &self.guard_exe else { return Ok(()) };
        let guard = Guard::spawn(exe).map_err(|e| tr!("The input guard did not start: {error}", error = e))?;
        *self.guard.locked() = Guarding { on: true, guard: Some(guard) };
        Ok(())
    }

    /// Ends the guard; called when the service stops listening, with everything released.
    pub(crate) fn stop_guard(&self) {
        *self.guard.locked() = Guarding::default();
    }

    /// Whether the guard knows `line` (true where there is to be none: a lab's, a test's).
    fn tell_guard(&self, line: &str) -> bool {
        self.guard_exe.is_none() || self.guard.locked().tell(line)
    }

    /// The guard is there. One that ended has another in its place, which knows what is down by now; without one, nothing may
    /// go down. Never called in a session's turn: starting one takes its time.
    fn guard_ready(&self) -> Result<(), Failure> {
        let Some(exe) = &self.guard_exe else { return Ok(()) };
        {
            let mut guarding = self.guard.locked();
            if !guarding.on {
                return Err(Self::guard_gone());
            }
            if guarding.guard.as_mut().is_some_and(Guard::alive) {
                return Ok(());
            }
            guarding.guard = None;
        }
        let started = Guard::spawn(exe);
        let targets: Vec<(Arc<Session>, Option<std::net::SocketAddr>)> = self.sessions().into_iter().map(|s| (s.clone(), s.game.osc_target())).collect();
        let mut guarding = self.guard.lock().unwrap();
        match started {
            Ok(guard) if guarding.on => {
                guarding.guard = Some(guard);
                // What went down since the last one ended, or before. What comes up meanwhile is told after this; what goes down, too.
                let target = targets.iter().find(|(s, _)| s.is_main()).and_then(|(_, t)| *t);
                let target = target.map(|t| format!("target {t}")); // i18n: not shown (what the guard reads)
                let down = targets.iter().flat_map(|(s, t)| s.held.down().into_iter().map(|hold| format!("down {}", Self::guard_words(&hold, *t)))); // i18n: not shown (what the guard reads)
                let lines: Vec<String> = target.into_iter().chain(down).collect();
                if lines.iter().all(|line| guarding.tell(line)) {
                    return Ok(());
                }
            }
            Ok(_) => {}
            Err(e) => {
                drop(guarding);
                self.log(false, tr!("The input guard did not start: {error}", error = e));
            }
        }
        Err(Self::guard_gone())
    }

    fn guard_gone() -> Failure {
        Failure::new(
            "input_guard_gone",
            "What releases input if Orbiters - N4N0 ends is not running, and did not start again: nothing is pressed without it.", // i18n: not shown (an AI client reads it in the tool's answer)
            "Try once more in a minute. If it stays so, tell the person: turning the bridge off and on in Settings starts it anew.", // i18n: not shown (an AI client reads it in the tool's answer)
        )
        .retry_after(60)
    }

    /// Brings up everything that is down, in every session.
    pub fn release_all(&self) {
        for session in self.sessions() {
            self.release_session(&session);
        }
    }

    /// Brings up what is down in one session, in its turn.
    pub(crate) fn release_session(&self, session: &Session) {
        let order = session.held.order();
        let holds = order.take_all();
        self.lift_now(&order, session, &holds);
    }

    /// Sends `holds` up, which are not known as down any more. The guard hears of it afterwards: what it would bring up too if
    /// this process died meanwhile is harmless.
    fn lift_now(&self, _order: &Order<'_>, session: &Session, holds: &[Hold]) {
        // Each with where it went, which is forgotten once it is up.
        let lines: Vec<String> = holds.iter().map(|hold| format!("up {}", Self::guard_line(session, hold))).collect(); // i18n: not shown (what the guard reads)
        for hold in holds {
            if let Some((address, rest)) = hold.osc_rest() {
                let _ = session.game.osc_up(address, rest);
            }
            if let Some(up) = hold.up() {
                self.own_input_sent();
                session.game.release(&[up]);
                self.own_input_sent();
            }
        }
        for line in &lines {
            self.tell_guard(line);
        }
    }

    /// `hold` goes down, as `send` sends it: known as down, here and by the guard, before anything of it goes out. However it
    /// ends, the caller brings it up ([`Bridge::come_up`]).
    pub(crate) fn go_down(&self, order: &Order<'_>, session: &Session, hold: &Hold, until: Instant, send: impl FnOnce() -> Result<(), Failure>) -> Result<(), Failure> {
        order.press(hold.clone(), until);
        if !self.tell_guard(&format!("down {}", Self::guard_line(session, hold))) { // i18n: not shown (what the guard reads)
            // Nothing of it went: it is not down.
            order.lift(hold);
            return Err(Self::guard_gone());
        }
        send()
    }

    /// Those of `holds` that are still down come up: what a takeover released is not sent up again.
    pub(crate) fn come_up(&self, session: &Session, holds: &[Hold]) {
        let order = session.held.order();
        let down: Vec<Hold> = holds.iter().filter(|hold| order.lift(hold)).cloned().collect();
        self.lift_now(&order, session, &down);
    }

    /// The guard's line for a hold: an OSC one names where it goes (each session has its own input port).
    fn guard_line(session: &Session, hold: &Hold) -> String {
        Self::guard_words(hold, session.game.osc_target())
    }

    fn guard_words(hold: &Hold, target: Option<std::net::SocketAddr>) -> String {
        match (hold.osc_rest(), target) {
            (Some(_), Some(target)) => format!("{} @{target}", hold.guard_line()), // i18n: not shown (what the guard reads)
            _ => hold.guard_line(),
        }
    }

    /// What the listener does a few times a second: nothing stays down past its time, and the games' comings and goings
    /// are followed.
    pub fn tick(&self) {
        let now = Instant::now();
        if let Some(opener) = self.opener.locked().clone() {
            opener.set_main(self.main.pid());
        }
        // What is down is only down while something brings it up if this process dies.
        if self.sessions().iter().any(|s| !s.held.is_empty()) && self.guard_ready().is_err() {
            self.unguarded.fetch_add(1, Ordering::SeqCst);
            self.release_all();
        }
        for session in self.sessions() {
            if session.held.overdue(now) {
                self.release_session(&session);
                self.log(false, tr("Input was still down past its time: released."));
            }
            session.game.tick();
            // A VR session's sandbox turn ends by itself after 10 quiet minutes: kept while the session lives.
            if let Some(rig) = session.vr() {
                rig.keep();
            }
            self.follow_game(&session);
        }
    }

    pub(crate) fn begin_call(&self, client_gone: Arc<AtomicBool>) -> Call {
        self.in_flight.fetch_add(1, Ordering::Relaxed);
        Call { client_gone, stop_at_start: self.stops.load(Ordering::Relaxed) }
    }

    pub(crate) fn end_call(&self) {
        self.in_flight.fetch_sub(1, Ordering::Relaxed);
    }

    pub(crate) fn stopped_since(&self, call: &Call) -> bool {
        self.stops.load(Ordering::Relaxed) != call.stop_at_start
    }

    /// Presses `holds` for `seconds`, then brings them up, or as soon as the client goes away, the person takes over, or
    /// (`still_ok`, asked a few times a second) what allowed it stops being so. The end of this function has nothing down
    /// from it, however it ends.
    pub(crate) fn press_for(
        &self,
        session: &Session,
        call: &Call,
        holds: &[(Hold, Option<OscArg>, Option<Input>)],
        seconds: Duration,
        window: Option<&game::GameWindow>,
        still_ok: &dyn Fn() -> Result<(), Failure>,
    ) -> Result<Duration, Failure> {
        /// Everything comes up when this goes, a panic included.
        struct Lifted<'a> {
            bridge: &'a Bridge,
            session: &'a Session,
            holds: Vec<Hold>,
        }
        impl Drop for Lifted<'_> {
            fn drop(&mut self) {
                self.bridge.come_up(self.session, &self.holds);
            }
        }
        self.guard_ready()?;
        self.tell_guard_target();
        let unguarded = self.unguarded.load(Ordering::SeqCst);
        let begin = Instant::now();
        let until = begin + seconds;
        let mut lifted = Lifted { bridge: self, session, holds: Vec::new() };
        for (hold, osc, key) in holds {
            let order = self.its_turn(session, call, window.is_some())?;
            lifted.holds.push(hold.clone());
            self.go_down(&order, session, hold, until, || {
                if let Hold::OscButton(address) | Hold::OscAxis(address) = hold {
                    session.game.osc(address, osc.unwrap_or(OscArg::Int(1)))?;
                }
                if let (Some(key), Some(window)) = (key, window) {
                    self.send_own(&order, session, window, &[*key])?;
                }
                Ok(())
            })?;
        }
        let mut looked = begin;
        while Instant::now() < until {
            if call.client_gone() {
                return Err(Self::client_gone());
            }
            if self.stopped_since(call) {
                return Err(self.stopped_failure());
            }
            if self.unguarded.load(Ordering::SeqCst) != unguarded {
                return Err(Self::guard_gone());
            }
            // Keys need the person away from the whole computer; OSC only from this session's window.
            if let Some(paused) = if window.is_some() { self.paused() } else { self.paused_in(session) } {
                return Err(tools::paused_failure(&paused));
            }
            if looked.elapsed() > Duration::from_millis(200) {
                looked = Instant::now();
                still_ok()?;
            }
            // A person's input is heard on another thread and released at once: this only ends the call.
            std::thread::sleep(Duration::from_millis(10).min(until.saturating_duration_since(Instant::now())));
        }
        Ok(begin.elapsed())
    }

    /// Sends input into the game as our own. Said before as well as after: the raw input of `SendInput` wakes the thread that
    /// hears the person at once, and told only afterwards, that thread took the bridge's own click for the person's, and paused it
    /// for 30 s after each click and key in the first run on the real game (2026-11-06).
    pub(crate) fn send_own(&self, _order: &Order<'_>, session: &Session, window: &game::GameWindow, input: &[Input]) -> Result<(), Failure> {
        self.own_input_sent();
        let sent = session.game.inject(window, input);
        self.own_input_sent();
        sent
    }

    /// Our own input is going out, or just went (see [`person::OwnInput`]).
    pub(crate) fn own_input_sent(&self) {
        #[cfg(windows)]
        // SAFETY: a plain query.
        self.own_input.sent(unsafe { windows::Win32::System::SystemInformation::GetTickCount() });
    }

    /// Tells the guard where the main session's OSC goes (a side session's lines name their own).
    pub(crate) fn tell_guard_target(&self) {
        if let Some(target) = self.main.game.osc_target() {
            self.tell_guard(&format!("target {target}")); // i18n: not shown (what the guard reads)
        }
    }
}

/// The person-hearing thread's callback.
pub fn hear_person(bridge: &Arc<Bridge>) -> Option<person::Listener> {
    let weak = Arc::downgrade(bridge);
    person::listen(bridge.own_input.clone(), move |heard| {
        if let Some(bridge) = weak.upgrade() {
            bridge.heard(heard);
        }
    })
}
