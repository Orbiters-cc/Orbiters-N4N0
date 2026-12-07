//! Session 1207h, lineup.jsonl. Right Touch rays reconstructed from driver
//! samples nearest the down and three held log times, in recorded standing space.
use super::*;
use crate::overlay::orbit::panels::LineUpResult;

type Ray = ([f32; 3], [f32; 3]);

const PANEL: Matrix34 = Matrix34 { m: [
    [0.5535, 0.3055, -0.7748, -0.3963],
    [0.2035, 0.8525, 0.4814, 1.4246],
    [0.8076, -0.4241, 0.4097, -0.0335],
] };

const SMALL: [Ray; 4] = [
    ([-0.0923204, 1.2322389, -0.3028226], [-0.6764460, 0.4280578, 0.5993224]),
    ([-0.1023590, 1.2280029, -0.3031080], [-0.6595392, 0.4423378, 0.6077378]),
    ([-0.0983564, 1.2337540, -0.3036734], [-0.6394419, 0.4331762, 0.6351948]),
    ([-0.0918791, 1.2405530, -0.3017596], [-0.6521617, 0.4182081, 0.6322872]),
];

const OVER: [Ray; 4] = [
    ([-0.0949081, 1.2351207, -0.3041985], [-0.6739054, 0.4236680, 0.6052743]),
    ([-0.1021136, 1.2361458, -0.3018242], [-0.6403529, 0.4319207, 0.6351320]),
    ([-0.0893206, 1.2325905, -0.3013894], [-0.5095099, 0.4433949, 0.7374284]),
    ([-0.0967412, 1.2303512, -0.2984231], [-0.4987107, 0.4526554, 0.7391825]),
];

fn recorded_opening() -> Reckon {
    let mut reckon = Reckon::lying_at(space::orthonormal(&PANEL).unwrap());
    reckon.laid_by = Some(Fit { nudge_m: [-0.0094, 0.0448, 0.0], width_m: 0.288, by_person: true, ..Fit::SANDBOX });
    reckon.scale = 0.288 / PANEL_WIDTH_M;
    reckon
}

fn replay(reckon: &mut Reckon, rays: [Ray; 4], travel: [f32; 4]) {
    let start = reckon.lying().unwrap();
    let (origin, along) = rays[0];
    assert!(dot(sub(origin, column(&start, 3)), column(&start, 2)) < 0.0, "the recorded hand is behind the panel");
    assert!(line_up_spot(&start, reckon.unit(), origin, along.map(|v| -v)).is_none(), "the plane must be ahead of the laser");
    let grabbed = line_up_spot(&start, reckon.unit(), origin, along).unwrap();
    for ((origin, along), metres) in rays.into_iter().zip(travel) {
        let now = line_up_spot(&reckon.lying().unwrap(), reckon.unit(), origin, along).unwrap();
        reckon.drag_to(grabbed, now);
        let frame = reckon.lying().unwrap();
        let displacement = sub(column(&frame, 3), column(&start, 3));
        for (i, moved) in displacement.into_iter().enumerate() {
            assert!((moved - metres * start.m[i][0]).abs() < 0.0001, "expected {metres} m along the panel, got {displacement:?}");
        }
        let under_laser = line_up_spot(&frame, reckon.unit(), origin, along).unwrap();
        assert!((under_laser[0] - grabbed[0]).hypot(under_laser[1] - grabbed[1]) * reckon.unit() < 0.0001);
    }
}

#[test]
fn recorded_small_back_face_drag_moves_one_to_one_and_saves_the_dragged_fit() {
    let mut reckon = recorded_opening();
    let before = reckon.adjustment();
    replay(&mut reckon, SMALL, [0.0, 0.000947, 0.019001, 0.020]);
    let mut saved = None;
    let result = reckon.finish_line_up(Some(before), |fit| {
        saved = fit;
        LineUpResult::Saved
    });
    assert_eq!(result, LineUpResult::Saved);
    let fit = saved.unwrap();
    assert!((fit.nudge_m[0] - (-0.0094 + 0.020)).abs() < 0.0001);
    assert!((fit.nudge_m[1] - 0.0448).abs() < 0.0001);
    assert_eq!(fit.nudge_m[2], 0.0);
    assert!((fit.width_m - 0.288).abs() < 1e-6);
}

#[test]
fn recorded_over_limit_back_face_drag_moves_then_restores_the_prior_fit() {
    let mut reckon = recorded_opening();
    let before = reckon.adjustment();
    let start = reckon.lying().unwrap();
    let previous_fit = reckon.fit_now().unwrap();
    replay(&mut reckon, OVER, [0.0, 0.017297, 0.109661, 0.110]);
    let result = reckon.finish_line_up(Some(before), |_| panic!("a rejected fit reached storage"));
    assert_eq!(result, LineUpResult::NotSavedOverLimit);
    assert_eq!(reckon.adjustment(), before);
    assert_eq!(reckon.fit_now().unwrap().nudge_m, previous_fit.nudge_m);
    let difference = sub(column(&reckon.lying().unwrap(), 3), column(&start, 3));
    assert!(dot(difference, difference).sqrt() < 1e-6);
}

#[test]
fn done_without_a_change_reports_unchanged_and_does_not_save() {
    let mut reckon = recorded_opening();
    let before = reckon.adjustment();
    for travel in [0.0, 0.018] {
        reckon.shift([travel, 0.0, 0.0], None);
        reckon.shift([-travel, 0.0, 0.0], None);
        assert_eq!(reckon.finish_line_up(Some(before), |_| panic!("an unchanged fit reached storage")), LineUpResult::Unchanged);
        assert_eq!(reckon.adjustment(), before);
    }
}
