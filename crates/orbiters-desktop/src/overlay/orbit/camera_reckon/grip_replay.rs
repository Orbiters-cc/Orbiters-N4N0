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
            assert_eq!(shown.m, origin().m, "unconfirmed wrist at {us} microseconds");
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
    assert_eq!(tentative.m, measured.m);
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
    assert!(live.rollback_from.is_none(), "an early release needs no visible rollback");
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
        let predicted = live.search_aim(hands).unwrap_or(p);
        live.camera_motion(now + Duration::from_millis(i as u64 * 40), [1. + dz as f32 * 0.0001, 2., 3., 0., 0., 0.], predicted, 1.0);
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
                history.turn(at, live.search_aim(hands).or(p), hands, g, &edge);
                if edge.taken.is_some() { taken = Some(at); }
                travelled = travelled.max(super::super::camera_reposition::apart_m(&p.unwrap(), &anchor));
                rolled |= live.rollback_from.take().is_some();
            }
        }
        let end = super::super::camera_reposition::apart_m(&live.last.unwrap(), &anchor);
        println!("{name}: taken {}, OSC confirmation {confirmed:?} ms, rollback {rolled}, max {:.1} mm, end {:.1} mm", taken.is_some(), travelled * 1000., end * 1000.);
        if name.starts_with("wrong-left-wrist") || name.starts_with("wrong-air") || name == "wrong-outside grip 2" || name.starts_with("wrong-tentative") {
            assert!(confirmed.is_none() && travelled < 0.005 && end < 0.005);
        } else {
            assert!(confirmed.is_some() && !rolled, "{name} did not keep its genuine carry");
        }
    }
}

/// One recorded grip of the rel5 test room ([`ROOM_GRIPS`]), replayed through Reposition on grab as `vr.rs` runs it (b1209).
struct RoomGrip {
    name: String,
    /// The tools' greatest distance from where they stood before the grip, while shown.
    travelled_m: f32,
    /// From the grip's take to VRChat's camera poses proving the pickup.
    confirmed_ms: Option<u128>,
    /// Where the tools ended against where they stood.
    end_m: f32,
    glided: bool,
    rolled_back: bool,
}

/// The rel5 room's recorded grips (`reposition-rel5-osc.json` of batch 1208, from its flight archive): raw grips and both hands at every
/// overlay turn, and every OSC camera pose the overlay received. Positions in tenths of a millimetre.
const ROOM_GRIPS: &str = include_str!("../../../../tests/fixtures/reposition-rel5-grips.txt");

fn replay_room_grips() -> Vec<RoomGrip> {
    let start = Instant::now();
    let ints = |s: &str| -> Option<Matrix34> { (s != "-").then(|| unpose(&s.split(',').map(|n| n.parse().unwrap()).collect::<Vec<i32>>())).flatten() };
    let mut out = Vec::new();
    let mut run: Option<(RoomGrip, Reckon, Resync, Matrix34, Option<Instant>)> = None;
    let finish = |run: Option<(RoomGrip, Reckon, Resync, Matrix34, Option<Instant>)>, out: &mut Vec<RoomGrip>| {
        if let Some((mut g, live, _, anchor, _)) = run {
            g.end_m = super::super::camera_reposition::apart_m(&live.last.unwrap(), &anchor);
            out.push(g);
        }
    };
    let mut hands: [Option<Matrix34>; 2] = [None; 2];
    for line in ROOM_GRIPS.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split(' ').collect();
        match f[0] {
            "run" => {
                finish(run.take(), &mut out);
                let anchor = ints(f[3]).unwrap();
                let live = Reckon { scale: f[2].parse().unwrap(), ..Reckon::lying_at(anchor) };
                let g = RoomGrip { name: f[1].to_owned(), travelled_m: 0.0, confirmed_ms: None, end_m: 0.0, glided: false, rolled_back: false };
                run = Some((g, live, Resync::default(), anchor, None));
                hands = [None; 2];
            }
            "o" => {
                let (g, live, history, _, taken) = run.as_mut().unwrap();
                let at = start + Duration::from_nanos(f[1].parse().unwrap());
                let received = start + Duration::from_nanos(f[2].parse().unwrap());
                let pose: Vec<f32> = f[3].split(',').map(|n| n.parse().unwrap()).collect();
                // As vr.rs: only while a grip awaits its proof, and only a fresh pose.
                if live.pending_anchor().is_some() && at.saturating_duration_since(received) < Duration::from_millis(90) {
                    if let Some(predicted) = history.pickup_prediction(received) {
                        live.camera_motion(received, std::array::from_fn(|i| pose[i]), predicted, 1.0);
                        if live.pending_anchor().is_none() {
                            g.confirmed_ms = taken.map(|t| at.duration_since(t).as_millis());
                        }
                    }
                }
            }
            "h" => {
                let (g, live, history, anchor, taken) = run.as_mut().unwrap();
                let at = start + Duration::from_nanos(f[1].parse().unwrap());
                for (k, s) in [f[3], f[4]].into_iter().enumerate() {
                    if s != "=" { hands[k] = ints(s); }
                }
                let grips = [&f[2][0..1] == "1", &f[2][1..2] == "1"];
                let (shown, edge) = live.camera_step(at, hands, grips, [false; 2], None, [false; 2]);
                history.turn(at, live.search_aim(hands).or(shown), hands, grips, &edge);
                if edge.taken.is_some() && taken.is_none() { *taken = Some(at); }
                g.travelled_m = g.travelled_m.max(super::super::camera_reposition::apart_m(&shown.unwrap(), anchor));
                g.glided |= live.glide_from.take().is_some();
                g.rolled_back |= live.rollback_from.take().is_some();
            }
            other => panic!("unknown row {other}"),
        }
    }
    finish(run.take(), &mut out);
    out
}

/// b1209, from the two rel5 room failures and their opposites: the wrist-menu grip that moved the tools 182 mm, the air grips and the 275 mm
/// try that picked nothing up never move them; the two real 275 mm pickups (missed live) and the ordinary and slow pickups are proven by
/// VRChat's own camera poses, and the tools glide onto the hand instead of jumping.
#[test]
fn reposition_on_grab_follows_only_real_pickups_in_the_rel5_room() {
    let grips = replay_room_grips();
    assert_eq!(grips.len(), 11);
    for g in &grips {
        println!("{}: travelled {:.1} mm, confirmed {:?} ms, end {:.1} mm, glided {}, rolled back {}", g.name, g.travelled_m * 1000., g.confirmed_ms, g.end_m * 1000., g.glided, g.rolled_back);
        let pickup = !(g.name.starts_with("wrong-left-wrist") || g.name.starts_with("wrong-air") || g.name == "wrong-outside_grip_2");
        if pickup {
            assert!(g.confirmed_ms.is_some_and(|ms| ms < 900), "{} was not followed", g.name);
            assert!(g.glided && !g.rolled_back, "{}", g.name);
            assert!(g.end_m > 0.04, "{} left its tools behind", g.name);
        } else {
            assert!(g.confirmed_ms.is_none() && !g.glided, "{} was taken for a pickup", g.name);
            assert!(g.travelled_m < 0.0005 && g.end_m < 0.0005, "{} moved the tools {:.1} mm", g.name, g.travelled_m * 1000.);
        }
    }
}

/// A grip still awaiting its proof holds nothing: the other hand pressing beside the tools picks it up as from a lying panel (VRChat's
/// shorter takeover reach would have missed it), and the first grip, a wrist-menu grip, is forgotten without a move (b1209).
#[test]
fn the_other_hand_picks_up_beside_an_unproven_grip() {
    let now = Instant::now();
    let mut live = Reckon::lying_at(origin());
    let far = [Some(hand(WRIST[0].1)), None];
    assert_eq!(live.camera_step(now, far, [true, false], [false; 2], None, [false; 2]).1.taken, Some(0));
    assert!(live.pending_anchor().is_some());
    // The right hand presses on the panel.
    let on_panel = origin();
    let both = [far[0], Some(on_panel)];
    let (shown, edge) = live.camera_step(now + Duration::from_millis(20), both, [true, true], [false; 2], None, [false; 2]);
    assert_eq!(edge.taken, Some(1));
    assert_eq!(live.held_hand(), Some(1));
    assert_eq!(shown.unwrap().m, origin().m, "still waiting for its proof");
    assert!(live.rollback_from.is_none() && live.glide_from.is_none());
}

/// A grip far beyond arm's length of the tools (another pickup across the room) is not even a candidate (b1209).
#[test]
fn a_grip_out_of_arms_reach_is_no_candidate() {
    let now = Instant::now();
    let mut live = Reckon::lying_at(origin());
    let across = [Some(then(&origin(), &moved_by([0.0, 0.0, 0.6]))), None];
    let (shown, edge) = live.camera_step(now, across, [true, false], [false; 2], None, [false; 2]);
    assert_eq!(edge.taken, None);
    assert_eq!(shown.unwrap().m, origin().m);
    assert!(live.pending_anchor().is_none());
}

/// CT2 (review of the camera and overlay tools, batch 1214): verified grips (`vr::grips_verified`, now also before the tools first show and with the wheel
/// up), a grip judged on the panel but missing VRChat's camera carries nothing: the hand then moves 30 cm with no reading, and the panel stays where it lay.
#[test]
fn a_grip_that_misses_the_camera_carries_nothing_before_it_is_proven() {
    let now = Instant::now();
    let mut live = Reckon::lying_at(origin());
    let grip = [true, false];
    let start = hand(WRIST[0].1);
    assert_eq!(live.camera_step(now, [Some(start), None], grip, [false; 2], None, [false; 2]).1.taken, Some(0));
    assert!(live.pending_anchor().is_some(), "awaiting its proof");
    for i in 1..=20u64 {
        let mut moved = start;
        moved.m[0][3] += 0.015 * i as f32;
        let (shown, _) = live.camera_step(now + std::time::Duration::from_millis(10 * i), [Some(moved), None], grip, [false; 2], None, [false; 2]);
        let shown = shown.expect("a panel");
        assert!(super::super::camera_reposition::apart_m(&shown, &origin()) < 0.0001, "pinned where it lay, step {i}");
    }
}

/// Batch 1220: passing an already-confirmed carried camera from one hand to the other while the first grip stays down
/// must follow the receiving hand immediately instead of freezing behind `pending_room` with both grips held.
#[test]
fn confirmed_handover_follows_receiving_hand_immediately_under_verify() {
    let now = Instant::now();
    let mut live = Reckon::lying_at(origin());
    let left = origin();
    let right = origin();
    // Left hand takes and confirms transport.
    assert_eq!(live.camera_step(now, [Some(left), Some(right)], [true, false], [false; 2], None, [false; 2]).1.taken, Some(0));
    live.confirmed_transport();
    assert!(live.pending_anchor().is_none());
    // Right hand takes over while left grip is still pressed.
    let (at_pass, edge) = live.camera_step(now + Duration::from_millis(20), [Some(left), Some(right)], [true, true], [false; 2], None, [false; 2]);
    assert_eq!(edge.taken, Some(1));
    assert_eq!(edge.passed_from, Some(0));
    assert!(live.pending_anchor().is_none(), "confirmed handover must not freeze behind pending_room");
    // Right hand carries the camera 15 cm while left grip stays pressed: tools move with right hand immediately.
    let mut moved_right = right;
    moved_right.m[0][3] += 0.15;
    let (carried, _) = live.camera_step(now + Duration::from_millis(50), [Some(left), Some(moved_right)], [true, true], [false; 2], None, [false; 2]);
    let moved_by = super::super::camera_reposition::apart_m(&carried.unwrap(), &at_pass.unwrap());
    assert!((moved_by - 0.15).abs() < 0.002, "expected receiving hand to carry 150 mm, got {:.1} mm", moved_by * 1000.0);
}

/// Batch 1220: OSC `/usercamera/Pose` confirmation must work under real headset conditions where:
/// (1) `marks_control` leaves `Resync::world` unlearnt (`world_scale = None`) on a non-1.0 avatar scale (e.g. 0.65),
/// (2) SteamVR predicts hands 37 ms ahead (`pickup_prediction_at`),
/// (3) VRChat's Auto Level or Smooth Movement camera switches are enabled,
/// while STILL never confirming a stationary false grip.
#[test]
fn osc_camera_motion_confirms_with_unknown_avatar_scale_auto_level_smooth_and_prediction_phase() {
    let start = Instant::now();
    let ahead = Duration::from_millis(37);
    for (label, scale, options, smooth_factor) in [
        ("unknown-scale-0.65", 0.65f32, PoseOptions { smooth: Some(false), level: Some(false) }, 1.0f32),
        ("auto-level-on", 0.94, PoseOptions { smooth: Some(false), level: Some(true) }, 1.0),
        ("smooth-movement-on", 1.0, PoseOptions { smooth: Some(true), level: Some(false) }, 0.55),
    ] {
        let mut live = Reckon::lying_at(origin());
        let mut history = Resync::default();
        let mut confirmed = false;
        for step in 0..=25u64 {
            let now = start + Duration::from_millis(step * 11);
            // Hand pose predicted `ahead` (37 ms) in the future: starts moving at physical t = 60 ms.
            let phys_ms = (step * 11 + ahead.as_millis() as u64).saturating_sub(60) as f32;
            let mut h = hand(WRIST[0].1);
            let travel_m = (phys_ms / 1000.0 * 0.45).min(0.20);
            h.m[0][3] += travel_m;
            let (shown, edge) = live.camera_step(now, [Some(h), None], [true, false], [false; 2], None, [false; 2]);
            history.turn(now, live.search_aim([Some(h), None]).or(shown), [Some(h), None], [true, false], &edge);
            // OSC packet arrives `OSC_POSE_LATE` (30 ms) behind the physical time of VRChat's frame.
            if step >= 6 && step % 2 == 0 {
                let osc_phys_ms = (step * 11).saturating_sub(30 + 60) as f32;
                let osc_travel = (osc_phys_ms / 1000.0 * 0.45).min(0.20) * scale * smooth_factor;
                let yaw = if options.level == Some(true) { 0.0 } else { 0.0 };
                let packet = [1.0 + osc_travel, 2.0, 3.0, 0.0, yaw, 0.0];
                if let Some(predicted) = history.pickup_prediction_at(now, ahead) {
                    if live.camera_motion_options(now, packet, predicted, None, options) {
                        confirmed = true;
                        break;
                    }
                }
            }
        }
        assert!(confirmed, "{label}: expected OSC motion to confirm real carry");
        assert!(live.pending_anchor().is_none(), "{label}: pending_anchor should clear");
    }

    // Negative check: stationary VRChat camera (false grip) must never confirm under any option.
    let mut live = Reckon::lying_at(origin());
    let mut history = Resync::default();
    for step in 0..=25u64 {
        let now = start + Duration::from_millis(step * 11);
        let mut h = hand(WRIST[0].1);
        h.m[0][3] += step as f32 * 0.008;
        let (shown, edge) = live.camera_step(now, [Some(h), None], [true, false], [false; 2], None, [false; 2]);
        history.turn(now, live.search_aim([Some(h), None]).or(shown), [Some(h), None], [true, false], &edge);
        if let Some(predicted) = history.pickup_prediction_at(now, ahead) {
            assert!(!live.camera_motion_options(now, [1.0, 2.0, 3.0, 0.0, 0.0, 0.0], predicted, None, PoseOptions { smooth: Some(true), level: Some(true) }));
        }
    }
    assert!(live.pending_anchor().is_some() || live.held_hand().is_none());
}

/// Batch 1222 (02:35-03:11 AM Quest Pro headset logs, Grabs 1 & 7):
/// 1) A gentle 14 mm initial shift held for > 900 ms before sweeping 87 mm must NOT kill the grab via
///    `VERIFY_MOTION` (old `departed` fired at 5 mm, below both OSC and optical confirmation thresholds).
/// 2) Room-scale head/body sway (`world_moving` from `AngularY > 0.01`) + 36 FPS Virtual Desktop turn
///    spacing (28 ms > `MATCH_SPREAD` 20 ms) must NOT blind OSC `pickup_prediction_at` confirmation.
#[test]
fn slow_initial_carry_and_room_scale_sway_do_not_kill_real_grab() {
    let start = Instant::now();
    // Part 1: 14 mm initial shift held 1000 ms (past VERIFY_MOTION=900 ms) must keep tools pinned at
    // anchor without retiring the grip, then confirm cleanly once the real 87 mm sweep happens.
    let mut live = Reckon::lying_at(origin());
    let start_h = hand(WRIST[0].1);
    let (shown0, edge0) = live.camera_step(start, [Some(start_h), None], [true, false], [false; 2], None, [false; 2]);
    assert_eq!(edge0.taken, Some(0));
    assert_eq!(shown0.unwrap().m, origin().m);
    for step in 1..=50u64 {
        let now = start + Duration::from_millis(step * 20); // up to 1000 ms
        let mut h = start_h;
        h.m[0][3] += 0.014; // 14 mm: above old 5 mm `departed`, below 20 mm optical confirmation
        let (shown, _) = live.camera_step(now, [Some(h), None], [true, false], [false; 2], None, [false; 2]);
        assert_eq!(shown.unwrap().m, origin().m, "tools must stay pinned at anchor during unconfirmed 14 mm shift");
        assert!(live.rollback_from.is_none(), "14 mm shift must not kill the grab at {} ms", step * 20);
    }
    assert_eq!(live.held_hand(), Some(0), "grip must still be alive for the subsequent 87 mm sweep");
    assert!(live.pending_anchor().is_some());

    // Negative check: a false grip moving 150 mm (> 25 mm) with no camera motion MUST still time out after 900 ms.
    let mut false_live = Reckon::lying_at(origin());
    false_live.camera_step(start, [Some(start_h), None], [true, false], [false; 2], None, [false; 2]);
    let mut timed_out = false;
    for step in 1..=55u64 {
        let now = start + Duration::from_millis(step * 20);
        let mut h = start_h;
        h.m[0][3] += 0.15;
        let (shown, _) = false_live.camera_step(now, [Some(h), None], [true, false], [false; 2], None, [false; 2]);
        assert_eq!(shown.unwrap().m, origin().m, "false grip must never move tools");
        timed_out |= false_live.rollback_from.take().is_some();
    }
    assert!(timed_out && false_live.held_hand().is_none(), "unconfirmed 150 mm false grip must time out");

    // Part 2: Room-scale `world_moving` (head turn AngularY > 0.01) + 36 FPS (28 ms) Virtual Desktop turn
    // cadence must NOT blind OSC `pickup_prediction_at` confirmation.
    let ahead = Duration::from_millis(28);
    let mut osc_live = Reckon::lying_at(origin());
    let mut history = Resync::default();
    let mut confirmed = false;
    for step in 0..=20u64 {
        let now = start + Duration::from_millis(step * 28); // 36 FPS -> 28 ms (> old 20 ms MATCH_SPREAD)
        // Room-scale head turn triggers `world_moving` continuously every 100 ms while sticks are untouched.
        history.world_moving(now + Duration::from_millis(400));
        let phys_ms = (step * 28 + ahead.as_millis() as u64).saturating_sub(60) as f32;
        let mut h = start_h;
        h.m[0][3] += (phys_ms / 1000.0 * 0.40).min(0.20);
        let (shown, edge) = osc_live.camera_step(now, [Some(h), None], [true, false], [false; 2], None, [false; 2]);
        history.turn(now, osc_live.search_aim([Some(h), None]).or(shown), [Some(h), None], [true, false], &edge);
        if step >= 3 {
            let osc_phys_ms = (step * 28).saturating_sub(30 + 60) as f32;
            let osc_travel = (osc_phys_ms / 1000.0 * 0.40).min(0.20);
            let packet = [1.0 + osc_travel, 2.0, 3.0, 0.0, 0.0, 0.0];
            if let Some(predicted) = history.pickup_prediction_at(now, ahead) {
                if osc_live.camera_motion_options(now, packet, predicted, None, PoseOptions { smooth: Some(false), level: Some(true) }) {
                    confirmed = true;
                    break;
                }
            }
        }
    }
    assert!(confirmed, "expected OSC carry to confirm despite room-scale world_moving and 36 FPS 28 ms turns");

    // Negative check: actual controller-stick locomotion (`locomotion_moving`) MUST still suppress OSC pickup prediction.
    let mut walk_history = Resync::default();
    let walk_now = start + Duration::from_millis(200);
    walk_history.turn(walk_now - Duration::from_millis(60), Some(origin()), [Some(start_h), None], [true, false], &Happened::default());
    walk_history.locomotion_moving(walk_now + Duration::from_millis(400));
    assert!(walk_history.pickup_prediction_at(walk_now, ahead).is_none(), "stick locomotion must still suppress OSC pickup prediction");
}
