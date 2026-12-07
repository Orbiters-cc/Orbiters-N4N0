//! 2026-12-07 (turn13's press 15): the overlay's own turns stall (at 72 Hz one frame missed is 27.8 ms, over `POSES_DENSE`), every vote
//! whose window holds the stall is unknown, and the press used to end "hold still" on a drifting hand no vote could judge. SteamVR's pose
//! history fills the stalled moments, once it is seen to answer for the past.

use super::*;

/// History seen answering for the past on a moving device, as the overlay's check finds it: three agreeing checks.
fn trust(r: &mut Reposition) {
    for _ in 0..HISTORY_TRUSTED_AFTER {
        assert_eq!(r.history_checked([Some(identity()); 3], [Some(pos(0.0005, 0.0, 0.0)); 3], [Some(pos(0.03, 0.0, 0.0)); 3]), Some(true));
    }
}

#[test]
fn history_is_trusted_only_once_seen_answering_for_the_past() {
    let mut r = Reposition::default();
    // Nothing moved: nothing to judge by.
    assert_eq!(r.history_checked([Some(identity()), None, None], [Some(identity()), None, None], [Some(pos(0.001, 0.0, 0.0)), None, None]), None);
    // A runtime that answers the past with the present (the header promises now and the future only): never trusted.
    for _ in 0..10 {
        assert_eq!(r.history_checked([Some(pos(0.0, 0.0, 0.0)), None, None], [Some(pos(0.03, 0.0, 0.0)), None, None], [Some(pos(0.03, 0.0, 0.0)), None, None]), Some(false));
    }
    assert!(r.history.iter().all(|d| !d.trusted()));
    // Two agreeing, one not: the run starts again.
    trust(&mut r);
    assert!(r.history.iter().all(HistoryTrust::trusted));
    assert_eq!(r.history_checked([None, Some(pos(0.0, 0.0, 0.0)), None], [None, Some(pos(0.02, 0.0, 0.0)), None], [None, Some(pos(0.03, 0.0, 0.0)), None]), Some(false));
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
        assert_eq!(r.history_checked([Some(identity()); 3], [Some(identity()), Some(rotated), None], [Some(rotated); 3]), Some(false));
    }
    assert!(r.history[0].trusted());
    assert!(r.missing_moments(t + Duration::from_millis(50), t + Duration::from_millis(50)).is_empty());
    assert!(!r.fill(t + Duration::from_millis(10), [Some(identity()); 2]));
    trust(&mut r);
    // Matches the old translation exactly, but reports today's rotation.
    r.history_checked([Some(identity()); 3], [Some(identity()), Some(rotated), Some(identity())], [Some(rotated); 3]);
    assert!(!r.history[1].trusted() && r.history[2].trusted());
    assert!(r.fill(t + Duration::from_millis(10), [Some(identity()); 2]));
    assert!(r.inserts[0].is_empty() && r.inserts[1].len() == 1);
    // A stationary hand cannot prove historical support, but a wrong answer still disproves it.
    r.history_checked([Some(identity()); 3], [Some(identity()), Some(identity()), Some(rotated)], [Some(identity()); 3]);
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
    r.history_checked([None, Some(identity()), None], [None, Some(latest), None], [None, Some(latest), None]);
    assert!(r.inserts[0].is_empty());
    assert!(r.decide(at(250)).is_none());
    assert!(keeper.decide(&r, at(250), &off, U4, Some(0)).is_none());
    assert_eq!(r.decide(t + MEASURE_AT_MOST), Some(Outcome::Missed(Missed::NotFound)));
    assert_eq!(r.tally().unwrap().counted, 0);
}
