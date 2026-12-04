//! One session of the add-on's: every request there is ([`Host`]), each refused here whatever the caller checked. One with an
//! effect is done under a permit (`permit.rs`), by `outside.rs`; nothing here does one by itself.

use super::super::camera_loan::{AddonStart, CameraNotOpen, StartStep};
use super::super::paced_publish::{Job, May};
use super::super::through::{Leave, Sending, Through};
use super::super::{burst, Controller, Shared, CAMERA_MODE};
use super::games::{self, Game};
use super::outside::{Spawn, Spawned};
use super::permit::{server_of, Found, Ticket, What, PICTURES, SHARED_AT_ONCE};
use super::{keep, receipts, Capture, Core, Instance, LabelAsked, Lease, Loan, Media, Outcome, Reserved};
use crate::addon::host::*;
use crate::roster::{Driver, SideMark};
use crate::state::{CaptureState, UploadKind, UploadState};
use orbiters_core::account::Server;
use orbiters_core::osc::{Latest, OscValue};
use orbiters_core::settings::{Photo3dLength, PictureMode};
use orbiters_core::vrchat_api::{private_instance_of, Error as VrchatError};
use orbiters_core::world_feedback::Origin;
use orbiters_core::obelisk;
use orbiters_n4n0_core::feedback::FeedbackAsk;
use std::cell::RefCell;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What a page of worlds gives at most, and how far pages go.
const WORLDS_A_PAGE: usize = 20;
const PAGES: usize = 50;
/// The longest search.
const SEARCH: usize = 200;
/// A private instance is made at most this often for the add-on.
const INSTANCE_EVERY: Duration = Duration::from_secs(20);
/// How long a reserved start is held.
const LEASE_LASTS: Duration = Duration::from_secs(120);
/// How long the camera is lent at most: more than a 3D picture takes.
const LOAN_LASTS: Duration = Duration::from_secs(130);
/// How long the app has to follow a game it lent its camera to.
const FOLLOWS_WITHIN: Duration = Duration::from_secs(10);
/// The program that runs a Mac's games: the version that asks one exact session to quit, and the one that counts shown frames.
const CLI_SESSION_QUIT: (u32, u32, u32) = (0, 1, 3);
const CLI_SHOWN_FRAMES: (u32, u32, u32) = (0, 1, 5);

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

pub(super) fn refused(why: super::super::obelisk_cli::Refused) -> Refusal {
    use super::super::obelisk_cli::Refused;
    match why {
        Refused::Busy => Refusal::StartUnderWay,
        Refused::Wait(wait) => Refusal::StartWait(wait),
        Refused::Settling(wait) => Refusal::StartSettling(wait),
        Refused::Records(trouble) => Refusal::StartRecords(trouble.wait()),
        Refused::Failed(why) => Refusal::StartFailed(plain(why)),
    }
}

/// Whether that session's picture is gone for good: the one decision there is.
pub(super) fn picture_lost(session: &str) -> bool {
    super::super::picture::of(session) == super::super::picture::Picture::Lost
}

/// Whether the program has what a start for the add-on relies on.
fn fit(mac: &super::super::launcher::MacMachine) -> Result<(), Refusal> {
    let fits = mac.program().as_deref().and_then(obelisk::program_version).is_some_and(|v| obelisk::version_at_least(&v, CLI_SHOWN_FRAMES) && obelisk::version_at_least(&v, obelisk::LEAST));
    fits.then_some(()).ok_or(Refusal::ProgramTooOld)
}

/// The drive a path is on: its letter, or (where there are none) what tells it from another, which names nothing.
fn drive(path: &Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Some(meta) = path.ancestors().find_map(|p| std::fs::metadata(p).ok()) {
            return format!("disk-{}", meta.dev());
        }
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

/// An error's words, when they name no folder or file of the person's.
pub(super) fn plain(words: String) -> String {
    if words.contains('\\') || words.contains("/Users/") || words.contains("/home/") || words.contains("://") {
        "The app's own log says why.".into() // i18n: not shown (an AI client reads it)
    } else {
        words
    }
}

fn state_word(state: CaptureState) -> String {
    serde_json::to_value(state).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

impl Session {
    pub(super) fn of(core: Arc<Core>, id: u64) -> Self {
        Self { core, id }
    }

    #[cfg(test)]
    pub(super) fn id(&self) -> u64 {
        self.id
    }

    fn enter(&self) -> Result<(Shared, Ticket), Refusal> {
        self.core.enter(self.id)
    }

    /// What the app knows of that game's camera and avatar, asked of it here: nothing of it is told by the add-on.
    fn camera_of(ctl: &Controller, pid: u32, query: SocketAddr) -> (Latest, Option<bool>) {
        let mut latest = Latest::default();
        let now = orbiters_core::clock::now_ns();
        // (A computer that runs every test at once answers its own loopback late.)
        let within = |ms: u64| Duration::from_millis(if cfg!(test) { ms * 20 } else { ms });
        let camera = orbiters_core::osc::vrchat_camera_values(query, within(500));
        let open = camera.iter().find_map(|(p, v)| match v {
            OscValue::Int(mode) if p == CAMERA_MODE => Some(*mode != 0),
            _ => None,
        });
        let avatar = orbiters_core::osc::vrchat_values(query, within(1000)).unwrap_or_default();
        for (address, value) in camera.into_iter().chain(avatar) {
            latest.record(address, vec![value], now);
        }
        // Its pose is six numbers: whole, where the others are one.
        match orbiters_core::osc::vrchat_node_values(query, burst::POSE, within(500)) {
            Some(pose) => latest.record(burst::POSE.to_string(), pose, now),
            None => latest.forget(burst::POSE),
        }
        // Heard from that very process over OSC, when it was; else as its own tree says.
        (latest, ctl.sides.camera_heard(pid).map(|(open, _)| open).or(open))
    }

    /// The app's camera on that game, and the app following it there ([`Core::followed`]): the loan's number (`None`: it is the
    /// game the app follows by itself).
    fn lend(&self, ctl: &Shared, ticket: Ticket, handle: &GameHandle) -> Result<Option<u64>, Refusal> {
        let core = &self.core;
        let live = core.live(ctl, ticket, handle)?;
        let loan = if matches!(live.seat, Seat::Beside { .. }) {
            let Some(query) = live.query else { return Err(Refusal::NotFollowed) };
            // Asked of VRChat before the camera is taken from anybody.
            let (values, camera) = Self::camera_of(ctl, live.pid, query);
            if camera == Some(false) {
                return Err(Refusal::CameraClosed);
            }
            let id = core.effect(ticket, &What::Lend { game: handle }, None, |permit| {
                let Found::Game(live) = &permit.found else { return Err(Refusal::NotYours) };
                let id = core.outside.lend(permit, ctl, &live.mark, values, camera, LOAN_LASTS).ok_or(Refusal::Lent)?;
                core.inner.lock().unwrap().loan = Some(Loan { id, game: handle.clone(), followed: false, serial: None });
                Ok(id)
            })?;
            Some(id)
        } else {
            None
        };
        // The app follows it once its watcher has looked (every 3 s) and read its log to the end.
        let until = Instant::now() + FOLLOWS_WITHIN;
        loop {
            let there = core.effect(ticket, &What::Record { game: handle, loan }, None, |permit| {
                let there = Core::followed(ctl, &permit.found).is_ok();
                if let Some(l) = core.inner.lock().unwrap().loan.as_mut().filter(|l| there && Some(l.id) == loan) {
                    l.followed = true;
                }
                Ok(there)
            })?;
            if there {
                return Ok(loan);
            }
            if Instant::now() >= until {
                return Err(Refusal::NotFollowed);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn record(&self, ctl: &Shared, ticket: Ticket, handle: &GameHandle, length: Photo3dLength, mode: PictureMode) -> Result<CaptureHandle, Refusal> {
        let member = Core::member(ctl, ticket.epoch)?;
        let loan = self.lend(ctl, ticket, handle)?;
        // Leave at each step of the start, taken under the recording's start gate: asked for, accepted (the moment the
        // recording has its number, which the host's table has before the worker is told anything), sent to the worker.
        let capture = CaptureHandle::issue();
        let why: Rc<RefCell<Option<Refusal>>> = Rc::default();
        let leave = {
            let (core, ctl, game, capture, why) = (self.core.clone(), ctl.clone(), handle.clone(), capture.clone(), why.clone());
            move |step: StartStep| -> anyhow::Result<Sending> {
                let what = What::Record { game: &game, loan };
                let left = match step {
                    StartStep::Asked => core.effect(ticket, &what, None, |permit| {
                        Core::followed(&ctl, &permit.found)?;
                        Ok(permit.sending())
                    }),
                    StartStep::Accepted(serial) => core.effect(ticket, &what, None, |permit| {
                        Core::followed(&ctl, &permit.found)?;
                        let Found::Game(live) = &permit.found else { return Err(Refusal::NotYours) };
                        // Nothing is taken that could not be told from the person's afterwards.
                        if !core.receipts.lock().unwrap().keeps() {
                            return Err(Refusal::RecordsUnkept);
                        }
                        let world = live.place.world_id.clone().map(|id| (id, live.place.world_name.clone().unwrap_or_default()));
                        let recording = uuid::Uuid::new_v4().simple().to_string();
                        let mut inner = core.inner.lock().unwrap();
                        let new = Capture { handle: capture.clone(), session: ticket.session, epoch: ticket.epoch, member: member.clone(), serial, recording, game: Some(game.clone()), segments: Vec::new(), world, dirs: Vec::new(), left: false };
                        keep(&mut inner.captures, new);
                        if let Some(l) = inner.loan.as_mut().filter(|l| Some(l.id) == loan) {
                            l.serial = Some(serial);
                        }
                        drop(inner);
                        Ok(permit.sending())
                    }),
                    StartStep::Setup(serial) => core.effect(ticket, &What::GoOn { serial }, None, |permit| {
                        Core::followed(&ctl, &permit.found)?;
                        Ok(permit.sending())
                    }),
                };
                left.map_err(|refusal| {
                    let said = anyhow::anyhow!("{refusal:?}");
                    why.borrow_mut().get_or_insert(refusal);
                    said
                })
            }
        };
        let started = ctl.start_for_addon(AddonStart { leave: Rc::new(leave) }, || ctl.take_3d_picture_of(length, mode));
        match started {
            Ok(_) => Ok(capture),
            Err(e) => {
                self.core.inner.lock().unwrap().captures.retain(|c| c.handle != capture);
                Err(match (why.borrow_mut().take(), loan) {
                    (Some(refusal), _) => refusal,
                    (None, Some(id)) if !ctl.loan_is(id) => Refusal::TakenByPerson,
                    _ if e.is::<CameraNotOpen>() => Refusal::CameraClosed,
                    _ => Refusal::CaptureFailed(plain(e.to_string())),
                })
            }
        }
    }

    /// Forgets an earlier start of this session's on that seat, which ended: its logs.
    fn cleared(&self, ctl: &Shared, seat: Seat) -> Vec<PathBuf> {
        let here = |g: &Game| g.profile() == games::profile_of(seat) && std::mem::discriminant(&g.seat) == std::mem::discriminant(&seat);
        let mut inner = self.core.inner.lock().unwrap();
        let (gone, stay): (Vec<Game>, Vec<Game>) = std::mem::take(&mut inner.games).into_iter().partition(|g| here(g) && (g.session == self.id || !matches!(seat, Seat::Shared { .. })));
        inner.games = stay;
        drop(inner);
        let logs = gone.iter().flat_map(Game::logs_so_far).collect();
        for game in gone {
            self.core.forget(ctl, &game);
        }
        logs
    }

    fn start_here(&self, ctl: &Shared, ticket: Ticket, start: &Start, mut reserved: Reserved, lease: Option<Instant>) -> Result<GameHandle, Refusal> {
        let core = &self.core;
        let _one = core.starting.lock().unwrap_or_else(|e| e.into_inner());
        // The start lock Home's starts are made under too: what is looked at under it (its claims, the roster) stands until this
        // start is made.
        let _started = ctl.launcher_started_lock();
        core.effect(ticket, &What::Start { start, lease }, None, |permit| {
            let Found::Destination(link) = &permit.found else { return Err(Refusal::NotYours) };
            let machine = ctl.launcher_machine_now();
            let sides = core.inner.lock().unwrap().games.iter().any(|g| matches!(g.seat, Seat::Beside { .. }) && g.running());
            let args = games::arguments(start.seat, sides, start.width, start.height, link.as_deref());
            let mut game = Game::new(ticket.session, ticket.epoch, start.seat);
            game.link.clone_from(link);
            match start.seat {
                Seat::Beside { profile, .. } => {
                    let (osc_in, osc_out) = game.osc.ok_or(Refusal::NotYours)?;
                    let old_logs = self.cleared(ctl, start.seat);
                    // The mark, put before the look at Home's claims under its start lock, is what keeps Home off this profile
                    // from here (REQUEST15 fix B4); taken back if nothing is started.
                    if ctl.sides.marks().iter().any(|m| m.profile == profile) || ctl.launcher_profile_barred(profile) {
                        return Err(Refusal::StartUnderWay);
                    }
                    core.receipts.lock().unwrap().start_over(profile);
                    // Another session's word on who signs in there ends with this start.
                    core.inner.lock().unwrap().accounts.retain(|(t, p), _| *p != profile || *t == ticket);
                    ctl.sides.put(SideMark { session: game.mark.clone(), profile, osc_in, osc_out, pid: None, log: None, query: None });
                    ctl.sides.launching(true);
                    game.starting(core.eyes.as_ref(), old_logs);
                    if let Err(refusal) = core.outside.spawn(permit, Spawn::Beside(machine.as_ref()), &args) {
                        ctl.sides.remove(&game.mark);
                        ctl.sides.launching(false);
                        return Err(refusal);
                    }
                }
                Seat::Main { profile, vr } => {
                    let mode = if vr { orbiters_core::launcher::LaunchMode::Vr } else { orbiters_core::launcher::LaunchMode::Desktop };
                    let old_logs = self.cleared(ctl, start.seat);
                    // Claimed like Home's starts, under the same lock: never a second VRChat on a profile one is starting on.
                    let claim = ctl.launcher_claim_unattended(profile, mode).map_err(|_| Refusal::StartUnderWay)?;
                    game.starting(core.eyes.as_ref(), old_logs);
                    let how = if sides { Spawn::Beside(machine.as_ref()) } else { Spawn::Plain(machine.as_ref()) };
                    if let Err(refusal) = core.outside.spawn(permit, how, &args) {
                        ctl.launcher_unclaim(claim);
                        return Err(refusal);
                    }
                }
                Seat::Shared { .. } => {
                    let mac = machine.as_mac().ok_or(Refusal::NotHere)?;
                    fit(mac)?;
                    let old_logs = self.cleared(ctl, start.seat);
                    game.starting(core.eyes.as_ref(), old_logs);
                    let Spawned::Launch(id) = core.outside.spawn(permit, Spawn::Shared(mac, reserved.token), &args)? else { return Err(Refusal::NotHere) };
                    // Used up by it.
                    reserved.token = None;
                    game.launch = Some(id);
                }
            }
            let handle = game.handle.clone();
            keep(&mut core.inner.lock().unwrap().games, game);
            Ok(handle)
        })
    }

    /// The handle of the add-on's own picture in `dir`, issued when it has none yet.
    fn handle_of(&self, epoch: u64, member: &str, dir: &Path) -> CaptureHandle {
        let mut inner = self.core.inner.lock().unwrap();
        if let Some(c) = inner.captures.iter().find(|c| c.session == self.id && c.epoch == epoch && c.dirs.last().is_some_and(|d| d == dir)) {
            return c.handle.clone();
        }
        let new = Capture { handle: CaptureHandle::issue(), session: self.id, epoch, member: member.into(), serial: 0, recording: String::new(), game: None, segments: Vec::new(), world: None, dirs: vec![dir.to_path_buf()], left: false };
        let handle = new.handle.clone();
        keep(&mut inner.captures, new);
        handle
    }
}

impl Host for Session {
    fn authority(&self) -> Authority {
        let authority = self.core.authority();
        let open = self.core.inner.lock().unwrap().sessions.contains(&self.id);
        if open { authority } else { Authority::default() }
    }

    fn end(&self) {
        self.core.close(self.id);
    }

    fn pause_pressed(&self) -> Standing {
        let open = self.core.inner.lock().unwrap().sessions.contains(&self.id);
        if let (Ok(ctl), true) = (self.core.ctl(), open) {
            // The one transition there is, whichever way the person asked for it.
            return ctl.addon_pause_pressed(&self.core);
        }
        self.core.authority().standing()
    }

    fn state(&self) -> State {
        let Ok((ctl, Ticket { epoch, .. })) = self.enter() else { return State::default() };
        let Ok(member) = Core::member(&ctl, epoch) else { return State::default() };
        let snap = ctl.view();
        let mine: Vec<(u32, GameHandle)> = {
            let inner = self.core.inner.lock().unwrap();
            inner.games.iter().filter(|g| g.session == self.id && g.epoch == epoch).filter_map(|g| Some((g.pid?, g.handle.clone()))).collect()
        };
        let lent = {
            let inner = self.core.inner.lock().unwrap();
            inner.loan.as_ref().filter(|l| ctl.loan_is(l.id) && inner.games.iter().any(|g| g.handle == l.game && g.session == self.id)).map(|l| CameraLease {
                number: l.id,
                game: l.game.clone(),
                stage: match inner.captures.iter().find(|c| l.serial == Some(c.serial)) {
                    Some(capture) => CameraStage::Recording(capture.handle.clone()),
                    None if l.followed => CameraStage::Followed,
                    None => CameraStage::Lent,
                },
            })
        };
        let roster = ctl.sides.roster();
        let own = |pid: u32| mine.iter().find(|(p, _)| *p == pid).map(|(_, h)| h.clone());
        let mut games: Vec<GameLine> = roster
            .iter()
            .filter_map(|r| {
                Some(GameLine {
                    pid: r.pid,
                    profile: r.profile,
                    desktop: r.desktop,
                    camera: r.camera,
                    mine: own(r.pid)?,
                    target: ctl.sides.target().is_some_and(|t| t.pid == r.pid),
                    chosen: ctl.sides.chosen() == Some(r.pid),
                })
            })
            .collect();
        // Any other is only known to run, by its process: that it is not the add-on's to act on.
        let left: Vec<u32> = roster.iter().filter(|r| r.driver == Driver::Left).map(|r| r.pid).collect();
        let mut others: Vec<u32> = roster.iter().map(|r| r.pid).filter(|p| own(*p).is_none() && !left.contains(p)).collect();
        let mut known = ctl.sides.roster_known();
        if let Some(pids) = self.core.mac(super::super::launcher::Machine::running) {
            // A Mac's game is the engine's: whose it is, its launch says.
            known = true;
            let own: Vec<(u32, GameHandle)> = {
                let inner = self.core.inner.lock().unwrap();
                inner.games.iter().filter(|g| g.session == self.id && g.epoch == epoch).filter_map(|g| Some((g.launch?, g.handle.clone()))).collect::<Vec<_>>()
            }
            .into_iter()
            .filter_map(|(launch, handle)| Some((self.core.launch_seen(launch).filter(|l| l.running && !l.over)?.launcher?, handle)))
            .collect();
            let whose = |pid: u32| own.iter().find(|(p, _)| *p == pid).map(|(_, h)| h.clone());
            others = pids.iter().map(|(pid, _)| *pid).filter(|p| whose(*p).is_none()).collect();
            games = pids.into_iter().filter_map(|(pid, desktop)| Some(GameLine { pid, profile: 0, desktop: Some(desktop), camera: None, mine: whose(pid)?, target: false, chosen: false })).collect();
        }
        let records = self.core.receipts.lock().unwrap().of(&member);
        let own = |dir: &Path| records.iter().any(|p| p.dir() == dir && p.here().is_some());
        let recording = {
            let number = ctl.recording_number();
            let inner = self.core.inner.lock().unwrap();
            snap.is_capturing() && inner.captures.iter().any(|c| c.serial == number && c.session == self.id)
        };
        State {
            vrchat_user: snap.vrchat_login.user.as_ref().map(|u| u.id.clone()),
            recording,
            busy: snap.is_capturing(),
            lent,
            steamvr: snap.steamvr.running,
            games: known.then_some(games),
            others,
            left,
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
        let (ctl, _) = self.enter()?;
        let long = matches!(query, WorldQuery::List(WorldList::Search(words) | WorldList::FavoriteGroup(words)) if words.len() > SEARCH);
        if page >= PAGES || long {
            return Ok(WorldPage::default());
        }
        let list = match query {
            WorldQuery::Visited => {
                let history = self.core.library.visits();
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
        self.enter()?.0.vrchat_source().favorite_world_groups().map_err(|e| Refusal::Vrchat(vrchat_refusal(&e)))
    }

    fn create_private_instance(&self, world: &str, region: &str) -> Result<Made, Refusal> {
        let (ctl, ticket) = self.enter()?;
        let core = &self.core;
        // Who makes it, from here to its being made: another signed in meanwhile makes nothing.
        let account = ctl.view().vrchat_login.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        // The turn is taken as it is looked at: two requests at once are one, and one that comes to nothing gives it back.
        let (turn, before) = {
            let mut inner = core.inner.lock().unwrap();
            if let Some(since) = inner.last_instance.map(|t| t.elapsed()).filter(|t| *t < INSTANCE_EVERY) {
                return Err(Refusal::TooSoon(INSTANCE_EVERY - since));
            }
            let turn = Instant::now();
            (turn, inner.last_instance.replace(turn))
        };
        let give_back = || {
            let mut inner = core.inner.lock().unwrap();
            if inner.last_instance == Some(turn) {
                inner.last_instance = before;
            }
        };
        let what = What::Instance { world, region, account: &account };
        let approval = core.request(ticket, &what).inspect_err(|_| give_back())?;
        let (handoff, why) = {
            let (world, region, account, approval) = (world.to_string(), region.to_string(), account.clone(), approval.clone());
            core.handoff(move |core| core.effect(ticket, &What::Instance { world: &world, region: &region, account: &account }, approval.as_ref(), |permit| Ok(permit.sending())))
        };
        let made = core.outside.make_instance(handoff, &ctl, &account, world, region);
        if let Some(refusal) = why.lock().unwrap().take() {
            // Called off as it was to go: nothing was asked of VRChat.
            give_back();
            core.over(approval.as_ref(), Outcome::Stopped);
            return Err(refusal);
        }
        let made = made.map_err(|e| Refusal::Vrchat(vrchat_refusal(&e)));
        // What came from the outside is checked again: nothing but a private instance of the account's own is a destination.
        let made = made.and_then(|i| if private_instance_of(&i, &account) { Ok(i) } else { Err(Refusal::Vrchat(VrchatRefusal::Other)) });
        let instance = core.went(approval.as_ref(), made)?;
        if !core.there(&ctl, ticket) {
            return Err(Refusal::NotAuthorised);
        }
        let handle = InstanceHandle::issue();
        let new = Instance { handle: handle.clone(), session: self.id, epoch: ticket.epoch, world: world.into(), instance: instance.clone(), made: Instant::now() };
        keep(&mut core.inner.lock().unwrap().instances, new);
        Ok(Made { handle, instance })
    }

    fn reserve_start(&self, own: Option<&GameHandle>) -> Result<LeaseHandle, Refusal> {
        let (ctl, ticket) = self.enter()?;
        let core = &self.core;
        core.effect(ticket, &What::Reserve { own }, None, |permit| {
            let launch = own.map(|h| core.resolve_game(&ctl, ticket, h, |g| g.launch)).transpose()?.flatten();
            let token = core
                .mac(|mac| {
                    // The program must have what is relied on before anything is made for a start.
                    fit(mac)?;
                    // Reserved, not only looked at: from here no other start (Home's) is made until this one is or is given
                    // back.
                    core.outside.reserve(permit, mac, launch).map_err(refused)
                })
                .unwrap_or(Err(Refusal::NotHere))?;
            let handle = LeaseHandle::issue();
            let new = Lease { handle: handle.clone(), session: self.id, epoch: ticket.epoch, token, ends: Instant::now() + LEASE_LASTS };
            core.inner.lock().unwrap().leases.push(new);
            Ok(handle)
        })
    }

    fn abandon_start(&self, lease: &LeaseHandle) -> Result<(), Refusal> {
        let (_, ticket) = self.core.enter_to_end(self.id)?;
        self.core.effect(ticket, &What::AbandonStart { lease }, None, |permit| {
            let Found::Lease(token) = permit.found else { return Err(Refusal::NotYours) };
            self.core.inner.lock().unwrap().leases.retain(|l| l.token != token);
            self.core.mac(|mac| self.core.outside.unreserve(&permit.taking_back(), mac, token));
            Ok(())
        })
    }

    fn start_ready(&self) -> Option<Duration> {
        self.enter().ok()?;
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
        let lease = lease.map(|l| self.take_lease(&l)).transpose()?;
        let reserved = Reserved { core: &self.core, token: lease.map(|(token, _)| token) };
        let (ctl, ticket) = self.enter()?;
        self.start_here(&ctl, ticket, start, reserved, lease.map(|(_, ends)| ends))
    }

    fn resume_game(&self, profile: u32) -> Result<GameHandle, Refusal> {
        let (ctl, ticket) = self.enter()?;
        let core = &self.core;
        let _one = core.starting.lock().unwrap_or_else(|e| e.into_inner());
        let _started = ctl.launcher_started_lock();
        let handle = core.effect(ticket, &What::Resume { profile }, None, |permit| {
            let Found::Started(started) = &permit.found else { return Err(Refusal::NotYours) };
            let mut game = Game::new(ticket.session, ticket.epoch, Seat::Beside { profile, vr: false });
            game.resume(started);
            let (osc_in, osc_out) = game.osc.ok_or(Refusal::NotYours)?;
            core.outside.bind(permit, &ctl, SideMark { session: game.mark.clone(), profile, osc_in, osc_out, pid: game.pid, log: game.log.clone(), query: None });
            // Its record is this session's from here.
            let mut receipts = core.receipts.lock().unwrap();
            receipts.start_over(profile);
            receipts.start(receipts::Started { run: core.run.clone(), epoch: ticket.epoch, ..started.clone() });
            drop(receipts);
            let mut inner = core.inner.lock().unwrap();
            inner.spawned.retain(|(pid, _)| *pid != started.pid);
            inner.spawned.push((started.pid, started.born));
            let handle = game.handle.clone();
            keep(&mut inner.games, game);
            Ok(handle)
        })?;
        core.look(&ctl, Some(&handle));
        Ok(handle)
    }

    fn game(&self, game: &GameHandle) -> Result<GameSeen, Refusal> {
        // Its own game is the add-on's to know running whatever was turned off since: it may have to be closed. What is seen of
        // it is for who may act now.
        let (ctl, ticket) = self.core.enter_to_end(self.id)?;
        let allowed = self.enter().is_ok();
        self.core.resolve_game(&ctl, ticket, game, |_| ())?;
        self.core.look(&ctl, Some(game));
        let eyes = self.core.eyes.clone();
        let (mut seen, launch, osc, query, main, live) = self.core.resolve_game(&ctl, ticket, game, |g| {
            // Proven to be that very process now, or nothing of where it is and who is in it is said, nor where it takes input.
            let live = allowed && g.still(eyes.as_ref());
            let mut seen = GameSeen { profile: g.profile(), pid: g.pid, born: g.born, unresolved: g.unresolved, ..Default::default() };
            if live {
                seen.log_found = g.log.is_some();
                seen.place = g.place();
                seen.account = g.account.clone().filter(|_| matches!(g.seat, Seat::Beside { .. }));
                seen.needs_sign_in = g.needs_sign_in;
                seen.desktop = g.desktop;
                seen.started_into.clone_from(&g.link);
            } else if allowed && g.pid.is_none() && g.gone.is_none() {
                // Coming up.
                seen.log_found = g.log.is_some();
                seen.needs_sign_in = g.needs_sign_in;
            }
            (seen, g.launch, g.osc, g.query, matches!(g.seat, Seat::Main { .. }), live)
        })?;
        seen.launch = launch.and_then(|id| self.core.launch_seen(id));
        if !live {
            return Ok(seen);
        }
        // Where it takes input is not said while the add-on is paused: what it has down, it knows where it sent it.
        let held = self.core.is_held();
        if let Some((osc_in, _)) = osc {
            seen.osc = Some(SocketAddr::from(([127, 0, 0, 1], osc_in)));
            seen.osc_found = query.is_some();
        }
        let snap = ctl.view();
        if main && snap.vrchat.pid == seen.pid && ctl.sides.target().map(|t| t.pid) == seen.pid {
            seen.osc = ctl.with_osc(|o| o.vrchat_target()).flatten();
            seen.osc_found = snap.osc.vrchat_found;
            seen.camera_pose_known = ctl.camera_pose_known();
            seen.speed = snap.vrchat.motion.map(|m| m.speed);
            if seen.place.avatar_name.is_none() {
                seen.place.avatar_name = snap.vrchat.world.avatar_name.clone();
            }
        }
        seen.osc = seen.osc.filter(|_| !held);
        seen.chosen = ctl.sides.chosen() == seen.pid;
        seen.recorded_by_person = seen.chosen && snap.is_capturing() && {
            let number = ctl.recording_number();
            !self.core.inner.lock().unwrap().captures.iter().any(|c| c.serial == number)
        };
        Ok(seen)
    }

    fn close_game(&self, game: &GameHandle) -> Result<(), Refusal> {
        // Closing what it started is allowed whatever was turned off since.
        let (_, ticket) = self.core.enter_to_end(self.id)?;
        let core = &self.core;
        let (program, args) = core.effect(ticket, &What::CloseGame { game }, None, |permit| {
            let Found::Launch(launch) = permit.found else { return Err(Refusal::NotHere) };
            let session = core.launch_seen(launch).and_then(|l| l.session).ok_or(Refusal::GameGone)?;
            let program = core.mac(|mac| mac.program()).flatten().ok_or(Refusal::NotSetUp)?;
            let args = quit_command(obelisk::program_version(&program).as_deref(), &session)?;
            Ok((program, args))
        })?;
        let (handoff, _) = {
            let game = game.clone();
            core.handoff(move |core| core.effect(ticket, &What::CloseGame { game: &game }, None, |permit| Ok(permit.sending())))
        };
        core.outside.quit(handoff, &program, &args)
    }

    fn release_game(&self, game: &GameHandle) -> Result<(), Refusal> {
        let (ctl, ticket) = self.core.enter_to_end(self.id)?;
        let core = &self.core;
        core.effect(ticket, &What::ReleaseGame { game }, None, |permit| {
            let (gone, loan) = {
                let mut inner = core.inner.lock().unwrap();
                let loan = if inner.loan.as_ref().is_some_and(|l| l.game == *game) { inner.loan.take() } else { None };
                let (gone, stay): (Vec<Game>, Vec<Game>) = std::mem::take(&mut inner.games).into_iter().partition(|g| g.handle == *game && g.session == self.id);
                inner.games = stay;
                (gone, loan)
            };
            if let Some(loan) = loan {
                let back = permit.taking_back();
                if let Some(serial) = loan.serial {
                    core.outside.stop_recording(&back, &ctl, serial);
                }
                core.outside.return_camera(&back, &ctl, loan.id);
            }
            for game in gone {
                core.forget(&ctl, &game);
            }
            Ok(())
        })?;
        core.hold(&ctl);
        Ok(())
    }

    fn start_capture(&self, game: &GameHandle, length: Photo3dLength, mode: PictureMode) -> Result<CaptureHandle, Refusal> {
        let (ctl, ticket) = self.enter()?;
        self.core.resolve_game(&ctl, ticket, game, |_| ())?;
        if self.core.is_held() {
            return Err(Refusal::Paused);
        }
        let Ok(_one) = self.core.starting.try_lock() else { return Err(Refusal::Lent) };
        let taken = self.record(&ctl, ticket, game, length, mode);
        if taken.is_err() {
            let loan = {
                let mut inner = self.core.inner.lock().unwrap();
                if inner.loan.as_ref().is_some_and(|l| l.game == *game && l.serial.is_none_or(|s| !inner.captures.iter().any(|c| c.serial == s))) { inner.loan.take() } else { None }
            };
            if let Some(loan) = loan {
                self.core.outside.return_camera(&self.core.taking_back(), &ctl, loan.id);
            }
        }
        taken
    }

    fn stop_capture(&self, capture: &CaptureHandle) -> Result<(), Refusal> {
        // Allowed whatever was turned off since: that recording, and no other.
        let (ctl, ticket) = self.core.enter_to_end(self.id)?;
        self.core.effect(ticket, &What::StopCapture { capture }, None, |permit| {
            let Found::Recording(serial) = permit.found else { return Err(Refusal::NotYours) };
            if serial > 0 {
                self.core.outside.stop_recording(&permit.taking_back(), &ctl, serial);
            }
            Ok(())
        })
    }

    fn capture(&self, capture: &CaptureHandle) -> Result<CaptureSeen, Refusal> {
        let (ctl, ticket) = self.enter()?;
        let serial = self.core.resolve_capture(&ctl, ticket, capture, |c| c.serial)?;
        // Its folder while it is that very one, and what became of it there.
        let dir = self.core.own_dir(&ctl, ticket, capture).ok().map(|(dir, _)| dir);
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
        let Ok((ctl, Ticket { epoch, .. })) = self.enter() else { return Vec::new() };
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
                    let new = Capture { handle: handle.clone(), session: self.id, epoch, member: member.clone(), serial: 0, recording: String::new(), game: None, segments: Vec::new(), world: None, dirs: vec![dir.clone()], left: false };
                    keep(&mut inner.captures, new);
                    handle
                });
                OwnCapture { handle, dir }
            })
            .collect()
    }

    fn camera(&self, game: &GameHandle) -> Result<CameraSeen, Refusal> {
        let (ctl, ticket) = self.enter()?;
        let live = self.core.live(&ctl, ticket, game)?;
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

    fn place_camera(&self, game: &GameHandle, pose: [f32; 6]) -> Result<(), Refusal> {
        let (ctl, ticket) = self.enter()?;
        self.core.effect(ticket, &What::Place { game, pose: &pose }, None, |permit| {
            let Found::Game(live) = &permit.found else { return Err(Refusal::NotFollowed) };
            self.core.outside.place(permit, &ctl, live, pose).then_some(()).ok_or(Refusal::NotFollowed)
        })
    }

    fn environment(&self) -> EnvironmentSeen {
        let Ok(ctl) = self.core.ctl() else { return EnvironmentSeen::default() };
        let server = server_of(&ctl);
        let Ok((_, ticket)) = self.enter() else {
            if !self.core.inner.lock().unwrap().sessions.contains(&self.id) {
                return EnvironmentSeen::default();
            }
            // Which one the app is on is no secret (a switch is followed by it); the rest waits for the grant.
            return EnvironmentSeen { development: server == Server::Development, signed_in: self.core.authority().epoch.is_some(), ..Default::default() };
        };
        let other = if server == Server::Development { Server::Production } else { Server::Development };
        EnvironmentSeen {
            development: server == Server::Development,
            signed_in: ctl.account_api_of(ticket.epoch).is_some(),
            other_signed_in: self.core.library.other_account(other),
            labels_pending: ctl.feedback_pending() > 0,
        }
    }

    fn set_environment(&self, development: bool) -> Result<(), Refusal> {
        let (ctl, ticket) = self.enter()?;
        if ctl.with_settings(|s| s.development) == development {
            return Ok(());
        }
        let what = What::Environment { development };
        let approval = self.core.request(ticket, &what)?;
        let done = self.core.effect(ticket, &what, approval.as_ref(), |permit| {
            self.core.outside.environment(permit, &ctl, development);
            Ok(())
        });
        self.core.went(approval.as_ref(), done)
    }

    fn publish(&self, capture: &CaptureHandle, public: bool) -> Result<(), Refusal> {
        let (ctl, ticket) = self.enter()?;
        let core = &self.core;
        let server = server_of(&ctl);
        let member = Core::member(&ctl, ticket.epoch)?;
        // Queued or under way already: it is not asked twice.
        let (dir, _) = core.own_dir(&ctl, ticket, capture)?;
        if core.pacer.has(&member, &dir, server, public) {
            return Ok(());
        }
        let what = What::Publish { capture, public, server, step: false };
        let approval = core.request(ticket, &what)?;
        let done = core.effect(ticket, &what, approval.as_ref(), |permit| {
            let Found::Picture(dir, record) = &permit.found else { return Err(Refusal::NotACapture) };
            let mut entry = core.library.entry(server, dir).ok_or(Refusal::NotACapture)?;
            // Attached to the world the app saw it taken in, and no other: its own record (if it names one) says the same.
            let (world, name) = record.world.clone().ok_or(Refusal::NotACapture)?;
            if entry.world_id.is_empty() {
                entry.world_id = world;
                entry.world_name = name;
            } else if !entry.world_id.eq_ignore_ascii_case(&world) {
                return Err(Refusal::NotACapture);
            }
            let leave = {
                let (core, capture, approval) = (Arc::downgrade(core), capture.clone(), approval.clone());
                move || match core.upgrade() {
                    Some(core) => core.step(ticket, &What::Publish { capture: &capture, public, server, step: true }, approval.as_ref()),
                    None => Err(May::Drop),
                }
            };
            let over = {
                let (core, approval) = (Arc::downgrade(core), approval.clone());
                move |outcome| {
                    if let Some(core) = core.upgrade() {
                        core.over(approval.as_ref(), outcome);
                    }
                }
            };
            let job = Job { dir: dir.clone(), server, entry, public, member: member.clone(), owner: (ticket.session, ticket.epoch), leave: Arc::new(leave), undo: core.undo(ticket), wire: core.wire(), over: Arc::new(over) };
            core.outside.publish(permit, &core.pacer, job);
            Ok(())
        });
        if done.is_err() {
            core.over(approval.as_ref(), Outcome::Failed);
        }
        done
    }

    fn published(&self, capture: &CaptureHandle) -> Result<PublishSeen, Refusal> {
        let (ctl, ticket) = self.enter()?;
        let (dir, record) = self.core.own_dir(&ctl, ticket, capture)?;
        Ok(self.core.published_of(&ctl, &record.member, &dir))
    }

    fn free_capture(&self, capture: &CaptureHandle, everything: bool) -> Result<u64, Refusal> {
        let (ctl, ticket) = self.enter()?;
        let core = &self.core;
        let what = What::Delete { capture, everything };
        let approval = core.request(ticket, &what)?;
        let done = core.effect(ticket, &what, approval.as_ref(), |permit| {
            let Found::Picture(dir, _) = &permit.found else { return Err(Refusal::NotACapture) };
            let freed = core.outside.delete(permit, &ctl, dir, everything);
            if everything && freed.is_ok() {
                core.receipts.lock().unwrap().gone(dir);
            }
            freed.map_err(|_| Refusal::Failed("Its files could not all be deleted.".into())) // i18n: not shown (an AI client reads it)
        });
        core.went(approval.as_ref(), done)
    }

    fn capture_size(&self, capture: &CaptureHandle) -> Result<u64, Refusal> {
        let (ctl, ticket) = self.enter()?;
        let (dir, _) = self.core.own_dir(&ctl, ticket, capture)?;
        Ok(orbiters_core::bundle::folder_size(&dir))
    }

    fn space(&self) -> Vec<DiskSeen> {
        let Ok((ctl, _)) = self.enter() else { return Vec::new() };
        let captures = ctl.with_settings(|s| s.sessions_dir.clone());
        let mut disks: Vec<DiskSeen> = Vec::new();
        for (path, holds) in [(captures, "pictures"), (orbiters_core::paths::config_dir(), "app")] {
            if path.as_os_str().is_empty() {
                continue;
            }
            let name = drive(&path);
            if let Some(d) = disks.iter_mut().find(|d| d.drive == name) {
                d.holds.push(holds.into());
                continue;
            }
            let free = orbiters_projects::size::free_space(&path).unwrap_or(0);
            disks.push(DiskSeen { drive: name, free_gb: (free as f64 / 1e8).round() / 10.0, holds: vec![holds.into()] });
        }
        disks
    }

    fn labels(&self, world: &str, refresh: bool) -> Result<LabelsSeen, Refusal> {
        let (ctl, ticket) = self.enter()?;
        let member = Core::member(&ctl, ticket.epoch)?;
        let world = world.to_ascii_lowercase();
        self.core.labelled(&member, &world)?;
        if refresh {
            self.core.effect(ticket, &What::Refresh { world: &world }, None, |permit| {
                self.core.outside.refresh(permit, &ctl, &world);
                Ok(())
            })?;
        }
        let known = ctl.world_feedback.lock().unwrap().feedback_of(&world);
        Ok(LabelsSeen {
            loading: known.loading,
            labels: known.labels.iter().map(|l| (l.id.clone(), l.count, l.mine)).collect(),
            pending: known.pending,
            error: known.error.clone().map(plain),
        })
    }

    fn label(&self, world: &str, label: &str, on: bool, reason: Option<String>) -> Result<(), Refusal> {
        let (ctl, ticket) = self.enter()?;
        let core = &self.core;
        let world = world.to_ascii_lowercase();
        let what = What::Label { world: &world, label, on, reason: reason.as_deref() };
        let approval = core.request(ticket, &what)?;
        let done = core.effect(ticket, &what, approval.as_ref(), |permit| {
            let ask = FeedbackAsk::Label { world: world.clone(), label: label.to_string(), on, text: reason.clone() };
            // Registered before it is queued: whatever becomes of it finds it.
            let number = core.asks.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            core.inner.lock().unwrap().labels.push(LabelAsked { ticket, ask: number, approval: approval.clone() });
            if !core.outside.label(permit, &ctl, Origin { session: ticket.session, epoch: ticket.epoch }, number, ask) {
                core.inner.lock().unwrap().labels.retain(|l| l.ask != number);
                return Err(Refusal::OrbitersSignedOut);
            }
            Ok(())
        });
        if done.is_err() {
            core.over(approval.as_ref(), Outcome::Failed);
        }
        done
    }

    fn world_media(&self, world: &str) -> Result<MediaSeen, Refusal> {
        let (ctl, ticket) = self.enter()?;
        let member = Core::member(&ctl, ticket.epoch)?;
        let Some(found) = self.core.media_of(&ctl, &member, world) else { return Ok(MediaSeen { shares: self.shares_of(&ctl, world), ..Default::default() }) };
        let mut inner = self.core.inner.lock().unwrap();
        let (id, epoch) = (self.id, ticket.epoch);
        let mut issue = |path: &Path, capture: bool| {
            if let Some(m) = inner.media.iter().find(|m| m.session == id && m.epoch == epoch && m.path == path && m.world == world && m.capture == capture) {
                return m.handle.clone();
            }
            let new = Media { handle: MediaHandle::issue(), session: id, epoch, world: world.into(), world_name: found.name.clone(), path: path.into(), capture };
            let handle = new.handle.clone();
            keep(&mut inner.media, new);
            handle
        };
        let name_of = |path: &Path| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let captures = found.captures.iter().map(|(dir, recorded, splats)| CaptureMedia { handle: issue(dir, true), name: name_of(dir), recorded_utc: recorded.clone(), splats: *splats }).collect();
        let newest = found.pictures.iter().take(PICTURES).map(|path| PictureMedia { handle: issue(path, false), name: name_of(path) }).collect();
        drop(inner);
        Ok(MediaSeen { name: Some(found.name.clone()), captures, pictures: found.pictures.len(), newest, shares: self.shares_of(&ctl, world) })
    }

    fn share_media(&self, media: &[MediaHandle]) -> Result<(), Refusal> {
        let (ctl, ticket) = self.enter()?;
        let core = &self.core;
        // Bounded before anything is done with it.
        let media: Vec<MediaHandle> = media.iter().take(SHARED_AT_ONCE + 1).cloned().collect();
        let server = server_of(&ctl);
        let what = What::Share { media: &media, server, step: false };
        let approval = core.request(ticket, &what)?;
        let done = core.effect(ticket, &what, approval.as_ref(), |permit| {
            let Found::Media { world, name, paths, capture, hashes } = &permit.found else { return Err(Refusal::NotYours) };
            let (api, token) = ctl.account_api_of(ticket.epoch).ok_or(Refusal::OrbitersSignedOut)?;
            let leave = {
                let (core, media, approval) = (Arc::downgrade(core), media.clone(), approval.clone());
                move || {
                    let left = core.upgrade().map_or(Err(May::Drop), |core| core.step(ticket, &What::Share { media: &media, server, step: true }, approval.as_ref()));
                    left.map_err(|_| super::super::paced_publish::over())
                }
            };
            let undo = core.undo(ticket);
            let to = Through::new(api, token, Leave::Asked { send: Arc::new(leave), undo: Arc::new(move || undo().map_err(|_| super::super::paced_publish::over())), wire: core.wire() });
            let upload = core.outside.share(permit, &ctl, to, world.clone(), name.clone(), paths.clone(), hashes.clone(), *capture).map_err(|e| Refusal::Failed(plain(e.to_string())))?;
            core.inner.lock().unwrap().uploads.push((ticket, upload, approval.clone()));
            Ok(())
        });
        if done.is_err() {
            core.over(approval.as_ref(), Outcome::Failed);
        }
        done
    }

    fn projects_changed(&self) {
        if let Ok((ctl, ticket)) = self.enter() {
            let _ = self.core.effect(ticket, &What::Projects, None, |permit| {
                self.core.outside.projects(permit, &ctl);
                Ok(())
            });
        }
    }
}

impl Session {
    /// Takes the lease `handle` names out of the table, when it is this session's under this identity: what was reserved, and
    /// until when.
    fn take_lease(&self, handle: &LeaseHandle) -> Result<(u64, Instant), Refusal> {
        let mut inner = self.core.inner.lock().unwrap();
        if !inner.sessions.contains(&self.id) {
            return Err(Refusal::SessionOver);
        }
        let epoch = inner.epoch;
        let at = inner.leases.iter().position(|l| l.handle == *handle && l.session == self.id && l.epoch == epoch).ok_or(Refusal::NotYours)?;
        let lease = inner.leases.remove(at);
        Ok((lease.token, lease.ends))
    }

    fn shares_of(&self, ctl: &Controller, world: &str) -> Vec<ShareSeen> {
        let mine: Vec<u64> = self.core.inner.lock().unwrap().uploads.iter().filter(|(t, ..)| t.session == self.id).map(|(_, u, _)| *u).collect();
        let view = ctl.view();
        view.uploads
            .iter()
            .filter(|u| u.world_id == world && mine.contains(&u.id))
            .map(|u| ShareSeen {
                what: if u.kind == UploadKind::Preview { "preview" } else { "pictures" }.into(),
                state: match &u.state {
                    UploadState::Preparing => "preparing",
                    UploadState::Sending => "sending",
                    UploadState::Done { .. } => "done",
                    UploadState::Failed { .. } => "failed",
                }
                .into(),
                sent: u.sent,
                total: u.total,
            })
            .collect()
    }
}
