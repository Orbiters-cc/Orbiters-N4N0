//! How a page's list scrolls by a hand: every sheet's list (YouTube's results, the pictures, the instances, the history…) and the worlds' list of Worlds in 3D, with
//! this one code (Enzo, on 0.3.14-nightly.14: "The 3D world gallery page scrolling is very cluncky, make it the same as the YouTube one"). A press on a list may be a
//! drag of it ([`Drag`]): past a tremble the list goes with the pointer one to one, past its ends on Apple's rubber band, and let go moving it is thrown at the speed the
//! hand had in its last moments. Each turn of the loop, whatever is painted, a list nothing holds goes on by itself ([`step`]): thrown, slowing, past its end and back by
//! its spring; or gliding to where its wheel sent it, a row at a time ([`wheel`]); at rest with its first row whole ([`rest_on`]). What a trackpad does is
//! [`super::elastic`]'s, every list's too.

use std::time::{Duration, Instant};

use super::elastic;

/// How fast a list thrown slows down: by e every this fraction of a second's inverse.
pub const THROW_SLOWS: f32 = 2.2;
/// What a notch of the wheel at its end gives a list, its units a second: past it by 14 units, as before the spring became Apple's ([`elastic::spring`]).
pub const WHEEL_KICK: f32 = 680.0;
/// How far a notch of the mouse's wheel takes a list, in its page's units.
pub const NOTCH: f32 = 180.0;
/// The fastest a list can be thrown, in its units a second.
pub const MAX_THROW: f32 = 6000.0;

/// A press on a list: it scrolls if the pointer moves, and presses what it was on (`action`) if not.
#[derive(Clone, Copy, Debug)]
pub struct Drag<A: Copy> {
    pub from: Option<f32>,
    pub scroll: f32,
    pub action: Option<A>,
    pub moved: bool,
    /// On the scroll bar, which goes where the pointer is rather than by how far it moved.
    pub bar: bool,
    /// How fast the list goes now, in its units a second, for throwing it; where it was last, and when.
    pub speed: f32,
    pub last: Option<(Instant, f32)>,
}

impl<A: Copy> Drag<A> {
    /// How far the pointer goes before it is a drag and no press, in the page's units.
    pub const SLOP: f32 = 12.0;

    /// Pressed on a list at `scroll`, on `action`; on its scroll bar or not. Where the pointer was is the first place [`Drag::follow`] hears of.
    pub fn new(scroll: f32, action: Option<A>, bar: bool) -> Self {
        Self { from: None, scroll, action, moved: bar, bar, speed: 0.0, last: None }
    }

    /// The pointer at `y`: where the list goes, when it goes. Past its ends it follows less and less.
    pub fn follow(&mut self, y: f32, max: f32, length: f32, elastic: bool, now: Instant) -> Option<f32> {
        let from = *self.from.get_or_insert(y);
        self.moved |= (y - from).abs() > Self::SLOP;
        // (laid on a list past its end, from where it shows)
        let wanted = if elastic { elastic::unband(self.scroll, max, length) } else { self.scroll } + from - y;
        let to = self.moved.then(|| if elastic { elastic::band(wanted, max, length) } else { wanted.clamp(0.0, max) })?;
        self.measure(to, now);
        Some(to)
    }

    /// How fast it goes: the last moments' speed, as what counts in a throw is how it left the hand.
    pub fn measure(&mut self, to: f32, now: Instant) {
        if let Some((at, was)) = self.last {
            let dt = now.duration_since(at).as_secs_f32();
            if dt > 0.001 {
                self.speed += ((to - was) / dt - self.speed) * (dt / 0.06).min(1.0);
                self.last = Some((now, to));
            }
        } else {
            self.last = Some((now, to));
        }
    }

    /// What it was thrown at when let go, in its units a second: a hand at rest throws nothing.
    pub fn throw(&self, now: Instant) -> f32 {
        let fresh = self.last.is_some_and(|(at, _)| now.duration_since(at) < Duration::from_millis(120));
        if !self.moved || self.bar || !fresh || self.speed.abs() < 200.0 {
            0.0
        } else {
            self.speed.clamp(-MAX_THROW, MAX_THROW)
        }
    }

    /// A drag of the list itself (not of its scroll bar), past a tremble: what comes to rest with its first row whole when let go.
    pub fn dragged_list(&self) -> bool {
        self.moved && !self.bar
    }
}

/// The wheel turned `notches` (up positive) on a list wheeled to `to` so far, from nought to `max`: where it glides to now, its rows' tops by `rest`; and, run into an
/// end with `elastic` give, the throw that takes it a little past and back once it gets there ([`glide`]'s `bounce`). Thrown at once, it stopped where the throw
/// ran out: six notches up from five rows down went 294 units of 950 (verification of b1208, W2).
pub fn wheel(to: f32, notches: f32, max: f32, elastic: bool, rest: impl Fn(f32) -> f32) -> (f32, Option<f32>) {
    let wanted = to - notches * NOTCH;
    let within = wanted.clamp(0.0, max);
    let kick = (elastic && wanted != within).then(|| (wanted - within).signum() * WHEEL_KICK);
    // Whole detents snap cleanly to row tops; smooth/high-resolution fractional notches glide freely without snapping back.
    let target = if notches.abs() >= 0.99 || within <= 0.0 || within >= max { rest(within) } else { within };
    (target, kick)
}

/// Where a list from nought to `max` comes to rest near `to`, its first row whole: the nearest of its rows' `tops`, or its very end.
pub fn rest_on(to: f32, max: f32, tops: impl Iterator<Item = f32>) -> f32 {
    if to >= max - 1.0 {
        return max.max(0.0);
    }
    tops.map(|t| t.min(max)).min_by(|a, b| (a - to).abs().total_cmp(&(b - to).abs())).unwrap_or(to)
}

/// [`step`], and a wheel's `bounce` at its end ([`wheel`]) given once the list has glided there: what else moves it (a throw, a hand, a destination away from
/// that end) forgets it.
#[allow(clippy::too_many_arguments)]
pub fn glide(x: f32, v: f32, to: f32, max: f32, dt: f32, elastic: bool, bounce: &mut f32) -> (f32, f32, f32) {
    let at_its_end = if *bounce < 0.0 { to <= 0.0 } else { to >= max };
    if v != 0.0 || !elastic || !at_its_end {
        *bounce = 0.0;
    }
    let (x, v, to) = step(x, v, to, max, dt, elastic);
    if *bounce != 0.0 && v == 0.0 && x == to {
        return (x, std::mem::take(bounce), to);
    }
    (x, v, to)
}

/// A frame of a list let go: where it is `x`, how fast it goes `v`, and where its wheel sent it `to`, from nought to `max`.
/// Thrown, it slows, runs past its end and is pulled back, without going beyond it the other way. With no give, it stops
/// there.
pub fn step(mut x: f32, mut v: f32, mut to: f32, max: f32, dt: f32, elastic: bool) -> (f32, f32, f32) {
    let within = |x: f32| x >= 0.0 && x <= max;
    if !elastic {
        if v != 0.0 {
            to = (x + v * dt).clamp(0.0, max);
            let stopped = to == 0.0 || to == max;
            x = to;
            v *= (-dt * THROW_SLOWS).exp();
            if v.abs() < 30.0 || stopped {
                v = 0.0;
            }
            return (x, v, to);
        }
        let off = to - x;
        return (if off.abs() < 0.5 { to } else { x + off * (1.0 - (-dt * 18.0).exp()) }, 0.0, to.clamp(0.0, max));
    }
    if v == 0.0 && within(x) {
        // Where its wheel sent it, or nowhere.
        let off = to - x;
        return (if off.abs() < 0.5 { to } else { x + off * (1.0 - (-dt * 18.0).exp()) }, 0.0, to.clamp(0.0, max));
    }
    // In small steps, so a slow frame does not fling it.
    let steps = (dt / (1.0 / 240.0)).ceil().clamp(1.0, 16.0);
    let h = dt / steps;
    let end_then = |x: f32| if x < 0.0 { 0.0 } else { max };
    for _ in 0..steps as u32 {
        if within(x) {
            v *= (-h * THROW_SLOWS).exp();
            let next = x + v * h;
            // What runs past its end goes on no faster than comes back in a moment.
            if !within(next) {
                v = v.clamp(-elastic::PAST_SPEED, elastic::PAST_SPEED);
            }
            x = next;
            if within(x) && v.abs() < 30.0 {
                v = 0.0;
                break;
            }
        } else {
            // Apple's: a critically damped spring, past it in proportion to its speed and home in about half a second; flung back in through its end, on into the list
            // as a throw (every list's spring: [`elastic::home`]).
            (x, v) = elastic::home(x, v, max, h);
            if within(x) && v == 0.0 {
                break;
            }
        }
    }
    // Barely past and barely moving: there.
    if !within(x) && (x - end_then(x)).abs() < elastic::REST_WITHIN && v.abs() < elastic::REST_BELOW {
        x = end_then(x);
        v = 0.0;
    }
    (x, v, x.clamp(0.0, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row at a time: three notches take a list three rows on, gliding there, and its end gives a little and comes back.
    #[test]
    fn the_wheel_goes_a_row_at_a_time_and_gives_at_its_end() {
        let rows = |to: f32| rest_on(to, 1000.0, (0..10).map(|i| i as f32 * 150.0));
        let (to, kick) = wheel(0.0, -1.0, 1000.0, true, rows);
        assert_eq!((to, kick), (150.0, None));
        let (to, kick) = wheel(to, -2.0, 1000.0, true, rows);
        assert_eq!((to, kick), (450.0, None));
        let (to, kick) = wheel(900.0, -1.0, 1000.0, true, rows);
        assert_eq!((to, kick), (1000.0, Some(WHEEL_KICK)));
        assert_eq!(wheel(900.0, -1.0, 1000.0, false, rows), (1000.0, None), "no give with Reduce motion");
        assert_eq!(wheel(100.0, 1.0, 1000.0, true, rows), (0.0, Some(-WHEEL_KICK)));
        // Gliding there, not jumping: a frame of a 72 Hz display takes it a fifth of the way.
        let (x, v, _) = step(0.0, 0.0, 450.0, 1000.0, 1.0 / 72.0, true);
        assert!(x > 50.0 && x < 150.0 && v == 0.0, "{x}");
    }

    /// Verification of b1208, W2: one event of many notches from rows away, up or down, past an end: the list glides all the way to that end, and only then gives
    /// a little past it and comes back. Its throw given at once stopped it short (294 units of 950).
    #[test]
    fn many_notches_at_once_glide_to_the_end_then_give() {
        let row = 190.0;
        let max = 20.0 * row;
        let rows = |to: f32| rest_on(to, max, (0..=20).map(|i| i as f32 * row));
        for (from, notches, end) in [(5.0 * row, 6.0, 0.0), (max - 5.0 * row, -6.0, max), (2.0 * row, 9.0, 0.0)] {
            let (to, kick) = wheel(from, notches, max, true, rows);
            assert_eq!((to, kick.map(f32::signum)), (end, Some(-notches.signum())), "from {from}");
            let mut bounce = kick.unwrap();
            let (mut x, mut v, mut to) = (from, 0.0, to);
            let mut past = 0.0f32;
            let mut arrived_at = None;
            for frame in 0..400 {
                (x, v, to) = glide(x, v, to, max, 1.0 / 72.0, true, &mut bounce);
                past = past.max(-x).max(x - max);
                if arrived_at.is_none() && (x - end).abs() < 0.5 {
                    arrived_at = Some(frame);
                    assert_eq!(past, 0.0, "nothing past the end before it got there");
                }
            }
            assert!(arrived_at.is_some_and(|f| f < 72), "from {from}: there within a second ({arrived_at:?}, at {x})");
            assert!(past > 5.0 && past < 40.0, "from {from}: a little past ({past})");
            assert_eq!((x, v), (end, 0.0), "from {from}: back, at rest");
        }
        // A throw meanwhile forgets the bounce.
        let mut bounce = -WHEEL_KICK;
        let (_, v, _) = glide(300.0, 800.0, 0.0, max, 1.0 / 72.0, true, &mut bounce);
        assert!(bounce == 0.0 && v > 0.0);
    }

    #[test]
    fn fractional_high_res_wheel_notches_do_not_snap_back_to_current_row() {
        let rows = |to: f32| rest_on(to, 1000.0, (0..10).map(|i| i as f32 * 190.0));
        let (to, kick) = wheel(0.0, -0.25, 1000.0, true, rows);
        assert_eq!(kick, None);
        assert!((to - 45.0).abs() < 0.01, "expected smooth 45-unit target, got {to}");
        let (to2, _) = wheel(to, -0.25, 1000.0, true, rows);
        assert!((to2 - 90.0).abs() < 0.01, "expected smooth accumulation to 90, got {to2}");
    }
}
