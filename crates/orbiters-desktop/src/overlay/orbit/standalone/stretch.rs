//! Both hands on the standalone menu (2027-01-01, the owner: "make it possible to resize it by grabbing the two ends"): it is held by two points, so it goes,
//! turns and grows as what two hands hold does: what each hand took stays at that hand. Upright all the while, and never turned away from the eyes.

use super::{point_in, HELD_NEAREST_M};
use crate::overlay::floating::space::{self, V3};
use orbiters_openvr::Matrix34;

/// Its size against the one it comes in: from a card in the hand to a wall at arm's length.
pub const SMALLEST: f32 = *orbiters_core::settings::OrbitSettings::STAND_SIZES.start();
pub const LARGEST: f32 = *orbiters_core::settings::OrbitSettings::STAND_SIZES.end();
/// Hands nearer each other than this say nothing of a size.
const NEAREST_HANDS_M: f32 = 0.08;
/// A line between the hands this short on the floor (one over the other) turns nothing.
const LEVEL_M: f32 = 0.06;
/// Turned farther than this from the eyes it turns no more: its words are to be read.
const MOST_TURNED: f32 = 65.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stretch {
    /// How far apart the hands were, and its size then.
    apart: f32,
    size: f32,
    /// Its pose from the middle between the hands then, turned as the line between them.
    at: Matrix34,
    line: Matrix34,
    /// Each hand and the menu at the last turn: what it is best told on ([`Stretch::with`]).
    was: Option<([Matrix34; 2], Matrix34)>,
}

/// The middle between the hands, turned (level) as the line from the left one to the right.
fn line(hands: &[Matrix34; 2], was: V3) -> Matrix34 {
    let [a, b] = hands.map(|h| space::position(&h));
    let along = [b[0] - a[0], 0.0, b[2] - a[2]];
    let x = space::unit(along).filter(|_| along[0].hypot(along[2]) >= LEVEL_M).unwrap_or(was);
    space::from_axes(x, [0.0, 1.0, 0.0], [-x[2], 0.0, x[0]], space::scale(space::add(a, b), 0.5))
}

fn apart(hands: &[Matrix34; 2]) -> f32 {
    space::length(space::sub(space::position(&hands[0]), space::position(&hands[1]))).max(NEAREST_HANDS_M)
}

/// How differently two poses show the menu, in metres: its middle, and its ends.
fn off(a: &Matrix34, b: &Matrix34) -> f32 {
    space::length(space::sub(space::position(a), space::position(b))) + 0.4 * space::length(space::sub(space::axis(a, 0), space::axis(b, 0)))
}

impl Stretch {
    pub(super) fn of(hands: &[Matrix34; 2], frame: &Matrix34, size: f32) -> Self {
        let level = space::axis(frame, 0);
        let line = line(hands, space::unit([level[0], 0.0, level[2]]).unwrap_or([1.0, 0.0, 0.0]));
        Self { apart: apart(hands), size, at: space::compose(&space::inverse(&line), frame), line, was: None }
    }

    /// Where the hands have it now, and how large. `frame`: where it was.
    pub(super) fn now(&mut self, hands: &[Matrix34; 2], head: &Matrix34, frame: &Matrix34) -> (Matrix34, f32) {
        self.line = line(hands, space::axis(&self.line, 0));
        let size = (self.size * apart(hands) / self.apart).clamp(SMALLEST, LARGEST);
        let mut at = self.at;
        (0..3).for_each(|i| at.m[i][3] *= size / self.size);
        let mut to = space::compose(&self.line, &at);
        let eyes = space::position(head);
        let mut middle = space::position(&to);
        let way = space::sub(eyes, middle);
        if space::length(way) < HELD_NEAREST_M {
            let away = space::unit(way).map_or(space::scale(space::axis(head, 2), -1.0), |w| space::scale(w, -1.0));
            middle = space::add(eyes, space::scale(away, HELD_NEAREST_M));
        }
        let turned = space::unit([way[0], 0.0, way[2]]).is_some_and(|way| space::dot(way, space::axis(&to, 2)) < MOST_TURNED.to_radians().cos());
        let axes = if turned { *frame } else { to };
        to = space::from_axes(space::axis(&axes, 0), space::axis(&axes, 1), space::axis(&axes, 2), middle);
        (to, size)
    }

    /// The hand it goes with as it moved since the last turn, if it goes with one more than it stands still: pulled apart it stands, carried it is on a
    /// controller, which SteamVR moves at the headset's own rate.
    pub(super) fn with(&mut self, hands: &[Matrix34; 2], frame: &Matrix34) -> Option<usize> {
        let (hands_were, was) = self.was.replace((*hands, *frame))?;
        let errs = [0, 1].map(|h| off(&space::compose(&space::compose(&hands[h], &space::inverse(&hands_were[h])), &was), frame));
        let hand = usize::from(errs[1] < errs[0]);
        (errs[hand] < off(&was, frame) * 0.6).then_some(hand)
    }
}

/// An end of the menu: the outer edge of the part that reaches farthest to that side, in the room. `at` is halfway up it, across (+X) and up (+Y) as that
/// part lies, which may be turned towards the person; `half`: half the menu's height.
#[derive(Clone, Copy, Debug)]
pub struct End {
    pub at: Matrix34,
    pub half: f32,
}

/// How far `hand` is from the nearer of the menu's ends (left, right), and which.
pub fn to_an_end(hand: V3, ends: &[End; 2]) -> (usize, f32) {
    let far = ends.map(|end| {
        let p = point_in(&end.at, hand);
        p[0].hypot(p[1] - p[1].clamp(-end.half, end.half)).hypot(p[2])
    });
    if far[0] <= far[1] { (0, far[0]) } else { (1, far[1]) }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;

    fn at(x: f32, y: f32, z: f32) -> Matrix34 {
        space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [x, y, z])
    }

    fn open() -> (Standalone, Matrix34) {
        let head = at(0.0, 1.6, 0.0);
        let mut menu = Standalone::resizable(1.0);
        menu.ask(Ask::Open, &head);
        (menu, head)
    }

    const DT: f32 = 1.0 / 72.0;

    /// Gripped at its two ends and pulled apart it grows about its middle, as much as the hands went apart, following both; pushed together it shrinks; between
    /// the smallest and the largest. What each hand took stays at that hand.
    #[test]
    fn two_hands_pull_it_larger_and_push_it_smaller() {
        let (mut menu, head) = open();
        let middle = space::position(&menu.frame().unwrap());
        let hands = |half: f32| [Some(at(-half, middle[1], middle[2])), Some(at(half, middle[1], middle[2]))];
        assert_eq!(menu.grip([true, false], [true, false], hands(0.4), &head), Some(Grabbed::Taken(0)));
        assert_eq!(menu.grip([false, true], [true, true], hands(0.4), &head), Some(Grabbed::Both));
        let mut last = menu.size();
        for n in 0..=60 {
            menu.carry_in(hands(0.4 + 0.2 * n as f32 / 60.0), &head, DT);
            assert!((menu.size() - last).abs() < 0.02, "no step: {last} to {}", menu.size());
            last = menu.size();
            assert!(space::length(space::sub(space::position(&menu.frame().unwrap()), middle)) < 0.002, "about its middle");
        }
        assert!((menu.size() - 1.5).abs() < 0.001, "{}", menu.size());
        menu.carry_in(hands(0.04), &head, DT);
        assert_eq!(menu.size(), SMALLEST);
        menu.carry_in(hands(3.0), &head, DT);
        assert_eq!(menu.size(), LARGEST);
        menu.carry_in(hands(0.3), &head, DT);
        assert!((menu.size() - 0.75).abs() < 0.001);
        assert_eq!(menu.grip([false; 2], [false; 2], hands(0.3), &head), Some(Grabbed::LetGo(0)));
        menu.close();
        menu.ask(Ask::Open, &head);
        assert!((menu.size() - 0.75).abs() < 0.001, "its next opening is as large");
    }

    /// Turned and carried by both hands at once it goes with them, and the one that lets go leaves it in the other, where it is: nothing jumps.
    #[test]
    fn it_turns_with_both_hands_and_passes_to_the_one_that_stays() {
        let (mut menu, head) = open();
        let middle = space::position(&menu.frame().unwrap());
        let hands = |turn: f32, x: f32| {
            let (s, c) = turn.to_radians().sin_cos();
            [-0.4f32, 0.4].map(|r| Some(at(middle[0] + x + r * c, middle[1], middle[2] - r * s)))
        };
        menu.grip([true, true], [true, true], hands(0.0, 0.0), &head);
        let mut last = menu.frame().unwrap();
        for n in 0..=40 {
            menu.carry_in(hands(n as f32, 0.005 * n as f32), &head, DT);
            let now = menu.frame().unwrap();
            assert!(off(&now, &last) < 0.03, "turn {n}");
            last = now;
        }
        let right = space::axis(&last, 0);
        assert!((right[0] - 40f32.to_radians().cos()).abs() < 0.01 && (right[2] + 40f32.to_radians().sin()).abs() < 0.01, "{right:?}");
        assert!((space::position(&last)[0] - middle[0] - 0.2).abs() < 0.005);
        let hands = hands(40.0, 0.2);
        assert_eq!(menu.grip([false; 2], [false, true], hands, &head), Some(Grabbed::Passed { from: 0, to: 1 }));
        for _ in 0..144 {
            menu.carry_in(hands, &head, DT);
            let now = menu.frame().unwrap();
            assert!(off(&now, &last) < 0.05, "it turns to the eyes, it does not jump");
            last = now;
        }
        let to = space::unit(space::sub(space::position(&head), space::position(&last))).unwrap();
        assert!(space::dot(space::axis(&last, 2), to) > 0.999, "in one hand it faces the eyes");
        assert!((menu.size() - 1.0).abs() < 0.01, "turning is no resizing");
    }

    /// Carried by both it is told on a controller; pulled apart it stands in the room, where nothing of a hand's way moves it.
    #[test]
    fn it_is_told_where_it_moves_least() {
        let (mut menu, head) = open();
        let middle = space::position(&menu.frame().unwrap());
        let hands = |x: f32, half: f32| [Some(at(x - half, middle[1], middle[2])), Some(at(x + half, middle[1], middle[2]))];
        menu.grip([true, true], [true, true], hands(0.0, 0.4), &head);
        menu.carry_in(hands(0.0, 0.4), &head, DT);
        menu.carrier(hands(0.0, 0.4));
        menu.carry_in(hands(0.02, 0.4), &head, DT);
        assert!(menu.carrier(hands(0.02, 0.4)).is_some());
        menu.carry_in(hands(0.02, 0.42), &head, DT);
        assert_eq!(menu.carrier(hands(0.02, 0.42)), None);
    }

    #[test]
    fn a_hand_is_near_the_end_it_is_near() {
        let ends = [at(0.5, 1.4, -0.9), at(1.4, 1.4, -0.9)].map(|at| End { at, half: 0.3 });
        assert_eq!(to_an_end([0.5, 1.5, -0.9], &ends).0, 0);
        let (end, far) = to_an_end([1.45, 1.4, -0.9], &ends);
        assert!(end == 1 && (far - 0.05).abs() < 1e-4);
        assert!(to_an_end([1.0, 1.4, -0.9], &ends).1 > 0.3, "its middle is no end");
    }
}
