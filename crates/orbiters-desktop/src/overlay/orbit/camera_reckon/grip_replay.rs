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
fn wrist_grip_never_carries_the_tools_even_when_the_menu_is_unrecognised() {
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
            assert_eq!(shown.unwrap().m, origin().m, "at {us} microseconds");
            assert_eq!(live.where_now(hands).unwrap().m, origin().m);
        }
        let old = before.lying().unwrap();
        assert!((super::super::camera_reposition::apart_m(&old, &origin()) - 0.1972).abs() < 0.001);
        assert_eq!(live.held_hand(), None);
        assert_eq!(candidates, usize::from(!occupied));
    }
}

#[test]
fn a_stationary_measure_places_in_the_room_until_the_marks_identify_the_carrier() {
    let now = Instant::now();
    let mut live = Reckon::lying_at(origin());
    let hands = [Some(hand(WRIST[0].1)), None];
    let grip = [true, false];
    assert_eq!(live.camera_step(now, hands, grip, [false; 2], None, [false; 2]).1.taken, Some(0));
    let measured = then(&origin(), &moved_by([0.03, 0.0, 0.0]));
    live.put_marks(Some(0), measured, hands, None);
    let next = [Some(hand([-1800, 13800, -3900])), None];
    assert_eq!(live.camera_step(now, next, grip, [false; 2], None, [false; 2]).0.unwrap().m, measured.m);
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
