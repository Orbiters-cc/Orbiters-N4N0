//! The real [`Game`] of the main session: the VRChat the app follows, as the app says it ([`Host`]), VRChat's own log and
//! window, and OSC to its input port.

use super::capture;
use super::game::{Failure, Find, Game, GameWindow, LaunchPlan, OscArg, PictureFiles, Seen, Shot, WorldPage};
use super::input::Input;
use super::win;
use crate::addon::host::{CaptureId, Host, LoanAsk, OscTarget, OwnedGame, Refusal, StartAsk, State, VrchatRefusal, WorldQuery};
use orbiters_core::maps::{Spotlight, WorldList};
use orbiters_core::settings::{Photo3dLength, PictureMode};
use orbiters_core::vrchat_head::{complete_args, read_head};
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// How far into VRChat's log its command line is, at most.
const LOG_HEAD: usize = 256 * 1024;
/// VRChat's camera over OSC: where it stands, and whether it is open.
pub(super) const POSE: &str = "/usercamera/Pose";

pub struct RealGame {
    pub(super) host: Arc<dyn Host>,
    pub(super) exe: PathBuf,
    /// Where OSC to the game is sent from.
    sender: Mutex<Option<UdpSocket>>,
    /// The log last looked at for its command line, and what it said.
    desktop_mode: Mutex<(Option<PathBuf>, Option<bool>)>,
    /// The recording the bridge's last picture started: its automatic stop stops that one, never the person's own
    /// recording begun since (verify2-controller).
    picture: Mutex<Option<u64>>,
}

/// The app is closing.
pub(super) fn closing() -> Failure {
    Failure::new("app_closing", "Orbiters - N4N0 is closing.", "Stop here.") // i18n: not shown
}

/// What the app refuses whatever was asked, as the agent reads it; `None` for what depends on the call.
pub(super) fn common_failure(refusal: &Refusal) -> Option<Failure> {
    match refusal {
        Refusal::Closing => Some(closing()),
        Refusal::NotAuthorised => Some(Failure::new(
            "bridge_closed",
            "The bridge is off in Orbiters - N4N0, or Orbiters no longer says this account has it.", // i18n: not shown (an AI client reads it in the tool's answer)
            "Wait 30 s, then call get_state: the bridge opens again by itself when it can.", // i18n: not shown (an AI client reads it in the tool's answer)
        )),
        _ => None,
    }
}

impl RealGame {
    pub fn new(host: Arc<dyn Host>, exe: PathBuf) -> Self {
        Self { host, exe, sender: Mutex::new(None), desktop_mode: Mutex::new((None, None)), picture: Mutex::new(None) }
    }

    /// Whether the game runs without VR, from the arguments VRChat's log starts with (`Arg: --no-vr`, `VR Disabled`).
    fn desktop_mode(&self, log: Option<&PathBuf>) -> Option<bool> {
        let log = log?;
        let mut known = self.desktop_mode.lock().unwrap();
        if known.0.as_ref() == Some(log) && known.1.is_some() {
            return known.1;
        }
        let head = read_head(log, LOG_HEAD);
        let said = desktop_mode_in(&head);
        *known = (Some(log.clone()), said);
        said
    }

    /// Sends to the game's OSC input, where the app says it is.
    fn send_osc_all(&self, address: &str, args: Vec<rosc::OscType>) -> Result<(), Failure> {
        let failed = |e: String| {
            Failure::new(
                "osc_failed",
                format!("OSC to VRChat failed: {e}"), // i18n: not shown (the agent reads it, in English)
                "Check get_state's osc_answers: OSC must be on in VRChat's Action Menu (r), Options, OSC.", // i18n: not shown (the agent reads it)
            )
        };
        let to = match self.host.state().osc {
            OscTarget::Off => return Err(Failure::new("osc_off", "OSC is off in Orbiters - N4N0.", "Tell the person to turn it on in its Settings.")), // i18n: not shown (the agent reads it)
            OscTarget::NotFound => return Err(failed("VRChat was not found on the network yet".into())), // i18n: not shown (the agent reads it, in English)
            OscTarget::At(to) => to,
        };
        let packet = rosc::OscPacket::Message(rosc::OscMessage { addr: address.to_string(), args });
        let bytes = rosc::encoder::encode(&packet).map_err(|e| failed(e.to_string()))?;
        let mut sender = self.sender.lock().unwrap();
        if sender.is_none() {
            // Its game is on this computer: nothing is bound beyond it.
            *sender = Some(UdpSocket::bind(("127.0.0.1", 0)).map_err(|e| failed(e.to_string()))?);
        }
        sender.as_ref().expect("bound above").send_to(&bytes, to).map(drop).map_err(|e| failed(e.to_string()))
    }

    /// The capture a session folder is, for the app.
    pub(super) fn capture_of(&self, session: &Path) -> Option<CaptureId> {
        CaptureId::of(session, &self.host.state().captures)
    }
}

/// What VRChat's log says of VR: `None` until it listed its arguments.
fn desktop_mode_in(head: &str) -> Option<bool> {
    if head.lines().any(|l| l.ends_with("Arg: --no-vr") || l.ends_with("VR Disabled")) {
        return Some(true);
    }
    head.lines()
        .any(|l| l.contains("Launching with args:"))
        .then_some(false)
        .filter(|_| head.lines().any(|l| l.contains("VR Enabled") || l.contains("Starting VR")))
}

/// What the app refused of VRChat's API as the agent reads it.
pub(super) fn api_failure(refusal: Refusal, doing: &str) -> Failure {
    if let Some(failure) = common_failure(&refusal) {
        return failure;
    }
    let vrchat = match refusal {
        Refusal::Vrchat(vrchat) => vrchat,
        other => VrchatRefusal::Other(format!("{other:?}")),
    };
    match vrchat {
        VrchatRefusal::RateLimited(wait) => {
            let seconds = wait.as_secs().max(1);
            Failure::new("rate_limited", format!("VRChat's API asks to wait: {doing} was not done."), format!("Try again in {seconds} s, and ask less often.")) // i18n: not shown
                .retry_after(seconds)
        }
        VrchatRefusal::SignedOut => Failure::new(
            "vrchat_not_signed_in",
            "VRChat's session here is not signed in, or it expired.", // i18n: not shown
            "Tell the person to sign in to VRChat in Orbiters - N4N0's Settings.", // i18n: not shown
        ),
        VrchatRefusal::NotFound => Failure::new(
            "world_not_found",
            format!("VRChat does not know this: {doing} was not done."), // i18n: not shown
            "Check the id with find_worlds, or go on with the next world.", // i18n: not shown
        ),
        VrchatRefusal::Unavailable => Failure::new("vrchat_unavailable", "VRChat's API could not be reached.", "Try again in a minute.").retry_after(60), // i18n: not shown
        VrchatRefusal::Refused(status, said) => {
            Failure::new("vrchat_refused", format!("VRChat refused ({status}): {said}"), "Go on with the next world. If it happens for all, tell the person.") // i18n: not shown
        }
        VrchatRefusal::Other(error) => Failure::new("vrchat_api_error", format!("{doing} failed: {error}"), "Try again later, or go on with the next world."), // i18n: not shown
    }
}

/// What the app says of itself that every game's view has.
pub(super) fn seen_of(state: &State) -> Seen {
    Seen {
        vrchat_user: state.vrchat_user.clone(),
        reconstruction: state.reconstruction.clone(),
        queue: state.queue.clone(),
        queue_waits_for: state.queue_waits_for.clone(),
        steamvr: state.steamvr,
        ..Default::default()
    }
}

impl Game for RealGame {
    fn identity(&self, pid: u32) -> super::game::Identity {
        orbiters_booster::vrchat::identity(pid)
    }

    fn launch_args(&self, pid: u32) -> Option<Vec<String>> {
        // The pid and the log from one view of the app's: the log of that process, never another's.
        let followed = self.host.state().followed;
        if followed.pid != Some(pid) {
            return None;
        }
        complete_args(&read_head(&followed.log?, LOG_HEAD))
    }

    fn seen(&self) -> Seen {
        let state = self.host.state();
        let base = seen_of(&state);
        let f = state.followed;
        Seen {
            // Arrival is proven only where it must be (a Mac's own game).
            arrival: None,
            running: f.running,
            pid: f.pid,
            log_found: f.log_found,
            world_id: f.world_id,
            world_name: f.world_name,
            instance: f.instance,
            in_world: f.in_world,
            local_player: f.local_player,
            avatar_name: f.avatar_name,
            others: f.others,
            desktop_mode: if f.running { self.desktop_mode(f.log.as_ref()) } else { None },
            osc_found: state.osc_found,
            camera_pose_known: state.camera_pose_known,
            speed: f.speed,
            capture: state.capture,
            session_account: None,
            needs_sign_in: false,
            renderer_lost: false,
            start_failed: None,
            ..base
        }
    }

    fn camera_open(&self) -> Option<bool> {
        self.host.camera_open()
    }

    fn capture_kit(&self) -> Option<bool> {
        self.host.capture_kit()
    }

    fn create_private_instance(&self, world: &str, region: &str) -> Result<String, Failure> {
        self.host.create_private_instance(world, region).map_err(|e| api_failure(e, "making the instance")) // i18n: not shown
    }

    fn find_worlds(&self, find: &Find, page: usize) -> Result<WorldPage, Failure> {
        let query = match find {
            Find::Visited => WorldQuery::Visited,
            Find::Search(query) => WorldQuery::List(WorldList::Search(query.clone())),
            Find::Favorites => WorldQuery::List(WorldList::Favorites),
            Find::Popular => WorldQuery::List(WorldList::Popular),
            Find::Active => WorldQuery::List(WorldList::Active),
            Find::Trending => WorldQuery::List(WorldList::Trending),
            Find::SpotlightPc => WorldQuery::List(WorldList::Spotlight(Spotlight::Pc)),
            Find::SpotlightCrossPlatform => WorldQuery::List(WorldList::Spotlight(Spotlight::CrossPlatform)),
            Find::Row(row) => WorldQuery::List(WorldList::Row(*row)),
            Find::FavoriteGroup(group) => WorldQuery::List(WorldList::FavoriteGroup(group.clone())),
        };
        self.host.worlds(&query, page).map_err(|e| api_failure(e, "finding worlds")) // i18n: not shown
    }

    fn launch(&self, plan: &LaunchPlan) -> Result<(), Failure> {
        // Beside the bridge's side sessions, Steam would start nothing (a game runs once there): VRChat's own launcher, with
        // the default profile named so that a running VRChat is never handed the link instead.
        let sides_run = self.host.state().owned.iter().any(|g| g.pid.is_some());
        let profile = plan.profile.unwrap_or(0);
        // Claimed like Home's starts: never a second VRChat on a profile one is starting on.
        let lease = self.host.reserve_start(StartAsk::Main { profile, vr: plan.vr }).map_err(|refusal| {
            common_failure(&refusal).unwrap_or_else(|| Failure::new("vrchat_starting", "A VRChat is starting on this profile already (from Orbiters' Home).", "Wait a minute, then call get_state.")) // i18n: not shown (an AI client reads it in the tool's answer)
        })?;
        let started = if sides_run {
            let plan = LaunchPlan { profile: Some(profile), ..plan.clone() };
            win::start_vrchat_beside(&plan.args())
        } else {
            win::start_vrchat(&plan.args())
        };
        if started.is_err() {
            self.host.abandon_start(lease);
        }
        started
    }

    fn window(&self, pid: u32) -> Option<GameWindow> {
        win::window_of(pid, None)
    }

    fn is_foreground(&self, window: &GameWindow) -> bool {
        win::is_foreground(window.handle)
    }

    fn bring_forward(&self, window: &GameWindow) {
        win::bring_forward(window.handle);
    }

    fn resize(&self, window: &GameWindow, width: u32, height: u32) {
        win::resize_client(window.handle, width, height);
    }

    fn close(&self, window: &GameWindow) -> Result<(), Failure> {
        win::close_window(window.handle)
    }

    fn capture(&self, window: &GameWindow, max_width: u32) -> Result<Shot, Failure> {
        capture::shot_in_child(&self.exe, window.handle, max_width)
    }

    fn osc(&self, address: &str, value: OscArg) -> Result<(), Failure> {
        let arg = match value {
            OscArg::Int(i) => rosc::OscType::Int(i),
            OscArg::Float(f) => rosc::OscType::Float(f),
        };
        self.send_osc_all(address, vec![arg])
    }

    fn wear(&self, avatar_id: &str) -> Result<(), Failure> {
        self.send_osc_all(orbiters_core::osc::AVATAR_CHANGE, vec![rosc::OscType::String(avatar_id.to_string())])
    }

    fn osc_target(&self) -> Option<std::net::SocketAddr> {
        match self.host.state().osc {
            OscTarget::At(to) => Some(to),
            _ => None,
        }
    }

    fn inject(&self, window: &GameWindow, input: &[Input]) -> Result<(), Failure> {
        win::inject(window, input)
    }

    fn release(&self, input: &[Input]) {
        win::release(input);
    }

    fn take_picture(&self, length: Photo3dLength, mode: PictureMode) -> Result<(), Failure> {
        match self.host.start_capture(length, mode) {
            Ok(number) => {
                *self.picture.lock().unwrap() = Some(number);
                Ok(())
            }
            Err(Refusal::CameraClosed) => Err(Failure::new("camera_closed", "VRChat's camera is not open.", "press esc, screenshot, click the camera icon in the menu's bottom row, screenshot, click Stream Camera.")), // i18n: not shown
            Err(refusal) => Err(common_failure(&refusal).unwrap_or_else(|| {
                let said = match refusal {
                    Refusal::CaptureFailed(said) => said,
                    other => format!("{other:?}"),
                };
                Failure::new("picture_did_not_start", said, "Call get_state and try again; if it stays, tell the person.") // i18n: not shown
            })),
        }
    }

    fn stop_picture(&self) {
        // Its own picture's recording only: nothing when it started none, or that one ended and another began.
        let Some(number) = *self.picture.lock().unwrap() else { return };
        self.host.stop_capture(number);
    }

    fn picture_files(&self, session: &Path) -> PictureFiles {
        let stats = orbiters_core::bundle::read_manifest(session).map(|m| m.stats).ok();
        PictureFiles {
            frames: stats.as_ref().map_or(0, |s| s.frames),
            keyframes: stats.as_ref().map_or(0, |s| s.keyframes),
            reconstructed: orbiters_core::reconstruction::read_report(session).is_some(),
            failed: self.capture_of(session).and_then(|c| self.host.reconstruction_failed(&c)),
        }
    }

    fn hold_reconstructions(&self, hold: bool) {
        self.host.hold_reconstructions(hold);
    }

    fn lent_away(&self) -> bool {
        self.host.state().lent.is_some()
    }

    fn favorite_groups(&self) -> Result<Vec<(String, String)>, Failure> {
        self.host.world_groups().map_err(|e| api_failure(e, "reading the playlists")) // i18n: not shown
    }

    fn camera_pose(&self) -> Option<[f32; 6]> {
        self.host.camera_pose()
    }

    fn set_camera_pose(&self, pose: [f32; 6]) -> Result<(), Failure> {
        self.send_osc_all(POSE, pose.iter().map(|v| rosc::OscType::Float(*v)).collect())?;
        self.host.camera_placed(pose);
        Ok(())
    }
}

/// What the bridge's Unity projects tools ask of the app: world uploads, and telling the window its Unity projects tab
/// changed.
pub struct RealProjectsHost(pub Arc<dyn Host>);

fn words(refusal: Refusal) -> String {
    match refusal {
        Refusal::Closing => "Orbiters - N4N0 is closing.".to_string(), // i18n: not shown (an AI client reads it in the tool's answer)
        Refusal::NotOfThisWorld => "That is not one of this world's own files on this computer.".to_string(), // i18n: not shown (an AI client reads it in the tool's answer)
        Refusal::NotAuthorised => "The bridge is off in Orbiters - N4N0.".to_string(), // i18n: not shown (an AI client reads it in the tool's answer)
        Refusal::Failed(why) => why,
        other => format!("{other:?}"),
    }
}

impl super::projects::Host for RealProjectsHost {
    fn upload_pictures(&self, world_id: String, world_name: String, paths: Vec<PathBuf>) -> Result<(), String> {
        self.0.share_pictures(world_id, world_name, paths).map_err(words)
    }

    fn upload_preview(&self, world_id: String, world_name: String, session: PathBuf) -> Result<(), String> {
        self.0.share_preview(world_id, world_name, session).map_err(words)
    }

    fn uploads(&self, world_id: &str) -> serde_json::Value {
        self.0.uploads(world_id)
    }

    fn world_here(&self, world_id: &str) -> serde_json::Value {
        self.0.world_here(world_id)
    }

    fn changed(&self) {
        self.0.projects_changed();
    }
}

/// The app's grant, as the keeper asks for it.
pub struct RealFlag(pub Arc<dyn Host>);

impl super::keeper::Flag for RealFlag {
    fn identity(&self) -> Option<String> {
        self.0.authority().generation.map(|g| g.to_string())
    }

    fn ask(&self) -> anyhow::Result<bool> {
        self.0.confirm_grant()
    }

    fn enabled(&self) -> bool {
        self.0.authority().enabled
    }

    fn turn_off(&self) {
        self.0.turn_off();
    }
}

/// The app's world feedback, as the label tools ask for it.
pub struct RealFeedback(pub Arc<dyn Host>);

impl super::game::Feedback for RealFeedback {
    fn account(&self) -> Option<super::game::FeedbackAccount> {
        self.0.feedback_account()
    }

    fn show(&self, world: &str) {
        self.0.feedback_show(world);
    }

    fn feedback(&self, world: &str) -> orbiters_n4n0_core::feedback::WorldFeedback {
        self.0.feedback(world)
    }

    fn ask(&self, ask: orbiters_n4n0_core::feedback::FeedbackAsk) {
        use orbiters_n4n0_core::feedback::FeedbackAsk;
        match ask {
            FeedbackAsk::Show { world } => self.0.feedback_show(&world),
            FeedbackAsk::Label { world, label, on, text } => {
                let _ = self.0.label(&world, &label, on, text);
            }
            // A like or a comment is the person's alone: no tool asks for one, and the app has no way to be asked.
            FeedbackAsk::Like { .. } | FeedbackAsk::Comment { .. } | FeedbackAsk::Uncomment { .. } => {}
        }
    }
}

/// A game of a side session as the app is told of it.
pub(super) fn owned(session: String, profile: u32, osc: (u16, u16)) -> OwnedGame {
    OwnedGame { session, profile, osc_in: osc.0, osc_out: osc.1, pid: None, log: None, query: None }
}

pub(super) fn loan(session: String, pid: u32, query: std::net::SocketAddr, values: orbiters_core::osc::Latest) -> LoanAsk {
    LoanAsk { session, pid, query, values }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon::host::fake::Fake;

    /// verify2-controller: closing a bridge session stops the bridge's own picture's recording, never another.
    #[test]
    fn the_bridges_stop_names_its_own_recording_only() {
        let host = Arc::new(Fake::default());
        let game = RealGame::new(host.clone(), PathBuf::new());
        game.stop_picture();
        assert!(host.asked.lock().unwrap().is_empty(), "it started no picture: it stops nothing");
        game.take_picture(Photo3dLength::Quick, PictureMode::World).unwrap();
        game.stop_picture();
        assert_eq!(host.asked.lock().unwrap().as_slice(), ["start_capture", "stop_capture 1"]);
    }

    #[test]
    fn the_logs_own_arguments_say_whether_it_runs_without_vr() {
        // As in VRChat's log of 2026-11-04.
        let desktop = "2026.11.04 22:01:04 Debug      -  Launching with args: 4\n2026.11.04 22:01:04 Debug      -  Arg: C:\\Steam\\VRChat.exe\n2026.11.04 22:01:04 Debug      -  Arg: --no-vr\n2026.11.04 22:01:04 Debug      -  VR Disabled\n";
        assert_eq!(desktop_mode_in(desktop), Some(true));
        assert_eq!(desktop_mode_in("nothing yet"), None);
    }

    #[test]
    fn the_apis_errors_tell_the_agent_what_to_do() {
        let failure = api_failure(Refusal::Vrchat(VrchatRefusal::RateLimited(std::time::Duration::from_secs(61))), "making the instance");
        assert_eq!((failure.code, failure.retry_after_s), ("rate_limited", Some(61)));
        assert_eq!(api_failure(Refusal::Vrchat(VrchatRefusal::SignedOut), "x").code, "vrchat_not_signed_in");
        assert_eq!(api_failure(Refusal::Vrchat(VrchatRefusal::NotFound), "x").code, "world_not_found");
        assert_eq!(api_failure(Refusal::Vrchat(VrchatRefusal::Other("something else".into())), "x").code, "vrchat_api_error");
        assert_eq!(api_failure(Refusal::Closing, "x").code, "app_closing");
        assert_eq!(api_failure(Refusal::NotAuthorised, "x").code, "bridge_closed");
    }

    /// OSC to the main session's game goes from the bridge itself to where the app says that game listens, and nowhere
    /// while it does not say.
    #[test]
    fn osc_goes_to_the_game_the_app_follows() {
        let host = Arc::new(Fake::default());
        let game = RealGame::new(host.clone(), PathBuf::new());
        assert_eq!(game.osc("/input/Jump", OscArg::Int(1)).unwrap_err().code, "osc_off");
        host.state.lock().unwrap().osc = OscTarget::NotFound;
        assert_eq!(game.osc("/input/Jump", OscArg::Int(1)).unwrap_err().code, "osc_failed");
        let vrchat = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        vrchat.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        host.state.lock().unwrap().osc = OscTarget::At(vrchat.local_addr().unwrap());
        game.osc("/input/Jump", OscArg::Int(1)).unwrap();
        let mut bytes = [0u8; 128];
        let n = vrchat.recv(&mut bytes).unwrap();
        let (_, packet) = rosc::decoder::decode_udp(&bytes[..n]).unwrap();
        assert!(matches!(packet, rosc::OscPacket::Message(m) if m.addr == "/input/Jump" && m.args == [rosc::OscType::Int(1)]));
        game.set_camera_pose([1.0, 2.0, 3.0, 0.0, 0.0, 0.0]).unwrap();
        assert_eq!(host.asked.lock().unwrap().as_slice(), ["camera_placed"]);
    }
}
