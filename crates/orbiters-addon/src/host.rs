//! What the app gives its add-on: [`Host`], and the plain data that crosses. The tray service's controller implements it
//! (`controller/addon_host/`); nothing of the app's own insides goes through, and nothing of the add-on's is named here.
//!
//! **The app is the trusted side; what is on the other side of this trait is its add-on**: the app's own program, which may be
//! wrong, stale or late all the same. Nothing here relies on the caller having checked anything first:
//!
//! - **The person's word first.** Every request is refused ([`Refusal::NotAuthorised`]) unless the server says this account
//!   may have the add-on (recently enough) and the person has it on in Settings. The person's Pause there refuses every
//!   request with an effect ([`Refusal::Paused`]).
//! - **Nothing is addressed but by a handle the app issued** ([`GameHandle`], [`LeaseHandle`], [`InstanceHandle`],
//!   [`CaptureHandle`], [`MediaHandle`]): for a game the app itself started, a picture it took in one, an instance it made.
//!   A handle is good for the session it was issued to, under the identity signed in then, and for nothing else; any other
//!   is [`Refusal::NotYours`], and nothing happens. No request takes a process, a path, a port, a log, a recording number
//!   or a capture's name. What was not obtained through a handle is the person's.
//! - **The app sees for itself.** Which process a game is, its log, its ports, where it is, whether its camera is open: read
//!   by the app, never told to it.
//! - **What reaches outside asks the person** ([`Class`]): a permission they switched on for that kind of thing, or their
//!   answer to this very request. Off until then.
//! - **An effect is judged as it happens**, not as it is asked: the identity, the session, Pause, the person's word, whose
//!   everything named is, and the product's rules on what is seen then (a game is acted in only while it is in a private
//!   instance made for it). What is queued or done in steps is judged at each (`controller/addon_host/permit.rs`, which also
//!   says against what the host holds, and against what it does not).
//! - **Every word has its number.** What the app says of the add-on's standing (who is signed in, the server's and the person's
//!   yes, Pause) comes with a [`Authority::revision`] that only grows, whether it is asked for ([`Host::authority`]), answered
//!   ([`Host::pause_pressed`]) or told ([`super::AddOn::command`]). The add-on goes by the latest it has, not by the last to
//!   arrive. Told of a Pause or a Stop, it sends nothing more, brings up what it has down, and only then returns.
//! - **The camera goes from hand to hand in steps** ([`CameraLease`]): lent, followed, recording, over. The app looks again at each
//!   that it is that very lease, that game and that world, and at the last moment before anything is recorded.
//! - **Leases, not states.** A start reserved, the camera lent: bounded, released when the session ends, and the person's
//!   before anybody's. Nothing queued outlives the identity or the session it was asked under.

use orbiters_core::maps::WorldList;
use orbiters_core::settings::{Photo3dLength, PictureMode};
pub use super::shown::Class;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

macro_rules! handles {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(uuid::Uuid);

        impl $name {
            /// A new one, not to be guessed (122 bits of the system's random source).
            pub fn issue() -> Self {
                Self(uuid::Uuid::new_v4())
            }
        }

        // Never its value: a log line is not where a handle is passed on.
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($name), "(…)"))
            }
        }
    )+};
}

handles! {
    /// A VRChat the app started for the add-on.
    GameHandle,
    /// A start reserved.
    LeaseHandle,
    /// A private instance the app made for the add-on.
    InstanceHandle,
    /// A 3D picture the app took for the add-on.
    CaptureHandle,
    /// One of a world's own pictures or captures on this computer that may be shared.
    MediaHandle,
}

/// Why a request was not done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// The app is closing.
    Closing,
    /// Not for this account, not now, or off in Settings.
    NotAuthorised,
    /// The person paused it in Settings.
    Paused,
    /// Asked under a word of the app's since taken back ([`Authority::withdrawn`]): paused, off or another's meanwhile.
    Stale,
    /// The session this came from ended.
    SessionOver,
    /// Not through a handle issued to this session, under this identity: nothing was done.
    NotYours,
    /// Off until the person switches this permission on in Settings.
    NeedsPermission(Class),
    /// The person was asked: their answer is waited for.
    AskedPerson(Class),
    /// The person said no to this very request.
    Declined(Class),
    /// They said yes, and it was made again too late: asked once more, they are asked again.
    AnswerLapsed(Class),
    /// As many of its requests wait for the person as may: nothing was asked.
    QuestionsFull,
    /// Not on this computer.
    NotHere,
    /// VRChat's API said no.
    Vrchat(VrchatRefusal),
    /// Asked again too soon.
    TooSoon(Duration),
    /// A start is under way, or holds that profile.
    StartUnderWay,
    /// As many VRChats run for the add-on as Settings allows.
    Full(u8),
    /// A start ended early a moment ago: none for this long.
    StartWait(Duration),
    /// A game was closed a moment ago (quit, not crashed): none for this long either.
    StartSettling(Duration),
    /// A record of an earlier start cannot be read: for how long that holds it, when known.
    StartRecords(Option<Duration>),
    /// What runs VRChat here is missing.
    NotSetUp,
    /// Several VRChat profiles are used on this Mac, where a private place goes with no start.
    SeveralProfiles,
    /// What runs VRChat here is too old for what was asked.
    ProgramTooOld,
    /// The start was made and failed.
    StartFailed(String),
    /// The game asked about is gone, or not up yet.
    GameGone,
    /// The game is not in a private instance made for the add-on, nor of its own account's.
    NotPrivate,
    /// The game could not be asked to close.
    CloseFailed(String),
    /// The person chose that VRChat for their own pictures.
    ChosenByPerson,
    /// The person's own VRChat runs: the capture is theirs.
    PersonsVrchat,
    /// The person took the camera meanwhile.
    TakenByPerson,
    /// The app records already.
    Recording,
    /// The camera is lent elsewhere.
    Lent,
    /// The app did not follow that game in time.
    NotFollowed,
    /// VRChat's camera is not open.
    CameraClosed,
    /// The picture did not start.
    CaptureFailed(String),
    /// What the app keeps of the add-on's doings cannot be written: nothing is done that it could not show.
    RecordsUnkept,
    /// More pictures than one question can show.
    TooMany(usize),
    /// Not a capture of this computer's any more.
    NotACapture,
    /// Its recording is all it has: its 3D view is not made.
    NotMade,
    /// Not published: deleting it whole would lose it.
    NotPublished,
    /// Its reconstruction needs these files.
    Reconstructing,
    /// Its upload on Orbiters has no picture and none could be given: its files stay.
    KeptFiles,
    /// World labels still wait to be sent: they would go to another environment.
    LabelsWaiting,
    /// A capture is being published.
    Publishing,
    /// Nobody is signed in to Orbiters there.
    OrbitersSignedOut,
    /// A label not offered, or a world none of the add-on's games was seen in.
    NotOffered,
    /// Anything else, without what is the person's in it.
    Failed(String),
}

/// What VRChat's API answered instead of doing it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VrchatRefusal {
    RateLimited(Duration),
    SignedOut,
    NotFound,
    Unavailable,
    Refused(u16),
    Other,
}

/// Whether the add-on may act now, and for whom.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Authority {
    /// The number of this word of the app's. Any change of the rest has a later one; of two, the one with the later number is
    /// what holds, whichever arrived last.
    pub revision: u64,
    /// The last of them that took something back (a Pause, off, the server's no, another identity): what was asked under an
    /// earlier one is refused, even once all is allowed again.
    #[serde(default)]
    pub withdrawn: u64,
    /// The identity signed in to Orbiters, as its epoch (`controller/identity.rs`): what was issued under another is void.
    /// `None`: nobody is signed in.
    pub epoch: Option<u64>,
    /// The server says this account has it (recently enough).
    pub allowed: bool,
    /// The server was asked for this identity, and answered or could not be reached.
    pub asked: bool,
    /// The person has it on in Settings.
    pub enabled: bool,
    /// The person paused it: every effect is refused until they go on.
    pub paused: bool,
}

impl Authority {
    /// Of it, whether the add-on is paused.
    pub fn standing(&self) -> Standing {
        Standing { revision: self.revision, paused: self.paused }
    }
}

/// Whether the add-on is paused, as of the app's word `revision` ([`Authority::revision`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    pub revision: u64,
    pub paused: bool,
}

/// The app's camera, lent to one of the add-on's games for one picture. It goes through its stages in this order and no other
/// way, and is over at any of them when the camera is the person's again, the session or the identity is gone, or its time is
/// up: then there is none, and whatever was going to be done under that number is refused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CameraLease {
    /// Never another's: one that is over is never had again, and nothing done under it counts for the next.
    pub number: u64,
    pub game: GameHandle,
    pub stage: CameraStage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraStage {
    /// Its camera is routed to that game; the app does not follow the game yet, and nothing is recorded.
    Lent,
    /// The app follows that game, in the world that game is in. A picture may begin, if that still holds as it does.
    Followed,
    /// That picture is recorded under it.
    Recording(CaptureHandle),
}

/// One of this session's own VRChats, as the roster has it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameLine {
    pub pid: u32,
    pub profile: u32,
    pub desktop: Option<bool>,
    pub camera: Option<bool>,
    pub mine: GameHandle,
    /// The app's pictures are taken in it.
    pub target: bool,
    /// The person chose it.
    pub chosen: bool,
}

/// What Settings allows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// VRChats of the add-on's at once.
    pub sessions: u8,
    /// The developer sandbox's folder, as the person set it for the add-on (empty: none).
    pub vr_sandbox: String,
}

/// What the add-on reads of the app, at one moment: nothing while it may not act, and never the person's account names,
/// their VRChat's place, their files or anybody's credentials.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// The VRChat account signed in in Settings, by its id alone: what its private instances are checked against.
    pub vrchat_user: Option<String>,
    /// The app records, for this session; and whoever's recording it is.
    pub recording: bool,
    pub busy: bool,
    /// The camera is lent to one of the add-on's games.
    pub lent: Option<CameraLease>,
    pub steamvr: bool,
    /// This session's own VRChats, once those running were looked at.
    pub games: Option<Vec<GameLine>>,
    /// Any other running here, by its process alone: none of it is the add-on's to act on.
    pub others: Vec<u32>,
    /// Those started beside the person's for a session that is gone.
    pub left: Vec<u32>,
    /// The reconstruction running now, when it is of one of the add-on's own pictures.
    pub reconstruction: Option<ReconstructionSeen>,
    /// The add-on's own pictures waiting for theirs, next first, and what the queue waits for.
    pub queue: Vec<CaptureHandle>,
    pub queue_waits_for: String,
    pub limits: Limits,
}

/// The reconstruction of one of the add-on's pictures, running now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReconstructionSeen {
    pub capture: CaptureHandle,
    pub stage: String,
    pub progress: f32,
}

/// What a recording of the add-on's looks like.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CaptureSeen {
    /// `idle`, `starting`, `recording`, `paused` or `stopping`.
    pub state: String,
    /// Its folder, once it has one: the add-on's own picture's.
    pub dir: Option<PathBuf>,
    pub frames: u64,
    pub keyframes: u64,
    /// Why frames come without the capture strip, in the app's own sentence.
    pub no_strip: Option<String>,
    pub error: Option<String>,
    /// Why its last reconstruction failed.
    pub reconstruction_failed: Option<String>,
}

/// One of the add-on's own pictures.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OwnCapture {
    pub handle: CaptureHandle,
    pub dir: PathBuf,
}

/// One of the add-on's own games, as the app sees it for itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GameSeen {
    pub profile: u32,
    /// Running, as the process with this id started at `born` (Unix seconds): proven to be this start's.
    pub pid: Option<u32>,
    pub born: Option<u64>,
    /// It could not be told apart from other VRChats (or not in time): left alone.
    pub unresolved: bool,
    pub log_found: bool,
    pub place: Place,
    /// The account its own profile is signed in with, as its log says (id, name); a game on the app's account says none.
    pub account: Option<(String, String)>,
    pub needs_sign_in: bool,
    pub desktop: Option<bool>,
    /// Where it takes OSC, on this computer.
    pub osc: Option<SocketAddr>,
    /// It was found over OSC.
    pub osc_found: bool,
    /// The arguments its own log lists prove it is this start's: the link it was started into.
    pub started_into: Option<String>,
    pub camera_pose_known: bool,
    pub speed: Option<f32>,
    /// The person chose it for their own pictures, and records in it now.
    pub chosen: bool,
    pub recorded_by_person: bool,
    /// Where the start is this computer's one, shared with Home's (a Mac).
    pub launch: Option<LaunchSeen>,
}

/// Where a game is, as its own log says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub world_id: Option<String>,
    pub world_name: Option<String>,
    pub instance: Option<String>,
    pub in_world: bool,
    pub local_player: Option<String>,
    pub avatar_name: Option<String>,
    /// People in the instance other than the local player.
    pub others: usize,
}

/// VRChat's camera in one of the add-on's games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CameraSeen {
    /// `None`: VRChat does not say.
    pub open: Option<bool>,
    /// The avatar worn has the capture kit.
    pub kit: Option<bool>,
    pub pose: Option<[f32; 6]>,
}

/// A page of worlds, and whether another follows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorldPage {
    pub worlds: Vec<WorldCard>,
    pub more: bool,
}

/// A world that can be picked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldCard {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// People in it now, when VRChat said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occupants: Option<u32>,
    /// When this account was last there (Unix seconds), from the visited worlds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_visit: Option<u64>,
}

/// Which worlds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorldQuery {
    /// One of VRChat's lists, a search, a favourite group.
    List(WorldList),
    /// The worlds this computer's history remembers.
    Visited,
}

/// A private instance made for the add-on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    pub handle: InstanceHandle,
    /// Its id, as its game's log will say it.
    pub instance: String,
}

/// Which VRChat a start is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seat {
    /// The app's own account's, on VRChat's default ports: only while the person runs none on that profile.
    Main { profile: u32, vr: bool },
    /// Beside the others, on a profile and ports of its own.
    Beside { profile: u32, vr: bool },
    /// This computer's one start, which Home's Play shares (a Mac).
    Shared { profile: Option<u32> },
}

/// Where a start goes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum To {
    /// The account's home ([`Seat::Beside`] only: the app could not tell it from the person's otherwise).
    Home,
    /// A private instance the app made.
    Made(InstanceHandle),
    /// A private instance of the account that game's own profile was seen signed in with, owned by it ([`Seat::Beside`]).
    Own { world: String, instance: String },
}

/// A start, whole: the app makes the command line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    pub seat: Seat,
    pub to: To,
    /// The window's size.
    pub width: u32,
    pub height: u32,
}

/// A shared start as it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchSeen {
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
    /// Its picture is gone for good, as the app judges it for Home too.
    pub lost: bool,
}

/// The Orbiters environment the app talks to now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentSeen {
    pub development: bool,
    /// An Orbiters account is signed in there, and one is saved for the other environment.
    pub signed_in: bool,
    pub other_signed_in: bool,
    /// World labels still wait to be sent (they go to whichever environment is active when they are sent).
    pub labels_pending: bool,
}

/// Where a 3D picture's publishing stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiskSeen {
    pub drive: String,
    pub free_gb: f64,
    /// What it holds for the pictures: `pictures` (the captures folder), `app` (Orbiters - N4N0's data and logs).
    pub holds: Vec<String>,
}

/// The labels of a world none of whose comments, likes or people are the add-on's to read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LabelsSeen {
    /// Not read from Orbiters yet.
    pub loading: bool,
    /// How many gave each label, and whether the account did.
    pub labels: Vec<(String, u32, bool)>,
    /// Changes of the account's not sent yet.
    pub pending: u32,
    pub error: Option<String>,
}

/// What this computer has of a Unity project's world that could be shared.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MediaSeen {
    pub name: Option<String>,
    pub captures: Vec<CaptureMedia>,
    /// How many pictures VRChat took there; the newest of them, with the handle that shares one.
    pub pictures: usize,
    pub newest: Vec<PictureMedia>,
    /// How the shares asked for through the add-on go.
    pub shares: Vec<ShareSeen>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaptureMedia {
    pub handle: MediaHandle,
    /// Its folder's name.
    pub name: String,
    pub recorded_utc: String,
    /// Its splats, once reconstructed.
    pub splats: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PictureMedia {
    pub handle: MediaHandle,
    /// Its file's name.
    pub name: String,
}

/// A share of a world's media.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShareSeen {
    pub what: String,
    pub state: String,
    pub sent: u64,
    pub total: u64,
}

/// What the app offers its add-on, to one session of it: the session is over when this is dropped (or [`Host::end`]), and
/// everything it held is released.
pub trait Host: Send + Sync {
    // ---- who, and whether ----

    /// Whether the add-on may act now.
    fn authority(&self) -> Authority;
    /// One coherent view of the app.
    fn state(&self) -> State;
    /// The session is over.
    fn end(&self);
    /// The person pressed the add-on's own pause key: paused, if it was not, else going on, for everything the app does for it,
    /// as Settings' Pause and Resume (the add-on is told of it as it is of those, [`super::AddOn::command`]). What it is from here
    /// on, as of which word: nothing once a later one was heard.
    fn pause_pressed(&self) -> Standing;

    // ---- worlds ----

    fn worlds(&self, query: &WorldQuery, page: usize) -> Result<WorldPage, Refusal>;
    /// The world playlists (favourite groups) of the VRChat account signed in: tag and name.
    fn world_groups(&self) -> Result<Vec<(String, String)>, Refusal>;
    /// A new strict private instance of `world`, owned by the VRChat account signed in in the app. Only ever that kind.
    /// Asks [`Class::Instances`].
    fn create_private_instance(&self, world: &str, region: &str) -> Result<Made, Refusal>;

    // ---- starts ----

    /// Reserves this computer's shared start (a Mac): no other is made on it until it is used, abandoned or lapses; `own`:
    /// the add-on's game there now, which it will close first. Elsewhere [`Refusal::NotHere`]: a start reserves itself.
    fn reserve_start(&self, own: Option<&GameHandle>) -> Result<LeaseHandle, Refusal>;
    /// Gives a reservation back: the start was not made.
    fn abandon_start(&self, lease: &LeaseHandle) -> Result<(), Refusal>;
    /// How long until the shared start can be made (`None`: now).
    fn start_ready(&self) -> Option<Duration>;
    /// Starts a VRChat for the add-on. The lease it was given goes with it, whatever comes of the start.
    fn start_game(&self, lease: Option<LeaseHandle>, start: &Start) -> Result<GameHandle, Refusal>;
    /// The VRChat the app itself started for the add-on on that profile earlier, for this same member, when it still runs
    /// (an app restarted, a session that ended): that very process and its own log, as the app recorded them when it found
    /// them, under the identity it was started under.
    fn resume_game(&self, profile: u32) -> Result<GameHandle, Refusal>;
    fn game(&self, game: &GameHandle) -> Result<GameSeen, Refusal>;
    /// Asks the game of a shared start to quit, as its own Quit does: that session only, never forced.
    fn close_game(&self, game: &GameHandle) -> Result<(), Refusal>;
    /// The add-on is done with a game: the app forgets it (it is not closed).
    fn release_game(&self, game: &GameHandle) -> Result<(), Refusal>;

    // ---- pictures ----

    /// Takes a 3D picture in that game: the app's camera lent to it, its recording started, in one operation the person can
    /// take back at any moment. It ends by itself.
    fn start_capture(&self, game: &GameHandle, length: Photo3dLength, mode: PictureMode) -> Result<CaptureHandle, Refusal>;
    /// Stops that recording; never another.
    fn stop_capture(&self, capture: &CaptureHandle) -> Result<(), Refusal>;
    fn capture(&self, capture: &CaptureHandle) -> Result<CaptureSeen, Refusal>;
    /// The pictures the app's own record says it took for the add-on, for this member.
    fn captures(&self) -> Vec<OwnCapture>;
    /// VRChat's camera in that game (asks VRChat).
    fn camera(&self, game: &GameHandle) -> Result<CameraSeen, Refusal>;
    /// Puts VRChat's camera at `pose` in that game, which the app sends it itself: a 3D picture starts from there once it was
    /// sent, in a game the app's camera is on.
    fn place_camera(&self, game: &GameHandle, pose: [f32; 6]) -> Result<(), Refusal>;

    // ---- publishing and files ----

    fn environment(&self) -> EnvironmentSeen;
    /// The app's Development environment switch, as Settings turns it. Asks [`Class::Environment`].
    fn set_environment(&self, development: bool) -> Result<(), Refusal>;
    /// Queues a reconstructed picture for the active environment, attached to the world the app saw it taken in, through
    /// the app's own share: never past its confirmation for explicit content. Asks [`Class::Publish`].
    fn publish(&self, capture: &CaptureHandle, public: bool) -> Result<(), Refusal>;
    fn published(&self, capture: &CaptureHandle) -> Result<PublishSeen, Refusal>;
    /// Deletes a picture's recording, keeping its 3D view (`everything` false), or all of it: bytes freed. Asks
    /// [`Class::Delete`].
    fn free_capture(&self, capture: &CaptureHandle, everything: bool) -> Result<u64, Refusal>;
    /// Bytes a picture holds now.
    fn capture_size(&self, capture: &CaptureHandle) -> Result<u64, Refusal>;
    fn space(&self) -> Vec<DiskSeen>;

    // ---- world labels ----

    /// The labels of a world one of the add-on's games was seen in; `refresh` asks Orbiters for them now.
    fn labels(&self, world: &str, refresh: bool) -> Result<LabelsSeen, Refusal>;
    /// Gives or takes back one of the labels the worlds page offers, in a world one of the add-on's games was seen in.
    /// Asks [`Class::Labels`].
    fn label(&self, world: &str, label: &str, on: bool, reason: Option<String>) -> Result<(), Refusal>;

    // ---- Unity projects (only what needs the app; the rest is `orbiters_projects`) ----

    /// What this computer has of a Unity project's world that may be shared: the add-on's own pictures of it, and the person's
    /// VRChat pictures.
    fn world_media(&self, world: &str) -> Result<MediaSeen, Refusal>;
    /// Shares one of the add-on's own captures of a Unity project's world as its 3D view (asks [`Class::Publish`]), or the
    /// person's VRChat pictures of it (asks [`Class::Pictures`], each time, with their names).
    fn share_media(&self, media: &[MediaHandle]) -> Result<(), Refusal>;
    /// Something the Unity projects tab shows changed: its window looks again.
    fn projects_changed(&self);
}

#[cfg(any(test, feature = "fake"))]
pub mod fake;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_is_never_the_same_twice_and_never_says_itself() {
        let (a, b) = (GameHandle::issue(), GameHandle::issue());
        assert_ne!(a, b);
        assert_eq!(format!("{a:?}"), "GameHandle(…)");
        assert!(!format!("{:?}", Start { seat: Seat::Shared { profile: None }, to: To::Made(InstanceHandle::issue()), width: 1, height: 1 }).contains('-'));
    }
}
