//! My devices on a phone (the desktop's `controller/devices.rs`, protocol v2, contracts `Docs/n4n0-devices.md`): this app
//! among the member's other Orbiters apps. One actor thread owns the account's [`Engine`] (its verified device log, key
//! ring, mailbox and durable outbox), its connection and its sealed file; the app only sends it messages and reads its
//! [`View`].
//!
//! What a phone is in this: a device like the others for the list, pairing, and what the others received (invites,
//! requests, friend alerts, things put away); it is not a source of them (no VRChat session here), and it only talks
//! while the app is in front — a phone's system suspends it otherwise ([`Devices::foreground`]).
//!
//! Off until switched on ([`Prefs::sync`]). While it is off, or while Orbiters does not offer it to the member (its
//! gate: `GET /n4n0/devices/capability`), no key is made and nothing is kept on the phone. The device key and the
//! account's keys are in a file sealed by the phone's key store ([`Host::store`]: the same trait as the computers').

pub mod http;
#[cfg(feature = "link")]
pub mod direct;
#[cfg(test)]
mod tests;

use orbiters_core::keystore::{self, KeyStore, Seen};
use orbiters_sync::engine::{Change, Engine, Role, State as Kept, Status as Standing};
use orbiters_sync::keys::DeviceKey;
use orbiters_sync::log::Ctx;
use orbiters_sync::pairing::Session;
use orbiters_sync::server::{Fail, GrantOp, Server};
use orbiters_sync::DeviceId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DAY_MS: u64 = 24 * 3600 * 1000;
/// As the desktop's: how long an invite stays in the mailbox, and the life of the rest (under the server's 30 days).
const INVITE_TTL: u64 = 3 * DAY_MS;
const LONG_TTL: u64 = 29 * DAY_MS;
/// A catch-up at least this often, whatever the stream says.
const TICK: Duration = Duration::from_secs(60);
/// While a pairing is going on, or Orbiters did not answer: sooner.
const TICK_BUSY: Duration = Duration::from_secs(3);
const CAPABILITY_EVERY: Duration = Duration::from_secs(3600);
/// An invite older than this when it reaches the phone is listed, not announced.
const FRESH_MS: i64 = 10 * 60 * 1000;
const LABEL: &[u8] = b"orbiters-devices-v2-phone";

/// The Orbiters account signed in on the phone, as the devices' routes need it.
#[derive(Clone, PartialEq, Eq)]
pub struct Identity {
    /// The API's address (`https://api.orbiters.cc/`).
    pub api: String,
    /// The environment every signature names (`production`, `development`).
    pub env: String,
    pub member: u64,
    pub token: String,
}

/// Without the credential.
impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity").field("api", &self.api).field("env", &self.env).field("member", &self.member).finish()
    }
}

/// Something to tell the person with the system's notifications, said once ([`Host::notify`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Its key: the same again replaces it, and [`Host::withdraw`] takes it away.
    pub id: String,
    pub title: String,
    pub body: String,
}

/// What the app does for My devices.
pub trait Host: Send + Sync + 'static {
    /// The phone's store for the devices' keys (iOS: the Keychain). An error is said to the person, never worked around.
    fn store(&self) -> Result<Arc<dyn KeyStore>, String>;
    /// The folder of the sealed files (the app's own, out of any backup).
    fn dir(&self) -> PathBuf;
    /// What the phone is called when the person chose no name ("Enzo's iPhone").
    fn phone_name(&self) -> String;
    /// `ios`, `android`.
    fn platform(&self) -> &'static str;
    /// The view changed.
    fn changed(&self);
    fn notify(&self, notice: Notice);
    fn withdraw(&self, id: &str);
    /// The network costs the person money (cellular): nothing large is fetched.
    fn metered(&self) -> bool {
        false
    }
    /// Whether the system lets the app look for the other devices on the local network by multicast (iOS: only with
    /// Apple's entitlement). Without it they are found through their addresses in the mailbox.
    fn lan_discovery(&self) -> bool {
        true
    }
    /// Where the other devices' pictures go: a folder the system may empty (the list, thumbnails, what was opened), and
    /// the person's own (what they chose to keep).
    fn pictures_dirs(&self) -> (PathBuf, PathBuf) {
        (self.dir().join("link"), self.dir().join("kept"))
    }
}

/// What an actor talks to: Orbiters over HTTPS, or a test's in-memory server.
pub trait Link: Server + Send {
    /// Whether Orbiters offers devices to this member (its gate).
    fn capable(&mut self) -> Result<bool, Fail>;
    /// The device session, for the event stream (none before the first call).
    fn session(&self) -> Option<String>;
}

/// How the actor reaches Orbiters ([`http::Orbiters`]; a test's server).
pub trait Connector: Send + Sync + 'static {
    /// Whether Orbiters offers devices to the member, asked without any device key.
    fn capable(&self, id: &Identity) -> Result<bool, Fail>;
    fn link(&self, id: &Identity, key: &DeviceKey, name: &str) -> Box<dyn Link>;
    /// Reads the device's event stream until it ends or `still` says no; `each` at every change.
    fn follow(&self, id: &Identity, session: &str, still: &dyn Fn() -> bool, each: &dyn Fn()) -> anyhow::Result<()>;
}

/// The phone's own switches, in a file of its own in the settings' folder (the desktop's `settings.devices.sync`,
/// `settings.devices.name`, `experimental.device_link`, `experimental.device_pictures`): all off until chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub sync: bool,
    pub name: String,
    /// The direct link between the member's devices (experimental).
    pub link: bool,
    /// The other devices' pictures over the direct link (experimental; needs `link`).
    pub pictures: bool,
}

impl Prefs {
    pub fn file() -> PathBuf {
        orbiters_core::paths::config_dir().join("devices-phone.json")
    }

    pub fn load_from(path: &Path) -> Self {
        match orbiters_core::read_text(path) {
            Ok(Some(text)) => orbiters_core::json_lenient::<Self>(&text).0,
            _ => Self::default(),
        }
    }

    pub fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        orbiters_core::write_atomic(path, serde_json::to_string_pretty(self)?.as_bytes())?;
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Off in Settings.
    #[default]
    Off,
    /// Orbiters does not offer it to this member: nothing of My devices shows.
    Absent,
    SignedOut,
    Connecting,
    /// The member has no devices yet: this one can be the first (with the emailed code).
    NoLog,
    /// The member has devices and this one is not among them.
    Outside,
    Member,
    Removed,
    Mismatch,
    Replaced,
    /// Orbiters could not be reached, or the phone's key store refused: why, in plain words.
    Unavailable(String),
    Cloned,
}

/// Another device of the member.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub id: String,
    pub name: String,
    pub platform: String,
    /// How the direct link reaches it, in words; `None` while the link does not run.
    pub link: Option<String>,
    /// Reached on a direct path now.
    pub direct: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Joining {
    pub sid: String,
    pub approver: Option<String>,
    pub code: Option<String>,
    pub confirmed: bool,
    pub broken: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub sid: String,
    pub id: String,
    pub name: String,
    pub platform: String,
    pub code: Option<String>,
    pub comparing: bool,
    pub added: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResetView {
    pub name: String,
    pub short_id: String,
    /// Unix ms.
    pub effective_at: u64,
    pub own: bool,
    pub genesis: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeOp {
    Genesis,
    Reset,
}

/// An invite or an invite request another device received.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InviteRow {
    pub id: String,
    /// They ask for an invite (else: they invite).
    pub request: bool,
    pub from: String,
    /// The world invited to, when VRChat named it.
    pub world: String,
    pub message: String,
    /// Unix ms.
    pub received_at: i64,
}

/// A friend alert ("notify me when…"), one list on all devices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlertRow {
    pub source: String,
    pub name: String,
    /// What it waits for, in words ("comes online").
    pub when: String,
    pub every: bool,
}

/// What the interface shows of My devices.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub state: State,
    /// Whether Orbiters offers My devices to the account signed in (`None`: not known yet). The section shows when it
    /// does, or while the switch is on (so it can always be turned off).
    pub offered: Option<bool>,
    pub on: bool,
    pub this_id: String,
    pub this_name: String,
    pub devices: Vec<Shown>,
    pub joining: Option<Joining>,
    pub requests: Vec<Request>,
    pub reset: Option<ResetView>,
    pub code_for: Option<CodeOp>,
    pub not_synced: usize,
    pub paused: bool,
    pub busy: bool,
    /// The last press that failed, in plain words, numbered so that each shows once.
    pub trouble: Option<(u64, String)>,
    pub invites: Vec<InviteRow>,
    pub alerts: Vec<AlertRow>,
    /// Boops and notifications put away on any device (a count: their ids say nothing to a person).
    pub put_away: usize,
    /// The direct link's switches and state.
    pub link_on: bool,
    pub pictures_on: bool,
    /// The link, in words, while it runs ("2 devices reached directly").
    pub link_line: Option<String>,
    #[cfg(feature = "link")]
    pub pictures: Option<direct::PicturesView>,
}

/// A press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Switch(bool),
    RequestCode(CodeOp),
    EnterCode(CodeOp, String),
    Join,
    Compare(String),
    /// The pairing and the very code shown.
    SameCode { sid: String, code: String },
    Add { sid: String, code: String },
    Cancel(String),
    Remove(String),
    Leave,
    AnswerReset { accept: bool, genesis: String },
    /// Out of a stopped or removed state: a new key, nothing kept of this account here.
    Forget,
    Rename(String),
    Retry,
    /// Put an invite away on every device.
    HideInvite(String),
    /// Stop a friend alert on every device.
    StopAlert(String),
    SwitchLink(bool),
    SwitchPictures(bool),
    #[cfg(feature = "link")]
    Pictures(direct::PictureAction),
}

enum Msg {
    Identity(Option<Identity>),
    Act(Action),
    /// The stream said something changed.
    Sync,
    /// The stream opened again: the next read is whole.
    Resync,
    Foreground(bool),
    #[cfg(feature = "link")]
    Direct,
    Stop,
}

/// The app's handle on its actor.
pub struct Devices {
    tx: mpsc::Sender<Msg>,
    view: Arc<Mutex<View>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Devices {
    /// Starts the actor (idle until an identity is given and the switch is on).
    pub fn start(host: Arc<dyn Host>, connector: Arc<dyn Connector>, prefs_file: PathBuf) -> Arc<Devices> {
        let (tx, rx) = mpsc::channel();
        let view = Arc::new(Mutex::new(View::default()));
        let prefs = Prefs::load_from(&prefs_file);
        let mut actor = Actor { host, connector, prefs_file, prefs, identity: None, account: None, offered: None, offered_at: None, foreground: true, view: view.clone(), tx: tx.clone(), trouble: None, troubles: 0, busy: false };
        actor.show();
        let thread = std::thread::Builder::new().name("devices".into()).spawn(move || run(actor, rx)).ok();
        Arc::new(Devices { tx, view, thread: Mutex::new(thread) })
    }

    pub fn view(&self) -> View {
        self.view.lock().unwrap().clone()
    }

    /// Who is signed in to Orbiters on the phone now (`None`: nobody).
    pub fn set_identity(&self, identity: Option<Identity>) {
        let _ = self.tx.send(Msg::Identity(identity));
    }

    pub fn act(&self, action: Action) {
        let _ = self.tx.send(Msg::Act(action));
    }

    /// The app came in front (true) or left (false: the system suspends it; the stream and the link stop).
    pub fn foreground(&self, front: bool) {
        let _ = self.tx.send(Msg::Foreground(front));
    }

    /// Ends the actor and waits for it (tests, quitting).
    pub fn stop(&self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(t) = self.thread.lock().unwrap().take() {
            let _ = t.join();
        }
    }
}

#[derive(Serialize, Deserialize)]
struct File {
    key: String,
    env: String,
    member: u64,
    state: Kept,
}

/// One account's devices, while the switch is on and Orbiters offers it.
struct Account {
    identity: Identity,
    engine: Engine,
    link: Box<dyn Link>,
    path: PathBuf,
    seen: Arc<Mutex<Option<Seen>>>,
    unsaved: Arc<AtomicBool>,
    offers: Vec<Session>,
    code_for: Option<CodeOp>,
    unreachable: bool,
    /// Said once each.
    told: Vec<String>,
    /// The stream's thread goes on while this is true.
    following: Option<Arc<AtomicBool>>,
    /// When the member's devices were last verified with Orbiters.
    verified: Option<Instant>,
    #[cfg(feature = "link")]
    direct: Option<direct::Side>,
}

struct Actor {
    host: Arc<dyn Host>,
    connector: Arc<dyn Connector>,
    prefs_file: PathBuf,
    prefs: Prefs,
    identity: Option<Identity>,
    account: Option<Account>,
    offered: Option<bool>,
    offered_at: Option<Instant>,
    foreground: bool,
    view: Arc<Mutex<View>>,
    tx: mpsc::Sender<Msg>,
    trouble: Option<(u64, String)>,
    troubles: u64,
    busy: bool,
}

pub(crate) fn unix_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn b64(bytes: &[u8]) -> String {
    orbiters_sync::ids::b64u(bytes)
}

fn sid_of(text: &str) -> Option<[u8; 16]> {
    orbiters_sync::ids::from_b64u(text).ok()?.try_into().ok()
}

fn hash_of(text: &str) -> Option<[u8; 32]> {
    orbiters_sync::ids::from_b64u(text).ok()?.try_into().ok()
}

fn key_of(text: &str) -> Option<DeviceKey> {
    let bytes = zeroize::Zeroizing::new(orbiters_sync::ids::from_b64u(text).ok()?);
    let secret = zeroize::Zeroizing::new(<[u8; 32]>::try_from(bytes.as_slice()).ok()?);
    Some(DeviceKey::from_bytes(&secret))
}

fn copy_of(key: &DeviceKey) -> DeviceKey {
    DeviceKey::from_bytes(&key.to_bytes())
}

/// A device's name as it chose it is its own text: without control characters, 64 at most.
pub fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(64).collect::<String>().trim().to_string()
}

pub fn platform_name(platform: &str) -> &'static str {
    match platform {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        "ios" => "iPhone",
        "android" => "Android",
        _ => "Browser",
    }
}

/// "482913" as "482 913".
pub fn spaced(code: &str) -> String {
    format!("{} {}", code.get(..3).unwrap_or(""), code.get(3..).unwrap_or(""))
}

/// What a friend alert waits for, as a person says it (the desktop's `When`, by its wire names).
fn when_words(when: &str) -> &'static str {
    match when {
        "join_me" => "is on Join me",
        "active" => "is Online",
        "ask_me" => "is on Ask me",
        "busy" => "is on Do not disturb",
        "online" => "comes online",
        "offline" => "goes offline",
        "in_world" => "is in a world you can see",
        "public" => "is in a public instance",
        "with_me" => "is in your instance",
        _ => "changes",
    }
}

/// A failure, as the person reads it.
pub fn fail_text(f: &Fail) -> String {
    match f {
        Fail::Unreachable => "Orbiters can't be reached for your devices right now.",
        Fail::Stopped => "This phone could not keep the change. Free some space and try again.",
        Fail::Conflict(_) => "Your devices changed meanwhile. Try again.",
        Fail::Refused(code) => match code.as_str() {
            "grant" => "This code is wrong or expired. Ask for a new one.",
            "no_email" => "Add an email address to your Orbiters account first: the confirmation code is sent there.",
            "email_unavailable" => "The confirmation email can't be sent right now. Try again later.",
            "rate_limited" => "Too many tries at once. Wait a moment and try again.",
            "log_exists" => "You already have devices. Add this phone from one of them.",
            "no_log" => "You have no devices yet. Add this phone as your first device.",
            "not_joinable" => "This phone can't be added with its current key. Press Start again on this phone first.",
            "pairing_paused" => "Too many pairings stopped this hour. Wait a while before trying again.",
            "pairing_order" | "pairing_failed" | "pairing_required" => "This pairing changed while you compared codes, so it was stopped. Start again.",
            "reset_changed" => "Another start over was asked meanwhile. Look at it again before you answer.",
            "outbox_full" => "Too many changes wait to reach your other devices. They are kept until Orbiters can be reached.",
            "key_cloned" => "Another copy of this phone writes to your devices (a restored backup). This one writes nothing more: set it up again with Start again on this phone.",
            "devices_full" => "Your devices can't take one more. Remove one first, or start over if many devices came and went.",
            _ => "Your devices could not be changed. Try again in a moment.",
        },
    }
    .to_string()
}

fn grant(op: CodeOp) -> GrantOp {
    match op {
        CodeOp::Genesis => GrantOp::Genesis,
        CodeOp::Reset => GrantOp::Reset,
    }
}

/// The file of an account's devices on this phone.
fn file_of(dir: &Path, id: &Identity) -> PathBuf {
    let env: String = id.env.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    dir.join(format!("devices-v2-{env}-{}.bin", id.member))
}

fn write_file(store: &dyn KeyStore, path: &Path, key: &DeviceKey, ctx: &Ctx, st: &Kept, seen: &Mutex<Option<Seen>>) -> anyhow::Result<()> {
    let file = File { key: b64(key.to_bytes().as_ref()), env: ctx.env.clone(), member: ctx.member, state: st.clone() };
    let mut version = seen.lock().unwrap();
    // Written only over the version this actor read or wrote: a file put back meanwhile is never written over.
    *version = Some(keystore::write(store, path, &file, LABEL, *version)?);
    Ok(())
}

fn journal(store: Arc<dyn KeyStore>, path: PathBuf, key: DeviceKey, ctx: Ctx, seen: Arc<Mutex<Option<Seen>>>, unsaved: Arc<AtomicBool>) -> impl FnMut(&Kept) -> Result<(), Fail> + Send + 'static {
    move |st: &Kept| match write_file(&*store, &path, &key, &ctx, st, &seen) {
        Ok(()) => {
            unsaved.store(false, Ordering::SeqCst);
            Ok(())
        }
        Err(e) => {
            eprintln!("devices: the file could not be written ({e:#})");
            unsaved.store(true, Ordering::SeqCst);
            Err(Fail::Stopped)
        }
    }
}

impl Account {
    /// Opens (or makes) the account's devices on this phone. The key exists in its sealed file before anything is sent
    /// with it.
    fn open(host: &dyn Host, connector: &dyn Connector, identity: &Identity, name: &str) -> Result<Account, String> {
        let store = host.store()?;
        let dir = host.dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("This phone could not make the folder of your devices ({e})."))?;
        let path = file_of(&dir, identity);
        let ctx = Ctx { env: identity.env.clone(), member: identity.member };
        let kept: Option<(File, Seen)> = keystore::read(&*store, &path, LABEL).map_err(|e| {
            eprintln!("devices: the file could not be read ({e:#})");
            "This phone can't read what it kept of your devices right now. Nothing was changed.".to_string()
        })?;
        let seen = Arc::new(Mutex::new(kept.as_ref().map(|k| k.1)));
        let (key, state) = match kept.map(|k| k.0) {
            // Another account's file, or a key that does not read: an error, never a new identity over it.
            Some(f) => {
                if f.env != ctx.env || f.member != ctx.member {
                    return Err("What this phone kept of your devices belongs to another account. Nothing was changed.".into());
                }
                (key_of(&f.key).ok_or("What this phone kept of your devices can't be read. Nothing was changed.")?, f.state)
            }
            None => (DeviceKey::generate(), Kept::default()),
        };
        write_file(&*store, &path, &key, &ctx, &state, &seen).map_err(|e| {
            eprintln!("devices: the file could not be written ({e:#})");
            "This phone could not keep its key for your devices. Nothing was sent.".to_string()
        })?;
        let unsaved = Arc::new(AtomicBool::new(false));
        let mut engine = Engine::new(ctx.clone(), copy_of(&key), state);
        engine.set_journal(journal(store.clone(), path.clone(), copy_of(&key), ctx, seen.clone(), unsaved.clone()));
        let link = connector.link(identity, &key, name);
        Ok(Account {
            identity: identity.clone(),
            engine,
            link,
            path,
            seen,
            unsaved,
            offers: Vec::new(),
            code_for: None,
            unreachable: false,
            told: Vec::new(),
            following: None,
            verified: None,
            #[cfg(feature = "link")]
            direct: None,
        })
    }

    /// The other devices' names and platforms, as each published them about itself.
    fn names(&self) -> BTreeMap<String, (String, String)> {
        self.engine
            .st
            .slots
            .iter()
            .filter(|(k, _)| k.starts_with("device/"))
            .filter_map(|(_, s)| {
                let r = s.record.as_ref().filter(|r| !r.deleted)?;
                (s.writer.map(|w| w.to_string()).as_deref() == Some(r.source.as_str())).then(|| (r.source.clone(), (clean_name(r.body["name"].as_str().unwrap_or("")), r.body["platform"].as_str().unwrap_or("").to_string())))
            })
            .collect()
    }

    fn name_of(&self, names: &BTreeMap<String, (String, String)>, d: &DeviceId) -> String {
        let id = d.to_string();
        names.get(&id).map(|(n, _)| n.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Device {}", &id[..6.min(id.len())]))
    }

    fn stop_following(&mut self) {
        if let Some(f) = self.following.take() {
            f.store(false, Ordering::SeqCst);
        }
    }
}

impl Drop for Account {
    fn drop(&mut self) {
        self.stop_following();
    }
}

impl Actor {
    fn name(&self) -> String {
        let chosen = clean_name(&self.prefs.name);
        if chosen.is_empty() {
            let phone = clean_name(&self.host.phone_name());
            if phone.is_empty() {
                "Phone".into()
            } else {
                phone
            }
        } else {
            chosen
        }
    }

    fn say(&mut self, text: String) {
        self.troubles += 1;
        self.trouble = Some((self.troubles, text));
    }

    fn save_prefs(&mut self) {
        if let Err(e) = self.prefs.save_to(&self.prefs_file) {
            eprintln!("devices: the switches could not be kept ({e:#})");
            self.say("This phone could not keep that choice.".into());
        }
    }

    /// Whether Orbiters offers My devices to the member, asked at most once an hour (and again on Retry).
    fn ask_offered(&mut self) {
        let Some(id) = self.identity.clone() else {
            self.offered = None;
            return;
        };
        if self.offered.is_some() && self.offered_at.is_some_and(|t| t.elapsed() < CAPABILITY_EVERY) {
            return;
        }
        match self.connector.capable(&id) {
            Ok(yes) => {
                self.offered = Some(yes);
                self.offered_at = Some(Instant::now());
            }
            // Not known: asked again at the next turn; what was known stays.
            Err(_) => self.offered_at = None,
        }
    }

    /// One turn: the offer, then (switched on and offered) the log and keys, the mailbox, pairings, what waits, what the
    /// other devices changed.
    fn turn(&mut self) {
        if !self.foreground {
            return;
        }
        self.ask_offered();
        let wanted = self.prefs.sync && self.offered == Some(true) && self.identity.is_some();
        if !wanted {
            // Nothing runs; what the phone kept stays (the switch off, the gate withdrawn: nothing is removed).
            self.account = None;
            return self.show();
        }
        let identity = self.identity.clone().expect("checked above");
        if self.account.as_ref().is_some_and(|a| a.identity != identity) {
            self.account = None;
        }
        if self.account.is_none() {
            match Account::open(&*self.host, &*self.connector, &identity, &self.name()) {
                Ok(a) => self.account = Some(a),
                Err(why) => {
                    *self.view.lock().unwrap() = View { state: State::Unavailable(why), offered: self.offered, on: true, link_on: self.prefs.link, pictures_on: self.prefs.pictures, trouble: self.trouble.clone(), ..Default::default() };
                    return self.host.changed();
                }
            }
        }
        let name = self.name();
        let platform = self.host.platform();
        let a = self.account.as_mut().expect("opened above");
        let now = unix_ms();
        let was = a.engine.st.status;
        let reading = Instant::now();
        let result = (|| -> Result<(), Fail> {
            a.engine.sync(&mut *a.link, now)?;
            a.engine.pair_advance(&mut *a.link, now)?;
            a.engine.flush(&mut *a.link, now)
        })();
        match &result {
            Ok(()) => {
                a.unreachable = false;
                a.verified = Some(reading);
            }
            // The gate was withdrawn: asked again at once, and nothing more is done until it answers yes.
            Err(Fail::Refused(code)) if code == "not_found" || code == "gate" => {
                self.offered = None;
                self.offered_at = None;
                self.ask_offered();
                if self.offered != Some(true) {
                    self.account = None;
                    return self.show();
                }
            }
            Err(Fail::Unreachable) => a.unreachable = true,
            Err(f) => eprintln!("devices: a turn ended early ({f})"),
        }
        let a = self.account.as_mut().expect("still there");
        if a.engine.ready() {
            // What this device is called, about itself.
            let me = a.engine.id().to_string();
            let body = json!({ "name": name, "platform": platform });
            if !a.engine.effective("device", &me).is_some_and(|r| !r.deleted && r.body == body) {
                let _ = a.engine.write(&Engine::op_id(), "device", &me, body, false, LONG_TTL, now);
            }
            if let Ok(offers) = a.engine.offers(&mut *a.link) {
                a.offers = offers;
            }
            let _ = a.engine.flush(&mut *a.link, now);
        } else {
            a.offers.clear();
        }
        self.apply_effects(now);
        self.tell(was);
        self.follow();
        #[cfg(feature = "link")]
        self.direct_turn(now);
        self.show();
    }

    /// What the other devices changed (and what this device's own writes ended as): announced when it is news, then
    /// acknowledged. The lists themselves are read from the engine each time the view is made.
    fn apply_effects(&mut self, now: u64) {
        let Some(a) = self.account.as_mut() else { return };
        let effects: Vec<Change> = a.engine.effects().to_vec();
        if effects.is_empty() {
            return;
        }
        let me = a.engine.id();
        let t = a.engine.time(now) as i64;
        for c in &effects {
            if c.kind != "invite" {
                continue;
            }
            let Some(r) = &c.record else { continue };
            let key = format!("invite:{}", r.source);
            if r.deleted {
                self.host.withdraw(&key);
                continue;
            }
            // Its own writes come back as effects too: a phone writes no invite, but never announce one's own.
            let mine = a.engine.slot("invite", &r.source).is_some_and(|s| s.writer == Some(me));
            let Some(row) = invite_row(&r.source, &r.body) else { continue };
            if mine || t - row.received_at > FRESH_MS || a.told.contains(&key) {
                continue;
            }
            a.told.push(key.clone());
            let title = if row.request { format!("{} asks for an invite", row.from) } else { format!("{} invites you", row.from) };
            let mut body = if row.request || row.world.is_empty() { String::new() } else { row.world.clone() };
            if !row.message.is_empty() {
                if !body.is_empty() {
                    body.push_str(": ");
                }
                body.push_str(&row.message);
            }
            if body.is_empty() {
                body = "Seen by one of your other devices.".into();
            }
            self.host.notify(Notice { id: key, title, body });
        }
        if let Err(f) = a.engine.ack_effects(effects.len()) {
            eprintln!("devices: what the other devices changed could not be marked as read ({f})");
        }
    }

    /// Said once each: a device asking to join, a start over waiting, this phone removed, stopped or replaced.
    fn tell(&mut self, was: Standing) {
        let Some(a) = self.account.as_mut() else { return };
        let mut said: Vec<Notice> = Vec::new();
        for s in &a.offers {
            said.push(Notice {
                id: format!("ask:{}", b64(&s.id)),
                title: "A new device asks to join".into(),
                body: format!("{} ({}) asks to join your devices. Compare its code in Settings, My devices, before adding it.", clean_name(&s.name), platform_name(&s.platform)),
            });
        }
        if let Some(p) = &a.engine.st.pending_reset {
            let own = a.engine.st.own_genesis.as_ref().is_some_and(|(g, _)| g.hash(&a.engine.ctx) == p.genesis);
            if !own {
                let name = if p.name.is_empty() { p.by.to_string()[..6].to_string() } else { clean_name(&p.name) };
                said.push(Notice {
                    id: format!("reset:{}", b64(&p.genesis)),
                    title: "Someone asked to reset your devices".into(),
                    body: format!("{name} asked to reset your devices. If that was not you, press This was not me in Settings, My devices, and change your Orbiters password."),
                });
            }
        }
        let now = a.engine.st.status;
        if now != was {
            let text = match now {
                Standing::Removed => Some("This phone is no longer among your devices: it keeps what it already had and gets nothing newer."),
                Standing::Mismatch => Some("Your devices' history on Orbiters does not match this phone's, so it stopped syncing. Nothing was lost here."),
                Standing::Replaced => Some("Your devices were reset from another device, so this phone stopped syncing. Nothing was lost here. If that was not you, change your Orbiters password."),
                _ => None,
            };
            if let Some(text) = text {
                said.push(Notice { id: format!("state:{now:?}"), title: "My devices".into(), body: text.into() });
            }
        }
        // A request that went away takes its notification with it.
        let asks: Vec<String> = said.iter().filter(|n| n.id.starts_with("ask:")).map(|n| n.id.clone()).collect();
        let gone: Vec<String> = a.told.iter().filter(|k| k.starts_with("ask:") && !asks.contains(k)).cloned().collect();
        a.told.retain(|k| !gone.contains(k));
        for notice in said {
            if !a.told.contains(&notice.id) {
                a.told.push(notice.id.clone());
                self.host.notify(notice);
            }
        }
        for key in gone {
            self.host.withdraw(&key);
        }
    }

    /// The device's event stream, on a thread of its own, while this phone is a member and the app is in front.
    fn follow(&mut self) {
        let Some(a) = self.account.as_mut() else { return };
        if !a.engine.member() || !self.foreground {
            return a.stop_following();
        }
        // A stream that gave up (its session ended) is started again with the session of now.
        if a.following.as_ref().is_some_and(|f| f.load(Ordering::SeqCst)) {
            return;
        }
        let Some(session) = a.link.session() else { return };
        let alive = Arc::new(AtomicBool::new(true));
        a.following = Some(alive.clone());
        let (connector, identity, tx) = (self.connector.clone(), a.identity.clone(), self.tx.clone());
        let _ = std::thread::Builder::new().name("devices-stream".into()).spawn(move || {
            let still = || alive.load(Ordering::SeqCst);
            let mut failures = 0u32;
            while still() {
                // What was missed while it was closed.
                if tx.send(Msg::Resync).is_err() {
                    return;
                }
                let each = || drop(tx.send(Msg::Sync));
                let followed = connector.follow(&identity, &session, &still, &each);
                failures = if followed.is_ok() { 0 } else { failures + 1 };
                let wait = Duration::from_secs(5).saturating_mul(1 << failures.min(5)).min(Duration::from_secs(300));
                let until = Instant::now() + wait;
                while still() && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(250));
                }
                // The session may have ended (a day old): the actor's next call opens another, and this thread ends when
                // the actor starts a new one for it.
                if followed.is_err() && failures >= 2 {
                    alive.store(false, Ordering::SeqCst);
                    let _ = tx.send(Msg::Sync);
                }
            }
        });
    }

    fn act(&mut self, action: Action) {
        // The switches first: they need no account.
        match &action {
            Action::Switch(on) => {
                self.prefs.sync = *on;
                self.save_prefs();
                if !on {
                    self.account = None;
                }
                return self.turn();
            }
            Action::SwitchLink(on) => {
                self.prefs.link = *on;
                if !on {
                    self.prefs.pictures = false;
                }
                self.save_prefs();
                return self.turn();
            }
            Action::SwitchPictures(on) => {
                self.prefs.pictures = *on && self.prefs.link;
                self.save_prefs();
                return self.turn();
            }
            Action::Rename(name) => {
                self.prefs.name = clean_name(name);
                self.save_prefs();
                return self.turn();
            }
            Action::Retry => {
                self.offered_at = None;
                if let Some(a) = self.account.as_mut() {
                    a.engine.resync();
                }
                return self.turn();
            }
            _ => {}
        }
        #[cfg(feature = "link")]
        if let Action::Pictures(p) = &action {
            self.picture_action(p.clone());
            return self.show();
        }
        let name = self.name();
        let platform = self.host.platform();
        let Some(a) = self.account.as_mut() else { return };
        self.busy = true;
        let now = unix_ms();
        let id = |text: &str| text.parse::<DeviceId>().map_err(|_| Fail::Refused("bad_request".into()));
        let sid = |text: &str| sid_of(text).ok_or(Fail::Refused("bad_request".into()));
        let mut code_for = a.code_for;
        let result = {
            let link = &mut *a.link;
            let e = &mut a.engine;
            match &action {
                Action::RequestCode(op) => e.request_code(link, grant(*op)).map(|_| code_for = Some(*op)),
                Action::EnterCode(op, code) => e.genesis(link, grant(*op), code.trim(), now).map(|_| code_for = None),
                Action::Join => e.pair_open(link, &name, platform, now),
                Action::Compare(s) => sid(s).and_then(|s| e.pair_compare(link, &s, now)),
                Action::SameCode { sid: s, code } => sid(s).and_then(|s| e.pair_same_code(link, &s, code)),
                Action::Add { sid: s, code } => sid(s).and_then(|s| e.pair_add(link, &s, code, now)),
                Action::Cancel(s) => sid(s).and_then(|s| e.pair_cancel(link, &s, now)),
                Action::Remove(d) => id(d).and_then(|d| e.remove(link, &d, now)),
                Action::Leave => e.leave(link, now),
                Action::AnswerReset { accept, genesis } => hash_of(genesis).ok_or(Fail::Refused("bad_request".into())).and_then(|g| e.answer_reset(link, *accept, &g)),
                Action::HideInvite(invite) => {
                    // As the desktop writes a hide: a tombstone that names the VRChat account the invite was shown under.
                    // Hidden in Orbiters on every device; a phone hides nothing at VRChat itself.
                    let account = e.effective("invite", invite).and_then(|r| r.body["account"].as_str().map(str::to_string));
                    e.write(&Engine::op_id(), "invite", invite, json!({ "at_vrchat": false, "account": account }), true, INVITE_TTL, now)
                }
                Action::StopAlert(source) => {
                    if e.effective("alert", source).is_some_and(|r| r.deleted) {
                        Ok(())
                    } else {
                        e.write(&Engine::op_id(), "alert", source, Value::Null, true, LONG_TTL, now)
                    }
                }
                _ => Ok(()),
            }
        };
        a.code_for = code_for;
        if action == Action::Forget {
            self.forget();
        }
        self.busy = false;
        if let Err(f) = result {
            eprintln!("devices: a press failed ({f})");
            self.say(fail_text(&f));
        }
        self.turn();
    }

    /// Out of a stopped or removed state, by the person's choice: a new key, nothing kept of this account here. Only the
    /// file this actor read or wrote is removed; when it cannot be, nothing is reset and the person is told.
    fn forget(&mut self) {
        let Some(a) = self.account.take() else { return };
        let seen = *a.seen.lock().unwrap();
        let path = a.path.clone();
        drop(a);
        if let Some(seen) = seen {
            if let Err(e) = keystore::remove(&path, seen) {
                eprintln!("devices: the file could not be removed ({e:#}); nothing was reset");
                self.say(fail_text(&Fail::Stopped));
            }
        }
        // The next turn opens the account again: no file, so a new key.
    }

    fn show(&mut self) {
        let view = self.make_view();
        let changed = {
            let mut v = self.view.lock().unwrap();
            let changed = *v != view;
            *v = view;
            changed
        };
        if changed {
            self.host.changed();
        }
    }

    fn make_view(&mut self) -> View {
        let base = View { offered: self.offered, on: self.prefs.sync, this_name: self.name(), link_on: self.prefs.link, pictures_on: self.prefs.pictures, trouble: self.trouble.clone(), busy: self.busy, ..Default::default() };
        if self.identity.is_none() {
            return View { state: State::SignedOut, ..base };
        }
        if self.offered == Some(false) {
            return View { state: State::Absent, ..base };
        }
        if !self.prefs.sync {
            return View { state: State::Off, ..base };
        }
        let Some(a) = self.account.as_mut() else { return View { state: State::Connecting, ..base } };
        let now = unix_ms();
        let names = a.names();
        let me = a.engine.id();
        let state = if a.engine.cloned() {
            State::Cloned
        } else if a.unsaved.load(Ordering::SeqCst) {
            State::Unavailable(fail_text(&Fail::Stopped))
        } else if a.unreachable && a.engine.st.chain.is_none() {
            State::Unavailable(fail_text(&Fail::Unreachable))
        } else {
            match a.engine.st.status {
                Standing::Member => State::Member,
                Standing::Removed => State::Removed,
                Standing::Mismatch => State::Mismatch,
                Standing::Replaced => State::Replaced,
                Standing::Outside if a.verified.is_none() => State::Connecting,
                Standing::Outside if a.engine.st.log_exists => State::Outside,
                Standing::Outside => State::NoLog,
            }
        };
        let devices: Vec<Shown> = a
            .engine
            .roster()
            .into_iter()
            .filter(|d| *d != me)
            .map(|d| {
                #[cfg(feature = "link")]
                let (link, direct) = a.direct.as_ref().map(|s| s.line(&d)).unwrap_or((None, false));
                #[cfg(not(feature = "link"))]
                let (link, direct) = (None, false);
                Shown { id: d.to_string(), name: a.name_of(&names, &d), platform: names.get(&d.to_string()).map(|(_, p)| p.clone()).unwrap_or_default(), link, direct }
            })
            .collect();
        let joining = a.engine.st.pairings.iter().rev().find(|p| p.role == Role::New && !p.done).map(|p| Joining { sid: b64(&p.sid), approver: p.approver.map(|d| a.name_of(&names, &d)), code: p.code(), confirmed: p.pressed, broken: p.broken });
        let mut requests: Vec<Request> = a
            .engine
            .st
            .pairings
            .iter()
            .filter(|p| p.role == Role::Approver && !p.done && !p.broken)
            .map(|p| Request { sid: b64(&p.sid), id: p.new_device.to_string(), name: clean_name(&p.name), platform: p.platform.clone(), code: p.code(), comparing: p.transcript.is_none(), added: p.pressed })
            .collect();
        requests.extend(a.offers.iter().filter(|s| !requests.iter().any(|r| r.sid == b64(&s.id))).map(|s| Request { sid: b64(&s.id), id: s.new_device.to_string(), name: clean_name(&s.name), platform: s.platform.clone(), code: None, comparing: false, added: false }).collect::<Vec<_>>());
        let reset = a.engine.st.pending_reset.as_ref().map(|p| ResetView {
            name: clean_name(&p.name),
            short_id: p.by.to_string()[..6].to_string(),
            effective_at: p.effective_at,
            own: a.engine.st.own_genesis.as_ref().is_some_and(|(g, _)| g.hash(&a.engine.ctx) == p.genesis),
            genesis: b64(&p.genesis),
        });
        let member = a.engine.member();
        let mut invites: Vec<InviteRow> = if member { a.engine.records("invite").into_iter().filter(|r| !r.deleted).filter_map(|r| invite_row(&r.source, &r.body)).collect() } else { Vec::new() };
        invites.sort_by(|x, y| y.received_at.cmp(&x.received_at).then_with(|| x.id.cmp(&y.id)));
        let mut alerts: Vec<AlertRow> = if member {
            a.engine
                .records("alert")
                .into_iter()
                .filter(|r| !r.deleted)
                .map(|r| AlertRow { source: r.source.clone(), name: clean_name(r.body["name"].as_str().unwrap_or("")), when: when_words(r.body["when"].as_str().unwrap_or("")).to_string(), every: r.body["every"].as_bool().unwrap_or(false) })
                .filter(|r| !r.name.is_empty())
                .collect()
        } else {
            Vec::new()
        };
        alerts.sort_by(|x, y| x.name.to_lowercase().cmp(&y.name.to_lowercase()).then_with(|| x.source.cmp(&y.source)));
        let put_away = if member { a.engine.records("dismissed").into_iter().filter(|r| !r.deleted).count() } else { 0 };
        #[cfg(feature = "link")]
        let (link_line, pictures) = match a.direct.as_ref() {
            Some(s) => (Some(s.words()), s.pictures_view()),
            None => (None, None),
        };
        #[cfg(not(feature = "link"))]
        let link_line = None;
        View {
            state,
            this_id: me.to_string(),
            devices,
            joining,
            requests,
            reset,
            code_for: a.code_for,
            not_synced: a.engine.st.outbox.len() + a.engine.st.parked.len(),
            paused: !a.engine.may_pair(now),
            invites,
            alerts,
            put_away,
            link_line,
            #[cfg(feature = "link")]
            pictures,
            ..base
        }
    }

    /// How soon the next turn comes when nothing asks for one.
    fn wait(&self) -> Duration {
        if !self.foreground {
            return Duration::from_secs(3600);
        }
        let Some(a) = self.account.as_ref() else {
            // Not known whether it is offered yet: asked again soon.
            return if self.identity.is_some() && self.offered.is_none() { Duration::from_secs(20) } else { TICK };
        };
        let pairing = a.engine.st.pairings.iter().any(|p| !p.done && !p.broken) || !a.offers.is_empty();
        #[cfg(feature = "link")]
        let linking = a.direct.is_some();
        #[cfg(not(feature = "link"))]
        let linking = false;
        if pairing || a.unreachable || a.following.is_none() || linking {
            TICK_BUSY
        } else {
            TICK
        }
    }
}

fn invite_row(id: &str, body: &Value) -> Option<InviteRow> {
    let invite = body.get("invite")?;
    let from = clean_name(invite["from_name"].as_str().unwrap_or(""));
    if from.is_empty() {
        return None;
    }
    // The desktop's `received_at` is Unix seconds.
    let at = invite["received_at"].as_i64().unwrap_or(0);
    Some(InviteRow {
        id: id.to_string(),
        request: invite["kind"].as_str() == Some("Request"),
        from,
        world: clean_name(invite["place"]["world_name"].as_str().unwrap_or("")),
        message: invite["message"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(280).collect(),
        received_at: if at < 100_000_000_000 { at * 1000 } else { at },
    })
}

fn run(mut actor: Actor, rx: mpsc::Receiver<Msg>) {
    actor.turn();
    loop {
        let msg = match rx.recv_timeout(actor.wait()) {
            Ok(m) => m,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                actor.turn();
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        // Several hints at once are one turn.
        let mut turn = false;
        let mut next = Some(msg);
        while let Some(m) = next.take() {
            match m {
                Msg::Stop => return,
                Msg::Identity(id) => {
                    if actor.identity != id {
                        actor.account = None;
                        actor.offered = None;
                        actor.offered_at = None;
                        actor.identity = id;
                        actor.show();
                    }
                    turn = true;
                }
                Msg::Act(action) => {
                    actor.act(action);
                    turn = false;
                }
                Msg::Sync => turn = true,
                Msg::Resync => {
                    if let Some(a) = actor.account.as_mut() {
                        a.engine.resync();
                    }
                    turn = true;
                }
                Msg::Foreground(front) => {
                    actor.foreground = front;
                    if let Some(a) = actor.account.as_mut() {
                        if front {
                            a.engine.resync();
                        } else {
                            a.stop_following();
                            #[cfg(feature = "link")]
                            {
                                a.direct = None;
                            }
                        }
                    }
                    turn = front;
                }
                #[cfg(feature = "link")]
                Msg::Direct => {
                    actor.show();
                }
            }
            next = rx.try_recv().ok();
        }
        if turn {
            actor.turn();
        }
    }
}
