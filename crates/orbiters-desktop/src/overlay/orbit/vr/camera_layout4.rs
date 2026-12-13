use super::super::{
    panels::{camera_cluster as cc, Action, Facts},
    Panel,
};
use super::*;
use orbiters_core::settings::CameraToolsOn as On;

fn at(p: V3) -> Matrix34 {
    space::offset(&Matrix34::IDENTITY, p)
}
fn panel(p: Placed) -> Panel {
    let mut panel = Panel::new(p, 1.0, 0, false);
    let facts = Facts { desktop: false, timer: 3, ..Default::default() };
    panel.items = cc::items(p.zone, panel.logical.x, panel.logical.y, &facts).unwrap();
    panel
}
fn targets(p: &Panel) -> Vec<(egui::Pos2, f32, Action)> {
    p.items.iter().filter_map(|i| cc::target(i).map(|(c, r)| (c, r, i.action))).collect()
}
fn point(q: &Quad, p: &Panel, c: egui::Pos2) -> V3 {
    space::apply(&q.transform, [(c.x / p.logical.x - 0.5) * q.width, (0.5 - c.y / p.logical.y) * q.height, 0.0])
}
fn make(zone: Zone, frame: Matrix34, u: f32) -> ((Quad, Placed), Panel) {
    let pl = zones::in_units(zone);
    let q = Quad { transform: frame, width: pl.rect.width() * u, height: pl.rect.height() * u };
    ((q, pl), panel(pl))
}

#[test]
fn camera_layout4_grazing_press_tracks_the_current_chip() {
    let (quad, panel) = make(Zone::CameraTimer, at([0., 1.7, -0.385]), 0.0007);
    let chips = targets(&panel);
    for angle in [75f32, 78., 80., 83., 85., 87., 88.] {
        let (s, c) = angle.to_radians().sin_cos();
        for direction in [[0., s, -c], [s, 0., -c], [-s, 0., -c]] {
            let mut lit = None;
            for &(centre, _, action) in &chips {
                let origin = space::sub(point(&quad.0, &panel, centre), space::scale(direction, 0.45));
                {
                    let pick = cluster_pick(&[quad], &[&panel], origin, direction, lit).unwrap();
                    assert_eq!(pick.1 .1, action, "{angle} degrees");
                }
                lit = Some((quad.1.zone, action));
            }
        }
    }
}

#[test]
fn camera_layout4_blind_edge_expires_after_one_frame() {
    let now = Instant::now();
    for missing in [None, Some([None, None])] {
        let mut hold = LaserHold::default();
        let hands = [Some((1, Matrix34::IDENTITY)), None];
        hold.step(Some([Some(Matrix34::IDENTITY), None]), hands, now);
        assert!(hold.step(missing, hands, now + Duration::from_micros(55_556))[0].is_none());
    }
}

fn clear_rect(eye: V3, xyz: V3, pose: &Matrix34, half: [f32; 2], pic: &Plane) -> bool {
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    // Enclose the entire painted disc in a square. Keep the original bounds for all forward intersections.
    let mut horizon = false;
    for x in [-half[0], half[0]] {
        for y in [-half[1], half[1]] {
            let at = space::add(xyz, space::rotate(pose, [x, y, 0.]));
            let n = space::axis(&pic.frame, 2);
            let d = space::sub(at, eye);
            let den = space::dot(d, n);
            let t = space::dot(space::sub(space::position(&pic.frame), eye), n) / den;
            if !(t.is_finite() && t > 0.) {
                // A ray parallel to or pointing away from the infinite picture
                // plane still has a well-defined direction in this eye.
                horizon = true;
                continue;
            }
            let p = space::apply(&space::inverse(&pic.frame), space::add(eye, space::scale(d, t)));
            for i in 0..2 {
                let u = p[i] / pic.unit;
                min[i] = min[i].min(u);
                max[i] = max[i].max(u);
            }
        }
    }
    let forward_clear = (0..2).any(|i| min[i] > zones::CAMERA_HALF[i] || max[i] < -zones::CAMERA_HALF[i]);
    forward_clear && (!horizon || super::camera_layout6::eye_clear(eye,xyz,pose,half,pic))
}
#[test]
fn camera_layout4_stereo_flights_clear_the_outline() {
    // Hand destinations are the hand's own layout, never moved out of the picture's view (batch 1213): a flight still keeps clear of it on
    // its way, and lands where the hand lays the button.
    stereo_flights();
}

fn stereo_flights() {
    let head = at([0., 1.60, 0.]);
    let u = camera_track::PANEL_M / camera_track::PANEL_SIZE[0];
    let eyes = [[-0.032, 1.60, 0.], [0.032, 1.60, 0.]];
    let mut checked = 0;
    let mut visible = 0;
    for (yaw, pitch) in [(0f32, 0f32), (28., 15.), (-30., -20.), (0., 35.)] {
        let (s, c) = yaw.to_radians().sin_cos();
        let (t, k) = pitch.to_radians().sin_cos();
        let right = [c, 0., -s];
        let up = [s * t, k, c * t];
        let pic = Plane { frame: space::from_axes(right, up, space::cross(right, up), [0., 1.2, -0.6]), unit: u };
        for grips in [
            [at([-0.45, 0.92, -0.35]), at([0.40, 0.95, -0.37])],
            [at([-0.35, 1.12, -0.46]), at([0.34, 1.14, -0.45])],
            [at([-0.30, 1.22, -0.50]), at([0.36, 1.17, -0.40])],
        ] {
            for (a, b) in [(On::LeftHand, On::Camera), (On::Camera, On::RightHand), (On::LeftHand, On::RightHand), (On::RightHand, On::LeftHand)] {
                let layout = |on: On| {
                    let hp = on.hand().and_then(|i| camera_hand_plane(&grips[i], &head, u));
                    if on.hand().is_some() {
                        assert!(hp.is_some());
                    }
                    camera_places(false, on)
                        .into_iter()
                        .filter(|p| {
                            p.zone.in_camera_cluster() && !matches!((on, p.zone), (On::LeftHand, Zone::CameraLeftHand) | (On::RightHand, Zone::CameraRightHand))
                        })
                        .map(|p| {
                            // Raw, potentially occluded wrist endpoints: where the hand lays them.
                            let q = camera_part_quad(&p, &pic, hp.as_ref(), &head, Some(eyes));
                            if let Some(hand) = hp.as_ref() {
                                assert_eq!(q.transform, hand.camera_quad(&p).transform, "{:?} on {on:?} moved off the hand's layout", p.zone);
                            }
                            (p.zone, (q,p))
                        })
                        .collect::<HashMap<_, _>>()
                };
                let before = layout(a);
                let after = layout(b);
                let seen = before.iter().map(|(z, (q, _))| (*z, q.transform)).collect();
                let flights = flights_for(&seen, 0.);

                for (zone, (quad, placed)) in &after {
                    let flight = &flights[zone];
                    let mut p = panel(*placed);
                    let mut facts = Facts { desktop: false, timer: 3, ..Default::default() };
                    facts.camera.tools_on = b;
                    p.items = cc::items(*zone, p.logical.x, p.logical.y, &facts).unwrap();
                    for frame in 0..31 {
                        let mut flights = HashMap::from([(*zone, *flight)]);
                        let mut springs = HashMap::new();
                        let placement = camera_placing(
                            *zone,
                            placed,
                            quad,
                            true,
                            u,
                            &mut springs,
                            &mut flights,
                            frame as f32 / 72.,
                            1. / 72.,
                            Aimed::default(),
                            b == On::Camera,
                            Some((&pic, eyes)),
                        );
                        let shown = seen_at(*quad,&placement,true);
                        assert!(shown.width > 0. && shown.height > 0.);
                        // A flight from or to a place the hand holds in the picture's view goes straight (batch 1213): only one between clear ends is promised clear.
                        let path = super::PicturePath::new(&pic, eyes, quad);
                        let landing_clear = path.beyond(&flight.from) && (b == On::Camera || path.beyond(&quad.transform));
                        if flights.contains_key(zone) && landing_clear || !flights.contains_key(zone) && b == On::Camera {
                            assert!(super::camera_layout6::stereo_clear(&shown,&pic,eyes),
                                "{zone:?} binocular silhouette in {a:?} -> {b:?} frame {frame}");
                        } else if !flights.contains_key(zone) {
                            // Landed above a hand: exactly the hand's layout, wherever the hand holds it.
                            assert_eq!(shown.transform, quad.transform, "{zone:?} at rest on {b:?} frame {frame}");
                        }
                        let pose = match placement {
                            Placing::At(pose) if flights.contains_key(zone) && landing_clear => pose,
                            _ => continue,
                        };
                        visible += 1;
                        for eye in eyes {
                            assert!(
                                clear_rect(eye, space::position(&pose), &pose, [quad.width / 2., quad.height / 2.], &pic),
                                "{zone:?} full quad in {a:?} -> {b:?} frame {frame} yaw {yaw} pitch {pitch} grip {:?} eye {eye:?} pose {pose:?}", grips.map(|g| space::position(&g))
                            );
                        }
                        for (centre, radius, _) in targets(&p) {
                            let local = [(centre.x / p.logical.x - 0.5) * quad.width, (0.5 - centre.y / p.logical.y) * quad.height, 0.];
                            let rad = radius * quad.width / p.logical.x;
                            for eye in eyes {
                                if clear_rect(eye, space::apply(&flight.from, local), &flight.from, [rad; 2], &pic)
                                    && clear_rect(eye, space::apply(&quad.transform, local), &quad.transform, [rad; 2], &pic)
                                {
                                    checked += 1;
                                    assert!(clear_rect(eye, space::apply(&pose, local), &pose, [rad; 2], &pic), "{zone:?} {a:?} -> {b:?} frame {frame}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 1000 && visible > 1000);
}

#[test]
fn camera_layout4_missing_tip_requires_current_controller_agreement() {
    let now = Instant::now();
    for current in
        [None, Some((2, Matrix34::IDENTITY)), Some((1, at([0.004, 0., 0.]))), Some((1, space::from_axes([0., 0., 1.], [0., 1., 0.], [-1., 0., 0.], [0.; 3])))]
    {
        let mut hold = LaserHold::default();
        hold.step(Some([Some(Matrix34::IDENTITY), None]), [Some((1, Matrix34::IDENTITY)), None], now);
        assert!(hold.step(None, [current, None], now + Duration::from_millis(10))[0].is_none());
    }
}
#[test]
fn camera_layout4_carried_camera_uses_the_same_visible_face_for_a_down() {
    let u = 0.0007;
    let cam = Plane { frame: at([0., 1.4, -0.5]), unit: u };
    let tp = zones::in_units(Zone::CameraTimer);
    let lp = zones::in_units(Zone::CameraLength);
    let qs = [(cam.camera_quad(&tp), tp), (cam.camera_quad(&lp), lp)];
    let timer = panel(tp);
    let length = panel(lp);
    let refs = [&timer, &length];
    for (src, i, dst, j) in [(0usize, 0usize, 0usize, 2usize), (1, 1, 0, 1)] {
        let pa = targets(refs[src])[i];
        let pb = targets(refs[dst])[j];
        let a = point(&qs[src].0, refs[src], pa.0);
        let b = point(&qs[dst].0, refs[dst], pb.0);
        let xy = space::sub(b, a);
        let span = space::length(xy);
        let xy = space::unit(xy).unwrap();
        for degrees in [75f32, 80., 85., 88.] {
            let (s, c) = degrees.to_radians().sin_cos();
            let d = [xy[0] * s, xy[1] * s, -c];
            let o = space::sub(a, space::scale(d, 0.5));
            let (_, lit) = cluster_pick(&qs, &refs, o, d, None).unwrap();
            let dz = span * c / s;
            let mut carried = qs;
            for (q, _) in &mut carried {
                q.transform.m[2][3] -= dz
            }
            assert_eq!(cluster_pick(&carried, &refs, o, d, None).unwrap().1 .1, pb.2, "the next spring pose really would put a different chip on the ray");
            for ((q, _), (shown, _)) in carried.iter_mut().zip(qs) {
                let sent = Sent1 {
                    transform: Told(Some(shown.transform)),
                    width: Told(Some(shown.width)),
                    shown: Told(Some(true)),
                    alpha: Told(Some(1.)),
                    ..Default::default()
                };
                let mut placing = Placing::Room;
                submitted_on_edge(q, &mut placing, Some(&sent));
                *q = seen_at(*q, &placing, true);
            }
            let (_, edge) = cluster_pick(&carried, &refs, o, d, Some(lit)).unwrap();
            assert_eq!(lit.1, pa.2);
            assert_eq!(edge, lit, "the submitted pose remains painted and pressable throughout the down frame");
        }
    }
}

#[test]
fn camera_layout4_front_paint_wins_over_the_previous_face_and_its_padding() {
    let (a, pa) = make(Zone::CameraTimer, at([0., 1.7, -0.385]), 0.0007);
    let (b, pb) = make(Zone::CameraLength, at([0., 1.7, -0.392]), 0.0007);
    let (ca, radius, timer) = targets(&pa)[0];
    let (cb, _, quality) = targets(&pb)[0];
    for angle in [75f32, 80., 85., 88.] {
        let (s, c) = angle.to_radians().sin_cos();
        for d in [[0., s, -c], [s, 0., -c]] {
            for gap in [0., radius + 2.] {
                let front = point(&a.0, &pa, ca + egui::vec2(gap, 0.));
                let origin = space::sub(front, space::scale(d, 0.45));
                let shift = space::sub(space::add(front, space::scale(d, 0.007 / c)), point(&b.0, &pb, cb));
                let mut rear = b;
                for (row, value) in rear.0.transform.m.iter_mut().zip(shift) {
                    row[3] += value;
                }
                let expected = if gap == 0. { timer } else { quality };
                for previous in [None, Some((a.1.zone, timer)), Some((b.1.zone, quality))] {
                    assert_eq!(cluster_pick(&[a, rear], &[&pa, &pb], origin, d, previous).unwrap().1 .1, expected);
                }
            }
        }
    }
}

#[test]
fn camera_layout4_squeeze_slip_keeps_the_chip_only_after_a_settled_aim() {
    let (q, p) = make(Zone::CameraTimer, at([0., 1.4, -0.5]), 0.0007);
    let chips = targets(&p);
    let (c, radius, action) = chips[0];
    let chip = (q.1.zone, action);
    let next = (q.1.zone, chips[1].2);
    let now = Instant::now();
    for ms in [30u64, 55, 80] {
        for radii in [1., 2., 3.] {
            let mut squeeze = chip_squeeze::Squeeze::default();
            let step = |ms| now + Duration::from_millis(ms);
            for t in [0, 14, 28, 42] {
                assert_eq!(squeeze.step(step(t), Some(chip), Some(0.)), None);
            }
            assert_eq!(squeeze.step(step(56), Some(chip), Some(0.17)), Some(chip));
            // Move outward from the arc, past the painted chip and band. No
            // passive hit or new click at this point would choose the chip.
            let spot = c - egui::vec2(0., radius * (1. + radii));
            let origin = space::add(point(&q.0, &p, spot), [0., 0., 0.4]);
            let tip = at(origin);
            assert!(cluster_pick(&[q], &[&p], origin, [0., 0., -1.], None).is_none());
            let captured = squeeze.step(step(56 + ms), None, Some(0.9)).unwrap();
            let (_, uv, _) = chip_squeeze::continuation(captured, &[q], &[&p], &tip).unwrap();
            assert_eq!(p.items[super::super::panels::hit(&p.items, p.to_logical(uv)).unwrap()].action, action);
            assert_eq!(squeeze.step(step(56 + ms + 1), Some(next), Some(0.95)), None);
            assert_eq!(squeeze.step(step(56 + ms + 2), None, Some(0.95)), None, "old chip cannot return after crossing its neighbour");
        }
    }

    for delay in [30u64, 55, 80] {
        let mut squeeze = chip_squeeze::Squeeze::default();
        for t in [0, 14, 28, 42] {
            squeeze.step(now + Duration::from_millis(t), Some(chip), Some(0.));
        }
        for t in (14..delay).step_by(14) {
            let at = now + Duration::from_millis(42 + t);
            assert_eq!(squeeze.step(at, None, Some(0.)), None, "no passive highlight off the paint");
            assert_eq!(squeeze.waiting(at), Some(chip), "keep the existing override ready");
        }
        let down = now + Duration::from_millis(42 + delay);
        assert_eq!(squeeze.step(down, None, Some(0.85)), Some(chip), "squeeze begins after slipping off");
    }
    let mut squeeze = chip_squeeze::Squeeze::default();
    for t in [0, 14, 28, 42] {
        squeeze.step(now + Duration::from_millis(t), Some(chip), Some(0.));
    }
    assert_eq!(squeeze.step(now + Duration::from_millis(56), None, Some(0.2)), Some(chip));
    assert_eq!(squeeze.step(now + Duration::from_millis(128), None, Some(0.9)), None, "over 85 ms off clears the capture");
    let mut squeeze = chip_squeeze::Squeeze::default();
    squeeze.step(now, Some(chip), Some(0.));
    assert_eq!(squeeze.step(now + Duration::from_millis(14), None, Some(0.2)), None, "a passing hover cannot capture");
}

#[test]
fn camera_layout4_squeezing_onto_a_neighbour_selects_the_neighbour_on_click() {
    let (q, p) = make(Zone::CameraTimer, at([0., 1.4, -0.5]), 0.0007);
    let chips = targets(&p);
    let held = (q.1.zone, chips[0].2);
    let next = (q.1.zone, chips[1].2);
    let start = Instant::now();
    for switch_ms in [0u64, 14, 42] {
        let mut squeeze = chip_squeeze::Squeeze::default();
        for t in [0, 14, 28, 42] {
            squeeze.step(start + Duration::from_millis(t), Some(held), Some(0.));
        }
        assert_eq!(squeeze.step(start + Duration::from_millis(56), Some(held), Some(0.2)), Some(held));
        let origin = space::add(point(&q.0, &p, chips[1].0), [0., 0., 0.4]);
        let geometric = cluster_pick(&[q], &[&p], origin, [0., 0., -1.], Some(held)).unwrap().1;
        let captured = squeeze.step(start + Duration::from_millis(70 + switch_ms), Some(geometric), Some(0.9));
        assert_eq!(captured.unwrap_or(geometric), next);
    }
}

#[test]
fn camera_layout4_x_only_closes_on_a_witnessed_scene_press() {
    use super::super::block::{CameraTrigger, TriggerSample};
    let epoch = Instant::now();
    let sample = |down, blocked: bool| Some(TriggerSample { down, since: blocked.then_some(epoch), changed_after_block: false });
    let mut trigger = CameraTrigger::default();
    assert!(!trigger.scene_press(sample(false, false)));
    assert!(!trigger.scene_press(sample(false, true)));
    trigger.read(true, sample(false, true));
    assert!(!trigger.scene_press(sample(true, true)));
    assert_eq!(trigger.read(true, sample(true, true)), (true, true));
    // Sweeping across X while held and losing the override cannot synthesize a click.
    assert!(!trigger.scene_press(sample(true, false)));
    assert!(!trigger.scene_press(sample(false, false)));
    assert!(trigger.scene_press(sample(true, false)));
    assert_eq!(trigger.read(true, sample(true, true)), (true, false));
    assert!(!trigger.scene_press(sample(true, false)));
    trigger.scene_press(sample(false, false));
    trigger.scene_press(None);
    assert!(!trigger.scene_press(sample(true, false)));
}

/// Batch 1213, item 4 (the owner: "when I switch the overlay to the right or left hand, the layout changes depending on the position of my
/// hand ... it's horrible to have the buttons jump everywhere when I'm just slightly moving my hand around"): above either hand, the hand
/// moved by a centimetre at a time across VRChat's picture as both eyes see it, and turned a little, every button lies where the hand's one
/// layout puts it, in the hand's plane, frame after frame: none pushed out of the picture's view on its own, none on a spring of its own.
#[test]
fn camera_layout4_hand_layout_is_rigid_on_the_hand() {
    let head = at([0., 1.60, 0.]);
    let u = camera_track::PANEL_M / camera_track::PANEL_SIZE[0];
    let pic = Plane { frame: at([0., 1.2, -0.6]), unit: u };
    let eyes = [[-0.032, 1.60, 0.], [0.032, 1.60, 0.]];
    for on in [On::LeftHand, On::RightHand] {
        let places: Vec<Placed> = camera_places(false, on).into_iter().filter(|p| on_the_hand(p.zone)).collect();
        let mut springs = HashMap::new();
        let mut moved = 0;
        // From beside the picture, across it, to its other side: where the old mount switched docks and pushed buttons aside.
        for step in 0..=70 {
            let x = -0.35 + step as f32 * 0.01;
            let (s, c) = (step as f32 * 0.4f32).to_radians().sin_cos();
            let grip = space::from_axes([c, 0., -s], [0., 1., 0.], [s, 0., c], [x, 1.0 + 0.002 * (step % 3) as f32, -0.45]);
            let hand = camera_hand_plane(&grip, &head, u).unwrap();
            let back = space::inverse(&hand.frame);
            for p in &places {
                let q = camera_part_quad(p, &pic, Some(&hand), &head, Some(eyes));
                let laid = hand.camera_quad(p);
                let local = space::compose(&back, &q.transform);
                let meant = space::compose(&back, &laid.transform);
                let off = space::length(space::sub(space::position(&local), space::position(&meant)));
                assert!(off < 1e-5, "{on:?} {:?} {off} m off the hand's layout at x {x}", p.zone);
                let shown = camera_placing(p.zone, p, &q, true, u, &mut springs, &mut HashMap::new(), step as f32 / 72., 1. / 72., Aimed::default(), false, Some((&pic, eyes)));
                let shown = seen_at(q, &shown, true);
                let drift = space::length(space::sub(space::position(&shown.transform), space::position(&laid.transform)));
                assert!(drift < 1e-5, "{on:?} {:?} shown {drift} m off the hand's layout at x {x}", p.zone);
                if step > 0 {
                    moved += 1;
                }
            }
        }
        assert!(moved > 500);
    }
}
