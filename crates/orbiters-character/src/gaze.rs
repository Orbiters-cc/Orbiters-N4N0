//! How the head follows the eyes. An animation says what is looked at; eyes are there almost at once, a head is not: it sets off
//! a moment later, gathers speed, slows, dips a little on the way, and leaves the last degrees to the eyes; the chest comes along
//! for what lies far to a side, later still. That is the same for every animation, so it is here and not in them.
use crate::pose::{J, j};
use glam::Vec2;

/// Where the look is, from where the trunk of the pose points: degrees (x toward its own right, y down), and how much of head and
/// body goes there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Want {
    pub at: Vec2,
    pub head: f32,
    pub body: f32,
    /// Which way that trunk faces, degrees: it may turn under a head that stays with what it looks at.
    pub facing: f32,
}

/// What that makes of the trunk, and of neck and head on it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    pub body: J,
    pub head: J,
}

/// How far a head turns on its chest, and nods.
const SIDE: f32 = 66.0;
const NOD: f32 = 42.0;

/// How far the head goes for a look `a` degrees away: small ones are the eyes' alone.
fn share(a: f32, eyes: f32) -> f32 {
    let far = a.abs();
    a.signum() * (far - eyes * (1.0 - (-far / (eyes * 1.08)).exp()))
}

/// Follows x, then stops softly at ±max.
pub(crate) fn soft_limit(x: f32, max: f32) -> f32 {
    let k = max * 0.7;
    if x.abs() <= k { x } else { x.signum() * (k + (max - k) * (1.0 - (-(x.abs() - k) / (max - k)).exp())) }
}

/// What eyes manage by themselves, about: the rest of a far look is the head's, however little of it an animation gives.
const EYES: f32 = 13.0;

/// Where trunk and head come to: (trunk, head as seen from outside).
fn goals(w: &Want) -> (Vec2, Vec2) {
    let head = Vec2::new(share(w.at.x, 8.5), share(w.at.y, 5.0));
    // What lies far to a side takes the chest along, whether the animation says so or not.
    let along = (0.22 * (w.at.x.abs() - 25.0).max(0.0)).min(12.0) * w.at.x.signum() * w.head;
    let asked = Vec2::new(w.at.x * 0.6, w.at.y * 0.25) * w.body;
    let trunk = Vec2::new(if along.abs() > asked.x.abs() { along } else { asked.x }, asked.y);
    let mut on = (head - trunk) * w.head;
    let short = (w.at.x - trunk.x).abs().min(100.0) - EYES - on.x.abs();
    on.x += short.max(0.0) * w.at.x.signum() * crate::anim::smooth(w.head / 0.35);
    (trunk, trunk + on)
}

fn turn(trunk: Vec2, head: Vec2, speed: Vec2) -> Turn {
    let on = head - trunk;
    let (yaw, pitch) = (soft_limit(on.x, SIDE), soft_limit(on.y, NOD));
    // On its way to a side a head dips, and leans into the turn.
    let dip = (speed.x.abs() * 0.022).min(4.5);
    Turn { body: j(trunk.y, trunk.x, trunk.x * 0.05), head: j(pitch + dip, yaw, yaw * 0.07 + (speed.x * 0.012).clamp(-3.0, 3.0)) }
}

/// The turn of someone who has looked there for a while.
pub fn settled(w: &Want) -> Turn {
    let (trunk, head) = goals(w);
    turn(trunk, head, Vec2::ZERO)
}

/// Four followers one behind another: what comes out sets off softly, is fastest in the middle and arrives softly.
#[derive(Clone, Copy, Debug, Default)]
struct Follow([Vec2; 4]);

impl Follow {
    fn step(&mut self, to: Vec2, tau: f32, dt: f32) -> Vec2 {
        let k = 1.0 - (-dt / tau).exp();
        let before = self.0[3];
        let mut to = to;
        for at in &mut self.0 {
            *at += (to - *at) * k;
            to = *at;
        }
        (self.0[3] - before) / dt.max(1e-4)
    }
    fn shift(&mut self, by: f32) {
        self.0.iter_mut().for_each(|p| p.x += by);
    }
}

/// A look that goes as far as this at once is one people blink on; not more often than every so many seconds.
const BLINKS_FROM: f32 = 26.0;
const BLINKS_AFTER: f32 = 1.4;

/// Where head and trunk are between two frames.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gaze {
    head: Follow,
    trunk: Follow,
    facing: f32,
    speed: Vec2,
    /// What was looked at a moment ago (it follows quickly).
    lately: Vec2,
    /// Since the last blink that came with a look.
    blinked: f32,
    begun: bool,
}

impl Gaze {
    /// Goes on by `dt` seconds toward `w`. The first one is there already.
    pub fn step(&mut self, w: &Want, dt: f32) -> Turn {
        let (trunk, head) = goals(w);
        if !self.begun {
            *self = Self { head: Follow([head; 4]), trunk: Follow([trunk; 4]), facing: w.facing, lately: w.at, blinked: BLINKS_AFTER, begun: true, ..Self::default() };
            return turn(trunk, head, Vec2::ZERO);
        }
        // Its trunk turns: the head stays with what it looks at. (A warp to somewhere else is no turn.)
        let by = (w.facing - self.facing + 180.0).rem_euclid(360.0) - 180.0;
        if by.abs() < 25.0 {
            self.head.shift(-by * w.head);
        }
        self.facing = w.facing;
        if dt > 0.0 {
            // A long way takes longer, though not as much longer as it is longer.
            let far = crate::anim::smooth(self.head.0[3].distance(head) / 60.0);
            self.speed = self.head.step(head, 0.046 + 0.034 * far, dt);
            self.trunk.step(trunk, 0.105, dt);
            self.blinked += dt;
            if self.lately.distance(w.at) > BLINKS_FROM && self.blinked > BLINKS_AFTER && w.head > 0.2 {
                self.blinked = 0.0;
            }
            self.lately += (w.at - self.lately) * (1.0 - (-dt / 0.09).exp());
        }
        turn(self.trunk.0[3], self.head.0[3], self.speed)
    }

    /// The lids on the way: 0 open, 1 closed.
    pub fn blink(&self) -> f32 {
        if self.begun { crate::anim::blink_at(self.blinked, 0.03) } else { 0.0 }
    }

    /// Nothing is known of where it was: the next step is there at once.
    pub fn forget(&mut self) {
        self.begun = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(yaw: f32, pitch: f32) -> Want {
        Want { at: Vec2::new(yaw, pitch), head: 1.0, ..Want::default() }
    }

    /// A small look is the eyes'; a far one takes the head nearly all the way, and the chest a part of it.
    #[test]
    fn small_looks_are_the_eyes_and_far_ones_take_the_chest_along() {
        let yaw = |a: f32| settled(&want(a, 0.0));
        assert!(yaw(5.0).head.yaw < 2.0 && yaw(5.0).body.yaw == 0.0);
        let far = yaw(60.0);
        assert!((46.0..56.0).contains(&(far.head.yaw + far.body.yaw)) && (5.0..13.0).contains(&far.body.yaw), "{far:?}");
        assert!(yaw(-60.0).head.yaw == -far.head.yaw);
        // Never a head turned round.
        assert!(yaw(170.0).head.yaw < SIDE);
        assert_eq!(settled(&Want { head: 0.0, ..want(60.0, 20.0) }), Turn::default());
    }

    /// Something to the side all at once: the head sets off softly, is fastest on the way, never passes the mark, and is there within
    /// about half a second; a blink comes with it.
    #[test]
    fn a_head_sets_off_softly_and_arrives_softly() {
        for (to, most) in [(20.0, 0.45), (55.0, 0.6)] {
            let mut g = Gaze::default();
            g.step(&want(0.0, 0.0), 1.0 / 60.0);
            let end = settled(&want(to, 0.0));
            let end = end.head.yaw + end.body.yaw;
            let (mut last, mut speeds, mut there, mut shut) = (0.0, vec![], None, 0.0f32);
            for i in 1..90 {
                let t = g.step(&want(to, 0.0), 1.0 / 60.0);
                let yaw = t.head.yaw + t.body.yaw;
                speeds.push((yaw - last) * 60.0);
                last = yaw;
                shut = shut.max(g.blink());
                assert!(yaw < end * 1.03, "{yaw} of {end}");
                if there.is_none() && yaw > 0.9 * end {
                    there = Some(i as f32 / 60.0);
                }
            }
            let fastest = speeds.iter().copied().fold(0.0, f32::max);
            assert!(speeds[0] < 0.1 * fastest && there.is_some_and(|t| t > 0.15 && t < most), "{there:?} {speeds:?}");
            let jumps = speeds.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!(jumps < 0.32 * fastest, "{jumps} of {fastest}");
            assert_eq!(shut > 0.9, to > BLINKS_FROM);
        }
    }

    /// The character turns under its head: that stays with what it looks at.
    #[test]
    fn a_body_that_turns_leaves_the_head_where_it_looks() {
        let mut g = Gaze::default();
        let at = |facing: f32| Want { facing, ..want(-facing, 0.0) };
        g.step(&at(0.0), 1.0 / 60.0);
        for i in 1..=60 {
            let facing = 40.0 * crate::anim::smooth(i as f32 / 60.0);
            let t = g.step(&at(facing), 1.0 / 60.0);
            let seen = facing + t.head.yaw + t.body.yaw;
            assert!(seen.abs() < 13.0, "{seen} at {facing}");
        }
    }
}
