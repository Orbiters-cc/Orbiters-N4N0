//! Batch 1227 B: a take VRChat's reach rule gives is carried at once ([`Reckon::optimistic`]): the tools on the panel from the first
//! frame of the carry, never pinned at the anchor nor rolled back by a timeout; N4N0's marks seeing the panel stay behind still undo a
//! take VRChat did not make. A take is laid with the hand of the VRChat frame that read it ([`Reckon::take_hands`]).

use super::*;
use crate::overlay::orbit::camera_reposition::{apart_m, turned_deg};
use std::time::{Duration, Instant};

fn at(x: f32, y: f32, z: f32) -> Matrix34 {
    moved_by([x, y, z])
}

/// A hand by the panel lying at the origin, turned `deg` about its forearm (its -Z).
fn hand(x: f32, deg: f32) -> Matrix34 {
    let (s, c) = deg.to_radians().sin_cos();
    Matrix34 { m: [[c, -s, 0.0, x], [s, c, 0.0, -0.05], [0.0, 0.0, 1.0, 0.06]] }
}

fn live() -> Reckon {
    let mut r = Reckon::lying_at(at(0.0, 0.0, 0.0));
    r.optimistic = true;
    r
}

#[test]
fn a_take_is_carried_from_its_first_frame_and_never_rolled_back_by_time() {
    let t = Instant::now();
    let mut r = live();
    let still = [Some(hand(0.0, 0.0)), None];
    let (shown, happened) = r.camera_step(t, still, [true, false], [false; 2], None, [false; 2]);
    assert_eq!(happened.taken, Some(0));
    assert!(apart_m(&shown.unwrap(), &at(0.0, 0.0, 0.0)) < 1e-6, "taken where it lay");
    assert!(r.pending_anchor().is_some(), "awaiting the marks' proof all the same");
    // Turned and carried 20 cm for two seconds, unconfirmed: the panel goes with the hand at once and stays with it.
    for i in 1..=200 {
        let now = t + Duration::from_millis(10 * i);
        let h = [Some(hand(0.001 * i as f32, 0.5 * i as f32)), None];
        r.optimistic = true;
        let shown = r.camera_step(now, h, [true, false], [false; 2], None, [false; 2]).0.unwrap();
        let want = then(&h[0].unwrap(), &then(&undone(&hand(0.0, 0.0)), &at(0.0, 0.0, 0.0)));
        assert!(apart_m(&shown, &want) < 1e-5 && turned_deg(&shown, &want) < 0.01, "carried at {i}");
        assert_eq!(r.held_hand(), Some(0));
        assert!(r.rollback_from.is_none());
    }
    // Let go: it lies where it was let go, not back at the anchor.
    let h = [Some(hand(0.2, 100.0)), None];
    let (shown, happened) = r.camera_step(t + Duration::from_millis(2010), h, [false, false], [false; 2], None, [false; 2]);
    assert_eq!(happened.let_go, Some(0));
    assert!(apart_m(&shown.unwrap(), &at(0.0, 0.0, 0.0)) > 0.15);
    assert!(r.glide_from.is_none());
}

/// The wrist-menu grip of rel3 (b1209): VRChat's reach rule gave a take VRChat did not make. Carried at once, the tools follow until N4N0's
/// marks see the panel where it lay; then they go back to it (eased by the caller from `rollback_from`), and the grip holds nothing.
#[test]
fn the_marks_undo_a_take_vrchat_did_not_make() {
    let t = Instant::now();
    let mut r = live();
    let still = [Some(hand(0.0, 0.0)), None];
    assert_eq!(r.camera_step(t, still, [true, false], [false; 2], None, [false; 2]).1.taken, Some(0));
    let moved = [Some(hand(0.08, 20.0)), None];
    let shown = r.camera_step(t + Duration::from_millis(100), moved, [true, false], [false; 2], None, [false; 2]).0.unwrap();
    assert!(apart_m(&shown, &at(0.0, 0.0, 0.0)) > 0.05, "carried at once");
    // The marks: the panel is still at the origin, carried by no hand.
    r.put_marks(Some(0), at(0.0, 0.0, 0.0), moved, None);
    assert_eq!(r.held_hand(), None);
    assert!(r.rollback_from.is_some());
    let shown = r.camera_step(t + Duration::from_millis(110), moved, [true, false], [false; 2], None, [false; 2]).0.unwrap();
    assert!(apart_m(&shown, &at(0.0, 0.0, 0.0)) < 1e-5);
}

/// Pinned (the rule before), the same take leaves the tools at the anchor for the whole carry: what this batch removes.
#[test]
fn pinned_the_tools_wait_at_the_anchor() {
    let t = Instant::now();
    let mut r = Reckon::lying_at(at(0.0, 0.0, 0.0));
    r.camera_step(t, [Some(hand(0.0, 0.0)), None], [true, false], [false; 2], None, [false; 2]);
    let shown = r.camera_step(t + Duration::from_millis(100), [Some(hand(0.08, 20.0)), None], [true, false], [false; 2], None, [false; 2]).0.unwrap();
    assert!(apart_m(&shown, &at(0.0, 0.0, 0.0)) < 1e-6);
}

/// A take laid with the hand of the VRChat frame that read the press: the grip is the hand then to the panel, so the panel carried later
/// is where VRChat's is. Laid with the hand at our poll (turned 6 degrees further on a fast wrist roll), the tools would keep a 6 degree
/// error for the whole carry, 26 mm at a 25 cm tool.
#[test]
fn a_take_is_laid_with_the_hand_of_the_frame_that_read_it() {
    let t = Instant::now();
    let mut r = live();
    let read_in = hand(0.0, 0.0);
    let polled = hand(0.0, 6.0);
    r.take_hands = [Some(read_in), None];
    assert_eq!(r.camera_step(t, [Some(polled), None], [true, false], [false; 2], None, [false; 2]).1.taken, Some(0));
    assert!(r.take_hands.iter().all(Option::is_none), "consumed by the step");
    // Later the hand is at 30 degrees: VRChat's panel is the grip of the frame that read the press, carried there.
    let later = hand(0.0, 30.0);
    let shown = r.camera_step(t + Duration::from_millis(50), [Some(later), None], [true, false], [false; 2], None, [false; 2]).0.unwrap();
    let vrchat = then(&later, &then(&undone(&read_in), &at(0.0, 0.0, 0.0)));
    assert!(turned_deg(&shown, &vrchat) < 0.01 && apart_m(&shown, &vrchat) < 1e-5);
    // By our poll's hand it would have been 6 degrees off.
    let polled_grip = then(&later, &then(&undone(&polled), &at(0.0, 0.0, 0.0)));
    assert!((turned_deg(&polled_grip, &vrchat) - 6.0).abs() < 0.1);
}
