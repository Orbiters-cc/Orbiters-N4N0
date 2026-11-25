//! The real [`Game`] of the main session: the VRChat the app follows, as the app says it ([`Host`]), VRChat's own log and
//! window, and OSC to its input port.

use super::capture;
use super::game::{CaptureSeen, Failure, Find, Game, GameWindow, LaunchPlan, OscArg, PictureFiles, ReconstructionSeen, Seen, Shot, WorldPage};
use super::input::Input;
use super::win;
use orbiters_addon::host::{CaptureHandle, Class, GameHandle, GameSeen, Host, InstanceHandle, Refusal, Seat, Start, State, To, VrchatRefusal, WorldQuery};
use orbiters_core::maps::{Spotlight, WorldList};
use orbiters_core::settings::{Photo3dLength, PictureMode};
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// VRChat's camera over OSC: where it stands, and whether it is open.
pub(super) const POSE: &str = "/usercamera/Pose";
/// How long the list of the bridge's own pictures is good for, and how soon it is asked again for one it does not have.
const PICTURES_FOR: Duration = Duration::from_secs(10);
const MISSED_FOR: Duration = Duration::from_secs(1);

/// The bridge's own pictures, as the app's record has them: which folder is which handle.
#[derive(Default)]
pub(super) struct Pictures {
    known: Mutex<(Option<Instant>, Vec<(PathBuf, CaptureHandle)>)>,
}

impl Pictures {
    fn now(&self, host: &dyn Host, good_for: Duration) -> Vec<(PathBuf, CaptureHandle)> {
        let mut known = self.known.lock().unwrap();
        if known.0.is_none_or(|t| t.elapsed() > good_for) {
            *known = (Some(Instant::now()), host.captures().into_iter().map(|c| (c.dir, c.handle)).collect());
        }
        known.1.clone()
    }

    fn find<R>(&self, host: &dyn Host, find: impl Fn(&(PathBuf, CaptureHandle)) -> Option<R>) -> Option<R> {
        [PICTURES_FOR, MISSED_FOR].into_iter().find_map(|good_for| self.now(host, good_for).iter().find_map(&find))
    }

    /// The picture in `dir`, when the app says it is the bridge's.
    pub(super) fn handle(&self, host: &dyn Host, dir: &Path) -> Option<CaptureHandle> {
        self.find(host, |(d, h)| (d == dir).then(|| h.clone()))
    }

    pub(super) fn dir(&self, host: &dyn Host, handle: &CaptureHandle) -> Option<PathBuf> {
        self.find(host, |(d, h)| (h == handle).then(|| d.clone()))
    }

    /// The folder of the one named `name`: the newest of that name.
    pub(super) fn named(&self, host: &dyn Host, name: &str) -> Option<PathBuf> {
        let of = |list: Vec<(PathBuf, CaptureHandle)>| list.into_iter().rev().map(|(d, _)| d).find(|d| d.file_name().is_some_and(|n| n == name));
        of(self.now(host, PICTURES_FOR)).or_else(|| of(self.now(host, MISSED_FOR)))
    }

    /// The folder they are in: the newest's.
    pub(super) fn folder(&self, host: &dyn Host) -> PathBuf {
        self.now(host, PICTURES_FOR).last().and_then(|(d, _)| d.parent().map(Path::to_path_buf)).unwrap_or_default()
    }
}

pub struct RealGame {
    pub(super) host: Arc<dyn Host>,
    pub(super) exe: PathBuf,
    /// Where OSC to the game is sent from.
    sender: Mutex<Option<UdpSocket>>,
    /// Where what is down of it went: it comes up there, whatever the app says by then (nothing at all, while paused).
    pressed: Mutex<HashMap<String, SocketAddr>>,
    /// The instances the app made, by world and instance.
    made: Mutex<Vec<(String, String, InstanceHandle)>>,
    /// The main session's VRChat, as the app started it.
    game: Mutex<Option<GameHandle>>,
    /// The bridge's last picture: what its automatic stop stops, never the person's own recording (verify2-controller).
    picture: Mutex<Option<CaptureHandle>>,
    pub(super) pictures: Pictures,
}

/// The app is closing.
pub(super) fn closing() -> Failure {
    Failure::new("app_closing", "Orbiters - N4N0 is closing.", "Stop here.") // i18n: not shown
}

/// What a kind of thing is called, for an agent to tell the person which permission it is.
fn class_name(class: Class) -> &'static str {
    match class {
        Class::Instances => "Making private instances", // i18n: not shown (an AI client reads it)
        Class::Labels => "Labelling worlds", // i18n: not shown (an AI client reads it)
        Class::Publish => "Publishing to Orbiters", // i18n: not shown (an AI client reads it)
        Class::Delete => "Deleting this bridge's own pictures' files", // i18n: not shown (an AI client reads it)
        Class::Environment => "Switching Orbiters' environment", // i18n: not shown (an AI client reads it)
        Class::Pictures => "Sharing the person's own VRChat pictures", // i18n: not shown (an AI client reads it)
    }
}

/// What the app refuses whatever was asked, as the agent reads it; `None` for what depends on the call.
pub(super) fn common_failure(refusal: &Refusal) -> Option<Failure> {
    Some(match refusal {
        Refusal::Closing | Refusal::SessionOver => closing(),
        Refusal::NotAuthorised => Failure::new(
            "bridge_closed",
            "The bridge is off in Orbiters - N4N0, or Orbiters no longer says this account has it.", // i18n: not shown (an AI client reads it in the tool's answer)
            "Wait 30 s, then call get_state: the bridge opens again by itself when it can.", // i18n: not shown (an AI client reads it in the tool's answer)
        ),
        Refusal::Stale => Failure::new("taken_back", "The person paused the bridge, or took something of it back, while this was being asked: it was not done.", "Call get_state: it says where things stand now."), // i18n: not shown (an AI client reads it)
        Refusal::Paused => Failure::new("paused_by_person", "The person paused the bridge in Orbiters - N4N0's Settings.", "Call wait_for with until not_paused.").retry_after(30), // i18n: not shown (an AI client reads it)
        Refusal::NeedsPermission(class) => Failure::new(
            "needs_permission",
            format!("{} is off until the person allows it.", class_name(*class)), // i18n: not shown (an AI client reads it)
            "Tell the person: Orbiters - N4N0's Settings, Experimental, the VRChat bridge's card, What agents may do. Only they can.", // i18n: not shown (an AI client reads it)
        ),
        Refusal::AskedPerson(class) => Failure::new(
            "waiting_for_person",
            format!("{} needs the person's yes: they were asked in Orbiters - N4N0, and nothing was done yet.", class_name(*class)), // i18n: not shown (an AI client reads it)
            "Go on with something else and make the same call again in a minute: it is done once they said yes (the question lasts ten minutes). Publishing and deleting they can also allow once and for all, in its Settings, Experimental.", // i18n: not shown (an AI client reads it)
        )
        .retry_after(60),
        Refusal::Declined(class) => Failure::new("declined_by_person", format!("The person said no. {} was not done.", class_name(*class)), "Leave it, and say so in your report."), // i18n: not shown (an AI client reads it)
        Refusal::AnswerLapsed(class) => Failure::new(
            "answer_too_late",
            format!("The person had said yes, and it was not asked again in time (ten minutes): {} was not done.", class_name(*class)), // i18n: not shown (an AI client reads it)
            "Make the same call again: they are asked once more.", // i18n: not shown (an AI client reads it)
        ),
        Refusal::QuestionsFull => Failure::new("too_many_questions", "As many questions wait for the person as may: they were not asked this one, and nothing was done.", "Wait until they answered some, then make the same call again.").retry_after(120), // i18n: not shown (an AI client reads it)
        Refusal::NotPrivate => Failure::new("not_private_instance", "This VRChat is not in a private instance made for it, or of its own account: nothing is done with it there.", "Call go_to_world with a world id, which makes one, or close_vrchat."), // i18n: not shown (an AI client reads it)
        Refusal::RecordsUnkept => Failure::new("records_unkept", "Orbiters - N4N0 cannot keep its record of what the bridge does (its file cannot be read or written): nothing is done without it.", "Tell the person."), // i18n: not shown (an AI client reads it)
        Refusal::OrbitersSignedOut => Failure::new("orbiters_not_signed_in", "No Orbiters account is signed in in Orbiters - N4N0.", "Tell the person to sign in to Orbiters in its Settings."), // i18n: not shown (an AI client reads it)
        _ => return None,
    })
}

/// What a start was refused with, as the agent reads it.
pub(super) fn start_failure(refusal: Refusal) -> Failure {
    if let Some(failure) = common_failure(&refusal) {
        return failure;
    }
    match refusal {
        Refusal::StartUnderWay => Failure::new("vrchat_starting", "A VRChat is starting on this profile already (from Orbiters' Home), or runs there.", "Wait a minute, then call get_state; or use another profile."), // i18n: not shown (an AI client reads it)
        Refusal::PersonsVrchat => Failure::new("profile_in_use", "The person's own VRChat runs on this profile.", "Use another profile, or tell them."), // i18n: not shown (an AI client reads it)
        Refusal::Full(most) => Failure::new("too_many_sessions", format!("As many VRChats run for the bridge as this computer is set to carry ({most})."), "Close a session you no longer need (close_session)."), // i18n: not shown (an AI client reads it)
        Refusal::StartFailed(why) => Failure::new("launch_failed", format!("VRChat could not be started: {why}"), "Tell the person."), // i18n: not shown (an AI client reads it)
        Refusal::NotYours => Failure::new("not_private_instance", "Orbiters - N4N0 did not make that instance for this bridge, or it is too old to start into.", "Call go_to_world again."), // i18n: not shown (an AI client reads it)
        other => Failure::new("launch_failed", format!("{other:?}"), "Call get_state; tell the person if it stays."), // i18n: not shown (an AI client reads it)
    }
}

/// Why a picture did not start, as the agent reads it.
pub(super) fn picture_failure(refusal: Refusal) -> Failure {
    if let Some(failure) = common_failure(&refusal) {
        return failure;
    }
    match refusal {
        Refusal::CameraClosed => Failure::new("camera_closed", "VRChat's camera is not open.", "press esc, screenshot, click the camera icon in the menu's bottom row, screenshot, click Stream Camera."), // i18n: not shown
        Refusal::ChosenByPerson => Failure::new(
            "app_in_use",
            "The person chose this session's VRChat for their own 3D pictures in Orbiters - N4N0 (the capture element of its Photos & captures): the capture is theirs here until they choose another.", // i18n: not shown
            "Walk, look and screenshot meanwhile (your input waits while they record), and try again later; tell the person if you need pictures now.", // i18n: not shown
        )
        .retry_after(120),
        Refusal::PersonsVrchat => Failure::new(
            "app_in_use",
            "The person's own VRChat runs, which Orbiters - N4N0 follows: its capture is theirs, so no 3D picture can be taken in a side session meanwhile.", // i18n: not shown
            "Walk, look and screenshot meanwhile, and try again once that VRChat is closed; tell the person if they want pictures now.", // i18n: not shown
        )
        .retry_after(300),
        Refusal::TakenByPerson => Failure::new("app_in_use", "The person took Orbiters - N4N0's camera while this picture was starting: it is theirs.", "Walk, look and screenshot meanwhile, and try again later.").retry_after(60), // i18n: not shown
        Refusal::Recording => Failure::new("picture_busy", "Orbiters - N4N0 is recording already (the person, or another session's picture).", "Try again in 30 s.").retry_after(30), // i18n: not shown
        Refusal::Lent => Failure::new("picture_busy", "Another session is taking a 3D picture: one at a time on this computer.", "Try again in 30 s.").retry_after(30), // i18n: not shown
        Refusal::NotFollowed => Failure::new("picture_did_not_start", "Orbiters - N4N0 did not follow this session's VRChat in time.", "Try again; if it stays, tell the person."), // i18n: not shown
        Refusal::GameGone | Refusal::NotYours => Failure::new("vrchat_not_running", "This session's VRChat is not running in a world.", "Call get_state."), // i18n: not shown
        Refusal::CaptureFailed(said) => Failure::new("picture_did_not_start", said, "Call get_state and try again; if it stays, tell the person."), // i18n: not shown
        other => Failure::new("picture_did_not_start", format!("{other:?}"), "Call get_state and try again; if it stays, tell the person."), // i18n: not shown
    }
}

pub(super) fn osc_failure(e: impl std::fmt::Display) -> Failure {
    Failure::new(
        "osc_failed",
        format!("OSC to VRChat failed: {e}"), // i18n: not shown (the agent reads it, in English)
        "Check get_state's osc_answers: OSC must be on in VRChat's Action Menu (r), Options, OSC.", // i18n: not shown (the agent reads it)
    )
}

impl RealGame {
    pub fn new(host: Arc<dyn Host>, exe: PathBuf) -> Self {
        Self { host, exe, sender: Mutex::new(None), pressed: Mutex::default(), made: Mutex::default(), game: Mutex::new(None), picture: Mutex::new(None), pictures: Pictures::default() }
    }

    /// The main session's VRChat, while the app says it is the bridge's.
    fn own(&self) -> Option<(GameHandle, GameSeen)> {
        let handle = self.game.lock().unwrap().clone()?;
        match self.host.game(&handle) {
            Ok(seen) => Some((handle, seen)),
            Err(Refusal::NotYours | Refusal::SessionOver) => {
                *self.game.lock().unwrap() = None;
                None
            }
            Err(_) => None,
        }
    }

    /// The instance the app made, by what its game will say of it.
    pub(super) fn made(&self, world: &str, instance: &str) -> Option<InstanceHandle> {
        self.made.lock().unwrap().iter().find(|(w, i, _)| w == world && i == instance).map(|(_, _, h)| h.clone())
    }

    /// Where the game's OSC input is, as the app says it: only a VRChat of the bridge's own, and never while it is paused.
    fn osc_now(&self) -> Result<SocketAddr, Failure> {
        self.own().and_then(|(_, seen)| seen.osc).ok_or_else(|| osc_failure("VRChat was not found on the network yet, or OSC is off in Orbiters - N4N0")) // i18n: not shown (the agent reads it)
    }

    fn send_osc(&self, to: SocketAddr, address: &str, args: Vec<rosc::OscType>) -> Result<(), Failure> {
        let packet = rosc::OscPacket::Message(rosc::OscMessage { addr: address.to_string(), args });
        let bytes = rosc::encoder::encode(&packet).map_err(osc_failure)?;
        let mut sender = self.sender.lock().unwrap();
        if sender.is_none() {
            // Its game is on this computer: nothing is bound beyond it.
            *sender = Some(UdpSocket::bind(("127.0.0.1", 0)).map_err(osc_failure)?);
        }
        sender.as_ref().expect("bound above").send_to(&bytes, to).map(drop).map_err(osc_failure)
    }

    /// The bridge's own last picture, as its recording is now; what the app records otherwise is only known to record.
    pub(super) fn recording(&self, state: &State) -> CaptureSeen {
        let mine = self.picture.lock().unwrap().clone().and_then(|h| self.host.capture(&h).ok());
        match mine {
            Some(c) if c.state != "idle" || !state.busy => CaptureSeen { state: c.state, session: c.dir, frames: c.frames, keyframes: c.keyframes, no_strip: c.no_strip, error: c.error },
            // Somebody else's: the person's, or another session's.
            other => CaptureSeen { state: if state.busy { "recording" } else { "idle" }.into(), session: other.and_then(|c| c.dir), ..Default::default() }, // i18n: not shown (a state's word)
        }
    }

    pub(super) fn take(&self, game: &GameHandle, length: Photo3dLength, mode: PictureMode) -> Result<(), Failure> {
        let capture = self.host.start_capture(game, length, mode).map_err(picture_failure)?;
        *self.picture.lock().unwrap() = Some(capture);
        Ok(())
    }

    /// What the app says of itself that every game's view has.
    pub(super) fn base(&self, state: &State) -> Seen {
        let dir = |h: &CaptureHandle| self.pictures.dir(&*self.host, h);
        Seen {
            // Its id alone is the bridge's to know: what its private instances are checked against.
            vrchat_user: state.vrchat_user.clone().map(|id| (id, "the VRChat account signed in in Orbiters - N4N0".to_string())), // i18n: not shown (an AI client reads it)
            reconstruction: state.reconstruction.as_ref().and_then(|r| Some(ReconstructionSeen { session: dir(&r.capture)?, stage: r.stage.clone(), progress: r.progress })),
            queue: state.queue.iter().filter_map(dir).collect(),
            queue_waits_for: state.queue_waits_for.clone(),
            steamvr: state.steamvr,
            ..Default::default()
        }
    }
}

/// What the app refused of VRChat's API as the agent reads it.
pub(super) fn api_failure(refusal: Refusal, doing: &str) -> Failure {
    if let Some(failure) = common_failure(&refusal) {
        return failure;
    }
    let vrchat = match refusal {
        Refusal::Vrchat(vrchat) => vrchat,
        Refusal::TooSoon(wait) => VrchatRefusal::RateLimited(wait),
        _ => VrchatRefusal::Other,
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
        VrchatRefusal::Refused(status) => {
            Failure::new("vrchat_refused", format!("VRChat refused ({status})."), "Go on with the next world. If it happens for all, tell the person.") // i18n: not shown
        }
        VrchatRefusal::Other => Failure::new("vrchat_api_error", format!("{doing} failed."), "Try again later, or go on with the next world."), // i18n: not shown
    }
}

impl Game for RealGame {
    fn identity(&self, pid: u32) -> super::game::Identity {
        orbiters_booster::vrchat::identity(pid)
    }

    fn launch_args(&self, pid: u32) -> Option<Vec<String>> {
        // The app bound that very process to this start by its own log's arguments, or says nothing.
        let (_, seen) = self.own()?;
        (seen.pid == Some(pid)).then(|| seen.started_into.into_iter().collect())
    }

    fn seen(&self) -> Seen {
        let state = self.host.state();
        let base = Seen { capture: self.recording(&state), ..self.base(&state) };
        match self.own().map(|(_, seen)| seen).filter(|seen| seen.pid.is_some()) {
            Some(own) => Seen {
                running: true,
                pid: own.pid,
                log_found: own.log_found,
                world_id: own.place.world_id,
                world_name: own.place.world_name,
                instance: own.place.instance,
                in_world: own.place.in_world,
                local_player: own.place.local_player,
                avatar_name: own.place.avatar_name,
                others: own.place.others,
                desktop_mode: own.desktop,
                osc_found: own.osc_found,
                camera_pose_known: own.camera_pose_known,
                speed: own.speed,
                ..base
            },
            // A VRChat that is not the bridge's is only known to run: where it is and whose it is are the person's.
            None => {
                let theirs = match &state.games {
                    Some(_) => state.others.first().copied(),
                    None => orbiters_booster::vrchat::pids().first().copied(),
                };
                Seen { running: theirs.is_some(), pid: theirs, log_found: true, ..base }
            }
        }
    }

    fn camera_open(&self) -> Option<bool> {
        self.host.camera(&self.own()?.0).ok()?.open
    }

    fn capture_kit(&self) -> Option<bool> {
        self.host.camera(&self.own()?.0).ok()?.kit
    }

    fn create_private_instance(&self, world: &str, region: &str) -> Result<String, Failure> {
        let made = self.host.create_private_instance(world, region).map_err(|e| api_failure(e, "making the instance"))?; // i18n: not shown
        let mut known = self.made.lock().unwrap();
        known.push((world.to_string(), made.instance.clone(), made.handle));
        let old = known.len().saturating_sub(64);
        known.drain(..old);
        Ok(made.instance)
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
        let to = self.made(&plan.world_id, &plan.instance).map(To::Made).ok_or_else(|| start_failure(Refusal::NotYours))?;
        let start = Start { seat: Seat::Main { profile: plan.profile.unwrap_or(0), vr: plan.vr }, to, width: plan.width, height: plan.height };
        // Its last VRChat is over by now (the tools closed it): the app judges that, and whether the start can be made.
        let game = self.host.start_game(None, &start).map_err(start_failure)?;
        *self.game.lock().unwrap() = Some(game);
        Ok(())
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
        let to = self.osc_now()?;
        self.pressed.lock().unwrap().insert(address.to_string(), to);
        self.send_osc(to, address, vec![value.of()])
    }

    fn osc_up(&self, address: &str, rest: OscArg) -> Result<(), Failure> {
        let pressed = self.pressed.lock().unwrap().remove(address);
        self.send_osc(pressed.map_or_else(|| self.osc_now(), Ok)?, address, vec![rest.of()])
    }

    fn wear(&self, avatar_id: &str) -> Result<(), Failure> {
        self.send_osc(self.osc_now()?, orbiters_core::osc::AVATAR_CHANGE, vec![rosc::OscType::String(avatar_id.to_string())])
    }

    fn osc_target(&self) -> Option<SocketAddr> {
        self.osc_now().ok().or_else(|| self.pressed.lock().unwrap().values().next().copied())
    }

    fn chosen_by_person(&self) -> bool {
        self.own().is_some_and(|(_, seen)| seen.chosen)
    }

    fn inject(&self, window: &GameWindow, input: &[Input]) -> Result<(), Failure> {
        win::inject(window, input)
    }

    fn release(&self, input: &[Input]) {
        win::release(input);
    }

    fn take_picture(&self, length: Photo3dLength, mode: PictureMode) -> Result<(), Failure> {
        let (game, _) = self.own().ok_or_else(|| picture_failure(Refusal::GameGone))?;
        self.take(&game, length, mode)
    }

    fn stop_picture(&self) {
        // Its own picture's recording only: nothing when it started none.
        if let Some(capture) = self.picture.lock().unwrap().clone() {
            let _ = self.host.stop_capture(&capture);
        }
    }

    fn picture_files(&self, session: &Path) -> PictureFiles {
        let stats = orbiters_core::bundle::read_manifest(session).map(|m| m.stats).ok();
        PictureFiles {
            frames: stats.as_ref().map_or(0, |s| s.frames),
            keyframes: stats.as_ref().map_or(0, |s| s.keyframes),
            reconstructed: orbiters_core::reconstruction::read_report(session).is_some(),
            failed: self.pictures.handle(&*self.host, session).and_then(|c| self.host.capture(&c).ok()?.reconstruction_failed),
        }
    }

    /// The app does it by itself, for its own games' starts.
    fn hold_reconstructions(&self, _hold: bool) {}

    fn lent_away(&self) -> bool {
        self.host.state().lent.is_some()
    }

    fn favorite_groups(&self) -> Result<Vec<(String, String)>, Failure> {
        self.host.world_groups().map_err(|e| api_failure(e, "reading the playlists")) // i18n: not shown
    }

    fn camera_pose(&self) -> Option<[f32; 6]> {
        self.host.camera(&self.own()?.0).ok()?.pose
    }

    fn set_camera_pose(&self, pose: [f32; 6]) -> Result<(), Failure> {
        let (game, _) = self.own().ok_or_else(|| osc_failure("VRChat is not running"))?; // i18n: not shown (the agent reads it)
        // The app sends it, where that game's camera is now, when it may be moved at all.
        self.host.place_camera(&game, pose).map_err(|refusal| common_failure(&refusal).unwrap_or_else(|| osc_failure("Orbiters - N4N0 does not follow this VRChat now"))) // i18n: not shown (the agent reads it)
    }
}

/// What the bridge's Unity projects tools ask of the app: world uploads, and telling the window its Unity projects tab
/// changed.
pub struct RealProjectsHost(pub Arc<dyn Host>);

/// Why a world's media was not shared, as the agent reads it: what waits for the person says so, as everywhere else.
fn media_failure(refusal: Refusal) -> Failure {
    if let Some(failure) = common_failure(&refusal) {
        return failure;
    }
    match refusal {
        Refusal::NotYours | Refusal::NotOffered => Failure::new(
            "not_this_worlds",
            "That is not something of this world's that may be shared: a picture VRChat took in it, or a 3D picture the bridge took in it, of a world a Unity project here makes.", // i18n: not shown (an AI client reads it in the tool's answer)
            "unity_world status lists them in here.", // i18n: not shown
        ),
        Refusal::TooMany(most) => Failure::new("too_many_pictures", format!("The person is shown every picture before they say yes, so at most {most} go at once."), "Share them a few at a time."), // i18n: not shown (an AI client reads it)
        Refusal::Publishing => Failure::new("being_shared", "That is being shared already.", "unity_world status shows how it goes.").retry_after(60), // i18n: not shown (an AI client reads it)
        Refusal::Failed(why) => Failure::new("upload_failed", why, "Tell the person: reconstruct it first, or sign in to Orbiters."), // i18n: not shown (an AI client reads it)
        other => Failure::new("upload_failed", format!("{other:?}"), "Tell the person if it stays."), // i18n: not shown (an AI client reads it)
    }
}

impl super::projects::Host for RealProjectsHost {
    fn upload_pictures(&self, world_id: &str, names: &[String]) -> Result<(), Failure> {
        let media = self.0.world_media(world_id).map_err(media_failure)?;
        let chosen: Option<Vec<_>> = names.iter().map(|n| media.newest.iter().find(|p| p.name == *n).map(|p| p.handle.clone())).collect();
        self.0.share_media(&chosen.ok_or_else(|| media_failure(Refusal::NotYours))?).map_err(media_failure)
    }

    fn upload_preview(&self, world_id: &str, name: &str) -> Result<(), Failure> {
        let media = self.0.world_media(world_id).map_err(media_failure)?;
        let capture = media.captures.iter().find(|c| c.name == name).ok_or_else(|| media_failure(Refusal::NotYours))?;
        self.0.share_media(std::slice::from_ref(&capture.handle)).map_err(media_failure)
    }

    fn uploads(&self, world_id: &str) -> serde_json::Value {
        self.0.world_media(world_id).map_or(serde_json::Value::Null, |m| serde_json::to_value(m.shares).unwrap_or_default())
    }

    fn world_here(&self, world_id: &str) -> serde_json::Value {
        let media = self.0.world_media(world_id).unwrap_or_default();
        serde_json::json!({
            "name": media.name,
            "captures": media.captures.iter().map(|c| serde_json::json!({ "dir": c.name, "recorded_utc": c.recorded_utc, "splats": c.splats })).collect::<Vec<_>>(),
            "pictures": media.pictures,
            // The pictures that may be shared: these only.
            "picture_files": media.newest.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
        })
    }

    fn changed(&self) {
        self.0.projects_changed();
    }
}

/// The app's world feedback, as the label tools ask for it.
pub struct RealFeedback(pub Arc<dyn Host>);

impl super::game::Feedback for RealFeedback {
    fn account(&self) -> Option<super::game::FeedbackAccount> {
        let env = self.0.environment();
        // Under which account is the person's to know: that there is one, and where, is enough here.
        env.signed_in.then(|| super::game::FeedbackAccount { server: super::real_publish::server(env.development).api().to_string(), development: env.development, name: None, id: None })
    }

    fn show(&self, world: &str) {
        let _ = self.0.labels(world, true);
    }

    fn feedback(&self, world: &str) -> orbiters_n4n0_core::feedback::WorldFeedback {
        use orbiters_n4n0_core::feedback::{LabelCount, WorldFeedback};
        match self.0.labels(world, false) {
            Ok(known) => WorldFeedback {
                world: world.to_string(),
                loading: known.loading,
                labels: known.labels.into_iter().map(|(id, count, mine)| LabelCount { id, count, mine }).collect(),
                pending: known.pending,
                error: known.error,
                ..Default::default()
            },
            Err(refusal) => WorldFeedback { world: world.to_string(), error: Some(label_failure(refusal).message), ..Default::default() },
        }
    }

    fn ask(&self, ask: orbiters_n4n0_core::feedback::FeedbackAsk) -> Result<(), Failure> {
        use orbiters_n4n0_core::feedback::FeedbackAsk;
        match ask {
            FeedbackAsk::Show { world } => self.0.labels(&world, true).map(drop),
            FeedbackAsk::Label { world, label, on, text } => self.0.label(&world, &label, on, text),
            // A like or a comment is the person's alone: no tool asks for one, and the app has no way to be asked.
            FeedbackAsk::Like { .. } | FeedbackAsk::Comment { .. } | FeedbackAsk::Uncomment { .. } => Ok(()),
        }
        .map_err(label_failure)
    }
}

fn label_failure(refusal: Refusal) -> Failure {
    common_failure(&refusal).unwrap_or_else(|| match refusal {
        Refusal::NotOffered => Failure::new(
            "not_seen_here",
            "Orbiters - N4N0 has not seen a VRChat of this bridge's in that world (it keeps the worlds it saw them in from this version on): labels are only for worlds you saw yourself.", // i18n: not shown (an AI client reads it)
            "go_to_world to it and look around with screenshots first, then label it.", // i18n: not shown (an AI client reads it)
        ),
        other => Failure::new("labels_not_taken", format!("{other:?}"), "Tell the person if it stays."), // i18n: not shown (an AI client reads it)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_addon::host::fake::Fake;
    use orbiters_addon::host::Place;

    fn plan() -> LaunchPlan {
        LaunchPlan { world_id: "wrld_x".into(), instance: "1~private(usr_x)".into(), width: 1280, height: 720, profile: None, osc: None, vr: false }
    }

    /// A game the app started for the bridge.
    fn started(host: &Arc<Fake>) -> RealGame {
        let game = RealGame::new(host.clone(), PathBuf::new());
        game.create_private_instance("wrld_x", "eu").unwrap();
        game.launch(&plan()).unwrap();
        game
    }

    /// verify2-controller: closing a bridge session stops the bridge's own picture's recording, never another.
    #[test]
    fn the_bridges_stop_names_its_own_recording_only() {
        let host = Arc::new(Fake::default());
        let game = started(&host);
        game.stop_picture();
        assert!(!host.asked.lock().unwrap().iter().any(|a| a.contains("stop")), "it started no picture: it stops nothing");
        game.take_picture(Photo3dLength::Quick, PictureMode::World).unwrap();
        game.stop_picture();
        assert_eq!(host.asked.lock().unwrap().as_slice(), ["create_private_instance", "start_game false made Main { profile: 0, vr: false }", "start_capture", "stop_capture"]);
    }

    /// Only into an instance the app made for it.
    #[test]
    fn a_start_goes_only_into_an_instance_the_app_made() {
        let host = Arc::new(Fake::default());
        let game = RealGame::new(host.clone(), PathBuf::new());
        assert_eq!(game.launch(&plan()).unwrap_err().code, "not_private_instance");
        assert!(host.asked.lock().unwrap().is_empty(), "the app is not even asked");
    }

    /// A VRChat that is not the bridge's is only known to run.
    #[test]
    fn nothing_of_the_person_s_vrchat_is_read() {
        let host = Arc::new(Fake::default());
        {
            let mut state = host.state.lock().unwrap();
            state.games = Some(Vec::new());
            state.others = vec![77];
        }
        let game = RealGame::new(host.clone(), PathBuf::new());
        let seen = game.seen();
        assert_eq!((seen.running, seen.pid), (true, Some(77)));
        assert_eq!(Seen { running: false, pid: None, ..seen }, Seen { log_found: true, capture: CaptureSeen { state: "idle".into(), ..Default::default() }, ..Default::default() });
        assert_eq!((game.camera_open(), game.capture_kit(), game.camera_pose(), game.osc_target(), game.launch_args(77)), (None, None, None, None, None));
        assert_eq!(game.osc("/input/Jump", OscArg::Int(1)).unwrap_err().code, "osc_failed");
        assert_eq!(game.take_picture(Photo3dLength::Quick, PictureMode::World).unwrap_err().code, "vrchat_not_running");
    }

    #[test]
    fn the_apis_errors_tell_the_agent_what_to_do() {
        let failure = api_failure(Refusal::Vrchat(VrchatRefusal::RateLimited(Duration::from_secs(61))), "making the instance");
        assert_eq!((failure.code, failure.retry_after_s), ("rate_limited", Some(61)));
        assert_eq!(api_failure(Refusal::Vrchat(VrchatRefusal::SignedOut), "x").code, "vrchat_not_signed_in");
        assert_eq!(api_failure(Refusal::Vrchat(VrchatRefusal::NotFound), "x").code, "world_not_found");
        assert_eq!(api_failure(Refusal::Vrchat(VrchatRefusal::Other), "x").code, "vrchat_api_error");
        assert_eq!(api_failure(Refusal::Closing, "x").code, "app_closing");
        assert_eq!(api_failure(Refusal::NotAuthorised, "x").code, "bridge_closed");
    }

    /// What needs the person's word says so, with what the agent can do about it, whichever tool was asked.
    #[test]
    fn what_the_person_has_to_allow_is_said_as_such() {
        for (refusal, code, wait) in [
            (Refusal::NeedsPermission(Class::Instances), "needs_permission", None),
            (Refusal::AskedPerson(Class::Publish), "waiting_for_person", Some(60)),
            (Refusal::Declined(Class::Delete), "declined_by_person", None),
            (Refusal::Paused, "paused_by_person", Some(30)),
            (Refusal::AnswerLapsed(Class::Publish), "answer_too_late", None),
            (Refusal::QuestionsFull, "too_many_questions", Some(120)),
        ] {
            let failure = api_failure(refusal.clone(), "x");
            assert_eq!((failure.code, failure.retry_after_s), (code, wait));
            assert_eq!((start_failure(refusal.clone()).code, picture_failure(refusal.clone()).code, label_failure(refusal.clone()).code), (code, code, code));
            // verify2-r24 M7: a world's media too, as the project tools hand it on.
            assert_eq!((media_failure(refusal.clone()).code, media_failure(refusal).retry_after_s), (code, wait));
        }
    }

    /// OSC to the main session's game goes from the bridge itself to where the app says that game listens, and nowhere
    /// while it does not say.
    #[test]
    fn osc_goes_to_the_bridge_s_own_game() {
        let host = Arc::new(Fake::default());
        let game = started(&host);
        assert_eq!(game.osc("/input/Jump", OscArg::Int(1)).unwrap_err().code, "osc_failed");
        let vrchat = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        vrchat.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let handle = game.own().unwrap().0;
        host.set_game(&handle, GameSeen { pid: Some(5), osc: Some(vrchat.local_addr().unwrap()), place: Place { in_world: true, ..Default::default() }, ..Default::default() });
        let heard = |value: i32| {
            let mut bytes = [0u8; 128];
            let n = vrchat.recv(&mut bytes).unwrap();
            let (_, packet) = rosc::decoder::decode_udp(&bytes[..n]).unwrap();
            assert!(matches!(packet, rosc::OscPacket::Message(m) if m.addr == "/input/Jump" && m.args == [rosc::OscType::Int(value)]));
        };
        game.osc("/input/Jump", OscArg::Int(1)).unwrap();
        heard(1);
        // Paused, the app says no more where it listens: what is down comes up where it went, and nothing else goes.
        host.set_game(&handle, GameSeen { pid: Some(5), osc: None, place: Place { in_world: true, ..Default::default() }, ..Default::default() });
        assert_eq!(game.osc_target(), Some(vrchat.local_addr().unwrap()));
        game.osc_up("/input/Jump", OscArg::Int(0)).unwrap();
        heard(0);
        for failure in [game.osc("/input/Jump", OscArg::Int(1)), game.osc_up("/input/Jump", OscArg::Int(0)), game.wear("avtr_x")] {
            assert_eq!(failure.unwrap_err().code, "osc_failed");
        }
        assert_eq!(game.osc_target(), None);
        host.set_game(&handle, GameSeen { pid: Some(5), osc: Some(vrchat.local_addr().unwrap()), place: Place { in_world: true, ..Default::default() }, ..Default::default() });
        game.set_camera_pose([1.0, 2.0, 3.0, 0.0, 0.0, 0.0]).unwrap();
        assert_eq!(host.asked.lock().unwrap().last().unwrap(), "place_camera");
        assert!(game.seen().in_world && game.seen().pid == Some(5));
    }
}
