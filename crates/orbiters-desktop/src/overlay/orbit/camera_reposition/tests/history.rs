//! 2026-12-07 (turn13's press 15): the overlay's own turns stall (at 72 Hz one frame missed is 27.8 ms, over `POSES_DENSE`), every vote
//! whose window holds the stall is unknown, and the press used to end "hold still" on a drifting hand no vote could judge. SteamVR's pose
//! history fills the stalled moments, once it is seen to answer for the past.

use super::*;

/// History seen answering for the past on a moving device, as the overlay's check finds it: three agreeing checks.
fn trust(r: &mut Reposition) {
    for _ in 0..HISTORY_TRUSTED_AFTER {
        assert_eq!(r.history_checked([Some(identity()); 3], [Some(pos(0.0005, 0.0, 0.0)); 3], [Some(pos(0.03, 0.0, 0.0)); 3], [[None; 3]; 2]), Some(true));
    }
}

#[test]
fn history_is_trusted_only_once_seen_answering_for_the_past() {
    let mut r = Reposition::default();
    // Nothing moved: nothing to judge by.
    assert_eq!(r.history_checked([Some(identity()), None, None], [Some(identity()), None, None], [Some(pos(0.001, 0.0, 0.0)), None, None], [[None; 3]; 2]), None);
    // A runtime that answers the past with the present (the header promises now and the future only): never trusted.
    for _ in 0..10 {
        assert_eq!(r.history_checked([Some(pos(0.0, 0.0, 0.0)), None, None], [Some(pos(0.03, 0.0, 0.0)), None, None], [Some(pos(0.03, 0.0, 0.0)), None, None], [[None; 3]; 2]), Some(false));
    }
    assert!(r.history.iter().all(|d| !d.trusted()));
    // Two agreeing, one not: the run starts again.
    trust(&mut r);
    assert!(r.history.iter().all(HistoryTrust::trusted));
    assert_eq!(r.history_checked([None, Some(pos(0.0, 0.0, 0.0)), None], [None, Some(pos(0.02, 0.0, 0.0)), None], [None, Some(pos(0.03, 0.0, 0.0)), None], [[None; 3]; 2]), Some(false));
    assert!(!r.history[1].trusted());
    assert_eq!(r.history_record(), [(3, 10), (0, 1), (3, 0)]);
}

#[test]
fn the_moments_a_stalled_turn_left_unseen() {
    let t = Instant::now();
    let ms = |v: u64| t + Duration::from_millis(v);
    let mut r = Reposition::default();
    r.turn(t, Some(identity()), [Some(identity()), None], Some(0), None, Duration::ZERO);
    // Not asked before SteamVR's history is seen answering.
    assert!(r.missing_moments(ms(50), ms(50)).is_empty());
    trust(&mut r);
    // A turn in time: none.
    assert!(r.missing_moments(ms(25), ms(25)).is_empty());
    // A 50 ms stall: four moments, 10 ms apart.
    assert_eq!(r.missing_moments(ms(50), ms(50)), [10, 20, 30, 40].map(ms));
    // 120 ms: those within SteamVR's 100 ms of history only.
    assert_eq!(r.missing_moments(ms(120), ms(120)), (2..12).map(|i| ms(10 * i)).collect::<Vec<_>>());
    // Over the gap a turn takes as an interruption: none.
    assert!(r.missing_moments(ms(130), ms(130)).is_empty());
    // A filled pose keeps order, holding and generation; one before the newest or with the holding hand untracked is not kept.
    assert!(r.fill(ms(10), [Some(identity()), None]));
    assert!(!r.fill(ms(10), [Some(identity()), None]));
    assert!(!r.fill(ms(20), [None, Some(identity())]));
    assert_eq!(r.filled(), 1);
    assert_eq!(r.missing_moments(ms(50), ms(50)), [20, 30, 40].map(ms));
}

/// A press whose turns stall 50 ms in every 100 (each vote's 140 ms window holds a stall): with SteamVR's history, the votes are judged;
/// without it, none is. Then "hold still" only on the kept poses' own evidence of a moving hand (1a): a still hand, "try again".
#[test]
fn a_press_with_stalled_turns_counts_its_votes() {
    let t = Instant::now();
    let grip = pos(0.0, 0.05, -0.4);
    let run = |hand: &dyn Fn(f32) -> Matrix34, history: bool| {
        let mut r = Reposition::default();
        if history {
            trust(&mut r);
        }
        r.press(t, then(&hand(0.0), &grip), U4, Some(0), true, false);
        let mut decided = None;
        let mut ms = 0u64;
        while ms <= 1000 {
            // The overlay stalls from 40 to 90 ms of every 100.
            if !(41..90).contains(&(ms % 100)) {
                let now = t + Duration::from_millis(ms);
                for at in r.missing_moments(now, now) {
                    let back = at.duration_since(t).as_secs_f32() * 1000.0;
                    r.fill(at, [Some(hand(back)), None]);
                }
                r.turn(now, Some(identity()), [Some(hand(ms as f32)), None], Some(0), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
                // Pictures of 530-552 ms (windows 400-562 hold the stall of 440-490 and the start of 540-590), measured at the turn of 600 ms.
                if ms == 600 {
                    for at in [530u64, 541, 552] {
                        let seen = then(&hand(at as f32), &grip);
                        let _ = r.measured(&Measured { frame_index: Some(at as u32), frame_time_s: Some(1000.0 + at as f64 / 1000.0), ..marked_at(seen, identity()) });
                    }
                }
                decided = decided.or(r.decide(now));
            }
            ms += 10;
        }
        (decided.or_else(|| r.decide(t + MEASURE_AT_MOST + Duration::from_millis(1))), r.filled(), r.tally.clone())
    };
    // Held still: placed by its three votes once the history fills the stalls; unjudged without.
    match run(&|_| identity(), true) {
        (Some(Outcome::Put { panel, pictures: 3, .. }), filled, _) => assert!(apart_m(&panel, &grip) < 0.001 && filled > 0, "{filled}"),
        other => panic!("a still hand, stalls filled: {other:?}"),
    }
    let (unfilled, filled, tally) = run(&|_| identity(), false);
    assert_eq!((unfilled, filled), (Some(Outcome::Missed(Missed::NotFound)), 0));
    assert!(tally.is_some_and(|t| t.counted == 0 && t.unknown.iter().any(|(why, n)| why.contains("25 ms apart") && *n == 3)));
    // Drifting 5 cm/s (7 mm over a vote's window, over AGREE_M): the filled votes moved; unfilled, no vote judged but the kept poses
    // show the hand moving: "hold still" both ways.
    let drift = |ms: f32| pos(0.05 * ms / 1000.0, 0.0, 0.0);
    let (filled_drift, _, tally) = run(&drift, true);
    assert_eq!(filled_drift, Some(Outcome::Missed(Missed::Moving)));
    assert!(tally.is_some_and(|t| t.moved >= 3), "the filled votes are judged moved");
    assert_eq!(run(&drift, false).0, Some(Outcome::Missed(Missed::Moving)));
    // Drifting 1 cm/s (1.4 mm over a vote's window, under AGREE_M): still enough to place once filled; unfilled, "try again".
    let slow = |ms: f32| pos(0.01 * ms / 1000.0, 0.0, 0.0);
    assert!(matches!(run(&slow, true).0, Some(Outcome::Put { pictures: 3, .. })));
    assert_eq!(run(&slow, false).0, Some(Outcome::Missed(Missed::NotFound)));
}

#[test]
fn head_history_cannot_vouch_for_a_controller_and_rotation_can_revoke_it() {
    let mut r = Reposition::default();
    let t = Instant::now();
    r.turn(t, Some(identity()), [Some(identity()); 2], Some(0), None, Duration::ZERO);
    let rotated = with_rot(exp([0.0, 0.1, 0.0]), [0.0; 3]);
    for _ in 0..HISTORY_TRUSTED_AFTER {
        assert_eq!(r.history_checked([Some(identity()); 3], [Some(identity()), Some(rotated), None], [Some(rotated); 3], [[None; 3]; 2]), Some(false));
    }
    assert!(r.history[0].trusted());
    assert!(r.missing_moments(t + Duration::from_millis(50), t + Duration::from_millis(50)).is_empty());
    assert!(!r.fill(t + Duration::from_millis(10), [Some(identity()); 2]));
    trust(&mut r);
    // Matches the old translation exactly, but reports today's rotation.
    r.history_checked([Some(identity()); 3], [Some(identity()), Some(rotated), Some(identity())], [Some(rotated); 3], [[None; 3]; 2]);
    assert!(!r.history[1].trusted() && r.history[2].trusted());
    assert!(r.fill(t + Duration::from_millis(10), [Some(identity()); 2]));
    assert!(r.inserts[0].is_empty() && r.inserts[1].len() == 1);
    // A stationary hand cannot prove historical support, but a wrong answer still disproves it.
    r.history_checked([Some(identity()); 3], [Some(identity()), Some(identity()), Some(rotated)], [Some(identity()); 3], [[None; 3]; 2]);
    assert!(r.inserts[1].is_empty() && !r.history[2].trusted());
    trust(&mut r);
    r.forget_history_device(1);
    assert!(r.inserts[1].is_empty() && !r.history[2].trusted());
}

#[test]
fn revoking_history_rejudges_existing_press_and_keeper_votes_against_live_polls() {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let grip = pos(0.0, 0.0, -0.3);
    let hands = [Some(identity()), None];
    let mut r = Reposition::default();
    let mut keeper = Keeper::default();
    trust(&mut r);
    r.press(t, grip, U4, Some(0), true, false);
    for ms in (0..=250).step_by(10).filter(|ms| !(91..140).contains(ms)) {
        for moment in r.missing_moments(at(ms), at(ms)) {
            assert!(r.fill(moment, hands));
        }
        r.turn(at(ms), Some(identity()), hands, Some(0), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
    }
    for ms in [180, 190, 200] {
        let m = Measured { frame_index: Some(ms), frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(grip, identity()) };
        r.measured(&m).unwrap();
        r.kept_measure(&mut keeper, at(250), &m, Some(0)).unwrap();
    }
    let off = pos(0.02, 0.0, -0.3);
    assert!(matches!(r.clone().decide(at(250)), Some(Outcome::Put { .. })));
    assert!(keeper.clone().decide(&r, at(250), &off, U4, Some(0)).is_some());
    let latest = pos(0.03, 0.0, 0.0);
    r.history_checked([None, Some(identity()), None], [None, Some(latest), None], [None, Some(latest), None], [[None; 3]; 2]);
    assert!(r.inserts[0].is_empty());
    assert!(r.decide(at(250)).is_none());
    assert!(keeper.decide(&r, at(250), &off, U4, Some(0)).is_none());
    assert_eq!(r.decide(t + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::NotFound)));
    assert_eq!(r.tally().unwrap().counted, 0);
}

/// Reconstruct both reads from a known path. The earlier unpredicted poll lags its stamp
/// by 7 ms, and the independent history answers at the requested time plus its own shift.
fn checked_wave(path: impl Fn(f32) -> Matrix34, end_ms: u32) -> Reposition {
    let mut r = Reposition::default();
    let mut earned = false;
    for ms in (80..=end_ms).step_by(65) {
        let t = ms as f32;
        let right = |time| [None, None, Some(path(time))];
        let verdict = r.history_checked(right(t - 7.0), right(t), right(t + 65.0 - 7.0), [right(t - 10.0), right(t + 10.0)]);
        assert_ne!(verdict, Some(false), "honest history at {ms} ms: {:?}", r.history_delta[2]);
        assert!(!earned || r.history[2].trusted(), "trust lost at {ms} ms");
        earned |= r.history[2].trusted();
    }
    assert!(earned && !r.history[0].trusted() && !r.history[1].trusted());
    r
}

fn stalled_right_press(mut r: Reposition) {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let grip = pos(0.0, 0.05, -0.4);
    let hands = [None, Some(identity())];
    r.press(t, grip, U4, Some(1), true, false);
    for ms in (0..=600).step_by(10) {
        // The separate headset poll runs while the overlay is stalled.
        r.read_heads.push_back((at(ms), Some(identity())));
        if (41..90).contains(&(ms % 100)) { continue; }
        for moment in r.missing_moments(at(ms), at(ms)) { assert!(r.fill(moment, hands)); }
        r.turn(at(ms), Some(identity()), hands, Some(1), Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
    }
    for ms in [520, 535, 550] {
        let m = Measured { exposure: Some((Eyes::Frame, at(600), at(600))), frame_index: Some(ms),
            frame_time_s: Some(1000.0 + ms as f64 / 1000.0), ..marked_at(grip, identity()) };
        r.measured(&m).unwrap();
    }
    assert!(r.filled() > 0);
    assert!(matches!(r.decide(at(600)), Some(Outcome::Put { held: Some(1), panel, .. }) if apart_m(&panel, &grip) < 0.002));
}

#[test]
fn waving_then_still_with_seven_ms_poll_lag_keeps_placing_through_stalls() {
    // Translation peaks at 1.3 m/s, rotation at 230 degrees/s. Then both stop.
    let pose = |ms: f32| {
        let phase = (0.01 * ms.min(4000.0)).sin();
        with_rot(exp([0.0, 0.4 * phase, 0.0]), [0.13 * phase, 0.0, 0.0])
    };
    stalled_right_press(checked_wave(pose, 5000));
    if let Ok(file) = std::env::var("CAMERA_WAVE_RECORD") { replay_recorded_wave(file); }
}

#[test]
fn shifted_and_latest_only_histories_fail_in_translation_and_in_rotation() {
    for rotation in [false, true] {
        let right = |ms: f32| {
            let pose = if rotation { with_rot(exp([0.0, (0.22 * ms).to_radians(), 0.0]), [0.0; 3]) }
                else { pos(0.0013 * ms, 0.0, 0.0) };
            [None, None, Some(pose)]
        };
        for shift in [-15.0, 15.0, 84.0] {
            let mut r = Reposition::default();
            for ms in [0.0, 84.0, 168.0, 252.0] {
                let t = ms + shift;
                let around = if shift == 84.0 { [right(t); 2] } else { [right(t - 10.0), right(t + 10.0)] };
                for poll_lag in [0.0, 7.0] {
                    assert_eq!(r.history_checked(right(ms - poll_lag), right(t), right(ms + 84.0 - poll_lag), around), Some(false));
                }
            }
            assert!(!r.history[2].trusted());
        }
    }
}

fn replay_recorded_wave(file: String) {
    // Optional real trajectory in the same quantized XYZ + quaternion format as the flight record.
    // The test above exercises the same check without an external recording.
    let rows: Vec<(u64, [i32; 7])> = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let points: Vec<_> = rows.iter().map(|(ns, v)| {
        let [x, y, z, qx, qy, qz, qw] = v.map(|c| c as f32 / 10000.0);
        let len = (qx*qx + qy*qy + qz*qz + qw*qw).sqrt();
        let angle = 2.0 * (qw/len).clamp(-1.0, 1.0).acos();
        let norm = (qx*qx + qy*qy + qz*qz).sqrt();
        let w = if norm > 0.0 { [qx, qy, qz].map(|a| a * angle / norm) } else { [0.0; 3] };
        ((ns - rows[0].0) as f32 * 1e-6, with_rot(exp(w), [x, y, z]))
    }).collect();
    let pose = |ms: f32| {
        let i = points.partition_point(|p| p.0 < ms).clamp(1, points.len() - 1);
        let (a, b) = (points[i-1], points[i]);
        between(&a.1, &b.1, ((ms-a.0)/(b.0-a.0)).clamp(0.0, 1.0))
    };
    let end = points.last().unwrap().0 as u32 - 70;
    println!("{} recorded right-hand polls, {} ms", points.len(), end);
    let trusted = checked_wave(pose, end);
    if let Ok(file) = std::env::var("CAMERA_STALLED_RECORD") { replay_still_pictures(&trusted, file); }
    stalled_right_press(trusted);
}

/// Reuse the turn's optical solutions, frame dates and stalled poll schedule. The input file
/// contains presses whose head and hands were identical at every recorded poll. Model the new
/// independent HMD polls and the trusted historical replies at that stationary pose.
fn replay_still_pictures(trusted: &Reposition, file: String) {
    use serde_json::Value;
    let data: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let matrix = |v: &Value| Matrix34 { m: serde_json::from_value(v.clone()).unwrap() };
    let reference = matrix(&data["reference"]);
    for press in data["presses"].as_array().unwrap() {
        let mut r = trusted.clone();
        let start = Instant::now();
        let head = matrix(&press["head"]);
        let hands = [0, 1].map(|i| Some(matrix(&press["hands"][i])));
        let hand = hands[1].unwrap();
        let mut at = start;
        let mut head_poll = start;
        let mut outcome = None;
        r.press(start, matrix(&press["copy"]), press["unit"].as_f64().unwrap() as f32, Some(1), true, false);
        for event in press["events"].as_array().unwrap() {
            if let Some(turn) = event["turn"].as_array() {
                let elapsed = turn[0].as_u64().unwrap().saturating_sub(press["start_ns"].as_u64().unwrap());
                at = start + Duration::from_nanos(elapsed);
                let ahead = Duration::from_secs_f64(turn[1].as_f64().unwrap());
                while head_poll <= at {
                    r.read_heads.push_back((head_poll, Some(head)));
                    head_poll += Duration::from_millis(8);
                }
                for moment in r.missing_moments(at + ahead, at) { r.fill(moment, hands); }
                r.turn(at, Some(head), hands, Some(1), turn[2].as_f64(), ahead);
            } else {
                let look = &event["look"];
                let m = Measured { exposure: Some((Eyes::Frame, at, at)), frame_index: Some(look[0].as_u64().unwrap() as u32),
                    frame_time_s: look[1].as_f64(), unit: look[3].as_f64().unwrap() as f32, ..marked_at(matrix(&look[2]), matrix(&look[4])) };
                let _ = r.measured(&m);
            }
            outcome = r.decide(at);
            if outcome.is_some() { break; }
        }
        let Some(Outcome::Put { held: Some(1), panel, .. }) = outcome else { panic!("press {}: {outcome:?}", press["number"]) };
        let error = apart_m(&then(&hand, &panel), &reference);
        println!("recorded stalled press {} placed in {:.0} ms, {:.2} mm from still reference", press["number"], (at-start).as_secs_f32()*1000.0, error*1000.0);
        assert!(r.filled() > 0 && error < 0.002 && at - start <= Duration::from_millis(900));
    }
}

#[test]
fn the_drawing_window_can_finish_before_or_after_readback() {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let mut r = Reposition::default();
    r.turn(t, Some(identity()), [None; 2], None, Some(1000.0), Duration::ZERO);
    let mut m = Measured { frame_time_s: Some(1000.100), exposure: Some((Eyes::Frame, at(125), at(215))),
        ..marked_at(identity(), identity()) };
    assert!(r.ready_for_poses(&m, at(215)));
    r.lag.push_back(0.043);
    m.exposure = Some((Eyes::Frame, at(103), at(106)));
    assert!(!r.ready_for_poses(&m, at(130)));
    assert!(r.ready_for_poses(&m, at(154)));
    r.read_heads.push_back((at(125), Some(identity())));
    assert!(!r.ready_for_poses(&m, at(155)), "a predicted pose is ahead of the independent head polls");
    r.read_heads.push_back((at(154), Some(identity())));
    assert!(r.ready_for_poses(&m, at(177)));
    m.frame_time_s = None;
    assert!(!r.ready_for_poses(&m, at(115)));
}

#[test]
fn a_free_hand_can_settle_beside_the_panel_during_a_press() {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let room = pos(0.0, 0.0, -0.3);
    for late_move in [false, true] {
        let mut r = Reposition::default();
        for ms in (0..=500).step_by(10) {
            let moved = ms >= 90 && (!late_move || ms < 470);
            let near = pos(if moved { 0.02 } else { 0.0 }, 0.0, -0.25);
            r.turn(at(ms), Some(identity()), [Some(near), Some(pos(1.0, 0.0, 0.0))], None, None, Duration::ZERO);
        }
        let samples: Vec<_> = [200, 400, 420, 440].map(|ms| Sample {
            panel: room, room, unit: U4, at: at(ms), moments: (at(ms-130), at(ms+10)), method: Method::Marks, stereo: true,
            hand: None, hands: [None; 2], odd: true, way_up: "", frame_index: Some(ms as u32),
        }).into();
        assert_eq!(r.settled_room(&samples, at(490)).is_some(), !late_move);
    }
}

#[test]
fn keeper_validates_ten_fresh_pictures_per_second_without_moving_an_aligned_panel() {
    let t = Instant::now();
    let mut rp = Reposition::default();
    let mut keeper = Keeper::default();
    let grip = pos(0.0, 0.0, -0.10);
    let mut cost = Duration::ZERO;
    let mut checks = 0;
    for ms in (0..=10_200).step_by(10) {
        let at = t + Duration::from_millis(ms);
        let clock = 1000.0 + ms as f64 / 1000.0;
        rp.turn(at, Some(identity()), [Some(identity()), None], Some(0), Some(clock), Duration::ZERO);
        if ms < 300 || ms % 100 != 0 { continue; }
        let m = Measured { frame_index: Some(ms as u32), frame_time_s: Some(clock - 0.025), unit: U4, ..marked_at(grip, identity()) };
        let began = Instant::now();
        rp.kept_measure(&mut keeper, at, &m, Some(0)).unwrap();
        let put = keeper.decide(&rp, at, &grip, U4, Some(0));
        cost += began.elapsed();
        assert!(put.is_none());
        checks += 1;
        if checks == 1 {
            let hands = [Some(pos(0.20, 0.0, 0.0)), None];
            let (aim, _) = keeper.marks_aim(at + KEEP_EVERY, Some(0), hands).expect("one marked stereo frame guides the next crop");
            assert!(apart_m(&aim, &then(&hands[0].unwrap(), &grip)) < 0.0001);
            assert!(keeper.confirmed.is_none());
            assert!(keeper.marks_aim(at, None, hands).is_none());
            assert!(keeper.marks_aim(at, Some(0), [None; 2]).is_none());
            assert!(keeper.marks_aim(at + KEEP_EVERY * 4, Some(0), hands).is_none());
        }
        if checks >= KEEP_AGREEING { assert_eq!(keeper.confirmed, Some((at, Method::Marks))); }
    }
    assert_eq!(checks, 100);
    println!("100 fresh pictures over ten simulated seconds, {:.3} ms/s in overlay validation", cost.as_secs_f64() * 100.0);
}

#[test]
fn aligned_grab_parks_both_readers_and_wakes_on_a_pass_release_or_drift() {
    let now = Instant::now();
    let mut reader = GrabReader::default();
    let view = GrabView { held: Some(0), copy: identity(), unit: U4, head: identity(), hands: [Some(identity()), None] };
    assert!(reader.looking(now, view));
    reader.aligned(view);
    let began = Instant::now();
    let busy_turns = (1..=21600).filter(|turn|
        reader.looking(now + Duration::from_secs_f64(*turn as f64 / 72.0), view)
    ).count();
    let elapsed = began.elapsed();
    assert_eq!(busy_turns, 0, "five minutes at 72 Hz without another optical read or independent head poll");
    println!("confirmed idle grab: {busy_turns} optical requests over 300 s, scheduling {:.4} ms/s", elapsed.as_secs_f64() * 1000.0 / 300.0);
    let later = now + Duration::from_secs(301);
    let changed = GrabView { copy: pos(0.03, 0.0, 0.0), ..view };
    assert!(reader.looking(later, changed));
    reader.aligned(changed);
    let pass = GrabView { held: Some(1), hands: [None, Some(identity())], ..changed };
    assert!(reader.looking(later, pass));
    reader.aligned(pass);
    let released = GrabView { held: None, ..pass };
    assert!(reader.looking(later, released));
    assert!(reader.looking(later + Duration::from_millis(1500), released));
    reader.aligned(released);
    let drifted = GrabView { copy: pos(0.06, 0.0, 0.0), ..released };
    assert!(reader.looking(later + Duration::from_millis(1780), drifted));
}

#[test]
fn an_obstructed_still_grab_retries_after_the_free_hand_moves() {
    let now = Instant::now();
    let mut reader = GrabReader::default();
    let view = GrabView { held: Some(0), copy: identity(), unit: U4, head: identity(), hands: [Some(identity()); 2] };
    assert!(reader.looking(now, view));
    assert!(!reader.looking(now + GRAB_SEARCH_FOR, view));
    let uncovered = GrabView { hands: [Some(identity()), Some(pos(0.04, 0.0, 0.0))], ..view };
    assert!(reader.looking(now + GRAB_SEARCH_FOR * 2, uncovered));
    assert!(!reader.looking(now + GRAB_SEARCH_FOR * 3, uncovered));
    assert!(reader.looking(now + GRAB_SEARCH_FOR * 3 + GRAB_RETRY, uncovered));
}

#[test]
fn thirty_ms_stall_every_five_turns_uses_verified_head_history_and_detects_a_returning_head() {
    let epoch = Instant::now();
    for (trusted, excursion, expected) in [(false, false, Err(HEAD_UNCOVERED)), (true, false, Ok(())), (true, true, Err(HEAD_MOVED))] {
        let mut r = Reposition::default();
        r.history[0].agreed = if trusted { HISTORY_TRUSTED_AFTER } else { 0 };
        let mut elapsed = Duration::ZERO;
        let mut excursion_at = None;
        for i in 0..15 {
            elapsed += Duration::from_millis(if i % 5 == 4 { 11 + 30 } else { 11 });
            let now = epoch + elapsed;
            r.turn(now, Some(identity()), [None; 2], None, None, Duration::ZERO);
            if i == 9 { excursion_at = Some(now - Duration::from_millis(21)); }
            r.cover_head_gaps(now, |at| {
                assert!(trusted && at <= now && now.duration_since(at) <= HISTORY_REACH);
                Some(if excursion && excursion_at.is_some_and(|t| at.max(t).duration_since(at.min(t)) <= Duration::from_millis(4)) {
                    pos(0.030, 0.0, 0.0)
                } else { identity() })
            });
        }
        let date = epoch + elapsed - Duration::from_millis(15);
        let m = Measured { exposure: Some((Eyes::Frame, date, date)), ..marked_at(identity(), identity()) };
        assert_eq!(r.check_eye_window(&m, Some(date)), expected);
    }
}

/// Batch 1220: on a real headset (e.g. Quest Pro over Virtual Desktop at 36 FPS), VRChat's actual drawing lag
/// differs from the sandbox's fixed `DRAWN_MID_S` (88 ms), and the first post-grab stereo looks arrive while
/// `drawn - 88 ms` still falls just before the grab transition. `marks_ride_hand` must still confirm a genuine
/// carry within the verification window while rejecting a stationary false grip.
#[test]
fn marks_ride_hand_confirms_real_headset_carry_with_different_drawing_lag() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let grip = pos(0.0, 0.05, -0.15);
    let hand_at = |ms: u64| {
        // Stationary until grab at 200 ms, then smoothly carried 16 cm over 320 ms (0.5 m/s) with a 25 deg yaw turn.
        let s = (ms.saturating_sub(200) as f32 / 320.0).clamp(0.0, 1.0);
        with_rot(exp([0.0, (25.0 * s).to_radians(), 0.0]), [0.16 * s, 0.05 * s, 0.0])
    };
    let anchor = then(&hand_at(0), &grip);
    let mut rp = Reposition::default();
    let mut keeper = Keeper::default();
    let true_lag_ms: u64 = 30; // 58 ms away from sandbox DRAWN_MID_S (88 ms)
    let mut confirmed_at = None;
    for ms in (0..=520u64).step_by(10) {
        let held = (ms >= 200).then_some(0);
        rp.pending_anchor = held.map(|_| anchor);
        let interrupted = rp.turn(at(ms), Some(identity()), [Some(hand_at(ms)), Some(pos(0.4, 0.0, 0.0))], held, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        if interrupted { keeper.clear(); }
        if ms >= 240 && ms % 40 == 0 {
            let drawn_ms = ms - true_lag_ms;
            let seen = then(&hand_at(drawn_ms), &grip);
            let m = Measured {
                frame_index: Some(ms as u32),
                frame_time_s: Some(1000.0 + ms as f64 / 1000.0),
                generation: rp.generation(),
                ..marked_at(seen, identity())
            };
            if rp.kept_measure(&mut keeper, at(ms), &m, held).is_ok() && keeper.marks_ride_hand(&rp, 0) {
                confirmed_at = Some(ms - 200);
                break;
            }
        }
    }
    assert!(confirmed_at.is_some_and(|ms| ms <= 300), "expected headset carry to confirm optically within 300 ms, got {confirmed_at:?}");

    // Negative check: a stationary panel while the gripping hand moves 16 cm (false grip / wrist menu)
    // must NEVER confirm transport.
    let mut rp_false = Reposition::default();
    let mut keeper_false = Keeper::default();
    for ms in (0..=520u64).step_by(10) {
        let held = (ms >= 200).then_some(0);
        rp_false.pending_anchor = held.map(|_| anchor);
        let interrupted = rp_false.turn(at(ms), Some(identity()), [Some(hand_at(ms)), Some(pos(0.4, 0.0, 0.0))], held, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        if interrupted { keeper_false.clear_for_holder(); }
        if ms >= 240 && ms % 40 == 0 {
            let m = Measured {
                frame_index: Some(ms as u32),
                frame_time_s: Some(1000.0 + ms as f64 / 1000.0),
                generation: rp_false.generation(),
                ..marked_at(anchor, identity())
            };
            if rp_false.kept_measure(&mut keeper_false, at(ms), &m, held).is_ok() {
                assert!(!keeper_false.marks_ride_hand(&rp_false, 0), "stationary false grip must never confirm at {ms} ms");
            }
        }
    }
}

/// Batch 1220: after dropping the camera (`2026-12-16 15-42-13 After The Rain.mp4`, 14:42:19-14:42:22Z),
/// 47 consecutive stationary stereo mark measures were rejected because a resting hand sat within `NEAR_HAND_M`
/// (35 cm) with normal human sway (~8 mm / 2 deg) AND Quest Pro / Virtual Desktop `prediction` jitter (14..38 ms)
/// created >25 ms gaps in `kept` while pose history was untrusted, emptying `possible_grips` and failing `settled_room`.
/// The keeper must reposition the dropped camera cleanly while still refusing a hand that suddenly sets off.
#[test]
fn keeper_repositions_dropped_camera_beside_a_gently_swaying_resting_hand() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let panel = pos(-0.014, 0.210, -0.546);
    let stale_tools = pos(-0.045, 0.319, -0.640); // 145 mm away, as in the video
    let mut rp = Reposition::default();
    let mut keeper = Keeper::default();
    let mut put = None;
    for ms in (0..=1200u64).step_by(11) {
        // Resting left hand 20 cm beside the dropped camera, swaying +/-4 mm and +/-1.1 deg (in the 4..9 mm / 1..2.5 deg dead zone),
        // with Virtual Desktop prediction fluctuating 14..38 ms (which creates >25 ms timestamp gaps in `kept`).
        let phase = (ms as f32 / 1000.0) * std::f32::consts::TAU * 1.2;
        let sway_hand = with_rot(
            exp([0.0, (1.1 * phase.sin()).to_radians(), 0.0]),
            [-0.014 - 0.004 * phase.sin(), 0.05, -0.45],
        );
        let ahead = Duration::from_millis(if (ms / 44) % 2 == 0 { 14 } else { 38 });
        rp.turn(at(ms), Some(identity()), [Some(sway_hand), Some(pos(0.5, 0.0, 0.0))], None, Some(1000.0 + ms as f64 / 1000.0), ahead);
        if ms >= 200 && ms % 44 == 0 {
            let m = Measured {
                frame_index: Some(ms as u32),
                frame_time_s: Some(1000.0 + (ms - 10) as f64 / 1000.0),
                generation: rp.generation(),
                ..marked_at(panel, identity())
            };
            rp.kept_measure(&mut keeper, at(ms), &m, None).unwrap();
            put = put.or_else(|| keeper.decide(&rp, at(ms), &stale_tools, U4, None));
        }
    }
    assert!(
        put.is_some_and(|(p, ..)| apart_m(&p, &panel) < 0.002),
        "expected keeper to reposition dropped camera beside swaying resting hand with prediction jitter, got {put:?}"
    );
}

/// Batch 1222 (02:35-03:11 AM Quest Pro headset logs, Grab 1 at 02:00:20Z and Grab 7 at 02:08:06Z):
/// Turning the head at ~11.6 deg/s during a grab caused `check_eye_window` to reject frames with
/// `HEAD_MOVED` ("the head moved over the picture's drawing window") before `marks_ride_hand` could
/// see them, and slow 28 mm carries spanning >12 looks evicted the grab-start sample from `.take(12)`.
/// `marks_ride_hand` must confirm this carry despite natural head turning and >12 looks while STILL
/// rejecting a stationary false grip under the same head turn.
#[test]
fn marks_ride_hand_confirms_during_head_turn_and_slow_28mm_carry() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let grip = pos(0.0, 0.05, -0.15);
    let head_at = |ms: u64| with_rot(exp([0.0, (11.6 * ms as f32 / 1000.0).to_radians(), 0.0]), [0.0; 3]);
    let hand_at = |ms: u64| {
        // Grab at 200 ms; slowly move 28 mm over 720 ms (~18 looks at 40 ms cadence, > 12 looks).
        let s = (ms.saturating_sub(200) as f32 / 720.0).clamp(0.0, 1.0);
        pos(0.0825 - 0.0089 * s, 0.2151 - 0.0019 * s, 0.8734 + 0.0263 * s)
    };
    let anchor = then(&hand_at(0), &grip);
    let mut rp = Reposition::default();
    let mut keeper = Keeper::default();
    let mut confirmed = false;
    for ms in (0..=920u64).step_by(10) {
        let held = (ms >= 200).then_some(0);
        rp.pending_anchor = held.map(|_| anchor);
        let head = head_at(ms);
        let interrupted = rp.turn(at(ms), Some(head), [Some(hand_at(ms)), Some(pos(0.5, 0.0, 0.0))], held, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        if interrupted { keeper.clear_for_holder(); }
        if ms >= 220 && ms % 40 == 0 {
            let drawn_ms = ms.saturating_sub(40);
            let seen = then(&hand_at(drawn_ms), &grip);
            let m = Measured {
                frame_index: Some(ms as u32),
                frame_time_s: Some(1000.0 + ms as f64 / 1000.0),
                exposure: Some((Eyes::Frame, at(ms), at(ms))),
                generation: rp.generation(),
                ..marked_at(seen, head)
            };
            let _ = rp.kept_measure(&mut keeper, at(ms), &m, held);
            if keeper.marks_ride_hand(&rp, 0) {
                confirmed = true;
                break;
            }
        }
    }
    assert!(confirmed, "expected slow 28 mm carry during 11.6 deg/s head turn to confirm optically");

    // Negative check: stationary camera under the same 11.6 deg/s head turn while hand moves 15 cm.
    let mut rp_false = Reposition::default();
    let mut keeper_false = Keeper::default();
    for ms in (0..=920u64).step_by(10) {
        let held = (ms >= 200).then_some(0);
        rp_false.pending_anchor = held.map(|_| anchor);
        let head = head_at(ms);
        let s = (ms.saturating_sub(200) as f32 / 720.0).clamp(0.0, 1.0);
        let false_hand = pos(0.0825 + 0.15 * s, 0.2151, 0.8734);
        let interrupted = rp_false.turn(at(ms), Some(head), [Some(false_hand), Some(pos(0.5, 0.0, 0.0))], held, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        if interrupted { keeper_false.clear_for_holder(); }
        if ms >= 220 && ms % 40 == 0 {
            let m = Measured {
                frame_index: Some(ms as u32),
                frame_time_s: Some(1000.0 + ms as f64 / 1000.0),
                exposure: Some((Eyes::Frame, at(ms), at(ms))),
                generation: rp_false.generation(),
                ..marked_at(anchor, head)
            };
            let _ = rp_false.kept_measure(&mut keeper_false, at(ms), &m, held);
            assert!(!keeper_false.marks_ride_hand(&rp_false, 0), "stationary false grip under head turn must never confirm at {ms} ms");
        }
    }
}

/// Batch 1222 (02:35-03:11 AM Quest Pro headset logs, Grab 2 at 02:00:21Z):
/// Pre-grab camera was seen optically at [0.1439, 0.2347, 0.6986]; during the fast 68 mm swing all
/// mid-swing frames failed (`pixel uncertainty`); once at the destination only two clear frames arrived
/// 4 mm apart ([0.1290, 0.2524, 0.7622] and [0.1300, 0.2551, 0.7655]). `marks_ride_hand` must confirm
/// transport from the pre-grab optical pose on the second corroborating frame while rejecting both a
/// single outlier frame and a stationary camera whose tools had drifted 50 mm before a false grip.
#[test]
fn marks_ride_hand_confirms_carry_after_blurry_swing_using_pre_grab_mark() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let grip = pos(0.0, 0.05, -0.15);
    let hand_at = |ms: u64| {
        // Stationary until grab at 200 ms, fast 68 mm swing 200..650 ms, then gentle 4 mm settle 650..800 ms.
        let s = (ms.saturating_sub(200) as f32 / 450.0).clamp(0.0, 1.0);
        let tail = (ms.saturating_sub(650) as f32 / 150.0).clamp(0.0, 1.0);
        pos(
            0.1439 - 0.0149 * s + 0.0010 * tail,
            0.1847 + 0.0177 * s + 0.0027 * tail,
            0.8486 + 0.0636 * s + 0.0033 * tail,
        )
    };
    let anchor = then(&hand_at(0), &grip);
    let mut rp = Reposition::default();
    let mut keeper = Keeper::default();
    let mut confirmed_at = None;
    for ms in (0..=820u64).step_by(10) {
        let held = (ms >= 200).then_some(0);
        rp.pending_anchor = held.map(|_| anchor);
        let interrupted = rp.turn(at(ms), Some(identity()), [Some(hand_at(ms)), Some(pos(0.6, 0.0, 0.0))], held, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        if interrupted { keeper.clear_for_holder(); }
        // One clear optical sighting before the grab (look 60), then blurry/missed frames during 200..690 ms,
        // then two settled destination sightings 4 mm apart (look 75 at 700 ms, look 80 at 780 ms).
        if matches!(ms, 150 | 700 | 780) {
            let drawn_ms = ms.saturating_sub(30);
            let seen = then(&hand_at(drawn_ms), &grip);
            let m = Measured {
                frame_index: Some(ms as u32),
                frame_time_s: Some(1000.0 + ms as f64 / 1000.0),
                exposure: Some((Eyes::Frame, at(ms), at(ms))),
                generation: rp.generation(),
                ..marked_at(seen, identity())
            };
            let _ = rp.kept_measure(&mut keeper, at(ms), &m, held);
            if ms == 700 {
                assert!(!keeper.marks_ride_hand(&rp, 0), "a single post-grab frame alone must not confirm without corroboration");
            }
            if ms == 780 && keeper.marks_ride_hand(&rp, 0) {
                confirmed_at = Some(ms);
            }
        }
    }
    assert_eq!(confirmed_at, Some(780), "expected Grab 2 blurry-swing carry to confirm on second settled destination frame");

    // Negative check: pre-existing 50 mm tool drift + stationary camera during a false grip must NEVER confirm.
    let drifted_tools = then(&anchor, &pos(0.05, 0.0, 0.0));
    let mut rp_false = Reposition::default();
    let mut keeper_false = Keeper::default();
    for ms in (0..=820u64).step_by(10) {
        let held = (ms >= 200).then_some(0);
        rp_false.pending_anchor = held.map(|_| drifted_tools);
        let interrupted = rp_false.turn(at(ms), Some(identity()), [Some(hand_at(ms)), Some(pos(0.6, 0.0, 0.0))], held, Some(1000.0 + ms as f64 / 1000.0), Duration::ZERO);
        if interrupted { keeper_false.clear_for_holder(); }
        if matches!(ms, 150 | 700 | 780) {
            let m = Measured {
                frame_index: Some(ms as u32),
                frame_time_s: Some(1000.0 + ms as f64 / 1000.0),
                exposure: Some((Eyes::Frame, at(ms), at(ms))),
                generation: rp_false.generation(),
                ..marked_at(anchor, identity())
            };
            let _ = rp_false.kept_measure(&mut keeper_false, at(ms), &m, held);
            assert!(!keeper_false.marks_ride_hand(&rp_false, 0), "stationary camera with drifted tools must never confirm at {ms} ms");
        }
    }
}
