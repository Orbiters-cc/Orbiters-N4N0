//! Effects, all pure functions of time: give the moment, get the picture. Lengths in hip heights, stage space.
use crate::rig::Part;
use glam::{Vec3, Vec4};

/// Where an effect hangs.
#[derive(Clone, Copy, Debug)]
pub enum Anchor {
    At(Vec3),
    /// A part of the body, and an offset in the character's axes.
    On(Part, Vec3),
}
impl From<Vec3> for Anchor {
    fn from(p: Vec3) -> Self {
        Self::At(p)
    }
}
impl From<Part> for Anchor {
    fn from(p: Part) -> Self {
        Self::On(p, Vec3::ZERO)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dot {
    /// Soft round light.
    #[default]
    Soft,
    /// Four-pointed glint.
    Spark,
    Smoke,
    Square,
    Bubble,
    Flame,
    Note,
    /// A six-armed flake.
    Snow,
    /// A thin circle.
    Ring,
    /// Pointed at both ends: rain, sparks drawn out.
    Streak,
    Heart,
    /// Five points.
    Star,
}

/// One picture facing the viewer.
#[derive(Clone, Copy, Debug)]
pub struct Sprite {
    pub at: Anchor,
    pub size: f32,
    /// Degrees.
    pub angle: f32,
    /// rgb (above 1 glows) and alpha.
    pub color: Vec4,
    /// 1 light added, 0 paint.
    pub add: f32,
    pub dot: Dot,
    /// Drawn out along this vector.
    pub stretch: Vec3,
    pub seed: f32,
}
impl Default for Sprite {
    fn default() -> Self {
        Self { at: Anchor::At(Vec3::Y), size: 0.1, angle: 0.0, color: Vec4::ONE, add: 1.0, dot: Dot::Soft, stretch: Vec3::ZERO, seed: 0.0 }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Born {
    Point,
    Sphere(f32),
    /// Flat on the ground plane: on its rim, or anywhere in it.
    Circle(f32),
    Disc(f32),
    Box(Vec3),
    /// Anywhere on the avatar's own surface. Its [`crate::acts::Act::echo`] has to be as long as these live.
    Body,
}

/// Particles. `now` is the clock you choose (usually the intro's or idle's t); the same `now` always gives the same
/// picture. For an idle use `looping`.
#[derive(Clone, Copy, Debug)]
pub struct Emitter {
    pub now: f32,
    pub at: Anchor,
    pub born: Born,
    /// First birth, and for how long they go on being born. 0 seconds is a burst.
    pub start: f32,
    pub secs: f32,
    pub count: u32,
    /// Set by `looping`: births repeat with this period.
    pub period: f32,
    pub life: [f32; 2],
    /// Speed all share, hip heights a second.
    pub vel: Vec3,
    /// Speed away from the birth place's center, least and most.
    pub burst: [f32; 2],
    /// Random speed in any direction.
    pub random: f32,
    /// Added to speed every second; (0, -5, 0) falls about as things do.
    pub pull: Vec3,
    /// Air: 0 none, 3 stops soon.
    pub drag: f32,
    /// Wandering, in hip heights.
    pub sway: f32,
    /// Size at birth, halfway, at death.
    pub size: [f32; 3],
    /// Random share of size, 0 to 1.
    pub vary: f32,
    pub color: [Vec4; 3],
    pub add: f32,
    pub dot: Dot,
    /// Degrees a second, either way.
    pub spin: f32,
    /// How much speed draws them out (seconds of their path).
    pub stretch: f32,
    /// 0 stays where it was born, 1 goes with the body part it hangs on.
    pub follow: f32,
    /// Bounces off or stops on the ground.
    pub floor: bool,
    pub seed: u32,
}
impl Default for Emitter {
    fn default() -> Self {
        Self {
            now: 0.0,
            at: Anchor::At(Vec3::Y),
            born: Born::Point,
            start: 0.0,
            secs: 0.0,
            count: 24,
            period: 0.0,
            life: [0.5, 1.0],
            vel: Vec3::ZERO,
            burst: [0.0, 0.0],
            random: 0.0,
            pull: Vec3::ZERO,
            drag: 0.0,
            sway: 0.0,
            size: [0.03, 0.03, 0.0],
            vary: 0.5,
            color: [Vec4::ONE, Vec4::ONE, Vec4::new(1.0, 1.0, 1.0, 0.0)],
            add: 1.0,
            dot: Dot::Soft,
            spin: 0.0,
            stretch: 0.0,
            follow: 0.0,
            floor: false,
            seed: 1,
        }
    }
}
impl Emitter {
    /// Steady births for an idle of `period` seconds, `count` of them a period; the last frame meets the first.
    pub fn looping(now: f32, period: f32, count: u32) -> Self {
        Self { now, period, count, ..Self::default() }
    }

    /// (index for randomness, age, life) of those alive.
    pub(crate) fn alive(&self) -> Vec<(u32, f32, f32)> {
        let mut out = vec![];
        let life = |k: u32| self.life[0] + (self.life[1] - self.life[0]) * hash(self.seed, k, 0);
        if self.period > 0.0 {
            let step = self.period / self.count.max(1) as f32;
            let first = ((self.now - self.life[0].max(self.life[1])) / step).floor() as i64;
            let last = (self.now / step).floor() as i64;
            for i in first..=last {
                let k = i.rem_euclid(self.count.max(1) as i64) as u32;
                let age = self.now - i as f32 * step;
                let l = life(k);
                if age >= 0.0 && age < l {
                    out.push((k, age, l));
                }
            }
        } else {
            for k in 0..self.count {
                let birth = self.start + self.secs * (k as f32 + hash(self.seed, k, 9)) / self.count.max(1) as f32;
                let age = self.now - birth;
                let l = life(k);
                if age >= 0.0 && age < l {
                    out.push((k, age, l));
                }
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mark {
    #[default]
    Ring,
    /// Several thin rings with strokes and letters between them.
    MagicCircle,
    Ripple,
    Tech,
    /// Soft, brightest in its middle.
    Glow,
}

/// Something drawn flat on the ground.
#[derive(Clone, Copy, Debug)]
pub struct Decal {
    pub at: Vec3,
    pub radius: f32,
    pub angle: f32,
    pub color: Vec4,
    pub add: f32,
    pub mark: Mark,
    /// How much of it is drawn: 0 nothing, 1 all.
    pub grow: f32,
    /// Width of lines, 1 normal.
    pub line: f32,
    /// Stands up instead of lying: a circle behind or before the character, facing the viewer.
    pub upright: bool,
    pub seed: f32,
}
impl Default for Decal {
    fn default() -> Self {
        Self {
            at: Vec3::ZERO,
            radius: 0.6,
            angle: 0.0,
            color: Vec4::new(0.2, 1.4, 0.7, 1.0),
            add: 1.0,
            mark: Mark::Ring,
            grow: 1.0,
            line: 1.0,
            upright: false,
            seed: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Weave {
    /// Soft across.
    #[default]
    Soft,
    /// A bright core.
    Core,
    /// Hard-edged.
    Flat,
    /// Streams running along it.
    Flow,
    /// Lightning-like.
    Bolt,
}

/// A band through points, always turned to the viewer: beams, slashes, ribbons.
#[derive(Clone, Debug)]
pub struct Ribbon {
    /// (place, width, color)
    pub points: Vec<(Vec3, f32, Vec4)>,
    pub add: f32,
    pub weave: Weave,
    /// Moves `Flow` and `Bolt`.
    pub time: f32,
}

/// The path of a part of the body over the last moments.
#[derive(Clone, Copy, Debug)]
pub struct Trail {
    pub on: Part,
    pub offset: Vec3,
    /// Up to 1 second.
    pub secs: f32,
    pub width: f32,
    pub color: Vec4,
    pub add: f32,
    pub weave: Weave,
}

#[derive(Clone, Debug)]
pub enum Fx {
    Sprite(Sprite),
    Emit(Emitter),
    Ground(Decal),
    Ribbon(Ribbon),
    /// One that begins on a part of the body as that is drawn, at an offset in its axes: an animation knows where it wants a hand, and not
    /// where the wrist lets it be. The rest of it goes along, less and less to its end.
    Line(Ribbon, Part, Vec3),
    Trail(Trail),
}

impl Fx {
    pub fn fade(&mut self, k: f32) {
        match self {
            Fx::Sprite(s) => s.color.w *= k,
            Fx::Emit(e) => e.color.iter_mut().for_each(|c| c.w *= k),
            Fx::Ground(d) => d.color.w *= k,
            Fx::Ribbon(r) | Fx::Line(r, ..) => r.points.iter_mut().for_each(|p| p.2.w *= k),
            Fx::Trail(t) => t.color.w *= k,
        }
    }
    pub fn faded(mut self, k: f32) -> Self {
        self.fade(k);
        self
    }

    /// A straight beam. Width at both ends.
    pub fn beam(from: Vec3, to: Vec3, width: [f32; 2], color: Vec4, weave: Weave, time: f32) -> Self {
        let n = if weave == Weave::Bolt { 14 } else { 6 };
        let points = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                (from.lerp(to, t), width[0] + (width[1] - width[0]) * t, color)
            })
            .collect();
        Fx::Ribbon(Ribbon { points, add: 1.0, weave, time })
    }

    /// Dust thrown out along the ground by a landing or a stamp at `at`, `since` seconds after it.
    pub fn dust(at: Vec3, since: f32, strength: f32, seed: u32) -> Self {
        let c = Vec4::new(0.62, 0.64, 0.66, 0.0);
        Fx::Emit(Emitter {
            now: since,
            at: Anchor::At(at + Vec3::Y * 0.03),
            born: Born::Circle(0.06 + 0.06 * strength),
            count: (10.0 + 14.0 * strength) as u32,
            life: [0.45, 0.95],
            vel: Vec3::Y * 0.12 * strength,
            burst: [0.35 * strength, 1.1 * strength],
            drag: 3.2,
            size: [0.05, 0.15 + 0.07 * strength, 0.24 + 0.1 * strength],
            color: [c + Vec4::W * 0.15, c + Vec4::W * 0.09, c],
            add: 0.0,
            dot: Dot::Smoke,
            spin: 60.0,
            seed,
            ..Default::default()
        })
    }
}

/// 0..1 for a seed, an index and a channel.
pub fn hash(seed: u32, k: u32, ch: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B) ^ ch.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f32 / 16_777_216.0
}
