//! What opens and closes the bridge, as the app's word says ([`Authority`]: who is signed in to Orbiters, what its server says of
//! that account, Settings' switch). Open, it hears the person and its guard runs; closed, nothing is asked of it and nothing of it is
//! down. A word that says nothing of the bridge closes it: the app is the one that decides, at each thing it does as well.

use super::person::Listener;
use super::Bridge;
use orbiters_addon::host::{Authority, Standing};
use orbiters_addon::front_door::behind;
use orbiters_addon::shown::{Order, Said};
use orbiters_addon::wire::addon::Serves;
use orbiters_addon::wire::McpAsk;
use orbiters_i18n::tr;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant};

/// How often the games, and what is down, are looked at.
const TICK: Duration = Duration::from_millis(100);
/// How often what Settings shows is looked at, and a try to open made again.
const LOOK: Duration = Duration::from_millis(250);

/// How to hear the person: Raw Input for real, nothing in tests (`None` from it fails closed).
pub type Hear = Box<dyn Fn(&Arc<Bridge>) -> Option<Listener> + Send + Sync>;

struct Open {
    /// Held for as long as it is open; dropped, the person is no longer heard, and nothing is left to hear them for.
    _listener: Listener,
    hotkey_taken: bool,
}

struct Inner {
    /// The identity it was open for last.
    epoch: Option<u64>,
    open: Option<Open>,
    problem: Option<String>,
    said: Option<Said>,
}

pub struct Keeper {
    pub bridge: Arc<Bridge>,
    /// The latest of the app's words.
    word: Mutex<Authority>,
    inner: Mutex<Inner>,
    /// A client's calls are done: set before anything is, unset before what runs is ended.
    open: AtomicBool,
    over: AtomicBool,
    /// The number of the app's word at the person's last Stop: an earlier one, on its way since, opens nothing.
    stopped: AtomicU64,
    hear: Hear,
    say: Box<dyn Fn(Said) + Send + Sync>,
    looks: OnceLock<Thread>,
}

impl Keeper {
    pub fn new(bridge: Arc<Bridge>, word: Authority, hear: Hear, say: Box<dyn Fn(Said) + Send + Sync>) -> Arc<Self> {
        Arc::new(Self {
            bridge,
            word: Mutex::new(word),
            inner: Mutex::new(Inner { epoch: None, open: None, problem: None, said: None }),
            open: AtomicBool::new(false),
            over: AtomicBool::new(false),
            stopped: AtomicU64::new(0),
            hear,
            say,
            looks: OnceLock::new(),
        })
    }

    /// Looks on a thread of its own, for as long as it is there.
    pub fn start(self: &Arc<Self>) -> std::io::Result<()> {
        let weak = Arc::downgrade(self);
        let looks = std::thread::Builder::new().name("bridge-keeper".into()).spawn(move || {
            let mut looked: Option<Instant> = None;
            let mut seen = None;
            loop {
                let Some(keeper) = weak.upgrade() else { break };
                if keeper.over.load(Ordering::SeqCst) {
                    break;
                }
                let word = keeper.word.lock().unwrap().revision;
                if seen != Some(word) || looked.is_none_or(|t| t.elapsed() >= LOOK) {
                    (seen, looked) = (Some(word), Some(Instant::now()));
                    keeper.look();
                }
                if keeper.open.load(Ordering::SeqCst) {
                    keeper.bridge.tick();
                }
                drop(keeper);
                std::thread::park_timeout(TICK);
            }
        })?;
        let _ = self.looks.set(looks.thread().clone());
        Ok(())
    }

    /// One look at the app's word, and acting on what it says, then what Settings shows.
    pub fn look(&self) {
        let word = *self.word.lock().unwrap();
        let mut inner = self.inner.lock().unwrap();
        // Taken over meanwhile: nothing opens any more.
        let over = self.over.load(Ordering::SeqCst);
        let allowed = word.epoch.is_some() && word.allowed && !over;
        if inner.epoch != word.epoch {
            inner.epoch = word.epoch;
            self.close(&mut inner, tr("The Orbiters account or server changed: the bridge closed."), false);
        }
        if allowed && word.enabled && word.revision >= self.stopped.load(Ordering::SeqCst) {
            // Paused or not, as the app says, before anything is asked of it.
            self.bridge.follow(word.standing());
            if inner.open.is_none() {
                self.open(&mut inner);
            }
        } else {
            if inner.open.is_some() {
                // Turned off in Settings is the person's; Orbiters' grant lapsing is not.
                let why = if allowed { tr("The bridge was turned off.") } else { tr("Orbiters no longer says this account has the bridge: it closed.") };
                self.close(&mut inner, why, allowed);
            }
            inner.problem = None;
        }
        let said = self.said(&inner);
        if inner.said.as_ref() != Some(&said) {
            inner.said = Some(said.clone());
            (self.say)(said);
        }
    }

    fn open(&self, inner: &mut Inner) {
        let Some(listener) = (self.hear)(&self.bridge) else {
            inner.problem = Some(tr("Windows would not let the bridge hear the keyboard and mouse, so it stays closed: an agent that cannot tell the person is here may not run.").into());
            return;
        };
        if let Err(e) = self.bridge.start_guard() {
            inner.problem = Some(tr!("{error}, so the bridge stays closed: input could stay down if the app crashed.", error = e));
            return;
        }
        self.bridge.tell_guard_target();
        let hotkey_taken = listener.hotkey_taken;
        inner.open = Some(Open { _listener: listener, hotkey_taken });
        inner.problem = None;
        self.open.store(true, Ordering::SeqCst);
    }

    /// Everything of it goes: input released, what runs ended, the person no longer listened to. Only the person's own Stop
    /// (`by_person`) makes the main VRChat theirs (BRIDGE-5).
    fn close(&self, inner: &mut Inner, why: &str, by_person: bool) {
        // Before what runs is ended: what begins after this is refused, what began before ends with the rest.
        self.open.store(false, Ordering::SeqCst);
        let open = inner.open.take();
        if by_person {
            // Closed already (Orbiters' grant lapsed, say), the bridge kept its VRChat: the person's Stop makes it theirs all the
            // same (verify-n4n0 4).
            self.bridge.take_over(why);
        } else if open.is_some() {
            self.bridge.wind_down(why);
        }
        if open.is_some() {
            drop(open);
            self.bridge.stop_guard();
        }
    }

    fn said(&self, inner: &Inner) -> Said {
        let mut said = Said { open: inner.open.is_some(), problem: inner.problem.clone(), ..Default::default() };
        if let Some(open) = &inner.open {
            said.hotkey_taken = open.hotkey_taken;
        }
        self.bridge.said_into(&mut said);
        said.screen_recording = super::mac::screen_recording();
        said
    }

    fn wake(&self) {
        if let Some(looks) = self.looks.get() {
            looks.unpark();
        }
    }

    /// A client's calls are done.
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }
}

impl Serves for Keeper {
    /// What Settings asked, under the app's word `word`.
    fn order(&self, order: Order, word: Standing) {
        match order {
            Order::Stop => {
                self.stopped.fetch_max(word.revision, Ordering::SeqCst);
                self.close(&mut self.inner.lock().unwrap(), tr("Stopped from Settings: control is back with the person."), true);
                // Whatever paused it is over with it: the next time it is on, it starts clean.
                self.bridge.stand(word);
            }
            Order::Pause | Order::Resume => self.bridge.told(word),
            // Asked by this program, the one whose screenshots need it (macOS judges the process that captures).
            Order::AllowScreenRecording => super::mac::ask_screen_recording(),
        }
        self.wake();
    }

    fn mcp(&self, ask: McpAsk, gone: Arc<AtomicBool>) -> Value {
        // Begun first, looked at then: a close between the two ends it.
        match ask {
            McpAsk::Call { name, arguments } => self.bridge.call_if(&name, &arguments, gone, || self.is_open()),
            ask => behind::answer(&*self.bridge, ask, gone),
        }
    }

    /// Never waits (it is what reads the app's answers): acted on by the looks.
    fn word(&self, word: Authority) {
        {
            let mut last = self.word.lock().unwrap();
            if word.revision >= last.revision {
                *last = word;
            }
        }
        self.wake();
    }

    fn over(&self) {
        self.over.store(true, Ordering::SeqCst);
        self.close(&mut self.inner.lock().unwrap(), tr("The app is closing."), true);
        self.wake();
    }
}
