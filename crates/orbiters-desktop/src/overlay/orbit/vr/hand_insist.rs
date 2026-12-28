//! What the eye keeps seeing is believed, whatever rule refused it (batch 1235, rows 20 and 21).
//!
//! [`Anchor::correct_from`] weighs one sighting at a time by strict rules: the head and the hand held still, less than a centimetre off is noise, a
//! centimetre needs two in a row. In the owner's session the video stayed a few centimetres, and once a third of a metre, off its screen while one or
//! another of these rules said no. Here every sighting counts, with how far it can be wrong for having been taken while something moved: several that
//! agree with each other, and not with where the video shows, move it.

use super::*;
use crate::hand_player::screen_watch::Doubt;

/// Nearer than this is where it should be: meters, degrees.
const OFF: [f32; 2] = [0.005, 1.2];
/// This far off, two sightings are enough; less, three.
const FAR: [f32; 2] = [0.03, 5.0];
/// They agree with each other within this, and their doubts.
const SAME: [f32; 2] = [0.004, 1.0];
/// They are this far apart in time at least: two pictures of the game at 38 a second, three at least.
const APART: [Duration; 2] = [Duration::from_millis(25), Duration::from_millis(70)];
/// One older than this says nothing about now.
const HOLDS: Duration = Duration::from_millis(1200);
/// With no place known, one that can be off by more than this is not one to start from.
const SURE: f32 = 0.05;

#[derive(Default)]
pub(super) struct Against {
    seen: Vec<(Rest, Instant, Doubt)>,
    last: Option<Instant>,
}

impl Against {
    pub(super) fn any(&self) -> bool {
        !self.seen.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.seen.clear();
    }

    pub(super) fn moved(&mut self, by: impl Fn(Rest) -> Rest) {
        for s in &mut self.seen {
            s.0 = by(s.0);
        }
    }
}

impl Anchor {
    /// A sighting taken at `at`, whether [`Anchor::correct_from`] used it or not: whether the video's place was moved to what this one and those
    /// before it say.
    pub fn insist(&mut self, now: Instant, at: Instant, seen: Rest, doubt: Doubt) -> bool {
        // Somebody else's hand moves it by itself, and a lost one is found again by its own rules.
        if self.friend || self.lost || self.reacquire_after.is_some() || self.trial.is_some() {
            self.against.clear();
            return false;
        }
        if self.changed.is_some_and(|start| at < start) || now.saturating_duration_since(at) > MAX_AGE || self.against.last.is_some_and(|t| at <= t) {
            return false;
        }
        self.against.last = Some(at);
        if self.rest.is_some_and(|r| !r.same_kind(&seen)) {
            self.against.clear();
            return false;
        }
        let mut doubt = doubt;
        if let (Rest::Room(_), Some(then), Some(&(_, latest))) = (seen, self.tracking_at(at), self.history.back()) {
            // Walked or turned since: by as much as that is not known to the millisecond.
            let (m, deg) = apart(&then, &latest);
            doubt.m += m * 0.5;
            doubt.deg += deg * 0.5;
        }
        let seen = self.current(seen, at);
        // Looked for again ([`Anchor::search`]) with the hand or the head moving: nothing says where it is but what is seen.
        if self.rest.is_none() && doubt.m > SURE {
            return false;
        }
        let (m, deg) = self.rest.map_or((f32::INFINITY, 0.0), |rest| apart(rest.local(), seen.local()));
        if self.rest.is_some() && self.stays(now, m, deg) {
            self.against.clear();
            return false;
        }
        if m <= OFF[0] + 1.5 * doubt.m && deg <= OFF[1] + 1.5 * doubt.deg {
            // (One that could be off by more than the others say nothing against them.)
            if doubt.m <= OFF[0] {
                self.against.clear();
            }
            return false;
        }
        let agrees = |other: &(Rest, Instant, Doubt)| {
            let (d, turn) = apart(other.0.local(), seen.local());
            other.0.same_kind(&seen) && d <= SAME[0] + doubt.m + other.2.m && turn <= SAME[1] + doubt.deg + other.2.deg
        };
        self.against.seen.retain(|s| at.saturating_duration_since(s.1) <= HOLDS && agrees(s));
        self.against.seen.push((seen, at, doubt));
        let far = m > FAR[0] || deg > FAR[1];
        let (needed, apart_by) = if far { (2, APART[0]) } else { (3, APART[1]) };
        let first = self.against.seen[0].1;
        if self.against.seen.len() < needed || at.saturating_duration_since(first) < apart_by {
            return false;
        }
        // Between them, the surer ones weighing more.
        let mut place = self.against.seen[0].0;
        let weight = |d: &Doubt| 1.0 / (0.001 + d.m);
        let mut sum = weight(&self.against.seen[0].2);
        for (other, _, d) in &self.against.seen[1..] {
            sum += weight(d);
            place = place.toward(other, weight(d) / sum);
        }
        let sure = self.against.seen.iter().all(|s| s.2.m <= OFF[0]);
        self.against.clear();
        self.rest = Some(place);
        self.pending = None;
        self.small = None;
        self.follows = false;
        self.checked = Some(now);
        // One taken in movement brought it near: looked at again at once, to place it exactly.
        self.burst_until = Some(now + if sure { BURST / 2 } else { BURST });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(x: f32) -> Matrix34 {
        let mut m = Matrix34::IDENTITY;
        m.m[0][3] = x;
        m.m[1][3] = 1.2;
        m
    }

    /// The game's pictures at 17, 25 and 38 a second, the video `off` its screen: how long until it is within 5 mm. `still`: what the watcher says of the
    /// head and hand; `noise`: how far off each sighting is, at random.
    fn until_right(off: f32, hz: f32, held: bool, still: bool, doubt: Doubt, noise: f32) -> Option<u64> {
        let start = Instant::now();
        let hand = pose(0.3);
        let hands = [None, Some(hand)];
        let kind = |p: Matrix34| if held { Rest::Hand(1, p) } else { Rest::Room(p) };
        let mut a = Anchor::default();
        a.update(start, held.then_some(1), false, 0, hands, None);
        a.rest = Some(kind(pose(off)));
        let mut seed = 9u32;
        let mut next = 0.0f32;
        let mut read = 0.0f32;
        for ms in (0..4000u64).step_by(11) {
            let now = start + Duration::from_millis(ms + 1);
            a.advance(now, Matrix34::IDENTITY);
            if held {
                a.draw_hand(now, hand);
            }
            a.environment(now, Some(1.6), 0, false);
            if ms as f32 >= next && a.due(now) {
                next = next.max(ms as f32 - 1000.0 / hz) + 1000.0 / hz;
                read += 1.0;
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let seen = kind(pose(noise * ((seed >> 16) as f32 / 32768.0 - 1.0)));
                // Drawn 60 ms before it is read.
                if ms > 60 {
                    let at = now - Duration::from_millis(60);
                    a.correct_from(now, at, seen, still, false, false);
                    a.insist(now, at, seen, doubt);
                }
            }
            if apart(a.rest.unwrap().local(), &pose(0.0)).0 <= 0.005 {
                println!("{off} m off at {hz} Hz, held {held}, still {still}: right after {ms} ms, {read} pictures");
                return Some(ms);
            }
        }
        None
    }

    /// As in the owner's pictures: half off its screen, and a few centimetres, with nothing holding still enough for the older rules. Never a second.
    #[test]
    fn a_screen_seen_off_its_place_comes_back_within_a_second() {
        for hz in [17.0, 25.0, 38.0] {
            for held in [false, true] {
                for still in [false, true] {
                    for off in [0.35, 0.12, 0.03, 0.009, 0.007] {
                        // (A hand that moves: only what is well past what its movement explains.)
                        let doubt = if still { Doubt::default() } else { Doubt { m: 0.001, deg: 0.2 } };
                        let took = until_right(off, hz, held, still, doubt, 0.001).unwrap_or_else(|| panic!("{off} m off at {hz} Hz, held {held}, still {still}: never"));
                        assert!(took < 700, "{off} m off at {hz} Hz, held {held}, still {still}: {took} ms");
                    }
                }
            }
        }
    }

    /// While the hand reaches fast, a sighting off by what its movement explains moves nothing; half a screen off still comes near.
    #[test]
    fn what_movement_explains_moves_nothing() {
        let doubt = Doubt { m: 0.03, deg: 3.0 };
        assert_eq!(until_right(0.04, 25.0, true, false, doubt, 0.0), None);
        assert!(until_right(0.35, 25.0, true, false, doubt, 0.0).unwrap() < 700);
    }

    /// Looked for again while the hand that carries it swings (batch 1235, the sandbox: asked then, it was never found, though the window and the mirror
    /// saw it sixteen times): two sightings that agree say where it is; ones that do not, or that movement makes unsure, do not.
    #[test]
    fn what_is_looked_for_in_movement_is_found() {
        let start = Instant::now();
        let ms = |n: u64| start + Duration::from_millis(n);
        let moving = Doubt { m: 0.012, deg: 1.5 };
        let sought = || {
            let mut a = Anchor::default();
            a.update(start, Some(1), false, 0, [None, Some(pose(0.3))], None);
            a.rest = Some(Rest::Hand(1, pose(0.4)));
            a.search(ms(10));
            a
        };
        let mut a = sought();
        assert!(!a.insist(ms(5), ms(5), Rest::Hand(1, pose(0.4)), moving), "taken before it was asked");
        assert!(!a.insist(ms(100), ms(60), Rest::Hand(1, pose(0.10)), moving), "one says nothing yet");
        assert!(a.insist(ms(150), ms(110), Rest::Hand(1, pose(0.12)), moving));
        let found = *a.rest.expect("found").local();
        assert!(apart(&found, &pose(0.11)).0 < 0.002, "{found:?}");
        let mut a = sought();
        for (i, x) in [0.1, 0.4, -0.2, 0.7].into_iter().enumerate() {
            assert!(!a.insist(ms(100 + 50 * i as u64), ms(60 + 50 * i as u64), Rest::Hand(1, pose(x)), moving), "{x}");
        }
        let mut a = sought();
        for i in 0..4 {
            assert!(!a.insist(ms(100 + 50 * i), ms(60 + 50 * i), Rest::Hand(1, pose(0.1)), Doubt { m: 0.2, deg: 9.0 }));
        }
        assert!(a.rest.is_none());
    }

    /// One wrong sighting among right ones, and wrong ones that do not agree with each other, move nothing.
    #[test]
    fn what_does_not_agree_moves_nothing() {
        let start = Instant::now();
        let mut a = Anchor::default();
        a.update(start, None, false, 0, [None; 2], None);
        a.rest = Some(Rest::Room(pose(0.0)));
        for (i, x) in [0.0, 0.2, 0.0, 0.0, -0.1, 0.0, 0.3, 0.1, -0.2, 0.05, 0.0].into_iter().enumerate() {
            let at = start + Duration::from_millis(60 * (i as u64 + 1));
            assert!(!a.insist(at, at, Rest::Room(pose(x)), Doubt::default()), "sighting {i}");
        }
        assert_eq!(*a.rest.unwrap().local(), pose(0.0));
        // Nor one from before the screen changed hands, or read twice.
        let at = start + Duration::from_secs(1);
        for _ in 0..4 {
            assert!(!a.insist(at, at, Rest::Room(pose(0.2)), Doubt::default()));
        }
        a.update(at + Duration::from_millis(50), Some(0), false, 0, [Some(pose(0.0)); 2], None);
        for i in 0..4 {
            assert!(!a.insist(at + Duration::from_millis(60), at + Duration::from_millis(i), Rest::Hand(0, pose(0.2)), Doubt::default()));
        }
    }

    /// Walked meanwhile: what was seen before is carried along with the room, and still counts.
    #[test]
    fn it_counts_through_a_step() {
        let start = Instant::now();
        let mut a = Anchor::default();
        a.update(start, None, false, 0, [None; 2], None);
        a.advance(start, Matrix34::IDENTITY);
        a.rest = Some(Rest::Room(pose(0.2)));
        let mut done = None;
        for i in 1..8u64 {
            let at = start + Duration::from_millis(50 * i);
            let mut room = Matrix34::IDENTITY;
            room.m[2][3] = 0.05 * i as f32;
            a.advance(at, room);
            let mut there = pose(0.0);
            there.m[2][3] = room.m[2][3];
            if a.insist(at, at, Rest::Room(there), Doubt::default()) {
                done.get_or_insert(i);
                assert!(apart(a.rest.unwrap().local(), &there).0 < 0.002);
                break;
            }
        }
        assert!(done.is_some_and(|i| i <= 3), "{done:?}");
    }
}
