//! What lies on the playground: a flow drawn and written back is the same flow, and a block that moves loses nothing.

use super::*;
use orbiters_n4n0_core::flows::walk::How;
use orbiters_n4n0_core::flows::{Check, Clock, Sound};

fn sound(sound: Sound) -> Step {
    Step::Sound { sound }
}

fn times(times: u16, steps: Vec<Step>) -> Step {
    Step::Loop { how: How::Times { times }, steps }
}

fn only_if(steps: Vec<Step>, otherwise: Vec<Step>) -> Step {
    Step::If { only_if: vec![Check::Clock(Clock::Playing)], steps, otherwise }
}

/// The flow a stack is now, as it reads.
fn steps(doc: &Doc, stack: Key) -> Vec<Step> {
    doc.stack(stack).unwrap().drawn().steps
}

fn lay(all: Vec<Step>) -> (Doc, Key, Vec<Key>) {
    let mut doc = Doc::default();
    let key = doc.add(None, [0.0, 0.0], Drawn { start: Some(Start::Press), steps: all, name: String::new(), once: false, until: None, rest: 0 });
    let mut keys = Vec::new();
    numbered(&doc.stacks[0].blocks, &mut keys);
    (doc, key, keys)
}

#[test]
fn a_flow_drawn_and_written_back_is_the_same_flow() {
    let base = Flow { id: 7, rest: 60, name: "Evenings".into(), ..Flow::new(Start::World, vec![sound(Sound::Boop), times(3, vec![Step::Picture])]) };
    let checked = Flow { only_if: vec![Check::Clock(Clock::Playing)], otherwise: vec![Step::Picture], ..base.clone() };
    for flow in [base, checked] {
        let mut doc = Doc::default();
        doc.add(Some(Own::Flow(7)), [0.0, 0.0], Drawn::of(&flow));
        let back = doc.stacks[0].drawn().onto(&flow).unwrap();
        assert_eq!(back, flow);
        // Every step of the flow has its block, the ones it does otherwise too.
        let numbers = doc.stacks[0].numbers(&flow);
        for (n, key) in &numbers {
            assert!(flow.step_at(*n).is_some_and(|s| std::mem::discriminant(s) == std::mem::discriminant(&doc.block(*key).unwrap().step)), "{n}");
        }
        assert_eq!(numbers.len(), flow.all_steps().count());
    }
}

#[test]
fn an_only_if_without_its_check_never_becomes_a_flow_without_one() {
    let (doc, key, _) = lay(vec![Step::If { only_if: Vec::new(), steps: vec![Step::Picture], otherwise: Vec::new() }]);
    let flow = doc.stack(key).unwrap().drawn().onto(&Flow::new(Start::Press, Vec::new())).unwrap();
    assert!(flow.valid().is_err(), "{flow:?}");
}

#[test]
fn a_block_goes_with_what_it_holds_and_the_rest_when_asked() {
    let (mut doc, stack, keys) = lay(vec![Step::Picture, times(2, vec![sound(Sound::Boop)]), sound(Sound::Play)]);
    let moved = doc.take(keys[1], false);
    assert_eq!(moved.iter().map(Block::whole).collect::<Vec<_>>(), [times(2, vec![sound(Sound::Boop)])]);
    assert_eq!(steps(&doc, stack), [Step::Picture, sound(Sound::Play)]);
    assert!(doc.put(Spot { holder: stack, other: false, at: 0 }, moved));
    assert_eq!(steps(&doc, stack), [times(2, vec![sound(Sound::Boop)]), Step::Picture, sound(Sound::Play)]);
    let rest = doc.take(keys[0], true);
    assert_eq!(rest.len(), 2);
    assert_eq!(steps(&doc, stack), [times(2, vec![sound(Sound::Boop)])]);
    // What starts it is left when all else goes.
    doc.take(keys[1], true);
    assert_eq!(doc.stacks.len(), 1);
}

/// Down and up again through a repeat and both halves of an "only if" leads back to where it began, by every place between.
#[test]
fn the_keyboard_moves_a_block_through_everything_and_back() {
    let (mut doc, stack, keys) = lay(vec![Step::Picture, times(2, vec![sound(Sound::Boop)]), only_if(vec![sound(Sound::Play)], vec![sound(Sound::Notice)])]);
    let start = steps(&doc, stack);
    let mut seen = vec![start.clone()];
    while doc.nudge(keys[0], true) {
        seen.push(steps(&doc, stack));
        assert!(seen.len() < 20, "it ends");
    }
    assert_eq!(seen.len(), 9, "{seen:?}");
    assert_eq!(steps(&doc, stack).last(), Some(&Step::Picture));
    for before in seen.iter().rev().skip(1) {
        assert!(doc.nudge(keys[0], false));
        assert_eq!(&steps(&doc, stack), before);
    }
    assert!(!doc.nudge(keys[0], false), "at the top");
}

#[test]
fn a_flow_changed_elsewhere_keeps_the_blocks_that_stayed() {
    let (mut doc, stack, keys) = lay(vec![Step::Picture, times(2, vec![sound(Sound::Boop)])]);
    let flow = Flow::new(Start::Press, vec![Step::Picture, times(5, vec![sound(Sound::Boop), Step::Picture])]);
    doc.redraw(stack, Drawn::of(&flow));
    let mut now = Vec::new();
    numbered(&doc.stacks[0].blocks, &mut now);
    assert_eq!(now[..3], keys[..]);
    assert_eq!(now.len(), 4);
    assert_eq!(steps(&doc, stack), flow.steps);
}
