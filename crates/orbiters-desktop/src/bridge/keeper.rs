//! Who decides whether the bridge exists. A few times a second: who is signed in on the server this build talks to, whether
//! that server said yes for that account recently enough, and whether Settings has it on. All three, or nothing listens.
//! The answer lives in this process's memory only, and nothing in a settings file can stand in for it: a person editing a
//! file can turn it off, and can never turn it on for an account the server does not say has it.

use super::clients::{Change, Client, Registrations, Wanted};
use super::mcp::Server;
use super::person::Listener;
pub use crate::addon::front_door::keys::Keys;
use crate::addon::host::Standing;
use crate::addon::front_door::keys::FIRST_PORT;
pub use crate::addon::{ASK_EVERY, PROOF_LASTS};
use super::{Bridge, Command, Status};
use orbiters_core::features::Grant;
use orbiters_i18n::tr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};


/// What the keeper asks the world.
pub trait Flag: Send + Sync {
    /// Who is signed in, and on which server: anything that changes when either does. `None`: nobody, so no proof.
    fn identity(&self) -> Option<String>;
    /// Asks the server, for the identity at the time. May take long: it runs on a thread of its own.
    fn ask(&self) -> anyhow::Result<bool>;
    /// Settings has it on.
    fn enabled(&self) -> bool;
    /// The grant still stands, for whoever gave it (the app's own word, sooner than the next asking).
    fn still(&self) -> bool {
        true
    }
    /// Stop: Settings has it off from now on.
    fn turn_off(&self);
}

struct Open {
    server: Server,
    /// Held for as long as it listens; dropped, the person is no longer heard, and nothing is left to hear them for.
    _listener: Listener,
    hotkey_taken: bool,
    token: String,
}

struct Inner {
    identity: Option<String>,
    grant: Grant,
    open: Option<Open>,
    problem: Option<String>,
    /// The last try to open found the keys' file unreadable.
    keys_unreadable: bool,
}

/// Follows the three conditions.
pub struct Keeper {
    pub bridge: Arc<Bridge>,
    flag: Arc<dyn Flag>,
    keys_file: PathBuf,
    inner: Mutex<Inner>,
    /// Asking takes a thread: one at a time.
    asking: AtomicBool,
    /// Bumped with every identity change: an answer for an older one is dropped.
    generation: AtomicU64,
    published: Box<dyn Fn(Status) + Send + Sync>,
    /// How to hear the person: Raw Input for real, nothing in tests (`None` from it fails closed).
    hear: Hear,
    /// The agents the bridge can be added to: the real ones in the service, none in the lab and in tests.
    pub(crate) registrations: OnceLock<Arc<Registrations>>,
    /// The bridge just opened, or its token changed: what the agents have is looked at, and fixed.
    repair_due: AtomicBool,
    /// Held around every first creation or change of the keys' file: the listener's start and an agent's registration never
    /// make two different tokens at once.
    keys_lock: Mutex<()>,
}

/// How to hear the person: `None` when that cannot be done.
type Hear = Box<dyn Fn(&Arc<Bridge>) -> Option<Listener> + Send + Sync>;

impl Keeper {
    pub fn new(
        bridge: Arc<Bridge>,
        flag: Arc<dyn Flag>,
        keys_file: PathBuf,
        refresh: Duration,
        lifetime: Duration,
        published: Box<dyn Fn(Status) + Send + Sync>,
        hear: Hear,
    ) -> Arc<Self> {
        Arc::new(Self {
            bridge,
            flag,
            keys_file,
            inner: Mutex::new(Inner { identity: None, grant: Grant::new(refresh, lifetime), open: None, problem: None, keys_unreadable: false }),
            asking: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            published,
            hear,
            registrations: OnceLock::new(),
            repair_due: AtomicBool::new(false),
            keys_lock: Mutex::new(()),
        })
    }

    /// The real one: the file in the settings folder, and Raw Input.
    pub fn for_service(bridge: Arc<Bridge>, flag: Arc<dyn Flag>, published: Box<dyn Fn(Status) + Send + Sync>) -> Arc<Self> {
        let keeper = Self::new(bridge.clone(), flag, Keys::file(), ASK_EVERY, PROOF_LASTS, published, Box::new(super::hear_person));
        let _ = keeper.registrations.set(Registrations::real(Box::new(move |ok, line| bridge.log(ok, line))));
        keeper
    }

    /// What an agent's entry should say now: the open listener's own port and token, else the saved keys; none while they
    /// cannot be read (an entry is never given a token nothing listens with).
    fn wanted(&self) -> Option<Wanted> {
        let open = self.inner.lock().unwrap().open.as_ref().map(|o| (o.server.port(), o.token.clone()));
        let (port, token, listening) = match open {
            Some((port, token)) => (port, token, true),
            None => {
                let keys = {
                    let _one = self.keys_lock.lock().unwrap();
                    Keys::load_or_create(&self.keys_file).ok()?
                };
                (keys.port, keys.token, false)
            }
        };
        Some(Wanted { address: crate::addon::front_door::address_of(port), token, listening })
    }

    fn clients(&self, act: impl FnOnce(&Arc<Registrations>, Wanted)) {
        if let (Some(registrations), Some(wanted)) = (self.registrations.get(), self.wanted()) {
            act(registrations, wanted);
        }
    }

    /// Runs on a thread of its own for the life of the process.
    pub fn start(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("bridge-keeper".into()).spawn(move || loop {
            let Some(keeper) = weak.upgrade() else { break };
            keeper.tick();
            drop(keeper);
            std::thread::sleep(Duration::from_millis(250));
        });
    }

    /// One look at the three conditions, and acting on what they say, then what Settings shows, a few times a second.
    pub fn tick(self: &Arc<Self>) {
        let now = Instant::now();
        let identity = self.flag.identity();
        let ask = {
            let mut inner = self.inner.lock().unwrap();
            if inner.identity != identity {
                inner.identity = identity.clone();
                inner.grant.forget();
                self.generation.fetch_add(1, Ordering::Relaxed);
                self.close(&mut inner, tr("The Orbiters account or server changed: the bridge closed."), false);
            }
            identity.is_some() && inner.grant.due(now) && !self.asking.swap(true, Ordering::Relaxed)
        };
        if ask {
            let keeper = self.clone();
            let generation = self.generation.load(Ordering::Relaxed);
            let spawned = std::thread::Builder::new().name("bridge-flag".into()).spawn(move || {
                let answer = keeper.flag.ask();
                if keeper.generation.load(Ordering::Relaxed) == generation {
                    keeper.inner.lock().unwrap().grant.answered(&answer, Instant::now());
                }
                keeper.asking.store(false, Ordering::Relaxed);
                keeper.tick();
            });
            if spawned.is_err() {
                self.asking.store(false, Ordering::Relaxed);
            }
        }
        let mut inner = self.inner.lock().unwrap();
        let allowed = identity.is_some() && inner.grant.allowed(now) && self.flag.still();
        let wanted = allowed && self.flag.enabled();
        if wanted && inner.open.is_none() {
            self.open(&mut inner);
        } else if !wanted && inner.open.is_some() {
            // Turned off in Settings is the person's; Orbiters' grant lapsing is not.
            let why = if allowed { tr("The bridge was turned off.") } else { tr("Orbiters no longer says this account has the bridge: it closed.") };
            self.close(&mut inner, why, allowed);
        } else if !wanted {
            inner.problem = None;
        }
        drop(inner);
        if self.repair_due.swap(false, Ordering::Relaxed) {
            self.clients(|clients, wanted| clients.repair(wanted));
        }
        self.publish();
    }

    fn open(&self, inner: &mut Inner) {
        let loaded = {
            let _one = self.keys_lock.lock().unwrap();
            Keys::load_or_create(&self.keys_file)
        };
        let mut keys = match loaded {
            Ok(keys) => {
                inner.keys_unreadable = false;
                keys
            }
            Err(e) => {
                // Tried again at the next look (the computer unlocked, the file written whole); Settings offers a reset.
                inner.keys_unreadable = true;
                inner.problem = Some(tr!("The bridge's keys could not be read ({error}), so it stays closed until they can be, or until you reset the token.", error = e));
                return;
            }
        };
        let Some(listener) = (self.hear)(&self.bridge) else {
            inner.problem = Some(tr("Windows would not let the bridge hear the keyboard and mouse, so it stays closed: an agent that cannot tell the person is here may not run.").into());
            return;
        };
        if let Err(e) = self.bridge.start_guard() {
            inner.problem = Some(tr!("{error}, so the bridge stays closed: input could stay down if the app crashed.", error = e));
            return;
        }
        self.bridge.tell_guard_target();
        // Something else has that port: another, kept for next time before any agent is told of it. One that could not be
        // kept is given to nobody: the next start would not have it.
        let server = match Server::start(self.bridge.clone(), keys.port, keys.token.clone()) {
            Ok(server) => Ok(server),
            Err(_) => Server::start(self.bridge.clone(), 0, keys.token.clone()).map_err(|e| tr!("The bridge could not listen: {error}", error = e)).and_then(|server| {
                keys.port = server.port();
                keys.save(&self.keys_file).map_err(|e| tr!("The bridge's address could not be kept ({error}), so it stays closed until it can be.", error = e))?;
                Ok(server)
            }),
        };
        match server {
            Ok(server) => {
                let hotkey_taken = listener.hotkey_taken;
                inner.open = Some(Open { server, _listener: listener, hotkey_taken, token: keys.token });
                inner.problem = None;
                self.bridge.log(true, tr!("Listening on 127.0.0.1:{port}.", port = keys.port));
                // Whatever moved since an agent was told, it is told now.
                self.repair_due.store(true, Ordering::Relaxed);
            }
            Err(problem) => {
                self.bridge.stop_guard();
                inner.problem = Some(problem);
            }
        }
    }

    /// Everything of it goes: input released, what runs ended, the port closed, the person no longer listened to. Only the
    /// person's own Stop (`by_person`) makes the main VRChat theirs (BRIDGE-5).
    fn close(&self, inner: &mut Inner, why: &str, by_person: bool) {
        if inner.open.is_none() && by_person {
            // Closed already (Orbiters' grant lapsed, say), the bridge kept its VRChat: the person's Stop makes it theirs all
            // the same (verify-n4n0 4).
            self.bridge.take_over(why);
            return;
        }
        if let Some(open) = inner.open.take() {
            if by_person {
                self.bridge.take_over(why);
            } else {
                self.bridge.wind_down(why);
            }
            drop(open);
            self.bridge.stop_guard();
        }
    }

    /// What Settings asked, under the app's word `word`.
    pub fn command(self: &Arc<Self>, command: Command, word: Standing) {
        match command {
            Command::Stop => {
                self.flag.turn_off();
                let mut inner = self.inner.lock().unwrap();
                self.close(&mut inner, tr("Stopped from Settings: control is back with the person."), true);
                drop(inner);
                // Whatever paused it is over with it: the next time it is on, it starts clean.
                self.bridge.stand(word);
            }
            // The app's own, which it does itself and never hands on.
            Command::Permission { .. } | Command::Answer { .. } => {}
            Command::Pause | Command::Resume => self.bridge.told(word),
            Command::NewToken => {
                // Only a token that was kept replaces the old one.
                let renewed = Keys::load(&self.keys_file).map(|keys| keys.unwrap_or(Keys { port: FIRST_PORT, token: String::new() })).and_then(|mut keys| {
                    keys.token = Keys::new_token();
                    keys.save(&self.keys_file)
                });
                if let Err(e) = renewed {
                    self.bridge.log(false, tr!("The bridge's keys could not be read ({error}), so it stays closed until they can be.", error = e));
                    return;
                }
                let mut inner = self.inner.lock().unwrap();
                if inner.open.is_some() {
                    self.close(&mut inner, tr("A new token: the agents it was added to are updated, others have to be given it again."), false);
                }
                // Also while closed: nothing else would ever tell them.
                self.repair_due.store(true, Ordering::Relaxed);
            }
            Command::ResetToken => {
                // Only while closed: an open listener's keys were read, and New token is the way there.
                if self.inner.lock().unwrap().open.is_some() {
                    return self.tick();
                }
                let reset = {
                    let _one = self.keys_lock.lock().unwrap();
                    Keys::reset(&self.keys_file)
                };
                match reset {
                    Ok((_, aside)) => {
                        let kept = aside.map(|a| a.display().to_string()).unwrap_or_default();
                        self.bridge.log(true, tr!("A new token: the bridge's unreadable keys were kept aside ({path}); the agents it was added to are updated.", path = kept));
                        self.inner.lock().unwrap().keys_unreadable = false;
                        self.repair_due.store(true, Ordering::Relaxed);
                    }
                    Err(e) => self.bridge.log(false, tr!("The bridge's keys could not be reset: {error}", error = e)),
                }
            }
            Command::Client { client, change } => self.change_client(client, change),
            Command::CheckClients => self.clients(|clients, wanted| clients.check(wanted)),
            // Asked by this process, the one whose screenshots need it (macOS judges the process that captures).
            Command::AllowScreenRecording => super::mac::ask_screen_recording(),
        }
        self.tick();
    }

    fn change_client(&self, client: Client, change: Change) {
        self.clients(|clients, wanted| clients.change(client, change, wanted));
    }

    /// Ends it all when the app quits.
    pub fn shutdown(&self) {
        let mut inner = self.inner.lock().unwrap();
        self.close(&mut inner, tr("The app is closing."), true);
    }

    /// The address clients use, when open.
    pub fn port(&self) -> Option<u16> {
        self.inner.lock().unwrap().open.as_ref().map(|o| o.server.port())
    }

    fn publish(&self) {
        let mut status = Status::default();
        {
            let inner = self.inner.lock().unwrap();
            status.allowed = inner.identity.is_some() && inner.grant.allowed(Instant::now());
            status.problem = inner.problem.clone();
            status.keys_unreadable = inner.keys_unreadable && inner.open.is_none();
            if let Some(open) = inner.open.as_ref() {
                status.listening = true;
                status.address = Some(crate::addon::front_door::address_of(open.server.port()));
                status.token = Some(open.token.clone());
                status.hotkey_taken = open.hotkey_taken;
            }
        }
        if status.allowed {
            self.bridge.status_into(&mut status);
            status.screen_recording = super::mac::screen_recording();
            if let Some(registrations) = self.registrations.get() {
                status.clients = registrations.statuses();
            }
        }
        (self.published)(status);
    }
}
