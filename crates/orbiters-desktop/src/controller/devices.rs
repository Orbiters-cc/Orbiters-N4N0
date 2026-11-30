//! My devices (stream F of 2026-11-30, protocol v2, contracts `Docs/n4n0-devices.md`): this app among the member's other
//! Orbiters apps. Off until Settings, My devices, switches it on ([`DevicesSettings::sync`]), and absent where this computer
//! cannot keep the key safely ([`HERE`]`.devices`) or Orbiters does not offer it to the member (its capability call).
//!
//! One ACTOR per Orbiters account and environment (DESIGN-V2 §7): a single thread owns that account's [`Engine`] (its verified
//! device log, key ring, mailbox and durable outbox), its connection and its sealed file; everything else only sends it messages.
//! Switching account or environment stops it and starts another with a new generation; every press carries the generation of
//! the view it was made on and is refused when it is not the current one. No mutex is held across a request.
//!
//! What a device writes is only what changed here: what another device wrote is applied, never written back unchanged. A change
//! noted here is written into the account's outbox and its file before anything else, and leaves it only once Orbiters took it.

use super::{Controller, NoticeKind, Shared};
use crate::state::Snapshot;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::here::HERE;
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
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DAY_MS: u64 = 24 * 3600 * 1000;
/// How long an invite stays in the mailbox (VRChat's own expire sooner); the rest is refreshed by its writer.
const INVITE_TTL: u64 = 3 * DAY_MS;
const LONG_TTL: u64 = 30 * DAY_MS;
/// A catch-up at least this often, whatever the stream says.
const TICK: Duration = Duration::from_secs(60);
const RETRY_MOST: Duration = Duration::from_secs(300);
const CAPABILITY_EVERY_MS: u64 = 3600 * 1000;
const STREAM_IDLE: Duration = Duration::from_secs(70);
const EVENT_MOST: usize = 64 * 1024;
/// The most an answer of Orbiters may hold (a mailbox page of 50 items of 16 KB is under it).
const ANSWER_MOST: u64 = 4 << 20;
/// Hides still to be done at VRChat (each waits for a session of its account), at most.
const INTENTS_MOST: usize = 200;

pub use crate::devices::{name_of, platform, platform_name, Action, CodeOp, Command, Joining, Request, ResetView, Shown, State, Status};

/// Something done here that the other devices should know.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Note {
    Dismissed { source: String },
    InviteReceived { invite: Invite, account: String },
    InviteHidden { id: String, at_vrchat: bool },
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

pub(super) enum Msg {
    /// A hint that something changed (the stream's events): catch up.
    Sync,
    /// The stream opened again: read everything.
    Resync,
    Note(Note),
    Act(Action),
    /// From the direct link (`device_link.rs`), when it runs.
    Link(crate::device_link::ToActor),
    Stop,
}

struct Handle {
    tx: mpsc::Sender<Msg>,
    generation: u64,
    account: String,
}

#[derive(Default)]
pub(super) struct Runtime {
    actor: Option<Handle>,
    generation: u64,
    stop: bool,
    /// The friend alerts as last sent or applied here (source → body): what a local change is compared with.
    known_watches: Option<BTreeMap<String, Value>>,
    /// What was already told (requests by session, resets by genesis, states): once each.
    told: Vec<String>,
}

/// The service's HTTPS way to `/n4n0/devices`, with the member's credential.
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

fn https(api: &orbiters_core::account::Api, token: &str) -> Https {
    let config = ureq::Agent::config_builder().http_status_as_error(false).middleware(orbiters_core::origin::guard).tls_config(orbiters_core::http_tls()).timeout_global(Some(Duration::from_secs(20))).build();
    Https { base: api.url("n4n0/devices"), token: token.to_string(), agent: config.into() }
}

// ---- The sealed file of one account ---------------------------------------------------------------------------------------

const STATE_ENTROPY: &[u8] = b"orbiters-devices-v2"; // i18n: not shown (a seal's label)

/// One account's file: its device key (a key per account and environment: a removed or forgotten one is never used again),
/// the engine's state (verified log, key ring, mailbox, outbox) and the hides still to be done at VRChat.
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
}

/// Where an account's file is (sealed for this user): none in tests.
fn file_of(account: &str) -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let name: String = account.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(orbiters_core::paths::config_dir().join(format!("devices-v2-{name}.bin"))) // i18n: not shown (a file name)
}

fn read_file(account: &str) -> Option<File> {
    let path = file_of(account)?;
    match orbiters_core::sealed::read::<File>(&path, STATE_ENTROPY) {
        Ok(f) => f.filter(|f| f.account == account),
        Err(e) => {
            orbiters_core::log_warn!("devices: the devices' file could not be read ({e:#})", e = e); // i18n: not shown (the log)
            None
        }
    }
}

fn key_of(text: &str) -> Option<DeviceKey> {
    let bytes = zeroize::Zeroizing::new(orbiters_sync::ids::from_b64u(text).ok()?);
    let secret = zeroize::Zeroizing::new(<[u8; 32]>::try_from(bytes.as_slice()).ok()?);
    Some(DeviceKey::from_bytes(&secret))
}

/// The account a snapshot is signed in to ("production/42"), and its environment's name in the signatures.
fn account_of(s: &Snapshot) -> Option<(String, Ctx)> {
    let account = s.account.member.clone()?;
    let (env, member) = account.split_once('/')?;
    Some((account.clone(), Ctx { env: env.to_string(), member: member.parse().ok()? }))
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

/// A failure, as the person reads it.
fn fail_text(f: &Fail) -> String {
    match f {
        Fail::Unreachable => tr("Orbiters can't be reached for your devices right now.").to_string(),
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
            "outbox_full" => tr("Too many changes wait to reach your other devices. They are kept until Orbiters can be reached."),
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
    intents: Vec<Intent>,
    code_for: Option<CodeOp>,
    offers: Vec<Session>,
    /// Whether Orbiters offers devices here, and when it was last asked.
    capable: Option<bool>,
    capable_at: u64,
    failures: u32,
    unreachable: bool,
    busy: bool,
    /// The device session, shared with the stream's thread.
    session: Arc<Mutex<Option<String>>>,
    /// The direct link between the member's devices (experimental, off by default), while this device is a member.
    direct: Option<crate::device_link::AccountLink>,
}

impl Actor {
    fn new(ctl: Shared, account: String, ctx: Ctx, generation: u64, make_link: MakeLink, file: Option<File>) -> Self {
        let file = file.unwrap_or_default();
        let key = key_of(&file.key).unwrap_or_else(DeviceKey::generate);
        let link = make_link(&DeviceKey::from_bytes(&key.to_bytes()));
        let engine = Engine::new(ctx, key, file.state);
        Self { ctl, account, generation, engine, link, make_link, intents: file.intents, code_for: None, offers: Vec::new(), capable: None, capable_at: 0, failures: 0, unreachable: false, busy: false, session: Arc::new(Mutex::new(None)), direct: None }
    }

    fn current(&self) -> bool {
        let rt = self.ctl.devices.locked();
        !rt.stop && rt.actor.as_ref().is_some_and(|h| h.generation == self.generation)
    }

    /// The account's file, written after every change of the engine (before the person is told it is done).
    fn save(&self) {
        let Some(path) = file_of(&self.account) else { return };
        let mut key = b64(self.engine.key().to_bytes().as_ref());
        let file = File { account: self.account.clone(), key: key.clone(), state: self.engine.st.clone(), intents: self.intents.clone() };
        orbiters_core::sealed::write(&path, &file, STATE_ENTROPY).or_log("the devices' state could not be kept");
        zeroize::Zeroize::zeroize(&mut key);
    }

    /// One message; false: stop.
    pub(super) fn handle(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Stop => return false,
            Msg::Sync => {}
            Msg::Resync => self.engine.resync(),
            Msg::Note(note) => {
                self.note(note);
                self.save();
            }
            Msg::Act(action) => self.act(action),
            Msg::Link(message) => {
                if let Some(direct) = &mut self.direct {
                    direct.message(message, &mut self.engine, super::unix_ms());
                }
            }
        }
        true
    }

    /// The direct link, after a turn: running while the setting is on and this device is a member, with this account's key
    /// (a new key, a new link); fed with the verified roster and the others' addresses.
    fn link_turn(&mut self, now: u64) {
        let on = self.ctl.view().settings.experimental.device_link && self.capable != Some(false) && self.engine.ready();
        if !on || self.direct.as_ref().is_some_and(|l| l.id() != self.engine.id()) {
            self.direct = None;
        }
        if !on {
            return;
        }
        if self.direct.is_none() {
            let tx = self.ctl.devices.locked().actor.as_ref().filter(|h| h.generation == self.generation).map(|h| h.tx.clone());
            let Some(tx) = tx else { return };
            let tx = Mutex::new(tx);
            let wake: crate::device_link::Wake = Arc::new(move |m| {
                let _ = tx.locked().send(Msg::Link(m));
            });
            self.direct = crate::device_link::AccountLink::start(&self.engine, wake);
        }
        if let Some(direct) = &mut self.direct {
            direct.turn(&self.engine, now);
        }
    }

    /// A change noted here, into the outbox (deduplicated against what the mailbox holds). Only while the feature is offered.
    fn note(&mut self, note: Note) {
        if self.capable == Some(false) {
            return;
        }
        let now = super::unix_ms();
        let op = b64(&orbiters_sync::keys::random32()[..12]);
        let e = &mut self.engine;
        let written = match &note {
            Note::Dismissed { source } => e.write(&op, "dismissed", source, json!({ "at": now }), false, LONG_TTL, now),
            Note::InviteReceived { invite, account } => {
                if e.record("invite", &invite.id).is_some() {
                    Ok(())
                } else {
                    e.write(&op, "invite", &invite.id, json!({ "account": account, "invite": invite }), false, INVITE_TTL, now)
                }
            }
            Note::InviteHidden { id, at_vrchat } => {
                let account = e.record("invite", id).and_then(|r| r.body["account"].as_str().map(str::to_string));
                e.write(&op, "invite", id, json!({ "at_vrchat": at_vrchat, "account": account }), true, INVITE_TTL, now)
            }
            Note::WatchSet { source, body } => {
                if e.record("alert", source).is_some_and(|r| !r.deleted && r.body == *body) {
                    Ok(())
                } else {
                    e.write(&op, "alert", source, body.clone(), false, LONG_TTL, now)
                }
            }
            Note::WatchGone { source } => {
                if e.record("alert", source).is_some_and(|r| !r.deleted) {
                    e.write(&op, "alert", source, Value::Null, true, LONG_TTL, now)
                } else {
                    Ok(())
                }
            }
        };
        if let Err(f) = written {
            orbiters_core::log_warn!("devices: a change could not be queued ({f})", f = f); // i18n: not shown (the log)
        }
    }

    /// One turn: the capability, the log and keys, the mailbox, pairings, what waits, the hides at VRChat; then the view.
    pub(super) fn turn(&mut self) {
        let now = super::unix_ms();
        if self.capable.is_none() || now.saturating_sub(self.capable_at) > CAPABILITY_EVERY_MS {
            match self.link.capable() {
                Ok(c) => {
                    self.capable = Some(c);
                    self.capable_at = now;
                }
                Err(_) if self.capable.is_some() => {}
                Err(_) => {
                    self.unreachable = true;
                    self.failures += 1;
                    self.show();
                    return;
                }
            }
        }
        if self.capable == Some(false) {
            self.show();
            return;
        }
        let was = self.engine.st.status;
        let result = (|| -> Result<Vec<Change>, Fail> {
            let changes = self.engine.sync(&mut *self.link, now)?;
            self.engine.pair_advance(&mut *self.link, now)?;
            self.engine.flush(&mut *self.link, now)?;
            Ok(changes)
        })();
        match result {
            Ok(changes) => {
                self.failures = 0;
                self.unreachable = false;
                self.apply(&changes);
            }
            Err(Fail::Unreachable) => {
                self.failures += 1;
                self.unreachable = true;
            }
            Err(f) => orbiters_core::log_warn!("devices: {f}", f = f), // i18n: not shown (the log)
        }
        if self.engine.ready() {
            self.publish_self(now);
            self.offers = self.engine.offers(&mut *self.link).unwrap_or_default();
            let _ = self.engine.flush(&mut *self.link, now);
        } else {
            self.offers.clear();
        }
        self.do_intents(now);
        self.link_turn(now);
        *self.session.locked() = self.link.session();
        self.save();
        self.tell(was);
        self.show();
    }

    /// This device's name and platform, as the others show it (an item `device` about itself).
    fn publish_self(&mut self, now: u64) {
        let name = name_of(&self.ctl.view().settings.devices.name);
        let me = self.engine.id().to_string();
        let body = json!({ "name": name, "platform": platform() });
        let same = self.engine.record("device", &me).is_some_and(|r| r.body == body);
        let waiting = self.engine.st.outbox.iter().any(|p| p.kind == "device");
        if !same && !waiting {
            let op = b64(&orbiters_sync::keys::random32()[..12]);
            if let Err(f) = self.engine.write(&op, "device", &me, body, false, LONG_TTL, now) {
                orbiters_core::log_warn!("devices: the device's name could not be queued ({f})", f = f); // i18n: not shown (the log)
            }
        }
    }

    /// What other devices wrote, applied here.
    fn apply(&mut self, changes: &[Change]) {
        if changes.is_empty() {
            return;
        }
        let ctl = self.ctl.clone();
        let mut boops = Vec::new();
        for change in changes {
            let Some(record) = &change.record else { continue };
            match change.kind.as_str() {
                "dismissed" => {
                    if let Some(id) = record.source.strip_prefix("boop:") {
                        boops.push(id.to_string());
                    }
                }
                "invite" if record.deleted && !record.body["at_vrchat"].as_bool().unwrap_or(false) => {
                    if let Some(vrchat) = record.body["account"].as_str() {
                        if !self.intents.iter().any(|i| i.invite == record.source) && self.intents.len() < INTENTS_MOST {
                            self.intents.push(Intent { invite: record.source.clone(), vrchat: vrchat.to_string(), at: super::unix_ms() });
                        }
                    }
                }
                _ => {}
            }
        }
        if !boops.is_empty() {
            ctl.launcher_dismissed_elsewhere(&boops);
        }
        self.merge_invites();
        self.merge_watches(changes);
    }

    /// The invites other devices received for the VRChat account on show here, in its list; the hidden ones out of it.
    fn merge_invites(&self) {
        let records = self.engine.records("invite");
        let hidden: Vec<String> = records.iter().filter(|r| r.deleted).map(|r| r.source.clone()).collect();
        let live: Vec<(String, Invite)> = records.iter().filter(|r| !r.deleted).filter_map(|r| Some((r.body["account"].as_str()?.to_string(), serde_json::from_value(r.body["invite"].clone()).ok()?))).collect();
        if self.ctl.view().launcher.invites.iter().any(|i| hidden.contains(&i.id)) {
            self.ctl.forget_launcher(|l| l.invites.retain(|i| !hidden.contains(&i.id)));
        }
        if let Some(account) = shown_account(&self.ctl.view()) {
            let theirs: Vec<Invite> = live.into_iter().filter(|(whose, _)| *whose == account).map(|(_, i)| i).collect();
            if !theirs.is_empty() {
                self.ctl.publish_invites_from_devices(&account, &theirs);
            }
        }
    }

    /// The friend alerts other devices changed: one list everywhere. An alert that only expired from the mailbox stays here.
    fn merge_watches(&self, changes: &[Change]) {
        let changed: Vec<_> = changes.iter().filter(|c| c.kind == "alert").filter_map(|c| c.record.clone()).collect();
        if changed.is_empty() {
            return;
        }
        let ctl = &self.ctl;
        ctl.friend_watch_load();
        let mut kept = None;
        ctl.update_if(|s| {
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
            if watches == s.friend_watch.watches {
                return false;
            }
            s.friend_watch.watches = watches.clone();
            kept = Some(watches);
            true
        });
        // What was applied is known: never written back as a change of this device's.
        let now = ctl.view().friend_watch.watches.clone();
        if let Some(known) = ctl.devices.locked().known_watches.as_mut() {
            for record in changed.iter().filter(|r| r.deleted) {
                known.remove(&record.source);
            }
            for (source, body) in watch_map(&now) {
                known.insert(source, body);
            }
        }
        if let Some(watches) = kept {
            ctl.friend_watch_keep(&watches);
        }
    }

    /// Hides made elsewhere where VRChat had no session: done here when this device has one for that VRChat account, said once
    /// done; given up after the invite's life.
    fn do_intents(&mut self, now: u64) {
        if self.intents.is_empty() {
            return;
        }
        let mut done = Vec::new();
        for intent in &self.intents {
            if self.ctl.launcher_hide_at_vrchat(&intent.invite, Some(&intent.vrchat)) {
                done.push(intent.invite.clone());
            }
        }
        for id in &done {
            self.note(Note::InviteHidden { id: id.clone(), at_vrchat: true });
        }
        self.intents.retain(|i| !done.contains(&i.invite) && now.saturating_sub(i.at) < INVITE_TTL);
    }

    /// A press.
    fn act(&mut self, action: Action) {
        let now = super::unix_ms();
        self.busy = true;
        self.show();
        let name = name_of(&self.ctl.view().settings.devices.name);
        let id = |text: &str| text.parse::<DeviceId>().map_err(|_| Fail::Refused("bad_request".into()));
        let sid = |text: &str| sid_of(text).ok_or(Fail::Refused("bad_request".into()));
        let mut code_for = self.code_for;
        let result = {
            let link = &mut *self.link;
            let e = &mut self.engine;
            match &action {
                Action::RequestCode(op) => e.request_code(link, grant(*op)).map(|_| code_for = Some(*op)),
                Action::EnterCode(op, code) => e.genesis(link, grant(*op), code.trim(), now).map(|_| code_for = None),
                Action::Join => e.pair_open(link, &name, platform(), now),
                Action::Compare(s) => sid(s).and_then(|s| e.pair_compare(link, &s, now)),
                Action::SameCode => e.pair_same_code(link),
                Action::Add(d) => id(d).and_then(|d| e.pair_add(link, &d, now)),
                Action::Cancel(s) => sid(s).and_then(|s| e.pair_cancel(link, &s, now)),
                Action::Remove(d) => id(d).and_then(|d| e.remove(link, &d, now)),
                Action::Leave => e.leave(link, now),
                Action::AnswerReset(accept) => e.answer_reset(link, *accept),
                Action::Forget | Action::Rename(_) | Action::Retry => Ok(()),
            }
        };
        self.code_for = code_for;
        match &action {
            Action::Forget => self.forget(),
            Action::Rename(_) | Action::Retry => {
                self.engine.resync();
                self.capable = None;
                self.failures = 0;
            }
            _ => {}
        }
        self.busy = false;
        self.save();
        if let Err(f) = result {
            orbiters_core::log_warn!("devices: {action:?}: {f}", action = action, f = f); // i18n: not shown (the log)
            self.ctl.notify(NoticeKind::Error, fail_text(&f));
        }
        self.turn();
    }

    /// Out of a stopped or removed state, by the person's choice: a new key, nothing kept of this account here.
    fn forget(&mut self) {
        if let Some(path) = file_of(&self.account) {
            orbiters_core::sealed::remove(&path).or_log("the devices' file could not be removed");
        }
        let key = DeviceKey::generate();
        self.link = (self.make_link)(&DeviceKey::from_bytes(&key.to_bytes()));
        self.engine = Engine::new(self.engine.ctx.clone(), key, Kept::default());
        self.intents.clear();
        self.code_for = None;
        self.ctl.devices.locked().told.clear();
    }

    /// Said once each: a device asking to join, a start over waiting, this device removed, stopped or replaced.
    fn tell(&mut self, was: Standing) {
        let mut said: Vec<(String, NoticeKind, String, String)> = Vec::new();
        for s in &self.offers {
            let text = fill(&tr("{name} ({platform}) asks to join your devices. Compare its code in Settings, My devices, before adding it."), &[("name", &s.name), ("platform", &platform_name(&s.platform))]);
            said.push((format!("ask:{}", b64(&s.id)), NoticeKind::Info, tr("A new device asks to join").to_string(), text));
        }
        if let Some(p) = &self.engine.st.pending_reset {
            let own = self.engine.st.own_genesis.as_ref().is_some_and(|(g, _)| g.hash(&self.engine.ctx) == p.genesis);
            if !own {
                let text = fill(&tr("{name} asked to reset your devices. If that was not you, press This was not me in Settings, My devices, and change your Orbiters password."), &[("name", &if p.name.is_empty() { p.by.to_string()[..6].to_string() } else { p.name.clone() })]);
                said.push((format!("reset:{}", b64(&p.genesis)), NoticeKind::Warning, tr("Someone asked to reset your devices").to_string(), text));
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
                said.push((format!("state:{now:?}:{}", super::unix_ms()), NoticeKind::Warning, tr("My devices").to_string(), text.to_string()));
            }
        }
        for (key, kind, title, text) in said {
            {
                let mut rt = self.ctl.devices.locked();
                if rt.told.contains(&key) {
                    continue;
                }
                rt.told.push(key);
            }
            let shown = crate::system_notice::here() && crate::system_notice::show(&title, &text).map_err(|e| orbiters_core::log_warn!("devices: the notification was not shown ({e})", e = e)).is_ok(); // i18n: not shown (the log)
            // A warning shows in the window too, whatever the system showed.
            if !shown || kind == NoticeKind::Warning {
                self.ctl.notify(kind, text);
            }
        }
    }

    /// The view of this account's devices, published while this actor is the current one.
    pub(super) fn show(&mut self) {
        if !self.current() {
            return;
        }
        let status = self.status();
        self.ctl.update_if(|s| {
            let changed = s.devices != status;
            s.devices = status;
            changed
        });
    }

    fn status(&mut self) -> Status {
        let e = &mut self.engine;
        let me = e.id();
        let names: BTreeMap<String, (String, String)> = e.records("device").into_iter().map(|r| (r.source.clone(), (r.body["name"].as_str().unwrap_or("").to_string(), r.body["platform"].as_str().unwrap_or("").to_string()))).collect();
        let name_of_id = |id: &DeviceId| names.get(&id.to_string()).map(|(n, _)| n.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string()[..6].to_string());
        let state = if self.capable == Some(false) {
            State::Absent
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
        });
        let now = super::unix_ms();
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
            not_synced: e.st.outbox.len(),
            paused: !e.may_pair(now),
            busy: self.busy,
            this_link: self.direct.as_ref().and_then(|l| l.this_line()),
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
    loop {
        let wait = if actor.failures > 0 { TICK.saturating_mul(1 << actor.failures.min(3)).min(RETRY_MOST) } else { TICK };
        // A change of the link's status asks for the view only, not a turn (no request to Orbiters).
        let mut view_only = true;
        match rx.recv_timeout(wait) {
            Ok(msg) => {
                view_only &= matches!(msg, Msg::Link(crate::device_link::ToActor::Show));
                if !actor.handle(msg) {
                    return;
                }
                while let Ok(msg) = rx.try_recv() {
                    view_only &= matches!(msg, Msg::Link(crate::device_link::ToActor::Show));
                    if !actor.handle(msg) {
                        return;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => view_only = false,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if !actor.current() {
            return;
        }
        if view_only {
            actor.show();
        } else {
            actor.turn();
        }
    }
}

impl Controller {
    /// Starts the devices' supervisor: it starts the actor of the account signed in while My devices is on, and stops it otherwise.
    pub(super) fn start_devices(self: &Shared) {
        let ctl = self.clone();
        let rest = self.rest("devices", |s| (s.settings.devices.sync, s.account.member.clone())); // i18n: not shown (a loop's name)
        std::thread::Builder::new()
            .name("devices".into()) // i18n: not shown (a thread's name)
            .spawn(move || loop {
                if ctl.devices.locked().stop {
                    ctl.devices_stop_actor();
                    return;
                }
                ctl.devices_supervise();
                rest.wait(None);
            })
            .or_log("a thread could not be started");
    }

    /// The actor wanted now: none (off, signed out, not here), or the account's; started or kept.
    fn devices_supervise(self: &Shared) {
        let snap = self.view();
        let wanted = if !snap.settings.devices.sync {
            Err(State::Off)
        } else if !HERE.devices {
            Err(State::Absent)
        } else {
            match (account_of(&snap), self.account_api()) {
                (Some(a), Some(api)) => Ok((a, api)),
                _ => Err(State::SignedOut),
            }
        };
        match wanted {
            Err(state) => {
                self.devices_stop_actor();
                self.update_if(|s| {
                    let next = Status { state: state.clone(), ..Default::default() };
                    let changed = s.devices != next;
                    s.devices = next;
                    changed
                });
            }
            Ok(((account, ctx), (api, token))) => {
                if self.devices.locked().actor.as_ref().is_some_and(|h| h.account == account) {
                    return;
                }
                self.devices_stop_actor();
                let name = name_of(&snap.settings.devices.name);
                let make = {
                    let (api, token) = (api.clone(), token.clone());
                    Box::new(move |key: &DeviceKey| Box::new(Remote::new(AnyTransport(Box::new(https(&api, &token))), DeviceKey::from_bytes(&key.to_bytes())).named(&name)) as Box<dyn Link>) as MakeLink
                };
                let url = format!("{}/events", api.url("n4n0/devices")); // i18n: not shown (a path)
                self.devices_spawn(account, ctx, make, read_file_any, Some((url, token)));
            }
        }
    }

    /// Starts an actor for `account` (its file read by `load`), and the thread that follows its event stream (`events`).
    fn devices_spawn(self: &Shared, account: String, ctx: Ctx, make: MakeLink, load: fn(&str) -> Option<File>, events: Option<(String, String)>) {
        let (tx, rx) = mpsc::channel();
        let generation = {
            let mut rt = self.devices.locked();
            rt.generation += 1;
            rt.actor = Some(Handle { tx: tx.clone(), generation: rt.generation, account: account.clone() });
            rt.known_watches = None;
            rt.generation
        };
        self.update_if(|s| {
            let next = Status { state: State::Connecting, generation, ..Default::default() };
            let changed = s.devices != next;
            s.devices = next;
            changed
        });
        let file = load(&account);
        let actor = Actor::new(self.clone(), account, ctx, generation, make, file);
        let session = actor.session.clone();
        std::thread::Builder::new()
            .name("devices-actor".into()) // i18n: not shown (a thread's name)
            .spawn(move || run(actor, rx))
            .or_log("a thread could not be started");
        if let Some((url, token)) = events {
            self.devices_follow(generation, tx, session, url, token);
        }
        // What is here now goes to the other devices once (a set: nothing is removed elsewhere by it).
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
                    let headers = [("X-Orbiters-Device-Session", s.as_str())]; // i18n: not shown (a header)
                    let opened = tx.send(Msg::Resync).is_ok();
                    let followed = super::event_stream::follow_with(&url, &token, &headers, STREAM_IDLE, EVENT_MOST, current, |_, _| tx.send(Msg::Sync).is_ok());
                    if !opened || !current() {
                        return;
                    }
                    failures = if followed.is_ok() { 0 } else { failures + 1 };
                    std::thread::sleep(Duration::from_secs(5).saturating_mul(1 << failures.min(5)).min(RETRY_MOST));
                }
            })
            .or_log("a thread could not be started");
    }

    fn devices_stop_actor(&self) {
        let mut rt = self.devices.locked();
        if let Some(h) = rt.actor.take() {
            let _ = h.tx.send(Msg::Stop);
        }
    }

    /// Something done here, for the other devices, under the account signed in now: to that account's actor only. Made while no
    /// actor of that account runs (a switch under way), it is not kept: nothing is ever sent under another account.
    fn devices_note(&self, note: Note) {
        if !self.view().settings.devices.sync {
            return;
        }
        let Some((account, _)) = account_of(&self.view()) else { return };
        let rt = self.devices.locked();
        match rt.actor.as_ref().filter(|h| h.account == account) {
            Some(h) => {
                let _ = h.tx.send(Msg::Note(note));
            }
            None => orbiters_core::log_info!("devices: a change made while no account's devices ran was not kept"), // i18n: not shown (the log)
        }
    }

    /// At an actor's start: the invites on show and the friend alerts here (never a deletion: an alert this device misses may be
    /// another's new one).
    fn devices_publish_all(&self) {
        let s = self.view();
        if let Some(vrchat) = shown_account(&s) {
            for invite in &s.launcher.invites {
                self.devices_note(Note::InviteReceived { invite: invite.clone(), account: vrchat.clone() });
            }
        }
        let current = watch_map(&s.friend_watch.watches);
        self.devices.locked().known_watches = Some(current.clone());
        for (source, body) in current {
            self.devices_note(Note::WatchSet { source, body });
        }
    }

    /// The published state changed: invites that arrived here go to the other devices.
    pub(super) fn devices_observe(&self, previous: &Snapshot, published: &Snapshot) {
        if !published.settings.devices.sync || orbiters_core::slice::Slice::same(&previous.launcher, &published.launcher) {
            return;
        }
        let Some(account) = shown_account(published) else { return };
        for invite in &published.launcher.invites {
            if !previous.launcher.invites.iter().any(|i| i.id == invite.id) {
                self.devices_note(Note::InviteReceived { invite: invite.clone(), account: account.clone() });
            }
        }
    }

    /// A boop put away here.
    pub(super) fn devices_dismissed(&self, boop: &str) {
        self.devices_note(Note::Dismissed { source: format!("boop:{boop}") }); // i18n: not shown (a key)
    }

    /// An invite or a request hidden here (and at VRChat when this device had a session for it).
    pub(super) fn devices_invite_hidden(&self, id: &str, at_vrchat: bool) {
        self.devices_note(Note::InviteHidden { id: id.to_string(), at_vrchat });
    }

    /// The friend alerts as kept here now: what changed since they were last sent or applied, alert by alert.
    pub(super) fn devices_watches(&self, watches: &[Watch]) {
        let current = watch_map(watches);
        let known = std::mem::replace(&mut self.devices.locked().known_watches, Some(current.clone()));
        let Some(known) = known else {
            for (source, body) in current {
                self.devices_note(Note::WatchSet { source, body });
            }
            return;
        };
        for (source, body) in &current {
            if known.get(source) != Some(body) {
                self.devices_note(Note::WatchSet { source: source.clone(), body: body.clone() });
            }
        }
        for source in known.keys().filter(|s| !current.contains_key(*s)) {
            self.devices_note(Note::WatchGone { source: source.clone() });
        }
    }

    /// A press in Settings, My devices: to the current actor, if it is the one whose view the press was made on.
    pub fn devices_command(self: &Shared, command: Command) {
        let rt = self.devices.locked();
        match rt.actor.as_ref() {
            Some(h) if h.generation == command.generation => {
                let _ = h.tx.send(Msg::Act(command.action));
            }
            Some(_) => {
                drop(rt);
                self.notify(NoticeKind::Info, tr("Your devices' view changed meanwhile. Look again, then press once more."));
            }
            None if command.action == Action::Retry => {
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
        let generation = {
            let mut rt = self.devices.locked();
            rt.generation += 1;
            rt.actor = Some(Handle { tx, generation: rt.generation, account: account.clone() });
            rt.generation
        };
        (Actor::new(self.clone(), account, ctx, generation, make, None), rx)
    }
}

/// The file of an account, if this computer has one.
fn read_file_any(account: &str) -> Option<File> {
    read_file(account)
}

#[cfg(test)]
#[path = "devices_tests.rs"]
mod tests;
