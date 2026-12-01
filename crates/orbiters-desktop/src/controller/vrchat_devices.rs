//! VRChat across the member's own devices (sync 1130, stream S; `night-1119/sync-1130/S.md`, its review `REVIEW-S.md`).
//!
//! 1. **Diagnostics, always** (whatever the switches say): every end of a signed-in VRChat session here is told by the API
//!    client (`orbiters_core::vrchat_api::SessionEnd`: an allow-listed route, its status, how it was told, how long after the
//!    sign-in, how the session came) and written to the log and to `<logs>/vrchat-session-ends.jsonl` (hard size cap at each
//!    append), with what this device knows of the member's other devices signed in to the same account. No cookie, id or name.
//! 2. **Hand-over** (`orbiters/rpc/1` only, kind `vrchat.session.ask`) and 3. **one event host**: only with Orbiters' device
//!    gate, `experimental.device_link` and `experimental.vrchat_devices` on (the last two off and not in Settings).
//!
//! The rules (the review's, applied as rules):
//! - **Fail closed on stale knowledge**: a session leaves only to a device of a roster verified with Orbiters within
//!   [`FRESH`] before the bytes leave (asked for then, waited for at most [`FRESH_WAIT`]; unknown is no), on an endpoint with no
//!   relay, on a direct path; everything is asked again at the last instant, under the lock every revocation takes, and a
//!   revocation, a removal, a switch going off, an account switch or a sign-out here cuts any transfer under way.
//! - **Consent is for one tuple**: a question is (asking device key, its request, the VRChat account); "This time" is that
//!   request's alone; "Always" is that device key AND that VRChat account; anything else asks again. The question names the
//!   device by its cleaned name, its platform and the code of its key (and says when another device has a look-alike name);
//!   answers are kept before they hold and revocations before they show as done; the kept grants are bound to this device's key
//!   and the devices' log (a start over, a new key or a removal drops them).
//! - **One owner per account**: an ask, its answer and its adoption are bound to the account actor's generation, the Orbiters
//!   identity epoch and the session's version they started from; a session taken is kept for that Orbiters member only.
//! - **No VRChat change on another device's behalf**: nothing here calls VRChat but to look who a session is (`GET /auth/user`).
//! - **Bounds and fairness**: per-device shares of the host's turns, peer-reported waits capped and rationed, events sequenced
//!   per host term and acknowledged, a gap or an overflow making the follower read the list again from VRChat itself;
//!   notifications deduplicated by VRChat's own ids, never by payload.
//! - **Account-tagged events**: every event names its VRChat account and host term; a host that changes either ends its
//!   subscriptions and its queue first.

use super::{Controller, NoticeKind, Shared};
use orbiters_core::locks::*;
use orbiters_core::vrchat_api::{Handed, SessionEnd};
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

pub use crate::devices::Consent;

/// The mailbox item naming the event host of a VRChat account (source `vrchat:<user>`, inside the encryption).
pub(super) const LEASE_KIND: &str = "vrchost";
/// Each device's VRChat sign-in, for the diagnostics and the host's subscriptions (source: the device's id).
pub(super) const STATE_KIND: &str = "vrcstate";
/// A lease lives this long by the server's clock; its host renews it (with a new body, S14) under [`LEASE_RENEW_LEFT`] left.
const LEASE_TTL_MS: u64 = 5 * 60 * 1000;
const LEASE_RENEW_LEFT: u64 = 3 * 60 * 1000;
const STATE_TTL_MS: u64 = 29 * 24 * 3600 * 1000;
const STATE_RENEW_LEFT: u64 = 7 * 24 * 3600 * 1000;
/// A session leaves only to a device of a roster verified with Orbiters at most this long before (S01)...
const FRESH: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });
/// ...asked for when older, and waited for at most this long: no answer, nothing leaves.
const FRESH_WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
/// "Getting your sign-in from <device>…" shows this long at most, then the ordinary sign-in.
const ASK_SHOWN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 6 });
/// While a device's person is deciding, asked again at most this often (a "yes" asks at once)...
const ASK_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 120 });
/// ...and this rarely when every device said no, had no session or another account.
const ASK_QUIET: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 30 * 60 });
/// One request of the hand-over waits this long for its answer (the giver may wait [`FRESH_WAIT`] for Orbiters).
const ASK_WAIT: Duration = Duration::from_secs(20);
/// A question to the person stays this long; "No" holds this long.
const PROMPT_LIFE: Duration = Duration::from_secs(10 * 60);
const NO_LIFE: Duration = Duration::from_secs(60 * 60);
/// A follower is forgotten when it did not renew for this long (checked at each use, S10).
const FOLLOW_LIFE: Duration = Duration::from_secs(3 * 60);
/// A turn asked of the host waits this long; no answer, and this device paces alone for [`HOST_QUIET`].
const SLOT_WAIT: Duration = Duration::from_millis(1500);
const HOST_QUIET: Duration = Duration::from_secs(30);
/// A wait another device says VRChat asked of it counts at most this long, and once per [`PEER_WAIT_EVERY`] a device (S10).
const PEER_WAIT_MOST: Duration = Duration::from_secs(60);
const PEER_WAIT_EVERY: Duration = Duration::from_secs(60);
/// Messages the host keeps for its followers at most (past it the oldest go, and every follower reads the list again).
const FORWARD_MOST: usize = 256;
/// One event's serialized size at most (the kind allows 64 KB).
const EVENT_MOST: usize = 48 * 1024;
/// VRChat notification ids remembered by a follower.
const NOTIFIED_MOST: usize = 2048;
/// The session-end diagnostics file's hard cap (S13).
const ENDS_MOST: u64 = 256 * 1024;
/// A device's name as shown: at most this many characters.
const NAME_MOST: usize = 40;

// ---- Names and codes (S03) --------------------------------------------------------------------------------------------------

/// A device's key as a code a person can compare on both devices: `ABCD-EFGH` (Crockford's base 32 of its hash).
pub(super) fn code_of(id: &DeviceId) -> String {
    use sha2::{Digest, Sha256};
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let hash = Sha256::digest(id.as_bytes());
    let mut bits = u64::from_be_bytes(hash[..8].try_into().unwrap_or([0; 8]));
    let mut out = String::with_capacity(9);
    for i in 0..8 {
        if i == 4 {
            out.push('-');
        }
        out.push(ALPHABET[(bits >> 59) as usize] as char);
        bits <<= 5;
    }
    out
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

/// What a name looks like, roughly: case, spacing, punctuation and the usual look-alike letters put away.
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

/// Whether two names could be taken for each other.
pub(super) fn look_alike(a: &str, b: &str) -> bool {
    let (a, b) = (skeleton(a), skeleton(b));
    !a.is_empty() && a == b
}

// ---- Wire ------------------------------------------------------------------------------------------------------------------

/// What a device with no session asks (`vrchat.session.ask`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Ask {
    pub v: u8,
    /// The VRChat account this device last had (none: it never had one, the giver's own is fine).
    pub last: Option<String>,
    /// This device's request: the same while it waits for one answer (a "This time" is for it alone), random, bound into the
    /// sealed answer.
    pub request: String,
}

/// The answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "a", rename_all = "snake_case")]
pub(super) enum Answer {
    /// The session, sealed to the asking device, of this account.
    Given { sealed: String, user: String },
    /// The person there is asked; the asker is told when they answer yes.
    Asked,
    /// The person there said no.
    No,
    /// That device has no valid session itself: nothing is sent.
    NoSession,
    /// That device is signed in to another VRChat account than the one asked for: nothing is sent.
    OtherAccount,
    /// Not now (its switch off, no fresh roster, not a direct path, not a member, a revocation under way).
    Off,
}

/// The binding of a sealed session: both devices, the Orbiters account, and the request.
fn binding(ctx: &Ctx, giver: &DeviceId, asker: &DeviceId, request: &str) -> Vec<u8> {
    format!("orbiters-vrchat-handover/2\n{}\n{}\n{giver}\n{asker}\n{request}\n", ctx.env, ctx.member).into_bytes()
}

/// `plain` sealed to `to`'s device key (an X25519 sealed box of the Ed25519 key, as the sync key is), behind its binding.
pub(super) fn seal(to: &DeviceId, binding: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
    let key = ed25519_dalek::VerifyingKey::from_bytes(to.as_bytes()).ok().filter(|k| !k.is_weak())?;
    let public = crypto_box::PublicKey::from(key.to_montgomery().to_bytes());
    let mut message = zeroize::Zeroizing::new(Vec::with_capacity(2 + binding.len() + plain.len()));
    message.extend_from_slice(&(binding.len() as u16).to_be_bytes());
    message.extend_from_slice(binding);
    message.extend_from_slice(plain);
    public.seal(&mut rand_core::OsRng, &message).ok()
}

/// What [`seal`] sealed to this device's `secret`, if it was sealed for `binding`.
pub(super) fn open(secret: &[u8; 32], binding: &[u8], sealed: &[u8]) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    let scalar = zeroize::Zeroizing::new(ed25519_dalek::SigningKey::from_bytes(secret).to_scalar_bytes());
    let box_secret = crypto_box::SecretKey::from(*scalar);
    let plain = zeroize::Zeroizing::new(box_secret.unseal(sealed).ok()?);
    let len = u16::from_be_bytes(plain.get(..2)?.try_into().ok()?) as usize;
    let bound = plain.get(2..2 + len)?;
    if bound.len() != binding.len() || bound.iter().zip(binding).fold(0u8, |a, (x, y)| a | (x ^ y)) != 0 {
        return None;
    }
    Some(zeroize::Zeroizing::new(plain[2 + len..].to_vec()))
}

/// What the host sends a follower: one batch, sequenced in the host's term (S12), for one VRChat account (S11).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Events {
    pub v: u8,
    pub user: String,
    pub term: u64,
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub m: Vec<String>,
    /// The host's pipeline is up (or down), when that changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<bool>,
    /// Messages were missed (the host's pipeline was cut, its queue overflowed, a delivery failed): read the list again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resync: bool,
}

fn sync_id(id: &orbiters_link::DeviceId) -> DeviceId {
    DeviceId::from_bytes(*id.as_bytes())
}

fn link_id(id: &DeviceId) -> Option<orbiters_link::DeviceId> {
    orbiters_link::DeviceId::from_bytes(id.as_bytes()).ok()
}

fn random_hex() -> String {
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

// ---- Consent (S02, S06) -----------------------------------------------------------------------------------------------------

/// What a device asking gets now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decision {
    /// Allowed always for that device and that VRChat account.
    Always,
    /// Allowed for that very request.
    Once,
    AskThePerson,
    Refuse,
}

/// Whose consent file this is: the Orbiters account, this device's key, and the devices' log (its genesis). A file of another
/// key or log holds nothing (S06).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Scope {
    pub account: String,
    pub device: String,
    pub genesis: String,
}

/// What is kept of the consent: the (device key, VRChat account) pairs allowed always, and whether this device takes the others'
/// sessions at all (not after the person signed out here, until they sign in here again).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Kept {
    pub scope: Scope,
    #[serde(default)]
    pub always: BTreeSet<(String, String)>,
    #[serde(default)]
    pub no_asking: bool,
}

/// A question up for the person: one device's one request, for one VRChat account.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Question {
    pub id: u64,
    pub device: String,
    pub request: String,
    pub user: String,
    pub user_name: String,
    pub at: Instant,
}

/// The consent of one account: what is kept, and what holds in this run only.
#[derive(Debug, Default)]
pub(super) struct Consents {
    pub kept: Kept,
    /// "This time": (device, request, account).
    once: Vec<(String, String, String, Instant)>,
    no: HashMap<String, Instant>,
    pub asks: Vec<Question>,
    next: u64,
    /// A revocation that could not be kept yet: nothing is given to anyone until it is (S06).
    pub blocked: Option<Kept>,
}

impl Consents {
    fn prune(&mut self, now: Instant) {
        self.asks.retain(|q| now.duration_since(q.at) < PROMPT_LIFE);
        self.once.retain(|(.., at)| now.duration_since(*at) < PROMPT_LIFE);
        self.no.retain(|_, at| now.duration_since(*at) < NO_LIFE);
    }

    /// What `device`'s `request` for `user`'s session gets now; one not yet answered is put to the person (once a request).
    pub(super) fn decide(&mut self, device: &str, request: &str, user: &str, user_name: &str, now: Instant) -> Decision {
        self.prune(now);
        if self.blocked.is_some() {
            return Decision::Refuse;
        }
        if self.kept.always.contains(&(device.to_string(), user.to_string())) {
            return Decision::Always;
        }
        if let Some(i) = self.once.iter().position(|(d, r, u, _)| d == device && r == request && u == user) {
            self.once.remove(i);
            return Decision::Once;
        }
        if self.no.contains_key(device) {
            return Decision::Refuse;
        }
        if !self.asks.iter().any(|q| q.device == device && q.request == request && q.user == user) {
            // A newer request of that device replaces its older question.
            self.asks.retain(|q| q.device != device);
            self.next += 1;
            self.asks.push(Question { id: self.next, device: device.into(), request: request.into(), user: user.into(), user_name: user_name.into(), at: now });
        }
        Decision::AskThePerson
    }

    /// Whether what was decided still holds (the last instant before the bytes leave).
    pub(super) fn still(&self, device: &str, user: &str, decision: Decision) -> bool {
        self.blocked.is_none()
            && match decision {
                Decision::Always => self.kept.always.contains(&(device.to_string(), user.to_string())),
                Decision::Once => !self.no.contains_key(device),
                _ => false,
            }
    }

    /// The person's answer to question `id` (only while it is up): the question, and what is to be kept first (an Always).
    pub(super) fn answer(&mut self, id: u64, consent: Consent, now: Instant) -> Option<(Question, Option<Kept>)> {
        self.prune(now);
        let at = self.asks.iter().position(|q| q.id == id)?;
        let q = self.asks.remove(at);
        let kept = match consent {
            Consent::Always => {
                let mut k = self.kept.clone();
                k.always.insert((q.device.clone(), q.user.clone()));
                Some(k)
            }
            Consent::ThisTime => {
                self.once.push((q.device.clone(), q.request.clone(), q.user.clone(), now));
                None
            }
            Consent::No => {
                self.no.insert(q.device.clone(), now);
                None
            }
        };
        Some((q, kept))
    }

    /// "Always" taken back for `device` (every account): what is to be kept, when it changes.
    pub(super) fn revoke(&mut self, device: &str) -> Option<Kept> {
        self.once.retain(|(d, ..)| d != device);
        let mut k = self.blocked.clone().unwrap_or_else(|| self.kept.clone());
        let before = k.always.len();
        k.always.retain(|(d, _)| d != device);
        (k.always.len() != before).then_some(k)
    }

    /// Devices that left the roster lose everything (a device that comes back has a new key, A6): what is to be kept.
    pub(super) fn keep_only(&mut self, roster: &BTreeSet<String>) -> Option<Kept> {
        self.asks.retain(|q| roster.contains(&q.device));
        self.once.retain(|(d, ..)| roster.contains(d));
        self.no.retain(|d, _| roster.contains(d));
        let mut k = self.blocked.clone().unwrap_or_else(|| self.kept.clone());
        let before = k.always.len();
        k.always.retain(|(d, _)| roster.contains(d));
        (k.always.len() != before).then_some(k)
    }
}

#[cfg_attr(test, allow(dead_code))]
const KEPT_ENTROPY: &[u8] = b"Orbiters.N4N0 VRChat across devices";

#[cfg_attr(test, allow(dead_code))]
fn kept_file(account: &str) -> PathBuf {
    let safe: String = account.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    orbiters_core::paths::local_data_root().join(format!("vrchat-devices-{safe}.bin"))
}

/// Tests: each device's kept consent in memory (never the person's folders), and devices whose writes fail.
#[cfg(test)]
pub(super) static KEPT: Mutex<BTreeMap<String, Kept>> = Mutex::new(BTreeMap::new());
#[cfg(test)]
pub(super) static FAIL_KEPT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// The consent kept for `scope`: nothing when the file is another key's or another log's (S06), or unreadable.
pub(super) fn read_kept(scope: &Scope) -> Kept {
    let empty = Kept { scope: scope.clone(), ..Kept::default() };
    #[cfg(test)]
    let read = KEPT.lock().unwrap().get(&format!("{}/{}", scope.account, scope.device)).cloned();
    #[cfg(not(test))]
    let read = orbiters_core::sealed::read::<Kept>(&kept_file(&scope.account), KEPT_ENTROPY).ok().flatten();
    read.filter(|k| k.scope == *scope).unwrap_or(empty)
}

/// Kept whole and atomically (sealed for this user).
pub(super) fn write_kept(kept: &Kept) -> Result<(), String> {
    #[cfg(test)]
    {
        if FAIL_KEPT.lock().unwrap().contains(&kept.scope.device) {
            return Err("the disk refused".into()); // i18n: not shown (tests)
        }
        KEPT.lock().unwrap().insert(format!("{}/{}", kept.scope.account, kept.scope.device), kept.clone());
        Ok(())
    }
    #[cfg(not(test))]
    orbiters_core::sealed::write(&kept_file(&kept.scope.account), kept, KEPT_ENTROPY).map_err(|e| format!("{e:#}"))
}

// ---- The event host ---------------------------------------------------------------------------------------------------------

/// This device's part in its VRChat account's events.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Role {
    /// Its own pipeline, as before (no link, no lease, the switch off).
    #[default]
    Alone,
    /// It holds the pipeline for `user` in host term `term`.
    Host { user: String, term: u64 },
    /// It follows `host` for `user`'s events (its own pipeline stopped).
    Follow { host: DeviceId, user: String },
}

/// The lease as read from the mailbox: who holds it, whether VRChat runs there, and whether it is alive by the server's clock.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lease {
    pub host: DeviceId,
    pub vrchat_running: bool,
    pub alive: bool,
    pub left_ms: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum LeaseStep {
    Hold { renew: bool },
    Claim,
    Follow(DeviceId),
}

pub(super) fn lease_step(lease: Option<&Lease>, me: &DeviceId, vrchat_here: bool, roster: &BTreeSet<DeviceId>) -> LeaseStep {
    match lease {
        Some(l) if l.alive && l.host == *me => LeaseStep::Hold { renew: l.left_ms < LEASE_RENEW_LEFT || l.vrchat_running != vrchat_here },
        Some(l) if l.alive && roster.contains(&l.host) && !(vrchat_here && !l.vrchat_running) => LeaseStep::Follow(l.host),
        _ => LeaseStep::Claim,
    }
}

/// VRChat's own id of a notification message (`notification`, `notification-v2`, …): what a follower deduplicates by (S12).
/// Presence and other messages have none and are applied in their order.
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

/// Notification ids applied, bounded.
#[derive(Default)]
pub(super) struct Notified {
    order: VecDeque<String>,
    set: HashSet<String>,
}

impl Notified {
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

/// Where a follower's stream from its host stands: the term and the last sequence applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Position {
    pub term: u64,
    pub seq: u64,
}

/// A batch `(term, seq, resync)` after `at`: whether the list must be read again (a new term, a gap, or the host says so), and
/// where the stream then stands.
pub(super) fn after(at: Option<Position>, term: u64, seq: u64, resync: bool) -> (bool, Position) {
    let gap = match at {
        Some(p) if p.term == term => seq != p.seq + 1,
        _ => true,
    };
    (gap || resync, Position { term, seq })
}

/// A follower, as its host keeps it.
#[derive(Clone, Debug)]
struct Follower {
    user: String,
    term: u64,
    renewed: Instant,
    seq: u64,
    resync: bool,
}

pub(super) enum Forward {
    Message(String),
    Up(bool),
    Resync,
}

/// The host's queue for its followers: of one term and account (S11), bounded (S12).
#[derive(Default)]
struct Queue {
    term: u64,
    items: VecDeque<Forward>,
    /// A new follower waits for its first batch.
    kick: bool,
}

/// A batch's items, at most [`EVENT_MOST`] serialized; a single message too large for it is dropped (the followers then read
/// the list again).
fn take_batch(items: &mut VecDeque<Forward>) -> (Vec<String>, Option<bool>, bool) {
    let (mut m, mut up, mut resync, mut size) = (Vec::new(), None, false, 256usize);
    while let Some(front) = items.front() {
        match front {
            Forward::Message(text) => {
                let len = serde_json::to_string(text).map_or(usize::MAX, |s| s.len() + 1);
                if len > EVENT_MOST - 256 {
                    items.pop_front();
                    resync = true;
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
            Forward::Resync => {
                items.pop_front();
                resync = true;
            }
        }
    }
    (m, up, resync)
}

// ---- One account's share, between its actor, its link's handlers and the rest of the service -----------------------------

/// Another device as the share knows it: its cleaned name and platform.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Peer {
    pub name: String,
    pub platform: String,
}

pub(super) struct Share {
    ctl: Weak<Controller>,
    generation: u64,
    fence: Arc<AtomicBool>,
    epoch: u64,
    pub(super) me: DeviceId,
    ctx: Ctx,
    pub(super) scope: Scope,
    pub(super) consents: Mutex<Consents>,
    roster: Mutex<BTreeMap<DeviceId, Peer>>,
    /// When the roster was last verified with Orbiters (a successful read of the log), and a waiter for the next one.
    verified: Mutex<Option<Instant>>,
    verified_cv: Condvar,
    link: Mutex<Weak<Background>>,
    status: Mutex<Option<tokio::sync::watch::Receiver<LinkStatus>>>,
    relays_off: AtomicBool,
    pub(super) role: Mutex<Role>,
    followers: Mutex<BTreeMap<DeviceId, Follower>>,
    /// The host's turns given, by device and family; the waits other devices reported, by device.
    turns: Mutex<HashMap<(DeviceId, String), Instant>>,
    waits: Mutex<HashMap<DeviceId, Instant>>,
    queue: Mutex<Queue>,
    queue_cv: Condvar,
    host_up: AtomicBool,
    /// The follower's own stand-in for the pipeline (the launcher's stop flag), and for whom; where its stream stands.
    follow_stop: Mutex<Option<(Arc<AtomicBool>, String)>>,
    position: Mutex<Option<Position>>,
    notified: Mutex<Notified>,
    /// The asker: when it may ask again, whether it asks now, whether its line was shown, its request (and since when).
    ask_after: Mutex<Option<Instant>>,
    asking: AtomicBool,
    shown: AtomicBool,
    request: Mutex<Option<(String, Instant)>>,
    /// The line "Getting your sign-in from…": which showing of it is the current one.
    line: AtomicU64,
    /// What the others' `vrcstate` items say: signed in, account, since (server ms).
    pub(super) others: Mutex<BTreeMap<DeviceId, (bool, Option<String>, u64)>>,
    server_now: Mutex<(u64, Instant)>,
    /// Wakes the actor for a turn (a question for the person, a fresh roster, an answer to send).
    wake: Box<dyn Fn() + Send + Sync>,
    /// The questions already told to the person (system notification and notice): once each (S16).
    told: Mutex<BTreeSet<u64>>,
    /// Bumped by every revocation, removal, switch off and sign-out; the devices a session is being given to (cut then, S05).
    cancel: AtomicU64,
    giving: Mutex<BTreeSet<DeviceId>>,
    give_lock: Mutex<()>,
}

/// While a session is being given to a device: it can be cut.
struct Giving<'a>(&'a Share, DeviceId);

impl Drop for Giving<'_> {
    fn drop(&mut self) {
        self.0.giving.locked().remove(&self.1);
    }
}

impl Share {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(ctl: &Shared, account: &str, generation: u64, fence: Arc<AtomicBool>, epoch: u64, me: DeviceId, ctx: Ctx, genesis: Option<[u8; 32]>, wake: Box<dyn Fn() + Send + Sync>) -> Arc<Share> {
        let scope = Scope { account: account.to_string(), device: me.to_string(), genesis: genesis.map(|g| orbiters_sync::ids::b64u(&g)).unwrap_or_default() };
        let kept = read_kept(&scope);
        Arc::new(Share {
            ctl: Arc::downgrade(ctl),
            generation,
            fence,
            epoch,
            me,
            ctx,
            scope,
            consents: Mutex::new(Consents { kept, ..Consents::default() }),
            roster: Mutex::new(BTreeMap::new()),
            verified: Mutex::new(None),
            verified_cv: Condvar::new(),
            link: Mutex::new(Weak::new()),
            status: Mutex::new(None),
            relays_off: AtomicBool::new(false),
            role: Mutex::new(Role::Alone),
            followers: Mutex::new(BTreeMap::new()),
            turns: Mutex::new(HashMap::new()),
            waits: Mutex::new(HashMap::new()),
            queue: Mutex::new(Queue::default()),
            queue_cv: Condvar::new(),
            host_up: AtomicBool::new(false),
            follow_stop: Mutex::new(None),
            position: Mutex::new(None),
            notified: Mutex::new(Notified::default()),
            ask_after: Mutex::new(None),
            asking: AtomicBool::new(false),
            shown: AtomicBool::new(false),
            request: Mutex::new(None),
            line: AtomicU64::new(0),
            others: Mutex::new(BTreeMap::new()),
            server_now: Mutex::new((0, Instant::now())),
            wake,
            told: Mutex::new(BTreeSet::new()),
            cancel: AtomicU64::new(0),
            giving: Mutex::new(BTreeSet::new()),
            give_lock: Mutex::new(()),
        })
    }

    /// The generation of the actor it belongs to.
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    /// The link this share's handlers serve (given once it started), and whether that endpoint can use no relay at all.
    pub(super) fn attach(&self, link: Weak<Background>, status: tokio::sync::watch::Receiver<LinkStatus>, relays_off: bool) {
        *self.link.locked() = link;
        *self.status.locked() = Some(status);
        self.relays_off.store(relays_off, Ordering::SeqCst);
    }

    /// The link's handlers for this account (installed whatever the switch says; each request asks it).
    pub(super) fn handlers(self: &Arc<Self>) -> orbiters_link::Handlers {
        let (ask, nudge, host, slot) = (self.clone(), self.clone(), self.clone(), self.clone());
        orbiters_link::Handlers::new()
            .on_request(wire::SESSION_ASK, move |from, body| {
                let share = ask.clone();
                async move {
                    let answer = tokio::task::spawn_blocking(move || share.give(&from, &body)).await.unwrap_or(Answer::Off);
                    serde_json::to_vec(&answer).map(Into::into).map_err(|_| "unanswerable".to_string()) // i18n: not shown (between devices)
                }
            })
            // "Ask again": the person there said yes (a tiny event, nothing in it).
            .on_event(wire::SESSION_ASK, move |from, _| {
                let share = nudge.clone();
                async move {
                    if share.on().is_some() && share.known(&from).is_some() {
                        share.nudged();
                    }
                }
            })
            // A subscription (`{"follow": user}`) or a batch of events, acknowledged.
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
            })
    }

    fn ctl(&self) -> Option<Shared> {
        self.ctl.upgrade()
    }

    /// The account's actor is still the current one (not retired, the same identity, the same generation), and the switches
    /// are on.
    fn on(&self) -> Option<Shared> {
        let ctl = self.ctl()?;
        (switched(&ctl) && ctl.devices_current(self.generation, &self.fence, self.epoch)).then_some(ctl)
    }

    fn known(&self, from: &orbiters_link::DeviceId) -> Option<DeviceId> {
        let id = sync_id(from);
        self.roster.locked().contains_key(&id).then_some(id)
    }

    fn name_of(&self, id: &DeviceId) -> String {
        self.roster.locked().get(id).map(|p| p.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| code_of(id))
    }

    /// Whether `peer` is reached on a direct path now.
    fn direct(&self, peer: &DeviceId) -> bool {
        let Some(id) = link_id(peer) else { return false };
        self.status.locked().as_ref().is_some_and(|s| matches!(s.borrow().peers.get(&id), Some(PeerPath::Direct { .. })))
    }

    /// The roster verified with Orbiters within [`FRESH`]: asked for and waited for when older (S01). Unknown is false.
    fn fresh(&self) -> bool {
        let asked = Instant::now();
        let recent = |v: &Option<Instant>| v.is_some_and(|t| t.elapsed() < FRESH);
        let verified = self.verified.locked();
        if recent(&verified) {
            return true;
        }
        (self.wake)();
        let (verified, _) = self.verified_cv.wait_timeout_while_locked(verified, FRESH_WAIT, |v| !v.is_some_and(|t| t >= asked));
        verified.is_some_and(|t| t >= asked)
    }

    /// Everything under way between the devices stops: the transfers in progress are cut (their connections closed), and what
    /// was decided before is asked again (S05).
    pub(super) fn cancel_transfers(&self) {
        self.cancel.fetch_add(1, Ordering::SeqCst);
        let giving: Vec<DeviceId> = self.giving.locked().iter().copied().collect();
        if giving.is_empty() {
            return;
        }
        if let Some(link) = self.link.locked().upgrade() {
            for peer in giving.iter().filter_map(link_id) {
                link.block_on(|l| async move { l.disconnect(peer) });
            }
        }
    }

    /// The giving side of the hand-over (on a blocking thread of the link's runtime).
    fn give(&self, from: &orbiters_link::DeviceId, body: &[u8]) -> Answer {
        let Some(ctl) = self.on() else { return Answer::Off };
        let Some(asker) = self.known(from) else { return Answer::Off };
        // Over a relay (were one configured), the session would cross a third party's server: an endpoint with no relay at all,
        // and a direct path (S15).
        if !self.relays_off.load(Ordering::SeqCst) || !self.direct(&asker) {
            return Answer::Off;
        }
        let Ok(ask) = serde_json::from_slice::<Ask>(body) else { return Answer::Off };
        if ask.v != 1 || ask.request.len() != 32 || !ask.request.bytes().all(|b| b.is_ascii_hexdigit()) || ask.last.as_ref().is_some_and(|u| u.len() > 64) {
            return Answer::Off;
        }
        let cancel = self.cancel.load(Ordering::SeqCst);
        let Some(session) = ctl.vrchat_session() else { return Answer::NoSession };
        let user = session.by.user.clone();
        if ask.last.as_ref().is_some_and(|last| *last != user) {
            return Answer::OtherAccount;
        }
        let user_name = ctl.view().vrchat_login.user.as_ref().filter(|u| u.id == user).map(|u| u.display_name.clone()).unwrap_or_default();
        let device = asker.to_string();
        let decision = self.consents.locked().decide(&device, &ask.request, &user, &user_name, Instant::now());
        match decision {
            Decision::Always | Decision::Once => {}
            Decision::Refuse => return Answer::No,
            Decision::AskThePerson => {
                (self.wake)();
                return Answer::Asked;
            }
        }
        self.giving.locked().insert(asker);
        let _giving = Giving(self, asker);
        // Its session as VRChat says it is now (one look).
        let handed = session.client.locked().hand_out();
        let Ok((handed, vrchat)) = handed else { return Answer::NoSession };
        if vrchat.id != user {
            return Answer::OtherAccount;
        }
        // A roster verified with Orbiters just now: a device removed elsewhere is not given anything (S01).
        if !self.fresh() {
            return Answer::Off;
        }
        // The last instant: under the lock every revocation takes, everything again (S05).
        let _last = self.give_lock.locked();
        let still = self.on().is_some()
            && self.cancel.load(Ordering::SeqCst) == cancel
            && self.known(from).is_some()
            && self.direct(&asker)
            && self.relays_off.load(Ordering::SeqCst)
            && self.consents.locked().still(&device, &user, decision)
            && ctl.vrchat_signed_in_now().as_deref() == Some(user.as_str());
        if !still {
            return Answer::Off;
        }
        let plain = zeroize::Zeroizing::new(handed.to_bytes());
        drop(handed);
        let Some(sealed) = seal(&asker, &binding(&self.ctx, &self.me, &asker, &ask.request), &plain) else { return Answer::Off };
        orbiters_core::log_info!("VRChat: this device's sign-in was given to another of your devices ({code})", code = code_of(&asker)); // i18n: not shown (the log)
        ctl.vrchat_shared_now();
        Answer::Given { sealed: b64(&sealed), user }
    }

    /// A subscription or a batch of events.
    fn host_request(&self, from: &orbiters_link::DeviceId, body: &[u8]) -> Vec<u8> {
        let Ok(v) = serde_json::from_slice::<Value>(body) else { return NO.to_vec() };
        if v.get("follow").is_some() {
            self.subscribe(from, &v)
        } else {
            match serde_json::from_value::<Events>(v) {
                Ok(events) if self.received(from, &events) => OK.to_vec(),
                _ => NO.to_vec(),
            }
        }
    }

    /// A device asks to follow this one's events for `user`: yes while this device hosts that account and that device itself
    /// says (its own signed item) it is signed in to that account (S10). A new subscription reads the list again once.
    fn subscribe(&self, from: &orbiters_link::DeviceId, asked: &Value) -> Vec<u8> {
        if self.on().is_none() {
            return NO.to_vec();
        }
        let Some(device) = self.known(from) else { return NO.to_vec() };
        let user = asked["follow"].as_str().unwrap_or_default().to_string();
        let Role::Host { user: hosted, term } = self.role.locked().clone() else { return NO.to_vec() };
        let signed_in = self.others.locked().get(&device).is_some_and(|(in_, u, _)| *in_ && u.as_deref() == Some(user.as_str()));
        if hosted != user || !signed_in {
            return NO.to_vec();
        }
        let now = Instant::now();
        let mut followers = self.followers.locked();
        let renewed = followers.get(&device).filter(|f| f.term == term && f.user == user && now.duration_since(f.renewed) < FOLLOW_LIFE).cloned();
        let new = renewed.is_none();
        followers.insert(device, match renewed {
            Some(f) => Follower { renewed: now, ..f },
            None => Follower { user, term, renewed: now, seq: 0, resync: true },
        });
        drop(followers);
        if new {
            self.queue.locked().kick = true;
            self.queue_cv.notify_all();
        }
        let up = self.host_up.load(Ordering::SeqCst);
        format!(r#"{{"ok":true,"up":{up}}}"#).into_bytes()
    }

    /// A batch from the host this device follows, for the account it follows: applied through the launcher's own path in
    /// order; a new term, a gap or the host's word reads the list again from VRChat itself; notifications once each by VRChat's
    /// id (S12). Whether it was taken.
    fn received(&self, from: &orbiters_link::DeviceId, events: &Events) -> bool {
        let Some(ctl) = self.on() else { return false };
        let Some(device) = self.known(from) else { return false };
        let following = matches!(&*self.role.locked(), Role::Follow { host, user } if *host == device && *user == events.user);
        let stop = self.follow_stop.locked().clone().filter(|(_, user)| *user == events.user).map(|(s, _)| s);
        let (true, Some(stop)) = (following, stop) else { return false };
        let (resync, position) = {
            let mut p = self.position.locked();
            let (resync, next) = after(*p, events.term, events.seq, events.resync);
            *p = Some(next);
            (resync, next)
        };
        let _ = position;
        for message in events.m.iter().take(1024) {
            let first = notification_id(message).is_none_or(|id| self.notified.locked().first(id));
            if first {
                ctl.launcher_message_of(&stop, message);
            }
        }
        if let Some(up) = events.up {
            ctl.launcher_pipeline_says(&stop, up);
        }
        if resync {
            orbiters_core::log_info!("VRChat events: messages from the event host may be missing; the list is read again from VRChat"); // i18n: not shown (the log)
            ctl.launcher_resync_from_host(&stop);
        }
        true
    }

    /// A follower asks a turn before a VRChat call (`{"f": family}`), or says VRChat told it to wait (`{"wait": ms}`): a fair
    /// share each, bounded and rationed waits (S10).
    fn slot(&self, from: &orbiters_link::DeviceId, body: &[u8]) -> Vec<u8> {
        let refused = br#"{"w":null}"#.to_vec();
        if self.on().is_none() || !matches!(&*self.role.locked(), Role::Host { .. }) {
            return refused;
        }
        let Some(device) = self.known(from) else { return refused };
        let now = Instant::now();
        let participants = {
            let mut followers = self.followers.locked();
            followers.retain(|_, f| now.duration_since(f.renewed) < FOLLOW_LIFE);
            if !followers.contains_key(&device) {
                return refused;
            }
            followers.len() as u32 + 1
        };
        let Ok(asked) = serde_json::from_slice::<Value>(body) else { return refused };
        if let Some(wait) = asked["wait"].as_u64() {
            let mut waits = self.waits.locked();
            if waits.get(&device).is_none_or(|t| now.duration_since(*t) >= PEER_WAIT_EVERY) {
                waits.insert(device, now);
                orbiters_core::vrchat_api::host_told_to_wait(Duration::from_millis(wait).min(PEER_WAIT_MOST));
            }
            return br#"{"w":0}"#.to_vec();
        }
        let family = asked["f"].as_str().unwrap_or("other").chars().take(24).collect::<String>();
        // A device takes a family's turn at most once in as many seconds as there are devices sharing the budget.
        let share_every = Duration::from_secs(participants as u64);
        let wait = match self.turns.locked().get(&(device, family.clone())) {
            Some(t) if now.duration_since(*t) < share_every => share_every - now.duration_since(*t),
            _ => Duration::ZERO,
        };
        let wait = if wait.is_zero() { orbiters_core::vrchat_api::host_turn(&family) } else { wait };
        if wait.is_zero() {
            self.turns.locked().insert((device, family), now);
        }
        format!(r#"{{"w":{}}}"#, wait.as_millis().min(u64::MAX as u128)).into_bytes()
    }

    /// The host's pipeline said something: queued for its followers of this term (bounded: an overflow drops the oldest and
    /// makes every follower read the list again).
    pub(super) fn forward(&self, user: &str, item: Forward) {
        if self.followers.locked().is_empty() {
            return;
        }
        let Role::Host { user: hosted, term } = self.role.locked().clone() else { return };
        if hosted != user {
            return;
        }
        let mut q = self.queue.locked();
        if q.term != term {
            return;
        }
        if q.items.len() >= FORWARD_MOST {
            q.items.pop_front();
            drop(q);
            for f in self.followers.locked().values_mut() {
                f.resync = true;
            }
            q = self.queue.locked();
        }
        q.items.push_back(item);
        drop(q);
        self.queue_cv.notify_all();
    }

    /// The host's sender for one term: batches acknowledged by each follower; a failed delivery makes that follower read the
    /// list again with its next batch. Ends with the term.
    fn start_forwarding(self: &Arc<Self>, user: String, term: u64) {
        *self.queue.locked() = Queue { term, items: VecDeque::new(), kick: false };
        let share = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("vrchat-host-events".into()).spawn(move || loop {
            let Some(share) = share.upgrade() else { return };
            let (m, up, overflowed) = {
                let q = share.queue.locked();
                // At most a second between looks: a follower whose delivery failed gets its "read again" then.
                let (mut q, _) = share.queue_cv.wait_timeout_while_locked(q, Duration::from_secs(1), |q| q.term == term && q.items.is_empty() && !q.kick);
                if q.term != term {
                    return;
                }
                q.kick = false;
                take_batch(&mut q.items)
            };
            let now = Instant::now();
            let followers: Vec<(DeviceId, Follower)> = {
                let mut f = share.followers.locked();
                f.retain(|_, f| now.duration_since(f.renewed) < FOLLOW_LIFE);
                f.iter().filter(|(_, f)| f.term == term && f.user == user).map(|(d, f)| (*d, f.clone())).collect()
            };
            for (device, f) in followers {
                if m.is_empty() && up.is_none() && !overflowed && !f.resync {
                    continue;
                }
                // At delivery, again: still this term and account, still followed (S11).
                if !matches!(&*share.role.locked(), Role::Host { user: u, term: t } if *u == user && *t == term) {
                    return;
                }
                let batch = Events { v: 1, user: user.clone(), term, seq: f.seq + 1, m: m.clone(), up, resync: f.resync || overflowed };
                let Ok(body) = serde_json::to_vec(&batch) else { continue };
                let taken = matches!(share.call(&device, wire::HOST_EVENTS, &body, Duration::from_secs(5)), Some(Reply::Ok(b)) if b.as_ref() == OK);
                if let Some(f) = share.followers.locked().get_mut(&device).filter(|f| f.term == term) {
                    if taken {
                        f.seq += 1;
                        f.resync = false;
                    } else {
                        f.resync = true;
                    }
                }
            }
        });
    }

    /// Calls `peer` with `kind` (blocking, from a thread that is not the link's).
    fn call(&self, peer: &DeviceId, kind: orbiters_link::Kind, body: &[u8], wait: Duration) -> Option<Reply> {
        let to = link_id(peer)?;
        let link = self.link.locked().upgrade()?;
        let reply = link.block_on(|l| async move { tokio::time::timeout(wait, l.call(to, kind, body)).await });
        drop(link);
        reply.ok()?.ok()
    }
}

const OK: &[u8] = br#"{"ok":true}"#;
const NO: &[u8] = br#"{"ok":false}"#;

/// Whether VRChat across devices is switched on (with the link and My devices).
fn switched(ctl: &Shared) -> bool {
    let view = ctl.view();
    view.settings.experimental.device_link && view.settings.experimental.vrchat_devices && view.settings.devices.sync
}

impl Drop for Share {
    /// The share ends with its link (or its actor): a follower's launcher opens its own pipeline again, and this process paces
    /// alone again; a host's sender ends.
    fn drop(&mut self) {
        self.queue.locked().term = 0;
        self.queue_cv.notify_all();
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

/// Tests: the follower's pacing toward `host`, as `set_role` makes it (tests never set it process-wide).
#[cfg(test)]
pub(super) fn test_pace(share: &Arc<Share>, host: DeviceId, user: &str) -> impl orbiters_core::vrchat_api::SharedPace {
    HostPace { share: Arc::downgrade(share), host, user: user.to_string(), quiet_until: Mutex::new(None) }
}

/// The follower's pacing: a turn asked of the host before each call of that account's session.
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

// ---- The actor's part: each turn ------------------------------------------------------------------------------------------

/// What the actor gives a turn of the share.
pub(super) struct TurnOf<'a> {
    pub engine: &'a mut Engine,
    pub server: &'a mut dyn orbiters_sync::server::Server,
    pub now: u64,
    pub link_runs: bool,
    /// When the roster was last verified with Orbiters (the actor's last successful read of the log).
    pub verified: Option<Instant>,
    /// The roster (minus this device) with the names and platforms the others publish.
    pub roster: BTreeMap<DeviceId, Peer>,
}

impl Share {
    /// One turn of the actor (which alone owns the engine): the roster and its verification, consent of departed devices, the
    /// others' sign-ins, the lease, the role, asking for a session.
    pub(super) fn turn(self: &Arc<Self>, t: TurnOf<'_>) {
        let Some(ctl) = self.ctl() else { return };
        if !ctl.devices_current(self.generation, &self.fence, self.epoch) {
            self.cancel_transfers();
            return;
        }
        *self.server_now.locked() = (t.engine.time(t.now), Instant::now());
        let departed = {
            let mut roster = self.roster.locked();
            let departed = roster.keys().any(|d| !t.roster.contains_key(d));
            *roster = t.roster.clone();
            departed
        };
        if departed {
            self.cancel_transfers();
        }
        {
            let mut verified = self.verified.locked();
            *verified = t.verified;
        }
        self.verified_cv.notify_all();
        let ids: BTreeSet<String> = t.roster.keys().map(|d| d.to_string()).collect();
        let dropped = self.consents.locked().keep_only(&ids);
        if let Some(kept) = dropped {
            self.keep(kept, true);
        }
        self.retry_blocked();
        let user = ctl.vrchat_signed_in_now();
        let on = switched(&ctl);
        if !on {
            self.cancel_transfers();
        }
        if on {
            self.publish_state(t.engine, user.as_deref(), t.now);
        }
        self.read_others(t.engine);
        let vrchat_here = ctl.view().vrchat.running;
        let role = match (&user, on && t.link_runs && t.engine.ready()) {
            (Some(user), true) => self.lease_turn(t.engine, t.server, user, vrchat_here, t.now),
            _ => {
                self.goodbye(t.engine, t.server, t.now);
                Role::Alone
            }
        };
        self.set_role(&ctl, role);
        if on && t.link_runs && user.is_none() {
            self.maybe_ask(&ctl, t.engine);
        } else if user.is_some() {
            *self.ask_after.locked() = None;
            *self.request.locked() = None;
            self.shown.store(false, Ordering::SeqCst);
        }
    }

    /// A change of what is kept, kept before it holds (an Always) or before it shows as done (a revocation). A revocation that
    /// cannot be kept still holds here at once, and nothing is given to anyone until it is kept (S06).
    fn keep(&self, kept: Kept, revocation: bool) -> bool {
        match write_kept(&kept) {
            Ok(()) => {
                let mut c = self.consents.locked();
                c.kept = kept;
                c.blocked = None;
                true
            }
            Err(e) => {
                orbiters_core::log_warn!("VRChat: what your devices may use could not be kept ({e})", e = e); // i18n: not shown (the log)
                if revocation {
                    let mut c = self.consents.locked();
                    c.kept = kept.clone();
                    c.blocked = Some(kept);
                }
                false
            }
        }
    }

    /// A revocation not kept yet: tried again.
    fn retry_blocked(&self) {
        let blocked = self.consents.locked().blocked.clone();
        if let Some(kept) = blocked {
            self.keep(kept, true);
        }
    }

    /// This device's `vrcstate` item, when what it says changed or its life runs low (a renewal is a new body: S14).
    fn publish_state(&self, engine: &mut Engine, user: Option<&str>, now: u64) {
        if !engine.ready() {
            return;
        }
        let me = self.me.to_string();
        let signed_in = user.is_some();
        let t = engine.time(now);
        let held = engine.st.slots.iter().find(|(k, s)| k.starts_with("vrcstate/") && s.record.as_ref().is_some_and(|r| r.source == me) && s.writer == Some(self.me)).map(|(_, s)| (s.record.clone(), s.expires_at));
        let same = held.as_ref().and_then(|(r, _)| r.as_ref()).is_some_and(|r| r.body["in"].as_bool() == Some(signed_in) && r.body["user"].as_str() == user);
        let fresh = held.as_ref().is_some_and(|(_, exp)| exp.saturating_sub(t) > STATE_RENEW_LEFT);
        let waiting = engine.st.outbox.iter().any(|p| p.kind == STATE_KIND && p.source == me);
        if (same && fresh) || waiting {
            return;
        }
        let since = if same { held.and_then(|(r, _)| r?.body["since"].as_u64()).unwrap_or(t) } else { t };
        let body = json!({ "in": signed_in, "user": user, "since": since, "r": Engine::op_id() });
        if let Err(f) = engine.write(&Engine::op_id(), STATE_KIND, &me, body, false, STATE_TTL_MS, now) {
            orbiters_core::log_warn!("VRChat: this device's sign-in could not be told to your devices ({f})", f = f); // i18n: not shown (the log)
        }
    }

    fn read_others(&self, engine: &Engine) {
        let t = engine.time(super::unix_ms());
        let others = engine
            .st
            .slots
            .iter()
            .filter(|(k, s)| k.starts_with("vrcstate/") && s.expires_at > t)
            .filter_map(|(_, s)| {
                let r = s.record.as_ref()?;
                let writer = s.writer?;
                // Each device about itself only.
                (writer.to_string() == r.source && writer != self.me && !r.deleted)
                    .then(|| (writer, (r.body["in"].as_bool().unwrap_or(false), r.body["user"].as_str().map(str::to_string), r.body["since"].as_u64().unwrap_or(0))))
            })
            .collect();
        *self.others.locked() = others;
    }

    /// The lease of `user`'s account as held now.
    pub(super) fn lease_of(engine: &Engine, user: &str, now: u64) -> Option<Lease> {
        let source = format!("vrchat:{user}");
        let t = engine.time(now);
        engine.st.slots.iter().filter(|(k, _)| k.starts_with("vrchost/")).find_map(|(_, s)| {
            let r = s.record.as_ref().filter(|r| r.source == source)?;
            let host: DeviceId = r.body["host"].as_str()?.parse().ok()?;
            if s.writer != Some(host) {
                return None;
            }
            let alive = !r.deleted && s.expires_at > t;
            Some(Lease { host, vrchat_running: r.body["vrchat"].as_bool().unwrap_or(false), alive, left_ms: s.expires_at.saturating_sub(t) })
        })
    }

    fn lease_turn(self: &Arc<Self>, engine: &mut Engine, server: &mut dyn orbiters_sync::server::Server, user: &str, vrchat_here: bool, now: u64) -> Role {
        let roster: BTreeSet<DeviceId> = self.roster.locked().keys().copied().collect();
        let lease = Self::lease_of(engine, user, now);
        let source = format!("vrchat:{user}");
        // A claim or a renewal: a new body each time, so that its life is extended even when nothing else changed (S14).
        let claim = |engine: &mut Engine, server: &mut dyn orbiters_sync::server::Server| {
            let body = json!({ "host": self.me.to_string(), "vrchat": vrchat_here, "r": Engine::op_id() });
            if engine.write(&Engine::op_id(), LEASE_KIND, &source, body, false, LEASE_TTL_MS, now).is_ok() {
                let _ = engine.flush(server, now);
            }
        };
        let hosting = |role: &Role| match role {
            Role::Host { user: u, term } if u == user => Role::Host { user: user.to_string(), term: *term },
            _ => Role::Host { user: user.to_string(), term: random_u64() },
        };
        let current = self.role.locked().clone();
        match lease_step(lease.as_ref(), &self.me, vrchat_here, &roster) {
            LeaseStep::Hold { renew } => {
                if renew {
                    claim(engine, server);
                }
                hosting(&current)
            }
            LeaseStep::Claim => {
                claim(engine, server);
                let _ = engine.sync(server, now);
                match Self::lease_of(engine, user, now) {
                    Some(l) if l.alive && l.host == self.me => hosting(&current),
                    _ => Role::Alone,
                }
            }
            LeaseStep::Follow(host) => {
                if !self.direct(&host) {
                    return Role::Alone;
                }
                let body = json!({ "follow": user }).to_string();
                let said = match self.call(&host, wire::HOST_EVENTS, body.as_bytes(), Duration::from_secs(3)) {
                    Some(Reply::Ok(b)) => serde_json::from_slice::<Value>(&b).ok(),
                    _ => None,
                };
                match said {
                    Some(v) if v["ok"] == true => {
                        if let (Some(up), Some((stop, _))) = (v["up"].as_bool(), self.follow_stop.locked().clone()) {
                            if let Some(ctl) = self.ctl() {
                                ctl.launcher_pipeline_says(&stop, up);
                            }
                        }
                        Role::Follow { host, user: user.to_string() }
                    }
                    _ => Role::Alone,
                }
            }
        }
    }

    /// A host that stops being one (signed out of VRChat, a switch off) says goodbye: the others take over at once.
    fn goodbye(&self, engine: &mut Engine, server: &mut dyn orbiters_sync::server::Server, now: u64) {
        let Role::Host { user, .. } = self.role.locked().clone() else { return };
        if !engine.ready() {
            return;
        }
        let source = format!("vrchat:{user}");
        if Self::lease_of(engine, &user, now).is_some_and(|l| l.alive && l.host == self.me) && engine.write(&Engine::op_id(), LEASE_KIND, &source, json!({ "host": self.me.to_string() }), true, LEASE_TTL_MS, now).is_ok() {
            let _ = engine.flush(server, now);
        }
    }

    /// The role changes: subscriptions and the queue of the role before end first (S11), then the sender, the shared pacing and
    /// the launcher's pipeline follow.
    pub(super) fn set_role(self: &Arc<Self>, ctl: &Shared, role: Role) {
        let before = self.role.locked().clone();
        if before == role {
            return;
        }
        self.followers.locked().clear();
        self.turns.locked().clear();
        {
            let mut q = self.queue.locked();
            q.term = 0;
            q.items.clear();
        }
        self.queue_cv.notify_all();
        *self.position.locked() = None;
        *self.role.locked() = role.clone();
        orbiters_core::log_info!("VRChat events: {what}", what = match &role { // i18n: not shown (the log)
            Role::Alone => "this device's own pipeline",          // i18n: not shown (the log)
            Role::Host { .. } => "this device holds them for your devices", // i18n: not shown (the log)
            Role::Follow { .. } => "from another of your devices",    // i18n: not shown (the log)
        });
        if let Role::Host { user, term } = &role {
            self.start_forwarding(user.clone(), *term);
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
        ctl.launcher_events_moved();
    }

    /// The pipeline the launcher opens for `user`: the host's (this device follows it: true), or its own.
    pub(super) fn follows(&self, user: &str, stop: &Arc<AtomicBool>) -> bool {
        let following = matches!(&*self.role.locked(), Role::Follow { user: u, .. } if u == user);
        if following {
            *self.follow_stop.locked() = Some((stop.clone(), user.to_string()));
            *self.position.locked() = None;
        }
        following
    }

    /// With no session here and the person not having signed out here: the devices reached directly are asked, the event host
    /// first.
    fn maybe_ask(self: &Arc<Self>, ctl: &Shared, engine: &Engine) {
        let login = ctl.view().vrchat_login.clone();
        if !login.allowed || login.busy || !login.methods.is_empty() || login.user.is_some() || login.restoring || login.waiting || self.consents.locked().kept.no_asking {
            return;
        }
        if self.ask_after.locked().is_some_and(|t| Instant::now() < t) || self.asking.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut peers: Vec<DeviceId> = self.roster.locked().keys().copied().filter(|d| self.direct(d)).collect();
        if peers.is_empty() {
            self.asking.store(false, Ordering::SeqCst);
            return;
        }
        let last = login.known.as_ref().map(|u| u.id.clone());
        if let Some(Lease { host, .. }) = last.as_deref().and_then(|u| Self::lease_of(engine, u, super::unix_ms())) {
            peers.sort_by_key(|d| *d != host);
        }
        *self.ask_after.locked() = Some(Instant::now() + ASK_AGAIN);
        // One request while it waits for answers (a "This time" is for it alone, S02).
        let request = {
            let mut r = self.request.locked();
            if r.as_ref().is_none_or(|(_, at)| at.elapsed() >= PROMPT_LIFE) {
                *r = Some((random_hex(), Instant::now()));
            }
            r.as_ref().map(|(id, _)| id.clone()).unwrap_or_default()
        };
        // What it starts from: the Orbiters identity and the session's version (S04).
        let (epoch, version) = (ctl.identity_epoch(), ctl.vrchat_session_version());
        let secret = engine.key().to_bytes();
        let share = self.clone();
        let ctl = ctl.clone();
        let spawned = std::thread::Builder::new().name("vrchat-handover".into()).spawn(move || {
            share.ask_round(&ctl, &secret, last, request, peers, epoch, version);
            share.asking.store(false, Ordering::SeqCst);
        });
        if spawned.is_err() {
            self.asking.store(false, Ordering::SeqCst);
        }
    }

    /// Asks `peers` in turn; the first session given (of the account expected) is taken through the sign-in's own path, bound
    /// to the identity and session version it started from. The line names the device being asked, for [`ASK_SHOWN`] at most.
    #[allow(clippy::too_many_arguments)]
    fn ask_round(self: &Arc<Self>, ctl: &Shared, secret: &[u8; 32], last: Option<String>, request: String, peers: Vec<DeviceId>, epoch: u64, version: u64) {
        let say = !self.shown.swap(true, Ordering::SeqCst);
        let line = self.line.fetch_add(1, Ordering::SeqCst) + 1;
        if say {
            // Its own deadline, whoever is asked and however long they take (S16).
            let (share, ctl2) = (Arc::downgrade(self), ctl.clone());
            std::thread::spawn(move || {
                std::thread::sleep(ASK_SHOWN);
                if share.upgrade().is_some_and(|s| s.line.load(Ordering::SeqCst) == line) {
                    ctl2.vrchat_from_device(None);
                }
            });
        }
        let started = Instant::now();
        let mut waiting = false;
        for peer in peers {
            if self.on().is_none() || ctl.vrchat_signed_in_now().is_some() || ctl.identity_epoch() != epoch {
                break;
            }
            if say && started.elapsed() < ASK_SHOWN && self.line.load(Ordering::SeqCst) == line {
                ctl.vrchat_from_device(Some(self.name_of(&peer)));
            }
            let body = serde_json::to_vec(&Ask { v: 1, last: last.clone(), request: request.clone() }).unwrap_or_default();
            let answer = match self.call(&peer, wire::SESSION_ASK, &body, ASK_WAIT) {
                Some(Reply::Ok(b)) => serde_json::from_slice::<Answer>(&b).ok(),
                _ => None,
            };
            let Some(Answer::Given { sealed, user }) = answer else {
                waiting |= answer == Some(Answer::Asked);
                continue;
            };
            if last.as_ref().is_some_and(|l| *l != user) {
                continue;
            }
            let Some(plain) = unb64(&sealed).and_then(|s| open(secret, &binding(&self.ctx, &peer, &self.me, &request), &s)) else { continue };
            let Some(handed) = Handed::from_bytes(&plain) else { continue };
            drop(plain);
            // Still the same owner, still asking (S04, S07).
            if self.on().is_none() || ctl.identity_epoch() != epoch || self.consents.locked().kept.no_asking {
                break;
            }
            if ctl.vrchat_command_handed(handed, user, version, epoch) {
                *self.request.locked() = None;
                return;
            }
        }
        if !waiting {
            *self.ask_after.locked() = Some(Instant::now() + ASK_QUIET);
        }
        if say {
            let left = ASK_SHOWN.saturating_sub(started.elapsed());
            std::thread::sleep(left);
            if self.line.load(Ordering::SeqCst) == line {
                ctl.vrchat_from_device(None);
            }
        }
    }

    /// A device that asked its person, who said yes, tells this one: ask again now.
    pub(super) fn nudged(&self) {
        *self.ask_after.locked() = None;
        self.shown.store(false, Ordering::SeqCst);
        (self.wake)();
    }

    /// The person's answer to the question `id` (pressed in My devices): an Always is kept before it holds; a failure is said.
    pub(super) fn answer(self: &Arc<Self>, id: u64, consent: Consent) {
        let Some(ctl) = self.on() else { return };
        let answered = self.consents.locked().answer(id, consent, Instant::now());
        let Some((question, kept)) = answered else { return };
        if consent == Consent::No {
            self.cancel_transfers();
        }
        if let Some(kept) = kept {
            if !self.keep(kept, false) {
                ctl.notify(NoticeKind::Warning, tr("N4N0 could not keep this answer, so nothing was given: the device asks again."));
                return;
            }
        }
        if consent != Consent::No {
            if let Ok(id) = question.device.parse::<DeviceId>() {
                let share = self.clone();
                std::thread::spawn(move || {
                    if let (Some(to), Some(link)) = (link_id(&id), share.link.locked().upgrade()) {
                        let _ = link.block_on(|l| async move { tokio::time::timeout(Duration::from_secs(5), l.notify(to, wire::SESSION_ASK, b"nudge")).await });
                    }
                });
            }
        }
    }

    /// "Always" taken back for a device: whatever is being given to it is cut first, then the revocation is kept (S05, S06).
    pub(super) fn revoke(&self, device: &str) {
        let proposed = {
            let _last = self.give_lock.locked();
            self.cancel_transfers();
            self.consents.locked().revoke(device)
        };
        if let Some(kept) = proposed {
            if !self.keep(kept, true) {
                if let Some(ctl) = self.ctl() {
                    ctl.notify(NoticeKind::Warning, tr("N4N0 could not keep that change: no device gets your VRChat sign-in until it can."));
                }
            }
        }
    }

    /// The questions up for the person, and the (device, account) pairs allowed always: for the view.
    pub(super) fn view(&self) -> (Vec<Question>, BTreeSet<(String, String)>, bool) {
        let mut c = self.consents.locked();
        c.prune(Instant::now());
        (c.asks.clone(), c.kept.always.clone(), c.blocked.is_some())
    }

    /// Each new question told once: a system notification (the tray, with the window closed) and a notice in the window.
    pub(super) fn tell(&self) {
        let Some(ctl) = self.on() else { return };
        let (asks, _, _) = self.view();
        for q in asks {
            if !self.told.locked().insert(q.id) {
                continue;
            }
            let device = q.device.parse::<DeviceId>().ok();
            let name = device.map(|d| self.name_of(&d)).unwrap_or_default();
            let code = device.map(|d| code_of(&d)).unwrap_or_default();
            let title = fill(&tr("Let {device} ({code}) use your VRChat sign-in?"), &[("device", &name), ("code", &code)]);
            let text = tr("Answer in N4N0, Settings, My devices: Always, This time or No.");
            let _ = crate::system_notice::here() && crate::system_notice::show(&title, text).map_err(|e| orbiters_core::log_warn!("VRChat: the notification was not shown ({e})", e = e)).is_ok(); // i18n: not shown (the log)
            ctl.notify(NoticeKind::Info, format!("{title} {text}"));
        }
    }

    /// Tests: a request of `kind` to `peer` over this share's link (a hostile peer's own requests).
    #[cfg(test)]
    pub(super) fn call_for_tests(&self, peer: &DeviceId, kind: orbiters_link::Kind, body: &[u8]) -> Option<Reply> {
        self.call(peer, kind, body, Duration::from_secs(5))
    }

    /// Tests: how many devices follow this one now.
    #[cfg(test)]
    pub(super) fn followers_for_tests(&self) -> usize {
        self.followers.locked().len()
    }

    /// Tests: where the follower's stream stands.
    #[cfg(test)]
    pub(super) fn position_for_tests(&self) -> Option<Position> {
        *self.position.locked()
    }
}

// ---- The service's side -----------------------------------------------------------------------------------------------------

/// What this device knows of the member's other devices when a session ends here.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Around {
    /// How many of the member's other devices say they are signed in to the same VRChat account (none: not known).
    pub others_signed_in: Option<usize>,
    pub others: Option<usize>,
    /// Another device said it signed in to that account this many seconds before (by the server's clock as each estimated it:
    /// a diagnostic, never a decision).
    pub other_signed_in_s_before: Option<u64>,
    pub role: &'static str,
}

impl Controller {
    /// Every end of a VRChat session here, told to the diagnostics (always on; nothing personal).
    pub(super) fn start_vrchat_diagnostics(self: &Shared) {
        let weak = Arc::downgrade(self);
        orbiters_core::vrchat_api::set_session_end_sink(Some(Arc::new(move |end: &SessionEnd| {
            let around = weak.upgrade().map(|c| c.vrchat_around(end.user.as_deref())).unwrap_or_default();
            record_end(end, &around);
        })));
    }

    fn vrchat_around(&self, user: Option<&str>) -> Around {
        let Some(share) = self.devices_share() else { return Around { role: "alone", ..Around::default() } };
        // The same account's sign-ins only (S18).
        let others: Vec<(bool, u64)> = share.others.locked().values().filter(|(_, u, _)| u.as_deref() == user && user.is_some()).map(|(s, _, since)| (*s, *since)).collect();
        let (server_then, at) = *share.server_now.locked();
        let server_now = server_then + at.elapsed().as_millis() as u64;
        let before = others.iter().filter(|(signed_in, _)| *signed_in).filter_map(|(_, since)| server_now.checked_sub(*since)).min().map(|ms| ms / 1000);
        let role = match &*share.role.locked() {
            Role::Alone => "alone",
            Role::Host { .. } => "host",
            Role::Follow { .. } => "follower",
        };
        let all = share.others.locked().len();
        Around { others_signed_in: Some(others.iter().filter(|(s, _)| *s).count()), others: Some(all), other_signed_in_s_before: before.filter(|s| *s <= 3600), role }
    }

    /// Whether this device follows another's events for `user`.
    pub(super) fn vrchat_following(&self, user: &str) -> bool {
        self.devices_share().is_some_and(|s| matches!(&*s.role.locked(), Role::Follow { user: u, .. } if u == user))
    }

    /// The launcher's pipeline for `user`: the event host's stand-in when this device follows one (true), else its own.
    pub(super) fn vrchat_follows(&self, user: &str, stop: &Arc<AtomicBool>) -> bool {
        self.devices_share().is_some_and(|s| s.follows(user, stop))
    }

    /// The pipeline's message of `user`'s account, for this device's followers when it is that account's host.
    pub(super) fn vrchat_forward(&self, user: &str, message: &str) {
        if let Some(share) = self.devices_share() {
            share.forward(user, Forward::Message(message.to_string()));
        }
    }

    pub(super) fn vrchat_forward_up(&self, user: &str, up: bool, missed: bool) {
        if let Some(share) = self.devices_share() {
            share.host_up.store(up, Ordering::SeqCst);
            share.forward(user, Forward::Up(up));
            if missed {
                share.forward(user, Forward::Resync);
            }
        }
    }

    /// "Getting your sign-in from <device>…" (or nothing): for whom VRChat's status is now.
    pub(super) fn vrchat_from_device(&self, device: Option<String>) {
        let Some(stamp) = self.vrchat_now() else { return };
        self.publish_login(&stamp, |st, _| st.from_device = device);
    }

    /// The session here was given to another device: shown as shared from now on.
    pub(super) fn vrchat_shared_now(&self) {
        let Some(stamp) = self.vrchat_now() else { return };
        self.publish_login(&stamp, |st, rt| st.shared = st.user.is_some() && rt.gate.shared());
    }

    /// Whatever is being given to the member's other devices stops (a sign-out here).
    pub(super) fn vrchat_cancel_transfers(&self) {
        if let Some(share) = self.devices_share() {
            share.cancel_transfers();
        }
    }

    /// Whose devices' preference a sign-in or sign-out here is (the Orbiters account, this device's key, the devices' log),
    /// taken when it is pressed: only while VRChat across devices is switched on (S07: else nothing of it is written).
    pub(super) fn vrchat_devices_scope(&self) -> Option<Scope> {
        let ctl_view = self.view();
        if !(ctl_view.settings.experimental.device_link && ctl_view.settings.experimental.vrchat_devices && ctl_view.settings.devices.sync) {
            return None;
        }
        if let Some(share) = self.devices_share() {
            return Some(share.scope.clone());
        }
        let (account, device, genesis) = self.devices_vrchat_scope()?;
        Some(Scope { account, device, genesis })
    }

    /// A sign-out here: this device stops taking the others' sessions, kept now (before the session is forgotten). Nothing when
    /// the switch is off.
    pub(super) fn vrchat_refuse_asks(&self, scope: Option<&Scope>) -> Result<(), String> {
        let Some(scope) = scope else { return Ok(()) };
        self.vrchat_set_no_asking(scope, true)
    }

    /// The person's own sign-in here: this device may take the others' sessions again.
    pub(super) fn vrchat_allow_asks(&self, scope: Option<&Scope>) {
        if let Some(scope) = scope {
            let _ = self.vrchat_set_no_asking(scope, false);
        }
    }

    /// Whether this device stopped taking the others' sessions (read now, from what is kept).
    pub(super) fn vrchat_asks_refused(&self, scope: Option<&Scope>) -> bool {
        scope.is_some_and(|s| read_kept(s).no_asking)
    }

    fn vrchat_set_no_asking(&self, scope: &Scope, no: bool) -> Result<(), String> {
        let share = self.devices_share().filter(|s| s.scope == *scope);
        let mut kept = match &share {
            Some(s) => s.consents.locked().kept.clone(),
            None => read_kept(scope),
        };
        if kept.no_asking == no {
            return Ok(());
        }
        kept.no_asking = no;
        write_kept(&kept)?;
        if let Some(s) = share {
            s.consents.locked().kept.no_asking = no;
        }
        Ok(())
    }

    /// Windows' (and the tray's) notification of an invite, a request or a boop that arrived for the VRChat account shown: once
    /// per device and VRChat notification id, whatever way it came (VRChat's pipeline, the event host, another device's
    /// mailbox); those on show when this run started are not told (S17). Only with VRChat across devices switched on.
    pub(super) fn vrchat_arrivals(&self, published: &crate::state::Snapshot) {
        if !(published.settings.experimental.vrchat_devices && published.settings.experimental.device_link && published.settings.devices.sync) {
            return;
        }
        let orbiters_core::launcher::Source::SignedIn { user_id, .. } = &published.launcher.source else { return };
        let mut fresh = Vec::new();
        {
            let mut rt = self.devices.locked();
            let first = rt.arrivals.as_ref().is_none_or(|(u, _)| u != user_id);
            if first {
                rt.arrivals = Some((user_id.clone(), BTreeSet::new()));
            }
            let Some((_, seen)) = rt.arrivals.as_mut() else { return };
            for invite in &published.launcher.invites {
                if seen.insert(invite.id.clone()) && !first {
                    fresh.push(match invite.kind {
                        orbiters_core::launcher::InviteKind::Invite => fill(&tr("{name} invites you"), &[("name", &clean_name(&invite.from_name))]),
                        orbiters_core::launcher::InviteKind::Request => fill(&tr("{name} asks you for an invite"), &[("name", &clean_name(&invite.from_name))]),
                    });
                }
            }
            for boop in &published.launcher.boops {
                if seen.insert(boop.id.clone()) && !first {
                    fresh.push(fill(&tr("{name} booped you"), &[("name", &clean_name(&boop.from_name))]));
                }
            }
            while seen.len() > NOTIFIED_MOST {
                let Some(oldest) = seen.iter().next().cloned() else { break };
                seen.remove(&oldest);
            }
        }
        for title in fresh {
            let _ = crate::system_notice::here() && crate::system_notice::show(&title, tr("Answer it in N4N0.")).map_err(|e| orbiters_core::log_warn!("VRChat: the notification was not shown ({e})", e = e)).is_ok(); // i18n: not shown (the log)
        }
    }
}

/// The diagnostics file: one writer at a time (S13).
static ENDS_LOCK: Mutex<()> = Mutex::new(());

/// A session's end: the log, and a line of `<logs>/vrchat-session-ends.jsonl` (tests: kept in memory).
fn record_end(end: &SessionEnd, around: &Around) {
    let line = json!({
        "at": super::unix_ms() / 1000,
        "call": end.call,
        "status": end.status,
        "class": end.class,
        "signed_in_for_s": end.signed_in_for_s,
        "origin": end.origin,
        "devices": around,
    });
    orbiters_core::log_info!("VRChat session ended: {line}", line = line); // i18n: not shown (the log)
    #[cfg(test)]
    ENDS.lock().unwrap().push(line.clone());
    if cfg!(test) {
        return;
    }
    append_capped(&orbiters_core::paths::logs_dir().join("vrchat-session-ends.jsonl"), &line.to_string(), ENDS_MOST);
}

/// Appends `line` to `path` only while the file stays under `cap` bytes: past it, the file is moved to `<path>.1` (one older
/// copy); when that cannot be done (the older copy held, a folder there), nothing is appended (S13). Whether it was written.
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
