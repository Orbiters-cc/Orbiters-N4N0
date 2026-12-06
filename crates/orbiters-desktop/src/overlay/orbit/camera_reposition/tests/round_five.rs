use super::*;

const ALL: [usize; 5] = [0, 1, 2, 3, 4];

#[test]
fn four_corners_after_a_tracking_gap_cannot_place_upside_down() {
    let now = Instant::now();
    let mut r = Reposition::default();
    let guess = pos(0.0, 0.0, -0.45);
    let grip = Some(identity());
    r.turn(now, grip, [None, grip], Some(1), None, Duration::ZERO);
    r.told(true, true);
    r.turn(now + Duration::from_millis(14), grip, [None; 2], Some(1), None, Duration::ZERO);
    r.turn(now + Duration::from_millis(400), grip, [None, grip], Some(1), None, Duration::ZERO);
    let real = then(&guess, &with_rot(exp([0.0, 0.0, std::f32::consts::PI]), [0.0; 3]));
    let corners = pair().map(|eye| shot5(eye, real, &ALL, true, Some(99)));
    assert!(measure_known(&corners[0], Some(&corners[1]), None, pair(), width_m(U4), Some((guess, U4)), r.known()).is_err());
    let resolved = pair().map(|eye| shot5(eye, real, &ALL, false, Some(100)));
    assert!(check_put(&resolved[0], &resolved[1], real, U4, real, r.known()));
}

#[test]
fn subpixel_centres_on_a_distant_panel_do_not_certify_tilt() {
    let cv = |r: [f32; 3], t: [f32; 3]| with_rot(exp([r[0], -r[1], -r[2]]), [t[0], -t[1], -t[2]]);
    let real = cv([-0.12640124, -0.51391398, -2.83797709], [0.07258751, 0.43237785, 0.98379483]);
    let alias = cv([-0.16471583, -0.61238086, -2.8172263], [0.07277582, 0.43336397, 0.9871657]);
    let marks = |pose| shot5(pair()[0], pose, &[0, 2, 3, 4], false, Some(12));
    let biased = marks(alias);
    for (p, q) in marks(real).marks.into_iter().zip(biased.marks).filter_map(|(p, q)| p.zip(q)) {
        assert!((p[0] - q[0]).hypot(p[1] - q[1]) < 0.30);
    }
    assert!(turned_deg(&real, &alias) > 4.0);
    let known = Known { width: true, way_up: false };
    let empty = shot5(pair()[1], real, &[], false, Some(12));
    assert!(!check_put(&biased, &empty, alias, U4, real, known));
    let near = pos(0.0, 0.0, -0.45);
    let good = pair().map(|eye| shot5(eye, near, &[0, 2, 3, 4], false, Some(13)));
    assert!(check_put(&good[0], &good[1], near, U4, near, known));
}

#[test]
fn corrected_eyes_at_different_exposures_cannot_measure_a_moving_panel_width() {
    let real = pos(0.0, 0.0, -0.45);
    let next = pos(0.004, 0.0, -0.45);
    let markers = markers_in_room(&real, U4);
    let shot = |i: usize, pose, frame| {
        let mut shot = shot5(pair()[i], pose, &ALL, false, frame);
        shot.markers = markers.map(|p| project(&shot.eye, &shot.mirror, WHOLE, p));
        shot
    };
    let left = shot(0, real, Some(10));
    for right in [shot(1, next, Some(11)), shot(1, next, None)] {
        let solve = |known| measure_known(&left, Some(&right), Some(&markers), pair(), width_m(U4), Some((real, U4)), known);
        assert!(solve(Known::default()).is_err(), "different exposures gave a width");
        let mono = solve(Known { width: true, way_up: false }).expect("one qualified eye at measured width");
        assert!(!mono.stereo && apart_m(&mono.frame, &real) < 0.001);
    }
}

#[test]
fn fresh_pictures_after_a_pass_use_the_receiving_grip() {
    let t = Instant::now();
    let mut r = Reposition::default();
    let grip = pos(0.0, 0.0, -0.12);
    r.press(t, plane(), U4, Some(0), true, false);
    for ms in (0..=200).step_by(10) {
        let hand = pos(((ms as f32 - 70.0) * 0.0007).clamp(0.0, 0.06), 0.0, -0.33);
        r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(identity()), Some(hand)], Some(usize::from(ms >= 160)), None, Duration::ZERO);
    }
    for i in 0..3 {
        let m = Measured { frame_index: Some(130 + i), generation: r.generation(), ..marked_at(pos(0.06, 0.0, -0.45), identity()) };
        r.measured(&m).expect("receiving hand stationary throughout its holding");
    }
    let Some(Outcome::Put { held: Some(1), panel, .. }) = r.decide(t + Duration::from_millis(200)) else { panic!("no post-pass grip") };
    assert!(apart_m(&panel, &grip) < 0.001, "grip error {} mm", apart_m(&panel, &grip) * 1000.0);
}

#[test]
fn a_missing_sample_does_not_elect_the_empty_hand() {
    let t = Instant::now();
    let mut r = Reposition::default();
    r.press(t, plane(), U4, None, true, false);
    for (i, ms) in [60u64, 100, 140, 180, 220, 260].into_iter().enumerate() {
        let x = ms as f32 * 0.0007;
        let hand = pos(x, 0.0, -0.33);
        let other = pos(x.min(0.098) - 0.25, 0.0, -0.33);
        let sys = 1000.0 + ms as f64 / 1000.0;
        let at = t + Duration::from_millis(ms);
        r.turn(at, Some(identity()), [Some(other), (i != 1).then_some(hand)], None, Some(sys), Duration::ZERO);
        r.measured(&Measured { frame_index: Some(i as u32), frame_time_s: Some(sys), ..marked_at(pos(x, 0.0, -0.45), identity()) }).unwrap();
        if i == 2 {
            assert!(r.decide(at).is_none(), "co-moving hands and a dropout cannot identify the carrier");
        }
    }
    let Some(Outcome::Put { held: Some(1), panel, .. }) = r.decide(t + Duration::from_millis(270)) else { panic!("the right hand kept carrying after the left stopped") };
    assert!(apart_m(&panel, &pos(0.0, 0.0, -0.12)) < 0.001);
}
