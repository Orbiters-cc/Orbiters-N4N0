//! The other way to line up: trackers shaken one after another, and what a jump left mended by one.
use super::*;
use crate::calibrate::tests::{truth, Dice};
use crate::shake::tests::{shaken, Play};

fn dice(seed: u64) -> Dice {
    let mut dice = Dice(seed * 7919);
    (0..40).for_each(|_| _ = dice.next());
    dice
}

/// The hand (device 1) and `tracker` shaken together from `start` on; the other tracker lies still. When it ends.
fn shakes(l: &mut LineUp, start: f64, tracker: u32, play: Play, dice: &mut Dice, mut each: impl FnMut(&LineUp, f64)) -> f64 {
    let (a, b) = shaken(play, u64::from(tracker), dice);
    let mut all: Vec<(u32, Seen)> = a.iter().map(|s| (1, *s)).chain(b.iter().map(|s| (tracker, *s))).collect();
    all.extend(a.iter().map(|s| (11 - tracker, Seen { at: s.at, pose: Rigid { t: [2.0, 0.1, 0.0], ..Rigid::IDENTITY } })));
    all.sort_by(|x, y| x.1.at.total_cmp(&y.1.at));
    let mut turned = 0.0;
    for (device, s) in all {
        let at = start + s.at;
        l.feed(device, Seen { at, ..s });
        if at - turned >= 0.01 {
            turned = at;
            l.turn(at, &room());
            each(l, at);
        }
    }
    start + play.seconds
}

fn now_is(l: &LineUp) -> Shaking {
    if let Step::Shaking(s) = l.step() { s } else { panic!("{:?}", l.step()) }
}

#[test]
fn both_trackers_shaken_one_after_the_other_line_the_room_up() {
    for seed in 1..=4 {
        let (mut l, mut dice) = (LineUp::default(), dice(seed));
        l.start_shakes(0.0, false);
        let mut first = None;
        let end = shakes(&mut l, 0.0, 5, Play { seconds: 4.0, hz: 90.0, ..Default::default() }, &mut dice, |l, at| {
            if first.is_none() && now_is(l).taken != 0 {
                first = Some(at);
            }
        });
        assert!(first.is_some_and(|t| t < 3.2), "seed {seed}: {first:?}");
        let s = now_is(&l);
        assert_eq!((s.taken, s.last, s.held), (1 << 5, Some(Shaken::Good), None), "it waits for the next one, and does not take the same again");
        assert!(off(&l, &truth().0) < 0.02, "one is a line-up already: {}", off(&l, &truth().0));
        shakes(&mut l, end + 1.0, 6, Play { seconds: 4.0, at: [-0.4, 0.8, 0.2], ..Default::default() }, &mut dice, |_, _| {});
        assert!(matches!(l.step(), Step::Lined { fresh: true, .. }), "every tracker is done: {:?}", l.step());
        println!("seed {seed}: first after {first:?}, off {:.1} mm", off(&l, &truth().0) * 1e3);
        assert!(off(&l, &truth().0) < 0.012, "{}", off(&l, &truth().0));
        l.undo();
        assert_eq!(l.moves(&room()), None, "undo takes all of it off");
    }
}

#[test]
fn one_shaken_is_enough_when_the_person_says_so() {
    let mut l = LineUp::default();
    l.start_shakes(0.0, false);
    shakes(&mut l, 0.0, 5, Play { seconds: 4.0, ..Default::default() }, &mut dice(9), |_, _| {});
    l.end_shakes();
    assert!(matches!(l.step(), Step::Lined { .. }) && l.moves(&room()).is_some());
    let mut none = LineUp::default();
    none.start_shakes(0.0, false);
    none.end_shakes();
    assert_eq!(none.step(), Step::Failed);
}

#[test]
fn a_jump_is_carried_undone_and_mended_by_one_shake() {
    let truth = truth().0;
    let kept = Kept { systems: ["home".into(), "far".into()], space: truth, within: 0.004, on_head: None };
    let mut l = LineUp::new(Some(kept));
    // The headset's space jumps, as measured a little beside it.
    let jump = Rigid { q: exp([0.0, 0.8, 0.0]), t: [0.7, 0.0, -0.4] };
    let measured = Rigid { q: exp([0.0, 0.84, 0.0]), t: [0.72, 0.01, -0.42] };
    l.jumped(true, &measured);
    let beside = off(&l, &jump.then(&truth));
    assert!(beside > 0.02 && beside < 0.15, "{beside}");
    l.undo_jump();
    assert!(off(&l, &truth) < 1e-9);
    // The other space jumps: the same place in the room.
    l.jumped(false, &jump);
    assert!(off(&l, &truth.then(&jump.inverse())) < 1e-9);
    l.undo_jump();
    // Beside it by what a jump leaves, one shake.
    l.jumped(true, &Rigid { q: exp([0.0, 0.04, 0.0]), t: [0.02, 0.01, -0.02] });
    l.start_shakes(10.0, true);
    let mut done = None;
    shakes(&mut l, 10.0, 6, Play { seconds: 3.0, ..Default::default() }, &mut dice(12), |l, at| {
        if done.is_none() && matches!(l.step(), Step::Lined { .. }) {
            done = Some(at - 10.0);
        }
    });
    println!("mended after {done:?}, off {:.1} mm", off(&l, &truth) * 1e3);
    assert!(done.is_some_and(|t| t < 2.6) && off(&l, &truth) < 0.015, "{done:?} {}", off(&l, &truth));
}

#[test]
fn a_room_that_is_right_is_left_as_it_is() {
    for seed in 20..26 {
        let kept = Kept { systems: ["home".into(), "far".into()], space: truth().0, within: 0.004, on_head: None };
        let mut l = LineUp::new(Some(kept.clone()));
        l.start_shakes(0.0, true);
        shakes(&mut l, 0.0, 5, Play { seconds: 3.5, ..Default::default() }, &mut dice(seed), |_, _| {});
        assert!(matches!(l.step(), Step::Lined { .. }), "{:?}", l.step());
        assert!(off(&l, &truth().0) < 0.006, "seed {seed}: {}", off(&l, &truth().0));
    }
}

#[test]
fn a_bad_shake_says_why_and_changes_nothing() {
    // It slides in the hand.
    let mut l = LineUp::default();
    l.start_shakes(0.0, false);
    let (a, b) = shaken(Play { seconds: 12.0, ..Default::default() }, 5, &mut dice(3));
    let mut last = Vec::new();
    for (i, s) in a.iter().enumerate() {
        l.feed(1, *s);
        for o in b.iter().filter(|o| o.at <= s.at && (i == 0 || o.at > a[i - 1].at)) {
            let slides = Rigid { q: exp([0.1 * (9.0 * o.at).sin(), 0.0, 0.0]), t: [0.05 * (8.0 * o.at).sin(), 0.03 * (5.0 * o.at).cos(), 0.0] };
            l.feed(5, Seen { at: o.at, pose: o.pose.then(&slides) });
        }
        l.turn(s.at, &room());
        last.extend(now_is(&l).last);
    }
    assert!(last.contains(&Shaken::Loose) && !last.contains(&Shaken::Good), "{last:?}");
    assert_eq!(l.moves(&room()), None);
    // Its tracking is lost on the way.
    let mut l = LineUp::default();
    l.start_shakes(0.0, false);
    let (mut last, mut gone) = (Vec::new(), false);
    let (a, b) = shaken(Play { seconds: 4.0, noise: (0.004, 0.012), ..Default::default() }, 5, &mut dice(4));
    for (i, s) in a.iter().enumerate() {
        l.feed(1, *s);
        gone |= now_is(&l).held.is_some();
        for o in b.iter().filter(|o| !gone && o.at <= s.at && (i == 0 || o.at > a[i - 1].at)) {
            l.feed(5, *o);
        }
        l.turn(s.at, &room());
        last.extend(now_is(&l).last);
    }
    assert!(last.contains(&Shaken::Lost), "{last:?}");
    assert_eq!(l.moves(&room()), None);
    // Nobody shakes anything: it ends by itself.
    let mut l = LineUp::default();
    l.start_shakes(0.0, false);
    shakes(&mut l, 0.0, 5, Play { seconds: 0.5, ..Default::default() }, &mut dice(5), |_, _| {});
    l.turn(70.0, &room());
    assert_eq!(l.step(), Step::Failed);
}
