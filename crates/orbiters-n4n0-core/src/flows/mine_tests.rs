use super::*;
use crate::flows::walk::{How, Next, Walk};
use crate::flows::{form, Flow, Start};

fn tell(text: &str) -> Step {
    Step::Tell { text: text.into() }
}

fn mine(id: &str, name: &str, steps: Vec<Step>) -> Mine {
    Mine { id: id.into(), name: name.into(), steps }
}

fn times(times: u16, steps: Vec<Step>) -> Step {
    Step::Loop { how: How::Times { times }, steps }
}

fn flow(steps: Vec<Step>) -> Flow {
    Flow { id: 1, ..Flow::new(Start::Press, steps) }
}

/// What a run of `steps` tells, in order.
fn told(steps: &[Step]) -> Vec<String> {
    let (mut walk, mut now, mut people, mut out) = (Walk::default(), 0, Vec::new(), Vec::new());
    while out.len() < 50 {
        match walk.next(steps, &mut people, now, |_, people| Ok(people.to_vec())) {
            Next::End => break,
            Next::Rest { until } => now = until,
            Next::Do { list, at, n } => {
                assert_eq!(walk::all(steps)[n], &list[at], "it is numbered as it is read");
                match &list[at] {
                    Step::Wait { seconds } => now += i64::from(*seconds),
                    Step::Tell { text } => out.push(text.clone()),
                    s => panic!("{s:?}"),
                }
                walk.done();
            }
        }
    }
    out
}

/// It does what its blocks do where they stand, inside a repeat and inside another of the person's too.
#[test]
fn it_runs_as_its_blocks_would() {
    let hello = mine("a", "Say hello", vec![tell("1"), Step::Wait { seconds: 5 }, tell("2")]);
    let both = mine("b", "Both", vec![hello.step(), tell("3")]);
    let steps = vec![tell("0"), times(2, vec![both.step()]), hello.step(), tell("4")];
    assert_eq!(told(&steps), ["0", "1", "2", "3", "1", "2", "3", "1", "2", "4"]);
    assert_eq!(told(&apart(&steps, None)), told(&steps));
    assert_eq!(flow(steps).valid(), Ok(()));
    // "Stop repeating" in one leaves the repeat it was put in, not only the block.
    let leaves = mine("c", "Enough", vec![tell("a"), Step::Stop, tell("b")]);
    assert_eq!(leaves.valid(), Ok(()));
    let steps = vec![times(9, vec![leaves.step(), tell("c")]), tell("d")];
    assert_eq!(told(&steps), ["a", "d"]);
    assert_eq!(flow(steps).valid(), Ok(()));
    assert!(flow(vec![leaves.step()]).valid().is_err(), "outside a repeat there is nothing to leave");
}

/// Changed once, it is changed wherever it is, in others of the person's as well.
#[test]
fn a_change_reaches_every_place() {
    let hello = mine("a", "Say hello", vec![tell("1")]);
    let both = mine("b", "Both", vec![hello.step(), tell("3")]);
    let mut steps = vec![both.step(), times(2, vec![hello.step()])];
    let now = mine("a", "Say hi", vec![tell("1"), tell("2")]);
    assert!(put(&mut steps, &now));
    assert!(!put(&mut steps, &now), "nothing is left to change");
    assert_eq!(told(&steps), ["1", "2", "3", "1", "2", "1", "2"]);
    assert_eq!(held(&steps).iter().map(|m| (m.id.as_str(), m.name.as_str())).collect::<Vec<_>>(), [("a", "Say hi"), ("b", "Both")]);
    // Taken apart, its blocks stay where it was; the other one is as it was.
    let without = apart(&steps, Some("a"));
    assert_eq!(told(&without), told(&steps));
    assert!(!holds(&without, "a") && holds(&without, "b"));
}

#[test]
fn what_cannot_be_kept_says_why() {
    let one = mine("a", "It", vec![tell("1")]);
    assert_eq!(one.valid(), Ok(()));
    assert_eq!(mine("a", " ", vec![tell("1")]).valid(), Err("Give it a name"));
    assert_eq!(mine("a", "It", vec![]).valid(), Err("Put a block inside it"));
    assert_eq!(mine("a", "It", vec![times(2, vec![one.step()])]).valid(), Err("It cannot hold itself"));
    assert!(mine("a", "It", vec![tell("1"); 60]).valid().is_err() && mine("a", "It", vec![tell("1"); 59]).valid().is_ok());
    // All its blocks count, wherever it is used, and so does how deep they stand.
    let long = mine("l", "Long", vec![tell("1"); 30]);
    assert!(flow(vec![long.step()]).valid().is_ok() && flow(vec![long.step(), long.step()]).valid().is_err());
    let deep = (0..5).fold(tell("1"), |inner, n| mine(&n.to_string(), "Deep", vec![inner]).step());
    assert!(flow(vec![deep.clone()]).valid().is_ok() && flow(vec![times(1, vec![deep])]).valid().is_err());
}

/// Written with its blocks in it: it is whole wherever it is read, and a program from before keeps it.
#[test]
fn it_is_written_whole() {
    let mut f = flow(vec![mine("a", "Say hello", vec![tell("1")]).step()]);
    f.kind = f.needs();
    assert_eq!(f.kind, 8);
    let written = serde_json::to_value(&f).unwrap();
    assert_eq!(written["steps"][0], serde_json::json!({ "do": "group", "v": 1, "id": "a", "name": "Say hello", "steps": [{ "do": "tell", "v": 1, "text": "1" }] }));
    assert_eq!(form::read(&written.to_string()), Some(f.clone()));
    assert!(f.sentence().contains("Say hello"));
}
