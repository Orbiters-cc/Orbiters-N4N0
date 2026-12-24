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

/// How a streamed headset's poses arrive: read 72 times a second, each device on its way for its own time and some more or less,
/// now and then nothing at all for a moment.
#[derive(Clone, Copy, Debug)]
struct Stream {
    /// The headset's, the left hand's and the right hand's time on the way, in seconds.
    late: [f64; 3],
    jitter: f64,
    /// Moments without a packet, a second.
    lost: f64,
}

/// `body` through `stream`, looked at fifty times a second.
fn streamed(n: &Night, stream: Stream) -> Vec<(f64, Noticed)> {
    let mut dice = Dice(n.seed * 7919);
    (0..40).for_each(|_| _ = dice.next());
    let body = Body::new(n.lively, &mut dice);
    let (space, _) = truth();
    let (devices, mut watch, mut out) = (room(), Watch::default(), Vec::new());
    // Each device's readings by when they come.
    let mut ways: HashMap<u32, Vec<Seen>> = HashMap::new();
    let mut nothing_until = 0.0;
    for k in 0..(n.seconds * 72.0) as u64 {
        let read = k as f64 / 72.0;
        if dice.next() < stream.lost / 72.0 {
            nothing_until = read + 0.04 + 0.12 * dice.next();
        }
        for i in 0..3u32 {
            let way = ways.entry(i).or_default();
            let due = (read + stream.late[i as usize] + stream.jitter * dice.bell().abs()).max(way.last().map_or(0.0, |s| s.at + 0.0003));
            let pose = (n.home)(read).then(&body.at(i, read));
            let mut rough = |x: f64| x + dice.bell() * 0.002;
            if read >= nothing_until {
                way.push(Seen { at: due, pose: Rigid { t: pose.t.map(&mut rough), ..pose } });
            }
        }
    }
    for step in 0..(n.seconds / n.every) as u64 {
        let now = step as f64 * n.every;
        let seen = |i: u32| match ways.get(&i) {
            Some(way) => way.partition_point(|s| s.at <= now).checked_sub(1).map(|k| way[k]),
            None => {
                let at = (now * 120.0).floor() / 120.0;
                (n.seen)(i, at).then(|| Seen { at, pose: (n.far)(at).then(&space.inverse().then(&body.at(i, at))) })
            }
        };
        if let Some(noticed) = watch.turn(now, &devices, seen, Some(&space)) {
            out.push((now, noticed));
        }
    }
    out
}

const STREAMS: [(&str, Stream); 9] = [
    ("no delay", Stream { late: [0.0; 3], jitter: 0.0, lost: 0.0 }),
    ("all alike, 40 ms", Stream { late: [0.04; 3], jitter: 0.0, lost: 0.0 }),
    ("all alike, jitter and losses", Stream { late: [0.04; 3], jitter: 0.008, lost: 0.2 }),
    ("hands 20 ms after", Stream { late: [0.0, 0.02, 0.02], jitter: 0.004, lost: 0.0 }),
    ("hands 45 ms after", Stream { late: [0.0, 0.045, 0.045], jitter: 0.004, lost: 0.0 }),
    ("hands 90 ms after, losses", Stream { late: [0.02, 0.11, 0.11], jitter: 0.008, lost: 0.2 }),
    ("hands 150 ms after", Stream { late: [0.0, 0.15, 0.15], jitter: 0.008, lost: 0.0 }),
    ("each hand its own, 15 and 80 ms", Stream { late: [0.0, 0.015, 0.08], jitter: 0.008, lost: 0.2 }),
    ("hands 40 ms before", Stream { late: [0.06, 0.02, 0.02], jitter: 0.008, lost: 0.0 }),
];

fn stepped(at: f64) -> Rigid {
    if at > 8.0 { Rigid { q: exp([0.0, 0.1, 0.0]), t: [0.2, 0.0, 0.12] } } else { Rigid::IDENTITY }
}

/// A headset recentred is noticed once and measured, whichever of its devices is told of it first.
#[test]
fn hands_told_later_than_the_headset_jump_with_it() {
    let mut bad = String::new();
    for (name, stream) in STREAMS {
        for (what, home) in [("recentred", recentred as fn(f64) -> Rigid), ("stepped 23 cm", stepped)] {
            for lively in [1.0, 2.5] {
                let (mut once, mut worst, mut last) = (0, 0.0f64, 0.0f64);
                for seed in 1..=24 {
                    let said = streamed(&Night { seed, lively, home, seconds: 14.0, ..Default::default() }, stream);
                    if let [(at, Noticed::Jump(jump))] = said[..] {
                        if jump.home && at > 8.0 {
                            once += 1;
                            worst = worst.max(left(&jump, &home(9.0)));
                            last = last.max(at - 8.0);
                        }
                    }
                }
                println!("LATE {name:<32} {what:<14} lively {lively}: once {once:>2} of 24, worst {:>3.0} mm, after {last:.2} s", worst * 1e3);
                if once < 21 || worst > 0.12 || last > 0.7 {
                    bad += &format!("{name}, {what}, {lively}: {once}, {worst:.3}, {last:.2}\n");
                }
            }
        }
    }
    assert!(bad.is_empty(), "\n{bad}");
}

/// The same people, two minutes each, and nothing jumps.
#[test]
fn a_stream_that_comes_and_goes_is_no_jump() {
    let mut all = 0;
    for (name, stream) in STREAMS {
        for lost in [0.0, 0.5] {
            let said: Vec<usize> = [1.0, 3.0, 5.0].into_iter().map(|lively| (1..=6).map(|seed| streamed(&Night { seconds: 120.0, seed, lively, ..Default::default() }, Stream { lost: stream.lost + lost, ..stream }).len()).sum()).collect();
            println!("FALSE {name:<32} lost {:.1} a second: {said:?} in 12 min each", stream.lost + lost);
            all += said.iter().sum::<usize>();
        }
    }
    assert_eq!(all, 0);
}

/// Everybody turns on the spot as quickly as a dancer, through a stream that is gone for moments.
#[test]
fn someone_who_spins_through_a_bad_stream_does_not_jump() {
    let mut all = 0;
    for (name, stream) in STREAMS {
        let said: Vec<usize> = [0.3, 1.0]
            .into_iter()
            .map(|lost| {
                (1..=12)
                    .map(|seed| streamed(&Night { seconds: 60.0, seed, lively: 2.5, home: |t| Rigid { q: exp([0.0, 1.8 * (3.0 * t).sin(), 0.0]), t: [0.0; 3] }, ..Default::default() }, Stream { lost, ..stream }).len())
                    .sum()
            })
            .collect();
        println!("SPIN {name:<32} {said:?} in 12 min each");
        all += said.iter().sum::<usize>();
    }
    assert_eq!(all, 0);
}

/// The headset's space goes somewhere else and comes back, its hands told of both later: nothing is to be put right.
#[test]
fn a_space_that_comes_back_is_no_jump() {
    let mut all = 0;
    for (name, stream) in STREAMS {
        let gone: [fn(f64) -> Rigid; 3] = [
            |t| recentred(if (8.0..8.05).contains(&t) { 9.0 } else { 0.0 }),
            |t| recentred(if (8.0..8.1).contains(&t) { 9.0 } else { 0.0 }),
            |t| recentred(if (8.0..8.17).contains(&t) { 9.0 } else { 0.0 }),
        ];
        let said: Vec<usize> = gone.into_iter().map(|home| (1..=24).map(|seed| streamed(&Night { seed, home, seconds: 12.0, ..Default::default() }, stream).len()).sum()).collect();
        println!("BACK {name:<32} {said:?} of 24 each");
        all += said.iter().sum::<usize>();
    }
    assert_eq!(all, 0);
}

/// A stream that tells where each device will be 30 ms on, by its last step: the packet of a jump goes about three times too far,
/// and the next one is back where it should be. All of them in one packet, some of them told twice.
fn foretold(seed: u64, home: fn(f64) -> Rigid, (frames, every): (f64, f64), still: bool, seconds: f64) -> Vec<(f64, Noticed)> {
    let mut dice = Dice(seed * 7919);
    (0..40).for_each(|_| _ = dice.next());
    let body = Body::new(1.0, &mut dice);
    let (space, _) = truth();
    let (devices, mut watch, mut out) = (room(), Watch::default(), Vec::new());
    let place = |i: u32, t: f64| if still { Rigid { t: [[0.004 * (2.0 * t).sin(), 1.65, 0.0], [-0.25, 1.1, -0.3], [0.25, 1.2, -0.45]][i as usize], ..Rigid::IDENTITY } } else { body.at(i, t) };
    let mut packets: Vec<(f64, [Rigid; 3])> = Vec::new();
    let (mut before, mut read, mut due, mut lost) = (None::<(f64, [Rigid; 3])>, dice.next() / frames, 0.0f64, 0.0);
    while read < seconds {
        let is: [Rigid; 3] = std::array::from_fn(|i| home(read).then(&place(i as u32, read)));
        let mut told = is;
        if let Some((at, was)) = before {
            let f = 1.0 + 0.03 / (read - at);
            for i in 0..3 {
                let mut rough = |x: f64, by: f64| x + dice.bell() * by;
                let t = std::array::from_fn(|k| rough(was[i].t[k] + f * (is[i].t[k] - was[i].t[k]), 0.003));
                let side = if (0..4).map(|k| was[i].q[k] * is[i].q[k]).sum::<f64>() < 0.0 { -1.0 } else { 1.0 };
                let q: [f64; 4] = std::array::from_fn(|k| rough(was[i].q[k] + f * (side * is[i].q[k] - was[i].q[k]), 0.0045));
                let n = q.iter().map(|x| x * x).sum::<f64>().sqrt();
                told[i] = Rigid { q: q.map(|x| x / n), t };
            }
        }
        before = Some((read, is));
        if dice.next() < 0.2 / 72.0 {
            lost = read + 0.04 + 0.12 * dice.next();
        }
        due = (due + 0.0002).max(read + 0.03 + 0.005 * (1.3 * read).sin() + 0.009 * dice.bell().abs());
        if dice.next() < 0.08 {
            told = packets.last().map_or(told, |p| p.1);
        }
        if read >= lost {
            packets.push((due, told));
        }
        // Read on the first frame after a 72nd of a second.
        read += (frames / 72.0).ceil() / frames;
    }
    for step in 0..(seconds / every) as u64 {
        let now = step as f64 * every;
        // Told on a frame of the driver's.
        let n = packets.partition_point(|p| (p.0 * frames).ceil() / frames <= now);
        let seen = |i: u32| if i < 3 { n.checked_sub(1).map(|n| Seen { at: (packets[n].0 * frames).ceil() / frames, pose: packets[n].1[i as usize] }) } else { let at = (now * 120.0).floor() / 120.0; Some(Seen { at, pose: space.inverse().then(&if still { Rigid { t: [0.1 * f64::from(i) - 0.6, 0.9, 0.1], ..Rigid::IDENTITY } } else { body.at(i, at) }) }) };
        if let Some(noticed) = watch.turn(now, &devices, seen, Some(&space)) {
            out.push((now, noticed));
        }
    }
    out
}

/// As the sandbox's driver has it: 60 cm to the side, 30 back, a third of a radian.
fn thrown(at: f64) -> Rigid {
    if at > 8.0 { Rigid { q: exp([0.0, 0.36, 0.0]), t: [0.6, 0.0, -0.3] } } else { Rigid::IDENTITY }
}

#[test]
fn a_jump_told_too_far_at_first_is_still_one() {
    let mut bad = String::new();
    for (what, home) in [("thrown", thrown as fn(f64) -> Rigid), ("back", |t| if t > 8.0 { Rigid::IDENTITY } else { thrown(9.0) }), ("recentred", recentred), ("stepped", stepped)] {
        // The last: a computer so busy that the watch looks at half of it.
        for (frames, every) in [(90.0, 0.02), (250.0, 0.02), (1000.0, 0.02), (250.0, 0.045)] {
            for still in [true, false] {
                let (mut once, mut worst) = (0, 0.0f64);
                for seed in 1..=24 {
                    let said = foretold(seed, home, (frames, every), still, 12.0);
                    if let [(at, Noticed::Jump(jump))] = said[..] {
                        if jump.home && at > 8.0 {
                            once += 1;
                            worst = worst.max(left(&jump, &home(9.0).then(&home(0.0).inverse())));
                        }
                    }
                }
                println!("FORETOLD {what:<10} {frames:>4} frames, looks every {every:.3}, still {still:<5}: once {once:>2} of 24, worst {:>3.0} mm", worst * 1e3);
                if once < if every > 0.04 { 18 } else { 20 } || worst > 0.2 {
                    bad += &format!("{what}, {frames}, {every}, {still}: {once}, {worst:.3}\n");
                }
            }
        }
    }
    assert!(bad.is_empty(), "\n{bad}");
}

/// Nothing comes from the headset and its hands for a moment, at any time after a jump: it is told all the same, once.
#[test]
fn a_silence_after_a_jump_does_not_hide_it() {
    let (space, _) = truth();
    let devices = room();
    let place = |i: u32| Rigid { t: [[0.0, 1.65, 0.0], [-0.25, 1.1, -0.3], [0.25, 1.2, -0.45]][i as usize], ..Rigid::IDENTITY };
    let mut bad = Vec::new();
    for from in 1..30 {
        for long in [0.05, 0.13, 0.16] {
            let from = 8.0 + 0.02 * f64::from(from);
            let (mut watch, mut said, mut last) = (Watch::default(), Vec::new(), 0.0);
            for step in 0..600 {
                let now = f64::from(step) * 0.02;
                let at = (now * 72.0).floor() / 72.0;
                if !(from..from + long).contains(&at) {
                    last = at;
                }
                let seen = |i: u32| Some(if i < 3 { Seen { at: last, pose: thrown(last).then(&place(i)) } } else { Seen { at: now, pose: space.inverse().then(&Rigid { t: [0.1 * f64::from(i) - 0.6, 0.9, 0.1], ..Rigid::IDENTITY }) } });
                said.extend(watch.turn(now, &devices, seen, Some(&space)));
            }
            if !matches!(said[..], [Noticed::Jump(j)] if j.home && left(&j, &thrown(9.0)) < 0.02) || watch.missed().is_some() {
                bad.push(format!("silent for {long} s from {:.2} s after it: {} said", from - 8.0, said.len()));
            }
        }
    }
    assert!(bad.is_empty(), "{} of 87: {bad:#?}", bad.len());
}

/// A headset that loses itself alone is no jump, and the log says why.
#[test]
fn a_leap_that_is_no_jump_says_why() {
    let (space, _) = truth();
    let (devices, mut watch, mut why) = (room(), Watch::default(), Vec::new());
    for step in 0..600 {
        let now = f64::from(step) * 0.02;
        let place = |i: u32| Rigid { t: [f64::from(i) * 0.3, 1.2, if i == 0 && now > 8.0 { 0.6 } else { 0.0 }], ..Rigid::IDENTITY };
        assert_eq!(watch.turn(now, &devices, |i| Some(Seen { at: now, pose: if i < 3 { place(i) } else { space.inverse().then(&place(i)) } }), Some(&space)), None);
        why.extend(watch.missed());
    }
    assert!(matches!(why[..], [(m, "a hand did not go along")] if (m - 0.6).abs() < 0.01), "{why:?}");
}
