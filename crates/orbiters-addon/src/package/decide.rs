//! What the app makes of one event: an answer of the server's, the last byte of a download, a start, the clock. Pure: what is kept
//! on this computer ([`State`]), what is only ever in memory ([`Memory`]), and what is to be done ([`Outcome`]). The contract with
//! the server is the server's; its vectors are this crate's tests.

use super::documents::{open_manifest, open_policy, version, Environment, Keys, Manifest, Platform, Policy};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};

/// A clock this much before a time already seen is a correction; more is refused.
const CLOCK_TOLERANCE_MS: i64 = 120_000;
/// How long what runs goes on without a good answer, at most.
const MOST_OFFLINE_S: u64 = 300;

/// This app, as a package has to fit it.
#[derive(Clone, Debug)]
pub struct Here {
    pub environment: Environment,
    pub platform: Platform,
    pub protocol: u32,
    pub keys: Keys,
}

/// The accepted policy: the one of the highest epoch, and whether its end was seen.
#[derive(Clone, Debug, PartialEq)]
pub struct Accepted {
    pub epoch: u32,
    pub generation: u32,
    pub digest: String,
    pub value: Policy,
    /// Base64 of the signed file.
    pub signed: String,
    pub ended: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Highest {
    pub version: String,
    pub sequence: u32,
    pub package_digest: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub package_digest: String,
    /// Base64 of its signed manifest, kept with it.
    pub manifest: String,
}

/// What is kept on this computer, for this environment: written before it is acted on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub policy: Option<Accepted>,
    /// The highest time a policy was accepted at (Unix milliseconds).
    pub seen: i64,
    /// The highest package ever installed.
    pub highest: Option<Highest>,
    pub installed: Option<Installed>,
}

/// A package offered, and whether all of it was fetched and verified.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub package_digest: String,
    pub manifest: String,
    pub verified: bool,
}

/// What is never written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    /// The last good answer, on the monotonic clock (milliseconds).
    pub good: Option<i64>,
    pub pending: Option<Pending>,
    pub running: bool,
}

/// An answer of the manifest route: its status, and its body when it was JSON.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub body: Option<serde_json::Value>,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// The manifest route answered (`None`: it could not be reached).
    Answer(Option<Answer>),
    /// Every file of that package was fetched, unpacked and verified in its staging folder.
    Verified(String),
    /// The add-on is to run.
    Start,
    /// Time passes.
    Check,
    Cancel,
    SignedOut,
    /// The computer slept.
    Sleep,
    /// The app started: nothing is in memory.
    Restart,
    /// What is kept was lost or spoilt; the manifest kept beside the installed files, when there is one.
    StateLost { kept: Option<String> },
}

/// What is to be done.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// The add-on may be running.
    pub run: bool,
    /// That package is offered: it is fetched, if it is wanted.
    pub download: Option<String>,
    /// That package is the installed one from here on: its files are put in place.
    pub install: Option<String>,
    /// The manifest route is asked first.
    pub ask: bool,
}

/// A package this app may have at all.
struct Found {
    digest: String,
    manifest: Manifest,
}

impl Here {
    /// The package a signed manifest names, when it is of this app's environment, platform and protocol.
    fn package(&self, signed: &str) -> Option<Found> {
        let opened = open_manifest(&STANDARD.decode(signed).ok()?, &self.keys)?;
        let m = &opened.value;
        let fits = m.environment == self.environment && m.platform == self.platform && (m.host_protocol.min..=m.host_protocol.max).contains(&self.protocol);
        fits.then_some(Found { digest: opened.digest, manifest: opened.value })
    }

    fn named(&self, digest: &str, signed: &str) -> Option<Found> {
        self.package(signed).filter(|f| f.digest == digest)
    }

    /// The manifest of the package installed, as it passes its signature now, and fits.
    pub fn installed(&self, state: &State) -> Option<Manifest> {
        state.installed.as_ref().and_then(|i| self.named(&i.package_digest, &i.manifest)).map(|f| f.manifest)
    }

    /// The manifest of the package offered.
    pub fn pending(&self, memory: &Memory) -> Option<Manifest> {
        memory.pending.as_ref().and_then(|p| self.named(&p.package_digest, &p.manifest)).map(|f| f.manifest)
    }

    /// The package installed may run under the accepted policy at `now`, whoever answered last.
    pub fn allowed(&self, state: &State, now: i64) -> bool {
        state.installed.as_ref().and_then(|i| self.named(&i.package_digest, &i.manifest)).is_some_and(|f| self.permitted(state, &f, clock_of(state, now)))
    }

    fn permitted(&self, state: &State, found: &Found, clock: Option<i64>) -> bool {
        let (Some(accepted), Some(clock)) = (&state.policy, clock) else { return false };
        let policy = &accepted.value;
        let mut digests = found.manifest.files.iter().map(|f| &f.sha256).chain([&found.digest]);
        let least = policy.minimum_versions.of(self.platform).and_then(|v| version(v));
        !accepted.ended
            && policy.current(clock)
            && !policy.disabled
            && policy.allowed.of(self.platform).is_some_and(|list| list.contains(&found.digest))
            && !digests.any(|d| policy.revoked.contains(d))
            && least.is_none_or(|least| version(&found.manifest.version).is_some_and(|v| v >= least))
    }

    /// Takes the policy of an answer, if it may follow the one there is: its manifest then.
    fn accept(&self, state: &mut State, body: &serde_json::Value, now: i64) -> Option<Option<String>> {
        let text = |name: &str| body.get(name).and_then(|v| v.as_str());
        let manifest = match body.get("manifest")? {
            serde_json::Value::Null => None,
            serde_json::Value::String(text) => Some(text.clone()),
            _ => return None,
        };
        if text("status")? != "available" || text("platform")? != self.platform.name() {
            return None;
        }
        let signed = text("policy")?;
        let opened = open_policy(&STANDARD.decode(signed).ok()?, &self.keys)?;
        let clock = clock_of(state, now)?;
        let policy = opened.value;
        if policy.environment != self.environment || !policy.current(clock) {
            return None;
        }
        if let Some(known) = &state.policy {
            let same = policy.epoch == known.epoch;
            if policy.epoch < known.epoch || policy.generation < known.generation || (same && (opened.digest != known.digest || known.ended)) {
                return None;
            }
        }
        state.policy = Some(Accepted { epoch: policy.epoch, generation: policy.generation, digest: opened.digest, value: policy, signed: signed.into(), ended: false });
        state.seen = state.seen.max(now);
        Some(manifest)
    }

    /// A good answer: the package it offers is the one fetched, or (fetched and verified before it) the one installed.
    fn offered(&self, state: &mut State, memory: &mut Memory, manifest: Option<String>, now: i64, out: &mut Outcome) {
        let clock = clock_of(state, now);
        let found = manifest.as_ref().and_then(|m| self.package(m)).filter(|f| {
            let newer = match &state.highest {
                None => true,
                Some(high) => version(&f.manifest.version) > version(&high.version) && f.manifest.sequence > high.sequence,
            };
            let again = state.installed.is_none() && state.highest.as_ref().is_some_and(|h| h.package_digest == f.digest);
            (newer || again) && self.permitted(state, f, clock)
        });
        if memory.pending.as_ref().map(|p| &p.package_digest) != found.as_ref().map(|f| &f.digest) {
            memory.pending = None;
        }
        let (Some(found), Some(manifest)) = (found, manifest) else { return };
        if memory.pending.as_ref().is_some_and(|p| p.verified) {
            out.install = Some(found.digest.clone());
            state.installed = Some(Installed { package_digest: found.digest.clone(), manifest });
            state.highest = Some(Highest { version: found.manifest.version, sequence: found.manifest.sequence, package_digest: found.digest });
            memory.pending = None;
        } else if memory.pending.is_none() {
            out.download = Some(found.digest.clone());
            memory.pending = Some(Pending { package_digest: found.digest, manifest, verified: false });
        }
    }
}

/// Why the package a good answer names was not offered to this app ([`Here::refused`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not signed by a key this app believes, or changed since it was signed (or not a manifest at all).
    Signature,
    /// Of the other environment.
    Environment,
    /// For another kind of computer.
    Platform,
    /// For another protocol than this app's.
    Protocol,
    /// Not newer than the one this computer already had.
    Downgrade,
    /// Not allowed by the policy now (not in its list, revoked, under its least version, disabled, over).
    NotAllowed,
}

impl Here {
    /// Why the package `body` (a 200 answer's body, after [`step`] took it) names was not offered: `None` where it names none, where
    /// its policy was not taken, or where the package is offered or is the one installed. Only says; decides nothing.
    pub fn refused(&self, state: &State, memory: &Memory, body: &serde_json::Value, now: i64) -> Option<Refused> {
        let signed = body.get("manifest")?.as_str()?;
        // An answer whose policy was not taken says nothing of its package.
        memory.good?;
        let Some(opened) = STANDARD.decode(signed).ok().and_then(|bytes| open_manifest(&bytes, &self.keys)) else { return Some(Refused::Signature) };
        if memory.pending.as_ref().is_some_and(|p| p.package_digest == opened.digest) || state.installed.as_ref().is_some_and(|i| i.package_digest == opened.digest) {
            return None;
        }
        let m = &opened.value;
        if m.environment != self.environment {
            return Some(Refused::Environment);
        }
        if m.platform != self.platform {
            return Some(Refused::Platform);
        }
        if !(m.host_protocol.min..=m.host_protocol.max).contains(&self.protocol) {
            return Some(Refused::Protocol);
        }
        let found = Found { digest: opened.digest, manifest: opened.value };
        let newer = state.highest.as_ref().is_none_or(|high| version(&found.manifest.version) > version(&high.version) && found.manifest.sequence > high.sequence);
        let again = state.installed.is_none() && state.highest.as_ref().is_some_and(|h| h.package_digest == found.digest);
        if !(newer || again) {
            return Some(Refused::Downgrade);
        }
        (!self.permitted(state, &found, clock_of(state, now))).then_some(Refused::NotAllowed)
    }
}

/// The time it is; `None` while the clock is before a time already seen.
pub fn clock_of(state: &State, now: i64) -> Option<i64> {
    (now >= state.seen - CLOCK_TOLERANCE_MS).then(|| now.max(state.seen))
}

/// What comes of `event` at `now` (Unix milliseconds) and `mono` (the monotonic clock's).
pub fn step(here: &Here, state: &mut State, memory: &mut Memory, event: &Event, now: i64, mono: i64) -> Outcome {
    let mut out = Outcome::default();
    match event {
        Event::Restart | Event::Sleep | Event::SignedOut => *memory = Memory::default(),
        Event::Cancel => memory.pending = None,
        Event::StateLost { kept } => {
            let was = kept.as_ref().and_then(|kept| {
                let opened = open_manifest(&STANDARD.decode(kept).ok()?, &here.keys)?;
                let (version, sequence) = (opened.value.version, opened.value.sequence);
                Some((Highest { version, sequence, package_digest: opened.digest.clone() }, Installed { package_digest: opened.digest, manifest: kept.clone() }))
            });
            let (highest, installed) = was.unzip();
            *state = State { policy: None, seen: 0, highest, installed };
            *memory = Memory::default();
        }
        Event::Verified(digest) => {
            if let Some(pending) = memory.pending.as_mut().filter(|p| p.package_digest == *digest) {
                pending.verified = true;
                out.ask = true;
            }
        }
        Event::Answer(Some(Answer { status: 401 | 403 | 404, .. })) => {
            memory.good = None;
            memory.pending = None;
        }
        Event::Answer(Some(Answer { status: 200, body: Some(body) })) => {
            if let Some(manifest) = here.accept(state, body, now) {
                memory.good = Some(mono);
                here.offered(state, memory, manifest, now, &mut out);
            }
        }
        Event::Answer(_) | Event::Start | Event::Check => {}
    }
    // The end of a policy, once seen, stays.
    let latest = now.max(state.seen);
    if let Some(policy) = state.policy.as_mut().filter(|p| p.value.over(latest)) {
        policy.ended = true;
    }
    let age = memory.good.map(|good| mono - good).filter(|age| *age >= 0);
    let (offline, recheck) = state.policy.as_ref().map_or((0, 0), |p| (p.value.offline_seconds.min(MOST_OFFLINE_S), p.value.recheck_after_seconds));
    let may = age.is_some_and(|age| age < offline as i64 * 1000) && here.allowed(state, now);
    // A start needs a good answer no older than the policy's interval; what runs goes on within the offline time.
    let starts = may && age.is_some_and(|age| age <= recheck as i64 * 1000);
    let start = matches!(event, Event::Start);
    out.ask |= state.installed.is_some() && start && !starts;
    memory.running = may && (memory.running || ((start || matches!(event, Event::Answer(_))) && starts));
    out.run = memory.running;
    out
}
