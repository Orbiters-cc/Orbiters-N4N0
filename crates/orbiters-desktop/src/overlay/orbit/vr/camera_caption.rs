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

/// Where `corner` is seen from `eye` on `plane`, in its units (y down), if in front of the eyes.
fn seen_on(plane: &Plane, eye: V3, corner: V3) -> Option<[f32; 2]> {
    let local = space::inverse(&plane.frame);
    let (e, c) = (space::apply(&local, eye), space::apply(&local, corner));
    let t = -e[2] / (c[2] - e[2]);
    (t > 0.0).then(|| [(e[0] + (c[0] - e[0]) * t) / plane.unit, -(e[1] + (c[1] - e[1]) * t) / plane.unit])
}

fn corners(quad: &Quad) -> [V3; 4] {
    [(-1.0, 1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].map(|(sx, sy)| {
        space::add(space::add(space::position(&quad.transform), space::scale(space::axis(&quad.transform, 0), sx * quad.width / 2.0)), space::scale(space::axis(&quad.transform, 1), sy * quad.height / 2.0))
    })
}

/// Batch 1207i: a person lines up exactly when the tools sit off VRChat's camera, and the words under them then lay across its picture (a fit
/// 28 cm off, lying nearly flat). While lining up they stand over the cluster: level and readable wherever the fit is, seen over our tools,
/// and never on VRChat's picture, whether the fit is right, 30 cm off and lying flat, or 30 cm to the side; from either face of the frame.
#[test]
fn the_words_while_lining_up_stand_over_our_tools_wherever_the_fit_is() {
    let head = at([0.0, 1.6, 0.0]);
    let eye = space::position(&head);
    let unit = camera_track::PANEL_M / camera_track::PANEL_SIZE[0];
    // VRChat's camera as it is: upright, facing the eyes, under them at arm's length.
    let truth = Plane { frame: at([0.0, 1.3, -0.45]), unit };
    let (s, c) = 60f32.to_radians().sin_cos();
    // As the sandbox's (1207i): its face toward the sky (+Z up 0.87), its up going away from the eyes, 25 cm over VRChat's and 15 cm past it.
    let flat = Plane { frame: Matrix34 { m: [[1., 0., 0., 0.], [0., c, s, 1.55], [0., -s, c, -0.6]] }, unit };
    let side = Plane { frame: at([0.3, 1.3, -0.45]), unit };
    let mut places = vec![zones::in_units(Zone::CameraCaption)];
    zones::caption_over_cluster(&mut places);
    let caption = places[0];
    for (name, fit) in [("right", truth), ("30 cm off, lying flat", flat), ("30 cm to the side", side)] {
        for away in [false, true] {
            let mut fit = fit;
            if away {
                for row in &mut fit.frame.m {
                    row[0] = -row[0];
                    row[2] = -row[2];
                }
            }
            let quad = camera_part_quad(&caption, &fit, None, &head, None);
            let along = space::axis(&quad.transform, 0);
            assert!(space::dot(along, [0.0, 1.0, 0.0]).abs() < 0.02, "{name} (away {away}): rolled, lines along {along:?}");
            let toward = space::unit(space::sub(eye, space::position(&quad.transform))).unwrap();
            assert!(space::dot(space::axis(&quad.transform, 2), toward) > 0.999, "{name} (away {away}): faces the eyes");
            assert!(quad.width > caption.rect.width() * unit * 1.2, "{name} (away {away}): drawn larger than the camera's units");
            let mut on_truth = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
            for corner in corners(&quad) {
                let on_fit = seen_on(&fit, eye, corner).unwrap_or_else(|| panic!("{name} (away {away}): a corner behind the eyes"));
                assert!(on_fit[1] <= zones::CAMERA_CLUSTER_TOP - zones::CAMERA_CLUSTER_GAP + 1.0, "{name} (away {away}): a corner seen at y {} on our tools", on_fit[1]);
                let seen = seen_on(&truth, eye, corner).unwrap();
                on_truth = [on_truth[0].min(seen[0]), on_truth[1].min(seen[1]), on_truth[2].max(seen[0]), on_truth[3].max(seen[1])];
            }
            let [x0, y0, x1, y1] = on_truth;
            let half = zones::CAMERA_HALF;
            let on_picture = x0 < half[0] && x1 > -half[0] && y0 < half[1] && y1 > -half[1];
            assert!(!on_picture, "{name} (away {away}): seen on VRChat's picture, x {x0:.0}..{x1:.0} y {y0:.0}..{y1:.0}");
        }
    }
}

/// Astra, camera-layout-8 verify B: with the eyes nearly in the camera's plane (an eye 2 cm off it, just above the words), a corner's projection
/// stretched some 200 times and moved the words about 40 m. However near the plane the eyes are, from 0.5 mm to 5 cm off it, above, through
/// and under the words, under the picture and over the cluster, from either face, the words stay finite and within 70 cm of the camera (over the cluster, 31 cm, and at most 21 cm more).
#[test]
fn the_words_stay_near_the_camera_with_the_eyes_nearly_in_its_plane() {
    let unit = camera_track::PANEL_M / camera_track::PANEL_SIZE[0];
    let under = zones::in_units(Zone::CameraCaption);
    let mut over = [under];
    zones::caption_over_cluster(&mut over);
    for away in [false, true] {
        let mut camera = Plane { frame: at([0.0, 1.2, -0.5]), unit };
        if away {
            for row in &mut camera.frame.m {
                row[0] = -row[0];
                row[2] = -row[2];
            }
        }
        let middle = space::position(&camera.frame);
        for off_plane in [0.0005_f32, 0.002, 0.02, 0.05] {
            for height in [-0.4_f32, -0.25, -0.2, -0.19, -0.15, 0.0, 0.25, 0.3, 0.35, 0.4] {
                let head = at([0.05, 1.2 + height, -0.5 + off_plane]);
                for caption in [under, over[0]] {
                    let quad = camera_part_quad(&caption, &camera, None, &head, None);
                    let at = space::position(&quad.transform);
                    assert!(at.iter().all(|v| v.is_finite()), "away {away}, {off_plane} m off, {height} m: not a number");
                    let far = space::sub(at, middle);
                    let far = space::dot(far, far).sqrt();
                    assert!(far < 0.7, "away {away}, eyes {off_plane} m off the plane at {height} m: the words {far} m from the camera");
                }
            }
        }
    }
}

/// Astra, camera-layout-9 verify 3: past the stretch cut the whole move was dropped at once, so a small move of the eyes near the camera's plane
/// snapped the words back as far as 21 cm. With the move fading toward the cut, the eyes swept up and down in 0.5 mm steps 2 and 5 cm off the
/// plane move the words at most 1 cm a step, under the picture and over the cluster, from either face.
#[test]
fn the_words_never_snap_as_the_eyes_near_the_camera_plane() {
    let unit = camera_track::PANEL_M / camera_track::PANEL_SIZE[0];
    let under = zones::in_units(Zone::CameraCaption);
    let mut over = [under];
    zones::caption_over_cluster(&mut over);
    let mut worst = (0.0_f32, String::new());
    for away in [false, true] {
        let mut camera = Plane { frame: at([0.0, 1.2, -0.5]), unit };
        if away {
            for row in &mut camera.frame.m {
                row[0] = -row[0];
                row[2] = -row[2];
            }
        }
        for off_plane in [0.02_f32, 0.05] {
            for caption in [under, over[0]] {
                let mut last: Option<V3> = None;
                for step in 0..=1800 {
                    let height = -0.45 + step as f32 * 0.0005;
                    let quad = camera_part_quad(&caption, &camera, None, &at([0.05, 1.2 + height, -0.5 + off_plane]), None);
                    let now = space::position(&quad.transform);
                    if let Some(before) = last {
                        let d = space::sub(now, before);
                        let d = space::dot(d, d).sqrt();
                        if d > worst.0 {
                            worst = (d, format!("away {away}, {off_plane} m off, at {height:.4} m, caption y {:.0}", caption.rect.min.y));
                        }
                    }
                    last = Some(now);
                }
            }
        }
    }
    assert!(worst.0 < 0.01, "the words jumped {:.3} m in one 0.5 mm step ({})", worst.0, worst.1);
}
