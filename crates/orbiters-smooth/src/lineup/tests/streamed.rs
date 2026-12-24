//! Shakes as a streamed headset tells them: poses predicted ahead and smoothed on the way, arriving early and late, some twice and
//! some never, while the tracker's own system is quick and even. A person shakes hard, and no grip is a vice.
use super::*;
use crate::calibrate::tests::Dice;

/// How the headset's system tells where the controller is, how the tracker's does, and how it is shaken.
#[derive(Clone, Copy, Debug)]
pub(super) struct Setup {
    pub name: &'static str,
    /// Readings a second of the controller.
    pub hz: f64,
    /// Seconds: how unevenly a reading arrives, how far the delay wanders, how far ahead it is predicted, how much it is smoothed.
    pub jitter: f64,
    pub wander: f64,
    pub ahead: f64,
    pub smooth: f64,
    pub noise: (f64, f64),
    /// Dropouts a second, of 40 to 160 ms; the part of readings told again instead of a new one.
    pub drops: f64,
    pub again: f64,
    /// What the hand gives, at the hardest reversals: metres, radians.
    pub gives: (f64, f64),
    /// Times a second, metres either way, radians either way.
    pub shake: (f64, f64, f64),
    /// It slips in the hand once, on the way: metres.
    pub slips: f64,
}

const CABLE: Setup = Setup { name: "cable, even", hz: 90.0, jitter: 0.001, wander: 0.0, ahead: 0.0, smooth: 0.0, noise: (0.001, 0.003), drops: 0.0, again: 0.0, gives: (0.001, 0.005), shake: (3.0, 0.07, 0.4), slips: 0.0 };
const STEAM_LINK: Setup = Setup { name: "Steam Link 90 Hz", jitter: 0.004, wander: 0.003, ahead: 0.02, smooth: 0.004, noise: (0.002, 0.006), drops: 0.1, again: 0.05, gives: (0.002, 0.015), ..CABLE };
const DESKTOP: Setup = Setup { name: "Virtual Desktop 72 Hz", hz: 72.0, jitter: 0.007, wander: 0.005, ahead: 0.03, smooth: 0.006, noise: (0.003, 0.009), drops: 0.2, again: 0.08, gives: (0.003, 0.02), ..CABLE };

pub(super) const SETUPS: [Setup; 11] = [
    CABLE,
    STEAM_LINK,
    DESKTOP,
    Setup { name: "the same, shaken hard", shake: (4.2, 0.11, 0.6), ..DESKTOP },
    Setup { name: "the same, gently", shake: (2.2, 0.04, 0.25), ..DESKTOP },
    Setup { name: "the same, wrist hardly turns", shake: (3.2, 0.09, 0.15), ..DESKTOP },
    Setup { name: "busy PC and bad Wi-Fi", jitter: 0.015, wander: 0.01, ahead: 0.04, drops: 0.6, again: 0.25, ..DESKTOP },
    Setup { name: "the same, shaken hard", jitter: 0.015, wander: 0.01, ahead: 0.04, drops: 0.6, again: 0.25, shake: (4.2, 0.11, 0.6), ..DESKTOP },
    Setup { name: "poses that tremble by 8 mm", noise: (0.008, 0.02), ..DESKTOP },
    Setup { name: "a grip that gives", gives: (0.007, 0.05), ..DESKTOP },
    Setup { name: "one that slips 2 cm once", slips: 0.02, ..DESKTOP },
];

pub(super) fn dice(seed: u64) -> Dice {
    let mut dice = Dice(seed * 7919);
    (0..40).for_each(|_| _ = dice.next());
    dice
}

/// Where the other space lies: anywhere, and leaning by less than a degree, as two systems that each know which way is down do.
pub(super) fn truth(dice: &mut Dice) -> Rigid {
    let lean = [0.006 * dice.bell(), 0.006 * dice.bell()];
    Rigid { q: quat_mul(exp([lean[0], 0.0, lean[1]]), exp([0.0, 6.3 * dice.next(), 0.0])), t: [2.0 * dice.bell(), 0.1 * dice.bell(), 2.0 * dice.bell()] }
}

/// The hand over time, from rest: no two shakes of it are alike.
struct Hand {
    /// For each of three places and three turns: amplitude, times a second, phase; twice.
    waves: [[(f64, f64, f64); 2]; 6],
    at: [f64; 3],
}

impl Hand {
    fn new(s: &Setup, dice: &mut Dice) -> Self {
        let (often, far, turned) = s.shake;
        let often = often * (0.85 + 0.3 * dice.next());
        // Mostly one way, the others as they come.
        let (main, wrist) = ((dice.next() * 3.0) as usize % 3, (dice.next() * 3.0) as usize % 3);
        let waves = std::array::from_fn(|i| {
            let most = if i < 3 { far * if i == main { 1.0 } else { 0.25 + 0.35 * dice.next() } } else { turned * if i - 3 == wrist { 1.0 } else { 0.2 + 0.4 * dice.next() } };
            [(most * 0.85, often, dice.next() * 6.3), (most * 0.35, often * (0.35 + 0.3 * dice.next()), dice.next() * 6.3)]
        });
        Self { waves, at: [0.2 * dice.bell(), 1.2 + 0.1 * dice.bell(), -0.35] }
    }
    fn pose(&self, t: f64) -> Rigid {
        let begun = (t / 0.4).clamp(0.0, 1.0);
        let v: [f64; 6] = std::array::from_fn(|i| begun * self.waves[i].iter().map(|(a, f, p)| a * (std::f64::consts::TAU * f * t + p).sin()).sum::<f64>());
        let q = quat_mul(exp([0.4 + v[3], 0.0, 0.0]), quat_mul(exp([0.0, -0.3 + v[4], 0.0]), exp([0.0, 0.0, v[5]])));
        Rigid { q, t: std::array::from_fn(|k| self.at[k] + v[k]) }
    }
}

/// The two devices as their systems tell them, shaken together for `seconds`; the tracker sits on the controller as `sits` says.
pub(super) fn shaken(s: &Setup, space: &Rigid, sits: &Rigid, seconds: f64, dice: &mut Dice) -> (Vec<Seen>, Vec<Seen>) {
    let hand = Hand::new(s, dice);
    let rough = |r: Rigid, noise: (f64, f64), dice: &mut Dice| Rigid { q: quat_mul(r.q, exp([0; 3].map(|_: i32| dice.bell() * noise.1))), t: r.t.map(|x| x + dice.bell() * noise.0) };
    // The headset's: read evenly, smoothed, predicted ahead from its own last readings, then on its way.
    let (mut a, mut last, mut eased): (Vec<Seen>, f64, Option<Rigid>) = (Vec::new(), 0.0, None);
    let (wanders, mut gone) = ((0.1 + 0.2 * dice.next(), dice.next() * 6.3), 0.0);
    for i in 0..((seconds + 0.2) * s.hz) as usize {
        let t = i as f64 / s.hz;
        let read = hand.pose(t);
        let part = 1.0 - (-1.0 / s.hz / s.smooth.max(1e-6)).exp();
        let was = eased.unwrap_or(read);
        let is = was.toward(&read, part);
        eased = Some(is);
        // Straight on as it went: past where the hand turns round.
        let told = rough(was.toward(&is, 1.0 + s.ahead * s.hz), s.noise, dice);
        let late = 0.03 + s.wander * (std::f64::consts::TAU * wanders.0 * t + wanders.1).sin() + s.jitter * dice.bell().abs() * 1.25;
        let at = (t + late).max(last + 0.0002);
        if dice.next() < s.drops / s.hz {
            gone = t + 0.04 + 0.12 * dice.next();
        }
        if t < gone {
            continue;
        }
        let pose = if dice.next() < s.again { a.last().map_or(told, |l| l.pose) } else { told };
        a.push(Seen { at, pose });
        last = at;
    }
    // The tracker's: quick and even; it lags or tips a little in the hand as that turns round, and creeps.
    let (tips, creeps) = ([dice.bell(), dice.bell(), dice.bell()], [dice.bell(), dice.bell(), dice.bell()]);
    let hard = s.shake.1 * (std::f64::consts::TAU * s.shake.0).powi(2);
    let mut b = Vec::new();
    for i in 0..((seconds + 0.2) * 150.0) as usize {
        let t = i as f64 / 150.0;
        let (before, is, after) = (hand.pose(t - 0.01), hand.pose(t), hand.pose(t + 0.01));
        let pull: [f64; 3] = std::array::from_fn(|k| (before.t[k] + after.t[k] - 2.0 * is.t[k]) / 1e-4 / hard);
        let pull = rotate(crate::calibrate::conj(is.q), pull);
        let slow = 0.4 * (t * 0.7).sin();
        let give = Rigid { q: exp(std::array::from_fn(|k| s.gives.1 * (pull[(k + 1) % 3] * tips[k] + slow * creeps[k]))), t: std::array::from_fn(|k| s.gives.0 * (slow * creeps[(k + 1) % 3] - pull[k])) };
        let give = if t > 1.7 { give.then(&Rigid { q: exp([0.0, 4.0 * s.slips, 0.0]), t: [s.slips, 0.0, 0.0] }) } else { give };
        let mut pose = rough(space.inverse().then(&is).then(&give).then(&sits.inverse()), (0.0005, 0.0015), dice);
        // Now and then its system is off for a reading.
        if dice.next() < 0.004 {
            pose.t[1] += 0.05;
        }
        b.push(Seen { at: t + 0.004 + 0.001 * dice.bell().abs(), pose });
    }
    a.sort_by(|x, y| x.at.total_cmp(&y.at));
    b.sort_by(|x, y| x.at.total_cmp(&y.at));
    (a, b)
}

/// What a person got: when it was taken, how far off places in the room are, the times it was refused and the part of the time
/// it asked for a tighter grip.
#[derive(Debug, Default)]
pub(super) struct Went {
    pub taken: Option<f64>,
    pub off: f64,
    pub refused: Vec<Shaken>,
    pub tighter: f64,
    /// How far off it said they are at most about.
    pub room: f64,
    /// The longest turn of the arithmetic (seconds).
    pub longest: f64,
}

/// `s` as seen from a person who shakes tracker 5 (then 6, and 7), `seconds` each at most, the others still on the body meanwhile.
pub(super) fn try_it(s: &Setup, seed: u64, seconds: f64, trackers: u32) -> Vec<Went> {
    let mut dice = dice(seed);
    let space = truth(&mut dice);
    let devices: Vec<Device> = room().into_iter().chain([device(2, Kind::Hand, "home"), device(7, Kind::Tracker, "far")]).collect();
    let mut l = LineUp::default();
    l.start_shakes(0.0, false);
    let (mut out, mut start) = (Vec::new(), 0.0);
    for held in 5..5 + trackers {
        let sits = Rigid { q: exp([0.4 + dice.next(), -1.0 + dice.next(), 0.3]), t: [0.05 * dice.bell(), -0.05 + 0.03 * dice.bell(), 0.05] };
        let (a, b) = shaken(s, &space, &sits, seconds, &mut dice);
        let mut all: Vec<(u32, Seen)> = a.iter().map(|s| (1, *s)).chain(b.iter().map(|s| (held, *s))).collect();
        // The body bounces along with the shake, and the other hand with it.
        let bounce = |t: f64, by: f64, x: f64| Rigid { q: exp([by * (18.0 * t + 9.0 * x).sin(), 0.02, by * (7.0 * t + 5.0 * x).sin()]), t: [x, 0.9 + 0.01 * (18.0 * t + 3.0 * x).sin(), 0.0] };
        all.extend(b.iter().flat_map(|s| (5..8).filter(|i| *i != held).map(|i| (i, Seen { at: s.at, pose: space.inverse().then(&bounce(s.at, 0.05, 0.1 * f64::from(i))) }))));
        all.extend(a.iter().map(|s| (2, Seen { at: s.at, pose: bounce(s.at, 0.1, -0.3) })));
        all.sort_by(|x, y| x.1.at.total_cmp(&y.1.at));
        let (mut went, mut turned, mut turns, mut last) = (Went::default(), 0.0, 0.0, None);
        for (device, seen) in all {
            let at = start + seen.at;
            l.feed(device, Seen { at, ..seen });
            if at - turned < 0.011 {
                continue;
            }
            turned = at;
            let began = std::time::Instant::now();
            l.turn(at, &devices);
            went.longest = went.longest.max(began.elapsed().as_secs_f64());
            turns += 1.0;
            let is = match l.step() {
                Step::Shaking(is) => is,
                Step::Lined { within, .. } => Shaking { last: Some(Shaken::Good), within: Some(within), ..Default::default() },
                other => panic!("{other:?}"),
            };
            went.tighter += f64::from(u8::from(is.loose));
            if is.taken & bit(held) != 0 || !matches!(l.step(), Step::Shaking(_)) {
                let (_, is_at) = l.moves(&devices).unwrap();
                let miss = |p: [f64; 3]| length(crate::calibrate::sub(is_at.apply(space.inverse().apply(p)), p));
                (went.taken, went.room) = (Some(seen.at), is.within.unwrap());
                went.off = [[0.0, 1.0, 0.0], [0.5, 0.0, -0.5], [-0.5, 0.1, 0.4], [0.0, 1.7, 0.2]].map(miss).into_iter().fold(0.0, f64::max);
                start = at + 0.7;
                break;
            }
            if held == 5 && is.last != last {
                last = is.last;
                went.refused.extend(last);
            }
        }
        for r in l.reports() {
            if std::env::var("EACH").is_ok() {
                println!("  {} {seed} {held}: {r}; off {:.0}", s.name, went.off * 1e3);
            }
        }
        went.tighter /= turns;
        let missed = went.taken.is_none();
        out.push(went);
        if missed {
            break;
        }
    }
    out
}

fn middle(mut v: Vec<f64>, part: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    if v.is_empty() { f64::NAN } else { v[((v.len() - 1) as f64 * part).round() as usize] }
}

/// `count` people with each setup: how many are done in time, how long it takes, and how far off the room is after each tracker.
fn played(s: &Setup, count: u64, trackers: u32) -> Vec<Vec<Went>> {
    std::thread::scope(|scope| (1..=count).map(|seed| scope.spawn(move || try_it(s, seed, 14.0, trackers))).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect())
}

/// Prints what a person meets on each kind of setup, before and after a change of the arithmetic.
#[test]
fn a_streamed_shake_is_taken() {
    let count = std::env::var("SHAKES").ok().and_then(|n| n.parse().ok()).unwrap_or(6u64);
    let mut bad = String::new();
    for s in SETUPS {
        let all = played(&s, count, 3);
        let firsts = || all.iter().map(|w| &w[0]);
        let part = |by: f64| firsts().filter(|w| w.taken.is_some_and(|t| t <= by)).count() as f64 / count as f64;
        let times: Vec<f64> = firsts().filter_map(|w| w.taken).collect();
        let offs = |i: usize| -> Vec<f64> { all.iter().filter_map(|w| w.get(i)).filter(|w| w.taken.is_some()).map(|w| w.off * 1e3).collect() };
        let told: Vec<f64> = all.iter().flatten().filter(|w| w.taken.is_some()).map(|w| w.off / w.room).collect();
        let tighter = firsts().map(|w| w.tighter).sum::<f64>() / count as f64;
        println!(
            "{:<29} in 4 s {:>3.0} %, in all {:>3.0} % | seconds {:>3.1} / {:>3.1} | off mm {:>2.0} / {:>2.0}, two {:>2.0} / {:>2.0}, three {:>2.0} / {:>2.0} | off by told {:.1} / {:.1} | refused {:?} | asks tighter {:.0} % | {:.0} ms",
            s.name,
            part(4.0) * 100.0,
            part(99.0) * 100.0,
            middle(times.clone(), 0.5),
            middle(times.clone(), 0.9),
            middle(offs(0), 0.5),
            middle(offs(0), 0.9),
            middle(offs(1), 0.5),
            middle(offs(1), 0.9),
            middle(offs(2), 0.5),
            middle(offs(2), 0.9),
            middle(told.clone(), 0.5),
            middle(told, 0.9),
            firsts().flat_map(|w| w.refused.clone()).collect::<Vec<_>>(),
            tighter * 100.0,
            all.iter().flatten().map(|w| w.longest).fold(0.0, f64::max) * 1e3
        );
        if part(99.0) < 1.0 || tighter > 0.05 || middle(times, 0.9) > 8.0 || middle(offs(0), 0.5) > 70.0 {
            bad += &format!("{} {tighter:.2}; ", s.name);
        }
    }
    assert!(bad.is_empty(), "{bad}");
}

/// The controller alone is shaken; every tracker is still where it is worn.
#[test]
fn a_tracker_that_is_not_in_the_hand_lines_nothing_up() {
    for seed in 1..=4 {
        let mut dice = dice(seed);
        let space = truth(&mut dice);
        let (a, b) = shaken(&DESKTOP, &space, &Rigid::IDENTITY, 14.0, &mut dice);
        let mut l = LineUp::default();
        l.start_shakes(0.0, false);
        let mut next = 0;
        for s in &a {
            while next < b.len() && b[next].at <= s.at {
                // The wrist shakes, the elbow and the leg go along with it.
                let t = b[next].at;
                let part = |by: f64, at: [f64; 3]| {
                    let hand = space.then(&b[next].pose);
                    Seen { at: t, pose: space.inverse().then(&Rigid { q: Rigid::IDENTITY.toward(&hand, by).q, t: std::array::from_fn(|k| at[k] + by * hand.t[k]) }) }
                };
                l.feed(5, part(0.25, [0.1, 0.8, 0.1]));
                l.feed(6, part(0.04, [0.1, 0.5, 0.1]));
                next += 1;
            }
            l.feed(1, *s);
            l.turn(s.at, &room());
            assert!(l.kept().is_none(), "seed {seed} at {:.1}: {:?}", s.at, l.reports().iter().map(|r| r.to_string()).collect::<Vec<_>>());
        }
    }
}

/// Plays one shake again: how it ends now, and what is made of it.
fn again(hand: &[Seen], tracker: &[Seen]) -> (Option<Report>, Option<Rigid>) {
    let mut l = LineUp::default();
    l.start_shakes(hand[0].at, false);
    let mut next = 0;
    for s in hand {
        while next < tracker.len() && tracker[next].at <= s.at {
            l.feed(5, tracker[next]);
            next += 1;
        }
        l.feed(1, *s);
        l.turn(s.at, &room());
        if let Some(report) = l.reports().pop() {
            return (Some(report), l.kept().map(|k| k.space));
        }
    }
    (None, None)
}

/// What is written down of a shake is enough to go through it again. With `ORBITERS_SHAKES=<file>`, somebody's own shakes are.
#[cfg(feature = "install")]
#[test]
fn a_shake_that_was_kept_can_be_played_again() {
    let mut file = String::from("not a file of shakes");
    for seed in 1..=7 {
        let mut dice = dice(seed);
        let space = truth(&mut dice);
        let (a, b) = shaken(&DESKTOP, &space, &Rigid { t: [0.03, -0.05, 0.05], ..Rigid::IDENTITY }, 9.0, &mut dice);
        let later = |t: Vec<Seen>| -> Vec<Seen> { t.into_iter().map(|s| Seen { at: s.at + 5000.0, ..s }).collect() };
        let (report, is) = again(&later(a), &later(b));
        let report = report.unwrap();
        file = kept::with(&file, std::slice::from_ref(&report));
        let (end, hand, tracker) = kept::read(&file).pop().unwrap();
        assert!(end == "Good" && kept::worth(&report) && hand[0].at.abs() < 1e-9, "{end}");
        let (_, anew) = again(&hand, &tracker);
        assert!(anew.is_some_and(|x| length(crate::calibrate::sub(x.apply([0.0; 3]), is.unwrap().apply([0.0; 3]))) < 0.03), "{anew:?} {is:?}");
    }
    assert!(kept::read(&file).len() == 5 && file.len() < 2_000_000, "{}", file.len());
    if let Ok(path) = std::env::var("ORBITERS_SHAKES") {
        for (end, hand, tracker) in kept::read(&std::fs::read_to_string(path).unwrap()) {
            println!("was {end}; now {}", again(&hand, &tracker).0.map_or("not ended".into(), |r| r.to_string()));
        }
    }
}
