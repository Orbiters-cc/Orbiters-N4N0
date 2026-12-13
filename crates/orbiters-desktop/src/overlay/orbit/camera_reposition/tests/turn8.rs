//! Last saved look of each missed press. Only distinct recorded frames are replayed.
//! Consensus uses midpoints of stereo rays through the four corners, averaged by rigid hold.
//! The recording kept neither a sequence per press nor the controller at each exposure.
use super::*;

#[derive(serde::Deserialize)]
struct Flight {
    press: usize,
    frame_index: u32,
    whole: [f32; 2],
    eyes: [[[f32; 4]; 3]; 2],
    eye_to_head: [[[f32; 4]; 3]; 2],
    believed: [[f32; 4]; 3],
    unit: f32,
    marks: [[Option<[f32; 2]>; MARKS]; 2],
    predicted: [[[f32; 2]; MARKS]; 2],
    stationary_hand: Option<[[f32; 4]; 3]>,
    generation: u32,
    consensus: Option<[[f32; 4]; 3]>,
}

fn flights() -> impl Iterator<Item = Flight> {
    include_str!("../../testdata_camera/sandbox/turn8.jsonl").lines().map(|line| serde_json::from_str(line).unwrap())
}

impl Flight {
    fn shots(&self) -> [EyeShot; 2] {
        let guess = Matrix34 { m: self.believed };
        std::array::from_fn(|e| {
            let eye = Matrix34 { m: self.eyes[e] };
            let mirror = mirrors()[e];
            // The original recorder omitted Mirror, but saved five labelled predictions for
            // this very eye, pose and scale. Two distinct tangents uniquely fix each affine axis.
            // The recorder predicted at the 16:9 layout; the marks are now laid at the display's (`DISPLAY_ASPECT`, round 7): the check
            // projects at the recorder's by stretching the guess's y axis back to it.
            let mut recorded = guess;
            for row in &mut recorded.m {
                row[1] *= 9.0 / 16.0 * DISPLAY_ASPECT;
            }
            let (q, ..) = marks_predicted(&eye, &mirror, self.whole, &recorded, self.unit).unwrap();
            for (p, saved) in q.iter().zip(self.predicted[e]) {
                assert!((p[0] - saved[0]).hypot(p[1] - saved[1]) < 0.002, "projection mismatch on press {}", self.press);
            }
            EyeShot { size: self.whole, mirror, eye, marks: self.marks[e], markers: [None; 4], panel: None, frame: Some(self.frame_index) }
        })
    }
}

#[test]
fn replay_turn8_flight_records() {
    let mut width = None;
    let mut grip = None;
    let mut last_lying = None;
    let mut measured = Vec::new();
    let mut oriented = Vec::new();
    for d in flights() {
        let shots = d.shots();
        let hand = d.stationary_hand.map(|m| Matrix34 { m });
        let carried = grip.and_then(|(generation, at)| hand.filter(|_| generation == d.generation).map(|h| then(&h, &at)));
        let guess = carried.or(last_lying.filter(|_| d.press == 5)).unwrap_or(Matrix34 { m: d.believed });
        let measure = |way_up| {
            measure_known(
                &shots[0],
                Some(&shots[1]),
                None,
                d.eye_to_head.map(|m| Matrix34 { m }),
                width.unwrap_or_default(),
                Some((guess, d.unit)),
                Known { width: width.is_some(), way_up },
            )
        };
        let direct = measure(carried.is_some());
        // Count only orientation actually established by the saved evidence. On 5 and
        // 15 we can still test the numerical fit conditional on the orientation label.
        let result = if [5, 15].contains(&d.press) {
            assert!(direct.is_err(), "press {} has no prior holding orientation on file", d.press);
            measure(true)
        } else {
            if direct.is_ok() {
                oriented.push(d.press);
            }
            direct
        };
        if let Some(reference) = d.consensus {
            let m = result.unwrap_or_else(|e| panic!("press {}: {e}", d.press));
            let reference = Matrix34 { m: reference };
            let mm = apart_m(&m.frame, &reference) * 1000.0;
            let deg = turned_deg(&m.frame, &reference);
            eprintln!("press {}: {mm:.3} mm, {deg:.3} deg, RMS {:.3} px, stereo {}", d.press, m.marker_rms_px, m.stereo);
            assert!(mm <= 2.0 && deg <= 0.5, "press {}: {mm} mm, {deg} deg", d.press);
            if m.stereo && width.is_none() {
                width = Some(width_m(m.unit));
            }
            if d.press <= 4 {
                last_lying = Some(m.frame);
            }
            if m.odd {
                if let Some(hand) = hand {
                    grip = Some((d.generation, then(&undone(&hand), &m.frame)));
                }
            }
            measured.push(d.press);
        } else {
            assert!(result.is_err(), "press {} lacks sufficient correspondences", d.press);
        }
    }
    assert_eq!(measured, [1, 2, 3, 4, 5, 9, 10, 15, 17, 18, 20, 21, 23, 24, 25, 26]);
    assert_eq!(oriented, [1, 2, 3, 4, 9, 10, 17, 18, 20, 21, 23, 24, 25, 26]);
}

#[test]
fn turn8_a_measured_width_explains_the_next_recorded_pictures() {
    let mut widths = Vec::new();
    for d in flights().take(4) {
        let shots = d.shots();
        let views: Vec<_> = shots.iter().map(|s| (s.eye, s.mirror, s.size, s.marks)).collect();
        let guess = Matrix34 { m: d.believed };
        if let Some(&scale) = widths.first() {
            let fixed = fit::fit_marks(&views, &guess, scale, false).unwrap();
            assert!(fixed.consistent(), "measured width fails on press {}", d.press);
            let (pose, _, _) = fixed.qualified().unwrap();
            let reference = Matrix34 { m: d.consensus.unwrap() };
            assert!(apart_m(&pose, &reference) <= 0.002 && turned_deg(&pose, &reference) <= 0.5);
        }
        widths.push(solve_marks(&views, &guess, d.unit, true).unwrap().1);
    }
}

#[test]
/// Round 7 (orchestrator's rule): an untouched lying panel's corners at the pose the fifth mark saw keep its way up too, as a continuously
/// tracked grip does (`lying_corners_inherit_the_way_up_only_while_untouched`: not once moved or gripped).
fn turn8_occlusion_keeps_a_continuously_tracked_grip_and_an_untouched_lying_panel() {
    let t = Instant::now();
    for holder in [None, Some(1)] {
        let mut r = Reposition::default();
        // From 140 ms: a held picture's hand is taken 88 ms before its dating (round 9), its poses kept from the start.
        for ms in (0..=700).step_by(14) {
            let at = t + Duration::from_millis(ms);
            let sys = 1000.0 + ms as f64 / 1000.0;
            r.turn(at, Some(identity()), [None, Some(identity())], holder, Some(sys), Duration::ZERO);
            if ms == 140 || ms == 700 {
                let m = Measured { odd: ms == 140, frame_time_s: Some(sys), frame_index: Some(ms as u32), ..marked_at(plane(), identity()) };
                if ms > 140 {
                    assert!(r.known().way_up);
                }
                assert!(r.oriented_sample(&m, holder).is_ok());
            }
        }
    }
}

#[test]
fn turn8_a_carried_copy_out_of_view_still_gets_an_optical_press() {
    let mut r = Reposition::default();
    let t = Instant::now();
    r.press(t, pos(2.0, 0.0, -0.3), U4, Some(1), false, false);
    assert!(r.is_measuring());
    assert_eq!(r.shown(t), Shown::Measuring);
}

#[derive(serde::Deserialize)]
struct Film {
    press: usize,
    frame: u32,
    clock: f64,
    head: [[f32; 4]; 3],
    hand: [[f32; 4]; 3],
    marks: [[f32; 2]; MARKS],
}

// The original left-eye films give distinct dated images for these four presses.
// The half-resolution eye crop was resampled to 960 columns. Undo both transforms
// after finding the magenta centre inside each green contour in the compressed film.
#[test]
fn turn8_distinct_filmed_exposures_place_in_the_room_and_in_the_moving_hand() {
    let rows: Vec<Film> = include_str!("../../testdata_camera/sandbox/turn8-film.jsonl").lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let first = flights().next().unwrap();
    let shots = first.shots();
    let first_pose = measure_known(
        &shots[0],
        Some(&shots[1]),
        None,
        first.eye_to_head.map(|m| Matrix34 { m }),
        width_m(first.unit),
        Some((Matrix34 { m: first.believed }, first.unit)),
        Known::default(),
    )
    .unwrap();
    for d in flights().filter(|d| [2, 3, 4, 9].contains(&d.press)) {
        let series: Vec<_> = rows.iter().filter(|r| r.press == d.press).collect();
        let held = (d.press == 9).then_some(1);
        let reference = if held.is_some() {
            // Consensus of the nine later H02 exposures in controller space. They are withheld below.
            Matrix34 {
                m: [
                    [0.92975992, -0.31860994, 0.18448358, -0.04092406],
                    [0.1835558, 0.8355211, 0.51789165, -0.03769782],
                    [-0.31914535, -0.44765187, 0.83531674, 0.01634914],
                ],
            }
        } else {
            Matrix34 { m: d.consensus.unwrap() }
        };
        for exact in [true, false] {
            if !exact && held.is_none() {
                continue;
            }
            let t = Instant::now();
            let mut r = Reposition::default();
            // The moving hand's exposures are dated by the film's own frames here: what is tested is placing from them. As the app dates
            // pictures now (drawn 130 ms before to 10 ms after their dating), a hand this fast is told to hold still instead (round 8). Its
            // first pictures, dated less than 88 ms after the film's first pose, have no hand to be put in: no vote.
            r.dated_exactly = exact && held.is_some();
            r.width_measured(first_pose.unit);
            r.press(t, Matrix34 { m: d.believed }, d.unit, held, true, false);
            let mut put = None;
            let end = if held.is_some() { series.len() / 2 } else { series.len() };
            for row in &series[..end] {
                let at = t + Duration::from_secs_f64(row.clock - series[0].clock);
                let head = Matrix34 { m: row.head };
                let hand = Matrix34 { m: row.hand };
                r.turn(at, Some(head), [None, held.map(|_| hand)], held, Some(row.clock), Duration::ZERO);
                let eye = then(&head, &Matrix34 { m: d.eye_to_head[0] });
                let shot =
                    EyeShot { size: d.whole, mirror: mirrors()[0], eye, marks: row.marks.map(Some), markers: [None; 4], panel: None, frame: Some(row.frame) };
                if let Ok(m) = measure_known(
                    &shot,
                    None,
                    None,
                    d.eye_to_head.map(|m| Matrix34 { m }),
                    r.width_or(d.unit),
                    Some((Matrix34 { m: d.believed }, d.unit)),
                    r.known(),
                ) {
                    let vote = r.measured(&Measured { frame_index: Some(row.frame), frame_time_s: Some(row.clock), generation: r.generation(), ..m });
                    assert!(vote.is_ok() || (!exact && row.clock - series[0].clock < 0.088 + 0.001), "film press {}: {vote:?}", d.press);
                }
                if let Some(Outcome::Put { held: holder, panel, pictures, .. }) = r.decide(at) {
                    assert_eq!(holder, held);
                    assert!(pictures >= 3);
                    put = Some(panel);
                    break;
                }
            }
            if !exact {
                // Astra's verify (D): through production eligibility, the same film's moving hand is never placed and is told to hold still.
                assert!(put.is_none(), "film press {}: placed from a moving hand's pictures dated as the app dates them", d.press);
                assert_eq!(r.decide(t + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::Moving)), "film press {}", d.press);
                continue;
            }
            let pose = put.unwrap_or_else(|| panic!("no placement on film of press {}", d.press));
            let mm = apart_m(&pose, &reference) * 1000.0;
            let deg = turned_deg(&pose, &reference);
            eprintln!("film press {}: {mm:.3} mm, {deg:.3} deg", d.press);
            assert!(mm <= 2.0 && deg <= 0.5, "film press {}: {mm} mm, {deg} deg", d.press);
        }
    }
}

#[test]
fn turn8_a_thumb_over_each_corner_still_places_from_the_other_four_recorded_marks() {
    let d = flights().find(|f| f.press == 17).unwrap();
    let reference = Matrix34 { m: d.consensus.unwrap() };
    for missing in 0..ODD_MARK {
        let mut shots = d.shots();
        for shot in &mut shots {
            shot.marks[missing] = None;
        }
        let m = measure_known(
            &shots[0],
            Some(&shots[1]),
            None,
            d.eye_to_head.map(|m| Matrix34 { m }),
            width_m(d.unit),
            Some((Matrix34 { m: d.believed }, d.unit)),
            Known::default(),
        )
        .expect("four marks include the orientation disc");
        assert!(m.odd && m.stereo);
        assert!(apart_m(&m.frame, &reference) <= 0.002 && turned_deg(&m.frame, &reference) <= 0.5);
    }
}

#[test]
fn turn8_disagreeing_individually_sharp_views_cannot_certify_a_grip() {
    let d = flights().find(|f| f.press == 10).unwrap();
    let mut shots = d.shots();
    for p in shots[1].marks.iter_mut().flatten() {
        p[1] += 60.0;
    }
    assert!(measure_known(
        &shots[0],
        Some(&shots[1]),
        None,
        d.eye_to_head.map(|m| Matrix34 { m }),
        0.28185,
        Some((Matrix34 { m: d.believed }, d.unit)),
        Known { width: true, way_up: false }
    )
    .is_err());
}

#[test]
fn turn8_a_coherent_stereo_pair_cannot_be_overruled_by_an_incorrect_old_width() {
    let real = pos(0.0, 0.0, -0.8);
    let shots = pair().map(|eye| shot5(eye, real, &[0, 1, 2, 3, 4], false, Some(40)));
    let m = measure_known(&shots[0], Some(&shots[1]), None, pair(), width_m(U4) * 1.05, Some((real, U4)), Known { width: true, way_up: true });
    if let Ok(pose) = m {
        assert!(apart_m(&pose.frame, &real) < 0.005, "old width overruled the true binocular depth");
    }
}
