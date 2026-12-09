//! Orbiters messages in Social (batch 1204, contracts `Docs/n4n0-messages.md`; the owner, 2026-12-04: "As soon as both
//! users have orbiters N4N0 and are logged in on orbiters, then it should switch it on automatically, no question or option
//! to enable").
//!
//! One thread, signed in to Orbiters only: it asks whether Orbiters carries messages for this member (`GET
//! /n4n0/messages`, every ten minutes; nothing of them shows until it says so), reports this app (its key, the VRChat
//! account on show in Social and that account's friends as hashes) and learns which friends can get them now, keeps the
//! messages' event stream open (it only says "something waits": `wake`), reads the inbox then (and every minute while the
//! stream is down), opens each box with this app's key and keeps what passes [`accept`] in the account's Social log before
//! telling Orbiters it may forget it. What the person writes waits in [`Runtime::pending`] until Orbiters took it, sealed for
//! each of the friend's apps; a friend's apps that changed meanwhile are sealed for again once.
//!
//! The text never reaches Orbiters in the clear: see `social_seal` for what that does not protect against.

use super::rest::{sooner, until, Part};
use super::social_seal::{self as seal, Keys, Plain};
use super::Shared;
use crate::parts::social::{Pending, ORBITERS_TEXT_MAX};
use orbiters_core::account::Api;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_core::social::{Entry, Kind, Way};
use orbiters_i18n::tr;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Its failures said only when they last (batch 1209).
static MESSAGES_EVENTS: super::streak::Quiet = super::streak::Quiet::new("messages events"); // i18n: not shown (the log)

/// The shortest rest of the thread (tests: shorter, and the waits below too, so that a test takes seconds).
const TURN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 2 });
/// How often Orbiters is asked again whether it carries messages for this member.
const GATE_EVERY: Duration = Duration::from_secs(600);
/// After no answer at all: asked again sooner.
const GATE_RETRY: Duration = Duration::from_secs(60);
/// How often this app reports itself (what keeps it reachable: the server forgets an app after 14 days).
const REPORT_EVERY: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 600 });
/// After a report that did not go through: this, doubling at each failure in a row up to [`REPORT_EVERY`] (review 1204 #8).
const REPORT_RETRY: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });
const REPORT_RETRY_MOST: Duration = Duration::from_secs(if cfg!(test) { 24 } else { 600 });
/// A message not taken by Orbiters within this is not sent, with why (review 1204 #7): never "Sending…" for ever.
const SENDING_MOST: Duration = Duration::from_secs(if cfg!(test) { 6 } else { 45 });
/// The inbox is read this often while the stream is down, and at least this often anyway.
const INBOX_EVERY: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });
const INBOX_ANYWAY: Duration = Duration::from_secs(600);
/// Pages of the inbox read at one look (100 each).
const INBOX_PAGES: usize = 20;
/// The server pings every 20 s: silent this long, the stream is opened again.
const STREAM_IDLE: Duration = Duration::from_secs(70);
const STREAM_RETRY: Duration = Duration::from_secs(5);
const STREAM_RETRY_MOST: Duration = Duration::from_secs(300);
const EVENT_MOST: usize = 16 * 1024;
/// The most friends reported (the server's).
const FRIENDS_MOST: usize = 5000;
/// One request's most.
const TIMEOUT: Duration = Duration::from_secs(15);
/// The thread's name for its rests.
const LOOP: &str = "social-messages";

/// The server and the credential of the member it is for.
type Stamp = (String, String);

/// One of a friend's apps: its id and its public key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub device: String,
    pub key: String,
}

/// What the thread holds.
#[derive(Default)]
pub(super) struct Runtime {
    /// The member it is for.
    identity: Option<Stamp>,
    /// Whether Orbiters carries messages for them (`None`: not known yet), and when to ask again.
    open: Option<bool>,
    gate_due: Option<Instant>,
    keys: Option<Arc<Keys>>,
    /// Why the key could not be read (asked again after [`GATE_EVERY`]).
    keys_failed: Option<Instant>,
    /// The VRChat account Orbiters last took this app's report for, and the friends' digest it took.
    reported: Option<String>,
    friends_sent: Option<u64>,
    report_due: Option<Instant>,
    /// The account and friends' digest last tried (taken or not), and the failures in a row: another try of the same waits
    /// for `report_due`, whatever else is due (review 1204 #8).
    attempt: Option<(String, u64)>,
    report_failures: u32,
    /// The VRChat account on show in Social at the last turn: the inbox, the stream and the queue only run for a report of it.
    current: Option<String>,
    /// When each message of the queue was written or tried again (its op).
    queued: BTreeMap<String, Instant>,
    /// The account was refused (not a proven link): why, in the person's language.
    problem: Option<String>,
    /// The friends who can get messages now, with their apps.
    contacts: BTreeMap<String, Vec<Device>>,
    inbox_at: Option<Instant>,
    /// The stream said something waits.
    inbox_now: bool,
    /// The stream open now (its number), how many were, how many failed in a row, when to open one again.
    streaming: Option<u64>,
    streams: u64,
    stream_failures: u32,
    stream_retry_at: Option<Instant>,
    /// What the person wrote that Orbiters has not taken: with the VRChat account it is from.
    pending: Vec<(String, Pending)>,
    /// Tests: the Orbiters and credential used instead of the account's, and the key's folder.
    #[cfg(test)]
    test_api: Option<(Api, String)>,
    #[cfg(test)]
    test_keys: Option<std::path::PathBuf>,
}

/// Orbiters' refusal (or no answer: `status` 0).
#[derive(Clone, Debug, Default)]
pub struct Refusal {
    pub status: u16,
    pub code: Option<String>,
    /// Orbiters' words, in the language asked for (empty when it gave none).
    pub message: String,
    /// (Boxed: a refusal travels in every `Result` of the protocol.)
    pub body: Box<Value>,
}

impl Refusal {
    fn is(&self, status: u16, code: &str) -> bool {
        self.status == status && self.code.as_deref() == Some(code)
    }

    /// What the person is told: Orbiters' words, else ours.
    fn words(&self) -> String {
        if !self.message.trim().is_empty() {
            return self.message.trim().chars().take(300).collect();
        }
        if self.status == 0 {
            tr("Orbiters couldn't be reached. Try again.").to_string()
        } else {
            tr("Orbiters didn't take it. Try again in a moment.").to_string()
        }
    }
}

fn now() -> i64 {
    orbiters_core::launcher_seen::now()
}

fn rfc3339(at: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(at).ok().and_then(|t| t.format(&time::format_description::well_known::Rfc3339).ok()).unwrap_or_default()
}

fn unix_of(at: &str) -> Option<i64> {
    time::OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339).ok().map(|t| t.unix_timestamp())
}

/// What a message's text may hold: no control characters but new lines and tabs, no direction overrides (a name or a link
/// that reads otherwise than it is), at most [`ORBITERS_TEXT_MAX`] characters, trimmed.
pub fn clean(text: &str) -> String {
    let kept: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .filter(|c| !matches!(*c as u32, 0x202A..=0x202E | 0x2066..=0x2069 | 0x200E | 0x200F))
        .collect();
    kept.trim().chars().take(ORBITERS_TEXT_MAX).collect::<String>().trim_end().to_string()
}

/// Whether `op` is a message id the server takes.
pub fn op_ok(op: &str) -> bool {
    (16..=64).contains(&op.len()) && op.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn digest(ids: &BTreeSet<String>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ids.hash(&mut h);
    h.finish()
}

// ---- Orbiters' routes --------------------------------------------------------------------------------------------------

fn answer(response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, Refusal> {
    let response = response.map_err(|e| Refusal { message: String::new(), body: Box::new(json!({ "transport": e.to_string() })), ..Refusal::default() })?;
    let status = response.status().as_u16();
    let text = response.into_body().with_config().limit(4 * 1024 * 1024).read_to_string().unwrap_or_default();
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        return Ok(body);
    }
    let said = |k: &str| body.get(k).and_then(Value::as_str).map(str::to_string);
    Err(Refusal { status, code: said("code"), message: said("message").or_else(|| said("error")).unwrap_or_default(), body: Box::new(body) })
}

fn get(api: &Api, token: &str, path: &str) -> Result<Value, Refusal> {
    let lang = orbiters_i18n::language().tag();
    answer(api.agent().get(&api.url(path)).config().timeout_global(Some(TIMEOUT)).build().header("Authorization", &format!("Bearer {token}")).header("Accept-Language", lang).call())
}

fn delete(api: &Api, token: &str, path: &str) -> Result<Value, Refusal> {
    answer(api.agent().delete(&api.url(path)).config().timeout_global(Some(TIMEOUT)).build().header("Authorization", &format!("Bearer {token}")).call())
}

fn with_body(api: &Api, token: &str, put: bool, path: &str, body: &Value) -> Result<Value, Refusal> {
    let lang = orbiters_i18n::language().tag();
    let url = api.url(path);
    let request = if put { api.agent().put(&url) } else { api.agent().post(&url) };
    answer(request.config().timeout_global(Some(TIMEOUT)).build().header("Authorization", &format!("Bearer {token}")).header("Accept-Language", lang).send_json(body))
}

/// Whether Orbiters carries messages for this member: `Ok(false)` for the gate's 404 (or a server without them).
pub fn gate(api: &Api, token: &str) -> Result<bool, Refusal> {
    match get(api, token, "n4n0/messages") {
        Ok(v) => Ok(v["open"] == json!(true)),
        Err(r) if r.status == 404 => Ok(false),
        Err(r) => Err(r),
    }
}

/// What a report answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reported {
    pub friends_known: bool,
    pub contacts: BTreeMap<String, Vec<Device>>,
}

fn devices_of(v: &Value) -> Vec<Device> {
    v.as_array()
        .map(|a| a.iter().filter_map(|d| Some(Device { device: d["device"].as_str()?.to_string(), key: d["key"].as_str()?.to_string() })).collect())
        .unwrap_or_default()
}

fn contacts_of(v: &Value) -> BTreeMap<String, Vec<Device>> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    let id = c["vrchat_id"].as_str().filter(|id| orbiters_core::vrchat_accounts::is_user_id(id))?;
                    Some((id.to_string(), devices_of(&c["devices"])))
                })
                .filter(|(_, d)| !d.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Reports this app as playing `account` (with its friends' ids when given: they go as hashes).
pub fn report(api: &Api, token: &str, keys: &Keys, account: &str, friends: Option<&BTreeSet<String>>) -> Result<Reported, Refusal> {
    let hashes = friends.map(|f| f.iter().take(FRIENDS_MOST).map(|id| seal::friend_hash(id)).collect::<Vec<_>>());
    let body = json!({ "device": keys.device, "vrchat_id": account, "key": keys.public, "friends": hashes });
    let v = with_body(api, token, true, "n4n0/messages/device", &body)?;
    Ok(Reported { friends_known: v["friends_known"] == json!(true), contacts: contacts_of(&v["contacts"]) })
}

/// Sends `plain` sealed for each of `devices` (the friend's apps); when Orbiters says they changed, sealed once more for the
/// ones it names. Returns the apps it went to.
pub fn send(api: &Api, token: &str, keys: &Keys, plain: &Plain, devices: &[Device]) -> Result<Vec<Device>, Refusal> {
    let mut devices = devices.to_vec();
    for attempt in 0..2 {
        let mut sealed = Vec::new();
        for d in &devices {
            let b = seal::seal(&d.key, plain).map_err(|e| Refusal { message: String::new(), body: Box::new(json!({ "seal": e.to_string() })), status: 400, code: Some("bad_request".into()) })?;
            sealed.push(json!({ "device": d.device, "box": b }));
        }
        let body = json!({ "device": keys.device, "op": plain.op, "to": plain.to, "sealed": sealed });
        match with_body(api, token, false, "n4n0/messages", &body) {
            Ok(_) => return Ok(devices),
            Err(r) if attempt == 0 && r.is(409, "keys_changed") => {
                let now = devices_of(&r.body["contact"]["devices"]);
                if now.is_empty() {
                    return Err(r);
                }
                devices = now;
            }
            Err(r) => return Err(r),
        }
    }
    Err(Refusal { status: 409, code: Some("keys_changed".into()), ..Refusal::default() })
}

/// One envelope of the inbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    pub id: String,
    pub op: String,
    pub from: String,
    pub to: String,
    pub at: String,
    pub sealed: String,
}

/// A page of the inbox after `after`: its envelopes, the cursor to go on from, whether more wait.
pub fn inbox(api: &Api, token: &str, device: &str, after: Option<&str>) -> Result<(Vec<Envelope>, Option<String>, bool), Refusal> {
    let mut path = format!("n4n0/messages/inbox?device={device}");
    if let Some(after) = after.filter(|a| a.chars().all(|c| c.is_ascii_digit())) {
        path.push_str(&format!("&after={after}"));
    }
    let v = get(api, token, &path)?;
    let text = |m: &Value, k: &str| m[k].as_str().unwrap_or_default().to_string();
    let messages = v["messages"]
        .as_array()
        .map(|a| a.iter().map(|m| Envelope { id: text(m, "id"), op: text(m, "op"), from: text(m, "from"), to: text(m, "to"), at: text(m, "at"), sealed: text(m, "box") }).filter(|e| !e.id.is_empty()).collect())
        .unwrap_or_default();
    Ok((messages, v["cursor"].as_str().map(str::to_string), v["more"] == json!(true)))
}

/// Tells Orbiters these envelopes were kept (or dropped here): they go from the server.
pub fn ack(api: &Api, token: &str, device: &str, ids: &[String]) -> Result<(), Refusal> {
    if ids.is_empty() {
        return Ok(());
    }
    with_body(api, token, false, "n4n0/messages/ack", &json!({ "device": device, "ids": ids })).map(|_| ())
}

/// This app leaves Orbiters messages (signed out, another member): what waited for it goes.
pub fn forget(api: &Api, token: &str, device: &str) -> Result<(), Refusal> {
    delete(api, token, &format!("n4n0/messages/device?device={device}")).map(|_| ())
}

/// Why an envelope is not kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// For another VRChat account of this computer: it stays on the server until that account is on show.
    OtherAccount,
    NotOpened,
    /// What the box says is not what Orbiters said of it.
    Mismatch,
    /// The sender is not in this account's friend list now (whatever the server says).
    NotFriend,
    Muted,
    Empty,
}

/// What an envelope from the inbox becomes for `account`, whose friends are `friends`: the friend and their message's
/// entry in the conversation, or why it is dropped.
pub fn accept(keys: &Keys, e: &Envelope, account: &str, friends: &BTreeSet<String>, muted: &BTreeSet<String>, now: i64) -> Result<(String, Entry), Dropped> {
    if e.to != account {
        return Err(Dropped::OtherAccount);
    }
    let plain = keys.open(&e.sealed).map_err(|_| Dropped::NotOpened)?;
    if plain.from != e.from || plain.to != e.to || plain.op != e.op || !op_ok(&plain.op) {
        return Err(Dropped::Mismatch);
    }
    if !friends.contains(&plain.from) {
        return Err(Dropped::NotFriend);
    }
    if muted.contains(&plain.from) {
        return Err(Dropped::Muted);
    }
    let text = clean(&plain.text);
    if text.is_empty() {
        return Err(Dropped::Empty);
    }
    // Orbiters' time of it (the sender's clock may be off), never after now.
    let at = unix_of(&e.at).unwrap_or(now).min(now);
    Ok((plain.from, Entry { id: format!("orb-{}", plain.op), at, way: Way::In, kind: Kind::Message { text } }))
}

// ---- The thread ---------------------------------------------------------------------------------------------------------

impl super::Controller {
    /// Starts the messages' thread (it does nothing while nobody is signed in or Orbiters does not carry them).
    pub(super) fn start_social_messages(self: &Shared) {
        let ctl = self.clone();
        let rest = self.rest(LOOP, |s| (Part::of(&s.account), super::social::account_of(s).map(str::to_string), s.launcher.friends.len(), s.launcher.loading));
        std::thread::Builder::new()
            .name(LOOP.into())
            .spawn(move || loop {
                if ctl.quitting.load(Ordering::Relaxed) {
                    break;
                }
                ctl.messages_tick();
                rest.wait(ctl.messages_rests());
            })
            .or_log("a thread could not be started");
    }

    /// How long until something is due.
    fn messages_rests(&self) -> Option<Duration> {
        let rt = self.social_messages.locked();
        // Signed out: nothing until the account changes (the rest watches it).
        rt.identity.as_ref()?;
        let mut due = Some(rt.gate_due.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now())));
        if rt.open == Some(true) {
            due = sooner(due, Some(rt.report_due.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now()))));
            if rt.reported.is_some() && rt.reported == rt.current {
                let every = if rt.streaming.is_some() { INBOX_ANYWAY } else { INBOX_EVERY };
                due = sooner(due, Some(if rt.inbox_now { Duration::ZERO } else { until(rt.inbox_at, every) }));
                if rt.streaming.is_none() {
                    due = sooner(due, Some(rt.stream_retry_at.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now()))));
                }
            }
        }
        // Something on its way: looked at every turn until it is sent or not sent, with why.
        if rt.pending.iter().any(|(_, p)| p.failed.is_none()) {
            due = Some(Duration::ZERO);
        }
        due.map(|d| d.max(TURN))
    }

    /// What the Social tab shows of it.
    fn messages_publish(&self) {
        let (open, reported, reachable, pending, problem) = {
            let rt = self.social_messages.locked();
            let open = rt.open == Some(true) && rt.identity.is_some();
            // A service account (Orbiters', Furality's: batch 1205) is never offered Orbiters messages.
            let reachable = rt.contacts.keys().filter(|id| !orbiters_core::service_accounts::is_service(id)).cloned().collect::<BTreeSet<_>>();
            (open, rt.reported.clone(), reachable, rt.pending.clone(), rt.problem.clone())
        };
        self.update(|s| {
            let shown = s.social.account.clone();
            let mut o = s.social.orbiters.clone();
            o.open = open && shown.is_some();
            o.reachable = if o.open && reported.is_some() && reported == shown { reachable } else { BTreeSet::new() };
            o.pending = pending.iter().filter(|(a, _)| Some(a) == shown.as_ref()).map(|(_, p)| p.clone()).collect();
            o.problem = if o.open { problem } else { None };
            if o != s.social.orbiters {
                let mut status = (*s.social).clone();
                status.orbiters = o;
                s.social.set(status);
            }
        });
    }

    /// The member it was for leaves (signed out, another member, another environment): Orbiters is told this app is gone
    /// for them (with their credential: `fallback` when the thread had not looked yet), and nothing of theirs stays.
    pub(super) fn messages_leave(&self, fallback: Option<Stamp>) {
        let (stamp, keys, reported) = {
            let mut rt = self.social_messages.locked();
            let stamp = rt.identity.take().or(fallback);
            let reported = rt.reported.is_some();
            let keys = rt.keys.clone();
            let kept_keys = rt.keys.take();
            #[cfg(test)]
            let kept_test = (rt.test_api.take(), rt.test_keys.take());
            // What was written and not sent stays, not sent, with why: the person keeps their words (review 1204 #7).
            let mut pending = std::mem::take(&mut rt.pending);
            for (_, p) in pending.iter_mut().filter(|(_, p)| p.failed.is_none()) {
                p.failed = Some(tr("Sign in to Orbiters to send it.").to_string());
            }
            *rt = Runtime { keys: kept_keys, streams: rt.streams, pending, ..Runtime::default() };
            #[cfg(test)]
            {
                (rt.test_api, rt.test_keys) = kept_test;
            }
            (stamp, keys, reported)
        };
        self.messages_publish();
        let (Some((base, token)), Some(keys), true) = (stamp, keys, reported) else { return };
        let device = keys.device.clone();
        std::thread::Builder::new()
            .name("social-messages-leave".into())
            .spawn(move || {
                if let Err(r) = forget(&Api::at(&base), &token, &device) {
                    orbiters_core::log_warn!("messages: Orbiters could not be told this app left ({status})", status = r.status); // i18n: not shown (the log)
                }
            })
            .or_log("a thread could not be started");
    }

    /// The app's key, read or made once (sealed by the system's store where there is one).
    fn messages_keys(&self) -> Result<Arc<Keys>, ()> {
        let mut rt = self.social_messages.locked();
        if let Some(keys) = &rt.keys {
            return Ok(keys.clone());
        }
        if rt.keys_failed.is_some_and(|t| t.elapsed() < GATE_EVERY) {
            return Err(());
        }
        let dir = orbiters_core::paths::config_dir().join("messages");
        #[cfg(test)]
        let dir = rt.test_keys.clone().unwrap_or(dir);
        let store = orbiters_core::keystore::devices().ok();
        match seal::load_or_make(store.as_deref(), &dir) {
            Ok(keys) => {
                let keys = Arc::new(keys);
                rt.keys = Some(keys.clone());
                rt.keys_failed = None;
                Ok(keys)
            }
            Err(e) => {
                orbiters_core::log_warn!("messages: the key could not be read ({e:#})", e = e); // i18n: not shown (the log)
                rt.keys_failed = Some(Instant::now());
                Err(())
            }
        }
    }

    fn messages_current(&self, stamp: &Stamp) -> bool {
        self.social_messages.locked().identity.as_ref() == Some(stamp)
    }

    /// The member signed in: their server and credential.
    fn messages_signed(&self) -> Option<(Api, String)> {
        #[cfg(test)]
        if let Some(given) = self.social_messages.locked().test_api.clone() {
            return Some(given);
        }
        self.account_api()
    }

    /// Tests: `p` on its way, as a press of Send leaves it.
    #[cfg(test)]
    pub(super) fn messages_queue_for_tests(&self, account: &str, p: Pending) {
        let mut rt = self.social_messages.locked();
        rt.queued.insert(p.op.clone(), Instant::now());
        rt.pending.push((account.to_string(), p));
    }

    /// Tests: Orbiters is asked again at once whether it carries them.
    #[cfg(test)]
    pub(super) fn messages_ask_gate_now(&self) {
        self.social_messages.locked().gate_due = None;
        self.rests.wake(LOOP);
    }

    /// Tests: this controller's messages go to `api` with `token`, its key in `keys`.
    #[cfg(test)]
    pub(super) fn messages_for_tests(&self, api: Api, token: &str, keys: std::path::PathBuf) {
        let mut rt = self.social_messages.locked();
        rt.test_api = Some((api, token.to_string()));
        rt.test_keys = Some(keys);
    }

    fn messages_tick(self: &Shared) {
        let signed = self.messages_signed();
        let stamp = signed.as_ref().map(|(api, token)| (api.url(""), token.clone()));
        let held = self.social_messages.locked().identity.clone();
        if held != stamp {
            if held.is_some() {
                self.messages_leave(None);
            }
            self.social_messages.locked().identity = stamp.clone();
        }
        let (Some((api, token)), Some(stamp)) = (signed, stamp) else {
            self.messages_settle(tr("Sign in to Orbiters to send it."));
            self.messages_publish();
            return;
        };
        self.messages_overdue();
        // Whether Orbiters carries them for this member.
        let gate_due = self.social_messages.locked().gate_due.is_none_or(|t| Instant::now() >= t);
        if gate_due {
            let answer = gate(&api, &token);
            if !self.messages_current(&stamp) {
                return;
            }
            let mut rt = self.social_messages.locked();
            match answer {
                Ok(open) => {
                    rt.open = Some(open);
                    rt.gate_due = Some(Instant::now() + GATE_EVERY);
                }
                Err(r) => {
                    // A refused credential is the account's one path (batch 1209), not this feature's warning.
                    if r.status != 401 {
                        orbiters_core::log_warn!("messages: Orbiters did not say whether it carries them ({status})", status = r.status); // i18n: not shown (the log)
                    }
                    rt.gate_due = Some(Instant::now() + GATE_RETRY);
                    drop(rt);
                    if r.status == 401 {
                        self.credential_refused(&token, Instant::now());
                    }
                }
            }
        }
        if self.social_messages.locked().open != Some(true) {
            let mut rt = self.social_messages.locked();
            rt.contacts.clear();
            rt.streaming = None;
            drop(rt);
            self.messages_settle(tr("Orbiters messages are off right now."));
            self.messages_publish();
            return;
        }
        let Ok(keys) = self.messages_keys() else {
            let why = tr("Orbiters messages can't start on this computer: its message key can't be read.").to_string();
            self.social_messages.locked().problem = Some(why.clone());
            self.messages_settle(&why);
            self.messages_publish();
            return;
        };
        // The VRChat account on show in Social, and its friends.
        let view = self.view();
        let account = super::social::account_of(&view).map(str::to_string);
        self.social_messages.locked().current = account.clone();
        let Some(account) = account else {
            self.social_messages.locked().contacts.clear();
            self.messages_settle(tr("Sign in to VRChat to send it."));
            self.messages_publish();
            return;
        };
        // Only a list VRChat gave in this run (review 1204 #1): the one kept from the last run is for showing while it is read
        // again, never for telling Orbiters who the friends are or for taking a message in. Mail waits on Orbiters meanwhile.
        let live = view.launcher.kept.is_none() && !(view.launcher.friends.is_empty() && view.launcher.loading);
        let friends: BTreeSet<String> = view.launcher.friends.iter().map(|f| f.id.clone()).filter(|id| id != &account).collect();
        drop(view);
        if !live {
            self.social_messages.locked().contacts.clear();
            self.messages_settle(tr("Your VRChat friends list is still loading. Try again in a moment."));
            self.messages_publish();
            return;
        }
        self.messages_report(&api, &token, &stamp, &keys, &account, &friends);
        if self.social_messages.locked().reported.as_deref() != Some(account.as_str()) {
            let why = self.social_messages.locked().problem.clone().unwrap_or_else(|| tr("Orbiters couldn't be reached. Try again.").to_string());
            self.messages_settle(&why);
            self.messages_publish();
            return;
        }
        self.messages_stream(&api, &token, &stamp, &keys.device);
        self.messages_read(&api, &token, &stamp, &keys, &account, &friends);
        self.messages_send(&api, &token, &stamp, &keys, &account);
        self.messages_publish();
    }

    /// Reports this app when it is due (another account, other friends, ten minutes since).
    fn messages_report(self: &Shared, api: &Api, token: &str, stamp: &Stamp, keys: &Keys, account: &str, friends: &BTreeSet<String>) {
        let digest = digest(friends);
        let (due, with_friends) = {
            let rt = self.social_messages.locked();
            let other = rt.reported.as_deref() != Some(account);
            let changed = rt.friends_sent != Some(digest);
            // Something not tried yet goes at once; the same again only when its time comes.
            let tried = rt.attempt.as_ref().is_some_and(|(a, d)| a == account && *d == digest);
            (!tried || rt.report_due.is_none_or(|t| Instant::now() >= t), other || changed)
        };
        if !due {
            return;
        }
        let answer = report(api, token, keys, account, with_friends.then_some(friends));
        if !self.messages_current(stamp) {
            return;
        }
        let mut rt = self.social_messages.locked();
        rt.attempt = Some((account.to_string(), digest));
        let failures = std::mem::take(&mut rt.report_failures);
        match answer {
            Ok(r) => {
                if failures > 0 {
                    orbiters_core::log_info!("messages: the report went through again"); // i18n: not shown (the log)
                }
                if rt.reported.as_deref() != Some(account) {
                    // Another VRChat account: what waits for this one is read at once.
                    rt.inbox_at = None;
                }
                rt.reported = Some(account.to_string());
                rt.friends_sent = if with_friends { Some(digest) } else { rt.friends_sent };
                if !r.friends_known {
                    // The server lost the list: sent again at the next turn.
                    rt.friends_sent = None;
                }
                rt.report_due = Some(Instant::now() + if r.friends_known { REPORT_EVERY } else { TURN });
                rt.contacts = r.contacts;
                rt.problem = None;
            }
            Err(r) if r.is(403, "not_linked") => {
                rt.reported = None;
                rt.contacts.clear();
                rt.streaming = None;
                rt.report_due = Some(Instant::now() + REPORT_EVERY);
                rt.problem = Some(if r.message.trim().is_empty() { tr("Link this VRChat account to your Orbiters account to use Orbiters messages.").to_string() } else { r.words() });
            }
            Err(r) if r.status == 404 => {
                // Not carried any more: hidden, asked again later.
                rt.open = Some(false);
                rt.gate_due = Some(Instant::now() + GATE_EVERY);
                rt.reported = None;
                rt.contacts.clear();
                rt.streaming = None;
            }
            Err(r) => {
                // Tried again after a pause doubling at each failure in a row; said once per run of failures.
                rt.report_failures = failures.saturating_add(1);
                if rt.report_failures == 1 {
                    orbiters_core::log_warn!("messages: the report did not go through ({status}); trying again with longer pauses", status = r.status); // i18n: not shown (the log)
                }
                rt.report_due = Some(Instant::now() + REPORT_RETRY.saturating_mul(1 << (rt.report_failures - 1).min(8)).min(REPORT_RETRY_MOST));
            }
        }
    }

    /// Keeps the event stream open on a thread of its own (opened again after a pause that grows while it fails).
    fn messages_stream(self: &Shared, api: &Api, token: &str, stamp: &Stamp, device: &str) {
        let number = {
            let mut rt = self.social_messages.locked();
            if rt.streaming.is_some() || rt.stream_retry_at.is_some_and(|t| Instant::now() < t) {
                return;
            }
            rt.streams += 1;
            let number = rt.streams;
            rt.streaming = Some(number);
            number
        };
        let ctl = self.clone();
        let (url, token, stamp) = (api.url(&format!("n4n0/messages/events?device={device}")), token.to_string(), stamp.clone());
        std::thread::Builder::new()
            .name("social-messages-events".into())
            .spawn(move || {
                let still = || {
                    let rt = ctl.social_messages.locked();
                    !ctl.quitting.load(Ordering::Relaxed) && rt.streaming == Some(number) && rt.identity.as_ref() == Some(&stamp)
                };
                let result = super::event_stream::follow(&url, &token, STREAM_IDLE, EVENT_MOST, still, |event, _| {
                    match event {
                        // Something waits for this app.
                        "wake" => ctl.social_messages.locked().inbox_now = true,
                        // A friend's app appeared or changed: reported again, their keys come with the answer.
                        "contacts" => ctl.social_messages.locked().report_due = None,
                        _ => return true,
                    }
                    ctl.rests.wake(LOOP);
                    true
                });
                let mut rt = ctl.social_messages.locked();
                if rt.streaming == Some(number) {
                    rt.streaming = None;
                }
                match result {
                    Ok(true) => {
                        MESSAGES_EVENTS.answered();
                        rt.stream_failures = 0;
                        rt.stream_retry_at = Some(Instant::now() + STREAM_RETRY);
                    }
                    Ok(false) | Err(_) => {
                        // The stream ends at every restart of Orbiters' server: opened again quietly (batch 1209).
                        if let Err(e) = &result {
                            if !super::account::refused_credential(e) {
                                MESSAGES_EVENTS.failed(e);
                            }
                        }
                        rt.stream_failures = rt.stream_failures.saturating_add(1);
                        let pause = STREAM_RETRY.saturating_mul(1 << (rt.stream_failures - 1).min(6)).min(STREAM_RETRY_MOST);
                        rt.stream_retry_at = Some(Instant::now() + pause);
                    }
                }
                drop(rt);
                if let Err(e) = &result {
                    ctl.orbiters_refused(e, &token);
                }
                ctl.rests.wake(LOOP);
            })
            .or_log("a thread could not be started");
    }

    /// Reads the inbox when it is due: what passes [`accept`] is kept in the account's log, then Orbiters forgets it (and what
    /// was dropped here); what is for another VRChat account of this computer waits there.
    fn messages_read(self: &Shared, api: &Api, token: &str, stamp: &Stamp, keys: &Keys, account: &str, friends: &BTreeSet<String>) {
        let due = {
            let rt = self.social_messages.locked();
            let every = if rt.streaming.is_some() { INBOX_ANYWAY } else { INBOX_EVERY };
            rt.inbox_now || rt.inbox_at.is_none_or(|t| t.elapsed() >= every)
        };
        if !due {
            return;
        }
        {
            let mut rt = self.social_messages.locked();
            rt.inbox_now = false;
            rt.inbox_at = Some(Instant::now());
        }
        let muted = self.social_muted(account);
        let mut after: Option<String> = None;
        let mut arrived = Vec::new();
        for _ in 0..INBOX_PAGES {
            let page = inbox(api, token, &keys.device, after.as_deref());
            if !self.messages_current(stamp) {
                return;
            }
            let (envelopes, cursor, more) = match page {
                Ok(page) => page,
                Err(r) => {
                    if r.status == 401 {
                        self.credential_refused(token, Instant::now());
                    } else {
                        orbiters_core::log_warn!("messages: the inbox could not be read ({status})", status = r.status); // i18n: not shown (the log)
                    }
                    return;
                }
            };
            let mut kept = Vec::new();
            let mut done = Vec::new();
            for e in &envelopes {
                match accept(keys, e, account, friends, &muted, now()) {
                    Ok(entry) => {
                        kept.push(entry);
                        done.push(e.id.clone());
                    }
                    Err(Dropped::OtherAccount) => {}
                    Err(why) => {
                        orbiters_core::log_info!("messages: one was dropped ({why:?})", why = why); // i18n: not shown (the log)
                        done.push(e.id.clone());
                    }
                }
            }
            // Kept (written) before Orbiters forgets it.
            if !kept.is_empty() {
                let mut added = Vec::new();
                let saved = self.social_edit(account, |log| {
                    for (person, entry) in &kept {
                        if log.add(person, entry.clone()) {
                            added.push((person.clone(), super::notify_sounds::Cue::Message, entry.at));
                        }
                    }
                    !added.is_empty()
                });
                if saved.is_err() {
                    return;
                }
                arrived.extend(added);
            }
            if let Err(r) = ack(api, token, &keys.device, &done) {
                orbiters_core::log_warn!("messages: Orbiters could not be told what was kept ({status})", status = r.status); // i18n: not shown (the log)
                break;
            }
            if !more || cursor.is_none() {
                break;
            }
            after = cursor;
        }
        if let Some((person, cue)) = super::notify_sounds::pick(&arrived, now(), super::notify_sounds::looking().as_deref()) {
            self.notify_sound(cue, Some(&person));
        }
    }

    /// Everything on its way is not sent, with `why` (Orbiters closed, signed out, no friends list…): never "Sending…" for
    /// ever (review 1204 #7). Retry puts it back on its way.
    fn messages_settle(&self, why: &str) {
        let mut rt = self.social_messages.locked();
        for (_, p) in rt.pending.iter_mut().filter(|(_, p)| p.failed.is_none()) {
            p.failed = Some(why.to_string());
        }
    }

    /// What was on its way longer than [`SENDING_MOST`] is not sent: Orbiters did not take it in time.
    fn messages_overdue(&self) {
        let mut rt = self.social_messages.locked();
        let Runtime { pending, queued, .. } = &mut *rt;
        for (_, p) in pending.iter_mut().filter(|(_, p)| p.failed.is_none()) {
            if queued.get(&p.op).is_none_or(|t| t.elapsed() >= SENDING_MOST) {
                p.failed = Some(tr("Orbiters couldn't be reached. Try again.").to_string());
            }
        }
    }

    /// Sends what waits, oldest first.
    fn messages_send(self: &Shared, api: &Api, token: &str, stamp: &Stamp, keys: &Keys, account: &str) {
        loop {
            let next = {
                let rt = self.social_messages.locked();
                rt.pending.iter().find(|(a, p)| a == account && p.failed.is_none()).map(|(_, p)| (p.clone(), rt.contacts.get(&p.to).cloned()))
            };
            let Some((p, devices)) = next else { return };
            let outcome = match devices {
                None => Err(tr("They can't get Orbiters messages right now.").to_string()),
                Some(devices) => {
                    let plain = Plain { v: 1, from: account.to_string(), to: p.to.clone(), text: p.text.clone(), at: rfc3339(p.at), op: p.op.clone() };
                    send(api, token, keys, &plain, &devices).map_err(|r| {
                        if r.status != 0 && r.status < 500 && r.status != 429 {
                            orbiters_core::log_warn!("messages: not sent ({status})", status = r.status); // i18n: not shown (the log)
                        }
                        r.words()
                    })
                }
            };
            if !self.messages_current(stamp) {
                return;
            }
            match outcome {
                Ok(went_to) => {
                    {
                        let mut rt = self.social_messages.locked();
                        rt.pending.retain(|(_, q)| q.op != p.op);
                        rt.queued.remove(&p.op);
                        rt.contacts.insert(p.to.clone(), went_to);
                    }
                    let entry = Entry { id: format!("orb-{}", p.op), at: p.at, way: Way::Out, kind: Kind::Message { text: p.text.clone() } };
                    let _ = self.social_edit(account, |log| log.add(&p.to, entry));
                }
                Err(why) => {
                    let mut rt = self.social_messages.locked();
                    if let Some((_, q)) = rt.pending.iter_mut().find(|(_, q)| q.op == p.op) {
                        q.failed = Some(why);
                    }
                }
            }
            self.messages_publish();
        }
    }

    /// A press about Orbiters messages (Social's composer, a pending bubble, the conversation's head).
    pub(super) fn messages_command(self: &Shared, command: super::social::Command) {
        use super::social::Command;
        let view = self.view();
        let Some(account) = super::social::account_of(&view).map(str::to_string) else { return };
        drop(view);
        match command {
            Command::Message { to, text, op, epoch } => {
                if epoch != 0 && epoch != self.identity_epoch() {
                    return;
                }
                let text = clean(&text);
                let op = if op.is_empty() { seal::new_op() } else { op };
                if text.is_empty() || !op_ok(&op) || !orbiters_core::vrchat_accounts::is_user_id(&to) {
                    return;
                }
                {
                    let mut rt = self.social_messages.locked();
                    if rt.pending.iter().any(|(_, p)| p.op == op) {
                        return;
                    }
                    // Closed meanwhile: kept, not sent, with why (the person keeps their words; Discard takes it away).
                    let failed = (rt.open != Some(true)).then(|| tr("Orbiters messages are off right now.").to_string());
                    // Not a contact as last heard: reported again first (they may have just started N4N0), refused after that.
                    if !rt.contacts.contains_key(&to) {
                        rt.report_due = None;
                    }
                    rt.queued.insert(op.clone(), Instant::now());
                    rt.pending.push((account, Pending { op, to, text, at: now(), failed }));
                }
                self.messages_publish();
                self.rests.wake(LOOP);
            }
            Command::Retry { op } => {
                let mut rt = self.social_messages.locked();
                if let Some((_, p)) = rt.pending.iter_mut().find(|(_, p)| p.op == op) {
                    p.failed = None;
                    rt.queued.insert(op, Instant::now());
                }
                drop(rt);
                self.messages_publish();
                self.rests.wake(LOOP);
            }
            Command::Discard { op } => {
                let mut rt = self.social_messages.locked();
                rt.pending.retain(|(_, p)| p.op != op || p.failed.is_none());
                rt.queued.remove(&op);
                drop(rt);
                self.messages_publish();
            }
            Command::Mute { person, on } => {
                if !orbiters_core::vrchat_accounts::is_user_id(&person) {
                    return;
                }
                let _ = self.social_edit(&account, |log| if on { log.muted.insert(person.clone()) } else { log.muted.remove(&person) });
            }
            Command::Read { person } => {
                let _ = self.social_edit(&account, |log| log.mark_read(&person));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const WREN: &str = "usr_aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const FINCH: &str = "usr_bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    const STRANGER: &str = "usr_cccccccc-cccc-4ccc-8ccc-cccccccccccc";

    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    fn envelope(to_keys: &Keys, from: &str, to: &str, text: &str) -> Envelope {
        let op = seal::new_op();
        let plain = Plain { v: 1, from: from.into(), to: to.into(), text: text.into(), at: "2026-12-04T10:00:00Z".into(), op: op.clone() };
        Envelope { id: "1".into(), op, from: from.into(), to: to.into(), at: "2026-12-04T10:00:05.000Z".into(), sealed: seal::seal(&to_keys.public, &plain).unwrap() }
    }

    #[test]
    fn only_a_friend_s_message_for_this_account_and_app_is_kept() {
        let finch = Keys::generate();
        let friends = set(&[WREN]);
        let none = BTreeSet::new();
        let at = unix_of("2026-12-04T10:00:05Z").unwrap();
        let e = envelope(&finch, WREN, FINCH, "  See you at the lake  ");
        let (person, entry) = accept(&finch, &e, FINCH, &friends, &none, at + 60).unwrap();
        assert_eq!(person, WREN);
        assert_eq!(entry.kind, Kind::Message { text: "See you at the lake".into() });
        assert_eq!((entry.id, entry.way, entry.at), (format!("orb-{}", e.op), Way::In, at), "Orbiters' time, the sender's op");
        assert_eq!(accept(&finch, &e, WREN, &friends, &none, at).unwrap_err(), Dropped::OtherAccount, "another VRChat account's: it waits");
        assert_eq!(accept(&Keys::generate(), &e, FINCH, &friends, &none, at).unwrap_err(), Dropped::NotOpened, "another app's box");
        assert_eq!(accept(&finch, &e, FINCH, &set(&[]), &none, at).unwrap_err(), Dropped::NotFriend, "not a friend here, whatever the server says");
        assert_eq!(accept(&finch, &e, FINCH, &friends, &set(&[WREN]), at).unwrap_err(), Dropped::Muted);
        // The server cannot pass one sender's box off as another's.
        let mut forged = envelope(&finch, STRANGER, FINCH, "hi");
        forged.from = WREN.into();
        assert_eq!(accept(&finch, &forged, FINCH, &friends, &none, at).unwrap_err(), Dropped::Mismatch);
        let mut other_op = envelope(&finch, WREN, FINCH, "hi");
        other_op.op = seal::new_op();
        assert_eq!(accept(&finch, &other_op, FINCH, &friends, &none, at).unwrap_err(), Dropped::Mismatch);
        assert_eq!(accept(&finch, &envelope(&finch, WREN, FINCH, "\u{202e}\u{7}  "), FINCH, &friends, &none, at).unwrap_err(), Dropped::Empty);
        // A clock ahead of now is now.
        assert_eq!(accept(&finch, &e, FINCH, &friends, &none, at - 100).unwrap().1.at, at - 100);
    }

    #[test]
    fn text_is_cleaned_and_bounded() {
        assert_eq!(clean("a\u{0}b\r\nc\u{202e}d\te "), "ab\ncd\te");
        assert_eq!(clean(&"x".repeat(1500)).chars().count(), ORBITERS_TEXT_MAX);
        assert_eq!(clean("🌊".repeat(1001).as_str()).chars().count(), ORBITERS_TEXT_MAX, "characters, not bytes");
        assert!(op_ok(&seal::new_op()));
        assert!(!op_ok("short") && !op_ok("has space in it here ok") && !op_ok(&"a".repeat(65)));
    }

    // ---- An Orbiters of the test's own (the routes as the contract has them), in this process ----

    #[derive(Default)]
    pub(in crate::controller) struct Fake {
        /// device → (member token, account, key, friend hashes)
        devices: BTreeMap<String, (String, String, String, BTreeSet<String>)>,
        /// (id, recipient device, op, from, to, box)
        pub(in crate::controller) mail: Vec<(u64, String, String, String, String, String)>,
        /// When it took each one (by id): Orbiters' time, which the app keeps (a fixed time here made the order of a
        /// conversation depend on the hour the tests ran).
        taken: BTreeMap<u64, i64>,
        next: u64,
        /// Every request body, as the server got it.
        pub(in crate::controller) seen: Vec<String>,
        /// The gate shut (every route answers 404), or the device route failing (503).
        pub(in crate::controller) closed: bool,
        pub(in crate::controller) down: bool,
        /// How many times each "<credential> METHOD route" was asked.
        pub(in crate::controller) asked: BTreeMap<String, usize>,
    }

    impl Fake {
        fn contacts(&self, device: &str) -> Value {
            let Some((token, account, _, friends)) = self.devices.get(device) else { return json!([]) };
            let mut out: BTreeMap<String, Vec<Value>> = BTreeMap::new();
            for (d, (t, a, k, f)) in &self.devices {
                if t != token && friends.contains(&seal::friend_hash(a)) && f.contains(&seal::friend_hash(account)) {
                    out.entry(a.clone()).or_default().push(json!({ "device": d, "key": k }));
                }
            }
            json!(out.into_iter().map(|(a, d)| json!({ "vrchat_id": a, "devices": d })).collect::<Vec<_>>())
        }

        fn handle(&mut self, token: &str, method: &str, path: &str, body: &Value) -> (u16, Value) {
            let (route, query) = path.split_once('?').unwrap_or((path, ""));
            let q = |k: &str| query.split('&').find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap_or("").to_string();
            *self.asked.entry(format!("{token} {method} {route}")).or_default() += 1;
            if self.closed {
                return (404, json!({ "code": "not_found" }));
            }
            if self.down && route == "/n4n0/messages/device" {
                return (503, json!({ "code": "unavailable" }));
            }
            match (method, route) {
                ("GET", "/n4n0/messages") => (200, json!({ "open": true, "text_max": 1000 })),
                ("PUT", "/n4n0/messages/device") => {
                    let device = body["device"].as_str().unwrap().to_string();
                    let account = body["vrchat_id"].as_str().unwrap().to_string();
                    let had = self.devices.get(&device).filter(|(_, a, ..)| *a == account).map(|(.., f)| f.clone());
                    let friends = match body["friends"].as_array() {
                        Some(list) => Some(list.iter().map(|h| h.as_str().unwrap().to_string()).collect()),
                        None => had,
                    };
                    let known = friends.is_some();
                    self.devices.insert(device.clone(), (token.into(), account, body["key"].as_str().unwrap().into(), friends.unwrap_or_default()));
                    (200, json!({ "friends_known": known, "contacts": self.contacts(&device) }))
                }
                ("POST", "/n4n0/messages") => {
                    let to = body["to"].as_str().unwrap().to_string();
                    let from_device = body["device"].as_str().unwrap();
                    let Some(contact) = self.contacts(from_device).as_array().unwrap().iter().find(|c| c["vrchat_id"] == json!(to)).cloned() else {
                        return (404, json!({ "code": "not_reachable", "message": "This friend can't get Orbiters messages right now." }));
                    };
                    let want: BTreeSet<&str> = contact["devices"].as_array().unwrap().iter().map(|d| d["device"].as_str().unwrap()).collect();
                    let sealed = body["sealed"].as_array().unwrap();
                    let got: BTreeSet<&str> = sealed.iter().map(|s| s["device"].as_str().unwrap()).collect();
                    if want != got {
                        return (409, json!({ "code": "keys_changed", "message": "Their apps changed.", "contact": contact }));
                    }
                    let from = self.devices[from_device].1.clone();
                    for s in sealed {
                        self.next += 1;
                        self.taken.insert(self.next, now());
                        self.mail.push((self.next, s["device"].as_str().unwrap().into(), body["op"].as_str().unwrap().into(), from.clone(), to.clone(), s["box"].as_str().unwrap().into()));
                    }
                    (200, json!({ "id": body["op"], "duplicate": false }))
                }
                ("GET", "/n4n0/messages/inbox") => {
                    let device = q("device");
                    let after: u64 = q("after").parse().unwrap_or(0);
                    let page: Vec<Value> = self
                        .mail
                        .iter()
                        .filter(|m| m.1 == device && m.0 > after)
                        .map(|m| json!({ "id": m.0.to_string(), "op": m.2, "from": m.3, "to": m.4, "at": rfc3339(self.taken.get(&m.0).copied().unwrap_or_else(now)), "box": m.5 }))
                        .collect();
                    let cursor = page.last().map(|m| m["id"].clone()).unwrap_or(Value::Null);
                    (200, json!({ "messages": page, "cursor": cursor, "more": false }))
                }
                ("POST", "/n4n0/messages/ack") => {
                    let device = body["device"].as_str().unwrap();
                    let ids: BTreeSet<String> = body["ids"].as_array().unwrap().iter().map(|i| i.as_str().unwrap().to_string()).collect();
                    self.mail.retain(|m| !(m.1 == device && ids.contains(&m.0.to_string())));
                    (200, json!({ "removed": ids.len() }))
                }
                ("DELETE", "/n4n0/messages/device") => {
                    let device = q("device");
                    self.devices.remove(&device);
                    self.mail.retain(|m| m.1 != device);
                    (200, json!({ "removed": true }))
                }
                _ => (404, json!({ "code": "not_found" })),
            }
        }
    }

    /// Serves `fake` on this computer until the test ends.
    pub(in crate::controller) fn serve_fake(fake: Arc<std::sync::Mutex<Fake>>) -> Api {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::at(&format!("http://{}", listener.local_addr().unwrap()));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut got = Vec::new();
                let mut buf = [0u8; 16384];
                let (head, body) = loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break (String::new(), String::new());
                    }
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text[..end].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        if got.len() >= end + 4 + length {
                            break (text[..end].to_string(), String::from_utf8_lossy(&got[end + 4..end + 4 + length]).to_string());
                        }
                    }
                };
                let mut first = head.lines().next().unwrap_or("").split(' ');
                let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
                let token = head.lines().find_map(|l| l.strip_prefix("Authorization: Bearer ").or_else(|| l.strip_prefix("authorization: Bearer "))).unwrap_or("").to_string();
                let value: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let (status, answer) = {
                    let mut fake = fake.lock().unwrap();
                    fake.seen.push(body.clone());
                    fake.handle(&token, &method, &path, &value)
                };
                let text = answer.to_string();
                let reply = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        api
    }

    #[test]
    fn two_friends_apps_message_each_other_through_an_orbiters_that_sees_only_boxes() {
        let fake = Arc::new(std::sync::Mutex::new(Fake::default()));
        let api = serve_fake(fake.clone());
        let (wren, finch) = (Keys::generate(), Keys::generate());
        assert!(matches!(gate(&api, "orbit-wren"), Ok(true)));
        // Wren names Finch; until Finch names Wren too, nobody is a contact.
        let r = report(&api, "orbit-wren", &wren, WREN, Some(&set(&[FINCH, STRANGER]))).unwrap();
        assert!(r.friends_known && r.contacts.is_empty());
        let r = report(&api, "orbit-finch", &finch, FINCH, Some(&set(&[WREN]))).unwrap();
        assert_eq!(r.contacts[WREN], vec![Device { device: wren.device.clone(), key: wren.public.clone() }]);
        // A heartbeat without the list keeps it.
        let r = report(&api, "orbit-wren", &wren, WREN, None).unwrap();
        assert!(r.friends_known);
        assert_eq!(r.contacts[FINCH].len(), 1);
        // Each app's own account travels as itself; whom it names, only as hashes.
        let seen = fake.lock().unwrap().seen.clone();
        assert!(!seen.iter().any(|b| b.contains(STRANGER) || (b.contains(WREN) && b.contains(FINCH))), "friends travel as hashes only");

        // Wren writes; Orbiters keeps a box it cannot read.
        let op = seal::new_op();
        let plain = Plain { v: 1, from: WREN.into(), to: FINCH.into(), text: "Meet at the lake at nine".into(), at: rfc3339(now()), op: op.clone() };
        send(&api, "orbit-wren", &wren, &plain, &r.contacts[FINCH]).unwrap();
        assert!(!fake.lock().unwrap().seen.iter().any(|b| b.contains("lake")), "the text never reaches Orbiters in the clear");
        let (page, _, more) = inbox(&api, "orbit-finch", &finch.device, None).unwrap();
        assert!(!more);
        assert_eq!(page.len(), 1);
        let (person, entry) = accept(&finch, &page[0], FINCH, &set(&[WREN]), &BTreeSet::new(), now()).unwrap();
        assert_eq!((person.as_str(), entry.kind), (WREN, Kind::Message { text: "Meet at the lake at nine".into() }));
        ack(&api, "orbit-finch", &finch.device, &[page[0].id.clone()]).unwrap();
        assert!(inbox(&api, "orbit-finch", &finch.device, None).unwrap().0.is_empty(), "acknowledged: gone from Orbiters");

        // Finch opens a second app meanwhile: Wren's stale list is sealed for again, once, and both apps get it.
        let finch2 = Keys::generate();
        report(&api, "orbit-finch", &finch2, FINCH, Some(&set(&[WREN]))).unwrap();
        let again = Plain { op: seal::new_op(), text: "Both of your apps".into(), ..plain.clone() };
        let went = send(&api, "orbit-wren", &wren, &again, &r.contacts[FINCH]).unwrap();
        assert_eq!(went.len(), 2);
        for k in [&finch, &finch2] {
            let (page, ..) = inbox(&api, "orbit-finch", &k.device, None).unwrap();
            assert_eq!(accept(k, &page[0], FINCH, &set(&[WREN]), &BTreeSet::new(), now()).unwrap().1.kind, Kind::Message { text: "Both of your apps".into() });
        }

        // Someone who is no contact cannot send; a box the server slipped in from a stranger is dropped by the app.
        let stranger = Keys::generate();
        report(&api, "orbit-stranger", &stranger, STRANGER, Some(&set(&[FINCH]))).unwrap();
        let refused = send(&api, "orbit-stranger", &stranger, &Plain { from: STRANGER.into(), op: seal::new_op(), ..plain.clone() }, &[Device { device: finch.device.clone(), key: finch.public.clone() }]).unwrap_err();
        assert!(refused.is(404, "not_reachable"));
        assert_eq!(refused.words(), "This friend can't get Orbiters messages right now.");
        let slipped = envelope(&finch, STRANGER, FINCH, "hello from nobody");
        assert_eq!(accept(&finch, &slipped, FINCH, &set(&[WREN]), &BTreeSet::new(), now()).unwrap_err(), Dropped::NotFriend);

        // Signed out: the app leaves, what waited for it goes.
        forget(&api, "orbit-finch", &finch2.device).unwrap();
        assert!(inbox(&api, "orbit-finch", &finch2.device, None).unwrap().0.is_empty());
    }

    #[test]
    fn a_gate_that_is_off_or_a_server_that_is_gone_says_so() {
        let fake = Arc::new(std::sync::Mutex::new(Fake::default()));
        let api = serve_fake(fake);
        assert!(matches!(gate(&api, "t"), Ok(true)));
        // Nothing listens there.
        let gone = Api::at("http://127.0.0.1:9");
        let r = gate(&gone, "t").unwrap_err();
        assert_eq!(r.status, 0);
        assert_eq!(r.words(), tr("Orbiters couldn't be reached. Try again."));
    }
}
