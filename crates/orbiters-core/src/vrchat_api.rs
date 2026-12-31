//! An independent VRChat transport. Cookies never enter the Orbiters HTTP agent or API.
//! Blocking methods belong on background threads. No credentials, codes, cookies or response bodies are logged.
//! Reads, picture updates ([`replace_image`]), deliberate instance creation and self-invites.
use crate::locks::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, OnceLock,
};
use std::time::{Duration, Instant};
mod avatars;
mod builds;
mod favorites;
mod groups;
mod social;
pub mod through;
pub use builds::{windows_build, BuildDownload, OwnBuild, BUILD_MAX};
pub use favorites::{AvatarFavorite, AvatarFavoriteLimits, WorldFavorite, AVATAR_GROUPS_FREE, AVATAR_GROUP_MOST, WORLD_GROUP_MOST};
pub use groups::{art_body, EVENTS_PAGE as GROUP_EVENTS_PAGE, file_md5 as group_file_md5, post_create_body, role_create_body, role_update_body, Failure as GroupFailure, Refusal as GroupRefusal, FileDetail as GroupFile, GroupInstance, Inventory as GroupInventory, Members, NotLeft, Posts, MUTUALS_PAGE, PAGE as GROUP_PAGE, UPLOAD_MAX as GROUP_UPLOAD_MAX};
pub use social::{boop_body, choose_slot, invite_body, own_profile_body, own_status_body, MessageKind, SavedMessage, Slot, SLOTS as MESSAGE_SLOTS};

const BASE: &str = "https://api.vrchat.cloud/api/1";
const UA_CONTACT: &str = concat!(" blackorbit.eclaire@gmail.com");
pub(crate) fn user_agent() -> String {
    format!("Orbiters-N4N0/{}{UA_CONTACT}", crate::app_version())
}
const ENTROPY: &[u8] = b"Orbiters.N4N0 VRChat session";

/// A short-lived grant for one Orbiters identity. Revocation is permanent: a new grant needs a new client.
/// The deadline is checked even while the controller is waiting for a network response.
pub struct Gate {
    revoked: AtomicBool,
    /// The deadline, in nanoseconds after `base`: Orbiters saying yes again pushes it on ([`Gate::extend`]).
    base: Instant,
    expires: AtomicU64,
    operations: AtomicU64,
    /// Who its client is signed in as (the client says it as it changes): read without the client, which is held for as long
    /// as VRChat takes to answer.
    user: Mutex<Option<String>>,
    /// Whether its client's session is shared with another of the member's devices (sync 1130 S), read the same way.
    shared: AtomicBool,
    /// The Orbiters member (a digest of environment and id) this grant is for, when known: a session another device gave is
    /// usable under that member only (sync 1130 S, S04).
    owner: Mutex<Option<String>>,
    /// Its client's session is another app's (VRCX's), read without the client (round 3: the consent says so).
    borrowed: AtomicBool,
    /// Its client's session's version: changes whenever who is signed in changes (a sign-in, a sign-out, an end, a session
    /// taken): a session from another device is taken only over the version it was asked for (S04).
    version: AtomicU64,
}
impl Default for Gate {
    fn default() -> Self {
        Self::for_duration(Duration::ZERO)
    }
}
impl Gate {
    pub fn for_duration(lifetime: Duration) -> Self {
        let gate = Self { revoked: AtomicBool::new(false), base: Instant::now(), expires: AtomicU64::new(0), operations: AtomicU64::new(0), user: Mutex::new(None), shared: AtomicBool::new(false), owner: Mutex::new(None), borrowed: AtomicBool::new(false), version: AtomicU64::new(0) };
        gate.extend(lifetime);
        gate
    }
    pub fn allowed(&self) -> bool {
        !self.revoked.load(Ordering::Acquire) && (self.base.elapsed().as_nanos() as u64) < self.expires.load(Ordering::Acquire)
    }
    /// Who its client is signed in as, while it allows it ([`Client::signed_in_user_id`], for one that may not wait for it).
    pub fn signed_in_user_id(&self) -> Option<String> {
        self.allowed().then(|| self.user.locked().clone()).flatten()
    }
    /// A grant for the Orbiters member `owner` (a digest of environment and id).
    pub fn for_owner(lifetime: Duration, owner: Option<String>) -> Self {
        let gate = Self::for_duration(lifetime);
        *gate.owner.locked() = owner;
        gate
    }
    /// The Orbiters member it is for, when known.
    pub fn owner(&self) -> Option<String> {
        self.owner.locked().clone()
    }
    /// Whether its client's session is another app's (VRCX's).
    pub fn borrowed(&self) -> bool {
        self.borrowed.load(Ordering::Acquire)
    }
    /// Its client's session's version ([`Gate::version`]), read without the client.
    pub fn session_version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }
    /// Whether its client's session (signed in) is shared with another of the member's devices ([`Client::shared`]) and is this
    /// app's own (not VRCX's): a sign-out then says whether it is for this device only or everywhere.
    pub fn shared(&self) -> bool {
        self.shared.load(Ordering::Acquire)
    }
    /// Good for at least `lifetime` from now (never shorter than it was). A revoked gate stays revoked.
    pub fn extend(&self, lifetime: Duration) {
        let until = (self.base.elapsed() + lifetime).as_nanos().min(u64::MAX as u128) as u64;
        self.expires.fetch_max(until, Ordering::AcqRel);
    }
    /// Cancel queued personal work without disabling the separate logout transport.
    pub fn cancel_operations(&self) {
        self.operations.fetch_add(1, Ordering::AcqRel);
    }
    pub fn operation(&self, deadline: Instant) -> Operation {
        Operation { gate: self.operations.load(Ordering::Acquire), deadline }
    }
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }
}

/// Local dispatch authorization captured before waiting for the client lock.
#[derive(Clone, Copy)]
pub struct Operation { gate: u64, deadline: Instant }
impl Operation { pub fn with_deadline(self, deadline: Instant) -> Self { Self { deadline: self.deadline.min(deadline), ..self } } }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Error {
    Disabled,
    DeadlineExceeded,
    OutcomeUnknown,
    Unauthorized,
    WrongCode,
    RateLimited(Duration),
    Unavailable,
    InvalidResponse,
    Storage,
    NotFound,
    UnsafeUrl,
    /// The avatar or world was uploaded by another account.
    NotYours,
    /// VRChat's storage refused an upload.
    Upload,
    /// VRChat did not finish checking an upload in time.
    Processing,
    /// It goes through another of the member's computers, and this is only done on that one ([`through::ALLOWED`]).
    NotThrough,
    /// That computer's N4N0 is from before it could do this.
    OlderThere,
    /// That computer could not write down first what it was to do, so it did not do it.
    NotWrittenThere,
    /// That computer cannot read one of its lists of what was done, so it did not do it.
    NotReadThere,
    /// That computer has done as much for this one as it does in a minute or a day ([`through::A_MINUTE`], [`through::A_DAY`]).
    EnoughThere,
    /// None of the account's saved messages says it, and VRChat lets none change for this many minutes: nothing was sent.
    MessagesWait(u32),
    /// VRChat answered with an error status the request does not expect, with its message when it gave one.
    Refused(u16, String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DeadlineExceeded => f.write_str(tr("The request expired before it could be sent. Please try again.")),
            Self::OutcomeUnknown => f.write_str(tr("VRChat may have received the request. Check VRChat before trying again.")),
            Self::Disabled => f.write_str(tr("VRChat sign-in is not available for this Orbiters account.")),
            Self::Unauthorized => f.write_str(tr("Your VRChat session expired. Sign in again.")),
            Self::WrongCode => f.write_str(tr("That code was not accepted. Check it and try again.")),
            Self::RateLimited(d) => f.write_str(&tr!("VRChat is rate limiting requests. Try again in {seconds} seconds.", seconds = d.as_secs().max(1))),
            Self::Unavailable => f.write_str(tr("VRChat could not be reached. Try again shortly.")),
            Self::InvalidResponse => f.write_str(tr("VRChat returned an unexpected answer. Try again shortly.")),
            Self::Storage => f.write_str(tr("The VRChat session could not be saved securely on this computer.")),
            Self::NotFound => f.write_str(tr("VRChat does not show this item to your account.")),
            Self::UnsafeUrl => f.write_str(tr("VRChat returned an unsupported image address.")),
            Self::NotYours => f.write_str(tr("Only the VRChat account that uploaded it can change its picture.")),
            Self::Upload => f.write_str(tr("VRChat's storage did not accept the picture. Try again shortly.")),
            Self::Processing => f.write_str(tr("VRChat is still processing the picture. Try again in a minute.")),
            Self::NotThrough => f.write_str(tr("This can only be done on the computer that is signed in to VRChat.")),
            Self::OlderThere => f.write_str(tr("Update N4N0 on the computer that is signed in to VRChat.")),
            Self::NotWrittenThere => f.write_str(tr("The computer that is signed in to VRChat could not write down what it was to do, so it did nothing. Is its disk full?")),
            // (Both lists: read again at a start; left behind by leaving, `acts.bin` with the key that starting again replaces.)
            Self::NotReadThere => f.write_str(tr("The computer that is signed in to VRChat cannot read its list of what was done, so nothing was sent. Restart N4N0 there. If that does not help, leave My devices on that computer and start again there.")),
            Self::EnoughThere => f.write_str(&tr!("The computer that is signed in to VRChat does at most {minute} actions a minute and {day} a day for this one. Nothing was done: try again later.", minute = through::A_MINUTE, day = through::A_DAY)),
            Self::MessagesWait(minutes) => f.write_str(&tr!("VRChat lets each of your 12 saved messages change once an hour, and they all changed lately: try again in {minutes} min, or send it without a message.", minutes = minutes)),
            Self::Refused(status, message) if message.is_empty() => f.write_str(&tr!("VRChat refused the request (HTTP {status}). Try again shortly.", status = status)),
            Self::Refused(status, message) => f.write_str(&tr!("VRChat refused the request (HTTP {status}: {message}).", status = status, message = message)),
        }
    }
}
impl std::error::Error for Error {}
impl Error {
    /// The error's kind alone: what a log line about credentials may say (never VRChat's text, S19).
    pub fn class(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::DeadlineExceeded => "deadline",
            Self::OutcomeUnknown => "outcome_unknown",
            Self::Unauthorized => "unauthorized",
            Self::WrongCode => "wrong_code",
            Self::RateLimited(_) => "rate_limited",
            Self::Unavailable => "unavailable",
            Self::InvalidResponse => "invalid_response",
            Self::Storage => "storage",
            Self::NotFound => "not_found",
            Self::UnsafeUrl => "unsafe_url",
            Self::NotYours => "not_yours",
            Self::Upload => "upload",
            Self::Processing => "processing",
            Self::NotThrough => "not_through",
            Self::OlderThere => "older_there",
            Self::NotWrittenThere => "not_written_there",
            Self::NotReadThere => "not_read_there",
            Self::EnoughThere => "enough_there",
            Self::MessagesWait(_) => "messages_wait",
            Self::Refused(..) => "refused",
        }
    }
    /// Whether it says for certain that nothing reached VRChat (a refusal of VRChat's own did).
    pub fn never_left(&self) -> bool {
        matches!(self, Self::Disabled | Self::DeadlineExceeded | Self::Unavailable | Self::Upload | Self::NotThrough | Self::OlderThere | Self::NotWrittenThere | Self::NotReadThere | Self::EnoughThere | Self::MessagesWait(_))
    }
}
pub type Result<T> = std::result::Result<T, Error>;

/// Password/code carried over the authenticated local IPC link. Debug output never prints its contents.
#[derive(Clone, Serialize, Deserialize)]
pub struct Secret(pub String);
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("(hidden)")
    }
}

/// No Debug or public cookie access: the only serialization is inside encrypted local storage.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
struct Cookies {
    auth: String,
    two_factor_auth: String,
    /// Taken from another app's sign-in on this computer at the person's own press ([`Client::adopt`]): a sign-out here
    /// forgets it here and never tells VRChat, which would end that app's session too.
    /// Written only when true: an ordinary session's file holds the two cookies and nothing else, as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    borrowed: bool,
    /// Given to or taken from another of the member's own devices (sync 1130 S): the same session is in use there too, so a
    /// sign-out says whether it is for this device only or everywhere. Written only when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    shared: bool,
    /// Taken from another of the member's devices under this Orbiters member (a digest): never restored or carried to a grant
    /// of another member (S04). None for a session signed in here (as before: one per Windows user).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
}
/// A cookie value as RFC 6265 allows it: never another header or cookie.
fn cookie_octets(value: &str) -> bool {
    value.bytes().all(|b| b == 0x21 || (0x23..=0x2b).contains(&b) || (0x2d..=0x3a).contains(&b) || (0x3c..=0x5b).contains(&b) || (0x5d..=0x7e).contains(&b))
}
/// Another app's saved VRChat sign-in, its two cookies only ([`crate::vrchat_accounts::vrcx_session`]). No Debug of the
/// values, no copy anywhere but N4N0's own sealed session store.
pub struct Borrowed {
    pub(crate) auth: String,
    pub(crate) two_factor_auth: String,
}
impl std::fmt::Debug for Borrowed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Borrowed(hidden)")
    }
}
impl Borrowed {
    /// For tests: a borrowed session of these values.
    pub fn of(auth: &str, two_factor_auth: &str) -> Self {
        Self { auth: auth.into(), two_factor_auth: two_factor_auth.into() }
    }
}
/// This app's own VRChat session as it travels to another of the member's devices (sync 1130 S, the hand-over): its two cookies
/// and whether it was itself another app's. No Debug of the values; its only forms are [`Handed::to_bytes`] (sealed to the asking
/// device's key before it leaves the service) and N4N0's own sealed session store. The values are wiped when it is dropped.
#[derive(Clone)]
pub struct Handed {
    auth: String,
    two_factor_auth: String,
    borrowed: bool,
}
impl std::fmt::Debug for Handed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Handed(hidden)")
    }
}
impl Drop for Handed {
    fn drop(&mut self) {
        wipe(&mut self.auth);
        wipe(&mut self.two_factor_auth);
    }
}
/// Overwrites a string's bytes before it is freed (best effort: a copy the allocator moved earlier is not reached).
fn wipe(s: &mut String) {
    // SAFETY: zero bytes are valid UTF-8.
    unsafe { s.as_mut_vec().iter_mut().for_each(|b| std::ptr::write_volatile(b, 0)) };
    s.clear();
}
impl Handed {
    /// Version, then the two cookies and the borrowed mark, each length-prefixed. Wiped when dropped.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![1u8, u8::from(self.borrowed)];
        for v in [&self.auth, &self.two_factor_auth] {
            out.extend_from_slice(&(v.len() as u16).to_be_bytes());
            out.extend_from_slice(v.as_bytes());
        }
        out
    }
    /// `None` for anything that is not a session of this form, or whose values are not cookie values.
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let (&version, &borrowed) = (b.first()?, b.get(1)?);
        if version != 1 {
            return None;
        }
        let mut rest = &b[2..];
        let mut values = Vec::new();
        for _ in 0..2 {
            let len = u16::from_be_bytes(rest.get(..2)?.try_into().ok()?) as usize;
            let v = std::str::from_utf8(rest.get(2..2 + len)?).ok()?;
            if !cookie_octets(v) || v.len() > 4096 {
                return None;
            }
            values.push(v.to_string());
            rest = &rest[2 + len..];
        }
        if !rest.is_empty() || values[0].is_empty() || borrowed > 1 {
            return None;
        }
        let two_factor_auth = values.pop()?;
        let auth = values.pop()?;
        Some(Self { auth, two_factor_auth, borrowed: borrowed == 1 })
    }
    /// For tests: a session of these values.
    pub fn of(auth: &str, two_factor_auth: &str) -> Self {
        Self { auth: auth.into(), two_factor_auth: two_factor_auth.into(), borrowed: false }
    }
}

/// Why a session another device gave was not taken: the error, and what VRChat's one answer to it looked like (batch 1239).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotTaken {
    pub error: Error,
    pub look: Look,
}
/// The one look at a session given: where the taking stopped ("before" VRChat was asked, at the "look", or "keeping" it),
/// VRChat's status when it answered, and whether it asked for a second step. Nothing of VRChat's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub at: &'static str,
    pub status: Option<u16>,
    pub second_step: bool,
}

/// What ended a VRChat session here (sync 1130 S, diagnostics: nobody has verified that several sign-ins end sessions). Never
/// a cookie, an id, a name or a body: the call's shape, the status and how it was told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SessionEnd {
    /// The call VRChat answered so: its method and path, every id put away (`GET /users/:id`).
    pub call: String,
    pub status: u16,
    /// How it was told: `cookie_deleted` (VRChat's answer deleted the session cookie), `unauthorized_confirmed` (a 401, and
    /// the look at who is signed in said it is over), `code_asked_again` (that look asked for a two-factor code again),
    /// `look_cookie_deleted` (that look deleted the cookie), `unauthorized` (a 401 to a call with no look made).
    pub class: &'static str,
    /// Seconds since this session was signed in, restored or taken on this computer (none: not known).
    pub signed_in_for_s: Option<u64>,
    /// How the session came here: `sign_in`, `restored`, `vrcx`, `device` (another of the member's devices), `unknown`.
    pub origin: &'static str,
    /// Whether it was in use on another of the member's devices too (given or taken): VRChat may end it for one of them alone.
    pub shared: bool,
    /// Whose session it was: for comparing with the member's other devices' sign-ins of the same account, never written out.
    #[serde(skip)]
    pub user: Option<String>,
}

type EndSink = Arc<dyn Fn(&SessionEnd) + Send + Sync>;
fn end_sink() -> &'static Mutex<Option<EndSink>> {
    static SINK: OnceLock<Mutex<Option<EndSink>>> = OnceLock::new();
    SINK.get_or_init(|| Mutex::new(None))
}
/// Where every session's end is told (the desktop's diagnostics). Called on the thread that saw the end, with the client
/// held: it must not wait for anything.
pub fn set_session_end_sink(sink: Option<EndSink>) {
    *end_sink().locked() = sink;
}

/// When VRChat last answered anything, whatever it said.
static ANSWERED: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether VRChat answered within `lately`: this computer reaches others then.
pub fn answered_within(lately: Duration) -> bool {
    ANSWERED.locked().is_some_and(|at| at.elapsed() < lately)
}

/// `GET /users/usr_…/friends?n=1` → `GET /users/:id/friends`: what the call was, with nothing of whom.
pub fn call_shape(method: &str, url: &str) -> String {
    let path = url.split_once("/api/1").map(|(_, p)| p).or_else(|| url.split_once("://").map(|(_, r)| r.split_once('/').map_or("", |(_, p)| p))).unwrap_or("");
    let path = path.split(['?', '#']).next().unwrap_or("");
    // Another host than VRChat's API (a picture's storage): one fixed category, nothing of its path (S18).
    // Only VRChat's API host is an API route (a picture's address may hold "/api/1" in its path: round 3 S18).
    let host = url.split_once("://").map(|(_, r)| r.split(['/', '?', '#']).next().unwrap_or("")).unwrap_or("");
    if !host.eq_ignore_ascii_case("api.vrchat.cloud") || !url.contains("/api/1") {
        return format!("{method} (external)");
    }
    // Only words of VRChat's own routes are kept; every other segment is put away.
    let shaped: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).map(|s| ROUTE_WORDS.iter().copied().find(|w| *w == s).unwrap_or(":id")).collect();
    format!("{method} /{}", shaped.join("/"))
}

/// The words of VRChat's API routes this client calls: what a session end's call may show of its path.
const ROUTE_WORDS: &[&str] = &[
    "auth", "user", "users", "friends", "friend", "status", "notifications", "notification", "hide", "see", "accept", "invite", "request",
    "message", "messages", "worlds", "world", "avatars", "avatar", "select", "instances", "instance", "favorites", "favorite", "groups",
    "group", "members", "member", "posts", "roles", "events", "calendar", "file", "files", "image", "images", "inventory", "prints",
    "twofactorauth", "totp", "otp", "emailotp", "verify", "logout", "boop", "feedback", "playermoderations", "short", "online", "recent",
    "active", "search", "config", "health", "visits", "token", "feature", "permissions", "props", "items", "device", "code",
];

/// A device whose VRChat account's events another of the member's devices holds asks that one for a turn before each call of
/// that account (sync 1130 S, one rate budget). `None`: no answer (no link, another account): this device paces alone, as before.
pub trait SharedPace: Send + Sync {
    /// How long to wait before a call of `family` made by `user`'s session (zero: the turn is taken).
    fn ask(&self, user: &str, family: &'static str) -> Option<Duration>;
    /// VRChat asked this device to wait (a 429): the others wait too.
    fn told_to_wait(&self, wait: Duration);
}
fn shared_pace() -> &'static Mutex<Option<Arc<dyn SharedPace>>> {
    static PACE: OnceLock<Mutex<Option<Arc<dyn SharedPace>>>> = OnceLock::new();
    PACE.get_or_init(|| Mutex::new(None))
}
/// The longest a call waits for its turn from the event host before it is refused as rate limited (S10).
pub const SHARED_WAIT_MOST: Duration = Duration::from_secs(10);

/// The longest another computer's request waits behind this one's own before it is told to come again.
const YIELDS_MOST: Duration = Duration::from_secs(20);

/// Sets (or, with `None`, ends) the shared pacing of this process's VRChat calls.
pub fn set_shared_pace(pace: Option<Arc<dyn SharedPace>>) {
    *shared_pace().locked() = pace;
}
/// The process's own limiter, shared by every client of this process (the one [`Client::new`] gives).
fn process_limiter() -> Arc<Mutex<Limiter>> {
    static LIMITER: OnceLock<Arc<Mutex<Limiter>>> = OnceLock::new();
    LIMITER.get_or_init(Default::default).clone()
}
/// The families a device may ask a turn of (another name counts as `other`).
const FAMILIES: &[&str] = &["auth", "avatars", "favorites", "files", "friends", "group-writes", "groups", "images", "instances", "inventory", "invites", "notifications", "uploads", "users", "worlds", "other"];
/// The event host's answer to another device asking a turn of `family` (sync 1130 S): taken from this process's own limiter
/// (zero: taken), or how long to wait; a wait VRChat asked for counts for everyone.
/// A family name another device sent, as this client's limiter knows it (`other` for any other).
pub fn family_of(name: &str) -> &'static str {
    FAMILIES.iter().copied().find(|f| *f == name).unwrap_or("other")
}
pub fn host_turn(family: &str) -> Duration {
    let family = family_of(family);
    let limiter = process_limiter();
    let mut limiter = limiter.locked();
    let now = Instant::now();
    let wait = limiter.wait(family, now);
    if wait.is_zero() {
        limiter.used(family, now);
    }
    wait
}
/// Another device was told to wait by VRChat: so is this one, and every device that asks it.
pub fn host_told_to_wait(wait: Duration) {
    let until = Instant::now() + wait.min(Duration::from_secs(3600));
    let limiter = process_limiter();
    let mut limiter = limiter.locked();
    limiter.blocked = Some(limiter.blocked.map_or(until, |old| old.max(until)));
}
impl Cookies {
    fn header(&self) -> String {
        [("auth", &self.auth), ("twoFactorAuth", &self.two_factor_auth)]
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
    fn absorb(&mut self, headers: &[String]) {
        for header in headers {
            let Some((name, value)) = header.split(';').next().unwrap_or_default().split_once('=') else { continue };
            // Cookie values are opaque RFC 6265 cookie-octets, never additional headers or cookies.
            if !cookie_octets(value) {
                continue;
            }
            let expired = header.split(';').filter_map(|a| a.trim().split_once('=')).any(|(name, value)| {
                if name.eq_ignore_ascii_case("max-age") {
                    return value.trim().parse::<i64>().is_ok_and(|n| n <= 0);
                }
                name.eq_ignore_ascii_case("expires")
                    && time::OffsetDateTime::parse(value.trim(), &time::format_description::well_known::Rfc2822)
                        .is_ok_and(|date| date <= time::OffsetDateTime::now_utc())
            });
            let value = if expired { "" } else { value };
            match name.trim() {
                "auth" => self.auth = value.into(),
                "twoFactorAuth" => self.two_factor_auth = value.into(),
                _ => {}
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TwoFactor {
    Totp,
    Email,
    Recovery,
}
impl TwoFactor {
    pub fn label(self) -> &'static str {
        match self {
            Self::Totp => tr("Authenticator code"),
            Self::Email => tr("Email code"),
            Self::Recovery => tr("Recovery code"),
        }
    }
    fn path(self) -> &'static str {
        match self {
            Self::Totp => "totp",
            Self::Email => "emailotp",
            Self::Recovery => "otp",
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub user_icon: String,
    #[serde(default)]
    pub icon_url: String,
    #[serde(default)]
    pub current_avatar_thumbnail_image_url: String,
    #[serde(default)]
    pub current_avatar_image_url: String,
}
impl User {
    /// The person's picture as VRChat's client shows it: `iconUrl` (VRChat's own choice) first, as
    /// [`crate::launcher_feed::ICON_FIELDS`].
    pub fn picture(&self) -> &str {
        [&self.icon_url, &self.user_icon, &self.current_avatar_thumbnail_image_url, &self.current_avatar_image_url]
            .into_iter()
            .find(|url| !url.is_empty())
            .map_or("", String::as_str)
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Avatar {
    pub id: String,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub thumbnail_image_url: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub image_url: String,
    /// The account that uploaded it (`usr_…`); empty when the answer did not say.
    #[serde(default, deserialize_with = "null_as_default")]
    pub author_id: String,
    /// `public` or `private`; empty when the answer did not say (Orbiters' fallback says nothing of it).
    #[serde(default, deserialize_with = "null_as_default")]
    pub release_status: String,
    /// Who uploaded it, its description (the Public Avatars gallery shows them).
    #[serde(default, deserialize_with = "null_as_default")]
    pub author_name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub description: String,
    /// Its builds: each one's platform (`standalonewindows`, `android`, `ios`) and, where VRChat says it, its rank.
    #[serde(default, deserialize_with = "null_as_default")]
    pub unity_packages: Vec<UnityPackage>,
    /// Its rank on each platform, as VRChat's newer answers give it (`{"standalonewindows": "Good"}`).
    #[serde(default, deserialize_with = "null_as_default")]
    pub performance: std::collections::BTreeMap<String, serde_json::Value>,
    /// The rest of VRChat's record (community spec `Avatar`), for Public Avatars' details: when it was made and last
    /// uploaded, its upload count, its tags and styles, its credits, whether VRChat features it, its marketplace listing.
    #[serde(default, rename = "created_at", deserialize_with = "null_as_default")]
    pub created_at: String,
    #[serde(default, rename = "updated_at", deserialize_with = "null_as_default")]
    pub updated_at: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub version: u64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub tags: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub styles: AvatarStyles,
    #[serde(default, deserialize_with = "null_as_default")]
    pub acknowledgements: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub featured: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub product_id: String,
    #[serde(default)]
    pub lowest_price: Option<i64>,
    #[serde(default)]
    pub highest_price: Option<i64>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub listing_date: String,
}
/// An avatar's styles (VRChat's `/avatarStyles` names).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AvatarStyles {
    #[serde(deserialize_with = "null_as_default")]
    pub primary: String,
    #[serde(deserialize_with = "null_as_default")]
    pub secondary: String,
    pub supplementary: Vec<String>,
}
/// A JSON `null` read as the type's default.
/// VRChat's answer about a `what` could not be read: where, never what it said (production 12-25: "project picture …
/// invalid response, code 0" left no way to tell a cut download from an unexpected field).
fn unreadable(what: &'static str, bytes: usize, e: &serde_json::Error) -> Error {
    let kind = match e.classify() {
        serde_json::error::Category::Data => "an unexpected value", // i18n: not shown (the log)
        serde_json::error::Category::Eof => "an early end", // i18n: not shown (the log)
        _ => "no JSON", // i18n: not shown (the log)
    };
    crate::log_info!("VRChat: the answer about a {what} has {kind} at byte {at} of {bytes}", what = crate::app_log::Word(what), kind = crate::app_log::Word(kind), at = e.column(), bytes = bytes); // i18n: not shown (the log)
    Error::InvalidResponse
}
fn null_as_default<'de, D: serde::Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> std::result::Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}
/// One build of an avatar.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct UnityPackage {
    #[serde(deserialize_with = "null_as_default")]
    pub platform: String,
    pub performance_rating: Option<String>,
    /// Its file (`…/file/file_…/<version>/file`), only on `/avatars/{id}`; its version, Unity's version, its variant
    /// (`standard`, `impostor`, `security`), the impostor maker's version when it has one, when it was uploaded.
    pub asset_url: Option<String>,
    #[serde(deserialize_with = "null_as_default")]
    pub asset_version: u64,
    #[serde(deserialize_with = "null_as_default")]
    pub unity_version: String,
    pub variant: Option<String>,
    pub impostorizer_version: Option<String>,
    #[serde(rename = "created_at")]
    pub created_at: Option<String>,
}
impl UnityPackage {
    /// Its file's id and version, from its address.
    pub fn file(&self) -> Option<(String, u64)> {
        // Only VRChat's own file service: an address elsewhere is never asked about.
        let rest = self.asset_url.as_deref()?.strip_prefix("https://api.vrchat.cloud/api/1/file/")?;
        let mut parts = rest.split('/');
        let id = parts.next()?;
        let version = parts.next()?.parse().ok()?;
        (id.starts_with("file_") && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')).then(|| (id.to_string(), version))
    }
}
/// What VRChat measured of an uploaded avatar file (`/analysis/{fileId}/{version}`): its download and unpacked sizes, and
/// a few of its counts.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct FileAnalysis {
    pub file_size: u64,
    pub uncompressed_size: u64,
    pub avatar_stats: AvatarStats,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AvatarStats {
    pub total_polygons: u64,
    pub material_count: u64,
    pub phys_bone_component_count: u64,
    pub bone_count: u64,
}
impl Avatar {
    /// VRChat says anybody may wear it.
    pub fn public(&self) -> bool {
        self.release_status == "public"
    }
}
/// A world as VRChat describes it to the signed-in account (its own private uploads too).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct World {
    #[serde(deserialize_with = "null_as_default")]
    pub id: String,
    #[serde(deserialize_with = "null_as_default")]
    pub name: String,
    #[serde(deserialize_with = "null_as_default")]
    pub thumbnail_image_url: String,
    #[serde(deserialize_with = "null_as_default")]
    pub image_url: String,
    #[serde(deserialize_with = "null_as_default")]
    pub author_id: String,
    #[serde(deserialize_with = "null_as_default")]
    pub author_name: String,
    #[serde(deserialize_with = "null_as_default")]
    pub description: String,
    pub capacity: Option<u32>,
    pub recommended_capacity: Option<u32>,
    #[serde(deserialize_with = "null_as_default")]
    pub tags: Vec<String>,
    pub visits: Option<u64>,
    pub favorites: Option<u64>,
    /// Live enumeration uses a fresh world response, never the day-long metadata cache.
    #[serde(deserialize_with = "null_as_default")]
    pub instances: Vec<(String, u32, serde_json::Value)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstanceAccess { Public, FriendsPlus, Friends, InvitePlus, Invite, GroupPublic, GroupPlus, Group, Unknown }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CreateAccess { Public, FriendsPlus, Friends, InvitePlus, Invite }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstanceRegion { Us, Use, Eu, Jp }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldInstance {
    pub world: String,
    /// Exact opaque instanceId supplied by VRChat; never rebuild it from its number.
    pub id: String,
    pub access: InstanceAccess,
    pub region: String,
    pub occupants: u32,
    pub capacity: Option<u32>,
    pub friends: Option<u32>,
    pub full: bool,
    pub closed: bool,
    pub can_join: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorldInstances {
    pub items: Vec<WorldInstance>,
    /// A lookup was hidden, missing or null; this is not evidence of closure.
    pub unavailable: usize,
    /// Exact remaining IDs for the next bounded batch. Never invite without a returned permit.
    pub remaining: Vec<String>,
}

/// How many people an instance had (`wrld_…:…`) as VRChat last said it, and when: noted from the answers read for something else
/// (a world with its open instances, an instance looked up), never asked for.
static PEOPLE: std::sync::Mutex<Option<HashMap<String, (u32, Instant)>>> = std::sync::Mutex::new(None);
/// How long such a count is worth showing.
const PEOPLE_FOR: Duration = Duration::from_secs(600);

/// The avatar each account wears, as VRChat last said it in an answer read for something else, or the app put it on: never asked
/// for (Home's Wearing while VRChat is not running, batch 1252).
static WEARS: std::sync::Mutex<Option<HashMap<String, String>>> = std::sync::Mutex::new(None);

/// `user` wears `avatar` now; anything that is no avatar's id is left out.
pub fn note_wears(user: &str, avatar: &str) {
    if user.starts_with("usr_") && crate::contracts::avatar_gun::is_avatar_id(avatar) {
        WEARS.locked().get_or_insert_with(HashMap::new).insert(user.into(), avatar.into());
    }
}

/// [`note_wears`] from VRChat's answer about the account itself (`currentAvatar`).
fn note_account(account: &serde_json::Value) {
    let of = |key: &str| account.get(key).and_then(serde_json::Value::as_str).unwrap_or_default();
    note_wears(of("id"), of("currentAvatar"));
}

/// The avatar `user` wears, when VRChat said it.
pub fn account_wears(user: &str) -> Option<String> {
    WEARS.locked().as_ref()?.get(user).cloned()
}

fn note_people(world: &str, instance: &str, people: u32) {
    let mut all = PEOPLE.locked();
    let all = all.get_or_insert_with(HashMap::new);
    if all.len() >= 2048 {
        all.retain(|_, (_, at)| at.elapsed() < PEOPLE_FOR);
    }
    all.insert(format!("{world}:{instance}"), (people, Instant::now()));
}

/// How many people `instance` of `world` has, when VRChat said it in the last ten minutes; asks nothing.
pub fn people_in(world: &str, instance: &str) -> Option<u32> {
    let all = PEOPLE.locked();
    all.as_ref()?.get(&format!("{world}:{instance}")).filter(|(_, at)| at.elapsed() < PEOPLE_FOR).map(|(n, _)| *n)
}

fn instance_details(v: &serde_json::Value, world: &str, id: Option<&str>) -> Result<WorldInstance> {
    let instance = v["instanceId"].as_str().filter(|s| !s.is_empty()).ok_or(Error::InvalidResponse)?;
    if v["worldId"].as_str() != Some(world) || id.is_some_and(|id| id != instance) { return Err(Error::InvalidResponse); }
    let access = match v["accessType"].as_str() {
        Some("public") => InstanceAccess::Public, Some("friendsPlus") => InstanceAccess::FriendsPlus,
        Some("friends") => InstanceAccess::Friends, Some("invitePlus") => InstanceAccess::InvitePlus,
        Some("invite") => InstanceAccess::Invite, Some("groupPublic") => InstanceAccess::GroupPublic,
        Some("groupPlus") => InstanceAccess::GroupPlus, Some("group") => InstanceAccess::Group,
        _ => InstanceAccess::Unknown,
    };
    let occupants = v["n_users"].as_u64().and_then(|n| n.try_into().ok()).ok_or(Error::InvalidResponse)?;
    note_people(world, instance, occupants);
    let capacity = v["capacity"].as_u64().or_else(|| v["world"]["capacity"].as_u64()).and_then(|n| u32::try_from(n).ok());
    let full = v["full"].as_bool().unwrap_or(false) || v["hasCapacityForYou"].as_bool() == Some(false)
        || capacity.is_some_and(|c| occupants >= c);
    // Closed only when VRChat says it closed (`closedAt` past, `hardClose`). `active: false` is not that: an instance
    // nobody has entered yet says it, every new one included (measured 2026-11-15: POST /instances and the GET after it
    // answer `"active": false, "closedAt": null, "hardClose": null` for a Friends+ instance of Popcorn Cinema), and
    // VRChat opens it when someone arrives. Read as closed, it made every new instance unjoinable (L-invite-error).
    let closed = v["hardClose"].as_bool() == Some(true) || v["closedAt"].as_str().is_some_and(|s|
        time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
            .map_or(true, |t| t <= time::OffsetDateTime::now_utc()));
    let friends = v["users"].as_array().filter(|users| users.iter().all(|u| u["isFriend"].is_boolean()))
        .map(|users| users.iter().filter(|u| u["isFriend"].as_bool() == Some(true)).count() as u32);
    Ok(WorldInstance { world: world.into(), id: instance.into(), access, region: v["region"].as_str().unwrap_or_default().into(),
        occupants, capacity, friends, full, closed, can_join: !full && !closed && access != InstanceAccess::Unknown })
}

/// An instance's short name in VRChat's answer: `shortName`, else `secureName`, letters and digits only.
fn short_name_of(v: &serde_json::Value) -> Option<String> {
    let valid = |key: &str| v[key].as_str().filter(|s| crate::vrchat_launch::is_short_name(s)).map(str::to_owned);
    valid("shortName").or_else(|| valid("secureName"))
}

fn instance_body(world: &str, owner: &str, access: CreateAccess, region: InstanceRegion) -> serde_json::Value {
    let kind = match access { CreateAccess::Public => "public", CreateAccess::FriendsPlus => "hidden", CreateAccess::Friends => "friends", _ => "private" };
    let mut body = serde_json::json!({"worldId": world, "type": kind, "region": region, "canRequestInvite": access == CreateAccess::InvitePlus});
    if access != CreateAccess::Public { body["ownerId"] = owner.into(); }
    body
}
/// Whether `instance` (as VRChat's log writes it: `11027~private(usr_…)~region(eu)~nonce(…)`) is a private instance
/// `owner` owns: the strict kind only. Invite+ (`~canRequestInvite`), friends, hidden (friends+), group and public
/// instances are not, nor is one anybody else owns.
pub fn private_instance_of(instance: &str, owner: &str) -> bool {
    let mut parts = instance.split('~');
    let number = parts.next().unwrap_or_default();
    if number.is_empty() || !number.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let mut private = false;
    for part in parts {
        match part.split_once('(') {
            Some(("private", who)) => private = !owner.is_empty() && who.strip_suffix(')') == Some(owner),
            Some(("region" | "nonce", _)) => {}
            // `canRequestInvite`, `friends(…)`, `hidden(…)`, `group(…)`, and whatever VRChat adds next.
            _ => return false,
        }
    }
    private
}

/// The instance VRChat says it made for `POST /instances`: its `instanceId`, else what follows the world in its
/// `location`, when that is `world` and a private instance of `owner`.
fn created_instance(reply: &serde_json::Value, world: &str, owner: &str) -> Option<String> {
    let text = |key: &str| reply.get(key).and_then(serde_json::Value::as_str);
    let instance = text("instanceId").map(str::to_owned).or_else(|| {
        let (at, instance) = text("location")?.split_once(':')?;
        (at == world).then(|| instance.to_owned())
    })?;
    if text("worldId").is_some_and(|w| w != world) {
        return None;
    }
    private_instance_of(&instance, owner).then_some(instance)
}

/// What a picture belongs to, told by its ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Avatar,
    World,
}
impl Kind {
    pub fn of(id: &str) -> Option<Self> {
        if id.starts_with("avtr_") {
            Some(Self::Avatar)
        } else if id.starts_with("wrld_") {
            Some(Self::World)
        } else {
            None
        }
    }
    /// Its API collection, which is also the request family it is paced in.
    fn collection(self) -> &'static str {
        match self {
            Self::Avatar => "avatars",
            Self::World => "worlds",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Avatar => tr("Avatar"),
            Self::World => tr("World"),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Login {
    SignedIn(User),
    TwoFactor(Vec<TwoFactor>),
}
fn parse_login(body: &[u8]) -> Result<Login> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse)?;
    if let Some(methods) = v.get("requiresTwoFactorAuth").and_then(|v| v.as_array()) {
        let methods: Vec<_> = methods
            .iter()
            .filter_map(|m| match m.as_str()? {
                "totp" => Some(TwoFactor::Totp),
                "emailOtp" => Some(TwoFactor::Email),
                "otp" => Some(TwoFactor::Recovery),
                _ => None,
            })
            .collect();
        if methods.is_empty() {
            return Err(Error::InvalidResponse);
        }
        return Ok(Login::TwoFactor(methods));
    }
    note_account(&v);
    let user: User = serde_json::from_value(v).map_err(|_| Error::InvalidResponse)?;
    if !user.id.starts_with("usr_") {
        return Err(Error::InvalidResponse);
    }
    Ok(Login::SignedIn(user))
}

/// Individually URL-encode the two fields before joining them (VRChat's Basic auth contract).
pub fn basic_header(username: &str, password: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{}:{}", encode(username), encode(password)))) // i18n: not shown (an HTTP header)
}
/// A path segment as VRChat's firewall takes it: RFC 3986's path characters stay as they are (an instance's `~`, `(`,
/// `)`, `,` and `:`, which VRChat refuses percent-encoded with 400 "malformed url"), anything else is percent-encoded.
pub(crate) fn path_segment(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~!$&'()*+,;=:@".contains(&b) {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// VRChat's message in an error answer (`{"error":{"message":"\"malformed url\"","status_code":400}}`), short and
/// without its quotes and the one-dot leader it ends some with.
fn error_message(body: &[u8]) -> String {
    let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let m = v["error"]["message"].as_str().or(v["error"].as_str()).unwrap_or_default();
    let m = m.trim().trim_matches('"').trim_end_matches(['\u{2024}', '.']).trim();
    m.chars().take(120).collect()
}

/// Whether VRChat's answer for an instance says it is open: closed when it has closed (`closedAt`, `hardClose`) or
/// says so (`active`), or when it is `null` (VRChat's answer for an instance it does not know); open when it is the
/// instance (`active` is optional, true by default).
fn instance_open(v: &serde_json::Value) -> Option<bool> {
    if v.is_null() {
        return Some(false);
    }
    if !v.is_object() {
        return None;
    }
    if v["closedAt"].as_str().is_some_and(|c| !c.is_empty()) || v["hardClose"] == true {
        return Some(false);
    }
    v["active"].as_bool().or_else(|| (v["id"].is_string() || v["instanceId"].is_string()).then_some(true))
}

/// The API path of a page of a world list, one more world asked than a page holds (its being there says another page
/// follows): `GET /worlds?search=…&sort=relevance`, `/worlds?sort=popularity&order=descending`, `/worlds?sort=heat&order=descending`, `/worlds/active`,
/// `/worlds/favorites` (public worlds only but for the account's own favorites).
pub fn world_list_path(list: &crate::maps::WorldList, page: usize) -> String {
    use crate::maps::{WorldList, FOUND_PAGE, FOUND_PAGES};
    let (n, offset) = (FOUND_PAGE + 1, page.min(FOUND_PAGES) * FOUND_PAGE);
    match list {
        WorldList::Search(q) => {
            let q: String = q.trim().chars().take(crate::maps::SEARCH_MAX).collect();
            format!("/worlds?search={}&sort=relevance&releaseStatus=public&n={n}&offset={offset}", encode(&q))
        }
        WorldList::Popular => format!("/worlds?sort=popularity&order=descending&releaseStatus=public&n={n}&offset={offset}"),
        WorldList::Trending => format!("/worlds?sort=heat&order=descending&releaseStatus=public&n={n}&offset={offset}"),
        WorldList::Active => format!("/worlds/active?n={n}&offset={offset}"),
        WorldList::Favorites => format!("/worlds/favorites?n={n}&offset={offset}"),
        WorldList::Spotlight(row) => format!("/worlds?tag={}&sort=updated&order=descending&releaseStatus=public&n={n}&offset={offset}", row.tag()),
        WorldList::Row(row) => {
            let (sort, tag) = row.query();
            let tag = tag.map(|t| format!("tag={t}&")).unwrap_or_default();
            format!("/worlds?{tag}sort={sort}&order=descending&releaseStatus=public&n={n}&offset={offset}")
        }
        WorldList::FavoriteGroup(group) => format!("/worlds/favorites?tag={}&n={n}&offset={offset}", encode(group)),
    }
}

/// `GET /favorite/groups`' groups of `kind` (`world`, `avatar`): tag and name (the tag when it has none), in VRChat's
/// order. A group of another type, or with a tag that is not a plain word, is left out.
fn parse_favorite_groups(body: &[u8], kind: &str) -> Result<Vec<(String, String)>> {
    let list: Vec<serde_json::Value> = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse)?;
    Ok(list
        .iter()
        .filter(|g| g["type"] == kind)
        .filter_map(|g| {
            let tag = g["name"].as_str().filter(|t| !t.is_empty() && t.len() <= 64 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))?;
            let name = g["displayName"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(tag);
            Some((tag.to_string(), name.to_string()))
        })
        .collect())
}

/// VRChat's `LimitedWorld` list as the Map explorer's worlds (pictures over https only: they are shown, fetched without
/// any credential, by the public picture loader), at most a page, and whether it held more. A world shaped otherwise is
/// left out, never the list.
fn parse_world_list(body: &[u8]) -> Result<(Vec<crate::maps::FoundWorld>, bool)> {
    let list: Vec<serde_json::Value> = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse)?;
    let more = list.len() > crate::maps::FOUND_PAGE;
    let text = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let whole = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_u64());
    let picture = |v: &serde_json::Value, k: &str| text(v, k).filter(|u| u.starts_with("https://"));
    let worlds = list
        .iter()
        .filter_map(|v| {
            let id = text(v, "id").filter(|id| crate::vrchat_log::is_world_id(id))?;
            let world = crate::maps::World {
                name: text(v, "name").unwrap_or_else(|| id.clone()),
                author_name: text(v, "authorName"),
                description: text(v, "description"),
                image_url: picture(v, "imageUrl"),
                thumbnail_url: picture(v, "thumbnailImageUrl").or_else(|| picture(v, "imageUrl")),
                capacity: whole(v, "capacity").map(|n| n.min(u32::MAX as u64) as u32),
                visits: whole(v, "visits"),
                favorites: whole(v, "favorites"),
                tags: v
                    .get("tags")
                    .and_then(|t| t.as_array())
                    .map(|t| t.iter().filter_map(|t| t.as_str().map(str::to_string)).take(64).collect())
                    .unwrap_or_default(),
                performance: None,
                world_id: id,
            };
            Some(crate::maps::FoundWorld { world, occupants: whole(v, "occupants").map(|n| n.min(u32::MAX as u64) as u32), pictures: 0, preview: false, vrc_search: None })
        })
        .take(crate::maps::FOUND_PAGE)
        .collect();
    Ok((worlds, more))
}

pub(crate) fn encode(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char)
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

struct Request {
    method: &'static str,
    url: String,
    cookie: String,
    basic: Option<String>,
    body: Option<String>,
    /// Bytes for a storage address VRChat handed out: sent alone, with their type and MD5 and no cookie.
    upload: Option<Upload>,
    /// Asked as it is handed to the network, when it changes something.
    handoff: Option<crate::handoff::Handoff>,
    /// A `multipart/form-data` body (`/file/image`), sent with the session's cookie.
    form: Option<Form>,
    /// When whoever asked stops waiting (the operation's deadline): the connection, the answer and its body are given up
    /// then, never left running past it on the client's lock (Astra 1214 SOC-04).
    deadline: Option<Instant>,
}
/// What lets one write out: asked once, when its request is made and about to be handed to the network, with nothing left to
/// wait for; what it gives is held until VRChat answered (or the connection ended). `None`: it does not go (verify4 F13).
pub type Leave<'a> = Box<dyn FnOnce() -> Option<Box<dyn Held + 'a>> + 'a>;
/// Something held for as long as a request is under way.
pub trait Held {}
impl<T> Held for T {}

/// A form of text fields and one file, as `POST /file/image` takes it.
struct Form {
    fields: Vec<(&'static str, String)>,
    /// The file's field: `file` for `/file/image`, `image` for a photo invite.
    file_field: &'static str,
    file_name: &'static str,
    mime: &'static str,
    bytes: Vec<u8>,
}
impl Form {
    /// The body and its boundary (one that the file's bytes do not hold).
    fn encode(&self) -> (String, Vec<u8>) {
        let mut n = 0u32;
        let boundary = loop {
            let b = format!("----OrbitersN4N0Form{:08x}{n}", md5(&self.bytes)[..4].iter().fold(0u32, |a, x| a << 8 | *x as u32));
            if !self.bytes.windows(b.len()).any(|w| w == b.as_bytes()) {
                break b;
            }
            n += 1;
        };
        let mut body = Vec::with_capacity(self.bytes.len() + 512);
        for (name, value) in &self.fields {
            body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
        }
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n", self.file_field, self.file_name, self.mime).as_bytes());
        body.extend_from_slice(&self.bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        (boundary, body)
    }
}
/// Sends whose effect VRChat may have made before its answer was lost (a dropped connection, a timeout, a 5xx, a body
/// that could not be read, the grant ending meanwhile): their outcome is unknown, never "not sent" (B2). Every group
/// write is one, beside instance creation, invites and favorites.
fn ambiguous(method: &str, family: &str) -> bool {
    (method == "POST" && matches!(family, "instances" | "invites")) || (method != "GET" && (family == groups::WRITES || family == "favorites"))
}
struct Upload {
    mime: &'static str,
    /// Base64, as `Content-MD5` carries it.
    md5: String,
    bytes: Vec<u8>,
}
struct Response {
    status: u16,
    cookies: Vec<String>,
    retry_after: Option<String>,
    location: Option<String>,
    body: Vec<u8>,
}
/// Who makes the requests of a read of several: a client in hand, or one several threads share ([`Turns`]).
pub trait Asks {
    /// `f` with the client, once the turn of `family` has come (the one request it makes, `None` for none).
    fn ask<T>(&mut self, family: Option<&'static str>, f: impl FnOnce(&mut Client) -> Result<T>) -> Result<T>;
}
impl Asks for Client {
    fn ask<T>(&mut self, _family: Option<&'static str>, f: impl FnOnce(&mut Client) -> Result<T>) -> Result<T> {
        f(self)
    }
}

/// A client several threads share, held for one request at a time: never while its turn is waited for, nor between two pages
/// (a world's details wait for one request, not for a friends list). Bound to the account signed in when it was made: another
/// one since, and nothing more is asked.
pub struct Turns<'a> {
    client: &'a ClientLock,
    user: Option<String>,
}
impl<'a> Turns<'a> {
    pub fn new(client: &'a ClientLock) -> Self {
        let user = client.locked().signed_in_user_id().map(str::to_owned);
        Self { client, user }
    }
    /// Whether these are turns of the account `user`.
    pub fn are_of(&self, user: &str) -> bool {
        self.user.as_deref() == Some(user)
    }
    /// Another account is signed in by now.
    pub fn overtaken(&self) -> bool {
        self.client.locked().signed_in_user_id().is_some_and(|now| Some(now) != self.user.as_deref())
    }
}
impl Asks for Turns<'_> {
    fn ask<T>(&mut self, family: Option<&'static str>, f: impl FnOnce(&mut Client) -> Result<T>) -> Result<T> {
        // It waits here and not in [`Client::pace`]: counted there as here.
        let limiter = self.client.locked_as("turns_check").limiter.clone();
        let _waits = family.map(|family| Waits::new(&limiter, family));
        loop {
            let wait = {
                let client = self.client.locked_as("turns_check");
                if client.signed_in_user_id() != self.user.as_deref() {
                    return Err(Error::Unauthorized);
                }
                match family {
                    Some(family) => client.turn(family, false)?,
                    None => None,
                }
            };
            match wait {
                Some(wait) => std::thread::sleep(wait.min(Duration::from_millis(50))),
                None => {
                    let user = self.user.as_deref();
                    return self.client.detached(
                        family.unwrap_or("turns"),
                        |c| {
                            if c.signed_in_user_id() != user {
                                return Err(Error::Unauthorized);
                            }
                            Ok(())
                        },
                        f,
                    );
                }
            }
        }
    }
}

/// Reads the pages of `path` (by their number) until one is not full, `most` at most: `each` takes a page's body and says how
/// many it held of the [`PAGE`] asked for. Whether the last one was reached.
fn pages(asks: &mut impl Asks, family: &'static str, most: usize, path: impl Fn(usize) -> String, mut each: impl FnMut(&[u8]) -> Result<usize>) -> Result<bool> {
    for page in 0..most {
        let body = asks.ask(Some(family), |c| {
            c.authenticated()?;
            Ok(c.get(family, &path(page))?.body)
        })?;
        if each(&body)? < PAGE {
            return Ok(true);
        }
    }
    Ok(false)
}
/// What one page asked of [`pages`] holds at most.
const PAGE: usize = 100;

trait Transport: Send + Sync {
    fn send(&self, request: Request) -> Result<Response>;
    /// [`Self::send`], for one that may wait before it hands the request on: `still` is asked again then.
    fn send_while(&self, request: Request, _still: &dyn Fn() -> Result<()>) -> Result<Response> {
        self.send(request)
    }
    /// Something a person pressed that is no single request here: the signed-in computer makes the requests of it
    /// ([`Client::does`]).
    fn does(&self, _deed: through::deed::Deed, _png: Option<Vec<u8>>, _deadline: Option<Instant>, _still: &dyn Fn() -> Result<()>) -> Result<Response> {
        Err(Error::NotThrough)
    }
    /// Another computer makes the requests ([`Client::through`]): it paces them, and its errors say by themselves whether
    /// something may have been done.
    fn through(&self) -> bool {
        false
    }
    /// [`Client::acts_there`].
    fn acts(&self) -> Result<bool> {
        Err(Error::NotThrough)
    }
    /// The friends' list the other computer has ([`Client::home`]).
    fn home(&self) -> Result<Vec<u8>> {
        Err(Error::NotThrough)
    }
    /// A large file at `url` written into `to` as it comes, with no cookie and no redirect (an own avatar's build).
    fn download(&self, _url: &str, _to: &mut dyn std::io::Write, _max: u64, _progress: &mut dyn FnMut(u64, Option<u64>) -> bool) -> Result<u64> {
        Err(Error::Unavailable)
    }
}
struct Http(ureq::Agent);
/// An API answer's own longest wait (the agent's), shortened to what is left of a request's deadline.
const ANSWER_MOST: Duration = Duration::from_secs(30);
/// Durations only, on this caller's synchronous transport. No request path or identity.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct ReadTimes {
    pub request: Duration,
    pub body: Duration,
}

thread_local! {
    static READ_TIMES: std::cell::Cell<ReadTimes> = const { std::cell::Cell::new(ReadTimes { request: Duration::ZERO, body: Duration::ZERO }) };
}

pub fn timed_read<T>(read: impl FnOnce() -> T) -> (T, ReadTimes) {
    struct Restore(ReadTimes);
    impl Drop for Restore {
        fn drop(&mut self) {
            READ_TIMES.set(self.0);
        }
    }
    let _restore = Restore(READ_TIMES.replace(ReadTimes::default()));
    (read(), READ_TIMES.get())
}

thread_local! {
    /// Of the requests this thread sent: whether each of them failed for want of a network here (`None`: none was sent).
    static NO_NETWORK: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// What `ask` gave, and whether every request it sent failed because this computer has no network ([`Error::Unavailable`] says
/// the same of a server that is down): VRChat was asked nothing then.
pub fn without_network<T>(ask: impl FnOnce() -> T) -> (T, bool) {
    NO_NETWORK.set(None);
    (ask(), NO_NETWORK.get() == Some(true))
}

impl Transport for Http {
    fn send(&self, r: Request) -> Result<Response> {
        let deadline = r.deadline;
        // No deadline: the agent's own limits, as before.
        let budget = match deadline {
            Some(d) => {
                let left = d.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(Error::DeadlineExceeded);
                }
                Some(left.min(ANSWER_MOST))
            }
            None => None,
        };
        // Past the asker's deadline, whatever went wrong (a timeout, a body cut short) is that deadline.
        let start = Instant::now();
        let before = READ_TIMES.get();
        let result = self.send_within(r, budget);
        let mut times = READ_TIMES.get();
        times.request += start.elapsed().saturating_sub(times.body.saturating_sub(before.body));
        READ_TIMES.set(times);
        result.map_err(|e| if deadline.is_some_and(|d| Instant::now() >= d) && matches!(e, Error::Unavailable | Error::InvalidResponse) { Error::DeadlineExceeded } else { e })
    }
    fn download(&self, url: &str, to: &mut dyn std::io::Write, max: u64, progress: &mut dyn FnMut(u64, Option<u64>) -> bool) -> Result<u64> {
        self.download_to(url, to, max, progress)
    }
}
impl Http {
    /// [`Transport::send`] with at most `budget` for the connection, the answer and its body together (`None`: the agent's).
    fn send_within(&self, r: Request, budget: Option<Duration>) -> Result<Response> {
        let own = self.0.config().timeouts().global;
        let within = match (budget, own) {
            (Some(b), Some(o)) => Some(b.min(o)),
            (b, o) => b.or(o),
        };
        // The time given ran out, and it was the asker's: their deadline, whatever the clock says a moment later (batch 1214:
        // a socket's timeout can fire a tick before the deadline it was set from, and was said as "unavailable").
        let asker_s = budget.is_some_and(|b| own.is_none_or(|o| b <= o));
        let before = NO_NETWORK.replace(Some(false));
        let failed = |e: ureq::Error| {
            NO_NETWORK.set(Some(before != Some(false) && crate::no_network::no_network(&e)));
            if asker_s && matches!(e, ureq::Error::Timeout(_)) { Error::DeadlineExceeded } else { Error::Unavailable }
        };
        // Redirects are handled explicitly below; neither Basic auth nor cookies follow an untrusted redirect.
        if let Some(form) = r.form {
            let (boundary, body) = form.encode();
            let response = self
                .0
                .post(&r.url)
                .config()
                .timeout_global(within)
                .build()
                .header("Cookie", &r.cookie)
                .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
                .send(&body[..])
                .map_err(failed)?;
            return Self::answer(response, asker_s);
        }
        let response = match (r.method, r.upload) {
            ("GET", _) => {
                let mut q = self.0.get(&r.url).config().timeout_global(within).build();
                if !r.cookie.is_empty() {
                    q = q.header("Cookie", &r.cookie);
                }
                if let Some(basic) = r.basic {
                    q = q.header("Authorization", &basic);
                }
                q.call()
            }
            ("POST", _) => {
                let mut post = self.0.post(&r.url).config().timeout_global(within).build().header("Content-Type", "application/json");
                if !r.cookie.is_empty() {
                    post = post.header("Cookie", &r.cookie);
                }
                let body = r.body.unwrap_or_default().into_bytes();
                match r.handoff {
                    Some(handoff) => post.header("Content-Length", &body.len().to_string()).send(ureq::SendBody::from_owned_reader(handoff.body(std::io::Cursor::new(body)))),
                    None => post.send(body),
                }
            }
            // A picture can take longer than an API answer on a slow connection.
            ("PUT", Some(u)) => self
                .0
                .put(&r.url)
                .config()
                .timeout_global(Some(Duration::from_secs(300)))
                .build()
                .header("Content-Type", u.mime)
                .header("Content-MD5", &u.md5)
                .send(&u.bytes[..]),
            ("PUT", None) => match r.body {
                Some(body) => self.0.put(&r.url).config().timeout_global(within).build().header("Cookie", &r.cookie).header("Content-Type", "application/json").send(body),
                None => self.0.put(&r.url).config().timeout_global(within).build().header("Cookie", &r.cookie).send_empty(),
            },
            ("DELETE", _) => self.0.delete(&r.url).config().timeout_global(within).build().header("Cookie", &r.cookie).call(),
            _ => return Err(Error::InvalidResponse),
        }
        .map_err(failed)?;
        Self::answer(response, asker_s)
    }
    fn download_to(&self, url: &str, to: &mut dyn std::io::Write, max: u64, progress: &mut dyn FnMut(u64, Option<u64>) -> bool) -> Result<u64> {
        builds::http_download(&self.0, url, to, max, progress)
    }
    /// `asker_s`: the time given was the asker's deadline (a timeout reading the body is that deadline).
    fn answer(response: ureq::http::Response<ureq::Body>, asker_s: bool) -> Result<Response> {
        *ANSWERED.locked() = Some(Instant::now());
        let status = response.status().as_u16();
        let cookies = response.headers().get_all("set-cookie").iter().filter_map(|h| h.to_str().ok().map(str::to_owned)).collect();
        let retry_after = response.headers().get("retry-after").and_then(|h| h.to_str().ok()).map(str::to_owned);
        let location = response.headers().get("location").and_then(|h| h.to_str().ok()).map(str::to_owned);
        let start = Instant::now();
        let bytes = response.into_body().with_config().limit(16 * 1024 * 1024).read_to_vec();
        let mut times = READ_TIMES.get();
        times.body += start.elapsed();
        READ_TIMES.set(times);
        let body = match bytes {
            Ok(body) => body,
            // What VRChat said is in the status and the headers already: its pause is kept whatever came of the body.
            Err(_) if status == 429 => Vec::new(),
            Err(ureq::Error::Timeout(_)) if asker_s => return Err(Error::DeadlineExceeded),
            Err(e) => {
                let why = if matches!(e, ureq::Error::BodyExceedsLimit(_)) { "too large" } else { "cut" }; // i18n: not shown (the log)
                crate::log_info!("VRChat: the body of an answer was {why} (status {status})", why = crate::app_log::Word(why), status = status); // i18n: not shown (the log)
                return Err(Error::InvalidResponse);
            }
        };
        Ok(Response { status, cookies, retry_after, location, body })
    }
}

#[derive(Default)]
struct Limiter {
    next: HashMap<&'static str, Instant>,
    /// This computer's own requests waiting for their turn, by family: the other computers' wait behind them.
    waiting: HashMap<&'static str, usize>,
    blocked: Option<Instant>,
    /// When VRChat last answered that it is out of service (a 5xx), as opposed to no answer at all.
    unwell: Option<Instant>,
    /// No one-second spacing: another computer paces the requests ([`Client::through`]); and tests of long sequences.
    unpaced: bool,
}
impl Limiter {
    fn wait(&self, family: &'static str, now: Instant) -> Duration {
        self.next.get(family).copied().into_iter().chain(self.blocked).max().map_or(Duration::ZERO, |t| t.saturating_duration_since(now))
    }
    fn ahead(&self, family: &'static str) -> bool {
        self.waiting.get(family).is_some_and(|n| *n > 0)
    }
    fn used(&mut self, family: &'static str, now: Instant) {
        if self.unpaced {
            return;
        }
        self.next.insert(family, now + Duration::from_secs(1));
    }
}
/// One of this computer's own requests, counted while it waits, however that ends: the other computers' let it go first.
struct Waits(Arc<Mutex<Limiter>>, &'static str);
impl Waits {
    fn new(limiter: &Arc<Mutex<Limiter>>, family: &'static str) -> Waits {
        *limiter.locked().waiting.entry(family).or_default() += 1;
        Waits(limiter.clone(), family)
    }
}
impl Drop for Waits {
    fn drop(&mut self) {
        if let Some(n) = self.0.locked().waiting.get_mut(self.1) {
            *n = n.saturating_sub(1);
        }
    }
}
fn retry_after(value: Option<&str>) -> Duration {
    if let Some(s) = value.and_then(|s| s.trim().parse::<u64>().ok()) {
        return Duration::from_secs(s.max(1).min(86400 * 365));
    }
    if let Some(date) = value.and_then(|s| time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc2822).ok()) {
        return Duration::from_secs((date - time::OffsetDateTime::now_utc()).whole_seconds().max(1) as u64);
    }
    Duration::from_secs(60)
}

/// The saved session's file at most (two cookies, sealed): a larger one is damaged, and is not read whole.
const SESSION_MAX: usize = 64 * 1024;
/// The saved session, in the local data folder: one for this Windows account, whatever the Orbiters environment or
/// account (the VRChat account is the same). Sealed with DPAPI for the current Windows user.
pub const SESSION_FILE: &str = "vrchat-session.bin";
/// The last good copy beside it, sealed the same way: read when the session file is damaged.
pub const SESSION_BACKUP: &str = "vrchat-session.bin.prev";

/// [`SESSION_BACKUP`] beside the session file `path` (its name and `.prev`).
fn backup_of(path: &std::path::Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".prev");
    PathBuf::from(name)
}

/// Beside the session file `path`, while a sign-out could not remove all of it: the session is over whatever is left of
/// it, and the rest is removed at the next start ([`Client::clean_signed_out`]).
fn marker_of(path: &std::path::Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".out");
    PathBuf::from(name)
}

/// How a sign-out went: forgotten in memory in any case; what could not be done is said.
#[derive(Clone, Debug, PartialEq)]
pub struct SignedOut {
    pub removed: Removed,
    pub told: Told,
}

/// What of the session file and its copy is left on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removed {
    All,
    /// One could not be removed (locked, denied): it is over all the same (marked, or emptied), and removing it is tried
    /// again at the next start.
    Over,
    /// Nor could it be marked or emptied: the next start may find it and use it.
    NotSuppressed,
}

/// Whether VRChat was told of a sign-out. Not told, the session can stay valid on its side.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Yes,
    /// There was no session left here to tell it of (which says nothing of what it was told before).
    Nothing,
    Failed(Error),
}

/// Sealed bytes as cookies: `None` when they are not this Windows user's session (damaged, another user's, empty).
fn unseal(bytes: &[u8]) -> Option<Cookies> {
    if bytes.is_empty() || bytes.len() > SESSION_MAX {
        return None;
    }
    let plain = crate::dpapi::crypt(bytes, ENTROPY, false).ok()?;
    let cookies: Cookies = serde_json::from_slice(&plain).ok()?;
    (!cookies.auth.is_empty()).then_some(cookies)
}

/// Removes the session file at `path` and its copy. While one is left, a marker beside it says the session is over: it is
/// never restored, whenever the rest can be removed; where no marker can be put, what is left is emptied.
fn remove_session(path: &std::path::Path) -> Removed {
    let marker = marker_of(path);
    let gone = |file: &std::path::Path| match std::fs::remove_file(file) {
        Ok(()) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound || (!file.exists() && std::fs::symlink_metadata(file).is_err()),
    };
    if !marker.exists() && path.exists() {
        // Before anything is removed: a stop half-way leaves nothing that could be restored.
        let _ = std::fs::write(&marker, b"");
    }
    let (main, copy) = (gone(path), gone(&backup_of(path)));
    if main && copy {
        let _ = std::fs::remove_file(&marker);
        return Removed::All;
    }
    if !marker.exists() && std::fs::write(&marker, b"").is_err() {
        // No marker: the session file alone can be restored (its copy never is), and an empty one is none.
        let emptied = main || std::fs::OpenOptions::new().write(true).open(path).and_then(|f| f.set_len(0)).is_ok();
        if !emptied {
            return Removed::NotSuppressed;
        }
        // Nor may an empty one be mended from its copy.
        if !main && !copy {
            let emptied = std::fs::OpenOptions::new().write(true).open(backup_of(path)).and_then(|f| f.set_len(0)).is_ok();
            if !emptied {
                return Removed::NotSuppressed;
            }
        }
    }
    Removed::Over
}

/// Removes what a write killed half-way left beside the session (`<file>.<pid>-<n>.tmp`), once a minute old: sealed
/// cookies are not left lying about.
fn remove_stale_writes(path: &std::path::Path) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(file) = file.to_str() else { continue };
        let Some(rest) = file.strip_prefix(name).and_then(|r| r.strip_prefix('.')) else { continue };
        let ours = rest.strip_suffix(".tmp").is_some_and(|r| r.split_once('-').is_some_and(|(a, b)| a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit())));
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(60));
        if ours && old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Up to `max + 1` bytes of the file at `path`: more than `max` says it is larger, without reading all of it.
fn read_at_most(path: &std::path::Path, max: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(max as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Guard returned by [`ClientLock`] that clears the recorded active holder name when dropped.
pub struct ClientGuard<'a> {
    guard: std::sync::MutexGuard<'a, Client>,
    lock: &'a ClientLock,
}

impl std::ops::Deref for ClientGuard<'_> {
    type Target = Client;
    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl std::ops::DerefMut for ClientGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.guard
    }
}

impl Drop for ClientGuard<'_> {
    fn drop(&mut self) {
        *self.lock.holder.locked() = "none";
    }
}

/// A client can hold a new cookie and an old user during sign-in. A panic in its transaction revokes
/// the grant and clears the in-memory session before any later caller can use it.
pub struct ClientLock {
    inner: Mutex<Client>,
    recovered: AtomicBool,
    holder: Mutex<&'static str>,
}

impl ClientLock {
    pub fn new(client: Client) -> Self {
        Self { inner: Mutex::new(client), recovered: AtomicBool::new(false), holder: Mutex::new("none") }
    }

    #[track_caller]
    pub fn locked(&self) -> ClientGuard<'_> {
        self.locked_as("locked")
    }

    #[track_caller]
    pub fn locked_as(&self, holder: &'static str) -> ClientGuard<'_> {
        let guard = match self.inner.lock() {
            Ok(client) => client,
            Err(poisoned) => self.recover(poisoned),
        };
        *self.holder.locked() = holder;
        ClientGuard { guard, lock: self }
    }

    #[track_caller]
    pub fn try_locked(&self) -> Option<ClientGuard<'_>> {
        self.try_locked_as("try_locked")
    }

    #[track_caller]
    pub fn try_locked_as(&self, holder: &'static str) -> Option<ClientGuard<'_>> {
        let guard = match self.inner.try_lock() {
            Ok(client) => Some(client),
            Err(std::sync::TryLockError::WouldBlock) => None,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(self.recover(poisoned)),
        }?;
        *self.holder.locked() = holder;
        Some(ClientGuard { guard, lock: self })
    }

    /// [`Self::locked`], given up at `deadline`: a request with a time limit (the window's, Home's) says it could not be
    /// sent instead of waiting behind another holder past the time its asker waits for an answer (batch 1211).
    #[track_caller]
    pub fn locked_until(&self, deadline: Instant) -> Option<ClientGuard<'_>> {
        self.locked_until_as(deadline, "locked_until")
    }

    #[track_caller]
    pub fn locked_until_as(&self, deadline: Instant, holder: &'static str) -> Option<ClientGuard<'_>> {
        loop {
            if let Some(client) = self.try_locked_as(holder) {
                return Some(client);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            std::thread::sleep(left.min(Duration::from_millis(5)));
        }
    }

    /// Name of the operation currently holding this lock (`"none"` when unheld).
    pub fn active_holder(&self) -> &'static str {
        *self.holder.locked()
    }

    /// Runs `work` on a detached session snapshot so `ClientLock` is NOT held during pacing sleeps
    /// or blocking HTTP transport I/O. Lock acquisition is bounded by `deadline`; cookie updates,
    /// disk saves, and session-end events are committed back only if the session version is unchanged.
    #[track_caller]
    pub fn detached_until<T>(
        &self,
        deadline: Instant,
        holder: &'static str,
        precheck: impl FnOnce(&Client) -> Result<()>,
        work: impl FnOnce(&mut Client) -> Result<T>,
    ) -> Result<T> {
        let (mut detached, snap_version) = {
            let client = self.locked_until_as(deadline, holder).ok_or(Error::DeadlineExceeded)?;
            precheck(&client)?;
            let version = client.version;
            (client.snapshot(), version)
        };
        let mut result = work(&mut detached);
        let pending_end = {
            let mut master = self.locked_as(holder);
            master.commit_detached(snap_version, detached.detached.take().unwrap_or_default(), &mut result)
        };
        if let Some(end) = pending_end {
            let sink = end_sink().locked().clone();
            if let Some(sink) = sink {
                sink(&end);
            }
        }
        result
    }

    /// [`Self::detached_until`] with a default bounded lock wait (20 s), running `work` outside `ClientLock`.
    #[track_caller]
    pub fn detached<T>(
        &self,
        holder: &'static str,
        precheck: impl FnOnce(&Client) -> Result<()>,
        work: impl FnOnce(&mut Client) -> Result<T>,
    ) -> Result<T> {
        self.detached_until(Instant::now() + Duration::from_secs(20), holder, precheck, work)
    }

    #[track_caller]
    fn recover<'a>(&self, poisoned: std::sync::PoisonError<std::sync::MutexGuard<'a, Client>>) -> std::sync::MutexGuard<'a, Client> {
        let mut client = poisoned.into_inner();
        client.allowed.revoke();
        client.clear();
        client.ended = None;
        client.operation = None;
        self.recovered.store(true, Ordering::Release);
        self.inner.clear_poison();
        let location = std::panic::Location::caller();
        crate::log_error!("recovered the VRChat API client at {}; revoked its in-memory session", location);
        client
    }

    /// Whether this client discarded its in-memory session after a panic.
    pub fn was_recovered(&self) -> bool {
        self.recovered.load(Ordering::Acquire)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, Client>> {
        self.inner.lock()
    }
}

/// Shared read caches with the session version they belong to. Locked only for map reads/writes,
/// never across pacing sleeps or blocking network I/O.
#[derive(Default)]
struct ClientCaches {
    version: u64,
    avatars: HashMap<String, (Instant, Avatar)>,
    worlds: HashMap<String, (Instant, World)>,
    friends: Option<(Instant, Vec<User>)>,
    instances: HashMap<(String, String), (Instant, Option<bool>)>,
    /// Pages of world lists (searches, popular, favorites) by their path: what they found and whether more follow.
    world_lists: HashMap<String, (Instant, Vec<crate::maps::FoundWorld>, bool)>,
    /// The public avatars of each avatar favourite group, by its tag ([`Client::favorite_avatars`]).
    avatar_lists: HashMap<String, (Instant, Vec<Avatar>)>,
    /// VRChat's answers as they came, by path, while another computer goes through this one ([`Client::kept_answer`]).
    raw: HashMap<String, (Instant, Arc<Vec<u8>>)>,
    /// Kept until then: nobody asked lately, nothing is kept.
    raw_until: Option<Instant>,
}
/// What of [`ClientCaches::raw`] is kept at most.
const RAW_MOST: usize = 128;
const RAW_ONE: usize = 2 * 1024 * 1024;
const RAW_ALL: usize = 24 * 1024 * 1024;

impl ClientCaches {
    fn clear(&mut self) {
        self.avatars.clear();
        self.worlds.clear();
        self.friends = None;
        self.instances.clear();
        self.world_lists.clear();
        self.avatar_lists.clear();
        self.raw.clear();
    }
}

/// Deferred session mutations collected while running on a detached [`Client`] snapshot outside [`ClientLock`].
#[derive(Default)]
struct DetachedState {
    snap_gate_version: u64,
    absorbed_cookies: Vec<String>,
    needs_save: bool,
    save_required: bool,
    ended_session: bool,
    end_event: Option<SessionEnd>,
}

/// Reusable session, deliberately unrelated to the Orbiters client. The gate is checked on every request and cache read.
pub struct Client {
    /// Shared with [`replace_image`]'s storage uploads, which run without the client locked.
    transport: Arc<dyn Transport>,
    cookies: Cookies,
    allowed: Arc<Gate>,
    operation: Option<Operation>,
    handoff: Option<crate::handoff::Handoff>,
    #[cfg(test)]
    pacing_pause: Option<Arc<std::sync::Barrier>>,
    limiter: Arc<Mutex<Limiter>>,
    user: Option<User>,
    pending_methods: Vec<TwoFactor>,
    /// VRChat said "verified" to a code for the challenge now pending: the next try only asks who is signed in, so that
    /// a recovery code is never spent twice when the lookup after it failed. A new challenge clears it.
    challenge_verified: bool,
    caches: Arc<Mutex<ClientCaches>>,
    store: Option<PathBuf>,
    /// The account whose session VRChat ended (a 401 confirmed by a second look, or its cookie deleted): kept for "Sign
    /// in again" instead of looking like a computer that never signed in. A new sign-in clears it.
    ended: Option<User>,
    /// How long to wait before the one look that confirms a 401 (VRChat answers a single one now and then).
    recheck_delay: Duration,
    /// Asking again after a 401 that the look said was not the session's end: a second one is not looked into again.
    retrying: bool,
    /// What VRChat said when it refused the last group call (none: it did not refuse it).
    group_refusal: Option<groups::Refusal>,
    /// When this session was first confirmed signed in here, and how it came (diagnostics of its end, sync 1130 S).
    signed_in_at: Option<Instant>,
    origin: &'static str,
    /// What the last look at who is signed in said, when it said the session is over.
    look_said: &'static str,
    /// The session's version ([`Gate::session_version`]).
    version: u64,
    /// Which sign-in the session is of ([`Self::sign_in_id`]).
    sign_in: u64,
    /// Its turns come after this computer's own ([`Client::behind`]).
    yields: bool,
    /// For the length of one request to where VRChat stores its pictures: no session goes with it, and none is taken from it.
    bare: bool,
    /// For the length of one request: VRChat's API sent it on to where its pictures are stored, and has had its turn for it.
    sent_on: bool,
    /// The last request was handed to the network: before that, whatever went wrong, VRChat was asked nothing.
    went: bool,
    /// Present only on a detached snapshot created by [`ClientLock::detached_until`].
    detached: Option<DetachedState>,
}
impl Client {
    pub fn new(allowed: Arc<Gate>) -> Self {
        // Changing Orbiters accounts or refreshing the feature cannot reset the rate limit or a 429 backoff.
        let agent = ureq::Agent::config_builder()
            .tls_config(crate::http_tls())
            .middleware(crate::origin::guard)
            .middleware(crate::origin::to_the_stand_in)
            .input_buffer_size(crate::HTTP_READS)
            .output_buffer_size(crate::HTTP_WRITES)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent(user_agent())
            .build()
            .new_agent();
        Self {
            transport: Arc::new(Http(agent)),
            cookies: Cookies::default(),
            allowed,
            operation: None,
            handoff: None,
            #[cfg(test)]
            pacing_pause: None,
            limiter: process_limiter(),
            user: None,
            pending_methods: Vec::new(),
            challenge_verified: false,
            caches: Arc::new(Mutex::new(ClientCaches::default())),
            // `%LOCALAPPDATA%/Orbiters` as before, or the given folders' (a harness, a test: never the person's session).
            store: Some(crate::paths::local_data_root().join(SESSION_FILE)),
            ended: None,
            recheck_delay: Duration::from_secs(2),
            retrying: false,
            group_refusal: None,
            signed_in_at: None,
            origin: "unknown",
            look_said: "",
            version: 0,
            sign_in: 0,
            yields: false,
            bare: false,
            sent_on: false,
            went: false,
            detached: None,
        }
    }
    /// Lightweight snapshot for running I/O and pacing outside [`ClientLock`].
    fn snapshot(&self) -> Self {
        Self {
            transport: Arc::clone(&self.transport),
            cookies: self.cookies.clone(),
            allowed: Arc::clone(&self.allowed),
            operation: None,
            handoff: None,
            #[cfg(test)]
            pacing_pause: self.pacing_pause.clone(),
            limiter: Arc::clone(&self.limiter),
            user: self.user.clone(),
            pending_methods: self.pending_methods.clone(),
            challenge_verified: self.challenge_verified,
            caches: Arc::clone(&self.caches),
            store: self.store.clone(),
            ended: None,
            recheck_delay: self.recheck_delay,
            retrying: false,
            group_refusal: None,
            signed_in_at: self.signed_in_at,
            origin: self.origin,
            look_said: "",
            version: self.version,
            sign_in: self.sign_in,
            yields: false,
            bare: false,
            sent_on: false,
            went: false,
            detached: Some(DetachedState {
                snap_gate_version: self.allowed.session_version(),
                ..DetachedState::default()
            }),
        }
    }
    /// Merges deferred cookie updates / session-end state from a detached call if the session version is still `snap_version`.
    fn commit_detached<T>(&mut self, snap_version: u64, state: DetachedState, result: &mut Result<T>) -> Option<SessionEnd> {
        if self.version != snap_version {
            return None;
        }
        if state.ended_session {
            self.end();
            return state.end_event;
        }
        if !state.absorbed_cookies.is_empty() && self.allowed.allowed() {
            let before = self.cookies.clone();
            self.cookies.absorb(&state.absorbed_cookies);
            if !before.auth.is_empty() && self.cookies.auth.is_empty() {
                self.end();
            } else if state.needs_save && self.cookies != before && self.user.is_some() {
                if let Err(e) = self.save() {
                    if state.save_required && result.is_ok() {
                        *result = Err(e);
                    }
                }
            }
        }
        None
    }
    pub fn operation(&self, deadline: Instant) -> Operation { self.allowed.operation(deadline) }
    pub fn with_operation<T>(&mut self, operation: Operation, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.operation = Some(operation);
        let result = self.permitted().and_then(|_| work(self));
        self.operation = None;
        result
    }
    /// `work`, each request of it that changes something asked about as it is handed to the network.
    pub fn with_handoff<T>(&mut self, handoff: crate::handoff::Handoff, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.handoff = Some(handoff);
        let result = work(self);
        self.handoff = None;
        result
    }
    fn permitted(&self) -> Result<()> {
        if self.operation.is_some_and(|o| Instant::now() >= o.deadline) { return Err(Error::DeadlineExceeded); }
        if !self.allowed.allowed() || self.operation.is_some_and(|o| o.gate != self.allowed.operations.load(Ordering::Acquire)) {
            return Err(Error::Disabled);
        }
        if let Some(d) = &self.detached {
            if self.allowed.session_version() != d.snap_gate_version {
                return Err(Error::Unauthorized);
            }
        }
        Ok(())
    }
    pub fn signed_in(&self) -> bool {
        self.allowed.allowed() && self.user.is_some()
    }
    /// Which of the client's own checks refuses `operation` now, before anything is asked of VRChat (in the order a read
    /// meets them): the source's words for the log, never an id. `None` when none does.
    pub fn refused_now(&self, operation: Operation) -> Option<&'static str> {
        if !self.allowed.allowed() {
            return Some("the session's grant ended or was taken back"); // i18n: not shown (the log)
        }
        if self.user.is_none() {
            return Some("the client is signed out"); // i18n: not shown (the log)
        }
        if operation.gate != self.allowed.operations.load(Ordering::Acquire) {
            return Some("the read was cancelled by a sign-in or sign-out"); // i18n: not shown (the log)
        }
        let blocked = self.limiter.locked().blocked.is_some_and(|until| until > Instant::now());
        blocked.then_some("VRChat's rate limit is waited out") // i18n: not shown (the log)
    }
    pub fn signed_in_user_id(&self) -> Option<&str> {
        self.signed_in().then(|| self.user.as_ref().map(|u| u.id.as_str())).flatten()
    }
    /// Who is signed in changes here alone: the gate says it too. Gives who was.
    fn set_user(&mut self, user: Option<User>) -> Option<User> {
        if self.user.as_ref().map(|u| &u.id) != user.as_ref().map(|u| &u.id) {
            self.changed();
        }
        *self.allowed.user.locked() = user.as_ref().map(|u| u.id.clone());
        // A session of another app's (VRCX's) is only ever forgotten here at a sign-out: no choice to offer.
        self.allowed.shared.store(user.is_some() && self.cookies.shared && !self.cookies.borrowed, Ordering::Release);
        self.allowed.borrowed.store(user.is_some() && self.cookies.borrowed, Ordering::Release);
        std::mem::replace(&mut self.user, user)
    }
    /// Who is signed in, or the session, changed: a new version (S04), unique in the process (round 3 S08: a client made again
    /// never repeats a version an older one showed, so a press made on the older one never matches the newer).
    fn changed(&mut self) {
        static VERSIONS: AtomicU64 = AtomicU64::new(0);
        self.version = VERSIONS.fetch_add(1, Ordering::AcqRel) + 1;
        self.sign_in = self.version;
        self.allowed.version.store(self.version, Ordering::Release);
        self.caches.locked().version = self.version;
    }
    fn authenticated(&self) -> Result<()> {
        self.permitted()?;
        if self.user.is_some() {
            Ok(())
        } else {
            Err(Error::Unauthorized)
        }
    }
    /// Called only after the feature check. A disabled feature never reads or decrypts this file.
    /// A damaged session file falls back to the last good copy beside it (and is mended from it). No file at all is
    /// "signed out" (an explicit sign-out removes both), never the copy alone.
    pub fn restore(&mut self) -> Result<bool> {
        self.permitted()?;
        let path = self.store.clone().ok_or(Error::Storage)?;
        // Signed out, part of it could not be removed then: it is over, and what is left goes now if it can.
        if marker_of(&path).exists() {
            remove_session(&path);
            return Ok(false);
        }
        let bytes = match read_at_most(&path, SESSION_MAX) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(_) => None,
        };
        remove_stale_writes(&path);
        let main = bytes.as_deref().and_then(unseal);
        let cookies = match main {
            Some(c) => c,
            None => {
                let backup = read_at_most(&backup_of(&path), SESSION_MAX).ok().as_deref().and_then(unseal);
                let Some(c) = backup else { return Err(Error::Storage) };
                // Mended from the copy, best effort: the session works from memory either way.
                if let Ok(sealed) = std::fs::read(backup_of(&path)) {
                    let _ = crate::write_atomic_private(&path, &sealed);
                }
                c
            }
        };
        self.permitted()?;
        // A session another device gave under another Orbiters member is not this grant's (it stays on disk for that one).
        if cookies.owner.as_ref().is_some_and(|o| self.allowed.owner().as_ref() != Some(o)) {
            return Ok(false);
        }
        self.cookies = cookies;
        self.changed();
        Ok(true)
    }
    /// Atomic (a temporary file renamed over it), then the same into the last good copy: a write killed at any point
    /// leaves at least one whole, readable session.
    fn save(&self) -> Result<()> {
        self.permitted()?;
        // Unit tests have no store and never touch the person's session.
        let Some(path) = self.store.as_ref() else { return Ok(()) };
        let plain = serde_json::to_vec(&self.cookies).map_err(|_| Error::Storage)?;
        let sealed = crate::dpapi::crypt(&plain, ENTROPY, true).map_err(|_| Error::Storage)?;
        std::fs::create_dir_all(path.parent().ok_or(Error::Storage)?).map_err(|_| Error::Storage)?;
        crate::write_atomic_private(path, &sealed).map_err(|_| Error::Storage)?;
        // The copy is a spare: failing to write it does not fail the sign-in.
        let _ = crate::write_atomic_private(&backup_of(path), &sealed);
        // A new session: what a sign-out before could not remove is replaced by it.
        match std::fs::remove_file(marker_of(path)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(Error::Storage),
        }
    }
    /// What was read with the session before (another account's, maybe): let go of.
    fn clear_reads(&mut self) {
        self.caches.locked().clear();
    }
    /// Lets go of the session in memory only (its file stays for a later restore).
    fn clear(&mut self) {
        self.changed();
        self.cookies = Cookies::default();
        self.set_user(None);
        self.pending_methods.clear();
        self.challenge_verified = false;
        self.caches.locked().clear();
    }
    /// VRChat ended the session: it is let go of in memory, its account kept for "Sign in again". The file is not removed
    /// (only the person's own sign-out does that): if VRChat was wrong, a restart or "Try again" brings it back.
    fn end(&mut self) {
        if let Some(user) = self.set_user(None) {
            self.ended = Some(user);
        }
        self.clear();
        self.signed_in_at = None;
    }
    /// [`Self::end`], told to the diagnostics: what call, what status, how.
    fn end_because(&mut self, method: &str, url: &str, status: u16, class: &'static str) {
        // Only a session that was signed in ends: a wrong password or a code under way is no session's end (S18).
        let had = self.user.as_ref().map(|u| u.id.clone());
        let end = SessionEnd { call: call_shape(method, url), status, class, signed_in_for_s: self.signed_in_at.map(|t| t.elapsed().as_secs()), origin: self.origin, shared: self.cookies.shared, user: had.clone() };
        if let Some(d) = &mut self.detached {
            d.ended_session = true;
            if had.is_some() {
                d.end_event = Some(end);
            }
            self.cookies = Cookies::default();
            self.user = None;
            return;
        }
        self.end();
        if had.is_none() {
            return;
        }
        let sink = end_sink().locked().clone();
        if let Some(sink) = sink {
            sink(&end);
        }
    }
    /// The person's sign-out: memory, the session file and its copy. What is left of them on this computer.
    fn forget(&mut self) -> Removed {
        self.clear();
        self.ended = None;
        self.store.as_deref().map_or(Removed::All, remove_session)
    }
    /// At the start: what a sign-out could not remove of the session is tried again (and a copy left without its session
    /// file, which is never one, goes). Whether nothing of a session signed out is left.
    pub fn clean_signed_out(&self) -> bool {
        let Some(path) = &self.store else { return true };
        if marker_of(path).exists() || (!path.exists() && backup_of(path).exists()) { remove_session(path) == Removed::All } else { true }
    }
    /// The client of a new grant (another Orbiters identity or environment, or Orbiters' yes asked again) with this one's
    /// session: cookies, who is signed in, what was read with it, its transport and saved file. This one keeps nothing
    /// and stays on its own, revoked gate: requests queued on it are refused. Nothing is read again or asked of VRChat.
    pub fn hand_over(&mut self, gate: Arc<Gate>) -> Client {
        // A session another device gave under one Orbiters member does not go to another member's grant (S04).
        let foreign = self.cookies.owner.as_ref().is_some_and(|o| gate.owner().as_ref() != Some(o));
        if foreign {
            self.clear();
        }
        let sign_in = self.sign_in;
        let user = self.set_user(None);
        let handed_caches = std::mem::replace(&mut self.caches, Arc::new(Mutex::new(ClientCaches::default())));
        let mut next = Client {
            transport: self.transport.clone(),
            cookies: std::mem::take(&mut self.cookies),
            allowed: gate,
            operation: None,
            handoff: None,
            #[cfg(test)]
            pacing_pause: None,
            limiter: self.limiter.clone(),
            user: None,
            pending_methods: std::mem::take(&mut self.pending_methods),
            challenge_verified: std::mem::take(&mut self.challenge_verified),
            caches: handed_caches,
            store: self.store.clone(),
            ended: self.ended.take(),
            recheck_delay: self.recheck_delay,
            retrying: false,
            group_refusal: None,
            signed_in_at: self.signed_in_at.take(),
            origin: self.origin,
            look_said: "",
            version: self.version,
            sign_in: self.sign_in,
            yields: false,
            bare: false,
            sent_on: false,
            went: false,
            detached: None,
        };
        next.allowed.version.store(next.version, Ordering::Release);
        next.set_user(user);
        next.sign_in = sign_in;
        next
    }
    /// Who is signed in, while the grant allows it.
    pub fn signed_in_user(&self) -> Option<User> {
        self.signed_in().then(|| self.user.clone()).flatten()
    }
    /// Whether a session (or a sign-in under way) is held in memory, whatever the grant says.
    pub fn holds_session(&self) -> bool {
        !self.cookies.auth.is_empty()
    }
    /// Whether a saved session is on this computer (the file is only looked for, not read).
    pub fn session_saved(&self) -> bool {
        self.store.as_ref().is_some_and(|p| p.is_file() && !marker_of(p).exists())
    }
    /// The account whose session VRChat ended, until a new sign-in.
    pub fn ended_user(&self) -> Option<&User> {
        self.ended.as_ref()
    }
    /// One look at who is signed in, after a 401: `Ok(true)` the session is alive, `Ok(false)` VRChat ended it, an error
    /// when VRChat could not say (no network, 429, 5xx): the session is kept then.
    fn session_alive(&mut self) -> Result<bool> {
        if !self.recheck_delay.is_zero() {
            std::thread::sleep(self.recheck_delay);
        }
        self.pace("auth")?;
        let cookie = self.cookies.header();
        self.permitted()?;
        let r = self.transport.send(Request { method: "GET", url: format!("{BASE}/auth/user"), cookie, basic: None, body: None, upload: None, handoff: None, form: None, deadline: self.operation.map(|o| o.deadline) })?;
        if r.status == 429 {
            return Err(self.back_off(&r));
        }
        self.permitted()?;
        let before = self.cookies.auth.clone();
        self.cookies.absorb(&r.cookies);
        if let Some(d) = &mut self.detached {
            d.absorbed_cookies.extend(r.cookies.iter().cloned());
        }
        if !before.is_empty() && self.cookies.auth.is_empty() {
            self.look_said = "look_cookie_deleted";
            return Ok(false);
        }
        match r.status {
            200..=299 => match parse_login(&r.body) {
                Ok(Login::SignedIn(_)) => Ok(true),
                // Asking for a code again: the session as it was is over.
                Ok(Login::TwoFactor(_)) => {
                    self.look_said = "code_asked_again";
                    Ok(false)
                }
                Err(e) => Err(e),
            },
            401 => {
                self.look_said = "unauthorized_confirmed";
                Ok(false)
            }
            500..=599 => {
                self.limiter.locked().unwell = Some(Instant::now());
                Err(Error::Unavailable)
            }
            status => Err(Error::Refused(status, error_message(&r.body))),
        }
    }
    /// Whether VRChat answered since `at` that it is out of service ([`Error::Unavailable`] alone may be this computer's network).
    pub fn unwell_since(&self, at: Instant) -> bool {
        self.limiter.locked().unwell.is_some_and(|told| told >= at)
    }
    /// How long `family`'s turn is away; `None` when it is there (taken now, when `take`).
    fn turn(&self, family: &'static str, take: bool) -> Result<Option<Duration>> {
        self.permitted()?;
        self.unblocked()?;
        let mut limiter = self.limiter.locked();
        let now = Instant::now();
        let wait = limiter.wait(family, now);
        if !wait.is_zero() {
            return Ok(Some(wait));
        }
        if take {
            limiter.used(family, now);
        }
        Ok(None)
    }
    /// Not while VRChat's own pause lasts.
    fn unblocked(&self) -> Result<()> {
        let wait = self.limiter.locked().blocked.map_or(Duration::ZERO, |until| until.saturating_duration_since(Instant::now()));
        if wait.is_zero() { Ok(()) } else { Err(Error::RateLimited(wait)) }
    }
    fn pace(&self, family: &'static str) -> Result<()> {
        // One budget with the member's other devices sharing this session, while one of them holds VRChat's events (sync 1130
        // S); with no answer from it, this device paces alone.
        // One that goes through another computer is paced there.
        let shared = shared_pace().locked().clone().filter(|_| !self.transport.through());
        if let (Some(shared), Some(user)) = (shared, self.user.as_ref().map(|u| u.id.clone())) {
            // Bounded: past it the call is refused as rate limited (it may be tried again), the client let go (S10).
            let started = Instant::now();
            while let Some(wait) = shared.ask(&user, family).filter(|w| !w.is_zero()) {
                self.permitted()?;
                if started.elapsed() + wait > SHARED_WAIT_MOST {
                    return Err(Error::RateLimited(wait));
                }
                let mut step = wait.min(Duration::from_millis(200));
                if let Some(op) = self.operation {
                    step = step.min(op.deadline.saturating_duration_since(Instant::now()));
                }
                if step.is_zero() {
                    return Err(Error::DeadlineExceeded);
                }
                std::thread::sleep(step);
            }
        }
        let _waits = (!self.yields).then(|| Waits::new(&self.limiter, family));
        let since = Instant::now();
        loop {
            if self.yields && self.limiter.locked().ahead(family) {
                self.permitted()?;
                if since.elapsed() > YIELDS_MOST {
                    return Err(Error::RateLimited(Duration::from_secs(5)));
                }
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            let Some(wait) = self.turn(family, true)? else { return self.permitted() };
            #[cfg(test)]
            if let Some(pause) = &self.pacing_pause { if self.operation.is_none_or(|o| o.gate == self.allowed.operations.load(Ordering::Acquire)) { pause.wait(); pause.wait(); } }
            let mut step = wait.min(Duration::from_millis(50));
            if let Some(op) = self.operation {
                step = step.min(op.deadline.saturating_duration_since(Instant::now()));
            }
            if step.is_zero() {
                return Err(Error::DeadlineExceeded);
            }
            std::thread::sleep(step);
        }
    }
    fn back_off(&self, response: &Response) -> Error {
        let delay = retry_after(response.retry_after.as_deref());
        let shared = shared_pace().locked().clone();
        if let Some(shared) = shared {
            shared.told_to_wait(delay);
        }
        let until = Instant::now() + delay;
        let mut limiter = self.limiter.locked();
        limiter.blocked = Some(limiter.blocked.map_or(until, |old| old.max(until)));
        Error::RateLimited(delay)
    }
    fn request(&mut self, family: &'static str, method: &'static str, url: String, basic: Option<String>, body: Option<String>) -> Result<Response> {
        self.request_accepting(family, method, url, basic, body, &[])
    }
    fn request_accepting(
        &mut self,
        family: &'static str,
        method: &'static str,
        url: String,
        basic: Option<String>,
        body: Option<String>,
        accept: &[u16],
    ) -> Result<Response> {
        self.request_with(family, method, url, basic, body, None, accept, None)
    }
    /// [`Self::request`], an answer with a status of `accept` returned as it is (a request that tells those apart), and
    /// a form instead of a JSON body when one is given; sent only with `leave`, when there is one.
    #[allow(clippy::too_many_arguments)]
    fn request_with(
        &mut self,
        family: &'static str,
        method: &'static str,
        url: String,
        basic: Option<String>,
        body: Option<String>,
        form: Option<Form>,
        accept: &[u16],
        leave: Option<Leave>,
    ) -> Result<Response> {
        self.went = false;
        // Where a picture is stored is asked at once: the turn was taken where its address was asked. What stops a request
        // (signed out, VRChat's own pause) stops this one too.
        if std::mem::take(&mut self.sent_on) {
            self.permitted()?;
            self.unblocked()?;
        } else {
            self.pace(family)?;
        }
        let verifying = family == "auth" && url.contains("/twofactorauth/") && url.ends_with("/verify");
        // A request of a signed-in session (not a password, not a code under way): a 401 to it is looked into once.
        let of_session = basic.is_none() && self.pending_methods.is_empty() && !self.cookies.auth.is_empty();
        let again = (method == "GET").then(|| (url.clone(), body.clone()));
        let session_host = !self.bare && (url.starts_with("https://api.vrchat.cloud/") || url.starts_with("https://files.vrchat.cloud/"));
        let cookie = if session_host { self.cookies.header() } else { String::new() };
        self.permitted()?;
        // (Through another computer, whatever changes something: what became of it there does not hang on this one's session.)
        let unknown = ambiguous(method, family) || method != "GET" && self.transport.through();
        let shape_url = url.clone();
        let changes = method != "GET";
        // The groups' own policy (verify-r22 Major 2): an invite or an instance VRChat rate-limits says so, as before.
        let group_write = method != "GET" && family == groups::WRITES;
        let handoff = self.handoff.clone().filter(|_| method != "GET");
        // Whoever asked may have been told to stop while this waited its turn: asked here, and again as its first byte goes.
        if let Some(handoff) = &handoff {
            handoff.at_wire();
        }
        if handoff.as_ref().is_some_and(|h| h.now().is_err()) {
            return Err(Error::Disabled);
        }
        let called_off = || handoff.as_ref().is_some_and(|h| h.refused());
        let request = Request { method, url, cookie, basic, body, upload: None, handoff: handoff.clone(), form, deadline: self.operation.map(|o| o.deadline) };
        // The last thing before it is the network's: nothing is waited for between, and what is given is held meanwhile.
        let held = match leave {
            Some(leave) => Some(leave().ok_or(Error::Disabled)?),
            None => None,
        };
        // Asking that may have waited: signed out, or told to slow down meanwhile, it does not go either.
        if held.is_some() {
            self.permitted()?;
            self.unblocked()?;
        }
        self.went = true;
        let sent = self.transport.send_while(request, &|| self.permitted());
        drop(held);
        let response = sent.map_err(|e| if called_off() { Error::Disabled } else if unknown && !self.transport.through() { Error::OutcomeUnknown } else { e })?;
        // VRChat's own no to a change another computer sent: known, whatever its number. The pause that goes with it is kept
        // there, and the session is that one's.
        if changes && self.transport.through() && matches!(response.status, 401 | 429) {
            return Err(Error::Refused(response.status, error_message(&response.body)));
        }
        // Backoff survives a revoked grant. No response data or cookies do. A 429 that came back to a group write that went out
        // proves nothing about what the server did with it: unknown, the back-off kept (verify-r22 Major 2).
        if response.status == 429 {
            let refused = self.back_off(&response);
            return Err(if group_write { Error::OutcomeUnknown } else { refused });
        }
        self.permitted().map_err(|e| if unknown { Error::OutcomeUnknown } else { e })?;
        let before = self.cookies.clone();
        if session_host {
            self.cookies.absorb(&response.cookies);
            if let Some(d) = &mut self.detached {
                d.absorbed_cookies.extend(response.cookies.iter().cloned());
            }
        }
        if !before.auth.is_empty() && self.cookies.auth.is_empty() {
            // VRChat deleted the cookie: that session is over. A group write it answered otherwise than with a 401 may still
            // have been done (Major 2).
            self.end_because(method, &shape_url, response.status, "cookie_deleted");
            return Err(if group_write && response.status != 401 { Error::OutcomeUnknown } else { Error::Unauthorized });
        }
        if accept.contains(&response.status) {
            return Ok(response);
        }
        match response.status {
            400 if verifying => Err(Error::WrongCode),
            401 if !session_host => Err(Error::NotFound),
            // Already looked into: the session is alive, this one request was refused.
            401 if self.retrying => Err(Error::Refused(401, error_message(&response.body))),
            401 if of_session => match self.session_alive() {
                // Alive: a read is asked once more, anything else said to be refused (nothing was done).
                Ok(true) => match again {
                    Some((url, body)) => {
                        self.retrying = true;
                        let r = self.request_with(family, method, url, None, body, None, accept, None);
                        self.retrying = false;
                        r
                    }
                    None => Err(Error::Refused(401, error_message(&response.body))),
                },
                Ok(false) => {
                    let said = std::mem::take(&mut self.look_said);
                    self.end_because(method, &shape_url, 401, if said.is_empty() { "unauthorized_confirmed" } else { said });
                    Err(Error::Unauthorized)
                }
                // VRChat could not say (no network, 429, 5xx, signed out of Orbiters meanwhile): the session stays.
                Err(e) => Err(e),
            },
            401 => {
                self.end_because(method, &shape_url, 401, "unauthorized");
                Err(Error::Unauthorized)
            }
            404 | 403 => Err(Error::NotFound),
            500..=599 if unknown => Err(Error::OutcomeUnknown),
            500..=599 => {
                self.limiter.locked().unwell = Some(Instant::now());
                Err(Error::Unavailable)
            }
            // Redirects are not followed: for a social send it is no proof that VRChat did it.
            300..=399 if unknown => Err(Error::OutcomeUnknown),
            200..=399 => {
                if self.cookies != before && self.user.is_some() {
                    if let Some(d) = &mut self.detached {
                        d.needs_save = true;
                        d.save_required |= !unknown;
                    } else if let Err(e) = self.save() {
                        // A social send that VRChat took stays sent even when the session could not be saved here: an
                        // error now would let the person send it again.
                        if !unknown {
                            return Err(e);
                        }
                    }
                }
                self.keep_answer(changes, &shape_url, &response);
                Ok(response)
            }
            status => Err(Error::Refused(status, error_message(&response.body))),
        }
    }
    /// Keeps a read's answer as it came for the other computers, if one asked lately; something changed lets all of them go.
    fn keep_answer(&self, changes: bool, url: &str, response: &Response) {
        let mut caches = self.caches.locked();
        if changes {
            return caches.raw.clear();
        }
        let now = Instant::now();
        if caches.version != self.version || caches.raw_until.is_none_or(|until| until < now) || response.status != 200 || response.body.len() > RAW_ONE {
            return;
        }
        let Some(path) = url.strip_prefix(BASE) else { return };
        while caches.raw.len() >= RAW_MOST || caches.raw.values().map(|(_, b)| b.len()).sum::<usize>() + response.body.len() > RAW_ALL {
            let Some(oldest) = caches.raw.iter().min_by_key(|(_, (at, _))| *at).map(|(path, _)| path.clone()) else { break };
            caches.raw.remove(&oldest);
        }
        caches.raw.insert(path.into(), (now, Arc::new(response.body.clone())));
    }
    /// What VRChat answered to `path` at most `fresh` ago, whoever asked; from now on such answers are kept for a while.
    fn kept_answer(&self, path: &str, fresh: Duration) -> Option<Arc<Vec<u8>>> {
        let mut caches = self.caches.locked();
        caches.raw_until = Some(Instant::now() + Duration::from_secs(10 * 60));
        let version = caches.version;
        caches.raw.get(path).filter(|(at, _)| version == self.version && at.elapsed() <= fresh).map(|(_, body)| body.clone())
    }
    fn get(&mut self, family: &'static str, path: &str) -> Result<Response> {
        self.request(family, "GET", format!("{BASE}{path}"), None, None)
    }
    fn accept_login(&mut self, body: &[u8]) -> Result<Login> {
        let login = parse_login(body)?;
        if self.cookies.auth.is_empty() {
            return Err(Error::InvalidResponse);
        }
        match &login {
            Login::SignedIn(user) => {
                self.save()?;
                if self.user.is_none() || self.signed_in_at.is_none() {
                    self.signed_in_at = Some(Instant::now());
                }
                self.set_user(Some(user.clone()));
                self.ended = None;
                self.pending_methods.clear();
                self.challenge_verified = false;
            }
            Login::TwoFactor(methods) => {
                // A new challenge (also when a saved two-factor cookie no longer counts): the next code is sent.
                self.challenge_verified = false;
                self.set_user(None);
                self.caches.locked().clear();
                self.pending_methods = methods.clone();
            }
        }
        Ok(login)
    }
    /// The session file is replaced only once the new sign-in is complete: a wrong password or an abandoned code leaves
    /// the saved one as it was.
    pub fn sign_in(&mut self, username: &str, password: &str) -> Result<Login> {
        self.permitted()?;
        self.clear();
        (self.origin, self.signed_in_at) = ("sign_in", None);
        let response = self.request("auth", "GET", format!("{BASE}/auth/user"), Some(basic_header(username, password)), None)?;
        self.accept_login(&response.body)
    }
    /// Starts VRChat's device authorization (QR code) sign-in flow (`POST /api/1/auth/device/code`).
    /// Clears the in-memory session without replacing any saved session on disk until sign-in finishes.
    pub fn start_device_login(&mut self) -> Result<DeviceLogin> {
        self.permitted()?;
        self.clear();
        (self.origin, self.signed_in_at) = ("qr_sign_in", None);
        let response = self.request("auth", "POST", format!("{BASE}/auth/device/code"), None, Some("{}".into()))?;
        parse_device_login(&response.body)
    }
    /// Polls VRChat for approval of a pending QR code sign-in (`POST /api/1/auth/device/status`).
    /// On `DeviceStatus::Approved`, VRChat's `Set-Cookie` headers have been absorbed into memory; call [`Self::finish_device_login`].
    pub fn poll_device_login(&mut self, device_code: &str) -> Result<DeviceStatus> {
        self.permitted()?;
        if device_code.is_empty() {
            return Err(Error::InvalidResponse);
        }
        let body = serde_json::json!({ "deviceCode": device_code }).to_string();
        let response = self.request_accepting("auth", "POST", format!("{BASE}/auth/device/status"), None, Some(body), &[400])?;
        Ok(parse_device_status(response.status, &response.body))
    }
    /// Completes a QR code sign-in after [`DeviceStatus::Approved`]: confirms the account (`GET /api/1/auth/user`),
    /// saves the encrypted session on disk, or surfaces a two-factor challenge if VRChat asks for one.
    pub fn finish_device_login(&mut self) -> Result<Login> {
        self.permitted()?;
        if self.cookies.auth.is_empty() {
            return Err(Error::InvalidResponse);
        }
        (self.origin, self.signed_in_at) = ("qr_sign_in", None);
        self.current_login()
    }
    pub fn verify(&mut self, method: TwoFactor, code: &str) -> Result<Login> {
        self.permitted()?;
        if !self.pending_methods.contains(&method) {
            return Err(Error::InvalidResponse);
        }
        // A successful verification followed by a failed user lookup must not consume a recovery code twice.
        if self.challenge_verified {
            return self.current_login();
        }
        let body = serde_json::json!({"code":code}).to_string();
        let response = self.request("auth", "POST", format!("{BASE}/auth/twofactorauth/{}/verify", method.path()), None, Some(body));
        let response = response?;
        let value: serde_json::Value = serde_json::from_slice(&response.body).map_err(|_| Error::InvalidResponse)?;
        if value["verified"] != true {
            return Err(Error::WrongCode);
        }
        self.challenge_verified = true;
        self.current_login()
    }
    pub fn current_login(&mut self) -> Result<Login> {
        let r = self.get("auth", "/auth/user")?;
        if self.transport.through() {
            // Who is signed in there: no sign-in of this computer's, nothing kept, and a code asked there is asked there.
            let Login::SignedIn(user) = parse_login(&r.body)? else { return Err(Error::Unavailable) };
            if self.user.as_ref().is_some_and(|now| now.id == user.id) {
                self.set_user(Some(user.clone()));
            }
            return Ok(Login::SignedIn(user));
        }
        self.accept_login(&r.body)
    }
    pub fn cancel_login(&mut self) -> Result<()> {
        self.permitted()?;
        self.clear();
        Ok(())
    }
    /// Retry a saved or partly completed session without sending a password or repeating verification.
    pub fn resume(&mut self) -> Result<Option<Login>> {
        self.permitted()?;
        if self.cookies.auth.is_empty() {
            if !self.restore()? {
                return Ok(None);
            }
            (self.origin, self.signed_in_at) = ("restored", None);
        }
        self.current_login().map(Some)
    }
    pub fn current_user(&mut self) -> Result<User> {
        match self.current_login()? {
            Login::SignedIn(u) => Ok(u),
            _ => Err(Error::Unauthorized),
        }
    }
    /// The VRChat sign-in another app saved on this computer, taken at the person's own press (stream V, "Use my VRCX
    /// sign-in"): its two cookies, checked with VRChat at once (`GET /auth/user`; a 401 is looked into once more), kept in this app's own
    /// sealed session file as a sign-in would be, and marked borrowed ([`Self::sign_out`] never tells VRChat of it). A
    /// session that VRChat refuses or that still asks for a code is not taken: nothing is saved, no code is asked.
    pub fn adopt(&mut self, borrowed: Borrowed) -> Result<Login> {
        self.permitted()?;
        if borrowed.auth.is_empty() || !cookie_octets(&borrowed.auth) || !cookie_octets(&borrowed.two_factor_auth) {
            return Err(Error::Unauthorized);
        }
        self.clear();
        self.cookies = Cookies { auth: borrowed.auth, two_factor_auth: borrowed.two_factor_auth, borrowed: true, shared: false, owner: None };
        (self.origin, self.signed_in_at) = ("vrcx", None);
        match self.current_login() {
            Ok(Login::SignedIn(user)) => Ok(Login::SignedIn(user)),
            Ok(Login::TwoFactor(_)) => {
                self.clear();
                Err(Error::Unauthorized)
            }
            Err(e) => {
                self.clear();
                Err(e)
            }
        }
    }
    /// The session's version ([`Gate::session_version`]).
    pub fn session_version(&self) -> u64 {
        self.version
    }
    /// Which sign-in this session is of: another one after a sign-out and a sign-in as the very same account, but, unlike
    /// [`Self::session_version`], the same when a new grant takes the session over ([`Self::hand_over`]).
    pub fn sign_in_id(&self) -> u64 {
        self.sign_in
    }
    /// Whether the session is another app's, taken here ([`Self::adopt`]).
    pub fn borrowed(&self) -> bool {
        self.cookies.borrowed
    }
    /// Whether the session is also in use on another of the member's devices (given or taken, sync 1130 S).
    pub fn shared(&self) -> bool {
        self.cookies.shared
    }
    /// This device's session for another of the member's devices that asked for it (sync 1130 S), with the account it is
    /// of: only a session VRChat confirms now (one look at who is signed in; a session it ended is not given, and is ended
    /// here too). From then on it is shared: kept so in the sealed store.
    /// `look`: ask VRChat now (`GET /auth/user`); without it, the session as last confirmed (the giver coalesces its looks: one
    /// per session version and minute, round 3 S10).
    pub fn hand_out(&mut self, look: bool) -> Result<(Handed, User)> {
        self.authenticated()?;
        let user = if look { self.current_user()? } else { self.user.clone().ok_or(Error::Unauthorized)? };
        if !self.cookies.shared {
            self.cookies.shared = true;
            self.save()?;
            self.allowed.shared.store(!self.cookies.borrowed, Ordering::Release);
        }
        let handed = Handed { auth: self.cookies.auth.clone(), two_factor_auth: self.cookies.two_factor_auth.clone(), borrowed: self.cookies.borrowed };
        Ok((handed, user))
    }
    /// A session another of the member's devices gave (sync 1130 S): checked with VRChat at once (`GET /auth/user`), taken
    /// only when it is `expect`'s (the account this device last had, when it had one: never silently another account), kept
    /// in this app's own sealed session store as a sign-in would be, and marked shared. A session VRChat refuses, that asks for
    /// a code or that is another account's is not taken: nothing is saved, and the session in memory before stays.
    /// `version`: the session's version the asking device saw when it asked; anything signed in (or out) since wins (S04).
    /// `still`: asked again after VRChat's answer, right before the session is kept (the asking device may have stopped taking
    /// sessions meanwhile: round 3 S04): false, nothing is kept.
    /// `commit`: the caller's guard around the commit (round 5): it runs the closure it is given (the cookie replaced and
    /// saved) only while the taking is still allowed, holding what every invalidation of it takes; false: nothing kept.
    /// What it sends VRChat is that one read and nothing else, whatever comes back: no second look, no sign-out, no other call
    /// with those cookies. A session VRChat does not take HERE is still the giver's (batch 1239).
    pub fn adopt_handed(&mut self, handed: Handed, expect: Option<&str>, version: u64, commit: &dyn Fn(&mut dyn FnMut() -> bool) -> bool) -> std::result::Result<Login, NotTaken> {
        let mut look = Look { at: "before", status: None, second_step: false };
        self.adopt_looked(handed, expect, version, commit, &mut look).map_err(|error| NotTaken { error, look })
    }
    fn adopt_looked(&mut self, handed: Handed, expect: Option<&str>, version: u64, commit: &dyn Fn(&mut dyn FnMut() -> bool) -> bool, look: &mut Look) -> Result<Login> {
        self.permitted()?;
        // Under a known Orbiters member only, and only over the session state the question was asked from.
        let Some(owner) = self.allowed.owner() else { return Err(Error::Disabled) };
        if self.version != version {
            return Err(Error::Disabled);
        }
        let mut cookies = Cookies { auth: handed.auth.clone(), two_factor_auth: handed.two_factor_auth.clone(), borrowed: handed.borrowed, shared: true, owner: Some(owner) };
        // One look, apart from this client's own session (which stays as it is until the given one is taken).
        self.pace("auth")?;
        self.permitted()?;
        look.at = "look";
        let r = self.transport.send(Request { method: "GET", url: format!("{BASE}/auth/user"), cookie: cookies.header(), basic: None, body: None, upload: None, handoff: None, form: None, deadline: self.operation.map(|o| o.deadline) })?;
        look.status = Some(r.status);
        if r.status == 429 {
            return Err(self.back_off(&r));
        }
        self.permitted()?;
        if self.version != version {
            return Err(Error::Disabled);
        }
        cookies.absorb(&r.cookies);
        let user = match r.status {
            200..=299 if !cookies.auth.is_empty() => match parse_login(&r.body)? {
                Login::SignedIn(user) if expect.is_none_or(|e| e == user.id) => user,
                Login::SignedIn(_) => return Err(Error::NotYours),
                Login::TwoFactor(_) => {
                    look.second_step = true;
                    return Err(Error::Unauthorized);
                }
            },
            200..=299 | 401 => return Err(Error::Unauthorized),
            500..=599 => return Err(Error::Unavailable),
            status => return Err(Error::Refused(status, error_message(&r.body))),
        };
        // The replacement and its save happen inside the caller's guard, after its last check (no interval between them).
        look.at = "keeping";
        let mut cookies = Some(cookies);
        let mut failed = None;
        let kept = commit(&mut || {
            let Some(cookies) = cookies.take() else { return false };
            let before = std::mem::replace(&mut self.cookies, cookies);
            match self.save() {
                Ok(()) => true,
                Err(e) => {
                    self.cookies = before;
                    failed = Some(e);
                    false
                }
            }
        });
        if let Some(e) = failed {
            return Err(e);
        }
        if !kept {
            return Err(Error::Disabled);
        }
        self.clear_reads();
        self.pending_methods.clear();
        self.challenge_verified = false;
        (self.origin, self.signed_in_at) = ("device", Some(Instant::now()));
        self.changed();
        self.set_user(Some(user.clone()));
        self.ended = None;
        Ok(Login::SignedIn(user))
    }
    /// Signs out on this device only: forgotten here (memory, the session file and its copy), VRChat not told, so the member's
    /// other devices using the same session stay signed in (sync 1130 S).
    pub fn sign_out_here(&mut self) -> Result<SignedOut> {
        self.permitted()?;
        let removed = self.forget();
        Ok(SignedOut { removed, told: Told::Nothing })
    }
    /// Forgotten here whatever VRChat answers; VRChat told whatever could be removed here. Each said for itself. A session
    /// borrowed from another app is only forgotten here: telling VRChat would sign that app out too.
    pub fn sign_out(&mut self) -> Result<SignedOut> {
        self.permitted()?;
        let cookie = if self.cookies.borrowed { String::new() } else { self.cookies.header() };
        let removed = self.forget();
        Ok(SignedOut { removed, told: self.tell_signed_out(cookie) })
    }
    fn tell_signed_out(&mut self, cookie: String) -> Told {
        if cookie.is_empty() {
            return Told::Nothing;
        }
        let asked = self.pace("auth").and_then(|()| self.transport.send(Request { method: "PUT", url: format!("{BASE}/logout"), cookie, basic: None, body: None, upload: None, handoff: None, form: None, deadline: None }));
        match asked {
            Err(e) => Told::Failed(e),
            Ok(r) if r.status == 429 => Told::Failed(self.back_off(&r)),
            Ok(r) if (200..300).contains(&r.status) || r.status == 401 => Told::Yes,
            Ok(_) => Told::Failed(Error::Unavailable),
        }
    }
    pub fn avatar(&mut self, id: &str) -> Result<Avatar> {
        self.authenticated()?;
        if let Some((_, a)) = self.caches.locked().avatars.get(id).filter(|(at, _)| at.elapsed() < Duration::from_secs(86400)) {
            return Ok(a.clone());
        }
        let r = self.get("avatars", &format!("/avatars/{}", encode(id)))?;
        self.keep_avatar(id, &r.body)
    }
    /// Community specification: PUT /avatars/{avatarId}/select, authenticated session only.
    pub fn select_avatar(&mut self, id: &str) -> Result<()> {
        self.select_avatar_while(id, || true)
    }
    /// [`Self::select_avatar`], sent only if `current` says so once there is nothing left to wait for.
    pub fn select_avatar_while(&mut self, id: &str, current: impl FnOnce() -> bool) -> Result<()> {
        self.authenticated()?;
        if !id.starts_with("avtr_") || id.len() != 41 { return Err(Error::InvalidResponse); }
        let leave: Leave = Box::new(|| current().then(|| Box::new(()) as Box<dyn Held>));
        self.request_with("avatars", "PUT", format!("{BASE}/avatars/{}/select", encode(id)), None, None, None, &[], Some(leave))?;
        Ok(())
    }
    /// The avatar the account wears as VRChat has it now (`GET /auth/user`'s `currentAvatar`): the one the game starts in
    /// next. Read only: the sign-in kept is not touched.
    pub fn worn_avatar(&mut self) -> Result<String> {
        self.authenticated()?;
        let r = self.get("auth", "/auth/user")?;
        let v: serde_json::Value = serde_json::from_slice(&r.body).map_err(|_| Error::InvalidResponse)?;
        note_account(&v);
        v.get("currentAvatar").and_then(|a| a.as_str()).filter(|a| crate::contracts::avatar_gun::is_avatar_id(a)).map(str::to_string).ok_or(Error::InvalidResponse)
    }
    /// [`Self::select_avatar`] for an account whose game is not running (batch 1216 [14], as VRChat's site's "Change Into
    /// Avatar"): the avatar VRChat says the account wears after it (its answer is the account, `currentAvatar`).
    pub fn choose_avatar(&mut self, id: &str) -> Result<String> {
        self.authenticated()?;
        if !crate::contracts::avatar_gun::is_avatar_id(id) {
            return Err(Error::InvalidResponse);
        }
        let r = self.request("avatars", "PUT", format!("{BASE}/avatars/{}/select", encode(id)), None, None)?;
        let v: serde_json::Value = serde_json::from_slice(&r.body).map_err(|_| Error::InvalidResponse)?;
        note_account(&v);
        Ok(v.get("currentAvatar").and_then(|a| a.as_str()).unwrap_or_default().to_string())
    }
    fn keep_avatar(&mut self, id: &str, body: &[u8]) -> Result<Avatar> {
        let a: Avatar = serde_json::from_slice(body).map_err(|e| unreadable("avatar", body.len(), &e))?;
        let mut caches = self.caches.locked();
        if caches.version == self.version && self.allowed.allowed() {
            if caches.avatars.len() >= 512 {
                caches.avatars.clear();
            }
            caches.avatars.insert(id.into(), (Instant::now(), a.clone()));
        }
        Ok(a)
    }
    /// A world, cached for a day like avatars.
    pub fn world(&mut self, id: &str) -> Result<World> {
        self.authenticated()?;
        if let Some((_, w)) = self.caches.locked().worlds.get(id).filter(|(at, _)| at.elapsed() < Duration::from_secs(86400)) {
            return Ok(w.clone());
        }
        self.fetch_world(id)
    }
    /// Always asks (a world's thumbnail changes with its uploads), and keeps the answer for [`Client::world`].
    fn fetch_world(&mut self, id: &str) -> Result<World> {
        let r = self.get("worlds", &format!("/worlds/{}", encode(id)))?;
        self.keep_world(id, &r.body)
    }
    fn keep_world(&mut self, id: &str, body: &[u8]) -> Result<World> {
        let w: World = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse)?;
        for (instance, people, _) in &w.instances {
            note_people(id, instance, *people);
        }
        let mut caches = self.caches.locked();
        if caches.version == self.version && self.allowed.allowed() {
            if caches.worlds.len() >= 512 {
                caches.worlds.clear();
            }
            caches.worlds.insert(id.into(), (Instant::now(), w.clone()));
        }
        Ok(w)
    }
    /// A world's thumbnail address (its own uploads included, public or not).
    pub fn world_thumbnail(&mut self, id: &str) -> Result<String> {
        self.authenticated()?;
        let w = self.fetch_world(id)?;
        Ok(if w.thumbnail_image_url.is_empty() { w.image_url } else { w.thumbnail_image_url })
    }
    /// The author's VRChat user ID of `id` (an avatar or a world) if already in the day-long in-memory cache; never sends a request.
    pub fn cached_author_of(&self, id: &str) -> Option<String> {
        let caches = self.caches.locked();
        let author = match Kind::of(id)? {
            Kind::Avatar => caches.avatars.get(id).filter(|(at, _)| at.elapsed() < Duration::from_secs(86400)).map(|(_, a)| &a.author_id)?,
            Kind::World => caches.worlds.get(id).filter(|(at, _)| at.elapsed() < Duration::from_secs(86400)).map(|(_, w)| &w.author_id)?,
        };
        (!author.is_empty()).then(|| author.clone())
    }
    /// The author's VRChat user ID of `id` (an avatar or a world), from the day-long caches. An ID VRChat does not
    /// show to the account, or of another kind, returns `Ok(None)`.
    pub fn author_of(&mut self, id: &str) -> Result<Option<String>> {
        self.authenticated()?;
        let author = match Kind::of(id) {
            Some(Kind::Avatar) => self.avatar(id).map(|a| a.author_id),
            Some(Kind::World) => self.world(id).map(|w| w.author_id),
            None => return Ok(None),
        };
        match author {
            Ok(author) => Ok((!author.is_empty()).then_some(author)),
            Err(Error::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }
    /// Whether the signed-in account uploaded `id` (an avatar or a world), from the day-long caches. An ID VRChat does not
    /// show to the account, or of another kind, is not its own.
    pub fn owns(&mut self, id: &str) -> Result<bool> {
        self.authenticated()?;
        let me = self.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        Ok(self.author_of(id)?.is_some_and(|author| !me.is_empty() && author.eq_ignore_ascii_case(&me)))
    }
    /// The friends, every page; kept five minutes.
    pub fn friends(asks: &mut impl Asks) -> Result<Vec<User>> {
        let kept = asks.ask(None, |c| {
            c.authenticated()?;
            Ok(c.caches.locked().friends.as_ref().filter(|(at, _)| at.elapsed() < Duration::from_secs(300)).map(|(_, friends)| friends.clone()))
        })?;
        if let Some(friends) = kept {
            return Ok(friends);
        }
        let mut all = BTreeMap::new();
        for offline in [false, true] {
            let whole = pages(asks, "friends", 101, |page| format!("/auth/user/friends?offline={offline}&n=100&offset={}", page * 100), |body| {
                let page: Vec<User> = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse)?;
                let n = page.len();
                all.extend(page.into_iter().map(|u| (u.id.clone(), u)));
                Ok(n)
            })?;
            if !whole {
                return Err(Error::InvalidResponse);
            }
        }
        let all: Vec<_> = all.into_values().collect();
        asks.ask(None, |c| {
            let mut caches = c.caches.locked();
            if caches.version == c.version && c.allowed.allowed() {
                caches.friends = Some((Instant::now(), all.clone()));
            }
            Ok(all)
        })
    }
    pub fn user(&mut self, id: &str) -> Result<User> {
        self.authenticated()?;
        let r = self.get("users", &format!("/users/{}", encode(id)))?;
        serde_json::from_slice(&r.body).map_err(|_| Error::InvalidResponse)
    }
    /// Whether the instance (`25332~hidden(usr_…)~region(eu)~nonce(…)`, as VRChat's log names it) is still open:
    /// `Some(false)` when VRChat no longer knows it (404 "Instance not found", or the `null` it answers an unknown
    /// instance with) or reports it closed, `None` when access is denied: a hidden instance cannot be declared dead.
    pub fn instance_alive(&mut self, world: &str, instance: &str) -> Result<Option<bool>> {
        self.instance_seen(world, instance, Duration::from_secs(60)).map(|(alive, _)| alive)
    }
    /// [`Self::instance_alive`] as VRChat said it `at_most` ago (an answer is kept a minute), and how long ago that was
    /// (verify3-r21 M2: what is built on it counts from then, not from now).
    pub fn instance_seen(&mut self, world: &str, instance: &str, at_most: Duration) -> Result<(Option<bool>, Duration)> {
        self.authenticated()?;
        let key = (world.to_owned(), instance.to_owned());
        if let Some((at, alive)) = self.caches.locked().instances.get(&key).filter(|(at, _)| at.elapsed() < at_most.min(Duration::from_secs(60))) {
            return Ok((*alive, at.elapsed()));
        }
        // The answer is as old as its asking, at most.
        let asked = Instant::now();
        // The location goes as VRChat writes it: percent-encoded, the `( )` of its parts are refused (400).
        let url = format!("{BASE}/instances/{}:{}", path_segment(world), path_segment(instance));
        let alive = match self.request_accepting("instances", "GET", url, None, None, &[404]) {
            Ok(r) if r.status == 404 => Ok(Some(false)),
            Ok(r) if (300..400).contains(&r.status) => Err(Error::Refused(r.status, String::new())),
            Ok(r) => serde_json::from_slice::<serde_json::Value>(&r.body)
                .map(|v| {
                    if let Some(n) = v["n_users"].as_u64().and_then(|n| u32::try_from(n).ok()) {
                        note_people(world, instance, n);
                    }
                    instance_open(&v)
                })
                .map_err(|_| Error::InvalidResponse),
            Err(Error::NotFound) => Ok(None),
            Err(e) => Err(e),
        }?;
        {
            let mut caches = self.caches.locked();
            if caches.version == self.version && self.allowed.allowed() {
                if caches.instances.len() >= 256 {
                    caches.instances.clear();
                }
                caches.instances.insert(key, (asked, alive));
            }
        }
        Ok((alive, asked.elapsed()))
    }
    /// A page of a world list ([`world_list_path`]) and whether another follows, read as VRChat's `LimitedWorld`s. Kept
    /// five minutes (the favorites one): typing a search again, or paging back, asks nothing.
    pub fn find_worlds(&mut self, list: &crate::maps::WorldList, page: usize) -> Result<(Vec<crate::maps::FoundWorld>, bool)> {
        self.authenticated()?;
        let path = world_list_path(list, page);
        let keep = if matches!(list, crate::maps::WorldList::Favorites | crate::maps::WorldList::FavoriteGroup(_)) { Duration::from_secs(60) } else { Duration::from_secs(300) };
        if let Some((_, worlds, more)) = self.caches.locked().world_lists.get(&path).filter(|(at, ..)| at.elapsed() < keep) {
            return Ok((worlds.clone(), *more));
        }
        let r = self.get("worlds", &path)?;
        let (worlds, more) = parse_world_list(&r.body)?;
        {
            let mut caches = self.caches.locked();
            if caches.version == self.version && self.allowed.allowed() {
                if caches.world_lists.len() >= 64 {
                    caches.world_lists.clear();
                }
                caches.world_lists.insert(path, (Instant::now(), worlds.clone(), more));
            }
        }
        Ok((worlds, more))
    }
    /// The account's world favourite groups, its playlists of worlds in VRChat's menu (Favorites 1 to 4, more with VRC+):
    /// each one's tag (`worlds1`…, what `/worlds/favorites?tag=` takes) and the name the account gave it, in VRChat's order.
    pub fn favorite_world_groups(&mut self) -> Result<Vec<(String, String)>> {
        self.authenticated()?;
        let r = self.get("favorites", "/favorite/groups?type=world&n=50")?;
        parse_favorite_groups(&r.body, "world")
    }
    /// The first bounded batch of fresh visible instances; remaining holds the exact IDs for continuation.
    pub fn world_instances(&mut self, world: &str) -> Result<WorldInstances> {
        self.authenticated()?;
        let w = self.fetch_world(world)?;
        self.world_instance_batch(world, w.instances.into_iter().map(|(id, _, _)| id).collect())
    }
    pub fn world_instance_ids(&mut self, world: &str) -> Result<Vec<String>> {
        self.authenticated()?;
        Ok(self.fetch_world(world)?.instances.into_iter().map(|(id, _, _)| id).collect())
    }
    pub fn world_instance_batch(&mut self, world: &str, ids: Vec<String>) -> Result<WorldInstances> {
        let mut result = WorldInstances::default();
        result.remaining = ids.iter().skip(16).cloned().collect();
        for id in ids.into_iter().take(16) {
            match self.world_instance(world, &id) {
                Ok(Some(i)) => result.items.push(i),
                Ok(None) | Err(Error::NotFound) => result.unavailable += 1,
                Err(e) => return Err(e),
            }
        }
        Ok(result)
    }
    pub fn world_instance(&mut self, world: &str, id: &str) -> Result<Option<WorldInstance>> {
        self.authenticated()?;
        let r = self.get("instances", &format!("/instances/{}:{}", path_segment(world), path_segment(id)))?;
        let v: serde_json::Value = serde_json::from_slice(&r.body).map_err(|_| Error::InvalidResponse)?;
        if v.is_null() { return Ok(None); }
        instance_details(&v, world, Some(id)).map(Some)
    }
    pub fn create_instance(&mut self, world: &str, access: CreateAccess, region: InstanceRegion) -> Result<WorldInstance> {
        self.authenticated()?;
        let owner = self.user.as_ref().ok_or(Error::Unauthorized)?.id.clone();
        let body = instance_body(world, &owner, access, region);
        let r = self.request("instances", "POST", format!("{BASE}/instances"), None, Some(body.to_string()))?;
        let v: serde_json::Value = serde_json::from_slice(&r.body).map_err(|_| Error::OutcomeUnknown)?;
        let i = instance_details(&v, world, None).map_err(|_| Error::OutcomeUnknown)?;
        let expected = match access { CreateAccess::Public => InstanceAccess::Public, CreateAccess::FriendsPlus => InstanceAccess::FriendsPlus,
            CreateAccess::Friends => InstanceAccess::Friends, CreateAccess::InvitePlus => InstanceAccess::InvitePlus, CreateAccess::Invite => InstanceAccess::Invite };
        if i.access != expected || v["region"] != serde_json::to_value(region).map_err(|_| Error::OutcomeUnknown)?
            || (access != CreateAccess::Public && v["ownerId"].as_str() != Some(owner.as_str())) { return Err(Error::OutcomeUnknown); }
        Ok(i)
    }
    /// A new private instance of `world` in `region`, owned by the signed-in account (`12345~private(usr_…)~region(eu)~nonce(…)`):
    /// invite only, nobody can ask to join it. An answer that names anything else is refused here, so that what comes
    /// out of this is always such an instance ([`private_instance_of`]).
    pub fn create_private_instance(&mut self, world: &str, region: &str) -> Result<String> {
        self.authenticated()?;
        let owner = self.user.as_ref().map(|u| u.id.clone()).ok_or(Error::Unauthorized)?;
        let body = serde_json::json!({ "worldId": world, "type": "private", "ownerId": owner, "region": region, "canRequestInvite": false });
        let r = self.request("instances", "POST", format!("{BASE}/instances"), None, Some(body.to_string()))?;
        let reply: serde_json::Value = serde_json::from_slice(&r.body).map_err(|_| Error::InvalidResponse)?;
        created_instance(&reply, world, &owner).ok_or(Error::InvalidResponse)
    }
    /// The short name of an instance the account may enter (`GET /instances/{world}:{instance}/shortName`): its `shortName`, else
    /// its `secureName`, as VRCX takes them for the launch link of an instance that is not public. Read only; `None` when VRChat
    /// gives neither in VRChat's own shape.
    pub fn instance_short_name(&mut self, world: &str, instance: &str) -> Result<Option<String>> {
        self.authenticated()?;
        let r = self.get("instances", &format!("/instances/{}:{}/shortName", path_segment(world), path_segment(instance)))?;
        let v: serde_json::Value = serde_json::from_slice(&r.body).map_err(|_| Error::InvalidResponse)?;
        Ok(short_name_of(&v))
    }
    /// Sends the signed-in account an invite to an exact instance. UI callers must use the service's scoped
    /// listed/created destination validation before reaching this transport operation.
    pub fn invite_self(&mut self, world: &str, instance: &str) -> Result<()> {
        self.authenticated()?;
        let url = format!("{BASE}/invite/myself/to/{}:{}", path_segment(world), path_segment(instance));
        self.request("invites", "POST", url, None, Some("{}".into())).map(drop)
    }
    /// Only VRChat-owned image hosts. Redirects to any other host are refused before credentials leave the process.
    pub fn image(&mut self, url: &str) -> Result<Vec<u8>> {
        self.authenticated()?;
        let mut url = url.to_string();
        // Whether VRChat's API gave this address, just now.
        let mut given = false;
        for hop in 0..5 {
            if !image_url_allowed(&url) {
                if hop > 0 {
                    elsewhere(&url);
                }
                return Err(Error::UnsafeUrl);
            }
            self.sent_on = given && stored(&url);
            given = !stored(&url);
            let r = self.request("images", "GET", url, None, None)?;
            if (200..300).contains(&r.status) {
                return Ok(r.body);
            }
            // Neither a picture nor where it is: with its status, or the log could not tell why.
            let status = r.status;
            url = r.location.ok_or(Error::Refused(status, String::new()))?;
        }
        Err(Error::InvalidResponse)
    }

    // The file API, as VRChat's SDK and VRCX use it for a picture. Each call checks the session again: a sign-out during
    // an upload stops it at its next step.
    /// The item asked again (not from the caches): who uploaded it, its name and picture.
    fn fresh(&mut self, kind: Kind, id: &str) -> Result<World> {
        self.authenticated()?;
        let r = self.get(kind.collection(), &format!("/{}/{}", kind.collection(), encode(id)))?;
        if kind == Kind::Avatar {
            self.keep_avatar(id, &r.body)?;
        }
        self.keep_world_like(kind, id, &r.body)
    }
    /// An avatar's answer read for the fields it shares with a world's; a world's kept for [`Client::world`].
    fn keep_world_like(&mut self, kind: Kind, id: &str, body: &[u8]) -> Result<World> {
        match kind {
            Kind::World => self.keep_world(id, body),
            Kind::Avatar => serde_json::from_slice(body).map_err(|_| Error::InvalidResponse),
        }
    }
    fn file(&mut self, id: &str) -> Result<RemoteFile> {
        self.authenticated()?;
        let r = self.get("files", &format!("/file/{}", encode(id)))?;
        serde_json::from_slice(&r.body).map_err(|_| Error::InvalidResponse)
    }
    fn create_file(&mut self, name: &str) -> Result<RemoteFile> {
        self.authenticated()?;
        let body = serde_json::json!({"name": name, "mimeType": "image/png", "extension": ".png"}).to_string();
        let r = self.request("files", "POST", format!("{BASE}/file"), None, Some(body))?;
        serde_json::from_slice(&r.body).map_err(|_| Error::InvalidResponse)
    }
    /// A new version of file `id` for a picture of `png` bytes with signature `signature`: its number.
    fn add_version(&mut self, id: &str, file: &Part, signature: &Part) -> Result<u64> {
        self.authenticated()?;
        let body = version_body(file, signature);
        let r = self.request("files", "POST", format!("{BASE}/file/{}", encode(id)), None, Some(body))?;
        let f: RemoteFile = serde_json::from_slice(&r.body).map_err(|_| Error::InvalidResponse)?;
        f.latest().filter(|v| v.version > 0).map(|v| v.version).ok_or(Error::InvalidResponse)
    }
    /// The storage address the `part` (`file` or `signature`) of a version goes to.
    fn start_part(&mut self, id: &str, version: u64, part: &str) -> Result<String> {
        self.authenticated()?;
        let r = self.request("files", "PUT", format!("{BASE}/file/{}/{version}/{part}/start", encode(id)), None, None)?;
        let v: serde_json::Value = serde_json::from_slice(&r.body).map_err(|_| Error::InvalidResponse)?;
        v["url"].as_str().filter(|u| !u.is_empty()).map(str::to_owned).ok_or(Error::InvalidResponse)
    }
    fn finish_part(&mut self, id: &str, version: u64, part: &str) -> Result<()> {
        self.authenticated()?;
        // One part, so no ETags (the signature never has any); the two counters are always zero, in strings.
        let body = serde_json::json!({"maxParts": "0", "nextPartNumber": "0"}).to_string();
        self.request("files", "PUT", format!("{BASE}/file/{}/{version}/{part}/finish", encode(id)), None, Some(body)).map(drop)
    }
    /// Deletes the latest unfinished version of file `id` (`DELETE /file/{id}/{version}`).
    fn delete_file_version(&mut self, id: &str, version: u64) -> Result<()> {
        self.authenticated()?;
        self.request("files", "DELETE", format!("{BASE}/file/{}/{version}", encode(id)), None, None).map(drop)
    }
    /// Deletes a newly created file container (`DELETE /file/{id}`) when its first upload failed before finishing.
    fn delete_file(&mut self, id: &str) -> Result<()> {
        self.authenticated()?;
        self.request("files", "DELETE", format!("{BASE}/file/{}", encode(id)), None, None).map(drop)
    }
    /// Points the item at its new picture; VRChat's answer must name it.
    fn set_image(&mut self, kind: Kind, id: &str, image_url: &str) -> Result<Replaced> {
        self.authenticated()?;
        let body = serde_json::json!({"id": id, "imageUrl": image_url}).to_string();
        let r = self.request(kind.collection(), "PUT", format!("{BASE}/{}/{}", kind.collection(), encode(id)), None, Some(body))?;
        if kind == Kind::Avatar {
            self.keep_avatar(id, &r.body)?;
        }
        let item = self.keep_world_like(kind, id, &r.body)?;
        if item.image_url != image_url {
            return Err(Error::InvalidResponse);
        }
        Ok(Replaced { image_url: item.image_url, thumbnail_image_url: item.thumbnail_image_url })
    }
}

/// A picture's new addresses on VRChat, once [`replace_image`] pointed its item at them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Replaced {
    pub image_url: String,
    pub thumbnail_image_url: String,
}
/// Where [`replace_image`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    /// Making sure the signed-in account uploaded the item.
    Checking,
    /// Adding a version to the item's picture file.
    Preparing,
    Uploading,
    /// Uploading the picture's librsync signature, which VRChat's files keep beside each version.
    Signing,
    /// Waiting for VRChat to call the version complete.
    Processing,
    /// Pointing the item at its new picture.
    Saving,
}
impl Step {
    pub fn label(self) -> &'static str {
        match self {
            Self::Checking => tr("Checking it is yours…"),
            Self::Preparing => tr("Preparing the upload…"),
            Self::Uploading => tr("Uploading the picture…"),
            Self::Signing => tr("Uploading its signature…"),
            Self::Processing => tr("VRChat is checking it…"),
            Self::Saving => tr("Saving…"),
        }
    }
    /// How far the replacement is (0 to 1) once this step starts.
    pub fn progress(self) -> f32 {
        match self {
            Self::Checking => 0.04,
            Self::Preparing => 0.14,
            Self::Uploading => 0.24,
            Self::Signing => 0.66,
            Self::Processing => 0.76,
            Self::Saving => 0.9,
        }
    }
}

/// A part of a file version: its bytes, type and base64 MD5 (the form both VRChat's file API and `Content-MD5` take).
struct Part<'a> {
    bytes: &'a [u8],
    mime: &'static str,
    md5: String,
}
impl<'a> Part<'a> {
    fn new(bytes: &'a [u8], mime: &'static str) -> Self {
        Self { bytes, mime, md5: md5_base64(bytes) }
    }
}
fn version_body(file: &Part, signature: &Part) -> String {
    serde_json::json!({
        "signatureMd5": signature.md5,
        "signatureSizeInBytes": signature.bytes.len(),
        "fileMd5": file.md5,
        "fileSizeInBytes": file.bytes.len(),
    })
    .to_string()
}
fn md5_base64(bytes: &[u8]) -> String {
    STANDARD.encode(md5(bytes))
}
/// MD5 (RFC 1321), which VRChat's file API checks uploads with.
fn md5(data: &[u8]) -> [u8; 16] {
    const SHIFT: [u32; 16] = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be,
        0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c,
        0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1,
        0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];
    let mut state: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&((data.len() as u64).wrapping_mul(8)).to_le_bytes());
    for chunk in padded.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (w, c) in m.iter_mut().zip(chunk.chunks_exact(4)) {
            *w = u32::from_le_bytes(c.try_into().unwrap());
        }
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(SHIFT[(i / 16) * 4 + i % 4]));
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
    let mut out = [0u8; 16];
    for (o, s) in out.chunks_exact_mut(4).zip(state) {
        o.copy_from_slice(&s.to_le_bytes());
    }
    out
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteFile {
    id: String,
    #[serde(default)]
    owner_id: String,
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    versions: Vec<RemoteVersion>,
}
#[derive(Deserialize)]
struct RemoteVersion {
    version: u64,
    #[serde(default)]
    status: String,
}
impl RemoteFile {
    fn latest(&self) -> Option<&RemoteVersion> {
        self.versions.iter().max_by_key(|v| v.version)
    }
    /// A PNG file of `me` whose last version is complete takes the next version, as the SDK's uploads do. One with an
    /// upload left unfinished (here or by the SDK) is left alone: a new file is made instead, nothing deleted.
    fn takes_a_version(&self, me: &str) -> bool {
        self.owner_id == me && self.mime_type == "image/png" && self.latest().is_some_and(|v| v.status == "complete")
    }
}
/// The file a VRChat picture address names (`https://api.vrchat.cloud/api/1/file/file_<uuid>/<version>/file`).
fn file_id(url: &str) -> Option<&str> {
    url.split(['/', '?', '#']).find(|s| s.len() > 5 && s.starts_with("file_") && s[5..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// Best-effort cleanup of a newly created file or unfinished file version when an upload fails before saving.
/// Skipped when the grant was revoked, auth dropped, or VRChat rate-limited us.
fn cleanup_unfinished(client: &ClientLock, file: &str, version: Option<u64>, created_new: bool, err: &Error) {
    if matches!(err, Error::Disabled | Error::Unauthorized | Error::RateLimited(_)) {
        return;
    }
    let _ = client.detached("replace_cleanup", |_| Ok(()), |c| {
        if created_new {
            let _ = c.delete_file(file);
        } else if let Some(v) = version {
            let _ = c.delete_file_version(file, v);
        }
        Ok(())
    });
}

/// Replaces the picture of `id`, an avatar or a world the signed-in account uploaded, with `png` (a PNG), the way
/// VRChat's SDK and VRCX do: a new version of the item's own picture file (or of a new file when it has none that
/// can take one) gets the picture and its librsync signature, each put to the storage address VRChat hands out for
/// it, and once VRChat calls the version complete the item is pointed at
/// `https://api.vrchat.cloud/api/1/file/<file>/<version>/file`. `progress` hears each step as it starts.
///
/// The owner is asked again first: anything another account uploaded is refused before a byte is sent. The client
/// is never held across network I/O or waits, so other requests continue concurrently. When an upload
/// fails before saving, the half-created file version (or newly created file) is cleaned up best-effort so the file
/// stays reusable on the next attempt.
pub fn replace_image(client: &ClientLock, id: &str, png: &[u8], mut progress: impl FnMut(Step)) -> Result<Replaced> {
    let kind = Kind::of(id).ok_or(Error::NotFound)?;
    progress(Step::Checking);
    let (me, item) = client.detached("replace_check", Client::authenticated, |c| {
        let me = c.user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
        Ok((me, c.fresh(kind, id)?))
    })?;
    if item.author_id.is_empty() || item.author_id != me {
        return Err(Error::NotYours);
    }
    progress(Step::Preparing);
    let signature = signature(png);
    let parts = [("file", Part::new(png, "image/png")), ("signature", Part::new(&signature, "application/x-rsync-signature"))];
    let (file, version, created_new) = {
        let (file, created_new) = client.detached("replace_prepare", Client::authenticated, |c| {
            let existing = match file_id(&item.image_url) {
                Some(f) => match c.file(f) {
                    Ok(file) if file.takes_a_version(&me) => Some(file.id),
                    Ok(_) | Err(Error::NotFound) => None,
                    Err(e) => return Err(e),
                },
                None => None,
            };
            Ok(match existing {
                Some(f) => (f, false),
                None => (c.create_file(&format!("{} - {} - Image", kind.label(), item.name))?.id, true),
            })
        })?;
        let version = match client.detached("replace_version", Client::authenticated, |c| c.add_version(&file, &parts[0].1, &parts[1].1)) {
            Ok(v) => v,
            Err(e) => {
                cleanup_unfinished(client, &file, None, created_new, &e);
                return Err(e);
            }
        };
        (file, version, created_new)
    };
    let uploaded = (|| -> Result<()> {
        for ((name, part), step) in parts.iter().zip([Step::Uploading, Step::Signing]) {
            progress(step);
            let url = client.detached("replace_start", Client::authenticated, |c| c.start_part(&file, version, name))?;
            put_part(client, &url, part)?;
            client.detached("replace_finish", Client::authenticated, |c| c.finish_part(&file, version, name))?;
        }
        progress(Step::Processing);
        let mut attempts = 0;
        loop {
            let status = client.detached("replace_poll", Client::authenticated, |c| {
                let f = c.file(&file)?;
                Ok(f.versions.into_iter().find(|v| v.version == version).map(|v| v.status).unwrap_or_default())
            })?;
            match status.as_str() {
                "complete" => break,
                "waiting" | "queued" if attempts < 30 => {}
                "waiting" | "queued" => return Err(Error::Processing),
                _ => return Err(Error::InvalidResponse),
            }
            attempts += 1;
            // The client stays free meanwhile; a revoked grant ends the wait.
            for _ in 0..4 {
                std::thread::sleep(Duration::from_millis(500));
                client.locked_as("replace_permitted").permitted()?;
            }
        }
        Ok(())
    })();
    if let Err(e) = uploaded {
        cleanup_unfinished(client, &file, Some(version), created_new, &e);
        return Err(e);
    }
    progress(Step::Saving);
    client.detached("replace_save", Client::authenticated, |c| c.set_image(kind, id, &format!("{BASE}/file/{file}/{version}/file")))
}
/// Puts a part to the storage address VRChat just gave for it, without the client locked: no session cookie or
/// credential goes with it and none is taken from the answer, and VRChat's back-off is not touched by the storage's.
fn put_part(client: &ClientLock, url: &str, part: &Part) -> Result<()> {
    if !upload_url_allowed(url) {
        return Err(Error::UnsafeUrl);
    }
    let (transport, gate) = client.detached("replace_upload", Client::authenticated, |c| {
        c.pace("uploads")?;
        Ok((c.transport.clone(), c.allowed.clone()))
    })?;
    let upload = Upload { mime: part.mime, md5: part.md5.clone(), bytes: part.bytes.to_vec() };
    let r = transport.send(Request { method: "PUT", url: url.into(), cookie: String::new(), basic: None, body: None, upload: Some(upload), handoff: None, form: None, deadline: None })?;
    if !gate.allowed() {
        return Err(Error::Disabled);
    }
    match r.status {
        200..=299 => Ok(()),
        500..=599 => Err(Error::Unavailable),
        _ => Err(Error::Upload),
    }
}
/// VRChat hands out Amazon S3 addresses for uploads (presigned for one object, valid minutes): HTTPS on the default
/// port, without credentials in the address. Anything else is refused before the picture leaves.
fn upload_url_allowed(url: &str) -> bool {
    let Ok(uri) = url.parse::<ureq::http::Uri>() else { return false };
    let host = uri.host().unwrap_or_default().to_ascii_lowercase();
    uri.scheme_str() == Some("https")
        && (host.ends_with(".amazonaws.com") || host == "files.vrchat.cloud")
        && uri.port_u16().is_none()
        && !uri.authority().is_some_and(|a| a.as_str().contains('@'))
}

/// The librsync signature VRChat's file versions keep beside each upload, as its SDK and VRCX make it (librsync.net's
/// defaults): a header of the BLAKE2 signature magic (`rs\x017`), the block length (2048) and the strong-sum length
/// (32), then for each 2 KiB block its rolling checksum and its BLAKE2b-256, all big-endian.
pub fn signature(data: &[u8]) -> Vec<u8> {
    const MAGIC: u32 = 0x7273_0137;
    const BLOCK: usize = 2048;
    const STRONG: usize = 32;
    let mut out = Vec::with_capacity(12 + data.len().div_ceil(BLOCK) * (4 + STRONG));
    for word in [MAGIC, BLOCK as u32, STRONG as u32] {
        out.extend_from_slice(&word.to_be_bytes());
    }
    for block in data.chunks(BLOCK) {
        out.extend_from_slice(&rollsum(block).to_be_bytes());
        out.extend_from_slice(&blake2b_256(block)[..STRONG]);
    }
    out
}
/// librsync's weak checksum (`rollsum.c`, with its character offset of 31): the low halves of its two sums.
fn rollsum(block: &[u8]) -> u32 {
    const OFFSET: u64 = 31;
    let (mut s1, mut s2) = (0u64, 0u64);
    for &b in block {
        s1 = s1.wrapping_add(b as u64 + OFFSET);
        s2 = s2.wrapping_add(s1);
    }
    ((s2 << 16) | (s1 & 0xffff)) as u32
}
/// BLAKE2b (RFC 7693) with a 32-byte digest and no key: librsync's strong sum.
fn blake2b_256(data: &[u8]) -> [u8; 32] {
    const IV: [u64; 8] = [
        0x6a09e667f3bcc908,
        0xbb67ae8584caa73b,
        0x3c6ef372fe94f82b,
        0xa54ff53a5f1d36f1,
        0x510e527fade682d1,
        0x9b05688c2b3e6c1f,
        0x1f83d9abfb41bd6b,
        0x5be0cd19137e2179,
    ];
    const SIGMA: [[usize; 16]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
        [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
        [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
        [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
        [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
        [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
        [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
        [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
        [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    ];
    fn compress(h: &mut [u64; 8], block: &[u8; 128], bytes: u128, last: bool) {
        let mut m = [0u64; 16];
        for (w, c) in m.iter_mut().zip(block.chunks_exact(8)) {
            *w = u64::from_le_bytes(c.try_into().unwrap());
        }
        let mut v = [0u64; 16];
        v[..8].copy_from_slice(h);
        v[8..].copy_from_slice(&IV);
        v[12] ^= bytes as u64;
        v[13] ^= (bytes >> 64) as u64;
        if last {
            v[14] = !v[14];
        }
        let mut g = |a: usize, b: usize, c: usize, d: usize, x: u64, y: u64| {
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
            v[d] = (v[d] ^ v[a]).rotate_right(32);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(24);
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
            v[d] = (v[d] ^ v[a]).rotate_right(16);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(63);
        };
        for round in 0..12 {
            let s = &SIGMA[round % 10];
            g(0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
        for i in 0..8 {
            h[i] ^= v[i] ^ v[i + 8];
        }
    }
    let mut h = IV;
    // The parameter block: a 32-byte digest, no key, fanout and depth 1.
    h[0] ^= 0x0101_0000 ^ 32;
    let mut done = 0u128;
    let mut rest = data;
    // Every block but the last is compressed as it comes; the last (an empty one for empty data) is padded and final.
    while rest.len() > 128 {
        done += 128;
        compress(&mut h, rest[..128].try_into().unwrap(), done, false);
        rest = &rest[128..];
    }
    let mut last = [0u8; 128];
    last[..rest.len()].copy_from_slice(rest);
    compress(&mut h, &last, done + rest.len() as u128, true);
    let mut out = [0u8; 32];
    for (c, w) in out.chunks_exact_mut(8).zip(h) {
        c.copy_from_slice(&w.to_le_bytes());
    }
    out
}
/// Whether `url` is where VRChat stores its pictures (not its API, whose requests are paced).
fn stored(url: &str) -> bool {
    ["https://files.vrchat.cloud/", "https://assets.vrchat.com/"].iter().any(|at| url.starts_with(at))
}
/// VRChat sent a picture's address on to a host this app does not ask: said by the host alone.
fn elsewhere(url: &str) {
    crate::log_info!("VRChat keeps a picture at a host that is not asked: {host}", host = Host::of(url)); // i18n: not shown (the log)
}
/// The host of an address, for the log: never its path, its query or a name before it.
#[derive(Debug, PartialEq, Eq)]
struct Host(String);
impl Host {
    fn of(url: &str) -> Host {
        let host = url.parse::<ureq::http::Uri>().ok().and_then(|u| u.host().map(str::to_ascii_lowercase));
        Host(host.filter(|h| h.len() <= 100 && h.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))).unwrap_or_else(|| "none".into())) // i18n: not shown (the log)
    }
}
impl std::fmt::Display for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl crate::app_log::Plain for Host {
    fn plain(&self) -> String {
        self.0.clone()
    }
}
fn image_url_allowed(url: &str) -> bool {
    let Ok(uri) = url.parse::<ureq::http::Uri>() else { return false };
    uri.scheme_str() == Some("https")
        && matches!(uri.host(), Some("api.vrchat.cloud" | "files.vrchat.cloud" | "assets.vrchat.com"))
        && uri.port_u16().is_none()
        && !uri.authority().is_some_and(|a| a.as_str().contains('@'))
}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn an_avatar_or_a_world_with_nulls_is_still_read() {
        let a: super::Avatar = serde_json::from_str(r#"{"id":"avtr_a","name":"A","thumbnailImageUrl":null,"imageUrl":"https://api.vrchat.cloud/x","authorId":null,"releaseStatus":null,"authorName":null,"description":null,"unityPackages":[{"platform":"android","assetVersion":null,"unityVersion":null}],"performance":null,"created_at":null,"updated_at":null,"version":null,"tags":null,"styles":null,"featured":null}"#).unwrap();
        assert_eq!((a.thumbnail_image_url.as_str(), a.image_url.as_str(), a.unity_packages.len()), ("", "https://api.vrchat.cloud/x", 1));
        let w: super::World = serde_json::from_str(r#"{"id":"wrld_a","name":"W","thumbnailImageUrl":null,"description":null,"tags":null,"instances":null}"#).unwrap();
        assert_eq!((w.name.as_str(), w.thumbnail_image_url.as_str()), ("W", ""));
    }

    #[test]
    fn vrchats_other_rows_and_the_accounts_playlists_are_asked_as_its_client_asks_them() {
        use crate::maps::{Row, WorldList};
        assert_eq!(world_list_path(&WorldList::Row(Row::Games), 0), "/worlds?tag=author_tag_game&sort=heat&order=descending&releaseStatus=public&n=25&offset=0");
        assert_eq!(world_list_path(&WorldList::Row(Row::CommunityLabs), 2), "/worlds?sort=labs&order=descending&releaseStatus=public&n=25&offset=48");
        assert_eq!(world_list_path(&WorldList::Row(Row::New), 0), "/worlds?sort=publication&order=descending&releaseStatus=public&n=25&offset=0");
        assert_eq!(world_list_path(&WorldList::FavoriteGroup("worlds2".into()), 1), "/worlds/favorites?tag=worlds2&n=25&offset=24");
        let body = br#"[{"id":"fvgrp_1","name":"worlds1","displayName":"Chill spots","type":"world"},{"name":"avatars1","displayName":"Mine","type":"avatar"},{"name":"worlds2","displayName":"","type":"world"},{"name":"../x","type":"world"}]"#;
        assert_eq!(parse_favorite_groups(body, "world").unwrap(), [("worlds1".to_string(), "Chill spots".to_string()), ("worlds2".to_string(), "worlds2".to_string())]);
    }

    #[test]
    fn only_the_strict_private_instance_of_its_owner_counts() {
        let me = "usr_a1c3e5f7-2b4d-4f6a-8c0e-1a2b3c4d5e6f";
        assert!(private_instance_of(&format!("11027~private({me})~region(eu)"), me));
        assert!(private_instance_of(&format!("11027~private({me})~region(eu)~nonce(ab-cd)"), me));
        for other in [
            "12345".to_string(),
            "12345~region(eu)".to_string(),
            format!("11027~private({me})~canRequestInvite~region(eu)"),
            format!("11027~friends({me})~region(eu)"),
            format!("11027~hidden({me})~region(eu)"),
            "11027~group(grp_1)~groupAccessType(public)~region(eu)".to_string(),
            "11027~private(usr_someone-else)~region(eu)".to_string(),
            format!("~private({me})"),
            format!("11027~private({me}"),
            format!("11027~private({me})~whatever(next)"),
            String::new(),
        ] {
            assert!(!private_instance_of(&other, me), "{other}");
        }
        assert!(!private_instance_of("11027~private()~region(eu)", ""), "no account, no owner");
    }
    #[test]
    fn a_made_instance_is_read_only_when_it_is_the_private_one_asked_for() {
        let (world, me) = ("wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b", "usr_1");
        let instance = "98765~private(usr_1)~region(eu)~nonce(x)";
        let read = |v: serde_json::Value| created_instance(&v, world, me);
        assert_eq!(read(serde_json::json!({ "instanceId": instance, "worldId": world })).as_deref(), Some(instance));
        assert_eq!(read(serde_json::json!({ "location": format!("{world}:{instance}") })).as_deref(), Some(instance));
        assert_eq!(read(serde_json::json!({ "location": format!("wrld_other:{instance}") })), None);
        assert_eq!(read(serde_json::json!({ "instanceId": instance, "worldId": "wrld_other" })), None);
        assert_eq!(read(serde_json::json!({ "instanceId": "98765~region(eu)" })), None, "VRChat made a public one");
        assert_eq!(read(serde_json::json!({})), None);
    }
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;
    struct Mock {
        answers: Mutex<VecDeque<Response>>,
        seen: Arc<Mutex<Vec<Request>>>,
    }
    impl Transport for Mock {
        fn send(&self, r: Request) -> Result<Response> {
            self.seen.lock().unwrap().push(r);
            Ok(self.answers.lock().unwrap().pop_front().expect("unexpected HTTP request"))
        }
    }
    pub(super) fn response(status: u16, body: &str, cookies: &[&str]) -> Response {
        Response { status, body: body.as_bytes().to_vec(), cookies: cookies.iter().map(|s| s.to_string()).collect(), retry_after: None, location: None }
    }
    fn mock(answers: Vec<Response>) -> (Client, Arc<Mutex<Vec<Request>>>) {
        let seen = Arc::new(Mutex::new(vec![]));
        let mut c = Client::new(Arc::new(Gate::for_duration(Duration::from_secs(3600))));
        c.transport = Arc::new(Mock { answers: Mutex::new(answers.into()), seen: seen.clone() });
        c.limiter = Default::default();
        c.store = None;
        c.recheck_delay = Duration::ZERO;
        c.user = Some(User { id: "usr_test".into(), display_name: "Tester".into(), ..Default::default() });
        c.cookies.auth = "mock-session".into();
        (c, seen)
    }
    /// A signed-in client over `answers`, unpaced, recording each request (the groups module's tests).
    pub(super) fn mock_signed_in(answers: Vec<Response>) -> (Client, Arc<Mutex<Vec<Request>>>) {
        let (c, seen) = mock(answers);
        c.limiter.lock().unwrap().unpaced = true;
        (c, seen)
    }
    pub(super) fn raw_response(status: u16, body: &str) -> Response {
        response(status, body, &[])
    }
    pub(super) fn raw_response_with_cookie(status: u16, body: &str, cookie: &str) -> Response {
        response(status, body, &[cookie])
    }
    /// A session VRChat ended: its 401, and the same to the look that confirms it.
    pub(crate) fn expired_session() -> Client {
        mock(vec![response(401, "", &[]), response(401, "", &[])]).0
    }
    fn chooser_instance(id: &str, access: &str) -> serde_json::Value {
        serde_json::json!({"worldId":"wrld_test", "instanceId":id, "accessType":access, "region":"eu", "n_users":3,
            "capacity":20,"full":false,"active":true,"ownerId":if access == "public" { serde_json::Value::Null } else if access.starts_with("group") { serde_json::json!("grp_test") } else { serde_json::json!("usr_test") }, "users":[{"isFriend":true},{"isFriend":false}]})
    }
    #[test]
    fn chooser_lists_exact_ids_kinds_and_world_details_without_a_capture() {
        let ids = ["123~region(eu)", "456~hidden(usr_test)~region(eu)~nonce(a)", "789~private(usr_test)~canRequestInvite~region(eu)~nonce(b)"];
        let body = serde_json::json!({"id":"wrld_test","name":"World","authorName":"Creator","description":"A place", "capacity":20,
            "tags":["author_tag_chill"],"visits":12,"favorites":7,"instances":ids.map(|id| serde_json::json!([id,3,{"en":1.0}]))});
        let mut answers = vec![json(body)];
        answers.extend(ids.iter().zip(["public","friendsPlus","invitePlus"]).map(|(id,a)| json(chooser_instance(id,a))));
        let (mut c, seen) = mock(answers);
        c.limiter.lock().unwrap().unpaced = true;
        let list = c.world_instances("wrld_test").unwrap();
        assert_eq!(list.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ids);
        assert_eq!(list.items[1].access, InstanceAccess::FriendsPlus);
        assert_eq!(list.items[2].access, InstanceAccess::InvitePlus);
        assert_eq!(list.items[0].friends, Some(1));
        assert!(list.items.iter().all(|i| i.can_join));
        let w = c.world("wrld_test").unwrap();
        assert_eq!((w.author_name.as_str(),w.description.as_str(),w.capacity,w.visits,w.favorites), ("Creator","A place",Some(20),Some(12),Some(7)));
        assert_eq!(seen.lock().unwrap().len(),4);
    }
    /// Batch 1233: how many people an instance has comes with what was read for something else; nothing else is known, and
    /// nothing is asked for it.
    #[test]
    fn people_come_with_a_world_or_an_instance_read_for_something_else() {
        let world = "wrld_people";
        assert_eq!(people_in(world, "1~region(eu)"), None);
        let (mut c, seen) = mock(vec![
            json(serde_json::json!({"id":world,"name":"World","instances":[["1~region(eu)",17,{}],["2",0,{}]]})),
            json(serde_json::json!({"id":"wrld_people:3","instanceId":"3","n_users":5,"active":true})),
        ]);
        c.world(world).unwrap();
        assert_eq!((people_in(world, "1~region(eu)"), people_in(world, "2"), people_in(world, "3")), (Some(17), Some(0), None));
        assert_eq!(c.instance_alive(world, "3"), Ok(Some(true)));
        assert_eq!(people_in(world, "3"), Some(5));
        assert_eq!(seen.lock().unwrap().len(), 2);
    }
    #[test]
    fn chooser_empty_hidden_expired_errors_and_no_session() {
        let (mut c, _) = mock(vec![json(serde_json::json!({"instances":[]}))]);
        assert!(c.world_instances("wrld_test").unwrap().items.is_empty());
        for status in [401,500,429] {
            let (mut c, _) = mock(vec![response(status,"",&[]),response(status,"",&[])]);
            let error = c.world_instances("wrld_test").unwrap_err();
            assert!(match status {401=>error==Error::Unauthorized,500=>error==Error::Unavailable,_=>matches!(error,Error::RateLimited(_))});
        }
        let (mut c, seen) = mock(vec![]);
        c.user = None;
        assert_eq!(c.world_instances("wrld_test"),Err(Error::Unauthorized));
        assert!(seen.lock().unwrap().is_empty());
        let (mut c, _) = mock(vec![json(serde_json::json!({"instances":[["1",0,{}],["2",0,{}]]})),response(403,"",&[]),json(serde_json::Value::Null)]);
        c.limiter.lock().unwrap().unpaced=true;
        let list=c.world_instances("wrld_test").unwrap();
        assert_eq!(list.unavailable,2);
        assert!(list.items.is_empty());
    }
    #[test]
    fn chooser_creation_bodies_and_exact_selected_invite() {
        for (access,kind,label,requestable) in [(CreateAccess::Public,"public","public",false),
            (CreateAccess::FriendsPlus,"hidden","friendsPlus",false),(CreateAccess::Friends,"friends","friends",false),
            (CreateAccess::InvitePlus,"private","invitePlus",true),(CreateAccess::Invite,"private","invite",false)] {
            let id = if access == CreateAccess::Public { "123~region(eu)".to_string() } else { format!("123~{kind}(usr_test){}~region(eu)~nonce(opaque)", if requestable { "~canRequestInvite" } else { "" }) };
            let (mut c,seen)=mock(vec![json(chooser_instance(&id,label)),response(200,"{}",&[])]);
            let created=c.create_instance("wrld_test",access,InstanceRegion::Eu).unwrap();
            c.invite_self("wrld_test",&created.id).unwrap();
            let calls=seen.lock().unwrap();
            let body:serde_json::Value=serde_json::from_str(calls[0].body.as_ref().unwrap()).unwrap();
            let mut expected=serde_json::json!({"worldId":"wrld_test","type":kind,"region":"eu","canRequestInvite":requestable});
            if access!=CreateAccess::Public {expected["ownerId"]="usr_test".into();}
            assert_eq!(body,expected);
            assert!(calls[1].url.ends_with(&format!("/invite/myself/to/wrld_test:{}",path_segment(&id))));
        }
    }
    /// The shape of VRChat's answer to POST /instances (a Friends+ instance in Europe, 2026-11-15; ids and names made up, the fields
    /// the client reads): a new instance says `active: false` and carries no `closedAt`. It must come out joinable, or the
    /// invite or trip to it is refused as "no longer on the list" (Enzo's L-invite-error).
    #[test]
    fn a_new_instance_as_vrchat_answers_its_making_is_joinable() {
        let world = "wrld_5a3b0020-1a2b-4c3d-8e4f-0a1b2c3d4833";
        let id = "40001~hidden(usr_test)~region(eu)";
        let answer = serde_json::json!({"accessType":"friendsPlus","active":false,"canRequestInvite":false,"capacity":80,
            "full":false,"hidden":"usr_test","instanceId":id,"location":format!("{world}:{id}"),"n_users":0,"name":"40001",
            "nonce":"0f1e2d3c-4b5a-4697-8879-6a5b4c3d2e1f","ownerId":"usr_test","permanent":true,"queueEnabled":false,
            "recommendedCapacity":40,"region":"eu","type":"hidden","userCount":0,"users":[],"worldId":world});
        let (mut c, _) = mock(vec![json(answer)]);
        let made = c.create_instance(world, CreateAccess::FriendsPlus, InstanceRegion::Eu).unwrap();
        assert_eq!(made.id, id);
        assert!(made.can_join && !made.closed && !made.full, "{made:?}");
    }
    /// Batch 1202: the short name of an instance that is not public, for the link into a running VRChat, read as VRCX reads it
    /// (`GET /instances/{world}:{instance}/shortName`): `shortName`, else `secureName`; nothing outside VRChat's own shape.
    #[test]
    fn an_instance_s_short_name_is_read_for_its_link() {
        let world = "wrld_5a3b0020-1a2b-4c3d-8e4f-0a1b2c3d4833";
        let id = "40002~hidden(usr_test)~region(eu)";
        for (answer, expected) in [
            (serde_json::json!({"secureName":"a1b2c3d4","shortName":"e5f6g7h8"}), Some("e5f6g7h8")),
            (serde_json::json!({"secureName":"a1b2c3d4","shortName":null}), Some("a1b2c3d4")),
            (serde_json::json!({"secureName":"a1b2&id=wrld_x","shortName":"a b"}), None),
            (serde_json::json!({}), None),
        ] {
            let (mut c, seen) = mock(vec![json(answer)]);
            assert_eq!(c.instance_short_name(world, id).unwrap().as_deref(), expected);
            let calls = seen.lock().unwrap();
            assert_eq!(calls.len(), 1);
            assert!(calls[0].url.ends_with(&format!("/instances/{world}:{}/shortName", path_segment(id))), "{}", calls[0].url);
            assert!(calls[0].body.is_none(), "a read: nothing is sent");
        }
    }
    #[test]
    fn chooser_full_closed_and_unknown_are_not_joinable() {
        for (field,value) in [("full",serde_json::json!(true)),("hardClose",serde_json::json!(true)),("closedAt",serde_json::json!("2026-01-01T00:00:00Z")),("hasCapacityForYou",serde_json::json!(false)),("accessType",serde_json::json!("new-kind"))] {
            let mut v=chooser_instance("1","friendsPlus"); v[field]=value;
            assert!(!instance_details(&v,"wrld_test",Some("1")).unwrap().can_join, "{field}");
        }
        // Nobody in it yet: VRChat says `active: false` and opens it when someone arrives.
        let mut v=chooser_instance("1","friendsPlus"); v["active"]=false.into(); v["n_users"]=0.into();
        let i=instance_details(&v,"wrld_test",Some("1")).unwrap();
        assert!(i.can_join && !i.closed, "an instance nobody entered yet is not closed");
        assert!(instance_details(&chooser_instance("2","public"),"wrld_test",Some("1")).is_err());
        assert!(instance_details(&chooser_instance("1","public"),"wrld_other",Some("1")).is_err());
    }
    #[test]
    fn chooser_scope_change_during_mocked_http_discards_the_answer() {
        struct ChangeScope { current: Arc<AtomicBool>, calls: Arc<std::sync::atomic::AtomicUsize> }
        impl Transport for ChangeScope {
            fn send(&self, _: Request) -> Result<Response> {
                self.calls.fetch_add(1, Ordering::Relaxed);
                self.current.store(false, Ordering::Release);
                Ok(json(serde_json::json!({"instances":[]})))
            }
        }
        let (mut c,_) = mock(vec![]);
        let current=Arc::new(AtomicBool::new(true));
        let calls=Arc::new(std::sync::atomic::AtomicUsize::new(0));
        c.transport=Arc::new(ChangeScope {current:current.clone(),calls:calls.clone()});
        let source=crate::vrchat_source::Source::new(Some(Arc::new(ClientLock::new(c))),None,None);
        assert_eq!(source.personal("usr_test",|| current.load(Ordering::Acquire),|c| c.world_instances("wrld_test")),Err(Error::Disabled));
        assert_eq!(calls.load(Ordering::Relaxed),1);
        assert_eq!(source.personal("usr_test",|| false,|c| c.world_instances("wrld_test")),Err(Error::Disabled));
        assert_eq!(calls.load(Ordering::Relaxed),1,"stale work never reaches HTTP");
        assert_eq!(source.personal("usr_other",|| true,|c| c.world_instances("wrld_test")),Err(Error::Unauthorized));
    }
    /// Batch 1211: a personal request with a time limit says it could not be sent when another holder keeps the client
    /// past that limit, instead of waiting for it with no end (the window gave up after two minutes, saying nothing true);
    /// once the client is free it goes as before.
    #[test]
    fn a_personal_request_gives_up_at_its_deadline_behind_another_holder() {
        let (c, seen) = mock(vec![json(serde_json::json!({"instances":[]}))]);
        let lock = Arc::new(ClientLock::new(c));
        let source = crate::vrchat_source::Source::new(Some(lock.clone()), None, None);
        let held = lock.locked();
        let started = Instant::now();
        let answer = std::thread::scope(|s| {
            s.spawn(|| source.personal_until("usr_test", || true, Instant::now() + Duration::from_millis(300), |c| c.world_instances("wrld_test"))).join().unwrap()
        });
        assert_eq!(answer.map(|_| ()), Err(Error::DeadlineExceeded));
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        assert!(seen.lock().unwrap().is_empty(), "nothing was sent");
        drop(held);
        assert!(source.personal_until("usr_test", || true, Instant::now() + Duration::from_secs(30), |c| c.world_instances("wrld_test")).is_ok());
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
    /// Astra 1214 SOC-04: a request already on the wire is given up at its asker's deadline (a server that takes the
    /// connection and never answers, or stops halfway through the body), not at the agent's own 30 s, and says "deadline".
    #[test]
    fn a_request_on_the_wire_is_given_up_at_its_deadline() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for (i, stream) in listener.incoming().enumerate() {
                let Ok(mut stream) = stream else { return };
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                // The first never answers; the second sends its head and half of its body.
                if i == 1 {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{\"a\":");
                }
                held.push(stream);
            }
        });
        let agent = ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).timeout_global(Some(Duration::from_secs(30))).build().new_agent();
        let http = Http(agent);
        for phase in ["headers", "body"] {
            let started = Instant::now();
            let r = Request { method: "GET", url: format!("http://{at}/x"), cookie: String::new(), basic: None, body: None, upload: None, handoff: None, form: None, deadline: Some(Instant::now() + Duration::from_millis(400)) };
            let (response, times) = timed_read(|| http.send(r));
            assert_eq!(response.map(|_| ()), Err(Error::DeadlineExceeded));
            assert_eq!(times.body.is_zero(), phase == "headers", "{times:?}");
            assert!(times.request > Duration::ZERO);
            assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        }
        // Past its deadline already: nothing is opened.
        let r = Request { method: "GET", url: format!("http://{at}/x"), cookie: String::new(), basic: None, body: None, upload: None, handoff: None, form: None, deadline: Some(Instant::now()) };
        assert_eq!(http.send(r).map(|_| ()), Err(Error::DeadlineExceeded));
    }


    #[test]
    fn review_all_access_kinds_preserve_coherent_opaque_ids() {
        for (fragment,label) in [("","public"),("~hidden(usr_test)","friendsPlus"),("~friends(usr_test)","friends"),("~private(usr_test)~canRequestInvite","invitePlus"),("~private(usr_test)","invite"),("~group(grp_test)~groupAccessType(public)","groupPublic"),("~group(grp_test)~groupAccessType(plus)","groupPlus"),("~group(grp_test)~groupAccessType(members)","group")] {
            let id=format!("123{fragment}~region(eu){}",if fragment.is_empty(){""}else{"~nonce(opaque)"});
            let (mut c,calls)=mock(vec![json(chooser_instance(&id,label))]);
            let row=c.world_instance("wrld_test",&id).unwrap().unwrap();
            assert_eq!(row.id,id);assert!(row.can_join);assert_ne!(row.access,InstanceAccess::Unknown);
            assert!(calls.lock().unwrap()[0].url.ends_with(&path_segment(&id)));
        }
    }
    #[test]
    fn review_future_closure_embedded_capacity_and_unknown_region() {
        let mut v=chooser_instance("1~region(moon)","public");
        v["closedAt"]="2099-01-01T00:00:00Z".into();v["region"]="moon".into();v.as_object_mut().unwrap().remove("capacity");v["world"]=serde_json::json!({"capacity":25});
        let i=instance_details(&v,"wrld_test",None).unwrap();assert!(!i.closed);assert_eq!(i.capacity,Some(25));assert_eq!(i.region,"moon");
    }
    #[test]
    fn review_revocation_during_pacing_prevents_create_and_invite_dispatch() {
        for invite in [false,true] {
            let (mut c,calls)=mock(vec![response(200,"{}",&[])]);
            let gate=c.allowed.clone();
            let operation=c.operation(Instant::now()+Duration::from_secs(60));
            c.limiter.lock().unwrap().next.insert(if invite {"invites"} else {"instances"},Instant::now()+Duration::from_millis(200));
            let pause = Arc::new(std::sync::Barrier::new(2));
            c.pacing_pause = Some(pause.clone());
            let worker=std::thread::spawn(move || c.with_operation(operation,|c| if invite {c.invite_self("wrld_test","123~region(eu)")} else {c.create_instance("wrld_test",CreateAccess::Public,InstanceRegion::Eu).map(drop)}));
            pause.wait();
            gate.cancel_operations();
            pause.wait();
            assert_eq!(worker.join().unwrap(),Err(Error::Disabled));
            assert!(calls.lock().unwrap().is_empty());
        }
    }
    #[test]
    fn world_lists_are_asked_a_page_at_a_time_and_kept() {
        use crate::maps::WorldList;
        assert_eq!(
            world_list_path(&WorldList::Search("  black cat & co ".into()), 1),
            "/worlds?search=black%20cat%20%26%20co&sort=relevance&releaseStatus=public&n=25&offset=24"
        );
        assert_eq!(world_list_path(&WorldList::Popular, 0), "/worlds?sort=popularity&order=descending&releaseStatus=public&n=25&offset=0");
        assert_eq!(world_list_path(&WorldList::Active, 2), "/worlds/active?n=25&offset=48");
        assert_eq!(world_list_path(&WorldList::Trending, 0), "/worlds?sort=heat&order=descending&releaseStatus=public&n=25&offset=0");
        assert_eq!(
            world_list_path(&WorldList::Spotlight(crate::maps::Spotlight::CrossPlatform), 1),
            "/worlds?tag=admin_spotlight_xplat&sort=updated&order=descending&releaseStatus=public&n=25&offset=24"
        );
        assert_eq!(world_list_path(&WorldList::Favorites, 999), "/worlds/favorites?n=25&offset=480", "paging stops at 20 pages");
        let long = "x".repeat(300);
        assert!(world_list_path(&WorldList::Search(long), 0).contains(&format!("search={}&", "x".repeat(100))));
        let id = |i: usize| format!("wrld_{:08x}-0000-4000-8000-000000000000", i);
        let page: Vec<serde_json::Value> = (0..25)
            .map(|i| {
                serde_json::json!({"id": id(i), "name": format!("World {i}"), "authorName": "Mei", "capacity": 32, "occupants": 4,
                "favorites": 120, "visits": 9988, "thumbnailImageUrl": "https://api.vrchat.cloud/api/1/image/file_a/1/256",
                "imageUrl": "http://insecure/x", "tags": ["author_tag_chill", "system_approved"]})
            })
            .chain([serde_json::json!({"id": "not a world", "name": "skip"})])
            .collect();
        let (mut c, seen) = unpaced(vec![response(200, &serde_json::to_string(&page).unwrap(), &[]), response(200, "[]", &[])]);
        let (worlds, more) = c.find_worlds(&WorldList::Search("cat".into()), 0).unwrap();
        assert!(more, "25 asked, 25 worlds: another page follows");
        assert_eq!(worlds.len(), 24);
        let w = &worlds[0];
        assert_eq!((w.world.world_id.as_str(), w.world.name.as_str(), w.world.author_name.as_deref()), (id(0).as_str(), "World 0", Some("Mei")));
        assert_eq!((w.world.capacity, w.occupants, w.world.favorites, w.world.visits), (Some(32), Some(4), Some(120), Some(9988)));
        assert_eq!(w.world.image_url, None, "plain http is not shown");
        assert_eq!(w.world.tags, ["author_tag_chill", "system_approved"]);
        // Asked again: kept, nothing sent; another page is another request.
        assert_eq!(c.find_worlds(&WorldList::Search("cat".into()), 0).unwrap().0.len(), 24);
        assert_eq!(c.find_worlds(&WorldList::Search("cat".into()), 1).unwrap(), (vec![], false));
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|r| r.method == "GET" && r.cookie.contains("mock-session")));
        assert!(calls[1].url.ends_with("offset=24"));
        drop(calls);
        // Signing out forgets them.
        assert_eq!(c.forget(), Removed::All);
        assert_eq!(c.find_worlds(&WorldList::Popular, 0), Err(Error::Unauthorized));
    }
    #[test]
    fn selecting_avatar_uses_authenticated_put() {
        let (mut c, seen) = mock(vec![response(200, "{}", &[])]);
        c.select_avatar("avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd").unwrap();
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].method, "PUT");
        assert!(calls[0].url.ends_with("/avatars/avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd/select"));
        assert!(calls[0].cookie.contains("mock-session"));
    }
    /// Batch 1216 [14]: with the game closed, the account's avatar is read (what Undo goes back to) and chosen, VRChat's
    /// answer saying which it wears after; only an avatar's id is ever sent.
    #[test]
    fn an_avatar_is_chosen_for_the_next_start_and_what_was_worn_is_read() {
        let (mut c, seen) = mock(vec![
            response(200, r#"{"id":"usr_test","displayName":"Tester","currentAvatar":"avtr_00000000-0000-4000-8000-000000000001"}"#, &[]),
            response(200, r#"{"id":"usr_test","displayName":"Tester","currentAvatar":"avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd"}"#, &[]),
        ]);
        assert_eq!(c.worn_avatar().unwrap(), "avtr_00000000-0000-4000-8000-000000000001");
        assert_eq!(c.choose_avatar("avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd").unwrap(), "avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd");
        assert_eq!(c.choose_avatar("avtr_../x"), Err(Error::InvalidResponse));
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[0].method, calls[0].url.as_str()), ("GET", format!("{BASE}/auth/user").as_str()));
        assert_eq!((calls[1].method, calls[1].url.as_str()), ("PUT", format!("{BASE}/avatars/avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd/select").as_str()));
    }
    #[test]
    fn selecting_avatar_refuses_missing_or_mismatched_playing_account() {
        for playing in [None, Some("usr_other")] {
            let (c, seen) = mock(vec![response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &[])]);
            let source = crate::vrchat_source::Source::new(Some(Arc::new(ClientLock::new(c))),None,playing.map(str::to_owned));
            assert!(source.select_avatar("avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd").is_err());
            assert!(seen.lock().unwrap().iter().all(|r| r.method == "GET" && r.url.ends_with("/auth/user")), "identity lookup is allowed; selection is not");
        }
    }
    /// DCT-1: an avatar is put on only if what allowed it still does when the request is about to leave, after who is signed in was
    /// asked and its turn came.
    #[test]
    fn an_avatar_is_selected_only_while_it_is_still_allowed() {
        for allowed in [true, false] {
            let (c, seen) = mock(vec![response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &[]), response(200, "{}", &[])]);
            let source = crate::vrchat_source::Source::new(Some(Arc::new(ClientLock::new(c))), None, Some("usr_test".into()));
            let asked = seen.clone();
            let selected = source.select_avatar_while("avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd", || {
                assert_eq!(asked.lock().unwrap().len(), 1, "asked last");
                allowed
            });
            assert_eq!((selected.is_ok(), seen.lock().unwrap().iter().any(|r| r.method == "PUT")), (allowed, allowed));
        }
    }
    #[test]
    fn source_routes_avatar_image_and_instance_through_the_personal_session() {
        let (c, seen) = mock(vec![
            response(200, r#"{"id":"avtr_a","name":"Avatar","thumbnailImageUrl":"https://api.vrchat.cloud/image"}"#, &[]),
            response(200, "pixels", &[]),
            response(200, r#"{"active":true}"#, &[]),
        ]);
        let source = crate::vrchat_source::Source::new(Some(Arc::new(ClientLock::new(c))), None, None);
        assert!(source.direct_available());
        let avatar = source.avatar("avtr_a").unwrap().unwrap();
        assert_eq!(source.image(&avatar.thumbnail_image_url).unwrap(), b"pixels");
        assert_eq!(source.instance_alive("wrld_a", "123").unwrap(), Some(true));
        assert_eq!(source.instance_alive("wrld_a", "123").unwrap(), Some(true));
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 3);
        assert!(calls.iter().all(|r| r.cookie.contains("mock-session") && r.basic.is_none()));
    }
    #[test]
    fn basic_encodes_special_characters_before_base64() {
        assert_eq!(
            String::from_utf8(STANDARD.decode(basic_header("a:b +é", "p:@/%").strip_prefix("Basic ").unwrap()).unwrap()).unwrap(),
            "a%3Ab%20%2B%C3%A9:p%3A%40%2F%25"
        );
    }
    #[test]
    fn parses_each_two_factor_method() {
        for (wire, method) in [("totp", TwoFactor::Totp), ("otp", TwoFactor::Recovery), ("emailOtp", TwoFactor::Email)] {
            assert_eq!(parse_login(format!(r#"{{"requiresTwoFactorAuth":["{wire}"]}}"#).as_bytes()).unwrap(), Login::TwoFactor(vec![method]));
        }
        assert!(parse_login(br#"{"requiresTwoFactorAuth":["unknown"]}"#).is_err());
    }
    #[test]
    fn extracts_only_session_cookies_and_serializes() {
        let mut c = Cookies::default();
        c.absorb(&["auth=a=b; Path=/; HttpOnly".into(), "twoFactorAuth=second; Secure".into(), "other=ignored".into(), "auth=bad\r\nCookie: stolen".into()]);
        let c: Cookies = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
        assert_eq!(c.header(), "auth=a=b; twoFactorAuth=second");
    }
    #[test]
    fn limiter_separates_families_and_honors_backoff() {
        let now = Instant::now();
        let mut l = Limiter::default();
        l.used("auth", now);
        assert_eq!(l.wait("auth", now), Duration::from_secs(1));
        assert_eq!(l.wait("avatars", now), Duration::ZERO);
        l.blocked = Some(now + Duration::from_secs(120));
        assert_eq!(l.wait("avatars", now), Duration::from_secs(120));
        assert_eq!(retry_after(Some("73")), Duration::from_secs(73));
        assert_eq!(retry_after(Some("Wed, 21 Oct 2015 07:28:00 GMT")), Duration::from_secs(1));
    }
    #[test]
    fn gate_prevents_network_and_cached_data() {
        let (mut c, seen) = mock(vec![]);
        c.caches.locked().avatars.insert("avtr_a".into(), (Instant::now(), Avatar::default()));
        c.caches.locked().friends = Some((Instant::now(), vec![User::default()]));
        c.allowed.revoke();
        assert_eq!(c.sign_in("u", "p"), Err(Error::Disabled));
        assert_eq!(c.avatar("avtr_a"), Err(Error::Disabled));
        assert_eq!(Client::friends(&mut c), Err(Error::Disabled));
        assert!(c.restore() == Err(Error::Disabled));
        assert!(seen.lock().unwrap().is_empty());
    }
    #[test]
    fn a_poisoned_vrchat_client_revokes_the_half_changed_session() {
        let (client, sent) = mock(vec![]);
        let gate = client.allowed.clone();
        let client = ClientLock::new(client);
        std::thread::scope(|s| {
            let panic = s.spawn(|| {
                let mut held = client.locked();
                held.cookies.auth = "fixture-mismatched-cookie".into();
                panic!("the sign-in transaction was interrupted");
            });
            assert!(panic.join().is_err());
        });
        let recovered = client.locked();
        assert!(client.was_recovered());
        assert!(!recovered.holds_session());
        assert!(!gate.allowed());
        assert_eq!(recovered.authenticated(), Err(Error::Disabled));
        assert!(sent.lock().unwrap().is_empty());
    }

    #[test]
    fn full_two_factor_flow_reuses_cookies_without_repeating_password() {
        for method in [TwoFactor::Totp, TwoFactor::Email, TwoFactor::Recovery] {
            let (mut c, seen) = unpaced(vec![
                response(
                    200,
                    &format!(
                        r#"{{"requiresTwoFactorAuth":["{}"]}}"#,
                        match method {
                            TwoFactor::Totp => "totp",
                            TwoFactor::Email => "emailOtp",
                            TwoFactor::Recovery => "otp",
                        }
                    ),
                    &["auth=session; HttpOnly"],
                ),
                response(200, r#"{"verified":true}"#, &["twoFactorAuth=factor; HttpOnly"]),
                response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &[]),
            ]);
            assert!(matches!(c.sign_in("user", "pass"), Ok(Login::TwoFactor(_))));
            assert!(matches!(c.verify(method, "123456"), Ok(Login::SignedIn(_))));
            let seen = seen.lock().unwrap();
            assert!(seen[0].basic.is_some());
            assert!(seen[1].basic.is_none() && seen[2].basic.is_none());
            assert_eq!(seen[1].cookie, "auth=session");
            assert_eq!(seen[2].cookie, "auth=session; twoFactorAuth=factor");
            assert!(seen[1].url.ends_with(&format!("/{}/verify", method.path())));
        }
    }
    /// b1203 (the sign-in open to every member): the answers only other people's accounts give, recorded. An account without
    /// two-factor signs in at once; one offering two methods lists both; a wrong code, a wrong password, VRChat's rate limit
    /// and a refused account (403: locked or suspended) each end as their own error, nothing saved, nothing else sent.
    #[test]
    fn sign_in_answers_other_accounts_give() {
        let (mut c, seen) = unpaced(vec![response(200, signed_in_body(), &["auth=session; HttpOnly"])]);
        assert!(matches!(c.sign_in("user", "pass"), Ok(Login::SignedIn(u)) if u.id == "usr_test"), "no two-factor: signed in at once");
        assert_eq!(seen.lock().unwrap().len(), 1);

        let (mut c, _) = unpaced(vec![response(200, r#"{"requiresTwoFactorAuth":["totp","otp"]}"#, &["auth=session; HttpOnly"])]);
        assert_eq!(c.sign_in("user", "pass"), Ok(Login::TwoFactor(vec![TwoFactor::Totp, TwoFactor::Recovery])), "an authenticator and its recovery codes");
        assert_eq!(c.verify(TwoFactor::Email, "123456"), Err(Error::InvalidResponse), "a method VRChat did not offer is never sent");

        let (mut c, seen) = unpaced(vec![
            response(200, r#"{"requiresTwoFactorAuth":["emailOtp"]}"#, &["auth=session; HttpOnly"]),
            response(200, r#"{"verified":false}"#, &[]),
            response(400, r#"{"error":{"message":"Invalid 2FA code","status_code":400}}"#, &[]),
        ]);
        assert!(matches!(c.sign_in("user", "pass"), Ok(Login::TwoFactor(_))));
        assert_eq!(c.verify(TwoFactor::Email, "000000"), Err(Error::WrongCode), "a code VRChat says is not verified");
        assert_eq!(c.verify(TwoFactor::Email, "000000"), Err(Error::WrongCode), "a code VRChat answers 400 to");
        assert_eq!(seen.lock().unwrap().len(), 3, "the password went once");

        let (mut c, _) = unpaced(vec![response(401, r#"{"error":{"message":"Invalid Username/Email or Password","status_code":401}}"#, &[])]);
        assert_eq!(c.sign_in("user", "wrong"), Err(Error::Unauthorized), "the window words it as a password not accepted");
        assert!(!c.holds_session());

        let (mut c, _) = unpaced(vec![response(429, r#"{"error":{"message":"Too many requests","status_code":429}}"#, &[])]);
        assert!(matches!(c.sign_in("user", "pass"), Err(Error::RateLimited(_))));

        // To fix before a public release: VRChat's own words for a refused account are not shown; the person reads that
        // VRChat "does not show this item" (LINK.md, VRChat sign-in for everyone).
        let (mut c, _) = unpaced(vec![response(403, r#"{"error":{"message":"Account suspended","status_code":403}}"#, &[])]);
        assert_eq!(c.sign_in("user", "pass"), Err(Error::NotFound));
        assert!(!c.holds_session());
    }

    #[test]
    fn a_damaged_session_file_is_not_read_whole() {
        let dir = std::env::temp_dir().join(format!("orbiters-session-size-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vrchat-session.bin");
        std::fs::write(&path, vec![7u8; 3 * SESSION_MAX]).unwrap();
        assert_eq!(read_at_most(&path, SESSION_MAX).unwrap().len(), SESSION_MAX + 1);
        let (mut c, _) = mock(vec![]);
        c.store = Some(path.clone());
        assert_eq!(c.restore(), Err(Error::Storage));
        std::fs::write(&path, b"small").unwrap();
        assert_eq!(read_at_most(&path, SESSION_MAX).unwrap(), b"small");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_saved_two_factor_cookie_that_no_longer_counts_does_not_swallow_the_code() {
        let (mut c, seen) = unpaced(vec![
            response(200, r#"{"requiresTwoFactorAuth":["totp"]}"#, &[]),
            response(200, r#"{"verified":true}"#, &["twoFactorAuth=fresh; HttpOnly"]),
            response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &[]),
        ]);
        // A session restored from disk: both cookies, nobody signed in yet.
        c.user = None;
        c.cookies.two_factor_auth = "lapsed".into();
        assert!(matches!(c.resume(), Ok(Some(Login::TwoFactor(_)))));
        assert!(matches!(c.verify(TwoFactor::Totp, "123456"), Ok(Login::SignedIn(_))));
        let seen = seen.lock().unwrap();
        assert!(seen[1].url.ends_with("/totp/verify"), "the code is sent: {}", seen[1].url);
        assert_eq!(seen[2].cookie, "auth=mock-session; twoFactorAuth=fresh");
    }
    #[test]
    fn a_recovery_code_is_sent_once_when_the_lookup_after_it_fails() {
        let (mut c, seen) = unpaced(vec![
            response(200, r#"{"requiresTwoFactorAuth":["otp"]}"#, &["auth=session; HttpOnly"]),
            response(200, r#"{"verified":true}"#, &["twoFactorAuth=factor; HttpOnly"]),
            response(503, "", &[]),
            response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &[]),
        ]);
        assert!(matches!(c.sign_in("user", "pass"), Ok(Login::TwoFactor(_))));
        assert_eq!(c.verify(TwoFactor::Recovery, "abcd-1234"), Err(Error::Unavailable));
        assert!(matches!(c.verify(TwoFactor::Recovery, "abcd-1234"), Ok(Login::SignedIn(_))));
        let urls: Vec<String> = seen.lock().unwrap().iter().map(|r| r.url.clone()).collect();
        assert_eq!(urls.iter().filter(|u| u.ends_with("/verify")).count(), 1, "{urls:?}");
        assert!(urls[3].ends_with("/auth/user"));
    }
    #[test]
    fn expired_session_and_rate_limit_are_actionable() {
        let (mut c, _) = unpaced(vec![response(401, "", &[]), response(401, "", &[])]);
        assert_eq!(c.current_user(), Err(Error::Unauthorized));
        let mut r = response(429, "", &[]);
        r.retry_after = Some("20".into());
        let (mut c, seen) = unpaced(vec![r]);
        assert!(matches!(c.current_user(), Err(Error::RateLimited(_))));
        assert!(matches!(c.current_user(), Err(Error::RateLimited(_))));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
    #[test]
    fn avatars_are_cached_and_untrusted_images_never_get_cookies() {
        let (mut c, seen) = mock(vec![response(200, r#"{"id":"avtr_a","name":"A"}"#, &[])]);
        c.avatar("avtr_a").unwrap();
        c.avatar("avtr_a").unwrap();
        assert_eq!(seen.lock().unwrap().len(), 1);
        for u in ["https://api.orbiters.cc/image", "https://api.vrchat.cloud.evil/a", "https://evil@api.vrchat.cloud/a", "http://api.vrchat.cloud/a"] {
            assert_eq!(c.image(u), Err(Error::UnsafeUrl));
        }
    }
    #[test]
    fn transport_has_no_orbiters_api_or_credential_path() {
        let source = crate::source::production(include_str!("vrchat_api.rs"));
        assert!(!source.contains("account::") && !source.contains("crate::account") && !source.contains("Bearer "));
    }
    #[test]
    fn expired_grants_and_revoked_in_flight_requests_stay_disabled() {
        let (mut c, seen) = mock(vec![]);
        c.allowed = Arc::new(Gate::for_duration(Duration::ZERO));
        assert_eq!(c.current_user(), Err(Error::Disabled));
        assert!(seen.lock().unwrap().is_empty());
        struct Revoke(Arc<Gate>);
        impl Transport for Revoke {
            fn send(&self, _: Request) -> Result<Response> {
                self.0.revoke();
                Ok(response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &["auth=must-not-be-kept"]))
            }
        }
        c.allowed = Arc::new(Gate::for_duration(Duration::from_secs(3600)));
        c.transport = Arc::new(Revoke(c.allowed.clone()));
        assert_eq!(c.sign_in("user", "password"), Err(Error::Disabled));
        assert!(c.cookies.auth.is_empty());
        assert!(!c.signed_in());
    }
    #[test]
    fn an_expired_second_factor_session_returns_to_signed_out() {
        let (mut c, _) = unpaced(vec![response(200, r#"{"requiresTwoFactorAuth":["totp"]}"#, &["auth=session"]), response(401, "", &[])]);
        c.sign_in("test", "test").unwrap();
        assert_eq!(c.verify(TwoFactor::Totp, "123456"), Err(Error::Unauthorized));
        assert!(c.cookies.auth.is_empty() && c.pending_methods.is_empty() && !c.signed_in());
    }
    /// Stream V: "Use my VRCX sign-in" takes VRCX's two cookies, checks them with one `GET /auth/user`, and signs out here
    /// without telling VRChat (that would end VRCX's own session).
    #[test]
    fn a_borrowed_sign_in_is_checked_once_and_never_signed_out_at_vrchat() {
        let (mut c, seen) = mock(vec![response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &[])]);
        assert!(matches!(c.adopt(Borrowed::of("authcookie_x", "2fa_y")), Ok(Login::SignedIn(_))));
        assert!(c.signed_in() && c.borrowed());
        {
            let sent = seen.lock().unwrap();
            assert_eq!(sent.len(), 1);
            assert_eq!((sent[0].method, sent[0].url.trim_start_matches(BASE)), ("GET", "/auth/user"));
            assert_eq!(sent[0].cookie, "auth=authcookie_x; twoFactorAuth=2fa_y");
        }
        let out = c.sign_out().unwrap();
        assert!(matches!(out.told, Told::Nothing), "VRChat is not told: VRCX stays signed in");
        assert_eq!(seen.lock().unwrap().len(), 1, "no PUT /logout");
        assert!(!c.signed_in());
    }
    /// Sync 1130 S: a session given by another of the member's devices is checked with one look, taken only when it is the
    /// account expected, kept as shared; the giver's side is marked shared too, and its session leaves only as bytes.
    #[test]
    fn a_session_from_another_device_is_taken_only_for_the_account_expected() {
        let me = r#"{"id":"usr_test","displayName":"Tester"}"#;
        // The giver: one look that VRChat confirms, then the session as bytes; from then on it is shared.
        let (mut giver, seen) = mock(vec![response(200, me, &[])]);
        giver.cookies.two_factor_auth = "tfa".into();
        let (handed, user) = giver.hand_out(true).unwrap();
        assert_eq!(user.id, "usr_test");
        assert!(giver.shared() && seen.lock().unwrap().len() == 1);
        assert_eq!(format!("{handed:?}"), "Handed(hidden)");
        let bytes = handed.to_bytes();
        let back = Handed::from_bytes(&bytes).unwrap();
        // The asker: signed out; takes it for the account it last had.
        let (mut asker, seen) = mock(vec![response(200, me, &[])]);
        asker.cookies = Cookies::default();
        asker.user = None;
        *asker.allowed.owner.lock().unwrap() = Some("member-a".into());
        let v = asker.version;
        assert!(matches!(asker.adopt_handed(back, Some("usr_test"), v, &|f: &mut dyn FnMut() -> bool| f()), Ok(Login::SignedIn(_))));
        assert_eq!(asker.cookies.owner.as_deref(), Some("member-a"), "kept for that Orbiters member");
        assert_ne!(asker.version, v, "a new version");
        assert!(asker.signed_in() && asker.shared() && !asker.borrowed());
        assert_eq!(seen.lock().unwrap()[0].cookie, "auth=mock-session; twoFactorAuth=tfa");
        assert_eq!(asker.origin, "device");
        // Another account than the one shown here: not taken, nothing saved, the session before stays.
        let (mut other, _) = mock(vec![response(200, r#"{"id":"usr_other","displayName":"Other"}"#, &[])]);
        *other.allowed.owner.lock().unwrap() = Some("member-a".into());
        let v = other.version;
        assert_eq!(other.adopt_handed(Handed::of("x", ""), Some("usr_test"), v, &|f: &mut dyn FnMut() -> bool| f()).map(|_| ()).map_err(|n| n.error), Err(Error::NotYours));
        assert!(other.signed_in() && other.cookies.auth == "mock-session" && !other.shared());
        // A session VRChat ended, or one asking a code: not taken.
        let (mut ended, _) = mock(vec![response(401, "", &[])]);
        *ended.allowed.owner.lock().unwrap() = Some("member-a".into());
        let v = ended.version;
        assert_eq!(ended.adopt_handed(Handed::of("x", ""), None, v, &|f: &mut dyn FnMut() -> bool| f()).map(|_| ()).map_err(|n| n.error), Err(Error::Unauthorized));
        assert_eq!(ended.cookies.auth, "mock-session");
        // Garbage, another version, a header in a value: not a session.
        assert!(Handed::from_bytes(&[]).is_none() && Handed::from_bytes(&[2, 0, 0, 1, b'a', 0, 0]).is_none());
        let mut bad = Handed::of("a; b=c", "").to_bytes();
        assert!(Handed::from_bytes(&bad).is_none());
        bad.push(0);
        assert!(Handed::from_bytes(&bad).is_none());
    }
    /// The tests that set the process-wide session-end sink, one at a time.
    static SINK_TESTS: Mutex<()> = Mutex::new(());
    /// S04: a session from another device is taken only over the session state it was asked from (a sign-in here meanwhile
    /// wins), only under a known Orbiters member, and never restored or carried to another member's grant.
    #[test]
    fn a_session_from_another_device_stays_with_its_member_and_never_overwrites_a_newer_sign_in() {
        let me = r#"{"id":"usr_test","displayName":"Tester"}"#;
        let (mut asker, seen) = mock(vec![]);
        *asker.allowed.owner.lock().unwrap() = Some("member-a".into());
        let asked_at = asker.version;
        asker.changed();
        assert_eq!(asker.adopt_handed(Handed::of("x", ""), Some("usr_test"), asked_at, &|f: &mut dyn FnMut() -> bool| f()).map(|_| ()).map_err(|n| n.error), Err(Error::Disabled));
        assert!(seen.lock().unwrap().is_empty() && asker.cookies.auth == "mock-session");
        let (mut nobody, _) = mock(vec![response(200, me, &[])]);
        let v = nobody.version;
        assert_eq!(nobody.adopt_handed(Handed::of("x", ""), None, v, &|f: &mut dyn FnMut() -> bool| f()).map(|_| ()).map_err(|n| n.error), Err(Error::Disabled));
        let (mut a, _) = mock(vec![response(200, me, &[])]);
        *a.allowed.owner.lock().unwrap() = Some("member-a".into());
        a.cookies = Cookies::default();
        a.user = None;
        let v = a.version;
        a.adopt_handed(Handed::of("given", ""), None, v, &|f: &mut dyn FnMut() -> bool| f()).unwrap();
        let (sign_in, version) = (a.sign_in_id(), a.session_version());
        let mut next = a.hand_over(Arc::new(Gate::for_owner(Duration::from_secs(60), Some("member-a".into()))));
        assert!(next.holds_session() && next.signed_in_user_id().is_some(), "the same member's next grant keeps it");
        assert!(next.sign_in_id() == sign_in && next.session_version() != version, "the same sign-in, under another version");
        // Signed out and in again as the very same account: another one.
        let user = next.set_user(None);
        next.set_user(user);
        assert_ne!(next.sign_in_id(), sign_in);
        let other = next.hand_over(Arc::new(Gate::for_owner(Duration::from_secs(60), Some("member-b".into()))));
        assert!(!other.holds_session() && other.signed_in_user().is_none(), "member B inherits nothing");
    }
    /// Round 3 S04: a session given is not kept when the asking device stopped taking sessions while VRChat answered.
    #[test]
    fn a_session_from_another_device_is_not_kept_when_its_taking_ended_meanwhile() {
        let (mut c, _) = mock(vec![response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &[])]);
        *c.allowed.owner.lock().unwrap() = Some("member-a".into());
        c.cookies = Cookies::default();
        c.user = None;
        let v = c.version;
        assert_eq!(c.adopt_handed(Handed::of("given", ""), None, v, &|_: &mut dyn FnMut() -> bool| false).map(|_| ()).map_err(|n| n.error), Err(Error::Disabled));
        assert!(c.cookies.auth.is_empty() && !c.signed_in());
        assert_eq!(call_shape("GET", "https://images.example.com/api/1/users/usr_x"), "GET (external)");
    }
    /// Batch 1239, the worst outcome: whatever VRChat answers to the one check of a session given, nothing else is sent with it
    /// (no sign-out, no second look, no change), the giver's own session stays as it is, and the log can say what came back.
    #[test]
    fn a_session_refused_here_is_never_ended_for_its_giver() {
        let asked_code = r#"{"requiresTwoFactorAuth":["totp","otp"]}"#;
        let gone: &[&str] = &["auth=; Max-Age=0; Path=/"];
        for (answer, class, status, second_step) in [
            (response(401, "", &[]), "unauthorized", 401, false),
            (response(401, "", gone), "unauthorized", 401, false),
            (response(200, asked_code, &[]), "unauthorized", 200, true),
            (response(429, "", &[]), "rate_limited", 429, false),
            (response(503, "", &[]), "unavailable", 503, false),
            (response(403, r#"{"error":{"message":"private words"}}"#, &[]), "refused", 403, false),
        ] {
            let (mut giver, _) = mock(vec![]);
            let (handed, _) = giver.hand_out(false).unwrap();
            let before = (giver.cookies.auth.clone(), giver.version);
            let (mut asker, seen) = mock(vec![answer]);
            asker.cookies = Cookies::default();
            asker.user = None;
            *asker.allowed.owner.lock().unwrap() = Some("member-a".into());
            let v = asker.version;
            let not = asker.adopt_handed(handed, Some("usr_test"), v, &|f: &mut dyn FnMut() -> bool| f()).unwrap_err();
            assert_eq!((not.error.class(), not.look), (class, Look { at: "look", status: Some(status), second_step }));
            // The client let go of afterwards, and signed out here: still nothing sent.
            let _ = asker.sign_out_here();
            drop(asker);
            let seen = seen.lock().unwrap();
            assert_eq!(seen.iter().map(|r| (r.method, r.url.clone())).collect::<Vec<_>>(), [("GET", format!("{BASE}/auth/user"))], "one read, and nothing else");
            assert!(seen[0].body.is_none() && seen[0].basic.is_none());
            assert!(giver.signed_in() && (giver.cookies.auth.clone(), giver.version) == before, "the giver's stays");
        }
    }
    /// S18: a wrong password ends no session; S19: an error's class carries none of VRChat's text; external paths say nothing.
    #[test]
    fn a_wrong_password_is_no_session_end_and_errors_log_their_class_only() {
        let _one = SINK_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());
        set_session_end_sink(Some(Arc::new(|e: &SessionEnd| TOLD.lock().unwrap().push(e.call.clone()))));
        let (mut c, _) = mock(vec![response(401, r#"{"error":{"message":"Invalid Username/Email or Password"}}"#, &[])]);
        c.cookies = Cookies::default();
        c.user = None;
        let _ = c.sign_in("someone", "wrong");
        set_session_end_sink(None);
        assert!(!TOLD.lock().unwrap().iter().any(|call| call == "GET /auth/user"), "{:?}", TOLD.lock().unwrap());
        assert_eq!(Error::Refused(400, "usr_secret said no".into()).class(), "refused");
        assert_eq!(call_shape("GET", "https://files.vrchat.cloud/secret-path/abc"), "GET (external)");
        assert_eq!(call_shape("GET", "https://api.vrchat.cloud/api/1/users/john/friends"), "GET /users/:id/friends");
    }
    /// Sync 1130 S: a giver whose own session VRChat ended says so and gives nothing.
    #[test]
    fn a_device_whose_session_ended_gives_nothing() {
        let (mut giver, _) = unpaced(vec![response(401, "", &[]), response(401, "", &[])]);
        assert_eq!(giver.hand_out(true).map(|_| ()), Err(Error::Unauthorized));
        assert!(!giver.signed_in() && !giver.shared());
        let (mut none, seen) = mock(vec![]);
        none.user = None;
        assert_eq!(none.hand_out(true).map(|_| ()), Err(Error::Unauthorized));
        assert!(seen.lock().unwrap().is_empty());
    }
    /// Sync 1130 S: signing out on this device only forgets it here and never tells VRChat (the other devices stay signed in);
    /// signing out everywhere tells VRChat.
    #[test]
    fn signing_out_here_only_never_tells_vrchat() {
        let (mut c, seen) = mock(vec![]);
        c.cookies.shared = true;
        let out = c.sign_out_here().unwrap();
        assert!(matches!(out.told, Told::Nothing) && !c.signed_in() && seen.lock().unwrap().is_empty());
        let (mut c, seen) = mock(vec![response(200, "{}", &[])]);
        c.cookies.shared = true;
        assert!(matches!(c.sign_out().unwrap().told, Told::Yes));
        assert_eq!(seen.lock().unwrap()[0].method, "PUT");
    }
    /// Sync 1130 S, diagnostics: every end of a session is told with the call's shape, its status and how, never an id or a
    /// cookie.
    #[test]
    fn a_session_s_end_is_told_without_anything_personal() {
        let _one = SINK_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        static TOLD: Mutex<Vec<SessionEnd>> = Mutex::new(Vec::new());
        set_session_end_sink(Some(Arc::new(|e: &SessionEnd| TOLD.lock().unwrap().push(e.clone()))));
        let (mut c, _) = mock(vec![response(401, "", &[]), response(401, "", &[])]);
        c.signed_in_at = Some(Instant::now());
        c.origin = "restored";
        assert_eq!(c.user("usr_0123456789abcdef").map(|_| ()), Err(Error::Unauthorized));
        let (mut d, _) = mock(vec![response(200, r#"{"id":"avtr_a","name":"A"}"#, &["auth=deleted; Max-Age=-1"])]);
        assert_eq!(d.avatar("avtr_a"), Err(Error::Unauthorized));
        set_session_end_sink(None);
        let told: Vec<SessionEnd> = TOLD.lock().unwrap().drain(..).filter(|e| e.call.ends_with("/:id")).collect();
        let first = told.iter().find(|e| e.call == "GET /users/:id").expect("the user call's end");
        assert_eq!((first.status, first.class, first.origin), (401, "unauthorized_confirmed", "restored"));
        assert!(first.signed_in_for_s.is_some());
        let second = told.iter().find(|e| e.call == "GET /avatars/:id").expect("the avatar call's end");
        assert_eq!(second.class, "cookie_deleted");
        let text = serde_json::to_string(&told).unwrap();
        assert!(!text.contains("usr_0123") && !text.contains("avtr_a") && !text.contains("mock-session"), "{text}");
        assert_eq!(call_shape("GET", "https://api.vrchat.cloud/api/1/auth/user?x=usr_1"), "GET /auth/user");
        assert_eq!(call_shape("PUT", "https://api.vrchat.cloud/api/1/invite/usr_9f0e/request"), "PUT /invite/:id/request");
    }
    #[test]
    fn a_borrowed_sign_in_that_vrchat_refuses_or_that_asks_a_code_is_not_taken() {
        // (A 401 is looked into once, as every one is: two looks at who is signed in.)
        let refused = || response(401, r#"{"error":{"message":"Missing Credentials"}}"#, &[]);
        let (mut c, _) = unpaced(vec![refused(), refused()]);
        assert_eq!(c.adopt(Borrowed::of("old", "")).map(|_| ()), Err(Error::Unauthorized));
        assert!(!c.signed_in() && c.cookies.auth.is_empty());
        let (mut c, _) = unpaced(vec![response(200, r#"{"requiresTwoFactorAuth":["totp"]}"#, &[])]);
        assert_eq!(c.adopt(Borrowed::of("half", "")).map(|_| ()), Err(Error::Unauthorized), "no code is asked for another app's session");
        assert!(c.cookies.auth.is_empty() && c.pending_methods.is_empty());
        let (mut c, seen) = mock(vec![]);
        assert_eq!(c.adopt(Borrowed::of("a; b=c", "")).map(|_| ()), Err(Error::Unauthorized), "never another cookie or header");
        assert!(seen.lock().unwrap().is_empty());
    }
    #[test]
    fn a_deleted_auth_cookie_invalidates_the_session_and_cached_data() {
        let (mut c, _) = mock(vec![response(200, r#"{"id":"avtr_a","name":"A"}"#, &["auth=deleted; Max-Age=-1"])]);
        assert_eq!(c.avatar("avtr_a"), Err(Error::Unauthorized));
        assert!(c.cookies.auth.is_empty() && c.caches.locked().avatars.is_empty() && !c.signed_in());
    }
    /// COR-3: a read of several pages holds the client for each request alone: what another thread asks goes between two pages,
    /// while the next one's turn is waited for; and it stops once another account is signed in.
    #[test]
    fn another_request_goes_between_two_pages() {
        struct Pages {
            order: Mutex<Vec<String>>,
            first: std::sync::mpsc::Sender<()>,
        }
        impl Transport for Pages {
            fn send(&self, r: Request) -> Result<Response> {
                let path = r.url.trim_start_matches(BASE).to_string();
                let page = path.starts_with("/favorites").then(|| path.rsplit_once('=').unwrap().1.parse::<usize>().unwrap() / 100);
                let body = match page {
                    Some(page) if page < 2 => serde_json::Value::Array(vec![serde_json::json!({}); 100]).to_string(),
                    Some(_) => "[]".into(),
                    None => r#"{"id":"wrld_a"}"#.into(),
                };
                self.order.lock().unwrap().push(page.map_or("other".into(), |page| format!("page {page}")));
                if page == Some(0) {
                    let _ = self.first.send(());
                }
                Ok(response(200, &body, &[]))
            }
        }
        let shared = |first| {
            let (mut c, _) = mock(vec![]);
            let sent = Arc::new(Pages { order: Mutex::default(), first });
            c.transport = sent.clone();
            (ClientLock::new(c), sent)
        };
        let (first, asked) = std::sync::mpsc::channel();
        let (client, sent) = shared(first);
        std::thread::scope(|scope| {
            let pages = scope.spawn(|| Client::favourite_friends_value(&mut Turns::new(&client)).map(|v| v.as_array().unwrap().len()));
            asked.recv().unwrap();
            client.lock().unwrap().request("worlds", "GET", format!("{BASE}/worlds/wrld_a"), None, None).unwrap();
            assert_eq!(pages.join().unwrap(), Ok(200));
        });
        assert_eq!(*sent.order.lock().unwrap(), ["page 0", "other", "page 1", "page 2"]);
        let (first, asked) = std::sync::mpsc::channel();
        let (client, sent) = shared(first);
        std::thread::scope(|scope| {
            let pages = scope.spawn(|| Client::favourite_friends_value(&mut Turns::new(&client)));
            asked.recv().unwrap();
            client.lock().unwrap().user = Some(User { id: "usr_other".into(), ..Default::default() });
            assert_eq!(pages.join().unwrap(), Err(Error::Unauthorized));
        });
        assert_eq!(*sent.order.lock().unwrap(), ["page 0"], "the other account is asked nothing");
    }
    /// COR-4: a 429 whose body cannot be read (cut short, too large) is the 429 it says: its pause holds every request after it.
    #[test]
    fn a_rate_limit_whose_body_is_cut_short_is_kept() {
        use std::io::{Read, Write};
        struct Here(Http, String);
        impl Transport for Here {
            fn send(&self, mut r: Request) -> Result<Response> {
                r.url = r.url.replace(BASE, &self.1);
                self.0.send(r)
            }
        }
        for length in ["400", "99999999999"] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = stream.read(&mut [0u8; 4096]);
                write!(stream, "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 73\r\nContent-Length: {length}\r\n\r\ncut").unwrap();
            });
            let (mut c, _) = mock(vec![]);
            c.transport = Arc::new(Here(Http(ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).build())), base));
            assert_eq!(c.user("usr_a"), Err(Error::RateLimited(Duration::from_secs(73))), "{length}");
            server.join().unwrap();
            assert!(matches!(c.avatar("avtr_a"), Err(Error::RateLimited(wait)) if wait > Duration::from_secs(60)), "nothing goes meanwhile");
        }
    }
    #[test]
    fn friends_page_both_states_deduplicate_and_cache_for_five_minutes() {
        let first: Vec<_> = (0..100).map(|i| serde_json::json!({"id":format!("usr_{i}"),"displayName":format!("Friend {i}")})).collect();
        let (mut c, seen) = unpaced(vec![
            response(200, &serde_json::to_string(&first).unwrap(), &[]),
            response(200, "[]", &[]),
            response(200, r#"[{"id":"usr_0","displayName":"Friend 0"},{"id":"usr_offline","displayName":"Offline"}]"#, &[]),
            response(200, "[]", &[]),
            response(200, "[]", &[]),
        ]);
        assert_eq!(Client::friends(&mut c).unwrap().len(), 101);
        assert_eq!(Client::friends(&mut c).unwrap().len(), 101);
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 3);
            assert!(seen[0].url.ends_with("offline=false&n=100&offset=0"));
            assert!(seen[1].url.ends_with("offline=false&n=100&offset=100"));
            assert!(seen[2].url.ends_with("offline=true&n=100&offset=0"));
        }
        c.caches.locked().friends.as_mut().unwrap().0 = Instant::now() - Duration::from_secs(301);
        assert!(Client::friends(&mut c).unwrap().is_empty());
    }
    #[test]
    fn avatar_cache_expires_after_twenty_four_hours() {
        let (mut c, seen) = unpaced(vec![response(200, r#"{"id":"avtr_a","name":"Before"}"#, &[]), response(200, r#"{"id":"avtr_a","name":"After"}"#, &[])]);
        assert_eq!(c.avatar("avtr_a").unwrap().name, "Before");
        c.caches.locked().avatars.get_mut("avtr_a").unwrap().0 = Instant::now() - Duration::from_secs(86401);
        assert_eq!(c.avatar("avtr_a").unwrap().name, "After");
        assert_eq!(seen.lock().unwrap().len(), 2);
    }
    /// Each request's host, and when the next picture's turn was as it left.
    type PictureTurns = Arc<Mutex<Vec<(String, Option<Instant>)>>>;
    /// A VRChat that sends each picture on to `to`; with `pause`, another request is told to wait meanwhile.
    struct Stores {
        limiter: Arc<Mutex<Limiter>>,
        turns: PictureTurns,
        to: &'static str,
        /// Where its first store sends a picture on to once more.
        further: Option<&'static str>,
        pause: bool,
    }
    impl Transport for Stores {
        fn send(&self, r: Request) -> Result<Response> {
            let mut limiter = self.limiter.locked();
            let host = r.url.split('/').nth(2).unwrap_or_default().to_string();
            self.turns.locked().push((host, limiter.next.get("images").copied()));
            if let Some(further) = self.further.filter(|_| r.url == self.to) {
                let mut answer = response(302, "", &[]);
                answer.location = Some(further.into());
                return Ok(answer);
            }
            if !r.url.starts_with("https://api.") {
                return Ok(response(200, "image", &[]));
            }
            if self.pause {
                limiter.blocked = Some(Instant::now() + Duration::from_secs(60));
            }
            let mut answer = response(302, "", &[]);
            answer.location = Some(self.to.into());
            Ok(answer)
        }
    }
    pub(super) fn storing(to: &'static str, further: Option<&'static str>, pause: bool) -> (Client, PictureTurns) {
        let (mut c, _) = mock(vec![]);
        let turns = PictureTurns::default();
        c.transport = Arc::new(Stores { limiter: c.limiter.clone(), turns: turns.clone(), to, further, pause });
        (c, turns)
    }
    /// A picture takes one turn: where it is stored is asked without another, unless VRChat asked for a pause meanwhile. The same
    /// address asked first has its turn.
    #[test]
    fn where_a_picture_is_stored_is_asked_without_a_turn() {
        const API: &str = "https://api.vrchat.cloud/api/1/image/file_a/1/256";
        const STORED: &str = "https://files.vrchat.cloud/a.png";
        let (mut c, turns) = storing(STORED, None, false);
        c.image(API).unwrap();
        {
            let turns = turns.locked();
            assert_eq!(turns.iter().map(|(host, _)| host.as_str()).collect::<Vec<_>>(), ["api.vrchat.cloud", "files.vrchat.cloud"]);
            assert!(turns[0].1.is_some() && turns[0].1 == turns[1].1, "one turn for both");
        }
        c.image(STORED).unwrap();
        {
            let turns = turns.locked();
            assert!(turns[2].1 > turns[1].1, "asked first, it has its turn");
        }
        let (mut c, turns) = storing(STORED, None, true);
        assert!(matches!(c.image(API), Err(Error::RateLimited(_))));
        assert_eq!(turns.locked().len(), 1, "nothing goes while VRChat's pause lasts");
    }
    #[test]
    fn a_host_is_all_the_log_says_of_an_address() {
        assert_eq!(Host::of("https://someone:word@Cdn.example.net:8443/usr_a/b.png?Signature=x").0, "cdn.example.net");
        assert_eq!(Host::of("not an address").0, "none");
    }
    #[test]
    fn redirects_never_send_cookies_to_another_service_or_absorb_public_cdn_cookies() {
        let mut redirect = response(302, "", &[]);
        redirect.location = Some("https://api.orbiters.cc/image".into());
        let (mut c, seen) = unpaced(vec![redirect]);
        c.cookies.auth = "private-cookie".into();
        assert_eq!(c.image("https://api.vrchat.cloud/api/1/file/file_a/1/file"), Err(Error::UnsafeUrl));
        assert_eq!(seen.lock().unwrap().len(), 1);
        let mut redirect = response(302, "", &[]);
        redirect.location = Some("https://assets.vrchat.com/image.png".into());
        let (mut c, seen) = unpaced(vec![redirect, response(200, "image", &["auth=untrusted"])]);
        c.cookies.auth = "private-cookie".into();
        assert_eq!(c.image("https://api.vrchat.cloud/api/1/image/file_a/1/256").unwrap(), b"image");
        assert!(seen.lock().unwrap()[1].cookie.is_empty());
        assert_eq!(c.cookies.auth, "private-cookie");
    }
    #[test]
    fn instances_do_not_confuse_hidden_or_unknown_with_closed() {
        let (mut c, seen) =
            unpaced(vec![response(200, r#"{"active":true}"#, &[]), response(200, r#"{"active":false}"#, &[]), response(403, "", &[]), response(200, "null", &[])]);
        assert_eq!(c.instance_alive("wrld_a", "123"), Ok(Some(true)));
        assert_eq!(c.instance_alive("wrld_a", "123"), Ok(Some(true)));
        assert_eq!(seen.lock().unwrap().len(), 1);
        c.caches.locked().instances.get_mut(&("wrld_a".into(), "123".into())).unwrap().0 -= Duration::from_secs(61);
        assert_eq!(c.instance_alive("wrld_a", "123"), Ok(Some(false)));
        assert_eq!(c.instance_alive("wrld_a", "hidden"), Ok(None));
        // VRChat answers `null` for an instance it does not know: not open any more.
        assert_eq!(c.instance_alive("wrld_a", "unknown"), Ok(Some(false)));
        c.allowed.revoke();
        assert_eq!(c.instance_alive("wrld_a", "123"), Err(Error::Disabled));
    }
    #[test]
    fn instances_are_asked_for_as_vrchat_writes_them() {
        let instance = "25332~hidden(usr_b2d4f6a8-3c5e-4a7b-9d1f-2b3c4d5e6f70)~region(eu)~nonce(9f0e1d2c-3b4a-5968-7766-554433221100)";
        let (mut c, seen) = mock(vec![response(404, r#"{"error":{"message":"Instance not found․","status_code":404}}"#, &[])]);
        // A closed instance VRChat no longer knows is not open any more, rather than an error.
        assert_eq!(c.instance_alive("wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b", instance), Ok(Some(false)));
        assert_eq!(seen.lock().unwrap()[0].url, format!("{BASE}/instances/wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b:{instance}"));
        assert_eq!(path_segment("a b/c?d#e%f"), "a%20b%2Fc%3Fd%23e%25f");
    }
    #[test]
    fn instance_answers_open_closed_or_say_why_not() {
        let (mut c, _) = unpaced(vec![
            response(200, r#"{"id":"wrld_a:1","instanceId":"1","n_users":3}"#, &[]),
            response(200, r#"{"id":"wrld_a:2","active":true,"closedAt":"2026-10-30T10:00:00.000Z"}"#, &[]),
            response(200, r#"{"id":"wrld_a:3","hardClose":true}"#, &[]),
            // Built, not a raw string: the i18n scan read the escaped quotes of a raw string as escapes, and lost its place for
            // the rest of the file.
            response(400, &serde_json::json!({"error":{"message":"\"malformed url\"","status_code":400,"waf_code":26497}}).to_string(), &[]),
            response(200, "<html>", &[]),
            response(302, "", &[]),
        ]);
        assert_eq!(c.instance_alive("wrld_a", "1"), Ok(Some(true)), "`active` is optional and true by default");
        assert_eq!(c.instance_alive("wrld_a", "2"), Ok(Some(false)));
        assert_eq!(c.instance_alive("wrld_a", "3"), Ok(Some(false))); // i18n: not shown (inside a test the scan cannot skip)
        let refused = c.instance_alive("wrld_a", "4").unwrap_err();
        assert_eq!(refused, Error::Refused(400, "malformed url".into()));
        assert_eq!(refused.to_string(), "VRChat refused the request (HTTP 400: malformed url).");
        assert_eq!(c.instance_alive("wrld_a", "5"), Err(Error::InvalidResponse));
        assert_eq!(c.instance_alive("wrld_a", "6"), Err(Error::Refused(302, String::new())));
        assert!(!c.caches.locked().instances.contains_key(&("wrld_a".into(), "4".into())), "errors are not cached"); // i18n: not shown (inside a test the scan cannot skip)
    }
    /// Stream V: a borrowed session stays borrowed across a restart (its sealed file says so), so that its sign-out there
    /// still never tells VRChat; an ordinary session's file keeps its two cookies only (the test below).
    #[cfg(windows)]
    #[test]
    fn a_borrowed_session_is_still_borrowed_after_a_restart() {
        let path = std::env::temp_dir().join(format!("orbiters-vrchat-borrowed-{}.bin", uuid::Uuid::new_v4()));
        let (mut c, _) = mock(vec![response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &[])]);
        c.store = Some(path.clone());
        c.adopt(Borrowed::of("authcookie_x", "")).unwrap();
        let (mut restored, seen) = mock(vec![]);
        restored.cookies = Cookies::default();
        restored.store = Some(path.clone());
        assert!(restored.restore().unwrap());
        assert!(restored.borrowed());
        let out = restored.sign_out().unwrap();
        assert!(matches!(out.told, Told::Nothing) && seen.lock().unwrap().is_empty(), "no PUT /logout after a restart either");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(backup_of(&path));
    }
    #[cfg(windows)]
    #[test]
    fn encrypted_store_rotates_restores_and_is_deleted_even_when_logout_fails() {
        let path = std::env::temp_dir().join(format!("orbiters-vrchat-test-{}.bin", uuid::Uuid::new_v4()));
        let (mut c, _) = mock(vec![
            response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &["auth=initial"]), // i18n: not shown (inside a test the scan cannot skip)
            response(200, r#"{"id":"avtr_a","name":"A"}"#, &["auth=rotated"]),
            response(503, "", &[]),
        ]);
        c.store = Some(path.clone());
        c.sign_in("test-user", "never-persist-this-password").unwrap(); // i18n: not shown (inside a test the scan cannot skip)
        c.avatar("avtr_a").unwrap();
        let encrypted = std::fs::read(&path).unwrap();
        let plain = crate::dpapi::crypt(&encrypted, ENTROPY, false).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&plain).unwrap();
        assert_eq!(v.as_object().unwrap().len(), 2);
        assert_eq!(v["auth"], "rotated");
        assert!(!String::from_utf8_lossy(&plain).contains("never-persist")); // i18n: not shown (inside a test the scan cannot skip)
        let (mut restored, seen) = mock(vec![response(200, r#"{"id":"usr_test","displayName":"Tester"}"#, &[])]); // i18n: not shown (inside a test the scan cannot skip)
        restored.cookies = Cookies::default();
        restored.user = None;
        restored.store = Some(path.clone());
        restored.resume().unwrap();
        assert_eq!(seen.lock().unwrap()[0].cookie, "auth=rotated");
        assert!(seen.lock().unwrap()[0].basic.is_none());
        assert!(backup_of(&path).exists(), "the last good copy beside it");
        assert_eq!(c.sign_out(), Ok(SignedOut { removed: Removed::All, told: Told::Failed(Error::Unavailable) }));
        assert!(!path.exists() && !backup_of(&path).exists(), "the person's sign-out removes the session and its copy");
        assert!(!c.signed_in() && c.cookies.header().is_empty());
    }
    fn signed_in_body() -> &'static str {
        r#"{"id":"usr_test","displayName":"Tester"}"# // i18n: not shown (inside a test the scan cannot skip)
    }
    fn session_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-r20-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    /// r20: VRChat answering one 401 does not end the session: one look at who is signed in, then the read is asked again.
    #[test]
    fn a_single_401_is_looked_into_and_the_read_asked_again() {
        let (mut c, seen) = unpaced(vec![response(401, "", &[]), response(200, signed_in_body(), &[]), json(serde_json::json!({"id":"avtr_a","name":"A"}))]);
        assert_eq!(c.avatar("avtr_a").unwrap().name, "A");
        assert!(c.signed_in() && c.holds_session() && c.ended_user().is_none());
        let urls: Vec<String> = seen.lock().unwrap().iter().map(|r| r.url.clone()).collect();
        assert_eq!(urls.len(), 3);
        assert!(urls[1].ends_with("/auth/user") && urls[2].ends_with("/avatars/avtr_a"));
        assert!(seen.lock().unwrap().iter().all(|r| r.method != "PUT"), "no logout");
        // Alive, but this request refused twice: said refused, still signed in, not looked into twice.
        let (mut c, seen) = unpaced(vec![response(401, "", &[]), response(200, signed_in_body(), &[]), response(401, "", &[])]);
        assert_eq!(c.avatar("avtr_b"), Err(Error::Refused(401, String::new())));
        assert!(c.signed_in());
        assert_eq!(seen.lock().unwrap().len(), 3);
    }
    /// r20: a session VRChat really ended (401 to the look too) is let go of, keeps its account's name, and its file stays.
    #[cfg(windows)]
    #[test]
    fn a_confirmed_401_ends_the_session_but_keeps_the_name_and_the_file() {
        let dir = session_dir("revoked");
        let path = dir.join(SESSION_FILE);
        let (mut c, seen) = unpaced(vec![response(401, "", &[]), response(401, "", &[])]);
        c.store = Some(path.clone());
        c.save().unwrap();
        assert_eq!(Client::friends(&mut c), Err(Error::Unauthorized));
        assert!(!c.signed_in() && !c.holds_session());
        assert_eq!(c.ended_user().map(|u| u.display_name.as_str()), Some("Tester"));
        assert!(path.is_file(), "only the person's sign-out removes the file");
        assert!(seen.lock().unwrap().iter().all(|r| !r.url.ends_with("/logout")), "VRChat's logout is never called for them");
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// r20: when the look itself gets a 429, a 5xx or a password-less refusal of another kind, the session stays.
    #[test]
    fn rate_limits_and_outages_never_sign_out() {
        for look in [response(429, "", &[]), response(503, "", &[]), response(502, "", &[])] {
            let status = look.status;
            let (mut c, _) = unpaced(vec![response(401, "", &[]), look]);
            let e = Client::friends(&mut c).unwrap_err();
            assert!(matches!(e, Error::RateLimited(_) | Error::Unavailable), "{status}: {e:?}");
            assert!(c.signed_in() && c.holds_session(), "{status}: kept");
        }
        // A 429 or 5xx straight away is not a sign-out either.
        for first in [response(429, "", &[]), response(500, "", &[])] {
            let (mut c, _) = unpaced(vec![first]);
            assert!(Client::friends(&mut c).is_err());
            assert!(c.signed_in());
        }
    }
    /// r20: a social send refused with 401 while the session is alive is not sent again (VRChat did nothing).
    #[test]
    fn a_send_refused_with_401_is_not_repeated() {
        let (mut c, seen) = unpaced(vec![response(401, "", &[]), response(200, signed_in_body(), &[])]);
        assert_eq!(c.invite_self("wrld_a", "1"), Err(Error::Refused(401, String::new())));
        assert_eq!(seen.lock().unwrap().iter().filter(|r| r.method == "POST").count(), 1);
        assert!(c.signed_in());
    }
    /// r20: a damaged session file is read from the last good copy, and mended from it.
    #[cfg(windows)]
    #[test]
    fn a_damaged_session_file_falls_back_to_the_last_good_copy() {
        let dir = session_dir("damaged");
        let path = dir.join(SESSION_FILE);
        let (mut c, _) = mock(vec![]);
        c.store = Some(path.clone());
        c.cookies.auth = "r20-good-cookie".into();
        c.save().unwrap();
        for damage in [b"half a fil".to_vec(), Vec::new(), vec![0u8; 3 * SESSION_MAX]] {
            std::fs::write(&path, &damage).unwrap();
            let (mut fresh, _) = mock(vec![]);
            fresh.cookies = Cookies::default();
            fresh.store = Some(path.clone());
            assert_eq!(fresh.restore(), Ok(true), "{} bytes", damage.len());
            assert_eq!(fresh.cookies.auth, "r20-good-cookie");
            assert_eq!(unseal(&std::fs::read(&path).unwrap()).unwrap().auth, "r20-good-cookie", "mended");
        }
        // Both damaged: not a session, an error that offers "Try again"; no file at all: signed out.
        std::fs::write(&path, b"x").unwrap();
        std::fs::write(backup_of(&path), b"y").unwrap();
        let (mut fresh, _) = mock(vec![]);
        fresh.store = Some(path.clone());
        assert_eq!(fresh.restore(), Err(Error::Storage));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(fresh.restore(), Ok(false), "the copy alone is never a session: a sign-out removes the file first");
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// r20: a write killed half-way (its temporary file left, the rename never done) loses nothing: the session file is
    /// whole, and the leftover is removed once old.
    #[cfg(windows)]
    #[test]
    fn an_interrupted_write_leaves_the_session_whole() {
        let dir = session_dir("crash");
        let path = dir.join(SESSION_FILE);
        let (mut c, _) = mock(vec![]);
        c.store = Some(path.clone());
        c.cookies.auth = "r20-before".into();
        c.save().unwrap();
        // The next write died after its temporary file, before the rename.
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".4242-7.tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, b"half").unwrap();
        std::fs::File::options().write(true).open(&tmp).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(600)).unwrap();
        // And one that died between the session file and its copy: the copy is the earlier session, both readable.
        c.cookies.auth = "r20-after".into();
        let sealed = crate::dpapi::crypt(&serde_json::to_vec(&c.cookies).unwrap(), ENTROPY, true).unwrap();
        crate::write_atomic_private(&path, &sealed).unwrap();
        let (mut fresh, _) = mock(vec![]);
        fresh.store = Some(path.clone());
        assert_eq!(fresh.restore(), Ok(true));
        assert_eq!(fresh.cookies.auth, "r20-after");
        assert_eq!(unseal(&std::fs::read(backup_of(&path)).unwrap()).unwrap().auth, "r20-before");
        assert!(!tmp.exists(), "a stale half-write is removed");
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// r20: two processes (here threads) saving at once never leave a mixed or half file.
    #[cfg(windows)]
    #[test]
    fn two_writers_at_once_leave_a_readable_session() {
        let dir = session_dir("writers");
        let path = dir.join(SESSION_FILE);
        let handles: Vec<_> = (0..2)
            .map(|n| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let (mut c, _) = mock(vec![]);
                    c.store = Some(path);
                    for i in 0..15 {
                        c.cookies.auth = format!("r20-writer-{n}-{i}");
                        c.save().unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        for file in [path.clone(), backup_of(&path)] {
            assert!(unseal(&std::fs::read(&file).unwrap()).unwrap().auth.starts_with("r20-writer-"));
        }
        let leftovers = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(leftovers, 2, "the session and its copy, no temporary files");
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// r20: starting a sign-in or abandoning its code leaves the saved session as it was; only the person's sign-out removes it.
    #[cfg(windows)]
    #[test]
    fn only_signing_out_removes_the_saved_session() {
        let dir = session_dir("cancel");
        let path = dir.join(SESSION_FILE);
        let (mut c, seen) = mock(vec![response(200, r#"{"requiresTwoFactorAuth":["totp"]}"#, &["auth=half"])]);
        c.store = Some(path.clone());
        c.save().unwrap();
        assert!(matches!(c.sign_in("someone", "wrong"), Ok(Login::TwoFactor(_))));
        c.cancel_login().unwrap();
        assert!(path.is_file() && backup_of(&path).is_file());
        assert_eq!(seen.lock().unwrap().len(), 1, "no logout");
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// verify2-r21 M6: the session file's copy cannot be deleted: VRChat is still told (the cookie is in memory until then).
    #[test]
    fn a_copy_that_cannot_be_deleted_does_not_keep_vrchat_from_being_told() {
        let dir = session_dir("locked-copy");
        let path = dir.join(SESSION_FILE);
        let (mut c, seen) = mock(vec![response(200, "", &[])]);
        c.store = Some(path.clone());
        std::fs::write(&path, b"made-up").unwrap();
        // A directory of that name: no system deletes it as a file.
        std::fs::create_dir_all(backup_of(&path)).unwrap();
        assert_eq!(c.sign_out(), Ok(SignedOut { removed: Removed::Over, told: Told::Yes }));
        assert!(!path.exists(), "the session file is gone");
        assert!(c.cookies.header().is_empty() && !c.signed_in(), "gone from memory");
        assert!(seen.lock().unwrap().iter().any(|r| r.url.ends_with("/logout")), "VRChat was told");
        // The next start: the copy can be removed by now, and is.
        assert!(!c.clean_signed_out(), "still there");
        std::fs::remove_dir(backup_of(&path)).unwrap();
        std::fs::write(backup_of(&path), b"made-up").unwrap();
        assert!(c.clean_signed_out());
        assert!(!backup_of(&path).exists() && !marker_of(&path).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// verify2-r21 M6: the session file itself cannot be deleted (held open by something else): it is over all the same
    /// (never restored), removed at the next start, and a new sign-in replaces it.
    #[cfg(windows)]
    #[test]
    fn a_session_file_that_cannot_be_deleted_is_over_and_removed_later() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = session_dir("locked-session");
        let path = dir.join(SESSION_FILE);
        let (mut c, seen) = mock(vec![response(200, "", &[])]);
        c.store = Some(path.clone());
        c.save().unwrap();
        assert!(c.session_saved());
        // Read by another program that lets nobody delete it (FILE_SHARE_READ | FILE_SHARE_WRITE).
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(&path).unwrap();
        assert_eq!(c.sign_out(), Ok(SignedOut { removed: Removed::Over, told: Told::Yes }));
        assert_eq!(seen.lock().unwrap().len(), 1, "VRChat was told");
        assert!(path.exists() && !c.session_saved(), "left, and over");
        let restored = |path: &std::path::Path| {
            let (mut fresh, _) = mock(vec![]);
            fresh.cookies = Cookies::default();
            fresh.store = Some(path.to_path_buf());
            fresh.restore()
        };
        assert_eq!(restored(&path), Ok(false), "never restored");
        drop(held);
        assert!(c.clean_signed_out());
        assert!(!path.exists() && !backup_of(&path).exists() && !marker_of(&path).exists());
        // Left again, then a new sign-in: that one is restored.
        c.save().unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(&path).unwrap();
        assert_eq!(c.forget(), Removed::Over);
        drop(held);
        c.cookies.auth = "new-session".into();
        c.save().unwrap();
        assert!(c.session_saved());
        assert_eq!(restored(&path), Ok(true));
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// verify3-r21 M4: neither removed nor marked (a name too long for a marker beside it, the file held by another program):
    /// emptied, it is over; where not even that can be done, that is what is said.
    #[cfg(windows)]
    #[test]
    fn a_session_that_can_be_neither_removed_nor_marked_is_emptied_or_said() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = session_dir("unmarked");
        let path = dir.join("s".repeat(252));
        for (share, expected) in [(1 | 2, Removed::Over), (1, Removed::NotSuppressed)] {
            let (mut c, _) = mock(vec![response(200, "", &[])]);
            c.store = Some(path.clone());
            let sealed = crate::dpapi::crypt(&serde_json::to_vec(&c.cookies).unwrap(), ENTROPY, true).unwrap();
            std::fs::write(&path, &sealed).unwrap();
            assert!(std::fs::write(marker_of(&path), b"").is_err(), "no marker can be put");
            let held = std::fs::OpenOptions::new().read(true).share_mode(share).open(&path).unwrap();
            let out = c.sign_out().unwrap();
            assert_eq!((out.removed, out.told), (expected, Told::Yes), "share {share}");
            let (mut fresh, _) = mock(vec![]);
            fresh.cookies = Cookies::default();
            fresh.store = Some(path.clone());
            let restored = fresh.restore();
            assert_eq!(restored == Ok(true), expected == Removed::NotSuppressed, "share {share}: {restored:?}");
            drop(held);
            let _ = std::fs::remove_file(&path);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// verify3-r21 M2: an answer about an instance says how old it is, kept or not.
    #[test]
    fn an_instances_answer_says_when_vrchat_gave_it() {
        let (mut c, seen) = unpaced(vec![response(200, r#"{"closedAt":null}"#, &[]), response(200, r#"{"closedAt":null}"#, &[])]);
        let first = c.instance_seen("wrld_00000000-0000-4000-8000-000000000001", "1~region(eu)", Duration::from_secs(60)).unwrap();
        assert!(first.1 < Duration::from_secs(5), "{first:?}");
        let again = c.instance_seen("wrld_00000000-0000-4000-8000-000000000001", "1~region(eu)", Duration::from_secs(60)).unwrap();
        assert_eq!(seen.lock().unwrap().len(), 1, "kept");
        assert_eq!(again.0, first.0);
        // As one kept for a while says.
        if let Some((at, _)) = c.caches.locked().instances.values_mut().next() {
            *at = at.checked_sub(Duration::from_secs(50)).unwrap();
        }
        let old = c.instance_seen("wrld_00000000-0000-4000-8000-000000000001", "1~region(eu)", Duration::from_secs(60)).unwrap();
        assert!(old.1 >= Duration::from_secs(50), "{old:?}");
        // Asked for younger than that, VRChat is asked.
        assert!(c.instance_seen("wrld_00000000-0000-4000-8000-000000000001", "1~region(eu)", Duration::from_secs(5)).unwrap().1 < Duration::from_secs(5));
        assert_eq!(seen.lock().unwrap().len(), 2);
    }
    /// Who is signed in is said by the gate too, for one that may not wait for the client: at a sign-in, its end, and a new grant,
    /// whose old one says nobody.
    #[test]
    fn the_gate_says_who_its_client_is_signed_in_as() {
        let gate = Arc::new(Gate::for_duration(Duration::from_secs(60)));
        let mut c = Client::new(gate.clone());
        c.store = None;
        assert_eq!(gate.signed_in_user_id(), None);
        c.cookies.auth = "fake".into();
        c.set_user(Some(User { id: "usr_a".into(), ..Default::default() }));
        let held = c.signed_in_user_id().map(str::to_owned);
        assert_eq!((gate.signed_in_user_id(), held), (Some("usr_a".into()), Some("usr_a".into())));
        let next = Arc::new(Gate::for_duration(Duration::from_secs(60)));
        let mut new = c.hand_over(next.clone());
        assert_eq!((gate.signed_in_user_id(), next.signed_in_user_id()), (None, Some("usr_a".into())));
        new.end();
        assert_eq!(next.signed_in_user_id(), None);
        new.set_user(Some(User { id: "usr_b".into(), ..Default::default() }));
        next.revoke();
        assert_eq!(next.signed_in_user_id(), None, "nothing is allowed");
    }
    /// r20: a new grant (another Orbiters identity or environment) goes on with the session in memory: nothing read again,
    /// nothing asked of VRChat, and the earlier grant's client keeps nothing.
    #[test]
    fn a_new_grant_carries_the_session_without_asking_vrchat() {
        let (mut old, seen) = mock(vec![]);
        old.allowed.revoke();
        let new = old.hand_over(Arc::new(Gate::for_duration(Duration::from_secs(60))));
        assert!(new.signed_in() && new.holds_session() && new.signed_in_user_id() == Some("usr_test"));
        assert!(!old.holds_session() && old.user.is_none() && !old.signed_in());
        assert!(seen.lock().unwrap().is_empty());
    }
    #[test]
    fn a_gate_is_extended_but_never_revived() {
        let gate = Gate::for_duration(Duration::ZERO);
        assert!(!gate.allowed());
        gate.extend(Duration::from_secs(60));
        assert!(gate.allowed());
        gate.extend(Duration::from_secs(1));
        assert!(gate.allowed(), "never shortened");
        gate.revoke();
        gate.extend(Duration::from_secs(60));
        assert!(!gate.allowed());
    }
    #[cfg(windows)]
    #[test]
    fn dpapi_round_trip_and_wrong_entropy() {
        let plain = br#"{"auth":"test-cookie","two_factor_auth":"test-factor"}"#;
        let sealed = crate::dpapi::crypt(plain, ENTROPY, true).unwrap();
        assert_ne!(sealed, plain);
        assert_eq!(crate::dpapi::crypt(&sealed, ENTROPY, false).unwrap(), plain);
        assert!(crate::dpapi::crypt(&sealed, b"other", false).is_err());
    }

    fn unpaced(answers: Vec<Response>) -> (Client, Arc<Mutex<Vec<Request>>>) {
        let (c, seen) = mock(answers);
        c.limiter.lock().unwrap().unpaced = true;
        (c, seen)
    }
    fn json(value: serde_json::Value) -> Response {
        response(200, &value.to_string(), &[])
    }
    const FILE: &str = "https://api.vrchat.cloud/api/1/file/file_0a1b-2c3d";
    const STORAGE: &str = "https://s3.us-east-1.amazonaws.com/files.vrchat.cloud/file_0a1b-2c3d.4.png?X-Amz-Signature=abc";
    const STORAGE_SIGNATURE: &str = "https://s3.us-east-1.amazonaws.com/files.vrchat.cloud/file_0a1b-2c3d.4.sig?X-Amz-Signature=def";
    /// What VRChat answers to replacing avatar `avtr_a`'s picture (version 3 of its file) with a fourth version.
    fn avatar_upload_answers() -> Vec<Response> {
        vec![
            json(serde_json::json!({"id":"avtr_a","name":"Mine","authorId":"usr_test","imageUrl":format!("{FILE}/3/file")})),
            json(
                serde_json::json!({"id":"file_0a1b-2c3d","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":0,"status":"complete"},{"version":3,"status":"complete"}]}),
            ),
            json(
                serde_json::json!({"id":"file_0a1b-2c3d","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":3,"status":"complete"},{"version":4,"status":"waiting"}]}),
            ),
            json(serde_json::json!({ "url": STORAGE })),
            // The storage's own cookie is never taken.
            response(200, "", &["auth=from-storage"]),
            response(200, "{}", &[]),
            json(serde_json::json!({ "url": STORAGE_SIGNATURE })),
            response(200, "", &[]),
            response(200, "{}", &[]),
            json(serde_json::json!({"id":"file_0a1b-2c3d","versions":[{"version":3,"status":"complete"},{"version":4,"status":"complete"}]})),
            json(
                serde_json::json!({"id":"avtr_a","name":"Mine","authorId":"usr_test","imageUrl":format!("{FILE}/4/file"),"thumbnailImageUrl":"https://api.vrchat.cloud/api/1/image/file_0a1b-2c3d/4/256"}),
            ),
        ]
    }
    #[test]
    fn replacing_a_picture_adds_a_version_uploads_both_parts_and_points_the_avatar_at_it() {
        let png = b"not a real PNG, any bytes do: ".repeat(150);
        let (c, seen) = unpaced(avatar_upload_answers());
        let client = ClientLock::new(c);
        let mut steps = vec![];
        let replaced = replace_image(&client, "avtr_a", &png, |s| steps.push(s)).unwrap();
        assert_eq!(replaced.image_url, format!("{FILE}/4/file"));
        assert_eq!(replaced.thumbnail_image_url, "https://api.vrchat.cloud/api/1/image/file_0a1b-2c3d/4/256");
        assert_eq!(steps, [Step::Checking, Step::Preparing, Step::Uploading, Step::Signing, Step::Processing, Step::Saving]);
        let seen = seen.lock().unwrap();
        let calls: Vec<String> = seen.iter().map(|r| format!("{} {}", r.method, r.url)).collect();
        assert_eq!(
            calls,
            [
                format!("GET {BASE}/avatars/avtr_a"),
                format!("GET {FILE}"),
                format!("POST {FILE}"),
                format!("PUT {FILE}/4/file/start"),
                format!("PUT {STORAGE}"),
                format!("PUT {FILE}/4/file/finish"),
                format!("PUT {FILE}/4/signature/start"),
                format!("PUT {STORAGE_SIGNATURE}"),
                format!("PUT {FILE}/4/signature/finish"),
                format!("GET {FILE}"),
                format!("PUT {BASE}/avatars/avtr_a"),
            ]
        );
        let body = |i: usize| serde_json::from_str::<serde_json::Value>(seen[i].body.as_deref().unwrap()).unwrap();
        let sig = signature(&png);
        assert_eq!(
            body(2),
            serde_json::json!({"fileMd5": md5_base64(&png), "fileSizeInBytes": png.len(), "signatureMd5": md5_base64(&sig), "signatureSizeInBytes": sig.len()})
        );
        assert_eq!(body(5), serde_json::json!({"maxParts": "0", "nextPartNumber": "0"}));
        assert_eq!(body(8), body(5));
        assert_eq!(body(10), serde_json::json!({"id": "avtr_a", "imageUrl": format!("{FILE}/4/file")}));
        // The storage gets the bytes alone, typed and with their MD5; never a cookie or a credential.
        for (r, bytes, mime) in [(&seen[4], &png[..], "image/png"), (&seen[7], &sig[..], "application/x-rsync-signature")] {
            let u = r.upload.as_ref().unwrap();
            assert!(r.cookie.is_empty() && r.basic.is_none() && r.body.is_none());
            assert_eq!((u.mime, u.md5.as_str(), &u.bytes[..]), (mime, md5_base64(bytes).as_str(), bytes));
        }
        assert!(seen.iter().filter(|r| r.upload.is_none()).all(|r| r.cookie == "auth=mock-session" && r.basic.is_none()));
        let c = client.lock().unwrap();
        assert_eq!(c.cookies.auth, "mock-session");
        assert_eq!(c.caches.locked().avatars["avtr_a"].1.image_url, format!("{FILE}/4/file"));
    }
    #[test]
    fn someone_elses_avatar_is_refused_before_anything_is_sent() {
        let (c, seen) = unpaced(vec![json(serde_json::json!({"id":"avtr_a","name":"Theirs","authorId":"usr_other","imageUrl":format!("{FILE}/1/file")}))]);
        let client = ClientLock::new(c);
        assert_eq!(replace_image(&client, "avtr_a", b"picture", |_| {}), Err(Error::NotYours));
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert_eq!(replace_image(&client, "usr_test", b"picture", |_| {}), Err(Error::NotFound));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
    #[test]
    fn a_file_left_unfinished_gets_a_new_file_and_a_foreign_storage_address_gets_nothing() {
        let (c, seen) = unpaced(vec![
            json(serde_json::json!({"id":"wrld_a","name":"Moon","authorId":"usr_test","imageUrl":format!("{FILE}/2/file")})),
            json(serde_json::json!({"id":"file_0a1b-2c3d","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":2,"status":"waiting"}]})),
            json(serde_json::json!({"id":"file_new","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":0,"status":"complete"}]})),
            json(
                serde_json::json!({"id":"file_new","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":0,"status":"complete"},{"version":1,"status":"waiting"}]}),
            ),
            json(serde_json::json!({"url": "https://uploads.example.com/file_new.png"})),
            // Cleanup of the newly created unfinished file container.
            response(200, "{}", &[]),
        ]);
        let client = ClientLock::new(c);
        assert_eq!(replace_image(&client, "wrld_a", b"picture", |_| {}), Err(Error::UnsafeUrl));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 6);
        assert_eq!(seen[0].url, format!("{BASE}/worlds/wrld_a"));
        assert_eq!((seen[2].method, seen[2].url.as_str()), ("POST", format!("{BASE}/file").as_str()));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(seen[2].body.as_deref().unwrap()).unwrap(),
            serde_json::json!({"name": "World - Moon - Image", "mimeType": "image/png", "extension": ".png"})
        );
        assert_eq!(seen[3].url, format!("{BASE}/file/file_new"));
        assert_eq!(seen[4].url, format!("{BASE}/file/file_new/1/file/start"));
        assert_eq!((seen[5].method, seen[5].url.as_str()), ("DELETE", format!("{BASE}/file/file_new").as_str()));
    }
    #[test]
    fn an_upload_failure_on_an_existing_file_cleans_up_only_the_unfinished_version() {
        let (c, seen) = unpaced(vec![
            json(serde_json::json!({"id":"avtr_a","name":"Mine","authorId":"usr_test","imageUrl":format!("{FILE}/3/file")})),
            json(serde_json::json!({"id":"file_0a1b-2c3d","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":3,"status":"complete"}]})),
            json(serde_json::json!({"id":"file_0a1b-2c3d","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":3,"status":"complete"},{"version":4,"status":"waiting"}]})),
            json(serde_json::json!({ "url": STORAGE })),
            response(503, "", &[]),
            response(200, "{}", &[]),
        ]);
        let client = ClientLock::new(c);
        assert_eq!(replace_image(&client, "avtr_a", b"picture", |_| {}), Err(Error::Unavailable));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 6);
        assert_eq!((seen[5].method, seen[5].url.as_str()), ("DELETE", format!("{FILE}/4").as_str()));
    }
    #[test]
    fn a_signature_or_processing_failure_cleans_up_the_unfinished_file_or_version() {
        // Signature PUT failure on a newly created file -> DELETE /file/file_new
        let (c, seen) = unpaced(vec![
            json(serde_json::json!({"id":"avtr_a","name":"Mine","authorId":"usr_test","imageUrl":""})),
            json(serde_json::json!({"id":"file_new","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":0,"status":"complete"}]})),
            json(serde_json::json!({"id":"file_new","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":0,"status":"complete"},{"version":1,"status":"waiting"}]})),
            json(serde_json::json!({ "url": STORAGE })),
            response(200, "", &[]),
            response(200, "{}", &[]),
            json(serde_json::json!({ "url": STORAGE_SIGNATURE })),
            response(403, "", &[]),
            response(200, "{}", &[]),
        ]);
        let client = ClientLock::new(c);
        assert_eq!(replace_image(&client, "avtr_a", b"picture", |_| {}), Err(Error::Upload));
        let seen = seen.lock().unwrap();
        assert_eq!((seen.last().unwrap().method, seen.last().unwrap().url.as_str()), ("DELETE", format!("{BASE}/file/file_new").as_str()));

        // Processing failure on an existing file -> DELETE /file/{id}/4
        let (c2, seen2) = unpaced(vec![
            json(serde_json::json!({"id":"avtr_a","name":"Mine","authorId":"usr_test","imageUrl":format!("{FILE}/3/file")})),
            json(serde_json::json!({"id":"file_0a1b-2c3d","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":3,"status":"complete"}]})),
            json(serde_json::json!({"id":"file_0a1b-2c3d","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":3,"status":"complete"},{"version":4,"status":"waiting"}]})),
            json(serde_json::json!({ "url": STORAGE })),
            response(200, "", &[]),
            response(200, "{}", &[]),
            json(serde_json::json!({ "url": STORAGE_SIGNATURE })),
            response(200, "", &[]),
            response(200, "{}", &[]),
            json(serde_json::json!({"id":"file_0a1b-2c3d","versions":[{"version":3,"status":"complete"},{"version":4,"status":"error"}]})),
            response(200, "{}", &[]),
        ]);
        let client2 = ClientLock::new(c2);
        assert_eq!(replace_image(&client2, "avtr_a", b"picture", |_| {}), Err(Error::InvalidResponse));
        let seen2 = seen2.lock().unwrap();
        assert_eq!((seen2.last().unwrap().method, seen2.last().unwrap().url.as_str()), ("DELETE", format!("{FILE}/4").as_str()));
    }
    #[test]
    fn cleanup_is_skipped_when_rate_limited_and_after_saving() {
        let (c, seen) = unpaced(vec![
            json(serde_json::json!({"id":"avtr_a","name":"Mine","authorId":"usr_test","imageUrl":format!("{FILE}/3/file")})),
            json(serde_json::json!({"id":"file_0a1b-2c3d","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":3,"status":"complete"}]})),
            json(serde_json::json!({"id":"file_0a1b-2c3d","ownerId":"usr_test","mimeType":"image/png","versions":[{"version":3,"status":"complete"},{"version":4,"status":"waiting"}]})),
            Response { status: 429, cookies: vec![], retry_after: Some("10".into()), location: None, body: vec![] },
        ]);
        let client = ClientLock::new(c);
        assert!(matches!(replace_image(&client, "avtr_a", b"picture", |_| {}), Err(Error::RateLimited(_))));
        assert_eq!(seen.lock().unwrap().len(), 4);
    }
    #[test]
    fn a_revoked_grant_stops_an_upload_at_its_next_step() {
        let (c, seen) = unpaced(avatar_upload_answers());
        let gate = c.allowed.clone();
        let client = ClientLock::new(c);
        let result = replace_image(&client, "avtr_a", b"picture", |s| {
            if s == Step::Signing {
                gate.revoke();
            }
        });
        assert_eq!(result, Err(Error::Disabled));
        // The avatar, its file, the version, then the picture's start, upload and finish; the signature never starts.
        assert_eq!(seen.lock().unwrap().len(), 6);
    }
    #[test]
    fn ownership_compares_the_author_with_the_session_and_is_cached() {
        let (mut c, seen) = unpaced(vec![
            json(serde_json::json!({"id":"avtr_a","name":"A","authorId":"usr_test"})),
            json(serde_json::json!({"id":"wrld_b","name":"B","authorId":"usr_other"})),
            response(404, "", &[]),
            json(serde_json::json!({"id":"avtr_c","name":"C"})),
        ]);
        assert_eq!(c.owns("avtr_a"), Ok(true));
        assert_eq!(c.owns("avtr_a"), Ok(true));
        assert_eq!(c.owns("wrld_b"), Ok(false));
        assert_eq!(c.owns("wrld_gone"), Ok(false));
        assert_eq!(c.owns("avtr_c"), Ok(false));
        assert_eq!(c.owns("usr_test"), Ok(false));
        assert_eq!(seen.lock().unwrap().len(), 4);
        c.allowed.revoke();
        assert_eq!(c.owns("avtr_a"), Err(Error::Disabled));
    }
    #[test]
    fn storage_addresses_and_file_ids_are_read_strictly() {
        for ok in [STORAGE, "https://files.vrchat.cloud.s3.amazonaws.com/a.png?sig=1", "https://files.vrchat.cloud/upload/a"] {
            assert!(upload_url_allowed(ok), "{ok}");
        }
        for bad in [
            "http://s3.amazonaws.com/a",
            "https://amazonaws.com.evil.com/a",
            "https://s3.amazonaws.com:8443/a",
            "https://user@s3.amazonaws.com/a",
            "https://api.orbiters.cc/a",
            "not a url",
        ] {
            assert!(!upload_url_allowed(bad), "{bad}");
        }
        assert_eq!(file_id(&format!("{FILE}/3/file")), Some("file_0a1b-2c3d"));
        assert_eq!(file_id("https://api.vrchat.cloud/api/1/image/file_ab-12/1/256?x=1"), Some("file_ab-12"));
        assert_eq!(file_id("https://files.vrchat.cloud/thumbnails/x.png"), None);
        assert_eq!(file_id("https://api.vrchat.cloud/api/1/file/file_../1/file"), None);
    }
    /// A deterministic input, also given to the Python reference that produced the expected values below
    /// (`hashlib.blake2b(digest_size=32)`, `hashlib.md5`, and librsync.net's `Rollsum.Update` and signature writer
    /// transcribed).
    fn pattern(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 13) as u8).collect()
    }
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
    #[test]
    fn blake2b_256_and_md5_match_the_reference() {
        assert_eq!(hex(&blake2b_256(b"")), "0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8");
        assert_eq!(hex(&blake2b_256(b"abc")), "bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319");
        assert_eq!(hex(&blake2b_256(&pattern(128))), "e72160789c9e7f92097993129753cf19d63dd5e7e7a752a5900a45d7077a25b9");
        assert_eq!(hex(&blake2b_256(&pattern(129))), "170c01ceb5d6879b5f1ac36b5639dc80b276b79ba74b1db650c3c2b380163eba");
        assert_eq!(hex(&blake2b_256(&pattern(1000))), "a2475af68dc9c424af64e8703b88e465ead7f959ecd11fff50871d8a41f2a981");
        assert_eq!(md5_base64(b""), "1B2M2Y8AsgTpgAmY7PhCfg==");
        assert_eq!(md5_base64(b"abc"), "kAFQmDzST7DWlj99KOF/cg==");
        assert_eq!(md5_base64(b"The quick brown fox jumps over the lazy dog"), "nhB9nTcrtoJr2B01QqQZ1g==");
        // Around the padding's boundaries.
        for (n, md5) in
            [(55, "7jz+ubOTNhC0cycSxUFNyw=="), (56, "29Hc00Nb4aGlImKkspIqPw=="), (64, "rwPnqjfSUQYYOq1oMXGTvw=="), (119, "q1UULBvJk301vBXwUsy6fQ==")]
        {
            assert_eq!(md5_base64(&pattern(n)), md5, "{n} bytes");
        }
        assert_eq!(md5_base64(&pattern(5000)), "ECX7OHPPxsGEXJLtiZPZtQ==");
    }
    #[test]
    fn signatures_have_librsync_nets_layout_and_sums() {
        assert_eq!(rollsum(&pattern(5)), 0x025d00e1);
        assert_eq!(rollsum(&pattern(2048)), 0x6fc6ef29);
        assert_eq!(hex(&signature(&pattern(5))), "727301370000080000000020025d00e19cb9287b8139d67f72ec9d9486d820743163e5f4128f394b8368666aee839b9f");
        // Length and MD5 of whole signatures, for inputs around the block boundaries.
        for (n, len, md5) in [
            (0, 12, "wFTc7oMFDcoZnqdLNiwHBw=="),
            (1, 48, "C/T4GyLdmTdktnl/gji4tQ=="),
            (3, 48, "URpkolLJ8oy/1hyLsJ7OnA=="),
            (4, 48, "O4EYS7ZbPQRXwTPsCL8YTA=="),
            (2048, 48, "kG3LqRw5Sb9Ne853/PwN/w=="),
            (2049, 84, "TtBd/yvRGSZVXHrJ1JCirw=="),
            (5000, 120, "WT6uuGuLWfJdEjj8NSTgHA=="),
        ] {
            let s = signature(&pattern(n));
            assert_eq!((s.len(), md5_base64(&s).as_str()), (len, md5), "{n} bytes");
        }
    }

    fn read_http_request(stream: &mut std::net::TcpStream) -> String {
        use std::io::Read;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut raw = Vec::new();
        let mut chunk = [0u8; 1024];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    raw.extend_from_slice(&chunk[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let head = String::from_utf8_lossy(&raw[..pos]);
                            for line in head.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if raw.len() >= end + content_len {
                            break;
                        }
                    }
                }
            }
        }
        String::from_utf8_lossy(&raw).into_owned()
    }

    #[test]
    fn device_qr_login_local_server_happy_path_backoff_and_session_save() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("orbiters-qr-login-happy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = dir.join(SESSION_FILE);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen_ua = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_paths = Arc::new(Mutex::new(Vec::<String>::new()));
        let (ua_out, paths_out) = (seen_ua.clone(), seen_paths.clone());

        let server = std::thread::spawn(move || {
            let replies: &[(&str, &str, &[&str])] = &[
                ("200 OK", r#"{"deviceCode":"dev_secret_99","verificationUrlComplete":"https://vrchat.com/home/device?userCode=ABCD-EFGH","interval":2,"expiresIn":900}"#, &[]),
                ("400 Bad Request", r#"{"error":{"message":"authorization_pending","status_code":400}}"#, &[]),
                ("400 Bad Request", r#"{"error":{"message":"slow_down","status_code":400}}"#, &[]),
                ("429 Too Many Requests", r#"{"error":{"message":"Too many requests","status_code":429}}"#, &["Retry-After: 1"]),
                ("200 OK", r#"{"user":{"id":"usr_qr_1","displayName":"QrPlayer"}}"#, &["Set-Cookie: auth=authcookie_qr_secret; Path=/; HttpOnly"]),
                ("200 OK", r#"{"id":"usr_qr_1","displayName":"QrPlayer"}"#, &[]),
            ];
            for (status, body, headers) in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let req = read_http_request(&mut stream);
                let first_line = req.lines().next().unwrap_or_default().to_string();
                paths_out.lock().unwrap().push(first_line);
                for line in req.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.eq_ignore_ascii_case("user-agent") {
                            ua_out.lock().unwrap().push(v.trim().to_string());
                        }
                    }
                }
                let extra: String = headers.iter().map(|h| format!("{h}\r\n")).collect();
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
            }
        });

        let gate = Arc::new(Gate::for_duration(Duration::from_secs(60)));
        let mut c = loopback_client_inner(gate.clone(), base, Some(store.clone()));

        let auth = c.start_device_login().unwrap();
        assert_eq!(auth.code(), "dev_secret_99");
        assert_eq!(auth.verification_url(), "https://vrchat.com/home/device?userCode=ABCD-EFGH");
        assert_eq!(auth.interval(), Duration::from_secs(5));
        assert_eq!(auth.expires_in(), Duration::from_secs(300));
        let dbg = format!("{auth:?}");
        assert!(!dbg.contains("dev_secret_99") && !dbg.contains("ABCD-EFGH"), "{dbg}");

        assert_eq!(c.poll_device_login(auth.code()), Ok(DeviceStatus::Pending));
        assert_eq!(c.poll_device_login(auth.code()), Ok(DeviceStatus::SlowDown));
        assert_eq!(next_device_poll_interval(Duration::from_secs(5)), Duration::from_secs(10));
        assert_eq!(next_device_poll_interval(Duration::from_secs(58)), Duration::from_secs(60));
        assert_eq!(c.poll_device_login(auth.code()), Err(Error::RateLimited(Duration::from_secs(1))));
        c.limiter.lock().unwrap().blocked = None;
        assert_eq!(c.poll_device_login(auth.code()), Ok(DeviceStatus::Approved));
        drop(auth);

        let login = c.finish_device_login().unwrap();
        assert!(matches!(login, Login::SignedIn(ref u) if u.id == "usr_qr_1" && u.display_name == "QrPlayer"));
        assert!(c.signed_in());
        assert_eq!(c.signed_in_user_id(), Some("usr_qr_1"));
        assert!(store.is_file(), "DPAPI session saved identically to password sign-in");

        server.join().unwrap();
        assert_eq!(
            *seen_paths.lock().unwrap(),
            vec![
                "POST /auth/device/code HTTP/1.1",
                "POST /auth/device/status HTTP/1.1",
                "POST /auth/device/status HTTP/1.1",
                "POST /auth/device/status HTTP/1.1",
                "POST /auth/device/status HTTP/1.1",
                "GET /auth/user HTTP/1.1",
            ]
        );
        for ua in seen_ua.lock().unwrap().iter() {
            assert!(ua.starts_with("Orbiters-N4N0/"), "real app User-Agent sent: {ua}");
        }
        assert_eq!(call_shape("POST", "https://api.vrchat.cloud/api/1/auth/device/code"), "POST /auth/device/code");
        assert_eq!(call_shape("POST", "https://api.vrchat.cloud/api/1/auth/device/status"), "POST /auth/device/status");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn device_qr_login_handles_two_factor_expiry_denial_and_untrusted_urls() {
        for bad in [
            "http://vrchat.com/home/device?code=1",
            "https://evil.vrchat.com/home/device?code=1",
            "https://vrchat.com:8443/home/device?code=1",
            "https://user@vrchat.com/home/device?code=1",
            "https://vrchat.com/home/device/extra",
            "https://vrchat.com/home/other",
            "https://vrchat.com/home/device?a=1\r\n",
            "",
        ] {
            let body = serde_json::json!({"deviceCode": "d1", "verificationUrlComplete": bad}).to_string();
            assert_eq!(parse_device_login(body.as_bytes()).unwrap_err(), Error::InvalidResponse, "{bad}");
        }

        let (mut c, _) = mock(vec![
            response(200, r#"{"deviceCode":"d1","verificationUrlComplete":"https://vrchat.com/home/device?c=1"}"#, &[]),
            response(400, r#"{"error":{"message":"expired_token","status_code":400}}"#, &[]),
            response(400, r#"{"error":{"message":"access_denied","status_code":400}}"#, &[]),
        ]);
        let auth = c.start_device_login().unwrap();
        assert_eq!(c.poll_device_login(auth.code()), Ok(DeviceStatus::Expired));
        assert_eq!(c.poll_device_login(auth.code()), Ok(DeviceStatus::Denied));

        let (mut c, _) = mock(vec![
            response(200, r#"{"deviceCode":"d2","verificationUrlComplete":"https://vrchat.com/home/device?c=2"}"#, &[]),
            response(200, r#"{"user":{"id":"usr_2fa"}}"#, &["auth=qr_2fa_cookie"]),
            response(200, r#"{"requiresTwoFactorAuth":["totp","otp"]}"#, &[]),
            response(200, r#"{"verified":true}"#, &["twoFactorAuth=ok"]),
            response(200, r#"{"id":"usr_2fa","displayName":"TwoFactorPlayer"}"#, &[]),
        ]);
        let auth = c.start_device_login().unwrap();
        assert_eq!(c.poll_device_login(auth.code()), Ok(DeviceStatus::Approved));
        assert_eq!(c.finish_device_login(), Ok(Login::TwoFactor(vec![TwoFactor::Totp, TwoFactor::Recovery])));
        let done = c.verify(TwoFactor::Totp, "123456").unwrap();
        assert!(matches!(done, Login::SignedIn(u) if u.id == "usr_2fa"));
    }

    /// N3-lock: a slow image/background request or pacing sleep must NOT hold `ClientLock`, so a concurrent foreground
    /// group read (`my_group_permissions` / `my_groups`) ends while the image is still on its way.
    #[test]
    fn slow_request_and_pacing_do_not_starve_concurrent_group_reads() {
        struct SlowImageFastGroups {
            slow_entered: Arc<std::sync::Barrier>,
            /// The image is held until this says so, or its sender is gone.
            release: Mutex<std::sync::mpsc::Receiver<()>>,
        }
        impl Transport for SlowImageFastGroups {
            fn send(&self, r: Request) -> Result<Response> {
                if r.url.contains("files.vrchat.cloud") {
                    self.slow_entered.wait();
                    let _ = self.release.locked().recv();
                    Ok(Response { status: 200, cookies: vec![], retry_after: None, location: None, body: vec![1, 2, 3] })
                } else if r.url.contains("/groups/permissions") {
                    Ok(Response { status: 200, cookies: vec![], retry_after: None, location: None, body: br#"{"grp_00000000-0000-4000-8000-000000000001":["*"]}"#.to_vec() })
                } else {
                    Ok(Response { status: 200, cookies: vec![], retry_after: None, location: None, body: b"[]".to_vec() })
                }
            }
        }
        let slow_entered = Arc::new(std::sync::Barrier::new(2));
        let (mut c, _) = mock(vec![]);
        c.limiter.locked().unpaced = true;
        let (done, release) = std::sync::mpsc::channel();
        c.transport = Arc::new(SlowImageFastGroups { slow_entered: slow_entered.clone(), release: Mutex::new(release) });
        let lock = Arc::new(ClientLock::new(c));
        let source = crate::vrchat_source::Source::new(Some(lock.clone()), None, None);

        std::thread::scope(|s| {
            // Of this scope: a failure below lets the image go too.
            let done = done;
            let bg = s.spawn(|| source.image("https://files.vrchat.cloud/file_test/1/file").unwrap());
            slow_entered.wait();
            let perms = source
                .personal_until("usr_test", || true, Instant::now() + Duration::from_secs(5), |c| Ok(c.my_group_permissions()))
                .unwrap()
                .unwrap();
            let groups = source
                .personal_until("usr_test", || true, Instant::now() + Duration::from_secs(5), |c| Ok(c.my_groups()))
                .unwrap()
                .unwrap();
            assert!(!bg.is_finished(), "the group reads ended while the image was still on its way");
            drop(done);
            assert!(perms.iter().any(|(id, _)| id == "grp_00000000-0000-4000-8000-000000000001"));
            assert!(groups.is_empty());
            assert_eq!(bg.join().unwrap(), vec![1, 2, 3]);
        });

        // Also prove a pacing wait on family "images" does not hold `ClientLock` or block family "groups".
        let (mut c, _) = mock(vec![]);
        let (_, release) = std::sync::mpsc::channel();
        c.transport = Arc::new(SlowImageFastGroups { slow_entered: Arc::new(std::sync::Barrier::new(1)), release: Mutex::new(release) });
        let limiter = Arc::new(Mutex::new(Limiter::default()));
        limiter.locked().next.insert("images", Instant::now() + Duration::from_secs(60));
        c.limiter = limiter.clone();
        let pause = Arc::new(std::sync::Barrier::new(2));
        c.pacing_pause = Some(pause.clone());
        let lock = Arc::new(ClientLock::new(c));
        let source = crate::vrchat_source::Source::new(Some(lock.clone()), None, None);
        std::thread::scope(|s| {
            let bg = s.spawn(|| source.image("https://files.vrchat.cloud/file_test/2/file"));
            // The image waits for its turn, held there.
            pause.wait();
            let perms = source.personal_until("usr_test", || true, Instant::now() + Duration::from_secs(5), |c| Ok(c.my_group_permissions()));
            // Its turn comes, before the read is judged: a failed read must not leave it held.
            limiter.locked().next.remove("images");
            pause.wait();
            let perms = perms.unwrap().unwrap();
            assert!(perms.iter().any(|(id, _)| id == "grp_00000000-0000-4000-8000-000000000001"));
            assert!(bg.join().unwrap().is_ok());
        });
    }

    /// N3-lock: signing out while a slow detached request is mid-flight succeeds immediately, revokes
    /// cookies/caches, and prevents the stale response from writing cookies or cache entries back.
    #[test]
    fn sign_out_mid_flight_revokes_session_and_blocks_stale_writes() {
        struct GatedAvatar {
            in_flight: Arc<std::sync::Barrier>,
            release: Arc<std::sync::Barrier>,
        }
        impl Transport for GatedAvatar {
            fn send(&self, r: Request) -> Result<Response> {
                if r.url.contains("/avatars/") {
                    self.in_flight.wait();
                    self.release.wait();
                    Ok(Response {
                        status: 200,
                        cookies: vec!["auth=stale_refreshed_cookie; HttpOnly".into()],
                        retry_after: None,
                        location: None,
                        body: br#"{"id":"avtr_stale","name":"Stale","authorId":"usr_test"}"#.to_vec(),
                    })
                } else {
                    Ok(Response { status: 200, cookies: vec![], retry_after: None, location: None, body: b"{}".to_vec() })
                }
            }
        }
        let in_flight = Arc::new(std::sync::Barrier::new(2));
        let release = Arc::new(std::sync::Barrier::new(2));
        let (mut c, _) = mock(vec![]);
        c.transport = Arc::new(GatedAvatar { in_flight: in_flight.clone(), release: release.clone() });
        let lock = Arc::new(ClientLock::new(c));
        let source = crate::vrchat_source::Source::new(Some(lock.clone()), None, None);

        std::thread::scope(|s| {
            let slow = s.spawn(|| source.avatar("avtr_stale"));
            in_flight.wait();
            // Judged once the request is let go: a failure must not leave it held.
            let out = lock.try_locked_as("sign_out").map(|mut c| c.sign_out_here().unwrap());
            release.wait();
            assert_eq!(out.expect("sign_out must not block behind in-flight request").removed, Removed::All);
            let res = slow.join().unwrap();
            // Stale detached request saw version change (Unauthorized) and returned None (signed out).
            assert!(res.unwrap().is_none());
        });

        let c = lock.locked();
        assert!(!c.signed_in());
        assert!(c.cookies.auth.is_empty(), "stale Set-Cookie must never be absorbed after sign-out");
        assert!(c.caches.locked().avatars.is_empty(), "stale avatar must never enter cache after sign-out");
    }

    /// N3-lock: `ClientLock` records the active holder name while locked and clears it on drop.
    #[test]
    fn client_lock_records_active_holder_for_timeout_diagnostics() {
        let (c, _) = mock(vec![]);
        let lock = ClientLock::new(c);
        assert_eq!(lock.active_holder(), "none");
        {
            let _guard = lock.locked_as("sign_in_tx");
            assert_eq!(lock.active_holder(), "sign_in_tx");
            assert!(lock.locked_until_as(Instant::now() + Duration::from_millis(10), "waiter").is_none());
            assert_eq!(lock.active_holder(), "sign_in_tx");
        }
        assert_eq!(lock.active_holder(), "none");
    }
}

/// A VRChat device-authorization (QR code) challenge returned by `POST /api/1/auth/device/code`.
/// Both `code` and `url` are overwritten in memory on drop and never appear in `Debug`.
pub struct DeviceLogin {
    code: String,
    url: String,
    interval: Duration,
    expires_in: Duration,
}
impl std::fmt::Debug for DeviceLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DeviceLogin(hidden)") // i18n: not shown (Debug)
    }
}
impl Drop for DeviceLogin {
    fn drop(&mut self) {
        wipe(&mut self.code);
        wipe(&mut self.url);
    }
}
impl DeviceLogin {
    pub fn code(&self) -> &str {
        &self.code
    }
    pub fn verification_url(&self) -> &str {
        &self.url
    }
    pub fn interval(&self) -> Duration {
        self.interval
    }
    pub fn expires_in(&self) -> Duration {
        self.expires_in
    }
}

/// Outcome of polling `POST /api/1/auth/device/status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceStatus {
    Approved,
    Pending,
    SlowDown,
    Expired,
    Denied,
    Failed(String),
}

const DEVICE_POLL_MIN: u64 = 5;
const DEVICE_POLL_MAX: u64 = 60;
const DEVICE_POLL_STEP: u64 = 5;
const DEVICE_TTL_MAX: u64 = 300;

/// Increases a QR sign-in poll delay after VRChat asks to slow down (RFC 8628 `+5 s`, capped at `60 s`).
pub fn next_device_poll_interval(current: Duration) -> Duration {
    (current + Duration::from_secs(DEVICE_POLL_STEP)).min(Duration::from_secs(DEVICE_POLL_MAX))
}

/// Only `https://vrchat.com/home/device` (optional query/fragment, no port, no userinfo, no control bytes).
fn valid_device_url(raw: &str) -> bool {
    if raw.is_empty() || raw.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return false;
    }
    let Some(rest) = raw.strip_prefix("https://") else { return false };
    let (authority, path_and_query) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => return false,
    };
    if authority != "vrchat.com" {
        return false;
    }
    let path = path_and_query.split(['?', '#']).next().unwrap_or("");
    path == "/home/device"
}

fn parse_device_login(body: &[u8]) -> Result<DeviceLogin> {
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| Error::InvalidResponse)?;
    let code = v.get("deviceCode").and_then(|x| x.as_str()).map(str::trim).filter(|s| !s.is_empty()).ok_or(Error::InvalidResponse)?.to_string();
    let url = v.get("verificationUrlComplete").and_then(|x| x.as_str()).filter(|s| valid_device_url(s)).ok_or(Error::InvalidResponse)?.to_string();
    let interval = v.get("interval").and_then(|x| x.as_u64()).unwrap_or(DEVICE_POLL_MIN).clamp(DEVICE_POLL_MIN, DEVICE_POLL_MAX);
    let expires_in = v.get("expiresIn").and_then(|x| x.as_u64()).unwrap_or(DEVICE_TTL_MAX).clamp(1, DEVICE_TTL_MAX);
    Ok(DeviceLogin { code, url, interval: Duration::from_secs(interval), expires_in: Duration::from_secs(expires_in) })
}

fn parse_device_status(status: u16, body: &[u8]) -> DeviceStatus {
    let json: Option<serde_json::Value> = serde_json::from_slice(body).ok();
    if status == 200 && json.as_ref().is_some_and(|v| v.get("user").is_some()) {
        return DeviceStatus::Approved;
    }
    let msg = error_message(body);
    match msg.as_str() {
        "authorization_pending" => DeviceStatus::Pending,
        "slow_down" => DeviceStatus::SlowDown,
        "expired_token" => DeviceStatus::Expired,
        "access_denied" => DeviceStatus::Denied,
        _ if status == 200 => DeviceStatus::Pending,
        _ => DeviceStatus::Failed(Error::Refused(status, msg).to_string()),
    }
}

#[cfg(any(test, feature = "test-support"))]
fn loopback_client_inner(gate: Arc<Gate>, base: String, store: Option<PathBuf>) -> Client {
    struct Loopback(Http, String);
    impl Transport for Loopback {
        fn send(&self, mut r: Request) -> Result<Response> {
            r.url = r.url.replace(BASE, &self.1);
            self.0.send(r)
        }
        // VRChat's storage is the same fake.
        fn download(&self, url: &str, to: &mut dyn std::io::Write, max: u64, progress: &mut dyn FnMut(u64, Option<u64>) -> bool) -> Result<u64> {
            self.0.download_to(&url.replace("https://files.vrchat.cloud", &self.1), to, max, progress)
        }
    }
    let agent = ureq::Agent::config_builder()
        .middleware(crate::origin::guard)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent(user_agent())
        .build()
        .new_agent();
    let mut c = Client::new(gate);
    c.store = store;
    c.recheck_delay = Duration::ZERO;
    c.limiter = Arc::new(Mutex::new(Limiter { unpaced: true, ..Default::default() }));
    c.transport = Arc::new(Loopback(Http(agent), base));
    c
}

/// Real HTTP client pointed at a local loopback fake server for tests (never touches real VRChat or the user's session store).
#[cfg(feature = "test-support")]
pub fn loopback_client(gate: Arc<Gate>, base: String) -> Client {
    loopback_client_inner(gate, base, None)
}

/// A pretend VRChat for another crate's timing tests: each request answered by `answer(method, url)` after `latency`,
/// paced as the real client paces (one request a second per kind), with a saved session's cookie and nobody signed in
/// yet (what a restore starts from). No file, no network.
#[cfg(feature = "test-support")]
pub fn test_server(
    gate: Arc<Gate>,
    latency: Duration,
    answer: impl Fn(&str, &str) -> (u16, serde_json::Value) + Send + Sync + 'static,
) -> (Client, Arc<Mutex<Vec<(String, String)>>>) {
    struct Slow<F> {
        answer: F,
        latency: Duration,
        calls: Arc<Mutex<Vec<(String, String)>>>,
    }
    impl<F: Fn(&str, &str) -> (u16, serde_json::Value) + Send + Sync> Transport for Slow<F> {
        fn send(&self, r: Request) -> Result<Response> {
            std::thread::sleep(self.latency);
            self.calls.lock().unwrap().push((r.method.into(), r.url.clone()));
            let (status, body) = (self.answer)(r.method, &r.url);
            Ok(Response { status, body: body.to_string().into_bytes(), cookies: vec![], retry_after: None, location: None })
        }
    }
    let calls = Arc::new(Mutex::new(vec![]));
    let mut c = Client::new(gate);
    c.store = None;
    c.recheck_delay = Duration::ZERO;
    c.limiter = Arc::new(Mutex::new(Limiter::default()));
    c.cookies.auth = "saved".into();
    c.user = None;
    c.transport = Arc::new(Slow { answer, latency, calls: calls.clone() });
    (c, calls)
}

/// Another crate's test gives the fake session a cookie it can look for afterwards (that it never leaves the service).
#[cfg(feature = "test-support")]
pub fn set_test_cookie(client: &mut Client, auth: &str) {
    client.cookies.auth = auth.into();
}

/// Another crate's test signs the fake in as `user` (through `set_user`: the gate says it too).
#[cfg(feature = "test-support")]
pub fn set_test_user(client: &mut Client, user: &str) {
    client.set_user(Some(User { id: user.into(), display_name: "Pebble".into(), ..Default::default() }));
}

/// Another crate's test keeps the fake's session in a file of its own (made-up bytes), with its copy beside it.
#[cfg(feature = "test-support")]
pub fn set_test_store(client: &mut Client, path: &std::path::Path) {
    client.store = Some(path.to_path_buf());
}

/// A client for another crate's tests: no saved session file, and any HTTP request panics.
#[cfg(feature = "test-support")]
pub fn offline_client(gate: Arc<Gate>) -> Client {
    let (c, _) = test_client(gate, vec![]);
    let mut c = c;
    c.cookies = Cookies::default();
    c.set_user(None);
    c
}

/// In-memory HTTP seam for cross-crate regression tests. No cookies or session files leave this fake.
#[cfg(feature = "test-support")]
pub fn test_client(gate: Arc<Gate>, replies: Vec<(u16, serde_json::Value)>) -> (Client, Arc<Mutex<Vec<(String, String)>>>) {
    struct Fake { replies: Mutex<std::collections::VecDeque<(u16, serde_json::Value)>>, calls: Arc<Mutex<Vec<(String, String)>>> }
    impl Transport for Fake {
        fn send(&self, r: Request) -> Result<Response> {
            self.calls.lock().unwrap().push((r.method.into(), r.url));
            let (status, body) = self.replies.lock().unwrap().pop_front().expect("unexpected HTTP");
            Ok(Response { status, body: body.to_string().into_bytes(), cookies: vec![], retry_after: None, location: None })
        }
    }
    let calls = Arc::new(Mutex::new(vec![]));
    let mut c = Client::new(gate);
    c.store = None;
    c.recheck_delay = Duration::ZERO;
    c.limiter = Arc::new(Mutex::new(Limiter { unpaced: true, ..Default::default() }));
    c.cookies.auth = "fake".into();
    c.set_user(Some(User { id: "usr_test".into(), ..Default::default() }));
    c.transport = Arc::new(Fake { replies: Mutex::new(replies.into()), calls: calls.clone() });
    (c, calls)
}

/// [`test_client`] signed in as `user` (a well-formed `usr_…` id, so that what it reads is that account's).
#[cfg(feature = "test-support")]
pub fn test_client_as(gate: Arc<Gate>, user: &str, replies: Vec<(u16, serde_json::Value)>) -> (Client, Arc<Mutex<Vec<(String, String)>>>) {
    let (mut c, calls) = test_client(gate, replies);
    c.set_user(Some(User { id: user.into(), ..Default::default() }));
    (c, calls)
}

/// What a [`scripted_client`] answers to the next request.
#[cfg(feature = "test-support")]
pub enum Scripted {
    Answer(u16, serde_json::Value),
    /// The request was taken and the connection died before the answer (commit-then-drop).
    Drop,
    /// Runs `then` (the account switching, say) while the request is in flight, then answers.
    During(Box<dyn FnOnce() + Send>, u16, serde_json::Value),
}
/// A request a [`scripted_client`] saw: what was sent, its JSON body, whether it was a form.
#[cfg(feature = "test-support")]
#[derive(Clone, Debug)]
pub struct Sent {
    pub method: String,
    pub url: String,
    pub body: Option<String>,
    pub form: bool,
    /// A picture's upload: its tag and bytes.
    pub upload: Option<(String, Vec<u8>)>,
    /// When it was sent, and when it was answered.
    pub at: Instant,
    pub answered: Option<Instant>,
}
#[cfg(feature = "test-support")]
impl Sent {
    fn of(r: &Request) -> Self {
        let upload = r.form.as_ref().map(|f| (f.fields.iter().find(|(k, _)| *k == "tag").map(|(_, v)| v.clone()).unwrap_or_default(), f.bytes.clone()));
        Self { method: r.method.into(), url: r.url.clone(), body: r.body.clone(), form: r.form.is_some(), upload, at: Instant::now(), answered: None }
    }
}
/// What a [`routed_client`]'s made-up VRChat answers.
#[cfg(feature = "test-support")]
pub enum Routed {
    Answer(u16, serde_json::Value),
    Bytes(u16, Vec<u8>),
    /// The connection died before the answer.
    Drop,
}
/// A client whose every request is answered by `route`, from its own state (`paced`: with the real spacing of requests).
#[cfg(feature = "test-support")]
pub fn routed_client(gate: Arc<Gate>, route: Arc<dyn Fn(&Sent) -> Routed + Send + Sync>, paced: bool) -> (Client, Arc<Mutex<Vec<Sent>>>) {
    struct Fake { route: Arc<dyn Fn(&Sent) -> Routed + Send + Sync>, sent: Arc<Mutex<Vec<Sent>>> }
    impl Transport for Fake {
        fn send(&self, r: Request) -> Result<Response> {
            let sent = Sent::of(&r);
            let at = { let mut s = self.sent.lock().unwrap(); s.push(sent.clone()); s.len() - 1 };
            let routed = (self.route)(&sent);
            if let Some(s) = self.sent.lock().unwrap().get_mut(at) { s.answered = Some(Instant::now()); }
            let (status, body) = match routed {
                Routed::Drop => return Err(Error::Unavailable),
                Routed::Answer(s, b) => (s, b.to_string().into_bytes()),
                Routed::Bytes(s, b) => (s, b),
            };
            Ok(Response { status, body, cookies: vec![], retry_after: None, location: None })
        }
    }
    let sent = Arc::new(Mutex::new(vec![]));
    let mut c = Client::new(gate);
    c.store = None;
    c.recheck_delay = Duration::ZERO;
    c.limiter = Arc::new(Mutex::new(Limiter { unpaced: !paced, ..Default::default() }));
    c.cookies.auth = "fake".into();
    // Through `set_user`, so that the gate says who is signed in too (as a real sign-in does).
    c.set_user(Some(User { id: "usr_test".into(), ..Default::default() }));
    c.transport = Arc::new(Fake { route, sent: sent.clone() });
    (c, sent)
}
#[cfg(feature = "test-support")]
impl Client {
    /// The waits VRChat asked for are over.
    pub fn forget_waits(&self) {
        self.limiter.lock().unwrap().blocked = None;
    }
}
/// [`test_client`] that records bodies and can drop a connection after a request. A request past the script is
/// recorded and fails as unreachable (never a panic on a service thread).
#[cfg(feature = "test-support")]
pub fn scripted_client(gate: Arc<Gate>, replies: Vec<Scripted>) -> (Client, Arc<Mutex<Vec<Sent>>>) {
    struct Fake { replies: Mutex<std::collections::VecDeque<Scripted>>, sent: Arc<Mutex<Vec<Sent>>> }
    impl Transport for Fake {
        fn send(&self, r: Request) -> Result<Response> {
            self.sent.lock().unwrap().push(Sent::of(&r));
            let next = self.replies.lock().unwrap().pop_front();
            let (status, body) = match next {
                None | Some(Scripted::Drop) => return Err(Error::Unavailable),
                Some(Scripted::Answer(s, b)) => (s, b),
                Some(Scripted::During(then, s, b)) => {
                    then();
                    (s, b)
                }
            };
            Ok(Response { status, body: body.to_string().into_bytes(), cookies: vec![], retry_after: None, location: None })
        }
    }
    let sent = Arc::new(Mutex::new(vec![]));
    let mut c = Client::new(gate);
    c.store = None;
    c.recheck_delay = Duration::ZERO;
    c.limiter = Arc::new(Mutex::new(Limiter { unpaced: true, ..Default::default() }));
    c.cookies.auth = "fake".into();
    c.user = Some(User { id: "usr_test".into(), ..Default::default() });
    c.transport = Arc::new(Fake { replies: Mutex::new(replies.into()), sent: sent.clone() });
    (c, sent)
}
