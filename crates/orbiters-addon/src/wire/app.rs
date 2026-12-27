//! The app's end: the session of the add-on's that a connection is ([`Link`]), what it asks answered by its host, and what the
//! person and their clients ask of it.

use super::{answer, frame, read, FromAddOn, FromApp, McpAsk, FIRST_WORDS, PROTOCOL};
use crate::front_door::same_token;
use crate::host::*;
use crate::shown::{Order, Said};
use crate::AddOn;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long an order may take before the add-on is held to be stuck: what brings up what it has down takes less.
pub const ORDER_WITHIN: Duration = Duration::from_secs(4);
/// How long anything else a client asks may take that is no tool's call.
const ANSWER_WITHIN: Duration = Duration::from_secs(20);
/// Asks under way at once: more is an add-on gone wrong.
const ASKS: usize = 64;
/// How much may wait for it to read it (bytes): more is an add-on that reads nothing.
const WAITS: usize = 64 << 20;

/// Why a program is not spoken to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotMet {
    /// It said nothing in time, or ended.
    Silent,
    /// It speaks protocols `min` to `max`, and not this app's.
    Protocol(u32, u32),
    /// It did not say what it was given.
    Stranger,
}

/// Who hears what the add-on says.
pub trait Hears: Send + Sync + 'static {
    fn said(&self, said: Said);
    /// The connection ended, once: nothing of it goes on, and its session is over.
    fn over(&self);
    /// It did not do what the person asked in time: it has to be ended.
    fn stuck(&self);
}

struct Line {
    /// What is said, in order, written by a thread of its own: nobody here ever waits for a program that does not read.
    out: Mutex<Sender<Vec<u8>>>,
    /// Of it, what is not written yet.
    waits: Arc<AtomicUsize>,
    /// It reads nothing.
    deaf: AtomicBool,
    host: Arc<dyn Host>,
    hears: Arc<dyn Hears>,
    next: AtomicU64,
    orders: Mutex<HashMap<u64, Sender<()>>>,
    asked: Mutex<HashMap<u64, Sender<Value>>>,
    /// The latest word told.
    told: Mutex<u64>,
    asks: AtomicUsize,
    gone: AtomicBool,
}

impl Line {
    fn say(&self, message: &FromApp) -> bool {
        if !self.alive() {
            return false;
        }
        let Ok(frame) = frame(message) else { return false };
        if self.waits.fetch_add(frame.len(), Ordering::SeqCst) + frame.len() > WAITS {
            self.deaf.store(true, Ordering::SeqCst);
            return false;
        }
        self.out.lock().unwrap_or_else(|e| e.into_inner()).send(frame).is_ok()
    }

    fn alive(&self) -> bool {
        !self.gone.load(Ordering::SeqCst) && !self.deaf.load(Ordering::SeqCst)
    }

    fn over(&self) {
        if self.gone.swap(true, Ordering::SeqCst) {
            return;
        }
        self.host.end();
        self.orders.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.hears.over();
    }

    /// Reads what it says until it is gone, or says what it may not.
    fn listen(self: &Arc<Self>, mut from: Box<dyn Read + Send>) {
        let mut last = 0;
        while let Ok(Some(message)) = read::<FromAddOn>(&mut *from) {
            match message {
                FromAddOn::Hello { .. } => break,
                FromAddOn::Ask { id, word, ask } => {
                    // Its asks are numbered in the order it makes them.
                    if id <= last {
                        break;
                    }
                    last = id;
                    if self.asks.fetch_add(1, Ordering::SeqCst) >= ASKS {
                        self.asks.fetch_sub(1, Ordering::SeqCst);
                        self.say(&FromApp::Answer { id, answer: Err(Refusal::Failed("too many asks at once".into())) }); // i18n: not shown (the add-on reads it)
                        continue;
                    }
                    let line = self.clone();
                    let started = std::thread::Builder::new().name("addon-ask".into()).spawn(move || {
                        // A panic of the host's is that ask's alone.
                        let asked = std::panic::AssertUnwindSafe(|| answer(&*line.host, word, ask));
                        let answer = std::panic::catch_unwind(asked).unwrap_or_else(|_| Err(Refusal::Failed("the app failed".into()))); // i18n: not shown (the add-on reads it)
                        line.asks.fetch_sub(1, Ordering::SeqCst);
                        line.say(&FromApp::Answer { id, answer });
                    });
                    if started.is_err() {
                        self.asks.fetch_sub(1, Ordering::SeqCst);
                        self.say(&FromApp::Answer { id, answer: Err(Refusal::Closing) });
                    }
                }
                FromAddOn::Done { id } => drop(self.orders.lock().unwrap_or_else(|e| e.into_inner()).remove(&id)),
                FromAddOn::Mcp { id, answer } => {
                    if let Some(tell) = self.asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
                        let _ = tell.send(answer);
                    }
                }
                FromAddOn::Said { said } => self.hears.said(said),
            }
        }
        self.over();
    }
}

/// The add-on the app started, met and spoken to. Dropped, it is told to quit.
pub struct Link {
    line: Arc<Line>,
    /// Its own version, as it says.
    pub version: String,
    /// [`ORDER_WITHIN`], but for a test.
    pub(super) order_within: Duration,
}

/// Meets the program at the other end of these pipes: it is asked for the secret and the protocol before it is listened to.
pub fn meet(mut from: Box<dyn Read + Send>, mut out: Box<dyn Write + Send>, secret: &str, app: &str, host: Arc<dyn Host>, hears: Arc<dyn Hears>) -> Result<Link, NotMet> {
    let word = host.authority();
    let language = orbiters_i18n::language().tag().to_string();
    let (give, written) = channel::<Vec<u8>>();
    let waits: Arc<AtomicUsize> = Arc::default();
    let left = waits.clone();
    let writing = std::thread::Builder::new().name("addon-say".into()).spawn(move || {
        // Ends with what says, or with the program.
        for frame in written {
            if out.write_all(&frame).and_then(|()| out.flush()).is_err() {
                break;
            }
            left.fetch_sub(frame.len(), Ordering::SeqCst);
        }
    });
    let line = Arc::new(Line {
        out: Mutex::new(give),
        waits,
        deaf: AtomicBool::new(false),
        host,
        hears,
        next: AtomicU64::new(0),
        orders: Mutex::default(),
        asked: Mutex::default(),
        told: Mutex::new(word.revision),
        asks: AtomicUsize::new(0),
        gone: AtomicBool::new(false),
    });
    let said = writing.is_ok() && line.say(&FromApp::Welcome { protocol: PROTOCOL, secret: secret.into(), app: app.into(), language, word });
    let (tell, told) = channel();
    let (listening, expected) = (line.clone(), secret.to_string());
    let started = std::thread::Builder::new().name("addon-listen".into()).spawn(move || {
        let met = match read::<FromAddOn>(&mut *from) {
            Ok(Some(FromAddOn::Hello { min, max, secret, version })) => {
                if !same_token(&secret, &expected) {
                    Err(NotMet::Stranger)
                } else if !(min..=max).contains(&PROTOCOL) {
                    Err(NotMet::Protocol(min, max))
                } else {
                    Ok(version)
                }
            }
            _ => Err(NotMet::Silent),
        };
        let goes_on = met.is_ok();
        // One that was not met in time is not listened to either.
        if tell.send(met).is_ok() && goes_on {
            listening.listen(from);
        }
    });
    let met = if said && started.is_ok() { told.recv_timeout(FIRST_WORDS).unwrap_or(Err(NotMet::Silent)) } else { Err(NotMet::Silent) };
    match met {
        Ok(version) => Ok(Link { line, version, order_within: ORDER_WITHIN }),
        Err(not) => {
            // Its session was never used, and is over.
            line.host.end();
            Err(not)
        }
    }
}

impl Link {
    pub fn alive(&self) -> bool {
        self.line.alive()
    }

    /// The app's word now, when it has not been told.
    pub fn word(&self, word: Authority) {
        let mut told = self.line.told.lock().unwrap_or_else(|e| e.into_inner());
        if word.revision > *told {
            *told = word.revision;
            self.line.say(&FromApp::Word { word });
        }
    }

    pub fn language(&self, tag: &str) {
        self.line.say(&FromApp::Language { tag: tag.into() });
    }

    /// What a client asked: the answer, `None` when there is none (it is gone, or took too long). A tool's call takes as long as it
    /// takes, and is told when `gone` says its client went away.
    pub fn mcp(&self, ask: McpAsk, gone: Option<&AtomicBool>) -> Option<Value> {
        let (tell, told) = channel();
        let id = self.line.next.fetch_add(1, Ordering::SeqCst) + 1;
        self.line.asked.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tell);
        let until = (!matches!(ask, McpAsk::Call { .. })).then(|| Instant::now() + ANSWER_WITHIN);
        // (gone since: nothing would end the wait)
        if !self.line.say(&FromApp::Mcp { id, ask }) || !self.alive() {
            self.line.asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            return None;
        }
        let mut said = false;
        loop {
            match told.recv_timeout(Duration::from_millis(100)) {
                Ok(answer) => return Some(answer),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if until.is_some_and(|until| Instant::now() >= until) {
                self.line.asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                return None;
            }
            if !said && gone.is_some_and(|gone| gone.load(Ordering::SeqCst)) {
                said = true;
                self.line.say(&FromApp::Gone { id });
            }
        }
    }

    /// Asks it to end.
    pub fn quit(&self) {
        self.line.say(&FromApp::Quit);
    }

    /// The program is gone, or is to be: nothing of it goes on from here.
    pub fn ended(&self) {
        self.line.over();
    }
}

impl AddOn for Link {
    fn order(&self, order: Order, word: Standing) {
        let (tell, told) = channel();
        let id = self.line.next.fetch_add(1, Ordering::SeqCst) + 1;
        self.line.orders.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tell);
        if !self.line.say(&FromApp::Order { id, order, word }) || !self.alive() {
            self.line.orders.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            return;
        }
        // Done, or gone: what is dropped says so. Neither in time: it is not going to.
        if let Err(RecvTimeoutError::Timeout) = told.recv_timeout(self.order_within) {
            self.line.orders.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            self.line.hears.stuck();
        }
    }

    fn shutdown(&self) {
        self.quit();
    }
}

impl Drop for Link {
    /// What nobody holds any more is over: its session with it.
    fn drop(&mut self) {
        self.quit();
        self.line.over();
    }
}
