//! VRChat across the member's own devices (sync 1130, stream S; `night-1119/sync-1130/S.md`, its reviews `REVIEW-S.md` and
//! `VERIFY-S.md`).
//!
//! 1. **Diagnostics, always** (whatever the switches say): every end of a signed-in VRChat session here is told by the API
//!    client (`orbiters_core::vrchat_api::SessionEnd`) and written to the log and to `<logs>/vrchat-session-ends.jsonl` (hard
//!    size cap at each append), with what this device knows of the member's other devices signed in to the same account.
//! 2. **Hand-over** and 3. **one event host**: only for verified members while device sync is on.
//!
//! The rules (round 3):
//! - **The last check and the bytes leaving are one step.** The answer to `vrchat.session.ask` never holds a session; the giver
//!   sends it as its own `vrchat.session.give` event from inside the section every revocation, removal, account change and
//!   sign-out takes, right after checking there: a roster read from Orbiters that began after the question arrived, the asker
//!   still in it, the consent still holding, the giver's session the one it validated, the switches and the actor. No sealed
//!   session exists outside that section.
//! - **A press is for the question shown.** Every question has a random id; a press carries it AND the code and account it
//!   showed, and does nothing when any differs. Codes are 80 bits of the key's hash; two devices of the member with one code
//!   are a conflict: neither can be approved.
//! - **Compare-and-set on the session**: an adoption is kept only over the session version it was asked from and while the
//!   taking device still takes (checked again right before it is kept); a sign-out button carries the version it was shown
//!   with, and a stale one does nothing.
//! - **One durable, versioned, single-writer store** for grants and the "sign out here" refusal: every change re-reads, applies,
//!   writes atomically and reads back; a revocation is a tombstone; an unreadable store stops every hand-over in and out until it
//!   reads again or is reset.
//! - **Fresh, single-use evidence for events**: a follower's sign-in record (its session version and a nonce) must be newer than
//!   the one its last renewal used and written within [`EVIDENCE_FRESH_MS`] by the server's clock; a host's scheduling is not
//!   changed by what other devices report (they only lengthen their own waits). Histories are bounded.
//! - **Queues are per (VRChat account, host session)**, made with the role and dropped with it; loss is counted and a late
//!   acknowledgement can only acknowledge the loss its batch covered.

use super::{Controller, NoticeKind, Shared};
use orbiters_core::app_log::Word;
use orbiters_core::locks::*;
use orbiters_core::vrchat_api::{Handed, NotTaken, SessionEnd};
use orbiters_i18n::{fill, tr};
use orbiters_link::{wire, Background, LinkStatus, PeerPath, Reply};
use orbiters_sync::engine::Engine;
use orbiters_sync::log::Ctx;
use orbiters_sync::DeviceId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

pub(in crate::controller) mod deeds;
pub(in crate::controller) mod through;

pub use crate::devices::Consent;

/// The mailbox item naming the event host of a VRChat account (source `vrchat:<user>`, inside the encryption).
pub(super) const LEASE_KIND: &str = "vrchost";
/// Each device's VRChat sign-in (source: the device's id): diagnostics, and the evidence a follower presents.
pub(super) const STATE_KIND: &str = "vrcstate";
const LEASE_TTL_MS: u64 = if cfg!(test) { 6_000 } else { 5 * 60 * 1000 };
/// Renewed once less than this is left (about every two fifths of its life).
const LEASE_RENEW_LEFT: u64 = LEASE_TTL_MS * 3 / 5;
/// A `vrcstate` item lives this long; its write time by the server's clock is its expiry less this (every device uses it).
const STATE_TTL_MS: u64 = 29 * 24 * 3600 * 1000;
/// A follower's sign-in record counts as evidence while written within this long by the server's clock...
const EVIDENCE_FRESH_MS: u64 = if cfg!(test) { 20_000 } else { 3 * 60 * 1000 };
/// ...and a follower writes a new one this often while it wants to follow.
const EVIDENCE_EVERY_MS: u64 = if cfg!(test) { 1_000 } else { 90 * 1000 };
/// The giver waits at most this long for a roster read from Orbiters that began after the question arrived.
const FRESH_WAIT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 });
/// "Getting your sign-in from <device>…" shows this long at most.
const ASK_SHOWN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 6 });
const ASK_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 120 });
const ASK_QUIET: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 30 * 60 });
/// One question waits this long for its answer; a "coming" answer waits this long for the session.
const ASK_WAIT: Duration = Duration::from_secs(5);
const GIVE_WAIT: Duration = Duration::from_secs(if cfg!(test) { 8 } else { 20 });
/// The giver's look at VRChat is reused for this long with an unchanged session (one look per session version and minute).
const LOOK_REUSE: Duration = Duration::from_secs(60);
/// A device asks a give at most this often.
const GIVE_EVERY: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 20 });
const PROMPT_LIFE: Duration = Duration::from_secs(10 * 60);
const NO_LIFE: Duration = Duration::from_secs(60 * 60);
/// At most this many questions up, "This time" grants and "No"s held (the oldest go first).
pub(super) const QUESTIONS_MOST: usize = 32;
/// A follower not renewed for this long is dropped (checked at each use).
const FOLLOW_LIFE: Duration = Duration::from_secs(if cfg!(test) { 6 } else { 3 * 60 });
/// A host sends each follower something (a batch, or an empty heartbeat) at least this often (round 6).
const HEARTBEAT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });
/// A follower that heard nothing from its host this long (its own clock) reads VRChat itself again (round 6).
const HOST_SILENT: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 100 });
/// A host whose own VRChat feed is down this long says so in its heartbeats and gives the lease up (round 6).
const FEED_DOWN: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 2 * 60 });
/// How fresh the roster read a hand-off goes by must still be when the hand-off is made (round 6, root cause B).
const ROSTER_FRESH: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 30 });
/// A follower counts its subscription as lapsed this much before the host would (its own clock, measured from the yes).
const FOLLOW_MARGIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });
const SLOT_WAIT: Duration = Duration::from_millis(1500);
const HOST_QUIET: Duration = Duration::from_secs(30);
/// A wait a device reports lengthens its own next turn at most this long.
const PEER_WAIT_MOST: Duration = Duration::from_secs(60);
const FORWARD_MOST: usize = 256;
const EVENT_MOST: usize = 48 * 1024;
const NOTIFIED_MOST: usize = 2048;
const ENDS_MOST: u64 = 256 * 1024;
const NAME_MOST: usize = 40;

// ---- Names and codes ---------------------------------------------------------------------------------------------------------

/// A device's key as a code a person can compare on both devices: 80 bits of its hash in Crockford's base 32, `XXXX-XXXX-XXXX-XXXX`.
/// Matching a given device's code takes about 2^80 key generations (a second preimage), far beyond any device; two honest
/// devices share one with odds of 2^-80. A collision among the member's devices is shown as a conflict all the same.
pub(super) fn code_of(id: &DeviceId) -> String {
    #[cfg(test)]
    if let Some(code) = CODES.lock().unwrap().get(&id.to_string()) {
        return code.clone();
    }
    use sha2::{Digest, Sha256};
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let hash = Sha256::digest(id.as_bytes());
    let mut bits = u128::from_be_bytes(hash[..16].try_into().unwrap_or([0; 16]));
    let mut out = String::with_capacity(19);
    for i in 0..16 {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(ALPHABET[(bits >> 123) as usize] as char);
        bits <<= 5;
    }
    out
}

/// Tests: codes forced for some devices (a collision cannot be found otherwise).
#[cfg(test)]
pub(super) static CODES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// The devices of `roster` (with this one) whose code another of them shows too.
pub(super) fn colliding(roster: &[DeviceId]) -> BTreeSet<DeviceId> {
    let mut by: HashMap<String, Vec<DeviceId>> = HashMap::new();
    for d in roster {
        by.entry(code_of(d)).or_default().push(*d);
    }
    by.into_values().filter(|v| v.len() > 1).flatten().collect()
}

/// A name another device chose for itself, as it may be shown: no control, direction or invisible character, spaces made one,
/// at most [`NAME_MOST`] characters (the device's text is not trusted).
pub(super) fn clean_name(raw: &str) -> String {
    let kept: String = raw
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !matches!(*c as u32, 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2069 | 0xFEFF | 0xFFF9..=0xFFFB))
        .collect();
    let mut out = String::new();
    for word in kept.split(' ').filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out.chars().take(NAME_MOST).collect()
}

fn skeleton(name: &str) -> String {
    clean_name(name)
        .to_lowercase()
        .chars()
        .filter_map(|c| {
            let c = match c {
                '0' | 'о' | 'ο' | 'օ' => 'o',
                '1' | 'i' | 'í' | 'ì' | 'ı' | '|' | 'ł' | 'і' => 'l',
                'а' | 'α' | 'á' | 'à' => 'a',
                'е' | 'ε' | 'é' | 'è' | 'ё' => 'e',
                'р' | 'ρ' => 'p',
                'с' | 'ϲ' => 'c',
                'у' | 'γ' => 'y',
                'х' | 'χ' => 'x',
                'к' | 'κ' => 'k',
                'н' => 'h',
                'т' | 'τ' => 't',
                'в' => 'b',
                'м' => 'm',
                '5' => 's',
                c => c,
            };
            c.is_alphanumeric().then_some(c)
        })
        .collect::<String>()
        .replace("rn", "m")
        .replace("vv", "w")
}

pub(super) fn look_alike(a: &str, b: &str) -> bool {
    let (a, b) = (skeleton(a), skeleton(b));
    !a.is_empty() && a == b
}

// ---- Wire ------------------------------------------------------------------------------------------------------------------

/// What a device with no session asks (`vrchat.session.ask`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Ask {
    pub v: u8,
    pub last: Option<String>,
    /// This device's request: one while it waits for an answer, random, bound into the sealed session.
    pub request: String,
}

/// The answer: never the session itself (it comes as its own event).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "a", rename_all = "snake_case")]
pub(super) enum Answer {
    /// The session is on its way (as `vrchat.session.give`), unless something changes before it leaves.
    Coming,
    Asked,
    No,
    NoSession,
    OtherAccount,
    Off,
}

/// The session, sealed to the asking device (`vrchat.session.give`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Give {
    pub v: u8,
    pub request: String,
    pub user: String,
    pub sealed: String,
}

/// What became of a session given (`vrchat.session.result`): batch 1239. Its words are the source's; read back from another
/// device they are matched against these before anything is said of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Outcome {
    pub v: u8,
    #[serde(default)]
    pub request: String,
    pub taken: bool,
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub at: String,
    /// VRChat's status when it answered.
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default)]
    pub second_step: bool,
}

impl Outcome {
    pub(super) fn of(not: Option<&NotTaken>) -> Outcome {
        Outcome {
            v: 1,
            request: String::new(),
            taken: not.is_none(),
            class: not.map(|n| n.error.class().to_string()).unwrap_or_default(),
            at: not.map(|n| n.look.at.to_string()).unwrap_or_default(),
            status: not.and_then(|n| n.look.status),
            second_step: not.is_some_and(|n| n.look.second_step),
        }
    }

    /// Why it was not taken, as it is shown and acted on.
    fn why(&self) -> Option<crate::devices::NotTaken> {
        use crate::devices::NotTaken as Why;
        (!self.taken).then(|| match self.class.as_str() {
            _ if self.second_step => Why::SecondStep,
            "unauthorized" | "not_yours" => Why::Refused,
            // VRChat answered, and it was a refusal of this computer.
            "refused" if self.status.is_some_and(|s| (400..500).contains(&s)) => Why::Refused,
            _ => Why::Passing,
        })
    }
}

/// `word` if it is one of the source's own (a peer's text is never written to the log).
fn known_word(word: &str) -> Word {
    const WORDS: [&str; 18] = ["disabled", "deadline", "outcome_unknown", "unauthorized", "wrong_code", "rate_limited", "unavailable", "invalid_response", "storage", "not_found", "unsafe_url", "not_yours", "upload", "processing", "refused", "before", "look", "keeping"]; // i18n: not shown (the log)
    Word(WORDS.iter().find(|w| **w == word).copied().unwrap_or("another reason")) // i18n: not shown (the log)
}

/// Whose session a device takes, and for which request of its own.
#[derive(Clone, Debug)]
pub(crate) struct Giver {
    device: DeviceId,
    request: String,
}

/// The hand-overs of one Orbiters account that were not taken, by the other device. Kept by the controller: a link made again
/// (each hour the network is in doubt) makes a new [`Share`], and would forget them and ask again at once.
#[derive(Default)]
pub(super) struct HandOvers(BTreeMap<(String, DeviceId), HandedState>);

#[derive(Clone, Copy, Debug, Default)]
struct HandedState {
    here: Option<NotHere>,
    there: Option<crate::devices::NotTaken>,
}

/// A session not taken on this device.
#[derive(Clone, Copy, Debug)]
struct NotHere {
    why: crate::devices::NotTaken,
    /// How often in a row.
    times: u32,
    /// The giver's session as it published it then (its version, and since when): another one is tried.
    session: Option<(u64, u64)>,
    at: Instant,
}

/// How long until a hand-over that failed for something passing is tried again: soon, then less and less often.
pub(super) fn ask_again_in(times: u32) -> Duration {
    const STEPS: [u64; 6] = [30, 60, 120, 300, 600, 900];
    let s = STEPS[(times.max(1) as usize - 1).min(STEPS.len() - 1)];
    if cfg!(test) { Duration::from_millis(s * 20) } else { Duration::from_secs(s) }
}
/// A session VRChat refused here is tried again without a new one there only this rarely.
const REFUSED_AGAIN: Duration = Duration::from_secs(12 * 60 * 60);

/// What the host sends a follower: one batch, sequenced in the host's session (term), for one VRChat account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Events {
    pub v: u8,
    pub user: String,
    pub term: u64,
    /// The subscription this batch belongs to (new for every new subscription: round 5).
    #[serde(default)]
    pub delivery: u64,
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub m: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resync: bool,
    /// The host's own VRChat feed is down (it gives the lease up): the follower reads VRChat itself again (round 6).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub feed_down: bool,
}

use orbiters_sync::{keys, lease};

pub(super) fn binding(ctx: &Ctx, giver: &DeviceId, asker: &DeviceId, request: &str) -> Vec<u8> {
    format!("orbiters-vrchat-handover/3\n{}\n{}\n{giver}\n{asker}\n{request}\n", ctx.env, ctx.member).into_bytes()
}

/// What a hand-over is sealed for: the foundation's sealed payloads (`orbiters_sync::keys`, DESIGN-V2 A38), bound to this
/// domain and to [`binding`] as associated data (round 4: was this stream's own sealed box).
pub(super) const SEAL_DOMAIN: &str = "orbiters-vrchat-handover/3";

fn sync_id(id: &orbiters_link::DeviceId) -> DeviceId {
    DeviceId::from_bytes(*id.as_bytes())
}

fn link_id(id: &DeviceId) -> Option<orbiters_link::DeviceId> {
    orbiters_link::DeviceId::from_bytes(id.as_bytes()).ok()
}

pub(super) fn random_hex() -> String {
    let mut b = [0u8; 16];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn random_u64() -> u64 {
    rand_core::RngCore::next_u64(&mut rand_core::OsRng).max(1)
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn unb64(text: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

// ---- Who an action is for (round 6, root cause A) ----------------------------------------------------------------------------

/// Who an action is for, captured where the person pressed or the request arrived, and passed BY VALUE down to the effect.
/// Only [`still_current`] compares it with what is current, inside the effect's own critical section.
#[derive(Clone, Debug)]
pub(crate) struct Scope {
    pub env: String,
    pub member: u64,
    /// The devices account ("production/42").
    pub account: String,
    /// The Orbiters sign-in epoch.
    pub epoch: u64,
    /// The account actor's generation (0: no actor: the store is written directly).
    pub actor: u64,
    /// The devices share's generation (0: no share).
    pub share: u64,
    /// This device's key (its id: the fingerprint the code is made from).
    pub device: String,
    pub genesis: String,
    share_ref: Weak<Share>,
}

impl Scope {
    /// What became of the session `giver` gave under this scope: its share acts on it and tells the giver. In a thread of its
    /// own (the giver may be slow to answer, and nothing here waits for it).
    pub(super) fn settled(self, giver: Giver, outcome: Outcome) {
        let Some(share) = self.share_ref.upgrade() else { return };
        share.settled_here(&giver, &outcome);
        orbiters_core::threads::start("vrchat-result", move || share.tell_giver(&giver, outcome)); // i18n: not shown (a thread's name)
    }

    pub(super) fn key(&self) -> StoreKey {
        StoreKey { account: self.account.clone(), device: self.device.clone(), genesis: self.genesis.clone() }
    }
}

/// The ONE place this stream compares who an action is for with who is current: the sign-in epoch, the switches, and either
/// the very share it was captured from (not retired, same generation, its actor current, still the registered one), or —
/// for a scope with no share — no share of that sign-in registered and the devices file still of that key and log. Called
/// inside the effect's critical section.
pub(super) fn still_current(ctl: &Shared, scope: &Scope) -> bool {
    if ctl.identity_epoch() != scope.epoch || !switched(ctl) {
        return false;
    }
    match scope.share_ref.upgrade() {
        Some(share) => {
            !share.retired.load(Ordering::SeqCst)
                && share.ctx.env == scope.env
                && share.ctx.member == scope.member
                && share.share_generation() == scope.share
                && ctl.devices_current(scope.actor, &share.fence, scope.epoch)
                && ctl.devices_share().is_some_and(|s| Arc::ptr_eq(&s, &share))
        }
        None => {
            scope.share == 0
                && ctl.devices_share().is_none_or(|s| s.epoch != scope.epoch)
                && ctl.devices_vrchat_scope().ok().flatten().is_some_and(|(account, device, genesis)| account == scope.account && device == scope.device && genesis == scope.genesis)
        }
    }
}

// ---- Consent: one state machine (round 5) ----------------------------------------------------------------------------------

#[path = "vrchat_consent.rs"]
mod consent;
pub(super) use consent::*;

/// Share generations, unique in the process: a new one whenever a share is made, the capability is asked again, the
/// account's actor changes or a removal is learned (round 5). What started under one never completes under another.
static GENERATIONS: AtomicU64 = AtomicU64::new(0);

fn next_generation() -> u64 {
    GENERATIONS.fetch_add(1, Ordering::SeqCst) + 1
}

/// How long the background waits between tries of a revocation not kept yet.
const KEEP_AGAIN: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 2_000 });

// ---- The lease ----------------------------------------------------------------------------------------------------------------

/// What this device does about the event lease of one VRChat account this turn, from the foundation's view of it
/// (`orbiters_sync::lease`, DESIGN-V2 A37: one compare-and-set on the version read, a claim only over a free lease, a renewal
/// and a goodbye only of one's own).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum LeaseStep {
    /// This device holds it: renew it when its life runs low.
    Hold { renew: bool },
    /// This device holds it but another device signed in to that account runs VRChat: it gives it up for that one.
    Yield,
    /// Nobody holds it (or a device that is no member any more): claim it (the foundation refuses while it lives).
    Claim,
    /// A member device holds it: follow it.
    Follow(DeviceId),
    /// Nobody holds it, and this device just gave it up for a device that runs VRChat: that one's chance first.
    Wait,
}

/// Round 5 (blocker 7): who runs VRChat, and when this device last gave the lease up for that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Preference {
    /// Another member device signed in to that account says it runs VRChat, in a record written recently by the SERVER's
    /// clock (a sleeping PC's record goes stale by itself).
    pub candidate: bool,
    /// This device gave the lease up within [`YIELD_EVERY`]: it does not give it up again yet...
    pub yielded_lately: bool,
    /// ...and within [`CANDIDATE_WAIT`] of that it does not take it back while the candidate is fresh (its chance to take it).
    pub holding_back: bool,
    /// This device's own VRChat feed has been down [`FEED_DOWN`] while it holds the events (round 6).
    pub feed_down: bool,
}

/// `left_ms`: what is left of the lease's life by the server's clock as estimated here.
pub(super) fn lease_step(view: &lease::LeaseView, left_ms: u64, vrchat_here: bool, preference: Preference, roster: &BTreeSet<DeviceId>) -> LeaseStep {
    match view.holder {
        Some(_) if view.mine && preference.feed_down => LeaseStep::Yield,
        Some(_) if view.mine && !vrchat_here && preference.candidate && !preference.yielded_lately => LeaseStep::Yield,
        Some(_) if view.mine => LeaseStep::Hold { renew: left_ms < LEASE_RENEW_LEFT },
        Some(holder) if roster.contains(&holder) => LeaseStep::Follow(holder),
        None if preference.holding_back && preference.candidate => LeaseStep::Wait,
        None if preference.feed_down => LeaseStep::Wait,
        _ => LeaseStep::Claim,
    }
}

/// A "VRChat runs here" record counts while written this recently by the server's clock.
const RUNNING_FRESH_MS: u64 = if cfg!(test) { 20_000 } else { 3 * 60 * 1000 };
/// A host gives the lease up at most once in this long.
const YIELD_EVERY: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 * 60 });
/// After giving it up, the candidate's chance to take it before this device takes it back.
const CANDIDATE_WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 2 * 60 });

fn lease_source(user: &str) -> String {
    format!("vrchat:{user}")
}

// ---- Events -----------------------------------------------------------------------------------------------------------------

pub(super) fn notification_id(message: &str) -> Option<String> {
    let v: Value = serde_json::from_str(message).ok()?;
    let kind = v["type"].as_str()?;
    if !kind.starts_with("notification") && !kind.contains("invite") {
        return None;
    }
    let content = match &v["content"] {
        Value::String(s) => serde_json::from_str::<Value>(s).ok()?,
        c => c.clone(),
    };
    let id = content["id"].as_str().or_else(|| content["notificationId"].as_str())?;
    Some(format!("{kind}:{id}"))
}

/// Ids seen, bounded, the oldest forgotten first.
#[derive(Default)]
pub(super) struct Notified {
    order: VecDeque<String>,
    set: HashSet<String>,
}

impl Notified {
    pub(super) fn contains(&self, id: &str) -> bool {
        self.set.contains(id)
    }

    pub(super) fn first(&mut self, id: String) -> bool {
        if self.set.contains(&id) {
            return false;
        }
        if self.order.len() >= NOTIFIED_MOST {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
        self.set.insert(id.clone());
        self.order.push_back(id);
        true
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.order.len()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Position {
    pub term: u64,
    pub delivery: u64,
    pub seq: u64,
}

/// What a follower does with a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Batch {
    /// Applied; the list read again first when `resync` (a new term or subscription, a gap, or the host says so).
    Apply { resync: bool },
    /// A batch already applied (sent again because its acknowledgement was lost): not applied again, acknowledged again.
    Stale,
}

pub(super) fn batch(at: Option<Position>, term: u64, delivery: u64, seq: u64, resync: bool) -> (Batch, Position) {
    match at {
        Some(p) if p.term == term && p.delivery == delivery && seq <= p.seq => (Batch::Stale, p),
        Some(p) if p.term == term && p.delivery == delivery => (Batch::Apply { resync: resync || seq != p.seq + 1 }, Position { term, delivery, seq }),
        _ => (Batch::Apply { resync: true }, Position { term, delivery, seq }),
    }
}

/// Why [`batch`] has the list read again, for the log.
fn reread(at: Option<Position>, events: &Events) -> &'static str {
    match at {
        None => "the first ones since this device began to listen", // i18n: not shown (the log)
        Some(p) if p.term != events.term => "the event host began anew", // i18n: not shown (the log)
        Some(p) if p.delivery != events.delivery => "a new subscription, the one before had lapsed there", // i18n: not shown (the log)
        Some(p) if events.seq != p.seq + 1 => "a gap in what came", // i18n: not shown (the log)
        Some(_) => "the event host says that it missed or dropped some", // i18n: not shown (the log)
    }
}

/// A follower, as its host's queue keeps it: its own items, and the one batch in flight, whose identity (term, delivery,
/// sequence) and content are fixed once made and sent again as they are until that very batch is acknowledged (round 5).
#[derive(Clone, Debug)]
pub(super) struct Follower {
    renewed: Instant,
    evidence: u64,
    /// It has no sign-in of its own (batch 1239): it goes by who it is and whether it may be served, asked at each delivery.
    through: bool,
    /// This subscription's delivery epoch: random, new for every new subscription.
    pub(super) delivery: u64,
    seq: u64,
    items: VecDeque<Forward>,
    inflight: Option<(Events, u64)>,
    /// When the last batch (or heartbeat) for it was made.
    sent_at: Instant,
    /// Losses (an overflow, a message too large) counted, and the ones an acknowledged batch covered.
    pub(super) lost: u64,
    covered: u64,
}

impl Follower {
    pub(super) fn new(now: Instant, evidence: u64) -> Self {
        // A new follower reads its list once (what it missed before following).
        Follower { renewed: now, evidence, through: false, delivery: random_u64(), seq: 0, items: VecDeque::new(), inflight: None, sent_at: now, lost: 1, covered: 0 }
    }

    pub(super) fn owes(&self) -> bool {
        self.lost > self.covered
    }

    pub(super) fn push(&mut self, item: Forward) {
        if self.items.len() >= FORWARD_MOST {
            self.items.pop_front();
            self.lost += 1;
        }
        self.items.push_back(item);
    }

    /// The batch to send: the one in flight, again, unchanged; else a new one from this follower's items (none: nothing).
    pub(super) fn next_batch(&mut self, user: &str, term: u64, feed_down: bool) -> Option<Events> {
        if let Some((events, _)) = &self.inflight {
            return Some(events.clone());
        }
        let (m, up, dropped) = take_batch(&mut self.items);
        if dropped {
            self.lost += 1;
            orbiters_core::log_info!("VRChat events: a message too large for your devices was left out; they read their list again"); // i18n: not shown (the log)
        }
        // Nothing to say and no heartbeat due: nothing.
        if m.is_empty() && up.is_none() && !self.owes() && !feed_down && self.sent_at.elapsed() < HEARTBEAT {
            return None;
        }
        self.sent_at = Instant::now();
        let events = Events { v: 1, user: user.to_string(), term, delivery: self.delivery, seq: self.seq + 1, m, up, resync: self.owes(), feed_down };
        self.inflight = Some((events.clone(), self.lost));
        Some(events)
    }

    /// An acknowledgement: clears only the batch it names (and the losses that batch carried).
    pub(super) fn acknowledged(&mut self, delivery: u64, seq: u64) -> bool {
        match &self.inflight {
            Some((events, lost_at)) if events.delivery == delivery && events.seq == seq => {
                self.seq = seq;
                self.covered = self.covered.max(*lost_at);
                self.inflight = None;
                true
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Forward {
    Message(String),
    Up(bool),
}

/// The host's followers for one (VRChat account, host session): made with the role, dropped with it, never reused.
pub(super) struct HostQueue {
    pub user: String,
    pub term: u64,
    inner: Mutex<QueueInner>,
    cv: Condvar,
}

#[derive(Default)]
struct QueueInner {
    followers: BTreeMap<DeviceId, Follower>,
    closed: bool,
    kick: bool,
}

impl HostQueue {
    pub(super) fn new(user: &str, term: u64) -> Arc<HostQueue> {
        Arc::new(HostQueue { user: user.to_string(), term, inner: Mutex::new(QueueInner::default()), cv: Condvar::new() })
    }

    /// A message of this queue's account, to every follower's own items (each bounded, its overflow counted): nothing once
    /// the queue was closed.
    pub(super) fn push(&self, item: Forward) {
        let mut q = self.inner.locked();
        if q.closed || q.followers.is_empty() {
            return;
        }
        q.followers.values_mut().for_each(|f| f.push(item.clone()));
        drop(q);
        self.cv.notify_all();
    }

    pub(super) fn close(&self) {
        let mut q = self.inner.locked();
        q.closed = true;
        q.followers.clear();
        drop(q);
        self.cv.notify_all();
    }

    #[cfg(test)]
    pub(super) fn followers(&self) -> usize {
        self.inner.locked().followers.len()
    }

    #[cfg(test)]
    pub(super) fn items(&self) -> usize {
        self.inner.locked().followers.values().map(|f| f.items.len()).max().unwrap_or(0)
    }

    #[cfg(test)]
    pub(super) fn follower_evidence(&self, device: &DeviceId) -> Option<u64> {
        self.inner.locked().followers.get(device).map(|f| f.evidence)
    }

    #[cfg(test)]
    pub(super) fn add_for_tests(&self, device: DeviceId) {
        self.inner.locked().followers.insert(device, Follower::new(Instant::now(), 1));
    }
}

pub(super) fn take_batch(items: &mut VecDeque<Forward>) -> (Vec<String>, Option<bool>, bool) {
    let (mut m, mut up, mut dropped, mut size) = (Vec::new(), None, false, 256usize);
    while let Some(front) = items.front() {
        match front {
            Forward::Message(text) => {
                let len = serde_json::to_string(text).map_or(usize::MAX, |s| s.len() + 1);
                if len > EVENT_MOST - 256 {
                    items.pop_front();
                    dropped = true;
                    continue;
                }
                if size + len > EVENT_MOST {
                    break;
                }
                size += len;
                if let Some(Forward::Message(text)) = items.pop_front() {
                    m.push(text);
                }
            }
            Forward::Up(_) => {
                if let Some(Forward::Up(u)) = items.pop_front() {
                    up = Some(u);
                }
            }
        }
    }
    (m, up, dropped)
}

// ---- One account's share ---------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Peer {
    pub name: String,
    pub platform: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Role {
    #[default]
    Alone,
    Host { user: String, term: u64 },
    Follow { host: DeviceId, user: String },
}

/// What the asker waits for: its request, from whom, bound to the identity, session version and intake it started from.
#[derive(Clone, Debug)]
struct Pending {
    request: String,
    last: Option<String>,
    epoch: u64,
    version: u64,
    /// Who this question is for (captured when it was asked): what it brings is kept only while it is still current.
    scope: Scope,
    asked: BTreeSet<DeviceId>,
    at: Instant,
}

pub(super) struct Share {
    ctl: Weak<Controller>,
    generation: u64,
    fence: Arc<AtomicBool>,
    epoch: u64,
    pub(super) me: DeviceId,
    /// This device's key (to open what is sealed to it).
    device_key: orbiters_sync::keys::DeviceKey,
    /// Another copy of this device's key writes (DESIGN-V2 A33, "another copy of this computer"): nothing given or taken.
    cloned: AtomicBool,
    /// The other member devices signed in to a VRChat account that say they run VRChat (by account).
    running: Mutex<BTreeMap<DeviceId, String>>,
    ctx: Ctx,
    /// The store's key (account, this device's key, the log).
    pub(super) key: StoreKey,
    /// What the others may use, and every decision about it: one machine, one lock. A give's last check and its hand-off to
    /// the transport happen holding it, and every invalidation and revocation takes it.
    pub(super) machine: Mutex<Machine>,
    /// The share generation now ([`next_generation`]).
    share_generation: AtomicU64,
    /// Orbiters said yes to the capability, and nothing has put that in doubt since.
    capable: AtomicBool,
    /// Retired (replaced or ended): set in the machine's lock with the machine's own (round 6, blocker B).
    retired: AtomicBool,
    /// Devices this PC itself is removing (set before the server is asked, kept), and "this PC leaves or starts over": no
    /// hand-off to them, whatever the roster says while it lags (round 6, blocker A).
    removed: Mutex<BTreeSet<DeviceId>>,
    fenced: AtomicBool,
    /// When the last batch or heartbeat of the host this device follows arrived (this device's own clock), and since when the
    /// host said its VRChat feed is down.
    heard: Mutex<Option<Instant>>,
    /// Since when this device's own VRChat feed is known down while it holds the events (none: not known down).
    feed_down: Mutex<Option<Instant>>,
    /// The delivery epoch of this device's subscription (the host's yes said it).
    delivery: Mutex<Option<u64>>,
    /// A host this device stopped following (silent, or its feed down), and when: not followed again for a while.
    abandoned: Mutex<Option<(DeviceId, Instant)>>,
    weak_self: Mutex<Weak<Share>>,
    keeping: AtomicBool,
    pub(super) roster: Mutex<BTreeMap<DeviceId, Peer>>,
    /// The roster was read once: the link answers a moment before, and whoever is not on it then is not known, not a stranger.
    listed: AtomicBool,
    /// When the last successful read of the log BEGAN (the observation's own time), and a waiter for the next one.
    verified: Mutex<Option<Instant>>,
    verified_cv: Condvar,
    /// How fresh that read must still be when a hand-off is made: [`ROSTER_FRESH`] (a test gives its own).
    pub(super) roster_fresh: Mutex<Duration>,
    link: Mutex<Weak<Background>>,
    /// Where a picture sent through another computer is lent from ([`through`]).
    pub(in crate::controller) lent: Mutex<Option<Arc<crate::device_link::Lent>>>,
    status: Mutex<Option<tokio::sync::watch::Receiver<LinkStatus>>>,
    relays_off: AtomicBool,
    pub(super) role: Mutex<Role>,
    host_queue: Mutex<Option<Arc<HostQueue>>>,
    /// Each follower's next own turn by family (a reported wait lengthens only its own).
    turns: Mutex<HashMap<(DeviceId, &'static str), Instant>>,
    host_up: AtomicBool,
    follow_stop: Mutex<Option<(Arc<AtomicBool>, String)>>,
    /// Until when this device counts its subscription as holding (its own clock, from the host's last yes).
    follow_until: Mutex<Option<Instant>>,
    /// When this device last gave the event lease up for a device running VRChat.
    pub(super) yielded: Mutex<Option<Instant>>,
    position: Mutex<Option<Position>>,
    notified: Mutex<Notified>,
    ask_after: Mutex<Option<Instant>>,
    asking: AtomicBool,
    shown: AtomicBool,
    pending: Mutex<Option<Pending>>,
    line: AtomicU64,
    pub(super) others: Mutex<BTreeMap<DeviceId, (bool, Option<String>, u64)>>,
    /// The others' evidence: (signed in, account, session version, the item's server counter, written at by the server's clock).
    evidence: Mutex<BTreeMap<DeviceId, (bool, Option<String>, u64, u64, u64)>>,
    wrote_state: Mutex<Option<u64>>,
    server_now: Mutex<(u64, Instant)>,
    wake: Box<dyn Fn() + Send + Sync>,
    told: Mutex<BTreeSet<String>>,
    looked: Mutex<Option<(u64, Instant)>>,
    gave: Mutex<HashMap<DeviceId, Instant>>,
    /// The request each device was last given a session for, until it says what became of it.
    given_for: Mutex<HashMap<DeviceId, String>>,
    /// What this device's own last request came to ([`Share::settled_here`]), for the round that waits for it.
    settled: Mutex<Option<(String, bool)>>,
    settled_cv: Condvar,
    /// Rounds in a row that brought nothing for a passing reason.
    missed: AtomicU64,
    /// VRChat through one another (batch 1239, [`through`]): what is asked of this computer, and this one's own looks for a
    /// computer to go through.
    desk: Arc<orbiters_core::vrchat_api::through::desk::Desk>,
    /// How often the person changed what a device may do here, by its id; of every one of them, by none.
    permits: Mutex<BTreeMap<String, u64>>,
    looks: Mutex<through::Looks>,
    /// Who used this device's VRChat, and when last.
    used_by: Mutex<BTreeMap<DeviceId, Instant>>,
    /// What was done at VRChat for them: shown on My devices.
    deeds: Arc<Mutex<deeds::Deeds>>,
}

impl Share {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(ctl: &Shared, account: &str, generation: u64, fence: Arc<AtomicBool>, epoch: u64, me: DeviceId, secret: zeroize::Zeroizing<[u8; 32]>, ctx: Ctx, genesis: Option<[u8; 32]>, wake: Box<dyn Fn() + Send + Sync>, deeds: Arc<Mutex<deeds::Deeds>>) -> Arc<Share> {
        let key = StoreKey::of(account, &me, genesis);
        // The machine starts by reading the marks of a revocation not kept, then the store (round 5).
        let machine = Machine::start(key.clone());
        // Each action another device asks for is done once, a restart of this app in between included.
        // (Not "through.bin", which 0.3.18-nightly.17 wrote in another form.)
        use orbiters_core::vrchat_api::through::{desk::Desk, Ledger};
        let desk = if cfg!(test) { Desk::new(Ledger::open(None)) } else { Desk::of(mark_dirs(&key)[0].join("acts.bin"), orbiters_core::paths::local_data_root().join("vrchat-devices").join(deeds::LOCK)) };
        let share = Arc::new(Share {
            ctl: Arc::downgrade(ctl),
            generation,
            fence,
            epoch,
            me,
            device_key: orbiters_sync::keys::DeviceKey::from_bytes(&secret),
            cloned: AtomicBool::new(false),
            running: Mutex::new(BTreeMap::new()),
            ctx,
            key,
            machine: Mutex::new(machine),
            share_generation: AtomicU64::new(next_generation()),
            capable: AtomicBool::new(false),
            retired: AtomicBool::new(false),
            removed: Mutex::new(BTreeSet::new()),
            fenced: AtomicBool::new(false),
            heard: Mutex::new(None),
            feed_down: Mutex::new(None),
            delivery: Mutex::new(None),
            abandoned: Mutex::new(None),
            weak_self: Mutex::new(Weak::new()),
            keeping: AtomicBool::new(false),
            roster: Mutex::new(BTreeMap::new()),
            listed: AtomicBool::new(false),
            verified: Mutex::new(None),
            verified_cv: Condvar::new(),
            roster_fresh: Mutex::new(ROSTER_FRESH),
            link: Mutex::new(Weak::new()),
            lent: Mutex::default(),
            status: Mutex::new(None),
            relays_off: AtomicBool::new(false),
            role: Mutex::new(Role::Alone),
            host_queue: Mutex::new(None),
            turns: Mutex::new(HashMap::new()),
            host_up: AtomicBool::new(false),
            follow_stop: Mutex::new(None),
            follow_until: Mutex::new(None),
            yielded: Mutex::new(None),
            position: Mutex::new(None),
            notified: Mutex::new(Notified::default()),
            ask_after: Mutex::new(None),
            asking: AtomicBool::new(false),
            shown: AtomicBool::new(false),
            pending: Mutex::new(None),
            line: AtomicU64::new(0),
            others: Mutex::new(BTreeMap::new()),
            evidence: Mutex::new(BTreeMap::new()),
            wrote_state: Mutex::new(None),
            server_now: Mutex::new((0, Instant::now())),
            wake,
            told: Mutex::new(BTreeSet::new()),
            looked: Mutex::new(None),
            gave: Mutex::new(HashMap::new()),
            given_for: Mutex::new(HashMap::new()),
            settled: Mutex::new(None),
            settled_cv: Condvar::new(),
            missed: AtomicU64::new(0),
            desk,
            // (No count of an earlier share is one of this one's.)
            permits: Mutex::new(BTreeMap::from([(String::new(), next_generation() << 32)])),
            looks: Default::default(),
            used_by: Default::default(),
            deeds,
        });
        *share.weak_self.locked() = Arc::downgrade(&share);
        share
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn attach(&self, link: Weak<Background>, status: tokio::sync::watch::Receiver<LinkStatus>, relays_off: bool, lent: Arc<crate::device_link::Lent>) {
        if let Some(running) = link.upgrade() {
            let (share, mut moved) = (self.weak_self.locked().clone(), status.clone());
            running.spawn(async move {
                loop {
                    let now = moved.borrow_and_update().clone();
                    let Some(share) = share.upgrade() else { return };
                    share.paths_moved(&now);
                    drop(share);
                    if moved.changed().await.is_err() {
                        return;
                    }
                }
            });
        }
        *self.link.locked() = link;
        *self.lent.locked() = Some(lent);
        *self.status.locked() = Some(status);
        self.relays_off.store(relays_off, Ordering::SeqCst);
    }

    pub(super) fn handlers(self: &Arc<Self>) -> orbiters_link::Handlers {
        let (ask, nudge, give, result, host, slot, desk) = (self.clone(), self.clone(), self.clone(), self.clone(), self.clone(), self.clone(), self.clone());
        let handlers = orbiters_link::Handlers::new()
            .on_request(wire::SESSION_ASK, move |from, body| {
                let share = ask.clone();
                async move {
                    let answer = tokio::task::spawn_blocking(move || share.answer_ask(&from, &body)).await.unwrap_or(Answer::Off);
                    serde_json::to_vec(&answer).map(Into::into).map_err(|_| "unanswerable".to_string()) // i18n: not shown (between devices)
                }
            })
            .on_event(wire::SESSION_ASK, move |from, _| {
                let share = nudge.clone();
                async move {
                    if share.on().is_some() && share.known(&from).is_some() {
                        share.looks_again_at(&from);
                        share.nudged();
                    }
                }
            })
            .on_request(wire::SESSION_GIVE, move |from, body| {
                let share = give.clone();
                async move {
                    let _ = tokio::task::spawn_blocking(move || share.given(&from, &body)).await;
                    Ok(OK.to_vec().into())
                }
            })
            .on_request(wire::SESSION_RESULT, move |from, body| {
                let share = result.clone();
                async move {
                    let heard = tokio::task::spawn_blocking(move || share.resulted(&from, &body)).await.unwrap_or(false);
                    Ok(if heard { OK } else { NO }.to_vec().into())
                }
            })
            .on_request(wire::HOST_EVENTS, move |from, body| {
                let share = host.clone();
                async move {
                    let reply = tokio::task::spawn_blocking(move || share.host_request(&from, &body)).await.unwrap_or_else(|_| NO.to_vec());
                    Ok(reply.into())
                }
            })
            .on_request(wire::RATE_SLOT, move |from, body| {
                let share = slot.clone();
                async move { Ok(share.slot(&from, &body).into()) }
            });
        #[cfg(test)]
        if self.ctl().is_some_and(|c| c.devices.locked().before_through) {
            return handlers;
        }
        handlers.on_request(wire::VRCHAT_THROUGH, move |from, body| {
            let share = desk.clone();
            async move { Ok(share.through_request(from, body.to_vec()).await.into()) }
        })
    }

    fn ctl(&self) -> Option<Shared> {
        self.ctl.upgrade()
    }

    fn on(&self) -> Option<Shared> {
        let ctl = self.ctl()?;
        (switched(&ctl) && !self.cloned.load(Ordering::SeqCst) && ctl.devices_current(self.generation, &self.fence, self.epoch)).then_some(ctl)
    }

    fn known(&self, from: &orbiters_link::DeviceId) -> Option<DeviceId> {
        let id = sync_id(from);
        self.roster.locked().contains_key(&id).then_some(id)
    }

    fn name_of(&self, id: &DeviceId) -> String {
        self.roster.locked().get(id).map(|p| p.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| code_of(id))
    }

    fn direct(&self, peer: &DeviceId) -> bool {
        let Some(id) = link_id(peer) else { return false };
        self.status.locked().as_ref().is_some_and(|s| matches!(s.borrow().peers.get(&id), Some(PeerPath::Direct { .. })))
    }

    /// Whether `peer`'s code is another member device's too (this one's included).
    pub(super) fn conflict(&self, peer: &DeviceId) -> bool {
        let mut all: Vec<DeviceId> = self.roster.locked().keys().copied().collect();
        all.push(self.me);
        colliding(&all).contains(peer)
    }

    /// The capability is being asked again, or in doubt (every such moment: reconnect, the hourly ask, a refusal's recheck,
    /// the supervisor's own ask, Retry and Rename): in the machine's lock, what was verified before counts for nothing and a
    /// new share generation begins. The generation it returns is the one a yes must name to reopen (round 6, blocker D).
    pub(super) fn deauthorize(&self) -> u64 {
        let _m = self.machine.locked();
        self.capable.store(false, Ordering::SeqCst);
        *self.verified.locked() = None;
        let generation = next_generation();
        self.share_generation.store(generation, Ordering::SeqCst);
        generation
    }

    /// The share has no clearance (an ask elsewhere put it in doubt) and is not retired: its actor asks again.
    pub(super) fn needs_capability(&self) -> bool {
        !self.capable.load(Ordering::SeqCst) && !self.retired.load(Ordering::SeqCst)
    }

    /// Tests: the launcher's pipeline this device follows with ends (as a wake or a source restart does), not yet replaced.
    #[cfg(test)]
    pub(super) fn stop_token_for_tests(&self) {
        if let Some((stop, _)) = self.follow_stop.locked().clone() {
            stop.store(true, Ordering::SeqCst);
        }
    }

    /// Orbiters answered yes to the ask that began generation `asked`: reopened only if nothing changed since.
    pub(super) fn capable_now(&self, asked: u64) {
        let _m = self.machine.locked();
        if self.share_generation() == asked {
            self.capable.store(true, Ordering::SeqCst);
        }
    }

    /// The scope of what happens now in this share: captured where the person pressed or a request arrived (never later).
    pub(super) fn scope_now(self: &Arc<Self>) -> Scope {
        Scope { env: self.ctx.env.clone(), member: self.ctx.member, account: self.key.account.clone(), epoch: self.epoch, actor: self.generation, share: self.share_generation(), device: self.key.device.clone(), genesis: self.key.genesis.clone(), share_ref: Arc::downgrade(self) }
    }

    /// Retired for good, in the machine's lock, BEFORE the share leaves the registry (replaced or ended, a failed start
    /// included): whatever still holds it decides, gives and takes nothing more (round 6, blocker B).
    pub(super) fn retire(&self) {
        let mut machine = self.machine.locked();
        machine.retire();
        self.retired.store(true, Ordering::SeqCst);
        self.capable.store(false, Ordering::SeqCst);
        self.share_generation.store(next_generation(), Ordering::SeqCst);
    }

    /// The person changed what `device` (none: every one) may do here: what it asked before is not done any more.
    fn permits_anew(&self, device: Option<&str>) {
        *self.permits.locked().entry(device.unwrap_or_default().to_string()).or_default() += 1;
    }

    /// This PC removes `device`: from now (before the server is asked), nothing is handed to it (round 6, blocker A).
    pub(super) fn removing(&self, device: &str) {
        let _m = self.machine.locked();
        if let Ok(id) = device.parse::<DeviceId>() {
            self.removed.locked().insert(id);
            self.permits_anew(Some(device));
            self.desk.let_go(|d| d != device);
        }
    }

    /// This PC leaves or starts over: nothing is handed to anyone any more from this share.
    pub(super) fn fence_all(&self) {
        let _m = self.machine.locked();
        self.fenced.store(true, Ordering::SeqCst);
        self.permits_anew(None);
    }

    /// A new share generation, taken in the machine's lock: a give or a taking in progress under the old one never completes.
    pub(super) fn invalidate(&self) {
        let _m = self.machine.locked();
        self.share_generation.store(next_generation(), Ordering::SeqCst);
    }

    pub(super) fn share_generation(&self) -> u64 {
        self.share_generation.load(Ordering::SeqCst)
    }

    /// A roster read from Orbiters that BEGAN after `since`: asked for, waited for at most [`FRESH_WAIT`] (unknown is false).
    fn verified_since(&self, since: Instant) -> bool {
        let verified = self.verified.locked();
        if verified.is_some_and(|t| t >= since) {
            return true;
        }
        (self.wake)();
        let (verified, _) = self.verified_cv.wait_timeout_while_locked(verified, FRESH_WAIT, |v| !v.is_some_and(|t| t >= since));
        verified.is_some_and(|t| t >= since)
    }

    /// Whatever is being given or taken stops: a new generation, taken in the machine's lock (so after any hand-off in progress
    /// and before any later check).
    pub(super) fn cancel_transfers(&self) {
        self.invalidate();
    }

    /// The answer to a question (on a blocking thread of the link's runtime): never the session. When it is to be given, a
    /// thread of its own validates it and gives it from the section.
    fn answer_ask(self: &Arc<Self>, from: &orbiters_link::DeviceId, body: &[u8]) -> Answer {
        let asked_at = Instant::now();
        let Some(ctl) = self.on() else { return Answer::Off };
        let Some(asker) = self.known(from) else { return Answer::Off };
        if !self.relays_off.load(Ordering::SeqCst) || !self.direct(&asker) {
            return Answer::Off;
        }
        let Ok(ask) = serde_json::from_slice::<Ask>(body) else { return Answer::Off };
        if ask.v != 1 || ask.request.len() != 32 || !ask.request.bytes().all(|b| b.is_ascii_hexdigit()) || ask.last.as_ref().is_some_and(|u| u.len() > 64) {
            return Answer::Off;
        }
        let Some(user) = ctl.vrchat_signed_in_now() else { return Answer::NoSession };
        if ask.last.as_ref().is_some_and(|last| *last != user) {
            return Answer::OtherAccount;
        }
        if self.gave.locked().get(&asker).is_some_and(|t| t.elapsed() < GIVE_EVERY) {
            return Answer::Off;
        }
        let login = ctl.view().vrchat_login.clone();
        let user_name = login.user.as_ref().filter(|u| u.id == user).map(|u| u.display_name.clone()).unwrap_or_default();
        let device = asker.to_string();
        let scope = self.scope_now();
        let decision = if self.manual_policy(&ctl) {
            self.machine.locked().decide(&device, &ask.request, &user, &user_name, &code_of(&asker), ctl.vrchat_borrowed_now(), self.conflict(&asker), Instant::now())
        } else {
            // Never provide an unspecified account, an imported session from
            // another app, or access for an ambiguous device.
            if ask.last.as_deref() != Some(&user) || ctl.vrchat_borrowed_now() || self.conflict(&asker) {
                return Answer::No;
            }
            self.machine.locked().member_grant(&device, &user)
        };
        match decision {
            Decision::Always | Decision::Once => {}
            Decision::Refuse => return Answer::No,
            Decision::AskThePerson => {
                (self.wake)();
                return Answer::Asked;
            }
        }
        self.gave.locked().insert(asker, Instant::now());
        let share = self.clone();
        let spawned = std::thread::Builder::new().name("vrchat-give".into()).spawn(move || share.give(asker, ask, user, decision, scope, asked_at));
        if spawned.is_err() {
            return Answer::Off;
        }
        Answer::Coming
    }

    /// Validates the session (one look per session version and minute), waits for a roster read begun after the question, then
    /// in the section: everything again, and the hand-off to the transport.
    fn give(&self, asker: DeviceId, ask: Ask, user: String, decision: Decision, scope: Scope, asked_at: Instant) {
        let Some(ctl) = self.ctl() else { return };
        let Some(session) = ctl.vrchat_session() else { return };
        let version = ctl.vrchat_session_version();
        let look = !self.looked.locked().is_some_and(|(v, t)| v == version && t.elapsed() < LOOK_REUSE);
        let handed = session.client.locked().hand_out(look);
        let Ok((handed, vrchat)) = handed else { return };
        if look {
            *self.looked.locked() = Some((version, Instant::now()));
        }
        if vrchat.id != user {
            return;
        }
        // A roster read from Orbiters that began after the question arrived and after the look (S01): a removal committed on
        // another device before then is seen; one committed after that read is ordered after this release.
        let checked_from = Instant::now().max(asked_at);
        if !self.verified_since(checked_from) {
            return;
        }
        let device = asker.to_string();
        let Some(to) = link_id(&asker) else { return };
        // Tests: whatever can happen after the look and the roster read, before the step.
        #[cfg(test)]
        {
            let hook = BEFORE_STEP.lock().unwrap().get(&self.me).cloned();
            if let Some(hook) = hook {
                hook();
            }
        }
        // One step: every input checked in the machine's lock, with the state just read back from the store, and the hand-off
        // to the transport made before it is let go. Anything changed since the give started: nothing leaves.
        let mut machine = self.machine.locked();
        // Round 6, root cause B: the scope still current; the capability known yes and not being asked again; the roster read
        // begun after the look and still fresh NOW; the recipient not being removed by this PC.
        let still = still_current(&ctl, &scope)
            && self.capable.load(Ordering::SeqCst)
            && self.verified.locked().is_some_and(|t| t >= checked_from && t.elapsed() < *self.roster_fresh.locked())
            && !self.fenced.load(Ordering::SeqCst)
            && !self.removed.locked().contains(&asker)
            && self.roster.locked().contains_key(&asker)
            && self.direct(&asker)
            && self.relays_off.load(Ordering::SeqCst)
            && machine.still(&device, &user, &ask.request, decision)
            && ctl.vrchat_signed_in_now().as_deref() == Some(user.as_str())
            && ctl.vrchat_session_version() == version;
        if !still {
            return;
        }
        // A This time is consumed (written, read back) before anything leaves.
        if decision == Decision::Once && !machine.consume(&device, &user, &ask.request) {
            return;
        }
        #[cfg(test)]
        if let Some(hook) = GIVE_HOOK.lock().unwrap().clone() {
            hook(&self.me);
        }
        let plain = zeroize::Zeroizing::new(handed.to_bytes());
        drop(handed);
        let Ok(sealed) = keys::seal_payload(&asker, SEAL_DOMAIN, &binding(&self.ctx, &self.me, &asker, &ask.request), &plain) else { return };
        let body = serde_json::to_vec(&Give { v: 1, request: ask.request.clone(), user: user.clone(), sealed: b64(&sealed) }).unwrap_or_default();
        drop(sealed);
        let Some(link) = self.link.locked().upgrade() else { return };
        #[cfg(test)]
        SENT.lock().unwrap().push((self.me, scope.share));
        self.given_for.locked().insert(asker, ask.request.clone());
        // A request on a direct path only (the link binds it to that path before its first byte); its reply a small ack.
        let sent = link.try_block_on(|l| async move { tokio::time::timeout(Duration::from_secs(5), l.call(to, wire::SESSION_GIVE, &body)).await });
        drop(link);
        drop(machine);
        if matches!(sent, Ok(Ok(Ok(_)))) {
            orbiters_core::log_info!("VRChat: this device's sign-in was handed to another of your devices, which looks whether VRChat takes it there"); // i18n: not shown (the log)
            ctl.vrchat_shared_now();
        }
    }

    /// The session given by a device this one asked, for its pending request: opened and taken through the sign-in's own
    /// path, bound to the identity, session version and intake the question started from.
    fn given(&self, from: &orbiters_link::DeviceId, body: &[u8]) {
        let Some(ctl) = self.on() else { return };
        let Some(giver) = self.known(from) else { return };
        let Ok(give) = serde_json::from_slice::<Give>(body) else { return };
        let Some(pending) = self.pending.locked().clone() else { return };
        if give.v != 1 || give.request != pending.request || !pending.asked.contains(&giver) || pending.at.elapsed() > PROMPT_LIFE {
            return;
        }
        if pending.last.as_ref().is_some_and(|l| *l != give.user) || !still_current(&ctl, &pending.scope) {
            return;
        }
        let Some(plain) = unb64(&give.sealed).and_then(|s| keys::open_payload(&self.device_key, SEAL_DOMAIN, &binding(&self.ctx, &giver, &self.me, &pending.request), &s).ok()) else { return };
        let Some(handed) = Handed::from_bytes(&plain) else { return };
        drop(plain);
        *self.pending.locked() = None;
        let from = Giver { device: giver, request: pending.request };
        orbiters_core::threads::start("vrchat-handed", move || {
            let scope = pending.scope.clone();
            if !ctl.vrchat_command_handed(handed, give.user, pending.version, pending.scope, from.clone()) {
                // Not even begun: a sign-in under way here, or who is signed in to Orbiters changed.
                let not = NotTaken { error: orbiters_core::vrchat_api::Error::Disabled, look: orbiters_core::vrchat_api::Look { at: "before", status: None, second_step: false } }; // i18n: not shown (the log)
                scope.settled(from, Outcome::of(Some(&not)));
            }
        });
    }

    /// What became of the session `giver` gave this device: kept for the next question, and the round waiting for it told.
    fn settled_here(&self, giver: &Giver, outcome: &Outcome) {
        if let Some(ctl) = self.ctl() {
            let session = self.session_of(&giver.device);
            let mut rt = ctl.devices.locked();
            let state = rt.hand_overs.0.entry((self.key.account.clone(), giver.device)).or_default();
            state.here = outcome.why().map(|why| NotHere { why, times: state.here.map_or(0, |h| h.times).saturating_add(1), session, at: Instant::now() });
        }
        *self.settled.locked() = Some((giver.request.clone(), outcome.taken));
        self.settled_cv.notify_all();
        (self.wake)();
    }

    /// The other device's VRChat session as it last published it: its version there, and since when it is signed in.
    fn session_of(&self, device: &DeviceId) -> Option<(u64, u64)> {
        let version = self.evidence.locked().get(device).map(|e| e.2)?;
        let since = self.others.locked().get(device).map(|o| o.2)?;
        Some((version, since))
    }

    /// Whether `device`'s session is worth asking for now: not one VRChat refused here, until that device has another.
    fn worth_asking(&self, ctl: &Shared, device: &DeviceId) -> bool {
        let Some(not) = ctl.devices.locked().hand_overs.0.get(&(self.key.account.clone(), *device)).and_then(|s| s.here) else { return true };
        not.why == crate::devices::NotTaken::Passing || not.at.elapsed() >= REFUSED_AGAIN || self.session_of(device).is_some_and(|now| Some(now) != not.session)
    }

    /// The person asks again for a sign-in that was refused here.
    pub(super) fn try_again(&self) {
        if let Some(ctl) = self.ctl() {
            ctl.devices.locked().hand_overs.0.iter_mut().filter(|((account, _), _)| *account == self.key.account).for_each(|(_, s)| s.here = None);
        }
        self.missed.store(0, Ordering::SeqCst);
        *self.ask_after.locked() = None;
        self.shown.store(false, Ordering::SeqCst);
        (self.wake)();
    }

    fn tell_giver(&self, giver: &Giver, mut outcome: Outcome) {
        outcome.request = giver.request.clone();
        let Ok(body) = serde_json::to_vec(&outcome) else { return };
        // Twice at most, the same words: it changes nothing there but what is said.
        for _ in 0..2 {
            if self.call(&giver.device, wire::SESSION_RESULT, &body, ASK_WAIT).is_some() {
                return;
            }
        }
    }

    /// The device this one gave its session to says what became of it. Only said and shown: this device's own session is not
    /// looked at, doubted or changed for it (batch 1239: what VRChat refuses there may be fine here).
    fn resulted(&self, from: &orbiters_link::DeviceId, body: &[u8]) -> bool {
        let Some(ctl) = self.on() else { return false };
        let Some(device) = self.known(from) else { return false };
        let Ok(outcome) = serde_json::from_slice::<Outcome>(body) else { return false };
        {
            let mut given = self.given_for.locked();
            if outcome.v != 1 || given.get(&device).is_none_or(|r| *r != outcome.request) {
                return false;
            }
            given.remove(&device);
        }
        if outcome.taken {
            orbiters_core::log_info!("VRChat: the other device is signed in with this device's sign-in"); // i18n: not shown (the log)
        } else {
            orbiters_core::log_warn!("VRChat: the other device could not take this device's sign-in ({class}, at {at}, HTTP {status}, second step asked: {second}); this device's own stays as it is", class = known_word(&outcome.class), at = known_word(&outcome.at), status = outcome.status.unwrap_or(0), second = outcome.second_step); // i18n: not shown (the log)
        }
        ctl.devices.locked().hand_overs.0.entry((self.key.account.clone(), device)).or_default().there = outcome.why();
        (self.wake)();
        true
    }

    /// The commit of a session taken from another device: `install` (the cookie replaced and saved) runs only if this very
    /// share is still in the generation the question started under and still takes, inside the machine's lock that every
    /// invalidation takes (round 5, blocker 3). Whether it ran and succeeded.
    pub(super) fn commit_taking(&self, scope: &Scope, install: &mut dyn FnMut() -> bool) -> bool {
        let Some(ctl) = self.ctl() else { return false };
        let machine = self.machine.locked();
        if !still_current(&ctl, scope) || !machine.takes_now() {
            return false;
        }
        install()
    }

    fn host_request(&self, from: &orbiters_link::DeviceId, body: &[u8]) -> Vec<u8> {
        let Ok(v) = serde_json::from_slice::<Value>(body) else { return NO.to_vec() };
        if v.get("follow").is_some() {
            self.subscribe(from, &v)
        } else {
            match serde_json::from_value::<Events>(v) {
                Ok(events) => match self.received(from, &events) {
                    Some((delivery, seq)) => json!({ "ok": true, "delivery": delivery, "ack": seq }).to_string().into_bytes(),
                    None => NO.to_vec(),
                },
                _ => NO.to_vec(),
            }
        }
    }

    /// `device`'s evidence for `user`: its own item, signed in to that account, written within [`EVIDENCE_FRESH_MS`] by the
    /// server's clock (as this device estimates it); its server counter.
    fn evidence_of(&self, device: &DeviceId, user: &str) -> Option<u64> {
        let (server_then, at) = *self.server_now.locked();
        let server_now = server_then + at.elapsed().as_millis() as u64;
        let (signed_in, account, _version, counter, written) = self.evidence.locked().get(device).cloned()?;
        (signed_in && account.as_deref() == Some(user) && server_now.saturating_sub(written) < EVIDENCE_FRESH_MS).then_some(counter)
    }

    /// A device asks to follow this one's events for `user` with its evidence (`{"follow": user, "evidence": counter}`): yes
    /// while this device hosts that account and the evidence is fresh, the one held, and newer than its last renewal's.
    fn subscribe(&self, from: &orbiters_link::DeviceId, asked: &Value) -> Vec<u8> {
        if self.on().is_none() {
            return NO.to_vec();
        }
        #[cfg(test)]
        if REFUSE_FOLLOW.lock().unwrap().contains(&self.me) {
            return NO.to_vec();
        }
        let Some(device) = self.known(from) else { return NO.to_vec() };
        let user = asked["follow"].as_str().unwrap_or_default().to_string();
        let presented = asked["evidence"].as_u64().unwrap_or(0);
        let through = asked["through"] == true;
        let Some(queue) = self.host_queue.locked().clone().filter(|q| q.user == user) else { return NO.to_vec() };
        let counter = if through {
            self.keep_fresh(FOLLOW_LIFE);
            if !self.serves(&device) {
                return NO.to_vec();
            }
            self.used_now(device);
            0
        } else {
            let Some(counter) = self.evidence_of(&device, &user) else {
                (self.wake)();
                return NO.to_vec();
            };
            if presented != counter {
                (self.wake)();
                return NO.to_vec();
            }
            counter
        };
        let now = Instant::now();
        let delivery = {
            let mut q = queue.inner.locked();
            if q.closed {
                return NO.to_vec();
            }
            // A subscription that lapsed here is a new one: a new delivery epoch (the follower reads its list again).
            let lapsed = q.followers.get(&device).is_some_and(|f| now.duration_since(f.renewed) >= FOLLOW_LIFE || f.through != through);
            if lapsed {
                q.followers.remove(&device);
            }
            match q.followers.get_mut(&device) {
                Some(f) if through || counter > f.evidence => {
                    f.renewed = now;
                    f.evidence = counter;
                    f.delivery
                }
                Some(_) => return NO.to_vec(),
                None => {
                    let f = Follower { through, ..Follower::new(now, counter) };
                    let delivery = f.delivery;
                    q.followers.insert(device, f);
                    q.kick = true;
                    delivery
                }
            }
        };
        queue.cv.notify_all();
        let up = self.host_up.load(Ordering::SeqCst);
        json!({ "ok": true, "up": up, "delivery": delivery }).to_string().into_bytes()
    }

    /// A batch from the host this device follows: stale batches ignored; a new term, a gap or the host's word reads the list
    /// again from VRChat itself; notifications once each by VRChat's id.
    /// The acknowledgement names that very batch (its delivery epoch and sequence): an applied batch sent again (its
    /// acknowledgement was lost) is acknowledged again without being applied twice.
    fn received(&self, from: &orbiters_link::DeviceId, events: &Events) -> Option<(u64, u64)> {
        let ctl = self.on()?;
        let device = self.known(from)?;
        let following = matches!(&*self.role.locked(), Role::Follow { host, user } if *host == device && *user == events.user);
        let stop = self.follow_stop.locked().clone().filter(|(_, user)| *user == events.user).map(|(s, _)| s);
        let (true, Some(stop)) = (following, stop) else { return None };
        // Only the stream this device subscribed to (the delivery its host's yes named): a retired one's batches are not
        // taken (round 6).
        if *self.delivery.locked() != Some(events.delivery) {
            return None;
        }
        let ack = Some((events.delivery, events.seq));
        // One batch at a time; its position is taken only once the launcher accepted all of it (round 6: acknowledged after
        // the batch was applied, never on receipt; refused by a launcher whose pipeline changed: not acknowledged, sent again).
        let mut p = self.position.locked();
        let (what, next) = batch(*p, events.term, events.delivery, events.seq, events.resync);
        #[cfg(test)]
        let lose = LOSE_ACK.lock().unwrap().remove(&self.me);
        let Batch::Apply { resync } = what else {
            *self.heard.locked() = Some(Instant::now());
            return ack;
        };
        for message in events.m.iter().take(1024) {
            let id = notification_id(message);
            if id.as_ref().is_some_and(|id| self.notified.locked().contains(id)) {
                continue;
            }
            if !ctl.launcher_message_of(&stop, message) {
                return None;
            }
            if let Some(id) = id {
                self.notified.locked().first(id);
            }
        }
        if let Some(up) = events.up {
            if !ctl.launcher_pipeline_says(&stop, up) {
                return None;
            }
        }
        if resync {
            orbiters_core::log_info!("VRChat events: messages from the event host may be missing ({why}); the list is read again from VRChat", why = orbiters_core::app_log::Word(reread(*p, events))); // i18n: not shown (the log)
            if !ctl.launcher_resync_from_host(&stop) {
                return None;
            }
        }
        *p = Some(next);
        drop(p);
        *self.heard.locked() = Some(Instant::now());
        // The host's own VRChat feed is down: this device reads VRChat itself again (the host gives the lease up).
        // (One with no sign-in has none to read with: it stays, and is told when the feed is back.)
        if events.feed_down && !self.borrows() {
            self.abandon(device, &ctl, "its host's VRChat feed is down"); // i18n: not shown (the log)
        }
        // Tests: the acknowledgement of a batch applied here lost on its way back.
        #[cfg(test)]
        if lose {
            return None;
        }
        ack
    }

    /// This device stops following `host` and reads VRChat itself again (its list read again from VRChat: nothing stays
    /// missing), and does not follow that host again for a while.
    fn abandon(self: &Self, host: DeviceId, ctl: &Shared, why: &'static str) {
        orbiters_core::log_info!("VRChat events: following ended ({why}); this device reads VRChat itself again", why = orbiters_core::app_log::Word(why)); // i18n: not shown (the log)
        *self.abandoned.locked() = Some((host, Instant::now()));
        if let Some(me) = self.weak_self.locked().upgrade() {
            me.set_role(ctl, Role::Alone);
            me.look_through();
        }
    }

    /// This device's own VRChat feed has been down long enough while it holds the events.
    fn feed_is_down(&self) -> bool {
        self.feed_down.locked().is_some_and(|t| t.elapsed() >= FEED_DOWN)
    }

    /// A follower asks a turn (`{"f": family}`) or reports a wait (`{"wait": ms}`). A reported wait lengthens only that
    /// device's own next turns; the host's own calls are never held by it.
    fn slot(&self, from: &orbiters_link::DeviceId, body: &[u8]) -> Vec<u8> {
        let refused = br#"{"w":null}"#.to_vec();
        if self.on().is_none() {
            return refused;
        }
        let Some(queue) = self.host_queue.locked().clone() else { return refused };
        let Some(device) = self.known(from) else { return refused };
        let now = Instant::now();
        let participants = {
            let mut q = queue.inner.locked();
            q.followers.retain(|_, f| now.duration_since(f.renewed) < FOLLOW_LIFE);
            if !q.followers.contains_key(&device) {
                return refused;
            }
            q.followers.len() as u64 + 1
        };
        let Ok(asked) = serde_json::from_slice::<Value>(body) else { return refused };
        if let Some(wait) = asked["wait"].as_u64() {
            let until = now + Duration::from_millis(wait).min(PEER_WAIT_MOST);
            let mut turns = self.turns.locked();
            for family in FAMILY_NAMES {
                let t = turns.entry((device, family)).or_insert(now);
                *t = (*t).max(until);
            }
            return br#"{"w":0}"#.to_vec();
        }
        let family = orbiters_core::vrchat_api::family_of(asked["f"].as_str().unwrap_or("other"));
        let share_every = Duration::from_secs(participants);
        let mut turns = self.turns.locked();
        let next = turns.get(&(device, family)).copied().unwrap_or(now);
        let wait = if next > now { next - now } else { orbiters_core::vrchat_api::host_turn(family) };
        if wait.is_zero() {
            turns.insert((device, family), now + share_every);
        }
        format!(r#"{{"w":{}}}"#, wait.as_millis().min(u64::MAX as u128)).into_bytes()
    }

    /// The host's pipeline said something for `user`: into the queue of that account's host session, if this device hosts it.
    pub(super) fn forward(&self, user: &str, item: Forward) {
        if let Some(q) = self.host_queue.locked().clone().filter(|q| q.user == user) {
            q.push(item);
        }
    }

    /// The sender of one host queue: batches acknowledged by each follower whose evidence still holds; ends with the queue.
    fn start_forwarding(self: &Arc<Self>, queue: Arc<HostQueue>) {
        let share = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("vrchat-host-events".into()).spawn(move || loop {
            let work: Vec<(DeviceId, bool, Events)> = {
                let q = queue.inner.locked();
                let idle = |q: &QueueInner| !q.closed && !q.kick && q.followers.values().all(|f| f.items.is_empty() && f.inflight.is_none() && !f.owes() && f.sent_at.elapsed() < HEARTBEAT);
                let (mut q, _) = queue.cv.wait_timeout_while_locked(q, Duration::from_millis(500), |q| idle(q));
                if q.closed {
                    return;
                }
                q.kick = false;
                let now = Instant::now();
                q.followers.retain(|_, f| now.duration_since(f.renewed) < FOLLOW_LIFE);
                let (user, term) = (queue.user.clone(), queue.term);
                let feed_down = share.upgrade().is_some_and(|s| s.feed_is_down());
                #[cfg(test)]
                if share.upgrade().is_some_and(|s| HOST_MUTE.lock().unwrap().contains(&s.me)) {
                    continue;
                }
                q.followers.iter_mut().filter_map(|(d, f)| f.next_batch(&user, term, feed_down).map(|e| (*d, f.through, e))).collect()
            };
            let Some(share) = share.upgrade() else { return };
            let mut missed = false;
            for (device, through, mut events) in work {
                if !matches!(&*share.role.locked(), Role::Host { user, term } if *user == queue.user && *term == queue.term) {
                    return;
                }
                // The follower's evidence still holds at delivery (S10): else it is dropped, nothing sent.
                let holds = if through { share.serves(&device) } else { share.evidence_of(&device, &queue.user).is_some() };
                if !holds {
                    queue.inner.locked().followers.remove(&device);
                    continue;
                }
                if through {
                    share.keep_fresh(FOLLOW_LIFE);
                    // By the rules of an answer: nothing private of the account and nothing of the session goes with an event
                    // either. Without a client to know the session by, none goes: the same batch again shortly.
                    let Some((client, _)) = share.ctl().and_then(|c| c.vrchat_granted()) else {
                        missed = true;
                        continue;
                    };
                    events.m = orbiters_core::vrchat_api::through::events_for_another(&client, &queue.user, std::mem::take(&mut events.m));
                }
                let Ok(body) = serde_json::to_vec(&events) else { continue };
                let ack = match share.call(&device, wire::HOST_EVENTS, &body, Duration::from_secs(5)) {
                    Some(Reply::Ok(b)) => serde_json::from_slice::<Value>(&b).ok().filter(|v| v["ok"] == true).and_then(|v| Some((v["delivery"].as_u64()?, v["ack"].as_u64()?))),
                    _ => None,
                };
                let mut q = queue.inner.locked();
                let cleared = match (q.followers.get_mut(&device), ack) {
                    (Some(f), Some((delivery, seq))) => f.acknowledged(delivery, seq),
                    _ => false,
                };
                missed |= !cleared;
            }
            // Not acknowledged: the same batch again shortly (never a busy loop).
            if missed {
                std::thread::sleep(Duration::from_millis(200));
            }
        });
    }

    fn call(&self, peer: &DeviceId, kind: orbiters_link::Kind, body: &[u8], wait: Duration) -> Option<Reply> {
        let to = link_id(peer)?;
        let link = self.link.locked().upgrade()?;
        let reply = link.try_block_on(|l| async move { tokio::time::timeout(wait, l.call(to, kind, body)).await });
        drop(link);
        reply.ok()?.ok()?.ok()
    }
}

fn unreadable_text() -> String {
    tr("N4N0 can't read or keep what your devices may use of your VRChat sign-in, so nothing is given or taken. It tries again by itself; Reset starts it again.").to_string()
}

const OK: &[u8] = br#"{"ok":true}"#;
const NO: &[u8] = br#"{"ok":false}"#;
const FAMILY_NAMES: [&str; 16] = ["auth", "avatars", "favorites", "files", "friends", "group-writes", "groups", "images", "instances", "inventory", "invites", "notifications", "uploads", "users", "worlds", "other"];

fn vrchat_running(ctl: &Shared) -> bool {
    ctl.view().vrchat.running
}

fn switched(ctl: &Shared) -> bool {
    switched_ctl(ctl)
}

fn switched_ctl(ctl: &Controller) -> bool {
    let view = ctl.view();
    view.settings.devices.sync && view.devices.offered != Some(false)
}

impl Drop for Share {
    fn drop(&mut self) {
        // Ending with a revocation not kept: one last try; else it is said, and the mark makes the next start ask again.
        let mut machine = self.machine.locked();
        if machine.pending() && !machine.step(|_| {}) {
            orbiters_core::log_warn!("VRChat: a revocation was not kept when the devices' share ended; the next start takes every Always back"); // i18n: not shown (the log)
        }
        drop(machine);
        if let Some(q) = self.host_queue.locked().take() {
            q.close();
        }
        let role = std::mem::take(&mut *self.role.locked());
        if role == Role::Alone {
            return;
        }
        if !cfg!(test) && matches!(role, Role::Follow { .. }) {
            orbiters_core::vrchat_api::set_shared_pace(None);
        }
        if let Some(ctl) = self.ctl.upgrade() {
            ctl.launcher_events_moved();
        }
    }
}

/// Tests: hosts that refuse every subscription; followers whose next acknowledgement is lost.
#[cfg(test)]
pub(super) static REFUSE_FOLLOW: Mutex<BTreeSet<DeviceId>> = Mutex::new(BTreeSet::new());
#[cfg(test)]
pub(super) static LOSE_ACK: Mutex<BTreeSet<DeviceId>> = Mutex::new(BTreeSet::new());
/// Tests: run at the start of an answer's effect (after its press was captured).
#[cfg(test)]
pub(super) static ANSWER_HOOK: Mutex<Option<Arc<dyn Fn(&Shared) + Send + Sync>>> = Mutex::new(None);

/// Tests: hosts that send their followers nothing (no batch, no heartbeat).
#[cfg(test)]
pub(super) static HOST_MUTE: Mutex<BTreeSet<DeviceId>> = Mutex::new(BTreeSet::new());

/// Tests: every hand-off made (the giver, the share generation it started in).
#[cfg(test)]
pub(super) static SENT: Mutex<Vec<(DeviceId, u64)>> = Mutex::new(Vec::new());

/// Tests: run in a give after its look and roster read, before its step (nothing locked).
#[cfg(test)]
pub(super) static BEFORE_STEP: Mutex<BTreeMap<DeviceId, Arc<dyn Fn() + Send + Sync>>> = Mutex::new(BTreeMap::new());

/// Tests: run inside the giving section, after the last check and before the hand-off to the transport.
#[cfg(test)]
pub(super) static GIVE_HOOK: Mutex<Option<Arc<dyn Fn(&DeviceId) + Send + Sync>>> = Mutex::new(None);

#[cfg(test)]
pub(super) fn test_pace(share: &Arc<Share>, host: DeviceId, user: &str) -> impl orbiters_core::vrchat_api::SharedPace {
    HostPace { share: Arc::downgrade(share), host, user: user.to_string(), quiet_until: Mutex::new(None) }
}

struct HostPace {
    share: Weak<Share>,
    host: DeviceId,
    user: String,
    quiet_until: Mutex<Option<Instant>>,
}

impl orbiters_core::vrchat_api::SharedPace for HostPace {
    fn ask(&self, user: &str, family: &'static str) -> Option<Duration> {
        if user != self.user || self.quiet_until.locked().is_some_and(|t| Instant::now() < t) {
            return None;
        }
        let share = self.share.upgrade()?;
        let body = json!({ "f": family }).to_string();
        let answer = share.call(&self.host, wire::RATE_SLOT, body.as_bytes(), SLOT_WAIT).and_then(|r| match r {
            Reply::Ok(b) => serde_json::from_slice::<Value>(&b).ok()?["w"].as_u64(),
            _ => None,
        });
        if answer.is_none() {
            *self.quiet_until.locked() = Some(Instant::now() + HOST_QUIET);
        }
        answer.map(Duration::from_millis)
    }

    fn told_to_wait(&self, wait: Duration) {
        if let Some(share) = self.share.upgrade() {
            let body = json!({ "wait": wait.as_millis() as u64 }).to_string();
            let _ = share.call(&self.host, wire::RATE_SLOT, body.as_bytes(), SLOT_WAIT);
        }
    }
}

// ---- The actor's turn -----------------------------------------------------------------------------------------------------

pub(super) struct TurnOf<'a> {
    pub engine: &'a mut Engine,
    pub server: &'a mut dyn orbiters_sync::server::Server,
    pub now: u64,
    pub link_runs: bool,
    /// When the actor's last successful read of the log BEGAN.
    pub verified: Option<Instant>,
    pub roster: BTreeMap<DeviceId, Peer>,
}

impl Share {
    pub(super) fn turn(self: &Arc<Self>, t: TurnOf<'_>) {
        let Some(ctl) = self.ctl() else { return };
        if !ctl.devices_current(self.generation, &self.fence, self.epoch) {
            self.invalidate();
            return;
        }
        *self.server_now.locked() = (t.engine.time(t.now), Instant::now());
        // Another copy of this computer writes (A33): nothing given or taken while that shows; what was under way is cut.
        let cloned = t.engine.cloned();
        if cloned && !self.cloned.swap(true, Ordering::SeqCst) {
            self.invalidate();
        } else if !cloned {
            self.cloned.store(false, Ordering::SeqCst);
        }
        // The roster and its verification change in the section: a give checks one state or the next, never half of each.
        // The roster and its verification change in the machine's lock: a give checks one state or the next, never half of
        // each. A removal learned: a new generation, and its states become tombstones.
        let gone = {
            let mut machine = self.machine.locked();
            let mut roster = self.roster.locked();
            let departed: Vec<String> = roster.keys().filter(|d| !t.roster.contains_key(d)).map(|d| d.to_string()).collect();
            *roster = t.roster.clone();
            self.listed.store(true, Ordering::SeqCst);
            drop(roster);
            *self.verified.locked() = t.verified;
            if !departed.is_empty() {
                self.share_generation.store(next_generation(), Ordering::SeqCst);
                machine.departed(&departed);
                departed.iter().for_each(|d| self.permits_anew(Some(d)));
                let member = |d: &DeviceId| t.roster.contains_key(d);
                self.used_by.locked().retain(|d, _| member(d));
            }
            // Revocations waiting are tried again each turn (and in the background); a machine holding nothing recovers.
            if machine.pending() {
                machine.step(|_| {});
            } else if machine.kept().is_none() {
                machine.recover();
            } else {
                // A write of this key with no machine (a sign-out's refusal while no share ran) is taken in (round 6).
                machine.refresh();
            }
            if machine.pending() {
                drop(machine);
                self.keep_in_background();
            }
            departed
        };
        self.verified_cv.notify_all();
        // Outside the machine's lock: these write to the disk, and a question of another device waits for that lock.
        gone.iter().for_each(|d| self.desk.forget(d));
        self.desk.sweep();
        self.desk.let_go(|d| d.parse().is_ok_and(|d| self.serves(&d)));
        let user = ctl.vrchat_signed_in_now();
        let on = switched(&ctl);
        if !on {
            self.invalidate();
        }
        self.read_states(t.engine);
        {
            let account = ctl.vrchat_through_held().map(|(_, user, _)| user).or_else(|| self.others.locked().values().find(|(on, _, _)| *on).and_then(|(_, u, _)| u.clone()));
            let mut looks = self.looks.locked();
            looks.ready = true;
            looks.holder = account.and_then(|u| lease::observe(t.engine, LEASE_KIND, &lease_source(&u), t.now).holder);
        }
        let version = ctl.vrchat_session_version();
        if on {
            // While VRChat runs here the record is written again on time: its freshness is what the others go by.
            let running = vrchat_running(&ctl);
            self.publish_state(t.engine, user.as_deref(), version, running, t.now, running);
        }
        let vrchat_here = vrchat_running(&ctl);
        let role = match (&user, on && !cloned && t.link_runs && t.engine.ready()) {
            (Some(user), true) => self.lease_turn(t.engine, t.server, user, vrchat_here, version, t.now),
            _ => {
                // The goodbye: written by the foundation only while the lease is still this device's.
                if let Role::Host { user, .. } = self.role.locked().clone() {
                    let _ = lease::release(t.engine, t.server, LEASE_KIND, &lease_source(&user), LEASE_TTL_MS, t.now);
                }
                // With no sign-in of its own it follows by its own looks ([`through`]).
                if user.is_none() && on && t.link_runs && self.borrows() { self.role.locked().clone() } else { Role::Alone }
            }
        };
        self.set_role(&ctl, role);
        if on && t.link_runs && user.is_none() {
            self.maybe_ask(&ctl, t.engine);
        } else if user.is_some() {
            *self.ask_after.locked() = None;
            *self.pending.locked() = None;
            self.missed.store(0, Ordering::SeqCst);
            // Signed in here by whatever way: what was refused before is over.
            ctl.devices.locked().hand_overs.0.iter_mut().filter(|((account, _), _)| *account == self.key.account).for_each(|(_, s)| s.here = None);
            self.shown.store(false, Ordering::SeqCst);
        }
        if t.link_runs || !on {
            self.look_through();
        }
    }

    /// The person's Reset of a store that could not be read: every state gone, this device takes nothing until a sign-in here.
    pub(super) fn reset_store(&self, scope: &Scope) {
        let Some(ctl) = self.ctl() else { return };
        let mut machine = self.machine.locked();
        if !still_current(&ctl, scope) {
            return;
        }
        self.share_generation.store(next_generation(), Ordering::SeqCst);
        machine.reset();
        self.permits_anew(None);
    }

    /// This device's `vrcstate`: when what it says changed, when its evidence is due again while it wants to follow, or before
    /// its life runs low. Its session version and a nonce make each one new.
    fn publish_state(&self, engine: &mut Engine, user: Option<&str>, version: u64, vrchat_here: bool, now: u64, evidence: bool) {
        if !engine.ready() {
            return;
        }
        let me = self.me.to_string();
        let signed_in = user.is_some();
        // Its N4N0 answers for others ([`through`]): told without a way to it (one that does not say so may all the same).
        #[cfg(not(test))]
        let through = true;
        #[cfg(test)]
        let through = self.ctl().is_some_and(|c| !c.devices.locked().before_through);
        let t = engine.time(now);
        let held = engine.st.slots.iter().find(|(k, s)| k.starts_with("vrcstate/") && s.record.as_ref().is_some_and(|r| r.source == me) && s.writer == Some(self.me)).map(|(_, s)| (s.record.clone(), s.expires_at));
        let same = held.as_ref().and_then(|(r, _)| r.as_ref()).is_some_and(|r| r.body["in"].as_bool() == Some(signed_in) && r.body["user"].as_str() == user && r.body["version"].as_u64() == Some(version) && r.body["vrchat"].as_bool().unwrap_or(false) == vrchat_here && r.body["through"].as_bool().unwrap_or(false) == through);
        let written = held.as_ref().map(|(_, exp)| exp.saturating_sub(STATE_TTL_MS));
        let due = evidence && self.wrote_state.locked().is_none_or(|w| t.saturating_sub(w) >= EVIDENCE_EVERY_MS) && written.is_none_or(|w| t.saturating_sub(w) >= EVIDENCE_EVERY_MS);
        let old = written.is_some_and(|w| t.saturating_sub(w) > STATE_TTL_MS / 4);
        let waiting = engine.st.outbox.iter().any(|p| p.kind == STATE_KIND && p.source == me);
        if waiting || (same && !due && !old) {
            return;
        }
        let since = if same { held.and_then(|(r, _)| r?.body["since"].as_u64()).unwrap_or(t) } else { t };
        let mut body = json!({ "in": signed_in, "user": user, "since": since, "version": version, "vrchat": vrchat_here, "r": Engine::op_id() });
        // Never "false": what does not say it is not known ([`Self::read_states`]).
        if through {
            body["through"] = json!(true);
        }
        if engine.write(&Engine::op_id(), STATE_KIND, &me, body, false, STATE_TTL_MS, now).is_ok() {
            *self.wrote_state.locked() = Some(t);
        }
    }

    fn read_states(&self, engine: &Engine) {
        let t = engine.time(super::unix_ms());
        let mut others = BTreeMap::new();
        let mut evidence = BTreeMap::new();
        let mut running = BTreeMap::new();
        let mut newer = Vec::new();
        for (k, s) in &engine.st.slots {
            if !k.starts_with("vrcstate/") || s.expires_at <= t {
                continue;
            }
            let (Some(r), Some(writer)) = (s.record.as_ref(), s.writer) else { continue };
            if writer.to_string() != r.source || writer == self.me || r.deleted {
                continue;
            }
            if r.body["through"].as_bool() == Some(true) {
                newer.push(writer);
            }
            let (signed_in, user) = (r.body["in"].as_bool().unwrap_or(false), r.body["user"].as_str().map(str::to_string));
            let written = s.expires_at.saturating_sub(STATE_TTL_MS);
            if let (true, Some(u), Some(true), true) = (signed_in, &user, r.body["vrchat"].as_bool(), t.saturating_sub(written) < RUNNING_FRESH_MS) {
                running.insert(writer, u.clone());
            }
            others.insert(writer, (signed_in, user.clone(), r.body["since"].as_u64().unwrap_or(0)));
            evidence.insert(writer, (signed_in, user, r.body["version"].as_u64().unwrap_or(0), s.counter, s.expires_at.saturating_sub(STATE_TTL_MS)));
        }
        self.looks.locked().are_newer(&newer);
        *self.others.locked() = others;
        *self.evidence.locked() = evidence;
        *self.running.locked() = running;
    }

    fn own_evidence(engine: &Engine, me: &DeviceId) -> Option<u64> {
        let me_s = me.to_string();
        engine.st.slots.iter().find(|(k, s)| k.starts_with("vrcstate/") && s.writer == Some(*me) && s.record.as_ref().is_some_and(|r| r.source == me_s)).map(|(_, s)| s.counter)
    }

    /// One turn of the event lease for `user`, through the foundation's conditional lease: host only while the lease is this
    /// device's (`Done` and `mine`), follow only a member device that holds it, and nothing else ("not the holder") on any
    /// error, conflict or refusal. Two devices never both act as host once they have read the same lease (S14).
    #[allow(clippy::too_many_arguments)]
    fn lease_turn(self: &Arc<Self>, engine: &mut Engine, server: &mut dyn orbiters_sync::server::Server, user: &str, vrchat_here: bool, version: u64, now: u64) -> Role {
        let roster: BTreeSet<DeviceId> = self.roster.locked().keys().copied().collect();
        let source = lease_source(user);
        let view = lease::observe(engine, LEASE_KIND, &source, now);
        let left = view.expires_at.saturating_sub(engine.time(now));
        let yielded = *self.yielded.locked();
        let preference = Preference {
            candidate: self.running.locked().iter().any(|(d, u)| u == user && roster.contains(d) && self.direct(d)),
            yielded_lately: yielded.is_some_and(|t| t.elapsed() < YIELD_EVERY),
            holding_back: yielded.is_some_and(|t| t.elapsed() < CANDIDATE_WAIT),
            feed_down: self.feed_is_down(),
        };
        let current = self.role.locked().clone();
        let hosting = |role: &Role| match role {
            Role::Host { user: u, term } if u == user => Role::Host { user: user.to_string(), term: *term },
            _ => Role::Host { user: user.to_string(), term: random_u64() },
        };
        match lease_step(&view, left, vrchat_here, preference, &roster) {
            LeaseStep::Hold { renew: false } => hosting(&current),
            LeaseStep::Hold { renew: true } => match lease::renew(engine, server, LEASE_KIND, &source, LEASE_TTL_MS, now) {
                Ok(lease::Outcome::Done(v)) if v.mine => hosting(&current),
                // Another device holds it now: stop at once. A conflict: read again next turn.
                Ok(lease::Outcome::Held(v)) => match v.holder.filter(|h| roster.contains(h) && *h != self.me) {
                    Some(h) => self.follow_turn(engine, server, user, h, version, now, &current),
                    None => Role::Alone,
                },
                _ => Role::Alone,
            },
            LeaseStep::Yield => {
                if matches!(lease::release(engine, server, LEASE_KIND, &source, LEASE_TTL_MS, now), Ok(lease::Outcome::Done(_))) {
                    orbiters_core::log_info!("VRChat events: the event lease given up for the device running VRChat"); // i18n: not shown (the log)
                    *self.yielded.locked() = Some(Instant::now());
                }
                Role::Alone
            }
            LeaseStep::Wait => Role::Alone,
            LeaseStep::Claim => match lease::claim(engine, server, LEASE_KIND, &source, LEASE_TTL_MS, now) {
                Ok(lease::Outcome::Done(v)) if v.mine => hosting(&current),
                Ok(lease::Outcome::Held(v)) => match v.holder.filter(|h| roster.contains(h) && *h != self.me) {
                    Some(h) => self.follow_turn(engine, server, user, h, version, now, &current),
                    None => Role::Alone,
                },
                _ => Role::Alone,
            },
            LeaseStep::Follow(host) => self.follow_turn(engine, server, user, host, version, now, &current),
        }
    }

    /// Following `host` for `user`: new evidence for this renewal (single-use), written, sent, presented once the host has read
    /// it.
    #[allow(clippy::too_many_arguments)]
    fn follow_turn(self: &Arc<Self>, engine: &mut Engine, server: &mut dyn orbiters_sync::server::Server, user: &str, host: DeviceId, version: u64, now: u64, current: &Role) -> Role {
        if !self.direct(&host) {
            return Role::Alone;
        }
        if self.abandoned.locked().is_some_and(|(h, t)| h == host && t.elapsed() < HOST_SILENT) {
            return Role::Alone;
        }
        let vrchat_here = self.ctl().is_some_and(|c| vrchat_running(&c));
        self.publish_state(engine, Some(user), version, vrchat_here, now, true);
        let _ = engine.flush(server, now);
        let _ = engine.sync(server, now);
        let Some(evidence) = Self::own_evidence(engine, &self.me) else { return self.follow_lapsed(current, &host) };
        let body = json!({ "follow": user, "evidence": evidence }).to_string();
        let said = match self.call(&host, wire::HOST_EVENTS, body.as_bytes(), Duration::from_secs(3)) {
            Some(Reply::Ok(b)) => serde_json::from_slice::<Value>(&b).ok(),
            _ => None,
        };
        match said {
            Some(v) if v["ok"] == true => {
                *self.follow_until.locked() = Some(Instant::now() + FOLLOW_LIFE.saturating_sub(FOLLOW_MARGIN));
                // The stream this device takes is the one this yes named (round 6: a retired delivery's batches are not taken).
                *self.delivery.locked() = v["delivery"].as_u64();
                if let (Some(up), Some((stop, _))) = (v["up"].as_bool(), self.follow_stop.locked().clone()) {
                    if let Some(ctl) = self.ctl() {
                        ctl.launcher_pipeline_says(&stop, up);
                    }
                }
                Role::Follow { host, user: user.to_string() }
            }
            // Not renewed: what holds stays only while the last yes lasts by this device's own count; past it, this device's
            // own pipeline at once (round 5, blocker 6).
            _ => self.follow_lapsed(current, &host),
        }
    }

    /// Following without a renewal: kept while the last yes lasts (counted here, ahead of the host), else this device reads
    /// VRChat itself again: its list is read again from VRChat, so nothing is lost.
    fn follow_lapsed(&self, current: &Role, host: &DeviceId) -> Role {
        let kept = current_or_alone(current, host);
        if kept != Role::Alone && self.follow_until.locked().is_some_and(|t| Instant::now() < t) {
            return kept;
        }
        if kept != Role::Alone {
            orbiters_core::log_info!("VRChat events: following lapsed; this device reads VRChat itself again (its list read again: nothing lost)"); // i18n: not shown (the log)
        }
        *self.follow_until.locked() = None;
        Role::Alone
    }

    /// The role changes: the old queue is closed and dropped (its followers with it) before anything else.
    pub(super) fn set_role(self: &Arc<Self>, ctl: &Shared, role: Role) {
        let before = self.role.locked().clone();
        if before == role {
            return;
        }
        if let Some(old) = self.host_queue.locked().take() {
            old.close();
        }
        self.turns.locked().clear();
        *self.position.locked() = None;
        *self.role.locked() = role.clone();
        orbiters_core::log_info!("VRChat events: {what}", what = orbiters_core::app_log::Word(match &role { // i18n: not shown (the log)
            Role::Alone => "this device's own pipeline",          // i18n: not shown (the log)
            Role::Host { .. } => "this device holds them for your devices", // i18n: not shown (the log)
            Role::Follow { .. } => "from another of your devices",    // i18n: not shown (the log)
        }));
        if let Role::Host { user, term } = &role {
            let queue = HostQueue::new(user, *term);
            *self.host_queue.locked() = Some(queue.clone());
            self.start_forwarding(queue);
        }
        if !cfg!(test) {
            let pace: Option<Arc<dyn orbiters_core::vrchat_api::SharedPace>> = match &role {
                Role::Follow { host, user } => Some(Arc::new(HostPace { share: Arc::downgrade(self), host: *host, user: user.clone(), quiet_until: Mutex::new(None) })),
                _ => None,
            };
            orbiters_core::vrchat_api::set_shared_pace(pace);
        }
        if !matches!(role, Role::Follow { .. }) {
            *self.follow_stop.locked() = None;
        }
        // Following: the host is heard from at least every heartbeat; silent longer, this device reads VRChat itself again —
        // counted on this device's own clock, watched by a thread of its own (not the actor's turns) (round 6).
        if let Role::Follow { host, user } = &role {
            *self.heard.locked() = Some(Instant::now());
            let (share, host, user) = (Arc::downgrade(self), *host, user.clone());
            let _ = std::thread::Builder::new().name("vrchat-follow-watch".into()).spawn(move || loop {
                std::thread::sleep(Duration::from_millis(250));
                let Some(share) = share.upgrade() else { return };
                if !matches!(&*share.role.locked(), Role::Follow { host: h, user: u } if *h == host && *u == user) {
                    return;
                }
                if share.heard.locked().is_none_or(|t| t.elapsed() > HOST_SILENT) {
                    if let Some(ctl) = share.ctl() {
                        share.abandon(host, &ctl, "nothing heard from its host"); // i18n: not shown (the log)
                    }
                    return;
                }
            });
        }
        ctl.launcher_events_moved();
    }

    pub(super) fn follows(&self, user: &str, stop: &Arc<AtomicBool>) -> bool {
        let following = matches!(&*self.role.locked(), Role::Follow { user: u, .. } if u == user);
        if following {
            *self.follow_stop.locked() = Some((stop.clone(), user.to_string()));
            *self.position.locked() = None;
            // Whether the host's feed is up is said to this very stand-in.
            if let Some(me) = self.weak_self.locked().upgrade().filter(|me| me.borrows()) {
                me.look_through();
            }
        }
        following
    }

    fn manual_policy(&self, _ctl: &Shared) -> bool {
        #[cfg(test)]
        { _ctl.devices.locked().manual }
        #[cfg(not(test))]
        { false }
    }

    fn maybe_ask(self: &Arc<Self>, ctl: &Shared, engine: &Engine) {
        let login = ctl.view().vrchat_login.clone();
        let takes = self.machine.locked().takes();
        if !takes || !login.allowed || login.busy || !login.methods.is_empty() || login.own_user().is_some() || login.restoring || login.waiting || ctl.deliberately_signed_out() {
            return;
        }
        if self.ask_after.locked().is_some_and(|t| Instant::now() < t) || self.asking.swap(true, Ordering::SeqCst) {
            return;
        }
        let reachable: Vec<DeviceId> = self.roster.locked().keys().copied().filter(|d| self.direct(d)).collect();
        let mut peers: Vec<DeviceId> = reachable.into_iter().filter(|d| self.worth_asking(ctl, d)).collect();
        if peers.is_empty() {
            self.asking.store(false, Ordering::SeqCst);
            return;
        }
        let mut last = login.known.as_ref().map(|u| u.id.clone());
        if last.is_none() && !self.manual_policy(ctl) {
            // First use: never guess between several VRChat accounts. Each
            // advertised account is bound to the peer that signed its state.
            let others = self.others.locked();
            let users: BTreeSet<_> = others.iter().filter(|(id, (on, _, _))| *on && peers.contains(id))
                .filter_map(|(_, (_, user, _))| user.clone()).collect();
            if users.len() != 1 {
                self.asking.store(false, Ordering::SeqCst);
                return;
            }
            last = users.into_iter().next();
        }
        if let Some(host) = last.as_deref().and_then(|u| lease::observe(engine, LEASE_KIND, &lease_source(u), super::unix_ms()).holder) {
            peers.sort_by_key(|d| *d != host);
        }
        *self.ask_after.locked() = Some(Instant::now() + ASK_AGAIN);
        let pending = {
            let mut p = self.pending.locked();
            let scope = self.scope_now();
            let fresh = p.as_ref().is_none_or(|p| p.at.elapsed() >= PROMPT_LIFE || p.epoch != scope.epoch || p.last != last || p.scope.share != scope.share);
            if fresh {
                *p = Some(Pending { request: random_hex(), last: last.clone(), epoch: scope.epoch, version: ctl.vrchat_session_version(), scope, asked: BTreeSet::new(), at: Instant::now() });
            }
            p.clone()
        };
        let Some(pending) = pending else {
            self.asking.store(false, Ordering::SeqCst);
            return;
        };
        let share = self.clone();
        let ctl = ctl.clone();
        self.asking_now(true);
        let spawned = std::thread::Builder::new().name("vrchat-handover".into()).spawn(move || {
            share.ask_round(&ctl, pending, peers);
            share.asking.store(false, Ordering::SeqCst);
            share.asking_now(false);
        });
        if spawned.is_err() {
            self.asking.store(false, Ordering::SeqCst);
            self.asking_now(false);
        }
    }

    /// Asks `peers` in turn; at the first "coming", waits for the session (taken by [`Self::given`]).
    fn ask_round(self: &Arc<Self>, ctl: &Shared, pending: Pending, peers: Vec<DeviceId>) {
        let mut say = !self.shown.swap(true, Ordering::SeqCst);
        let line = self.line.fetch_add(1, Ordering::SeqCst) + 1;
        if say {
            let (share, ctl2) = (Arc::downgrade(self), ctl.clone());
            // Without the thread that takes the line away, the line is not shown.
            say = orbiters_core::threads::start("vrchat-ask-line", move || {
                std::thread::sleep(ASK_SHOWN);
                if share.upgrade().is_some_and(|s| s.line.load(Ordering::SeqCst) == line) {
                    ctl2.vrchat_from_device(None);
                }
            });
        }
        let started = Instant::now();
        let (mut waiting, mut passing) = (false, false);
        for peer in peers {
            if !still_current(ctl, &pending.scope) || ctl.vrchat_signed_in_now().is_some() {
                break;
            }
            if say && started.elapsed() < ASK_SHOWN && self.line.load(Ordering::SeqCst) == line {
                ctl.vrchat_from_device(Some(self.name_of(&peer)));
            }
            if let Some(p) = self.pending.locked().as_mut().filter(|p| p.request == pending.request) {
                p.asked.insert(peer);
            }
            let body = serde_json::to_vec(&Ask { v: 1, last: pending.last.clone(), request: pending.request.clone() }).unwrap_or_default();
            let answer = match self.call(&peer, wire::SESSION_ASK, &body, ASK_WAIT) {
                Some(Reply::Ok(b)) => serde_json::from_slice::<Answer>(&b).ok(),
                _ => None,
            };
            match answer {
                Some(Answer::Coming) => {
                    // Until it is said what became of it: a given session is taken or refused long before this ends.
                    let settled = self.settled.locked();
                    let settled = self.settled_cv.wait_timeout_while_locked(settled, GIVE_WAIT, |s| s.as_ref().is_none_or(|(request, _)| *request != pending.request)).0;
                    let taken = settled.as_ref().is_some_and(|(request, taken)| *request == pending.request && *taken);
                    drop(settled);
                    if taken || ctl.vrchat_signed_in_now().is_some() {
                        self.missed.store(0, Ordering::SeqCst);
                        return;
                    }
                    passing = true;
                }
                Some(Answer::Asked) => waiting = true,
                Some(Answer::No | Answer::OtherAccount) => {}
                // It did not answer, was not ready or has no session yet: that passes.
                Some(Answer::Off | Answer::NoSession) | None => passing = true,
            }
        }
        if waiting {
            self.missed.store(0, Ordering::SeqCst);
        } else {
            let again = if passing { ask_again_in(self.missed.fetch_add(1, Ordering::SeqCst) as u32 + 1) } else { ASK_QUIET };
            *self.ask_after.locked() = Some(Instant::now() + again);
            self.wake_in(again);
        }
        if say {
            std::thread::sleep(ASK_SHOWN.saturating_sub(started.elapsed()));
            if self.line.load(Ordering::SeqCst) == line {
                ctl.vrchat_from_device(None);
            }
        }
    }

    /// The actor's turn comes at the latest after a minute; a try due before is woken for.
    fn wake_in(self: &Arc<Self>, after: Duration) {
        if after >= Duration::from_secs(60) {
            return;
        }
        let share = Arc::downgrade(self);
        orbiters_core::threads::start("vrchat-ask-again", move || {
            std::thread::sleep(after);
            if let Some(share) = share.upgrade() {
                (share.wake)();
            }
        });
    }

    pub(super) fn nudged(&self) {
        *self.ask_after.locked() = None;
        self.shown.store(false, Ordering::SeqCst);
        (self.wake)();
    }

    /// The person's answer to the question shown: only when the question's id, the code and the account shown are all the live
    /// question's (and the store still says it is asked); written and read back before it holds.
    pub(super) fn answer(self: &Arc<Self>, scope: &Scope, id: &str, code: &str, account: &str, consent: Consent) {
        let Some(ctl) = self.ctl() else { return };
        // Tests: whatever can happen between the press and its effect (another member signing in, say).
        #[cfg(test)]
        if let Some(hook) = ANSWER_HOOK.lock().unwrap().clone() {
            hook(&ctl);
        }
        let mut machine = self.machine.locked();
        let taken = if still_current(&ctl, scope) { machine.take(id, code, account, Instant::now()) } else { None };
        let Some(question) = taken else {
            drop(machine);
            ctl.notify(NoticeKind::Warning, tr("That question was no longer the one shown: nothing was answered."));
            return;
        };
        self.told.locked().remove(&question.id);
        self.permits_anew(None);
        let kept = machine.answer(&question, consent, Instant::now());
        drop(machine);
        if !kept {
            ctl.notify(NoticeKind::Warning, tr("N4N0 could not keep this answer, so nothing was given: the device asks again."));
            return;
        }
        if consent != Consent::No {
            self.nudge(&question.device);
        }
    }

    /// Tells `device` to look again what it may use here.
    fn nudge(self: &Arc<Self>, device: &str) {
        if let Ok(id) = device.parse::<DeviceId>() {
            let share = self.clone();
            orbiters_core::threads::start("vrchat-nudge", move || {
                if let (Some(to), Some(link)) = (link_id(&id), share.link.locked().upgrade()) {
                    let _ = link.try_block_on(|l| async move { tokio::time::timeout(Duration::from_secs(5), l.notify(to, wire::SESSION_ASK, b"nudge")).await });
                }
            });
        }
    }

    /// A device refused before may use this one's VRChat again: written, and it is told to look.
    pub(super) fn allow(self: &Arc<Self>, scope: &Scope, device: &str) {
        let Some(ctl) = self.ctl() else { return };
        let kept = {
            let mut machine = self.machine.locked();
            if !still_current(&ctl, scope) {
                return;
            }
            self.permits_anew(Some(device));
            machine.allow(device)
        };
        if kept {
            self.nudge(device);
        } else {
            ctl.notify(NoticeKind::Warning, tr("N4N0 could not keep that change: no device gets your VRChat sign-in until it can."));
        }
    }

    /// A device stopped, whatever it was let before (every account): in the machine's lock (after any hand-off in progress), authoritative
    /// at once, marked, written; retried in the background until it reads back.
    pub(super) fn revoke(self: &Arc<Self>, scope: &Scope, device: &str) {
        let kept = {
            let mut machine = self.machine.locked();
            // A revocation is kept whatever happened since the press (taking back is always allowed); its scope's own store
            // only: another sign-in's share writes nothing for this press.
            if scope.share_ref.upgrade().is_none_or(|s| !Arc::ptr_eq(&s, self)) {
                return;
            }
            self.permits_anew(Some(device));
            machine.revoke(device)
        };
        if !kept {
            self.keep_in_background();
            if let Some(ctl) = self.ctl() {
                ctl.notify(NoticeKind::Warning, tr("N4N0 could not keep that change: no device gets your VRChat sign-in until it can."));
            }
        }
    }

    /// Tries the revocations not kept yet again in the background (not only at the actor's turns) until they read back or the
    /// share ends; nothing is given or taken meanwhile.
    fn keep_in_background(self: &Arc<Self>) {
        if self.keeping.swap(true, Ordering::SeqCst) {
            return;
        }
        let share = Arc::downgrade(self);
        let spawned = std::thread::Builder::new().name("vrchat-keep".into()).spawn(move || loop {
            std::thread::sleep(KEEP_AGAIN);
            let Some(share) = share.upgrade() else { return };
            let mut machine = share.machine.locked();
            if !machine.pending() || machine.step(|_| {}) {
                drop(machine);
                share.keeping.store(false, Ordering::SeqCst);
                return;
            }
        });
        if spawned.is_err() {
            self.keeping.store(false, Ordering::SeqCst);
        }
    }

    /// For the view: the devices refused, until the person lets them again.
    pub(super) fn refused(&self) -> BTreeSet<String> {
        self.machine.locked().refused()
    }

    /// For the view: the questions up, the devices allowed always, and why nothing is held (plain words).
    pub(super) fn view(&self) -> (Vec<Question>, BTreeSet<String>, Option<String>) {
        let (asks, always, trouble) = self.machine.locked().view(Instant::now());
        (asks, always, trouble.map(|_| unreadable_text()))
    }

    /// Each new question told once; what is told is forgotten with its question (bounded).
    pub(super) fn tell(&self) {
        let Some(ctl) = self.on() else { return };
        let (asks, _, _) = self.view();
        let live: BTreeSet<String> = asks.iter().map(|q| q.id.clone()).collect();
        self.told.locked().retain(|id| live.contains(id));
        for q in asks {
            if !self.told.locked().insert(q.id.clone()) {
                continue;
            }
            let device = q.device.parse::<DeviceId>().ok();
            let name = device.map(|d| self.name_of(&d)).unwrap_or_default();
            let title = fill(&tr("Let {device} ({code}) use your VRChat sign-in?"), &[("device", &name), ("code", &q.code)]);
            let text = tr("Answer in N4N0, Settings, My devices: Always, This time or No.");
            ctl.devices_says(self.epoch, NoticeKind::Info, format!("{title} {text}"));
            ctl.devices_tells_system(self.epoch, "VRChat", tr("Let another of your devices use your VRChat sign-in?"), text);
        }
    }

    #[cfg(test)]
    pub(super) fn call_for_tests(&self, peer: &DeviceId, kind: orbiters_link::Kind, body: &[u8]) -> Option<Reply> {
        self.call(peer, kind, body, Duration::from_secs(5))
    }

    #[cfg(test)]
    pub(super) fn host_queue_for_tests(&self) -> Option<Arc<HostQueue>> {
        self.host_queue.locked().clone()
    }

    #[cfg(test)]
    pub(super) fn position_for_tests(&self) -> Option<Position> {
        *self.position.locked()
    }

    #[cfg(test)]
    pub(super) fn evidence_for_tests(&self, device: &DeviceId, user: &str) -> Option<u64> {
        self.evidence_of(device, user)
    }

    #[cfg(test)]
    pub(super) fn told_for_tests(&self) -> usize {
        self.told.locked().len()
    }
}

fn current_or_alone(current: &Role, host: &DeviceId) -> Role {
    match current {
        Role::Follow { host: h, .. } if h == host => current.clone(),
        _ => Role::Alone,
    }
}

// ---- The service's side -----------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Around {
    pub others_signed_in: Option<usize>,
    pub others: Option<usize>,
    pub other_signed_in_s_before: Option<u64>,
    pub role: &'static str,
}

impl Controller {
    pub(super) fn start_vrchat_diagnostics(self: &Shared) {
        let weak = Arc::downgrade(self);
        orbiters_core::vrchat_api::set_session_end_sink(Some(Arc::new(move |end: &SessionEnd| {
            let around = weak.upgrade().map(|c| c.vrchat_around(end.user.as_deref())).unwrap_or_default();
            record_end(end, &around);
        })));
    }

    /// What this device knows of the others: counted only when every other device's record is known (else not known: S18).
    pub(super) fn vrchat_around(&self, user: Option<&str>) -> Around {
        let Some(share) = self.devices_share() else { return Around { role: "alone", ..Around::default() } };
        let all = share.others.locked().clone();
        let roster = share.roster.locked().len();
        let role = match &*share.role.locked() {
            Role::Alone => "alone",
            Role::Host { .. } => "host",
            Role::Follow { .. } => "follower",
        };
        if roster == 0 || all.len() < roster || user.is_none() {
            return Around { role, ..Around::default() };
        }
        let same: Vec<(bool, u64)> = all.values().filter(|(_, u, _)| u.as_deref() == user).map(|(s, _, since)| (*s, *since)).collect();
        let (server_then, at) = *share.server_now.locked();
        let server_now = server_then + at.elapsed().as_millis() as u64;
        let before = same.iter().filter(|(s, _)| *s).filter_map(|(_, since)| server_now.checked_sub(*since)).min().map(|ms| ms / 1000);
        Around { others_signed_in: Some(same.iter().filter(|(s, _)| *s).count()), others: Some(all.len()), other_signed_in_s_before: before.filter(|s| *s <= 3600), role }
    }

    pub(super) fn vrchat_following(&self, user: &str) -> bool {
        self.devices_share().is_some_and(|s| matches!(&*s.role.locked(), Role::Follow { user: u, .. } if u == user))
    }

    pub(super) fn vrchat_follows(&self, user: &str, stop: &Arc<AtomicBool>) -> bool {
        self.devices_share().is_some_and(|s| s.follows(user, stop))
    }

    pub(super) fn vrchat_forward(&self, user: &str, message: &str) {
        if let Some(share) = self.devices_share() {
            share.forward(user, Forward::Message(message.to_string()));
        }
    }

    pub(super) fn vrchat_forward_up(&self, user: &str, up: bool, missed: bool) {
        if let Some(share) = self.devices_share() {
            share.host_up.store(up, Ordering::SeqCst);
            let hosting = matches!(&*share.role.locked(), Role::Host { user: u, .. } if u == user);
            let mut down = share.feed_down.locked();
            if up || !hosting {
                if let Some(since) = down.take().filter(|_| up && hosting) {
                    orbiters_core::log_info!("VRChat events: VRChat's feed is back after {seconds} s, held for your devices", seconds = since.elapsed().as_secs()); // i18n: not shown (the log)
                }
            } else if down.is_none() {
                *down = Some(Instant::now());
                orbiters_core::log_info!("VRChat events: VRChat's feed, held for your devices, is down"); // i18n: not shown (the log)
            }
            drop(down);
            share.forward(user, Forward::Up(up));
            if missed {
                if let Some(q) = share.host_queue.locked().clone().filter(|q| q.user == user) {
                    q.inner.locked().followers.values_mut().for_each(|f| f.lost += 1);
                    q.cv.notify_all();
                }
            }
        }
    }

    /// The last VRChat sign-in between this device and `device` that was not taken, for the devices' rows.
    pub(super) fn vrchat_hand_over(&self, account: &str, device: &DeviceId) -> Option<crate::devices::HandOver> {
        // Signed in there by now, by whatever way: over.
        let there_now = self.devices_share().is_some_and(|s| s.others.locked().get(device).is_some_and(|(on, _, _)| *on));
        let state = self.devices.locked().hand_overs.0.get(&(account.to_string(), *device)).copied()?;
        // Only one of the two has a session to give: whoever is signed in shows the other's refusal.
        match self.vrchat_signed_in_now() {
            None => state.here.map(|h| crate::devices::HandOver { here: true, why: h.why }),
            Some(_) => state.there.filter(|_| !there_now).map(|why| crate::devices::HandOver { here: false, why }),
        }
    }

    pub(super) fn vrchat_from_device(&self, device: Option<String>) {
        let Some(stamp) = self.vrchat_now() else { return };
        self.publish_login(&stamp, |st, _| st.from_device = device);
    }

    pub(super) fn vrchat_shared_now(&self) {
        let Some(stamp) = self.vrchat_now() else { return };
        self.publish_login(&stamp, |st, rt| st.shared = st.user.is_some() && rt.gate.shared());
    }


    /// The commit of a session taken from another device, by the scope its question was asked in (round 6: the very share
    /// it holds, never the one registered now).
    pub(super) fn vrchat_commit_taking(&self, scope: &Scope, install: &mut dyn FnMut() -> bool) -> bool {
        scope.share_ref.upgrade().is_some_and(|s| s.commit_taking(scope, install))
    }

    /// The scope of a press in the sign-in (round 6, root cause A): captured when the person pressed, for the sign-in being
    /// admitted, and never looked up again. Only with the switch on (else none: nothing of this stream is written). The share
    /// registered counts only when it is that sign-in's (its epoch); else the scope is that member's own devices file, with no
    /// share. `Err`: the switch is on and whose it is cannot be known (the sign-out is not done blind).
    pub(super) fn vrchat_scope_at_press(&self) -> Result<Option<Scope>, String> {
        if !switched_ctl(self) {
            return Ok(None);
        }
        let epoch = self.identity_epoch();
        if let Some(share) = self.devices_share().filter(|s| s.epoch == epoch && !s.retired.load(Ordering::SeqCst)) {
            return Ok(Some(share.scope_now()));
        }
        let Some((env, member)) = self.devices_identity_now() else { return Ok(None) };
        Ok(self.devices_vrchat_scope()?.map(|(account, device, genesis)| Scope { env, member, account, epoch, actor: 0, share: 0, device, genesis, share_ref: Weak::new() }))
    }

    /// A sign-out here: this device stops taking the others' sessions, kept now (one writer, read back) before anything is
    /// forgotten — by the scope's own share (its machine, a new generation first), or with no share by that scope's own store,
    /// both only while the scope is still current, checked in the same lock as the write.
    pub(super) fn vrchat_refuse_asks(self: &Shared, scope: Option<&Scope>) -> Result<(), String> {
        let Some(scope) = scope else { return Ok(()) };
        if let Some(share) = scope.share_ref.upgrade() {
            let mut machine = share.machine.locked();
            if !still_current(self, scope) {
                return Err("not current".into()); // i18n: not shown (the log)
            }
            share.share_generation.store(next_generation(), Ordering::SeqCst);
            return if machine.set_no_asking(true) { Ok(()) } else { Err("not kept".into()) }; // i18n: not shown (the log)
        }
        mutate_if(&scope.key(), || still_current(self, scope), |k| k.no_asking = true).map(|_| ())
    }

    pub(super) fn vrchat_allow_asks(self: &Shared, scope: Option<&Scope>) {
        let Some(scope) = scope else { return };
        if let Some(share) = scope.share_ref.upgrade() {
            let mut machine = share.machine.locked();
            if still_current(self, scope) {
                machine.set_no_asking(false);
            }
        } else {
            let _ = mutate_if(&scope.key(), || still_current(self, scope), |k| k.no_asking = false);
        }
    }

    /// Tests: whether this device takes no session from the others: refused, or the store unreadable (fail closed).
    #[cfg(test)]
    pub(super) fn vrchat_asks_refused(&self, key: Option<&StoreKey>) -> bool {
        key.is_some_and(|k| load(k).map_or(true, |k| k.no_asking))
    }

    /// Windows' notification of an invite, a request or a boop, once per device and VRChat id; those on show when the run
    /// started not told; the oldest ids forgotten first. Only with the switch on.
    pub(super) fn vrchat_arrivals(&self, published: &crate::state::Snapshot) {
        if !published.settings.devices.sync || published.devices.offered != Some(true) {
            return;
        }
        let orbiters_core::launcher::Source::SignedIn { user_id, .. } = &published.launcher.source else { return };
        let mut fresh = Vec::new();
        {
            let mut rt = self.devices.locked();
            let first = rt.arrivals.as_ref().is_none_or(|(u, _)| u != user_id);
            if first {
                rt.arrivals = Some((user_id.clone(), Notified::default()));
            }
            let Some((_, seen)) = rt.arrivals.as_mut() else { return };
            for invite in &published.launcher.invites {
                if seen.first(invite.id.clone()) && !first {
                    fresh.push(match invite.kind {
                        orbiters_core::launcher::InviteKind::Invite => fill(&tr("{name} invites you"), &[("name", &clean_name(&invite.from_name))]),
                        orbiters_core::launcher::InviteKind::Request => fill(&tr("{name} asks you for an invite"), &[("name", &clean_name(&invite.from_name))]),
                    });
                }
            }
            for boop in &published.launcher.boops {
                if seen.first(boop.id.clone()) && !first {
                    fresh.push(fill(&tr("{name} booped you"), &[("name", &clean_name(&boop.from_name))]));
                }
            }
        }
        // Answered where the account is signed in: here it is only shown.
        let answer = if published.launcher.elsewhere { tr("Answer it on the computer that is signed in to VRChat.") } else { tr("Answer it in N4N0.") };
        for title in fresh {
            crate::system_notice::told("VRChat", &title, answer);
        }
    }
}

static ENDS_LOCK: Mutex<()> = Mutex::new(());

/// The shape of the call that told a session's end (its method and path, every id put away).
struct CallShape<'a>(&'a SessionEnd);

impl std::fmt::Display for CallShape<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.call)
    }
}

impl orbiters_core::app_log::Plain for CallShape<'_> {
    fn plain(&self) -> String {
        self.0.call.clone()
    }
}

fn record_end(end: &SessionEnd, around: &Around) {
    let line = json!({
        "at": super::unix_ms() / 1000,
        "call": end.call,
        "status": end.status,
        "class": end.class,
        "signed_in_for_s": end.signed_in_for_s,
        "origin": end.origin,
        "shared": end.shared,
        "devices": around,
    });
    orbiters_core::log_info!("VRChat session ended: {call} answered {status} ({class}), signed in {origin}, in use on another device too: {shared}, here for {s} s", call = CallShape(end), status = end.status, class = Word(end.class), origin = Word(end.origin), shared = end.shared, s = end.signed_in_for_s.unwrap_or(0)); // i18n: not shown (the log)
    #[cfg(test)]
    ENDS.lock().unwrap().push(line.clone());
    if cfg!(test) {
        return;
    }
    append_capped(&orbiters_core::paths::logs_dir().join("vrchat-session-ends.jsonl"), &line.to_string(), ENDS_MOST);
}

pub(super) fn append_capped(path: &std::path::Path, line: &str, cap: u64) -> bool {
    use std::io::Write as _;
    let _one = ENDS_LOCK.locked();
    let need = line.len() as u64 + 1;
    if need > cap {
        return false;
    }
    let size = std::fs::metadata(path).map_or(0, |m| m.len());
    if size + need > cap {
        let older = path.with_extension("jsonl.1");
        let _ = std::fs::remove_file(&older);
        if std::fs::rename(path, &older).is_err() {
            return false;
        }
        if std::fs::metadata(path).is_ok_and(|m| m.len() + need > cap) {
            return false;
        }
    }
    let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) else { return false };
    writeln!(f, "{line}").is_ok()
}

#[cfg(test)]
pub(super) static ENDS: Mutex<Vec<Value>> = Mutex::new(Vec::new());

#[cfg(test)]
#[path = "vrchat_devices_tests.rs"]
mod tests;
