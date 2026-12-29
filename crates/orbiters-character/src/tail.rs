//! What a tail does whatever is played: the shape it hangs in when nobody asks anything of it, a life of its own, the counterweight
//! it is to the hips, and what it does not go through. An animation says the rest ([`crate::pose::Tail`]); the PhysBones swing
//! round all of it.
use crate::anim::smooth;
use crate::frame::Frame;
use crate::physdata::PhysBoneSettings;
use crate::pose::Tail;
use crate::touch::spring::Spring;
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

mod lay;
pub use lay::{InTheWay, Shape, bend, draw, lay, line};
pub(crate) use lay::{Capsule, ROUND, Rests, body};

/// Turns up of each bone, degrees, that make a tail modelled as a rod hang as one does: it goes on from the back, falls, and its
/// tip turns up a little. `at`: its bones at rest, hip heights, base to tip. One modelled with a shape of its own keeps that.
/// `seen` is how much of that length has anything on it: the shape is made in that part.
pub(crate) fn at_rest(at: &[Vec3], seen: f32) -> Vec<f32> {
    let n = at.len();
    let ways: Vec<Vec3> = at.windows(2).map(|p| p[1] - p[0]).collect();
    let long: f32 = ways.iter().map(|w| w.length()).sum::<f32>() * seen;
    if n < 3 || long < 1e-3 {
        return vec![0.0; n];
    }
    let bent: f32 = ways.windows(2).filter(|w| w[0].length().min(w[1].length()) > 1e-4).map(|w| w[0].angle_between(w[1]).to_degrees()).sum();
    let rod = 1.0 - smooth((bent - 15.0) / 60.0);
    let up = |d: Vec3| d.y.atan2(d.x.hypot(d.z)).to_degrees();
    let all = up(at[n - 1] - at[0]);
    // One modelled up or down stays about there.
    let leans = if all > 15.0 { all - 15.0 } else { (all + 35.0).min(0.0) * 0.5 };
    // A stump only perks up a little.
    let k = smooth((long - 0.25) / 0.55);
    // The longer it is the flatter it falls: it ends over the ground.
    let (falls, all_of_it) = ((0.95 / long).min(1.0).powf(1.6), (1.9 / long).min(1.0));
    let hangs = |s: f32| {
        const SIDE: [(f32, f32); 5] = [(0.0, -20.0), (0.25, -50.0), (0.45, -75.0), (0.70, -55.0), (1.0, 20.0)];
        let i = SIDE.iter().rposition(|k| k.0 <= s).unwrap_or(0).min(SIDE.len() - 2);
        let (a, b) = (SIDE[i], SIDE[i + 1]);
        let is = a.1 + (b.1 - a.1) * ((s - a.0) / (b.0 - a.0)).min(1.0);
        (-20.0 + (is + 20.0) * if is < -20.0 { falls } else { 1.0 }) * all_of_it
    };
    let (mut done, mut had, mut out) = (0.0, 0.0f32, vec![]);
    for i in 0..n {
        let s = (had / long).min(1.0);
        let is = up(ways[i.min(n - 2)]);
        let to = ((hangs(s) * k + 8.0 * (1.0 - k)) + leans - is) * rod;
        out.push(to - done);
        done = to;
        had += ways.get(i).map_or(0.0, |w| w.length());
    }
    out
}

/// The PhysBone of a tail that has none.
pub(crate) fn swings(root: usize) -> PhysBoneSettings {
    PhysBoneSettings {
        object: "Tail".into(),
        enabled: true,
        version: 1,
        integration_type: 1,
        root,
        pull: 0.2,
        spring: 0.35,
        stiffness: 0.2,
        limit_type: 1,
        max_angle_x: 60.0,
        allow_grabbing: 1,
        grab_movement: 0.8,
        is_animated: true,
        ..PhysBoneSettings::default()
    }
}

/// Something a tail lies on, or goes round: a box with its edges rounded, stage space, hip heights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub mid: Vec3,
    pub half: Vec3,
    /// Degrees, as a root's.
    pub yaw: f32,
    pub round: f32,
}
impl Block {
    /// How far `p` is from its skin and the way out there: below 0 inside.
    pub(crate) fn off(&self, p: Vec3) -> (f32, Vec3) {
        let q = Quat::from_rotation_y(self.yaw.to_radians());
        let v = q.inverse() * (p - self.mid);
        let core = (self.half - Vec3::splat(self.round)).max(Vec3::ZERO);
        let d = v.abs() - core;
        let sign = Vec3::new(1f32.copysign(v.x), 1f32.copysign(v.y), 1f32.copysign(v.z));
        let out = d.max(Vec3::ZERO);
        let far = out.length();
        if far > 1e-5 {
            return (far - self.round, q * (out / far * sign));
        }
        let deep = d.max_element();
        let way = if d.y == deep { Vec3::Y } else if d.x == deep { Vec3::X } else { Vec3::Z };
        (deep - self.round, q * (way * sign))
    }
}

const PARTS: usize = 8;
/// Seconds each of the eight parts is behind the one before it.
const LATE: f32 = 0.075;

/// What it does by itself.
#[derive(Clone, Debug)]
pub(crate) struct Living {
    /// Seconds, its own: an idle that begins again does not take it back.
    now: f32,
    /// Where its two slow waves are, turns.
    across: f32,
    nods: f32,
    /// The side it is on for now, and when it thinks of another.
    side: Spring<f32>,
    to: f32,
    until: f32,
    /// A flick of its tip, seconds since, and which way.
    flick: (f32, f32),
    next_flick: f32,
    count: u32,
    /// What comes in at its root and runs down it: (up, right) for each part.
    runs: [[f32; 2]; PARTS],
    /// The hips a frame ago and where they are most of the time: place, and turn to the right.
    hips: Option<(Vec3, f32)>,
    mean: (f32, f32),
    rise: f32,
}
impl Default for Living {
    fn default() -> Self {
        Self {
            now: 0.0,
            across: 0.0,
            nods: 0.3,
            side: Spring::default(),
            to: 1.0,
            until: 3.0,
            flick: (9.0, 1.0),
            next_flick: 2.6,
            count: 0,
            runs: [[0.0; 2]; PARTS],
            hips: None,
            mean: (0.0, 0.0),
            rise: 0.0,
        }
    }
}

impl Living {
    /// From the beginning of an animation: the same every time.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// Adds to the frame's tail what it does by itself in these `dt` seconds. `held`: 1 while a hand has it. `calm`: less motion is wanted.
    pub fn step(&mut self, f: &mut Frame, held: f32, calm: bool, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        let said = f.pose.tail;
        let brisk = said.brisk.clamp(-1.0, 1.5);
        let alive = (1.0 - said.still).clamp(0.0, 1.0) * (1.0 - held) * if calm { 0.4 } else { 1.0 };
        let wide = 1.0 + 0.45 * brisk;
        self.now += dt;
        let uneven = 1.0 + 0.3 * (self.now * 0.61).sin() + 0.2 * (self.now * 0.37 + 1.0).sin();
        let pace = (1.25 * brisk).exp2();
        self.across = (self.across + 0.23 * pace * uneven * dt).fract();
        self.nods = (self.nods + 0.147 * pace * uneven * dt).fract();
        let count = self.count;
        let hash = |k: u32| crate::fx::hash(count, k, 41);
        if self.now > self.until {
            let (far, long) = (0.35 + 0.65 * hash(1), 4.5 + 5.0 * hash(2));
            self.to = -self.to.signum() * far;
            self.until = self.now + long / pace.max(0.6);
            self.count += 1;
        }
        self.side.toward(self.to, 1.7, 1.0, dt);
        self.flick.0 += dt;
        if self.now > self.next_flick {
            self.flick = (0.0, if hash(3) < 0.5 { -1.0 } else { 1.0 });
            self.next_flick = self.now + (3.2 + 5.0 * hash(4)) / pace.max(0.5);
            self.count += 1;
        }

        // The hips go one way, its root the other; up in a fall, down on the way up.
        let (r, p) = (&f.root, &f.pose);
        let at = r.pos + r.rot() * p.hips;
        let turn = r.yaw + p.pelvis.yaw + 0.6 * p.pelvis.lean;
        let (mut right, mut up) = (0.0, 0.0);
        if let Some((was, had)) = self.hips.filter(|(was, _)| dt > 0.0 && was.distance(at) < 0.3) {
            let go = (at - was) / dt;
            self.rise += (go.y - self.rise) * (dt * 14.0).min(1.0);
            up = -17.0 * (self.rise / 1.4).tanh();
            let k = (dt * 0.9).min(1.0);
            // Its own speed, across the body, and how fast it turns.
            let across = (r.rot().inverse() * go).x;
            let turns = (turn - had) - 360.0 * ((turn - had) / 360.0).round();
            let v = (across * 34.0 + turns / dt * 0.10).clamp(-60.0, 60.0);
            self.mean.0 += (v - self.mean.0) * (dt * 9.0).min(1.0);
            self.mean.1 += (p.pelvis.lean + p.hips.x * 90.0 - self.mean.1) * k;
            right = -self.mean.0.clamp(-26.0, 26.0) - 0.7 * (p.pelvis.lean + p.hips.x * 90.0 - self.mean.1).clamp(-16.0, 16.0);
        }
        self.hips = Some((at, turn));

        // That comes in at the root and runs down to the tip.
        let k = 1.0 - (-dt / LATE).exp();
        let free = (1.0 - said.still).clamp(0.0, 1.0);
        let mut from = [up * 0.30, right * 0.26 + 6.0 * self.side.x * alive];
        for part in &mut self.runs {
            for (x, to) in part.iter_mut().zip(from) {
                *x += (to - *x) * k;
            }
            from = *part;
        }
        let gone = self.flick.0 / 0.62;
        let flick = if gone < 1.0 { (gone * TAU * 0.75).sin() * (1.0 - gone) * smooth(gone * 5.0) } else { 0.0 };
        let sways = 0.75 + 0.25 * (self.now * 0.23 + 0.5).sin();
        let t = &mut f.pose.tail;
        for (i, part) in t.parts.iter_mut().enumerate() {
            let s = i as f32 / (PARTS - 1) as f32;
            let grows = 0.35 + 0.65 * s;
            let across = ((self.across - 0.62 * s) * TAU).sin();
            let nods = ((self.nods - 0.48 * s) * TAU).sin();
            part[0] += self.runs[i][0] * free + 3.0 * nods * grows * wide * alive;
            part[1] += self.runs[i][1] * free + 6.6 * across * grows * wide * sways * alive;
            if i >= 5 {
                part[1] += 15.0 * flick * self.flick.1 * wide * alive;
                part[0] += 5.0 * flick * wide * alive;
            }
        }
    }
}

/// The shapes a tail takes, as what they change in one that hangs. A tail is a heavy rope: hanging is what it does, up is for a
/// reason. `to` is the side it is on, from -1 to the own left to 1 to the own right.
impl Tail {
    /// Down behind the legs, the tip a little up and to one side: at ease.
    pub fn hangs(to: f32) -> Self {
        Self::bends([0.0, 14.0 * to], [0.0, 14.0 * to], [6.0, 40.0 * to])
    }
    /// Out and down behind the leg that carries nothing, and back at the tip: weight on one leg.
    pub fn low_s(to: f32) -> Self {
        Self { side: 16.0 * to, ..Self::bends([6.0, 30.0 * to], [2.0, -16.0 * to], [14.0, -72.0 * to]) }
    }
    /// Along the way it came, in one long shallow bend: a run, a leap, a ride.
    pub fn trails(to: f32) -> Self {
        Self { lift: 24.0, side: 6.0 * to, ..Self::bends([8.0, 8.0 * to], [16.0, 8.0 * to], [-40.0, 20.0 * to]) }
    }
    /// Out to one side below the hip: against what the body does on the other.
    pub fn counter(to: f32) -> Self {
        Self { lift: 12.0, side: 30.0 * to, ..Self::bends([10.0, 26.0 * to], [12.0, 4.0 * to], [-14.0, -34.0 * to]) }
    }
    /// Up in a round S whose tip folds over: joy, showing off. Not for less.
    pub fn raised(to: f32) -> Self {
        Self { lift: 44.0, side: 8.0 * to, ..Self::bends([34.0, 14.0 * to], [50.0, 10.0 * to], [-96.0, 46.0 * to]) }
    }
    /// Close to the legs, nothing in the tip: tired, wet, ashamed, cold.
    pub fn tucked(to: f32) -> Self {
        Self { lift: -12.0, ..Self::bends([-8.0, 8.0 * to], [-2.0, 10.0 * to], [-34.0, 26.0 * to]) }
    }
    /// Along what it sits on and down over the edge behind it.
    pub fn over_edge(to: f32) -> Self {
        Self { lift: 26.0, side: 8.0 * to, ..Self::bends([-16.0, 10.0 * to], [-14.0, 8.0 * to], [4.0, 42.0 * to]) }
    }
    /// Round the feet, or round what it holds: low, and to the front on that side.
    pub fn wraps(to: f32) -> Self {
        Self { side: 34.0 * to, ..Self::bends([4.0, 44.0 * to], [4.0, 40.0 * to], [-8.0, 62.0 * to]) }
    }
    /// Stiff with fright, for a moment.
    pub fn puffed() -> Self {
        Self { lift: 36.0, still: 0.8, ..Self::bends([10.0, 0.0], [34.0, 0.0], [-38.0, 0.0]) }
    }
    /// A wag: the root leads, the tip comes a quarter behind. `turns` is where it is in it, `by` how far to each side, degrees in all.
    pub fn lash(turns: f32, by: f32) -> Self {
        let mut out = Self { side: 0.16 * by * (turns * TAU).sin(), ..Self::default() };
        for (i, p) in out.parts.iter_mut().enumerate() {
            let s = i as f32 / (PARTS - 1) as f32;
            p[1] = by * (0.075 + 0.075 * s) * ((turns - 0.05 - 0.30 * s) * TAU).sin();
        }
        out
    }
    /// A flick of the tip alone, `t` seconds after it began: to one side, over, and home.
    pub fn flick(t: f32, by: f32) -> Self {
        let mut out = Self::default();
        for (i, p) in out.parts.iter_mut().enumerate().skip(4) {
            let x = (t - 0.045 * (i - 4) as f32) / 0.55;
            if (0.0..1.0).contains(&x) {
                p[1] = by * 0.34 * (x * TAU).sin() * (1.0 - x);
            }
        }
        out
    }
    /// Its shape said as people see it: how much its first, its middle and its last third bend, degrees (up, toward the own right).
    pub fn bends(root: [f32; 2], middle: [f32; 2], tip: [f32; 2]) -> Self {
        // (Eight parts: three, two and three of them.)
        let third = |b: [f32; 2], n: f32| [b[0] / n, b[1] / n];
        let (r, m, t) = (third(root, 3.0), third(middle, 2.0), third(tip, 3.0));
        Self { parts: [r, r, r, m, m, t, t, t], ..Self::default() }
    }
    /// How awake it is by itself: -1 drowsy, 0 at ease, 1 excited.
    pub fn brisk(mut self, by: f32) -> Self {
        self.brisk += by;
        self
    }
    /// How little it does by itself: 1 nothing, it is then exactly the shape that is written.
    pub fn still(mut self, by: f32) -> Self {
        self.still += by;
        self
    }
    /// A blow that runs through it from root to tip, `t` seconds after it: out to one side (+ the own right), over and home.
    pub fn whip(t: f32, by: f32) -> Self {
        let mut out = Self::default();
        for (i, p) in out.parts.iter_mut().enumerate() {
            let x = (t - 0.055 * i as f32) / 0.62;
            if (0.0..1.0).contains(&x) {
                p[1] = by / PARTS as f32 * (x * TAU).sin() * (1.0 - x) * 1.6;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec3;

    fn up_of(at: &[Vec3]) -> Vec<f32> {
        let mut sum = 0.0;
        at_rest(at, 1.0).iter().map(|d| {
            sum += d;
            sum
        }).collect()
    }

    #[test]
    fn a_rod_hangs_like_a_tail_and_a_shaped_one_keeps_its_shape() {
        let rod: Vec<Vec3> = (0..9).map(|i| vec3(0.0, 1.0, -0.2 * i as f32)).collect();
        let ups = up_of(&rod);
        assert!(ups[0] < -15.0 && ups[4] < -40.0 && ups[8] > 0.0 && ups[5..].windows(2).all(|w| w[1] >= w[0] - 1e-3), "{ups:?}");
        // It ends over the ground, a longer one too.
        for long in [0.5, 0.9, 1.6, 2.2, 3.0] {
            let at: Vec<Vec3> = (0..11).map(|i| vec3(0.0, 1.0, -0.1 * long * i as f32)).collect();
            let low = up_of(&at)[..10].iter().fold((1.0f32, 1.0f32), |(y, low), u| { let y = y + 0.1 * long * u.to_radians().sin(); (y, low.min(y)) }).1;
            assert!(low > 0.05, "{long}: {low}");
        }
        // As many bones as there are: the same tail.
        let fine: Vec<Vec3> = (0..33).map(|i| vec3(0.0, 1.0, -0.05 * i as f32)).collect();
        assert!((up_of(&fine)[16] - ups[4]).abs() < 4.0);
        // A round one is left alone, and so is what is too short to say.
        let round: Vec<Vec3> = (0..9).map(|i| { let a = i as f32 * 0.35; vec3(0.0, 1.0 - 0.3 * a.sin(), -0.3 * (1.0 - a.cos())) }).collect();
        assert!(at_rest(&round, 1.0).iter().all(|d| d.abs() < 1e-3));
        assert_eq!(at_rest(&rod[..2], 1.0), [0.0; 2]);
        let stump: Vec<Vec3> = (0..4).map(|i| vec3(0.0, 1.0, -0.06 * i as f32)).collect();
        assert!(up_of(&stump).iter().all(|u| u.abs() < 12.0));
    }

    #[test]
    fn a_block_says_the_way_out() {
        let b = Block { mid: Vec3::Y, half: vec3(1.0, 0.2, 1.0), yaw: 30.0, round: 0.1 };
        let (d, way) = b.off(vec3(0.0, 1.1, 0.0));
        assert!((d + 0.1).abs() < 1e-3 && way.distance(Vec3::Y) < 1e-3, "{d} {way}");
        let (d, way) = b.off(vec3(0.0, 1.5, 0.0));
        assert!((d - 0.3).abs() < 1e-3 && way.distance(Vec3::Y) < 1e-3, "{d} {way}");
    }
}
