//! What a flow feels: what is asked for, what starts one, what a check holds by, and what is said of it.

use super::super::*;
use super::*;
use crate::automations::Verdict;
use crate::senses::poses::Part;

const ME: &str = "usr_00000000-0000-4000-8000-0000000000aa";

fn tell() -> Vec<Step> {
    vec![Step::Tell { text: String::new() }]
}

fn on(id: u64, start: Start) -> Flow {
    Flow { id, account: ME.into(), on: true, ..Flow::new(start, tell()) }
}

fn engine() -> Engine {
    let mut e = Engine::default();
    e.account(Some(ME));
    e
}

fn sits() -> Feel {
    Feel::Pose { pose: Pose::Any { does: Does::Sit } }
}

fn sofa() -> Feel {
    Feel::Pose { pose: Pose::Learnt { name: "Sofa".into(), held: Held::Parts { parts: vec![Part { parameter: "VF12_Sofa".into(), to: ONE }] } } }
}

fn said(phrases: &[&str]) -> Feel {
    Feel::Said { phrases: phrases.iter().map(|p| p.to_string()).collect(), while_muted: false, without_vrchat: false }
}

fn every() -> Vec<Feel> {
    vec![Feel::LOW, Feel::SLOW, Feel::LAG, Feel::SILENT, Feel::Dropped, sits(), sofa(), said(&["lights on"])]
}

fn check(feel: Feel, not: bool) -> Check {
    Check::More(More::of_feel(feel, not).unwrap())
}

fn now(felt: &[(Feel, bool)]) -> Moment {
    let here = Here { now: 0, my_status: None, room: Err(Why::PeopleUnknown) };
    Moment::new(here, true, Around { felt: felt.iter().cloned().collect(), ..Default::default() }, &|_| 0)
}

#[test]
fn each_thing_felt_is_a_block_of_its_own_and_back() {
    for feel in every() {
        let start = Start::of_feel(feel.clone());
        assert_eq!(start.feel(), Some(feel.clone()));
        let flow = on(1, start);
        assert_eq!((flow.valid(), flow.needs()), (Ok(()), 9), "{feel:?}");
        assert_eq!(plain(&flow.start.says()), plain(&feel.says()));
        for not in [false, true] {
            match More::of_feel(feel.clone(), not) {
                None => assert!(!feel.lasts(), "{feel:?}"),
                // The other side of a number is its "not": the block has none.
                Some(more) => assert_eq!(more.feel(), Some((feel.clone(), not && !matches!(feel, Feel::Level { .. })))),
            }
        }
    }
    assert_eq!(on(1, Start::Press).needs(), 2);
    let brings = |feel: Feel| Start::of_feel(feel).brings();
    assert_eq!(every().into_iter().filter(|f| brings(f.clone())).collect::<Vec<_>>(), [Feel::LOW, Feel::SLOW]);
}

#[test]
fn only_what_the_flows_that_are_on_feel_is_asked_for() {
    let e = engine();
    let mut looks = on(2, Start::Press);
    looks.only_if = vec![check(sits(), true), check(Feel::SLOW, false).joined(true)];
    looks.steps = vec![Step::Until { check: Box::new(check(Feel::SILENT, true)), minutes: 5 }, Step::Tell { text: String::new() }];
    let mut flows = vec![on(1, Start::of_feel(Feel::LOW)), looks, on(3, Start::of_feel(Feel::LOW)), on(4, Start::of_feel(said(&["hello there"])))];
    assert_eq!(e.feels(&flows, 0), [Feel::LOW, sits(), Feel::SLOW, Feel::SILENT, said(&["hello there"])]);
    // One turned off, over, or of another account lets go: the microphone closes with the last that listens.
    flows[3].on = false;
    flows[1].until = Some(5);
    assert_eq!(e.feels(&flows, 6), [Feel::LOW]);
    // (Another account's: only while it needs that account.)
    (flows[0].account, flows[2].stopped, flows[2].on) = ("usr_other".into(), true, false);
    assert_eq!(e.feels(&flows, 6), [Feel::LOW]);
    flows[0].steps.push(Step::Invite);
    assert_eq!(e.feels(&flows, 6), []);
}

#[test]
fn what_is_felt_starts_the_flows_that_wait_for_just_that() {
    let slower = Feel::Level { of: Measure::Frames, side: Side::Under, limit: 10, seconds: 10 };
    let mut flows = vec![on(1, Start::of_feel(Feel::LOW)), on(2, Start::of_feel(slower.clone())), on(3, Start::of_feel(Feel::LOW)), on(4, Start::Press)];
    flows[0].steps = vec![Step::Tell { text: "only {value}".into() }];
    let mut e = engine();
    let runs = e.felt(&flows, &Felt { feel: Feel::LOW, value: Some(12) }, 100);
    assert_eq!(runs.iter().map(|r| r.flow).collect::<Vec<_>>(), [1, 3]);
    let told = |run: &Run, text: &str| Flow::told(text, run, &Facts::default());
    assert_eq!((told(&runs[0], "only {value}"), told(&runs[1], "")), ("only 12".into(), "VRChat runs at 12 frames a second".into()));
    flows[2].on = false;
    assert_eq!(e.felt(&flows, &Felt { feel: slower, value: Some(9) }, 200).len(), 1);
    assert_eq!(e.felt(&flows, &Felt { feel: Feel::LAG, value: Some(2_000) }, 200), []);
    // An echo that never came has no number.
    let slow = [on(1, Start::of_feel(Feel::SLOW))];
    let run = e.felt(&slow, &Felt { feel: Feel::SLOW, value: None }, 200).remove(0);
    assert_eq!((told(&run, ""), told(&run, "{value}")), ("Your connection hardly answers".into(), "?".into()));
}

/// Two flows, each putting the avatar in the pose the other waits for, do not go on for ever.
#[test]
fn a_pose_a_flow_made_goes_on_only_so_far() {
    let flows = [on(1, Start::of_feel(sofa())), on(2, Start::of_feel(sofa())), on(3, Start::of_feel(sits()))];
    let mut e = engine();
    let taken = Felt { feel: sofa(), value: None };
    let runs = e.felt(&flows, &taken, 10);
    assert_eq!(runs.len(), 2);
    e.makes(&runs[0], Made::Parameter("Sofa".into()), 10);
    let next = e.felt(&flows, &taken, 11);
    assert_eq!(next.iter().map(|r| (r.flow, r.chain.clone())).collect::<Vec<_>>(), [(2, vec![1])], "never the one that did it");
    // Another parameter it set has nothing to do with the pose: the person sat down again themselves.
    let mut e = engine();
    e.makes(&runs[0], Made::Parameter("Lamp".into()), 10);
    assert_eq!(e.felt(&flows, &taken, 11).len(), 2);
    e.makes(&Run::new(3, 12, Vec::new(), Cause::Press), Made::Parameter("Go/PoseRadial".into()), 12);
    assert_eq!(e.felt(&flows, &Felt { feel: sits(), value: None }, 13), [], "an add-on's own parameter says any of its poses");
}

#[test]
fn a_check_holds_by_what_is_felt_now_and_not_known_is_no_no() {
    let judge = |c: Check, felt: &[(Feel, bool)]| {
        let flow = Flow { only_if: vec![c], ..on(1, Start::Press) };
        flow.judge(&[], &now(felt)).0
    };
    assert_eq!(judge(check(Feel::SLOW, false), &[(Feel::SLOW, true)]), Verdict::Act);
    assert_eq!(judge(check(Feel::SLOW, false), &[(Feel::SLOW, false)]), Verdict::No(Why::Feels { feel: Feel::SLOW, not: false }));
    assert_eq!(judge(check(Feel::SILENT, true), &[(Feel::SILENT, false)]), Verdict::Act);
    assert_eq!(judge(check(sits(), true), &[(sits(), true)]), Verdict::No(Why::Feels { feel: sits(), not: true }));
    for not in [false, true] {
        assert_eq!(judge(check(sits(), not), &[]), Verdict::Unknown(Why::FeelsUnknown { feel: sits() }));
    }
    let says = |feel: Feel, not| (Why::Feels { feel: feel.clone(), not }.says(), Why::FeelsUnknown { feel }.says());
    assert_eq!(says(Feel::SLOW, false), ("Your connection's ping was not over 150 ms".into(), "Your connection's ping was not known".into()));
    assert_eq!(says(Feel::SILENT, true).0, "Your connection did not answer");
    // Kept in the history, and read again.
    let why = Why::Feels { feel: sofa(), not: true };
    assert_eq!(serde_json::from_str::<Why>(&serde_json::to_string(&why).unwrap()).unwrap(), why);
}

#[test]
fn a_flow_that_feels_reads_as_a_sentence() {
    let mut f = on(1, Start::of_feel(said(&["lights on", "party time"])));
    f.only_if = vec![check(Feel::SLOW, false), check(Feel::SILENT, true), check(sits(), true), check(sofa(), false)];
    assert!(plain(&f.sentence()).starts_with("When I say “lights on” or 1 other, tell me"));
    assert_eq!(plain(&f.checks_say().unwrap()), "Only if my connection's ping is over 150 ms and my connection answers and my avatar does not sit, by its menu and I am in the pose “Sofa”");
}

/// Being finished never opens the microphone: that takes a press.
#[test]
fn a_flow_that_listens_is_turned_on_by_a_press_alone() {
    let by_press: Vec<bool> = every().into_iter().map(|f| on(1, Start::of_feel(f)).by_press()).collect();
    assert_eq!(by_press, [false, false, false, false, false, false, false, true]);
}

#[test]
fn what_cannot_be_felt_is_not_kept() {
    let wrong = |feel: Feel| on(1, Start::of_feel(feel)).valid().unwrap_err();
    assert_eq!(wrong(said(&["", " "])), "Write what you will say");
    assert_eq!(wrong(Feel::Pose { pose: Pose::One { pose: "flying".into() } }), "Choose a pose");
    assert_eq!(wrong(Feel::Hitch { ms: 10 }), "Choose for how long");
    let flow = Flow { only_if: vec![check(Feel::Level { of: Measure::Ping, side: Side::Over, limit: 0, seconds: 10 }, false)], ..on(1, Start::Press) };
    assert_eq!(flow.valid(), Err("Choose a number"));
}

/// Whoever looks at a flow before it leaves the computer sees the person's own words in it.
#[test]
fn the_words_and_the_parameters_it_holds_are_named() {
    let named = |flow: Flow| {
        let (mut flow, mut out) = (flow, Vec::new());
        document::parts(&mut flow, &mut |p| match p {
            document::Part::Words(w) if !w.is_empty() => out.push(w.clone()),
            document::Part::Parameter(p) => out.push(p.clone()),
            _ => {}
        });
        out
    };
    assert_eq!(named(on(1, Start::of_feel(said(&["lights on", "party time"])))), ["lights on", "party time"]);
    assert_eq!(named(Flow { only_if: vec![check(sofa(), true)], ..on(1, Start::of_feel(sofa())) }), ["Sofa", "VF12_Sofa", "Sofa", "VF12_Sofa"]);
}
