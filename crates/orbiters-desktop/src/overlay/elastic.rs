//! How a list gives past its ends and comes back, as AppKit's and UIKit's scroll views do, and VRChat's own menus (Enzo, on a Mac: "the
//! apple like scroll stretch / bounce, to make it feel more natural to mac users. Also note that vrchat also have that effect").
//!
//! Pulled past an end, a list follows less and less: Apple's rubber band, (1 - 1 / (x c / d + 1)) d for a pull x in a view d long, with
//! c 0.55 ([`band`]). Let go there, or carried into an end by a throw or macOS's momentum, a critically damped spring brings it back to its
//! end ([`spring`]): past it in proportion to its speed, then home in about half a second, never beyond its end the other way. A trackpad's
//! scroll ([`Trackpad`]) goes with the fingers and macOS's momentum one to one within the ends; the spring takes over from the momentum as
//! it reaches an end, and what is left of that momentum is ignored.

use std::time::{Duration, Instant};

/// Apple's rubber band's constant: of a pull as long as the view, a little over a third shows.
pub const FOLLOWS: f32 = 0.55;
/// The spring that brings a list back to its end, critically damped, in radians a second: out by 100 units at rest, it is within a third of a unit of
/// its end 0.46 s later; carried into its end at 2000 units a second, it goes 41 past it and is back within 0.55 s of reaching it.
pub const RETURN: f32 = 18.0;
/// The fastest a list runs past its end, in its units a second: it goes no further past than this / (RETURN e), 61 units.
pub const PAST_SPEED: f32 = 3000.0;
/// How far from its end, and how slow, a list coming back is at rest there.
pub const REST_WITHIN: f32 = 0.3;
pub const REST_BELOW: f32 = 8.0;

/// Where a list is shown for a place `wanted`, from 0 to `max`, in a view `length` long: within its ends where it is wanted; past them less and
/// less, never as far as the view is long.
pub fn band(wanted: f32, max: f32, length: f32) -> f32 {
    let d = length.max(1.0);
    let past = |x: f32| (1.0 - 1.0 / (x * FOLLOWS / d + 1.0)) * d;
    if wanted < 0.0 {
        -past(-wanted)
    } else if wanted > max {
        max + past(wanted - max)
    } else {
        wanted
    }
}

/// Where a list shown at `shown` was wanted, for [`band`]: the same within its ends, further out past them.
pub fn unband(shown: f32, max: f32, length: f32) -> f32 {
    let d = length.max(1.0);
    let unpast = |b: f32| {
        let b = b.min(d * 0.999);
        b / ((d - b) * FOLLOWS / d)
    };
    if shown < 0.0 {
        -unpast(-shown)
    } else if shown > max {
        max + unpast(shown - max)
    } else {
        shown
    }
}

/// A list at `x` going at `v` (its units a second), past its end `end`, `dt` seconds later: pulled back by a critically damped spring, exactly
/// (no step of time flings it).
pub fn spring(x: f32, v: f32, end: f32, dt: f32) -> (f32, f32) {
    let (y, w) = (x - end, RETURN);
    let c = v + w * y;
    let fade = (-w * dt).exp();
    (end + (y + c * dt) * fade, (c - w * (y + c * dt)) * fade)
}

/// What a trackpad's scroll event is part of, as macOS says it: the fingers on it (laid, moving or still), lifting, macOS's momentum after them,
/// or the end of it all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub enum Scrolled {
    Fingers,
    Lifted,
    Momentum,
    Over,
}

/// What a trackpad's event did to a list ([`Trackpad::event`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Moved {
    /// Nothing (macOS's momentum after the spring took over, or the end of it all).
    Nothing,
    /// It shows here now: where the fingers or the momentum have it.
    To(f32),
    /// It shows here and goes at this speed, its units a second: the spring has it from now on (let go past an end, or carried into one by
    /// the momentum).
    Bounce(f32, f32),
}

/// A trackpad's scroll under way: where the fingers and the momentum have taken the list (past its ends too, what the band shows less of),
/// how fast what shows goes, since when the fingers are off with no momentum yet, and when it was last heard of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    pub raw: f32,
    speed: f32,
    moved: Option<(Instant, f32)>,
    lifted: Option<Instant>,
    momentum: bool,
    last: Instant,
}

/// A list's trackpad: the scroll under way, and whether what is left of macOS's momentum is nothing now (the spring has the list).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trackpad {
    pub glide: Option<Glide>,
    bounced: bool,
}

/// How long after the fingers lift macOS's momentum may take to begin; how long momentum, or fingers at rest on the trackpad, may say nothing
/// before the scroll is taken to be over (an end that never came).
const MOMENTUM_COMES: Duration = Duration::from_millis(60);
const MOMENTUM_LOST: Duration = Duration::from_millis(400);
const FINGERS_LOST: Duration = Duration::from_millis(1500);
/// How long a speed is measured over: the last moments of it, as what counts is how it left the fingers.
const SPEED_OVER: f32 = 0.03;

impl Glide {
    fn measure(&mut self, to: f32, now: Instant) {
        match self.moved {
            Some((at, was)) => {
                let dt = now.duration_since(at).as_secs_f32();
                if dt > 0.001 {
                    self.speed += ((to - was) / dt - self.speed) * (dt / SPEED_OVER).min(1.0);
                    self.moved = Some((now, to));
                }
            }
            None => self.moved = Some((now, to)),
        }
    }
}

impl Trackpad {
    /// One event of a trackpad's: the list by `by` of its units (towards its end positive), as `how` says, shown at `shown` now, from 0 to
    /// `max`, in a view `length` long. `elastic`: past its ends it gives and comes back (else it stops at them: Reduce motion).
    pub fn event(&mut self, shown: f32, by: f32, how: Scrolled, max: f32, length: f32, elastic: bool, now: Instant) -> Moved {
        match how {
            Scrolled::Over => {
                *self = Trackpad::default();
                return Moved::Nothing;
            }
            Scrolled::Momentum if self.bounced => return Moved::Nothing,
            Scrolled::Fingers => self.bounced = false,
            _ => {}
        }
        // (laid on a list that moves, it stops where it shows: past its end too)
        let from = if elastic { unband(shown, max, length) } else { shown.clamp(0.0, max) };
        let glide = self.glide.get_or_insert(Glide { raw: from, speed: 0.0, moved: None, lifted: None, momentum: false, last: now });
        glide.last = now;
        glide.momentum = how == Scrolled::Momentum;
        glide.lifted = (how == Scrolled::Lifted).then_some(glide.lifted.unwrap_or(now));
        // (macOS's momentum knows nothing of the list's end; nor the fingers of how far past it nothing more shows)
        let far = 2.0 * length.max(1.0);
        glide.raw = if elastic { (glide.raw + by).clamp(-far, max + far) } else { (glide.raw + by).clamp(0.0, max) };
        let to = if elastic { band(glide.raw, max, length) } else { glide.raw };
        // (the momentum's speed up to its end, where it went one to one; the fingers' as what shows went)
        let inside = glide.speed;
        glide.measure(to, now);
        let past = glide.raw < 0.0 || glide.raw > max;
        // Carried into its end by the momentum, or let go past it: the spring has it, at the speed it had, and the rest of the momentum is
        // nothing.
        if elastic && past && matches!(how, Scrolled::Momentum | Scrolled::Lifted) {
            let speed = if how == Scrolled::Momentum { inside } else { glide.speed }.clamp(-PAST_SPEED, PAST_SPEED);
            *self = Trackpad { glide: None, bounced: true };
            return Moved::Bounce(to, speed);
        }
        Moved::To(to)
    }

    /// Ends the scroll under way when it is over by what was heard: the fingers left with no momentum after them, or nothing more came of it.
    /// Whether one ended.
    pub fn expire(&mut self, now: Instant) -> bool {
        let over = self.glide.is_some_and(|g| {
            let quiet = now.saturating_duration_since(g.last);
            g.lifted.is_some_and(|t| now.saturating_duration_since(t) >= MOMENTUM_COMES) || quiet >= if g.momentum { MOMENTUM_LOST } else { FINGERS_LOST }
        });
        if over {
            self.glide = None;
        }
        over
    }

    /// The fingers or the momentum have the list now.
    pub fn holds(&self) -> bool {
        self.glide.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apple's own curve, within the ends one to one, and never as far as the view.
    #[test]
    fn a_pull_past_an_end_shows_as_apple_s_rubber_band_says() {
        assert_eq!(band(300.0, 1000.0, 500.0), 300.0);
        let want = (1.0 - 1.0 / (100.0 * 0.55 / 500.0 + 1.0)) * 500.0;
        assert!((band(-100.0, 1000.0, 500.0) + want).abs() < 1e-3 && (band(1100.0, 1000.0, 500.0) - 1000.0 - want).abs() < 1e-3);
        assert!(band(-1e6, 1000.0, 500.0) > -500.0);
        for x in [-900.0, -120.0, -3.0, 0.0, 400.0, 1000.0, 1007.0, 1600.0] {
            assert!((unband(band(x, 1000.0, 500.0), 1000.0, 500.0) - x).abs() < 0.05, "{x}");
        }
        // A list shorter than its view gives too.
        assert!(band(-40.0, 0.0, 500.0) < 0.0 && band(40.0, 0.0, 500.0) > 0.0);
    }

    /// Let go past its end it comes home in about half a second and never beyond; carried into it, it goes past in proportion to its speed.
    #[test]
    fn the_spring_brings_it_home_without_going_beyond() {
        let run = |mut x: f32, mut v: f32| {
            let (mut t, mut furthest, mut crossed) = (0.0f32, x, false);
            while !(x.abs() < REST_WITHIN && v.abs() < REST_BELOW) {
                (x, v) = spring(x, v, 0.0, 1.0 / 120.0);
                t += 1.0 / 120.0;
                furthest = furthest.max(x);
                crossed |= x < 0.0;
                assert!(t < 2.0);
            }
            (t, furthest, crossed)
        };
        for out in [40.0, 100.0, 200.0] {
            let (t, _, crossed) = run(out, 0.0);
            assert!(!crossed && (0.35..0.55).contains(&t), "{out}: {t}");
        }
        let (slow, fast) = (run(0.0, 1000.0).1, run(0.0, 2000.0).1);
        assert!((fast / slow - 2.0).abs() < 0.01 && (fast - 2000.0 / (RETURN * std::f32::consts::E)).abs() < 0.5, "{slow} {fast}");
        // A long frame is the same as many short ones.
        let (mut a, mut b) = ((150.0, -300.0), spring(150.0, -300.0, 0.0, 0.25));
        for _ in 0..25 {
            a = spring(a.0, a.1, 0.0, 0.01);
        }
        assert!((a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-2);
        b = spring(-5.0, 0.0, -5.0, 0.1);
        assert_eq!(b, (-5.0, 0.0), "at its end at rest, it stays");
    }

    /// The trackpad: one to one within the ends; past them the band; let go there, or carried into an end by the momentum, the spring with
    /// the speed it had, and the momentum after that is nothing until the fingers come back.
    #[test]
    fn a_trackpad_hands_its_list_to_the_spring_at_an_end() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut pad = Trackpad::default();
        assert_eq!(pad.event(500.0, 10.0, Scrolled::Fingers, 1000.0, 500.0, true, at(0)), Moved::To(510.0));
        assert_eq!(pad.event(510.0, 10.0, Scrolled::Lifted, 1000.0, 500.0, true, at(8)), Moved::To(520.0));
        // Momentum at 1200 units a second into the end.
        let mut shown = 520.0;
        let mut bounced = None;
        for i in 0..80 {
            match pad.event(shown, 10.0, Scrolled::Momentum, 1000.0, 500.0, true, at(16 + i * 8)) {
                Moved::To(to) => shown = to,
                Moved::Bounce(to, speed) => {
                    bounced = Some((to, speed));
                    break;
                }
                Moved::Nothing => panic!("not yet"),
            }
        }
        let (to, speed) = bounced.expect("the end was reached");
        assert!(to > 1000.0 && to < 1010.0 && (speed - 1250.0).abs() < 100.0, "{to} {speed}");
        assert!(!pad.holds());
        assert_eq!(pad.event(to, 10.0, Scrolled::Momentum, 1000.0, 500.0, true, at(1000)), Moved::Nothing, "the rest of the momentum is nothing");
        // Fingers again: it stops where it shows, and goes with them.
        assert_eq!(pad.event(1020.0, 0.0, Scrolled::Fingers, 1000.0, 500.0, true, at(1100)), Moved::To(1020.0));
        // Pulled past the start and let go: the spring, with the band's own speed.
        let mut pad = Trackpad::default();
        let mut shown = 0.0;
        for i in 0..10 {
            if let Moved::To(to) = pad.event(shown, -20.0, Scrolled::Fingers, 1000.0, 500.0, true, at(i * 8)) {
                shown = to;
            }
        }
        assert!(shown < -100.0 * 0.5 && shown > -200.0, "{shown}");
        assert!(matches!(pad.event(shown, -20.0, Scrolled::Lifted, 1000.0, 500.0, true, at(80)), Moved::Bounce(_, v) if v < -500.0 && v > -2500.0));
        // With Reduce motion: at its end it stops, no give.
        let mut pad = Trackpad::default();
        assert_eq!(pad.event(0.0, -50.0, Scrolled::Fingers, 1000.0, 500.0, false, at(0)), Moved::To(0.0));
        let mut pad = Trackpad::default();
        assert_eq!(pad.event(1000.0, 50.0, Scrolled::Momentum, 1000.0, 500.0, false, at(8)), Moved::To(1000.0));
        // Over, or nothing heard for long enough: over.
        let mut pad = Trackpad::default();
        pad.event(10.0, 1.0, Scrolled::Fingers, 1000.0, 500.0, true, at(0));
        assert!(!pad.expire(at(1000)) && pad.expire(at(1600)));
        pad.event(10.0, 1.0, Scrolled::Lifted, 1000.0, 500.0, true, at(0));
        assert!(pad.expire(at(70)), "lifted, no momentum came");
    }
}
