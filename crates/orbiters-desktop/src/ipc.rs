//! The link between the tray service (controller, worker, OSC, tray) and the processes that show it: the window
//! and the VR overlay. JSON lines over a loopback TCP socket; a client proves it was started by the service with
//! the token the service passed on its command line. The service never loads a GPU driver, so its footprint while
//! it waits in the tray stays small; a window exists only while it is shown.
//!
//! The state travels as what changed. A link's first line is the whole [`Snapshot`]; from then on, for each state the
//! service publishes, it writes the parts that differ from the state it wrote last ([`write_state`]: the avatar's
//! speed is 90 bytes, not the 74 kB of everything), and the client puts them into its copy ([`Client`]), which is then
//! the state the service published, whole. An unreadable line ends the link immediately, just as service EOF does.
//! A newly made link starts with the whole state. Service and clients are one program: there is no other version to support.

use orbiters_core::locks::*;
use crate::controller::Notice;
use crate::state::{MapsMine, Snapshot};
use orbiters_core::settings::Settings;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Public Avatars: a press of the gallery (`controller::public_avatars::Command`, batch 1201 E).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PublicAvatarsCommand {
    /// Equip pressed on this avatar (its name, for what the page says).
    Equip { id: String, name: String },
    /// Undo pressed after an Equip: the avatar worn before it is put back (batch 1216 [14]).
    Undo,
    /// The star: `avatar` put in the avatar favourite group `group` (`on`) of the account it was shown for, or taken out of its group
    /// (batch 1216 [15]).
    Favorite {
        #[serde(default)]
        account: String,
        avatar: String,
        name: String,
        group: Option<String>,
        on: bool,
    },
    /// The avatar favourites are read again (the Refresh beside them), or read for the first time when `force` is false.
    FavoritesRead { force: bool },
}

/// VRChat's caches: what a surface asks (`controller::vrchat_cache::Ask`, batch 1201 C).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VrchatCacheAsk {
    Measure,
    /// Clean what the measure `plan` found (its sizes were shown).
    Clean { plan: u64 },
}

/// Social: a press of the Social tab or of its window in the overlay (`controller::social::Command`, batch 1201 D).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocialCommand {
    /// The instances history of a person (a friend, someone in the room).
    History { person: String },
    /// The history put away.
    CloseHistory,
    /// Whether reporting messages is open to this member (asked at most every ten minutes), for the Orbiters identity's
    /// `epoch` the surface showed.
    ReportsOpen {
        #[serde(default)]
        epoch: u64,
    },
    /// A report the person confirmed (batch 1201 D round 3): sent to Orbiters' moderation pipeline as the member of `epoch`.
    Report {
        report: crate::parts::social::MessageReport,
        #[serde(default)]
        epoch: u64,
    },
    /// An Orbiters message to the friend `to` (batch 1204), as the member of `epoch`: `op` is its own id, made where it was
    /// written, so that sending it again is never a second message.
    Message {
        to: String,
        text: String,
        op: String,
        #[serde(default)]
        epoch: u64,
    },
    /// A message not sent, sent again (the same id).
    Retry { op: String },
    /// A message not sent, dropped.
    Discard { op: String },
    /// Orbiters messages from `person` muted on this computer, or not any more.
    Mute { person: String, on: bool },
    /// `person`'s conversation was seen: what came in is read.
    Read { person: String },
    /// Presence heatmap and common presence for `person` over `period` (batch 1211).
    Presence {
        #[serde(default)]
        surface: PresenceSurface,
        person: String,
        #[serde(default)]
        period: orbiters_core::presence_history::Period,
    },
    /// Presence heatmap put away on `surface`.
    ClosePresence {
        #[serde(default)]
        surface: PresenceSurface,
    },
    /// Click "Want to play with you" for `to` (activates or resets the 7d full + 30d fade timer).
    PlayIntentSet {
        to: String,
        #[serde(default)]
        epoch: u64,
    },
    /// Explicitly stop/clear our own "Want to play with you" for `to`.
    PlayIntentStop {
        to: String,
        #[serde(default)]
        epoch: u64,
    },
    /// Silently dismiss `from`'s "Want to play with you" card (never notifies `from`).
    PlayIntentDismiss {
        from: String,
        #[serde(default)]
        epoch: u64,
    },
}

/// Which UI surface holds a presence heatmap subscription (each keeps its own selected friend, period, and result).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresenceSurface {
    #[default]
    Desktop,
    Overlay,
}

/// Which kind of process is talking.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Window,
    Overlay,
    /// The panels around VRChat's menus in desktop mode (`overlay::orbit::desktop`).
    Orbit,
    /// Home in the headset of a Mac without a game (`overlay::headset`).
    Headset,
    /// The worn avatar out on the desktop (`crate::buddy`).
    Buddy,
}

/// Service → client.
///
/// Uses a custom streaming `Deserialize` instead of `#[derive(Deserialize)]` with `#[serde(tag = "type")]`
/// so serde never generates buffered `Content` deserializers for the entire `Snapshot` tree (LF-15) and
/// connecting clients parse the initial snapshot in a single pass.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToClient {
    SmoothingAck { id: u64, revision: u64 },
    /// The service handled or refused this link's optimistic edit.
    EditSettled { id: u64 },
    Snapshot {
        snapshot: Box<Snapshot>,
    },
    Notice {
        notice: Notice,
    },
    /// The session library changed (reload lists).
    Library {
        version: u64,
    },
    WorkerLog {
        lines: Vec<String>,
    },
    /// What this member added to the Map explorer.
    Maps {
        mine: MapsMine,
    },
    VrchatData {
        id: String,
        result: crate::controller::vrchat_data::Result,
    },
    /// The answer to this window's [`ToService::Groups`]: to it alone, never broadcast (REQUEST22, M9).
    Groups {
        id: String,
        reply: crate::controller::groups::Reply,
    },
    /// Come to the front; `wanted`: before whatever is there, the person asked for the window itself.
    Show {
        wanted: bool,
    },
    /// Say whether you are up ([`crate::window_up`]). `wanted`: the person asked for the window itself, and it opens for that.
    AreYouUp {
        wanted: bool,
    },
    /// You did not come up and are ended: say where your own thread stands ([`crate::window_up::given_up`]).
    GivenUp,
    /// Come to the front on this page of the app's (`"projects"`, where My Avatar is), as the menus around VRChat ask.
    ShowPage {
        page: String,
    },
    /// Close (the app quits, or another window replaced this one).
    Close,
    /// Orbiters' answer to a [`ToService::Translate`].
    /// The answer to [`ToService::Member`].
    Member {
        id: String,
        answer: Result<crate::member::MemberAnswer, String>,
    },
    Translated {
        id: String,
        result: crate::controller::translate::Answer,
    },
    /// What VRChat said over OSC of how the player moves (`VelocityX`/`Y`/`Z`, `Grounded`, `/avatar/eyeheight`, its
    /// camera's pose), while live translation is on or a 3D capture follows the world: the overlay keeps them on the world
    /// as the person walks with the stick.
    Locomotion {
        values: Vec<(String, f32)>,
    },
}

impl<'de> Deserialize<'de> for ToClient {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{self, MapAccess, Visitor};
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = ToClient;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a ToClient JSON object starting with \"type\"") // i18n: not shown (internal serde error)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<ToClient, A::Error> {
                let first: String = map.next_key()?.ok_or_else(|| de::Error::missing_field("type"))?;
                if first != "type" {
                    return Err(de::Error::custom("ToClient object must start with \"type\"")); // i18n: not shown (internal serde error)
                }
                let tag: String = map.next_value()?;
                macro_rules! field {
                    ($name:literal) => {{
                        let mut val = None;
                        while let Some(k) = map.next_key::<String>()? {
                            if k == $name {
                                val = Some(map.next_value()?);
                            } else {
                                let _ = map.next_value::<de::IgnoredAny>()?;
                            }
                        }
                        val.ok_or_else(|| de::Error::missing_field($name))?
                    }};
                }
                macro_rules! pair {
                    ($n1:literal, $n2:literal) => {{
                        let (mut v1, mut v2) = (None, None);
                        while let Some(k) = map.next_key::<String>()? {
                            if k == $n1 {
                                v1 = Some(map.next_value()?);
                            } else if k == $n2 {
                                v2 = Some(map.next_value()?);
                            } else {
                                let _ = map.next_value::<de::IgnoredAny>()?;
                            }
                        }
                        (v1.ok_or_else(|| de::Error::missing_field($n1))?, v2.ok_or_else(|| de::Error::missing_field($n2))?)
                    }};
                }
                let msg = match tag.as_str() {
                    "smoothing_ack" => {
                        let (id, revision) = pair!("id", "revision");
                        ToClient::SmoothingAck { id, revision }
                    }
                    "edit_settled" => ToClient::EditSettled { id: field!("id") },
                    "snapshot" => ToClient::Snapshot { snapshot: field!("snapshot") },
                    "notice" => ToClient::Notice { notice: field!("notice") },
                    "library" => ToClient::Library { version: field!("version") },
                    "worker_log" => ToClient::WorkerLog { lines: field!("lines") },
                    "maps" => ToClient::Maps { mine: field!("mine") },
                    "vrchat_data" => {
                        let (id, result) = pair!("id", "result");
                        ToClient::VrchatData { id, result }
                    }
                    "groups" => {
                        let (id, reply) = pair!("id", "reply");
                        ToClient::Groups { id, reply }
                    }
                    "show" => ToClient::Show { wanted: field!("wanted") },
                    "are_you_up" => ToClient::AreYouUp { wanted: field!("wanted") },
                    "given_up" => {
                        while map.next_entry::<de::IgnoredAny, de::IgnoredAny>()?.is_some() {}
                        ToClient::GivenUp
                    }
                    "show_page" => ToClient::ShowPage { page: field!("page") },
                    "close" => {
                        while map.next_entry::<de::IgnoredAny, de::IgnoredAny>()?.is_some() {}
                        ToClient::Close
                    }
                    "member" => {
                        let (id, answer) = pair!("id", "answer");
                        ToClient::Member { id, answer }
                    }
                    "translated" => {
                        let (id, result) = pair!("id", "result");
                        ToClient::Translated { id, result }
                    }
                    "locomotion" => ToClient::Locomotion { values: field!("values") },
                    other => return Err(de::Error::unknown_variant(other, &[])),
                };
                Ok(msg)
            }
        }
        deserializer.deserialize_map(V)
    }
}

/// What a surface asks of the shared 3D view (contracts `Docs/n4n0-shared-view.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SharedViewCommand {
    /// Show the small view of this capture (its listing id and upload key) to this friend (their contact id).
    Share { contact: String, capture: u64, revision: u64, reach: f32, moved: [f32; 2] },
    /// The small view shown is now so (its zoom and pan).
    View { reach: f32, moved: [f32; 2] },
    /// Stop showing it.
    Stop,
    /// The offer `id`: Show, or Not now.
    Answer { id: u64, accept: bool },
    /// Stop looking at the friend's view.
    Leave,
}

/// A long recording can only be started by the camera overlay. Other UI surfaces remain stop-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingOrigin {
    CameraOverlay,
    OtherUi,
}

pub fn controller_warning(unavailable: bool) -> &'static str {
    if unavailable {
        orbiters_i18n::tr("SteamVR controls are unavailable. Orbiters will retry automatically.")
    } else {
        orbiters_i18n::tr("Some menu controls are missing. Check the Orbiters controller bindings in SteamVR.")
    }
}

/// Client → service.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToService {
    PatchSmoothing { id: u64, patch: serde_json::Value },
    Hello {
        token: String,
        role: Role,
        pid: u32,
    },
    StartCapture { origin: RecordingOrigin },
    StartVideo { from_vr: bool, from_tools: bool },
    VideoIndicator { session: u64, shown_ns: u64 },
    /// Stops the video `session` (the one the pressed Stop showed); a Stop for a video that already ended does nothing.
    StopVideo { session: u64 },
    /// "Record 1st person video": starts one if none records; never a stop (REC-05).
    ViewVideo { from_vr: bool },
    CameraQr { active: bool },
    /// A picture taken with VRChat's camera for the QR code scan under way.
    CameraPictureTake,
    /// The camera's Links button: one read of what the camera sees (`active`), or the links shown put away.
    CameraLinks { active: bool },
    /// One of the links the camera read, picked: opened as a QR code's link.
    CameraLinkOpen { url: String },
    /// "Keep the picture": the one a QR code was read in does not go to the Recycle Bin.
    CameraPictureKeep { id: u64 },
    /// The window's offer to close to the tray (`crate::window_rest`), or none any more.
    WindowRest { offer: Option<crate::state::RestOffer> },
    /// The offer the VR band shows now (`None`: none: hidden by SteamVR's dashboard, replaced by "Talk with N4N0?").
    WindowRestShown { id: Option<u64> },
    /// Keep open, pressed on this offer in VR.
    KeepWindowOpen { id: u64 },
    /// The shared 3D view (`controller/shared_view.rs`).
    SharedView {
        command: SharedViewCommand,
        /// The Orbiters identity's epoch the surface showed as it was asked (0: none, and nothing is done for it).
        #[serde(default)]
        epoch: u64,
    },
    SwitchDemoAvatar,
    /// An avatar worn from a card of N4N0's answers, for the VRChat account it was pressed for.
    WearAvatar {
        account: String,
        avatar: String,
    },
    /// Previous instances shows: the VRChat account's world favourites are read (at most once a minute).
    WorldFavoritesRead,
    /// A world's star pressed, as shown for the VRChat account `account`: put in the favourite group `group` (none: the first with
    /// room), or taken out.
    WorldFavorite {
        #[serde(default)]
        account: String,
        world: String,
        group: Option<String>,
        on: bool,
    },
    StopCapture,
    /// The Orbiters window to the front.
    ShowWindow,
    /// The Orbiters window to the front, on one of its pages ([`ToClient::ShowPage`]).
    ShowPage {
        page: String,
    },
    /// Settings › Sounds › Play: preview the bottom-right desktop notification card for `cue`.
    PreviewNotifyCard {
        cue: crate::controller::notify_sounds::Cue,
    },
    /// What the panels around VRChat's menus last said of themselves, for Settings.
    Orbit {
        status: crate::state::OrbitStatus,
    },
    /// The avatar out on the desktop, or Home's place for it.
    Buddy {
        word: crate::state::BuddyWord,
    },
    /// Settings: macOS is asked for what those panels need there.
    OrbitAllow {
        needs: crate::state::OrbitNeeds,
    },
    /// A key typed in a page of those panels while they hold the keyboard (a Mac), for N4N0's menu's keyboard.
    Typed {
        key: orbiters_n4n0_core::menu::KeyInput,
    },
    /// The beta's usage statistics this client noted since it last sent them (`usage`).
    Usage {
        steps: Vec<crate::usage::Step>,
    },
    /// The overlay shows a 3D capture that stays in VRChat's world, or no longer does: VRChat's speeds and camera pose
    /// come to it as [`ToClient::Locomotion`] meanwhile.
    WorldMotion {
        on: bool,
    },
    /// What live translation in VR is doing (the overlay says).
    TranslateStatus {
        status: crate::state::TranslateStatus,
    },
    /// Lines for Orbiters' translation service, which the service reaches with the account's credential; answered with
    /// [`ToClient::Translated`].
    Translate {
        id: String,
        batch: orbiters_translate::provider::Batch,
    },
    Pause {
        paused: bool,
    },
    /// The VRChat pictures are taken in, among several on this computer (`None`: the person's own).
    ChooseVrchat {
        pid: Option<u32>,
    },
    TestPattern,
    /// VRChat's camera flies a scan around where it stands (controller/scan.rs).
    Scan,
    SaveSettings {
        settings: Box<Settings>,
    },
    /// Changes only these settings: a JSON object of the changed fields, a section as an object of its own changed
    /// fields (`{"n4n0": {"wake_word": true}}`), merged into the service's settings as they are ([`Settings::patched`]).
    /// A window's copy of the settings may lag the service's (the avatar's radial moved meanwhile): saved whole, it
    /// would put back what changed in between.
    PatchSettings {
        patch: serde_json::Value,
    },
    EditSettings { id: u64, patch: serde_json::Value },
    VrStartReport {
        headset: Option<orbiters_core::vr_start::HeadsetSeen>,
        told: Vec<orbiters_core::vr_start::Switch>,
    },
    ImportRaw {
        dir: PathBuf,
    },
    Trash {
        dir: PathBuf,
    },
    /// Frees space for good: the capture files of `trim` (their 3D views stay), and the whole of `delete`.
    CleanUp {
        edit: u64,
        trim: Vec<PathBuf>,
        delete: Vec<PathBuf>,
    },
    Reconstruct {
        dir: PathBuf,
    },
    StopReconstruction,
    /// Makes a session's 3D now, or once the person leaves VR.
    ReconstructWhen {
        dir: PathBuf,
        when: crate::state::MakeWhen,
    },
    /// Makes a session's 3D on another of the person's computers, or here.
    ReconstructOn {
        dir: PathBuf,
        device: Option<String>,
    },
    /// Takes a session off the reconstruction waiting list.
    Unqueue {
        dir: PathBuf,
    },
    SendToMixer {
        dir: PathBuf,
        title: String,
    },
    WorkerLog,
    /// Signs in to Orbiters through the browser (Connect on the page it opens).
    SignIn { edit: u64 },
    ReopenSignIn,
    CancelSignIn,
    SignOut,
    VrchatLogin {
        edit: u64,
        command: crate::controller::vrchat_login::Command,
    },
    /// What Home's launcher asks (friends, invites, boops, Play).
    Launcher {
        action: orbiters_core::launcher::Action,
    },
    VrchatData {
        id: String,
        scope: crate::controller::vrchat_data::Scope,
        request: crate::controller::vrchat_data::Request,
    },
    /// A VRChat groups request of the window's (`controller::groups`): only a window's link is answered.
    Groups {
        id: String,
        scope: crate::controller::vrchat_data::Scope,
        request: crate::controller::groups::Request,
    },
    /// A new picture on VRChat for an avatar or world of the signed-in VRChat account, from a picture file
    /// (`Controller::vrchat_picture`; its progress in the snapshot).
    VrchatPicture {
        scope: crate::controller::vrchat_data::Scope,
        id: String,
        path: PathBuf,
        /// The page's number for it (0: none), found again in the snapshot's upload (ST05).
        #[serde(default)]
        request: u64,
    },
    /// Shares pictures of a world on the Map explorer.
    UploadPictures {
        world_id: String,
        world_name: String,
        paths: Vec<PathBuf>,
        #[serde(default)]
        epoch: u64,
    },
    /// Shares a session's reconstruction as a world's 3D preview.
    UploadPreview {
        world_id: String,
        world_name: String,
        session: PathBuf,
        #[serde(default)]
        epoch: u64,
    },
    /// A request of Orbiters as the member the process shows (`crate::member`), answered with [`ToClient::Member`].
    Member {
        id: String,
        #[serde(default)]
        epoch: u64,
        request: Box<crate::member::MemberRequest>,
    },
    /// Asks what this member added to the Map explorer (answered with `ToClient::Maps`).
    Maps,
    CaptureShare {
        request: Box<crate::controller::shares::Request>,
        #[serde(default)]
        epoch: u64,
    },
    /// Stops a download asked for with [`ToService::CaptureShare`], by its request's id.
    StopDownload { id: String },
    /// Share to … opened on a 3D capture not uploaded yet: its upload files are made while friends are chosen.
    PrepareShare {
        session: PathBuf,
    },
    /// N4N0: a question, the Talk button, the panel, saved videos.
    N4n0 {
        command: N4n0Command,
    },
    /// A hand-player session actually decoded its first picture.
    VideoViewed { token: String, id: String, title: String },
    /// The avatar gun: a press on the hit player's card.
    AvatarGun {
        command: crate::controller::avatar_gun::Command,
    },
    /// Public Avatars: Equip pressed.
    PublicAvatars {
        command: PublicAvatarsCommand,
    },
    /// What the Orbiters team answered was read, or something sent to it was deleted (controller/feedback_news.rs).
    FeedbackRead,
    /// Friend alerts: a Stop on the N4N0 page's list, the band's cross, the band held back.
    FriendWatch {
        command: crate::controller::friend_watch::Command,
    },
    /// The Automation tab, a friend's Auto-Accept requests (batch 1215).
    Automations {
        command: crate::automations_view::Command,
    },
    /// The Automation page's OSC tab (batch 1237).
    OscRoutes {
        command: crate::osc_routes_view::Command,
    },
    /// Group photo announcements & "Want to play with you" notifications (batch 1211).
    SocialNotice {
        command: crate::parts::social_notice::SocialNoticeCommand,
    },
    /// VRChat's status unfolded (the window's side, the overlay's sheet), or its Retry (`force`): read again unless fresh.
    VrchatStatus {
        force: bool,
    },
    /// A footprint panel shows (window or overlay): the GPU is measured while these keep coming (every two seconds).
    WatchFootprint,
    /// The Translation page shows (window or overlay): the processes are measured every second while these keep coming,
    /// for its model's memory line (batch 1203).
    WatchTranslation,
    /// The N4N0 page's Live view shows: a point a second while these keep coming (every second), `crate::perf::live`.
    WatchLive,
    /// A page that shows the graphs misses points of the last five minutes: the next state carries them all (`crate::perf::recorder`).
    LiveWhole,
    /// A surface shows Quick clean's sizes (window or overlay): VRChat's caches are measured again while these keep coming (every
    /// two seconds), never otherwise (batch 1215).
    WatchQuickClean,
    /// VRChat's caches: measured, or cleaned while VRChat is closed (batch 1201 C).
    VrchatCache {
        ask: VrchatCacheAsk,
    },
    /// Quick clean (batch 1201 C round 4).
    QuickClean {
        ask: crate::parts::quick_clean::Ask,
    },
    /// Home's "Import database" cards (batch 1214).
    DbImport {
        ask: crate::parts::db_import::Ask,
    },
    /// Settings' card of the other VRChat tools (batch 1235).
    OtherTools {
        ask: crate::parts::other_tools::Ask,
    },
    /// A press about linking VRChat accounts (b1203: Home, its popup, Settings).
    VrchatLink {
        ask: crate::parts::vrchat_link::Ask,
    },
    /// VRChat's pictures moved (batch 1201 C round 4).
    MovePictures {
        destination: PathBuf,
        /// VRChat's folder as the surface showed it (review C3): nothing moves when it is another one now.
        #[serde(default)]
        shown: Option<PathBuf>,
    },
    /// VRChat's picture folder looked at in the background: a surface opened Move.
    LookPictures,
    /// A page the account's features are on was opened: those Orbiters said no to are asked again now (batch 1297).
    FeaturesPageOpened,
    /// All tools' Quit everything, confirmed: VRChat, then SteamVR (batch 1201 C).
    QuitEverything(crate::parts::quit_all::Selection),
    InstallVideoCacher,
    /// Cancels the quit under way while it can be.
    CancelQuit,
    /// Social: an instances history asked for, or put away.
    Social {
        command: SocialCommand,
    },
    /// The conversation shown in front of the person (said every two seconds while it is): its notifications make no sound
    /// (batch 1201 C round 8).
    SocialLooking {
        person: Option<String>,
    },
    /// My devices: a press (the code, joining, adding, removing, leaving, answering a start over), on the view of its generation.
    Devices {
        command: crate::devices::Command,
    },
    /// Explorer points: a press on the world notice or the camera's share buttons.
    Explorer {
        command: crate::controller::explorer::Command,
        #[serde(default)]
        epoch: u64,
    },
    /// Make VRChat find the OSC service again (it sends avatar parameters only to services it found).
    OscReconnect,
    /// A loop's last ten seconds, for the performance self-check (`perf`).
    PerfTurns {
        turns: Box<crate::perf::ProcessTurns>,
    },
    /// A loop's last second, while the N4N0 page's Live view shows (`perf::live`).
    PerfLive {
        turns: crate::perf::live::LiveTurns,
    },
    /// The window asks for a Performance report (`send`: Orbiters gets the last one made), or mutes the self-check's hint.
    PerfReport {
        command: crate::perf::Command,
    },
    /// VRChat's frames the overlay saw, for world performance statistics.
    Frames {
        chunk: crate::state::FrameChunk,
    },
    /// VRChat's last second of frames, while a flow starts by them (`state.senses.frames`); none: Windows does not let them be counted.
    Pace {
        second: Option<orbiters_n4n0_core::senses::Second>,
    },
    /// The Automation page: what is measured now, or a pose to learn (`state.senses`).
    Senses {
        ask: crate::senses_view::Ask,
    },
    /// VRChat drew a frame (SteamVR's number for it), while N4N0's menu shows on the avatar.
    FrameDrawn {
        index: u32,
    },
    /// Someone put the headset on or took it off (SteamVR's activity level, read by the overlay).
    Headset {
        in_use: bool,
    },
    /// What each of SteamVR's device indices is (read by the overlay), for tracking smoothing's strengths.
    SteamVrDevices {
        kinds: Vec<crate::tracking::DeviceKind>,
    },
    /// The headset's and the controllers' models, for the error reports: read by the overlay when a device comes or goes.
    VrModels {
        models: orbiters_core::diagnostics::vr_models::VrModels,
    },
    /// Persistent missing bindings or a runtime that is refusing input.
    ControllerWarning { unavailable: bool },
    /// The avatar is worn in the headset, or no more, and who tells what its face does.
    AvatarInVr {
        worn: bool,
        #[serde(default)]
        face: crate::worn_face::FaceFrom,
    },
    /// How Fast walk carries the person now.
    WalkPath {
        path: crate::state::WalkPath,
    },
    /// How far (metres) from their place Fast walk, switched off, leaves the person.
    WalkLeft {
        metres: Option<u16>,
    },
    /// The space calibration and the space drag now, from the overlay.
    VrSpace {
        status: crate::vr_space::SpaceStatus,
    },
    /// What a surface asks of them: the overlay finds it in the snapshot.
    VrSpaceAsk {
        ask: crate::vr_space::Ask,
    },
    /// The overlay changed the walk boost's strength (also sent to the avatar's `N4N0/WalkBoost`).
    WalkBoost {
        strength: f32,
    },
    /// What the overlay concluded of the frames (`crate::booster`).
    BoosterReport {
        report: Box<crate::booster::OverlayReport>,
    },
    /// What the window or the overlay asks of the FPS booster.
    Booster {
        command: crate::booster::Command,
    },
    /// The add-on: Stop, Pause, Resume, a new token.
    Bridge {
        command: crate::addon::shown::Command,
    },
    /// Updates of an installed app (controller/update.rs).
    Updates {
        action: UpdateAction,
    },
    Quit,
    /// "Restart N4N0": the whole app quits and starts again, the window on `page` (`App::go_named`'s name).
    Restart {
        page: Option<String>,
    },
    /// The window's GPU device was lost (batch 1209): its process ends, and the service opens a new window once it is gone.
    ReopenWindow,
    /// The answer to [`ToClient::AreYouUp`], again and again until it is.
    WindowStands {
        stands: crate::window_up::Stands,
    },
    /// The window ends to be made anew, as the person's settings ask ([`crate::see_through`]): the same.
    RemakeWindow,
}

/// What the window asks of updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateAction {
    /// Look for a newer release now.
    Check,
    /// Restart into the downloaded update: once the running work ends, or `now`.
    Restart { now: bool },
    /// No restart once the running work ends after all.
    CancelRestart,
    /// Switched to stable on a newer nightly: download the latest stable release now, to install it in place of this
    /// build (refused when it would not read this build's data: `orbiters_update::channels::downgrade`).
    InstallStable,
    /// The window was closed on What's new (`crate::release_notes`): this version's notes were seen.
    NotesSeen,
}

/// What the window and the overlay ask of N4N0 (`orbiters_n4n0::Command`, the phone app's too).
pub use orbiters_n4n0::Command as N4n0Command;

/// Longest Hello a client may send, and how long it has to send it. Any local process can connect: before it proves
/// it was started by the service, it must not make the service read without end.
const HELLO_LIMIT: usize = 4096;
pub const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

/// Reads a client's Hello line (token, role, pid): at most [`HELLO_LIMIT`] bytes, all within `timeout`. Byte by
/// byte, so nothing after the line is taken from the stream.
pub fn read_hello(stream: &TcpStream, timeout: Duration) -> Option<(String, Role, u32)> {
    let deadline = Instant::now() + timeout;
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    let mut reader = stream;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || line.len() >= HELLO_LIMIT {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        match reader.read(&mut byte) {
            Ok(0) => return None,
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) => line.push(byte[0]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    stream.set_read_timeout(None).ok()?;
    match serde_json::from_slice(&line) {
        Ok(ToService::Hello { token, role, pid }) => Some((token, role, pid)),
        _ => None,
    }
}

/// Whether a client's token is the service's, in a time that does not depend on where they differ.
pub fn same_token(given: &str, expected: &str) -> bool {
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn write_line<T: Serialize>(w: &mut impl Write, msg: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(msg).map_err(std::io::Error::other)?;
    line.push(b'\n');
    w.write_all(&line)?;
    w.flush()
}

/// How a line of changed parts starts; `{…}}` follows, the parts by name ([`orbiters_core::slice::changes_between`]).
/// Not a [`ToClient`]: the client reads the parts straight into its snapshot, not into a message first.
const CHANGES: &str = r#"{"type":"changes","parts":"#;

/// The state `snapshot` written to a link that last wrote `sent`: the parts that changed since, or the whole
/// [`ToClient::Snapshot`] to a link that wrote none yet. Nothing is written for a state that differs in nothing from the one
/// written last (a change undone before a paced link wrote it): the client has it, and is not woken to draw it again.
///
/// Made into JSON once however many links write it: the window and the overlay are handed the same published
/// snapshot, and while both keep up they last wrote the same one.
pub fn write_state(w: &mut impl Write, sent: Option<&Arc<Snapshot>>, snapshot: &Arc<Snapshot>) -> std::io::Result<()> {
    #[derive(Serialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Out<'a> {
        Snapshot { snapshot: &'a Snapshot },
    }
    /// The last line made: from which state (none: the whole one) to which. While a snapshot is alive its address
    /// names it: one published later is another allocation.
    struct Written {
        since: Option<std::sync::Weak<Snapshot>>,
        now: std::sync::Weak<Snapshot>,
        line: Arc<[u8]>,
    }
    fn is(weak: &std::sync::Weak<Snapshot>, snapshot: &Arc<Snapshot>) -> bool {
        weak.strong_count() > 0 && std::sync::Weak::as_ptr(weak) == Arc::as_ptr(snapshot)
    }
    static LAST: Mutex<Option<Written>> = Mutex::new(None);
    let line = {
        let mut last = LAST.locked();
        let made = last.as_ref().filter(|made| {
            is(&made.now, snapshot)
                && match (&made.since, sent) {
                    (None, None) => true,
                    (Some(since), Some(sent)) => is(since, sent),
                    _ => false,
                }
        });
        match made {
            Some(made) => made.line.clone(),
            None => {
                let mut line = match sent {
                    None => serde_json::to_vec(&Out::Snapshot { snapshot }).map_err(std::io::Error::other)?,
                    Some(sent) => {
                        let (parts, changed) = orbiters_core::slice::changes_between(&**snapshot, &**sent).map_err(std::io::Error::other)?;
                        let mut line = Vec::new();
                        if changed > 0 {
                            line.reserve_exact(CHANGES.len() + parts.len() + 2);
                            line.extend_from_slice(CHANGES.as_bytes());
                            line.extend_from_slice(&parts);
                            line.push(b'}');
                        }
                        line
                    }
                };
                if !line.is_empty() {
                    line.push(b'\n');
                }
                let line: Arc<[u8]> = line.into();
                *last = Some(Written { since: sent.map(Arc::downgrade), now: Arc::downgrade(snapshot), line: line.clone() });
                line
            }
        }
    };
    if line.is_empty() {
        return Ok(());
    }
    w.write_all(&line)?;
    w.flush()
}

/// The changed parts of a line [`write_state`] wrote as such (a JSON object), or `None` for any other line.
pub(crate) fn changed_parts(line: &str) -> Option<&str> {
    line.strip_prefix(CHANGES)?.strip_suffix('}')
}

/// Reads one line of at most `max` bytes (without its end). `Ok(None)` at the end of the stream; a longer line is an
/// error, so that a peer can never make this side keep an endless line in memory.
pub fn read_line_capped(reader: &mut impl BufRead, max: usize) -> std::io::Result<Option<String>> {
    let mut line = Vec::new();
    loop {
        let available = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            return Ok((!line.is_empty()).then(|| String::from_utf8_lossy(&line).into_owned()));
        }
        let (taken, done) = match available.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (available.len(), false),
        };
        line.extend_from_slice(&available[..taken]);
        reader.consume(taken);
        if line.len() > max + 1 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "line too long")); // i18n: not shown (the service drops a connection that sends it, nobody is told)
        }
        if done {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(Some(String::from_utf8_lossy(&line).into_owned()));
        }
    }
}

/// Where a client finds the service, as passed on its command line (`--service <port> <token>`).
#[derive(Clone, Debug)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
}

impl Endpoint {
    pub fn args(&self) -> [String; 3] {
        ["--service".into(), self.port.to_string(), self.token.clone()]
    }

    pub fn from_args(args: &[String]) -> Option<Self> {
        let i = args.iter().position(|a| a == "--service")?;
        Some(Self { port: args.get(i + 1)?.parse().ok()?, token: args.get(i + 2)?.clone() })
    }
}

/// `--say-state` (a switch of `--link-smoke`): a client prints a digest of the state its link holds whenever it takes
/// one, and says when it could not read a line and when its link ended.
pub static SAY_STATE: AtomicBool = AtomicBool::new(false);

/// A short name for a state, the same for equal states in any process of this program: what `--link-smoke` compares
/// between the service and the processes it started. Its JSON with every object's keys in order, hashed.
pub fn digest(snapshot: &Snapshot) -> String {
    fn ordered(value: &serde_json::Value, out: &mut String) {
        match value {
            serde_json::Value::Object(fields) => {
                let mut fields: Vec<_> = fields.iter().collect();
                fields.sort_by(|a, b| a.0.cmp(b.0));
                out.push('{');
                for (name, value) in fields {
                    out.push_str(name);
                    out.push(':');
                    ordered(value, out);
                    out.push(',');
                }
                out.push('}');
            }
            serde_json::Value::Array(items) => {
                out.push('[');
                for item in items {
                    ordered(item, out);
                    out.push(',');
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut text = String::new();
    ordered(&serde_json::to_value(snapshot).unwrap_or_default(), &mut text);
    // FNV-1a, 64 bits.
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ byte as u64).wrapping_mul(0x0000_0100_0000_01b3));
    format!("{hash:016x}")
}

impl ToService {
    pub(crate) fn edit_id(&self) -> Option<u64> {
        match self {
            Self::EditSettings { id, .. } => Some(*id),
            Self::CleanUp { edit, .. } | Self::SignIn { edit } | Self::VrchatLogin { edit, .. } => Some(*edit),
            _ => None,
        }
    }
}

/// The state as a client holds it.
struct Held {
    smoothing: Vec<(u64, serde_json::Value, Option<u64>)>,
    next_smoothing: u64,
    /// What the service published, as its link last said: the snapshot it sent first, with every change since.
    service: Arc<Snapshot>,
    /// What the interface reads: `service`, or that with a change shown before the service confirms it
    /// until the service publishes its state or settles the edit.
    shown: Arc<Snapshot>,
    edit: Option<u64>,
    next_edit: u64,
    /// Terminal for this connection; protected by the same lock as both state replacement paths.
    closed: bool,
}

impl Held {
    fn follow_smoothing(&mut self) {
        orbiters_core::here::engine_gives_camera(self.service.launcher.camera);
        orbiters_core::here::engine_shows_overlay(self.service.launcher.vr.knows_overlay);
        self.edit = None;
        let revision = self.service.smoothing_revision;
        self.smoothing.retain(|p| p.2.is_none_or(|ack| revision < ack));
        if self.smoothing.is_empty() {
            // Nothing shown ahead of the service (the usual case): the interface reads the service's snapshot itself,
            // not a second whole copy of it per line (CTL-12, AD-12).
            self.shown = self.service.clone();
            return;
        }
        let mut shown = (*self.service).clone();
        for (_, patch, _) in &self.smoothing { shown.settings = shown.settings.patched(patch).0.into(); }
        self.shown = Arc::new(shown);
    }
}

#[cfg(test)]
mod closed_link_tests {
    /// verify-controller (CTL-11 f): a translation asked once the link to the service has closed returns at once,
    /// not after its 30 s.
    #[test]
    fn a_translation_asked_after_the_link_closed_returns_at_once() {
        let service = crate::service::tests::service();
        let (client, between) = crate::service::tests::linked_through(&service, crate::ipc::Role::Overlay);
        between.hang_up();
        assert!(crate::service::tests::until(|| client.state.lock().unwrap().closed), "the link closed");
        let asked = std::time::Instant::now();
        let answer = client.translate(orbiters_translate::provider::Batch { target: "fr".into(), lines: Vec::new() });
        assert!(answer.is_err());
        assert!(asked.elapsed() < std::time::Duration::from_secs(5), "it waited {:?}", asked.elapsed());
    }
}

#[cfg(test)]
mod smoothing_ack_tests {
    use super::*;
    /// CTL-12: with no slider shown ahead, what the interface reads is the service's snapshot, not a copy.
    #[test]
    fn with_nothing_pending_the_shown_state_is_the_service_s() {
        let first = Arc::new(Snapshot::new(orbiters_core::settings::Settings::default()));
        let mut h = Held { service: first.clone(), shown: first.clone(), edit: None, next_edit: 0, closed: false, next_smoothing: 1, smoothing: vec![
            (1, serde_json::json!({"tracking":{"ms":[90,0,0]}}), Some(1)),
        ] };
        h.follow_smoothing();
        assert!(!Arc::ptr_eq(&h.shown, &h.service), "a patch still waits for its revision");
        let mut acked = (*first).clone();
        acked.smoothing_revision = 1;
        h.service = Arc::new(acked);
        h.follow_smoothing();
        assert!(Arc::ptr_eq(&h.shown, &h.service));
    }

    #[test]
    fn two_device_sliders_and_both_menu_sliders_survive_a_stale_snapshot() {
        let first = Arc::new(Snapshot::new(orbiters_core::settings::Settings::default()));
        let mut h = Held { service: first.clone(), shown: first, edit: None, next_edit: 0, closed: false, next_smoothing: 0, smoothing: Vec::new() };
        for patch in [
            serde_json::json!({"tracking":{"ms":[90,0,0]}}),
            serde_json::json!({"tracking":{"ms":[90,70,0]}}),
            serde_json::json!({"orbit":{"vr_smoothing_quick_menu_ms":60}}),
            serde_json::json!({"orbit":{"vr_smoothing_wheel_ms":75}}),
        ] {
            h.next_smoothing += 1;
            h.smoothing.push((h.next_smoothing, patch, None));
            h.follow_smoothing();
        }
        for _ in 0..90 { h.follow_smoothing(); }
        assert_eq!(h.shown.settings.tracking.ms, [90,70,0]);
        assert_eq!(h.shown.settings.orbit.vr_smoothing_quick_menu_ms, 60.0);
        assert_eq!(h.shown.settings.orbit.vr_smoothing_wheel_ms, 75.0);
    }

    #[test]
    fn releases_survive_stale_snapshots_and_settle_on_clamp_or_refusal() {
        let first = Arc::new(Snapshot::new(orbiters_core::settings::Settings::default()));
        let mut h = Held { service: first.clone(), shown: first.clone(), edit: None, next_edit: 0, closed: false, next_smoothing: 2, smoothing: vec![
            (1, serde_json::json!({"tracking":{"ms":[90,0,0]}}), None),
            (2, serde_json::json!({"orbit":{"vr_smoothing_wheel_ms":75}}), None),
        ] };
        h.follow_smoothing();
        assert_eq!(h.shown.settings.tracking.ms[0], 90);
        h.service = first.clone(); // unrelated stale state after release
        h.follow_smoothing();
        assert_eq!(h.shown.settings.orbit.vr_smoothing_wheel_ms, 75.0);
        h.smoothing[0].2 = Some(1);
        h.follow_smoothing(); // acknowledgement ahead of its snapshot
        assert_eq!(h.shown.settings.tracking.ms[0], 90);
        let mut accepted = (*first).clone();
        accepted.smoothing_revision = 1;
        accepted.settings.tracking.ms[0] = 80; // clamped
        h.service = Arc::new(accepted);
        h.follow_smoothing();
        assert_eq!(h.shown.settings.tracking.ms[0], 80);
        assert_eq!(h.shown.settings.orbit.vr_smoothing_wheel_ms, 75.0);
        h.smoothing[0].2 = Some(2);
        let mut refused = (*h.service).clone();
        refused.smoothing_revision = 2;
        h.service = Arc::new(refused);
        h.follow_smoothing();
        assert!(h.smoothing.is_empty());
        assert_eq!(h.shown.settings.orbit.vr_smoothing_wheel_ms, first.settings.orbit.vr_smoothing_wheel_ms);
    }
}

/// What a client keeps of the service: the latest snapshot, queued notices and requests for the window.
pub struct Client {
    writer: Mutex<TcpStream>,
    state: Mutex<Held>,
    /// Shutdown must never wait behind a blocked command writer.
    shutdown: TcpStream,
    notices: Mutex<Vec<Notice>>,
    library: AtomicU64,
    worker_log: Mutex<Option<Vec<String>>>,
    maps: Mutex<Option<MapsMine>>,
    vrchat_data: Mutex<std::collections::HashMap<String, std::sync::mpsc::Sender<crate::controller::vrchat_data::Result>>>,
    groups: Mutex<std::collections::HashMap<String, std::sync::mpsc::Sender<crate::controller::groups::Reply>>>,
    member: Mutex<std::collections::HashMap<String, std::sync::mpsc::Sender<Result<crate::member::MemberAnswer, String>>>>,
    translated: Mutex<std::collections::HashMap<String, std::sync::mpsc::Sender<crate::controller::translate::Answer>>>,
    /// [`ToClient::Locomotion`]'s values, with when they came, until the overlay takes them.
    locomotion: Mutex<Vec<(Instant, String, f32)>>,
    show: AtomicBool,
    /// A page asked for with the last Show.
    show_page: Mutex<Option<String>>,
    close: AtomicBool,
    role: Role,
    /// Its process would have been ended ([`leave_soon`]).
    #[cfg(test)]
    left: Arc<AtomicBool>,
    /// Why the link ended, first reason only (`vr-test.log` says it when the overlay ends with it: K-qr-page).
    ended: Mutex<Option<String>>,
    /// The window is behind VRChat ([`Client::set_background`]).
    background: AtomicBool,
    repaint: Mutex<Option<egui::Context>>,
    /// Visibility and repaint gate for the desktop window (`crate::win_cover`).
    gate: Arc<crate::win_cover::Gate>,
    /// What this process's surface shows ([`crate::backend::Backend::shown`]).
    pub(crate) shown: crate::backend::Shown,
}

/// While the window is behind VRChat it draws the service's news at most five times a second (the service sends up to
/// 30 a second, while recording or with N4N0's menu open): docs/igpu-experiment.md.
pub const BACKGROUND_PACE: Duration = Duration::from_millis(200);

/// The window closes on its next frame, and the overlay at its next turn; one whose thread is held gets neither, and would outlive the app
/// (production 12-14, issues cycle 2: "quitting: window had not left; ended"). A process told to close ends a moment after what is its own
/// is saved ([`Saved`]), and at its limit ([`leave_within`]) in any case.
fn leave_soon(role: Role, #[cfg(test)] left: Arc<AtomicBool>) {
    use orbiters_core::app_log::OrLog as _;
    let told = Instant::now();
    std::thread::Builder::new()
        .name("leaving".into())
        .spawn(move || {
            #[cfg(not(test))]
            leave(role, told);
            // Tests make links that close: their process stays.
            #[cfg(test)]
            {
                leave_when(told, || leave_within(role, still_at_work(AT.load(Ordering::Acquire))), || *SAVED.locked());
                left.store(true, Ordering::Release);
            }
        })
        .or_log("a thread could not be started"); // i18n: not shown (thread name)
}

/// This process, told to close at `told`, ends once its time is over ([`leave_when`]).
#[cfg(not(test))]
fn leave(role: Role, told: Instant) -> ! {
    leave_when(told, || leave_within(role, still_at_work(AT.load(Ordering::Acquire))), || *SAVED.locked());
    let at = AT.load(Ordering::Acquire);
    log_info!("told to leave {after} ms ago and still here: {at}", after = told.elapsed().as_millis() as u64, at = orbiters_core::app_log::Word(HELD[at as usize].1)); // i18n: not shown (the log)
    if let Some(say) = SAYS_WHERE.get().filter(|_| still_at_work(at)) {
        say();
    }
    orbiters_core::app_log::flush(Duration::from_millis(100));
    end_here(HELD_CODE + i32::from(at))
}

/// What says in the log where this process's own thread stands, for one that is ended because it never came to its end ([`leave_soon`]).
static SAYS_WHERE: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn when_held_say(say: fn()) {
    let _ = SAYS_WHERE.set(say);
}

/// The window closes because the person closed it: the same limit as when the service asks it to.
pub(crate) fn leave_from_now() {
    #[cfg(not(test))]
    leave_soon(Role::Window);
}

/// The overlay was told on its input that the app quits, linked or not: the same limit as when its link says so. What it waits for (SteamVR, this
/// computer's own network) may hold it for longer than a Quit lasts (60661). The thread that heard it waits here itself: Windows starts no other
/// while a library is being loaded, and it is loading the graphics driver and SteamVR's client that an overlay is at then (60687: 3 s late).
pub(crate) fn overlay_leaves_from_now() {
    #[cfg(not(test))]
    leave(Role::Overlay, Instant::now());
}

/// Ends this process at once with `code`. On Windows no library of it is told: a graphics driver that has lost its card can hold that
/// for good, and a window held there kept its link to the service (production 59387).
pub(crate) fn end_here(code: i32) -> ! {
    #[cfg(windows)]
    // SAFETY: ends this very process.
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = TerminateProcess(GetCurrentProcess(), code as u32);
    }
    std::process::exit(code)
}

/// Ends this process where it stands: what it still holds (windows, threads, the graphics card) Windows takes back by itself, at once.
#[cfg(not(test))]
pub(crate) fn leave_now() -> ! {
    orbiters_core::app_log::flush(Duration::from_millis(100));
    end_here(0)
}

/// How far a process that leaves is: what holds it when it has to be ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum At {
    /// Its own thread has not come to the end asked of it: no frame, no turn.
    Loop,
    /// The window: its state is saved, its pages are let go of.
    Pages,
    /// The overlay: what it moved in SteamVR is put back.
    PlaySpace,
    Overlays,
    Booster,
    Threads,
    /// All that is its own is done ([`Saved`]).
    Graphics,
    /// An overlay that has no link to the service yet: SteamVR is waited for or asked.
    SteamVr,
    /// The same: the service is.
    Link,
}

/// What a process at `at` is at may be left where it is: nothing of its own is being saved or put back.
fn still_at_work(at: u8) -> bool {
    [At::Loop, At::SteamVr, At::Link].iter().any(|one| *one as u8 == at)
}

/// [`At`], as the service's log says it of a program ([`held_at`]) and as the program's own does.
const HELD: [(&str, &str); 9] = [
    (" ended with its own thread held, after", "its own work is not over"), // i18n: not shown (the log)
    (" ended while it let go of its pages, after", "its state is saved, its pages not let go of yet"), // i18n: not shown (the log)
    (" ended while it put the play space back, after", "the play space is being put back"), // i18n: not shown (the log)
    (" ended while it took its overlays down, after", "its overlays are being taken down"), // i18n: not shown (the log)
    (" ended while the booster put its settings back, after", "the booster is putting SteamVR's settings back"), // i18n: not shown (the log)
    (" ended while it waited for its threads, after", "its threads have not ended"), // i18n: not shown (the log)
    (" ended while it let go of the graphics card, after", "all is saved, the graphics card or SteamVR not let go of yet"), // i18n: not shown (the log)
    (" ended while it waited for SteamVR, after", "SteamVR has not taken it yet"), // i18n: not shown (the log)
    (" ended while it waited for its link, after", "the service has not answered it yet"), // i18n: not shown (the log)
];
/// The exit code of a process that ended itself where it was held: this and its [`At`] ("LV", nobody else's).
const HELD_CODE: i32 = 0x4C56_0000;

/// What held a program of the app that ended with `code`, when it had to end itself.
pub(crate) fn held_at(code: i32) -> Option<&'static str> {
    HELD.get(usize::try_from(code.checked_sub(HELD_CODE)?).ok()?).map(|h| h.0)
}

static AT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(At::Loop as u8);
/// When all that is this process's own was done.
static SAVED: Mutex<Option<Instant>> = Mutex::new(None);

/// Leaving, this process is at `at`.
pub(crate) fn leaving_at(at: At) {
    AT.store(at as u8, Ordering::Release);
}

/// Dropped after everything a process has to save or put back: its last field, or the value made just before it. What is left (windows,
/// textures, the device, SteamVR's client) Windows takes back by itself, where letting go of it one by one held a Quit for 3 s
/// (59706, 59710, 59712).
#[derive(Default)]
pub(crate) struct Saved;

impl Drop for Saved {
    fn drop(&mut self) {
        // (One of a test's: this process has more of them.)
        if !cfg!(test) {
            leaving_at(At::Graphics);
            saved();
        }
    }
}

/// All that is this process's own is done, before the last of it is let go of.
pub(crate) fn saved() {
    if !cfg!(test) {
        SAVED.locked().get_or_insert_with(Instant::now);
    }
}

/// How long a process told to close has for all that is its own: under the service's grace at Quit.
pub(crate) const LEAVE_AFTER: Duration = Duration::from_secs(3);
/// And to end by itself once that is done.
const ENDS_BY_ITSELF: Duration = Duration::from_millis(300);
/// How long the overlay has to come to the turn in which it leaves. Its turns are of milliseconds, up to a second while a driver is busy; one that
/// has not come by then stands still, and did before it was told (60027, 60053: "Restart N4N0" pressed on an overlay that hung, and 3 s of
/// waiting on top). What it would put back is kept for that: the play space with the process, SteamVR's settings by the booster's journal.
const TURNS_WITHIN: Duration = Duration::from_millis(1500);

/// [`LEAVE_AFTER`] of a process in `role`. The panels beside VRChat keep nothing of their own (the service ends what their link held,
/// `service::orbit_gone`): they have a turn of their loop or two, and no more (59530, 59600: every Quit and update waited 3 s for them).
/// `in_loop`: its own thread has not come to its end yet ([`still_at_work`]).
fn leave_within(role: Role, in_loop: bool) -> Duration {
    match role {
        Role::Overlay if in_loop => TURNS_WITHIN,
        Role::Orbit | Role::Headset => Duration::from_millis(500),
        // (Windows it moved go back first.)
        Role::Buddy => Duration::from_secs(1),
        Role::Window | Role::Overlay => LEAVE_AFTER,
    }
}

/// Returns once a process told to close at `told` is to be there no longer: `within` it, asked anew as it goes on.
fn leave_when(told: Instant, within: impl Fn() -> Duration, saved: impl Fn() -> Option<Instant>) {
    loop {
        let limit = told + within();
        let by = saved().map_or(limit, |at| limit.min(at.max(told) + ENDS_BY_ITSELF));
        let left = by.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        std::thread::sleep(left.min(Duration::from_millis(20)));
    }
}

impl Client {
    /// Connects, says hello, and waits for the first snapshot (so the first frame has real data).
    pub fn connect(endpoint: &Endpoint, role: Role) -> anyhow::Result<Arc<Self>> {
        // (read by the service of a window that it does not hear)
        use orbiters_core::start_trace::outside::link;
        link("asks for its link"); // i18n: not shown (the log)
        let stream = TcpStream::connect(("127.0.0.1", endpoint.port))?;
        link("is at the service's door"); // i18n: not shown (the log)
        stream.set_nodelay(true)?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut writer = stream;
        write_line(&mut writer, &ToService::Hello { token: endpoint.token.clone(), role, pid: std::process::id() })?;
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let first = match serde_json::from_slice::<ToClient>(line.as_bytes())? {
            ToClient::Snapshot { snapshot } => Arc::new(*snapshot),
            other => anyhow::bail!("{}", orbiters_i18n::tr!("unexpected first message from the service: {message}", message = format!("{other:?}"))),
        };
        // Every process that takes the service's state reads Orbiters in the app's environment, never Unity's switch.
        crate::controller::follow_environment(first.settings.development);
        let client = Arc::new(Self {
            writer: Mutex::new(writer),
            state: Mutex::new(Held { service: first.clone(), shown: first, edit: None, next_edit: 0, closed: false, smoothing: Vec::new(), next_smoothing: 0 }),
            shutdown: reader.get_ref().try_clone()?,
            notices: Mutex::new(Vec::new()),
            library: AtomicU64::new(0),
            worker_log: Mutex::new(None),
            maps: Mutex::new(None),
            vrchat_data: Mutex::default(),
            groups: Mutex::default(),
            member: Mutex::default(),
            translated: Mutex::default(),
            locomotion: Mutex::default(),
            show: AtomicBool::new(false),
            show_page: Mutex::new(None),
            close: AtomicBool::new(false),
            role,
            #[cfg(test)]
            left: Arc::default(),
            ended: Mutex::new(None),
            background: AtomicBool::new(false),
            shown: Default::default(),
            repaint: Mutex::new(None),
            gate: crate::win_cover::Gate::new(),
        });
        client.say_state();
        let c = client.clone();
        std::thread::Builder::new().name("service-link".into()).spawn(move || {
            for line in reader.lines() {
                let line = match line {
                    Ok(line) => line,
                    Err(e) => {
                        c.because(format!("the link was lost: {e}")); // i18n: not shown (a log's line)
                        break;
                    }
                };
                if let Some(parts) = changed_parts(&line) {
                    // The state changed: its parts, and a frame for them as for a whole snapshot.
                    match c.take_changes(parts, role == Role::Window) {
                        Some(visible_change) => c.repaint_state(visible_change, true),
                        None => break,
                    }
                    if role != Role::Window {
                        crate::overlay_bell::wake(crate::overlay_bell::Why::News);
                    }
                    continue;
                }
                let msg = match serde_json::from_slice::<ToClient>(line.as_bytes()) {
                    Ok(msg) => msg,
                    Err(e) => {
                        // It may have been the state: what this client holds can no longer be trusted to be it.
                        c.because(format!("a message from the service could not be read: {e} ({}...)", line.chars().take(48).collect::<String>())); // i18n: not shown (a log's line)
                        c.disconnect();
                        break;
                    }
                };
                let urgent = matches!(msg, ToClient::Show { .. } | ToClient::AreYouUp { .. } | ToClient::GivenUp | ToClient::ShowPage { .. } | ToClient::Close | ToClient::Notice { .. });
                match msg {
                    ToClient::SmoothingAck { id, revision } => {
                        let mut held = c.state.locked();
                        // Taken in their order: it says it for those before it whose own went (mailbox.rs).
                        for p in held.smoothing.iter_mut().filter(|p| p.0 <= id) { p.2.get_or_insert(revision); }
                        held.follow_smoothing();
                    }
                    ToClient::EditSettled { id } => {
                        let mut held = c.state.locked();
                        if held.closed || held.edit != Some(id) {
                            continue;
                        }
                        held.follow_smoothing();
                    }
                    ToClient::Snapshot { snapshot } => {
                        let visible_change = c.take_snapshot(Arc::new(*snapshot), role == Role::Window);
                        c.repaint_state(visible_change, true);
                        if role != Role::Window {
                            crate::overlay_bell::wake(crate::overlay_bell::Why::News);
                        }
                        continue;
                    }
                    ToClient::Notice { notice } => c.notices.locked().push(notice),
                    ToClient::Library { version } => c.library.store(version, Ordering::Relaxed),
                    ToClient::WorkerLog { lines } => *c.worker_log.locked() = Some(lines),
                    ToClient::Maps { mine } => *c.maps.locked() = Some(mine),
                    ToClient::VrchatData { id, result } => {
                        if let Some(tx) = c.vrchat_data.locked().remove(&id) {
                            let _ = tx.send(result);
                        }
                        continue;
                    }
                    ToClient::Groups { id, reply } => {
                        if let Some(tx) = c.groups.locked().remove(&id) {
                            let _ = tx.send(reply);
                        }
                        continue;
                    }
                    ToClient::Member { id, answer } => {
                        if let Some(tx) = c.member.locked().remove(&id) {
                            let _ = tx.send(answer);
                        }
                        continue;
                    }
                    ToClient::Translated { id, result } => {
                        if let Some(tx) = c.translated.locked().remove(&id) {
                            let _ = tx.send(result);
                        }
                        continue;
                    }
                    ToClient::Locomotion { values } => {
                        let now = Instant::now();
                        let mut held = c.locomotion.locked();
                        held.extend(values.into_iter().map(|(name, value)| (now, name, value)));
                        // Nobody took them (translation went off in between): the latest are enough.
                        let excess = held.len().saturating_sub(256);
                        held.drain(..excess);
                        // Nothing to draw for it.
                        continue;
                    }
                    ToClient::Show { wanted } => {
                        if wanted {
                            crate::window_up::wanted();
                        }
                        c.show.store(true, Ordering::Relaxed);
                    }
                    ToClient::AreYouUp { wanted } => {
                        if wanted {
                            crate::window_up::wanted();
                        }
                        let c = c.clone();
                        crate::window_up::asked(move |stands| c.send(&ToService::WindowStands { stands }));
                    }
                    ToClient::GivenUp => crate::window_up::given_up(),
                    ToClient::ShowPage { page } => {
                        *c.show_page.locked() = Some(page);
                        c.show.store(true, Ordering::Relaxed);
                    }
                    ToClient::Close => {
                        // A test of Quit: a window that hangs (it never closes, and its link is never seen to end).
                        if role == Role::Window && crate::children::test_hang("window") {
                            crate::children::hang_here();
                        }
                        c.because("the service asked it to close".into()); // i18n: not shown (a log's line)
                        c.close.store(true, Ordering::Relaxed);
                        c.leave_soon();
                    }
                }
                if urgent {
                    c.repaint_urgent();
                } else {
                    c.repaint_state(true, false);
                }
                // The overlay's loop, waiting while nothing of it shows (`overlay::quiet`), takes the news at once.
                if role != Role::Window {
                    crate::overlay_bell::wake(crate::overlay_bell::Why::News);
                }
            }
            c.because("the service ended the link".into()); // i18n: not shown (a log's line)
            c.disconnect();
            if role != Role::Window {
                crate::overlay_bell::wake(crate::overlay_bell::Why::News);
            }
        })?;
        Ok(client)
    }

    /// With `--say-state`: the state the link holds, by its digest.
    fn say_state(&self) {
        if SAY_STATE.load(Ordering::Relaxed) {
            let held = self.state.locked().service.clone();
            println!("state {}", digest(&held));
        }
    }

    /// The visibility & repaint gate for this client's desktop window.
    pub fn gate(&self) -> Arc<crate::win_cover::Gate> {
        self.gate.clone()
    }

    /// A frame for an incoming state update (`visible_change`: whether anything shown by the window
    /// changed; `news`: snapshot/delta paced by [`BACKGROUND_PACE`] while behind VRChat).
    fn repaint_state(&self, visible_change: bool, news: bool) {
        use crate::win_cover::{decide_wake, WakeAction, WakeReason};
        let Some(ctx) = self.repaint.locked().clone() else { return };
        let background = news && self.background.load(Ordering::Relaxed);
        let (action, mark_pending) = decide_wake(self.gate.visibility(), WakeReason::State { visible_change, background });
        match action {
            WakeAction::Skip => {
                if mark_pending {
                    self.gate.note_pending();
                }
            }
            WakeAction::Pace => ctx.request_repaint_after(BACKGROUND_PACE),
            WakeAction::Now => orbiters_ui::anim::wake(&ctx),
        }
    }

    /// Immediate wake for lifecycle/urgent commands (`Show`, `ShowPage`, `Close`, notices, disconnect).
    fn repaint_urgent(&self) {
        if let Some(ctx) = self.repaint.locked().as_ref() {
            orbiters_ui::anim::wake(ctx);
        }
    }

    /// Whether the window is behind VRChat (VRChat runs and the window does not have the focus): each frame it draws
    /// is GPU time VRChat could use, on the graphics card or, drawn on the integrated GPU, as the copy that shows it.
    pub fn set_background(&self, background: bool) {
        self.background.store(background, Ordering::Relaxed);
    }

    pub fn attach(&self, ctx: &egui::Context) {
        *self.repaint.locked() = Some(ctx.clone());
    }

    pub fn send(&self, msg: &ToService) {
        let _ = self.try_send(msg);
    }

    /// [`Self::send`], saying whether the line was written (false: the link is closed or the write failed).
    pub fn try_send(&self, msg: &ToService) -> bool {
        let mut writer = self.writer.locked();
        if self.state.locked().closed {
            return false;
        }
        write_line(&mut *writer, msg).is_ok()
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.state.locked().shown.clone()
    }

    /// Keep released slider values until both their acknowledgement and its authoritative state arrive.
    pub fn patch_smoothing(&self, patch: serde_json::Value) {
        let mut held = self.state.locked();
        held.next_smoothing += 1;
        let id = held.next_smoothing;
        held.smoothing.push((id, patch.clone(), None));
        held.follow_smoothing();
        drop(held);
        self.send(&ToService::PatchSmoothing { id, patch });
        self.say_state();
    }

    /// Show an edit immediately and send it with the ID that its own reply will settle.
    pub(crate) fn send_edit(&self, edit: impl FnOnce(u64, &mut Snapshot) -> ToService) {
        let mut writer = self.writer.locked();
        let message = {
            let mut held = self.state.locked();
            if held.closed {
                return;
            }
            held.next_edit += 1;
            let id = held.next_edit;
            let mut shown = (*held.shown).clone();
            let message = edit(id, &mut shown);
            held.shown = Arc::new(shown);
            held.edit = Some(id);
            message
        };
        let written = write_line(&mut *writer, &message);
        drop(writer);
        if written.is_err() {
            self.disconnect();
        }
    }

    /// Whole state replacement and closure are serialized. A terminated connection can never be revived by a
    /// late readable line; a new connection gets its own full baseline in connect.
    /// Returns whether anything visible to the window changed.
    fn take_snapshot(&self, snapshot: Arc<Snapshot>, filter_window: bool) -> bool {
        let mut held = self.state.locked();
        if held.closed { return false; }
        let before = held.shown.clone();
        crate::controller::follow_environment(snapshot.settings.development);
        held.service = snapshot.clone();
        held.shown = snapshot;
        held.follow_smoothing();
        let after = held.shown.clone();
        drop(held);
        self.say_state();
        !filter_window || crate::win_cover::visible_state_changed(&before, &after, self.gate.shows_resources())
    }

    /// Apply atomically, or terminate this connection under the very same lock. There is no retry or recovery worker.
    /// Returns `Some(visible_change)` on success, or `None` if the connection ended.
    fn take_changes(&self, parts: &str, filter_window: bool) -> Option<bool> {
        let mut held = self.state.locked();
        if held.closed { return None; }
        let before = held.shown.clone();
        let mut next = (*held.service).clone();
        if let Err(e) = orbiters_core::slice::apply_changes(&mut next, parts) {
            self.because(format!("a change of state could not be applied: {e:?}")); // i18n: not shown (a log's line)
            self.close_locked(&mut held);
            drop(held);
            self.finish_close();
            return None;
        }
        let next = Arc::new(next);
        if next.settings.development != held.service.settings.development {
            crate::controller::follow_environment(next.settings.development);
        }
        held.service = next.clone();
        held.shown = next;
        held.follow_smoothing();
        let after = held.shown.clone();
        drop(held);
        self.say_state();
        Some(!filter_window || crate::win_cover::visible_state_changed(&before, &after, self.gate.shows_resources()))
    }

    /// Record the terminal decision before waking socket users. This handle is independent of the writer mutex.
    fn close_locked(&self, held: &mut Held) {
        if held.edit.is_some() {
            held.follow_smoothing();
        }
        held.closed = true;
        self.close.store(true, Ordering::Relaxed);
        let _ = self.shutdown.shutdown(std::net::Shutdown::Both);
    }

    /// EOF, unreadable input and I/O errors all use exactly the same disconnect path.
    fn disconnect(&self) {
        let mut held = self.state.locked();
        if held.closed { return; }
        self.close_locked(&mut held);
        drop(held);
        self.finish_close();
    }

    fn finish_close(&self) {
        // Cancels waiting receivers, not work the service has already accepted. Nothing is replayed. A translation
        // waiting for its answer returns at once too, not after its 30 s (CTL-11 f).
        self.vrchat_data.locked().clear();
        self.groups.locked().clear();
        self.member.locked().clear();
        self.translated.locked().clear();
        if SAY_STATE.load(Ordering::Relaxed) { println!("link ended"); }
        self.repaint_urgent();
        self.leave_soon();
    }

    fn leave_soon(&self) {
        leave_soon(self.role, #[cfg(test)] self.left.clone());
    }

    pub fn take_notices(&self) -> Vec<Notice> {
        std::mem::take(&mut *self.notices.locked())
    }

    pub fn library_version(&self) -> u64 {
        self.library.load(Ordering::Relaxed)
    }

    pub fn worker_log(&self) -> Option<Vec<String>> {
        self.worker_log.locked().clone()
    }

    pub fn maps(&self) -> Option<MapsMine> {
        self.maps.locked().clone()
    }

    /// A groups request, answered to this link alone; the service's own limits bound how long it takes.
    pub fn groups(&self, scope: crate::controller::vrchat_data::Scope, request: crate::controller::groups::Request) -> crate::controller::groups::Reply {
        use crate::controller::groups;
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        self.groups.locked().insert(id.clone(), tx);
        // A link already closed: nothing was asked of the service. A line that could not be written whole may have reached
        // it all the same: lost, not "not asked".
        if self.state.locked().closed {
            self.groups.locked().remove(&id);
            groups::not_taken_in(&request);
            return groups::Reply::Failed(groups::Failure::Offline);
        }
        if !self.try_send(&ToService::Groups { id: id.clone(), scope, request }) {
            self.groups.locked().remove(&id);
            return groups::Reply::Failed(groups::Failure::Lost);
        }
        // No answer (the link closed, the mailbox let it go, the time ran out): the request may have been carried out,
        // so it is "lost", never "unavailable" (verify-r22 Blocker 1).
        let reply = rx.recv_timeout(Duration::from_secs(150)).unwrap_or(groups::Reply::Failed(groups::Failure::Lost));
        self.groups.locked().remove(&id);
        reply
    }

    pub fn vrchat_data(
        &self,
        scope: crate::controller::vrchat_data::Scope,
        request: crate::controller::vrchat_data::Request,
    ) -> crate::controller::vrchat_data::Result {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        self.vrchat_data.locked().insert(id.clone(), tx);
        // Registered after the link closed (its close cleared the waiting ones before this one came): no answer can
        // come, so none is waited for (verify-controller, CTL-11 f).
        if self.state.locked().closed {
            self.vrchat_data.locked().remove(&id);
            return Err(orbiters_i18n::tr("VRChat data request timed out. Please try again.").into());
        }
        self.send(&ToService::VrchatData { id: id.clone(), scope, request });
        let result = rx.recv_timeout(Duration::from_secs(120)).unwrap_or_else(|_| Err(orbiters_i18n::tr("VRChat data request timed out. Please try again.").into()));
        self.vrchat_data.locked().remove(&id);
        result
    }

    /// A request of Orbiters as the member this process shows.
    pub fn member_request(&self, epoch: u64, request: crate::member::MemberRequest) -> Result<crate::member::MemberAnswer, String> {
        let unanswered = || orbiters_i18n::tr("Orbiters could not be reached").to_string();
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        self.member.locked().insert(id.clone(), tx);
        // As for VRChat data: after the close, nothing answers.
        if self.state.locked().closed {
            self.member.locked().remove(&id);
            return Err(unanswered());
        }
        self.send(&ToService::Member { id: id.clone(), epoch, request: Box::new(request) });
        // A file may take a while to come; a link that closes ends the wait.
        let until = Instant::now() + orbiters_core::account::TRANSFER_TIMEOUT + Duration::from_secs(60);
        let answer = loop {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(answer) => break answer,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if Instant::now() < until && !self.state.locked().closed => {}
                Err(_) => break Err(unanswered()),
            }
        };
        self.member.locked().remove(&id);
        answer
    }

    /// Lines translated by Orbiters' service, through the desktop service (which holds the account's credential).
    pub fn translate(&self, batch: orbiters_translate::provider::Batch) -> crate::controller::translate::Answer {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        self.translated.locked().insert(id.clone(), tx);
        // As for VRChat data: after the close, nothing answers.
        if self.state.locked().closed {
            self.translated.locked().remove(&id);
            return Err(crate::controller::translate::Refused::Unreachable("the link to the service is closed".into())); // i18n: not shown (log detail)
        }
        self.send(&ToService::Translate { id: id.clone(), batch });
        let result = rx.recv_timeout(Duration::from_secs(30)).unwrap_or(Err(crate::controller::translate::Refused::Unreachable("no answer".into()))); // i18n: not shown (log detail)
        self.translated.locked().remove(&id);
        result
    }

    /// VRChat's locomotion values since the last call ([`ToClient::Locomotion`]).
    pub fn take_locomotion(&self) -> Vec<(Instant, String, f32)> {
        std::mem::take(&mut *self.locomotion.locked())
    }

    pub fn take_show(&self) -> bool {
        self.show.swap(false, Ordering::Relaxed)
    }

    pub fn take_show_page(&self) -> Option<String> {
        self.show_page.locked().take()
    }

    pub fn should_close(&self) -> bool {
        self.close.load(Ordering::Relaxed)
    }

    /// Why the link ended, once it did.
    pub fn ended_because(&self) -> Option<String> {
        self.ended.locked().clone()
    }

    fn because(&self, why: String) {
        self.ended.locked().get_or_insert(why);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::controller::NoticeKind;
    use std::net::TcpListener;

    #[test]
    fn vrchat_data_replies_are_correlated_and_pending_requests_are_removed() {
        use crate::controller::vrchat_data::{Request, Response, Scope};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let endpoint = Endpoint { port: listener.local_addr().unwrap().port(), token: "data-test".into() };
        let snapshot = Snapshot::new(Settings::default());
        let scope = Scope::of(&snapshot);
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            write_line(&mut writer, &ToClient::Snapshot { snapshot: Box::new(snapshot) }).unwrap();
            let mut replies = Vec::new();
            for _ in 0..2 {
                line.clear();
                reader.read_line(&mut line).unwrap();
                match serde_json::from_str::<ToService>(&line).unwrap() {
                    ToService::VrchatData { id, request, .. } => {
                        let result = match request {
                            Request::Image { .. } => Ok(Response::Image(vec![1, 2, 3])),
                            _ => Err("rate limited".into()),
                        };
                        replies.push(ToClient::VrchatData { id, result });
                    }
                    other => panic!("{other:?}"),
                }
            }
            for reply in replies.into_iter().rev() {
                write_line(&mut writer, &reply).unwrap();
            }
        });
        let client = Client::connect(&endpoint, Role::Window).unwrap();
        let c = client.clone();
        let s = scope.clone();
        let image = std::thread::spawn(move || c.vrchat_data(s, Request::Image { url: "https://assets.vrchat.com/image".into() }));
        assert!(matches!(client.vrchat_data(scope, Request::Friends), Err(e) if e == "rate limited"));
        assert!(matches!(image.join().unwrap(), Ok(Response::Image(bytes)) if bytes == [1, 2, 3]));
        server.join().unwrap();
        assert!(client.vrchat_data.lock().unwrap().is_empty());
    }

    #[test]
    fn link_carries_snapshots_notices_and_commands() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let endpoint = Endpoint { port: listener.local_addr().unwrap().port(), token: "t0ken".into() };
        let mut snapshot = Snapshot::new(Settings::default());
        snapshot.capture.trail = vec![[1.0, 2.0, -0.0]; 3];
        let sent = snapshot.clone();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let hello: ToService = serde_json::from_str(&line).unwrap();
            assert!(matches!(hello, ToService::Hello { ref token, role: Role::Window, .. } if token == "t0ken"));
            write_line(&mut writer, &ToClient::Snapshot { snapshot: Box::new(sent) }).unwrap();
            write_line(&mut writer, &ToClient::Notice { notice: Notice::Toast { kind: NoticeKind::Warning, message: "careful".into() } }).unwrap();
            write_line(&mut writer, &ToClient::Library { version: 7 }).unwrap();
            line.clear();
            reader.read_line(&mut line).unwrap();
            serde_json::from_str::<ToService>(&line).unwrap()
        });
        let client = Client::connect(&endpoint, Role::Window).unwrap();
        assert_eq!(client.snapshot().capture.trail, snapshot.capture.trail);
        client.send(&ToService::Pause { paused: true });
        assert!(matches!(server.join().unwrap(), ToService::Pause { paused: true }));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while client.library_version() != 7 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(client.library_version(), 7);
        assert!(matches!(client.take_notices().as_slice(), [Notice::Toast { kind: NoticeKind::Warning, .. }]));
    }

    #[test]
    fn a_snapshot_written_to_several_links_is_the_same_line() {
        let first = Arc::new(Snapshot::new(Settings::default()));
        let (mut a, mut b) = (Vec::new(), Vec::new());
        write_state(&mut a, None, &first).unwrap();
        write_state(&mut b, None, &first).unwrap();
        assert_eq!(a, b);
        assert!(matches!(serde_json::from_slice::<ToClient>(&a).unwrap(), ToClient::Snapshot { .. }));
        // A later snapshot is written as it is, not as the one before.
        let mut changed = Snapshot::new(Settings::default());
        changed.capture.trail = vec![[1.0, 2.0, 3.0]];
        let later = Arc::new(changed);
        let mut c = Vec::new();
        write_state(&mut c, None, &later).unwrap();
        match serde_json::from_slice::<ToClient>(&c).unwrap() {
            ToClient::Snapshot { snapshot } => assert_eq!(snapshot.capture.trail, vec![[1.0, 2.0, 3.0]]),
            other => panic!("{other:?}"),
        }
        // To a link that wrote the first: only what differs, the same line for every such link, and another line for
        // a link that last wrote something else.
        let (mut d, mut e, mut f) = (Vec::new(), Vec::new(), Vec::new());
        write_state(&mut d, Some(&first), &later).unwrap();
        write_state(&mut e, Some(&first), &later).unwrap();
        assert_eq!(d, e);
        let text = String::from_utf8(d).unwrap();
        assert!(text.starts_with(r#"{"type":"changes","parts":{"capture":{"#) && text.ends_with("}}\n"), "{text}");
        assert!(!text.contains("settings"), "what did not change does not travel: {text}");
        write_state(&mut f, Some(&later), &later).unwrap();
        assert_eq!(String::from_utf8(f).unwrap(), "", "nothing changed: nothing is written (XCT-18)");
    }

    /// A stand-in service for one client: says hello back with `first`, then hands the test the stream to write on.
    fn linked(first: &Arc<Snapshot>) -> (Arc<Client>, TcpStream, BufReader<TcpStream>) {
        linked_as(first, Role::Overlay)
    }

    fn linked_as(first: &Arc<Snapshot>, role: Role) -> (Arc<Client>, TcpStream, BufReader<TcpStream>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let endpoint = Endpoint { port: listener.local_addr().unwrap().port(), token: "state".into() };
        let first = first.clone();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            write_state(&mut writer, None, &first).unwrap();
            (writer, reader)
        });
        let client = Client::connect(&endpoint, role).unwrap();
        let (writer, reader) = server.join().unwrap();
        (client, writer, reader)
    }

    /// The client dispatches replies after all earlier messages on the same stream.
    fn wait_for_dispatch(client: &Client, writer: &mut TcpStream) {
        let id = "state-test-barrier".to_string();
        let (send, recv) = std::sync::mpsc::channel();
        assert!(client.translated.lock().unwrap().insert(id.clone(), send).is_none());
        write_line(writer, &ToClient::Translated { id, result: Ok(Vec::new()) }).unwrap();
        recv.recv_timeout(Duration::from_secs(60)).expect("the client dispatched the barrier").unwrap();
    }

    /// A snapshot as a value that compares whole, whatever order a map of its settings is walked in.
    fn json(snapshot: &Snapshot) -> serde_json::Value {
        serde_json::to_value(snapshot).unwrap()
    }

    /// A state with something in every kind of part, changed a little more at each `round`: what the service's own
    /// changes look like (a plain value, a slice, a part inside a part, a list that cannot be compared).
    fn changed(snapshot: &Snapshot, round: u32) -> Snapshot {
        let mut s = snapshot.clone();
        match round % 9 {
            0 => s.vrchat.motion = Some(crate::state::AvatarMotion { in_station: false, seated: false, speed: round as f32 * 0.25, speed_at_ms: None }),
            1 => s.n4n0.panel = Some(format!("N4N0's panel, round {round}")),
            2 => s.n4n0.lines.push(crate::state::N4n0Line { who: crate::state::N4n0Who::N4n0, text: format!("line {round}"), at_ms: round as u64, streaming: false, refs: Vec::new() }),
            3 => {
                s.vrchat.world.players.insert(format!("usr_{round}"), format!("Someone {round}"));
            }
            4 => s.settings.walk_boost.strength = (round % 10) as f32 / 10.0,
            5 => s.projects_changed += 1,
            6 => s.capture.trail.push([round as f32, 1.0, 2.0]),
            7 => s.capture_shares.push(crate::controller::shares::ShareJob { id: format!("job-{round}"), key: "capture".into(), stage: Default::default(), outcome: None, update: false, refused: None }),
            _ => {
                // Two parts that go together: the account and what it may do.
                s.account.state = crate::state::AccountState::SignedIn { username: format!("member-{round}") };
                s.bridge.allowed = round.is_multiple_of(2);
                s.n4n0.calls.picked = round as usize;
            }
        }
        s
    }

    /// Every state the service publishes reaches a client as that state, whole, however many of them the link skipped
    /// in between, and the parts that did not change are the client's own parts still (nothing was read for them).
    #[test]
    fn a_client_holds_every_state_whole_from_the_changes_alone() {
        let mut published = Arc::new(Snapshot::new(Settings::default()));
        let (client, mut writer, _reader) = linked(&published);
        assert_eq!(json(&client.snapshot()), json(&published));
        let mut sent = published.clone();
        // The changes come round every 9, the states written every 21: each pair of them in 63 rounds, the last one written.
        for round in 0..64u32 {
            published = Arc::new(changed(&published, round));
            // A slow link: it writes one state in three (the mailbox keeps only the newest), from the one it last wrote.
            if round % 3 != 0 && round % 7 != 0 {
                continue;
            }
            let before = client.snapshot();
            write_state(&mut writer, Some(&sent), &published).unwrap();
            sent = published.clone();
            let wanted = json(&published);
            wait_for_dispatch(&client, &mut writer);
            assert_eq!(json(&client.snapshot()), wanted, "round {round}");
            let after = client.snapshot();
            assert!(!Arc::ptr_eq(&before, &after), "a new snapshot for every state told");
            // What these rounds never touch was sent once, with the first snapshot.
            assert!(orbiters_core::slice::Slice::same(&before.storage, &after.storage) && orbiters_core::slice::Slice::same(&before.n4n0.videos, &after.n4n0.videos));
        }
        // A state with nothing changed is not told again (XCT-18, DCT-9): not a byte, to a link that has it.
        let again = Arc::new((*published).clone());
        let mut line = Vec::new();
        write_state(&mut line, Some(&published), &again).unwrap();
        write_state(&mut line, Some(&published), &again).unwrap();
        assert!(line.is_empty(), "{}", String::from_utf8_lossy(&line));
        // Another link made from nothing yet still gets the whole of it.
        write_state(&mut line, None, &again).unwrap();
        assert!(line.starts_with(br#"{"type":"snapshot""#));
        assert_eq!(json(&client.snapshot()), json(&published));
    }

    #[test]
    fn optimistic_edits_settle_on_the_next_state_or_their_own_reply() {
        let first = Arc::new(Snapshot::new(Settings::default()));
        let (client, mut writer, _reader) = linked_as(&first, Role::Window);
        let request = |edit, s: &mut Snapshot| {
            s.vrchat_login.busy = true;
            ToService::VrchatLogin { edit, command: crate::controller::vrchat_login::Command::Resume }
        };

        client.send_edit(request);
        assert!(client.snapshot().vrchat_login.busy);
        let mut next = (*first).clone();
        next.n4n0.afk = true;
        write_state(&mut writer, Some(&first), &Arc::new(next)).unwrap();
        wait_for_dispatch(&client, &mut writer);
        assert!(!client.snapshot().vrchat_login.busy);

        client.send_edit(request);
        write_line(&mut writer, &ToClient::EditSettled { id: 1 }).unwrap();
        write_line(&mut writer, &ToClient::WorkerLog { lines: vec![] }).unwrap();
        wait_for_dispatch(&client, &mut writer);
        assert!(client.worker_log().is_some());
        assert!(client.snapshot().vrchat_login.busy, "an earlier reply cannot settle the new edit");
        write_line(&mut writer, &ToClient::EditSettled { id: 2 }).unwrap();
        wait_for_dispatch(&client, &mut writer);
        assert!(!client.snapshot().vrchat_login.busy);
    }

    /// A state in which every part differs from a new snapshot's: the busy evening of `--publish-cost`, and the rest.
    pub(crate) fn every_part_set() -> Snapshot {
        use crate::state::*;
        let plain = Snapshot::new(Settings::default());
        let mut s = crate::controller::publish_cost::busy_evening();
        s.smoothing_revision = 3;
        s.version = "another version".into();
        s.vrchat.log_found = !plain.vrchat.log_found;
        s.vrchat.remote = true;
        s.vrchat.runs = vec![crate::state::VrchatRunShown { pid: 8244, profile: 1, account: Some("Orbiters".into()), target: true, ..Default::default() }];
        s.lan.link = LanLink::Looking;
        s.capture.state = CaptureState::Recording;
        s.capture.trail = vec![[1.0, 2.0, 3.0]];
        s.settings.walk_boost.strength += 0.25;
        s.reconstruction = Some(ReconstructionJob::new(PathBuf::from("a session"), true));
        s.vrchat_login.revision = 3;
        s.capture_shares.push(crate::controller::shares::ShareJob { id: "job".into(), key: "capture".into(), stage: Default::default(), outcome: None, update: true, refused: None });
        s.update.channel = "another channel".into();
        s.cleanup = Some(CleanupJob::default());
        s.vr_audio.last = Some(crate::controller::vr_audio::Event { utc_ms: 1, text: "Set to the headset's".into(), error: false });
        s.bridge.allowed = true;
        s.addon_consent.held = true;
        s.orbit.note = Some("in the way".into());
        s.worn_kit = Some(true);
        s.worn_marks = Some(true);
        s.camera_local_user = Some(false);
        s.n4n0.avatar_read = true;
        s.world_favorites.read = true;
        s.avatar_build = Some(("avtr_x".into(), 3, 9));
        s.public_avatars.equip = Some(crate::controller::public_avatars::Equip { id: "avtr_x".into(), name: "Paper Fox".into(), state: crate::controller::public_avatars::EquipState::Busy, serial: 2, previous: None, undo_of: None, account: None });
        s.camera_open_said = Some(false);
        s.camera_place_unknown = true;
        s.vrchat_wrists = [Some([0.1, 1.2, -0.3, 10.0, 20.0, 30.0]), None];
        s.vrchat_wrists_ns = [7, 0];
        s.vrchat_camera_pose = Some([-8.5, 0.9, 6.9, 60.0, 68.0, 0.0]);
        s.vrchat_camera_pose_ns = 9;
        s.vrchat_camera_flying = true;
        s.vrchat_camera_smooth = Some(true);
        s.vrchat_camera_level = Some(false);
        s.vrchat_world_moved_ns = 11;
        s.vrchat_eye_height = Some(1.66);
        s.camera_tools.qr = crate::controller::camera_tools::Qr::Found { url: "https://orbiters.cc".into() };
        s.camera_tools.demo = crate::controller::camera_tools::Demo::Busy;
        s.camera_tools.qr_generation = 3;
        s.explorer.points = Some(orbiters_core::explorer::Explorer { points: 12.5, half_points: Some(25), ..Default::default() });
        s.private_captures = true;
        s.shared_inbox = crate::controller::shared_inbox::Status { linked: Some(true), unseen: 2, latest: 41, vrchat_user_ids: vec!["usr_a".into()], latest_item: Some((orbiters_core::shares::Kind::Capture, 12)), automations: crate::controller::shared_inbox::Automations { unseen: 1, latest: 3, newest: Some(crate::controller::shared_inbox::Newest { item: 8, by: "Pixel Fox".into(), title: "Karaoke night".into() }) } };
        s.feedback = orbiters_core::feedback::mine::Waiting { unread: 1, latest: 913 };
        s.projects_changed = 5;
        s.listings_changed = 3;
        s.translate.set(crate::state::TranslateStatus { lines: 3, ..Default::default() });
        s.perf.set(crate::perf::PerfView { hint: Some(crate::perf::Hint { key: "overlay_cpu".into(), part: None }), report: None });
        s.launcher.set(orbiters_core::launcher::sample());
        s.friends_coming.set(Some(orbiters_core::launcher_reading::Coming {
            user_id: "usr_me".into(),
            name: "Me".into(),
            verified_for: Some(Default::default()),
            friends: orbiters_core::launcher::sample().friends,
            gone: vec!["usr_gone".into()],
            favourites: Some(vec![("group_0".into(), "Close friends".into())]),
            possible: orbiters_core::launcher::Possible { boop: true, ..Default::default() },
            boop_emojis: orbiters_core::launcher::sample().boop_emojis,
            failed: Some("VRChat did not answer".into()),
        }));
        s.friend_bios.set([("usr_a".to_string(), "I draw foxes".to_string())].into());
        s.launcher_looked = true;
        let o = &mut s.n4n0;
        o.face = N4n0Face::Happy;
        o.listening = true;
        o.thinking = true;
        o.afk = true;
        o.confirmations = vec![N4n0Confirmation { id: "c1".into(), title: "Publish".into(), summary: "Saturday".into(), approve_url: "https://orbiters.cc/confirm/c1".into() }];
        o.quota = Some(orbiters_n4n0_core::assistant::Quota { used: 13, limit: 80, resets_at: None, own_key: false });
        o.test_face = Some(N4n0Face::Annoyed);
        o.test_cycle = true;
        o.test_afk = true;
        o.bot = Some(false);
        o.bot_keeps_menu = true;
        o.without_drone = true;
        o.player = true;
        o.player_open = true;
        o.player_manual_open = 2;
        o.player_light = true;
        o.player_designs = true;
        o.hand = Some(orbiters_n4n0::hand::HandStatus { video: "aqz-KE-bpKQ".into(), title: "Big Buck Bunny".into(), mine: true, size: 2, viewers: 3, shared: true, tag: Some(42), ..Default::default() });
        o.around = Some(orbiters_n4n0::hand::Around {
            nearby: vec![orbiters_n4n0::hand::Nearby { id: "p_1".into(), tag: 7, by: Some("Someone".into()), video: "aqz-KE-bpKQ".into(), title: "Big Buck Bunny".into(), mine: true }],
            watching: Some(orbiters_n4n0::hand::Watching { id: "p_1".into(), offset_ms: Some(-12), owner_here: true, connected: true, ..Default::default() }),
        });
        o.test_pictures = true;
        o.desktop_mode = true;
        o.menu_request = 4;
        o.menu_source = orbiters_n4n0::status::MenuSource::AvatarTouch;
        o.menu_toggle = true;
        o.dictation = Some((2, "play some music".into()));
        o.photo_countdown = Some(3);
        o.photo_wait = Some(orbiters_n4n0::status::PhotoWait::Camera);
        o.light = Some(N4n0Light { on: true, color: 2, level: 0.5 });
        o.card = Some(orbiters_n4n0::status::CardView { title: "A link".into(), link: "https://orbiters.cc".into(), left: 40, ..Default::default() });
        o.tracking = Some(orbiters_n4n0::status::TrackingView { on: true, ms: [4, 8, 16], note: "smoothing".into() });
        o.suggestion = Some((1, None));
        o.keys = vec![(7, orbiters_n4n0_core::menu::KeyInput::Enter)];
        o.world_video = Some(("https://youtu.be/36YnV9STBqc".into(), Some("A song".into()), Some(1_762_800_000)));
        o.photo_note = Some((2, "Open the camera before".into()));
        o.invite = Some((1, orbiters_n4n0_core::menu::InviteAnswer::Sent));
        o.qr.note = "Turn the stream camera on".into();
        o.mirror.zoom = 3;
        o.calls.picked = 2;
        o.assistant = orbiters_n4n0::AssistantView {
            doing: Some("Fast walk on".into()),
            open: Some(orbiters_n4n0::OpenAsk { id: 2, page: orbiters_n4n0_core::intents::Page::Worlds, world: None }),
            ..Default::default()
        }
        .into();
        // The Orbiters identity the windows stamp their inputs with (verify2-r21).
        o.account_epoch = 1;
        o.signed_as = orbiters_n4n0::status::SignedAs::Member;
        o.conversation = 3;
        o.synced_bits = Some((121, Some(87)));
        // The window's offer to close to the tray (window_rest), what the VR band said of it.
        s.window_rest = crate::state::WindowRest { offer: Some(crate::state::RestOffer { id: 3, until_ms: 1_762_800_008_000, for_ms: 8_000, left_ms: 8_000 }), shown: Some(3), kept: None };
        // The shared 3D view: a friend here, an offer waiting, a friend's view followed.
        s.shared_view.set(crate::state::SharedViewStatus {
            targets: vec![crate::state::CallContact { id: "c_AAAAAAAAAAAAAAAAAAAAAA".into(), name: "Nova Fox".into() }],
            outgoing: None,
            offer: Some(crate::state::ShareOffer { id: 2, from: "Kiri".into(), title: "The Black Cat".into(), until_ms: 1_762_800_030_000, for_ms: 30_000 }),
            watching: Some(crate::state::ShareWatching { id: 3, from: "Nova Fox".into(), title: "Sky".into(), capture: 412, revision: 77, file: None, start: None, view: Some((12.0, [0.5, -1.0])), failed: None }),
        });
        // The avatar gun: worn, loaded, its picker asked for once.
        s.avatar_gun = crate::controller::avatar_gun::Status { gun: true, loaded: true, choose: 1, ..Default::default() };
        s.devices = crate::devices::Status { state: crate::devices::State::Member, generation: 3, this_name: "Desk PC".into(), ..Default::default() };
        s.friend_watch.alert = Some(crate::controller::friend_watch::Alert { id: 1, friend: "usr_x".into(), text: "Pebble is in blue".into(), until_ms: 2, for_ms: 1, flow: false, ask: None, yes: String::new() });
        s.automations = crate::automations_view::Status { account: Some("usr_me".into()), problem: Some("Kept nowhere".into()), away: vec![crate::automations_view::Device { name: "Pads".into(), held: true }], ..Default::default() };
        s.social_notice.want_to_play = Some(crate::parts::social_notice::WantToPlayCard {
            id: 1,
            from_id: "usr_x".into(),
            from_name: "Kite".into(),
            from_icon: String::new(),
            subtitle: "The Black Cat".into(),
            can_invite: true,
            action: Default::default(),
            until_ms: 2,
            for_ms: 1,
        });
        s.senses = crate::senses_view::Status { frames: true, ..Default::default() };
        s.vrchat_service = crate::controller::vrchat_service::Status { health: crate::controller::vrchat_service::Health::Minor, incidents: vec!["Login issues".into()], ..Default::default() };
        s.vrchat_cache = crate::controller::vrchat_cache::Status { state: crate::controller::vrchat_cache::State::Measured, sizes: vec![(crate::controller::vrchat_cache::Kind::Web, 4)], said: None, cleaned: false, plan: 3 };
        s.virtual_desktop_active = true;
        s.video_cacher = crate::parts::video_cacher::Status::Failed(crate::parts::video_cacher::Failure::Verify);
        s.quit_all = crate::controller::quit_all::Status { state: crate::controller::quit_all::State::Over, said: Some("VRChat and SteamVR closed.".into()), ended: Some(crate::controller::quit_all::Ended::Done) };
        s.db_import = crate::parts::db_import::Status {
            looked: true,
            cards: vec![crate::parts::db_import::Card { tool: crate::parts::db_import::Tool::Vrcx, state: crate::parts::db_import::CardState::Importing { done: 1, total: 2 } }],
            once: vec![crate::parts::db_import::Once { here: true, imported: Some(Default::default()), refused: Some(crate::parts::db_import::No::NotOne), asks: Some("a".into()), removing: Some(crate::parts::db_import::Removing::Failed), ..crate::parts::db_import::Once::of(crate::parts::db_import::Tool::Timeline) }],
            file: Some(crate::parts::db_import::FileState::Failed { why: crate::parts::db_import::Why::Refused(crate::parts::db_import::No::NamesOnly) }),
            whose: "usr_a".into(),
            called: "VRCXF".into(),
        };
        s.other_tools = crate::parts::other_tools::Status {
            rows: vec![crate::parts::other_tools::Row { tool: crate::parts::other_tools::Tool::Vrcnext, standing: crate::parts::other_tools::Standing::Open, last: Some((5, 6)), first: Some(7), newest: None, copies: 8, restored: None }],
            called: "VRCXF".into(),
        };
        s.quick_clean = crate::parts::quick_clean::Status { state: crate::parts::quick_clean::State::Measured, cache_plan: 2, rows: vec![crate::parts::quick_clean::Row { id: "recordings".into(), bytes: 9, ..Default::default() }], ..Default::default() };
        s.footprint = crate::parts::footprint::Machine { cores: 16, cpu_percent: Some(23.0), watched: true, ..Default::default() };
        s.vrchat_link = crate::parts::vrchat_link::Status { read: true, open: true, max: 5, ..Default::default() };
        s.picture_move = crate::parts::move_pictures::Status { state: crate::parts::move_pictures::State::Over, done: 3, total: 3, said: Some("3 pictures moved.".into()), unfinished: false, ..Default::default() };
        // Social (batch 1201 D): a conversation with one boop.
        s.social.set(crate::controller::social::Status { account: Some("usr_me".into()), recent: vec![("usr_x".into(), 5)], ..Default::default() });
        // Quick MP4 video recording (batch 1210): active recording status.
        s.video_rec = crate::state::VideoRecStatus {
            state: crate::state::VideoRecState::Recording,
            session: 37, from_vr: true, mic: true, guide: orbiters_core::video::FramingGuide::Ratio1x1,
            seconds: 12,
            path: Some(PathBuf::from("C:/Videos/sample.mp4")),
            source: Some("VRCSender1".into()),
            error: None,
            window_mode: true,
            desktop_badge: true,
            switched_stream: true,
            no_game_sound: true,
            first_person: true,
            with_menus: true,
            capsule: true,
            picture_hidden: true,
            view_restored_until_s: 15,
            mic_track: true,
            mic_missing: true,
            mic_line: true,
            mic_waits: true,
        };
        // The OSC routes (batch 1237): one that runs, one kept for a newer build, and a value passing.
        {
            use crate::osc_routes_view::{Devices, Saved, Shown, State, Status};
            use orbiters_n4n0_core::routes::{engine::{Live, Value}, midi, From, How, Place, Reach, Route, Wire};
            let route = Route { id: 3, on: true, ..Route::new(From::Port { port: 9020, others: false, only: None }, Place::Avatar) };
            let mut pads = Route::new(From::Midi { name: "Pads".into() }, Place::Lights { how: How::Sacn, universe: 2, to: Reach::Device(std::net::Ipv4Addr::new(192, 168, 1, 9)) });
            pads.to.push(orbiters_n4n0_core::routes::To { place: Place::Wire(Wire { to: None, port: 3032, slip: true, others: true }), path: "=%2".into() });
            let pads = Shown { route: Route { id: 5, on: true, ..pads }, state: State::Device { name: "Pads".into(), held: true } };
            let moved = midi::Moved { channel: 1, what: midi::What::Control(7), value: 3 };
            let devices = Some(Devices { here: true, ins: vec!["Pads".into()], outs: vec!["Synth".into()], moved: Some(("Pads".into(), moved, 4)) });
            s.osc_routes = Status { routes: vec![Shown { route, state: State::Runs { beside: Some("Mixer.exe".into()) } }, pads], devices, newer: vec![(4, "Pads".into())], saved: Some(Saved { token: 1, id: 3 }), ..Default::default() };
            s.osc_routes_live = vec![Live { id: 3, count: 9, rate: 2, values: vec![Value { address: "/knob".into(), came: "0.5".into(), ..Default::default() }], more: 1, waits: false }];
        }
        s.new_year_trial = true;
        s.buddy = crate::state::BuddyStatus { left: true, waited: Some(0.5), ahead: true, game: true, heavy: true, ..Default::default() };
        s.video_refused = crate::state::VideoRefused { n: 2, why: "x".into() };
        s.reconstruct_when = vec![(PathBuf::from("C:/Captures/sample"), crate::state::MakeWhen::AfterVr)].into();
        s
    }

    /// Review S2: every part the wire declares, changed alone to something it is not by default, is the one part a link
    /// writes and is what a client then holds. A part left off the wire, or travelling under a name the snapshot's own
    /// JSON does not have, cannot pass; nor can a part added later that this fixture leaves as it is by default.
    #[test]
    fn every_part_of_the_state_travels_alone() {
        use orbiters_core::slice::{apply_changes, Parts};
        use serde_json::Value;
        let plain = Arc::new(Snapshot::new(Settings::default()));
        let (plain_json, full_json) = (json(&plain), json(&every_part_set()));
        let mut names = Vec::new();
        plain.part_names("", &mut names);
        // The names are the snapshot's own JSON: each field is a part, or a state whose fields are parts.
        let fields = |at: &Value, prefix: &str| at.as_object().unwrap().keys().map(|key| format!("{prefix}{key}")).collect::<Vec<_>>();
        let mut expected = Vec::new();
        for field in fields(&plain_json, "") {
            if field == "vrchat" || field == "n4n0" {
                expected.extend(fields(&plain_json[field.as_str()], &format!("{field}.")));
            } else {
                expected.push(field);
            }
        }
        let (mut declared, mut wanted) = (names.clone(), expected);
        declared.sort();
        wanted.sort();
        assert_eq!(declared, wanted, "the parts declared are the snapshot's fields");
        let at = |json: &Value, name: &str| name.split('.').fold(json, |at, key| &at[key]).clone();
        let mut as_by_default = Vec::new();
        for name in &names {
            let value = at(&full_json, name);
            if value == at(&plain_json, name) {
                as_by_default.push(name.clone());
                continue;
            }
            // The plain state with this one part changed…
            let mut one = (*plain).clone();
            apply_changes(&mut one, &serde_json::json!({ name.as_str(): value }).to_string()).unwrap();
            let one = Arc::new(one);
            assert_eq!(at(&json(&one), name), value, "{name}: read into the state");
            // …written by a link that last wrote the plain one: that part, and no other…
            let mut line = Vec::new();
            write_state(&mut line, Some(&plain), &one).unwrap();
            let line = String::from_utf8(line).unwrap();
            let parts = changed_parts(line.trim_end()).unwrap_or_else(|| panic!("{name}: {line}"));
            let written: Value = serde_json::from_str(parts).unwrap();
            assert_eq!(written.as_object().unwrap().keys().collect::<Vec<_>>(), [name], "{name}: the one part written");
            // …and read by a client that holds the plain one, which then holds the same state, whole.
            let mut held = (*plain).clone();
            apply_changes(&mut held, parts).unwrap();
            assert_eq!(json(&held), json(&one), "{name}: the client holds it");
        }
        assert!(as_by_default.is_empty(), "the fixture leaves these parts as a new snapshot has them: {as_by_default:?}");
        assert!(names.len() > 70, "{} parts", names.len());
    }

    /// Neither a held writer mutex nor late valid snapshots can prevent or undo terminal closure.
    #[test]
    pub(crate) fn unreadable_changes_close_without_the_writer_and_never_revive() {
        let first = Arc::new(Snapshot::new(Settings::default()));
        let (client, _writer, mut reader) = linked(&first);
        reader.get_mut().set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let writer_held = client.writer.lock().unwrap();
        let c = client.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let task = std::thread::spawn(move || {
            assert!(c.take_changes(r#"{"n4n0.afk":true,"osc":false}"#, true).is_none());
            tx.send(()).unwrap();
        });
        rx.recv_timeout(Duration::from_secs(10)).expect("closure must not need the held writer");
        assert!(client.should_close());
        assert_eq!(json(&client.snapshot()), json(&first), "no partially applied state");
        let mut later = (*first).clone(); later.n4n0.afk = true;
        assert!(!client.take_snapshot(Arc::new(later), true));
        assert!(client.take_changes(r#"{"n4n0.afk":true}"#, true).is_none());
        assert_eq!(json(&client.snapshot()), json(&first), "late lines cannot revive a closed link");
        let mut line = String::new();
        assert_eq!(reader.read_line(&mut line).unwrap(), 0);
        drop(writer_held);
        task.join().unwrap();
    }

    #[test]
    pub(crate) fn unreadable_wire_lines_end_the_link() {
        for line in [b"not json\n".as_slice(), b"{\"type\":\"changes\",\"parts\":{\"osc\":7}}\n", b"{\"type\":\"snapshot\",\"snapshot\":{} }\n"] {
            let first = Arc::new(Snapshot::new(Settings::default()));
            let (client, mut writer, mut reader) = linked(&first);
            reader.get_mut().set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            writer.write_all(line).unwrap();
            let mut answer = String::new();
            assert_eq!(reader.read_line(&mut answer).unwrap(), 0, "no resync command is sent");
            assert!(client.should_close());
            assert_eq!(json(&client.snapshot()), json(&first));
        }
    }

    #[test]
    fn hello_is_short_and_quick_or_refused() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        // Reads the Hello of a client that does `client`; how long that took.
        let hello = |client: fn(TcpStream), timeout: Duration| {
            let peer = std::thread::spawn(move || client(TcpStream::connect(("127.0.0.1", port)).unwrap()));
            let (stream, _) = listener.accept().unwrap();
            let started = Instant::now();
            let got = read_hello(&stream, timeout);
            let took = started.elapsed();
            drop(stream);
            let _ = peer.join();
            (got, took)
        };
        // A line that never ends: refused after a few kilobytes, long before the timeout.
        let (got, took) = hello(
            |mut s| {
                let _ = s.write_all(&vec![b'a'; 1 << 20]);
            },
            Duration::from_secs(60),
        );
        assert!(got.is_none() && took < Duration::from_secs(20), "{took:?}");
        // Nothing at all, or a byte now and then (either for as long as the link is there): refused when the time is up,
        // whatever arrives meanwhile.
        let (got, took) = hello(
            |mut s| {
                let _ = s.read(&mut [0u8; 1]);
            },
            Duration::from_millis(100),
        );
        assert!(got.is_none() && took < Duration::from_secs(20), "{took:?}");
        let (got, took) = hello(
            |mut s| {
                while s.write_all(b"{").is_ok() {
                    std::thread::sleep(Duration::from_millis(20));
                }
            },
            Duration::from_millis(100),
        );
        assert!(got.is_none() && took < Duration::from_secs(20), "{took:?}");

        // A real Hello, and the line after it is still there to read.
        let peer = std::thread::spawn(move || {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            write_line(&mut s, &ToService::Hello { token: "t0ken".into(), role: Role::Overlay, pid: 7 }).unwrap();
            write_line(&mut s, &ToService::StopCapture).unwrap();
            s
        });
        let (stream, _) = listener.accept().unwrap();
        assert_eq!(read_hello(&stream, Duration::from_secs(2)), Some(("t0ken".into(), Role::Overlay, 7)));
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).unwrap();
        assert!(matches!(serde_json::from_str(&line).unwrap(), ToService::StopCapture));
        drop(peer.join());
    }

    /// Occluded, minimized, or non-visible snapshot updates still update client state in memory
    /// without waking `egui::Context` to render or present.
    #[test]
    fn occluded_minimized_and_unchanged_window_updates_do_not_request_repaint() {
        use crate::win_cover::Visibility;
        use std::sync::atomic::AtomicUsize;

        let first = Arc::new(Snapshot::new(Settings::default()));
        let (client, mut writer, _reader) = linked_as(&first, Role::Window);
        let ctx = egui::Context::default();
        let wakes = Arc::new(AtomicUsize::new(0));
        let w = wakes.clone();
        ctx.set_repaint_observer(move |_| {
            w.fetch_add(1, Ordering::SeqCst);
        });
        client.attach(&ctx);
        let gate = client.gate();
        gate.set_shows_resources(false);
        let mut sent = first.clone();

        // 1. Visible window on Home: periodic resources/footprint churn updates state but does NOT wake.
        let mut res = (*sent).clone();
        *res.n4n0.resources = vec![crate::state::ProcessUsage { name: "VRChat".into(), role: "vrchat".into(), cpu_percent: 50.0, memory_mb: 3000.0, ..Default::default() }];
        res.footprint.cpu_percent = Some(22.0);
        let res = Arc::new(res);
        write_state(&mut writer, Some(&sent), &res).unwrap();
        sent = res.clone();
        wait_for_dispatch(&client, &mut writer);
        assert_eq!(client.snapshot().footprint.cpu_percent, Some(22.0), "state received");
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "non-visible resources churn on Home must not wake");

        // 2. Occluded window: visible state change is stored and marked pending, but does NOT wake.
        gate.set_test_visibility(Some(Visibility::Occluded));
        let mut vr = (*sent).clone();
        vr.vrchat.running = true;
        let vr = Arc::new(vr);
        write_state(&mut writer, Some(&sent), &vr).unwrap();
        sent = vr.clone();
        wait_for_dispatch(&client, &mut writer);
        assert!(client.snapshot().vrchat.running, "state received while occluded");
        assert!(gate.is_pending(), "pending flag marks waiting visible update");
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "occluded window must not wake");

        // 3. Minimized window: same — state stored, zero wake.
        gate.set_test_visibility(Some(Visibility::Minimized));
        let mut vr2 = (*sent).clone();
        vr2.vrchat.running = false;
        let vr2 = Arc::new(vr2);
        write_state(&mut writer, Some(&sent), &vr2).unwrap();
        sent = vr2.clone();
        wait_for_dispatch(&client, &mut writer);
        assert!(!client.snapshot().vrchat.running, "state received while minimized");
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "minimized window must not wake");

        // 4. Urgent command (`Show`) while minimized/occluded DOES wake immediately.
        write_line(&mut writer, &ToClient::Show { wanted: true }).unwrap();
        wait_for_dispatch(&client, &mut writer);
        assert!(client.take_show());
        assert!(wakes.load(Ordering::SeqCst) >= 1, "urgent Show wakes immediately");

        // 5. Visible window + real visible change DOES wake.
        wakes.store(0, Ordering::SeqCst);
        gate.set_test_visibility(Some(Visibility::Visible));
        let mut vr3 = (*sent).clone();
        vr3.vrchat.running = true;
        let vr3 = Arc::new(vr3);
        write_state(&mut writer, Some(&sent), &vr3).unwrap();
        wait_for_dispatch(&client, &mut writer);
        assert!(client.snapshot().vrchat.running);
        assert!(wakes.load(Ordering::SeqCst) >= 1, "visible change on visible window wakes");
    }

    /// 59530, 59600: every Quit and update waited 3 s for the panels beside VRChat. Told to close, their process ends in a moment even
    /// when its loop never turns again; the window keeps its time (what it has to save is saved when it closes).
    #[test]
    fn the_panels_beside_vrchat_never_hold_a_quit() {
        let told = |role| {
            let (client, mut writer, _reader) = linked_as(&Arc::new(Snapshot::new(Settings::default())), role);
            write_line(&mut writer, &ToClient::Close).unwrap();
            wait_for_dispatch(&client, &mut writer);
            client
        };
        let (window, panels) = (told(Role::Window), told(Role::Orbit));
        let since = Instant::now();
        while !panels.left.load(Ordering::Acquire) && since.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(panels.left.load(Ordering::Acquire), "still there after {:?}", since.elapsed());
        assert!(!window.left.load(Ordering::Acquire), "the window was not given its time");
    }
}

#[cfg(test)]
mod leaving_tests {
    use super::Role;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// Production 12-14 (issues cycle 2): "quitting: window had not left; ended", a window that drew no frame (minimized on
    /// Windows) never saw its Close. Every platform now ends a process told to close, within the service's grace at Quit.
    #[test]
    fn a_process_told_to_close_ends_within_the_service_s_grace() {
        assert!(super::LEAVE_AFTER < crate::service::LEAVE_WITHIN, "it ends before the service would end it");
        // Its thread held since before it was told: its end comes all the same.
        let told = Instant::now() - super::LEAVE_AFTER;
        assert!(ends(Role::Window, told, || None).recv_timeout(Duration::from_secs(2)).is_ok(), "its end came");
    }

    /// 60027, 60039, 60053: every Restart of an overlay whose loop hung waited 3 s for a turn that did not come. One that is leaving keeps
    /// its time, also when it came to that late.
    #[test]
    fn an_overlay_that_stands_still_is_not_waited_for() {
        use std::sync::atomic::{AtomicBool, Ordering};
        assert!(super::leave_within(Role::Overlay, true) < Duration::from_secs(2), "`quit_times` calls a quit of 2 s slow");
        assert_eq!(super::leave_within(Role::Overlay, false), super::LEAVE_AFTER);
        assert_eq!(super::leave_within(Role::Window, true), super::LEAVE_AFTER, "a page may be saving");
        let ends = |in_loop: Arc<AtomicBool>| {
            let (tx, rx) = std::sync::mpsc::channel();
            // Told 1.4 s ago.
            std::thread::spawn(move || {
                super::leave_when(Instant::now() - Duration::from_millis(1400), || super::leave_within(Role::Overlay, in_loop.load(Ordering::Acquire)), || None);
                let _ = tx.send(());
            });
            rx
        };
        assert!(ends(Arc::new(AtomicBool::new(true))).recv_timeout(Duration::from_millis(900)).is_ok());
        assert!(ends(Arc::new(AtomicBool::new(false))).recv_timeout(Duration::from_millis(900)).is_err(), "its own work goes on");
    }

    fn ends(role: Role, told: Instant, saved: impl Fn() -> Option<Instant> + Send + 'static) -> std::sync::mpsc::Receiver<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            super::leave_when(told, || super::leave_within(role, false), saved);
            let _ = tx.send(());
        });
        rx
    }

    /// 59706, 59710, 59712: the overlay and the window held a Quit for 3 s with nothing left to save. Once all is saved their process ends
    /// in a moment, and never before.
    #[test]
    fn a_process_with_nothing_left_to_save_does_not_hold_a_quit() {
        let told = Instant::now();
        let saved: Arc<Mutex<Option<Instant>>> = Arc::default();
        let looked = saved.clone();
        let end = ends(Role::Overlay, told, move || *looked.lock().unwrap());
        assert!(end.recv_timeout(Duration::from_millis(600)).is_err(), "ended with its own work not over");
        *saved.lock().unwrap() = Some(Instant::now());
        assert!(end.recv_timeout(Duration::from_millis(1500)).is_ok(), "still there with all of it saved");
    }

    /// What held it reaches the service's line about a slow Quit; the exit codes of others say nothing.
    #[test]
    fn what_held_a_program_is_said_by_its_exit_code() {
        assert!(super::held_at(super::HELD_CODE + super::At::Graphics as i32).is_some_and(|w| w.contains("graphics card")));
        assert!(super::held_at(super::HELD_CODE + super::At::Loop as i32).is_some_and(|w| w.contains("thread held")));
        assert!(super::held_at(super::HELD_CODE + super::At::SteamVr as i32).is_some_and(|w| w.contains("SteamVR")));
        assert!(super::held_at(super::HELD_CODE + super::At::Link as i32).is_some_and(|w| w.contains("its link")));
        for other in [0, 1, -1, i32::MIN, 0xC000_0005_u32 as i32, crate::overlay::EXIT_STEAMVR_GONE, super::HELD_CODE + super::HELD.len() as i32] {
            assert_eq!(super::held_at(other), None, "{other:#x}");
        }
    }
}
