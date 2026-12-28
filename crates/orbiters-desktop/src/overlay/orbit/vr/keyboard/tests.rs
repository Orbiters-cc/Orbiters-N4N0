//! Whose the lasers are on the keyboard. What is typed is in `flows/keyboard.rs`, where it stands in `keyboard/place/tests.rs`.
use super::super::super::keyboard::Enter;
use super::super::super::typing::Which;

use super::super::present::{route_pointer, PointerState};
use super::*;
use crate::overlay::orbit::block::{Block, CameraTrigger};
use orbiters_openvr::Matrix34;

/// Up before eyes at 1.6 m, and a laser from in front of the left or right shoulder at `uv` of it.
fn up() -> Typed {
    let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
    let page = [Quad { transform: Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.55], [0.0, 0.0, 1.0, -0.75]] }, width: 0.7, height: 0.45 }];
    let mut typed = Typed::default();
    let field = Field { which: Which::Problem, enter: Enter::Done, starts: false };
    typed.turn(Some(field), KeyboardLayout::Qwerty, Some(&Scene { head, page: &page, menus: &[], size: 1.0 }), Default::default(), true, 0.011);
    typed
}

fn at(typed: &Typed, hand: usize, uv: [f32; 2]) -> Hand {
    let from = [if hand == 0 { -0.2 } else { 0.2 }, 1.25, 0.0];
    Hand { ray: Some((from, space::unit(space::sub(typed.at().unwrap().point(0.0, uv), from)).unwrap())), ..Default::default() }
}

#[test]
fn both_lasers_are_its_own_at_once_and_only_on_it() {
    let mut typed = up();
    let hands = [at(&typed, 0, [0.1, 0.3]), at(&typed, 1, [0.9, 0.7])];
    assert_eq!(typed.aim(true, hands, |_| true), [true; 2]);
    assert!(typed.hit(0).is_some() && typed.hit(1).is_some());
    let hands = [at(&typed, 0, [0.1, 0.3]), at(&typed, 1, [1.05, 0.7])];
    assert_eq!(typed.aim(true, hands, |_| true), [true, false], "one past its edge is the menus'");
    assert_eq!(typed.aim(false, hands, |_| true), [false; 2], "not there yet, or going");
    assert_eq!(typed.aim(true, hands, |_| false), [false; 2], "out of sight");
    assert_eq!(typed.aim(true, [Hand::default(); 2], |_| true), [false; 2], "no controllers");
}

/// A part of the menus before it wins; one behind it does not. What a hand holds of the menus it goes on holding across it.
#[test]
fn what_is_nearer_wins_and_a_hand_that_holds_something_keeps_it() {
    let mut typed = up();
    let clear = at(&typed, 1, [0.5, 0.5]);
    assert_eq!(typed.aim(true, [Hand::default(), clear], |_| true), [false, true]);
    let far = typed.hit(1).unwrap().distance;
    for (part, keyboard_s) in [(far - 0.05, false), (far + 0.05, true)] {
        assert_eq!(typed.aim(true, [Hand::default(), Hand { part: Some(part), ..clear }], |_| true)[1], keyboard_s);
    }
    assert_eq!(typed.aim(true, [Hand::default(), Hand { busy: true, ..clear }], |_| true), [false; 2]);
}

/// From behind or under it a laser goes through to what it means.
#[test]
fn a_laser_from_behind_goes_through() {
    let mut typed = up();
    let quad = typed.at().unwrap();
    let to = quad.point(0.0, [0.5, 0.5]);
    let back = space::axis(&quad.transform, 2);
    let from = std::array::from_fn(|i| to[i] - back[i] * 0.3);
    let hand = Hand { ray: Some((from, back)), ..Default::default() };
    assert_eq!(typed.aim(true, [hand; 2], |_| true), [false; 2]);
}

/// A hand that went down on a key is the keyboard's until let go, wherever its laser goes: a press slipping off onto the page behind does nothing there.
#[test]
fn a_hand_down_on_a_key_stays_the_keyboard_s_until_let_go() {
    let mut typed = up();
    typed.board.press(1, Key::Char('a'), Instant::now(), false);
    let off = Hand { part: Some(0.2), ..at(&typed, 1, [0.5, -0.4]) };
    assert_eq!(typed.aim(true, [Hand::default(), off], |_| true), [false, true]);
    assert!(typed.hit(1).is_none(), "but it is on no key");
    typed.board.let_go(1);
    assert_eq!(typed.aim(true, [Hand::default(), off], |_| true), [false; 2]);
}

/// The menus' pointer with a hand on the keyboard: that hand's trigger is taken from VRChat and presses nothing of theirs, and the other hand presses
/// and lets go as ever, also in the same turns.
#[test]
fn a_hand_on_the_keyboard_is_blocked_and_never_the_menus_pointer() {
    let (mut routes, mut block, mut panel_press) = ([CameraTrigger::default(); 2], Block::default(), [false; 2]);
    let (mut active, mut was) = (None, [false; 2]);
    let mut turn = |on: [bool; 2], keys: [bool; 2], mut triggers: [bool; 2]| {
        let asked = block.blocked();
        let routed = route_pointer(
            PointerState { camera_triggers: &mut routes, block: &mut block, panel_press: &mut panel_press, active, trigger_was: was },
            on, keys, [false; 2], &mut triggers, |_| (false, false), asked, [None; 2], |_| [None; 2],
        );
        (active, was) = (routed.active, triggers);
        (routed.active, routed.let_go, routed.blocked, routed.press_allowed)
    };
    // The right types alone: taken from VRChat before its press, and no pointer.
    turn([false; 2], [false, true], [false; 2]);
    let (pointer, _, blocked, allowed) = turn([false; 2], [false, true], [false, true]);
    assert_eq!((pointer, blocked[1], allowed[1]), (None, true, true));
    // The left comes on the page and presses while the right holds its key.
    turn([true, false], [false, true], [false, true]);
    let (pointer, ..) = turn([true, false], [false, true], [true, true]);
    assert_eq!(pointer, Some(0));
    // The right lets its key go: nothing of the menus' is let go.
    let (pointer, let_go, ..) = turn([true, false], [false, true], [true, false]);
    assert_eq!((pointer, let_go), (Some(0), None));
}

/// Around VRChat's Quick Menu the page is on the hand, and only there: the wheel's and the camera's stand where they opened, and so does the menu asked for by
/// itself, also over an open Quick Menu.
#[test]
fn only_the_quick_menu_s_page_is_on_a_hand() {
    use super::super::on_a_hand;
    use crate::overlay::orbit::Around;
    assert!(on_a_hand(Some(Around::QuickMenu), false));
    for (menu, standalone) in [(Some(Around::QuickMenu), true), (Some(Around::Wheel), false), (Some(Around::Camera), false), (None, false)] {
        assert!(!on_a_hand(menu, standalone), "{menu:?} {standalone}");
    }
}

/// The keyboard goes as the menu is taken in a hand, a trigger down on a key: the trigger stays taken from VRChat while the laser is on the menu, and is no press
/// of the page's until it is pulled again.
#[test]
fn a_trigger_down_on_a_key_as_it_goes_presses_nothing_of_the_page() {
    let (mut routes, mut block, mut panel_press) = ([CameraTrigger::default(); 2], Block::default(), [false; 2]);
    let (mut active, mut was) = (None, [false; 2]);
    let mut turn = |on: bool, keys: bool, down: bool| {
        let asked = block.blocked();
        let mut triggers = [false, down];
        let routed = route_pointer(
            PointerState { camera_triggers: &mut routes, block: &mut block, panel_press: &mut panel_press, active, trigger_was: was },
            [false, on], [false, keys], [false; 2], &mut triggers, |_| (false, false), asked, [None; 2], |_| [None; 2],
        );
        (active, was) = (routed.active, triggers);
        // As the update takes a press: the pointer's hand, down now and not before.
        (routed.active == Some(1) && triggers[1] && !routed.was[1] && routed.press_allowed[1], routed.blocked[1])
    };
    turn(false, true, false);
    assert_eq!(turn(false, true, true), (false, true));
    for _ in 0..5 {
        assert_eq!(turn(true, false, true), (false, true), "held on, now over the page");
    }
    turn(true, false, false);
    assert_eq!(turn(true, false, true), (true, true), "pulled again");
}
