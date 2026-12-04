//! Linking the VRChat account played on this computer to the Orbiters member signed in (b1203, Enzo 2026-12-03: "if the
//! user is logged in Orbiters N4N0 on his orbiters account and it detects the account that he's playing with on vrchat, it
//! will show a popup and a section on the Home tab … Make the linking immediate if they click yes").
//!
//! The account played: the account of the person's own VRChat followed here, as the roster of games knows it for certain
//! (its own log names the user id: `controller/vrchats.rs`); a game an agent drives through the bridge, a game on another
//! device, a game whose account is not certain (or that two logs name) is never offered (review L10). The account of this
//! app's own VRChat session alone is offered only in Settings, as an explicit action. When it is not linked to the member:
//! Home's section, and once per account (per member, on this computer) a popup; "Don't ask again for this account" ends
//! both for it. Yes links at once: Orbiters stores the link as the app's claim (contracts `Docs/vrchat-links.md`). When the
//! app holds a VRChat session of that very account, the same press also proves it: Orbiters gives a challenge for this
//! member and that account, that session sends a friend request (or an invite request) to Orbiters' VRChat account
//! (`Client::link_proof`), and its id answers the challenge. Nothing is sent from a VRChat account without the person's
//! press. What a press acts on is looked at again when it runs, never taken from what was seen before. A claim never
//! takes an account linked to another member: the person is told, and proving it here moves it.
//!
//! One loop thread does everything (reads, presses), so presses and reads never race; the snapshot carries
//! [`Status`]. The decisions are plain functions over a [`Remote`] (Orbiters and the VRChat session), tested with fakes.

use super::rest::Part;
use super::Shared;
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_core::vrchat_links::{self as links, Accounts};
pub use crate::parts::vrchat_link::{Ask, Offer, Said, Status, Unread};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How often the list is read while nothing changes (a link made on the website shows within this).
const EVERY: Duration = Duration::from_secs(5 * 60);
/// How often the gate is asked again.
const GATE_EVERY: Duration = Duration::from_secs(30 * 60);
/// The longest wait after reads that failed.
const AFTER_FAILURES_MOST: Duration = Duration::from_secs(30 * 60);
/// How often a server without linked accounts is asked again: the card updates itself soon after it gains them (b1203).
const NOT_OFFERED_EVERY: Duration = Duration::from_secs(2 * 60);

/// What a failed read of the list means, for its own line (b1203).
pub(crate) fn unread_of(e: &anyhow::Error) -> Unread {
    match e.downcast_ref::<orbiters_core::account::ApiError>() {
        // A 401 (or 425) here while the app's own account check succeeds is no sign-out: a server without the route
        // answers it from the website-only /age-verification router, and a server that knows the route did, to a
        // credential shared with the Unity tools (b1203 link-401). Whether the member is still signed in is the account
        // check's to say (Settings' Orbiters account card); this card never asks them to sign in again.
        Some(a) if matches!(a.status, 401 | 404 | 425) => Unread::NotOffered,
        Some(a) if a.status >= 500 => Unread::Unreachable,
        Some(a) => Unread::Refused { message: a.message.clone() },
        // No answer at all: the network, a timeout, a proxy.
        None => Unread::Unreachable,
    }
}
/// A proof is looked for this many times (VRChat's list can lag a few seconds behind the send).
const PROOF_TRIES: u32 = 4;
const PROOF_PAUSE: Duration = Duration::from_secs(3);

/// What Orbiters and this app's VRChat session are asked (the real one below; fakes in the tests).
pub(crate) trait Remote {
    fn open(&self) -> anyhow::Result<bool>;
    fn accounts(&self) -> anyhow::Result<Accounts>;
    fn claim(&self, vrchat_id: &str, name: &str) -> anyhow::Result<Accounts>;
    /// A challenge for proving `vrchat_id` with this app's session of it.
    fn challenge(&self, vrchat_id: &str) -> anyhow::Result<links::Challenge>;
    fn prove(&self, challenge: &str, notification: &str) -> anyhow::Result<Accounts>;
    fn primary(&self, vrchat_id: &str) -> anyhow::Result<()>;
    fn remove(&self, vrchat_id: &str) -> anyhow::Result<()>;
    /// "Report a problem with this link" (a case for Orbiters staff).
    fn report(&self, vrchat_id: &str) -> anyhow::Result<()>;
    /// This app's VRChat session, when it is `vrchat_id`, sends its proof to Orbiters' VRChat account `to`: the id VRChat
    /// gave it. None: no session of that account here.
    fn send_proof(&self, vrchat_id: &str, to: &str) -> Option<anyhow::Result<String>>;
    fn pause(&self, d: Duration);
}

/// The accounts asked about once, and the ones never to ask about, per member (`server|member id`), on this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Asked {
    #[serde(default)]
    pub popped: BTreeSet<String>,
    #[serde(default)]
    pub never: BTreeSet<String>,
}

pub(crate) fn store_path() -> PathBuf {
    orbiters_core::paths::local_data_root().join("vrchat-link-asked.json")
}

pub(crate) fn read_store(path: &Path) -> BTreeMap<String, Asked> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Written whole (a temporary file, then renamed over): a crash leaves the old one or the new one.
pub(crate) fn write_store(path: &Path, store: &BTreeMap<String, Asked>) {
    let Ok(bytes) = serde_json::to_vec_pretty(store) else { return };
    let tmp = path.with_extension("json.tmp");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).or_log("the VRChat link questions could not be kept");
    }
    if std::fs::write(&tmp, bytes).is_ok() {
        std::fs::rename(&tmp, path).or_log("the VRChat link questions could not be kept");
    }
}

/// A VRChat account seen here: (id, name, whether this app's own session is that account).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Playing {
    pub vrchat_id: String,
    pub name: String,
    pub session: bool,
}

/// What a press may act on, looked at from the snapshot: the account played, and this app's own VRChat session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    /// The account of the person's own VRChat followed here, certain by its own log (Home's section, the popup).
    pub played: Option<Playing>,
    /// This app's signed-in VRChat session (Settings' explicit Link, and Confirm).
    pub session: Option<Playing>,
}

/// From the snapshot: the account played is the person's own VRChat's (the one followed, else the only one), driven by
/// them, on this computer, its user id said by its own log for certain (the roster checks the log is that game's, its
/// command line names one profile, nobody signed out since, and no other log names the same account).
pub(crate) fn playing(s: &crate::state::Snapshot) -> Option<Playing> {
    let session = session(s);
    if s.vrchat.remote {
        return None;
    }
    let runs = &s.vrchat.runs;
    let run = runs.iter().find(|r| r.target).or_else(|| (runs.len() == 1).then(|| &runs[0]))?;
    if run.driver != crate::state::VrchatDriverShown::Person || run.signed_out {
        return None;
    }
    let vrchat_id = run.account_id.as_deref().map(str::to_ascii_lowercase).filter(|id| orbiters_core::vrchat_log::is_vrchat_id(id, "usr_"))?;
    let name = run.account.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| vrchat_id.clone());
    let session = session.is_some_and(|p| p.vrchat_id == vrchat_id);
    Some(Playing { vrchat_id, name, session })
}

/// This app's own signed-in VRChat session's account.
fn session(s: &crate::state::Snapshot) -> Option<Playing> {
    let u = s.vrchat_login.user.as_ref()?;
    let vrchat_id = Some(u.id.to_ascii_lowercase()).filter(|id| orbiters_core::vrchat_log::is_vrchat_id(id, "usr_"))?;
    Some(Playing { vrchat_id, name: u.display_name.clone(), session: true })
}

pub(crate) fn seen(s: &crate::state::Snapshot) -> Seen {
    Seen { played: playing(s), session: session(s) }
}

/// The loop's own state, for the member it works for.
#[derive(Default)]
pub(crate) struct Linker {
    pub identity: Option<String>,
    pub accounts: Option<Accounts>,
    pub open: Option<bool>,
    pub open_at: Option<Instant>,
    pub read_at: Option<Instant>,
    pub failures: u32,
    /// Why the last read failed (none after one that succeeded).
    pub unread: Option<Unread>,
    /// "Not now" in this run of the app.
    pub not_now: BTreeSet<String>,
    pub asks: Vec<Ask>,
    pub busy: Option<String>,
    pub said: Option<Said>,
    /// The account (id, name) the last Link or Confirm was about: Home's "Report a problem with this link" names it.
    pub about: Option<(String, String)>,
    /// The last account played: another one is read for at once.
    pub played: Option<String>,
    pub store: Option<PathBuf>,
}

impl Linker {
    /// Another member (or none): nothing of the last one stays.
    pub fn follow(&mut self, identity: Option<String>) -> bool {
        if self.identity == identity {
            return false;
        }
        let store = self.store.take();
        *self = Linker { identity, store, ..Default::default() };
        true
    }

    fn path(&self) -> PathBuf {
        self.store.clone().unwrap_or_else(store_path)
    }

    fn asked(&self) -> Asked {
        self.identity.as_ref().and_then(|i| read_store(&self.path()).remove(i)).unwrap_or_default()
    }

    fn remember(&self, change: impl FnOnce(&mut Asked)) {
        let Some(identity) = &self.identity else { return };
        let path = self.path();
        let mut store = read_store(&path);
        change(store.entry(identity.clone()).or_default());
        write_store(&path, &store);
    }

    /// When the next read is due.
    pub fn due(&self, now: Instant) -> Duration {
        if self.accounts.is_none() && self.failures == 0 {
            return Duration::ZERO;
        }
        let every = match (&self.unread, self.failures) {
            (_, 0) => EVERY,
            (Some(Unread::NotOffered), _) => NOT_OFFERED_EVERY,
            _ => (EVERY / 5 * 2u32.saturating_pow(self.failures.min(6))).min(AFTER_FAILURES_MOST),
        };
        self.read_at.map_or(Duration::ZERO, |at| every.saturating_sub(now.saturating_duration_since(at)))
    }

    /// Reads the gate (when due) and the list.
    pub fn read(&mut self, remote: &dyn Remote, now: Instant) {
        if self.open_at.is_none_or(|at| now.saturating_duration_since(at) >= GATE_EVERY) {
            // An answer that cannot be read keeps what was known (never a closed gate made of an outage).
            if let Ok(open) = remote.open() {
                self.open = Some(open);
                self.open_at = Some(now);
            }
        }
        match remote.accounts() {
            Ok(accounts) => {
                self.accounts = Some(accounts);
                self.failures = 0;
                self.unread = None;
            }
            Err(e) => {
                let unread = unread_of(&e);
                if self.unread.as_ref() != Some(&unread) {
                    // Each change of why, in the log (its kind; Orbiters' words stay on the card).
                    // Its kind in the line's own words (a named value is elided in the log), with Orbiters' status.
                    let status = e.downcast_ref::<orbiters_core::account::ApiError>().map_or(0, |a| a.status);
                    match unread {
                        Unread::NotOffered => orbiters_core::log_info!("VRChat links: the list could not be read: not offered by this server (HTTP {status})", status = status), // i18n: not shown (the log)
                        Unread::Refused { .. } => orbiters_core::log_info!("VRChat links: the list could not be read: refused (HTTP {status})", status = status), // i18n: not shown (the log)
                        Unread::Unreachable => orbiters_core::log_info!("VRChat links: the list could not be read: unreachable (HTTP {status})", status = status), // i18n: not shown (the log)
                    }
                }
                self.unread = Some(unread);
                self.failures += 1;
            }
        }
        self.read_at = Some(now);
    }

    /// What every surface shows, for what is `seen` here.
    pub fn status(&self, seen: &Seen) -> Status {
        let accounts = self.accounts.clone().unwrap_or_default();
        let asked = self.asked();
        let open = self.open == Some(true);
        let room = open && self.accounts.is_some() && accounts.accounts.len() < accounts.max.max(1);
        let offer = seen.played.as_ref().filter(|p| room && accounts.find(&p.vrchat_id).is_none() && !asked.never.contains(&p.vrchat_id) && !self.not_now.contains(&p.vrchat_id)).map(|p| Offer {
            vrchat_id: p.vrchat_id.clone(),
            display_name: p.name.clone(),
            session: p.session,
            popup: !asked.popped.contains(&p.vrchat_id),
        });
        // The session's account, when it is not the one offered: Settings only, and only on the person's press.
        let session_offer = seen.session.as_ref().filter(|p| room && accounts.find(&p.vrchat_id).is_none() && offer.as_ref().is_none_or(|o| o.vrchat_id != p.vrchat_id)).map(|p| Offer {
            vrchat_id: p.vrchat_id.clone(),
            display_name: p.name.clone(),
            session: true,
            popup: false,
        });
        Status {
            read: self.accounts.is_some(),
            open,
            max: accounts.max,
            accounts: accounts.accounts,
            offer,
            session_offer,
            session: seen.session.as_ref().map(|p| p.vrchat_id.clone()),
            busy: self.busy.clone(),
            said: self.said.clone(),
            about: self.about.as_ref().map(|(id, _)| id.clone()),
            // Said only while there is no list to show (a list read before stays, with the next read retried quietly).
            unread: self.unread.clone().filter(|_| self.accounts.is_none()),
        }
    }

    /// One press. `now` looks at what is seen here when the press runs (never what was seen when it was shown): a press on
    /// another account than the one seen now does nothing.
    pub fn press(&mut self, ask: Ask, remote: &dyn Remote, now: &dyn Fn() -> Seen) {
        match ask {
            Ask::Refresh => self.read_at = None,
            Ask::PopupClosed { vrchat_id } => self.remember(|a| {
                a.popped.insert(vrchat_id);
            }),
            Ask::NotNow { vrchat_id } => {
                self.remember(|a| {
                    a.popped.insert(vrchat_id.clone());
                });
                self.not_now.insert(vrchat_id);
            }
            Ask::Never { vrchat_id } => self.remember(|a| {
                a.popped.insert(vrchat_id.clone());
                a.never.insert(vrchat_id);
            }),
            Ask::Link { vrchat_id } => {
                let Some(p) = now().played.filter(|p| p.vrchat_id == vrchat_id) else { return };
                self.remember(|a| {
                    a.popped.insert(vrchat_id.clone());
                });
                self.about = Some((p.vrchat_id.clone(), p.name.clone()));
                self.said = Some(self.link(&p, remote, now));
            }
            Ask::LinkSession { vrchat_id } => {
                let Some(p) = now().session.filter(|p| p.vrchat_id == vrchat_id) else { return };
                self.about = Some((p.vrchat_id.clone(), p.name.clone()));
                self.said = Some(self.link(&p, remote, now));
            }
            Ask::Confirm { vrchat_id } => {
                let Some(p) = now().session.filter(|p| p.vrchat_id == vrchat_id) else { return };
                self.about = Some((p.vrchat_id.clone(), p.name.clone()));
                self.said = Some(match self.proof(&p, remote, now) {
                    Ok(true) => Said::Linked { name: p.name.clone(), proven: true },
                    Ok(false) => Said::Failed { message: orbiters_i18n::tr(NO_PROOF).to_string() },
                    Err(e) => Said::Failed { message: e.to_string() },
                });
            }
            Ask::Unlink { vrchat_id } => {
                let name = self.name_of(&vrchat_id);
                self.said = Some(match remote.remove(&vrchat_id) {
                    Ok(()) => Said::Unlinked { name },
                    Err(e) => Said::Failed { message: e.to_string() },
                });
                self.read_at = None;
            }
            Ask::Report { vrchat_id } => {
                let name = self.about.as_ref().filter(|(id, _)| *id == vrchat_id).map(|(_, n)| n.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| self.name_of(&vrchat_id));
                self.said = Some(match remote.report(&vrchat_id) {
                    Ok(()) => Said::Reported { name },
                    Err(e) => Said::Failed { message: e.to_string() },
                });
                // Reported once: the button goes with it.
                self.about = None;
            }
            Ask::Primary { vrchat_id } => {
                if let Err(e) = remote.primary(&vrchat_id) {
                    self.said = Some(Said::Failed { message: e.to_string() });
                }
                self.read_at = None;
            }
        }
    }

    fn name_of(&self, vrchat_id: &str) -> String {
        self.accounts.as_ref().and_then(|a| a.find(vrchat_id)).map(|a| a.display_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| vrchat_id.to_string())
    }

    /// Yes: the claim links at once; with this app's session of the account, the proof follows in the same press (and is
    /// what moves an account linked to someone else).
    fn link(&mut self, p: &Playing, remote: &dyn Remote, now: &dyn Fn() -> Seen) -> Said {
        match remote.claim(&p.vrchat_id, &p.name) {
            Ok(accounts) => {
                self.accounts = Some(accounts);
                let proven = p.session && self.proof(p, remote, now).unwrap_or(false);
                Said::Linked { name: p.name.clone(), proven }
            }
            Err(e) if links::code_of(&e) == Some(links::LINKED_ELSEWHERE) => match p.session.then(|| self.proof(p, remote, now)) {
                Some(Ok(true)) => Said::Linked { name: p.name.clone(), proven: true },
                _ => Said::Elsewhere { name: p.name.clone() },
            },
            Err(e) => Said::Failed { message: e.to_string() },
        }
    }

    /// Proves `p` with this app's VRChat session of it: whether Orbiters holds it proven now. The challenge is this
    /// member's for that account; the session sends after it, and only while it is still that account.
    fn proof(&mut self, p: &Playing, remote: &dyn Remote, now: &dyn Fn() -> Seen) -> anyhow::Result<bool> {
        let challenge = remote.challenge(&p.vrchat_id)?;
        let Some(to) = challenge.orbiters_account else { return Ok(false) };
        if now().session.is_none_or(|s| s.vrchat_id != p.vrchat_id) {
            return Ok(false);
        }
        let Some(sent) = remote.send_proof(&p.vrchat_id, &to.vrchat_id) else { return Ok(false) };
        let notification = sent?;
        for attempt in 0..PROOF_TRIES {
            match remote.prove(&challenge.challenge_id, &notification) {
                Ok(accounts) => {
                    let proven = accounts.find(&p.vrchat_id).is_some_and(|a| a.proven);
                    self.accounts = Some(accounts);
                    return Ok(proven);
                }
                Err(e) if links::code_of(&e) == Some(links::PROOF_PENDING) && attempt + 1 < PROOF_TRIES => remote.pause(PROOF_PAUSE),
                Err(e) => return Err(e),
            }
        }
        Ok(false)
    }
}

/// Said when a proof did not go through (its words are the catalog's `vrchat-link`).
pub const NO_PROOF: &str = orbiters_i18n::mark("Orbiters could not confirm it yet. Try again in a minute.");

/// Orbiters with the member's credential, and this app's VRChat session.
struct Real {
    api: orbiters_core::account::Api,
    token: String,
    client: Option<std::sync::Arc<orbiters_core::vrchat_api::ClientLock>>,
}

impl Remote for Real {
    fn open(&self) -> anyhow::Result<bool> {
        self.api.member_feature(&self.token, links::FEATURE)
    }
    fn accounts(&self) -> anyhow::Result<Accounts> {
        self.api.vrchat_links(&self.token)
    }
    fn claim(&self, vrchat_id: &str, name: &str) -> anyhow::Result<Accounts> {
        self.api.vrchat_link_claim(&self.token, vrchat_id, name)
    }
    fn challenge(&self, vrchat_id: &str) -> anyhow::Result<links::Challenge> {
        self.api.vrchat_link_challenge(&self.token, vrchat_id)
    }
    fn prove(&self, challenge: &str, notification: &str) -> anyhow::Result<Accounts> {
        self.api.vrchat_link_prove(&self.token, challenge, notification)
    }
    fn primary(&self, vrchat_id: &str) -> anyhow::Result<()> {
        self.api.vrchat_link_primary(&self.token, vrchat_id)
    }
    fn remove(&self, vrchat_id: &str) -> anyhow::Result<()> {
        self.api.vrchat_link_remove(&self.token, vrchat_id)
    }
    fn report(&self, vrchat_id: &str) -> anyhow::Result<()> {
        self.api.vrchat_link_report(&self.token, vrchat_id)
    }
    fn send_proof(&self, vrchat_id: &str, to: &str) -> Option<anyhow::Result<String>> {
        let client = self.client.as_ref()?;
        let mut c = client.locked();
        // Only that very account's session, checked under the lock the send takes.
        if !c.signed_in_user_id().is_some_and(|id| id.eq_ignore_ascii_case(vrchat_id)) {
            return None;
        }
        Some(c.link_proof(to).map_err(anyhow::Error::from))
    }
    fn pause(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

pub(super) fn spawn(ctl: Shared) {
    let started = std::thread::Builder::new().name("vrchat-link".into()).spawn(move || {
        let rest = ctl.rest("vrchat-link", |s| (Part::of(&s.account), s.settings.development, seen(s)));
        while !ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
            rest.wait(ctl.vrchat_link_tick());
        }
    });
    started.or_log("a thread could not be started");
}

impl super::Controller {
    /// A press of a surface: done by the loop's thread, at once.
    pub fn vrchat_link(&self, ask: Ask) {
        self.vrchat_link.locked().asks.push(ask);
        self.rests.wake("vrchat-link");
    }

    /// One turn: the presses waiting, then the list when due; how long until the next (none while signed out).
    pub(super) fn vrchat_link_tick(self: &Shared) -> Option<Duration> {
        let (account, stamp) = self.account_api_for();
        let identity = stamp.account.as_ref().map(|member| format!("{}|{member}", stamp.server));
        let seen_then = seen(&self.view());
        let played = seen_then.played.clone();
        let (asks, due) = {
            let mut l = self.vrchat_link.locked();
            if l.follow(identity.clone()) {
                drop(l);
                self.update_if(|s| std::mem::take(&mut s.vrchat_link) != Status::default());
                l = self.vrchat_link.locked();
            }
            let changed = l.played != played.as_ref().map(|p| p.vrchat_id.clone());
            l.played = played.as_ref().map(|p| p.vrchat_id.clone());
            if changed {
                l.read_at = None;
                l.said = None;
                l.about = None;
            }
            let asks = std::mem::take(&mut l.asks);
            l.busy = asks.iter().find_map(|a| match a {
                Ask::Link { vrchat_id } | Ask::LinkSession { vrchat_id } | Ask::Confirm { vrchat_id } | Ask::Unlink { vrchat_id } | Ask::Report { vrchat_id } | Ask::Primary { vrchat_id } => Some(vrchat_id.clone()),
                _ => None,
            });
            (asks, l.due(Instant::now()))
        };
        let (api, token) = account.filter(|_| identity.is_some())?;
        // The VRChat session of this very credential (the one the proof is sent to Orbiters with), never of whoever is
        // signed in by then.
        let client = self.vrchat_client_for(&api, &token);
        let remote = Real { api, token, client };
        // Worked on a copy: the lock is never held while Orbiters or VRChat answer.
        let mut work = std::mem::take(&mut *self.vrchat_link.locked());
        let busy = work.busy.is_some();
        if busy {
            self.publish_vrchat_link(&work, &seen_then);
        }
        // Looked at again before each change: still this member on this server with this very credential, and what is seen
        // now; another member or credential since, and nothing is seen (review L10, consent).
        let now = || if self.account_api_for().1 == stamp { seen(&self.view()) } else { Seen::default() };
        for ask in asks {
            work.press(ask, &remote, &now);
        }
        if busy || due.is_zero() || work.read_at.is_none() {
            work.read(&remote, Instant::now());
        }
        work.busy = None;
        let wait = work.due(Instant::now());
        // Another member since: what was read for the last one is dropped, and the next turn follows the new one.
        if self.account_api_for().1.account.as_ref().map(|m| format!("{}|{m}", stamp.server)) != work.identity {
            return Some(Duration::ZERO);
        }
        let (status, again) = {
            let mut l = self.vrchat_link.locked();
            // Presses made meanwhile stay for the next turn.
            work.asks = std::mem::take(&mut l.asks);
            *l = work;
            (l.status(&seen(&self.view())), !l.asks.is_empty())
        };
        self.update_if(|s| {
            let changed = s.vrchat_link != status;
            s.vrchat_link = status;
            changed
        });
        Some(if again { Duration::ZERO } else { wait })
    }

    fn publish_vrchat_link(&self, l: &Linker, seen: &Seen) {
        let status = l.status(seen);
        self.update_if(|s| {
            let changed = s.vrchat_link != status;
            s.vrchat_link = status;
            changed
        });
    }
}

#[cfg(test)]
#[path = "vrchat_link_tests.rs"]
mod tests;
