//! Batch 1207 (film 1207h): the words under VRChat's camera lay on its rolled plane, small and slanted across its bottom toggles.
use super::*;

fn at(p: V3) -> Matrix34 {
    Matrix34 { m: [[1., 0., 0., p[0]], [0., 1., 0., p[1]], [0., 0., 1., p[2]]] }
}

/// A camera at (0, 1.2, -0.5) facing +Z, rolled about its normal by `roll` radians.
fn rolled(roll: f32) -> Plane {
    let (s, c) = roll.sin_cos();
    let frame = Matrix34 { m: [[c, -s, 0., 0.], [s, c, 0., 1.2], [0., 0., 1., -0.5]] };
    Plane { frame, unit: camera_track::PANEL_M / camera_track::PANEL_SIZE[0] }
}

/// Whatever the camera's roll, the words face the eyes upright as the head is, larger than the camera's units, and none of their corners is
/// seen above the line under VRChat's buttons and the Line up button.
#[test]
fn the_words_under_the_camera_are_level_and_clear_of_its_buttons() {
    let head = at([0.0, 1.45, 0.05]);
    let eye = space::position(&head);
    let caption = zones::in_units(Zone::CameraCaption);
    for (degrees, away) in [(0.0_f32, false), (15.0, false), (30.0, false), (45.0, false), (-35.0, false), (0.0, true), (30.0, true)] {
        let mut camera = rolled(degrees.to_radians());
        if away {
            // Its frame's +Z away from the eyes, as the sandbox's camera was (1207h): turned about its up.
            for row in &mut camera.frame.m {
                row[0] = -row[0];
                row[2] = -row[2];
            }
        }
        let quad = camera_part_quad(&caption, &camera, None, &head, None);
        // Level for the reader: no roll (its lines run level as the head is), upright, its face toward the eyes (so tilted back, seen from above).
        let up = space::axis(&quad.transform, 1);
        let along = space::axis(&quad.transform, 0);
        assert!(space::dot(along, [0.0, 1.0, 0.0]).abs() < 0.02, "{degrees} deg (away {away}): rolled, lines along {along:?}");
        assert!(space::dot(up, [0.0, 1.0, 0.0]) > 0.5, "{degrees} deg (away {away}): up {up:?}");
        let toward = space::unit(space::sub(eye, space::position(&quad.transform))).unwrap();
        assert!(space::dot(space::axis(&quad.transform, 2), toward) > 0.999, "{degrees} deg: faces the eyes");
        assert!(quad.width > caption.rect.width() * camera.unit * 1.2, "{degrees} deg: drawn larger than the camera's units");
        for (sx, sy) in [(-1.0, 1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
            let corner = space::add(space::add(space::position(&quad.transform), space::scale(space::axis(&quad.transform, 0), sx * quad.width / 2.0)), space::scale(up, sy * quad.height / 2.0));
            let local = space::inverse(&camera.frame);
            let (e, c) = (space::apply(&local, eye), space::apply(&local, corner));
            let t = -e[2] / (c[2] - e[2]);
            let seen_y = -(e[1] + (c[1] - e[1]) * t) / camera.unit;
            assert!(t > 0.0 && seen_y >= CAPTION_CLEAR_Y - 1.0, "{degrees} deg (away {away}): a corner seen at y {seen_y}, over the buttons' line {CAPTION_CLEAR_Y}");
        }
    }
}
