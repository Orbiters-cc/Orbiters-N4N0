use super::*;
use crate::flows::also::Hook;
use crate::flows::{Clock, Last, More, Run, Start, Turn, Cause, KIND};

fn tell(text: &str) -> Step {
    Step::Tell { text: text.into() }
}

fn on(name: &str) -> Vec<Check> {
    vec![Check::More(More::Switch { name: name.into(), on: true })]
}

fn times(times: u16, steps: Vec<Step>) -> Step {
    Step::Loop { how: How::Times { times }, steps }
}

fn until(name: &str, minutes: u16, steps: Vec<Step>) -> Step {
    Step::Loop { how: How::Until { checks: on(name), minutes }, steps }
}

fn during(name: &str, minutes: u16, steps: Vec<Step>) -> Step {
    Step::Loop { how: How::While { checks: on(name), minutes }, steps }
}

fn only_if(name: &str, steps: Vec<Step>, otherwise: Vec<Step>) -> Step {
    Step::If { only_if: on(name), steps, otherwise }
}

fn wait(seconds: u32) -> Step {
    Step::Wait { seconds }
}

fn flow(steps: Vec<Step>) -> Flow {
    Flow { id: 1, on: true, ..Flow::new(Start::Press, steps) }
}

/// What a run of `steps` does: each word told and when, `switches` being on from the second given to the second given.
fn runs(steps: &[Step], switches: &[(&str, i64, i64)], most: usize) -> (Vec<(i64, String)>, Walk) {
    let (mut walk, mut now, mut people, mut out) = (Walk::default(), 0, Vec::new(), Vec::new());
    while out.len() < most {
        let holds = |checks: &[Check], people: &[Person]| {
            let mut m = Moment::new(crate::automations::Here { now, my_status: None, room: Err(crate::automations::Why::PeopleUnknown) }, true, Default::default(), &|_| 0);
            m.around.switches = switches.iter().filter(|(_, from, to)| (*from..*to).contains(&now)).map(|(n, ..)| n.to_string()).collect();
            Flow::holds(checks, people, &m)
        };
        match walk.next(steps, &mut people, now, holds) {
            Next::End => break,
            Next::Rest { until } => {
                assert!(until > now, "a pause is one");
                now = until;
            }
            Next::Do { list, at, .. } => {
                match &list[at] {
                    Step::Wait { seconds } => now += i64::from(*seconds),
                    Step::Tell { text } => out.push((now, text.clone())),
                    s => panic!("{s:?}"),
                }
                walk.done();
            }
        }
    }
    (out, walk)
}

fn said(steps: &[Step], switches: &[(&str, i64, i64)]) -> Vec<(i64, String)> {
    runs(steps, switches, 10_000).0
}

fn words(of: &[(i64, String)]) -> String {
    of.iter().map(|(_, t)| t.as_str()).collect()
}

#[test]
fn a_flow_without_repeats_goes_from_the_top() {
    assert_eq!(said(&[tell("a"), wait(5), tell("b")], &[]), [(0, "a".to_string()), (5, "b".to_string())]);
    assert!(said(&[], &[]).is_empty());
}

#[test]
fn a_repeat_goes_round_as_often_as_it_says_once_a_second_at_most() {
    let steps = [times(3, vec![tell("a"), tell("b")]), tell("c")];
    assert_eq!(said(&steps, &[]).iter().map(|(at, t)| format!("{at}{t}")).collect::<String>(), "0a0b1a1b2a2b2c");
    // One that waits by itself is not held back.
    assert_eq!(said(&[times(3, vec![tell("a"), wait(7)])], &[]).iter().map(|s| s.0).collect::<Vec<_>>(), [0, 7, 14]);
    assert_eq!(words(&said(&[times(2, vec![times(3, vec![tell("a")]), tell("b")])], &[])), "aaabaaab");
}

#[test]
fn a_repeat_until_something_holds_looks_before_each_round() {
    let steps = [until("Stop", 1, vec![tell("a"), wait(10)]), tell("b")];
    assert_eq!(words(&said(&steps, &[("Stop", 0, 99)])), "b", "it held from the start");
    let (all, walk) = runs(&steps, &[("Stop", 25, 99)], 100);
    assert_eq!((words(&all).as_str(), all.last().unwrap().0, walk.over), ("aaab", 30, None));
}

#[test]
fn a_repeat_ends_by_its_longest_time_and_says_what_had_not_come() {
    let (all, walk) = runs(&[until("Stop", 1, vec![tell("a"), wait(10)]), tell("b")], &[], 100);
    assert_eq!(words(&all), "aaaaaab", "what follows it is done");
    assert_eq!(walk.over, Some((1, Some(Why::Switch { name: "Stop".into(), on: false }))));
    let (all, walk) = runs(&[during("Go", 1, vec![tell("a"), wait(20)]), tell("b")], &[("Go", 0, 999)], 100);
    assert_eq!((words(&all).as_str(), walk.over), ("aaab", Some((1, None))));
}

#[test]
fn a_repeat_while_something_holds_ends_when_it_does_not_or_cannot_be_known() {
    let steps = [during("Go", 5, vec![tell("a"), wait(10)]), tell("b")];
    assert_eq!(words(&said(&steps, &[])), "b");
    assert_eq!(words(&said(&steps, &[("Go", 0, 15)])), "aab");
    let unknown = |_: &[Check], _: &[Person]| Err(Why::NoRoom);
    let (mut walk, mut nobody) = (Walk::default(), Vec::new());
    assert_eq!(walk.next(&steps, &mut nobody, 0, unknown), Next::Do { n: 3, list: &steps, at: 1 });
}

#[test]
fn only_if_does_one_thing_or_the_other_and_nothing_when_it_cannot_be_known() {
    let steps = [only_if("A", vec![tell("a")], vec![tell("b")]), tell("c")];
    assert_eq!(words(&said(&steps, &[("A", 0, 9)])), "ac");
    assert_eq!(words(&said(&steps, &[])), "bc");
    assert_eq!(words(&said(&[only_if("A", vec![tell("a")], vec![]), tell("c")], &[])), "c");
    let (mut walk, mut nobody) = (Walk::default(), Vec::new());
    assert_eq!(walk.next(&steps, &mut nobody, 0, |_, _| Err(Why::NoRoom)), Next::Do { n: 3, list: &steps, at: 1 });
}

#[test]
fn stop_repeating_leaves_the_repeat_it_is_in_alone() {
    let inner = times(9, vec![tell("a"), only_if("Enough", vec![Step::Stop], vec![]), tell("b"), wait(1)]);
    assert_eq!(words(&said(&[inner.clone(), tell("c")], &[("Enough", 2, 99)])), "ababac");
    assert_eq!(words(&said(&[times(2, vec![inner, tell("c")])], &[("Enough", 0, 99)])), "acac");
}

#[test]
fn the_people_a_check_left_out_are_back_after_it() {
    let (kira, moss) = (Person::new("usr_1", "Kira"), Person::new("usr_2", "Moss"));
    let steps = [only_if("A", vec![tell("a")], vec![]), tell("b")];
    let (mut walk, mut people) = (Walk::default(), vec![kira.clone(), moss.clone()]);
    walk.next(&steps, &mut people, 0, |_, all| Ok(all[..1].to_vec()));
    assert_eq!(people, [kira.clone()]);
    walk.done();
    walk.next(&steps, &mut people, 0, |_, _| unreachable!());
    assert_eq!(people, [kira, moss]);
}

#[test]
fn steps_are_numbered_from_the_top_with_what_they_hold() {
    let steps = vec![tell("0"), times(2, vec![tell("2"), only_if("A", vec![tell("4")], vec![tell("5"), tell("6")]), tell("7")]), tell("8")];
    let numbered: Vec<_> = placed(&steps).into_iter().filter_map(|(n, list, at)| match &list[at] { Step::Tell { text } => Some((n.to_string(), text.clone())), _ => None }).collect();
    assert!(numbered.iter().all(|(n, t)| n == t), "{numbered:?}");
    assert_eq!(all(&steps).len(), 9);
    let (mut walk, mut nobody, mut rounds) = (Walk::default(), Vec::new(), Vec::new());
    let mut now = 0;
    loop {
        match walk.next(&steps, &mut nobody, now, |_, _| Err(Why::Switch { name: "A".into(), on: false })) {
            Next::Do { n, list, at } => {
                assert_eq!(list[at], tell(&n.to_string()));
                assert_eq!(walk.number(&steps), n);
                rounds.push((n, walk.rounds(&steps)));
                walk.done();
            }
            Next::Rest { until } => now = until,
            Next::End => break,
        }
    }
    assert_eq!(rounds[2], (5, vec![(1, 1)]));
    assert_eq!(rounds[7], (6, vec![(1, 2)]));
    let f = flow(steps);
    let run = Run::new(1, 0, vec![], Cause::Press);
    assert_eq!(f.step_at(f.numbered(&run, 6)), Some(&tell("6")));
    // One kept before is numbered as it was.
    let old = Flow { only_if: on("A"), otherwise: vec![tell("x")], ..flow(vec![tell("y")]) };
    let run = Run { otherwise: Some(Why::NotPlaying), ..run };
    assert_eq!((old.numbered(&run, 0), old.step_at(8)), (8, Some(&tell("x"))));
}

#[test]
fn it_is_known_how_often_a_step_may_come() {
    let steps = [times(3, vec![tell("a"), times(4, vec![tell("b")])]), until("A", 30, vec![tell("c")]), tell("d")];
    assert_eq!(how_often(&steps), [(1, 0), (3, 0), (3, 0), (12, 0), (1, 0), (1, 30), (1, 0)]);
}

#[test]
fn a_flow_with_blocks_that_hold_others_is_of_the_sixth_kind() {
    let f = flow(vec![times(3, vec![tell("a"), wait(5)]), tell("b")]);
    assert_eq!((f.valid(), f.needs(), f.repeats()), (Ok(()), KIND, true));
    let back: Flow = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
    assert_eq!(back, f);
    for steps in [vec![only_if("A", vec![tell("a")], vec![])], vec![tell("a"); 9]] {
        assert_eq!((flow(steps.clone()).valid(), flow(steps).needs()), (Ok(()), KIND));
    }
    assert_eq!(flow(vec![tell("a"); 8]).needs(), 2, "as one with a Run button always was");
    let stopped = Flow { last: Some(Last { at: 1, went: Went::Stopped { closed: true } }), ..flow(vec![tell("a")]) };
    assert_eq!(stopped.needs(), KIND, "an older program cannot read it");
}

#[test]
fn what_would_not_run_cannot_be_kept() {
    let deep = |n: usize| (0..n).fold(vec![tell("a")], |inner, _| vec![times(2, inner)]);
    let wrong = [
        vec![Step::Stop],
        vec![times(0, vec![tell("a")])],
        vec![times(1_000, vec![tell("a")])],
        vec![times(2, vec![])],
        vec![until("A", 0, vec![tell("a")])],
        vec![until("A", 1_441, vec![tell("a")])],
        vec![Step::Loop { how: How::While { checks: vec![], minutes: 5 }, steps: vec![tell("a")] }],
        vec![until(" ", 5, vec![tell("a")])],
        vec![only_if("A", vec![], vec![tell("a")])],
        vec![Step::If { only_if: vec![], steps: vec![tell("a")], otherwise: vec![] }],
        vec![only_if("A", vec![Step::Stop], vec![])],
        vec![times(2, vec![wait(0), tell("a")])],
        vec![tell("a"); 61],
        deep(6),
    ];
    for steps in wrong {
        assert!(flow(steps.clone()).valid().is_err(), "{steps:?}");
    }
    assert_eq!(flow(deep(5)).valid(), Ok(()));
    assert_eq!(flow(vec![times(2, vec![only_if("A", vec![Step::Stop], vec![])])]).valid(), Ok(()));
    // A wait at the end of a round is before the next one.
    assert_eq!(flow(vec![times(2, vec![tell("a"), wait(5)])]).valid(), Ok(()));
}

#[test]
fn what_a_flow_holds_is_seen_however_deep_it_stands() {
    let hook = Hook { id: "1".into(), name: "news".into() };
    let post = Step::Discord { hook, text: "Hi".into(), card: false };
    let f = flow(vec![times(3, vec![only_if("A", vec![post.clone(), Step::Switch { name: "B".into(), turn: Turn::On }], vec![])])]);
    assert!(f.by_press() && f.seen() && f.all_steps().any(|s| f.asks(s)));
    assert_eq!(f.switches(), ["B", "A"]);
    let date = Check::Clock(Clock::Days { days: vec![] });
    assert!(flow(vec![Step::Loop { how: How::Until { checks: vec![date], minutes: 5 }, steps: vec![tell("a")] }]).valid().is_err());
}

#[test]
fn it_says_what_it_repeats() {
    let f = flow(vec![times(3, vec![Step::Picture, wait(10)]), tell("a")]);
    assert!(plain(&f.sentence()).ends_with("repeat 3 times (take a picture, then wait 10 s), then tell me in VR"), "{}", plain(&f.sentence()));
    assert_eq!(until("Party", 5, vec![Step::Picture]).says(), "repeat until the switch Party is on (take a picture)");
    assert_eq!(during("Party", 5, vec![Step::Picture]).says(), "repeat while the switch Party is on (take a picture)");
    assert_eq!(only_if("Party", vec![Step::Picture], vec![Step::Close]).says(), "if the switch Party is on (take a picture), otherwise (close VRChat)");
}

/// "I enter…" with worlds and kinds of instance: both narrow, none of either is any; it is of the sixth kind and says both.
#[test]
fn entering_a_chosen_world_or_kind_of_instance() {
    use crate::flows::{Flow, Start, Step};
    use orbiters_core::launcher::InstanceAccess::{FriendsPlus, Public};
    let roof = || vec![Person::new("wrld_roof", "Midnight Rooftop")];
    let into = |worlds: Vec<Person>, access: Vec<_>| Start::Into { worlds, access };
    let (public, hidden) = ("wrld_roof:4242", "wrld_roof:4242~hidden(usr_1)~region(eu)");
    for (start, here, there, elsewhere) in [
        (Start::World, true, true, true),
        (into(roof(), vec![]), true, true, false),
        (into(vec![], vec![Public]), true, false, true),
        (into(roof(), vec![Public]), true, false, false),
        (into(roof(), vec![Public, FriendsPlus]), true, true, false),
    ] {
        assert_eq!((start.enters(public), start.enters(hidden), start.enters("wrld_cafe:1")), (here, there, elsewhere), "{start:?}");
    }
    let flow = |start| Flow::new(start, vec![Step::Picture]);
    assert_eq!(flow(into(roof(), vec![])).needs(), 6);
    assert!(flow(into(vec![], vec![])).valid().is_err() && flow(into(vec![], vec![Public])).valid().is_ok());
    assert_eq!(plain(&into(roof(), vec![Public, FriendsPlus]).says()), "When I enter Midnight Rooftop in an instance of the kind Public or Friends+");
    assert_eq!(plain(&into(vec![], vec![Public]).says()), "When I enter an instance of the kind Public");
}
