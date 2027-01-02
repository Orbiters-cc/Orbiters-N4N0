use super::*;

/// A part `w` by `h` metres, upright before the person at (x, y, -0.5), its face towards them.
fn face(key: u8, x: f32, y: f32, z: f32, w: f32, h: f32) -> Face<u8> {
    let mut transform = Matrix34::IDENTITY;
    (transform.m[0][3], transform.m[1][3], transform.m[2][3]) = (x, y, z);
    Face { key, quad: Quad { transform, width: w, height: h }, keys: false }
}

fn page() -> Face<u8> {
    face(1, 0.0, 1.3, -0.5, 0.8, 0.45)
}

/// The turns of a finger that goes from point to point, `pace` metres a turn: what it was at, at each.
fn go(finger: &mut Finger<u8>, faces: &[Face<u8>], points: &[V3], pace: f32) -> Vec<Option<Touch<u8>>> {
    let mut out = Vec::new();
    for pair in points.windows(2) {
        let way = space::sub(pair[1], pair[0]);
        let n = (space::length(way) / pace).ceil().max(1.0) as usize;
        for i in 0..=n {
            out.push(finger.step(Some(space::add(pair[0], space::scale(way, i as f32 / n as f32))), None, faces));
        }
    }
    out
}

fn presses(turns: &[Option<Touch<u8>>]) -> usize {
    let mut was = false;
    turns.iter().filter(|t| std::mem::replace(&mut was, t.is_some_and(|t| t.down)) != was && was).count()
}

#[test]
fn a_finger_through_the_face_presses_once_and_lets_go_on_its_way_back() {
    for pace in [0.002, 0.008, 0.016, 0.03] {
        let mut finger = Finger::default();
        let turns = go(&mut finger, &[page()], &[[0.1, 1.35, -0.3], [0.1, 1.35, -0.52], [0.1, 1.35, -0.3]], pace);
        assert_eq!(presses(&turns), 1, "{pace} m a turn");
        let first = turns.iter().position(|t| t.is_some()).unwrap();
        assert!(!turns[first].unwrap().down, "it is seen at the part before it presses");
        let at = turns[first].unwrap().gap;
        assert!(at <= HOVER_M && at > HOVER_M - pace - 0.001, "{at}");
        let down: Vec<f32> = turns.iter().flatten().filter(|t| t.down).map(|t| t.gap).collect();
        assert!(down[0] <= 0.0, "pressed at the face: {}", down[0]);
        assert!(down.iter().all(|g| *g < RELEASE_M));
        assert!(turns.last().unwrap().is_none(), "away again");
        // The ray goes straight into the face where the finger is.
        let (from, way) = space::ray(&turns[first].unwrap().ray);
        let hit = page().quad.hit(from, way, 0.0).unwrap();
        assert!((hit.point[0] - 0.1).abs() < 1e-4 && (hit.point[1] - 1.35).abs() < 1e-4 && (hit.distance - RAY_M).abs() < 1e-4);
    }
}

#[test]
fn a_trembling_finger_at_the_face_presses_once() {
    let mut finger = Finger::default();
    let mut turns = go(&mut finger, &[page()], &[[0.0, 1.3, -0.44], [0.0, 1.3, -0.501]], 0.006);
    for i in 0..60 {
        let z = -0.5 + if i % 2 == 0 { 0.005 } else { -0.003 };
        turns.push(finger.step(Some([0.0, 1.3, z]), None, &[page()]));
    }
    assert_eq!(presses(&turns), 1);
}

#[test]
fn from_behind_from_beside_and_along_it_nothing_is_pressed() {
    let at = |points: &[V3]| presses(&go(&mut Finger::default(), &[page()], points, 0.01));
    assert_eq!(at(&[[0.0, 1.3, -0.7], [0.0, 1.3, -0.2]]), 0, "from behind");
    assert_eq!(at(&[[0.6, 1.3, -0.52], [0.0, 1.3, -0.52], [0.0, 1.3, -0.3]]), 0, "from beside, past its face");
    assert_eq!(at(&[[0.6, 1.3, -0.52], [0.0, 1.3, -0.52], [0.0, 1.3, -0.495], [0.0, 1.3, -0.52]]), 0, "and not once it is nearly out");
    assert_eq!(at(&[[-0.35, 1.3, -0.48], [0.35, 1.3, -0.52]]), 0, "a sweep along it");
    // Out in front, then in: a touch as any.
    assert_eq!(at(&[[0.6, 1.3, -0.52], [0.0, 1.3, -0.52], [0.0, 1.3, -0.47], [0.0, 1.3, -0.52]]), 1);
    // A hand that goes through it altogether does not hold it.
    let mut finger = Finger::default();
    let turns = go(&mut finger, &[page()], &[[0.0, 1.3, -0.3], [0.0, 1.3, -0.8]], 0.01);
    assert!(turns.last().unwrap().is_none());
}

/// Two fingers at the pace of a fast typist: every key once, without having to come out in front of the keys' face by much.
#[test]
fn keys_let_go_on_the_way_back() {
    let keys = Face { keys: true, ..page() };
    let mut finger = Finger::default();
    let mut turns = Vec::new();
    for k in 0..6 {
        let x = -0.2 + 0.05 * k as f32;
        turns.extend(go(&mut finger, &[keys], &[[x, 1.3, -0.48], [x, 1.3, -0.54], [x, 1.3, -0.48]], 0.012));
    }
    assert_eq!(presses(&turns), 6);
    let deep = turns.iter().flatten().filter(|t| !t.down && t.gap < -0.01).count();
    assert!(deep >= 6, "let go while still past the face: {deep}");
}

#[test]
fn a_press_stays_where_it_went_in_until_the_finger_goes_along() {
    let mut finger = Finger::default();
    let uv = |t: &Touch<u8>| {
        let (from, way) = space::ray(&t.ray);
        page().quad.hit(from, way, 0.0).unwrap().point
    };
    let turns = go(&mut finger, &[page()], &[[0.0, 1.3, -0.45], [0.0, 1.3, -0.502], [0.007, 1.306, -0.53]], 0.004);
    let down: Vec<V3> = turns.iter().flatten().filter(|t| t.down).map(uv).collect();
    assert!(down.iter().all(|p| *p == down[0]), "{down:?}");
    // Dragged along, and past its edge: it goes with the finger, held.
    let turns = go(&mut finger, &[page()], &[[0.007, 1.306, -0.52], [0.0, 1.45, -0.52], [0.0, 1.6, -0.52]], 0.01);
    assert!(turns.iter().all(|t| t.is_some_and(|t| t.down)));
    let last = turns[10].unwrap();
    assert!((space::position(&last.ray)[1] - 1.306 - 0.1).abs() < 0.01, "with the finger: {:?}", space::position(&last.ray));
}

#[test]
fn the_laser_goes_on_while_it_means_another_part() {
    let keys = face(2, 0.0, 0.9, -0.5, 0.6, 0.2);
    let faces = [page(), keys];
    let tip = [0.0, 0.9, -0.45];
    let at_page = Some((tip, space::unit(space::sub([0.0, 1.3, -0.5], tip)).unwrap()));
    let at_keys = Some((tip, [0.0, 0.0, -1.0]));
    assert!(Finger::default().step(Some(tip), at_page, &faces).is_none(), "resting before the keys, pointing at the page");
    assert_eq!(Finger::default().step(Some(tip), at_keys, &faces).unwrap().key, 2);
    assert_eq!(Finger::default().step(Some(tip), None, &faces).unwrap().key, 2, "a hand with no laser");
    assert_eq!(Finger::default().step(Some([0.0, 0.9, -0.48]), at_page, &faces).unwrap().key, 2, "nearly on them");
}

/// The part comes to the finger as the finger to it: what counts is one against the other. Gone, it is let go.
#[test]
fn a_part_that_moves_or_goes() {
    let mut finger = Finger::default();
    let tip = Some([0.0, 1.3, -0.45]);
    assert!(!finger.step(tip, None, &[page()]).unwrap().down);
    let mut near = page();
    near.quad.transform.m[2][3] = -0.44;
    assert!(finger.step(tip, None, &[near]).unwrap().down);
    assert!(finger.step(tip, None, &[]).is_none());
    assert!(finger.step(tip, None, &[near]).is_none(), "back under the finger: nothing is pressed until it has been out");
    // A hand that took the menu: nothing, and nothing when it lets go of it either.
    assert!(finger.step(None, None, &[near]).is_none());
    assert!(finger.at().is_none());
}

#[test]
fn the_dot_closes_in() {
    assert!(dot_width(HOVER_M) > 2.5 * dot_width(0.0));
    assert!(dot_width(0.02) < dot_width(0.04));
    assert_eq!(dot_width(-0.05), dot_width(0.0));
}
