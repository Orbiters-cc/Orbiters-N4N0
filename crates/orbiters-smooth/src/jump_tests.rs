use super::*;
use crate::calibrate::tests::{truth, Dice};

fn device(index: u32, kind: Kind, system: &str) -> Device {
    Device { index, kind, system: system.into(), serial: format!("{system}-{index}") }
}

fn room() -> Vec<Device> {
    vec![
        device(0, Kind::Head, "home"),
        device(1, Kind::Hand, "home"),
        device(2, Kind::Hand, "home"),
        device(4, Kind::Fixed, "far"),
        device(5, Kind::Tracker, "far"),
        device(6, Kind::Tracker, "far"),
        device(7, Kind::Tracker, "far"),
    ]
}

/// How lively a person is: 1 walks and looks about, 3 dances and shakes their head.
struct Body {
    lively: f64,
    beats: [f64; 6],
}

impl Body {
    fn new(lively: f64, dice: &mut Dice) -> Self {
        Self { lively, beats: std::array::from_fn(|_| 0.7 + 0.6 * dice.next()) }
    }

    /// The device `i` at `t`, in the headset's space before anything jumped.
    fn at(&self, i: u32, t: f64) -> Rigid {
        let (l, b) = (self.lively, &self.beats);
        let walk = [0.5 * (0.35 * t).sin(), 0.0, 0.4 * (0.27 * t).cos()];
        let k = i as usize % 6;
        let w = 2.6 * l.sqrt() * b[k];
        // Hands and feet go further than the head.
        let (reach, high, spin) = match i {
            0 => (0.05, 1.65, 0.45),
            1 | 2 => (0.28, 1.15, 0.7),
            5 => (0.07, 0.95, 0.3),
            _ => (0.22, 0.12, 0.4),
        };
        let side = match i {
            1 | 6 => -0.25,
            2 | 7 => 0.25,
            _ => 0.0,
        };
        let reach = reach * l.sqrt();
        Rigid {
            q: quat_mul(exp([0.0, 0.4 * (0.5 * t).sin() + spin * (w * t).sin(), 0.0]), exp([spin * 0.7 * (1.3 * w * t + 1.0).cos(), 0.0, 0.0])),
            t: [walk[0] + side + reach * (w * t + b[0]).sin(), high + 0.4 * reach * (1.7 * w * t).sin(), walk[2] + reach * (0.9 * w * t).cos()],
        }
    }
}

struct Night {
    seconds: f64,
    /// Between two looks.
    every: f64,
    lively: f64,
    seed: u64,
    /// How the headset's space and the other lie by then, from how they lay.
    home: fn(f64) -> Rigid,
    far: fn(f64) -> Rigid,
    /// Whether a device is seen then.
    seen: fn(u32, f64) -> bool,
}

impl Default for Night {
    fn default() -> Self {
        Self { seconds: 20.0, every: 0.02, lively: 1.0, seed: 1, home: |_| Rigid::IDENTITY, far: |_| Rigid::IDENTITY, seen: |_, _| true }
    }
}

fn play(n: &Night) -> Vec<(f64, Noticed)> {
    let mut dice = Dice(n.seed * 7919);
    (0..40).for_each(|_| _ = dice.next());
    let body = Body::new(n.lively, &mut dice);
    let (space, _) = truth();
    let (devices, mut watch, mut out) = (room(), Watch::default(), Vec::new());
    let mut last: HashMap<u32, Seen> = HashMap::new();
    for step in 0..(n.seconds / n.every) as u64 {
        let now = step as f64 * n.every;
        for d in devices.iter().filter(|d| d.kind != Kind::Fixed && (n.seen)(d.index, now)) {
            // The last reading of a 72 Hz headset or a tracker's 120, a little old.
            let hz = if d.system == "home" { 72.0 } else { 120.0 };
            let at = (now * hz).floor() / hz;
            let is = body.at(d.index, at);
            let pose = if d.system == "home" { (n.home)(at).then(&is) } else { (n.far)(at).then(&space.inverse().then(&is)) };
            let mut rough = |x: f64| x + dice.bell() * 0.001;
            last.insert(d.index, Seen { at, pose: Rigid { t: pose.t.map(&mut rough), ..pose } });
        }
        if let Some(noticed) = watch.turn(now, &devices, |i| last.get(&i).copied(), Some(&space)) {
            out.push((now, noticed));
        }
    }
    out
}

fn recentred(at: f64) -> Rigid {
    if at > 8.0 { Rigid { q: exp([0.0, 0.9, 0.0]), t: [0.5, 0.0, -0.3] } } else { Rigid::IDENTITY }
}

fn settled(at: f64) -> Rigid {
    if at > 8.0 { Rigid { q: exp([0.0, 0.03, 0.0]), t: [0.09, 0.01, -0.06] } } else { Rigid::IDENTITY }
}

/// How far a place near the person is off after the jump is undone.
fn left(jump: &Jump, by: &Rigid) -> f64 {
    [[0.0, 0.0, 0.0], [0.4, 1.6, 0.3], [-0.5, 1.0, -0.4]].map(|p| length(sub(jump.by.apply(p), by.apply(p)))).into_iter().fold(0.0, f64::max)
}

#[test]
fn a_recentred_headset_is_noticed_and_measured() {
    let mut worst: f64 = 0.0;
    for seed in 1..=12 {
        for lively in [1.0, 2.5] {
            let said = play(&Night { seed, lively, home: recentred, ..Default::default() });
            let [(at, Noticed::Jump(jump))] = said[..] else { panic!("seed {seed} {lively}: {said:?}") };
            assert!(jump.home && at - 8.0 < 0.4, "{at}");
            worst = worst.max(left(&jump, &recentred(9.0)));
        }
    }
    println!("measured within {:.0} mm", worst * 1e3);
    assert!(worst < 0.06, "{worst}");
}

#[test]
fn base_stations_that_settle_are_noticed_by_the_trackers_together() {
    let mut worst: f64 = 0.0;
    for seed in 1..=12 {
        let said = play(&Night { seed, far: settled, ..Default::default() });
        let [(at, Noticed::Jump(jump))] = said[..] else { panic!("seed {seed}: {said:?}") };
        assert!(!jump.home && at - 8.0 < 0.4, "{at}");
        // In the other system's own space, whose origin is a room away: measured where the trackers are.
        let there = truth().0.inverse().apply([0.0, 0.5, 0.0]);
        worst = worst.max(length(sub(jump.by.apply(there), settled(9.0).apply(there))));
    }
    println!("measured within {:.0} mm", worst * 1e3);
    assert!(worst < 0.03, "{worst}");
}

#[test]
fn nobody_moves_like_a_jump() {
    // Two minutes each of someone who walks, dances, and shakes everything, looked at fifty and twenty-five times a second, with
    // readings lost now and then.
    for seed in 1..=6 {
        for lively in [1.0, 3.0, 5.0] {
            for every in [0.02, 0.04] {
                let said = play(&Night { seconds: 120.0, seed, lively, every, seen: |i, t| (t * 3.1 + f64::from(i) * 0.7).sin() < 0.96, ..Default::default() });
                assert!(said.is_empty(), "seed {seed} lively {lively} every {every}: {said:?}");
            }
        }
    }
}

#[test]
fn one_tracker_that_loses_itself_is_no_jump() {
    let thrown = |only: u32| {
        let (space, _) = truth();
        let (devices, mut watch) = (room(), Watch::default());
        let body = Body::new(1.0, &mut Dice(77_777));
        for step in 0..500 {
            let now = f64::from(step) * 0.02;
            let said = watch.turn(
                now,
                &devices,
                |i| {
                    let is = body.at(i, now);
                    let is = if i >= 5 { space.inverse().then(&is) } else { is };
                    // For good, or for a tenth of a second.
                    let off = i == only && now > 5.0 || i >= 5 && (7.0..7.1).contains(&now);
                    Some(Seen { at: now, pose: if off { Rigid { t: is.t.map(|x| x + 0.4), ..is } } else { is } })
                },
                Some(&space),
            );
            assert_eq!(said, None, "device {only} at {now}");
        }
    };
    [1, 5, 6].into_iter().for_each(thrown);
}

#[test]
fn a_whole_system_that_stutters_is_no_jump() {
    // Everything stands still for a tenth of a second and goes on where it is by then, as a busy computer has it.
    let said = play(&Night { lively: 2.0, seen: |_, t| !(5.0..5.1).contains(&t), ..Default::default() });
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn moved_while_the_headset_was_off_is_said_without_a_guess() {
    let off = |i: u32, t: f64| i > 2 || !(4.0..9.0).contains(&t);
    let said = play(&Night { home: |t| if t > 8.0 { Rigid { q: exp([0.0, 2.0, 0.0]), t: [1.6, 0.0, 0.9] } } else { Rigid::IDENTITY }, seen: off, ..Default::default() });
    assert!(matches!(said[..], [(at, Noticed::Adrift)] if at > 10.5 && at < 12.5), "{said:?}");
    let said = play(&Night { seen: off, ..Default::default() });
    assert!(said.is_empty(), "put on again where it was: {said:?}");
}
