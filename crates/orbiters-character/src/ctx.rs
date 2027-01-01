//! What an animation is given: the moment, and what it may know of the body and the page.
use crate::chase::Chase;
use crate::extras::Ready;
use crate::hangs::Hangs;
use crate::frame::{Foot, Frame, Root, Space};
use crate::measure::Body;
use crate::rig::{Part, Rig};
use crate::skeleton::Skeleton;
use glam::{Vec2, Vec3};
use std::sync::Arc;

/// Seconds since the intro began, or since what follows it began (0 to its length).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Intro(f32),
    Idle(f32),
}

/// A card of the page's beside it: its middle and half its size as it lies when it is straight, hip heights, in the plane the
/// character stands in (z = 0; +x is the picture's left).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Card {
    pub mid: Vec2,
    pub half: Vec2,
    /// How far it may be turned, degrees: a wide one runs into its neighbours sooner.
    pub most: f32,
}
/// What the page tells of itself, before every frame.
#[derive(Clone, Debug, Default)]
pub struct Around {
    /// The person's pointer, anywhere on the page ([`crate::stage::Sight::place`]); none: it is not there.
    pub dot: Option<Vec3>,
    /// The two or three nearest beside its lane, top one first. They may come and go from one frame to the next; none: it has its own.
    pub cards: Vec<Card>,
}

/// The same for the same moment, in any order.
pub struct Ctx {
    rig: Arc<Rig>,
    rest: Arc<Skeleton>,
    /// The avatar's measures in hip heights.
    pub body: Body,
    /// Where the mouse points, in stage space, on a plane between the character and the viewer.
    pub pointer: Vec3,
    /// How much the pointer matters now: 0 no mouse or long still, 1 moving near. Changes smoothly.
    pub attention: f32,
    /// The mouse near its face ([`crate::notice`]): where that is, just before the face in stage space, how plainly it is looked at
    /// and how far the eyes cross over it.
    pub near: Vec3,
    pub stare: f32,
    pub cross: f32,
    pub around: Around,
    /// The last time a click burst its bubble ([`crate::frame::Bubble`]): seconds since, and how large that was.
    pub burst: Option<(f32, f32)>,
    /// How it takes the pointer, where that is the light it chases: [`crate::chase`].
    pub chase: Chase,
    /// The cards beside it as it knows them: [`Ctx::hangs`].
    pub hangs: Option<Hangs>,
    /// What a person chose for the animation, and what takes too long to make in a frame.
    pub ready: Ready,
}

impl Ctx {
    /// How its tail was modelled, if it has one.
    pub fn tail(&self) -> Option<&crate::tail::Shape> {
        self.rig.tail_shapes.first()
    }

    pub fn new(rig: Arc<Rig>, rest: Arc<Skeleton>) -> Self {
        Self {
            body: rig.body,
            rig,
            rest,
            pointer: Vec3::new(0.0, 1.5, 3.0),
            attention: 0.0,
            near: Vec3::new(0.0, 1.5, 1.0),
            stare: 0.0,
            cross: 0.0,
            around: Around::default(),
            burst: None,
            chase: Chase::default(),
            hangs: None,
            ready: Ready::default(),
        }
    }

    pub(crate) fn rest(&self) -> &Skeleton {
        &self.rest
    }

    /// On the tip of its nose, for `Anchor::On(Part::Head, ..)`.
    pub fn nose(&self) -> Vec3 {
        Vec3::new(0.0, self.body.nose_up, self.body.head_front)
    }

    /// How far its knees are bent as it was modelled, in degrees: a pose's `Leg::knee` comes on top.
    pub fn knee_at_rest(&self) -> f32 {
        let b = self.rig.bends(&self.rest);
        b[2].max(b[3])
    }

    /// Its hip joints above the ground as it was modelled.
    pub(crate) fn hip_joint(&self) -> f32 {
        self.rig.hip_joint()
    }

    /// Its hips and its right hip joint as it was modelled, over where it stands.
    pub(crate) fn hips_and_joint(&self) -> (Vec3, Vec3) {
        self.rig.hips_and_joint()
    }

    /// 1 for paws that tip as a whole, 0 where toes stay on the ground while the heel rises.
    pub(crate) fn paw(&self) -> f32 {
        1.0 - self.rig.toes_bend(0)
    }

    /// Feet as modelled under the character, toes slightly out.
    pub fn stand(&self, root: &Root) -> [Foot; 2] {
        self.feet(root, 1.0, 8.0)
    }

    /// Feet under the character: `width` 1 as modelled, toes turned `out` degrees.
    pub fn feet(&self, root: &Root, width: f32, out: f32) -> [Foot; 2] {
        self.rig.feet(root, width, out)
    }

    /// A place on the body the animations were composed on, on this one ([`Rig::fit`]).
    pub fn fit(&self, space: Space, p: Vec3) -> Vec3 {
        self.rig.fit(space, p)
    }

    /// How wide it stands against that body.
    pub fn wide(&self) -> f32 {
        (self.body.stand_half / Body::REFERENCE.stand_half).clamp(0.5, 2.0)
    }

    /// How broad it is against that body, and how tall: circles round it and pillars beside it go with these.
    pub fn girth(&self) -> f32 {
        let r = &Body::REFERENCE;
        (self.body.shoulder_half / r.shoulder_half).max(self.body.hip_side / r.hip_side).clamp(0.7, 1.6)
    }
    pub fn tall(&self) -> f32 {
        (self.body.height / Body::REFERENCE.height).clamp(0.7, 1.4)
    }

    /// How long its arms are against that body's: what it holds and draws goes with this.
    pub fn reach(&self) -> f32 {
        (self.body.arm / Body::REFERENCE.arm).clamp(0.6, 1.5)
    }

    /// A place before or round the chest, measured from the upper chest's own origin on the body the animations were composed
    /// on: as far from this chest as from that one.
    pub fn at_chest(&self, p: Vec3) -> Vec3 {
        let (b, r) = (&self.body, &Body::REFERENCE);
        Vec3::new(p.x * (b.shoulder_half / r.shoulder_half).clamp(0.6, 1.6), self.fit(Space::Chest, p).y, p.z + b.chest_front - r.chest_front)
    }

    /// The cards beside it: the page's, or its own.
    pub fn hangs(&self) -> Hangs {
        self.hangs.unwrap_or_else(|| {
            let mut h = Hangs::default();
            h.step(&self.around.cards, self.edge(), &self.body, 0.0);
            h
        })
    }

    /// Where Home's content begins beside it: the edge of its lane, which is as wide for every avatar.
    pub fn edge(&self) -> f32 {
        -0.325 * self.body.height / Body::REFERENCE.height
    }

    /// The hips above what it sits on.
    pub fn seat(&self) -> f32 {
        0.135 * self.rig.wide()
    }

    /// How the thighs of one who sits with the legs together lie, a little above level: as near as they are thick.
    pub fn lap(&self) -> crate::lap::Lap {
        self.rig.lap()
    }

    /// How far a hand beside the hips of one who sits so must go aside for its thighs: nothing where they are as thick as those of the body
    /// the animations were composed on.
    pub fn beside_lap(&self) -> f32 {
        // (The widest of a slim thigh is below the hand, which needs no more room then; that of a full one is as high as the hand.)
        let wide = self.rig.beside_lap();
        ((wide - 0.158) * 2.3).min(wide - 0.13).max(0.0)
    }

    /// How much longer the leg below the knee is than that body's: a seat is so much higher.
    pub fn shin_longer(&self) -> f32 {
        let r = &Body::REFERENCE;
        (self.body.shin + self.body.ankle - r.shin - r.ankle).clamp(-0.2, 0.12)
    }

    /// Where a part is in this frame, in stage space. It poses the whole body: for a moment, not for every frame.
    pub fn place(&self, f: &Frame, part: Part) -> Vec3 {
        let mut s = (*self.rest).clone();
        self.rig.apply(&mut s, f);
        self.rig.part(&s, part).0 / self.rig.unit
    }

    /// Places to look at. The person at the screen:
    pub fn you(&self) -> Vec3 {
        Vec3::new(0.05, self.body.eyes, 7.0)
    }
    /// Home's content, on its left (-x).
    pub fn page(&self) -> Vec3 {
        Vec3::new(-3.2, self.body.eyes - 0.35, 4.0)
    }
    /// The tabs, on its right (+x).
    pub fn tabs(&self) -> Vec3 {
        Vec3::new(2.6, self.body.eyes - 0.15, 4.0)
    }
}
