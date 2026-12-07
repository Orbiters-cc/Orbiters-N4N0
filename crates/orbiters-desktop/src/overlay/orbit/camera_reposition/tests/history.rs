//! 2026-12-07 (turn13's press 15): the overlay's own turns stall (at 72 Hz one frame missed is 27.8 ms, over `POSES_DENSE`), every vote
//! whose window holds the stall is unknown, and the press used to end "hold still" on a drifting hand no vote could judge. SteamVR's pose
//! history fills the stalled moments, once it is seen to answer for the past.

use super::*;

/// History seen answering for the past on a moving device, as the overlay's check finds it: three agreeing checks.
fn trust(r: &mut Reposition) {
    for _ in 0..HISTORY_TRUSTED_AFTER {
        assert_eq!(r.history_checked([Some(pos(0.0, 0.0, 0.0)), None, None], [Some(pos(0.0005, 0.0, 0.0)), None, None], [Some(pos(0.03, 0.0, 0.0)), None, None]), Some(true));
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
    assert!(!r.history.trusted());
    // Two agreeing, one not: the run starts again.
    trust(&mut r);
    assert!(r.history.trusted());
    assert_eq!(r.history_checked([None, Some(pos(0.0, 0.0, 0.0)), None], [None, Some(pos(0.02, 0.0, 0.0)), None], [None, Some(pos(0.03, 0.0, 0.0)), None]), Some(false));
    assert!(!r.history.trusted());
    assert_eq!(r.history_record(), (0, 11));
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
    assert!(r.fill(ms(10), Some(identity()), [Some(identity()), None]));
    assert!(!r.fill(ms(10), Some(identity()), [Some(identity()), None]));
    assert!(!r.fill(ms(20), Some(identity()), [None, Some(identity())]));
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
                    r.fill(at, Some(identity()), [Some(hand(back)), None]);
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
