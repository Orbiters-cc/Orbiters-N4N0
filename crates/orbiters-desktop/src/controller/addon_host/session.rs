//! One session of the add-on's: every request there is ([`Host`]), each refused here whatever the caller checked.

use super::super::camera_loan::AddonStart;
use super::super::paced_publish::{Job, May};
use super::super::{burst, Controller, Shared, CAMERA_MODE};
use super::games::{self, Game};
use super::{keep, receipts, Capture, Core, Instance, Lease, Loan, Media, Reserved};
use crate::addon::host::*;
use crate::roster::{Driver, SideMark};
use crate::state::{CaptureState, UploadKind, UploadState};
use orbiters_core::account::{self, Server};
use orbiters_core::osc::{Latest, OscValue};
use orbiters_core::settings::{Photo3dLength, PictureMode};
use orbiters_core::shares::Kind;
use orbiters_core::vrchat_api::{private_instance_of, Error as VrchatError};
use orbiters_core::vrchat_log::is_world_id;
use orbiters_core::obelisk;
use orbiters_i18n::tr;
use orbiters_n4n0_core::feedback::FeedbackAsk;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What a page of worlds gives at most, and how far pages go.
const WORLDS_A_PAGE: usize = 20;
const PAGES: usize = 50;
/// The longest search, and the longest reason with a label.
const SEARCH: usize = 200;
const REASON: usize = 2000;
/// A private instance is made at most this often for the add-on.
const INSTANCE_EVERY: Duration = Duration::from_secs(20);
/// How long an instance made is good for a start.
const INSTANCE_LASTS: Duration = Duration::from_secs(30 * 60);
/// How long a reserved start is held.
const LEASE_LASTS: Duration = Duration::from_secs(120);
/// How long the camera is lent at most: more than a 3D picture takes.
const LOAN_LASTS: Duration = Duration::from_secs(130);
/// How long the app has to follow a game it lent its camera to.
const FOLLOWS_WITHIN: Duration = Duration::from_secs(10);
/// Pictures of a world whose handles are issued.
const PICTURES: usize = 500;
/// The program that runs a Mac's games: the version that asks one exact session to quit, and the one that counts shown frames.
const CLI_SESSION_QUIT: (u32, u32, u32) = (0, 1, 3);
const CLI_SHOWN_FRAMES: (u32, u32, u32) = (0, 1, 5);
/// How long the program may take to say a quit was taken.
const QUIT_LIMIT: Duration = Duration::from_secs(20);

/// What a session of the add-on's is given: [`Host`], and its end.
pub(in crate::controller) struct Session {
    core: Arc<Core>,
    id: u64,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.core.close(self.id);
    }
}

/// VRChat's answer, without what is only the app's.
pub(super) fn vrchat_refusal(error: &anyhow::Error) -> VrchatRefusal {
    match error.downcast_ref::<VrchatError>() {
        Some(VrchatError::RateLimited(wait)) => VrchatRefusal::RateLimited(*wait),
        Some(VrchatError::Unauthorized | VrchatError::Disabled) => VrchatRefusal::SignedOut,
        Some(VrchatError::NotFound) => VrchatRefusal::NotFound,
        Some(VrchatError::Unavailable) => VrchatRefusal::Unavailable,
        Some(VrchatError::Refused(status, _)) => VrchatRefusal::Refused(*status),
        _ => VrchatRefusal::Other,
    }
}

/// What asks the program to quit the Game session `session`: only `steam quit --session`, which the program checks against
/// the running session itself in one step. An older program's unqualified quit could end the person's game started between
/// a check and the quit: refused, nothing is asked.
pub(super) fn quit_command(version: Option<&str>, session: &str) -> Result<Vec<String>, Refusal> {
    if !version.is_some_and(|v| obelisk::version_at_least(v, CLI_SESSION_QUIT)) {
        return Err(Refusal::ProgramTooOld);
    }
    Ok(["steam", "quit", obelisk::STEAM_APP, "--session", session].map(String::from).to_vec())
}

fn refused(why: super::super::obelisk_cli::Refused) -> Refusal {
    use super::super::obelisk_cli::Refused;
    match why {
        Refused::Busy => Refusal::StartUnderWay,
        Refused::Wait(wait) => Refusal::StartWait(wait),
        Refused::Records(trouble) => Refusal::StartRecords(trouble.wait()),
        Refused::Failed(why) => Refusal::StartFailed(plain(why)),
    }
}

/// Whether that session's picture is gone for good: the one decision there is.
fn picture_lost(session: &str) -> bool {
    super::super::picture::of(session) == super::super::picture::Picture::Lost
}

/// Whether the program has what a start for the add-on relies on.
fn fit(mac: &super::super::launcher::MacMachine) -> Result<(), Refusal> {
    let fits = mac.program().as_deref().and_then(obelisk::program_version).is_some_and(|v| obelisk::version_at_least(&v, CLI_SHOWN_FRAMES) && obelisk::version_at_least(&v, obelisk::LEAST));
    fits.then_some(()).ok_or(Refusal::ProgramTooOld)
}

/// The drive a path is on (`C:`), or the volume it is on where there are no drive letters.
fn drive(path: &Path) -> String {
    #[cfg(unix)]
    if let Some(volume) = volume_of(path) {
        return volume.to_string_lossy().into_owned();
    }
    let text = path.to_string_lossy();
    match text.get(..2) {
        Some(d) if d.ends_with(':') => d.to_ascii_uppercase(),
        // Never the folder itself: it names the person.
        _ => "?".into(),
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

fn server_of(ctl: &Controller) -> Server {
    if ctl.with_settings(|s| s.development) {
        Server::Development
    } else {
        Server::Production
    }
}

/// An error's words, when they name no folder or file of the person's.
pub(super) fn plain(words: String) -> String {
    if words.contains('\\') || words.contains("/Users/") || words.contains("/home/") || words.contains("://") {
        "The app's own log says why.".into() // i18n: not shown (an AI client reads it)
    } else {
        words
    }
}

/// Where something would go, as the person knows it.
fn environment_name(server: Server) -> &'static str {
    if server == Server::Development {
        orbiters_i18n::tr("Orbiters' development environment")
    } else {
        "Orbiters" // i18n: not shown (the name is the same in every language)
    }
}

/// How people see a picture in a request: its world's name, else its folder's.
fn picture_name(record: &receipts::Picture) -> String {
    record.world.as_ref().map(|(_, name)| name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| record.name.clone())
}

fn state_word(state: CaptureState) -> String {
    serde_json::to_value(state).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// One of the add-on's games, up now.
struct Live {
    pid: u32,
    seat: Seat,
    query: Option<SocketAddr>,
    place: Place,
    mark: SideMark,
}

impl Session {
    pub(super) fn of(core: Arc<Core>, id: u64) -> Self {
        Self { core, id }
    }

    #[cfg(test)]
    pub(super) fn id(&self) -> u64 {
        self.id
    }

    fn enter(&self, effect: bool) -> Result<(Shared, u64), Refusal> {
        self.core.enter(self.id, effect)
    }

    /// The game, looked at now, while it runs as this start's own.
    fn live(&self, ctl: &Shared, game: &GameHandle) -> Result<Live, Refusal> {
        self.core.resolve_game(self.id, game, |_| ())?;
        self.core.look(ctl, Some(game));
        let eyes = self.core.eyes.clone();
        self.core.resolve_game(self.id, game, |g| {
            let Some(pid) = g.pid.filter(|_| g.still(eyes.as_ref())) else { return Err(Refusal::GameGone) };
            let (osc_in, osc_out) = g.osc.unwrap_or_default();
            let mark = SideMark { session: g.mark.clone(), profile: g.profile(), osc_in, osc_out, pid: g.pid, log: g.log.clone(), query: g.query };
            Ok(Live { pid, seat: g.seat, query: g.query, place: g.place(), mark })
        })?
    }

    /// What the app knows of that game's camera and avatar, asked of it here: nothing of it is told by the add-on.
    fn camera_of(ctl: &Controller, pid: u32, query: SocketAddr) -> (Latest, Option<bool>) {
        let mut latest = Latest::default();
        let now = orbiters_core::clock::now_ns();
        let camera = orbiters_core::osc::vrchat_camera_values(query, Duration::from_millis(500));
        let open = camera.iter().find_map(|(p, v)| match v {
            OscValue::Int(mode) if p == CAMERA_MODE => Some(*mode != 0),
            _ => None,
        });
        let avatar = orbiters_core::osc::vrchat_values(query, Duration::from_secs(1)).unwrap_or_default();
        for (address, value) in camera.into_iter().chain(avatar) {
            latest.record(address, vec![value], now);
        }
        // Its pose is six numbers: whole, where the others are one.
        match orbiters_core::osc::vrchat_node_values(query, burst::POSE, Duration::from_millis(500)) {
            Some(pose) => latest.record(burst::POSE.to_string(), pose, now),
            None => latest.forget(burst::POSE),
        }
        // Heard from that very process over OSC, when it was; else as its own tree says.
        (latest, ctl.sides.camera_heard(pid).map(|(open, _)| open).or(open))
    }

    /// Why a 3D picture cannot be taken in that game now, whatever happened before: the person's choice and their recording
    /// come first.
    fn may_record(ctl: &Controller, game: &Live) -> Result<(), Refusal> {
        if ctl.sides.chosen() == Some(game.pid) {
            return Err(Refusal::ChosenByPerson);
        }
        if !matches!(ctl.view().capture.state, CaptureState::Idle) {
            return Err(Refusal::Recording);
        }
        let persons = match ctl.sides.person_target() {
            // The add-on's own on the default profile is followed while the person runs none.
            Some(t) => t.driver != Driver::Main || matches!(game.seat, Seat::Main { .. }) && t.pid != game.pid,
            None => false,
        };
        if persons || !ctl.sides.roster_known() {
            return Err(Refusal::PersonsVrchat);
        }
        Ok(())
    }

    /// The camera lent to that game and followed by the app: the loan's number (`None`: the app follows it already).
    fn lend(&self, ctl: &Shared, handle: &GameHandle, game: &Live) -> Result<Option<u64>, Refusal> {
        if !matches!(game.seat, Seat::Beside { .. }) {
            // The app follows it: nothing is lent, and nothing is taken.
            return match ctl.sides.target() {
                Some(t) if t.pid == game.pid => Ok(None),
                _ => Err(Refusal::NotFollowed),
            };
        }
        let Some(query) = game.query else { return Err(Refusal::NotFollowed) };
        let (values, camera) = Self::camera_of(ctl, game.pid, query);
        if camera == Some(false) {
            return Err(Refusal::CameraClosed);
        }
        let id = ctl.lend_camera(&game.mark, values, camera, LOAN_LASTS).ok_or(Refusal::Lent)?;
        self.core.inner.lock().unwrap().loan = Some(Loan { id, game: handle.clone(), serial: None });
        // The app follows it once its watcher has looked (every 3 s) and read its log to the end.
        let until = Instant::now() + FOLLOWS_WITHIN;
        loop {
            if !ctl.loan_is(id) {
                return Err(Refusal::TakenByPerson);
            }
            if self.enter(true).is_err() {
                return Err(Refusal::NotAuthorised);
            }
            let view = ctl.view();
            if view.vrchat.running && view.vrchat.pid == Some(game.pid) && view.vrchat.world.world_id == game.place.world_id {
                return Ok(Some(id));
            }
            if Instant::now() >= until {
                return Err(Refusal::NotFollowed);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn record(&self, ctl: &Shared, epoch: u64, handle: &GameHandle, length: Photo3dLength, mode: PictureMode) -> Result<CaptureHandle, Refusal> {
        let member = Core::member(ctl, epoch)?;
        // Nothing is taken that could not be told from the person's afterwards.
        if !self.core.receipts.lock().unwrap().keeps() {
            return Err(Refusal::RecordsUnkept);
        }
        let game = self.live(ctl, handle)?;
        if !game.place.in_world {
            return Err(Refusal::GameGone);
        }
        Self::may_record(ctl, &game)?;
        let loan = self.lend(ctl, handle, &game)?;
        // Under the start gate, the moment it is accepted: the session, the game and the loan still stand, and the recording's
        // number is the handle's before anything of it is written.
        let capture = CaptureHandle::issue();
        let may = {
            let (ctl, core, pid, id) = (ctl.clone(), self.core.clone(), game.pid, self.id);
            move || {
                let ours = match loan {
                    Some(id) => ctl.loan_is(id),
                    None => ctl.sides.target().is_some_and(|t| t.pid == pid),
                };
                ours && ctl.sides.chosen() != Some(pid) && core.stands(&ctl, id, epoch)
            }
        };
        let world = game.place.world_id.clone().map(|id| (id, game.place.world_name.clone().unwrap_or_default()));
        let accepted = {
            let (core, session, handle) = (self.core.clone(), self.id, capture.clone());
            move |serial: u64| {
                let mut inner = core.inner.lock().unwrap();
                let new = Capture { handle: handle.clone(), session, epoch, member: member.clone(), serial, world: world.clone(), dirs: Vec::new() };
                keep(&mut inner.captures, new);
                if let Some(l) = inner.loan.as_mut().filter(|l| Some(l.id) == loan) {
                    l.serial = Some(serial);
                }
            }
        };
        let start = AddonStart { may: Rc::new(may), accepted: Rc::new(accepted) };
        let started = ctl.start_for_addon(start, || ctl.take_3d_picture_of(length, mode));
        match started {
            Ok(_) => Ok(capture),
            Err(e) => {
                self.core.inner.lock().unwrap().captures.retain(|c| c.handle != capture);
                let said = e.to_string();
                Err(match loan {
                    Some(id) if !ctl.loan_is(id) => Refusal::TakenByPerson,
                    _ if said.contains(orbiters_n4n0::platform::CAMERA_CLOSED) => Refusal::CameraClosed,
                    _ if self.enter(true).is_err() => Refusal::NotAuthorised,
                    _ => Refusal::CaptureFailed(plain(said)),
                })
            }
        }
    }

    /// Where a start goes: its launch link (`None`: home).
    fn destination(&self, epoch: u64, start: &Start) -> Result<Option<String>, Refusal> {
        let inner = self.core.inner.lock().unwrap();
        match &start.to {
            // On the app's own account nothing would tell its VRChat from the person's.
            To::Home => matches!(start.seat, Seat::Beside { .. }).then_some(None).ok_or(Refusal::NotYours),
            To::Made(handle) => inner
                .instances
                .iter()
                .find(|i| i.handle == *handle && i.session == self.id && i.epoch == epoch && i.made.elapsed() < INSTANCE_LASTS)
                .map(|i| Some(super::super::travel::link(&i.world, &i.instance)))
                .ok_or(Refusal::NotYours),
            To::Own { world, instance } => {
                // Strictly private, of the very account the app saw that game's profile signed in with.
                let own = match start.seat {
                    Seat::Beside { profile, .. } => inner.accounts.get(&profile).is_some_and(|(id, _)| private_instance_of(instance, id)),
                    _ => false,
                };
                if !own || !is_world_id(world) || !orbiters_core::vrchat_launch::is_destination(world, instance) {
                    return Err(Refusal::NotYours);
                }
                Ok(Some(super::super::travel::link(world, instance)))
            }
        }
    }

    /// Whether the add-on may start one more VRChat on that seat; an earlier one of its own there that ended is forgotten.
    fn room(&self, ctl: &Shared, seat: Seat) -> Result<Vec<PathBuf>, Refusal> {
        self.core.look(ctl, None);
        let eyes = self.core.eyes.clone();
        let limit = Core::limits(ctl).sessions;
        let mut inner = self.core.inner.lock().unwrap();
        let here = |g: &Game| g.profile() == games::profile_of(seat) && std::mem::discriminant(&g.seat) == std::mem::discriminant(&seat);
        if matches!(seat, Seat::Shared { .. }) {
            // This computer's one start is arbitrated by what runs it.
            return Ok(Vec::new());
        }
        let starting = |g: &Game| g.pid.is_none() && g.gone.is_none() && !g.unresolved && g.launched.elapsed() < games::STARTS_WITHIN;
        if inner.games.iter().any(|g| here(g) && (g.still(eyes.as_ref()) || starting(g) || g.session != self.id)) {
            return Err(Refusal::StartUnderWay);
        }
        if inner.games.iter().filter(|g| g.still(eyes.as_ref()) || starting(g)).count() >= usize::from(limit) {
            return Err(Refusal::Full(limit));
        }
        let logs = inner.games.iter().filter(|g| here(g)).flat_map(Game::logs_so_far).collect();
        let (gone, stay): (Vec<Game>, Vec<Game>) = std::mem::take(&mut inner.games).into_iter().partition(|g| here(g));
        inner.games = stay;
        drop(inner);
        for game in gone {
            self.core.forget(ctl, &game);
        }
        Ok(logs)
    }

    fn start_here(&self, ctl: &Shared, epoch: u64, start: &Start, mut reserved: Reserved) -> Result<GameHandle, Refusal> {
        // The main start's profiles are Home's own, one policy for both; a side one's are those that have ports.
        let allowed = match start.seat {
            Seat::Main { profile, .. } => orbiters_core::vrchat_launch::main_profile(u64::from(profile)).is_some(),
            Seat::Shared { profile } => profile.is_none_or(|p| orbiters_core::vrchat_launch::main_profile(u64::from(p)).is_some()),
            Seat::Beside { profile, .. } => orbiters_core::vrchat_head::ports_of(profile).is_some(),
        };
        if !allowed {
            return Err(Refusal::NotYours);
        }
        let link = self.destination(epoch, start)?;
        let _one = self.core.starting.lock().unwrap_or_else(|e| e.into_inner());
        let old_logs = self.room(ctl, start.seat)?;
        let mut game = Game::new(self.id, epoch, start.seat);
        game.link = link.clone();
        let sides = self.core.inner.lock().unwrap().games.iter().any(|g| matches!(g.seat, Seat::Beside { .. }) && g.running());
        let args = games::arguments(start.seat, sides, start.width, start.height, link.as_deref());
        let machine = ctl.launcher_machine_now();
        // A VRChat on that profile already, as the app sees them: the person's is theirs, and no account is in two.
        let there = ctl.sides.roster().into_iter().find(|r| r.profile_known && r.profile == game.profile() && self.core.eyes.identity(r.pid) != orbiters_booster::vrchat::Identity::Gone);
        match there.map(|r| r.driver) {
            _ if matches!(start.seat, Seat::Shared { .. }) => {}
            None => {}
            Some(Driver::Person) => return Err(Refusal::PersonsVrchat),
            Some(_) => return Err(Refusal::StartUnderWay),
        }
        match start.seat {
            Seat::Beside { profile, .. } => {
                let (osc_in, osc_out) = game.osc.ok_or(Refusal::NotYours)?;
                // The mark, put before the look at Home's claims under its start lock, is what keeps Home off this profile from
                // here (REQUEST15 fix B4); taken back if nothing is started.
                let mark = SideMark { session: game.mark.clone(), profile, osc_in, osc_out, pid: None, log: None, query: None };
                let _started = ctl.launcher_started_lock();
                if ctl.sides.marks().iter().any(|m| m.profile == profile) || ctl.launcher_profile_barred(profile) {
                    return Err(Refusal::StartUnderWay);
                }
                ctl.sides.put(mark);
                ctl.sides.launching(true);
                game.starting(self.core.eyes.as_ref(), old_logs);
                if let Err(words) = machine.start_beside(&args) {
                    ctl.sides.remove(&game.mark);
                    ctl.sides.launching(false);
                    return Err(Refusal::StartFailed(plain(words)));
                }
                if let Some(member) = ctl.member_key(epoch) {
                    let at = game.launched_at.duration_since(std::time::SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    self.core.receipts.lock().unwrap().start(&member, profile, at);
                }
            }
            Seat::Main { profile, vr } => {
                if ctl.sides.roster().iter().any(|r| r.driver == Driver::Person && profile == 0 && !r.profile_known) {
                    return Err(Refusal::PersonsVrchat);
                }
                let mode = if vr { orbiters_core::launcher::LaunchMode::Vr } else { orbiters_core::launcher::LaunchMode::Desktop };
                // Claimed like Home's starts, under the same lock: never a second VRChat on a profile one is starting on.
                let _started = ctl.launcher_started_lock();
                let claim = ctl.launcher_claim_unattended(profile, mode).map_err(|_| Refusal::StartUnderWay)?;
                game.starting(self.core.eyes.as_ref(), old_logs);
                let went = if sides { machine.start_beside(&args) } else { machine.start(&args) };
                if let Err(words) = went {
                    ctl.launcher_unclaim(claim);
                    return Err(Refusal::StartFailed(plain(words)));
                }
            }
            Seat::Shared { .. } => {
                let mac = machine.as_mac().ok_or(Refusal::NotHere)?;
                fit(mac)?;
                let _started = ctl.launcher_started_lock();
                game.starting(self.core.eyes.as_ref(), old_logs);
                let id = mac.start_launch_reserved(&args, reserved.token).map_err(refused)?;
                // Used up by it.
                reserved.token = None;
                game.launch = Some(id);
            }
        }
        let handle = game.handle.clone();
        {
            let mut inner = self.core.inner.lock().unwrap();
            if matches!(start.seat, Seat::Shared { .. }) {
                inner.games.retain(|g| !(matches!(g.seat, Seat::Shared { .. }) && g.session == self.id));
            }
            keep(&mut inner.games, game);
        }
        // The identity or the session may have ended while it was being started: its handle is nobody's then, and it is left
        // as a start of a session that is gone.
        if self.core.may(self.id, epoch) == May::Drop {
            self.core.sync();
            let gone = {
                let mut inner = self.core.inner.lock().unwrap();
                let open = inner.sessions.contains(&self.id);
                let epoch_now = inner.epoch;
                let (gone, stay): (Vec<Game>, Vec<Game>) = std::mem::take(&mut inner.games).into_iter().partition(|g| g.handle == handle && (!open || g.epoch != epoch_now));
                inner.games = stay;
                gone
            };
            for game in gone {
                self.core.forget(ctl, &game);
            }
        }
        Ok(handle)
    }

    fn launch_seen(&self, id: u64) -> Option<LaunchSeen> {
        self.core.mac(|mac| mac.play().launch(id)).flatten().map(|l| LaunchSeen {
            lost: l.session.as_deref().is_some_and(picture_lost),
            launcher: l.launcher,
            session: l.session,
            running: l.running,
            ended: l.ended,
            failure: l.failure.map(|f| plain(f.words)),
            over: l.over,
        })
    }

    fn published_of(&self, ctl: &Controller, dir: &Path) -> PublishSeen {
        let server = server_of(ctl);
        let mine = self.core.pacer.seen(dir);
        if let Some((s, seen)) = &mine {
            if *s == server && !matches!(seen, PublishSeen::Done { .. }) {
                return seen.clone();
            }
        }
        // The upload records of this computer: what was published before, for the add-on or by the person.
        // (A test reads nobody's.)
        let records = if cfg!(test) { Vec::new() } else { super::super::shares::uploads(server) };
        match records.into_iter().find(|(path, item)| path == dir && item.kind == Kind::Capture) {
            Some((_, item)) => super::super::paced_publish::done(server, &item),
            None => match mine {
                Some((s, seen)) if s == server => seen,
                _ => PublishSeen::None,
            },
        }
    }

    /// The handle of the add-on's own picture in `dir`, issued when it has none yet.
    fn handle_of(&self, epoch: u64, member: &str, dir: &Path) -> CaptureHandle {
        let mut inner = self.core.inner.lock().unwrap();
        if let Some(c) = inner.captures.iter().find(|c| c.session == self.id && c.epoch == epoch && c.dirs.last().is_some_and(|d| d == dir)) {
            return c.handle.clone();
        }
        let new = Capture { handle: CaptureHandle::issue(), session: self.id, epoch, member: member.into(), serial: 0, world: None, dirs: vec![dir.to_path_buf()] };
        let handle = new.handle.clone();
        keep(&mut inner.captures, new);
        handle
    }
}

impl Host for Session {
    fn authority(&self) -> Authority {
        self.core.authority()
    }

    fn end(&self) {
        self.core.close(self.id);
    }

    fn state(&self) -> State {
        let Ok((ctl, epoch)) = self.enter(false) else { return State::default() };
        let Ok(member) = Core::member(&ctl, epoch) else { return State::default() };
        let snap = ctl.view();
        let mine: Vec<(u32, GameHandle)> = {
            let inner = self.core.inner.lock().unwrap();
            inner.games.iter().filter(|g| g.session == self.id && g.epoch == epoch).filter_map(|g| Some((g.pid?, g.handle.clone()))).collect()
        };
        let lent = {
            let inner = self.core.inner.lock().unwrap();
            inner.loan.as_ref().filter(|l| ctl.loan_is(l.id)).map(|l| l.game.clone()).filter(|h| inner.games.iter().any(|g| g.handle == *h && g.session == self.id))
        };
        let mut games: Vec<GameLine> = ctl
            .sides
            .roster()
            .into_iter()
            .map(|r| GameLine {
                pid: r.pid,
                profile: r.profile,
                desktop: r.desktop,
                camera: r.camera,
                driver: match r.driver {
                    Driver::Person => DrivenBy::Person,
                    Driver::Main | Driver::Session(_) => DrivenBy::Agent,
                    Driver::Left => DrivenBy::Left,
                },
                mine: mine.iter().find(|(pid, _)| *pid == r.pid).map(|(_, h)| h.clone()),
                target: ctl.sides.target().is_some_and(|t| t.pid == r.pid),
                chosen: ctl.sides.chosen() == Some(r.pid),
            })
            .collect();
        let mut known = ctl.sides.roster_known();
        if let Some(pids) = self.core.mac(|mac| super::super::launcher::Machine::running(mac)) {
            // A Mac's game is the engine's: whose it is, its launch says.
            known = true;
            let own: Vec<(u32, GameHandle)> = {
                let inner = self.core.inner.lock().unwrap();
                inner.games.iter().filter(|g| g.session == self.id && g.epoch == epoch).filter_map(|g| Some((g.launch?, g.handle.clone()))).collect::<Vec<_>>()
            }
            .into_iter()
            .filter_map(|(launch, handle)| Some((self.launch_seen(launch).filter(|l| l.running && !l.over)?.launcher?, handle)))
            .collect();
            games = pids
                .into_iter()
                .map(|(pid, desktop)| {
                    let mine = own.iter().find(|(p, _)| *p == pid).map(|(_, h)| h.clone());
                    let driver = if mine.is_some() { DrivenBy::Agent } else { DrivenBy::Person };
                    GameLine { pid, profile: 0, desktop: Some(desktop), camera: None, driver, mine, target: false, chosen: false }
                })
                .collect();
        }
        let own = self.core.receipts.lock().unwrap().of(&member);
        let own = |dir: &Path| own.iter().any(|p| p.dir() == dir);
        State {
            vrchat_user: snap.vrchat_login.user.as_ref().map(|u| u.id.clone()),
            recording: snap.is_capturing(),
            lent,
            steamvr: snap.steamvr.running,
            games: known.then_some(games),
            reconstruction: snap.reconstruction.as_ref().filter(|job| own(&job.session_dir)).map(|job| ReconstructionSeen {
                capture: self.handle_of(epoch, &member, &job.session_dir),
                stage: format!("{:?}", job.stage).to_lowercase(),
                progress: job.progress,
            }),
            queue: snap.reconstruct_queue.iter().filter(|dir| own(dir)).map(|dir| self.handle_of(epoch, &member, dir)).collect(),
            queue_waits_for: ctl.reconstruction_waits_for().to_string(),
            limits: Core::limits(&ctl),
        }
    }

    fn worlds(&self, query: &WorldQuery, page: usize) -> Result<WorldPage, Refusal> {
        use orbiters_core::maps::WorldList;
        let (ctl, _) = self.enter(false)?;
        let long = matches!(query, WorldQuery::List(WorldList::Search(words) | WorldList::FavoriteGroup(words)) if words.len() > SEARCH);
        if page >= PAGES || long {
            return Ok(WorldPage::default());
        }
        let list = match query {
            WorldQuery::Visited => {
                // A test has no history of its own: the person's is never read for one.
                let history = if cfg!(test) { Default::default() } else { orbiters_core::visited::History::load(&orbiters_core::visited::history_file()) };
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
        self.enter(false)?.0.vrchat_source().favorite_world_groups().map_err(|e| Refusal::Vrchat(vrchat_refusal(&e)))
    }

    fn create_private_instance(&self, world: &str, region: &str) -> Result<Made, Refusal> {
        let (ctl, epoch) = self.enter(true)?;
        if !is_world_id(world) || !["eu", "us", "use", "jp"].contains(&region) {
            return Err(Refusal::Vrchat(VrchatRefusal::NotFound));
        }
        {
            let inner = self.core.inner.lock().unwrap();
            if let Some(since) = inner.last_instance.map(|t| t.elapsed()).filter(|t| *t < INSTANCE_EVERY) {
                return Err(Refusal::TooSoon(INSTANCE_EVERY - since));
            }
        }
        self.core.consent(&ctl, self.id, epoch, Class::Instances, world, &tr!("a private instance of world {id}", id = world))?;
        self.core.inner.lock().unwrap().last_instance = Some(Instant::now());
        let owner = ctl.view().vrchat_login.user.as_ref().map(|u| u.id.clone());
        let instance = ctl.vrchat_source().create_private_instance(world, region).map_err(|e| Refusal::Vrchat(vrchat_refusal(&e)))?;
        // What came from the outside is checked again: nothing but a private instance of the account's own is a destination.
        if !owner.is_some_and(|me| private_instance_of(&instance, &me)) {
            return Err(Refusal::Vrchat(VrchatRefusal::Other));
        }
        if self.core.may(self.id, epoch) != May::Go {
            return Err(Refusal::NotAuthorised);
        }
        let handle = InstanceHandle::issue();
        let new = Instance { handle: handle.clone(), session: self.id, epoch, world: world.into(), instance: instance.clone(), made: Instant::now() };
        keep(&mut self.core.inner.lock().unwrap().instances, new);
        Ok(Made { handle, instance })
    }

    fn reserve_start(&self, own: Option<&GameHandle>) -> Result<LeaseHandle, Refusal> {
        let (_, epoch) = self.enter(true)?;
        let own = own.map(|h| self.core.resolve_game(self.id, h, |g| g.launch)).transpose()?.flatten();
        let token = self
            .core
            .mac(|mac| {
                // The program must have what is relied on before anything is made for a start.
                fit(mac)?;
                // Reserved, not only looked at: from here no other start (Home's) is made until this one is or is given back.
                mac.play().reserve(mac.library(), own).map_err(refused)
            })
            .unwrap_or(Err(Refusal::NotHere))?;
        let handle = LeaseHandle::issue();
        let new = Lease { handle: handle.clone(), session: self.id, epoch, token, ends: Instant::now() + LEASE_LASTS };
        self.core.inner.lock().unwrap().leases.push(new);
        Ok(handle)
    }

    fn abandon_start(&self, lease: &LeaseHandle) -> Result<(), Refusal> {
        self.core.sync();
        let token = self.take_lease(lease)?;
        self.core.unreserve(token);
        Ok(())
    }

    fn start_ready(&self) -> Option<Duration> {
        self.enter(false).ok()?;
        self.core
            .mac(|mac| {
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

    fn start_game(&self, lease: Option<LeaseHandle>, start: &Start) -> Result<GameHandle, Refusal> {
        // The lease goes with this call, whatever comes of it: refused, it is given back.
        self.core.sync();
        let token = lease.map(|l| self.take_lease(&l)).transpose()?;
        let reserved = Reserved { core: &self.core, token };
        let (ctl, epoch) = self.enter(true)?;
        self.start_here(&ctl, epoch, start, reserved)
    }

    fn resume_game(&self, profile: u32) -> Result<GameHandle, Refusal> {
        let (ctl, epoch) = self.enter(true)?;
        let member = Core::member(&ctl, epoch)?;
        let record = self.core.receipts.lock().unwrap().started(&member, profile).ok_or(Refusal::NotYours)?;
        let _one = self.core.starting.lock().unwrap_or_else(|e| e.into_inner());
        let seat = Seat::Beside { profile, vr: false };
        // Held by a session there is, or marked already: not one that was left.
        if self.core.inner.lock().unwrap().games.iter().any(|g| g.profile() == profile && matches!(g.seat, Seat::Beside { .. }) && g.gone.is_none()) || ctl.sides.marks().iter().any(|m| m.profile == profile) {
            return Err(Refusal::StartUnderWay);
        }
        let mut game = Game::new(self.id, epoch, seat);
        let others: Vec<u32> = ctl.sides.side_pids().into_iter().chain(ctl.sides.main_pid()).collect();
        if !game.resume(self.core.eyes.as_ref(), record.at, &others) {
            return Err(Refusal::GameGone);
        }
        let (osc_in, osc_out) = game.osc.ok_or(Refusal::NotYours)?;
        ctl.sides.put(SideMark { session: game.mark.clone(), profile, osc_in, osc_out, pid: game.pid, log: game.log.clone(), query: None });
        let handle = game.handle.clone();
        keep(&mut self.core.inner.lock().unwrap().games, game);
        self.core.look(&ctl, Some(&handle));
        Ok(handle)
    }

    fn game(&self, game: &GameHandle) -> Result<GameSeen, Refusal> {
        // Its own game is the add-on's to look at whatever was turned off since: it may have to be closed.
        let ctl = self.core.ctl()?;
        self.core.resolve_game(self.id, game, |_| ())?;
        self.core.look(&ctl, Some(game));
        let (mut seen, launch, osc, query, main) = self.core.resolve_game(self.id, game, |g| {
            let seen = GameSeen {
                profile: g.profile(),
                pid: g.pid,
                born: g.born,
                unresolved: g.unresolved,
                log_found: g.log.is_some(),
                place: g.place(),
                account: g.account.clone().filter(|_| matches!(g.seat, Seat::Beside { .. })),
                needs_sign_in: g.needs_sign_in,
                desktop: g.desktop.filter(|_| g.running()),
                started_into: g.link.clone().filter(|_| g.running()),
                ..Default::default()
            };
            (seen, g.launch, g.osc, g.query, matches!(g.seat, Seat::Main { .. }))
        })?;
        seen.launch = launch.and_then(|id| self.launch_seen(id));
        if let Some((osc_in, _)) = osc {
            seen.osc = Some(SocketAddr::from(([127, 0, 0, 1], osc_in)));
            seen.osc_found = query.is_some();
        }
        let snap = ctl.view();
        if main && seen.pid.is_some() && snap.vrchat.pid == seen.pid && ctl.sides.target().map(|t| t.pid) == seen.pid {
            seen.osc = ctl.with_osc(|o| o.vrchat_target()).flatten();
            seen.osc_found = snap.osc.vrchat_found;
            seen.camera_pose_known = ctl.camera_pose_known();
            seen.speed = snap.vrchat.motion.map(|m| m.speed);
            if seen.place.avatar_name.is_none() {
                seen.place.avatar_name = snap.vrchat.world.avatar_name.clone();
            }
        }
        seen.chosen = seen.pid.is_some() && ctl.sides.chosen() == seen.pid;
        seen.recorded_by_person = seen.chosen && snap.is_capturing() && {
            let number = ctl.recording_number();
            !self.core.inner.lock().unwrap().captures.iter().any(|c| c.serial == number)
        };
        Ok(seen)
    }

    fn close_game(&self, game: &GameHandle) -> Result<(), Refusal> {
        // Closing what it started is allowed whatever was turned off since.
        let launch = self.core.resolve_game(self.id, game, |g| g.launch)?.ok_or(Refusal::NotHere)?;
        let session = self.launch_seen(launch).and_then(|l| l.session).ok_or(Refusal::GameGone)?;
        let program = self.core.mac(|mac| mac.program()).flatten().ok_or(Refusal::NotSetUp)?;
        let args = quit_command(obelisk::program_version(&program).as_deref(), &session)?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut code = None;
        let ran = super::super::obelisk_cli::run_for(&program, &args, QUIT_LIMIT, |line| {
            if let Some(c) = serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| (v["event"] == "error").then(|| v["code"].as_str().map(str::to_owned)).flatten()) {
                code = Some(c);
            }
        });
        match (ran, code.as_deref()) {
            (_, Some("not_running")) => Ok(()),
            (_, Some("other_session")) => Err(Refusal::NotYours),
            (_, Some(other)) => Err(Refusal::CloseFailed(format!("The engine did not take the request to quit: {other}."))), // i18n: not shown (an AI client reads it)
            (Err(e), None) => Err(Refusal::CloseFailed(plain(format!("The engine could not be asked to quit VRChat: {e}")))), // i18n: not shown (an AI client reads it)
            (Ok(()), None) => Ok(()),
        }
    }

    fn release_game(&self, game: &GameHandle) -> Result<(), Refusal> {
        let ctl = self.core.ctl()?;
        self.core.resolve_game(self.id, game, |_| ())?;
        let (gone, loan) = {
            let mut inner = self.core.inner.lock().unwrap();
            let loan = if inner.loan.as_ref().is_some_and(|l| l.game == *game) { inner.loan.take() } else { None };
            let (gone, stay): (Vec<Game>, Vec<Game>) = std::mem::take(&mut inner.games).into_iter().partition(|g| g.handle == *game && g.session == self.id);
            inner.games = stay;
            (gone, loan)
        };
        if let Some(loan) = loan {
            if let Some(serial) = loan.serial {
                self.core.stop_recording(&ctl, serial);
            }
            ctl.return_camera(loan.id);
        }
        for game in gone {
            self.core.forget(&ctl, &game);
        }
        self.core.hold(&ctl);
        Ok(())
    }

    fn start_capture(&self, game: &GameHandle, length: Photo3dLength, mode: PictureMode) -> Result<CaptureHandle, Refusal> {
        let (ctl, epoch) = self.enter(true)?;
        self.core.resolve_game(self.id, game, |_| ())?;
        let Ok(_one) = self.core.starting.try_lock() else { return Err(Refusal::Lent) };
        if self.core.inner.lock().unwrap().loan.as_ref().is_some_and(|l| ctl.loan_is(l.id)) {
            return Err(Refusal::Lent);
        }
        let taken = self.record(&ctl, epoch, game, length, mode);
        if taken.is_err() {
            let loan = {
                let mut inner = self.core.inner.lock().unwrap();
                if inner.loan.as_ref().is_some_and(|l| l.game == *game) { inner.loan.take() } else { None }
            };
            if let Some(loan) = loan {
                ctl.return_camera(loan.id);
            }
        }
        taken
    }

    fn stop_capture(&self, capture: &CaptureHandle) -> Result<(), Refusal> {
        // Allowed whatever was turned off since: that recording, and no other.
        let serial = self.core.resolve_capture(self.id, capture, |c| c.serial)?;
        if serial > 0 {
            self.core.stop_recording(&self.core.ctl()?, serial);
        }
        Ok(())
    }

    fn capture(&self, capture: &CaptureHandle) -> Result<CaptureSeen, Refusal> {
        let (ctl, _) = self.enter(false)?;
        let (serial, dir) = self.core.resolve_capture(self.id, capture, |c| (c.serial, c.dirs.last().cloned()))?;
        let snap = ctl.view();
        let failed = dir.as_ref().and_then(|d| ctl.reconstruction_failures.lock().unwrap().get(d).cloned());
        let now = serial > 0 && ctl.recording_number() == serial && !matches!(snap.capture.state, CaptureState::Idle);
        let stats = snap.capture.stats.as_ref().filter(|_| now);
        Ok(CaptureSeen {
            state: if now { state_word(snap.capture.state) } else { "idle".into() },
            dir,
            frames: stats.map_or(0, |s| s.frames),
            keyframes: stats.map_or(0, |s| s.keyframes),
            no_strip: snap.capture.no_strip.filter(|_| now).map(|n| n.message_english().to_string()),
            error: snap.capture.error.clone().filter(|_| now).map(plain),
            reconstruction_failed: failed.map(plain),
        })
    }

    fn captures(&self) -> Vec<OwnCapture> {
        let Ok((ctl, epoch)) = self.enter(false) else { return Vec::new() };
        let Ok(member) = Core::member(&ctl, epoch) else { return Vec::new() };
        let records = self.core.receipts.lock().unwrap().of(&member);
        let here: Vec<PathBuf> = records.iter().filter_map(receipts::Picture::here).collect();
        let mut inner = self.core.inner.lock().unwrap();
        let known: HashMap<PathBuf, CaptureHandle> =
            inner.captures.iter().filter(|c| c.session == self.id && c.epoch == epoch).filter_map(|c| Some((c.dirs.last()?.clone(), c.handle.clone()))).collect();
        here.into_iter()
            .map(|dir| {
                let handle = known.get(&dir).cloned().unwrap_or_else(|| {
                    let handle = CaptureHandle::issue();
                    let new = Capture { handle: handle.clone(), session: self.id, epoch, member: member.clone(), serial: 0, world: None, dirs: vec![dir.clone()] };
                    keep(&mut inner.captures, new);
                    handle
                });
                OwnCapture { handle, dir }
            })
            .collect()
    }

    fn camera(&self, game: &GameHandle) -> Result<CameraSeen, Refusal> {
        let (ctl, _) = self.enter(false)?;
        let live = self.live(&ctl, game)?;
        if let Some(query) = live.query.filter(|_| matches!(live.seat, Seat::Beside { .. })) {
            let (values, _) = Self::camera_of(&ctl, live.pid, query);
            let open = values.first(CAMERA_MODE).map(|m| matches!(m, OscValue::Int(mode) if mode != 0));
            let all: Vec<(String, OscValue)> = values.iter().filter_map(|(a, (v, _))| Some((a.clone(), v.first()?.clone()))).collect();
            let pose = values.get(burst::POSE).and_then(|(v, _)| <[f32; 6]>::try_from(burst::floats(v).as_slice()).ok()).filter(|p| p.iter().any(|f| *f != 0.0));
            return Ok(CameraSeen { open, kit: orbiters_core::osc::capture_kit_in(&all), pose });
        }
        if ctl.sides.target().map(|t| t.pid) != Some(live.pid) {
            return Ok(CameraSeen::default());
        }
        Ok(CameraSeen { open: ctl.camera_open(), kit: ctl.worn_avatar_has_kit(), pose: ctl.camera_pose() })
    }

    fn camera_placed(&self, game: &GameHandle, pose: [f32; 6]) -> Result<(), Refusal> {
        let (ctl, _) = self.enter(true)?;
        let live = self.live(&ctl, game)?;
        let bounded = pose.iter().all(|v| v.is_finite() && v.abs() <= 100_000.0);
        if !bounded || ctl.sides.target().map(|t| t.pid) != Some(live.pid) || ctl.sides.chosen() == Some(live.pid) || ctl.is_capturing() {
            return Err(Refusal::NotFollowed);
        }
        ctl.camera_placed(pose);
        Ok(())
    }

    fn environment(&self) -> EnvironmentSeen {
        let Ok(ctl) = self.core.ctl() else { return EnvironmentSeen::default() };
        let server = server_of(&ctl);
        let Ok((_, epoch)) = self.enter(false) else {
            // Which one the app is on is no secret (a switch is followed by it); the rest waits for the grant.
            let signed_in = self.core.authority().epoch.is_some();
            return EnvironmentSeen { development: server == Server::Development, signed_in, ..Default::default() };
        };
        let other = if server == Server::Development { Server::Production } else { Server::Development };
        EnvironmentSeen {
            development: server == Server::Development,
            signed_in: ctl.account_api_of(epoch).is_some(),
            // A test reads nobody's account.
            other_signed_in: !cfg!(test) && account::modified(other).is_some(),
            labels_pending: ctl.feedback_pending() > 0,
        }
    }

    fn set_environment(&self, development: bool) -> Result<(), Refusal> {
        let (ctl, epoch) = self.enter(true)?;
        if ctl.with_settings(|s| s.development) == development {
            return Ok(());
        }
        if ctl.feedback_pending() > 0 {
            return Err(Refusal::LabelsWaiting);
        }
        if self.core.pacer.busy() {
            return Err(Refusal::Publishing);
        }
        let to = environment_name(if development { Server::Development } else { Server::Production });
        self.core.consent(&ctl, self.id, epoch, Class::Environment, if development { "development" } else { "production" }, &tr!("move the app to {environment}", environment = to))?;
        ctl.update_settings(|s| s.development = development);
        Ok(())
    }

    fn publish(&self, capture: &CaptureHandle, public: bool) -> Result<(), Refusal> {
        let (ctl, epoch) = self.enter(true)?;
        let (dir, record) = self.core.own_dir(self.id, epoch, capture)?;
        ctl.account_api_of(epoch).ok_or(Refusal::OrbitersSignedOut)?;
        let server = server_of(&ctl);
        let mut entry = super::super::shares::session_entry(&dir, server).ok_or(Refusal::NotACapture)?;
        // Attached to the world it was taken in: as its own record says, else as the app saw it then. Never as told.
        if entry.world_id.is_empty() {
            let (id, name) = record.world.clone().ok_or(Refusal::NotACapture)?;
            entry.world_id = id;
            entry.world_name = name;
        }
        let about = if public {
            tr!("publish the 3D picture of {world} for everyone on {environment}", world = picture_name(&record), environment = environment_name(server))
        } else {
            tr!("put the 3D picture of {world} on {environment}, unlisted", world = picture_name(&record), environment = environment_name(server))
        };
        self.core.consent(&ctl, self.id, epoch, Class::Publish, &format!("{}|{public}|{}", dir.display(), server.api()), &about)?;
        self.core.pacer.add(Job { dir, server, entry, public, owner: (self.id, epoch), may: self.still(epoch) });
        Ok(())
    }

    fn published(&self, capture: &CaptureHandle) -> Result<PublishSeen, Refusal> {
        let (ctl, epoch) = self.enter(false)?;
        let (dir, _) = self.core.own_dir(self.id, epoch, capture)?;
        Ok(self.published_of(&ctl, &dir))
    }

    fn free_capture(&self, capture: &CaptureHandle, everything: bool) -> Result<u64, Refusal> {
        let (ctl, epoch) = self.enter(true)?;
        let (dir, record) = self.core.own_dir(self.id, epoch, capture)?;
        self.may_free(&ctl, &dir, everything)?;
        let about = if everything {
            tr!("delete the 3D picture of {world} from this computer", world = picture_name(&record))
        } else {
            tr!("delete the recording behind the 3D picture of {world}, keeping its 3D view", world = picture_name(&record))
        };
        self.core.consent(&ctl, self.id, epoch, Class::Delete, &format!("{}|{everything}", dir.display()), &about)?;
        // Nothing of it changed while the person was asked.
        let (dir, _) = self.core.own_dir(self.id, epoch, capture)?;
        self.may_free(&ctl, &dir, everything)?;
        crate::upload_prep::forget(&dir);
        let result = if everything {
            // Its gallery card on Orbiters shows the picture Orbiters keeps of it: never deleted before that is there.
            if !cfg!(test) && !super::super::shares::keep_pictures_on_orbiters(&dir).is_empty() {
                return Err(Refusal::KeptFiles);
            }
            orbiters_core::cleanup::delete_session(&dir, &mut |_| {})
        } else {
            orbiters_core::cleanup::drop_recording(&dir, &mut |_| {})
        };
        if everything && result.is_ok() {
            self.core.receipts.lock().unwrap().gone(&dir);
        }
        ctl.bump_library();
        result.map_err(|_| Refusal::Failed("Its files could not all be deleted.".into())) // i18n: not shown (an AI client reads it)
    }

    fn capture_size(&self, capture: &CaptureHandle) -> Result<u64, Refusal> {
        let (_, epoch) = self.enter(false)?;
        let (dir, _) = self.core.own_dir(self.id, epoch, capture)?;
        Ok(orbiters_core::bundle::folder_size(&dir))
    }

    fn space(&self) -> Vec<DiskSeen> {
        let Ok((ctl, _)) = self.enter(false) else { return Vec::new() };
        let captures = ctl.with_settings(|s| s.sessions_dir.clone());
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

    fn labels(&self, world: &str, refresh: bool) -> Result<LabelsSeen, Refusal> {
        let (ctl, epoch) = self.enter(false)?;
        let world = self.labelled(&ctl, epoch, world)?;
        if refresh {
            ctl.world_feedback_ask(FeedbackAsk::Show { world: world.clone() });
        }
        let known = ctl.world_feedback.lock().unwrap().feedback_of(&world);
        Ok(LabelsSeen {
            loading: known.loading,
            labels: known.labels.iter().map(|l| (l.id.clone(), l.count, l.mine)).collect(),
            reason: known.justification.clone(),
            pending: known.pending,
            error: known.error.clone().map(plain),
        })
    }

    fn label(&self, world: &str, label: &str, on: bool, reason: Option<String>) -> Result<(), Refusal> {
        let (ctl, epoch) = self.enter(true)?;
        let world = self.labelled(&ctl, epoch, world)?;
        // The labels the worlds page offers: nothing else of the feedback is the add-on's to give.
        if !orbiters_contracts::world_feedback::labels().iter().any(|l| l.id == label) || reason.as_ref().is_some_and(|r| r.chars().count() > REASON) {
            return Err(Refusal::NotOffered);
        }
        ctl.account_api_of(epoch).ok_or(Refusal::OrbitersSignedOut)?;
        let server = environment_name(server_of(&ctl));
        let about = if on { tr!("the label {label} on world {id}, on {environment}", label = label, id = world, environment = server) } else { tr!("the label {label} taken back from world {id}, on {environment}", label = label, id = world, environment = server) };
        self.core.consent(&ctl, self.id, epoch, Class::Labels, &format!("{world}|{label}|{on}"), &about)?;
        // Queued as the identity it was asked under, or not at all.
        if !ctl.label_as(epoch, FeedbackAsk::Label { world: world.clone(), label: label.to_string(), on, text: reason }) {
            return Err(Refusal::NotAuthorised);
        }
        self.core.inner.lock().unwrap().labels.push((self.id, world, label.to_string(), on));
        Ok(())
    }

    fn world_media(&self, world: &str) -> Result<MediaSeen, Refusal> {
        let (ctl, epoch) = self.enter(false)?;
        if !is_world_id(world) {
            return Err(Refusal::NotOffered);
        }
        let Some(found) = here(&ctl, world) else { return Ok(MediaSeen { shares: self.shares_of(&ctl, world), ..Default::default() }) };
        let mut inner = self.core.inner.lock().unwrap();
        let id = self.id;
        let mut issue = |path: &Path, capture: bool| {
            if let Some(m) = inner.media.iter().find(|m| m.session == id && m.epoch == epoch && m.path == path && m.world == world) {
                return m.handle.clone();
            }
            let new = Media { handle: MediaHandle::issue(), session: id, epoch, world: world.into(), world_name: found.name.clone(), path: path.into(), capture };
            let handle = new.handle.clone();
            keep(&mut inner.media, new);
            handle
        };
        let name_of = |path: &Path| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let captures = found
            .sessions
            .iter()
            .map(|s| CaptureMedia { handle: issue(&s.dir, true), name: name_of(&s.dir), recorded_utc: s.manifest.created_utc.clone(), splats: s.reconstruction.as_ref().map(|r| r.gaussians as u64) })
            .collect();
        let newest = found.shots.iter().take(PICTURES).map(|s| PictureMedia { handle: issue(&s.path, false), name: name_of(&s.path) }).collect();
        drop(inner);
        Ok(MediaSeen { name: Some(found.name.clone()), captures, pictures: found.shots.len(), newest, shares: self.shares_of(&ctl, world) })
    }

    fn share_media(&self, media: &[MediaHandle]) -> Result<(), Refusal> {
        let (ctl, epoch) = self.enter(true)?;
        let chosen: Vec<(String, String, PathBuf, bool)> = {
            let inner = self.core.inner.lock().unwrap();
            media
                .iter()
                .map(|h| inner.media.iter().find(|m| m.handle == *h && m.session == self.id && m.epoch == epoch).map(|m| (m.world.clone(), m.world_name.clone(), m.path.clone(), m.capture)).ok_or(Refusal::NotYours))
                .collect::<Result<_, _>>()?
        };
        // One capture, or pictures, of one world.
        let Some((world, name, _, capture)) = chosen.first().cloned() else { return Err(Refusal::NotYours) };
        if chosen.len() > PICTURES || chosen.iter().any(|(w, _, _, c)| *w != world || *c != capture) || capture && chosen.len() > 1 {
            return Err(Refusal::NotOffered);
        }
        let account = ctl.account_api_of(epoch).ok_or(Refusal::OrbitersSignedOut)?;
        let environment = environment_name(server_of(&ctl));
        let about = if capture {
            tr!("share a 3D view of {world} on {environment}, for everyone", world = name, environment = environment)
        } else {
            tr!("share pictures of {world} ({count}) on {environment}, for everyone", world = name, count = chosen.len(), environment = environment)
        };
        let paths: Vec<PathBuf> = chosen.into_iter().map(|(_, _, p, _)| p).collect();
        let key = format!("{world}|{capture}|{environment}|{paths:?}");
        self.core.consent(&ctl, self.id, epoch, Class::Publish, &key, &about)?;
        // Still that world's own, now.
        if !here(&ctl, &world).is_some_and(|w| paths.iter().all(|p| w.shots.iter().any(|s| s.path == *p) || w.sessions.iter().any(|s| s.dir == *p))) {
            return Err(Refusal::NotYours);
        }
        let may = self.still(epoch);
        let still = move || may() == May::Go;
        let started = if capture {
            ctl.upload_preview_as(account, Arc::new(still), world, name, paths.into_iter().next().unwrap_or_default())
        } else {
            ctl.upload_pictures_as(account, Arc::new(still), world, name, paths)
        };
        let upload = started.map_err(|e| Refusal::Failed(plain(e.to_string())))?;
        self.core.inner.lock().unwrap().uploads.push((self.id, upload));
        Ok(())
    }

    fn projects_changed(&self) {
        if let Ok((ctl, _)) = self.enter(false) {
            ctl.update(|s| s.projects_changed = s.projects_changed.wrapping_add(1));
        }
    }
}

impl Session {
    /// Takes the lease `handle` names out of the table, when it is this session's under this identity.
    fn take_lease(&self, handle: &LeaseHandle) -> Result<u64, Refusal> {
        let mut inner = self.core.inner.lock().unwrap();
        if !inner.sessions.contains(&self.id) {
            return Err(Refusal::SessionOver);
        }
        let epoch = inner.epoch;
        let at = inner.leases.iter().position(|l| l.handle == *handle && l.session == self.id && l.epoch == epoch).ok_or(Refusal::NotYours)?;
        Ok(inner.leases.remove(at).token)
    }

    /// Whether what is queued now may still go on, asked by whoever does it.
    fn still(&self, epoch: u64) -> Arc<dyn Fn() -> May + Send + Sync> {
        let (core, session) = (Arc::downgrade(&self.core), self.id);
        Arc::new(move || core.upgrade().map_or(May::Drop, |core| core.may(session, epoch)))
    }

    /// The world as labels name it, when one of the add-on's games was seen in it.
    fn labelled(&self, ctl: &Controller, epoch: u64, world: &str) -> Result<String, Refusal> {
        let world = world.to_ascii_lowercase();
        let member = Core::member(ctl, epoch)?;
        if !is_world_id(&world) || !self.core.receipts.lock().unwrap().been(&member, &world) {
            return Err(Refusal::NotOffered);
        }
        Ok(world)
    }

    /// Why that picture's files cannot go: what is being written, made or sent, and what is nowhere else.
    fn may_free(&self, ctl: &Shared, dir: &Path, everything: bool) -> Result<(), Refusal> {
        let snap = ctl.view();
        if snap.capture.session_dir.as_deref() == Some(dir) && !matches!(snap.capture.state, CaptureState::Idle) {
            return Err(Refusal::Recording);
        }
        if snap.reconstruction.as_ref().is_some_and(|job| job.session_dir == dir) || snap.reconstruct_queue.iter().any(|d| d == dir) {
            return Err(Refusal::Reconstructing);
        }
        let published = self.published_of(ctl, dir);
        if matches!(published, PublishSeen::Running { .. } | PublishSeen::RateLimited { .. }) {
            return Err(Refusal::Publishing);
        }
        let made = orbiters_core::reconstruction::read_report(dir).is_some();
        let stats = orbiters_core::bundle::read_manifest(dir).map(|m| m.stats).ok();
        let failed = ctl.reconstruction_failures.lock().unwrap().contains_key(dir);
        let nothing_to_publish = failed || stats.is_some_and(|s| s.frames > 0 && s.keyframes == 0);
        if !everything && !made {
            return Err(Refusal::NotMade);
        }
        if everything && !nothing_to_publish && !matches!(published, PublishSeen::Done { .. }) {
            return Err(Refusal::NotPublished);
        }
        Ok(())
    }

    fn shares_of(&self, ctl: &Controller, world: &str) -> Vec<ShareSeen> {
        let mine: Vec<u64> = self.core.inner.lock().unwrap().uploads.iter().filter(|(s, _)| *s == self.id).map(|(_, u)| *u).collect();
        let view = ctl.view();
        view.uploads
            .iter()
            .filter(|u| u.world_id == world && mine.contains(&u.id))
            .map(|u| ShareSeen {
                what: if u.kind == UploadKind::Preview { "preview" } else { "pictures" },
                state: match &u.state {
                    UploadState::Preparing => "preparing",
                    UploadState::Sending => "sending",
                    UploadState::Done { .. } => "done",
                    UploadState::Failed { .. } => "failed",
                },
                sent: u.sent,
                total: u.total,
            })
            .collect()
    }
}

/// The world, as this computer's pictures and captures have it.
fn here(ctl: &Controller, world: &str) -> Option<crate::worlds::VisitedWorld> {
    let sessions_dir = ctl.with_settings(|s| s.sessions_dir.clone());
    // A test has no worlds of its own: the person's pictures are never read for one.
    let worlds = if cfg!(test) { Vec::new() } else { crate::worlds::load(&sessions_dir) };
    worlds.into_iter().find(|w| w.id == world)
}
