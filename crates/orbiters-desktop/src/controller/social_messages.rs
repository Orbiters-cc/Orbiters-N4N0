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
use super::vrchat_link::{Unlinked, UNLINKED_EVERY};
use super::Shared;
use crate::parts::social::{Pending, PlayIntent, PlayIntents, ORBITERS_TEXT_MAX};
use crate::parts::vrchat_link::Standing;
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
/// The other requests' failures: no answer (0), a timeout or Orbiters restarting are lines of the log until they last
/// (production 12-12..12-14, 21 reports: "messages: … (0)"; [`super::streak::Quiet::warns_status`]).
static MESSAGES_GATE: super::streak::Quiet = super::streak::Quiet::new("messages gate"); // i18n: not shown (the log)
static MESSAGES_REPORT: super::streak::Quiet = super::streak::Quiet::new("messages report"); // i18n: not shown (the log)
static MESSAGES_INBOX: super::streak::Quiet = super::streak::Quiet::new("messages inbox"); // i18n: not shown (the log)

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
/// The pause before the next try, after `failures` reports in a row that did not go through.
pub(super) fn report_pause(failures: u32) -> Duration {
    REPORT_RETRY.saturating_mul(1 << failures.saturating_sub(1).min(8)).min(REPORT_RETRY_MOST)
}
/// A message not taken by Orbiters within this is not sent, with why (review 1204 #7): never "Sending…" for ever.
const SENDING_MOST: Duration = Duration::from_secs(45);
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
    /// Whether the account may be named to Orbiters at all (a proven link), and that the last turn stopped for it.
    unlinked: Unlinked,
    link_waits: bool,
    /// The account was refused (not a proven link): why, in the person's language.
    problem: Option<String>,
    /// The friends who can get messages now, with their apps.
    contacts: BTreeMap<String, Vec<Device>>,
    inbox_at: Option<Instant>,
    /// The stream said something waits.
    inbox_now: bool,
    /// The stream open now (its number), how many were, how many failed in a row, when to open one again.
    streaming: Option<u64>,
    /// The stream open now (either one) said that this computer can be asked by ChatGPT (`controller/chatgpt.rs`).
    computer: bool,
    streams: u64,
    stream_failures: u32,
    /// The play stream's short connections in a row (`event_stream::retry_pause`).
    play_stream_failures: u32,
    stream_retry_at: Option<Instant>,
    /// What the person wrote that Orbiters has not taken: with the VRChat account it is from.
    pending: Vec<(String, Pending)>,
    /// "Want to play with you" state (batch 1211): synced over `/n4n0/play-intents`, even if `/n4n0/messages` is off.
    play_open: Option<bool>,
    play_account: Option<String>,
    play_reported: Option<String>,
    play_friends_sent: Option<u64>,
    play_report_due: Option<Instant>,
    play_attempt: Option<(String, u64)>,
    play_sync_at: Option<Instant>,
    play_sync_now: bool,
    play_received: Vec<PlayIntent>,
    /// What the stream brought since the last summary was asked for: that answer may be from before them.
    play_news: Vec<PlayIntent>,
    play_sent: Vec<PlayIntent>,
    play_eligible: BTreeSet<String>,
    play_busy: Option<String>,
    play_error: Option<String>,
    /// Fallback SSE stream when `/n4n0/messages` is off so play intents still arrive live.
    play_streaming: Option<u64>,
    play_stream_retry_at: Option<Instant>,
    /// The last turn stopped for VRChat: no account on show in Social, or its friends list not given in this run. Nothing of the
    /// account's runs until that changes (the rest watches it) or the gate is due (batch 1215: it turned every 2 s meanwhile).
    for_vrchat: bool,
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
    /// This computer has no network: nothing was refused.
    pub offline: bool,
}

/// Whether a refusal is Orbiters' own: each of its 403s says why, in words or a code. One with neither is something in front
/// of it (a network's filter), which passes with the network (production 12-18..12-21: five from one person whose
/// connection to Orbiters was cut in other ways the same days).
fn of_orbiters(r: &Refusal) -> bool {
    r.status != 403 || !r.message.trim().is_empty() || r.code.as_deref().is_some_and(|code| !code.trim().is_empty())
}

#[test]
fn a_403_that_says_nothing_is_not_orbiters() {
    let refusal = |status, code: Option<&str>, message: &str| Refusal { status, code: code.map(str::to_string), message: message.into(), ..Default::default() };
    assert!(!of_orbiters(&refusal(403, None, " ")));
    for own in [refusal(403, Some("not_linked"), ""), refusal(403, None, "Access denied"), refusal(400, None, ""), refusal(500, None, "")] {
        assert!(of_orbiters(&own), "{own:?}");
    }
}

impl Refusal {
    fn is(&self, status: u16, code: &str) -> bool {
        self.status == status && self.code.as_deref() == Some(code)
    }

    /// What the person is told: Orbiters' words, else ours.
    pub(super) fn words(&self) -> String {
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

pub(super) fn rfc3339(at: i64) -> String {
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
    let response = response.map_err(|e| Refusal { offline: super::streak::offline_ureq(&e), body: Box::new(json!({ "transport": e.to_string() })), ..Refusal::default() })?;
    let status = response.status().as_u16();
    let text = response.into_body().with_config().limit(4 * 1024 * 1024).read_to_string().unwrap_or_default();
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        return Ok(body);
    }
    let said = |k: &str| body.get(k).and_then(Value::as_str).map(str::to_string);
    Err(Refusal { status, code: said("code"), message: said("message").or_else(|| said("error")).unwrap_or_default(), body: Box::new(body), offline: false })
}

pub(super) fn get(api: &Api, token: &str, path: &str) -> Result<Value, Refusal> {
    let lang = orbiters_i18n::language().tag();
    answer(api.agent().get(&api.url(path)).config().timeout_global(Some(TIMEOUT)).build().header("Authorization", &format!("Bearer {token}")).header("Accept-Language", lang).call())
}

fn delete(api: &Api, token: &str, path: &str) -> Result<Value, Refusal> {
    answer(api.agent().delete(&api.url(path)).config().timeout_global(Some(TIMEOUT)).build().header("Authorization", &format!("Bearer {token}")).call())
}

pub(super) fn with_body(api: &Api, token: &str, put: bool, path: &str, body: &Value) -> Result<Value, Refusal> {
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
            let b = seal::seal(&d.key, plain).map_err(|e| Refusal { message: String::new(), body: Box::new(json!({ "seal": e.to_string() })), status: 400, code: Some("bad_request".into()), offline: false })?;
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

/// This app leaves "Want to play with you" (registered through its own route while messages are off on the server).
pub fn play_forget(api: &Api, token: &str, device: &str) -> Result<(), Refusal> {
    delete(api, token, &format!("n4n0/play-intents/device?device={device}")).map(|_| ())
}

/// How soon a summary that did not come is asked for again.
const PLAY_RETRY: Duration = Duration::from_secs(15);

/// The name and the picture's address of `id`, as this computer knows them now.
fn known_as(snap: &crate::state::Snapshot, id: &str) -> Option<(String, String)> {
    let friend = snap.launcher.friend(id).filter(|f| !f.name.is_empty()).map(|f| (f.name.clone(), f.look.icon.clone()));
    friend.or_else(|| snap.social.names.get(id).filter(|n| !n.is_empty()).map(|n| (n.clone(), String::new())))
}

/// `received` with what the stream said since: each of `news` once, the newest first.
fn with_news(mut received: Vec<PlayIntent>, news: &[PlayIntent]) -> Vec<PlayIntent> {
    for n in news {
        if received.iter().any(|p| p.vrchat_id == n.vrchat_id && p.set_at >= n.set_at) {
            continue;
        }
        received.retain(|p| p.vrchat_id != n.vrchat_id);
        received.insert(0, n.clone());
    }
    received
}

/// Summary returned by `GET /n4n0/play-intents?vrchat_id=...`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaySummary {
    pub received: Vec<PlayIntent>,
    pub sent: Vec<PlayIntent>,
    pub eligible: BTreeSet<String>,
}

fn parse_play_list(v: &Value, id_field: &str) -> Vec<PlayIntent> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|item| {
                    let id = item[id_field].as_str().filter(|id| orbiters_core::vrchat_accounts::is_user_id(id))?;
                    let set_at = item["set_at"].as_str().and_then(unix_of)?;
                    Some(PlayIntent::of(id.to_string(), set_at))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_eligible(v: &Value) -> BTreeSet<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter(|id| orbiters_core::vrchat_accounts::is_user_id(id) && !orbiters_core::service_accounts::is_service(id))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Fallback device registration for play intents when `N4N0_MESSAGES` is not enabled on the server.
pub fn play_report_device(api: &Api, token: &str, keys: &Keys, account: &str, friends: Option<&BTreeSet<String>>) -> Result<(bool, BTreeSet<String>), Refusal> {
    let hashes = friends.map(|f| f.iter().take(FRIENDS_MOST).map(|id| seal::friend_hash(id)).collect::<Vec<_>>());
    let body = json!({ "device": keys.device, "vrchat_id": account, "key": keys.public, "friends": hashes });
    let v = with_body(api, token, true, "n4n0/play-intents/device", &body)?;
    Ok((v["friends_known"] == json!(true), parse_eligible(&v["eligible"])))
}

/// Reads received, sent, and eligible mutual friends for "Want to play with you".
pub fn play_summary(api: &Api, token: &str, account: &str) -> Result<PlaySummary, Refusal> {
    let v = get(api, token, &format!("n4n0/play-intents?vrchat_id={account}"))?;
    Ok(PlaySummary {
        received: parse_play_list(&v["received"], "from"),
        sent: parse_play_list(&v["sent"], "to"),
        eligible: parse_eligible(&v["eligible"]),
    })
}

/// Activates or resets "Want to play with you" toward `to`.
pub fn play_set(api: &Api, token: &str, from: &str, to: &str) -> Result<PlayIntent, Refusal> {
    let v = with_body(api, token, false, "n4n0/play-intents", &json!({ "from_vrchat_id": from, "to_vrchat_id": to }))?;
    let set_at = v["set_at"].as_str().and_then(unix_of).unwrap_or_else(now);
    Ok(PlayIntent::of(to.to_string(), set_at))
}

/// Explicitly stops/clears our own "Want to play with you" toward `to`.
pub fn play_stop(api: &Api, token: &str, from: &str, to: &str) -> Result<(), Refusal> {
    delete(api, token, &format!("n4n0/play-intents?from_vrchat_id={from}&to_vrchat_id={to}")).map(|_| ())
}

/// Silently dismisses `from`'s "Want to play with you" card (never notifies `from`).
pub fn play_dismiss(api: &Api, token: &str, to: &str, from: &str) -> Result<(), Refusal> {
    with_body(api, token, false, "n4n0/play-intents/dismiss", &json!({ "to_vrchat_id": to, "from_vrchat_id": from })).map(|_| ())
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

/// Orbiters is told that this app is gone for the member of `stamp` (with their credential), on a thread of its own.
fn registration_gone((base, token): Stamp, device: String) {
    std::thread::Builder::new()
        .name("social-messages-leave".into())
        .spawn(move || {
            let api = Api::at(&base);
            // Messages off on the server answer 404 there: the "Want to play with you" route removes it then.
            let gone = forget(&api, &token, &device).or_else(|r| if r.status == 404 { play_forget(&api, &token, &device) } else { Err(r) });
            match gone {
                Err(r) if super::streak::passing_status(r.status) => orbiters_core::log_info!("messages: Orbiters could not be told this app left ({status})", status = r.status), // i18n: not shown (the log)
                Err(r) => orbiters_core::log_warn!("messages: Orbiters could not be told this app left ({status})", status = r.status), // i18n: not shown (the log)
                Ok(_) => {}
            }
        })
        .or_log("a thread could not be started");
}

impl super::Controller {
    /// Starts the messages loop cooperatively on the I/O lane (it does nothing while nobody is signed in or Orbiters does not carry them).
    pub(super) fn start_social_messages(self: &Shared) {
        self.schedule(
            super::scheduler::Lane::Io,
            LOOP,
            |s| {
                let account = super::social::account_of(s);
                let link = account.map(|id| s.vrchat_link.standing(id));
                (Part::of(&s.account), account.map(str::to_string), link, s.launcher.everyone().count(), s.launcher.loading, s.launcher.kept.is_none(), s.settings.consent.friends)
            },
            |ctl| {
                if ctl.quitting.load(Ordering::Relaxed) {
                    return super::scheduler::Step::Done;
                }
                ctl.messages_tick();
                super::scheduler::Step::Wait(ctl.messages_rests())
            },
        );
    }

    /// How long until something is due.
    fn messages_rests(&self) -> Option<Duration> {
        let rt = self.social_messages.locked();
        // Signed out: nothing until the account changes (the rest watches it).
        rt.identity.as_ref()?;
        let mut due = Some(rt.gate_due.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now())));
        if rt.for_vrchat {
            // Waiting for VRChat (no account, its list not read in this run): only the gate and what is on its way are due.
        } else if rt.open == Some(true) {
            due = sooner(due, Some(rt.report_due.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now()))));
            if rt.reported.is_some() && rt.reported == rt.current {
                let every = if rt.streaming.is_some() { INBOX_ANYWAY } else { INBOX_EVERY };
                due = sooner(due, Some(if rt.inbox_now { Duration::ZERO } else { until(rt.inbox_at, every) }));
                if rt.streaming.is_none() {
                    due = sooner(due, Some(rt.stream_retry_at.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now()))));
                }
            }
        } else if rt.open == Some(false) {
            // Refused or not carried: asked again when its time comes (Astra 1214 SOC-06), never closed for good.
            due = sooner(due, Some(rt.play_report_due.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now()))));
            if rt.play_reported.is_some() && rt.play_reported == rt.current && rt.play_streaming.is_none() {
                due = sooner(due, Some(rt.play_stream_retry_at.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now()))));
            }
        }
        // The sync runs only for an account Orbiters took (by the messages' report, or the "Want to play with you" one alone): a
        // refused one (not linked) waits for its next report, not for a 2 s turn (batch 1215).
        let registered = match rt.open {
            Some(true) => rt.reported.is_some() && rt.reported == rt.current,
            Some(false) => rt.play_reported.is_some() && rt.play_reported == rt.current,
            None => false,
        };
        if !rt.for_vrchat && registered && rt.play_open != Some(false) && rt.current.is_some() {
            let live_stream = rt.streaming.is_some() || rt.play_streaming.is_some();
            let every = if live_stream { INBOX_ANYWAY } else { INBOX_EVERY };
            due = sooner(due, Some(if rt.play_sync_now { Duration::ZERO } else { until(rt.play_sync_at, every) }));
        }
        // Something on its way: looked at every turn until it is sent or not sent, with why.
        if rt.pending.iter().any(|(_, p)| p.failed.is_none()) {
            due = Some(Duration::ZERO);
        }
        due.map(|d| d.max(TURN))
    }

    /// What the Social tab shows of it.
    fn messages_publish(&self) {
        let reached = {
            let rt = self.social_messages.locked();
            rt.computer && (rt.streaming.is_some() || rt.play_streaming.is_some())
        };
        self.chatgpt_publish(Some(reached));
        let codes = self.friend_codes_on();
        let (open, reported, reachable, pending, problem, play_account, play) = {
            let rt = self.social_messages.locked();
            let open = rt.open == Some(true) && rt.identity.is_some() && codes;
            // A service account (Orbiters', Furality's: batch 1205) is never offered Orbiters messages.
            let reachable = rt.contacts.keys().filter(|id| !orbiters_core::service_accounts::is_service(id)).cloned().collect::<BTreeSet<_>>();
            let play_open = rt.play_open == Some(true) && rt.identity.is_some() && codes;
            let mut eligible = rt.play_eligible.clone();
            if open && rt.reported == rt.play_account {
                for id in &reachable {
                    eligible.insert(id.clone());
                }
            }
            eligible.retain(|id| !orbiters_core::service_accounts::is_service(id));
            let play = PlayIntents {
                open: play_open,
                received: if play_open { rt.play_received.clone() } else { Vec::new() },
                sent: if play_open { rt.play_sent.clone() } else { Vec::new() },
                eligible: if play_open { eligible } else { BTreeSet::new() },
                busy: rt.play_busy.clone(),
                error: rt.play_error.clone(),
            };
            (open, rt.reported.clone(), reachable, rt.pending.clone(), rt.problem.clone(), rt.play_account.clone(), play)
        };
        self.update(|s| {
            let shown = s.social.account.clone();
            let mut o = s.social.orbiters.clone();
            o.open = open && shown.is_some();
            o.reachable = if o.open && reported.is_some() && reported == shown { reachable } else { BTreeSet::new() };
            o.pending = pending.iter().filter(|(a, _)| Some(a) == shown.as_ref()).map(|(_, p)| p.clone()).collect();
            o.problem = if o.open { problem } else { None };
            let next_play = if play.open && shown.is_some() && play_account == shown {
                play
            } else {
                PlayIntents::default()
            };
            if o != s.social.orbiters || next_play != s.social.play_intents {
                let mut status = (*s.social).clone();
                status.orbiters = o;
                status.play_intents = next_play;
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
            // Registered through either route (messages, or "Want to play with you" alone: Astra 1214 SOC-06).
            let reported = rt.reported.is_some() || rt.play_reported.is_some();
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
        if let (Some(stamp), Some(keys), true) = (stamp, keys, reported) {
            registration_gone(stamp, keys.device.clone());
        }
    }

    /// The account on show is no proven link as far as is known ([`Unlinked::wait`]): nothing of it goes to Orbiters for `wait`, or
    /// until its link changes, and what this app was registered as before (an account whose link went, or another one) is removed.
    fn messages_wait_for_link(&self, stamp: &Stamp, device: &str, standing: Standing, wait: Duration) {
        let at = Instant::now() + wait;
        let (registered, why) = {
            let mut rt = self.social_messages.locked();
            rt.link_waits = true;
            (rt.report_due, rt.play_report_due) = (Some(at), Some(at));
            if standing == Standing::Reading {
                // Read within a moment, which wakes this thread: what is on its way keeps waiting.
                (false, None)
            } else {
                let registered = rt.reported.is_some() || rt.play_reported.is_some();
                (rt.reported, rt.play_reported) = (None, None);
                (rt.friends_sent, rt.play_friends_sent) = (None, None);
                rt.contacts.clear();
                rt.play_eligible.clear();
                (rt.streaming, rt.play_streaming) = (None, None);
                // (Synced at once when it is taken.)
                (rt.play_open, rt.play_sync_now) = (Some(false), true);
                if standing == Standing::Unproven || rt.problem.is_none() {
                    rt.problem = Some(tr("Link your VRChat account to use messages.").to_string());
                }
                (registered, rt.problem.clone().filter(|_| rt.open == Some(true)))
            }
        };
        if registered {
            registration_gone(stamp.clone(), device.to_string());
        }
        if let Some(why) = why {
            self.messages_settle(&why);
        }
        self.messages_publish();
    }

    /// The friends' codes of messages and "Want to play" are to go from Orbiters: this app's row, which both share, goes with its codes and the mail
    /// that waits for it (both are asked: the first answers only where messages are open). Whether Orbiters heard it. Who never had a key here never sent any.
    pub(super) fn messages_forget_friends(&self, api: &Api, token: &str) -> bool {
        let dir = orbiters_core::paths::config_dir().join("messages");
        #[cfg(test)]
        let dir = self.social_messages.locked().test_keys.clone().unwrap_or(dir);
        if !dir.exists() {
            return true;
        }
        let Ok(keys) = self.messages_keys() else { return false };
        let heard = |answer: Result<(), Refusal>| answer.map_or_else(|r| super::friend_codes::heard(r.status), |()| true);
        let done = heard(forget(api, token, &keys.device)) & heard(play_forget(api, token, &keys.device));
        if done {
            // Still here for ChatGPT: registered anew, without the friends.
            let mut rt = self.social_messages.locked();
            (rt.reported, rt.attempt, rt.friends_sent, rt.streaming) = (None, None, None, None);
            (rt.play_reported, rt.play_attempt, rt.play_friends_sent, rt.play_streaming) = (None, None, None, None);
            rt.contacts.clear();
            rt.play_eligible.clear();
            drop(rt);
            self.rests.wake(LOOP);
        }
        done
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

    /// What the stream says of this computer may have changed: looked at now.
    pub(super) fn messages_look_again(&self) {
        self.rests.wake(LOOP);
    }

    fn messages_current(&self, stamp: &Stamp) -> bool {
        self.social_messages.locked().identity.as_ref() == Some(stamp)
    }

    /// The member signed in: their server and credential.
    pub(super) fn messages_signed(&self) -> Option<(Api, String)> {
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

    /// Tests: everything the thread times is due now, but the gate; its next turn is at once.
    #[cfg(test)]
    pub(super) fn messages_due_now(&self) {
        let mut rt = self.social_messages.locked();
        (rt.report_due, rt.inbox_at, rt.stream_retry_at) = (None, None, None);
        (rt.play_report_due, rt.play_sync_at, rt.play_stream_retry_at) = (None, None, None);
        drop(rt);
        self.rests.wake(LOOP);
    }

    /// Tests: the reports in a row that did not go through.
    #[cfg(test)]
    pub(super) fn messages_report_failures(&self) -> u32 {
        self.social_messages.locked().report_failures
    }

    /// Tests: this controller's messages go to `api` with `token`, its key in `keys`.
    #[cfg(test)]
    pub(super) fn messages_for_tests(&self, api: Api, token: &str, keys: std::path::PathBuf) {
        // The list of linked accounts is another worker's, which does not run here: not offered, so Orbiters' answer to a report says
        // whether the account is linked. (A test of the list sets it after this.)
        self.update(|s| s.vrchat_link.unread = Some(crate::parts::vrchat_link::Unread::NotOffered));
        let mut rt = self.social_messages.locked();
        rt.test_api = Some((api, token.to_string()));
        rt.test_keys = Some(keys);
        drop(rt);
        self.update(|s| s.settings.consent.friends = true);
    }

    pub(super) fn messages_tick(self: &Shared) {
        // With the friends' codes off nobody could find this app: it does not register, but for ChatGPT, which the person let ask on
        // this computer (without the friends then: `messages_report`).
        let signed = self.messages_signed().filter(|_| self.friend_codes_on() || self.chatgpt_switched_on());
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
                    MESSAGES_GATE.answered();
                    rt.open = Some(open);
                    rt.gate_due = Some(Instant::now() + GATE_EVERY);
                }
                Err(r) => {
                    // A refused credential is the account's one path (batch 1209), not this feature's warning.
                    if r.status != 401 {
                        // (0: not reached. The page says so, and it is asked again.)
                        if r.status != 0 && MESSAGES_GATE.warns_answer(r.status, r.offline) {
                            orbiters_core::log_warn!("messages: Orbiters did not say whether it carries them ({status})", status = r.status); // i18n: not shown (the log)
                        } else {
                            orbiters_core::log_info!("messages: Orbiters did not say whether it carries them ({status})", status = r.status); // i18n: not shown (the log)
                        }
                    }
                    rt.gate_due = Some(Instant::now() + GATE_RETRY);
                    drop(rt);
                    if r.status == 401 {
                        self.credential_refused(&token, Instant::now());
                    }
                }
            }
        }
        let gate_said = self.social_messages.locked().open;
        let messages_open = gate_said == Some(true);
        if !messages_open {
            let mut rt = self.social_messages.locked();
            rt.contacts.clear();
            rt.streaming = None;
            drop(rt);
            self.messages_settle(if gate_said.is_none() { tr("Orbiters couldn't be reached. Try again.") } else { tr("Orbiters messages are off right now.") });
        }
        let Ok(keys) = self.messages_keys() else {
            if messages_open {
                let why = tr("Orbiters messages can't start on this computer: its message key can't be read.").to_string();
                self.social_messages.locked().problem = Some(why.clone());
                self.messages_settle(&why);
            }
            self.messages_publish();
            return;
        };
        // The VRChat account on show in Social, and its friends.
        let view = self.view();
        let account = super::social::account_of(&view).map(str::to_string);
        self.social_messages.locked().current = account.clone();
        let Some(account) = account else {
            {
                let mut rt = self.social_messages.locked();
                rt.contacts.clear();
                rt.for_vrchat = true;
            }
            self.messages_settle(tr("Sign in to VRChat to send it."));
            self.messages_publish();
            return;
        };
        // Only a list VRChat gave in this run (review 1204 #1): the one kept from the last run is for showing while it is read
        // again, never for telling Orbiters who the friends are or for taking a message in. Mail waits on Orbiters meanwhile.
        let live = view.launcher.kept.is_none() && !(view.launcher.friends.is_empty() && view.launcher.loading);
        let friends: BTreeSet<String> = view.launcher.everyone().map(|f| f.id.clone()).filter(|id| id != &account).collect();
        let standing = view.vrchat_link.standing(&account);
        drop(view);
        self.social_messages.locked().for_vrchat = !live;
        if !live {
            self.social_messages.locked().contacts.clear();
            self.messages_settle(tr("Your VRChat friends list is still loading. Try again in a moment."));
            self.messages_publish();
            return;
        }
        // The person let ChatGPT ask on this computer: the stream says so. One that says otherwise is opened again.
        let computer = self.chatgpt_wanted(&api, &token);
        if !self.messages_current(&stamp) {
            return;
        }
        {
            let mut rt = self.social_messages.locked();
            if rt.computer != computer {
                rt.computer = computer;
                if rt.streaming.take().is_some() {
                    rt.stream_retry_at = None;
                }
                if rt.play_streaming.take().is_some() {
                    rt.play_stream_retry_at = None;
                }
            }
        }
        // Orbiters takes messages and "Want to play with you" for a proven link alone: any other account is not named to it, but a claimed
        // one where Orbiters says that is enough for the latter (it then registers without a contact: nobody writes to it, nor it to anybody).
        let wait = self.social_messages.locked().unlinked.wait(&account, standing, Instant::now());
        if let Some(wait) = wait {
            return self.messages_wait_for_link(&stamp, &keys.device, standing, wait);
        }
        {
            let mut rt = self.social_messages.locked();
            if std::mem::take(&mut rt.link_waits) {
                (rt.report_due, rt.play_report_due) = (None, None);
            }
        }
        if messages_open {
            self.messages_report(&api, &token, &stamp, &keys, &account, &friends);
            if self.social_messages.locked().reported.as_deref() != Some(account.as_str()) {
                let why = {
                    let rt = self.social_messages.locked();
                    // (Turned off since this turn asked: they say so, not that Orbiters could not be reached.)
                    let off = (rt.open == Some(false)).then(|| tr("Orbiters messages are off right now.").to_string());
                    off.or_else(|| rt.problem.clone()).unwrap_or_else(|| tr("Orbiters couldn't be reached. Try again.").to_string())
                };
                self.messages_settle(&why);
                self.messages_publish();
                return;
            }
            self.messages_stream(&api, &token, &stamp, &keys.device);
            self.messages_read(&api, &token, &stamp, &keys, &account, &friends);
            self.messages_send(&api, &token, &stamp, &keys, &account);
            self.play_intents_sync(&api, &token, &stamp, &account);
        } else if gate_said == Some(false) {
            // Even if Orbiters direct messages are closed on the server, "Want to play with you" runs via `/n4n0/play-intents`.
            // Only on Orbiters' word that they are closed: a gate that did not answer is not known yet (Astra 1214 SOC-01).
            self.play_intents_fallback_report(&api, &token, &stamp, &keys, &account, &friends);
            if self.social_messages.locked().play_reported.as_deref() == Some(account.as_str()) {
                self.play_intents_fallback_stream(&api, &token, &stamp, &keys.device);
                self.play_intents_sync(&api, &token, &stamp, &account);
            }
        }
        self.messages_publish();
    }

    /// Reports this app when it is due (another account, other friends, ten minutes since).
    fn messages_report(self: &Shared, api: &Api, token: &str, stamp: &Stamp, keys: &Keys, account: &str, friends: &BTreeSet<String>) {
        let (digest, codes) = (digest(friends), self.friend_codes_on());
        let (due, with_friends) = {
            let rt = self.social_messages.locked();
            // The friends' hashes go only for an account Orbiters already took as a proven link of this member (Astra 1214
            // SOC-01): another account, or one refused, first goes alone, and its list follows at the next turn.
            let confirmed = rt.reported.as_deref() == Some(account);
            let changed = codes && rt.friends_sent != Some(digest);
            // Something not tried yet goes at once; the same again only when its time comes.
            let tried = rt.attempt.as_ref().is_some_and(|(a, d)| a == account && *d == digest);
            (!tried || rt.report_due.is_none_or(|t| Instant::now() >= t), confirmed && changed)
        };
        if !due {
            return;
        }
        let answer = report(api, token, keys, account, with_friends.then_some(friends));
        if with_friends {
            self.friend_codes_sent();
        }
        if !self.messages_current(stamp) {
            return;
        }
        let mut rt = self.social_messages.locked();
        rt.attempt = Some((account.to_string(), digest));
        let failures = std::mem::take(&mut rt.report_failures);
        match answer {
            Ok(r) => {
                MESSAGES_REPORT.answered();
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
                // The link confirmed without the list: the list follows at the next turn.
                let follow = codes && (!r.friends_known || rt.friends_sent != Some(digest));
                rt.report_due = Some(Instant::now() + if follow { TURN } else { REPORT_EVERY });
                rt.contacts = r.contacts;
                rt.problem = None;
            }
            Err(r) if r.is(403, "not_linked") => {
                rt.reported = None;
                rt.contacts.clear();
                rt.streaming = None;
                rt.unlinked.refused(account, Instant::now());
                rt.link_waits = true;
                rt.report_due = Some(Instant::now() + UNLINKED_EVERY);
                rt.problem = Some(if r.message.trim().is_empty() { tr("Link your VRChat account to use messages.").to_string() } else { r.words() });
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
                if MESSAGES_REPORT.warns_answer(if of_orbiters(&r) { r.status } else { 0 }, r.offline) {
                    orbiters_core::log_warn!("messages: the report did not go through ({status}); trying again with longer pauses", status = r.status); // i18n: not shown (the log)
                } else if rt.report_failures == 1 {
                    orbiters_core::log_info!("messages: the report did not go through ({status}); trying again with longer pauses", status = r.status); // i18n: not shown (the log)
                }
                rt.report_due = Some(Instant::now() + report_pause(rt.report_failures));
            }
        }
    }

    /// Keeps the event stream open on a thread of its own (opened again after a pause that grows while it fails).
    fn messages_stream(self: &Shared, api: &Api, token: &str, stamp: &Stamp, device: &str) {
        let (number, computer) = {
            let mut rt = self.social_messages.locked();
            if rt.streaming.is_some() || rt.stream_retry_at.is_some_and(|t| Instant::now() < t) {
                return;
            }
            rt.streams += 1;
            let number = rt.streams;
            rt.streaming = Some(number);
            (number, rt.computer)
        };
        let ctl = self.clone();
        let (server, device) = (api.clone(), device.to_string());
        let (url, token, stamp) = (api.url(&format!("n4n0/messages/events?device={device}{}", if computer { "&computer=1" } else { "" })), token.to_string(), stamp.clone());
        std::thread::Builder::new()
            .name("social-messages-events".into())
            .spawn(move || {
                let still = || {
                    let rt = ctl.social_messages.locked();
                    !ctl.quitting.load(Ordering::Relaxed) && rt.streaming == Some(number) && rt.identity.as_ref() == Some(&stamp)
                };
                let opened = Instant::now();
                let result = super::event_stream::follow(&url, &token, STREAM_IDLE, EVENT_MOST, still, |event, data| {
                    match event {
                        // Something waits for this app.
                        "wake" => ctl.social_messages.locked().inbox_now = true,
                        // A friend's app appeared or changed: reported again, their keys come with the answer.
                        "contacts" => {
                            let mut rt = ctl.social_messages.locked();
                            rt.report_due = None;
                            rt.play_sync_now = true;
                        }
                        "play_intent" | "play_intent_sync" => {
                            ctl.handle_play_sse(event, data);
                            return true;
                        }
                        "computer" if computer => {
                            ctl.chatgpt_event(&server, &token, &device, data);
                            return true;
                        }
                        _ => return true,
                    }
                    ctl.rests.wake(LOOP);
                    true
                });
                let mut rt = ctl.social_messages.locked();
                if rt.streaming == Some(number) {
                    rt.streaming = None;
                }
                // The log says whether it answered; the pause goes by how long it lived (Astra 1214 #4). The stream ends at
                // every restart of Orbiters' server: opened again quietly (batch 1209).
                match &result {
                    Ok(true) => MESSAGES_EVENTS.answered(),
                    Err(e) if !super::account::refused_credential(e) => MESSAGES_EVENTS.failed(e),
                    _ => {}
                }
                let pause = super::event_stream::retry_pause(&mut rt.stream_failures, opened.elapsed(), STREAM_RETRY, STREAM_RETRY_MOST);
                rt.stream_retry_at = Some(Instant::now() + pause);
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
                Ok(page) => {
                    MESSAGES_INBOX.answered();
                    page
                }
                Err(r) => {
                    if r.status == 401 {
                        self.credential_refused(token, Instant::now());
                    } else if MESSAGES_INBOX.warns_answer(r.status, r.offline) {
                        orbiters_core::log_warn!("messages: the inbox could not be read ({status})", status = r.status); // i18n: not shown (the log)
                    } else {
                        orbiters_core::log_info!("messages: the inbox could not be read ({status})", status = r.status); // i18n: not shown (the log)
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
                            added.push((person.clone(), super::notify_sounds::Cue::Message, entry.at, entry.kind.clone()));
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
                if super::streak::passing_status(r.status) {
                    orbiters_core::log_info!("messages: Orbiters could not be told what was kept ({status})", status = r.status); // i18n: not shown (the log)
                } else {
                    orbiters_core::log_warn!("messages: Orbiters could not be told what was kept ({status})", status = r.status); // i18n: not shown (the log)
                }
                break;
            }
            if !more || cursor.is_none() {
                break;
            }
            after = cursor;
        }
        self.notify_arrived(&arrived, now(), |person| {
            let theirs = self.view().launcher.friend(person).map(|f| f.name.clone());
            theirs.or_else(|| self.social.locked().log.as_ref().and_then(|l| l.names.get(person).cloned())).unwrap_or_default()
        });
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
            let mut off = false;
            let outcome = match devices {
                None => Err(tr("They can't get Orbiters messages right now.").to_string()),
                Some(devices) => {
                    let plain = Plain { v: 1, from: account.to_string(), to: p.to.clone(), text: p.text.clone(), at: rfc3339(p.at), op: p.op.clone() };
                    send(api, token, keys, &plain, &devices).map_err(|r| {
                        off = r.is(404, "not_found");
                        if off {
                            return tr("Orbiters messages are off right now.").to_string();
                        }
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
            if off {
                // Turned off since this turn asked: all that waits says so, and the gate is asked at the next turn.
                let mut rt = self.social_messages.locked();
                (rt.open, rt.gate_due, rt.streaming) = (Some(false), None, None);
                rt.contacts.clear();
                drop(rt);
                self.messages_settle(tr("Orbiters messages are off right now."));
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
                let _ = self.social_edit(&account, |log| log.mute(&person, on));
            }
            Command::Read { person } => {
                let _ = self.social_edit(&account, |log| log.mark_read(&person));
            }
            Command::PlayIntentSet { to, epoch } => {
                if epoch != 0 && epoch != self.identity_epoch() {
                    return;
                }
                if !orbiters_core::vrchat_accounts::is_user_id(&to) || to == account || orbiters_core::service_accounts::is_service(&to) {
                    return;
                }
                let Some((api, token)) = self.messages_signed() else { return };
                {
                    let mut rt = self.social_messages.locked();
                    rt.play_busy = Some(to.clone());
                    rt.play_error = None;
                }
                self.messages_publish();
                let ctl = self.clone();
                let _ = std::thread::Builder::new().name("play-intent-set".into()).spawn(move || {
                    let res = play_set(&api, &token, &account, &to);
                    {
                        let mut rt = ctl.social_messages.locked();
                        if rt.play_busy.as_deref() == Some(to.as_str()) {
                            rt.play_busy = None;
                        }
                        match res {
                            Ok(intent) => {
                                rt.play_error = None;
                                rt.play_sent.retain(|p| p.vrchat_id != intent.vrchat_id);
                                rt.play_sent.insert(0, intent);
                                rt.play_sync_now = true;
                            }
                            Err(r) => {
                                rt.play_error = Some(r.words());
                            }
                        }
                    }
                    ctl.messages_publish();
                    ctl.rests.wake(LOOP);
                });
            }
            Command::PlayIntentStop { to, epoch } => {
                if epoch != 0 && epoch != self.identity_epoch() {
                    return;
                }
                if !orbiters_core::vrchat_accounts::is_user_id(&to) {
                    return;
                }
                let Some((api, token)) = self.messages_signed() else { return };
                {
                    let mut rt = self.social_messages.locked();
                    rt.play_busy = Some(to.clone());
                    rt.play_error = None;
                }
                self.messages_publish();
                let ctl = self.clone();
                let _ = std::thread::Builder::new().name("play-intent-stop".into()).spawn(move || {
                    let res = play_stop(&api, &token, &account, &to);
                    {
                        let mut rt = ctl.social_messages.locked();
                        if rt.play_busy.as_deref() == Some(to.as_str()) {
                            rt.play_busy = None;
                        }
                        match res {
                            Ok(()) => {
                                rt.play_error = None;
                                rt.play_sent.retain(|p| p.vrchat_id != to);
                                rt.play_sync_now = true;
                            }
                            Err(r) => {
                                rt.play_error = Some(r.words());
                            }
                        }
                    }
                    ctl.messages_publish();
                    ctl.rests.wake(LOOP);
                });
            }
            Command::PlayIntentDismiss { from, epoch } => {
                if epoch != 0 && epoch != self.identity_epoch() {
                    return;
                }
                if !orbiters_core::vrchat_accounts::is_user_id(&from) {
                    return;
                }
                let Some((api, token)) = self.messages_signed() else { return };
                {
                    // Optimistic silent dismiss: disappears from receiver's grid immediately; sender is never notified.
                    let mut rt = self.social_messages.locked();
                    rt.play_received.retain(|p| p.vrchat_id != from);
                    rt.play_error = None;
                }
                self.messages_publish();
                let ctl = self.clone();
                let _ = std::thread::Builder::new().name("play-intent-dismiss".into()).spawn(move || {
                    if let Err(r) = play_dismiss(&api, &token, &account, &from) {
                        let mut rt = ctl.social_messages.locked();
                        rt.play_error = Some(r.words());
                        rt.play_sync_now = true;
                        drop(rt);
                        ctl.messages_publish();
                        ctl.rests.wake(LOOP);
                    }
                });
            }
            _ => {}
        }
    }

    /// Fallback device/friend-hash registration when `N4N0_MESSAGES` is not enabled on the server.
    fn play_intents_fallback_report(self: &Shared, api: &Api, token: &str, stamp: &Stamp, keys: &Keys, account: &str, friends: &BTreeSet<String>) {
        let (digest, codes) = (digest(friends), self.friend_codes_on());
        let (due, with_friends) = {
            let rt = self.social_messages.locked();
            // As for messages: hashes only once Orbiters took this account as a proven link (Astra 1214 SOC-01).
            let confirmed = rt.play_reported.as_deref() == Some(account);
            let changed = codes && rt.play_friends_sent != Some(digest);
            let tried = rt.play_attempt.as_ref().is_some_and(|(a, d)| a == account && *d == digest);
            (!tried || rt.play_report_due.is_none_or(|t| Instant::now() >= t), confirmed && changed)
        };
        if !due {
            return;
        }
        let answer = play_report_device(api, token, keys, account, with_friends.then_some(friends));
        if with_friends {
            self.friend_codes_sent();
        }
        if !self.messages_current(stamp) {
            return;
        }
        let mut rt = self.social_messages.locked();
        rt.play_attempt = Some((account.to_string(), digest));
        match answer {
            Ok((known, eligible)) => {
                if rt.play_reported.as_deref() != Some(account) {
                    rt.play_sync_now = true;
                }
                rt.play_reported = Some(account.to_string());
                rt.play_friends_sent = if with_friends { Some(digest) } else { rt.play_friends_sent };
                if !known {
                    rt.play_friends_sent = None;
                }
                rt.play_eligible = eligible;
                let follow = codes && (!known || rt.play_friends_sent != Some(digest));
                rt.play_report_due = Some(Instant::now() + if follow { TURN } else { REPORT_EVERY });
            }
            // Refused for this account (another account is tried at once: `play_attempt` names the account), asked again when
            // due or once its link changes, so a link made later opens it (Astra 1214 SOC-06).
            Err(r) if r.status == 404 => {
                rt.play_open = Some(false);
                rt.play_reported = None;
                rt.play_eligible.clear();
                rt.play_report_due = Some(Instant::now() + GATE_EVERY);
            }
            Err(r) if r.is(403, "not_linked") => {
                rt.play_open = Some(false);
                rt.play_reported = None;
                rt.play_eligible.clear();
                rt.unlinked.refused(account, Instant::now());
                rt.link_waits = true;
                rt.play_report_due = Some(Instant::now() + UNLINKED_EVERY);
            }
            Err(_) => {
                rt.play_report_due = Some(Instant::now() + REPORT_RETRY);
            }
        }
    }

    /// Fallback SSE stream on `/n4n0/play-intents/events` when `/n4n0/messages` is off.
    fn play_intents_fallback_stream(self: &Shared, api: &Api, token: &str, stamp: &Stamp, device: &str) {
        let (number, computer) = {
            let mut rt = self.social_messages.locked();
            if rt.streaming.is_some() || rt.play_streaming.is_some() || rt.play_stream_retry_at.is_some_and(|t| Instant::now() < t) {
                return;
            }
            rt.streams += 1;
            let number = rt.streams;
            rt.play_streaming = Some(number);
            (number, rt.computer)
        };
        let ctl = self.clone();
        let (server, device) = (api.clone(), device.to_string());
        let (url, token, stamp) = (api.url(&format!("n4n0/play-intents/events?device={device}{}", if computer { "&computer=1" } else { "" })), token.to_string(), stamp.clone());
        std::thread::Builder::new()
            .name("social-play-events".into())
            .spawn(move || {
                let still = || {
                    let rt = ctl.social_messages.locked();
                    !ctl.quitting.load(Ordering::Relaxed) && rt.play_streaming == Some(number) && rt.identity.as_ref() == Some(&stamp)
                };
                let opened = Instant::now();
                let result = super::event_stream::follow(&url, &token, STREAM_IDLE, EVENT_MOST, still, |event, data| {
                    match event {
                        "play_intent" | "play_intent_sync" => ctl.handle_play_sse(event, data),
                        "computer" if computer => ctl.chatgpt_event(&server, &token, &device, data),
                        "contacts" => {
                            let mut rt = ctl.social_messages.locked();
                            rt.play_report_due = None;
                            rt.play_sync_now = true;
                            drop(rt);
                            ctl.rests.wake(LOOP);
                        }
                        _ => {}
                    }
                    true
                });
                let mut rt = ctl.social_messages.locked();
                if rt.play_streaming == Some(number) {
                    rt.play_streaming = None;
                }
                let pause = super::event_stream::retry_pause(&mut rt.play_stream_failures, opened.elapsed(), STREAM_RETRY, STREAM_RETRY_MOST);
                rt.play_stream_retry_at = Some(Instant::now() + pause);
                drop(rt);
                if let Err(e) = &result {
                    ctl.orbiters_refused(e, &token);
                }
                ctl.rests.wake(LOOP);
            })
            .or_log("a thread could not be started");
    }

    /// Syncs `GET /n4n0/play-intents` when due (account changed, SSE push arrived, or periodic refresh).
    fn play_intents_sync(self: &Shared, api: &Api, token: &str, stamp: &Stamp, account: &str) {
        let due = {
            let rt = self.social_messages.locked();
            if !rt.play_sync_now && rt.play_open == Some(false) && rt.play_account.as_deref() == Some(account) && rt.play_sync_at.is_some_and(|t| t.elapsed() < GATE_EVERY) {
                return;
            }
            let live_stream = rt.streaming.is_some() || rt.play_streaming.is_some();
            let every = if live_stream { INBOX_ANYWAY } else { INBOX_EVERY };
            rt.play_sync_now || rt.play_account.as_deref() != Some(account) || rt.play_sync_at.is_none_or(|t| t.elapsed() >= every)
        };
        if !due {
            return;
        }
        {
            let mut rt = self.social_messages.locked();
            rt.play_sync_now = false;
            rt.play_sync_at = Some(Instant::now());
            rt.play_news.clear();
        }
        let answer = play_summary(api, token, account);
        if !self.messages_current(stamp) {
            return;
        }
        let snap = self.view();
        let mut rt = self.social_messages.locked();
        match answer {
            Ok(summary) => {
                rt.play_open = Some(true);
                rt.play_account = Some(account.to_string());
                let mut received = with_news(summary.received, &rt.play_news);
                for p in &mut received {
                    (p.name, p.icon) = known_as(&snap, &p.vrchat_id)
                        .or_else(|| rt.play_received.iter().find(|was| was.vrchat_id == p.vrchat_id).map(|was| (was.name.clone(), was.icon.clone())))
                        .unwrap_or_default();
                }
                rt.play_received = received;
                rt.play_sent = summary.sent;
                rt.play_eligible = summary.eligible;
            }
            Err(r) if r.status == 404 || r.is(403, "not_linked") => {
                rt.play_open = Some(false);
                rt.play_account = Some(account.to_string());
                rt.play_received.clear();
                rt.play_sent.clear();
                rt.play_eligible.clear();
            }
            Err(r) => {
                // Asked again in a moment, not at the next look (ten minutes with a live stream): what the feature shows waits for it.
                let every = if rt.streaming.is_some() || rt.play_streaming.is_some() { INBOX_ANYWAY } else { INBOX_EVERY };
                rt.play_sync_at = Instant::now().checked_sub(every.saturating_sub(PLAY_RETRY));
                if r.status == 401 {
                    drop(rt);
                    self.credential_refused(token, Instant::now());
                }
            }
        }
    }

    /// Handles live SSE `"play_intent"` and `"play_intent_sync"` events from Orbiters. The person is in the friends list's row as
    /// their notice comes (batch 1292): the event itself puts them there, whatever was read of the rest.
    fn handle_play_sse(&self, event: &str, data: &str) {
        if event == "play_intent_sync" {
            self.social_messages.locked().play_sync_now = true;
            self.rests.wake(LOOP);
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            self.social_messages.locked().play_sync_now = true;
            self.rests.wake(LOOP);
            return;
        };
        let Some(from) = v["from"].as_str().filter(|id| orbiters_core::vrchat_accounts::is_user_id(id) && !orbiters_core::service_accounts::is_service(id)) else {
            return;
        };
        let to = v["to"].as_str().unwrap_or_default();
        let set_at = v["set_at"].as_str().and_then(unix_of).unwrap_or_else(now);
        let should_notify = v["notify"].as_bool().unwrap_or(true);
        let snap = self.view();
        let (name, icon) = known_as(&snap, from).unwrap_or_default();
        let for_current = {
            let mut rt = self.social_messages.locked();
            rt.play_sync_now = true;
            let matches_current = rt.current.as_deref() == Some(to);
            if matches_current {
                // Orbiters sends it only to an account it takes: no summary has to say so first. (None did where the first one failed,
                // and the row stayed away while the notice was up.)
                if rt.play_account.as_deref() != Some(to) {
                    (rt.play_received, rt.play_sent, rt.play_eligible) = Default::default();
                    rt.play_account = Some(to.to_string());
                }
                rt.play_open = Some(true);
                let intent = PlayIntent { name: name.clone(), icon: icon.clone(), ..PlayIntent::of(from, set_at) };
                rt.play_received = with_news(std::mem::take(&mut rt.play_received), std::slice::from_ref(&intent));
                rt.play_news.push(intent);
            }
            matches_current
        };
        self.messages_publish();
        self.rests.wake(LOOP);
        if for_current && should_notify {
            let name = if name.is_empty() { tr("A friend").to_string() } else { name };
            let world = snap
                .launcher
                .friend(from)
                .and_then(|f| match &f.whereabouts {
                    orbiters_core::launcher::Whereabouts::World(p) if !p.world_name.is_empty() => Some(p.world_name.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            drop(snap);
            self.social_notice_want_to_play(from.to_string(), name, icon, world);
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

    /// Batch 1215 item 3: signed in to Orbiters with no VRChat account on show (or its friends list not read in this run), or with an
    /// account Orbiters refused (not linked), the thread sleeps until something is due instead of turning every [`TURN`] for ever.
    #[test]
    fn the_thread_sleeps_while_nothing_of_the_account_can_run() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        let rests = || ctl.messages_rests().expect("signed in: something is due some time");
        {
            let mut rt = ctl.social_messages.locked();
            rt.identity = Some(("http://127.0.0.1:9/".into(), "token".into()));
            rt.open = Some(true);
            rt.gate_due = Some(Instant::now() + GATE_EVERY);
            // As the turn leaves it with no VRChat account on show.
            rt.for_vrchat = true;
        }
        assert!(rests() > Duration::from_secs(500), "no VRChat account: until the gate, {:?}", rests());
        {
            // An account Orbiters refused: its report again in UNLINKED_EVERY, the play sync never before it is taken.
            let mut rt = ctl.social_messages.locked();
            rt.for_vrchat = false;
            rt.current = Some(WREN.into());
            rt.reported = None;
            rt.report_due = Some(Instant::now() + UNLINKED_EVERY);
        }
        assert!(rests() > TURN + Duration::from_millis(500), "not linked: until its next report, {:?}", rests());
        // Taken: the inbox and the play sync are read at once (a turn at the most).
        ctl.social_messages.locked().reported = Some(WREN.into());
        assert_eq!(rests(), TURN);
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
        /// It shuts as this is asked ("METHOD route"): the app is in the middle of a turn then.
        pub(in crate::controller) shuts_at: Option<&'static str>,
        pub(in crate::controller) down: bool,
        /// How many times each "<credential> METHOD route" was asked.
        pub(in crate::controller) asked: BTreeMap<String, usize>,
        /// "Want to play with you" fake table: `(from, to)` -> `(set_at, dismissed_at)`
        play_intents: BTreeMap<(String, String), (i64, Option<i64>)>,
        /// VRChat accounts that are no proven link of their member (both device routes answer 403 not_linked).
        pub(in crate::controller) unlinked: BTreeSet<String>,
        /// Messages off on this server (their routes answer 404; "Want to play with you" still runs), or its gate failing.
        pub(in crate::controller) messages_off: bool,
        pub(in crate::controller) gate_down: bool,
        /// "<credential> <account>" each device route took (a 200).
        accepted: BTreeSet<String>,
        /// Friend hashes that came for an account before either device route had taken it: never (Astra 1214 SOC-01).
        pub(in crate::controller) early_hashes: Vec<String>,
    }

    impl Fake {
        /// How many friend hashes Orbiters holds for `account` (any of its apps).
        pub(in crate::controller) fn hashes_of(&self, account: &str) -> usize {
            self.devices.values().filter(|(_, a, ..)| a == account).map(|(.., f)| f.len()).sum()
        }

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
            if self.shuts_at.is_some_and(|at| at == format!("{method} {route}")) {
                self.closed = true;
            }
            if self.closed {
                return (404, json!({ "code": "not_found" }));
            }
            if self.down && route == "/n4n0/messages/device" {
                return (503, json!({ "code": "unavailable" }));
            }
            if self.gate_down && route == "/n4n0/messages" {
                return (503, json!({ "code": "unavailable" }));
            }
            if self.messages_off && route.starts_with("/n4n0/messages") {
                return (404, json!({ "code": "not_found" }));
            }
            if method == "PUT" && route.ends_with("/device") {
                let account = body["vrchat_id"].as_str().unwrap_or_default().to_string();
                let taken = format!("{token} {account}");
                if !body["friends"].is_null() && !self.accepted.contains(&taken) {
                    self.early_hashes.push(format!("{route} {account}"));
                }
                if self.unlinked.contains(&account) {
                    self.devices.remove(body["device"].as_str().unwrap_or_default());
                    return (403, json!({ "code": "not_linked", "message": "Link this VRChat account to your Orbiters account first." }));
                }
                self.accepted.insert(taken);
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
                ("PUT", "/n4n0/play-intents/device") => {
                    let device = body["device"].as_str().unwrap().to_string();
                    let account = body["vrchat_id"].as_str().unwrap().to_string();
                    let had = self.devices.get(&device).filter(|(_, a, ..)| *a == account).map(|(.., f)| f.clone());
                    let friends = match body["friends"].as_array() {
                        Some(list) => Some(list.iter().map(|h| h.as_str().unwrap().to_string()).collect()),
                        None => had,
                    };
                    let known = friends.is_some();
                    self.devices.insert(device.clone(), (token.into(), account, body["key"].as_str().unwrap().into(), friends.unwrap_or_default()));
                    let eligible: Vec<String> = self
                        .contacts(&device)
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(|c| c["vrchat_id"].as_str().map(str::to_string))
                        .collect();
                    (200, json!({ "friends_known": known, "eligible": eligible }))
                }
                ("GET", "/n4n0/play-intents") => {
                    let account = q("vrchat_id");
                    let device = self.devices.iter().find(|(_, (t, a, ..))| t == token && *a == account).map(|(d, _)| d.clone());
                    let eligible: Vec<String> = device
                        .as_deref()
                        .and_then(|d| self.contacts(d).as_array().cloned())
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|c| c["vrchat_id"].as_str().map(str::to_string))
                        .collect();
                    let received: Vec<Value> = self
                        .play_intents
                        .iter()
                        .filter(|((_, to), (set_at, dismissed))| *to == account && dismissed.is_none_or(|d| d < *set_at))
                        .map(|((from, _), (set_at, _))| json!({ "from": from, "set_at": rfc3339(*set_at) }))
                        .collect();
                    let sent: Vec<Value> = self
                        .play_intents
                        .iter()
                        .filter(|((from, _), _)| *from == account)
                        .map(|((_, to), (set_at, _))| json!({ "to": to, "set_at": rfc3339(*set_at) }))
                        .collect();
                    (200, json!({ "full_days": 7, "fade_days": 30, "received": received, "sent": sent, "eligible": eligible }))
                }
                ("POST", "/n4n0/play-intents") => {
                    let from = body["from_vrchat_id"].as_str().unwrap().to_string();
                    let to = body["to_vrchat_id"].as_str().unwrap().to_string();
                    let at = now();
                    self.play_intents.insert((from.clone(), to.clone()), (at, None));
                    (200, json!({ "from": from, "to": to, "set_at": rfc3339(at), "brightness": 1.0, "notified": true }))
                }
                ("DELETE", "/n4n0/play-intents") => {
                    let from = q("from_vrchat_id");
                    let to = q("to_vrchat_id");
                    let removed = self.play_intents.remove(&(from, to)).is_some();
                    (200, json!({ "removed": removed }))
                }
                ("DELETE", "/n4n0/play-intents/device") => {
                    let device = q("device");
                    self.devices.remove(&device);
                    (200, json!({ "removed": true }))
                }
                ("DELETE", "/n4n0/calls/presence") => {
                    *self.asked.entry(format!("{token} {method} {path}")).or_default() += 1;
                    (200, json!({ "ok": true }))
                }
                ("POST", "/n4n0/play-intents/dismiss") => {
                    let to = body["to_vrchat_id"].as_str().unwrap().to_string();
                    let from = body["from_vrchat_id"].as_str().unwrap().to_string();
                    if let Some((_, dismissed)) = self.play_intents.get_mut(&(from, to)) {
                        *dismissed = Some(now() + 1);
                    }
                    (200, json!({ "dismissed": true }))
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

    #[test]
    fn play_intents_eligibility_excludes_service_accounts_and_unopened_state() {
        let service_id = orbiters_core::service_accounts::BUILT_IN[0].0;
        let mut pi = PlayIntents {
            open: true,
            eligible: set(&[FINCH, service_id]),
            sent: vec![
                PlayIntent::of(FINCH, 1_700_000_000),
                PlayIntent::of(STRANGER, 1_700_000_000 - 40 * 86_400),
            ],
            received: vec![
                PlayIntent::of(WREN, 1_700_000_000 - 22 * 86_400),
                PlayIntent::of(STRANGER, 1_700_000_000 - 38 * 86_400),
            ],
            ..Default::default()
        };
        let t = 1_700_000_000;
        assert!(pi.is_eligible(FINCH), "eligible proven N4N0 mutual friend");
        assert!(!pi.is_eligible(STRANGER), "non-eligible friend never shows button");
        assert!(!pi.is_eligible(service_id), "service account is never eligible");
        assert_eq!(pi.sent_to(FINCH, t).map(|(_, b)| b), Some(1.0));
        assert!(pi.sent_to(STRANGER, t).is_none(), "expired sent intent is gone");
        let active = pi.active_received(t);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].0.vrchat_id, WREN);
        assert!((active[0].1 - 0.5).abs() < 1e-4, "day 22 is half-faded");
        pi.open = false;
        assert!(!pi.is_eligible(FINCH), "closed play intents hides button for everyone");
    }

    fn event(ctl: &Shared, from: &str, to: &str, at: &str) {
        ctl.handle_play_sse("play_intent", &json!({ "from": from, "to": to, "set_at": at, "notify": true }).to_string());
    }

    /// Batch 1292 (owner: "I got a "want to play with you" from this friend but his profile took a while to appear here"): in the
    /// very state that carries the notice, the friends list's row has them too, with the name and the picture the notice shows. No
    /// summary was read (the first one failed), and the friends list has not brought that person yet in the second case.
    #[test]
    fn who_wants_to_play_is_in_the_row_with_the_notice() {
        let ctl = crate::controller::Controller::new(orbiters_core::settings::Settings::default());
        ctl.update(|s| {
            let mut friend = orbiters_core::launcher::Friend { id: WREN.into(), name: "Wren".into(), ..Default::default() };
            friend.look.icon = "https://files.example.com/wren".into();
            s.launcher.friends = vec![friend];
            let mut social = (*s.social).clone();
            social.account = Some(FINCH.into());
            social.names.insert(STRANGER.into(), "Robin".into());
            s.social.set(social);
        });
        {
            let mut rt = ctl.social_messages.locked();
            rt.identity = Some(("http://127.0.0.1:1/".into(), "orbit-test".into()));
            rt.current = Some(FINCH.into());
        }
        event(&ctl, WREN, FINCH, "2026-12-29T17:21:38Z");
        let s = ctl.view();
        assert_eq!(s.social_notice.want_to_play.as_ref().map(|c| (c.from_id.as_str(), c.from_name.as_str())), Some((WREN, "Wren")), "the notice");
        let in_row = |s: &crate::state::Snapshot| s.social.play_intents.received.iter().map(|p| (p.vrchat_id.clone(), p.name.clone(), p.icon.clone())).collect::<Vec<_>>();
        assert!(s.social.play_intents.open);
        assert_eq!(in_row(&s), [(WREN.to_string(), "Wren".to_string(), "https://files.example.com/wren".to_string())], "and the row");
        // Someone the friends list has not brought yet: by the name their conversation keeps.
        event(&ctl, STRANGER, FINCH, "2026-12-29T17:22:00Z");
        assert_eq!(in_row(&ctl.view())[0], (STRANGER.to_string(), "Robin".to_string(), String::new()));
        // For another of the member's accounts: neither.
        event(&ctl, WREN, STRANGER, "2026-12-29T17:23:00Z");
        assert_eq!(in_row(&ctl.view()).len(), 2);
    }

    /// An answer asked for before the event does not take them out of the row again; a newer one of theirs, and a dismissal in an
    /// answer asked for after it, count.
    #[test]
    fn a_summary_from_before_the_event_keeps_who_came_since() {
        let (old, new) = (PlayIntent::of(FINCH, 100), PlayIntent { name: "Wren".into(), ..PlayIntent::of(WREN, 200) });
        assert_eq!(with_news(vec![old.clone()], std::slice::from_ref(&new)), [new.clone(), old.clone()]);
        assert_eq!(with_news(vec![PlayIntent::of(WREN, 50), old.clone()], std::slice::from_ref(&new)), [new.clone(), old.clone()], "each once");
        assert_eq!(with_news(vec![PlayIntent::of(WREN, 200)], std::slice::from_ref(&new)), [PlayIntent::of(WREN, 200)]);
        assert_eq!(with_news(vec![old.clone()], &[]), [old]);
    }

    #[test]
    fn play_intents_http_flow_and_silent_dismiss() {
        let fake = Arc::new(std::sync::Mutex::new(Fake::default()));
        let api = serve_fake(fake);
        let (wren, finch) = (Keys::generate(), Keys::generate());
        play_report_device(&api, "orbit-wren", &wren, WREN, Some(&set(&[FINCH]))).unwrap();
        let (_, elig) = play_report_device(&api, "orbit-finch", &finch, FINCH, Some(&set(&[WREN]))).unwrap();
        assert!(elig.contains(WREN));

        // Wren clicks "Want to play with you" for Finch.
        let sent = play_set(&api, "orbit-wren", WREN, FINCH).unwrap();
        assert_eq!(sent.vrchat_id, FINCH);
        assert_eq!(play_summary(&api, "orbit-finch", FINCH).unwrap().received.len(), 1);
        assert_eq!(play_summary(&api, "orbit-wren", WREN).unwrap().sent.len(), 1);

        // Finch silently dismisses: gone for Finch, STILL LIT for Wren!
        play_dismiss(&api, "orbit-finch", FINCH, WREN).unwrap();
        assert!(play_summary(&api, "orbit-finch", FINCH).unwrap().received.is_empty(), "hidden from receiver after dismiss");
        assert_eq!(play_summary(&api, "orbit-wren", WREN).unwrap().sent.len(), 1, "sender still sees button lit (silent dismiss)");

        // Wren clicks again: restored for Finch!
        play_set(&api, "orbit-wren", WREN, FINCH).unwrap();
        assert_eq!(play_summary(&api, "orbit-finch", FINCH).unwrap().received.len(), 1, "re-click restores for receiver");

        // Wren stops explicitly: gone for both!
        play_stop(&api, "orbit-wren", WREN, FINCH).unwrap();
        assert!(play_summary(&api, "orbit-wren", WREN).unwrap().sent.is_empty());
        assert!(play_summary(&api, "orbit-finch", FINCH).unwrap().received.is_empty());
    }
}
