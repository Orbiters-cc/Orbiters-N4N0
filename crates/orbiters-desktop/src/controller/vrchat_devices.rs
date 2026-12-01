//! VRChat across the member's own devices (sync 1130, stream S; `night-1119/sync-1130/S.md`, its reviews `REVIEW-S.md` and
//! `VERIFY-S.md`).
//!
//! 1. **Diagnostics, always** (whatever the switches say): every end of a signed-in VRChat session here is told by the API
//!    client (`orbiters_core::vrchat_api::SessionEnd`) and written to the log and to `<logs>/vrchat-session-ends.jsonl` (hard
//!    size cap at each append), with what this device knows of the member's other devices signed in to the same account.
//! 2. **Hand-over** and 3. **one event host**: only with Orbiters' device gate, `experimental.device_link` and
//!    `experimental.vrchat_devices` on (the last two off and not in Settings).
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
const FOLLOW_LIFE: Duration = Duration::from_secs(3 * 60);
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

/// What the host sends a follower: one batch, sequenced in the host's session (term), for one VRChat account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Events {
    pub v: u8,
    pub user: String,
    pub term: u64,
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub m: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resync: bool,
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

// ---- The store: grants and refusals (round 3 S06/S07) --------------------------------------------------------------------------

/// Whose store this is: the Orbiters account, this device's key, the devices' log (its genesis).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Scope {
    pub account: String,
    pub device: String,
    pub genesis: String,
}

/// A grant for (device key, VRChat account): allowed always, or taken back (a tombstone, kept: never mere absence).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Grant {
    Always,
    Revoked,
}

/// What is kept: versioned, written whole and atomically by one writer at a time, read back after every write.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Kept {
    pub scope: Scope,
    pub version: u64,
    /// `"<device>|<vrchat account>"` → grant.
    #[serde(default)]
    pub grants: BTreeMap<String, Grant>,
    /// This device does not take the others' sessions (the person signed out here, or reset the store).
    #[serde(default)]
    pub no_asking: bool,
}

impl Kept {
    pub(super) fn always(&self, device: &str, user: &str) -> bool {
        self.grants.get(&grant_key(device, user)) == Some(&Grant::Always)
    }
}

pub(super) fn grant_key(device: &str, user: &str) -> String {
    format!("{device}|{user}")
}

/// One writer at a time for every store of this process.
static STORE_LOCK: Mutex<()> = Mutex::new(());

#[cfg_attr(test, allow(dead_code))]
const KEPT_ENTROPY: &[u8] = b"Orbiters.N4N0 VRChat across devices";

#[cfg_attr(test, allow(dead_code))]
fn kept_file(account: &str) -> PathBuf {
    let safe: String = account.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    orbiters_core::paths::local_data_root().join(format!("vrchat-devices-{safe}.bin"))
}

/// Tests: the store in memory (never the person's folders), devices whose writes fail and whose reads fail.
#[cfg(test)]
pub(super) static KEPT: Mutex<BTreeMap<String, Kept>> = Mutex::new(BTreeMap::new());
#[cfg(test)]
pub(super) static FAIL_KEPT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
#[cfg(test)]
pub(super) static UNREADABLE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// The raw read: `Ok(None)` nothing there yet, `Err` unreadable.
fn read_raw(scope: &Scope) -> Result<Option<Kept>, String> {
    #[cfg(test)]
    {
        if UNREADABLE.lock().unwrap().contains(&scope.device) {
            return Err("unreadable".into()); // i18n: not shown (tests)
        }
        Ok(KEPT.lock().unwrap().get(&format!("{}/{}", scope.account, scope.device)).cloned())
    }
    #[cfg(not(test))]
    orbiters_core::sealed::read::<Kept>(&kept_file(&scope.account), KEPT_ENTROPY).map_err(|e| format!("{e:#}"))
}

fn write_raw(kept: &Kept) -> Result<(), String> {
    #[cfg(test)]
    {
        if FAIL_KEPT.lock().unwrap().contains(&kept.scope.device) {
            return Err("the disk refused".into()); // i18n: not shown (tests)
        }
        KEPT.lock().unwrap().insert(format!("{}/{}", kept.scope.account, kept.scope.device), kept.clone());
        // A whole new file replaces one that could not be read.
        UNREADABLE.lock().unwrap().remove(&kept.scope.device);
        Ok(())
    }
    #[cfg(not(test))]
    orbiters_core::sealed::write(&kept_file(&kept.scope.account), kept, KEPT_ENTROPY).map_err(|e| format!("{e:#}"))
}

/// The store for `scope`: nothing there is an empty store; another key's or log's is not this one's (empty: its grants are
/// not ours); unreadable is an error (fail closed).
pub(super) fn load(scope: &Scope) -> Result<Kept, String> {
    let empty = Kept { scope: scope.clone(), ..Kept::default() };
    Ok(read_raw(scope)?.filter(|k| k.scope == *scope).unwrap_or(empty))
}

/// One change of the store: under the one writer, the newest store re-read, the change applied, the version raised, written
/// atomically and read back; anything else is an error and nothing is assumed changed.
pub(super) fn mutate(scope: &Scope, change: impl FnOnce(&mut Kept)) -> Result<Kept, String> {
    let _one = STORE_LOCK.locked();
    let mut kept = load(scope)?;
    change(&mut kept);
    kept.version += 1;
    write_raw(&kept)?;
    match read_raw(scope)? {
        Some(back) if back == kept => Ok(kept),
        _ => Err("what was written does not read back".into()), // i18n: not shown (the log)
    }
}

/// The store reset by the person (it could not be read): every grant gone, and this device takes nothing until a sign-in here.
pub(super) fn reset(scope: &Scope) -> Result<Kept, String> {
    let _one = STORE_LOCK.locked();
    let kept = Kept { scope: scope.clone(), version: 1, grants: BTreeMap::new(), no_asking: true };
    write_raw(&kept)?;
    match read_raw(scope)? {
        Some(back) if back == kept => Ok(kept),
        _ => Err("what was written does not read back".into()), // i18n: not shown (the log)
    }
}

// ---- A revocation's intent (round 4) ------------------------------------------------------------------------------------------

/// Before a revocation is written, its intent is marked by another means than the store (plain files, two places: beside the
/// store in the local folder, and in the roaming settings folder), and the mark is removed only once the store reads the revocation back. A start that
/// finds a mark knows a revocation may have been lost: every Always is taken back and the person is asked again.
#[cfg(test)]
pub(super) static MARKS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
/// Tests: devices whose marks cannot be written.
#[cfg(test)]
pub(super) static FAIL_MARK: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

#[cfg_attr(test, allow(dead_code))]
fn mark_files(scope: &Scope) -> [PathBuf; 2] {
    let safe = |t: &str| -> String { t.chars().filter(|c| c.is_ascii_alphanumeric()).take(24).collect() };
    let name = format!("vrchat-devices-{}-{}.revoking", safe(&scope.account), safe(&scope.device));
    [orbiters_core::paths::local_data_root().join(&name), orbiters_core::paths::config_dir().join(&name)]
}

/// Marks the intent: whether at least one mark was written.
fn mark_set(scope: &Scope) -> bool {
    #[cfg(test)]
    {
        if FAIL_MARK.lock().unwrap().contains(&scope.device) {
            return false;
        }
        MARKS.lock().unwrap().insert(format!("{}/{}", scope.account, scope.device));
        true
    }
    #[cfg(not(test))]
    {
        let mut any = false;
        for f in mark_files(scope) {
            let _ = f.parent().map(std::fs::create_dir_all);
            any |= std::fs::write(&f, scope.genesis.as_bytes()).is_ok() && f.is_file();
        }
        any
    }
}

fn mark_clear(scope: &Scope) {
    #[cfg(test)]
    MARKS.lock().unwrap().remove(&format!("{}/{}", scope.account, scope.device));
    #[cfg(not(test))]
    for f in mark_files(scope) {
        let _ = std::fs::remove_file(f);
    }
}

fn marked(scope: &Scope) -> bool {
    #[cfg(test)]
    {
        MARKS.lock().unwrap().contains(&format!("{}/{}", scope.account, scope.device))
    }
    #[cfg(not(test))]
    mark_files(scope).iter().any(|f| f.exists())
}

/// Whether a mark can be written here now (written and removed): without it a revocation could not be kept safe across a
/// restart, so nothing is given or taken.
fn mark_works(scope: &Scope) -> bool {
    #[cfg(test)]
    {
        !FAIL_MARK.lock().unwrap().contains(&scope.device)
    }
    #[cfg(not(test))]
    {
        let probe = Scope { device: format!("{}probe", scope.device), ..scope.clone() };
        let ok = mark_set(&probe);
        mark_clear(&probe);
        ok
    }
}

/// Every Always taken back (the person is asked again).
fn revoke_all(k: &mut Kept) {
    k.grants.values_mut().for_each(|g| *g = Grant::Revoked);
}

/// How long the background waits between tries of a revocation not kept yet.
const KEEP_AGAIN: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 2_000 });

// ---- Consent (pure) -------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decision {
    Always,
    Once,
    AskThePerson,
    Refuse,
}

/// A question up for the person: one device's one request, for one VRChat account; its id is random.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Question {
    pub id: String,
    pub device: String,
    pub request: String,
    pub user: String,
    pub user_name: String,
    pub code: String,
    /// The session is another app's (VRCX's): Sign out everywhere does not end it.
    pub borrowed: bool,
    pub at: Instant,
}

/// The consent of one account: the store as last read (none: unreadable, fail closed), and what holds in this run only.
#[derive(Debug, Default)]
pub(super) struct Consents {
    pub kept: Option<Kept>,
    once: VecDeque<(String, String, String, Instant)>,
    no: VecDeque<(String, Instant)>,
    pub asks: VecDeque<Question>,
}

impl Consents {
    fn prune(&mut self, now: Instant) {
        self.asks.retain(|q| now.duration_since(q.at) < PROMPT_LIFE);
        self.once.retain(|(.., at)| now.duration_since(*at) < PROMPT_LIFE);
        self.no.retain(|(_, at)| now.duration_since(*at) < NO_LIFE);
        while self.asks.len() > QUESTIONS_MOST {
            self.asks.pop_front();
        }
        while self.once.len() > QUESTIONS_MOST {
            self.once.pop_front();
        }
        while self.no.len() > QUESTIONS_MOST {
            self.no.pop_front();
        }
    }

    /// What `device`'s `request` for `user`'s session gets now; one not yet answered is put to the person (once a request).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn decide(&mut self, device: &str, request: &str, user: &str, user_name: &str, code: &str, borrowed: bool, conflict: bool, now: Instant) -> Decision {
        self.prune(now);
        let Some(kept) = &self.kept else { return Decision::Refuse };
        if conflict {
            return Decision::Refuse;
        }
        if kept.always(device, user) {
            return Decision::Always;
        }
        if let Some(i) = self.once.iter().position(|(d, r, u, _)| d == device && r == request && u == user) {
            self.once.remove(i);
            return Decision::Once;
        }
        if self.no.iter().any(|(d, _)| d == device) {
            return Decision::Refuse;
        }
        if !self.asks.iter().any(|q| q.device == device && q.request == request && q.user == user) {
            self.asks.retain(|q| q.device != device);
            self.asks.push_back(Question { id: random_hex(), device: device.into(), request: request.into(), user: user.into(), user_name: user_name.into(), code: code.into(), borrowed, at: now });
        }
        self.prune(now);
        Decision::AskThePerson
    }

    /// Whether what was decided still holds (in the giving section).
    pub(super) fn still(&self, device: &str, user: &str, decision: Decision) -> bool {
        let Some(kept) = &self.kept else { return false };
        match decision {
            Decision::Always => kept.always(device, user),
            Decision::Once => !self.no.iter().any(|(d, _)| d == device) && kept.grants.get(&grant_key(device, user)) != Some(&Grant::Revoked),
            _ => false,
        }
    }

    /// The question pressed: only when its id, the code and the account shown are all the live question's.
    pub(super) fn take(&mut self, id: &str, code: &str, account: &str, now: Instant) -> Option<Question> {
        self.prune(now);
        let at = self.asks.iter().position(|q| q.id == id && q.code == code && clean_name(&q.user_name) == account)?;
        self.asks.remove(at)
    }

    pub(super) fn once(&mut self, q: &Question, now: Instant) {
        self.once.push_back((q.device.clone(), q.request.clone(), q.user.clone(), now));
        self.prune(now);
    }

    pub(super) fn refuse(&mut self, device: &str, now: Instant) {
        self.no.push_back((device.to_string(), now));
        self.once.retain(|(d, ..)| d != device);
        self.prune(now);
    }

    /// Devices that left the roster lose what holds in this run (their grants become tombstones in the store).
    pub(super) fn keep_only(&mut self, roster: &BTreeSet<String>) {
        self.asks.retain(|q| roster.contains(&q.device));
        self.once.retain(|(d, ..)| roster.contains(d));
        self.no.retain(|(d, _)| roster.contains(d));
    }
}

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
}

/// `left_ms`: what is left of the lease's life by the server's clock as estimated here; `running_elsewhere`: another member
/// device signed in to that account says it runs VRChat.
pub(super) fn lease_step(view: &lease::LeaseView, left_ms: u64, vrchat_here: bool, running_elsewhere: bool, roster: &BTreeSet<DeviceId>) -> LeaseStep {
    match view.holder {
        Some(_) if view.mine && !vrchat_here && running_elsewhere => LeaseStep::Yield,
        Some(_) if view.mine => LeaseStep::Hold { renew: left_ms < LEASE_RENEW_LEFT },
        Some(holder) if roster.contains(&holder) => LeaseStep::Follow(holder),
        _ => LeaseStep::Claim,
    }
}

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
    pub seq: u64,
}

/// What a follower does with a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Batch {
    /// Applied; the list read again first when `resync` (a new term, a gap, or the host says so).
    Apply { resync: bool },
    /// A batch already applied (or older): not applied again.
    Stale,
}

pub(super) fn batch(at: Option<Position>, term: u64, seq: u64, resync: bool) -> (Batch, Position) {
    match at {
        Some(p) if p.term == term && seq <= p.seq => (Batch::Stale, p),
        Some(p) if p.term == term => (Batch::Apply { resync: resync || seq != p.seq + 1 }, Position { term, seq }),
        _ => (Batch::Apply { resync: true }, Position { term, seq }),
    }
}

/// A follower, as its host's queue keeps it.
#[derive(Clone, Debug)]
pub(super) struct Follower {
    renewed: Instant,
    evidence: u64,
    seq: u64,
    /// Losses (an overflow, a failed delivery) counted, and the ones a delivered batch covered: a later acknowledgement only
    /// acknowledges the losses its batch carried (round 3 S12).
    pub(super) lost: u64,
    covered: u64,
}

impl Follower {
    pub(super) fn new(now: Instant, evidence: u64) -> Self {
        // A new follower reads its list once (what it missed before following).
        Follower { renewed: now, evidence, seq: 0, lost: 1, covered: 0 }
    }

    pub(super) fn owes(&self) -> bool {
        self.lost > self.covered
    }

    /// A batch was taken: it covered the losses counted when it was made.
    pub(super) fn acknowledged(&mut self, seq: u64, lost_at_snapshot: u64) {
        self.seq = self.seq.max(seq);
        self.covered = self.covered.max(lost_at_snapshot);
    }
}

pub(super) enum Forward {
    Message(String),
    Up(bool),
}

/// The host's queue and followers for one (VRChat account, host session): made with the role, dropped with it, never reused.
pub(super) struct HostQueue {
    pub user: String,
    pub term: u64,
    inner: Mutex<QueueInner>,
    cv: Condvar,
}

#[derive(Default)]
struct QueueInner {
    items: VecDeque<Forward>,
    followers: BTreeMap<DeviceId, Follower>,
    closed: bool,
    kick: bool,
}

impl HostQueue {
    pub(super) fn new(user: &str, term: u64) -> Arc<HostQueue> {
        Arc::new(HostQueue { user: user.to_string(), term, inner: Mutex::new(QueueInner::default()), cv: Condvar::new() })
    }

    /// A message of this queue's account, appended atomically with its overflow (the oldest dropped and every follower owing a
    /// read): nothing appended once the queue was closed.
    pub(super) fn push(&self, item: Forward) {
        let mut q = self.inner.locked();
        if q.closed || q.followers.is_empty() {
            return;
        }
        if q.items.len() >= FORWARD_MOST {
            q.items.pop_front();
            q.followers.values_mut().for_each(|f| f.lost += 1);
        }
        q.items.push_back(item);
        drop(q);
        self.cv.notify_all();
    }

    pub(super) fn close(&self) {
        let mut q = self.inner.locked();
        q.closed = true;
        q.items.clear();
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
        self.inner.locked().items.len()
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
    intake: u64,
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
    key: orbiters_sync::keys::DeviceKey,
    /// Another copy of this device's key writes (DESIGN-V2 A33, "another copy of this computer"): nothing given or taken.
    cloned: AtomicBool,
    /// The other member devices signed in to a VRChat account that say they run VRChat (by account).
    running: Mutex<BTreeMap<DeviceId, String>>,
    ctx: Ctx,
    pub(super) scope: Scope,
    pub(super) consents: Mutex<Consents>,
    /// The store could not be read or written: the plain words for the person (none: fine).
    store_trouble: Mutex<Option<String>>,
    /// Revocations not kept yet (device prefixes): while any waits, nothing is given or taken; tried again in the background
    /// and at each turn.
    unkept: Mutex<Vec<String>>,
    keeping: AtomicBool,
    pub(super) roster: Mutex<BTreeMap<DeviceId, Peer>>,
    /// When the last successful read of the log BEGAN (the observation's own time), and a waiter for the next one.
    verified: Mutex<Option<Instant>>,
    verified_cv: Condvar,
    link: Mutex<Weak<Background>>,
    status: Mutex<Option<tokio::sync::watch::Receiver<LinkStatus>>>,
    relays_off: AtomicBool,
    pub(super) role: Mutex<Role>,
    host_queue: Mutex<Option<Arc<HostQueue>>>,
    /// Each follower's next own turn by family (a reported wait lengthens only its own).
    turns: Mutex<HashMap<(DeviceId, &'static str), Instant>>,
    host_up: AtomicBool,
    follow_stop: Mutex<Option<(Arc<AtomicBool>, String)>>,
    position: Mutex<Option<Position>>,
    notified: Mutex<Notified>,
    ask_after: Mutex<Option<Instant>>,
    asking: AtomicBool,
    shown: AtomicBool,
    pending: Mutex<Option<Pending>>,
    /// Bumped whenever taking a session from another device stops being allowed (a switch off, doubt, a refusal, a reset).
    intake: AtomicU64,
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
    /// The section in which the last check and the hand-off to the transport happen, which every cancellation takes.
    give_lock: Mutex<()>,
    cancel: AtomicU64,
}

impl Share {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(ctl: &Shared, account: &str, generation: u64, fence: Arc<AtomicBool>, epoch: u64, me: DeviceId, secret: zeroize::Zeroizing<[u8; 32]>, ctx: Ctx, genesis: Option<[u8; 32]>, wake: Box<dyn Fn() + Send + Sync>) -> Arc<Share> {
        let scope = Scope { account: account.to_string(), device: me.to_string(), genesis: genesis.map(|g| orbiters_sync::ids::b64u(&g)).unwrap_or_default() };
        // A write and its read-back at the start: a store that cannot be written now gives and takes nothing (a revocation that
        // could not be kept before the app ended must not come back as a grant while writes still fail).
        // A mark left by a revocation not kept (the app ended meanwhile): every Always taken back. No way to mark: nothing
        // given or taken.
        let start = if !mark_works(&scope) {
            Err("a revocation's intent cannot be marked".to_string()) // i18n: not shown (the log)
        } else if marked(&scope) {
            mutate(&scope, revoke_all).inspect(|_| mark_clear(&scope))
        } else {
            mutate(&scope, |_| {})
        };
        let (kept, trouble) = match start {
            Ok(k) => (Some(k), None),
            Err(e) => {
                orbiters_core::log_warn!("VRChat: what your devices may use could not be read ({e})", e = e); // i18n: not shown (the log)
                (None, Some(unreadable_text()))
            }
        };
        Arc::new(Share {
            ctl: Arc::downgrade(ctl),
            generation,
            fence,
            epoch,
            me,
            key: orbiters_sync::keys::DeviceKey::from_bytes(&secret),
            cloned: AtomicBool::new(false),
            running: Mutex::new(BTreeMap::new()),
            ctx,
            scope,
            consents: Mutex::new(Consents { kept, ..Consents::default() }),
            store_trouble: Mutex::new(trouble),
            unkept: Mutex::new(Vec::new()),
            keeping: AtomicBool::new(false),
            roster: Mutex::new(BTreeMap::new()),
            verified: Mutex::new(None),
            verified_cv: Condvar::new(),
            link: Mutex::new(Weak::new()),
            status: Mutex::new(None),
            relays_off: AtomicBool::new(false),
            role: Mutex::new(Role::Alone),
            host_queue: Mutex::new(None),
            turns: Mutex::new(HashMap::new()),
            host_up: AtomicBool::new(false),
            follow_stop: Mutex::new(None),
            position: Mutex::new(None),
            notified: Mutex::new(Notified::default()),
            ask_after: Mutex::new(None),
            asking: AtomicBool::new(false),
            shown: AtomicBool::new(false),
            pending: Mutex::new(None),
            intake: AtomicU64::new(1),
            line: AtomicU64::new(0),
            others: Mutex::new(BTreeMap::new()),
            evidence: Mutex::new(BTreeMap::new()),
            wrote_state: Mutex::new(None),
            server_now: Mutex::new((0, Instant::now())),
            wake,
            told: Mutex::new(BTreeSet::new()),
            looked: Mutex::new(None),
            gave: Mutex::new(HashMap::new()),
            give_lock: Mutex::new(()),
            cancel: AtomicU64::new(0),
        })
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn attach(&self, link: Weak<Background>, status: tokio::sync::watch::Receiver<LinkStatus>, relays_off: bool) {
        *self.link.locked() = link;
        *self.status.locked() = Some(status);
        self.relays_off.store(relays_off, Ordering::SeqCst);
    }

    pub(super) fn handlers(self: &Arc<Self>) -> orbiters_link::Handlers {
        let (ask, nudge, give, host, slot) = (self.clone(), self.clone(), self.clone(), self.clone(), self.clone());
        orbiters_link::Handlers::new()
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

    /// The capability is being asked again, or in doubt: what was verified before counts for nothing (round 3 S01).
    pub(super) fn deauthorize(&self) {
        *self.verified.locked() = None;
        self.intake.fetch_add(1, Ordering::SeqCst);
        self.cancel_transfers();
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

    /// Whatever is being given waits for, or never reaches, the transport: taking the section orders every cancellation after
    /// any hand-off in progress and before any later check.
    pub(super) fn cancel_transfers(&self) {
        let _section = self.give_lock.locked();
        self.cancel.fetch_add(1, Ordering::SeqCst);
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
        let decision = self.consents.locked().decide(&device, &ask.request, &user, &user_name, &code_of(&asker), ctl.vrchat_borrowed_now(), self.conflict(&asker), Instant::now());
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
        let cancel = self.cancel.load(Ordering::SeqCst);
        let spawned = std::thread::Builder::new().name("vrchat-give".into()).spawn(move || share.give(asker, ask, user, decision, cancel, asked_at));
        if spawned.is_err() {
            return Answer::Off;
        }
        Answer::Coming
    }

    /// Validates the session (one look per session version and minute), waits for a roster read begun after the question, then
    /// in the section: everything again, and the hand-off to the transport.
    fn give(&self, asker: DeviceId, ask: Ask, user: String, decision: Decision, cancel: u64, asked_at: Instant) {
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
        let _section = self.give_lock.locked();
        let still = self.on().is_some()
            && self.cancel.load(Ordering::SeqCst) == cancel
            && self.verified.locked().is_some_and(|t| t >= checked_from)
            && self.roster.locked().contains_key(&asker)
            && self.direct(&asker)
            && self.relays_off.load(Ordering::SeqCst)
            && self.consents.locked().still(&device, &user, decision)
            && ctl.vrchat_signed_in_now().as_deref() == Some(user.as_str())
            && ctl.vrchat_session_version() == version;
        if !still {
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
        // A request on a direct path only (the link binds it to that path before its first byte); its reply a small ack.
        let sent = link.block_on(|l| async move { tokio::time::timeout(Duration::from_secs(5), l.call(to, wire::SESSION_GIVE, &body)).await });
        drop(link);
        if matches!(sent, Ok(Ok(_))) {
            orbiters_core::log_info!("VRChat: this device's sign-in was given to another of your devices ({code})", code = code_of(&asker)); // i18n: not shown (the log)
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
        if pending.last.as_ref().is_some_and(|l| *l != give.user) || ctl.identity_epoch() != pending.epoch {
            return;
        }
        let Some(plain) = unb64(&give.sealed).and_then(|s| keys::open_payload(&self.key, SEAL_DOMAIN, &binding(&self.ctx, &giver, &self.me, &pending.request), &s).ok()) else { return };
        let Some(handed) = Handed::from_bytes(&plain) else { return };
        drop(plain);
        *self.pending.locked() = None;
        std::thread::spawn(move || {
            ctl.vrchat_command_handed(handed, give.user, pending.version, pending.epoch, pending.intake);
        });
    }

    /// Whether taking a session started with `intake` may still be kept (asked right before it is kept).
    pub(super) fn intake_holds(&self, intake: u64) -> bool {
        self.on().is_some() && self.intake.load(Ordering::SeqCst) == intake && self.consents.locked().kept.as_ref().is_some_and(|k| !k.no_asking)
    }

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
        let Some(device) = self.known(from) else { return NO.to_vec() };
        let user = asked["follow"].as_str().unwrap_or_default().to_string();
        let presented = asked["evidence"].as_u64().unwrap_or(0);
        let Some(queue) = self.host_queue.locked().clone().filter(|q| q.user == user) else { return NO.to_vec() };
        let Some(counter) = self.evidence_of(&device, &user) else {
            (self.wake)();
            return NO.to_vec();
        };
        if presented != counter {
            (self.wake)();
            return NO.to_vec();
        }
        let now = Instant::now();
        {
            let mut q = queue.inner.locked();
            if q.closed {
                return NO.to_vec();
            }
            match q.followers.get_mut(&device) {
                Some(f) if counter > f.evidence => {
                    f.renewed = now;
                    f.evidence = counter;
                }
                Some(_) => return NO.to_vec(),
                None => {
                    q.followers.insert(device, Follower::new(now, counter));
                    q.kick = true;
                }
            }
        }
        queue.cv.notify_all();
        let up = self.host_up.load(Ordering::SeqCst);
        format!(r#"{{"ok":true,"up":{up}}}"#).into_bytes()
    }

    /// A batch from the host this device follows: stale batches ignored; a new term, a gap or the host's word reads the list
    /// again from VRChat itself; notifications once each by VRChat's id.
    fn received(&self, from: &orbiters_link::DeviceId, events: &Events) -> bool {
        let Some(ctl) = self.on() else { return false };
        let Some(device) = self.known(from) else { return false };
        let following = matches!(&*self.role.locked(), Role::Follow { host, user } if *host == device && *user == events.user);
        let stop = self.follow_stop.locked().clone().filter(|(_, user)| *user == events.user).map(|(s, _)| s);
        let (true, Some(stop)) = (following, stop) else { return false };
        let what = {
            let mut p = self.position.locked();
            let (what, next) = batch(*p, events.term, events.seq, events.resync);
            *p = Some(next);
            what
        };
        let Batch::Apply { resync } = what else { return true };
        for message in events.m.iter().take(1024) {
            if notification_id(message).is_none_or(|id| self.notified.locked().first(id)) {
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
            let (m, up, dropped, followers) = {
                let q = queue.inner.locked();
                let (mut q, _) = queue.cv.wait_timeout_while_locked(q, Duration::from_secs(1), |q| !q.closed && q.items.is_empty() && !q.kick);
                if q.closed {
                    return;
                }
                q.kick = false;
                let (m, up, dropped) = take_batch(&mut q.items);
                if dropped {
                    q.followers.values_mut().for_each(|f| f.lost += 1);
                }
                let now = Instant::now();
                q.followers.retain(|_, f| now.duration_since(f.renewed) < FOLLOW_LIFE);
                let followers: Vec<(DeviceId, u64, u64, bool)> = q.followers.iter().map(|(d, f)| (*d, f.seq, f.lost, f.owes())).collect();
                (m, up, dropped, followers)
            };
            let Some(share) = share.upgrade() else { return };
            for (device, seq, lost, owes) in followers {
                if m.is_empty() && up.is_none() && !dropped && !owes {
                    continue;
                }
                if !matches!(&*share.role.locked(), Role::Host { user, term } if *user == queue.user && *term == queue.term) {
                    return;
                }
                // The follower's evidence still holds at delivery (S10): else it is dropped, nothing sent.
                if share.evidence_of(&device, &queue.user).is_none() {
                    queue.inner.locked().followers.remove(&device);
                    continue;
                }
                let batch = Events { v: 1, user: queue.user.clone(), term: queue.term, seq: seq + 1, m: m.clone(), up, resync: owes };
                let Ok(body) = serde_json::to_vec(&batch) else { continue };
                let taken = matches!(share.call(&device, wire::HOST_EVENTS, &body, Duration::from_secs(5)), Some(Reply::Ok(b)) if b.as_ref() == OK);
                let mut q = queue.inner.locked();
                if let Some(f) = q.followers.get_mut(&device) {
                    if taken {
                        f.acknowledged(seq + 1, lost);
                    } else {
                        f.lost += 1;
                    }
                }
            }
        });
    }

    fn call(&self, peer: &DeviceId, kind: orbiters_link::Kind, body: &[u8], wait: Duration) -> Option<Reply> {
        let to = link_id(peer)?;
        let link = self.link.locked().upgrade()?;
        let reply = link.block_on(|l| async move { tokio::time::timeout(wait, l.call(to, kind, body)).await });
        drop(link);
        reply.ok()?.ok()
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
    let view = ctl.view();
    view.settings.experimental.device_link && view.settings.experimental.vrchat_devices && view.settings.devices.sync
}

impl Drop for Share {
    fn drop(&mut self) {
        // Ending with a revocation not kept: one last try; else it is said, and the mark makes the next start ask again.
        if !self.unkept.locked().is_empty() && !self.keep_revocations() {
            orbiters_core::log_warn!("VRChat: a revocation was not kept when the devices' share ended; the next start takes every Always back"); // i18n: not shown (the log)
        }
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
            self.cancel_transfers();
            return;
        }
        *self.server_now.locked() = (t.engine.time(t.now), Instant::now());
        // Another copy of this computer writes (A33): nothing given or taken while that shows; what was under way is cut.
        let cloned = t.engine.cloned();
        if cloned && !self.cloned.swap(true, Ordering::SeqCst) {
            self.intake.fetch_add(1, Ordering::SeqCst);
            self.cancel_transfers();
        } else if !cloned {
            self.cloned.store(false, Ordering::SeqCst);
        }
        // The roster and its verification change in the section: a give checks one state or the next, never half of each.
        let departed: Vec<DeviceId> = {
            let _section = self.give_lock.locked();
            let mut roster = self.roster.locked();
            let departed: Vec<DeviceId> = roster.keys().filter(|d| !t.roster.contains_key(d)).copied().collect();
            *roster = t.roster.clone();
            *self.verified.locked() = t.verified;
            if !departed.is_empty() {
                self.cancel.fetch_add(1, Ordering::SeqCst);
            }
            departed
        };
        self.verified_cv.notify_all();
        if !departed.is_empty() {
            let ids: BTreeSet<String> = t.roster.keys().map(|d| d.to_string()).collect();
            self.consents.locked().keep_only(&ids);
            self.unkept.locked().extend(departed.iter().map(|d| format!("{d}|")));
        }
        // Revocations waiting are tried again each turn; a store that could not be read or kept is tried again, and once it
        // works every Always is taken back (a revocation may have been lost with it: the person is asked again, round 3 S06).
        if !self.unkept.locked().is_empty() {
            if !self.keep_revocations() {
                self.keep_in_background();
            }
        } else if self.consents.locked().kept.is_none() && self.store_trouble.locked().is_some() && mark_works(&self.scope) {
            if let Ok(kept) = mutate(&self.scope, revoke_all) {
                mark_clear(&self.scope);
                self.consents.locked().kept = Some(kept);
                *self.store_trouble.locked() = None;
            }
        }
        let user = ctl.vrchat_signed_in_now();
        let on = switched(&ctl);
        if !on {
            self.intake.fetch_add(1, Ordering::SeqCst);
            self.cancel_transfers();
        }
        self.read_states(t.engine);
        let version = ctl.vrchat_session_version();
        if on {
            self.publish_state(t.engine, user.as_deref(), version, vrchat_running(&ctl), t.now, false);
        }
        let vrchat_here = vrchat_running(&ctl);
        let role = match (&user, on && !cloned && t.link_runs && t.engine.ready()) {
            (Some(user), true) => self.lease_turn(t.engine, t.server, user, vrchat_here, version, t.now),
            _ => {
                // The goodbye: written by the foundation only while the lease is still this device's.
                if let Role::Host { user, .. } = self.role.locked().clone() {
                    let _ = lease::release(t.engine, t.server, LEASE_KIND, &lease_source(&user), LEASE_TTL_MS, t.now);
                }
                Role::Alone
            }
        };
        self.set_role(&ctl, role);
        if on && t.link_runs && user.is_none() {
            self.maybe_ask(&ctl, t.engine);
        } else if user.is_some() {
            *self.ask_after.locked() = None;
            *self.pending.locked() = None;
            self.shown.store(false, Ordering::SeqCst);
        }
    }

    /// A change of the store (one writer, read back); its result replaces what is held here. A failure holds nothing new and
    /// says so: an unreadable store gives and takes nothing until it reads again or is reset.
    pub(super) fn store_change(&self, change: impl FnOnce(&mut Kept)) -> bool {
        match mutate(&self.scope, change) {
            Ok(kept) => {
                self.consents.locked().kept = Some(kept);
                *self.store_trouble.locked() = None;
                true
            }
            Err(e) => {
                orbiters_core::log_warn!("VRChat: what your devices may use could not be kept ({e})", e = e); // i18n: not shown (the log)
                // Not known what holds: nothing in or out until a change is kept again (or the person resets it).
                self.consents.locked().kept = None;
                *self.store_trouble.locked() = Some(unreadable_text());
                false
            }
        }
    }

    /// The person's Reset of a store that could not be read: every grant gone, this device takes nothing until a sign-in here.
    pub(super) fn reset_store(&self) {
        self.cancel_transfers();
        self.unkept.locked().clear();
        self.intake.fetch_add(1, Ordering::SeqCst);
        match reset(&self.scope) {
            Ok(kept) => {
                mark_clear(&self.scope);
                self.consents.locked().kept = Some(kept);
                *self.store_trouble.locked() = None;
            }
            Err(e) => orbiters_core::log_warn!("VRChat: what your devices may use could not be reset ({e})", e = e), // i18n: not shown (the log)
        }
    }

    /// This device's `vrcstate`: when what it says changed, when its evidence is due again while it wants to follow, or before
    /// its life runs low. Its session version and a nonce make each one new.
    fn publish_state(&self, engine: &mut Engine, user: Option<&str>, version: u64, vrchat_here: bool, now: u64, evidence: bool) {
        if !engine.ready() {
            return;
        }
        let me = self.me.to_string();
        let signed_in = user.is_some();
        let t = engine.time(now);
        let held = engine.st.slots.iter().find(|(k, s)| k.starts_with("vrcstate/") && s.record.as_ref().is_some_and(|r| r.source == me) && s.writer == Some(self.me)).map(|(_, s)| (s.record.clone(), s.expires_at));
        let same = held.as_ref().and_then(|(r, _)| r.as_ref()).is_some_and(|r| r.body["in"].as_bool() == Some(signed_in) && r.body["user"].as_str() == user && r.body["version"].as_u64() == Some(version) && r.body["vrchat"].as_bool().unwrap_or(false) == vrchat_here);
        let written = held.as_ref().map(|(_, exp)| exp.saturating_sub(STATE_TTL_MS));
        let due = evidence && self.wrote_state.locked().is_none_or(|w| t.saturating_sub(w) >= EVIDENCE_EVERY_MS) && written.is_none_or(|w| t.saturating_sub(w) >= EVIDENCE_EVERY_MS);
        let old = written.is_some_and(|w| t.saturating_sub(w) > STATE_TTL_MS / 4);
        let waiting = engine.st.outbox.iter().any(|p| p.kind == STATE_KIND && p.source == me);
        if waiting || (same && !due && !old) {
            return;
        }
        let since = if same { held.and_then(|(r, _)| r?.body["since"].as_u64()).unwrap_or(t) } else { t };
        let body = json!({ "in": signed_in, "user": user, "since": since, "version": version, "vrchat": vrchat_here, "r": Engine::op_id() });
        if engine.write(&Engine::op_id(), STATE_KIND, &me, body, false, STATE_TTL_MS, now).is_ok() {
            *self.wrote_state.locked() = Some(t);
        }
    }

    fn read_states(&self, engine: &Engine) {
        let t = engine.time(super::unix_ms());
        let mut others = BTreeMap::new();
        let mut evidence = BTreeMap::new();
        let mut running = BTreeMap::new();
        for (k, s) in &engine.st.slots {
            if !k.starts_with("vrcstate/") || s.expires_at <= t {
                continue;
            }
            let (Some(r), Some(writer)) = (s.record.as_ref(), s.writer) else { continue };
            if writer.to_string() != r.source || writer == self.me || r.deleted {
                continue;
            }
            let (signed_in, user) = (r.body["in"].as_bool().unwrap_or(false), r.body["user"].as_str().map(str::to_string));
            if let (true, Some(u), Some(true)) = (signed_in, &user, r.body["vrchat"].as_bool()) {
                running.insert(writer, u.clone());
            }
            others.insert(writer, (signed_in, user.clone(), r.body["since"].as_u64().unwrap_or(0)));
            evidence.insert(writer, (signed_in, user, r.body["version"].as_u64().unwrap_or(0), s.counter, s.expires_at.saturating_sub(STATE_TTL_MS)));
        }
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
        let running_elsewhere = self.running.locked().iter().any(|(d, u)| u == user && roster.contains(d));
        let current = self.role.locked().clone();
        let hosting = |role: &Role| match role {
            Role::Host { user: u, term } if u == user => Role::Host { user: user.to_string(), term: *term },
            _ => Role::Host { user: user.to_string(), term: random_u64() },
        };
        match lease_step(&view, left, vrchat_here, running_elsewhere, &roster) {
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
                let _ = lease::release(engine, server, LEASE_KIND, &source, LEASE_TTL_MS, now);
                Role::Alone
            }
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
        let vrchat_here = self.ctl().is_some_and(|c| vrchat_running(&c));
        self.publish_state(engine, Some(user), version, vrchat_here, now, true);
        let _ = engine.flush(server, now);
        let _ = engine.sync(server, now);
        let Some(evidence) = Self::own_evidence(engine, &self.me) else { return current_or_alone(current, &host) };
        let body = json!({ "follow": user, "evidence": evidence }).to_string();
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
            // The host has not read the new evidence yet: what holds stays until its subscription lapses there.
            _ => current_or_alone(current, &host),
        }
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
        orbiters_core::log_info!("VRChat events: {what}", what = match &role { // i18n: not shown (the log)
            Role::Alone => "this device's own pipeline",          // i18n: not shown (the log)
            Role::Host { .. } => "this device holds them for your devices", // i18n: not shown (the log)
            Role::Follow { .. } => "from another of your devices",    // i18n: not shown (the log)
        });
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
        ctl.launcher_events_moved();
    }

    pub(super) fn follows(&self, user: &str, stop: &Arc<AtomicBool>) -> bool {
        let following = matches!(&*self.role.locked(), Role::Follow { user: u, .. } if u == user);
        if following {
            *self.follow_stop.locked() = Some((stop.clone(), user.to_string()));
            *self.position.locked() = None;
        }
        following
    }

    fn maybe_ask(self: &Arc<Self>, ctl: &Shared, engine: &Engine) {
        let login = ctl.view().vrchat_login.clone();
        let takes = self.consents.locked().kept.as_ref().is_some_and(|k| !k.no_asking);
        if !takes || !login.allowed || login.busy || !login.methods.is_empty() || login.user.is_some() || login.restoring || login.waiting {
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
        if let Some(host) = last.as_deref().and_then(|u| lease::observe(engine, LEASE_KIND, &lease_source(u), super::unix_ms()).holder) {
            peers.sort_by_key(|d| *d != host);
        }
        *self.ask_after.locked() = Some(Instant::now() + ASK_AGAIN);
        let pending = {
            let mut p = self.pending.locked();
            let intake = self.intake.load(Ordering::SeqCst);
            let fresh = p.as_ref().is_none_or(|p| p.at.elapsed() >= PROMPT_LIFE || p.epoch != ctl.identity_epoch() || p.last != last || p.intake != intake);
            if fresh {
                *p = Some(Pending { request: random_hex(), last: last.clone(), epoch: ctl.identity_epoch(), version: ctl.vrchat_session_version(), intake, asked: BTreeSet::new(), at: Instant::now() });
            }
            p.clone()
        };
        let Some(pending) = pending else {
            self.asking.store(false, Ordering::SeqCst);
            return;
        };
        let share = self.clone();
        let ctl = ctl.clone();
        let spawned = std::thread::Builder::new().name("vrchat-handover".into()).spawn(move || {
            share.ask_round(&ctl, pending, peers);
            share.asking.store(false, Ordering::SeqCst);
        });
        if spawned.is_err() {
            self.asking.store(false, Ordering::SeqCst);
        }
    }

    /// Asks `peers` in turn; at the first "coming", waits for the session (taken by [`Self::given`]).
    fn ask_round(self: &Arc<Self>, ctl: &Shared, pending: Pending, peers: Vec<DeviceId>) {
        let say = !self.shown.swap(true, Ordering::SeqCst);
        let line = self.line.fetch_add(1, Ordering::SeqCst) + 1;
        if say {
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
            if self.on().is_none() || ctl.vrchat_signed_in_now().is_some() || ctl.identity_epoch() != pending.epoch {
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
                    let until = Instant::now() + GIVE_WAIT;
                    while Instant::now() < until && ctl.vrchat_signed_in_now().is_none() {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    if ctl.vrchat_signed_in_now().is_some() {
                        return;
                    }
                }
                Some(Answer::Asked) => waiting = true,
                _ => {}
            }
        }
        if !waiting {
            *self.ask_after.locked() = Some(Instant::now() + ASK_QUIET);
        }
        if say {
            std::thread::sleep(ASK_SHOWN.saturating_sub(started.elapsed()));
            if self.line.load(Ordering::SeqCst) == line {
                ctl.vrchat_from_device(None);
            }
        }
    }

    pub(super) fn nudged(&self) {
        *self.ask_after.locked() = None;
        self.shown.store(false, Ordering::SeqCst);
        (self.wake)();
    }

    /// The person's answer to the question shown: only when the question's id, the code and the account shown are all the live
    /// question's; an Always is kept before it holds.
    pub(super) fn answer(self: &Arc<Self>, id: &str, code: &str, account: &str, consent: Consent) {
        let Some(ctl) = self.on() else { return };
        let taken = self.consents.locked().take(id, code, account, Instant::now());
        let Some(question) = taken else {
            ctl.notify(NoticeKind::Warning, tr("That question was no longer the one shown: nothing was answered."));
            return;
        };
        self.told.locked().remove(&question.id);
        match consent {
            Consent::Always => {
                let key = grant_key(&question.device, &question.user);
                if !self.store_change(|k| {
                    k.grants.insert(key, Grant::Always);
                }) {
                    ctl.notify(NoticeKind::Warning, tr("N4N0 could not keep this answer, so nothing was given: the device asks again."));
                    return;
                }
            }
            Consent::ThisTime => self.consents.locked().once(&question, Instant::now()),
            Consent::No => {
                self.cancel_transfers();
                self.consents.locked().refuse(&question.device, Instant::now());
                return;
            }
        }
        if let Ok(id) = question.device.parse::<DeviceId>() {
            let share = self.clone();
            std::thread::spawn(move || {
                if let (Some(to), Some(link)) = (link_id(&id), share.link.locked().upgrade()) {
                    let _ = link.block_on(|l| async move { tokio::time::timeout(Duration::from_secs(5), l.notify(to, wire::SESSION_ASK, b"nudge")).await });
                }
            });
        }
    }

    /// "Always" taken back for a device (every account): cut first (the section), then a tombstone kept in the store.
    pub(super) fn revoke(self: &Arc<Self>, device: &str) {
        self.cancel_transfers();
        self.unkept.locked().push(format!("{device}|"));
        if !self.keep_revocations() {
            self.keep_in_background();
            if let Some(ctl) = self.ctl() {
                ctl.notify(NoticeKind::Warning, tr("N4N0 could not keep that change: no device gets your VRChat sign-in until it can."));
            }
        }
    }

    /// The revocations waiting, kept as tombstones (one write); until then nothing is given or taken (fail closed).
    fn keep_revocations(&self) -> bool {
        let prefixes = self.unkept.locked().clone();
        if prefixes.is_empty() {
            return true;
        }
        self.consents.locked().kept = None;
        // The intent first, by another means; then the store; the mark goes once the store reads it back.
        let mark = mark_set(&self.scope);
        let ok = self.store_change(|k| {
            for (key, grant) in k.grants.iter_mut() {
                if prefixes.iter().any(|p| key.starts_with(p)) {
                    *grant = Grant::Revoked;
                }
            }
        });
        if ok {
            self.unkept.locked().retain(|p| !prefixes.contains(p));
            if self.unkept.locked().is_empty() {
                mark_clear(&self.scope);
            }
        } else if !mark {
            orbiters_core::log_warn!("VRChat: a revocation could be neither kept nor marked; nothing is given or taken until it is"); // i18n: not shown (the log)
        }
        ok
    }

    /// Tries the revocations not kept yet again in the background (not only at the actor's turns) until they are kept or the
    /// share ends; nothing is given or taken meanwhile.
    fn keep_in_background(self: &Arc<Self>) {
        if self.keeping.swap(true, Ordering::SeqCst) {
            return;
        }
        let share = Arc::downgrade(self);
        let spawned = std::thread::Builder::new().name("vrchat-keep".into()).spawn(move || loop {
            std::thread::sleep(KEEP_AGAIN);
            let Some(share) = share.upgrade() else { return };
            if share.unkept.locked().is_empty() || share.keep_revocations() {
                share.keeping.store(false, Ordering::SeqCst);
                return;
            }
        });
        if spawned.is_err() {
            self.keeping.store(false, Ordering::SeqCst);
        }
    }

    /// For the view: the questions up, the devices allowed always, and the store's trouble.
    pub(super) fn view(&self) -> (Vec<Question>, BTreeSet<String>, Option<String>) {
        let mut c = self.consents.locked();
        c.prune(Instant::now());
        let always = c.kept.as_ref().map(|k| k.grants.iter().filter(|(_, g)| **g == Grant::Always).filter_map(|(key, _)| key.split('|').next().map(str::to_string)).collect()).unwrap_or_default();
        (c.asks.iter().cloned().collect(), always, self.store_trouble.locked().clone())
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
            let _ = crate::system_notice::here() && crate::system_notice::show(&title, text).map_err(|e| orbiters_core::log_warn!("VRChat: the notification was not shown ({e})", e = e)).is_ok(); // i18n: not shown (the log)
            ctl.notify(NoticeKind::Info, format!("{title} {text}"));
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
            share.forward(user, Forward::Up(up));
            if missed {
                if let Some(q) = share.host_queue.locked().clone().filter(|q| q.user == user) {
                    q.inner.locked().followers.values_mut().for_each(|f| f.lost += 1);
                    q.cv.notify_all();
                }
            }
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

    pub(super) fn vrchat_cancel_transfers(&self) {
        if let Some(share) = self.devices_share() {
            share.cancel_transfers();
        }
    }

    /// Whether a session taken with `intake` may still be kept.
    pub(super) fn vrchat_intake_holds(&self, intake: u64) -> bool {
        self.devices_share().is_some_and(|s| s.intake_holds(intake))
    }

    /// Whose devices' store a sign-in or sign-out here changes, taken when it is pressed; only with the switch on. `Err`: the
    /// switch is on and whose it is cannot be known (fail closed: the sign-out is not done, and the person is told).
    pub(super) fn vrchat_devices_scope(&self) -> Result<Option<Scope>, String> {
        let view = self.view();
        if !(view.settings.experimental.device_link && view.settings.experimental.vrchat_devices && view.settings.devices.sync) {
            return Ok(None);
        }
        if let Some(share) = self.devices_share() {
            return Ok(Some(share.scope.clone()));
        }
        Ok(self.devices_vrchat_scope()?.map(|(account, device, genesis)| Scope { account, device, genesis }))
    }

    /// A sign-out here: this device stops taking the others' sessions, kept now (one writer, read back) before anything is
    /// forgotten.
    pub(super) fn vrchat_refuse_asks(&self, scope: Option<&Scope>) -> Result<(), String> {
        let Some(scope) = scope else { return Ok(()) };
        if let Some(share) = self.devices_share().filter(|s| s.scope == *scope) {
            share.intake.fetch_add(1, Ordering::SeqCst);
            return if share.store_change(|k| k.no_asking = true) { Ok(()) } else { Err("not kept".into()) }; // i18n: not shown (the log)
        }
        mutate(scope, |k| k.no_asking = true).map(|_| ())
    }

    pub(super) fn vrchat_allow_asks(&self, scope: Option<&Scope>) {
        let Some(scope) = scope else { return };
        if let Some(share) = self.devices_share().filter(|s| s.scope == *scope) {
            share.store_change(|k| k.no_asking = false);
        } else {
            let _ = mutate(scope, |k| k.no_asking = false);
        }
    }

    /// Whether this device takes no session from the others now: refused, or the store unreadable (fail closed).
    pub(super) fn vrchat_asks_refused(&self, scope: Option<&Scope>) -> bool {
        scope.is_some_and(|s| load(s).map_or(true, |k| k.no_asking))
    }

    /// Windows' notification of an invite, a request or a boop, once per device and VRChat id; those on show when the run
    /// started not told; the oldest ids forgotten first. Only with the switch on.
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
        for title in fresh {
            let _ = crate::system_notice::here() && crate::system_notice::show(&title, tr("Answer it in N4N0.")).map_err(|e| orbiters_core::log_warn!("VRChat: the notification was not shown ({e})", e = e)).is_ok(); // i18n: not shown (the log)
        }
    }
}

static ENDS_LOCK: Mutex<()> = Mutex::new(());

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
