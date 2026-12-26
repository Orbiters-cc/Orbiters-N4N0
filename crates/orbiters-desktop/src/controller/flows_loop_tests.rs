//! Repeats as the service runs them: laid down between two rounds, stopped, and not gone on with after the app closed. Against the same
//! made-up VRChat as the other flows' tests.

use super::tests::{friend, kit, kit_of, ok, only, person, tell, Kit, KIRA};
use super::*;
use crate::automations_view::Command;
use orbiters_n4n0_core::automations::Why;
use orbiters_n4n0_core::flows::walk::How;
use orbiters_n4n0_core::flows::{Check, More, Start};
use orbiters_n4n0_core::watches::When;

fn times(times: u16, steps: Vec<Step>) -> Step {
    Step::Loop { how: How::Times { times }, steps }
}

fn on(name: &str) -> Vec<Check> {
    vec![Check::More(More::Switch { name: name.into(), on: true })]
}

fn flip(name: &str) -> Step {
    Step::Switch { name: name.into(), turn: Turn::Flip }
}

impl Kit {
    fn press_run(&self, id: u64) {
        self.ctl.automations_do(Command::RunFlow { id }, SetBy::Me).unwrap();
    }

    fn stop(&self, id: u64) {
        self.ctl.automations_do(Command::StopFlow { id }, SetBy::Me).unwrap();
    }

    /// What is under way of the first run: where it is, and the rounds.
    fn at(&self) -> Option<(Option<usize>, Vec<(usize, u32)>)> {
        self.ctl.view().automations.running.first().map(|r| (r.step, r.rounds.clone()))
    }

    /// The moment what waits is waiting for has come.
    fn come(&self) {
        self.ctl.flows.locked().later.iter_mut().for_each(|l| {
            l.walk.older(5);
            l.at = now_s();
        });
    }

    fn switches(&self) -> Vec<String> {
        self.ctl.view().automations.switches.clone()
    }
}

/// Three rounds, a sleep between them, the round on the page; then what follows it, and one line in the history.
#[test]
fn a_repeat_sleeps_between_its_rounds_and_is_shown() {
    let k = kit(0x500, vec![]);
    let id = k.on(Flow::new(Start::Press, vec![times(3, vec![flip("A")]), flip("Done")]));
    k.press_run(id);
    let sleeps = k.turn().expect("asleep until the next round");
    assert!(sleeps <= Duration::from_millis(1_050), "{sleeps:?}");
    assert_eq!((k.at(), k.switches()), (Some((None, vec![(0, 1)])), vec!["A".to_string()]));
    // Woken early, by a friend who moves: still asleep.
    k.turn();
    assert_eq!(k.at(), Some((None, vec![(0, 1)])));
    // Started again meanwhile: once at a time.
    k.press_run(id);
    k.turn();
    assert_eq!((k.ctl.flows.locked().later.len(), k.went().len()), (1, 0));
    k.come();
    k.turn();
    assert_eq!((k.at(), k.switches().len()), (Some((None, vec![(0, 2)])), 0));
    k.come();
    assert_eq!(k.turn(), None, "over: nothing sleeps any more");
    assert_eq!((k.at(), k.switches().len(), k.went(), k.flow(id).ran), (None, 2, vec![Went::Done], 1));
    assert!(k.asked().is_empty());
}

#[test]
fn stop_and_turning_it_off_end_a_repeat_at_once() {
    let k = kit(0x501, vec![]);
    let id = k.on(Flow::new(Start::Press, vec![times(9, vec![flip("A"), Step::Wait { seconds: 60 }]), flip("Done")]));
    k.press_run(id);
    k.turn();
    let under = k.ctl.view().automations.running[0].clone();
    assert_eq!((under.step, under.rounds), (Some(2), vec![(0, 1)]));
    assert!(under.until.is_some_and(|at| (55..=60).contains(&(at - now_s()))));
    k.stop(id);
    assert_eq!((k.at(), k.went(), k.flow(id).on), (None, vec![Went::Stopped { closed: false }], true));
    assert_eq!(k.turn(), None);
    assert_eq!(k.switches(), ["A"]);
    k.press_run(id);
    k.turn();
    k.ctl.automations_do(Command::FlowOn { id, on: false }, SetBy::Me).unwrap();
    assert_eq!((k.at(), k.turn(), k.went().len()), (None, None, 1));
    // Changed while it runs: it does not go on as it was.
    k.ctl.automations_do(Command::FlowOn { id, on: true }, SetBy::Me).unwrap();
    k.press_run(id);
    k.turn();
    k.on(Flow { steps: vec![flip("B")], ..k.flow(id) });
    assert_eq!((k.at(), k.turn()), (None, None));
}

/// Its longest time over, the flow goes on with what follows, and the history says why the repeat ended.
#[test]
fn a_repeat_that_waits_for_something_ends_by_its_longest_time() {
    let k = kit(0x502, vec![]);
    let until = Step::Loop { how: How::Until { checks: on("Enough"), minutes: 10 }, steps: vec![flip("A")] };
    let id = k.on(Flow { once: true, ..Flow::new(Start::Press, vec![until, flip("Done")]) });
    k.press_run(id);
    k.turn();
    k.ctl.flows.locked().later[0].walk.older(600);
    k.come();
    k.turn();
    let went = Went::TimeUp { minutes: 10, why: Some(Why::Switch { name: "Enough".into(), on: false }) };
    assert_eq!((k.went(), k.switches().contains(&"Done".to_string())), (vec![went.clone()], true));
    assert!(went_says(&went).starts_with("Stopped repeating after 10 min: "), "{}", went_says(&went));
    assert_eq!((k.flow(id).on, k.flow(id).ran), (false, 1), "it ran, and runs once");
}

/// The app closes in the middle: after it, the repeat does not go on, its flow says so, once, and stays on.
#[test]
fn a_repeat_does_not_go_on_after_the_app_closed() {
    let k = kit(0x503, vec![]);
    let id = k.on(Flow::new(Start::Press, vec![times(9, vec![flip("A")])]));
    k.press_run(id);
    k.turn();
    // As a crash leaves it: nothing is told the store.
    let me = k.me.clone();
    k.ctl.flows_shut_for_tests();
    std::mem::forget(k);
    let k = kit_of(me.clone(), vec![]);
    assert_eq!((k.went(), k.at(), k.flow(id).on), (vec![Went::Stopped { closed: true }], None, true));
    assert_eq!(k.turn(), None);
    k.ctl.automations_load(Some(&me));
    assert_eq!(k.went().len(), 1, "said once");
}

/// What asks each time asks each round.
#[test]
fn every_round_asks_again() {
    let k = kit(0x504, vec![ok(), ok()]);
    k.in_a_room();
    let id = k.on(Flow::new(Start::Press, vec![times(3, vec![Step::Bring { people: vec![person(KIRA)] }])]));
    k.press_run(id);
    for round in 1..=2 {
        k.turn();
        let asks = k.ctl.view().automations.asks.clone();
        assert_eq!((asks.len(), asks[0].says.as_str()), (1, "Invite Kira here?"));
        assert_eq!(k.at(), Some((Some(1), vec![(0, round)])));
        k.ctl.flows_answer(asks[0].id, true);
        k.turn();
        assert_eq!(k.asked().iter().filter(|a| a.contains("/invite/")).count() as u32, round);
        k.come();
    }
    k.turn();
    let ask = k.ctl.view().automations.asks[0].id;
    k.ctl.flows_answer(ask, false);
    assert_eq!((k.turn(), k.at(), k.went()), (None, None, vec![Went::Refused]));
}

/// "Only if" among the steps is looked at when it is reached, not when the flow starts.
#[test]
fn only_if_among_the_steps_is_looked_at_when_it_is_reached() {
    let k = kit(0x505, vec![]);
    let steps = vec![flip("A"), Step::If { only_if: on("A"), steps: vec![flip("Yes")], otherwise: vec![flip("No")] }];
    let id = k.on(Flow::new(Start::Press, steps));
    for _ in 0..2 {
        k.press_run(id);
        k.turn();
    }
    let mut now = k.switches();
    now.sort();
    assert_eq!(now, ["No", "Yes"]);
}

/// Someone new who starts a flow that repeats while it does is not a second run of it.
#[test]
fn a_friend_who_comes_does_not_start_it_twice() {
    let k = kit(0x506, vec![]);
    let start = Start::Friend { who: only(&[KIRA]), when: When::Online, contains: None };
    k.friends(&[(KIRA, Presence::Offline)]);
    k.on(Flow::new(start, vec![times(5, vec![tell()])]));
    let shown = |p| k.ctl.update(|s| s.launcher.friends = vec![friend(KIRA, p)].into());
    shown(Presence::InGame);
    k.turn();
    std::thread::sleep(Duration::from_millis(2_100));
    shown(Presence::Offline);
    shown(Presence::InGame);
    k.turn();
    assert_eq!((k.ctl.flows.locked().later.len(), k.went().len()), (1, 0));
}
