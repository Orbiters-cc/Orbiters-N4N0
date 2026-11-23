//! What the app gives its add-on: [`Host`], and the plain data that crosses. The tray service's controller implements it
//! (`controller/addon_host.rs`); nothing of the app's own insides goes through, and nothing of the add-on's is named here.
//!
//! The rules it keeps on the app's side, whatever asks:
//!
//! - **The person's word first.** Every request with an effect is refused ([`Refusal::NotAuthorised`]) unless the server
//!   says this account may have the add-on (recently enough) and the person has it on in Settings. Turning it off, signing
//!   out, another account or another server ends that at once ([`Authority::generation`]).
//! - **Leases, not states.** A start reserved, the camera lent, reconstructions held: each has one holder and an end of its
//!   own, so that an add-on that dies leaves nothing taken. The person's own Stop and choice come before any of them.
//! - **The app's own records decide.** Which games were started beside the person's, which captures were taken for the
//!   add-on, which private instances were made for it: the app's word, never the caller's.
//! - **No raw primitive.** No OSC address, window, key, process, path, program or argument of the caller's choosing.

// Without the add-on (the feature `bridge` off) nothing asks for most of this; its tests still run.
#![cfg_attr(not(feature = "bridge"), allow(dead_code))]

use orbiters_core::maps::WorldList;
use orbiters_core::osc::Latest;
use orbiters_core::settings::{Photo3dLength, PictureMode};
use orbiters_n4n0_core::feedback::WorldFeedback;
use serde::Serialize;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

/// Why a request was not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The app is closing.
    Closing,
    /// Not for this account, not now, or off in Settings.
    NotAuthorised,
    /// Not on this computer.
    NotHere,
    /// VRChat's API said no.
    Vrchat(VrchatRefusal),
    /// A start is under way, or holds that profile.
    StartUnderWay,
    /// A start ended early a moment ago: none for this long.
    StartWait(Duration),
    /// A record of an earlier start cannot be read: what holds it, and for how long when that is known.
    StartRecords { file: PathBuf, wait: Option<Duration> },
    /// What runs VRChat here is missing.
    NotSetUp,
    /// What runs VRChat here is too old for what was asked.
    ProgramTooOld,
    /// The start was made and failed.
    StartFailed(String),
    /// Not one the app knows as the add-on's: a game, an instance, a capture.
    NotOwned,
    /// The game asked about is gone.
    GameGone,
    /// The game could not be asked to close.
    CloseFailed(String),
    /// The person chose that VRChat for their own pictures.
    ChosenByPerson,
    /// The person's own VRChat runs: the capture is theirs.
    PersonsVrchat,
    /// The app records already.
    Recording,
    /// The camera is lent elsewhere.
    Lent,
    /// VRChat's camera is not open.
    CameraClosed,
    /// The picture did not start.
    CaptureFailed(String),
    /// Not a capture of this computer's.
    NotACapture,
    /// Its upload on Orbiters has no picture and none could be given: its files stay.
    KeptFiles(String),
    /// Not one of the pictures or captures of that world on this computer.
    NotOfThisWorld,
    /// World labels still wait to be sent: they would go to another environment.
    LabelsWaiting(u32),
    /// A capture is being published.
    Publishing,
    /// Anything else, in the app's own words.
    Failed(String),
}

/// What VRChat's API answered instead of doing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VrchatRefusal {
    RateLimited(Duration),
    SignedOut,
    NotFound,
    Unavailable,
    Refused(u16, String),
    Other(String),
}

/// Whether the add-on may act now, and for whom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Authority {
    /// Changes with the account and with the server: what was granted to another generation is over.
    /// (`None`: nobody is signed in to Orbiters.)
    pub generation: Option<u64>,
    /// The server says this account has it (recently enough).
    pub allowed: bool,
    /// The person has it on in Settings.
    pub enabled: bool,
}

/// Where OSC to the VRChat the app follows goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OscTarget {
    /// OSC is off in the app.
    #[default]
    Off,
    /// VRChat was not found yet.
    NotFound,
    At(SocketAddr),
}

/// The VRChat the app follows, as its own log and OSC say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Followed {
    pub running: bool,
    pub pid: Option<u32>,
    pub log_found: bool,
    /// Its log (an ordinary file of the person's).
    pub log: Option<PathBuf>,
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    pub instance: Option<String>,
    pub in_world: bool,
    pub local_player: Option<String>,
    pub avatar_name: Option<String>,
    /// People in the instance other than the local player.
    pub others: usize,
    /// How fast the avatar moves, metres a second.
    pub speed: Option<f32>,
}

/// What a recording looks like from outside it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CaptureSeen {
    /// `idle`, `starting`, `recording`, `paused`, `stopping` or `importing`.
    pub state: String,
    pub session: Option<PathBuf>,
    pub frames: u64,
    pub keyframes: u64,
    /// Why frames come without the capture strip, in the app's own sentence.
    pub no_strip: Option<String>,
    pub error: Option<String>,
}

/// The reconstruction running now.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReconstructionSeen {
    pub session: PathBuf,
    pub stage: String,
    pub progress: f32,
}

/// Who a VRChat on this computer is driven by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrivenBy {
    Person,
    /// An agent, by its session.
    Agent(String),
    /// Nobody now: it was started beside the person's for a session that is gone.
    Left,
}

/// A VRChat on this computer as the Capture page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct GameSeen {
    pub pid: u32,
    pub profile: u32,
    pub account: Option<String>,
    pub world: Option<String>,
    pub desktop: Option<bool>,
    pub camera: Option<bool>,
    pub driver: DrivenBy,
    /// The app's pictures are taken in it.
    pub target: bool,
    /// The person chose it.
    pub chosen: bool,
}

/// A VRChat the add-on started beside the person's, as it reports it: on a profile of its own with that profile's OSC
/// ports (`orbiters_core::vrchat_head::ports_of`), found by its own log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedGame {
    pub session: String,
    pub profile: u32,
    pub osc_in: u16,
    pub osc_out: u16,
    pub pid: Option<u32>,
    pub log: Option<PathBuf>,
    /// Its VRChat's OSCQuery service.
    pub query: Option<SocketAddr>,
}

/// What Settings allows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// VRChats at once (0: the add-on's own number).
    pub sessions: u8,
    /// The developer sandbox's folder (empty: none).
    pub vr_sandbox: String,
}

/// Everything the add-on reads of the app, at one moment. No token, cookie or account secret is in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub followed: Followed,
    pub osc_found: bool,
    pub osc: OscTarget,
    /// VRChat told where its camera is (a 3D picture starts from there).
    pub camera_pose_known: bool,
    /// The VRChat account signed in in the app's Settings: id and name.
    pub vrchat_user: Option<(String, String)>,
    pub capture: CaptureSeen,
    pub capturing: bool,
    pub reconstruction: Option<ReconstructionSeen>,
    /// Sessions waiting for their reconstruction, next first, and what they wait for.
    pub queue: Vec<PathBuf>,
    pub queue_waits_for: String,
    pub steamvr: bool,
    /// Every VRChat running.
    pub games: Vec<GameSeen>,
    /// Those started beside the person's for a session that is gone, by process id.
    pub left: Vec<u32>,
    /// Those reported as the add-on's.
    pub owned: Vec<OwnedGame>,
    /// The add-on's on the default profile.
    pub main: Option<u32>,
    /// The one the person chose for their pictures.
    pub chosen: Option<u32>,
    /// The one the person's capture follows (a loan does not change it).
    pub persons: Option<(u32, DrivenBy)>,
    /// Whether the VRChats running were looked at yet.
    pub games_known: bool,
    /// The session the camera is lent to.
    pub lent: Option<String>,
    /// The folder the captures are in.
    pub captures: PathBuf,
    pub limits: Limits,
}

/// A page of worlds, and whether another follows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct WorldPage {
    pub worlds: Vec<WorldCard>,
    pub more: bool,
}

/// A world that can be picked.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorldCard {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// People in it now, when VRChat said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occupants: Option<u32>,
    /// When this account was last there (Unix seconds), from the visited worlds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_visit: Option<u64>,
}

/// Which worlds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldQuery {
    /// One of VRChat's lists, a search, a favourite group.
    List(WorldList),
    /// The worlds this computer's history remembers.
    Visited,
}

/// What start is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartAsk {
    /// The default way, on `profile`.
    Main { profile: u32, vr: bool },
    /// One beside others, already reported ([`Host::report_game`]).
    Beside { profile: u32 },
    /// This computer's one start, which Home's Play shares (a Mac); `own`: the add-on's launch still attached, which it
    /// will close first.
    Shared { own: Option<u64> },
}

/// A start reserved: no other is made on it until it is committed, abandoned or lapses.
#[derive(Debug, PartialEq, Eq)]
pub struct StartLease {
    pub(crate) kind: LeaseKind,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LeaseKind {
    /// A claim on a profile.
    Claim(u64),
    /// Beside others: the report is the claim.
    Beside,
    /// The shared start's token.
    Shared(u64),
}

/// Where a start goes: a private instance the app made for the add-on, or the account's home (`world_id` empty).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub world_id: String,
    pub instance: String,
    pub width: u32,
    pub height: u32,
    pub profile: Option<u32>,
}

/// A shared start as it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchSeen {
    pub id: u64,
    /// The process that runs the game, and its session, as the engine records them.
    pub launcher: Option<u32>,
    pub session: Option<String>,
    pub running: bool,
    /// The game ended: after how many seconds, with how many frames shown.
    pub ended: Option<(Option<u64>, Option<u64>)>,
    /// Why it did not start.
    pub failure: Option<String>,
    /// Nothing is attached to it any more.
    pub over: bool,
}

/// A loan of the app's camera to one of the add-on's games, for one picture.
#[derive(Clone, Debug)]
pub struct LoanAsk {
    pub session: String,
    pub pid: u32,
    pub query: SocketAddr,
    /// What that game said over OSC so far (its camera, its avatar): what the app knows of it once it follows it.
    pub values: Latest,
}

/// The Orbiters environment the app talks to now: where labels, 3D picture shares and its updates go, and the account
/// signed in there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnvironmentSeen {
    pub development: bool,
    /// The API's address.
    pub server: String,
    /// The website, whose pages a published picture's link is on.
    pub website: String,
    /// The Orbiters account saved for this environment: name and numeric id (`None`: nobody is signed in there).
    pub account: Option<(Option<String>, Option<String>)>,
    /// Whether an account is saved for the other environment (switching there needs no sign-in).
    pub other_signed_in: bool,
    /// World labels and comments still waiting to be sent (they go to whichever environment is active when they are sent).
    pub labels_pending: u32,
}

/// Where a 3D picture's publishing stands.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PublishSeen {
    /// Not published to the active environment from this computer.
    None,
    /// Under way: `preparing`, `sending` (bytes), `sharing`, `waiting`.
    Running { stage: String, sent: u64, total: u64 },
    /// On Orbiters: its item id, whether it is listed for everyone, its page.
    Done { id: u64, public: bool, link: String, world_id: String },
    Failed { message: String, explicit: bool },
    /// Waits in the publishing queue because Orbiters asked to wait (429 with `Retry-After`): it goes by itself once
    /// `retry_after_s` have passed, nothing is sent meanwhile, and what Orbiters already accepted of it is not sent again.
    /// `ahead`: pictures queued before it.
    RateLimited { retry_after_s: u64, ahead: usize },
}

/// A drive the pictures use, and what is free on it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DiskSeen {
    pub drive: String,
    pub free_gb: f64,
    /// What it holds for the pictures: `pictures` (the sessions folder), `app` (Orbiters - N4N0's data and logs).
    pub holds: Vec<&'static str>,
}

/// The Orbiters account world labels go under: the one signed in in the app's Settings, on the server its Development
/// environment switch chose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FeedbackAccount {
    /// The API's address.
    pub server: String,
    pub development: bool,
    /// The account's name and numeric id, when the saved account names them.
    pub name: Option<String>,
    pub id: Option<String>,
}

/// A capture of this computer, by its folder's name in the captures folder: never a path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CaptureId(String);

impl CaptureId {
    /// The capture named `name`: one plain folder name, nothing else.
    pub fn named(name: &str) -> Option<Self> {
        let plain = !name.is_empty() && name.len() <= 200 && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0']);
        plain.then(|| Self(name.to_string()))
    }

    /// The capture whose folder `dir` is, when it is one of `captures`' own folders.
    pub fn of(dir: &std::path::Path, captures: &std::path::Path) -> Option<Self> {
        (dir.parent() == Some(captures)).then(|| dir.file_name()?.to_str().and_then(Self::named)).flatten()
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

/// What the app offers its add-on.
pub trait Host: Send + Sync {
    // ---- who, and whether ----

    /// Whether the add-on may act now.
    fn authority(&self) -> Authority;
    /// Asks the server whether this account has the add-on, and keeps the answer. May take long.
    fn confirm_grant(&self) -> anyhow::Result<bool>;
    /// The person's Stop: off in Settings from now on.
    fn turn_off(&self);
    /// One coherent view of the app.
    fn state(&self) -> State;

    // ---- worlds ----

    fn worlds(&self, query: &WorldQuery, page: usize) -> Result<WorldPage, Refusal>;
    /// The world playlists (favourite groups) of the VRChat account signed in: tag and name.
    fn world_groups(&self) -> Result<Vec<(String, String)>, Refusal>;
    /// A new strict private instance of `world`, owned by the VRChat account signed in in the app. Only ever that kind;
    /// the app remembers it as made for the add-on.
    fn create_private_instance(&self, world: &str, region: &str) -> Result<String, Refusal>;

    // ---- starts ----

    /// Reserves a start, as Home's starts are arbitrated.
    fn reserve_start(&self, ask: StartAsk) -> Result<StartLease, Refusal>;
    /// Gives a reservation back: the start was not made.
    fn abandon_start(&self, lease: StartLease);
    /// Makes this computer's shared start (a Mac) to a destination the app made for the add-on; its launch id.
    fn commit_start(&self, lease: Option<StartLease>, to: &Destination) -> Result<u64, Refusal>;
    /// How long until the shared start can be made (`None`: now).
    fn start_ready(&self) -> Option<Duration>;
    /// A shared start the add-on made.
    fn launch(&self, id: u64) -> Option<LaunchSeen>;
    /// Asks the game of a shared start the add-on made to quit, as its own Quit does: that session only, never forced.
    fn close_launch(&self, id: u64) -> Result<(), Refusal>;
    /// The VRChats the shared start's machine says run, by process id.
    fn running_games(&self) -> Vec<u32>;

    // ---- the add-on's own games ----

    /// A game started beside the person's: the app leaves its log, window and datagrams alone.
    fn report_game(&self, game: OwnedGame);
    /// It went.
    fn relinquish_game(&self, session: &str);
    fn rename_game(&self, from: &str, to: &str);
    /// One is being started: a log made meanwhile may be its own.
    fn expect_game(&self, starting: bool);
    /// The add-on's game on the default profile.
    fn set_main_game(&self, pid: Option<u32>);

    // ---- pictures ----

    /// Takes a 3D picture with the camera the app follows, as a person's press does: the number of its recording.
    fn start_capture(&self, length: Photo3dLength, mode: PictureMode) -> Result<u64, Refusal>;
    /// Stops that recording; never another.
    fn stop_capture(&self, recording: u64);
    /// Lends the app's camera to one of the add-on's games for one picture: refused while the person's VRChat runs, while
    /// they chose that game, while anything records, while it is lent elsewhere. It ends by itself.
    fn lend_camera(&self, ask: LoanAsk) -> Result<(), Refusal>;
    /// Gives it back: the app follows the person's VRChat again.
    fn return_camera(&self, session: &str);
    /// Holds reconstructions back while a game restarts between two worlds; a hold ends by itself.
    fn hold_reconstructions(&self, hold: bool);
    /// Whether VRChat's camera is open, `None` when VRChat does not say (asks VRChat).
    fn camera_open(&self) -> Option<bool>;
    /// Whether the avatar worn has the capture kit (asks VRChat).
    fn capture_kit(&self) -> Option<bool>;
    /// Where VRChat's camera is, as it last said.
    fn camera_pose(&self) -> Option<[f32; 6]>;
    /// The add-on placed VRChat's camera there: a 3D picture starts from it.
    fn camera_placed(&self, pose: [f32; 6]);
    /// Why a capture's last reconstruction failed.
    fn reconstruction_failed(&self, capture: &CaptureId) -> Option<String>;

    // ---- publishing and files ----

    fn environment(&self) -> EnvironmentSeen;
    /// The app's Development environment switch, as Settings turns it. Refused while labels or a capture are on their way.
    fn set_environment(&self, development: bool) -> Result<(), Refusal>;
    /// Queues a reconstructed capture for the active environment, through the app's own share: never past its
    /// confirmation for explicit content.
    fn publish(&self, capture: &CaptureId, world_id: &str, world_name: &str, public: bool) -> Result<(), Refusal>;
    fn published(&self, capture: &CaptureId) -> PublishSeen;
    /// Deletes a capture's recording, keeping its 3D view (`everything` false), or all of it: bytes freed.
    fn free_capture(&self, capture: &CaptureId, everything: bool) -> Result<u64, Refusal>;
    /// Bytes a capture holds now.
    fn capture_size(&self, capture: &CaptureId) -> u64;
    fn disks(&self) -> Vec<DiskSeen>;

    // ---- world labels ----

    fn feedback_account(&self) -> Option<FeedbackAccount>;
    /// Asks Orbiters for `world`'s feedback now; [`Host::feedback`] has it once it came.
    fn feedback_show(&self, world: &str);
    fn feedback(&self, world: &str) -> WorldFeedback;
    /// Gives or takes back one of the labels the worlds page offers, as a press there does; nothing else of it.
    fn label(&self, world: &str, label: &str, on: bool, reason: Option<String>) -> Result<(), Refusal>;

    // ---- Unity projects (only what needs the app; the rest is `orbiters_projects`) ----

    /// Shares pictures VRChat took in that world on this computer; any other file is refused.
    fn share_pictures(&self, world_id: String, world_name: String, pictures: Vec<PathBuf>) -> Result<(), Refusal>;
    /// Shares one of that world's own captures as its 3D preview.
    fn share_preview(&self, world_id: String, world_name: String, capture: PathBuf) -> Result<(), Refusal>;
    /// The world's uploads.
    fn uploads(&self, world_id: &str) -> serde_json::Value;
    /// What this computer has of a world.
    fn world_here(&self, world_id: &str) -> serde_json::Value;
    /// Something the Unity projects tab shows changed: its window looks again.
    fn projects_changed(&self);

    // ---- the journal's hook ----

    /// Whether the app's own records say that capture was taken for the add-on (`None`: it is from before they began).
    fn receipt(&self, capture: &CaptureId) -> Option<bool>;
}

#[cfg(test)]
pub mod fake;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_capture_is_one_plain_folder_of_the_captures_never_a_path() {
        assert_eq!(CaptureId::named("2026-11-23_10-00-00_World").map(|c| c.name().to_string()).as_deref(), Some("2026-11-23_10-00-00_World"));
        for bad in ["", ".", "..", "a/b", "a\\b", "C:", "C:evil", "a\0b"] {
            assert_eq!(CaptureId::named(bad), None, "{bad:?}");
        }
        let captures = Path::new("root").join("captures");
        assert!(CaptureId::of(&captures.join("one"), &captures).is_some());
        assert_eq!(CaptureId::of(&captures.join("one").join("deeper"), &captures), None);
        assert_eq!(CaptureId::of(Path::new("elsewhere").join("one").as_path(), &captures), None);
        assert_eq!(CaptureId::of(&captures, &captures), None);
    }
}
