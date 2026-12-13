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

/// One poll of a held Line up drag, as vr.rs makes it: the spot a laser drags by ([`line_up_drag_spot`]), the move, then the reach.
fn drag_poll(reckon: &mut Reckon, entry: [f32; 3], grabbed: [f32; 2], origin: [f32; 3], along: [f32; 3]) {
    if let Some(now) = line_up_drag_spot(&reckon.lying().unwrap(), reckon.unit(), origin, along) {
        reckon.drag_to(grabbed, now);
        let (shift, width) = reckon.adjustment();
        let kept = line_up_within_reach(entry, shift);
        if kept != shift {
            reckon.restore_adjustment((kept, width));
        }
    }
}

/// Astra, camera-layout-8 1: a held drag whose laser turned nearly edge-on met the plane some 50 m off and took the tools (Done and Reset with
/// them) out of reach before Done could undo it. Sweeping the held laser through edge-on and past, from either face, the tools pause there
/// and never go farther than [`LINE_UP_REACH_M`] from where lining up found them, at every poll; Done then undoes the edit.
#[test]
fn a_held_drag_swept_through_edge_on_keeps_the_tools_in_reach_from_either_face() {
    for face in [1.0_f32, -1.0] {
        let mut reckon = recorded_opening();
        let entry = reckon.adjustment();
        let start = reckon.lying().unwrap();
        let (middle, normal, across) = (column(&start, 3), column(&start, 2), column(&start, 0));
        let origin = add(middle, add([normal[0] * 0.3 * face, normal[1] * 0.3 * face, normal[2] * 0.3 * face], [0.0, -0.05, 0.0]));
        let toward = sub(add(middle, [0.0, -0.05, 0.0]), origin).map(|v| v / 0.3);
        let grabbed = line_up_drag_spot(&start, reckon.unit(), origin, toward).expect("the grab");
        // Turned toward the plane's own direction: 0 head-on, pi/2 edge-on, past it the plane is behind.
        let ray = |angle: f32| {
            let (s, c) = angle.sin_cos();
            [toward[0] * c + across[0] * s, toward[1] * c + across[1] * s, toward[2] * c + across[2] * s]
        };
        let grazing = line_up_spot(&start, reckon.unit(), origin, ray(1.5698)).expect("the plain hit still meets it");
        assert!(grazing[0].abs() * reckon.unit() > 10.0, "face {face}: the sweep reaches the runaway case ({} m)", grazing[0].abs() * reckon.unit());
        let angles = (0..=160).map(|i| i as f32 * 0.01).chain((0..=160).rev().map(|i| i as f32 * 0.01));
        for angle in angles {
            drag_poll(&mut reckon, entry.0, grabbed, origin, ray(angle));
            let at = column(&reckon.lying().unwrap(), 3);
            assert!(at.iter().all(|v| v.is_finite()), "face {face}, {angle} rad: not a number");
            let away = sub(at, middle);
            let away = dot(away, away).sqrt();
            assert!(away <= LINE_UP_REACH_M + 1e-4, "face {face}, {angle} rad: the tools went {away} m from where lining up found them");
        }
        let result = reckon.finish_line_up(Some(entry), |_| LineUpResult::Saved);
        if result == LineUpResult::NotSavedOverLimit {
            assert_eq!(reckon.adjustment(), entry, "face {face}: too far, undone");
        }
    }
}

/// The edge-on cut: a laser 10 degrees or more off the panel's plane drags it; nearer edge-on, and spots past half a panel beyond its edges,
/// drag nothing. A unit or a ray that is not a number gives no spot.
#[test]
fn only_a_laser_that_meets_the_panel_well_drags_it() {
    let panel = space::orthonormal(&PANEL).unwrap();
    let unit = 0.288 / PANEL_SIZE[0];
    let (middle, normal, across) = (column(&panel, 3), column(&panel, 2), column(&panel, 0));
    let origin = add(middle, normal.map(|v| v * 0.4));
    let at = |degrees: f32| {
        let (s, c) = (90.0 - degrees).to_radians().sin_cos();
        [-normal[0] * c + across[0] * s, -normal[1] * c + across[1] * s, -normal[2] * c + across[2] * s]
    };
    assert!(line_up_drag_spot(&panel, unit, origin, at(90.0)).is_some(), "head-on");
    assert!(line_up_drag_spot(&panel, unit, origin, at(5.0)).is_none(), "5 degrees off its plane");
    assert!(line_up_spot(&panel, unit, origin, at(5.0)).is_some(), "the plain spot still finds it (the X guard's)");
    assert!(line_up_drag_spot(&panel, unit, origin, at(45.0)).is_none(), "45 degrees from 40 cm: over a panel's size past its middle");
    assert!(line_up_spot(&panel, f32::NAN, origin, at(90.0)).is_none());
    assert!(line_up_spot(&panel, unit, origin, [f32::NAN, 0.0, -1.0]).is_none());
}
