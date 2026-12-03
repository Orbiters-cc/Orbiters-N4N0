//! The standalone menu (batch 1202 round 3, Enzo: "make it so clicking on the N4N0 button on the wrist overlay opens a new kind of menu
//! that will basically be very similar to the quick menu overlay but be a standalone menu fixed on the world space appearing in front
//! of the user"). It replaces N4N0's own play-space menu: the same parts as the ones around VRChat's Quick Menu (the wing, its tiles,
//! Now playing, the message row, the page with its tabs, All tools first), laid on a plane of their own in front of the person.
//!
//! Where: placed once from the head at its opening ([`place`]), then FIXED in the play space (SteamVR's standing universe): it does not
//! follow the head or a hand. A second press, or its page's close, closes it; reopening places it afresh. It places itself again when
//! the person is far from it or it ended up behind them ([`needs_placing`]). Walking in the room it stays put; moving with the stick
//! (VRChat moving its world through the play space) it stays in the play space, so with the person: truly world-fixed would need the
//! avatar's anchor in VRChat's world, which is not followed here (`docs` and the report say so).
//!
//! While it is up VRChat's own menus do not move it and the parts around them do not show as well: VRChat's Quick Menu or wheel opened
//! meanwhile leaves the standalone where it is, alone (no second, attached copy). Only in a headset: the desktop has no wrist; there
//! the menus around VRChat's stay as they are.

use crate::overlay::floating::space;
use orbiters_openvr::Matrix34;

/// How far in front of the eyes it opens, and how far below them its middle is.
pub const DISTANCE_M: f32 = 0.9;
pub const BELOW_M: f32 = 0.18;
/// Metres a unit of the Quick Menu's layout is on its plane: its page as large as a page from the wheel is at that distance.
pub const UNIT_M: f32 = 0.001 * DISTANCE_M / 0.75;
/// Farther than this (on the floor, from the head) and it places itself again in front.
pub const FAR_M: f32 = 2.2;
/// More than this off where the head looks (on the floor) and it is behind: placed again in front.
pub const BEHIND_DEGREES: f32 = 115.0;

/// What asks for it: the wrist's N4N0 button and N4N0's menu button toggle it; the service's request (the wake word) opens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Toggle,
    Open,
}

/// Whether it is up, where it lies, and whether its first page was opened (All tools, at once).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Standalone {
    frame: Option<Matrix34>,
    pub(crate) homed: bool,
}

impl Standalone {
    pub fn is_open(&self) -> bool {
        self.frame.is_some()
    }

    /// Its plane's pose in the play space, while it is up.
    pub fn frame(&self) -> Option<Matrix34> {
        self.frame
    }

    /// An ask with the head where it is now. Returns whether it opened.
    pub fn ask(&mut self, ask: Ask, head: &Matrix34) -> bool {
        match (ask, self.frame.is_some()) {
            (Ask::Toggle, true) => {
                self.close();
                false
            }
            (_, false) => {
                self.frame = Some(place(head));
                self.homed = false;
                true
            }
            (Ask::Open, true) => false,
        }
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// A turn: placed again in front when the person is far from it or it is behind them. Returns whether it moved.
    pub fn follow(&mut self, head: &Matrix34) -> bool {
        match self.frame {
            Some(frame) if needs_placing(&frame, head) => {
                self.frame = Some(place(head));
                true
            }
            _ => false,
        }
    }
}

/// Where it opens: in front of where the head looks (its heading only), a little below the eyes, upright and facing them.
pub fn place(head: &Matrix34) -> Matrix34 {
    space::before_eyes(head, DISTANCE_M, BELOW_M)
}

/// Whether a menu lying at `frame` is out of reach for the head at `head`: far on the floor, or behind where it looks.
pub fn needs_placing(frame: &Matrix34, head: &Matrix34) -> bool {
    let (at, eyes) = (space::position(frame), space::position(head));
    let to = [at[0] - eyes[0], at[2] - eyes[2]];
    let far = to[0].hypot(to[1]);
    if far > FAR_M {
        return true;
    }
    let back = space::axis(head, 2);
    let ahead = [-back[0], -back[2]];
    let ahead_len = ahead[0].hypot(ahead[1]);
    if far < 0.05 || ahead_len < 1e-4 {
        return false;
    }
    let cos = (to[0] * ahead[0] + to[1] * ahead[1]) / (far * ahead_len);
    cos < BEHIND_DEGREES.to_radians().cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A head at `(x, y, z)` looking along -Z turned `yaw` degrees to the left.
    fn head(x: f32, y: f32, z: f32, yaw: f32) -> Matrix34 {
        let (s, c) = yaw.to_radians().sin_cos();
        Matrix34 { m: [[c, 0.0, s, x], [0.0, 1.0, 0.0, y], [-s, 0.0, c, z]] }
    }

    #[test]
    fn it_opens_in_front_of_the_eyes_level_and_facing_them() {
        let h = head(0.3, 1.6, -0.2, 0.0);
        let f = place(&h);
        let p = space::position(&f);
        assert!((p[0] - 0.3).abs() < 1e-4 && (p[2] - (-0.2 - DISTANCE_M)).abs() < 1e-4, "{p:?}");
        assert!((p[1] - (1.6 - BELOW_M)).abs() < 1e-4);
        // Its +Z looks back at the eyes, its up is the world's.
        let z = space::axis(&f, 2);
        assert!(z[2] > 0.95, "{z:?}");
        assert!((space::axis(&f, 1)[1] - 1.0).abs() < 0.05);
        // A head turned left: it is to the left, in front of it.
        let turned = place(&head(0.0, 1.6, 0.0, 90.0));
        assert!(space::position(&turned)[0] < -0.8, "{:?}", space::position(&turned));
        // A head tilted down still puts it level, at its heading.
        let down = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 0.7, 0.7, 1.6], [0.0, -0.7, 0.7, 0.0]] };
        assert!((space::position(&place(&down))[1] - (1.6 - BELOW_M)).abs() < 1e-4);
    }

    #[test]
    fn it_stays_put_while_the_head_moves_and_is_placed_again_far_or_behind() {
        let mut s = Standalone::default();
        let h = head(0.0, 1.6, 0.0, 0.0);
        assert!(s.ask(Ask::Toggle, &h));
        let first = s.frame().unwrap();
        // Turning the head and stepping about: it stays where it is.
        for h in [head(0.0, 1.6, 0.0, 60.0), head(0.5, 1.5, 0.3, -40.0), head(-1.0, 1.6, 0.5, 10.0)] {
            assert!(!s.follow(&h));
            assert_eq!(s.frame().unwrap(), first);
        }
        // Behind the person: placed again in front of them.
        assert!(s.follow(&head(0.0, 1.6, 0.0, 180.0)));
        assert!(space::position(&s.frame().unwrap())[2] > 0.5);
        // Far away: placed again.
        let near = s.frame().unwrap();
        assert!(s.follow(&head(4.0, 1.6, 4.0, 0.0)));
        assert_ne!(s.frame().unwrap(), near);
    }

    #[test]
    fn a_second_press_closes_it_and_reopening_places_it_afresh() {
        let mut s = Standalone::default();
        assert!(s.ask(Ask::Toggle, &head(0.0, 1.6, 0.0, 0.0)));
        s.homed = true;
        assert!(!s.ask(Ask::Open, &head(0.0, 1.6, 0.0, 90.0)), "the service's ask keeps it where it is");
        assert!(s.homed);
        assert!(!s.ask(Ask::Toggle, &head(0.0, 1.6, 0.0, 0.0)));
        assert!(!s.is_open() && !s.homed);
        assert!(s.ask(Ask::Toggle, &head(0.0, 1.6, 0.0, 90.0)));
        assert!(space::position(&s.frame().unwrap())[0] < -0.8, "afresh, where the head looks now");
        assert!(!s.homed, "its first page opens again");
        s.close();
        assert!(!s.is_open());
        assert!(s.ask(Ask::Open, &head(0.0, 1.6, 0.0, 0.0)));
    }
}
