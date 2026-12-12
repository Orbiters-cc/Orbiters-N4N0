use super::*;

const ALL: [usize; 5] = [0, 1, 2, 3, 4];

#[test]
fn four_corners_after_a_tracking_gap_cannot_place_upside_down() {
    let now = Instant::now();
    let mut r = Reposition::default();
    let guess = pos(0.0, 0.0, -0.45);
    let grip = Some(identity());
    r.turn(now, grip, [None, grip], Some(1), None, Duration::ZERO);
    r.width_measured(U4);
    r.oriented_sample(&marked_at(guess, identity()), Some(1)).unwrap();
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
    // To 260 ms: a vote counts once the poses of its moments, 40 ms either way, are kept (round 8); the receiving hand is still from 156 ms.
    for ms in (0..=260).step_by(10) {
        let hand = pos(((ms as f32 - 70.0) * 0.0007).clamp(0.0, 0.06), 0.0, -0.33);
        r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(identity()), Some(hand)], Some(usize::from(ms >= 160)), None, Duration::ZERO);
    }
    let undated = Measured { frame_index: Some(129), generation: r.generation(), ..marked_at(pos(0.06, 0.0, -0.45), identity()) };
    assert!(r.measured(&undated).is_err(), "no exposure fence at the pass");
    r.observe_frame(Some(128));
    for i in 0..3 {
        let m = Measured { frame_index: Some(130 + i), generation: r.generation(), ..marked_at(pos(0.06, 0.0, -0.45), identity()) };
        r.measured(&m).expect("receiving hand stationary throughout its holding");
    }
    // Undated, they are put at the newest kept head that matches theirs (260 ms): they count once its moments to 300 ms are kept.
    for ms in (270..=310).step_by(10) {
        r.turn(t + Duration::from_millis(ms), Some(identity()), [Some(identity()), Some(pos(0.06, 0.0, -0.33))], Some(1), None, Duration::ZERO);
    }
    let Some(Outcome::Put { held: Some(1), panel, .. }) = r.decide(t + Duration::from_millis(310)) else { panic!("no post-pass grip") };
    assert!(apart_m(&panel, &grip) < 0.001, "grip error {} mm", apart_m(&panel, &grip) * 1000.0);
}

#[test]
fn a_missing_sample_does_not_elect_the_empty_hand() {
    let t = Instant::now();
    // Which hand carries, told by exactly dated pictures of a camera carried at 0.7 m/s; then as the app dates them (40 ms either way): the
    // hand is too fast to place in, it waits and asks to hold still (Astra's verify, D: production eligibility, not only the test's dating).
    for exact in [true, false] {
        let mut r = Reposition::default();
        r.dated_exactly = exact;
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
        if !exact {
            assert_eq!(r.decide(t + Duration::from_millis(270)), None);
            assert_eq!(r.decide(t + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::Moving)));
            continue;
        }
        let Some(Outcome::Put { held: Some(1), panel, .. }) = r.decide(t + Duration::from_millis(270)) else { panic!("the right hand kept carrying after the left stopped") };
        assert!(apart_m(&panel, &pos(0.0, 0.0, -0.12)) < 0.001);
    }
}

#[test]
fn the_fifth_disc_on_the_opposite_edge_recovers_a_half_turn_from_pixels() {
    let (name, origins) = PAIRS[0];
    let (guess, unit) = truth(name, origins);
    let real = half_turned(&guess);
    let crops = [0, 1].map(|k| {
        let mut c = crop(&format!("{name}-{}.png", ["left", "right"][k]), origins[k]);
        draw_marks(&mut c, &eyes()[k], &mirrors()[k], &real, unit);
        c
    });
    let parts = crops.each_ref().map(|c| Part { rgba: &c.rgba, width: c.width, height: c.height, from: c.from, size: WHOLE, guided: false });
    let near = [0, 1].map(|k| shot_in(parts[k], mirrors()[k], eyes()[k], None, Some((guess, unit)), || None));
    assert!(near.iter().all(|s| s.marks[..4].iter().all(Option::is_some) && s.marks[ODD_MARK].is_none()));
    let (seed, mut shots) = opposite_edge(parts, &near, None, (guess, unit)).expect("other edge contains the fifth disc");
    for s in &mut shots { s.frame = Some(8); }
    let measured = measure_known(&shots[0], Some(&shots[1]), None, eyes(), width_m(unit), Some((seed, unit)), Known::default()).unwrap();
    assert!(measured.odd && turned_deg(&measured.frame, &real) < 2.0 && apart_m(&measured.frame, &real) < 0.005);
}

#[test]
fn common_disparity_bias_is_not_five_independent_depth_observations() {
    let real = pos(0.0, 0.0, -0.8);
    let mut shots = pair().map(|eye| shot5(eye, real, &ALL, false, Some(18)));
    for (s, shift) in shots.iter_mut().zip([-0.3, 0.3]) {
        for p in s.marks.iter_mut().flatten() { p[0] += shift; }
    }
    assert!(measure_known(&shots[0], Some(&shots[1]), None, pair(), width_m(U4), Some((real, U4)), Known::default()).is_err());
    let known = Known { width: true, way_up: false };
    let fixed = measure_known(&shots[0], Some(&shots[1]), None, pair(), width_m(U4), Some((real, U4)), known).expect("known width still places using both eyes");
    assert!(!fixed.stereo && apart_m(&fixed.frame, &real) < 0.005 && turned_deg(&fixed.frame, &real) < 2.0);

}

#[test]
fn a_new_frame_with_the_same_gaze_cannot_choose_between_two_grips() {
    let t = Instant::now();
    let mut r = Reposition::default();
    let hand = |ms: u64| pos(((ms as f32 - 200.0) * 0.0007).clamp(0.0, 0.06), 0.0, -0.33);
    r.press(t, plane(), U4, Some(1), true, false);
    // The hand stops at 286 ms. A picture may show the panel as drawn 130 ms before its dating to 10 ms after (round 9): pictures dated from
    // 430 ms show only the stopped hand, and the newest (470 ms) counts once its moments' poses, to 480 ms, are kept.
    for ms in (0..=490).step_by(10) {
        r.turn(t + Duration::from_millis(ms), Some(identity()), [None, Some(hand(ms))], Some(1), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
    }
    assert!(r.measured(&marked_at(pos(0.06, 0.0, -0.45), identity())).is_err());
    for ms in [430u32, 450, 470] {
        r.measured(&Measured { frame_index: Some(ms), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(pos(0.06, 0.0, -0.45), identity()) }).unwrap();
    }
    let Some(Outcome::Put { held: Some(1), panel, .. }) = r.decide(t + Duration::from_millis(490)) else { panic!("fresh dated grip") };
    assert!(apart_m(&panel, &pos(0.0, 0.0, -0.12)) < 0.001);
}

#[test]
fn the_right_eye_alone_at_the_view_edge_places_during_a_carry() {
    let t = Instant::now();
    let mut r = Reposition::default();
    r.dated_exactly = true;
    let grip = pos(0.0, 0.0, -0.12);
    r.press(t, pos(0.49, 0.0, -0.45), U4, Some(1), true, false);
    r.width_measured(U4);
    for ms in [0u32, 40, 80] {
        let hand = pos(0.49 + 0.0007 * ms as f32, 0.0, -0.33);
        let real = then(&hand, &grip);
        let sys = 1000.0 + ms as f64 / 1000.0;
        r.turn(t + Duration::from_millis(ms as u64), Some(identity()), [None, Some(hand)], Some(1), Some(sys), Duration::ZERO);
        let mut shots = [0, 1].map(|i| {
            let mut s = shot5(pair()[i], real, &[], false, Some(ms));
            s.mirror = mirrors()[i];
            s
        });
        assert!(!marks_in_view(&shots[0].eye, &shots[0].mirror, WHOLE, &real, U4));
        assert!(marks_in_view(&shots[1].eye, &shots[1].mirror, WHOLE, &real, U4));
        let right = &mut shots[1];
        right.marks = std::array::from_fn(|i| (i != 3).then(|| project(&right.eye, &right.mirror, WHOLE, on_panel(&real, U4, mark_units()[i])).unwrap()));
        let guess = then(&real, &pos(0.004, 0.0, 0.0));
        let m = measure_known(&shots[0], Some(&shots[1]), None, pair(), r.width_or(U4 * 1.05), Some((guess, U4)), r.known()).unwrap();
        assert!(!m.stereo && m.odd);
        r.measured(&Measured { frame_time_s: Some(sys), frame_index: Some(ms), ..m }).unwrap();
    }
    let Some(Outcome::Put { held: Some(1), panel, .. }) = r.decide(t + Duration::from_millis(90)) else { panic!("no right-eye placement") };
    assert!(apart_m(&panel, &grip) < 0.001 && turned_deg(&panel, &grip) < 1.0);
}

#[test]
fn corners_need_recent_bounded_motion_even_with_uninterrupted_controller_tracking() {
    let t = Instant::now();
    let mut r = Reposition::default();
    let hand = Some(identity());
    let panel = with_rot(exp([0.63, -0.85, 0.42]), [0.0, 0.0, -0.45]);
    assert!(turned_deg(&panel, &half_turned(&panel)) > 179.99);
    let at = |ms| t + Duration::from_millis(ms);
    let sample = |ms, frame, odd| Measured {
        odd, frame_time_s: Some(1000.0 + ms as f64 / 1000.0), frame_index: Some(ms), ..marked_at(frame, identity())
    };
    // The hand's poses from 140 ms before the first picture: a held picture's hand is taken 88 ms before its dating (round 9).
    for ms in (0..=350).step_by(14) {
        r.turn(at(ms), hand, [None, hand], Some(1), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        match ms {
            140 => { r.oriented_sample(&sample(140, panel, true), Some(1)).unwrap(); }
            154 => { r.oriented_sample(&sample(154, panel, false), Some(1)).expect("continuous four corners"); }
            168 => { assert!(r.oriented_sample(&sample(168, half_turned(&panel), false), Some(1)).is_err()); }
            350 => {
                assert!(!r.known().way_up);
                assert!(r.oriented_sample(&sample(350, panel, false), Some(1)).is_err());
                r.oriented_sample(&sample(350, panel, true), Some(1)).unwrap();
                assert!(r.known().way_up);
            }
            _ => {}
        }
    }
}

/// Round 7: a lying camera's four corners take the way up the fifth mark told seconds before where it saw the panel, but not once moved, and
/// never after a grip: turned half round in place, its corners are the same and only the fifth mark can tell.
#[test]
fn lying_corners_inherit_the_way_up_only_while_untouched() {
    let t = Instant::now();
    let mut r = Reposition::default();
    let head = Some(identity());
    let panel = with_rot(exp([0.63, -0.85, 0.42]), [0.0, 0.0, -0.45]);
    let moved = then(&panel, &with_rot(exp([0.0; 3]), [0.02, 0.0, 0.0]));
    let at = |ms| t + Duration::from_millis(ms);
    let sample = |ms, frame, odd| Measured {
        odd, frame_time_s: Some(1000.0 + ms as f64 / 1000.0), frame_index: Some(ms), ..marked_at(frame, identity())
    };
    for ms in (0..=1092).step_by(14) {
        r.turn(at(ms), head, [None; 2], None, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        match ms {
            0 => assert_eq!(r.oriented_sample(&sample(0, panel, true), None).unwrap().way_up, "the fifth mark"),
            1008 => {
                assert!(r.known().way_up, "a second after the fifth mark, still lying untouched");
                assert_eq!(r.oriented_sample(&sample(1008, panel, false), None).expect("untouched corners").way_up, "lying untouched where the fifth mark saw it");
            }
            1022 => assert!(r.oriented_sample(&sample(1022, moved, false), None).is_err(), "corners 2 cm away are another lying"),
            1036 => {
                r.gripped([false, false]);
                assert!(r.known().way_up);
                r.gripped([true, false]);
                assert!(!r.known().way_up, "a grip may have turned it half round");
            }
            1050 => assert!(r.oriented_sample(&sample(1050, panel, false), None).is_err(), "the same corners after a grip"),
            1064 => {
                r.oriented_sample(&sample(1064, half_turned(&panel), true), None).unwrap();
                assert!(r.known().way_up);
            }
            1078 => assert!(r.oriented_sample(&sample(1078, half_turned(&panel), false), None).is_ok()),
            _ => {}
        }
    }
}

/// Round 7: a press's flight record (every look, every dated turn, every vote, the outcome) is written whole to its own file, never to the log
/// that turns over at 1 MB, and only the newest are kept.
#[test]
fn a_press_record_is_written_whole_and_only_the_newest_are_kept() {
    let dir = std::env::temp_dir().join(format!("orbiters-press-trace-{}-{}", std::process::id(), crate::controller::unix_ms()));
    std::fs::create_dir_all(&dir).unwrap();
    for k in 0..PRESS_TRACES_KEPT + 5 {
        std::fs::write(dir.join(format!("{:013}-press-{k}.jsonl", k)), "{}\n").unwrap();
    }
    std::fs::write(dir.join("0000000000001-reposition-3.json"), "{}").unwrap();
    let mut trace = PressTrace::new(9_999);
    for kind in ["press", "turn", "look", "vote", "outcome"] {
        trace.push(serde_json::json!({ "kind": kind }));
    }
    trace.write(dir.clone());
    let deadline = Instant::now() + Duration::from_secs(10);
    let written = loop {
        let found = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).find(|p| p.to_string_lossy().ends_with("-press-9999.jsonl"));
        let pruned = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("-press-")).count() <= PRESS_TRACES_KEPT;
        match found {
            Some(p) if pruned => break p,
            _ if Instant::now() > deadline => panic!("no record written and pruned"),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let kinds: Vec<String> = std::fs::read_to_string(&written).unwrap().lines().map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["kind"].as_str().unwrap().to_string()).collect();
    assert_eq!(kinds, ["press", "turn", "look", "vote", "outcome"]);
    assert!(dir.join("0000000000001-reposition-3.json").exists(), "a failed look's record is not a press record");
    assert!(!dir.join(format!("{:013}-press-0.jsonl", 0)).exists(), "the oldest press record goes");
    let _ = std::fs::remove_dir_all(&dir);
}
