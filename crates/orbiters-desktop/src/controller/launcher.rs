//! N4N0 as a VRChat launcher (REQUEST10), the controller side: what Home's friends list, profile modal, invite card and
//! Play buttons read (`Snapshot::launcher`, an [`orbiters_core::launcher::LauncherState`]) and the [`Action`]s they send.
//!
//! - Signed in to VRChat in N4N0 (Settings > VRChat account): every friend (pages of 100, a second apart), the
//!   favourite friend groups, the invites, invite requests and boops waiting; VRChat's pipeline (one websocket),
//!   open since the first answer, keeps it all live. A full read again only when the pipeline comes back after a cut, or every 30 minutes.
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
pub(super) const LOG_STILL: Duration = Duration::from_secs(10 * 60);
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
    /// Why the last start failed after `start` returned, told once; empty for one the person gave up.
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
    /// What Easy Anti-Cheat shows of a start now; `None` where it starts no VRChat (a Mac, Linux).
    fn anticheat(&self) -> Option<orbiters_core::anticheat::Look> {
        None
    }
    /// Opens Easy Anti-Cheat's own installer, for the person to repair it with.
    fn repair_anticheat(&self) -> Result<(), String> {
        Err(tr("There is nothing to repair on this computer.").into())
    }
    /// Installs what the engine is made of again; `progress` hears how far it is. Blocks until done or not (in the
    /// person's words).
    fn repair_engine(&self, _progress: &dyn Fn(Option<u8>), _stop: &AtomicBool) -> Result<(), String> {
        Err(tr("There is nothing to repair on this computer.").into())
    }
}


mod anticheat;
mod errand;
mod launch;
mod machine;
mod notes;
mod pages;
mod person;
mod social;
mod sync;
mod vr;

pub use anticheat::{line as held_line, said as held_said, title as held_title};
pub use errand::Errand;
#[allow(unused_imports)]
pub use machine::{game_profiles, route, CmdLines, EngineStatus, HomeLaunch, MacMachine, RealMachine, Route};
pub(super) use machine::real_machine;
pub use pages::read_signed_in;

use errand::*;
#[cfg(unix)]
pub(super) use machine::code_word;
use machine::*;

/// What the launcher keeps besides the published state.
pub(super) struct Runtime {
    /// The account the state was read for (`None`: the local databases), and the Orbiters member.
    loaded_for: Option<Option<String>>,
    loaded_by: Option<Stamp>,
    /// Whether VRChat was used through another computer at the last look; none before the first.
    through: Option<bool>,
    loaded_at: Option<Instant>,
    /// The read of the list under way, or cut and waiting for its next try (`pages`).
    reading: Option<pages::Paged>,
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
    /// What a person's window read (batch 1239), and the groups being left.
    person: person::Kept,
    /// The account's own notes about people (batch 1260).
    notes: notes::Notes,
    /// What was put away here, kept in `launcher-dismissed.json` (`super::dismissals`); read once, before the first list shows.
    dismissed: Option<super::dismissals::Dismissals>,
    /// The boops "Dismiss all" just put away, and when: its Undo brings them back for [`UNDO_FOR`].
    undo: Option<(Vec<orbiters_core::launcher::Boop>, Instant, Source)>,
    pipeline: Option<Arc<AtomicBool>>,
    /// Whether the last one opened waits for this computer's network.
    pipeline_waiting: Arc<orbiters_core::pipeline::Waiting>,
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
    /// Its starts and Easy Anti-Cheat (`anticheat`).
    eac: anticheat::Guard,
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
    /// `vr status` is being asked.
    looking_vr: bool,
    /// The pairing of a headset under way: what ends it, and where the digits go.
    pairing_vr: Option<(Arc<AtomicBool>, std::sync::mpsc::Sender<orbiters_core::mac_vr::PairCode>)>,
    /// When a newer release of the Mac's program is looked for again; none before the first time.
    newer_engine: Option<Instant>,
    /// How often in a row it was not known or not got: asked ever later.
    newer_engine_failed: u32,
    /// A release was got in this run, and its parts for the headset not yet.
    vr_parts_due: bool,
    /// When the address of the headset app's invitation is asked for again; none before the first time.
    invited: Option<Instant>,
    /// Starts under way, by profile (Home's Play and profile choice, Go there, an agent's): each claims its
    /// profile from before the start until a VRChat on it is seen, or [`PROFILE_HELD`] passed (REQUEST15 fix B4).
    starting: Vec<Claim>,
    claims_made: u64,
    /// The start asked for last, as it was asked for: what "Try again" makes anew.
    asked_last: Option<Errand>,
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
    /// It was that, or an answer that VRChat is out of service: the connection coming (back) says nothing against either, and the
    /// next try keeps its time.
    put_off: bool,
    /// The end of the last look, by both clocks: a gap far longer than the looks' pace is a computer that slept.
    looked: Option<(Instant, i64)>,
    /// What the page was last told (for the log: each change once).
    told: Option<Behind>,
}

/// Whether `source` is the list of another VRChat account than `user`. (Nobody's, or another tool's copy, while that account's
/// friends are coming in, is none: what is read of the account meanwhile is written there, by [`super::vrchat_scope`]'s leave.)
fn anothers(source: &Source, user: &str) -> bool {
    matches!(source, Source::SignedIn { user_id, .. } if user_id != user)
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
    /// A person accepted it ([`Errand::pressed`]).
    pressed: bool,
}

const HIDE_TRIES: u32 = 5;
const HIDE_AGAIN: Duration = Duration::from_secs(60);

impl Default for Runtime {
    fn default() -> Self {
        Self {
            loaded_for: None,
            loaded_by: None,
            through: None,
            pipeline_by: None,
            loaded_at: None,
            reading: None,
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
            person: Default::default(),
            notes: Default::default(),
            dismissed: None,
            undo: None,
            pipeline: None,
            pipeline_waiting: Default::default(),
            pipeline_client: None,
            accepted: Vec::new(),
            hiding: Vec::new(),
            profile_request: 0,
            epoch: 0,
            resync: Arc::new(AtomicBool::new(false)),
            game_checked: None,
            eac: Default::default(),
            pending: None,
            arriving: None,
            kept: None,
            unlogged: HashMap::new(),
            log_trouble: None,
            play_when_ready: None,
            queued: None,
            repairing: None,
            looking_vr: false,
            pairing_vr: None,
            newer_engine: None,
            newer_engine_failed: 0,
            vr_parts_due: false,
            invited: None,
            starting: Vec::new(),
            claims_made: 0,
            asked_last: None,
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
    /// VRChat is used through another of the member's computers, and that one cannot be reached: its name (batch 1239).
    away: Option<String>,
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
    if let Some(device) = &g.away {
        return Some(BehindWhy::Away(device.clone()));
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

/// A token for one pipeline connection: only a session that is over stops the pipeline; anything else (no network, a
/// time-out, a 429, a 5xx) is tried again after the pipeline's wait, a short one while there is no network here.
fn pipeline_token(client: &ClientLock) -> Result<String, orbiters_core::pipeline::NoToken> {
    use orbiters_core::pipeline::NoToken;
    let (token, no_network) = orbiters_core::vrchat_api::without_network(|| client.detached("pipeline_token", |_| Ok(()), |c| c.pipeline_token().map(|s| s.0)));
    token_outcome(token).map_err(|e| if e == NoToken::Later && no_network { NoToken::NoNetwork } else { e })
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
    sent_as(client, account, send).map_err(|e| e.map_or_else(changed_account, |e| Notice::Error(error_text(&e))))
}

/// [`send_as`], with VRChat's own failure; none: another account is signed in by now, and nothing was sent.
fn sent_as<T>(client: &ClientLock, account: &str, send: impl FnOnce(&mut Client) -> Result<T, Error>) -> Result<T, Option<Error>> {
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
        return Err(None);
    }
    res.map_err(Some)
}

/// Why [`sent_if`] sent nothing (that is known).
enum Unsent {
    /// Another account is signed in by now.
    Changed,
    /// `still` said no.
    Dropped,
    Failed(Error),
}

/// [`sent_as`] for an invite, a request or a boop, that waits its turn first and asks `still` then: whom it is for may have changed
/// while others went before it.
fn sent_if(client: &ClientLock, account: &str, still: &dyn Fn() -> bool, send: impl FnOnce(&mut Client) -> Result<(), Error>) -> Result<(), Unsent> {
    let mut turns = Turns::new(client);
    if !turns.are_of(account) {
        return Err(Unsent::Changed);
    }
    let mut reached = false;
    let sent = turns.ask(Some("invites"), |c| {
        reached = true;
        if still() { send(c).map(|()| true) } else { Ok(false) }
    });
    match sent {
        Ok(true) => Ok(()),
        Ok(false) => Err(Unsent::Dropped),
        // The sign-in changed while it waited.
        Err(Error::Unauthorized) if !reached => Err(Unsent::Changed),
        Err(e) => Err(Unsent::Failed(e)),
    }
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
