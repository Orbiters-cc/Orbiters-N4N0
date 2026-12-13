//! The add-on's end: the host as it reaches it ([`Remote`]), what it is asked ([`Serves`]), and what it says of itself.

use super::{read, write, Ask, FromAddOn, FromApp, McpAsk, PROTOCOL};
use crate::host::*;
use crate::shown::{Order, Said};
use orbiters_core::settings::{Photo3dLength, PictureMode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// What the add-on does of what the app asks.
pub trait Serves: Send + Sync + 'static {
    /// What the person asked, under the app's word `word`: done when this returns.
    fn order(&self, order: Order, word: Standing);
    /// What a client asked; `gone` becomes true when it went away. Each on a thread of its own.
    fn mcp(&self, ask: McpAsk, gone: Arc<AtomicBool>) -> Value;
    /// The app's word changed.
    fn word(&self, _word: Authority) {}
    /// The app quits, or is gone: everything is let go, and nothing is asked of it any more.
    fn over(&self);
}

/// The first words of the app's.
#[derive(Clone, Debug)]
pub struct Welcome {
    pub app: String,
    pub language: String,
    pub word: Authority,
}

struct Line {
    out: Mutex<Box<dyn Write + Send>>,
    /// Given with the same lock the frame is written under: numbers go out in order.
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, Sender<Result<Value, Refusal>>>>,
    /// The latest of the app's words.
    word: AtomicU64,
    gone: AtomicBool,
}

impl Line {
    fn say(&self, message: &FromAddOn) -> bool {
        write(&mut **self.out.lock().unwrap_or_else(|e| e.into_inner()), message).is_ok()
    }

    fn heard(&self, revision: u64) {
        self.word.fetch_max(revision, Ordering::SeqCst);
    }

    fn over(&self) {
        self.gone.store(true, Ordering::SeqCst);
        // Nothing is said any more: the app reads the end of it.
        *self.out.lock().unwrap_or_else(|e| e.into_inner()) = Box::new(std::io::sink());
        // Whoever waits is answered: the app is gone.
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn ask(&self, ask: Ask) -> Result<Value, Refusal> {
        let (tell, told) = channel();
        {
            let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
            let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
            self.waiting.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tell);
            let message = FromAddOn::Ask { id, word: self.word.load(Ordering::SeqCst), ask };
            if self.gone.load(Ordering::SeqCst) || write(&mut **out, &message).is_err() {
                self.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                return Err(Refusal::Closing);
            }
        }
        // As long as it takes: the host bounds what it does. The app going away ends the wait.
        told.recv().unwrap_or(Err(Refusal::Closing))
    }
}

/// The host, over the wire.
pub struct Remote(Arc<Line>);

/// Says what the add-on says of itself.
pub struct Saying(Weak<Line>);

impl Saying {
    pub fn say(&self, said: Said) {
        if let Some(line) = self.0.upgrade() {
            line.say(&FromAddOn::Said { said });
        }
    }
}

/// Meets the app: reads its first words from `from`, answers them. The host, what is said of oneself, and what follows
/// ([`Met::serve`]).
pub struct Met {
    pub welcome: Welcome,
    from: Box<dyn Read + Send>,
    line: Arc<Line>,
}

pub fn meet(mut from: Box<dyn Read + Send>, mut out: Box<dyn Write + Send>, version: &str) -> anyhow::Result<Met> {
    let Some(FromApp::Welcome { protocol, secret, app, language, word }) = read::<FromApp>(&mut *from)? else { anyhow::bail!("the app did not say who it is") }; // i18n: not shown (a program's end)
    // Said whether or not it is spoken: the app is the one that says why it does not go on.
    write(&mut *out, &FromAddOn::Hello { min: PROTOCOL, max: PROTOCOL, secret, version: version.into() })?;
    anyhow::ensure!(protocol == PROTOCOL, "the app speaks protocol {protocol}, and this {PROTOCOL}"); // i18n: not shown (a program's end)
    let line = Arc::new(Line { out: Mutex::new(out), next: AtomicU64::new(0), waiting: Mutex::default(), word: AtomicU64::new(word.revision), gone: AtomicBool::new(false) });
    Ok(Met { welcome: Welcome { app, language, word }, from, line })
}

impl Met {
    pub fn host(&self) -> Arc<dyn Host> {
        Arc::new(Remote(self.line.clone()))
    }

    pub fn saying(&self) -> Saying {
        Saying(Arc::downgrade(&self.line))
    }

    /// Serves until the app is gone, or says so.
    pub fn serve(self, serves: Arc<dyn Serves>) {
        let Met { mut from, line, .. } = self;
        // Orders one after the other, on a thread of their own: one that waits for an answer of the host's is never in the way
        // of that answer.
        let (give, orders) = channel::<(u64, Order, Standing)>();
        let (to, doing) = (line.clone(), serves.clone());
        let orders = std::thread::Builder::new().name("addon-orders".into()).spawn(move || {
            while let Ok((id, order, word)) = orders.recv() {
                doing.order(order, word);
                to.say(&FromAddOn::Done { id });
            }
        });
        let gone: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>> = Arc::default();
        while let Ok(Some(message)) = read::<FromApp>(&mut *from) {
            match message {
                FromApp::Welcome { .. } => break,
                FromApp::Answer { id, answer } => {
                    if let Some(tell) = line.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
                        let _ = tell.send(answer);
                    }
                }
                FromApp::Word { word } => {
                    line.heard(word.revision);
                    serves.word(word);
                }
                FromApp::Order { id, order, word } => {
                    line.heard(word.revision);
                    let _ = give.send((id, order, word));
                }
                FromApp::Mcp { id, ask } => {
                    let flag = Arc::new(AtomicBool::new(false));
                    gone.lock().unwrap_or_else(|e| e.into_inner()).insert(id, flag.clone());
                    let (serves, to, over) = (serves.clone(), line.clone(), gone.clone());
                    let started = std::thread::Builder::new().name("addon-client".into()).spawn(move || {
                        // A panic is that call's, and is told as a failure by the app (an answer that is none).
                        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serves.mcp(ask, flag))).unwrap_or(Value::Null);
                        over.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                        to.say(&FromAddOn::Mcp { id, answer });
                    });
                    if started.is_err() {
                        line.say(&FromAddOn::Mcp { id, answer: Value::Null });
                    }
                }
                FromApp::Gone { id } => {
                    if let Some(flag) = gone.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
                        flag.store(true, Ordering::SeqCst);
                    }
                }
                FromApp::Language { tag } => {
                    if let Some(language) = orbiters_i18n::normalize(&tag) {
                        orbiters_i18n::set_language(language);
                    }
                }
                FromApp::Quit => break,
            }
        }
        // Whatever runs sees its client gone, whatever waits for the host is answered, and everything is let go.
        for flag in gone.lock().unwrap_or_else(|e| e.into_inner()).values() {
            flag.store(true, Ordering::SeqCst);
        }
        line.over();
        drop(give);
        if let Ok(orders) = orders {
            let _ = orders.join();
        }
        serves.over();
    }
}

impl Remote {
    fn get<T: DeserializeOwned>(&self, ask: Ask) -> Result<T, Refusal> {
        serde_json::from_value(self.0.ask(ask)?).map_err(|_| Refusal::Failed("the app answered something else".into())) // i18n: not shown (the add-on reads it)
    }

    /// What has no refusal: nothing, once the app is gone.
    fn or_none<T: DeserializeOwned + Default>(&self, ask: Ask) -> T {
        self.get(ask).unwrap_or_default()
    }
}

impl Host for Remote {
    fn authority(&self) -> Authority {
        let word: Authority = self.or_none(Ask::Authority);
        self.0.heard(word.revision);
        word
    }
    fn state(&self) -> State {
        self.or_none(Ask::State)
    }
    /// The connection is the session.
    fn end(&self) {}
    fn pause_pressed(&self) -> Standing {
        let word: Standing = self.or_none(Ask::PausePressed);
        self.0.heard(word.revision);
        word
    }
    fn worlds(&self, query: &WorldQuery, page: usize) -> Result<WorldPage, Refusal> {
        self.get(Ask::Worlds { query: query.clone(), page })
    }
    fn world_groups(&self) -> Result<Vec<(String, String)>, Refusal> {
        self.get(Ask::WorldGroups)
    }
    fn create_private_instance(&self, world: &str, region: &str) -> Result<Made, Refusal> {
        self.get(Ask::CreatePrivateInstance { world: world.into(), region: region.into() })
    }
    fn reserve_start(&self, own: Option<&GameHandle>) -> Result<LeaseHandle, Refusal> {
        self.get(Ask::ReserveStart { own: own.cloned() })
    }
    fn abandon_start(&self, lease: &LeaseHandle) -> Result<(), Refusal> {
        self.get(Ask::AbandonStart { lease: lease.clone() })
    }
    fn start_ready(&self) -> Option<Duration> {
        self.or_none(Ask::StartReady)
    }
    fn start_game(&self, lease: Option<LeaseHandle>, start: &Start) -> Result<GameHandle, Refusal> {
        self.get(Ask::StartGame { lease, start: start.clone() })
    }
    fn resume_game(&self, profile: u32) -> Result<GameHandle, Refusal> {
        self.get(Ask::ResumeGame { profile })
    }
    fn game(&self, game: &GameHandle) -> Result<GameSeen, Refusal> {
        self.get(Ask::Game { game: game.clone() })
    }
    fn close_game(&self, game: &GameHandle) -> Result<(), Refusal> {
        self.get(Ask::CloseGame { game: game.clone() })
    }
    fn release_game(&self, game: &GameHandle) -> Result<(), Refusal> {
        self.get(Ask::ReleaseGame { game: game.clone() })
    }
    fn start_capture(&self, game: &GameHandle, length: Photo3dLength, mode: PictureMode) -> Result<CaptureHandle, Refusal> {
        self.get(Ask::StartCapture { game: game.clone(), length, mode })
    }
    fn stop_capture(&self, capture: &CaptureHandle) -> Result<(), Refusal> {
        self.get(Ask::StopCapture { capture: capture.clone() })
    }
    fn capture(&self, capture: &CaptureHandle) -> Result<CaptureSeen, Refusal> {
        self.get(Ask::Capture { capture: capture.clone() })
    }
    fn captures(&self) -> Vec<OwnCapture> {
        self.or_none(Ask::Captures)
    }
    fn camera(&self, game: &GameHandle) -> Result<CameraSeen, Refusal> {
        self.get(Ask::Camera { game: game.clone() })
    }
    fn place_camera(&self, game: &GameHandle, pose: [f32; 6]) -> Result<(), Refusal> {
        self.get(Ask::PlaceCamera { game: game.clone(), pose })
    }
    fn environment(&self) -> EnvironmentSeen {
        self.or_none(Ask::Environment)
    }
    fn set_environment(&self, development: bool) -> Result<(), Refusal> {
        self.get(Ask::SetEnvironment { development })
    }
    fn publish(&self, capture: &CaptureHandle, public: bool) -> Result<(), Refusal> {
        self.get(Ask::Publish { capture: capture.clone(), public })
    }
    fn published(&self, capture: &CaptureHandle) -> Result<PublishSeen, Refusal> {
        self.get(Ask::Published { capture: capture.clone() })
    }
    fn free_capture(&self, capture: &CaptureHandle, everything: bool) -> Result<u64, Refusal> {
        self.get(Ask::FreeCapture { capture: capture.clone(), everything })
    }
    fn capture_size(&self, capture: &CaptureHandle) -> Result<u64, Refusal> {
        self.get(Ask::CaptureSize { capture: capture.clone() })
    }
    fn space(&self) -> Vec<DiskSeen> {
        self.or_none(Ask::Space)
    }
    fn labels(&self, world: &str, refresh: bool) -> Result<LabelsSeen, Refusal> {
        self.get(Ask::Labels { world: world.into(), refresh })
    }
    fn label(&self, world: &str, label: &str, on: bool, reason: Option<String>) -> Result<(), Refusal> {
        self.get(Ask::Label { world: world.into(), label: label.into(), on, reason })
    }
    fn world_media(&self, world: &str) -> Result<MediaSeen, Refusal> {
        self.get(Ask::WorldMedia { world: world.into() })
    }
    fn share_media(&self, media: &[MediaHandle]) -> Result<(), Refusal> {
        self.get(Ask::ShareMedia { media: media.to_vec() })
    }
    fn projects_changed(&self) {
        let _ = self.0.ask(Ask::ProjectsChanged);
    }
}
