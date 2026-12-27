//! One-eye observability in the retained test-room films. A film has no right
//! eye and cannot certify a stereo vote, a world-space error, or a placement.
use super::*;

#[test]
fn the_complete_grab_pattern_finds_a_rolled_panel_but_four_corners_never_give_its_way_up() {
    let eye = eyes()[0];
    let mirror = mirrors()[0];
    let size = [3168.0, 3456.0];
    for roll in [0.0f32, 80.0, 150.0, 180.0] {
        let frame = with_rot(exp([0.3, -0.5, roll.to_radians()]), [0.12, -0.04, -0.5]);
        let (points, radius, _) = marks_predicted(&eye, &mirror, size, &frame, U4).unwrap();
        let discs = points.map(|at| Marker { at, radius_px: radius, dim: false });
        let recovered = grab_pattern(&discs, &mirror, &eye, size, U4).expect("five oriented discs");
        assert!(apart_m(&frame, &recovered) < 0.001 && turned_deg(&frame, &recovered) < 0.15);
        assert!(grab_pattern(&discs[..4], &mirror, &eye, size, U4).is_none());
        assert!(grab_pattern(&discs[..3], &mirror, &eye, size, U4).is_none());
        for hidden in 0..4 {
            let visible: Vec<_> = discs.iter().enumerate().filter(|(i, _)| *i != hidden).map(|(_, p)| *p).collect();
            if let Some(recovered) = grab_pattern(&visible, &mirror, &eye, size, U4) {
                assert!(apart_m(&frame, &recovered) < 0.001 && turned_deg(&frame, &recovered) < 0.15);
            }
        }
    }
}
