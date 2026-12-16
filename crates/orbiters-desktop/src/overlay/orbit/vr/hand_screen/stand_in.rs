//! The hand player's stand-in while a playing video crosses worlds (batch 1218, P1): VRChat shows no avatar screen yet, so
//! no card can be seen, but the video keeps playing. Until the real card is seen again ([`super::HandScreen`] yields to it
//! at once), the video shows here: upright before the eyes, in the room. Either grip takes it, with the hand on it or its
//! laser on it; let go, it springs back to its place like an elastic. Turned away from it, its place comes back before the
//! eyes. It is never a target for the controls or a menu, and it never feeds where the real screen is believed to be.

use crate::overlay::floating::space::{self, Follow, Quad};
use orbiters_openvr::Matrix34;
use orbiters_ui::anim::Spring;
use std::time::Instant;

/// Its place: this far before the eyes and this much under them.
pub(super) const DISTANCE_M: f32 = 1.0;
pub(super) const BELOW_M: f32 = 0.15;
/// A hand this near its face takes it.
const REACH_M: f32 = 0.12;
/// A laser this near its edges takes it.
const LASER_MARGIN_M: f32 = 0.05;
/// Quick and a little bouncy: back in about half a second, past its place once by a few centimetres.
pub(super) const ELASTIC: Spring = Spring { stiffness: 260.0, damping: 18.0, mass: 1.0 };
/// How fast it turns back to face the eyes (per second, exponential).
const TURN_BACK: f32 = 14.0;
const UP: [f32; 3] = [0.0, 1.0, 0.0];

#[derive(Default)]
pub(super) struct StandIn {
    /// Its place in the room.
    home: Option<Matrix34>,
    /// Where it shows now.
    pose: Option<Matrix34>,
    /// The hand that holds it and the screen in that hand's space.
    held: Option<(usize, Matrix34)>,
    grips: [bool; 2],
    /// The way back to its place, along the room's axes.
    back: [Follow; 3],
    last: Option<Instant>,
}

impl StandIn {
    pub(super) fn active(&self) -> bool {
        self.pose.is_some()
    }

    pub(super) fn held(&self) -> Option<usize> {
        self.held.map(|(h, _)| h)
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// A turn: where it shows (none before a head pose was ever known). `free`: no menu or dashboard is up, the grips
    /// may take it (a menu coming up lets it go).
    pub(super) fn turn(&mut self, now: Instant, head: Option<Matrix34>, hands: [Option<Matrix34>; 2], grips: [Option<bool>; 2],
                       width: f32, height: f32, free: bool) -> Option<Matrix34> {
        let dt = self.last.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32()).min(0.05);
        self.last = Some(now);
        let edges: [bool; 2] = std::array::from_fn(|h| grips[h] == Some(true) && !self.grips[h]);
        for h in 0..2 {
            if let Some(g) = grips[h] {
                self.grips[h] = g;
            }
        }
        if let Some(head) = head {
            if self.home.is_none_or(|home| self.held.is_none() && !space::in_view(&home, &head)) {
                let home = space::before_eyes(&head, DISTANCE_M, BELOW_M);
                self.rehome(vertical(&home, &head).unwrap_or(home));
            }
        }
        let home = self.home?;
        let pose = *self.pose.get_or_insert(home);
        if let Some((h, _)) = self.held {
            if !free || !self.grips[h] || hands[h].is_none() {
                self.release(&home, &pose);
            }
        }
        if self.held.is_none() && free {
            let quad = Quad { transform: pose, width, height };
            if let Some((h, hand)) = (0..2).find_map(|h| hands[h].filter(|hand| edges[h] && reaches(&quad, hand)).map(|hand| (h, hand))) {
                self.held = Some((h, space::compose(&space::inverse(&hand), &pose)));
            }
        }
        let next = match self.held.and_then(|(h, local)| hands[h].map(|hand| space::compose(&hand, &local))) {
            // Held: it goes with the hand, kept upright and turned to the eyes.
            Some(p) => head.and_then(|head| vertical(&p, &head)).unwrap_or_else(|| {
                // With no heading, keep the last upright orientation and follow only the hand's translation.
                space::from_axes(space::axis(&pose, 0), UP, space::axis(&pose, 2), space::position(&p))
            }),
            None => self.spring(&home, &pose, dt),
        };
        self.pose = Some(next);
        Some(next)
    }

    /// A new place: it springs there from where it is.
    fn rehome(&mut self, home: Matrix34) {
        if let Some(pose) = self.pose {
            self.release(&home, &pose);
        }
        self.home = Some(home);
    }

    fn release(&mut self, home: &Matrix34, pose: &Matrix34) {
        self.held = None;
        let gap = space::sub(space::position(pose), space::position(home));
        self.back = gap.map(Follow::at);
    }

    fn spring(&mut self, home: &Matrix34, pose: &Matrix34, dt: f32) -> Matrix34 {
        for f in &mut self.back {
            f.step(0.0, dt, ELASTIC);
        }
        let at = space::add(space::position(home), self.back.map(|f| f.value));
        let mut turned = *pose;
        for i in 0..3 {
            turned.m[i][3] = home.m[i][3];
        }
        let mut m = super::ease(&turned, home, 1.0 - (-TURN_BACK * dt).exp());
        for i in 0..3 {
            m.m[i][3] = at[i];
        }
        m
    }
}

/// Only yaw changes when the screen moves above or below the eyes.
fn vertical(pose: &Matrix34, head: &Matrix34) -> Option<Matrix34> {
    let at = space::position(pose);
    let [x, _, z] = space::position(head);
    space::facing(at, [x, at[1], z], UP)
}

/// The hand on its face, or its laser (VRChat's line, as people aim) on it.
fn reaches(quad: &Quad, hand: &Matrix34) -> bool {
    if quad.nearest(space::position(hand)).1 <= REACH_M {
        return true;
    }
    let (origin, direction) = space::ray(&space::vrchat_touch_laser(hand));
    quad.hit(origin, direction, LASER_MARGIN_M).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const W: f32 = 0.6;
    const H: f32 = 0.6 * 9.0 / 16.0;

    fn head() -> Matrix34 {
        space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.6, 0.0])
    }

    fn at(p: [f32; 3]) -> Matrix34 {
        space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], p)
    }

    fn apart(a: &Matrix34, b: &Matrix34) -> f32 {
        space::length(space::sub(space::position(a), space::position(b)))
    }

    /// Steps at 90 Hz from `start`, `ticks` turns, with these hands and grips.
    fn run(s: &mut StandIn, start: Instant, from: u64, ticks: u64, hands: [Option<Matrix34>; 2], grips: [Option<bool>; 2], free: bool) -> Vec<Matrix34> {
        (from..from + ticks).map(|i| s.turn(start + Duration::from_micros(i * 11_111), Some(head()), hands, grips, W, H, free).unwrap()).collect()
    }

    #[test]
    fn it_stands_upright_before_the_eyes() {
        let mut s = StandIn::default();
        assert!(s.turn(Instant::now(), None, [None; 2], [None; 2], W, H, true).is_none(), "no head yet: nowhere");
        let p = run(&mut s, Instant::now(), 0, 1, [None; 2], [None; 2], true)[0];
        assert!(apart(&p, &at([0.0, 1.6 - BELOW_M, -DISTANCE_M])) < 1e-4);
        assert!(space::length(space::sub(space::axis(&p, 1), UP)) < 1e-4, "upright");
        assert!(space::axis(&p, 2)[2] > 0.98, "facing the eyes");
        assert!(s.active() && s.held().is_none());
    }

    #[test]
    fn a_grip_takes_it_and_letting_go_springs_it_back_like_an_elastic() {
        let start = Instant::now();
        let mut s = StandIn::default();
        let home = run(&mut s, start, 0, 1, [None; 2], [Some(false); 2], true)[0];
        // The right hand on its face, the grip pulled: it goes with the hand, 40 cm to the right and up.
        let hand = at([0.05, 1.45, -0.95]);
        run(&mut s, start, 1, 1, [None, Some(hand)], [Some(false), Some(true)], true);
        assert_eq!(s.held(), Some(1));
        let moved = run(&mut s, start, 2, 30, [None, Some(at([0.45, 1.65, -0.95]))], [Some(false), Some(true)], true);
        let away = *moved.last().unwrap();
        assert!((apart(&away, &home) - 0.4472).abs() < 0.01, "{}", apart(&away, &home));
        assert!(space::length(space::sub(space::axis(&away, 1), UP)) < 0.05, "still upright while held");
        // Let go: back within 0.7 s, past its place once on the way (an elastic, not a slide).
        let back = run(&mut s, start, 32, 63, [None, Some(at([0.45, 1.65, -0.95]))], [Some(false), Some(false)], true);
        assert_eq!(s.held(), None);
        assert!(apart(back.last().unwrap(), &home) < 0.005, "{}", apart(back.last().unwrap(), &home));
        assert!(back.iter().any(|p| p.m[0][3] < -0.005), "it overshoots its place a little");
        assert!(back.iter().all(|p| p.m[0][3] > -0.08), "but not by much");
        assert!(apart(&back[30], &home) < 0.06, "most of the way in a third of a second: {}", apart(&back[30], &home));
    }

    #[test]
    fn a_laser_takes_it_from_afar_but_a_grip_elsewhere_or_already_held_does_not() {
        let start = Instant::now();
        // A grip far from it and pointing away: nothing.
        let mut s = StandIn::default();
        run(&mut s, start, 0, 1, [None; 2], [Some(false); 2], true);
        let aside = space::from_axes([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.4, 1.2, -0.2]);
        run(&mut s, start, 1, 1, [Some(aside), None], [Some(true), Some(false)], true);
        assert_eq!(s.held(), None);
        // A grip already held before the hand came to it: no new pull, nothing.
        run(&mut s, start, 2, 1, [Some(at([0.0, 1.45, -0.95])), None], [Some(true), Some(false)], true);
        assert_eq!(s.held(), None);
        // The laser on it from the hip (VRChat's line points 40 degrees down): taken.
        let mut s = StandIn::default();
        run(&mut s, start, 0, 1, [None; 2], [Some(false); 2], true);
        let hip = at([0.0, 1.45 + 0.4 * 40f32.to_radians().tan(), -0.6]);
        run(&mut s, start, 1, 1, [Some(hip), None], [Some(true), Some(false)], true);
        assert_eq!(s.held(), Some(0));
    }

    #[test]
    fn a_menu_lets_it_go_and_keeps_the_grips_off_it() {
        let start = Instant::now();
        let mut s = StandIn::default();
        let home = run(&mut s, start, 0, 1, [None; 2], [Some(false); 2], true)[0];
        let hand = at([0.0, 1.45, -0.95]);
        run(&mut s, start, 1, 1, [Some(hand), None], [Some(true), Some(false)], false);
        assert_eq!(s.held(), None, "no grab with a menu up");
        run(&mut s, start, 2, 1, [Some(hand), None], [Some(false), Some(false)], true);
        run(&mut s, start, 3, 5, [Some(at([0.6, 1.45, -0.95])), None], [Some(true), Some(false)], true);
        assert_eq!(s.held(), None, "the pull came before the hand was on it");
        run(&mut s, start, 8, 1, [Some(at([0.0, 1.45, -0.95])), None], [Some(false), Some(false)], true);
        run(&mut s, start, 9, 10, [Some(at([0.3, 1.45, -0.95])), None], [Some(true), Some(false)], true);
        assert_eq!(s.held(), Some(0));
        // A menu comes up: it lets go and goes home.
        let back = run(&mut s, start, 19, 90, [Some(at([0.3, 1.45, -0.95])), None], [Some(true), Some(false)], false);
        assert_eq!(s.held(), None);
        assert!(apart(back.last().unwrap(), &home) < 0.005);
    }

    #[test]
    fn turned_away_its_place_comes_back_before_the_eyes() {
        let start = Instant::now();
        let mut s = StandIn::default();
        run(&mut s, start, 0, 1, [None; 2], [None; 2], true);
        // The head turns to face +X (its back, +Z, now -X).
        let turned = space::from_axes([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.6, 0.0]);
        let mut p = Matrix34::IDENTITY;
        for i in 1..90 {
            p = s.turn(start + Duration::from_micros(i * 11_111), Some(turned), [None; 2], [None; 2], W, H, true).unwrap();
        }
        assert!(apart(&p, &at([DISTANCE_M, 1.6 - BELOW_M, 0.0])) < 0.01, "{:?}", p.m);
        assert!(space::axis(&p, 2)[0] < -0.98, "turned to the eyes");
    }
}
