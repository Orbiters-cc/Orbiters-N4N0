use super::*;
use crate::overlay::orbit::vr::{quick_menu_plane, sheet_plane, Plane, Tune};
use crate::overlay::orbit::standalone;

fn looking(at: V3, down: f32, side: f32) -> Matrix34 {
    // Turned about the room's up by `side`, then down.
    let (ss, cs) = side.to_radians().sin_cos();
    let (sd, cd) = down.to_radians().sin_cos();
    let back = [ss * cd, sd, cs * cd];
    let right = [cs, 0.0, -ss];
    space::from_axes(right, space::cross(back, right), back, at)
}

fn sheet(plane: &Plane) -> Quad {
    Quad { transform: space::compose(&plane.frame, &space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 17.0 * plane.unit, 0.004])), width: 704.0 * plane.unit, height: 446.0 * plane.unit }
}

fn around(plane: &Plane, w: f32, h: f32) -> Quad {
    Quad { transform: plane.frame, width: w * plane.unit, height: h * plane.unit }
}

fn degrees_wide(at: &Quad, eyes: V3) -> f32 {
    let far = space::length(space::sub(space::position(&at.transform), eyes));
    (at.width / super::super::KEYS_WIDE / far).atan().to_degrees()
}

/// What holds wherever it stands.
fn check(at: &Quad, scene: &Scene, what: &str) {
    let eyes = space::position(&scene.head);
    let to = space::sub(space::position(&at.transform), eyes);
    assert!(space::dot(space::axis(&at.transform, 2), space::unit(to).unwrap()) < -0.9, "{what}: it faces the face");
    assert!(space::axis(&at.transform, 0)[1].abs() < 1e-3, "{what}: it is level across");
    assert!(space::axis(&at.transform, 1)[1] > 0.2, "{what}: its top is up");
    assert!(room(at, scene) >= -1e-3, "{what}: {} m inside something", -room(at, scene));
    assert!(degrees_wide(at, eyes) > 4.5, "{what}: a key is {} degrees across", degrees_wide(at, eyes));
    let far = space::length(to);
    assert!((NEAR_M - 0.01..=FAR_M + 0.01).contains(&far), "{what}: {far} m");
    assert!(to[1] < -0.2, "{what}: under the eyes");
}

/// Before a page in the room (from the wheel, and N4N0's own menu wherever it was put): under it, nearer, leaning, and the whole page is seen over it.
#[test]
fn under_a_page_in_the_room_it_is_nearer_and_leaves_the_page_whole() {
    for height in [1.1, 1.6, 1.9] {
        for side in [-70.0, 0.0, 130.0] {
            for size in [0.8, 1.0, 1.25] {
                let head = looking([0.4, height, -0.3], 5.0, side);
                let standing = Plane { frame: standalone::place(&head), unit: standalone::UNIT_M * size };
                for (what, plane) in [("from the wheel", sheet_plane(&head, size)), ("its own menu", standing)] {
                    let page = [sheet(&plane)];
                    let scene = Scene { head, page: &page, menus: &[], hand: None, size };
                    let at = place(&scene);
                    let what = format!("{what}, eyes at {height}, turned {side}, size {size}");
                    check(&at, &scene, &what);
                    assert!(hides(&at, &scene) < 0.1, "{what}: {} degrees of the page are behind it", hides(&at, &scene));
                    let eyes = space::position(&head);
                    let far = |q: &Quad| space::length(space::sub(space::position(&q.transform), eyes));
                    assert!(far(&at) < far(&page[0]), "{what}: nearer than the page");
                    // It leans: less upright than the page by far, and not flat on its back.
                    let tilt = space::axis(&at.transform, 2)[1].asin().to_degrees();
                    assert!((30.0..75.0).contains(&tilt), "{what}: {tilt} degrees");
                }
            }
        }
    }
}

/// On VRChat's Quick Menu, on either hand, held as a person holds it: clear of the menu, of the page, and of the hand and its forearm.
#[test]
fn beside_the_hand_that_holds_the_menu_it_is_in_neither() {
    let tune = Tune::default();
    let head = looking([0.0, 1.6, 0.0], 20.0, 0.0);
    for hand in 0..2 {
        for (x, y, z) in [(0.05, 1.3, -0.45), (0.12, 1.2, -0.4), (0.2, 1.35, -0.5), (0.0, 1.45, -0.55)] {
            let x = if hand == 0 { -x } else { x };
            // Its grip as it must be for the menu to face the eyes from there.
            let to = space::unit(space::sub([0.0, 1.6, 0.0], [x, y, z])).unwrap();
            let right = space::unit(space::cross([0.0, 1.0, 0.0], to)).unwrap();
            let menu = space::from_axes(right, space::cross(to, right), to, [x, y, z]);
            let on_hand = quick_menu_plane(&Matrix34::IDENTITY, hand, &tune, 1.0).frame;
            let grip = space::compose(&menu, &space::inverse(&on_hand));
            let plane = quick_menu_plane(&grip, hand, &tune, 1.0);
            let (page, menus) = ([sheet(&plane)], [around(&plane, 704.0, 524.0)]);
            let scene = Scene { head, page: &page, menus: &menus, hand: Some(grip), size: 1.0 };
            let at = place(&scene);
            check(&at, &scene, &format!("hand {hand} at {x} {y} {z}"));
            assert!(hides(&at, &scene) < 0.1 + HIDES, "hand {hand} at {x} {y} {z}: {} degrees of the page", hides(&at, &scene));
        }
    }
}

fn moved(q: &Quad, by: V3) -> Quad {
    Quad { transform: Matrix34 { m: std::array::from_fn(|r| std::array::from_fn(|c| q.transform.m[r][c] + if c == 3 { by[r] } else { 0.0 })) }, ..*q }
}

fn apart_m(a: &Quad, b: &Quad) -> f32 {
    space::length(space::sub(space::position(&a.transform), space::position(&b.transform)))
}

/// Still as a table while it is typed on and while the menu only trembles; carried with the menu; after it once it lies elsewhere; and never left inside it.
#[test]
fn it_stays_while_typed_on_and_comes_after_the_menu() {
    let head = looking([0.0, 1.6, 0.0], 5.0, 0.0);
    let page = sheet(&sheet_plane(&head, 1.0));
    let turns = |stand: &mut Stand, page: Quad, now: Now, n: usize| {
        for _ in 0..n {
            let page = [page];
            stand.turn(&Scene { head, page: &page, menus: &[], hand: None, size: 1.0 }, now, 0.011);
        }
    };
    let first = [page];
    let mut stand = Stand::new(&Scene { head, page: &first, menus: &[], hand: None, size: 1.0 });
    let start = stand.at;
    let typed = Now { typed_on: true, ..Now::default() };
    for n in 0..100 {
        turns(&mut stand, moved(&page, [0.012 * (n as f32).sin(), 0.01 * (n as f32 * 0.7).cos(), 0.0]), Now::default(), 1);
    }
    assert_eq!(apart_m(&stand.at, &start), 0.0, "a hand's tremble does not move it");
    let aside = moved(&page, [0.15, 0.0, 0.0]);
    turns(&mut stand, aside, typed, 100);
    assert_eq!(apart_m(&stand.at, &start), 0.0, "nor does the menu while it is typed on");
    turns(&mut stand, aside, Now::default(), 100);
    assert!(apart_m(&stand.at, &start) > 0.08, "it comes after it");
    let goal = place(&Scene { head, page: &[aside], menus: &[], hand: None, size: 1.0 });
    assert!(apart_m(&stand.at, &goal) < 0.01);
    // Carried: with it, at once enough for a hand.
    let mut stand = Stand::new(&Scene { head, page: &first, menus: &[], hand: None, size: 1.0 });
    for n in 1..=50 {
        turns(&mut stand, moved(&page, [0.005 * n as f32, 0.0, 0.0]), Now { carried: true, ..Now::default() }, 1);
    }
    let goal = place(&Scene { head, page: &[moved(&page, [0.25, 0.0, 0.0])], menus: &[], hand: None, size: 1.0 });
    assert!(apart_m(&stand.at, &goal) < 0.08, "{}", apart_m(&stand.at, &goal));
    // The menu put where the keyboard is, typed on or not: it is out of it.
    let mut stand = Stand::new(&Scene { head, page: &first, menus: &[], hand: None, size: 1.0 });
    let onto = moved(&page, space::sub(space::position(&stand.at.transform), space::position(&page.transform)));
    turns(&mut stand, onto, typed, 12);
    let page = [onto];
    assert!(room(&stand.at, &Scene { head, page: &page, menus: &[], hand: None, size: 1.0 }) > -0.02);
    // With Reduce motion it is there in one turn.
    let mut stand = Stand::new(&Scene { head, page: &first, menus: &[], hand: None, size: 1.0 });
    turns(&mut stand, aside, Now { at_once: true, ..Now::default() }, 40);
    let at = stand.at;
    assert!(apart_m(&at, &start) == 0.0 || apart_m(&at, &goal_of(&head, aside)) < 1e-4, "never on its way");
}

fn goal_of(head: &Matrix34, page: Quad) -> Quad {
    place(&Scene { head: *head, page: &[page], menus: &[], hand: None, size: 1.0 })
}
