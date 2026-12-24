//! A menu's parts on a hand, and on that hand still once the menu is closed: its closing effect (`overlay::closing`) goes on where the menu
//! would be, by the same way there (the hand foreseen, then smoothed or on each part's own spring), from where that was as it closed. Nothing
//! jumps, stops or changes its pace as the effect begins.

use super::layout::{character, Jelly, Smooth};
use crate::overlay::floating::space;
use crate::overlay::orbit::zones::Zone;
use orbiters_openvr::Matrix34;
use std::collections::HashMap;
use std::time::Instant;

/// A part that rides the hand.
#[derive(Clone, Copy, Debug)]
struct Part {
    /// Its place in the hand's space.
    on_hand: Matrix34,
    /// On a spring: that spring, and how soft it is.
    spring: Option<(Jelly, f32)>,
    /// When it was last moved, and where it is.
    moved: Instant,
    at: Matrix34,
    /// Said this turn: one that is not was up until the turn before.
    fresh: bool,
}

/// How a rigid part's way to the hand is smoothed: where that is, and its time constant in seconds.
type Eased = (Smooth, f32);

#[derive(Clone, Debug, Default)]
pub(super) struct Riding {
    /// The controller, and how the hand is smoothed for what has no spring, as of `eased_at`.
    device: Option<u32>,
    eased: Option<(Eased, Instant)>,
    parts: HashMap<Zone, Part>,
}

impl Riding {
    /// A turn of the menus with them on the controller `device`. The parts told with [`Riding::part`] ride it; those not told any more are
    /// kept for this one turn, in which they may leave with an effect.
    pub(super) fn turn(&mut self, device: u32, smooth: Smooth, constant: f32, now: Instant) {
        if self.device != Some(device) {
            self.parts.clear();
        }
        self.parts.retain(|_, p| std::mem::take(&mut p.fresh));
        self.device = Some(device);
        self.eased = Some(((smooth, constant), now));
    }

    pub(super) fn part(&mut self, zone: Zone, on_hand: Matrix34, spring: Option<(Jelly, f32)>, at: Matrix34, now: Instant) {
        self.parts.insert(zone, Part { on_hand, spring, moved: now, at, fresh: true });
    }

    /// These parts are up and ride no hand (any more).
    pub(super) fn off(&mut self, zones: impl Iterator<Item = Zone>) {
        if !self.parts.is_empty() {
            zones.for_each(|z| drop(self.parts.remove(&z)));
        }
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Only these, for their effect.
    pub(super) fn of(&self, zones: &[Zone]) -> Self {
        Self { parts: self.parts.iter().filter(|(z, _)| zones.contains(z)).map(|(z, p)| (*z, *p)).collect(), ..self.clone() }
    }

    /// The controller, while something rides it.
    pub(super) fn device(&self) -> Option<u32> {
        self.device.filter(|_| !self.parts.is_empty())
    }

    pub(super) fn rides(&self, zone: Zone) -> bool {
        self.parts.contains_key(&zone)
    }

    /// Where a part is now.
    pub(super) fn at(&self, zone: Zone) -> Option<Matrix34> {
        self.parts.get(&zone).map(|p| p.at)
    }

    /// The hand is to be at `hand` (none: not tracked now, and all stays where it is until it is), `seconds` in the springs' own time.
    pub(super) fn step(&mut self, hand: Option<&Matrix34>, seconds: f32, now: Instant) {
        let since = |then: &mut Instant| now.saturating_duration_since(std::mem::replace(then, now)).as_secs_f32();
        let smooth = self.eased.as_mut().map(|((smooth, constant), at)| {
            let dt = since(at);
            hand.map(|hand| smooth.step(hand, *constant, dt))
        });
        for (zone, part) in &mut self.parts {
            let dt = since(&mut part.moved);
            let (Some(hand), Some(Some(smooth))) = (hand, smooth) else { continue };
            part.at = match part.spring.as_mut() {
                Some((spring, soft)) => spring.step(&space::compose(hand, &part.on_hand), *soft, character(*zone, seconds), dt),
                None => space::compose(&smooth, &part.on_hand),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn hand(t: f32) -> Matrix34 {
        let (s, c) = (0.8 * t).sin_cos();
        Matrix34 { m: [[c, 0.0, s, 0.2 + 0.7 * t], [0.0, 1.0, 0.0, 1.1 + 0.1 * (9.0 * t).sin()], [-s, 0.0, c, -0.3]] }
    }

    fn on_hand(x: f32) -> Matrix34 {
        Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.05], [0.0, 0.0, 1.0, -0.02]] }
    }

    /// The parts of a closed menu go where the open one's would have, turn by turn, whatever the rate: a tile on its spring, a page smoothed.
    #[test]
    fn a_closed_menu_goes_on_where_the_open_one_would_be() {
        for hz in [17.0f32, 45.0, 72.0, 90.0] {
            let (start, dt) = (Instant::now(), 1.0 / hz);
            let (mut smooth, mut spring) = (Smooth::at(&hand(0.0)), Jelly::at(&space::compose(&hand(0.0), &on_hand(0.3))));
            let mut riding = Riding::default();
            let mut ride: Option<Riding> = None;
            let closes = (0.4 * hz) as usize;
            for n in 1..=(1.2 * hz) as usize {
                let (t, now) = (n as f32 * dt, start + Duration::from_secs_f64(n as f64 / f64::from(hz)));
                // What the open menu does (`OrbitVr::update_inner`).
                let eased = smooth.step(&hand(t), 0.035, dt);
                let page = space::compose(&eased, &on_hand(0.0));
                let tile = spring.step(&space::compose(&hand(t), &on_hand(0.3)), 0.6, character(Zone::WingAll, t), dt);
                match ride.as_mut() {
                    None => {
                        riding.turn(3, smooth, 0.035, now);
                        riding.part(Zone::SheetBack, on_hand(0.0), None, page, now);
                        riding.part(Zone::WingAll, on_hand(0.3), Some((spring, 0.6)), tile, now);
                        if n == closes {
                            ride = Some(riding.of(&[Zone::SheetBack, Zone::WingAll]));
                        }
                    }
                    Some(ride) => {
                        ride.step(Some(&hand(t)), t, now);
                        for (zone, open) in [(Zone::SheetBack, page), (Zone::WingAll, tile)] {
                            let off = space::length(space::sub(space::position(&ride.at(zone).unwrap()), space::position(&open)));
                            assert!(off < 0.0002, "{zone:?} at {hz} Hz, {t} s: {} mm", off * 1000.0);
                            assert!(space::near(&ride.at(zone).unwrap(), &open, 0.001, 1e-4));
                        }
                    }
                }
            }
        }
    }

    /// What was up the turn before may leave this turn and no later; what stands in the room rides nothing; a hand not tracked keeps all still.
    #[test]
    fn only_what_rode_the_hand_rides_it() {
        let now = Instant::now();
        let mut riding = Riding::default();
        let turn = |zones: &[Zone], riding: &mut Riding| {
            riding.turn(3, Smooth::at(&hand(0.0)), 0.0, now);
            zones.iter().for_each(|z| riding.part(*z, on_hand(0.0), None, space::compose(&hand(0.0), &on_hand(0.0)), now));
        };
        turn(&[Zone::SheetBack, Zone::WingAll], &mut riding);
        turn(&[Zone::WingAll], &mut riding);
        assert!(riding.rides(Zone::SheetBack), "it closes in this turn");
        let page = riding.of(&[Zone::SheetBack]);
        assert!(page.rides(Zone::SheetBack) && !page.rides(Zone::WingAll) && page.device() == Some(3));
        turn(&[Zone::WingAll], &mut riding);
        assert!(!riding.rides(Zone::SheetBack) && riding.rides(Zone::WingAll));
        let mut lost = riding.clone();
        let before = lost.at(Zone::WingAll).unwrap();
        lost.step(None, 0.0, now + Duration::from_millis(14));
        assert_eq!(lost.at(Zone::WingAll).unwrap().m, before.m);
        lost.step(Some(&hand(0.1)), 0.0, now + Duration::from_millis(28));
        assert!(!space::near(&lost.at(Zone::WingAll).unwrap(), &before, 0.01, 1e-3), "tracked again it follows");
        riding.off([Zone::WingAll].into_iter());
        assert_eq!(riding.device(), None);
    }
}
