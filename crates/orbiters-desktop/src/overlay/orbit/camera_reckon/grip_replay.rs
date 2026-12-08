use super::*;
use crate::flight::unpose;
use std::time::{Duration, Instant};

// Rel3 N-other-panel, flight 001796710009931-overlay.jsonl, positions in tenths of a mm.
// Every distinct left-hand position and grip through release. The other hand stayed still.
const WRIST: &[(u64, [i32; 3], bool)] = &[
    (0, [-2500, 12000, -3500], false),
    (33190, [-2500, 12000, -3500], true),
    (69323, [-2495, 12014, -3503], true),
    (92822, [-2488, 12031, -3507], true),
    (104432, [-2479, 12054, -3512], true),
    (126528, [-2468, 12083, -3519], true),
    (138056, [-2455, 12116, -3526], true),
    (161479, [-2422, 12202, -3545], true),
    (185901, [-2403, 12248, -3555], true),
    (197090, [-2383, 12302, -3567], true),
    (219977, [-2360, 12359, -3580], true),
    (230980, [-2338, 12416, -3592], true),
    (254292, [-2290, 12540, -3620], true),
    (276326, [-2264, 12608, -3635], true),
    (289980, [-2237, 12677, -3650], true),
    (311033, [-2211, 12743, -3665], true),
    (322444, [-2183, 12815, -3681], true),
    (345178, [-2155, 12887, -3697], true),
    (356051, [-2129, 12954, -3712], true),
    (378733, [-2075, 13092, -3743], true),
    (401793, [-2048, 13162, -3758], true),
    (412278, [-2021, 13230, -3773], true),
    (434578, [-1997, 13293, -3787], true),
    (445862, [-1972, 13357, -3802], true),
    (468653, [-1948, 13419, -3815], true),
    (480102, [-1927, 13474, -3827], true),
    (502676, [-1887, 13577, -3850], true),
    (513662, [-1868, 13624, -3861], true),
    (536875, [-1852, 13667, -3870], true),
    (548292, [-1838, 13702, -3878], true),
    (570871, [-1826, 13734, -3885], true),
    (582040, [-1815, 13760, -3891], true),
    (604670, [-1808, 13779, -3895], true),
    (615939, [-1803, 13793, -3898], true),
    (629025, [-1800, 13799, -3900], true),
    (638268, [-1800, 13800, -3900], true),
    (1473787, [-1800, 13800, -3900], false),
];

fn origin() -> Matrix34 {
    unpose(&[800, 13600, -3583, -4993, -241, -140, 8660]).unwrap()
}

fn hand(xyz: [i32; 3]) -> Matrix34 {
    let [x, y, z] = xyz;
    unpose(&[x, y, z, 0, 0, 0, 10000]).unwrap()
}

#[test]
fn wrist_grip_stays_put_when_owned_and_rolls_back_when_unrecognised() {
    let start = Instant::now();
    for occupied in [false, true] {
        let mut live = Reckon::lying_at(origin());
        live.shift([0.0; 3], Some(0.00068767 * PANEL_SIZE[0]));
        let mut before = live;
        let mut candidates = 0;
        for &(us, xyz, down) in WRIST {
            let at = start + Duration::from_micros(us);
            let hands = [Some(hand(xyz)), unpose(&[3200, 10000, -1200, -2162, 426, 94, 9754])];
            let grip = [down, false];
            before.step_at(at, hands, grip, [false; 2]);
            let (shown, edge) = live.camera_step(at, hands, grip, [false; 2], None, [occupied, false]);
            candidates += usize::from(edge.taken.is_some());
            let shown = shown.unwrap();
            if occupied || us >= 604670 {
                assert_eq!(shown.m, origin().m, "at {us} microseconds");
            } else if (200000..400000).contains(&us) {
                assert!(super::super::camera_reposition::apart_m(&shown, &origin()) > 0.02);
            }
            assert_eq!(live.where_now(hands).unwrap().m, shown.m);
        }
        let old = before.lying().unwrap();
        assert!((super::super::camera_reposition::apart_m(&old, &origin()) - 0.1972).abs() < 0.001);
        assert_eq!(live.held_hand(), None);
        assert_eq!(candidates, usize::from(!occupied));
    }
}

#[test]
fn a_stationary_measure_keeps_a_rollback_anchor_until_transport_is_confirmed() {
    let now = Instant::now();
    let mut live = Reckon::lying_at(origin());
    let hands = [Some(hand(WRIST[0].1)), None];
    let grip = [true, false];
    assert_eq!(live.camera_step(now, hands, grip, [false; 2], None, [false; 2]).1.taken, Some(0));
    let measured = then(&origin(), &moved_by([0.03, 0.0, 0.0]));
    live.put_marks(Some(0), measured, hands, None);
    let next = [Some(hand([-1800, 13800, -3900])), None];
    let tentative = live.camera_step(now, next, grip, [false; 2], None, [false; 2]).0.unwrap();
    assert!(super::super::camera_reposition::apart_m(&tentative, &measured) > 0.19);
    assert_eq!(live.pending_anchor().unwrap().m, measured.m);
    assert!(live.search_aim(next).is_some());
    let carried = live.search_aim(next).unwrap();
    live.put_marks(Some(0), carried, next, Some(0));
    assert!(live.pending_anchor().is_none());
    let after = live.camera_step(now, hands, grip, [false; 2], None, [false; 2]).0.unwrap();
    assert!(super::super::camera_reposition::apart_m(&measured, &after) < 0.0001);
    // An already confirmed controller that another panel takes loses transport
    // at its last published position, even if it moved on this same poll.
    let lost = live.camera_step(now, next, grip, [false; 2], None, [true, false]).0.unwrap();
    assert_eq!(lost.m, after.m);
    assert_eq!(live.held_hand(), None);
}

#[test]
fn blocked_grip_stays_consumed_and_a_second_grip_cannot_steal_transport() {
    let now = Instant::now();
    let mut live = Reckon::lying_at(origin());
    let hands = [Some(origin()); 2];
    let step = |r: &mut Reckon, grips, occupied| r.camera_step(now, hands, grips, [false; 2], None, occupied).1;
    assert_eq!(step(&mut live, [true; 2], [true; 2]).taken, None);
    assert_eq!(step(&mut live, [true; 2], [false; 2]).taken, None);
    live.put_marks(Some(1), origin(), hands, Some(1));
    assert_eq!(live.held_hand(), None, "a later optical batch cannot rebind a menu-owned grip");
    step(&mut live, [false; 2], [false; 2]);
    assert_eq!(step(&mut live, [true; 2], [false; 2]).taken, Some(1));
    assert_eq!(live.pending_anchor().unwrap().m, origin().m);
    live.put_marks(Some(1), origin(), hands, None);
    let moved = [Some(hand([9000, 14000, -4000])); 2];
    assert_eq!(live.camera_step(now, moved, [true; 2], [false; 2], None, [false; 2]).0.unwrap().m, origin().m);
    // Taking a different panel while this grip awaits proof cancels its search.
    live.camera_step(now, moved, [true; 2], [false; 2], None, [false, true]);
    assert_eq!(live.held_hand(), None);
    live.camera_step(now, moved, [false; 2], [false; 2], None, [false; 2]);
    assert_eq!(live.camera_step(now, moved, [true; 2], [false; 2], None, [false; 2]).1.taken, None);
}

#[test]
fn quick_release_does_not_commit_an_unverified_carry() {
    let now = Instant::now();
    let mut live = Reckon::lying_at(origin());
    let hands = [Some(hand(WRIST[0].1)), None];
    let moved = [Some(hand([-1800, 13800, -3900])), None];
    live.camera_step(now, hands, [true, false], [false; 2], None, [false; 2]);
    live.camera_step(now + Duration::from_millis(10), moved, [true, false], [false; 2], None, [false; 2]);
    live.camera_step(now + Duration::from_millis(20), moved, [false; 2], [false; 2], None, [false; 2]);
    let restored = live.camera_step(now + Duration::from_secs(1), moved, [false; 2], [false; 2], None, [false; 2]).0.unwrap();
    assert_eq!(restored.m, origin().m);
    assert!(live.rollback_from.is_some());
}

#[test]
fn two_matching_camera_displacements_confirm_a_tentative_carry() {
    let now = Instant::now();
    let mut live = Reckon::lying_at(origin());
    let mut hands = [Some(hand(WRIST[0].1)), None];
    for (i, dz) in [0, 150, 320, 800].into_iter().enumerate() {
        let mut xyz = WRIST[0].1;
        xyz[2] += dz;
        hands[0] = Some(hand(xyz));
        let p = live.camera_step(now + Duration::from_millis(i as u64 * 40), hands, [true, false], [false; 2], None, [false; 2]).0.unwrap();
        live.camera_motion(now + Duration::from_millis(i as u64 * 40), [1. + dz as f32 * 0.0001, 2., 3., 0., 0., 0.], p, 1.0);
        assert_eq!(live.pending_anchor().is_some(), i < 2);
    }
    let p = live.camera_step(now + Duration::from_secs(1), hands, [true, false], [false; 2], None, [false; 2]).0.unwrap();
    assert!(super::super::camera_reposition::apart_m(&p, &origin()) > 0.079);
}

#[test]
#[ignore = "takes a reference trace from the nightly.14 grip model and recorded room flights"]
fn default_carry_matches_nightly_on_recorded_flights() {
    use std::{collections::BTreeMap, io::BufRead};
    let file = std::fs::File::open(std::env::var("REPOSITION_CARRY_REFERENCE").unwrap()).unwrap();
    let mut since = Instant::now();
    let mut live = Reckon::default();
    let mut group = String::new();
    let mut totals = BTreeMap::<String, [usize; 3]>::new();
    for line in std::io::BufReader::new(file).lines() {
        let line = line.unwrap();
        let fields: Vec<_> = line.split_whitespace().collect();
        let pose = |i: usize| unpose(&fields[i].split(',').filter_map(|s| s.parse().ok()).collect::<Vec<_>>());
        if fields[0] == "begin" {
            group = fields[1].to_owned();
            live = Reckon { scale: fields[2].parse().unwrap(), ..Reckon::lying_at(pose(3).unwrap()) };
            totals.entry(group.clone()).or_default()[0] += 1;
            since = Instant::now();
            continue;
        }
        let now = since + Duration::from_nanos(fields[1].parse().unwrap());
        let hands = [pose(4), pose(5)];
        let grips = [fields[2] == "1", fields[3] == "1"];
        let (shown, edge) = live.step_viewed_at(now, hands, grips, [false; 2], None);
        let counts = totals.get_mut(&group).unwrap();
        counts[1] += 1;
        counts[2] += usize::from(edge.taken.is_some());
        assert_eq!(live.held_hand().unwrap_or(2), fields[6].parse::<usize>().unwrap());
        assert_eq!(edge.taken.unwrap_or(2), fields[7].parse::<usize>().unwrap());
        for (v, want) in shown.unwrap().m.iter().flatten().zip(&fields[8..]) {
            assert_eq!(v.to_bits(), want.parse::<u32>().unwrap(), "{group} at {}", fields[1]);
        }
    }
    assert_eq!(totals.len(), 2);
    for (group, [seq, polls, takes]) in totals {
        assert!(seq > 0 && polls > seq && takes > 0);
        println!("{group}: {seq} grip sequences, {polls} frames, {takes} takes; all holders and transform bits identical");
    }
}

#[test]
#[ignore = "takes the room's recorded rel4 grips and received OSC packets"]
fn tentative_carry_replays_the_rel4_camera_packets() {
    use serde_json::Value;
    let input = std::fs::read(std::env::var("REPOSITION_CARRY_PACKETS").unwrap()).unwrap();
    let runs: Vec<Value> = serde_json::from_slice(&input).unwrap();
    let pose = |v: &Value| v.as_array().and_then(|a| unpose(&a.iter().map(|n| n.as_i64().unwrap() as i32).collect::<Vec<_>>()));
    let start = Instant::now();
    for r in runs {
        let name = r["name"].as_str().unwrap();
        let anchor = pose(&r["room"]).unwrap();
        let mut live = Reckon { scale: r["scale"].as_f64().unwrap() as f32, ..Reckon::lying_at(anchor) };
        let mut history = Resync::default();
        let mut taken = None;
        let mut confirmed = None;
        let mut rolled = false;
        let mut travelled = 0.0f32;
        for row in r["stream"].as_array().unwrap() {
            let at = start + Duration::from_nanos(row["t"].as_u64().unwrap());
            if row["osc"].is_array() {
                let received = start + Duration::from_nanos(row["received"].as_u64().unwrap());
                if let Some(predicted) = history.pickup_prediction(received) {
                    let pending = live.pending_anchor().is_some();
                    live.camera_motion(received, std::array::from_fn(|i| row["osc"][i].as_f64().unwrap() as f32), predicted, 1.0);
                    if pending && live.pending_anchor().is_none() {
                        confirmed = taken.map(|t| at.duration_since(t).as_millis());
                    }
                }
            } else {
                let hands = [pose(&row["l"]), pose(&row["r"])];
                let g = std::array::from_fn(|i| row["g"][i].as_u64() == Some(1));
                // No menu mask: the recorded stationary negatives must recover even without it.
                let (p, edge) = live.camera_step(at, hands, g, [false; 2], None, [false; 2]);
                history.turn(at, p, hands, g, &edge);
                if edge.taken.is_some() { taken = Some(at); }
                travelled = travelled.max(super::super::camera_reposition::apart_m(&p.unwrap(), &anchor));
                rolled |= live.rollback_from.take().is_some();
            }
        }
        let end = super::super::camera_reposition::apart_m(&live.last.unwrap(), &anchor);
        println!("{name}: taken {}, OSC confirmation {confirmed:?} ms, rollback {rolled}, max {:.1} mm, end {:.1} mm", taken.is_some(), travelled * 1000., end * 1000.);
        if name.starts_with("wrong-left-wrist") || name.starts_with("wrong-air") || name == "wrong-outside grip 2" {
            assert!(confirmed.is_none() && end < 0.005);
        } else {
            assert!(confirmed.is_some() && !rolled, "{name} did not keep its genuine carry");
        }
    }
}
