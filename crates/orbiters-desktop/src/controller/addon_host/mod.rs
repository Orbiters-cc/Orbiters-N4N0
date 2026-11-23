//! What the app gives its add-on, for real ([`Host`]): the controller's own state, start arbitration, camera, capture, share,
//! labels and uploads, behind the rules of `addon/host.rs`. [`Core`] holds what was issued and to whom, one for the app;
//! [`Session`] is what the add-on is given, and ends with it.
//!
//! Every request goes through [`Core::enter`] (who, whether, paused) and, when it names something, through the one table that
//! says whose handle it is ([`Core::resolve_game`], [`Core::own_dir`]…). What reaches outside asks [`Core::consent`] next.

// Without the add-on (the feature `bridge` off) nothing asks for most of this, nor for a Mac's part of it elsewhere; its tests
// still run.
#![cfg_attr(any(not(feature = "bridge"), not(target_os = "macos")), allow(dead_code))]

mod consent;
mod games;
mod receipts;
mod session;
#[cfg(test)]
mod tests;

use super::paced_publish::{May, Pacer};
use super::{Controller, NoticeKind, Shared};
use crate::addon::host::*;
use crate::addon::shown::Command;
use crate::addon::{ASK_EVERY, PROOF_LASTS};
use crate::roster::SideMark;
use crate::state::CaptureState;
use consent::{Book, Said};
use games::{Eyes, Game};
use orbiters_core::features::Grant;
use orbiters_core::osc::OscValue;
use orbiters_i18n::tr;
use receipts::Receipts;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

pub(super) use session::Session;
#[cfg(unix)]
pub(crate) use session::volume_of;

/// Handles of one kind held at most: the oldest go.
const KEPT: usize = 16384;
/// VRChats of the add-on's at once, unless Settings says otherwise, and at most.
const SESSIONS: u8 = 2;
const SESSIONS_MOST: u8 = 4;
/// How often the host looks at what it holds.
const LOOK_EVERY: Duration = Duration::from_secs(1);

struct Lease {
    handle: LeaseHandle,
    session: u64,
    epoch: u64,
    /// The shared start's token.
    token: u64,
    ends: Instant,
}

struct Instance {
    handle: InstanceHandle,
    session: u64,
    epoch: u64,
    world: String,
    instance: String,
    made: Instant,
}

struct Capture {
    handle: CaptureHandle,
    session: u64,
    epoch: u64,
    member: String,
    /// Its recording's number (0: not one of this run's).
    serial: u64,
    /// The world the app saw its game in as it began.
    world: Option<(String, String)>,
    dirs: Vec<PathBuf>,
}

struct Media {
    handle: MediaHandle,
    session: u64,
    epoch: u64,
    world: String,
    world_name: String,
    path: PathBuf,
    capture: bool,
}

struct Loan {
    /// The controller's number of it.
    id: u64,
    game: GameHandle,
    /// The recording made under it.
    serial: Option<u64>,
}

struct Inner {
    /// The identity what is below was issued under.
    epoch: u64,
    grant: Grant,
    asked: bool,
    sessions: Vec<u64>,
    games: Vec<Game>,
    leases: Vec<Lease>,
    instances: Vec<Instance>,
    captures: Vec<Capture>,
    media: Vec<Media>,
    /// The account each profile was seen signed in with, in the add-on's own games.
    accounts: HashMap<u32, (String, String)>,
    last_instance: Option<Instant>,
    loan: Option<Loan>,
    /// Labels asked for (session, world, label, given or taken back), so that what is not sent yet can be dropped.
    labels: Vec<(u64, String, String, bool)>,
    /// Uploads started: session, the upload's number.
    uploads: Vec<(u64, u64)>,
}

impl Inner {
    fn new() -> Self {
        Self {
            epoch: 0,
            grant: Grant::new(ASK_EVERY, PROOF_LASTS),
            asked: false,
            sessions: Vec::new(),
            games: Vec::new(),
            leases: Vec::new(),
            instances: Vec::new(),
            captures: Vec::new(),
            media: Vec::new(),
            accounts: HashMap::new(),
            last_instance: None,
            loan: None,
            labels: Vec::new(),
            uploads: Vec::new(),
        }
    }
}

pub(super) struct Core {
    me: Weak<Core>,
    ctl: Weak<Controller>,
    eyes: Arc<dyn Eyes>,
    inner: Mutex<Inner>,
    book: Mutex<Book>,
    receipts: Mutex<Receipts>,
    pacer: Arc<Pacer>,
    /// The person paused the add-on in Settings.
    held: AtomicBool,
    asking: AtomicBool,
    sessions: AtomicU64,
    /// One picture, and one start of a game, at a time.
    starting: Mutex<()>,
}

/// Adds to a list of handles, the oldest going past [`KEPT`].
fn keep<T>(list: &mut Vec<T>, new: T) {
    if list.len() >= KEPT {
        list.remove(0);
    }
    list.push(new);
}

impl Core {
    fn new(ctl: Weak<Controller>, eyes: Arc<dyn Eyes>, folder: Option<&Path>) -> Arc<Self> {
        Arc::new_cyclic(|me: &Weak<Core>| Self {
            me: me.clone(),
            pacer: Pacer::for_controller(ctl.clone()),
            ctl,
            eyes,
            inner: Mutex::new(Inner::new()),
            book: Mutex::new(Book::at(folder.map(|f| f.join("addon-permissions.json")))),
            receipts: Mutex::new(Receipts::at(folder.map(|f| f.join("addon-receipts.json")))),
            held: AtomicBool::new(false),
            asking: AtomicBool::new(false),
            sessions: AtomicU64::new(0),
            starting: Mutex::new(()),
        })
    }

    /// A new session of the add-on's.
    pub(super) fn open(self: &Arc<Self>) -> Session {
        let id = self.sessions.fetch_add(1, Ordering::Relaxed) + 1;
        self.inner.lock().unwrap().sessions.push(id);
        Session::of(self.clone(), id)
    }

    fn ctl(&self) -> Result<Shared, Refusal> {
        self.ctl.upgrade().ok_or(Refusal::Closing)
    }

    // ---- who, and whether ----

    /// The identity there is now; what was issued under another is taken back first.
    fn sync(&self) -> Option<u64> {
        let ctl = self.ctl.upgrade()?;
        let epoch = ctl.identity_epoch();
        let changed = {
            let mut inner = self.inner.lock().unwrap();
            let changed = inner.epoch != epoch;
            if changed {
                inner.epoch = epoch;
                inner.grant.forget();
                inner.asked = false;
                inner.accounts.clear();
                inner.last_instance = None;
            }
            changed
        };
        if changed {
            self.take_back(&ctl, |_, e| e == epoch);
        }
        ctl.member_key(epoch).map(|_| epoch)
    }

    fn authority(&self) -> Authority {
        let epoch = self.sync();
        let enabled = self.ctl.upgrade().is_some_and(|ctl| ctl.with_settings(|s| s.experimental.vrchat_bridge));
        let inner = self.inner.lock().unwrap();
        Authority { epoch, allowed: epoch.is_some() && inner.grant.allowed(Instant::now()), asked: inner.asked, enabled }
    }

    /// The controller and the identity, when `session` may do this now.
    fn enter(&self, session: u64, effect: bool) -> Result<(Shared, u64), Refusal> {
        let ctl = self.ctl()?;
        let authority = self.authority();
        if !self.inner.lock().unwrap().sessions.contains(&session) {
            return Err(Refusal::SessionOver);
        }
        match authority.epoch.filter(|_| authority.allowed && authority.enabled) {
            None => Err(Refusal::NotAuthorised),
            Some(_) if effect && self.is_held() => Err(Refusal::Paused),
            Some(epoch) => Ok((ctl, epoch)),
        }
    }

    /// Whether a start accepted for `session` under `epoch` still stands. Asked under the recording gate: it only looks.
    fn stands(&self, ctl: &Controller, session: u64, epoch: u64) -> bool {
        let inner = self.inner.lock().unwrap();
        ctl.identity_epoch() == epoch && inner.epoch == epoch && inner.sessions.contains(&session) && inner.grant.allowed(Instant::now()) && !self.is_held() && ctl.with_settings(|s| s.experimental.vrchat_bridge)
    }

    /// Whether what `session` asked for under `epoch` may still go on: not once either is over, nor the person's word.
    fn may(&self, session: u64, epoch: u64) -> May {
        match self.enter(session, true) {
            Ok((_, now)) if now == epoch => May::Go,
            Err(Refusal::Paused) if self.ctl.upgrade().is_some_and(|c| c.identity_epoch() == epoch) => May::Wait,
            _ => May::Drop,
        }
    }

    fn member(ctl: &Controller, epoch: u64) -> Result<String, Refusal> {
        ctl.member_key(epoch).ok_or(Refusal::NotAuthorised)
    }

    /// The person's word for `class`, for exactly `key` (told to them as `about`).
    fn consent(&self, ctl: &Shared, session: u64, epoch: u64, class: Class, key: &str, about: &str) -> Result<(), Refusal> {
        let member = Self::member(ctl, epoch)?;
        let said = self.book.lock().unwrap().ask(&member, session, epoch, class, key, about);
        if said == Said::Asked(true) {
            ctl.notify(NoticeKind::Info, tr!("An agent asks you: {what}", what = about));
        }
        self.show_consent();
        match said {
            Said::Yes => Ok(()),
            Said::Off => Err(Refusal::NeedsPermission(class)),
            Said::Asked(_) => Err(Refusal::AskedPerson(class)),
            Said::No => Err(Refusal::Declined(class)),
        }
    }

    fn show_consent(&self) {
        let Some(ctl) = self.ctl.upgrade() else { return };
        let member = ctl.member_key(ctl.identity_epoch());
        let shown = crate::addon::shown::Consent { held: self.is_held(), ..self.book.lock().unwrap().shown(member.as_deref()) };
        ctl.update_if(|s| {
            let changed = s.addon_consent != shown;
            if changed {
                s.addon_consent = shown.clone();
            }
            changed
        });
    }

    /// What Settings asks that is the app's own to do. `true`: all of it.
    pub(super) fn command(&self, command: Command) -> bool {
        let Some(ctl) = self.ctl.upgrade() else { return true };
        let epoch = ctl.identity_epoch();
        match command {
            Command::Permission { class, on } => {
                if let Some(member) = ctl.member_key(epoch) {
                    self.book.lock().unwrap().permit(&member, class, on);
                }
                self.show_consent();
                true
            }
            Command::Answer { request, allow } => {
                self.book.lock().unwrap().answer(epoch, request, allow);
                self.show_consent();
                true
            }
            Command::Pause => {
                self.held.store(true, Ordering::Relaxed);
                self.show_consent();
                false
            }
            Command::Resume => {
                self.held.store(false, Ordering::Relaxed);
                self.show_consent();
                false
            }
            Command::Stop => {
                ctl.update_settings(|s| s.experimental.vrchat_bridge = false);
                self.held.store(false, Ordering::Relaxed);
                self.release_leases(&ctl, |_, _| false);
                self.pacer.cancel(|_, _| false);
                false
            }
            _ => false,
        }
    }

    /// The VRChats that are the add-on's, as the app itself found them.
    fn driven(&self) -> Vec<u32> {
        let mut pids: Vec<u32> = self.inner.lock().unwrap().games.iter().filter_map(|g| g.pid).collect();
        pids.sort_unstable();
        pids
    }

    /// Whether the person paused the add-on.
    pub(super) fn is_held(&self) -> bool {
        self.held.load(Ordering::Relaxed)
    }

    // ---- what is held, and its end ----

    /// A session ended: everything it held goes back, everything it asked for that is not done is not done any more.
    pub(super) fn close(&self, session: u64) {
        let was_open = {
            let mut inner = self.inner.lock().unwrap();
            let was = inner.sessions.contains(&session);
            inner.sessions.retain(|s| *s != session);
            was
        };
        if let Some(ctl) = self.ctl.upgrade().filter(|_| was_open) {
            self.take_back(&ctl, |s, _| s != session);
        }
    }

    /// Takes back all that was issued but what `keep` (session, epoch) says yes to.
    fn take_back(&self, ctl: &Shared, keep: impl Fn(u64, u64) -> bool) {
        self.release_leases(ctl, &keep);
        self.pacer.cancel(&keep);
        self.book.lock().unwrap().forget(&keep);
        let (gone, labels) = {
            let mut inner = self.inner.lock().unwrap();
            let (stay, gone): (Vec<Game>, Vec<Game>) = std::mem::take(&mut inner.games).into_iter().partition(|g| keep(g.session, g.epoch));
            inner.games = stay;
            inner.instances.retain(|i| keep(i.session, i.epoch));
            inner.captures.retain(|c| keep(c.session, c.epoch));
            inner.media.retain(|m| keep(m.session, m.epoch));
            // A label and an upload carry no epoch of their own: a changed identity (`keep` of none) ends them all.
            inner.uploads.retain(|(s, _)| keep(*s, 0));
            let labels: Vec<(String, String, bool)> = inner.labels.iter().filter(|(s, ..)| !keep(*s, 0)).map(|(_, w, l, on)| (w.clone(), l.clone(), *on)).collect();
            inner.labels.retain(|(s, ..)| keep(*s, 0));
            (gone, labels)
        };
        for game in gone {
            self.forget(ctl, &game);
        }
        ctl.drop_unsent_labels(&labels);
        self.hold(ctl);
        self.show_consent();
    }

    /// Gives back the reservations, the camera and the recordings of what `keep` says no to.
    fn release_leases(&self, ctl: &Shared, keep: impl Fn(u64, u64) -> bool) {
        let (tokens, loan, stop) = {
            let mut inner = self.inner.lock().unwrap();
            let (stay, go): (Vec<Lease>, Vec<Lease>) = std::mem::take(&mut inner.leases).into_iter().partition(|l| keep(l.session, l.epoch));
            inner.leases = stay;
            let lent = inner.loan.as_ref().is_some_and(|l| !inner.games.iter().any(|g| g.handle == l.game && keep(g.session, g.epoch)));
            let loan = if lent { inner.loan.take() } else { None };
            let stop: Vec<u64> = inner.captures.iter().filter(|c| c.serial > 0 && !keep(c.session, c.epoch)).map(|c| c.serial).collect();
            (go, loan, stop)
        };
        for lease in tokens {
            self.unreserve(lease.token);
        }
        for serial in stop {
            self.stop_recording(ctl, serial);
        }
        if let Some(loan) = loan {
            ctl.return_camera(loan.id);
        }
    }

    fn stop_recording(&self, ctl: &Shared, serial: u64) {
        if let Err(e) = ctl.stop_capture(super::StopOf::Recording(serial)) {
            eprintln!("a recording of the add-on's could not be stopped: {e:#}"); // i18n: not shown (diagnostics)
        }
    }

    fn unreserve(&self, token: u64) {
        self.mac(|mac| mac.play().unreserve(token));
    }

    /// The app no longer knows that game as the add-on's (one beside the others, still running, is nobody's: never the
    /// person's, as its own command line says).
    fn forget(&self, ctl: &Shared, game: &Game) {
        match game.seat {
            Seat::Beside { .. } => ctl.sides.remove(&game.mark),
            Seat::Main { .. } => {
                if game.pid.is_some() && ctl.sides.main_pid() == game.pid {
                    ctl.sides.set_main(None);
                }
            }
            Seat::Shared { .. } => {}
        }
    }

    /// Every second, on every platform: the server is asked, what lapsed ends, the games are looked at.
    pub(super) fn tick(&self) {
        let Some(ctl) = self.ctl.upgrade() else { return };
        let authority = self.authority();
        if authority.epoch.is_some() && self.inner.lock().unwrap().grant.due(Instant::now()) {
            self.ask_server(&ctl);
        }
        if !(authority.allowed && authority.enabled && authority.epoch.is_some()) {
            // The person's word is over: what was lent, reserved or queued is too. A game still running keeps its handle, so
            // that it can be closed.
            self.release_leases(&ctl, |_, _| false);
            self.pacer.cancel(|_, _| false);
        }
        let lapsed: Vec<u64> = {
            let mut inner = self.inner.lock().unwrap();
            let now = Instant::now();
            let lapsed = inner.leases.iter().filter(|l| l.ends <= now).map(|l| l.token).collect();
            inner.leases.retain(|l| l.ends > now);
            lapsed
        };
        for token in lapsed {
            self.unreserve(token);
        }
        self.look(&ctl, None);
        self.follow_loan(&ctl);
        self.hold(&ctl);
        ctl.end_lapsed_loan();
        self.show_consent();
    }

    fn ask_server(&self, ctl: &Shared) {
        if self.asking.swap(true, Ordering::Relaxed) {
            return;
        }
        let (me, epoch) = (self.me.clone(), ctl.identity_epoch());
        let account = ctl.account_api_of(epoch);
        let spawned = std::thread::Builder::new().name("addon-grant".into()).spawn(move || {
            let answer = match account {
                Some((api, token)) => api.member_feature(&token, orbiters_core::features::VRCHAT_BRIDGE),
                None => Err(anyhow::anyhow!("signed out")), // i18n: not shown (read only for whether it failed: features.rs Grant::answered)
            };
            let Some(me) = me.upgrade() else { return };
            {
                let mut inner = me.inner.lock().unwrap();
                // Of an identity since left: dropped.
                if inner.epoch == epoch {
                    inner.grant.answered(&answer, Instant::now());
                    inner.asked = true;
                }
            }
            me.asking.store(false, Ordering::Relaxed);
        });
        if spawned.is_err() {
            self.asking.store(false, Ordering::Relaxed);
        }
    }

    /// Looks at the games (or the one `only`), and has the roster know them.
    fn look(&self, ctl: &Shared, only: Option<&GameHandle>) {
        let roster = ctl.sides.roster();
        let mut inner = self.inner.lock().unwrap();
        let pids: Vec<(GameHandle, Option<u32>)> = inner.games.iter().map(|g| (g.handle.clone(), g.pid)).collect();
        let main = ctl.sides.main_pid();
        let mut worlds: Vec<(u64, String)> = Vec::new();
        let mut accounts: Vec<(u32, (String, String))> = Vec::new();
        for game in inner.games.iter_mut().filter(|g| only.is_none_or(|h| *h == g.handle)) {
            let others: Vec<u32> = pids.iter().filter(|(h, _)| *h != game.handle).filter_map(|(_, p)| *p).chain(main.filter(|m| Some(*m) != game.pid)).collect();
            let before = (game.pid, game.log.clone(), game.query);
            game.look(self.eyes.as_ref(), &roster, &others);
            if let (Some(account), Seat::Beside { profile, .. }) = (&game.account, game.seat) {
                accounts.push((profile, account.clone()));
            }
            let place = game.place();
            if let Some(world) = place.world_id.filter(|_| place.in_world) {
                worlds.push((game.epoch, world));
            }
            match game.seat {
                Seat::Beside { profile, .. } => {
                    let over = game.gone.is_some_and(|t| t.elapsed() > games::RESTARTS_WITHIN) || (game.pid.is_none() && game.launched.elapsed() > games::HOLDS);
                    if over {
                        ctl.sides.remove(&game.mark);
                    } else if before != (game.pid, game.log.clone(), game.query) {
                        if let Some((osc_in, osc_out)) = game.osc {
                            ctl.sides.put(SideMark { session: game.mark.clone(), profile, osc_in, osc_out, pid: game.pid, log: game.log.clone(), query: game.query });
                        }
                    }
                }
                Seat::Main { .. } if game.pid != before.0 => ctl.sides.set_main(game.pid),
                _ => {}
            }
        }
        if !inner.games.iter().any(|g| matches!(g.seat, Seat::Beside { .. }) && g.pid.is_none() && g.gone.is_none() && g.launched.elapsed() < Duration::from_secs(20)) {
            ctl.sides.launching(false);
        }
        inner.accounts.extend(accounts);
        drop(inner);
        for (epoch, world) in worlds {
            if let Some(member) = ctl.member_key(epoch) {
                self.receipts.lock().unwrap().visited(&member, &world);
            }
        }
    }

    /// Reconstructions wait while one of the add-on's games is about to start, or to start again in another world: for as
    /// long as that can last, and no longer. Nobody asks for it.
    fn hold(&self, ctl: &Shared) {
        let held = {
            let inner = self.inner.lock().unwrap();
            !inner.leases.is_empty()
                || inner.games.iter().any(|g| match g.gone {
                    Some(gone) => gone.elapsed() < games::RESTARTS_WITHIN,
                    None => !g.arrived && g.launched.elapsed() < games::ARRIVES_WITHIN,
                })
        };
        let was = {
            let mut until = ctl.reconstructions_held_until.lock().unwrap();
            std::mem::replace(&mut *until, held.then(|| Instant::now() + LOOK_EVERY * 5)).is_some()
        };
        if was && !held {
            ctl.next_reconstruction();
        }
    }

    /// The camera goes back once the picture it was lent for is saved.
    fn follow_loan(&self, ctl: &Shared) {
        let (id, serial) = {
            let mut inner = self.inner.lock().unwrap();
            let Some(loan) = &inner.loan else { return };
            if !ctl.loan_is(loan.id) {
                // The person took it, or its time was up: what it recorded by then is kept, and recorded no further.
                let serial = loan.serial;
                inner.loan = None;
                drop(inner);
                if let Some(serial) = serial {
                    self.stop_recording(ctl, serial);
                }
                return;
            }
            // Without one, its picture is being started (`start_capture` has it).
            let Some(serial) = loan.serial else { return };
            (loan.id, serial)
        };
        if ctl.recording_number() != serial || ctl.view().capture.state == CaptureState::Idle {
            self.inner.lock().unwrap().loan = None;
            ctl.return_camera(id);
        }
    }

    // ---- handles ----

    /// Runs `with` on the game `handle` names, when it was issued to `session` under the identity there is now.
    fn resolve_game<R>(&self, session: u64, handle: &GameHandle, with: impl FnOnce(&mut Game) -> R) -> Result<R, Refusal> {
        self.sync();
        let mut inner = self.inner.lock().unwrap();
        let epoch = inner.epoch;
        if !inner.sessions.contains(&session) {
            return Err(Refusal::SessionOver);
        }
        inner.games.iter_mut().find(|g| g.handle == *handle && g.session == session && g.epoch == epoch).map(with).ok_or(Refusal::NotYours)
    }

    fn resolve_capture<R>(&self, session: u64, handle: &CaptureHandle, with: impl FnOnce(&Capture) -> R) -> Result<R, Refusal> {
        self.sync();
        let inner = self.inner.lock().unwrap();
        if !inner.sessions.contains(&session) {
            return Err(Refusal::SessionOver);
        }
        inner.captures.iter().find(|c| c.handle == *handle && c.session == session && c.epoch == inner.epoch).map(with).ok_or(Refusal::NotYours)
    }

    /// The folder of one of the add-on's own pictures, and the app's record of it: as the record says, for this member, and
    /// while it is that very folder.
    fn own_dir(&self, session: u64, epoch: u64, handle: &CaptureHandle) -> Result<(PathBuf, receipts::Picture), Refusal> {
        let (dir, member) = self.resolve_capture(session, handle, |c| (c.dirs.last().cloned(), c.member.clone()))?;
        let dir = dir.ok_or(Refusal::NotACapture)?;
        let ctl = self.ctl()?;
        if Self::member(&ctl, epoch)? != member {
            return Err(Refusal::NotYours);
        }
        let record = self.receipts.lock().unwrap().of(&member).into_iter().find(|p| p.dir() == dir).ok_or(Refusal::NotYours)?;
        match record.here() {
            Some(dir) => Ok((dir, record)),
            None => Err(Refusal::NotACapture),
        }
    }

    /// The worker began to write recording `serial` in `dir` (`WorkerEvent::Started`, every session of it): when that
    /// recording is one the app started for the add-on, this is its record, and the only moment there is for one.
    pub(super) fn began(&self, serial: u64, dir: &Path) {
        let found = {
            let inner = self.inner.lock().unwrap();
            inner.captures.iter().find(|c| c.serial == serial && serial > 0).map(|c| (c.member.clone(), c.world.clone()))
        };
        let Some((member, world)) = found else { return };
        if self.receipts.lock().unwrap().picture(&member, dir, world) {
            if let Some(capture) = self.inner.lock().unwrap().captures.iter_mut().find(|c| c.serial == serial) {
                capture.dirs.push(dir.to_path_buf());
            }
        }
    }

    fn mac<R>(&self, ask: impl FnOnce(&super::launcher::MacMachine) -> R) -> Option<R> {
        let machine = self.ctl.upgrade()?.launcher_machine_now();
        machine.as_mac().map(ask)
    }

    fn limits(ctl: &Controller) -> Limits {
        ctl.with_settings(|s| {
            let set = s.experimental.vrchat_bridge_sessions;
            Limits { sessions: if set == 0 { SESSIONS } else { set.clamp(1, SESSIONS_MOST) }, vr_sandbox: s.experimental.vrchat_bridge_vr_sandbox.clone() }
        })
    }
}

/// Gives a reserved start's token back unless it was used.
struct Reserved<'a> {
    core: &'a Core,
    token: Option<u64>,
}

impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            self.core.unreserve(token);
        }
    }
}

impl Controller {
    /// Starts the add-on, or what stands in its place (the tray service: never the window's process, nor tests). Nothing
    /// acts until the server says yes for the account and Settings has it on.
    pub fn start_bridge(self: &Shared) {
        let core = Core::new(Arc::downgrade(self), Arc::new(games::Real), Some(&orbiters_core::paths::config_dir()));
        *self.addon_host.lock().unwrap() = Some(core.clone());
        let weak = Arc::downgrade(&core);
        let _ = std::thread::Builder::new().name("addon-host".into()).spawn(move || {
            while let Some(core) = weak.upgrade() {
                core.tick();
                drop(core);
                std::thread::sleep(LOOK_EVERY);
            }
        });
        let ctl = Arc::downgrade(self);
        let addon = crate::addon::start(
            Arc::new(core.open()),
            Box::new(move |status| {
                if let Some(ctl) = ctl.upgrade() {
                    ctl.show_addon(status);
                }
            }),
        );
        *self.addon.lock().unwrap() = addon;
    }

    /// What the add-on says of itself, as Settings shows it, but for what is the app's to say: whether the account has it,
    /// which VRChats are its, and that the person paused it.
    fn show_addon(&self, status: crate::addon::shown::Status) {
        use crate::addon::shown::{Paused, Status};
        let host = self.addon_host.lock().unwrap().clone();
        let Some(host) = host else { return };
        let paused = if host.is_held() && status.listening { Some(Paused::Held) } else { status.paused.clone() };
        let status = Status { paused, allowed: host.authority().allowed, driven: host.driven(), ..status };
        self.update_if(|s| {
            let changed = s.bridge != status;
            if changed {
                s.bridge = status;
            }
            changed
        });
    }

    /// What Settings asks of the add-on: the app does its own part first, whatever the add-on does with the rest.
    pub fn bridge_command(&self, command: Command) {
        let host = self.addon_host.lock().unwrap().clone();
        if host.is_some_and(|host| host.command(command)) {
            return;
        }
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
        let host = self.addon_host.lock().unwrap().take();
        if let Some(host) = host {
            let sessions = host.inner.lock().unwrap().sessions.clone();
            for session in sessions {
                host.close(session);
            }
        }
    }

    /// The worker began to write recording `serial` in `dir`.
    pub(super) fn recording_began(&self, serial: u64, dir: &Path) {
        let host = self.addon_host.lock().unwrap().clone();
        if let Some(host) = host {
            host.began(serial, dir);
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
        let values = pose.iter().map(|v| OscValue::Float(*v)).collect();
        self.osc_values.lock().unwrap().latest.record(super::burst::POSE.to_string(), values, orbiters_core::clock::now_ns());
    }
}

#[cfg(test)]
impl Core {
    /// A test's host: member `user` signed in, granted, the person has it on, and nothing of this computer is looked at.
    pub(super) fn for_test(ctl: &Shared, user: &str) -> Arc<Self> {
        Self::for_test_with(ctl, user, Arc::new(Blind), None)
    }

    fn for_test_with(ctl: &Shared, user: &str, eyes: Arc<dyn Eyes>, folder: Option<&Path>) -> Arc<Self> {
        ctl.sign_in_for_test(user);
        ctl.update(|s| s.settings.experimental.vrchat_bridge = true);
        let core = Core::new(Arc::downgrade(ctl), eyes, folder);
        core.grant(true);
        *ctl.addon_host.lock().unwrap() = Some(core.clone());
        core
    }

    /// The server answered for the identity there is now.
    pub(super) fn grant(&self, yes: bool) {
        self.sync();
        let mut inner = self.inner.lock().unwrap();
        inner.grant.answered(&Ok(yes), Instant::now());
        inner.asked = true;
    }

    /// The person allows `class` once and for all.
    pub(super) fn allow(&self, class: Class) {
        self.command(Command::Permission { class, on: true });
    }

    /// One of the add-on's games was seen in `world`.
    pub(super) fn been_in(&self, ctl: &Controller, world: &str) {
        let member = ctl.member_key(ctl.identity_epoch()).expect("signed in");
        self.receipts.lock().unwrap().visited(&member, world);
    }
}

/// Nothing of this computer.
#[cfg(test)]
struct Blind;

#[cfg(test)]
impl Eyes for Blind {
    fn starts(&self) -> Vec<(u32, u64)> {
        Vec::new()
    }

    fn identity(&self, _pid: u32) -> orbiters_booster::vrchat::Identity {
        orbiters_booster::vrchat::Identity::Gone
    }

    fn logs(&self) -> Option<PathBuf> {
        None
    }
}
