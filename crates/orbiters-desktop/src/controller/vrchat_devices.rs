//! VRChat across the member's own devices (sync 1130, stream S; `night-1119/sync-1130/S.md`).
//!
//! 1. **Diagnostics, always** (whatever the switches say): every end of a VRChat session here is told by the API client
//!    (`orbiters_core::vrchat_api::SessionEnd`: the call's shape, its status, how it was told, how long after the sign-in, how
//!    the session came) and written to the log and to `<logs>/vrchat-session-ends.jsonl`, with what this device knows of the
//!    member's other devices' VRChat sign-ins (their `vrcstate` items, while My devices runs). Never a cookie, an id or a name.
//! 2. **Hand-over** (`orbiters/rpc/1` only, kind `vrchat.session.ask`): a device with no VRChat session asks the member's other
//!    devices it reaches on a direct path; the device asked answers only to a device of its verified roster (the link admits
//!    nobody else and asks again at every request), on a direct path, while this switch is on, for the VRChat account the asker
//!    last had (or its own when the asker had none), with the person's consent: the first time a device asks, "Let <device> use
//!    your VRChat sign-in?" (Always / This time / No) in the window (Settings, My devices, and a notice) and the tray (a system
//!    notification); Always is kept per device key and can be taken back. The two cookies are sealed to the asking device's key
//!    (an X25519 sealed box bound to both devices, the account and a nonce) inside the link's already encrypted connection, and
//!    kept on arrival only in the platform's protected session store. Nothing of it is logged, stored on the server, put in the
//!    mailbox or relayed.
//! 3. **One event host**: among devices signed in to the same VRChat account, one holds VRChat's pipeline (its websocket) and
//!    the periodic reads; a lease item (`vrchost`) in the mailbox names it, its life judged by the server's clock (never another
//!    device's). The others ask it to follow (`vrchat.host.events` as a request, renewed every turn), stop their own pipeline,
//!    get its messages as events through the launcher's own path, and ask it for a turn before each VRChat call
//!    (`vrchat.rate.slot`). With no direct link to the host a device behaves exactly as before (its own pipeline).
//!
//! Everything but 1 runs only with Orbiters' device gate, `experimental.device_link` and `experimental.vrchat_devices` on (the
//! last two are off and not shown in Settings).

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
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// The mailbox item naming the event host of a VRChat account (source `vrchat:<user>`, inside the encryption).
pub(super) const LEASE_KIND: &str = "vrchost";
/// Each device's VRChat sign-in, for the diagnostics of a session's end (source: the device's id).
pub(super) const STATE_KIND: &str = "vrcstate";
/// A lease lives this long by the server's clock; its host renews it when less than [`LEASE_RENEW_LEFT`] is left.
const LEASE_TTL_MS: u64 = 5 * 60 * 1000;
const LEASE_RENEW_LEFT: u64 = 3 * 60 * 1000;
const STATE_TTL_MS: u64 = 29 * 24 * 3600 * 1000;
const STATE_RENEW_LEFT: u64 = 7 * 24 * 3600 * 1000;
/// "Getting your sign-in from <device>…" shows this long at most, then the ordinary sign-in.
const ASK_SHOWN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 6 });
/// A device with no session asks again at most this often while a device asked its person (sooner when they say yes)...
const ASK_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 120 });
/// ...and this rarely when every device said no, had no session or another account (a nudge, a new sign-in or a new device
/// asks at once).
const ASK_QUIET: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 30 * 60 });
/// One request of the hand-over waits this long for its answer.
const ASK_WAIT: Duration = Duration::from_secs(8);
/// A question to the person here stays this long; "This time" and "No" hold this long too.
const PROMPT_LIFE: Duration = Duration::from_secs(10 * 60);
const ONCE_LIFE: Duration = Duration::from_secs(10 * 60);
const NO_LIFE: Duration = Duration::from_secs(60 * 60);
/// A follower is forgotten by its host when it did not renew for this long.
const FOLLOW_LIFE: Duration = Duration::from_secs(3 * 60);
/// A turn asked of the host waits this long; no answer, and this device paces alone for [`HOST_QUIET`].
const SLOT_WAIT: Duration = Duration::from_millis(1500);
const HOST_QUIET: Duration = Duration::from_secs(30);
/// Messages the host keeps for its followers at most (then it tells them to read again).
const FORWARD_MOST: usize = 256;
/// One event carries this much at most (the kind allows 64 KB).
const EVENT_MOST: usize = 48 * 1024;
/// Forwarded messages remembered (a message seen twice in this window is applied once).
const SEEN_MOST: usize = 1024;
const SEEN_FOR: Duration = Duration::from_secs(120);
/// The session-end diagnostics file, kept under this size (one older copy beside it).
const ENDS_MOST: u64 = 256 * 1024;

// ---- Wire ------------------------------------------------------------------------------------------------------------------

/// What a device with no session asks (`vrchat.session.ask`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Ask {
    pub v: u8,
    /// The VRChat account this device last had (none: it never had one, the giver's own is fine).
    pub last: Option<String>,
    /// Random, bound into the sealed answer (a sealed session is opened only for the question it answers).
    pub nonce: String,
}

/// The answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "a", rename_all = "snake_case")]
pub(super) enum Answer {
    /// The session, sealed to the asking device, of this account.
    Given { sealed: String, user: String },
    /// The person there is asked; the asker is told when they answer yes.
    Asked,
    /// The person there said no (for an hour, or until asked again from there).
    No,
    /// That device has no valid session itself: nothing is sent.
    NoSession,
    /// That device is signed in to another VRChat account than the one asked for: nothing is sent.
    OtherAccount,
    /// Not offered there (its switch off, not a direct path, not a member any more).
    Off,
}

/// The binding of a sealed session: both devices, the account, and the question's nonce.
fn binding(ctx: &Ctx, giver: &DeviceId, asker: &DeviceId, nonce: &str) -> Vec<u8> {
    format!("orbiters-vrchat-handover/1\n{}\n{}\n{giver}\n{asker}\n{nonce}\n", ctx.env, ctx.member).into_bytes()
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
    // Constant-time: the binding holds no secret, but nothing is learnt from how long the comparison took either.
    if bound.len() != binding.len() || bound.iter().zip(binding).fold(0u8, |a, (x, y)| a | (x ^ y)) != 0 {
        return None;
    }
    Some(zeroize::Zeroizing::new(plain[2 + len..].to_vec()))
}

fn sync_id(id: &orbiters_link::DeviceId) -> DeviceId {
    DeviceId::from_bytes(*id.as_bytes())
}

fn link_id(id: &DeviceId) -> Option<orbiters_link::DeviceId> {
    orbiters_link::DeviceId::from_bytes(id.as_bytes()).ok()
}

fn nonce() -> String {
    let mut b = [0u8; 16];
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn unb64(text: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

// ---- Consent ---------------------------------------------------------------------------------------------------------------

pub use crate::devices::Consent;

/// What a device asking is answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decision {
    Give,
    AskThePerson,
    Refuse,
}

/// What is kept of the consent, per Orbiters account (sealed): the devices allowed always (by device key), and whether this
/// device asks the others at all (not after the person signed out here, until they sign in again).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Kept {
    pub account: String,
    /// This device (tests keep each device's apart: two devices of one account run in one process there).
    #[serde(default)]
    pub device: String,
    pub always: BTreeSet<String>,
    #[serde(default)]
    pub no_asking: bool,
}

/// The consent of one account: what is kept, and what holds in this run only.
#[derive(Debug, Default)]
pub(super) struct Consents {
    pub kept: Kept,
    once: HashMap<String, Instant>,
    no: HashMap<String, Instant>,
    /// Devices asking now, waiting for the person (oldest first).
    pub asks: Vec<(String, Instant)>,
}

impl Consents {
    /// What a request from `device` gets now; a device not yet answered is put to the person (once).
    pub(super) fn decide(&mut self, device: &str, now: Instant) -> Decision {
        self.asks.retain(|(_, at)| now.duration_since(*at) < PROMPT_LIFE);
        self.once.retain(|_, at| now.duration_since(*at) < ONCE_LIFE);
        self.no.retain(|_, at| now.duration_since(*at) < NO_LIFE);
        if self.kept.always.contains(device) {
            return Decision::Give;
        }
        if self.once.remove(device).is_some() {
            return Decision::Give;
        }
        if self.no.contains_key(device) {
            return Decision::Refuse;
        }
        if !self.asks.iter().any(|(d, _)| d == device) {
            self.asks.push((device.to_string(), now));
        }
        Decision::AskThePerson
    }

    /// The person's answer for `device` (only while its question is up). Whether `kept` changed (to be written).
    pub(super) fn answer(&mut self, device: &str, consent: Consent, now: Instant) -> Option<bool> {
        let at = self.asks.iter().position(|(d, _)| d == device)?;
        self.asks.remove(at);
        Some(match consent {
            Consent::Always => self.kept.always.insert(device.to_string()),
            Consent::ThisTime => {
                self.once.insert(device.to_string(), now);
                false
            }
            Consent::No => {
                self.no.insert(device.to_string(), now);
                false
            }
        })
    }

    /// "Always" taken back for `device`: it is asked again next time.
    pub(super) fn revoke(&mut self, device: &str) -> bool {
        self.once.remove(device);
        self.kept.always.remove(device)
    }

    /// Devices that left the roster lose everything (a device that comes back has a new key, A6).
    pub(super) fn keep_only(&mut self, roster: &BTreeSet<String>) -> bool {
        self.asks.retain(|(d, _)| roster.contains(d));
        self.once.retain(|d, _| roster.contains(d));
        self.no.retain(|d, _| roster.contains(d));
        let before = self.kept.always.len();
        self.kept.always.retain(|d| roster.contains(d));
        before != self.kept.always.len()
    }
}

#[cfg_attr(test, allow(dead_code))]
const KEPT_ENTROPY: &[u8] = b"Orbiters.N4N0 VRChat across devices";

#[cfg_attr(test, allow(dead_code))]
fn kept_file(account: &str) -> Option<PathBuf> {
    let safe: String = account.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    Some(orbiters_core::paths::local_data_root().join(format!("vrchat-devices-{safe}.bin")))
}

/// Tests: each device's kept consent, in memory (never the person's folders).
#[cfg(test)]
static KEPT: Mutex<BTreeMap<String, Kept>> = Mutex::new(BTreeMap::new());

fn read_kept(account: &str, device: &str) -> Kept {
    let empty = Kept { account: account.to_string(), device: device.to_string(), ..Kept::default() };
    #[cfg(test)]
    return KEPT.lock().unwrap().get(&format!("{account}/{device}")).cloned().unwrap_or(empty);
    #[cfg(not(test))]
    {
        let Some(path) = kept_file(account) else { return empty };
        match orbiters_core::sealed::read::<Kept>(&path, KEPT_ENTROPY) {
            Ok(Some(k)) if k.account == account => Kept { device: device.to_string(), ..k },
            _ => empty,
        }
    }
}

fn write_kept(kept: &Kept) -> Result<(), String> {
    #[cfg(test)]
    {
        KEPT.lock().unwrap().insert(format!("{}/{}", kept.account, kept.device), kept.clone());
        Ok(())
    }
    #[cfg(not(test))]
    match kept_file(&kept.account) {
        Some(path) => orbiters_core::sealed::write(&path, kept, KEPT_ENTROPY).map_err(|e| format!("{e:#}")),
        None => Ok(()),
    }
}

// ---- The event host ---------------------------------------------------------------------------------------------------------

/// This device's part in its VRChat account's events.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Role {
    /// Its own pipeline, as before (no link, no lease, the switch off).
    #[default]
    Alone,
    /// It holds the pipeline; its followers get its messages.
    Host { user: String },
    /// It follows `host` for `user`'s events (its own pipeline stopped).
    Follow { host: DeviceId, user: String },
}

/// The lease as read from the mailbox: who holds it, whether VRChat runs there, and whether it is alive by the server's clock.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lease {
    pub host: DeviceId,
    pub vrchat_running: bool,
    pub alive: bool,
    /// How long it has left (server time), when alive.
    pub left_ms: u64,
}

/// What a device does about the lease of its account, given what it read: pure, so that it is tested alone.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum LeaseStep {
    /// Hold it (renewing it when due).
    Hold { renew: bool },
    /// Take it (none, lapsed, goodbye said, or VRChat runs here and not there).
    Claim,
    Follow(DeviceId),
}

pub(super) fn lease_step(lease: Option<&Lease>, me: &DeviceId, vrchat_here: bool, roster: &BTreeSet<DeviceId>) -> LeaseStep {
    match lease {
        Some(l) if l.alive && l.host == *me => LeaseStep::Hold { renew: l.left_ms < LEASE_RENEW_LEFT || l.vrchat_running != vrchat_here },
        // The device running VRChat is preferred; a holder that left the roster holds nothing.
        Some(l) if l.alive && roster.contains(&l.host) && !(vrchat_here && !l.vrchat_running) => LeaseStep::Follow(l.host),
        _ => LeaseStep::Claim,
    }
}

/// Forwarded messages, each applied once.
#[derive(Default)]
struct Seen {
    order: VecDeque<(u64, Instant)>,
    set: std::collections::HashSet<u64>,
}

impl Seen {
    fn first(&mut self, message: &str, now: Instant) -> bool {
        use std::hash::{Hash, Hasher};
        while let Some((h, at)) = self.order.front().copied() {
            if self.order.len() < SEEN_MOST && now.duration_since(at) < SEEN_FOR {
                break;
            }
            self.order.pop_front();
            self.set.remove(&h);
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        message.hash(&mut hasher);
        let h = hasher.finish();
        if !self.set.insert(h) {
            return false;
        }
        self.order.push_back((h, now));
        true
    }
}

/// What the host sends its followers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Events {
    pub v: u8,
    pub user: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub m: Vec<String>,
    /// The host's pipeline is up (or down), when that changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<bool>,
    /// Messages were missed (the host's pipeline was cut, or its queue was full): read the list again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resync: bool,
}

enum Forward {
    Message(String),
    Up(bool),
    Resync,
}

// ---- One account's share, between its actor, its link's handlers and the rest of the service -----------------------------

pub(super) struct Share {
    ctl: Weak<Controller>,
    generation: u64,
    fence: Arc<AtomicBool>,
    epoch: u64,
    pub(super) me: DeviceId,
    ctx: Ctx,
    pub(super) consents: Mutex<Consents>,
    /// The verified roster (minus this device) and the names the others publish, as the actor last saw them.
    roster: Mutex<BTreeMap<DeviceId, String>>,
    link: Mutex<Weak<Background>>,
    status: Mutex<Option<tokio::sync::watch::Receiver<LinkStatus>>>,
    pub(super) role: Mutex<Role>,
    /// The host's followers (until when each renewed), and its pipeline's last word.
    followers: Mutex<BTreeMap<DeviceId, Instant>>,
    host_up: AtomicBool,
    forward: Mutex<Option<mpsc::SyncSender<Forward>>>,
    /// The follower's own stand-in for the pipeline (the launcher's stop flag), and for whom.
    follow_stop: Mutex<Option<(Arc<AtomicBool>, String)>>,
    seen: Mutex<Seen>,
    /// When this device may ask the others for a session again (none: now; a nudge clears it).
    ask_after: Mutex<Option<Instant>>,
    asking: AtomicBool,
    /// "Getting your sign-in from…" was shown since the session went: periodic asks after it are silent.
    shown: AtomicBool,
    /// What the others' `vrcstate` items say (signed in, account, since in server ms), for the diagnostics.
    pub(super) others: Mutex<Vec<(bool, Option<String>, u64)>>,
    /// The server's time as this device estimates it, with when that was (for the diagnostics).
    server_now: Mutex<(u64, Instant)>,
    /// Wakes the actor (a question for the person, an answer to send).
    wake: Box<dyn Fn() + Send + Sync>,
    /// The asks already told to the person (system notification and notice), once each.
    told: Mutex<BTreeSet<String>>,
}

impl Share {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(ctl: &Shared, account: &str, generation: u64, fence: Arc<AtomicBool>, epoch: u64, me: DeviceId, ctx: Ctx, wake: Box<dyn Fn() + Send + Sync>) -> Arc<Share> {
        let kept = read_kept(account, &me.to_string());
        Arc::new(Share {
            ctl: Arc::downgrade(ctl),
            generation,
            fence,
            epoch,
            me,
            ctx,
            consents: Mutex::new(Consents { kept, ..Consents::default() }),
            roster: Mutex::new(BTreeMap::new()),
            link: Mutex::new(Weak::new()),
            status: Mutex::new(None),
            role: Mutex::new(Role::Alone),
            followers: Mutex::new(BTreeMap::new()),
            host_up: AtomicBool::new(false),
            forward: Mutex::new(None),
            follow_stop: Mutex::new(None),
            seen: Mutex::new(Seen::default()),
            ask_after: Mutex::new(None),
            asking: AtomicBool::new(false),
            shown: AtomicBool::new(false),
            others: Mutex::new(Vec::new()),
            server_now: Mutex::new((0, Instant::now())),
            wake,
            told: Mutex::new(BTreeSet::new()),
        })
    }

    /// The generation of the actor it belongs to.
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    /// The link this share's handlers serve (given once it started).
    pub(super) fn attach(&self, link: Weak<Background>, status: tokio::sync::watch::Receiver<LinkStatus>) {
        *self.link.locked() = link;
        *self.status.locked() = Some(status);
    }

    /// The link's handlers for this account (installed whatever the switch says; each request asks it).
    pub(super) fn handlers(self: &Arc<Self>) -> orbiters_link::Handlers {
        let (ask, nudge, follow, events, slot) = (self.clone(), self.clone(), self.clone(), self.clone(), self.clone());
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
            .on_request(wire::HOST_EVENTS, move |from, body| {
                let share = follow.clone();
                async move { Ok(share.subscribe(&from, &body).into()) }
            })
            .on_event(wire::HOST_EVENTS, move |from, body| {
                let share = events.clone();
                async move {
                    let _ = tokio::task::spawn_blocking(move || share.received(&from, &body)).await;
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
        let view = ctl.view();
        let switched = view.settings.experimental.device_link && view.settings.experimental.vrchat_devices && view.settings.devices.sync;
        (switched && ctl.devices_current(self.generation, &self.fence, self.epoch)).then_some(ctl)
    }

    fn known(&self, from: &orbiters_link::DeviceId) -> Option<DeviceId> {
        let id = sync_id(from);
        self.roster.locked().contains_key(&id).then_some(id)
    }

    fn name_of(&self, id: &DeviceId) -> String {
        self.roster.locked().get(id).cloned().filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string()[..6].to_string())
    }

    /// Whether `peer` is reached on a direct path (LAN or across the internet), never through a relay.
    fn direct(&self, peer: &DeviceId) -> bool {
        let Some(id) = link_id(peer) else { return false };
        self.status.locked().as_ref().is_some_and(|s| matches!(s.borrow().peers.get(&id), Some(PeerPath::Direct { .. })))
    }

    /// The giving side of the hand-over (on a blocking thread of the link's runtime).
    fn give(&self, from: &orbiters_link::DeviceId, body: &[u8]) -> Answer {
        let Some(ctl) = self.on() else { return Answer::Off };
        let Some(asker) = self.known(from) else { return Answer::Off };
        // Over a relay (were one configured), the session would cross a third party's server: only a direct path.
        if !self.direct(&asker) {
            return Answer::Off;
        }
        let Ok(ask) = serde_json::from_slice::<Ask>(body) else { return Answer::Off };
        if ask.v != 1 || ask.nonce.len() != 32 || ask.last.as_ref().is_some_and(|u| u.len() > 64) {
            return Answer::Off;
        }
        let Some(session) = ctl.vrchat_session() else { return Answer::NoSession };
        if ask.last.as_ref().is_some_and(|last| *last != session.by.user) {
            return Answer::OtherAccount;
        }
        let device = asker.to_string();
        match self.consents.locked().decide(&device, Instant::now()) {
            Decision::Give => {}
            Decision::Refuse => return Answer::No,
            Decision::AskThePerson => {
                (self.wake)();
                return Answer::Asked;
            }
        }
        // Asked again right before it leaves: the switches, the account, the roster and the path.
        if self.on().is_none() || self.known(from).is_none() || !self.direct(&asker) {
            return Answer::Off;
        }
        let handed = session.client.locked().hand_out();
        let (handed, user) = match handed {
            Ok(h) => h,
            Err(orbiters_core::vrchat_api::Error::Unauthorized) => return Answer::NoSession,
            Err(_) => return Answer::NoSession,
        };
        if user.id != session.by.user || ask.last.as_ref().is_some_and(|last| *last != user.id) {
            return Answer::OtherAccount;
        }
        let plain = zeroize::Zeroizing::new(handed.to_bytes());
        drop(handed);
        let Some(sealed) = seal(&asker, &binding(&self.ctx, &self.me, &asker, &ask.nonce), &plain) else { return Answer::Off };
        orbiters_core::log_info!("VRChat: this device's sign-in was given to another of your devices ({short})", short = &device[..6]); // i18n: not shown (the log)
        ctl.vrchat_shared_now();
        Answer::Given { sealed: b64(&sealed), user: user.id }
    }

    /// A device asks to follow this one's events for `user` (`{"follow": user}`): yes while this device is that account's host.
    fn subscribe(&self, from: &orbiters_link::DeviceId, body: &[u8]) -> Vec<u8> {
        let no = br#"{"ok":false}"#.to_vec();
        if self.on().is_none() {
            return no;
        }
        let Some(device) = self.known(from) else { return no };
        let Ok(asked) = serde_json::from_slice::<Value>(body) else { return no };
        let user = asked["follow"].as_str().unwrap_or_default();
        if !matches!(&*self.role.locked(), Role::Host { user: u } if u == user) {
            return no;
        }
        self.followers.locked().insert(device, Instant::now());
        let up = self.host_up.load(Ordering::SeqCst);
        format!(r#"{{"ok":true,"up":{up}}}"#).into_bytes()
    }

    /// The host's messages (on a blocking thread of the link's runtime): applied through the launcher's own path, once each,
    /// while this device follows that host for that account.
    fn received(&self, from: &orbiters_link::DeviceId, body: &[u8]) {
        let Some(ctl) = self.on() else { return };
        let Some(device) = self.known(from) else { return };
        let Ok(events) = serde_json::from_slice::<Events>(body) else { return };
        let following = matches!(&*self.role.locked(), Role::Follow { host, user } if *host == device && *user == events.user);
        let stop = self.follow_stop.locked().clone().filter(|(_, user)| *user == events.user).map(|(s, _)| s);
        let (true, Some(stop)) = (following, stop) else { return };
        let now = Instant::now();
        for message in events.m.iter().take(512) {
            if self.seen.locked().first(message, now) {
                ctl.launcher_message_of(&stop, message);
            }
        }
        if let Some(up) = events.up {
            ctl.launcher_pipeline_says(&stop, up);
        }
        if events.resync {
            ctl.launcher_resync_from_host(&stop);
        }
    }

    /// A follower asks a turn before a VRChat call (`{"f": family}`), or says VRChat told it to wait (`{"wait": ms}`).
    fn slot(&self, from: &orbiters_link::DeviceId, body: &[u8]) -> Vec<u8> {
        let refused = br#"{"w":null}"#.to_vec();
        if self.on().is_none() || !matches!(&*self.role.locked(), Role::Host { .. }) {
            return refused;
        }
        let Some(device) = self.known(from) else { return refused };
        if !self.followers.locked().contains_key(&device) {
            return refused;
        }
        let Ok(asked) = serde_json::from_slice::<Value>(body) else { return refused };
        if let Some(wait) = asked["wait"].as_u64() {
            orbiters_core::vrchat_api::host_told_to_wait(Duration::from_millis(wait));
            return br#"{"w":0}"#.to_vec();
        }
        let family = asked["f"].as_str().unwrap_or("other");
        let wait = orbiters_core::vrchat_api::host_turn(family);
        format!(r#"{{"w":{}}}"#, wait.as_millis().min(u64::MAX as u128)).into_bytes()
    }

    /// The host's pipeline said something: its followers get it (bounded; a full queue makes them read again).
    pub(super) fn forward_message(&self, message: &str) {
        self.forward(Forward::Message(message.to_string()));
    }

    pub(super) fn forward_up(&self, up: bool) {
        self.host_up.store(up, Ordering::SeqCst);
        self.forward(Forward::Up(up));
    }

    pub(super) fn forward_resync(&self) {
        self.forward(Forward::Resync);
    }

    fn forward(&self, item: Forward) {
        if self.followers.locked().is_empty() {
            return;
        }
        let tx = self.forward.locked().clone();
        if let Some(tx) = tx {
            if let Err(mpsc::TrySendError::Full(_)) = tx.try_send(item) {
                // The oldest wait; the followers will read the whole list once the queue has room.
                let _ = tx.try_send(Forward::Resync);
            }
        }
    }

    /// The host's sender of its followers' events: one thread, its own bounded queue, ended with the role.
    fn start_forwarding(self: &Arc<Self>, user: String) {
        let (tx, rx) = mpsc::sync_channel::<Forward>(FORWARD_MOST);
        *self.forward.locked() = Some(tx);
        let share = Arc::downgrade(self);
        let spawned = std::thread::Builder::new().name("vrchat-host-events".into()).spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut batch = Events { v: 1, user: user.clone(), ..Events::default() };
                let take = |f: Forward, batch: &mut Events| match f {
                    // One message too large for an event: the followers read the list again instead.
                    Forward::Message(m) if m.len() > EVENT_MOST => batch.resync = true,
                    Forward::Message(m) => batch.m.push(m),
                    Forward::Up(up) => batch.up = Some(up),
                    Forward::Resync => batch.resync = true,
                };
                take(first, &mut batch);
                while batch.m.iter().map(String::len).sum::<usize>() < EVENT_MOST / 2 {
                    match rx.try_recv() {
                        Ok(f) => take(f, &mut batch),
                        Err(_) => break,
                    }
                }
                let Some(share) = share.upgrade() else { return };
                let Ok(body) = serde_json::to_vec(&batch) else { continue };
                let now = Instant::now();
                let followers: Vec<DeviceId> = {
                    let mut f = share.followers.locked();
                    f.retain(|_, at| now.duration_since(*at) < FOLLOW_LIFE);
                    f.keys().copied().collect()
                };
                let Some(link) = share.link.locked().upgrade() else { return };
                for follower in followers {
                    if let Some(to) = link_id(&follower) {
                        let body = &body;
                        let _ = link.block_on(|l| async move { tokio::time::timeout(Duration::from_secs(5), l.notify(to, wire::HOST_EVENTS, body)).await });
                    }
                }
                drop(link);
            }
        });
        if spawned.is_err() {
            *self.forward.locked() = None;
        }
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

impl Drop for Share {
    /// The share ends with its link (or its actor): a follower's launcher opens its own pipeline again, and this process paces
    /// alone again.
    fn drop(&mut self) {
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

/// What the actor gives a turn of the share: its engine (the account's mailbox), its server, and whether its link runs.
pub(super) struct TurnOf<'a> {
    pub engine: &'a mut Engine,
    pub server: &'a mut dyn orbiters_sync::server::Server,
    pub now: u64,
    pub link_runs: bool,
    /// The roster (minus this device) with the names the others publish.
    pub roster: BTreeMap<DeviceId, String>,
}

impl Share {
    /// One turn of the actor (which alone owns the engine): the others' sign-ins, the lease, the role, asking for a session.
    pub(super) fn turn(self: &Arc<Self>, t: TurnOf<'_>) {
        let Some(ctl) = self.ctl() else { return };
        if !ctl.devices_current(self.generation, &self.fence, self.epoch) {
            return;
        }
        *self.server_now.locked() = (t.engine.time(t.now), Instant::now());
        *self.roster.locked() = t.roster.clone();
        let ids: BTreeSet<String> = t.roster.keys().map(|d| d.to_string()).collect();
        let changed = self.consents.locked().keep_only(&ids);
        if changed {
            let kept = self.consents.locked().kept.clone();
            if let Err(e) = write_kept(&kept) {
                orbiters_core::log_warn!("VRChat: what your devices may use could not be kept ({e})", e = e); // i18n: not shown (the log)
            }
        }
        // Who is signed in, without waiting for the client (held while VRChat answers).
        let user = ctl.vrchat_signed_in_now();
        let view = ctl.view();
        let switched = view.settings.experimental.device_link && view.settings.experimental.vrchat_devices && view.settings.devices.sync;
        let vrchat_here = view.vrchat.running;
        drop(view);
        // What the others know of this device's sign-in (for their diagnostics) only with the switch on: the server sees when
        // such an item changes.
        if switched {
            self.publish_state(&ctl, t.engine, user.as_deref(), t.now);
        }
        self.read_others(t.engine);
        let role = match (&user, switched && t.link_runs && t.engine.ready()) {
            (Some(user), true) => self.lease_turn(t.engine, t.server, user, vrchat_here, t.now),
            _ => {
                self.goodbye(t.engine, t.server, t.now);
                Role::Alone
            }
        };
        self.set_role(&ctl, role);
        if switched && t.link_runs && user.is_none() {
            self.maybe_ask(&ctl, t.engine);
        } else if user.is_some() {
            // Signed in: the next loss of the session asks at once, and says so.
            *self.ask_after.locked() = None;
            self.shown.store(false, Ordering::SeqCst);
        }
    }

    /// This device's `vrcstate` item, when what it says changed or its life runs low.
    fn publish_state(&self, ctl: &Shared, engine: &mut Engine, user: Option<&str>, now: u64) {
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
        let body = json!({ "in": signed_in, "user": user, "since": since });
        if let Err(f) = engine.write(&Engine::op_id(), STATE_KIND, &me, body, false, STATE_TTL_MS, now) {
            orbiters_core::log_warn!("VRChat: this device's sign-in could not be told to your devices ({f})", f = f); // i18n: not shown (the log)
        }
        let _ = ctl;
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
                // Each device about itself only.
                (s.writer.map(|w| w.to_string()).as_deref() == Some(r.source.as_str()) && s.writer != Some(self.me) && !r.deleted)
                    .then(|| (r.body["in"].as_bool().unwrap_or(false), r.body["user"].as_str().map(str::to_string), r.body["since"].as_u64().unwrap_or(0)))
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
            // A device claims for itself only.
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
        let claim = |engine: &mut Engine, server: &mut dyn orbiters_sync::server::Server| {
            let body = json!({ "host": self.me.to_string(), "vrchat": vrchat_here });
            let written = engine.write(&Engine::op_id(), LEASE_KIND, &source, body, false, LEASE_TTL_MS, now);
            if written.is_ok() {
                let _ = engine.flush(server, now);
            }
        };
        match lease_step(lease.as_ref(), &self.me, vrchat_here, &roster) {
            LeaseStep::Hold { renew } => {
                if renew {
                    claim(engine, server);
                }
                Role::Host { user: user.to_string() }
            }
            LeaseStep::Claim => {
                claim(engine, server);
                // Ours once the next read says so (another device may have claimed it just before: the server's order decides).
                let _ = engine.sync(server, now);
                match Self::lease_of(engine, user, now) {
                    Some(l) if l.alive && l.host == self.me => Role::Host { user: user.to_string() },
                    _ => Role::Alone,
                }
            }
            LeaseStep::Follow(host) => {
                // Following needs the host to say yes, over a direct link: else this device keeps its own pipeline.
                if !self.direct(&host) {
                    return Role::Alone;
                }
                let body = json!({ "follow": user }).to_string();
                let reply = self.call(&host, wire::HOST_EVENTS, body.as_bytes(), Duration::from_secs(3));
                let said = match reply {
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
        let Role::Host { user } = self.role.locked().clone() else { return };
        if !engine.ready() {
            return;
        }
        let source = format!("vrchat:{user}");
        if Self::lease_of(engine, &user, now).is_some_and(|l| l.alive && l.host == self.me) && engine.write(&Engine::op_id(), LEASE_KIND, &source, json!({ "host": self.me.to_string() }), true, LEASE_TTL_MS, now).is_ok() {
            let _ = engine.flush(server, now);
        }
    }

    /// The role changes: the forwarder, the shared pacing and the launcher's pipeline follow it.
    fn set_role(self: &Arc<Self>, ctl: &Shared, role: Role) {
        let before = std::mem::replace(&mut *self.role.locked(), role.clone());
        if before == role {
            return;
        }
        orbiters_core::log_info!("VRChat events: {what}", what = match &role { // i18n: not shown (the log)
            Role::Alone => "this device's own pipeline",          // i18n: not shown (the log)
            Role::Host { .. } => "this device holds them for your devices", // i18n: not shown (the log)
            Role::Follow { .. } => "from another of your devices",    // i18n: not shown (the log)
        });
        *self.forward.locked() = None;
        if !matches!(role, Role::Host { .. }) {
            self.followers.locked().clear();
        }
        if let Role::Host { user } = &role {
            self.start_forwarding(user.clone());
        }
        // Tests never touch the process-wide pacing (other tests' clients share it).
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
        // The launcher opens its pipeline again: its own, or the host's stand-in.
        ctl.launcher_events_moved();
    }

    /// The pipeline the launcher opens for `user`: the host's (this device follows it), or `None` (its own).
    pub(super) fn follows(&self, user: &str, stop: &Arc<AtomicBool>) -> bool {
        let following = matches!(&*self.role.locked(), Role::Follow { user: u, .. } if u == user);
        if following {
            *self.follow_stop.locked() = Some((stop.clone(), user.to_string()));
        }
        following
    }

    /// With no session here and the person not having signed out here: the devices reached directly are asked, the event host
    /// first, at most every [`ASK_AGAIN`] (at once after a nudge).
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
        let secret = engine.key().to_bytes();
        let share = self.clone();
        let ctl = ctl.clone();
        let spawned = std::thread::Builder::new().name("vrchat-handover".into()).spawn(move || {
            share.ask_round(&ctl, &secret, last, peers);
            share.asking.store(false, Ordering::SeqCst);
        });
        if spawned.is_err() {
            self.asking.store(false, Ordering::SeqCst);
        }
    }

    /// Asks `peers` in turn; the first session given (of the account expected) is taken. Says meanwhile where it comes from.
    fn ask_round(&self, ctl: &Shared, secret: &[u8; 32], last: Option<String>, peers: Vec<DeviceId>) {
        let started = Instant::now();
        let shown = self.name_of(&peers[0]);
        // Said the first time only (and after a nudge): a periodic ask is silent, the ordinary sign-in stays.
        let say = !self.shown.swap(true, Ordering::SeqCst);
        if say {
            ctl.vrchat_from_device(Some(shown.clone()));
        }
        let mut taken = false;
        let mut waiting = false;
        for peer in peers {
            if self.on().is_none() || ctl.vrchat_signed_in_now().is_some() {
                break;
            }
            let n = nonce();
            let body = serde_json::to_vec(&Ask { v: 1, last: last.clone(), nonce: n.clone() }).unwrap_or_default();
            let answer = match self.call(&peer, wire::SESSION_ASK, &body, ASK_WAIT) {
                Some(Reply::Ok(b)) => serde_json::from_slice::<Answer>(&b).ok(),
                _ => None,
            };
            let Some(Answer::Given { sealed, user }) = answer else {
                waiting |= answer == Some(Answer::Asked);
                continue;
            };
            // The account shown here, or the giver's when this device had none: never silently another.
            if last.as_ref().is_some_and(|l| *l != user) {
                continue;
            }
            let Some(plain) = unb64(&sealed).and_then(|s| open(secret, &binding(&self.ctx, &peer, &self.me, &n), &s)) else { continue };
            let Some(handed) = Handed::from_bytes(&plain) else { continue };
            drop(plain);
            if self.on().is_none() {
                break;
            }
            if ctl.vrchat_take_handed(handed, user, self.name_of(&peer)) {
                taken = true;
                break;
            }
        }
        if !taken {
            // Nobody's person is deciding: quiet for a long while (a nudge, a sign-in or a new device asks sooner).
            if !waiting {
                *self.ask_after.locked() = Some(Instant::now() + ASK_QUIET);
            }
            if say {
                // Shown a few seconds at least, then the ordinary sign-in comes back.
                let left = ASK_SHOWN.saturating_sub(started.elapsed());
                std::thread::sleep(left.min(ASK_SHOWN));
                ctl.vrchat_from_device_ends(&shown);
            }
        }
    }

    /// A device that asked its person, who said yes, tells this one: ask again now.
    pub(super) fn nudged(&self) {
        *self.ask_after.locked() = None;
        self.shown.store(false, Ordering::SeqCst);
        (self.wake)();
    }

    /// The person's answer to a device asking (pressed in My devices).
    pub(super) fn answer(self: &Arc<Self>, device: &str, consent: Consent) {
        if self.on().is_none() {
            return;
        }
        let changed = self.consents.locked().answer(device, consent, Instant::now());
        let Some(changed) = changed else { return };
        if changed {
            let kept = self.consents.locked().kept.clone();
            if let Err(e) = write_kept(&kept) {
                orbiters_core::log_warn!("VRChat: what your devices may use could not be kept ({e})", e = e); // i18n: not shown (the log)
                if let Some(ctl) = self.ctl() {
                    ctl.notify(NoticeKind::Warning, tr("N4N0 could not remember this answer: the device is asked again next time."));
                }
            }
        }
        if consent != Consent::No {
            // The device that asked is told to ask again (it gets the session now).
            if let Ok(id) = device.parse::<DeviceId>() {
                let share = self.clone();
                std::thread::spawn(move || {
                    if let Some(to) = link_id(&id) {
                        if let Some(link) = share.link.locked().upgrade() {
                            let _ = link.block_on(|l| async move { tokio::time::timeout(Duration::from_secs(5), l.notify(to, wire::SESSION_ASK, b"nudge")).await });
                        }
                    }
                });
            }
        }
    }

    /// "Always" taken back for a device.
    pub(super) fn revoke(&self, device: &str) {
        let changed = self.consents.locked().revoke(device);
        if changed {
            let kept = self.consents.locked().kept.clone();
            if let Err(e) = write_kept(&kept) {
                orbiters_core::log_warn!("VRChat: what your devices may use could not be kept ({e})", e = e); // i18n: not shown (the log)
            }
        }
    }

    /// The person signed out here (`true`: this device stops asking the others until they sign in here again), or signed in.
    pub(super) fn set_no_asking(&self, no: bool) {
        let kept = {
            let mut c = self.consents.locked();
            if c.kept.no_asking == no {
                return;
            }
            c.kept.no_asking = no;
            c.kept.clone()
        };
        if let Err(e) = write_kept(&kept) {
            orbiters_core::log_warn!("VRChat: what your devices may use could not be kept ({e})", e = e); // i18n: not shown (the log)
        }
    }

    /// Tests: how many forwarded messages were applied.
    #[cfg(test)]
    pub(super) fn seen_for_tests(&self) -> usize {
        self.seen.locked().order.len()
    }

    /// The questions up for the person, and the devices allowed always: for the view.
    pub(super) fn view(&self) -> (Vec<String>, BTreeSet<String>) {
        let now = Instant::now();
        let mut c = self.consents.locked();
        c.asks.retain(|(_, at)| now.duration_since(*at) < PROMPT_LIFE);
        (c.asks.iter().map(|(d, _)| d.clone()).collect(), c.kept.always.clone())
    }

    /// Each new question told once: a system notification (the tray, with the window closed) and a notice in the window.
    pub(super) fn tell(&self) {
        let Some(ctl) = self.on() else { return };
        let (asks, _) = self.view();
        for device in asks {
            if !self.told.locked().insert(device.clone()) {
                continue;
            }
            let name = device.parse::<DeviceId>().map(|d| self.name_of(&d)).unwrap_or_else(|_| device[..6.min(device.len())].to_string());
            let title = fill(&tr("Let {device} use your VRChat sign-in?"), &[("device", &name)]);
            let text = tr("Answer in N4N0, Settings, My devices: Always, This time or No.");
            let shown = crate::system_notice::here() && crate::system_notice::show(&title, text).map_err(|e| orbiters_core::log_warn!("VRChat: the notification was not shown ({e})", e = e)).is_ok(); // i18n: not shown (the log)
            let _ = shown;
            ctl.notify(NoticeKind::Info, format!("{title} {text}"));
        }
    }
}

// ---- The service's side -----------------------------------------------------------------------------------------------------

/// What this device knows of the member's other devices when a session ends here.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(super) struct Around {
    /// How many of the member's other devices say they are signed in to VRChat (none: not known, My devices off).
    pub others_signed_in: Option<usize>,
    pub others: Option<usize>,
    /// Another device said it signed in this many seconds before (by the server's clock as each estimated it: a diagnostic,
    /// never a decision).
    pub other_signed_in_s_before: Option<u64>,
    /// This device's part in the account's events.
    pub role: &'static str,
}

impl Controller {
    /// Every end of a VRChat session here, told to the diagnostics (always on; nothing personal).
    pub(super) fn start_vrchat_diagnostics(self: &Shared) {
        let weak = Arc::downgrade(self);
        orbiters_core::vrchat_api::set_session_end_sink(Some(Arc::new(move |end: &SessionEnd| {
            let around = weak.upgrade().map(|c| c.vrchat_around()).unwrap_or_default();
            record_end(end, &around);
        })));
    }

    fn vrchat_around(&self) -> Around {
        let Some(share) = self.devices_share() else { return Around { role: "alone", ..Around::default() } };
        let others = share.others.locked().clone();
        let (server_then, at) = *share.server_now.locked();
        let server_now = server_then + at.elapsed().as_millis() as u64;
        let before = others.iter().filter(|(signed_in, _, _)| *signed_in).filter_map(|(_, _, since)| server_now.checked_sub(*since)).min().map(|ms| ms / 1000);
        let role = match &*share.role.locked() {
            Role::Alone => "alone",
            Role::Host { .. } => "host",
            Role::Follow { .. } => "follower",
        };
        Around { others_signed_in: Some(others.iter().filter(|(s, _, _)| *s).count()), others: Some(others.len()), other_signed_in_s_before: before.filter(|s| *s <= 3600), role }
    }

    /// The launcher's pipeline for `user`: the event host's stand-in when this device follows one (true), else its own.
    pub(super) fn vrchat_follows(&self, user: &str, stop: &Arc<AtomicBool>) -> bool {
        self.devices_share().is_some_and(|s| s.follows(user, stop))
    }

    /// Whether this device follows another's events for `user`.
    pub(super) fn vrchat_following(&self, user: &str) -> bool {
        self.devices_share().is_some_and(|s| matches!(&*s.role.locked(), Role::Follow { user: u, .. } if u == user))
    }

    /// The pipeline's message, for this device's followers when it is the host.
    pub(super) fn vrchat_forward(&self, message: &str) {
        if let Some(share) = self.devices_share() {
            if matches!(&*share.role.locked(), Role::Host { .. }) {
                share.forward_message(message);
            }
        }
    }

    pub(super) fn vrchat_forward_up(&self, up: bool, missed: bool) {
        if let Some(share) = self.devices_share() {
            if matches!(&*share.role.locked(), Role::Host { .. }) {
                share.forward_up(up);
                if missed {
                    share.forward_resync();
                }
            }
        }
    }

    /// "Getting your sign-in from <device>…" (or nothing): for whom VRChat's status is now.
    pub(super) fn vrchat_from_device(&self, device: Option<String>) {
        let Some(stamp) = self.vrchat_now() else { return };
        self.publish_login(&stamp, |st, _| st.from_device = device);
    }

    /// The line goes, unless another took its place.
    pub(super) fn vrchat_from_device_ends(&self, device: &str) {
        let Some(stamp) = self.vrchat_now() else { return };
        self.publish_login(&stamp, |st, _| {
            if st.from_device.as_deref() == Some(device) {
                st.from_device = None;
            }
        });
    }

    /// A session given by another device, taken as a sign-in here (the sign-in's own path). Whether it was taken.
    pub(super) fn vrchat_take_handed(self: &Shared, handed: Handed, user: String, device: String) -> bool {
        self.vrchat_command_handed(handed, user, device)
    }

    /// The session here was given to another device: shown as shared from now on.
    pub(super) fn vrchat_shared_now(&self) {
        let Some(stamp) = self.vrchat_now() else { return };
        self.publish_login(&stamp, |st, rt| st.shared = rt.gate.shared());
    }

    /// The person signed out here, or signed in: whether this device asks the others for their session.
    pub(super) fn vrchat_asks_others(&self, ask: bool) {
        if let Some(share) = self.devices_share() {
            share.set_no_asking(!ask);
        } else if let Some(account) = self.devices_account() {
            // No share now (the link off): kept for when there is one.
            let device = self.devices_device().unwrap_or_default();
            let mut kept = read_kept(&account, &device);
            if kept.no_asking != !ask {
                kept.no_asking = !ask;
                if let Err(e) = write_kept(&kept) {
                    orbiters_core::log_warn!("VRChat: what your devices may use could not be kept ({e})", e = e); // i18n: not shown (the log)
                }
            }
        }
    }
}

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
    let path = orbiters_core::paths::logs_dir().join("vrchat-session-ends.jsonl");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > ENDS_MOST) {
        let _ = std::fs::rename(&path, path.with_extension("jsonl.1"));
    }
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

#[cfg(test)]
pub(super) static ENDS: Mutex<Vec<Value>> = Mutex::new(Vec::new());

#[cfg(test)]
#[path = "vrchat_devices_tests.rs"]
mod tests;
