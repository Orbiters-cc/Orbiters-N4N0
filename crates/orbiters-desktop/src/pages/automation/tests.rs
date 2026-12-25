//! The page: when it is in the menu, what its rows are and say.

use super::*;
use orbiters_n4n0_core::automations::{Act, Person, Trigger, Why};
use orbiters_n4n0_core::flows::Last;

const KIRA: &str = "usr_00000000-0000-4000-8000-0000000000b1";
const MOSS: &str = "usr_00000000-0000-4000-8000-0000000000b2";

pub(super) fn signed_in() -> (crate::state::Snapshot, String) {
    let mut snap = crate::state::Snapshot::new(orbiters_core::settings::Settings::default());
    *snap.launcher = orbiters_core::launcher::sample();
    let Source::SignedIn { user_id: me, .. } = snap.launcher.source.clone() else { panic!("the sample is signed in") };
    (snap, me)
}

pub(super) fn watch(account: &str, on: bool) -> Watch {
    Watch { id: 1, account: account.into(), friend: KIRA.into(), name: "Kira".into(), when: When::JoinMe, every: false, made_at: 0, armed: true, fired: 0, contains: None, on, by: Default::default() }
}

pub(super) fn flow(id: u64, account: &str) -> Flow {
    Flow { id, account: account.into(), on: true, ..Flow::new(Start::Friend { who: Who::Anyone, when: When::Online, contains: None }, vec![Step::Tell { text: String::new() }]) }
}

/// b1216/shell [5]: the side menu has the page exactly when it has something of the signed-in account to list: nothing,
/// another account's and a signed-out list are none; an alert or a flow of the account, on or off, is, one of a newer version too.
#[test]
fn the_menu_shows_the_page_only_with_something_to_list() {
    let (mut snap, me) = signed_in();
    assert!(!in_menu(&snap), "nothing yet");
    snap.friend_watch.watches = vec![watch(MOSS, true)];
    assert!(!any(&snap), "another account's alert is not listed here");
    snap.friend_watch.watches = vec![watch(&me, false)];
    assert!(in_menu(&snap), "the account's alert, even switched off, is listed");
    snap.friend_watch.watches.clear();
    snap.automations.account = Some(me.clone());
    snap.automations.flows = vec![Flow { on: false, ..flow(1, &me) }];
    assert!(in_menu(&snap));
    snap.automations.flows.clear();
    snap.automations.newer = vec![(4, String::new())];
    assert!(in_menu(&snap));
    snap.launcher.source = Source::Nothing;
    assert!(!any(&snap), "signed out the page lists nothing");
}

/// Flows, rules and alerts are one list, of the account signed in; what went wrong comes first; people have the names they have now.
#[test]
fn one_list_of_all_three_with_what_went_wrong_first() {
    let (mut snap, me) = signed_in();
    let friend = snap.launcher.friends[0].clone();
    let rule = |id: u64, account: &str| Rule { id, account: account.into(), trigger: Trigger::InviteRequest { from: vec![Person::new(&friend.id, "Their old name")] }, conditions: vec![], act: Act::InviteToMyInstance, until: None, by: SetBy::Me, made_at: 0, paused: false, last_acted: None, acted: 0 };
    let broken = Flow { last: Some(Last { at: 5, went: Went::Failed { step: 0, text: "VRChat said no".into() } }), ..flow(2, &me) };
    snap.automations.account = Some(me.clone());
    snap.automations.flows = vec![flow(1, &me), broken, flow(3, MOSS)];
    snap.automations.rules = vec![rule(1, &me), rule(2, MOSS)];
    snap.friend_watch.watches = vec![watch(&me, true), watch(MOSS, true)];
    let list = rows(&snap, &me);
    assert_eq!(list.iter().map(|r| r.kept).collect::<Vec<_>>(), [Kept::Flow(2), Kept::Flow(1), Kept::Rule(1), Kept::Alert(1)]);
    assert_eq!(list[2].flow.start.who().unwrap().people()[0].name, friend.name);
    assert_eq!(on(&snap), 4);
    // Off, what went wrong is no longer news.
    snap.automations.flows[1].on = false;
    assert_eq!(rows(&snap, &me)[0].kept, Kept::Flow(1));
}

/// The line under a flow says how it last went or when it is next, not both, and nothing about itself twice.
#[test]
fn a_rows_line_says_how_it_went() {
    let ctx = egui::Context::default();
    let now = 1_766_650_000;
    let says = |flow: Flow| meta(&ctx, &Row { kept: Kept::Flow(1), flow }, &[], &ChatGpt::default(), now);
    let base = flow(1, "me");
    assert_eq!(says(base.clone()), "Has not run yet");
    assert_eq!(says(Flow { on: false, ..base.clone() }), "Off");
    assert_eq!(says(Flow { stopped: true, on: false, ..base.clone() }), "Turned itself off: it ran more than 30 times in a minute");
    let went = |went: Went| Flow { last: Some(Last { at: now - 300, went }), ran: 1, ..base.clone() };
    assert_eq!(says(went(Went::Done)), "Ran 5 min ago");
    assert_eq!(says(went(Went::NotRun { why: Why::NoRoom })), format!("Did not run: {} (5 min ago)", Why::NoRoom.says()));
    assert_eq!(says(went(Went::Failed { step: 0, text: "VRChat said no".into() })), "Did not work: VRChat said no (5 min ago)");
    let checked = Flow { only_if: vec![Check::Clock(Clock::Playing)], ..went(Went::Failed { step: 1, text: "VRChat said no".into() }) };
    assert_eq!(says(checked), "Stopped halfway: VRChat said no (5 min ago)", "what went wrong stands alone");
    assert_eq!(kept_together("Only if my status is Online · Ran 5 min ago"), "Only if my status is Online · Ran\u{a0}5\u{a0}min\u{a0}ago");
    let hourly = Flow { start: Start::Every { minutes: 60 }, since: now - 600, only_if: vec![Check::Clock(Clock::Playing)], ..base };
    assert_eq!(says(hourly), format!("Only if VRChat is running · Next at {}", crate::words::local_clock(now as u64 + 3_000)));
}

/// Every ready-made flow can be kept as it is, but for the friends still to be named; none sends anything before it is turned on.
#[test]
fn the_ready_made_flows_are_whole() {
    for (title, _, flow) in ready_made(Who::Favourites) {
        assert!(!flow.on, "{title}");
        match flow.start.who() {
            Some(Who::People { people }) if people.is_empty() => {
                let named = Flow { start: Start::InviteRequest { who: Who::People { people: vec![Person::new(KIRA, "Kira")] } }, ..flow };
                assert_eq!(named.valid(), Ok(()), "{title}");
            }
            _ => assert_eq!(flow.valid(), Ok(()), "{title}"),
        }
    }
}
