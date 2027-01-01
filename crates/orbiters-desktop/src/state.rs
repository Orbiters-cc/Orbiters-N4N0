//! Everything the interface shows lives in one [`Snapshot`], republished on every change. Its parts are
//! [`Slice`]s (`orbiters_core::slice`): a publish copies none of them, and a link sends the window and the overlay only
//! the parts that changed (`crate::ipc`).

use orbiters_core::protocol::{AudioDeviceInfo, CaptureStats, CoverageMap, SpoutSourceInfo};
use orbiters_core::reconstruction::Stage;
use orbiters_core::settings::Settings;
use orbiters_core::slice::Slice;
use orbiters_i18n::{mark, tr};
use orbiters_core::vrchat_log::WorldState;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureState {
    Idle,
    Starting,
    Recording,
    Paused,
    Stopping,
    Importing,
}

/// What macOS must allow before the panels around VRChat's menus can work there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrbitNeeds {
    /// Screen Recording: the picture of VRChat's window, which says when a menu is open.
    ScreenRecording,
    /// Input Monitoring: which keys are pressed, where macOS hides them without it.
    InputMonitoring,
}

impl OrbitNeeds {
    /// What it keeps from working, and what to do, in English.
    pub fn words(self) -> &'static str {
        match self {
            Self::ScreenRecording => orbiters_i18n::mark("macOS does not let Orbiters - N4N0 see VRChat's window, so it cannot know when its menus open. Allow it, switch Orbiters - N4N0 on in System Settings if macOS opens it, then quit and reopen Orbiters - N4N0."),
            Self::InputMonitoring => orbiters_i18n::mark("macOS does not tell Orbiters - N4N0 which keys are pressed in VRChat, so Esc and R may not bring these menus. Allow Input Monitoring, switch Orbiters - N4N0 on in System Settings if macOS opens it, then quit and reopen Orbiters - N4N0."),
        }
    }
}

/// Where the worn avatar is that may go out on the desktop (`crate::buddy`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuddyStage {
    /// At home, or not read yet.
    #[default]
    In,
    /// Its process has everything of it: it can come out.
    Ready,
    Out,
    /// It stands in Home's place, still in its own window: Home can have it.
    Landed,
}

/// Home's place for it, on the desktop, in its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuddyDoor {
    /// Under its feet.
    pub at: [f32; 2],
    /// How tall it stands there, to the top of its head.
    pub tall: f32,
    /// The process whose window that is.
    pub process: u32,
}

/// The avatar on the desktop, and Home's place for it, for the one to find the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BuddyStatus {
    pub stage: BuddyStage,
    /// None while Home is not to be seen.
    pub door: Option<BuddyDoor>,
    /// Home lets it go; and shows it down in its crouch until it is to be seen out there.
    pub left: bool,
    /// So many seconds it waited there for that.
    pub waited: Option<f32>,
    /// Home shows it again: its own window goes.
    pub taken: bool,
    /// Nobody sent it out yet, but somebody may in a moment: its process gets everything ready.
    #[serde(default)]
    pub ahead: bool,
    /// It came home by itself, as something of its process went wrong: said on Home until it goes out again.
    pub fell: bool,
    /// And it had not been out at all.
    #[serde(default)]
    pub stayed: bool,
    /// It has yet to come out, and its process sees what keeps it.
    #[serde(default)]
    pub held: Option<BuddyHeld>,
    /// A game runs on this computer: it stays on the taskbar, and looks at no window and no pointer.
    #[serde(default)]
    pub game: bool,
    /// The computer has heavy work to do for others: it makes way, unless the person wants to see it all the same (`home.force_show`).
    #[serde(default)]
    pub heavy: bool,
    /// Its pictures came too seldom to look smooth the last time it went about, under twenty a second: for the measurements.
    #[serde(default)]
    pub slow: bool,
}

/// Why the avatar does not come out though it could.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuddyHeld {
    /// Something fills the display.
    Full,
    /// Nobody sees the displays: locked, or off.
    Dark,
}

/// What its process and Home say of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuddyWord {
    Ready,
    Out,
    Landed,
    /// It is home, or there is none to be out: its process ends.
    Home,
    /// It cannot go on; its log says why.
    Failed,
    Door { at: Option<BuddyDoor> },
    /// This keeps it from coming out, or nothing does any more.
    Held { by: Option<BuddyHeld> },
    /// Its pictures come too seldom to look smooth, or often enough again.
    Slow { on: bool },
    /// The mouse is by what sends it out.
    Near,
    /// Home lets it go; with how long it waited, where it stands there, down in its crouch.
    Leaves { waited: Option<f32> },
    /// Home shows it again.
    Taken,
}

/// What the panels around VRChat's menus can do now: for Settings to tell the person.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrbitStatus {
    #[cfg(target_os = "macos")]
    #[serde(default)]
    pub recording_windows: Option<RecordingWindows>,
    /// What is in the way, in words, none when they can show (desktop: exclusive full screen; VR: no trigger block; a Mac: what macOS does not allow).
    pub note: Option<String>,
    /// On a Mac: what macOS must allow first, which Settings offers to ask for.
    #[serde(default)]
    pub needs: Option<OrbitNeeds>,
    /// On a Mac, with the game in sight: how the parts are pointed at.
    #[serde(default)]
    pub pointing: Option<OrbitPointing>,
    /// SteamVR's "Experimental overlay input overrides": `None` where it is not known (no SteamVR).
    pub steamvr_overrides: Option<bool>,
    /// Why the tiles around VRChat's camera cannot show, in words, as `note`.
    #[serde(default)]
    pub camera_note: Option<String>,
    pub camera_provisional: bool,
    pub camera_panel_seen_ns: Option<u64>,
    pub camera_scale_measured: bool,
    /// The overlay wants the worn avatar's camera marks on (a Reposition measures, or the camera's Translate or QR code mode keeps the tools
    /// on its panel): the controller sets `N4N0/Capture/Marks` to it.
    #[serde(default)]
    pub camera_marks: bool,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordingWindows {
    pub game: u32,
    pub owner: u32,
    pub panels: Vec<u32>,
}

/// How the parts around VRChat's menus are pointed at on a Mac, which its engine decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrbitPointing {
    /// The engine lets the mouse go in VRChat's menus and says so: with no key.
    Free,
    /// An engine from before, or one whose word of the mouse is not there: Left Option.
    LeftOption,
}

impl OrbitPointing {
    pub fn words(self) -> &'static str {
        match self {
            Self::Free => orbiters_i18n::mark("Point and click, with no key: VRChat's Quick Menu leaves you the mouse. Around its wheel, push past the edge to a tool, then scroll one notch or rest on it."),
            Self::LeftOption => orbiters_i18n::mark("Hold Left Option to point: the engine this VRChat started with keeps the mouse for it. With Obelisk's engine 0.1.16 or later and Use VRChat's mouse and camera on, no key is needed."),
        }
    }
}

/// What live translation in VR is doing (the orbit menu's Translation and Settings show it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TranslateStatus {
    pub state: TranslateState,
    /// Translations shown now, and lines of text followed.
    pub shown: u32,
    pub lines: u32,
    /// What a look costs on average (reading, placing, painting), milliseconds of the reading thread.
    pub look_ms: Option<u32>,
    /// The AI server in use or found, and the models it offers (for Settings' choice of model).
    pub server: Option<String>,
    pub models: Vec<String>,
    /// How long the batch on its way has been waited for, seconds.
    #[serde(default)]
    pub waited_s: Option<u32>,
    /// The AI server's model in use, when it is too small to translate well.
    #[serde(default)]
    pub small_model: Option<String>,
    /// How translations follow VRChat's world as the person moves (batch 1130 M round 11).
    #[serde(default)]
    pub world: WorldFollow,
    /// A recording of how it follows runs: seconds left.
    #[serde(default)]
    pub recording_s: Option<u32>,
    /// Looks read since it was turned on, and the first line one found (a few words of it): the On button says "no text found
    /// yet" or that line (batch 1203).
    #[serde(default)]
    pub looks: u32,
    #[serde(default)]
    pub first_line: Option<String>,
    /// Seconds in the state shown now (the On button says how long a stage usually takes beside it).
    #[serde(default)]
    pub state_s: u32,
    /// The built-in translator's model in this computer's memory, when it is the one translating (batch 1203): which process
    /// holds it, where it is, and that process's memory before translation was turned on. Kept after Off until the model is
    /// let go, and after, so the page can show its memory going back to nothing.
    #[serde(default)]
    pub model: Option<TranslateModel>,
    /// A reader turned off a moment ago is still finishing (its look, its model being let go): Off is not done yet, and On
    /// waits for it, so that two models are never in memory at once (batch 1208).
    #[serde(default)]
    pub ending: bool,
}

/// How live translation in VR follows VRChat's world (walking, turning and jumping with the sticks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorldFollow {
    /// Not translating.
    #[default]
    Unknown,
    /// The avatar was just asked to drop N4N0's world anchor; no reading came yet.
    Waiting,
    /// N4N0's anchor at the eyes (N4N0 1.0.26 on, Toolkit 0.5.10 on).
    Eyes,
    /// N4N0's first anchor, at the head bone (N4N0 1.0.25, Toolkit 0.5.6 to 0.5.9).
    Head,
    /// No reading came: the avatar has no N4N0 world anchor (or VRChat's OSC does not reach the app); the sticks and VRChat's
    /// speeds alone say how the world moves.
    NoAnchor,
}

/// The built-in translator's model in memory ([`TranslateStatus::model`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TranslateModel {
    /// The role of the process that reads and translates ("overlay" in VR, "orbit-desktop" on the desktop): its row in the
    /// footprint ([`crate::footprint_view`]) is where its memory is measured.
    pub role: String,
    /// That process's own memory (Task Manager's) before translation was turned on, MB: the model's share is what it holds
    /// beyond this.
    pub before_mb: Option<f32>,
    pub held: ModelHeld,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelHeld {
    /// Being read into memory.
    #[default]
    Loading,
    InMemory,
    /// Let go (translation turned off): its memory goes back to the system.
    Released,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum TranslateState {
    /// Turned off, or the overlay not running.
    #[default]
    Off,
    /// Downloading the text reader (bytes so far, in all).
    Downloading { done: u64, total: u64 },
    /// Downloading the translator built into the app, no AI app answering on this computer (bytes so far, in all).
    DownloadingTranslator { done: u64, total: u64 },
    Starting,
    /// Reading what the headset shows; nothing waits for a translation.
    Looking,
    /// Lines waiting for the translator.
    Translating(u32),
    /// The translator getting ready (an AI server loading its model) before its first batch.
    Waking,
    /// A menu or SteamVR's dashboard covers the view.
    Paused,
    /// Translations show only through a pane (the hand-held frame, or VRChat's camera with its Translate tile on) and none is aimed: out of view, or not held still.
    Aim { camera: bool },
    /// Orbiters is chosen, but its notice was not accepted yet.
    NeedsAgreement,
    /// An address is chosen, but none was typed.
    NeedsAddress,
    /// No AI app answers on this computer.
    NoLocalTranslator,
    /// Something in the way: `key` is an English text (`mark`ed) the surfaces translate, `detail` a technical detail.
    Problem { key: String, detail: Option<String> },
    /// The built-in translator's model being read into memory (reading the screen meanwhile).
    LoadingTranslator,
    /// Too little memory free for the built-in translator: what is free and what it needs, MB.
    NoMemory { free_mb: u32, needs_mb: u32 },
    /// On the desktop: VRChat is not running, or its window is not on the screen to be read.
    NoVrchat,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VrchatStatus {
    pub running: bool,
    /// Process id while it runs (its sound can be recorded).
    #[serde(default)]
    pub pid: Option<u32>,
    /// A slice: the people in the instance travel when the world's state changes, not with the avatar's speed.
    pub world: Slice<WorldState>,
    pub log_found: bool,
    /// How VRChat moves the avatar, once its parameters said so: the SteamVR tab's walk boost carries only while VRChat
    /// walks the avatar itself.
    #[serde(default)]
    pub motion: Option<AvatarMotion>,
    /// It runs on another device of the network ([`LanStatus`]): it takes nothing of this computer's GPU or processor.
    #[serde(default)]
    pub remote: bool,
    /// Every VRChat running on this computer, in the order they started; one of them is the target (the one followed, which
    /// pictures are taken in). Empty while none runs; one entry when only one does.
    #[serde(default)]
    pub runs: Vec<VrchatRunShown>,
}

orbiters_core::parts!(VrchatStatus { plain: [running, pid, log_found, motion, remote, runs], slices: [world], identity: [], nested: [] });

/// One VRChat running on this computer, as the interface shows it (controller/vrchats.rs).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VrchatRunShown {
    pub pid: u32,
    /// VRChat's profile (`--profile`): each holds its own account.
    pub profile: u32,
    /// Whether `profile` is known (its log said its arguments); until then it says 0 and means "not known yet".
    #[serde(default)]
    pub profile_known: bool,
    /// The account signed in, once its log said.
    pub account: Option<String>,
    /// That account's VRChat user id, while its log says it is the one signed in and its command line names one profile.
    #[serde(default)]
    pub account_id: Option<String>,
    /// Its log says nobody is signed in (its sign-in page).
    #[serde(default)]
    pub signed_out: bool,
    /// Its own log is read: what it says of whose this VRChat is counts.
    #[serde(default)]
    pub logged: bool,
    pub world: Option<String>,
    /// Where its own log says it is, and what became of the places handed to it (a launch's arrival is told by it).
    #[serde(default)]
    pub travels: orbiters_core::vrchat_log::Travels,
    /// Desktop or VR, once known.
    pub desktop: Option<bool>,
    /// Whether its camera is open (its own OSCQuery tree), when it could be asked.
    pub camera: Option<bool>,
    pub driver: VrchatDriverShown,
    /// The one the app follows and takes pictures in.
    pub target: bool,
    /// The person chose it (rather than it being the default, their own).
    pub chosen: bool,
}

/// Who drives a VRChat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum VrchatDriverShown {
    /// The person's own.
    #[default]
    Person,
    /// An agent through the add-on, in this session (shortened id, `main` for the add-on's main session).
    Agent { session: String },
    /// Started by the add-on for an agent, held by no session now.
    Left,
}

impl VrchatStatus {
    /// The VRChat followed (pictures are taken in it), when several run: `None` with one VRChat or none, where nothing
    /// needs saying.
    pub fn several_target(&self) -> Option<&VrchatRunShown> {
        if self.runs.len() < 2 {
            return None;
        }
        self.runs.iter().find(|r| r.target)
    }
}

impl VrchatStatus {
    /// Whether a VRChat runs on this very computer: what shares its GPU, and what its log, Spout and sound come from.
    pub fn runs_here(&self) -> bool {
        self.running && !self.remote
    }
}

/// How the app stands with VRChat on the network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanLink {
    /// Not looking: VRChat runs on this computer, or OSC is off.
    #[default]
    Off,
    /// This computer is on no local network.
    NoNetwork,
    /// The system keeps the app off the local network: it is asking, or was told no.
    NotAllowed,
    /// No VRChat found yet.
    Looking,
    /// Several found: the person chooses.
    Choose,
    /// A VRChat is chosen but neither answers nor sends anything.
    Waiting,
    /// VRChat answers or sends.
    Connected,
}

/// VRChat on the network, where VRChat does not run on this computer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LanStatus {
    pub link: LanLink,
    /// Every VRChat on the network now.
    pub found: Vec<orbiters_core::lan::FoundVrchat>,
    /// The one talked with: its address, and what to call it.
    pub peer: Option<std::net::Ipv4Addr>,
    pub peer_label: Option<String>,
    /// This computer's address on that network, for what a PC's launch options must say.
    pub this_computer: Option<std::net::Ipv4Addr>,
}

/// What VRChat's own avatar parameters (`InStation`, `Seated`, `VelocityMagnitude`) say of its moving. The speed is
/// kept unrounded, with the local receive time. OSC can send only changes: age alone is not a stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AvatarMotion {
    pub in_station: bool,
    pub seated: bool,
    /// Metres a second.
    pub speed: f32,
    pub speed_at_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OscStatus {
    pub enabled: bool,
    pub listening: bool,
    pub advertising: bool,
    pub port: Option<u16>,
    pub last_event: Option<String>,
    pub error: Option<String>,
    /// VRChat's own OSCQuery service was found (current values can be read at session start).
    pub vrchat_found: bool,
    /// Distinct OSC addresses VRChat sent values for (avatar parameters, poses).
    pub values: usize,
    /// VRChat sent something within the last minute. It sends avatar parameters only to OSC services it found:
    /// off while VRChat runs, the avatar's buttons (Talk, a hand on N4N0) do not reach Orbiters.
    #[serde(default)]
    pub receiving: bool,
    /// VRChat sent something within the last few seconds (`controller::OSC_HEARD_LATELY`): what a Drop's "in the world" leans on, where a minute
    /// says nothing of OSC turned off in VRChat a moment ago (CT5).
    #[serde(default)]
    pub heard_lately: bool,
    /// VRChat's OSC is off as far as Orbiters can tell (`controller::OscOffWatch`, batch 1227 round 5): a VRChat has run on this
    /// computer past its start, nothing came from it for 45 s and its OSCQuery tree lists no value for half a minute (VRChat's
    /// service keeps answering with OSC off). The camera tools then say how to turn it on. Never from VRChat's camera being closed
    /// or still: with OSC on, the tree lists the avatar's values whatever its camera does.
    #[serde(default)]
    pub vrchat_silent: bool,
    /// With [`Self::vrchat_silent`]: another program holds VRChat's OSC input port (this one), so VRChat may have OSC on and
    /// be unable to use it.
    #[serde(default)]
    pub vrchat_port_taken: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaptureStatus {
    pub live: bool,
    pub state: CaptureState,
    pub session_dir: Option<PathBuf>,
    pub source: Option<String>,
    pub stats: Option<CaptureStats>,
    pub error: Option<String>,
    /// Camera positions (Unity world) of the running capture, thinned out.
    pub trail: Vec<[f32; 3]>,
    /// The last recording was saved with something in it: what `error` says did not stop it.
    #[serde(default)]
    pub saved: bool,
    /// Capture started by the Action Menu (OSC) rather than the interface.
    pub from_osc: bool,
    /// What the running capture's depth frames have seen so far, with hints.
    #[serde(default)]
    pub coverage: Option<CoverageMap>,
    /// The running capture is a 3D picture (its camera flies on its own: no coverage to follow).
    #[serde(default)]
    pub photo_3d: bool,
    /// Why frames come without the capture strip, while they do and after a recording that never had it.
    #[serde(default)]
    pub no_strip: Option<NoStrip>,
    /// What the running or last 3D picture is of: `None` for a recording.
    #[serde(default)]
    pub picture: Option<orbiters_core::settings::PictureMode>,
    /// The running or last 3D picture of people: how many have been found, and how many of them the camera has gone to.
    #[serde(default)]
    pub people: Option<(usize, usize)>,
    /// Who the running or last capture left out, and what the person should know about it.
    #[serde(default)]
    pub left_out: LeftOut,
}

/// Who a capture left out of the picture.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub wearer: orbiters_core::picture::Left,
    pub others: orbiters_core::picture::Left,
    /// Why somebody is in the picture after all, and what to do about it.
    pub why: Option<String>,
}

/// Why frames come without the capture strip: no camera pose, so no keyframes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoStrip {
    /// VRChat's camera has Local User off, which culls the capture kit with the avatar.
    MaskOff,
    /// The worn avatar has no capture kit.
    NoKit,
    /// The kit and the mask are on: a world's depth of field or motion blur, or an old upload.
    NotDrawn,
    /// VRChat does not say (OSC is off, or it did not answer).
    Unknown,
}

impl NoStrip {
    /// The sentence the person reads, once a stretch.
    pub fn message(self) -> &'static str {
        tr(self.message_english())
    }

    /// The same in English, for what AI clients read (the add-on's state): never translated.
    pub fn message_english(self) -> &'static str {
        match self {
            Self::MaskOff => mark("VRChat's camera has Local User off, which hides your avatar from the camera and N4N0's capture kit with it, so there is no camera pose and there are no keyframes. Turn Local User on in the camera's Mask menu."),
            Self::NoKit => mark("The avatar you are wearing has no N4N0 capture kit, so there is no camera pose and there are no keyframes. Wear an avatar with N4N0, or add N4N0 to this one in My Avatar and upload it."),
            Self::NotDrawn => mark("N4N0's capture kit and Local User are on, but the capture strip is not in the picture, so there are no keyframes. A world's depth of field or motion blur can wipe it. If it never shows, update N4N0 in My Avatar and upload the avatar again."),
            Self::Unknown => mark("No capture strip in the picture, so there is no camera pose and there are no keyframes. Check that you wear an avatar with N4N0 and that Local User is on in the camera's Mask menu."),
        }
    }

    /// What to do, in the two short lines the camera's own note has: the whole sentence is cut there before it says so.
    pub fn note(self) -> &'static str {
        tr(match self {
            Self::MaskOff => mark("Turn Local User on in the camera's Mask menu."),
            Self::NoKit => mark("Your avatar has no capture kit: 3D pictures need an avatar with N4N0."),
            Self::NotDrawn => mark("N4N0's capture strip is not in the picture: this world may wipe it."),
            Self::Unknown => mark("Wear an avatar with N4N0, and turn Local User on in the camera's Mask menu."),
        })
    }

    /// The few words the page's tile has room for.
    pub fn short(self) -> &'static str {
        tr(match self {
            Self::MaskOff => mark("Local User is off"),
            Self::NoKit => mark("no capture kit on this avatar"),
            Self::NotDrawn => mark("the world may wipe it"),
            Self::Unknown => mark("no camera pose"),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StorageStatus {
    pub sessions_dir: PathBuf,
    pub used_bytes: u64,
    pub free_bytes: Option<u64>,
    pub limit_gb: f64,
    pub sessions: usize,
    /// Of `used_bytes`, the capture files of reconstructed sessions (their frames, depth and sound), which keeping only
    /// their 3D views frees, in that many sessions.
    #[serde(default)]
    pub capture_bytes: u64,
    #[serde(default)]
    pub capture_sessions: usize,
}

/// Space being freed (controller/cleanup.rs), for good: the capture files of sessions whose 3D views stay, and sessions
/// that go whole.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CleanupJob {
    /// Waiting, in order: sessions keeping only their 3D view, then sessions going whole.
    pub trim: Vec<PathBuf>,
    pub delete: Vec<PathBuf>,
    /// The session being done now, and whether it goes whole.
    pub current: Option<(PathBuf, bool)>,
    /// Bytes freed so far, of what the whole job frees (as measured when it was asked).
    pub freed: u64,
    pub total: u64,
}

impl CleanupJob {
    /// Whether the job has `dir` still to do or doing: `Some(true)` when it goes whole.
    pub fn of(&self, dir: &std::path::Path) -> Option<bool> {
        match &self.current {
            Some((current, whole)) if current == dir => Some(*whole),
            _ if self.trim.iter().any(|d| d == dir) => Some(false),
            _ if self.delete.iter().any(|d| d == dir) => Some(true),
            _ => None,
        }
    }

    /// Adds sessions to do, each once (one already waiting or being done keeps its place).
    pub fn add(&mut self, trim: &[PathBuf], delete: &[PathBuf]) {
        for dir in trim {
            if self.of(dir).is_none() {
                self.trim.push(dir.clone());
            }
        }
        for dir in delete {
            if self.of(dir).is_none() {
                self.delete.push(dir.clone());
            }
        }
    }

    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.freed as f64 / self.total as f64).min(1.0) as f32
        }
    }
}

/// Where the Orbiters account stands (the one the Unity tools share).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AccountState {
    /// Not read yet.
    #[default]
    Unknown,
    SignedOut,
    /// Saved by a tool, being checked with Orbiters.
    Checking {
        username: Option<String>,
    },
    SignedIn {
        username: String,
    },
    /// The saved sign-in was refused: expired, or signed out everywhere.
    Expired {
        username: Option<String>,
    },
    /// Orbiters could not be reached to check it.
    Offline {
        username: Option<String>,
    },
    /// Finishing in the browser: Connect on the page that opened there.
    SigningIn,
}

impl AccountState {
    /// The account's name when one is saved.
    pub fn username(&self) -> Option<&str> {
        match self {
            AccountState::SignedIn { username } => Some(username),
            AccountState::Checking { username } | AccountState::Expired { username } | AccountState::Offline { username } => username.as_deref(),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountStatus {
    pub state: AccountState,
    /// The Unity tools are set to the development server.
    pub development: bool,
    /// The last sign-in problem.
    pub error: Option<String>,
    /// The member signed in, as pages key what is theirs: the environment and the id ("production/42"), never a name; none
    /// while nobody is, or who it is is not known.
    #[serde(default)]
    pub member: Option<String>,
    /// The saved account's file, read before, cannot be read now: who is signed in is not known until it can.
    #[serde(default)]
    pub unreadable: bool,
}

impl AccountStatus {
    /// What a surface says while VRChat's account waits to be known again.
    pub fn connecting(&self) -> &'static str {
        if self.unreadable {
            orbiters_i18n::tr("Your Orbiters account can't be read here: trying again…")
        } else {
            orbiters_i18n::tr("Connecting to VRChat…")
        }
    }
}

/// How Fast walk carries the person now, as the SteamVR overlay says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalkPath {
    /// Orbiters - N4N0's SteamVR driver moves every device: other applications that move the play space add up with it.
    Driver,
    /// The play space itself moves, the lesser way: another application that moves it puts the person back.
    PlaySpace(WhyPlaySpace),
}

/// Why Fast walk moves the play space rather than going through the driver: what would change that.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhyPlaySpace {
    /// SteamVR did not load the driver: its next start will.
    NotRunning,
    /// SteamVR started before this version was installed and runs its older driver: its next start loads this one.
    OldDriver,
    /// SteamVR's Safe Mode turned the driver off.
    SafeMode,
    /// Turned off in SteamVR's Manage Add-ons.
    TurnedOff,
    /// The person turned it off in Settings.
    Setting,
    /// The driver did not move every device here.
    Refused,
    /// Some devices that move with the person come from another tracking system than the headset's (Vive trackers with a
    /// Quest, aligned by Space Calibrator): a calibration add-on moves those devices' poses after the driver's walk, turned by
    /// its calibration, so the play space is moved instead, which SteamVR applies to every device after every driver.
    OtherTrackingSystem,
    WaitingForHeadset,
    WaitingForSetup,
    WaitingForPreview,
    UnsafePreview,
}

impl WalkPath {
    /// The same in a few words, for where there is one line for it.
    pub fn lesser_short(self) -> Option<&'static str> {
        use orbiters_i18n::mark;
        match self {
            WalkPath::Driver | WalkPath::PlaySpace(WhyPlaySpace::Setting) => None,
            WalkPath::PlaySpace(WhyPlaySpace::OldDriver) => Some(mark("The updated tracking driver is installed. Restart SteamVR to use it.")),
            WalkPath::PlaySpace(WhyPlaySpace::WaitingForHeadset) => Some(mark("Fast walk is paused until SteamVR can track your headset again.")),
            WalkPath::PlaySpace(WhyPlaySpace::WaitingForSetup) => Some(mark("Fast walk is paused until SteamVR makes your play space available.")),
            WalkPath::PlaySpace(WhyPlaySpace::UnsafePreview) => Some(mark("Fast walk paused because the play space could not be verified. Check tracking, then turn Fast walk off and on.")),
            WalkPath::PlaySpace(WhyPlaySpace::WaitingForPreview) => Some(mark("Fast walk is waiting for SteamVR to show the last play-space adjustment.")),
            WalkPath::PlaySpace(WhyPlaySpace::NotRunning) => Some(mark("Restart SteamVR once for the better Fast walk.")),
            WalkPath::PlaySpace(WhyPlaySpace::SafeMode | WhyPlaySpace::TurnedOff) => Some(mark("Turn orbiters_smooth on in SteamVR for the better Fast walk.")),
            WalkPath::PlaySpace(WhyPlaySpace::Refused) => Some(mark("The driver could not carry your devices here.")),
            WalkPath::PlaySpace(WhyPlaySpace::OtherTrackingSystem) => Some(mark("Fast walk moves the play space to keep your trackers aligned.")),
        }
    }

    /// What to say and do about it: `None` while the walk goes through the driver, or the person chose not to.
    pub fn lesser_words(self) -> Option<&'static str> {
        use orbiters_i18n::mark;
        match self {
            WalkPath::Driver | WalkPath::PlaySpace(WhyPlaySpace::Setting) => None,
            WalkPath::PlaySpace(WhyPlaySpace::OldDriver) => Some(mark("The updated tracking driver is installed. Restart SteamVR to use it.")),
            WalkPath::PlaySpace(WhyPlaySpace::WaitingForHeadset | WhyPlaySpace::WaitingForSetup | WhyPlaySpace::WaitingForPreview | WhyPlaySpace::UnsafePreview) => self.lesser_short(),
            WalkPath::PlaySpace(WhyPlaySpace::NotRunning) => {
                Some(mark("Restart SteamVR once for the better Fast walk. Until then it moves the play space, so OVR Advanced Settings' drag and turn put you back."))
            }
            WalkPath::PlaySpace(WhyPlaySpace::SafeMode) => {
                Some(mark("SteamVR's Safe Mode turned the driver off: turn orbiters_smooth on in Manage Add-ons for the better Fast walk. Until then OVR Advanced Settings' drag and turn put you back."))
            }
            WalkPath::PlaySpace(WhyPlaySpace::TurnedOff) => {
                Some(mark("Turn orbiters_smooth on in SteamVR's Manage Add-ons for the better Fast walk. Until then OVR Advanced Settings' drag and turn put you back."))
            }
            WalkPath::PlaySpace(WhyPlaySpace::Refused) => {
                Some(mark("The driver could not carry all your devices, so Fast walk moves the play space. OVR Advanced Settings' drag and turn put you back. See walk-boost.log."))
            }
            WalkPath::PlaySpace(WhyPlaySpace::OtherTrackingSystem) => Some(mark(
                "Your trackers use another tracking system than your headset (aligned by Space Calibrator, for instance), so Fast walk moves the play space: that keeps every tracker on your body. OVR Advanced Settings' drag and turn put you back.",
            )),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SteamVrStatus {
    /// SteamVR's server runs.
    pub running: bool,
    /// Its process id while it runs (`vrserver`): a SteamVR quit and started again is another one.
    #[serde(default)]
    pub pid: Option<u32>,
    /// The Orbiters overlay is connected (a tab in SteamVR's dashboard).
    pub overlay: bool,
    /// How Fast walk carries the person, as the overlay last said.
    #[serde(default)]
    pub walk_path: Option<WalkPath>,
    /// How far (metres) from their place Fast walk, switched off, leaves the person: "Back to my place" is offered then.
    #[serde(default)]
    pub walk_left: Option<u16>,
    /// Someone wears the headset (SteamVR's activity level, read by the overlay); `None` without the overlay.
    #[serde(default)]
    pub headset_in_use: Option<bool>,
    /// The avatar is worn in the headset, before VRChat runs (`overlay::worn`): it is let go of everywhere else.
    #[serde(default)]
    pub avatar_worn: bool,
    /// Who tells what its face does now.
    #[serde(default)]
    pub avatar_face: crate::worn_face::FaceFrom,
    /// The space calibration and the space drag, as the overlay last said.
    #[serde(default)]
    pub space: crate::vr_space::SpaceStatus,
    /// The last thing asked of them, and which it is.
    #[serde(default)]
    pub space_ask: Option<(u64, crate::vr_space::Ask)>,
    /// The latest T-pose calibration.
    pub calibration: Option<CalibrationInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalibrationInfo {
    pub head_height_m: f32,
    pub arm_span_m: f32,
    pub devices: usize,
    /// Unix time in milliseconds.
    pub utc_ms: u64,
}

/// When the 3D of a capture is made, where the person chose it for that one (batch 1235).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MakeWhen {
    /// Beside the game, whatever the setting says.
    Now,
    /// Once they leave VR, or the headset has been off a minute.
    AfterVr,
    /// Once the game on this screen is closed: another computer was to make it, for the game's sake, and did not (batch 1236).
    AfterGame,
}

/// The running reconstruction (one at a time).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReconstructionJob {
    pub session_dir: PathBuf,
    pub stage: Stage,
    /// Of the stage: decoded frames while loading, steps while training.
    pub progress: f32,
    pub iteration: u32,
    pub iterations: u32,
    pub gaussians: usize,
    /// The latest held-out PSNR (dB).
    pub psnr: Option<f32>,
    /// Training time so far.
    pub seconds: f32,
    /// On the integrated GPU, while VRChat runs (settings' `reconstruct_while_playing`).
    pub integrated: bool,
    /// Paused: its worker has gone or is going, a checkpoint holds where it stood, and it goes on by itself once what it
    /// gave way to is over.
    #[serde(default)]
    pub paused: bool,
    /// Going on from a pause: reading the session again, before its next step.
    #[serde(default)]
    pub resuming: bool,
    /// The share of the whole run a pause kept: what it shows never falls under this while it reads the session again.
    #[serde(default)]
    pub floor: f32,
    /// Its first, softer picture can be looked at (orbiters_core::reconstruction::read_first): the run is sharpening it.
    #[serde(default)]
    pub first: bool,
    /// More training for its finished result, while nobody uses the computer.
    #[serde(default)]
    pub improve: bool,
}

/// The whole run's progress: reading and seeding are short, training is most of it.
///
/// A pause's progress stays: a run going on from one reads the session again, and that never shows as going back.
pub(crate) fn overall_progress(j: &ReconstructionJob) -> f32 {
    let now = match j.stage {
        Stage::Loading => 0.05 * j.progress,
        Stage::Seeding => 0.05,
        Stage::Training => 0.06 + 0.92 * j.progress,
        Stage::Saving => 0.98,
    };
    now.max(j.floor)
}

impl ReconstructionJob {
    pub fn new(session_dir: PathBuf, integrated: bool) -> Self {
        Self { session_dir, stage: Stage::Loading, progress: 0.0, iteration: 0, iterations: 0, gaussians: 0, psnr: None, seconds: 0.0, integrated, paused: false, resuming: false, floor: 0.0, first: false, improve: false }
    }

    /// Where a checkpoint says a paused run stands.
    pub fn at(&mut self, iteration: u32, iterations: u32, gaussians: usize, psnr: Option<f32>, seconds: f32) {
        self.iteration = iteration;
        self.iterations = iterations;
        self.gaussians = gaussians;
        self.psnr = psnr.or(self.psnr);
        self.seconds = seconds;
        self.progress = iteration as f32 / iterations.max(1) as f32;
    }
}

/// What is sent to the Map explorer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UploadKind {
    Preview,
    Pictures,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UploadState {
    /// Building the web preview of the splats.
    Preparing,
    Sending,
    Done {
        added: usize,
        skipped: usize,
    },
    Failed {
        message: String,
    },
}

/// An upload to the Map explorer (the latest ones stay listed once finished).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UploadStatus {
    pub id: u64,
    pub world_id: String,
    pub world_name: String,
    pub kind: UploadKind,
    /// The session (preview) or the pictures sent.
    pub paths: Vec<PathBuf>,
    pub sent: u64,
    pub total: u64,
    pub state: UploadState,
}

impl UploadStatus {
    pub fn running(&self) -> bool {
        matches!(self.state, UploadState::Preparing | UploadState::Sending)
    }

    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.sent as f64 / self.total as f64) as f32
        }
    }
}

/// What this member added to the Map explorer (the tray service fetches it: the credential stays there).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MapsMine {
    pub worlds: Vec<orbiters_core::maps::MineWorld>,
    /// The last fetch failed (the worlds are the previous answer).
    pub error: Option<String>,
}

// N4N0's part of the snapshot, shared with the phone app (`orbiters_n4n0::status`).
pub use orbiters_n4n0::status::{
    AvatarView, CallContact, CallLink, CallPhase, CallView, CallsStatus, LocomotionView, N4n0Confirmation, N4n0Face, N4n0Light, N4n0Line, N4n0Status, N4n0Who,
    ProcessUsage, StateAction, StateView, StatesView, VoiceStatus,
};

/// VRChat's frames the SteamVR overlay saw, about ten seconds of them (contracts `Docs/world-performance.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameChunk {
    /// How long VRChat's frames were (from start to start), oldest first: what N4N0's screen on the avatar goes by.
    #[serde(default)]
    pub lengths_ms: Vec<f32>,
    /// SteamVR's client frame intervals, oldest first.
    pub intervals_ms: Vec<f32>,
    pub refresh_hz: Option<f32>,
    /// The headset's model (SteamVR's model number).
    pub headset: Option<String>,
    /// The graphics card driving the headset.
    pub gpu: Option<String>,
}

/// Updates of an installed app (controller/update.rs).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateStatus {
    /// The setup installed this copy: it updates itself (a development build does not).
    pub enabled: bool,
    /// The release channel it follows (the person's choice, else the feed's default).
    pub channel: String,
    /// The person chose that channel (in Settings or the setup); else it is the feed's default and follows it.
    pub chosen: bool,
    /// On the stable channel with a build newer than the latest stable release: that release, which "Install Stable
    /// now" puts in place of this build, and why it cannot when it would not read this build's data.
    pub stable_behind: Option<String>,
    pub stable_refused: Option<String>,
    pub state: UpdateState,
    /// The last look that reached Orbiters (Unix seconds).
    pub checked: Option<u64>,
    /// The person asked to restart once the running work ends ([`Snapshot::busy_with`]).
    pub restart_when_idle: bool,
    /// What's new (batch 1216 [6], `crate::release_notes`): the versions whose notes the window shows when it is first
    /// shown, newest first; emptied once it was closed on them ([`crate::ipc::UpdateAction::NotesSeen`]).
    #[serde(default)]
    pub whats_new: Vec<String>,
    /// Programs of the app Windows would not start in this run (Smart App Control or a policy of the computer: production
    /// 12-14, "capture worker: could not start (os 4551)"), as the update's setup can be: said beside the name in the window
    /// and in Settings, About, until one starts after all ([`crate::children::blocked`]).
    #[serde(default)]
    pub blocked_parts: Vec<BlockedPart>,
    /// A Mac's app that runs from a disk that cannot be written (its disk image): no update can replace it there, so none is offered to
    /// restart into; the person is told to move it (`controller::update::to_move_notice`).
    #[serde(default)]
    pub to_move: bool,
    /// The version whose download stopped on an error, until a download starts or a look ends otherwise: a look that merely failed is
    /// not said in a headset, this is.
    #[serde(default)]
    pub download_failed: Option<String>,
}

/// A program of the app that Windows can block on its own, and what goes without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockedPart {
    /// `orbiters-capture`: recordings, 3D pictures' captures, the microphones' list.
    Capture,
    /// `orbiters-reconstruct`: a recording made into a 3D picture, and the face finder.
    Reconstruct,
    /// `orbiters-voice`: N4N0's ears.
    Voice,
    /// `orbiters-call`: calls.
    Call,
}

impl BlockedPart {
    /// The part whose program is `program` (a path or a name, with or without `.exe`).
    pub fn of_program(program: &std::ffi::OsStr) -> Option<Self> {
        let stem = std::path::Path::new(program).file_stem()?.to_string_lossy().to_ascii_lowercase();
        match stem.as_str() {
            "orbiters-capture" => Some(Self::Capture),
            "orbiters-reconstruct" => Some(Self::Reconstruct),
            "orbiters-voice" => Some(Self::Voice),
            "orbiters-call" => Some(Self::Call),
            _ => None,
        }
    }

    /// Its program's file, as the person finds it in the app's folder and Windows names it.
    pub fn file(self) -> &'static str {
        match self {
            Self::Capture => "orbiters-capture.exe",
            Self::Reconstruct => "orbiters-reconstruct.exe",
            Self::Voice => "orbiters-voice.exe",
            Self::Call => "orbiters-call.exe",
        }
    }

    /// What the person is told the moment it is found blocked (once a run).
    pub fn notice(self) -> String {
        match self {
            Self::Capture => tr("Windows blocked the capture part of Orbiters - N4N0: no recordings or 3D pictures on this computer. Settings, About says what can be done.").into(),
            Self::Reconstruct => tr("Windows blocked the 3D picture maker of Orbiters - N4N0: recordings do not become 3D pictures on this computer. Settings, About says what can be done.").into(),
            Self::Voice => tr("Windows blocked N4N0's ears: N4N0 cannot hear you on this computer, typing still works. Settings, About says what can be done.").into(),
            Self::Call => tr("Windows blocked the call part of Orbiters - N4N0: no calls on this computer. Settings, About says what can be done.").into(),
        }
    }

    /// What goes without it, for Settings, About.
    pub fn means(self) -> String {
        match self {
            Self::Capture => tr!("The capture part ({file}): no recordings and no 3D pictures.", file = self.file()),
            Self::Reconstruct => tr!("The 3D picture maker ({file}): recordings do not become 3D pictures.", file = self.file()),
            Self::Voice => tr!("N4N0's ears ({file}): N4N0 does not hear you; typing still works.", file = self.file()),
            Self::Call => tr!("The call part ({file}): no calls.", file = self.file()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdateState {
    /// Up to date, or not looked yet.
    #[default]
    Idle,
    Checking,
    Downloading {
        version: String,
        fraction: f32,
    },
    /// Downloaded and checked: a restart installs it.
    Ready {
        version: String,
        notes: String,
        /// Older than this build: the latest stable chosen in its place, or the good build that replaces a withdrawn one.
        #[serde(default)]
        older: bool,
        /// Windows refused to run its setup (Smart App Control, a policy of the computer): said, and tried again only when
        /// asked (`controller::update::blocked_by_windows`).
        #[serde(default)]
        blocked: bool,
    },
    /// User asked to install the ready update: verifying the setup and restarting into it.
    Restarting {
        version: String,
        #[serde(default)]
        notes: String,
        #[serde(default)]
        older: bool,
    },
    Failed {
        message: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkerStatus {
    pub ready: bool,
    pub error: Option<String>,
}

/// The published state. A field that is a [`Slice`] is read as before (`snapshot.settings.sessions_dir`) and written as
/// before where the state is the controller's own (`s.capture.state = …`); what it adds is that a copy of the snapshot
/// shares it, and that [`Slice::same`] tells whether it changed between two snapshots without looking at it. The few
/// plain fields are small, and compared by value.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub smoothing_revision: u64,
    pub version: String,
    pub vrchat: VrchatStatus,
    pub sources: Slice<Vec<SpoutSourceInfo>>,
    /// Microphones the worker can record.
    pub mics: Slice<Vec<AudioDeviceInfo>>,
    pub osc: Slice<OscStatus>,
    #[serde(default)]
    pub lan: Slice<LanStatus>,
    pub capture: Slice<CaptureStatus>,
    pub settings: Slice<Settings>,
    pub storage: Slice<StorageStatus>,
    pub worker: Slice<WorkerStatus>,
    pub steamvr: Slice<SteamVrStatus>,
    pub reconstruction: Option<ReconstructionJob>,
    /// Sessions waiting to be reconstructed, next first.
    pub reconstruct_queue: Slice<Vec<PathBuf>>,
    /// The moment chosen for some of them, the one under way included; the others go by the setting.
    #[serde(default)]
    pub reconstruct_when: Slice<Vec<(PathBuf, MakeWhen)>>,
    #[serde(default)]
    pub account: Slice<AccountStatus>,
    /// A plain value for now, though it can hold a picture: the screenshots' scenarios assign it whole.
    pub vrchat_login: crate::controller::vrchat_login::Status,
    pub uploads: Slice<Vec<UploadStatus>>,
    /// Its jobs cannot be compared (what a share came to holds Orbiters' answers): sent whenever it was written to.
    pub capture_shares: Slice<Vec<crate::controller::shares::ShareJob>>,
    #[serde(default)]
    pub n4n0: N4n0Status,
    #[serde(default)]
    pub update: Slice<UpdateStatus>,
    /// Space being freed in the library.
    #[serde(default)]
    pub cleanup: Option<CleanupJob>,
    /// What "When SteamVR starts" last did to Windows' sound devices (Settings).
    #[serde(default)]
    pub vr_audio: Slice<crate::controller::vr_audio::Status>,
    /// The experimental add-on, the app's add-on (`crate::addon`): only filled in for an account the server says has it.
    #[serde(default)]
    pub bridge: crate::addon::shown::Status,
    /// Orbiters says the member signed in may have New Year's Day before its date (`controller/new_year.rs`).
    #[serde(default)]
    pub new_year_trial: bool,
    /// What the person allowed the add-on, what it asks them, and what it did with it.
    #[serde(default)]
    pub addon_consent: crate::addon::shown::Consent,
    /// The avatar out on the desktop.
    #[serde(default)]
    pub buddy: BuddyStatus,
    /// What the panels around VRChat's menus last said of themselves.
    #[serde(default)]
    pub orbit: Slice<OrbitStatus>,
    /// Live translation in VR, as the overlay last said.
    #[serde(default)]
    pub translate: Slice<TranslateStatus>,
    /// The FPS booster, as both surfaces show it.
    #[serde(default)]
    pub booster: Slice<crate::booster::Status>,
    /// Whether the avatar worn has N4N0's capture kit, as VRChat's parameters say: `None` when they do not say.
    #[serde(default)]
    pub worn_kit: Option<bool>,
    /// Whether that kit draws the camera marks (`N4N0/Capture/Marks` in VRChat's tree: built by Orbiters Toolkit 0.5.13 or later), what the
    /// camera's Reposition and its Translate and QR code modes find VRChat's panel by: `None` when the tree does not say.
    #[serde(default)]
    pub worn_marks: Option<bool>,
    /// VRChat's camera mask "Local User" (`/usercamera/LocalPlayer`) as VRChat last said it: while off, the camera leaves the wearer's avatar out,
    /// N4N0's camera marks with it. `None` when it has not said.
    #[serde(default)]
    pub camera_local_user: Option<bool>,
    /// Whether VRChat's camera is open, as VRChat last said: `None` when it has not said.
    #[serde(default)]
    pub camera_open_said: Option<bool>,
    /// VRChat's camera is open, and neither VRChat nor a capture kit tells where it is: a 3D picture first needs it moved a little.
    #[serde(default)]
    pub camera_place_unknown: bool,
    /// VRChat's own wrists (left, right) as its OSC last said them (`/tracking/vrsystem/*wrist/pose`: x, y, z, Euler x, y, z in Unity's axes),
    /// and when (`clock::now_ns`): VRChat's camera panel opens by its avatar's left hand and is grabbed from either (overlay `camera_reckon`).
    #[serde(default)]
    pub vrchat_wrists: [Option<[f32; 6]>; 2],
    #[serde(default)]
    pub vrchat_wrists_ns: [u64; 2],
    /// VRChat's own pose of its camera panel (`/usercamera/Pose`, in its world, Unity's axes), when it came (`clock::now_ns`), and its Smooth
    /// Movement (`/usercamera/SmoothMovement`; None: not said): the overlay keeps its copy of the panel on VRChat's with it (`camera_reckon::Resync`).
    #[serde(default)]
    pub vrchat_camera_pose: Option<[f32; 6]>,
    #[serde(default)]
    pub vrchat_camera_pose_ns: u64,
    /// That pose is VRChat's lens flying apart from its panel (its Flying, or a flight of N4N0's for a 3D capture): no word of where the panel is.
    #[serde(default)]
    pub vrchat_camera_flying: bool,
    #[serde(default)]
    pub vrchat_camera_smooth: Option<bool>,
    /// VRChat's camera Auto Level (`/usercamera/AutoLevelRoll` or `AutoLevelPitch`; None: not said): its pose then stays level, its place does not.
    #[serde(default)]
    pub vrchat_camera_level: Option<bool>,
    /// When VRChat last said its player moves (`VelocityX/Y/Z`, `AngularY` over OSC; the shared clock's ns): the camera's re-sync then reads
    /// VRChat's world anew rather than moving its copy.
    #[serde(default)]
    pub vrchat_world_moved_ns: u64,
    /// VRChat's avatar eye height (`/avatar/eyeheight`), for the camera's re-sync: its world scales with it.
    #[serde(default)]
    pub vrchat_eye_height: Option<f32>,
    pub camera_tools: crate::controller::camera_tools::Status,
    /// Explorer points: the notice on arriving in a world with no public 3D picture, the share buttons after a 3D
    /// picture, the member's points (controller/explorer.rs).
    #[serde(default)]
    pub explorer: crate::controller::explorer::Status,
    /// What friends share with the member (controller/shared_inbox.rs): Photos & captures follows it.
    #[serde(default)]
    pub shared_inbox: crate::controller::shared_inbox::Status,
    /// A private 3D capture could show inside VRChat now (`controller/private_captures.rs`).
    #[serde(default)]
    pub private_captures: bool,
    /// The Orbiters team's answers to what the member sent it (controller/feedback_news.rs).
    #[serde(default)]
    pub feedback: orbiters_core::feedback::mine::Waiting,
    /// Bumped each time the add-on's Unity projects tools change something the Unity projects tab shows: the tab
    /// looks again.
    #[serde(default)]
    pub projects_changed: u64,
    /// Bumped each time Orbiters' event stream says a VPM listing changed (`vpm_listing_changed`, batch 1201 F): the Unity
    /// projects tab asks Orbiters' own listings again at once.
    #[serde(default)]
    pub listings_changed: u64,
    /// The performance self-check's hint and the last Performance report (`perf`).
    #[serde(default)]
    pub perf: Slice<crate::perf::PerfView>,
    /// Home's launcher: friends, groups, invites, boops, the game (controller/launcher.rs).
    #[serde(default)]
    pub launcher: Slice<orbiters_core::launcher::LauncherState>,
    /// The friends in so far of a list still being read page by page (controller/launcher/pages.rs), for the friends column alone:
    /// `launcher` is only ever a whole list, or the one kept from before, so that whoever goes by who is not in it is never told a
    /// page that is missing. None once the list is whole.
    #[serde(default)]
    pub friends_coming: Slice<Option<orbiters_core::launcher_reading::Coming>>,
    /// The friends' bios by their id, those who wrote one, for the list's search (controller/friend_bios.rs).
    #[serde(default)]
    pub friend_bios: Slice<orbiters_core::friend_bios::Bios>,
    /// The service looked at the launcher's sources once since it started (the game, the list kept or read): until then
    /// `launcher` is not what Home is to show, and the window's first frame waits for it a moment (`App::ready_first_page`).
    #[serde(default)]
    pub launcher_looked: bool,
    /// The window minimised for long while VRChat runs offers to close to the tray (`crate::window_rest`): its offer,
    /// for the VR band to show, and what the band said of it.
    #[serde(default)]
    pub window_rest: WindowRest,
    /// The shared 3D view (contracts `Docs/n4n0-shared-view.md`, `controller/shared_view.rs`): friends here to show the
    /// small view to, the share this side makes, an offer to look at a friend's, the friend's view being looked at.
    #[serde(default)]
    pub shared_view: Slice<SharedViewStatus>,
    /// The avatar gun (controller/avatar_gun.rs): whether the worn avatar has it or a receiver, whether it is loaded, the
    /// picker asked for, and the hit player's card.
    #[serde(default)]
    pub avatar_gun: crate::controller::avatar_gun::Status,
    /// Public Avatars (controller/public_avatars.rs): the last Equip and how it went.
    #[serde(default)]
    pub public_avatars: crate::parts::public_avatars::Status,
    /// The own avatar whose build comes from VRChat for the studio: its id, bytes here, bytes in all (0: not known).
    pub avatar_build: Option<(String, u64, u64)>,
    /// The signed-in VRChat account's world favourites, for Previous instances' star (`crate::world_favorites`, read by controller/world_favorites.rs).
    #[serde(default)]
    pub world_favorites: crate::world_favorites::Status,
    /// Friend alerts N4N0's assistant keeps (controller/friend_watch.rs): the list (the N4N0 page), the alert up (the
    /// headset's band).
    #[serde(default)]
    pub friend_watch: crate::controller::friend_watch::Status,
    /// The Automation tab's rules and what they did (controller/automations.rs, batch 1215).
    #[serde(default)]
    pub automations: crate::automations_view::Status,
    /// The computer's OSC routes (controller/osc_routes.rs, batch 1237), and their values while a window shows them.
    #[serde(default)]
    pub osc_routes: crate::osc_routes_view::Status,
    #[serde(default)]
    pub osc_routes_live: crate::osc_routes_view::Values,
    /// What the flows can feel: what must be measured for them, and it while a page shows it (controller/senses.rs, batch 1239).
    #[serde(default)]
    pub senses: crate::senses_view::Status,
    /// Group photo announcements & "Want to play with you" notifications, plus the poster's auto-invite status (batch 1211).
    #[serde(default)]
    pub social_notice: crate::parts::social_notice::SocialNoticeState,
    /// Social (controller/social.rs, batch 1201 D): each friend's conversation kept on this computer, the instances history
    /// asked for.
    #[serde(default)]
    pub social: Slice<crate::parts::social::Status>,
    /// My devices: this app among the member's other Orbiters apps (Settings, My devices).
    #[serde(default)]
    pub devices: crate::devices::Status,
    /// VRChat's servers as status.vrchat.com says (controller/vrchat_service.rs): the window's side and All tools' corner.
    #[serde(default)]
    pub vrchat_service: crate::parts::vrchat_service::Status,
    /// VRChat's caches, as last measured or cleaned (controller/vrchat_cache.rs): Home and All tools.
    #[serde(default)]
    pub vrchat_cache: crate::parts::vrchat_cache::Status,
    /// Quit everything (controller/quit_all.rs): where it is, and what it came to.
    #[serde(default)]
    pub virtual_desktop_active: bool,
    pub video_cacher: crate::parts::video_cacher::Status,
    pub quit_all: crate::parts::quit_all::Status,
    /// Quick clean (controller/quick_clean.rs): VRChat's worlds and avatars, reconstructed captures' recordings.
    #[serde(default)]
    pub quick_clean: crate::parts::quick_clean::Status,
    /// Home's "Import database" cards (controller/db_import.rs, batch 1214).
    #[serde(default)]
    pub db_import: crate::parts::db_import::Status,
    /// The other VRChat tools on this computer, kept up to date while closed (controller/other_tools.rs, batch 1235).
    #[serde(default)]
    pub other_tools: crate::parts::other_tools::Status,
    /// The VRChat accounts linked to the member, and the offer to link the one played here (controller/vrchat_link.rs).
    #[serde(default)]
    pub vrchat_link: crate::parts::vrchat_link::Status,
    /// Moving VRChat's pictures (controller/move_pictures.rs).
    #[serde(default)]
    pub picture_move: crate::parts::move_pictures::Status,
    /// The whole computer, while a footprint panel shows (controller/n4n0.rs, round 5).
    #[serde(default)]
    pub footprint: crate::parts::footprint::Machine,
    /// Quick video recording to `.mp4` (`controller/video_rec.rs`).
    #[serde(default)]
    pub video_rec: VideoRecStatus,
    #[serde(default)]
    pub video_refused: VideoRefused,
}

/// The last video asked for that was not recorded, and why; `n` counts them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoRefused {
    pub n: u32,
    pub why: String,
}

/// Phase of a quick `.mp4` video recording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoRecState {
    #[default]
    Idle,
    Starting,
    Recording,
    Stopping,
}

/// Live status of quick video recording shown on the camera tools tile and desktop recording badge.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoRecStatus {
    pub session: u64,
    pub from_vr: bool,
    pub mic: bool,
    pub guide: orbiters_core::video::FramingGuide,
    pub state: VideoRecState,
    pub seconds: u64,
    pub path: Option<PathBuf>,
    pub source: Option<String>,
    pub error: Option<String>,
    /// True when recording VRChat's desktop window (no camera open), so desktop overlays exclude themselves from capture
    /// and display the floating recording badge.
    #[serde(default)]
    pub window_mode: bool,
    /// A desktop start from All tools needs its Stop badge even when the camera supplies the frames.
    pub desktop_badge: bool,
    /// True when Orbiters switched VRChat's camera to Stream mode for this recording (and will restore it on stop).
    #[serde(default)]
    pub switched_stream: bool,
    /// Per-process loopback is unsupported on this Windows version: the video has no game sound (never the whole system's).
    #[serde(default)]
    pub no_game_sound: bool,
    /// VRChat is not to be seen now (its window minimized; in the headset, the dashboard or another application): the video is
    /// black meanwhile, and says so where it is shown (REC-03).
    #[serde(default)]
    pub picture_hidden: bool,
    /// Recording clock deadline for acknowledging that the view returned. The headset
    /// itself may have been frozen throughout the black stretch.
    pub view_restored_until_s: u64,
    /// A first-person video (what the player sees, "Record 1st person video"), not one of VRChat's camera (batch 1214).
    #[serde(default)]
    pub first_person: bool,
    /// That first-person video keeps N4N0's menus in its picture.
    #[serde(default)]
    pub with_menus: bool,
    /// A video of VRChat's camera started in the headset while the camera's tiles are off: the capsule at the top of the view
    /// shows it (and its Stop), as for a first-person video (REC-07).
    #[serde(default)]
    pub capsule: bool,
    /// This video has a sound track for the microphone (batch 1246): `mic` then says whether it is recorded now.
    #[serde(default)]
    pub mic_track: bool,
    /// The microphone is on for this video and nothing is heard of it (none, no permission, taken out).
    #[serde(default)]
    pub mic_missing: bool,
    /// This video tells the person once that their microphone is recorded ([`crate::overlay::mic_line`]).
    #[serde(default)]
    pub mic_line: bool,
    /// That line shows now, and the microphone is not listened to yet.
    #[serde(default)]
    pub mic_waits: bool,
}

/// The microphone of the videos as every record control shows it (batch 1246).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VideoMic {
    On,
    Off,
    Missing,
}

impl VideoMic {
    pub fn says(self) -> &'static str {
        match self {
            VideoMic::On => orbiters_i18n::tr("Mic on"),
            VideoMic::Off => orbiters_i18n::tr("Mic off"),
            VideoMic::Missing => orbiters_i18n::tr("No mic"),
        }
    }

    pub fn icon(self) -> &'static str {
        if self == VideoMic::On { orbiters_ui::icons::MICROPHONE } else { orbiters_ui::icons::MICROPHONE_SLASH }
    }

    /// What a press does: the setting is the one truth, for the video recording now and the next ones.
    pub fn press(self) -> serde_json::Value {
        serde_json::json!({ "video": { "microphone": self == VideoMic::Off } })
    }
}

impl VideoRecStatus {
    /// The microphone, before a video (`wanted`, the setting) and during one; None where there is nothing to turn: a video started without
    /// it has no track for it, one whose first line still shows has its own Turn off there, and one being saved is over.
    pub fn microphone(&self, wanted: bool) -> Option<VideoMic> {
        let on = |on| if on { VideoMic::On } else { VideoMic::Off };
        match self.state {
            VideoRecState::Idle => Some(on(wanted)),
            VideoRecState::Stopping => None,
            _ if !self.mic_track || self.mic_waits => None,
            _ if self.mic && self.mic_missing => Some(VideoMic::Missing),
            _ => Some(on(self.mic)),
        }
    }

    pub fn update_picture(&mut self, seconds: u64, hidden: bool) {
        if hidden {
            self.view_restored_until_s = 0;
        } else if self.picture_hidden && self.from_vr && self.first_person {
            self.view_restored_until_s = seconds.saturating_add(5);
        }
        self.picture_hidden = hidden;
        self.seconds = seconds;
    }
}

/// The shared 3D view as the service holds it: looking at the same capture together, each copy in front of its own viewer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SharedViewStatus {
    /// Friends in this instance who run Orbiters - N4N0 and whose own log sees this player too.
    pub targets: Vec<CallContact>,
    /// This side shows its small view to a friend.
    pub outgoing: Option<ShareOut>,
    /// A friend offers to show theirs (the first of those waiting).
    pub offer: Option<ShareOffer>,
    /// A friend's view, accepted and followed.
    pub watching: Option<ShareWatching>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShareOutPhase {
    /// The offer is on its way to Orbiters.
    #[default]
    Offering,
    /// The friend is asked.
    Asked,
    /// The friend looks at it.
    Watching,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShareOut {
    /// The friend's name and the capture's listing id.
    pub to: String,
    pub capture: u64,
    pub phase: ShareOutPhase,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShareOffer {
    /// This side's number for it (the band's id), counting from 1.
    pub id: u64,
    pub from: String,
    /// The capture's world.
    pub title: String,
    /// When it goes (Unix ms), and how long it was up for.
    pub until_ms: u64,
    pub for_ms: u64,
}

impl ShareOffer {
    /// The share of its time left at `now_ms`.
    pub fn left(&self, now_ms: u64) -> f32 {
        if self.for_ms == 0 {
            return 0.0;
        }
        (self.until_ms.saturating_sub(now_ms) as f32 / self.for_ms as f32).clamp(0.0, 1.0)
    }
}

/// A capture's start view as Orbiters gives it (right-handed, Unity's world with Z negated).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShareStart {
    pub position: [f32; 3],
    pub target: [f32; 3],
    pub floor: Option<f32>,
    pub eye_height: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShareWatching {
    /// This side's number for it: a new one is a new view to open.
    pub id: u64,
    pub from: String,
    pub title: String,
    pub capture: u64,
    pub revision: u64,
    /// The capture's file once downloaded (signed in, never from a public address), and its start view.
    pub file: Option<PathBuf>,
    pub start: Option<ShareStart>,
    /// The friend's view: zoom (capture metres around the middle) and pan, the last state applied.
    pub view: Option<(f32, [f32; 2])>,
    /// The download failed: what to say.
    pub failed: Option<String>,
}

/// "Orbiters - N4N0 will minimize to the tray to save memory" (LIGHT-DESKTOP-8, Enzo's decision of 2026-11-19), as the
/// window offers it: an id for each offer, and its countdown once the person can see it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestOffer {
    pub id: u64,
    /// When the window goes (Unix ms); 0 while the countdown is paused (not seen yet, or hidden).
    pub until_ms: u64,
    pub for_ms: u64,
    /// What is left of the countdown while it is paused (ms).
    #[serde(default)]
    pub left_ms: u64,
}

impl RestOffer {
    /// The share of its countdown left at `now_ms` (while paused, what was left when it paused).
    pub fn left(&self, now_ms: u64) -> f32 {
        if self.for_ms == 0 {
            return 1.0;
        }
        if self.until_ms == 0 {
            return (self.left_ms as f32 / self.for_ms as f32).clamp(0.0, 1.0);
        }
        (self.until_ms.saturating_sub(now_ms) as f32 / self.for_ms as f32).clamp(0.0, 1.0)
    }

    /// Whole seconds left at `now_ms`, as said on it ("in 8 s").
    pub fn seconds(&self, now_ms: u64) -> u64 {
        if self.until_ms == 0 {
            return self.left_ms.div_ceil(1000);
        }
        self.until_ms.saturating_sub(now_ms).div_ceil(1000)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowRest {
    /// The offer up now.
    pub offer: Option<RestOffer>,
    /// The offer the VR band shows (it said so).
    pub shown: Option<u64>,
    /// The offer someone pressed Keep open on in VR.
    pub kept: Option<u64>,
}

orbiters_core::parts!(Snapshot {
    plain: [smoothing_revision, new_year_trial, version, reconstruction, vrchat_login, cleanup, bridge, addon_consent, worn_kit, worn_marks, camera_local_user, camera_open_said, camera_place_unknown, vrchat_wrists, vrchat_wrists_ns, vrchat_camera_pose, vrchat_camera_pose_ns, vrchat_camera_flying, vrchat_camera_smooth, vrchat_camera_level, vrchat_world_moved_ns, vrchat_eye_height, camera_tools, explorer, shared_inbox, private_captures, feedback, projects_changed, listings_changed, window_rest, avatar_gun, avatar_build, public_avatars, world_favorites, friend_watch, automations, osc_routes, osc_routes_live, senses, social_notice, devices, vrchat_service, vrchat_cache, virtual_desktop_active, video_cacher, quit_all, quick_clean, db_import, other_tools, vrchat_link, picture_move, footprint, video_rec, video_refused, launcher_looked, buddy],
    slices: [sources, mics, osc, lan, capture, settings, storage, worker, steamvr, reconstruct_queue, reconstruct_when, account, uploads, update, vr_audio, orbit, booster, translate, perf, launcher, friends_coming, friend_bios, shared_view, social],
    identity: [capture_shares],
    nested: [vrchat, n4n0],
});

impl Snapshot {
    /// What there is of New Year's Day now.
    pub fn new_year(&self) -> orbiters_core::new_year::State {
        orbiters_core::new_year::State::now(&self.settings, self.new_year_trial)
    }

    /// The VRChat account whose friends are on show: the list's, or while its first read goes on, the one whose friends come.
    pub fn friends_account(&self) -> Option<&str> {
        match &self.launcher.source {
            orbiters_core::launcher::Source::SignedIn { user_id, .. } => Some(user_id),
            _ => self.friends_coming.as_ref().map(|c| c.user_id.as_str()),
        }
    }

    /// The friend `id` of the signed-in account `user`, as VRChat said it last: among those who are in, else on that account's own
    /// list. Never one of another account's list, nor of another tool's copy: what is written of them there is not this account's.
    pub fn friend_of(&self, user: &str, id: &str) -> Option<&orbiters_core::launcher::Friend> {
        if let Some(coming) = self.friends_coming.as_ref().filter(|c| c.user_id == user) {
            if coming.knows(id) {
                return coming.now(id);
            }
        }
        self.launcher.friend(id).filter(|_| self.lists(user))
    }

    /// Whether `id` is a friend of the signed-in account `user`, be it one nobody here can name ([`LauncherState::unnamed`]).
    ///
    /// [`LauncherState::unnamed`]: orbiters_core::launcher::LauncherState::unnamed
    pub fn is_friend_of(&self, user: &str, id: &str) -> bool {
        match self.friends_coming.as_ref().filter(|c| c.user_id == user && c.knows(id)) {
            Some(coming) => coming.now(id).is_some(),
            None => self.lists(user) && self.launcher.is_friend(id),
        }
    }

    /// The signed-in account `user` itself, once its own answer is in.
    pub fn me_of(&self, user: &str) -> Option<&orbiters_core::launcher::Friend> {
        self.launcher.me.as_ref().filter(|m| m.id == user && self.lists(user))
    }

    /// Whether the list on show is the signed-in account `user`'s.
    fn lists(&self, user: &str) -> bool {
        matches!(&self.launcher.source, orbiters_core::launcher::Source::SignedIn { user_id, .. } if user_id == user)
    }

    /// The moment chosen for the 3D of the session in `dir`, where one was.
    pub fn chosen_when(&self, dir: &std::path::Path) -> Option<MakeWhen> {
        self.reconstruct_when.iter().find(|(d, _)| d == dir || d.file_name().is_some() && d.file_name() == dir.file_name()).map(|(_, when)| *when)
    }

    /// Whether the 3D of the session in `dir` waits for the end of VR: by the choice made for it, else by the setting.
    pub fn made_after_vr(&self, dir: &std::path::Path) -> bool {
        match self.chosen_when(dir) {
            Some(when) => when == MakeWhen::AfterVr,
            None => self.settings.reconstruct_while_playing == orbiters_core::settings::WhilePlaying::AfterVrchat,
        }
    }

    pub fn camera_column(&self) -> bool {
        self.settings.orbit.camera_tiles && (self.launcher.camera || self.settings.orbit.mac_mouse_and_camera && self.launcher.home_features.is_some())
    }

    pub fn video_recording(&self) -> bool {
        orbiters_video::can_record() && (orbiters_core::here::HERE.video_recording || self.launcher.desktop_game.is_some() && self.launcher.camera)
    }

    /// Whether this computer can ever record a video: its settings (the videos folder, the frame rate) are set before a game runs.
    /// On a Mac a recording itself still waits for Home's game (`video_recording`).
    pub fn video_settings(&self) -> bool {
        orbiters_video::can_record() && (orbiters_core::here::HERE.video_recording || cfg!(target_os = "macos"))
    }

    /// Live worker activity only; imports and the test pattern are excluded by their source flags.
    pub fn live_recording_running(&self) -> bool {
        matches!(self.capture.state, CaptureState::Starting | CaptureState::Recording | CaptureState::Paused)
            && self.capture.live
    }

    /// Three-state kit contract. Reason keys are translated by the consuming UI.
    pub fn capture_kit_reason(&self) -> &'static str {
        match self.worn_kit {
            Some(true) => "ready",
            Some(false) => "avatar_has_no_capture_kit",
            None => "avatar_capture_kit_unknown",
        }
    }
    /// The demo avatar can be asked of VRChat now: one to put on, VRChat running, nothing being recorded, no switch under way. Not signed in
    /// to VRChat here, or signed in as another account than the one playing, it goes over OSC as the world notice's switch does (batch 1209:
    /// VRChat's API refuses an account that is not the one playing, `VrchatSource::select_avatar_while`).
    pub fn can_switch_demo_avatar(&self) -> bool {
        self.camera_tools.demo_avatar.is_some() && self.vrchat.running
            && !self.is_capturing() && self.capture.state != CaptureState::Stopping
            && self.camera_tools.demo != crate::controller::camera_tools::Demo::Busy
    }
    pub fn new(settings: Settings) -> Self {
        Self::with(settings.into())
    }

    /// [`Snapshot::new`] with settings another snapshot holds: shared with it, not copied.
    pub fn with(settings: Slice<Settings>) -> Self {
        Self {
            smoothing_revision: 0,
            buddy: Default::default(),
            orbit: Default::default(),
            translate: Default::default(),
            booster: Default::default(),
            worn_kit: None,
            worn_marks: None,
            camera_local_user: None,
            camera_open_said: None,
            camera_place_unknown: false,
            vrchat_wrists: [None; 2],
            vrchat_wrists_ns: [0; 2],
            vrchat_camera_pose: None,
            vrchat_camera_pose_ns: 0,
            vrchat_camera_flying: false,
            vrchat_camera_smooth: None,
            vrchat_camera_level: None,
            vrchat_world_moved_ns: 0,
            vrchat_eye_height: None,
            camera_tools: Default::default(),
            explorer: Default::default(),
            shared_inbox: Default::default(),
            feedback: Default::default(),
            projects_changed: 0,
            listings_changed: 0,
            perf: Default::default(),
            launcher: Default::default(),
            friends_coming: Default::default(),
            friend_bios: Default::default(),
            launcher_looked: false,
            window_rest: Default::default(),
            shared_view: Default::default(),
            avatar_gun: Default::default(),
            public_avatars: Default::default(),
            avatar_build: None,
            world_favorites: Default::default(),
            friend_watch: Default::default(),
            automations: Default::default(),
            osc_routes: Default::default(),
            osc_routes_live: Default::default(),
            senses: Default::default(),
            social_notice: Default::default(),
            social: Default::default(),
            devices: Default::default(),
            vrchat_service: Default::default(),
            vrchat_cache: Default::default(),
            virtual_desktop_active: false,
            video_cacher: Default::default(),
            quit_all: Default::default(),
            quick_clean: Default::default(),
            db_import: Default::default(),
            other_tools: Default::default(),
            vrchat_link: Default::default(),
            picture_move: Default::default(),
            footprint: Default::default(),
            video_rec: Default::default(),
            video_refused: Default::default(),
            version: orbiters_core::app_version().into(),
            vrchat: VrchatStatus {
                running: false,
                pid: None,
                world: Default::default(),
                log_found: orbiters_core::paths::vrchat_log_dir().is_some(),
                motion: None,
                remote: false,
                runs: Vec::new(),
            },
            sources: Default::default(),
            mics: Default::default(),
            osc: OscStatus { enabled: settings.osc.enabled, ..Default::default() }.into(),
            lan: Default::default(),
            capture: CaptureStatus {
                live: false,
                state: CaptureState::Idle,
                session_dir: None,
                source: None,
                stats: None,
                error: None,
                trail: Vec::new(),
                from_osc: false,
                saved: false,
                coverage: None,
                photo_3d: false,
                no_strip: None,
                picture: None,
                people: None,
                left_out: LeftOut::default(),
            }
            .into(),
            storage: StorageStatus { sessions_dir: settings.sessions_dir.clone(), limit_gb: settings.storage_limit_gb, ..Default::default() }.into(),
            settings,
            worker: Default::default(),
            steamvr: Default::default(),
            reconstruction: None,
            reconstruct_queue: Default::default(),
            reconstruct_when: Default::default(),
            account: Default::default(),
            vrchat_login: Default::default(),
            uploads: Default::default(),
            private_captures: false,
            capture_shares: Default::default(),
            n4n0: N4n0Status::default(),
            update: Default::default(),
            cleanup: None,
            vr_audio: Default::default(),
            bridge: Default::default(),
            new_year_trial: false,
            addon_consent: Default::default(),
        }
    }

    pub fn is_capturing(&self) -> bool {
        matches!(self.capture.state, CaptureState::Starting | CaptureState::Recording | CaptureState::Paused | CaptureState::Importing)
    }

    /// What a restart (to update) would cut short now, as the interface names it: a recording being made or saved, a
    /// reconstruction running or waiting, a call, an upload to the Map explorer, the speech models downloading.
    pub fn busy_with(&self) -> Option<&'static str> {
        if self.is_capturing() || self.capture.state == CaptureState::Stopping || self.video_rec.state != VideoRecState::Idle {
            Some(mark("the recording"))
        } else if self.reconstruction.is_some() || !self.reconstruct_queue.is_empty() {
            Some(mark("the reconstruction"))
        } else if self.n4n0.calls.call.is_some() {
            Some(mark("the call"))
        } else if self.uploads.iter().any(UploadStatus::running) || self.capture_shares.iter().any(|j| j.outcome.is_none()) {
            Some(mark("the upload"))
        } else if self.n4n0.voice.downloading.is_some() {
            Some(mark("the speech models' download"))
        } else if self.cleanup.is_some() {
            Some(mark("the clean-up"))
        } else {
            None
        }
    }

}

/// The running capture's camera path as the service keeps it, up to 6000 points. The snapshot's
/// [`CaptureStatus::trail`] is [`Trail::shown`] of it, 1500 points at most: what the interface draws, and all that is
/// copied or sent when the recording's state changes.
#[derive(Default)]
pub struct Trail(Vec<[f32; 3]>);

impl Trail {
    /// Points the interface gets at most.
    pub const SHOWN: usize = 1500;

    pub fn of(points: Vec<[f32; 3]>) -> Self {
        Self(points)
    }

    /// Adds a camera position when it moved enough (keeps the trail light). Returns whether it was added.
    pub fn push(&mut self, p: [f32; 3]) -> bool {
        let far_enough = self.0.last().map(|q| {
            let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
            d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > 0.0025
        });
        if !far_enough.unwrap_or(true) {
            return false;
        }
        self.0.push(p);
        if self.0.len() > 6000 {
            // Thin the older half (every other point) instead of dropping the start of the path: the recent part
            // keeps its detail, the oldest is thinned most.
            let half = self.0.len() / 2;
            let mut keep: Vec<[f32; 3]> = self.0[..half].iter().step_by(2).copied().collect();
            keep.extend_from_slice(&self.0[half..]);
            self.0 = keep;
        }
        true
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The path thinned evenly to [`Trail::SHOWN`] points at most.
    pub fn shown(&self) -> Vec<[f32; 3]> {
        let step = self.0.len().div_ceil(Self::SHOWN).max(1);
        self.0.iter().step_by(step).copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The camera path keeps what moved, thins its older half past 6000 points, and shows 1500 at most.
    #[test]
    fn the_camera_path_stays_light() {
        let mut trail = Trail::default();
        assert!(trail.push([0.0, 0.0, 0.0]));
        assert!(!trail.push([0.01, 0.0, 0.0]), "not moved enough");
        assert!(trail.push([0.1, 0.0, 0.0]));
        assert_eq!(trail.shown(), vec![[0.0, 0.0, 0.0], [0.1, 0.0, 0.0]]);
        for i in 2..6001 {
            assert!(trail.push([i as f32 * 0.1, 0.0, 0.0]));
        }
        // 6001 points: the older half (3000) thinned to 1500, the newer 3001 kept.
        assert_eq!(trail.len(), 4501);
        let shown = trail.shown();
        assert!(shown.len() <= Trail::SHOWN + 1 && shown.len() > 1000, "{}", shown.len());
        assert_eq!(shown[0], [0.0, 0.0, 0.0]);
        trail.clear();
        assert!(trail.shown().is_empty());
    }
}
