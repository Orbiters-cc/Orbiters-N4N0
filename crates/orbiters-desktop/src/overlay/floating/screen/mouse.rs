//! What a laser on the computer's screen does with its mouse: where the pointer is, what a pull of the trigger means, the wheel. Poses in,
//! acts out ([`Act`], done by [`super::desk`]), so that it is tested without Windows or SteamVR.
//!
//! A hand in the air shakes, and pulling a trigger moves it: so the pointer is smoothed by how fast it moves (still when held still, with
//! the hand when it goes), a pull presses where the laser was a moment before it, and nothing is pressed before it is known what the pull
//! is: moved away with the trigger held, it is a drag from there; let go, a click there; held still, a right click. After a click the
//! pointer stays a moment, so that a second one lands on the same spot. With the bar's button for it pressed before ([`Mouse::next_right`]), a
//! pull is a right click at once. Everything goes by time: the overlay's turns come at any rate.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Something done with the computer's mouse. Places count from the screen's top left, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Move([f32; 2]),
    /// The left button goes down or up, where the pointer is.
    Left(bool),
    /// A click of the right button there.
    Right,
    /// The wheel, up positive, and sideways, right positive: 120 a notch.
    Wheel(i32),
    Across(i32),
}

/// A turn's laser on the screen.
#[derive(Clone, Copy, Debug)]
pub struct Laser {
    /// Where it meets the screen (past 0 to 1 while a press holds it past the edges); none off it.
    pub at: Option<[f32; 2]>,
    /// The screen's width and height over how far the laser goes to it (about radians): a shake counts by the hand's turn, not by the
    /// screen's size.
    pub span: [f32; 2],
    /// Its trigger went down on the screen, or up.
    pub button: Option<bool>,
    /// Its stick, right and up positive.
    pub stick: [f32; 2],
}

/// A pull this far from where it began (radians) is a drag, no click.
const STEADY: f32 = 0.014;
/// Held still this long, a pull is a right click.
pub const HOLD: Duration = Duration::from_millis(600);
/// After a click the pointer stays this long, for a second one: Windows' own time for a double click.
const AGAIN: Duration = Duration::from_millis(500);
/// A pull presses where the laser was this long before it.
const BEFORE: Duration = Duration::from_millis(70);
/// A laser only passing over the screen moves nothing: the pointer follows one that has been on it this long.
const LANDED: Duration = Duration::from_millis(150);
/// How closely the pointer follows (hertz): held still, and more for each radian a second the hand turns.
const STILL_HZ: f32 = 1.5;
const FAST_HZ: f32 = 14.0;
const SPEED_HZ: f32 = 1.5;
/// The stick scrolls past this much, up to this many notches a second when pushed all the way.
const DEAD: f32 = 0.25;
const NOTCHES: f32 = 14.0;
/// The wheel goes in steps of a quarter notch: smooth where a program takes them, and gathered to whole ones where it does not.
const STEP: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    Up,
    /// Down since then at that place, and not known yet what it is.
    Waiting(Instant, [f32; 2]),
    Dragging,
    /// It was a right click: the trigger is still to be let go.
    Done,
}

#[derive(Debug)]
pub struct Mouse {
    press: Press,
    /// The laser as it was and the smoothed pointer, the laser's speed (radians a second), and where the pointer lately was.
    at: Option<([f32; 2], [f32; 2])>,
    speed: [f32; 2],
    trail: VecDeque<(Instant, [f32; 2])>,
    landed: Option<Instant>,
    /// Where the last click was, and until when the pointer stays there.
    stays: Option<([f32; 2], Instant)>,
    /// The computer's own mouse moved: it has the pointer until the next pull.
    yields: bool,
    /// The next pull is a right click, whatever the laser is on until then.
    pub next_right: bool,
    owed: [f32; 2],
}

impl Default for Mouse {
    fn default() -> Self {
        Self { press: Press::Up, at: None, speed: [0.0; 2], trail: VecDeque::new(), landed: None, stays: None, yields: false, next_right: false, owed: [0.0; 2] }
    }
}

fn apart(a: [f32; 2], b: [f32; 2], span: [f32; 2]) -> f32 {
    ((a[0] - b[0]) * span[0]).hypot((a[1] - b[1]) * span[1])
}

/// How much of the way to a new value a low-pass of `hz` goes in `dt` seconds.
fn share(hz: f32, dt: f32) -> f32 {
    1.0 - (-std::f32::consts::TAU * hz * dt).exp()
}

impl Mouse {
    /// The left button is down on the computer.
    pub fn dragging(&self) -> bool {
        self.press == Press::Dragging
    }

    /// The computer's own mouse moved.
    pub fn taken_over(&mut self) {
        if self.press == Press::Up {
            self.yields = true;
        }
    }

    /// The screen is gone, or its laser is lost: nothing stays pressed.
    pub fn let_go(&mut self, acts: &mut Vec<Act>) {
        if self.dragging() {
            acts.push(Act::Left(false));
        }
        *self = Self { yields: self.yields, next_right: self.next_right, ..Self::default() };
    }

    /// One turn, `dt` seconds after the last.
    pub fn step(&mut self, laser: &Laser, now: Instant, dt: f32, acts: &mut Vec<Act>) {
        let Some(raw) = laser.at else { return self.let_go(acts) };
        let at = self.smooth(raw, laser.span, dt);
        let first = *self.landed.get_or_insert(now);
        if laser.button == Some(true) {
            let spot = self.pressed_at(at, laser.span, now);
            self.press = Press::Waiting(now, spot);
            self.yields = false;
            acts.push(Act::Move(inside(spot)));
            if std::mem::take(&mut self.next_right) {
                self.right(spot, now, acts);
            }
        } else {
            match self.press {
                Press::Waiting(since, spot) => {
                    if apart(at, spot, laser.span) > STEADY {
                        acts.push(Act::Left(true));
                        acts.push(Act::Move(inside(at)));
                        self.press = Press::Dragging;
                    } else if now.duration_since(since) >= HOLD {
                        self.right(spot, now, acts);
                    }
                }
                Press::Dragging => acts.push(Act::Move(inside(at))),
                Press::Up if !self.yields && now.duration_since(first) >= LANDED => {
                    if self.stays.is_some_and(|(spot, until)| now >= until || apart(at, spot, laser.span) > STEADY) {
                        self.stays = None;
                    }
                    if self.stays.is_none() {
                        acts.push(Act::Move(inside(at)));
                    }
                }
                Press::Up | Press::Done => {}
            }
        }
        if laser.button == Some(false) {
            self.up(now, acts);
        }
        self.trail.push_back((now, at));
        while self.trail.front().is_some_and(|(t, _)| now.duration_since(*t) > BEFORE * 3) {
            self.trail.pop_front();
        }
        if self.press == Press::Up {
            self.wheel(laser.stick, dt, acts);
        } else {
            self.owed = [0.0; 2];
        }
    }

    fn right(&mut self, spot: [f32; 2], now: Instant, acts: &mut Vec<Act>) {
        acts.push(Act::Right);
        self.press = Press::Done;
        self.stays = Some((spot, now + AGAIN));
    }

    fn up(&mut self, now: Instant, acts: &mut Vec<Act>) {
        match std::mem::replace(&mut self.press, Press::Up) {
            Press::Waiting(_, spot) => {
                acts.extend([Act::Left(true), Act::Left(false)]);
                self.stays = Some((spot, now + AGAIN));
            }
            Press::Dragging => acts.push(Act::Left(false)),
            Press::Up | Press::Done => {}
        }
    }

    /// Where a pull presses, the pointer at `at`: on the last click's spot while it stays there, else where the laser was just before the
    /// pull, unless it was on its way.
    fn pressed_at(&self, at: [f32; 2], span: [f32; 2], now: Instant) -> [f32; 2] {
        if let Some((spot, _)) = self.stays.filter(|(spot, until)| now < *until && apart(at, *spot, span) <= STEADY) {
            return spot;
        }
        let before = self.trail.iter().rev().find(|(t, _)| now.duration_since(*t) >= BEFORE).map(|(_, p)| *p);
        before.filter(|p| apart(at, *p, span) <= STEADY).unwrap_or(at)
    }

    /// The pointer goes to `raw`, slowly when the hand is still and at once when it goes (the "one euro" filter).
    fn smooth(&mut self, raw: [f32; 2], span: [f32; 2], dt: f32) -> [f32; 2] {
        let Some((raw_was, was)) = self.at.filter(|_| dt > 0.0 && dt < 0.5) else {
            self.speed = [0.0; 2];
            self.at = Some((raw, raw));
            return raw;
        };
        for i in 0..2 {
            self.speed[i] += ((raw[i] - raw_was[i]) * span[i] / dt - self.speed[i]) * share(SPEED_HZ, dt);
        }
        let k = share(STILL_HZ + FAST_HZ * self.speed[0].hypot(self.speed[1]), dt);
        let at = [was[0] + (raw[0] - was[0]) * k, was[1] + (raw[1] - was[1]) * k];
        self.at = Some((raw, at));
        at
    }

    /// The stick turns the wheel: along the way it is pushed more, never both ways at once.
    fn wheel(&mut self, [x, y]: [f32; 2], dt: f32, acts: &mut Vec<Act>) {
        let way = usize::from(y.abs() >= x.abs());
        let push = if way == 1 { y } else { x };
        self.owed[1 - way] = 0.0;
        if push.abs() <= DEAD || !push.is_finite() {
            self.owed[way] = 0.0;
            return;
        }
        let far = ((push.abs() - DEAD) / (1.0 - DEAD)).min(1.0);
        self.owed[way] += push.signum() * far * far * NOTCHES * 120.0 * dt.min(0.1);
        let steps = (self.owed[way] / STEP).trunc() * STEP;
        if steps != 0.0 {
            self.owed[way] -= steps;
            // The wheel turns what the pointer is on: the laser has it again.
            self.yields = false;
            if let Some((_, at)) = self.at {
                acts.push(Act::Move(inside(at)));
            }
            acts.push(if way == 1 { Act::Wheel(steps as i32) } else { Act::Across(steps as i32) });
        }
    }
}

fn inside([u, v]: [f32; 2]) -> [f32; 2] {
    [u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPAN: [f32; 2] = [0.8, 0.45];

    /// A mouse turned at a steady rate.
    struct Hand {
        mouse: Mouse,
        now: Instant,
        dt: f32,
        acts: Vec<Act>,
    }

    impl Hand {
        fn at(hz: f32) -> Self {
            Self { mouse: Mouse::default(), now: Instant::now(), dt: 1.0 / hz, acts: Vec::new() }
        }

        fn turn(&mut self, at: Option<[f32; 2]>, button: Option<bool>, stick: [f32; 2]) -> Vec<Act> {
            self.now += Duration::from_secs_f32(self.dt);
            let from = self.acts.len();
            self.mouse.step(&Laser { at, span: SPAN, button, stick }, self.now, self.dt, &mut self.acts);
            self.acts[from..].to_vec()
        }

        fn stay(&mut self, at: [f32; 2], seconds: f32) {
            for _ in 0..(seconds / self.dt).ceil() as usize {
                self.turn(Some(at), None, [0.0; 2]);
            }
        }

        /// What was done other than moving the pointer.
        fn done(&self) -> Vec<Act> {
            self.acts.iter().copied().filter(|a| !matches!(a, Act::Move(_))).collect()
        }

        fn pointer(&self) -> [f32; 2] {
            self.acts.iter().rev().find_map(|a| if let Act::Move(p) = a { Some(*p) } else { None }).unwrap()
        }
    }

    const RATES: [f32; 4] = [17.0, 36.0, 60.0, 90.0];

    #[test]
    fn a_short_pull_is_one_click_where_the_laser_was_before_it() {
        for hz in RATES {
            let mut h = Hand::at(hz);
            h.stay([0.3, 0.4], 1.0);
            // The pull drags the laser a little.
            h.turn(Some([0.303, 0.41]), Some(true), [0.0; 2]);
            h.turn(Some([0.304, 0.412]), None, [0.0; 2]);
            assert_eq!(h.done(), [], "{hz} Hz: nothing pressed before it is known what the pull is");
            h.turn(Some([0.304, 0.412]), Some(false), [0.0; 2]);
            assert_eq!(h.done(), [Act::Left(true), Act::Left(false)], "{hz} Hz");
            let p = h.pointer();
            assert!((p[0] - 0.3).abs() < 0.002 && (p[1] - 0.4).abs() < 0.002, "{hz} Hz: {p:?}");
        }
    }

    #[test]
    fn a_second_click_lands_on_the_first_one_s_spot() {
        for hz in RATES {
            let mut h = Hand::at(hz);
            h.stay([0.5, 0.5], 0.5);
            for at in [[0.5, 0.5], [0.508, 0.51]] {
                h.turn(Some(at), Some(true), [0.0; 2]);
                h.turn(Some(at), Some(false), [0.0; 2]);
                h.turn(Some(at), None, [0.0; 2]);
            }
            assert_eq!(h.done().len(), 4);
            assert_eq!(h.pointer(), [0.5, 0.5], "{hz} Hz");
            // Moved on, the pointer follows at once.
            h.stay([0.7, 0.5], 0.4);
            assert!((h.pointer()[0] - 0.7).abs() < 0.02, "{hz} Hz: {:?}", h.pointer());
        }
    }

    #[test]
    fn held_still_is_a_right_click_and_letting_go_adds_none() {
        for hz in RATES {
            let mut h = Hand::at(hz);
            h.stay([0.5, 0.5], 0.3);
            h.turn(Some([0.5, 0.5]), Some(true), [0.0; 2]);
            h.stay([0.501, 0.5], 0.4);
            assert_eq!(h.done(), []);
            h.stay([0.501, 0.5], 0.4);
            assert_eq!(h.done(), [Act::Right]);
            h.turn(Some([0.501, 0.5]), Some(false), [0.0; 2]);
            assert_eq!(h.done(), [Act::Right]);
        }
    }

    #[test]
    fn after_the_bar_s_button_one_pull_is_a_right_click_and_the_next_a_left_one() {
        for hz in RATES {
            let mut h = Hand::at(hz);
            h.stay([0.5, 0.5], 0.3);
            // The laser goes to the bar, presses there, and comes back.
            h.turn(None, None, [0.0; 2]);
            h.mouse.next_right = true;
            h.turn(None, None, [0.0; 2]);
            h.stay([0.3, 0.4], 0.5);
            assert_eq!(h.done(), [], "{hz} Hz");
            h.turn(Some([0.3, 0.4]), Some(true), [0.0; 2]);
            // Held long and moved, it is still that one click.
            h.stay([0.3, 0.4], 0.8);
            h.stay([0.6, 0.4], 0.3);
            h.turn(Some([0.6, 0.4]), Some(false), [0.0; 2]);
            assert_eq!(h.done(), [Act::Right], "{hz} Hz");
            h.turn(Some([0.6, 0.4]), Some(true), [0.0; 2]);
            h.turn(Some([0.6, 0.4]), Some(false), [0.0; 2]);
            assert_eq!(h.done(), [Act::Right, Act::Left(true), Act::Left(false)], "{hz} Hz");
        }
    }

    #[test]
    fn moved_with_the_trigger_held_it_drags_from_where_it_was_pulled() {
        for hz in RATES {
            let mut h = Hand::at(hz);
            h.stay([0.2, 0.2], 0.3);
            h.turn(Some([0.2, 0.2]), Some(true), [0.0; 2]);
            h.acts.clear();
            for i in 1..=(0.5 * hz) as usize {
                h.turn(Some([0.2 + 0.9 * i as f32 / (0.5 * hz), 0.2]), None, [0.0; 2]);
            }
            assert_eq!(h.acts[0], Act::Left(true), "{hz} Hz: down first, where it was pulled");
            h.stay([1.1, 0.2], 0.5);
            assert!(h.pointer()[0] <= 1.0 && h.pointer()[0] > 0.98, "past the edge it is at the edge");
            h.turn(Some([1.1, 0.2]), Some(false), [0.0; 2]);
            assert_eq!(h.done(), [Act::Left(true), Act::Left(false)]);
        }
    }

    #[test]
    fn a_lost_laser_leaves_nothing_pressed() {
        let mut h = Hand::at(72.0);
        h.stay([0.2, 0.2], 0.3);
        h.turn(Some([0.2, 0.2]), Some(true), [0.0; 2]);
        h.stay([0.6, 0.2], 0.3);
        assert!(h.mouse.dragging());
        assert_eq!(h.turn(None, None, [0.0; 2]), [Act::Left(false)]);
        assert_eq!(h.turn(None, None, [0.0; 2]), []);
        // One lost before it was a drag or a click is neither.
        h.stay([0.2, 0.2], 0.3);
        h.turn(Some([0.2, 0.2]), Some(true), [0.0; 2]);
        assert_eq!(h.turn(None, None, [0.0; 2]), []);
    }

    #[test]
    fn a_laser_passing_over_moves_nothing_and_the_computer_s_own_mouse_has_the_last_word() {
        let mut h = Hand::at(72.0);
        h.stay([0.2, 0.2], 0.1);
        h.turn(None, None, [0.0; 2]);
        assert!(h.acts.is_empty());
        h.stay([0.2, 0.2], 0.3);
        assert!(!h.acts.is_empty());
        h.mouse.taken_over();
        h.acts.clear();
        h.stay([0.4, 0.2], 0.5);
        h.turn(None, None, [0.0; 2]);
        h.stay([0.4, 0.2], 0.5);
        assert!(h.acts.is_empty(), "until the next pull");
        h.turn(Some([0.4, 0.2]), Some(true), [0.0; 2]);
        assert!(!h.acts.is_empty());
    }

    #[test]
    fn a_still_hand_s_shake_hardly_moves_the_pointer_and_a_quick_one_is_followed() {
        for hz in RATES {
            let mut h = Hand::at(hz);
            h.stay([0.5, 0.5], 0.5);
            let (mut least, mut most) = (1.0f32, 0.0f32);
            for i in 0..(2.0 * hz) as usize {
                // 0.2 degrees each way, eight times a second.
                let shake = 0.0035 / SPAN[0] * (std::f32::consts::TAU * 8.0 * i as f32 / hz).sin();
                h.turn(Some([0.5 + shake, 0.5]), None, [0.0; 2]);
                if i as f32 > hz {
                    let u = h.pointer()[0];
                    (least, most) = (least.min(u), most.max(u));
                }
            }
            assert!((most - least) * SPAN[0] < 0.0035, "{hz} Hz: under half of the shake, {}", (most - least) * SPAN[0]);
            // Across the screen in a third of a second: there within a quarter of a second after.
            for i in 1..=(hz / 3.0) as usize {
                h.turn(Some([0.5 + 0.4 * i as f32 / (hz / 3.0).floor(), 0.5]), None, [0.0; 2]);
            }
            h.stay([0.9, 0.5], 0.25);
            assert!((h.pointer()[0] - 0.9).abs() * SPAN[0] < 0.01, "{hz} Hz: {:?}", h.pointer());
        }
    }

    #[test]
    fn the_wheel_turns_as_far_at_any_rate() {
        let turned = |hz: f32, stick: [f32; 2]| {
            let mut h = Hand::at(hz);
            h.stay([0.5, 0.5], 0.2);
            for _ in 0..(2.0 * hz) as usize {
                h.turn(Some([0.5, 0.5]), None, stick);
            }
            h.done().iter().map(|a| match a { Act::Wheel(d) => (0, *d), Act::Across(d) => (*d, 0), other => panic!("{other:?}") }).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
        };
        for hz in RATES {
            assert_eq!(turned(hz, [0.1, 0.2]), (0, 0), "a thumb at rest");
            let (across, up) = turned(hz, [0.2, 1.0]);
            assert!(across == 0 && (up - 3360).abs() <= 120, "{hz} Hz: {up}");
            let (across, up) = turned(hz, [-0.8, 0.3]);
            assert!(across < -120 && up == 0);
        }
    }
}
