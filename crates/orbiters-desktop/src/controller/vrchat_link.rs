//! Offer only the local person's followed game, identified by its own log. One shared answer
//! for the window and overlay. No VRChat session, friend request or profile edit is needed.

//!
//! One loop thread does everything (reads, presses), so presses and reads never race; the snapshot carries
//! [`Status`]. The decisions are plain functions over a [`Remote`] (Orbiters), tested with fakes.

use super::rest::Part;
use super::Shared;
pub use crate::parts::vrchat_link::{Ask, Offer, Said, Standing, Status, Unread};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use orbiters_core::vrchat_links::{self as links, Accounts};
use orbiters_i18n::tr;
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
/// How often the list is read while an account linked here waits for its proof, and for how long after the press. The proof is made on
/// Orbiters, and what needs it waits for this list (batch 1297).
const PROOF_EVERY: Duration = Duration::from_secs(30);
const PROOF_FOR: Duration = Duration::from_secs(10 * 60);
/// How often a server without linked accounts is asked again: the card updates itself soon after it gains them (b1203).
const NOT_OFFERED_EVERY: Duration = Duration::from_secs(2 * 60);

/// How long a Yes waits for the sign-in it opened (Orbiters' link for it lasts about as long).
const WANTED_FOR: Duration = Duration::from_secs(20 * 60);
/// Where the answers given while nobody is signed in are kept (no member has this key: theirs begin with the server).
const NOBODY: &str = "nobody";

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
pub(crate) trait Remote {
    fn open(&self) -> anyhow::Result<bool>;
    fn accounts(&self) -> anyhow::Result<Accounts>;
    fn claim(&self, vrchat_id: &str, name: &str) -> anyhow::Result<Accounts>;
    fn preview(&self, id: &str) -> anyhow::Result<links::Preview>;
    fn primary(&self, vrchat_id: &str) -> anyhow::Result<()>;
    fn remove(&self, vrchat_id: &str) -> anyhow::Result<()>;
    /// "Report a problem with this link" (a case for Orbiters staff).
    fn report(&self, vrchat_id: &str) -> anyhow::Result<()>;
}

/// The accounts asked about once, and the ones never to ask about, per member (`server|member id`), on this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Asked {
    #[serde(default)]
    pub popped: BTreeSet<String>,
    #[serde(default)]
    pub never: BTreeSet<String>,
    /// How often the question was put away without a yes, and when it may come back (batch 1329).
    #[serde(default)]
    pub away: BTreeMap<String, Away>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Away {
    pub times: u32,
    /// Unix seconds.
    pub until: i64,
}

/// The popup put away with its cross is no answer: it comes back another day the account is played. "Not now" is one, for a week.
/// After [`ASKED_MOST`] in all it is asked on Home, in Settings and where the link is missed alone.
const AFTER_CLOSED: i64 = 12 * 3600;
const AFTER_NOT_NOW: i64 = 7 * 24 * 3600;
const ASKED_MOST: u32 = 3;

impl Asked {
    /// The popup may come for `id` at `now` (Unix seconds).
    pub fn up(&self, id: &str, now: i64) -> bool {
        // (Put away by a version that asked once and kept no time: that was one of the times.)
        let away = self.away.get(id).copied().or_else(|| self.popped.contains(id).then_some(Away { times: 1, until: 0 }));
        !self.never.contains(id) && away.is_none_or(|a| a.times < ASKED_MOST && now >= a.until)
    }

    fn put_away(&mut self, id: &str, until: i64) {
        let times = self.away.get(id).map_or(u32::from(self.popped.contains(id)), |a| a.times) + 1;
        self.popped.insert(id.to_string());
        self.away.insert(id.to_string(), Away { times, until });
    }

    /// Yes was pressed: nothing is left to ask, whatever Orbiters said.
    fn answered(&mut self, id: &str) {
        self.popped.insert(id.to_string());
        self.away.insert(id.to_string(), Away { times: ASKED_MOST, until: 0 });
    }
}

fn unix_s() -> i64 {
    (super::unix_ms() / 1000) as i64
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

/// A VRChat account seen here: (id, name, picture if locally known).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Playing {
    pub vrchat_id: String,
    pub name: String,
    pub picture: String,
}

/// What a press may act on: the account played, the one played before it in this run of the app, and this app's own VRChat session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    /// The account of the person's own VRChat followed here, certain by its own log (Home's section, the popup).
    pub played: Option<Playing>,
    /// The last account seen played in this run ([`Linker::last`]): the question waits for who comes to the window after the game.
    pub last: Option<Playing>,
    /// This app's signed-in VRChat session.
    pub session: Option<Playing>,
}

impl Seen {
    /// The account asked about: the one played, else the last one played, else the one the person signed in to here. What the app knows
    /// by itself is enough to ask, with VRChat open or not (the owner, 2027-01-01: remove steps).
    fn account(&self) -> Option<&Playing> {
        self.played.as_ref().or(self.last.as_ref()).or(self.session.as_ref())
    }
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
    #[cfg(target_os = "macos")]
    if super::lan::own_osc_pid(s) != Some(run.pid) {
        return None;
    }
    if run.driver != crate::state::VrchatDriverShown::Person || run.signed_out {
        return None;
    }
    let vrchat_id = run.account_id.as_deref().map(str::to_ascii_lowercase).filter(|id| orbiters_core::vrchat_log::is_vrchat_id(id, "usr_"))?;
    let name = run.account.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| vrchat_id.clone());
    let picture = session.filter(|p| p.vrchat_id == vrchat_id).map(|p| p.picture).unwrap_or_default();
    Some(Playing { vrchat_id, name, picture })
}

/// This app's own signed-in VRChat session's account.
fn session(s: &crate::state::Snapshot) -> Option<Playing> {
    // A session of this computer's own: one used through another computer proves nothing here.
    let u = s.vrchat_login.own_user()?;
    let vrchat_id = Some(u.id.to_ascii_lowercase()).filter(|id| orbiters_core::vrchat_log::is_vrchat_id(id, "usr_"))?;
    Some(Playing { vrchat_id, name: u.display_name.clone(), picture: u.picture().into() })
}

pub(crate) fn seen(s: &crate::state::Snapshot) -> Seen {
    Seen { played: playing(s), last: None, session: session(s) }
}

/// How long a VRChat account Orbiters refused as not linked is not named to it again, while nothing about its link changed.
pub(super) const UNLINKED_EVERY: Duration = Duration::from_secs(if cfg!(test) { 4 } else { 60 * 60 });

/// When what Orbiters takes for a proven link alone may go to it (batch 1297: refused, it was sent again every few minutes for as long
/// as the app ran). An account the list of linked accounts does not show as proven is never named; one Orbiters refused all the same is
/// asked for again once what the list says of it changes, for another account, or after [`UNLINKED_EVERY`]. Kept in memory for one
/// sign-in: another one, or a restart, asks afresh.
#[derive(Debug, Default)]
pub(super) struct Unlinked {
    /// What the list said at the last look.
    standing: Standing,
    /// The account last refused, what the list said of it then, and when.
    refused: Option<(String, Standing, Instant)>,
}

impl Unlinked {
    /// How long nothing of `vrchat_id` goes to Orbiters (`None`: it may go now), with what the list says of it.
    pub fn wait(&mut self, vrchat_id: &str, standing: Standing, now: Instant) -> Option<Duration> {
        self.standing = standing;
        if matches!(standing, Standing::Reading | Standing::Unproven) {
            // (A refusal is of the link there was: one proven after this is asked for at once.)
            self.refused = None;
            return Some(UNLINKED_EVERY);
        }
        let left = self
            .refused
            .as_ref()
            .filter(|(id, then, _)| id == vrchat_id && *then == standing)
            .map(|(_, _, at)| UNLINKED_EVERY.saturating_sub(now.saturating_duration_since(*at)))
            .filter(|left| !left.is_zero());
        if left.is_none() {
            self.refused = None;
        }
        left
    }

    /// Orbiters refused `vrchat_id` as not linked.
    pub fn refused(&mut self, vrchat_id: &str, now: Instant) {
        self.refused = Some((vrchat_id.to_string(), self.standing, now));
    }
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
    /// The account (id, name) the last Link was about: Home's "Report a problem with this link" names it.
    pub about: Option<(String, String)>,
    /// The account linked here in this run, and when: its proof is looked for ([`PROOF_EVERY`]).
    pub claimed: Option<(String, Instant)>,
    /// The last account played: another one is read for at once.
    pub played: Option<String>,
    /// The last account played, kept when VRChat closes ([`Seen::last`]). Of this computer, so it stays when the member changes.
    pub last: Option<Playing>,
    /// Yes pressed while nobody was signed in to Orbiters, and when: linked once the sign-in it opened is done ([`Self::settle`]).
    pub wanted: Option<(Playing, Instant)>,
    /// The accounts linked by name this run told Orbiters it plays.
    pub told: BTreeSet<String>,
    pub store: Option<PathBuf>,
}

impl Linker {
    /// Another member (or none): nothing of the last one stays.
    pub fn follow(&mut self, identity: Option<String>) -> bool {
        if self.identity == identity {
            return false;
        }
        let (store, last) = (self.store.take(), self.last.take());
        // (The sign-in it waits for is the one from nobody to somebody, and no other change.)
        // ("Not now" said before it is not asked again after it.)
        let (wanted, not_now) = if self.identity.is_none() { (self.wanted.take(), std::mem::take(&mut self.not_now)) } else { Default::default() };
        *self = Linker { identity, store, last, wanted, not_now, ..Default::default() };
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
            (_, 0) if self.waits_for_proof(now) => PROOF_EVERY,
            (_, 0) => EVERY,
            (Some(Unread::NotOffered), _) => NOT_OFFERED_EVERY,
            _ => (EVERY / 5 * 2u32.saturating_pow(self.failures.min(6))).min(AFTER_FAILURES_MOST),
        };
        self.read_at.map_or(Duration::ZERO, |at| every.saturating_sub(now.saturating_duration_since(at)))
    }

    fn waits_for_proof(&self, now: Instant) -> bool {
        let listed = |id: &str| self.accounts.as_ref().and_then(|a| a.find(id));
        self.claimed.as_ref().is_some_and(|(id, at)| now.saturating_duration_since(*at) < PROOF_FOR && listed(id).is_some_and(|a| !a.proven))
    }

    /// The person is back ([`Ask::Look`]): the list is due now, unless every account seen here is proven or it was read a moment ago.
    fn look(&mut self, seen: &Seen, now: Instant) {
        let accounts = self.accounts.as_ref().map(|a| a.accounts.as_slice()).unwrap_or_default();
        let proven = |p: &Playing| accounts.iter().any(|a| a.proven && a.vrchat_id.eq_ignore_ascii_case(&p.vrchat_id));
        let settled = accounts.iter().any(|a| a.proven) && [&seen.played, &seen.session].into_iter().flatten().all(proven);
        if !settled && self.read_at.is_some_and(|at| now.saturating_duration_since(at) >= PROOF_EVERY) {
            self.read_at = None;
        }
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
                        Unread::NotOffered => {
                            orbiters_core::log_info!("VRChat links: the list could not be read: not offered by this server (HTTP {status})", status = status)
                        } // i18n: not shown (the log)
                        Unread::Refused { .. } => {
                            orbiters_core::log_info!("VRChat links: the list could not be read: refused (HTTP {status})", status = status)
                        } // i18n: not shown (the log)
                        Unread::Unreachable => {
                            orbiters_core::log_info!("VRChat links: the list could not be read: unreachable (HTTP {status})", status = status)
                        } // i18n: not shown (the log)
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
        // Asked with what is known here: Orbiters hears of the account only after Yes ([`Self::link`]).
        let candidate = seen.account().filter(|p| room && accounts.find(&p.vrchat_id).is_none()).map(|p| Offer {
            vrchat_id: p.vrchat_id.clone(),
            display_name: p.name.clone(),
            image_url: p.picture.clone(),
            elsewhere: matches!(self.said, Some(Said::Elsewhere { .. })),
            popup: asked.up(&p.vrchat_id, unix_s()),
        });
        let (offer, manual_offer) = match candidate {
            Some(mut o) if asked.never.contains(&o.vrchat_id) || self.not_now.contains(&o.vrchat_id) => {
                o.popup = false;
                (None, Some(o))
            }
            other => (other, None),
        };
        Status {
            read: self.accounts.is_some(),
            open,
            max: accounts.max,
            friends_on_claim: accounts.friends_on_claim,
            accounts: accounts.accounts,
            offer,
            sign_in: false,
            manual_offer,
            session: seen.session.as_ref().map(|p| p.vrchat_id.clone()),
            busy: self.busy.clone(),
            said: self.said.clone(),
            about: self.about.as_ref().map(|(id, _)| id.clone()),
            // Said only while there is no list to show (a list read before stays, with the next read retried quietly).
            unread: self.unread.clone().filter(|_| self.accounts.is_none()),
        }
    }

    /// What shows while nobody is signed in to Orbiters: the same question, whose Yes opens the sign-in and then links. On the page alone,
    /// never over the game: a browser opens. Nothing is sent before Yes.
    pub fn signed_out(&self, seen: &Seen) -> Status {
        let asked = read_store(&self.path()).remove(NOBODY).unwrap_or_default();
        let offer = seen.account().filter(|p| !asked.never.contains(&p.vrchat_id) && !self.not_now.contains(&p.vrchat_id));
        let offer = offer.map(|p| Offer { vrchat_id: p.vrchat_id.clone(), display_name: p.name.clone(), image_url: p.picture.clone(), ..Default::default() });
        // (`about`: Yes was pressed, and the browser is waited for.)
        let about = self.wanted.as_ref().map(|(p, _)| p.vrchat_id.clone());
        Status { sign_in: offer.is_some(), offer, about, ..Default::default() }
    }

    /// A press while nobody is signed in; whether the sign-in is to open.
    pub fn press_signed_out(&mut self, ask: Ask, seen: &Seen) -> bool {
        match ask {
            Ask::Link { vrchat_id } => {
                let Some(p) = seen.account().filter(|p| p.vrchat_id == vrchat_id) else { return false };
                self.wanted = Some((p.clone(), Instant::now()));
                return true;
            }
            Ask::NotNow { vrchat_id } => {
                self.not_now.insert(vrchat_id);
            }
            Ask::Never { vrchat_id } => {
                let path = self.path();
                let mut store = read_store(&path);
                store.entry(NOBODY.into()).or_default().never.insert(vrchat_id);
                write_store(&path, &store);
            }
            _ => {}
        }
        false
    }

    /// What needs no press any more, once the list was read: the Yes that opened the sign-in, and an account linked by name that is seen
    /// playing here, which becomes the member's own (the owner, 2027-01-01: no screen for it).
    pub fn settle(&mut self, seen: &Seen, remote: &dyn Remote, now: Instant) {
        let Some(accounts) = self.accounts.as_ref().filter(|_| self.unread.is_none()) else { return };
        let named = seen.played.as_ref().filter(|p| accounts.find(&p.vrchat_id).is_some_and(|a| a.how == links::NAME_MATCH) && !self.told.contains(&p.vrchat_id));
        if let Some(p) = named.cloned() {
            self.told.insert(p.vrchat_id.clone());
            if let Ok(accounts) = remote.claim(&p.vrchat_id, &p.name) {
                self.accounts = Some(accounts);
            }
        }
        // (A gate or a list that could not be read yet keeps it for the next read.)
        if self.open.is_none() {
            return;
        }
        let Some((p, at)) = self.wanted.take() else { return };
        let listed = self.accounts.as_ref().is_some_and(|a| a.find(&p.vrchat_id).is_some());
        if listed || self.open != Some(true) || now.saturating_duration_since(at) > WANTED_FOR {
            return;
        }
        self.about = Some((p.vrchat_id.clone(), p.name.clone()));
        let said = self.link(&p, remote);
        if !matches!(said, Said::Failed { .. }) {
            self.remember(|a| a.answered(&p.vrchat_id));
            self.not_now.insert(p.vrchat_id);
        }
        self.said = Some(said);
    }

    /// One press. `now` looks at what is seen here when the press runs (never what was seen when it was shown): a press on
    /// another account than the one seen now does nothing.
    pub fn press(&mut self, ask: Ask, remote: &dyn Remote, now: &dyn Fn() -> Seen) {
        match ask {
            Ask::Refresh => self.read_at = None,
            Ask::Look => self.look(&now(), Instant::now()),
            Ask::PopupClosed { vrchat_id } => self.remember(|a| a.put_away(&vrchat_id, unix_s() + AFTER_CLOSED)),
            Ask::NotNow { vrchat_id } => {
                self.remember(|a| a.put_away(&vrchat_id, unix_s() + AFTER_NOT_NOW));
                self.not_now.insert(vrchat_id);
            }
            Ask::Never { vrchat_id } => self.remember(|a| {
                a.popped.insert(vrchat_id.clone());
                a.never.insert(vrchat_id);
            }),
            Ask::Link { vrchat_id } => {
                let Some(p) = now().account().filter(|p| p.vrchat_id == vrchat_id).cloned() else { return };
                if self.open != Some(true) || self.accounts.as_ref().is_none_or(|a| a.find(&vrchat_id).is_some()) {
                    return;
                }
                self.about = Some((p.vrchat_id.clone(), p.name.clone()));
                let said = self.link(&p, remote);
                if !matches!(said, Said::Failed { .. }) {
                    self.remember(|a| a.answered(&vrchat_id));
                    self.not_now.insert(vrchat_id);
                }
                self.said = Some(said);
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
                let name = self
                    .about
                    .as_ref()
                    .filter(|(id, _)| *id == vrchat_id)
                    .map(|(_, n)| n.clone())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| self.name_of(&vrchat_id));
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
        self.accounts
            .as_ref()
            .and_then(|a| a.find(vrchat_id))
            .map(|a| a.display_name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| vrchat_id.to_string())
    }

    // Owner decision 2026-12-16: presence plus Yes is enough. Deliberately unverified.
    // Keep this one press. Do not add a verification step without the owner's explicit word.
    //
    // The look-up comes after Yes too (the owner, batch 1296: the id of an account not linked yet goes to Orbiters only then). One that
    // fails says nothing: the claim right after it says why, in Orbiters' words.
    fn link(&mut self, p: &Playing, remote: &dyn Remote) -> Said {
        if remote.preview(&p.vrchat_id).is_ok_and(|x| x.vrchat_id == p.vrchat_id && x.elsewhere) {
            return Said::Elsewhere { name: p.name.clone() };
        }
        match remote.claim(&p.vrchat_id, &p.name) {
            Ok(accounts) => {
                self.accounts = Some(accounts);
                self.claimed = Some((p.vrchat_id.clone(), Instant::now()));
                Said::Linked { name: p.name.clone(), proven: false }
            }
            Err(e) if links::code_of(&e) == Some(links::LINKED_ELSEWHERE) => Said::Elsewhere { name: p.name.clone() },
            Err(e) => Said::Failed { message: e.to_string() },
        }
    }
}

struct Real {
    api: orbiters_core::account::Api,
    token: String,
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
    fn preview(&self, id: &str) -> anyhow::Result<links::Preview> {
        self.api.vrchat_link_preview(&self.token, id)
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
}

pub(super) fn spawn(ctl: Shared) {
    ctl.schedule(
        super::scheduler::Lane::Io,
        "vrchat-link",
        |s| (Part::of(&s.account), s.settings.development, seen(s)),
        |ctl| {
            if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                return super::scheduler::Step::Done;
            }
            super::scheduler::Step::Wait(ctl.vrchat_link_tick())
        },
    );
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
        let mut seen_then = seen(&self.view());
        let played = seen_then.played.clone();
        let (asks, due) = {
            let mut l = self.vrchat_link.locked();
            if played.is_some() {
                l.last = played.clone();
            }
            seen_then.last = l.last.clone();
            if l.follow(identity.clone()) {
                drop(l);
                self.update_if(|s| std::mem::take(&mut s.vrchat_link) != Status::default());
                l = self.vrchat_link.locked();
            }
            if identity.is_none() {
                // (Only once the saved account was read: "nobody" is never said of somebody whose sign-in is being looked at.)
                let nobody = matches!(self.view().account.state, crate::state::AccountState::SignedOut | crate::state::AccountState::SigningIn);
                let asks = std::mem::take(&mut l.asks);
                let mut sign_in = false;
                for ask in asks {
                    sign_in |= nobody && l.press_signed_out(ask, &seen_then);
                }
                let status = if nobody { l.signed_out(&seen_then) } else { Status::default() };
                drop(l);
                self.update_if(|s| {
                    let changed = s.vrchat_link != status;
                    s.vrchat_link = status;
                    changed
                });
                if sign_in {
                    self.vrchat_link_sign_in();
                }
                return None;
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
                Ask::Link { vrchat_id } | Ask::Unlink { vrchat_id } | Ask::Report { vrchat_id } | Ask::Primary { vrchat_id } => Some(vrchat_id.clone()),
                _ => None,
            });
            (asks, l.due(Instant::now()))
        };
        let (api, token) = account.filter(|_| identity.is_some())?;
        let remote = Real { api, token };
        // Worked on a copy: the lock is never held while Orbiters or VRChat answer.
        let mut work = std::mem::take(&mut *self.vrchat_link.locked());
        let busy = work.busy.is_some();
        if busy {
            self.publish_vrchat_link(&work, &seen_then);
        }
        // Looked at again before each change: still this member on this server with this very credential, and what is seen
        // now; another member or credential since, and nothing is seen (review L10, consent).
        let last = seen_then.last.clone();
        let now = || if self.account_api_for().1 == stamp { Seen { last: last.clone(), ..seen(&self.view()) } } else { Seen::default() };
        for ask in asks {
            work.press(ask, &remote, &now);
        }
        if due.is_zero() || work.read_at.is_none() {
            work.read(&remote, Instant::now());
            work.settle(&now(), &remote, Instant::now());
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
            (l.status(&Seen { last: l.last.clone(), ..seen(&self.view()) }), !l.asks.is_empty())
        };
        self.update_if(|s| {
            let changed = s.vrchat_link != status;
            s.vrchat_link = status;
            changed
        });
        Some(if again { Duration::ZERO } else { wait })
    }

    /// The sign-in a Yes opens while nobody is signed in: the same as every "Sign in to Orbiters".
    fn vrchat_link_sign_in(self: &Shared) {
        let ctl = self.clone();
        orbiters_core::threads::start("sign-in", move || {
            if let Err(e) = ctl.sign_in() {
                ctl.notify(super::NoticeKind::Error, tr!("Could not start the sign-in: {error}", error = e));
            }
        });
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
