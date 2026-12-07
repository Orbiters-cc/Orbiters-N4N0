//! Session 1207h, xclose.jsonl. Parts frame and right driver pose at the plain
//! down (QPC 41534.389293). The recorded aim used the unmirrored corner.
use super::*;
use super::super::block::{CameraTrigger, TriggerSample};

const PANEL: Matrix34 = Matrix34 { m: [
    [0.5535000, 0.3055000, -0.7748000, -0.4189000],
    [0.2035000, 0.8525000, 0.4814000, 1.4201000],
    [0.8076000, -0.4241000, 0.4097000, 0.0500000],
] };
const RECORDED_HAND: Matrix34 = Matrix34 { m: [
    [-0.5535581, 0.7845725, 0.2793196, -0.1479087],
    [0.0000000, 0.3353939, -0.9420780, 1.2682993],
    [-0.8328105, -0.5214949, -0.1856600, -0.2993926],
] };
const EYES: [f32; 3] = [-0.0149339, 1.6206760, -0.0450513];
// Top left as seen from behind: +181 right and +84 up in the physical frame.
const VISIBLE_X: [f32; 3] = [-0.3305012, 1.4962749, 0.1276555];

fn aim_at(target: [f32; 3]) -> Matrix34 {
    let (origin, _) = laser(&RECORDED_HAND);
    let tip = facing(origin, add(origin, sub(origin, target)));
    let laser_in_hand = space::vrchat_touch_laser(&moved_by([0.0; 3]));
    then(&tip, &undone(&laser_in_hand))
}

#[test]
fn recorded_back_face_protects_the_visible_x_and_leaves_the_opposite_corner_free() {
    let panel = space::orthonormal(&PANEL).unwrap();
    let unit = 0.288 / PANEL_SIZE[0];
    let (o, d) = laser(&RECORDED_HAND);
    assert!(!by_the_close(&panel, unit, Some(EYES), o, d));
    assert!(!on_close(&panel, unit, Some(EYES), &RECORDED_HAND));
    let (o, d) = laser(&aim_at(VISIBLE_X));
    let physical = line_up_spot(&panel, unit, o, d).unwrap();
    assert!((physical[0] - 181.0).abs() < 0.05 && (physical[1] + 84.0).abs() < 0.05);
    for viewer in [Some(EYES), None] {
        let spot = laser_spot(&panel, unit, viewer, o, d).unwrap();
        assert_eq!(spot, [-physical[0], physical[1]]);
        assert!(by_the_close(&panel, unit, viewer, o, d));
        assert!(on_close(&panel, unit, viewer, &aim_at(VISIBLE_X)));
        assert!(laser_spot(&panel, unit, viewer, o, d.map(|n| -n)).is_none());
    }
    // With the hand behind but the eyes in front, the picture reads the other way.
    let front = add(column(&panel, 3), column(&panel, 2));
    assert!(!by_the_close(&panel, unit, Some(front), o, d));
    assert_eq!(laser_spot(&panel, unit, Some(front), o, d).unwrap(), physical);
    for (offset, guarded) in [(0.025, true), (0.045, false)] {
        let hand = aim_at(add(VISIBLE_X, column(&panel, 0).map(|x| x * offset)));
        let (o, d) = laser(&hand);
        assert_eq!(by_the_close(&panel, unit, Some(EYES), o, d), guarded);
        assert!(!on_close(&panel, unit, Some(EYES), &hand));
    }
}

#[test]
fn a_tool_owned_sweep_over_the_visible_back_face_x_survives_then_a_game_owned_click_closes() {
    let mut reckon = Reckon::lying_at(space::orthonormal(&PANEL).unwrap());
    reckon.scale = 0.288 / PANEL_WIDTH_M;
    let x = aim_at(VISIBLE_X);
    let mut trigger = CameraTrigger::default();
    let now = std::time::Instant::now();
    for (hand, down, blocked, closes) in [
        (RECORDED_HAND, false, true, false), (RECORDED_HAND, true, true, false),
        (x, true, false, false), (x, false, false, false), (x, true, false, true),
    ] {
        let sample = Some(TriggerSample { down, since: blocked.then_some(now), changed_after_block: false });
        let scene = trigger.scene_press(sample);
        trigger.read(blocked, sample);
        let (shown, happened) = reckon.step_viewed_at(now, [None, Some(hand)], [false; 2], [false, scene], Some(EYES));
        assert_eq!(happened.closed, closes);
        assert_eq!(shown.is_none(), closes);
        if closes {
            let (which, spot) = happened.pressed.unwrap();
            assert_eq!(which, 1);
            let spot = spot.unwrap();
            assert!((spot[0] - CLOSE_AT[0]).hypot(spot[1] - CLOSE_AT[1]) < 0.05);
        }
    }
}
