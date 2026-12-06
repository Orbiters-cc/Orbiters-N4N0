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
            let (q, ..) = marks_predicted(&eye, &mirror, self.whole, &guess, self.unit).unwrap();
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
    let mut accepted = Vec::new();
    for d in flights() {
        let shots = d.shots();
        let guess = Matrix34 { m: d.believed };
        let views: Vec<_> = shots.iter().map(|s| (s.eye, s.mirror, s.size, s.marks)).collect();
        let enough_stereo = (0..MARKS).filter(|&k| shots.iter().all(|s| s.marks[k].is_some())).count() >= 3;
        let result = if enough_stereo {
            fit::fit_marks(&views, &guess, d.unit, true).and_then(|f| f.qualified())
        } else {
            // The one-eye read uses the metric width measured earlier in the actual replay.
            measure_known(&shots[0], Some(&shots[1]), None, d.eye_to_head.map(|m| Matrix34 { m }),
                width.unwrap_or_default(), Some((guess, d.unit)), Known { width: width.is_some(), way_up: false })
                .map(|m| (m.frame, m.unit, m.marker_rms_px))
        };
        if let Some(reference) = d.consensus {
            let (frame, unit, rms) = result.unwrap_or_else(|e| panic!("press {}: {e}", d.press));
            let reference = Matrix34 { m: reference };
            let mm = apart_m(&frame, &reference) * 1000.0;
            let deg = turned_deg(&frame, &reference);
            eprintln!("press {}: {mm:.3} mm, {deg:.3} deg, {rms:.3} px", d.press);
            assert!(mm <= 2.0 && deg <= 0.5, "press {}: {mm} mm, {deg} deg", d.press);
            if enough_stereo && width.is_none() { width = Some(width_m(unit)); }
            accepted.push(d.press);
        } else {
            assert!(result.is_err(), "press {} is underconstrained or the eyes disagree", d.press);
        }
    }
    assert_eq!(accepted, [1,2,3,4,5,9,15,17,18,20,21,23,24,25,26]);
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
fn turn8_occlusion_keeps_a_continuously_tracked_grip_but_a_lying_panel_expires() {
    let t = Instant::now();
    for holder in [None, Some(1)] {
        let mut r = Reposition::default();
        for ms in (0..=700).step_by(14) {
            let at = t + Duration::from_millis(ms);
            let sys = 1000.0 + ms as f64 / 1000.0;
            r.turn(at, Some(identity()), [None, Some(identity())], holder, Some(sys), Duration::ZERO);
            if ms == 0 || ms == 700 {
                let m = Measured { odd: ms == 0, frame_time_s: Some(sys), frame_index: Some(ms as u32), ..marked_at(plane(), identity()) };
                if ms > 0 { assert_eq!(r.known().way_up, holder.is_some()); }
                assert_eq!(r.oriented_sample(&m, holder).is_ok(), ms == 0 || holder.is_some());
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
