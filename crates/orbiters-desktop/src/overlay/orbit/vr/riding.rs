//! A menu's parts on a hand, and on that hand still once the menu is closed: its closing effect (`overlay::closing`) goes on where the menu
//! would be, by the same way there (the hand foreseen, then smoothed or on each part's own spring), from where that was as it closed. Nothing
//! jumps, stops or changes its pace as the effect begins.

use super::layout::{character, Jelly, Smooth};
use crate::overlay::floating::space;
use crate::overlay::orbit::standalone::Standalone;
use crate::overlay::orbit::zones::Zone;
use orbiters_openvr::Matrix34;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// VRChat's frame at least this many of the headset's: a menu on the hand is told on its controller; under the second, in the room again.
const SLOW_FROM: f32 = 1.25;
const SLOW_UNTIL: f32 = 1.1;
/// A menu that shows changes its way only once VRChat's pace has stayed on the other side for this long: near the edge it wavers across it several
/// times in ten seconds (recorded, batch 1237), and each change is a small step of the menu.
const STAYED: Duration = Duration::from_millis(2500);
/// Not led for this long, a menu showed no more: its way is chosen anew.
const STILL_SHOWN: Duration = Duration::from_millis(500);
/// From the compositor's picture to its vsync, about.
const COMPOSED_S: f32 = 0.003;

/// How a menu that rides a hand is told to SteamVR. A place in the room is taken once for each frame of the game (batch 1237: 34 a second at
/// VRChat's 34 fps, where the headset shows 72), so the menu goes in steps; one told on the controller goes with the hand at every frame of the
/// headset. While VRChat keeps up with the headset the room is as even, and there it stays. The way is chosen as the menu comes, and kept while it
/// shows ([`STAYED`]). The open menu and what closes each have their own: they may go different ways in the same turn.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct OnController {
    slow: bool,
    /// When a menu that may go on the controller last showed, once VRChat's pace was known, and how long its frames were.
    shown: Option<(Instant, f32)>,
    /// Since when VRChat's pace asks for the other way, while a menu shows.
    pub(super) other_since: Option<Instant>,
    /// Whether it was told on the controller the last time, and how far ahead the law's hand was asked for then.
    led: Option<(bool, f32)>,
}

/// How far ahead of now the hand is asked for, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Leads {
    /// For the law that says where the menu is: smoothed, or on springs.
    pub(super) law: f32,
    /// For what it is told relative to, when it is told on the controller.
    pub(super) hand: Option<f32>,
    /// It goes the other way from this turn on: how far ahead the law's hand was asked for until now.
    pub(super) was: Option<f32>,
}

impl OnController {
    /// `frame` a frame of the headset's, `game` one of VRChat's (none: not known), `photons` from the headset's vsync to its light, `prediction` to
    /// the next vsync. On the controller the menu trails the hand by as much as it does in the room: that was set by eye against VRChat's own menu,
    /// and holds what a place in the room takes to be seen.
    pub(super) fn turn(&mut self, wanted: bool, frame: f32, game: Option<f32>, photons: f32, prediction: f32, now: Instant) -> Leads {
        let shown = self.shown.filter(|(at, _)| wanted && now.saturating_duration_since(*at) < STILL_SHOWN);
        self.choose(frame, game, shown.is_some(), now);
        let game = game.or(shown.map(|(_, game)| game));
        self.shown = game.filter(|_| wanted).map(|game| (now, game));
        let (law, hand) = Self::leads(frame, game.filter(|_| wanted && self.slow), photons, prediction);
        let was = self.led.replace((hand.is_some(), law)).filter(|(on, _)| *on != hand.is_some()).map(|(_, law)| law);
        Leads { law, hand, was }
    }

    /// Whether VRChat is slow: at once where no menu shows, else once its pace has stayed on the other side. Its pace not known is no slow one.
    fn choose(&mut self, frame: f32, game: Option<f32>, shown: bool, now: Instant) {
        let other = self.slow != game.is_some_and(|g| g >= frame * if self.slow { SLOW_UNTIL } else { SLOW_FROM });
        self.other_since = other.then(|| self.other_since.filter(|_| shown).unwrap_or(now));
        if self.other_since.is_some_and(|since| !shown || now.saturating_duration_since(since) >= STAYED) {
            self.slow = !self.slow;
            self.other_since = None;
        }
    }

    /// How far ahead the law's hand is asked for and, on the controller (`game`), the one the menu is told relative to.
    fn leads(frame: f32, game: Option<f32>, photons: f32, prediction: f32) -> (f32, Option<f32>) {
        let in_room = prediction + 2.0 * frame;
        let Some(game) = game else { return (in_room, None) };
        // A place in the room is told half a frame of the headset's before the game's next frame takes it, and stands for that whole frame.
        let seen = (frame + game) / 2.0 + COMPOSED_S + photons;
        // The less the hand is foreseen, the less of the forecast's trembling is in it.
        let hand = prediction.max(seen - in_room);
        (hand + in_room - seen, Some(hand))
    }
}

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
    /// The standalone menu a hand holds: its frame is what the parts ride, in the hand's stead.
    held: Option<Standalone>,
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
        self.held = None;
    }

    /// A turn of the standalone menu while the hand whose controller is `device` holds it. Its parts are told in its frame.
    pub(super) fn turn_held(&mut self, device: u32, menu: Standalone, frame: &Matrix34, now: Instant) {
        self.turn(device, Smooth::at(frame), 0.0, now);
        self.held = Some(menu);
    }

    /// The standalone menu these ride, if they do.
    pub(super) fn held(&mut self) -> Option<&mut Standalone> {
        self.held.as_mut()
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

    /// The hand is asked for at another moment from now on, `by` from where it was until now: all goes on from there, so nothing jumps.
    pub(super) fn carry(&mut self, by: &Matrix34) {
        if let Some(((smooth, _), _)) = self.eased.as_mut() {
            smooth.carry(by);
        }
        for part in self.parts.values_mut() {
            part.at = space::compose(by, &part.at);
            if let Some((spring, _)) = part.spring.as_mut() {
                spring.carry(by);
            }
        }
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
    use space::V3;
    use std::time::Duration;

    fn hand(t: f32) -> Matrix34 {
        let (s, c) = (0.8 * t).sin_cos();
        Matrix34 { m: [[c, 0.0, s, 0.2 + 0.7 * t], [0.0, 1.0, 0.0, 1.1 + 0.1 * (9.0 * t).sin()], [-s, 0.0, c, -0.3]] }
    }

    fn on_hand(x: f32) -> Matrix34 {
        Matrix34 { m: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.05], [0.0, 0.0, 1.0, -0.02]] }
    }

    /// The standalone menu closed while a hand holds it goes on as that hand would carry it open, its parts in their places on it.
    #[test]
    fn a_held_menu_that_closes_goes_on_with_the_hand_that_holds_it() {
        let head = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.6], [0.0, 0.0, 1.0, 0.0]] };
        let (start, dt) = (Instant::now(), 1.0 / 72.0);
        let mut open = Standalone::default();
        assert!(open.ask(crate::overlay::orbit::standalone::Ask::Open, &head));
        open.grip([true, false], [true, false], [Some(hand(0.0)), None], &head);
        assert_eq!(open.held(), Some(0));
        open.carry([Some(hand(dt)), None], &head);
        let frame = open.frame().unwrap();
        let mut riding = Riding::default();
        riding.turn_held(4, open, &frame, start);
        for (zone, x) in [(Zone::SheetBack, 0.0), (Zone::WingAll, 0.3)] {
            riding.part(zone, on_hand(x), None, space::compose(&frame, &on_hand(x)), start);
        }
        let mut going = riding.of(&[Zone::SheetBack, Zone::WingAll]);
        for n in 2..40 {
            let hands = [Some(hand(n as f32 * dt)), None];
            open.carry(hands, &head);
            let menu = going.held().unwrap();
            menu.carry(hands, &head);
            let to = menu.frame();
            going.step(to.as_ref(), n as f32 * dt, start + Duration::from_secs_f32(n as f32 * dt));
            for (zone, x) in [(Zone::SheetBack, 0.0), (Zone::WingAll, 0.3)] {
                assert!(space::near(&going.at(zone).unwrap(), &space::compose(&open.frame().unwrap(), &on_hand(x)), 0.0002, 1e-4), "{zone:?} at {n}");
            }
        }
        riding.turn(4, Smooth::at(&frame), 0.0, start);
        assert!(riding.held().is_none(), "on a hand again");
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

    #[test]
    fn a_menu_goes_on_the_controller_while_the_game_is_slower_than_the_headset() {
        let (mut way, now) = (OnController::default(), Instant::now());
        let f = 1.0 / 72.0;
        // (No menu shows between these: `false` first.)
        let mut on = |wanted, game: Option<f32>| {
            way.turn(false, f, game, 0.011, 0.01, now);
            way.turn(wanted, f, game, 0.011, 0.01, now).hand.is_some()
        };
        assert!(!on(true, None) && !on(true, Some(f)) && !on(true, Some(1.2 * f)), "the game keeps up, or is not known");
        assert!(on(true, Some(1.3 * f)) && on(true, Some(1.15 * f)), "slow, and near the edge it stays");
        assert!(!on(false, Some(2.0 * f)) && on(true, Some(2.0 * f)), "only what is to go there");
        assert!(!on(true, Some(1.05 * f)) && !on(true, Some(1.2 * f)) && !on(true, None));
        assert_eq!(way.turn(true, f, Some(f), 0.011, 0.01, now), Leads { law: 0.01 + 2.0 * f, hand: None, was: None }, "in the room as ever");
        for game in [1.3, 2.0, 3.0, 4.5, 8.0] {
            way.turn(false, f, Some(game * f), 0.011, 0.01, now);
            let leads = way.turn(true, f, Some(game * f), 0.011, 0.01, now);
            assert!(leads.law >= -1e-6 && leads.hand.is_some_and(|h| h >= 0.01), "nothing is asked of the past: {game} {leads:?}");
        }
    }

    /// VRChat's pace as it was recorded, near the edge and well under it: a menu that shows keeps its way until the pace has stayed on the other side.
    #[test]
    fn a_menu_that_shows_changes_its_way_only_once_the_pace_has_stayed() {
        use crate::overlay::frames::recorded::{paces, steady, AT_36, WAVERING};
        let f = 1.0f32 / 72.0;
        // When the way changes, in seconds from the start: a menu that comes at a pace of `first` headset frames and shows on, or (`shows` off) as chosen at once each time.
        let changes = |first: f32, paces: &[(f64, f32)], shows: bool| -> Vec<f64> {
            let (mut way, start) = (OnController::default(), Instant::now());
            way.turn(true, f, Some(first * f), 0.011, 0.01, start);
            let mut on = way.slow;
            assert_eq!(on, first >= SLOW_FROM);
            let (mut next, mut game, mut out) = (0, first * f, Vec::new());
            for n in 1..(paces.last().unwrap().0 * 72.0) as usize {
                let t = n as f64 / 72.0;
                while next < paces.len() && paces[next].0 <= t {
                    game = paces[next].1;
                    next += 1;
                }
                way.turn(shows, f, Some(game), 0.011, 0.01, start + Duration::from_secs_f64(t));
                if std::mem::replace(&mut on, way.slow) != way.slow {
                    out.push(t);
                }
            }
            out
        };
        let wavering = paces(WAVERING);
        assert!(wavering.iter().any(|p| p.1 < SLOW_UNTIL * f) && wavering.iter().any(|p| p.1 > SLOW_FROM * f));
        for first in [1.0, 2.0] {
            let (kept, at_once) = (changes(first, &wavering, true), changes(first, &wavering, false));
            assert!(kept.len() <= 1, "from {first}: {kept:?}");
            assert!(at_once.len() >= 8, "what the keeping is for: {at_once:?}");
        }
        // It stays slow, it stays quick: once, some two and a half seconds after.
        let (slow, quick) = (paces(AT_36), steady(1.0, 8.0));
        for (first, pace) in [(1.0, &slow), (2.0, &quick)] {
            let once = changes(first, pace, true);
            assert!(once.len() == 1 && (2.4..4.5).contains(&once[0]), "from {first}: {once:?}");
        }
        assert!(changes(2.0, &slow, true).is_empty() && changes(1.0, &quick, true).is_empty());
        assert!(changes(1.0, &steady(1.2, 8.0), true).is_empty() && changes(2.0, &steady(1.2, 8.0), true).is_empty(), "between the two nothing changes");
        // Its pace not known any more is no slow one, by the same rule; known for the first time, it says at once.
        let (mut way, start) = (OnController::default(), Instant::now());
        let mut on = |game: Option<f32>, ms: u64| way.turn(true, f, game.map(|g| g * f), 0.011, 0.01, start + Duration::from_millis(ms)).hand.is_some();
        assert!(!on(None, 0) && on(Some(2.0), 10));
        assert!((2..250).all(|n| on(None, n * 10)) && !on(None, 2600));
    }

    /// The open menu and what closes, each with its own way: neither is moved by the other's going another way.
    #[test]
    fn a_menu_and_what_closes_beside_it_each_keep_their_own_way() {
        let (f, now) = (1.0f32 / 72.0, Instant::now());
        let mut menu = OnController::default();
        assert_eq!(menu.turn(false, f, Some(2.0 * f), 0.011, 0.01, now).was, None);
        let mut effect = menu;
        let first = effect.turn(true, f, Some(2.0 * f), 0.011, 0.01, now);
        assert!(first.hand.is_some() && first.was == Some(0.01 + 2.0 * f), "it goes on from the menu's");
        for n in 1..60 {
            let now = now + Duration::from_millis(14 * n);
            assert_eq!(menu.turn(false, f, Some(2.0 * f), 0.011, 0.01, now).was, None);
            assert_eq!(effect.turn(true, f, Some(2.0 * f), 0.011, 0.01, now).was, None);
        }
    }

    /// A page 30 cm from a hand that swings, as SteamVR shows it: told in the room it stands for a whole frame of the game, told on the controller it goes
    /// at every frame of the headset, by the same law and as far behind the hand.
    #[test]
    fn on_the_controller_a_page_goes_evenly_and_as_far_behind_the_hand() {
        let (f, photons, page) = (1.0f32 / 72.0, 0.011f32, on_hand(0.3));
        let swing = |t: f32| {
            let (s, c) = (0.25 * (4.0 * t).sin()).sin_cos();
            Matrix34 { m: [[c, 0.0, s, 0.2 * (5.0 * t).sin()], [0.0, 1.0, 0.0, 1.1], [-s, 0.0, c, -0.3]] }
        };
        for game in [1.5f32, 2.0, 3.0] {
            let shown = |on: bool| -> Vec<(f32, V3)> {
                let (mut way, start) = (OnController::default(), Instant::now());
                let mut smooth = Smooth::at(&swing(0.0));
                let mut told: Vec<(f32, Matrix34)> = Vec::new();
                let mut seen = Vec::new();
                for n in 0..500 {
                    let t = n as f32 * f;
                    let leads = way.turn(on, f, Some(game * f), photons, f, start + Duration::from_secs_f32(t));
                    let at = space::compose(&smooth.step(&swing(t + leads.law), 0.035, f), &page);
                    told.push((t, leads.hand.map_or(at, |lead| space::compose(&space::inverse(&swing(t + lead)), &at))));
                    // The compositor's picture just before the next vsync, with what the game's last frame took.
                    let picture = t + f - COMPOSED_S;
                    let taken = ((picture - 0.004) / (game * f)).floor() * game * f + 0.004;
                    let Some((_, place)) = told.iter().rev().find(|(when, _)| *when <= taken) else { continue };
                    let light = t + f + photons;
                    seen.push((light, space::position(&if on { space::compose(&swing(light), place) } else { *place })));
                }
                seen.split_off(100)
            };
            // By how much it trails, and how unevenly it goes.
            let measure = |seen: &[(f32, V3)]| {
                let off = |late: f32| seen.iter().map(|(t, at)| space::length(space::sub(*at, space::position(&space::compose(&swing(t - late), &page)))).powi(2)).sum::<f32>();
                let late = (0..80).map(|ms| ms as f32 / 1000.0).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap();
                let uneven = seen.windows(3).map(|w| space::length(space::add(space::sub(w[2].1, w[1].1), space::sub(w[0].1, w[1].1))).powi(2)).sum::<f32>() / seen.len() as f32;
                (late, uneven.sqrt())
            };
            let ((room, room_uneven), (hand, hand_uneven)) = (measure(&shown(false)), measure(&shown(true)));
            assert!((room - hand).abs() <= 0.006, "{game}: {room} s behind in the room, {hand} on the controller");
            assert!(hand_uneven < 0.35 * room_uneven, "{game}: uneven by {hand_uneven} m, in the room {room_uneven}");
        }
    }

    /// Told the other way from one turn to the next (the setting, VRChat's pace, the menu closing), a menu on a moving hand stays as far behind it: it does not
    /// leap, nor drift to where it will be.
    #[test]
    fn going_to_the_controller_and_back_does_not_leap() {
        let (f, game, photons) = (1.0f32 / 72.0, 2.0f32 / 72.0, 0.011f32);
        let hand = |t: f32| Matrix34 { m: [[1.0, 0.0, 0.0, 0.5 * t], [0.0, 1.0, 0.0, 1.1], [0.0, 0.0, 1.0, -0.3]] };
        // How far behind the hand it is seen at each turn, in metres; `carried`: as it is, or with nothing done about it.
        let behind = |carried: bool| -> Vec<[f32; 2]> {
            let (mut way, mut riding) = (OnController::default(), Riding::default());
            let start = Instant::now();
            riding.turn(3, Smooth::at(&hand(0.0)), 0.035, start);
            riding.part(Zone::SheetBack, on_hand(0.0), None, hand(0.0), start);
            riding.part(Zone::WingAll, on_hand(0.0), Some((Jelly::at(&hand(0.0)), 0.5)), hand(0.0), start);
            (1..240).map(|n| {
                let t = n as f32 * f;
                let leads = way.turn((80..160).contains(&n), f, Some(game), photons, f, start + Duration::from_secs_f32(t));
                if let Some(was) = leads.was.filter(|_| carried) {
                    riding.carry(&space::compose(&hand(t + leads.law), &space::inverse(&hand(t + was))));
                }
                riding.step(Some(&hand(t + leads.law)), 0.0, start + Duration::from_secs_f32(t));
                // Seen when a place in the room is, on average, or as far from the hand as it was told.
                let off = |zone| match leads.hand {
                    Some(lead) => space::position(&hand(t + lead))[0] - space::position(&riding.at(zone).unwrap())[0],
                    None => space::position(&hand(t + (f + game) / 2.0 + COMPOSED_S + photons))[0] - space::position(&riding.at(zone).unwrap())[0],
                };
                [off(Zone::SheetBack), off(Zone::WingAll)]
            }).collect()
        };
        for (n, what) in ["a page", "a tile on its spring"].into_iter().enumerate() {
            let spread = |b: Vec<[f32; 2]>| b[60..].iter().map(|x| x[n]).fold(f32::MIN, f32::max) - b[60..].iter().map(|x| x[n]).fold(f32::MAX, f32::min);
            let (as_it_is, with_nothing) = (spread(behind(true)), spread(behind(false)));
            assert!(as_it_is < 0.002, "{what}: {as_it_is} m");
            assert!(with_nothing > 0.004, "{what}: it is what the carrying is for: {with_nothing} m");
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
