//! My devices (stream F of 2026-11-30, protocol v2, contracts `Docs/n4n0-devices.md`): this app among the member's other
//! Orbiters apps. Shown only where this computer can keep the key safely (`orbiters_core::keystore::devices_here`) and Orbiters offers it to the
//! member (its capability, asked whatever the switch says).
//! While Orbiters does not offer it, nothing is kept on this computer.
//!
//! One ACTOR per Orbiters account and environment (DESIGN-V2 §7): a single thread owns that account's [`Engine`] (its verified
//! device log, key ring, mailbox and durable outbox), its connection and its sealed file; everything else only sends it
//! messages. When the identity signed in changes, the supervisor first RETIRES the actor — fences its connection (every call
//! after fails at once), tells it to stop and waits for its thread to end — before it asks anything about the next account;
//! an actor whose identity epoch, generation or fence is not current any more does nothing outside itself: no change to what
//! is shown, no notice, no hide at VRChat, no write to a local list (F04, B1). Every press carries the generation of the view
//! it was made on and the very values shown (F11). An actor that ended (its file unreadable, its channel gone, the gate
//! withdrawn) is deregistered at once, so "Try again" always starts a fresh one (B7).
//!
//! The engine keeps its state through a JOURNAL (the sealed file) at every point a crash must not lose; what other devices
//! changed waits in it as effects, applied here and acknowledged only once the local list they change was saved (F06, B3).
//! A change made here is kept in the account's NOTES file before the hook that made it returns (or the person is told it
//! was not), with its operation id given there; the actor writes it into the engine's journal and only then drops it from
//! the notes (B3). What this computer holds when an actor starts is offered as start-up values, written only where the
//! mailbox never had the item (B2). Orbiters withdrawing the offer (its gate answers 404) stops the actor and its direct link
//! at once; nothing kept here is removed (B5).

use super::{Controller, NoticeKind, Shared};
use crate::device_link::Cause;
use crate::state::Snapshot;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::launcher::{Invite, Source};
use orbiters_core::locks::*;
use orbiters_i18n::{fill, tr};
use orbiters_n4n0_core::watches::Watch;
use orbiters_sync::engine::{Change, Engine, Role, State as Kept, Status as Standing};
use orbiters_sync::keys::DeviceKey;
use orbiters_sync::log::Ctx;
use orbiters_sync::pairing::Session;
use orbiters_sync::remote::{Remote, Transport};
use orbiters_sync::server::{Fail, GrantOp, Server};
use orbiters_sync::DeviceId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DAY_MS: u64 = 24 * 3600 * 1000;
/// How long an invite stays in the mailbox (VRChat's own expire sooner); the rest is refreshed by its writer.
const INVITE_TTL: u64 = 3 * DAY_MS;
/// Under the server's 30 days with a margin (the engine caps lives at 29 days too).
const LONG_TTL: u64 = 29 * DAY_MS;
/// A catch-up at least this often, whatever the stream says.
const TICK: Duration = Duration::from_secs(60);
/// A link whose worker died this often in this long rests this long before it is made again.
const LINK_DEATHS_MOST: usize = 3;
const LINK_DEATHS_IN: Duration = Duration::from_secs(10 * 60);
const LINK_REST: Duration = Duration::from_secs(5 * 60);
const RETRY_MOST: Duration = Duration::from_secs(300);
const CAPABILITY_EVERY_MS: u64 = 3600 * 1000;
const STREAM_IDLE: Duration = Duration::from_secs(70);
const EVENT_MOST: usize = 64 * 1024;
/// The most an answer of Orbiters may hold (a mailbox page of 50 items of 16 KB is under it).
#[cfg_attr(test, allow(dead_code))]
const ANSWER_MOST: u64 = 4 << 20;
/// Hides still to be done at VRChat (each waits for a session of its account), at most; past it, what other devices changed
/// waits unapplied (and is shown so) until there is room (B3).
const INTENTS_MOST: usize = 200;
/// Changes made here and not yet in the engine's journal, at most (past it a change is refused and the person told).
const NOTES_MOST: usize = 2000;

pub use crate::devices::{name_of, platform, platform_name, Action, CodeOp, Command, Joining, Request, ResetView, Shown, State, Status};

/// Something done here that the other devices should know.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Note {
    Dismissed { source: String },
    // (The start-up inventory is not a note: `Msg::Inventory`, written as start-up values only.)
    InviteReceived { invite: Invite, account: String },
    /// Hidden here; `account`: the VRChat account it was shown under, taken where the hide happened (F12).
    InviteHidden { id: String, at_vrchat: bool, account: Option<String> },
    /// A friend alert added or changed here (one operation per alert, never the whole list).
    WatchSet { source: String, body: Value },
    WatchGone { source: String },
}

/// A transport of any kind (the service's HTTPS client, a test's).
pub struct AnyTransport(pub Box<dyn Transport>);

impl Transport for AnyTransport {
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> anyhow::Result<(u16, Vec<u8>)> {
        self.0.call(method, path, headers, body)
    }
}

/// What an actor talks to: Orbiters over HTTPS, or a test's in-memory server.
pub(super) trait Link: Server + Send {
    /// Whether Orbiters offers devices to this member (its gate).
    fn capable(&mut self) -> Result<bool, Fail>;
    /// The device session, for the event stream (none before the first call).
    fn session(&self) -> Option<String>;
}

impl Link for Remote<AnyTransport> {
    fn capable(&mut self) -> Result<bool, Fail> {
        Remote::capable(self)
    }
    fn session(&self) -> Option<String> {
        Remote::session(self).map(str::to_string)
    }
}

#[cfg(test)]
impl Link for orbiters_sync::mem::Conn {
    fn capable(&mut self) -> Result<bool, Fail> {
        Ok(true)
    }
    fn session(&self) -> Option<String> {
        None
    }
}

/// Makes the connection of a device key (a Forget makes a new key, and so a new connection).
pub(super) type MakeLink = Box<dyn Fn(&DeviceKey) -> Box<dyn Link> + Send>;

/// Tests: what the supervisor talks to instead of Orbiters.
#[cfg(test)]
#[derive(Clone)]
pub(super) struct TestServer {
    pub(super) srv: orbiters_sync::mem::MemServer,
    pub(super) offered: Arc<AtomicBool>,
    pub(super) delay_ms: Arc<std::sync::atomic::AtomicU64>,
    /// Every call, in order: (member, what).
    pub(super) calls: Arc<Mutex<Vec<(u64, &'static str)>>>,
    /// The account's file cannot be read.
    pub(super) fail_read: Arc<AtomicBool>,
    /// The worker waits this long before it reads the account's file.
    pub(super) read_delay_ms: Arc<std::sync::atomic::AtomicU64>,
    /// How many times a worker read (or tried to read) the account's file.
    pub(super) reads: Arc<std::sync::atomic::AtomicU64>,
}

/// An actor's connection behind its fence: once the actor is retired, or the identity it was started for is no longer the
/// one signed in, every call fails at once (B1: the transport admits only the identity selected).
struct Fenced {
    inner: Box<dyn Link>,
    fence: Arc<AtomicBool>,
    ctl: Shared,
    epoch: u64,
}

macro_rules! fenced {
    ($self:ident, $call:expr) => {{
        if $self.fence.load(Ordering::SeqCst) || $self.ctl.identity_epoch() != $self.epoch {
            return Err(Fail::Stopped);
        }
        $call
    }};
}

impl Server for Fenced {
    fn log(&mut self, after: Option<u64>, mark: u64) -> Result<orbiters_sync::server::LogView, Fail> {
        fenced!(self, self.inner.log(after, mark))
    }
    fn append(&mut self, e: &[orbiters_sync::log::Entry], v: &[orbiters_sync::wire::Envelope], p: Option<&[u8; 16]>) -> Result<(), Fail> {
        fenced!(self, self.inner.append(e, v, p))
    }
    fn genesis(&mut self, e: &orbiters_sync::log::Entry, v: &orbiters_sync::wire::Envelope, op: GrantOp, code: &str) -> Result<(), Fail> {
        fenced!(self, self.inner.genesis(e, v, op, code))
    }
    fn request_code(&mut self, op: GrantOp) -> Result<(), Fail> {
        fenced!(self, self.inner.request_code(op))
    }
    fn answer_reset(&mut self, accept: bool, g: &[u8; 32], sig: &[u8; 64]) -> Result<(), Fail> {
        fenced!(self, self.inner.answer_reset(accept, g, sig))
    }
    fn envelopes(&mut self) -> Result<Vec<orbiters_sync::wire::Envelope>, Fail> {
        fenced!(self, self.inner.envelopes())
    }
    fn items(&mut self, after: u64) -> Result<orbiters_sync::server::Page, Fail> {
        fenced!(self, self.inner.items(after))
    }
    fn put(&mut self, expected: u64, item: &orbiters_sync::wire::Item, op: &str, seq: u64) -> Result<orbiters_sync::server::Put, Fail> {
        fenced!(self, self.inner.put(expected, item, op, seq))
    }
    fn pairing_open(&mut self, name: &str, platform: &str) -> Result<Session, Fail> {
        fenced!(self, self.inner.pairing_open(name, platform))
    }
    fn pairings(&mut self) -> Result<Vec<Session>, Fail> {
        fenced!(self, self.inner.pairings())
    }
    fn pairing_step(&mut self, sid: &[u8; 16], step: orbiters_sync::server::Step) -> Result<(), Fail> {
        fenced!(self, self.inner.pairing_step(sid, step))
    }
}

impl Link for Fenced {
    fn capable(&mut self) -> Result<bool, Fail> {
        fenced!(self, self.inner.capable())
    }
    fn session(&self) -> Option<String> {
        self.inner.session()
    }
}

pub(super) enum Msg {
    /// A hint that something changed (the stream's events): catch up.
    Sync,
    /// The stream opened again: read everything.
    Resync,
    /// Changes were kept in the account's notes file: write them into the engine.
    Notes,
    /// What this computer holds when the actor starts (B2): offered as start-up values only.
    Inventory(Inventory),
    /// Whether projects and the avatar worn go between the computers was switched: a turn at once.
    Shares,
    Act(Action),
    /// From the direct link (`device_link.rs`), when it runs.
    Link(crate::device_link::ToActor),
    Stop,
}

struct Handle {
    tx: mpsc::Sender<Msg>,
    projects: orbiters_project_sync::Exchange,
    /// The link's 3D views, for the presses about them: they pass the actor by ([`Controller::devices_command`]).
    reconstruction: orbiters_device_reconstruct::Exchange,
    /// The link's avatars, for Home: past the actor as well.
    avatars: orbiters_avatar_link::Exchange,
    /// The link's friends in common, for the graph (`friends_graph.rs`).
    friends: orbiters_records::friends::Exchange,
    /// "Share projects", as the actor was last told of it.
    shares: bool,
    generation: u64,
    account: String,
    /// The identity epoch it was selected for (B1: taken with the credential, never read again later).
    epoch: u64,
    /// A digest of the credential it was started with: a new credential (same member) starts a new actor (VERIFY5 B5).
    cred: String,
    /// Set when the actor is retired: its connection refuses every call from then on.
    fence: Arc<AtomicBool>,
}

/// Who a change for the other devices is made under, taken AT THE PERSON'S ACTION and carried to the note (VERIFY5 B1): the
/// member and environment ("production/42"), the identity epoch of that sign-in, and the actor running then. A note whose stamp
/// is not the current one is refused (never written into another member's mailbox).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DevicesStamp {
    pub(super) account: String,
    pub(super) epoch: u64,
    pub(super) generation: Option<u64>,
}

/// What this computer holds when an actor starts: the friend alerts (source → body) and the invites on show (with their
/// VRChat account).
#[derive(Clone, Debug, Default)]
pub(super) struct Inventory {
    watches: BTreeMap<String, Value>,
    invites: Vec<(Invite, String)>,
}

#[derive(Default)]
pub(super) struct Runtime {
    /// Legacy protocol tests drive each pairing step and start the network themselves.
    #[cfg(test)]
    pub(super) manual: bool,
    /// Tests: VRChat may be used through another device (else only its own tests see that).
    #[cfg(test)]
    pub(super) through: bool,
    /// Tests: this device's N4N0 is from before VRChat could be used through another (0.3.18-nightly.16 and earlier).
    #[cfg(test)]
    pub(super) before_through: bool,
    #[cfg(test)]
    start_network: bool,
    /// The gallery protocol tests assert the precise mailbox inventory with no VRChat client.
    #[cfg(test)]
    pictures_only: bool,
    actor: Option<Handle>,
    /// The thread of the actor started last: retiring it waits for it to end (F04, B1).
    retiring: Option<std::thread::JoinHandle<()>>,
    /// Notes that could not be kept (the disk refused): tried again with the next note and at each supervision.
    unkept: Vec<(String, String, Note)>,
    /// Tests: the notes files, in memory (by account), or real sealed files in a folder of the test's own.
    #[cfg(test)]
    notes_mem: BTreeMap<String, Vec<(String, Note)>>,
    #[cfg(test)]
    pub(super) notes_dir: Option<PathBuf>,
    /// Tests: the supervisor's Orbiters (the reference server, whether the gate offers devices, a delay on every call).
    #[cfg(test)]
    pub(super) test_server: Option<TestServer>,
    generation: u64,
    stop: bool,
    /// Whether Orbiters offers devices to the account signed in, and when that was asked: (account, offered, at).
    offered: Option<(String, bool, u64)>,
    /// The VRChat sign-ins between the devices that were not taken (batch 1239).
    pub(super) hand_overs: super::vrchat_devices::HandOvers,
    /// The friend alerts as last sent or applied here (source → body): what a local change is compared with.
    known_watches: Option<BTreeMap<String, Value>>,
    /// What was already told (requests by session, resets by genesis, states): once each.
    told: Vec<String>,
    /// An account's file that could not be read: how many times in a row, and when it is read again (VERIFY5: back-off,
    /// never a loop; "Try again" reads it at once).
    read_failed: BTreeMap<String, (u32, u64)>,
    /// The current actor's VRChat share (sync 1130 S), while its direct link runs.
    pub(super) share: Option<Arc<super::vrchat_devices::Share>>,
    /// Why VRChat is not used through another device while nobody is signed in here, as the log has it.
    pub(super) through_why: Option<super::vrchat_devices::through::WhyNot>,
    /// The VRChat notifications already told on this device (sync 1130 S, S17): the account they are of, their ids.
    pub(super) arrivals: Option<(String, super::vrchat_devices::Notified)>,
}

/// The service's HTTPS way to `/n4n0/devices`, with the member's credential.
#[cfg_attr(test, allow(dead_code))]
struct Https {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl Transport for Https {
    fn call(&self, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&[u8]>) -> anyhow::Result<(u16, Vec<u8>)> {
        let mut request = ureq::http::Request::builder().method(method).uri(format!("{}{path}", self.base)).header("Authorization", format!("Bearer {}", self.token)); // i18n: not shown (a header)
        for (k, v) in headers {
            request = request.header(*k, *v);
        }
        let mut response = self.agent.run(request.body(body.map(<[u8]>::to_vec).unwrap_or_default())?)?;
        let status = response.status().as_u16();
        let bytes = response.body_mut().with_config().limit(ANSWER_MOST).read_to_vec()?;
        Ok((status, bytes))
    }
}

#[cfg_attr(test, allow(dead_code))]
fn https(api: &orbiters_core::account::Api, token: &str) -> Https {
    let config = ureq::Agent::config_builder().http_status_as_error(false).middleware(orbiters_core::origin::guard).tls_config(orbiters_core::http_tls()).timeout_global(Some(Duration::from_secs(20))).build();
    Https { base: api.url("n4n0/devices"), token: token.to_string(), agent: config.into() }
}

// ---- The sealed file of one account ---------------------------------------------------------------------------------------

/// The devices' files are sealed by this computer's store for My devices (`orbiters_core::keystore`): Windows' DPAPI as before,
/// a Mac's keychain, Linux' Secret Service or its 0600 key file. A store that cannot be reached is an error, never "none".
/// Each read gives the version it authenticated (`Seen`), and a write or a removal happens only while the file is still that
/// version (review K01, K09): a file restored, swapped or made by another installation meanwhile is never written over.
fn sealed_read<T: serde::de::DeserializeOwned>(path: &std::path::Path, label: &[u8]) -> anyhow::Result<Option<(T, Seen)>> {
    orbiters_core::keystore::read(&*orbiters_core::keystore::devices()?, path, label)
}

fn sealed_write<T: Serialize>(path: &std::path::Path, value: &T, label: &[u8], seen: Option<Seen>) -> anyhow::Result<Seen> {
    orbiters_core::keystore::write(&*orbiters_core::keystore::devices()?, path, value, label, seen)
}

use orbiters_core::keystore::Seen;

const STATE_ENTROPY: &[u8] = b"orbiters-devices-v2"; // i18n: not shown (a seal's label)

/// One account's file: its device key (a key per account and environment: a removed or forgotten one is never used again),
/// the engine's state (verified log, key ring, mailbox, outbox, effects) and the hides still to be done at VRChat.
#[derive(Default, Serialize, Deserialize)]
struct File {
    account: String,
    key: String,
    state: Kept,
    #[serde(default)]
    intents: Vec<Intent>,
}

/// A hide made on another device where VRChat had no session: done here when this device has one of that VRChat account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Intent {
    invite: String,
    vrchat: String,
    at: u64,
    /// Kept as tried before the request to VRChat leaves: never sent twice (at most once, even across a crash).
    #[serde(default)]
    tried: bool,
}

/// Where an account's file is (sealed for this user): none in tests.
fn file_of(account: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let name: String = account.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(orbiters_core::paths::config_dir().join(format!("devices-v2-{name}.bin"))) // i18n: not shown (a file name)
}

/// An account's file: none (never made), or what it holds and the version read. Unreadable is an error, never "none" (S08): a
/// new key over an existing identity would lose it.
fn read_file(account: &str) -> Result<Option<(File, Seen)>, String> {
    let Some(path) = file_of(account) else { return Ok(None) };
    match sealed_read::<File>(&path, STATE_ENTROPY) {
        Ok(Some((f, seen))) => Ok(Some((usable(f, account)?, seen))),
        Ok(None) => Ok(None),
        Err(e) => Err(format!("{e:#}")),
    }
}

/// A file that opened is used only when it is this account's and holds a whole device key (review K02): another account's
/// file restored into this one's name, or a key that does not decode, is an error — never "none", which would make a new
/// identity and then write it over the file.
fn usable(f: File, account: &str) -> Result<File, String> {
    if f.account != account {
        return Err("the devices' file here is another account's: left as it is".into()); // i18n: not shown (the log)
    }
    if key_of(&f.key).is_none() {
        return Err("the devices' file holds no usable device key: left as it is".into()); // i18n: not shown (the log)
    }
    Ok(f)
}

/// Writes the account's file over the version `seen` (none: it is made, and only where nothing is), and keeps the new version.
fn write_file(account: &str, key: &DeviceKey, state: &Kept, intents: &[Intent], seen: &Mutex<Option<Seen>>) -> Result<(), String> {
    let Some(path) = file_of(account) else { return Ok(()) };
    let mut key_text = b64(key.to_bytes().as_ref());
    let file = File { account: account.to_string(), key: key_text.clone(), state: state.clone(), intents: intents.to_vec() };
    let mut version = seen.locked();
    let written = sealed_write(&path, &file, STATE_ENTROPY, *version).map(|v| *version = Some(v)).map_err(|e| format!("{e:#}"));
    zeroize::Zeroize::zeroize(&mut key_text);
    drop(file);
    written
}

/// The changes made here for an account's other devices, not yet in its engine's journal (B3): each with the operation id
/// given where it was made.
#[derive(Default, Serialize, Deserialize)]
struct NotesFile {
    account: String,
    notes: Vec<(String, Note)>,
}

const NOTES_ENTROPY: &[u8] = b"orbiters-devices-notes"; // i18n: not shown (a seal's label)
/// One writer of the notes files at a time (the hooks append, the actor drains).
static NOTES_LOCK: Mutex<()> = Mutex::new(());

fn notes_file_of(account: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let name: String = account.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(orbiters_core::paths::config_dir().join(format!("devices-v2-notes-{name}.bin"))) // i18n: not shown (a file name)
}

/// What a change not sent is about, for the person (VERIFY5: which friend alert, which invite).
fn about(p: &orbiters_sync::engine::Pending) -> String {
    match p.kind.as_str() {
        "alert" => p.body["name"].as_str().unwrap_or("").to_string(),
        "invite" => p.body["invite"]["from_name"].as_str().unwrap_or("").to_string(),
        _ => String::new(),
    }
}

/// A digest of a credential (never the credential itself, never logged).
fn cred_of(token: &str) -> String {
    orbiters_sync::ids::b64u(&orbiters_sync::enc::sha256(token.as_bytes())[..12])
}

fn key_of(text: &str) -> Option<DeviceKey> {
    let bytes = zeroize::Zeroizing::new(orbiters_sync::ids::from_b64u(text).ok()?);
    let secret = zeroize::Zeroizing::new(<[u8; 32]>::try_from(bytes.as_slice()).ok()?);
    Some(DeviceKey::from_bytes(&secret))
}

/// The account a snapshot is signed in to ("production/42"), and its environment's name in the signatures.
fn account_of(s: &Snapshot) -> Option<(String, Ctx)> {
    account_key(s.account.member.as_deref()?)
}

fn account_key(account: &str) -> Option<(String, Ctx)> {
    let (env, member) = account.split_once('/')?;
    Some((account.to_string(), Ctx { env: env.to_string(), member: member.parse().ok()? }))
}

/// The watch's key on every device (its local number differs from device to device).
fn watch_source(w: &Watch) -> String {
    format!("{}|{}|{}", w.account, w.friend, w.made_at) // i18n: not shown (a key)
}

fn watch_body(w: &Watch) -> Value {
    let mut v = serde_json::to_value(w).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        o.remove("id");
    }
    v
}

fn watch_map(watches: &[Watch]) -> BTreeMap<String, Value> {
    watches.iter().map(|w| (watch_source(w), watch_body(w))).collect()
}

/// The VRChat account whose list is on show here, if one is signed in.
fn shown_account(s: &Snapshot) -> Option<String> {
    match &s.launcher.source {
        Source::SignedIn { user_id, .. } => Some(user_id.clone()),
        _ => None,
    }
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

/// A press's name for the log: never its values (a typed code stays out of every log: S06).
fn label(a: &Action) -> &'static str {
    match a {
        Action::RequestCode(_) => "request code", // i18n: not shown (the log)
        Action::EnterCode(..) => "enter code", // i18n: not shown (the log)
        Action::Join => "join", // i18n: not shown (the log)
        Action::Compare(_) => "compare", // i18n: not shown (the log)
        Action::SameCode { .. } => "same code", // i18n: not shown (the log)
        Action::Add { .. } => "add", // i18n: not shown (the log)
        Action::Cancel(_) => "cancel", // i18n: not shown (the log)
        Action::Remove(_) => "remove", // i18n: not shown (the log)
        Action::Leave => "leave", // i18n: not shown (the log)
        Action::AnswerReset { .. } => "answer reset", // i18n: not shown (the log)
        Action::Forget => "forget", // i18n: not shown (the log)
        Action::Rename(_) => "rename", // i18n: not shown (the log)
        Action::Retry => "retry", // i18n: not shown (the log)
        Action::Reconstruct(_) => "reconstruction", // i18n: not shown (the log)
        Action::Projects(_) => "projects", // i18n: not shown (the log)
        Action::ProjectPictures(_) => "project pictures", // i18n: not shown (the log)
        Action::Avatar(_) => "avatar", // i18n: not shown (the log)
        Action::Pictures(_) => "pictures", // i18n: not shown (the log)
        Action::VrchatAnswer { .. } => "VRChat answer", // i18n: not shown (the log)
        Action::VrchatStop(_) => "VRChat stop", // i18n: not shown (the log)
        Action::VrchatAllow(_) => "VRChat allow", // i18n: not shown (the log)
        Action::VrchatTryAgain(_) => "VRChat again", // i18n: not shown (the log)
        Action::VrchatReset => "VRChat reset", // i18n: not shown (the log)
    }
}

/// A failure, as the person reads it.
fn fail_text(f: &Fail) -> String {
    match f {
        Fail::Unreachable => tr("Orbiters can't be reached for your devices right now.").to_string(),
        Fail::Stopped => tr("This computer could not keep the change: its disk refused the file. Free some space and try again.").to_string(),
        Fail::Conflict(_) => tr("Your devices changed meanwhile. Try again.").to_string(),
        Fail::Refused(code) => match code.as_str() {
            "grant" => tr("This code is wrong or expired. Ask for a new one."),
            "no_email" => tr("Add an email address to your Orbiters account first: the confirmation code is sent there."),
            "email_unavailable" => tr("The confirmation email can't be sent right now. Try again later."),
            "rate_limited" => tr("Too many tries at once. Wait a moment and try again."),
            "log_exists" => tr("You already have devices. Add this one from one of them."),
            "no_log" => tr("You have no devices yet. Add this one as your first device."),
            "not_joinable" => tr("This device can't be added with its current key. Press Start again on this device first."),
            "pairing_paused" => tr("Too many pairings stopped this hour. Wait a while before trying again."),
            "pairing_order" | "pairing_failed" | "pairing_required" => tr("This pairing changed while you compared codes, so it was stopped. Start again."),
            "reset_changed" => tr("Another start over was asked meanwhile. Look at it again before you answer."),
            "outbox_full" => tr("Too many changes wait to reach your other devices. They are kept until Orbiters can be reached."),
            "key_cloned" => tr("Another copy of this computer writes to your devices (a copied disk, or a backup running). This one writes nothing more: set it up again with Start again on this device."),
            "devices_full" => tr("Your devices can't take one more. Remove one first, or start over if many devices came and went."),
            _ => tr("Your devices could not be changed. Try again in a moment."),
        }
        .to_string(),
    }
}

// ---- The actor --------------------------------------------------------------------------------------------------------------

pub(super) struct Actor {
    ctl: Shared,
    account: String,
    generation: u64,
    pub(super) engine: Engine,
    link: Box<dyn Link>,
    make_link: MakeLink,
    /// Shared with the journal, which keeps them with the engine's state.
    intents: Arc<Mutex<Vec<Intent>>>,
    /// The version of the account's file this actor authenticated or wrote (review K01): written over only while it is that.
    seen: Arc<Mutex<Option<Seen>>>,
    code_for: Option<CodeOp>,
    offers: Vec<Session>,
    /// Whether Orbiters offers devices here, and when it was last asked.
    capable: Option<bool>,
    capable_at: u64,
    failures: u32,
    unreachable: bool,
    busy: bool,
    /// The journal's last write failed: changes are not kept until it works again.
    unsaved: Arc<AtomicBool>,
    /// The device session, shared with the stream's thread.
    session: Arc<Mutex<Option<String>>>,
    /// The direct link between the member's devices, while this device is a member.
    direct: Option<crate::device_link::AccountLink>,
    /// When its links' workers died lately, and how many in all.
    link_deaths: Vec<Instant>,
    link_deaths_all: u32,
    /// VRChat across the member's devices (sync 1130 S): made with the link, ended with it.
    share: Option<Arc<super::vrchat_devices::Share>>,
    /// What was done at VRChat for the other devices: read with or without a share, whatever this one's standing.
    deeds: Arc<Mutex<super::vrchat_devices::deeds::Deeds>>,
    /// When the verified log was last read from Orbiters with success (sync 1130 S: a session leaves only to a roster this
    /// fresh, S01).
    synced_at: Option<std::time::Instant>,
    /// Set when this actor is retired: its connection refuses every call (shared with its handle and its connection).
    fence: Arc<AtomicBool>,
    /// The identity epoch it was started under: once the service signs in someone else, it is not current any more (B1).
    epoch: u64,
    /// What this computer held when it started, waiting to be offered as start-up values (B2).
    inventory: Option<Inventory>,
    /// What other devices changed that waits unapplied here (no room for more hides, or the local list not saved: B3).
    held_back: usize,
    /// When this turn's sync that verified the member's devices began (the pictures' lease runs from it, B10).
    verified: Option<std::time::Instant>,
    /// Projects, and the avatars in them, are shared: what came of others goes when that ends.
    shares: bool,
    /// Whether Orbiters still offers devices here is NOT KNOWN (a gate refusal not confirmed, a capability check that failed):
    /// nothing new is applied and nothing is done outside this app until it answers yes; asked again each turn (B5).
    doubt: bool,
    /// Tests: how far this device's clock is off.
    #[cfg(test)]
    pub(super) skew: i64,
}

impl Actor {
    /// This computer's clock (in tests, shifted by the actor's skew: a device whose clock is hours off).
    fn now(&self) -> u64 {
        let now = super::unix_ms();
        #[cfg(test)]
        let now = now.saturating_add_signed(self.skew);
        now
    }

    #[allow(clippy::too_many_arguments)]
    fn new(ctl: Shared, account: String, ctx: Ctx, generation: u64, epoch: u64, fence: Arc<AtomicBool>, make_link: MakeLink, file: Option<File>, seen: Option<Seen>, session: Arc<Mutex<Option<String>>>) -> Self {
        let seen = Arc::new(Mutex::new(seen));
        let file = file.unwrap_or_default();
        let key = key_of(&file.key).unwrap_or_else(DeviceKey::generate);
        let make_link: MakeLink = {
            let (fence, c) = (fence.clone(), ctl.clone());
            Box::new(move |key: &DeviceKey| Box::new(Fenced { inner: make_link(key), fence: fence.clone(), ctl: c.clone(), epoch }) as Box<dyn Link>)
        };
        let link = make_link(&DeviceKey::from_bytes(&key.to_bytes()));
        // Hides queued by an earlier run go (a sign-out, another account, a restart: consent is per run); tried marks stay.
        let intents = Arc::new(Mutex::new(file.intents.into_iter().filter(|i| i.tried).collect::<Vec<_>>()));
        let unsaved = Arc::new(AtomicBool::new(false));
        let mut engine = Engine::new(ctx, DeviceKey::from_bytes(&key.to_bytes()), file.state);
        engine.set_journal(journal(account.clone(), key, intents.clone(), unsaved.clone(), seen.clone()));
        let deeds = super::vrchat_devices::deeds::Deeds::of(super::vrchat_devices::deeds::file_of(&account));
        Self { ctl, account, generation, engine, link, make_link, intents, seen, code_for: None, offers: Vec::new(), capable: None, capable_at: 0, failures: 0, unreachable: false, busy: false, unsaved, session, direct: None, link_deaths: Vec::new(), link_deaths_all: 0, share: None, deeds, synced_at: None, fence, epoch, inventory: None, held_back: 0, verified: None, shares: true, doubt: false, #[cfg(test)] skew: 0 }
    }

    /// Not retired and the identity it was selected for still signed in: two atomic reads, so it can be asked inside the
    /// state's own update, right where a change of a shared list is made (B1).
    fn alive(&self) -> bool {
        !self.fence.load(Ordering::SeqCst) && self.ctl.identity_epoch() == self.epoch
    }

    /// The direct link ends now, and with it the VRChat share (sync 1130 S: a follower's launcher opens its own pipeline again;
    /// nothing is given while in doubt).
    fn drop_link(&mut self) {
        self.direct = None;
        self.share = None;
        self.ctl.devices_drop_share(self.generation);
    }

    /// The link's worker is gone: the link is made again at the turn that follows, and the log says what else happened then.
    /// After [`LINK_DEATHS_MOST`] in [`LINK_DEATHS_IN`] it rests a while first.
    fn link_died(&mut self) {
        // An older link's word: the one there now runs.
        if !self.direct.as_ref().is_some_and(|l| l.died()) {
            return;
        }
        self.link_deaths_all += 1;
        self.link_deaths.retain(|t| t.elapsed() < LINK_DEATHS_IN);
        self.link_deaths.push(Instant::now());
        orbiters_core::log_warn!("the device link's worker stopped (time {n} since N4N0 started); the link is made again. Around it: {around}", n = self.link_deaths_all, around = orbiters_core::recent::within(Duration::from_secs(90))); // i18n: not shown (the log)
        self.drop_link();
    }

    /// Whether a link that died again and again rests now.
    fn link_rests(&self) -> bool {
        self.link_deaths.len() >= LINK_DEATHS_MOST && self.link_deaths.last().is_some_and(|t| t.elapsed() < LINK_REST)
    }

    /// Orbiters said yes, and nothing since put that in doubt: only then is anything new applied, or anything done outside
    /// this app (fail closed, B5).
    fn granted(&self) -> bool {
        self.capable == Some(true) && !self.doubt
    }

    /// Whether this actor is the account's current one: not retired, the identity it started under still signed in, its
    /// generation the registered one. Else it does nothing outside itself (F04, B1) — asked again before every such effect.
    fn current(&self) -> bool {
        if !self.alive() {
            return false;
        }
        let rt = self.ctl.devices.locked();
        !rt.stop && rt.actor.as_ref().is_some_and(|h| h.generation == self.generation)
    }

    /// The file, now (the hides at VRChat changed): whether it was kept.
    fn save(&mut self) -> bool {
        let intents = self.intents.locked().clone();
        match write_file(&self.account, self.engine.key(), &self.engine.st, &intents, &self.seen) {
            Ok(()) => true,
            Err(e) => {
                orbiters_core::log_warn!("devices: the devices' file could not be kept ({e})", e = e); // i18n: not shown (the log)
                self.unsaved.store(true, Ordering::SeqCst);
                false
            }
        }
    }

    /// One message; false: stop.
    pub(super) fn handle(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Stop => return false,
            Msg::Sync | Msg::Shares => {}
            // The stream opened again: everything is read again, and whether Orbiters still offers devices is asked (B5).
            Msg::Resync => {
                self.engine.resync();
                self.capable = None;
                // Whether Orbiters still offers it is asked again: nothing verified before counts until it answers (S01).
                if let Some(share) = &self.share {
                    share.deauthorize();
                }
            }
            // Its own account's notes file only (each note was stamped with its account where it was made).
            Msg::Notes => self.drain_notes(),
            Msg::Inventory(inventory) => self.inventory = Some(inventory),
            // The other devices' pictures (stream P): to the link's pictures, no request to Orbiters, nothing shown busy.
            Msg::Act(Action::Reconstruct(action)) => {
                if self.current() {
                    if let Some(direct) = &self.direct {
                        direct.reconstruction.command(action);
                    }
                }
            }
            Msg::Act(Action::Avatar(action)) => {
                if self.current() {
                    if let Some(direct) = &self.direct {
                        direct.avatars.command(action);
                    }
                }
            }
            Msg::Act(Action::Projects(action)) => {
                if self.current() {
                    if let Some(direct) = &self.direct {
                        direct.projects.command(action);
                    }
                }
            }
            Msg::Act(Action::ProjectPictures(names)) => {
                if self.current() {
                    if let Some(direct) = &self.direct {
                        direct.projects.want_pictures(names);
                    }
                }
            }
            Msg::Act(Action::Pictures(action)) => {
                if self.current() {
                    if let Some(direct) = &self.direct {
                        direct.pictures_act(action);
                    }
                }
            }
            Msg::Act(action) => {
                if self.current() {
                    self.act(action);
                }
            }
            Msg::Link(crate::device_link::ToActor::Died) => self.link_died(),
            Msg::Link(message) => {
                let now = self.now();
                if let Some(direct) = &mut self.direct {
                    direct.message(message, &mut self.engine, now);
                }
            }
        }
        true
    }

    /// The direct link, after a turn: running while the setting is on and this device is a member, with this account's key
    /// (a new key, a new link); fed with the verified roster and the others' addresses.
    fn link_turn(&mut self, now: u64) {
        // Whether this turn's sync verified the roster: used now or never (an older verification authorizes nothing).
        let verified = std::mem::take(&mut self.verified);
        let shares = { let d = &self.ctl.view().settings.devices; d.sync && d.share_projects && !matches!(self.engine.st.status, Standing::Removed | Standing::Replaced) };
        // Nothing the other computers gave stays once nothing is shared, or once this one is no longer among them.
        if std::mem::replace(&mut self.shares, shares) && !shares {
            orbiters_projects::character::packed::Folders::default().keep_only_from(&[]);
            orbiters_project_sync::pictures::keep_only_from(&crate::device_link::covers(self.engine.id()), &[]);
        }
        let on = self.ctl.view().settings.devices.sync && self.granted() && self.engine.ready() && self.current();
        #[cfg(test)]
        let on = on && {
            let rt = self.ctl.devices.locked();
            !rt.manual || rt.start_network
        };
        // A new key, or a new devices log under the same key (a start over): a new link and a new VRChat share (S06).
        let genesis = self.engine.st.chain.as_ref().map(|c| orbiters_sync::ids::b64u(&c.genesis)).unwrap_or_default();
        if !on || self.direct.as_ref().is_some_and(|l| l.id() != self.engine.id()) || self.share.as_ref().is_some_and(|s| s.key.genesis != genesis) {
            self.direct = None;
        }
        if !on || (self.direct.is_none() && self.link_rests()) {
            return;
        }
        if self.direct.is_none() {
            // The share this replaces is retired for good BEFORE the registry changes (round 6, blocker B).
            if let Some(old) = self.share.take() {
                old.retire();
            }
            let tx = self.ctl.devices.locked().actor.as_ref().filter(|h| h.generation == self.generation).map(|h| h.tx.clone());
            let Some(tx) = tx else { return };
            // VRChat across the member's devices (sync 1130 S): its handlers answer only while sync is on.
            let share = {
                let tx = Mutex::new(tx.clone());
                let wake = Box::new(move || {
                    let _ = tx.locked().send(Msg::Sync);
                });
                let genesis = self.engine.st.chain.as_ref().map(|c| c.genesis);
                super::vrchat_devices::Share::new(&self.ctl, &self.account, self.generation, self.fence.clone(), self.epoch, self.engine.id(), self.engine.key().to_bytes(), self.engine.ctx.clone(), genesis, wake, self.deeds.clone())
            };
            let tx = Mutex::new(tx);
            let wake: crate::device_link::Wake = Arc::new(move |m| {
                let _ = tx.locked().send(Msg::Link(m));
            });
            // A share made after Orbiters said yes (and nothing in doubt since) starts with that yes (round 5).
            if self.capable == Some(true) && !self.doubt {
                share.capable_now(share.share_generation());
            }
            self.direct = crate::device_link::AccountLink::start(&self.engine, wake, share.handlers());
            if let Some(direct) = &self.direct {
                self.engine.on_roster(direct.narrower());
                share.attach(direct.background(), direct.watch(), direct.relays_off(), direct.lent());
                self.share = Some(share.clone());
                let mut rt = self.ctl.devices.locked();
                if let Some(h) = rt.actor.as_mut().filter(|h| h.generation == self.generation) {
                    h.projects = direct.projects.clone();
                    h.reconstruction = direct.reconstruction.clone();
                    h.avatars = direct.avatars.clone();
                    h.friends = direct.friends.clone();
                }
                let before = rt.actor.as_ref().is_some_and(|h| h.generation == self.generation).then(|| rt.share.replace(share)).flatten();
                drop(rt);
                // One left by this actor before a restart ends outside the lock (retired first).
                if let Some(before) = &before {
                    before.retire();
                }
                drop(before);
            } else {
                // A start that failed: its share is retired too (anything that got hold of it decides nothing).
                share.retire();
            }
        }
        if let Some(direct) = &mut self.direct {
            direct.turn(&self.engine, now);
            let view = self.ctl.view();
            // Picture work is bound to this actor: its fence, the identity it started under and its generation (B07).
            let (ctl, fence, epoch, generation) = (self.ctl.clone(), self.fence.clone(), self.epoch, self.generation);
            let current: crate::device_pictures::Current = Arc::new(move || {
                if fence.load(Ordering::SeqCst) || ctl.identity_epoch() != epoch {
                    return false;
                }
                let rt = ctl.devices.locked();
                !rt.stop && rt.actor.as_ref().is_some_and(|h| h.generation == generation)
            });
            if let Some(user) = super::social::account_of(&view).map(str::to_owned) {
                if let Some(at) = verified {
                    let ctl = self.ctl.clone();
                    let active = current.clone();
                    let account = user.clone();
                    let game = self.ctl.clone();
                    direct.history_turn(user, at, Arc::new(move || active() && super::social::account_of(&ctl.view()) == Some(account.as_str())), Arc::new(move || game.copies_wait()));
                }
            } else {
                direct.history.stop();
            }
            if let Some(at) = verified {
                // (Whom the person stopped sharing VRChat with has no part in this either.)
                let stopped = self.share.as_ref().map(|s| s.refused()).unwrap_or_default();
                let mut others: Vec<String> = self.engine.roster().into_iter().filter(|d| *d != self.engine.id()).map(|d| d.to_string()).filter(|d| !stopped.contains(d)).collect();
                others.sort_unstable();
                self.ctl.friends_given_by(others);
                let share = self.share.as_ref().map(Arc::downgrade).unwrap_or_default();
                direct.friends_turn(at, self.ctl.friends_host(current.clone(), Arc::new(move |computer| share.upgrade().is_some_and(|s| !s.refused().contains(computer)))));
            }
            let ctl = self.ctl.clone();
            let active = current.clone();
            let project_ctl = self.ctl.clone();
            let game = self.ctl.clone();
            let (pictures_ctl, pictures_link, pictures_on) = (self.ctl.clone(), direct.projects.clone(), current.clone());
            direct.projects_turn(&self.engine, view.settings.devices.sync && view.settings.devices.share_projects, verified, Arc::new(move || {
                let view = project_ctl.view();
                view.settings.devices.sync && view.settings.devices.share_projects && active()
            }), Arc::new(move || game.copies_wait()), Arc::new(move || {
                if pictures_on() {
                    pictures_ctl.devices_project_picture_came(generation, &pictures_link)
                }
            }));
            let (avatar_ctl, avatars_on, game) = (self.ctl.clone(), current.clone(), self.ctl.clone());
            let (shown, link, active, worn, wearer) = (self.ctl.clone(), direct.avatars.clone(), current.clone(), self.ctl.clone(), self.ctl.clone());
            direct.avatars_turn(view.settings.devices.sync && view.settings.devices.share_projects, verified, Arc::new(move || {
                let view = avatar_ctl.view();
                view.settings.devices.sync && view.settings.devices.share_projects && avatars_on()
            }), Arc::new(move || game.copies_wait()), Arc::new(move || crate::parts::public_avatars::worn_now(&worn.view()).map(str::to_string)), Arc::new(move || crate::parts::public_avatars::wearer(&wearer.view())), Arc::new(move || {
                // Straight into the view, as a 3D view's: the actor may be waiting for Orbiters.
                if active() {
                    shown.devices_avatar_shown(generation, &link)
                }
            }));
            direct.pictures_turn(&self.engine, view.settings.devices.sync, view.settings.devices.keep_copies, current.clone(), Arc::new(move || ctl.copies_wait()));
            direct.reconstruction_turn(&self.engine, verified, current, self.ctl.clone(), self.generation);
            // Serving the pictures needs the roster verified by this turn's sync (B10).
            if let Some(at) = verified {
                direct.roster_verified(at);
            }
        }
    }

    /// VRChat across the member's devices (sync 1130 S), after the link's turn: the share's turn while the link runs; when it
    /// stops, the share's last turn (a host says goodbye) and its end.
    fn vrchat_turn(&mut self, now: u64) {
        #[cfg(test)]
        if self.ctl.devices.locked().pictures_only {
            return;
        }
        let Some(share) = self.share.clone() else {
            // No link: no share of this actor's is left registered (one of an actor before a restart included).
            if self.direct.is_none() {
                self.ctl.devices_drop_share(self.generation);
            }
            return;
        };
        let me = self.engine.id();
        let names = self.names();
        let roster = self
            .engine
            .roster()
            .into_iter()
            .filter(|d| *d != me)
            .map(|d| {
                let (name, platform) = names.get(&d.to_string()).cloned().unwrap_or_default();
                (d, super::vrchat_devices::Peer { name: super::vrchat_devices::clean_name(&name), platform })
            })
            .collect();
        let link_runs = self.direct.is_some();
        // The roster counts as verified only while this device is a member that read the log this turn or lately.
        let verified = self.synced_at.filter(|_| self.engine.ready());
        share.turn(super::vrchat_devices::TurnOf { engine: &mut self.engine, server: &mut *self.link, now, link_runs, verified, roster });
        if !link_runs {
            self.share = None;
            self.ctl.devices_drop_share(self.generation);
        }
    }

    /// A device's name and platform as it published them itself (S03: a record about another device is not believed).
    fn names(&self) -> BTreeMap<String, (String, String)> {
        self.engine
            .st
            .slots
            .iter()
            .filter(|(k, _)| k.starts_with("device/"))
            .filter_map(|(_, s)| {
                let r = s.record.as_ref()?;
                (s.writer.map(|w| w.to_string()).as_deref() == Some(r.source.as_str())).then(|| (r.source.clone(), (r.body["name"].as_str().unwrap_or("").to_string(), r.body["platform"].as_str().unwrap_or("").to_string())))
            })
            .collect()
    }

    /// A change made here (`op`: its id, given where it was made), into the outbox, judged against what the item WILL hold
    /// (what is held with what waits applied: F12). In the engine's journal when this answers Ok (F07).
    fn note(&mut self, op: &str, note: Note) -> Result<(), Fail> {
        let now = self.now();
        note_into(&mut self.engine, op, note, now)
    }

    /// The changes kept in this account's notes file, into the engine's journal, in order. What a batch wrote and WHICH NOTES
    /// IT CONSUMED — a note that changed nothing included — are kept in one journal write; only then are they dropped from the
    /// notes (B3: a note read again after a crash is never judged again against a later value). The disk refusing, or no room
    /// in the outbox: the rest waits in the notes. A change refused for good (too large) is said and consumed.
    fn drain_notes(&mut self) {
        if !self.current() || self.capable == Some(false) {
            return;
        }
        let notes = match self.ctl.devices_notes_of(&self.account) {
            Ok(notes) => notes,
            Err(e) => {
                orbiters_core::log_warn!("devices: the notes file could not be read ({e}); tried again later", e = e); // i18n: not shown (the log)
                return;
            }
        };
        if notes.is_empty() {
            return;
        }
        let live: Vec<String> = notes.iter().map(|(op, _)| op.clone()).collect();
        let now = self.now();
        let batch = self.engine.atomically(|e| {
            e.prune_consumed(&live);
            let mut said = None;
            for (op, note) in notes {
                if e.consumed(&op) {
                    continue;
                }
                match note_into(e, &op, note, now) {
                    Ok(()) => e.mark_consumed(&op),
                    Err(f) => {
                        orbiters_core::log_warn!("devices: a change could not be queued ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
                        let waits = matches!(&f, Fail::Stopped) || matches!(&f, Fail::Refused(c) if c == "outbox_full");
                        said = Some(f);
                        if waits {
                            break;
                        }
                        e.mark_consumed(&op);
                    }
                }
            }
            Ok(said)
        });
        let said = match batch {
            Ok(said) => {
                let done: Vec<String> = live.iter().filter(|op| self.engine.consumed(op)).cloned().collect();
                self.ctl.devices_drop_notes(&self.account, &done);
                said
            }
            Err(f) => Some(f),
        };
        if let Some(f) = said {
            if self.current() {
                self.ctl.devices_says(self.epoch, NoticeKind::Error, fail_text(&f));
            }
        }
    }

    /// What this computer held when the actor started, offered as start-up values once this device is a member: written only
    /// where the mailbox never had the item, so a deletion or edit made elsewhere is never undone by it (B2).
    fn seed_inventory(&mut self, now: u64) {
        if !self.engine.ready() {
            return;
        }
        let Some(inventory) = self.inventory.take() else { return };
        let mut values: Vec<(&str, String, Value, u64)> = inventory.watches.into_iter().map(|(source, body)| ("alert", source, body, LONG_TTL)).collect();
        values.extend(inventory.invites.into_iter().map(|(invite, account)| ("invite", invite.id.clone(), json!({ "account": account, "invite": invite }), INVITE_TTL)));
        for (kind, source, body, ttl) in values {
            if let Err(f) = self.engine.seed(&Engine::op_id(), kind, &source, body, ttl, now) {
                orbiters_core::log_warn!("devices: a start-up value could not be queued ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
            }
        }
    }

    /// Whether a refusal says Orbiters stopped offering devices here (its gate answers as a route that does not exist): asked
    /// again at once, and if so, this actor stops (B5).
    fn withdrawn_by(&mut self, f: &Fail) -> bool {
        if !matches!(f, Fail::Refused(c) if c == "not_found" || c == "gate") {
            return false;
        }
        // The capability is in doubt from here until Orbiters answers: the VRChat share's authorization ends first (round 5,
        // blocker 4: every transition to an unknown capability).
        let asked = self.share.as_ref().map(|share| share.deauthorize());
        match self.link.capable() {
            Ok(false) => {
                self.withdraw();
                true
            }
            Ok(true) => {
                if let (Some(share), Some(asked)) = (&self.share, asked) {
                    share.capable_now(asked);
                }
                false
            }
            // Not known: nothing new applied, nothing done outside, until it says yes (fail closed, B5).
            Err(_) => {
                self.doubt = true;
                self.drop_link();
                false
            }
        }
    }

    /// Orbiters withdrew the offer: this actor stops now, with its direct link, and applies nothing more; nothing kept on this
    /// computer is removed (the supervisor shows My devices as not offered and asks again later) (B5).
    fn withdraw(&mut self) {
        orbiters_core::log_info!("devices: Orbiters no longer offers devices to this account; stopped"); // i18n: not shown (the log)
        self.capable = Some(false);
        self.direct = None;
        self.share = None;
        self.ctl.devices_drop_share(self.generation);
        self.inventory = None;
        self.show();
        {
            let mut rt = self.ctl.devices.locked();
            rt.offered = Some((self.account.clone(), false, self.now()));
            if rt.actor.as_ref().is_some_and(|h| h.generation == self.generation) {
                rt.actor = None;
            }
        }
        self.fence.store(true, Ordering::SeqCst);
        self.ctl.rests.wake_all();
    }

    /// One turn: the capability, the log and keys, the mailbox, pairings, what waits, the effects, the hides at VRChat; then the
    /// view.
    pub(super) fn turn(&mut self) {
        if !self.current() {
            return;
        }
        let now = self.now();
        // Asked at the start, hourly, after every reconnect, and at every turn while in doubt (B5).
        // ...and whenever the VRChat share lost its clearance elsewhere (the supervisor's own ask): it is reopened only by a yes
        // to an ask begun after that (round 6).
        let share_unsure = self.share.as_ref().is_some_and(|s| s.needs_capability());
        if self.capable.is_none() || self.doubt || share_unsure || now.saturating_sub(self.capable_at) > CAPABILITY_EVERY_MS {
            // Asked again (at the start, hourly, after a reconnect, in doubt): the VRChat share's authorization ends until the
            // yes (round 5, blocker 4).
            let asked = self.share.as_ref().map(|share| share.deauthorize());
            match self.link.capable() {
                Ok(true) => {
                    self.capable = Some(true);
                    self.capable_at = now;
                    self.doubt = false;
                    if let (Some(share), Some(asked)) = (&self.share, asked) {
                        share.capable_now(asked);
                    }
                }
                Ok(false) => {
                    self.withdraw();
                    return;
                }
                // Not known (offline, a broken answer): fail closed — what is here stays, nothing new is applied, nothing is
                // done outside, and it resumes by itself at the first yes (B5).
                Err(_) => {
                    self.doubt = true;
                    self.drop_link();
                    self.unreachable = true;
                    self.failures += 1;
                    self.show();
                    return;
                }
            }
        }
        let was = self.engine.st.status;
        let before = self.engine.roster();
        // The observation's own time: when this read of the log began (S01); the roster this sync verifies is obtained no
        // earlier than now: the lease of the pictures runs from here too (B10).
        let reading = std::time::Instant::now();
        let result = (|| -> Result<(), Fail> {
            self.engine.sync(&mut *self.link, now)?;
            #[cfg(test)]
            let manual = self.ctl.devices.locked().manual;
            #[cfg(not(test))]
            let manual = false;
            if manual {
                self.engine.pair_advance(&mut *self.link, now)?;
            } else {
                let name = name_of(&self.ctl.view().settings.devices.name);
                self.engine.automatic(&mut *self.link, &name, platform(), now)?;
            }
            self.engine.flush_batch(&mut *self.link, now, 3)
        })();
        let limited = matches!(&result, Err(Fail::Refused(c)) if c == "rate_limited");
        match result {
            Ok(()) => {
                self.failures = 0;
                self.unreachable = false;
                self.verified = Some(reading);
                self.synced_at = Some(reading);
            }
            Err(Fail::Unreachable) => {
                self.failures += 1;
                self.unreachable = true;
            }
            Err(Fail::Stopped) if self.fence.load(Ordering::SeqCst) => return,
            Err(Fail::Stopped) => self.unsaved.store(true, Ordering::SeqCst),
            Err(f) => {
                if self.withdrawn_by(&f) {
                    return;
                }
                // In doubt now: nothing more this turn, nothing written until a yes (VERIFY5 B5).
                if self.doubt {
                    self.show();
                    return;
                }
                // Too many requests in a burst (the first set-up's own writes, each heard back): it waits and goes on by itself.
                if matches!(&f, Fail::Refused(code) if code == "rate_limited") {
                    self.failures += 1;
                    orbiters_core::log_info!("devices: Orbiters asks to wait a moment"); // i18n: not shown (the log)
                } else {
                    orbiters_core::log_warn!("devices: {f}", f = Cause::of(&f)); // i18n: not shown (the log)
                }
            }
        }
        self.drain_notes();
        self.seed_inventory(now);
        if self.engine.ready() && !limited {
            self.publish_self(now);
            self.offers = match self.engine.offers(&mut *self.link) {
                Ok(offers) => offers,
                Err(f) => {
                    if self.withdrawn_by(&f) {
                        return;
                    }
                    Vec::new()
                }
            };
            if let Err(f) = self.engine.flush_batch(&mut *self.link, now, 3) {
                if matches!(&f, Fail::Refused(c) if c == "rate_limited") {
                    self.failures += 1;
                    orbiters_core::log_info!("devices: Orbiters asked to wait while publishing"); // i18n: not shown (the log)
                }
                if self.withdrawn_by(&f) {
                    return;
                }
            }
        } else {
            self.offers.clear();
        }
        self.deliver();
        self.trackers_turn(now);
        self.do_intents(now);
        self.link_turn(now);
        self.vrchat_turn(now);
        *self.session.locked() = self.link.session();
        if was == Standing::Member && self.engine.ready() && self.current() {
            for id in self.engine.roster().difference(&before) {
                let name = self.names().get(&id.to_string()).map(|n| n.0.clone())
                    .or_else(|| self.engine.st.pairings.iter().find(|p| p.new_device == *id).map(|p| p.name.clone()))
                    .unwrap_or_else(|| id.to_string()[..6].to_string());
                let text = fill(&tr("{name} joined your devices. You can remove it in Settings under My devices."), &[("name", &super::vrchat_devices::clean_name(&name))]);
                self.ctl.devices_says(self.epoch, NoticeKind::Info, text);
            }
        }
        self.tell(was);
        self.show();
    }

    /// The effects waiting (what other devices changed, and what this device's own writes ended as): applied here, then
    /// acknowledged — by the current actor only; another leaves them in the file for the next one (F04, F06).
    fn deliver(&mut self) {
        if !self.current() {
            return;
        }
        // Fail closed (B5): nothing new applied while it is not known that Orbiters still offers it.
        if !self.granted() {
            self.held_back = self.engine.effects().len();
            return;
        }
        let effects = self.engine.effects().to_vec();
        if effects.is_empty() {
            self.held_back = 0;
            return;
        }
        // Acknowledged only once applied for good: the local list saved, the hides kept (with the acknowledgement: the journal
        // writes both). What is not stays, shown as waiting, and is applied again at the next turn (B3).
        let applied = match self.apply(&effects) {
            Ok(n) => n,
            Err(e) => {
                orbiters_core::log_warn!("devices: changes from the other devices could not be kept here ({e})", e = e); // i18n: not shown (the log)
                0
            }
        };
        self.held_back = effects.len() - applied;
        if let Err(f) = self.engine.ack_effects(applied) {
            orbiters_core::log_warn!("devices: the applied changes could not be kept ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
        }
    }

    /// Body trackers (`orbiters_trackers::record`): where each is worn and the person's height, the same on each of their computers. Each
    /// item is written over the version just read alone; one that changed meanwhile waits for the next turn.
    fn trackers_turn(&mut self, now: u64) {
        use orbiters_trackers::record::KIND;
        if !self.granted() || !self.engine.ready() || !self.current() || !self.ctl.view().settings.devices.sync {
            return;
        }
        let mut items: Vec<String> = self.engine.records(KIND).iter().map(|r| r.source.clone()).collect();
        items.extend(self.ctl.trackers_items());
        if items.is_empty() {
            return;
        }
        let soon = self.engine.time(now) + LONG_TTL / 2;
        let stored = items
            .into_iter()
            .map(|item| {
                let slot = self.engine.slot(KIND, &item);
                let record = slot.and_then(|s| s.record.as_ref());
                let stored = super::trackers::Stored {
                    version: slot.map_or(0, |s| s.version),
                    body: record.map(|r| r.body.clone()),
                    deleted: record.is_some_and(|r| r.deleted),
                    old: slot.is_some_and(|s| s.expires_at < soon),
                };
                (item, stored)
            })
            .collect();
        let ctl = self.ctl.clone();
        ctl.trackers_meet(&stored, |w| match self.engine.put_if(&mut *self.link, KIND, &w.item, w.body.clone(), w.deleted, LONG_TTL, w.over, now) {
            Ok(written) => written,
            Err(f) => {
                orbiters_core::log_warn!("devices: what is known of the trackers could not be told ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
                false
            }
        });
    }

    /// This device's name and platform, as the others show it (an item `device` about itself).
    fn publish_self(&mut self, now: u64) {
        let name = name_of(&self.ctl.view().settings.devices.name);
        let me = self.engine.id().to_string();
        let body = json!({ "name": name, "platform": platform() });
        if self.engine.effective("device", &me).is_some_and(|r| r.body == body) {
            return;
        }
        if let Err(f) = self.engine.write(&Engine::op_id(), "device", &me, body, false, LONG_TTL, now) {
            orbiters_core::log_warn!("devices: the device's name could not be queued ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
        }
    }

    /// What other devices wrote, applied here in order: how many were. A hide to do at VRChat with no room left stops there
    /// (back-pressure: the rest waits, B3); the local list of friend alerts not saved is an error (nothing acknowledged).
    /// Each effect outside this actor is done only while it is current (B1).
    fn apply(&mut self, changes: &[Change]) -> Result<usize, String> {
        let ctl = self.ctl.clone();
        let hide_at_vrchat = ctl.view().settings.devices.hide_at_vrchat;
        let mut boops = Vec::new();
        let mut n = 0;
        for change in changes {
            if let Some(record) = &change.record {
                match change.kind.as_str() {
                    "dismissed" => {
                        if let Some(id) = record.source.strip_prefix("boop:") {
                            boops.push(id.to_string());
                        }
                    }
                    // Hidden at VRChat by this device too only when the person said so (off by default): otherwise it is hidden
                    // in Orbiters here (the list below) and nothing goes to VRChat from a device where nobody acted.
                    "invite" if hide_at_vrchat && record.deleted && !record.body["at_vrchat"].as_bool().unwrap_or(false) => {
                        if let Some(vrchat) = record.body["account"].as_str() {
                            let mut intents = self.intents.locked();
                            if !intents.iter().any(|i| i.invite == record.source) {
                                if intents.len() >= INTENTS_MOST {
                                    orbiters_core::log_warn!("devices: too many hides wait for VRChat; the next changes wait"); // i18n: not shown (the log)
                                    break;
                                }
                                intents.push(Intent { invite: record.source.clone(), vrchat: vrchat.to_string(), at: self.now(), tried: false });
                            }
                        }
                    }
                    _ => {}
                }
            }
            n += 1;
        }
        let applied = &changes[..n];
        if !self.current() {
            return Ok(0);
        }
        // Kept put away here for good, or nothing is acknowledged (B3).
        if !boops.is_empty() && !ctl.launcher_dismissed_elsewhere(&boops) {
            return Err("the put-away boops could not be kept".into()); // i18n: not shown (the log)
        }
        if !self.current() {
            return Ok(0);
        }
        self.merge_invites();
        self.merge_watches(applied)?;
        Ok(n)
    }

    /// The invites other devices received for the VRChat account on show here, in its list; the hidden ones out of it.
    fn merge_invites(&self) {
        if !self.current() {
            return;
        }
        let records = self.engine.records("invite");
        let hidden: Vec<String> = records.iter().filter(|r| r.deleted).map(|r| r.source.clone()).collect();
        let live: Vec<(String, Invite)> = records.iter().filter(|r| !r.deleted).filter_map(|r| Some((r.body["account"].as_str()?.to_string(), serde_json::from_value(r.body["invite"].clone()).ok()?))).collect();
        if self.ctl.view().launcher.invites.iter().any(|i| hidden.contains(&i.id)) {
            self.ctl.forget_launcher(|l| l.invites.retain(|i| !hidden.contains(&i.id)));
        }
        if let Some(account) = shown_account(&self.ctl.view()) {
            let theirs: Vec<Invite> = live.into_iter().filter(|(whose, _)| *whose == account).map(|(_, i)| i).collect();
            if !theirs.is_empty() && self.current() {
                self.ctl.publish_invites_from_devices(&account, &theirs, &|| self.alive());
            }
        }
    }

    /// The friend alerts other devices changed: one list everywhere. An alert that only expired from the mailbox stays here.
    /// The list is saved whether or not the one in memory changed (a retry after a failed save finds it changed already: B3);
    /// an error when it could not be.
    fn merge_watches(&self, changes: &[Change]) -> Result<(), String> {
        let changed: Vec<_> = changes.iter().filter(|c| c.kind == "alert").filter_map(|c| c.record.clone()).collect();
        if changed.is_empty() {
            return Ok(());
        }
        let ctl = &self.ctl;
        ctl.friend_watch_load();
        if !self.current() {
            return Err("not the current actor".into()); // i18n: not shown (the log)
        }
        let mut kept = None;
        // Checked inside the state's update, where the shared list changes (B1).
        ctl.update_if(|s| {
            if !self.alive() {
                return false;
            }
            let mut watches = s.friend_watch.watches.clone();
            for record in &changed {
                let at = watches.iter().position(|w| watch_source(w) == record.source);
                if record.deleted {
                    if let Some(at) = at {
                        watches.remove(at);
                    }
                    continue;
                }
                let mut body = record.body.clone();
                body["id"] = json!(0);
                let Ok(mut theirs) = serde_json::from_value::<Watch>(body) else { continue };
                match at {
                    Some(at) => {
                        theirs.id = watches[at].id;
                        watches[at] = theirs;
                    }
                    None => {
                        theirs.id = watches.iter().map(|w| w.id).max().unwrap_or(0) + 1;
                        watches.push(theirs);
                    }
                }
            }
            kept = Some((watches.clone(), super::friend_watch::friend_watch_ticket()));
            if watches == s.friend_watch.watches {
                return false;
            }
            s.friend_watch.watches = watches;
            true
        });
        // What was applied is known: never written back as a change of this device's.
        // Only the alerts these changes are about (VERIFY5 B3: a change made here meanwhile keeps its own comparison).
        let now = watch_map(&kept.as_ref().map(|(w, _)| w.clone()).unwrap_or_default());
        if let Some(known) = ctl.devices.locked().known_watches.as_mut() {
            for record in &changed {
                match now.get(&record.source) {
                    Some(body) if !record.deleted => {
                        known.insert(record.source.clone(), body.clone());
                    }
                    _ => {
                        known.remove(&record.source);
                    }
                }
            }
        }
        // The list as it is NOW is written (in order with every other save of it: a later local change is never overwritten by
        // this one's older copy; B1).
        match kept {
            Some((watches, ticket)) => ctl.friend_watch_keep(&watches, ticket),
            None => Err("not the current actor".into()), // i18n: not shown (the log)
        }
    }

    /// Hides made elsewhere, done AT VRCHAT by this device too — only when the person switched that on (off by default), only by
    /// the current actor while Orbiters is known to offer devices (fail closed: unknown or withdrawn, nothing is sent), for the
    /// VRChat account the hide was made under, and AT MOST ONCE: kept as tried before the request leaves, never sent again,
    /// whatever its outcome. With the switch off what waits is dropped (nothing is sent to VRChat from a device where nobody
    /// acted). Given up after the invite's life.
    fn do_intents(&mut self, now: u64) {
        if self.intents.locked().is_empty() || !self.current() {
            return;
        }
        // Consent and the VRChat account: switched off, or the VRChat account signed in here is not the hide's (another one,
        // or none), and what waits goes at once — only the marks of hides already tried stay, so none is ever sent twice
        // (VERIFY5, the switch on).
        let on = self.ctl.view().settings.devices.hide_at_vrchat;
        let vrchat = self.ctl.devices_vrchat_now();
        let before = self.intents.locked().len();
        self.intents.locked().retain(|i| i.tried || (on && Some(&i.vrchat) == vrchat.as_ref()));
        if self.intents.locked().len() != before {
            self.save();
        }
        if !on || !self.granted() {
            return;
        }
        let waiting: Vec<Intent> = self.intents.locked().iter().filter(|i| !i.tried).cloned().collect();
        for intent in waiting {
            if !self.current() || !self.granted() || !self.ctl.launcher_can_hide_at_vrchat(&intent.vrchat) {
                continue;
            }
            // Tried, kept, then sent: a crash between never sends it twice; the mark stays for the invite's life, so the same
            // hide read again (an effect not acknowledged yet) never makes another (VERIFY5).
            if let Some(i) = self.intents.locked().iter_mut().find(|i| i.invite == intent.invite) {
                i.tried = true;
            }
            if !self.save() {
                return;
            }
            // Admitted inside VRChat's client lock, just before it leaves: still switched on, this actor still current and
            // granted, the same VRChat account signed in.
            let (ctl, generation, epoch, account) = (self.ctl.clone(), self.generation, self.epoch, intent.vrchat.clone());
            let fence = self.fence.clone();
            let admit = move || {
                !fence.load(Ordering::SeqCst)
                    && ctl.identity_epoch() == epoch
                    && ctl.devices.locked().actor.as_ref().is_some_and(|h| h.generation == generation)
                    && ctl.view().settings.devices.hide_at_vrchat
            };
            let _ = &account;
            let sent = self.granted() && self.ctl.launcher_hide_at_vrchat_if(&intent.invite, Some(&intent.vrchat), &admit);
            if sent {
                if let Err(f) = self.note(&Engine::op_id(), Note::InviteHidden { id: intent.invite.clone(), at_vrchat: true, account: Some(intent.vrchat.clone()) }) {
                    orbiters_core::log_warn!("devices: a hide done at VRChat could not be queued ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
                }
            }
        }
        let before = self.intents.locked().len();
        self.intents.locked().retain(|i| now.saturating_sub(i.at) < INVITE_TTL);
        if self.intents.locked().len() != before {
            self.save();
        }
    }

    /// A press.
    fn act(&mut self, action: Action) {
        if !self.current() {
            return;
        }
        let now = self.now();
        self.busy = true;
        self.show();
        let name = name_of(&self.ctl.view().settings.devices.name);
        let id = |text: &str| text.parse::<DeviceId>().map_err(|_| Fail::Refused("bad_request".into()));
        let sid = |text: &str| sid_of(text).ok_or(Fail::Refused("bad_request".into()));
        let mut code_for = self.code_for;
        // Sync 1130 S, round 6: the press's scope, captured now (root cause A); a removal, leaving, starting over or forgetting
        // fences the VRChat share BEFORE the server is asked (blocker A): no hand-off to that device, or to anyone.
        let scope = self.share.as_ref().map(|s| s.scope_now());
        if let Some(share) = &self.share {
            match &action {
                Action::Remove(d) => share.removing(d),
                Action::Leave | Action::AnswerReset { .. } | Action::EnterCode(..) | Action::Forget => share.fence_all(),
                _ => {}
            }
        }
        let result = {
            let link = &mut *self.link;
            let e = &mut self.engine;
            match &action {
                Action::RequestCode(op) => e.request_code(link, grant(*op)).map(|_| code_for = Some(*op)),
                Action::EnterCode(op, code) => e.genesis(link, grant(*op), code.trim(), now).map(|_| code_for = None),
                Action::Join => e.pair_open(link, &name, platform(), now),
                Action::Compare(s) => sid(s).and_then(|s| e.pair_compare(link, &s, now)),
                Action::SameCode { sid: s, code } => sid(s).and_then(|s| e.pair_same_code(link, &s, code)),
                Action::Add { sid: s, code } => sid(s).and_then(|s| e.pair_add(link, &s, code, now)),
                Action::Cancel(s) => sid(s).and_then(|s| e.pair_cancel(link, &s, now)),
                Action::Remove(d) => id(d).and_then(|d| e.remove(link, &d, now)),
                Action::Leave => e.leave(link, now),
                Action::AnswerReset { accept, genesis } => hash_of(genesis).ok_or(Fail::Refused("bad_request".into())).and_then(|g| e.answer_reset(link, *accept, &g)),
                Action::Forget | Action::Rename(_) | Action::Retry | Action::Pictures(_) | Action::Projects(_) | Action::ProjectPictures(_) | Action::Avatar(_) | Action::Reconstruct(_) => Ok(()),
                Action::VrchatAnswer { question, code, account, consent } => {
                    if let (Some(share), Some(scope)) = (&self.share, &scope) {
                        share.answer(scope, question, code, account, *consent);
                    }
                    Ok(())
                }
                Action::VrchatReset => {
                    if let (Some(share), Some(scope)) = (&self.share, &scope) {
                        share.reset_store(scope);
                    }
                    Ok(())
                }
                Action::VrchatTryAgain(_) => {
                    if let Some(share) = &self.share {
                        share.try_again();
                    }
                    Ok(())
                }
                Action::VrchatStop(device) => {
                    if let (Some(share), Some(scope)) = (&self.share, &scope) {
                        share.revoke(scope, device);
                    }
                    Ok(())
                }
                Action::VrchatAllow(device) => {
                    if let (Some(share), Some(scope)) = (&self.share, &scope) {
                        share.allow(scope, device);
                    }
                    Ok(())
                }
            }
        };
        self.code_for = code_for;
        match &action {
            Action::Forget => self.forget(),
            Action::Leave if result.is_ok() => {
                self.deeds.locked().end();
            }
            Action::Rename(_) | Action::Retry => {
                self.engine.resync();
                self.capable = None;
                self.failures = 0;
                // (The turn this press ends with asks Orbiters again, and that ask ends the VRChat share's clearance first.)
            }
            _ => {}
        }
        self.busy = false;
        if let Err(f) = result {
            if self.withdrawn_by(&f) {
                return;
            }
            orbiters_core::log_warn!("devices: {action}: {f}", action = orbiters_core::app_log::Word(label(&action)), f = Cause::of(&f)); // i18n: not shown (the log)
            if self.current() {
                self.ctl.devices_says(self.epoch, NoticeKind::Error, fail_text(&f));
            }
        }
        self.turn();
    }

    /// Out of a stopped or removed state, by the person's choice: a new key, nothing kept of this account here. Only the file
    /// this actor read or wrote is removed (review K09); when it cannot be, nothing is reset and the person is told.
    fn forget(&mut self) {
        let refused = |actor: &Self, what: String| {
            orbiters_core::log_warn!("devices: {what}; nothing was reset", what = what); // i18n: not shown (the log)
            if actor.current() {
                actor.ctl.devices_says(actor.epoch, NoticeKind::Error, fail_text(&Fail::Stopped));
            }
        };
        // The earlier key's notes go FIRST, before any new key exists (review H2-N): none of them can be read and queued under the
        // new one; when they cannot be removed, nothing is reset and the person is told.
        if let Err(e) = self.ctl.devices_clear_notes(&self.account) {
            return refused(self, format!("the notes could not be removed ({e})")); // i18n: not shown (the log)
        }
        let seen = *self.seen.locked();
        if let (Some(path), Some(seen)) = (file_of(&self.account), seen) {
            if let Err(e) = orbiters_core::keystore::remove(&path, seen) {
                return refused(self, format!("the devices' file could not be removed ({e:#})")); // i18n: not shown (the log)
            }
        }
        *self.seen.locked() = None;
        #[cfg(not(test))]
        {
            if let Some(link) = &self.direct {
                link.projects.stop();
            }
            let root = orbiters_core::paths::local_data_root().join("link").join(self.engine.id().to_string()).join("projects");
            let key = orbiters_pictures::at_rest_key(&self.engine.key().to_bytes());
            let _ = std::thread::Builder::new().name("retire-projects".into()).spawn(move || {
                if let Err(cause) = orbiters_project_sync::retire(&root, key) {
                    orbiters_core::log_warn!("devices: project retention pending ({cause})", cause = cause); // i18n: not shown (diagnostic)
                }
            });
        }
        let key = DeviceKey::generate();
        self.link = (self.make_link)(&DeviceKey::from_bytes(&key.to_bytes()));
        self.intents.locked().clear();
        let mut engine = Engine::new(self.engine.ctx.clone(), DeviceKey::from_bytes(&key.to_bytes()), Kept::default());
        engine.set_journal(journal(self.account.clone(), key, self.intents.clone(), self.unsaved.clone(), self.seen.clone()));
        self.engine = engine;
        self.code_for = None;
        self.ctl.devices.locked().told.clear();
    }

    /// Said once each, by the current actor only: a device asking to join, a start over waiting, this device removed, stopped
    /// or replaced.
    fn tell(&mut self, was: Standing) {
        if !self.current() {
            return;
        }
        // Each with what the system says of it, which names nothing ([`Controller::devices_tells_system`]).
        let mut said: Vec<(String, String, &'static str, &'static str)> = Vec::new();
        if let Some(p) = &self.engine.st.pending_reset {
            let own = self.engine.st.own_genesis.as_ref().is_some_and(|(g, _)| g.hash(&self.engine.ctx) == p.genesis);
            if !own {
                let text = fill(&tr("{name} asked to reset your devices. If that was not you, press This was not me in Settings, My devices, and change your Orbiters password."), &[("name", &if p.name.is_empty() { p.by.to_string()[..6].to_string() } else { p.name.clone() })]);
                said.push((format!("reset:{}", b64(&p.genesis)), text, tr("Someone asked to reset your devices"), tr("If that was not you, open N4N0 and press This was not me in Settings, My devices.")));
            }
        }
        let now = self.engine.st.status;
        if now != was {
            let text = match now {
                Standing::Removed => Some(tr("This device is no longer among your devices: it keeps what it already had and gets nothing newer.")),
                Standing::Mismatch => Some(tr("Your devices' history on Orbiters does not match this device's, so it stopped syncing. Nothing was lost here.")),
                Standing::Replaced => Some(tr("Your devices were reset from another device, so this one stopped syncing. Nothing was lost here. If that was not you, change your Orbiters password.")),
                _ => None,
            };
            if let Some(text) = text {
                said.push((format!("state:{now:?}:{}", self.now()), text.to_string(), tr("My devices"), text));
            }
        }
        for (key, text, title, plain) in said {
            {
                let mut rt = self.ctl.devices.locked();
                if rt.told.contains(&key) {
                    continue;
                }
                rt.told.push(key);
            }
            self.ctl.devices_says(self.epoch, NoticeKind::Warning, text);
            self.ctl.devices_tells_system(self.epoch, "devices", title, plain);
        }
    }

    /// The view of this account's devices, published while this actor is the current one.
    pub(super) fn show(&mut self) {
        if !self.current() {
            return;
        }
        if let Some(share) = &self.share {
            share.tell();
        }
        let mut status = self.status();
        let views = self.direct.as_ref().map(|l| l.reconstruction.clone());
        let (ctl, fence, epoch) = (self.ctl.clone(), self.fence.clone(), self.epoch);
        self.ctl.update_if(|s| {
            // Another identity since: this is not theirs to see (`devices_unshown` came first, or comes after this).
            if ctl.identity_epoch() != epoch || fence.load(Ordering::SeqCst) {
                return false;
            }
            // As it is now: the link may have shown a later one since (`devices_reconstruction_shown`).
            status.reconstruction = views.and_then(|v| v.snapshot());
            let changed = s.devices != status;
            s.devices = status;
            changed
        });
    }

    fn status(&mut self) -> Status {
        let now = self.now();
        let names = self.names();
        let (vrchat_asks, vrchat_always, vrchat_trouble) = self.share.as_ref().map(|s| s.view()).unwrap_or_default();
        let vrchat_refused = self.share.as_ref().map(|s| s.refused()).unwrap_or_default();
        let colliding = super::vrchat_devices::colliding(&self.engine.roster().into_iter().collect::<Vec<_>>());
        let e = &mut self.engine;
        let me = e.id();
        // A device's name as it chose it is its own text: cleaned, and shown with its key's code (sync 1130 S, S03).
        let name_of_id = |id: &DeviceId| names.get(&id.to_string()).map(|(n, _)| super::vrchat_devices::clean_name(n)).filter(|n| !n.is_empty()).unwrap_or_else(|| super::vrchat_devices::code_of(id));
        let roster_names: Vec<(DeviceId, String)> = e.roster().into_iter().map(|d| (d, if d == me { name_of(&self.ctl.view().settings.devices.name) } else { name_of_id(&d) })).collect();
        let look_alike = |id: &DeviceId, name: &str| roster_names.iter().any(|(other, n)| other != id && super::vrchat_devices::look_alike(n, name));
        let state = if self.capable == Some(false) {
            State::Absent
        } else if e.cloned() {
            State::Cloned
        } else if self.unreachable && e.st.chain.is_none() {
            State::Unavailable(tr("Orbiters can't be reached for your devices right now.").to_string())
        } else {
            match e.st.status {
                Standing::Member => State::Member,
                Standing::Removed => State::Removed,
                Standing::Mismatch => State::Mismatch,
                Standing::Replaced => State::Replaced,
                Standing::Outside if self.capable.is_none() => State::Connecting,
                Standing::Outside if e.st.log_exists => State::Outside,
                Standing::Outside => State::NoLog,
            }
        };
        let devices = e
            .roster()
            .into_iter()
            .filter(|d| *d != me)
            .map(|d| Shown {
                id: d.to_string(),
                name: name_of_id(&d),
                platform: names.get(&d.to_string()).map(|(_, p)| p.clone()).unwrap_or_default(),
                link: self.direct.as_ref().and_then(|l| l.line(&d)),
                history: self.direct.as_ref().and_then(|l| l.history_state(&d)),
                vrchat_always: vrchat_always.contains(&d.to_string()),
                vrchat_through: self.share.as_ref().is_some_and(|s| s.uses_this(&d)),
                vrchat_refused: vrchat_refused.contains(&d.to_string()),
                hand_over: self.ctl.vrchat_hand_over(&self.account, &d),
                code: super::vrchat_devices::code_of(&d),
                look_alike: look_alike(&d, &name_of_id(&d)),
                conflict: colliding.contains(&d),
            })
            .collect();
        let joining = e.st.pairings.iter().rev().find(|p| p.role == Role::New && !p.done).map(|p| Joining { sid: b64(&p.sid), approver: p.approver.map(|a| name_of_id(&a)), code: p.code(), confirmed: p.pressed, broken: p.broken });
        let mut requests: Vec<Request> = e
            .st
            .pairings
            .iter()
            .filter(|p| p.role == Role::Approver && !p.done && !p.broken)
            .map(|p| Request { sid: b64(&p.sid), id: p.new_device.to_string(), name: p.name.clone(), platform: p.platform.clone(), code: p.code(), comparing: p.transcript.is_none(), added: p.pressed })
            .collect();
        requests.extend(self.offers.iter().map(|s| Request { sid: b64(&s.id), id: s.new_device.to_string(), name: s.name.clone(), platform: s.platform.clone(), code: None, comparing: false, added: false }));
        let reset = e.st.pending_reset.as_ref().map(|p| ResetView {
            name: p.name.clone(),
            short_id: p.by.to_string()[..6].to_string(),
            effective_at: p.effective_at,
            own: e.st.own_genesis.as_ref().is_some_and(|(g, _)| g.hash(&e.ctx) == p.genesis),
            genesis: b64(&p.genesis),
        });
        Status {
            state,
            generation: self.generation,
            this_id: me.to_string(),
            this_name: name_of(&self.ctl.view().settings.devices.name),
            devices,
            joining,
            requests,
            reset,
            code_for: self.code_for,
            not_synced: e.st.outbox.len() + e.st.parked.len(),
            paused: !e.may_pair(now),
            busy: self.busy,
            this_link: self.direct.as_ref().and_then(|l| l.this_line()),
            offered: Some(self.capable != Some(false)),
            unsaved: self.unsaved.load(Ordering::SeqCst),
            parked: e.parked().iter().map(|(p, why)| crate::devices::Parked { kind: p.kind.clone(), why: why.clone(), about: about(p) }).collect(),
            held_back: self.held_back,
            projects: self.direct.as_ref().and_then(|l| l.projects.snapshot()),
            project_pictures: self.direct.as_ref().map_or(0, |l| l.projects.pictures()),
            reconstruction: self.direct.as_ref().and_then(|l| l.reconstruction.snapshot()),
            avatar: self.direct.as_ref().and_then(|l| l.avatars.snapshot()),
            pictures: self.direct.as_ref().and_then(|l| l.pictures_view()),
            vrchat_deeds: self.deeds.locked().list().to_vec(),
            vrchat_asks: vrchat_asks
                .into_iter()
                .filter_map(|q| {
                    let d = q.device.parse::<DeviceId>().ok()?;
                    let name = name_of_id(&d);
                    Some(crate::devices::VrchatAsk {
                        question: q.id.clone(),
                        id: q.device.clone(),
                        code: q.code.clone(),
                        platform: names.get(&q.device).map(|(_, p)| p.clone()).unwrap_or_default(),
                        look_alike: look_alike(&d, &name),
                        name,
                        account: super::vrchat_devices::clean_name(&q.user_name),
                        conflict: colliding.contains(&d),
                        borrowed: q.borrowed,
                    })
                })
                .collect(),
            this_code: super::vrchat_devices::code_of(&me),
            vrchat_blocked: vrchat_trouble.is_some(),
            vrchat_trouble,
            vrchat_borrowed: self.ctl.vrchat_borrowed_now(),
            checking: self.doubt,
        }
    }
}

/// A change made here, into the engine's outbox, judged against what the item WILL hold (F12).
fn note_into(e: &mut Engine, op: &str, note: Note, now: u64) -> Result<(), Fail> {
    match &note {
        Note::Dismissed { source } => e.write(op, "dismissed", source, json!({ "at": now }), false, LONG_TTL, now),
        Note::InviteReceived { invite, account } => {
            if e.effective("invite", &invite.id).is_some() {
                Ok(())
            } else {
                e.write(op, "invite", &invite.id, json!({ "account": account, "invite": invite }), false, INVITE_TTL, now)
            }
        }
        Note::InviteHidden { id, at_vrchat, account } => {
            let account = account.clone().or_else(|| e.effective("invite", id).and_then(|r| r.body["account"].as_str().map(str::to_string)));
            e.write(op, "invite", id, json!({ "at_vrchat": at_vrchat, "account": account }), true, INVITE_TTL, now)
        }
        Note::WatchSet { source, body } => {
            if e.effective("alert", source).is_some_and(|r| !r.deleted && r.body == *body) {
                Ok(())
            } else {
                e.write(op, "alert", source, body.clone(), false, LONG_TTL, now)
            }
        }
        // Always written (merged with a create still waiting: F12); a deletion of what never reached Orbiters is harmless.
        Note::WatchGone { source } => {
            if e.effective("alert", source).is_some_and(|r| r.deleted) {
                Ok(())
            } else {
                e.write(op, "alert", source, Value::Null, true, LONG_TTL, now)
            }
        }
    }
}

/// The journal of an account's engine: its sealed file, written whole (atomically) at every point the engine asks. A failed
/// write is said (the engine sends nothing it could not keep).
fn journal(account: String, key: DeviceKey, intents: Arc<Mutex<Vec<Intent>>>, unsaved: Arc<AtomicBool>, seen: Arc<Mutex<Option<Seen>>>) -> impl FnMut(&Kept) -> Result<(), Fail> + Send + 'static {
    move |st: &Kept| {
        let i = intents.locked().clone();
        match write_file(&account, &key, st, &i, &seen) {
            Ok(()) => {
                unsaved.store(false, Ordering::SeqCst);
                Ok(())
            }
            Err(e) => {
                orbiters_core::log_warn!("devices: the devices' file could not be kept ({e})", e = e); // i18n: not shown (the log)
                unsaved.store(true, Ordering::SeqCst);
                Err(Fail::Stopped)
            }
        }
    }
}

fn grant(op: CodeOp) -> GrantOp {
    match op {
        CodeOp::Genesis => GrantOp::Genesis,
        CodeOp::Reset => GrantOp::Reset,
    }
}

/// The actor's thread: messages in order, a turn after each batch and at least every [`TICK`] (longer after failures).
fn run(mut actor: Actor, rx: mpsc::Receiver<Msg>) {
    actor.turn();
    let mut last_turn = Instant::now();
    let mut pending = false;
    loop {
        let waiting = actor.engine.st.pairings.iter().any(|p| !p.done && !p.broken);
        let poll = if actor.failures > 0 {
            TICK.saturating_mul(1 << actor.failures.min(3)).min(RETRY_MOST)
        } else if waiting {
            Duration::from_secs(45)
        } else {
            TICK
        };
        // One turn can read log, envelopes and pairing state several times.
        // Combine the events echoed for our own writes. Six journal entries
        // per five seconds leaves room under the 120/minute write quota.
        let interval = if actor.failures > 0 {
            Duration::from_secs(60)
        } else if waiting || !actor.engine.ready() {
            Duration::from_millis(500)
        } else {
            Duration::from_secs(5)
        };
        let backlog = actor.engine.ready() && !actor.engine.st.outbox.is_empty() && actor.failures == 0;
        let wait = if pending || backlog { interval } else { poll };
        let mut immediate = false;
        match rx.recv_timeout(wait.saturating_sub(last_turn.elapsed())) {
            Ok(first) => {
                for msg in std::iter::once(first).chain(rx.try_iter().take(255)) {
                    match &msg {
                        Msg::Link(crate::device_link::ToActor::Died) => immediate = true,
                        Msg::Link(crate::device_link::ToActor::Show) | Msg::Act(Action::Pictures(_) | Action::Projects(_) | Action::ProjectPictures(_) | Action::Avatar(_) | Action::Reconstruct(_)) => {}
                        Msg::Sync | Msg::Notes | Msg::Inventory(_) | Msg::Link(_) => pending = true,
                        Msg::Stop | Msg::Resync | Msg::Shares | Msg::Act(_) => immediate = true,
                    }
                    if !actor.handle(msg) {
                        return;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => immediate = true,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if !actor.current() {
            return;
        }
        if immediate || last_turn.elapsed() >= poll || ((pending || backlog) && last_turn.elapsed() >= interval) {
            actor.turn();
            last_turn = Instant::now();
            pending = false;
        } else {
            actor.show();
        }
    }
}

impl Controller {
    /// Starts the devices' supervisor: it asks whether Orbiters offers devices to the account signed in (whatever the switch
    /// says), and starts the account's actor while the switch is on and it is offered; stops it otherwise.
    pub(super) fn start_devices(self: &Shared) {
        self.schedule(
            super::scheduler::Lane::Io,
            "devices", // i18n: not shown (a loop's name)
            |s| (s.settings.devices.sync, s.settings.devices.share_projects, s.account.member.clone()),
            |ctl| {
                if ctl.devices.locked().stop || ctl.quitting.load(Ordering::Relaxed) {
                    ctl.devices_stop_actor();
                    return super::scheduler::Step::Done;
                }
                super::scheduler::Step::Wait(ctl.devices_supervise())
            },
        );
    }

    /// The capability of the account signed in, asked at most hourly (none: not known yet, or Orbiters unreachable).
    fn devices_offered(&self, account: &str, api: &orbiters_core::account::Api, token: &str) -> Option<bool> {
        let now = super::unix_ms();
        if let Some((a, offered, at)) = self.devices.locked().offered.clone() {
            if a == account && now.saturating_sub(at) < CAPABILITY_EVERY_MS {
                return Some(offered);
            }
        }
        // Asked now (the cache ran out): the VRChat share's clearance ends first, in its lock; a yes for that very ask reopens
        // it (round 6, blocker D).
        let share = self.devices_share();
        let asked = share.as_ref().map(|s| s.deauthorize());
        #[cfg(test)]
        let offered = match self.devices.locked().test_server.clone() {
            Some(t) => {
                let member = account.split_once('/').and_then(|(_, m)| m.parse().ok()).unwrap_or(0);
                t.calls.locked().push((member, "capability")); // i18n: not shown (a test's log)
                std::thread::sleep(Duration::from_millis(t.delay_ms.load(Ordering::SeqCst)));
                t.offered.load(Ordering::SeqCst)
            }
            None => return None,
        };
        #[cfg(not(test))]
        let offered = {
            let remote = Remote::new(AnyTransport(Box::new(https(api, token))), DeviceKey::generate());
            remote.capable().ok()?
        };
        let _ = (api, token);
        self.devices.locked().offered = Some((account.to_string(), offered, now));
        if let (true, Some(share), Some(asked)) = (offered, &share, asked) {
            share.capable_now(asked);
        }
        Some(offered)
    }

    /// Who is signed in to Orbiters, read in one step with the identity's epoch (B1): the account ("production/42"), its
    /// environment and member, the API and the credential. None for nobody and while who it is is not known.
    fn devices_identity(&self) -> Option<(u64, String, Ctx, orbiters_core::account::Api, String)> {
        let epoch = self.identity_epoch();
        let (server, account) = self.member_of(epoch)?;
        let user = account.user.as_deref().map(str::trim).filter(|u| !u.is_empty())?.to_string();
        let (key, ctx) = account_key(&format!("{}{user}", crate::member::prefix(server)))?;
        Some((epoch, key, ctx, orbiters_core::account::Api::new(server), account.token))
    }

    /// The window says something of the devices of the identity `epoch`; not at all to another one. What was said goes with the
    /// identity ([`Self::devices_unshown`]), and is kept in no log: the next member at this computer reads that one too. Whether
    /// it was said.
    pub(super) fn devices_says(&self, epoch: u64, kind: NoticeKind, text: String) -> bool {
        // Held over these few steps alone, and an account change waits for no more than them: either it comes before the look, or
        // it finds the words here to take back.
        let mut said = self.devices_said.locked();
        #[cfg(test)]
        self.devices_test_point();
        if self.identity_epoch() != epoch {
            return false;
        }
        self.notify_unkept(kind, text.clone());
        said.push(text);
        let excess = said.len().saturating_sub(16);
        said.drain(..excess);
        true
    }

    /// The system's own notification of the same, for whoever is not at the window. The system may take seconds over it, and what
    /// it shows is not taken back: called with nothing locked, and `title` and `text` name nothing of the member's (no device,
    /// person or group), whoever is signed in by the time it is up. The names are in the window ([`Self::devices_says`]).
    pub(super) fn devices_tells_system(&self, epoch: u64, who: &'static str, title: &str, text: &str) {
        if self.identity_epoch() == epoch {
            crate::system_notice::told(who, title, text);
        }
    }

    /// Tests: what `devices_between` does, once, between the lock of what was said and the look at the identity.
    #[cfg(test)]
    fn devices_test_point(&self) {
        let hook = self.devices_between.locked().take();
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Another identity is signed in (its epoch is set): nothing of the devices of the one before stays on show, their names,
    /// what was done for them and what was said of them. Its actor ends later.
    pub(super) fn devices_unshown(&self) {
        let said = std::mem::take(&mut *self.devices_said.locked());
        self.retract_notices(said);
        self.update_if(|s| {
            let changed = s.devices != Status::default();
            s.devices = Status::default();
            changed
        });
    }

    /// The actor wanted now: none (off, signed out, not here, not offered), or the account's; started or kept. When to look
    /// again on its own (the capability is asked again hourly). An actor of another identity is retired — its thread ended —
    /// BEFORE anything about the next account is asked (B1).
    fn devices_supervise(self: &Shared) -> Option<Duration> {
        let snap = self.view();
        let publish = |state: State, offered: Option<bool>| {
            self.update_if(|s| {
                let next = Status { state: state.clone(), offered, ..Default::default() };
                let changed = s.devices != next;
                s.devices = next;
                changed
            });
        };
        self.devices_keep_unkept_then(true);
        if !orbiters_core::keystore::devices_here() {
            self.devices_retire();
            publish(State::Absent, Some(false));
            return None;
        }
        let who = self.devices_identity();
        let wanted = who.as_ref().filter(|_| snap.settings.devices.sync).map(|w| w.1.clone());
        // Account AND epoch (B1): a quick sign-out and back to the same member is another identity epoch, another actor.
        let selected = who.as_ref().map(|w| w.0);
        // ... and the credential (VERIFY5 B5: a replaced credential of the same member starts an actor that uses it).
        let cred = who.as_ref().map(|w| cred_of(&w.4));
        if self.devices.locked().actor.as_ref().is_some_and(|h| Some(&h.account) != wanted.as_ref() || Some(h.epoch) != selected || Some(&h.cred) != cred.as_ref()) {
            self.devices_retire();
        }
        let Some((epoch, account, ctx, api, token)) = who else {
            self.devices_retire();
            publish(if snap.settings.devices.sync { State::SignedOut } else { State::Off }, None);
            return None;
        };
        let offered = self.devices_offered(&account, &api, &token);
        // Someone else signed in while Orbiters was asked: looked at again, now.
        if self.identity_epoch() != epoch {
            return Some(Duration::from_millis(50));
        }
        let hourly = Some(Duration::from_millis(CAPABILITY_EVERY_MS));
        if !snap.settings.devices.sync || offered != Some(true) {
            self.devices_retire();
            let state = match offered {
                Some(false) => State::Absent,
                None if snap.settings.devices.sync => State::Unavailable(tr("Orbiters can't be reached for your devices right now.").to_string()),
                _ => State::Off,
            };
            publish(state, offered);
            return if offered.is_none() { Some(RETRY_MOST) } else { hourly };
        }
        let cred = cred_of(&token);
        if let Some(h) = self.devices.locked().actor.as_mut().filter(|h| h.account == account && h.epoch == epoch && h.cred == cred) {
            let shares = snap.settings.devices.share_projects;
            if std::mem::replace(&mut h.shares, shares) != shares {
                let _ = h.tx.send(Msg::Shares);
            }
            return hourly;
        }
        // A file that could not be read is read again only after its back-off (or at once on "Try again"): no loop (VERIFY5).
        let now = super::unix_ms();
        if let Some((_, until)) = self.devices.locked().read_failed.get(&account).copied().filter(|(_, until)| *until > now) {
            return Some(Duration::from_millis(until - now));
        }
        self.devices_retire();
        let name = name_of(&snap.settings.devices.name);
        #[cfg(test)]
        let make: MakeLink = match self.devices.locked().test_server.clone() {
            Some(t) => {
                let c = ctx.clone();
                Box::new(move |key: &DeviceKey| Box::new(tests::Slow { conn: t.srv.conn(&c, key.id()), delay_ms: t.delay_ms.clone(), calls: t.calls.clone(), member: c.member }) as Box<dyn Link>)
            }
            None => return hourly,
        };
        #[cfg(not(test))]
        let make: MakeLink = {
            let (api, token) = (api.clone(), token.clone());
            Box::new(move |key: &DeviceKey| Box::new(Remote::new(AnyTransport(Box::new(https(&api, &token))), DeviceKey::from_bytes(&key.to_bytes())).named(&name)) as Box<dyn Link>)
        };
        #[cfg(test)]
        let _ = &name;
        let events = (!cfg!(test)).then(|| (format!("{}/events", api.url("n4n0/devices")), token)); // i18n: not shown (a path)
        self.devices_spawn(account, ctx, epoch, cred, make, events);
        hourly
    }

    /// Retires the actor: its connection fenced (every call fails at once), told to stop, and its thread waited for — so nothing
    /// of it can run once this returns (B1). Not from the actor's own thread.
    fn devices_retire(&self) {
        // The share retired first, under its own lock, then taken out (round 6, blocker B).
        if let Some(s) = self.devices_share() {
            s.retire();
        }
        let (handle, thread, share) = {
            let mut rt = self.devices.locked();
            (rt.actor.take(), rt.retiring.take(), rt.share.take())
        };
        // Whatever it is giving reaches the transport before this returns, or never (round 3 S01/S05).
        if let Some(s) = &share {
            s.cancel_transfers();
        }
        drop(share);
        if let Some(h) = handle {
            h.fence.store(true, Ordering::SeqCst);
            let _ = h.tx.send(Msg::Stop);
        }
        if let Some(t) = thread {
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }

    /// An actor that ended is no longer registered (if it still is): the next supervision, or "Try again", starts a fresh one (B7).
    fn devices_deregister(&self, generation: u64) {
        if self.devices_drop_handle(generation) {
            // The supervisor looks again at once (a quick sign-out and back never waits for its hourly look: B1).
            self.rests.wake_all();
        }
    }

    /// The actor of `generation` no longer registered (its VRChat share ending with it, outside the lock: sync 1130 S);
    /// whether it was.
    fn devices_drop_handle(&self, generation: u64) -> bool {
        if let Some(s) = self.devices_share().filter(|s| s.generation() == generation) {
            s.retire();
        }
        let (mine, share) = {
            let mut rt = self.devices.locked();
            let mine = rt.actor.as_ref().is_some_and(|h| h.generation == generation);
            let share = if mine {
                rt.actor = None;
                rt.share.take()
            } else {
                None
            };
            (mine, share)
        };
        drop(share);
        mine
    }

    /// An account's file could not be read: read again after a growing pause (5 s, doubled, at most 10 minutes), said once.
    fn devices_read_failed(&self, account: &str) {
        let first = {
            let mut rt = self.devices.locked();
            let count = rt.read_failed.get(account).map_or(0, |f| f.0) + 1;
            let pause = 5_000u64.saturating_mul(1 << (count - 1).min(7)).min(600_000);
            rt.read_failed.insert(account.to_string(), (count, super::unix_ms() + pause));
            count == 1
        };
        if first {
            self.notify(NoticeKind::Error, tr("This computer's copy of your devices could not be read. Nothing was replaced; try again later.").to_string());
        }
    }

    /// Whether the actor of `generation` (its fence, the identity epoch it started under) is the current one (sync 1130 S: the
    /// link's handlers ask it before every effect, as the actor does).
    pub(super) fn devices_current(&self, generation: u64, fence: &AtomicBool, epoch: u64) -> bool {
        if fence.load(Ordering::SeqCst) || self.identity_epoch() != epoch {
            return false;
        }
        let rt = self.devices.locked();
        !rt.stop && rt.actor.as_ref().is_some_and(|h| h.generation == generation)
    }

    /// Ask in the service before sending a project to the automatic updater.
    /// A manual package plan only takes the project's package lock.
    pub(crate) fn may_update_packages(&self, path: &std::path::Path) -> bool {
        let projects = self.devices.locked().actor.as_ref().map(|h| h.projects.clone());
        projects.is_none_or(|exchange| exchange.may_update_packages(path))
    }

    /// The Orbiters account (environment and member) signed in now, as the devices' files name it.
    pub(super) fn devices_account(&self) -> Option<String> {
        account_of(&self.view()).map(|(a, _)| a)
    }

    /// The VRChat share of the actor of `generation` ends (its link ended, or the actor did).
    pub(super) fn devices_drop_share(&self, generation: u64) {
        if let Some(s) = self.devices_share().filter(|s| s.generation() == generation) {
            s.retire();
        }
        let share = {
            let mut rt = self.devices.locked();
            if rt.share.as_ref().is_some_and(|s| s.generation() == generation) { rt.share.take() } else { None }
        };
        // Dropped outside the lock (its end opens the launcher's own pipeline again).
        drop(share);
    }

    /// The Orbiters account, this device's key and the devices' log's genesis, from the account's file (a sign-out with the link
    /// off, sync 1130 S): none when there is no file or it cannot be read.
    /// `Err` when the file is there and cannot be read (fail closed: a sign-out is not done blind, round 3 S07).
    pub(super) fn devices_vrchat_scope(&self) -> Result<Option<(String, String, String)>, String> {
        let Some(account) = self.devices_account() else { return Ok(None) };
        let Some((file, _)) = read_file(&account)? else { return Ok(None) };
        let Some(key) = key_of(&file.key) else { return Err("the devices' file holds no key".into()) }; // i18n: not shown (the log)
        let genesis = file.state.chain.as_ref().map(|c| b64(&c.genesis)).unwrap_or_default();
        Ok(Some((account, key.id().to_string(), genesis)))
    }

    /// The environment and member of the sign-in now (a press's scope is made from it, once, at the press: sync 1130 S).
    pub(super) fn devices_identity_now(&self) -> Option<(String, u64)> {
        self.devices_identity().map(|(_, _, ctx, _, _)| (ctx.env, ctx.member))
    }

    /// The friends in common of the person's other computers.
    pub(super) fn devices_friends(&self) -> Option<orbiters_records::friends::Exchange> {
        self.devices.locked().actor.as_ref().map(|h| h.friends.clone())
    }

    /// The current actor's VRChat share (sync 1130 S), while its link runs.
    pub(super) fn devices_share(&self) -> Option<Arc<super::vrchat_devices::Share>> {
        self.devices.locked().share.clone()
    }

    /// Starts an actor for `account` on its own thread (the previous one was retired: its thread ended), which reads the file —
    /// an unreadable one stops it there, never replaced (S08), and deregistered (B7).
    fn devices_spawn(self: &Shared, account: String, ctx: Ctx, epoch: u64, cred: String, make: MakeLink, events: Option<(String, String)>) {
        let (tx, rx) = mpsc::channel();
        let fence = Arc::new(AtomicBool::new(false));
        let shares = self.view().settings.devices.share_projects;
        let (generation, previous) = {
            let mut rt = self.devices.locked();
            rt.generation += 1;
            rt.actor = Some(Handle { projects: Default::default(), reconstruction: Default::default(), avatars: Default::default(), friends: Default::default(), tx: tx.clone(), shares, generation: rt.generation, account: account.clone(), epoch, cred, fence: fence.clone() });
            rt.known_watches = None;
            (rt.generation, rt.retiring.take())
        };
        self.update_if(|s| {
            let next = Status { state: State::Connecting, generation, offered: Some(true), ..Default::default() };
            let changed = s.devices != next;
            s.devices = next;
            changed
        });
        let session = Arc::new(Mutex::new(None));
        let ctl = self.clone();
        let thread_session = session.clone();
        let thread = std::thread::Builder::new()
            .name("devices-actor".into()) // i18n: not shown (a thread's name)
            .spawn(move || {
                if let Some(previous) = previous {
                    let _ = previous.join();
                }
                #[cfg(test)]
                if let Some(t) = ctl.devices.locked().test_server.clone() {
                    std::thread::sleep(Duration::from_millis(t.read_delay_ms.load(Ordering::SeqCst)));
                }
                #[cfg(test)]
                let unreadable = ctl.devices.locked().test_server.as_ref().is_some_and(|t| {
                    t.reads.fetch_add(1, Ordering::SeqCst);
                    t.fail_read.load(Ordering::SeqCst)
                });
                #[cfg(not(test))]
                let unreadable = false;
                let read = if unreadable { Err("locked by another program (test)".to_string()) } else { read_file(&account) }; // i18n: not shown (the log)
                let (file, seen) = match read {
                    Ok(Some((file, seen))) => (Some(file), Some(seen)),
                    Ok(None) => (None, None),
                    Err(e) => {
                        orbiters_core::log_warn!("devices: this account's devices file could not be read ({e})", e = e); // i18n: not shown (the log)
                        // Deregistered WITHOUT waking every loop, and read again after a back-off (VERIFY5: no busy loop).
                        ctl.devices_read_failed(&account);
                        ctl.devices_drop_handle(generation);
                        ctl.update_if(|s| {
                            let next = Status { state: State::Unavailable(tr("This computer's copy of your devices could not be read. Nothing was replaced; try again later.").to_string()), generation, offered: Some(true), ..Default::default() };
                            let changed = s.devices != next;
                            s.devices = next;
                            changed
                        });
                        return;
                    }
                };
                ctl.devices.locked().read_failed.remove(&account);
                run(Actor::new(ctl.clone(), account, ctx, generation, epoch, fence, make, file, seen, thread_session), rx);
                ctl.devices_deregister(generation);
            });
        match thread {
            Ok(t) => self.devices.locked().retiring = Some(t),
            Err(e) => {
                orbiters_core::log_warn!("devices: a thread could not be started ({e})", e = e); // i18n: not shown (the log)
                self.devices_deregister(generation);
            }
        }
        if let Some((url, token)) = events {
            self.devices_follow(generation, tx, session, url, token);
        }
        // What is here now, offered once as start-up values (never over what the mailbox has: B2).
        self.devices_publish_all();
    }

    /// The device's event stream: each event is a hint to catch up; a stream opened again means read everything.
    fn devices_follow(self: &Shared, generation: u64, tx: mpsc::Sender<Msg>, session: Arc<Mutex<Option<String>>>, url: String, token: String) {
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("devices-stream".into()) // i18n: not shown (a thread's name)
            .spawn(move || {
                let current = || ctl.devices.locked().actor.as_ref().is_some_and(|h| h.generation == generation);
                let mut failures = 0u32;
                while current() {
                    let Some(s) = session.locked().clone() else {
                        std::thread::sleep(Duration::from_secs(2));
                        continue;
                    };
                    let headers = [("X-Orbiters-Device-Session", s.as_str()), ("X-Orbiters-Devices", "2.5")]; // i18n: not shown (a header)
                    let opened = tx.send(Msg::Resync).is_ok();
                    let at = std::time::Instant::now();
                    let _ = super::event_stream::follow_with(&url, &token, &headers, STREAM_IDLE, EVENT_MOST, current, |_, _| tx.send(Msg::Sync).is_ok());
                    if !opened || !current() {
                        return;
                    }
                    // By how long it lived, not how it ended (Astra 1214 #4): a stream cut at once again and again (an
                    // `Ok(false)` included) is opened, and everything read again, less and less often.
                    std::thread::sleep(super::event_stream::retry_pause(&mut failures, at.elapsed(), Duration::from_secs(5), RETRY_MOST));
                }
            })
            .or_log("a thread could not be started");
    }

    /// The current actor is asked to stop (the service quits): fenced and told, not waited for.
    fn devices_stop_actor(&self) {
        if let Some(s) = self.devices_share() {
            s.retire();
        }
        let mut rt = self.devices.locked();
        let share = rt.share.take();
        if let Some(h) = rt.actor.take() {
            h.fence.store(true, Ordering::SeqCst);
            let _ = h.tx.send(Msg::Stop);
        }
        drop(rt);
        if let Some(s) = &share {
            s.cancel_transfers();
        }
        drop(share);
    }

    // ---- Notes: what is done here, kept before the hook returns (B3) ------------------------------------------------------

    /// Keeps a change made here for `account`'s other devices, with a new operation id, then wakes the account's actor. Kept
    /// only while devices are offered to that account and switched on. Whether it is kept (or there was nothing to keep): the
    /// caller makes its own local change durable only after (B3: never the local file changed and the change for the others
    /// only in memory). The disk refusing is said, and the change tried again with the next one and at each supervision.
    fn devices_note(&self, stamp: Option<DevicesStamp>, note: Note) -> bool {
        if !self.view().settings.devices.sync {
            return true;
        }
        let Some(stamp) = stamp else { return true };
        // Made under another member, environment or sign-in than the one current now: never kept for this one (VERIFY5 B1).
        let now = self.devices_identity().map(|w| (w.0, w.1));
        if now != Some((stamp.epoch, stamp.account.clone())) {
            orbiters_core::log_info!("devices: a change made under another sign-in was not kept"); // i18n: not shown (the log)
            return true;
        }
        if let (Some(g), Some(h)) = (stamp.generation, self.devices.locked().actor.as_ref().map(|h| h.generation)) {
            if g != h {
                // The same member and sign-in, another actor of it (a restart in between): the same mailbox, kept.
                orbiters_core::log_info!("devices: a change made under an earlier actor of this account is kept"); // i18n: not shown (the log)
            }
        }
        let account = stamp.account;
        let offered = {
            let rt = self.devices.locked();
            rt.actor.as_ref().is_some_and(|h| h.account == account) || rt.offered.as_ref().is_some_and(|(a, o, _)| *a == account && *o)
        };
        if !offered {
            orbiters_core::log_info!("devices: a change made while devices are not offered to this account was not kept"); // i18n: not shown (the log)
            return true;
        }
        self.devices_keep_unkept();
        let op = Engine::op_id();
        match self.devices_keep_note(&account, &op, &note) {
            Ok(()) => {
                self.devices_wake(&account);
                true
            }
            Err(f) => {
                orbiters_core::log_warn!("devices: a change could not be kept ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
                self.devices.locked().unkept.push((account, op, note));
                self.devices_says(stamp.epoch, NoticeKind::Error, fail_text(&f));
                false
            }
        }
    }

    /// The notes the disk refused before, kept again (in order) when it takes them; then the local alerts' file, which waited
    /// for them (B3).
    fn devices_keep_unkept(&self) {
        self.devices_keep_unkept_then(false);
    }

    /// `write_alerts`: and then the alerts' file that waited for them (from the supervisor only: never inside a save, which
    /// holds the alerts' lock).
    fn devices_keep_unkept_then(&self, write_alerts: bool) {
        let unkept = std::mem::take(&mut self.devices.locked().unkept);
        if unkept.is_empty() {
            return;
        }
        let mut woken = Vec::new();
        let mut rest = Vec::new();
        for (account, op, note) in unkept {
            if !rest.is_empty() || self.devices_keep_note(&account, &op, &note).is_err() {
                rest.push((account, op, note));
            } else if !woken.contains(&account) {
                woken.push(account);
            }
        }
        let all_kept = rest.is_empty();
        if !rest.is_empty() {
            let mut rt = self.devices.locked();
            rest.append(&mut rt.unkept);
            rt.unkept = rest;
        }
        for account in woken {
            self.devices_wake(&account);
        }
        if all_kept && write_alerts {
            // The list as the state holds it now (read inside its update, numbered there).
            let mut snapshot = None;
            self.update_if(|s| {
                snapshot = Some((s.friend_watch.watches.clone(), super::friend_watch::friend_watch_ticket()));
                false
            });
            if let Some((watches, ticket)) = snapshot {
                let _ = self.friend_watch_keep(&watches, ticket);
            }
        }
    }

    fn devices_wake(&self, account: &str) {
        let rt = self.devices.locked();
        if let Some(h) = rt.actor.as_ref().filter(|h| h.account == account) {
            let _ = h.tx.send(Msg::Notes);
        }
    }

    /// Where an account's notes are (sealed for this user): none in tests, unless a test gives a folder of its own.
    fn devices_notes_path(&self, account: &str) -> Option<PathBuf> {
        #[cfg(test)]
        if let Some(dir) = self.devices.locked().notes_dir.clone() {
            let name: String = account.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
            return Some(dir.join(format!("devices-v2-notes-{name}.bin"))); // i18n: not shown (a file name)
        }
        notes_file_of(account)
    }

    /// One note appended to the account's notes file (sealed, written whole and atomically). A file that cannot be read is
    /// never written over (what it holds would be lost): an error, tried again later (B3).
    fn devices_keep_note(&self, account: &str, op: &str, note: &Note) -> Result<(), Fail> {
        let _one = NOTES_LOCK.locked();
        let (mut notes, seen) = self.devices_notes_read(account).map_err(|_| Fail::Stopped)?;
        if notes.iter().any(|(o, _)| o == op) {
            return Ok(());
        }
        if notes.len() >= NOTES_MOST {
            return Err(Fail::Refused("outbox_full".into()));
        }
        notes.push((op.to_string(), note.clone()));
        self.devices_write_notes(account, notes, seen)
    }

    /// The notes kept for `account`; an error when the file is there but cannot be read (B3: never taken for "none").
    fn devices_notes_of(&self, account: &str) -> Result<Vec<(String, Note)>, String> {
        self.devices_notes_read(account).map(|(notes, _)| notes)
    }

    /// The notes and the version of the file read (written over only while it is that, review K01). Another account's notes
    /// file under this account's name is an error, never "no notes" (review K02).
    fn devices_notes_read(&self, account: &str) -> Result<(Vec<(String, Note)>, Option<Seen>), String> {
        match self.devices_notes_path(account) {
            None => {
                #[cfg(test)]
                {
                    if tests::FAIL_NOTES.with(|f| f.get()) {
                        return Err("refused (test)".into()); // i18n: not shown (the log)
                    }
                    return Ok((self.devices.locked().notes_mem.get(account).cloned().unwrap_or_default(), None));
                }
                #[cfg(not(test))]
                Ok((Vec::new(), None))
            }
            Some(path) => match sealed_read::<NotesFile>(&path, NOTES_ENTROPY) {
                Ok(Some((f, _))) if f.account != account => Err("the notes file here is another account's: left as it is".into()), // i18n: not shown (the log)
                Ok(Some((f, seen))) => Ok((f.notes, Some(seen))),
                Ok(None) => Ok((Vec::new(), None)),
                Err(e) => Err(format!("{e:#}")),
            },
        }
    }

    fn devices_write_notes(&self, account: &str, notes: Vec<(String, Note)>, seen: Option<Seen>) -> Result<(), Fail> {
        match self.devices_notes_path(account) {
            None => {
                #[cfg(test)]
                {
                    if tests::FAIL_NOTES.with(|f| f.get()) {
                        return Err(Fail::Stopped);
                    }
                    self.devices.locked().notes_mem.insert(account.to_string(), notes);
                }
                let _ = notes;
                Ok(())
            }
            Some(path) => {
                let file = NotesFile { account: account.to_string(), notes };
                sealed_write(&path, &file, NOTES_ENTROPY, seen).map(|_| ()).map_err(|e| {
                    orbiters_core::log_warn!("devices: the notes file could not be written ({e:#})", e = e); // i18n: not shown (the log)
                    Fail::Stopped
                })
            }
        }
    }

    /// The notes now consumed by the engine's journal, out of the notes file (others appended meanwhile stay). Not readable:
    /// left as it is (consumed notes are skipped when read again).
    fn devices_drop_notes(&self, account: &str, done: &[String]) {
        if done.is_empty() {
            return;
        }
        let _one = NOTES_LOCK.locked();
        let (notes, seen) = match self.devices_notes_read(account) {
            Ok((notes, seen)) => (notes.into_iter().filter(|(o, _)| !done.contains(o)).collect(), seen),
            Err(e) => {
                orbiters_core::log_warn!("devices: the notes file could not be read to trim it ({e})", e = e); // i18n: not shown (the log)
                return;
            }
        };
        if let Err(f) = self.devices_write_notes(account, notes, seen) {
            orbiters_core::log_warn!("devices: the notes file could not be trimmed ({f})", f = Cause::of(&f)); // i18n: not shown (the log)
        }
    }

    /// "Start again on this device": the account's notes go with its key (nothing of it re-enters a new pairing: B3).
    /// Only the notes file read now, as it is (review K09): one changed meanwhile, or unreadable, is an error (never left
    /// silently for a new key to pick up: review H2-N).
    fn devices_clear_notes(&self, account: &str) -> Result<(), String> {
        let _one = NOTES_LOCK.locked();
        self.devices.locked().unkept.retain(|(a, _, _)| a != account);
        match self.devices_notes_path(account) {
            Some(path) => match self.devices_notes_read(account)? {
                (_, Some(seen)) => orbiters_core::keystore::remove(&path, seen).map_err(|e| format!("{e:#}")),
                (_, None) => Ok(()),
            },
            None => {
                #[cfg(test)]
                {
                    if tests::FAIL_NOTES.with(|f| f.get()) {
                        return Err("refused (test)".into()); // i18n: not shown (the log)
                    }
                    self.devices.locked().notes_mem.remove(account);
                }
                Ok(())
            }
        }
    }

    /// At an actor's start: the invites on show and the friend alerts here, offered to it as start-up values (B2).
    fn devices_publish_all(&self) {
        let s = self.view();
        let mut inventory = Inventory::default();
        if let Some(vrchat) = shown_account(&s) {
            inventory.invites = s.launcher.invites.iter().map(|i| (i.clone(), vrchat.clone())).collect();
        }
        inventory.watches = watch_map(&s.friend_watch.watches);
        let mut rt = self.devices.locked();
        rt.known_watches = Some(inventory.watches.clone());
        if let Some(h) = rt.actor.as_ref() {
            let _ = h.tx.send(Msg::Inventory(inventory));
        }
    }

    /// The published state changed: invites that arrived here go to the other devices, under the Orbiters account that
    /// snapshot was published for (never relabelled with whoever is signed in by the time this runs: B1).
    pub(super) fn devices_observe(&self, previous: &Snapshot, published: &Snapshot) {
        if !published.settings.devices.sync || orbiters_core::slice::Slice::same(&previous.launcher, &published.launcher) {
            return;
        }
        let Some(vrchat) = shown_account(published) else { return };
        // Under the member that snapshot was published for, and only while that is the one signed in (B1).
        let stamp = self.devices_stamp_for(published.account.member.as_deref());
        for invite in &published.launcher.invites {
            if !previous.launcher.invites.iter().any(|i| i.id == invite.id) {
                self.devices_note(stamp.clone(), Note::InviteReceived { invite: invite.clone(), account: vrchat.clone() });
            }
        }
    }

    /// A boop put away here.
    pub(super) fn devices_dismissed(&self, boop: &str, stamp: Option<DevicesStamp>) -> bool {
        self.devices_note(stamp, Note::Dismissed { source: format!("boop:{boop}") }) // i18n: not shown (a key)
    }

    /// The Orbiters account signed in now ("production/42"), read with its identity epoch: what a hook captures AT THE PRESS
    /// and carries to the end of what it does (B1).
    pub(crate) fn devices_stamp(&self) -> Option<DevicesStamp> {
        let (epoch, account, ..) = self.devices_identity()?;
        let generation = self.devices.locked().actor.as_ref().filter(|h| h.account == account).map(|h| h.generation);
        Some(DevicesStamp { account, epoch, generation })
    }

    /// The VRChat account signed in here now (tests set it: no VRChat session in tests).
    pub(super) fn devices_vrchat_now(&self) -> Option<String> {
        #[cfg(test)]
        if let Some(v) = tests::VRCHAT_NOW.with(|v| v.borrow().clone()) {
            return Some(v);
        }
        self.vrchat_signed_in_now()
    }

    /// The stamp of the sign-in now, if it is `member`'s (a snapshot's observer: the member it was published for).
    pub(super) fn devices_stamp_for(&self, member: Option<&str>) -> Option<DevicesStamp> {
        self.devices_stamp().filter(|s| Some(s.account.as_str()) == member)
    }

    /// An invite or a request hidden here (and at VRChat when this device had a session for it), with the VRChat account it
    /// was hidden under, taken where it happened (F12, B1).
    pub(super) fn devices_invite_hidden(&self, id: &str, at_vrchat: bool, vrchat: Option<String>, stamp: Option<DevicesStamp>) -> bool {
        self.devices_note(stamp, Note::InviteHidden { id: id.to_string(), at_vrchat, account: vrchat })
    }

    /// The friend alerts as kept here now: what changed since they were last sent or applied, alert by alert.
    pub(super) fn devices_watches(&self, watches: &[Watch], stamp: Option<DevicesStamp>) -> bool {
        let current = watch_map(watches);
        let known = std::mem::replace(&mut self.devices.locked().known_watches, Some(current.clone()));
        // Nothing known yet to compare with: not a change of the person's, but what is here, offered as start-up values (B2).
        let Some(known) = known else {
            let rt = self.devices.locked();
            if let Some(h) = rt.actor.as_ref() {
                let _ = h.tx.send(Msg::Inventory(Inventory { watches: current, invites: Vec::new() }));
            }
            return true;
        };
        let account = stamp;
        let mut kept = true;
        for (source, body) in &current {
            if known.get(source) != Some(body) {
                kept &= self.devices_note(account.clone(), Note::WatchSet { source: source.clone(), body: body.clone() });
            }
        }
        for source in known.keys().filter(|s| !current.contains_key(*s)) {
            kept &= self.devices_note(account.clone(), Note::WatchGone { source: source.clone() });
        }
        kept
    }

    /// The link has something new about 3D views: into the view of the actor of `generation`, without waiting for that actor, which may
    /// be in the middle of a request to Orbiters.
    pub(crate) fn devices_reconstruction_shown(&self, generation: u64, link: &orbiters_device_reconstruct::Exchange) {
        self.update_if(|s| {
            let now = link.snapshot();
            if s.devices.generation != generation || now.is_none() || s.devices.reconstruction == now {
                return false;
            }
            s.devices.reconstruction = now;
            true
        });
    }

    /// A sharp picture of another computer's project came: the page looks at what is kept again. Straight into the view, as the others.
    pub(crate) fn devices_project_picture_came(&self, generation: u64, link: &orbiters_project_sync::Exchange) {
        self.update_if(|s| {
            let now = link.pictures();
            if s.devices.generation != generation || s.devices.project_pictures == now {
                return false;
            }
            s.devices.project_pictures = now;
            true
        });
    }

    /// What there is to say of the avatar Home asked the other computers for changed.
    pub(crate) fn devices_avatar_shown(&self, generation: u64, link: &orbiters_avatar_link::Exchange) {
        self.update_if(|s| {
            let now = link.snapshot();
            if s.devices.generation != generation || s.devices.avatar == now {
                return false;
            }
            s.devices.avatar = now;
            true
        });
    }

    /// Something the other computers are to be told of changed: a turn soon.
    pub(super) fn devices_tell(&self) {
        if let Some(h) = self.devices.locked().actor.as_ref() {
            let _ = h.tx.send(Msg::Sync);
        }
    }

    /// A press in Settings, My devices: to the current actor, if it is the one whose view the press was made on. One about a 3D view goes
    /// to the running link itself: the actor's requests to Orbiters may take 90 seconds, and a press waits five for the other computer.
    pub fn devices_command(self: &Shared, command: Command) {
        let epoch = self.identity_epoch();
        let rt = self.devices.locked();
        match rt.actor.as_ref() {
            Some(h) if h.generation == command.generation && matches!(command.action, Action::Reconstruct(_)) && h.reconstruction.running() => {
                let (link, current) = (h.reconstruction.clone(), !rt.stop && h.epoch == epoch && !h.fence.load(Ordering::SeqCst));
                drop(rt);
                if let (Action::Reconstruct(action), true) = (command.action, current) {
                    link.command(action);
                }
            }
            Some(h) if h.generation == command.generation && matches!(command.action, Action::ProjectPictures(_)) => {
                let (link, current) = (h.projects.clone(), !rt.stop && h.epoch == epoch && !h.fence.load(Ordering::SeqCst));
                drop(rt);
                if let (Action::ProjectPictures(names), true) = (command.action, current) {
                    link.want_pictures(names);
                }
            }
            Some(h) if h.generation == command.generation && matches!(command.action, Action::Avatar(_)) => {
                let (link, current) = (h.avatars.clone(), !rt.stop && h.epoch == epoch && !h.fence.load(Ordering::SeqCst));
                drop(rt);
                if let (Action::Avatar(action), true) = (command.action, current) {
                    link.command(action);
                }
            }
            Some(h) if h.generation == command.generation => {
                let retry = command.action == Action::Retry;
                // "Try again" also asks the supervisor (a replaced credential starts an actor that uses it: VERIFY5 B5).
                if retry {
                    self.rests.wake_all();
                }
                if h.tx.send(Msg::Act(command.action)).is_err() {
                    // Its thread is gone: deregistered, and a fresh one started (B7).
                    let generation = h.generation;
                    drop(rt);
                    self.devices_deregister(generation);
                    if retry {
                        self.devices.locked().offered = None;
                    }
                    self.rests.wake_all();
                }
            }
            // The gallery's asks about the other devices' pictures are not presses: an older view's are dropped quietly.
            Some(_) if matches!(command.action, Action::Pictures(_) | Action::Projects(_) | Action::ProjectPictures(_) | Action::Avatar(_) | Action::Reconstruct(_)) => {}
            Some(_) => {
                drop(rt);
                self.notify(NoticeKind::Info, tr("Your devices' view changed meanwhile. Look again, then press once more."));
            }
            // No actor (it ended, or is not offered): asked again from the start — the capability, the file (B5, B7).
            None if command.action == Action::Retry => {
                drop(rt);
                let mut rt = self.devices.locked();
                rt.offered = None;
                rt.read_failed.clear();
                drop(rt);
                self.rests.wake_all();
            }
            None => {}
        }
    }

    /// Ends the devices' threads (the service quits).
    pub(super) fn stop_devices(&self) {
        self.devices.locked().stop = true;
        self.devices_stop_actor();
    }

    /// Tests: an actor of this controller for the account signed in now, on `link`, not started on a thread: the test pumps it.
    #[cfg(test)]
    pub(super) fn devices_actor_for_tests(self: &Shared, make: MakeLink) -> (Actor, mpsc::Receiver<Msg>) {
        let (account, ctx) = account_of(&self.view()).expect("signed in");
        let (tx, rx) = mpsc::channel();
        let fence = Arc::new(AtomicBool::new(false));
        let generation = {
            let mut rt = self.devices.locked();
            rt.generation += 1;
            rt.actor = Some(Handle { projects: Default::default(), reconstruction: Default::default(), avatars: Default::default(), friends: Default::default(), tx, shares: true, generation: rt.generation, account: account.clone(), epoch: self.identity_epoch(), cred: String::new(), fence: fence.clone() });
            rt.offered = Some((account.clone(), true, super::unix_ms()));
            rt.known_watches = Some(watch_map(&self.view().friend_watch.watches));
            rt.generation
        };
        let epoch = self.identity_epoch();
        (Actor::new(self.clone(), account, ctx, generation, epoch, fence, make, None, None, Arc::new(Mutex::new(None))), rx)
    }
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;
