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
        Ok(self.list())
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
    fn prove(&self, vrchat_id: &str, notification: &str) -> anyhow::Result<Accounts> {
        self.calls.borrow_mut().push(format!("prove {vrchat_id} {notification}"));
        if *self.pending.borrow() > 0 {
            *self.pending.borrow_mut() -= 1;
            return Err(refused(409, links::PROOF_PENDING));
        }
        let mut linked = self.linked.borrow_mut();
        linked.retain(|a| a.vrchat_id != vrchat_id);
        let primary = linked.is_empty();
        linked.push(Linked { vrchat_id: vrchat_id.into(), display_name: "Nova".into(), how: links::SESSION.into(), proven: true, primary, ..Default::default() });
        drop(linked);
        Ok(self.list())
    }
    fn primary(&self, vrchat_id: &str) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(format!("primary {vrchat_id}"));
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

#[test]
fn the_account_played_is_offered_with_a_popup_once_and_not_when_closed_linked_or_refused() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("offer", "https://orbiters.test|7");
    let nova = played(NOVA, false);
    assert_eq!(l.status(Some(&nova)).offer, None, "nothing before Orbiters answered");
    l.read(&fake, Instant::now());
    let offer = l.status(Some(&nova)).offer.unwrap();
    assert_eq!((offer.vrchat_id.as_str(), offer.popup, offer.session), (NOVA, true, false));
    // The popup closed: the section stays, the popup does not come back (also in a later run of the app).
    l.press(Ask::PopupClosed { vrchat_id: NOVA.into() }, &fake, Some(&nova));
    assert!(!l.status(Some(&nova)).offer.unwrap().popup);
    let mut later = Linker { store: l.store.clone(), ..Default::default() };
    later.follow(Some("https://orbiters.test|7".into()));
    later.read(&fake, Instant::now());
    assert!(!later.status(Some(&nova)).offer.unwrap().popup);
    // Another member on this computer is asked as if new.
    let mut other = Linker { store: l.store.clone(), ..Default::default() };
    other.follow(Some("https://orbiters.test|8".into()));
    other.read(&fake, Instant::now());
    assert!(other.status(Some(&nova)).offer.unwrap().popup);
    // Not now: gone for this run only.
    l.press(Ask::NotNow { vrchat_id: NOVA.into() }, &fake, Some(&nova));
    assert_eq!(l.status(Some(&nova)).offer, None);
    later.read(&fake, Instant::now());
    assert!(later.status(Some(&nova)).offer.is_some());
    // Don't ask again for this account: never again, whatever the run.
    later.press(Ask::Never { vrchat_id: NOVA.into() }, &fake, Some(&nova));
    let mut again = Linker { store: l.store.clone(), ..Default::default() };
    again.follow(Some("https://orbiters.test|7".into()));
    again.read(&fake, Instant::now());
    assert_eq!(again.status(Some(&nova)).offer, None);
    assert!(again.status(Some(&played(KITE, false))).offer.is_some(), "only that account");
    // The gate closed: nothing offered.
    let closed = Fake::default();
    let mut shut = linker("closed", "m");
    shut.read(&closed, Instant::now());
    assert_eq!(shut.status(Some(&nova)).offer, None);
    assert!(fake.called().is_empty(), "nothing was linked by looking");
}

#[test]
fn yes_links_at_once_without_a_session_and_sends_nothing_from_vrchat() {
    let fake = Fake { open: true, ..Default::default() };
    let mut l = linker("claim", "m");
    let nova = played(NOVA, false);
    l.read(&fake, Instant::now());
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, Some(&nova));
    assert_eq!(fake.called(), [format!("claim {NOVA} Nova")]);
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: false }));
    let status = l.status(Some(&nova));
    assert_eq!(status.offer, None);
    assert!(status.accounts.iter().any(|a| a.vrchat_id == NOVA && !a.proven && a.primary));
    // A press for an account that is not the one played does nothing.
    l.press(Ask::Link { vrchat_id: KITE.into() }, &fake, Some(&nova));
    assert_eq!(fake.called().len(), 1);
}

#[test]
fn yes_with_this_apps_session_of_that_account_also_proves_it() {
    let fake = Fake { open: true, session: Some(NOVA.into()), pending: RefCell::new(1), ..Default::default() };
    let mut l = linker("session", "m");
    let nova = played(NOVA, true);
    l.read(&fake, Instant::now());
    assert!(l.status(Some(&nova)).offer.unwrap().session);
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, Some(&nova));
    let frq = "frq_00000000-0000-4000-8000-0000000000f1";
    assert_eq!(fake.called(), [format!("claim {NOVA} Nova"), format!("send {NOVA} -> {BOT}"), format!("prove {NOVA} {frq}"), "pause".into(), format!("prove {NOVA} {frq}")]);
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: true }));
    assert!(l.status(Some(&nova)).accounts.iter().any(|a| a.vrchat_id == NOVA && a.proven));
}

#[test]
fn an_account_linked_elsewhere_is_never_taken_by_a_claim_and_moves_only_with_proof() {
    let fake = Fake { open: true, elsewhere: vec![NOVA.into()], ..Default::default() };
    let mut l = linker("elsewhere", "m");
    l.read(&fake, Instant::now());
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &fake, Some(&played(NOVA, false)));
    assert_eq!(l.said, Some(Said::Elsewhere { name: "Nova".into() }));
    assert!(!fake.called().iter().any(|c| c.starts_with("prove") || c.starts_with("send")));
    let proving = Fake { open: true, elsewhere: vec![NOVA.into()], session: Some(NOVA.into()), ..Default::default() };
    let mut l = linker("elsewhere-proof", "m");
    l.read(&proving, Instant::now());
    l.press(Ask::Link { vrchat_id: NOVA.into() }, &proving, Some(&played(NOVA, true)));
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: true }));
}

#[test]
fn settings_confirms_unlinks_and_chooses_the_primary() {
    let fake = Fake { open: true, session: Some(NOVA.into()), ..Default::default() };
    let mut l = linker("settings", "m");
    fake.linked.borrow_mut().push(Linked { vrchat_id: NOVA.into(), display_name: "Nova".into(), how: links::CLAIMED.into(), proven: false, primary: true, ..Default::default() });
    l.read(&fake, Instant::now());
    let status = l.status(Some(&played(NOVA, true)));
    assert!(status.can_confirm(NOVA) && !status.can_confirm(KITE));
    l.press(Ask::Confirm { vrchat_id: NOVA.into() }, &fake, Some(&played(NOVA, true)));
    assert_eq!(l.said, Some(Said::Linked { name: "Nova".into(), proven: true }));
    l.press(Ask::Primary { vrchat_id: KITE.into() }, &fake, None);
    l.press(Ask::Unlink { vrchat_id: NOVA.into() }, &fake, None);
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

#[test]
fn the_account_played_is_the_logs_local_player_else_this_apps_session() {
    let mut s = crate::state::Snapshot::new(Default::default());
    assert_eq!(playing(&s), None);
    s.vrchat_login.user = Some(orbiters_core::vrchat_api::User { id: NOVA.into(), display_name: "Nova".into(), ..Default::default() });
    assert_eq!(playing(&s), Some(played(NOVA, true)));
    let mut world = (*s.vrchat.world).clone();
    world.local_player = Some("Kite".into());
    world.players.insert(KITE.into(), "Kite".into());
    world.players.insert("name:Someone".into(), "Someone".into());
    s.vrchat.world = world.into();
    assert_eq!(playing(&s), Some(played(NOVA, true)), "a log is read only while VRChat runs here");
    s.vrchat.running = true;
    assert_eq!(playing(&s), Some(Playing { vrchat_id: KITE.into(), name: "Kite".into(), session: false }), "the game's account, not the session's");
}
