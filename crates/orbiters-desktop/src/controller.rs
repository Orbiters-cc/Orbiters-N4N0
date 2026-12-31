//! The app's brain, independent of the window: owns the capture worker, watches VRChat (log, process, Spout
//! senders) and the session library, listens to the Action Menu over OSC, and publishes a [`Snapshot`] that
//! the interface reads every frame. It keeps working while the window is hidden in the tray.

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use crate::ipc::ToClient;
use crate::mailbox::Mailbox;
use crate::reconstruct::ReconstructHandle;
use crate::state::{self, CalibrationInfo, CaptureState, MapsMine, ReconstructionJob, Snapshot};
use crate::worker::WorkerHandle;
use orbiters_contracts::manifest::{ConsentInfo, WorldInfo};
use orbiters_contracts::performance::calibration::Calibration;
use orbiters_core::bundle::{self, SessionSummary};
use orbiters_core::clock;
use orbiters_core::osc::{Latest, Network, OscEvent, OscService, OscValue, AVATAR_CHANGE, DEPTH_FRAMES_PARAMETER, PARAMETERS_PREFIX, RECORD_PARAMETER};
use orbiters_core::protocol::{OscSample, PerformanceSpec, SourceSpec, StartCapture, WorkerCommand, WorkerEvent};
use orbiters_core::reconstruction::Event as ReconstructEvent;
use orbiters_core::settings::{Settings, WhilePlaying};
use orbiters_core::visited;
use orbiters_i18n::{mark, tr};
use orbiters_core::vrchat_log::{LogEvent, WorldState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub use orbiters_n4n0::NoticeKind;

/// Something the interface should tell the person about.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Notice {
    Toast { kind: NoticeKind, message: String },
    /// Toasts with these messages go at once (posted for an account that left: a friend's name calling it).
    Retract { messages: Vec<String> },
    SessionSaved { reason: String, frames: u64, keyframes: u64, depth_frames: u64 },
    /// Quick video recording saved to disk: shown as a toast offering to open the folder.
    VideoSaved { path: PathBuf, duration_s: u64, interrupted: bool },
}


/// Lock order (read 2026-11-19, night review CTL-14 with the challenge's corrections; nothing checks it but reading): a
/// lock on the left may be held while one on its right is taken, never the reverse.
///
/// - `publishing` -> `snapshot` -> {`account_runtime` then `vrchat_login`, one after the other (in `publish`), `trail`, `burst` (inside `update` closures)}.
///   `update` lets `snapshot` go before it publishes.
/// - `capture_start_gate` -> `osc_values` -> `snapshot` (`start_segment`), and -> `worker`. The gate is held across
///   VRChat's HTTP answers while a start reads them; a scan's flight takes it around each pose it sends (C-2).
/// - `osc_values` -> `snapshot`, `osc_values` -> `worker`. Never `snapshot` -> `osc_values`: the no-keyframe save
///   did, and deadlocked a start (C-1, fixed).
/// - `camera_stream_owners` -> `osc_values` -> `camera_before` (acquire) and `camera_before` -> `osc` -> `osc_values`
///   (release): opposite orders, safe only because both run under `camera_stream_owners`.
/// - `kit_epoch` -> `publishing`, `kit_epoch` -> `osc_values`.
/// - `reconstruction` -> `reconstruct_queue` -> `publishing`; a reconstruction worker is spawned under `reconstruction`.
/// - `cleanup` -> `publishing`; `camera_scan` -> `publishing`, with VRChat's HTTP under `camera_scan`.
/// - N4N0's effects gate -> `account_runtime` (`install_account`), and -> `snapshot` (what it forgets is published). Nothing
///   takes it with `account_runtime` or `snapshot` held.
/// - `account_runtime` is let go before the account is published; its generation is read under `snapshot` through
///   `account_generation` (C-7).
/// - `snapshot` -> `wears_before`, and nothing under it.
/// - `devices_said` -> `notices` (`devices_says`); never with `account_runtime` held, and nothing slow under it: an account
///   change waits for it.
pub struct Controller {
    snapshot: StartsOver<Snapshot>,
    /// What the interface reads: the snapshot as it was last handed out, swapped on every change. A copy shares every
    /// part with the snapshot (`orbiters_core::slice`): none is copied until the snapshot changes it.
    published: Arc<Mutex<Arc<Snapshot>>>,
    /// The running capture's whole camera path; the snapshot holds it thinned ([`state::Trail`]). Taken after
    /// `snapshot`, never before.
    trail: Mutex<state::Trail>,
    /// How many times the state was handed out (`--publish-cost` and tests read it).
    publishes: AtomicU64,
    worker: Mutex<Option<WorkerHandle>>,
    /// When the capture worker was last used or active (retired after idle dwell when nothing needs it).
    worker_last_used: Mutex<Instant>,
    osc: Mutex<Option<OscService>>,
    /// VRChat on the network, where it does not run on this computer.
    lan: lan::Runtime,
    #[cfg(target_os = "macos")]
    mac_game: mac_game::Runtime,
    osc_values: Mutex<OscValues>,
    worker_log: Mutex<VecDeque<String>>,
    notices: Mutex<Vec<Notice>>,
    /// The avatar the app started with, kept by the one before it, and since when it was worn: until VRChat or the game says which
    /// is worn (`controller/wearing.rs`).
    wears_before: Mutex<Option<(crate::parts::public_avatars::Wears, i64)>>,
    /// The source of the running capture, reused when a world change starts a new segment.
    last_source: Mutex<Option<SourceSpec>>,
    /// Bumped when the session library changes.
    library_version: AtomicU64,
    /// An interface in this process (screenshots, tests) repaints on every change.
    repaint: Mutex<Option<egui::Context>>,
    /// Interfaces in other processes (window, overlay) get every change over their link, the tray too.
    subscribers: Mutex<Vec<Arc<Mailbox>>>,
    /// The waits of the service's loops.
    rests: rest::Rests,
    steamvr_comes: steamvr_comes::Comes,
    /// Shared cooperative scheduler for background loops (`ctl-local`, `ctl-io-0`, `ctl-io-1`).
    scheduler: scheduler::Scheduler,
    /// Held while a snapshot is taken and handed out: they go out in the order they were taken.
    publishing: Mutex<()>,
    /// The latest T-pose calibration and when it was taken (Unix ms; the shared clock restarts with Windows).
    calibration: Mutex<Option<StoredCalibration>>,
    reconstruction: Mutex<Option<Reconstruction>>,
    /// Since when the headset has been off (SteamVR's activity level, from the overlay).
    headset_off_since: Mutex<Option<Instant>>,
    /// Sessions waiting to be reconstructed, first first: 3D pictures taken while one ran, and a run a capture stopped.
    reconstruct_queue: Mutex<VecDeque<PathBuf>>,
    borrowed_reconstruction: Mutex<Option<PathBuf>>,
    /// Captures moving between this computer's line and another's, each with its latest move ([`make_where`]).
    moves: Mutex<HashMap<PathBuf, u64>>,
    borrowed_stop: Mutex<Option<PathBuf>>,
    borrowed_parking: AtomicBool,
    reconstruction_speed: Mutex<Option<u32>>,
    /// VRChat's camera as it was before any Orbiters feature switched it to Stream mode (put back only when the last owner releases).
    camera_before: Mutex<Option<CameraState>>,
    /// Single shared owner set for VRChat's Stream Camera (`/usercamera/Mode = 2`, `/usercamera/Streaming = true`):
    /// 0: 3D picture / capture (`STREAM_OWNER_CAPTURE`), 1: QR code (`STREAM_OWNER_QR`),
    /// 2: Camera Translate (`camera_translate::STREAM_OWNER`), 3: Quick video (`video_rec::STREAM_OWNER`), 4: the camera's Links
    /// button's one read (`STREAM_OWNER_LINKS`).
    camera_stream_owners: Mutex<[bool; 5]>,
    video_rec: Mutex<video_rec::ActiveVideo>,
    /// The camera's Translate tile's session (batch 1206).
    camera_translate: Mutex<camera_translate::CameraTranslate>,
    /// Held while the tile switches VRChat's camera or puts it back: a Stop during the press's question to VRChat (up to half a second)
    /// waits for it, then puts the camera back, instead of finding nothing to put back (batch 1207's adversarial pass, finding 3).
    camera_translate_turn: Mutex<()>,
    camera_scan: Mutex<Option<Box<dyn orbiters_n4n0::QrScan>>>,
    /// The camera scan (its generation) a picture was asked of, until its thread takes it.
    camera_picture_asked: AtomicU64,
    /// How long that scan's live reading is alone, and how long it lends the camera for a picture (a test's are shorter).
    camera_picture_pace: Mutex<[Duration; 2]>,
    stop_generation: AtomicU64,
    osc_generation: AtomicU64,
    /// Bumped whenever the VRChat whose camera the app shows changes (OSC started again, another VRChat followed): a
    /// camera answer asked for before is that VRChat's, and is not shown for the next one (C-8).
    camera_route: AtomicU64,
    capture_start_gate: Mutex<()>,
    /// The number of the last start sent to the worker (`StartCapture::segment`): one for each, a world split's next part
    /// included.
    capture_segment: AtomicU64,
    /// The number of the last recording started for the add-on: never the person's, whatever the host knows of it.
    addon_recording: AtomicU64,
    /// Whose camera the recording under way (or the last one) was started on: what it changed of it goes back there, or
    /// nowhere.
    recording_camera: Mutex<Option<camera_loan::CameraOwner>>,
    /// The flight that has the camera, with whether it was Flying before it (controller/flying.rs).
    flight: Mutex<Option<flying::Flight>>,
    /// Bumped (under `capture_start_gate`) by every start of a new recording, a world split's next part excepted: what
    /// belongs to one recording (a scan's flight) checks it is still the current one under the gate (C-2).
    capture_serial: AtomicU64,
    /// Bumped by every capture worker process started; and the one the recording under way was started on.
    worker_incarnation: AtomicU64,
    /// When the app may next start the worker on its own after a failed start, and which causes the log was told.
    worker_retry: Mutex<worker_retry::WorkerRetry>,
    recording_worker: AtomicU64,
    /// The worker installed now (set under `worker` when it is), and the number of the recording `recording_worker`
    /// was started for (verify2-controller: an end is judged by both, in the same update that acts on it).
    worker_installed: AtomicU64,
    recording_worker_number: AtomicU64,
    kit_epoch: Mutex<(u64,Option<String>)>,
    /// Reads of VRChat's OSCQuery tree that went unanswered in a row (batch 1209).
    osc_misses: Mutex<streak::Streak>,
    /// The capture kit's toggles as they were before a recording started from the app switched them on (Some while
    /// the app drives them), and when the avatar last (re)loaded, which resets them.
    avatar_before: Mutex<Option<AvatarToggles>>,
    /// Recording without the wearer, and what is known about the strip.
    hide: Mutex<hide_self::HideRuntime>,
    avatar_changed_at: Mutex<Option<Instant>>,
    /// The Orbiters account's credential and a sign-in in progress (controller/account.rs).
    account_runtime: StartsOver<account::AccountRuntime>,
    /// Whether the member has what the assistant does from an account (controller/assistant_access.rs).
    assistant_access: Mutex<assistant_access::AssistantAccess>,
    new_year_access: Mutex<new_year::NewYearAccess>,
    /// `account_runtime`'s generation, readable under the snapshot's lock (controller/account.rs, C-7).
    account_generation: AtomicU64,
    /// The Orbiters identity's epoch, as `account_runtime` has it (controller/identity.rs): moved under its lock.
    identity_epoch: AtomicU64,
    /// What was said of the devices of the identity signed in (controller/devices.rs): taken back with it.
    devices_said: Mutex<Vec<String>>,
    #[cfg(test)]
    notice_logs_for_tests: Mutex<Option<std::path::PathBuf>>,
    #[cfg(test)]
    devices_between: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    vrchat_login: StartsOver<vrchat_login::Runtime>,
    /// The input of the kept projects' round under way: closed, the round ends at its next safe point.
    kept_round: Mutex<Option<std::process::ChildStdin>>,
    /// Home's launcher: friends, invites, boops, Play (controller/launcher.rs).
    launcher: Mutex<launcher::Runtime>,
    /// This computer as Home sees it (its VRChat, Steam, profiles): apart from `launcher`, whose lock is held while a
    /// state is published, so the state's observers can read it ([`Controller::launcher_machine_now`]).
    launcher_machine: Mutex<Arc<dyn launcher::Machine>>,
    /// When Play last started VRChat ("starting" until it shows up).
    launcher_started: Mutex<Option<Instant>>,
    /// What the app holds for its add-on, in the tray service once it started.
    addon_host: Mutex<Option<Arc<addon_host::Core>>>,
    /// The add-on (`crate::addon`), in the tray service once it started.
    addon: Mutex<Option<Arc<dyn crate::addon::Manages>>>,
    /// The VRChats on this computer, and the one the app follows (`crate::roster`).
    pub(crate) sides: Arc<crate::roster::Sides>,
    // The watcher is the single writer for log and hand-player history.
    viewed: std::sync::Mutex<Vec<videos::Viewing>>,
    /// The VRChat the app's OSC, camera evidence and capture were last pointed at ([`Controller::follow_target`]).
    followed: Mutex<Option<u32>>,
    /// The other VRChats whose Spout Stream a recording switched off (their OSC input), to switch on again after it.
    quieted: Mutex<Vec<std::net::SocketAddr>>,
    /// How Go there reaches the person's VRChat (controller/travel.rs): this computer, or a test's.
    pub(crate) travel: Mutex<Option<Arc<dyn travel::Travel>>>,
    /// A VRChat restarts between two worlds: the moments it is closed start no reconstruction until then, at most.
    reconstructions_held_until: Mutex<Option<Instant>>,
    /// A discrete-GPU reconstruction made no progress in VR because VRChat saturated the GPU: held until VR ends or the headset takes a break.
    vr_stall_held: AtomicBool,
    /// The background preparation of uploads waited for the end of the game, last looked at.
    preparing_waited: AtomicBool,
    /// When the camera, lent to another VRChat, is taken back if it was not given back by then.
    camera_loan: Mutex<Option<camera_loan::Loan>>,
    camera_loans: AtomicU64,
    /// The overlay shows a 3D capture that follows VRChat's world (`ToService::WorldMotion`): how the player moves is
    /// forwarded to it, as for live translation.
    world_motion: AtomicBool,
    /// The overlay wants the worn avatar's camera marks on ([`crate::state::OrbitStatus::camera_marks`]).
    camera_marks: AtomicBool,
    /// N4N0's world anchor on the avatar, held while a capture follows the world (controller/world_anchor.rs).
    world_anchor: Mutex<world_anchor::AnchorRuntime>,
    /// What the FPS booster holds back, and all it keeps here (controller/booster.rs).
    pub(crate) booster: booster::Hub,
    /// Why a session's last reconstruction failed, for the add-on: a toast reaches no agent.
    reconstruction_failures: Mutex<std::collections::HashMap<PathBuf, String>>,
    /// What this member added to the Map explorer, and the uploads' numbering (controller/maps.rs).
    /// The list with whose it is (server and credential), so another account's is never shown as mine.
    maps_mine: Mutex<Option<(Option<String>, MapsMine)>>,
    /// Bumped by each fetch of "My maps" (and by a sign-out): only the newest answer is kept (CTL2-8).
    maps_turn: AtomicU64,
    upload_serial: AtomicU64,
    /// N4N0, the companion on the avatar (`orbiters_n4n0`; the service's side in controller/n4n0.rs).
    n4n0: orbiters_n4n0::Shared,
    /// The 3D captures N4N0's menu lists and shares (controller/menu_shares.rs).
    menu_shares: Mutex<menu_shares::MenuShares>,
    /// Explorer points: the notice in worlds with no public 3D picture, the camera's share buttons (controller/explorer.rs).
    explorer: Mutex<explorer::ExplorerState>,
    /// What friends share with the member, as it arrives (controller/shared_inbox.rs).
    shared_inbox: Mutex<shared_inbox::Inbox>,
    /// What the Orbiters team said of what the member sent it (feedback_news.rs).
    feedback_news: Mutex<feedback_news::State>,
    /// Linking the VRChat account played here to the member (controller/vrchat_link.rs).
    vrchat_link: Mutex<vrchat_link::Linker>,
    /// VRChat's frame rate per world, gathered for Orbiters (controller/performance.rs).
    performance: Mutex<performance::PerformanceRuntime>,
    /// A 3D picture under way (controller/burst.rs).
    burst: Mutex<burst::BurstRuntime>,
    /// What My World asked for (controller/world_captures.rs).
    world_captures: Mutex<world_captures::WorldCapturesRuntime>,
    /// World feedback: the N4N0 world's lines, the queue to Orbiters, the menus' worlds (controller/world_feedback.rs).
    world_feedback: Mutex<world_feedback::WorldFeedbackRuntime>,
    /// A scan under way (controller/scan.rs).
    scan: Mutex<scan::ScanRuntime>,
    /// N4N0's camera rig while recording (controller/rig.rs).
    rig: Mutex<rig::RigRuntime>,
    /// Calls with VRChat friends (controller/calls.rs).
    calls: Mutex<calls::CallsRuntime>,
    /// The avatar gun: its parameters, the event stream, shots, hits and the change (controller/avatar_gun.rs).
    avatar_gun: Mutex<avatar_gun::Runtime>,
    /// One avatar is asked of VRChat at a time (`public_avatars`).
    equip_turn: Mutex<()>,
    /// Public Avatars' lists and details, shared by the window and the menus, kept between starts (`avatar_cache`).
    pub(crate) avatar_cache: Mutex<avatar_cache::AvatarCache>,
    /// Friend alerts (controller/friend_watch.rs): read once, the alerts' numbers, the one held back.
    friend_watch: Mutex<friend_watch::Runtime>,
    /// Shared social notifications (group photo announcements, want-to-play alerts, auto-invite session).
    social_notice: Mutex<social_notice::Runtime>,
    /// The Automation tab's rules (controller/automations.rs): the account's store, the requests dealt with.
    automations: Mutex<automations::Runtime>,
    /// The computer's OSC routes (controller/osc_routes.rs).
    osc_routes: osc_routes::Routes,
    /// The MIDI devices routes and flows hear (controller/midi.rs).
    midi: midi::Hub,
    /// The Automation page's flows (controller/flows.rs): what they keep between two looks, the runs that wait.
    flows: Mutex<flows::Runtime>,
    /// One change to a kept flow at a time: a press and a run that ends would each write over the other's. Taken before `automations`.
    flow_writes: Mutex<()>,
    /// Held while the automations of another account are opened (`automations_book.rs`).
    automations_opening: Mutex<()>,
    /// ChatGPT's requests of the person's flows (controller/chatgpt.rs).
    chatgpt: Mutex<chatgpt::Runtime>,
    /// A flow starts by a parameter of the avatar: what VRChat says of them is looked at.
    flows_listen: std::sync::atomic::AtomicBool,
    /// A flow wants a pose of the avatar, or one is shown to N4N0.
    senses_hear: std::sync::atomic::AtomicBool,
    /// What the flows can feel (controller/senses.rs): VRChat's frames, the connection.
    senses: Mutex<senses::Runtime>,
    /// Weak self-handle so `&Controller` observers inside `publish()` can spawn short background tasks.
    self_weak: std::sync::Weak<Controller>,
    /// VRChat service accounts (controller/service_accounts.rs): the environment of the list in force, its next read.
    service_accounts: Mutex<service_accounts::Runtime>,
    /// Social (controller/social.rs): the account's conversations and places, the friend alert written last.
    social: Mutex<social::Runtime>,
    /// Serializes presence heatmap snapshot publications so stale worker completions can never overwrite a newer selection.
    presence_pub: Mutex<()>,
    /// Orbiters messages (controller/social_messages.rs): the member, the gate, this app's key, the contacts, what waits.
    social_messages: Mutex<social_messages::Runtime>,
    /// My devices (controller/devices.rs): the replica of this device, what waits to be written, the stream's number.
    devices: Mutex<devices::Runtime>,
    world_favorites: Mutex<world_favorites::Runtime>,
    shared_view: Mutex<shared_view::SharedRuntime>,
    /// Where Orbiters was told the person is (presence.rs).
    presence: Mutex<presence::Presence>,
    private_captures: Mutex<private_captures::Look>,
    /// Updates of an installed app (controller/update.rs).
    updates: Mutex<update::UpdateRuntime>,
    /// Space being freed in the library (controller/cleanup.rs).
    cleanup: Mutex<cleanup::CleanupRuntime>,
    /// Held for the whole of a loan of the camera to another VRChat, or its end ([`Controller::lend_camera`]).
    lend_gate: Mutex<()>,
    /// The instances Go and Invite may send the person to (controller/vrchat_data.rs).
    instance_permits: Mutex<vrchat_data::InstancePermits>,
    /// VRChat groups' prepared writes and what is being written (REQUEST22; never in the snapshot).
    groups: Mutex<groups::Runtime>,
    /// What was last read from VRChat, kept on this computer (controller/vrchat_kept.rs).
    vrchat_kept: vrchat_kept::Keeper,
    /// Groups requests the service is running now (admitted before their thread starts, verify-r22 Major 9).
    groups_admitted: Arc<std::sync::atomic::AtomicUsize>,
    /// The thread that writes the settings, the newest only ([`Controller::queue_save`]).
    settings_writer: Mutex<SettingsWriter>,
    /// The highest settings revision written to disk, by the writing thread or after it closed (CTL-1).
    settings_written: Arc<AtomicU64>,
    #[cfg(test)]
    test_settings_writes: Arc<Mutex<Vec<Settings>>>,
    #[cfg(test)]
    test_settings_failing: Arc<AtomicU64>,
    /// Tests: the stand-in Orbiters N4N0's requests go to (its turns, through the real host), instead of the environment's.
    #[cfg(test)]
    pub(crate) n4n0_orbiters: Mutex<Option<String>>,
    /// How many times the settings were changed: taken under `snapshot` with the change, so the writer can tell the
    /// newer of two copies whatever order they reach it in.
    settings_revision: AtomicU64,
    settings_changes: Mutex<SettingsChanges>,
    /// Held while the OSC service is started for the settings: a later start reads later settings.
    osc_starting: Mutex<()>,
    /// A test's look at a change about to be acted on (`false`), and acted on.
    #[cfg(test)]
    test_settings_acted: Mutex<Option<Arc<dyn Fn(&Settings, bool) + Send + Sync>>>,
    /// A capture asked for while the last one was still being saved: it starts once that one is (source, importing,
    /// started from the record toggle).
    pending_start: Mutex<Option<(SourceSpec, bool, bool, u64)>>,
    #[cfg(test)]
    test_commands: Mutex<Option<Vec<WorkerCommand>>>,
    /// How long VRChat's camera gets to say its values ([`Controller::camera_values`]), for a test whose stand-in does answer, on a
    /// computer that may be too busy for it to be in time.
    #[cfg(test)]
    test_camera_answers: Mutex<Option<std::time::Duration>>,
    /// A test's: called right before the worker is sent a start, after all that is before it.
    #[cfg(test)]
    test_before_worker: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    #[cfg(test)]
    test_qr_events: Mutex<Option<orbiters_n4n0::QrEvents>>,
    /// What the camera's Links button reads in tests (its thread takes it instead of a picture of the camera).
    #[cfg(test)]
    test_links_read: Mutex<Option<Result<crate::camera_links::Read, String>>>,
    /// Where the pictures scanned for codes are in tests, and the folder that stands in for the Recycle Bin: never the person's.
    #[cfg(test)]
    test_pictures: Mutex<Option<(PathBuf, PathBuf)>>,
    /// Since when the running capture is being stopped (a worker that never says it finished is restarted).
    stopping_since: Mutex<Option<Instant>>,
    /// The thread that does what OSC messages ask for, in their order ([`Controller::osc_action`]).
    osc_actions: orbiters_n4n0::Actions,
    /// The record toggle's newest value not acted on yet ([`TOGGLE_NONE`], [`TOGGLE_OFF`], [`TOGGLE_ON`]): toggles that
    /// come faster than they are acted on are acted on once, for the last.
    record_toggle: AtomicU8,
    /// A switch of the kit back on after an avatar change waits (one at a time, for the newest avatar).
    kit_rearm: AtomicBool,
    /// The app quits: no capture worker starts again, nor a capture.
    /// What tracking smoothing's driver does now (the service's keeper says), for N4N0's Tracking page.
    tracking_note: Mutex<String>,
    quitting: AtomicBool,
    /// The last Performance report made, for Send (`perf`).
    perf_last: Mutex<Option<serde_json::Value>>,
    /// What N4N0 costs over the last five minutes, for every graph of it (`n4n0::record`).
    recorder: Mutex<crate::perf::recorder::Recorder>,
}


pub(crate) fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}


pub type Shared = Arc<Controller>;


/// Computes overall reconstruction progress via the sessions page helper (keeps upward layer ref localized).
fn reconstruction_overall_progress(job: &ReconstructionJob) -> f32 {
    crate::state::overall_progress(job)
}

mod capture_ctl;
mod osc_ctl;
mod improve_ctl;
mod make_when;
mod make_where;
mod reconstruct_ctl;
#[path = "device_reconstruct.rs"]
pub(crate) mod device_reconstruct;
mod settings_ctl;
mod watchers;

pub use capture_ctl::StopOf;
use capture_ctl::*;
pub(crate) use osc_ctl::OSC_HEARD_LATELY;
use osc_ctl::*;
use reconstruct_ctl::*;
pub use settings_ctl::{follow_environment, use_environment};
use settings_ctl::*;
pub use watchers::{list_raw_captures, list_sessions, open_path, session_trail, RawCaptureSummary};
pub(crate) use watchers::PublishRate;
use watchers::*;

mod account;
pub(crate) mod buddy;
pub mod avatar_gun;
pub mod assistant;
mod assistant_history;
mod assistant_access;
mod new_year;
mod around;
mod booster;
pub(crate) use booster::{dev_build as booster_dev_build, restore_at_sign_in as booster_restore_at_sign_in, store as booster_store};
mod addon_host;
pub mod downloads;
mod burst;
#[cfg(all(test, windows))]
mod pause_tests;
mod calls;
mod calls_access;
mod event_stream;
pub(crate) mod streak;
mod worker_retry;
mod cleanup;
mod dolly;
mod flying;
pub mod friend_watch;
pub mod automations;
mod automations_book;
mod midi;
pub mod osc_routes;
mod senses;
mod steamvr_comes;
pub mod flows;
pub mod chatgpt;
mod flows_moves;
mod flows_also;
pub mod social_notice;
pub mod social;
pub mod social_messages;
#[cfg(test)]
mod social_messages_tests;
pub mod social_seal;
pub mod invite_picture;
pub mod devices;
pub mod groups;
mod groups_ledger;
pub(crate) mod hide_self;
pub use hide_self::{upload_can_hide, uploaded_avatar_name};
mod lan;
#[cfg(target_os = "macos")]
mod mac_game;
#[cfg(target_os = "macos")]
pub(crate) use mac_game::personal_logs;
#[cfg(target_os = "linux")]
mod linux_vrchat;
pub mod dismissals;
pub mod launcher;
mod obelisk_cli;
mod headset_words;
#[cfg(unix)]
mod headset_lobby;
pub(crate) mod headset_memory;
mod identity;
mod incident;
mod picture;
pub mod kept_projects;
mod language;
mod maps;
pub mod member;
pub(crate) mod menu_shares;
mod n4n0;
mod perf;
mod friend_codes;
mod presence;
pub mod private_captures;
mod previous_invite;
mod paced_publish;
pub(crate) mod rest;
pub(crate) mod scheduler;
mod performance;
pub mod publish_cost;
pub mod picture_repair;
mod rig;
mod scan;
mod service_accounts;
pub mod picture_source;
pub mod shares;
pub mod update;
mod videos;
pub(crate) mod vrchats;
pub mod translate;
mod through;
pub mod travel;
pub mod vrchat_data;
pub mod vrchat_login;
mod camera_loan;
mod camera_translate;
mod vrchat_devices;
mod vrchat_kept;
mod vrchat_scope;
pub mod camera_tools;
mod picture_scan;
pub mod video_rec;
pub mod vr_audio;
pub mod explorer;
pub mod explorer_points;
mod shared_view;
pub mod shared_inbox;
mod flows_mine;
mod flows_shared;
pub mod feedback_news;
mod window_rest;
mod world_anchor;
mod world_captures;
mod world_feedback;
mod world_map;
pub mod world_favorites;
pub mod vrchat_service;
pub mod vrchat_cache;
pub mod quick_clean;
pub mod db_import;
pub mod other_tools;
pub mod notify_sounds;
mod notify_press;
pub mod vrchat_link;
pub mod cleanable;
pub mod move_pictures;
pub mod quit_all;
pub(crate) mod video_cacher;
pub mod notice_switch;
pub mod public_avatars;
mod not_worn;
mod wearing;
pub mod avatar_cache;
pub use account::{open_motion_settings, open_url};
/// What a person reads for a failure of a Mac's engine (a picture's).
pub(crate) fn engine_words(code: &str) -> String {
    obelisk_cli::words(code, "")
}

/// The same of a start over Wi-Fi.
pub(crate) fn engine_words_over_wifi(code: &str) -> String {
    obelisk_cli::words_over_wifi(code).unwrap_or_else(|| engine_words(code))
}
pub(crate) use maps::{prepare as prepare_upload, prepare_noting as prepare_upload_noting, Prepared};

impl Controller {
    /// `settings`: the settings, or a snapshot's own slice of them.
    pub fn new(settings: impl Into<orbiters_core::slice::Slice<Settings>>) -> Shared {
        let settings = settings.into();
        use_environment(settings.development);
        let mut snapshot = Snapshot::with(settings);
        let calibration = read_calibration();
        snapshot.steamvr.calibration = calibration.as_ref().map(calibration_info);
        let sides = Arc::<crate::roster::Sides>::default();
        let published = Arc::new(Mutex::new(Arc::new(snapshot.clone())));
        let last_good = published.clone();
        // N4N0 lives in the controller and reaches it through a weak link: no cycle keeps either alive.
        let ctl = Arc::new_cyclic(|me: &std::sync::Weak<Self>| Self {
            published,
            snapshot: StartsOver::new("the service snapshot", snapshot, move |snapshot| { // i18n: not shown (the log)
                *snapshot = (**last_good.locked()).clone();
            }),
            trail: Mutex::default(),
            publishes: AtomicU64::new(0),
            worker: Mutex::new(None),
            worker_last_used: Mutex::new(Instant::now()),
            osc: Mutex::new(None),
            lan: Default::default(),
            #[cfg(target_os = "macos")]
            mac_game: Default::default(),
            osc_values: Mutex::new(OscValues::default()),
            worker_log: Mutex::new(VecDeque::new()),
            notices: Mutex::new(Vec::new()),
            wears_before: Mutex::new(None),
            last_source: Mutex::new(None),
            library_version: AtomicU64::new(0),
            repaint: Mutex::new(None),
            subscribers: Mutex::new(Vec::new()),
            rests: Default::default(),
            steamvr_comes: Default::default(),
            scheduler: Default::default(),
            publishing: Mutex::new(()),
            calibration: Mutex::new(calibration),
            reconstruction: Mutex::new(None),
            headset_off_since: Mutex::new(None),
            reconstruct_queue: Mutex::new(VecDeque::new()),
            borrowed_reconstruction: Mutex::default(),
            moves: Mutex::default(),
            borrowed_stop: Mutex::default(),
            borrowed_parking: AtomicBool::new(false),
            reconstruction_speed: Mutex::default(),
            camera_before: Mutex::new(None),
            camera_stream_owners: Mutex::new([false; 5]),
            video_rec: Mutex::new(video_rec::ActiveVideo::default()),
            camera_translate: Mutex::new(Default::default()),
            camera_translate_turn: Mutex::new(()),
            camera_scan: Mutex::new(None),
            camera_picture_asked: AtomicU64::new(0),
            camera_picture_pace: Mutex::new([picture_scan::LIVE_FIRST, picture_scan::LENT_FOR]),
            stop_generation: AtomicU64::new(0),
            osc_generation: AtomicU64::new(0),
            camera_route: AtomicU64::new(0),
            capture_start_gate: Mutex::new(()),
            capture_segment: AtomicU64::new(0),
            addon_recording: AtomicU64::new(0),
            recording_camera: Mutex::new(None),
            flight: Mutex::new(None),
            capture_serial: AtomicU64::new(0),
            worker_incarnation: AtomicU64::new(0),
            worker_retry: Mutex::new(worker_retry::WorkerRetry::default()),
            recording_worker: AtomicU64::new(0),
            worker_installed: AtomicU64::new(0),
            recording_worker_number: AtomicU64::new(0),
            kit_epoch: Mutex::default(),
            osc_misses: Mutex::new(streak::Streak::new(OSC_MISSES_SAID_AFTER)),
            avatar_before: Mutex::new(None),
            hide: Mutex::new(hide_self::HideRuntime::with_journal((!cfg!(test)).then(hide_self::masks_journal))),
            avatar_changed_at: Mutex::new(None),
            account_runtime: {
                let owner = me.clone();
                StartsOver::new("the Orbiters account", account::AccountRuntime::default(), move |runtime| { // i18n: not shown (the log)
                    let generation = runtime.start_over();
                    if let Some(owner) = owner.upgrade() {
                        owner.account_generation.store(generation, Ordering::SeqCst);
                    }
                })
            },
            assistant_access: Mutex::default(),
            new_year_access: Mutex::default(),
            account_generation: AtomicU64::new(0),
            identity_epoch: AtomicU64::new(orbiters_n4n0::FIRST_EPOCH),
            devices_said: Mutex::default(),
            #[cfg(test)]
            notice_logs_for_tests: Mutex::default(),
            #[cfg(test)]
            devices_between: Mutex::default(),
            kept_round: Mutex::default(),
            vrchat_login: StartsOver::new("the VRChat sign-in", vrchat_login::Runtime::default(), vrchat_login::Runtime::start_over), // i18n: not shown (the log)
            launcher: Mutex::new(launcher::Runtime::default()),
            launcher_machine: Mutex::new(launcher::real_machine()),
            launcher_started: Mutex::new(None),
            addon_host: Mutex::new(None),
            addon: Mutex::new(None),
            sides: sides.clone(),
            viewed: Default::default(),
            followed: Mutex::new(None),
            quieted: Mutex::new(Vec::new()),
            travel: Mutex::new(None),
            reconstructions_held_until: Mutex::new(None),
            vr_stall_held: AtomicBool::new(false),
            preparing_waited: AtomicBool::new(false),
            camera_loan: Mutex::new(None),
            camera_loans: AtomicU64::new(0),
            world_motion: AtomicBool::new(false),
            camera_marks: AtomicBool::new(false),
            world_anchor: Mutex::default(),
            booster: Default::default(),
            reconstruction_failures: Mutex::default(),
            maps_mine: Mutex::new(None),
            maps_turn: AtomicU64::new(0),
            upload_serial: AtomicU64::new(0),
            n4n0: {
                let link = Arc::new(n4n0::Link(me.clone()));
                orbiters_n4n0::N4n0::new(link.clone(), link, crate::device::platform(), n4n0::files())
            },
            menu_shares: Mutex::new(menu_shares::MenuShares::default()),
            explorer: Mutex::new(explorer::ExplorerState::default()),
            shared_inbox: Mutex::new(shared_inbox::Inbox::default()),
            feedback_news: Mutex::default(),
            vrchat_link: Mutex::new(vrchat_link::Linker::default()),
            performance: Mutex::new(performance::PerformanceRuntime::default()),
            burst: Mutex::new(burst::BurstRuntime::default()),
            world_captures: Mutex::new(world_captures::WorldCapturesRuntime::default()),
            world_feedback: Mutex::new(world_feedback::WorldFeedbackRuntime::new(vrchats::TargetLog::new(None, sides))),
            scan: Mutex::new(scan::ScanRuntime::default()),
            rig: Mutex::new(rig::RigRuntime::default()),
            // (Counted on from the moment it starts: a press that waited in a window since before is for no call of now.)
            calls: Mutex::new(calls::CallsRuntime::from(if cfg!(test) { 0 } else { orbiters_n4n0::unix_ms() })),
            avatar_gun: Mutex::new(avatar_gun::Runtime::default()),
            equip_turn: Mutex::new(()),
            avatar_cache: Mutex::new(avatar_cache::AvatarCache::here()),
            friend_watch: Mutex::new(friend_watch::Runtime::default()),
            social_notice: Mutex::new(social_notice::Runtime::default()),
            automations: Mutex::new(automations::Runtime::default()),
            osc_routes: osc_routes::Routes::new(),
            midi: midi::Hub::new(),
            flows: Mutex::new(flows::Runtime::default()),
            flow_writes: Mutex::new(()),
            automations_opening: Mutex::new(()),
            chatgpt: Mutex::new(chatgpt::Runtime::default()),
            flows_listen: std::sync::atomic::AtomicBool::new(false),
            senses_hear: std::sync::atomic::AtomicBool::new(false),
            senses: Mutex::new(senses::Runtime::default()),
            self_weak: me.clone(),
            service_accounts: Mutex::new(service_accounts::Runtime::default()),
            social: Mutex::new(social::Runtime::default()),
            presence_pub: Mutex::new(()),
            social_messages: Mutex::new(social_messages::Runtime::default()),
            devices: Mutex::new(devices::Runtime::default()),
            world_favorites: Mutex::new(world_favorites::Runtime::default()),
            shared_view: Mutex::new(shared_view::SharedRuntime::default()),
            presence: Mutex::default(),
            private_captures: Mutex::default(),
            updates: Mutex::new(update::UpdateRuntime::default()),
            cleanup: Mutex::new(cleanup::CleanupRuntime::default()),
            settings_writer: Mutex::new(SettingsWriter::Idle),
            settings_written: Arc::new(AtomicU64::new(0)),
            #[cfg(test)]
            test_settings_writes: Arc::default(),
            #[cfg(test)]
            test_settings_failing: Arc::default(),
            #[cfg(test)]
            n4n0_orbiters: Mutex::default(),
            instance_permits: Mutex::default(),
            groups: Mutex::default(),
            vrchat_kept: Default::default(),
            groups_admitted: Arc::default(),
            lend_gate: Mutex::new(()),
            settings_revision: AtomicU64::new(0),
            settings_changes: Mutex::default(),
            osc_starting: Mutex::new(()),
            #[cfg(test)]
            test_settings_acted: Mutex::default(),
            pending_start: Mutex::new(None),
            #[cfg(test)]
            test_commands: Mutex::new(None),
            #[cfg(test)]
            test_camera_answers: Mutex::new(None),
            #[cfg(test)]
            test_before_worker: Mutex::new(None),
            #[cfg(test)]
            test_qr_events: Mutex::new(None),
            #[cfg(test)]
            test_links_read: Mutex::new(None),
            #[cfg(test)]
            test_pictures: Mutex::new(None),
            stopping_since: Mutex::new(None),
            osc_actions: orbiters_n4n0::Actions::default(),
            record_toggle: AtomicU8::new(TOGGLE_NONE),
            kit_rearm: AtomicBool::new(false),
            tracking_note: Mutex::new(String::new()),
            quitting: AtomicBool::new(false),
            perf_last: Mutex::new(None),
            recorder: Default::default(),
        });
        let weak = Arc::downgrade(&ctl);
        ctl.rests.set_waker(Arc::new(move |name| {
            if let Some(ctl) = weak.upgrade() {
                match name {
                    Some(name) => ctl.scheduler.wake(name),
                    None => ctl.scheduler.wake_all(),
                }
            }
        }));
        ctl
    }

    pub(super) fn shared(&self) -> Option<Shared> {
        self.self_weak.upgrade()
    }

    /// What tracking smoothing's driver does now, as the service's keeper found it.
    pub fn set_tracking_note(&self, note: String) {
        if std::mem::replace(&mut *self.tracking_note.locked(), note.clone()) != note {
            self.n4n0.look();
        }
    }

    pub fn tracking_note(&self) -> String {
        self.tracking_note.locked().clone()
    }

    /// Starts OSC, the worker and the watchers.
    pub fn start(self: &Shared) {
        // The camera's Translate tile never outlives a run: VRChat's camera is not open at the start. Left on, the run ended without
        // putting things back (killed): Translation goes off with it, the side the tile turned it to (batch 1207's adversarial pass).
        self.camera_translate_ends(true);
        self.start_network();
        {
            // VRChat's camera masks a run killed during a recording left changed (CTL2-2): once VRChat is known.
            let ctl = self.clone();
            std::thread::Builder::new().name("masks-left".into()).spawn(move || ctl.put_back_masks_left(Duration::from_secs(20))).or_log("a thread could not be started");
        }
        {
            let ctl = self.clone();
            std::thread::Builder::new().name("paused-reconstructions".into()).spawn(move || ctl.go_on_with_paused()).or_log("a thread could not be started");
        }
        // The computer's keyboard for N4N0's menu keyboard: its keys go to N4N0, off the hook's thread.
        let (tx, rx) = mpsc::channel();
        // Not in a sandboxed service (service::run): the computer's keyboard is the person's app's.
        if crate::children::sandboxed_service().is_none() {
            crate::keys::start(tx);
        }
        let ctl = Arc::downgrade(self);
        std::thread::Builder::new().name("keys".into()).spawn(move || {
            while let Ok(key) = rx.recv() {
                let Some(ctl) = ctl.upgrade() else { return };
                ctl.n4n0.key(key);
            }
        }).or_log("a thread could not be started");
        self.start_loops();
    }

    /// The idle harness measures the normal loops over private data and sockets.
    pub(crate) fn start_idle_service(self: &Shared) {
        self.start_osc();
        self.start_loops();
    }

    /// The loops that follow what goes on (a test starts these alone: nothing listens, hooks or is started).
    fn start_loops(self: &Shared) {
        // (stages of the start trace: a step that waits is named in the log, `start_trace::SLOW`)
        use orbiters_core::start_trace::stage;
        self.wears_from_before();
        let ctl_weak = Arc::downgrade(self);
        let account_dir = orbiters_core::account::account_path(orbiters_core::account::Server::current())
            .and_then(|p| p.parent().map(Path::to_path_buf));
        let requests_dir = world_captures::root().join("requests");
        let mut watch_dirs = Vec::new();
        if let Some(dir) = account_dir {
            watch_dirs.push(dir);
        }
        watch_dirs.push(requests_dir);
        // The loops that ask the network begin once those the friends wait for are there too (`scheduler::ORDER`).
        let network = self.scheduler.hold();
        let folders_watched = orbiters_core::folder_watch::watch("ctl-folders", watch_dirs, move || {
            if let Some(ctl) = ctl_weak.upgrade() {
                ctl.rests.wake("account");
                ctl.rests.wake("world-captures");
            }
        });
        spawn_watchers(self.clone());
        #[cfg(windows)]
        self.follow_microphones();
        presence::spawn(self.clone());
        private_captures::spawn(self.clone());
        friend_codes::spawn(self.clone());
        explorer::spawn(self.clone());
        shared_inbox::spawn(self.clone());
        feedback_news::spawn(self.clone());
        vrchat_link::spawn(self.clone());
        world_captures::spawn_with(self.clone(), folders_watched);
        world_feedback::spawn(self.clone());
        self.friend_watch_load();
        self.automations_serve();
        self.start_flows();
        self.start_senses();
        self.osc_routes_start();
        self.start_moves();
        self.load_identity(&orbiters_core::paths::config_dir().join("identity.json"));
        self.start_account_with(folders_watched);
        stage("account loops"); // i18n: not shown (the start trace)
        crate::language::follow(&self.settings());
        self.start_language();
        self.start_vrchat_login();
        self.start_vrchat_kept();
        self.start_groups_explore();
        self.start_friends_graph();
        self.start_friend_bios();
        stage("sign-in loops"); // i18n: not shown (the start trace)
        self.start_launcher();
        drop(network);
        self.start_n4n0();
        self.start_perf();
        stage("game loops"); // i18n: not shown (the start trace)
        self.start_calls();
        self.start_social_messages();
        self.start_other_tools();
        self.start_avatar_gun();
        self.start_devices();
        stage("device loops"); // i18n: not shown (the start trace)
        // Every end of a VRChat session told to the diagnostics, whatever the switches say (sync 1130 S).
        self.start_vrchat_diagnostics();
        self.start_shared_view();
        self.start_cache_sweep();
        self.start_kept_projects();
        self.start_vrchat_service();
        stage("last loops"); // i18n: not shown (the start trace)
    }

    /// The interface's context, repainted on every change.
    pub fn attach(&self, ctx: &egui::Context) {
        *self.repaint.locked() = Some(ctx.clone());
    }

    /// Posts the current state to `mailbox` now and every change from then on (until it closes). Notices that came
    /// while nothing showed them go first to one that does. Registered in the same turn as a publish, so no change
    /// falls between the first state and the next.
    pub fn subscribe(&self, mailbox: Arc<Mailbox>) {
        // A window shows nothing queued for an identity before this one (controller/shared_inbox.rs).
        self.shared_inbox_prune();
        self.feedback_prune();
        let _turn = self.publishing.locked();
        mailbox.post_snapshot(self.view());
        mailbox.post(ToClient::Library { version: self.library_version() });
        if mailbox.shows_notices() {
            for notice in self.take_notices() {
                mailbox.post(ToClient::Notice { notice });
            }
        }
        let shows = mailbox.shows_notices();
        self.subscribers.locked().push(mailbox);
        // What nobody looked at until now is looked at again.
        if shows {
            self.rests.wake_all();
        }
    }

    /// Every change from now on, to a mailbox that watches one thing: it has the state now, and is not woken for it.
    fn watch_from_now(&self, mailbox: &Arc<Mailbox>) {
        let _turn = self.publishing.locked();
        mailbox.post_snapshot(self.view());
        mailbox.wait(Some(Duration::ZERO));
        self.subscribers.locked().push(mailbox.clone());
    }

    /// Posts a message to every subscriber (forgetting those gone). Returns whether one that shows notices got it.
    fn broadcast(&self, msg: impl Fn() -> ToClient) -> bool {
        let mut subs = self.subscribers.locked();
        subs.retain(|m| m.post(msg()));
        subs.iter().any(|m| m.shows_notices())
    }

    fn push_notice(&self, notice: Notice) {
        // Kept for Settings, Log: a toast is gone in seconds.
        if let (Notice::Toast { kind, message }, Some(logs)) = (&notice, self.notice_logs()) {
            let kind = match kind {
                NoticeKind::Info => "info",
                NoticeKind::Success => "success",
                NoticeKind::Warning => "warning",
                NoticeKind::Error => "error",
            };
            orbiters_core::notice_log::append(&logs, kind, message, time::OffsetDateTime::now_utc().unix_timestamp());
        }
        self.show_notice(notice);
    }

    /// Where notices are kept. (Tests: only where one says.)
    fn notice_logs(&self) -> Option<std::path::PathBuf> {
        #[cfg(test)]
        return self.notice_logs_for_tests.locked().clone();
        #[cfg(not(test))]
        Some(orbiters_core::paths::logs_dir())
    }

    /// Shown and kept nowhere: the log is this computer's, read by whoever is signed in to Orbiters next.
    pub(crate) fn notify_unkept(&self, kind: NoticeKind, message: String) {
        self.show_notice(Notice::Toast { kind, message });
    }

    fn show_notice(&self, notice: Notice) {
        // The tray takes no notice: one that only it got waits for the next window.
        if !self.broadcast(|| ToClient::Notice { notice: notice.clone() }) {
            let mut pending = self.notices.locked();
            pending.push(notice);
            let excess = pending.len().saturating_sub(8);
            pending.drain(..excess);
        }
        if let Some(ctx) = self.repaint.locked().as_ref() {
            orbiters_ui::anim::wake(ctx);
        }
    }

    pub(crate) fn bump_library(&self) {
        let version = self.library_version.fetch_add(1, Ordering::Relaxed) + 1;
        self.broadcast(|| ToClient::Library { version });
    }

    pub fn view(&self) -> Arc<Snapshot> {
        self.published.locked().clone()
    }

    pub fn take_notices(&self) -> Vec<Notice> {
        std::mem::take(&mut *self.notices.locked())
    }

    pub fn library_version(&self) -> u64 {
        self.library_version.load(Ordering::Relaxed)
    }

    /// Replaces the whole snapshot (screenshots and tests). Its camera path becomes the running capture's, shown thinned
    /// as a recorded one is.
    pub fn set_snapshot(&self, mut snapshot: Snapshot) {
        {
            let mut s = self.snapshot.locked();
            let trail = state::Trail::of(snapshot.capture.trail.clone());
            if trail.len() > state::Trail::SHOWN {
                snapshot.capture.trail = trail.shown();
            }
            *self.trail.locked() = trail;
            *s = snapshot;
        }
        self.publish();
    }

    /// How many times the state was handed out since the controller was made.
    pub fn publishes(&self) -> u64 {
        self.publishes.load(Ordering::Relaxed)
    }

    /// Hands the current state out: one copy, shared by every subscriber (each link writes the newest it has when it
    /// can). Taken and handed out in one turn, so a slower publisher never puts back an older state.
    ///
    /// The copy shares every part of the snapshot. A part that was written to since the last publish and holds what it
    /// held (a flag set to what it was) becomes the published part again first ([`Parts::settle`]): from here on a
    /// part is another allocation exactly when it changed.
    ///
    /// Nothing changed (a flag set to what it was, two changes another publish already took): nothing is handed out, and
    /// no window, overlay or watcher is woken (XCT-18).
    fn publish(&self) {
        use orbiters_core::slice::Parts;
        let _turn = self.publishing.locked();
        let previous = self.view();
        let s = {
            let mut s = self.snapshot.locked();
            // With the snapshot held: the account this very state is for, and no other.
            let now = self.vrchat_stamp_of(&s.account);
            vrchat_login::follow_orbiters_and_record(&mut s, &mut self.vrchat_login.locked(), now.as_ref());
            s.settle(&previous);
            if s.same(&previous) {
                return;
            }
            let published = Arc::new(s.clone());
            // Recovery needs the newest published value before another update can acquire the snapshot.
            *self.published.locked() = published.clone();
            published
        };
        self.publishes.fetch_add(1, Ordering::Relaxed);
        self.subscribers.locked().retain(|m| m.post_snapshot(s.clone()));
        self.scheduler.on_publish(&s);
        if let Some(ctx) = self.repaint.locked().as_ref() {
            orbiters_ui::anim::wake(ctx);
        }
        drop(_turn);
        // Friend alerts (batch 1130 K): looked at when the friends list or the owner's place changed, from what was published.
        if !(orbiters_core::slice::Slice::same(&previous.launcher, &s.launcher) && orbiters_core::slice::Slice::same(&previous.vrchat.world, &s.vrchat.world)) {
            self.friend_watch_observe(&s);
            // The Automation tab's rules (batch 1215): invite requests that came, the account's place.
            self.automations_observe(&s);
            // The Automation page's flows (batch 1237).
            self.flows_observe(&s);
        }
        // Social (batch 1201 D): what came in, where friends are, who is in the room, an alert that fired,
        // and local VRChat runs (owner presence identity).
        if !(orbiters_core::slice::Slice::same(&previous.launcher, &s.launcher) && orbiters_core::slice::Slice::same(&previous.vrchat.world, &s.vrchat.world))
            || previous.friend_watch.alert != s.friend_watch.alert
            || previous.vrchat.runs != s.vrchat.runs
            || previous.vrchat.running != s.vrchat.running
        {
            self.social_observe(&s);
        }
        // My devices: invites that arrived here go to the member's other devices.
        self.devices_observe(&previous, &s);
        // VRChat across devices (sync 1130 S): an invite, a request or a boop told once on this device.
        if !orbiters_core::slice::Slice::same(&previous.launcher, &s.launcher) {
            self.vrchat_arrivals(&s);
            self.social_notice_observe(&s);
        }
    }

    pub(crate) fn update<R>(&self, f: impl FnOnce(&mut Snapshot) -> R) -> R {
        let r = f(&mut self.snapshot.locked());
        self.publish();
        r
    }

    /// Applies a change and publishes only when `f` reports one.
    fn update_if(&self, f: impl FnOnce(&mut Snapshot) -> bool) -> bool {
        let changed = f(&mut self.snapshot.locked());
        if changed {
            self.publish();
        }
        changed
    }

    /// Takes back toasts posted earlier with these messages: those still waiting for a window are dropped, the windows
    /// showing them let them go now.
    pub(crate) fn retract_notices(&self, messages: Vec<String>) {
        if messages.is_empty() {
            return;
        }
        self.notices.locked().retain(|n| !matches!(n, Notice::Toast { message, .. } if messages.contains(message)));
        self.broadcast(|| ToClient::Notice { notice: Notice::Retract { messages: messages.clone() } });
        if let Some(ctx) = self.repaint.locked().as_ref() {
            orbiters_ui::anim::wake(ctx);
        }
    }

    pub fn notify(&self, kind: NoticeKind, message: impl Into<String>) {
        let mut message = message.into();
        // Several VRChats on this computer: the camera to open is the target's, named (in any language the key came in).
        if message == tr("Open VRChat's camera first") || message == "Open VRChat's camera first" { // i18n: not shown (the English key, as the add-on and N4N0 pass it)
            message = self.camera_first();
        }
        self.push_notice(Notice::Toast { kind, message });
    }

    /// Looks at the settings without copying them (the OSC receiving thread does, for every value VRChat sends).
    pub fn with_settings<R>(&self, f: impl FnOnce(&Settings) -> R) -> R {
        f(&self.snapshot.locked().settings)
    }

    pub fn settings(&self) -> Settings {
        (*self.snapshot.locked().settings).clone()
    }

    pub fn is_capturing(&self) -> bool {
        self.snapshot.locked().is_capturing()
    }

    /// How many Stops were asked for (tests of the service's links).
    #[cfg(test)]
    pub(crate) fn stop_generation(&self) -> u64 {
        self.stop_generation.load(Ordering::Acquire)
    }


    /// Stops OSC and the workers. A running capture starts being saved first (its last OSC values with it), while
    /// the rest closes, and the worker gets the time saving takes. VRChat's camera and the kit go back while OSC can
    /// still tell VRChat; OSC then stops before the worker leaves, so VRChat's echo of the record toggle starts or
    /// stops nothing, and nothing queued starts once the capture or the running reconstruction ends.
    pub fn shutdown(self: &Shared) {
        // A test of Quit: a service whose teardown hangs (Service::quit's limit ends it).
        if crate::children::test_hang("service") {
            crate::children::hang_here();
        }
        self.osc_generation.fetch_add(1,Ordering::AcqRel);
        self.stop_bridge();
        crate::quit_times::step("the bridge"); // i18n: not shown (the log)
        self.pending_start.locked().take();
        self.change_queue(VecDeque::clear);
        self.stop_video_recording_now();
        crate::quit_times::step("a recording"); // i18n: not shown (the log)
        if let Err(e) = self.stop_capture_now() {
            log_warn!("stopping the capture: {e:#}", e = e);
        }
        crate::quit_times::step("the capture"); // i18n: not shown (the log)
        self.quitting.store(true, Ordering::Relaxed);
        downloads::stop_all();
        self.launcher_end_lobby();
        #[cfg(target_os = "macos")]
        if !matches!(self.view().launcher.game, orbiters_core::launcher::Game::Starting(orbiters_core::launcher::LaunchMode::Vr) | orbiters_core::launcher::Game::Running(orbiters_core::launcher::LaunchMode::Vr)) {
            headset_memory::over();
        }
        // Stopped by us, as for a capture: left to end by itself, it was ended with the last processes and reported twice as
        // a failure (production 12-18 and 12-19). How far it got is kept.
        crate::upload_prep::pause();
        self.checkpoint_places();
        crate::quit_times::step("places"); // i18n: not shown (the log)
        self.vrchat_login.locked().qr_bell.ring();
        self.rests.wake_all();
        // The world feedback's local address waits for a connection: it ends, and the port is let go.
        self.wake_feedback_listener();
        crate::quit_times::step("the loops told"); // i18n: not shown (the log)
        // N4N0's ears and its thread stop, and its screen is closed while OSC can still tell VRChat.
        self.n4n0.shutdown();
        crate::quit_times::step("the menu"); // i18n: not shown (the log)
        // The friends list as it is, for the next start.
        self.kept_save(true);
        crate::quit_times::step("the friends list kept"); // i18n: not shown (the log)
        self.calls_stop();
        crate::quit_times::step("Orbiters told of calls"); // i18n: not shown (the log)
        self.presence_stop();
        crate::quit_times::step("Orbiters told to forget the world"); // i18n: not shown (the log)
        self.stop_avatar_gun();
        self.stop_devices();
        self.scheduler.close();
        self.flows_write_last();
        crate::quit_times::step("the avatar gun and devices"); // i18n: not shown (the log)
        // The camera's Translate tile never outlives a run: VRChat's camera back as it was and Translation too, saved so (finding 5).
        self.camera_translate_ends(false);
        self.await_flight();
        self.put_vrchat_back();
        self.osc_routes_end();
        crate::quit_times::step("VRChat put back"); // i18n: not shown (the log)
        // Stopped outside the lock: stopping waits for the receiving thread.
        let osc = {
            let _one = self.osc_starting.locked();
            self.osc.locked().take()
        };
        drop(osc);
        crate::quit_times::step("OSC"); // i18n: not shown (the log)
        let worker = self.worker.locked().take();
        if let Some(worker) = worker {
            worker.quit();
        }
        crate::quit_times::step("the capture worker"); // i18n: not shown (the log)
        // A run under way keeps what it has for the next time the app opens (Controller::go_on_with_paused). Past the
        // limit it is killed: the file it was writing goes, whole or not at all.
        if self.pause_reconstruction() {
            let until = Instant::now() + QUIT_PAUSE_LIMIT;
            while self.reconstruction.locked().is_some() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        *self.reconstruction.locked() = None;
        crate::quit_times::step("a reconstruction"); // i18n: not shown (the log)
        self.flush_settings();
        crate::quit_times::step("the settings"); // i18n: not shown (the log)
        self.other_tools_end();
        crate::quit_times::step("other tools"); // i18n: not shown (the log)
    }

}

#[cfg(test)]
#[path = "controller/controller_tests.rs"]
mod tests;
