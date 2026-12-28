//! Motion as pure functions of time.
use crate::frame::{Foot, Frame, Root};
use crate::linear::Linear;
use crate::pose::{Arm, Face, Fingers, Pose, j};
use glam::Vec3;
use std::f32::consts::{PI, TAU};

pub fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}
/// Where t is between a and b, held to 0..1.
pub fn span(t: f32, a: f32, b: f32) -> f32 {
    if b <= a { f32::from(t >= b) } else { clamp01((t - a) / (b - a)) }
}
pub fn remap(x: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    c + (d - c) * span(x, a, b)
}
pub fn smooth(x: f32) -> f32 {
    let x = clamp01(x);
    x * x * (3.0 - 2.0 * x)
}
/// Rises from a over `ramp`, holds, falls before b.
pub fn window(t: f32, a: f32, b: f32, ramp: f32) -> f32 {
    smooth((t - a) / ramp) * smooth((b - t) / ramp)
}

/// How a movement gets from one key to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    Linear,
    /// Slow, fast, slow: the everyday one, as a hand goes from one place to another (of all the ways there the one with the
    /// least jerk: its push begins and ends at nothing).
    InOut,
    /// The same, stronger: longer at both ends.
    Strong,
    /// Starts slowly, arrives at full speed: falling, a blow landing.
    In,
    /// Leaves at once, arrives softly.
    Out,
    /// Like `Out`, much faster at first: a snap.
    Snap,
    /// Passes the mark by a share and comes back: 0.1 a little, 0.3 a lot.
    Over(f32),
    /// First goes a little the other way, then arrives past the mark and settles.
    Wind(f32),
    /// Arrives and rings like a spring: swings before it settles, softness 0 to 1.
    Ring(f32),
    /// Stays at the last key until this one's time.
    Hold,
    Bounce,
}
impl Ease {
    pub fn at(self, x: f32) -> f32 {
        let x = clamp01(x);
        match self {
            Ease::Linear => x,
            Ease::InOut => x * x * x * (x * (x * 6.0 - 15.0) + 10.0),
            Ease::Strong => x.powi(4) * (35.0 - x * (84.0 - x * (70.0 - 20.0 * x))),
            Ease::In => x * x * (0.35 + 0.65 * x),
            Ease::Out => 1.0 - (1.0 - x).powi(3),
            Ease::Snap => 1.0 - (1.0 - x).powi(5),
            Ease::Over(k) => {
                // The peak of the back curve for a given s is found close enough by this.
                let s = 10.0 * k.max(0.0).powf(0.72) * 0.94;
                let y = x - 1.0;
                1.0 + y * y * ((s + 1.0) * y + s)
            }
            Ease::Wind(k) => {
                let s = 9.0 * k.max(0.0).powf(0.72);
                if x < 0.5 {
                    let y = 2.0 * x;
                    y * y * ((s + 1.0) * y - s) * 0.5
                } else {
                    let y = 2.0 * x - 2.0;
                    (y * y * ((s + 1.0) * y + s) + 2.0) * 0.5
                }
            }
            Ease::Ring(k) => {
                if x >= 1.0 {
                    return 1.0;
                }
                let end = 1.0 - x;
                1.0 - (-(5.5 - 2.5 * clamp01(k)) * x).exp() * (x * TAU * (1.0 + 1.6 * clamp01(k))).cos() * end.powf(0.6)
            }
            Ease::Hold => f32::from(x >= 1.0),
            Ease::Bounce => {
                let (n, d) = (7.5625, 2.75);
                if x < 1.0 / d {
                    n * x * x
                } else if x < 2.0 / d {
                    n * (x - 1.5 / d).powi(2) + 0.75
                } else if x < 2.5 / d {
                    n * (x - 2.25 / d).powi(2) + 0.9375
                } else {
                    n * (x - 2.625 / d).powi(2) + 0.984375
                }
            }
        }
    }
    /// The same between two moments.
    pub fn over(self, t: f32, a: f32, b: f32) -> f32 {
        self.at(span(t, a, b))
    }
}

/// Keys of anything that blends: (time, value, how it is reached). Held before the first and after the last.
pub fn track<T: Linear>(t: f32, keys: &[(f32, T, Ease)]) -> T {
    let Some(first) = keys.first() else { return T::zero() };
    if t <= first.0 {
        return first.1;
    }
    for w in keys.windows(2) {
        if t < w[1].0 {
            return w[0].1.mix(w[1].1, w[1].2.over(t, w[0].0, w[1].0));
        }
    }
    keys[keys.len() - 1].1
}

/// One smooth line through all keys, never stopping at them unless they turn back: for paths and slow changes.
pub fn curve<T: Linear>(t: f32, keys: &[(f32, T)]) -> T {
    let n = keys.len();
    if n == 0 {
        return T::zero();
    }
    if t <= keys[0].0 {
        return keys[0].1;
    }
    if t >= keys[n - 1].0 {
        return keys[n - 1].1;
    }
    let i = keys.iter().rposition(|k| k.0 <= t).unwrap_or(0);
    line(t, i, n, &|k| keys[k])
}

/// `curve` that closes on itself after `period`: the last key flows into the first. Times within 0..period.
pub fn curve_loop<T: Linear>(t: f32, period: f32, keys: &[(f32, T)]) -> T {
    let n = keys.len();
    if n == 0 {
        return T::zero();
    }
    let t = t.rem_euclid(period);
    let at = |k: usize| {
        let (turn, i) = ((k / n) as f32 - 1.0, k % n);
        (keys[i].0 + turn * period, keys[i].1)
    };
    let i = (0..3 * n).rev().find(|&k| at(k).0 <= t).unwrap_or(0);
    line(t, i, 3 * n, &at)
}

fn line<T: Linear>(t: f32, i: usize, n: usize, at: &dyn Fn(usize) -> (f32, T)) -> T {
    let slope = |k: usize| {
        if k == 0 || k + 1 >= n {
            return T::zero();
        }
        let (a, b) = (at(k - 1), at(k + 1));
        b.1.plus(a.1.times(-1.0)).times(1.0 / (b.0 - a.0).max(1e-4))
    };
    let (a, b) = (at(i), at(i + 1));
    let d = (b.0 - a.0).max(1e-4);
    let s = (t - a.0) / d;
    let (s2, s3) = (s * s, s * s * s);
    a.1.times(2.0 * s3 - 3.0 * s2 + 1.0)
        .plus(slope(i).times((s3 - 2.0 * s2 + s) * d))
        .plus(b.1.times(3.0 * s2 - 2.0 * s3))
        .plus(slope(i + 1).times((s3 - s2) * d))
}

/// A spring let go at 0 toward 1, `t` seconds later. `hz` swings a second; `damp` 0.2 lively, 0.5 soft, 1 no swing.
pub fn spring(t: f32, hz: f32, damp: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    let w = hz * TAU;
    let d = damp.clamp(0.02, 1.0);
    if d >= 0.999 {
        return 1.0 - (1.0 + w * t) * (-w * t).exp();
    }
    let wd = w * (1.0 - d * d).sqrt();
    1.0 - (-d * w * t).exp() * ((wd * t).cos() + d * w / wd * (wd * t).sin())
}
/// The answer to a knock at 0: out to about 1 and back, ringing out.
pub fn wobble(t: f32, hz: f32, damp: f32) -> f32 {
    if t <= 0.0 { 0.0 } else { (-damp.max(0.01) * hz * TAU * t).exp() * (hz * TAU * t).sin() }
}

/// Smooth wandering between about -1 and 1 that repeats exactly every `period` seconds. `busy` is how many times it
/// turns in a period, about.
pub fn noise(t: f32, period: f32, busy: u32, seed: u32) -> f32 {
    let x = t / period;
    let b = busy.max(1);
    let mut v = 0.0;
    for k in 0..4u32 {
        let c = (b + k * b.div_ceil(2) + k) as f32;
        let ph = crate::fx::hash(seed, k, 3) * TAU;
        v += (x * c * TAU + ph).sin() * [0.55, 0.36, 0.22, 0.12][k as usize];
    }
    v
}
pub fn noise3(t: f32, period: f32, busy: u32, seed: u32) -> Vec3 {
    Vec3::new(noise(t, period, busy, seed), noise(t, period, busy, seed + 101), noise(t, period, busy, seed + 202))
}

/// Whole waves in a period: `count` of them, from 0, `lag` in turns.
pub fn wave(t: f32, period: f32, count: u32, lag: f32) -> f32 {
    ((t / period * count as f32 - lag) * TAU).sin()
}

/// Eyelids: about `count` blinks in a loop of `period`, at uneven moments, one of them double. 0 open, 1 closed.
pub fn blinks(t: f32, period: f32, count: u32, seed: u32) -> f32 {
    let t = t.rem_euclid(period);
    let slot = period / count.max(1) as f32;
    (0..count)
        .map(|k| {
            let at = (k as f32 + 0.2 + 0.6 * crate::fx::hash(seed, k, 1)) * slot;
            let twice = if k == seed % count.max(1) { blink_at(t, at + 0.26) } else { 0.0 };
            blink_at(t, at).max(twice)
        })
        .fold(0.0, f32::max)
}
/// One blink that starts at `at`: closes in 70 ms, opens in 150.
pub fn blink_at(t: f32, at: f32) -> f32 {
    let x = t - at;
    if x < 0.0 { 0.0 } else { smooth(x / 0.07) * (1.0 - smooth((x - 0.09) / 0.15)) }
}

/// Air in the chest, 0 to 1, `count` breaths in `period`: in faster than out, a short rest when empty.
pub fn breath(t: f32, period: f32, count: u32) -> f32 {
    let x = (t / period * count as f32).rem_euclid(1.0);
    if x < 0.42 { smooth(x / 0.42) } else { 1.0 - smooth((x - 0.42) / 0.5) }
}

/// What air does to the body: add to pose and face.
pub fn breathe(pose: &mut Pose, face: &mut Face, air: f32, depth: f32) {
    let k = air * depth;
    face.breath += k;
    face.belly += k * 0.45;
    pose.spine.pitch -= 0.7 * k;
    pose.chest.pitch -= 1.5 * k;
    pose.upper_chest.pitch -= 1.0 * k;
    pose.neck.pitch += 1.7 * k;
    pose.head.pitch += 0.9 * k;
    for a in [&mut pose.arm_l, &mut pose.arm_r] {
        a.shrug += 3.0 * k;
        a.side += 1.2 * k;
    }
    pose.hips.y += 0.0025 * k;
}

/// How late each part follows, seconds: drag and overlap for a whole pose at once.
#[derive(Clone, Copy, Debug)]
pub struct Lag {
    pub torso: f32,
    pub head: f32,
    pub arms: f32,
    pub forearms: f32,
    pub hands: f32,
    pub fingers: f32,
    pub tail: f32,
}
impl Default for Lag {
    fn default() -> Self {
        Self { torso: 0.03, head: 0.06, arms: 0.05, forearms: 0.09, hands: 0.13, fingers: 0.17, tail: 0.10 }
    }
}
impl Lag {
    pub fn times(self, k: f32) -> Self {
        Self {
            torso: self.torso * k,
            head: self.head * k,
            arms: self.arms * k,
            forearms: self.forearms * k,
            hands: self.hands * k,
            fingers: self.fingers * k,
            tail: self.tail * k,
        }
    }
}
/// The movement `f`, its parts arriving one after another from the hips outward.
pub fn overlap(t: f32, lag: Lag, f: impl Fn(f32) -> Pose) -> Pose {
    let mut p = f(t);
    let torso = f(t - lag.torso);
    (p.chest, p.upper_chest) = (torso.chest, torso.upper_chest);
    let head = f(t - lag.head);
    (p.neck, p.head) = (torso.neck, head.head);
    let (a, fo, h, fi) = (f(t - lag.arms), f(t - lag.forearms), f(t - lag.hands), f(t - lag.fingers));
    let arm = |g: fn(&Pose) -> Arm| {
        let (a, fo, h, fi) = (g(&a), g(&fo), g(&h), g(&fi));
        Arm { elbow: fo.elbow, forearm: fo.forearm, wrist: h.wrist, wrist_side: h.wrist_side, fingers: fi.fingers, ..a }
    };
    p.arm_l = arm(|p| p.arm_l);
    p.arm_r = arm(|p| p.arm_r);
    p.tail = f(t - lag.tail).tail;
    p
}

/// Ready stands to start from: arms down, alive. Feet are goals: see `Ctx::feet`.
pub mod stand {
    use super::*;

    /// At ease: soft elbows and knees, fingers half curled, shoulders down.
    pub fn relaxed() -> Pose {
        let arm = Arm {
            shrug: 0.0,
            reach: 1.0,
            fwd: -4.0,
            side: 11.5,
            twist: 16.0,
            elbow: 19.0,
            forearm: 16.0,
            wrist: 6.0,
            wrist_side: 0.0,
            fingers: Fingers::RELAXED,
        };
        Pose {
            hips: Vec3::new(0.0, -0.022, 0.0),
            spine: j(1.0, 0.0, 0.0),
            neck: j(3.0, 0.0, 0.0),
            head: j(-2.0, 0.0, 0.0),
            arm_l: arm,
            arm_r: arm,
            ..Pose::default()
        }
    }

    /// Weight on one leg: `k` -1 all on the left, 1 all on the right. Add it to any stand. It reads best with the free
    /// foot a little ahead and turned out.
    pub fn shift(k: f32) -> Pose {
        let a = k.abs();
        let mut p = Pose {
            hips: Vec3::new(0.092 * k, -0.016 * a, 0.0),
            pelvis: j(0.0, -5.0 * k, -8.0 * k),
            spine: j(0.0, 2.0 * k, 6.5 * k),
            chest: j(0.0, 3.0 * k, 5.2 * k),
            upper_chest: j(0.0, 1.0 * k, 2.2 * k),
            neck: j(0.0, -0.5 * k, -3.0 * k),
            head: j(0.0, -0.5 * k, -3.2 * k),
            ..Pose::default()
        };
        // The arm of the loaded side hangs clear of the hip.
        p.arm_l.side = if k < 0.0 { 5.0 * a } else { -1.0 * a };
        p.arm_r.side = if k > 0.0 { 5.0 * a } else { -1.0 * a };
        p.tail.side = -9.0 * k;
        p
    }

    /// Chest out, chin level, hands a little away from the body.
    pub fn proud() -> Pose {
        let mut p = relaxed();
        p.pelvis.pitch = 3.0;
        p.spine.pitch = -4.0;
        p.chest.pitch = -6.0;
        p.neck.pitch = 6.0;
        p.head.pitch = 0.0;
        let arm = Arm { reach: -7.0, side: 17.0, fwd: -4.0, elbow: 24.0, twist: 4.0, ..p.arm_l };
        p.tail.lift = 10.0;
        p.arms(arm)
    }
}

/// How a walk looks. Degrees and hip heights.
#[derive(Clone, Copy, Debug)]
pub struct Gait {
    /// Seconds a step.
    pub step: f32,
    /// How high the foot passes.
    pub lift: f32,
    /// How low the hips are carried, how much they rise and fall, how far they go over the standing foot.
    pub low: f32,
    pub bounce: f32,
    pub sway: f32,
    /// Hips turning with the leg that reaches, and dropping on its side.
    pub twist: f32,
    pub drop: f32,
    pub arms: f32,
    /// Trunk forward.
    pub lean: f32,
    /// Heel rising behind, toes rising before the foot lands.
    pub heel: f32,
    pub toes: f32,
    /// Width between the feet, 1 as they stand.
    pub width: f32,
    /// Share of a step the foot is in the air: 0.8 a walk, 1.1 and more a run.
    pub air: f32,
}
impl Gait {
    pub const WALK: Self = Self {
        step: 0.5,
        lift: 0.075,
        low: 0.035,
        bounce: 0.014,
        sway: 0.026,
        twist: 7.0,
        drop: 3.5,
        arms: 17.0,
        lean: 2.5,
        heel: 34.0,
        toes: 14.0,
        width: 0.6,
        air: 0.78,
    };
    /// Slow, weighty, sure of itself.
    pub const SWAGGER: Self = Self {
        step: 0.62,
        lift: 0.085,
        low: 0.045,
        bounce: 0.02,
        sway: 0.045,
        twist: 11.0,
        drop: 5.5,
        arms: 21.0,
        lean: -1.0,
        heel: 36.0,
        toes: 18.0,
        width: 0.62,
        air: 0.76,
    };
    pub const SNEAK: Self = Self {
        step: 0.72,
        lift: 0.13,
        low: 0.12,
        bounce: 0.01,
        sway: 0.03,
        twist: 6.0,
        drop: 2.0,
        arms: 8.0,
        lean: 16.0,
        heel: 26.0,
        toes: 4.0,
        width: 0.75,
        air: 0.72,
    };
    pub const RUN: Self = Self {
        step: 0.29,
        lift: 0.17,
        low: 0.055,
        bounce: 0.032,
        sway: 0.012,
        twist: 13.0,
        drop: 3.0,
        arms: 40.0,
        lean: 11.0,
        heel: 48.0,
        toes: 8.0,
        width: 0.35,
        air: 1.22,
    };
    pub const HAPPY: Self = Self {
        step: 0.4,
        lift: 0.1,
        low: 0.03,
        bounce: 0.034,
        sway: 0.022,
        twist: 8.0,
        drop: 4.0,
        arms: 26.0,
        lean: 0.0,
        heel: 42.0,
        toes: 12.0,
        width: 0.6,
        air: 0.86,
    };
}

/// Where a walk has come to.
#[derive(Clone, Copy, Debug)]
pub struct Walked {
    pub root: Root,
    pub feet: [Foot; 2],
    /// Add it to the pose the character carries itself in.
    pub pose: Pose,
    /// 1 walking, 0 standing.
    pub going: f32,
}

/// How far along a way of length 1 between `from` and `to`: gathering speed for `up` seconds, slowing for `down`.
pub fn travel(t: f32, from: f32, to: f32, up: f32, down: f32) -> f32 {
    let all = (to - from).max(1e-3);
    let (up, down) = (up.clamp(1e-3, all * 0.5), down.clamp(1e-3, all * 0.5));
    let v = 1.0 / (all - 0.5 * up - 0.5 * down);
    let x = (t - from).clamp(0.0, all);
    // Speed rises and falls as a smooth step, whose integral is x^3 - x^4 / 2.
    let part = |x: f32| x * x * x - 0.5 * x * x * x * x;
    if x < up {
        v * up * part(x / up)
    } else if x < all - down {
        v * (0.5 * up + x - up)
    } else {
        1.0 - v * down * part((all - x) / down)
    }
}
/// When `walk`'s path must have come to its end, so that both feet close under the character.
pub fn walk_end(start: f32, steps: u32, gait: &Gait) -> f32 {
    start + (steps as f32 - 0.5) * gait.step
}

/// Walks along `path` (where the character is at a time; still before `start` and after `walk_end`), feet locked where they land. `left` says which foot goes first; the last two
/// steps land on `close`, the feet it goes on standing with (see `Ctx::feet`, `Foot::moved`).
pub fn walk(ctx: &crate::ctx::Ctx, t: f32, start: f32, steps: u32, left: bool, gait: &Gait, close: [Foot; 2], path: impl Fn(f32) -> Root) -> Walked {
    let g = gait;
    let feet_at = |root: &Root, width: f32| ctx.feet(root, width, 7.0);
    let strike = |i: u32| start + (i as f32 + 1.0) * g.step;
    // Where foot k comes down with step i: under where the body will pass half a step after it lands.
    let place = |k: usize, i: u32| {
        if i + 2 >= steps {
            return close[k];
        }
        feet_at(&path(strike(i) + g.step * 0.5), g.width)[k]
    };
    let foot_of = |i: u32| if (i % 2 == 0) == left { 0 } else { 1 };
    let mut feet = [0, 1].map(|k| feet_at(&path(start), 1.0)[k]);
    let mut lead = 0.0;
    for (k, foot) in feet.iter_mut().enumerate() {
        let mine: Vec<u32> = (0..steps).filter(|&i| foot_of(i) == k).collect();
        let mut from = *foot;
        let mut landed: Option<f32> = None;
        for &i in &mine {
            let (down, up) = (strike(i), strike(i) - g.step * g.air);
            let to = place(k, i);
            if t < up {
                // Standing: the heel rises before the foot leaves.
                let begin = (up - g.step * 0.42).max(landed.unwrap_or(f32::MIN));
                from.roll = g.heel * Ease::In.at(span(t, begin, up));
                break;
            }
            if t < down {
                let x = (t - up) / (down - up);
                let go = Ease::InOut.at(x) * 0.7 + x * 0.3;
                let mut f = from.mix(to, go);
                let far = (to.pos - from.pos).length();
                let high = g.lift * clamp01(0.35 + far / 0.5);
                f.pos.y += high * (PI * x.powf(0.8)).sin().max(0.0).powf(0.9);
                f.roll =
                    track(x, &[(0.0, g.heel, Ease::Linear), (0.22, g.heel * 1.12, Ease::Out), (0.72, -g.toes, Ease::InOut), (1.0, -g.toes * 0.8, Ease::InOut)]);
                from = f;
                lead += if k == 0 { -1.0 } else { 1.0 } * (PI * x).sin();
                landed = None;
                break;
            }
            landed = Some(down);
            from = to;
        }
        if let Some(d) = landed
            && t - d < g.step * 0.24
        {
            from.roll = from.roll.max(0.0) - g.toes * 0.8 * (1.0 - Ease::Out.at((t - d) / (g.step * 0.24)));
        }
        *foot = from;
    }
    let end = strike(steps.saturating_sub(1));
    let going = smooth((t - start) / (g.step * 0.8)) * (1.0 - smooth((t - (end - g.step * 0.8)) / (g.step * 1.1)));
    // Steps as a running count: whole numbers at each landing.
    let phase = (t - start) / g.step;
    let sgn = if left { 1.0 } else { -1.0 };
    // +1 while the left foot swings (first when `left`), over the right one.
    let over = (phase * PI).sin() * sgn;
    // +1 when the left foot lands ahead.
    let reach = -(phase * PI).cos() * sgn;
    let updown = -(phase * TAU).cos();
    let mut p = Pose::default();
    let k = going;
    p.hips = Vec3::new(g.sway * over * k, (-g.low + g.bounce * updown) * k, 0.0);
    p.pelvis = j(g.lean * 0.4, g.twist * reach, g.drop * -over) * k;
    p = p.torso(j(g.lean * 0.6, -g.twist * 1.75 * reach, g.drop * 1.15 * over) * k);
    p = p.gaze(j(-g.lean * 0.5 - 1.2 * updown, g.twist * 0.75 * reach, -g.drop * 0.15 * over) * k);
    let late = ((phase - 0.12) * PI).cos() * -sgn;
    let swing = |f: f32| Arm {
        fwd: g.arms * f - 2.0,
        elbow: g.arms * (0.35 + 0.45 * f.max(-0.3)),
        side: 1.5,
        reach: g.arms * 0.22 * f,
        wrist: -5.0 * f,
        ..Arm::default()
    };
    p.arm_l = swing(-late) * k;
    p.arm_r = swing(late) * k;
    p.tail.sway = 26.0 * -(((phase - 0.35) * PI).sin()) * sgn * k;
    p.tail.side = 7.0 * -over * k;
    let _ = lead;
    Walked { root: path(t), feet, pose: p, going }
}

/// The body in the air and landing: height follows gravity between `up` and `down`, and answers how much it is
/// pressed (crouch before the leap, give after the landing): (height above ground, press 0..1, in the air).
pub fn leap(t: f32, up: f32, down: f32, height: f32, crouch: f32, give: f32) -> (f32, f32, bool) {
    if t > up && t < down {
        let x = (t - up) / (down - up);
        return (4.0 * height * x * (1.0 - x), 0.0, true);
    }
    let before = if t <= up { Ease::InOut.over(t, up - crouch, up - crouch * 0.32) * (1.0 - Ease::In.over(t, up - crouch * 0.25, up)) } else { 0.0 };
    let after = if t >= down { Ease::Out.over(t, down, down + give * 0.28) * (1.0 - Ease::InOut.over(t, down + give * 0.28, down + give)) } else { 0.0 };
    (0.0, before.max(after), false)
}

/// Eyes that jump from one thing to the next as eyes do: `spots` within `period`, each held; the loop closes.
/// Give (time it goes there, where).
pub fn glances(t: f32, period: f32, spots: &[(f32, Vec3)]) -> Vec3 {
    looks_round(t, period, spots, 0.09)
}
/// The same, less quickly: for one who takes their time. (The head follows by itself, `crate::gaze`.)
pub fn turns(t: f32, period: f32, spots: &[(f32, Vec3)]) -> Vec3 {
    looks_round(t, period, spots, 0.16)
}
fn looks_round(t: f32, period: f32, spots: &[(f32, Vec3)], secs: f32) -> Vec3 {
    let t = t.rem_euclid(period);
    let n = spots.len();
    if n == 0 {
        return Vec3::new(0.0, 1.5, 6.0);
    }
    let i = spots.iter().rposition(|s| s.0 <= t).unwrap_or(n - 1);
    let from = spots[(i + n - 1) % n].1;
    let since = (t - spots[i].0).rem_euclid(period);
    from.lerp(spots[i].1, Ease::InOut.at(since / secs))
}

/// The pointer for an idle: looks at it when there is one, else at `otherwise`.
pub fn toward_pointer(ctx: &crate::ctx::Ctx, frame: &mut Frame, otherwise: Vec3, head: f32) {
    let k = ctx.attention;
    frame.look.at = otherwise.lerp(ctx.pointer, k);
    frame.look.eyes = 1.0;
    frame.look.head = frame.look.head.max(head * (0.5 + 0.5 * k));
}
