//! The member's Explorer points in the tray service (batch 1292, owner: "The explorer points takes a loooong time to show, it
//! should be immediate"): what Orbiters said last is kept on this computer for each member and shown from the first frame, and
//! Orbiters is asked first and by itself: as the service starts, with the saved account, before any other loop had a turn; as
//! somebody signs in; when the points' card opens; after a public share; else every [`EVERY`].
//!
//! Before, the points were asked for as soon as a saved account was named, which is before its credential is installed: nothing was
//! asked, that counted as asked, and the next time was ten minutes later. A request that failed waited those ten minutes too. An
//! ask counts now only when it went out, and one that failed is made again within seconds ([`Reading::pace`]).

use super::explorer::now_ms;
use super::identity::Identity;
use super::Shared;
use crate::state::{AccountState, Snapshot};
use orbiters_core::account::{Account, Api, Server};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::explorer::Explorer;
use orbiters_core::locks::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How often the points are read again while signed in and nothing asks for them sooner.
const EVERY: Duration = Duration::from_secs(10 * 60);
/// After failures in a row; the last one from then on.
const AGAIN: [Duration; 4] = [Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(60)];
/// A request still out after this long is not waited for (it ends by itself before: `Api::explorer`'s own time).
const LOST: Duration = Duration::from_secs(20);
/// The card opened: an answer younger than this is what Orbiters says now.
const FRESH: Duration = Duration::from_secs(5);
/// Members kept (the ones said longest ago go first).
const MEMBERS: usize = 8;

/// Whether the points show for this account: signed in, or still being checked (or out of reach) with an account saved.
pub fn member_shown(state: &AccountState) -> bool {
    matches!(state, AccountState::SignedIn { .. } | AccountState::Offline { username: Some(_) } | AccountState::Checking { username: Some(_) })
}

/// Whose points are read, and how that goes.
#[derive(Debug, Default)]
pub(super) struct Reading {
    /// The member ([`Identity::key`]) whose points are shown.
    whose: Option<String>,
    /// When Orbiters was asked last.
    asked: Option<Instant>,
    /// Counts the asks: the answer to an older one is nobody's.
    ask: u64,
    out: bool,
    failures: usize,
}

impl Reading {
    /// How long after the last ask the next one is.
    fn pace(&self) -> Duration {
        match (self.out, self.failures) {
            (true, _) => LOST,
            (false, 0) => EVERY,
            (false, n) => AGAIN[(n - 1).min(AGAIN.len() - 1)],
        }
    }

    /// How long until the next ask at `now` (zero: now).
    fn rest(&self, now: Instant) -> Duration {
        self.asked.map_or(Duration::ZERO, |at| self.pace().saturating_sub(now.saturating_duration_since(at)))
    }

    /// Another member from here on (or nobody): what was asked for the last is not taken.
    fn starts(&mut self, whose: Option<String>) {
        *self = Self { whose, ask: self.ask + 1, ..Default::default() };
    }

    /// The card opened: asked at the next look, unless a request is out or was answered a moment ago.
    fn soon(&mut self, now: Instant) {
        if !self.out && self.asked.is_some_and(|at| now.saturating_duration_since(at) >= FRESH) {
            self.asked = None;
        }
    }
}

/// What Orbiters said last, per member, on this computer.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    members: BTreeMap<String, Said>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Said {
    at_ms: u64,
    points: Explorer,
}

fn kept_path() -> PathBuf {
    orbiters_core::paths::local_data_root().join("explorer-points.json")
}

impl Kept {
    fn read(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn of(&self, member: &str) -> Option<Explorer> {
        self.members.get(member).map(|s| s.points.clone()).filter(|p| p.points.is_finite())
    }

    /// Keeps `points` for `member`; false when that is what is kept already.
    fn say(&mut self, member: &str, points: &Explorer, at_ms: u64) -> bool {
        if self.members.get(member).is_some_and(|s| s.points == *points) {
            return false;
        }
        self.members.insert(member.to_string(), Said { at_ms, points: points.clone() });
        while self.members.len() > MEMBERS {
            let Some(oldest) = self.members.iter().filter(|(m, _)| *m != member).min_by_key(|(_, s)| s.at_ms).map(|(m, _)| m.clone()) else { break };
            self.members.remove(&oldest);
        }
        true
    }

    fn write(&self, path: &Path) {
        let Ok(bytes) = serde_json::to_vec(self) else { return };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).or_log("a folder could not be made");
        }
        orbiters_core::write_atomic(path, &bytes).or_log("a file could not be written");
    }
}

fn keep(member: &str, points: &Explorer) {
    let path = kept_path();
    let mut kept = Kept::read(&path);
    if kept.say(member, points, now_ms()) {
        kept.write(&path);
    }
}

impl super::Controller {
    /// The service starts and the account's file says `saved`: its member's last known points are shown, and Orbiters is asked for
    /// them now, on a connection of their own. (The account's own loop installs the credential when it has its turn.)
    pub(super) fn points_at_launch(self: &Shared, server: Server, saved: Option<&Account>) {
        let Some(account) = saved else { return };
        self.points_at_launch_with(server, account, Api::new(server));
    }

    pub(super) fn points_at_launch_with(self: &Shared, server: Server, account: &Account, api: Api) {
        let Some(member) = Identity::of(server, Some(account)).key() else { return };
        let mut s = self.explorer.locked();
        self.points_for(&mut s.points, member, api, account.token.clone(), Instant::now());
    }

    /// The explorer loop's look at them; how long until the next one (`None`: when the account changes).
    pub(super) fn points_tick(self: &Shared, s: &mut Reading) -> Option<Duration> {
        // (Looked at now: the account may have been named while this turn waited for the lock.)
        let snap = self.view();
        match &snap.account.state {
            // Nothing is read yet.
            AccountState::Unknown => return None,
            state if !member_shown(state) => {
                if s.whose.is_some() {
                    s.starts(None);
                }
                self.points_show(None);
                return None;
            }
            _ => {}
        }
        // Named, its credential not installed yet: what is shown (and asked) since the launch stays; the loop is woken once it is.
        let (server, account) = self.member_of(self.identity_epoch.load(Ordering::SeqCst))?;
        let member = Identity::of(server, Some(&account)).key()?;
        self.points_for(s, member, Api::new(server), account.token, Instant::now())
    }

    /// `member`'s points: theirs as kept when they were not the ones shown, and Orbiters asked when it is time.
    fn points_for(self: &Shared, s: &mut Reading, member: String, api: Api, token: String, now: Instant) -> Option<Duration> {
        if s.whose.as_ref() != Some(&member) {
            let kept = Kept::read(&kept_path()).of(&member);
            s.starts(Some(member.clone()));
            self.points_show(kept);
        }
        if s.rest(now).is_zero() {
            s.asked = Some(now);
            s.out = true;
            s.ask += 1;
            let (ctl, ask) = (self.clone(), s.ask);
            orbiters_core::threads::start("explorer-read-points", move || {
                let answer = api.explorer(&token);
                if let Err(e) = &answer {
                    ctl.orbiters_refused(e, &token);
                }
                ctl.points_answered(ask, answer.ok());
            });
        }
        Some(s.rest(now))
    }

    fn points_answered(self: &Shared, ask: u64, answer: Option<Explorer>) {
        {
            let mut s = self.explorer.locked();
            // Signed out, another member, or asked again since.
            if s.points.ask != ask {
                return;
            }
            s.points.out = false;
            match answer {
                Some(points) => {
                    s.points.failures = 0;
                    if let Some(member) = &s.points.whose {
                        keep(member, &points);
                    }
                    self.points_show(Some(points));
                }
                None => s.points.failures += 1,
            }
        }
        // (When the next one is due.)
        self.rests.wake("explorer");
    }

    /// A public share's own answer said where its member stands now: shown at once, with the place among the others as last said
    /// (that answer does not say it) until Orbiters is asked again, which is now.
    pub(super) fn points_after_share(&self, s: &mut Reading, after: &Explorer) {
        let mut points = after.clone();
        points.rank = points.rank.or_else(|| self.view().explorer.points.as_ref().and_then(|p| p.rank));
        if let Some(member) = &s.whose {
            keep(member, &points);
        }
        self.points_show(Some(points));
        // (A request that is out was asked before the share: its answer would take these away again.)
        (s.ask, s.out, s.asked) = (s.ask + 1, false, None);
    }

    /// The card of the points was opened.
    pub(super) fn points_card_opened(&self) {
        self.explorer.locked().points.soon(Instant::now());
        self.rests.wake("explorer");
    }

    fn points_show(&self, points: Option<Explorer>) {
        self.update_if(|st: &mut Snapshot| {
            let new = st.explorer.points != points;
            if new {
                st.explorer.points = points.clone();
            }
            new
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::Controller;
    use orbiters_core::settings::Settings;
    use std::io::{Read, Write};
    use std::sync::mpsc;

    fn account(user: &str) -> Account {
        Account { token: format!("orbit-test-{user}"), user: Some(user.into()), username: Some("Sample".into()), avatar_url: None, features: None }
    }

    fn at(points: f64) -> Explorer {
        Explorer { points, ..Default::default() }
    }

    /// Orbiters on this computer: each request is told, and answered with what the test gives for it.
    fn orbiters() -> (Api, mpsc::Receiver<String>, mpsc::Sender<(u16, String)>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::at(&format!("http://{}", listener.local_addr().unwrap()));
        let ((asked, hears), (says, answers)) = (mpsc::channel(), mpsc::channel::<(u16, String)>());
        std::thread::spawn(move || {
            while let Ok((mut stream, _)) = listener.accept() {
                let (mut got, mut buf) = (Vec::new(), [0u8; 4096]);
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                        _ => break,
                    }
                }
                if asked.send(String::from_utf8_lossy(&got).lines().next().unwrap_or_default().to_string()).is_err() {
                    return;
                }
                let Ok((status, body)) = answers.recv() else { return };
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (api, hears, says)
    }

    fn until(what: &str, mut is: impl FnMut() -> bool) {
        let started = Instant::now();
        while !is() {
            assert!(started.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    const SOON: Duration = Duration::from_secs(10);

    /// The owner's case: the account is saved, the service starts. The points kept are in the state before anything was asked, one
    /// request goes out with no turn of any loop, and its answer is shown and kept. The loop's look while the credential is not
    /// installed yet neither takes them away nor counts as an ask.
    #[test]
    fn the_points_show_from_the_start_and_are_asked_for_first() {
        let ctl = Controller::new(Settings::default());
        let me = account("launch-1");
        let member = Identity::of(Server::Production, Some(&me)).key().unwrap();
        keep(&member, &at(12.5));
        let (api, asked, says) = orbiters();
        ctl.points_at_launch_with(Server::Production, &me, api);
        assert_eq!(ctl.view().explorer.points, Some(at(12.5)), "as kept, before Orbiters answered");
        assert_eq!(asked.recv_timeout(SOON).unwrap(), "GET /captures/explorer HTTP/1.1");
        ctl.account_saved_at_launch(Server::Production, Some(me));
        assert_eq!(ctl.points_tick(&mut ctl.explorer.locked().points), None, "nothing to ask with yet");
        assert_eq!(ctl.view().explorer.points, Some(at(12.5)));
        says.send((200, r#"{"points":13.5}"#.into())).unwrap();
        until("the answer is shown", || ctl.view().explorer.points == Some(at(13.5)));
        assert_eq!(Kept::read(&kept_path()).of(&member), Some(at(13.5)), "and kept for the next start");
    }

    /// Named but not installed is not asked: what waited ten minutes before this batch. Once installed, the same look asks.
    #[test]
    fn an_account_without_its_credential_yet_does_not_use_up_the_ask() {
        let ctl = Controller::new(Settings::default());
        ctl.update(|s| s.account.state = AccountState::Checking { username: Some("Sample".into()) });
        ctl.explorer_tick();
        assert_eq!(ctl.explorer.locked().points.asked, None);
        ctl.sign_in_for_test("installed-1");
        let member = ctl.member_of(ctl.identity_epoch.load(Ordering::SeqCst)).unwrap();
        let mut s = Reading::default();
        let (api, asked, says) = orbiters();
        ctl.points_for(&mut s, Identity::of(member.0, Some(&member.1)).key().unwrap(), api, member.1.token, Instant::now());
        assert!(s.out && s.asked.is_some());
        asked.recv_timeout(SOON).unwrap();
        drop(says);
    }

    /// A request that failed is made again in seconds, not at the next ten minutes.
    #[test]
    fn a_failed_request_is_made_again_within_seconds() {
        let now = Instant::now();
        let mut s = Reading { asked: Some(now), out: true, ..Default::default() };
        assert_eq!(s.rest(now), LOST);
        s.out = false;
        for (failures, wait) in [(1, 2), (2, 5), (3, 15), (4, 60), (9, 60)] {
            s.failures = failures;
            assert_eq!(s.rest(now), Duration::from_secs(wait));
        }
        s.failures = 0;
        assert_eq!(s.rest(now + Duration::from_secs(60)), EVERY - Duration::from_secs(60));
    }

    /// The card opened: asked at once, but not twice in a moment nor beside a request that is out.
    #[test]
    fn opening_the_card_asks_again() {
        let now = Instant::now();
        let mut s = Reading { asked: Some(now), ..Default::default() };
        s.soon(now + Duration::from_secs(1));
        assert!(!s.rest(now + Duration::from_secs(1)).is_zero(), "said a second ago");
        s.out = true;
        s.soon(now + Duration::from_secs(8));
        assert!(s.asked.is_some(), "one is out");
        s.out = false;
        s.soon(now + Duration::from_secs(8));
        assert!(s.rest(now + Duration::from_secs(8)).is_zero());
    }

    /// Another member's points are never shown as this one's: not the ones shown, not an answer still on its way.
    #[test]
    fn each_member_has_their_own() {
        let ctl = Controller::new(Settings::default());
        let (one, two) = (account("each-1"), account("each-2"));
        keep(&Identity::of(Server::Production, Some(&one)).key().unwrap(), &at(40.0));
        let (api, asked, says) = orbiters();
        ctl.points_at_launch_with(Server::Production, &one, api.clone());
        asked.recv_timeout(SOON).unwrap();
        let first = ctl.explorer.locked().points.ask;
        ctl.points_at_launch_with(Server::Production, &two, api);
        assert_eq!(ctl.view().explorer.points, None, "nothing is known of the second");
        ctl.points_answered(first, Some(at(41.0)));
        assert_eq!(ctl.view().explorer.points, None, "the first one's answer came late");
        ctl.update(|s| s.account.state = AccountState::SignedOut);
        ctl.points_tick(&mut ctl.explorer.locked().points);
        assert_eq!(ctl.explorer.locked().points.whose, None);
        drop(says);
    }

    /// A share's own answer shows at once and keeps the place said last until Orbiters says it anew.
    #[test]
    fn a_share_s_answer_is_shown_and_kept() {
        let ctl = Controller::new(Settings::default());
        let rank = Some(orbiters_core::explorer::Rank { place: 4, of: 90 });
        ctl.points_show(Some(Explorer { rank, ..at(10.0) }));
        let mut s = Reading { whose: Some("share-1".into()), asked: Some(Instant::now()), out: true, ask: 7, ..Default::default() };
        ctl.points_after_share(&mut s, &at(11.0));
        assert_eq!(ctl.view().explorer.points, Some(Explorer { rank, ..at(11.0) }));
        assert_eq!(Kept::read(&kept_path()).of("share-1"), Some(Explorer { rank, ..at(11.0) }));
        assert!(s.rest(Instant::now()).is_zero() && s.ask != 7, "read again now, and what was asked before the share is not taken");
    }

    #[test]
    fn only_the_latest_members_are_kept() {
        let mut kept = Kept::default();
        for n in 0..12u64 {
            assert!(kept.say(&format!("m{n}"), &at(n as f64), n));
        }
        assert!(!kept.say("m11", &at(11.0), 99), "the same again is not written");
        assert_eq!(kept.members.len(), MEMBERS);
        assert!(kept.of("m3").is_none() && kept.of("m4").is_some());
    }
}
