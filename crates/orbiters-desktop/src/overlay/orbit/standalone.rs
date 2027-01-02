//! The standalone menu (batch 1202 round 3, Enzo: "make it so clicking on the N4N0 button on the wrist overlay opens a new kind of menu
//! that will basically be very similar to the quick menu overlay but be a standalone menu fixed on the world space appearing in front
//! of the user"). It replaces N4N0's own play-space menu: the same parts as the ones around VRChat's Quick Menu (the wing, its tiles,
//! Now playing, the message row, the page with its tabs, All tools first), laid on a plane of their own in front of the person.
//!
//! Where: placed once from the head at its opening ([`place`]), then FIXED in the play space (SteamVR's standing universe): it does not
//! follow the head or a hand. A second press, or its page's close, closes it; reopening places it afresh. It places itself again when
//! the person is far from it or it ended up behind them ([`needs_placing`]), and goes there, it does not jump. Walking in the room it stays put;
//! moving with the stick (VRChat moving its world through the play space) it stays in the play space, so with the person, and so it does with
//! Fast walk, a drag or a turn of the play space, which carry the person's whole room (`overlay::room`): truly world-fixed would need the
//! avatar's anchor in VRChat's world, which is not followed here (`docs` and the report say so).
//!
//! While it is up VRChat's own menus do not move it and the parts around them do not show as well: VRChat's Quick Menu or wheel opened
//! meanwhile leaves the standalone where it is, alone (no second, attached copy). Only in a headset: the desktop has no wrist; there
//! the menus around VRChat's stay as they are.
//!
//! **Taken by a hand** (batch 1202 round 4, Enzo: "make it possible to grab and move around the stationary menu, in the same way as the
//! big vrchat menu"): a grip pulled while that hand's laser is on any part of it takes it ([`Standalone::grip`]); it then goes with the
//! controller with no smoothing ([`held_frame`]: its middle where the controller carries it, as composed when taken, so aiming swings it as
//! a held stick would, while it keeps facing the eyes upright, readable whatever the wrist does), and stays where the grip lets it go,
//! fixed in the play space. The other hand's grip on it takes it over. That grip is taken from VRChat for that hand while its laser is on
//! the menu and while it holds it (`orbit::block`'s rules, the trigger's), so it never also grabs something of VRChat's. Left by a hand,
//! it is no longer placed again when far or behind until it closes, and its next opening is where a hand last left it, from the head as
//! it is then ([`Kept`], for as long as the app runs).
//!
//! **Held by both hands** (batch 1332) it grows and shrinks, turns and goes with the two of them ([`stretch`]); the one that lets go leaves it in the other.

use crate::overlay::floating::space::{self, Follow, V3};
use crate::overlay::room::Stays;
use orbiters_ui::anim::Spring;
use orbiters_openvr::Matrix34;

pub mod stretch;

/// How far in front of the eyes it opens, and how far below them its middle is.
pub const DISTANCE_M: f32 = 0.9;
pub const BELOW_M: f32 = 0.18;
/// Metres a unit of the Quick Menu's layout is on its plane: its page as large as a page from the wheel is at that distance.
pub const UNIT_M: f32 = 0.001 * DISTANCE_M / 0.75;
/// Farther than this (on the floor, from the head) and it places itself again in front.
pub const FAR_M: f32 = 2.2;
/// More than this off where the head looks (on the floor) and it is behind: placed again in front.
pub const BEHIND_DEGREES: f32 = 115.0;
/// Held, it never comes nearer the eyes than this (its middle).
pub const HELD_NEAREST_M: f32 = 0.25;
/// Where a hand left it is kept for the next opening within these: at most this far off where the head looks, this near and far on the floor,
/// this far below and above the eyes. Left beyond them, it opens at that edge: always in view.
pub const KEPT_MOST_DEGREES: f32 = 35.0;
pub const KEPT_NEAR_M: f32 = 0.35;
pub const KEPT_FAR_M: f32 = 1.6;
pub const KEPT_MOST_BELOW_M: f32 = 0.6;
pub const KEPT_MOST_ABOVE_M: f32 = 0.4;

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
    /// The hand holding it, and its middle in that hand's space when taken.
    held: Option<Held>,
    /// A hand left it somewhere since it opened: it stays there, far or behind, until it closes.
    by_hand: bool,
    /// Where a hand last left it, for its next openings ([`Kept`]); kept when it closes.
    kept: Option<Kept>,
    /// How far before the eyes and below them it opens, when not [`DISTANCE_M`] and [`BELOW_M`] (the translation screen, batch 1205,
    /// held nearer as a camera's screen is); kept when it closes.
    opens: Option<[f32; 2]>,
    /// What keeps it in the person's room while Fast walk or a drag carries them ([`Standalone::in_room`]).
    stays: Stays,
    /// On its way to where it is placed again: how fast, round the person, in distance and in height.
    goes: Option<[Follow; 3]>,
    /// Two hands can size it, and its size against the one it comes in; kept when it closes. None: it has one size.
    size: Option<f32>,
    /// Both hands hold it.
    stretch: Option<stretch::Stretch>,
    /// In one hand again, turned as both left it: it turns to the eyes.
    turns: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    hand: usize,
    at_hand: V3,
}

/// What a turn of the grips did to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grabbed {
    Taken(usize),
    /// The other hand took it over.
    Passed { from: usize, to: usize },
    /// Both hold it ([`stretch`]).
    Both,
    LetGo(usize),
}

/// Where a hand left it, from the head then: ahead of the eyes along where the head looked (level), to its right, below the eyes. Its next opening is
/// there from the head as it is then, facing the eyes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kept {
    ahead: f32,
    right: f32,
    below: f32,
}

impl Kept {
    /// `frame` from `head`, within [`KEPT_MOST_DEGREES`], [`KEPT_NEAR_M`] to [`KEPT_FAR_M`], [`KEPT_MOST_ABOVE_M`] and [`KEPT_MOST_BELOW_M`].
    pub fn of(frame: &Matrix34, head: &Matrix34) -> Self {
        let back = space::axis(head, 2);
        let ahead = space::unit([-back[0], 0.0, -back[2]]).unwrap_or([0.0, 0.0, -1.0]);
        let side = [-ahead[2], 0.0, ahead[0]];
        let to = space::sub(space::position(frame), space::position(head));
        let (on, aside) = (space::dot(to, ahead), space::dot(to, side));
        let far = on.hypot(aside).clamp(KEPT_NEAR_M, KEPT_FAR_M);
        let most = KEPT_MOST_DEGREES.to_radians();
        let angle = aside.atan2(on).clamp(-most, most);
        Self { ahead: far * angle.cos(), right: far * angle.sin(), below: (-to[1]).clamp(-KEPT_MOST_ABOVE_M, KEPT_MOST_BELOW_M) }
    }

    pub fn place(&self, head: &Matrix34) -> Matrix34 {
        space::before_eyes_aside(head, self.ahead, self.below, self.right)
    }
}

/// `p` (a point in the play space) in `pose`'s own space.
fn point_in(pose: &Matrix34, p: V3) -> V3 {
    space::position(&space::compose(&space::inverse(pose), &space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], p)))
}

/// Where it lies while `hand` holds it: its middle where the hand carries it (`at_hand`, in the hand's space, as when it was taken: moving or aiming the
/// controller moves it as a held stick, rigidly, nothing smoothed), facing the eyes of `head` and upright, so it reads whatever the wrist does; never nearer
/// the eyes than [`HELD_NEAREST_M`]. `was`: its pose before, whose turn it keeps where none faces the eyes (right above or below them).
pub fn held_frame(hand: &Matrix34, at_hand: V3, head: &Matrix34, was: &Matrix34) -> Matrix34 {
    let eyes = space::position(head);
    let mut at = space::position(&space::compose(hand, &space::from_axes([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], at_hand)));
    let to = space::sub(at, eyes);
    if space::length(to) < HELD_NEAREST_M {
        let away = space::unit(to).unwrap_or_else(|| space::scale(space::axis(head, 2), -1.0));
        at = space::add(eyes, space::scale(away, HELD_NEAREST_M));
    }
    space::facing(at, eyes, [0.0, 1.0, 0.0]).unwrap_or_else(|| space::from_axes(space::axis(was, 0), space::axis(was, 1), space::axis(was, 2), at))
}

impl Standalone {
    /// One that opens `distance` before the eyes and `below` them: the same taking, carrying and keeping as the menu's (batch 1205: the
    /// translation screen, Enzo: "reuse the common elements especially for how grabbing and moving it works").
    pub fn opening_at(distance: f32, below: f32) -> Self {
        Self { opens: Some([distance, below]), ..Self::default() }
    }

    /// One that two hands can size, `size` times as large as it comes.
    pub fn resizable(size: f32) -> Self {
        Self { size: Some(size), ..Self::default() }
    }

    /// How large it is against how it comes.
    pub fn size(&self) -> f32 {
        self.size.unwrap_or(1.0)
    }

    /// The size the settings have, unless hands are at it now.
    pub fn set_size(&mut self, size: f32) {
        if self.stretch.is_none() {
            self.size = Some(size);
        }
    }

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
                self.frame = Some(self.opening(head));
                self.homed = false;
                true
            }
            (Ask::Open, true) => false,
        }
    }

    /// Where it opens, or is placed again: where a hand last left it, from the head now ([`Kept`]), or in front ([`place`]).
    fn opening(&self, head: &Matrix34) -> Matrix34 {
        match (self.kept, self.opens) {
            (Some(kept), _) => kept.place(head),
            (None, Some([distance, below])) => space::before_eyes(head, distance, below),
            (None, None) => place(head),
        }
    }

    /// Closed; where a hand last left it is kept for the next opening.
    pub fn close(&mut self) {
        *self = Self { kept: self.kept, opens: self.opens, stays: self.stays, size: self.size, ..Self::default() };
    }

    /// The person's room is at `room` now: whatever carried it there carried the menu with it.
    pub fn in_room(&mut self, room: &Matrix34) {
        match self.frame.as_mut() {
            Some(frame) => *frame = self.stays.now(frame, room),
            None => self.stays.empty(room),
        }
    }

    /// A turn: placed again when the person is far from it or it is behind them, unless a hand holds it or left it somewhere since it opened (that
    /// stays until it closes: a placement chosen is never undone). Returns whether it is. At once: [`Standalone::follow_in`] has it go there.
    pub fn follow(&mut self, head: &Matrix34) -> bool {
        self.follow_in(head, None)
    }

    /// [`Standalone::follow`], on its way there round the person for a moment, `dt` seconds of it at this turn (none: it is there at once).
    pub fn follow_in(&mut self, head: &Matrix34, dt: Option<f32>) -> bool {
        let Some(frame) = self.frame.filter(|_| self.held.is_none() && !self.by_hand) else {
            self.goes = None;
            return false;
        };
        let begins = self.goes.is_none() && needs_placing(&frame, head);
        if begins && dt.is_some() {
            self.goes = Some(Default::default());
        }
        let to = self.opening(head);
        let going = self.goes.take();
        match going.zip(dt) {
            Some((mut goes, dt)) => {
                let (from, goal) = (round(&frame, head), round(&to, head));
                let mut on_its_way = false;
                for ((value, from), goal) in goes.iter_mut().zip(from).zip(goal) {
                    value.value = from;
                    on_its_way |= value.step(goal, dt, Spring::SOFT);
                }
                let [angle, far, below] = goes.map(|v| v.value);
                self.frame = Some(space::before_eyes_aside(head, far * angle.cos(), below, far * angle.sin()));
                self.goes = on_its_way.then_some(goes);
            }
            None if going.is_some() || begins => self.frame = Some(to),
            None => {}
        }
        begins
    }

    /// The hand holding it.
    pub fn held(&self) -> Option<usize> {
        self.held.map(|h| h.hand)
    }

    /// A turn of the grips. `took`: the hands whose grip was pulled this turn on it (its laser on it, the grip already taken from VRChat, as a
    /// trigger's press must begin); `grips`: each hand's grip held now; `hands`: the controllers' poses. A take wins over a hold (the other hand
    /// takes it over); the holding hand's grip let go leaves it where it is.
    pub fn grip(&mut self, took: [bool; 2], grips: [bool; 2], hands: [Option<Matrix34>; 2], head: &Matrix34) -> Option<Grabbed> {
        let frame = self.frame?;
        let holder = self.held();
        if self.size.is_some() {
            if let Some(grabbed) = self.both(took, grips, hands, head) {
                return grabbed;
            }
        }
        if let Some((hand, pose)) = (0..2).filter(|&i| took[i] && holder != Some(i)).find_map(|i| hands[i].map(|pose| (i, pose))) {
            self.held = Some(Held { hand, at_hand: point_in(&pose, space::position(&frame)) });
            return Some(holder.map_or(Grabbed::Taken(hand), |from| Grabbed::Passed { from, to: hand }));
        }
        let held = self.held?;
        if grips[held.hand] {
            return None;
        }
        (self.held, self.turns) = (None, false);
        self.by_hand = true;
        self.kept = Some(Kept::of(&frame, head));
        Some(Grabbed::LetGo(held.hand))
    }

    /// The grips of a menu that two hands can size. None: what one hand does.
    fn both(&mut self, took: [bool; 2], grips: [bool; 2], hands: [Option<Matrix34>; 2], head: &Matrix34) -> Option<Option<Grabbed>> {
        let frame = self.frame?;
        if self.stretch.is_some() {
            if grips == [true; 2] {
                return Some(None);
            }
            self.stretch = None;
            let from = self.held.map_or(0, |h| h.hand);
            let stays = (0..2).find(|&h| grips[h]).and_then(|h| Some((h, hands[h]?)));
            let Some((to, pose)) = stays else {
                self.held = None;
                self.by_hand = true;
                self.kept = Some(Kept::of(&frame, head));
                return Some(Some(Grabbed::LetGo(from)));
            };
            self.held = Some(Held { hand: to, at_hand: point_in(&pose, space::position(&frame)) });
            self.turns = true;
            return Some(Some(if to == from { Grabbed::Taken(to) } else { Grabbed::Passed { from, to } }));
        }
        let holds = |h: usize| took[h] || self.held() == Some(h) && grips[h];
        let [Some(left), Some(right)] = hands else { return None };
        if !(holds(0) && holds(1)) {
            return None;
        }
        let first = self.held().unwrap_or(0);
        self.held = Some(Held { hand: first, at_hand: point_in(if first == 0 { &left } else { &right }, space::position(&frame)) });
        self.stretch = Some(stretch::Stretch::of(&[left, right], &frame, self.size()));
        Some(Some(Grabbed::Both))
    }

    /// Both hands hold it.
    pub fn in_both(&self) -> bool {
        self.stretch.is_some()
    }

    /// The hand it is told on, as it went at the last [`Standalone::carry_in`]: the one that holds it; of two, the one it goes with, if any.
    pub fn carrier(&mut self, hands: [Option<Matrix34>; 2]) -> Option<usize> {
        let (Some(held), Some(frame)) = (self.held, self.frame) else { return None };
        match (self.stretch.as_mut(), hands) {
            (None, _) => Some(held.hand),
            (Some(stretch), [Some(left), Some(right)]) => stretch.with(&[left, right], &frame),
            _ => None,
        }
    }

    /// [`Standalone::carry`], also by both hands, `dt` seconds after the last one.
    pub fn carry_in(&mut self, hands: [Option<Matrix34>; 2], head: &Matrix34, dt: f32) -> bool {
        /// How soon it faces the eyes again in one hand.
        const TURNS_IN_S: f32 = 0.12;
        let Some(frame) = self.frame else { return false };
        if let Some(stretch) = self.stretch.as_mut() {
            let [Some(left), Some(right)] = hands else { return false };
            let (to, size) = stretch.now(&[left, right], head, &frame);
            (self.frame, self.size) = (Some(to), Some(size));
            return true;
        }
        if !self.carry(hands, head) {
            return false;
        }
        if let Some(facing) = self.frame.filter(|_| self.turns) {
            let mut was = frame;
            (0..3).for_each(|i| was.m[i][3] = facing.m[i][3]);
            let to = super::camera_reposition::between(&was, &facing, 1.0 - (-dt.max(0.0) / TURNS_IN_S).exp());
            self.turns = space::dot(space::axis(&to, 0), space::axis(&facing, 0)) < 0.99999;
            self.frame = Some(to);
        }
        true
    }

    /// A turn while a hand holds it: it goes where that hand carries it ([`held_frame`]). A hand out of tracking leaves it where it was. Returns whether it moved.
    pub fn carry(&mut self, hands: [Option<Matrix34>; 2], head: &Matrix34) -> bool {
        let (Some(held), Some(frame)) = (self.held, self.frame) else { return false };
        let Some(hand) = hands[held.hand] else { return false };
        self.frame = Some(held_frame(&hand, held.at_hand, head, &frame));
        true
    }
}

/// Where `frame` is from `head`: how far round to the right of where it looks (radians, level), how far off on the floor, how far below the eyes.
fn round(frame: &Matrix34, head: &Matrix34) -> [f32; 3] {
    let back = space::axis(head, 2);
    let ahead = space::unit([-back[0], 0.0, -back[2]]).unwrap_or([0.0, 0.0, -1.0]);
    let to = space::sub(space::position(frame), space::position(head));
    let (on, aside) = (space::dot(to, ahead), space::dot(to, [-ahead[2], 0.0, ahead[0]]));
    [aside.atan2(on), on.hypot(aside), -to[1]]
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

    /// A controller at `(x, y, z)` turned `yaw` degrees to the left.
    fn hand(x: f32, y: f32, z: f32, yaw: f32) -> Matrix34 {
        head(x, y, z, yaw)
    }

    fn apart(a: V3, b: V3) -> f32 {
        space::length(space::sub(a, b))
    }

    /// Facing the eyes (its +Z towards them) and upright (no roll: its right is level).
    fn faces(frame: &Matrix34, eyes: V3) {
        let to = space::unit(space::sub(eyes, space::position(frame))).unwrap();
        assert!(space::dot(space::axis(frame, 2), to) > 0.999, "{frame:?} does not face {eyes:?}");
        assert!(space::axis(frame, 0)[1].abs() < 1e-4, "{frame:?} is rolled");
    }

    /// Batch 1202 round 4: taken, it goes with the controller at once and rigidly (moved, its middle moves as much; aimed, it swings about the controller at the
    /// same distance), always facing the eyes, upright, and no nearer them than `HELD_NEAREST_M`.
    #[test]
    fn held_it_goes_with_the_controller_and_faces_the_eyes() {
        let h = head(0.0, 1.6, 0.0, 0.0);
        let mut s = Standalone::default();
        s.ask(Ask::Toggle, &h);
        let middle = space::position(&s.frame().unwrap());
        let grip = hand(0.2, 1.2, -0.35, 0.0);
        assert_eq!(s.grip([false, true], [false, true], [None, Some(grip)], &h), Some(Grabbed::Taken(1)));
        assert_eq!(s.held(), Some(1));
        // Taken where it is: nothing jumps.
        assert!(s.carry([None, Some(grip)], &h));
        assert!(apart(space::position(&s.frame().unwrap()), middle) < 1e-4);
        // Moved 20 cm left and 10 up: so is it, the same turn.
        let moved = hand(0.0, 1.3, -0.35, 0.0);
        s.carry([None, Some(moved)], &h);
        let now = space::position(&s.frame().unwrap());
        assert!(apart(now, space::add(middle, [-0.2, 0.1, 0.0])) < 1e-4, "{now:?}");
        faces(&s.frame().unwrap(), space::position(&h));
        // Aimed 30 degrees to the left: it swings about the controller, as far from it as it was.
        let aimed = hand(0.0, 1.3, -0.35, 30.0);
        s.carry([None, Some(aimed)], &h);
        let swung = space::position(&s.frame().unwrap());
        assert!((apart(swung, space::position(&aimed)) - apart(now, space::position(&moved))).abs() < 1e-4);
        assert!(swung[0] < now[0] - 0.1, "{swung:?}");
        faces(&s.frame().unwrap(), space::position(&h));
        // Brought to the face: it stops short of the eyes.
        let close = hand(0.2, 1.4, 0.5, 0.0);
        s.carry([None, Some(close)], &h);
        assert!(apart(space::position(&s.frame().unwrap()), space::position(&h)) >= HELD_NEAREST_M - 1e-4);
        // Out of tracking: it stays.
        let was = s.frame();
        assert!(!s.carry([None, None], &h));
        assert_eq!(s.frame(), was);
    }

    /// A grip already held when the laser came, or pulled off the menu, never takes it; the other hand's take passes it over; the holder's let-go leaves it, and
    /// from then on it is not placed again however far or behind, until it closes.
    #[test]
    fn the_other_hand_takes_it_over_and_a_placement_stays_until_it_closes() {
        let h = head(0.0, 1.6, 0.0, 0.0);
        let mut s = Standalone::default();
        s.ask(Ask::Toggle, &h);
        let hands = [Some(hand(-0.2, 1.2, -0.3, 0.0)), Some(hand(0.2, 1.2, -0.3, 0.0))];
        assert_eq!(s.grip([false; 2], [true, true], hands, &h), None, "grips held, none pulled on it");
        assert_eq!(s.grip([true, false], [true, false], [None, hands[1]], &h), None, "a hand out of tracking takes nothing");
        assert_eq!(s.grip([true, false], [true, false], hands, &h), Some(Grabbed::Taken(0)));
        assert_eq!(s.grip([false; 2], [true, false], hands, &h), None, "held");
        assert_eq!(s.grip([false, true], [true, true], hands, &h), Some(Grabbed::Passed { from: 0, to: 1 }));
        assert_eq!(s.grip([false; 2], [false, true], hands, &h), None, "the first hand let go: the second still holds it");
        assert!(!s.follow(&head(0.0, 1.6, 0.0, 180.0)), "held, it is never placed again");
        s.carry([None, Some(hand(0.6, 1.4, -0.3, 0.0))], &h);
        let left = s.frame();
        assert_eq!(s.grip([false; 2], [false; 2], hands, &h), Some(Grabbed::LetGo(1)));
        assert_eq!(s.held(), None);
        for far in [head(0.0, 1.6, 0.0, 180.0), head(4.0, 1.6, 3.0, 0.0)] {
            assert!(!s.follow(&far), "left by a hand: it stays, behind or far");
            assert_eq!(s.frame(), left);
        }
        s.close();
        assert!(s.ask(Ask::Toggle, &h));
        assert!(s.follow(&head(0.0, 1.6, 0.0, 180.0)), "a new opening is placed again when behind, until a hand places it");
    }

    /// Its next opening is where a hand last left it from the head (to its right, as far, as low), from the head as it is then; left beyond the limits, at
    /// their edge.
    #[test]
    fn it_opens_where_a_hand_last_left_it_from_the_head() {
        let h = head(0.0, 1.6, 0.0, 0.0);
        let mut s = Standalone::default();
        s.ask(Ask::Toggle, &h);
        let grip = hand(0.0, 1.3, -0.4, 0.0);
        s.grip([true, false], [true, false], [Some(grip), None], &h);
        // To the right (20 degrees off where the head looks), 1.2 m away, 40 cm below the eyes.
        let (s20, c20) = 20f32.to_radians().sin_cos();
        let target = [1.2 * s20, 1.2, -1.2 * c20];
        let middle = space::position(&s.frame().unwrap());
        let moved = hand(target[0] - middle[0], 1.3 + target[1] - middle[1], -0.4 + target[2] - middle[2], 0.0);
        s.carry([Some(moved), None], &h);
        s.grip([false; 2], [false; 2], [Some(moved), None], &h);
        s.close();
        // Turned 90 degrees to the left, elsewhere: 20 degrees to the right of where it looks now, as far, as low.
        let turned = head(1.0, 1.7, 2.0, 90.0);
        s.ask(Ask::Toggle, &turned);
        let at = space::position(&s.frame().unwrap());
        let to = space::sub(at, space::position(&turned));
        assert!((to[0].hypot(to[2]) - 1.2).abs() < 1e-3, "{to:?}");
        assert!((to[1] + 0.4).abs() < 1e-3, "{to:?}");
        let ahead = [-1.0, 0.0, 0.0];
        let angle = space::dot(space::unit([to[0], 0.0, to[2]]).unwrap(), ahead).acos().to_degrees();
        assert!((angle - 20.0).abs() < 0.1 && to[2] < 0.0, "{to:?}: {angle} degrees, to the right of where it looks");
        faces(&s.frame().unwrap(), space::position(&turned));
        // Left far away and high above: it opens at the edges, in view.
        s.grip([true, false], [true, false], [Some(hand(0.0, 1.3, 1.6, 0.0)), None], &turned);
        s.carry([Some(hand(-3.0, 3.0, 4.0, 0.0)), None], &turned);
        s.grip([false; 2], [false; 2], [None, None], &turned);
        s.close();
        s.ask(Ask::Open, &h);
        let to = space::sub(space::position(&s.frame().unwrap()), space::position(&h));
        assert!((to[0].hypot(to[2]) - KEPT_FAR_M).abs() < 1e-3 && (to[1] - KEPT_MOST_ABOVE_M).abs() < 1e-3, "{to:?}");
        assert!(!needs_placing(&s.frame().unwrap(), &h), "in view");
    }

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
