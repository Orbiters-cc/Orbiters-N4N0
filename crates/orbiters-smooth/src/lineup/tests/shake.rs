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

/// The owner: "I would like the playspace calibration progress to be seen live so we seen in live the trackers getting closer to their real
/// location (and to the controllers we're shaking)". Where they are thought to be while the hand still shakes; nothing is moved yet.
#[test]
fn the_guess_brings_the_shaken_tracker_nearer_to_its_real_place_all_along() {
    for seed in 1..=4 {
        let (mut l, mut dice) = (LineUp::default(), dice(seed));
        assert_eq!(l.guess(&room()), None, "nothing is measured");
        l.start_shakes(0.0, false);
        // How far the tracker in the hand is shown from where it is, until it is taken. (One seen as well as a real one is: a cleaner one is
        // taken with the first look at it, and has no way to show.)
        let mut far: Vec<f64> = Vec::new();
        let mut taken = None;
        let start = shakes(&mut l, 0.0, 5, Play { seconds: 4.0, hz: 90.0, noise: (0.005, 0.015), ..Default::default() }, &mut dice, |l, _| {
            let guess = l.guess(&room()).unwrap();
            if now_is(l).taken != 0 {
                taken.get_or_insert(guess.space);
                return;
            }
            assert_eq!(l.moves(&room()), None, "shown only");
            let raw = l.tracks[&5].back().unwrap().pose.t;
            let (is, there) = (guess.space.apply(raw), truth().0.apply(raw));
            far.push(length(std::array::from_fn(|k| is[k] - there[k])));
        });
        let (first, last) = (far[0], *far.last().unwrap());
        assert!(first > 0.5, "where its own system has it: {first}");
        assert!(last < 0.65 * first, "seed {seed}: well on its way before it is there: {first} {last}");
        let nearest = far.iter().scan(f64::MAX, |m, x| { *m = m.min(*x); Some(x - *m) }).fold(0.0, f64::max);
        assert!(nearest < 0.12 * first + 0.05, "seed {seed}: never far back: {nearest}");
        println!("seed {seed}: {}", far.iter().step_by(20).map(|x| format!("{:.0} ", x * 100.0)).collect::<String>());
        assert_eq!(taken, l.moves(&room()).map(|m| m.1), "taken, it is where the line-up has it");
        // The next one: a hand's breadth at most from what the first said.
        let was = taken.unwrap();
        shakes(&mut l, start + 1.0, 6, Play { seconds: 4.0, at: [-0.4, 0.8, 0.2], ..Default::default() }, &mut dice, |l, _| {
            if let Some(g) = l.guess(&room()) {
                assert!(crate::shake::apart(&g.space, &was, [0.0, 1.0, 0.0]) < 0.2);
            }
        });
        assert_eq!(l.guess(&room()), None);
    }
}

/// Shaken badly, or left: back to where they were.
#[test]
fn a_shake_that_came_to_nothing_shows_them_where_they_were() {
    let old = Kept { systems: ["home".into(), "far".into()], space: Rigid { t: [9.0, 0.0, 0.0], ..Rigid::IDENTITY }, within: 0.004, on_head: None };
    let mut l = LineUp::new(Some(old.clone()));
    l.start_shakes(0.0, false);
    assert_eq!(l.guess(&room()).map(|g| (g.space, g.held)), Some((old.space, None)));
    // It dangles in the hand: nothing sure comes of so little.
    let mut moved = false;
    shakes(&mut l, 0.0, 5, Play { seconds: 1.8, noise: (0.022, 0.03), ..Default::default() }, &mut dice(3), |l, _| moved |= l.guess(&room()).is_some_and(|g| g.space != old.space));
    assert!(moved);
    l.turn(30.0, &room());
    assert_eq!(now_is(&l).last, Some(Shaken::Lost));
    assert_eq!(l.guess(&room()).map(|g| g.space), Some(old.space));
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
    let (mut warned, mut first) = (false, None);
    for (i, s) in a.iter().enumerate() {
        l.feed(1, *s);
        for o in b.iter().filter(|o| o.at <= s.at && (i == 0 || o.at > a[i - 1].at)) {
            let slides = Rigid { q: exp([0.1 * (9.0 * o.at).sin(), 0.0, 0.0]), t: [0.05 * (8.0 * o.at).sin(), 0.03 * (5.0 * o.at).cos(), 0.0] };
            l.feed(5, Seen { at: o.at, pose: o.pose.then(&slides) });
        }
        l.turn(s.at, &room());
        warned |= now_is(&l).loose;
        first = first.or(now_is(&l).last.map(|_| s.at));
    }
    l.reports().iter().for_each(|r| println!("sliding: {r}; off {:.0}", off(&l, &truth().0) * 1e3));
    assert!(warned && first.is_none_or(|t| t > 7.0), "{first:?}");
    assert!(l.kept().is_none_or(|k| off(&l, &truth().0) < k.within), "what it is told to be right within holds");
    // Its tracking is lost as soon as it is found: what was seen until then is used where it says enough, else it is said why.
    let mut ends = Vec::new();
    for noise in [(0.002, 0.006), (0.03, 0.09)] {
        let mut l = LineUp::default();
        l.start_shakes(0.0, false);
        let (mut end, mut gone) = (None, false);
        let (a, b) = shaken(Play { seconds: 7.0, noise, ..Default::default() }, 5, &mut dice(4));
        for (i, s) in a.iter().enumerate() {
            l.feed(1, *s);
            gone |= now_is(&l).held.is_some();
            for o in b.iter().filter(|o| !gone && o.at <= s.at && (i == 0 || o.at > a[i - 1].at)) {
                l.feed(5, *o);
            }
            l.turn(s.at, &room());
            end = end.or(now_is(&l).last);
        }
        l.reports().iter().for_each(|r| println!("lost: {r}"));
        assert!(l.kept().is_none_or(|k| off(&l, &truth().0) < k.within));
        assert_eq!(l.kept().is_some(), end == Some(Shaken::Good));
        ends.push(end);
    }
    assert_eq!(ends, [Some(Shaken::Good), Some(Shaken::Lost)]);
    // Nobody shakes anything: it ends by itself.
    let mut l = LineUp::default();
    l.start_shakes(0.0, false);
    shakes(&mut l, 0.0, 5, Play { seconds: 0.5, ..Default::default() }, &mut dice(5), |_, _| {});
    l.turn(70.0, &room());
    assert_eq!(l.step(), Step::Failed);
}

/// The controller and the tracker held loosely, by five centimetres: such a shake was taken once it was long enough, and the room was wrong.
#[test]
fn two_that_slide_on_each_other_line_nothing_up_however_long() {
    for seed in 1..=4 {
        let mut l = LineUp::default();
        l.start_shakes(0.0, false);
        let (a, b) = shaken(Play { seconds: 13.0, ..Default::default() }, 5, &mut dice(seed));
        let mut next = 0;
        for s in &a {
            while next < b.len() && b[next].at <= s.at {
                let t = b[next].at;
                let slides = Rigid { q: exp([0.0, 0.15 * (6.0 * t).sin(), 0.0]), t: [0.05 * (7.0 * t).sin(), 0.0, 0.03 * (4.3 * t).cos()] };
                l.feed(5, Seen { at: t, pose: b[next].pose.then(&slides) });
                next += 1;
            }
            l.feed(1, *s);
            l.turn(s.at, &room());
            assert!(l.kept().is_none() && now_is(&l).taken == 0, "seed {seed} at {:.1}: {:?}", s.at, l.reports().iter().map(|r| r.to_string()).collect::<Vec<_>>());
        }
        // The person is told what to do instead of shaking on in vain.
        let ends: Vec<Shaken> = l.reports().iter().map(|r| r.end).collect();
        assert!(ends.contains(&Shaken::Loose), "seed {seed}: {ends:?}");
    }
}

/// A tracker that sleeps on the way: what was seen until then lines up only where a whole shake would, and the silence counts for nothing.
#[test]
fn a_tracker_that_falls_asleep_is_taken_only_for_what_it_said() {
    for seed in 1..=6 {
        for noise in [(0.004, 0.012), (0.01, 0.03)] {
            let mut l = LineUp::default();
            l.start_shakes(0.0, false);
            let (a, b) = shaken(Play { seconds: 7.0, noise, ..Default::default() }, 5, &mut dice(seed));
            let mut next = 0;
            for s in &a {
                while next < b.len() && b[next].at <= s.at.min(1.8) {
                    l.feed(5, b[next]);
                    next += 1;
                }
                l.feed(1, *s);
                l.turn(s.at, &room());
            }
            let reports = l.reports();
            println!("seed {seed}, {noise:?}: {:?}, off {:.0} mm", reports.iter().map(|r| r.to_string()).collect::<Vec<_>>(), off(&l, &truth().0) * 1e3);
            assert!(l.kept().is_none() || off(&l, &truth().0) < 0.05, "seed {seed}, {noise:?}: {}", off(&l, &truth().0));
            assert!(l.kept().is_some() || reports.iter().all(|r| r.end == Shaken::Lost), "it says why");
        }
    }
}

/// The first evening in a headset (2026-12-30): after a good shake the person went on to something else, and what their steps were taken for was bad
/// each time. Every one of those kept the shaking going for another minute, and nothing may move the play space meanwhile.
#[test]
fn bad_shakes_do_not_keep_it_going() {
    let mut l = LineUp::default();
    l.start_shakes(0.0, false);
    for n in 0..6 {
        // (It dangles in the hand, as in the test above: lost each time.)
        shakes(&mut l, 12.0 * f64::from(n), 5, Play { seconds: 1.8, noise: (0.022, 0.03), ..Default::default() }, &mut dice(3), |_, _| {});
    }
    let ends: Vec<Shaken> = l.reports().iter().map(|r| r.end).collect();
    assert!(ends.len() >= 4 && !ends.contains(&Shaken::Good), "{ends:?}");
    assert_eq!(l.step(), Step::Failed, "a minute after it began, however many were bad");
    // A good one does: there is a minute for the next tracker.
    let mut l = LineUp::default();
    l.start_shakes(0.0, false);
    let end = shakes(&mut l, 40.0, 5, Play { seconds: 4.0, ..Default::default() }, &mut dice(9), |_, _| {});
    l.turn(end + 50.0, &room());
    assert_eq!(now_is(&l).last, Some(Shaken::Good));
    l.turn(end + 61.0, &room());
    assert!(matches!(l.step(), Step::Lined { .. }), "{:?}", l.step());
}

/// Readings that jitter by several millimetres, of a hand seen in steps of about `hold` seconds, each system at its own moments.
fn stepped(hold: f64, noise: (f64, f64), dice: &mut Dice) -> (Vec<Seen>, Vec<Seen>) {
    let (smooth, _) = shaken(Play { seconds: 6.0, hz: 1000.0, noise: (0.0, 0.0), ..Default::default() }, 0, dice);
    let mut steps = vec![0.0];
    while steps[steps.len() - 1] < 6.0 {
        steps.push(steps[steps.len() - 1] + hold * (0.6 + 0.8 * dice.next()));
    }
    let hand = |t: f64| smooth[((steps[steps.partition_point(|x| *x <= t.max(0.0)) - 1] * 1000.0) as usize).min(smooth.len() - 1)].pose;
    let mut rough = |r: Rigid| Rigid { q: quat_mul(r.q, exp([0; 3].map(|_: i32| dice.bell() * noise.1))), t: r.t.map(|x| x + dice.bell() * noise.0) };
    let far = |t: f64| truth().0.inverse().then(&hand(t - 0.015)).then(&crate::shake::tests::sits(0).inverse());
    let a = (0..420).map(|i| f64::from(i) / 72.0).map(|at| Seen { at, pose: rough(hand(at)) }).collect();
    let b = (0..700).map(|i| f64::from(i) / 120.0 + 0.002).map(|at| Seen { at, pose: rough(far(at)) }).collect();
    (a, b)
}

/// Each reading missing its own way says less, not nothing: with nothing to go on it once shook in vain for eight seconds.
#[test]
fn rough_readings_take_a_little_longer_and_are_no_worse() {
    for seed in 1..=4 {
        let (a, b) = stepped(0.008, (0.004, 0.01), &mut dice(seed));
        let mut l = LineUp::default();
        l.start_shakes(0.0, false);
        let (mut next, mut good) = (0, None);
        for s in &a {
            while next < b.len() && b[next].at <= s.at {
                l.feed(5, b[next]);
                next += 1;
            }
            l.feed(1, *s);
            l.turn(s.at, &room());
            assert!(matches!(now_is(&l).last, None | Some(Shaken::Good)), "seed {seed}: {:?}", now_is(&l).last);
            if now_is(&l).last.is_some() {
                good = Some(s.at);
                break;
            }
        }
        println!("seed {seed}: after {good:?}, off {:.1} mm", off(&l, &truth().0) * 1e3);
        assert!(good.is_some_and(|t| t < 3.5) && off(&l, &truth().0) < 0.02, "seed {seed}: {good:?}");
    }
}
