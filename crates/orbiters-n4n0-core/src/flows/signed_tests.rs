use super::super::{Engine, Goes, Sound, Turn};
use super::*;
use crate::automations::Person;

const ME: &str = "usr_00000000-0000-4000-8000-0000000000aa";

fn of(id: u64, start: Start, steps: Vec<Step>) -> Flow {
    Flow { id, account: ME.into(), on: true, ..Flow::new(start, steps) }
}

fn at_nine() -> Start {
    Start::At { minute: 9 * 60, days: Vec::new() }
}

/// One block that needs the account is enough, however deep it lies and wherever it is asked.
#[test]
fn a_flow_needs_the_account_when_any_of_its_blocks_does() {
    let ping = || vec![Step::Sound { sound: Sound::Notice }];
    let kira = Who::People { people: vec![Person::new("usr_00000000-0000-4000-8000-0000000000b1", "Kira")] };
    assert!(!of(1, at_nine(), ping()).needs_vrchat());
    assert!(!of(1, Start::Someone { who: kira.clone(), comes: true }, ping()).needs_vrchat(), "the game's log names them");
    assert!(of(1, Start::Someone { who: Who::Favourites, comes: true }, ping()).needs_vrchat());
    let deep = Step::Group { id: "g".into(), name: "Mine".into(), steps: vec![Step::If { only_if: Vec::new(), steps: ping(), otherwise: vec![Step::Invite] }] };
    assert!(of(1, Start::Press, vec![deep]).needs_vrchat());
    let checked = Step::If { only_if: vec![Check::Or { or: Box::new(Check::More(More::Friend { not: false })) }], steps: ping(), otherwise: Vec::new() };
    assert!(of(1, Start::Press, vec![checked]).needs_vrchat());
    assert!(!of(1, Start::Parameter { name: "Lamp".into(), is: Goes::On }, vec![Step::Switch { name: "Lamp".into(), turn: Turn::On }, Step::Picture]).needs_vrchat());
}

/// Signed out, the time of a flow that needs the account passes; the account signs in right after, and it is not made up. The other one ran
/// in time, and goes on doing so.
#[test]
fn what_would_have_started_it_while_signed_out_is_not_run_late() {
    let utc = |_: i64| 0;
    let flows = [of(1, at_nine(), vec![Step::Sound { sound: Sound::Notice }]), of(2, at_nine(), vec![Step::Bio { text: "Up".into() }]), of(3, Start::At { minute: 9 * 60 + 5, days: Vec::new() }, vec![Step::Bio { text: "Late".into() }])];
    let nine = 1_800_000_000 / 86_400 * 86_400 + 9 * 3_600;
    let ran = |e: &mut Engine, now: i64| e.clock(&flows, now, &utc).0.iter().map(|r| r.flow).collect::<Vec<_>>();
    let mut e = Engine::default();
    assert!(ran(&mut e, nine - 60).is_empty());
    // (Nobody looked at the clock at nine itself: the computer was busy.)
    assert!(e.signed(Some(ME), nine + 30));
    assert_eq!(ran(&mut e, nine + 31), [1], "the one that needs nobody, and no other");
    assert_eq!(ran(&mut e, nine + 301), [3], "signed in, the next one runs");
    assert!(e.signed(None, nine + 400) && !e.signed(None, nine + 401));
    assert_eq!(ran(&mut e, nine + 86_401), [1]);
}
