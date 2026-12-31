//! What the app gives its add-on, for real ([`Host`]): the controller's own state, start arbitration, camera, capture, share,
//! labels and uploads, behind the rules of `addon/host.rs`. [`Core`] holds what was issued and to whom, one for the app;
//! [`Session`] is what the add-on is given, and ends with it.
//!
//! A request that only reads goes through [`Core::enter`] (who, whether). One with an effect asks the person first when it
//! needs their word ([`Core::request`]), and is done under a [`Permit`], judged whole as it happens ([`Core::effect`],
//! `permit.rs`, which says what is guaranteed and what is not), by `outside.rs`, which has all there is to do with one.

// Without the add-on (the feature `bridge` off) nothing asks for most of this, nor for a Mac's part of it elsewhere; its tests
// still run.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

mod consent;
mod games;
mod outside;
mod permit;
mod receipts;
mod session;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_permit;

use orbiters_core::locks::*;
use super::paced_publish::{May, Pacer};
use super::{Controller, NoticeKind, Shared};
use crate::addon::host::*;
use crate::addon::shown::{Command, Outcome};
use crate::addon::{ASK_EVERY, PROOF_LASTS};
use crate::roster::SideMark;
use crate::state::CaptureState;
use consent::{Approval, Book};
use games::{Eyes, Game};
use orbiters_core::features::Grant;
use orbiters_i18n::tr;
use outside::{Library, Outside};
use permit::{Ticket, What};
use receipts::Receipts;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

pub(super) use permit::Permit;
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
    /// Its recording's number (0: not one of this run's), and the name its folders are marked with.
    serial: u64,
    recording: String,
    /// The game it is taken in.
    game: Option<GameHandle>,
    /// The worker's starts that are its own: each judged as it was sent.
    segments: Vec<u64>,
    /// The world the app saw its game in as it began.
    world: Option<(String, String)>,
    dirs: Vec<PathBuf>,
    /// Its game left the place it was let record in, as it recorded: it goes on no more, and the folder it was writing is the
    /// person's (what was recorded on the way out is in it).
    left: bool,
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

/// A label asked for, until it is sent or dropped.
struct LabelAsked {
    ticket: Ticket,
    /// Its number, which the queue's entry it went into carries.
    ask: u64,
    approval: Option<Approval>,
}

struct Loan {
    /// The controller's number of it.
    id: u64,
    game: GameHandle,
    /// The app was seen to follow that game, where it is ([`Core::followed`]).
    followed: bool,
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
    /// The account each profile was seen signed in with, in a game of that session's under that identity: forgotten once it is
    /// seen signed out, or a start of another's takes the profile.
    accounts: HashMap<(Ticket, u32), (String, String)>,
    /// The VRChats started for the add-on (process, when it started), whoever holds a handle of theirs now.
    spawned: Vec<(u32, u64)>,
    last_instance: Option<Instant>,
    loan: Option<Loan>,
    labels: Vec<LabelAsked>,
    /// Uploads started: for whom, the upload's number, what it stands on.
    uploads: Vec<(Ticket, u64, Option<Approval>)>,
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
            spawned: Vec::new(),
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
    outside: Arc<dyn Outside>,
    library: Arc<dyn Library>,
    /// Held shared by every effect, for as long as it is done (`permit.rs`).
    gate: parking_lot::RwLock<()>,
    inner: Mutex<Inner>,
    book: Mutex<Book>,
    receipts: Mutex<Receipts>,
    pacer: Arc<Pacer>,
    /// The person paused the add-on in Settings.
    held: AtomicBool,
    /// The last word given on it all ([`Core::authority`]), and its number.
    said: Mutex<Authority>,
    asking: AtomicBool,
    sessions: AtomicU64,
    asks: AtomicU64,
    /// This run of the app, as the records name it.
    run: String,
    /// One picture, and one start of a game, at a time.
    starting: Mutex<()>,
    /// A test's: called as each effect is about to be judged, with its name.
    #[cfg(test)]
    between: Mutex<Option<Arc<dyn Fn(&str) + Send + Sync>>>,
    #[cfg(test)]
    wire: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

/// Adds to a list of handles, the oldest going past [`KEPT`].
fn keep<T>(list: &mut Vec<T>, new: T) {
    if list.len() >= KEPT {
        list.remove(0);
    }
    list.push(new);
}

impl Core {
    fn new(ctl: Weak<Controller>, eyes: Arc<dyn Eyes>, outside: Arc<dyn Outside>, library: Arc<dyn Library>, pacer: Arc<Pacer>, folder: Option<&Path>) -> Arc<Self> {
        let receipts = Receipts::at(folder.map(|f| f.join("addon-records.json")));
        Arc::new_cyclic(|me: &Weak<Core>| Self {
            run: receipts.run.clone(),
            me: me.clone(),
            pacer,
            ctl,
            eyes,
            outside,
            library,
            gate: parking_lot::RwLock::new(()),
            inner: Mutex::new(Inner::new()),
            book: Mutex::new(Book::at(folder.map(|f| f.join("addon-permissions.json")))),
            receipts: Mutex::new(receipts),
            held: AtomicBool::new(false),
            said: Mutex::default(),
            asking: AtomicBool::new(false),
            sessions: AtomicU64::new(0),
            asks: AtomicU64::new(0),
            starting: Mutex::new(()),
            #[cfg(test)]
            between: Mutex::new(None),
            #[cfg(test)]
            wire: Mutex::new(None),
        })
    }

    /// A new session of the add-on's.
    pub(super) fn open(self: &Arc<Self>) -> Session {
        let id = self.sessions.fetch_add(1, Ordering::Relaxed) + 1;
        self.inner.locked().sessions.push(id);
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
            let mut inner = self.inner.locked();
            let changed = inner.epoch != epoch;
            if changed {
                inner.epoch = epoch;
                inner.grant.forget();
                inner.asked = false;
                inner.last_instance = None;
            }
            changed
        };
        if changed {
            self.take_back(&ctl, |_, e| e == epoch);
        }
        ctl.member_key_of(epoch).map(|_| epoch)
    }

    /// The app's word on it all, as it is now. Each that differs from the one before has the next number: made and numbered
    /// under one lock, so a later number is never an older word.
    fn authority(&self) -> Authority {
        self.sync();
        self.word(&mut self.said.locked())
    }

    fn word(&self, said: &mut Authority) -> Authority {
        let ctl = self.ctl.upgrade();
        let epoch = ctl.as_ref().and_then(|ctl| {
            let epoch = ctl.identity_epoch();
            ctl.member_key_of(epoch).map(|_| epoch)
        });
        let enabled = ctl.is_some_and(|ctl| ctl.with_settings(|s| s.experimental.vrchat_bridge));
        let mut now = {
            let inner = self.inner.locked();
            // An identity nothing here was told of yet has no grant of its own.
            let known = epoch == Some(inner.epoch);
            Authority { revision: said.revision, withdrawn: said.withdrawn, epoch, allowed: known && inner.grant.allowed(Instant::now()), asked: known && inner.asked, enabled, paused: self.is_held() }
        };
        if now != *said {
            now.revision += 1;
            // What was asked under an earlier word is not done under this one, if this takes anything back.
            if now.paused && !said.paused || said.allowed && !now.allowed || said.enabled && !now.enabled || now.epoch != said.epoch {
                now.withdrawn = now.revision;
            }
            *said = now;
        }
        now
    }

    /// The person's Pause, or its end, as `to` makes of what it is: the word from here on, numbered.
    fn pause(&self, to: impl FnOnce(bool) -> bool) -> Authority {
        self.sync();
        let mut said = self.said.locked();
        self.held.store(to(self.is_held()), Ordering::SeqCst);
        self.word(&mut said)
    }

    /// The controller, and whom a request of `session` is for now, when it may read (or ask): nothing is done on it.
    fn enter(&self, session: u64) -> Result<(Shared, Ticket), Refusal> {
        let ctl = self.ctl()?;
        let authority = self.authority();
        if !self.inner.locked().sessions.contains(&session) {
            return Err(Refusal::SessionOver);
        }
        match authority.epoch.filter(|_| authority.allowed && authority.enabled) {
            None => Err(Refusal::NotAuthorised),
            Some(epoch) => Ok((ctl, Ticket { session, epoch })),
        }
    }

    /// [`Core::enter`], for what only ends or gives back: whatever was turned off.
    fn enter_to_end(&self, session: u64) -> Result<(Shared, Ticket), Refusal> {
        let ctl = self.ctl()?;
        self.sync();
        Ok((ctl.clone(), Ticket { session, epoch: ctl.identity_epoch() }))
    }

    /// Whether that session and that identity are still there.
    fn there(&self, ctl: &Controller, ticket: Ticket) -> bool {
        ctl.identity_epoch() == ticket.epoch && self.inner.locked().sessions.contains(&ticket.session)
    }

    fn member(ctl: &Controller, epoch: u64) -> Result<String, Refusal> {
        ctl.member_key_of(epoch).ok_or(Refusal::NotAuthorised)
    }

    fn show_consent(&self) {
        let Some(ctl) = self.ctl.upgrade() else { return };
        let member = ctl.member_key_of(ctl.identity_epoch());
        let shown = crate::addon::shown::Consent { held: self.is_held(), ..self.book.locked().shown(member.as_deref()) };
        ctl.update_if(|s| {
            let changed = s.addon_consent != shown;
            if changed {
                s.addon_consent = shown.clone();
            }
            changed
        });
    }

    /// What Settings asks that is the app's own to do. What is then the add-on's to do too is handed on under the word
    /// returned; `None`: there is nothing to hand on.
    pub(super) fn command(&self, command: Command) -> Option<Standing> {
        let ctl = self.ctl.upgrade()?;
        let epoch = ctl.identity_epoch();
        match command {
            Command::Permission { class, on } => {
                if let Some(member) = ctl.member_key_of(epoch) {
                    let kept = self.book.locked().permit(&member, class, on);
                    if kept.is_err() {
                        ctl.notify(NoticeKind::Error, if on { tr("This permission could not be saved, so it stays off.").to_string() } else { tr("This permission is off now, but that could not be saved: switch it off again after Orbiters restarts.").to_string() });
                    }
                }
                if !on {
                    self.barrier();
                }
                self.show_consent();
                None
            }
            Command::Answer { request, allow } => {
                self.book.locked().answer(epoch, request, allow);
                self.show_consent();
                None
            }
            Command::Pause => Some(self.paused_now(&ctl, |_| true)),
            Command::Resume => Some(self.paused_now(&ctl, |_| false)),
            Command::Stop => {
                ctl.update_settings(|s| s.experimental.vrchat_bridge = false);
                self.barrier();
                let word = self.pause(|_| false);
                self.call_off(&ctl);
                self.give_main_back(&ctl);
                self.hold(&ctl);
                self.show_consent();
                Some(word.standing())
            }
            _ => Some(self.authority().standing()),
        }
    }

    /// Paused, or going on, as `to` makes of what it is, with all that comes of it here.
    fn paused_now(&self, ctl: &Shared, to: impl FnOnce(bool) -> bool) -> Standing {
        let word = self.pause(to);
        if word.paused {
            self.barrier();
            // What is under way of the person's own computer stops too: its picture, the camera lent for it, a start held, the
            // reconstructions waiting for it.
            self.release_leases(ctl, |_, _| false);
            self.hold(ctl);
        }
        self.show_consent();
        word.standing()
    }

    /// The VRChats that are the add-on's, as the app itself found them.
    fn driven(&self) -> Vec<u32> {
        let mut pids: Vec<u32> = self.inner.locked().games.iter().filter_map(|g| g.pid).collect();
        pids.sort_unstable();
        pids
    }

    /// Whether the person paused the add-on.
    pub(super) fn is_held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }

    // ---- what is held, and its end ----

    /// A session ended: everything it held goes back, everything it asked for that is not done is not done any more.
    pub(super) fn close(&self, session: u64) {
        let was_open = {
            let mut inner = self.inner.locked();
            let was = inner.sessions.contains(&session);
            inner.sessions.retain(|s| *s != session);
            was
        };
        if let Some(ctl) = self.ctl.upgrade().filter(|_| was_open) {
            self.take_back(&ctl, |s, _| s != session);
        }
    }

    /// The person's word, or the server's, is over: what was asked, allowed, lent, reserved, queued or begun is too. A game still
    /// running keeps its handle, so that it can be closed.
    fn call_off(&self, ctl: &Shared) {
        self.book.locked().forget(|_, _| false);
        self.release_leases(ctl, |_, _| false);
        self.pacer.cancel(|_, _| false);
        self.outside.unlabel(&self.taking_back(), ctl, &|_, _| false);
        let labels = std::mem::take(&mut self.inner.locked().labels);
        for label in labels {
            self.over(label.approval.as_ref(), Outcome::Stopped);
        }
    }

    /// The person's own VRChat that the add-on drove is theirs at once, as it runs: nothing of the app's keeps off it any more. One
    /// beside it stays the add-on's, to be closed.
    fn give_main_back(&self, ctl: &Shared) {
        let mains: Vec<Game> = {
            let mut inner = self.inner.locked();
            let (mains, stay) = std::mem::take(&mut inner.games).into_iter().partition(|g| matches!(g.seat, Seat::Main { .. }));
            inner.games = stay;
            mains
        };
        for game in mains {
            self.forget(ctl, &game);
        }
    }

    /// Takes back all that was issued but what `keep` (session, epoch) says yes to. Whoever asks took it away first.
    fn take_back(&self, ctl: &Shared, keep: impl Fn(u64, u64) -> bool) {
        self.barrier();
        self.release_leases(ctl, &keep);
        self.pacer.cancel(&keep);
        self.book.locked().forget(&keep);
        self.outside.unlabel(&self.taking_back(), ctl, &keep);
        let (gone, labels) = {
            let mut inner = self.inner.locked();
            let (stay, gone): (Vec<Game>, Vec<Game>) = std::mem::take(&mut inner.games).into_iter().partition(|g| keep(g.session, g.epoch));
            inner.games = stay;
            inner.instances.retain(|i| keep(i.session, i.epoch));
            inner.captures.retain(|c| keep(c.session, c.epoch));
            inner.media.retain(|m| keep(m.session, m.epoch));
            inner.uploads.retain(|(t, ..)| keep(t.session, t.epoch));
            inner.accounts.retain(|(t, _), _| keep(t.session, t.epoch));
            let (stay, labels): (Vec<LabelAsked>, Vec<LabelAsked>) = std::mem::take(&mut inner.labels).into_iter().partition(|l| keep(l.ticket.session, l.ticket.epoch));
            inner.labels = stay;
            (gone, labels)
        };
        for game in gone {
            self.forget(ctl, &game);
        }
        for label in labels {
            self.book.locked().over_if(label.approval.as_ref(), Outcome::Stopped);
        }
        self.hold(ctl);
        self.show_consent();
    }

    /// Gives back the reservations, the camera and the recordings of what `keep` says no to.
    fn release_leases(&self, ctl: &Shared, keep: impl Fn(u64, u64) -> bool) {
        let (tokens, loan, stop) = {
            let mut inner = self.inner.locked();
            let (stay, go): (Vec<Lease>, Vec<Lease>) = std::mem::take(&mut inner.leases).into_iter().partition(|l| keep(l.session, l.epoch));
            inner.leases = stay;
            let lent = inner.loan.as_ref().is_some_and(|l| !inner.games.iter().any(|g| g.handle == l.game && keep(g.session, g.epoch)));
            let loan = if lent { inner.loan.take() } else { None };
            let stop: Vec<u64> = inner.captures.iter().filter(|c| c.serial > 0 && !keep(c.session, c.epoch)).map(|c| c.serial).collect();
            (go, loan, stop)
        };
        let back = self.taking_back();
        for lease in tokens {
            self.unreserve(lease.token);
        }
        for serial in stop {
            self.outside.stop_recording(&back, ctl, serial);
        }
        if let Some(loan) = loan {
            self.outside.return_camera(&back, ctl, loan.id);
        }
    }

    fn unreserve(&self, token: u64) {
        self.mac(|mac| self.outside.unreserve(&self.taking_back(), mac, token));
    }

    /// The person starts a VRChat: a start reserved for the add-on and not made yet is theirs.
    fn yield_start(&self) {
        let tokens: Vec<u64> = std::mem::take(&mut self.inner.locked().leases).into_iter().map(|l| l.token).collect();
        for token in tokens {
            self.unreserve(token);
        }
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

    /// Whether nothing of the add-on is running or waiting to act (lets `addon-host` sleep longer at rest).
    fn is_idle(&self) -> bool {
        let authority = self.authority();
        let inner = self.inner.locked();
        inner.sessions.is_empty()
            && inner.games.is_empty()
            && inner.leases.is_empty()
            && inner.captures.is_empty()
            && inner.loan.is_none()
            && inner.labels.is_empty()
            && inner.uploads.is_empty()
            && !(authority.epoch.is_some() && (authority.enabled || inner.grant.due(Instant::now())))
    }

    /// Every second, on every platform: the server is asked, what lapsed ends, the games are looked at.
    pub(super) fn tick(&self) {
        let Some(ctl) = self.ctl.upgrade() else { return };
        let authority = self.authority();
        if authority.epoch.is_some() && self.inner.locked().grant.due(Instant::now()) {
            self.ask_server(&ctl);
        }
        if !(authority.allowed && authority.enabled && authority.epoch.is_some()) {
            self.barrier();
            self.call_off(&ctl);
            if !authority.enabled {
                self.give_main_back(&ctl);
            }
        }
        let lapsed: Vec<u64> = {
            let mut inner = self.inner.locked();
            let now = Instant::now();
            let lapsed = inner.leases.iter().filter(|l| l.ends <= now).map(|l| l.token).collect();
            inner.leases.retain(|l| l.ends > now);
            lapsed
        };
        for token in lapsed {
            self.unreserve(token);
        }
        self.look(&ctl, None);
        self.follow_recording(&ctl);
        self.follow_loan(&ctl);
        self.follow_uploads(&ctl);
        self.hold(&ctl);
        ctl.end_lapsed_loan();
        self.show_consent();
    }

    /// A page the add-on is on was opened: whether the server is asked again now ([`Grant::page_opened`]).
    pub(super) fn page_opened(&self, now: Instant) -> bool {
        self.inner.locked().grant.page_opened(now)
    }

    /// Another credential: the server is asked again at the next look.
    pub(super) fn ask_again(&self) {
        self.inner.locked().grant.ask_again();
    }

    /// The computer woke: whether the server is asked again now ([`Grant::woke`]).
    pub(super) fn woke(&self) -> bool {
        self.inner.locked().grant.woke()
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
                let mut inner = me.inner.locked();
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
        // A Mac's shared starts, by their launches.
        let shared: Vec<(GameHandle, u64, bool)> = self.inner.locked().games.iter().filter_map(|g| Some((g.handle.clone(), g.launch?, g.settled_as_started()))).collect();
        let library = self.mac(|mac| mac.library().to_path_buf());
        let up: Vec<(GameHandle, games::Sight)> = shared
            .into_iter()
            .filter_map(|(handle, launch, worth)| {
                let seen = self.launch_seen(launch).filter(|l| l.running && !l.over && !l.lost)?;
                // Its screen is looked at once its log says it is there: every second, not for the whole start.
                let sight = seen.launcher.zip(seen.session.as_deref()).zip(library.as_deref()).filter(|_| worth).map(|((launcher, session), library)| self.eyes.sight(library, session, launcher));
                Some((handle, sight.unwrap_or_default()))
            })
            .collect();
        let log_dir = self.mac(|mac| orbiters_core::obelisk::vrchat_log_dir(mac.library()));
        let mut inner = self.inner.locked();
        let Inner { games, accounts, spawned, .. } = &mut *inner;
        let pids: Vec<(GameHandle, Option<u32>)> = games.iter().map(|g| (g.handle.clone(), g.pid)).collect();
        let main = ctl.sides.main_pid();
        let mut worlds: Vec<(u64, String)> = Vec::new();
        // What was found (or is gone) of those beside the others: epoch, profile, the record of it.
        let mut starts: Vec<(u64, u32, Option<receipts::Started>)> = Vec::new();
        for game in games.iter_mut().filter(|g| only.is_none_or(|h| *h == g.handle)) {
            if game.launch.is_some() {
                let sight = up.iter().find(|(h, _)| *h == game.handle).map(|(_, sight)| *sight);
                game.look_shared(log_dir.as_deref().unwrap_or(Path::new("")), sight);
                worlds.extend(game.arrived_as_started().map(|w| (game.epoch, w)));
                continue;
            }
            let others: Vec<u32> = pids.iter().filter(|(h, _)| *h != game.handle).filter_map(|(_, p)| *p).chain(main.filter(|m| Some(*m) != game.pid)).collect();
            let before = (game.pid, game.log.clone(), game.query);
            game.look(self.eyes.as_ref(), &roster, &others);
            if let Seat::Beside { profile, .. } = game.seat {
                let whose = (Ticket { session: game.session, epoch: game.epoch }, profile);
                match &game.account {
                    Some(account) => drop(accounts.insert(whose, account.clone())),
                    None if game.needs_sign_in => drop(accounts.remove(&whose)),
                    None => {}
                }
            }
            let place = game.place();
            if let Some(world) = place.world_id.filter(|_| place.in_world) {
                worlds.push((game.epoch, world));
            }
            if let (None, Some(pid), Some(born)) = (before.0, game.pid, game.born) {
                spawned.push((pid, born));
            }
            match game.seat {
                Seat::Beside { profile, .. } => {
                    if before.0 != game.pid {
                        starts.push((game.epoch, profile, self.start_record(game)));
                    }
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
        if !games.iter().any(|g| matches!(g.seat, Seat::Beside { .. }) && g.pid.is_none() && g.gone.is_none() && g.launched.elapsed() < Duration::from_secs(20)) {
            ctl.sides.launching(false);
        }
        drop(inner);
        let mut receipts = self.receipts.locked();
        for (epoch, profile, found) in starts {
            match found.zip(ctl.member_key_of(epoch)) {
                Some((started, member)) => drop(receipts.start(receipts::Started { member, ..started })),
                None => receipts.start_over(profile),
            }
        }
        for (epoch, world) in worlds {
            if let Some(member) = ctl.member_key_of(epoch) {
                receipts.visited(&member, &world);
            }
        }
    }

    /// What is kept of a game beside the others, once it is the process it is (`None`: it is none).
    fn start_record(&self, game: &Game) -> Option<receipts::Started> {
        let (pid, born, log) = (game.pid?, game.born?, game.log.clone()?);
        let log_id = orbiters_projects::owned::id_of(&log).ok()?;
        let run = self.run.clone();
        Some(receipts::Started { member: String::new(), run, epoch: game.epoch, profile: game.profile(), pid, born, log, log_id, link: game.link.clone() })
    }

    fn launch_seen(&self, id: u64) -> Option<LaunchSeen> {
        self.mac(|mac| mac.play().launch(id)).flatten().map(|l| LaunchSeen {
            lost: l.session.as_deref().is_some_and(session::picture_lost),
            launcher: l.launcher,
            session: l.session,
            running: l.running,
            ended: l.ended,
            failure: l.failure.map(|f| session::plain(f.words)),
            over: l.over,
        })
    }

    /// Reconstructions wait while one of the add-on's games is on its way somewhere: for as long as that can last and it may go,
    /// and no longer. Nobody asks for it.
    fn hold(&self, ctl: &Shared) {
        let authority = self.authority();
        let allowed = !self.is_held() && authority.epoch.is_some() && authority.allowed && authority.enabled;
        let held = allowed && {
            let inner = self.inner.locked();
            // A trip: a start reserved for one, a game on its way to the place it was started into, or one that went from there a
            // moment ago, to be started again in the next. A profile's own start (to its home, to sign in) is none.
            !inner.leases.is_empty()
                || inner.games.iter().filter(|g| g.link.is_some()).any(|g| match g.gone {
                    Some(gone) => gone.elapsed() < games::RESTARTS_WITHIN,
                    None => !g.arrived && g.launched.elapsed() < games::ARRIVES_WITHIN,
                })
        };
        let was = {
            let mut until = ctl.reconstructions_held_until.locked();
            std::mem::replace(&mut *until, held.then(|| Instant::now() + LOOK_EVERY * 5)).is_some()
        };
        if was && !held {
            ctl.next_reconstruction();
        }
    }

    /// The recording of the add-on's under way goes on only while all it was let begin on still stands.
    fn follow_recording(&self, ctl: &Shared) {
        if ctl.is_capturing() {
            let serial = ctl.recording_number();
            if !self.may_go_on(serial) {
                self.outside.stop_recording(&self.taking_back(), ctl, serial);
            }
        }
    }

    /// Whether recording `serial` may go on (in another folder, in another world, or as it is): one that is not the add-on's
    /// is the person's, and always may.
    fn may_go_on(&self, serial: u64) -> bool {
        let of = self.inner.locked().captures.iter().find(|c| serial > 0 && c.serial == serial).map(|c| Ticket { session: c.session, epoch: c.epoch });
        of.map_or_else(
            || self.persons(serial),
            |ticket| {
                let may = self.effect(ticket, &What::GoOn { serial }, None, |_| Ok(())).is_ok();
                if !may {
                    self.withhold(ticket, serial);
                }
                may
            },
        )
    }

    /// Recording `serial` may not go on. Where that is for its game's having left the place it was let record in, what it was
    /// writing holds what was recorded until this was seen: that folder is the person's, with no record of the add-on's, and is
    /// neither listed, published nor deleted for it.
    fn withhold(&self, ticket: Ticket, serial: u64) {
        let Some(ctl) = self.ctl.upgrade() else { return };
        let game = {
            let inner = self.inner.locked();
            inner.captures.iter().find(|c| c.serial == serial && !c.left).and_then(|c| c.game.clone())
        };
        let Some(game) = game else { return };
        // (One that ended was there until it did.)
        if !self.live(&ctl, ticket, &game).is_ok_and(|live| !(live.place.in_world && live.private)) {
            return;
        }
        let dir = {
            let mut inner = self.inner.locked();
            let Some(capture) = inner.captures.iter_mut().find(|c| c.serial == serial) else { return };
            capture.left = true;
            capture.dirs.pop()
        };
        if let Some(dir) = dir {
            self.receipts.locked().disown(&dir);
            self.inner.locked().captures.retain(|c| c.serial > 0 || c.dirs.last() != Some(&dir));
        }
    }

    /// Whether recording `serial`, of which the host has nothing (any more), is the person's: nothing that was started for the
    /// add-on ever is.
    fn persons(&self, serial: u64) -> bool {
        self.ctl.upgrade().is_none_or(|ctl| serial == 0 || ctl.addon_recording.load(Ordering::Acquire) != serial)
    }

    /// What came of the uploads asked for is written down once they end.
    fn follow_uploads(&self, ctl: &Shared) {
        use crate::state::UploadState;
        // Those registered first, then how they go: a job is on show before it is registered, so one that is not (any more) was
        // taken off the list when it had ended, however it did.
        let registered: Vec<u64> = self.inner.locked().uploads.iter().filter(|(_, _, a)| a.is_some()).map(|(_, id, _)| *id).collect();
        if registered.is_empty() {
            return;
        }
        let shown = ctl.view().uploads.clone();
        let ended: Vec<(Option<Approval>, Outcome)> = {
            let mut inner = self.inner.locked();
            let mut ended = Vec::new();
            for (_, id, approval) in inner.uploads.iter_mut().filter(|(_, id, a)| a.is_some() && registered.contains(id)) {
                let outcome = match shown.iter().find(|u| u.id == *id).map(|u| &u.state) {
                    Some(UploadState::Done { .. }) => Outcome::Done,
                    Some(UploadState::Failed { .. }) => Outcome::Failed,
                    Some(UploadState::Preparing | UploadState::Sending) => continue,
                    // Not known: nothing is said of it.
                    None => Outcome::Begun,
                };
                ended.push((approval.take(), outcome));
            }
            ended
        };
        for (approval, outcome) in ended {
            self.over(approval.as_ref(), outcome);
        }
    }

    /// Labels of the add-on's were sent, refused by Orbiters, or dropped: those asked for as `asks`, and no others.
    fn labels_went(&self, asks: &[u64], outcome: Outcome) {
        let went = {
            let mut inner = self.inner.locked();
            let (went, stay): (Vec<LabelAsked>, Vec<LabelAsked>) = std::mem::take(&mut inner.labels).into_iter().partition(|l| asks.contains(&l.ask));
            inner.labels = stay;
            went
        };
        for label in went {
            self.over(label.approval.as_ref(), outcome);
        }
    }

    /// The camera goes back once the picture it was lent for is saved.
    fn follow_loan(&self, ctl: &Shared) {
        let (id, serial) = {
            let mut inner = self.inner.locked();
            let Some(loan) = &inner.loan else { return };
            if !ctl.loan_is(loan.id) {
                // The person took it, or its time was up: what it recorded by then is kept, and recorded no further.
                let serial = loan.serial;
                inner.loan = None;
                drop(inner);
                if let Some(serial) = serial {
                    self.outside.stop_recording(&self.taking_back(), ctl, serial);
                }
                return;
            }
            // Without one, its picture is being started (`start_capture` has it).
            let Some(serial) = loan.serial else { return };
            (loan.id, serial)
        };
        if ctl.recording_number() != serial || ctl.view().capture.state == CaptureState::Idle {
            self.inner.locked().loan = None;
            self.outside.return_camera(&self.taking_back(), ctl, id);
        }
    }

    /// Whether the worker may be sent start `segment` of recording `serial`: anybody's but the add-on's, always; the add-on's, as
    /// it may go on now, and the start is its own from here.
    fn segment_may_start(&self, serial: u64, segment: u64) -> bool {
        let of = self.inner.locked().captures.iter().find(|c| serial > 0 && c.serial == serial).map(|c| Ticket { session: c.session, epoch: c.epoch });
        let Some(ticket) = of else { return self.persons(serial) };
        let Some(ctl) = self.ctl.upgrade() else { return false };
        let may = self.effect(ticket, &What::GoOn { serial }, None, |permit| {
            let mut inner = self.inner.locked();
            let Some(capture) = inner.captures.iter_mut().find(|c| c.serial == serial) else { return Err(Refusal::NotYours) };
            // It begins: in the world the app will say it is of.
            if capture.segments.is_empty() {
                Self::followed(&ctl, &permit.found)?;
            }
            capture.segments.push(segment);
            Ok(())
        });
        if may.is_err() {
            self.withhold(ticket, serial);
        }
        may.is_ok()
    }

    /// The worker began to write in `dir`, answering start `segment` (`WorkerEvent::Started`): when that is one of the add-on's,
    /// this is its record, and the only moment there is for one. What may not go on there any more is no record's, whatever was
    /// written; nor is what cannot be recorded as its own; and neither is recorded any further.
    pub(super) fn began(&self, segment: u64, dir: &Path) {
        let Some(ctl) = self.ctl.upgrade() else { return };
        let found = {
            let inner = self.inner.locked();
            inner.captures.iter().find(|c| segment > 0 && c.segments.contains(&segment)).map(|c| {
                // Where its game is now; the first, else, where it was as it began.
                let place = c.game.as_ref().and_then(|h| inner.games.iter().find(|g| g.handle == *h)).map(|g| g.place()).unwrap_or_default();
                let now = place.world_id.filter(|_| place.in_world).map(|id| (id, place.world_name.unwrap_or_default()));
                let world = now.or_else(|| c.world.clone().filter(|_| c.dirs.is_empty()));
                (Ticket { session: c.session, epoch: c.epoch }, c.serial, c.recording.clone(), c.member.clone(), world)
            })
        };
        let Some((ticket, serial, recording, member, world)) = found else { return };
        // Judged, and bound under that judgement.
        let bound = self.effect(ticket, &What::GoOn { serial }, None, |_| {
            if !self.receipts.locked().picture(&recording, &member, dir, world.clone()) {
                return Err(Refusal::RecordsUnkept);
            }
            if let Some(capture) = self.inner.locked().captures.iter_mut().find(|c| c.serial == serial) {
                capture.dirs.push(dir.to_path_buf());
            }
            Ok(())
        });
        if let Err(refusal) = bound {
            log_info!("a recording of the add-on's may not go on ({refusal:?}): stopped", refusal = refusal); // i18n: not shown (diagnostics)
            self.withhold(ticket, serial);
            self.outside.stop_recording(&self.taking_back(), &ctl, serial);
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
        // (Not offered on this kind of computer: nothing of it runs, what stands in its place neither.)
        if !orbiters_core::here::HERE.bridge {
            return;
        }
        let pacer = Pacer::for_controller(Arc::downgrade(self));
        let core = Core::new(Arc::downgrade(self), Arc::new(games::Real), Arc::new(outside::Real), Arc::new(outside::Here), pacer, Some(&orbiters_core::paths::config_dir()));
        *self.addon_host.locked() = Some(core.clone());
        let manager = crate::addon::manager::Manager::start(Arc::new(OfTheApp { ctl: Arc::downgrade(self), core: core.clone() }));
        let manager_weak = Arc::downgrade(&manager);
        *self.addon.locked() = Some(manager);
        let weak = Arc::downgrade(&core);
        let mut last_key: Option<(bool, bool, u64)> = None;
        use super::scheduler::{Lane, Step};
        self.schedule(
            Lane::Local,
            "addon-host",
            |s| (s.settings.experimental.vrchat_bridge, s.settings.development, s.n4n0.account_epoch),
            move |ctl| {
                let Some(core) = weak.upgrade() else {
                    return Step::Done;
                };
                let s = ctl.view();
                let key = (s.settings.experimental.vrchat_bridge, s.settings.development, s.n4n0.account_epoch);
                drop(s);
                if last_key.replace(key).is_some_and(|prev| prev != key) {
                    if let Some(m) = manager_weak.upgrade() {
                        m.wake();
                    }
                }
                core.tick();
                let wait = if core.is_idle() { Duration::from_secs(30) } else { LOOK_EVERY };
                Step::Wait(Some(wait))
            },
        );
    }

    /// What Settings shows of the add-on, with what is the host's to say: whether the account has it, which VRChats are its, and that
    /// the person paused it.
    fn show_addon(&self, status: crate::addon::shown::Status) {
        use crate::addon::shown::{Paused, Status};
        let host = self.addon_host.locked().clone();
        let Some(host) = host else { return };
        // Paused is what the app refuses its add-on, whatever the add-on says; their own input is the add-on's to wait for.
        let paused = if host.is_held() { Some(Paused::Held) } else { status.paused.clone().filter(|p| *p != Paused::Held) };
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
        let host = self.addon_host.locked().clone();
        let word = match host {
            Some(host) => host.command(command),
            None => Some(Standing::default()),
        };
        if let Some(word) = word {
            self.tell_addon(command, word);
        }
    }

    fn tell_addon(&self, command: Command, word: Standing) {
        let addon = self.addon.locked().clone();
        if let Some(addon) = addon {
            addon.command(command, word);
        }
    }

    /// The add-on's own pause key was pressed: paused, or going on, whichever it is not. Decided and numbered as one thing, and
    /// the add-on is told as of a press in Settings.
    fn addon_pause_pressed(self: &Shared, host: &Core) -> Standing {
        let word = host.paused_now(self, |held| !held);
        self.tell_addon(if word.paused { Command::Pause } else { Command::Resume }, word);
        word
    }

    /// The app quits: what the add-on holds is released while OSC still works.
    pub fn stop_bridge(&self) {
        let addon = self.addon.locked().take();
        if let Some(addon) = addon {
            addon.shutdown();
        }
        let host = self.addon_host.locked().take();
        if let Some(host) = host {
            let sessions = host.inner.locked().sessions.clone();
            for session in sessions {
                host.close(session);
            }
        }
    }

    /// The worker began to write in `dir`, answering start `segment`.
    pub(super) fn recording_began(&self, segment: u64, dir: &Path) {
        let host = self.addon_host.locked().clone();
        if let Some(host) = host {
            host.began(segment, dir);
        }
    }

    /// Whether a 3D picture can start from where VRChat's camera is: VRChat told it, or the capture kit worn will, in the first frame.
    pub(super) fn camera_pose_known(&self) -> bool {
        if self.snapshot.locked().worn_kit == Some(true) {
            return true;
        }
        let osc = self.osc_values.locked();
        osc.latest.get(super::burst::POSE).is_some_and(|(values, _)| {
            let floats = super::burst::floats(values);
            floats.len() == 6 && floats.iter().any(|f| *f != 0.0)
        })
    }

    /// Whether recording `serial` may go on in another folder or world: the add-on's only while it may; anybody else's, always.
    pub(super) fn recording_may_go_on(&self, serial: u64) -> bool {
        let host = self.addon_host.locked().clone();
        host.is_none_or(|host| host.may_go_on(serial))
    }

    /// Whether the worker may be sent start `segment` of recording `serial` (asked under the recording's start gate).
    pub(super) fn segment_may_start(&self, serial: u64, segment: u64) -> bool {
        let host = self.addon_host.locked().clone();
        host.is_none_or(|host| host.segment_may_start(serial, segment))
    }

    /// The person starts a VRChat: nothing reserved for the add-on is in their way.
    pub(super) fn addon_yields_start(&self) {
        let host = self.addon_host.locked().clone();
        if let Some(host) = host {
            host.yield_start();
        }
    }

    /// Leave to send the label changes of `world` the add-on asked for (`from`); else whether they may go later, or never.
    pub(super) fn addon_label_leave(&self, from: orbiters_core::world_feedback::Origin, world: &str) -> Result<super::through::Sending, May> {
        let host = self.addon_host.locked().clone().ok_or(May::Drop)?;
        host.step(Ticket { session: from.session, epoch: from.epoch }, &What::SendLabel { world }, None)
    }

    /// What a test wants done as a request of the add-on's is about to go.
    pub(super) fn addon_wire(&self) -> super::through::Wire {
        self.addon_host.locked().clone().and_then(|host| host.wire())
    }

    /// What came of those asked for as `asks`.
    pub(super) fn addon_labels_went(&self, asks: &[u64], outcome: Outcome) {
        let host = self.addon_host.locked().clone();
        if let Some(host) = host {
            host.labels_went(asks, outcome);
        }
    }
}

/// What the add-on's manager asks of the app.
struct OfTheApp {
    ctl: Weak<Controller>,
    core: Arc<Core>,
}

impl crate::addon::manager::App for OfTheApp {
    fn authority(&self) -> Authority {
        self.core.authority()
    }

    fn session(&self) -> Arc<dyn Host> {
        Arc::new(self.core.open())
    }

    fn account(&self, epoch: u64) -> Option<crate::addon::fetch::Account> {
        let (api, token) = self.ctl.upgrade()?.account_api_of(epoch)?;
        Some(crate::addon::fetch::Account { api, token })
    }

    fn environment(&self) -> orbiters_addon::package::documents::Environment {
        use orbiters_addon::package::documents::Environment;
        match orbiters_core::account::Server::current() {
            orbiters_core::account::Server::Production => Environment::Prod,
            orbiters_core::account::Server::Development => Environment::Dev,
        }
    }

    fn publish(&self, status: crate::addon::shown::Status) {
        if let Some(ctl) = self.ctl.upgrade() {
            ctl.show_addon(status);
        }
    }

    fn signed_out(&self) -> bool {
        self.ctl.upgrade().is_some_and(|ctl| ctl.signed_as() == orbiters_n4n0::status::SignedAs::Nobody)
    }

    fn refused(&self, epoch: u64) -> bool {
        let inner = self.core.inner.locked();
        inner.epoch == epoch && inner.grant.refused()
    }

    fn member(&self, epoch: u64) -> Option<String> {
        use sha2::Digest as _;
        let key = self.ctl.upgrade()?.member_key_of(epoch)?;
        Some(sha2::Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect())
    }
}

#[cfg(test)]
impl Core {
    /// A test's host: member `user` signed in, granted, the person has it on, and nothing of this computer is looked at.
    pub(super) fn for_test(ctl: &Shared, user: &str) -> Arc<Self> {
        Self::for_test_with(ctl, user, Arc::new(Blind), Arc::new(outside::Real), Arc::new(Blind), Pacer::for_controller(Arc::downgrade(ctl)), None)
    }

    fn for_test_with(ctl: &Shared, user: &str, eyes: Arc<dyn Eyes>, outside: Arc<dyn Outside>, library: Arc<dyn Library>, pacer: Arc<Pacer>, folder: Option<&Path>) -> Arc<Self> {
        ctl.sign_in_for_test(user);
        ctl.update(|s| s.settings.experimental.vrchat_bridge = true);
        let core = Core::new(Arc::downgrade(ctl), eyes, outside, library, pacer, folder);
        core.grant(true);
        *ctl.addon_host.lock().unwrap() = Some(core.clone());
        core
    }

    /// Runs what a test wants done between an effect's being asked for and its being done.
    fn between(&self, name: &str) {
        let hook = self.between.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook(name);
        }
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
        let member = ctl.member_key_of(ctl.identity_epoch()).expect("signed in");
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

#[cfg(test)]
impl Library for Blind {
    fn world(&self, _ctl: &Shared, _world: &str) -> Option<crate::worlds::VisitedWorld> {
        None
    }

    fn is_projects_world(&self, _world: &str) -> bool {
        false
    }

    fn entry(&self, _server: orbiters_core::account::Server, _dir: &Path) -> Option<super::shares::Entry> {
        None
    }

    fn published(&self, _server: orbiters_core::account::Server, _dir: &Path) -> Option<PublishSeen> {
        None
    }

    fn hash_of(&self, _path: &Path) -> Option<String> {
        None
    }

    fn result_of(&self, _dir: &Path) -> String {
        String::new()
    }

    fn card_needs(&self, _dir: &Path) -> bool {
        false
    }

    fn visits(&self) -> orbiters_core::visited::History {
        Default::default()
    }

    fn other_account(&self, _server: orbiters_core::account::Server) -> bool {
        false
    }
}
