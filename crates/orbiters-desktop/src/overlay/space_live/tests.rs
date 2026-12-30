use super::*;
use orbiters_smooth::calibrate::{exp, length};

fn place(yaw: f64, t: [f64; 3]) -> Rigid {
    Rigid { q: exp([0.0, yaw, 0.0]), t }
}

fn far(a: [f64; 3], b: [f64; 3]) -> f64 {
    length(std::array::from_fn(|k| a[k] - b[k]))
}

/// The tracker in the hand goes straight to its place, however far the two rooms are turned, and stands there at the end.
#[test]
fn the_held_one_goes_straight_and_evenly_to_its_place() {
    let (from, to, about) = (Rigid::IDENTITY, place(2.4, [3.0, 0.1, -2.0]), [4.0, 1.1, 2.0]);
    let mut live = Live::new(from, from, 0.0);
    assert_eq!(live.way.at(0.0), from);
    live.goes(to, about, 1.0);
    let (a, b) = (from.apply(about), to.apply(about));
    let mut last = far(a, b);
    let mut fastest = 0.0f64;
    for i in 1..=36 {
        let at = live.way.at(1.0 + f64::from(i) / 72.0).apply(about);
        let rest = far(at, b);
        assert!((far(a, at) + rest - far(a, b)).abs() < 1e-6, "on the line between the two");
        assert!(rest < last + 1e-9);
        fastest = fastest.max(last - rest);
        last = rest;
    }
    assert!(last < 1e-6 && fastest < 0.1 * far(a, b), "{fastest}");
    assert_eq!(live.way.at(9.0), to);
}

/// Corrected ten times a second it goes on from where it is: never a step before the eyes.
#[test]
fn corrections_on_the_way_are_no_steps() {
    let mut live = Live::new(Rigid::IDENTITY, Rigid::IDENTITY, 0.0);
    let about = [1.0, 1.0, 1.0];
    let mut last = live.way.at(0.0).apply(about);
    for i in 0..720 {
        let now = f64::from(i) / 720.0 * 2.0;
        if i % 36 == 0 {
            live.goes(place(0.2 + now * 0.3, [1.0 + 0.4 * now, 0.02 * f64::from(i % 5), -0.6]), about, now);
        }
        let at = live.way.at(now).apply(about);
        // (Two metres off at the most: six times that a second.)
        assert!(far(at, last) < 0.04, "{now}: {}", far(at, last));
        last = at;
    }
}

/// The owner: no jump at the end. SteamVR is given the new place once the marks stand there, and shows it some frames later: the marks stay.
#[test]
fn nothing_jumps_as_the_line_up_is_taken() {
    let (old, new) = (place(0.3, [0.4, 0.0, 1.0]), place(1.9, [2.0, 0.05, -1.0]));
    let raw = |t: f64| Rigid { q: exp([0.1, 0.4 * t, 0.0]), t: [0.5 + 0.3 * t, 1.0, 0.2] };
    let mut live = Live::new(old, old, 0.0);
    live.goes(new, raw(0.0).t, 0.0);
    assert!(!live.arrived(0.1), "not while they are on their way");
    let (mut last, mut given_at) = (None, None);
    for i in 0..144 {
        let now = f64::from(i) / 72.0;
        if given_at.is_none() && live.arrived(now) {
            live.gave(new, now);
            given_at = Some(now);
        }
        // SteamVR shows it two frames later.
        let shows = if given_at.is_some_and(|t| now - t > 0.028) { new } else { old };
        let at = live.thought(&shows.then(&raw(now)), last, now).t;
        if let Some(last) = last {
            // (Three metres in half a second, and the hand's own way.)
            assert!(far(at, last) < 0.35, "{now}: {}", far(at, last));
        }
        if now > 0.55 {
            assert!(far(at, new.then(&raw(now)).t) < 1e-9, "{now}");
        }
        last = Some(at);
    }
    assert!(given_at.is_some_and(|t| (0.49..0.55).contains(&t)), "{given_at:?}");
}

/// An estimate that never comes to rest holds nothing up.
#[test]
fn a_line_up_waits_a_second_at_most() {
    let mut live = Live::new(Rigid::IDENTITY, Rigid::IDENTITY, 0.0);
    let taken = (0..200).map(|i| f64::from(i) * 0.02).find(|now| {
        live.goes(place(*now, [1.0, 0.0, 0.0]), [0.0; 3], *now);
        live.arrived(*now)
    });
    assert!(taken.is_some_and(|t| t <= 1.05), "{taken:?}");
}

fn device(i: u32, at: [f32; 3]) -> (u32, Matrix34) {
    (i, space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], at))
}

/// In the hand with a controller: its ring, and a line between the two until they are together.
#[test]
fn a_line_says_what_is_left_between_the_tracker_and_its_controller() {
    let stands = space::from_axes([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.1, 0.0]);
    let raw = [device(0, [0.0, 1.7, 0.0]), device(1, [0.3, 1.2, -0.4]), device(5, [1.8, 0.9, 0.6]), device(6, [0.0, 0.2, 0.1])];
    let mut live = Live::new(Rigid::IDENTITY, Rigid::IDENTITY, 0.0);
    (live.trackers, live.done) = (1 << 5 | 1 << 6, 0.4);
    let mut last = Vec::new();
    let laid = lay(&live, 0.0, &raw, &stands, &mut last);
    assert_eq!((laid.trackers.len(), laid.ring, laid.line, last.len()), (2, None, None, 2), "nobody holds one yet");
    live.held = Some((1, 5));
    let laid = lay(&live, 0.0, &raw, &stands, &mut last);
    let at = |i: usize| space::apply(&stands, space::position(&laid.trackers[i].1));
    assert!(space::length(space::sub(at(0), [1.8, 0.9, 0.6])) < 1e-4 && space::length(space::sub(at(1), [0.0, 0.2, 0.1])) < 1e-4, "in the standing universe");
    assert!(laid.trackers[0].2.held && laid.trackers[0].2.done > 0.3 && !laid.trackers[1].2.held);
    let (line, long) = laid.line.unwrap();
    let ends = [-0.5, 0.5].map(|s| space::apply(&stands, space::apply(&line, [0.0, s * long, 0.0])));
    assert!((space::length(space::sub(ends[0], [0.3, 1.2, -0.4])) - 0.055).abs() < 1e-3, "from the controller's ring");
    assert!((space::length(space::sub(ends[1], [1.8, 0.9, 0.6])) - 0.07).abs() < 1e-3, "to the tracker's");
    // There.
    live.goes(Rigid { t: [-1.45, 0.32, -1.0], ..Rigid::IDENTITY }, [0.0; 3], 0.0);
    let laid = lay(&live, 2.0, &raw, &stands, &mut last);
    assert!(laid.ring.is_some() && laid.line.is_none());
    // Without the headset there is nobody to show it to.
    assert_eq!(lay(&live, 2.0, &raw[1..], &stands, &mut last), Laid::default());
}

/// One picture for every line: as high as the line is long, its dashes four centimetres apart up to the length it was drawn for.
#[test]
fn the_line_is_as_long_as_it_is_with_one_picture() {
    for long in [0.02f32, 0.3, 1.0, 1.6, 3.0, 7.0] {
        let (part, aspect) = line_shows(long);
        let high = LINE * (LINE_PX[1] as f32 * part) / LINE_PX[0] as f32 / aspect;
        assert!((high - long).abs() < 1e-3 * long.max(1.0), "{long}: {high}");
        let apart = high / (part * DASHES as f32);
        assert!(long > 1.6 || (apart - DASH).abs() < 1e-3, "{long}: {apart}");
    }
    let px = Canvas::new(LINE_PX[0], LINE_PX[1]).paint(0.0, paint_line).to_vec();
    let on = (0..LINE_PX[1]).map(|y| px[(4 * (y * LINE_PX[0] + LINE_PX[0] / 2) + 3) as usize] > 100).collect::<Vec<_>>();
    let dashes = on.windows(2).filter(|w| w[0] && !w[1]).count();
    assert!((DASHES - 2..=DASHES + 1).contains(&dashes), "{dashes} dashes, each to be told from the next");
}

/// Drawn as it is turned: from its side it is flat, from over it round; and no larger than its picture.
#[test]
fn a_tracker_is_drawn_as_it_is_turned() {
    let eyes = space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]);
    let drawn = |turned: &Matrix34, held: bool| {
        let mut canvas = Canvas::new(PX, PX);
        let px = canvas.paint(0.0, |p| paint_mark(p, &Seen::new(turned, &eyes, held, 0.5))).to_vec();
        let on = |x: u32, y: u32| px[(4 * (y * PX + x) + 3) as usize] > 40;
        let spread = |across: bool| {
            let hit: Vec<u32> = (0..PX).filter(|a| (0..PX).any(|b| if across { on(*a, b) } else { on(b, *a) })).collect();
            (hit[0], hit[hit.len() - 1])
        };
        (spread(true), spread(false))
    };
    let long = |s: (u32, u32)| s.1 - s.0;
    let (w, h) = drawn(&eyes, false);
    assert!(long(w).abs_diff(long(h)) < 14 && long(w) > PX / 2, "{w:?} {h:?}");
    // Its axis up: seen from the side.
    let side = space::from_axes([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0; 3]);
    let (w, h) = drawn(&side, false);
    assert!(long(h) < long(w) / 2, "{w:?} {h:?}");
    for turned in [&eyes, &side] {
        let (w, h) = drawn(turned, true);
        assert!(w.0 > 0 && h.0 > 0 && w.1 < PX - 1 && h.1 < PX - 1, "whole in its picture: {w:?} {h:?}");
    }
    assert!(!SpaceLive::default().up());
}
