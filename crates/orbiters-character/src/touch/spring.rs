//! Something with weight on a spring.
use crate::linear::Linear;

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
