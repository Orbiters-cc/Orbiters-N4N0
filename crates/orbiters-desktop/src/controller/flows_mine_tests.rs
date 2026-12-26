use super::*;
use crate::automations_view::Command;
use crate::controller::flows::tests::{kit, Kit};
use orbiters_n4n0_core::automations::SetBy;
use orbiters_n4n0_core::flows::walk::How;
use orbiters_n4n0_core::flows::{Start, Step};

fn says(text: &str) -> Step {
    Step::Tell { text: text.into() }
}

fn mine(id: &str, name: &str, steps: Vec<Step>) -> Mine {
    Mine { id: id.into(), name: name.into(), steps }
}

impl Kit {
    fn does(&self, c: Command) -> Result<(), String> {
        self.ctl.automations_do(c, SetBy::Me).map(|_| ())
    }

    fn own_blocks(&self) -> Vec<(String, Vec<Step>)> {
        self.ctl.view().automations.mine.iter().map(|m| (m.name.clone(), m.steps.clone())).collect()
    }
}

/// Changed once, it is changed in every flow and in every other block that holds it, on the screen and in the store; and still after the app
/// started again.
#[test]
fn a_change_is_kept_everywhere_at_once() {
    let k = kit(240, vec![]);
    let hello = mine("a", "Say hello", vec![says("1")]);
    let both = mine("b", "Both", vec![hello.step(), says("2")]);
    k.does(Command::Mine { mine: hello.clone() }).unwrap();
    k.does(Command::Mine { mine: both.clone() }).unwrap();
    let one = k.on(Flow::new(Start::Press, vec![hello.step()]));
    let two = k.on(Flow::new(Start::World, vec![both.step()]));
    let plain = k.on(Flow::new(Start::Press, vec![says("0")]));
    let untouched = k.flow(plain);
    k.does(Command::Mine { mine: mine("a", " Say hi ", vec![says("1"), says("3")]) }).unwrap();
    let hi = mine("a", "Say hi", vec![says("1"), says("3")]);
    let both = mine("b", "Both", vec![hi.step(), says("2")]);
    let sure = |k: &Kit| {
        assert_eq!((k.flow(one).steps, k.flow(two).steps), (vec![hi.step()], vec![both.step()]));
        assert_eq!(k.flow(plain), untouched);
        assert!(k.flow(one).on && k.flow(two).on);
        assert_eq!(k.ctl.view().automations.mine, [hi.clone(), both.clone()]);
    };
    sure(&k);
    k.ctl.automations_load(None);
    k.ctl.automations_load(Some(&k.me));
    sure(&k);
}

/// One flow that could not run so: nothing is changed, and it is said which.
#[test]
fn what_would_break_a_flow_changes_nothing() {
    let k = kit(241, vec![]);
    let hello = mine("a", "Say hello", vec![says("1")]);
    k.does(Command::Mine { mine: hello.clone() }).unwrap();
    k.on(Flow { name: "Inside a repeat".into(), ..Flow::new(Start::Press, vec![Step::Loop { how: How::Times { times: 2 }, steps: vec![hello.step()] }]) });
    k.on(Flow { name: "Outside".into(), ..Flow::new(Start::Press, vec![hello.step()]) });
    let before = k.ctl.view().automations.clone();
    let why = k.does(Command::Mine { mine: mine("a", "Say hello", vec![says("1"), Step::Stop]) }).unwrap_err();
    assert!(why.contains("Outside"), "{why}");
    for wrong in [mine("a", "", vec![says("1")]), mine("a", "It", vec![]), mine("a", "It", vec![hello.step()])] {
        assert!(k.does(Command::Mine { mine: wrong }).is_err());
    }
    let now = k.ctl.view().automations.clone();
    assert_eq!((&now.flows, &now.mine), (&before.flows, &before.mine));
    assert_eq!(k.ctl.flows_read().flows, before.flows);
}

/// Taken away, its blocks stay where it was: no flow does anything else for it.
#[test]
fn one_taken_away_leaves_its_blocks() {
    let k = kit(242, vec![]);
    let hello = mine("a", "Say hello", vec![says("1"), says("2")]);
    let both = mine("b", "Both", vec![hello.step(), says("3")]);
    let id = k.on(Flow::new(Start::Press, vec![says("0"), both.step(), hello.step()]));
    // It came with the flow: it is on the list from then on, what is in another too.
    assert_eq!(k.own_blocks().iter().map(|m| m.0.as_str()).collect::<Vec<_>>(), ["Say hello", "Both"]);
    k.does(Command::MineGone { id: "a".into() }).unwrap();
    assert_eq!(k.own_blocks(), [("Both".to_string(), vec![says("1"), says("2"), says("3")])]);
    assert_eq!(k.flow(id).steps, [says("0"), mine("b", "Both", vec![says("1"), says("2"), says("3")]).step(), says("1"), says("2")]);
    k.does(Command::MineGone { id: "b".into() }).unwrap();
    assert_eq!(k.flow(id).steps, [says("0"), says("1"), says("2"), says("3"), says("1"), says("2")]);
    assert_eq!((k.flow(id).kind, k.own_blocks()), (2, vec![]), "an older app runs it again");
}

/// A flow removed and brought back has the blocks as they are now; and what this version cannot read of the list stays in the store.
#[test]
fn nothing_comes_back_as_it_was_before() {
    let k = kit(243, vec![]);
    {
        let rt = k.ctl.automations.locked();
        orbiters_core::history_store::set_meta(rt.conn.as_ref().unwrap(), MINE, r#"[{"id":"z","parts":7}]"#).unwrap();
    }
    let hello = mine("a", "Say hello", vec![says("1")]);
    let id = k.on(Flow::new(Start::Press, vec![hello.step()]));
    k.does(Command::RemoveFlow { id }).unwrap();
    let now = mine("a", "Say hello", vec![says("9")]);
    k.does(Command::Mine { mine: now.clone() }).unwrap();
    k.does(Command::BackFlow { id }).unwrap();
    assert_eq!(k.flow(id).steps, [now.step()]);
    let rt = k.ctl.automations.locked();
    let kept = rows(rt.conn.as_ref().unwrap());
    assert_eq!(kept[0], serde_json::json!({ "id": "z", "parts": 7 }));
    assert_eq!(kept.len(), 2);
}
