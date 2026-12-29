//! Something with weight on a spring.
use crate::linear::Linear;
use glam::{Quat, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct Spring<T> {
    pub x: T,
    pub v: T,
}
impl<T: Linear> Default for Spring<T> {
    fn default() -> Self {
        Self { x: T::zero(), v: T::zero() }
    }
}

impl<T: Linear> Spring<T> {
    /// Goes on by `dt` toward `to`, exactly: `w` how stiff (radians a second), `z` 1 does not swing, less does.
    pub fn toward(&mut self, to: T, w: f32, z: f32, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let z = z.clamp(0.05, 0.999);
        let (s, d) = (z * w, w * (1.0 - z * z).sqrt());
        let e = (-s * dt).exp();
        let (sin, cos) = (d * dt).sin_cos();
        let x = self.x.plus(to.times(-1.0));
        // x(t) = e (x cos + (v + s x)/d sin)
        let b = self.v.plus(x.times(s)).times(1.0 / d);
        let nx = x.times(cos).plus(b.times(sin)).times(e);
        let nv = b.times(d * cos).plus(x.times(-d * sin)).times(e).plus(nx.times(-s));
        (self.x, self.v) = (nx.plus(to), nv);
    }
}
impl Spring<f32> {
    pub fn still(&self, e: f32) -> bool {
        self.x.abs() < e && self.v.abs() < e * 10.0
    }
}
impl Spring<glam::Vec3> {
    pub fn still(&self, e: f32) -> bool {
        self.x.length() < e && self.v.length() < e * 10.0
    }
}

/// A push that comes and goes within `secs` instead of all at once.
#[derive(Clone, Copy, Debug)]
pub struct Push<T> {
    pub wait: f32,
    pub secs: f32,
    pub time: f32,
    /// The speed it gives altogether.
    pub gives: T,
}
impl<T: Linear> Push<T> {
    pub fn new(wait: f32, secs: f32, gives: T) -> Self {
        Self { wait, secs, time: 0.0, gives }
    }
    /// What it adds to a speed in the next `dt`; none: it is over.
    pub fn step(&mut self, dt: f32) -> Option<T> {
        let so_far = |t: f32| crate::anim::smooth((t - self.wait) / self.secs);
        let before = so_far(self.time);
        self.time += dt;
        (before < 1.0).then(|| self.gives.times(so_far(self.time) - before))
    }
}

/// Radians a second.
const QUICK: f32 = 16.0;

/// A joint with weight: it is where it is wanted for as long as that asks for no sudden change of its speed. Where it does (an arm
/// wanted on the other side of a shoulder from one frame to the next), it speeds up, goes there and slows down.
#[derive(Clone, Copy, Debug, Default)]
pub struct Heavy {
    now: Option<Quat>,
    /// Radians a second, about its parent's axes: its own (none: not known yet) and that of where it is wanted.
    speed: Option<Vec3>,
    wanted: (Quat, Vec3),
}
impl Heavy {
    /// `most`: how fast its speed may change, radians a second each second. Answers where it is and how far that is from `to`.
    pub fn follow(&mut self, to: Quat, most: f32, dt: f32) -> (Quat, f32) {
        let Some(now) = self.now else {
            *self = Self { now: Some(to), speed: None, wanted: (to, Vec3::ZERO) };
            return (to, 0.0);
        };
        let way = |a: Quat, b: Quat| {
            let q = b * a.inverse();
            (if q.w < 0.0 { -q } else { q }).to_scaled_axis()
        };
        let mut e = way(now, to);
        if dt <= 0.0 {
            return (now, e.length());
        }
        // (No arm is as quick as `QUICK`: that is a goal that jumps, right at the start.)
        let mut speed = match self.speed {
            Some(speed) => speed,
            None if e.length() > QUICK * dt => Vec3::ZERO,
            None => {
                *self = Self { now: Some(to), speed: Some(e / dt), wanted: (to, e / dt) };
                return (to, 0.0);
            }
        };
        // Half a turn away both ways are as long: it goes on the way it goes.
        if e.length() > 2.8 && e.dot(speed) < 0.0 {
            e -= e.normalize() * std::f32::consts::TAU;
        }
        let most = most * dt;
        let goes = way(self.wanted.0, to) / dt;
        self.wanted = (to, self.wanted.1 + (goes - self.wanted.1).clamp_length_max(most * 2.0));
        let there = e / dt;
        if (there - speed).length() <= most {
            (self.now, self.speed) = (Some(to), Some(there));
            return (to, 0.0);
        }
        let want = self.wanted.1 + e.normalize_or_zero() * (1.2 * most / dt * e.length()).sqrt();
        speed += (want - speed).clamp_length_max(most);
        let next = (Quat::from_scaled_axis(speed * dt) * now).normalize();
        (self.now, self.speed) = (Some(next), Some(speed));
        (next, way(next, to).length())
    }
    /// Something stopped it there: it goes on from there, no faster than it came.
    pub fn stopped(&mut self, at: Quat, dt: f32) {
        if let (Some(now), Some(speed)) = (self.now, &mut self.speed)
            && dt > 0.0
        {
            let q = at * now.inverse();
            let by = (if q.w < 0.0 { -q } else { q }).to_scaled_axis() / dt;
            *speed = (*speed + by).clamp_length_max(speed.length());
        }
        self.now = Some(at);
    }
}

/// The same for a place, or anything along a line.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drawn {
    now: Vec3,
    speed: Vec3,
    wanted: (Vec3, Vec3),
}
impl Drawn {
    pub fn follow(&mut self, to: Vec3, most: f32, dt: f32) -> Vec3 {
        if dt <= 0.0 {
            return self.now;
        }
        let most = most * dt;
        let goes = (to - self.wanted.0) / dt;
        self.wanted = (to, self.wanted.1 + (goes - self.wanted.1).clamp_length_max(most * 2.0));
        let there = (to - self.now) / dt;
        if (there - self.speed).length() <= most {
            (self.now, self.speed) = (to, there);
            return to;
        }
        let e = to - self.now;
        let want = self.wanted.1 + e.normalize_or_zero() * (1.2 * most / dt * e.length()).sqrt();
        self.speed += (want - self.speed).clamp_length_max(most);
        self.now += self.speed * dt;
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_that_jumps_at_once_does_not_whirl_it_round() {
        let (dt, most) = (1.0 / 60.0, 60.0);
        let mut h = Heavy::default();
        let to = Quat::from_rotation_x(2.9);
        h.follow(Quat::IDENTITY, most, dt);
        let mut was = Quat::IDENTITY;
        for i in 0..90 {
            let (now, off) = h.follow(to, most, dt);
            assert!(was.angle_between(now) < 16.0 * dt, "{i}: {:.2}", was.angle_between(now));
            assert!(i < 60 || off < 0.02, "{i}: still {off:.2} away");
            was = now;
        }
    }

    #[test]
    fn a_heavy_joint_follows_what_is_smooth_and_goes_after_what_jumps() {
        let (dt, most) = (1.0 / 60.0, 60.0);
        let mut h = Heavy::default();
        let to = |t: f32| Quat::from_rotation_x((t * 3.0).sin()) * Quat::from_rotation_y(if t > 1.0 { 2.5 } else { 0.0 });
        let (mut was, mut speed): (Option<Quat>, Option<Vec3>) = (None, None);
        for i in 0..180 {
            let t = i as f32 * dt;
            let (q, off) = h.follow(to(t), most, dt);
            if t > 0.1 && t < 0.99 {
                assert!(off < 1e-4, "{off} behind at {t}");
            }
            if t > 1.8 {
                assert!(q.angle_between(to(t)) < 0.01, "{} off at {t}", q.angle_between(to(t)));
            }
            if let Some(w) = was {
                let v = (q * w.inverse()).to_scaled_axis() / dt;
                if let Some(s) = speed.filter(|_| t > 0.1) {
                    assert!((v - s).length() < most * dt * 1.2, "{} at {t}", (v - s).length());
                }
                speed = Some(v);
            }
            was = Some(q);
        }
    }
}
