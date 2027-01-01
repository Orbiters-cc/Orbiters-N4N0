//! Presence linking against a fake Orbiters service.
use super::*;
use orbiters_core::account::ApiError;
use orbiters_core::vrchat_links::Linked;
use std::cell::RefCell;

const NOVA: &str = "usr_00000000-0000-4000-8000-0000000000a1";
const KITE: &str = "usr_00000000-0000-4000-8000-0000000000a2";
#[derive(Default)]
struct Fake {
    open: bool,
    linked: RefCell<Vec<Linked>>,
    /// Accounts another member holds.
    elsewhere: Vec<String>,
    /// The list read fails: with this HTTP status (and Orbiters' words), or (0) with no answer at all.
    read_fails: RefCell<Option<u16>>,
    calls: RefCell<Vec<String>>,
}

fn refused(status: u16, code: &str) -> anyhow::Error {
    ApiError { status, message: format!("refused: {code}"), code: Some(code.into()) }.into()
}

impl Fake {
    fn list(&self) -> Accounts {
        Accounts { accounts: self.linked.borrow().clone(), max: 5, ..Default::default() }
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
        self.linked.borrow_mut().push(Linked {
            vrchat_id: vrchat_id.into(),
            display_name: name.into(),
            how: links::CLAIMED.into(),
            proven: false,
            primary,
            ..Default::default()
        });
        Ok(self.list())
    }
    fn preview(&self, id: &str) -> anyhow::Result<links::Preview> {
        self.calls.borrow_mut().push(format!("preview {id}"));
        Ok(links::Preview {
            vrchat_id: id.into(),
            display_name: "Nova".into(),
            image_url: "https://example.test/portrait".into(),
            elsewhere: self.elsewhere.iter().any(|e| e == id),
        })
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
    Playing { vrchat_id: id.into(), name: "Nova".into(), picture: if session { "local".into() } else { String::new() } }
}

/// Seen here: `id` played (by the roster), and this app's session of it when `session`.
fn seen_as(id: &str, session: bool) -> Seen {
    Seen { played: Some(played(id, session)), session: session.then(|| played(id, true)), ..Default::default() }
}

/// What a press sees when it runs: always `seen`.
fn still(seen: Seen) -> impl Fn() -> Seen {
    move || seen.clone()
}

#[test]
fn the_account_played_is_offered_with_a_popup_once_and_not_when_closed_linked_or_refused() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("offer", "https://orbiters.test|7");
    let nova = seen_as(NOVA, false);
    let now = still(nova.clone());
    assert_eq!(l.status(&nova).offer, None, "nothing before Orbiters answered");
    l.read(&fake, Instant::now());
    let offer = l.status(&nova).offer.unwrap();
    assert_eq!((offer.vrchat_id.as_str(), offer.popup), (NOVA, true));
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
    assert!(!l.status(&nova).manual_offer.unwrap().popup);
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

/// Batch 1329: many members without a link had played with N4N0 and given no answer. The cross is no answer: the question comes
/// back another day, "Not now" after a week, three times in all; a yes or "Don't ask again" ends it. A store written by a version that
/// asked once counts that time.
#[test]
fn the_question_put_away_comes_back_another_day_three_times_at_most() {
    let (day, now) = (24 * 3600, 1_800_000_000);
    let mut a = Asked::default();
    assert!(a.up(NOVA, now));
    a.put_away(NOVA, now + AFTER_CLOSED);
    assert!(!a.up(NOVA, now + AFTER_CLOSED - 1) && a.up(NOVA, now + day) && a.up(KITE, now));
    a.put_away(NOVA, now + day + AFTER_NOT_NOW);
    assert!(!a.up(NOVA, now + 7 * day) && a.up(NOVA, now + 8 * day));
    a.put_away(NOVA, now + 8 * day + AFTER_CLOSED);
    assert!(!a.up(NOVA, now + 400 * day), "three times in all");
    let old: Asked = serde_json::from_str(&format!(r#"{{"popped":["{NOVA}"]}}"#)).unwrap();
    assert!(old.up(NOVA, now), "asked once by the version before");
    let mut yes = Asked::default();
    yes.answered(NOVA);
    let mut never = old.clone();
    never.never.insert(NOVA.into());
    assert!(!yes.up(NOVA, now + 400 * day) && !never.up(NOVA, now));
    // Twice more for who was asked once, not three times.
    let mut old = old;
    old.put_away(NOVA, now);
    old.put_away(NOVA, now);
    assert!(!old.up(NOVA, now + 400 * day));
}

/// The owner, batch 1296: the id of a VRChat account not linked yet goes to Orbiters after Yes, not to put the question. Every read of the
/// list with the account played, and every other answer, name it to nobody.
#[test]
fn an_account_not_linked_is_not_named_to_orbiters_before_yes() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("before-yes", "m");
    let nova = seen_as(NOVA, true);
    l.played = Some(NOVA.into());
    for ask in [Ask::Refresh, Ask::PopupClosed { vrchat_id: NOVA.into() }, Ask::NotNow { vrchat_id: NOVA.into() }, Ask::Never { vrchat_id: NOVA.into() }] {
        l.read(&fake, Instant::now());
        l.press(ask, &fake, &still(nova.clone()));
    }
    let status = l.status(&nova);
    assert_eq!(status.manual_offer.unwrap().display_name, "Nova");
    assert_eq!(fake.called(), Vec::<String>::new());
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(nova));
    assert_eq!(fake.called(), [format!("preview {NOVA}"), format!("claim {NOVA} Nova")]);
}

#[test]
fn yes_links_at_once_without_a_session_and_sends_nothing_from_vrchat() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("claim", "m");
    let nova = seen_as(NOVA, false);
    l.read(&fake, Instant::now());
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(nova.clone()));
    assert_eq!(fake.called(), [format!("preview {NOVA}"), format!("claim {NOVA} Nova")]);
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: false }));
    let status = l.status(&nova);
    assert_eq!(status.offer, None);
    assert!(status.accounts.iter().any(|a| a.vrchat_id == NOVA && !a.proven && a.primary));
    // A press for an account that is not the one played does nothing.
    l.press(Ask::Link { vrchat_id: KITE.into() }, &fake, &still(nova));
    assert_eq!(fake.called().len(), 2);
}

#[test]
fn even_with_a_vrchat_session_yes_only_claims_the_played_account() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("session", "m");
    let nova = seen_as(NOVA, true);
    l.read(&fake, Instant::now());
    assert_eq!(l.status(&nova).offer.unwrap().image_url, "local");
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(nova.clone()));
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(nova));
    assert_eq!(fake.called(), [format!("preview {NOVA}"), format!("claim {NOVA} Nova")]);
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: false }));
}

#[test]
fn an_account_linked_elsewhere_is_said_after_yes_and_never_taken() {
    let fake = Fake { open: true, elsewhere: vec![NOVA.into()], ..Default::default() };
    let mut l = linker("elsewhere", "m");
    l.played = Some(NOVA.into());
    l.read(&fake, Instant::now());
    let offer = l.status(&seen_as(NOVA, false)).offer.unwrap();
    assert_eq!((offer.display_name.as_str(), offer.elsewhere), ("Nova", false), "asked with what is known here");
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(seen_as(NOVA, true)));
    assert_eq!(l.said, Some(Said::Elsewhere { name: "Nova".into() }));
    assert!(l.status(&seen_as(NOVA, false)).offer.is_none());
    assert_eq!(fake.called(), [format!("preview {NOVA}")], "held by another member: nothing is claimed");
    // b1203 r3: the account taken elsewhere can be reported from there, once.
    assert_eq!(l.status(&seen_as(NOVA, false)).about.as_deref(), Some(NOVA));
    l.press(Ask::Report { vrchat_id: NOVA.into() }, &fake, &still(Seen::default()));
    assert_eq!(l.said, Some(Said::Reported { name: "Nova".into() }));
    assert_eq!(l.status(&seen_as(NOVA, false)).about, None);
    assert!(fake.called().ends_with(&[format!("report {NOVA}")]));
    assert!(!fake.called().iter().any(|c| c.starts_with("prove") || c.starts_with("send") || c.starts_with("challenge")));
}

#[test]
fn settings_unlinks_and_chooses_the_primary() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("settings", "m");
    fake.linked.borrow_mut().push(Linked {
        vrchat_id: NOVA.into(),
        display_name: "Nova".into(),
        how: links::CLAIMED.into(),
        proven: false,
        primary: true,
        ..Default::default()
    });
    l.read(&fake, Instant::now());
    l.press(Ask::Primary { vrchat_id: KITE.into() }, &fake, &still(Seen::default()));
    l.press(Ask::Unlink { vrchat_id: NOVA.into() }, &fake, &still(Seen::default()));
    assert_eq!(l.said, Some(Said::Unlinked { name: "Nova".into() }));
    assert!(fake.called().ends_with(&[format!("primary {KITE}"), format!("remove {NOVA}")]));
}

/// Batch 1297: what the list says of an account, for what Orbiters takes for a proven link alone.
#[test]
fn an_accounts_standing_is_what_the_list_says_of_it() {
    let account = |id: &str, proven: bool| Linked { vrchat_id: id.into(), proven, ..Default::default() };
    let of = |status: &Status| [NOVA, KITE].map(|id| status.standing(id));
    assert_eq!(of(&Status::default()), [Standing::Reading; 2], "the first read is under way");
    assert_eq!(of(&Status { unread: Some(Unread::Unreachable), ..Default::default() }), [Standing::Unknown; 2]);
    assert_eq!(of(&Status { read: true, ..Default::default() }), [Standing::Unproven; 2], "nothing is linked");
    let status = Status { read: true, accounts: vec![account(&NOVA.to_uppercase(), true), account(KITE, false)], ..Default::default() };
    assert_eq!(of(&status), [Standing::Proven, Standing::Unproven], "a claim is not proven");
    // Batch 1329: a server where a claim is enough for "Want to play with you" says so; an account not linked stays what it is.
    let status = Status { friends_on_claim: true, ..status };
    assert_eq!(of(&status), [Standing::Proven, Standing::Claimed]);
    assert_eq!(Status { accounts: Vec::new(), ..status }.standing(NOVA), Standing::Unproven);
}

/// Batch 1297: an account without a proven link is never named; one refused all the same waits an hour, or until its link changes or
/// another account is on show.
#[test]
fn a_refused_account_is_asked_for_again_when_its_link_changes_or_after_an_hour() {
    let start = Instant::now();
    let mut u = Unlinked::default();
    assert!(u.wait(NOVA, Standing::Reading, start).is_some() && u.wait(NOVA, Standing::Unproven, start).is_some());
    assert!(u.wait(NOVA, Standing::Unproven, start + UNLINKED_EVERY * 10).is_some(), "however long");
    for standing in [Standing::Unknown, Standing::Proven] {
        let mut u = Unlinked::default();
        assert_eq!(u.wait(NOVA, standing, start), None);
        u.refused(NOVA, start);
        assert_eq!(u.wait(NOVA, standing, start), Some(UNLINKED_EVERY));
        assert_eq!(u.wait(NOVA, standing, start + UNLINKED_EVERY), None, "after its time");
        u.refused(NOVA, start);
        assert_eq!(u.wait(KITE, standing, start), None, "another account");
    }
    // The list came, and shows it proven.
    let mut u = Unlinked::default();
    assert_eq!(u.wait(NOVA, Standing::Unknown, start), None);
    u.refused(NOVA, start);
    assert_eq!(u.wait(NOVA, Standing::Proven, start), None);
    // Refused with a list that was behind: the link went, then was made again.
    u.refused(NOVA, start);
    assert!(u.wait(NOVA, Standing::Proven, start).is_some() && u.wait(NOVA, Standing::Unproven, start).is_some());
    assert_eq!(u.wait(NOVA, Standing::Proven, start), None);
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
    #[cfg(target_os = "macos")]
    {
        s.launcher.desktop_game = run.as_ref().map(|r| r.pid);
    }
    s.vrchat.running = run.is_some();
    s.vrchat.runs = run.into_iter().collect();
    s
}

fn run(account_id: Option<&str>) -> crate::state::VrchatRunShown {
    crate::state::VrchatRunShown {
        pid: 40,
        profile_known: true,
        account: Some("Kite".into()),
        account_id: account_id.map(str::to_owned),
        logged: true,
        target: true,
        ..Default::default()
    }
}

#[test]
fn the_account_played_is_the_persons_own_game_certain_by_its_log_never_a_session_alone() {
    // Review L10: Home and the popup ask only about the person's own VRChat whose account the roster knows for certain.
    assert_eq!(playing(&snapshot(Some(run(Some(KITE))), None)), Some(Playing { vrchat_id: KITE.into(), name: "Kite".into(), picture: String::new() }));
    assert_eq!(playing(&snapshot(Some(run(Some(KITE))), Some(&KITE.to_ascii_uppercase().replace("USR_", "usr_")))).map(|p| p.vrchat_id), Some(KITE.into()));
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

/// The owner, 2027-01-01: remove steps. What the app knows by itself is enough to ask: the account the person signed in to here, and the
/// one just played, whose question stays when VRChat closes. Always the account played now, when there is one.
#[test]
fn the_question_does_not_wait_for_vrchat_to_be_open() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("session-offer", "m");
    l.read(&fake, Instant::now());
    let seen_now = seen(&snapshot(None, Some(NOVA)));
    assert_eq!(l.status(&seen_now).offer.unwrap().vrchat_id, NOVA);
    let kite = Seen { played: Some(played(KITE, false)), ..seen_now.clone() };
    assert_eq!(l.status(&kite).offer.unwrap().vrchat_id, KITE, "the account played comes first");
    let closed = Seen { last: Some(played(KITE, false)), ..seen_now.clone() };
    assert_eq!(l.status(&closed).offer.unwrap().vrchat_id, KITE, "VRChat was closed: its question stays");
    assert!(fake.called().is_empty(), "named to nobody before Yes");
    l.press(Ask::Link { vrchat_id: KITE.into() }, &fake, &still(seen_now.clone()));
    assert!(fake.called().is_empty(), "no longer the one asked about when the press runs");
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &still(seen_now));
    // (By the name the session knows it by.)
    assert_eq!(fake.called(), [format!("preview {NOVA}"), format!("claim {NOVA} Nova Session")]);
}

/// Nobody signed in to Orbiters: one Yes opens the sign-in and links when it is done. "Not now" and "Don't ask again" hold over the
/// sign-in, one made after the wait links nothing, and neither does a change from one member to another.
#[test]
fn a_yes_before_the_sign_in_links_when_it_is_done() {
    let fake = Fake { open: true, ..Default::default() };
    let nova = seen_as(NOVA, false);
    let fresh = |name: &str| {
        let mut l = linker(name, "x");
        l.follow(None);
        l.last = Some(played(NOVA, false));
        l
    };
    let mut l = fresh("nobody-yes");
    let status = l.signed_out(&nova);
    assert!(status.sign_in && !status.read && status.about.is_none());
    assert!(!status.offer.unwrap().popup, "on the page alone: a browser opens");
    assert!(!l.press_signed_out(Ask::Link { vrchat_id: KITE.into() }, &nova), "another account than the one seen");
    assert!(l.press_signed_out(Ask::Link { vrchat_id: NOVA.into() }, &nova));
    assert_eq!(l.signed_out(&nova).about.as_deref(), Some(NOVA));
    assert!(fake.called().is_empty());
    assert!(l.follow(Some("m".into())));
    assert_eq!(l.last, Some(played(NOVA, false)), "of this computer");
    // The list could not be read at once: it waits for the next read.
    *fake.read_fails.borrow_mut() = Some(0);
    l.read(&fake, Instant::now());
    l.settle(&Seen::default(), &fake, Instant::now());
    assert!(fake.called().is_empty() && l.wanted.is_some());
    *fake.read_fails.borrow_mut() = None;
    l.read(&fake, Instant::now());
    l.settle(&Seen::default(), &fake, Instant::now());
    assert_eq!(fake.called(), [format!("preview {NOVA}"), format!("claim {NOVA} Nova")]);
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: false }));
    l.settle(&nova, &fake, Instant::now());
    assert_eq!(fake.called().len(), 2, "once");

    // Linked to the member already: nothing to do.
    let mut l = fresh("nobody-linked");
    l.press_signed_out(Ask::Link { vrchat_id: NOVA.into() }, &nova);
    l.follow(Some("m".into()));
    l.read(&fake, Instant::now());
    l.settle(&nova, &fake, Instant::now());
    assert!(fake.called().len() == 2 && l.wanted.is_none());

    // Signed in long after, or as a second member after the first.
    let fake = Fake { open: true, ..Default::default() };
    let mut l = fresh("nobody-late");
    l.press_signed_out(Ask::Link { vrchat_id: NOVA.into() }, &nova);
    l.follow(Some("m".into()));
    l.read(&fake, Instant::now());
    l.settle(&nova, &fake, Instant::now() + WANTED_FOR + Duration::from_secs(1));
    let mut l = fresh("nobody-other");
    l.press_signed_out(Ask::Link { vrchat_id: NOVA.into() }, &nova);
    l.follow(Some("m".into()));
    l.follow(Some("n".into()));
    l.read(&fake, Instant::now());
    l.settle(&nova, &fake, Instant::now());
    assert!(fake.called().is_empty());

    let mut l = fresh("nobody-not-now");
    assert!(!l.press_signed_out(Ask::NotNow { vrchat_id: NOVA.into() }, &nova));
    assert!(!l.signed_out(&nova).sign_in && l.signed_out(&nova).offer.is_none());
    l.follow(Some("m".into()));
    l.read(&fake, Instant::now());
    assert!(l.status(&nova).offer.is_none() && l.status(&nova).manual_offer.is_some());
    let mut l = fresh("nobody-never");
    l.press_signed_out(Ask::Never { vrchat_id: NOVA.into() }, &nova);
    let mut later = Linker { store: l.store.clone(), ..Default::default() };
    assert!(later.signed_out(&nova).offer.is_none(), "in a later run too");
    assert!(later.press_signed_out(Ask::Link { vrchat_id: KITE.into() }, &seen_as(KITE, false)), "only that account");
}

/// An account Orbiters linked by name becomes the member's own once it is seen playing here: told once, without a question. Another
/// account played is asked about as always.
#[test]
fn an_account_linked_by_name_is_the_members_own_once_it_plays_here() {
    let fake = Fake { open: true, ..Default::default() };
    fake.linked.borrow_mut().push(Linked { vrchat_id: NOVA.into(), display_name: "Nova".into(), how: links::NAME_MATCH.into(), primary: true, ..Default::default() });
    let mut l = linker("by-name", "m");
    l.read(&fake, Instant::now());
    l.settle(&seen_as(KITE, false), &fake, Instant::now());
    assert!(fake.called().is_empty());
    assert_eq!(l.status(&seen_as(KITE, false)).offer.unwrap().vrchat_id, KITE);
    assert!(l.status(&seen_as(NOVA, false)).offer.is_none());
    l.settle(&seen_as(NOVA, false), &fake, Instant::now());
    l.settle(&seen_as(NOVA, false), &fake, Instant::now());
    assert_eq!(fake.called(), [format!("claim {NOVA} Nova")]);
    assert_eq!(l.said, None, "no screen for it");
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
    for (fails, unread) in [
        (401, Unread::NotOffered),
        (425, Unread::NotOffered),
        (403, Unread::Refused { message: "Made-up refusal".into() }),
        (503, Unread::Unreachable),
        (0, Unread::Unreachable),
    ] {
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

#[cfg(target_os = "macos")]
#[test]
fn no_mac_link_offer_from_a_leftover_roster() {
    let mut s = snapshot(Some(run(Some(KITE))), None);
    s.launcher.desktop_game = None;
    assert!(playing(&s).is_none());
    s.launcher.desktop_game = Some(41);
    assert!(playing(&s).is_none());
    s.launcher.desktop_game = Some(40);
    s.settings.osc.remote.typed = Some(std::net::Ipv4Addr::new(192, 168, 0, 9));
    assert!(playing(&s).is_none());
}

/// Batch 1297: what needs a proven link waits for this list, and the proof is made on Orbiters. An account linked here is looked at
/// every half minute until it is proven, for ten minutes; the person back at the window has it read at once, but not when it was read a
/// moment ago, nor once every account here is proven.
#[test]
fn a_link_proven_on_orbiters_is_seen_within_seconds() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("proof", "m");
    let nova = seen_as(NOVA, false);
    let now = still(nova.clone());
    let start = Instant::now();
    l.read(&fake, start);
    assert_eq!(l.due(start), EVERY, "nothing linked here");
    l.press(Ask::Look, &fake, &now);
    assert_eq!(l.due(start), EVERY, "read a moment ago");
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, &now);
    assert_eq!(l.due(start), PROOF_EVERY);
    let later = Instant::now() + PROOF_FOR;
    l.read(&fake, later);
    assert_eq!(l.due(later), EVERY, "not for ever");
    // Back at the window, a while after the last read.
    let Some(long_ago) = Instant::now().checked_sub(PROOF_EVERY) else { return };
    l.read(&fake, long_ago);
    l.press(Ask::Look, &fake, &now);
    assert_eq!(l.due(Instant::now()), Duration::ZERO);
    fake.linked.borrow_mut()[0].proven = true;
    l.read(&fake, long_ago);
    assert_eq!(l.status(&nova).standing(NOVA), Standing::Proven);
    assert_eq!(l.due(long_ago), EVERY, "proven: its usual time");
    l.press(Ask::Look, &fake, &now);
    assert_eq!(l.due(long_ago), EVERY, "nothing to look for");
}
