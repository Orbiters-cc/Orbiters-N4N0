//! Going on foot. A walk is a row of footfalls ([`Step`]) and what the body does over them: it is highest over the standing foot and
//! lowest just after the other has landed, as deep as that step is long for these legs; heel first down and heel first up; the
//! pelvis goes with the leg and the chest against it; arms hang from shoulders and come late; no two steps are quite alike.
//!
//! [`walk`] goes along a path known beforehand, as a pure function of time. [`Walker`] goes where it is told from moment to moment,
//! turns on the spot, steps aside, and catches itself when it is pushed.
use crate::anim::{Ease, clamp01, noise, smooth, span, wobble};
use crate::ctx::Ctx;
use crate::frame::{Foot, Root};
use crate::linear;
use crate::pose::{Arm, Pose, Tail, fingers, j};
use crate::touch::spring::Spring;
use glam::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

linear! {
    /// How a walk looks. Degrees and hip heights. Two of them mix into one between them.
    pub struct Gait {
        /// Seconds a step.
        pub step: f32,
        /// How high the foot passes.
        pub lift: f32,
        /// How low the hips are carried over the standing foot, how much they go up and down at least (long steps take more by
        /// themselves), how far they go over the standing foot.
        pub low: f32,
        pub bounce: f32,
        pub sway: f32,
        /// Hips turning with the leg that reaches, and dropping on its side.
        pub twist: f32,
        pub drop: f32,
        pub arms: f32,
        /// Trunk forward.
        pub lean: f32,
        /// Heel rising behind, toes rising before the foot lands: in a long step.
        pub heel: f32,
        pub toes: f32,
        /// Width between the feet, 1 as they stand.
        pub width: f32,
        /// Share of a step the foot is in the air: 0.78 a walk, 1.1 and more a run.
        pub air: f32,
        /// How much one step differs from the next, 1 as people's do, 0 a drill.
        pub vary: f32,
        /// How much lower than standing the pose it goes on top of carries the hips already: legs bent like that need less of a dip.
        pub crouch: f32,
        /// How it carries itself: 1 bowed, shoulders and head hanging, -1 upright, chest out.
        pub droop: f32,
    }
}

impl Gait {
    pub const WALK: Self = Self {
        step: 0.60,
        lift: 0.05,
        low: 0.0,
        bounce: 0.004,
        sway: 0.010,
        twist: 6.0,
        drop: 1.8,
        arms: 19.0,
        lean: 3.0,
        heel: 56.0,
        toes: 25.0,
        width: 0.55,
        air: 0.8,
        vary: 1.0,
        crouch: 0.0,
        droop: 0.0,
    };
    /// Nowhere to be: long moments on both feet, the weight going well over each.
    pub const STROLL: Self = Self {
        step: 0.84,
        lift: 0.045,
        bounce: 0.003,
        sway: 0.014,
        twist: 5.0,
        drop: 1.8,
        arms: 12.0,
        lean: 1.5,
        heel: 50.0,
        toes: 22.0,
        width: 0.65,
        air: 0.7,
        ..Self::WALK
    };
    /// Late for something.
    pub const BRISK: Self = Self {
        step: 0.435,
        lift: 0.06,
        low: 0.004,
        bounce: 0.006,
        sway: 0.008,
        twist: 9.0,
        drop: 2.0,
        arms: 27.0,
        lean: 5.0,
        heel: 60.0,
        toes: 28.0,
        width: 0.48,
        air: 0.82,
        vary: 0.8,
        crouch: 0.0,
        droop: 0.0,
    };
    /// Slow, weighty, sure of itself.
    pub const SWAGGER: Self = Self {
        step: 0.64,
        lift: 0.055,
        low: 0.0,
        bounce: 0.008,
        sway: 0.017,
        twist: 8.0,
        drop: 3.0,
        arms: 20.0,
        lean: -1.0,
        heel: 56.0,
        toes: 26.0,
        width: 0.55,
        air: 0.74,
        vary: 1.0,
        crouch: 0.0,
        droop: 0.0,
    };
    pub const SNEAK: Self = Self {
        step: 0.72,
        lift: 0.13,
        low: 0.10,
        bounce: 0.01,
        sway: 0.022,
        twist: 6.0,
        drop: 2.0,
        arms: 8.0,
        lean: 16.0,
        heel: 34.0,
        toes: 2.0,
        width: 0.75,
        air: 0.7,
        vary: 1.0,
        crouch: 0.0,
        droop: 0.0,
    };
    /// Legs walk no faster than this: the slowest run.
    pub const JOG: Self = Self {
        step: 0.31,
        lift: 0.13,
        low: 0.04,
        bounce: 0.03,
        sway: 0.013,
        twist: 10.0,
        drop: 3.0,
        arms: 33.0,
        lean: 9.0,
        heel: 60.0,
        toes: 10.0,
        width: 0.4,
        air: 1.18,
        vary: 0.7,
        crouch: 0.0,
        droop: 0.0,
    };
    pub const RUN: Self = Self {
        step: 0.28,
        lift: 0.17,
        low: 0.045,
        bounce: 0.036,
        sway: 0.010,
        twist: 11.0,
        drop: 3.0,
        arms: 38.0,
        lean: 11.0,
        heel: 62.0,
        toes: 9.0,
        width: 0.35,
        air: 1.34,
        vary: 0.7,
        crouch: 0.0,
        droop: 0.0,
    };
    pub const HAPPY: Self = Self {
        step: 0.46,
        lift: 0.075,
        low: 0.0,
        bounce: 0.020,
        sway: 0.010,
        twist: 7.0,
        drop: 2.0,
        arms: 24.0,
        lean: 0.0,
        heel: 58.0,
        toes: 24.0,
        width: 0.55,
        air: 0.8,
        vary: 1.0,
        crouch: 0.0,
        droop: 0.0,
    };

    /// The everyday way to go at this speed, hip heights a second: 0.4 a stroll, 1.1 a walk, 1.8 brisk, from about 2.2 a run.
    pub fn at(speed: f32) -> Self {
        const WAYS: [(f32, Gait); 5] = [(0.45, Gait::STROLL), (1.1, Gait::WALK), (1.75, Gait::BRISK), (2.2, Gait::JOG), (3.0, Gait::RUN)];
        let i = WAYS.iter().rposition(|w| w.0 <= speed).unwrap_or(0).min(3);
        let (a, b) = (WAYS[i], WAYS[i + 1]);
        a.1.mix(b.1, smooth(span(speed, a.0, b.0)))
    }

    /// The ways to go, each at any speed: for [`Walker::way`], or one of them for [`walk`].
    ///
    /// Nothing to prove: loose arms, the weight well over each leg, no two steps alike.
    pub fn relaxed(speed: f32) -> Self {
        let g = Self::at(speed);
        Self { step: g.step * 1.07, sway: g.sway * 1.35, arms: g.arms * 1.1, lean: g.lean - 2.0, drop: g.drop * 1.15, droop: 0.25, vary: 1.5, ..g }
    }
    /// Glad about something: springs off each foot, arms high.
    pub fn bouncy(speed: f32) -> Self {
        let g = Self::at(speed);
        Self {
            step: g.step * 0.9,
            lift: g.lift * 1.5,
            bounce: g.bounce + 0.022,
            arms: g.arms * 1.5,
            twist: g.twist * 1.2,
            heel: g.heel * 1.12,
            lean: g.lean - 1.5,
            droop: -0.45,
            ..g
        }
    }
    /// Not to be heard: low, bent forward, high careful feet, arms held in.
    pub fn sneaky(speed: f32) -> Self {
        let g = Self::at(speed);
        Self { step: g.step * 1.12, ..Self::SNEAK.mix(g, smooth((speed - 1.2) / 1.6)) }
    }
    /// Chest out, chin up, long steps, shoulders that take room.
    pub fn proud(speed: f32) -> Self {
        let g = Self::at(speed);
        Self {
            step: g.step * 1.08,
            arms: g.arms * 1.25,
            twist: g.twist * 1.35,
            drop: g.drop * 1.2,
            lean: g.lean - 3.5,
            toes: g.toes * 1.15,
            droop: -1.0,
            vary: 0.6,
            ..g
        }
    }
    /// A long day: feet hardly lifted, head and arms hanging, swaying from one to the other.
    pub fn tired(speed: f32) -> Self {
        let g = Self::at(speed);
        Self {
            step: g.step * 1.15,
            lift: g.lift * 0.5,
            low: g.low + 0.02,
            sway: g.sway * 1.4,
            twist: g.twist * 0.55,
            arms: g.arms * 0.6,
            lean: g.lean + 4.0,
            heel: g.heel * 0.65,
            toes: g.toes * 0.35,
            droop: 1.0,
            vary: 1.7,
            ..g
        }
    }

    /// When after its landing the body is over the foot, in steps.
    ///
    /// Walking a little before half the step: a foot put down farther ahead than that makes the body sink to it and look as if it stole up
    /// on somebody.
    fn middle(&self) -> f32 {
        let runs = self.runs();
        0.47 * (1.0 - runs) + (1.0 - 0.5 * self.air).clamp(0.2, 0.5) * runs
    }

    /// 0 walking, 1 running: both feet are off the ground between two steps.
    fn runs(&self) -> f32 {
        smooth((self.air - 0.94) / 0.16)
    }
}

/// One foot going from one place to the next.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    /// 0 left, 1 right.
    pub foot: usize,
    /// When it leaves the ground and when it lands.
    pub up: f32,
    pub down: f32,
    pub from: Foot,
    pub to: Foot,
    /// Seconds from the landing before this one to this one.
    pub beat: f32,
    /// How far it lands from the foot that stands.
    pub long: f32,
    /// How far the body is ahead of it as it leaves.
    pub behind: f32,
    /// How fast the place where it lands is moving, and turning, as its walker changes its mind.
    pub moves: (Vec3, f32),
    /// Which one it is, for what differs from step to step.
    pub count: u32,
    /// When it was decided on: its heel does not rise before that.
    pub known: f32,
    /// One that is sent elsewhere in the air: as big as it still looks. Its heel and its lift change no faster than a leg does.
    pub(crate) sized: Option<(f32, f32)>,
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

/// What the body is doing as a whole, in its own axes: hip heights and degrees a second.
#[derive(Clone, Copy, Debug, Default)]
struct Drive {
    speed: Vec3,
    push: Vec3,
    turn: f32,
}

/// The footfalls around a moment, in their order, and where the feet are that have none.
struct Row {
    steps: [Option<Step>; 6],
    feet: [Foot; 2],
}

/// Values at moments, in order, one smooth line through them that never swings past any of them.
fn through(t: f32, keys: &[(f32, f32)]) -> f32 {
    let n = keys.len();
    if n == 0 {
        return 0.0;
    }
    if t <= keys[0].0 {
        return keys[0].1;
    }
    if t >= keys[n - 1].0 {
        return keys[n - 1].1;
    }
    let rise = |i: usize| (keys[i + 1].1 - keys[i].1) / (keys[i + 1].0 - keys[i].0).max(1e-4);
    let slope = |i: usize| {
        if i == 0 || i + 1 == n {
            return 0.0;
        }
        let (a, b) = (rise(i - 1), rise(i));
        if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
    };
    let i = keys.iter().rposition(|k| k.0 <= t).unwrap_or(0).min(n - 2);
    let d = (keys[i + 1].0 - keys[i].0).max(1e-4);
    let s = (t - keys[i].0) / d;
    let (s2, s3) = (s * s, s * s * s);
    keys[i].1 * (2.0 * s3 - 3.0 * s2 + 1.0) + slope(i) * (s3 - 2.0 * s2 + s) * d + keys[i + 1].1 * (3.0 * s2 - 2.0 * s3) + slope(i + 1) * (s3 - s2) * d
}

/// How the foot of one step is turned over its ball and its heel, along the time.
struct Rolls {
    /// The heel up as it leaves, and the toes up (or down, going backward) as it lands.
    heel: f32,
    toes: f32,
}
impl Step {
    /// How far it goes, and how much of that ahead, 1, or back, -1.
    fn reach(&self) -> (f32, f32) {
        let way = self.to.pos - self.from.pos;
        let far = way.length();
        let ahead = self.to.yaw.to_radians();
        let ahead = if far > 1e-4 { way.dot(Vec3::new(ahead.sin(), 0.0, ahead.cos())) / far } else { 0.0 };
        // (Turned on the spot it comes up as in a small step.)
        (far + (self.to.yaw - self.from.yaw).abs() * 0.002, ahead)
    }
    /// The same as it is seen.
    fn size(&self) -> (f32, f32) {
        self.sized.unwrap_or_else(|| self.reach())
    }
}
impl Rolls {
    fn of(s: &Step, g: &Gait, paw: f32) -> Self {
        let (far, ahead) = s.size();
        let size = clamp01(far / 0.75);
        let full = smooth(size);
        Self {
            heel: g.heel * (0.3 + 0.7 * full) * (0.75 + 0.25 * ahead.max(0.0)) * size.sqrt(),
            // A paw comes down flatter; going backward the toes are first.
            toes: g.toes * full * (1.0 - 0.3 * paw) * ahead.max(0.0) - 14.0 * (-ahead).max(0.0) * full,
        }
    }
}

/// How much the ankle rises as the foot turns over its ball or its heel.
fn risen(roll: f32, ctx: &Ctx) -> f32 {
    let (s, b) = (roll.to_radians().sin(), &ctx.body);
    if roll >= 0.0 { b.ball * s } else { -b.heel * s }
}

impl Row {
    fn all(&self) -> impl Iterator<Item = &Step> {
        self.steps.iter().flatten()
    }

    fn foot(&self, ctx: &Ctx, k: usize, t: f32, g: &Gait) -> Foot {
        let now = self.all().filter(|s| s.foot == k && s.up <= t).last().copied();
        let next = self.all().find(|s| s.foot == k && s.up > t).copied();
        let paw = ctx.paw();
        // Heel first, then it rolls down onto the ball.
        let load = |s: &Step| (0.25 * s.beat).min(0.17);
        // The heel leaves long before the toes.
        const PEEL: f32 = 0.62;
        let peel = |s: &Step, landed: f32| (s.up - PEEL * s.beat).max(landed).max(s.known);
        let mut keys = [(0.0f32, 0.0f32); 22];
        let mut n = 0;
        let mut key = |at: f32, v: f32| {
            keys[n] = (if n > 0 { at.max(keys[n - 1].0 + 1e-3) } else { at }, v);
            n += 1;
        };
        // Up behind, slowly and then quicker and quicker, from `from` to where it leaves; still a little farther in the air.
        let rises: [(f32, f32); 4] = [(0.35, 0.13), (0.63, 0.52), (0.82, 0.79), (1.0, 1.0)];
        let mut stands = f32::MIN;
        if let Some(s) = &now {
            let r = Rolls::of(s, g, paw);
            let x = |x: f32| s.up + (s.down - s.up) * x;
            let from = peel(s, f32::MIN);
            key(from, 0.0);
            rises.iter().for_each(|(at, up)| key(from + (s.up - from) * at, r.heel * up));
            key(x(0.11), r.heel * 1.17);
            key(x(0.24), r.heel * 1.12);
            key(x(0.37), r.heel * 0.88);
            key(x(0.50), r.heel * 0.54);
            key(x(0.62), r.heel * 0.20);
            key(x(0.75), -r.toes * 0.35);
            key(x(0.90), -r.toes * 1.03);
            key(s.down, -r.toes);
            key(s.down + 0.42 * load(s), -r.toes * 0.52);
            stands = s.down + load(s);
            key(stands, 0.0);
        }
        if let Some(s) = &next {
            let r = Rolls::of(s, g, paw);
            let from = peel(s, stands.max(s.up - 0.8 * s.beat));
            key(from, 0.0);
            rises.iter().for_each(|(at, up)| key(from + (s.up - from) * at, r.heel * up));
            key(s.up + 0.11 * (s.down - s.up), r.heel * 1.17);
        }
        let roll_at = |t: f32| through(t, &keys[..n]);
        let mut foot = now.map_or_else(|| next.map_or(self.feet[k], |s| s.from), |s| s.to);
        foot.roll = roll_at(t);
        let Some(s) = now.filter(|s| t < s.down) else { return foot };
        // In the air. Its ankle draws one line, from the heel's rise into the heel's landing.
        let long = s.down - s.up;
        let x = (t - s.up) / long;
        // (It is quickly on its way, and still on it as it lands, or it would hang far behind the body and far ahead of it.)
        let mut f = s.from.mix(
            s.to,
            Ease::InOut.at(x)
                + (0.26 + 0.04 * g.runs()) * (x * x * x - x * x)
                + (1.0 - g.runs()) * (1.3 * (x * (1.0 - x)).powi(2) + 0.2 * x * (1.0 - x).powi(3)),
        );
        f.roll = foot.roll;
        let far = s.size().0;
        let high = g.lift * (0.3 + 0.7 * clamp01(far / 0.9));
        let h = 0.016f32;
        let (r0, r1) = (risen(roll_at(s.up), ctx), risen(roll_at(s.down), ctx));
        let (v0, v1) = ((r0 - risen(roll_at(s.up - h), ctx)) / h * long, (risen(roll_at(s.down + h), ctx) - r1) / h * long);
        // From the one height to the other with the speed the ground gives at both ends, and the lift on top.
        let (x2, x3) = (x * x, x * x * x);
        let line = r0 * (2.0 * x3 - 3.0 * x2 + 1.0) + v0 * (x3 - 2.0 * x2 + x) * 0.9 + r1 * (3.0 * x2 - 2.0 * x3) + v1 * (x3 - x2) * 0.6;
        let bow = (PI * x.powf(0.85)).sin().max(0.0);
        let ankle = line + high * bow * bow;
        let clear = ankle - risen(f.roll, ctx);
        // Never lower than a hand's breadth of nothing above the ground.
        let least = (0.012 + 0.018 * g.runs()) * smooth(x / (0.07 + 0.13 * g.runs())) * smooth((1.0 - x) / (0.075 + 0.095 * g.runs()))
            // (A short one on a nearly straight leg comes down slowly, or its knee snaps.)
            * (1.0 - 0.55 * (1.0 - smooth(far / 0.4)) * (1.0 - smooth((1.0 - x) / 0.35)));
        f.pos.y += least + (clear - least) * smooth((clear - least + 0.02) / 0.04);
        // Broad feet go round the one that stands.
        if let Some(other) = self.all().filter(|o| o.foot != k && o.up <= s.up).last().map(|o| o.to).or(Some(self.feet[1 - k])) {
            let side = if k == 0 { -1.0 } else { 1.0 };
            let turn = Quat::from_rotation_y(f.yaw.to_radians());
            let from_it = turn.inverse() * (f.pos - other.pos);
            let near = 1.0 - smooth((from_it.z.abs() - 0.05) / 0.22);
            let want = (1.75 * ctx.body.foot_half - from_it.x * side).clamp(0.0, 0.07);
            f.pos += turn * Vec3::X * side * want * near * bow;
        }
        f
    }

    /// What the body does at `t`, on top of how it carries itself.
    fn body(&self, ctx: &Ctx, t: f32, g: &Gait, root: &Root, d: &Drive) -> (Pose, f32) {
        let mut all =
            [Step { foot: 0, up: 0.0, down: 0.0, from: self.feet[0], to: self.feet[0], beat: 0.5, long: 0.0, behind: 0.0, moves: (Vec3::ZERO, 0.0), count: 0, known: f32::MIN, sized: None }; 6];
        let mut n = 0;
        for s in self.all() {
            all[n] = *s;
            n += 1;
        }
        let all = &all[..n];
        let mut p = Pose::default();
        let (Some(first), Some(last)) = (all.first(), all.last()) else { return (p, 0.0) };
        // The step going on: from the landing before to its own.
        let i = all.iter().position(|s| t < s.down).unwrap_or(n - 1);
        let s = &all[i];
        let x = (t - s.down) / s.beat + 1.0;
        let over_yet = t >= last.down;
        // How much of a stride each is, by its length; after the last one all of it rings out.
        let size = |s: &Step| {
            let far = s.long.max((s.to.pos - s.from.pos).length() * 0.5);
            clamp01(far / 0.5).powf(0.8).max(clamp01((s.to.yaw - s.from.yaw).abs() / 140.0)) * (1.0 + g.vary * 0.13 * (crate::fx::hash(s.count, 5, 1) - 0.5))
        };
        let of = |k: usize| all.get(k).map_or(0.0, size);
        let (was, is, will) = (if i > 0 { of(i - 1) } else { is_first(first) * of(0) }, of(i), if i + 1 < n { of(i + 1) } else { of(i) });
        let share = x.clamp(0.0, 1.0);
        let mut k = if share < 0.5 { was + (is - was) * smooth(share + 0.5) } else { is + (will - is) * smooth(share - 0.5) };
        if over_yet {
            k *= (-(x - 1.0).powi(2) * 1.25).exp();
        }
        // The first one begins with the weight, before the foot.
        let begins = if i == 0 && first.count == 0 { smooth((x + 0.3) / 0.9) } else { 1.0 };
        k *= begins;

        // Whole numbers at each landing; + while the left foot swings.
        let sgn = if s.foot == 0 { 1.0 } else { -1.0 };
        let over = |lead: f32| ((x + lead) * PI).sin() * sgn;
        let reach = |lead: f32| -((x + lead) * PI).cos() * sgn;
        let runs = g.runs();

        // Up and down. Walking: over the standing foot as over a pole, and down where both legs reach, as deep as their length asks for
        // at a landing and as the other foot leaves. Running: highest between two steps, lowest over the foot.
        let drop_at = |k: usize| all.get(k).map_or(0.0, |s| needs_to_land(ctx, s, g));
        let (a, b) = if over_yet { (drop_at(n - 1), 0.0) } else { (if i > 0 { drop_at(i - 1) } else { is_first(first) * drop_at(0) }, drop_at(i)) };
        let deep = a + (b - a) * smooth(if over_yet { x - 1.0 } else { x });
        // (Lowest just after the landing, highest just after the middle.)
        let dip = 0.5 + 0.5 * ((x - 0.05) * TAU).cos();

        let ring = if over_yet { (-(x - 1.0).powi(2) * 1.6).exp() } else { begins };
        let flight = ((x - (1.5 - 0.5 * g.air.clamp(1.0, 1.4))) * TAU).cos();
        let springs = g.bounce * (0.5 - dip) * ring * k.min(1.0);
        // Who goes stands up into it: the legs are longer walking than waiting.
        let tall = EASE * (1.0 - runs) * k.min(1.0);
        let (walks, hops) = (tall - (deep * dip + MIDDLE * (1.0 - dip)) * ring * k.min(1.0) + springs, g.bounce * flight * k.min(1.0));
        p.hips.y = walks + (hops - walks) * runs - g.low * k.min(1.0);

        // Over the standing foot, as far as that is from under it.
        let stands = self.all().filter(|o| o.foot != s.foot && o.down <= t.max(s.up)).last().map_or(self.feet[1 - s.foot], |o| o.to);
        let aside = (root.rot().inverse() * (stands.pos - root.pos)).x;
        let aside = 0.085 * (aside / 0.085).tanh();
        let side_share = g.sway / 0.057;
        let to_it = if i == 0 && first.count == 0 && x < 0.5 { smooth((x + 0.45) / 0.95) } else { (x * PI).sin() };
        let ring_x = if over_yet { (-(x - 1.0).powi(2) * 1.25).exp() } else { 1.0 };
        // (After the last landing it goes on to that foot and comes back.)
        p.hips.x = side_share * aside * to_it * ring_x * if over_yet { 0.35 + 0.65 * ring_x * ring_x } else { 1.0 };
        // Quickest from foot to foot, slowest over one.
        p.hips.z = 0.006 * (x * TAU).sin() * k * clamp01(d.speed.length());

        let (twist, sink) = (g.twist * k, g.drop * k);
        // The turn runs up the spine: the pelvis goes with the leg, the shoulders against it, and what is between them comes between
        // them in time as well, one joint after the other. The same with the bend over the standing leg.
        let nod = |late: f32| ((x - late) * TAU).cos() * k;
        let shoulders = twist * 0.9;
        let yaw = [twist * reach(0.03), 0.42 * twist * reach(-0.42), 0.62 * shoulders * reach(-0.78), -shoulders * reach(-0.06)];
        let bend = [-sink * over(0.14), 0.1 * sink * over(-0.12), 0.55 * sink * over(-0.04), 0.86 * sink * over(-0.1)];
        let heavy = 1.0 + 2.5 * runs;
        let pitch = [
            g.lean * 0.35 * k - 0.5 * nod(0.1),
            g.lean * 0.6 * k + 0.1 * nod(0.16),
            g.lean * 0.85 * k + 0.5 * nod(0.2) * heavy,
            g.lean * k + 0.9 * nod(0.24) * heavy,
        ];
        // Bowed or upright, all along.
        let bow = g.droop * k;
        p.pelvis = j(pitch[0], yaw[0], bend[0]);
        p.spine = j(pitch[1] - pitch[0] + 2.5 * bow, yaw[1] - yaw[0], bend[1] - bend[0]);
        p.chest = j(pitch[2] - pitch[1] + 4.0 * bow, yaw[2] - yaw[1], bend[2] - bend[1]);
        p.upper_chest = j(pitch[3] - pitch[2] + 2.5 * bow, yaw[3] - yaw[2], bend[3] - bend[2]);
        // The head stays level by working against all that, a moment late, and gives a little at each landing.
        let rest = j(
            g.lean * 0.45 * k + 0.5 * nod(0.36) * heavy + if bow > 0.0 { 15.0 } else { 6.0 } * bow,
            0.17 * shoulders * -reach(-0.24),
            0.2 * sink * over(-0.26),
        );
        let late = j(g.lean * k + 0.9 * nod(0.30) * heavy, -shoulders * reach(-0.11), 0.86 * sink * over(-0.16));
        p = p.gaze(rest - late);

        // Arms hang from their shoulders: the elbow follows and opens and closes with the swing, then the hand, then the fingers. One
        // of them always does more than the other, and a little later.
        let pumps = runs * clamp01(g.arms / 25.0);
        let arm = |side: f32, more: f32, behind: f32| {
            let f = |late: f32| -side * reach(-late - behind);
            let a = g.arms * k * more;
            // Ahead it bends, behind it hangs nearly straight.
            let open = 0.5 + 0.5 * f(0.24);
            Arm {
                shrug: 1.6 * (over(0.02) * side).max(0.0) * k - 3.0 * bow,
                reach: 0.26 * a * f(0.03) + 5.0 * bow,
                fwd: a * f(0.09) + 0.07 * a + 5.0 * bow.max(0.0),
                side: 0.10 * a * (0.5 - 0.5 * f(0.09)) + 1.5 * k - 3.0 * bow,
                twist: 0.12 * a * f(0.14),
                elbow: a * (0.10 + 1.05 * open.powf(1.4)) * (1.0 - 0.6 * pumps) + pumps * 40.0 * k,
                forearm: 0.35 * a * f(0.22),
                wrist: 0.75 * a * f(0.62) * (1.0 - 0.7 * pumps),
                fingers: fingers(0.09 * k * f(0.45) * clamp01(g.arms / 10.0) + 0.25 * pumps * k),
                ..Arm::default()
            }
        };
        let own = 0.17 * g.vary;
        (p.arm_l, p.arm_r) = (arm(1.0, 1.0 + own, 0.0), arm(-1.0, 1.0 - own, 0.05 * g.vary));

        // The tail is the counterweight: its root goes against the hips, and that runs out to the tip, across and up and down.
        let stride = (x + if s.foot == 0 { 0.0 } else { 1.0 }) * 0.5;
        // (More than is seen of it: the PhysBone comes after, and the way ahead draws it straight. It hangs a little less than at rest.)
        p.tail = Tail::wave(0.0, 13.0 * k, 0.40 + stride, 0.7) + Tail::wave(9.0 * k, 0.0, x + 0.1, 0.75);
        p.tail.side = 20.0 * -over(-0.05) * k;
        p.tail.lift = 6.0 * nod(0.3) + 12.0 * k - 8.0 * bow;
        p.tail.curl = 8.0 * k;

        // Into where it speeds up and round a bend, against where it brakes; the chest and the head turn first.
        let g_here = 10.9;
        let tilt = |a: f32| (a / g_here).atan().to_degrees();
        let soft = |a: f32, most: f32| most * (a / most).tanh();
        let (pitch, lean) = (soft(tilt(d.push.z) * 0.5, 6.5), soft(tilt(d.push.x) * 0.75, 11.0));
        p.hips += Vec3::new(lean * 0.0026, 0.0, pitch * 0.0018);
        p.pelvis += j(pitch * 0.25, 0.0, lean * 0.35);
        let ahead = soft(d.turn * 0.085, 11.0);
        p = p.torso(j(pitch * 0.75, ahead, lean * 0.5));
        p = p.gaze(j(-pitch * 0.6, ahead * 0.7, -lean * 0.55));

        // The last foot is down: the trunk still goes on a little, the knees take it, and it comes back up.
        if over_yet && last.long + (last.to.pos - last.from.pos).length() > 0.05 {
            let give = wobble(t - last.down + 0.06, 1.05, 0.46) - 0.0;
            let begun = smooth((t - last.down + 0.06) / 0.12) * clamp01((last.to.pos - last.from.pos).length() / 0.35);
            p.hips.y -= 0.009 * give.max(0.0) * begun;
            p = p.torso(j(2.4 * give * begun, 0.0, 0.0));
            p = p.gaze(j(-1.4 * give * begun, 0.0, 0.0));
        }
        (p, k.clamp(0.0, 1.0))
    }

    /// All of it, the hips never higher than the farther leg reaches. `was`: how much lower that made them a moment ago, and how long ago.
    fn whole(&self, ctx: &Ctx, t: f32, g: &Gait, root: Root, mut pose: Pose, going: f32, was: Option<(&mut f32, f32)>) -> Walked {
        let feet = [0, 1].map(|k| self.foot(ctx, k, t, g));
        let b = &ctx.body;
        let own = root.rot().inverse();
        let p = &pose.pelvis;
        let turned = Quat::from_rotation_y(p.yaw.to_radians()) * Quat::from_rotation_x(p.pitch.to_radians()) * Quat::from_rotation_z(-p.lean.to_radians());
        let (hips, joint) = ctx.hips_and_joint();
        let mut over = [0.0f32; 2];
        let mut apart = 0.0f32;
        for (k, f) in feet.iter().enumerate() {
            let side = if k == 0 { -1.0 } else { 1.0 };
            let step = self.all().find(|s| s.foot == k && s.up < t && t < s.down);
            let x = step.map_or(0.0, |s| (t - s.up) / (s.down - s.up));
            // (A short one is not flung up behind, and its heel is soon down: the hips are ready for that.)
            let short = step.map_or(0.0, |s| 1.0 - smooth((s.to.pos - s.from.pos).length() / 0.4));
            let roll = f.roll * (1.0 - short * smooth(x / 0.2));
            let turn = Quat::from_rotation_x(roll.to_radians());
            let pivot = Vec3::Z * if roll >= 0.0 { b.ball } else { -b.heel };
            let ankle = own * (f.pos - root.pos) + Quat::from_rotation_y((f.yaw - root.yaw).to_radians()) * (pivot + turn * (Vec3::Y * b.ankle - pivot));
            let hip = pose.hips + hips + turned * ((joint - hips) * Vec3::new(side, 1.0, 1.0)) - Vec3::Y * (EASE + g.crouch);
            let flat = (ankle - hip) * Vec3::new(1.0, 0.0, 1.0);
            let high = ankle.y + ((0.996 * (b.thigh + b.shin)).powi(2) - flat.length_squared()).max(0.04).sqrt();
            apart = apart.max(flat.length());
            // (In the air it may hang back; about to land it may not.)
            let air = smooth(x / 0.2) * (1.0 - smooth((x - 0.68) / 0.32)) * (1.0 - short);
            over[k] = hip.y - high - 0.08 * air;
        }
        // (Softly: neither leg takes over from the other at once, nor from none.)
        const SOFT: f32 = 0.006;
        let mut down = SOFT * (1.0 + over.iter().map(|o| (o / SOFT).min(40.0).exp()).sum::<f32>()).ln();
        if let Some((was, dt)) = was {
            *was += (down - *was) * (1.0 - (-dt * 30.0).exp());
            down = *was;
        }
        // (Standing on straight legs is no fault. A step that is turned round is none at all for a moment, but the feet are far.)
        pose.hips.y -= down.min(0.16) * smooth(going * 4.0).max(smooth((apart - 0.15) / 0.2));
        Walked { root, feet, pose, going }
    }
}

/// How much lower than it was made whoever stands at ease carries the hips: a walk takes that back.
const EASE: f32 = 0.022;
/// How much lower than as tall as it is it goes over the standing foot: the knee gives a little there.
const MIDDLE: f32 = 0.008;

/// How high the hip joint may be for a leg to reach an ankle that is `far` from under it and `up` from the ground.
fn reaches(ctx: &Ctx, far: f32, up: f32) -> f32 {
    let leg = 0.992 * (ctx.body.thigh + ctx.body.shin);
    up + (leg * leg - far * far).max(0.04).sqrt()
}

/// How far down the hips must be for a leg to reach where it lands, on its heel.
fn needs_to_land(ctx: &Ctx, s: &Step, g: &Gait) -> f32 {
    let b = &ctx.body;
    let (sin, cos) = Rolls::of(s, g, ctx.paw()).toes.max(0.0).to_radians().sin_cos();
    // Where the body is over the foot, foot and hip joint stand as they were made: that far is the ankle from under the joint there.
    let rest = ctx.feet(&Root::default(), 1.0, 0.0)[0].pos.z - ctx.hips_and_joint().1.z;
    let ahead = (g.middle() * s.long + rest - (b.ankle * sin - b.heel * (1.0 - cos)) - 0.9 * b.hip_half * g.twist.to_radians().sin()).max(0.0);
    (ctx.hip_joint() - g.low - g.crouch - reaches(ctx, ahead, b.ankle * cos + b.heel * sin)).clamp(0.0, 0.07)
}

/// And for one that is about to leave, on the ball of it.
fn needs_to_leave(ctx: &Ctx, s: &Step, g: &Gait) -> f32 {
    let b = &ctx.body;
    let (sin, cos) = Rolls::of(s, g, ctx.paw()).heel.to_radians().sin_cos();
    let behind = (s.behind + ctx.hips_and_joint().1.z - (b.ankle * sin + b.ball * (1.0 - cos)) - 0.8 * b.hip_half * (g.twist.to_radians().sin())).max(0.0);
    (ctx.hip_joint() - g.low - g.crouch - reaches(ctx, behind, b.ankle * cos + b.ball * sin)).clamp(0.0, 0.08)
}

/// 1 where a walk was going on before the first step that is known.
fn is_first(s: &Step) -> f32 {
    f32::from(u8::from(s.count > 0))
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

/// How far along its way, 0 to 1, a [`walk`] is that keeps its stride to the end: it brakes over the leg of the last step but one, while the
/// last foot comes up beside it. A way of `steps - 0.8` strides' length makes all of them as long as a stride. Begin it before the character is
/// seen and it comes in walking.
pub fn along(t: f32, start: f32, steps: u32, gait: &Gait) -> f32 {
    travel(t, start, start + (steps as f32 - 0.1) * gait.step, 0.5 * gait.step, 0.9 * gait.step)
}

/// A way that bends: from one place towards `via` and round into another, evenly along its length by `k` from 0 to 1. Where it is there, and
/// the yaw of somebody who looks where they go. (Who turns while the feet still go another way ends in a side step.)
pub fn bend(from: Vec3, via: Vec3, to: Vec3, k: f32) -> (Vec3, f32) {
    const PARTS: usize = 24;
    let at = |x: f32| from.lerp(via, x).lerp(via.lerp(to, x), x);
    let mut long = [0.0f32; PARTS + 1];
    let mut was = from;
    for i in 1..=PARTS {
        let is = at(i as f32 / PARTS as f32);
        long[i] = long[i - 1] + (is - was).length();
        was = is;
    }
    let far = clamp01(k) * long[PARTS];
    let i = (1..PARTS).find(|i| long[*i] >= far).unwrap_or(PARTS);
    let x = (i as f32 - 1.0 + clamp01((far - long[i - 1]) / (long[i] - long[i - 1]).max(1e-5))) / PARTS as f32;
    let way = (via - from).lerp(to - via, x);
    (at(x), way.x.atan2(way.z).to_degrees())
}

/// When step `i` (from 0) of a [`walk`] lands. All but the first and the last two come a little early or late.
pub fn lands(start: f32, steps: u32, gait: &Gait, i: u32) -> f32 {
    let off = if i == 0 || i + 2 >= steps { 0.0 } else { 0.07 * gait.vary * (crate::fx::hash(i, steps, 9) - 0.5) };
    start + (i as f32 + 1.0 + off) * gait.step
}

/// Walks along `path` (where the character is at a time; still before `start` and after `walk_end`), feet locked where they land. `left` says which foot goes first; the last two
/// steps land on `close`, the feet it goes on standing with (see `Ctx::feet`, `Foot::moved`). The weight goes over a moment before `start`.
pub fn walk(ctx: &Ctx, t: f32, start: f32, steps: u32, left: bool, gait: &Gait, close: [Foot; 2], path: impl Fn(f32) -> Root) -> Walked {
    let g = gait;
    let strike = |i: u32| lands(start, steps, g, i);
    let foot_of = |i: u32| if (i % 2 == 0) == left { 0 } else { 1 };
    let begin = path(start);
    let feet = [0, 1].map(|k| ctx.feet(&begin, 1.0, 7.0)[k]);
    // Where step i comes down: under where the body will pass in the middle of standing on it.
    let place = |i: u32| {
        let k = foot_of(i);
        if i + 2 >= steps {
            return close[k];
        }
        let mut f = ctx.feet(&path(strike(i) + g.step * g.middle()), g.width, 7.0)[k];
        let own = |n: u32| (crate::fx::hash(i, n, steps) - 0.5) * g.vary;
        f = f.moved(0.022 * own(1), 0.012 * own(2), 3.0 * own(3));
        f
    };
    let was = |i: u32| if i >= 2 { place(i - 2) } else { feet[foot_of(i)] };
    let mut row = Row { steps: [None; 6], feet };
    if steps > 0 {
        let now = ((t - start) / g.step).floor().clamp(0.0, steps as f32 - 1.0) as u32;
        let from = now.saturating_sub(2);
        for (slot, i) in (from..steps.min(from + 6)).enumerate() {
            let (down, to) = (strike(i), place(i));
            let other = if i >= 1 { place(i - 1) } else { feet[1 - foot_of(i)] };
            let beat = if i == 0 { g.step } else { down - strike(i - 1) };
            let mut s = Step {
                foot: foot_of(i),
                up: down - g.step * g.air,
                down,
                from: was(i),
                to,
                beat,
                long: apart(&other, &to),
                behind: 0.0,
                moves: (Vec3::ZERO, 0.0),
                count: i,
                known: f32::MIN,
                sized: None,
            };
            leaves(ctx, &mut s, g, if i > 0 { strike(i - 1) } else { f32::MIN }, |t| path(t).pos);
            row.steps[slot] = Some(s);
        }
    }
    let root = path(t);
    let h = 0.13;
    let (a, b) = (path(t - h), path(t + h));
    let own = root.rot().inverse();
    let drive = Drive { speed: own * (b.pos - a.pos) / (2.0 * h), push: own * (b.pos + a.pos - root.pos * 2.0) / (h * h), turn: (b.yaw - a.yaw) / (2.0 * h) };
    let (pose, going) = row.body(ctx, t, g, &root, &drive);
    row.whole(ctx, t, g, root, pose, going, None)
}

/// A foot leaves when the leg has come to its end, though that is before its time; not before the other one has landed, unless the body is so
/// far ahead that the leg would have to be torn off it.
fn leaves(ctx: &Ctx, s: &mut Step, g: &Gait, other_down: f32, body: impl Fn(f32) -> Vec3) {
    for _ in 0..26 {
        s.behind = flat(body(s.up) - s.from.pos);
        let lacks = needs_to_leave(ctx, s, g);
        let first = other_down + if lacks < 0.025 { 0.04 } else { -0.3 } * s.beat;
        if s.up - 0.012 < first || lacks < 0.004 {
            break;
        }
        s.up -= 0.012;
    }
}

fn flat(v: Vec3) -> f32 {
    v.x.hypot(v.z)
}

/// How far ahead of the other one a foot is, the way it points.
fn apart(other: &Foot, f: &Foot) -> f32 {
    let yaw = f.yaw.to_radians();
    (f.pos - other.pos).dot(Vec3::new(yaw.sin(), 0.0, yaw.cos())).abs()
}

/// Where a [`Walker`] is to go.
#[derive(Clone, Copy, Debug)]
pub struct Goal {
    pub at: Vec3,
    /// How it stands there, degrees; none: as it comes.
    pub yaw: Option<f32>,
    /// At most, hip heights a second: 0.5 a stroll, 1.1 a walk, 3 a run.
    pub speed: f32,
    /// Keeps looking that way all along: steps aside and backward.
    pub keeps_facing: bool,
}
impl Goal {
    pub fn to(at: Vec3) -> Self {
        Self { at, yaw: None, speed: 1.1, keeps_facing: false }
    }
    pub fn stand(root: &Root) -> Self {
        Self { yaw: Some(root.yaw), ..Self::to(root.pos) }
    }
    pub fn facing(self, yaw: f32) -> Self {
        Self { yaw: Some(yaw), ..self }
    }
    pub fn speed(self, speed: f32) -> Self {
        Self { speed, ..self }
    }
    pub fn keeping(self, yaw: f32) -> Self {
        Self { yaw: Some(yaw), keeps_facing: true, ..self }
    }
}

/// Where the body is and how it moves.
#[derive(Clone, Copy, Debug, Default)]
struct Body {
    pos: Vec3,
    speed: Vec3,
    push: Vec3,
    yaw: f32,
    turn: f32,
    /// 0 it stands, 1 it has set off.
    off: f32,
}

/// Goes on foot where it is told, from moment to moment.
///
/// ```ignore
/// let mut w = Walker::new(&ctx, Root::default());
/// // every frame:
/// let walked = w.go(&ctx, dt, &Goal::to(target).facing(0.0));
/// frame.root = walked.root;
/// frame.feet = walked.feet;
/// frame.pose = carried + walked.pose;
/// ```
#[derive(Clone, Debug)]
pub struct Walker {
    time: f32,
    body: Body,
    steps: [Option<Step>; 6],
    /// Where both feet are when they stand.
    feet: [Foot; 2],
    count: u32,
    gait: Gait,
    /// The way it goes at a speed: [`Gait::at`] unless told otherwise.
    pub way: fn(f32) -> Gait,
    /// How wide it stands and how far its toes are out, [`Ctx::feet`].
    pub stands: (f32, f32),
    /// It was pushed and has not caught itself.
    reels: f32,
    /// What was left over when its plan changed, and how long ago: that fades.
    left: Pose,
    /// And how fast it was going, a second.
    going_on: Pose,
    since: f32,
    /// What it leans into, stage space: that swings round no faster than a trunk does.
    leans: Spring<Vec3>,
    /// How much its legs lower the hips.
    lowered: f32,
    /// The foot to set off with, where the other one cannot: they are crossed.
    pub(crate) rather: Option<usize>,
    /// The foot to put down anew where it stands, though nothing is wrong with its place.
    pub(crate) again: Option<usize>,
}

/// How far the body may be from over its feet and still come back without a step: ahead, behind, aside.
const HOLDS: [f32; 3] = [0.085, 0.055, 0.065];

impl Walker {
    pub fn new(ctx: &Ctx, at: Root) -> Self {
        Self::on(at, ctx.feet(&at, 1.0, 8.0))
    }
    /// Standing with its feet there already.
    pub fn on(at: Root, feet: [Foot; 2]) -> Self {
        Self {
            time: 0.0,
            body: Body { pos: at.pos, yaw: at.yaw, ..Body::default() },
            steps: [None; 6],
            feet,
            count: 0,
            gait: Gait::WALK,
            way: Gait::at,
            stands: (1.0, 8.0),
            reels: 0.0,
            left: Pose::default(),
            going_on: Pose::default(),
            since: 1.0,
            leans: Spring::default(),
            lowered: 0.0,
            rather: None,
            again: None,
        }
    }

    pub fn root(&self) -> Root {
        Root::at(self.body.pos, self.body.yaw)
    }
    /// Hip heights a second, in stage space.
    pub fn speed(&self) -> Vec3 {
        self.body.speed
    }
    /// Both feet on the ground, none about to leave it, and no speed left.
    pub fn stands_still(&self) -> bool {
        self.steps.iter().flatten().all(|s| s.down + 0.35 < self.time) && self.body.speed.length() < 0.03
    }

    /// No step going on, about to, or ringing out: the pose it adds is none.
    pub(crate) fn is_idle(&self) -> bool {
        self.steps.iter().all(Option::is_none)
    }
    /// The step a foot is in the air on: which one, where it will land, and how much of it is done.
    pub(crate) fn on_its_way(&self, k: usize) -> Option<(u32, Foot, f32)> {
        let s = self.steps.iter().flatten().find(|s| s.foot == k && s.up <= self.time && self.time < s.down)?;
        Some((s.count, s.to, (self.time - s.up) / (s.down - s.up).max(1e-3)))
    }

    /// Pushed or pulled: so much speed at once, stage space, hip heights a second. 0.2 it sways, 0.5 takes a step, 1.2 two or three.
    pub fn knock(&mut self, speed: Vec3) {
        self.pushed(speed, 1.0);
    }
    /// A share of that: over some frames it is a push and no blow.
    pub(crate) fn pushed(&mut self, speed: Vec3, share: f32) {
        let v = Vec3::new(speed.x, 0.0, speed.z);
        self.body.speed += v * share;
        self.reels = self.reels.max(clamp01(v.length() / 0.35));
    }
    /// Carried along with what it stands on.
    pub fn shift(&mut self, by: Vec3) {
        self.body.pos += by;
        self.feet.iter_mut().for_each(|f| f.pos += by);
        for s in self.steps.iter_mut().flatten() {
            s.from.pos += by;
            s.to.pos += by;
        }
    }

    /// Where a foot is, or is on its way to.
    fn placed(&self, k: usize) -> Foot {
        self.steps.iter().flatten().filter(|s| s.foot == k).last().map_or(self.feet[k], |s| s.to)
    }
    fn stood(&self, root: &Root, ctx: &Ctx) -> Vec3 {
        // Where the body is at rest over these feet.
        let own = ctx.feet(root, self.stands.0, self.stands.1);
        root.pos + ((self.placed(0).pos - own[0].pos) + (self.placed(1).pos - own[1].pos)) * 0.5 * Vec3::new(1.0, 0.0, 1.0)
    }

    /// A moment further on the way to the goal.
    fn moved(b: &Body, goal: &Goal, reels: f32, dt: f32) -> Body {
        let mut b = *b;
        let to = (goal.at - b.pos) * Vec3::new(1.0, 0.0, 1.0);
        let far = to.length();
        let dir = to.normalize_or(Vec3::ZERO);
        let wrap = |a: f32| a - 360.0 * (a / 360.0).round();
        // Near enough it goes there as it stands; farther it turns that way first.
        let turns = if goal.keeps_facing { 0.0 } else { smooth((far - 0.45) / 0.35) };
        let way = dir.x.atan2(dir.z).to_degrees();
        let end = goal.yaw.unwrap_or(b.yaw);
        let want = if turns > 0.5 { way } else { end };
        let off = wrap(want - b.yaw);
        // As fast as feet can follow, one after the other.
        let rate = 145.0;
        let turn = (off * 3.6).clamp(-rate, rate);
        b.turn += (turn - b.turn) * (1.0 - (-dt * 7.0).exp());
        b.yaw += b.turn * dt;
        let brake = 1.3 + 0.5 * goal.speed;
        // Aside and backward nobody goes as fast as ahead.
        let (sin, cos) = (way - b.yaw).to_radians().sin_cos();
        let able = if goal.keeps_facing { 0.55 + 0.25 * (-cos).max(0.0) + 3.0 * (cos - 0.7).max(0.0) / 0.3 - 0.05 * sin.abs() } else { f32::MAX };
        let mut v = goal.speed.min(able).min((2.0 * brake * 0.62 * far).sqrt()).min(far * 3.0);
        // Pushed hard it first comes to a stop where the push takes it, on a foot put out there, and only then goes back.
        v *= 1.0 - smooth((reels - 0.35) / 0.25);
        if turns > 0.0 {
            // Not until it looks about there.
            let open = 1.0 - smooth((wrap(way - b.yaw).abs() - 25.0) / 65.0);
            v *= 1.0 + (open - 1.0) * turns;
        }
        let heading = Vec3::new(b.yaw.to_radians().sin(), 0.0, b.yaw.to_radians().cos());
        let along = dir.lerp(heading, turns * smooth((far - 0.7) / 0.6));
        // The first two steps bring it to its speed.
        // The weight goes first, slowly, while the foot is still on its way up.
        b.off = (b.off + dt / 0.4).min(1.0);
        let set_off = 0.25 + 0.75 * smooth(b.off.max(reels * 2.0).min(1.0));
        let most = set_off * (1.1 + 0.85 * goal.speed) * (1.0 - 0.35 * reels) + 2.2 * reels;
        let push = ((along * v - b.speed) * 6.0).clamp_length_max(most);
        b.push += (push - b.push) * (1.0 - (-dt * 14.0).exp());
        b.speed += b.push * dt;
        b.pos += b.speed * dt;
        b
    }

    /// Where it will be in `after` seconds.
    fn foreseen(&self, goal: &Goal, after: f32) -> Body {
        let n = (after / 0.05).ceil().clamp(1.0, 40.0);
        (0..n as u32).fold(self.body, |b, _| Self::moved(&b, goal, self.reels, after / n))
    }

    /// How wrong a foot is for a body there: over 1 it wants another place.
    fn wrong(&self, ctx: &Ctx, k: usize, b: &Body) -> f32 {
        let want = ctx.feet(&Root::at(b.pos, b.yaw), self.stands.0, self.stands.1)[k];
        let is = self.placed(k);
        ((want.pos - is.pos) * Vec3::new(1.0, 0.0, 1.0)).length() / 0.055 + (want.yaw - is.yaw).abs() / 17.0
    }

    /// Where foot `k` comes down for a body there, `other` being the one it then has on the ground: no farther than a leg goes, nor turned.
    fn lands_at(&self, ctx: &Ctx, k: usize, b: &Body, g: &Gait, beat: f32, other: &Foot, first: bool) -> Foot {
        let v = clamp01(b.speed.length() / 0.5);
        let (wide, out) = (self.stands.0 + (g.width - self.stands.0) * v, self.stands.1 + (7.0 - self.stands.1) * v);
        let out_of = |k: usize| if k == 0 { -out } else { out };
        // The place where the body is at ease over the other foot.
        let stood = other.yaw - out_of(1 - k);
        let most = if (b.yaw > stood) == (k == 1) { 72.0 } else { 40.0 };
        let yaw = stood + (b.yaw - stood).clamp(-most, most);
        let turned = Root::at(Vec3::ZERO, yaw);
        let under = other.pos - ctx.feet(&turned, wide, out)[1 - k].pos;
        let by = turned.rot().inverse() * (b.pos - under);
        let far = (b.speed.length() * beat * 1.04 + 0.1).min(if first { 0.52 } else { 0.70 + 0.9 * g.runs() });
        let by = Vec3::new(by.x.clamp(-0.34, 0.34), 0.0, by.z).clamp_length_max(far);
        ctx.feet(&Root::at((under + turned.rot() * by) * Vec3::new(1.0, 0.0, 1.0), yaw), wide, out)[k]
    }

    /// Goes on by `dt` seconds towards the goal, which may be another one each time.
    pub fn go(&mut self, ctx: &Ctx, dt: f32, goal: &Goal) -> Walked {
        let dt = dt.clamp(0.0, 0.1);
        self.time += dt;
        let t = self.time;
        self.reels *= (-dt * 1.7).exp();
        // Steps long done are where its feet are.
        for k in 0..self.steps.len() {
            if let Some(s) = self.steps[k].filter(|s| s.down + 1.3 < t) {
                self.feet[s.foot] = s.to;
                self.steps[k] = None;
            }
        }
        let mut kept = self.steps.into_iter().flatten();
        self.steps = std::array::from_fn(|_| kept.next());
        if self.steps[0].is_none() {
            self.count = 0;
            // Standing after turning all the way round: the same way said the short way, so that whatever mixes with it does not spin.
            let round = 360.0 * (self.body.yaw / 360.0).round();
            self.body.yaw -= round;
            self.feet.iter_mut().for_each(|f| f.yaw -= round);
        }

        // The body: over its feet while they stand, else on its way.
        let last = self.steps.iter().flatten().last().copied();
        let root = self.root();
        let rest = self.stood(&root, ctx);
        let own = root.rot().inverse();
        let steps_on = last.is_some_and(|s| s.down > t - 0.02);
        let caught = own * (self.body.pos + self.body.speed * 0.3 - rest);
        let falls = (if caught.z > 0.0 { caught.z / HOLDS[0] } else { -caught.z / HOLDS[1] }).max(caught.x.abs() / HOLDS[2]);
        let calls = self.wrong(ctx, 0, &self.foreseen(goal, 0.45)).max(self.wrong(ctx, 1, &self.foreseen(goal, 0.45)));
        if steps_on || falls > 1.0 || calls > 1.0 {
            self.body = Self::moved(&self.body, goal, self.reels, dt);
        } else {
            let b = &mut self.body;
            let push = (rest - b.pos) * 46.0 - b.speed * 9.5;
            b.push += (push - b.push) * (1.0 - (-dt * 25.0).exp());
            b.speed += b.push * dt;
            b.pos += b.speed * dt;
            b.turn *= (-dt * 9.0).exp();
            b.off = 0.0;
        }
        let before = self.count;
        let was = Row { steps: self.steps, feet: self.feet };
        self.plan(ctx, goal, falls, steps_on, dt);

        // The way it goes changes no faster than legs do.
        let going = self.body.speed.length().max(0.45 * f32::from(u8::from(goal.speed < 0.6)));
        let want = (self.way)(going);
        self.gait = self.gait.mix(want, 1.0 - (-dt * 5.0).exp());
        let root = self.root();
        let row = Row { steps: self.steps, feet: self.feet };
        let own = root.rot().inverse();
        self.leans.toward(self.body.push, 17.0, 0.9, dt);
        let drive = Drive { speed: own * self.body.speed, push: own * self.leans.x, turn: self.body.turn };
        let (mut pose, going) = row.body(ctx, t, &self.gait, &root, &drive);
        // Another step after the last one: the body goes over into it from where it is.
        const FADES: f32 = 0.34;
        let rest = |w: &Self, since: f32| (w.left + w.going_on * since) * (1.0 - Ease::InOut.at(since / FADES));
        self.since += dt;
        if self.count != before && dt > 0.0 {
            // (Where it was and how fast: neither jumps.)
            let at = |row: &Row, t: f32| row.body(ctx, t, &self.gait, &root, &drive).0;
            let (old, ago) = (at(&was, t) - pose, at(&was, t - dt) - at(&row, t - dt));
            let (left, left_ago) = (rest(self, self.since), rest(self, self.since - dt));
            self.going_on = (old - ago + left - left_ago) * (1.0 / dt);
            self.left = left + old;
            self.since = 0.0;
        }
        pose += rest(self, self.since);
        // Now and then it looks about while it goes; not when it runs.
        let about = noise(t, 97.0, 41, 3);
        pose = pose.gaze(j(0.0, 13.0 * about * about * about.signum(), 0.0) * (going * (1.0 - smooth((self.body.speed.length() - 1.4) / 0.8))));
        row.whole(ctx, t, &self.gait, root, pose, going, Some((&mut self.lowered, dt)))
    }

    /// Lets the feet follow: corrects where the ones in the air land and says which goes next.
    fn plan(&mut self, ctx: &Ctx, goal: &Goal, falls: f32, steps_on: bool, dt: f32) {
        let t = self.time;
        for i in 0..self.steps.len() {
            let Some(s) = self.steps[i].filter(|s| s.down > t) else { continue };
            let b = self.foreseen(goal, s.down + s.beat * self.gait.middle() - t);
            let g = (self.way)(b.speed.length());
            // Later the less: what is about to land lands.
            let x = clamp01((t - s.up) / (s.down - s.up).max(1e-3));
            let ease = 1.0 - smooth((x - 0.45) / 0.4);
            let other = self.steps[..i].iter().flatten().filter(|o| o.foot != s.foot).last().map_or(self.feet[1 - s.foot], |o| o.to);
            let want = self.lands_at(ctx, s.foot, &b, &g, s.beat, &other, s.count == 0);
            // Faster than foreseen it steps faster too, this one and those after it: or the leg behind would be left behind.
            let quicker = (s.beat - 1.05 * g.step).clamp(0.0, 0.6 * dt).min((s.down - t - 0.08).max(0.0));
            if quicker > 0.0 {
                for (j, s) in self.steps.iter_mut().enumerate().skip(i) {
                    if let Some(s) = s {
                        s.down -= quicker;
                        s.up = if s.up > t { (s.up - quicker).max(t) } else { s.up };
                        s.beat -= if j == i { quicker } else { 0.0 };
                    }
                }
            }
            let Some(s) = self.steps[i] else { continue };
            let was = s.size();
            // One that still stands leaves sooner when the body has got faster than it was foreseen.
            let mut s = s;
            if s.up > t + 0.03 {
                let landed = self.steps[..i].iter().flatten().last().map_or(f32::MIN, |o| o.down);
                let up = s.up;
                leaves(ctx, &mut s, &g, landed.max(t), |at| self.foreseen(goal, (at - t).max(0.01)).pos);
                s.up = s.up.max(up - 0.015).max(t + 0.01);
            }
            // (A leg has weight: neither its place nor its speed jumps.)
            const QUICK: f32 = 20.0;
            let (mut at, mut yaw) = (Spring { x: s.to.pos, v: s.moves.0 }, Spring { x: s.to.yaw, v: s.moves.1 });
            at.toward(s.to.pos.lerp(want.pos, ease), QUICK, 1.0, dt);
            yaw.toward(s.to.yaw + (want.yaw - s.to.yaw) * ease, QUICK, 1.0, dt);
            (s.to.pos, s.to.yaw, s.moves) = (at.x, yaw.x, (at.v, yaw.v));
            s.long = apart(&other, &s.to);
            if s.up <= t {
                let (is, will) = (was, s.reach());
                let k = 1.0 - (-dt * 9.0).exp();
                s.sized = Some((is.0 + (will.0 - is.0) * k, is.1 + (will.1 - is.1) * k));
            }
            self.steps[i] = Some(s);
            // The one after it starts from there.
            let to = self.steps[i].map(|s| s.to);
            if let (Some(to), Some(n)) = (to, self.steps[i + 1..].iter_mut().flatten().find(|n| n.foot == s.foot)) {
                n.from = to;
            }
        }
        for _ in 0..3 {
            let last = self.steps.iter().flatten().last().copied();
            let g = {
                let ahead = last.map_or(0.2, |l| (l.down - t).max(0.0) + 0.2);
                let v = self.foreseen(goal, ahead).speed.length().max(self.body.speed.length() * 0.6 * self.reels);
                // On the spot it is the turn that wants its steps.
                (self.way)(v.max(self.body.turn.abs() * 0.0085))
            };
            let hurry = 1.0 - 0.38 * smooth(self.reels * 1.4 - 0.2);
            let beat = g.step * hurry;
            let live = last.filter(|l| l.down + 0.12 > t);
            // The next landing, and whether it is time to know about it.
            let down = match &live {
                Some(l) => (l.down + beat).max(t + beat * g.air + 0.02),
                None if falls > 1.0 => t + 0.03 + beat * g.air.min(0.9),
                // (The heel comes up well before the foot does.)
                None => t + (0.46 * beat).min(0.3) + beat * g.air,
            };
            let up = down - beat * g.air;
            if live.is_some() && up - 0.66 * beat > t + 0.02 {
                return;
            }
            let b = self.foreseen(goal, (down + g.middle() * beat - t).max(0.05));
            let errs = [0, 1].map(|k| self.wrong(ctx, k, &b));
            let foot = match &live {
                Some(l) => 1 - l.foot,
                None if self.again.is_some() && falls <= 1.0 && errs[0].max(errs[1]) < 1.0 => self.again.unwrap_or(0),
                None if self.rather.is_some_and(|k| falls > 1.0 || errs[k].max(errs[1 - k]) >= 1.0) => self.rather.unwrap_or(0),
                None => {
                    // Pushed or going aside, the foot on that side; else the one that is more wrong, a turn's own side first.
                    let own = self.root().rot().inverse() * if falls > 1.0 { self.body.speed } else { b.pos - self.body.pos };
                    if own.x.abs() > (0.8 * own.z.abs()).max(0.05) { usize::from(own.x > 0.0) } else { usize::from(errs[1] + b.turn * 0.004 > errs[0]) }
                }
            };
            let need = if steps_on { 0.55 } else { 1.0 };
            if errs[foot] < need && !(live.is_none() && (falls > 1.0 || self.rather.is_some() || self.again.is_some())) {
                // (The other one may still be behind.)
                if live.is_none() || errs[1 - foot] < 1.0 {
                    return;
                }
            }
            let to = self.lands_at(ctx, foot, &b, &g, beat, &self.placed(1 - foot), self.count == 0);
            let mut step =
                Step { foot, up, down, from: self.placed(foot), to, beat, long: apart(&self.placed(1 - foot), &to), behind: 0.0, moves: (Vec3::ZERO, 0.0), count: self.count, known: t, sized: None };
            leaves(ctx, &mut step, &g, live.map_or(f32::MIN, |l| l.down).max(t - 0.05 * beat + 0.02), |at| self.foreseen(goal, (at - t).max(0.01)).pos);
            let Some(slot) = self.steps.iter().position(Option::is_none) else { return };
            self.steps[slot] = Some(step);
            (self.rather, self.again) = (None, None);
            self.count += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_through_its_keys_never_passes_them() {
        let keys = [(0.0, 0.0), (0.2, 0.0), (0.5, 40.0), (0.6, 42.0), (1.0, -9.0), (1.2, 0.0)];
        for i in 0..=240 {
            let v = through(i as f32 * 0.005, &keys);
            assert!((-9.0..=42.0).contains(&v), "{v}");
        }
        assert_eq!((through(-1.0, &keys), through(0.5, &keys), through(2.0, &keys)), (0.0, 40.0, 0.0));
    }

    #[test]
    fn the_way_it_goes_follows_the_speed() {
        assert!(Gait::at(0.2).step > Gait::at(1.1).step && Gait::at(1.1).step > Gait::at(2.0).step);
        assert!(Gait::at(1.4).air < 1.0 && Gait::at(3.2).air > 1.1);
    }
}
