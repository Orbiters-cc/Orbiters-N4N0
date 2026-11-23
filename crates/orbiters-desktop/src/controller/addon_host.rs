//! What the app gives its add-on, for real ([`Host`]): the controller's own state, start arbitration, camera, capture, share,
//! labels and uploads, behind the rules of `addon/host.rs`. Everything with an effect asks [`ControllerHost::authorised`]
//! first; what is a lease ends by itself ([`Controller::end_lapsed_leases`]).

// Without the add-on (the feature `bridge` off) nothing asks for most of this; its tests still run.
#![cfg_attr(not(feature = "bridge"), allow(dead_code))]

use super::paced_publish::{Job, Pacer};
use super::{Controller, Shared};
use crate::addon::host::{
    Authority, CaptureId, CaptureSeen, Destination, DiskSeen, DrivenBy, EnvironmentSeen, FeedbackAccount, Followed, GameSeen, Host, LaunchSeen, LeaseKind, Limits, LoanAsk, OscTarget, OwnedGame, PublishSeen, ReconstructionSeen, Refusal, StartAsk, StartLease, State, VrchatRefusal, WorldCard,
    WorldPage, WorldQuery,
};
use crate::addon::shown::Command;
use crate::addon::{ASK_EVERY, PROOF_LASTS};
use crate::roster::{Driver, SideMark};
use crate::state::{CaptureState, VrchatDriverShown};
use orbiters_core::account::{self, Server};
use orbiters_core::features::Grant;
use orbiters_core::settings::{Photo3dLength, PictureMode};
use orbiters_core::shares::Kind;
use orbiters_core::vrchat_api::Error as VrchatError;
use orbiters_core::{obelisk, vrchat_head as head};
use orbiters_n4n0_core::feedback::{FeedbackAsk, WorldFeedback};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// What a page of worlds gives at most.
const WORLDS_A_PAGE: usize = 20;
/// Private instances made for the add-on that are remembered: a start goes to one of them, or home.
const MADE_KEPT: usize = 64;
/// How long the camera stays lent at most when nobody gives it back (the add-on gives it back within two minutes).
pub(super) const LOAN_LASTS: Duration = Duration::from_secs(150);
/// How long reconstructions are held at most by one hold (a start reaches its world within four minutes, or is given up).
pub(super) const HOLD_LASTS: Duration = Duration::from_secs(10 * 60);
/// Receipts kept at most.
const RECEIPTS_KEPT: usize = 5000;
/// The first obelisk-cli with `steam quit --session` (one step, checked by the program).
const CLI_SESSION_QUIT: (u32, u32, u32) = (0, 1, 3);
/// The first obelisk-cli whose Game session records say the frames shown so far: what tells a game that draws from a
/// frozen window. No start is made for the add-on with an older one.
const CLI_SHOWN_FRAMES: (u32, u32, u32) = (0, 1, 5);
/// How long the program may take to say a quit was taken.
const QUIT_LIMIT: Duration = Duration::from_secs(20);

/// Which captures were taken for the add-on: the app's own record, written as each begins.
#[derive(Default, Serialize, Deserialize)]
struct Receipts {
    /// Unix seconds since which there is one for each; 0 before the first was taken (nothing is written until then).
    since: u64,
    captures: VecDeque<String>,
    #[serde(skip)]
    file: Option<PathBuf>,
}

impl Receipts {
    fn at(file: Option<PathBuf>) -> Self {
        let read = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Receipts>(&b).ok());
        match read {
            Some(kept) => Receipts { file, ..kept },
            None => Receipts { since: 0, captures: VecDeque::new(), file },
        }
    }

    /// The first capture for the add-on is about to be taken: from here there is one for each.
    fn begin(&mut self) {
        if self.since == 0 {
            self.since = orbiters_core::visited::now();
            self.save();
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        if let Ok(bytes) = serde_json::to_vec(self) {
            if let Err(e) = orbiters_core::write_atomic(file, &bytes) {
                eprintln!("the captures taken for the add-on could not be kept: {e}");
            }
        }
    }

    fn note(&mut self, capture: &str) {
        if self.captures.iter().any(|c| c == capture) {
            return;
        }
        self.captures.push_back(capture.to_string());
        while self.captures.len() > RECEIPTS_KEPT {
            self.captures.pop_front();
        }
        self.save();
    }

    fn says(&self, capture: &CaptureId, taken: Option<u64>) -> Option<bool> {
        if self.captures.iter().any(|c| c == capture.name()) {
            return Some(true);
        }
        if self.since == 0 {
            return None;
        }
        // Older than the record: it says nothing of it. Anything else has no receipt because it was not the add-on's.
        taken.filter(|t| *t < self.since).map_or(Some(false), |_| None)
    }
}

/// Who may act: the account, and what the server said of it.
struct Who {
    /// The account now (`None`: nobody, or being changed), and the last there was.
    here: bool,
    identity: Option<(String, String)>,
    generation: u64,
    grant: Grant,
}

pub(super) struct ControllerHost {
    ctl: Weak<Controller>,
    who: Mutex<Who>,
    /// Private instances made for the add-on: for which account, world, instance.
    made: Mutex<VecDeque<(u64, String, String)>>,
    /// Shared starts made for it.
    launches: Mutex<Vec<u64>>,
    /// The recording of its last picture, whose folder is noted once it has one.
    recording: Mutex<Option<u64>>,
    receipts: Mutex<Receipts>,
    /// Logs whose arguments were read to be a reported game's.
    verified: Mutex<Vec<(PathBuf, u32)>>,
    pacer: Arc<Pacer>,
    /// A test's account.
    #[cfg(test)]
    stand_in: Mutex<Option<(String, String)>>,
}

impl ControllerHost {
    pub(super) fn new(ctl: Weak<Controller>, receipts: Option<PathBuf>) -> Self {
        let pacer = Pacer::for_controller(ctl.clone());
        Self {
            ctl,
            who: Mutex::new(Who { here: false, identity: None, generation: 0, grant: Grant::new(ASK_EVERY, PROOF_LASTS) }),
            made: Mutex::default(),
            launches: Mutex::default(),
            recording: Mutex::default(),
            receipts: Mutex::new(Receipts::at(receipts)),
            verified: Mutex::default(),
            pacer,
            #[cfg(test)]
            stand_in: Mutex::default(),
        }
    }

    fn ctl(&self) -> Result<Shared, Refusal> {
        self.ctl.upgrade().ok_or(Refusal::Closing)
    }

    /// The controller, when the add-on may act now.
    fn authorised(&self) -> Result<Shared, Refusal> {
        let ctl = self.ctl()?;
        let authority = self.authority();
        if authority.generation.is_some() && authority.allowed && authority.enabled {
            Ok(ctl)
        } else {
            Err(Refusal::NotAuthorised)
        }
    }

    /// The account signed in now as [`Who`] follows it, its grant forgotten when it changed.
    fn who<R>(&self, look: impl FnOnce(&mut Who) -> R) -> R {
        let identity = self.ctl.upgrade().and_then(|c| c.vrchat_identity()).map(|(api, token)| (api.url(""), token));
        #[cfg(test)]
        let identity = identity.or_else(|| self.stand_in.lock().unwrap().clone());
        let mut who = self.who.lock().unwrap();
        who.here = identity.is_some();
        // Another account or server than the last: what that one was granted is over. One that is being read again (nobody
        // for a moment) is the same one once it is back.
        if identity.is_some() && who.identity != identity {
            who.identity = identity;
            who.generation += 1;
            who.grant.forget();
        }
        look(&mut who)
    }

    fn server(&self) -> Server {
        match self.ctl.upgrade() {
            Some(ctl) if ctl.with_settings(|s| s.development) => Server::Development,
            Some(_) => Server::Production,
            None => Server::current(),
        }
    }

    /// A capture's folder: one of the captures folder's own.
    fn folder(&self, ctl: &Controller, capture: &CaptureId) -> Result<PathBuf, Refusal> {
        let dir = ctl.with_settings(|s| s.sessions_dir.clone()).join(capture.name());
        if dir.is_dir() {
            Ok(dir)
        } else {
            Err(Refusal::NotACapture)
        }
    }

    /// The folder of a capture the add-on may act on: taken for it, or older than the record of that (the add-on's own
    /// journal decides then).
    fn own_folder(&self, ctl: &Controller, capture: &CaptureId) -> Result<PathBuf, Refusal> {
        let dir = self.folder(ctl, capture)?;
        match self.receipt(capture) {
            Some(false) => Err(Refusal::NotOwned),
            _ => Ok(dir),
        }
    }

    /// Notes the folder of the recording made for the add-on, once it has one.
    fn note_recording(&self, ctl: &Controller, session: Option<&Path>) {
        let mut recording = self.recording.lock().unwrap();
        let (Some(number), Some(session)) = (*recording, session) else { return };
        if ctl.recording_number() != number {
            // Another began since: its folder is not this one's.
            *recording = None;
            return;
        }
        if !ctl.is_capturing() {
            return;
        }
        if let Some(name) = session.file_name().and_then(|n| n.to_str()) {
            self.receipts.lock().unwrap().note(name);
            *recording = None;
        }
    }

    fn mac<R>(&self, ask: impl FnOnce(&super::launcher::MacMachine) -> R) -> Option<R> {
        let machine = self.ctl.upgrade()?.launcher_machine_now();
        machine.as_mac().map(ask)
    }
}

/// When a capture was recorded (Unix seconds), as its manifest says.
fn taken(dir: &Path) -> Option<u64> {
    let manifest = orbiters_core::bundle::read_manifest(dir).ok()?;
    let at = time::OffsetDateTime::parse(&manifest.created_utc, &time::format_description::well_known::Rfc3339).ok()?;
    u64::try_from(at.unix_timestamp()).ok()
}

/// VRChat's answer, without what is only the app's.
pub(super) fn vrchat_refusal(error: &anyhow::Error) -> VrchatRefusal {
    match error.downcast_ref::<VrchatError>() {
        Some(VrchatError::RateLimited(wait)) => VrchatRefusal::RateLimited(*wait),
        Some(VrchatError::Unauthorized | VrchatError::Disabled) => VrchatRefusal::SignedOut,
        Some(VrchatError::NotFound) => VrchatRefusal::NotFound,
        Some(VrchatError::Unavailable) => VrchatRefusal::Unavailable,
        Some(VrchatError::Refused(status, said)) => VrchatRefusal::Refused(*status, said.clone()),
        _ => VrchatRefusal::Other(error.to_string()),
    }
}

/// What VRChat is started with, in a window of a known size in desktop mode, into the instance (none: the account's home).
fn arguments(to: &Destination) -> Vec<String> {
    let mut args = vec!["--no-vr".to_string(), "-screen-fullscreen".into(), "0".into(), "-screen-width".into(), to.width.to_string(), "-screen-height".into(), to.height.to_string()];
    if let Some(profile) = to.profile {
        args.push(format!("--profile={profile}"));
    }
    if !to.world_id.is_empty() {
        args.push(super::travel::link(&to.world_id, &to.instance));
    }
    args
}

/// What asks the program to quit the Game session `session`: only `steam quit --session`, which the program checks against
/// the running session itself in one step. An older program's unqualified quit could end the person's game started between
/// a check and the quit: refused, nothing is asked.
fn quit_command(version: Option<&str>, session: &str) -> Result<Vec<String>, Refusal> {
    if !version.is_some_and(|v| obelisk::version_at_least(v, CLI_SESSION_QUIT)) {
        return Err(Refusal::ProgramTooOld);
    }
    Ok(["steam", "quit", obelisk::STEAM_APP, "--session", session].map(String::from).to_vec())
}

fn refused(why: super::obelisk_cli::Refused) -> Refusal {
    use super::obelisk_cli::Refused;
    match why {
        Refused::Busy => Refusal::StartUnderWay,
        Refused::Wait(wait) => Refusal::StartWait(wait),
        Refused::Records(trouble) => Refusal::StartRecords { wait: trouble.wait(), file: trouble.file },
        Refused::Failed(why) => Refusal::StartFailed(why),
    }
}

/// Whether the program has what a start for the add-on relies on.
fn fit(mac: &super::launcher::MacMachine) -> Result<(), Refusal> {
    let fits = mac.program().as_deref().and_then(obelisk::program_version).is_some_and(|v| obelisk::version_at_least(&v, CLI_SHOWN_FRAMES));
    fits.then_some(()).ok_or(Refusal::ProgramTooOld)
}

fn driven_by(driver: &VrchatDriverShown) -> DrivenBy {
    match driver {
        VrchatDriverShown::Person => DrivenBy::Person,
        VrchatDriverShown::Agent { session } => DrivenBy::Agent(session.clone()),
        VrchatDriverShown::Left => DrivenBy::Left,
    }
}

/// The drive a path is on (`C:`), or the path itself where there are no drive letters.
fn drive(path: &Path) -> String {
    #[cfg(unix)]
    if let Some(volume) = volume_of(path) {
        return volume.to_string_lossy().into_owned();
    }
    let text = path.to_string_lossy();
    match text.get(..2) {
        Some(d) if d.ends_with(':') => d.to_ascii_uppercase(),
        _ => text.into_owned(),
    }
}

/// The mount point of the volume `path` is on (its nearest existing folder's, walking up while the device stays the same):
/// two folders of one disk are one disk, as `C:` is on Windows.
#[cfg(unix)]
pub(crate) fn volume_of(path: &Path) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let mut at = path.ancestors().find(|p| p.exists())?.canonicalize().ok()?;
    let device = std::fs::metadata(&at).ok()?.dev();
    while let Some(parent) = at.parent() {
        if std::fs::metadata(parent).ok()?.dev() != device {
            break;
        }
        at = parent.to_path_buf();
    }
    Some(at)
}

impl Host for ControllerHost {
    fn authority(&self) -> Authority {
        let enabled = self.ctl.upgrade().is_some_and(|ctl| ctl.with_settings(|s| s.experimental.vrchat_bridge));
        self.who(|who| Authority { generation: who.here.then_some(who.generation), allowed: who.here && who.grant.allowed(Instant::now()), enabled })
    }

    fn confirm_grant(&self) -> anyhow::Result<bool> {
        let ctl = self.ctl.upgrade().ok_or_else(|| anyhow::anyhow!("the app is closing"))?; // i18n: not shown (read only for whether it failed: features.rs Grant::answered)
        let generation = self.who(|who| who.generation);
        let (api, token) = ctl.vrchat_identity().ok_or_else(|| anyhow::anyhow!("signed out"))?; // i18n: not shown (read only for whether it failed: features.rs Grant::answered)
        let answer = api.member_feature(&token, orbiters_core::features::VRCHAT_BRIDGE);
        self.who(|who| {
            // Of an account since left: dropped.
            if who.generation == generation {
                who.grant.answered(&answer, Instant::now());
            }
        });
        answer
    }

    fn turn_off(&self) {
        if let Some(ctl) = self.ctl.upgrade() {
            ctl.update_settings(|s| s.experimental.vrchat_bridge = false);
        }
    }

    fn state(&self) -> State {
        let Ok(ctl) = self.ctl() else { return State::default() };
        let snap = ctl.view();
        self.note_recording(&ctl, snap.capture.session_dir.as_deref());
        let world = &snap.vrchat.world;
        let stats = snap.capture.stats.as_ref();
        let persons = ctl.sides.person_target().map(|t| {
            let driver = match t.driver {
                Driver::Person => DrivenBy::Person,
                // An agent's on the default profile: named as it is everywhere.
                Driver::Main => DrivenBy::Agent("main".into()), // i18n: not shown (the session's name)
                Driver::Session(id) => DrivenBy::Agent(id),
                Driver::Left => DrivenBy::Left,
            };
            (t.pid, driver)
        });
        State {
            followed: Followed {
                running: snap.vrchat.running,
                pid: snap.vrchat.pid,
                log_found: snap.vrchat.log_found,
                log: world.log_file.clone(),
                world_id: world.world_id.clone(),
                world_name: world.world_name.clone(),
                instance: world.instance.clone(),
                in_world: world.in_world,
                local_player: world.local_player.clone(),
                // The avatar's first switch comes before the log says who the player is: then only the list by player has it.
                avatar_name: world.avatar_name.clone().or_else(|| world.local_player.as_ref().and_then(|me| world.avatars.get(me).cloned())),
                others: world.others(),
                speed: snap.vrchat.motion.map(|m| m.speed),
            },
            osc_found: snap.osc.vrchat_found,
            osc: match ctl.with_osc(|o| o.vrchat_target()) {
                None => OscTarget::Off,
                Some(None) => OscTarget::NotFound,
                Some(Some(at)) => OscTarget::At(at),
            },
            camera_pose_known: ctl.camera_pose_known(),
            vrchat_user: snap.vrchat_login.user.as_ref().map(|u| (u.id.clone(), u.display_name.clone())),
            capture: CaptureSeen {
                state: serde_json::to_value(snap.capture.state).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(),
                session: snap.capture.session_dir.clone(),
                frames: stats.map_or(0, |s| s.frames),
                keyframes: stats.map_or(0, |s| s.keyframes),
                no_strip: snap.capture.no_strip.map(|n| n.message_english().to_string()),
                error: snap.capture.error.clone(),
            },
            capturing: snap.is_capturing(),
            reconstruction: snap.reconstruction.as_ref().map(|job| ReconstructionSeen {
                session: job.session_dir.clone(),
                stage: format!("{:?}", job.stage).to_lowercase(),
                progress: job.progress,
            }),
            queue: (*snap.reconstruct_queue).clone(),
            queue_waits_for: ctl.reconstruction_waits_for().to_string(),
            steamvr: snap.steamvr.running,
            games: snap
                .vrchat
                .runs
                .iter()
                .map(|r| GameSeen {
                    pid: r.pid,
                    profile: r.profile,
                    account: r.account.clone(),
                    world: r.world.clone(),
                    desktop: r.desktop,
                    camera: r.camera,
                    driver: driven_by(&r.driver),
                    target: r.target,
                    chosen: r.chosen,
                })
                .collect(),
            left: ctl.sides.roster().into_iter().filter(|r| r.driver == Driver::Left).map(|r| r.pid).collect(),
            owned: ctl
                .sides
                .marks()
                .into_iter()
                .map(|m| OwnedGame { session: m.session, profile: m.profile, osc_in: m.osc_in, osc_out: m.osc_out, pid: m.pid, log: m.log, query: m.query })
                .collect(),
            main: ctl.sides.main_pid(),
            chosen: ctl.sides.chosen(),
            persons,
            games_known: ctl.sides.roster_known(),
            lent: ctl.sides.lent().map(|m| m.session),
            captures: ctl.with_settings(|s| s.sessions_dir.clone()),
            limits: ctl.with_settings(|s| Limits { sessions: s.experimental.vrchat_bridge_sessions, vr_sandbox: s.experimental.vrchat_bridge_vr_sandbox.clone() }),
        }
    }

    fn worlds(&self, query: &WorldQuery, page: usize) -> Result<WorldPage, Refusal> {
        let ctl = self.authorised()?;
        let list = match query {
            WorldQuery::Visited => {
                let history = orbiters_core::visited::History::load(&orbiters_core::visited::history_file());
                let mut worlds: Vec<(&String, &orbiters_core::visited::WorldVisits)> = history.worlds.iter().collect();
                worlds.sort_by_key(|(_, w)| std::cmp::Reverse(w.last()));
                let more = worlds.len() > (page + 1) * WORLDS_A_PAGE;
                let worlds = worlds
                    .into_iter()
                    .skip(page * WORLDS_A_PAGE)
                    .take(WORLDS_A_PAGE)
                    .map(|(id, w)| WorldCard { id: id.clone(), name: w.name.clone().unwrap_or_default(), author: None, occupants: None, last_visit: w.last() })
                    .collect();
                return Ok(WorldPage { worlds, more });
            }
            WorldQuery::List(list) => list,
        };
        let found = ctl.vrchat_source().worlds(list, page).map_err(|e| Refusal::Vrchat(vrchat_refusal(&e)))?;
        let worlds = found
            .items
            .into_iter()
            .map(|f| WorldCard { id: f.world.world_id.clone(), name: f.world.name.clone(), author: f.world.author_name.clone(), occupants: f.occupants, last_visit: None })
            .collect();
        Ok(WorldPage { worlds, more: found.more })
    }

    fn world_groups(&self) -> Result<Vec<(String, String)>, Refusal> {
        self.authorised()?.vrchat_source().favorite_world_groups().map_err(|e| Refusal::Vrchat(vrchat_refusal(&e)))
    }

    fn create_private_instance(&self, world: &str, region: &str) -> Result<String, Refusal> {
        let ctl = self.authorised()?;
        let generation = self.who(|who| who.generation);
        let instance = ctl.vrchat_source().create_private_instance(world, region).map_err(|e| Refusal::Vrchat(vrchat_refusal(&e)))?;
        let mut made = self.made.lock().unwrap();
        made.push_back((generation, world.to_string(), instance.clone()));
        while made.len() > MADE_KEPT {
            made.pop_front();
        }
        Ok(instance)
    }

    fn reserve_start(&self, ask: StartAsk) -> Result<StartLease, Refusal> {
        let ctl = self.authorised()?;
        match ask {
            StartAsk::Main { profile, vr } => {
                // Claimed like Home's starts, under the same lock: never a second VRChat on a profile one is starting on.
                let mode = if vr { orbiters_core::launcher::LaunchMode::Vr } else { orbiters_core::launcher::LaunchMode::Desktop };
                let _started = ctl.launcher_started_lock();
                ctl.launcher_claim_unattended(profile, mode).map(|id| StartLease { kind: LeaseKind::Claim(id) }).map_err(|_| Refusal::StartUnderWay)
            }
            StartAsk::Beside { profile } => {
                // Never onto a profile Orbiters' Home (or Go there) is starting a VRChat on: checked under their start lock,
                // which Home holds from its look at the marks to its own claim (REQUEST15 fix B4). The mark, put before
                // this, is what keeps Home off it from here.
                if !ctl.sides.marks().iter().any(|m| m.profile == profile) {
                    return Err(Refusal::NotOwned);
                }
                let _started = ctl.launcher_started_lock();
                if ctl.launcher_profile_barred(profile) {
                    return Err(Refusal::StartUnderWay);
                }
                ctl.sides.launching(true);
                Ok(StartLease { kind: LeaseKind::Beside })
            }
            StartAsk::Shared { own } => self
                .mac(|mac| {
                    // The program must have what is relied on before anything is made for a start.
                    fit(mac)?;
                    let own = own.filter(|id| self.launches.lock().unwrap().contains(id));
                    // Reserved, not only looked at: from here no other start (Home's) is made until this one is or is given back.
                    mac.play().reserve(mac.library(), own).map(|token| StartLease { kind: LeaseKind::Shared(token) }).map_err(refused)
                })
                .unwrap_or(Err(Refusal::NotHere)),
        }
    }

    fn abandon_start(&self, lease: StartLease) {
        match lease.kind {
            LeaseKind::Claim(id) => {
                if let Some(ctl) = self.ctl.upgrade() {
                    ctl.launcher_unclaim(id);
                }
            }
            LeaseKind::Beside => {
                if let Some(ctl) = self.ctl.upgrade() {
                    ctl.sides.launching(false);
                }
            }
            LeaseKind::Shared(token) => {
                self.mac(|mac| mac.play().unreserve(token));
            }
        }
    }

    fn commit_start(&self, lease: Option<StartLease>, to: &Destination) -> Result<u64, Refusal> {
        let ctl = self.authorised()?;
        let token = match lease.map(|l| l.kind) {
            Some(LeaseKind::Shared(token)) => Some(token),
            None => None,
            Some(_) => return Err(Refusal::NotOwned),
        };
        // Only home, or an instance made here for the add-on, under the account there is now.
        let generation = self.who(|who| who.generation);
        if !to.world_id.is_empty() && !self.made.lock().unwrap().iter().any(|(g, world, instance)| *g == generation && *world == to.world_id && *instance == to.instance) {
            return Err(Refusal::NotOwned);
        }
        let machine = ctl.launcher_machine_now();
        let mac = machine.as_mac().ok_or(Refusal::NotSetUp)?;
        // The same lock Home's Play starts under.
        let _started = ctl.launcher_started_lock();
        fit(mac)?;
        let id = mac.start_launch_reserved(&arguments(to), token).map_err(refused)?;
        self.launches.lock().unwrap().push(id);
        Ok(id)
    }

    fn start_ready(&self) -> Option<Duration> {
        self.mac(|mac| {
            // The add-on's own last game, closed just now: its end being finalized.
            if mac.play().attached().is_some() {
                return Some(Duration::from_millis(500));
            }
            match mac.play().gate(mac.library()) {
                Ok(wait) => wait,
                Err(_) => Some(Duration::from_secs(1)),
            }
        })
        .flatten()
    }

    fn launch(&self, id: u64) -> Option<LaunchSeen> {
        if !self.launches.lock().unwrap().contains(&id) {
            return None;
        }
        self.mac(|mac| mac.play().launch(id)).flatten().map(|l| LaunchSeen {
            id: l.id,
            launcher: l.launcher,
            session: l.session,
            running: l.running,
            ended: l.ended,
            failure: l.failure.map(|f| f.words),
            over: l.over,
        })
    }

    fn close_launch(&self, id: u64) -> Result<(), Refusal> {
        // Closing what it started is allowed whatever was turned off since.
        let launch = self.launch(id).ok_or(Refusal::GameGone)?;
        let session = launch.session.ok_or_else(|| Refusal::CloseFailed("The engine did not say which Game session runs this VRChat, so nothing was asked to close.".into()))?; // i18n: not shown (an AI client reads it)
        let program = self.mac(|mac| mac.program()).flatten().ok_or(Refusal::NotSetUp)?;
        let args = quit_command(obelisk::program_version(&program).as_deref(), &session)?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut code = None;
        let ran = super::obelisk_cli::run_for(&program, &args, QUIT_LIMIT, |line| {
            if let Some(c) = serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| (v["event"] == "error").then(|| v["code"].as_str().map(str::to_owned)).flatten()) {
                code = Some(c);
            }
        });
        match (ran, code.as_deref()) {
            (_, Some("not_running")) => Ok(()),
            (_, Some("other_session")) => Err(Refusal::NotOwned),
            (_, Some(other)) => Err(Refusal::CloseFailed(format!("The engine did not take the request to quit: {other}."))), // i18n: not shown (an AI client reads it)
            (Err(e), None) => Err(Refusal::CloseFailed(format!("The engine could not be asked to quit VRChat: {e}"))), // i18n: not shown (an AI client reads it)
            (Ok(()), None) => Ok(()),
        }
    }

    fn running_games(&self) -> Vec<u32> {
        self.ctl.upgrade().map(|c| c.launcher_machine_now().running().into_iter().map(|(pid, _)| pid).collect()).unwrap_or_default()
    }

    fn report_game(&self, game: OwnedGame) {
        let Ok(ctl) = self.authorised() else { return };
        // A profile of its own with that profile's ports, and its process only as its own log proves it: a person's VRChat
        // can never be reported away from them.
        if head::ports_of(game.profile) != Some((game.osc_in, game.osc_out)) {
            return;
        }
        let proven = game.log.as_ref().is_some_and(|log| {
            let mut verified = self.verified.lock().unwrap();
            if verified.iter().any(|(l, p)| l == log && *p == game.profile) {
                return true;
            }
            let own = head::complete_args(&head::read_head(log, 64 * 1024)).is_some_and(|args| head::started_for(&args, game.profile, (game.osc_in, game.osc_out)));
            if own {
                if verified.len() > 64 {
                    verified.clear();
                }
                verified.push((log.clone(), game.profile));
            }
            own
        });
        ctl.sides.put(SideMark {
            session: game.session,
            profile: game.profile,
            osc_in: game.osc_in,
            osc_out: game.osc_out,
            pid: game.pid.filter(|_| proven),
            log: game.log.filter(|_| proven),
            query: game.query.filter(|q| proven && q.ip().is_loopback()),
        });
    }

    fn relinquish_game(&self, session: &str) {
        if let Some(ctl) = self.ctl.upgrade() {
            ctl.sides.remove(session);
        }
    }

    fn rename_game(&self, from: &str, to: &str) {
        let Some(ctl) = self.ctl.upgrade() else { return };
        let lent = ctl.sides.lent().is_some_and(|m| m.session == from);
        let mark = ctl.sides.marks().into_iter().find(|m| m.session == from);
        ctl.sides.remove(from);
        if let Some(mark) = mark {
            ctl.sides.put(SideMark { session: to.to_string(), ..mark });
        }
        if lent {
            ctl.sides.lend(Some(to));
        }
    }

    fn expect_game(&self, starting: bool) {
        if let Some(ctl) = self.ctl.upgrade() {
            if !starting || self.authorised().is_ok() {
                ctl.sides.launching(starting);
            }
        }
    }

    fn set_main_game(&self, pid: Option<u32>) {
        if let Some(ctl) = self.ctl.upgrade() {
            ctl.sides.set_main(pid);
        }
    }

    fn start_capture(&self, length: Photo3dLength, mode: PictureMode) -> Result<u64, Refusal> {
        let ctl = self.authorised()?;
        self.receipts.lock().unwrap().begin();
        let number = ctl.take_3d_picture_of(length, mode).map_err(|e| {
            let said = e.to_string();
            if said.contains(orbiters_n4n0::platform::CAMERA_CLOSED) {
                Refusal::CameraClosed
            } else {
                Refusal::CaptureFailed(said)
            }
        })?;
        *self.recording.lock().unwrap() = Some(number);
        Ok(number)
    }

    fn stop_capture(&self, recording: u64) {
        if let Ok(ctl) = self.ctl() {
            if let Err(e) = ctl.stop_capture(super::StopOf::Recording(recording)) {
                eprintln!("the add-on stopped a recording: {e:#}");
            }
        }
    }

    fn lend_camera(&self, ask: LoanAsk) -> Result<(), Refusal> {
        let ctl = self.authorised()?;
        // The app's own record of it: one it does not know, or knows as another process, is lent nothing.
        let mark = ctl.sides.marks().into_iter().find(|m| m.session == ask.session && m.pid == Some(ask.pid)).ok_or(Refusal::NotOwned)?;
        // The person chose this very VRChat for their own pictures: theirs while they keep it chosen.
        if ctl.sides.chosen() == Some(ask.pid) {
            return Err(Refusal::ChosenByPerson);
        }
        // The add-on's VRChat on the default profile is its own: borrowed from it while it records nothing. With the roster
        // known, a VRChat left running (its marks) is never counted as the person's.
        let (sides, main) = (ctl.sides.side_pids(), ctl.sides.main_pid());
        let persons = match ctl.sides.person_target() {
            Some(t) => t.driver != Driver::Main,
            None => !ctl.sides.roster_known() && orbiters_booster::vrchat::pids().iter().any(|p| !sides.contains(p) && Some(*p) != main),
        };
        if persons {
            return Err(Refusal::PersonsVrchat);
        }
        if !matches!(ctl.view().capture.state, CaptureState::Idle) {
            return Err(Refusal::Recording);
        }
        if !ctl.sides.lend(Some(&ask.session)) {
            return Err(Refusal::Lent);
        }
        ctl.lend_vrchat(Some(SideMark { query: Some(ask.query), ..mark }), Some(ask.values));
        *ctl.camera_loan_ends.lock().unwrap() = Some(Instant::now() + LOAN_LASTS);
        Ok(())
    }

    fn return_camera(&self, session: &str) {
        if let Some(ctl) = self.ctl.upgrade() {
            if ctl.sides.lent().is_some_and(|m| m.session == session) {
                ctl.take_camera_back();
            }
        }
    }

    fn hold_reconstructions(&self, hold: bool) {
        let Ok(ctl) = self.ctl() else { return };
        let held = hold && self.authorised().is_ok();
        *ctl.reconstructions_held_until.lock().unwrap() = held.then(|| Instant::now() + HOLD_LASTS);
        if !held {
            ctl.next_reconstruction();
        }
    }

    fn camera_open(&self) -> Option<bool> {
        self.ctl().ok()?.camera_open()
    }

    fn capture_kit(&self) -> Option<bool> {
        self.ctl().ok()?.worn_avatar_has_kit()
    }

    fn camera_pose(&self) -> Option<[f32; 6]> {
        self.ctl().ok()?.camera_pose()
    }

    fn camera_placed(&self, pose: [f32; 6]) {
        if pose.iter().all(|v| v.is_finite()) {
            if let Ok(ctl) = self.authorised() {
                ctl.camera_placed(pose);
            }
        }
    }

    fn reconstruction_failed(&self, capture: &CaptureId) -> Option<String> {
        let ctl = self.ctl().ok()?;
        let dir = ctl.with_settings(|s| s.sessions_dir.clone()).join(capture.name());
        let failures = ctl.reconstruction_failures.lock().unwrap();
        failures.get(&dir).cloned()
    }

    fn environment(&self) -> EnvironmentSeen {
        let server = self.server();
        let other = if server == Server::Development { Server::Production } else { Server::Development };
        let ctl = self.ctl.upgrade();
        // The account the app read for this environment (its account thread reads the other one within half a second of a switch).
        let account = ctl.as_ref().and_then(|c| c.feedback_account()).filter(|(s, _, _)| *s == server).map(|(_, name, id)| (name, id));
        EnvironmentSeen {
            development: server == Server::Development,
            server: server.api().to_string(),
            website: server.website().to_string(),
            account,
            other_signed_in: account::modified(other).is_some(),
            labels_pending: ctl.map_or(0, |c| c.feedback_pending()),
        }
    }

    fn set_environment(&self, development: bool) -> Result<(), Refusal> {
        let ctl = self.authorised()?;
        let waiting = ctl.feedback_pending();
        if waiting > 0 {
            return Err(Refusal::LabelsWaiting(waiting));
        }
        if self.pacer.busy() {
            return Err(Refusal::Publishing);
        }
        ctl.update_settings(|s| s.development = development);
        Ok(())
    }

    fn publish(&self, capture: &CaptureId, world_id: &str, world_name: &str, public: bool) -> Result<(), Refusal> {
        let ctl = self.authorised()?;
        let dir = self.own_folder(&ctl, capture)?;
        let server = self.server();
        let mut entry = super::shares::session_entry(&dir, server).ok_or(Refusal::NotACapture)?;
        // Attached to the world it was taken in, whatever was asked; only one that does not say is told.
        if entry.world_id.is_empty() {
            entry.world_id = world_id.to_string();
            entry.world_name = world_name.to_string();
        }
        self.pacer.add(Job { dir, server, entry, public });
        Ok(())
    }

    fn published(&self, capture: &CaptureId) -> PublishSeen {
        let Ok(ctl) = self.ctl() else { return PublishSeen::None };
        let dir = ctl.with_settings(|s| s.sessions_dir.clone()).join(capture.name());
        let server = self.server();
        let mine = self.pacer.seen(&dir);
        if let Some((s, seen)) = &mine {
            if *s == server && !matches!(seen, PublishSeen::Done { .. }) {
                return seen.clone();
            }
        }
        // The upload records of this computer: what was published before, for the add-on or by the person.
        match super::shares::uploads(server).into_iter().find(|(path, item)| *path == dir && item.kind == Kind::Capture) {
            Some((_, item)) => super::paced_publish::done(server, &item),
            None => match mine {
                Some((s, seen)) if s == server => seen,
                _ => PublishSeen::None,
            },
        }
    }

    fn free_capture(&self, capture: &CaptureId, everything: bool) -> Result<u64, Refusal> {
        let ctl = self.authorised()?;
        let dir = self.own_folder(&ctl, capture)?;
        let snap = ctl.view();
        // Never what is being written, made or sent.
        if snap.capture.session_dir.as_deref() == Some(dir.as_path()) && !matches!(snap.capture.state, CaptureState::Idle) {
            return Err(Refusal::Recording);
        }
        if snap.reconstruction.as_ref().is_some_and(|job| job.session_dir == dir) || snap.reconstruct_queue.contains(&dir) {
            return Err(Refusal::Failed("Its reconstruction needs these files.".into())); // i18n: not shown (an AI client reads it)
        }
        let published = self.published(capture);
        if matches!(published, PublishSeen::Running { .. } | PublishSeen::RateLimited { .. }) {
            return Err(Refusal::Publishing);
        }
        let made = orbiters_core::reconstruction::read_report(&dir).is_some();
        let stats = orbiters_core::bundle::read_manifest(&dir).map(|m| m.stats).ok();
        let nothing_to_publish = self.reconstruction_failed(capture).is_some() || stats.is_some_and(|s| s.frames > 0 && s.keyframes == 0);
        if !everything && !made {
            return Err(Refusal::Failed("Its 3D view is not made, so its recording is all it has.".into())); // i18n: not shown (an AI client reads it)
        }
        if everything && !nothing_to_publish && !matches!(published, PublishSeen::Done { .. }) {
            return Err(Refusal::Failed("It is not published: deleting it whole would lose it.".into())); // i18n: not shown (an AI client reads it)
        }
        crate::upload_prep::forget(&dir);
        let result = if everything {
            // Its gallery card on Orbiters shows the picture Orbiters keeps of it: never deleted before that is there.
            let problems = super::shares::keep_pictures_on_orbiters(&dir);
            if !problems.is_empty() {
                return Err(Refusal::KeptFiles(problems.join("; ")));
            }
            orbiters_core::cleanup::delete_session(&dir, &mut |_| {})
        } else {
            orbiters_core::cleanup::drop_recording(&dir, &mut |_| {})
        };
        ctl.bump_library();
        result.map_err(|e| Refusal::Failed(format!("{e:#}")))
    }

    fn capture_size(&self, capture: &CaptureId) -> u64 {
        self.ctl().ok().and_then(|ctl| self.folder(&ctl, capture).ok()).map_or(0, |dir| orbiters_core::bundle::folder_size(&dir))
    }

    fn disks(&self) -> Vec<DiskSeen> {
        let captures = self.ctl.upgrade().map(|c| c.with_settings(|s| s.sessions_dir.clone())).unwrap_or_default();
        let mut disks: Vec<DiskSeen> = Vec::new();
        for (path, holds) in [(captures, "pictures"), (orbiters_core::paths::config_dir(), "app")] {
            if path.as_os_str().is_empty() {
                continue;
            }
            let name = drive(&path);
            if let Some(d) = disks.iter_mut().find(|d| d.drive == name) {
                d.holds.push(holds);
                continue;
            }
            let free = orbiters_projects::size::free_space(&path).unwrap_or(0);
            disks.push(DiskSeen { drive: name, free_gb: (free as f64 / 1e8).round() / 10.0, holds: vec![holds] });
        }
        disks
    }

    fn feedback_account(&self) -> Option<FeedbackAccount> {
        let (server, name, id) = self.ctl.upgrade()?.feedback_account()?;
        Some(FeedbackAccount { server: server.api().to_string(), development: server == Server::Development, name, id })
    }

    fn feedback_show(&self, world: &str) {
        if let Ok(ctl) = self.authorised() {
            ctl.world_feedback_ask(FeedbackAsk::Show { world: world.to_string() });
        }
    }

    fn feedback(&self, world: &str) -> WorldFeedback {
        self.ctl.upgrade().map(|ctl| ctl.world_feedback.lock().unwrap().feedback_of(&world.to_ascii_lowercase())).unwrap_or_default()
    }

    fn label(&self, world: &str, label: &str, on: bool, reason: Option<String>) -> Result<(), Refusal> {
        let ctl = self.authorised()?;
        // The labels the worlds page offers, on a world: nothing else of the feedback is the add-on's to give.
        let offered = orbiters_contracts::world_feedback::labels().iter().any(|l| l.id == label);
        let world = world.to_ascii_lowercase();
        if !offered || !orbiters_core::vrchat_log::is_world_id(&world) {
            return Err(Refusal::NotOwned);
        }
        ctl.world_feedback_ask(FeedbackAsk::Label { world, label: label.to_string(), on, text: reason });
        Ok(())
    }

    fn share_pictures(&self, world_id: String, world_name: String, pictures: Vec<PathBuf>) -> Result<(), Refusal> {
        let ctl = self.authorised()?;
        let theirs: Vec<PathBuf> = world(&ctl, &world_id).map(|w| w.shots.iter().filter_map(|s| std::fs::canonicalize(&s.path).ok()).collect()).unwrap_or_default();
        if pictures.is_empty() || !pictures.iter().all(|p| std::fs::canonicalize(p).is_ok_and(|p| theirs.contains(&p))) {
            return Err(Refusal::NotOfThisWorld);
        }
        ctl.upload_pictures(world_id, world_name, pictures).map_err(|e| Refusal::Failed(format!("{e:#}")))
    }

    fn share_preview(&self, world_id: String, world_name: String, capture: PathBuf) -> Result<(), Refusal> {
        let ctl = self.authorised()?;
        let theirs = world(&ctl, &world_id).is_some_and(|w| w.sessions.iter().any(|s| std::fs::canonicalize(&s.dir).ok().is_some_and(|d| std::fs::canonicalize(&capture).is_ok_and(|c| c == d))));
        if !theirs {
            return Err(Refusal::NotOfThisWorld);
        }
        ctl.upload_preview(world_id, world_name, capture).map_err(|e| Refusal::Failed(format!("{e:#}")))
    }

    fn uploads(&self, world_id: &str) -> serde_json::Value {
        let Ok(ctl) = self.ctl() else { return serde_json::Value::Null };
        let view = ctl.view();
        serde_json::to_value(view.uploads.iter().filter(|u| u.world_id == world_id).collect::<Vec<_>>()).unwrap_or_default()
    }

    fn world_here(&self, world_id: &str) -> serde_json::Value {
        let Ok(ctl) = self.ctl() else { return serde_json::Value::Null };
        let Some(world) = world(&ctl, world_id) else {
            return serde_json::json!({ "name": null, "captures": [], "pictures": 0 });
        };
        serde_json::json!({
            "name": world.name,
            "captures": world.sessions.iter().map(|s| serde_json::json!({
                "dir": s.dir,
                "recorded_utc": s.manifest.created_utc,
                "splats": s.reconstruction.as_ref().map(|r| r.gaussians),
            })).collect::<Vec<_>>(),
            "pictures": world.shots.len(),
            // The pictures that may be shared: these only.
            "picture_files": world.shots.iter().take(500).map(|s| s.path.clone()).collect::<Vec<_>>(),
            "pictures_folder": world.shots.first().and_then(|s| s.path.parent().map(Path::to_path_buf)),
        })
    }

    fn projects_changed(&self) {
        if let Some(ctl) = self.ctl.upgrade() {
            ctl.update(|s| s.projects_changed = s.projects_changed.wrapping_add(1));
        }
    }

    fn receipt(&self, capture: &CaptureId) -> Option<bool> {
        let dir = self.ctl().ok()?.with_settings(|s| s.sessions_dir.clone()).join(capture.name());
        let receipts = self.receipts.lock().unwrap();
        receipts.says(capture, taken(&dir))
    }
}

fn world(ctl: &Controller, world_id: &str) -> Option<crate::worlds::VisitedWorld> {
    let sessions_dir = ctl.with_settings(|s| s.sessions_dir.clone());
    // A test has no worlds of its own: the person's pictures are never read for one.
    let worlds = if cfg!(test) { Vec::new() } else { crate::worlds::load(&sessions_dir) };
    worlds.into_iter().find(|w| w.id == world_id)
}

impl Controller {
    /// Starts the add-on, or what stands in its place (the tray service: never the window's process, nor tests). Nothing
    /// acts until the server says yes for the account and Settings has it on.
    pub fn start_bridge(self: &Shared) {
        let host = Arc::new(ControllerHost::new(Arc::downgrade(self), Some(orbiters_core::paths::config_dir().join("addon-captures.json"))));
        let ctl = Arc::downgrade(self);
        let addon = crate::addon::start(
            host,
            Box::new(move |status| {
                if let Some(ctl) = ctl.upgrade() {
                    ctl.update_if(|s| {
                        let changed = s.bridge != status;
                        if changed {
                            s.bridge = status;
                        }
                        changed
                    });
                }
            }),
        );
        *self.addon.lock().unwrap() = addon;
    }

    /// What Settings asks of the add-on.
    pub fn bridge_command(&self, command: Command) {
        let addon = self.addon.lock().unwrap().clone();
        if let Some(addon) = addon {
            addon.command(command);
        }
    }

    /// The app quits: what the add-on holds is released while OSC still works.
    pub fn stop_bridge(&self) {
        let addon = self.addon.lock().unwrap().take();
        if let Some(addon) = addon {
            addon.shutdown();
        }
    }

    /// Whether VRChat told where its camera is: a 3D picture starts from there.
    pub(super) fn camera_pose_known(&self) -> bool {
        let osc = self.osc_values.lock().unwrap();
        osc.latest.get(super::burst::POSE).is_some_and(|(values, _)| {
            let floats = super::burst::floats(values);
            floats.len() == 6 && floats.iter().any(|f| *f != 0.0)
        })
    }

    /// VRChat's camera was put at `pose`: a 3D picture starts from there, whether or not VRChat says it back (it says where
    /// its camera is when it moves; what it does for a pose sent to it is not measured).
    pub(super) fn camera_placed(&self, pose: [f32; 6]) {
        let values = pose.iter().map(|v| orbiters_core::osc::OscValue::Float(*v)).collect();
        self.osc_values.lock().unwrap().latest.record(super::burst::POSE.to_string(), values, orbiters_core::clock::now_ns());
    }
}

#[cfg(test)]
impl ControllerHost {
    /// A test's host: the account `identity` signed in, granted, and the person has it on.
    pub(super) fn granted(ctl: &Shared, identity: &str) -> Self {
        let host = Self::new(Arc::downgrade(ctl), None);
        *host.stand_in.lock().unwrap() = Some(("https://test/".into(), identity.into()));
        ctl.update(|s| s.settings.experimental.vrchat_bridge = true);
        host.who(|who| who.grant.answered(&Ok(true), Instant::now()));
        host
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::VrchatRun;

    const WORLD: &str = "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b";

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-addon-host-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn controller(captures: &Path) -> Shared {
        Controller::new(orbiters_core::settings::Settings { sessions_dir: captures.to_path_buf(), ..Default::default() })
    }

    fn run(pid: u32, profile: u32, osc_in: u16, driver: Driver) -> VrchatRun {
        VrchatRun { pid, started_s: 10, profile, profile_known: true, log: None, osc_in, query: None, account: None, world: None, desktop: Some(true), camera: None, driver }
    }

    fn game(session: &str, profile: u32) -> OwnedGame {
        let (osc_in, osc_out) = head::ports_of(profile).unwrap_or((9000, 9001));
        OwnedGame { session: session.into(), profile, osc_in, osc_out, pid: None, log: None, query: None }
    }

    /// A VRChat's log whose command line is a start beside others on `profile`.
    fn log(dir: &Path, profile: u32) -> PathBuf {
        let path = dir.join(format!("output_log_{profile}.txt"));
        let (osc_in, osc_out) = head::ports_of(profile).unwrap();
        std::fs::write(&path, format!("t Debug      -  Launching with args: 3\nt Debug      -  Arg: VRChat.exe\nt Debug      -  Arg: --profile={profile}\nt Debug      -  Arg: {}\n", head::osc_arg(osc_in, osc_out))).unwrap();
        path
    }

    /// Every request with an effect, and what it answers.
    fn effects(host: &ControllerHost) -> Vec<(&'static str, Option<Refusal>)> {
        let capture = CaptureId::named("no-such-capture").unwrap();
        let home = Destination { world_id: String::new(), instance: String::new(), width: 1280, height: 720, profile: None };
        vec![
            ("create_private_instance", host.create_private_instance("not a world", "eu").err()),
            ("worlds", host.worlds(&WorldQuery::Visited, 9_999).err()),
            ("reserve_start", host.reserve_start(StartAsk::Beside { profile: 3 }).err()),
            ("commit_start", host.commit_start(None, &home).err()),
            ("start_capture", host.start_capture(Photo3dLength::Quick, PictureMode::World).err()),
            ("lend_camera", host.lend_camera(LoanAsk { session: "p1-x".into(), pid: 1, query: ([127, 0, 0, 1], 1).into(), values: Default::default() }).err()),
            ("set_environment", host.set_environment(true).err()),
            ("publish", host.publish(&capture, WORLD, "W", true).err()),
            ("free_capture", host.free_capture(&capture, true).err()),
            ("label", host.label(WORLD, "no-such-label", true, None).err()),
            ("share_pictures", host.share_pictures(WORLD.into(), "W".into(), vec!["x.png".into()]).err()),
            ("share_preview", host.share_preview(WORLD.into(), "W".into(), "x".into()).err()),
        ]
    }

    /// The person's word first: signed out, not granted, or off in Settings, nothing is done; with all three, each is
    /// answered for what was asked.
    #[test]
    fn nothing_with_an_effect_is_done_without_the_account_the_grant_and_the_person_s_switch() {
        let dir = folder("authority");
        let ctl = controller(&dir);
        let refused_all = |host: &ControllerHost, why: &str| {
            for (request, answer) in effects(host) {
                assert_eq!(answer, Some(Refusal::NotAuthorised), "{why}: {request}");
            }
            host.report_game(game("p1-x", 1));
            host.expect_game(true);
            host.hold_reconstructions(true);
            host.camera_placed([1.0; 6]);
            host.feedback_show(WORLD);
            assert!(ctl.sides.marks().is_empty(), "{why}: no game is taken note of");
            assert!(ctl.reconstructions_held_until.lock().unwrap().is_none(), "{why}: nothing is held");
            assert_eq!(ctl.camera_pose(), None, "{why}: the camera's place is the person's");
        };
        let host = ControllerHost::new(Arc::downgrade(&ctl), None);
        refused_all(&host, "signed out");
        let host = ControllerHost::granted(&ctl, "a");
        ctl.update(|s| s.settings.experimental.vrchat_bridge = false);
        refused_all(&host, "off in Settings");
        ctl.update(|s| s.settings.experimental.vrchat_bridge = true);
        let first = host.authority();
        assert!(first.allowed && first.enabled);
        // Another account: what was granted to the last one is over.
        *host.stand_in.lock().unwrap() = Some(("https://test/".into(), "b".into()));
        let second = host.authority();
        assert!(second.generation != first.generation && second.generation.is_some() && !second.allowed);
        refused_all(&host, "another account, not granted");
        // Nobody for a moment (the account being read again): nothing is done, and it is the same one after.
        host.who(|who| who.grant.answered(&Ok(true), Instant::now()));
        let b = host.stand_in.lock().unwrap().take();
        assert_eq!((host.authority().generation, host.authority().allowed), (None, false));
        refused_all(&host, "nobody");
        *host.stand_in.lock().unwrap() = b;
        assert_eq!((host.authority().generation, host.authority().allowed), (second.generation, true));
        host.who(|who| who.grant.answered(&Ok(true), Instant::now()));
        assert!(host.authority().allowed);
        host.who(|who| who.grant.answered(&Ok(false), Instant::now()));
        refused_all(&host, "the server says no");
        host.who(|who| who.grant.answered(&Ok(true), Instant::now()));
        // Granted, each is answered for what was asked (those that would reach VRChat, Orbiters or a folder are not made here).
        assert_eq!(host.reserve_start(StartAsk::Beside { profile: 3 }), Err(Refusal::NotOwned));
        assert_eq!(host.publish(&CaptureId::named("no-such-capture").unwrap(), WORLD, "W", true), Err(Refusal::NotACapture));
        assert_eq!(host.label(WORLD, "no-such-label", true, None), Err(Refusal::NotOwned));
        host.camera_placed([f32::NAN; 6]);
        assert_eq!(ctl.camera_pose(), None, "not a place");
        host.camera_placed([1.0; 6]);
        assert_eq!(ctl.camera_pose(), Some([1.0; 6]));
        // The state it reads holds no secret of the account's.
        let said = format!("{:?} {:?}", host.state(), host.authority());
        assert!(!said.contains("https://test/") && !said.contains("\"b\""), "{said}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Starts are arbitrated with Home's: a profile one is starting on is never taken by the other, and a start given back
    /// frees it.
    #[test]
    fn a_start_reserved_holds_homes_off_its_profile_until_given_back() {
        use orbiters_core::launcher::LaunchMode;
        let dir = folder("starts");
        let ctl = controller(&dir);
        let host = ControllerHost::granted(&ctl, "a");
        let lease = host.reserve_start(StartAsk::Main { profile: 0, vr: false }).unwrap();
        assert!(ctl.launcher_claim(0, LaunchMode::Desktop).is_err(), "Home's Play waits");
        assert_eq!(host.reserve_start(StartAsk::Main { profile: 0, vr: false }), Err(Refusal::StartUnderWay));
        host.abandon_start(lease);
        let home = ctl.launcher_claim(0, LaunchMode::Desktop).expect("given back");
        assert_eq!(host.reserve_start(StartAsk::Main { profile: 0, vr: false }), Err(Refusal::StartUnderWay), "Home's is under way");
        // Beside: only for a game reported, whose mark keeps Home off its profile from then on.
        assert_eq!(host.reserve_start(StartAsk::Beside { profile: 2 }), Err(Refusal::NotOwned));
        ctl.launcher_unclaim(home);
        host.report_game(game("p2-x", 2));
        let lease = host.reserve_start(StartAsk::Beside { profile: 2 }).unwrap();
        assert!(ctl.launcher_claim(2, LaunchMode::Desktop).is_err(), "the mark's profile");
        host.abandon_start(lease);
        host.relinquish_game("p2-x");
        assert!(ctl.launcher_claim(2, LaunchMode::Desktop).is_ok());
        // Nothing of a Mac's here: no shared start, and only to an instance made here.
        assert_eq!(host.reserve_start(StartAsk::Shared { own: None }), Err(Refusal::NotHere));
        let to = Destination { world_id: WORLD.into(), instance: "1~private(usr_x)".into(), width: 1280, height: 720, profile: None };
        assert_eq!(host.commit_start(None, &to), Err(Refusal::NotOwned), "an instance the app did not make");
        let generation = host.who(|who| who.generation);
        host.made.lock().unwrap().push_back((generation, to.world_id.clone(), to.instance.clone()));
        assert_eq!(host.commit_start(None, &to), Err(Refusal::NotSetUp), "one it made, where no shared start is");
        host.made.lock().unwrap()[0].0 = generation + 1;
        assert_eq!(host.commit_start(None, &to), Err(Refusal::NotOwned), "made for another account");
        assert_eq!((host.launch(1), host.close_launch(1)), (None, Err(Refusal::GameGone)), "a start the app did not make for it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A person's VRChat can never be reported away from them: a profile with its own ports only, its process only as its own
    /// log proves it.
    #[test]
    fn a_game_is_taken_note_of_only_as_its_own_log_proves_it() {
        let dir = folder("games");
        let ctl = controller(&dir);
        let host = ControllerHost::granted(&ctl, "a");
        host.report_game(OwnedGame { osc_in: 9000, osc_out: 9001, ..game("p1-x", 1) });
        host.report_game(game("p0-x", 0));
        assert!(ctl.sides.marks().is_empty(), "VRChat's own ports, the default profile: the person's");
        // The person's running VRChat named as its process, with no log, another's, or the person's own.
        let persons = dir.join("output_log_person.txt");
        std::fs::write(&persons, "t Debug      -  Launching with args: 1\nt Debug      -  Arg: VRChat.exe\n").unwrap();
        for claimed in [None, Some(persons.clone()), Some(log(&dir, 2))] {
            host.report_game(OwnedGame { pid: Some(5), log: claimed, ..game("p1-x", 1) });
            assert_eq!(ctl.sides.side_pids(), Vec::<u32>::new());
            assert!(!ctl.sides.skips_log(&persons), "the person's log is followed");
        }
        let own = log(&dir, 1);
        host.report_game(OwnedGame { pid: Some(20), log: Some(own.clone()), query: Some(([127, 0, 0, 1], 60102).into()), ..game("p1-x", 1) });
        assert_eq!(ctl.sides.side_pids(), [20]);
        assert!(ctl.sides.skips_log(&own));
        host.rename_game("p1-x", "p1-y");
        assert_eq!(host.state().owned.iter().map(|g| (g.session.clone(), g.pid)).collect::<Vec<_>>(), [("p1-y".to_string(), Some(20))]);
        // Letting go needs no grant.
        ctl.update(|s| s.settings.experimental.vrchat_bridge = false);
        host.relinquish_game("p1-y");
        assert!(ctl.sides.marks().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The camera is the person's before it is lent: their VRChat, their choice, a recording, another loan; only its holder
    /// gives it back.
    #[test]
    fn the_camera_is_lent_only_when_nobody_needs_it() {
        let dir = folder("loans");
        let ctl = controller(&dir);
        let host = ControllerHost::granted(&ctl, "a");
        let ask = |session: &str, pid: u32| LoanAsk { session: session.into(), pid, query: ([127, 0, 0, 1], 60102).into(), values: Default::default() };
        host.report_game(OwnedGame { pid: Some(20), log: Some(log(&dir, 1)), ..game("p1-x", 1) });
        host.report_game(OwnedGame { pid: Some(30), log: Some(log(&dir, 2)), ..game("p2-x", 2) });
        assert_eq!(host.lend_camera(ask("p9-x", 20)), Err(Refusal::NotOwned));
        assert_eq!(host.lend_camera(ask("p1-x", 5)), Err(Refusal::NotOwned), "another process than its own");
        ctl.sides.set_roster(vec![run(5, 0, 9000, Driver::Person), run(20, 1, 9010, Driver::Person), run(30, 2, 9020, Driver::Person)]);
        assert_eq!(host.lend_camera(ask("p1-x", 20)), Err(Refusal::PersonsVrchat));
        ctl.sides.set_roster(vec![run(20, 1, 9010, Driver::Person), run(30, 2, 9020, Driver::Person)]);
        ctl.sides.choose(Some(20));
        assert_eq!(host.lend_camera(ask("p1-x", 20)), Err(Refusal::ChosenByPerson));
        ctl.sides.choose(None);
        ctl.update(|s| s.capture.state = CaptureState::Recording);
        assert_eq!(host.lend_camera(ask("p1-x", 20)), Err(Refusal::Recording));
        ctl.update(|s| s.capture.state = CaptureState::Idle);
        host.lend_camera(ask("p1-x", 20)).unwrap();
        assert!(ctl.camera_loan_ends.lock().unwrap().is_some_and(|ends| ends > Instant::now()), "a loan has its end");
        assert_eq!(host.state().lent.as_deref(), Some("p1-x"));
        assert_eq!(host.lend_camera(ask("p2-x", 30)), Err(Refusal::Lent));
        host.return_camera("p2-x");
        assert_eq!(host.state().lent.as_deref(), Some("p1-x"), "not its to give back");
        host.return_camera("p1-x");
        assert_eq!((host.state().lent, *ctl.camera_loan_ends.lock().unwrap()), (None, None));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// verify2-controller: what was recorded for the add-on is what its stop stops, never the person's recording begun after.
    #[test]
    fn a_stop_stops_that_recording_only() {
        use orbiters_core::protocol::WorkerCommand;
        let dir = folder("stop");
        let ctl = controller(&dir);
        let host = ControllerHost::granted(&ctl, "a");
        *ctl.test_commands.lock().unwrap() = Some(Vec::new());
        let stops = || ctl.test_commands.lock().unwrap().as_ref().unwrap().iter().filter(|c| matches!(c, WorkerCommand::Stop)).count();
        // Its picture was recording 1; the person's own recording is 2.
        ctl.capture_serial.store(2, std::sync::atomic::Ordering::Release);
        ctl.update(|s| s.capture.state = CaptureState::Recording);
        host.stop_capture(1);
        assert_eq!(stops(), 0, "the person's recording goes on");
        host.stop_capture(2);
        assert_eq!(stops(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A capture of the captures folder, recorded at `created`.
    fn capture(dir: &Path, name: &str, created: &str) -> CaptureId {
        let folder = dir.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let manifest = orbiters_contracts::manifest::SessionManifest { format: "orbiters.session".into(), created_utc: created.into(), ..Default::default() };
        std::fs::write(folder.join(orbiters_contracts::manifest::MANIFEST_FILE), serde_json::to_vec(&manifest).unwrap()).unwrap();
        CaptureId::named(name).unwrap()
    }

    /// Only a capture the app's own record says was taken for the add-on is published or freed; one from before the record
    /// is the add-on's journal's to say. The record outlives the service.
    #[test]
    fn a_capture_is_published_or_freed_only_when_the_app_recorded_it_for_the_addon() {
        let dir = folder("receipts");
        let captures = dir.join("captures");
        let ctl = controller(&captures);
        let file = dir.join("addon-captures.json");
        let host = ControllerHost::granted(&ctl, "a");
        *host.receipts.lock().unwrap() = Receipts::at(Some(file.clone()));
        let persons = capture(&captures, "persons", "2099-01-01T00:00:00Z");
        let before = capture(&captures, "before", "2026-11-01T00:00:00Z");
        let own = capture(&captures, "own", "2099-01-01T00:00:00Z");
        assert_eq!(host.free_capture(&CaptureId::named("nowhere").unwrap(), false), Err(Refusal::NotACapture));
        assert_eq!((host.receipt(&persons), host.receipt(&own), file.exists()), (None, None, false), "nothing is kept before its first picture");
        host.receipts.lock().unwrap().begin();
        assert_eq!((host.receipt(&persons), host.receipt(&before), host.receipt(&own)), (Some(false), None, Some(false)));
        for everything in [false, true] {
            assert_eq!(host.free_capture(&persons, everything), Err(Refusal::NotOwned));
        }
        assert_eq!(host.publish(&persons, WORLD, "W", true), Err(Refusal::NotOwned));
        // Its recording began: noted as it is seen, while it is that very recording.
        *host.recording.lock().unwrap() = Some(7);
        ctl.capture_serial.store(8, std::sync::atomic::Ordering::Release);
        ctl.update(|s| {
            s.capture.state = CaptureState::Recording;
            s.capture.session_dir = Some(captures.join("persons"));
        });
        host.note_recording(&ctl, Some(&captures.join("persons")));
        assert_eq!(host.receipt(&persons), Some(false), "the person's began since");
        *host.recording.lock().unwrap() = Some(8);
        host.note_recording(&ctl, Some(&captures.join("own")));
        assert_eq!(host.receipt(&own), Some(true));
        assert_eq!(host.free_capture(&own, true), Err(Refusal::Failed("It is not published: deleting it whole would lose it.".into())));
        assert_eq!(host.free_capture(&own, false), Err(Refusal::Failed("Its 3D view is not made, so its recording is all it has.".into())));
        ctl.update(|s| s.capture.session_dir = Some(captures.join("own")));
        assert_eq!(host.free_capture(&own, true), Err(Refusal::Recording), "never what records now");
        ctl.update(|s| s.capture.state = CaptureState::Idle);
        ctl.update(|s| s.reconstruct_queue = vec![captures.join("own")].into());
        assert!(host.free_capture(&own, true).is_err(), "never what waits for its reconstruction");
        ctl.update(|s| s.reconstruct_queue = Vec::new().into());
        assert!(captures.join("own").is_dir() && captures.join("persons").is_dir(), "nothing was deleted");
        // A later run of the service knows it.
        let later = ControllerHost::granted(&ctl, "a");
        *later.receipts.lock().unwrap() = Receipts::at(Some(file));
        assert_eq!((later.receipt(&own), later.receipt(&persons)), (Some(true), Some(false)));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Only the labels a press can give, on a world; only a world's own pictures and captures.
    #[test]
    fn labels_and_shares_are_a_press_s_and_the_world_s_own() {
        let dir = folder("labels");
        let ctl = controller(&dir);
        let host = ControllerHost::granted(&ctl, "a");
        assert_eq!(host.label(WORLD, "not-a-label", true, None), Err(Refusal::NotOwned));
        assert_eq!(host.label("usr_x", "mirror", true, None), Err(Refusal::NotOwned));
        let file = dir.join("secret.png");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(host.share_pictures(WORLD.into(), "W".into(), vec![file.clone()]), Err(Refusal::NotOfThisWorld));
        assert_eq!(host.share_pictures(WORLD.into(), "W".into(), vec![]), Err(Refusal::NotOfThisWorld));
        assert_eq!(host.share_preview(WORLD.into(), "W".into(), dir.clone()), Err(Refusal::NotOfThisWorld));
        assert_eq!(host.world_here(WORLD), serde_json::json!({ "name": null, "captures": [], "pictures": 0 }));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What a Mac's start is given, whoever asked: the start of old, to the letter.
    #[test]
    fn a_start_s_arguments_are_the_app_s() {
        let to = Destination { world_id: "wrld_1".into(), instance: "123~private(usr_1)~region(eu)".into(), width: 1280, height: 720, profile: None };
        assert_eq!(
            arguments(&to),
            ["--no-vr", "-screen-fullscreen", "0", "-screen-width", "1280", "-screen-height", "720", "vrchat://launch?ref=orbiters.cc&id=wrld_1:123~private(usr_1)~region(eu)"]
        );
        let home = arguments(&Destination { world_id: String::new(), instance: String::new(), profile: Some(3), ..to });
        assert_eq!(home.last().map(String::as_str), Some("--profile=3"));
    }

    /// An older program is never asked to quit without the session (it would quit whatever game runs).
    #[test]
    fn a_quit_names_its_session_or_is_not_asked() {
        assert_eq!(quit_command(Some("0.1.5"), "6da7c40d").unwrap(), ["steam", "quit", "438100", "--session", "6da7c40d"]);
        assert_eq!(quit_command(Some("0.1.3"), "6da7c40d").unwrap().last().map(String::as_str), Some("6da7c40d"));
        assert_eq!(quit_command(Some("0.1.2"), "6da7c40d"), Err(Refusal::ProgramTooOld));
        assert_eq!(quit_command(None, "6da7c40d"), Err(Refusal::ProgramTooOld));
        assert!(obelisk::version_at_least("0.1.5", CLI_SHOWN_FRAMES) && !obelisk::version_at_least("0.1.4", CLI_SHOWN_FRAMES));
    }

    /// The API's errors cross without what is only the app's.
    #[test]
    fn vrchats_answers_cross_as_plain_words() {
        assert_eq!(vrchat_refusal(&VrchatError::RateLimited(Duration::from_secs(61)).into()), VrchatRefusal::RateLimited(Duration::from_secs(61)));
        assert_eq!(vrchat_refusal(&VrchatError::Unauthorized.into()), VrchatRefusal::SignedOut);
        assert_eq!(vrchat_refusal(&VrchatError::NotFound.into()), VrchatRefusal::NotFound);
        assert_eq!(vrchat_refusal(&anyhow::anyhow!("something else")), VrchatRefusal::Other("something else".into()));
    }
}
