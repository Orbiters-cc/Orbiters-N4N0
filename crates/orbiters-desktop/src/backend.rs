//! What the interface talks to: the tray service over the IPC link (the window process), or a controller in the
//! same process (screenshots, the end-to-end test). Actions are fire-and-forget: the interface shows them at once
//! and failures come back as notices.

use orbiters_core::locks::*;
use crate::controller::{self, Notice, NoticeKind};
use crate::ipc::{Client, N4n0Command, ToService, UpdateAction};
use crate::state::{AccountState, MapsMine, Snapshot};
use orbiters_core::settings::Settings;
use orbiters_i18n::tr;
use orbiters_n4n0::{Stamp, Surface};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The window's page for the camera's "Add N4N0 to my avatar" (batch 1209): Unity projects with the dialog that adds N4N0 open, on
/// `worn` (the avatar VRChat says is worn, `avtr_…`) when a listed project holds it (`pages::projects::State::ask_add_n4n0`), asked with [`Backend::show_page`].
pub fn add_n4n0_page(worn: Option<&str>) -> String {
    format!("{ADD_N4N0}{}", worn.unwrap_or_default()) // i18n: not shown (a page's name for the app)
}

/// What [`add_n4n0_page`] asked: `Some(worn)` for its page (`worn` none when not known), `None` for another page.
pub fn add_n4n0_asked(page: &str) -> Option<Option<String>> {
    page.strip_prefix(ADD_N4N0).map(|id| Some(id.trim().to_string()).filter(|id| !id.is_empty()))
}

const ADD_N4N0: &str = "add-n4n0:"; // i18n: not shown (a page's name for the app)

/// What a process's surface showed last: the Orbiters identity's epoch (0: nothing yet), and which surface it is. What it
/// sends is for that identity, or for none.
#[derive(Default)]
pub struct Shown {
    epoch: AtomicU64,
    overlay: AtomicBool,
}

impl Shown {
    fn set(&self, epoch: u64, surface: Surface) {
        self.epoch.store(epoch, Ordering::Relaxed);
        self.overlay.store(surface == Surface::Overlay, Ordering::Relaxed);
    }

    fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Relaxed)
    }

    /// `command`, stamped with what is shown when it acts for the person and was not stamped as it was captured.
    fn stamp(&self, command: N4n0Command, epoch: u64) -> N4n0Command {
        let surface = if self.overlay.load(Ordering::Relaxed) { Surface::Overlay } else { Surface::Window };
        command.stamped(Stamp { epoch, question: None, surface, seq: orbiters_n4n0::next_input() })
    }
}

/// The identity the pictures of a surface that paints them on other threads show: another one's only once they had the time
/// to be painted again.
#[derive(Default)]
pub struct Settling {
    shown: u64,
    next: Option<(u64, std::time::Instant)>,
}

impl Settling {
    /// The service's is `epoch` now.
    pub fn turn(&mut self, epoch: u64, now: std::time::Instant) -> u64 {
        if epoch == self.shown {
            self.next = None;
        } else {
            match self.next {
                Some((next, since)) if next == epoch => {
                    if now.duration_since(since) >= std::time::Duration::from_millis(300) {
                        (self.shown, self.next) = (epoch, None);
                    }
                }
                _ => self.next = Some((epoch, now)),
            }
        }
        self.shown
    }
}

pub trait Backend: Send + Sync {
    /// The frame now on show is `surface`'s, for the Orbiters identity of `epoch`: what is pressed from here on was pressed on
    /// it. Said once a frame is drawn, so that what handles a press sees the frame that was pressed.
    fn shown(&self, _epoch: u64, _surface: Surface) {}
    /// The epoch of the frame on show.
    fn shown_epoch(&self) -> u64 {
        0
    }
    fn view(&self) -> Arc<Snapshot>;
    fn take_notices(&self) -> Vec<Notice>;
    /// Bumped when the session library changes.
    fn library_version(&self) -> u64;
    /// Repaint `ctx` whenever something changes.
    fn attach(&self, ctx: &egui::Context);
    fn start_capture(&self);
    fn start_camera_recording(&self) {}
    fn video_indicator(&self, _session: u64, _shown_ns: u64) {}
    fn start_video(&self, _from_vr: bool, _from_tools: bool) {}
    /// Stops the video `session` that the pressed Stop showed; nothing if that video already ended.
    fn stop_video(&self, _session: u64) {}
    /// "Record 1st person video": starts one if none records (batch 1214); its stop is [`Backend::stop_video`].
    fn view_video(&self, _from_vr: bool) {}
    fn camera_qr(&self, _active: bool) {}
    /// The QR code button pressed again while its scan reads pictures too: VRChat's camera takes one.
    fn camera_picture_take(&self) {}
    /// The camera's Links button (`active`: read what the camera sees once; not: put the links shown away).
    fn camera_links(&self, _active: bool) {}
    /// One of the links the camera read, picked: opened as a QR code's link.
    fn camera_link_open(&self, _url: String) {}
    /// "Keep the picture" a QR code was read in.
    fn camera_picture_keep(&self, _id: u64) {}
    fn switch_demo_avatar(&self) {}
    /// Wears `avatar` for the VRChat account `account` (a card of N4N0's answers, the person's press): VRChat's own select,
    /// as the demo avatar's switch makes it ([`controller::Controller::wear_avatar`]).
    fn wear_avatar(&self, _account: String, _avatar: String) {}
    /// Previous instances shows: the VRChat account's world favourites are read (`controller/world_favorites.rs`).
    fn world_favorites_read(&self) {}
    /// A world's star pressed, as shown for the VRChat account `account`: put in `group` (none: the first with room) when `on`, else taken out.
    fn world_favorite(&self, _account: &str, _world: &str, _group: Option<&str>, _on: bool) {}
    fn stop_capture(&self);
    /// The Orbiters window to the front.
    fn show_window(&self) {}
    /// The Orbiters window, on one of its pages (`"projects"`: where My Avatar is).
    fn show_page(&self, _page: &str) {
        self.show_window();
    }
    /// The page the service asked this window to show, once.
    fn take_show_page(&self) -> Option<String> {
        None
    }
    /// Settings › Sounds › Play: previews the bottom-right desktop notification card for `cue`.
    fn preview_notify_card(&self, _cue: crate::controller::notify_sounds::Cue) {}
    /// What the panels around VRChat's menus say of themselves, for Settings.
    fn orbit_status(&self, _status: crate::state::OrbitStatus) {}
    /// The avatar out on the desktop, or Home's place for it, says something.
    fn buddy(&self, _word: crate::state::BuddyWord) {}
    /// Asks macOS for what the panels around VRChat's menus need there.
    fn orbit_allow(&self, _needs: crate::state::OrbitNeeds) {}
    /// A key typed in a page of those panels, where they hold the keyboard themselves (a Mac).
    fn typed(&self, _key: orbiters_n4n0_core::menu::KeyInput) {}
    /// What live translation in VR is doing, for the menus and Settings.
    fn translate_status(&self, _status: crate::state::TranslateStatus) {}
    /// A 3D capture that stays in VRChat's world shows in the overlay, or no longer does: how the player moves comes meanwhile.
    fn world_motion(&self, _on: bool) {}
    /// The beta's usage statistics noted in this process since the last call (`usage`): only a process linked to the service sends them.
    fn usage(&self, _steps: Vec<crate::usage::Step>) {}
    /// What VRChat said over OSC of how the player moves since the last call (the service forwards it while live
    /// translation is on or a 3D capture follows the world): when it came, the name (`VelocityX`, `VelocityY`,
    /// `VelocityZ`, `Grounded`, `/avatar/eyeheight`, `/usercamera/Pose.0` to `.5`...), the value.
    fn take_locomotion(&self) -> Vec<(std::time::Instant, String, f32)> {
        Vec::new()
    }
    /// A request of Orbiters as the member of `epoch`, whom the surface showed (blocking: call it from a thread of its own).
    fn member_request(&self, _epoch: u64, _request: crate::member::MemberRequest) -> Result<crate::member::MemberAnswer, String> {
        Err(tr("Orbiters could not be reached").into())
    }
    /// Lines translated by Orbiters' service (blocking: call it from a thread of its own).
    fn translate(&self, _batch: orbiters_translate::provider::Batch) -> controller::translate::Answer {
        Err(controller::translate::Refused::SignedOut)
    }
    fn pause_capture(&self, paused: bool);
    /// Takes pictures in this VRChat among several on this computer (`None`: the person's own).
    fn choose_vrchat(&self, _pid: Option<u32>) {}
    fn start_test_capture(&self);
    /// VRChat's camera flies around where it stands, at three heights, then the recording is reconstructed.
    fn scan(&self) {}
    fn import_raw_capture(&self, dir: PathBuf);
    /// Changes only the fields in `patch` ([`Settings::diff`], [`Settings::patched`]), on the settings as they are when
    /// it arrives.
    fn patch_settings(&self, patch: serde_json::Value);
    fn patch_smoothing(&self, patch: serde_json::Value) { self.patch_settings(patch); }
    /// Saves what `settings` changed against `base`, the copy it was changed from (a snapshot's): only those fields,
    /// so that whatever changed meanwhile (the avatar's radial, N4N0, the other window) stays.
    fn save_changes(&self, base: &Settings, settings: &Settings) {
        if base != settings {
            self.patch_settings(base.diff(settings));
        }
    }
    fn trash_session(&self, dir: PathBuf);
    /// Frees space for good: the capture files of `trim` (reconstructed sessions, their 3D views kept), and the whole
    /// of `delete`. The snapshot's `cleanup` follows it.
    fn clean_up(&self, trim: Vec<PathBuf>, delete: Vec<PathBuf>);
    /// Trains splats from a session in the reconstruction worker, after the ones waiting before it.
    fn reconstruct(&self, dir: PathBuf);
    /// Makes a session's 3D now, or once the person leaves VR (only the panels ask it: the stand-ins of tests need not answer).
    fn reconstruct_when(&self, _dir: PathBuf, _when: crate::state::MakeWhen) {}
    /// Makes a session's 3D on another of the person's computers (its id), or here.
    fn reconstruct_on(&self, _dir: PathBuf, _device: Option<String>) {}
    fn stop_reconstruction(&self);
    /// Takes a session off the reconstruction list, or off the other computer that makes it.
    fn unqueue_reconstruction(&self, dir: PathBuf);
    /// Sends a session's splats to the Unity editor running Mixer.
    fn send_to_mixer(&self, dir: PathBuf, title: String);
    /// Signs in to Orbiters (the account the Unity tools share) through the browser: Connect on the page it opens.
    fn sign_in(&self);
    fn reopen_sign_in(&self);
    /// What Settings asks of the add-on.
    fn bridge_command(&self, _command: crate::addon::shown::Command) {}
    fn cancel_sign_in(&self);
    fn sign_out(&self);
    fn vrchat_login(&self, _command: crate::controller::vrchat_login::Command) {}
    /// What the launcher on Home asks: play, accept an invite, request an invite, boop, a profile
    /// (`orbiters_core::launcher`). The outcome comes in the snapshot's `launcher` (its `notice`).
    /// Sends a launcher action; false when it could not be handed to the service (the page then takes back what it
    /// showed for the press).
    fn launcher(&self, _action: orbiters_core::launcher::Action) -> bool {
        false
    }
    /// Blocking read-only request. Call only from a page job or image loader.
    fn vrchat_data(&self, _scope: controller::vrchat_data::Scope, _request: controller::vrchat_data::Request) -> controller::vrchat_data::Result {
        Err(tr("VRChat data is unavailable.").into())
    }
    /// Uploads the picture file at `path` as the VRChat picture of `id`, an avatar or world of the signed-in VRChat
    /// account. Its step and outcome come in the snapshot's `vrchat_login.upload` (under `request`, when not 0), the outcome
    /// as a notice too.
    fn vrchat_picture(&self, _scope: controller::vrchat_data::Scope, _id: String, _path: PathBuf, _request: u64) {}
    /// A VRChat groups request (`controller::groups`). Blocking: call on a thread of its own.
    fn groups(&self, _scope: controller::vrchat_data::Scope, _request: controller::groups::Request) -> controller::groups::Reply {
        controller::groups::Reply::Failed(controller::groups::Failure::NotHere)
    }
    /// Asks for the worker's log; [`Backend::worker_log`] has it once it arrived.
    fn request_worker_log(&self);
    fn worker_log(&self) -> Option<Vec<String>>;
    /// Shares pictures of a world on the Map explorer (the tray service sends them).
    fn upload_pictures(&self, world_id: String, world_name: String, paths: Vec<PathBuf>);
    /// Shares a session's reconstruction as a world's 3D preview.
    fn upload_preview(&self, world_id: String, world_name: String, session: PathBuf);
    /// Asks what this member added to the Map explorer; [`Backend::maps`] has it once it arrived.
    fn request_maps(&self);
    fn maps(&self) -> Option<MapsMine>;
    fn capture_share(&self, _request: controller::shares::Request) {}
    /// Stops a download the service runs: one asked for with [`Backend::capture_share`] by its id, else one of
    /// [`controller::downloads`].
    fn stop_download(&self, _id: &str) {}
    /// Share to … opened on a 3D capture not uploaded yet: the tray makes its upload files while friends are chosen.
    fn prepare_share(&self, _session: PathBuf) {}
    /// N4N0: a question, the Talk button, the panel, saved videos.
    fn n4n0(&self, command: N4n0Command);
    fn video_viewed(&self, _token: String, _id: String, _title: String) -> bool { false }
    /// Explorer points: the world notice's and the camera's share buttons' presses (controller/explorer.rs).
    fn explorer(&self, _command: controller::explorer::Command) {}
    /// The avatar gun: a press on the hit player's card (Allow, Not now, Undo).
    fn avatar_gun(&self, _command: controller::avatar_gun::Command) {}
    /// Public Avatars: Equip pressed (controller/public_avatars.rs).
    fn public_avatars(&self, _command: controller::public_avatars::Command) {}
    /// What the Orbiters team answered was read here (controller/feedback_news.rs).
    fn feedback_read(&self) {}
    /// Friend alerts: a Stop on the list, the band's cross or its being held back (controller/friend_watch.rs).
    fn friend_watch(&self, _command: controller::friend_watch::Command) {}
    fn automations(&self, _command: controller::automations::Command) {}
    fn osc_routes(&self, _command: controller::osc_routes::Command) {}
    /// Group photo announcements & "Want to play with you" notifications (controller/social_notice.rs).
    fn social_notice(&self, _command: crate::parts::social_notice::SocialNoticeCommand) {}
    /// VRChat's caches measured, or cleaned while VRChat is closed (Home, All tools: controller/vrchat_cache.rs).
    fn vrchat_cache(&self, _ask: controller::vrchat_cache::Ask) {}
    /// VRChat's status unfolded, or its Retry (`force`): read again unless fresh (controller/vrchat_service.rs).
    fn vrchat_status(&self, _force: bool) {}
    /// A footprint panel shows: the GPU is measured while this keeps coming (controller/n4n0.rs).
    fn watch_footprint(&self) {}
    /// The Translation page shows: the processes are measured every second while this keeps coming (controller/n4n0.rs).
    fn watch_translation(&self) {}
    /// The N4N0 page's Live view shows: a point a second while this keeps coming (controller/n4n0.rs, `perf::live`).
    fn watch_live(&self) {}
    /// A page that shows the graphs misses points of the last five minutes (it just opened): the next state carries them all.
    fn live_whole(&self) {}
    /// Quick clean: measured, cleaned at the second press, a capture kept (Home, All tools: controller/quick_clean.rs).
    fn quick_clean(&self, _ask: crate::parts::quick_clean::Ask) {}
    /// A surface shows Quick clean's sizes: they are measured again while this keeps coming (controller/quick_clean.rs).
    fn watch_quick_clean(&self) {}
    /// Home's "Import database" cards: look for the recorders, import one, close a finished card (controller/db_import.rs).
    fn db_import(&self, _ask: crate::parts::db_import::Ask) {}
    /// The other VRChat tools whose databases are kept up to date: look for them, put a copy back (controller/other_tools.rs).
    fn other_tools(&self, _ask: crate::parts::other_tools::Ask) {}
    /// Linking VRChat accounts: Yes, Not now, Don't ask again, Confirm, Unlink, Primary (controller/vrchat_link.rs).
    fn vrchat_link(&self, _ask: crate::parts::vrchat_link::Ask) {}
    /// VRChat's pictures moved to `destination` from `shown`, VRChat's folder as the surface showed it (controller/move_pictures.rs).
    fn move_pictures(&self, _shown: Option<std::path::PathBuf>, _destination: std::path::PathBuf) {}
    /// VRChat's picture folder looked at in the background, a surface having opened Move (controller/move_pictures.rs).
    fn look_pictures(&self) {}
    /// A page the account's features are on was opened: those Orbiters said no to are asked again now (controller/assistant_access.rs).
    fn features_page_opened(&self) {}
    /// All tools' Quit everything, confirmed: VRChat, then SteamVR (controller/quit_all.rs).
    fn quit_everything(&self, _selection: crate::parts::quit_all::Selection) {}
    fn install_video_cacher(&self) {}
    /// Cancels the quit under way while it still can be (the tile again, the headset's menu button).
    fn cancel_quit(&self) {}
    /// Social: an instances history asked for, or put away (controller/social.rs).
    fn social(&self, _command: controller::social::Command) {}
    /// The conversation shown in front of the person: its notifications make no sound (controller/notify_sounds.rs).
    fn social_looking(&self, _person: Option<String>) {}
    /// My devices: rename, approve, remove, start over (controller/devices.rs).
    fn devices(&self, _command: crate::devices::Command) {}
    /// VRChat's frames the overlay saw, for world performance statistics.
    fn frames(&self, chunk: crate::state::FrameChunk);
    /// VRChat's last second of frames, while a flow starts by them (`controller/senses.rs`).
    fn pace(&self, _second: Option<orbiters_n4n0_core::senses::Second>) {}
    /// The Automation page looks at what is measured, or shows N4N0 a pose: the answers are in `state.senses`.
    fn senses(&self, _ask: crate::senses_view::Ask) {}
    /// VRChat drew this frame (`overlay::frame_news`).
    fn frame_drawn(&self, _index: u32) {}
    /// Whether someone wears the headset (the overlay reads SteamVR's activity level).
    fn headset(&self, in_use: bool);
    /// What each of SteamVR's device indices is (the overlay reads it), for tracking smoothing's strengths.
    fn steamvr_devices(&self, _kinds: Vec<crate::tracking::DeviceKind>) {}
    /// The headset's and the controllers' models, for the error reports (the overlay reads them).
    fn vr_models(&self, _models: orbiters_core::diagnostics::vr_models::VrModels) {}
    /// How Fast walk carries the person now (the overlay decides it).
    fn walk_path(&self, _path: crate::state::WalkPath) {}
    fn walk_left(&self, _metres: Option<u16>) {}
    /// The avatar is worn in the headset, before VRChat runs: the windows let go of theirs (the overlay says it).
    fn avatar_in_vr(&self, _worn: bool, _face: crate::worn_face::FaceFrom) {}
    /// What VR settings asks of the space calibration and the space drag (the overlay does it).
    fn vr_space(&self, _ask: crate::vr_space::Ask) {}
    /// What the overlay says of them.
    fn vr_space_status(&self, _status: crate::vr_space::SpaceStatus) {}
    /// What the overlay concluded of the frames.
    fn booster_report(&self, _report: crate::booster::OverlayReport) {}
    /// A loop's last ten seconds (`perf`).
    fn perf_turns(&self, _turns: crate::perf::ProcessTurns) {}
    /// A loop's last second, while the N4N0 page's Live view shows (`perf::live`).
    fn perf_live(&self, _turns: crate::perf::live::LiveTurns) {}
    /// The Performance report: make it, send it, mute a hint (`perf`).
    fn perf(&self, _command: crate::perf::Command) {}
    /// What a surface asks of the FPS booster.
    fn booster(&self, _command: crate::booster::Command) {}
    /// Sets the walk boost's strength (0 to 1), saved and sent to the avatar's `N4N0/WalkBoost`.
    fn walk_boost(&self, strength: f32);
    /// Makes VRChat find the OSC service again (it sends avatar parameters only to services it found).
    fn osc_reconnect(&self);
    /// Updates: look now, restart into the downloaded one, or not after all.
    fn updates(&self, action: UpdateAction);
    /// Quits the whole app (the tray service and every window).
    fn quit(&self);
    /// "Restart N4N0": the whole app quits and starts again, its window on `page` (relaunch.rs). Nothing where there is no
    /// service to restart.
    fn restart(&self, _page: Option<String>) {}
    /// The window's GPU device was lost and this window process ends: the service opens a new window once it is gone
    /// (its page is kept by `window_rest::resume`). Nothing where there is no service.
    fn reopen_window(&self) {}
    /// The window ends to be made anew, see-through: the same.
    fn remake_window(&self) {}
    /// The service asked this window to come to the front.
    fn take_show(&self) -> bool {
        false
    }
    /// The window is behind VRChat (VRChat runs and the window does not have the focus): the service's news is drawn
    /// at most a few times a second.
    fn set_background(&self, _background: bool) {}
    /// Visibility & repaint gate for the desktop window (`crate::win_cover`).
    fn window_gate(&self) -> Option<Arc<crate::win_cover::Gate>> {
        None
    }
    /// This window should close (the app quits, or the service went away).
    fn should_close(&self) -> bool {
        false
    }
    /// The window's offer to close to the tray (`crate::window_rest`), or none any more.
    fn window_rest(&self, _offer: Option<crate::state::RestOffer>) {}
    /// The offer the VR band shows now (`None`: none).
    fn window_rest_shown(&self, _id: Option<u64>) {}
    /// Keep open, pressed in VR on the offer `id`.
    fn keep_window_open(&self, _id: u64) {}
    /// The shared 3D view: share, the view now, stop, an offer's answer, leave.
    fn shared_view(&self, _command: crate::ipc::SharedViewCommand) {}
}

pub type Ctl = Arc<dyn Backend>;

/// The tray service, over the link.
pub struct Remote(pub Arc<Client>);

impl Backend for Remote {
    fn member_request(&self, epoch: u64, request: crate::member::MemberRequest) -> Result<crate::member::MemberAnswer, String> {
        self.0.member_request(epoch, request)
    }
    fn shown(&self, epoch: u64, surface: Surface) {
        self.0.shown.set(epoch, surface);
    }
    fn shown_epoch(&self) -> u64 {
        self.0.shown.epoch()
    }
    fn camera_qr(&self, active: bool) { self.0.send(&ToService::CameraQr { active }); }
    fn camera_picture_take(&self) { self.0.send(&ToService::CameraPictureTake); }
    fn camera_links(&self, active: bool) { self.0.send(&ToService::CameraLinks { active }); }
    fn camera_link_open(&self, url: String) { self.0.send(&ToService::CameraLinkOpen { url }); }
    fn camera_picture_keep(&self, id: u64) { self.0.send(&ToService::CameraPictureKeep { id }); }
    fn window_rest(&self, offer: Option<crate::state::RestOffer>) { self.0.send(&ToService::WindowRest { offer }); }
    fn window_rest_shown(&self, id: Option<u64>) { self.0.send(&ToService::WindowRestShown { id }); }
    fn keep_window_open(&self, id: u64) { self.0.send(&ToService::KeepWindowOpen { id }); }
    fn shared_view(&self, command: crate::ipc::SharedViewCommand) { self.0.send(&ToService::SharedView { command, epoch: self.shown_epoch() }); }
    fn switch_demo_avatar(&self) { self.0.send(&ToService::SwitchDemoAvatar); }
    fn wear_avatar(&self, account: String, avatar: String) { self.0.send(&ToService::WearAvatar { account, avatar }); }
    fn world_favorites_read(&self) { self.0.send(&ToService::WorldFavoritesRead); }
    fn world_favorite(&self, account: &str, world: &str, group: Option<&str>, on: bool) {
        self.0.send(&ToService::WorldFavorite { account: account.into(), world: world.into(), group: group.map(str::to_owned), on });
    }
    fn show_window(&self) {
        self.0.send(&ToService::ShowWindow);
    }
    fn show_page(&self, page: &str) {
        self.0.send(&ToService::ShowPage { page: page.to_string() });
    }
    fn preview_notify_card(&self, cue: crate::controller::notify_sounds::Cue) {
        self.0.send(&ToService::PreviewNotifyCard { cue });
    }
    fn orbit_status(&self, status: crate::state::OrbitStatus) {
        self.0.send(&ToService::Orbit { status });
    }
    fn buddy(&self, word: crate::state::BuddyWord) {
        self.0.send(&ToService::Buddy { word });
    }
    fn orbit_allow(&self, needs: crate::state::OrbitNeeds) {
        self.0.send(&ToService::OrbitAllow { needs });
    }
    fn typed(&self, key: orbiters_n4n0_core::menu::KeyInput) {
        self.0.send(&ToService::Typed { key });
    }
    fn translate_status(&self, status: crate::state::TranslateStatus) {
        self.0.send(&ToService::TranslateStatus { status });
    }
    fn world_motion(&self, on: bool) {
        self.0.send(&ToService::WorldMotion { on });
    }
    fn usage(&self, steps: Vec<crate::usage::Step>) {
        self.0.send(&ToService::Usage { steps });
    }
    fn translate(&self, batch: orbiters_translate::provider::Batch) -> controller::translate::Answer {
        self.0.translate(batch)
    }
    fn take_locomotion(&self) -> Vec<(std::time::Instant, String, f32)> {
        self.0.take_locomotion()
    }
    fn vrchat_data(&self, scope: controller::vrchat_data::Scope, request: controller::vrchat_data::Request) -> controller::vrchat_data::Result {
        self.0.vrchat_data(scope, request)
    }
    fn groups(&self, scope: controller::vrchat_data::Scope, request: controller::groups::Request) -> controller::groups::Reply {
        self.0.groups(scope, request)
    }
    fn vrchat_picture(&self, scope: controller::vrchat_data::Scope, id: String, path: PathBuf, request: u64) {
        self.0.send(&ToService::VrchatPicture { scope, id, path, request });
    }
    fn view(&self) -> Arc<Snapshot> {
        self.0.snapshot()
    }

    fn take_notices(&self) -> Vec<Notice> {
        self.0.take_notices()
    }

    fn library_version(&self) -> u64 {
        self.0.library_version()
    }

    fn attach(&self, ctx: &egui::Context) {
        self.0.attach(ctx);
    }

    fn start_capture(&self) {
        self.0.send(&ToService::StartCapture { origin: crate::ipc::RecordingOrigin::OtherUi });
    }

    fn start_camera_recording(&self) {
        self.0.send(&ToService::StartCapture { origin: crate::ipc::RecordingOrigin::CameraOverlay });
    }
    fn video_indicator(&self, session: u64, shown_ns: u64) {
        self.0.send(&ToService::VideoIndicator { session, shown_ns });
    }
    fn start_video(&self, from_vr: bool, from_tools: bool) {
        self.0.send(&ToService::StartVideo { from_vr, from_tools });
    }
    fn stop_video(&self, session: u64) {
        self.0.send(&ToService::StopVideo { session });
    }
    fn view_video(&self, from_vr: bool) {
        self.0.send(&ToService::ViewVideo { from_vr });
    }

    fn stop_capture(&self) {
        self.0.send(&ToService::StopCapture);
    }

    fn pause_capture(&self, paused: bool) {
        self.0.send(&ToService::Pause { paused });
    }

    fn choose_vrchat(&self, pid: Option<u32>) {
        self.0.send(&ToService::ChooseVrchat { pid });
    }

    fn start_test_capture(&self) {
        self.0.send(&ToService::TestPattern);
    }

    fn scan(&self) {
        self.0.send(&ToService::Scan);
    }

    fn import_raw_capture(&self, dir: PathBuf) {
        self.0.send(&ToService::ImportRaw { dir });
    }

    fn patch_smoothing(&self, patch: serde_json::Value) { self.0.patch_smoothing(patch); }

    fn patch_settings(&self, patch: serde_json::Value) {
        self.0.send_edit(|id, s| {
            s.settings = s.settings.patched(&patch).0.into();
            ToService::EditSettings { id, patch }
        });
    }

    fn trash_session(&self, dir: PathBuf) {
        self.0.send(&ToService::Trash { dir });
    }

    fn clean_up(&self, trim: Vec<PathBuf>, delete: Vec<PathBuf>) {
        // Under way at once; the service's snapshots carry it on (and end it, a refusal too).
        self.0.send_edit(|edit, s| {
            s.cleanup.get_or_insert_with(Default::default).add(&trim, &delete);
            ToService::CleanUp { edit, trim, delete }
        });
    }

    fn reconstruct(&self, dir: PathBuf) {
        self.0.send(&ToService::Reconstruct { dir });
    }

    fn reconstruct_when(&self, dir: PathBuf, when: crate::state::MakeWhen) {
        self.0.send(&ToService::ReconstructWhen { dir, when });
    }

    fn reconstruct_on(&self, dir: PathBuf, device: Option<String>) {
        self.0.send(&ToService::ReconstructOn { dir, device });
    }

    fn stop_reconstruction(&self) {
        self.0.send(&ToService::StopReconstruction);
    }

    fn unqueue_reconstruction(&self, dir: PathBuf) {
        self.0.send(&ToService::Unqueue { dir });
    }

    fn send_to_mixer(&self, dir: PathBuf, title: String) {
        self.0.send(&ToService::SendToMixer { dir, title });
    }

    fn sign_in(&self) {
        // Finishing in the browser at once: the service asks Orbiters for the link, then opens it.
        self.0.send_edit(|edit, s| {
            s.account.state = AccountState::SigningIn;
            s.account.error = None;
            ToService::SignIn { edit }
        });
    }

    fn reopen_sign_in(&self) {
        self.0.send(&ToService::ReopenSignIn);
    }

    fn bridge_command(&self, command: crate::addon::shown::Command) {
        self.0.send(&ToService::Bridge { command });
    }

    fn cancel_sign_in(&self) {
        self.0.send(&ToService::CancelSignIn);
    }

    fn sign_out(&self) {
        self.0.send(&ToService::SignOut);
    }

    fn vrchat_login(&self, command: crate::controller::vrchat_login::Command) {
        self.0.send_edit(|edit, s| {
            s.vrchat_login.busy = true;
            s.vrchat_login.error = None;
            ToService::VrchatLogin { edit, command }
        });
    }

    fn launcher(&self, action: orbiters_core::launcher::Action) -> bool {
        crate::launching::pressed(&action);
        self.0.try_send(&ToService::Launcher { action })
    }

    fn request_worker_log(&self) {
        self.0.send(&ToService::WorkerLog);
    }

    fn worker_log(&self) -> Option<Vec<String>> {
        self.0.worker_log()
    }

    fn upload_pictures(&self, world_id: String, world_name: String, paths: Vec<PathBuf>) {
        self.0.send(&ToService::UploadPictures { world_id, world_name, paths, epoch: self.shown_epoch() });
    }

    fn upload_preview(&self, world_id: String, world_name: String, session: PathBuf) {
        self.0.send(&ToService::UploadPreview { world_id, world_name, session, epoch: self.shown_epoch() });
    }

    fn request_maps(&self) {
        self.0.send(&ToService::Maps);
    }

    fn maps(&self) -> Option<MapsMine> {
        self.0.maps()
    }

    fn capture_share(&self, request: controller::shares::Request) {
        self.0.send(&ToService::CaptureShare { request: Box::new(request), epoch: self.shown_epoch() });
    }

    fn stop_download(&self, id: &str) {
        self.0.send(&ToService::StopDownload { id: id.into() });
    }

    fn prepare_share(&self, session: PathBuf) {
        self.0.send(&ToService::PrepareShare { session });
    }

    fn frames(&self, chunk: crate::state::FrameChunk) {
        self.0.send(&ToService::Frames { chunk });
    }

    fn pace(&self, second: Option<orbiters_n4n0_core::senses::Second>) {
        self.0.send(&ToService::Pace { second });
    }

    fn senses(&self, ask: crate::senses_view::Ask) {
        self.0.send(&ToService::Senses { ask });
    }

    fn frame_drawn(&self, index: u32) {
        self.0.send(&ToService::FrameDrawn { index });
    }

    fn headset(&self, in_use: bool) {
        self.0.send(&ToService::Headset { in_use });
    }

    fn steamvr_devices(&self, kinds: Vec<crate::tracking::DeviceKind>) {
        self.0.send(&ToService::SteamVrDevices { kinds });
    }

    fn vr_models(&self, models: orbiters_core::diagnostics::vr_models::VrModels) {
        self.0.send(&ToService::VrModels { models });
    }

    fn vr_space(&self, ask: crate::vr_space::Ask) {
        self.0.send(&ToService::VrSpaceAsk { ask });
    }
    fn vr_space_status(&self, status: crate::vr_space::SpaceStatus) {
        self.0.send(&ToService::VrSpace { status });
    }
    fn walk_path(&self, path: crate::state::WalkPath) {
        self.0.send(&ToService::WalkPath { path });
    }
    fn walk_left(&self, metres: Option<u16>) {
        self.0.send(&ToService::WalkLeft { metres });
    }
    fn avatar_in_vr(&self, worn: bool, face: crate::worn_face::FaceFrom) {
        self.0.send(&ToService::AvatarInVr { worn, face });
    }

    fn booster_report(&self, report: crate::booster::OverlayReport) {
        self.0.send(&ToService::BoosterReport { report: Box::new(report) });
    }

    fn perf_turns(&self, turns: crate::perf::ProcessTurns) {
        self.0.send(&ToService::PerfTurns { turns: Box::new(turns) });
    }

    fn perf_live(&self, turns: crate::perf::live::LiveTurns) {
        self.0.send(&ToService::PerfLive { turns });
    }

    fn perf(&self, command: crate::perf::Command) {
        self.0.send(&ToService::PerfReport { command });
    }

    fn booster(&self, command: crate::booster::Command) {
        self.0.send(&ToService::Booster { command });
    }

    fn walk_boost(&self, strength: f32) {
        self.0.send(&ToService::WalkBoost { strength });
    }

    fn osc_reconnect(&self) {
        self.0.send(&ToService::OscReconnect);
    }

    fn n4n0(&self, command: N4n0Command) {
        self.0.send(&ToService::N4n0 { command: self.0.shown.stamp(command, self.shown_epoch()) });
    }

    fn video_viewed(&self, token: String, id: String, title: String) -> bool {
        self.0.try_send(&ToService::VideoViewed { token, id, title })
    }

    fn explorer(&self, command: controller::explorer::Command) {
        self.0.send(&ToService::Explorer { command, epoch: self.shown_epoch() });
    }
    fn avatar_gun(&self, command: controller::avatar_gun::Command) {
        self.0.send(&ToService::AvatarGun { command });
    }
    fn public_avatars(&self, command: controller::public_avatars::Command) {
        self.0.send(&ToService::PublicAvatars { command });
    }
    fn feedback_read(&self) {
        self.0.send(&ToService::FeedbackRead);
    }
    fn friend_watch(&self, command: controller::friend_watch::Command) {
        self.0.send(&ToService::FriendWatch { command });
    }
    fn automations(&self, command: controller::automations::Command) {
        self.0.send(&ToService::Automations { command });
    }
    fn osc_routes(&self, command: controller::osc_routes::Command) {
        self.0.send(&ToService::OscRoutes { command });
    }
    fn social_notice(&self, command: crate::parts::social_notice::SocialNoticeCommand) {
        self.0.send(&ToService::SocialNotice { command });
    }
    fn vrchat_cache(&self, ask: controller::vrchat_cache::Ask) {
        self.0.send(&ToService::VrchatCache { ask });
    }
    fn vrchat_status(&self, force: bool) {
        self.0.send(&ToService::VrchatStatus { force });
    }
    fn watch_footprint(&self) {
        self.0.send(&ToService::WatchFootprint);
    }
    fn watch_translation(&self) {
        self.0.send(&ToService::WatchTranslation);
    }
    fn watch_live(&self) {
        self.0.send(&ToService::WatchLive);
    }
    fn live_whole(&self) {
        self.0.send(&ToService::LiveWhole);
    }
    fn quick_clean(&self, ask: crate::parts::quick_clean::Ask) {
        self.0.send(&ToService::QuickClean { ask });
    }
    fn watch_quick_clean(&self) {
        self.0.send(&ToService::WatchQuickClean);
    }
    fn db_import(&self, ask: crate::parts::db_import::Ask) {
        self.0.send(&ToService::DbImport { ask });
    }
    fn other_tools(&self, ask: crate::parts::other_tools::Ask) {
        self.0.send(&ToService::OtherTools { ask });
    }
    fn vrchat_link(&self, ask: crate::parts::vrchat_link::Ask) {
        self.0.send(&ToService::VrchatLink { ask });
    }
    fn move_pictures(&self, shown: Option<std::path::PathBuf>, destination: std::path::PathBuf) {
        self.0.send(&ToService::MovePictures { destination, shown });
    }
    fn look_pictures(&self) {
        self.0.send(&ToService::LookPictures);
    }
    fn features_page_opened(&self) {
        self.0.send(&ToService::FeaturesPageOpened);
    }
    fn quit_everything(&self, selection: crate::parts::quit_all::Selection) {
        self.0.send(&ToService::QuitEverything(selection));
    }
    fn install_video_cacher(&self) {
        self.0.send(&ToService::InstallVideoCacher);
    }
    fn cancel_quit(&self) {
        self.0.send(&ToService::CancelQuit);
    }
    fn social(&self, command: controller::social::Command) {
        self.0.send(&ToService::Social { command });
    }
    fn social_looking(&self, person: Option<String>) {
        self.0.send(&ToService::SocialLooking { person });
    }
    fn devices(&self, command: crate::devices::Command) {
        self.0.send(&ToService::Devices { command });
    }

    fn updates(&self, action: UpdateAction) {
        self.0.send(&ToService::Updates { action });
    }

    fn quit(&self) {
        self.0.send(&ToService::Quit);
    }

    fn restart(&self, page: Option<String>) {
        self.0.send(&ToService::Restart { page });
    }

    fn reopen_window(&self) {
        self.0.send(&ToService::ReopenWindow);
    }

    fn remake_window(&self) {
        self.0.send(&ToService::RemakeWindow);
    }

    fn take_show(&self) -> bool {
        self.0.take_show()
    }
    fn take_show_page(&self) -> Option<String> {
        self.0.take_show_page()
    }

    fn set_background(&self, background: bool) {
        self.0.set_background(background);
    }

    fn window_gate(&self) -> Option<Arc<crate::win_cover::Gate>> {
        Some(self.0.gate())
    }

    fn should_close(&self) -> bool {
        self.0.should_close()
    }
}

/// A controller in this process.
pub struct Local {
    ctl: controller::Shared,
    log: Mutex<Option<Vec<String>>>,
    shown: Shown,
}

impl Local {
    pub fn new(ctl: controller::Shared) -> Self {
        Self { ctl, log: Mutex::new(None), shown: Shown::default() }
    }

    fn report(&self, r: anyhow::Result<()>) {
        if let Err(e) = r {
            self.ctl.notify(NoticeKind::Error, e.to_string());
        }
    }
}

impl Backend for Local {
    fn member_request(&self, epoch: u64, request: crate::member::MemberRequest) -> Result<crate::member::MemberAnswer, String> {
        self.ctl.member_request(epoch, request)
    }
    fn shown(&self, epoch: u64, surface: Surface) {
        self.shown.set(epoch, surface);
    }
    /// (Before anything was drawn, a test's or a screenshot's own asking is for whoever is signed in.)
    fn shown_epoch(&self) -> u64 {
        match self.shown.epoch() {
            0 => self.ctl.identity_epoch(),
            epoch => epoch,
        }
    }
    fn camera_qr(&self, active: bool) { self.ctl.camera_qr(active); }
    fn camera_picture_take(&self) { self.ctl.camera_picture_take(); }
    fn camera_links(&self, active: bool) { self.ctl.camera_links(active); }
    fn camera_picture_keep(&self, id: u64) { self.ctl.camera_picture_keep(id); }
    fn camera_link_open(&self, url: String) {
        self.ctl.camera_link_open(&url);
    }
    fn window_rest(&self, offer: Option<crate::state::RestOffer>) { self.ctl.window_rest(offer); }
    fn window_rest_shown(&self, id: Option<u64>) { self.ctl.window_rest_shown(id); }
    fn keep_window_open(&self, id: u64) { self.ctl.keep_window_open(id); }
    fn shared_view(&self, command: crate::ipc::SharedViewCommand) { self.ctl.shared_view(command, self.shown_epoch()); }
    fn translate_status(&self, status: crate::state::TranslateStatus) { self.ctl.set_translate_status(status); }
    fn world_motion(&self, on: bool) { self.ctl.set_world_motion(on); }
    fn translate(&self, batch: orbiters_translate::provider::Batch) -> controller::translate::Answer { self.ctl.translate_remote(&batch, false) }
    fn switch_demo_avatar(&self) { self.ctl.switch_demo_avatar(); }
    fn wear_avatar(&self, account: String, avatar: String) { self.ctl.wear_avatar(account, avatar); }
    fn world_favorites_read(&self) { self.ctl.world_favorites_read(); }
    fn world_favorite(&self, account: &str, world: &str, group: Option<&str>, on: bool) { self.ctl.world_favorite(account.into(), world.into(), group.map(str::to_owned), on); }
    fn vrchat_data(&self, scope: controller::vrchat_data::Scope, request: controller::vrchat_data::Request) -> controller::vrchat_data::Result {
        self.ctl.vrchat_data(scope, request)
    }
    fn groups(&self, scope: controller::vrchat_data::Scope, request: controller::groups::Request) -> controller::groups::Reply {
        self.ctl.groups(controller::groups::LOCAL_LINK, scope, request)
    }
    fn vrchat_picture(&self, scope: controller::vrchat_data::Scope, id: String, path: PathBuf, request: u64) {
        self.ctl.vrchat_picture(scope, id, path, request);
    }
    fn view(&self) -> Arc<Snapshot> {
        self.ctl.view()
    }

    fn take_notices(&self) -> Vec<Notice> {
        self.ctl.take_notices()
    }

    fn library_version(&self) -> u64 {
        self.ctl.library_version()
    }

    fn attach(&self, ctx: &egui::Context) {
        self.ctl.attach(ctx);
    }

    fn start_capture(&self) {
        self.report(self.ctl.start_capture_from(crate::ipc::RecordingOrigin::OtherUi));
    }

    fn start_camera_recording(&self) {
        self.report(self.ctl.start_capture_from(crate::ipc::RecordingOrigin::CameraOverlay));
    }
    fn video_indicator(&self, session: u64, shown_ns: u64) {
        self.ctl.video_indicator(session, shown_ns);
    }
    fn start_video(&self, from_vr: bool, from_tools: bool) {
        self.ctl.start_video_recording(from_vr, from_tools);
    }
    fn stop_video(&self, session: u64) {
        self.ctl.stop_video_session(session);
    }
    fn view_video(&self, from_vr: bool) {
        self.ctl.start_view_video(from_vr);
    }

    fn stop_capture(&self) {
        self.report(self.ctl.stop_capture(crate::controller::StopOf::Person));
    }

    fn pause_capture(&self, paused: bool) {
        self.report(self.ctl.pause_capture(paused));
    }

    fn choose_vrchat(&self, pid: Option<u32>) {
        self.report(self.ctl.choose_vrchat(pid));
    }

    fn start_test_capture(&self) {
        self.report(self.ctl.start_test_capture());
    }

    fn scan(&self) {
        self.report(self.ctl.take_scan());
    }

    fn import_raw_capture(&self, dir: PathBuf) {
        self.report(self.ctl.import_raw_capture(dir));
    }

    fn patch_settings(&self, patch: serde_json::Value) {
        self.ctl.patch_settings(&patch);
    }

    fn trash_session(&self, dir: PathBuf) {
        let r = self.ctl.trash_session(&dir);
        if r.is_ok() {
            self.ctl.notify(NoticeKind::Success, tr!("Session moved to the {bin}.", bin = tr(crate::words::BIN)));
        }
        self.report(r);
    }

    fn clean_up(&self, trim: Vec<PathBuf>, delete: Vec<PathBuf>) {
        self.report(self.ctl.clean_up(trim, delete));
    }

    fn reconstruct(&self, dir: PathBuf) {
        self.report(self.ctl.reconstruct(dir));
    }

    fn reconstruct_when(&self, dir: PathBuf, when: crate::state::MakeWhen) {
        self.report(self.ctl.reconstruct_when(dir, when));
    }

    fn reconstruct_on(&self, dir: PathBuf, device: Option<String>) {
        self.report(self.ctl.reconstruct_on(dir, device));
    }

    fn stop_reconstruction(&self) {
        self.ctl.stop_reconstruction();
    }

    fn unqueue_reconstruction(&self, dir: PathBuf) {
        self.ctl.unqueue_reconstruction(&dir);
    }

    fn send_to_mixer(&self, dir: PathBuf, title: String) {
        self.report(self.ctl.send_to_mixer(dir, title));
    }

    fn sign_in(&self) {
        let ctl = self.ctl.clone();
        orbiters_core::threads::start("sign-in", move || {
            if let Err(e) = ctl.sign_in() {
                ctl.notify(crate::controller::NoticeKind::Error, tr!("Could not start the sign-in: {error}", error = e));
            }
        });
    }

    fn reopen_sign_in(&self) {
        self.report(self.ctl.reopen_sign_in());
    }

    fn bridge_command(&self, command: crate::addon::shown::Command) {
        self.ctl.bridge_command(command);
    }

    fn cancel_sign_in(&self) {
        self.ctl.cancel_sign_in();
    }

    fn sign_out(&self) {
        self.report(self.ctl.sign_out());
    }

    fn vrchat_login(&self, command: crate::controller::vrchat_login::Command) {
        self.ctl.vrchat_command(command);
    }

    fn launcher(&self, action: orbiters_core::launcher::Action) -> bool {
        crate::launching::pressed(&action);
        self.ctl.launcher_action(action, true);
        true
    }

    fn request_worker_log(&self) {
        *self.log.locked() = Some(self.ctl.worker_log());
    }

    fn worker_log(&self) -> Option<Vec<String>> {
        self.log.locked().clone()
    }

    fn upload_pictures(&self, world_id: String, world_name: String, paths: Vec<PathBuf>) {
        self.report(self.ctl.upload_pictures(world_id, world_name, paths, self.shown_epoch()));
    }

    fn upload_preview(&self, world_id: String, world_name: String, session: PathBuf) {
        self.report(self.ctl.upload_preview(world_id, world_name, session, self.shown_epoch()));
    }

    fn request_maps(&self) {
        self.ctl.refresh_maps();
    }

    fn maps(&self) -> Option<MapsMine> {
        self.ctl.maps()
    }

    fn capture_share(&self, request: controller::shares::Request) {
        self.ctl.capture_share(request, self.shown_epoch());
    }

    fn stop_download(&self, id: &str) {
        controller::shares::stop(id);
    }

    fn prepare_share(&self, session: PathBuf) {
        self.ctl.prepare_share(session);
    }

    fn frames(&self, chunk: crate::state::FrameChunk) {
        self.ctl.frames(chunk);
    }

    fn pace(&self, second: Option<orbiters_n4n0_core::senses::Second>) {
        self.ctl.pace(second);
    }

    fn senses(&self, ask: crate::senses_view::Ask) {
        self.ctl.senses_ask(ask);
    }

    fn frame_drawn(&self, index: u32) {
        self.ctl.frame_drawn(index);
    }

    fn perf_turns(&self, turns: crate::perf::ProcessTurns) {
        crate::perf::keeper().locked().turns(turns);
    }

    fn perf_live(&self, turns: crate::perf::live::LiveTurns) {
        self.ctl.live_turns(turns);
    }

    fn perf(&self, command: crate::perf::Command) {
        self.ctl.perf(command);
    }

    fn headset(&self, in_use: bool) {
        self.ctl.set_headset(Some(in_use));
    }

    fn walk_boost(&self, strength: f32) {
        self.ctl.set_walk_boost(strength, false);
    }

    fn osc_reconnect(&self) {
        self.ctl.osc_rediscover();
    }

    fn n4n0(&self, command: N4n0Command) {
        self.ctl.n4n0_command(self.shown.stamp(command, self.shown_epoch()));
    }

    fn video_viewed(&self, token: String, id: String, title: String) -> bool {
        self.ctl.video_viewed(token, id, title);
        true
    }

    fn explorer(&self, command: controller::explorer::Command) {
        self.ctl.explorer_command(command, self.shown_epoch());
    }

    fn vrchat_cache(&self, ask: controller::vrchat_cache::Ask) {
        self.ctl.vrchat_cache(ask);
    }
    fn vrchat_status(&self, force: bool) {
        self.ctl.vrchat_status_refresh(force);
    }
    fn watch_footprint(&self) {
        self.ctl.watch_footprint();
    }
    fn watch_live(&self) {
        self.ctl.watch_live();
    }
    fn live_whole(&self) {
        self.ctl.live_whole();
    }
    fn watch_translation(&self) {
        self.ctl.watch_translation();
    }
    fn quick_clean(&self, ask: crate::parts::quick_clean::Ask) {
        self.ctl.quick_clean(ask);
    }
    fn watch_quick_clean(&self) {
        self.ctl.watch_quick_clean();
    }
    fn db_import(&self, ask: crate::parts::db_import::Ask) {
        self.ctl.db_import(ask);
    }
    fn other_tools(&self, ask: crate::parts::other_tools::Ask) {
        self.ctl.other_tools(ask);
    }
    fn vrchat_link(&self, ask: crate::parts::vrchat_link::Ask) {
        self.ctl.vrchat_link(ask);
    }
    fn move_pictures(&self, shown: Option<std::path::PathBuf>, destination: std::path::PathBuf) {
        self.ctl.move_pictures(shown, destination);
    }
    fn look_pictures(&self) {
        self.ctl.look_pictures();
    }
    fn features_page_opened(&self) {
        self.ctl.features_page_opened();
    }
    fn quit_everything(&self, selection: crate::parts::quit_all::Selection) {
        self.ctl.quit_everything(selection);
    }
    fn install_video_cacher(&self) {
        self.ctl.install_video_cacher();
    }
    fn cancel_quit(&self) {
        self.ctl.cancel_quit();
    }
    fn feedback_read(&self) {
        self.ctl.feedback_ask();
    }
    fn friend_watch(&self, command: controller::friend_watch::Command) {
        self.ctl.friend_watch_command(command);
    }
    fn automations(&self, command: controller::automations::Command) {
        self.ctl.automations_command(command);
    }
    fn osc_routes(&self, command: controller::osc_routes::Command) {
        self.ctl.osc_routes_command(command);
    }
    fn social_notice(&self, command: crate::parts::social_notice::SocialNoticeCommand) {
        self.ctl.social_notice_command(command);
    }

    fn social(&self, command: controller::social::Command) {
        self.ctl.social_command(command);
    }

    fn social_looking(&self, person: Option<String>) {
        self.ctl.social_looking(person);
    }

    fn devices(&self, command: crate::devices::Command) {
        self.ctl.devices_command(command);
    }

    fn avatar_gun(&self, command: controller::avatar_gun::Command) {
        self.ctl.avatar_gun_command(command);
    }

    fn public_avatars(&self, command: controller::public_avatars::Command) {
        self.ctl.public_avatars_command(command);
    }

    fn updates(&self, action: UpdateAction) {
        self.ctl.update_action(action);
    }

    fn quit(&self) {
        self.ctl.shutdown();
    }
}

#[cfg(test)]
mod shown_tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// The identity of pictures painted on other threads: a new one's once they had the time to be painted again.
    #[test]
    fn pictures_are_a_new_identitys_a_moment_after_it_is_one() {
        let mut s = Settling::default();
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        assert_eq!((s.turn(3, at(0)), s.turn(3, at(200)), s.turn(3, at(301))), (0, 0, 3));
        assert_eq!((s.turn(4, at(400)), s.turn(4, at(600))), (3, 3), "a press now was on the last one's picture");
        assert_eq!((s.turn(5, at(650)), s.turn(5, at(800)), s.turn(5, at(960))), (3, 3, 5), "another meanwhile starts its own moment");
        assert_eq!(s.turn(5, at(2000)), 5);
    }

    /// What a process sends for the person carries what it shows, and what a surface stamped itself stays.
    #[test]
    fn what_is_sent_carries_what_is_shown() {
        let shown = Shown::default();
        shown.set(7, Surface::Overlay);
        let sent = shown.stamp(N4n0Command::AnswerCall { call: Some(3), stamp: None }, shown.epoch());
        assert!(matches!(sent, N4n0Command::AnswerCall { call: Some(3), stamp: Some(Stamp { epoch: 7, question: None, surface: Surface::Overlay, .. }) }), "{sent:?}");
        let own = Stamp { epoch: 3, question: Some(2), surface: Surface::Window, seq: 1 };
        assert_eq!(shown.stamp(N4n0Command::AskAnswer { yes: true, stamp: Some(own) }, 7), N4n0Command::AskAnswer { yes: true, stamp: Some(own) });
        assert_eq!(shown.stamp(N4n0Command::TakeBack, 7), N4n0Command::TakeBack);
    }
}
