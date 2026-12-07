//! Session 1207g on c8ad4498. The recorder kept the down rays, the jittered
//! aim point, distance to the live centre and periodic full parts snapshots.
//! It did not persist every UDP centre. The chip reconstruction below uses
//! the measured distance, with both signs of the unobserved short-axis error.
use super::super::{
    Panel,
    panels::{Action, Facts, camera_cluster as cc},
};
use super::*;
use orbiters_core::settings::CameraToolsOn as On;

#[derive(serde::Deserialize)]
struct Down {
    scenario: String,
    down: f64,
    zone: String,
    action: String,
    aim: V3,
    script: [V3; 2],
    edge: [V3; 2],
    miss: f32,
    radius: f32,
    camera: [[f32; 4]; 3],
    head: [[f32; 4]; 3],
    wrist: V3,
    more: bool,
}

fn records() -> Vec<Down> {
    serde_json::from_str(include_str!("fixtures/session_1207g.json")).unwrap()
}

fn pose(x: V3) -> Matrix34 {
    space::offset(&Matrix34::IDENTITY, x)
}

fn configured(placed: Placed, on: On, more: bool) -> Panel {
    let mut p = Panel::new(placed, 1., 0, false);
    let mut facts = Facts { desktop: false, timer: 3, ..Default::default() };
    facts.camera.tools_on = on;
    facts.camera.more = more;
    p.items = cc::items(placed.zone, p.logical.x, p.logical.y, &facts).unwrap();
    p
}

fn target(p: &Panel, action: &str) -> (Action, egui::Pos2, f32) {
    p.items
        .iter()
        .find_map(|i| {
            let (c, r) = cc::target(i)?;
            (format!("{:?}", i.action) == action).then_some((i.action, c, r))
        })
        .unwrap()
}

fn place_target(q: &mut Quad, p: &Panel, c: egui::Pos2, world: V3) {
    let offset = [(c.x / p.logical.x - 0.5) * q.width, (0.5 - c.y / p.logical.y) * q.height, 0.];
    let actual = space::apply(&q.transform, offset);
    for (row, d) in q.transform.m.iter_mut().zip(space::sub(world, actual)) {
        row[3] += d;
    }
}

// Two disjoint angular silhouettes have a separating plane through the eye
// and an edge of either quad. This checks the actual corners independently of
// the production path planner, including eyes on either side of the panel.
pub(super) fn eye_clear(eye: V3, center: V3, pose: &Matrix34, half: [f32; 2], picture: &Plane) -> bool {
    fn corners(center: V3, pose: &Matrix34, [w, h]: [f32; 2], eye: V3) -> [V3; 4] {
        let rel = space::sub(center, eye);
        [[-w, -h, 0.], [w, -h, 0.], [w, h, 0.], [-w, h, 0.]].map(|p| space::add(rel, space::rotate(pose, p)))
    }
    let camera = corners(space::position(&picture.frame), &picture.frame, zones::CAMERA_HALF.map(|x| x * picture.unit), eye);
    let part = corners(center, pose, half, eye);
    [(part, camera), (camera, part)].into_iter().any(|(a, b)| {
        (0..4).any(|i| {
            let Some(n) = space::unit(space::cross(a[i], a[(i + 1) % 4])) else { return false };
            let sign = space::dot(n, a[(i + 2) % 4]).signum();
            b.iter().all(|v| space::dot(n, *v) * sign < 0.)
        })
    })
}

pub(super) fn stereo_clear(q: &Quad, picture: &Plane, eyes: [V3; 2]) -> bool {
    eyes.into_iter().all(|eye| eye_clear(eye, space::position(&q.transform), &q.transform, [q.width / 2., q.height / 2.], picture))
}

#[test]
fn camera_session_1207g_moving_chip_rays_acquire_before_the_down() {
    let mut n = 0;
    for r in records().into_iter().filter(|r| r.scenario == "chips") {
        let zone = if r.zone == "CameraTimer" { Zone::CameraTimer } else { Zone::CameraLength };
        let pl = zones::in_units(zone);
        let panel = configured(pl, On::Camera, r.more);
        let (action, c, radius) = target(&panel, &r.action);
        let camera = Plane { frame: Matrix34 { m: r.camera }, unit: r.radius / radius };
        let base = camera.camera_quad_facing(&pl, &Matrix34 { m: r.head });
        let (o, d) = (r.script[0], space::unit(r.script[1]).unwrap());
        let perpendicular = space::unit(space::cross(d, space::cross(space::axis(&base.transform, 2), d))).unwrap();
        for sign in [-1., 1.] {
            let mut q = base;
            place_target(&mut q, &panel, c, space::add(r.aim, space::scale(perpendicular, sign * r.miss)));
            let held = camera_aim(&[(q, pl)], &[&panel], o, d, None).map(|p| p.1);
            assert_eq!(held, Some((zone, action)), "initial aim {}", r.down);
            let edge = camera_aim(&[(q, pl)], &[&panel], r.edge[0], space::unit(r.edge[1]).unwrap(), held);
            assert_eq!(edge.map(|p| p.1), held, "app down {}", r.down);
            // Start the hand free, as in all nine failed edges. The earlier
            // aim must install and witness the override before the app down.
            use super::super::block::{CameraTrigger, TriggerSample, route_camera_triggers};
            let mut owners = [CameraTrigger::default(); 2];
            let mut blocked = [false; 2];
            let enabled = Instant::now();
            let read = |down, since| [None, Some(TriggerSample { down, since, changed_after_block: false })];
            route_camera_triggers(
                &mut owners,
                [false, true],
                |_| (held.is_some(), false),
                [false; 2],
                &mut blocked,
                read(false, None),
                |block| {
                    assert!(block[1]);
                    read(false, Some(enabled))
                },
            );
            assert!(blocked[1]);
            let active = blocked;
            let downs = route_camera_triggers(
                &mut owners,
                [false, true],
                |_| (edge.is_some(), false),
                active,
                &mut blocked,
                read(true, Some(enabled)),
                |_| panic!("override dropped before the click"),
            );
            assert_eq!(downs[1], (true, true));
            assert!(owners[1].captured() && blocked[1]);
        }
        n += 1;
    }
    assert_eq!(n, 9);
}

#[test]
fn camera_session_1207g_other_wrist_stays_reachable_in_both_eye_views() {
    let mut n = 0;
    let mut side = None;
    for r in records().into_iter().filter(|r| r.scenario != "chips") {
        let head = Matrix34 { m: r.head };
        let camera = Plane { frame: Matrix34 { m: r.camera }, unit: camera_track::PANEL_M / camera_track::PANEL_SIZE[0] };
        let eyes = [-0.032, 0.032].map(|x| space::apply(&head, [x, 0., 0.]));
        let places = camera_places(false, On::RightHand);
        let nominal = camera_hand_plane(&pose(r.wrist), &head, camera.unit).unwrap();
        let hand = flight_path::hand_mount(nominal, &camera, eyes, &places, &mut side);
        let attachment = flight_path::wrist_dock(nominal, &places, side.unwrap().dock);
        let shift = space::length(space::sub(space::position(&attachment.frame), space::position(&hand.frame)));
        assert!(shift <= CAMERA_OVER_HAND_M, "{} mount correction {shift} m", r.down);
        for pl in places.iter().filter(|p| on_the_hand(p.zone)) {
            let q = hand.camera_quad(pl);
            assert!(stereo_clear(&q, &camera, eyes), "{} {:?}", r.down, pl.zone);
            if !matches!(pl.zone, Zone::CameraLeftHand | Zone::CameraReposition) {
                continue;
            }
            let p = configured(*pl, On::RightHand, r.more);
            let (action, c, _) = target(&p, if pl.zone == Zone::CameraLeftHand { "CameraToolsOn(LeftHand)" } else { "CameraToolsOn(Camera)" });
            let middle = space::apply(&q.transform, [(c.x / p.logical.x - 0.5) * q.width, (0.5 - c.y / p.logical.y) * q.height, 0.]);
            let sent =
                Sent1 { transform: Told(Some(q.transform)), width: Told(Some(q.width)), shown: Told(Some(true)), alpha: Told(Some(1.)), ..Default::default() };
            // The camera is still moving. SteamVR shows the acknowledged wrist target.
            let pending = Quad { transform: pose(r.aim), ..q };
            let shown = presented_camera_quad(pending, Some(&sent), true);
            let origin = r.edge[0];
            let d = space::unit(space::sub(middle, origin)).unwrap();
            assert_eq!(camera_aim(&[(shown, *pl)], &[&p], origin, d, None).map(|p| p.1), Some((pl.zone, action)));
        }
        n += 1;
    }
    assert_eq!(n, 9);
}

#[test]
fn camera_acquired_rim_filters_shake_without_holding_a_neighbour() {
    let pl = zones::in_units(Zone::CameraTimer);
    let p = configured(pl, On::Camera, false);
    let plane = Plane { frame: Matrix34::IDENTITY, unit: 0.0007 };
    let q = plane.camera_quad(&pl);
    let (a, c, r) = target(&p, "PictureTimerSet(3)");
    let (b, next, _) = target(&p, "PictureTimerSet(5)");
    for angle in [75_f32, 80., 85., 88.] {
        let (s, k) = angle.to_radians().sin_cos();
        for d in [[0., s, -k], [s, 0., -k]] {
            let at = |c: egui::Pos2| space::apply(&q.transform, [(c.x / p.logical.x - 0.5) * q.width, (0.5 - c.y / p.logical.y) * q.height, 0.]);
            let minor = space::unit(space::cross(d, space::cross(space::axis(&q.transform, 2), d))).unwrap();
            let origin = space::sub(at(c), space::scale(d, 0.5));
            let outward = if space::dot(minor, space::sub(at(next), at(c))) > 0. { -1. } else { 1. };
            let fringe = space::add(origin, space::scale(minor, outward * (r * k + 4.) * plane.unit));
            assert_eq!(camera_aim(&[(q, pl)], &[&p], fringe, d, None).map(|p| p.1.1), Some(a));
            let neighbour = space::sub(at(next), space::scale(d, 0.5));
            assert_eq!(camera_aim(&[(q, pl)], &[&p], neighbour, d, Some((pl.zone, a))).map(|p| p.1.1), Some(b));
        }
    }
}

#[test]
fn camera_session_1207g_placement_flights_stay_visible() {
    for r in records().into_iter().filter(|r| r.scenario == "placements") {
        let head = Matrix34 { m: r.head };
        let camera = Plane { frame: Matrix34 { m: r.camera }, unit: camera_track::PANEL_M / camera_track::PANEL_SIZE[0] };
        let eyes = [-0.032, 0.032].map(|x| space::apply(&head, [x, 0., 0.]));
        let places = camera_places(false, On::RightHand);
        let raw = camera_hand_plane(&pose(r.wrist), &head, camera.unit).unwrap();
        let hand = flight_path::hand_mount(raw, &camera, eyes, &places, &mut None);
        for pl in places.iter().filter(|p| p.zone.in_camera_cluster()) {
            let zone = pl.zone;
            let source = camera_part_quad(&zones::in_units(zone), &camera, None, &head, Some(eyes));
            let q = camera_part_quad(pl, &camera, Some(&hand), &head, Some(eyes));
            let mut flights = HashMap::from([(zone, Flight { from: source.transform, start: 0. })]);
            let mut jelly = HashMap::new();
            for frame in 0..=20 {
                let t = frame as f32 / 72.;
                let placement =
                    camera_placing(zone, pl, &q, true, camera.unit, &mut jelly, &mut flights, t, 1. / 72., Aimed::default(), false, Some((&camera, eyes)));
                let shown = seen_at(q, &placement, true);
                assert!(shown.width > 0. && shown.height > 0., "{} {zone:?} frame {frame}", r.down);
                assert!(stereo_clear(&shown, &camera, eyes), "{} {zone:?} frame {frame}", r.down);
                let travel = space::length(space::sub(space::position(&shown.transform), space::position(&source.transform)));
                let direct = space::length(space::sub(space::position(&q.transform), space::position(&source.transform)));
                assert!(travel <= direct + camera_track::PANEL_M, "{} {zone:?} took {travel} m for {direct} m", r.down);
            }
        }
    }
}

#[test]
fn camera_silhouette_at_the_projection_horizon_is_clear_but_an_overlap_fails() {
    // camera_layout4_stereo_flights_clear_the_outline, camera to the right
    // wrist, frame 12. One left-eye corner projected at t = -69.
    let (sy, cy) = 28_f32.to_radians().sin_cos();
    let (sp, cp) = 15_f32.to_radians().sin_cos();
    let right = [cy, 0., -sy];
    let up = [sy * sp, cp, cy * sp];
    let pic = Plane { frame: space::from_axes(right, up, space::cross(right, up), [0., 1.2, -0.6]), unit: camera_track::PANEL_M / camera_track::PANEL_SIZE[0] };
    let eyes = [[-0.032, 1.6, 0.], [0.032, 1.6, 0.]];
    let q = Quad {
        transform: Matrix34 {
            m: [
                [0.99922234, 0.02520944, 0.030315943, 0.40436947],
                [-0.032393236, 0.963233, 0.26670724, 1.2259152],
                [-0.022477772, -0.2674819, 0.96330065, -0.36573938],
            ],
        },
        width: 72. * pic.unit,
        height: 66. * pic.unit,
    };
    let n = space::axis(&pic.frame, 2);
    let far_corner = space::apply(&q.transform, [q.width / 2., -q.height / 2., 0.]);
    let t = space::dot(space::sub(space::position(&pic.frame), eyes[0]), n) / space::dot(space::sub(far_corner, eyes[0]), n);
    assert!(t < 0.);
    assert!(stereo_clear(&q, &pic, eyes));
    let crossing = Quad { transform: space::offset(&pic.frame, [0., 0., 0.025]), ..q };
    for eye in eyes {
        assert!(!eye_clear(eye, space::position(&crossing.transform), &crossing.transform, [q.width / 2., q.height / 2.], &pic));
    }
}

#[test]
fn camera_hover_is_painted_at_the_pose_its_down_will_read() {
    struct Overlay(std::cell::Cell<usize>);
    impl Tell for Overlay {
        fn width(&self, _: u64, _: f32) -> Result<(), i32> {
            panic!("width already submitted")
        }
        fn alpha(&self, _: u64, _: f32) -> Result<(), i32> {
            panic!("hover changes no opacity")
        }
        fn show(&self, _: u64) -> Result<(), i32> {
            panic!("already visible")
        }
        fn hide(&self, _: u64) -> Result<(), i32> {
            panic!("already visible")
        }
        fn transform(&self, _: u64, _: &Matrix34) -> Result<(), i32> {
            self.0.set(self.0.get() + 1);
            Ok(())
        }
    }
    let overlay = Overlay(std::cell::Cell::new(0));
    let pl = zones::in_units(Zone::CameraTimer);
    let p = configured(pl, On::Camera, false);
    let q = Plane { frame: Matrix34::IDENTITY, unit: 0.0007 }.camera_quad(&pl);
    let point = |c: egui::Pos2| space::apply(&q.transform, [(c.x / p.logical.x - 0.5) * q.width, (0.5 - c.y / p.logical.y) * q.height, 0.]);
    let (a, ca, _) = target(&p, "PictureTimerSet(3)");
    let (b, cb, _) = target(&p, "PictureTimerSet(10)");
    let delta = space::sub(point(cb), point(ca));
    let (sin, cos) = 88_f32.to_radians().sin_cos();
    let xy = space::unit(delta).unwrap();
    let ray = [xy[0] * sin, xy[1] * sin, -cos];
    let origin = space::sub(point(ca), space::scale(ray, 0.5));
    let pick = |q| camera_aim(&[(q, pl)], &[&p], origin, ray, None).unwrap().1.1;
    assert_eq!(pick(q), a);
    let mut next = q;
    next.transform.m[2][3] -= space::length(delta) * cos / sin;
    let mut sent = Sent1 { handle: 1, transform: Told(Some(q.transform)), width: Told(Some(q.width)), alpha: Told(Some(1.)), shown: Told(Some(true)) };
    let hover = camera_input_quad(&overlay, next, &Placing::Room, Some(&mut sent), true);
    assert_eq!(pick(hover), b);
    sent.geometry(&overlay, next.width, next.transform); // the paint's submission
    assert_eq!(overlay.0.get(), 1);
    let mut down = q;
    let mut placement = Placing::Room;
    submitted_on_edge(&mut down, &mut placement, Some(&sent));
    let at_down = camera_input_quad(&overlay, down, &placement, Some(&mut sent), true);
    assert_eq!(pick(at_down), pick(hover));
    assert_eq!(overlay.0.get(), 1);
}
