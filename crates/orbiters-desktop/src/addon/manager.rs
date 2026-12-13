//! The add-on's manager: asks Orbiters whether this account may have it, fetches, checks and installs it (by itself for an account
//! Orbiters grants it to, as an add-on of the installation; when the person says so otherwise), runs the one that was verified, keeps
//! it running while it may, and takes it off this computer when Orbiters says it is not this account's any more. What an answer, a file or a clock comes to is decided by
//! `orbiters_addon::package`; what is kept is [`super::store`]'s; what the add-on may do is the host's, never decided here.
//!
//! One session of the host's for each program started: over as the program is.

use orbiters_core::locks::*;
use super::door::{Door, For};
use super::fetch::{self, Account, NotFetched};
use super::run::{self, Ends, Running, Starts};
use super::store::{self, Granted, Kept, Store};
use super::Manages;
use orbiters_addon::front_door::clients::Registrations;
use orbiters_addon::front_door::closed::Closed;
use orbiters_addon::host::{Authority, Host, Standing};
use orbiters_addon::package::decide::{step, Answer, Event, Here, Memory, Outcome, Refused, State};
use orbiters_addon::package::documents::{Environment, Keys, Manifest, Platform};
use orbiters_addon::shown::{Command, Part, Run, Said, Status, Why};
use orbiters_addon::wire::{app, PROTOCOL};
use orbiters_addon::AddOn as _;
use orbiters_i18n::tr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime};

const LOOK_EVERY: Duration = Duration::from_millis(250);
/// On macOS, wait longer while idle (nothing running, downloading or enabled), still well below [`SLEPT`].
#[cfg(target_os = "macos")]
const IDLE_LOOK_EVERY: Duration = Duration::from_secs(5);
/// A look this late after the one before: the computer slept (or this process did not run, which is the same to whoever waits).
const SLEPT: Duration = Duration::from_secs(20);
/// How soon the manifest route is asked again, where nothing says sooner: what is installed is wanted, and it did not answer.
const ASK_AGAIN: Duration = Duration::from_secs(30);
/// How long a program has to end once it is told to.
const END_WITHIN: Duration = Duration::from_secs(4);
/// Ended by itself this often within [`ENDS_IN`]: it is left alone for [`REST`].
const ENDS_MOST: usize = 3;
const ENDS_IN: Duration = Duration::from_secs(120);
const REST: Duration = Duration::from_secs(300);
/// How soon a fetch that failed is tried again by itself.
const FETCH_AGAIN: Duration = Duration::from_secs(300);
/// How often the route is asked where nothing else asks it: an account granted it that has none yet (a release published since), and
/// one installed that does not run (an update, or the grant withdrawn).
const LOOK_AGAIN: Duration = Duration::from_secs(300);
/// How long what is installed stays on this computer while Orbiters cannot be reached, after its last yes (review #3): a developer
/// offline is not stranded for a weekend, and a copy that no answer keeps is never kept for longer. A no, a sign-out, another account
/// or the other environment takes it off at once.
pub const OFFLINE_KEEP: Duration = Duration::from_secs(72 * 60 * 60);
/// How often a yes still coming is written down again.
const YES_KEPT_EVERY: i64 = 60 * 60 * 1000;
/// How long the app's end waits for a start or an end under way to settle (review #5): past it, Windows ends the program with the
/// service's job anyway.
const SETTLE_WITHIN: Duration = Duration::from_secs(6);

/// What the manager asks of the app.
pub trait App: Send + Sync {
    /// The app's word on the add-on, now.
    fn authority(&self) -> Authority;
    /// A new session of the host's, for a program about to be spoken to.
    fn session(&self) -> Arc<dyn Host>;
    /// The account of that identity, to ask Orbiters as.
    fn account(&self, epoch: u64) -> Option<Account>;
    fn environment(&self) -> Environment;
    fn publish(&self, status: Status);
    /// Nobody is signed in to Orbiters (known so: not while who it is is still being found out).
    fn signed_out(&self) -> bool;
    /// Orbiters said no for the identity of `epoch` (the feature withdrawn, its credential refused): an answer, not "no answer".
    fn refused(&self, epoch: u64) -> bool;
    /// The member of `epoch`, as a digest of their key (nothing that names them).
    fn member(&self, epoch: u64) -> Option<String>;
}

/// The time, for tests.
pub trait Clock: Send + Sync {
    /// Unix milliseconds.
    fn now(&self) -> i64;
    /// The monotonic clock's.
    fn mono(&self) -> i64;
}

struct Real(Instant);

impl Clock for Real {
    fn now(&self) -> i64 {
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
    }
    fn mono(&self) -> i64 {
        self.0.elapsed().as_millis() as i64
    }
}

/// What the manager stands on: the real ones, or a test's.
pub struct Parts {
    pub app: Arc<dyn App>,
    pub starts: Arc<dyn Starts>,
    pub clock: Arc<dyn Clock>,
    pub keys: Arc<dyn Fn(Environment) -> Keys + Send + Sync>,
    pub store: Arc<dyn Fn(Environment) -> Store + Send + Sync>,
    pub platform: Option<Platform>,
    /// Installed and updated by itself for an account it is granted to (the app's); only at the person's Install otherwise.
    pub automatic: bool,
    pub keys_file: PathBuf,
    pub clients: Arc<Registrations>,
}

/// Why what Orbiters offered is not installed, in a sentence.
fn refused_said(refused: Refused) -> String {
    match refused {
        Refused::Signature => tr("What Orbiters offered is not signed as Orbiters signs the add-on, or was changed since: it is not installed."),
        Refused::Environment => tr("What Orbiters offered is for its other environment: it is not installed."),
        Refused::Platform => tr("What Orbiters offered is not made for this kind of computer: it is not installed."),
        Refused::Protocol => tr("What Orbiters offered does not fit this Orbiters - N4N0: it is not installed. A newer one of either may."),
        Refused::Downgrade => tr("What Orbiters offered is not newer than the one this computer already had: it is not installed."),
        Refused::NotAllowed => tr("What Orbiters offered is not allowed to run now: it is not installed."),
    }
    .into()
}

/// A sandboxed service's keys, made before its door first opens: any free port but the one the person's own app uses
/// ([`orbiters_addon::front_door::keys::FIRST_PORT`]), so that an agent of the person's never reaches the test's add-on.
fn sandbox_keys(file: &Path) {
    use orbiters_addon::front_door::keys::{Keys, FIRST_PORT};
    if !matches!(Keys::load(file), Ok(None)) {
        return;
    }
    let free = (0..20).find_map(|_| std::net::TcpListener::bind(("127.0.0.1", 0)).and_then(|l| l.local_addr()).ok().map(|a| a.port()).filter(|p| *p != FIRST_PORT));
    if let Some(port) = free {
        let _ = Keys { port, token: Keys::new_token() }.save(file);
    }
}

/// A package being fetched.
struct Getting {
    digest: String,
    /// Where to.
    staging: PathBuf,
    version: String,
    of: u64,
    got: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

/// The program running.
struct Now {
    /// Which start it is.
    id: u64,
    link: Arc<app::Link>,
    program: Box<dyn Ends>,
    /// What it says of itself, from its first words on.
    said: Arc<Mutex<Said>>,
}

impl Now {
    fn said(&self) -> Said {
        self.said.locked().clone()
    }

    /// It is there, and takes what clients ask.
    fn open(&self) -> bool {
        self.link.alive() && self.said.locked().open
    }
}

struct Inner {
    here: Option<Here>,
    store: Store,
    state: State,
    memory: Memory,
    /// The identity all of this is under.
    who: Option<u64>,
    /// When the route was asked last, and what came of it: whether it said no, or answered something that counts.
    asked: Option<Instant>,
    asking: bool,
    ask_now: bool,
    answered: bool,
    /// The person asked for it to be installed.
    wanted: bool,
    getting: Option<Getting>,
    install_failed: Option<String>,
    /// A fetch failed: not tried again by itself before then.
    fetch_again: Option<Instant>,
    /// `install_failed` says why the last offer was refused (until an answer refuses nothing).
    refused: bool,
    starting: bool,
    running: Option<Now>,
    /// Programs told to end that have not yet: the next one waits for them.
    ending: Arc<AtomicUsize>,
    /// Why the last start did not come to run.
    not: Option<Why>,
    /// When it ended by itself lately, and until when it is left alone.
    ended: Vec<Instant>,
    rest_until: Option<Instant>,
    /// Package folders that are not the installed one may be left (one taken off, or replaced, while its program still ended):
    /// removed as soon as nothing runs from them or is fetched.
    leftovers: bool,
    /// The other environment's store is not empty yet.
    elsewhere: bool,
    /// Orbiters' last yes to what is installed, as kept.
    granted: Option<Granted>,
    /// The member of the identity there is, by its epoch.
    member: Option<(u64, Option<String>)>,
    looked: Instant,
}

/// A program that was met: which start it is, the line to it, its end, what it says of itself.
type Met = (u64, app::Link, Box<dyn Ends>, Arc<Mutex<Said>>);

pub struct Manager {
    parts: Parts,
    door: Door,
    inner: Arc<Mutex<Inner>>,
    starts: AtomicU64,
    over: AtomicBool,
    me: Weak<Manager>,
    /// Shared wake signal so `addon-manager` drops `Arc<Manager>` while sleeping.
    signal: Arc<(Mutex<bool>, Condvar)>,
}

impl Manager {
    /// The real one, on a thread of its own for the life of the process.
    pub fn start(app: Arc<dyn App>) -> Arc<Self> {
        let keys = |environment: Environment| {
            Keys::of(match environment {
                Environment::Prod => orbiters_addon::package::PRODUCTION_KEYS,
                Environment::Dev => orbiters_addon::package::DEVELOPMENT_KEYS,
            })
        };
        let keys_file = orbiters_addon::front_door::keys::Keys::file();
        // A sandboxed service (`--hidden --sandbox`, a developer's test of the add-on) is not the person's app: it never edits
        // the agents' own configuration (`~/.claude.json`, Codex's `config.toml`, which are the person's), and its door is never
        // at the port the person's agents were given.
        let sandboxed = crate::children::sandboxed_service().is_some();
        if sandboxed {
            sandbox_keys(&keys_file);
        }
        let clients = if sandboxed { Registrations::new(Vec::new(), Box::new(|_, _| {})) } else { Registrations::real(Box::new(|_, _| {})) };
        let manager = Self::new(Parts {
            app,
            starts: Arc::new(run::Verified),
            clock: Arc::new(Real(Instant::now())),
            keys: Arc::new(keys),
            store: Arc::new(Store::of),
            platform: Platform::here(),
            automatic: true,
            keys_file,
            clients,
        });
        let weak = Arc::downgrade(&manager);
        let _ = std::thread::Builder::new().name("addon-manager".into()).spawn(move || loop {
            let (signal, wait) = {
                let Some(me) = weak.upgrade().filter(|me| !me.over.load(Ordering::Relaxed)) else { break };
                me.tick();
                (Arc::clone(&me.signal), me.wait_interval())
            };
            Self::sleep_until_wake(&signal, wait);
        });
        manager
    }

    /// Wakes the manager thread immediately (e.g. account/settings changed).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn wake(&self) {
        *self.signal.0.locked() = true;
        self.signal.1.notify_all();
    }

    fn sleep_until_wake(signal: &(Mutex<bool>, Condvar), wait: Duration) {
        #[cfg(target_os = "macos")]
        {
            let mut nudged = signal.0.locked();
            if !*nudged {
                nudged = signal.1.wait_timeout_locked(nudged, wait).0;
            }
            *nudged = false;
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = signal;
            std::thread::sleep(wait);
        }
    }

    fn wait_interval(&self) -> Duration {
        #[cfg(target_os = "macos")]
        {
            let auth = self.parts.app.authority();
            let inner = self.lock();
            let idle = inner.running.is_none()
                && !inner.starting
                && inner.getting.is_none()
                && !inner.asking
                && !inner.ask_now
                && inner.fetch_again.is_none()
                && inner.rest_until.is_none()
                && inner.ending.load(Ordering::Relaxed) == 0
                && !inner.wanted
                && inner.state.installed.is_none()
                && !(auth.enabled && auth.allowed && auth.epoch.is_some());
            if idle {
                return IDLE_LOOK_EVERY;
            }
        }
        LOOK_EVERY
    }

    pub fn new(parts: Parts) -> Arc<Self> {
        let environment = parts.app.environment();
        let inner = Arc::new(Mutex::new(Inner {
            here: None,
            store: (parts.store)(environment),
            state: State::default(),
            memory: Memory::default(),
            who: None,
            asked: None,
            asking: false,
            ask_now: false,
            answered: false,
            wanted: false,
            getting: None,
            install_failed: None,
            fetch_again: None,
            refused: false,
            starting: false,
            running: None,
            not: None,
            ended: Vec::new(),
            rest_until: None,
            ending: Arc::default(),
            leftovers: true,
            elsewhere: true,
            granted: None,
            member: None,
            looked: Instant::now(),
        }));
        let answering = Arc::downgrade(&inner);
        let who = Box::new(move || {
            let inner = answering.upgrade().ok_or(Closed::NotRunning)?;
            let inner = inner.locked();
            match &inner.running {
                Some(now) if now.open() => Ok(now.link.clone()),
                _ if inner.state.installed.is_some() => Err(Closed::NotRunning),
                _ => Err(Closed::NotInstalled),
            }
        });
        let door = Door::new(parts.keys_file.clone(), parts.clients.clone(), who);
        let manager = Arc::new_cyclic(|me: &Weak<Self>| Self { door, inner, starts: AtomicU64::new(0), over: AtomicBool::new(false), me: me.clone(), parts, signal: Arc::new((Mutex::new(false), Condvar::new())) });
        manager.load(&mut manager.lock(), environment);
        manager
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.locked()
    }

    /// What is kept for `environment`, read: nothing of another's is gone by.
    fn load(&self, inner: &mut Inner, environment: Environment) {
        inner.store = (self.parts.store)(environment);
        inner.here = self.parts.platform.map(|platform| Here { environment, platform, protocol: PROTOCOL, keys: (self.parts.keys)(environment) });
        (inner.state, inner.memory) = (State::default(), Memory::default());
        let Some(here) = inner.here.clone() else { return };
        match inner.store.read(&here.keys) {
            Kept::State(state) => {
                inner.state = state;
                self.happens(inner, &Event::Restart);
            }
            Kept::Lost(kept) => drop(self.happens(inner, &Event::StateLost { kept })),
        }
        inner.leftovers = !inner.store.tidy(&inner.state);
        inner.granted = inner.store.granted();
        if inner.state.installed.is_some() && inner.granted.is_none() {
            // (installed before the last yes was written down: from now)
            let granted = Granted { at: self.parts.clock.now(), member: None };
            inner.granted = inner.store.grant_seen(&granted).is_ok().then_some(granted);
        }
        inner.elsewhere = !self.purge_elsewhere(environment);
    }

    /// What the other environment has on this computer is taken off it: never kept for next time. Whether all of it is gone.
    fn purge_elsewhere(&self, environment: Environment) -> bool {
        [Environment::Dev, Environment::Prod].into_iter().filter(|e| *e != environment).all(|other| (self.parts.store)(other).purge())
    }

    /// What comes of `event`, kept before it is acted on. What cannot be kept is not gone by: nothing runs and nothing is installed.
    fn happens(&self, inner: &mut Inner, event: &Event) -> Outcome {
        let Some(here) = inner.here.clone() else { return Outcome::default() };
        let before = inner.state.clone();
        let out = step(&here, &mut inner.state, &mut inner.memory, event, self.parts.clock.now(), self.parts.clock.mono());
        if let Some(digest) = &out.install {
            return self.install(inner, before, digest, out.clone());
        }
        if inner.state != before && inner.store.keep(&inner.state).is_err() {
            inner.state = before;
            inner.memory = Memory::default();
            return Outcome::default();
        }
        out
    }

    /// The package `digest` was offered again after all of it was verified: its folder is put in its place, and then it is the
    /// installed one.
    fn install(&self, inner: &mut Inner, before: State, digest: &str, out: Outcome) -> Outcome {
        let manifest = inner.state.installed.as_ref().map(|i| i.manifest.clone()).unwrap_or_default();
        inner.wanted = false;
        let staged = inner.getting.take().map(|g| g.staging);
        let placed = staged.as_ref().is_some_and(|staged| inner.store.place(staged, digest, &manifest).is_ok());
        if !placed || inner.store.keep(&inner.state).is_err() {
            if let Some(staged) = staged {
                let _ = inner.store.discard(&staged);
            }
            let _ = inner.store.remove(digest);
            inner.state = before;
            inner.memory = Memory::default();
            inner.install_failed = Some(tr("It could not be put in its place on this computer.").into());
            return Outcome::default();
        }
        inner.install_failed = None;
        (inner.not, inner.rest_until) = (None, None);
        inner.ended.clear();
        // Installed on a yes (the server hands it to no one else).
        let granted = Granted { at: self.parts.clock.now(), member: inner.member.as_ref().and_then(|(_, m)| m.clone()) };
        inner.granted = inner.store.grant_seen(&granted).is_ok().then_some(granted);
        // The one before it ends: the new one starts in its place, and the old one's files go once it has.
        self.stop(inner);
        inner.leftovers = true;
        out
    }

    // ---- the program ----

    /// Ends the program, if it runs: told to, and ended when it does not.
    fn stop(&self, inner: &mut Inner) {
        let Some(mut now) = inner.running.take() else { return };
        now.link.quit();
        let (link, ending) = (now.link.clone(), inner.ending.clone());
        ending.fetch_add(1, Ordering::SeqCst);
        let waiting = std::thread::Builder::new().name("addon-end".into()).spawn(move || {
            let until = Instant::now() + END_WITHIN;
            while !now.program.ended() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(30));
            }
            now.program.end();
            now.link.ended();
            ending.fetch_sub(1, Ordering::SeqCst);
        });
        if waiting.is_err() {
            // (the program ends with its pipes)
            link.ended();
            inner.ending.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// Starts the installed program, on a thread of its own: its files are read again and held until it runs.
    fn begin(&self, inner: &mut Inner) {
        let (Some(here), Some(installed)) = (inner.here.clone(), inner.state.installed.clone()) else { return };
        let Some(manifest) = here.installed(&inner.state) else { return };
        inner.starting = true;
        let (me, who) = (self.me.clone(), inner.who);
        let started = std::thread::Builder::new().name("addon-start".into()).spawn(move || {
            if let Some(me) = me.upgrade() {
                me.begun(who, &installed.package_digest, &manifest);
            }
        });
        if started.is_err() {
            inner.starting = false;
        }
    }

    /// The start under way comes to an end: it runs, admitted under the lock the app's end takes, or it is ended before the start is
    /// said to be over (the app's end waits for that).
    fn begun(&self, who: Option<u64>, digest: &str, manifest: &Manifest) {
        let store = (self.parts.store)(manifest.environment);
        let met = self.meet(&store, digest, manifest);
        let mut inner = self.lock();
        match met {
            Err(why) => {
                inner.starting = false;
                self.ended_early(&mut inner, why);
            }
            Ok((id, link, mut program, said)) => {
                let still = inner.who == who && inner.state.installed.as_ref().is_some_and(|i| i.package_digest == digest) && !self.over.load(Ordering::SeqCst);
                if still && self.happens(&mut inner, &Event::Check).run && link.alive() {
                    inner.starting = false;
                    inner.not = None;
                    inner.running = Some(Now { id, link: Arc::new(link), program, said });
                } else {
                    // Not any more: taken back while it started.
                    drop(inner);
                    link.quit();
                    program.end();
                    link.ended();
                    self.lock().starting = false;
                }
            }
        }
    }

    fn meet(&self, store: &Store, digest: &str, manifest: &Manifest) -> Result<Met, Why> {
        let held = store.held(digest, manifest).ok_or(Why::Files)?;
        if !self.parts.starts.signed(&held.folder, manifest.mac.as_ref()) {
            return Err(Why::Files);
        }
        if self.over.load(Ordering::SeqCst) {
            return Err(Why::NotAllowed);
        }
        let Running { from, out, mut program } = self.parts.starts.start(&held).map_err(|e| Why::Ends { said: e.to_string() })?;
        let id = self.starts.fetch_add(1, Ordering::SeqCst) + 1;
        let secret = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
        let said: Arc<Mutex<Said>> = Arc::default();
        let hears = Arc::new(Hears { id, inner: Arc::downgrade(&self.inner), said: said.clone() });
        let met = app::meet(from, out, &secret, orbiters_core::app_version(), self.parts.app.session(), hears);
        // Its files are its own from here: what runs is what was read.
        drop(held);
        match met {
            Ok(link) => Ok((id, link, program, said)),
            Err(not) => {
                program.end();
                Err(match not {
                    app::NotMet::Protocol(..) => Why::Protocol,
                    app::NotMet::Silent => Why::Ends { said: tr("It did not answer.").into() },
                    app::NotMet::Stranger => Why::Files,
                })
            }
        }
    }

    /// It ended by itself, or would not start: left alone a while when that is all it does.
    fn ended_early(&self, inner: &mut Inner, why: Why) {
        inner.memory.running = false;
        let now = Instant::now();
        inner.ended.retain(|at| now.duration_since(*at) < ENDS_IN);
        inner.ended.push(now);
        let again = matches!(why, Why::Ends { .. }) && inner.ended.len() < ENDS_MOST;
        inner.rest_until = Some(now + if again { Duration::from_secs(1 << inner.ended.len()) } else { REST });
        inner.not = Some(why);
    }

    // ---- asking ----

    fn ask(&self, inner: &mut Inner) {
        let (Some(here), Some(who), false) = (&inner.here, inner.who, inner.asking) else { return };
        if here.keys.is_empty() {
            // Nothing an answer says could be believed: it is not asked. (`Part::None`: there is none for this app.)
            inner.ask_now = false;
            inner.answered = true;
            return;
        }
        let Some(account) = self.parts.app.account(who) else { return };
        (inner.asking, inner.ask_now, inner.asked) = (true, false, Some(Instant::now()));
        let (me, platform) = (self.me.clone(), here.platform);
        let started = std::thread::Builder::new().name("addon-ask".into()).spawn(move || {
            let answer = fetch::ask(&account, platform, PROTOCOL);
            if let Some(me) = me.upgrade() {
                me.answered(who, answer);
            }
        });
        if started.is_err() {
            inner.asking = false;
        }
    }

    fn answered(&self, who: u64, answer: Option<Answer>) {
        let mut inner = self.lock();
        inner.asking = false;
        // An answer to somebody who left is nobody's.
        if inner.who != Some(who) {
            return;
        }
        let no = matches!(answer, Some(Answer { status: 401 | 403 | 404, .. }));
        let body = answer.as_ref().filter(|a| a.status == 200).and_then(|a| a.body.clone());
        let good = inner.memory.good;
        let out = self.happens(&mut inner, &Event::Answer(answer));
        // What it offers and is not taken is said, with why: never installed, never run.
        let refused = body.as_ref().zip(inner.here.as_ref()).and_then(|(body, here)| here.refused(&inner.state, &inner.memory, body, self.parts.clock.now()));
        if let Some(refused) = refused {
            log_warn!("the VRChat bridge add-on offered is not installed: {refused:?}", refused = refused); // i18n: not shown (a log's line)
            (inner.install_failed, inner.refused) = (Some(refused_said(refused)), true);
        } else if body.is_some() && inner.refused {
            (inner.install_failed, inner.refused) = (None, false);
        }
        inner.answered = no || inner.memory.good != good;
        let offered = inner.memory.pending.as_ref().map(|p| p.package_digest.clone());
        if inner.getting.as_ref().is_some_and(|g| Some(&g.digest) != offered.as_ref()) {
            // What is being fetched is not what is offered any more.
            self.leave_off(&mut inner);
        }
        if !out.run && inner.running.is_some() {
            self.stop(&mut inner);
        }
        // Not this account's (the feature withdrawn, the release called off): what is installed is taken off this computer.
        if no && inner.state.installed.is_some() {
            log_info!("the VRChat bridge add-on is not this account's any more: it is taken off this computer");
            self.take_off(&mut inner);
        }
        if inner.wanted {
            if inner.memory.pending.is_some() {
                self.get(&mut inner);
            } else if inner.getting.is_none() {
                // What the person asked for is not there: asked for again, it is another press.
                inner.wanted = false;
                inner.install_failed = Some(if inner.answered { tr("It is not available to this account any more.") } else { tr("Orbiters did not answer.") }.into());
            }
        }
    }

    // ---- fetching ----

    fn leave_off(&self, inner: &mut Inner) {
        if let Some(getting) = inner.getting.take() {
            getting.cancel.store(true, Ordering::SeqCst);
            let _ = inner.store.discard(&getting.staging);
        }
    }

    /// Fetches the package offered, when there is one and it is not being fetched.
    fn get(&self, inner: &mut Inner) {
        let (Some(here), Some(who), None) = (inner.here.clone(), inner.who, &inner.getting) else { return };
        let (Some(pending), Some(manifest)) = (inner.memory.pending.clone(), here.pending(&inner.memory)) else { return };
        if pending.verified {
            return;
        }
        let Some(account) = self.parts.app.account(who) else { return };
        let (got, cancel) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        inner.install_failed = None;
        let staging = inner.store.staging(&pending.package_digest);
        inner.getting = Some(Getting { digest: pending.package_digest.clone(), staging: staging.clone(), version: manifest.version.clone(), of: manifest.files.iter().map(|f| f.size).sum(), got: got.clone(), cancel: cancel.clone() });
        let me = self.me.clone();
        let starts = self.parts.starts.clone();
        let started = std::thread::Builder::new().name("addon-fetch".into()).spawn(move || {
            let Some(store) = me.upgrade().map(|me| (me.parts.store)(manifest.environment)) else { return };
            let fetched = fetch_all(&store, &account, &staging, &manifest, &got, &cancel, starts.as_ref());
            match me.upgrade() {
                Some(me) => me.fetched(&pending.package_digest, &staging, fetched),
                None => drop(store.discard(&staging)),
            }
        });
        if started.is_err() {
            inner.getting = None;
        }
    }

    fn fetched(&self, digest: &str, staging: &Path, fetched: Result<(), NotFetched>) {
        let mut inner = self.lock();
        // Left off, or another is fetched by now: it is nothing.
        if inner.getting.as_ref().is_none_or(|g| g.staging != staging) {
            let _ = inner.store.discard(staging);
            return;
        }
        match fetched {
            // The server is asked once more: that answer is the last word.
            Ok(()) => {
                if self.happens(&mut inner, &Event::Verified(digest.into())).ask {
                    inner.ask_now = true;
                }
            }
            Err(not) => {
                inner.getting = None;
                inner.wanted = false;
                inner.fetch_again = (!matches!(not, NotFetched::Cancelled)).then(|| Instant::now() + FETCH_AGAIN);
                let _ = inner.store.discard(staging);
                inner.install_failed = match not {
                    NotFetched::Gone => {
                        inner.ask_now = true;
                        Some(tr("It is not available to this account any more.").into())
                    }
                    NotFetched::Failed => Some(tr("It could not be fetched, or what came was not it.").into()),
                    NotFetched::Unwritable => Some(tr("It could not be written on this computer.").into()),
                    NotFetched::Cancelled => None,
                };
            }
        }
    }

    // ---- looking ----

    /// One look: who is signed in, whether it may run, whether it does, and what the person sees of it.
    pub fn tick(&self) {
        if self.over.load(Ordering::SeqCst) {
            return;
        }
        let word = self.parts.app.authority();
        let environment = self.parts.app.environment();
        let (open, status) = {
            let mut inner = self.lock();
            let inner = &mut *inner;
            self.follow(inner, word, environment);
            self.entitled(inner, word);
            self.go_on(inner, word);
            (self.door_for(inner, word), self.status(inner, word))
        };
        self.door.keep(open);
        let mut status = status;
        self.door.status(&mut status);
        self.parts.app.publish(status);
    }

    /// Another identity, another environment, or a computer that slept: nothing from before counts.
    fn follow(&self, inner: &mut Inner, word: Authority, environment: Environment) {
        let slept = inner.looked.elapsed() > SLEPT;
        inner.looked = Instant::now();
        let moved = inner.here.as_ref().is_some_and(|h| h.environment != environment);
        if moved && inner.state.installed.is_some() {
            log_info!("Orbiters' environment changed: the VRChat bridge add-on is taken off this computer");
            self.take_off(inner);
        }
        if inner.who != word.epoch || moved {
            self.leave_off(inner);
            self.stop(inner);
            self.happens(inner, &Event::SignedOut);
            (inner.who, inner.asked, inner.answered, inner.wanted, inner.ask_now) = (word.epoch, None, false, false, false);
            (inner.install_failed, inner.not, inner.rest_until, inner.fetch_again) = (None, None, None, None);
            inner.ended.clear();
            if moved {
                self.load(inner, environment);
            }
        } else if slept {
            self.leave_off(inner);
            self.happens(inner, &Event::Sleep);
            inner.ask_now = true;
        }
    }

    /// Whether what is on this computer may stay (review #3): a sign-out, Orbiters' no, another account, or no yes for
    /// [`OFFLINE_KEEP`] takes it off at once; a server out of reach alone does not, before then.
    fn entitled(&self, inner: &mut Inner, word: Authority) {
        if inner.state.installed.is_none() && inner.getting.is_none() {
            return;
        }
        let now = self.parts.clock.now();
        let member = match (word.epoch, &inner.member) {
            (None, _) => None,
            (Some(epoch), Some((of, member))) if *of == epoch => member.clone(),
            (Some(epoch), _) => {
                let member = self.parts.app.member(epoch);
                inner.member = Some((epoch, member.clone()));
                member
            }
        };
        let was = inner.granted.as_ref().and_then(|g| g.member.clone());
        let installed = inner.state.installed.is_some();
        let gone = if self.parts.app.signed_out() {
            Some("nobody is signed in") // i18n: not shown (a log's reason)
        } else if word.epoch.is_some_and(|epoch| self.parts.app.refused(epoch)) {
            Some("Orbiters said it is not this account's") // i18n: not shown (a log's reason)
        } else if member.is_some() && was.is_some() && member != was {
            Some("another account is signed in") // i18n: not shown (a log's reason)
        } else if installed && !word.allowed && inner.granted.as_ref().is_none_or(|g| now.saturating_sub(g.at) > OFFLINE_KEEP.as_millis() as i64) {
            Some("Orbiters has not said yes for too long") // i18n: not shown (a log's reason)
        } else {
            None
        };
        if let Some(why) = gone {
            log_info!("the VRChat bridge add-on is taken off this computer: {why}", why = why); // i18n: not shown (a log's line)
            self.take_off(inner);
            return;
        }
        if word.allowed && installed {
            let fresh = inner.granted.as_ref().is_some_and(|g| g.member == member && g.at <= now && now - g.at < YES_KEPT_EVERY);
            if !fresh {
                let granted = Granted { at: now, member };
                if inner.store.grant_seen(&granted).is_ok() {
                    inner.granted = Some(granted);
                }
            }
        }
    }

    fn go_on(&self, inner: &mut Inner, word: Authority) {
        // The program ended by itself.
        let ended = inner.running.as_mut().is_some_and(|now| now.program.ended() || !now.link.alive());
        if ended {
            let why = Why::Ends { said: tr("It ended by itself.").into() };
            self.stop(inner);
            self.ended_early(inner, why);
        }
        let wants = word.allowed && word.enabled && inner.here.is_some();
        if inner.running.is_some() {
            // Turned off, not for this account, or not allowed any more.
            if !wants || !self.happens(inner, &Event::Check).run {
                self.stop(inner);
                inner.memory.running = false;
            }
        } else {
            self.happens(inner, &Event::Check);
        }
        if let Some(now) = &inner.running {
            now.link.word(word);
        }
        if wants && inner.state.installed.is_some() && inner.running.is_none() && !inner.starting && inner.ending.load(Ordering::SeqCst) == 0 && inner.rest_until.is_none_or(|t| Instant::now() >= t) {
            let out = self.happens(inner, &Event::Start);
            if out.run {
                self.begin(inner);
            } else {
                inner.memory.running = false;
                if out.ask {
                    inner.not = Some(self.why(inner));
                }
            }
        }
        // Granted to this account: what is offered is fetched without a press (a failure waits a while), the first one or an update.
        let offered = inner.memory.pending.as_ref().is_some_and(|p| !p.verified);
        if self.parts.automatic && word.allowed && offered && inner.getting.is_none() && inner.fetch_again.is_none_or(|t| Instant::now() >= t) {
            self.get(inner);
        }
        if self.due(inner, word, wants) {
            self.ask(inner);
        }
        // What was taken off or replaced is gone from this computer as soon as nothing of it runs (no copy is left behind for
        // an account it is no longer granted to).
        if inner.leftovers && inner.getting.is_none() && !inner.starting && inner.ending.load(Ordering::SeqCst) == 0 {
            inner.leftovers = !inner.store.tidy(&inner.state);
        }
        if inner.elsewhere && inner.ending.load(Ordering::SeqCst) == 0 {
            if let Some(here) = &inner.here {
                inner.elsewhere = !self.purge_elsewhere(here.environment);
            }
        }
    }

    /// Whether the manifest route is to be asked now: at the start and after a sign-in, as often as the policy says while it runs, and
    /// when something waits for the answer.
    fn due(&self, inner: &Inner, word: Authority, wants: bool) -> bool {
        if inner.asking || inner.who.is_none() {
            return false;
        }
        let installed = inner.state.installed.is_some();
        // Not granted: asked only while one is installed, which the answer takes off when it is not this account's.
        if !word.allowed && !installed {
            return false;
        }
        let Some(asked) = inner.asked else { return true };
        let since = asked.elapsed();
        let every = inner.state.policy.as_ref().map_or(ASK_AGAIN, |p| Duration::from_secs(p.value.recheck_after_seconds.clamp(30, 300)));
        if inner.running.is_some() {
            // Sooner than it has to be known, so that an answer is never too late for what runs.
            return since >= every.mul_f32(0.8) || inner.ask_now;
        }
        // One installed that is not granted any more (as far as the app knows) is asked of sooner: the answer takes it off.
        let waits = wants && installed || inner.getting.is_some() || !word.allowed && installed;
        let looks = (self.parts.automatic && word.allowed || installed) && since >= LOOK_AGAIN;
        inner.ask_now && since >= Duration::from_secs(1) || waits && since >= ASK_AGAIN || looks
    }

    /// Why what is installed may not run now.
    fn why(&self, inner: &Inner) -> Why {
        let Some(here) = &inner.here else { return Why::NotAllowed };
        let now = self.parts.clock.now();
        if orbiters_addon::package::decide::clock_of(&inner.state, now).is_none() {
            return Why::Clock;
        }
        if here.installed(&inner.state).is_none() {
            return Why::Protocol;
        }
        match &inner.state.policy {
            Some(policy) if policy.ended => Why::Over,
            _ if inner.memory.good.is_none() => Why::NotAnswered,
            _ if !here.allowed(&inner.state, now) => Why::NotAllowed,
            _ => Why::NotAnswered,
        }
    }

    fn door_for(&self, inner: &Inner, word: Authority) -> For {
        let open = inner.running.as_ref().is_some_and(Now::open);
        match (word.enabled, inner.state.installed.is_some()) {
            (true, _) if open && word.allowed => For::AddOn,
            // Those it was added to are told why it does not answer.
            (true, _) => For::Before,
            (false, _) => For::Nobody,
        }
    }

    fn status(&self, inner: &Inner, word: Authority) -> Status {
        let offered = inner.here.as_ref().and_then(|here| here.pending(&inner.memory));
        let part = match (&inner.getting, &inner.state.installed) {
            (Some(g), _) => Part::Getting { version: g.version.clone(), bytes: g.got.load(Ordering::Relaxed).min(g.of), of: g.of },
            (None, Some(_)) => {
                let version = inner.state.highest.as_ref().map(|h| h.version.clone()).unwrap_or_default();
                let run = match (&inner.running, &inner.not) {
                    (Some(_), _) => Run::Running,
                    _ if !word.enabled || !word.allowed => Run::Off,
                    (None, _) if inner.starting => Run::Starting,
                    (None, Some(why)) if !inner.asking || inner.asked.is_some_and(|a| a.elapsed() > Duration::from_secs(3)) => Run::Not { why: why.clone() },
                    _ => Run::Starting,
                };
                Part::Installed { version, run, update: offered.map(|m| m.version) }
            }
            (None, None) => match offered {
                Some(m) => Part::Offered { bytes: m.files.iter().map(|f| f.size).sum(), version: m.version },
                // (not for this account, it is not asked)
                None if inner.answered || inner.here.is_none() || !word.allowed => Part::None,
                None => Part::Unknown,
            },
        };
        let said = inner.running.as_ref().map(Now::said).unwrap_or_default();
        Status {
            part,
            install_failed: inner.install_failed.clone(),
            allowed: word.allowed,
            client: said.client,
            paused: said.paused,
            acting: said.acting,
            log: said.log,
            problem: said.problem,
            hotkey_taken: said.hotkey_taken,
            capabilities: said.capabilities,
            screen_recording: said.screen_recording,
            ..Default::default()
        }
    }

    /// Ends it and takes it off this computer: what is kept says nothing is installed, then its files go.
    fn take_off(&self, inner: &mut Inner) {
        inner.wanted = false;
        self.leave_off(inner);
        self.stop(inner);
        if let Some(installed) = inner.state.installed.take() {
            // What is kept says nothing is installed first: a start after this one finishes what is left (`load`'s tidy). Its files go
            // even when that cannot be written: nothing is kept for next time.
            if inner.store.keep(&inner.state).is_err() {
                inner.install_failed = Some(tr("It could not be taken off this computer.").into());
            }
            inner.memory = Memory::default();
            inner.not = None;
            // Its files may be in use a moment longer (a program's own file cannot be removed while it runs): what is left is
            // removed once it has ended.
            let _ = inner.store.remove(&installed.package_digest);
            inner.leftovers = true;
        }
        if inner.store.forget_grant().is_ok() {
            inner.granted = None;
        }
    }

    fn act(&self, command: Command) {
        match command {
            Command::Stop => self.door.keep(For::Nobody),
            Command::Client { client, change } => self.door.change(client, change),
            Command::CheckClients => {
                self.door.check();
                // Settings is looked at: what is offered is asked for again.
                let mut inner = self.lock();
                inner.ask_now |= inner.asked.is_some_and(|a| a.elapsed() > ASK_AGAIN);
            }
            Command::NewToken => self.door.new_token(),
            Command::ResetToken => self.door.reset(),
            Command::Install => {
                let mut inner = self.lock();
                inner.wanted = true;
                inner.install_failed = None;
                if inner.memory.pending.is_some() {
                    self.get(&mut inner);
                } else {
                    inner.ask_now = true;
                }
            }
            Command::CancelInstall => {
                let mut inner = self.lock();
                inner.wanted = false;
                self.leave_off(&mut inner);
                self.happens(&mut inner, &Event::Cancel);
                inner.ask_now = true;
            }
            Command::Uninstall => {
                let mut inner = self.lock();
                self.take_off(&mut inner);
                inner.ask_now = true;
            }
            Command::Pause | Command::Resume | Command::AllowScreenRecording | Command::Permission { .. } | Command::Answer { .. } => {}
        }
    }
}

impl Manages for Manager {
    fn command(&self, command: Command, word: Standing) {
        // What is the add-on's first, whether or not its door stays.
        let link = self.lock().running.as_ref().map(|now| now.link.clone());
        if let (Some(order), Some(link)) = (command.order(), link) {
            link.order(order, word);
        }
        self.act(command);
        self.tick();
        #[cfg(target_os = "macos")]
        self.wake();
    }

    /// Ends what runs, and waits (for [`SETTLE_WITHIN`] at most) for a start or an end under way to settle: no start is admitted
    /// once this began (`begun` looks under the same lock), and one under way ends its program itself.
    fn shutdown(&self) {
        self.over.store(true, Ordering::SeqCst);
        #[cfg(target_os = "macos")]
        self.wake();
        self.door.keep(For::Nobody);
        let until = Instant::now() + SETTLE_WITHIN;
        let running = {
            let mut inner = self.lock();
            self.leave_off(&mut inner);
            inner.running.take()
        };
        if let Some(mut now) = running {
            now.link.quit();
            let ends = Instant::now() + END_WITHIN;
            while !now.program.ended() && Instant::now() < ends {
                std::thread::sleep(Duration::from_millis(20));
            }
            now.program.end();
            now.link.ended();
        }
        loop {
            let settled = {
                let inner = self.lock();
                !inner.starting && inner.running.is_none() && inner.ending.load(Ordering::SeqCst) == 0
            };
            if settled || Instant::now() >= until {
                if !settled {
                    log_warn!("the add-on's start or end did not settle before the app's end: Windows ends it with the app"); // i18n: not shown (a log's line)
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Hears one program.
struct Hears {
    id: u64,
    inner: Weak<Mutex<Inner>>,
    said: Arc<Mutex<Said>>,
}

impl app::Hears for Hears {
    fn said(&self, said: Said) {
        *self.said.locked() = said;
    }
    /// (The next look finds it.)
    fn over(&self) {}
    fn stuck(&self) {
        let Some(inner) = self.inner.upgrade() else { return };
        let mut inner = inner.locked();
        if let Some(now) = inner.running.as_mut().filter(|now| now.id == self.id) {
            now.program.end();
        }
    }
}

/// Every file of the package, into its staging folder, and then all of it checked.
fn fetch_all(store: &Store, account: &Account, staging: &Path, manifest: &Manifest, got: &AtomicU64, cancel: &AtomicBool, starts: &dyn Starts) -> Result<(), NotFetched> {
    store.stage(staging).map_err(|_| NotFetched::Unwritable)?;
    for file in &manifest.files {
        let came = |n: u64| {
            got.fetch_add(n, Ordering::Relaxed);
            !cancel.load(Ordering::SeqCst)
        };
        let wait = |long: Duration| {
            let until = Instant::now() + long;
            while Instant::now() < until && !cancel.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        fetch::file(file, &store::fetched(staging, file), &|from| fetch::part(account, file, from), &came, &wait)?;
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(NotFetched::Cancelled);
    }
    let whole = store::unpack(staging, manifest) && starts.signed(staging, manifest.mac.as_ref());
    whole.then_some(()).ok_or(NotFetched::Failed)
}

#[cfg(test)]
#[path = "manager_tests.rs"]
mod tests;
