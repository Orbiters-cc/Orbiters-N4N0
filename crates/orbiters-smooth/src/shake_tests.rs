use super::*;
use crate::calibrate::alike;
use crate::calibrate::tests::{truth, Dice};

/// How a shake is played: the rate of the headset's system, how late the other is, noise (metres, radians), and how much of the
/// other's readings are lost, in runs.
#[derive(Clone, Copy)]
pub(crate) struct Play {
    pub seconds: f64,
    pub hz: f64,
    pub late: f64,
    pub noise: (f64, f64),
    pub lost: f64,
    /// Where in the room the hand is.
    pub at: [f64; 3],
}

impl Default for Play {
    fn default() -> Self {
        Self { seconds: 2.0, hz: 72.0, late: 0.015, noise: (0.001, 0.003), lost: 0.0, at: [0.1, 1.2, -0.4] }
    }
}

/// How the tracker of a shake sits on the controller, another for each `which`.
pub(crate) fn sits(which: u64) -> Rigid {
    let w = which as f64;
    Rigid { q: exp([0.4 + w, -1.0 + 0.7 * w, 0.3]), t: [0.03 - 0.02 * w, -0.05 + 0.01 * w, 0.06] }
}

/// A hand that shakes what it holds: about three times a second, the wrist going with it.
pub(crate) fn shaken(p: Play, which: u64, dice: &mut Dice) -> (Vec<Seen>, Vec<Seen>) {
    let (space, _) = truth();
    let mount = sits(which);
    let (f, g, h) = (6.0 * std::f64::consts::TAU / 2.0 * (0.9 + 0.3 * dice.next()), dice.next() * 6.0, dice.next() * 6.0);
    let hand = |t: f64| Rigid {
        q: quat_mul(exp([0.35 * (f * t + g).sin(), 0.0, 0.0]), quat_mul(exp([0.0, 0.22 * (0.7 * f * t + h).sin(), 0.0]), exp([0.0, 0.0, 0.3 * (0.85 * f * t).cos()]))),
        t: [p.at[0] + 0.03 * (0.8 * f * t + h).sin(), p.at[1] + 0.07 * (f * t).sin(), p.at[2] + 0.04 * (f * t + g).cos()],
    };
    let mut rough = |r: Rigid| Rigid { q: quat_mul(r.q, exp([0; 3].map(|_: i32| dice.bell() * p.noise.1))), t: r.t.map(|x| x + dice.bell() * p.noise.0) };
    let mut a = Vec::new();
    let mut b = Vec::new();
    for i in 0..(p.seconds * p.hz) as usize {
        let t = i as f64 / p.hz;
        a.push(Seen { at: t, pose: rough(hand(t)) });
    }
    for i in 0..(p.seconds * 120.0) as usize {
        let t = i as f64 / 120.0 + 0.002;
        b.push(Seen { at: t, pose: rough(space.inverse().then(&hand(t - p.late)).then(&mount.inverse())) });
    }
    if p.lost > 0.0 {
        let mut gone = 0;
        b.retain(|_| {
            if gone == 0 && dice.next() < p.lost / 8.0 {
                gone = 8;
            }
            gone = i32::max(gone - 1, 0);
            gone == 0
        });
    }
    (a, b)
}

/// Small seeds begin with small numbers: past those.
fn dice(seed: u64) -> Dice {
    let mut dice = Dice(seed * 7919);
    (0..40).for_each(|_| _ = dice.next());
    dice
}

/// How far off places in the room are, up to a step from the hand and at the feet.
pub(crate) fn off(space: &Rigid, is: &Rigid) -> f64 {
    [[0.0, 1.2, 0.0], [0.7, 0.1, 0.0], [-0.7, 0.1, -0.6], [0.0, 1.7, 0.2]]
        .into_iter()
        .map(|p| length(sub(is.apply(space.inverse().apply(p)), p)))
        .fold(0.0, f64::max)
}

#[test]
fn two_seconds_of_shaking_line_the_spaces_up_from_nothing() {
    let mut worst: f64 = 0.0;
    for (seed, hz) in (1..=12u64).zip([72.0, 90.0, 120.0].into_iter().cycle()) {
        let mut dice = dice(seed);
        let late = 0.05 * (dice.next() - 0.3);
        let (a, b) = shaken(Play { hz, late, lost: if seed % 3 == 0 { 0.12 } else { 0.0 }, ..Default::default() }, 0, &mut dice);
        let (together, about) = alike(&a, &b, 90).unwrap();
        assert!(together > 0.85, "{together}");
        let shook = fit(&[Shake::new(&a, &b, about)], None, None).unwrap();
        let off = off(&truth().0, &shook.space);
        println!("{seed} at {hz}: late {late:.4} found {:.4}, off {:.1} mm, room {:.1}, halves {:.1}", shook.late, off * 1e3, shook.room * 1e3, shook.halves.unwrap() * 1e3);
        assert!((shook.late - late).abs() < 0.003);
        assert!(off < 0.02 && off < 3.0 * shook.room, "it says how far off it may be");
        worst = worst.max(off);
    }
    println!("worst {:.1} mm", worst * 1e3);
}

#[test]
fn every_tracker_more_makes_it_better() {
    let mut sums = [0.0; 3];
    for seed in 1..=8u64 {
        let mut dice = dice(seed + 40);
        let shakes: Vec<Shake> = (0..3)
            .map(|i| {
                let (a, b) = shaken(Play { at: [[0.1, 1.2, -0.4], [-0.3, 0.8, 0.2], [0.4, 1.4, 0.3]][i as usize], ..Default::default() }, i, &mut dice);
                Shake::new(&a, &b, alike(&a, &b, 90).unwrap().1)
            })
            .collect();
        for n in 1..=3 {
            let shook = fit(&shakes[..n], None, None).unwrap();
            sums[n - 1] += off(&truth().0, &shook.space) / 8.0;
            assert_eq!(shook.mounts.len(), n);
        }
    }
    println!("off by {:.1}, {:.1}, {:.1} mm", sums[0] * 1e3, sums[1] * 1e3, sums[2] * 1e3);
    assert!(sums[1] < sums[0] && sums[2] < sums[0] && sums[2] < 0.006, "{sums:?}");
}

#[test]
fn after_a_jump_one_second_mends_what_is_left() {
    for seed in 1..=8u64 {
        let mut dice = dice(seed + 80);
        let truth = truth().0;
        // Compensated, but by a few centimetres and degrees beside it.
        let left = Rigid { q: exp([0.0, 0.05, 0.0]), t: [0.03, 0.01, -0.02] };
        let was = left.then(&truth);
        let (a, b) = shaken(Play { seconds: 1.4, ..Default::default() }, 1, &mut dice);
        let prior = Prior { space: was, yaw: 0.07, place: 0.08 };
        let shake = [Shake::new(&a, &b, alike(&a, &b, 90).unwrap().1)];
        let shook = fit(&shake, Some(&prior), None).unwrap();
        let (before, after) = (off(&truth, &was), off(&truth, &shook.space));
        println!("{seed}: {:.1} to {:.1} mm, room {:.1}", before * 1e3, after * 1e3, shook.room * 1e3);
        assert!(after < 0.02 && after < before * 0.6);
        assert!(better(&shake, &was, &shook).unwrap());
        assert!(!better(&shake, &truth, &shook).unwrap(), "nothing is taken for a line-up that was right");
    }
}

#[test]
fn a_shake_about_one_axis_or_none_says_how_little_it_says() {
    let mut dice = dice(77);
    let (space, _) = truth();
    let play = |turns: f64, moves: f64, dice: &mut Dice| -> Shake {
        let (a, b): (Vec<Seen>, Vec<Seen>) = (0..150)
            .map(|i| {
                let t = f64::from(i) / 72.0;
                let hand = Rigid { q: exp([0.0, turns * (18.0 * t).sin(), 0.0]), t: [0.0, 1.2 + moves * (18.0 * t).sin(), 0.0] };
                let mut n = || dice.bell() * 0.001;
                let b = space.inverse().then(&hand).then(&sits(0).inverse());
                (Seen { at: t, pose: Rigid { t: hand.t.map(|x| x + n()), ..hand } }, Seen { at: t, pose: Rigid { t: b.t.map(|x| x + n()), ..b } })
            })
            .unzip();
        Shake::new(&a, &b, 0.0)
    };
    for (turns, moves) in [(0.0, 0.0), (0.0, 0.07)] {
        let room = fit(&[play(turns, moves, &mut dice)], None, None).map_or(f64::INFINITY, |s| s.room);
        assert!(room > 0.05, "{turns} {moves}: {room}");
    }
}

#[test]
fn a_tracker_loose_in_the_hand_shows() {
    let mut dice = dice(5);
    let (a, mut b) = shaken(Play::default(), 0, &mut dice);
    for s in &mut b {
        s.pose = s.pose.then(&Rigid { q: exp([0.12 * (9.0 * s.at).sin(), 0.0, 0.1 * (13.0 * s.at).cos()]), t: [0.03 * (11.0 * s.at).sin(), 0.02 * (7.0 * s.at).cos(), 0.0] });
    }
    let Some((_, late)) = alike(&a, &b, 90) else { return };
    let noise = fit(&[Shake::new(&a, &b, late)], None, None).map(|s| s.noise[0]);
    println!("{noise:?}");
    assert!(noise.is_none_or(|n| n.place > 0.01 || n.turn > 0.08), "{noise:?}");
}
