//! The VRChat account played here → the offer and its popup → Yes → linked (and proven with this app's own session), on
//! fakes of Orbiters and of the VRChat session: nothing reaches a server, nothing is sent from a VRChat account.
use super::*;
use orbiters_core::account::ApiError;
use orbiters_core::vrchat_links::{Linked, OrbitersAccount};
use std::cell::RefCell;

const NOVA: &str = "usr_00000000-0000-4000-8000-0000000000a1";
const KITE: &str = "usr_00000000-0000-4000-8000-0000000000a2";
const BOT: &str = "usr_00000000-0000-4000-8000-0000000000b0";

/// Orbiters and the VRChat session, as the tests set them; every call is written down.
#[derive(Default)]
struct Fake {
    open: bool,
    linked: RefCell<Vec<Linked>>,
    /// Accounts another member holds.
    elsewhere: Vec<String>,
    /// The VRChat account of this app's session.
    session: Option<String>,
    /// PROOF_PENDING answers before the proof is seen.
    pending: RefCell<u32>,
    /// The proof refused as used already (another member's, or another account's).
    used: bool,
    /// The challenges given, by id: the account each is for.
    challenges: RefCell<Vec<String>>,
    /// The list read fails: with this HTTP status (and Orbiters' words), or (0) with no answer at all.
    read_fails: RefCell<Option<u16>>,
    calls: RefCell<Vec<String>>,
}

fn refused(status: u16, code: &str) -> anyhow::Error {
    ApiError { status, message: format!("refused: {code}"), code: Some(code.into()) }.into()
}

impl Fake {
    fn list(&self) -> Accounts {
        Accounts { accounts: self.linked.borrow().clone(), max: 5, orbiters_account: Some(OrbitersAccount { vrchat_id: BOT.into(), display_name: "Orbiters".into() }) }
    }
    fn called(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

impl Remote for Fake {
    fn open(&self) -> anyhow::Result<bool> {
        Ok(self.open)
    }
    fn accounts(&self) -> anyhow::Result<Accounts> {
        match *self.read_fails.borrow() {
            Some(0) => Err(anyhow::anyhow!("connection refused")),
            Some(status) => Err(ApiError { status, message: "Made-up refusal".into(), code: None }.into()),
            None => Ok(self.list()),
        }
    }
    fn claim(&self, vrchat_id: &str, name: &str) -> anyhow::Result<Accounts> {
        self.calls.borrow_mut().push(format!("claim {vrchat_id} {name}"));
        if self.elsewhere.iter().any(|e| e == vrchat_id) {
            return Err(refused(409, links::LINKED_ELSEWHERE));
        }
        let primary = self.linked.borrow().is_empty();
        self.linked.borrow_mut().push(Linked { vrchat_id: vrchat_id.into(), display_name: name.into(), how: links::CLAIMED.into(), proven: false, primary, ..Default::default() });
        Ok(self.list())
    }
    fn challenge(&self, vrchat_id: &str) -> anyhow::Result<links::Challenge> {
        let id = format!("ch{}", self.challenges.borrow().len() + 1);
        self.calls.borrow_mut().push(format!("challenge {vrchat_id} {id}"));
        self.challenges.borrow_mut().push(vrchat_id.into());
        Ok(links::Challenge { challenge_id: id, vrchat_id: vrchat_id.into(), orbiters_account: Some(OrbitersAccount { vrchat_id: BOT.into(), display_name: "Orbiters".into() }) })
    }
    fn prove(&self, challenge: &str, notification: &str) -> anyhow::Result<Accounts> {
        self.calls.borrow_mut().push(format!("prove {challenge} {notification}"));
        // The account proven is the challenge's, never one the app names with the proof.
        let vrchat_id = challenge.strip_prefix("ch").and_then(|n| n.parse::<usize>().ok()).and_then(|n| self.challenges.borrow().get(n - 1).cloned()).ok_or_else(|| refused(409, links::SESSION_EXPIRED))?;
        if self.used {
            return Err(refused(409, links::PROOF_USED));
        }
        if *self.pending.borrow() > 0 {
            *self.pending.borrow_mut() -= 1;
            return Err(refused(409, links::PROOF_PENDING));
        }
        let mut linked = self.linked.borrow_mut();
        linked.retain(|a| a.vrchat_id != vrchat_id);
        let primary = linked.is_empty();
        linked.push(Linked { vrchat_id: vrchat_id.clone(), display_name: "Nova".into(), how: links::SESSION.into(), proven: true, primary, ..Default::default() });
        drop(linked);
        Ok(self.list())
    }
    fn primary(&self, vrchat_id: &str) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(format!("primary {vrchat_id}"));
        Ok(())
    }
    fn report(&self, vrchat_id: &str) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(format!("report {vrchat_id}"));
        Ok(())
    }
    fn remove(&self, vrchat_id: &str) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(format!("remove {vrchat_id}"));
        self.linked.borrow_mut().retain(|a| a.vrchat_id != vrchat_id);
        Ok(())
    }
    fn send_proof(&self, vrchat_id: &str, to: &str) -> Option<anyhow::Result<String>> {
        (self.session.as_deref() == Some(vrchat_id)).then(|| {
            self.calls.borrow_mut().push(format!("send {vrchat_id} -> {to}"));
            Ok("frq_00000000-0000-4000-8000-0000000000f1".to_string())
        })
    }
    fn pause(&self, _: Duration) {
        self.calls.borrow_mut().push("pause".into());
    }
}

/// A linker for member `who`, its questions kept in a scratch file of this test.
fn linker(name: &str, who: &str) -> Linker {
    let dir = std::env::temp_dir().join(format!("orbiters-vrchat-link-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut l = Linker { store: Some(dir.join("asked.json")), ..Default::default() };
    l.follow(Some(who.into()));
    l
}

fn played(id: &str, session: bool) -> Playing {
    Playing { vrchat_id: id.into(), name: "Nova".into(), session }
}

/// Seen here: `id` played (by the roster), and this app's session of it when `session`.
fn seen_as(id: &str, session: bool) -> Seen {
    Seen { played: Some(played(id, session)), session: session.then(|| played(id, true)) }
}

/// What a press sees when it runs: always `seen`.
fn still(seen: Seen) -> impl Fn() -> Seen {
    move || seen.clone()
}

const FRQ: &str = "frq_00000000-0000-4000-8000-0000000000f1";

#[test]
fn the_account_played_is_offered_with_a_popup_once_and_not_when_closed_linked_or_refused() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("offer", "https://orbiters.test|7");
    let nova = seen_as(NOVA, false);
    let now = still(nova.clone());
    assert_eq!(l.status(&nova).offer, None, "nothing before Orbiters answered");
    l.read(&fake, Instant::now());
    let offer = l.status(&nova).offer.unwrap();
    assert_eq!((offer.vrchat_id.as_str(), offer.popup, offer.session), (NOVA, true, false));
    // The popup closed: the section stays, the popup does not come back (also in a later run of the app).
    l.press(Ask::PopupClosed { vrchat_id: NOVA.into() }, &fake, &now);
    assert!(!l.status(&nova).offer.unwrap().popup);
    let mut later = Linker { store: l.store.clone(), ..Default::default() };
    later.follow(Some("https://orbiters.test|7".into()));
    later.read(&fake, Instant::now());
    assert!(!later.status(&nova).offer.unwrap().popup);
    // Another member on this computer is asked as if new.
    let mut other = Linker { store: l.store.clone(), ..Default::default() };
    other.follow(Some("https://orbiters.test|8".into()));
    other.read(&fake, Instant::now());
    assert!(other.status(&nova).offer.unwrap().popup);
    // Not now: gone for this run only.
    l.press(Ask::NotNow { vrchat_id: NOVA.into() }, &fake, &now);
    assert_eq!(l.status(&nova).offer, None);
    later.read(&fake, Instant::now());
    assert!(later.status(&nova).offer.is_some());
    // Don't ask again for this account: never again, whatever the run.
    later.press(Ask::Never { vrchat_id: NOVA.into() }, &fake, &now);
    let mut again = Linker { store: l.store.clone(), ..Default::default() };
    again.follow(Some("https://orbiters.test|7".into()));
    again.read(&fake, Instant::now());
    assert_eq!(again.status(&nova).offer, None);
    assert!(again.status(&seen_as(KITE, false)).offer.is_some(), "only that account");
    // The gate closed: nothing offered.
    let closed = Fake::default();
    let mut shut = linker("closed", "m");
    shut.read(&closed, Instant::now());
    assert_eq!(shut.status(&nova).offer, None);
    assert!(fake.called().is_empty(), "nothing was linked by looking");
}

#[test]
fn yes_links_at_once_without_a_session_and_sends_nothing_from_vrchat() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("claim", "m");
    let nova = seen_as(NOVA, false);
    l.read(&fake, Instant::now());
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(nova.clone()));
    assert_eq!(fake.called(), [format!("claim {NOVA} Nova")]);
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: false }));
    let status = l.status(&nova);
    assert_eq!(status.offer, None);
    assert!(status.accounts.iter().any(|a| a.vrchat_id == NOVA && !a.proven && a.primary));
    // A press for an account that is not the one played does nothing.
    l.press(Ask::Link { vrchat_id: KITE.into() }, &fake, &still(nova));
    assert_eq!(fake.called().len(), 1);
}

#[test]
fn yes_with_this_apps_session_of_that_account_also_proves_it() {
    let fake = Fake { open: true, session: Some(NOVA.into()), pending: RefCell::new(1), ..Default::default() };
    let mut l = linker("session", "m");
    let nova = seen_as(NOVA, true);
    l.read(&fake, Instant::now());
    assert!(l.status(&nova).offer.unwrap().session);
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(nova.clone()));
    // The challenge comes first (this member's, for that account); what the session sends after it answers it.
    assert_eq!(fake.called(), [format!("claim {NOVA} Nova"), format!("challenge {NOVA} ch1"), format!("send {NOVA} -> {BOT}"), format!("prove ch1 {FRQ}"), "pause".into(), format!("prove ch1 {FRQ}")]);
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: true }));
    assert!(l.status(&nova).accounts.iter().any(|a| a.vrchat_id == NOVA && a.proven));
}

#[test]
fn an_account_linked_elsewhere_is_never_taken_by_a_claim_and_moves_only_with_proof() {
    let fake = Fake { open: true, elsewhere: vec![NOVA.into()], ..Default::default() };
    let mut l = linker("elsewhere", "m");
    l.read(&fake, Instant::now());
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(seen_as(NOVA, false)));
    assert_eq!(l.said, Some(Said::Elsewhere { name: "Nova".into() }));
    // b1203 r3: the account taken elsewhere can be reported from there, once.
    assert_eq!(l.status(&seen_as(NOVA, false)).about.as_deref(), Some(NOVA));
    l.press(Ask::Report { vrchat_id: NOVA.into() }, &fake, &still(Seen::default()));
    assert_eq!(l.said, Some(Said::Reported { name: "Nova".into() }));
    assert_eq!(l.status(&seen_as(NOVA, false)).about, None);
    assert!(fake.called().ends_with(&[format!("report {NOVA}")]));
    assert!(!fake.called().iter().any(|c| c.starts_with("prove") || c.starts_with("send") || c.starts_with("challenge")));
    let proving = Fake { open: true, elsewhere: vec![NOVA.into()], session: Some(NOVA.into()), ..Default::default() };
    let mut l = linker("elsewhere-proof", "m");
    l.read(&proving, Instant::now());
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &proving, &still(seen_as(NOVA, true)));
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: true }));
    // A proof Orbiters already counted (another member's challenge) proves nothing here: the person is told.
    let used = Fake { open: true, elsewhere: vec![NOVA.into()], session: Some(NOVA.into()), used: true, ..Default::default() };
    let mut l = linker("elsewhere-used", "m");
    l.read(&used, Instant::now());
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &used, &still(seen_as(NOVA, true)));
    assert_eq!(l.said, Some(Said::Elsewhere { name: "Nova".into() }));
}

#[test]
fn settings_confirms_unlinks_and_chooses_the_primary() {
    let fake = Fake { open: true, session: Some(NOVA.into()), ..Default::default() };
    let mut l = linker("settings", "m");
    fake.linked.borrow_mut().push(Linked { vrchat_id: NOVA.into(), display_name: "Nova".into(), how: links::CLAIMED.into(), proven: false, primary: true, ..Default::default() });
    l.read(&fake, Instant::now());
    // Confirm needs only this app's session of the account (not the game played).
    let session_only = Seen { played: None, session: Some(played(NOVA, true)) };
    let status = l.status(&session_only);
    assert!(status.can_confirm(NOVA) && !status.can_confirm(KITE));
    l.press(Ask::Confirm { vrchat_id: NOVA.into() }, &fake, &still(session_only));
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: true }));
    l.press(Ask::Primary { vrchat_id: KITE.into() }, &fake, &still(Seen::default()));
    l.press(Ask::Unlink { vrchat_id: NOVA.into() }, &fake, &still(Seen::default()));
    assert_eq!(l.said, Some(Said::Unlinked { name: "Nova".into() }));
    assert!(fake.called().ends_with(&[format!("primary {KITE}"), format!("remove {NOVA}")]));
}

#[test]
fn another_member_starts_from_nothing() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("follow", "a");
    l.read(&fake, Instant::now());
    l.said = Some(Said::Unlinked { name: "x".into() });
    assert!(l.follow(Some("b".into())));
    assert!(l.accounts.is_none() && l.said.is_none() && l.store.is_some());
    assert!(!l.follow(Some("b".into())));
}

/// A snapshot where VRChat runs here, its roster holding `run`, and this app's VRChat session is `session`.
fn snapshot(run: Option<crate::state::VrchatRunShown>, session: Option<&str>) -> crate::state::Snapshot {
    let mut s = crate::state::Snapshot::new(Default::default());
    s.vrchat_login.user = session.map(|id| orbiters_core::vrchat_api::User { id: id.into(), display_name: "Nova Session".into(), ..Default::default() });
    s.vrchat.running = run.is_some();
    s.vrchat.runs = run.into_iter().collect();
    s
}

fn run(account_id: Option<&str>) -> crate::state::VrchatRunShown {
    crate::state::VrchatRunShown { pid: 40, profile_known: true, account: Some("Kite".into()), account_id: account_id.map(str::to_owned), logged: true, target: true, ..Default::default() }
}

#[test]
fn the_account_played_is_the_persons_own_game_certain_by_its_log_never_a_session_alone() {
    // Review L10: Home and the popup ask only about the person's own VRChat whose account the roster knows for certain.
    assert_eq!(playing(&snapshot(Some(run(Some(KITE))), None)), Some(Playing { vrchat_id: KITE.into(), name: "Kite".into(), session: false }));
    assert_eq!(playing(&snapshot(Some(run(Some(KITE))), Some(&KITE.to_ascii_uppercase().replace("USR_", "usr_")))).map(|p| (p.vrchat_id, p.session)), Some((KITE.into(), true)), "the same account in the session: Yes proves it");
    // This app's session alone (no game, or a game whose account is not certain) is no account played.
    assert_eq!(playing(&snapshot(None, Some(NOVA))), None);
    assert_eq!(playing(&snapshot(Some(run(None)), Some(NOVA))), None, "a log not certainly its own, or two logs naming one account");
    // A game an agent drives through the bridge, or one the bridge left, is not the person's.
    for driver in [crate::state::VrchatDriverShown::Agent { session: "main".into() }, crate::state::VrchatDriverShown::Left] {
        let mut r = run(Some(KITE));
        r.driver = driver;
        assert_eq!(playing(&snapshot(Some(r), None)), None);
    }
    // A game on another device of the network; a game signed out since.
    let mut s = snapshot(Some(run(Some(KITE))), None);
    s.vrchat.remote = true;
    assert_eq!(playing(&s), None);
    let mut r = run(Some(KITE));
    r.signed_out = true;
    assert_eq!(playing(&snapshot(Some(r), None)), None);
    // Several games: the one followed, never another (the person's other profile is asked when followed).
    let mut s = snapshot(Some(run(Some(KITE))), None);
    let mut other = run(Some(NOVA));
    other.pid = 41;
    other.target = false;
    s.vrchat.runs.insert(0, other);
    assert_eq!(playing(&s).map(|p| p.vrchat_id), Some(KITE.into()));
    s.vrchat.runs[1].target = false;
    assert_eq!(playing(&s), None, "none followed among several: none asked about");
    // The old way (the world's local player by name) counts no more.
    let mut s = snapshot(None, None);
    let mut world = (*s.vrchat.world).clone();
    world.local_player = Some("Kite".into());
    world.players.insert(KITE.into(), "Kite".into());
    s.vrchat.world = world.into();
    s.vrchat.running = true;
    assert_eq!(playing(&s), None);
}

#[test]
fn the_sessions_account_is_offered_in_settings_only_and_linked_on_its_press() {
    let fake = Fake { open: true, session: Some(NOVA.into()), ..Default::default() };
    let mut l = linker("session-offer", "m");
    l.read(&fake, Instant::now());
    let s = snapshot(None, Some(NOVA));
    let seen_now = seen(&s);
    let status = l.status(&seen_now);
    assert_eq!(status.offer, None, "no Home section, no popup");
    let offer = status.session_offer.unwrap();
    assert_eq!((offer.vrchat_id.as_str(), offer.display_name.as_str(), offer.popup), (NOVA, "Nova Session", false));
    // Home's Yes cannot link it (it is not the account played).
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(seen_now.clone()));
    assert!(fake.called().is_empty());
    // Settings' explicit Link: claimed and proven by that session.
    l.press(Ask::LinkSession { vrchat_id: NOVA.into() }, &fake, &still(seen_now.clone()));
    assert_eq!(fake.called()[..3], [format!("claim {NOVA} Nova Session"), format!("challenge {NOVA} ch1"), format!("send {NOVA} -> {BOT}")]);
    assert_eq!(l.said, Some(Said::Linked { name: "Nova Session".into(), proven: true }));
    // When the session's account is the one played, only the offer shows (never twice).
    let both = snapshot(Some(run(Some(KITE))), Some(KITE));
    let fresh = Fake { open: true, ..Default::default() };
    let mut m = linker("session-played", "m");
    m.read(&fresh, Instant::now());
    let status = m.status(&seen(&both));
    assert!(status.offer.is_some() && status.session_offer.is_none());
}

#[test]
fn a_press_acts_on_what_is_seen_when_it_runs_not_when_it_was_shown() {
    // Review L10: shown for Nova, the game switched to Kite before the press ran: nothing is linked.
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("recheck", "m");
    l.read(&fake, Instant::now());
    assert!(l.status(&seen_as(NOVA, false)).offer.is_some());
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(seen_as(KITE, false)));
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(Seen::default()));
    assert!(fake.called().is_empty(), "{:?}", fake.called());
    // The session signed out (or became another account) between the challenge and the send: nothing is sent.
    let proving = Fake { open: true, session: Some(NOVA.into()), ..Default::default() };
    let mut l = linker("recheck-session", "m");
    l.read(&proving, Instant::now());
    let looks = std::cell::Cell::new(0);
    let now = || {
        looks.set(looks.get() + 1);
        if looks.get() == 1 { seen_as(NOVA, true) } else { seen_as(NOVA, false) }
    };
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &proving, &now);
    assert_eq!(proving.called(), [format!("claim {NOVA} Nova"), format!("challenge {NOVA} ch1")]);
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: false }));
}

/// b1203 (Enzo's card stayed on "Reading your linked accounts…" against a server without the route): a read that fails
/// says why (a server without linked accounts, a refused credential, Orbiters' refusal in its words, no answer), never
/// "still reading"; a server without them is asked again every two minutes and the card follows once it answers.
#[test]
fn a_list_that_cannot_be_read_says_why_and_follows_the_server_once_it_answers() {
    let fake = Fake { open: true, read_fails: RefCell::new(Some(404)), ..Default::default() };
    let mut l = linker("unread", "m");
    let start = Instant::now();
    assert_eq!(l.status(&Seen::default()).unread, None, "before the first answer: reading (a read waits 10 s at most)");
    l.read(&fake, start);
    let status = l.status(&Seen::default());
    assert_eq!((status.read, status.unread), (false, Some(Unread::NotOffered)));
    assert_eq!(l.due(start), NOT_OFFERED_EVERY, "asked again in two minutes, quietly");
    l.read(&fake, start + NOT_OFFERED_EVERY);
    assert_eq!(l.due(start + NOT_OFFERED_EVERY), NOT_OFFERED_EVERY, "never longer for a server without them");
    // The server gains the route: the list, and nothing said of a failure.
    *fake.read_fails.borrow_mut() = None;
    l.read(&fake, start + NOT_OFFERED_EVERY * 2);
    let status = l.status(&Seen::default());
    assert_eq!((status.read, status.unread), (true, None));
    // Each other failure, in its own words.
    // A 401 or 425 on this route is no sign-out (b1203 link-401): "not available here yet", asked again in two minutes.
    for (fails, unread) in [(401, Unread::NotOffered), (425, Unread::NotOffered), (403, Unread::Refused { message: "Made-up refusal".into() }), (503, Unread::Unreachable), (0, Unread::Unreachable)] {
        let fake = Fake { open: true, read_fails: RefCell::new(Some(fails)), ..Default::default() };
        let mut l = linker("unread-each", "m");
        l.read(&fake, start);
        assert_eq!(l.status(&Seen::default()).unread, Some(unread), "{fails}");
    }
    // A list read before stays shown when a later read fails (asked again quietly).
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("unread-after", "m");
    l.read(&fake, start);
    *fake.read_fails.borrow_mut() = Some(0);
    l.read(&fake, start + EVERY);
    let status = l.status(&Seen::default());
    assert_eq!((status.read, status.unread), (true, None));
}

