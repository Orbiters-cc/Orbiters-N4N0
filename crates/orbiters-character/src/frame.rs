//! What a proposition answers for one moment. Lengths in hip heights (the hips stand at y = 1), angles in degrees.
//! Stage space: origin on the ground under the avatar's mark, +Y up, +Z toward the viewer, +X the character's right,
//! which is the **left of the picture**, where N4N0's tabs are. Home's content is on its left, -X.
use crate::fx::Fx;
use crate::linear;
use crate::linear::Linear;
use crate::pose::{Face, Pose};
use crate::props::Prop;
use crate::thing::MeshProp;
use glam::{Quat, Vec2, Vec3, Vec4};

linear! {
    /// Where the character is. Feet held by goals do not follow it by themselves.
    pub struct Root {
        pub pos: Vec3,
        /// + toward its own right (from a front view: toward the tabs). -90 is a profile looking at Home's content.
        pub yaw: f32,
        /// Turns of the whole body about the hips, for flips and falls: + forward.
        pub pitch: f32,
        /// + toward the own right.
        pub lean: f32,
        /// Squash and stretch: y height factor minus one; width follows to keep the volume. Within ±0.15.
        pub stretch: f32,
        /// Size factor minus one, for appearing or vanishing.
        pub size: f32,
    }
}
impl Default for Root {
    fn default() -> Self {
        Self::zero()
    }
}
impl Root {
    pub fn at(pos: Vec3, yaw: f32) -> Self {
        Self { pos, yaw, ..Self::zero() }
    }
    pub fn rot(&self) -> Quat {
        Quat::from_rotation_y(self.yaw.to_radians())
    }
    /// A point given in the character's axes, from the ground under it, in stage space.
    pub fn point(&self, p: Vec3) -> Vec3 {
        self.pos + self.rot() * p
    }
}

linear! {
    /// Where a foot is held, in stage space.
    pub struct Foot {
        /// 1 the goal holds the foot, 0 the pose's `Leg` angles do.
        pub hold: f32,
        /// The point of the sole under the ankle. y 0 is flat on the ground.
        pub pos: Vec3,
        /// Where the toes point, stage degrees: 0 toward the viewer, + the character's right when it faces the viewer.
        pub yaw: f32,
        /// + heel up, turning on the ball of the foot, which stays where it is; - toes up, turning on the heel.
        pub roll: f32,
        /// Sole banked, + outer edge down.
        pub bank: f32,
        /// The knee points outward of the toes by this much.
        pub knee_out: f32,
    }
}

impl Foot {
    /// The foot moved in its own axes (ahead, and to its right) and turned (+ right).
    pub fn moved(mut self, ahead: f32, right: f32, turn: f32) -> Self {
        self.pos += Quat::from_rotation_y(self.yaw.to_radians()) * Vec3::new(right, 0.0, ahead);
        self.yaw += turn;
        self
    }
}

linear! {
    /// Where a hand is held.
    pub struct Hand {
        /// 0 the pose's `Arm` angles, 1 the goal.
        pub hold: f32,
        /// The middle of the palm.
        pub pos: Vec3,
        /// How much `fingers` and `palm` decide the hand's direction, 0 to 1; otherwise it follows the forearm.
        pub turn: f32,
        /// Where the fingers point and where the palm looks, in the same axes as `pos`.
        pub fingers: Vec3,
        pub palm: Vec3,
        /// Elbow swung about the line from shoulder to hand. As built: - out and up, + in toward the body. 0 hangs naturally.
        pub elbow_out: f32,
    }
}
impl Default for Hand {
    fn default() -> Self {
        Self::zero()
    }
}

/// What a hand's goal is measured from: that part's origin, in the character's own axes when it stands neutral
/// (x own right, y up, z ahead), turning with the part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    /// The stage itself.
    Stage,
    /// The ground under the character.
    Root,
    #[default]
    Hips,
    /// The upper chest.
    Chest,
    Head,
}

/// What holds the body, when a hand comes and it reacts: that stays where it is. Hands it props itself up on are found by
/// themselves (their goal is on the stage and there is nothing in them).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Upheld {
    /// Its feet, if they stand; if they do not, whatever it sits, lies or rides on, as [`Upheld::Sits`].
    #[default]
    Feet,
    /// Its feet and a shoulder, 0 the left one, 1 the right one, against something upright (a card, the page's edge).
    Leans(usize),
    /// What is under its hips: a seat, the ground, a cloud.
    Sits,
    /// Its hands, from above.
    Hangs,
}

/// One more goal for a hand (0 left, 1 right).
#[derive(Clone, Copy, Debug)]
pub struct Over {
    pub hand: usize,
    /// 0 not at all, 1 all the way.
    pub hold: f32,
    pub goal: Reach,
}
#[derive(Clone, Copy, Debug)]
pub enum Reach {
    To(Space, Hand),
    /// An arm by its angles; its fingers are left as they are.
    Like(crate::pose::Arm),
}

linear! {
    /// Eyes and head following a point.
    pub struct Look {
        /// Stage space.
        pub at: Vec3,
        /// 0 to 1.
        pub eyes: f32,
        pub head: f32,
        /// The trunk's share; keep it small.
        pub body: f32,
        /// How far the eyes are crossed.
        pub cross: f32,
    }
}
impl Default for Look {
    fn default() -> Self {
        Self::zero()
    }
}

linear! {
    pub struct Camera {
        /// Looked at, stage space.
        pub target: Vec3,
        /// Orbit: + the camera goes to the character's right side (left of the picture).
        pub yaw: f32,
        /// + from above.
        pub pitch: f32,
        pub roll: f32,
        /// Height of what is seen at the target, in hip heights. The lens does not change it.
        pub height: f32,
        /// Vertical opening of the lens, degrees. 20 flattering, 50 dramatic.
        pub fov: f32,
        /// Shaking, about 0 to 1.
        pub shake: f32,
    }
}
impl Default for Camera {
    /// The whole body with room for the ears and the ground.
    fn default() -> Self {
        Self { target: Vec3::new(0.0, 0.93, 0.0), yaw: 0.0, pitch: 4.0, roll: 0.0, height: 2.3, fov: 22.0, shake: 0.0 }
    }
}
impl Camera {
    /// Where it looks from when nothing shakes it, hip heights.
    pub fn eye(&self) -> Vec3 {
        let far = self.height.max(0.05) * 0.5 / (self.fov.clamp(4.0, 100.0).to_radians() * 0.5).tan();
        self.target + Quat::from_rotation_y(self.yaw.to_radians()) * Quat::from_rotation_x(-self.pitch.to_radians()) * Vec3::Z * far
    }
}

linear! {
    /// Light an animation brings along, on top of what falls on the character from the page around it.
    pub struct OwnLight {
        /// Share of the page's light from ahead that it takes away.
        pub dim: f32,
        /// From behind, on the character's left and right.
        pub rim_l: Vec3,
        pub rim_r: Vec3,
        /// Thrown up by the ground.
        pub ground: Vec3,
        /// A light in the scene, such as a flame, and its color at one hip height from it.
        pub lamp: Vec3,
        pub lamp_color: Vec3,
        /// What the lamp does to the lens when it is seen: the color of its flare, black for none.
        pub glare: Vec3,
    }
}
impl Default for OwnLight {
    fn default() -> Self {
        Self::zero()
    }
}

linear! {
    /// How the avatar's surface is drawn.
    pub struct Skin {
        /// 0 invisible, 1 solid.
        pub opacity: f32,
        /// Glow along the outline as seen by the camera.
        pub rim: Vec3,
        /// Flat color over the material: rgb and how much (1 a pure silhouette).
        pub fill: Vec4,
        /// Share of the body that is not there: 0 whole, 1 gone.
        pub dissolve: f32,
        /// The way it goes: 0 in scattered specks, + from the feet up, - from the head down.
        pub dissolve_way: f32,
        /// Color of the burning edge (above 1 it glows), and the edge's width, 1 normal.
        pub edge: Vec3,
        pub edge_width: f32,
        /// Pieces torn sideways, 0 to 1.
        pub glitch: f32,
        /// The body dragged out against its movement: the direction and length of the drag, stage space.
        pub smear: Vec3,
        /// Shine: 0 as the material has it, 1 wet.
        pub gloss: f32,
    }
}
impl Default for Skin {
    fn default() -> Self {
        Self { opacity: 1.0, edge: Vec3::new(0.2, 1.6, 0.8), edge_width: 1.0, ..Self::zero() }
    }
}

/// The avatar as it was a moment ago, drawn behind it.
#[derive(Clone, Copy, Debug)]
pub struct Ghost {
    /// Seconds ago, up to 1.
    pub ago: f32,
    pub skin: Skin,
}

/// What is behind the avatar, inside its area. Edges fade out by themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BackKind {
    /// A ring of light behind the character.
    #[default]
    Halo,
    /// Falling strokes, like code.
    Rain,
}

#[derive(Clone, Copy, Debug)]
pub struct Back {
    pub kind: BackKind,
    /// Center in stage space, on the plane of the character.
    pub at: Vec3,
    /// Radius in hip heights.
    pub size: f32,
    pub color: Vec3,
    /// Strength of the added light.
    pub light: f32,
    /// Time of its own movement, seconds (give it a looping value: whole periods of 1 look the same).
    pub time: f32,
}
impl Default for Back {
    fn default() -> Self {
        Self { kind: BackKind::Halo, at: Vec3::new(0.0, 1.0, 0.0), size: 1.2, color: Vec3::new(0.1, 0.8, 0.45), light: 0.25, time: 0.0 }
    }
}

/// The light it chases while that follows the person's pointer: the page draws it over everything, at this place of the plane it
/// stands in (stage space, hip heights).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    pub at: Vec3,
    /// 0 to 1.
    pub glow: f32,
}

/// How a card of the page's ([`crate::ctx::Around::cards`]) lies now. Nothing said of it: straight.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turned {
    /// About its middle, degrees, + clockwise as seen; never more than the card's own `most`, and that is never more than 7.
    pub turn: f32,
    /// Moved, hip heights, stage space.
    pub push: Vec2,
    /// 0 to 1: how much dust lies on it; and a glint on its way over it (0 and 1 none).
    pub dust: f32,
    pub shine: f32,
}
impl Turned {
    pub const MOST: f32 = 7.0;
    fn mix(self, o: Self, t: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * t;
        // (A glint is under way or it is not.)
        Self { turn: l(self.turn, o.turn), push: self.push.lerp(o.push, t), dust: l(self.dust, o.dust), shine: if t < 0.5 { self.shine } else { o.shine } }
    }
}

/// Something round before it that a click can hit, and what it then does: one of its own reactions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bubble {
    pub on: crate::rig::Part,
    pub at: Vec3,
    pub round: f32,
    pub does: &'static str,
}

/// The whole answer.
#[derive(Clone, Debug)]
pub struct Frame {
    pub root: Root,
    pub pose: Pose,
    pub face: Face,
    pub look: Look,
    /// Left, right.
    pub feet: [Foot; 2],
    pub hands: [Hand; 2],
    pub hand_space: [Space; 2],
    /// What of it goes with the body when somebody touches it, and what it does about that.
    pub touched: crate::touch::Touched,
    /// What holds the body at this moment: a touch keeps to that.
    pub held: Upheld,
    /// What its tail lies on, beside the ground: a seat, a cloud.
    pub tail_meets: Option<crate::tail::Block>,
    /// Goals that come after those, each from where the one before it left the hand: a touch's ([`crate::touch`]).
    pub over: Vec<Over>,
    pub camera: Camera,
    pub light: OwnLight,
    pub skin: Skin,
    pub ghosts: Vec<Ghost>,
    pub backs: Vec<Back>,
    pub fx: Vec<Fx>,
    pub props: Vec<Prop>,
    pub meshes: Vec<MeshProp>,
    /// One of those is a cloth that moves by itself.
    pub cloth: Option<crate::cloth::Hung>,
    /// A flash over the avatar's area: color, and how much (kept soft at the edges).
    pub flash: Vec4,
    /// What it does on the page round it.
    pub dot: Option<Light>,
    pub cards: Vec<Turned>,
    /// 1: drawn over the page's cards, its hand lies on them. It changes only while none of it is where a card is.
    pub front: f32,
    pub bubble: Option<Bubble>,
}

impl Frame {
    /// The character standing on its mark in `pose`, feet held under it.
    pub fn new(ctx: &crate::ctx::Ctx) -> Self {
        Self {
            root: Root::default(),
            pose: Pose::default(),
            face: Face::default(),
            look: Look::default(),
            feet: ctx.stand(&Root::default()),
            hands: [Hand::default(); 2],
            hand_space: [Space::Hips; 2],
            touched: crate::touch::Touched::PLAIN,
            held: Upheld::Feet,
            tail_meets: None,
            over: vec![],
            camera: Camera::default(),
            light: OwnLight::default(),
            skin: Skin::default(),
            ghosts: vec![],
            backs: vec![],
            fx: vec![],
            props: vec![],
            meshes: vec![],
            cloth: None,
            flash: Vec4::ZERO,
            dot: None,
            cards: vec![],
            front: 0.0,
            bubble: None,
        }
    }

    /// `self` at 0, `o` at 1. Effects of both stay, fading.
    pub fn mix(mut self, o: Frame, t: f32) -> Frame {
        if t <= 0.0 {
            return self;
        }
        if t >= 1.0 {
            return o;
        }
        for (a, b) in self.fx.iter_mut().zip(std::iter::repeat(1.0 - t)) {
            a.fade(b);
        }
        for b in &mut self.backs {
            b.light *= 1.0 - t;
        }
        self.backs.extend(o.backs.iter().map(|b| Back { light: b.light * t, ..*b }));
        self.fx.extend(o.fx.into_iter().map(|mut f| {
            f.fade(t);
            f
        }));
        for p in &mut self.props {
            p.opacity *= 1.0 - t;
        }
        // A prop both have stays solid.
        for mut p in o.props {
            if let Some(q) = self.props.iter_mut().find(|q| q.same(&p)) {
                q.opacity = p.opacity;
            } else {
                p.opacity *= t;
                self.props.push(p);
            }
        }
        let mut met = vec![false; self.meshes.len()];
        for p in o.meshes {
            if let Some(k) = self.meshes.iter().position(|q| q.same(&p)) {
                self.meshes[k] = self.meshes[k].toward(&p, t);
                met[k] = true;
            } else {
                self.meshes.push(MeshProp { opacity: p.opacity * t, ..p });
            }
        }
        // (The ones just added have no `met`.)
        for (q, _) in self.meshes.iter_mut().zip(met).filter(|(_, m)| !m) {
            q.opacity *= 1.0 - t;
        }
        // One that is not named lies straight.
        self.cards.resize(self.cards.len().max(o.cards.len()), Turned::default());
        for (i, c) in self.cards.iter_mut().enumerate() {
            *c = c.mix(o.cards.get(i).copied().unwrap_or_default(), t);
        }
        let faded = |l: Light, k: f32| Light { glow: l.glow * k, ..l };
        Frame {
            root: self.root.mix(o.root, t),
            pose: self.pose.mix(o.pose, t),
            face: self.face.mix(o.face, t),
            look: self.look.mix(o.look, t),
            feet: self.feet.mix(o.feet, t),
            hands: self.hands.mix(o.hands, t),
            hand_space: if t < 0.5 { self.hand_space } else { o.hand_space },
            touched: if t < 0.5 { self.touched } else { o.touched },
            held: if t < 0.5 { self.held } else { o.held },
            tail_meets: if t < 0.5 { self.tail_meets } else { o.tail_meets },
            over: if t < 0.5 { self.over } else { o.over },
            camera: self.camera.mix(o.camera, t),
            light: self.light.mix(o.light, t),
            skin: self.skin.mix(o.skin, t),
            ghosts: if t < 0.5 { self.ghosts } else { o.ghosts },
            cloth: if t < 0.5 { self.cloth.or(o.cloth) } else { o.cloth.or(self.cloth) },
            flash: self.flash.lerp(o.flash, t),
            backs: self.backs,
            fx: self.fx,
            props: self.props,
            meshes: self.meshes,
            dot: match (self.dot, o.dot) {
                (Some(a), Some(b)) => Some(Light { at: a.at.lerp(b.at, t), glow: a.glow + (b.glow - a.glow) * t }),
                (Some(a), None) => Some(faded(a, 1.0 - t)),
                (None, b) => b.map(|b| faded(b, t)),
            },
            cards: self.cards,
            front: if t < 0.5 { self.front } else { o.front },
            bubble: if t < 0.5 { self.bubble } else { o.bubble },
        }
    }
}
